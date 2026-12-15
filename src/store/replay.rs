// Copyright © 2026 Manuel Koch
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Read-only queries and reconstruction of session and subagent-run state.

use super::archive;
use super::{
    project_directory, session_path, CompactionEffect, CompactionRecord, ModelParameters,
    SessionMeta, Store, StoreError, StoreEvent, SubagentRunRecord,
};
use crate::agent::{Message, UserMessageKind};
use crate::home_relative_path::display_path;
use crate::subagent_manager::FinishResultOrigin;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use uuid::Uuid;

/// Read-only metadata and latest persisted activity timestamp of one session.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSummary {
    pub session_id: Uuid,
    pub created_at: String,
    /// Latest top-level event timestamp, with creation time as the baseline.
    pub last_used_at: String,
    pub title: String,
    pub provider_connection: String,
    pub model: String,
    /// Set only for a subagent's own session file. See
    /// [`SessionMeta::parent_session`].
    pub parent_session: Option<Uuid>,
    /// Whether the transcript holds at least one committed message; sessions
    /// with only header and selection events are empty shells.
    pub has_messages: bool,
    /// Number of committed user messages.
    pub user_turns: usize,
    /// Tool calls requested by the assistant, counted per tool name.
    pub tool_call_counts: BTreeMap<String, usize>,
    /// Entries on the board at the end of the transcript.
    pub board_entry_count: usize,
    /// Board entries still open or in progress, without any resume reset.
    pub board_unfinished_count: usize,
    /// Path of the resolved raw `.jsonl` or archived `.jsonl.gz` transcript.
    pub path: PathBuf,
}

impl SessionSummary {
    /// Tool call counts of every session rolled up into the root it descends from,
    /// keyed by that root's identity. Parent cycles are cut by a hop guard.
    pub fn root_tool_call_counts(
        sessions: &[SessionSummary],
    ) -> std::collections::HashMap<Uuid, BTreeMap<String, usize>> {
        let parents: std::collections::HashMap<Uuid, Uuid> = sessions
            .iter()
            .filter_map(|session| Some((session.session_id, session.parent_session?)))
            .collect();
        let mut totals: std::collections::HashMap<Uuid, BTreeMap<String, usize>> =
            std::collections::HashMap::new();
        for session in sessions {
            let mut root = session.session_id;
            let mut hops = 0;
            while let Some(parent) = parents.get(&root) {
                root = *parent;
                hops += 1;
                if hops > parents.len() {
                    break;
                }
            }
            let root_totals = totals.entry(root).or_default();
            for (name, count) in &session.tool_call_counts {
                *root_totals.entry(name.clone()).or_insert(0) += count;
            }
        }
        totals
    }
}

/// One session's full persisted state, as [`Store::read_session_state`]
/// returns it.
/// A model switch that happened mid-conversation, placed in the transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelChangeRecord {
    /// Number of transcript messages committed before the switch took effect.
    pub transcript_index: usize,
    pub provider_connection: String,
    pub model: String,
    pub parameters: ModelParameters,
}

