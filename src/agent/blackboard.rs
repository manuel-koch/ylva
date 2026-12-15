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

//! The per-root agent blackboard: a bounded, keyed, revisioned set of markdown
//! notes shared by a root agent and every subagent in its tree.
//!
//! All rules (key format, caps, revision counter) are decided in
//! [`BoardState::apply`]; tools only parse arguments and render results.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::watch;
use uuid::Uuid;

pub mod wake;

/// Most characters in a board key.
pub const MAX_KEY_CHARS: usize = 128;
/// Largest entry text, in UTF-8 bytes.
pub const MAX_ENTRY_TEXT_BYTES: usize = 8192;
/// Most entries on one board.
pub const MAX_ENTRY_COUNT: usize = 64;
/// Largest sum of all entry texts, in UTF-8 bytes.
pub const MAX_TOTAL_BYTES: usize = 128 * 1024;
/// Longest excerpt shown in a write notification, ellipsis included.
pub const EXCERPT_MAX_CHARS: usize = 120;

fn allowed_key_format() -> String {
    format!("1 to {MAX_KEY_CHARS} characters: letters, digits, '_' and '.' (case-sensitive)")
}

/// A validated board key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BoardKey(String);

impl BoardKey {
    /// Validates `candidate` against the board key format.
    pub fn parse(candidate: &str) -> Result<Self, BoardError> {
        let valid = !candidate.is_empty()
            && candidate.chars().count() <= MAX_KEY_CHARS
            && candidate.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '.')
            });
        if valid {
            Ok(Self(candidate.to_string()))
        } else {
            Err(BoardError::InvalidKey {
                key: candidate.to_string(),
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BoardKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Who made a board change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardAuthor {
    /// The root agent.
    Root,
    /// A subagent run.
    Run(Uuid),
    /// The harness itself, e.g. the in-progress reset on session resume.
    Harness,
}

impl BoardAuthor {
    /// Inverse of the [`fmt::Display`] spelling; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "root" => Some(BoardAuthor::Root),
            "harness" => Some(BoardAuthor::Harness),
            other => Uuid::parse_str(other).ok().map(BoardAuthor::Run),
        }
    }
}

impl fmt::Display for BoardAuthor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BoardAuthor::Root => formatter.write_str("root"),
            BoardAuthor::Run(run_id) => write!(formatter, "{run_id}"),
            BoardAuthor::Harness => formatter.write_str("harness"),
        }
    }
}

/// Short author label for display: `root`, `harness` or `subagent <short run id>`.
pub fn author_label(author: BoardAuthor) -> String {
    match author {
        BoardAuthor::Run(run_id) => format!("subagent {}", &run_id.to_string()[..8]),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoardStatus {
    #[default]
    Open,
    InProgress,
    Done,
    Failed,
}

impl BoardStatus {
    /// Whether work on the entry is still outstanding.
    pub fn is_unfinished(self) -> bool {
        matches!(self, BoardStatus::Open | BoardStatus::InProgress)
    }

    /// The wire and display spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            BoardStatus::Open => "open",
            BoardStatus::InProgress => "in_progress",
            BoardStatus::Done => "done",
            BoardStatus::Failed => "failed",
        }
    }

    /// Inverse of [`BoardStatus::as_str`].
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Open, Self::InProgress, Self::Done, Self::Failed]
            .into_iter()
            .find(|status| status.as_str() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardEntry {
    pub key: BoardKey,
    pub text: String,
    pub author: BoardAuthor,
    pub revision: u64,
    pub updated_at: String,
    pub status: BoardStatus,
    /// Set exactly while `status` is [`BoardStatus::InProgress`]; the root
    /// agent or a subagent run, never the harness.
    pub claimant: Option<BoardAuthor>,
}

impl BoardEntry {
    /// The `board_read` result shape of one entry; also used by the run report.
    pub fn to_json(&self) -> serde_json::Value {
        let mut entry = serde_json::json!({
            "key": self.key.as_str(),
            "text": self.text,
            "author": self.author.to_string(),
            "revision": self.revision,
            "updated_at": self.updated_at,
            "status": self.status.as_str(),
        });
        if let Some(claimant) = self.claimant {
            entry["claimant"] = serde_json::json!(claimant.to_string());
        }
        entry
    }
}

/// A write operation on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardOperation {
    Set {
        key: BoardKey,
        text: String,
    },
    Append {
        key: BoardKey,
        text: String,
    },
    SetIfAbsent {
        key: BoardKey,
        text: String,
    },
    Delete {
        key: BoardKey,
    },
    /// Changes only the status of an existing entry; the text stays.
    ChangeStatus {
        key: BoardKey,
    },
}

