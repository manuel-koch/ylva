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

#[test]
fn clarify_choices_wrap_in_a_narrow_terminal() {
    let mut state = ylva::AppState::new();
    state.mode = ylva::tui_reducer_state::TuiMode::ClarifyPending {
        id: uuid::Uuid::new_v4(),
        question: "Pick?".into(),
        context: None,
        choices: Some(vec!["alpha beta gamma delta epsilon zeta".into()]),
    };
    let buffer = render_offline(&mut state, 20, 30);
    let banner = state.layout.clarify_banner;
    let rows: Vec<String> = (banner.y..banner.y + banner.height)
        .map(|row| {
            (banner.x..banner.x + banner.width)
                .map(|column| buffer[(column, row)].symbol())
                .collect::<String>()
        })
        .collect();
    assert!(
        rows.iter().any(|row| row.contains("1. alpha beta")),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("delta epsilon")),
        "{rows:?}"
    );
    assert!(rows.iter().any(|row| row.contains("zeta")), "{rows:?}");
}

#[test]
fn clarify_wrapped_choices_scroll_and_reflow_after_resize() {
    let mut state = ylva::AppState::new();
    state.mode = ylva::tui_reducer_state::TuiMode::ClarifyPending {
        id: uuid::Uuid::new_v4(),
        question: "Pick?".into(),
        context: None,
        choices: Some(vec![
            "alpha beta gamma delta epsilon zeta eta theta".into(),
            "last option".into(),
        ]),
    };
    state.clarify_banner_state.clarify_scroll_offset = usize::MAX;
    let buffer = render_offline(&mut state, 20, 12);
    let banner = state.layout.clarify_banner;
    assert!(banner.height <= 4);
    assert!(state.clarify_banner_state.clarify_scroll_offset > 0);
    assert!(rendered_text(&buffer).contains("last option"));
    state.clarify_banner_state.clarify_scroll_offset = 0;
    let buffer = render_offline(&mut state, 20, 12);
    assert!(rendered_text(&buffer).contains("alpha beta"));
    assert!(rendered_text(&buffer).contains("▼"));
    let buffer = render_offline(&mut state, 80, 30);
    assert!(rendered_text(&buffer).contains("1. alpha beta gamma delta epsilon zeta eta theta"));
    assert_eq!(state.clarify_banner_state.clarify_scroll_offset, 0);
}

#[test]
fn session_picker_renders_actions_timestamps_and_elided_titles_on_small_terminals() {
    use ylva::tui_reducer_state::{
        SessionAction, SessionChoice, SessionPicker, SessionPickerPhase, SlashOverlay,
    };
    for (width, height) in [(120, 40), (60, 15), (32, 9), (10, 6)] {
        let mut state = ylva::AppState::new();
        let mut picker = SessionPicker::loading();
        picker.phase = SessionPickerPhase::Ready;
        picker.action = SessionAction::Clone;
        picker.choices = vec![SessionChoice {
            session_id: uuid::Uuid::new_v4(),
            title: "Long safe 日本語 title ".repeat(20),
            last_used_at: "2026-01-01 12:00:00 +01:00".into(),
            ..Default::default()
        }];
        state.slash_overlay = SlashOverlay::SessionPicker(picker);
        let buffer = render_offline(&mut state, width, height);
        let text = rendered_text(&buffer);
        if width >= 32 {
            assert_eq!(text.matches("Resume").count(), 1, "{text}");
            assert_eq!(text.matches("Clone").count(), 1, "{text}");
            assert!(!text.contains("[x]"), "{text}");
            assert!(!text.contains("[ ]"), "{text}");
            assert!(text.contains("2026-01-01"), "{text}");
            let layout = state.layout.slash_overlay;
            assert_eq!(
                layout.resume_action.width,
                " [ ✓ Resume ] ".chars().count() as u16
            );
            assert_eq!(
                layout.clone_action.width,
                " [ ✓ Clone ] ".chars().count() as u16
            );
            assert_ne!(
                buffer[(layout.resume_action.x, layout.resume_action.y)].bg,
                buffer[(layout.clone_action.x, layout.clone_action.y)].bg
            );
            let popup_rows = text
                .lines()
                .skip(usize::from(layout.content_area.y.saturating_sub(1)))
                .take(usize::from(
                    layout.clone_action.y.saturating_sub(layout.content_area.y) + 3,
                ))
                .collect::<Vec<_>>();
            assert!(popup_rows[0].contains("Sessions"), "{text}");
            assert!(!popup_rows[0].contains("Resume"), "{text}");
            assert!(
                popup_rows
                    .iter()
                    .all(|row| !row.contains("enter") && !row.contains("esc")),
                "{text}"
            );
        }
        if width >= 60 {
            assert!(text.contains("+01:00"), "{text}");
            assert!(text.contains('…'), "{text}");
            assert_eq!(text.matches("enter activate").count(), 1, "{text}");
            assert_eq!(text.matches("esc cancel").count(), 1, "{text}");
        }
    }
}

#[test]
fn session_picker_buttons_use_rendered_hit_targets_and_activate_on_click() {
    use ylva::tui_reducer_state::{
        Effect, SessionAction, SessionChoice, SessionPicker, SessionPickerPhase, SlashOverlay,
    };
    let textarea = ylva::TextareaContext {
        is_empty: true,
        text: String::new(),
        cursor_screen_row: 0,
        screen_row_is_last: true,
        ..ylva::TextareaContext::default()
    };
    for (width, height) in [(120, 40), (60, 15), (30, 9)] {
        for action in SessionAction::ALL {
            let mut state = ylva::AppState::new();
            let mut picker = SessionPicker::loading();
            picker.phase = SessionPickerPhase::Ready;
            let session_id = uuid::Uuid::new_v4();
            picker.choices.push(SessionChoice {
                session_id,
                title: "target".into(),
                last_used_at: "date".into(),
                ..Default::default()
            });
            state.slash_overlay = SlashOverlay::SessionPicker(picker);
            render_offline(&mut state, width, height);
            let layout = state.layout.slash_overlay.clone();
            let button = match action {
                SessionAction::Resume => layout.resume_action,
                SessionAction::Clone => layout.clone_action,
                SessionAction::Delete => layout.delete_action,
            };
            if button.width == 0 {
                continue;
            }
            let effects = ylva::presenter::update(
                &mut state,
                ylva::TuiEvent::Mouse(crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ),
                    column: button.x,
                    row: button.y,
                    modifiers: KeyModifiers::NONE,
                }),
                &textarea,
            );
            let expected = match action {
                SessionAction::Delete => Effect::DeleteSession {
                    source_id: session_id,
                },
                action => Effect::SelectSession {
                    source_id: session_id,
                    action,
                },
            };
            assert_eq!(effects, vec![expected], "{action:?} at {width}x{height}");
            let SlashOverlay::SessionPicker(picker) = &state.slash_overlay else {
                panic!()
            };
            assert_eq!(picker.action, action);
        }
    }
}

#[test]
fn session_picker_status_and_errors_are_shown_once_without_popup_keybindings() {
    use ylva::tui_reducer_state::{SessionChoice, SessionPicker, SessionPickerPhase, SlashOverlay};
    for (phase, empty, error, expected) in [
        (
            SessionPickerPhase::Loading,
            true,
            None,
            "Loading sessions...",
        ),
        (SessionPickerPhase::Preparing, false, None, "Resuming..."),
        (
            SessionPickerPhase::Ready,
            true,
            None,
            "No other root sessions.",
        ),
        (
            SessionPickerPhase::Ready,
            false,
            Some("Selection failed"),
            "Selection failed",
        ),
    ] {
        for (width, height) in [(120, 40), (60, 15), (30, 9)] {
            let mut state = ylva::AppState::new();
            let mut picker = SessionPicker::loading();
            picker.phase = phase;
            picker.error = error.map(str::to_string);
            if !empty {
                picker.choices.push(SessionChoice {
                    session_id: uuid::Uuid::new_v4(),
                    title: "target".into(),
                    last_used_at: "date".into(),
                    ..Default::default()
                });
            }
            state.slash_overlay = SlashOverlay::SessionPicker(picker);
            let text = rendered_text(&render_offline(&mut state, width, height));
            assert_eq!(text.matches(expected).count(), 1, "{text}");
            assert!(
                !text.contains("Esc cancels") && !text.contains("Enter confirms"),
                "{text}"
            );
            assert!(!text.contains("loading models"), "{text}");
        }
    }
}

#[test]
fn agents_popup_panel_sits_above_the_input_rather_than_centered() {
    for (width, height) in [(120, 40), (60, 15), (30, 9)] {
        let mut state = ylva::AppState::new();
        state.open_agents_popup();
        let buffer = render_offline(&mut state, width, height);
        let text = rendered_text(&buffer);
        let input_area = state.layout.input_area.rect;
        let popup = state.layout.agents_popup.rect;
        assert!(popup.width > 0 && popup.height > 0, "{text}");
        assert_eq!(popup.x, input_area.x, "{text}");
        assert_eq!(popup.width, input_area.width, "{text}");
        assert_eq!(popup.bottom(), input_area.y, "{text}");
        assert_eq!(state.layout.agents_popup.visible_rows, 1, "{text}");
        let popup_rows = text
            .lines()
            .skip(usize::from(popup.y))
            .take(usize::from(popup.height))
            .collect::<Vec<_>>();
        assert!(popup_rows[0].contains("Agents"), "{text}");
    }
}

#[test]
fn agents_popup_root_row_counts_a_pending_root_tool_call_live() {
    let mut state = ylva::AppState::new();
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: uuid::Uuid::new_v4(),
        name: "bash".to_string(),
        state: Box::new(ylva::ToolCallState::Pending {
            arguments: serde_json::json!({"command": "make test"}),
            content_sections: vec![],
            title_arguments: vec![],
        }),
        collapsed: true,
    });
    state.open_agents_popup();
    let buffer = render_offline(&mut state, 100, 30);
    let text = rendered_text(&buffer);
    // The call counts the moment it is pending, before it ever finishes.
    assert!(text.contains("1 tools"), "{text}");
}

#[test]
fn agents_popup_replayed_run_shows_recovered_tool_count_without_lazy_load() {
    let run_id = uuid::Uuid::new_v4();
    let mut state = ylva::AppState::new();
    let mut conversation = ylva::tui_reducer_state::SubagentConversation {
        info: ylva::tui_reducer_state::SubagentRunInfo {
            run_id,
            bubble_id: uuid::Uuid::new_v4(),
            agent_type: "research".to_string(),
            task: "inspect the patch".to_string(),
            label: "Inspect patch".to_string(),
        },
        started_at: None,
        finished_at: None,
        recorded_duration: None,
        outcome: None,
        messages: vec![],
        queued_agent_messages: vec![],
        turn_buffer: Default::default(),
        context_usage: None,
        needs_lazy_load: true,
        recovered_tool_call_count: Some(4),
    };
    conversation.recovered_tool_call_count = Some(4);
    state.subagent_conversations.insert(run_id, conversation);
    state.open_agents_popup();
    let buffer = render_offline(&mut state, 100, 30);
    let text = rendered_text(&buffer);
    assert!(text.contains("4 tools"), "{text}");
    assert!(
        state.subagent_needs_lazy_load(run_id),
        "the transcript must not have been lazily loaded to show the count"
    );
}

