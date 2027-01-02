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
use std::collections::BTreeMap;

use ratatui::layout::Rect;
use ratatui_textarea::CursorMove;

use super::super::input::completion_textarea_context;
use crate::skills::policy::{EligibleSkill, SkillCompletionCatalog};
use crate::tui_reducer_state::{DraftPreservationContract, InlineCompletionLayout};

fn tool_start_update(id: Uuid, run_id: Option<Uuid>) -> UiUpdate {
    UiUpdate::ToolStart {
        id,
        name: "bash".to_string(),
        arguments: serde_json::json!({"command": "sleep 300"}),
        content_sections: vec![],
        title_arguments: vec![],
        run_id,
    }
}

fn tool_done_update(id: Uuid, run_id: Option<Uuid>) -> UiUpdate {
    UiUpdate::ToolDone {
        id,
        name: "bash".to_string(),
        result_section: crate::tui_reducer_state::ResultSection::plain("done"),
        summary: vec![],
        duration: Duration::ZERO,
        duration_available: true,
        content_sections: vec![],
        run_id,
    }
}

fn tool_error_update(id: Uuid, run_id: Option<Uuid>) -> UiUpdate {
    UiUpdate::ToolError {
        id,
        error: "failed".to_string(),
        duration: Duration::ZERO,
        duration_available: true,
        content_sections: vec![],
        run_id,
    }
}

#[derive(Clone, Copy)]
enum TerminalToolUpdate {
    Done,
    Error,
    Killed,
}

impl TerminalToolUpdate {
    fn for_call(self, id: Uuid) -> UiUpdate {
        match self {
            Self::Done => tool_done_update(id, None),
            Self::Error => tool_error_update(id, None),
            Self::Killed => UiUpdate::ToolKilled { id, run_id: None },
        }
    }
}

async fn record_driver_update(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    update: &UiUpdate,
    pending_run_ids: &mut PendingRunIds,
) {
    let context = textarea_ctx_from(textarea);
    process_one_update(
        state,
        textarea,
        command_tx,
        &context,
        update,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        pending_run_ids,
    )
    .await;
}

async fn execute_abort_effect(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    id: Uuid,
    reason: &str,
    pending_run_ids: &mut PendingRunIds,
) {
    let outcome = execute_effects(
        state,
        textarea,
        command_tx,
        vec![Effect::AbortTool {
            id,
            reason: reason.to_string(),
        }],
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        pending_run_ids,
    )
    .await;
    assert_eq!(outcome, ActionOutcome::Continue);
}

#[tokio::test]
async fn abort_tool_routes_a_root_call_as_a_bare_command_with_the_reason_verbatim() {
    let (mut state, mut textarea, command_tx, mut command_rx) = setup();
    let mut pending_run_ids = PendingRunIds::default();
    let tool_id = Uuid::new_v4();
    let reason = "  stop: wrong arguments\nand this line stays intact  ";

    record_driver_update(
        &mut state,
        &mut textarea,
        &command_tx,
        &tool_start_update(tool_id, None),
        &mut pending_run_ids,
    )
    .await;
    execute_abort_effect(
        &mut state,
        &mut textarea,
        &command_tx,
        tool_id,
        reason,
        &mut pending_run_ids,
    )
    .await;

    assert_eq!(
        command_rx.try_recv(),
        Ok(AgentCommand::AbortTool {
            id: tool_id,
            reason: reason.to_string(),
        })
    );
    assert!(command_rx.try_recv().is_err());
}

#[tokio::test]
async fn abort_tool_routes_a_subagent_call_to_its_owning_run() {
    let (mut state, mut textarea, command_tx, mut command_rx) = setup();
    let mut pending_run_ids = PendingRunIds::default();
    let tool_id = Uuid::new_v4();
    let subagent_run_id = Uuid::new_v4();
    state.start_subagent_run(crate::tui_reducer_state::SubagentRunInfo {
        run_id: subagent_run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "reviewer".to_string(),
        task: "review".to_string(),
        label: "Review".to_string(),
    });

    record_driver_update(
        &mut state,
        &mut textarea,
        &command_tx,
        &tool_start_update(tool_id, Some(subagent_run_id)),
        &mut pending_run_ids,
    )
    .await;
    execute_abort_effect(
        &mut state,
        &mut textarea,
        &command_tx,
        tool_id,
        "subagent reason",
        &mut pending_run_ids,
    )
    .await;

    assert_eq!(
        command_rx.try_recv(),
        Ok(AgentCommand::ForSubagent {
            run_id: subagent_run_id,
            command: Box::new(AgentCommand::AbortTool {
                id: tool_id,
                reason: "subagent reason".to_string(),
            }),
        })
    );
    assert!(command_rx.try_recv().is_err());
}

#[tokio::test]
async fn abort_tool_sends_nothing_for_an_unknown_or_already_finished_call() {
    for terminal_update in [
        TerminalToolUpdate::Done,
        TerminalToolUpdate::Error,
        TerminalToolUpdate::Killed,
    ] {
        let (mut state, mut textarea, command_tx, mut command_rx) = setup();
        let mut pending_run_ids = PendingRunIds::default();
        let tool_id = Uuid::new_v4();

        execute_abort_effect(
            &mut state,
            &mut textarea,
            &command_tx,
            tool_id,
            "unknown",
            &mut pending_run_ids,
        )
        .await;
        assert!(
            command_rx.try_recv().is_err(),
            "an unknown call id must not default to a root abort"
        );

        record_driver_update(
            &mut state,
            &mut textarea,
            &command_tx,
            &tool_start_update(tool_id, None),
            &mut pending_run_ids,
        )
        .await;
        let terminal_update = terminal_update.for_call(tool_id);
        record_driver_update(
            &mut state,
            &mut textarea,
            &command_tx,
            &terminal_update,
            &mut pending_run_ids,
        )
        .await;
        execute_abort_effect(
            &mut state,
            &mut textarea,
            &command_tx,
            tool_id,
            "finished",
            &mut pending_run_ids,
        )
        .await;

        assert!(
            command_rx.try_recv().is_err(),
            "a terminal update must make a later abort a no-op: {terminal_update:?}"
        );
    }
}

