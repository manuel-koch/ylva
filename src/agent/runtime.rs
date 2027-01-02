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
mod commands;
pub(super) mod compaction_updates;
mod events;
mod subagents;
use self::compaction_updates::send_context_usage_estimate;
use self::compaction_updates::{
    cancelled_or_pending, recv_finish, recv_subagent_message, recv_subagent_ui,
};
use self::compaction_updates::{report_compaction_failure, sweep_compaction_and_report};

/// The single running tool call and the reason its cancellation was requested.
/// Terminal events consume this record so an abort can be distinguished from a
/// whole-run stop without trusting the tool's own error wording.
#[derive(Debug)]
pub(super) struct RunningTool {
    pub(super) id: Uuid,
    pub(super) name: String,
    pub(super) user_abortable: bool,
    pub(super) cancel: CancellationToken,
    pub(super) cancel_reason: Option<CancelReason>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CancelReason {
    UserAbort { reason: String },
    RunStop,
}

impl RunningTool {
    pub(super) fn new(
        id: Uuid,
        name: String,
        user_abortable: bool,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            id,
            name,
            user_abortable,
            cancel,
            cancel_reason: None,
        }
    }
}

struct RunState {
    engine: Arc<dyn Engine>,
    registry: Arc<ToolRegistry>,
    ui_tx: mpsc::Sender<UiUpdate>,
    agent_tx: mpsc::Sender<(u64, AgentEvent)>,
    parent_cancel: Option<CancellationToken>,
    system_prompt: Option<SystemPromptOrigins>,
    own_run_id: Option<Uuid>,
    subagent_manager: Option<crate::subagent_manager::SubagentManager>,
    poll_pacing: tool_queue::subagent_tools::PollPacing,
    max_tool_iterations: usize,
    batch_cap: usize,
    agent_type: Option<String>,
    current_store: Arc<Mutex<Option<Store>>>,
    store_for_commands: Option<Store>,
    spawn_content_sections: HashMap<Uuid, Vec<tools::Section>>,
    is_subagent: bool,
    context: Context,
    compaction: compaction::CompactionRuntime,
    startup_checks_finished: bool,
    request_waiting_for_startup_checks: bool,
    model_change_capacity_check: Option<futures::future::BoxFuture<'static, Option<String>>>,
    mode: AgentMode,
    current_cancel: Option<CancellationToken>,
    active_tool: Option<RunningTool>,
    pending_steers: VecDeque<PendingSteer>,
    /// Present for a subagent that can message its parent.
    parent_link: Option<crate::subagent_messaging::ParentLink>,
    /// Shared board; the root closes it when its run ends or is stopped.
    board: Option<crate::agent::blackboard::Blackboard>,
    /// Ends this agent's `board_wait` when a message is queued for it.
    wait_interrupt: Option<crate::agent::blackboard::wake::WaitInterrupt>,
    /// Model switches recorded but not yet applied to a request; see
    /// [`RunState::apply_pending_model_changes`].
    pending_model_changes: VecDeque<PendingModelChange>,
    pending_tools: VecDeque<PendingTool>,
    iterations: usize,
    clarify_started_at: Option<std::time::Instant>,
    generation: u64,
    cancelled_run_ids: std::collections::HashSet<Uuid>,
    pending_subagent_finish_reprompt: bool,
    iteration_cap_exceeded: Option<String>,
    stream_error: Option<String>,
    session_switch_frozen: bool,
    finished_status: Option<crate::agent::FinishedStatusRegistry>,
    execution_span: tracing::Span,
}

pub(super) struct PendingModelChange {
    pub(super) provider_connection: String,
    pub(super) model: String,
    pub(super) parameters: crate::store::ModelParameters,
}

/// Persist every queued model switch and tell the TUI where it took effect.
/// The store event lands after the messages already committed, so a resumed
/// transcript orders the switch exactly as the live one did.
pub(super) async fn apply_model_changes(
    context: &Context,
    pending_model_changes: &mut VecDeque<PendingModelChange>,
    ui_tx: &mpsc::Sender<UiUpdate>,
) {
    while let Some(change) = pending_model_changes.pop_front() {
        record_model_change(context, &change);
        let _ = ui_tx.send(UiUpdate::ModelChangeApplied).await;
    }
}

