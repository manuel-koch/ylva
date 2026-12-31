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

//! Driver tests for inline skill-completion snapshots and reconciliation.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::Terminal;
use ratatui_textarea::{CursorMove, TextArea};

use crate::presenter::{TextareaContext, TuiEvent};
use crate::skills::policy::{EligibleSkill, SkillCompletionCatalog};
use crate::tui_reducer_state::{
    AppState, CompletionVisibility, DraftSnapshot, Effect, InlineCompletionLayout, InputEvent,
    LogicalDraftPosition, QueryOrigin, TuiMode,
};

use super::super::effects::{execute_effects, PendingRunIds};
use super::super::inline_completion::{
    classify_mutation, key_introduced_fresh_at, reconcile_completion, replace_validated_span,
    LogicalDraftSnapshot, MutationProvenance,
};
use super::super::input::MouseDrag;
use super::super::updates::process_one_update;
use super::super::{ActionOutcome, NoopClipboard};
use crate::agent::{AgentCommand, UiUpdate};
use tokio::sync::mpsc;

fn catalog(names: &[&str]) -> SkillCompletionCatalog {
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

fn textarea_at(text: &str, row: usize, column: usize) -> TextArea<'static> {
    let mut textarea = TextArea::from(text.split('\n').collect::<Vec<_>>());
    super::super::input::configure_textarea(&mut textarea);
    textarea.move_cursor(CursorMove::Jump(
        u16::try_from(row).expect("test row fits u16"),
        u16::try_from(column).expect("test column fits u16"),
    ));
    textarea
}

fn usable_geometry() -> InlineCompletionLayout {
    InlineCompletionLayout {
        panel_area: Rect::new(0, 0, 40, 4),
        content_area: Rect::new(1, 1, 38, 2),
        row_hitboxes: vec![(Rect::new(1, 1, 38, 1), "code-review".to_string())],
        first_visible_row: 0,
        visible_rows: 1,
        ..Default::default()
    }
}

fn snapshot(lines: &[&str]) -> LogicalDraftSnapshot {
    let mut textarea = TextArea::from(lines.to_vec());
    textarea.move_cursor(CursorMove::Bottom);
    textarea.move_cursor(CursorMove::End);
    LogicalDraftSnapshot::capture(&textarea)
}

fn type_key(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    catalog: &SkillCompletionCatalog,
    key: KeyEvent,
) {
    let before = LogicalDraftSnapshot::capture(textarea);
    textarea.input(key);
    reconcile_completion(
        state,
        textarea,
        catalog,
        &before,
        MutationProvenance::TypedKey,
        Some(key),
    );
}

fn completion_context(state: &AppState, textarea: &TextArea<'_>) -> TextareaContext {
    super::super::input::completion_textarea_context(state, textarea)
}

fn press_key(state: &mut AppState, textarea: &TextArea<'_>, key: KeyEvent) -> Vec<Effect> {
    crate::presenter::update(
        state,
        TuiEvent::Input(InputEvent::KeyInput(key)),
        &completion_context(state, textarea),
    )
}

async fn apply_effects(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    effects: Vec<Effect>,
) -> ActionOutcome {
    execute_effects(
        state,
        textarea,
        command_tx,
        effects,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await
}

#[derive(Default)]
struct RecordingClipboard {
    writes: Vec<String>,
}

impl crate::tui_driver::ClipboardSink for RecordingClipboard {
    fn write_text(&mut self, text: String) -> crate::tui_driver::ClipboardOutcome {
        self.writes.push(text);
        crate::tui_driver::ClipboardOutcome::CopiedToSystemClipboard
    }
}

async fn apply_effects_with_clipboard(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    effects: Vec<Effect>,
    clipboard: &mut RecordingClipboard,
) -> ActionOutcome {
    execute_effects(
        state,
        textarea,
        command_tx,
        effects,
        &mut MouseDrag::default(),
        clipboard,
        &mut PendingRunIds::default(),
    )
    .await
}

async fn type_key_through_driver(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    key: KeyEvent,
) -> Vec<Effect> {
    let context = completion_context(state, textarea);
    let effects =
        crate::presenter::update(state, TuiEvent::Input(InputEvent::KeyInput(key)), &context);
    apply_effects(state, textarea, command_tx, effects.clone()).await;
    effects
}

async fn type_text_through_driver(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    text: &str,
) {
    for character in text.chars() {
        type_key_through_driver(
            state,
            textarea,
            command_tx,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        )
        .await;
    }
}

fn draw_frame(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    terminal: &mut Terminal<TestBackend>,
) {
    let registry = crate::ToolRegistry::default();
    terminal
        .draw(|frame| {
            crate::render::render(frame, state, textarea, None, None, &registry);
        })
        .expect("draw completion test frame");
}

fn rendered_reversed_cells(buffer: &Buffer) -> Vec<(u16, u16)> {
    let width = buffer.area.width;
    buffer
        .content()
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.modifier.contains(Modifier::REVERSED))
        .map(|(index, _)| {
            (
                u16::try_from(index % usize::from(width)).expect("buffer column fits u16"),
                u16::try_from(index / usize::from(width)).expect("buffer row fits u16"),
            )
        })
        .collect()
}

fn assert_only_replacement_effect(effects: &[Effect], selected_name: &str) {
    assert_eq!(effects.len(), 1, "unexpected effects: {effects:?}");
    let Effect::ReplaceInlineCompletionSpan(contract) = &effects[0] else {
        panic!("expected only completion replacement, got {effects:?}");
    };
    assert_eq!(contract.candidate_name, selected_name);
    assert_eq!(contract.replacement, format!("skill {selected_name}"));
}

fn assert_no_agent_or_transcript_side_effects(
    state: &AppState,
    command_rx: &mut mpsc::Receiver<AgentCommand>,
    clipboard: &RecordingClipboard,
    chat_entry_count: usize,
    input_history: &[String],
) {
    assert!(
        command_rx.try_recv().is_err(),
        "acceptance emitted an agent command"
    );
    assert!(
        clipboard.writes.is_empty(),
        "acceptance wrote the clipboard"
    );
    assert_eq!(state.chat_entries.len(), chat_entry_count);
    assert_eq!(state.input_history, input_history);
    assert!(state.queued_steer_texts.is_empty());
    assert!(state.queued_agent_messages.is_empty());
    assert_eq!(state.mode, TuiMode::Idle);
    assert!(state.grant_dialog.is_none());
    assert!(state.pending_tool_approval().is_none());
}

fn assert_rendered_caret(
    state: &AppState,
    terminal: &Terminal<TestBackend>,
    expected_position: (u16, u16),
    expected_cell: &str,
) {
    let input_area = state.layout.input_area.rect;
    let buffer = terminal.backend().buffer();
    let caret_cells = rendered_reversed_cells(buffer)
        .into_iter()
        .filter(|(column, row)| input_area.contains((*column, *row).into()))
        .collect::<Vec<_>>();
    assert_eq!(caret_cells, vec![expected_position]);
    assert_eq!(buffer[expected_position].symbol(), expected_cell);
}

fn acceptance_contract(
    state: &AppState,
    textarea: &TextArea<'_>,
    catalog: &SkillCompletionCatalog,
) -> crate::tui_reducer_state::DraftPreservationContract {
    let cursor = textarea.cursor();
    let draft = DraftSnapshot {
        lines: textarea.lines().to_vec(),
        caret: LogicalDraftPosition {
            row: cursor.0,
            column: cursor.1,
        },
        marker_ranges: Vec::new(),
        selection_active: false,
    };
    state
        .completion
        .as_ref()
        .and_then(|completion_state| {
            completion_state.acceptance(&draft, catalog, state.completion_revision, true)
        })
        .expect("valid completion acceptance")
}

