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

struct SubagentCompletionRun {
    actions: mpsc::Sender<AppAction>,
    updates: mpsc::Sender<ylva::UiUpdate>,
    last_buffer: Arc<std::sync::Mutex<Buffer>>,
    provider: Arc<GatedProvider>,
    handle: tokio::task::JoinHandle<ylva::TuiState>,
}

impl SubagentCompletionRun {
    fn new() -> Self {
        let provider = Arc::new(GatedProvider {
            request_started: tokio::sync::Semaphore::new(0),
            release_request: tokio::sync::Semaphore::new(0),
            release_response: Arc::new(tokio::sync::Semaphore::new(0)),
            requests: AtomicUsize::new(0),
        });
        let engine = Arc::new(EngineImpl::new(
            Arc::clone(&provider) as Arc<dyn ylva::Provider>,
            common::test_engine_config(),
        ));
        let directory = tempfile::tempdir().expect("skill fixture directory");
        let skill_directory = directory.path().join(".ylva/skills/code-review");
        std::fs::create_dir_all(&skill_directory).expect("create skill fixture");
        std::fs::write(
            skill_directory.join("SKILL.md"),
            "---\nname: code-review\ndescription: Distinct completion hint\n---\nExample instructions",
        )
        .expect("write skill fixture");
        let catalog = ylva::skills::SkillCatalog::discover(None, directory.path(), None, None)
            .expect("discover skill fixture");
        let factory = ylva::AgentFactory::new(std::collections::HashMap::from([(
            "default".to_string(),
            engine as Arc<dyn ylva::Engine>,
        )]))
        .with_skill_catalog(Arc::new(catalog), true);
        let (agent, agent_updates) = factory
            .create(&ylva::ProfileConfig::default(), "default", ylva::Role::Root)
            .expect("create root agent");
        let (updates, update_receiver) = mpsc::channel(64);
        let (actions, action_receiver) = mpsc::channel(64);
        let (backend, last_buffer, _) = InspectableTestBackend::new(100, 24);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        let handle = tokio::spawn(async move {
            let _agent_updates = agent_updates;
            tui_driver::run_tui(
                &mut terminal,
                agent,
                update_receiver,
                None,
                action_receiver,
                &mut NoopClipboard,
            )
            .await
            .expect("run_tui completed")
        });
        Self {
            actions,
            updates,
            last_buffer,
            provider,
            handle,
        }
    }

    async fn send(&self, action: AppAction) {
        self.actions
            .send(action)
            .await
            .expect("action channel open");
    }

    async fn key(&self, code: KeyCode) {
        self.send(AppAction::KeyInput(KeyEvent::new(code, KeyModifiers::NONE)))
            .await;
    }

    async fn type_text(&self, text: &str) {
        for character in text.chars() {
            self.key(KeyCode::Char(character)).await;
        }
    }

    async fn wait_for(&self, predicate: impl Fn(&str) -> bool) -> String {
        let buffer = wait_for_frame(&self.last_buffer, |buffer| {
            predicate(&rendered_text(buffer))
        })
        .await;
        rendered_text(&buffer)
    }

    async fn start_subagent(&self) -> uuid::Uuid {
        let run_id = uuid::Uuid::new_v4();
        let call_id = uuid::Uuid::new_v4();
        self.updates
            .send(ylva::UiUpdate::ToolStart {
                id: call_id,
                name: "spawn_subagent".into(),
                arguments: serde_json::json!({"label": "Review task"}),
                content_sections: vec![],
                title_arguments: vec![("label".into(), serde_json::json!("Review task"))],
                run_id: None,
            })
            .await
            .expect("send spawn update");
        self.updates
            .send(ylva::UiUpdate::SubagentStarted {
                run_id,
                call_id,
                agent_type: "reviewer".into(),
                task: "Review task".into(),
                label: "Review task".into(),
            })
            .await
            .expect("send subagent start");
        self.wait_for(|text| text.contains("Review task")).await;
        run_id
    }

    async fn close(self) -> ylva::TuiState {
        drop(self.actions);
        tokio::time::timeout(Duration::from_secs(5), self.handle)
            .await
            .expect("TUI shutdown completed")
            .expect("TUI task joined")
    }
}

