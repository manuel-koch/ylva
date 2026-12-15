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

//! Opt-in live run report: one JSON file describing the current process run.
//!
//! When `YLVA_RUN_REPORT_PATH` is set, the file is atomically rewritten at
//! startup, after every completed model request and at exit, so an external
//! supervisor can read the run's turns, tokens and costs at any time. I/O
//! failures are logged and ignored; they never fail a run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use uuid::Uuid;

use crate::llm::RequestCost;

/// Environment variable naming the report file.
pub(crate) const RUN_REPORT_PATH_ENVIRONMENT_VARIABLE: &str = "YLVA_RUN_REPORT_PATH";

/// Cost total of one currency, as serialized in the report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ReportedCost {
    pub amount: f64,
    pub currency: String,
}

/// How a tool call ended. A call cancelled mid-run counts as failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolCallOutcome {
    Completed,
    Failed,
    /// Refused by the user, a policy or the batch limits, never executed.
    Denied,
}

/// Outcome counts of the calls to one tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct ToolCallCounts {
    pub total: u64,
    pub completed: u64,
    pub failed: u64,
    pub denied: u64,
}

/// Flat JSON document written to the report file. Fields are only ever added.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct RunReport {
    pub session_id: Uuid,
    pub started_at: String,
    pub updated_at: String,
    /// `None` (JSON `null`) while the run is active.
    pub exit_code: Option<u8>,
    pub turns: u64,
    /// All tool calls that reached an outcome: completed, failed or denied.
    pub tool_calls: u64,
    pub tool_calls_completed: u64,
    pub tool_calls_failed: u64,
    pub tool_calls_denied: u64,
    pub tool_calls_by_name: BTreeMap<String, ToolCallCounts>,
    pub estimated_input_tokens: u64,
    pub reported_input_tokens: Option<u64>,
    pub reported_output_tokens: Option<u64>,
    pub reported_reasoning_tokens: Option<u64>,
    /// Omitted until a request reports a cost: absence means unknown, not zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub costs: Option<Vec<ReportedCost>>,
    /// The final board contents; omitted when no board is attached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<serde_json::Value>,
}

/// Token usage one model request reported, `None` where the provider sent none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ReportedUsage {
    pub input_tokens: Option<usize>,
    pub output_tokens: Option<usize>,
    pub reasoning_tokens: Option<usize>,
    pub cached_input_tokens: Option<usize>,
}

/// Accumulates run-wide counters and writes them to one target file.
#[derive(Debug)]
struct RunReportRecorder {
    target: PathBuf,
    report: RunReport,
    /// Read at every write so the report always carries the current board.
    board_source: Option<crate::agent::blackboard::Blackboard>,
}

impl RunReportRecorder {
    fn new(target: PathBuf, session_id: Uuid) -> Self {
        let now = crate::unix_time::current_utc_timestamp();
        Self {
            target,
            report: RunReport {
                session_id,
                started_at: now.clone(),
                updated_at: now,
                exit_code: None,
                turns: 0,
                tool_calls: 0,
                tool_calls_completed: 0,
                tool_calls_failed: 0,
                tool_calls_denied: 0,
                tool_calls_by_name: BTreeMap::new(),
                estimated_input_tokens: 0,
                reported_input_tokens: None,
                reported_output_tokens: None,
                reported_reasoning_tokens: None,
                costs: None,
                board: None,
            },
            board_source: None,
        }
    }

    fn record_tool_call(&mut self, tool_name: &str, outcome: ToolCallOutcome) {
        let report = &mut self.report;
        let per_tool = report
            .tool_calls_by_name
            .entry(tool_name.to_string())
            .or_default();
        per_tool.total += 1;
        report.tool_calls += 1;
        let (tool_counter, run_counter) = match outcome {
            ToolCallOutcome::Completed => {
                (&mut per_tool.completed, &mut report.tool_calls_completed)
            }
            ToolCallOutcome::Failed => (&mut per_tool.failed, &mut report.tool_calls_failed),
            ToolCallOutcome::Denied => (&mut per_tool.denied, &mut report.tool_calls_denied),
        };
        *tool_counter += 1;
        *run_counter += 1;
    }

    fn record_model_request(&mut self, estimated_input_tokens: usize, usage: ReportedUsage) {
        let report = &mut self.report;
        report.estimated_input_tokens = report
            .estimated_input_tokens
            .saturating_add(estimated_input_tokens as u64);
        for (total, reported) in [
            (&mut report.reported_input_tokens, usage.input_tokens),
            (&mut report.reported_output_tokens, usage.output_tokens),
            (
                &mut report.reported_reasoning_tokens,
                usage.reasoning_tokens,
            ),
        ] {
            if let Some(tokens) = reported {
                *total = Some(total.unwrap_or(0).saturating_add(tokens as u64));
            }
        }
    }