#[tokio::test]
async fn fresh_typing_creates_and_recomputes_only_the_active_completion_state() {
    let catalog = catalog(&["code-review", "code-review-longer", "review-helpers"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, mut command_rx) = mpsc::channel(16);

    assert!(state.completion.is_none());
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code").await;
    let completion_state = state
        .completion
        .as_ref()
        .expect("fresh typed completion state");
    assert_eq!(completion_state.query.origin, QueryOrigin::FreshTypedAt);
    assert_eq!(completion_state.query.raw, "@code");
    assert_eq!(completion_state.query.terms, ["code"]);
    assert_eq!(
        completion_state.query.range.start,
        LogicalDraftPosition { row: 0, column: 0 }
    );
    assert_eq!(
        completion_state.query.range.end,
        LogicalDraftPosition { row: 0, column: 5 }
    );
    assert_eq!(
        completion_state.selected_name.as_deref(),
        Some("code-review")
    );
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);
    let first_state_id = completion_state.query.state_id;
    let first_revision = completion_state.query.draft_revision;

    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE),
    )
    .await;
    let completion_state = state
        .completion
        .as_ref()
        .expect("recomputed completion state");
    assert_eq!(completion_state.query.state_id, first_state_id);
    assert!(completion_state.query.draft_revision > first_revision);
    assert_eq!(completion_state.query.raw, "@code-");
    assert_eq!(completion_state.query.terms, ["code-"]);
    assert_eq!(
        completion_state.query.range.end,
        LogicalDraftPosition { row: 0, column: 6 }
    );
    assert_eq!(
        completion_state.selected_name.as_deref(),
        Some("code-review")
    );

    type_text_through_driver(&mut state, &mut textarea, &command_tx, "review").await;
    let completion_state = state
        .completion
        .as_ref()
        .expect("exact-name completion state");
    assert_eq!(completion_state.query.raw, "@code-review");
    assert_eq!(completion_state.query.terms, ["code-review"]);
    assert_eq!(
        completion_state
            .candidates
            .iter()
            .map(|candidate| candidate.name.as_str())
            .collect::<Vec<_>>(),
        ["code-review", "code-review-longer"]
    );
    assert_eq!(
        completion_state.selected_name.as_deref(),
        Some("code-review")
    );
    assert!(command_rx.try_recv().is_err());
    assert_eq!(textarea.lines().join("\n"), "@code-review");
}

#[tokio::test]
async fn a_typed_escaped_space_reopens_the_same_query_without_capturing_invalid_enter() {
    let catalog = catalog(&["bar-other-foo", "foo-only"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog;
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, mut command_rx) = mpsc::channel(16);
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "@foo\\").await;
    let context = completion_context(&state, &textarea);
    let effects = crate::presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        ))),
        &context,
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::SubmitPrompt { .. })));
    type_text_through_driver(&mut state, &mut textarea, &command_tx, " bar").await;
    let completion_state = state.completion.as_ref().expect("escaped query restored");
    assert_eq!(completion_state.query.raw, "@foo\\ bar");
    assert_eq!(
        completion_state.selected_name.as_deref(),
        Some("bar-other-foo")
    );
    assert!(command_rx.try_recv().is_err());
}

async fn assert_invalid_query_enter_submits_ordinary_text(
    candidate: &str,
    valid_query: &str,
    invalid_suffix: &str,
) {
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog(&[candidate]);
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, mut command_rx) = mpsc::channel(16);
    let terminal_width = u16::try_from(candidate.chars().count() + 20)
        .unwrap()
        .max(100);
    let mut terminal = Terminal::new(TestBackend::new(terminal_width, 24)).expect("test terminal");

    type_text_through_driver(&mut state, &mut textarea, &command_tx, valid_query).await;
    draw_frame(&mut state, &mut textarea, &mut terminal);
    assert!(
        state
            .layout
            .inline_completion
            .selected_row_is_usable(Some(candidate)),
        "valid boundary should have an actionable completion: {valid_query:?}"
    );

    type_text_through_driver(&mut state, &mut textarea, &command_tx, invalid_suffix).await;
    let expected = format!("{valid_query}{invalid_suffix}");
    assert_eq!(textarea.lines().join("\n"), expected);
    assert_eq!(textarea.cursor(), (0, expected.chars().count()));
    draw_frame(&mut state, &mut textarea, &mut terminal);
    assert!(
        !state
            .layout
            .inline_completion
            .selected_row_is_usable(Some(candidate)),
        "invalid query must not retain an actionable completion: {expected:?}"
    );

    let effects = press_key(
        &mut state,
        &textarea,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    assert_eq!(
        effects,
        vec![Effect::SubmitPrompt { steer: false }, Effect::ClearTextarea]
    );
    assert_eq!(textarea.lines().join("\n"), expected);
    assert_eq!(textarea.cursor(), (0, expected.chars().count()));
    apply_effects(&mut state, &mut textarea, &command_tx, effects).await;
    assert_eq!(command_rx.try_recv(), Ok(AgentCommand::Prompt(expected)));
    assert!(command_rx.try_recv().is_err());
}

#[tokio::test]
async fn invalid_escape_queries_submit_through_the_real_enter_path() {
    assert_invalid_query_enter_submits_ordinary_text("foo-bar", "@foo", "\\").await;
    assert_invalid_query_enter_submits_ordinary_text("foo-bar", "@foo", "\\q").await;
}

#[tokio::test]
async fn overlong_query_submits_after_the_inclusive_scalar_boundary() {
    let candidate = "a".repeat(255);
    let valid_query = format!("@{candidate}");
    assert_eq!(valid_query.chars().count(), 256);
    assert_invalid_query_enter_submits_ordinary_text(&candidate, &valid_query, "a").await;
}

#[tokio::test]
async fn excessive_decoded_terms_submit_after_the_inclusive_term_boundary() {
    let valid_query = format!("@{}\\ ", vec!["foo"; 16].join("\\ "));
    assert_invalid_query_enter_submits_ordinary_text("foo-bar", &valid_query, "f").await;
}

#[tokio::test]
async fn correcting_a_fresh_unmatched_query_reopens_completion() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog;
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(8);
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "@codex").await;
    assert_eq!(textarea.lines().join("\n"), "@codex");
    let effects = press_key(
        &mut state,
        &textarea,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::SubmitPrompt { .. })));
    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
    )
    .await;
    let completion_state = state
        .completion
        .as_ref()
        .expect("corrected fresh query remains eligible");
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);
    assert_eq!(
        completion_state.selected_name.as_deref(),
        Some("code-review")
    );
}

