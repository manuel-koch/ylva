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

//! Assembled inline skill-completion workflows through the real event loop.

use super::*;
use std::collections::BTreeMap;
use ylva::skills::policy::{EligibleSkill, SkillCompletionCatalog};

struct ResizableCompletionBackend {
    inner: InspectableTestBackend,
    size: Arc<std::sync::Mutex<Size>>,
}

impl ResizableCompletionBackend {
    fn sync_size(&mut self) {
        let size = *self.size.lock().expect("terminal size lock");
        self.inner.backend.resize(size.width, size.height);
    }
}

impl Backend for ResizableCompletionBackend {
    type Error = std::convert::Infallible;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.sync_size();
        self.inner.draw(content)
    }

    fn append_lines(&mut self, count: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(count)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.sync_size();
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> Result<Size, Self::Error> {
        Ok(*self.size.lock().expect("terminal size lock"))
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.sync_size();
        self.inner.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()
    }
}

struct CompletionTuiRun {
    actions: mpsc::Sender<AppAction>,
    size: Arc<std::sync::Mutex<Size>>,
    last_buffer: Arc<std::sync::Mutex<Buffer>>,
    provider: Arc<GatedProvider>,
    updates: mpsc::Sender<ylva::UiUpdate>,
    handle: tokio::task::JoinHandle<ylva::TuiState>,
}

impl CompletionTuiRun {
    fn new(width: u16, height: u16, skills: &[(&str, &str)]) -> Self {
        Self::with_profile(width, height, skills, ylva::ProfileConfig::default())
    }

