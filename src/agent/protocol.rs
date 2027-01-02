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

use super::{AssembledToolCall, ToolAttachment};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Denial reason for a tool that needs approval in the CLI, which has no
/// interactive approval path. Separates availability (`allowed_tools`) from
/// approval and names the flag that grants it, when one exists.
pub(crate) fn cli_approval_unavailable_reason(tool_name: &str) -> String {
    let base = "tool requires approval, not supported in CLI mode";
    match crate::agent::tools::AutoApproveTool::from_tool_name(tool_name) {
        Some(tool) => format!(
            "{base}; '{tool_name}' is available but not approved (`allowed_tools` controls \
             availability, not approval). To approve it for this headless run, pass {}",
            tool.cli_flag()
        ),
        None => base.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMode {
    Idle,
    /// Prompt sent to the provider; waiting for the first `StreamStarted`
    /// event. The agent is busy — a second message typed now is a steer.
    Pending,
    Streaming,
    ToolPending,
    /// A tool has been approved and is actively executing.
    ToolRunning,
    ClarifyPending,
    /// User requested abort (double ctrl-c); `AgentCommand::Stop` has been
    /// sent. The TUI waits for the resulting `StreamCancelled` / `Idle`
    /// transition before quitting.
    Aborting,
}

/// A clonable, single-use reply for the runtime's session replacement barrier.
/// Equality compares the reply identity, not whether it has already been sent.
#[derive(Debug, Clone)]
pub struct SessionSwitchReply(Arc<Mutex<Option<tokio::sync::oneshot::Sender<bool>>>>);

impl From<tokio::sync::oneshot::Sender<bool>> for SessionSwitchReply {
    fn from(sender: tokio::sync::oneshot::Sender<bool>) -> Self {
        Self(Arc::new(Mutex::new(Some(sender))))
    }
}

impl PartialEq for SessionSwitchReply {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SessionSwitchReply {}

impl SessionSwitchReply {
    pub(super) fn send(self, accepted: bool) {
        if let Some(sender) = self.0.lock().expect("session switch reply poisoned").take() {
            let _ = sender.send(accepted);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentCommand {
    Prompt(String),
    /// Summarize a completed prefix while retaining the latest explicit task.
    Compact,
    /// `/status`: reply with a [`UiUpdate::StatusSnapshot`] of this agent's
    /// engine, agent type and context usage. Read-only, so allowed in any mode.
    RequestStatus,
    /// Freeze mutations if the receiving root runtime is authoritatively idle.
    /// Repeating this command rechecks quiescence while keeping the freeze.
    PrepareSessionSwitch {
        reply: SessionSwitchReply,
    },
    /// Release a previously accepted replacement barrier.
    CancelSessionSwitch,
    /// Exit only after an accepted replacement barrier remains quiescent.
    Shutdown,
    Stop {
        reason: String,
    },
    ApproveTool {
        id: Uuid,
    },
    DenyTool {
        id: Uuid,
        reason: String,
    },
    /// Cancel one running, user-abortable tool call without stopping the turn.
    /// The runtime rechecks both the call id and the tool's abortability.
    AbortTool {
        id: Uuid,
        reason: String,
    },
    /// Resolve a request headlessly using the CLI's actual registry recheck.
    ResolveCliTool {
        id: Uuid,
        check: crate::ApprovalCheck,
    },
    /// Accept the current content of `grants.toml` as the base to save into,
    /// after an external edit was reviewed. Nothing is created and nothing is
    /// approved: this only lets the next `GrantAndApprove` save succeed.
    ReloadGrants,
    /// Create reusable grants covering the pending call `id`, then approve it
    /// like `ApproveTool`. When the call cannot be granted or saving fails,
    /// the agent publishes a notice and the call stays pending.
    GrantAndApprove {
        id: Uuid,
        /// The rows the user selected, possibly edited; the agent validates
        /// each against the pending call.
        requests: Vec<crate::grants::GrantRequest>,
        /// Accept the current content of `grants.toml` as the base to save
        /// into, after an external edit was reviewed.
        reload_snapshot: bool,
    },
    /// Ask what a grant for the pending call `id` would contain; answered
    /// with `UiUpdate::GrantPreview`. Nothing is created.
    RequestGrantPreview {
        id: Uuid,
    },
    AnswerClarify(String),
    /// Abort the pending clarify call without an answer.
    /// The agent records a tool error and continues, so the LLM can react.
    AbortClarify,
    /// Routes `command` to the subagent identified by `run_id` instead of
    /// the receiving loop's own state. Only a `Role::Root` loop's dispatch
    /// handles this variant: it looks up `run_id` in its
    /// `SubagentManager` and forwards `*command` verbatim into that
    /// subagent's own command channel — the subagent's own loop logic never sees
    /// `ForSubagent` itself, only the plain, unwrapped `command`. If `run_id`
    /// is stale (the subagent already finished/was cancelled), the command is
    /// dropped and a warning is logged; this can't cause a hang, since a
    /// subagent that's already gone isn't waiting on anything.
    ForSubagent {
        run_id: Uuid,
        command: Box<AgentCommand>,
    },
    /// A message from this subagent's parent (`steer_subagent`). Answers an
    /// open `message_parent` reply wait, otherwise is queued as a harness
    /// notice for the next safe point; it never cancels running work.
    ParentMessage {
        text: String,
    },
    /// `/clear`: drop the conversation and continue in a
    /// brand-new persisted session.
    ///
    /// Handled here rather than in the TUI Driver because the context ownership
    /// rule makes the outer loop the only mutator of `Context` — and, through
    /// it, the only writer to the session store.
    ClearContext,
    /// Persist a structured `model_changed` record directly to the session
    /// store (bypassing `Context`'s conversation-message path). This is the
    /// machine-readable history entry a resumed session (or any tool reading
    /// the JSONL) relies on for `/models`' switch. The human-readable
    /// confirmation is shown only as a TUI notice (`AppState::push_notice`)
    /// — it is deliberately never added to the conversation: a `role:
    /// "system"` message injected mid-conversation is rejected by some
    /// providers/chat templates (see `HARNESS_NOTICE_MARKER`'s doc comment),
    /// and `model_changed` already gives replay/resume everything it needs.
    /// Also recheck the live engines' compaction capacity asynchronously,
    /// without waiting for the next conversation request.
    RecordModelChanged {
        provider_connection: String,
        model: String,
        /// The switched-to engine's effective parameters.
        parameters: crate::store::ModelParameters,
    },
}

pub(super) fn agent_command_name(command: &AgentCommand) -> &'static str {
    match command {
        AgentCommand::Prompt(_) => "prompt",
        AgentCommand::Compact => "compact",
        AgentCommand::RequestStatus => "request_status",
        AgentCommand::PrepareSessionSwitch { .. } => "prepare_session_switch",
        AgentCommand::CancelSessionSwitch => "cancel_session_switch",
        AgentCommand::Shutdown => "shutdown",
        AgentCommand::Stop { .. } => "stop",
        AgentCommand::ApproveTool { .. } => "approve_tool",
        AgentCommand::DenyTool { .. } => "deny_tool",
        AgentCommand::AbortTool { .. } => "abort_tool",
        AgentCommand::ReloadGrants => "reload_grants",
        AgentCommand::ResolveCliTool { .. } => "resolve_cli_tool",
        AgentCommand::GrantAndApprove { .. } => "grant_and_approve",
        AgentCommand::RequestGrantPreview { .. } => "request_grant_preview",
        AgentCommand::AnswerClarify(_) => "answer_clarify",
        AgentCommand::AbortClarify => "abort_clarify",
        AgentCommand::ForSubagent { .. } => "for_subagent",
        AgentCommand::ParentMessage { .. } => "parent_message",
        AgentCommand::ClearContext => "clear_context",
        AgentCommand::RecordModelChanged { .. } => "record_model_changed",
    }
}

pub(super) fn log_agent_command(
    command: &AgentCommand,
    mode: AgentMode,
    has_stream: bool,
    has_tool: bool,
) {
    let command_name = agent_command_name(command);
    match command {
        AgentCommand::Prompt(text)
        | AgentCommand::AnswerClarify(text)
        | AgentCommand::ParentMessage { text } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                text_len = text.len(),
                "agent command received"
            );
        }
        AgentCommand::Stop { reason } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                reason_len = reason.len(),
                "agent command received"
            );
        }
        AgentCommand::ApproveTool { id } | AgentCommand::ResolveCliTool { id, .. } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                tool_call_id = %id,
                "agent command received"
            );
        }
        AgentCommand::ReloadGrants => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                "agent command received"
            );
        }
        AgentCommand::RequestGrantPreview { id } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                tool_call_id = %id,
                "agent command received"
            );
        }
        AgentCommand::GrantAndApprove {
            id,
            requests,
            reload_snapshot,
        } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                tool_call_id = %id,
                requests = requests.len(),
                reload_snapshot,
                "agent command received"
            );
        }
        AgentCommand::DenyTool { id, reason } | AgentCommand::AbortTool { id, reason } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                tool_call_id = %id,
                reason_len = reason.len(),
                "agent command received"
            );
        }
        AgentCommand::ForSubagent { run_id, command } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                run_id = %run_id,
                nested_command = agent_command_name(command),
                "agent command received"
            );
        }
        AgentCommand::RecordModelChanged {
            provider_connection,
            model,
            ..
        } => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                provider_connection_len = provider_connection.len(),
                model_len = model.len(),
                "agent command received"
            );
        }
        AgentCommand::AbortClarify
        | AgentCommand::ClearContext
        | AgentCommand::Compact
        | AgentCommand::RequestStatus
        | AgentCommand::PrepareSessionSwitch { .. }
        | AgentCommand::CancelSessionSwitch
        | AgentCommand::Shutdown => {
            tracing::debug!(
                command = command_name,
                ?mode,
                has_stream,
                has_tool,
                "agent command received"
            );
        }
    }
}