#[tokio::test]
async fn terminal_updates_preserve_duration_availability_into_bubbles() {
    for (is_error, duration_available, duration) in [
        (false, true, Duration::ZERO),
        (false, false, Duration::from_secs(3)),
        (true, true, Duration::ZERO),
        (true, false, Duration::from_secs(3)),
    ] {
        let (mut state, mut textarea, cmd_tx, _cmd_rx) = setup();
        let id = Uuid::new_v4();
        state.chat_entries.push(ChatEntry::ToolBubble {
            id,
            name: "read".into(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
                progress_arguments: vec![],
            }),
            collapsed: true,
        });
        let update = if is_error {
            UiUpdate::ToolError {
                id,
                error: "failed".into(),
                duration,
                duration_available,
                content_sections: vec![],
                run_id: None,
            }
        } else {
            UiUpdate::ToolDone {
                id,
                name: "read".into(),
                result_section: crate::tui_reducer_state::ResultSection::plain("ok"),
                summary: vec![],
                duration,
                duration_available,
                content_sections: vec![],
                run_id: None,
            }
        };
        let textarea_context = textarea_ctx_from(&textarea);
        process_one_update(
            &mut state,
            &mut textarea,
            &cmd_tx,
            &textarea_context,
            &update,
            &mut MouseDrag::default(),
            &mut NoopClipboard,
            &mut PendingRunIds::default(),
        )
        .await;
        assert!(matches!(
            &state.chat_entries[..],
            [ChatEntry::ToolBubble { state, .. }] if match state.as_ref() {
                ToolCallState::Done { duration: actual, duration_available: available, .. }
                | ToolCallState::Error { duration: actual, duration_available: available, .. } =>
                    *actual == duration && *available == duration_available,
                _ => false,
            }
        ));
    }
}

#[tokio::test]
async fn effect_batches_keep_input_and_command_order_and_stop_at_quit() {
    let (mut state, mut textarea, cmd_tx, mut cmd_rx) = setup();
    let outcome = execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        vec![
            Effect::SetInputText("  first prompt".to_string()),
            Effect::SubmitPrompt { steer: false },
            Effect::ClearTextarea,
            Effect::Paste("  second\n  prompt".to_string()),
            Effect::SubmitPrompt { steer: false },
            Effect::Quit,
            Effect::ClearTextarea,
            Effect::StopAgent,
        ],
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;

    assert_eq!(outcome, ActionOutcome::Quit);
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::Prompt("first prompt".to_string()))
    );
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::Prompt("second\nprompt".to_string()))
    );
    assert_eq!(textarea.lines(), &["second", "prompt"]);
    assert!(cmd_rx.try_recv().is_err());
}

#[tokio::test]
async fn aborting_tool_error_waits_for_idle_before_quitting() {
    let (mut state, mut textarea, cmd_tx, _cmd_rx) = setup();
    let tool_id = Uuid::new_v4();
    state.mode = TuiMode::Aborting;
    state.aborting_exit = true;
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "bash".to_string(),
    };
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: tool_id,
        name: "bash".to_string(),
        state: Box::new(ToolCallState::Pending {
            arguments: serde_json::json!({"command": "echo test"}),
            content_sections: vec![],
            title_arguments: vec![],
        }),
        collapsed: false,
    });

    let textarea_context = textarea_ctx_from(&textarea);
    let outcome = process_one_update(
        &mut state,
        &mut textarea,
        &cmd_tx,
        &textarea_context,
        &UiUpdate::ToolError {
            duration_available: true,
            id: tool_id,
            error: "aborted by user".to_string(),
            duration: Duration::ZERO,
            content_sections: vec![],
            run_id: None,
        },
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;

    assert_eq!(outcome, ActionOutcome::Continue);
    assert_eq!(
        state.mode,
        TuiMode::Aborting,
        "the terminal tool error must not bypass the aborting state"
    );

    let idle_outcome = process_one_update(
        &mut state,
        &mut textarea,
        &cmd_tx,
        &textarea_context,
        &UiUpdate::AgentIdle,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert_eq!(
        idle_outcome,
        ActionOutcome::Quit,
        "the following idle event should complete a ctrl-c abort"
    );
}

#[tokio::test]
async fn aborting_tool_error_then_idle_keeps_tui_open_for_escape() {
    let (mut state, mut textarea, cmd_tx, _cmd_rx) = setup();
    let tool_id = Uuid::new_v4();
    state.mode = TuiMode::Aborting;
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "bash".to_string(),
    };
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: tool_id,
        name: "bash".to_string(),
        state: Box::new(ToolCallState::Pending {
            arguments: serde_json::json!({"command": "echo test"}),
            content_sections: vec![],
            title_arguments: vec![],
        }),
        collapsed: false,
    });

    let textarea_context = textarea_ctx_from(&textarea);
    let tool_error_outcome = process_one_update(
        &mut state,
        &mut textarea,
        &cmd_tx,
        &textarea_context,
        &UiUpdate::ToolError {
            duration_available: true,
            id: tool_id,
            error: "aborted by user".to_string(),
            duration: Duration::ZERO,
            content_sections: vec![],
            run_id: None,
        },
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert_eq!(tool_error_outcome, ActionOutcome::Continue);

    let idle_outcome = process_one_update(
        &mut state,
        &mut textarea,
        &cmd_tx,
        &textarea_context,
        &UiUpdate::AgentIdle,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert_eq!(idle_outcome, ActionOutcome::Continue);
    assert_eq!(state.mode, TuiMode::Idle);
    assert_eq!(state.focus, Focus::MainInput);
    assert!(!state.aborting_exit);
}

#[tokio::test]
async fn tool_pending_ctrl_c_denies_tool_immediately() {
    let (mut state, mut textarea, cmd_tx, mut cmd_rx) = setup();
    let tool_id = uuid::Uuid::new_v4();
    // Simulate ToolPending arriving via domain event.
    let effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "read".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],

            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));

    let ctx = textarea_ctx_from(&textarea);
    let effects = presenter::update(&mut state, TuiEvent::Input(InputEvent::CtrlC), &ctx);
    assert!(effects.contains(&Effect::DenyTool {
        id: tool_id,
        reason: String::new(),
    }));
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::DenyTool {
            id: tool_id,
            reason: String::new(),
        })
    );
}