    fn with_profile(
        width: u16,
        height: u16,
        skills: &[(&str, &str)],
        profile: ylva::ProfileConfig,
    ) -> Self {
        let provider = Arc::new(GatedProvider {
            request_started: tokio::sync::Semaphore::new(0),
            release_request: tokio::sync::Semaphore::new(0),
            release_response: Arc::new(tokio::sync::Semaphore::new(0)),
            requests: AtomicUsize::new(0),
        });
        let (backend, last_buffer, _) = InspectableTestBackend::new(width, height);
        let size = Arc::new(std::sync::Mutex::new(Size { width, height }));
        let mut terminal = Terminal::new(ResizableCompletionBackend {
            inner: backend,
            size: Arc::clone(&size),
        })
        .expect("test terminal");
        let (actions, action_receiver) = mpsc::channel(64);
        let engine = Arc::new(EngineImpl::new(
            Arc::clone(&provider) as Arc<dyn ylva::Provider>,
            common::test_engine_config(),
        ));
        let directory = tempfile::tempdir().expect("skill fixture directory");
        for (name, description) in skills {
            let source = directory.path().join(".ylva/skills").join(name);
            std::fs::create_dir_all(&source).expect("create skill fixture");
            std::fs::write(
                source.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: {description}\n---\nExample instructions"),
            )
            .expect("write skill fixture");
        }
        let catalog = ylva::skills::SkillCatalog::discover(None, directory.path(), None, None)
            .expect("discover skill fixtures");
        let factory = ylva::AgentFactory::new(std::collections::HashMap::from([(
            "default".to_string(),
            engine as Arc<dyn ylva::Engine>,
        )]))
        .with_skill_catalog(Arc::new(catalog), true);
        let (agent, mut agent_updates) = factory
            .create(&profile, "default", ylva::Role::Root)
            .expect("create root agent with resolved skills");
        let (updates, update_receiver) = mpsc::channel(64);
        let forwarding_updates = updates.clone();
        tokio::spawn(async move {
            while let Some(update) = agent_updates.recv().await {
                if forwarding_updates.send(update).await.is_err() {
                    break;
                }
            }
        });
        let handle = tokio::spawn(async move {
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
            size,
            last_buffer,
            provider,
            updates,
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

    async fn resize(&self, width: u16, height: u16) -> Buffer {
        *self.size.lock().expect("terminal size lock") = Size { width, height };
        self.send(AppAction::Resize { width, height }).await;
        wait_for_frame(&self.last_buffer, |buffer| {
            buffer.area.width == width && buffer.area.height == height
        })
        .await
    }

    async fn type_text(&self, text: &str) {
        for character in text.chars() {
            self.key(KeyCode::Char(character)).await;
        }
    }

    async fn wait_for_text(&self, expected: &str) -> Buffer {
        wait_for_frame(&self.last_buffer, |buffer| {
            rendered_text(buffer).contains(expected)
        })
        .await
    }

    async fn wait_for_draft(&self, expected: &str) -> Buffer {
        self.wait_for_text(expected).await
    }

    async fn wait_for_input_without_hint(&self, expected: &str) -> Buffer {
        wait_for_frame(&self.last_buffer, |buffer| {
            let text = rendered_text(buffer);
            let input_and_footer = text.lines().rev().take(4).collect::<Vec<_>>().join("\n");
            input_and_footer.contains(expected) && !text.contains("Distinct completion hint")
        })
        .await
    }

    async fn close(self) -> ylva::TuiState {
        drop(self.actions);
        tokio::time::timeout(Duration::from_secs(5), self.handle)
            .await
            .expect("TUI shutdown completed")
            .expect("TUI task joined")
    }
}

fn catalog(skills: &[(&str, &str)]) -> SkillCompletionCatalog {
    SkillCompletionCatalog::from_eligible_skills(
        skills
            .iter()
            .map(|(name, description)| {
                ((*name).to_string(), EligibleSkill::new(*name, *description))
            })
            .collect::<BTreeMap<_, _>>(),
    )
}

#[tokio::test]
async fn tab_and_enter_accept_mid_draft_without_provider_activity() {
    for key in [KeyCode::Tab, KeyCode::Enter] {
        let run = CompletionTuiRun::new(
            100,
            24,
            &[
                ("code-review", "Review code"),
                ("code-review-longer", "Longer match"),
            ],
        );
        run.type_text("Please use ").await;
        run.key(KeyCode::Char(' ')).await;
        run.type_text("now").await;
        for _ in 0..4 {
            run.key(KeyCode::Left).await;
        }
        run.type_text("@code-re").await;
        run.wait_for_text("code-review-longer").await;
        run.key(key).await;
        run.wait_for_draft("Please use skill code-review now").await;
        tokio::task::yield_now().await;
        assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
        // A character typed next must land at the insertion caret, before the original suffix.
        run.key(KeyCode::Char('!')).await;
        run.wait_for_draft("Please use skill code-review! now")
            .await;
        assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
        let state = run.close().await;
        assert!(state.inline_completion.candidates.is_empty());
    }
}

#[tokio::test]
async fn sequential_acceptances_replace_the_new_token_after_an_earlier_line_wraps() {
    for acceptance in [KeyCode::Tab, KeyCode::Enter] {
        let run = CompletionTuiRun::new(20, 24, &[("code-review", "Review code")]);
        run.type_text("prefix with a long line that wraps @code")
            .await;
        run.wait_for_text("Review code").await;
        run.key(acceptance).await;
        run.wait_for_text("skill code-review").await;

        run.send(AppAction::KeyInput(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::SHIFT,
        )))
        .await;
        run.type_text("@code").await;
        run.wait_for_text("Review code").await;
        run.key(acceptance).await;
        run.key(KeyCode::Enter).await;
        run.wait_for_request().await;

        let state = run.close().await;
        assert_eq!(
            state.input_history,
            ["prefix with a long line that wraps skill code-review\nskill code-review"],
            "{acceptance:?}"
        );
    }
}

#[tokio::test]
async fn fresh_at_opens_after_the_reported_multiline_draft_across_widths() {
    for width in [100, 80, 60, 40, 20, 12] {
        let run = CompletionTuiRun::new(width, 24, &[("zz", "Distinct completion hint")]);
        let newline = || AppAction::KeyInput(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));

        run.type_text("Add a conservative single-argument \"?\" placeholder to Bash grants, allow multiple \"?\" in a grant.")
            .await;
        run.send(newline()).await;
        run.type_text("Add checks to the grant dialog to ensure that the new placeholder(s) still match the current tool command, like it is done for the \"*\" placeholder.")
            .await;
        run.send(newline()).await;
        run.send(newline()).await;
        run.type_text("Run ").await;
        run.send(AppAction::KeyInput(KeyEvent::new(
            KeyCode::Char('@'),
            KeyModifiers::SHIFT,
        )))
        .await;

        let frame = run.wait_for_draft("Run @").await;
        assert!(
            rendered_text(&frame).contains("zz"),
            "freshly typed @ did not show completion at width {width}: {}",
            rendered_text(&frame)
        );
        run.close().await;
    }
}

#[tokio::test]
async fn fresh_at_after_pasting_the_reported_multiline_draft() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    let prefix = "Add a conservative single-argument \"?\" placeholder to Bash grants, allow multiple \"?\" in a grant.\nAdd checks to the grant dialog to ensure that the new placeholder(s) still match the current tool command, like it is done for the \"*\" placeholder.\n\nRun ";

