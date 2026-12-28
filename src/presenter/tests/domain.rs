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

use super::keyboard::{grant_preview, model_picker_state, state_with_grant_dialog};
use super::*;
use crate::tui_reducer_state::{
    CompletionState, CompletionVisibility, DraftSnapshot, InlineCompletionLayout,
    LogicalDraftPosition, QueryOrigin,
};

#[test]
fn route_domain_logs_event_kind_and_mode_transition_without_chunk_text() {
    let log = crate::test_support::capture_logs(async {
        prime_domain_logging();
        let mut state = AppState::new();
        state.mode = TuiMode::Streaming;
        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::StreamChunk(
                "super-secret-assistant-text".to_string(),
            )),
            &empty_textarea(),
        );
    });
    assert!(
        log.contains("domain event handled"),
        "route_domain must log a state-transition event: {log}"
    );
    assert!(
        log.contains("event=\"StreamChunk\""),
        "the event's variant tag must be logged: {log}"
    );
    assert!(
        log.contains("mode_before=\"Streaming\"") && log.contains("mode_after=\"Streaming\""),
        "the mode transition must be logged: {log}"
    );
    assert!(
        !log.contains("super-secret-assistant-text"),
        "chunk payload text must never be logged: {log}"
    );
}

#[test]
fn route_domain_logs_correlation_id_for_tool_events() {
    let id = Uuid::new_v4();
    let log = crate::test_support::capture_logs(async {
        prime_domain_logging();
        let mut state = AppState::new();
        state.mode = TuiMode::Streaming;
        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::ToolStart {
                id,
                name: "read".to_string(),
                arguments: serde_json::json!({"path": "/secret/path"}),
                content_sections: vec![],
                title_arguments: vec![],
                run_id: None,
            }),
            &empty_textarea(),
        );
    });
    assert!(
        log.contains(&format!("correlation_id=Some({id})")),
        "the tool call's id must be logged for correlation: {log}"
    );
    assert!(
        !log.contains("/secret/path"),
        "tool arguments must never be logged: {log}"
    );
}

#[test]
fn subagent_started_does_not_auto_switch_the_active_view() {
    // Spawning a subagent must not yank focus away from whatever the user
    // was looking at — only an *interactive pause* (ToolPending /
    // ClarifyPending) belonging to the subagent does that.
    let mut state = AppState::new();
    let run_id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentStarted {
            run_id,
            call_id: Uuid::new_v4(),
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        }),
        &empty_textarea(),
    );
    assert_eq!(state.active_view, ConversationView::Root);
    assert!(!state.auto_switched_to_subagent);
}

#[test]
fn cancelled_subagent_releases_its_pending_tools_and_resumes_the_next_approval() {
    let mut state = AppState::new();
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
    for (run_id, tool_id) in [
        (first_run_id, first_tool_id),
        (second_run_id, second_tool_id),
    ] {
        state
            .subagent_conversations
            .get_mut(&run_id)
            .unwrap()
            .messages
            .push(ChatEntry::ToolBubble {
                id: tool_id,
                name: "bash".to_string(),
                state: Box::new(ToolCallState::Pending {
                    arguments: serde_json::json!({"command": "echo ready"}),
                    content_sections: vec![],
                    title_arguments: vec![],
                }),
                collapsed: true,
            });
        state.pending_approval_order.push(tool_id);
    }
    state.focus = Focus::ToolApproval {
        tool_id: first_tool_id,
        tool_name: "bash".to_string(),
    };
    state.note_interactive_pause(Some(first_run_id));

    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentDone {
            run_duration: None,
            run_id: first_run_id,
            status: "cancelled".to_string(),
            result: None,
        }),
        &empty_textarea(),
    );

    assert!(matches!(
        state.subagent_conversations[&first_run_id].messages.first(),
        Some(ChatEntry::ToolBubble { state, .. }) if matches!(state.as_ref(), ToolCallState::Killed)
    ));
    assert!(!state.running_subagents.contains_key(&first_run_id));
    assert!(state.running_subagents.contains_key(&second_run_id));
    assert_eq!(state.pending_approval_order, vec![second_tool_id]);
    assert!(matches!(
        state.focus,
        Focus::ToolApproval { tool_id, .. } if tool_id == second_tool_id
    ));
    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { run_id, .. } if run_id == second_run_id
    ));
}

#[test]
fn subagent_started_clears_transcript_without_seeding_a_synthetic_task_message() {
    // The task is shown via the real root `spawn_subagent` bubble
    // re-rendered as the subagent-view header (see
    // `render::project_for_draw`'s `subagent_view_bubble`) — the transcript
    // itself starts empty and only accumulates the subagent's own turns.
    let mut state = AppState::new();
    let run_id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentStarted {
            run_id,
            call_id: Uuid::new_v4(),
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        }),
        &empty_textarea(),
    );
    assert!(state.subagent_conversations[&run_id].messages.is_empty());
}

#[test]
fn subagent_tool_pending_auto_switches_view_and_arms_auto_return() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let run_id = tracked_subagent(&mut state);
    let id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: Some(run_id),
        }),
        &empty_textarea(),
    );
    assert!(
        matches!(state.active_view, ConversationView::Subagent { run_id: r, .. } if r == run_id),
        "expected auto-switch to the subagent's view, got {:?}",
        state.active_view
    );
    assert!(state.auto_switched_to_subagent);

    // Resolving the pause (denial) auto-returns since the switch was
    // automatic, not a manual navigation.
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDenied { id }),
        &empty_textarea(),
    );
    assert_eq!(state.active_view, ConversationView::Root);
    assert!(!state.auto_switched_to_subagent);
}