impl ModelChangeRecord {
    /// The notice replay shows for this switch. It is derived from the event
    /// alone, so it carries less detail than the live "Switched to…" notice.
    pub fn notice_text(&self) -> String {
        let target = format!("{}/{}", self.provider_connection, self.model);
        let mut text = match self.parameters.engine_name.as_deref() {
            Some(engine_name) => format!("Switched to engine '{engine_name}' ({target})."),
            None => format!("Switched to {target}."),
        };
        if let Some(effort) = self.parameters.reasoning_effort.as_deref() {
            text.push_str(&format!(" Reasoning effort: {effort}."));
        }
        text
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionState {
    /// Every event in append order — the record the TUI replays and the
    /// clone path copies, including messages, selection changes, subagent-run
    /// lifecycle records and compaction snapshots.
    pub events: Vec<StoreEvent>,
    /// Every committed message, in order — the durable transcript.
    pub messages: Vec<Message>,
    /// The latest compaction snapshot, if the session ever compacted.
    /// `None` for sessions written before the event existed.
    pub compaction: Option<crate::agent::compaction::CompactionSnapshot>,
    /// That snapshot's logical hydrated-transcript boundary, excluding the
    /// rebuilt system prompts. Synthetic replies may make it differ from a
    /// physical message index. `None` when the snapshot predates this field.
    pub compaction_transcript_boundary: Option<usize>,
    pub model_projection: Option<crate::agent::compaction::ModelProjectionSnapshot>,
    /// Every compaction event in append order, superseded ones included — the
    /// history `/status` reports.
    pub compactions: Vec<CompactionRecord>,
    /// Model switches in append order, each placed by transcript position.
    /// The first `model_changed` event and any event identical to its
    /// predecessor (process starts that resolved the same model) are omitted.
    pub model_changes: Vec<ModelChangeRecord>,
}

/// Folds the persisted board events into the board they describe, without
/// the resume reset. Lines with an unreadable key, author or status are
/// skipped.
pub fn board_state_from_events(events: &[StoreEvent]) -> crate::agent::blackboard::BoardState {
    use crate::agent::blackboard::{BoardAuthor, BoardEntry, BoardKey, BoardState, BoardStatus};

    let mut board = BoardState::default();
    for event in events {
        match event {
            StoreEvent::BoardWrite {
                timestamp,
                revision,
                key,
                text,
                author,
                status,
                claimant,
                ..
            } => {
                let (Ok(key), Some(author), Some(status)) = (
                    BoardKey::parse(key),
                    BoardAuthor::parse(author),
                    BoardStatus::parse(status),
                ) else {
                    continue;
                };
                board.restore_entry(BoardEntry {
                    key,
                    text: text.clone(),
                    author,
                    revision: *revision,
                    updated_at: timestamp.clone(),
                    status,
                    claimant: claimant.as_deref().and_then(BoardAuthor::parse),
                });
            }
            StoreEvent::BoardDelete { revision, key, .. } => {
                if let Ok(key) = BoardKey::parse(key) {
                    board.restore_removal(&key, *revision);
                }
            }
            _ => {}
        }
    }
    board
}

impl SessionState {
    /// The board stored in this session, without the resume reset.
    pub fn board_state(&self) -> crate::agent::blackboard::BoardState {
        board_state_from_events(&self.events)
    }

    /// Map the logical hydrated cut to the physical transcript replayed by the TUI.
    pub(crate) fn replay_compaction_boundary(&self) -> Option<usize> {
        let boundary = self.compaction_transcript_boundary?;
        let origins = crate::agent::Context::hydration_origins(&self.messages);
        if boundary > origins.len() {
            // Preserve the existing behavior for an out-of-range stored cut.
            return Some(boundary);
        }
        // Deferred notices are hidden from the TUI and may cross this cut in
        // physical order. Place the marker before the first visible tail entry.
        Some(
            origins[boundary..]
                .iter()
                .flatten()
                .copied()
                .filter(|&index| {
                    !matches!(
                        &self.messages[index],
                        Message::System { .. }
                            | Message::User {
                                kind: UserMessageKind::ImplicitToolNote
                                    | UserMessageKind::ParentMessage
                                    | UserMessageKind::AgentMessage { .. },
                                ..
                            }
                    )
                })
                .min()
                .unwrap_or(self.messages.len()),
        )
    }
}

impl Store {
    /// Every persisted session of `project_key`, most recently used first.
    ///
    /// Last use is derived from the full transcript's persisted timestamps.
    /// Archives and transitional copies use shared representation resolution.
    /// This is a **pure read**: no lock is taken and no file is ever
    /// modified, not even one whose header fails to parse (such a file is
    /// skipped with a `warn!` instead of failing the whole listing).
    pub fn list_sessions(
        chats_root: &Path,
        project_key: &str,
    ) -> Result<Vec<SessionSummary>, StoreError> {
        let (summaries, diagnostics) =
            Self::list_sessions_with_diagnostics(chats_root, project_key)?;
        for diagnostic in diagnostics {
            tracing::warn!(%diagnostic, "unreadable session");
        }
        Ok(summaries)
    }

    pub fn list_sessions_with_diagnostics(
        chats_root: &Path,
        project_key: &str,
    ) -> Result<(Vec<SessionSummary>, Vec<String>), StoreError> {
        let directory = project_directory(chats_root, project_key);
        if !directory.is_dir() {
            return Ok((Vec::new(), Vec::new()));
        }
        let entries = std::fs::read_dir(&directory).map_err(|source| StoreError::Io {
            path: directory.clone(),
            source,
        })?;
        let mut summaries = Vec::new();
        let mut diagnostics = Vec::new();
        let mut identities = std::collections::BTreeSet::new();
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    diagnostics.push(format!("{}: {error}", display_path(&directory)));
                    continue;
                }
            };
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(identity) = name
                .strip_suffix(".jsonl")
                .or_else(|| name.strip_suffix(".jsonl.gz"))
                .or_else(|| name.strip_suffix(".meta.json"))
            else {
                continue;
            };
            if let Ok(identity) = Uuid::parse_str(identity) {
                identities.insert(identity);
            } else {
                diagnostics.push(format!("{}: invalid session filename", display_path(&path)));
            }
        }
        for identity in identities {
            let path = directory.join(format!("{identity}.jsonl"));
            match read_session_summary(&path) {
                Ok(summary) => summaries.push(summary),
                Err(error) => diagnostics.push(error.to_string()),
            }
        }
        summaries.sort_by(|left, right| {
            OffsetDateTime::parse(&right.last_used_at, &Rfc3339)
                .expect("validated timestamp")
                .cmp(
                    &OffsetDateTime::parse(&left.last_used_at, &Rfc3339)
                        .expect("validated timestamp"),
                )
                .then_with(|| right.session_id.cmp(&left.session_id))
        });
        Ok((summaries, diagnostics))
    }

    /// Every committed message of a persisted session, in append order.
    /// A pure read: unparseable lines are skipped in memory, never repaired
    /// on disk.
    pub fn read_messages(path: &Path) -> Result<Vec<Message>, StoreError> {
        Ok(Self::read_events(path)?
            .into_iter()
            .filter_map(|event| match event {
                StoreEvent::Message { message, .. } => Some(message),
                _ => None,
            })
            .collect())
    }

    /// Every persisted event of a session, in append order — the full
    /// logical record (meta header, messages, subagent-run lifecycle records,
    /// model/agent selection changes). A pure read: unparseable lines are
    /// skipped in memory, never repaired on disk, matching
    /// [`Store::read_messages`]. This is the read path for callers that need
    /// more than the transcript (session cloning, resume-time selection
    /// restoration), never a substitute for it in the message path.
    pub fn read_events(path: &Path) -> Result<Vec<StoreEvent>, StoreError> {
        let content = String::from_utf8(archive::read_bytes(path)?)
            .map_err(|error| archive::invalid(path, error))?;
        Ok(content
            .lines()
            .filter_map(|line| serde_json::from_str::<StoreEvent>(line).ok())
            .collect())
    }

    /// The persisted state of the subagent run `run_id` of this project, or
    /// `None` when its transcript does not exist or cannot be read.
    pub fn read_subagent_session_state(&self, run_id: Uuid) -> Option<SessionState> {
        let path = session_path(&self.inner.chats_root, &self.inner.project_key, run_id);
        if !archive::transcript_exists(&path) {
            return None;
        }
        Self::read_session_state(&path).ok()
    }

    /// The `meta` header of a persisted session, if the file exists and its
    /// first line parses. A pure read: no lock is taken and nothing is
    /// modified, so it is safe to call before [`Store::resume`] decides
    /// anything about the run.
    pub fn read_session_meta(path: &Path) -> Result<Option<SessionMeta>, StoreError> {
        if !archive::transcript_exists(path) && !archive::metadata_path(path).is_file() {
            return Ok(None);
        }
        let bytes = archive::read_bytes(path)?;
        Ok(
            match serde_json::from_slice::<StoreEvent>(
                bytes
                    .split(|byte| *byte == b'\n')
                    .next()
                    .unwrap_or_default(),
            ) {
                Ok(StoreEvent::Meta(meta)) => Some(meta),
                _ => None,
            },
        )
    }

    /// The root agent type a resumed session should continue with: the last
    /// [`StoreEvent::AgentTypeChanged`] wins, else the `meta` header's
    /// `agent_type`, else `None` (a session written before either existed —
    /// callers treat that as the `default` agent type).
    pub fn read_latest_agent_type(path: &Path) -> Result<Option<String>, StoreError> {
        let events = Self::read_events(path)?;
        let mut latest = None;
        for event in &events {
            match event {
                StoreEvent::Meta(meta) => latest = meta.agent_type.clone(),
                StoreEvent::AgentTypeChanged { agent_type, .. } => {
                    latest = Some(agent_type.clone())
                }
                _ => {}
            }
        }
        Ok(latest)
    }

    /// Everything needed to rebuild one session: the full event stream (TUI
    /// replay, cloning), the committed messages (transcript hydration), and
    /// the latest compaction snapshot that shapes the model view.
    ///
    /// A pure read like every other `Store::read_*` path: unparseable lines
    /// are skipped in memory and nothing on disk is touched.
    pub fn read_session_state(path: &Path) -> Result<SessionState, StoreError> {
        let events = Self::read_events(path)?;
        let mut messages = Vec::new();
        let mut compaction: Option<crate::agent::compaction::CompactionSnapshot> = None;
        let mut compaction_transcript_boundary: Option<usize> = None;
        let mut model_projection: Option<crate::agent::compaction::ModelProjectionSnapshot> = None;
        let mut compactions = Vec::new();
        let mut model_changes: Vec<ModelChangeRecord> = Vec::new();
        let mut previous_model: Option<(&String, &String, &ModelParameters)> = None;
        for event in &events {
            match event {
                StoreEvent::Message { message, .. } => messages.push(message.clone()),
                StoreEvent::Compaction {
                    boundary,
                    transcript_boundary,
                    summary,
                    estimated_tokens_before,
                    estimated_tokens_after,
                    ..
                } => {
                    compactions.push(CompactionRecord {
                        boundary: *boundary,
                        transcript_boundary: *transcript_boundary,
                        summary: summary.clone(),
                        effect: estimated_tokens_before.zip(*estimated_tokens_after).map(
                            |(before, after)| CompactionEffect {
                                estimated_tokens_before: before,
                                estimated_tokens_after: after,
                            },
                        ),
                    });
                    // Append-only supersession: the newest snapshot wins, and
                    // a boundary never rewinds.
                    let is_newer = compaction.as_ref().is_none_or(|current| {
                        match (transcript_boundary, compaction_transcript_boundary) {
                            (Some(next), Some(previous)) => *next >= previous,
                            _ => *boundary >= current.boundary,
                        }
                    });
                    if is_newer {
                        compaction = Some(crate::agent::compaction::CompactionSnapshot {
                            boundary: *boundary,
                            summary: summary.clone(),
                        });
                        compaction_transcript_boundary = *transcript_boundary;
                    }
                }
                StoreEvent::ModelChanged {
                    provider_connection,
                    model,
                    parameters,
                    ..
                } => {
                    let current = (provider_connection, model, parameters);
                    if previous_model.is_some_and(|previous| previous != current) {
                        model_changes.push(ModelChangeRecord {
                            transcript_index: messages.len(),
                            provider_connection: provider_connection.clone(),
                            model: model.clone(),
                            parameters: parameters.clone(),
                        });
                    }
                    previous_model = Some(current);
                }
                StoreEvent::ModelProjection { projection }
                    if model_projection.as_ref().is_none_or(|current| {
                        projection.projection_revision > current.projection_revision
                    }) =>
                {
                    model_projection = Some(projection.as_ref().clone());
                }
                _ => {}
            }
        }
        Ok(SessionState {
            events,
            messages,
            compaction,
            compaction_transcript_boundary,
            model_projection,
            compactions,
            model_changes,
        })
    }

    /// Read explicit user messages from prior top-level sessions in this
    /// project, oldest session first.
    ///
    /// The current session is excluded because its messages are replayed
    /// separately by the TUI, and subagent transcripts are excluded so
    /// generated subagent tasks do not appear as root-agent draft history.
    /// Only the newest `limit` messages are selected, then returned oldest
    /// first for input-history navigation.
    /// Unreadable session files are skipped with a warning, matching the
    /// best-effort behavior of [`Store::list_sessions`].
    pub fn read_past_explicit_user_messages(
        &self,
        limit: usize,
    ) -> Result<Vec<String>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let session_summaries =
            Self::list_sessions(&self.inner.chats_root, &self.inner.project_key)?;

        let mut newest_user_messages = Vec::new();
        let mut seen_user_messages = std::collections::HashSet::new();
        for session_summary in session_summaries {
            if session_summary.session_id == self.inner.session_id
                || session_summary.parent_session.is_some()
            {
                continue;
            }
            let messages = match Self::read_messages(&session_summary.path) {
                Ok(messages) => messages,
                Err(error) => {
                    tracing::warn!(
                        %error,
                        path = %session_summary.path.display(),
                        "skipping unreadable prior session while loading input history"
                    );
                    continue;
                }
            };
            let mut session_user_messages: Vec<_> = messages
                .into_iter()
                .filter_map(|message| match message {
                    Message::User {
                        content,
                        kind: UserMessageKind::Explicit,
                    } => Some(content),
                    _ => None,
                })
                .collect();
            session_user_messages.reverse();
            for user_message in session_user_messages {
                if newest_user_messages.len() == limit {
                    break;
                }
                if seen_user_messages.insert(user_message.clone()) {
                    newest_user_messages.push(user_message);
                }
            }
            if newest_user_messages.len() == limit {
                break;
            }
        }
        newest_user_messages.reverse();
        Ok(newest_user_messages)
    }

    /// Read subagent-run lifecycle records from a parent session without
    /// modifying the file. Legacy records missing correlation metadata remain
    /// readable through serde defaults, but cannot be joined to a tool bubble.
    pub fn read_subagent_runs(path: &Path) -> Result<Vec<SubagentRunRecord>, StoreError> {
        let mut runs = Vec::new();
        let mut starts = std::collections::HashMap::<Uuid, usize>::new();
        for event in Self::read_events(path)? {
            match event {
                StoreEvent::SubagentStart {
                    created_at,
                    id,
                    parent_session,
                    call_id,
                    agent_type,
                    task,
                    label,
                    ..
                } => {
                    starts.insert(id, runs.len());
                    runs.push(SubagentRunRecord {
                        run_id: id,
                        call_id,
                        parent_session,
                        agent_type,
                        task,
                        label,
                        created_at,
                        completed_at: None,
                        status: None,
                        result: None,
                        sources: Vec::new(),
                        origin: FinishResultOrigin::default(),
                        duration: None,
                        tool_call_count: None,
                    });
                }
                StoreEvent::SubagentResult {
                    completed_at,
                    id,
                    call_id,
                    status,
                    result,
                    sources,
                    origin,
                    run_duration,
                    ..
                } => {
                    if let Some(index) = starts.get(&id).copied() {
                        let run = &mut runs[index];
                        if run.call_id.is_nil() {
                            run.call_id = call_id;
                        }
                        run.duration = run_duration
                            .unwrap_or_else(|| elapsed_duration(&run.created_at, &completed_at));
                        run.completed_at = Some(completed_at);
                        run.status = Some(status);
                        run.result = result;
                        run.sources = sources;
                        run.origin = origin;
                    }
                }
                _ => {}
            }
        }
        Self::recover_tool_call_counts(path, &mut runs);
        Ok(runs)
    }

    /// Count the tool-call messages of each run's own session transcript
    /// (`session_path` keyed by `run_id`) so a resumed session can show the
    /// counts without lazily loading every transcript. A missing or unreadable
    /// transcript only leaves that run's count `None`.
    fn recover_tool_call_counts(path: &Path, runs: &mut [SubagentRunRecord]) {
        let Some(session_directory) = path.parent() else {
            return;
        };
        let Some(chats_root) = session_directory.parent() else {
            return;
        };
        let Some(project_key) = session_directory.file_name() else {
            return;
        };
        for run in runs {
            let subagent_path =
                session_path(chats_root, &project_key.to_string_lossy(), run.run_id);
            if !archive::transcript_exists(&subagent_path) {
                continue;
            }
            match Self::read_messages(&subagent_path) {
                Ok(messages) => {
                    // Each persisted tool call appears twice — once as its
                    // trigger (`Assistant` with `tool_calls`) and once as its
                    // terminal `ToolResult`/`ToolError` — so only the triggers
                    // count, matching the live transcript's one bubble per
                    // call.
                    run.tool_call_count = Some(
                        messages
                            .iter()
                            .filter(|message| {
                                matches!(message, Message::Assistant { tool_calls, .. } if !tool_calls.is_empty())
                            })
                            .map(|message| match message {
                                Message::Assistant { tool_calls, .. } => tool_calls.len(),
                                _ => 0,
                            })
                            .sum(),
                    );
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        path = %subagent_path.display(),
                        run_id = %run.run_id,
                        "could not replay subagent transcript"
                    );
                }
            }
        }
    }
}