#[tokio::test]
async fn manual_subagent_view_suppresses_completion_and_preserves_input_behavior() {
    let run = SubagentCompletionRun::new();
    run.start_subagent().await;
    run.type_text("@code").await;
    run.wait_for(|text| text.contains("Distinct completion hint"))
        .await;

    run.send(AppAction::LeaderAgents).await;
    run.wait_for(|text| text.contains("Agents") && text.contains("Review task"))
        .await;
    run.key(KeyCode::Down).await;
    run.key(KeyCode::Enter).await;
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("@code")
            && !text.contains("Distinct completion hint")
    })
    .await;

    run.key(KeyCode::Enter).await;
    run.type_text("-").await;
    run.send(AppAction::Paste("review".into())).await;
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("@code-review")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.send(AppAction::Escape).await;
    run.wait_for(|text| {
        text.contains("Back")
            && !text.contains("@code-review")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.type_text("@code").await;
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("@code")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.key(KeyCode::Tab).await;
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("@code")
            && !text.contains("skill code-review")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.type_text("!").await;
    run.wait_for(|text| {
        text.contains("@code")
            && text.contains('!')
            && !text.contains("skill code-review")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.key(KeyCode::Enter).await;
    run.type_text("?").await;
    run.wait_for(|text| {
        text.contains("@code")
            && text.contains('?')
            && !text.contains("skill code-review")
            && !text.contains("Distinct completion hint")
    })
    .await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    let state = run.close().await;
    assert!(state.inline_completion.candidates.is_empty());
}

#[tokio::test]
async fn automatic_subagent_view_suppresses_root_completion_during_approval() {
    let run = SubagentCompletionRun::new();
    let run_id = run.start_subagent().await;
    run.type_text("@code").await;
    run.wait_for(|text| text.contains("Distinct completion hint"))
        .await;
    let tool_id = uuid::Uuid::new_v4();
    run.updates
        .send(ylva::UiUpdate::ToolPending {
            id: tool_id,
            name: "read".into(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: Some(run_id),
        })
        .await
        .expect("send subagent approval");
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("Approve")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.updates
        .send(ylva::UiUpdate::ToolKilled {
            id: tool_id,
            run_id: Some(run_id),
        })
        .await
        .expect("resolve subagent approval");
    run.wait_for(|text| {
        text.contains("@code")
            && !text.contains("Back")
            && !text.contains("Approve")
            && !text.contains("Distinct completion hint")
    })
    .await;

    // A root-owned approval temporarily switches away from a manually viewed
    // subagent, then returns to it without resurrecting the root session.
    run.send(AppAction::LeaderAgents).await;
    run.wait_for(|text| text.contains("Agents") && text.contains("Review task"))
        .await;
    run.key(KeyCode::Down).await;
    run.key(KeyCode::Enter).await;
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("@code")
            && !text.contains("Distinct completion hint")
    })
    .await;
    let root_tool_id = uuid::Uuid::new_v4();
    run.updates
        .send(ylva::UiUpdate::ToolPending {
            id: root_tool_id,
            name: "write".into(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        })
        .await
        .expect("send root approval");
    run.wait_for(|text| {
        !text.contains("Back")
            && text.contains("Approve")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.updates
        .send(ylva::UiUpdate::ToolKilled {
            id: root_tool_id,
            run_id: None,
        })
        .await
        .expect("resolve root approval");
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("@code")
            && !text.contains("Approve")
            && !text.contains("Distinct completion hint")
    })
    .await;
    run.type_text("!").await;
    run.wait_for(|text| {
        text.contains("Back")
            && text.contains("@code!")
            && !text.contains("Distinct completion hint")
    })
    .await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    let state = run.close().await;
    assert!(state.inline_completion.candidates.is_empty());
}

#[test]
fn exact_and_suggested_subagent_compact_refuse_and_session_remains_available() {
    use ylva::tui_reducer_state::{Effect, InputEvent};
    for typed in ["/compact \n", "/comp", "/session \n", "/ses"] {
        let mut state = ylva::AppState::new();
        let run_id = uuid::Uuid::new_v4();
        present_render_event(
            &mut state,
            ylva::DomainEvent::SubagentStarted {
                run_id,
                call_id: uuid::Uuid::new_v4(),
                agent_type: "reviewer".into(),
                task: "task".into(),
                label: "Replay-only subagent".into(),
            },
        );
        state.switch_to_subagent_view(run_id);
        state.refresh_slash_overlay(typed);
        let textarea = ylva::TextareaContext {
            text: typed.into(),
            is_empty: false,
            ..empty_textarea_context()
        };
        let effects = ylva::presenter::update(
            &mut state,
            ylva::TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
                KeyCode::Enter,
                KeyModifiers::NONE,
            ))),
            &textarea,
        );
        assert!(!effects
            .iter()
            .any(|effect| matches!(effect, Effect::SubmitPrompt { .. } | Effect::Compact)));
        let is_refusal = |entry: &ChatEntry| matches!(entry, ChatEntry::Notice { text } if text.contains("only in the root"));
        assert!(!state.chat_entries.iter().any(is_refusal));
        if typed == "/compact \n" {
            let subagent_entries = state.subagent_conversations.get(&run_id).expect("subagent");
            assert!(subagent_entries.messages.iter().any(is_refusal));
        } else if typed == "/comp" {
            assert!(matches!(
                state.slash_overlay,
                ylva::tui_reducer_state::SlashOverlay::Hidden
            ));
        } else {
            assert!(effects.contains(&Effect::ListSessions));
        }
        assert!(matches!(
            state.active_view,
            ylva::tui_reducer_state::ConversationView::Subagent { .. }
        ));
    }
}

