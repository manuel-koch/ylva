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

impl RunState {
    /// Take the terminal record only for the call that actually finished.
    /// A stale terminal event must not clear a newer call's cancellation state.
    fn take_running_tool(&mut self, id: Uuid) -> Option<RunningTool> {
        let matches = self
            .active_tool
            .as_ref()
            .is_some_and(|running| running.id == id);
        if matches {
            self.active_tool.take()
        } else {
            None
        }
    }

    fn abort_error_message(name: &str, reason: &str) -> String {
        if reason.is_empty() {
            format!("Tool '{name}' was aborted by the user.")
        } else {
            format!("Tool '{name}' was aborted by the user: {reason}")
        }
    }

    fn run_stop_error_message(name: &str) -> String {
        format!("Tool '{name}' was cancelled because the run was stopped.")
    }

    /// Shared terminal handling for a cooperative `ToolError` and the drop
    /// fallback's `ToolKilled`. A user abort always becomes one failed tool
    /// result and continues the batch; a run stop writes its owed result and
    /// preserves the existing idle/no-re-request behavior.
    #[expect(clippy::too_many_arguments)]
    async fn handle_terminal_tool_failure(
        &mut self,
        id: Uuid,
        name: String,
        error: String,
        output: Option<String>,
        is_output_truncated: bool,
        duration: std::time::Duration,
        duration_measured: bool,
        content_sections: Vec<tools::Section>,
        killed: bool,
    ) {
        let running = self.take_running_tool(id);
        let cancel_reason = running
            .as_ref()
            .and_then(|running| running.cancel_reason.clone());
        // `enforce_complete_delivery` can replace a terminal result with a
        // delivery failure, but it must not discard the cancellation reason
        // that identifies this exact call's user abort or run stop.
        let name = running
            .as_ref()
            .map_or(name, |running| running.name.clone());
        match cancel_reason {
            Some(CancelReason::UserAbort { reason }) => {
                let error = Self::abort_error_message(&name, &reason);
                tracing::info!(tool = %name, tool_call_id = %id, "tool aborted by user");
                crate::run_report::record_tool_call(
                    &name,
                    crate::run_report::ToolCallOutcome::Failed,
                );
                self.context.push_tool_error(
                    id,
                    name,
                    error.clone(),
                    output.as_deref(),
                    is_output_truncated,
                    duration,
                    duration_measured,
                    content_sections.clone(),
                );
                let _ = self
                    .ui_tx
                    .send(UiUpdate::ToolError {
                        id,
                        error,
                        duration,
                        duration_available: duration_measured,
                        content_sections,
                        run_id: self.own_run_id,
                    })
                    .await;
                self.context.flush_deferred_harness_notices(
                    &self.registry.schemas(),
                    self.engine.effective_context_length(),
                );
                self.advance_tool_queue(true).await;
            }
            Some(CancelReason::RunStop) | None if killed => {
                crate::run_report::record_tool_call(
                    &name,
                    crate::run_report::ToolCallOutcome::Failed,
                );
                let stop_error = Self::run_stop_error_message(&name);
                self.context.push_tool_error(
                    id,
                    name,
                    stop_error,
                    output.as_deref(),
                    is_output_truncated,
                    duration,
                    duration_measured,
                    content_sections.clone(),
                );
                tracing::info!(%id, "tool killed; agent returning to idle");
                self.pending_tools.clear();
                self.context.flush_deferred_harness_notices(
                    &self.registry.schemas(),
                    self.engine.effective_context_length(),
                );
                let _ = self
                    .ui_tx
                    .send(UiUpdate::ToolKilled {
                        id,
                        run_id: self.own_run_id,
                    })
                    .await;
                self.mode = AgentMode::Idle;
            }
            Some(CancelReason::RunStop) => {
                crate::run_report::record_tool_call(
                    &name,
                    crate::run_report::ToolCallOutcome::Failed,
                );
                let stop_error = Self::run_stop_error_message(&name);
                self.context.push_tool_error(
                    id,
                    name,
                    stop_error,
                    output.as_deref(),
                    is_output_truncated,
                    duration,
                    duration_measured,
                    content_sections.clone(),
                );
                self.pending_tools.clear();
                self.context.flush_deferred_harness_notices(
                    &self.registry.schemas(),
                    self.engine.effective_context_length(),
                );
                let _ = self
                    .ui_tx
                    .send(UiUpdate::ToolError {
                        id,
                        error,
                        duration,
                        duration_available: duration_measured,
                        content_sections,
                        run_id: self.own_run_id,
                    })
                    .await;
                self.mode = AgentMode::Idle;
            }
            None => {
                let allowance = tool_output_token_limit(
                    &name,
                    &self.context,
                    &self.registry.schemas(),
                    self.engine.effective_context_length(),
                    &queued_tool_names(&self.pending_tools, 0),
                );
                tracing::error!(
                    tool = %name,
                    tool_call_id = %id,
                    error = %error,
                    "tool failed"
                );
                crate::run_report::record_tool_call(
                    &name,
                    crate::run_report::ToolCallOutcome::Failed,
                );
                self.context.push_tool_error(
                    id,
                    name,
                    error.clone(),
                    output.as_deref(),
                    is_output_truncated,
                    duration,
                    duration_measured,
                    content_sections.clone(),
                );
                if let Some(allowance) = allowance {
                    self.context.limit_last_model_message(allowance);
                }
                let _ = self
                    .ui_tx
                    .send(UiUpdate::ToolError {
                        id,
                        error,
                        duration,
                        duration_available: duration_measured,
                        content_sections,
                        run_id: self.own_run_id,
                    })
                    .await;
                if self.compaction.schedule_summary(
                    &self.context,
                    self.engine.as_ref(),
                    &self.registry.schemas(),
                    self.generation,
                ) {
                    let _ = self
                        .ui_tx
                        .send(UiUpdate::Notice {
                            text: "Started background context compaction.".to_string(),
                            run_id: self.own_run_id,
                        })
                        .await;
                }
                self.advance_tool_queue(true).await;
            }
        }
    }