#[tokio::test]
async fn typed_manual_compaction_preserves_persisted_transcript_and_replays_marker() {
    let directory = tempfile::tempdir().unwrap();
    let store = ylva::Store::create(
        directory.path(),
        directory.path(),
        uuid::Uuid::new_v4(),
        "mock",
        "test",
        Some("default"),
    )
    .unwrap();
    let (backend, last_buffer, _) = InspectableTestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    let conversation = Arc::new(EngineImpl::new(
        Arc::new(MockProvider::new(
            vec!["completed answer".into()],
            Duration::ZERO,
        )),
        common::test_engine_config(),
    ));
    let summary = Arc::new(EngineImpl::new(
        Arc::new(MockProvider::new(
            vec!["Short factual summary.".into()],
            Duration::ZERO,
        )),
        common::test_engine_config(),
    ));
    let (agent, updates) = AgentLoop::new(conversation, Arc::new(ToolRegistry::new()));
    let agent = agent
        .with_compaction_engine(summary)
        .with_store(store.clone());
    let (actions, action_rx) = mpsc::channel(64);
    let run = tokio::spawn(async move {
        tui_driver::run_tui(
            &mut terminal,
            agent,
            updates,
            None,
            action_rx,
            &mut NoopClipboard,
        )
        .await
        .unwrap()
    });
    type_and_enter(&actions, &"Older useful fact. ".repeat(30)).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            store.flush().await;
            if ylva::Store::read_messages(store.path()).unwrap().len() == 2 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    type_and_enter(&actions, "Latest explicit task must remain verbatim").await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            store.flush().await;
            if ylva::Store::read_messages(store.path()).unwrap().len() == 4 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let original = ylva::Store::read_messages(store.path()).unwrap();
    type_and_enter(&actions, "/compact").await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let text = rendered_text(&last_buffer.lock().unwrap());
            if text.contains("messages summarized") {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("manual compaction marker should render");
    drop(actions);
    let state = run.await.unwrap();
    store.flush().await;
    let persisted = ylva::Store::read_session_state(store.path()).unwrap();
    assert_eq!(persisted.messages, original);
    assert_eq!(persisted.compaction_transcript_boundary, Some(2));
    assert_eq!(
        persisted
            .events
            .iter()
            .filter(|event| matches!(event, ylva::StoreEvent::Compaction { .. }))
            .count(),
        1
    );
    assert!(state.chat_entries.iter().any(|entry| matches!(
        entry,
        ChatEntry::CompactionMarker {
            summarized_messages: 2
        }
    )));
    let mut replay = ylva::AppState::new();
    replay.replay_messages(
        &persisted.messages,
        &[],
        persisted.compaction_transcript_boundary,
        &[],
    );
    assert!(replay.chat_entries.iter().any(|entry| matches!(
        entry,
        ChatEntry::CompactionMarker {
            summarized_messages: 2
        }
    )));
}

#[tokio::test]
async fn compaction_capacity_warning_is_rendered_at_startup_before_any_prompt() {
    let (backend, last_buffer, _) = InspectableTestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    let (action_tx, action_rx) = mpsc::channel(64);
    let mut conversation_config = common::test_engine_config();
    conversation_config.context_length = Some(98_304);
    let mut summary_config = common::test_engine_config();
    summary_config.context_length = Some(32_768);
    summary_config.model = "small-summarizer".to_string();
    let conversation_engine = Arc::new(EngineImpl::new(
        Arc::new(MockProvider::new(
            vec!["the answer".to_string()],
            Duration::ZERO,
        )),
        conversation_config,
    ));
    let summary_engine = Arc::new(EngineImpl::new(
        Arc::new(MockProvider::new(Vec::new(), Duration::ZERO)),
        summary_config,
    ));
    let (agent, ui_rx) = AgentLoop::new(conversation_engine, Arc::new(ToolRegistry::new()));
    let agent = agent.with_compaction_engine(summary_engine);
    let run_handle = tokio::spawn(async move {
        tui_driver::run_tui(
            &mut terminal,
            agent,
            ui_rx,
            None,
            action_rx,
            &mut NoopClipboard,
        )
        .await
        .expect("run_tui completed")
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock"));
            if rendered.contains("small-summarizer")
                && rendered.contains("Warning: conversation engine")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("capacity warning must render at startup without a user prompt");
    type_and_enter(&action_tx, "question").await;
    let rendered = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock"));
            if rendered.contains("the answer") {
                break rendered;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("warning and response should render");
    assert!(rendered.contains("small-summarizer"), "{rendered}");
    assert!(rendered.contains("32768"), "{rendered}");
    assert!(rendered.contains("68812"), "{rendered}");
    assert_eq!(
        rendered.matches("Warning: conversation engine").count(),
        1,
        "{rendered}"
    );
    assert!(
        rendered
            .find("Warning: conversation engine")
            .expect("capacity warning")
            < rendered.find("the answer").expect("response"),
        "{rendered}",
    );
    drop(action_tx);
    run_handle.await.expect("run task joined");
}

#[tokio::test]
async fn switching_models_rechecks_compaction_capacity_before_any_prompt() {
    for switch_provider_connection in [false, true] {
        let (backend, last_buffer, _) = InspectableTestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        let (action_tx, action_rx) = mpsc::channel(64);
        let mut safe_config = common::test_engine_config();
        safe_config.provider_connection = "safe-provider".to_string();
        safe_config.model = "safe-conversation".to_string();
        safe_config.context_length = None;
        let mut large_config = safe_config.clone();
        if switch_provider_connection {
            large_config.provider_connection = "large-provider".to_string();
        }
        large_config.model = "large-conversation".to_string();
        let mut summary_config = common::test_engine_config();
        summary_config.model = "small-summarizer".to_string();
        summary_config.context_length = Some(32_768);
        let large_model = ModelInfo {
            pricing: None,
            score: None,
            id: "large-conversation".to_string(),
            max_output_tokens: None,
            context_length: Some(98_304),
            reasoning_evidence: ylva::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: None,
            reasoning_default: None,
            input_modalities: None,
        };
        let safe_engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
            Arc::new(CatalogMockProvider {
                provider: MockProvider::new(vec!["the answer".to_string()], Duration::ZERO),
                models: vec![
                    ModelInfo {
                        pricing: None,
                        score: None,
                        id: "safe-conversation".to_string(),
                        context_length: Some(32_768),
                        ..large_model.clone()
                    },
                    large_model.clone(),
                ],
            }),
            safe_config,
        ));
        let large_engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
            Arc::new(CatalogMockProvider {
                provider: MockProvider::new(vec!["the answer".to_string()], Duration::ZERO),
                models: vec![large_model],
            }),
            large_config,
        ));
        let conversation_engine = Arc::new(
            ylva::EngineRouter::new(
                std::collections::HashMap::from([
                    ("safe".to_string(), safe_engine),
                    ("large".to_string(), large_engine),
                ]),
                "safe",
            )
            .expect("test router"),
        );
        let summary_engine = Arc::new(EngineImpl::new(
            Arc::new(MockProvider::new(Vec::new(), Duration::ZERO)),
            summary_config,
        ));
        let (agent, ui_rx) = AgentLoop::new(conversation_engine, Arc::new(ToolRegistry::new()));
        let agent = agent.with_compaction_engine(summary_engine);
        let run_handle = tokio::spawn(async move {
            tui_driver::run_tui(
                &mut terminal,
                agent,
                ui_rx,
                None,
                action_rx,
                &mut NoopClipboard,
            )
            .await
            .expect("run_tui completed")
        });
        type_and_enter(&action_tx, "/models large").await;
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock"));
                if rendered.contains("large-conversation") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the large model appears in the picker");
        // Enter opens the parameter popup; Tab focuses Apply and Enter confirms.
        type_and_enter(&action_tx, "").await;
        action_tx
            .send(AppAction::KeyInput(KeyEvent::new(
                KeyCode::Tab,
                KeyModifiers::NONE,
            )))
            .await
            .expect("action channel open");
        type_and_enter(&action_tx, "").await;
        let rendered = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock"));
                if rendered.contains("Warning: conversation engine")
                    && rendered.contains("small-summarizer")
                {
                    break rendered;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| {
            panic!(
                "switching must warn while idle, without sending a conversation prompt:\n{}",
                rendered_text(&last_buffer.lock().expect("buffer snapshot lock")),
            )
        });
        assert!(rendered.contains("98304"), "{rendered}");
        assert!(rendered.contains("32768"), "{rendered}");
        assert!(rendered.contains("Idle"), "{rendered}");
        assert!(!rendered.contains("the answer"), "{rendered}");
        type_and_enter(&action_tx, "question").await;
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock"));
                if rendered.contains("the answer") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the first prompt completes");
        drop(action_tx);
        let state = run_handle.await.expect("run task joined");
        assert_eq!(
            state
                .chat_entries
                .iter()
                .filter(|entry| matches!(
                    entry, ChatEntry::Notice { text } if text.contains("Warning: conversation engine")
                ))
                .count(),
            1,
            "the first request must not repeat the model-switch warning: {:?}",
            state.chat_entries,
        );
    }
}

#[tokio::test]
async fn model_switch_capacity_checks_keep_controls_responsive_and_replace_pending_checks() {
    let catalog_started = Arc::new(Notify::new());
    let release_catalog = Arc::new(Notify::new());
    let mut engines: std::collections::HashMap<String, Arc<dyn Engine>> =
        std::collections::HashMap::new();
    for (engine_name, context_length) in [
        ("safe", Some(32_768)),
        ("delayed", None),
        ("latest", Some(98_304)),
    ] {
        let mut engine =
            DelayedCatalogEngine::new(catalog_started.clone(), release_catalog.clone());
        engine.config.provider_connection = format!("{engine_name}-provider");
        engine.config.model = format!("{engine_name}-model");
        engine.config.context_length = context_length;
        if context_length.is_none() {
            engine = engine.with_catalog_hydration();
        }
        engines.insert(engine_name.to_string(), Arc::new(engine));
    }
    let summary_engine = engines["safe"].clone();
    let conversation_engine =
        Arc::new(ylva::EngineRouter::new(engines, "safe").expect("test router"));
    let (mut agent, mut updates) =
        AgentLoop::new(conversation_engine.clone(), Arc::new(ToolRegistry::new()));
    agent = agent.with_compaction_engine(summary_engine);
    let handle = agent.run();
    agent
        .send_command(ylva::AgentCommand::Stop {
            reason: "startup barrier".to_string(),
        })
        .await;
    let idle = tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            match updates.recv().await {
                Some(ylva::UiUpdate::ContextUsage { .. } | ylva::UiUpdate::ModelChangeApplied) => {
                    continue
                }
                other => break other,
            }
        }
    })
    .await;
    assert!(matches!(idle, Ok(Some(ylva::UiUpdate::AgentIdle))));
    for engine_name in ["delayed", "latest"] {
        let provider_connection = format!("{engine_name}-provider");
        let model = format!("{engine_name}-model");
        conversation_engine
            .switch_model_option(&ylva::ProviderModelOption {
                context_length_override: None,
                max_output_tokens_override: None,
                provider_connection: provider_connection.clone(),
                model: ModelInfo {
                    pricing: None,
                    score: None,
                    max_output_tokens: None,
                    id: model.clone(),
                    context_length: None,
                    reasoning_evidence: ylva::llm::ReasoningEvidence::Unknown,
                    reasoning_efforts: None,
                    reasoning_default: None,
                    input_modalities: None,
                },
                reasoning_effort: None,
            })
            .expect("switch to the requested provider");
        agent
            .send_command(ylva::AgentCommand::RecordModelChanged {
                parameters: Default::default(),
                provider_connection,
                model,
            })
            .await;
        if engine_name == "delayed" {
            tokio::time::timeout(Duration::from_secs(1), catalog_started.notified())
                .await
                .expect("model-switch capacity check resolves missing metadata");
            agent
                .send_command(ylva::AgentCommand::Stop {
                    reason: "controls must remain responsive".to_string(),
                })
                .await;
            let idle = tokio::time::timeout(Duration::from_secs(1), async {
                loop {
                    match updates.recv().await {
                        Some(
                            ylva::UiUpdate::ContextUsage { .. }
                            | ylva::UiUpdate::ModelChangeApplied,
                        ) => continue,
                        other => break other,
                    }
                }
            })
            .await;
            assert!(matches!(idle, Ok(Some(ylva::UiUpdate::AgentIdle))));
        }
    }
    let update = tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            match updates.recv().await {
                Some(ylva::UiUpdate::ContextUsage { .. } | ylva::UiUpdate::ModelChangeApplied) => {
                    continue
                }
                other => break other,
            }
        }
    })
    .await
    .expect("the latest switch must replace the blocked check")
    .expect("capacity warning");
    assert!(matches!(
        update,
        ylva::UiUpdate::Notice { text, run_id: None }
            if text.contains("latest-provider/latest-model")
                && text.contains("98304")
                && text.contains("32768")
                && !text.contains("delayed-model")
    ));
    drop(agent);
    handle.await.expect("loop joins").expect("loop shuts down");
    release_catalog.notify_one();
    assert!(
        updates.try_recv().is_err(),
        "no stale switch notice is emitted"
    );
}