    fn write(&mut self, costs: &[RequestCost]) {
        self.report.updated_at = crate::unix_time::current_utc_timestamp();
        self.report.board = self
            .board_source
            .as_ref()
            .map(|board| board.display_snapshot().to_json());
        self.report.costs = (!costs.is_empty()).then(|| {
            costs
                .iter()
                .map(|cost| ReportedCost {
                    amount: cost.amount,
                    currency: cost.currency.clone(),
                })
                .collect()
        });
        if let Err(error) = write_atomically(&self.target, &self.report) {
            tracing::warn!(path = %self.target.display(), %error, "failed to write run report");
        }
    }
}

/// Serialize to a temporary file next to `target`, then `rename` it over
/// `target`, so a reader never observes a partial file.
fn write_atomically(target: &Path, report: &RunReport) -> std::io::Result<()> {
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let file_name = target.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no file name")
    })?;
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(file_name);
    temporary_name.push(format!(".{}.tmp", std::process::id()));
    let temporary_path = parent.join(temporary_name);
    let mut serialized = serde_json::to_vec_pretty(report).map_err(std::io::Error::other)?;
    serialized.push(b'\n');
    let result = std::fs::write(&temporary_path, serialized)
        .and_then(|()| std::fs::rename(&temporary_path, target));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary_path);
    }
    result
}

/// Resolve the report path once; a relative path is anchored at `current_directory`.
fn resolve_report_path(
    lookup: impl FnOnce(&str) -> Option<std::ffi::OsString>,
    current_directory: &Path,
) -> Option<PathBuf> {
    let value = lookup(RUN_REPORT_PATH_ENVIRONMENT_VARIABLE).filter(|value| !value.is_empty())?;
    Some(current_directory.join(PathBuf::from(value)))
}

static PROCESS_RECORDER: Mutex<Option<RunReportRecorder>> = Mutex::new(None);

fn with_recorder(action: impl FnOnce(&mut RunReportRecorder)) {
    let mut guard = PROCESS_RECORDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(recorder) = guard.as_mut() {
        action(recorder);
    }
}

/// Make the report carry `board`'s contents from the next write on; a later
/// root (for example after `/clear`) replaces the previous one.
pub(crate) fn attach_board(board: crate::agent::blackboard::Blackboard) {
    with_recorder(|recorder| recorder.board_source = Some(board));
}

fn write_with_process_costs(recorder: &mut RunReportRecorder) {
    recorder.write(&crate::llm::CostLedger::process().totals());
}

/// Enable the report for this process when the environment variable is set and
/// write the startup report. Call once, after the session store opened.
pub(crate) fn start(session_id: Uuid) {
    let current_directory = std::env::current_dir().unwrap_or_default();
    let Some(target) = resolve_report_path(|name| std::env::var_os(name), &current_directory)
    else {
        return;
    };
    let mut recorder = RunReportRecorder::new(target, session_id);
    write_with_process_costs(&mut recorder);
    *PROCESS_RECORDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(recorder);
}

/// Count one completed model request (root, subagent, compaction or title) and
/// refresh the report. Call after the request's cost reached the ledger.
pub(crate) fn record_model_request(estimated_input_tokens: usize, usage: ReportedUsage) {
    with_recorder(|recorder| {
        recorder.record_model_request(estimated_input_tokens, usage);
        write_with_process_costs(recorder);
    });
}

/// Count one completed turn of the root agent or a subagent.
pub(crate) fn record_turn_completed() {
    with_recorder(|recorder| recorder.report.turns += 1);
}

/// Count one tool call of the root agent or a subagent that reached `outcome`.
pub(crate) fn record_tool_call(tool_name: &str, outcome: ToolCallOutcome) {
    with_recorder(|recorder| recorder.record_tool_call(tool_name, outcome));
}