#[tokio::test]
async fn unchanged_pending_escape_remains_hidden_across_updates() {
    let catalog = catalog(&["foo-bar"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(8);
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "@foo\\").await;
    assert_eq!(
        state.completion.as_ref().unwrap().visibility,
        CompletionVisibility::Hidden
    );
    process_update(
        &mut state,
        &mut textarea,
        &command_tx,
        &UiUpdate::Notice {
            text: "unrelated update".into(),
            run_id: None,
        },
    )
    .await;
    assert_eq!(
        state
            .completion
            .as_ref()
            .map(|completion_state| completion_state.visibility),
        Some(CompletionVisibility::Hidden)
    );
    type_text_through_driver(&mut state, &mut textarea, &command_tx, " bar").await;
    assert_eq!(
        state.completion.as_ref().unwrap().selected_name.as_deref(),
        Some("foo-bar")
    );
}

#[tokio::test]
async fn pending_escape_restore_after_approval_is_safe_and_preserves_provenance() {
    let catalog = catalog(&["foo-bar"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog;
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(8);
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "@foo\\").await;
    let tool_id = uuid::Uuid::new_v4();
    process_update(
        &mut state,
        &mut textarea,
        &command_tx,
        &UiUpdate::ToolPending {
            id: tool_id,
            name: "read".into(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        },
    )
    .await;
    assert_eq!(
        state.completion.as_ref().unwrap().visibility,
        CompletionVisibility::Parked
    );
    process_update(
        &mut state,
        &mut textarea,
        &command_tx,
        &UiUpdate::ToolKilled {
            id: tool_id,
            run_id: None,
        },
    )
    .await;
    assert_eq!(
        state
            .completion
            .as_ref()
            .map(|completion_state| completion_state.visibility),
        Some(CompletionVisibility::Hidden)
    );
    type_text_through_driver(&mut state, &mut textarea, &command_tx, " bar").await;
    assert_eq!(
        state.completion.as_ref().unwrap().selected_name.as_deref(),
        Some("foo-bar")
    );
}

#[tokio::test]
async fn tab_and_enter_separately_accept_exact_name_without_choosing_longer_match() {
    for key_code in [KeyCode::Tab, KeyCode::Enter] {
        let catalog = catalog(&["code-review", "code-review-longer"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog.clone();
        let mut textarea = textarea_at("Please use  now", 0, 11);
        let (command_tx, mut command_rx) = mpsc::channel(16);
        let mut clipboard = RecordingClipboard::default();
        let initial_history = state.input_history.clone();
        let initial_chat_entries = state.chat_entries.len();
        state
            .pasted_blobs
            .collapse(
                &"🦀".repeat(1_001),
                crate::tui_reducer_state::LARGE_PASTE_CHAR_THRESHOLD,
            )
            .expect("collapsed marker fixture");
        let initial_blobs = state.pasted_blobs.clone();

        type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code-review").await;
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).expect("test terminal");
        draw_frame(&mut state, &mut textarea, &mut terminal);
        assert!(state
            .layout
            .inline_completion
            .selected_row_is_usable(Some("code-review")));
        assert_eq!(
            state
                .completion
                .as_ref()
                .and_then(|completion_state| completion_state.selected_name.as_deref()),
            Some("code-review"),
            "the exact name must rank before its longer match"
        );

        let context = completion_context(&state, &textarea);
        let effects = crate::presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
                key_code,
                KeyModifiers::NONE,
            ))),
            &context,
        );
        assert_only_replacement_effect(&effects, "code-review");
        assert_eq!(
            apply_effects_with_clipboard(
                &mut state,
                &mut textarea,
                &command_tx,
                effects,
                &mut clipboard,
            )
            .await,
            ActionOutcome::Continue
        );

        assert_eq!(
            textarea.lines().join("\n"),
            "Please use skill code-review now"
        );
        assert_eq!(textarea.cursor(), (0, 28));
        assert!(!textarea.lines()[0].ends_with(' '));
        assert!(state.completion.is_none());
        assert!(state.layout.inline_completion.row_hitboxes.is_empty());
        assert_eq!(state.pasted_blobs, initial_blobs);
        assert_no_agent_or_transcript_side_effects(
            &state,
            &mut command_rx,
            &clipboard,
            initial_chat_entries,
            &initial_history,
        );

        draw_frame(&mut state, &mut textarea, &mut terminal);
        assert_rendered_caret(&state, &terminal, (29, 21), " ");
    }
}

#[tokio::test]
async fn multiline_unicode_acceptance_preserves_exact_logical_and_rendered_caret() {
    for key_code in [KeyCode::Tab, KeyCode::Enter] {
        let catalog = catalog(&["code-review"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog.clone();
        let mut textarea = textarea_at("α😀 first\n犬猫 second\n第三  !", 2, 3);
        let (command_tx, mut command_rx) = mpsc::channel(16);
        let mut clipboard = RecordingClipboard::default();
        let initial_history = state.input_history.clone();
        let initial_chat_entries = state.chat_entries.len();

        type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code-re").await;
        assert_eq!(
            textarea.lines().join("\n"),
            "α😀 first\n犬猫 second\n第三 @code-re !"
        );
        let completion_state = state
            .completion
            .as_ref()
            .expect("Unicode query completion state");
        assert_eq!(
            completion_state.query.range.start,
            LogicalDraftPosition { row: 2, column: 3 }
        );
        assert_eq!(
            completion_state.query.range.end,
            LogicalDraftPosition { row: 2, column: 11 }
        );
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).expect("test terminal");
        draw_frame(&mut state, &mut textarea, &mut terminal);
        assert!(state
            .layout
            .inline_completion
            .selected_row_is_usable(Some("code-review")));

        let context = completion_context(&state, &textarea);
        let effects = crate::presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
                key_code,
                KeyModifiers::NONE,
            ))),
            &context,
        );
        assert_only_replacement_effect(&effects, "code-review");
        apply_effects_with_clipboard(
            &mut state,
            &mut textarea,
            &command_tx,
            effects,
            &mut clipboard,
        )
        .await;

        assert_eq!(
            textarea.lines().join("\n"),
            "α😀 first\n犬猫 second\n第三 skill code-review !"
        );
        assert_eq!(textarea.cursor(), (2, 20));
        assert_no_agent_or_transcript_side_effects(
            &state,
            &mut command_rx,
            &clipboard,
            initial_chat_entries,
            &initial_history,
        );

        draw_frame(&mut state, &mut textarea, &mut terminal);
        assert_rendered_caret(&state, &terminal, (23, 21), " ");
    }
}

#[tokio::test]
async fn acceptance_replaces_only_through_caret_before_punctuation_and_another_at() {
    for (initial, initial_caret, expected, expected_suffix, caret_column) in [
        ("before !,", 7, "before skill code-review!,", "!,", 24),
        (
            "before  @other",
            7,
            "before skill code-review @other",
            " @other",
            24,
        ),
    ] {
        for key_code in [KeyCode::Tab, KeyCode::Enter] {
            let catalog = catalog(&["code-review"]);
            let mut state = AppState::new();
            state.skill_completion_catalog = catalog.clone();
            let mut textarea = textarea_at(initial, 0, initial_caret);
            let (command_tx, mut command_rx) = mpsc::channel(16);
            let mut clipboard = RecordingClipboard::default();
            let initial_history = state.input_history.clone();
            let initial_chat_entries = state.chat_entries.len();

            type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code").await;
            let mut terminal = Terminal::new(TestBackend::new(100, 24)).expect("test terminal");
            draw_frame(&mut state, &mut textarea, &mut terminal);
            assert!(
                state
                    .layout
                    .inline_completion
                    .selected_row_is_usable(Some("code-review")),
                "initial={initial:?}, text={:?}, completion_state={:?}",
                textarea.lines().join("\n"),
                state.completion,
            );

            let context = completion_context(&state, &textarea);
            let effects = crate::presenter::update(
                &mut state,
                TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
                    key_code,
                    KeyModifiers::NONE,
                ))),
                &context,
            );
            assert_only_replacement_effect(&effects, "code-review");
            apply_effects_with_clipboard(
                &mut state,
                &mut textarea,
                &command_tx,
                effects,
                &mut clipboard,
            )
            .await;

            assert_eq!(
                textarea.lines().join("\n"),
                expected,
                "initial={initial:?}, key={key_code:?}"
            );
            assert_eq!(
                textarea.cursor(),
                (0, caret_column),
                "initial={initial:?}, key={key_code:?}, text={expected:?}"
            );
            assert_eq!(
                textarea.lines()[0]
                    .chars()
                    .skip(caret_column)
                    .collect::<String>(),
                expected_suffix
            );
            assert_no_agent_or_transcript_side_effects(
                &state,
                &mut command_rx,
                &clipboard,
                initial_chat_entries,
                &initial_history,
            );

            draw_frame(&mut state, &mut textarea, &mut terminal);
            let expected_cell = if expected_suffix.starts_with(' ') {
                " "
            } else {
                "!"
            };
            assert_rendered_caret(
                &state,
                &terminal,
                (
                    u16::try_from(caret_column + 1).expect("caret column fits u16"),
                    21,
                ),
                expected_cell,
            );
        }
    }
}