    run.send(AppAction::Paste(prefix.to_string())).await;
    run.wait_for_draft("Run ").await;
    run.key(KeyCode::Char('@')).await;

    let frame = run.wait_for_draft("Run @").await;
    assert!(
        rendered_text(&frame).contains("Distinct completion hint"),
        "freshly typed @ did not open completion after the reported draft was pasted"
    );
    run.close().await;
}

#[tokio::test]
async fn navigating_selects_an_explicit_nonfirst_candidate() {
    for acceptance in [KeyCode::Tab, KeyCode::Enter] {
        let run = CompletionTuiRun::new(
            100,
            24,
            &[
                ("alpha-review", "First review skill"),
                ("beta-review", "Second review skill"),
            ],
        );
        run.type_text("use @review").await;
        run.wait_for_text("beta-review").await;
        run.key(KeyCode::Down).await;
        run.wait_for_text("Second review skill").await;
        run.key(acceptance).await;
        run.wait_for_draft("use skill beta-review").await;
        assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
        run.close().await;
    }
}

#[tokio::test]
async fn scrolling_then_double_click_accepts_the_visible_candidate() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let run = CompletionTuiRun::new(
        100,
        10,
        &[
            ("alpha", "first hint"),
            ("beta", "second hint"),
            ("delta", "third hint"),
            ("epsilon", "fourth hint"),
            ("gamma", "fifth hint"),
            ("zeta", "sixth hint"),
        ],
    );
    run.type_text("@").await;
    let frame = run.wait_for_text("alpha").await;
    let row = (0..frame.area.height)
        .find(|row| {
            (0..frame.area.width)
                .map(|column| frame[(column, *row)].symbol())
                .collect::<String>()
                .contains("alpha")
        })
        .expect("first candidate row");
    let mouse = |kind| {
        AppAction::MouseInput(MouseEvent {
            kind,
            column: 2,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    run.send(mouse(MouseEventKind::ScrollDown)).await;
    wait_for_frame(&run.last_buffer, |buffer| {
        let line = (0..buffer.area.width)
            .map(|column| buffer[(column, row)].symbol())
            .collect::<String>();
        line.contains("beta") && !line.contains("alpha")
    })
    .await;
    run.send(mouse(MouseEventKind::Down(MouseButton::Left)))
        .await;
    run.send(mouse(MouseEventKind::Down(MouseButton::Left)))
        .await;
    run.wait_for_draft("skill beta").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.close().await;
}

#[tokio::test]
async fn exact_name_beats_a_longer_match_for_both_acceptance_keys() {
    for key in [KeyCode::Tab, KeyCode::Enter] {
        let run = CompletionTuiRun::new(
            100,
            24,
            &[
                ("code-review", "Exact match hint"),
                ("code-review-longer", "Longer match hint"),
            ],
        );
        run.type_text("@code-review").await;
        run.wait_for_text("code-review-longer").await;
        run.key(key).await;
        run.wait_for_draft("skill code-review").await;
        assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
        run.close().await;
    }
}

#[tokio::test]
async fn escaped_terms_filter_in_any_order_and_accept_the_first_match() {
    for key in [KeyCode::Tab, KeyCode::Enter] {
        let run = CompletionTuiRun::new(
            100,
            24,
            &[
                ("foo-extra-bar", "first matching hint"),
                ("bar-other-foo", "second matching hint"),
                ("foo-only", "nonmatching hint"),
            ],
        );
        run.type_text("use ").await;
        run.type_text("@foo\\ bar").await;
        let buffer = run.wait_for_text("second matching hint").await;
        let text = rendered_text(&buffer);
        assert!(text.contains("foo-extra-bar"));
        assert!(!text.contains("first matching hint"));
        assert!(!text.contains("nonmatching hint"));
        run.key(key).await;
        run.wait_for_draft("use skill bar-other-foo").await;
        assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
        run.close().await;
    }
}

#[tokio::test]
async fn matching_completion_remains_available_while_root_is_busy() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("start work").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    run.provider.release_request.add_permits(1);
    run.wait_for_text("answer-1").await;
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_draft("skill code-review").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 1);
    let state = run.close().await;
    assert!(state.queued_steer_texts.is_empty());
}

