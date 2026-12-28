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
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::backend::{Backend, TestBackend};
use ratatui::Terminal;
use ratatui_textarea::TextArea;

use super::effects::{execute_effects, execute_slash_effects, split_slash_effects, PendingRunIds};
use super::event_loop::report_unactivated_clone;
use super::input::{app_action_to_tui_event, configure_textarea, MouseDrag};
use super::models::{
    abort_pending_model_list, apply_model_list_result, resume_interrupted_model_list,
    start_model_list, wait_for_model_list, PendingModelList,
};
use super::timers::spinner_should_tick;
use super::title::TitleDriver;
use super::updates::{prepare_subagent_replay_effects, process_one_update};
use crate::agent::{AgentCommand, Role, UiUpdate};
use crate::agent_factory::AgentFactory;
use crate::config::ProfileConfig;
use crate::events::AppAction;
use crate::presenter::{self, TextareaContext, TuiEvent};
use crate::render;
use crate::run_outcome::RunOutcome;
use crate::session_title::TitleAttempt;
use crate::tui_reducer_state::{
    AppState, ConfirmKey, DomainEvent, Effect, SlashOverlay, TuiDisplayMetadata, TuiMode,
    UserMessageState,
};

use crate::llm::engine::{Engine, EngineConfig, EngineImpl, ModelSelection};
use crate::tui_reducer_state::{ChatEntry, ConversationView, Focus, ModelChoice, ToolCallState};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::models::compaction_switch_notice;
use super::terminal::format_terminal_title;
use crate::tui_reducer_state::InputEvent;

mod effects;
mod inline_completion;
mod input;
mod models;
mod sessions;
mod terminal;
mod updates;

fn key_event(code: KeyCode) -> crossterm::event::KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn textarea_ctx_from(textarea: &TextArea<'_>) -> TextareaContext {
    crate::tui_driver::textarea_context_for_test(textarea)
}

#[tokio::test]
async fn clarify_commands_keep_their_destination_after_the_reducer_leaves_pending_mode() {
    let (mut state, _, cmd_tx, mut cmd_rx) = setup();
    let subagent_run_id = Uuid::new_v4();
    let mut pending_run_ids = PendingRunIds::default();
    let mut mouse_drag = MouseDrag::default();
    let mut clipboard = NoopClipboard;

    for run_id in [Some(subagent_run_id), None] {
        for abort in [false, true] {
            let mut textarea = TextArea::from(["unfinished draft"]);
            configure_textarea(&mut textarea);
            let context = textarea_ctx_from(&textarea);
            let clarify_id = Uuid::new_v4();
            process_one_update(
                &mut state,
                &mut textarea,
                &cmd_tx,
                &context,
                &UiUpdate::ClarifyPending {
                    id: clarify_id,
                    question: "Which option?".to_string(),
                    context: None,
                    choices: None,
                    run_id,
                },
                &mut mouse_drag,
                &mut clipboard,
                &mut pending_run_ids,
            )
            .await;
            assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));
            assert_eq!(textarea.lines(), &["unfinished draft"]);
            if !abort {
                execute_effects(
                    &mut state,
                    &mut textarea,
                    &cmd_tx,
                    vec![Effect::SetInputText("chosen option".to_string())],
                    &mut mouse_drag,
                    &mut clipboard,
                    &mut pending_run_ids,
                )
                .await;
            }
            let context = textarea_ctx_from(&textarea);
            state.prompt_button_focus = Some(if abort {
                crate::tui_reducer_state::PromptButton::ClarifyCancel
            } else {
                crate::tui_reducer_state::PromptButton::ClarifyOk
            });
            let effects = presenter::update(
                &mut state,
                TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
                &context,
            );
            assert_eq!(state.mode, TuiMode::Pending);
            assert_eq!(
                execute_effects(
                    &mut state,
                    &mut textarea,
                    &cmd_tx,
                    effects,
                    &mut mouse_drag,
                    &mut clipboard,
                    &mut pending_run_ids,
                )
                .await,
                ActionOutcome::Continue,
            );
            let expected_command = if abort {
                AgentCommand::AbortClarify
            } else {
                AgentCommand::AnswerClarify("chosen option".to_string())
            };
            let expected_command = match run_id {
                Some(run_id) => AgentCommand::ForSubagent {
                    run_id,
                    command: Box::new(expected_command),
                },
                None => expected_command,
            };
            assert_eq!(cmd_rx.try_recv(), Ok(expected_command));
            // Answering consumes the field; cancelling leaves the draft alone.
            let expected_lines: &[&str] = if abort { &["unfinished draft"] } else { &[""] };
            assert_eq!(textarea.lines(), expected_lines);
            assert!(state.parked_slash_overlay.is_none());

            execute_effects(
                &mut state,
                &mut textarea,
                &cmd_tx,
                vec![Effect::AbortClarify { id: clarify_id }],
                &mut mouse_drag,
                &mut clipboard,
                &mut pending_run_ids,
            )
            .await;
            assert_eq!(
                cmd_rx.try_recv(),
                Ok(AgentCommand::AbortClarify),
                "resolving a clarify must consume its subagent destination"
            );
            assert!(cmd_rx.try_recv().is_err());
        }
    }
}