#[test]
fn subagent_tool_pending_for_a_different_running_subagent_auto_switches_away_from_a_finished_subagents_view_and_restores_it_on_resolve(
) {
    // Regression: with two subagents spawned, one already finished (and
    // the user manually drilled into its transcript) and a second still
    // running, an approval belonging to the *second* (background) subagent
    // must not be stranded behind the finished subagent's transcript — it
    // has to switch to the subagent that actually needs the approval, then
    // return to exactly the view the user was on before.
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;

    // First subagent finishes; user manually drills into its (now static)
    // transcript.
    let finished_run_id = tracked_subagent(&mut state);
    state.running_subagents.clear();
    state.switch_to_subagent_view(finished_run_id);
    assert!(!state.auto_switched_to_subagent);

    // Second subagent starts running in the background and hits a bash
    // approval.
    let running_run_id = Uuid::new_v4();
    state.start_subagent_run(crate::tui_reducer_state::SubagentRunInfo {
        run_id: running_run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "reviewer".to_string(),
        task: "run the test suite".to_string(),
        label: "Run tests".to_string(),
    });
    let id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id,
            name: "bash".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: Some(running_run_id),
        }),
        &empty_textarea(),
    );

    assert!(
        matches!(state.active_view, ConversationView::Subagent { run_id: r, .. } if r == running_run_id),
        "expected auto-switch to the subagent awaiting approval, got {:?}",
        state.active_view
    );
    assert!(state.auto_switched_to_subagent);

    // Resolving the approval must return to the finished subagent's view —
    // not Root, since that's what the user was actually looking at.
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDenied { id }),
        &empty_textarea(),
    );
    assert!(
        matches!(state.active_view, ConversationView::Subagent { run_id: r, .. } if r == finished_run_id),
        "expected to return to the previously-viewed finished subagent, got {:?}",
        state.active_view
    );
    assert!(!state.auto_switched_to_subagent);
}

#[test]
fn domain_clarify_pending_sets_tui_mode() {
    let mut state = AppState::new();
    state.clarify_banner_state.clarify_scroll_offset = 5; // stale value from a prior clarify banner
    let effects = update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ClarifyPending {
            id: Uuid::new_v4(),
            question: "Test?".to_string(),
            context: None,
            choices: None,
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(effects.contains(&Effect::ParkSlashOverlay));
    assert!(matches!(
        state.mode,
        TuiMode::ClarifyPending { ref question, choices: None, .. } if question == "Test?"
    ));
    // Scrolled to the bottom (clamped to max_scroll on render) so the
    // question and choices are visible immediately, not the stale offset.
    assert_eq!(state.clarify_banner_state.clarify_scroll_offset, usize::MAX);
}

#[test]
fn domain_pending_clarify_pending_resets_scroll_to_bottom() {
    let mut state = AppState::new();
    state.mode = TuiMode::Pending;
    state.clarify_banner_state.clarify_scroll_offset = 5; // stale value from a prior clarify banner
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ClarifyPending {
            id: Uuid::new_v4(),
            question: "Test?".to_string(),
            context: None,
            choices: None,
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));
    assert_eq!(state.clarify_banner_state.clarify_scroll_offset, usize::MAX);
}

#[test]
fn domain_streaming_clarify_pending_resets_scroll_to_bottom() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    state.clarify_banner_state.clarify_scroll_offset = 5; // stale value from a prior clarify banner
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ClarifyPending {
            id: Uuid::new_v4(),
            question: "Test?".to_string(),
            context: None,
            choices: None,
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));
    assert_eq!(state.clarify_banner_state.clarify_scroll_offset, usize::MAX);
}

#[test]
fn clarify_pending_survives_unrelated_tool_done_and_ends_on_its_own() {
    let tool_done = |id: Uuid| {
        TuiEvent::Domain(DomainEvent::ToolDone {
            id,
            name: "search".to_string(),
            result_section: ResultSection::plain(String::new()),
            summary: vec![],
            duration: std::time::Duration::from_secs(1),
            duration_available: true,
            content_sections: vec![],
            run_id: None,
        })
    };
    let mut state = AppState::new();
    let clarify_id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ClarifyPending {
            id: clarify_id,
            question: "Test?".to_string(),
            context: None,
            choices: None,
            run_id: None,
        }),
        &empty_textarea(),
    );

    update(&mut state, tool_done(Uuid::new_v4()), &empty_textarea());
    assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));

    update(&mut state, tool_done(clarify_id), &empty_textarea());
    assert_eq!(state.mode, TuiMode::Pending);
}

#[test]
fn prompts_are_shown_in_strict_arrival_order_across_approvals_and_clarifies() {
    let tool_pending = |id: Uuid| DomainEvent::ToolPending {
        id,
        name: "bash".to_string(),
        arguments: serde_json::json!({"command": "sleep 1"}),
        content_sections: vec![],
        title_arguments: vec![],
        run_id: None,
    };
    let tool_start = |id: Uuid| DomainEvent::ToolStart {
        id,
        name: "bash".to_string(),
        arguments: serde_json::json!({"command": "sleep 1"}),
        content_sections: vec![],
        title_arguments: vec![],
        run_id: None,
    };
    let clarify_pending = |id: Uuid| DomainEvent::ClarifyPending {
        id,
        question: "Which?".to_string(),
        context: None,
        choices: None,
        run_id: None,
    };
    let clarify_done = |id: Uuid| DomainEvent::ToolDone {
        id,
        name: "clarify".to_string(),
        result_section: ResultSection::plain(String::new()),
        summary: vec![],
        duration: std::time::Duration::from_secs(1),
        duration_available: true,
        content_sections: vec![],
        run_id: None,
    };

    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let (first_approval, clarify, second_approval) =
        (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());

    update(
        &mut state,
        TuiEvent::Domain(tool_pending(first_approval)),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        TuiEvent::Domain(clarify_pending(clarify)),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(tool_pending(second_approval)),
        &empty_textarea(),
    );

    // The clarify did not displace the approval on screen.
    assert!(effects.is_empty());
    assert!(matches!(state.mode, TuiMode::Streaming));
    assert!(matches!(
        state.focus,
        Focus::ToolApproval { tool_id, .. } if tool_id == first_approval
    ));

    // The first approval resolves: the clarify (earlier than the second
    // approval) is next.
    let effects = update(
        &mut state,
        TuiEvent::Domain(tool_start(first_approval)),
        &empty_textarea(),
    );
    assert!(matches!(
        state.mode,
        TuiMode::ClarifyPending { id, .. } if id == clarify
    ));
    assert_eq!(state.focus, Focus::MainInput);
    assert!(effects.contains(&Effect::ParkSlashOverlay));

    // After the clarify's call completes, the second approval follows.
    state.mode = TuiMode::Pending; // as set when the user answers
    update(
        &mut state,
        TuiEvent::Domain(clarify_done(clarify)),
        &empty_textarea(),
    );
    assert!(matches!(
        state.focus,
        Focus::ToolApproval { tool_id, .. } if tool_id == second_approval
    ));
    assert!(state.queued_clarifies.is_empty());
}