#[tokio::test]
async fn unmatched_completion_enter_queues_the_original_busy_steer() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("start work").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    run.provider.release_request.add_permits(1);
    run.wait_for_text("answer-1").await;
    run.type_text("@unmatched").await;
    run.wait_for_input_without_hint("@unmatched").await;
    run.key(KeyCode::Enter).await;
    wait_for_frame(&run.last_buffer, |buffer| {
        rendered_text(buffer).contains("@unmatched")
    })
    .await;
    run.send(AppAction::Paste("next draft".into())).await;
    run.wait_for_draft("next draft").await;
    let state = run.close().await;
    assert_eq!(state.queued_steer_texts, ["@unmatched"]);
}

#[tokio::test]
async fn correcting_an_unmatched_query_restores_suggestions() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("@codex").await;
    wait_for_frame(&run.last_buffer, |buffer| {
        let text = rendered_text(buffer);
        text.contains("@codex") && !text.contains("Distinct completion hint")
    })
    .await;
    run.key(KeyCode::Backspace).await;
    run.wait_for_text("Distinct completion hint").await;
    run.key(KeyCode::Tab).await;
    run.wait_for_draft("skill code-review").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.close().await;
}

#[tokio::test]
async fn ordinary_text_submits_without_completion_interception() {
    for text in [
        "user@example.com",
        "package @scope/name",
        "https://example.com/@name",
        "./path/@name",
        "@nobody",
        "'@review'",
        "\"@review\"",
        "`@review`",
        "```\n@review\n```",
    ] {
        let run = CompletionTuiRun::new(100, 24, &[("review", "Distinct completion hint")]);
        run.type_text(text).await;
        let frame = run.wait_for_draft(text.lines().last().unwrap()).await;
        assert!(
            !rendered_text(&frame).contains("Distinct completion hint"),
            "{text:?}"
        );
        run.key(KeyCode::Enter).await;
        run.wait_for_request().await;
        assert_eq!(run.provider.requests.load(Ordering::SeqCst), 1, "{text:?}");
        let state = run.close().await;
        assert_eq!(
            state.input_history,
            [text],
            "submitted draft differs for {text:?}"
        );
        assert!(state.chat_entries.iter().any(|entry| matches!(entry, ChatEntry::UserMessage { text: submitted, .. } if submitted == text)), "submitted message missing for {text:?}");
    }
}