/// Why a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEndReason {
    Finished,
    Failed,
    Cancelled,
}

impl RunEndReason {
    pub fn as_str(self) -> &'static str {
        match self {
            RunEndReason::Finished => "finished",
            RunEndReason::Failed => "failed",
            RunEndReason::Cancelled => "cancelled",
        }
    }
}

/// A recorded run end with its board-wide position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunEnd {
    pub reason: RunEndReason,
    /// Value of the board's end sequence right after this end was recorded.
    pub sequence: u64,
}

/// The accepted outcome of one [`BoardOperation`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardChange {
    pub author: BoardAuthor,
    pub timestamp: String,
    pub key: BoardKey,
    /// The board revision this change produced.
    pub revision: u64,
    /// Whether the change created the entry.
    pub created: bool,
    /// The entry after the change; `None` when it was deleted.
    pub entry: Option<BoardEntry>,
}

/// Which entries a read returns; all given filters must match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardReadSelection {
    /// Exactly this key.
    pub key: Option<String>,
    /// Keys starting with this literal string.
    pub prefix: Option<String>,
    /// Only entries changed after this board revision.
    pub since_revision: Option<u64>,
}

/// The entries a read selected and the board revision they were read at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardReadResult {
    pub revision: u64,
    pub entries: Vec<BoardEntry>,
}

/// Told about every accepted change, in revision order, under the board lock;
/// must not block or call back into the board.
pub trait BoardObserver: Send + Sync {
    fn board_changed(&self, change: &BoardChange);
}

/// Why an operation was refused; a refusal changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BoardError {
    #[error(
        "invalid board key '{key}': allowed format is {}",
        allowed_key_format()
    )]
    InvalidKey { key: String },
    #[error(
        "entry text of {size} bytes exceeds the {MAX_ENTRY_TEXT_BYTES} byte limit per entry; \
         shorten the text or split it across keys"
    )]
    EntryTooLarge { size: usize },
    #[error(
        "the board already holds {MAX_ENTRY_COUNT} entries (the maximum); delete an entry first"
    )]
    TooManyEntries,
    #[error(
        "the board texts would total {size} bytes, above the {MAX_TOTAL_BYTES} byte limit; \
         delete or shorten entries first"
    )]
    TotalTooLarge { size: usize },
    #[error("key '{key}' already exists, last written by {holder}")]
    KeyExists { key: String, holder: String },
    #[error("key '{key}' does not exist on the board")]
    KeyNotFound { key: String },
    #[error(
        "entry '{key}' is in_progress, claimed by {claimant}; only the claimant or the root \
         agent may change it"
    )]
    ClaimedByOther { key: String, claimant: String },
    #[error("claim refused: entry '{key}' is {status}, only open entries can be claimed")]
    ClaimNotOpen { key: String, status: &'static str },
    #[error("the harness cannot claim an entry")]
    HarnessCannotClaim,
}

/// Board contents and counters; the plain state machine behind [`Blackboard`].
#[derive(Debug, Default)]
pub struct BoardState {
    entries: BTreeMap<BoardKey, BoardEntry>,
    revision: u64,
    total_bytes: usize,
    run_ends: HashMap<Uuid, RunEnd>,
    end_sequence: u64,
    closed: bool,
    /// Deleted keys with the revision of their deletion, so waits can see them.
    removals: Vec<(u64, BoardKey)>,
}

impl BoardState {
    pub fn entries(&self) -> &BTreeMap<BoardKey, BoardEntry> {
        &self.entries
    }

