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

//! `get_subagent_status`: report the progress of the agent's direct subagents.
//!
//! Like `spawn_subagent`, the call is resolved by the agent loop against its
//! `SubagentManager`; [`GetSubagentStatusCall::run`] is never invoked.

use futures::FutureExt;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::{Tool, ToolCall, ToolCallResult, ToolError, DEFAULT_TOOL_TIMEOUT_SECS};
use crate::sandbox::{ApprovalCheck, ApprovalVerdict, DecisionMaker, RuleOrigin};
use crate::subagent_manager::ChildProgressReport;

/// `get_subagent_status` arguments.
#[derive(Debug, Clone, JsonSchema, Deserialize)]
pub struct GetSubagentStatusArgs {
    /// The subagent's `run_id`. Omit to list every direct subagent.
    #[serde(default)]
    pub run_id: Option<String>,
}

pub struct GetSubagentStatusTool {
    auto_approve: Option<RuleOrigin>,
}

impl GetSubagentStatusTool {
    pub const NAME: &'static str = "get_subagent_status";
    const DEFAULT_APPROVAL_RULE: &'static str = "get_subagent_status.default";

    pub fn new(auto_approve: bool) -> Self {
        Self::with_approval_override(auto_approve.then_some(RuleOrigin::Programmatic))
    }

    pub(super) fn with_approval_override(auto_approve: Option<RuleOrigin>) -> Self {
        GetSubagentStatusTool { auto_approve }
    }
}

/// JSON for one subagent's progress, as returned to the model.
pub fn report_json(report: &ChildProgressReport) -> Value {
    let snapshot = &report.snapshot;
    let mut entry = serde_json::json!({
        "run_id": report.run_id.to_string(),
        "label": report.label,
        "state": snapshot.state.as_str(),
        "turn_count": snapshot.turn_count,
        "tool_call_count": snapshot.tool_call_count,
        "runtime_seconds": snapshot.runtime_seconds,
        "last_activity": snapshot.last_activity,
    });
    if snapshot.state.is_terminal() {
        entry["final_status"] = serde_json::json!(snapshot.final_status);
    }
    entry
}

/// Result text for a status call: the entry for `requested` (an error naming
/// the id when it is not a direct subagent) or the list of all direct
/// subagents.
pub fn status_result(
    requested: Option<&str>,
    reports: &[ChildProgressReport],
) -> Result<String, String> {
    match requested {
        Some(raw_run_id) => {
            let run_id = Uuid::parse_str(raw_run_id.trim())
                .map_err(|_| format!("run_id '{raw_run_id}' is not a valid UUID"))?;
            let report = reports
                .iter()
                .find(|report| report.run_id == run_id)
                .ok_or_else(|| format!("run_id {run_id} is not a direct subagent of this agent"))?;
            Ok(report_json(report).to_string())
        }
        None => Ok(serde_json::json!({
            "subagents": reports.iter().map(report_json).collect::<Vec<_>>()
        })
        .to_string()),
    }
}

pub struct GetSubagentStatusCall {
    id: Uuid,
    raw_arguments: Value,
}

impl Tool for GetSubagentStatusTool {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn description(&self) -> &str {
        "Use only to answer a user question or to diagnose a stuck subagent; never to wait. \
         Repeated calls are paced per parent and must not be a polling loop. Reports the progress \
         of your direct subagents: state (queued, running, waiting_for_reply, finished, failed, \
         cancelled), turn and tool-call counts, runtime in seconds, last activity and, for ended \
         runs, the final status. Pass `run_id` for one subagent or omit it to list all. Read-only."
    }

    fn input_schema(&self) -> schemars::Schema {
        crate::agent::tools::tool_schema_for::<GetSubagentStatusArgs>()
    }

    fn needs_approval(&self, _arguments: &Value) -> ApprovalCheck {
        if let Some(origin) = &self.auto_approve {
            ApprovalCheck::new(
                ApprovalVerdict::AutoApproved,
                DecisionMaker::Tool,
                origin.clone(),
            )
        } else {
            ApprovalCheck::tool(
                ApprovalVerdict::UserApprovalRequired,
                Self::DEFAULT_APPROVAL_RULE,
            )
        }
    }

    fn grant_subjects(&self, _arguments: &Value) -> crate::grants::GrantSubjects {
        crate::grants::GrantSubjects::Single(crate::grants::GrantSubject::Unconditional)
    }