#[tokio::test]
async fn matching_handle_escape_preserves_text_and_caret() {
    let run = CompletionTuiRun::new(100, 24, &[("alex-assist", "Distinct completion hint")]);
    run.type_text("say  later").await;
    for _ in 0..6 {
        run.key(KeyCode::Left).await;
    }
    run.type_text("@alex").await;
    wait_for_frame(&run.last_buffer, |buffer| {
        let text = rendered_text(buffer);
        text.contains("say @alex later") && text.contains("Distinct completion hint")
    })
    .await;

    run.send(AppAction::Escape).await;
    run.wait_for_input_without_hint("say @alex later").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.key(KeyCode::Char('!')).await;
    run.wait_for_input_without_hint("say @alex! later").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    let state = run.close().await;
    assert_eq!(state.input_history, ["say @alex! later"]);
}

#[tokio::test]
async fn matching_handle_accepts_only_highlighted_skill_with_tab_or_enter() {
    for key in [KeyCode::Tab, KeyCode::Enter] {
        let run = CompletionTuiRun::new(
            100,
            24,
            &[
                ("alex-assist", "First handle match"),
                ("alex-review", "Second handle match"),
            ],
        );
        run.type_text("say  later").await;
        for _ in 0..6 {
            run.key(KeyCode::Left).await;
        }
        run.type_text("@alex").await;
        wait_for_frame(&run.last_buffer, |buffer| {
            let text = rendered_text(buffer);
            text.contains("say @alex later")
                && text.contains("First handle match")
                && text.contains("alex-review")
        })
        .await;
        run.key(KeyCode::Down).await;
        wait_for_frame(&run.last_buffer, |buffer| {
            let text = rendered_text(buffer);
            text.contains("Second handle match") && text.contains("alex-review")
        })
        .await;
        run.key(key).await;
        run.wait_for_draft("say skill alex-review later").await;
        assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
        run.key(KeyCode::Char('!')).await;
        run.wait_for_draft("say skill alex-review! later").await;
    }
}

#[tokio::test]
async fn approval_required_skill_completion_acceptance_does_not_approve_or_load() {
    let mut profile = ylva::ProfileConfig::default();
    profile.tools.insert(
        "load_skill".into(),
        ylva::config::ToolConfig {
            rules: Some(vec![serde_json::from_value(serde_json::json!({
                "pattern": "**",
                "verdict": "user_approval_required"
            }))
            .expect("approval-required loader rule")]),
            ..ylva::config::ToolConfig::default()
        },
    );
    let run = CompletionTuiRun::with_profile(
        100,
        24,
        &[("code-review", "Distinct completion hint")],
        profile,
    );
    run.type_text("@code").await;
    let frame = run.wait_for_text("Distinct completion hint").await;
    assert!(!rendered_text(&frame).contains("approval required"));
    run.key(KeyCode::Tab).await;
    let frame = run.wait_for_draft("skill code-review").await;
    assert!(!rendered_text(&frame).contains("Approve"));
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    let state = run.close().await;
    assert!(state.input_history.is_empty());
    assert!(state
        .chat_entries
        .iter()
        .all(|entry| !matches!(entry, ChatEntry::ToolBubble { name, .. } if name == "load_skill")));
}

impl CompletionTuiRun {
    async fn wait_for_request(&self) {
        tokio::time::timeout(
            Duration::from_secs(5),
            self.provider.request_started.acquire(),
        )
        .await
        .expect("provider request started")
        .expect("request gate open")
        .forget();
    }
}

#[tokio::test]
async fn escape_preserves_draft_and_ordinary_enter_still_submits_when_dismissed() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Review code")]);
    run.type_text("@code").await;
    run.wait_for_text("code-review").await;
    run.send(AppAction::Escape).await;
    run.wait_for_draft("@code").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 1);
    let state = run.close().await;
    assert_eq!(state.input_history, ["@code"]);
    assert!(state
        .chat_entries
        .iter()
        .any(|entry| matches!(entry, ChatEntry::UserMessage { text, .. } if text == "@code")));
}