#[tokio::test]
async fn tui_triggers_title_generation_when_stream_done_is_drained() {
    use ratatui::backend::TestBackend;

    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = crate::store::Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "mock",
        "conversation",
        None,
    )
    .expect("store created");
    let provider = Arc::new(crate::llm::MockProvider::new(
        (0..8).map(|_| "answer ".to_string()).collect(),
        Duration::ZERO,
    ));
    let engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
        provider,
        EngineConfig {
            max_output_tokens: None,
            provider_connection: "mock".to_string(),
            model: "conversation".to_string(),
            temperature: None,
            context_length: None,
            api_base_url: None,
            api_key: None,
            reasoning: None,

            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    ));
    let factory = Arc::new(
        AgentFactory::new(HashMap::from([("default".to_string(), engine)]))
            .with_allowed_tools(&[])
            .with_store(store.clone()),
    );
    let profile = ProfileConfig::default();
    let (agent, ui_rx) = factory
        .create(&profile, "default", Role::Root)
        .expect("root agent created");
    let (action_tx, action_rx) = mpsc::channel(16);
    let (title_update_tx, title_update_rx) = mpsc::unbounded_channel();
    let title_driver = TitleDriver {
        factory: Arc::clone(&factory),
        profile,
        attempt: TitleAttempt::default(),
        title_update_tx,
    };
    let expected_title = "answer ".repeat(8).trim().to_string();
    let stopper_expected_title = expected_title.clone();
    let title_store = store.clone();
    let stopper = tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
        loop {
            if title_store.title() == stopper_expected_title {
                action_tx
                    .send(AppAction::CtrlC)
                    .await
                    .expect("first quit confirmation is delivered");
                action_tx
                    .send(AppAction::CtrlC)
                    .await
                    .expect("second quit confirmation is delivered");
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                action_tx
                    .send(AppAction::CtrlC)
                    .await
                    .expect("first timeout quit confirmation is delivered");
                action_tx
                    .send(AppAction::CtrlC)
                    .await
                    .expect("second timeout quit confirmation is delivered");
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal created");

    let result = run_tui_with_title(
        &mut terminal,
        agent,
        ui_rx,
        Some("question".to_string()),
        action_rx,
        &mut NoopClipboard,
        TuiRuntime {
            driver: Some(title_driver),
            update_rx: title_update_rx,
            display_metadata: TuiDisplayMetadata::default(),
            input_history_limit: ProfileConfig::default().input_history_limit,
            tui_config: Default::default(),
            exit_snapshot: None,
            unactivated_clones: Arc::default(),
            startup_notice: None,
            ..TuiRuntime::disabled()
        },
    )
    .await;

    assert!(result.is_ok(), "TUI should exit cleanly");
    assert!(
        stopper.await.expect("stopper task completed"),
        "title generation should complete before the TUI is stopped"
    );
    assert_eq!(store.title(), expected_title);
}

#[tokio::test]
async fn title_follows_the_active_engine_unless_a_utility_engine_is_configured() {
    use crate::agent::Message;

    fn scripted_engine(model: &str, word: &str) -> Arc<dyn Engine> {
        Arc::new(EngineImpl::new(
            Arc::new(crate::llm::MockProvider::new(
                (0..3).map(|_| format!("{word} ")).collect(),
                Duration::ZERO,
            )),
            EngineConfig {
                provider_connection: "mock".to_string(),
                model: model.to_string(),
                temperature: None,
                context_length: None,
                max_output_tokens: None,
                api_base_url: None,
                api_key: None,
                reasoning: None,
                compact_target_ratio: 0.5,
                soft_compaction_threshold: 0.7,
                hard_compaction_threshold: 0.9,
            },
        ))
    }

    async fn title_for(utility_engine: Option<&str>) -> String {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = crate::store::Store::create(
            &temp.path().join("chats"),
            temp.path(),
            Uuid::new_v4(),
            "mock",
            "active",
            None,
        )
        .expect("store created");
        store.record_message(&Message::User {
            content: "question".to_string(),
            kind: crate::agent::UserMessageKind::Explicit,
        });
        store.record_message(&Message::Assistant {
            content: "reply".to_string(),
            status: crate::agent::AssistantStatus::Complete,
            tool_calls: Vec::new(),
        });
        store.flush().await;
        let factory = Arc::new(
            AgentFactory::new(HashMap::from([
                ("active".to_string(), scripted_engine("active", "active")),
                ("default".to_string(), scripted_engine("default", "default")),
            ]))
            .with_allowed_tools(&[])
            .with_store(store.clone()),
        );
        let mut profile = ProfileConfig {
            default_engine: "active".to_string(),
            ..ProfileConfig::default()
        };
        let (agent, _ui_rx) = factory
            .create(&profile, "default", Role::Root)
            .expect("root agent created");
        // The configured default differs from the engine the agent runs on,
        // as after a `/models` switch.
        profile.default_engine = "default".to_string();
        profile.utility_engine = utility_engine.map(str::to_string);
        let (title_update_tx, mut title_update_rx) = mpsc::unbounded_channel();
        TitleDriver {
            factory,
            profile,
            attempt: TitleAttempt::default(),
            title_update_tx,
        }
        .trigger(&agent);
        tokio::time::timeout(Duration::from_secs(5), title_update_rx.recv())
            .await
            .expect("title generated")
            .expect("title update sent")
            .title
    }

    assert!(title_for(None).await.starts_with("active"));
    assert!(title_for(Some("default")).await.starts_with("default"));
}

#[tokio::test]
async fn tui_loads_prior_session_user_messages_into_input_history() {
    use ratatui::backend::TestBackend;

    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let previous_store = crate::store::Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "mock",
        "conversation",
        None,
    )
    .expect("previous store created");
    previous_store.record_message(&crate::agent::Message::User {
        content: "previous prompt".to_string(),
        kind: crate::agent::UserMessageKind::Explicit,
    });
    previous_store.record_message(&crate::agent::Message::User {
        content: "latest previous prompt".to_string(),
        kind: crate::agent::UserMessageKind::Explicit,
    });
    previous_store.flush().await;

    let current_store = crate::store::Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "mock",
        "conversation",
        None,
    )
    .expect("current store created");
    current_store.record_message(&crate::agent::Message::User {
        content: "current prompt".to_string(),
        kind: crate::agent::UserMessageKind::Explicit,
    });
    current_store.flush().await;

    let provider = Arc::new(crate::llm::MockProvider::new(Vec::new(), Duration::ZERO));
    let engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
        provider,
        EngineConfig {
            max_output_tokens: None,
            provider_connection: "mock".to_string(),
            model: "conversation".to_string(),
            temperature: None,
            context_length: None,
            api_base_url: None,
            api_key: None,
            reasoning: None,

            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    ));
    let factory = AgentFactory::new(HashMap::from([("default".to_string(), engine)]))
        .with_allowed_tools(&[])
        .with_store(current_store);
    let (agent, ui_rx) = factory
        .create(&ProfileConfig::default(), "default", Role::Root)
        .expect("root agent created");
    let (action_tx, action_rx) = mpsc::channel(1);
    drop(action_tx);
    let (_title_update_tx, title_update_rx) = mpsc::unbounded_channel();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal created");

    let tui_state = run_tui_with_title(
        &mut terminal,
        agent,
        ui_rx,
        None,
        action_rx,
        &mut NoopClipboard,
        TuiRuntime {
            driver: None,
            update_rx: title_update_rx,
            display_metadata: TuiDisplayMetadata::default(),
            input_history_limit: 1,
            tui_config: Default::default(),
            exit_snapshot: None,
            unactivated_clones: Arc::default(),
            startup_notice: None,
            ..TuiRuntime::disabled()
        },
    )
    .await
    .map(|(tui_state, _outcome)| tui_state)
    .expect("TUI exits cleanly");

    assert_eq!(
        tui_state.input_history,
        vec![
            "latest previous prompt".to_string(),
            "current prompt".to_string()
        ]
    );
}