#[test]
fn approval_arriving_during_clarify_is_shown_after_the_answer() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let (clarify, approval) = (Uuid::new_v4(), Uuid::new_v4());
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ClarifyPending {
            id: clarify,
            question: "Which?".to_string(),
            context: None,
            choices: None,
            run_id: None,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: approval,
            name: "bash".to_string(),
            arguments: serde_json::json!({"command": "sleep 1"}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    state.mode = TuiMode::Pending; // as set when the user answers
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDone {
            duration_available: true,
            id: clarify,
            name: "clarify".to_string(),
            result_section: ResultSection::plain(String::new()),
            summary: vec![],
            duration: std::time::Duration::from_secs(1),
            content_sections: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(matches!(
        state.focus,
        Focus::ToolApproval { tool_id, .. } if tool_id == approval
    ));
}

#[test]
fn tool_start_during_clarify_keeps_its_bubble_and_title_arguments() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ClarifyPending {
            id: Uuid::new_v4(),
            question: "Which?".to_string(),
            context: None,
            choices: None,
            run_id: None,
        }),
        &empty_textarea(),
    );
    let search = Uuid::new_v4();
    let title_arguments = vec![("pattern".to_string(), serde_json::json!("a|b"))];
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolStart {
            id: search,
            name: "search".to_string(),
            arguments: serde_json::json!({"pattern": "a|b"}),
            content_sections: vec![],
            title_arguments: title_arguments.clone(),
            run_id: None,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDone {
            duration_available: true,
            id: search,
            name: "search".to_string(),
            result_section: ResultSection::plain(String::new()),
            summary: vec![],
            duration: std::time::Duration::from_secs(1),
            content_sections: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));
    let Some(ChatEntry::ToolBubble { state: bubble, .. }) = state.find_tool_bubble_mut(search)
    else {
        panic!("search bubble missing");
    };
    assert!(matches!(
        bubble.as_ref(),
        ToolCallState::Done { title_arguments: shown, .. } if *shown == title_arguments
    ));
}

#[test]
fn subagent_engine_configuration_is_retained_for_its_conversation_view() {
    let mut state = AppState::new();
    let run_id = Uuid::new_v4();

    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentEngineConfigured {
            run_id,
            engine: crate::llm::engine::EngineDisplayInfo {
                config_modified: false,
                engine_name: "ollama/local2".to_string(),
                provider_connection: "ollama".to_string(),
                model: "subagent-model".to_string(),
                reasoning_effort: None,
                compaction_engine: None,
                inherits_parent_runtime: false,
            },
        }),
        &empty_textarea(),
    );

    assert_eq!(
        state.subagent_engine_displays.get(&run_id),
        Some(&crate::llm::engine::EngineDisplayInfo {
            config_modified: false,
            engine_name: "ollama/local2".to_string(),
            provider_connection: "ollama".to_string(),
            model: "subagent-model".to_string(),
            reasoning_effort: None,
            compaction_engine: None,
            inherits_parent_runtime: false,
        })
    );
}

#[test]
fn header_bubble_stays_expanded_after_the_subagent_finishes() {
    // Regression: a bubble the user manually expanded while the subagent
    // was still running must stay expanded once it finishes — the user
    // may still want to inspect the header (task/result) after the fact.
    let bubble_id = Uuid::new_v4();
    let run_id = Uuid::new_v4();
    let mut state = AppState::new();

    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentStarted {
            run_id,
            call_id: bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolStart {
            id: bubble_id,
            name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(
        matches!(&state.chat_entries[0], ChatEntry::ToolBubble { collapsed, .. } if *collapsed),
        "spawn_subagent bubbles start collapsed by default"
    );

    // User manually expands the header bubble while the subagent runs.
    state.switch_to_subagent_view(run_id);
    state.layout.header_bubble = ratatui::layout::Rect::new(0, 0, 40, 4);
    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 5,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
            column: 5,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    assert!(
        matches!(&state.chat_entries[0], ChatEntry::ToolBubble { collapsed, .. } if !*collapsed),
        "click must have expanded the header bubble"
    );

    // The subagent finishes: its final `ToolDone` (the spawn_subagent
    // call itself completing) and `SubagentDone` (bookkeeping) arrive.
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDone {
            duration_available: true,
            id: bubble_id,
            name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
            result_section: ResultSection::plain(String::new()),
            summary: vec![],
            duration: std::time::Duration::from_secs(1),
            content_sections: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentDone {
            run_duration: None,
            run_id,
            status: "done".to_string(),
            result: None,
        }),
        &empty_textarea(),
    );

    assert!(
        matches!(&state.chat_entries[0], ChatEntry::ToolBubble { collapsed, .. } if !*collapsed),
        "the header bubble must still be expanded after the subagent finishes"
    );
}

#[test]
fn domain_stream_done_transitions_mode_to_idle() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamDone),
        &empty_textarea(),
    );
    assert_eq!(state.mode, TuiMode::Idle);
}

#[test]
fn domain_stream_done_preserves_manual_scroll_position() {
    // Regression test: a response completing must not override a
    // manual scroll-up (e.g. to view an earlier subagent bubble) by
    // force-snapping the chat back to the bottom.
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    state.conversation.scroll_locked = false;
    state.conversation.scroll_offset = 12;
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamDone),
        &empty_textarea(),
    );
    assert!(!state.conversation.scroll_locked);
    assert_eq!(state.conversation.scroll_offset, 12);
}