/// While viewing an *active* subagent's own transcript, the footer must not
/// parrot the root's "Running tool…" word unless the subagent's own transcript
/// shows one of its own tool bubbles running — otherwise it misleadingly
/// implies the subagent itself is executing a tool when it's merely
/// streaming/thinking (regression test for the bug where the root's
/// `ToolRunning` mode — reported for the whole lifetime of a live subagent —
/// bled into the subagent view's footer verbatim).
#[test]
fn footer_says_subagent_working_while_subagent_is_only_streaming() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::{AgentMode, ChatEntry, ToolCallState};

    let backend = TestBackend::new(60, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");

    let mut state = ylva::TuiState {
        agent_mode: AgentMode::ToolRunning,
        subagent_view: ylva::tui_render_state::SubagentViewState {
            subagent_view_bubble: Some((
                uuid::Uuid::new_v4(),
                "spawn_subagent".to_string(),
                ToolCallState::Running {
                    arguments: serde_json::json!({}),
                    content_sections: vec![],
                    title_arguments: vec![],
                    progress_arguments: vec![],
                },
                false,
            )),
            ..ylva::TuiState::new().subagent_view
        },
        chat_entries: vec![ChatEntry::AssistantMessage {
            text: "subagent is replying".to_string(),
            interrupted: false,
        }],
        ..ylva::TuiState::new()
    };
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");

    let buf = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|y| (0..60u16).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("Subagent working"),
        "footer must say the subagent is working, not that a tool is running: {rendered:?}"
    );
    assert!(
        !rendered.contains("Running tool"),
        "the misleading inherited root mode word must not leak into the subagent view: {rendered:?}"
    );

    // Once the subagent's own transcript shows one of *its own* tool bubbles
    // running, "Running tool…" becomes accurate again and must be restored.
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: uuid::Uuid::new_v4(),
        name: "read".to_string(),
        state: Box::new(ToolCallState::Running {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            progress_arguments: vec![],
        }),
        collapsed: false,
    });
    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw with subagent running its own tool");
    let buf = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|y| (0..60u16).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("Running tool"),
        "once the subagent's own transcript shows a running tool bubble, the plain word is accurate again: {rendered:?}"
    );
}

#[test]
fn footer_shows_running_and_queued_subagent_counts() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::{ActiveSubagentCounts, TuiState};

    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut state = TuiState {
        active_subagent_counts: ActiveSubagentCounts {
            running: 2,
            queued: 1,
        },
        ..TuiState::new()
    };
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");

    let buffer = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|row| (0..80u16).map(move |column| (column, row)))
        .map(|(column, row)| buffer.cell((column, row)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains(" · Subagents: 2 running, 1 queued"),
        "subagent counts should follow the busy indicator with a middle-dot separator: {rendered:?}"
    );
}

