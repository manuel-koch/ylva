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

use super::*;
use crate::subagent_manager::SubagentState;

/// Resolve an approved `get_subagent_status` call or `steer_subagent` call
/// immediately against `subagent_manager`. Like `spawn_subagent`, these never
/// run their own `ToolCall::run` because they need the manager.
pub(in crate::agent) async fn resolve_subagent_tool(
    pending: PendingTool,
    subagent_manager: &mut Option<crate::subagent_manager::SubagentManager>,
    context: &mut Context,
    ui_tx: &mpsc::Sender<UiUpdate>,
    own_run_id: Option<Uuid>,
) {
    let call_id = pending.call.id();
    let name = pending.call.name().to_string();
    let arguments = pending.call.arguments().clone();
    let content_sections = pending.call.pending_content_sections();
    let _ = ui_tx
        .send(UiUpdate::ToolStart {
            name: name.clone(),
            id: call_id,
            arguments: arguments.clone(),
            content_sections: content_sections.clone(),
            title_arguments: pending.call.title_arguments(),
            run_id: own_run_id,
        })
        .await;
    let started_at = std::time::Instant::now();
    let outcome = match subagent_manager.as_ref() {
        None => Err(format!(
            "{name} is unavailable: this agent has no subagents"
        )),
        Some(manager) if name == tools::steer_subagent::SteerSubagentTool::NAME => {
            steer_child(manager, &arguments).await
        }
        Some(manager) => tools::get_subagent_status::status_result(
            arguments.get("run_id").and_then(|value| value.as_str()),
            &manager.child_progress_reports(),
        ),
    };
    let duration = started_at.elapsed();
    match outcome {
        Ok(result) => {
            crate::run_report::record_tool_call(
                &name,
                crate::run_report::ToolCallOutcome::Completed,
            );
            context.push_tool_result(ToolResult {
                id: call_id,
                name,
                result: result.clone(),
                attachments: vec![],
                result_section_id: None,
                result_metadata: None,
                result_metadata_schema: None,
                summary: vec![],
                content_sections: content_sections.clone(),
                duration,
                duration_measured: true,
            });
            let _ = ui_tx
                .send(UiUpdate::ToolDone {
                    id: call_id,
                    name: pending.call.name().to_string(),
                    result_section: crate::tui_reducer_state::ResultSection::plain(result),
                    summary: vec![],
                    duration,
                    duration_available: true,
                    content_sections,
                    run_id: own_run_id,
                })
                .await;
        }
        Err(error) => {
            crate::run_report::record_tool_call(&name, crate::run_report::ToolCallOutcome::Failed);
            context.push_tool_error(
                call_id,
                name,
                error.clone(),
                None,
                false,
                duration,
                true,
                content_sections.clone(),
            );
            let _ = ui_tx
                .send(UiUpdate::ToolError {
                    id: call_id,
                    error,
                    duration,
                    duration_available: true,
                    content_sections,
                    run_id: own_run_id,
                })
                .await;
        }
    }
}

/// Deliver a `steer_subagent` message to a live direct child.
async fn steer_child(
    manager: &crate::subagent_manager::SubagentManager,
    arguments: &serde_json::Value,
) -> Result<String, String> {
    let raw_run_id = arguments
        .get("run_id")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    let run_id = Uuid::parse_str(raw_run_id.trim())
        .map_err(|_| format!("run_id '{raw_run_id}' is not a valid UUID"))?;
    let text = arguments
        .get("message")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    let report = manager
        .child_progress_report(run_id)
        .ok_or_else(|| format!("run_id {run_id} is not a direct subagent of this agent"))?;
    let state = report.snapshot.state;
    if state.is_terminal() {
        return Err(format!(
            "subagent {run_id} has already ended (state: {}); the message was not delivered",
            state.as_str()
        ));
    }
    let sender = manager.running_command_sender(run_id).ok_or_else(|| {
        format!(
            "subagent {run_id} has not started yet (state: {}); the message was not delivered",
            state.as_str()
        )
    })?;
    sender
        .send(AgentCommand::ParentMessage { text })
        .await
        .map_err(|_| {
            format!("subagent {run_id} has already ended; the message was not delivered")
        })?;
    Ok(tools::steer_subagent::delivered_result(
        run_id,
        state == SubagentState::WaitingForReply,
    ))
}