fn record_model_change(context: &Context, change: &PendingModelChange) {
    if let Some(store) = context.store() {
        store.record_model_changed(
            &change.provider_connection,
            &change.model,
            &change.parameters,
        );
    }
}

#[derive(Debug, PartialEq, Eq)]
enum LoopControl {
    PollAgain,
    CheckCompletion,
    Finished,
}

/// Closes the board when the root agent loop ends for any reason, so no
/// subagent keeps waiting on a board nobody will write to; a new root prompt
/// reopens it.
struct RootBoardCloser(Option<crate::agent::blackboard::Blackboard>);

impl RootBoardCloser {
    fn new(board: Option<crate::agent::blackboard::Blackboard>, is_subagent: bool) -> Self {
        Self(board.filter(|_| !is_subagent))
    }
}

impl Drop for RootBoardCloser {
    fn drop(&mut self) {
        if let Some(board) = &self.0 {
            board.close();
        }
    }
}

impl RunState {
    fn interrupt_board_wait(&self) {
        if let Some(interrupt) = &self.wait_interrupt {
            interrupt.fire();
        }
    }

    /// Wakes every board waiter with `root_cancelled`; only the root closes.
    fn close_board_for_root_stop(&self) {
        if !self.is_subagent {
            if let Some(board) = &self.board {
                board.close();
            }
        }
    }

    fn reopen_board_for_root_prompt(&self) {
        if !self.is_subagent {
            if let Some(board) = &self.board {
                board.reopen();
            }
        }
    }

    /// Consume the state at loop exit, publishing a subagent's final status
    /// snapshot first and returning its context.
    fn into_final_context(self) -> Context {
        if let (Some(registry), Some(run_id)) = (&self.finished_status, self.own_run_id) {
            registry.insert(run_id, self.status_snapshot(None));
        }
        self.context
    }

    fn session_switch_quiescent(&self) -> bool {
        !self.is_subagent
            && self.mode == AgentMode::Idle
            && self.pending_steers.is_empty()
            && self.pending_tools.is_empty()
            && self.current_cancel.is_none()
            && self.active_tool.is_none()
            && !self.poll_pacing.is_waiting()
            && self.cancelled_run_ids.is_empty()
            && self
                .subagent_manager
                .as_ref()
                .is_none_or(|manager| manager.outstanding_count() == 0)
            && !self.compaction.summary_pending()
            && !self.pending_subagent_finish_reprompt
            && !self.request_waiting_for_startup_checks
            && self.model_change_capacity_check.is_none()
    }

    async fn apply_pending_model_changes(&mut self) {
        apply_model_changes(&self.context, &mut self.pending_model_changes, &self.ui_tx).await;
    }

    fn start_request(&mut self) {
        // The request about to start is the first one served by the switched
        // engine. A full UI channel only costs the live echo: the TUI commits
        // leftover staged notices when the turn ends.
        while let Some(change) = self.pending_model_changes.pop_front() {
            record_model_change(&self.context, &change);
            let _ = self.ui_tx.try_send(UiUpdate::ModelChangeApplied);
        }
        let span = self
            .context
            .store()
            .map(|store| store.span())
            .unwrap_or_else(|| self.execution_span.clone());
        let _scope = span.enter();
        let root_conversation_id = self.context.root_conversation_id();
        self.current_cancel = Some(start_request(
            &mut self.context,
            Some(&mut self.compaction),
            self.engine.clone(),
            self.registry.schemas(),
            self.ui_tx.clone(),
            self.agent_tx.clone(),
            self.generation,
            self.own_run_id,
            root_conversation_id,
        ));
    }

    fn resume_after_compaction(&mut self) {
        self.mode = AgentMode::Streaming;
        self.start_request();
    }