#[tokio::test]
async fn overlapping_approvals_resume_root_and_preserve_input() {
    for approve_subagent in [true, false] {
        let (mut state, _, cmd_tx, mut cmd_rx) = setup();
        state.mode = TuiMode::Streaming;
        let mut textarea = TextArea::from(vec!["unfinished draft".to_string()]);
        let root_tool_id = uuid::Uuid::new_v4();
        let subagent_tool_id = uuid::Uuid::new_v4();
        let subagent_run_id = uuid::Uuid::new_v4();
        state.start_subagent_run(crate::tui_reducer_state::SubagentRunInfo {
            run_id: subagent_run_id,
            bubble_id: uuid::Uuid::new_v4(),
            agent_type: "reviewer".to_string(),
            task: "review".to_string(),
            label: "Review".to_string(),
        });
        let mut pending_run_ids = PendingRunIds::default();
        // Approvals are shown in request order: the subagent asks first, so its
        // prompt is the head and the root's prompt waits behind it.
        for (id, run_id) in [
            (subagent_tool_id, Some(subagent_run_id)),
            (root_tool_id, None),
        ] {
            let context = textarea_ctx_from(&textarea);
            process_one_update(
                &mut state,
                &mut textarea,
                &cmd_tx,
                &context,
                &UiUpdate::ToolPending {
                    id,
                    name: "bash".to_string(),
                    arguments: serde_json::json!({"command": "echo ready"}),
                    content_sections: vec![],
                    title_arguments: vec![],
                    run_id,
                },
                &mut MouseDrag::default(),
                &mut NoopClipboard,
                &mut pending_run_ids,
            )
            .await;
        }
        let context = textarea_ctx_from(&textarea);
        state.prompt_button_focus = Some(crate::tui_reducer_state::PromptButton::Approve);
        let effects = presenter::update(
            &mut state,
            TuiEvent::Input(if approve_subagent {
                InputEvent::KeyInput(key_event(KeyCode::Enter))
            } else {
                InputEvent::CtrlC
            }),
            &context,
        );
        execute_effects(
            &mut state,
            &mut textarea,
            &cmd_tx,
            effects,
            &mut MouseDrag::default(),
            &mut NoopClipboard,
            &mut pending_run_ids,
        )
        .await;
        assert!(matches!(
            cmd_rx.try_recv(),
            Ok(AgentCommand::ForSubagent { run_id, command })
                if run_id == subagent_run_id
                    && if approve_subagent {
                        matches!(*command, AgentCommand::ApproveTool { id } if id == subagent_tool_id)
                    } else {
                        matches!(*command, AgentCommand::DenyTool { id, .. } if id == subagent_tool_id)
                    }
        ));
        assert!(
            matches!(state.focus, Focus::ToolApproval { tool_id, .. } if tool_id == root_tool_id),
            "root approval must remain actionable after approving the subagent: {:?}",
            state.focus
        );
        assert_eq!(
            state.active_view,
            crate::tui_reducer_state::ConversationView::Root
        );
        assert_eq!(state.agent_mode(), crate::AgentMode::ToolPending);
        assert_eq!(textarea.lines(), &["unfinished draft"]);

        let context = textarea_ctx_from(&textarea);
        state.prompt_button_focus = Some(crate::tui_reducer_state::PromptButton::Approve);
        let effects = presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
            &context,
        );
        execute_effects(
            &mut state,
            &mut textarea,
            &cmd_tx,
            effects,
            &mut MouseDrag::default(),
            &mut NoopClipboard,
            &mut pending_run_ids,
        )
        .await;
        assert_eq!(
            cmd_rx.try_recv(),
            Ok(AgentCommand::ApproveTool { id: root_tool_id })
        );
        assert_eq!(state.focus, Focus::MainInput);
        assert_eq!(textarea.lines(), &["unfinished draft"]);
    }
}

#[tokio::test]
async fn two_subagent_approvals_are_presented_fifo_and_route_to_their_own_runs() {
    let (mut state, mut textarea, cmd_tx, mut cmd_rx) = setup();
    state.mode = TuiMode::Streaming;
    let first_run_id = Uuid::new_v4();
    let second_run_id = Uuid::new_v4();
    for (run_id, task) in [(first_run_id, "first task"), (second_run_id, "second task")] {
        state.start_subagent_run(crate::tui_reducer_state::SubagentRunInfo {
            run_id,
            bubble_id: Uuid::new_v4(),
            agent_type: "reviewer".to_string(),
            task: task.to_string(),
            label: task.to_string(),
        });
    }
    let first_tool_id = Uuid::new_v4();
    let second_tool_id = Uuid::new_v4();
    let mut pending_run_ids = PendingRunIds::default();
    for (tool_id, run_id) in [
        (first_tool_id, first_run_id),
        (second_tool_id, second_run_id),
    ] {
        let context = textarea_ctx_from(&textarea);
        process_one_update(
            &mut state,
            &mut textarea,
            &cmd_tx,
            &context,
            &UiUpdate::ToolPending {
                id: tool_id,
                name: "bash".to_string(),
                arguments: serde_json::json!({"command": "echo ready"}),
                content_sections: vec![],
                title_arguments: vec![],
                run_id: Some(run_id),
            },
            &mut MouseDrag::default(),
            &mut NoopClipboard,
            &mut pending_run_ids,
        )
        .await;
    }

    assert!(matches!(
        state.focus,
        Focus::ToolApproval { tool_id, .. } if tool_id == first_tool_id
    ));
    assert!(matches!(
        state.active_view,
        crate::tui_reducer_state::ConversationView::Subagent { run_id, .. }
            if run_id == first_run_id
    ));

    let context = textarea_ctx_from(&textarea);
    state.prompt_button_focus = Some(crate::tui_reducer_state::PromptButton::Approve);
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &context,
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::ForSubagent { run_id, command })
            if run_id == first_run_id
                && matches!(*command, AgentCommand::ApproveTool { id } if id == first_tool_id)
    ));
    assert!(matches!(
        state.focus,
        Focus::ToolApproval { tool_id, .. } if tool_id == second_tool_id
    ));
    assert!(matches!(
        state.active_view,
        crate::tui_reducer_state::ConversationView::Subagent { run_id, .. }
            if run_id == second_run_id
    ));

    let context = textarea_ctx_from(&textarea);
    let effects = presenter::update(&mut state, TuiEvent::Input(InputEvent::CtrlC), &context);
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;
    let second_command = cmd_rx
        .try_recv()
        .expect("the second approval verdict should be sent");
    assert!(
        matches!(
            &second_command,
            AgentCommand::ForSubagent { run_id, command }
                if *run_id == second_run_id
                    && matches!(**command, AgentCommand::DenyTool { id, .. } if id == second_tool_id)
        ),
        "second verdict must target the second subagent and tool, got: {second_command:?}"
    );
    assert!(state.pending_approval_order.is_empty());
}