    pub fn entry(&self, key: &str) -> Option<&BoardEntry> {
        BoardKey::parse(key)
            .ok()
            .and_then(|key| self.entries.get(&key))
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Keys deleted after `revision`, in deletion order.
    pub fn removals_after(&self, revision: u64) -> impl Iterator<Item = &BoardKey> {
        self.removals
            .iter()
            .filter(move |(removed_at, _)| *removed_at > revision)
            .map(|(_, key)| key)
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn end_sequence(&self) -> u64 {
        self.end_sequence
    }

    /// Whether the root agent ended or was cancelled; every wait ends then.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// The recorded end of `run_id`, if it has ended.
    pub fn run_end(&self, run_id: Uuid) -> Option<RunEnd> {
        self.run_ends.get(&run_id).copied()
    }

    /// Records that `run_id` ended and returns its end sequence; the first
    /// recorded end of a run wins.
    pub fn record_run_ended(&mut self, run_id: Uuid, reason: RunEndReason) -> u64 {
        if let Some(existing) = self.run_ends.get(&run_id) {
            return existing.sequence;
        }
        self.end_sequence += 1;
        self.run_ends.insert(
            run_id,
            RunEnd {
                reason,
                sequence: self.end_sequence,
            },
        );
        self.end_sequence
    }

    /// Puts a persisted entry back without any rule checks; used by replay.
    pub fn restore_entry(&mut self, entry: BoardEntry) {
        self.revision = self.revision.max(entry.revision);
        let previous_bytes = self
            .entries
            .insert(entry.key.clone(), entry.clone())
            .map_or(0, |previous| previous.text.len());
        self.total_bytes = self.total_bytes - previous_bytes + entry.text.len();
    }

    /// Removes a persisted-deleted entry; used by replay.
    pub fn restore_removal(&mut self, key: &BoardKey, revision: u64) {
        self.revision = self.revision.max(revision);
        self.removals.push((revision, key.clone()));
        if let Some(removed) = self.entries.remove(key) {
            self.total_bytes -= removed.text.len();
        }
    }

    /// Entries not yet done or failed (open or in progress).
    pub fn unfinished_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.status.is_unfinished())
            .count()
    }

    /// Reopens every in_progress entry as `author`, one revision each,
    /// clearing the claimant. Returns the resulting changes.
    pub fn reopen_in_progress(&mut self, author: BoardAuthor, timestamp: &str) -> Vec<BoardChange> {
        let keys: Vec<BoardKey> = self
            .entries
            .values()
            .filter(|entry| entry.status == BoardStatus::InProgress)
            .map(|entry| entry.key.clone())
            .collect();
        keys.into_iter()
            .map(|key| {
                self.revision += 1;
                let entry = self.entries.get_mut(&key).expect("key was just listed");
                entry.status = BoardStatus::Open;
                entry.claimant = None;
                entry.author = author;
                entry.revision = self.revision;
                entry.updated_at = timestamp.to_string();
                BoardChange {
                    author,
                    timestamp: timestamp.to_string(),
                    key,
                    revision: self.revision,
                    created: false,
                    entry: Some(entry.clone()),
                }
            })
            .collect()
    }

    /// Entries matching `selection`, ordered by key, with the board revision.
    pub fn read(&self, selection: &BoardReadSelection) -> BoardReadResult {
        let entries = self
            .entries
            .values()
            .filter(|entry| {
                selection
                    .key
                    .as_deref()
                    .is_none_or(|key| entry.key.as_str() == key)
                    && selection
                        .prefix
                        .as_deref()
                        .is_none_or(|prefix| entry.key.as_str().starts_with(prefix))
                    && selection
                        .since_revision
                        .is_none_or(|revision| entry.revision > revision)
            })
            .cloned()
            .collect();
        BoardReadResult {
            revision: self.revision,
            entries,
        }
    }

    /// Applies `operation` as `author` at `timestamp` without a status change.
    pub fn apply(
        &mut self,
        author: BoardAuthor,
        operation: BoardOperation,
        timestamp: String,
    ) -> Result<BoardChange, BoardError> {
        self.apply_with_status(author, operation, None, timestamp)
    }

