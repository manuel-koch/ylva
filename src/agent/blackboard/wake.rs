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

//! Wake rules of `board_wait`: one pure function decides from the board state
//! whether a wait is over, so every condition is testable without time.

use std::sync::Arc;

use tokio::sync::Notify;
use uuid::Uuid;

use super::{
    allowed_key_format, BoardAuthor, BoardEntry, BoardKey, BoardState, BoardStatus, RunEndReason,
    MAX_ENTRY_COUNT,
};

/// What a wait watches: one key, a literal key prefix, or a list of keys.
/// A listed key that does not exist yet behaves like a single missing key:
/// it wakes the wait once it is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitTarget {
    Key(String),
    Prefix(String),
    Keys(Vec<String>),
}

impl WaitTarget {
    fn matches(&self, entry: &BoardEntry) -> bool {
        self.matches_key(entry.key.as_str())
    }

    fn matches_key(&self, candidate: &str) -> bool {
        match self {
            WaitTarget::Key(key) => candidate == key,
            WaitTarget::Prefix(prefix) => candidate.starts_with(prefix.as_str()),
            WaitTarget::Keys(keys) => keys.iter().any(|key| key == candidate),
        }
    }
}

/// A validated wait request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitRequest {
    pub target: WaitTarget,
    /// Wake on a new revision only when the entry reached done or failed.
    pub until_final: bool,
    /// Consider changes strictly after this board revision, if supplied.
    pub since_revision: Option<u64>,
    /// Also wake once this run has ended, whatever the reason and even if it
    /// ended before the wait started.
    pub watch_run: Option<Uuid>,
}

/// Why a wait request was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WaitRequestError {
    #[error("give exactly one of `key`, `prefix` or `keys`, not several")]
    MultipleTargets,
    #[error("give exactly one of `key`, `prefix` or `keys` to wait on")]
    NoTarget,
    #[error("`keys` is empty; list at least one key")]
    EmptyKeys,
    #[error("`keys` lists {count} keys; at most {MAX_ENTRY_COUNT} are allowed")]
    TooManyKeys { count: usize },
    #[error(
        "invalid key '{key}' in `keys`: allowed format is {}",
        allowed_key_format()
    )]
    InvalidKey { key: String },
}

impl WaitRequest {
    pub fn new(
        key: Option<String>,
        prefix: Option<String>,
        keys: Option<Vec<String>>,
        until_final: bool,
    ) -> Result<Self, WaitRequestError> {
        let target = match (key, prefix, keys) {
            (Some(key), None, None) => WaitTarget::Key(key),
            (None, Some(prefix), None) => WaitTarget::Prefix(prefix),
            (None, None, Some(keys)) => {
                if keys.is_empty() {
                    return Err(WaitRequestError::EmptyKeys);
                }
                if keys.len() > MAX_ENTRY_COUNT {
                    return Err(WaitRequestError::TooManyKeys { count: keys.len() });
                }
                if let Some(invalid) = keys.iter().find(|key| BoardKey::parse(key).is_err()) {
                    return Err(WaitRequestError::InvalidKey {
                        key: invalid.clone(),
                    });
                }
                WaitTarget::Keys(keys)
            }
            (None, None, None) => return Err(WaitRequestError::NoTarget),
            _ => return Err(WaitRequestError::MultipleTargets),
        };
        Ok(Self {
            target,
            until_final,
            since_revision: None,
            watch_run: None,
        })
    }
}

/// Board counters at the start of a wait; only later events count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitBaseline {
    pub revision: u64,
    pub end_sequence: u64,
}

impl WaitBaseline {
    pub fn of(state: &BoardState) -> Self {
        Self {
            revision: state.revision(),
            end_sequence: state.end_sequence(),
        }
    }
}

/// A wait outcome and the board revision evaluated with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitResult {
    pub revision: u64,
    pub outcome: WaitOutcome,
}

/// Why a wait ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitOutcome {
    /// Matching entries changed after the baseline.
    Revision {
        entries: Vec<BoardEntry>,
        /// Matching removals since the baseline, including removed and recreated keys.
        deleted_keys: Vec<String>,
    },
    /// A waited key (or a key under the waited prefix) was deleted; this wakes
    /// even an `until_final` wait because the entry can no longer finish.
    Deleted {
        keys: Vec<String>,
    },
    /// The agent that last wrote a waited entry failed or was cancelled.
    WriterEnded {
        run_id: Uuid,
        reason: RunEndReason,
    },
    /// The claimant of a waited in_progress entry ended.
    ClaimantEnded {
        run_id: Uuid,
        reason: RunEndReason,
    },
    /// The run named by `until_run_ended` ended without a matching board change.
    WatchedRunEnded {
        run_id: Uuid,
        reason: RunEndReason,
    },
    /// The waiting agent received a message.
    MessageReceived,
    /// The board closed because the root agent ended or was cancelled.
    RootCancelled,
    Timeout,
}