/// Write the final report with the run's exit code.
pub(crate) fn finish(exit_code: u8) {
    with_recorder(|recorder| {
        recorder.report.exit_code = Some(exit_code);
        write_with_process_costs(recorder);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn tool_calls_are_counted_in_total_and_per_tool_by_outcome() {
        let mut recorder = RunReportRecorder::new(PathBuf::from("unused.json"), Uuid::nil());
        recorder.record_tool_call("bash", ToolCallOutcome::Completed);
        recorder.record_tool_call("bash", ToolCallOutcome::Failed);
        recorder.record_tool_call("bash", ToolCallOutcome::Denied);
        recorder.record_tool_call("read", ToolCallOutcome::Completed);

        let report = &recorder.report;
        assert_eq!(
            (
                report.tool_calls,
                report.tool_calls_completed,
                report.tool_calls_failed,
                report.tool_calls_denied
            ),
            (4, 2, 1, 1)
        );
        assert_eq!(
            report.tool_calls_by_name["bash"],
            ToolCallCounts {
                total: 3,
                completed: 1,
                failed: 1,
                denied: 1
            }
        );
        assert_eq!(report.tool_calls_by_name["read"].total, 1);
    }

    use super::*;

    fn read_report(path: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(path).expect("report file")).expect("valid JSON")
    }

    #[test]
    fn unset_or_empty_variable_resolves_to_no_path() {
        let directory = Path::new("/home/user");
        assert_eq!(resolve_report_path(|_| None, directory), None);
        assert_eq!(resolve_report_path(|_| Some("".into()), directory), None);
    }

    #[test]
    fn relative_path_resolves_against_the_current_directory() {
        let resolved =
            resolve_report_path(|_| Some("out/report.json".into()), Path::new("/home/user"));
        assert_eq!(resolved, Some(PathBuf::from("/home/user/out/report.json")));
        let absolute = resolve_report_path(|_| Some("/tmp/r.json".into()), Path::new("/home/user"));
        assert_eq!(absolute, Some(PathBuf::from("/tmp/r.json")));
    }

    #[test]
    fn rewrite_is_atomic_and_leaves_no_temporary_file() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let target = directory.path().join("nested/report.json");
        let mut recorder = RunReportRecorder::new(target.clone(), Uuid::nil());
        recorder.write(&[]);
        recorder.report.turns = 3;
        recorder.write(&[]);
        assert_eq!(read_report(&target)["turns"], 3);
        let entries: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("report.json")]);
    }

    #[test]
    fn unknown_values_are_null_or_omitted_never_zero() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let target = directory.path().join("report.json");
        let mut recorder = RunReportRecorder::new(target.clone(), Uuid::nil());
        recorder.record_model_request(10, ReportedUsage::default());
        recorder.write(&[]);
        let report = read_report(&target);
        assert!(report["exit_code"].is_null());
        assert!(report["reported_input_tokens"].is_null());
        assert!(report["reported_output_tokens"].is_null());
        assert!(report["reported_reasoning_tokens"].is_null());
        assert!(report.get("costs").is_none());
        assert_eq!(report["estimated_input_tokens"], 10);
    }

    #[test]
    fn reported_values_accumulate_across_requests_and_costs_are_listed() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let target = directory.path().join("report.json");
        let mut recorder = RunReportRecorder::new(target.clone(), Uuid::nil());
        let usage = ReportedUsage {
            input_tokens: Some(5),
            output_tokens: Some(7),
            reasoning_tokens: None,
            cached_input_tokens: None,
        };
        recorder.record_model_request(4, usage);
        recorder.record_model_request(6, usage);
        recorder.write(&[RequestCost::new(0.5, "USD")]);
        let report = read_report(&target);
        assert_eq!(report["estimated_input_tokens"], 10);
        assert_eq!(report["reported_input_tokens"], 10);
        assert_eq!(report["reported_output_tokens"], 14);
        assert!(report["reported_reasoning_tokens"].is_null());
        assert_eq!(report["costs"][0]["amount"], 0.5);
        assert_eq!(report["costs"][0]["currency"], "USD");
    }

    #[test]
    fn an_attached_board_is_written_as_revision_and_entries() {
        use crate::agent::blackboard::{Blackboard, BoardAuthor, BoardKey, BoardOperation};

        let directory = tempfile::tempdir().expect("temporary directory");
        let target = directory.path().join("report.json");
        let mut recorder = RunReportRecorder::new(target.clone(), Uuid::nil());
        recorder.write(&[]);
        assert!(read_report(&target).get("board").is_none());

        let board = Blackboard::default();
        board
            .apply(
                BoardAuthor::Root,
                BoardOperation::Set {
                    key: BoardKey::parse("plan").unwrap(),
                    text: "steps".to_string(),
                },
            )
            .unwrap();
        recorder.board_source = Some(board);
        recorder.write(&[]);
        let report = read_report(&target);
        assert_eq!(report["board"]["revision"], 1);
        assert_eq!(report["board"]["entries"][0]["key"], "plan");
        assert_eq!(report["board"]["entries"][0]["text"], "steps");
        assert_eq!(report["board"]["entries"][0]["status"], "open");
    }

    #[test]
    fn unwritable_target_is_ignored() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let blocker = directory.path().join("blocker");
        std::fs::write(&blocker, "file").unwrap();
        let mut recorder = RunReportRecorder::new(blocker.join("report.json"), Uuid::nil());
        recorder.write(&[]);
        assert!(!blocker.join("report.json").exists());
    }
}