    async fn advance_tool_queue(&mut self, count_iteration: bool) {
        let session_span = self
            .context
            .store()
            .map(|store| store.span())
            .unwrap_or_else(|| self.execution_span.clone());
        let root_conversation_id = self.context.root_conversation_id();
        advance_tool_queue(
            &mut self.pending_tools,
            &mut self.context,
            &mut self.mode,
            &mut self.current_cancel,
            &mut self.active_tool,
            &mut self.iterations,
            self.max_tool_iterations,
            count_iteration,
            self.engine.clone(),
            self.registry.clone(),
            self.ui_tx.clone(),
            self.agent_tx.clone(),
            self.generation,
            &mut self.clarify_started_at,
            &mut self.pending_steers,
            &mut self.pending_model_changes,
            &mut self.subagent_manager,
            &mut self.poll_pacing,
            &mut self.spawn_content_sections,
            self.own_run_id,
            &mut self.pending_subagent_finish_reprompt,
            &mut self.iteration_cap_exceeded,
            root_conversation_id,
            Some(&mut self.compaction),
        )
        .instrument(session_span)
        .await;
        // A message may have arrived before a later wait in the same batch.
        // Preserve its wake until every queued notice is delivered; once the
        // queue is drained, discard any unused permit before a future wait.
        if self.pending_steers.is_empty() && self.active_tool.is_none() {
            if let Some(interrupt) = &self.wait_interrupt {
                interrupt.clear();
            }
        } else if !self.pending_steers.is_empty() && self.active_tool.is_some() {
            self.interrupt_board_wait();
        }
    }
}

impl AgentLoop {
    pub fn run(&mut self) -> tokio::task::JoinHandle<anyhow::Result<Context>> {
        self.run_with_timing(None)
    }