#[tokio::test]
async fn startup_catalog_checks_keep_the_tui_responsive_and_cancel_a_waiting_prompt() {
    let catalog_started = Arc::new(Notify::new());
    let release_catalog = Arc::new(Notify::new());
    let chat_started = Arc::new(Notify::new());
    let release_chat = Arc::new(Notify::new());
    let engine = Arc::new(
        DelayedCatalogEngine::with_chat(
            catalog_started.clone(),
            release_catalog.clone(),
            chat_started.clone(),
            release_chat.clone(),
        )
        .with_catalog_hydration(),
    );
    let (backend, last_buffer, _) = InspectableTestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    let (action_tx, action_rx) = mpsc::channel(64);
    let (agent, ui_rx) = AgentLoop::new(engine.clone(), Arc::new(ToolRegistry::new()));
    let agent = agent.with_compaction_engine(engine.clone());
    let run_handle = tokio::spawn(async move {
        tui_driver::run_tui(
            &mut terminal,
            agent,
            ui_rx,
            None,
            action_rx,
            &mut NoopClipboard,
        )
        .await
        .expect("run_tui completed")
    });
    tokio::time::timeout(Duration::from_secs(1), catalog_started.notified())
        .await
        .expect("startup resolves an unconfigured context window");
    type_and_enter(&action_tx, "cancel this waiting prompt").await;
    send(&action_tx, AppAction::Escape).await;
    send(&action_tx, AppAction::Escape).await;
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock"));
            if rendered.contains("cancel this waiting prompt") && rendered.contains("Idle") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("input and cancellation must work while startup metadata is pending");
    release_catalog.notify_one();
    type_and_enter(&action_tx, "new question").await;
    tokio::time::timeout(Duration::from_secs(1), chat_started.notified())
        .await
        .expect("a new prompt starts normally after cancelling the waiting prompt");
    release_chat.notify_one();
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock"));
            if rendered.contains("conversation update") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the replacement prompt completes");
    drop(action_tx);
    let state = run_handle.await.expect("run task joined");
    assert_eq!(state.agent_mode, ylva::AgentMode::Idle);
    assert_eq!(
        engine.chat_calls.load(Ordering::SeqCst),
        1,
        "the cancelled waiting prompt must never reach the provider",
    );
}

#[tokio::test]
async fn models_command_renders_loading_feedback_before_catalog_finishes() {
    let catalog_started = Arc::new(Notify::new());
    let release_catalog = Arc::new(Notify::new());
    let engine = Arc::new(DelayedCatalogEngine::new(
        Arc::clone(&catalog_started),
        Arc::clone(&release_catalog),
    ));
    let registry = Arc::new(ToolRegistry::new());
    let (backend, last_buffer, _) = InspectableTestBackend::new(80, 24);
    let terminal = Terminal::new(backend).expect("test terminal");
    let (action_tx, action_rx) = mpsc::channel(64);

    let run_handle = tokio::spawn({
        let mut terminal = terminal;
        async move {
            let (agent, ui_rx) = AgentLoop::new(engine, registry);
            tui_driver::run_tui(
                &mut terminal,
                agent,
                ui_rx,
                None,
                action_rx,
                &mut NoopClipboard,
            )
            .await
            .expect("run_tui completed")
        }
    });

    let catalog_started_wait = catalog_started.notified();
    type_and_enter(&action_tx, "/models").await;
    tokio::time::timeout(Duration::from_secs(1), catalog_started_wait)
        .await
        .expect("model catalog request should start");

    let rendered = last_buffer.lock().expect("buffer snapshot lock").clone();
    let rendered_text = rendered_text(&rendered);
    assert!(
        rendered_text.contains("Loading models"),
        "the TUI should show loading feedback while the provider catalog is pending:\n{rendered_text}"
    );

    release_catalog.notify_one();
    drop(action_tx);
    run_handle.await.expect("run task joined");
}

#[tokio::test]
async fn initial_slash_command_prompt_runs_command_instead_of_reaching_provider() {
    let catalog_started = Arc::new(Notify::new());
    let release_catalog = Arc::new(Notify::new());
    let engine = Arc::new(DelayedCatalogEngine::new(
        Arc::clone(&catalog_started),
        Arc::clone(&release_catalog),
    ));
    let registry = Arc::new(ToolRegistry::new());
    let (backend, last_buffer, _) = InspectableTestBackend::new(80, 24);
    let terminal = Terminal::new(backend).expect("test terminal");
    let (action_tx, action_rx) = mpsc::channel(64);

    let run_handle = tokio::spawn({
        let mut terminal = terminal;
        let engine = Arc::clone(&engine);
        async move {
            let (agent, ui_rx) = AgentLoop::new(engine, registry);
            tui_driver::run_tui(
                &mut terminal,
                agent,
                ui_rx,
                Some("/models".to_string()),
                action_rx,
                &mut NoopClipboard,
            )
            .await
            .expect("run_tui completed")
        }
    });

    tokio::time::timeout(Duration::from_secs(1), catalog_started.notified())
        .await
        .expect("the initial /models prompt should start the catalog request");
    let rendered = rendered_text(&last_buffer.lock().expect("buffer snapshot lock").clone());
    assert!(
        rendered.contains("Loading models"),
        "initial /models must show loading feedback:\n{rendered}"
    );

    release_catalog.notify_one();
    drop(action_tx);
    run_handle.await.expect("run task joined");
    assert_eq!(
        engine.chat_calls.load(Ordering::SeqCst),
        0,
        "a slash command must never be sent to the provider",
    );
}

#[tokio::test]
async fn model_catalog_does_not_block_conversation_updates() {
    let catalog_started = Arc::new(Notify::new());
    let release_catalog = Arc::new(Notify::new());
    let chat_started = Arc::new(Notify::new());
    let release_chat = Arc::new(Notify::new());
    let engine = Arc::new(DelayedCatalogEngine::with_chat(
        Arc::clone(&catalog_started),
        Arc::clone(&release_catalog),
        Arc::clone(&chat_started),
        Arc::clone(&release_chat),
    ));
    let registry = Arc::new(ToolRegistry::new());
    let (backend, last_buffer, frame_count) = InspectableTestBackend::new(80, 24);
    let terminal = Terminal::new(backend).expect("test terminal");
    let (action_tx, action_rx) = mpsc::channel(64);

    let run_handle = tokio::spawn({
        let mut terminal = terminal;
        async move {
            let (agent, ui_rx) = AgentLoop::new(engine, registry);
            tui_driver::run_tui(
                &mut terminal,
                agent,
                ui_rx,
                None,
                action_rx,
                &mut NoopClipboard,
            )
            .await
            .expect("run_tui completed")
        }
    });

    type_and_enter(&action_tx, "hi").await;
    tokio::time::timeout(Duration::from_secs(1), chat_started.notified())
        .await
        .expect("conversation request should start");

    type_and_enter(&action_tx, "/models").await;
    tokio::time::timeout(Duration::from_secs(1), catalog_started.notified())
        .await
        .expect("model catalog request should start");

    let frames_before_conversation = frame_count.load(Ordering::SeqCst);
    release_chat.notify_one();
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let rendered = last_buffer.lock().expect("buffer snapshot lock").clone();
            if rendered_text(&rendered).contains("conversation update") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("conversation updates should render while model discovery is pending");
    assert!(
        frame_count.load(Ordering::SeqCst) > frames_before_conversation,
        "the driver should continue rendering while the catalog is pending"
    );

    release_catalog.notify_one();
    drop(action_tx);
    run_handle.await.expect("run task joined");
}

#[test]
fn help_popup_footer_shows_popup_controls_instead_of_input_controls() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::TuiState;

    let mut terminal = Terminal::new(TestBackend::new(120, 20)).expect("terminal");
    let mut state = TuiState::new();
    state.help_popup.show_help = true;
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

    let rendered: String = (0..20u16)
        .flat_map(|row| (0..120u16).map(move |column| (column, row)))
        .map(|(column, row)| {
            terminal
                .backend()
                .buffer()
                .cell((column, row))
                .unwrap()
                .symbol()
                .to_string()
        })
        .collect();
    assert!(
        rendered.contains("esc close · ctrl-c quit · F1 close"),
        "help popup footer should advertise popup controls: {rendered:?}"
    );
    assert!(
        !rendered.contains("enter send"),
        "help popup footer must not advertise sending: {rendered:?}"
    );
    assert!(
        !rendered.contains("esc clear draft"),
        "help popup footer must not advertise clearing the draft: {rendered:?}"
    );
    assert!(
        !rendered.contains("scroll"),
        "help popup footer must not advertise cursor or scroll controls: {rendered:?}"
    );
}

#[test]
fn busy_help_popup_footer_shows_cancel_and_quit() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;
    use ylva::{AgentMode, TuiState};

    let mut terminal = Terminal::new(TestBackend::new(120, 20)).expect("terminal");
    let mut state = TuiState::new();
    state.help_popup.show_help = true;
    state.parent_agent_mode = AgentMode::Streaming;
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

    let rendered: String = (0..20u16)
        .flat_map(|row| (0..120u16).map(move |column| (column, row)))
        .map(|(column, row)| {
            terminal
                .backend()
                .buffer()
                .cell((column, row))
                .unwrap()
                .symbol()
                .to_string()
        })
        .collect();
    assert!(
        rendered.contains("esc close · ctrl-c cancel & quit · F1 close"),
        "busy help popup footer should advertise cancellation and quit: {rendered:?}"
    );
}

#[test]
fn model_picker_footer_shows_picker_controls_instead_of_send() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::{ModelChoice, SlashOverlay};
    use ylva::tui_widgets;
    use ylva::{ModelInfo, ProviderModelOption, TuiState};

    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut state = TuiState {
        slash_overlay: SlashOverlay::ModelPicker {
            parameters: None,
            choices: vec![ModelChoice {
                configured: None,
                configuration_warnings: Vec::new(),
                catalog_context_length: None,
                label: ylva::tui_reducer_state::ChoiceLabel {
                    identity: "stub/thinking".to_string(),
                    details: vec!["reasoning: default".to_string()],
                },
                reasoning_options: ylva::llm::ReasoningEffortOptions::default(),
                initial_reasoning_effort: None,
                selection: ProviderModelOption {
                    context_length_override: None,
                    max_output_tokens_override: None,
                    provider_connection: "stub".to_string(),
                    model: ModelInfo {
                        pricing: None,
                        score: None,
                        max_output_tokens: None,
                        id: "thinking".to_string(),
                        context_length: None,
                        reasoning_evidence: ylva::llm::ReasoningEvidence::Unknown,
                        reasoning_efforts: Some(vec!["low".to_string(), "high".to_string()]),
                        reasoning_default: None,
                        input_modalities: None,
                    },
                    reasoning_effort: None,
                },
                is_active: false,
                engine_name: None,
                selection_target: None,
                selection_preview_error: None,
                favorite_rank: None,
            }],
            filter: String::new(),
            selected: 0,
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
        !rendered.contains("←/→ effort"),
        "the list no longer adjusts reasoning, so its footer must not say so: {rendered:?}"
    );
    assert!(
        rendered.contains("enter parameters"),
        "rendered footer: {rendered:?}"
    );
    assert!(
        rendered.contains("esc cancel"),
        "rendered footer: {rendered:?}"
    );
    assert!(
        rendered.contains("Engines & Provider Models  (1)"),
        "model picker must use the provider models title with the row count: {rendered:?}"
    );
    assert!(
        !rendered.contains("adjust reasoning"),
        "model picker title must not duplicate footer controls: {rendered:?}"
    );
    assert!(
        !rendered.contains("enter send"),
        "model picker must not advertise sending: {rendered:?}"
    );
}