fn elapsed_duration(started_at: &str, completed_at: &str) -> Option<std::time::Duration> {
    let started_at = OffsetDateTime::parse(started_at, &Rfc3339).ok()?;
    let completed_at = OffsetDateTime::parse(completed_at, &Rfc3339).ok()?;
    std::time::Duration::try_from(completed_at - started_at).ok()
}

pub(super) fn last_used_at(
    bytes: &[u8],
    metadata: &SessionMeta,
    path: &Path,
) -> Result<String, StoreError> {
    session_activity(bytes, metadata, path).map(|activity| activity.last_used_at)
}

/// Latest activity timestamp and whether any committed message exists.
fn session_activity(
    bytes: &[u8],
    metadata: &SessionMeta,
    path: &Path,
) -> Result<SessionActivity, StoreError> {
    let mut has_messages = false;
    let mut user_turns = 0;
    let mut tool_call_counts = BTreeMap::new();
    // Board key → whether the entry is unfinished, folded from board events.
    let mut board_entries: BTreeMap<String, bool> = BTreeMap::new();
    let mut latest = OffsetDateTime::parse(&metadata.created_at, &Rfc3339)
        .map_err(|error| archive::invalid(path, format!("invalid creation timestamp: {error}")))?;
    let mut latest_value = metadata.created_at.clone();
    for (line_index, line) in bytes.split(|byte| *byte == b'\n').enumerate().skip(1) {
        if line.is_empty() {
            continue;
        }
        let event: serde_json::Value = match serde_json::from_slice(line) {
            Ok(event) => event,
            Err(error) => {
                tracing::warn!(path = %path.display(), line = line_index + 1, %error,
                    "skipping malformed session entry while deriving last use");
                continue;
            }
        };
        if event.get("type").and_then(|kind| kind.as_str()) == Some("message") {
            has_messages = true;
            let message = event.get("message");
            if message.is_some_and(is_active_input) {
                user_turns += 1;
            }
            for call in message
                .and_then(|message| message.get("tool_calls"))
                .and_then(|calls| calls.as_array())
                .into_iter()
                .flatten()
            {
                if let Some(name) = call.get("name").and_then(|name| name.as_str()) {
                    *tool_call_counts.entry(name.to_string()).or_insert(0) += 1;
                }
            }
        }
        match event.get("type").and_then(|kind| kind.as_str()) {
            Some("board_write") => {
                if let Some(key) = event.get("key").and_then(|key| key.as_str()) {
                    let unfinished = event
                        .get("status")
                        .and_then(|status| status.as_str())
                        .and_then(crate::agent::blackboard::BoardStatus::parse)
                        .is_some_and(|status| status.is_unfinished());
                    board_entries.insert(key.to_string(), unfinished);
                }
            }
            Some("board_delete") => {
                if let Some(key) = event.get("key").and_then(|key| key.as_str()) {
                    board_entries.remove(key);
                }
            }
            _ => {}
        }
        for field in [
            "timestamp",
            "created_at",
            "changed_at",
            "completed_at",
            "compacted_at",
        ] {
            let Some(value) = event.get(field) else {
                continue;
            };
            let timestamp = value.as_str().ok_or_else(|| {
                archive::invalid(
                    path,
                    format!(
                        "invalid activity timestamp in '{field}' on line {}",
                        line_index + 1
                    ),
                )
            })?;
            if timestamp.is_empty() {
                continue;
            }
            let instant = OffsetDateTime::parse(timestamp, &Rfc3339).map_err(|error| {
                archive::invalid(
                    path,
                    format!(
                        "invalid activity timestamp in '{field}' on line {}: {error}",
                        line_index + 1
                    ),
                )
            })?;
            if instant > latest {
                latest = instant;
                latest_value = timestamp.to_string();
            }
        }
    }
    Ok(SessionActivity {
        last_used_at: latest_value,
        has_messages,
        user_turns,
        tool_call_counts,
        board_entry_count: board_entries.len(),
        board_unfinished_count: board_entries
            .values()
            .filter(|unfinished| **unfinished)
            .count(),
    })
}