async fn paste_through_driver(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    text: &str,
) {
    let context = completion_context(state, textarea);
    let effects = crate::presenter::update(
        state,
        TuiEvent::Input(InputEvent::Paste(text.to_string())),
        &context,
    );
    assert_eq!(effects, vec![Effect::Paste(text.to_string())]);
    apply_effects(state, textarea, command_tx, effects).await;
}

#[tokio::test]
async fn pasted_token_edit_does_not_activate_but_later_fresh_at_does() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(16);

    paste_through_driver(&mut state, &mut textarea, &command_tx, "@code").await;
    assert_eq!(textarea.lines().join("\n"), "@code");
    assert!(state.completion.is_none());

    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(textarea.lines().join("\n"), "@code-");
    assert!(
        state.completion.is_none(),
        "editing a pasted token must not activate completion"
    );

    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE),
    )
    .await;
    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    )
    .await;
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "code").await;
    assert_eq!(textarea.lines().join("\n"), "@code- @code");
    let completion_state = state
        .completion
        .as_ref()
        .expect("a later genuinely fresh @ may activate");
    assert_eq!(completion_state.query.origin, QueryOrigin::FreshTypedAt);
    assert_eq!(
        completion_state.query.range.start,
        LogicalDraftPosition { row: 0, column: 7 }
    );
    assert_eq!(completion_state.query.raw, "@code");
}

#[tokio::test]
async fn recalled_token_edit_does_not_activate_but_fresh_at_after_history_exit_does() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    state.input_history = vec!["@code".to_string()];
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(16);

    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(textarea.lines().join("\n"), "@code");
    assert_eq!(state.history_index, Some(0));
    assert!(state.completion.is_none());

    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::End, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(textarea.cursor(), (0, 5));
    assert_eq!(state.history_index, Some(0));
    assert!(state.completion.is_none());

    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(textarea.lines().join("\n"), "@code-");
    assert_eq!(state.history_index, None);
    assert!(
        state.completion.is_none(),
        "editing a recalled token must not activate completion"
    );

    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::End, KeyModifiers::NONE),
    )
    .await;
    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE),
    )
    .await;
    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    )
    .await;
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "code").await;
    assert_eq!(textarea.lines().join("\n"), "@code- @code");
    assert_eq!(state.history_index, None);
    let completion_state = state
        .completion
        .as_ref()
        .expect("fresh @ after leaving history may activate");
    assert_eq!(completion_state.query.origin, QueryOrigin::FreshTypedAt);
    assert_eq!(completion_state.query.raw, "@code");
}

#[tokio::test]
async fn dismissed_caret_away_and_back_rearms_without_advancing_text_revision() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let (command_tx, _command_rx) = mpsc::channel(16);
    // Start with the suffix, place the caret before it, then type a genuinely
    // fresh token so the caret ends immediately after `@code`.
    let mut textarea = textarea_at(" suffix", 0, 0);
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code").await;
    assert_eq!(textarea.lines().join("\n"), "@code suffix");
    assert_eq!(textarea.cursor(), (0, 5));
    assert!(state.completion.is_some());

    let context = completion_context(&state, &textarea);
    let dismissal =
        crate::presenter::update(&mut state, TuiEvent::Input(InputEvent::Escape), &context);
    assert!(dismissal.is_empty());
    let completion_state = state
        .completion
        .as_ref()
        .expect("dismissed completion state");
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);
    assert!(completion_state.query.dismissed);
    assert!(!completion_state.query.caret_away);
    let dismissed_revision = state.completion_revision;

    let effects = type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(
        effects,
        vec![Effect::TextareaKey(KeyEvent::new(
            KeyCode::Right,
            KeyModifiers::NONE,
        ))]
    );
    assert_eq!(textarea.cursor(), (0, 6));
    assert_eq!(state.completion_revision, dismissed_revision);
    let completion_state = state
        .completion
        .as_ref()
        .expect("caret-away completion state");
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);
    assert!(completion_state.query.dismissed);
    assert!(completion_state.query.caret_away);

    let effects = type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Left, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(
        effects,
        vec![Effect::TextareaKey(KeyEvent::new(
            KeyCode::Left,
            KeyModifiers::NONE,
        ))]
    );
    assert_eq!(textarea.cursor(), (0, 5));
    assert_eq!(state.completion_revision, dismissed_revision);
    let completion_state = state.completion.as_ref().expect("rearmed completion state");
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);
    assert!(!completion_state.query.dismissed);
    assert!(!completion_state.query.caret_away);
    assert_eq!(completion_state.query.draft_revision, dismissed_revision);
    assert_eq!(textarea.lines().join("\n"), "@code suffix");
}

#[tokio::test]
async fn caret_only_never_discovers_old_tokens_or_reactivates_active_completion_states() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("@code", 0, 5);
    let (command_tx, _command_rx) = mpsc::channel(16);

    for key_code in [KeyCode::Left, KeyCode::Home, KeyCode::End, KeyCode::Right] {
        let before = LogicalDraftSnapshot::capture(&textarea);
        type_key_through_driver(
            &mut state,
            &mut textarea,
            &command_tx,
            KeyEvent::new(key_code, KeyModifiers::NONE),
        )
        .await;
        let after = LogicalDraftSnapshot::capture(&textarea);
        assert!(!after.text_changed_from(&before));
        assert!(state.completion.is_none(), "{key_code:?}");
    }

    let mut typed_textarea = textarea_at(" suffix", 0, 0);
    type_text_through_driver(&mut state, &mut typed_textarea, &command_tx, "@code").await;
    let next_state_id = state.next_completion_state_id;
    type_key_through_driver(
        &mut state,
        &mut typed_textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(typed_textarea.cursor(), (0, 6));
    assert!(
        state.completion.is_none(),
        "caret-away closes an active completion state rather than rediscovering its token"
    );
    for key_code in [KeyCode::Left, KeyCode::End, KeyCode::Home] {
        type_key_through_driver(
            &mut state,
            &mut typed_textarea,
            &command_tx,
            KeyEvent::new(key_code, KeyModifiers::NONE),
        )
        .await;
        assert!(state.completion.is_none(), "{key_code:?}");
    }
    assert_eq!(
        state.next_completion_state_id, next_state_id,
        "caret-only movement must not allocate another completion state"
    );
}