#[tokio::test]
async fn startup_notice_is_shown_once_in_the_conversation() {
    use ratatui::backend::TestBackend;

    let provider = Arc::new(crate::llm::MockProvider::new(Vec::new(), Duration::ZERO));
    let engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
        provider,
        EngineConfig {
            provider_connection: "mock".to_string(),
            model: "conversation".to_string(),
            temperature: None,
            context_length: None,
            api_base_url: None,
            api_key: None,
            reasoning: None,
            max_output_tokens: None,
            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    ));
    let factory =
        AgentFactory::new(HashMap::from([("default".to_string(), engine)])).with_allowed_tools(&[]);
    let (agent, ui_rx) = factory
        .create(&ProfileConfig::default(), "default", Role::Root)
        .expect("root agent created");
    let (action_tx, action_rx) = mpsc::channel(1);
    drop(action_tx);
    let (_title_update_tx, title_update_rx) = mpsc::unbounded_channel();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal created");

    let (tui_state, _outcome) = run_tui_with_title(
        &mut terminal,
        agent,
        ui_rx,
        None,
        action_rx,
        &mut NoopClipboard,
        TuiRuntime {
            startup_notice: Some("Configuration warnings:\n- unknown key".to_string()),
            update_rx: title_update_rx,
            ..TuiRuntime::disabled()
        },
    )
    .await
    .expect("TUI exits cleanly");

    let notices: Vec<&str> = tui_state
        .chat_entries
        .iter()
        .filter_map(|entry| match entry {
            ChatEntry::Notice { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(notices, vec!["Configuration warnings:\n- unknown key"]);
}

// ── terminal-size diagnostics log ────────────────────────────────────────

/// The `terminal size` log lines captured from a TUI run's captured log.
fn size_log_lines(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|line| line.contains("terminal size"))
        .collect()
}

/// Width/height pair the test backend reports, shareable with the test task
/// so it can resize the terminal while the event loop owns it.
#[derive(Clone)]
struct SharedTerminalSize {
    width: Arc<std::sync::atomic::AtomicU16>,
    height: Arc<std::sync::atomic::AtomicU16>,
}

impl SharedTerminalSize {
    fn new(width: u16, height: u16) -> Self {
        use std::sync::atomic::AtomicU16;
        Self {
            width: Arc::new(AtomicU16::new(width)),
            height: Arc::new(AtomicU16::new(height)),
        }
    }

    fn set(&self, width: u16, height: u16) {
        use std::sync::atomic::Ordering::Relaxed;
        self.width.store(width, Relaxed);
        self.height.store(height, Relaxed);
    }
}

/// A [`TestBackend`] wrapper whose `size()` answers from
/// [`SharedTerminalSize`] while `draw` goes to a plain backend buffer that
/// is always large enough for every size the test reports. Tests resize
/// `size` the way the OS resizes a real terminal; ratatui's own autoresize
/// then mirrors the change into the terminal's buffers.
struct ResizeableTestBackend {
    backend: TestBackend,
    runtime_size: SharedTerminalSize,
    frame_drawn: mpsc::UnboundedSender<(u16, u16)>,
}

impl ResizeableTestBackend {
    /// `initial` is the size the run starts with; `capacity` must cover the
    /// largest size the test ever reports.
    fn new(
        initial: (u16, u16),
        capacity: (u16, u16),
    ) -> (
        Self,
        SharedTerminalSize,
        mpsc::UnboundedReceiver<(u16, u16)>,
    ) {
        let runtime_size = SharedTerminalSize::new(initial.0, initial.1);
        let (frame_drawn, frames) = mpsc::unbounded_channel();
        (
            Self {
                backend: TestBackend::new(capacity.0, capacity.1),
                runtime_size: runtime_size.clone(),
                frame_drawn,
            },
            runtime_size,
            frames,
        )
    }
}

impl Backend for ResizeableTestBackend {
    type Error = std::convert::Infallible;

    fn draw<'a, I>(&mut self, cells: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.backend.draw(cells)
    }

    fn append_lines(&mut self, count: u16) -> Result<(), Self::Error> {
        self.backend.append_lines(count)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.backend.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.backend.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<ratatui::layout::Position, Self::Error> {
        self.backend.get_cursor_position()
    }

    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        position: P,
    ) -> Result<(), Self::Error> {
        self.backend.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.backend.clear()
    }

    fn clear_region(&mut self, clear_type: ratatui::backend::ClearType) -> Result<(), Self::Error> {
        self.backend.clear_region(clear_type)
    }

    fn size(&self) -> Result<ratatui::layout::Size, Self::Error> {
        use std::sync::atomic::Ordering::Relaxed;
        Ok(ratatui::layout::Size {
            width: self.runtime_size.width.load(Relaxed),
            height: self.runtime_size.height.load(Relaxed),
        })
    }

    fn window_size(&mut self) -> Result<ratatui::backend::WindowSize, Self::Error> {
        self.backend.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.backend.flush()?;
        let size = self.size()?;
        let _ = self.frame_drawn.send((size.width, size.height));
        Ok(())
    }
}

