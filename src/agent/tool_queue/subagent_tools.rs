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

/// Delay before the next poll of one parent conversation: grows by one rung
/// per poll that returned nothing new and restarts after one that did.
const POLL_INTERVAL_LADDER: [Duration; 5] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
    Duration::from_secs(60),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum PollKind {
    Status,
    Board,
}

impl PollKind {
    fn of_tool(name: &str) -> Option<Self> {
        if name == tools::get_subagent_status::GetSubagentStatusTool::NAME {
            Some(Self::Status)
        } else if name == tools::board_read::BoardReadTool::NAME {
            Some(Self::Board)
        } else {
            None
        }
    }
}

/// The calling conversation owns this pacer, shared by `get_subagent_status`
/// and `board_read` and by every status target.
#[derive(Default)]
pub(in crate::agent) struct PollPacing {
    last_poll: Option<tokio::time::Instant>,
    step: usize,
    last_status_fingerprint: Option<String>,
    last_board_fingerprint: Option<String>,
    pending: Option<DelayedPoll>,
}

struct DelayedPoll {
    call: PendingTool,
    deadline: tokio::time::Instant,
    started_at: std::time::Instant,
}

impl PollPacing {
    fn record_poll(&mut self, kind: PollKind, fingerprint: String) {
        let previous = match kind {
            PollKind::Status => &mut self.last_status_fingerprint,
            PollKind::Board => &mut self.last_board_fingerprint,
        };
        let changed = previous
            .as_ref()
            .is_some_and(|earlier| *earlier != fingerprint);
        *previous = Some(fingerprint);
        if changed {
            self.step = 0;
        } else if self.last_poll.is_some() {
            self.step = (self.step + 1).min(POLL_INTERVAL_LADDER.len() - 1);
        }
        self.last_poll = Some(tokio::time::Instant::now());
    }

    pub(in crate::agent) fn deadline(&self) -> Option<tokio::time::Instant> {
        self.pending.as_ref().map(|pending| pending.deadline)
    }

    pub(in crate::agent) fn is_waiting(&self) -> bool {
        self.pending.is_some()
    }

    pub(in crate::agent) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(in crate::agent) async fn start(
        &mut self,
        pending: PendingTool,
        subagent_manager: &mut Option<crate::subagent_manager::SubagentManager>,
        context: &mut Context,
        ui_tx: &mpsc::Sender<UiUpdate>,
        own_run_id: Option<Uuid>,
    ) -> bool {
        let now = tokio::time::Instant::now();
        if let Some(deadline) = self
            .last_poll
            .map(|last| last + POLL_INTERVAL_LADDER[self.step])
            .filter(|deadline| *deadline > now)
        {
            let started_at = std::time::Instant::now();
            send_subagent_tool_start(&pending, ui_tx, own_run_id).await;
            self.pending = Some(DelayedPoll {
                call: pending,
                deadline,
                started_at,
            });
            true
        } else {
            send_subagent_tool_start(&pending, ui_tx, own_run_id).await;
            resolve_started_subagent_tool(
                pending,
                subagent_manager,
                context,
                ui_tx,
                own_run_id,
                std::time::Instant::now(),
                Some(&mut *self),
            )
            .await;
            false
        }
    }

    pub(in crate::agent) async fn finish(
        &mut self,
        subagent_manager: &mut Option<crate::subagent_manager::SubagentManager>,
        context: &mut Context,
        ui_tx: &mpsc::Sender<UiUpdate>,
        own_run_id: Option<Uuid>,
    ) {
        if let Some(pending) = self.pending.take() {
            resolve_started_subagent_tool(
                pending.call,
                subagent_manager,
                context,
                ui_tx,
                own_run_id,
                pending.started_at,
                Some(&mut *self),
            )
            .await;
        }
    }