#[test]
fn model_picker_details_show_highlighted_compaction_effect() {
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::{ModelChoice, SlashOverlay};
    use ylva::tui_widgets;
    use ylva::{
        CompactionEngineDisplayInfo, EngineDisplayInfo, ModelInfo, ModelSelectionTarget,
        ProviderModelOption, TuiState,
    };

    let make_choice =
        |name: &str, provider_connection: &str, model_id: &str, context_length: usize| {
            ModelChoice {
                configured: None,
                configuration_warnings: Vec::new(),
                catalog_context_length: Some(context_length),
                label: ylva::tui_reducer_state::ChoiceLabel {
                    identity: format!("{name} → {provider_connection}/{model_id}"),
                    details: vec![format!(
                        "context: {}",
                        ylva::llm::token_estimate::format_token_estimate(context_length)
                    )],
                },
                selection: ProviderModelOption {
                    context_length_override: None,
                    max_output_tokens_override: None,
                    provider_connection: provider_connection.to_string(),
                    model: ModelInfo {
                        pricing: None,
                        score: None,
                        max_output_tokens: None,
                        id: model_id.to_string(),
                        context_length: Some(context_length),
                        reasoning_evidence: ylva::llm::ReasoningEvidence::Unknown,
                        reasoning_efforts: None,
                        reasoning_default: None,
                        input_modalities: None,
                    },
                    reasoning_effort: None,
                },
                reasoning_options: ylva::llm::ReasoningEffortOptions::default(),
                initial_reasoning_effort: None,
                is_active: name == "engine-a",
                engine_name: Some(name.to_string()),
                selection_target: Some(ModelSelectionTarget {
                    engine_name: Some(name.to_string()),
                    provider_connection: provider_connection.to_string(),
                    model: model_id.to_string(),
                    context_length,
                    max_output_tokens: None,
                }),
                selection_preview_error: None,
                favorite_rank: None,
            }
        };
    let mut state = TuiState {
        engine_display: EngineDisplayInfo {
            config_modified: false,
            engine_name: "engine-a".to_string(),
            provider_connection: "mock".to_string(),
            model: "model-a".to_string(),
            reasoning_effort: None,
            compaction_engine: Some(CompactionEngineDisplayInfo {
                config_modified: false,
                engine_name: "engine-a".to_string(),
                provider_connection: "mock".to_string(),
                model: "model-a".to_string(),
                context_length: 32_768,
                follows_conversation: false,
                shares_conversation: true,
            }),
            inherits_parent_runtime: false,
        },
        slash_overlay: SlashOverlay::ModelPicker {
            parameters: None,
            choices: vec![
                make_choice("engine-a", "mock", "model-a", 131_072),
                make_choice("engine-b", "mock", "model-b", 65_536),
                make_choice("engine-c", "mock", "model-a", 131_072),
                make_choice("engine-d", "mock-alt", "model-a", 131_072),
                make_choice(
                    "openrouter-dense",
                    "openrouter",
                    "openai/gpt-6-luna",
                    98_304,
                ),
            ],
            filter: String::new(),
            selected: 1,
        },
        ..TuiState::new()
    };
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).expect("terminal");
    let mut textarea = TextArea::default();
    let footer_foreground = |terminal: &Terminal<TestBackend>| {
        let buffer = terminal.backend().buffer();
        let row_width = buffer.area.width as usize;
        buffer
            .content()
            .chunks(row_width)
            .find(|row| {
                row.iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>()
                    .contains("Compaction uses")
            })
            .and_then(|row| row.iter().find(|cell| cell.symbol() == "C"))
            .map(|cell| cell.fg)
            .expect("compaction detail foreground")
    };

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
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(!rendered.contains("Conversation:"));
    assert!(rendered.contains("Compaction uses mock/model-a, context: 32.8K"));
    assert!(!rendered.contains("Compaction uses mock/model-a, context: 32.8K."));
    assert_eq!(footer_foreground(&terminal), Color::Rgb(255, 165, 0));

    if let SlashOverlay::ModelPicker { selected, .. } = &mut state.slash_overlay {
        *selected = 0;
    }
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
        .expect("redraw");
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(rendered.contains("Compaction uses mock/model-a, context: 131.1K"));
    assert_eq!(footer_foreground(&terminal), Color::DarkGray);

    if let SlashOverlay::ModelPicker { selected, .. } = &mut state.slash_overlay {
        *selected = 2;
    }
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
        .expect("redraw with matching provider/model");
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(rendered.contains("engine-c → mock/model-a  context: 131.1K"));
    assert!(rendered.contains("Compaction uses mock/model-a, context: 32.8K"));
    assert_eq!(footer_foreground(&terminal), Color::Rgb(255, 165, 0));

    if let SlashOverlay::ModelPicker { selected, .. } = &mut state.slash_overlay {
        *selected = 3;
    }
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
        .expect("redraw with a different provider connection");
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(rendered.contains("Compaction uses mock/model-a, context: 32.8K"));
    assert_eq!(footer_foreground(&terminal), Color::Rgb(255, 165, 0));

    for (selected, context_length) in [(4, 98_304), (2, 131_072), (3, 131_072)] {
        state
            .engine_display
            .compaction_engine
            .as_mut()
            .expect("compaction engine display")
            .context_length = context_length;
        if let SlashOverlay::ModelPicker {
            selected: highlighted,
            ..
        } = &mut state.slash_overlay
        {
            *highlighted = selected;
        }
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
            .expect("redraw with matching context windows");
        assert_eq!(
            footer_foreground(&terminal),
            Color::DarkGray,
            "equal context windows must not warn for choice {selected}, even when provider or model differs",
        );
    }

    state
        .engine_display
        .compaction_engine
        .as_mut()
        .expect("compaction engine display")
        .follows_conversation = true;
    if let SlashOverlay::ModelPicker { selected, .. } = &mut state.slash_overlay {
        *selected = 1;
    }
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
        .expect("redraw with implicit compaction engine");
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(rendered.contains("Compaction uses mock/model-b, context: 65.5K"));
    assert_eq!(footer_foreground(&terminal), Color::DarkGray);
    assert!(!rendered.contains("No summarizer is configured."));

    let mut narrow_state = state;
    let mut narrow_terminal = Terminal::new(TestBackend::new(36, 20)).expect("narrow terminal");
    narrow_terminal
        .draw(|frame| {
            tui_widgets::draw(
                frame,
                &mut narrow_state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("narrow draw");
    assert!(
        narrow_state.slash_overlay_layout.content_area.height > 0,
        "the picker rows must remain usable when details do not fit"
    );
    let rendered: String = narrow_terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(
        !rendered.contains("Conversation:"),
        "the detail area should yield to picker controls on narrow terminals"
    );
}

#[test]
fn model_picker_click_uses_rendered_row_geometry_without_switching() {
    use ratatui::backend::TestBackend;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    use ylva::TuiEvent;
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: model_picker_choices(2),
        filter: String::new(),
        selected: 0,
    };
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).expect("terminal");
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            ylva::render::render(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");

    let content_area = state.layout.slash_overlay.content_area;
    assert!(
        content_area.height >= 2,
        "both model rows must be represented in the rendered content area"
    );
    assert_eq!(
        state
            .layout
            .slash_overlay
            .row_at(content_area.x, content_area.y + 2),
        Some(2),
        "row indices count the `Models` header row before the first entry"
    );
    let effects = ylva::presenter::update(
        &mut state,
        TuiEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: content_area.x,
            row: content_area.y + 2,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea_context(),
    );

    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("model-1")
    );
    assert!(
        effects.is_empty(),
        "a rendered-row click must not confirm the model switch: {effects:?}"
    );
}