#[derive(Debug, Clone)]
pub enum AgentEvent {
    StreamDone {
        partial: String,
    },
    StreamCancelled {
        partial: String,
    },
    StreamError(String),
    ContextWindowRejected(String),
    ContextWindowChanged,
    /// The response stopped at the output-token limit. Travels behind the
    /// stream's terminal event so it renders after the response it explains.
    OutputTruncated(String),
    PreflightNotice {
        text: String,
        acknowledgement: Arc<Mutex<Option<tokio::sync::oneshot::Sender<()>>>>,
    },
    ToolCallLimitExceeded {
        limit: usize,
    },
    ToolCall {
        calls: Vec<AssembledToolCall>,
    },
    ToolDone {
        id: Uuid,
        name: String,
        result: String,
        requires_complete_delivery: bool,
        display_result: Option<String>,
        result_metadata: Option<serde_json::Value>,
        result_metadata_schema: Option<serde_json::Value>,
        summary: Vec<(String, String)>,
        duration: std::time::Duration,
        duration_measured: bool,
        content_sections: Vec<crate::agent::tools::Section>,
        attachments: Vec<ToolAttachment>,
    },
    ToolError {
        id: Uuid,
        name: String,
        error: String,
        output: Option<String>,
        is_output_truncated: bool,
        duration: std::time::Duration,
        duration_measured: bool,
        content_sections: Vec<crate::agent::tools::Section>,
    },
    ToolKilled {
        id: Uuid,
        name: String,
    },
}