#[tokio::test]
async fn approval_enter_sends_approve_tool() {
    let (mut state, mut textarea, cmd_tx, mut cmd_rx) = setup();
    let tool_id = uuid::Uuid::new_v4();
    let setup_effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "read".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],

            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        setup_effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;

    let ctx = textarea_ctx_from(&textarea);
    state.prompt_button_focus = Some(crate::tui_reducer_state::PromptButton::Approve);
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &ctx,
    );
    assert!(effects.contains(&Effect::ApproveTool { id: tool_id }));
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert!(matches!(state.focus, Focus::MainInput));
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::ApproveTool { id: tool_id })
    );
}

#[tokio::test]
async fn approval_escape_sends_deny_tool() {
    let (mut state, mut textarea, cmd_tx, mut cmd_rx) = setup();
    let tool_id = uuid::Uuid::new_v4();
    let setup_effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "read".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],

            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        setup_effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;

    let ctx = textarea_ctx_from(&textarea);
    let effects = presenter::update(&mut state, TuiEvent::Input(InputEvent::CtrlC), &ctx);
    assert!(effects.contains(&Effect::DenyTool {
        id: tool_id,
        reason: String::new(),
    }));
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert!(matches!(state.focus, Focus::MainInput));
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::DenyTool {
            id: tool_id,
            reason: String::new(),
        })
    );
}

#[tokio::test]
async fn approval_leaves_the_draft_untouched_until_a_button_is_activated() {
    let (mut state, _, cmd_tx, _cmd_rx) = setup();
    let mut textarea = TextArea::from(vec!["hello world".to_string()]);
    configure_textarea(&mut textarea);
    let setup_effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: uuid::Uuid::new_v4(),
            name: "read".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],

            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        setup_effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert_eq!(textarea.lines(), &["hello world"]);
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));

    let context = textarea_ctx_from(&textarea);
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &context,
    );
    assert!(effects.is_empty());
    assert_eq!(textarea.lines(), &["hello world"]);
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
}

#[tokio::test]
async fn approval_hides_the_suggestion_overlay_and_reopens_it_when_resolved() {
    // Regression (backlog): typing a slash command and then receiving a
    // tool approval. Arming the approval must hide the overlay,
    // the per-action recompute must keep it hidden while the approval is
    // pending, and resolving the approval must bring it back together
    // with the restored draft.
    let (mut state, _, cmd_tx, mut cmd_rx) = setup();
    let mut mouse_drag = MouseDrag::default();
    let mut clipboard = NoopClipboard;
    let mut pending_run_ids = PendingRunIds::default();

    let mut textarea = TextArea::from(vec!["/mo".to_string()]);
    configure_textarea(&mut textarea);
    state.refresh_slash_overlay(&textarea.lines().join("\n"));
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::Suggestions { .. }
    ));

    let tool_id = Uuid::new_v4();
    let effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
    assert_eq!(textarea.lines(), &["/mo"]);

    // Typing a denial reason containing `/` must not reopen the overlay
    // while the approval is pending: the Driver recomputes it after every
    // key action.
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Char('/')))),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    state.refresh_slash_overlay(&textarea.lines().join("\n"));
    assert_eq!(
        state.slash_overlay,
        SlashOverlay::Hidden,
        "the recompute must not reopen the overlay during the approval"
    );

    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::DenyTool {
            id: tool_id,
            reason: String::new(),
        })
    );
    assert_eq!(
        textarea.lines(),
        &["//mo"],
        "the draft, including text typed during the approval, must stay"
    );
    textarea.input(key_event(KeyCode::Backspace));
    state.refresh_slash_overlay(&textarea.lines().join("\n"));
    assert!(
        matches!(state.slash_overlay, SlashOverlay::Suggestions { .. }),
        "the overlay must reopen from the restored draft, got {:?}",
        state.slash_overlay
    );
}

#[tokio::test]
async fn mouse_approve_restores_the_draft_and_reopens_the_suggestion_overlay() {
    // The key-action path recomputes the overlay after its effects; the
    // mouse path must do the same so approving with the button restores
    // the slash-command draft *and* its suggestion overlay.
    let (mut state, _, cmd_tx, mut cmd_rx) = setup();
    let mut mouse_drag = MouseDrag::default();
    let mut clipboard = NoopClipboard;
    let mut pending_run_ids = PendingRunIds::default();

    let mut textarea = TextArea::from(vec!["/mo".to_string()]);
    configure_textarea(&mut textarea);
    state.refresh_slash_overlay(&textarea.lines().join("\n"));
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::Suggestions { .. }
    ));

    let tool_id = Uuid::new_v4();
    let effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);

    state.layout.approve_button = ratatui::layout::Rect::new(1, 1, 12, 1);
    let effects = presenter::update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 2,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }),
        &textarea_ctx_from(&textarea),
    );
    assert_eq!(
        effects,
        vec![
            Effect::ApproveTool { id: tool_id },
            Effect::RestoreSlashOverlay
        ]
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::ApproveTool { id: tool_id })
    );
    // Mirrors the Driver's mouse branch.
    state.refresh_slash_overlay(&textarea.lines().join("\n"));
    assert_eq!(textarea.lines(), &["/mo"]);
    assert!(
        matches!(state.slash_overlay, SlashOverlay::Suggestions { .. }),
        "the overlay must reopen from the restored draft, got {:?}",
        state.slash_overlay
    );
}

#[tokio::test]
async fn approval_resolution_restores_the_models_picker_with_its_catalog() {
    // Regression: accepting `/models` opened the picker, then a tool
    // approval arrived. Hiding the overlay for the approval used to
    // destroy the fetched catalog — the draft text alone cannot
    // reproduce it — so resolving the approval fell back to a
    // suggestion list instead of the picker.
    let (mut state, _, cmd_tx, mut cmd_rx) = setup();
    let mut mouse_drag = MouseDrag::default();
    let mut clipboard = NoopClipboard;
    let mut pending_run_ids = PendingRunIds::default();

    let mut textarea = TextArea::from(vec!["/models deep".to_string()]);
    configure_textarea(&mut textarea);
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![ModelChoice {
            configured: None,
            configuration_warnings: Vec::new(),
            label: crate::tui_reducer_state::ChoiceLabel {
                identity: "stub/deepseek-v3".to_string(),
                details: Vec::new(),
            },
            reasoning_options: crate::llm::ReasoningEffortOptions::default(),
            initial_reasoning_effort: None,
            selection: crate::llm::ProviderModelOption {
                context_length_override: None,
                max_output_tokens_override: None,
                provider_connection: "stub".to_string(),
                model: crate::llm::ModelInfo {
                    pricing: None,
                    score: None,
                    id: "deepseek-v3".to_string(),
                    context_length: None,
                    max_output_tokens: None,
                    reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                    reasoning_efforts: None,
                    reasoning_default: None,
                    input_modalities: None,
                },
                reasoning_effort: None,
            },
            is_active: true,
            engine_name: None,
            catalog_context_length: None,
            selection_target: None,
            selection_preview_error: None,
            favorite_rank: None,
        }],
        filter: "deep".to_string(),
        selected: 0,
    };

    let tool_id = Uuid::new_v4();
    let effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
    assert!(
        matches!(
            state.parked_slash_overlay,
            Some(SlashOverlay::ModelPicker { .. })
        ),
        "the picker must be parked while the approval is pending, got {:?}",
        state.parked_slash_overlay
    );

    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::DenyTool {
            id: tool_id,
            reason: String::new(),
        })
    );
    assert_eq!(state.parked_slash_overlay, None);
    assert_eq!(textarea.lines(), &["/models deep"]);
    // The Driver's post-effect recompute reconciles the restored picker
    // with the restored draft (same filter, kept catalog).
    state.refresh_slash_overlay(&textarea.lines().join("\n"));
    let SlashOverlay::ModelPicker {
        choices, filter, ..
    } = &state.slash_overlay
    else {
        panic!(
            "the models picker must come back with the restored draft, got {:?}",
            state.slash_overlay
        );
    };
    assert_eq!(filter, "deep");
    assert_eq!(choices.len(), 1);
}