#[test]
fn model_picker_click_uses_absolute_row_after_scrolling() {
    use ratatui::backend::TestBackend;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    use ylva::TuiEvent;
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: model_picker_choices(20),
        filter: String::new(),
        selected: 0,
    };
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).expect("terminal");
    let mut textarea = TextArea::default();

    terminal
        .draw(|frame| {
            ylva::render::render(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("initial draw");
    for _ in 0..20 {
        ylva::presenter::update(
            &mut state,
            TuiEvent::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            }),
            &empty_textarea_context(),
        );
    }
    terminal
        .draw(|frame| {
            ylva::render::render(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("scrolled draw");

    let content_area = state.layout.slash_overlay.content_area;
    let first_visible_row = state.layout.slash_overlay.first_visible_row;
    assert!(
        first_visible_row > 0,
        "the fixture must exercise a scrolled popup"
    );
    let effects = ylva::presenter::update(
        &mut state,
        TuiEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: content_area.x,
            row: content_area.y,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea_context(),
    );

    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        // One `Models` header row precedes the entries.
        Some(format!("model-{}", first_visible_row - 1).as_str())
    );
    assert!(
        effects.is_empty(),
        "a scrolled-row click must not confirm the model switch: {effects:?}"
    );
    let first_visible_row_before_click = first_visible_row;
    terminal
        .draw(|frame| {
            ylva::render::render(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("redraw after click");
    assert_eq!(
        state.layout.slash_overlay.first_visible_row, first_visible_row_before_click,
        "clicking a visible row must not reposition the popup"
    );
}

#[test]
fn model_picker_moves_selection_up_inside_scrolled_window() {
    use ratatui::backend::TestBackend;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::{AppState, InputEvent, SlashOverlay};
    use ylva::TuiEvent;
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: model_picker_choices(20),
        filter: String::new(),
        selected: 0,
    };
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).expect("terminal");
    let mut textarea = TextArea::default();
    let textarea_context = empty_textarea_context();

    terminal
        .draw(|frame| {
            ylva::render::render(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("initial draw");
    for _ in 0..20 {
        ylva::presenter::update(
            &mut state,
            TuiEvent::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            }),
            &textarea_context,
        );
        terminal
            .draw(|frame| {
                ylva::render::render(
                    frame,
                    &mut state,
                    &mut textarea,
                    None,
                    None,
                    &ylva::ToolRegistry::new(),
                );
            })
            .expect("scroll draw");
    }
    let first_visible_row = state.layout.slash_overlay.first_visible_row;
    assert!(first_visible_row > 0);
    let current_model_index = state
        .selected_model()
        .and_then(|choice| choice.selection.model.id.strip_prefix("model-"))
        .and_then(|index| index.parse::<usize>().ok())
        .expect("selected model index");
    // One `Models` header row precedes the entries.
    let first_visible_model = first_visible_row - 1;
    let moves_inside_window = current_model_index - first_visible_model;
    for step in 1..=moves_inside_window {
        ylva::presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
                KeyCode::Up,
                KeyModifiers::NONE,
            ))),
            &textarea_context,
        );
        terminal
            .draw(|frame| {
                ylva::render::render(
                    frame,
                    &mut state,
                    &mut textarea,
                    None,
                    None,
                    &ylva::ToolRegistry::new(),
                );
            })
            .expect("up-navigation draw");
        assert_eq!(
            state
                .selected_model()
                .map(|choice| choice.selection.model.id.as_str()),
            Some(format!("model-{}", current_model_index - step).as_str())
        );
        assert_eq!(
            state.layout.slash_overlay.first_visible_row, first_visible_row,
            "moving within the visible window must not keep the selection at its lower edge"
        );
    }

    ylva::presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
            KeyCode::Up,
            KeyModifiers::NONE,
        ))),
        &textarea_context,
    );
    terminal
        .draw(|frame| {
            ylva::render::render(
                frame,
                &mut state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("upper-bound navigation draw");
    assert_eq!(
        state
            .selected_model()
            .and_then(|choice| choice.selection.model.id.strip_prefix("model-"))
            .and_then(|index| index.parse::<usize>().ok()),
        Some(first_visible_model - 1)
    );
    assert_eq!(
        state.layout.slash_overlay.first_visible_row,
        first_visible_row - 1,
        "the window should move only after selection crosses its upper edge"
    );
}

#[test]
fn model_picker_shows_scrollbar_when_entries_overflow() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::SlashOverlay;
    use ylva::tui_widgets;
    use ylva::TuiState;

    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut state = TuiState {
        slash_overlay: SlashOverlay::ModelPicker {
            parameters: None,
            choices: model_picker_choices(20),
            filter: String::new(),
            selected: 0,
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
    // The popup reserves the last interior column (x=78, between the content
    // and right border) for its scrollbar on this 80-column terminal.
    let scrollbar_symbols: String = (0..20u16)
        .map(|row| buffer.cell((78, row)).unwrap().symbol().to_string())
        .collect();
    assert!(
        scrollbar_symbols.contains('┃'),
        "overflowing model picker must render a scrollbar thumb: {scrollbar_symbols:?}"
    );
    assert!(
        scrollbar_symbols.contains('↓'),
        "overflowing model picker must show a downward scroll indicator: {scrollbar_symbols:?}"
    );
}

/// A live filter that matches nothing must not make the picker vanish
/// entirely — the panel stays open (so the user can keep editing the
/// filter) and shows a message explaining why nothing is listed.
#[test]
fn model_picker_shows_a_message_instead_of_vanishing_when_the_filter_matches_nothing() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::{ModelChoice, SlashOverlay};
    use ylva::tui_widgets;
    use ylva::{ModelInfo, ProviderModelOption, TuiState};

    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut state = TuiState {
        slash_overlay: SlashOverlay::ModelPicker {
            parameters: None,
            choices: vec![ModelChoice {
                configured: None,
                configuration_warnings: Vec::new(),
                catalog_context_length: None,
                label: ylva::tui_reducer_state::ChoiceLabel {
                    identity: "stub/thinking".to_string(),
                    details: vec!["reasoning: default".to_string()],
                },
                reasoning_options: ylva::llm::ReasoningEffortOptions::default(),
                initial_reasoning_effort: None,
                selection: ProviderModelOption {
                    context_length_override: None,
                    max_output_tokens_override: None,
                    provider_connection: "stub".to_string(),
                    model: ModelInfo {
                        pricing: None,
                        score: None,
                        max_output_tokens: None,
                        id: "thinking".to_string(),
                        context_length: None,
                        reasoning_evidence: ylva::llm::ReasoningEvidence::Unknown,
                        reasoning_efforts: None,
                        reasoning_default: None,
                        input_modalities: None,
                    },
                    reasoning_effort: None,
                },
                is_active: false,
                engine_name: None,
                selection_target: None,
                selection_preview_error: None,
                favorite_rank: None,
            }],
            filter: "no-such-model".to_string(),
            selected: 0,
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
        rendered.contains("Nothing matched your model filter."),
        "the panel must explain why it is empty instead of vanishing: {rendered:?}"
    );
    assert!(
        rendered.contains("Engines & Provider Models"),
        "the panel must stay open under its usual title: {rendered:?}"
    );
}

#[tokio::test]
async fn click_inside_help_popup_keeps_it_open() {
    let provider = MockProvider::new(vec!["hello".to_string()], Duration::from_millis(200));
    let (backend, last_buffer, _) = InspectableTestBackend::new(80, 24);
    let terminal = Terminal::new(backend).expect("test terminal");
    let (action_tx, action_rx) = mpsc::channel(64);
    let registry = Arc::new(ToolRegistry::new());

    let run_handle = tokio::spawn({
        let mut terminal = terminal;
        async move {
            let engine = Arc::new(EngineImpl::new(
                Arc::new(provider),
                common::test_engine_config(),
            ));
            let (agent, ui_rx) = AgentLoop::new(engine, registry);
            tui_driver::run_tui(
                &mut terminal,
                agent,
                ui_rx,
                None,
                action_rx,
                &mut NoopClipboard,
            )
            .await
            .expect("run_tui completed")
        }
    });

    send(&action_tx, AppAction::ShowHelp).await;
    wait_for_frame(&last_buffer, |buffer| {
        rendered_text(buffer).contains("Help")
    })
    .await;

    // Click well inside the popup (80x24 terminal → popup spans x:10..70, y:4..20).
    send(
        &action_tx,
        AppAction::MouseInput(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 40,
            row: 10,
            modifiers: KeyModifiers::NONE,
        }),
    )
    .await;
    drop(action_tx);

    let state = tokio::time::timeout(Duration::from_secs(5), run_handle)
        .await
        .expect("TUI shutdown completed")
        .expect("task joined");
    assert!(
        state.help_popup.show_help,
        "click inside the help popup must not close it"
    );
}

#[tokio::test]
async fn click_outside_help_popup_closes_it() {
    let provider = MockProvider::new(vec!["hello".to_string()], Duration::from_millis(200));
    let (backend, last_buffer, _) = InspectableTestBackend::new(80, 24);
    let terminal = Terminal::new(backend).expect("test terminal");
    let (action_tx, action_rx) = mpsc::channel(64);
    let registry = Arc::new(ToolRegistry::new());

    let run_handle = tokio::spawn({
        let mut terminal = terminal;
        async move {
            let engine = Arc::new(EngineImpl::new(
                Arc::new(provider),
                common::test_engine_config(),
            ));
            let (agent, ui_rx) = AgentLoop::new(engine, registry);
            tui_driver::run_tui(
                &mut terminal,
                agent,
                ui_rx,
                None,
                action_rx,
                &mut NoopClipboard,
            )
            .await
            .expect("run_tui completed")
        }
    });

    send(&action_tx, AppAction::ShowHelp).await;
    wait_for_frame(&last_buffer, |buffer| {
        rendered_text(buffer).contains("Help")
    })
    .await;

    // Click outside the popup (top-left corner is outside the centered popup).
    send(
        &action_tx,
        AppAction::MouseInput(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 1,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }),
    )
    .await;
    drop(action_tx);

    let state = tokio::time::timeout(Duration::from_secs(5), run_handle)
        .await
        .expect("TUI shutdown completed")
        .expect("task joined");
    assert!(
        !state.help_popup.show_help,
        "click outside the help popup must close it"
    );
}

#[test]
fn help_popup_shows_profile_paths() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use std::path::PathBuf;
    use ylva::{tui_widgets, TuiDisplayMetadata, TuiState};

    let backend = TestBackend::new(120, 100);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut state = TuiState {
        display_metadata: TuiDisplayMetadata {
            profile_name: "work".to_string(),
            profile_path: Some(PathBuf::from("/tmp/ylva-home/profiles/work/config.toml")),
            ylva_home: Some(PathBuf::from("/tmp/ylva-home")),
            workspace_root: Some(PathBuf::from("/workspace/example")),
            new_version_hint: None,
        },
        ..TuiState::new()
    };
    state.help_popup.show_help = true;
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
    let rendered: String = (0..80u16)
        .flat_map(|row| (0..120u16).map(move |column| (column, row)))
        .map(|(column, row)| buffer.cell((column, row)).unwrap().symbol().to_string())
        .collect();
    assert!(
        rendered.contains("  Profile path:   /tmp/ylva-home/profiles/work/config.toml"),
        "help popup should show the resolved profile path: {rendered:?}"
    );
    assert!(
        rendered.contains("Environment"),
        "help popup should label profile and workspace details as environment: {rendered:?}"
    );
    assert!(
        rendered.contains("  Profile:        work"),
        "profile values should align after their labels: {rendered:?}"
    );
    assert!(
        rendered.contains("  Ylva home:      /tmp/ylva-home"),
        "help popup should show the resolved Ylva home: {rendered:?}"
    );
    assert!(
        rendered.contains("  Workspace root: /workspace/example"),
        "help popup should show the discovered workspace root: {rendered:?}"
    );
    let environment_entry_lines = [
        "  Ylva home:      /tmp/ylva-home",
        "  Profile:        work",
        "  Profile path:   /tmp/ylva-home/profiles/work/config.toml",
        "  Workspace root: /workspace/example",
    ];
    let environment_entry_positions: Vec<usize> = environment_entry_lines
        .iter()
        .map(|entry| {
            rendered
                .find(entry)
                .unwrap_or_else(|| panic!("missing environment entry {entry:?}: {rendered:?}"))
        })
        .collect();
    assert!(
        environment_entry_positions
            .windows(2)
            .all(|pair| pair[0] < pair[1]),
        "help popup environment entries should appear in the requested order: {rendered:?}"
    );
    assert!(
        rendered.contains(&format!("  Version:  v{}", ylva::BUILD_INFO.version)),
        "build values should align after their labels: {rendered:?}"
    );
    assert!(
        !rendered.contains("Ylva - Agent-Harness"),
        "help popup should not repeat the build product name: {rendered:?}"
    );
}

#[test]
fn help_popup_notes_new_version_after_current_version() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use ratatui_textarea::TextArea;
    use ylva::tui_widgets;

    let mut terminal = Terminal::new(TestBackend::new(160, 100)).expect("terminal");
    let mut state = ylva::TuiState::new();
    state.display_metadata.new_version_hint = Some(ylva::NewVersionHint {
        version: "99.0.0".to_string(),
        release_url: "https://example.test/v99".to_string(),
    });
    state.help_popup.show_help = true;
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
    let rendered: String = (0..100u16)
        .map(|row| {
            (0..160u16)
                .map(|column| buffer.cell((column, row)).unwrap().symbol().to_string())
                .collect::<String>()
                + "\n"
        })
        .collect();

    assert!(
        rendered.contains(&format!(
            "Version:  v{} (v99.0.0 available: https://example.test/v99)",
            ylva::BUILD_INFO.version
        )),
        "{rendered}"
    );
    assert!(!rendered.contains("New version:"), "{rendered}");
}

/// Two `/models` rows with details long enough to be clipped on narrow terminals.
fn long_model_picker_choices(choice_count: usize) -> Vec<ylva::tui_reducer_state::ModelChoice> {
    use ylva::tui_reducer_state::ModelChoice;
    (0..choice_count)
        .map(|index| ModelChoice {
            configured: None,
            configuration_warnings: Vec::new(),
            catalog_context_length: Some(131_072),
            label: if index == 0 {
                ylva::tui_reducer_state::ChoiceLabel {
                    identity: "shortcut → stub/a-very-long-model-identifier-for-narrow-terminals"
                        .to_string(),
                    details: vec![
                        "context: 131.1K".to_string(),
                        "reasoning: default".to_string(),
                    ],
                }
            } else {
                ylva::tui_reducer_state::ChoiceLabel {
                    identity: format!("stub/other-model-{index}"),
                    details: vec![
                        "context: 65.5K".to_string(),
                        "reasoning: unavailable".to_string(),
                    ],
                }
            },
            reasoning_options: ylva::llm::ReasoningEffortOptions::default(),
            initial_reasoning_effort: None,
            selection: ylva::ProviderModelOption {
                context_length_override: None,
                max_output_tokens_override: None,
                provider_connection: "stub".to_string(),
                model: ylva::ModelInfo {
                    pricing: None,
                    score: None,
                    max_output_tokens: None,
                    id: format!("model-{index}"),
                    context_length: Some(131_072),
                    reasoning_evidence: ylva::llm::ReasoningEvidence::Unknown,
                    reasoning_efforts: None,
                    reasoning_default: None,
                    input_modalities: None,
                },
                reasoning_effort: None,
            },
            is_active: false,
            engine_name: (index == 0).then(|| "shortcut".to_string()),
            selection_target: None,
            selection_preview_error: None,
            favorite_rank: None,
        })
        .collect()
}

/// Draw the app state into a fresh terminal and return every buffer row as text.
fn draw_app_state_rows(
    state: &mut ylva::AppState,
    width: u16,
    height: u16,
) -> (Vec<String>, Terminal<ratatui::backend::TestBackend>) {
    use ratatui::backend::TestBackend;
    use ratatui_textarea::TextArea;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    let mut textarea = TextArea::default();
    terminal
        .draw(|frame| {
            ylva::render::render(
                frame,
                state,
                &mut textarea,
                None,
                None,
                &ylva::ToolRegistry::new(),
            );
        })
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let rows = (0..height)
        .map(|row| {
            (0..width)
                .map(|column| buffer.cell((column, row)).unwrap().symbol().to_string())
                .collect()
        })
        .collect();
    (rows, terminal)
}