/// What a grant for one pending tool call would contain, for the grant dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantPreview {
    pub id: Uuid,
    /// One proposed grant per dialog row.
    pub rows: Vec<crate::grants::GrantDraft>,
    /// Bash commands already allowed by policy or an existing grant.
    pub already_allowed: usize,
    /// Parts of the call that can only be approved once.
    pub other_parts: bool,
    /// Why nothing can be granted; the call can only be approved once.
    pub refusal: Option<String>,
    /// Why a persistent grant cannot be saved, if it cannot.
    pub persistent_unavailable: Option<String>,
    /// The `.ylva` directory a persistent save would create.
    pub marker_to_create: Option<std::path::PathBuf>,
    /// The call as the grant evaluator sees it, to validate edited rows.
    pub subjects: crate::grants::GrantSubjects,
    pub workspace_root: std::path::PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiUpdate {
    /// Background summary request activity, independent of the agent mode.
    CompactionActivity {
        run_id: Option<Uuid>,
        request_id: Uuid,
        active: bool,
    },
    AppendText(String),
    /// An accepted blackboard write or delete. `text` is the full entry text
    /// as raw markdown (bounded by the entry byte cap), empty for a delete.
    BoardChange {
        author: crate::agent::blackboard::BoardAuthor,
        key: String,
        revision: u64,
        status: crate::agent::blackboard::BoardStatus,
        deleted: bool,
        text: String,
    },
    StreamStarted,
    StreamDone,
    StreamCancelled,
    /// The agent is idle after a command or terminal event that did not
    /// produce a stream or tool-specific completion update.
    AgentIdle,
    Error {
        message: String,
        /// `None` when this error originates in the root's own loop;
        /// `Some(run_id)` identifies which subagent raised it (see
        /// `AgentLoop::own_run_id`). See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    /// A one-shot engine-generated notice (for example a profile reasoning
    /// effort the pre-chat catalog validation dropped), surfaced as a
    /// transcript notice via `AppState` rather than as an error line.
    Notice {
        text: String,
        /// See `UiUpdate::Error::run_id`.
        run_id: Option<Uuid>,
    },
    /// A message received from another agent (`steer_subagent` /
    /// `message_parent`), rendered as Markdown in the recipient's conversation
    /// (`run_id`; `None` is the root). `from` names the sender's role (`parent` or
    /// `subagent`); `subject` identifies it further, e.g. a subagent's label and
    /// short run id (empty when there is nothing to add).
    AgentMessage {
        run_id: Option<Uuid>,
        from: String,
        subject: String,
        text: String,
    },
    /// Like [`Self::AgentMessage`], but the message waits for the recipient's next
    /// safe point before the model sees it. The TUI shows it as queued below the
    /// in-flight content until [`Self::AgentMessagesCommitted`].
    AgentMessageQueued {
        run_id: Option<Uuid>,
        from: String,
        subject: String,
        text: String,
    },
    /// The queued agent messages of `run_id` (`None` is the root) reached the model
    /// (or the round was abandoned): they join the transcript at its current tail.
    AgentMessagesCommitted {
        run_id: Option<Uuid>,
    },
    /// The latest response was cut off by the output-token limit. Sent after
    /// the response's own updates; the TUI renders it as a red trailer below
    /// the bubble.
    OutputTruncated {
        text: String,
        /// See `UiUpdate::Error::run_id`.
        run_id: Option<Uuid>,
    },
    ToolStart {
        name: String,
        id: Uuid,
        arguments: Value,
        content_sections: Vec<crate::agent::tools::Section>,
        title_arguments: Vec<(String, serde_json::Value)>,
        /// See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    ToolPending {
        name: String,
        id: Uuid,
        arguments: serde_json::Value,
        content_sections: Vec<crate::agent::tools::Section>,
        title_arguments: Vec<(String, serde_json::Value)>,
        /// `None` when this is the root's own pending tool call; `Some(run_id)`
        /// identifies which subagent raised it (see `AgentLoop::own_run_id`).
        /// Drivers use this to route the resulting `ApproveTool`/`DenyTool`
        /// command back to the correct agent loop via `AgentCommand::ForSubagent`.
        run_id: Option<Uuid>,
    },
    /// A still-running call reports an interim status update without
    /// transitioning to a terminal state — the bubble stays `Running`
    /// (spinner keeps going). Used by `spawn_subagent`: the call is not
    /// "done" merely because the subagent was accepted/queued, only once the
    /// subagent's `agent_finish` result (or cancellation) actually arrives does a
    /// `ToolDone` follow. Patches `title_arguments` on the existing
    /// `Running` bubble state; a no-op if the bubble isn't `Running`.
    ToolProgress {
        id: Uuid,
        title_arguments: Vec<(String, serde_json::Value)>,
    },
    ClarifyPending {
        id: Uuid,
        question: String,
        context: Option<String>,
        choices: Option<Vec<String>>,
        /// See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    ToolDone {
        id: Uuid,
        name: String,
        result_section: crate::tui_reducer_state::ResultSection,
        summary: Vec<(String, String)>,
        duration: std::time::Duration,
        /// Whether the displayed duration is available (including measured zero).
        duration_available: bool,
        content_sections: Vec<crate::agent::tools::Section>,
        /// See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    ToolError {
        id: Uuid,
        error: String,
        duration: std::time::Duration,
        /// Whether the displayed duration is available (including measured zero).
        duration_available: bool,
        content_sections: Vec<crate::agent::tools::Section>,
        /// See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    /// A tool call was denied automatically by the sandbox before it started.
    /// Creates a `Denied` bubble directly — no `ToolStart` is ever sent.
    ToolAutoDenied {
        id: Uuid,
        name: String,
        title_arguments: Vec<(String, serde_json::Value)>,
        content_sections: Vec<crate::agent::tools::Section>,
        reason: String,
        /// See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    ToolKilled {
        id: Uuid,
        /// See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    /// A steer (user message while busy) was queued. The TUI driver creates
    /// the pending bubble itself before sending the command.
    SteerQueued {
        /// `None` when this loop's own root steer queue changed; `Some(run_id)`
        /// identifies which subagent raised it (see `AgentLoop::own_run_id`).
        /// Today no driver ever routes a `Prompt` to a subagent (only
        /// `ApproveTool`/`DenyTool`/`AnswerClarify`/`AbortClarify` cross
        /// `AgentCommand::ForSubagent`), so `Some` is unreachable in practice —
        /// carried anyway so this can never silently misattribute to the
        /// root if that changes. See `UiUpdate::ToolPending::run_id`.
        run_id: Option<Uuid>,
    },
    /// The oldest model switch announced through
    /// `AgentCommand::RecordModelChanged` took effect: the next request is the
    /// first the switched engine serves. Root loop only.
    ModelChangeApplied,
    /// `AgentCommand::GrantAndApprove` created nothing; the call stays pending.
    GrantFailed {
        id: Uuid,
        reason: String,
        /// The grants file changed on disk; saving again after reviewing it
        /// is possible with `reload_snapshot`.
        reloadable: bool,
        run_id: Option<Uuid>,
    },
    /// Answer to `AgentCommand::RequestGrantPreview`.
    GrantPreview {
        preview: GrantPreview,
        run_id: Option<Uuid>,
    },
    /// All previously queued steers have been injected into the LLM context.
    SteerApplied {
        /// See `UiUpdate::SteerQueued::run_id`.
        run_id: Option<Uuid>,
    },
    /// A fragment of extended-thinking / reasoning-token output arrived.
    /// Appended to `partial_thinking_text`, never to the assistant-text
    /// accumulator; flushed into a `ChatEntry::ThinkingMessage` bubble ahead
    /// of the assistant bubble on `StreamDone`.
    AppendThinking(String),
    /// A subagent actually started running (dequeued from
    /// `SubagentManager`'s FIFO, or started immediately). Emitted by
    /// `SubagentManager::start`. Drives the drill-in conversation model
    /// (Phase 6.10): the driver creates/updates the spawn-bubble and tracks
    /// `run_id` as the current subagent conversation, but does **not** switch
    /// `active_view` — the user stays in the parent view until they
    /// navigate manually or an interactive pause (`ToolPending`/
    /// `ClarifyPending` carrying this same `run_id`) forces the switch.
    SubagentStarted {
        run_id: Uuid,
        /// The `spawn_subagent` tool-call id this run belongs to (== the
        /// root `ToolBubble`'s `id`) — lets the TUI correlate this run to
        /// its specific bubble even when multiple `spawn_subagent` bubbles
        /// (active + queued, or already finished) coexist.
        call_id: Uuid,
        agent_type: String,
        task: String,
        label: String,
    },
    /// The subagent engine's provider-connection/model identity, emitted immediately after
    /// the subagent has been constructed so the TUI can label its conversation
    /// independently from the root engine.
    SubagentEngineConfigured {
        run_id: Uuid,
        engine: crate::llm::engine::EngineDisplayInfo,
    },
    /// A fragment of `run_id`'s own assistant text/thinking output,
    /// forwarded from that subagent's `AppendText`/`AppendThinking` and
    /// rendered into that subagent's own conversation transcript only — never
    /// mixed into the parent's own `partial_assistant_text`, nor into a
    /// different subagent's transcript (`run_id` disambiguates which one,
    /// since a queued subagent can start streaming while an earlier subagent's
    /// transcript is still being viewed).
    SubagentToken {
        run_id: Uuid,
        text: String,
        /// `true` when this fragment came from `AppendThinking` (extended
        /// reasoning), `false` for `AppendText` (visible reply text) — lets
        /// the subagent's own `TurnBuffer` route it to the right accumulator,
        /// mirroring how the root distinguishes `StreamChunk` from
        /// `StreamThinkingChunk`.
        is_thinking: bool,
    },
    /// The subagent run identified by `run_id` has finished
    /// (successfully, with an error, or via the "unstructured" fallback).
    /// `status`/`result` mirror `crate::subagent_manager::FinishResult`.
    /// If the driver had auto-switched into `run_id`'s subagent view for an
    /// interactive pause, it auto-returns to the parent view now.
    SubagentDone {
        run_id: Uuid,
        status: String,
        result: Option<String>,
        run_duration: Option<std::time::Duration>,
    },
    /// An estimated size against the active context window for the root run.
    /// `source` distinguishes a serialized request estimate from the model-view
    /// estimate reported after compaction changes that view.
    ContextUsage {
        estimated_tokens: usize,
        context_length: usize,
        source: ContextUsageSource,
    },
    /// An estimate against the active context window for one subagent run. The
    /// parent loop forwards this update unchanged; the TUI keeps it keyed by
    /// `run_id` so background subagents cannot replace the root footer value.
    SubagentContextUsage {
        run_id: Uuid,
        estimated_tokens: usize,
        context_length: usize,
        source: ContextUsageSource,
    },
    /// A compaction snapshot was applied to the model view this run: the
    /// transcript keeps every message, and the TUI marks where the verbatim
    /// tail begins. `entry_index` counts the chat entries built from the
    /// messages before the cut; `summarized_messages` is how many transcript
    /// messages the snapshot summarizes (rebuilt system prompts excluded).
    /// `run_id` scopes the marker to the owning root or subagent transcript.
    CompactionApplied {
        run_id: Option<Uuid>,
        entry_index: usize,
        summarized_messages: usize,
    },
    /// Reply to [`AgentCommand::RequestStatus`]; opens the `/status` popup.
    StatusSnapshot(Box<StatusSnapshot>),
}

/// Point-in-time view of one agent for the `/status` popup. Holds display
/// text only: no credentials, base URLs or absolute paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSnapshot {
    /// The reporting subagent, or `None` for the root agent.
    pub run_id: Option<Uuid>,
    pub engine_name: String,
    pub provider_connection: String,
    pub model: String,
    /// Only parameters that are configured or reported are `Some`.
    pub reasoning_effort: Option<String>,
    pub temperature: Option<String>,
    pub max_output_tokens: Option<usize>,
    pub agent_type: Option<String>,
    /// Tool names the agent can call.
    pub allowed_tools: Vec<String>,
    /// Requested calls per tool across this agent's transcript; unused tools are absent.
    pub tool_call_counts: std::collections::BTreeMap<String, usize>,
    pub breakdown: crate::context_breakdown::ContextBreakdown,
    /// Model changes and compactions, oldest first.
    pub timeline: Vec<crate::agent::StatusTimelineEntry>,
    /// Derived from a finished subagent transcript: its system prompt and tool
    /// schemas are not recorded; older transcripts also lack allowed tools.
    pub finished_subagent: bool,
    /// Board entries (key, status), newest revision first. The TUI fills it
    /// from the live board when it opens the popup; `None` without a board.
    pub board_entries: Option<Vec<(String, crate::agent::blackboard::BoardStatus)>>,
}

/// Identifies which request/model-view representation a token estimate covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextUsageSource {
    /// Estimate of the exact serialized provider request.
    SerializedRequest,
    /// Estimate of the model view plus active tool definitions, used by
    /// compaction budgeting.
    ModelView,
}

/// A raw tool-call fragment emitted by a provider, to be assembled by the
/// agent's inner streaming task, never by the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaChunk {
    pub tool_call_index: usize,
    pub tool_call_id: Option<String>,
    pub function_name: Option<String>,
    pub arguments_fragment: Option<String>,
}

/// A provider stream that broke after the response had started, for example a
/// connection reset or a close without the terminal event. The agent retries
/// such a request a bounded number of times; it carries the timing evidence
/// shown when the retries run out.
#[derive(Debug, thiserror::Error)]
#[error(
    "{detail} (no data for {:.1} s, {:.1} s into the response)",
    .idle.as_secs_f64(),
    .elapsed.as_secs_f64()
)]
pub struct StreamInterrupted {
    pub detail: String,
    /// Silence between the last received event and the failure.
    pub idle: std::time::Duration,
    /// Time from sending the request to the failure.
    pub elapsed: std::time::Duration,
}

#[derive(Debug)]
pub enum StreamEvent {
    Text(String),
    /// A fragment of extended-thinking / reasoning-token output. Distinct
    /// from `Text` so it never contaminates the assistant text accumulator;
    /// it is purely a model capability (models must have extended-thinking
    /// / reasoning enabled to produce it) and is provider-agnostic.
    Thinking(String),
    Delta(DeltaChunk),
    /// A provider-side condition ended the response early: it was cut off by
    /// the output-token limit. Never part of the assistant text.
    OutputTruncated(String),
    Done,
    Cancelled,
    Error(anyhow::Error),
}

#[cfg(test)]
mod tests;