impl WaitOutcome {
    /// The wire spelling of the outcome.
    pub fn as_str(&self) -> &'static str {
        match self {
            WaitOutcome::Revision { .. } => "revision",
            WaitOutcome::Deleted { .. } => "deleted",
            WaitOutcome::WriterEnded { .. } => "writer_ended",
            WaitOutcome::ClaimantEnded { .. } => "claimant_ended",
            WaitOutcome::WatchedRunEnded { .. } => "watched_run_ended",
            WaitOutcome::MessageReceived => "message_received",
            WaitOutcome::RootCancelled => "root_cancelled",
            WaitOutcome::Timeout => "timeout",
        }
    }
}

/// Returns already-final entries when starting a final-status wait.
pub fn evaluate_current_final(state: &BoardState, request: &WaitRequest) -> Option<WaitOutcome> {
    if !request.until_final || state.is_closed() {
        return None;
    }
    let entries: Vec<_> = state
        .entries()
        .values()
        .filter(|entry| request.target.matches(entry) && !entry.status.is_unfinished())
        .cloned()
        .collect();
    (!entries.is_empty()).then_some(WaitOutcome::Revision {
        entries,
        deleted_keys: Vec::new(),
    })
}

/// Decides whether the wait is over given the current `state`; `None` keeps
/// waiting. Timeout and message are decided by the caller.
pub fn evaluate(
    state: &BoardState,
    request: &WaitRequest,
    baseline: WaitBaseline,
) -> Option<WaitOutcome> {
    let matching: Vec<&BoardEntry> = state
        .entries()
        .values()
        .filter(|entry| request.target.matches(entry))
        .collect();

    let changed: Vec<BoardEntry> = matching
        .iter()
        .filter(|entry| entry.revision > baseline.revision)
        .filter(|entry| !request.until_final || !entry.status.is_unfinished())
        .map(|entry| (*entry).clone())
        .collect();
    let deleted_keys: Vec<String> = state
        .removals_after(baseline.revision)
        .filter(|key| request.target.matches_key(key.as_str()))
        .map(|key| key.to_string())
        .collect();
    if !changed.is_empty() {
        return Some(WaitOutcome::Revision {
            entries: changed,
            deleted_keys,
        });
    }
    if !deleted_keys.is_empty() {
        return Some(WaitOutcome::Deleted { keys: deleted_keys });
    }

    if state.is_closed() {
        return Some(WaitOutcome::RootCancelled);
    }

    // A claimant's end counts even from before the wait: the entry would
    // otherwise never change.
    for entry in &matching {
        if let (BoardStatus::InProgress, Some(BoardAuthor::Run(claimant))) =
            (entry.status, entry.claimant)
        {
            if let Some(end) = state.run_end(claimant) {
                return Some(WaitOutcome::ClaimantEnded {
                    run_id: claimant,
                    reason: end.reason,
                });
            }
        }
    }

    for entry in &matching {
        let BoardAuthor::Run(writer) = entry.author else {
            continue;
        };
        let Some(end) = state.run_end(writer) else {
            continue;
        };
        let failed_or_cancelled =
            matches!(end.reason, RunEndReason::Failed | RunEndReason::Cancelled);
        if end.sequence > baseline.end_sequence && failed_or_cancelled {
            return Some(WaitOutcome::WriterEnded {
                run_id: writer,
                reason: end.reason,
            });
        }
    }

    if let Some(run_id) = request.watch_run {
        if let Some(end) = state.run_end(run_id) {
            return Some(WaitOutcome::WatchedRunEnded {
                run_id,
                reason: end.reason,
            });
        }
    }
    None
}

/// Per-agent handle that ends that agent's running `board_wait` when the
/// agent receives a message. A message that arrives while no wait runs is
/// remembered once, so a wait started right after still ends at once and the
/// queued message is not held back for the whole timeout.
#[derive(Debug, Clone, Default)]
pub struct WaitInterrupt {
    notify: Arc<Notify>,
}

impl WaitInterrupt {
    pub fn fire(&self) {
        self.notify.notify_one();
    }

    /// Clears a stored message permit after the corresponding queue is drained.
    /// Callers must recheck the queue afterward to avoid losing a concurrent message.
    pub fn clear(&self) {
        use futures::FutureExt;
        let _ = self.notify.notified().now_or_never();
    }

    /// Resolves once a message arrived; cancel-safe.
    pub async fn interrupted(&self) {
        self.notify.notified().await;
    }
}