#[tokio::test]
async fn whole_draft_replacement_and_outside_edits_never_create_or_reopen_completion() {
    for replacement in ["@code", "prefix @code suffix"] {
        let catalog = catalog(&["code-review"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog.clone();
        let mut textarea = textarea_at("", 0, 0);
        let (command_tx, _command_rx) = mpsc::channel(16);
        apply_effects(
            &mut state,
            &mut textarea,
            &command_tx,
            vec![Effect::SetInputText(replacement.to_string())],
        )
        .await;
        assert_eq!(textarea.lines().join("\n"), replacement);
        assert!(state.completion.is_none());

        type_key_through_driver(
            &mut state,
            &mut textarea,
            &command_tx,
            KeyEvent::new(KeyCode::Left, KeyModifiers::NONE),
        )
        .await;
        assert!(state.completion.is_none());

        let before = LogicalDraftSnapshot::capture(&textarea);
        reconcile_completion(
            &mut state,
            &textarea,
            &catalog,
            &before,
            MutationProvenance::Domain,
            None,
        );
        assert!(state.completion.is_none());
    }

    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(16);
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code").await;
    assert!(state.completion.is_some());
    textarea.move_cursor(CursorMove::Head);
    let before = LogicalDraftSnapshot::capture(&textarea);
    textarea.insert_str("outside ");
    reconcile_completion(
        &mut state,
        &textarea,
        &catalog,
        &before,
        MutationProvenance::Domain,
        None,
    );
    assert_eq!(textarea.lines().join("\n"), "outside @code");
    assert!(state.completion.is_none());
}

#[tokio::test]
async fn active_selection_cannot_create_reopen_or_accept_completion() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("old", 0, 3);
    let (command_tx, _command_rx) = mpsc::channel(16);
    textarea.start_selection();
    textarea.move_cursor(CursorMove::Back);
    assert_eq!(textarea.selection_range(), Some(((0, 2), (0, 3))));
    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    )
    .await;
    type_text_through_driver(&mut state, &mut textarea, &command_tx, "code").await;
    assert_eq!(textarea.lines().join("\n"), "ol@code");
    assert!(state.completion.is_none());
    assert!(
        textarea.selection_range().is_none(),
        "typing replaces the selection and cancels it before fresh-@ validation"
    );

    textarea.start_selection();
    textarea.move_cursor(CursorMove::Back);
    let before = LogicalDraftSnapshot::capture(&textarea);
    reconcile_completion(
        &mut state,
        &textarea,
        &catalog,
        &before,
        MutationProvenance::CaretOnly,
        None,
    );
    assert!(state.completion.is_none());

    textarea.cancel_selection();
    type_key_through_driver(
        &mut state,
        &mut textarea,
        &command_tx,
        KeyEvent::new(KeyCode::End, KeyModifiers::NONE),
    )
    .await;
    assert!(state.completion.is_none());

    let mut selected_textarea = textarea_at("", 0, 0);
    type_text_through_driver(&mut state, &mut selected_textarea, &command_tx, "@code").await;
    assert!(state.completion.is_some());
    selected_textarea.start_selection();
    selected_textarea.move_cursor(CursorMove::Back);
    let before = LogicalDraftSnapshot::capture(&selected_textarea);
    assert!(before.selection_active);
    reconcile_completion(
        &mut state,
        &selected_textarea,
        &catalog,
        &before,
        MutationProvenance::CaretOnly,
        None,
    );
    assert!(state.completion.is_none());

    let context = completion_context(&state, &selected_textarea);
    let effects = crate::presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        ))),
        &context,
    );
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::ReplaceInlineCompletionSpan(_))),
        "selection must never accept completion: {effects:?}"
    );
}

#[test]
fn logical_snapshots_use_scalar_coordinates_and_visible_lines() {
    let mut textarea = TextArea::from(["α😀@review suffix", "second line"]);
    textarea.move_cursor(CursorMove::Jump(0, 4));

    let snapshot = LogicalDraftSnapshot::capture(&textarea);

    assert_eq!(snapshot.cursor, (0, 4));
    assert_eq!(snapshot.lines, ["α😀@review suffix", "second line"]);
    assert!(!snapshot.selection_active);
}

#[test]
fn snapshots_expose_active_selection() {
    let mut textarea = TextArea::from(["@review"]);
    textarea.move_cursor(CursorMove::End);
    textarea.start_selection();
    textarea.move_cursor(CursorMove::Back);

    assert!(LogicalDraftSnapshot::capture(&textarea).selection_active);
}

#[test]
fn mutation_classification_distinguishes_typed_edits_from_caret_movement() {
    let before = snapshot(&["@review"]);
    let mut edited = before.clone();
    edited.lines[0].push('x');
    edited.cursor.1 += 1;
    let typed = classify_mutation(MutationProvenance::TypedKey, &before, &edited);
    assert_eq!(typed.provenance, MutationProvenance::TypedKey);
    assert!(typed.text_changed);
    assert!(typed.caret_changed);

    let mut moved = before.clone();
    moved.cursor.1 = 2;
    let caret = classify_mutation(MutationProvenance::TypedKey, &before, &moved);
    assert_eq!(caret.provenance, MutationProvenance::CaretOnly);
    assert!(!caret.text_changed);
    assert!(caret.caret_changed);

    let pasted = classify_mutation(MutationProvenance::Paste, &before, &edited);
    assert_eq!(pasted.provenance, MutationProvenance::Paste);
}

#[test]
fn only_the_key_that_inserts_at_is_fresh() {
    let mut before = snapshot(&["Please use  now"]);
    before.cursor = (0, 11);
    let mut after = before.clone();
    after.lines[0] = "Please use @ now".to_string();
    after.cursor = (0, 12);
    let key = KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE);

    assert!(key_introduced_fresh_at(key, &before, &after));
    assert!(!key_introduced_fresh_at(
        KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE),
        &before,
        &after
    ));
    assert!(!key_introduced_fresh_at(
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::CONTROL),
        &before,
        &after
    ));
}

#[test]
fn editing_an_old_token_is_not_a_fresh_at() {
    let before = snapshot(&["Please use @review now"]);
    let mut after = before.clone();
    after.lines[0] = "Please use @reviewx now".to_string();
    after.cursor = (0, 18);

    assert!(!key_introduced_fresh_at(
        KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE),
        &before,
        &after
    ));
    assert!(!key_introduced_fresh_at(
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
        &before,
        &after
    ));
}

#[test]
fn fresh_at_detection_rejects_selection_and_other_line_changes() {
    let mut before = snapshot(&["first", "second"]);
    before.selection_active = true;
    let mut after = before.clone();
    after.selection_active = false;
    after.lines[1] = "@second".to_string();
    after.cursor = (1, 1);

    assert!(!key_introduced_fresh_at(
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
        &before,
        &after
    ));
}

#[test]
fn fresh_at_reconciles_and_acceptance_preserves_suffix_and_caret() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    let mut textarea = textarea_at("Please use  now", 0, 11);

    type_key(
        &mut state,
        &mut textarea,
        &catalog,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    );
    assert!(state.completion.is_some());
    for character in "code-re".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }

    assert_eq!(textarea.lines().join("\n"), "Please use @code-re now");
    assert!(state.completion.is_some());
    state.layout.inline_completion = usable_geometry();
    let contract = acceptance_contract(&state, &textarea, &catalog);
    assert!(replace_validated_span(
        &mut state,
        &mut textarea,
        &catalog,
        &contract
    ));
    assert_eq!(
        textarea.lines().join("\n"),
        "Please use skill code-review now"
    );
    assert_eq!(textarea.cursor(), (0, 28));
    assert!(state.completion.is_none());
}

#[test]
fn non_typed_mutations_never_create_completion() {
    for provenance in [
        MutationProvenance::Paste,
        MutationProvenance::History,
        MutationProvenance::WholeDraftReplacement,
        MutationProvenance::Clear,
        MutationProvenance::CaretOnly,
        MutationProvenance::CompletionAcceptance,
        MutationProvenance::Domain,
    ] {
        let catalog = catalog(&["code-review"]);
        let mut state = AppState::new();
        let textarea = textarea_at("@code", 0, 5);
        let before = LogicalDraftSnapshot::capture(&textarea_at("", 0, 0));
        reconcile_completion(&mut state, &textarea, &catalog, &before, provenance, None);
        assert!(state.completion.is_none(), "{provenance:?}");
    }
}

