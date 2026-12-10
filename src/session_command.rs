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

//! Provider-independent session command orchestration.

use crate::cli::{ListFormat, SessionCommand};
use crate::exit_code::ExitCode;
use crate::store::{
    default_chats_root, project_key, session_is_live, MaintenanceAction, SessionSelection,
    SessionSummary, Store,
};
use crate::text_normalization::single_line_display;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{Date, OffsetDateTime, UtcOffset};

#[cfg(unix)]
mod export;
#[cfg(test)]
mod tests;

pub fn parse_date(value: &str) -> Result<OffsetDateTime, String> {
    let date_format = format_description!("[year]-[month]-[day]");
    if let Ok(date) = Date::parse(value, date_format) {
        if date
            .format(date_format)
            .expect("date format contains only date components")
            == value
        {
            return Ok(date.midnight().assume_utc());
        }
    }
    OffsetDateTime::parse(value, &Rfc3339)
        .map(|date| date.to_offset(UtcOffset::UTC))
        .map_err(|error| {
            format!("invalid date '{value}': expected YYYY-MM-DD or RFC 3339 with offset: {error}")
        })
}

pub fn run(
    command: &SessionCommand,
    output: &mut dyn Write,
    diagnostics: &mut dyn Write,
) -> anyhow::Result<u8> {
    let current_directory = std::env::current_dir()?.canonicalize()?;
    let chats_root = default_chats_root()?;
    let project_key = project_key(&current_directory);
    tracing::debug!(
        cwd = %current_directory.display(),
        chats_root = %chats_root.display(),
        project_key = %project_key,
        "resolved session store"
    );
    run_for_project(
        command,
        &chats_root,
        &project_key,
        &current_directory,
        output,
        diagnostics,
    )
}

/// How a listed session relates to its parent in the listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParentState {
    /// Root session, or a subagent whose parent is listed before it.
    Resolved,
    /// The parent session is missing or unreadable.
    Unavailable(uuid::Uuid),
    /// Malformed parent cycle without an available hierarchy root.
    Unresolved(uuid::Uuid),
}

/// One session to print, in final output order; shared by the text and JSON renderers.
#[derive(Debug)]
struct ListEntry<'a> {
    session: &'a SessionSummary,
    depth: usize,
    parent_state: ParentState,
}

fn list_entries<'a>(
    sessions: &'a [SessionSummary],
    include_subagents: bool,
    diagnostics: &mut dyn Write,
) -> std::io::Result<Vec<ListEntry<'a>>> {
    if !include_subagents {
        return Ok(sessions
            .iter()
            .filter(|session| session.parent_session.is_none())
            .map(|session| ListEntry {
                session,
                depth: 0,
                parent_state: ParentState::Resolved,
            })
            .collect());
    }
    let identities: BTreeSet<_> = sessions.iter().map(|session| session.session_id).collect();
    let mut subagents = BTreeMap::<_, Vec<_>>::new();
    for session in sessions {
        if let Some(parent) = session.parent_session {
            subagents.entry(parent).or_default().push(session);
        }
    }
    let roots = sessions.iter().filter(|session| {
        session
            .parent_session
            .is_none_or(|parent| !identities.contains(&parent))
    });
    let mut entries = Vec::with_capacity(sessions.len());
    let mut visited = BTreeSet::new();
    // Remaining entries cover malformed parent cycles without hiding transcripts.
    for root in roots.chain(sessions.iter()) {
        if visited.contains(&root.session_id) {
            continue;
        }
        let root_parent_state = match root.parent_session {
            Some(parent) if identities.contains(&parent) => {
                let warning = format!(
                    "session '{}' has no available hierarchy root; parent '{parent}'",
                    root.session_id
                );
                writeln!(diagnostics, "warning: {warning}")?;
                tracing::warn!(%warning, "unresolved session hierarchy");
                ParentState::Unresolved(parent)
            }
            Some(parent) => ParentState::Unavailable(parent),
            None => ParentState::Resolved,
        };
        let mut pending = vec![(root, usize::from(root.parent_session.is_some()))];
        while let Some((session, depth)) = pending.pop() {
            if !visited.insert(session.session_id) {
                continue;
            }
            entries.push(ListEntry {
                session,
                depth,
                parent_state: if session.session_id == root.session_id {
                    root_parent_state
                } else {
                    ParentState::Resolved
                },
            });
            if let Some(descendants) = subagents.get(&session.session_id) {
                pending.extend(
                    descendants
                        .iter()
                        .rev()
                        .map(|subagent| (*subagent, depth + 1)),
                );
            }
        }
    }
    Ok(entries)
}

/// `None` when liveness cannot be determined; the reason goes to diagnostics.
fn session_liveness(
    session: &SessionSummary,
    diagnostics: &mut dyn Write,
) -> std::io::Result<Option<bool>> {
    match session_is_live(&session.path, session.session_id) {
        Ok(live) => Ok(Some(live)),
        Err(error) => {
            let session_id = session.session_id;
            writeln!(
                diagnostics,
                "warning: cannot check whether session '{session_id}' is live: {error}"
            )?;
            tracing::warn!(%session_id, %error, "cannot check session liveness");
            Ok(None)
        }
    }
}

/// Own tool calls for subagent rows, rolled up over all descendants (also hidden ones) for roots.
/// `sessions` is the complete listing. Shared by the text and JSON renderers.
fn entry_tool_call_counts(
    sessions: &[SessionSummary],
    entries: &[ListEntry],
) -> Vec<BTreeMap<String, usize>> {
    let mut root_totals = SessionSummary::root_tool_call_counts(sessions);
    entries
        .iter()
        .map(|entry| {
            let session = entry.session;
            if session.parent_session.is_none() {
                root_totals.remove(&session.session_id).unwrap_or_default()
            } else {
                session.tool_call_counts.clone()
            }
        })
        .collect()
}