    /// Applies `operation` and the optional `status` change as `author` at
    /// `timestamp`. Ownership and caps are checked before anything is
    /// modified, so a refusal leaves the board untouched.
    pub fn apply_with_status(
        &mut self,
        author: BoardAuthor,
        operation: BoardOperation,
        status: Option<BoardStatus>,
        timestamp: String,
    ) -> Result<BoardChange, BoardError> {
        let key = match &operation {
            BoardOperation::Set { key, .. }
            | BoardOperation::Append { key, .. }
            | BoardOperation::SetIfAbsent { key, .. }
            | BoardOperation::Delete { key }
            | BoardOperation::ChangeStatus { key } => key.clone(),
        };
        if !matches!(operation, BoardOperation::SetIfAbsent { .. }) {
            self.check_ownership(author, &key)?;
        }
        match operation {
            BoardOperation::Set { key, text } => {
                self.write_text(author, key, text, status, timestamp)
            }
            BoardOperation::Append { key, text } => {
                let combined = match self.entries.get(&key) {
                    Some(existing) if !existing.text.is_empty() => {
                        let separator = if existing.text.ends_with("\n\n") {
                            ""
                        } else if existing.text.ends_with('\n') {
                            "\n"
                        } else {
                            "\n\n"
                        };
                        format!("{}{separator}{text}", existing.text)
                    }
                    _ => text,
                };
                self.write_text(author, key, combined, status, timestamp)
            }
            BoardOperation::SetIfAbsent { key, text } => {
                if let Some(existing) = self.entries.get(&key) {
                    return Err(BoardError::KeyExists {
                        key: key.to_string(),
                        holder: existing.author.to_string(),
                    });
                }
                self.write_text(author, key, text, status, timestamp)
            }
            BoardOperation::ChangeStatus { key } => {
                let text = self
                    .entries
                    .get(&key)
                    .ok_or_else(|| BoardError::KeyNotFound {
                        key: key.to_string(),
                    })?
                    .text
                    .clone();
                self.write_text(author, key, text, status, timestamp)
            }
            BoardOperation::Delete { key } => {
                let removed = self
                    .entries
                    .remove(&key)
                    .ok_or_else(|| BoardError::KeyNotFound {
                        key: key.to_string(),
                    })?;
                self.total_bytes -= removed.text.len();
                self.revision += 1;
                self.removals.push((self.revision, key.clone()));
                Ok(BoardChange {
                    author,
                    timestamp,
                    key,
                    revision: self.revision,
                    created: false,
                    entry: None,
                })
            }
        }
    }

    /// Refuses a change to an in_progress entry by anyone but its claimant,
    /// the root agent or the harness, unless the claimant's run has ended.
    fn check_ownership(&self, author: BoardAuthor, key: &BoardKey) -> Result<(), BoardError> {
        let Some(entry) = self.entries.get(key) else {
            return Ok(());
        };
        let Some(claimant) = entry.claimant else {
            return Ok(());
        };
        let permitted = matches!(author, BoardAuthor::Root | BoardAuthor::Harness)
            || author == claimant
            || self.claimant_ended(claimant);
        if permitted {
            Ok(())
        } else {
            Err(BoardError::ClaimedByOther {
                key: key.to_string(),
                claimant: author_label(claimant),
            })
        }
    }

    /// Whether a claimant's run has ended; the root agent never ends while
    /// the board is open (closing the board wakes every wait instead).
    fn claimant_ended(&self, claimant: BoardAuthor) -> bool {
        matches!(claimant, BoardAuthor::Run(run_id) if self.run_ends.contains_key(&run_id))
    }

    /// The status and claimant an entry gets from a write by `author`.
    fn resolve_status(
        &self,
        author: BoardAuthor,
        key: &BoardKey,
        requested: Option<BoardStatus>,
    ) -> Result<(BoardStatus, Option<BoardAuthor>), BoardError> {
        let existing = self.entries.get(key);
        let (current_status, current_claimant) = existing
            .map_or((BoardStatus::Open, None), |entry| {
                (entry.status, entry.claimant)
            });
        let Some(requested) = requested else {
            return Ok((current_status, current_claimant));
        };
        match requested {
            BoardStatus::Open | BoardStatus::Done | BoardStatus::Failed => Ok((requested, None)),
            BoardStatus::InProgress => {
                if author == BoardAuthor::Harness {
                    return Err(BoardError::HarnessCannotClaim);
                }
                match (current_status, current_claimant) {
                    (BoardStatus::Open, _) => Ok((BoardStatus::InProgress, Some(author))),
                    // The holder renews its claim; anyone may take over a
                    // claim whose run has ended.
                    (BoardStatus::InProgress, Some(holder))
                        if holder == author || self.claimant_ended(holder) =>
                    {
                        Ok((BoardStatus::InProgress, Some(author)))
                    }
                    (BoardStatus::InProgress, Some(holder)) => Err(BoardError::ClaimedByOther {
                        key: key.to_string(),
                        claimant: author_label(holder),
                    }),
                    (finished, _) => Err(BoardError::ClaimNotOpen {
                        key: key.to_string(),
                        status: finished.as_str(),
                    }),
                }
            }
        }
    }