/// Engine plus wiring shared by the terminal-size diagnostics tests.
fn size_test_harness() -> (
    AgentLoop,
    mpsc::Receiver<UiUpdate>,
    mpsc::Sender<AppAction>,
    mpsc::Receiver<AppAction>,
) {
    let provider = Arc::new(crate::llm::MockProvider::new(Vec::new(), Duration::ZERO));
    let engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
        provider,
        EngineConfig {
            provider_connection: "mock".to_string(),
            model: "conversation".to_string(),
            temperature: None,
            context_length: None,
            api_base_url: None,
            api_key: None,
            reasoning: None,
            max_output_tokens: None,
            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    ));
    let factory =
        AgentFactory::new(HashMap::from([("default".to_string(), engine)])).with_allowed_tools(&[]);
    let (agent, ui_rx) = factory
        .create(&ProfileConfig::default(), "default", Role::Root)
        .expect("root agent created");
    let (action_tx, action_rx) = mpsc::channel(4);
    (agent, ui_rx, action_tx, action_rx)
}

#[test]
fn tui_logs_terminal_size_at_startup_and_once_per_size_change() {
    let log = crate::test_support::capture_logs(async {
        let (agent, ui_rx, action_tx, action_rx) = size_test_harness();
        let (backend, shared_size, mut frames) = ResizeableTestBackend::new((80, 24), (120, 40));
        let runner = tokio::spawn(async move {
            let (_title_update_tx, title_update_rx) = mpsc::unbounded_channel();
            let mut terminal = Terminal::new(backend).expect("test terminal created");
            run_tui_with_title(
                &mut terminal,
                agent,
                ui_rx,
                None,
                action_rx,
                &mut NoopClipboard,
                TuiRuntime {
                    driver: None,
                    update_rx: title_update_rx,
                    ..TuiRuntime::disabled()
                },
            )
            .await
            .expect("TUI exits cleanly");
        });

        // Let the startup frame and its log happen, then resize the
        // "terminal" like the OS would and deliver the matching action,
        // followed by a same-size repeat: only the changed size may add a
        // line.
        tokio::time::timeout(Duration::from_secs(5), async {
            while frames.recv().await.expect("TUI remains running") != (80, 24) {}
        })
        .await
        .expect("startup frame drawn");
        shared_size.set(120, 40);
        action_tx
            .send(AppAction::Resize {
                width: 120,
                height: 40,
            })
            .await
            .expect("resize command is delivered");
        tokio::time::timeout(Duration::from_secs(5), async {
            while frames.recv().await.expect("TUI remains running") != (120, 40) {}
        })
        .await
        .expect("resized frame drawn");
        action_tx
            .send(AppAction::Resize {
                width: 120,
                height: 40,
            })
            .await
            .expect("repeat resize command is delivered");
        drop(action_tx);
        tokio::time::timeout(Duration::from_secs(5), runner)
            .await
            .expect("TUI exits after actions close")
            .expect("TUI run task joined");
    });
    let size_lines = size_log_lines(&log);
    assert_eq!(
        size_lines.len(),
        2,
        "one startup line plus one for the size change, none for the repeat: {log}"
    );
    assert!(
        size_lines[0].contains("width=80") && size_lines[0].contains("height=24"),
        "startup size matches the backend: {log}"
    );
    assert!(
        size_lines[1].contains("width=120") && size_lines[1].contains("height=40"),
        "resize logs the new size once: {log}"
    );
}