fn write_session_text(
    sessions: &[SessionSummary],
    entries: &[ListEntry],
    output: &mut dyn Write,
    diagnostics: &mut dyn Write,
) -> std::io::Result<()> {
    let tool_call_counts = entry_tool_call_counts(sessions, entries);
    for (entry, counts) in entries.iter().zip(tool_call_counts) {
        let session = entry.session;
        let marker = if entry.depth == 0 {
            String::new()
        } else {
            format!("{}+ ", "  ".repeat(entry.depth - 1))
        };
        let annotation = match entry.parent_state {
            ParentState::Resolved => String::new(),
            ParentState::Unavailable(parent) => format!(" [parent unavailable: {parent}]"),
            ParentState::Unresolved(parent) => format!(" [unresolved parent: {parent}]"),
        };
        let live_marker = if session_liveness(session, diagnostics)? == Some(true) {
            ", live"
        } else {
            ""
        };
        writeln!(
            output,
            "{} {}{} [turns: {}, tools: {}{live_marker}] {}{}",
            session.last_used_at,
            marker,
            session.session_id,
            session.user_turns,
            counts.values().sum::<usize>(),
            single_line_display(&session.title),
            annotation
        )?;
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct SessionListRecord {
    session_id: uuid::Uuid,
    title: String,
    last_used_at: String,
    created_at: String,
    has_messages: bool,
    parent_session_id: Option<uuid::Uuid>,
    depth: usize,
    live: Option<bool>,
    parent_unavailable: bool,
    user_turns: usize,
    tool_call_counts: BTreeMap<String, usize>,
}

/// `sessions` is the complete listing, so root rollups also cover hidden subagents.
fn write_session_json(
    sessions: &[SessionSummary],
    entries: &[ListEntry],
    output: &mut dyn Write,
    diagnostics: &mut dyn Write,
) -> std::io::Result<()> {
    let mut records = Vec::with_capacity(entries.len());
    for (entry, tool_call_counts) in entries
        .iter()
        .zip(entry_tool_call_counts(sessions, entries))
    {
        let session = entry.session;
        records.push(SessionListRecord {
            session_id: session.session_id,
            title: single_line_display(&session.title),
            last_used_at: session.last_used_at.clone(),
            created_at: session.created_at.clone(),
            has_messages: session.has_messages,
            parent_session_id: session.parent_session,
            depth: entry.depth,
            live: session_liveness(session, diagnostics)?,
            parent_unavailable: matches!(entry.parent_state, ParentState::Unavailable(_)),
            user_turns: session.user_turns,
            tool_call_counts,
        });
    }
    serde_json::to_writer(&mut *output, &records)?;
    writeln!(output)
}

fn run_for_project(
    command: &SessionCommand,
    chats_root: &std::path::Path,
    project_key: &str,
    #[cfg_attr(not(unix), allow(unused_variables))] launch_directory: &std::path::Path,
    output: &mut dyn Write,
    diagnostics: &mut dyn Write,
) -> anyhow::Result<u8> {
    match command {
        #[cfg(unix)]
        SessionCommand::Export(options) => export::run(
            options,
            chats_root,
            project_key,
            launch_directory,
            output,
            diagnostics,
        ),
        #[cfg(not(unix))]
        SessionCommand::Export(_) => {
            writeln!(diagnostics, "error: session export requires Unix")?;
            Ok(u8::from(ExitCode::UsageError))
        }
        SessionCommand::List {
            include_subagents,
            format,
        } => {
            let (mut sessions, warnings) =
                Store::list_sessions_with_diagnostics(chats_root, project_key)?;
            for warning in warnings {
                writeln!(diagnostics, "warning: {warning}")?;
                tracing::warn!(%warning, "unreadable session");
            }
            sessions.reverse();
            let entries = list_entries(&sessions, *include_subagents, diagnostics)?;
            match format {
                ListFormat::Text => write_session_text(&sessions, &entries, output, diagnostics)?,
                ListFormat::Json => write_session_json(&sessions, &entries, output, diagnostics)?,
            }
            Ok(0)
        }
        SessionCommand::Delete { selector, .. }
        | SessionCommand::Compress(selector)
        | SessionCommand::Decompress(selector) => {
            let selection = if matches!(command, SessionCommand::Delete { untitled: true, .. }) {
                SessionSelection::Untitled
            } else if let Some(before) = &selector.before {
                SessionSelection::Before(parse_date(before).map_err(anyhow::Error::msg)?)
            } else if selector.all {
                SessionSelection::All
            } else {
                SessionSelection::Ids(selector.session_ids.clone())
            };
            let action = match command {
                SessionCommand::Delete { .. } => MaintenanceAction::Delete,
                SessionCommand::Compress(_) => MaintenanceAction::Compress,
                _ => MaintenanceAction::Decompress,
            };
            let report = Store::maintain_sessions(
                chats_root,
                project_key,
                &selection,
                action,
                selector.dry_run,
            )?;
            for notice in report.notices {
                writeln!(output, "{notice}")?;
            }
            for failure in &report.failures {
                writeln!(diagnostics, "error: {failure}")?;
                tracing::error!(%failure, "session maintenance failed");
            }
            if report.failures.is_empty() {
                Ok(u8::from(ExitCode::Success))
            } else {
                Ok(u8::from(ExitCode::GeneralError))
            }
        }
    }
}