#[tokio::test]
async fn approval_input_never_interprets_slash_commands() {
    // The approval popup's input is plain text: no suggestion overlay
    // may open while typing a denial reason that starts with `/`, Tab
    // must not complete a command, and Enter must deny with the typed
    // reason instead of running the command.
    let (mut state, _, cmd_tx, mut cmd_rx) = setup();
    let mut mouse_drag = MouseDrag::default();
    let mut clipboard = NoopClipboard;
    let mut pending_run_ids = PendingRunIds::default();

    let mut textarea = TextArea::default();
    configure_textarea(&mut textarea);

    let tool_id = Uuid::new_v4();
    let effects = presenter::update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &textarea_ctx_from(&textarea),
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);

    // Type "/clear" as the denial reason, mirroring the driver loop:
    // key → effects → per-action recompute.
    for character in "/clear".chars() {
        let effects = presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Char(character)))),
            &textarea_ctx_from(&textarea),
        );
        execute_effects(
            &mut state,
            &mut textarea,
            &cmd_tx,
            effects,
            &mut mouse_drag,
            &mut clipboard,
            &mut pending_run_ids,
        )
        .await;
        state.refresh_slash_overlay(&textarea.lines().join("\n"));
        assert_eq!(
            state.slash_overlay,
            SlashOverlay::Hidden,
            "no suggestions while typing a denial reason containing `/`"
        );
    }
    assert_eq!(textarea.lines(), &["/clear"]);

    // Tab only moves button focus; it must not complete a slash command.
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Tab))),
        &textarea_ctx_from(&textarea),
    );
    assert!(effects.is_empty());
    assert_eq!(textarea.lines(), &["/clear"]);

    // Enter on the focused Deny button must deny with the typed reason, not
    // run `/clear`.
    state.prompt_button_focus = Some(crate::tui_reducer_state::PromptButton::Deny);
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea_ctx_from(&textarea),
    );
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::DenyTool { id, reason }, Effect::ClearTextarea, Effect::RestoreSlashOverlay]
                if *id == tool_id && reason == "/clear"
        ),
        "Enter must deny with the reason, got {effects:?}"
    );
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::DenyTool {
            id: tool_id,
            reason: "/clear".to_string(),
        })
    );
}

#[test]
fn escape_closes_help_popup_before_denying_pending_approval() {
    let (mut state, textarea, _cmd_tx, _cmd_rx) = setup();
    let tool_id = uuid::Uuid::new_v4();
    state.focus = Focus::HelpPopup;
    // Simulate tool still pending — put focus back after this test would
    // normally set it via ToolPending.
    let ctx = textarea_ctx_from(&textarea);
    let effects = presenter::update(&mut state, TuiEvent::Input(InputEvent::Escape), &ctx);
    // Escape from HelpPopup should close it without emitting DenyTool.
    assert!(matches!(state.focus, Focus::MainInput));
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::DenyTool { .. })),
        "no DenyTool should be emitted when closing help popup"
    );
    let _ = tool_id; // used in setup
}

#[tokio::test]
async fn clear_resets_the_transcript_and_tells_the_agent_to_start_a_new_session() {
    for command in ["/clear", "/reset"] {
        let (mut state, mut textarea, cmd_tx, mut cmd_rx) = setup();
        let engine: Arc<dyn Engine> = StubEngine::with_models(&[], "large");
        state.push_user_bubble("earlier question".to_string(), UserMessageState::Sent);
        let textarea_context = textarea_ctx_from(&textarea);
        presenter::update(
            &mut state,
            TuiEvent::Domain(DomainEvent::ContextUsage {
                estimated_tokens: 38_000,
                context_length: 98_000,
                source: crate::tui_reducer_state::ContextUsageSource::SerializedRequest,
            }),
            &textarea_context,
        );
        assert_eq!(
            state
                .active_context_usage()
                .map(crate::tui_reducer_state::format_context_usage_readout),
            Some("38K (39%)".to_string())
        );
        let (slash_effects, _) = split_slash_effects(submit(&mut state, &mut textarea, command));

        execute_slash_effects(&mut state, slash_effects, &engine, &cmd_tx).await;

        assert_eq!(
            state.active_context_usage(),
            None,
            "{command} must discard the previous session's footer readout"
        );
        assert!(matches!(
            state.chat_entries.as_slice(),
            [crate::tui_reducer_state::ChatEntry::Notice { .. }]
        ));
        // The prompt stays recallable with ↑ even though the transcript is gone.
        assert_eq!(state.input_history, vec!["earlier question".to_string()]);
        assert!(matches!(
            cmd_rx.try_recv().expect("a clear command"),
            AgentCommand::ClearContext
        ));
        let textarea_context = textarea_ctx_from(&textarea);
        presenter::update(
            &mut state,
            TuiEvent::Domain(DomainEvent::ContextUsage {
                estimated_tokens: 1_000,
                context_length: 98_000,
                source: crate::tui_reducer_state::ContextUsageSource::SerializedRequest,
            }),
            &textarea_context,
        );
        assert_eq!(
            state
                .active_context_usage()
                .map(crate::tui_reducer_state::format_context_usage_readout),
            Some("1K (1%)".to_string()),
            "the new session must still show its own estimate"
        );
    }
}