#[test]
fn tui_logs_terminal_size_exactly_once_without_a_resize() {
    let log = crate::test_support::capture_logs(async {
        let (agent, ui_rx, action_tx, action_rx) = size_test_harness();
        drop(action_tx);
        let (backend, _shared_size, _frames) = ResizeableTestBackend::new((80, 24), (80, 24));
        let mut terminal = Terminal::new(backend).expect("test terminal created");
        tokio::time::timeout(
            Duration::from_secs(5),
            run_tui_with_title(
                &mut terminal,
                agent,
                ui_rx,
                None,
                action_rx,
                &mut NoopClipboard,
                TuiRuntime::disabled(),
            ),
        )
        .await
        .expect("TUI exits after actions close")
        .expect("TUI exits cleanly");
    });
    let size_lines = size_log_lines(&log);
    assert_eq!(
        size_lines.len(),
        1,
        "exactly the startup line is logged when no resize happens: {log}"
    );
    assert!(
        size_lines[0].contains("width=80") && size_lines[0].contains("height=24"),
        "startup size matches the backend: {log}"
    );
}

fn setup() -> (
    AppState,
    TextArea<'static>,
    mpsc::Sender<AgentCommand>,
    mpsc::Receiver<AgentCommand>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel(16);
    let mut textarea = TextArea::default();
    configure_textarea(&mut textarea);
    (AppState::new(), textarea, cmd_tx, cmd_rx)
}