#[test]
fn model_picker_splits_identity_and_details_into_rows_on_narrow_terminals() {
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: long_model_picker_choices(2),
        filter: String::new(),
        selected: 0,
    };

    let (rows, _terminal) = draw_app_state_rows(&mut state, 50, 30);
    let identity_row = rows
        .iter()
        .position(|row| row.contains("shortcut → "))
        .expect("the identity row must be rendered");
    assert!(
        rows[identity_row].contains('…'),
        "a long identity must be elided to the panel width: {:?}",
        rows[identity_row]
    );
    assert!(
        !rows[identity_row].contains("context:"),
        "details must not share the identity row on narrow terminals: {:?}",
        rows[identity_row]
    );
    assert!(
        rows[identity_row + 1].contains("context: 131.1K  reasoning: default"),
        "the details must render complete on the row below: {:?}",
        rows[identity_row + 1]
    );
    assert!(
        state.layout.slash_overlay.row_layout == ylva::tui_reducer_state::PickerRowLayout::TwoRows,
        "the layout must record the two-row mode for input mapping"
    );
}

#[test]
fn model_picker_keeps_one_row_per_model_on_wide_terminals() {
    use ylva::tui_reducer_state::{AppState, PickerRowLayout, SlashOverlay};
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: long_model_picker_choices(2),
        filter: String::new(),
        selected: 0,
    };

    let (rows, _terminal) = draw_app_state_rows(&mut state, 120, 30);
    assert!(
        rows.iter().any(|row| row.contains(
            "shortcut → stub/a-very-long-model-identifier-for-narrow-terminals  context: 131.1K"
        )),
        "wide terminals must keep identity and details on one row: {rows:?}"
    );
    assert_eq!(
        state.layout.slash_overlay.row_layout,
        PickerRowLayout::SingleRow
    );
}

#[test]
fn model_picker_click_on_details_row_selects_its_model_on_narrow_terminals() {
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    use ylva::TuiEvent;
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: long_model_picker_choices(2),
        filter: String::new(),
        selected: 0,
    };
    let (_rows, _terminal) = draw_app_state_rows(&mut state, 50, 30);

    // Rows: `Engines` header, shortcut identity, shortcut details, `Models`
    // header, catalog identity, catalog details.
    let content_area = state.layout.slash_overlay.content_area;
    let details_row_of_second_model = content_area.y + 5;
    let effects = ylva::presenter::update(
        &mut state,
        TuiEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: content_area.x,
            row: details_row_of_second_model,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea_context(),
    );

    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("model-1"),
        "clicking the details row of a model must highlight that model"
    );
    assert!(
        effects.is_empty(),
        "a click must not confirm the switch: {effects:?}"
    );
}

#[test]
fn model_picker_height_fills_the_space_above_input() {
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: model_picker_choices(60),
        filter: String::new(),
        selected: 0,
    };
    // The popup's bottom border touches the input.
    let (rows, _terminal) = draw_app_state_rows(&mut state, 100, 60);
    let space_above_input = state.layout.input_area.rect.y;
    let expected_inner_height = space_above_input.saturating_sub(2) as usize;
    assert!(
        expected_inner_height > 0,
        "the fixture terminal must leave room above the input"
    );
    let title_row = rows
        .iter()
        .position(|row| row.contains("Engines & Provider Models"))
        .expect("the picker title must be rendered");
    let popup_outer_height = space_above_input as usize - title_row;
    assert_eq!(
        popup_outer_height - 2,
        expected_inner_height,
        "the picker must use all the space above the input"
    );
}

#[test]
fn model_picker_marks_the_active_model_by_style_instead_of_a_text_suffix() {
    use ratatui::style::{Color, Modifier};
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    let mut choices = long_model_picker_choices(3);
    choices[0].is_active = true;
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices,
        filter: String::new(),
        // The third model is highlighted so the second stays an inactive, unselected row.
        selected: 2,
    };

    let (rows, terminal) = draw_app_state_rows(&mut state, 120, 30);
    assert!(
        rows.iter().all(|row| !row.contains("— active")),
        "the active marker must not be rendered as text: {rows:?}"
    );

    let buffer = terminal.backend().buffer();
    let style_of_text = |needle: &str| {
        let row_index = rows
            .iter()
            .position(|row| row.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} must be rendered: {rows:?}"));
        let byte_index = rows[row_index].find(needle).expect("needle is in the row");
        let column = rows[row_index][..byte_index].chars().count();
        let cell = buffer.cell((column as u16, row_index as u16)).unwrap();
        (cell.fg, cell.modifier)
    };

    assert_eq!(
        style_of_text("shortcut → "),
        (Color::Green, Modifier::BOLD),
        "the active model's identity must be green and bold"
    );
    assert_eq!(
        style_of_text("stub/other-model-1"),
        (Color::Gray, Modifier::empty()),
        "inactive models keep the list text style"
    );
}

#[test]
fn model_picker_uses_two_rows_at_any_width_when_a_single_line_would_not_fit() {
    use ylva::tui_reducer_state::{AppState, PickerRowLayout, SlashOverlay};

    // 74 columns is above the footer's narrow threshold, but the long labels
    // do not fit one row, so the picker must still split each model.
    let mut long_state = AppState::new();
    long_state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: long_model_picker_choices(2),
        filter: String::new(),
        selected: 0,
    };
    let (rows, _terminal) = draw_app_state_rows(&mut long_state, 74, 30);
    assert_eq!(
        long_state.layout.slash_overlay.row_layout,
        PickerRowLayout::TwoRows
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("context: 131.1K  reasoning: default")),
        "the details must be rendered on their own row: {rows:?}"
    );

    // Short labels fit one row at the same width and stay on one row each.
    let mut short_state = AppState::new();
    short_state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: model_picker_choices(2),
        filter: String::new(),
        selected: 0,
    };
    let (rows, _terminal) = draw_app_state_rows(&mut short_state, 74, 30);
    assert_eq!(
        short_state.layout.slash_overlay.row_layout,
        PickerRowLayout::SingleRow
    );
    assert!(
        rows.iter().any(|row| row.contains("stub/model-0")),
        "short models must keep their single row: {rows:?}"
    );
}

fn press_key(state: &mut ylva::AppState, code: KeyCode) {
    let textarea = empty_textarea_context();
    ylva::presenter::update(
        state,
        ylva::TuiEvent::Input(ylva::tui_reducer_state::InputEvent::KeyInput(
            KeyEvent::new(code, KeyModifiers::NONE),
        )),
        &textarea,
    );
}

#[test]
fn model_picker_page_keys_move_by_the_visible_entry_count() {
    use ylva::tui_reducer_state::{AppState, PickerRowLayout, SlashOverlay};

    // One row per model: a page is the list height in entries.
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: model_picker_choices(60),
        filter: String::new(),
        selected: 0,
    };
    let (_rows, _terminal) = draw_app_state_rows(&mut state, 100, 30);
    let page = state.layout.slash_overlay.content_area.height as usize;
    assert!(
        page > 3,
        "the fixture must show more than the old fixed step"
    );

    press_key(&mut state, KeyCode::PageDown);
    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some(format!("model-{page}").as_str()),
        "PageDown must move by one visible page of single-row entries"
    );
    press_key(&mut state, KeyCode::PageUp);
    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("model-0"),
        "PageUp must return by the same page"
    );

    // Two rows per model: a page holds half as many entries.
    let mut two_row_state = AppState::new();
    two_row_state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: long_model_picker_choices(60),
        filter: String::new(),
        selected: 0,
    };
    let (_rows, _terminal) = draw_app_state_rows(&mut two_row_state, 50, 30);
    assert_eq!(
        two_row_state.layout.slash_overlay.row_layout,
        PickerRowLayout::TwoRows
    );
    let two_row_page = two_row_state.layout.slash_overlay.content_area.height as usize / 2;
    press_key(&mut two_row_state, KeyCode::PageDown);
    assert_eq!(
        two_row_state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some(format!("model-{two_row_page}").as_str()),
        "two-row pages must hold the entries that fit, not the rows"
    );
}

#[test]
fn session_picker_page_keys_move_by_the_visible_entry_count() {
    use ylva::tui_reducer_state::{
        AppState, SessionAction, SessionChoice, SessionPicker, SessionPickerPhase, SlashOverlay,
    };

    let mut picker = SessionPicker::loading();
    picker.phase = SessionPickerPhase::Ready;
    picker.action = SessionAction::Resume;
    picker.choices = (0..60)
        .map(|index| SessionChoice {
            session_id: uuid::Uuid::new_v4(),
            title: format!("session {index}"),
            last_used_at: "2026-01-01 12:00:00 +01:00".into(),
            ..Default::default()
        })
        .collect();
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::SessionPicker(picker);
    let (_rows, _terminal) = draw_app_state_rows(&mut state, 100, 30);
    let page = state.layout.slash_overlay.content_area.height as usize;
    assert!(
        page > 3,
        "the fixture must show more than the old fixed step"
    );

    press_key(&mut state, KeyCode::PageDown);
    let SlashOverlay::SessionPicker(picker) = &state.slash_overlay else {
        panic!("the session picker must stay open")
    };
    assert_eq!(
        picker.selected, page,
        "PageDown must move by one visible page"
    );
    press_key(&mut state, KeyCode::PageUp);
    let SlashOverlay::SessionPicker(picker) = &state.slash_overlay else {
        panic!("the session picker must stay open")
    };
    assert_eq!(picker.selected, 0, "PageUp must return by the same page");
}

#[test]
fn model_parameter_popup_renders_one_row_per_parameter_with_its_footer_hints() {
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    let mut choices = long_model_picker_choices(1);
    choices[0].selection.model.reasoning_efforts = Some(vec!["low".to_string()]);
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        choices,
        filter: String::new(),
        selected: 0,
        parameters: None,
    };
    state.open_model_parameters();

    let (rows, _terminal) = draw_app_state_rows(&mut state, 120, 30);
    let text: String = rows.join("\n");
    assert!(
        text.contains("Model parameters  ·  shortcut → stub/a-very-long-model-identifier-for-narrow-terminals"),
        "the popup must be titled with the edited model: {text}"
    );
    assert!(text.contains("Context length:  ◂ 131.1K"), "{text}");
    assert!(text.contains("Reasoning effort:    default ▸"), "{text}");

    assert!(
        text.contains("parameter"),
        "popup footer must name the cursor keys: {text}"
    );
    assert!(text.contains("back"), "popup footer must name esc: {text}");
    assert!(
        !text.contains("effort") || !text.contains("←/→ effort"),
        "the list footer must no longer advertise reasoning cycling"
    );
}

#[test]
fn model_picker_keeps_the_group_header_visible_when_scrolling_back_to_the_first_entry() {
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    let choices = long_model_picker_choices(40);
    let last = choices.len() - 1;
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        choices,
        filter: String::new(),
        selected: last,
        parameters: None,
    };
    let (rows, _terminal) = draw_app_state_rows(&mut state, 120, 30);
    let has_header = |rows: &[String]| rows.iter().any(|row| row.contains("│ Models "));
    assert!(!has_header(&rows), "header scrolled away: {rows:#?}");

    if let SlashOverlay::ModelPicker { selected, .. } = &mut state.slash_overlay {
        *selected = 0;
    }
    let (rows, _terminal) = draw_app_state_rows(&mut state, 120, 30);
    assert!(has_header(&rows), "header must be shown: {rows:#?}");
}

#[test]
fn model_parameter_popup_records_clickable_direction_glyphs() {
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    let mut choices = long_model_picker_choices(1);
    choices[0].selection.model.reasoning_efforts = Some(vec!["low".to_string()]);
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        choices,
        filter: String::new(),
        selected: 0,
        parameters: None,
    };
    state.open_model_parameters();
    let (rows, _terminal) = draw_app_state_rows(&mut state, 120, 30);
    let hit = state
        .layout
        .slash_overlay
        .parameter_glyphs
        .iter()
        .find(|hit| hit.delta == -1 && hit.row == 0)
        .expect("smaller-value glyph of the first row");
    let line: Vec<char> = rows[hit.area.y as usize].chars().collect();
    assert_eq!(line[hit.area.x as usize + 1], '◂', "{line:?}");
}