#[test]
fn stale_acceptance_is_rejected_without_moving_text_or_caret() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    let mut textarea = textarea_at("", 0, 0);
    type_key(
        &mut state,
        &mut textarea,
        &catalog,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    );
    for character in "code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    state.layout.inline_completion = usable_geometry();
    let contract = acceptance_contract(&state, &textarea, &catalog);
    state.completion_revision += 1;

    let before_text = textarea.lines().join("\n");
    let before_cursor = textarea.cursor();
    assert!(!replace_validated_span(
        &mut state,
        &mut textarea,
        &catalog,
        &contract
    ));
    assert_eq!(textarea.lines().join("\n"), before_text);
    assert_eq!(textarea.cursor(), before_cursor);
}

#[tokio::test]
async fn another_visible_row_cannot_make_an_invisible_selection_acceptable() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("Please use  now", 0, 11);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    state.layout.inline_completion = InlineCompletionLayout {
        row_hitboxes: vec![(Rect::new(1, 1, 38, 1), "other-skill".to_string())],
        ..usable_geometry()
    };

    let effects = press_key(
        &mut state,
        &textarea,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::SubmitPrompt { steer: false })));
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::ReplaceInlineCompletionSpan(_))));
}

#[tokio::test]
async fn tab_and_enter_accept_through_presenter_and_effect_executor_without_side_effects() {
    for key_code in [KeyCode::Tab, KeyCode::Enter] {
        let catalog = catalog(&["code-review", "code-review-longer"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog.clone();
        let mut textarea = textarea_at("Please use  now", 0, 11);
        let (command_tx, mut command_rx) = mpsc::channel(8);

        for character in "@code-review".chars() {
            type_key(
                &mut state,
                &mut textarea,
                &catalog,
                KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
            );
        }
        assert_eq!(textarea.lines().join("\n"), "Please use @code-review now");
        state.layout.inline_completion = usable_geometry();
        let selected = state
            .completion
            .as_ref()
            .and_then(|completion_state| completion_state.selected_name.as_deref());
        assert_eq!(selected, Some("code-review"));

        let effects = press_key(
            &mut state,
            &textarea,
            KeyEvent::new(key_code, KeyModifiers::NONE),
        );
        assert_eq!(effects.len(), 1, "{key_code:?}: {effects:?}");
        assert!(matches!(effects[0], Effect::ReplaceInlineCompletionSpan(_)));
        assert_eq!(
            apply_effects(&mut state, &mut textarea, &command_tx, effects).await,
            ActionOutcome::Continue
        );
        assert_eq!(
            textarea.lines().join("\n"),
            "Please use skill code-review now"
        );
        assert_eq!(textarea.cursor(), (0, 28));
        assert!(state.completion.is_none());
        assert!(
            command_rx.try_recv().is_err(),
            "{key_code:?} emitted an agent command"
        );
    }
}

#[tokio::test]
async fn stale_visible_geometry_does_not_capture_enter_or_move_the_caret() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("Please use  now", 0, 11);
    let (command_tx, mut command_rx) = mpsc::channel(8);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    state.layout.inline_completion = InlineCompletionLayout::default();

    let effects = press_key(
        &mut state,
        &textarea,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::SubmitPrompt { steer: false })));
    apply_effects(&mut state, &mut textarea, &command_tx, effects).await;
    assert!(matches!(
        command_rx.try_recv(),
        Ok(AgentCommand::Prompt(text)) if text == "Please use @code now"
    ));
}

#[test]
fn escape_dismisses_without_changing_draft_and_edit_inside_rearms() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    let before_text = textarea.lines().join("\n");
    let before_cursor = textarea.cursor();

    let context = completion_context(&state, &textarea);
    let effects =
        crate::presenter::update(&mut state, TuiEvent::Input(InputEvent::Escape), &context);
    assert!(effects.is_empty());
    assert_eq!(textarea.lines().join("\n"), before_text);
    assert_eq!(textarea.cursor(), before_cursor);
    let completion_state = state
        .completion
        .as_ref()
        .expect("dismissed completion state");
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);
    assert!(completion_state.query.dismissed);

    type_key(
        &mut state,
        &mut textarea,
        &catalog,
        KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE),
    );
    let completion_state = state.completion.as_ref().unwrap_or_else(|| {
        panic!(
            "rearmed completion state missing: text={:?}, revision={}, history={:?}, focus={:?}, mode={:?}",
            textarea.lines().join("\n"),
            state.completion_revision,
            state.history_index,
            state.focus,
            state.mode,
        )
    });
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);
    assert!(!completion_state.query.dismissed);
}

async fn process_update(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    command_tx: &mpsc::Sender<AgentCommand>,
    update: &UiUpdate,
) {
    let context = completion_context(state, textarea);
    process_one_update(
        state,
        textarea,
        command_tx,
        &context,
        update,
        &mut MouseDrag::default(),
        &mut NoopClipboard,
        &mut PendingRunIds::default(),
    )
    .await;
}