#[test]
fn concurrent_subagents_keep_separate_streams_and_running_modes() {
    use ylva::{AppState, DomainEvent};

    let mut state = AppState::new();
    let first_run_id = uuid::Uuid::new_v4();
    let second_run_id = uuid::Uuid::new_v4();
    let first_bubble_id = uuid::Uuid::new_v4();
    let second_bubble_id = uuid::Uuid::new_v4();

    for (run_id, bubble_id, task, output) in [
        (
            first_run_id,
            first_bubble_id,
            "first concurrent task",
            "FIRST-ONLY-STREAM",
        ),
        (
            second_run_id,
            second_bubble_id,
            "second concurrent task",
            "SECOND-ONLY-STREAM",
        ),
    ] {
        present_render_event(
            &mut state,
            DomainEvent::ToolStart {
                id: bubble_id,
                name: "spawn_subagent".to_string(),
                arguments: serde_json::json!({"task": task}),
                content_sections: vec![],
                title_arguments: vec![],
                run_id: None,
            },
        );
        present_render_event(
            &mut state,
            DomainEvent::SubagentStarted {
                run_id,
                call_id: bubble_id,
                agent_type: "reviewer".to_string(),
                task: task.to_string(),
                label: task.to_string(),
            },
        );
        present_render_event(
            &mut state,
            DomainEvent::SubagentToken {
                run_id,
                text: output.to_string(),
                is_thinking: false,
            },
        );
    }

    assert_eq!(state.running_subagents.len(), 2);
    for (run_id, own_output, sibling_output) in [
        (first_run_id, "FIRST-ONLY-STREAM", "SECOND-ONLY-STREAM"),
        (second_run_id, "SECOND-ONLY-STREAM", "FIRST-ONLY-STREAM"),
    ] {
        state.switch_to_subagent_view(run_id);
        let rendered = rendered_text(&render_offline(&mut state, 80, 24));
        assert!(rendered.contains(own_output), "{rendered:?}");
        assert!(!rendered.contains(sibling_output), "{rendered:?}");
        assert!(rendered.contains("Subagent streaming"), "{rendered:?}");
    }

    present_render_event(
        &mut state,
        DomainEvent::SubagentDone {
            run_duration: None,
            run_id: first_run_id,
            status: "success".to_string(),
            result: Some("first complete".to_string()),
        },
    );
    assert!(!state.running_subagents.contains_key(&first_run_id));
    assert!(state.running_subagents.contains_key(&second_run_id));
    state.switch_to_subagent_view(second_run_id);
    let rendered = rendered_text(&render_offline(&mut state, 80, 24));
    assert!(rendered.contains("SECOND-ONLY-STREAM"), "{rendered:?}");
    assert!(rendered.contains("Subagent streaming"), "{rendered:?}");
}

/// While viewing a subagent that is streaming extended-thinking/reasoning text
/// (no visible reply yet), the footer must say "Subagent thinking…" rather
/// than the generic "Subagent working…" — mirrors the root's own
/// "Thinking…"/"Streaming…" distinction, now that the subagent's own
/// `partial_thinking_text` is projected separately from its
/// `partial_assistant_text` (see `render::project_for_draw`).
#[test]
fn footer_says_subagent_thinking_while_subagent_streams_thinking_text() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::{AgentMode, ToolCallState};

    let backend = TestBackend::new(60, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");

    let mut state = ylva::TuiState {
        agent_mode: AgentMode::ToolRunning,
        subagent_view: ylva::tui_render_state::SubagentViewState {
            subagent_view_bubble: Some((
                uuid::Uuid::new_v4(),
                "spawn_subagent".to_string(),
                ToolCallState::Running {
                    arguments: serde_json::json!({}),
                    content_sections: vec![],
                    title_arguments: vec![],
                    progress_arguments: vec![],
                },
                false,
            )),
            ..ylva::TuiState::new().subagent_view
        },
        partial_thinking_text: "pondering the flaky test...".to_string(),
        ..ylva::TuiState::new()
    };
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");

    let buf = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|y| (0..60u16).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("Subagent thinking"),
        "footer must say the subagent is thinking, not generically working: {rendered:?}"
    );
}