#[tokio::test]
async fn recalled_token_stays_inert_until_a_new_at_is_typed() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.send(AppAction::Paste("@code".into())).await;
    run.wait_for_input_without_hint("@code").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    run.provider.release_request.add_permits(1);
    run.wait_for_text("answer-1").await;
    run.provider.release_response.add_permits(1);
    wait_for_frame(&run.last_buffer, |buffer| {
        let text = rendered_text(buffer);
        text.contains("answer-1") && text.contains("Idle")
    })
    .await;

    run.key(KeyCode::Up).await;
    run.wait_for_input_without_hint("@code").await;
    run.key(KeyCode::End).await;
    run.key(KeyCode::Char('-')).await;
    run.wait_for_input_without_hint("@code-").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 1);

    run.type_text(" @code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.key(KeyCode::Tab).await;
    run.wait_for_input_without_hint("@code- skill code-review")
        .await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 1);
    run.close().await;
}

#[tokio::test]
async fn dismissed_typed_query_can_be_recalled_and_resubmitted_unchanged() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.send(AppAction::Escape).await;
    run.wait_for_input_without_hint("@code").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    run.provider.release_request.add_permits(1);
    run.wait_for_text("answer-1").await;
    run.provider.release_response.add_permits(1);
    wait_for_frame(&run.last_buffer, |buffer| {
        let text = rendered_text(buffer);
        text.contains("answer-1") && text.contains("Idle")
    })
    .await;

    run.key(KeyCode::Up).await;
    run.wait_for_input_without_hint("@code").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 1);
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 2);
    let state = run.close().await;
    let submitted: Vec<&str> = state
        .chat_entries
        .iter()
        .filter_map(|entry| match entry {
            ChatEntry::UserMessage { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(submitted, ["@code", "@code"]);
}

#[tokio::test]
async fn dismissal_preserves_mid_draft_caret_and_edit_rearms() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("prefix  suffix").await;
    for _ in 0..7 {
        run.key(KeyCode::Left).await;
    }
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.send(AppAction::Escape).await;
    run.wait_for_input_without_hint("prefix @code suffix").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);

    run.key(KeyCode::Char('-')).await;
    let frame = run.wait_for_text("Distinct completion hint").await;
    assert!(rendered_text(&frame).contains("prefix @code- suffix"));
    run.key(KeyCode::Tab).await;
    run.wait_for_input_without_hint("prefix skill code-review suffix")
        .await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.close().await;
}

#[tokio::test]
async fn dismissed_completion_rearms_when_caret_moves_away_and_back() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("prefix @code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.send(AppAction::Escape).await;
    run.wait_for_input_without_hint("prefix @code").await;
    // Home moves into the prefix, outside the complete query range.
    run.key(KeyCode::Home).await;
    run.key(KeyCode::End).await;
    let frame = run.wait_for_text("Distinct completion hint").await;
    assert!(rendered_text(&frame).contains("prefix @code"));
    run.key(KeyCode::Enter).await;
    run.wait_for_input_without_hint("prefix skill code-review")
        .await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.close().await;
}

#[tokio::test]
async fn approval_update_parks_popup_and_resolution_restores_after_revalidation() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Review code")]);
    run.type_text("@code").await;
    run.wait_for_text("code-review").await;
    let tool_id = uuid::Uuid::new_v4();
    run.updates
        .send(ylva::UiUpdate::ToolPending {
            id: tool_id,
            name: "read".into(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        })
        .await
        .expect("send approval update");
    wait_for_frame(&run.last_buffer, |buffer| {
        let text = rendered_text(buffer);
        text.contains("Approve") && !text.contains("Review code")
    })
    .await;
    run.updates
        .send(ylva::UiUpdate::ToolKilled {
            id: tool_id,
            run_id: None,
        })
        .await
        .expect("send approval resolution");
    run.wait_for_text("Review code").await;
    run.key(KeyCode::Tab).await;
    run.wait_for_draft("skill code-review").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.close().await;
}