    fn non_default_redacted_arguments(&self, arguments: &Value) -> Vec<(String, Value)> {
        self.non_default_arguments(arguments)
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect()
    }

    fn timeout_secs(&self) -> u64 {
        DEFAULT_TOOL_TIMEOUT_SECS
    }

    fn create_call(&self, id: Uuid, arguments: Value) -> Box<dyn ToolCall> {
        Box::new(GetSubagentStatusCall {
            id,
            raw_arguments: arguments,
        })
    }
}

impl ToolCall for GetSubagentStatusCall {
    fn id(&self) -> Uuid {
        self.id
    }

    fn name(&self) -> &str {
        GetSubagentStatusTool::NAME
    }

    fn arguments(&self) -> &Value {
        &self.raw_arguments
    }

    fn timeout_secs(&self) -> u64 {
        DEFAULT_TOOL_TIMEOUT_SECS
    }

    fn argument_order(&self, key: &str) -> usize {
        GetSubagentStatusTool::new(false).argument_order(key)
    }

    fn non_default_redacted_arguments(&self) -> Vec<(String, Value)> {
        GetSubagentStatusTool::new(false).non_default_redacted_arguments(&self.raw_arguments)
    }

    fn run(
        self: Box<Self>,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
        async move {
            Err(ToolError::failed(
                GetSubagentStatusTool::NAME,
                "get_subagent_status must be resolved by the agent loop against its \
                 SubagentManager; it cannot be executed as a standalone tool call",
            ))
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subagent_manager::{SubagentProgressSnapshot, SubagentState};

    fn report(state: SubagentState, final_status: Option<&str>) -> ChildProgressReport {
        ChildProgressReport {
            run_id: Uuid::new_v4(),
            label: "scan repo".to_string(),
            snapshot: SubagentProgressSnapshot {
                state,
                turn_count: 3,
                tool_call_count: 5,
                last_activity: Some("tool call: read".to_string()),
                final_status: final_status.map(str::to_string),
                runtime_seconds: 12,
            },
        }
    }

    #[test]
    fn schema_has_an_optional_run_id_and_description_names_the_states() {
        let tool = GetSubagentStatusTool::new(false);
        assert_eq!(tool.name(), "get_subagent_status");
        assert!(tool.description().contains("waiting_for_reply"));
        assert!(tool.validate_args(&serde_json::json!({})).is_ok());
        assert!(tool
            .validate_args(&serde_json::json!({"run_id": Uuid::nil().to_string()}))
            .is_ok());
        assert!(tool
            .validate_args(&serde_json::json!({"run_id": 3}))
            .is_err());
    }

    #[test]
    fn approval_follows_the_spawn_override() {
        assert_eq!(
            GetSubagentStatusTool::new(false)
                .needs_approval(&serde_json::json!({}))
                .verdict,
            ApprovalVerdict::UserApprovalRequired
        );
        assert_eq!(
            GetSubagentStatusTool::new(true)
                .needs_approval(&serde_json::json!({}))
                .verdict,
            ApprovalVerdict::AutoApproved
        );
    }

    #[test]
    fn listing_all_returns_every_report_with_final_status_only_when_terminal() {
        let running = report(SubagentState::Running, None);
        let finished = report(SubagentState::Finished, Some("success: done"));
        let text = status_result(None, &[running.clone(), finished.clone()]).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        let entries = value["subagents"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["state"], "running");
        assert_eq!(entries[0]["turn_count"], 3);
        assert_eq!(entries[0]["runtime_seconds"], 12);
        assert!(entries[0].get("final_status").is_none());
        assert_eq!(entries[1]["final_status"], "success: done");
    }

    #[test]
    fn single_lookup_returns_that_run() {
        let finished = report(SubagentState::Finished, Some("success: done"));
        let text = status_result(
            Some(&finished.run_id.to_string()),
            std::slice::from_ref(&finished),
        )
        .unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["run_id"], finished.run_id.to_string());
        assert_eq!(value["state"], "finished");
    }

    #[test]
    fn unknown_or_malformed_run_id_is_an_error_naming_the_id() {
        let unknown = Uuid::new_v4();
        let error = status_result(Some(&unknown.to_string()), &[]).unwrap_err();
        assert!(error.contains(&unknown.to_string()), "{error}");
        let error = status_result(Some("nope"), &[]).unwrap_err();
        assert!(error.contains("nope"), "{error}");
    }
}
