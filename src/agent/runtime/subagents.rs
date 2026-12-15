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
    pub(super) async fn handle_subagent_finish(
        &mut self,
        finish_result: crate::subagent_manager::FinishResult,
    ) -> LoopControl {
        if self.session_switch_frozen {
            tracing::debug!("ignoring subagent completion while session replacement is frozen");
            return LoopControl::PollAgain;
        }
        // The tool-calling wire protocol allows exactly one
        // `role:"tool"` response per `tool_call_id`; that slot
        // was already spent on `spawn_subagent`'s immediate
        // `{"status":"running"/"queued"}` result (see
        // `resolve_spawn_subagent`). So the subagent's *real*
        // outcome, arriving asynchronously and possibly after
        // further assistant turns, is appended as a brand-new
        // hidden harness notice instead of rewriting/duplicating
        // that earlier tool result — this keeps history
        // append-only (an honest record of what was known
        // when) and avoids the duplicate-`tool_call_id`
        // protocol violation entirely, rather than papering
        // over it by mutating a past message in place. A
        // completion is appended to context immediately, but
        // the root is re-prompted only after all currently
        // outstanding subagent runs are terminal. This avoids
        // acknowledgement turns for intermediate results
        // while preserving a single continuation point for
        // the aggregate answer.
        let run_id = finish_result.run_id;
        if self.cancelled_run_ids.remove(&run_id) {
            // This subagent was cancelled by a `Stop`/`ClearContext`
            // that already resolved (or discarded) its
            // tool bubble/context entry synchronously; the
            // manager only *requested* cancellation (a
            // `CancellationToken` is cooperative, not
            // immediate), so the subagent's task can still race
            // in a real `FinishResult` afterwards. Applying it
            // now would duplicate an already-settled entry or
            // — after `ClearContext` — push content into an
            // unrelated, brand-new `Context`. Drop it.
            tracing::debug!(
                %run_id,
                tool_call_id = %finish_result.call_id,
                "dropping stale subagent finish result for a cancelled run"
            );
            return LoopControl::PollAgain;
        }
        let call_id = finish_result.call_id;
        let status = finish_result.status.clone();
        let label = self
            .subagent_manager
            .as_ref()
            .and_then(|manager| manager.label_for(run_id))
            .unwrap_or_default()
            .to_string();
        let outstanding_count = self
            .subagent_manager
            .as_ref()
            .map(|manager| manager.outstanding_count_after_completion(run_id))
            .unwrap_or(0);
        let all_done = outstanding_count == 0;
        if self.mode == AgentMode::Idle && self.pending_tools.is_empty() {
            // Apply any completed prefix summary or hard
            // fallback before deciding whether this subagent
            // report itself needs summarization.
            sweep_compaction_and_report(
                &mut self.compaction,
                &mut self.context,
                self.engine.as_ref(),
                &self.registry.schemas(),
                self.generation,
                self.own_run_id,
                &self.ui_tx,
            )
            .await;
        }
        let mut parent_result = finish_result.result.clone();
        let result_token_budget = self.context.available_result_token_budget(
            &self.registry.schemas(),
            self.engine.effective_context_length(),
        );
        let original_parent_result = parent_result.clone();
        if let Some(result) = parent_result.as_deref() {
            let result_estimator = crate::llm::TokenEstimator::Tiktoken;
            if result_estimator.estimate_tokens(result) > result_token_budget {
                parent_result = Some(compaction::recovery::marked_text(
                    result_estimator,
                    result,
                    compaction::recovery::RESULT_OMISSION_MARKER,
                    result_token_budget / 2,
                ));
            }
        }
        // The LLM-facing notice stays structured JSON (the
        // model reads correlation/lifecycle fields as well as
        // `status`/`result`/`error`/`sources`); only the TUI
        // bubble renders result content as Markdown sections.
        let mut completion_event = finish_result.to_completion_json(&label, outstanding_count);
        completion_event["result"] = parent_result
            .clone()
            .map(serde_json::Value::String)
            .unwrap_or(serde_json::Value::Null);
        completion_event["result_summarized"] = serde_json::Value::Bool(false);
        completion_event["result_reduced"] =
            serde_json::Value::Bool(original_parent_result != parent_result);
        let result_text = serde_json::to_string(&completion_event).unwrap_or_default();
        let mut content_sections = self
            .spawn_content_sections
            .remove(&call_id)
            .unwrap_or_default();
        content_sections.extend(finish_result.content_sections());
        tracing::info!(%run_id, tool_call_id = %call_id, %status, "subagent finished");
        let next_step_note = if !all_done {
            format!(
                                    "{outstanding_count} other subagent run(s) remain outstanding. \
                                     This is an intermediate completion; do not produce an \
                                     acknowledgement or a user-facing progress update solely for \
                                     this event. The harness will provide one continuation after \
                                     all outstanding subagent results are available. This is expected, \
                                     normal operation — do not reason about scheduler/concurrency \
                                     internals or speculate on timing. Continue only genuinely \
                                     independent work. If none remains, end this response \
                                     immediately, without waiting narration. Do not keep thinking \
                                     while waiting for results. Ending this response does not \
                                     cancel the subagents or complete the user's task."
                                )
        } else {
            "All spawned subagent runs are now terminal. Combine this result with \
                                 earlier completion events in the conversation and produce the \
                                 answer for the user."
                .to_string()
        };
        let projected_notice = format!(
            "Subagent completion event; the structured JSON is harness metadata, \
                                 not a user-facing message. Do not assume tool results or subagent \
                                 responses are visible to the user. When all_done is true, use the \
                                 relevant findings, sources, and limitations from these results to \
                                 produce a self-contained answer to the user's request. Preserve \
                                 the user's requested format, including tables. Present the actual \
                                 findings, not just a completion acknowledgement or a reference to \
                                 results 'above'. Report failures or missing findings explicitly; \
                                 do not invent details omitted from a reduced result. Do not quote \
                                 the harness JSON verbatim:\n{result_text}\n\
                                 {next_step_note}",
        );
        let mut canonical_event = finish_result.to_completion_json(&label, outstanding_count);
        canonical_event["result_summarized"] = serde_json::Value::Bool(false);
        canonical_event["result_reduced"] = serde_json::Value::Bool(false);
        let canonical_notice = projected_notice.replace(&result_text, &canonical_event.to_string());
        if self.poll_pacing.is_waiting()
            || self.current_tool_cancel.is_some()
            || !self.pending_tools.is_empty()
        {
            // A tool-call batch must have every result before a user-role notice.
            self.context.defer_async_harness_notice(
                canonical_notice,
                projected_notice,
                result_token_budget,
            );
        } else {
            self.context.push_async_harness_notice(canonical_notice);
            if original_parent_result != parent_result {
                self.context.project_last_harness_notice(projected_notice);
            }
            self.context.limit_last_model_message(result_token_budget);
        }
        let duration = finish_result.run_duration.unwrap_or_default();
        // Emitted before the `spawn_subagent` bubble's own
        // `ToolDone` so the driver can auto-return from the
        // subagent conversation view (if it auto-switched into
        // it) ahead of the parent bubble settling.
        let _ = self
            .ui_tx
            .send(UiUpdate::SubagentDone {
                run_id,
                status: status.clone(),
                result: finish_result.result.clone(),
                run_duration: finish_result.run_duration,
            })
            .await;
        let _ = self
            .ui_tx
            .send(UiUpdate::ToolDone {
                id: call_id,
                name: tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
                result_section: crate::tui_reducer_state::ResultSection::plain(String::new()),
                summary: vec![("status".to_string(), status)],
                duration,
                duration_available: finish_result.run_duration.is_some(),
                content_sections,
                run_id: None,
            })
            .await;
        if let Some(manager) = self.subagent_manager.as_mut() {
            manager.record_subagent_result(&finish_result);
            manager.on_subagent_finished(run_id);
        }
        tracing::debug!(
            tool_call_id = %call_id,
            mode = ?self.mode,
            "finish_rx: deciding whether to reprompt root after subagent result"
        );
        if all_done && self.mode == AgentMode::Idle {
            // Same iteration budget as any other re-prompt
            // (`advance_tool_queue`'s queue-empty branch) —
            // without this guard a model that just keeps
            // calling `spawn_subagent` again on every finish
            // notice, instead of ever answering, loops here
            // forever: this branch used to call
            // `start_request` unconditionally, bypassing the
            // cap entirely (see `bump_and_check_iteration_cap`'s
            // doc comment).
            if bump_and_check_iteration_cap(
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
                tracing::info!(
                    tool_call_id = %call_id,
                    "finish_rx: root was idle but iteration cap already exceeded; not reprompting"
                );
            } else {
                tracing::info!(tool_call_id = %call_id, "finish_rx: root was idle, forcing reprompt");
                self.mode = AgentMode::Streaming;
                self.start_request();
            }
        } else if all_done {
            self.pending_subagent_finish_reprompt = true;
            tracing::debug!(
                tool_call_id = %call_id,
                mode = ?self.mode,
                "finish_rx: root not idle, deferring to its own queue-drain re-prompt"
            );
        } else {
            tracing::debug!(
                tool_call_id = %call_id,
                outstanding_count,
                mode = ?self.mode,
                "finish_rx: intermediate subagent result recorded without reprompt"
            );
        }
        LoopControl::CheckCompletion
    }
    pub(super) async fn forward_subagent_update(&mut self, update: UiUpdate) {
        // Phase 6.10 drill-in conversation model: the
        // subagent's own text/thinking tokens must never leak
        // into the parent's own `partial_assistant_text`
        // (they render in the dedicated subagent transcript
        // instead), and the subagent's own stream lifecycle
        // (`StreamStarted`/`StreamDone`/`StreamCancelled`)
        // must never flip the parent's own `TuiMode` —
        // only `SubagentStarted`/`SubagentDone` (see
        // `SubagentManager::start` and this loop's
        // `finish_rx` arm) mark the subagent conversation's
        // lifecycle boundaries for the UI. Everything else
        // (tool approvals/progress/errors, already stamped
        // with the subagent's own `run_id`) is forwarded as-is.
        let update_run_id = match &update {
            UiUpdate::ToolPending { run_id, .. }
            | UiUpdate::ClarifyPending { run_id, .. }
            | UiUpdate::ToolStart { run_id, .. }
            | UiUpdate::ToolDone { run_id, .. }
            | UiUpdate::ToolError { run_id, .. }
            | UiUpdate::ToolKilled { run_id, .. }
            | UiUpdate::ToolAutoDenied { run_id, .. } => *run_id,
            UiUpdate::SubagentStarted { run_id, .. }
            | UiUpdate::SubagentToken { run_id, .. }
            | UiUpdate::SubagentEngineConfigured { run_id, .. }
            | UiUpdate::SubagentContextUsage { run_id, .. } => Some(*run_id),
            _ => None,
        };
        if update_run_id.is_some_and(|run_id| self.cancelled_run_ids.contains(&run_id)) {
            return;
        }
        match update {
            // Subagent text and thinking arrive already attributed to their own
            // `run_id` (see `attribute_subagent_update`), so no running-subagent
            // lookup is needed and concurrent subagents stay separated.
            UiUpdate::AppendText(_) | UiUpdate::AppendThinking(_) => {
                tracing::warn!("dropping subagent text that was not attributed to a run");
            }
            UiUpdate::StreamStarted
            | UiUpdate::StreamDone
            | UiUpdate::StreamCancelled
            | UiUpdate::AgentIdle => {
                // Intentionally swallowed — see comment above.
            }
            update @ UiUpdate::SubagentContextUsage { .. } => {
                // Subagent readouts are already scoped to their
                // run; forward them so the TUI can retain each
                // subagent independently of the parent view.
                let _ = self.ui_tx.send(update).await;
            }
            other => {
                let _ = self.ui_tx.send(other).await;
            }
        }
    }
}