#[tokio::test]
async fn tui_run_outcome_follows_driver_events_with_the_headless_precedence() {
    let (mut state, mut textarea, cmd_tx, _cmd_rx) = setup();
    let mut pending_run_ids = PendingRunIds::default();
    let call_id = Uuid::nil();

    let textarea_context = textarea_ctx_from(&textarea);
    process_one_update(
        &mut state,
        &mut textarea,
        &cmd_tx,
        &textarea_context,
        &UiUpdate::Error {
            message: "subagent failed".into(),
            run_id: Some(Uuid::nil()),
        },
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::Success,
        "a subagent error must not change the run outcome"
    );

    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        vec![Effect::DenyTool {
            id: call_id,
            reason: String::new(),
        }],
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::ApprovalDenied,
        "a user denial is an approval denial, as in headless mode"
    );

    let textarea_context = textarea_ctx_from(&textarea);
    process_one_update(
        &mut state,
        &mut textarea,
        &cmd_tx,
        &textarea_context,
        &UiUpdate::Error {
            message: "provider failed".into(),
            run_id: None,
        },
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::GeneralError,
        "a root error outranks an approval denial"
    );

    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        vec![Effect::StopAgent],
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;
    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::GeneralError,
        "a stop request must not replace a recorded outcome"
    );

    pending_run_ids.record_stop_signal();
    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::Interrupted,
        "an external stop signal during a turn outranks every other outcome"
    );
}

#[tokio::test]
async fn stop_key_alone_keeps_the_run_outcome_successful() {
    let (mut state, mut textarea, cmd_tx, mut cmd_rx) = setup();
    let mut pending_run_ids = PendingRunIds::default();

    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        vec![Effect::StopAgent],
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;

    assert!(
        matches!(cmd_rx.try_recv(), Ok(AgentCommand::Stop { .. })),
        "the stop key must still stop the agent"
    );
    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::Success,
        "ctrl-c and Esc stop a turn without setting the exit code"
    );
}

#[test]
fn stop_signal_interrupts_the_run_in_every_state() {
    let mut pending_run_ids = PendingRunIds::default();
    pending_run_ids.record_stop_signal();
    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::Interrupted,
        "an external stop signal sets 130 regardless of the TUI state it arrives in"
    );
}

#[tokio::test]
async fn new_prompt_starts_a_fresh_run_outcome() {
    let (mut state, mut textarea, cmd_tx, _cmd_rx) = setup();
    let mut pending_run_ids = PendingRunIds::default();
    pending_run_ids.run_outcome.record_approval_denied();
    pending_run_ids.run_outcome.record_root_error();
    pending_run_ids.record_stop_signal();

    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        vec![Effect::SubmitPrompt { steer: false }],
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;

    assert_eq!(
        pending_run_ids.run_outcome,
        RunOutcome::default(),
        "only the latest turn decides the exit code"
    );
}

#[tokio::test]
async fn steer_keeps_the_running_turn_outcome() {
    let (mut state, mut textarea, cmd_tx, _cmd_rx) = setup();
    let mut pending_run_ids = PendingRunIds::default();
    pending_run_ids.run_outcome.record_approval_denied();

    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        vec![Effect::SubmitPrompt { steer: true }],
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut pending_run_ids,
    )
    .await;

    assert_eq!(
        pending_run_ids.run_outcome.exit_code(),
        crate::ExitCode::ApprovalDenied,
        "a steer joins the running turn, so its outcome must stay"
    );
}

// ── inline skill-completion acceptance ───────────────────────────────

fn completion_catalog(names: &[&str]) -> SkillCompletionCatalog {
    SkillCompletionCatalog::from_eligible_skills(
        names
            .iter()
            .map(|name| {
                (
                    (*name).to_string(),
                    EligibleSkill::new(*name, format!("{name} description")),
                )
            })
            .collect::<BTreeMap<_, _>>(),
    )
}

fn completion_textarea(lines: &[&str], row: usize, column: usize) -> TextArea<'static> {
    let mut textarea = TextArea::from(lines.to_vec());
    configure_textarea(&mut textarea);
    textarea.move_cursor(CursorMove::Jump(
        u16::try_from(row).expect("test row fits u16"),
        u16::try_from(column).expect("test column fits u16"),
    ));
    textarea
}

fn usable_completion_geometry(candidate_name: &str) -> InlineCompletionLayout {
    InlineCompletionLayout {
        panel_area: Rect::new(0, 0, 40, 4),
        content_area: Rect::new(1, 1, 38, 2),
        row_hitboxes: vec![(Rect::new(1, 1, 38, 1), candidate_name.to_string())],
        first_visible_row: 0,
        visible_rows: 1,
        ..Default::default()
    }
}

async fn run_completion_effects(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    effects: Vec<Effect>,
) {
    let outcome = execute_effects(
        state,
        textarea,
        command_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
    assert_eq!(outcome, ActionOutcome::Continue);
}

/// Type a fresh token through the real effect executor, one key at a time.
async fn type_completion_query(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    query: &str,
) {
    for character in query.chars() {
        run_completion_effects(
            state,
            textarea,
            command_tx,
            vec![Effect::TextareaKey(key_event(KeyCode::Char(character)))],
        )
        .await;
    }
}

/// Produce Tab's acceptance effect through the real Presenter, then return
/// both the effect and its contract for stale-identity mutation.
fn tab_acceptance(
    state: &mut AppState,
    textarea: &TextArea<'_>,
) -> (Effect, DraftPreservationContract) {
    let context = completion_textarea_context(state, textarea);
    let effects = presenter::update(
        state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Tab))),
        &context,
    );
    assert_eq!(
        effects.len(),
        1,
        "unexpected acceptance effects: {effects:?}"
    );
    let effect = effects.into_iter().next().expect("acceptance effect");
    let contract = match &effect {
        Effect::ReplaceInlineCompletionSpan(contract) => contract.clone(),
        _ => panic!("expected span replacement, got {effect:?}"),
    };
    (effect, contract)
}

async fn assert_acceptance_rejected_without_side_effects(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    command_rx: &mut mpsc::Receiver<AgentCommand>,
    effect: Effect,
) {
    let before_lines = textarea.lines().to_vec();
    let before_cursor = textarea.cursor();
    let before_selection = textarea.selection_range();
    let before_blobs = state.pasted_blobs.clone();

    run_completion_effects(state, textarea, command_tx, vec![effect]).await;

    assert_eq!(textarea.lines(), before_lines, "rejected text changed");
    assert_eq!(textarea.cursor(), before_cursor, "rejected caret moved");
    assert_eq!(
        textarea.selection_range(),
        before_selection,
        "rejected selection changed"
    );
    assert_eq!(state.pasted_blobs, before_blobs, "rejected blobs changed");
    assert!(
        command_rx.try_recv().is_err(),
        "rejected acceptance emitted an agent command"
    );
}

