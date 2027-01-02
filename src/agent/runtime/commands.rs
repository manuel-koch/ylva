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
use crate::agent::approval_trail::{self, Disposition, Phase, RecordId};
use crate::agent::protocol::agent_command_name;
use crate::grants::GrantReference;
use crate::sandbox::{ApprovalCheck, ApprovalVerdict};

impl RunState {
    /// A grant added while this loop waits for approval may now cover the
    /// call at the front of its queue. Re-run the policy check and, only when
    /// the call is auto-approved, resolve it exactly like a user approval.
    /// Calls that still need a human keep their existing prompt.
    pub(super) async fn approve_pending_front_if_granted(&mut self) {
        let Some(front) = self
            .pending_tools
            .front()
            .filter(|front| front.published_approval.is_some())
        else {
            return;
        };
        let id = front.call.id();
        let approval = tool_queue::evaluate_call_approval(&self.registry, front.call.as_ref());
        let parent = Self::record_approval_recheck(front, &approval.check, Phase::GrantRecheck);
        if let Some(references) = approval.grants {
            let _ = self
                .approve_pending_tool(id, Disposition::GrantMatch, parent, &references)
                .await;
        } else if approval.check.verdict == ApprovalVerdict::AutoApproved {
            let _ = self
                .approve_pending_tool(id, Disposition::RecheckApproved, parent, &[])
                .await;
        }
    }

    fn pending_front(&self, id: Uuid) -> Option<&PendingTool> {
        self.pending_tools.front().filter(|pending| {
            self.mode == AgentMode::ToolPending
                && pending.call.id() == id
                && pending.published_approval.is_some()
        })
    }

    fn record_approval_recheck(
        pending: &PendingTool,
        check: &ApprovalCheck,
        phase: Phase,
    ) -> Option<RecordId> {
        approval_trail::check(
            pending.call.name(),
            pending.call.id(),
            check,
            phase,
            pending.approval_parent(),
        )
    }

    async fn approve_pending_tool(
        &mut self,
        id: Uuid,
        disposition: Disposition,
        parent: Option<RecordId>,
        grants: &[GrantReference],
    ) -> LoopControl {
        let Some(front) = self.pending_front(id) else {
            return LoopControl::CheckCompletion;
        };
        let allowance = tool_output_token_limit(
            front.call.name(),
            &self.context,
            &self.registry.schemas(),
            self.engine.effective_context_length(),
            &queued_tool_names(&self.pending_tools, 1),
        );
        if allowance.is_some_and(|tokens| tokens < MINIMUM_USEFUL_RESULT_TOKENS) {
            self.advance_tool_queue(true).await;
            return LoopControl::PollAgain;
        }
        let pending = self.pending_tools.pop_front().expect("checked front");
        approval_trail::disposition(
            pending.call.as_ref(),
            disposition,
            parent.or_else(|| pending.approval_parent()),
            grants,
        );
        if pending.call.name() == tools::spawn_subagent::SpawnSubagentTool::NAME {
            resolve_spawn_subagent(
                pending,
                &mut self.subagent_manager,
                &mut self.context,
                &self.ui_tx,
                &mut self.spawn_content_sections,
            )
            .await;
            self.advance_tool_queue(true).await;
        } else if matches!(
            pending.call.name(),
            tools::get_subagent_status::GetSubagentStatusTool::NAME
                | tools::board_read::BoardReadTool::NAME
        ) {
            if !self
                .poll_pacing
                .start(
                    pending,
                    &mut self.subagent_manager,
                    &mut self.context,
                    &self.ui_tx,
                    self.own_run_id,
                )
                .await
            {
                self.advance_tool_queue(true).await;
            }
        } else if pending.call.name() == tools::steer_subagent::SteerSubagentTool::NAME {
            crate::agent::tool_queue::subagent_tools::resolve_subagent_tool(
                pending,
                &mut self.subagent_manager,
                &mut self.context,
                &self.ui_tx,
                self.own_run_id,
            )
            .await;
            self.advance_tool_queue(true).await;
        } else {
            let name = pending.call.name().to_string();
            let call_id = pending.call.id();
            let arguments = pending.call.arguments().clone();
            let content_sections = pending.call.pending_content_sections();
            let title_arguments = pending.call.title_arguments();
            let user_abortable = pending.call.user_abortable();
            let cancel = PendingTool::execute(
                pending,
                self.agent_tx.clone(),
                self.generation,
                allowance,
                self.own_run_id.or(self.context.root_conversation_id()),
            );
            self.active_tool = Some(RunningTool::new(
                call_id,
                name.clone(),
                user_abortable,
                cancel,
            ));
            let _ = self
                .ui_tx
                .send(UiUpdate::ToolStart {
                    name,
                    id: call_id,
                    arguments,
                    content_sections,
                    title_arguments,
                    run_id: self.own_run_id,
                })
                .await;
        }
        LoopControl::CheckCompletion
    }