    fn write_text(
        &mut self,
        author: BoardAuthor,
        key: BoardKey,
        text: String,
        requested_status: Option<BoardStatus>,
        timestamp: String,
    ) -> Result<BoardChange, BoardError> {
        if text.len() > MAX_ENTRY_TEXT_BYTES {
            return Err(BoardError::EntryTooLarge { size: text.len() });
        }
        let existing = self.entries.get(&key);
        if existing.is_none() && self.entries.len() >= MAX_ENTRY_COUNT {
            return Err(BoardError::TooManyEntries);
        }
        let existing_was_absent = existing.is_none();
        let previous_bytes = existing.map_or(0, |entry| entry.text.len());
        let new_total = self.total_bytes - previous_bytes + text.len();
        if new_total > MAX_TOTAL_BYTES {
            return Err(BoardError::TotalTooLarge { size: new_total });
        }
        let (status, claimant) = self.resolve_status(author, &key, requested_status)?;
        self.revision += 1;
        self.total_bytes = new_total;
        let entry = BoardEntry {
            key: key.clone(),
            text,
            author,
            revision: self.revision,
            updated_at: timestamp.clone(),
            status,
            claimant,
        };
        self.entries.insert(key.clone(), entry.clone());
        Ok(BoardChange {
            author,
            timestamp,
            key,
            revision: self.revision,
            created: existing_was_absent,
            entry: Some(entry),
        })
    }
}

struct BlackboardShared {
    state: Mutex<BoardState>,
    revision_signal: watch::Sender<u64>,
    observer: Mutex<Option<Arc<dyn BoardObserver>>>,
}

/// A copy of the board at one revision, entries ordered by key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardSnapshot {
    pub revision: u64,
    pub total_bytes: usize,
    pub entries: Vec<BoardEntry>,
}

impl BoardSnapshot {
    /// The run-report and export shape: `{revision, entries:[board_read entry]}`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "revision": self.revision,
            "entries": self.entries.iter().map(BoardEntry::to_json).collect::<Vec<_>>(),
        })
    }
}

/// Shared handle to one root agent's board; clones refer to the same board.
#[derive(Clone)]
pub struct Blackboard {
    shared: Arc<BlackboardShared>,
}

impl Default for Blackboard {
    fn default() -> Self {
        let (revision_signal, _) = watch::channel(0);
        Self {
            shared: Arc::new(BlackboardShared {
                state: Mutex::new(BoardState::default()),
                revision_signal,
                observer: Mutex::new(None),
            }),
        }
    }
}

impl fmt::Debug for Blackboard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Blackboard")
            .field("revision", &self.revision())
            .finish()
    }
}

impl Blackboard {
    fn lock_state(&self) -> MutexGuard<'_, BoardState> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Applies `operation` under the board lock and signals subscribers with
    /// the new revision when it is accepted.
    pub fn apply(
        &self,
        author: BoardAuthor,
        operation: BoardOperation,
    ) -> Result<BoardChange, BoardError> {
        self.apply_with_status(author, operation, None)
    }

    /// Like [`Blackboard::apply`] with an optional status change in the same
    /// accepted write; `in_progress` on an open entry is a claim.
    pub fn apply_with_status(
        &self,
        author: BoardAuthor,
        operation: BoardOperation,
        status: Option<BoardStatus>,
    ) -> Result<BoardChange, BoardError> {
        let mut state = self.lock_state();
        let change = state.apply_with_status(
            author,
            operation,
            status,
            crate::unix_time::current_utc_timestamp(),
        )?;
        self.shared.revision_signal.send_replace(change.revision);
        let observer = self
            .shared
            .observer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(observer) = observer.as_ref() {
            observer.board_changed(&change);
        }
        Ok(change)
    }

    /// Records the end of `run_id` and wakes every wait so it can re-evaluate.
    pub fn record_run_ended(&self, run_id: Uuid, reason: RunEndReason) {
        let mut state = self.lock_state();
        state.record_run_ended(run_id, reason);
        self.shared.revision_signal.send_replace(state.revision());
    }

    /// The recorded end of `run_id`, if it has ended.
    pub fn run_end(&self, run_id: Uuid) -> Option<RunEnd> {
        self.lock_state().run_end(run_id)
    }

    /// Marks the board closed (root ended or cancelled) and wakes every wait.
    pub fn close(&self) {
        self.set_closed(true);
    }