#[derive(Debug, Clone, Copy)]
enum StaleAcceptanceIdentity {
    Revision,
    Range,
    RawToken,
    CatalogGeneration,
    MissingFromCatalog,
    NoLongerMatching,
    NotSelected,
}

#[tokio::test]
async fn skill_acceptance_rejects_each_stale_preservation_identity() {
    for identity in [
        StaleAcceptanceIdentity::Revision,
        StaleAcceptanceIdentity::Range,
        StaleAcceptanceIdentity::RawToken,
        StaleAcceptanceIdentity::CatalogGeneration,
        StaleAcceptanceIdentity::MissingFromCatalog,
        StaleAcceptanceIdentity::NoLongerMatching,
        StaleAcceptanceIdentity::NotSelected,
    ] {
        let catalog = completion_catalog(&["code-review", "code-review-helpers"]);
        let (mut state, _unused_textarea, command_tx, mut command_rx) = setup();
        state.skill_completion_catalog = catalog;
        let mut textarea = completion_textarea(&["Please use  now"], 0, 11);
        type_completion_query(&mut state, &mut textarea, &command_tx, "@code").await;
        state.layout.inline_completion = usable_completion_geometry("code-review");
        let (_effect, mut contract) = tab_acceptance(&mut state, &textarea);

        match identity {
            StaleAcceptanceIdentity::Revision => {
                state.completion_revision = state.completion_revision.wrapping_add(1);
            }
            StaleAcceptanceIdentity::Range => contract.expected_range.start.column += 1,
            StaleAcceptanceIdentity::RawToken => contract.expected_raw = "@cod".to_string(),
            StaleAcceptanceIdentity::CatalogGeneration => {
                state.skill_completion_catalog = completion_catalog(&["code-review"]);
            }
            StaleAcceptanceIdentity::MissingFromCatalog => {
                // Keep the stale candidate in the completion state and all generation
                // identities current: only current catalog membership fails.
                state
                    .completion
                    .as_mut()
                    .expect("completion state")
                    .selected_name = Some("code-review-helpers".to_string());
                state.layout.inline_completion = usable_completion_geometry("code-review-helpers");
                let (_effect, helpers_contract) = tab_acceptance(&mut state, &textarea);
                contract = helpers_contract;
                state.skill_completion_catalog = completion_catalog(&["code-review"]);
                contract.expected_catalog_generation = state.skill_completion_catalog.generation();
                state
                    .completion
                    .as_mut()
                    .expect("completion state")
                    .query
                    .catalog_generation = contract.expected_catalog_generation;
            }
            StaleAcceptanceIdentity::NoLongerMatching => {
                // Make the current raw token/range/caret internally consistent
                // while retaining a selected candidate that no longer matches.
                textarea = completion_textarea(&["Please use @helpers now"], 0, 19);
                contract.expected_range.end.column = 19;
                contract.expected_raw = "@helpers".to_string();
                let completion_state = state.completion.as_mut().expect("completion state");
                completion_state.query.range = contract.expected_range;
                completion_state.query.raw = contract.expected_raw.clone();
                completion_state.query.terms = vec!["helpers".to_string()];
                completion_state.query.draft_revision = contract.expected_revision;
            }
            StaleAcceptanceIdentity::NotSelected => {
                state
                    .completion
                    .as_mut()
                    .expect("completion state")
                    .selected_name = Some("code-review-helpers".to_string());
                state.layout.inline_completion = InlineCompletionLayout {
                    row_hitboxes: vec![
                        (Rect::new(1, 1, 38, 1), "code-review".to_string()),
                        (Rect::new(1, 2, 38, 1), "code-review-helpers".to_string()),
                    ],
                    visible_rows: 2,
                    ..usable_completion_geometry("code-review")
                };
            }
        }

        assert_acceptance_rejected_without_side_effects(
            &mut state,
            &mut textarea,
            &command_tx,
            &mut command_rx,
            Effect::ReplaceInlineCompletionSpan(contract),
        )
        .await;
    }
}

#[tokio::test]
async fn skill_acceptance_rejects_text_raw_token_or_caret_changes_after_the_contract() {
    for mutation in ["text", "raw", "caret"] {
        let catalog = completion_catalog(&["code-review"]);
        let (mut state, _unused_textarea, command_tx, mut command_rx) = setup();
        state.skill_completion_catalog = catalog;
        let mut textarea = completion_textarea(&["Please use  now"], 0, 11);
        type_completion_query(&mut state, &mut textarea, &command_tx, "@code").await;
        state.layout.inline_completion = usable_completion_geometry("code-review");
        let (effect, _contract) = tab_acceptance(&mut state, &textarea);

        match mutation {
            "text" => {
                textarea.insert_str("x");
            }
            "raw" => {
                textarea.move_cursor(CursorMove::Back);
                textarea.delete_next_char();
                textarea.insert_str("E");
                assert_eq!(textarea.cursor(), (0, 16));
            }
            "caret" => {
                textarea.move_cursor(CursorMove::Back);
            }
            _ => unreachable!(),
        }

        assert_acceptance_rejected_without_side_effects(
            &mut state,
            &mut textarea,
            &command_tx,
            &mut command_rx,
            effect,
        )
        .await;
    }
}

#[tokio::test]
async fn skill_acceptance_preserves_multiline_unicode_prefix_suffix_and_caret() {
    let catalog = completion_catalog(&["code-review"]);
    let (mut state, _unused_textarea, command_tx, mut command_rx) = setup();
    state.skill_completion_catalog = catalog;
    let mut textarea = completion_textarea(
        &["first 🦀", "α Please use  now, @other", "last line"],
        1,
        "α Please use ".chars().count(),
    );
    type_completion_query(&mut state, &mut textarea, &command_tx, "@code").await;
    assert_eq!(
        textarea.lines(),
        &["first 🦀", "α Please use @code now, @other", "last line"]
    );
    state.layout.inline_completion = usable_completion_geometry("code-review");
    let (effect, contract) = tab_acceptance(&mut state, &textarea);
    assert_eq!(contract.expected_range.start.row, 1);
    assert_eq!(contract.expected_raw, "@code");

    run_completion_effects(&mut state, &mut textarea, &command_tx, vec![effect]).await;

    assert_eq!(
        textarea.lines(),
        &[
            "first 🦀",
            "α Please use skill code-review now, @other",
            "last line"
        ]
    );
    assert_eq!(
        textarea.cursor(),
        (1, "α Please use skill code-review".chars().count())
    );
    assert!(state.completion.is_none());
    assert!(command_rx.try_recv().is_err());
}