#[test]
fn domain_stream_cancelled_preserves_manual_scroll_position() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    state.conversation.scroll_locked = false;
    state.conversation.scroll_offset = 12;
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamCancelled),
        &empty_textarea(),
    );
    assert!(!state.conversation.scroll_locked);
    assert_eq!(state.conversation.scroll_offset, 12);
}

#[test]
fn domain_stream_thinking_chunk_appends_to_partial_thinking_text_while_streaming() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    state.conversation.scroll_locked = true;
    state.conversation.scroll_offset = 7;
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamThinkingChunk("pondering...".to_string())),
        &empty_textarea(),
    );
    assert_eq!(state.turn_buffer.partial_thinking_text, "pondering...");
    assert!(
        state.turn_buffer.partial_assistant_text.is_empty(),
        "thinking must not contaminate the assistant text accumulator"
    );
    assert_eq!(
        state.conversation.scroll_offset, 0,
        "scroll-locked must snap to bottom"
    );
}

#[test]
fn domain_streaming_interleaved_thinking_and_response_flush_into_separate_bubbles_in_order() {
    // A turn that alternates thinking → response → thinking with no tool
    // call in between must still split into one bubble per segment, in
    // chronological order, rather than merging every thinking fragment
    // into one bubble and every response fragment into another.
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    for event in [
        DomainEvent::StreamThinkingChunk("first thought".to_string()),
        DomainEvent::StreamChunk("first reply".to_string()),
        DomainEvent::StreamThinkingChunk("second thought".to_string()),
        DomainEvent::StreamChunk("second reply".to_string()),
        DomainEvent::StreamDone,
    ] {
        update(&mut state, TuiEvent::Domain(event), &empty_textarea());
    }

    assert_eq!(state.chat_entries.len(), 4, "{:?}", state.chat_entries);
    assert!(matches!(
        &state.chat_entries[0],
        ChatEntry::ThinkingMessage { text, .. } if text == "first thought"
    ));
    assert!(matches!(
        &state.chat_entries[1],
        ChatEntry::AssistantMessage { text, .. } if text == "first reply"
    ));
    assert!(matches!(
        &state.chat_entries[2],
        ChatEntry::ThinkingMessage { text, .. } if text == "second thought"
    ));
    assert!(matches!(
        &state.chat_entries[3],
        ChatEntry::AssistantMessage { text, .. } if text == "second reply"
    ));
}

#[test]
fn domain_error_commits_streamed_text_before_the_error_line() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    for event in [
        DomainEvent::StreamChunk("half a resp".to_string()),
        DomainEvent::Error {
            message: "stream failed".to_string(),
            run_id: None,
        },
    ] {
        update(&mut state, TuiEvent::Domain(event), &empty_textarea());
    }

    assert!(
        matches!(
            &state.chat_entries[..],
            [
                ChatEntry::AssistantMessage { text, .. },
                ChatEntry::ErrorLine { .. }
            ] if text == "half a resp"
        ),
        "{:?}",
        state.chat_entries
    );
}

#[test]
fn subagent_token_interleaved_thinking_and_response_flush_into_separate_bubbles_in_order() {
    // Mirrors `domain_streaming_interleaved_thinking_and_response_flush_into_separate_bubbles_in_order`
    // for a subagent conversation: `SubagentToken`'s `is_thinking` flag must
    // route each fragment to the subagent's own `TurnBuffer` the same way the
    // root's `StreamThinkingChunk`/`StreamChunk` do, rather than merging
    // thinking and response text into a single blob (the bug this test
    // guards against).
    let mut state = AppState::new();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "reviewer".to_string(),
        task: "look into flaky test".to_string(),
        label: "Investigate flaky test".to_string(),
    });
    for (text, is_thinking) in [
        ("first thought", true),
        ("first reply", false),
        ("second thought", true),
        ("second reply", false),
    ] {
        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::SubagentToken {
                run_id,
                text: text.to_string(),
                is_thinking,
            }),
            &empty_textarea(),
        );
    }
    state.flush_subagent_partial_text(run_id);

    let conversation = state
        .subagent_conversations
        .get(&run_id)
        .expect("conversation");
    assert_eq!(
        conversation.messages.len(),
        4,
        "{:?}",
        conversation.messages
    );
    assert!(matches!(
        &conversation.messages[0],
        ChatEntry::ThinkingMessage { text, .. } if text == "first thought"
    ));
    assert!(matches!(
        &conversation.messages[1],
        ChatEntry::AssistantMessage { text, .. } if text == "first reply"
    ));
    assert!(matches!(
        &conversation.messages[2],
        ChatEntry::ThinkingMessage { text, .. } if text == "second thought"
    ));
    assert!(matches!(
        &conversation.messages[3],
        ChatEntry::AssistantMessage { text, .. } if text == "second reply"
    ));
}

#[test]
fn subagent_context_usage_is_kept_per_run_and_selected_only_for_drilled_view() {
    let mut state = AppState::new();
    let first_run_id = Uuid::new_v4();
    let second_run_id = Uuid::new_v4();
    for (run_id, label) in [(first_run_id, "First"), (second_run_id, "Second")] {
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id: Uuid::new_v4(),
            agent_type: "reviewer".to_string(),
            task: format!("Review {label}"),
            label: label.to_string(),
        });
    }
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentContextUsage {
            run_id: first_run_id,
            estimated_tokens: 2_000,
            context_length: 16_000,
            source: ContextUsageSource::SerializedRequest,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentContextUsage {
            run_id: second_run_id,
            estimated_tokens: 6_000,
            context_length: 32_000,
            source: ContextUsageSource::ModelView,
        }),
        &empty_textarea(),
    );

    assert_eq!(
        state.context_usage, None,
        "a background subagent's report must not overwrite root usage"
    );
    assert_eq!(
        state.active_context_usage(),
        None,
        "root view selects root usage"
    );

    state.switch_to_subagent_view(first_run_id);
    assert_eq!(
        state.active_context_usage(),
        Some(ContextUsage {
            estimated_tokens: 2_000,
            context_length: 16_000,
            source: ContextUsageSource::SerializedRequest,
        })
    );
    state.switch_to_subagent_view(second_run_id);
    assert_eq!(
        state.active_context_usage(),
        Some(ContextUsage {
            estimated_tokens: 6_000,
            context_length: 32_000,
            source: ContextUsageSource::ModelView,
        })
    );

    state.switch_to_root_view();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ContextUsage {
            estimated_tokens: 8_000,
            context_length: 64_000,
            source: ContextUsageSource::ModelView,
        }),
        &empty_textarea(),
    );
    assert_eq!(
        state.active_context_usage(),
        Some(ContextUsage {
            estimated_tokens: 8_000,
            context_length: 64_000,
            source: ContextUsageSource::ModelView,
        }),
        "root view returns to root usage"
    );

    state.switch_to_subagent_view(first_run_id);
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentDone {
            run_duration: None,
            run_id: first_run_id,
            status: "success".to_string(),
            result: Some("done".to_string()),
        }),
        &empty_textarea(),
    );
    assert_eq!(
        state.active_context_usage(),
        Some(ContextUsage {
            estimated_tokens: 2_000,
            context_length: 16_000,
            source: ContextUsageSource::SerializedRequest,
        }),
        "finished subagent readout remains available while its transcript is drilled in"
    );
}