// ── slash commands ────────────────────────────────────────────────────

/// Engine double whose model list and switch outcome are scripted, so the
/// `/models` flow can be exercised without a provider.
struct StubEngine {
    models: Vec<crate::llm::ModelInfo>,
    switched_to: std::sync::Mutex<Vec<String>>,
    config: std::sync::Mutex<EngineConfig>,
    named_engines: Vec<(String, EngineConfig)>,
    favorite_models: Vec<(String, Vec<String>)>,
    model_policy: Option<crate::config::ModelPolicy>,
}

impl StubEngine {
    fn with_models(model_ids: &[&str], active_model: &str) -> Arc<StubEngine> {
        Arc::new(StubEngine {
            models: model_ids
                .iter()
                .map(|id| crate::llm::ModelInfo {
                    pricing: None,
                    score: None,
                    id: (*id).to_string(),
                    context_length: None,
                    max_output_tokens: None,
                    reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                    reasoning_efforts: None,
                    reasoning_default: None,
                    input_modalities: None,
                })
                .collect(),
            switched_to: std::sync::Mutex::new(Vec::new()),
            config: std::sync::Mutex::new(EngineConfig {
                provider_connection: "stub".to_string(),
                model: active_model.to_string(),
                temperature: None,
                context_length: None,
                max_output_tokens: None,
                api_base_url: None,
                api_key: None,
                reasoning: None,

                compact_target_ratio: 0.5,
                soft_compaction_threshold: 0.7,
                hard_compaction_threshold: 0.9,
            }),
            named_engines: Vec::new(),
            favorite_models: Vec::new(),
            model_policy: None,
        })
    }