    pub(super) fn enforce_complete_delivery(&self, event: AgentEvent) -> AgentEvent {
        match event {
            AgentEvent::ToolDone {
                id,
                ref name,
                ref result,
                requires_complete_delivery: true,
                ref result_metadata,
                ref result_metadata_schema,
                duration,
                duration_measured,
                ..
            } if tool_output_token_limit(
                name,
                &self.context,
                &self.registry.schemas(),
                self.engine.effective_context_length(),
                &queued_tool_names(&self.pending_tools, 0),
            ).is_some_and(|allowance| !crate::agent::context::complete_result_fits(
                id, name, result, result_metadata.clone(), result_metadata_schema.clone(), duration_measured.then_some(duration), allowance,
            )) => AgentEvent::ToolError {
                id,
                name: name.clone(),
                error: format!("Tool '{name}' failed: complete result exceeds the current result allowance; no instructions were delivered"),
                output: None,
                is_output_truncated: false,
                duration,
                duration_measured,
                content_sections: Vec::new(),
            },
            other => other,
        }
    }

    pub(super) async fn handle_agent_event(
        &mut self,
        event_generation: u64,
        event: AgentEvent,
    ) -> LoopControl {
        if self.session_switch_frozen {
            tracing::debug!("ignoring agent event while session replacement is frozen");
            return LoopControl::PollAgain;
        }
        if event_generation != self.generation {
            tracing::debug!(
                event_generation,
                generation = self.generation,
                "dropping stale agent event from a superseded generation \
                                     (likely produced before an AgentCommand::ClearContext)"
            );
            return LoopControl::PollAgain;
        }
        // Rejection uses the ordinary error path before success persistence.
        match self.enforce_complete_delivery(event) {
            AgentEvent::StreamDone { partial } => {
                self.current_cancel = None;
                self.context
                    .push_assistant(partial, AssistantStatus::Complete);
                crate::run_report::record_turn_completed();
                if let Some(link) = &self.parent_link {
                    link.progress.record_turn();
                }
                // Signal the driver only after the completed
                // assistant message has entered Context and
                // the session store. This ordering lets
                // out-of-band consumers safely inspect the
                // committed turn.
                let _ = self.ui_tx.send(UiUpdate::StreamDone).await;
                // A model switch staged before a queued steer takes effect
                // before that steer reaches the transcript.
                if !self.pending_steers.is_empty() {
                    self.apply_pending_model_changes().await;
                }
                let injected = inject_pending_steers(&mut self.pending_steers, &mut self.context);
                if let Some(interrupt) = &self.wait_interrupt {
                    interrupt.clear();
                }
                if injected.harness_notice {
                    let _ = self
                        .ui_tx
                        .send(UiUpdate::AgentMessagesCommitted {
                            run_id: self.own_run_id,
                        })
                        .await;
                }
                if injected.any() {
                    self.pending_subagent_finish_reprompt = false;
                    if injected.user_steer {
                        let _ = self
                            .ui_tx
                            .send(UiUpdate::SteerApplied {
                                run_id: self.own_run_id,
                            })
                            .await;
                    }
                    // A re-prompt caused only by another agent's message
                    // counts against the iteration budget like any other
                    // harness-initiated re-prompt, so two agents cannot
                    // message each other forever.
                    let cap_exceeded = !injected.user_steer
                        && bump_and_check_iteration_cap(
                            &mut self.iterations,
                            self.max_tool_iterations,
                            &mut self.context,
                            &mut self.mode,
                            &self.ui_tx,
                            self.own_run_id,
                            &mut self.iteration_cap_exceeded,
                        )
                        .await;
                    if !cap_exceeded {
                        self.mode = AgentMode::Streaming;
                        self.start_request();
                    }
                } else if self.pending_subagent_finish_reprompt {
                    self.pending_subagent_finish_reprompt = false;
                    // Same iteration budget as any other
                    // re-prompt — without this guard a model
                    // whose replies never contain a tool call
                    // (so this branch, not `advance_tool_queue`'s
                    // queue-empty branch, is the one that
                    // clears a finish notice deferred while it
                    // was still streaming) could reprompt
                    // forever, bypassing the cap entirely; see
                    // `bump_and_check_iteration_cap`'s doc
                    // comment.
                    if !bump_and_check_iteration_cap(
                        &mut self.iterations,
                        self.max_tool_iterations,
                        &mut self.context,
                        &mut self.mode,
                        &self.ui_tx,
                        self.own_run_id,
                        &mut self.iteration_cap_exceeded,
                    )
                    .await
                    {
                        self.mode = AgentMode::Streaming;
                        self.start_request();
                    }
                } else {
                    self.mode = AgentMode::Idle;
                }
                if self.mode == AgentMode::Idle && self.pending_tools.is_empty() {
                    let prefix_dropped = sweep_compaction_and_report(
                        &mut self.compaction,
                        &mut self.context,
                        self.engine.as_ref(),
                        &self.registry.schemas(),
                        self.generation,
                        self.own_run_id,
                        &self.ui_tx,
                    )
                    .await;
                    if self.is_subagent && prefix_dropped {
                        self.resume_after_compaction();
                    }
                }
            }
            AgentEvent::StreamCancelled { partial } => {
                // Only commit the partial when this was a genuine
                // interrupt; ignore stale cancellation from a replaced
                // stream (current_cancel already Some again).
                if self.current_cancel.is_none() {
                    self.context
                        .push_assistant(partial, AssistantStatus::Interrupted);
                    self.mode = AgentMode::Idle;
                }
            }
            AgentEvent::OutputTruncated(text) => {
                let _ = self
                    .ui_tx
                    .send(UiUpdate::OutputTruncated {
                        text,
                        run_id: self.own_run_id,
                    })
                    .await;
            }
            AgentEvent::PreflightNotice {
                text,
                acknowledgement,
            } => {
                let _ = self
                    .ui_tx
                    .send(UiUpdate::Notice {
                        text,
                        run_id: self.own_run_id,
                    })
                    .await;
                if let Some(acknowledgement) = acknowledgement
                    .lock()
                    .expect("preflight acknowledgement lock")
                    .take()
                {
                    let _ = acknowledgement.send(());
                }
            }
            AgentEvent::StreamError(error) => {
                self.discard_pending_steers().await;
                if let Some(interrupt) = &self.wait_interrupt {
                    interrupt.clear();
                }
                self.current_cancel = None;
                self.mode = AgentMode::Idle;
                if self.is_subagent {
                    self.stream_error = Some(error.clone());
                }
                tracing::error!(message = %error, "agent stream error");
                let _ = self
                    .ui_tx
                    .send(UiUpdate::Error {
                        message: error,
                        run_id: self.own_run_id,
                    })
                    .await;
            }
            AgentEvent::ContextWindowRejected(error) => {
                tracing::warn!(
                    estimated_tokens = self.context.estimated_model_tokens(&self.registry.schemas(), self.engine.as_ref()),
                    context_length = self.engine.effective_context_length(),
                    reason = %error,
                    "provider rejected context; retrying once with request-local extra margin"
                );
                self.context.retry_after_context_rejection();
                self.start_request();
            }
            AgentEvent::ContextWindowChanged => {
                tracing::debug!(
                    context_length = self.engine.effective_context_length(),
                    "context window changed during preflight; re-evaluating the request budget"
                );
                self.start_request();
            }
            AgentEvent::ToolCallLimitExceeded { limit } => {
                self.current_cancel = None;
                self.discard_pending_steers().await;
                if let Some(interrupt) = &self.wait_interrupt {
                    interrupt.clear();
                }
                let notice = format!(
                                        "The previous assistant response exceeded the limit of {limit} tool calls. None of those calls were executed. Continue the task using no more than {limit} tool calls in one response."
                                    );
                tracing::warn!(limit, "assistant response exceeded tool-call limit");
                self.context.push_async_harness_notice(notice);
                if !bump_and_check_iteration_cap(
                    &mut self.iterations,
                    self.max_tool_iterations,
                    &mut self.context,
                    &mut self.mode,
                    &self.ui_tx,
                    self.own_run_id,
                    &mut self.iteration_cap_exceeded,
                )
                .await
                {
                    self.mode = AgentMode::Streaming;
                    self.start_request();
                }
            }
            AgentEvent::ToolCall { calls } => {
                crate::run_report::record_turn_completed();
                if let Some(link) = &self.parent_link {
                    link.progress.record_turn();
                    for call in &calls {
                        link.progress.record_tool_call(&call.name);
                    }
                }
                let unknown_only_round = tool_queue::admit_tool_batch(
                    calls,
                    &self.registry,
                    &mut self.pending_tools,
                    &mut self.context,
                    &self.ui_tx,
                    self.own_run_id,
                    self.batch_cap,
                )
                .await;
                self.mode = AgentMode::ToolPending;
                self.advance_tool_queue(unknown_only_round).await;
            }
            AgentEvent::ToolDone {
                id,
                name,
                result,
                requires_complete_delivery,
                display_result,
                result_metadata,
                result_metadata_schema,
                summary,
                duration,
                duration_measured,
                content_sections,
                attachments,
            } => {
                self.take_running_tool(id);
                let allowance = tool_output_token_limit(
                    &name,
                    &self.context,
                    &self.registry.schemas(),
                    self.engine.effective_context_length(),
                    &queued_tool_names(&self.pending_tools, 0),
                );
                // `agent_finish` is only ever registered on a `Role::Subagent`
                // registry; once it completes the subagent's ReAct loop
                // exits unconditionally (exempt from the iteration
                // cap) — the tool itself already reported the
                // outcome to the parent via `finish_tx`.
                let is_finish = name == tools::agent_finish::AgentFinishTool::NAME;
                let result_section_id = if display_result.is_some() {
                    None
                } else {
                    Some(crate::tui_reducer_state::result_section_ids::HIDDEN.to_string())
                };
                crate::run_report::record_tool_call(
                    &name,
                    crate::run_report::ToolCallOutcome::Completed,
                );
                self.context.push_tool_result(ToolResult {
                    id,
                    name: name.clone(),
                    result: result.clone(),
                    attachments,
                    result_section_id: result_section_id.clone(),
                    result_metadata,
                    result_metadata_schema,
                    summary: summary.clone(),
                    content_sections: content_sections.clone(),
                    duration,
                    duration_measured,
                });
                if let Some(allowance) = allowance.filter(|_| !requires_complete_delivery) {
                    self.context.limit_last_model_message(allowance);
                }
                let _ = self
                    .ui_tx
                    .send(UiUpdate::ToolDone {
                        id,
                        name,
                        result_section: crate::tui_reducer_state::ResultSection {
                            id: result_section_id
                                .as_deref()
                                .unwrap_or(crate::tui_reducer_state::result_section_ids::RESULT)
                                .to_string(),
                            content: display_result.unwrap_or_default(),
                        },
                        summary,
                        duration,
                        duration_available: duration_measured,
                        content_sections,
                        run_id: self.own_run_id,
                    })
                    .await;
                if is_finish {
                    return LoopControl::Finished;
                }
                if self.compaction.schedule_summary(
                    &self.context,
                    self.engine.as_ref(),
                    &self.registry.schemas(),
                    self.generation,
                ) {
                    let _ = self
                        .ui_tx
                        .send(UiUpdate::Notice {
                            text: "Started background context compaction.".to_string(),
                            run_id: self.own_run_id,
                        })
                        .await;
                }
                self.advance_tool_queue(true).await;
            }
            AgentEvent::ToolError {
                id,
                name,
                error,
                output,
                is_output_truncated,
                duration,
                duration_measured,
                content_sections,
            } => {
                self.handle_terminal_tool_failure(
                    id,
                    name,
                    error,
                    output,
                    is_output_truncated,
                    duration,
                    duration_measured,
                    content_sections,
                    false,
                )
                .await;
            }
            AgentEvent::ToolKilled { id, name } => {
                self.handle_terminal_tool_failure(
                    id,
                    name,
                    String::new(),
                    None,
                    false,
                    std::time::Duration::ZERO,
                    false,
                    Vec::new(),
                    true,
                )
                .await;
            }
        }
        LoopControl::CheckCompletion
    }
}