#[tokio::test]
async fn tiny_terminal_enter_only_submits_when_no_candidate_row_is_visible() {
    for (width, height) in [(4, 24), (100, 4), (12, 4)] {
        let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
        run.type_text("@code").await;
        run.wait_for_text("Distinct completion hint").await;
        let frame = run.resize(width, height).await;
        let text = rendered_text(&frame);
        assert!(!text.contains("code-review"));
        if width == 12 && height == 4 {
            assert!(
                text.contains("Widen"),
                "tiny footer should show resize guidance: {text}"
            );
        }
        run.key(KeyCode::Enter).await;
        run.wait_for_request().await;
        let state = run.close().await;
        assert_eq!(state.input_history, ["@code"], "{width}x{height}");
        assert!(state.chat_entries.iter().any(|entry| matches!(entry,
            ChatEntry::UserMessage { text, .. } if text == "@code")));
    }
}

#[tokio::test]
async fn tiny_terminal_escape_preserves_query_and_caret_after_resize() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("prefix  suffix").await;
    for _ in 0..7 {
        run.key(KeyCode::Left).await;
    }
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.resize(12, 24).await;
    run.send(AppAction::Escape).await;
    run.key(KeyCode::Char('!')).await;
    run.wait_for_text("code!").await;
    run.resize(100, 24).await;
    run.wait_for_input_without_hint("prefix @code! suffix")
        .await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    let state = run.close().await;
    assert_eq!(state.input_history, ["prefix @code! suffix"]);
}

#[tokio::test]
async fn tiny_terminal_escape_then_enter_submits_the_original_query() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.resize(12, 4).await;
    run.send(AppAction::Escape).await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    let state = run.close().await;
    assert_eq!(state.input_history, ["@code"]);
}

#[tokio::test]
async fn tiny_terminal_enter_queues_busy_steer_without_acceptance() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("start work").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_request().await;
    run.provider.release_request.add_permits(1);
    run.wait_for_text("answer-1").await;
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.resize(12, 4).await;
    run.key(KeyCode::Enter).await;
    run.send(AppAction::Paste("next draft".into())).await;
    run.wait_for_text("next").await;
    run.resize(100, 24).await;
    run.wait_for_draft("next draft").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 1);
    let state = run.close().await;
    assert_eq!(state.queued_steer_texts, ["@code"]);
}

#[tokio::test]
async fn narrow_terminal_tab_accepts_the_elided_candidate() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.resize(12, 24).await;
    run.key(KeyCode::Tab).await;
    run.key(KeyCode::Char('!')).await;
    run.resize(100, 24).await;
    run.wait_for_draft("skill code-review!").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.close().await;
}

#[tokio::test]
async fn tiny_terminal_resize_back_restores_visible_candidate_acceptance() {
    let run = CompletionTuiRun::new(100, 24, &[("code-review", "Distinct completion hint")]);
    run.type_text("@code").await;
    run.wait_for_text("Distinct completion hint").await;
    run.resize(12, 4).await;
    run.resize(100, 24).await;
    run.wait_for_text("Distinct completion hint").await;
    run.key(KeyCode::Enter).await;
    run.wait_for_draft("skill code-review").await;
    assert_eq!(run.provider.requests.load(Ordering::SeqCst), 0);
    run.close().await;
}

#[test]
fn catalog_projection_is_metadata_only_and_generation_changes() {
    let first = catalog(&[("alpha", "first\ndescription")]);
    let second = catalog(&[("alpha", "changed")]);
    assert_ne!(first.generation(), second.generation());
    assert_eq!(first.skills()["alpha"].description(), "first\ndescription");
    assert_eq!(second.skills()["alpha"].description(), "changed");
}