    async fn deny_pending_tool(
        &mut self,
        id: Uuid,
        reason: &str,
        disposition: Disposition,
        parent: Option<RecordId>,
    ) {
        if self.pending_front(id).is_none() {
            return;
        }
        let denied = self.pending_tools.pop_front().expect("checked front");
        approval_trail::disposition(
            denied.call.as_ref(),
            disposition,
            parent.or_else(|| denied.approval_parent()),
            &[],
        );
        let name = denied.call.name().to_string();
        let call_id = denied.call.id();
        let denied_content_sections = denied.call.pending_content_sections();
        let mut error = format!("Tool '{name}' was denied by the user");
        if !reason.is_empty() {
            error.push_str(&format!(
                ". Here is their reason for the denial:\n\n{reason}"
            ));
        }
        crate::run_report::record_tool_call(&name, crate::run_report::ToolCallOutcome::Denied);
        self.context.push_tool_error(
            call_id,
            name.clone(),
            error.clone(),
            None,
            false,
            std::time::Duration::ZERO,
            false,
            denied_content_sections.clone(),
        );
        // Keep the model-facing denial protocol the same for all hosts.
        if !reason.is_empty() {
            self.context.push_implicit_user(format!(
                "I denied the '{name}' tool call \
                 ( tool_call_id={call_id} ). \
                 Here is my reason for the denial:\n\n{reason}"
            ));
        }
        let _ = self
            .ui_tx
            .send(UiUpdate::ToolError {
                id: call_id,
                error,
                duration: std::time::Duration::ZERO,
                duration_available: false,
                content_sections: denied_content_sections,
                run_id: self.own_run_id,
            })
            .await;
        self.advance_tool_queue(true).await;
    }

    /// The grant context of the pending `call`: its tool, subjects and the
    /// shared state that holds grants.
    fn grant_context(
        &self,
        pending: &PendingTool,
    ) -> Result<
        (
            crate::grants::GrantTool,
            crate::grants::GrantSubjects,
            &crate::grants::SharedGrantState,
        ),
        String,
    > {
        use crate::grants::GrantTool;
        let grant_state = self
            .registry
            .grant_state()
            .ok_or("grants are not available in this run")?;
        let name = pending.call.name();
        let tool = self.registry.get(name).ok_or("unknown tool")?;
        let grant_tool = GrantTool::from_name(name)
            .filter(|_| !tool.requires_human_interaction())
            .ok_or("this tool cannot be granted; approve it once")?;
        let mut subjects = tool.grant_subjects(pending.call.arguments());
        let path_key = match grant_tool {
            GrantTool::Read | GrantTool::Write | GrantTool::Edit | GrantTool::Search => {
                Some("path")
            }
            GrantTool::Glob => Some("pattern"),
            _ => None,
        };
        let used_home = path_key
            .and_then(|key| pending.original_arguments.as_ref()?.get(key)?.as_str())
            .is_some_and(|path| path == "~" || path.starts_with("~/"));
        if used_home {
            if let crate::grants::GrantSubjects::Single(crate::grants::GrantSubject::Path(path)) =
                subjects
            {
                subjects = crate::grants::GrantSubjects::Single(
                    crate::grants::GrantSubject::HomePath(path),
                );
            }
        }
        Ok((grant_tool, subjects, grant_state))
    }

    /// Publishes what a grant for the pending front call `id` would contain,
    /// without creating anything.
    async fn publish_grant_preview(&mut self, id: uuid::Uuid) {
        let Some(front) = self
            .pending_tools
            .front()
            .filter(|front| front.call.id() == id)
        else {
            return;
        };
        let mut preview = crate::agent::GrantPreview {
            id,
            rows: Vec::new(),
            already_allowed: 0,
            other_parts: false,
            refusal: None,
            persistent_unavailable: None,
            marker_to_create: None,
            subjects: crate::grants::GrantSubjects::NotGrantable,
            workspace_root: std::path::PathBuf::new(),
        };
        let proposal = self
            .grant_context(front)
            .and_then(|(tool, subjects, state)| {
                let proposal = crate::grants::propose_grants(
                    tool,
                    &subjects,
                    state.workspace_root(),
                    &|command| state.covers_command(command),
                )
                .map_err(|error| error.to_string())?;
                Ok((proposal, subjects, state))
            });
        match proposal {
            Ok((proposal, subjects, grant_state)) => {
                preview.rows = proposal
                    .grants
                    .iter()
                    .map(crate::grants::GrantDraft::of)
                    .collect();
                preview.already_allowed = proposal.already_allowed;
                preview.other_parts = proposal.other_parts;
                preview.persistent_unavailable = grant_state.persistence_unavailable();
                preview.marker_to_create = grant_state.marker_to_create();
                preview.subjects = subjects;
                preview.workspace_root = grant_state.workspace_root().to_path_buf();
            }
            Err(reason) => preview.refusal = Some(reason),
        }
        let _ = self
            .ui_tx
            .send(UiUpdate::GrantPreview {
                preview,
                run_id: self.own_run_id,
            })
            .await;
    }