#[test]
fn model_parameter_popup_fills_the_apply_button_under_the_pointer() {
    use ratatui::backend::TestBackend;
    use ratatui_textarea::TextArea;
    use ylva::tui_reducer_state::{AppState, SlashOverlay};
    let mut choices = long_model_picker_choices(1);
    choices[0].selection.model.reasoning_efforts = Some(vec!["low".to_string()]);
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        choices,
        filter: String::new(),
        selected: 0,
        parameters: None,
    };
    state.open_model_parameters();
    let (rows, _terminal) = draw_app_state_rows(&mut state, 120, 30);
    let (apply_row, apply_line) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.contains("✓ Apply"))
        .expect("apply button row");
    let apply_column = apply_line
        .find("✓ Apply")
        .map(|byte_index| apply_line[..byte_index].chars().count() as u16)
        .unwrap();
    let mut background_at = |pointer: Option<(u16, u16)>| {
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).expect("terminal");
        let mut textarea = TextArea::default();
        terminal
            .draw(|frame| {
                ylva::render::render(
                    frame,
                    &mut state,
                    &mut textarea,
                    None,
                    pointer,
                    &ylva::ToolRegistry::new(),
                );
            })
            .expect("draw");
        terminal
            .backend()
            .buffer()
            .cell((apply_column, apply_row as u16))
            .unwrap()
            .bg
    };
    let idle = background_at(None);
    let hovered = background_at(Some((apply_column, apply_row as u16)));
    assert_ne!(idle, hovered, "hovering Apply must fill the button");
}

#[test]
fn gateway_reasoning_parameter_row_renders_unverified_and_default_reset() {
    use ylva::tui_reducer_state::{ChoiceLabel, ModelChoice, SlashOverlay};
    let mut state = ylva::AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        choices: vec![ModelChoice {
            configured: None,
            configuration_warnings: Vec::new(),
            selection: ylva::llm::ProviderModelOption {
                max_output_tokens_override: None,
                provider_connection: "arbitrary".to_string(),
                model: ylva::llm::ModelInfo {
                    pricing: None,
                    score: None,
                    max_output_tokens: None,
                    reasoning_evidence: ylva::llm::ReasoningEvidence::Unknown,
                    id: "upstream/model".to_string(),
                    context_length: None,
                    reasoning_efforts: None,
                    reasoning_default: None,
                    input_modalities: None,
                },
                reasoning_effort: Some("medium".to_string()),
                context_length_override: None,
            },
            initial_reasoning_effort: Some("medium".to_string()),
            reasoning_options: ylva::llm::ReasoningEffortOptions {
                selectable_efforts: Some(Vec::new()),
                unverified_efforts: vec!["medium".to_string()],
                show_capability: true,
            },
            label: ChoiceLabel {
                identity: "arbitrary/upstream/model".to_string(),
                details: Vec::new(),
            },
            is_active: true,
            engine_name: None,
            catalog_context_length: None,
            selection_target: None,
            selection_preview_error: None,
            favorite_rank: None,
        }],
        filter: String::new(),
        selected: 0,
        parameters: None,
    };
    state.open_model_parameters();
    let text = rendered_text(&render_offline(&mut state, 120, 40));
    assert!(text.contains("medium (unverified)"), "{text}");
    assert!(text.contains("esc"), "{text}");
    state.move_model_parameter_cursor(1);
    state.adjust_model_parameter(-3);
    let text = rendered_text(&render_offline(&mut state, 120, 40));
    assert!(text.contains("Reasoning effort:"), "{text}");
    assert!(text.contains("default"), "{text}");
    assert!(!text.contains("(unverified)"), "{text}");
}

fn skill_completion_state(
    skills: &[(&str, &str)],
) -> (ylva::AppState, ylva::skills::policy::SkillCompletionCatalog) {
    use std::collections::BTreeMap;
    use ylva::skills::policy::{EligibleSkill, SkillCompletionCatalog};
    use ylva::tui_reducer_state::{
        CompletionState, DraftSnapshot, LogicalDraftPosition, QueryOrigin,
    };

    let catalog = SkillCompletionCatalog::from_eligible_skills(
        skills
            .iter()
            .map(|(name, description)| {
                ((*name).to_string(), EligibleSkill::new(*name, *description))
            })
            .collect::<BTreeMap<_, _>>(),
    );
    let draft = DraftSnapshot {
        lines: vec!["@".to_string()],
        caret: LogicalDraftPosition { row: 0, column: 1 },
        marker_ranges: Vec::new(),
        selection_active: false,
    };
    let mut state = ylva::AppState::new();
    state.skill_completion_catalog = catalog.clone();
    state.completion = CompletionState::create(1, 0, &draft, &catalog, QueryOrigin::FreshTypedAt);
    (state, catalog)
}

fn skill_completion_draft() -> ylva::tui_reducer_state::DraftSnapshot {
    use ylva::tui_reducer_state::{DraftSnapshot, LogicalDraftPosition};
    DraftSnapshot {
        lines: vec!["@".to_string()],
        caret: LogicalDraftPosition { row: 0, column: 1 },
        marker_ranges: Vec::new(),
        selection_active: false,
    }
}