/// While viewing a subagent that is streaming its visible reply text, the
/// footer must say "Subagent streaming…" rather than the generic "Subagent
/// working…" — mirrors the root's own wording for the same case.
#[test]
fn footer_says_subagent_streaming_while_subagent_streams_response_text() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::{AgentMode, ToolCallState};

    let backend = TestBackend::new(60, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");

    let mut state = ylva::TuiState {
        agent_mode: AgentMode::ToolRunning,
        subagent_view: ylva::tui_render_state::SubagentViewState {
            subagent_view_bubble: Some((
                uuid::Uuid::new_v4(),
                "spawn_subagent".to_string(),
                ToolCallState::Running {
                    arguments: serde_json::json!({}),
                    content_sections: vec![],
                    title_arguments: vec![],
                    progress_arguments: vec![],
                },
                false,
            )),
            ..ylva::TuiState::new().subagent_view
        },
        partial_assistant_text: "here is what I found so far".to_string(),
        ..ylva::TuiState::new()
    };
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");

    let buf = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|y| (0..60u16).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("Subagent streaming"),
        "footer must say the subagent is streaming, not generically working: {rendered:?}"
    );
}

#[test]
fn spawn_subagent_running_duration_is_visible_in_parent_and_subagent_views() {
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::ResultSection;
    use ylva::{AppState, DomainEvent, TuiEvent};

    for (subagent_view, cached) in [(false, false), (true, false), (false, true), (true, true)] {
        for collapsed in [false, true] {
            let bubble_id = uuid::Uuid::new_v4();
            let run_id = uuid::Uuid::new_v4();
            let mut state = AppState::new();
            if cached {
                state.enable_render_cache();
            }
            let apply_event = |state: &mut AppState, event| {
                ylva::presenter::update(state, TuiEvent::Domain(event), &empty_textarea_context());
            };
            apply_event(
                &mut state,
                DomainEvent::ToolStart {
                    id: bubble_id,
                    name: "spawn_subagent".to_string(),
                    arguments: serde_json::json!({"label": "Inspect"}),
                    content_sections: vec![],
                    title_arguments: vec![("label".to_string(), serde_json::json!("Inspect"))],
                    run_id: None,
                },
            );
            if let ChatEntry::ToolBubble {
                collapsed: bubble_collapsed,
                ..
            } = &mut state.chat_entries[0]
            {
                *bubble_collapsed = collapsed;
            }
            let mut terminal = Terminal::new(TestBackend::new(80, 20)).expect("terminal");
            let mut textarea = TextArea::default();
            let mut draw_title = |state: &mut AppState| {
                terminal
                    .draw(|frame| {
                        ylva::render::render(
                            frame,
                            state,
                            &mut textarea,
                            None,
                            None,
                            &ToolRegistry::new(),
                        );
                    })
                    .expect("draw");
                let lines = if subagent_view {
                    &state.subagent_view.header_rendered_lines
                } else {
                    &state.conversation.chat_rendered_lines
                };
                lines
                    .iter()
                    .find(|line| line.contains("Subagent"))
                    .expect("subagent title")
                    .clone()
            };
            if !subagent_view {
                let title = draw_title(&mut state);
                assert!(!title.ends_with('s'), "admission is not execution: {title}");
            }
            apply_event(
                &mut state,
                DomainEvent::SubagentStarted {
                    run_id,
                    call_id: bubble_id,
                    agent_type: "default".to_string(),
                    task: "Inspect".to_string(),
                    label: "Inspect".to_string(),
                },
            );
            if subagent_view {
                state.switch_to_subagent_view(run_id);
            }
            for elapsed_seconds in [12, 22] {
                state
                    .subagent_conversations
                    .get_mut(&run_id)
                    .expect("subagent")
                    .started_at = Some(
                    std::time::Instant::now() - Duration::from_millis(elapsed_seconds * 1000 + 100),
                );
                let started_at = state.subagent_conversations[&run_id].started_at;
                apply_event(
                    &mut state,
                    DomainEvent::ToolProgress {
                        id: bubble_id,
                        title_arguments: vec![("status".to_string(), serde_json::json!("running"))],
                    },
                );
                assert_eq!(state.subagent_conversations[&run_id].started_at, started_at);
                let title = draw_title(&mut state);
                let duration_label = title.split_whitespace().last().expect("duration");
                assert_eq!(
                    duration_label,
                    format!("{elapsed_seconds}s"),
                    "running duration uses whole seconds in the {} view",
                    if subagent_view { "subagent" } else { "parent" },
                );
                state
                    .subagent_conversations
                    .get_mut(&run_id)
                    .expect("subagent")
                    .started_at = Some(
                    std::time::Instant::now() - Duration::from_millis(elapsed_seconds * 1000 + 600),
                );
                let same_second_title = draw_title(&mut state);
                assert_eq!(
                    same_second_title, title,
                    "subsecond redraws must keep the timer calm"
                );
            }
            apply_event(
                &mut state,
                DomainEvent::ToolProgress {
                    id: bubble_id,
                    title_arguments: vec![("status".to_string(), serde_json::json!("queued"))],
                },
            );
            let title = draw_title(&mut state);
            assert!(
                !title.ends_with('s'),
                "queued calls must not show a running duration: {title}"
            );
            apply_event(
                &mut state,
                DomainEvent::SubagentDone {
                    run_id,
                    status: "success".to_string(),
                    result: None,
                    run_duration: Some(Duration::from_millis(1234)),
                },
            );
            apply_event(
                &mut state,
                DomainEvent::ToolDone {
                    duration_available: true,
                    id: bubble_id,
                    name: "spawn_subagent".to_string(),
                    result_section: ResultSection::plain("Finished"),
                    summary: vec![],
                    duration: Duration::from_millis(1234),
                    content_sections: vec![],
                    run_id: None,
                },
            );
            let title = draw_title(&mut state);
            assert!(
                title.ends_with("1.234s"),
                "completion must replace the live timer: {title}"
            );
        }
    }
}