#[test]
fn compaction_activity_is_scoped_and_preserves_agent_mode() {
    let mut state = AppState::new();
    let root_request_id = Uuid::new_v4();
    let subagent_run_id = Uuid::new_v4();
    let subagent_request_id = Uuid::new_v4();
    for (run_id, request_id) in [
        (None, root_request_id),
        (Some(subagent_run_id), subagent_request_id),
    ] {
        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::CompactionActivity {
                run_id,
                request_id,
                active: true,
            }),
            &empty_textarea(),
        );
    }
    assert_eq!(state.mode, TuiMode::Idle);
    assert_eq!(state.compaction_requests.len(), 2);
    for request_id in [Uuid::new_v4(), root_request_id] {
        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::CompactionActivity {
                run_id: None,
                request_id,
                active: false,
            }),
            &empty_textarea(),
        );
        if request_id != root_request_id {
            assert_eq!(state.compaction_requests.get(&None), Some(&root_request_id));
        }
    }
    assert!(!state.compaction_requests.contains_key(&None));
    assert_eq!(
        state.compaction_requests.get(&Some(subagent_run_id)),
        Some(&subagent_request_id)
    );
    state.clear_conversation();
    assert!(state.compaction_requests.is_empty());
}

#[test]
fn compaction_replaces_the_stale_root_footer_value() {
    let mut state = AppState::new();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ContextUsage {
            estimated_tokens: 76_915,
            context_length: 98_304,
            source: ContextUsageSource::SerializedRequest,
        }),
        &empty_textarea(),
    );
    assert!(state.context_usage.is_some());

    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ContextUsage {
            estimated_tokens: 9_854,
            context_length: 98_304,
            source: ContextUsageSource::ModelView,
        }),
        &empty_textarea(),
    );

    assert_eq!(
        state.active_context_usage(),
        Some(ContextUsage {
            estimated_tokens: 9_854,
            context_length: 98_304,
            source: ContextUsageSource::ModelView,
        }),
        "post-compaction model-view estimate replaces the stale request estimate"
    );
}

#[test]
fn compaction_usage_update_does_not_interrupt_the_follow_up_response_state() {
    let mut state = AppState::new();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamDone),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ContextUsage {
            estimated_tokens: 9_854,
            context_length: 98_304,
            source: ContextUsageSource::ModelView,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamStarted),
        &empty_textarea(),
    );

    assert_eq!(state.mode, TuiMode::Streaming);
    assert_eq!(
        state.active_context_usage().map(|usage| usage.source),
        Some(ContextUsageSource::ModelView)
    );
}

#[test]
fn domain_stream_started_clears_partial_thinking_text() {
    let mut state = AppState::new();
    state.mode = TuiMode::Pending;
    state.turn_buffer.partial_thinking_text = "stale thinking".to_string();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamStarted),
        &empty_textarea(),
    );
    assert!(state.turn_buffer.partial_thinking_text.is_empty());
}

#[test]
fn confirm_expired_event_clears_double_press_abort_mode() {
    let mut state = AppState::new();
    state.mode = TuiMode::DoublePressAbort {
        pressed_at: Instant::now(),
        return_to: Box::new(TuiMode::Streaming),
        armed_by: ConfirmKey::CtrlC,
    };
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ConfirmExpired),
        &empty_textarea(),
    );
    assert_eq!(state.mode, TuiMode::Streaming);
}

#[test]
fn stream_chunk_during_double_press_abort_preserves_confirm_window() {
    // A StreamChunk must not destroy the DoublePressAbort mode — the user
    // must still be able to land the second Esc while the model streams.
    let mut state = AppState::new();
    let pressed_at = Instant::now();
    state.mode = TuiMode::DoublePressAbort {
        pressed_at,
        return_to: Box::new(TuiMode::Streaming),
        armed_by: ConfirmKey::CtrlC,
    };
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamChunk("hello".to_string())),
        &empty_textarea(),
    );
    assert!(
        matches!(state.mode, TuiMode::DoublePressAbort { .. }),
        "DoublePressAbort must survive a StreamChunk"
    );
    assert_eq!(
        state.turn_buffer.partial_assistant_text, "hello",
        "chunk must still be appended"
    );
}

#[test]
fn subagent_done_records_outcome_and_freezes_elapsed_duration() {
    for (status, expected_outcome) in [
        ("success", SubagentOutcome::Success),
        ("unstructured", SubagentOutcome::Success),
        ("failure", SubagentOutcome::Error),
        ("cancelled", SubagentOutcome::Cancelled),
    ] {
        let mut state = AppState::new();
        let run_id = Uuid::new_v4();
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id: Uuid::new_v4(),
            agent_type: "explore".into(),
            task: "task".into(),
            label: "label".into(),
        });
        assert_eq!(state.subagent_conversations[&run_id].outcome, None);

        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::SubagentDone {
                run_duration: None,
                run_id,
                status: status.to_string(),
                result: None,
            }),
            &empty_textarea(),
        );

        let conversation = &state.subagent_conversations[&run_id];
        assert_eq!(conversation.outcome, Some(expected_outcome), "{status}");
        assert!(conversation.finished_at.is_some(), "{status}");
    }
}