impl RunState {
    /// Wake an idle parent or queue a child's notice for the next safe point.
    /// A board wait ends to deliver the notice; other running work is not cancelled.
    pub(super) async fn handle_subagent_message(
        &mut self,
        message: crate::subagent_messaging::SubagentMessage,
    ) {
        if self.session_switch_frozen {
            tracing::debug!("ignoring subagent message while session replacement is frozen");
            return;
        }
        let label = self
            .subagent_manager
            .as_ref()
            .and_then(|manager| manager.child_label(message.sender_run_id))
            .unwrap_or_default()
            .to_string();
        let sender = AgentMessageSender::Subagent {
            run_id: message.sender_run_id,
            label,
        };
        tracing::info!(
            run_id = %message.sender_run_id,
            awaiting_reply = message.awaiting_reply,
            "subagent message received"
        );
        // The sender shows its own tool bubble; only the recipient gets a message entry.
        if self.mode == AgentMode::Idle && self.pending_tools.is_empty() {
            self.show_agent_message(&sender, &message.text).await;
            self.context.push_agent_message(sender, message.text);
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
            self.queue_agent_message(sender, message.text).await;
            self.interrupt_board_wait();
        }
    }

    /// Shows a received agent message in the transcript at once.
    async fn show_agent_message(&mut self, sender: &AgentMessageSender, text: &str) {
        let _ = self
            .ui_tx
            .send(UiUpdate::AgentMessage {
                run_id: self.own_run_id,
                from: sender.role().to_string(),
                subject: sender.subject(),
                text: text.to_string(),
            })
            .await;
    }