/// The drill-in header shortens the root-relative "Spawn Subagent" title.
#[test]
fn subagent_view_header_shortens_spawn_subagent_title() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::ToolCallState;

    let backend = TestBackend::new(60, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");

    let mut state = ylva::TuiState {
        subagent_view: ylva::tui_render_state::SubagentViewState {
            subagent_view_bubble: Some((
                uuid::Uuid::new_v4(),
                "spawn_subagent".to_string(),
                ToolCallState::Running {
                    arguments: serde_json::json!({}),
                    content_sections: vec![],
                    title_arguments: vec![],
                    progress_arguments: vec![],
                },
                false,
            )),
            ..ylva::TuiState::new().subagent_view
        },
        ..ylva::TuiState::new()
    };
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");

    let buf = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|y| (0..60u16).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("Subagent"),
        "header must show the shortened title: {rendered:?}"
    );
    assert!(
        !rendered.contains("Spawn Subagent"),
        "the plain title-cased tool name must not appear in the header: {rendered:?}"
    );

    let row_text = |y: u16| -> String {
        (0..60u16)
            .map(|x| buf.cell((x, y)).unwrap().symbol().to_string())
            .collect()
    };
    let title_row = (0..20u16)
        .find(|&y| row_text(y).contains("Subagent"))
        .expect("header title row");
    let separator_row = (title_row..20u16)
        .find(|&y| row_text(y).starts_with('─'))
        .expect("divider below the header");
    let header_background = ratatui::style::Color::Rgb(40, 20, 34);
    for y in [title_row, separator_row] {
        assert_eq!(
            buf.cell((59, y)).unwrap().bg,
            header_background,
            "row {y} must carry the header tint"
        );
    }
    assert_ne!(
        buf.cell((30, separator_row + 1)).unwrap().bg,
        header_background,
        "the chat area below the divider stays untinted"
    );
}

/// While viewing a finished subagent's transcript, if the root loop is still
/// busy (e.g. producing its final reply from the subagent's result), the
/// footer must say so explicitly instead of the plain "Streaming…"/"Running
/// tool…" word, which would misleadingly read as if the *subagent* — not
/// the parent — were still working (regression test for the ambiguous
/// footer text bug).
#[test]
fn footer_indicates_subagent_done_while_parent_still_busy() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::{AgentMode, ToolCallState};

    let backend = TestBackend::new(60, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");

    let mut state = ylva::TuiState {
        parent_agent_mode: AgentMode::Streaming,
        agent_mode: AgentMode::Streaming,
        subagent_view: ylva::tui_render_state::SubagentViewState {
            subagent_view_bubble: Some((
                uuid::Uuid::new_v4(),
                "spawn_subagent".to_string(),
                ToolCallState::Killed,
                false,
            )),
            ..ylva::TuiState::new().subagent_view
        },
        ..ylva::TuiState::new()
    };
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");

    let buf = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|y| (0..60u16).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("Subagent done"),
        "footer must call out that the subagent is done while the parent is still busy: {rendered:?}"
    );
    assert!(
        !rendered.contains("Streaming…"),
        "the ambiguous plain mode word must not also be shown: {rendered:?}"
    );

    // Once the root also goes idle, the plain "Idle" word is unambiguous —
    // no special-casing needed (nothing is left "working" to disambiguate).
    state.parent_agent_mode = AgentMode::Idle;
    state.agent_mode = AgentMode::Idle;
    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw after parent idle");
    let buf = terminal.backend().buffer().clone();
    let rendered: String = (0..20u16)
        .flat_map(|y| (0..60u16).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("Idle"),
        "once the parent is also idle, the plain mode word must show: {rendered:?}"
    );
    assert!(
        !rendered.contains("Subagent done"),
        "the override must not linger once both sides are idle: {rendered:?}"
    );
}