    /// Like [`Self::with_models`], but also configures one named-engine
    /// shortcut whose model advertises `reasoning_efforts` and is seeded
    /// with `engine_reasoning` — reproducing a profile's
    /// `[engines.<name>]` table for `/models` shortcut tests. The
    /// catalog's advertised `context_length` (`catalog_context_length`)
    /// is set to a different value than `engine_context_length` so
    /// tests can tell which one the shortcut actually displays.
    #[allow(clippy::too_many_arguments)]
    fn with_named_engine(
        model_ids: &[&str],
        active_model: &str,
        engine_name: &str,
        engine_model: &str,
        reasoning_efforts: &[&str],
        engine_reasoning: Option<&str>,
        engine_context_length: Option<usize>,
        catalog_context_length: Option<usize>,
    ) -> Arc<StubEngine> {
        Arc::new(StubEngine {
            models: model_ids
                .iter()
                .map(|id| crate::llm::ModelInfo {
                    pricing: None,
                    score: None,
                    id: (*id).to_string(),
                    max_output_tokens: None,
                    context_length: if *id == engine_model {
                        catalog_context_length
                    } else {
                        None
                    },
                    reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                    reasoning_efforts: if *id == engine_model {
                        Some(
                            reasoning_efforts
                                .iter()
                                .map(|effort| effort.to_string())
                                .collect(),
                        )
                    } else {
                        None
                    },
                    reasoning_default: None,
                    input_modalities: None,
                })
                .collect(),
            switched_to: std::sync::Mutex::new(Vec::new()),
            config: std::sync::Mutex::new(EngineConfig {
                provider_connection: "stub".to_string(),
                model: active_model.to_string(),
                temperature: None,
                context_length: None,
                max_output_tokens: None,
                api_base_url: None,
                api_key: None,
                reasoning: None,

                compact_target_ratio: 0.5,
                soft_compaction_threshold: 0.7,
                hard_compaction_threshold: 0.9,
            }),
            named_engines: vec![(
                engine_name.to_string(),
                EngineConfig {
                    provider_connection: "stub".to_string(),
                    model: engine_model.to_string(),
                    temperature: None,
                    context_length: engine_context_length,
                    max_output_tokens: None,
                    api_base_url: None,
                    api_key: None,
                    reasoning: engine_reasoning.map(str::to_string),

                    compact_target_ratio: 0.5,
                    soft_compaction_threshold: 0.7,
                    hard_compaction_threshold: 0.9,
                },
            )],
            favorite_models: Vec::new(),
            model_policy: None,
        })
    }
}

impl Engine for StubEngine {
    fn chat<'a>(
        &'a self,
        _messages: Vec<crate::agent::Message>,
        _tools: Vec<crate::llm::ToolSchema>,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<mpsc::Receiver<crate::agent::StreamEvent>>>
    {
        Box::pin(async { anyhow::bail!("the stub engine does not stream") })
    }

    fn config(&self) -> EngineConfig {
        self.config.lock().expect("stub config lock").clone()
    }