    /// Holds a received agent message for the next safe point and shows it as
    /// queued until then, so it never appears before content the model produced
    /// without having seen it.
    async fn queue_agent_message(&mut self, sender: AgentMessageSender, text: String) {
        let _ = self
            .ui_tx
            .send(UiUpdate::AgentMessageQueued {
                run_id: self.own_run_id,
                from: sender.role().to_string(),
                subject: sender.subject(),
                text: text.clone(),
            })
            .await;
        self.pending_steers
            .push_back(PendingSteer::AgentMessage { sender, text });
    }

    /// Drops every queued steer without sending it; queued agent messages leave
    /// the TUI queue.
    pub(super) async fn discard_pending_steers(&mut self) {
        let had_agent_message = self
            .pending_steers
            .iter()
            .any(|steer| matches!(steer, PendingSteer::AgentMessage { .. }));
        self.pending_steers.clear();
        if had_agent_message {
            let _ = self
                .ui_tx
                .send(UiUpdate::AgentMessagesCommitted {
                    run_id: self.own_run_id,
                })
                .await;
        }
    }

    /// The parent sent this subagent a message via `steer_subagent`.
    pub(super) async fn handle_parent_message(&mut self, text: String) {
        let Some(link) = self.parent_link.clone() else {
            tracing::warn!("parent message received by an agent without a parent link");
            return;
        };
        let reply_text = text.clone();
        let waiting_reply = link
            .pending_reply
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        match waiting_reply {
            Some(sender) => match sender.send(text) {
                Ok(()) => {
                    self.show_agent_message(&AgentMessageSender::Parent, &reply_text)
                        .await
                }
                Err(unsent) => {
                    self.interrupt_board_wait();
                    // The waiting call went away; keep the message instead.
                    self.queue_agent_message(AgentMessageSender::Parent, unsent)
                        .await;
                }
            },
            None => {
                self.queue_agent_message(AgentMessageSender::Parent, text)
                    .await;
                self.interrupt_board_wait();
            }
        }
    }
}