#[derive(Default)]
struct RecordingCompletionClipboard {
    writes: Vec<String>,
}

impl crate::tui_driver::ClipboardSink for RecordingCompletionClipboard {
    fn write_text(&mut self, text: String) -> crate::tui_driver::ClipboardOutcome {
        self.writes.push(text);
        crate::tui_driver::ClipboardOutcome::CopiedToSystemClipboard
    }
}

#[tokio::test]
async fn skill_acceptance_emits_only_replacement_and_has_no_observed_side_effects() {
    for key_code in [KeyCode::Tab, KeyCode::Enter] {
        let (mut state, _initial_textarea, command_tx, mut command_rx) = setup();
        state.skill_completion_catalog = completion_catalog(&["code-review"]);
        let mut textarea = completion_textarea(&["Please use  now"], 0, 11);
        type_completion_query(&mut state, &mut textarea, &command_tx, "@code").await;
        state.layout.inline_completion = usable_completion_geometry("code-review");

        let initial_chat_entries = state.chat_entries.len();
        let initial_history = state.input_history.clone();
        let initial_blobs = state.pasted_blobs.clone();
        let context = completion_textarea_context(&state, &textarea);
        let effects = presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(key_code))),
            &context,
        );
        assert!(
            matches!(
                effects.as_slice(),
                [Effect::ReplaceInlineCompletionSpan(contract)]
                    if contract.candidate_name == "code-review"
                        && contract.replacement == "skill code-review"
            ),
            "{key_code:?} acceptance must contain only the validated text replacement: {effects:?}"
        );

        let mut clipboard = RecordingCompletionClipboard::default();
        let outcome = execute_effects(
            &mut state,
            &mut textarea,
            &command_tx,
            effects,
            &mut MouseDrag::default(),
            &mut clipboard,
            &mut PendingRunIds::default(),
        )
        .await;

        assert_eq!(outcome, ActionOutcome::Continue);
        assert_eq!(textarea.lines(), &["Please use skill code-review now"]);
        assert_eq!(textarea.cursor(), (0, 28));
        assert!(
            command_rx.try_recv().is_err(),
            "{key_code:?} sent an agent command"
        );
        assert!(
            clipboard.writes.is_empty(),
            "{key_code:?} touched the clipboard"
        );
        assert_eq!(state.chat_entries.len(), initial_chat_entries);
        assert_eq!(state.input_history, initial_history);
        assert_eq!(state.pasted_blobs, initial_blobs);
        assert!(state.queued_steer_texts.is_empty());
        assert!(state.queued_agent_messages.is_empty());
        assert_eq!(state.mode, TuiMode::Idle);
        assert_eq!(state.focus, Focus::MainInput);
        assert!(state.pending_tool_approval().is_none());
        assert!(state.grant_dialog.is_none());
        assert!(state.completion.is_none());
    }
}

#[tokio::test]
async fn skill_acceptance_preserves_collapsed_markers_and_their_blob_store() {
    use ratatui::backend::TestBackend;
    use ratatui::style::Modifier;

    for key_code in [KeyCode::Tab, KeyCode::Enter] {
        let (mut state, mut textarea, command_tx, mut command_rx) = setup();
        state.skill_completion_catalog = completion_catalog(&["code-review"]);

        // Create a real collapsed paste, then put a suffix after the caret so
        // the rendered caret must cover that suffix, not the end of the line.
        run_completion_effects(
            &mut state,
            &mut textarea,
            &command_tx,
            vec![Effect::Paste("🦀".repeat(1_001))],
        )
        .await;
        assert_eq!(
            textarea.lines(),
            &["[Pasted text #1: 1 lines, 1,001 chars]"]
        );
        assert!(!state.pasted_blobs.is_empty());
        let blobs_before = state.pasted_blobs.clone();
        type_completion_query(&mut state, &mut textarea, &command_tx, " !").await;
        run_completion_effects(
            &mut state,
            &mut textarea,
            &command_tx,
            vec![Effect::TextareaKey(key_event(KeyCode::Left))],
        )
        .await;
        type_completion_query(&mut state, &mut textarea, &command_tx, "@code").await;
        assert_eq!(
            textarea.lines(),
            &["[Pasted text #1: 1 lines, 1,001 chars] @code!"]
        );

        let mut terminal = Terminal::new(TestBackend::new(100, 24)).expect("test terminal");
        let registry = crate::ToolRegistry::default();
        terminal
            .draw(|frame| render::render(frame, &mut state, &mut textarea, None, None, &registry))
            .expect("draw completion frame");
        assert!(state
            .layout
            .inline_completion
            .selected_row_is_usable(Some("code-review")));
        let context = completion_textarea_context(&state, &textarea);
        let effects = presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(key_code))),
            &context,
        );
        assert!(matches!(
            effects.as_slice(),
            [Effect::ReplaceInlineCompletionSpan(contract)] if contract.candidate_name == "code-review"
        ));
        run_completion_effects(&mut state, &mut textarea, &command_tx, effects).await;

        let visible_after = textarea.lines().join("\n");
        assert_eq!(
            visible_after,
            "[Pasted text #1: 1 lines, 1,001 chars] skill code-review!"
        );
        assert_eq!(textarea.cursor(), (0, 56), "{key_code:?} logical caret");
        assert_eq!(state.pasted_blobs, blobs_before);
        assert_eq!(
            state.pasted_blobs.expand(&visible_after),
            format!("{} skill code-review!", "🦀".repeat(1_001))
        );
        assert!(state.completion.is_none());
        assert!(command_rx.try_recv().is_err());

        terminal
            .draw(|frame| render::render(frame, &mut state, &mut textarea, None, None, &registry))
            .expect("draw accepted frame");
        let input_area = state.layout.input_area.rect;
        let buffer = terminal.backend().buffer();
        let reversed_cells = (input_area.y..input_area.bottom())
            .flat_map(|row| (input_area.x..input_area.right()).map(move |column| (column, row)))
            .filter(|position| buffer[*position].modifier.contains(Modifier::REVERSED))
            .collect::<Vec<_>>();
        assert_eq!(
            reversed_cells,
            vec![(57, 21)],
            "{key_code:?} rendered caret"
        );
        assert_eq!(buffer[(57, 21)].symbol(), "!");
    }
}