#[test]
fn cancelled_subagent_rejects_late_interactive_prompts() {
    let mut state = AppState::new();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "default".into(),
        task: "task".into(),
        label: "label".into(),
    });
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::SubagentDone {
            run_id,
            status: "cancelled".into(),
            result: None,
            run_duration: None,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ClarifyPending {
            id: Uuid::new_v4(),
            question: "late question".into(),
            context: None,
            choices: None,
            run_id: Some(run_id),
        }),
        &empty_textarea(),
    );
    assert!(!state.is_approval_pending());
    assert!(!matches!(state.mode, TuiMode::ClarifyPending { .. }));
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: Uuid::new_v4(),
            name: "bash".into(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: Some(run_id),
        }),
        &empty_textarea(),
    );
    assert!(!state.is_approval_pending());
}

#[test]
fn domain_agent_idle_while_aborting_cancels_queued_steers() {
    let mut state = AppState::new();
    state.mode = TuiMode::Aborting;
    state.queue_steer_message("steer me".to_string());
    state.steer_indicator = true;

    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::AgentIdle),
        &empty_textarea(),
    );

    assert_eq!(state.mode, TuiMode::Idle);
    assert!(state.queued_steer_texts.is_empty());
    assert!(!state.steer_indicator);
    assert!(state.chat_entries.iter().any(|entry| matches!(
        entry,
        ChatEntry::UserMessage { text, state: UserMessageState::Cancelled } if text == "steer me"
    )));
}

fn clarify_pending_event(id: Uuid) -> TuiEvent {
    TuiEvent::Domain(DomainEvent::ClarifyPending {
        id,
        question: "Which?".to_string(),
        context: None,
        choices: None,
        run_id: None,
    })
}

fn clarify_done_event(id: Uuid) -> TuiEvent {
    TuiEvent::Domain(DomainEvent::ToolDone {
        id,
        name: "clarify".to_string(),
        result_section: ResultSection::plain(String::new()),
        summary: vec![],
        duration: std::time::Duration::from_secs(1),
        duration_available: true,
        content_sections: vec![],
        run_id: None,
    })
}

fn approval_pending_event(id: Uuid) -> TuiEvent {
    TuiEvent::Domain(DomainEvent::ToolPending {
        id,
        name: "bash".to_string(),
        arguments: serde_json::json!({}),
        content_sections: vec![],
        title_arguments: vec![],
        run_id: None,
    })
}

#[test]
fn restore_agents_popup_after_clarify_answer() {
    let mut state = AppState::new();
    state.mode = TuiMode::Pending;
    state.open_agents_popup();
    state.agents_popup.scroll_offset = 4;
    let id = Uuid::new_v4();
    update(&mut state, clarify_pending_event(id), &empty_textarea());
    assert_ne!(state.focus, Focus::AgentsPopup);
    update(&mut state, clarify_done_event(id), &empty_textarea());
    assert_eq!(state.focus, Focus::AgentsPopup);
    assert_eq!(state.agents_popup.scroll_offset, 4);
}

#[test]
fn restore_agents_popup_after_mixed_queue_only_once_and_shows_stranded_approval() {
    // Approval first, then clarify queued behind it.
    let mut state = AppState::new();
    state.mode = TuiMode::Pending;
    state.open_agents_popup();
    let (approval, clarify) = (Uuid::new_v4(), Uuid::new_v4());
    update(
        &mut state,
        approval_pending_event(approval),
        &empty_textarea(),
    );
    update(
        &mut state,
        clarify_pending_event(clarify),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDenied { id: approval }),
        &empty_textarea(),
    );
    assert_ne!(state.focus, Focus::AgentsPopup);
    assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));
    update(&mut state, clarify_done_event(clarify), &empty_textarea());
    assert_eq!(state.focus, Focus::AgentsPopup);

    // Clarify first, approval queued behind it must be shown once answered.
    let mut state = AppState::new();
    state.mode = TuiMode::Pending;
    state.open_agents_popup();
    let (clarify, approval) = (Uuid::new_v4(), Uuid::new_v4());
    update(
        &mut state,
        clarify_pending_event(clarify),
        &empty_textarea(),
    );
    update(
        &mut state,
        approval_pending_event(approval),
        &empty_textarea(),
    );
    update(&mut state, clarify_done_event(clarify), &empty_textarea());
    assert!(matches!(state.focus, Focus::ToolApproval { tool_id, .. } if tool_id == approval));
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDenied { id: approval }),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::AgentsPopup);
}

#[test]
fn restore_agents_popup_cleared_on_abort_and_absent_on_fresh_state() {
    assert!(AppState::new().agents_popup_restore.is_none());
    for event in [DomainEvent::StreamCancelled, DomainEvent::AgentIdle] {
        let mut state = AppState::new();
        state.mode = TuiMode::Pending;
        state.open_agents_popup();
        let id = Uuid::new_v4();
        update(&mut state, approval_pending_event(id), &empty_textarea());
        assert!(state.agents_popup_restore.is_some());
        update(&mut state, TuiEvent::Domain(event), &empty_textarea());
        assert!(state.agents_popup_restore.is_none());
        assert_ne!(state.focus, Focus::AgentsPopup);
    }
}