/// Active input: a user or parent-agent message, or a parent's reply to a
/// blocking `message_parent` call. Hidden harness notices, and messages whose
/// kind is missing or unknown (for example from other builds), are not counted.
fn is_active_input(message: &serde_json::Value) -> bool {
    let text = |key: &str| message.get(key).and_then(|value| value.as_str());
    match text("role") {
        Some("user") => match message.get("kind") {
            Some(serde_json::Value::String(kind)) => {
                matches!(kind.as_str(), "explicit" | "parent_message")
            }
            Some(kind) => kind
                .pointer("/agent_message/sender")
                .is_some_and(|sender| sender.as_str() == Some("parent")),
            None => false,
        },
        Some("tool_result") => {
            let (key, value) = crate::subagent_messaging::PARENT_REPLY_SUMMARY;
            text("name") == Some(crate::agent::tools::message_parent::MessageParentTool::NAME)
                && message
                    .get("summary")
                    .and_then(|summary| summary.as_array())
                    .is_some_and(|entries| {
                        entries.iter().any(|entry| {
                            entry.as_array().is_some_and(|pair| {
                                pair.first().and_then(|item| item.as_str()) == Some(key)
                                    && pair.get(1).and_then(|item| item.as_str()) == Some(value)
                            })
                        })
                    })
        }
        _ => false,
    }
}

struct SessionActivity {
    last_used_at: String,
    has_messages: bool,
    user_turns: usize,
    tool_call_counts: BTreeMap<String, usize>,
    board_entry_count: usize,
    board_unfinished_count: usize,
}

/// Read metadata and derive last use without changing either representation.
fn read_session_summary(path: &Path) -> Result<SessionSummary, StoreError> {
    let bytes = archive::read_bytes(path)?;
    let meta = archive::header(&bytes, path)?;
    archive::validate_identity(&meta, path)?;
    let activity = session_activity(&bytes, &meta, path)?;
    Ok(SessionSummary {
        session_id: meta.session_id,
        created_at: meta.created_at,
        last_used_at: activity.last_used_at,
        title: meta.title,
        provider_connection: meta.provider_connection,
        model: meta.model,
        parent_session: meta.parent_session,
        has_messages: activity.has_messages,
        user_turns: activity.user_turns,
        tool_call_counts: activity.tool_call_counts,
        board_entry_count: activity.board_entry_count,
        board_unfinished_count: activity.board_unfinished_count,
        path: if path.is_file() {
            path.to_path_buf()
        } else {
            archive::archive_path(path)
        },
    })
}