    pub fn is_closed(&self) -> bool {
        self.lock_state().is_closed()
    }

    /// Reopens a closed board for the root agent's next turn.
    pub fn reopen(&self) {
        self.set_closed(false);
    }

    fn set_closed(&self, closed: bool) {
        let mut state = self.lock_state();
        state.closed = closed;
        self.shared.revision_signal.send_replace(state.revision());
    }

    /// Suspends until `request` is satisfied, `timeout` passes or `interrupt`
    /// fires. Issues no model request; dropping the future cancels the wait.
    pub async fn wait(
        &self,
        request: &wake::WaitRequest,
        timeout: std::time::Duration,
        interrupt: &wake::WaitInterrupt,
    ) -> wake::WaitOutcome {
        self.wait_with_revision(request, timeout, interrupt)
            .await
            .outcome
    }

    /// Like [`Blackboard::wait`], also returning a cursor paired with the evaluated state.
    pub async fn wait_with_revision(
        &self,
        request: &wake::WaitRequest,
        timeout: std::time::Duration,
        interrupt: &wake::WaitInterrupt,
    ) -> wake::WaitResult {
        // Subscribe first so changes after the baseline cannot be missed.
        let mut changes = self.subscribe();
        let baseline = {
            let state = self.lock_state();
            if request.since_revision.is_none() {
                if let Some(outcome) = wake::evaluate_current_final(&state, request) {
                    return wake::WaitResult {
                        revision: state.revision(),
                        outcome,
                    };
                }
            }
            let mut baseline = wake::WaitBaseline::of(&state);
            if let Some(revision) = request.since_revision {
                baseline.revision = revision;
            }
            baseline
        };
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            {
                let state = self.lock_state();
                if let Some(outcome) = wake::evaluate(&state, request, baseline) {
                    return wake::WaitResult {
                        revision: state.revision(),
                        outcome,
                    };
                }
            }
            let fallback = tokio::select! {
                changed = changes.changed() => {
                    if changed.is_ok() { continue; }
                    wake::WaitOutcome::Timeout
                }
                () = &mut deadline => wake::WaitOutcome::Timeout,
                () = interrupt.interrupted() => wake::WaitOutcome::MessageReceived,
            };
            // Re-evaluate under the same lock as the returned revision: a write
            // can race the timeout or interrupt after the preceding evaluation.
            let state = self.lock_state();
            let outcome = wake::evaluate(&state, request, baseline).unwrap_or(fallback);
            return wake::WaitResult {
                revision: state.revision(),
                outcome,
            };
        }
    }

    /// Number of run ends recorded so far.
    pub fn end_sequence(&self) -> u64 {
        self.lock_state().end_sequence()
    }

    /// Replaces the observer told about accepted changes.
    pub fn set_observer(&self, observer: Arc<dyn BoardObserver>) {
        *self
            .shared
            .observer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(observer);
    }

    /// Entries matching `selection` with the board revision.
    pub fn read(&self, selection: &BoardReadSelection) -> BoardReadResult {
        self.lock_state().read(selection)
    }

    /// The harness notice that tells an agent what its board holds after a
    /// compaction: key, status and revision per entry, never the text. `None`
    /// for an empty board.
    pub fn index_notice(&self) -> Option<String> {
        let state = self.lock_state();
        if state.entries().is_empty() {
            return None;
        }
        let count = state.entries().len();
        let mut notice = format!(
            "[Board index after compaction] {count} {}, revision {}:\n",
            if count == 1 { "entry" } else { "entries" },
            state.revision()
        );
        for entry in state.entries().values() {
            notice.push_str(&format!(
                "- {} ({}, r{})\n",
                entry.key,
                entry.status.as_str(),
                entry.revision
            ));
        }
        notice.push_str("Use board_read to fetch entries.");
        Some(notice)
    }

    /// A consistent copy of the whole board for display.
    pub fn display_snapshot(&self) -> BoardSnapshot {
        let state = self.lock_state();
        BoardSnapshot {
            revision: state.revision(),
            total_bytes: state.total_bytes(),
            entries: state.entries().values().cloned().collect(),
        }
    }

    /// Replaces the contents with a restored `state` (session resume) and
    /// signals its revision. Observers are not told.
    pub fn restore(&self, state: BoardState) {
        let mut current = self.lock_state();
        *current = state;
        self.shared.revision_signal.send_replace(current.revision());
    }

    /// Resume reset: reopens every in_progress entry as the harness and tells
    /// the observer about each change. Returns how many entries were reset.
    pub fn reset_in_progress_to_open(&self) -> usize {
        let mut state = self.lock_state();
        let changes = state.reopen_in_progress(
            BoardAuthor::Harness,
            &crate::unix_time::current_utc_timestamp(),
        );
        if let Some(last) = changes.last() {
            self.shared.revision_signal.send_replace(last.revision);
        }
        let observer = self
            .shared
            .observer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(observer) = observer.as_ref() {
            for change in &changes {
                observer.board_changed(change);
            }
        }
        changes.len()
    }

    /// Whether both handles refer to the same board.
    pub fn ptr_eq(&self, other: &Blackboard) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }

    pub fn revision(&self) -> u64 {
        self.lock_state().revision()
    }

    /// All entries ordered by key.
    pub fn snapshot(&self) -> Vec<BoardEntry> {
        self.lock_state().entries().values().cloned().collect()
    }

    /// Receiver notified with the board revision after every accepted change.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.shared.revision_signal.subscribe()
    }
}