#[test]
fn subagent_addressing_tool_titles_show_the_label_with_a_short_run_id() {
    let mut state = AppState::new();
    let run_id = tracked_subagent(&mut state);
    let unknown_run_id = Uuid::new_v4();
    for (name, addressed) in [
        ("steer_subagent", run_id),
        ("get_subagent_status", run_id),
        ("steer_subagent", unknown_run_id),
    ] {
        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::ToolPending {
                id: Uuid::new_v4(),
                name: name.to_string(),
                arguments: serde_json::json!({"run_id": addressed.to_string()}),
                content_sections: vec![],
                title_arguments: vec![(
                    "run_id".to_string(),
                    serde_json::json!(addressed.to_string()),
                )],
                run_id: None,
            }),
            &empty_textarea(),
        );
    }
    let titles: Vec<String> = state
        .chat_entries
        .iter()
        .filter_map(|entry| match entry {
            ChatEntry::ToolBubble { state, .. } => match state.as_ref() {
                ToolCallState::Pending {
                    title_arguments, ..
                } => title_arguments[0].1.as_str().map(str::to_string),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let short_id: String = run_id.to_string().chars().take(8).collect();
    let expected = format!("Investigate flaky test ({short_id})");
    assert_eq!(titles[0], expected);
    assert_eq!(titles[1], expected);
    assert_eq!(titles[2], unknown_run_id.to_string());
}

// Domain ownership and completion parking at the presenter/domain seam.

fn domain_completion_catalog(names: &[&str]) -> crate::skills::policy::SkillCompletionCatalog {
    crate::skills::policy::SkillCompletionCatalog::from_eligible_skills(
        names
            .iter()
            .map(|name| {
                (
                    (*name).to_string(),
                    crate::skills::policy::EligibleSkill::new(*name, format!("{name} description")),
                )
            })
            .collect(),
    )
}

fn domain_completion_draft(text: &str) -> DraftSnapshot {
    let lines = text.split('\n').map(str::to_owned).collect::<Vec<_>>();
    let row = lines.len() - 1;
    let column = lines[row].chars().count();
    DraftSnapshot {
        lines,
        caret: LogicalDraftPosition { row, column },
        marker_ranges: Vec::new(),
        selection_active: false,
    }
}

fn domain_completion_textarea(text: &str) -> TextareaContext {
    TextareaContext {
        is_empty: text.trim().is_empty(),
        text: text.to_string(),
        logical_caret: Some((0, text.chars().count())),
        ..empty_textarea()
    }
}

fn domain_completion_state(text: &str) -> AppState {
    let catalog = domain_completion_catalog(&["code-review"]);
    let completion_state = CompletionState::create(
        1,
        7,
        &domain_completion_draft(text),
        &catalog,
        QueryOrigin::FreshTypedAt,
    )
    .expect("eligible completion state");
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog;
    state.completion_revision = 7;
    state.completion = Some(completion_state);
    state.layout.inline_completion = InlineCompletionLayout {
        panel_area: ratatui::layout::Rect::new(0, 0, 40, 4),
        content_area: ratatui::layout::Rect::new(1, 1, 38, 2),
        row_hitboxes: vec![(
            ratatui::layout::Rect::new(1, 1, 38, 1),
            "code-review".to_string(),
        )],
        first_visible_row: 0,
        visible_rows: 1,
        ..Default::default()
    };
    state
}

fn park_domain_completion(state: &mut AppState) {
    let owner_eligible = crate::tui_driver::inline_completion::completion_owner_eligible(state);
    assert!(!owner_eligible, "fixture must have a higher-priority owner");
    if let Some(completion_state) = state.completion.as_mut() {
        completion_state.park();
    }
    state.layout.inline_completion = InlineCompletionLayout::default();
}

fn restore_domain_completion(state: &mut AppState, draft: &DraftSnapshot) -> bool {
    let catalog = state.skill_completion_catalog.clone();
    let root_view_eligible = crate::tui_driver::inline_completion::completion_owner_eligible(state);
    let draft_revision = state.completion_revision;
    let restored = state.completion.as_mut().is_some_and(|completion_state| {
        completion_state.restore_parked(draft_revision, draft, &catalog, root_view_eligible)
    });
    if state
        .completion
        .as_ref()
        .is_some_and(CompletionState::is_closed)
    {
        state.completion = None;
    }
    restored
}

#[test]
fn domain_completion_owner_boundary_parks_active_and_dismissed_without_auto_reopening() {
    for dismissed in [false, true] {
        let text = "@code";
        let mut state = domain_completion_state(text);
        if dismissed {
            state.completion.as_mut().unwrap().dismiss();
        }
        let approval_id = Uuid::new_v4();
        let effects = update(
            &mut state,
            approval_pending_event(approval_id),
            &domain_completion_textarea(text),
        );
        assert!(effects.contains(&Effect::ParkSlashOverlay));
        assert!(
            matches!(state.focus, Focus::ToolApproval { tool_id, .. } if tool_id == approval_id)
        );

        park_domain_completion(&mut state);
        let completion_state = state.completion.as_ref().expect("parked completion state");
        assert_eq!(completion_state.visibility, CompletionVisibility::Parked);
        assert_eq!(completion_state.query.dismissed, dismissed);
        assert_eq!(completion_state.query.origin, QueryOrigin::FreshTypedAt);
        assert_eq!(
            completion_state.query.draft_revision,
            state.completion_revision
        );
        assert_eq!(
            completion_state.query.catalog_generation,
            state.skill_completion_catalog.generation()
        );
        assert!(state.layout.inline_completion.row_hitboxes.is_empty());

        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::ToolDenied { id: approval_id }),
            &domain_completion_textarea(text),
        );
        assert_eq!(state.focus, Focus::MainInput);
        assert!(restore_domain_completion(
            &mut state,
            &domain_completion_draft(text)
        ));
        let completion_state = state
            .completion
            .as_ref()
            .expect("restored completion state");
        assert_eq!(completion_state.query.dismissed, dismissed);
        assert_eq!(completion_state.query.origin, QueryOrigin::FreshTypedAt);
        assert_eq!(completion_state.query.raw, text);
        assert_eq!(
            completion_state.query.range.end,
            domain_completion_draft(text).caret
        );
        assert_eq!(
            completion_state.query.draft_revision,
            state.completion_revision
        );
        assert_eq!(
            completion_state.query.catalog_generation,
            state.skill_completion_catalog.generation()
        );
        assert_eq!(
            completion_state.visibility,
            if dismissed {
                CompletionVisibility::Hidden
            } else {
                CompletionVisibility::Visible
            }
        );
    }
}