fn skill_completion_row_text(buffer: &Buffer, state: &ylva::AppState, row: usize) -> String {
    let area = state.layout.inline_completion.row_hitboxes[row].0;
    (area.x..area.right())
        .map(|column| buffer[(column, area.y)].symbol())
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[test]
fn skill_completion_catalog_reconciliation_redraws_removed_selection_and_empty_snapshot() {
    let (mut state, _) =
        skill_completion_state(&[("alpha", "old alpha hint"), ("beta", "old beta hint")]);
    state.completion.as_mut().unwrap().selected_name = Some("beta".into());
    let before = render_offline(&mut state, 80, 20);
    let old_beta_area = state
        .layout
        .inline_completion
        .row_hitboxes
        .iter()
        .find(|(_, name)| name == "beta")
        .expect("beta was rendered")
        .0;
    assert!(rendered_text(&before).contains("▸ beta"));

    let (_, replacement) =
        skill_completion_state(&[("alpha", "updated alpha hint"), ("gamma", "new gamma hint")]);
    assert!(state.completion.as_mut().unwrap().reconcile_catalog(
        0,
        &skill_completion_draft(),
        &replacement,
    ));
    state.skill_completion_catalog = replacement;
    let after = render_offline(&mut state, 80, 20);
    let text = rendered_text(&after);
    assert!(text.contains("▸ alpha"), "{text}");
    assert!(text.contains("gamma"), "{text}");
    assert!(text.contains("updated alpha hint"), "{text}");
    assert!(!text.contains("new gamma hint"), "{text}");
    assert!(
        !text.contains("beta") && !text.contains("old alpha hint"),
        "{text}"
    );
    assert!(state
        .layout
        .inline_completion
        .row_hitboxes
        .iter()
        .all(|(_, name)| name != "beta"));
    assert_ne!(
        state
            .layout
            .inline_completion
            .candidate_name_at(old_beta_area.x, old_beta_area.y),
        Some("beta"),
    );

    let (_, empty) = skill_completion_state(&[]);
    assert!(!state.completion.as_mut().unwrap().reconcile_catalog(
        0,
        &skill_completion_draft(),
        &empty,
    ));
    state.skill_completion_catalog = empty;
    let cleared = render_offline(&mut state, 80, 20);
    assert!(!rendered_text(&cleared).contains(" Completion "));
    assert!(state.layout.inline_completion.row_hitboxes.is_empty());
    assert_eq!(
        state
            .layout
            .inline_completion
            .candidate_name_at(old_beta_area.x, old_beta_area.y),
        None
    );
}

#[test]
fn skill_completion_preserves_long_verbatim_name_without_approval_label() {
    let name = "example-skill-with-a-verbatim-name-that-must-not-be-cut";
    let (mut state, _) = skill_completion_state(&[(
        name,
        "a description hint that is deliberately much longer than the available row",
    )]);

    let buffer = render_offline(&mut state, 105, 20);
    let layout = &state.layout.inline_completion;
    assert_eq!(layout.row_hitboxes.len(), 1, "{}", rendered_text(&buffer));
    let row = skill_completion_row_text(&buffer, &state, 0);
    assert!(
        row.contains(&format!("▸ {name}")),
        "verbatim name must survive: {row:?}"
    );
    assert!(
        !row.contains("requires user approval"),
        "completion must not display tool approval policy: {row:?}"
    );
    assert!(
        !row.contains("description hint"),
        "candidate rows contain only names: {row:?}"
    );

    assert_eq!(layout.panel_area.x, state.layout.input_area.rect.x);
    assert_eq!(layout.panel_area.width, state.layout.input_area.rect.width);
    assert_eq!(layout.panel_area.bottom(), state.layout.input_area.rect.y);
    for column in layout.content_area.x..layout.content_area.right() {
        let cell = &buffer[(column, layout.row_hitboxes[0].0.y)];
        assert_eq!(cell.bg, ratatui::style::Color::Reset);
        assert!(!cell.modifier.contains(ratatui::style::Modifier::REVERSED));
    }
}

#[test]
fn skill_completion_popup_has_generic_title_and_a_skills_section_heading() {
    let (mut state, _) = skill_completion_state(&[("alpha", "first"), ("beta", "second")]);

    let buffer = render_offline(&mut state, 60, 20);
    let text = rendered_text(&buffer);
    let layout = &state.layout.inline_completion;
    let panel = layout.panel_area;

    // The frame title names the generic feature, not one candidate source.
    let title_row = (panel.x..panel.right())
        .map(|column| buffer[(column, panel.y)].symbol())
        .collect::<String>();
    assert!(title_row.contains(" Completion "), "{title_row:?}");
    assert!(!title_row.contains("Skills"), "{title_row:?}");

    // The source names itself once, above its candidates.
    let heading_row = (panel.x..panel.right())
        .map(|column| buffer[(column, panel.y + 1)].symbol())
        .collect::<String>();
    assert!(heading_row.contains("Skills"), "{heading_row:?}");
    assert_eq!(text.matches("Skills").count(), 1, "{text}");
    let heading_column = panel.x + heading_row.find("Skills").expect("heading text") as u16;
    let heading_cell = &buffer[(heading_column, panel.y + 1)];
    assert!(heading_cell
        .modifier
        .contains(ratatui::style::Modifier::BOLD));
    let candidate_cell = &buffer[(layout.row_hitboxes[0].0.x + 2, layout.row_hitboxes[0].0.y)];
    assert_ne!(
        heading_cell.fg, candidate_cell.fg,
        "the heading must not read like a candidate row"
    );

    // Candidate rows sit below the heading, never on it.
    assert_eq!(layout.row_hitboxes.len(), 2);
    assert!(layout
        .row_hitboxes
        .iter()
        .all(|(area, _)| area.y > panel.y + 1));
}

#[test]
fn skill_completion_details_are_sanitized_and_preserve_unicode() {
    let (mut state, _) = skill_completion_state(&[(
        "example-skill",
        "first\nsecond\u{1b}[31m\te\u{301}😀 trailing words",
    )]);
    let buffer = render_offline(&mut state, 61, 30);
    let row = skill_completion_row_text(&buffer, &state, 0);
    let text = rendered_text(&buffer);
    assert!(!row.contains("first"), "{row:?}");
    assert!(
        text.contains("first second\\u{1b}[31m e\u{301}😀"),
        "{text}"
    );
    assert!(!text.contains('\u{1b}') && !text.contains('\t'), "{text}");
    assert!(!text.contains('\u{fffd}'), "{text}");
}

#[test]
fn skill_completion_rows_are_names_only_and_details_follow_selection() {
    let (mut state, _) = skill_completion_state(&[
        ("alpha", "alpha description unique"),
        ("beta", "beta description unique"),
    ]);
    let buffer = render_offline(&mut state, 60, 30);
    let layout = &state.layout.inline_completion;
    assert_eq!(layout.row_hitboxes.len(), 2);
    for index in 0..2 {
        let row = skill_completion_row_text(&buffer, &state, index);
        assert!(!row.contains("description"), "{row:?}");
    }
    let text = rendered_text(&buffer);
    assert!(text.contains("alpha description unique"), "{text}");
    assert!(!text.contains("beta description unique"), "{text}");
    let description_row = text
        .lines()
        .position(|row| row.contains("alpha description unique"))
        .unwrap() as u16;
    assert!(layout
        .row_hitboxes
        .iter()
        .all(|(area, _)| area.y + 1 < description_row));
    let divider = (layout.panel_area.x + 1..layout.panel_area.right() - 1)
        .map(|column| buffer[(column, description_row - 1)].symbol())
        .collect::<String>();
    assert!(divider.starts_with("────"), "{divider:?}");
    for column in layout.panel_area.x..layout.panel_area.right() {
        assert_eq!(layout.candidate_name_at(column, description_row), None);
    }

    state.completion.as_mut().unwrap().selected_name = Some("beta".into());
    let text = rendered_text(&render_offline(&mut state, 60, 30));
    assert!(text.contains("beta description unique"), "{text}");
    assert!(!text.contains("alpha description unique"), "{text}");
}

#[test]
fn skill_completion_uses_available_height_for_two_description_rows() {
    let description = "descriptionword ".repeat(80);
    let (mut state, _) =
        skill_completion_state(&[("alpha", &description), ("beta", "beta description")]);

    let buffer = render_offline(&mut state, 60, 12);
    let layout = &state.layout.inline_completion;
    assert_eq!(layout.detail_rows.len(), 2, "{layout:?}");
    assert_eq!(layout.detail_area.height, 2);
    assert_eq!(layout.row_hitboxes.len(), 2, "{layout:?}");
    assert_eq!(layout.panel_area.y, 0, "{layout:?}");
    assert!(
        rendered_text(&buffer).contains("descriptionword"),
        "the description must remain visible: {}",
        rendered_text(&buffer)
    );
}

#[test]
fn skill_completion_long_details_wrap_to_at_most_three_rows() {
    let description = "descriptionword ".repeat(80);
    let (mut state, _) = skill_completion_state(&[("alpha", &description)]);
    let buffer = render_offline(&mut state, 42, 30);
    let text = rendered_text(&buffer);
    let rows: Vec<_> = text
        .lines()
        .filter(|row| row.contains("descriptionword"))
        .collect();
    assert_eq!(rows.len(), 3, "{text}");
    assert!(
        rows[2].contains("descriptionword descriptionword descrip…"),
        "the last row must use available columns before ellipsis: {text}"
    );
    let layout = &state.layout.inline_completion;
    for (row_index, row) in text.lines().enumerate() {
        if row.contains("descriptionword") {
            assert_eq!(
                layout.candidate_name_at(layout.panel_area.x + 1, row_index as u16),
                None
            );
        }
    }
}

#[test]
fn skill_completion_details_yield_to_candidates_on_small_screens() {
    let (mut state, _) = skill_completion_state(&[
        ("alpha", "a long description ".repeat(30).as_str()),
        ("beta", "other details"),
    ]);
    for (width, height) in [(60, 10), (30, 8), (12, 4), (5, 3)] {
        let buffer = render_offline(&mut state, width, height);
        let layout = &state.layout.inline_completion;
        for (area, name) in &layout.row_hitboxes {
            assert!(area.right() <= width && area.bottom() <= height);
            assert_eq!(
                layout.candidate_name_at(area.x, area.y),
                Some(name.as_str())
            );
        }
        assert!(!rendered_text(&buffer).contains('\u{fffd}'));
    }
}

#[test]
fn skill_completion_elides_overwide_names_and_keeps_them_selectable() {
    let long_name = "z-a-name-too-long-for-this-terminal-width";
    let (mut state, _) =
        skill_completion_state(&[("alpha", "short hint"), (long_name, "long hint")]);
    state.completion.as_mut().unwrap().selected_name = Some(long_name.to_string());
    let buffer = render_offline(&mut state, 36, 20);
    let text = rendered_text(&buffer);
    let layout = &state.layout.inline_completion;
    assert_eq!(layout.row_hitboxes.len(), 2, "{text}");
    assert_eq!(layout.row_hitboxes[1].1, long_name);
    assert!(layout.selected_row_is_usable(Some(long_name)));
    let long_row = skill_completion_row_text(&buffer, &state, 1);
    assert!(long_row.contains("z-a-name-"), "{long_row:?}");
    assert!(long_row.contains('…'), "{long_row:?}");
    assert!(!long_row.contains(long_name), "{long_row:?}");
    assert!(!text.contains("Widen for the complete name"), "{text}");
    assert!(text.contains("tab/enter accept"), "{text}");
}

#[test]
fn skill_completion_unusable_rows_have_no_stale_acceptance_hitboxes() {
    let (mut state, _) = skill_completion_state(&[("alpha", "hint")]);
    state.layout.inline_completion.row_hitboxes = vec![(
        ratatui::layout::Rect::new(0, 0, 20, 1),
        "removed-skill".to_string(),
    )];

    render_offline(&mut state, 40, 20);
    let layout = &state.layout.inline_completion;
    assert_eq!(layout.row_hitboxes.len(), 1, "{:?}", layout.row_hitboxes);
    assert!(layout.is_usable());
    assert_eq!(layout.row_hitboxes[0].1, "alpha");
    assert_eq!(layout.candidate_name_at(0, 0), None);

    let buffer = render_offline(&mut state, 12, 4);
    assert!(state.layout.inline_completion.row_hitboxes.is_empty());
    assert!(!state.layout.inline_completion.is_usable());
    assert!(!rendered_text(&buffer).contains("requires user approval"));
    let narrow = render_offline(&mut state, 24, 4);
    let narrow_text = rendered_text(&narrow);
    assert!(
        narrow_text.contains("Widen"),
        "tiny terminal should show resize guidance: {narrow_text}"
    );
    assert!(!narrow_text.contains("tab/enter accept"));
    let very_narrow = render_offline(&mut state, 12, 4);
    let tiny_text = rendered_text(&very_narrow);
    assert!(
        tiny_text.contains("Widen"),
        "tiny footer should prioritize resize guidance: {tiny_text}"
    );
    assert!(!tiny_text.contains("tab/enter"));
}

#[test]
fn skill_completion_resize_restores_scrolled_selection_and_usable_footer() {
    let (mut state, _) = skill_completion_state(&[
        ("alpha", "first"),
        ("beta", "second"),
        ("gamma", "third"),
        ("delta", "fourth"),
        ("epsilon", "fifth"),
    ]);
    state.completion.as_mut().unwrap().selected_name = Some("epsilon".into());
    render_offline(&mut state, 60, 8);
    assert!(state.layout.inline_completion.first_visible_row > 0);
    assert!(state
        .layout
        .inline_completion
        .row_hitboxes
        .iter()
        .any(|(_, name)| name == "epsilon"));

    let expanded = render_offline(&mut state, 80, 20);
    let text = rendered_text(&expanded);
    assert_eq!(state.layout.inline_completion.first_visible_row, 0);
    assert_eq!(state.layout.inline_completion.row_hitboxes.len(), 5);
    assert!(text.contains("▸ epsilon"), "{text}");
    assert!(text.contains("tab/enter accept"), "{text}");
    assert!(!text.contains("Widen for selected name"), "{text}");
}

#[test]
fn skill_completion_elided_selection_footer_advertises_acceptance() {
    let name = "a-skill-name-that-is-deliberately-longer-than-the-available-terminal-width-xxxxxxxxxxxxxxxx";
    let (mut state, _) = skill_completion_state(&[(name, "hint")]);
    let buffer = render_offline(&mut state, 80, 20);
    let text = rendered_text(&buffer);
    assert!(state.layout.inline_completion.is_usable());
    assert!(state.layout.inline_completion.row_hitboxes[0].1 == name);
    assert!(state.layout.inline_completion.row_hitboxes[0].0.width > 0);
    assert!(text.contains("tab/enter accept"), "{text}");
    assert!(!text.contains("Widen for selected name"), "{text}");
}

#[test]
fn skill_completion_wheel_scroll_remains_visible_after_redraw() {
    use crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
    use ylva::presenter::{TextareaContext, TuiEvent};
    let skills = [
        ("alpha", "first"),
        ("beta", "second"),
        ("delta", "third"),
        ("gamma", "fourth"),
    ];
    let (mut state, _) = skill_completion_state(&skills);
    render_offline(&mut state, 60, 8);
    let panel = state.layout.inline_completion.panel_area;
    assert!(state.layout.inline_completion.visible_rows < skills.len());
    let context = TextareaContext {
        text: "@".into(),
        is_empty: false,
        cursor_screen_row: 0,
        screen_row_is_last: true,
        logical_caret: Some((0, 1)),
        selection_active: false,
        marker_ranges: vec![],
    };
    ylva::presenter::update(
        &mut state,
        TuiEvent::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: panel.x + 1,
            row: panel.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
        &context,
    );
    assert_eq!(state.completion.as_ref().unwrap().first_visible_row, 1);
    render_offline(&mut state, 60, 8);
    assert_eq!(
        state.layout.inline_completion.first_visible_row, 1,
        "wheel position must survive frame feedback"
    );
    assert_eq!(
        state.completion.as_ref().unwrap().selected_name.as_deref(),
        Some("beta")
    );
    for _ in 0..8 {
        ylva::presenter::update(
            &mut state,
            TuiEvent::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: panel.x + 1,
                row: panel.y + 1,
                modifiers: KeyModifiers::NONE,
            }),
            &context,
        );
        render_offline(&mut state, 60, 8);
    }
    let layout = &state.layout.inline_completion;
    assert_eq!(layout.first_visible_row, skills.len() - layout.visible_rows);
    assert!(
        layout.selected_row_is_usable(state.completion.as_ref().unwrap().selected_name.as_deref())
    );
    for _ in 0..8 {
        ylva::presenter::update(
            &mut state,
            TuiEvent::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollUp,
                column: panel.x + 1,
                row: panel.y + 1,
                modifiers: KeyModifiers::NONE,
            }),
            &context,
        );
        render_offline(&mut state, 60, 8);
    }
    assert_eq!(state.layout.inline_completion.first_visible_row, 0);
    assert!(state
        .layout
        .inline_completion
        .selected_row_is_usable(state.completion.as_ref().unwrap().selected_name.as_deref()));
}

#[test]
fn skill_completion_selected_row_is_foreground_only_and_scrolling_stays_name_keyed() {
    let skills = [
        ("alpha", "first hint"),
        ("beta", "second hint"),
        ("gamma", "third hint"),
        ("delta", "fourth hint"),
    ];
    let (mut state, _) = skill_completion_state(&skills);
    let completion_state = state.completion.as_mut().expect("completion state");
    completion_state.selected_name = Some("delta".to_string());
    completion_state.first_visible_row = usize::MAX;

    // One more terminal row than the candidate window alone needs, so the
    // section heading leaves room for two candidates.
    let buffer = render_offline(&mut state, 60, 10);
    let layout = state.layout.inline_completion.clone();
    assert!(layout.visible_rows > 0 && layout.visible_rows < skills.len());
    assert!(layout.row_hitboxes.iter().any(|(_, name)| name == "delta"));
    assert!(layout.first_visible_row <= skills.len() - layout.visible_rows);
    let selected = layout
        .row_hitboxes
        .iter()
        .find(|(_, name)| name == "delta")
        .expect("selected hitbox");
    assert_eq!(buffer[(selected.0.x, selected.0.y)].symbol(), "▸");
    for row in layout.row_hitboxes.iter().map(|(area, _)| area.y) {
        for column in layout.content_area.x..layout.content_area.right() {
            let cell = &buffer[(column, row)];
            assert_eq!(
                cell.bg,
                ratatui::style::Color::Reset,
                "background at {column},{row}"
            );
            assert!(!cell.modifier.contains(ratatui::style::Modifier::REVERSED));
        }
    }
    assert_eq!(
        layout.candidate_name_at(selected.0.x, selected.0.y),
        Some("delta")
    );
    assert_eq!(
        layout.candidate_name_at(selected.0.x, selected.0.y + 100),
        None
    );
}