    pub(in crate::agent) async fn cancel(
        &mut self,
        context: &mut Context,
        ui_tx: &mpsc::Sender<UiUpdate>,
        own_run_id: Option<Uuid>,
    ) {
        if let Some(pending) = self.pending.take() {
            let id = pending.call.call.id();
            let name = pending.call.call.name().to_string();
            let sections = pending.call.call.pending_content_sections();
            let duration = pending.started_at.elapsed();
            let error = format!("Tool '{name}' was cancelled by the user");
            crate::run_report::record_tool_call(&name, crate::run_report::ToolCallOutcome::Failed);
            context.push_tool_error(
                id,
                name,
                error.clone(),
                None,
                false,
                duration,
                true,
                sections.clone(),
            );
            let _ = ui_tx
                .send(UiUpdate::ToolError {
                    id,
                    error,
                    duration,
                    duration_available: true,
                    content_sections: sections,
                    run_id: own_run_id,
                })
                .await;
        }
    }
}

async fn send_subagent_tool_start(
    pending: &PendingTool,
    ui_tx: &mpsc::Sender<UiUpdate>,
    own_run_id: Option<Uuid>,
) {
    let _ = ui_tx
        .send(UiUpdate::ToolStart {
            name: pending.call.name().to_string(),
            id: pending.call.id(),
            arguments: pending.call.arguments().clone(),
            content_sections: pending.call.pending_content_sections(),
            title_arguments: pending.call.title_arguments(),
            run_id: own_run_id,
        })
        .await;
}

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
    send_subagent_tool_start(&pending, ui_tx, own_run_id).await;
    resolve_started_subagent_tool(
        pending,
        subagent_manager,
        context,
        ui_tx,
        own_run_id,
        std::time::Instant::now(),
        None,
    )
    .await;
}

async fn resolve_started_subagent_tool(
    pending: PendingTool,
    subagent_manager: &mut Option<crate::subagent_manager::SubagentManager>,
    context: &mut Context,
    ui_tx: &mpsc::Sender<UiUpdate>,
    own_run_id: Option<Uuid>,
    started_at: std::time::Instant,
    pacing: Option<&mut PollPacing>,
) {
    let call_id = pending.call.id();
    let name = pending.call.name().to_string();
    let done_name = name.clone();
    let arguments = pending.call.arguments().clone();
    let mut content_sections = pending.call.pending_content_sections();
    // `board_read` shows its entries as sections, so the JSON result is hidden.
    let mut board_read_summary = None;
    let outcome = if name == tools::board_read::BoardReadTool::NAME {
        match pending.call.run(CancellationToken::new()).await {
            Ok(result) => {
                content_sections.extend(result.content_sections());
                board_read_summary = Some(result.display_summary());
                Ok(result.text())
            }
            Err(error) => Err(error.to_string()),
        }
    } else {
        match subagent_manager.as_ref() {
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
        }
    };
    if let (Some(pacing), Some(kind)) = (pacing, PollKind::of_tool(&name)) {
        pacing.record_poll(kind, poll_fingerprint(kind, &arguments, &outcome));
    }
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
                result_section_id: board_read_summary
                    .as_ref()
                    .map(|_| crate::tui_reducer_state::result_section_ids::HIDDEN.to_string()),
                result_metadata: None,
                result_metadata_schema: None,
                summary: board_read_summary.clone().unwrap_or_default(),
                content_sections: content_sections.clone(),
                duration,
                duration_measured: true,
            });
            let _ = ui_tx
                .send(UiUpdate::ToolDone {
                    id: call_id,
                    name: done_name,
                    result_section: match &board_read_summary {
                        Some(_) => crate::tui_reducer_state::ResultSection {
                            id: crate::tui_reducer_state::result_section_ids::HIDDEN.to_string(),
                            content: String::new(),
                        },
                        None => crate::tui_reducer_state::ResultSection::plain(result),
                    },
                    summary: board_read_summary.unwrap_or_default(),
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

/// What a poll returned, reduced to what counts as new information: a status
/// snapshot without elapsed runtime, a board read with its selector.
fn poll_fingerprint(
    kind: PollKind,
    arguments: &serde_json::Value,
    outcome: &Result<String, String>,
) -> String {
    let text = match outcome {
        Ok(text) | Err(text) => text,
    };
    match kind {
        PollKind::Board => format!("{arguments}\n{text}"),
        PollKind::Status => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(mut snapshot) => {
                remove_runtime_seconds(&mut snapshot);
                snapshot.to_string()
            }
            Err(_) => text.clone(),
        },
    }
}

fn remove_runtime_seconds(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove("runtime_seconds");
            map.values_mut().for_each(remove_runtime_seconds);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(remove_runtime_seconds),
        _ => {}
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