#[test]
fn domain_clarify_completion_owner_boundary_preserves_prior_dismissal() {
    for dismissed in [false, true] {
        let text = "@code";
        let mut state = domain_completion_state(text);
        state.mode = TuiMode::Streaming;
        if dismissed {
            state.completion.as_mut().unwrap().dismiss();
        }
        let clarify_id = Uuid::new_v4();
        let effects = update(
            &mut state,
            clarify_pending_event(clarify_id),
            &domain_completion_textarea(text),
        );
        assert!(effects.contains(&Effect::ParkSlashOverlay));
        assert!(matches!(state.mode, TuiMode::ClarifyPending { id, .. } if id == clarify_id));

        park_domain_completion(&mut state);
        assert_eq!(
            state
                .completion
                .as_ref()
                .map(|completion_state| completion_state.visibility),
            Some(CompletionVisibility::Parked)
        );

        state.mode = TuiMode::Pending;
        update(
            &mut state,
            clarify_done_event(clarify_id),
            &domain_completion_textarea(text),
        );
        assert!(restore_domain_completion(
            &mut state,
            &domain_completion_draft(text)
        ));
        let completion_state = state
            .completion
            .as_ref()
            .expect("restored completion state");
        assert_eq!(completion_state.query.dismissed, dismissed);
        assert_eq!(
            completion_state.visibility,
            if dismissed {
                CompletionVisibility::Hidden
            } else {
                CompletionVisibility::Visible
            }
        );
    }
}

#[test]
fn domain_completion_restoration_revalidates_revision_token_caret_provenance_root_and_generation() {
    for invalidation in [
        "revision",
        "token",
        "caret",
        "provenance",
        "root",
        "generation",
    ] {
        let text = "@code";
        let mut state = domain_completion_state(text);
        let approval_id = Uuid::new_v4();
        update(
            &mut state,
            approval_pending_event(approval_id),
            &domain_completion_textarea(text),
        );
        park_domain_completion(&mut state);
        update(
            &mut state,
            TuiEvent::Domain(DomainEvent::ToolDenied { id: approval_id }),
            &domain_completion_textarea(text),
        );

        let mut restored_draft = domain_completion_draft(text);
        match invalidation {
            "revision" => state.completion_revision += 1,
            "token" => restored_draft = domain_completion_draft("@other"),
            "caret" => restored_draft.caret.column = 1,
            "provenance" => {
                state
                    .completion
                    .as_mut()
                    .expect("parked completion state")
                    .query
                    .origin = QueryOrigin::Paste;
            }
            "root" => {
                let run_id = tracked_subagent(&mut state);
                state.switch_to_subagent_view(run_id);
            }
            "generation" => {
                state.skill_completion_catalog = domain_completion_catalog(&["other-skill"]);
            }
            _ => unreachable!(),
        }

        assert!(
            !restore_domain_completion(&mut state, &restored_draft),
            "{invalidation} must fail full revalidation"
        );
        assert!(
            state.completion.is_none(),
            "{invalidation} must close stale completion"
        );
    }
}

#[test]
fn domain_completion_never_outranks_modal_pickers_or_prompt_owners() {
    let text = "@code";
    for focus in [
        Focus::HelpPopup,
        Focus::AgentsPopup,
        Focus::StatusPopup,
        Focus::BoardPopup,
    ] {
        let mut state = domain_completion_state(text);
        state.focus = focus.clone();
        let effects = update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
            &domain_completion_textarea(text),
        );
        assert!(effects.is_empty(), "{focus:?}: {effects:?}");
        assert!(state.completion.is_some(), "{focus:?}");
    }

    let (mut state, tool_id) = state_with_grant_dialog(grant_preview);
    let completion = domain_completion_state(text);
    state.completion = completion.completion;
    state.skill_completion_catalog = completion.skill_completion_catalog;
    state.completion_revision = completion.completion_revision;
    state.layout.inline_completion = completion.layout.inline_completion;
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &domain_completion_textarea(text),
    );
    assert!(matches!(effects.as_slice(), [Effect::GrantTool { id, .. }] if *id == tool_id));

    let source_id = Uuid::new_v4();
    let mut state = domain_completion_state(text);
    let mut picker = crate::tui_reducer_state::SessionPicker::loading();
    picker.phase = crate::tui_reducer_state::SessionPickerPhase::Ready;
    picker.choices = vec![crate::tui_reducer_state::SessionChoice {
        session_id: source_id,
        title: "Untitled".into(),
        last_used_at: "date".into(),
        ..Default::default()
    }];
    state.slash_overlay = SlashOverlay::SessionPicker(picker);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &domain_completion_textarea(text),
    );
    assert_eq!(
        effects,
        vec![Effect::SelectSession {
            source_id,
            action: crate::tui_reducer_state::SessionAction::Resume,
        }]
    );

    let mut state = domain_completion_state(text);
    state.slash_overlay = model_picker_state(false).slash_overlay;
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &domain_completion_textarea("/models connection"),
    );
    assert!(effects.is_empty(), "{effects:?}");
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker {
            parameters: Some(_),
            ..
        }
    ));

    let mut state = domain_completion_state(text);
    state.refresh_slash_overlay("/clear");
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &domain_completion_textarea("/clear"),
    );
    assert!(effects.contains(&Effect::ClearConversation));
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::ReplaceInlineCompletionSpan(_))));
}

#[test]
fn domain_completion_does_not_park_or_restore_without_an_existing_completion_state() {
    let mut state = AppState::new();
    let approval_id = Uuid::new_v4();
    update(
        &mut state,
        approval_pending_event(approval_id),
        &empty_textarea(),
    );
    assert!(state.completion.is_none());
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDenied { id: approval_id }),
        &empty_textarea(),
    );
    assert!(state.completion.is_none());

    let mut state = domain_completion_state("@code");
    state.completion.as_mut().unwrap().suppress();
    let approval_id = Uuid::new_v4();
    update(
        &mut state,
        approval_pending_event(approval_id),
        &empty_textarea(),
    );
    park_domain_completion(&mut state);
    assert_eq!(
        state
            .completion
            .as_ref()
            .map(|completion_state| completion_state.visibility),
        Some(CompletionVisibility::Suppressed),
        "park must not turn Suppressed into a restorable completion state"
    );
}