    /// Validates `requests` against the pending front call `id`, creates the
    /// grants and returns the approval to run. Returns `None` after
    /// publishing the reason when the call is not the front call, a request
    /// is invalid, or saving failed; the call then stays pending. Persistent
    /// grants are saved before any temporary grant is added. A failure is
    /// reported only as [`UiUpdate::GrantFailed`]: the still-open grant dialog
    /// shows the reason, so no transcript notice duplicates it.
    async fn grant_pending_call(
        &mut self,
        id: uuid::Uuid,
        requests: Vec<crate::grants::GrantRequest>,
        reload_snapshot: bool,
    ) -> Option<Vec<GrantReference>> {
        use crate::grants::{GrantScope, GrantStoreError};
        let front = self.pending_front(id);
        let outcome = (|| -> Result<_, (String, bool)> {
            let front = front.ok_or((
                "the call is no longer waiting for approval".to_string(),
                false,
            ))?;
            let (tool, subjects, grant_state) =
                self.grant_context(front).map_err(|e| (e, false))?;
            if requests.is_empty() {
                return Err(("no grant was selected".to_string(), false));
            }
            let mut validated = Vec::new();
            for request in &requests {
                if request.draft.tool != tool {
                    return Err((
                        "a grant must be for the tool of the pending call".to_string(),
                        false,
                    ));
                }
                let grant = crate::grants::validate_draft(
                    &request.draft,
                    &subjects,
                    grant_state.workspace_root(),
                )
                .map_err(|error| (error.to_string(), false))?;
                validated.push((grant, request.scope));
            }
            let has_persistent = validated
                .iter()
                .any(|(_, scope)| *scope == GrantScope::Persistent);
            if has_persistent && reload_snapshot {
                grant_state
                    .reload_snapshot()
                    .map_err(|error| (error.to_string(), false))?;
            }
            let describe = |scope: GrantScope| {
                validated
                    .iter()
                    .filter(|(_, candidate)| *candidate == scope)
                    .map(|(grant, _)| crate::grants::describe_grant(grant))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let mut added_to_existing_entry = false;
            for (saved, (grant, _)) in validated
                .iter()
                .filter(|(_, scope)| *scope == GrantScope::Persistent)
                .enumerate()
            {
                let outcome = grant_state.add_persistent(grant.clone()).map_err(|error| {
                    let mut reason = error.to_string();
                    if saved > 0 {
                        reason.push_str(&format!(" ({saved} grant(s) were already saved)"));
                    }
                    (
                        reason,
                        matches!(error, GrantStoreError::ExternalEdit { .. }),
                    )
                })?;
                added_to_existing_entry |= outcome.added_to_existing_entry;
            }
            for (grant, _) in validated
                .iter()
                .filter(|(_, scope)| *scope == GrantScope::Temporary)
            {
                grant_state.add_temporary(grant.clone());
            }
            let mut texts = Vec::new();
            if has_persistent {
                texts.push(if added_to_existing_entry {
                    format!(
                        "Added {} to the existing entry in grants.toml. The changed file needs \
                         `ylva trust` before the next start.",
                        describe(GrantScope::Persistent)
                    )
                } else {
                    format!(
                        "Saved grant {} to grants.toml. The changed file needs `ylva trust` before \
                         the next start.",
                        describe(GrantScope::Persistent)
                    )
                });
            }
            if validated
                .iter()
                .any(|(_, scope)| *scope == GrantScope::Temporary)
            {
                texts.push(format!(
                    "Granted {} until the conversation is cleared.",
                    describe(GrantScope::Temporary)
                ));
            }
            let references = validated
                .iter()
                .map(|(grant, scope)| grant.reference(*scope))
                .collect();
            Ok((texts.join(" "), references))
        })();
        match outcome {
            Ok((text, references)) => {
                let _ = self
                    .ui_tx
                    .send(UiUpdate::Notice {
                        text,
                        run_id: self.own_run_id,
                    })
                    .await;
                Some(references)
            }
            Err((reason, reloadable)) => {
                // The reason is delivered only through `GrantFailed`: the
                // grant dialog is still open and shows it there; a transcript
                // notice would duplicate the dialog text (and outlive the
                // resolved approval when the user goes back to approve once).
                let _ = self
                    .ui_tx
                    .send(UiUpdate::GrantFailed {
                        id,
                        reason,
                        reloadable,
                        run_id: self.own_run_id,
                    })
                    .await;
                None
            }
        }
    }

    /// Temporary grants belong to the running conversation: a cleared or
    /// replaced root conversation starts without them.
    fn clear_temporary_grants(&self) {
        if let Some(grant_state) = self.registry.grant_state() {
            grant_state.clear_temporary();
        }
    }

    async fn reset_compaction(&mut self) {
        let manual_pending = self.compaction.trigger() == compaction::CompactionTrigger::Manual
            && self.compaction.summary_pending();
        let request_id = self.compaction.request_id();
        self.compaction.reset().await;
        if manual_pending {
            compaction_updates::report_manual_compaction_notice(
                &self.ui_tx,
                self.own_run_id,
                request_id,
                "Manual context compaction cancelled; the model view is unchanged.",
            )
            .await;
        }
    }

    /// Read-only `/status` view of this agent.
    pub(super) fn status_snapshot(
        &self,
        persisted_events: Option<Vec<crate::store::StoreEvent>>,
    ) -> StatusSnapshot {
        let display = crate::llm::EngineDisplayInfo::from_engine(self.engine.as_ref());
        let config = self.engine.config();
        let schemas = self.registry.schemas();
        let breakdown = self.context.context_breakdown(
            &schemas,
            self.system_prompt.as_ref(),
            self.engine.effective_context_length(),
        );
        let timeline = match persisted_events {
            Some(events) => crate::agent::status_timeline::timeline_from_events(&events),
            None => crate::agent::status_timeline::timeline_from_memory(
                self.context.started_at(),
                &display.provider_connection,
                &display.model,
                crate::store::ModelParameters::from_engine(self.engine.as_ref()),
                self.context.compaction_history(),
                self.context.compaction_recorded_at(),
            ),
        };
        StatusSnapshot {
            run_id: self.own_run_id,
            engine_name: display.engine_name,
            provider_connection: display.provider_connection,
            model: display.model,
            reasoning_effort: display.reasoning_effort,
            temperature: config
                .temperature
                .map(|temperature| temperature.to_string()),
            max_output_tokens: config.max_output_tokens,
            agent_type: self.agent_type.clone(),
            allowed_tools: schemas.into_iter().map(|schema| schema.name).collect(),
            tool_call_counts: crate::agent::tool_call_counts(self.context.messages()),
            breakdown,
            timeline,
            finished_subagent: false,
            board_entries: None,
        }
    }

    pub(super) async fn handle_command(&mut self, cmd: Option<AgentCommand>) -> LoopControl {
        let Some(cmd) = cmd else {
            // AgentLoop dropped → cmd_tx closed → clean shutdown:
            // return the final committed Context (read-only history).
            return LoopControl::Finished;
        };
        log_agent_command(
            &cmd,
            self.mode,
            self.current_cancel.is_some(),
            self.active_tool.is_some(),
        );
        if self.session_switch_frozen
            && matches!(
                &cmd,
                AgentCommand::Prompt(_)
                    | AgentCommand::ClearContext
                    | AgentCommand::Compact
                    | AgentCommand::RecordModelChanged { .. }
            )
        {
            tracing::warn!(
                command = agent_command_name(&cmd),
                "agent mutation rejected by session replacement barrier"
            );
            let _ = self
                .ui_tx
                .send(UiUpdate::Notice {
                    text: "Session switch in progress; this command was not accepted.".to_string(),
                    run_id: self.own_run_id,
                })
                .await;
            return LoopControl::PollAgain;
        }
        match cmd {
            AgentCommand::ReloadGrants => {
                match self.registry.grant_state() {
                    Some(grant_state) => match grant_state.reload_snapshot() {
                        Ok(()) => {
                            tracing::debug!("grant file snapshot reloaded after external edit");
                        }
                        Err(error) => {
                            // The dialog keeps showing the original failure;
                            // the next save attempt reports the load error.
                            tracing::warn!(%error, "reloading the grant file failed");
                        }
                    },
                    None => tracing::debug!("no grant state in this run; reload ignored"),
                }
                return LoopControl::PollAgain;
            }
            AgentCommand::GrantAndApprove {
                id,
                requests,
                reload_snapshot,
            } => {
                let Some(references) = self.grant_pending_call(id, requests, reload_snapshot).await
                else {
                    return LoopControl::PollAgain;
                };
                return self
                    .approve_pending_tool(id, Disposition::HumanGrant, None, &references)
                    .await;
            }
            AgentCommand::PrepareSessionSwitch { reply } => {
                let accepted = self.session_switch_quiescent();
                if accepted {
                    self.session_switch_frozen = true;
                }
                tracing::debug!(accepted, "session replacement barrier checked");
                reply.send(accepted);
                return LoopControl::PollAgain;
            }
            AgentCommand::CancelSessionSwitch => {
                self.session_switch_frozen = false;
                return LoopControl::PollAgain;
            }
            AgentCommand::Shutdown => {
                if self.session_switch_frozen && self.session_switch_quiescent() {
                    self.clear_temporary_grants();
                    return LoopControl::Finished;
                }
                tracing::warn!("shutdown rejected without a quiescent session replacement barrier");
                return LoopControl::PollAgain;
            }
            AgentCommand::Compact => {
                if self.is_subagent {
                    let _ = self
                        .ui_tx
                        .send(UiUpdate::Notice {
                            text: "Manual compaction is available only in the root conversation."
                                .to_string(),
                            run_id: self.own_run_id,
                        })
                        .await;
                    return LoopControl::PollAgain;
                }
                let outcome = self.compaction.schedule_manual_summary(
                    &self.context,
                    self.engine.as_ref(),
                    self.generation,
                );
                let (text, request_id) = match &outcome {
                    compaction::ManualCompactionSchedule::Started { request_id } => {
                        ("Started manual context compaction.", Some(*request_id))
                    }
                    compaction::ManualCompactionSchedule::AlreadyPending { request_id } => (
                        "Already compacting; no additional summary was queued.",
                        *request_id,
                    ),
                    compaction::ManualCompactionSchedule::NothingEligible => (
                        "Nothing eligible for manual compaction; the latest task is retained.",
                        None,
                    ),
                    compaction::ManualCompactionSchedule::Unavailable => (
                        "Manual compaction is unavailable for this conversation.",
                        None,
                    ),
                };
                tracing::info!(?request_id, ?outcome, "manual compaction command evaluated");
                compaction_updates::report_manual_compaction_notice(
                    &self.ui_tx,
                    self.own_run_id,
                    request_id,
                    text,
                )
                .await;
                return LoopControl::PollAgain;
            }
            AgentCommand::Prompt(text) => {
                if text.is_empty() {
                    return LoopControl::PollAgain;
                }
                if self.mode == AgentMode::Idle {
                    // A fresh turn is a safe boundary too:
                    // applying (or forcing) compaction here
                    // keeps the request that follows inside
                    // the active context window.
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
                    self.iterations = 1;
                    self.reopen_board_for_root_prompt();
                    self.context.push_user(text);
                    self.mode = AgentMode::Streaming;
                    if self.startup_checks_finished {
                        self.start_request();
                    } else {
                        self.request_waiting_for_startup_checks = true;
                    }
                } else {
                    // Cooperative steering: never cancel the live
                    // stream. Queued from ToolPending too; injection
                    // is deferred (Phase 4 adds descope_pending_tools).
                    self.pending_steers.push_back(PendingSteer::User(text));
                    self.interrupt_board_wait();
                    let _ = self
                        .ui_tx
                        .send(UiUpdate::SteerQueued {
                            run_id: self.own_run_id,
                        })
                        .await;
                }
            }
            AgentCommand::RequestGrantPreview { id } => {
                self.publish_grant_preview(id).await;
            }
            AgentCommand::ApproveTool { id } => {
                return self
                    .approve_pending_tool(id, Disposition::ApproveOnce, None, &[])
                    .await;
            }
            AgentCommand::DenyTool { id, reason } => {
                self.deny_pending_tool(id, &reason, Disposition::HumanDeny, None)
                    .await;
            }
            AgentCommand::AbortTool { id, reason } => {
                let matches_running_abortable = self.active_tool.as_ref().is_some_and(|running| {
                    running.id == id && running.user_abortable && running.cancel_reason.is_none()
                });
                if matches_running_abortable {
                    let running = self
                        .active_tool
                        .as_mut()
                        .expect("matching running tool checked");
                    running.cancel_reason = Some(CancelReason::UserAbort { reason });
                    running.cancel.cancel();
                } else {
                    tracing::debug!(
                        tool_call_id = %id,
                        "ignoring tool abort for a stale, non-abortable or absent running call"
                    );
                }
                return LoopControl::PollAgain;
            }
            AgentCommand::ResolveCliTool { id, check } => {
                let Some(front) = self.pending_front(id) else {
                    return LoopControl::CheckCompletion;
                };
                let parent = Self::record_approval_recheck(front, &check, Phase::CliRecheck);
                match &check.verdict {
                    ApprovalVerdict::AutoApproved => {
                        return self
                            .approve_pending_tool(id, Disposition::CliPolicyApproved, parent, &[])
                            .await;
                    }
                    ApprovalVerdict::AutoDenied { reason } => {
                        self.deny_pending_tool(id, reason, Disposition::CliPolicyDenied, parent)
                            .await;
                    }
                    ApprovalVerdict::UserApprovalRequired => {
                        let reason =
                            crate::agent::cli_approval_unavailable_reason(front.call.name());
                        self.deny_pending_tool(id, &reason, Disposition::CliUnavailable, parent)
                            .await;
                    }
                }
            }
            AgentCommand::AnswerClarify(answer) => {
                let is_front = self.mode == AgentMode::ClarifyPending
                    && self
                        .pending_tools
                        .front()
                        .is_some_and(|pending| pending.call.name() == "clarify");
                if is_front {
                    let pending = self.pending_tools.pop_front().expect("checked front");
                    let call_id = pending.call.id();
                    let choices_sections = tools::clarify::ClarifyTool::answer_display_sections(
                        pending.call.arguments(),
                    );
                    let measured_duration = self
                        .clarify_started_at
                        .take()
                        .map(|started| started.elapsed());
                    let duration = measured_duration.unwrap_or_default();
                    crate::run_report::record_tool_call(
                        tools::clarify::ClarifyTool::NAME,
                        crate::run_report::ToolCallOutcome::Completed,
                    );
                    self.context.push_tool_result(ToolResult {
                        id: call_id,
                        name: tools::clarify::ClarifyTool::NAME.to_string(),
                        result: answer.clone(),
                        attachments: vec![],
                        result_section_id: Some(
                            crate::tui_reducer_state::result_section_ids::USER_ANSWER.to_string(),
                        ),
                        result_metadata: None,
                        result_metadata_schema: None,
                        summary: vec![],
                        content_sections: choices_sections.clone(),
                        duration,
                        duration_measured: measured_duration.is_some(),
                    });
                    let _ = self
                        .ui_tx
                        .send(UiUpdate::ToolDone {
                            id: call_id,
                            name: tools::clarify::ClarifyTool::NAME.to_string(),
                            result_section: crate::tui_reducer_state::ResultSection {
                                id: crate::tui_reducer_state::result_section_ids::USER_ANSWER
                                    .to_string(),
                                content: answer,
                            },
                            summary: vec![],
                            duration,
                            duration_available: measured_duration.is_some(),
                            content_sections: choices_sections,
                            run_id: self.own_run_id,
                        })
                        .await;
                    self.mode = AgentMode::ToolPending;
                    self.advance_tool_queue(true).await;
                }
            }
            AgentCommand::ParentMessage { text } => {
                self.handle_parent_message(text).await;
            }
            AgentCommand::AbortClarify => {
                let is_front = self.mode == AgentMode::ClarifyPending
                    && self
                        .pending_tools
                        .front()
                        .is_some_and(|pending| pending.call.name() == "clarify");
                if is_front {
                    let pending = self.pending_tools.pop_front().expect("checked front");
                    let call_id = pending.call.id();
                    let error = "User aborted the clarify question without answering.".to_string();
                    let measured_duration = self
                        .clarify_started_at
                        .take()
                        .map(|started| started.elapsed());
                    let duration = measured_duration.unwrap_or_default();
                    crate::run_report::record_tool_call(
                        tools::clarify::ClarifyTool::NAME,
                        crate::run_report::ToolCallOutcome::Denied,
                    );
                    self.context.push_tool_error(
                        call_id,
                        tools::clarify::ClarifyTool::NAME.to_string(),
                        error.clone(),
                        None,
                        false,
                        duration,
                        measured_duration.is_some(),
                        vec![],
                    );
                    let _ = self
                        .ui_tx
                        .send(UiUpdate::ToolError {
                            id: call_id,
                            error,
                            duration,
                            duration_available: measured_duration.is_some(),
                            content_sections: vec![],
                            run_id: self.own_run_id,
                        })
                        .await;
                    self.mode = AgentMode::ToolPending;
                    self.advance_tool_queue(true).await;
                }
            }
            AgentCommand::Stop { reason } => {
                let clarify_duration = self
                    .clarify_started_at
                    .take()
                    .map(|started| started.elapsed());
                self.reset_compaction().await;
                self.close_board_for_root_stop();
                self.poll_pacing
                    .cancel(&mut self.context, &self.ui_tx, self.own_run_id)
                    .await;
                if let Some(manager) = self.subagent_manager.as_mut() {
                    let cancelled_spawns = manager.cancel_all().await;
                    let cancelled_count = cancelled_spawns.len();
                    for (index, cancelled) in cancelled_spawns.into_iter().enumerate() {
                        tracing::info!(
                            run_id = %cancelled.run_id,
                            tool_call_id = %cancelled.call_id,
                            "subagent cancelled on parent stop"
                        );
                        self.cancelled_run_ids.insert(cancelled.run_id);
                        let mut content_sections = self
                            .spawn_content_sections
                            .remove(&cancelled.call_id)
                            .unwrap_or_default();
                        let cancellation_message =
                            "Cancelled: the parent agent stopped before the subagent finished.";
                        let cancellation_result = crate::subagent_manager::FinishResult {
                            run_duration: cancelled.run_duration,
                            run_id: cancelled.run_id,
                            call_id: cancelled.call_id,
                            origin: crate::subagent_manager::FinishResultOrigin::Runtime,
                            status: crate::subagent_manager::STATUS_CANCELLED.to_string(),
                            result: None,
                            error: Some(cancellation_message.to_string()),
                            sources: vec![],
                        };
                        if cancelled.admitted {
                            manager.record_subagent_result(&cancellation_result);
                        }
                        content_sections.push(tools::Section::Content(tools::ContentSection {
                            label: Some("Output".to_string()),
                            content: cancellation_message.to_string(),
                            file_extension: Some("md".to_string()),
                            line_number_offset: None,
                        }));
                        let _ = self
                            .ui_tx
                            .send(UiUpdate::SubagentDone {
                                run_id: cancelled.run_id,
                                status: cancellation_result.status.clone(),
                                result: None,
                                run_duration: cancelled.run_duration,
                            })
                            .await;
                        let outstanding_count = cancelled_count.saturating_sub(index + 1);
                        let mut completion_event = cancellation_result
                            .to_completion_json(&cancelled.label, outstanding_count);
                        // The model-facing notice retains its established wording.
                        completion_event["error"] = serde_json::json!(
                            "The parent agent stopped before the subagent finished."
                        );
                        let result_text =
                            serde_json::to_string(&completion_event).unwrap_or_default();
                        let notice = format!(
                            "Subagent completion event for \
                             `{tool_name}`; the structured JSON is harness \
                             metadata, not a user-facing message. The parent \
                             stop cancelled this subagent, so no continuation will \
                             be started:\n{result_text}",
                            tool_name = tools::spawn_subagent::SpawnSubagentTool::NAME,
                        );
                        self.context
                            .defer_async_harness_notice(notice.clone(), notice, usize::MAX);
                        let _ = self
                            .ui_tx
                            .send(UiUpdate::ToolDone {
                                id: cancelled.call_id,
                                name: tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
                                result_section: crate::tui_reducer_state::ResultSection::plain(
                                    String::new(),
                                ),
                                summary: vec![(
                                    "status".to_string(),
                                    crate::subagent_manager::STATUS_CANCELLED.to_string(),
                                )],
                                duration: cancelled.run_duration.unwrap_or_default(),
                                duration_available: cancelled.run_duration.is_some(),
                                content_sections,
                                run_id: self.own_run_id,
                            })
                            .await;
                    }
                }
                // Interrupt: hard-abort the current round.
                if std::mem::take(&mut self.request_waiting_for_startup_checks) {
                    self.context
                        .push_assistant(String::new(), AssistantStatus::Interrupted);
                    self.mode = AgentMode::Idle;
                    let _ = self.ui_tx.send(UiUpdate::StreamCancelled).await;
                }
                self.discard_pending_steers().await;
                if let Some(cancel_token) = self.current_cancel.take() {
                    cancel_token.cancel();
                }
                let tool_was_running = self.active_tool.is_some();
                if let Some(mut running_tool) = self.active_tool.take() {
                    running_tool.cancel_reason = Some(CancelReason::RunStop);
                    running_tool.cancel.cancel();
                    self.active_tool = Some(running_tool);
                }
                if let Some(interrupt) = &self.wait_interrupt {
                    interrupt.clear();
                }
                if self.mode == AgentMode::ClarifyPending {
                    if let Some(pending) = self.pending_tools.pop_front() {
                        let name = pending.call.name().to_string();
                        let id = pending.call.id();
                        let content_sections = pending.call.pending_content_sections();
                        let mut error = format!("Tool '{name}' was denied by the user");
                        if !reason.is_empty() {
                            error.push_str(&format!(
                                ". Here is their reason for the denial:\n\n{reason}"
                            ));
                        }
                        crate::run_report::record_tool_call(
                            &name,
                            crate::run_report::ToolCallOutcome::Denied,
                        );
                        self.context.push_tool_error(
                            id,
                            name,
                            error.clone(),
                            None,
                            false,
                            clarify_duration.unwrap_or_default(),
                            clarify_duration.is_some(),
                            content_sections.clone(),
                        );
                        let _ = self
                            .ui_tx
                            .send(UiUpdate::ToolError {
                                id,
                                error,
                                duration: clarify_duration.unwrap_or_default(),
                                duration_available: clarify_duration.is_some(),
                                content_sections,
                                run_id: self.own_run_id,
                            })
                            .await;
                    }
                    for pending in self.pending_tools.iter() {
                        let name = pending.call.name().to_string();
                        let id = pending.call.id();
                        let mut error = format!("Tool '{name}' was denied by the user");
                        if !reason.is_empty() {
                            error.push_str(&format!(
                                ". Here is their reason for the denial:\n\n{reason}"
                            ));
                        }
                        crate::run_report::record_tool_call(
                            &name,
                            crate::run_report::ToolCallOutcome::Denied,
                        );
                        self.context.push_tool_error(
                            id,
                            name,
                            error,
                            None,
                            false,
                            std::time::Duration::ZERO,
                            false,
                            pending.call.pending_content_sections(),
                        );
                    }
                    self.pending_tools.clear();
                    self.mode = AgentMode::Idle;
                } else if self.mode == AgentMode::ToolPending {
                    // Record a denial result for every pending
                    // tool so the model history stays consistent
                    // (every tool call must have a result).
                    // Only the front tool has a visible bubble;
                    // the rest are queued without one yet.
                    let mut first = true;
                    for pending in self.pending_tools.iter() {
                        let name = pending.call.name().to_string();
                        let id = pending.call.id();
                        let content_sections = pending.call.pending_content_sections();
                        let mut error = format!("Tool '{name}' was denied by the user");
                        if !reason.is_empty() {
                            error.push_str(&format!(
                                ". Here is their reason for the denial:\n\n{reason}"
                            ));
                        }
                        crate::run_report::record_tool_call(
                            &name,
                            crate::run_report::ToolCallOutcome::Denied,
                        );
                        self.context.push_tool_error(
                            id,
                            name,
                            error.clone(),
                            None,
                            false,
                            std::time::Duration::ZERO,
                            false,
                            content_sections.clone(),
                        );
                        if first {
                            let _ = self
                                .ui_tx
                                .send(UiUpdate::ToolError {
                                    id,
                                    error,
                                    duration: std::time::Duration::ZERO,
                                    duration_available: false,
                                    content_sections,
                                    run_id: self.own_run_id,
                                })
                                .await;
                            first = false;
                        }
                    }
                    self.pending_tools.clear();
                    self.mode = AgentMode::Idle;
                }
                // A cancelled running tool still owes its result; the notices
                // follow it once the tool reports back.
                if !tool_was_running {
                    self.context.flush_deferred_harness_notices(
                        &self.registry.schemas(),
                        self.engine.effective_context_length(),
                    );
                }
                if self.mode == AgentMode::Idle {
                    let _ = self.ui_tx.send(UiUpdate::AgentIdle).await;
                }
            }
            AgentCommand::ClearContext => {
                self.poll_pacing.clear();
                self.clarify_started_at = None;
                self.request_waiting_for_startup_checks = false;
                self.clear_temporary_grants();
                // Interrupt whatever was in flight before
                // swapping in `fresh_context`, mirroring
                // `AgentCommand::Stop`'s cleanup — otherwise
                // the old stream/tool/subagents keep running
                // against a `Context` nobody can see anymore
                // and their eventual `AgentEvent`s land in the
                // new, unrelated conversation instead (see
                // the `generation` bump below for the part
                // cancellation alone can't cover).
                self.generation = self.generation.wrapping_add(1);
                // A summary (pending or in flight) belongs to
                // the conversation being cleared; its result
                // must never shape the replacement's model
                // view. Abort the request and clear its activity.
                self.reset_compaction().await;
                self.pending_steers.clear();
                self.pending_tools.clear();
                if let Some(cancel_token) = self.current_cancel.take() {
                    cancel_token.cancel();
                }
                if let Some(running_tool) = self.active_tool.take() {
                    running_tool.cancel.cancel();
                }
                if let Some(interrupt) = &self.wait_interrupt {
                    interrupt.clear();
                }
                if let Some(manager) = self.subagent_manager.as_mut() {
                    for cancelled in manager.cancel_all().await {
                        tracing::info!(
                            run_id = %cancelled.run_id,
                            tool_call_id = %cancelled.call_id,
                            "subagent cancelled on clear_context"
                        );
                        self.cancelled_run_ids.insert(cancelled.run_id);
                        self.spawn_content_sections.remove(&cancelled.call_id);
                    }
                }
                self.mode = AgentMode::Idle;
                let mut fresh_context = match self.system_prompt.as_ref() {
                    Some(supplied_system_prompt) => {
                        Context::with_system_prompt(supplied_system_prompt.render())
                    }
                    None => Context::new(),
                };
                if let Some(store) = &self.store_for_commands {
                    let config = self.engine.config();
                    match store.start_new_session(
                        &config.provider_connection,
                        &config.model,
                        None,
                        self.agent_type.as_deref(),
                    ) {
                        Ok(new_store) => {
                            store.discard_if_empty();
                            fresh_context.set_store(new_store)
                        }
                        Err(error) => tracing::warn!(
                            %error,
                            "could not start a new session file; the cleared conversation is not persisted"
                        ),
                    }
                }
                self.context = fresh_context;
                self.store_for_commands = self.context.store();
                if let Some(manager) = self.subagent_manager.as_mut() {
                    manager.set_store(self.context.store());
                }
                *self
                    .current_store
                    .lock()
                    .expect("current store mutex is not poisoned") = self.context.store();
            }
            AgentCommand::RecordModelChanged {
                provider_connection,
                model,
                parameters,
            } => {
                // The common local baseline does not change
                // across provider/model switches.
                self.pending_model_changes.push_back(PendingModelChange {
                    provider_connection,
                    model,
                    parameters,
                });
                if self.mode == AgentMode::Idle && self.current_cancel.is_none() {
                    self.apply_pending_model_changes().await;
                }
                self.model_change_capacity_check = Some(Box::pin(
                    self.compaction.capacity_warning(self.engine.clone()),
                ));
                // The model view is unchanged, but the active window may have
                // changed: re-report the estimate against the new window.
                send_context_usage_estimate(
                    &self.ui_tx,
                    self.context
                        .estimated_model_tokens(&self.registry.schemas(), self.engine.as_ref()),
                    self.engine.effective_context_length(),
                    self.own_run_id,
                    ContextUsageSource::ModelView,
                )
                .await;
            }
            AgentCommand::RequestStatus => {
                let persisted_events = match self.context.store() {
                    Some(store) => {
                        store.flush().await;
                        crate::store::Store::read_events(store.path()).ok()
                    }
                    None => None,
                };
                let snapshot = self.status_snapshot(persisted_events);
                let _ = self
                    .ui_tx
                    .send(UiUpdate::StatusSnapshot(Box::new(snapshot)))
                    .await;
            }
            AgentCommand::ForSubagent { run_id, command } => {
                // Only a root loop's `subagent_manager` can
                // resolve `run_id` to a live subagent command
                // channel; forward the inner command verbatim
                // — the subagent's own loop never sees `ForSubagent`
                // itself, only plain `ApproveTool`/`DenyTool`/
                // `AnswerClarify`/`AbortClarify` on its own
                // channel, exactly as if sent directly.
                let sender = self
                    .subagent_manager
                    .as_ref()
                    .and_then(|manager| manager.running_command_sender(run_id));
                match sender {
                    Some(sender) => {
                        let _ = sender.send(*command).await;
                    }
                    None => {
                        tracing::warn!(
                            %run_id,
                            "AgentCommand::ForSubagent targets a run_id with no \
                             running subagent (already finished/cancelled); dropping"
                        );
                        if matches!(*command, AgentCommand::RequestStatus) {
                            let kept_snapshot = self
                                .subagent_manager
                                .as_ref()
                                .and_then(|manager| manager.finished_status(run_id));
                            if let Some(snapshot) = kept_snapshot {
                                let _ = self
                                    .ui_tx
                                    .send(UiUpdate::StatusSnapshot(Box::new(snapshot)))
                                    .await;
                                return LoopControl::CheckCompletion;
                            }
                            let finished_state = self
                                .context
                                .store()
                                .and_then(|store| store.read_subagent_session_state(run_id));
                            let update = match finished_state {
                                Some(state) => UiUpdate::StatusSnapshot(Box::new(
                                    StatusSnapshot::from_finished_subagent(run_id, &state),
                                )),
                                None => UiUpdate::Notice {
                                    text: "This subagent has finished and its transcript \
                                           could not be read; no status available."
                                        .to_string(),
                                    run_id: Some(run_id),
                                },
                            };
                            let _ = self.ui_tx.send(update).await;
                        }
                    }
                }
            }
        }
        LoopControl::CheckCompletion
    }
}