    fn list_models(
        &self,
    ) -> futures::future::BoxFuture<'_, anyhow::Result<Vec<crate::llm::ModelInfo>>> {
        let models = self.models.clone();
        Box::pin(async move { Ok(models) })
    }

    fn switch_model(&self, model: &str) -> anyhow::Result<()> {
        self.switched_to
            .lock()
            .expect("stub switch lock")
            .push(model.to_string());
        self.config.lock().expect("stub config lock").model = model.to_string();
        Ok(())
    }

    fn named_engines(&self) -> Vec<(String, EngineConfig)> {
        self.named_engines.clone()
    }

    fn favorite_models(&self) -> Vec<(String, Vec<String>)> {
        self.favorite_models.clone()
    }

    fn ensure_model_allowed(&self, model_id: &str) -> anyhow::Result<()> {
        match &self.model_policy {
            Some(policy) => policy.ensure_allowed("stub", model_id),
            None => Ok(()),
        }
    }

    fn ensure_provider_model_allowed(
        &self,
        provider_connection: &str,
        model_id: &str,
    ) -> anyhow::Result<()> {
        if provider_connection != "stub" {
            anyhow::bail!("unknown provider connection '{provider_connection}'");
        }
        self.ensure_model_allowed(model_id)
    }
}

fn submit(state: &mut AppState, textarea: &mut TextArea<'static>, text: &str) -> Vec<Effect> {
    *textarea = TextArea::from(vec![text.to_string()]);
    configure_textarea(textarea);
    let ctx = textarea_ctx_from(textarea);
    presenter::update(
        state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &ctx,
    )
}

#[test]
fn spinner_ticks_while_root_is_idle_but_a_spawned_subagent_is_still_running() {
    // Regression: the root loop's own `TuiMode` can settle to `Idle` while
    // a spawned subagent's `spawn_subagent` tool bubble stays `Running` —
    // the spinner must keep advancing (driving both the footer and the
    // subagent-view header bubble's spinner glyph) rather than freezing.
    let mut state = AppState::new();
    state.mode = TuiMode::Idle;
    state
        .chat_entries
        .push(crate::tui_reducer_state::ChatEntry::ToolBubble {
            id: Uuid::new_v4(),
            name: "spawn_subagent".to_string(),
            state: Box::new(crate::tui_reducer_state::ToolCallState::Running {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
                progress_arguments: vec![],
            }),
            collapsed: true,
        });
    assert!(spinner_should_tick(&state));
}

#[test]
fn spinner_does_not_tick_while_truly_idle() {
    let state = AppState::new();
    assert!(!spinner_should_tick(&state));
}

#[test]
fn spinner_does_not_tick_during_double_press_abort() {
    let mut state = AppState::new();
    state.mode = TuiMode::DoublePressAbort {
        pressed_at: Instant::now(),
        return_to: Box::new(TuiMode::Streaming),
        armed_by: ConfirmKey::CtrlC,
    };
    assert!(!spinner_should_tick(&state));
}

#[test]
fn spinner_keeps_ticking_while_the_spawned_subagent_itself_is_paused_for_approval() {
    // The subagent's own inner tool-approval pause sets `Focus::ToolApproval`
    // but does not touch the root `spawn_subagent` bubble's `Running`
    // state or the root's `TuiMode` — the spinner must not stall just
    // because *something* is paused.
    let mut state = AppState::new();
    state.mode = TuiMode::Idle;
    state
        .chat_entries
        .push(crate::tui_reducer_state::ChatEntry::ToolBubble {
            id: Uuid::new_v4(),
            name: "spawn_subagent".to_string(),
            state: Box::new(crate::tui_reducer_state::ToolCallState::Running {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
                progress_arguments: vec![],
            }),
            collapsed: true,
        });
    state.focus = crate::tui_reducer_state::Focus::ToolApproval {
        tool_id: Uuid::new_v4(),
        tool_name: "bash".to_string(),
    };
    assert!(spinner_should_tick(&state));
}