    pub(crate) fn run_with_timing(
        &mut self,
        run_timing: Option<crate::subagent_manager::SubagentRunTiming>,
    ) -> tokio::task::JoinHandle<anyhow::Result<Context>> {
        let engine = self.engine.clone();
        let registry = self.registry.clone();
        let ui_tx = self.ui_tx.clone();
        let agent_tx = self.agent_tx.clone();
        let mut cmd_rx = self
            .cmd_rx
            .take()
            .expect("AgentLoop run() must not be called more than once");
        let mut agent_rx = self
            .agent_rx
            .take()
            .expect("AgentLoop run() must not be called more than once");
        let parent_cancel = self.parent_cancel.take();
        let root_conversation_id = self.root_conversation_id;
        let briefing = self.briefing.take();
        let system_prompt = self.system_prompt.clone();
        let own_run_id = self.own_run_id.take();
        let subagent_manager = self.subagent_manager.take();
        let mut finish_rx = self.finish_rx.take();
        let mut subagent_ui_rx = self.subagent_ui_rx.take();
        let mut subagent_message_rx = self.subagent_message_rx.take();
        let parent_link = self.parent_link.clone();
        let board = self.board.clone();
        let wait_interrupt = self.wait_interrupt.clone();
        let max_tool_iterations = self.max_tool_iterations;
        #[cfg(test)]
        let batch_cap = self.test_batch_cap;
        #[cfg(not(test))]
        let batch_cap = MAX_EXECUTED_TOOL_CALLS_PER_BATCH;
        let compaction_engine = self.compaction_engine.clone();
        let compaction_timeout = self.compaction_timeout;
        let compaction_summary_prompt = std::mem::take(&mut self.compaction_summary_prompt);
        let startup_compaction_checks = std::mem::take(&mut self.startup_compaction_checks);
        let agent_type = self.agent_type.clone();
        // Taken, not cloned: a handle left on the loop would keep the former
        // session's lock alive after `AgentCommand::ClearContext` rolls over.
        let store = self.store.take();
        let finished_status = self.finished_status.take();
        let current_store = Arc::clone(&self.current_store);
        // Retained past `Context::set_store` so `AgentCommand::ClearContext`
        // can roll the session over to a fresh file on the same store root.
        let store_for_commands = store.clone();
        // Stashes each in-flight `spawn_subagent` call's task/briefing content
        // sections (shown while pending/running) keyed by call id, so they
        // can be carried forward into the eventual real `ToolDone` — sent
        // once the subagent actually finishes or is cancelled — alongside its
        // result. Entries are removed as soon as that terminal `ToolDone` is
        // sent; see `resolve_spawn_subagent`, the `finish_rx` arm below, and
        // the `AgentCommand::Stop` handler's cancellation cleanup.
        let spawn_content_sections: HashMap<Uuid, Vec<crate::agent::tools::Section>> =
            HashMap::new();
        // Only a `Role::Subagent` loop has `parent_cancel` set; such a loop must
        // return as soon as it goes idle instead of waiting forever for
        // commands nobody will send (see the end of the loop body below).
        let is_subagent = parent_cancel.is_some();
        let parent_span = tracing::Span::current();
        let initial_span = store
            .as_ref()
            .map(|store| store.span())
            .unwrap_or_else(|| parent_span.clone());

        tokio::spawn(async move {
            let _run_timing_guard = run_timing.as_ref().map(|timing| timing.enter());
            let mut context = match system_prompt.as_ref() {
                Some(system_prompt) => Context::with_system_prompt(system_prompt.render()),
                None => Context::new(),
            };
            // Pick the common local estimate before hydration, so counts
            // cached while replaying use the same baseline.
            context.set_token_estimator(crate::llm::TokenEstimator::Tiktoken);
            if let Some(store) = store {
                initial_span.in_scope(|| context.set_store(store));
            }
            context
                .set_root_conversation_id(context.root_conversation_id().or(root_conversation_id));
            let (mut compaction, mut compaction_rx) = compaction::CompactionRuntime::new(
                compaction_engine.clone(),
                compaction_summary_prompt.clone(),
                compaction_timeout,
            );
            compaction.set_activity_sender(ui_tx.clone(), own_run_id);
            if let Some(board) = &board {
                compaction.set_board(board.clone());
            }
            let root_capacity_warning = compaction.capacity_warning(engine.clone());
            let startup_ui_tx = ui_tx.clone();
            let startup_agent_label = agent_type
                .as_ref()
                .map(|agent_type| format!("Agent type '{agent_type}'"))
                .unwrap_or_else(|| "Root agent".to_string());
            let startup_checks = async move {
                let mut warnings = Vec::new();
                if let Some(text) = root_capacity_warning.await {
                    warnings.push((startup_agent_label, text));
                }
                for check in startup_compaction_checks {
                    if let Some(text) = check.warning(&compaction_summary_prompt).await {
                        warnings.push((format!("Agent type '{}'", check.agent_type), text));
                    }
                }
                for text in compaction::group_capacity_warnings(warnings) {
                    compaction::report_capacity_warning(&startup_ui_tx, text, own_run_id).await;
                }
            };
            let startup_checks = startup_checks.instrument(initial_span);
            tokio::pin!(startup_checks);
            let startup_checks_finished = false;
            let request_waiting_for_startup_checks = false;
            let model_change_capacity_check: Option<
                futures::future::BoxFuture<'static, Option<String>>,
            > = None;
            if let Some(briefing) = briefing {
                context.push_system(briefing);
            }
            if is_subagent {
                // Give the subagent a chance to budget its own tool calls: it
                // has no visibility into `advance_tool_queue`'s guard (it
                // cannot tell "was cut off" from "chose to stop"), so a smart
                // model can only avoid the cap by knowing about it up front
                // and wrapping up (calling `agent_finish`) well before it
                // hits.
                context.push_system(format!(
                    "You have a budget of at most {max_tool_iterations} tool-use \
                     round(s) to complete this task. Work efficiently — batch related \
                     tool calls where possible — and call `agent_finish` with your \
                     result as soon as you have an answer, well before you run out of \
                     rounds. If you exhaust this budget without calling `agent_finish`, \
                     your work will be reported as failed and none of your findings will \
                     reach the caller."
                ));
            }
            // Report the baseline estimate (system prompt, restored messages,
            // tool schemas) before any turn, so the footer is populated on a
            // fresh start and on resume rather than waiting for the first request.
            send_context_usage_estimate(
                &ui_tx,
                context.estimated_model_tokens(&registry.schemas(), engine.as_ref()),
                engine.effective_context_length(),
                own_run_id,
                ContextUsageSource::ModelView,
            )
            .await;
            let mode = AgentMode::Idle;
            let current_cancel: Option<CancellationToken> = None;
            let active_tool: Option<RunningTool> = None;
            let pending_steers: VecDeque<PendingSteer> = VecDeque::new();
            let pending_tools: VecDeque<PendingTool> = VecDeque::new();
            let iterations = 0usize;
            let clarify_started_at: Option<std::time::Instant> = None;
            // Bumped by `AgentCommand::ClearContext` so any `AgentEvent`
            // produced by a stream/tool started *before* the clear (and
            // still in flight when it happened — cancellation is
            // cooperative, not synchronous) is recognised as stale and
            // dropped when it eventually arrives, instead of being applied
            // to the unrelated `fresh_context` the clear installed. Every
            // `start_request`/`PendingTool::execute` call stamps the
            // `generation` active at spawn time onto its events; the
            // `agent_rx` arm below only processes an event whose stamped
            // generation still matches this counter.
            let generation: u64 = 0;
            // Populated by `AgentCommand::Stop`/`AgentCommand::ClearContext`
            // right after `subagent_manager.cancel_all()`: the `run_id`s
            // of subagents cancelled but not yet confirmed terminal. A
            // cancelled subagent's task may still be mid-flight and send a real
            // `FinishResult` after cancellation was requested; `finish_rx`'s
            // arm consults this set to drop such stale results instead of
            // pushing their content into a `Context` (possibly a brand-new
            // one, post-`ClearContext`) they no longer belong to.
            let cancelled_run_ids: std::collections::HashSet<Uuid> =
                std::collections::HashSet::new();
            // Set by the `finish_rx` arm when the final outstanding subagent's
            // result lands while the root is mid-stream (`mode != Idle`): the
            // result is already in `context` (see the `finish_rx` arm's
            // comment), but the root can't react to it until its *own*
            // in-flight turn completes.
            // `StreamDone` below is that turn's completion point, so it must
            // check this flag and force a re-prompt — otherwise the root goes
            // Idle believing its just-streamed text is the final answer, the
            // driver (which tracks the same subagent via `pending_spawn_call_ids`)
            // sees zero pending subagents and ends the conversation, and the
            // subagent's result silently never reaches the model.
            let pending_subagent_finish_reprompt = false;
            // Set (only for a subagent loop) when `advance_tool_queue`'s
            // max-tool-use-iterations guard trips — see that function's doc
            // comment. Checked below at the `is_subagent && mode == Idle` tail
            // to report a clear `Err` (→ `status: "failure"`) instead of the
            // generic "unstructured" `Ok(context)` fallback.
            let iteration_cap_exceeded: Option<String> = None;
            // A subagent has no caller that can recover from a provider/stream
            // failure after the current request ends. Preserve that
            // authoritative error so the subagent returns `Err` instead of
            // being misclassified as an unstructured successful answer.
            let stream_error: Option<String> = None;

            let mut state = RunState {
                engine,
                registry,
                ui_tx,
                agent_tx,
                parent_cancel,
                system_prompt,
                own_run_id,
                subagent_manager,
                poll_pacing: Default::default(),
                max_tool_iterations,
                batch_cap,
                agent_type,
                current_store,
                store_for_commands,
                spawn_content_sections,
                is_subagent,
                context,
                compaction,
                startup_checks_finished,
                request_waiting_for_startup_checks,
                model_change_capacity_check,
                mode,
                current_cancel,
                active_tool,
                pending_steers,
                parent_link,
                board,
                wait_interrupt,
                pending_model_changes: VecDeque::new(),
                pending_tools,
                iterations,
                clarify_started_at,
                generation,
                cancelled_run_ids,
                pending_subagent_finish_reprompt,
                iteration_cap_exceeded,
                stream_error,
                session_switch_frozen: false,
                finished_status,
                execution_span: parent_span.clone(),
            };

            let _root_board_closer = RootBoardCloser::new(state.board.clone(), state.is_subagent);
            let mut grant_changes = state
                .registry
                .grant_state()
                .map(|grants| grants.subscribe());
            loop {
                if state.mode == AgentMode::Idle
                    && state.current_cancel.is_none()
                    && !state.pending_model_changes.is_empty()
                {
                    state.apply_pending_model_changes().await;
                }
                let session_span = state
                    .context
                    .store()
                    .map(|store| store.span())
                    .unwrap_or_else(|| parent_span.clone());
                tokio::select! {
                biased;
                _ = async {
                    match grant_changes.as_mut() {
                        Some(changes) => {
                            if changes.changed().await.is_err() {
                                std::future::pending::<()>().await;
                            }
                        }
                        None => std::future::pending::<()>().await,
                    }
                }, if state.mode == AgentMode::ToolPending => {
                    state.approve_pending_front_if_granted().instrument(session_span.clone()).await;
                    continue;
                }
                _ = &mut startup_checks, if !state.startup_checks_finished => {
                                            state.startup_checks_finished = true;
                                            if std::mem::take(&mut state.request_waiting_for_startup_checks) {
                                                state.start_request();
                                            }
                                            // Startup completion is not a completed subagent turn.
                                            continue;
                                        }
                warning = async {
                                            match state.model_change_capacity_check.as_mut() {
                                                Some(check) => check.await,
                                                None => std::future::pending().await,
                                            }
                                        }.instrument(session_span.clone()), if state.model_change_capacity_check.is_some() => {
                                            state.model_change_capacity_check = None;
                                            if let Some(text) = warning {
                                                compaction::report_capacity_warning(&state.ui_tx, text, state.own_run_id).await;
                                            }
                                            continue;
                                        }
                Some((event_generation, event)) = agent_rx.recv() => {
                match state.handle_agent_event(event_generation, event).instrument(session_span.clone()).await {
                LoopControl::PollAgain => continue,
                LoopControl::Finished => return Ok(state.into_final_context()),
                LoopControl::CheckCompletion => {}
                }
                }
                Some(finish_result) = recv_finish(&mut finish_rx) => {
                // Apply subagent UI updates already queued before this finish so a subagent's
                // `ToolDone` is shown before its completion.
                if let Some(subagent_rx) = subagent_ui_rx.as_mut() {
                    while let Ok(update) = subagent_rx.try_recv() {
                        state.forward_subagent_update(update).instrument(session_span.clone()).await;
                    }
                }
                match state.handle_subagent_finish(finish_result).instrument(session_span.clone()).await {
                LoopControl::PollAgain => continue,
                LoopControl::Finished => return Ok(state.into_final_context()),
                LoopControl::CheckCompletion => {}
                }
                }
                Some(message) = recv_subagent_message(&mut subagent_message_rx) => { state.handle_subagent_message(message).instrument(session_span.clone()).await; }
                _ = cancelled_or_pending(&state.parent_cancel) => {
                                            // The parent cancelled this subagent (e.g. it stopped
                                            // or was torn down). Abort whatever is in flight and
                                            // return immediately — nobody will drive this loop
                                            // with further commands.
                                            session_span.in_scope(|| tracing::info!("subagent cancelled by parent"));
                                            if let Some(cancel_token) = state.current_cancel.take() {
                                                cancel_token.cancel();
                                            }
                                            if let Some(running_tool) = state.active_tool.take() {
                                                running_tool.cancel.cancel();
                                            }
                                            state.pending_tools.clear();
                                            state.pending_steers.clear();
                                            return Ok(state.into_final_context());
                                        }
                outcome = compaction_rx.recv() => {
                                            // A background summary finished (or failed). The
                                            // loop itself applies it — never the summarizer —
                                            // and only at a safe boundary: idle with an empty
                                            // serial tool queue. Otherwise it stays pending
                                            // until the next completed turn.
                                            if let Some(outcome) = outcome {
                                                let manual = state.compaction.trigger() == compaction::CompactionTrigger::Manual;
                                                let request_id = state.compaction.request_id();
                                                let summary_failure = match &outcome {
                                                    compaction::CompactionOutcome::SummaryFailed { reason, .. } => {
                                                        Some(reason.clone())
                                                    }
                                                    compaction::CompactionOutcome::SummaryReady { .. } => None,
                                                };
                                                if !state.compaction.on_outcome(outcome, state.generation) {
                                                    continue;
                                                }
                                                let waiting_continuation = state.compaction.take_waiting_continuation();
                                                if (state.mode == AgentMode::Idle || waiting_continuation) && state.pending_tools.is_empty()
                                                    && (!manual || summary_failure.is_none() || waiting_continuation) {
                                                    let prefix_dropped = sweep_compaction_and_report(
                                                        &mut state.compaction,
                                                        &mut state.context,
                                                        state.engine.as_ref(),
                                                        &state.registry.schemas(),
                                                        state.generation,
                                                        state.own_run_id,
                                                        &state.ui_tx,
                                                    )
                                                    .instrument(session_span.clone()).await;
                                                    if waiting_continuation || (state.is_subagent && prefix_dropped) {
                                                        state.resume_after_compaction();
                                                    }
                                                } else if waiting_continuation {
                                                    state.advance_tool_queue(false).await;
                                                }
                                                if let Some(reason) = summary_failure {
                                                    if manual {
                                                        compaction_updates::report_manual_compaction_notice(
                                                            &state.ui_tx,
                                                            state.own_run_id,
                                                            request_id,
                                                            &format!("Manual context compaction failed: {reason}. The model view is unchanged."),
                                                        ).instrument(session_span.clone()).await;
                                                    } else {
                                                        report_compaction_failure(&state.ui_tx, state.own_run_id, &reason).instrument(session_span.clone()).await;
                                                    }
                                                }
                                            }
                                        }
                cmd = cmd_rx.recv() => {
                if matches!(cmd, Some(AgentCommand::Stop { .. })) {
                    if let Some(subagent_rx) = subagent_ui_rx.as_mut() {
                        while let Ok(update) = subagent_rx.try_recv() {
                            state.forward_subagent_update(update).instrument(session_span.clone()).await;
                        }
                    }
                }
                match state.handle_command(cmd).instrument(session_span.clone()).await {
                LoopControl::PollAgain => continue,
                LoopControl::Finished => return Ok(state.into_final_context()),
                LoopControl::CheckCompletion => {}
                }
                }
                _ = async {
                    match state.poll_pacing.deadline() {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending().await,
                    }
                }, if state.poll_pacing.is_waiting() => {
                    state.poll_pacing.finish(
                        &mut state.subagent_manager,
                        &mut state.context,
                        &state.ui_tx,
                        state.own_run_id,
                    ).instrument(session_span.clone()).await;
                    state.advance_tool_queue(true).await;
                }
                Some(update) = recv_subagent_ui(&mut subagent_ui_rx) => { state.forward_subagent_update(update).instrument(session_span.clone()).await; }
                }

                // A `Role::Subagent` loop has nobody left to drive it once it
                // goes idle (no user, no more steers) — the "unstructured
                // fallback" case (the model stopped calling tools without
                // ever calling `agent_finish`). Returning here lets the caller
                // (the spawn wrapper) harvest the final `Context` and report
                // an "unstructured" outcome.
                //
                // Iteration-cap and stream-error cases are different and
                // reported as hard `Err`s instead: the subagent either never got
                // a chance to conclude naturally or the provider failed, so
                // there is no "final answer" to salvage. The
                // `drive_subagent_to_completion` `Ok(Err(error))` arm reports
                // exactly the right shape (`status: "failure"`, explicit
                // `error`, no fabricated `result`).
                if state.is_subagent && state.mode == AgentMode::Idle {
                    if state.compaction.summary_pending() {
                        continue;
                    }
                    if state.compaction.enabled() && state.context.compaction().is_none() {
                        let prefix_dropped = sweep_compaction_and_report(
                            &mut state.compaction,
                            &mut state.context,
                            state.engine.as_ref(),
                            &state.registry.schemas(),
                            state.generation,
                            state.own_run_id,
                            &state.ui_tx,
                        )
                        .instrument(session_span.clone())
                        .await;
                        if prefix_dropped {
                            state.resume_after_compaction();
                            continue;
                        }
                        if state.compaction.summary_pending() {
                            continue;
                        }
                    }
                    if let Some(message) = state.stream_error.take() {
                        return Err(anyhow::anyhow!(message));
                    }
                    if let Some(message) = state.iteration_cap_exceeded.take() {
                        return Err(anyhow::anyhow!(message));
                    }
                    return Ok(state.into_final_context());
                }
            }
        })
    }
}

#[cfg(test)]
mod tests;