/// Title text shared by the board bubbles: `<key>[ r<revision>]`, then
/// `· deleted` or a non-open `· <status>`.
pub fn board_change_heading(
    key: &str,
    revision: Option<u64>,
    status: BoardStatus,
    deleted: bool,
) -> String {
    let mut heading = key.to_string();
    if let Some(revision) = revision {
        heading.push_str(&format!(" r{revision}"));
    }
    if deleted {
        heading.push_str(" · deleted");
    } else if status != BoardStatus::Open {
        heading.push_str(&format!(" · {}", status.as_str()));
    }
    heading
}

/// One-line display excerpt of an entry text: at most [`EXCERPT_MAX_CHARS`]
/// characters including the ellipsis, raw markdown kept.
pub fn board_excerpt(text: &str) -> String {
    if text.chars().count() <= EXCERPT_MAX_CHARS {
        return text.to_string();
    }
    let mut excerpt: String = text.chars().take(EXCERPT_MAX_CHARS - 1).collect();
    excerpt.push('…');
    excerpt
}

/// Forwards accepted board changes to the display and the session store.
pub struct BoardPublisher {
    ui_sender: tokio::sync::mpsc::Sender<crate::agent::UiUpdate>,
    store: Arc<Mutex<Option<crate::store::Store>>>,
}

impl BoardPublisher {
    pub fn new(
        ui_sender: tokio::sync::mpsc::Sender<crate::agent::UiUpdate>,
        store: Arc<Mutex<Option<crate::store::Store>>>,
    ) -> Self {
        Self { ui_sender, store }
    }
}

impl BoardObserver for BoardPublisher {
    fn board_changed(&self, change: &BoardChange) {
        let event = store_event_for_change(change);
        let update = crate::agent::UiUpdate::BoardChange {
            author: change.author,
            key: change.key.to_string(),
            revision: change.revision,
            status: change
                .entry
                .as_ref()
                .map_or(BoardStatus::Open, |entry| entry.status),
            deleted: change.entry.is_none(),
            text: change
                .entry
                .as_ref()
                .map_or_else(String::new, |entry| entry.text.clone()),
        };
        if let Err(error) = self.ui_sender.try_send(update) {
            tracing::warn!(%error, "dropping board change notification");
        }
        let store = self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(store) = store.as_ref() {
            store.record_event(event);
        }
    }
}

/// The persisted form of an accepted change.
pub fn store_event_for_change(change: &BoardChange) -> crate::store::StoreEvent {
    match &change.entry {
        Some(entry) => crate::store::StoreEvent::BoardWrite {
            version: crate::store::EVENT_VERSION,
            timestamp: change.timestamp.clone(),
            revision: change.revision,
            key: entry.key.to_string(),
            text: entry.text.clone(),
            author: change.author.to_string(),
            status: entry.status.as_str().to_string(),
            claimant: entry.claimant.map(|claimant| claimant.to_string()),
        },
        None => crate::store::StoreEvent::BoardDelete {
            version: crate::store::EVENT_VERSION,
            timestamp: change.timestamp.clone(),
            revision: change.revision,
            key: change.key.to_string(),
            author: change.author.to_string(),
        },
    }
}

#[cfg(test)]
mod tests;