#[test]
fn subagent_bubble_title_carries_the_agent_type_as_a_subtype() {
    use ylva::agent::tools::spawn_subagent::SpawnSubagentTool;
    use ylva::tui_reducer_state::ResultSection;
    use ylva::ToolCallState;

    let mut registry = ylva::ToolRegistry::new();
    registry.register(Arc::new(SpawnSubagentTool::new(false)));

    let mut state = ylva::TuiState {
        chat_entries: vec![ChatEntry::ToolBubble {
            id: uuid::Uuid::new_v4(),
            name: SpawnSubagentTool::NAME.to_string(),
            state: Box::new(ToolCallState::Done {
                duration_available: true,
                arguments: serde_json::json!({
                    "label": "Analyze read tool features",
                    "task": "list the read tool's features",
                    "agent_type": "local-discovery",
                }),
                result_section: ResultSection::plain(""),
                content_sections: vec![],
                summary: vec![("status".to_string(), "unstructured".to_string())],
                duration: std::time::Duration::from_millis(48_392),
                title_arguments: vec![
                    (
                        "label".to_string(),
                        serde_json::json!("Analyze read tool features"),
                    ),
                    (
                        "agent_type".to_string(),
                        serde_json::json!("local-discovery"),
                    ),
                ],
            }),
            collapsed: true,
        }],
        ..ylva::TuiState::new()
    };

    let rows = render_tool_bubble_rows_with_registry(&mut state, 120, 20, &registry);
    let title_row = rows
        .iter()
        .find(|row| row.contains("Spawn Subagent"))
        .expect("the collapsed subagent title row renders");

    assert!(
        title_row.contains("Spawn Subagent (local-discovery)"),
        "the subtype reads as part of the title: {title_row:?}"
    );
    assert!(
        !title_row.contains("agent_type"),
        "the subtype must not be rendered a second time as a prop: {title_row:?}"
    );
    assert!(
        title_row.contains("Analyze read tool features"),
        "the label stays the inline primary: {title_row:?}"
    );
    assert!(
        !title_row.contains("status="),
        "the summary pairs are only rendered when expanded: {title_row:?}"
    );
}

#[test]
fn back_button_aligns_with_header_expand_indicator() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::{ChatEntry, ToolCallState};

    let mut terminal = Terminal::new(TestBackend::new(60, 20)).expect("terminal");
    let mut state = ylva::TuiState {
        subagent_view: ylva::tui_render_state::SubagentViewState {
            subagent_view_bubble: Some((
                uuid::Uuid::new_v4(),
                "spawn_subagent".to_string(),
                ToolCallState::Running {
                    arguments: serde_json::json!({"task": "Analyze"}),
                    content_sections: vec![],
                    title_arguments: vec![("task".to_string(), serde_json::json!("Analyze"))],
                    progress_arguments: vec![],
                },
                true,
            )),
            ..ylva::TuiState::new().subagent_view
        },
        chat_entries: vec![ChatEntry::AssistantMessage {
            text: "reply".to_string(),
            interrupted: false,
        }],
        ..ylva::TuiState::new()
    };
    let mut textarea = TextArea::default();
    terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let row_symbols = |row: u16| -> Vec<String> {
        (0..60)
            .map(|column| buffer.cell((column, row)).unwrap().symbol().to_string())
            .collect()
    };
    let back_row = row_symbols(0);
    let header_row = row_symbols(1);
    let bracket_column = back_row.iter().position(|symbol| symbol == "[").expect("[");
    let indicator_column = header_row
        .iter()
        .position(|symbol| symbol == "▶" || symbol == "▼")
        .expect("indicator");
    assert_eq!(
        bracket_column, indicator_column,
        "{back_row:?} {header_row:?}"
    );
}