#[tokio::test]
async fn clarify_cancel_restores_unchanged_completion_and_answer_invalidates_it() {
    for dismissed in [false, true] {
        for answer in [false, true] {
            let catalog = catalog(&["code-review"]);
            let mut state = AppState::new();
            state.skill_completion_catalog = catalog;
            let mut textarea = textarea_at("", 0, 0);
            let (command_tx, mut command_rx) = mpsc::channel(8);
            type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code").await;
            if dismissed {
                state.completion.as_mut().unwrap().dismiss();
            }
            let clarify_id = uuid::Uuid::new_v4();
            process_update(
                &mut state,
                &mut textarea,
                &command_tx,
                &UiUpdate::ClarifyPending {
                    id: clarify_id,
                    question: "Which?".into(),
                    context: None,
                    choices: None,
                    run_id: None,
                },
            )
            .await;
            assert_eq!(
                state.completion.as_ref().unwrap().visibility,
                CompletionVisibility::Parked
            );
            state.prompt_button_focus = Some(if answer {
                crate::tui_reducer_state::PromptButton::ClarifyOk
            } else {
                crate::tui_reducer_state::PromptButton::ClarifyCancel
            });
            let effects = press_key(
                &mut state,
                &textarea,
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            );
            apply_effects(&mut state, &mut textarea, &command_tx, effects).await;
            if answer {
                assert_eq!(
                    command_rx.try_recv(),
                    Ok(AgentCommand::AnswerClarify("@code".into()))
                );
                assert_eq!(textarea.lines(), &[""]);
                assert!(state.completion.is_none());
            } else {
                assert_eq!(command_rx.try_recv(), Ok(AgentCommand::AbortClarify));
                assert_eq!(textarea.lines(), &["@code"]);
                let completion_state = state
                    .completion
                    .as_ref()
                    .expect("restored unchanged completion state");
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
            assert!(command_rx.try_recv().is_err());
        }
    }
}

#[tokio::test]
async fn clarify_edited_text_does_not_restore_old_completion() {
    for dismissed in [false, true] {
        let catalog = catalog(&["code-review"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog;
        let mut textarea = textarea_at("", 0, 0);
        let (command_tx, mut command_rx) = mpsc::channel(8);
        type_text_through_driver(&mut state, &mut textarea, &command_tx, "@code").await;
        if dismissed {
            state.completion.as_mut().unwrap().dismiss();
        }
        process_update(
            &mut state,
            &mut textarea,
            &command_tx,
            &UiUpdate::ClarifyPending {
                id: uuid::Uuid::new_v4(),
                question: "Which?".into(),
                context: None,
                choices: None,
                run_id: None,
            },
        )
        .await;
        type_text_through_driver(&mut state, &mut textarea, &command_tx, "x").await;
        state.prompt_button_focus = Some(crate::tui_reducer_state::PromptButton::ClarifyCancel);
        let effects = press_key(
            &mut state,
            &textarea,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        apply_effects(&mut state, &mut textarea, &command_tx, effects).await;
        assert_eq!(command_rx.try_recv(), Ok(AgentCommand::AbortClarify));
        assert_eq!(textarea.lines(), &["@codex"]);
        assert!(
            state.completion.is_none(),
            "modified owner input must fail revalidation"
        );
    }
}

#[tokio::test]
async fn approval_parks_and_resolution_restores_active_and_dismissed_completion_states() {
    for dismissed in [false, true] {
        let catalog = catalog(&["code-review"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog.clone();
        let mut textarea = textarea_at("", 0, 0);
        let (command_tx, _command_rx) = mpsc::channel(8);
        for character in "@code".chars() {
            type_key(
                &mut state,
                &mut textarea,
                &catalog,
                KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
            );
        }
        if dismissed {
            let context = completion_context(&state, &textarea);
            crate::presenter::update(&mut state, TuiEvent::Input(InputEvent::Escape), &context);
        }
        let tool_id = uuid::Uuid::new_v4();
        process_update(
            &mut state,
            &mut textarea,
            &command_tx,
            &UiUpdate::ToolPending {
                id: tool_id,
                name: "read".into(),
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
                run_id: None,
            },
        )
        .await;
        assert_eq!(
            state
                .completion
                .as_ref()
                .map(|completion_state| completion_state.visibility),
            Some(CompletionVisibility::Parked)
        );

        process_update(
            &mut state,
            &mut textarea,
            &command_tx,
            &UiUpdate::ToolKilled {
                id: tool_id,
                run_id: None,
            },
        )
        .await;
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
        assert_eq!(textarea.lines().join("\n"), "@code");
    }
}

#[tokio::test]
async fn subagent_domain_update_suppresses_without_changing_the_draft() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(8);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    let run_id = uuid::Uuid::new_v4();
    process_update(
        &mut state,
        &mut textarea,
        &command_tx,
        &UiUpdate::SubagentStarted {
            run_id,
            call_id: uuid::Uuid::new_v4(),
            agent_type: "reviewer".into(),
            task: "review".into(),
            label: "Review".into(),
        },
    )
    .await;
    state.switch_to_subagent_view(run_id);
    process_update(
        &mut state,
        &mut textarea,
        &command_tx,
        &UiUpdate::Notice {
            text: "reconcile view".into(),
            run_id: None,
        },
    )
    .await;
    assert_eq!(
        state
            .completion
            .as_ref()
            .map(|completion_state| completion_state.visibility),
        Some(CompletionVisibility::Suppressed)
    );
    assert_eq!(textarea.lines().join("\n"), "@code");
}

#[tokio::test]
async fn real_effect_provenance_never_creates_from_paste_history_or_replacement() {
    for (effect, expected) in [
        (Effect::Paste("@code".into()), "@code"),
        (Effect::SetInputText("@code".into()), "@code"),
        (Effect::ClearTextarea, ""),
    ] {
        let catalog = catalog(&["code-review"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog;
        let mut textarea = textarea_at("", 0, 0);
        let (command_tx, _command_rx) = mpsc::channel(8);
        apply_effects(&mut state, &mut textarea, &command_tx, vec![effect]).await;
        assert_eq!(textarea.lines().join("\n"), expected);
        assert!(state.completion.is_none());
    }

    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog;
    state.input_history = vec!["@code".into()];
    let mut textarea = textarea_at("", 0, 0);
    let (command_tx, _command_rx) = mpsc::channel(8);
    apply_effects(
        &mut state,
        &mut textarea,
        &command_tx,
        vec![Effect::LoadHistory {
            direction: crate::tui_reducer_state::HistoryDirection::Up,
        }],
    )
    .await;
    assert_eq!(textarea.lines().join("\n"), "@code");
    assert!(state.completion.is_none());
}

#[tokio::test]
async fn paste_history_and_replacement_invalidate_existing_completion_states() {
    for effect in [
        Effect::Paste("suffix".into()),
        Effect::SetInputText("replacement".into()),
        Effect::ClearTextarea,
    ] {
        let catalog = catalog(&["code-review"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = catalog.clone();
        let mut textarea = textarea_at("", 0, 0);
        for character in "@code".chars() {
            type_key(
                &mut state,
                &mut textarea,
                &catalog,
                KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
            );
        }
        assert!(state.completion.is_some());
        let (command_tx, _command_rx) = mpsc::channel(8);
        apply_effects(&mut state, &mut textarea, &command_tx, vec![effect.clone()]).await;
        assert!(
            state.completion.is_none(),
            "effect={effect:?}, text={:?}",
            textarea.lines().join("\n")
        );
        assert!(state.layout.inline_completion.row_hitboxes.is_empty());
    }

    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    state.input_history = vec!["@code".into()];
    let mut textarea = textarea_at("", 0, 0);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    let (command_tx, _command_rx) = mpsc::channel(8);
    apply_effects(
        &mut state,
        &mut textarea,
        &command_tx,
        vec![Effect::LoadHistory {
            direction: crate::tui_reducer_state::HistoryDirection::Up,
        }],
    )
    .await;
    assert!(
        state.completion.is_none(),
        "history left {:?}, text={:?}",
        state
            .completion
            .as_ref()
            .map(|completion_state| completion_state.visibility),
        textarea.lines().join("\n")
    );
}

#[test]
fn catalog_replacement_reconciles_existing_completion_states_and_rejects_stale_acceptance() {
    for (dismissed, parked) in [(false, false), (true, false), (false, true), (true, true)] {
        let original = catalog(&["alpha", "beta", "gamma"]);
        let replacement = catalog(&["alpha", "beta", "delta"]);
        let mut state = AppState::new();
        state.skill_completion_catalog = original.clone();
        let mut textarea = textarea_at("", 0, 0);
        type_key(
            &mut state,
            &mut textarea,
            &original,
            KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
        );
        state.completion.as_mut().unwrap().selected_name = Some("beta".into());
        state.layout.inline_completion = InlineCompletionLayout {
            row_hitboxes: vec![(Rect::new(1, 1, 38, 1), "beta".into())],
            ..usable_geometry()
        };
        let stale = state
            .completion
            .as_ref()
            .unwrap()
            .acceptance(
                &DraftSnapshot {
                    lines: vec!["@".into()],
                    caret: LogicalDraftPosition { row: 0, column: 1 },
                    marker_ranges: vec![],
                    selection_active: false,
                },
                &original,
                state.completion_revision,
                true,
            )
            .expect("old selection accepted before replacement");
        if dismissed {
            state.completion.as_mut().unwrap().dismiss();
        }
        if parked {
            state.focus = crate::tui_reducer_state::Focus::HelpPopup;
            state.completion.as_mut().unwrap().park();
        }
        state.skill_completion_catalog = replacement.clone();
        assert!(!replace_validated_span(
            &mut state,
            &mut textarea,
            &replacement,
            &stale
        ));
        assert_eq!(textarea.lines().join("\n"), "@");
        assert_eq!(textarea.cursor(), (0, 1));
        let before = LogicalDraftSnapshot::capture(&textarea);
        reconcile_completion(
            &mut state,
            &textarea,
            &replacement,
            &before,
            MutationProvenance::Domain,
            None,
        );
        let completion_state = state
            .completion
            .as_ref()
            .expect("matching candidates retained");
        assert_eq!(completion_state.selected_name.as_deref(), Some("beta"));
        assert_eq!(
            completion_state.query.catalog_generation,
            replacement.generation()
        );
        assert_eq!(completion_state.query.dismissed, dismissed);
        assert_eq!(
            completion_state.visibility,
            if parked {
                CompletionVisibility::Parked
            } else if dismissed {
                CompletionVisibility::Hidden
            } else {
                CompletionVisibility::Visible
            }
        );
        assert_eq!(
            completion_state
                .candidates
                .iter()
                .map(|candidate| candidate.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "beta", "delta"]
        );
        assert_eq!(textarea.lines().join("\n"), "@");
        if parked {
            state.focus = crate::tui_reducer_state::Focus::MainInput;
            let before_restore = LogicalDraftSnapshot::capture(&textarea);
            reconcile_completion(
                &mut state,
                &textarea,
                &replacement,
                &before_restore,
                MutationProvenance::Domain,
                None,
            );
            let restored = state
                .completion
                .as_ref()
                .expect("restored completion state");
            assert_eq!(restored.query.dismissed, dismissed);
            assert_eq!(
                restored.visibility,
                if dismissed {
                    CompletionVisibility::Hidden
                } else {
                    CompletionVisibility::Visible
                }
            );
            assert_eq!(restored.selected_name.as_deref(), Some("beta"));
        }
    }
}

#[test]
fn catalog_replacement_closes_an_invalid_query_and_keeps_suppression() {
    let original = catalog(&["foo-bar"]);
    let replacement = catalog(&["foo-bar", "other"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = original.clone();
    let mut textarea = textarea_at("", 0, 0);
    for character in "@foo\\".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &original,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    assert!(
        state.completion.is_some(),
        "typed trailing escape retains only provenance"
    );
    state.skill_completion_catalog = replacement.clone();
    let before = LogicalDraftSnapshot::capture(&textarea);
    reconcile_completion(
        &mut state,
        &textarea,
        &replacement,
        &before,
        MutationProvenance::Domain,
        None,
    );
    assert!(
        state.completion.is_none(),
        "invalid query closes on catalog replacement"
    );

    let mut textarea = textarea_at("", 0, 0);
    type_key(
        &mut state,
        &mut textarea,
        &replacement,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    );
    state.completion.as_mut().unwrap().suppress();
    let later = catalog(&["foo-bar"]);
    state.skill_completion_catalog = later.clone();
    let before = LogicalDraftSnapshot::capture(&textarea);
    reconcile_completion(
        &mut state,
        &textarea,
        &later,
        &before,
        MutationProvenance::Domain,
        None,
    );
    assert_eq!(
        state.completion.as_ref().unwrap().visibility,
        CompletionVisibility::Suppressed
    );
}

#[test]
fn catalog_replacement_falls_back_and_never_creates_a_completion_state() {
    let original = catalog(&["alpha", "beta"]);
    let replacement = catalog(&["alpha", "gamma"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = original.clone();
    let mut textarea = textarea_at("", 0, 0);
    type_key(
        &mut state,
        &mut textarea,
        &original,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    );
    state.completion.as_mut().unwrap().selected_name = Some("beta".into());
    state.skill_completion_catalog = replacement.clone();
    let before = LogicalDraftSnapshot::capture(&textarea);
    reconcile_completion(
        &mut state,
        &textarea,
        &replacement,
        &before,
        MutationProvenance::Domain,
        None,
    );
    assert_eq!(
        state.completion.as_ref().unwrap().selected_name.as_deref(),
        Some("alpha")
    );
    let empty = catalog(&[]);
    state.skill_completion_catalog = empty.clone();
    reconcile_completion(
        &mut state,
        &textarea,
        &empty,
        &before,
        MutationProvenance::Domain,
        None,
    );
    assert!(state.completion.is_none());
    state.skill_completion_catalog = replacement.clone();
    reconcile_completion(
        &mut state,
        &textarea,
        &replacement,
        &before,
        MutationProvenance::Domain,
        None,
    );
    assert!(
        state.completion.is_none(),
        "catalog updates cannot create completion states"
    );
}

#[test]
fn dismissed_caret_away_survives_unchanged_domain_reconciliation() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("prefix ", 0, 7);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    state.completion.as_mut().unwrap().dismiss();
    type_key(
        &mut state,
        &mut textarea,
        &catalog,
        KeyEvent::new(KeyCode::Home, KeyModifiers::NONE),
    );
    assert!(state.completion.as_ref().unwrap().query.caret_away);
    let before = LogicalDraftSnapshot::capture(&textarea);
    reconcile_completion(
        &mut state,
        &textarea,
        &catalog,
        &before,
        MutationProvenance::Domain,
        None,
    );
    assert!(
        state
            .completion
            .as_ref()
            .expect("unchanged caret-away remains dismissed")
            .query
            .caret_away
    );
    type_key(
        &mut state,
        &mut textarea,
        &catalog,
        KeyEvent::new(KeyCode::End, KeyModifiers::NONE),
    );
    assert_eq!(
        state.completion.as_ref().unwrap().visibility,
        CompletionVisibility::Visible
    );
}

#[test]
fn returning_to_root_does_not_restore_a_suppressed_completion_state() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    let run_id = uuid::Uuid::new_v4();
    state.active_view = crate::tui_reducer_state::ConversationView::Subagent {
        run_id,
        agent_type: "reviewer".into(),
        task: "review".into(),
        label: "Review".into(),
    };
    reconcile_completion(
        &mut state,
        &textarea,
        &catalog,
        &LogicalDraftSnapshot::capture(&textarea),
        MutationProvenance::Domain,
        None,
    );
    assert_eq!(
        state
            .completion
            .as_ref()
            .map(|completion_state| completion_state.visibility),
        Some(CompletionVisibility::Suppressed)
    );

    state.active_view = crate::tui_reducer_state::ConversationView::Root;
    reconcile_completion(
        &mut state,
        &textarea,
        &catalog,
        &LogicalDraftSnapshot::capture(&textarea),
        MutationProvenance::Domain,
        None,
    );
    assert_eq!(
        state
            .completion
            .as_ref()
            .map(|completion_state| completion_state.visibility),
        Some(CompletionVisibility::Suppressed)
    );
}

#[test]
fn fresh_root_query_can_replace_a_suppressed_completion_state() {
    let catalog = catalog(&["code-review"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    for character in "@code".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    state.active_view = crate::tui_reducer_state::ConversationView::Subagent {
        run_id: uuid::Uuid::new_v4(),
        agent_type: "reviewer".into(),
        task: "review".into(),
        label: "Review".into(),
    };
    let before = LogicalDraftSnapshot::capture(&textarea);
    reconcile_completion(
        &mut state,
        &textarea,
        &catalog,
        &before,
        MutationProvenance::Domain,
        None,
    );
    state.active_view = crate::tui_reducer_state::ConversationView::Root;
    type_key(
        &mut state,
        &mut textarea,
        &catalog,
        KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE),
    );
    type_key(
        &mut state,
        &mut textarea,
        &catalog,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    );
    let completion_state = state.completion.as_ref().expect("fresh root query");
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);
    assert_eq!(completion_state.query.raw, "@");
}

#[test]
fn navigation_remains_available_when_only_another_row_is_actionable() {
    let catalog = catalog(&["code-review", "other-skill"]);
    let mut state = AppState::new();
    state.skill_completion_catalog = catalog.clone();
    let mut textarea = textarea_at("", 0, 0);
    for character in "@".chars() {
        type_key(
            &mut state,
            &mut textarea,
            &catalog,
            KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
        );
    }
    state.completion.as_mut().unwrap().selected_name = Some("code-review".into());
    state.layout.inline_completion = InlineCompletionLayout {
        row_hitboxes: vec![(Rect::new(1, 1, 38, 1), "other-skill".to_string())],
        ..usable_geometry()
    };
    let effects = press_key(
        &mut state,
        &textarea,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
    );
    assert!(effects.is_empty());
    assert_eq!(
        state.completion.as_ref().unwrap().selected_name.as_deref(),
        Some("other-skill")
    );
}
