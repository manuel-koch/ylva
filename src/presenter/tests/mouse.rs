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

fn inline_completion_mouse_state() -> (AppState, TextareaContext) {
    use crate::skills::policy::{EligibleSkill, SkillCompletionCatalog};
    use crate::tui_reducer_state::{
        CompletionState, DraftSnapshot, InlineCompletionLayout, LogicalDraftPosition, QueryOrigin,
    };
    use ratatui::layout::Rect;
    let catalog = SkillCompletionCatalog::from_eligible_skills(
        ["alpha", "beta", "gamma"]
            .into_iter()
            .map(|name| (name.to_string(), EligibleSkill::new(name, "description")))
            .collect(),
    );
    let draft = DraftSnapshot {
        lines: vec!["@".to_string()],
        caret: LogicalDraftPosition { row: 0, column: 1 },
        marker_ranges: Vec::new(),
        selection_active: false,
    };
    let mut state = AppState::new();
    state.completion = CompletionState::create(1, 0, &draft, &catalog, QueryOrigin::FreshTypedAt);
    state.skill_completion_catalog = catalog;
    state.layout.inline_completion = InlineCompletionLayout {
        panel_area: Rect::new(0, 0, 40, 4),
        content_area: Rect::new(1, 1, 38, 2),
        row_hitboxes: vec![
            (Rect::new(1, 1, 38, 1), "alpha".into()),
            (Rect::new(1, 2, 38, 1), "beta".into()),
        ],
        first_visible_row: 0,
        visible_rows: 2,
        ..Default::default()
    };
    let context = TextareaContext {
        text: "@".into(),
        is_empty: false,
        cursor_screen_row: 0,
        screen_row_is_last: true,
        logical_caret: Some((0, 1)),
        selection_active: false,
        marker_ranges: Vec::new(),
    };
    (state, context)
}

#[test]
fn completion_detail_drag_copies_visible_rows_and_clamps() {
    use ratatui::layout::Rect;
    let (mut state, context) = inline_completion_mouse_state();
    state.layout.inline_completion.panel_area = Rect::new(0, 0, 40, 7);
    state.layout.inline_completion.detail_area = Rect::new(1, 4, 12, 2);
    state.layout.inline_completion.detail_rows = vec!["hello world".into(), "second…".into()];
    let mouse = |kind, column, row| {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    let button = crossterm::event::MouseButton::Left;
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Down(button), 7, 5),
        &context
    )
    .is_empty());
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Drag(button), 3, 4),
        &context
    )
    .is_empty());
    let selection = state.inline_completion_drag_selection().unwrap();
    assert_eq!(
        (
            selection.start_col,
            selection.start_row,
            selection.end_col,
            selection.end_row
        ),
        (3, 4, 7, 5)
    );
    let effects = update(
        &mut state,
        mouse(MouseEventKind::Up(button), 3, 4),
        &context,
    );
    assert!(
        matches!(effects.as_slice(), [Effect::CopyToClipboard(text)] if text == "llo world\nsecond")
    );
    assert!(state.inline_completion_drag_selection().is_none());

    assert!(update(
        &mut state,
        mouse(MouseEventKind::Down(button), 1, 4),
        &context
    )
    .is_empty());
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Drag(button), 99, 99),
        &context
    )
    .is_empty());
    let effects = update(
        &mut state,
        mouse(MouseEventKind::Up(button), 99, 99),
        &context,
    );
    assert!(
        matches!(effects.as_slice(), [Effect::CopyToClipboard(text)] if text == "hello world\nsecond…")
    );
}

#[test]
fn completion_detail_click_and_invalidated_drag_do_not_fall_through() {
    use ratatui::layout::Rect;
    let (mut state, context) = inline_completion_mouse_state();
    state.layout.inline_completion.detail_area = Rect::new(1, 3, 10, 1);
    state.layout.inline_completion.detail_rows = vec!["description".into()];
    state.layout.input_area.rect = Rect::new(0, 0, 40, 5);
    let mouse = |kind, column, row| {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    let button = crossterm::event::MouseButton::Left;
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Down(button), 2, 3),
        &context
    )
    .is_empty());
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Up(button), 2, 3),
        &context
    )
    .is_empty());
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Down(button), 2, 3),
        &context
    )
    .is_empty());
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Drag(button), 7, 3),
        &context
    )
    .is_empty());
    state.completion = None;
    assert!(update(
        &mut state,
        mouse(MouseEventKind::Up(button), 7, 3),
        &context
    )
    .is_empty());
    assert!(state.inline_completion_drag_start.is_none());
}

#[test]
fn completion_mouse_selects_and_accepts_the_named_row_after_reordering() {
    let (mut state, context) = inline_completion_mouse_state();
    let click = || {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
    };
    assert!(update(&mut state, click(), &context).is_empty());
    assert_eq!(
        state.completion.as_ref().unwrap().selected_name.as_deref(),
        Some("beta")
    );
    state.completion.as_mut().unwrap().candidates.reverse();
    let effects = update(&mut state, click(), &context);
    assert!(
        matches!(effects.as_slice(), [Effect::ReplaceInlineCompletionSpan(contract)] if contract.candidate_name == "beta")
    );
}

#[test]
fn completion_click_does_not_carry_into_a_new_completion_state() {
    let (mut state, context) = inline_completion_mouse_state();
    let click = || {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
    };
    assert!(update(&mut state, click(), &context).is_empty());
    let mut replacement = state.completion.clone().unwrap();
    replacement.query.state_id += 1;
    state.completion = Some(replacement);
    let effects = update(&mut state, click(), &context);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::ReplaceInlineCompletionSpan(_))),
        "a click from an older completion state cannot complete the new completion state"
    );
}

#[test]
fn completion_click_does_not_carry_across_draft_revisions() {
    let (mut state, context) = inline_completion_mouse_state();
    let click = || {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
    };
    assert!(update(&mut state, click(), &context).is_empty());
    state.completion_revision += 1;
    state.completion.as_mut().unwrap().query.draft_revision = state.completion_revision;
    let effects = update(&mut state, click(), &context);
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::ReplaceInlineCompletionSpan(_))));
}

#[test]
fn completion_click_does_not_carry_across_catalog_replacement() {
    let (mut state, context) = inline_completion_mouse_state();
    let click = || {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
    };
    assert!(update(&mut state, click(), &context).is_empty());
    let replacement = crate::skills::policy::SkillCompletionCatalog::from_eligible_skills(
        ["alpha", "beta", "gamma"]
            .into_iter()
            .map(|name| {
                (
                    name.to_string(),
                    crate::skills::policy::EligibleSkill::new(name, "description"),
                )
            })
            .collect(),
    );
    state.completion.as_mut().unwrap().query.catalog_generation = replacement.generation();
    state.skill_completion_catalog = replacement;
    let effects = update(&mut state, click(), &context);
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::ReplaceInlineCompletionSpan(_))));
}

#[test]
fn completion_mouse_rejects_stale_name_and_geometry() {
    let (mut state, context) = inline_completion_mouse_state();
    let click = || {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
    };
    state.layout.inline_completion.row_hitboxes[1].1 = "removed".into();
    assert!(update(&mut state, click(), &context).is_empty());
    assert!(update(&mut state, click(), &context).is_empty());
    assert_eq!(
        state.completion.as_ref().unwrap().selected_name.as_deref(),
        Some("alpha")
    );
    state.layout.inline_completion = Default::default();
    assert!(!update(&mut state, click(), &context)
        .iter()
        .any(|effect| matches!(effect, Effect::ReplaceInlineCompletionSpan(_))));
}

#[test]
fn completion_mouse_wheel_scrolls_within_candidate_bounds() {
    let (mut state, context) = inline_completion_mouse_state();
    let wheel = |kind| {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind,
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
    };
    for _ in 0..3 {
        assert!(update(&mut state, wheel(MouseEventKind::ScrollDown), &context).is_empty());
    }
    assert_eq!(state.completion.as_ref().unwrap().first_visible_row, 1);
    for _ in 0..3 {
        assert!(update(&mut state, wheel(MouseEventKind::ScrollUp), &context).is_empty());
    }
    assert_eq!(state.completion.as_ref().unwrap().first_visible_row, 0);
}

#[test]
fn completion_mouse_scroll_does_not_steal_help_popup_scroll() {
    let (mut state, context) = inline_completion_mouse_state();
    state.focus = Focus::HelpPopup;
    state.help_popup.help_rendered_lines = vec!["line".to_string(); 20];
    let wheel = TuiEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 2,
        row: 2,
        modifiers: KeyModifiers::NONE,
    });
    update(&mut state, wheel, &context);
    assert_eq!(state.completion.as_ref().unwrap().first_visible_row, 0);
    assert_eq!(state.help_popup.help_scroll_offset, 1);
}

#[test]
fn session_picker_drag_copies_list_and_footer_text() {
    use crate::tui_reducer_state::{SessionChoice, SessionPicker, SessionPickerPhase};
    let mut picker = SessionPicker::loading();
    picker.phase = SessionPickerPhase::Ready;
    picker.choices = vec![SessionChoice {
        session_id: Uuid::from_u128(1),
        title: "alpha".into(),
        last_used_at: "date".into(),
        ..Default::default()
    }];
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::SessionPicker(picker);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(0, 4, 40, 1);
    state.layout.slash_overlay.row_layout = Default::default();
    state.layout.slash_overlay.detail_area = ratatui::layout::Rect::new(0, 7, 40, 1);
    state.layout.slash_overlay.detail_rows = vec!["Turns: 3".into()];
    let mouse = |kind, column, row| {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            column,
            row,
            kind,
            modifiers: KeyModifiers::NONE,
        })
    };
    let left = crossterm::event::MouseButton::Left;
    let mut copy = |from: (u16, u16), to: (u16, u16)| {
        update(
            &mut state,
            mouse(MouseEventKind::Down(left), from.0, from.1),
            &empty_textarea(),
        );
        update(
            &mut state,
            mouse(MouseEventKind::Drag(left), to.0, to.1),
            &empty_textarea(),
        );
        update(
            &mut state,
            mouse(MouseEventKind::Up(left), to.0, to.1),
            &empty_textarea(),
        )
    };
    assert_eq!(
        copy((0, 7), (5, 7)),
        vec![Effect::CopyToClipboard("Turns".into())]
    );
    assert_eq!(
        copy((2, 4), (6, 4)),
        vec![Effect::CopyToClipboard("date".into())]
    );
}

#[test]
fn session_picker_mouse_activates_buttons_and_selects_rows() {
    use crate::tui_reducer_state::{
        SessionAction, SessionChoice, SessionPicker, SessionPickerPhase,
    };
    let mut picker = SessionPicker::loading();
    picker.phase = SessionPickerPhase::Ready;
    picker.choices = (0..3)
        .map(|index| SessionChoice {
            session_id: Uuid::from_u128(index),
            title: "title".into(),
            last_used_at: "date".into(),
            ..Default::default()
        })
        .collect();
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::SessionPicker(picker);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(0, 4, 40, 3);
    state.layout.slash_overlay.resume_action = ratatui::layout::Rect::new(0, 8, 10, 1);
    state.layout.slash_overlay.clone_action = ratatui::layout::Rect::new(14, 8, 9, 1);
    state.layout.slash_overlay.delete_action = ratatui::layout::Rect::new(25, 8, 8, 1);
    let click = |column, row| crossterm::event::MouseEvent {
        column,
        row,
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        modifiers: KeyModifiers::NONE,
    };
    assert_eq!(
        update(&mut state, TuiEvent::Mouse(click(15, 8)), &empty_textarea()),
        vec![Effect::SelectSession {
            source_id: Uuid::from_u128(0),
            action: SessionAction::Clone
        }]
    );
    assert_eq!(
        update(&mut state, TuiEvent::Mouse(click(26, 8)), &empty_textarea()),
        vec![Effect::DeleteSession {
            source_id: Uuid::from_u128(0)
        }]
    );
    let SlashOverlay::SessionPicker(picker) = &mut state.slash_overlay else {
        panic!()
    };
    assert_eq!(picker.phase, SessionPickerPhase::Deleting);
    picker.phase = SessionPickerPhase::Ready;
    picker.action = SessionAction::Clone;
    for (column, row, kind) in [
        (
            2,
            6,
            MouseEventKind::Down(crossterm::event::MouseButton::Left),
        ),
        (2, 6, MouseEventKind::ScrollUp),
    ] {
        let mouse = crossterm::event::MouseEvent {
            column,
            row,
            kind,
            modifiers: KeyModifiers::NONE,
        };
        assert!(update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea()).is_empty());
    }
    let SlashOverlay::SessionPicker(picker) = &mut state.slash_overlay else {
        panic!()
    };
    assert_eq!(picker.action, SessionAction::Clone);
    assert_eq!(picker.selected, 1);
    picker.phase = SessionPickerPhase::Preparing;
    let mouse = crossterm::event::MouseEvent {
        column: 2,
        row: 8,
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        modifiers: KeyModifiers::NONE,
    };
    assert!(update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea()).is_empty());
    let SlashOverlay::SessionPicker(picker) = &state.slash_overlay else {
        panic!()
    };
    assert_eq!(picker.action, SessionAction::Clone);
    assert_eq!(picker.selected, 1);
}

#[test]
fn clarify_choice_click_fills_textarea() {
    let mut state = AppState::new();
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick?".to_string(),
        context: None,
        choices: Some(vec!["alpha".to_string(), "beta".to_string()]),
    };
    // Banner starts at row 5, width 40.
    // Row 5: "Pick?" (question), row 6: "1. alpha" (choices start at content row 1).
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 40, 4);

    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 5,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    let effects_down = update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());
    assert!(effects_down.is_empty(), "mousedown alone must not select");
    assert_eq!(
        state.clarify_banner_state.clarify_choice_mousedown,
        Some((5, 6))
    );

    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 5,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    let effects_up = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());
    assert_eq!(
        effects_up,
        vec![Effect::SetInputText("alpha".to_string())],
        "mouseup at same position must fill textarea with choice text"
    );
    assert!(state
        .clarify_banner_state
        .clarify_choice_mousedown
        .is_none());
}

#[test]
fn wrapped_clarify_choices_select_and_copy_the_visible_rows() {
    let mut state = AppState::new();
    let first = "alpha beta gamma delta epsilon";
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick?".into(),
        context: None,
        choices: Some(vec![first.into(), "second".into()]),
    };
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 20, 6);
    // Rows: question, "1. alpha beta gamma", "   delta epsilon", "2. second".
    for (row, column, expected) in [
        (6, 4, Some(first)),
        (7, 4, Some(first)),
        (8, 4, Some("second")),
        (7, 1, None),
    ] {
        for kind in [
            MouseEventKind::Down(crossterm::event::MouseButton::Left),
            MouseEventKind::Up(crossterm::event::MouseButton::Left),
        ] {
            let effects = update(
                &mut state,
                TuiEvent::Mouse(crossterm::event::MouseEvent {
                    kind,
                    column,
                    row,
                    modifiers: KeyModifiers::NONE,
                }),
                &empty_textarea(),
            );
            if matches!(kind, MouseEventKind::Up(_)) {
                assert_eq!(
                    effects,
                    expected
                        .map(|text| vec![Effect::SetInputText(text.into())])
                        .unwrap_or_default()
                );
            }
        }
    }
    state.clarify_banner_state.clarify_scroll_offset = 2;
    for kind in [
        MouseEventKind::Down(crossterm::event::MouseButton::Left),
        MouseEventKind::Up(crossterm::event::MouseButton::Left),
    ] {
        let effects = update(
            &mut state,
            TuiEvent::Mouse(crossterm::event::MouseEvent {
                kind,
                column: 4,
                row: 5,
                modifiers: KeyModifiers::NONE,
            }),
            &empty_textarea(),
        );
        if matches!(kind, MouseEventKind::Up(_)) {
            assert_eq!(effects, vec![Effect::SetInputText(first.into())]);
        }
    }
    let down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 3,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    let up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 9,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(down), &empty_textarea());
    assert_eq!(
        update(&mut state, TuiEvent::Mouse(up), &empty_textarea()),
        vec![Effect::CopyToClipboard("delta ".into())]
    );
}

#[test]
fn clarify_choice_click_on_blank_area_does_not_select() {
    let mut state = AppState::new();
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick?".to_string(),
        context: None,
        choices: Some(vec!["alpha".to_string()]),
    };
    // Banner at x=0, y=5, width=40.
    // "1. alpha" is 8 chars wide; clicking at col 20 is past the text.
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 40, 3);

    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 20,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());

    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 20,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    let effects_up = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());
    assert!(
        effects_up.is_empty(),
        "click past choice text must not select the choice; got {effects_up:?}"
    );
}

#[test]
fn clarify_choice_click_with_context_offsets_correctly() {
    let mut state = AppState::new();
    // Context is 1 row, spacer is 1 row, question is 1 row → choices start at banner.y + 3.
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick an animal?".to_string(),
        context: Some("Context line.".to_string()),
        choices: Some(vec!["rhino".to_string(), "panda".to_string()]),
    };
    // banner.y = 5, width = 40 → context row 5, context→question spacer row 6,
    // question row 7, choices at 8 and 9.
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 40, 7);

    let click_row = 8u16; // first choice row
    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 3,
        row: click_row,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());

    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 3,
        row: click_row,
        modifiers: KeyModifiers::NONE,
    };
    let effects_up = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());
    assert_eq!(
        effects_up,
        vec![Effect::SetInputText("rhino".to_string())],
        "click on first choice row with context present must select first choice"
    );
}

#[test]
fn clarify_choice_click_with_scroll_offset_selects_correct_choice() {
    let mut state = AppState::new();
    // context "line one\nline two" → 1 rendered line (soft break joins)
    // context→question spacer = 1 row
    // question "Pick?" → 1 rendered line
    // choices start at content row 3.
    // With scroll_offset=3 the banner top shows the first choice at visual row banner.y.
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick?".to_string(),
        context: Some("line one\nline two".to_string()),
        choices: Some(vec!["alpha".to_string(), "beta".to_string()]),
    };
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 40, 2);
    state.clarify_banner_state.clarify_scroll_offset = 3; // scrolled so first choice is at visual top

    let click_row = 5u16; // banner.y — visually the first choice
    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 3,
        row: click_row,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());

    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 3,
        row: click_row,
        modifiers: KeyModifiers::NONE,
    };
    let effects_up = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());
    assert_eq!(
        effects_up,
        vec![Effect::SetInputText("alpha".to_string())],
        "click at visual top of scrolled banner must resolve to first choice"
    );
}

#[test]
fn clarify_choice_drag_copies_text_to_clipboard() {
    let mut state = AppState::new();
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick?".to_string(),
        context: None,
        choices: Some(vec!["alpha".to_string(), "beta".to_string()]),
    };
    // Row 5: "Pick?", row 6: "1. alpha", row 7: "2. beta".
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 40, 4);

    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 5,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());

    // Drag to a different column — simulates text selection.
    let mouse_drag = crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(crossterm::event::MouseButton::Left),
        column: 15,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_drag), &empty_textarea());
    assert_eq!(
        state.clarify_banner_state.clarify_banner_drag_end,
        Some((15, 6))
    );

    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 15,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    let effects_up = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());
    assert!(
        effects_up.contains(&Effect::CopyToClipboard("pha".to_string())),
        "drag must copy selected banner text (trimmed to dragged column range) to clipboard"
    );
    assert!(state
        .clarify_banner_state
        .clarify_choice_mousedown
        .is_none());
    assert!(state.clarify_banner_state.clarify_banner_drag_end.is_none());
}

#[test]
fn clarify_choice_multiline_drag_copies_trimmed_text() {
    let mut state = AppState::new();
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick?".to_string(),
        context: None,
        choices: Some(vec!["alpha".to_string(), "beta".to_string()]),
    };
    // Banner at x=0, y=5, width=40.
    // Row 5: "Pick?" (question), row 6: "1. alpha", row 7: "2. beta"
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 40, 4);

    // Drag starts at col=4, row=6 ("1. alpha"[4..] = "lpha") and ends
    // at col=7, row=7 ("2. beta"[0..7] = "2. beta").
    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 4,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());

    let mouse_drag = crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(crossterm::event::MouseButton::Left),
        column: 7,
        row: 7,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_drag), &empty_textarea());

    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 7,
        row: 7,
        modifiers: KeyModifiers::NONE,
    };
    let effects_up = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());
    assert!(
            effects_up.contains(&Effect::CopyToClipboard("lpha\n2. beta".to_string())),
            "multiline drag must copy first line trimmed from start col, last line trimmed to end col; got {effects_up:?}"
        );
}

/// Clarify banner fixture whose Markdown question wraps differently at the
/// rendered text width (banner width - 1, which reserves the scroll-indicator
/// column) than at the full banner width. On a narrow terminal this makes the
/// click/drag row mapping disagree with the rows actually drawn.
fn narrow_wrapping_clarify_state() -> AppState {
    let question = "aaaaa bbbbb";
    assert_eq!(
        crate::markdown::render_markdown(question, 10).len(),
        2,
        "fixture must wrap to two rows at the rendered width"
    );
    assert_eq!(
        crate::markdown::render_markdown(question, 11).len(),
        1,
        "fixture must fit on one row at the full banner width"
    );
    let mut state = AppState::new();
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: question.to_string(),
        context: None,
        choices: Some(vec!["alpha".to_string(), "beta".to_string()]),
    };
    // Rendered rows: 5 "aaaaa", 6 "bbbbb", 7 "1. alpha", 8 "2. beta".
    state.layout.clarify_banner = ratatui::layout::Rect::new(0, 5, 11, 5);
    state
}

#[test]
fn narrow_clarify_banner_click_selects_the_choice_drawn_under_the_cursor() {
    let mut state = narrow_wrapping_clarify_state();
    let mouse = |kind, column, row| {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    let button = MouseEventKind::Down(crossterm::event::MouseButton::Left);
    update(&mut state, mouse(button, 3, 7), &empty_textarea());
    let effects = update(
        &mut state,
        mouse(
            MouseEventKind::Up(crossterm::event::MouseButton::Left),
            3,
            7,
        ),
        &empty_textarea(),
    );
    assert_eq!(
        effects,
        vec![Effect::SetInputText("alpha".to_string())],
        "click on the visible \"1. alpha\" row must fill the first choice, not the wrapped neighbor"
    );
}

#[test]
fn narrow_clarify_banner_drag_copies_the_text_drawn_on_the_selected_row() {
    let mut state = narrow_wrapping_clarify_state();
    let mouse = |kind, column, row| {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    let button = crossterm::event::MouseButton::Left;
    update(
        &mut state,
        mouse(MouseEventKind::Down(button), 0, 7),
        &empty_textarea(),
    );
    update(
        &mut state,
        mouse(MouseEventKind::Drag(button), 8, 7),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        mouse(MouseEventKind::Up(button), 8, 7),
        &empty_textarea(),
    );
    assert_eq!(
        effects,
        vec![Effect::CopyToClipboard("1. alpha".to_string())],
        "drag across the visible \"1. alpha\" row must copy that text, not another row's text"
    );
}

#[test]
fn mouse_click_on_scrollbar_respects_help_and_slash_overlay_priority() {
    for help_popup in [false, true] {
        let mut state = AppState::new();
        state.conversation.scroll_offset = 50;
        state.conversation.scroll_locked = false;
        state.layout.chat_scrollbar = crate::tui_reducer_state::ChatScrollbarLayout {
            rect: ratatui::layout::Rect::new(79, 3, 1, 7),
            maximum_scroll_offset: 100,
        };
        if help_popup {
            state.focus = Focus::HelpPopup;
            state.layout.help_popup.rect = ratatui::layout::Rect::new(10, 2, 30, 8);
        } else {
            state.slash_overlay = SlashOverlay::Suggestions {
                choices: Vec::new(),
                selected: 0,
            };
            state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(70, 2, 10, 8);
        }
        let effects = update(
            &mut state,
            TuiEvent::Mouse(crossterm::event::MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: 79,
                row: 3,
                modifiers: KeyModifiers::NONE,
            }),
            &empty_textarea(),
        );
        assert!(effects.is_empty());
        assert_eq!(state.conversation.scroll_offset, 50);
        assert!(!state.conversation.scroll_locked);
        assert!(!state.conversation.chat_drag_active);
        if help_popup {
            assert_eq!(state.focus, Focus::MainInput);
        } else {
            assert_eq!(state.slash_overlay_drag_start, Some((79, 3)));
        }
    }
}

#[test]
fn mouse_scroll_up_in_chat_area_decrements_scroll_offset() {
    let mut state = AppState::new();
    state.conversation.scroll_offset = 5;
    state.conversation.scroll_locked = false;
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 10,
        row: 10,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());
    assert_eq!(state.conversation.scroll_offset, 4);
}

#[test]
fn mouse_scroll_over_model_picker_moves_picker_selection_instead_of_chat() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: (0..3)
            .map(|index| ModelChoice {
                configured: None,
                configuration_warnings: Vec::new(),
                reasoning_options: crate::llm::ReasoningEffortOptions::default(),
                label: crate::tui_reducer_state::ChoiceLabel {
                    identity: format!("stub/model-{index}"),
                    details: Vec::new(),
                },
                initial_reasoning_effort: None,
                selection: ProviderModelOption {
                    context_length_override: None,
                    max_output_tokens_override: None,
                    provider_connection: "stub".to_string(),
                    model: crate::llm::ModelInfo {
                        pricing: None,
                        score: None,
                        reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                        id: format!("model-{index}"),
                        context_length: None,
                        max_output_tokens: None,
                        reasoning_efforts: None,
                        reasoning_default: None,
                        input_modalities: None,
                    },
                    reasoning_effort: None,
                },
                is_active: false,
                engine_name: None,
                catalog_context_length: None,
                selection_target: None,
                selection_preview_error: None,
                favorite_rank: None,
            })
            .collect(),
        filter: String::new(),
        selected: 0,
    };
    state.conversation.scroll_offset = 5;
    state.conversation.scroll_locked = false;
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 10,
        row: 10,
        modifiers: KeyModifiers::NONE,
    };

    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("model-1")
    );
    assert_eq!(
        state.conversation.scroll_offset, 5,
        "scrolling the model picker must not move the chat"
    );
}

#[test]
fn mouse_click_on_model_picker_entry_selects_without_switching() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![model_choice("model-0"), model_choice("model-1")],
        filter: String::new(),
        selected: 0,
    };
    // With the input at row 10, the picker renders the "Models" header at
    // row 6 and its entries at rows 7 and 8.
    state.layout.input_area.rect = ratatui::layout::Rect::new(0, 10, 40, 2);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 6, 37, 3);
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 5,
        row: 8,
        modifiers: KeyModifiers::NONE,
    };

    let effects = update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("model-1")
    );
    assert!(
        effects.is_empty(),
        "clicking a model row must select it without confirming the switch: {effects:?}"
    );
}

#[test]
fn mouse_click_in_model_parameter_popup_selects_rows_and_steps_values_by_glyph() {
    use crate::tui_reducer_state::{ParameterField, ParameterGlyphHit};
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![model_choice("model-0")],
        filter: String::new(),
        selected: 0,
    };
    state.open_model_parameters();
    let output_row = state
        .model_parameters_mut()
        .and_then(|edit| {
            edit.fields
                .iter()
                .position(|field| *field == ParameterField::MaxOutputTokens)
        })
        .expect("max output tokens row");
    state.layout.input_area.rect = ratatui::layout::Rect::new(0, 10, 40, 2);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 5, 37, 4);
    state.layout.slash_overlay.parameter_glyphs = vec![ParameterGlyphHit {
        area: ratatui::layout::Rect::new(30, 5 + output_row as u16, 1, 1),
        row: output_row,
        delta: 1,
    }];
    let click = |column: u16, row: u16| crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };

    update(
        &mut state,
        TuiEvent::Mouse(click(5, 5 + output_row as u16)),
        &empty_textarea(),
    );
    assert_eq!(state.model_parameters_mut().unwrap().cursor, output_row);
    assert_eq!(
        state.model_parameters_mut().unwrap().max_output_tokens,
        None
    );

    update(
        &mut state,
        TuiEvent::Mouse(click(30, 5 + output_row as u16)),
        &empty_textarea(),
    );
    assert_eq!(
        state.model_parameters_mut().unwrap().max_output_tokens,
        Some(1000)
    );
}

#[test]
fn mouse_click_on_model_parameter_apply_button_confirms_the_switch() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![model_choice("model-0")],
        filter: String::new(),
        selected: 0,
    };
    state.open_model_parameters();
    let apply_row = state
        .model_parameters_mut()
        .unwrap()
        .fields
        .iter()
        .position(|field| *field == crate::tui_reducer_state::ParameterField::Apply)
        .unwrap();
    state.layout.input_area.rect = ratatui::layout::Rect::new(0, 10, 40, 2);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 5, 37, 4);
    state.layout.slash_overlay.parameter_buttons = vec![(
        ratatui::layout::Rect::new(3, 5 + apply_row as u16, 10, 1),
        apply_row,
    )];
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 5,
        row: 5 + apply_row as u16,
        modifiers: KeyModifiers::NONE,
    };

    let effects = update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert!(!effects.is_empty(), "Apply must switch to the model");
    assert!(
        !matches!(
            state.slash_overlay,
            SlashOverlay::ModelPicker {
                parameters: Some(_),
                ..
            }
        ),
        "the parameter popup must close"
    );
}

#[test]
fn mouse_click_beside_a_wrapped_button_focuses_the_entry_of_that_row() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![model_choice("model-0")],
        filter: String::new(),
        selected: 0,
    };
    state.open_model_parameters();
    state.layout.input_area.rect = ratatui::layout::Rect::new(0, 10, 40, 2);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 5, 37, 4);
    // Rendered row 1 shows entry 0, as when an earlier row is a wrapped group.
    state.layout.slash_overlay.parameter_row_entries = vec![1, 0];
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 30,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };

    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert_eq!(state.model_parameters_mut().unwrap().cursor, 0);
}

#[test]
fn slash_overlay_model_drag_copies_the_filtered_model_label() {
    let model_choice = |label: &str, provider_connection: &str, model_id: &str| ModelChoice {
        configured: None,
        configuration_warnings: Vec::new(),
        reasoning_options: crate::llm::ReasoningEffortOptions::default(),
        label: crate::tui_reducer_state::ChoiceLabel {
            identity: label.to_string(),
            details: Vec::new(),
        },
        initial_reasoning_effort: None,
        catalog_context_length: None,
        selection: ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: provider_connection.to_string(),
            model: crate::llm::ModelInfo {
                pricing: None,
                score: None,
                max_output_tokens: None,
                reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                id: model_id.to_string(),
                context_length: None,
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
    };
    let expected_text = "provider/provider-model";
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![
            model_choice("engine/engine-model", "engine", "engine-model"),
            model_choice(expected_text, "provider", "provider-model"),
        ],
        filter: "provider".to_string(),
        selected: 0,
    };
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 6, 37, 2);

    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 3,
            row: 7,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Drag(crossterm::event::MouseButton::Left),
            column: 3 + expected_text.chars().count() as u16,
            row: 7,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
            column: 3 + expected_text.chars().count() as u16,
            row: 7,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );

    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::CopyToClipboard(text) if text == expected_text
        )),
        "dragging a filtered model row must copy its rendered label: {effects:?}"
    );
}

#[test]
fn slash_overlay_drag_emits_copy_to_clipboard_effect() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::Suggestions {
        choices: vec![crate::slash_command::SLASH_COMMANDS[1]],
        selected: 0,
    };
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 7, 37, 1);

    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 3,
        row: 7,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());

    let mouse_drag = crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(crossterm::event::MouseButton::Left),
        column: 9,
        row: 7,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_drag), &empty_textarea());

    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 9,
        row: 7,
        modifiers: KeyModifiers::NONE,
    };
    let effects = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());

    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::CopyToClipboard(text) if text == "/model")),
        "dragging slash-command text must copy the selected range: {effects:?}"
    );
}

#[test]
fn slash_overlay_drag_uses_the_scrolled_content_row() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::Suggestions {
        choices: crate::slash_command::SLASH_COMMANDS.to_vec(),
        selected: 0,
    };
    state.layout.slash_overlay = crate::tui_reducer_state::SlashOverlayLayout {
        content_area: ratatui::layout::Rect::new(1, 5, 37, 2),
        first_visible_row: 1,
        ..Default::default()
    };

    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 3,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Drag(crossterm::event::MouseButton::Left),
            column: 9,
            row: 6,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
            column: 9,
            row: 6,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );

    let expected_first_line = format!(
        "{:<8} {}",
        crate::slash_command::SLASH_COMMANDS[1].name,
        crate::slash_command::SLASH_COMMANDS[1].description
    );
    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::CopyToClipboard(text)
                if text == &format!("{expected_first_line}\n/compa")
        )),
        "a scrolled drag must map to the visible overlay rows: {effects:?}"
    );
}

#[test]
fn mouse_scroll_over_header_bubble_scrolls_the_header_not_the_chat_area() {
    let mut state = AppState::new();
    state.layout.header_bubble = ratatui::layout::Rect::new(0, 0, 40, 4);
    state.subagent_view.header_bubble_scroll_offset = 2;
    state.conversation.scroll_offset = 5;
    state.conversation.scroll_locked = false;
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 10,
        row: 2,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());
    assert_eq!(state.subagent_view.header_bubble_scroll_offset, 3);
    assert_eq!(
        state.conversation.scroll_offset, 5,
        "scroll over the header must not also move the chat area"
    );
}

#[test]
fn click_on_header_bubble_toggles_its_collapsed_state() {
    use crate::tui_reducer_state::ToolCallState;

    let mut state = AppState::new();
    let bubble_id = Uuid::new_v4();
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: bubble_id,
        name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
        state: Box::new(ToolCallState::Running {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            progress_arguments: vec![],
        }),
        collapsed: false,
    });
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id,
        agent_type: "reviewer".to_string(),
        task: "look into flaky test".to_string(),
        label: "Investigate flaky test".to_string(),
    });
    state.switch_to_subagent_view(run_id);
    state.layout.header_bubble = ratatui::layout::Rect::new(0, 0, 40, 4);
    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 5,
        row: 1,
        modifiers: KeyModifiers::NONE,
    };

    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());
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
        matches!(&state.chat_entries[0], ChatEntry::ToolBubble { collapsed, .. } if *collapsed),
        "click on the header bubble must toggle the real root bubble's collapsed state"
    );
}

#[test]
fn drag_on_header_bubble_copies_text_without_toggling_collapse() {
    use crate::tui_reducer_state::ToolCallState;

    let mut state = AppState::new();
    let bubble_id = Uuid::new_v4();
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: bubble_id,
        name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
        state: Box::new(ToolCallState::Running {
            arguments: serde_json::json!({
                "agent_type": "reviewer",
                "task": "inspect this task"
            }),
            content_sections: vec![],
            title_arguments: vec![
                ("agent_type".to_string(), serde_json::json!("reviewer")),
                ("task".to_string(), serde_json::json!("inspect this task")),
            ],
            progress_arguments: vec![],
        }),
        collapsed: false,
    });
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id,
        agent_type: "reviewer".to_string(),
        task: "inspect this task".to_string(),
        label: "Inspect task".to_string(),
    });
    state.switch_to_subagent_view(run_id);
    render_app_state_buffer(&mut state);
    let task_line = state
        .subagent_view
        .header_rendered_lines
        .iter()
        .position(|line| line.contains("inspect this task"))
        .expect("rendered header must contain the task");
    let task_column = state.subagent_view.header_rendered_line_prefix_widths[task_line];
    let task_text_column = state.subagent_view.header_rendered_lines[task_line]
        .find("inspect")
        .expect("rendered header must contain the selected word");
    let task_row = state.layout.header_bubble.y + task_line as u16;
    let selection_start = state.layout.header_bubble.x + (task_column + task_text_column) as u16;
    let selection_end = selection_start + "inspect".chars().count() as u16;

    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: selection_start,
            row: task_row,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    assert!(
        matches!(&state.chat_entries[0], ChatEntry::ToolBubble { collapsed, .. } if !*collapsed),
        "header mouse-down must not toggle collapse before the drag is resolved"
    );

    update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Drag(crossterm::event::MouseButton::Left),
            column: selection_end,
            row: task_row,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    let rendered = render_app_state_buffer(&mut state);
    assert_eq!(
        rendered
            .cell((selection_start, task_row))
            .expect("selected header cell")
            .style()
            .bg,
        Some(crate::theme::chat_selection_bg()),
        "the selected header range must be highlighted"
    );
    let effects = update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
            column: selection_end,
            row: task_row,
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );

    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::CopyToClipboard(text) if text == "inspect")),
        "header drag must copy its selected text: {effects:?}"
    );
    assert!(
        matches!(&state.chat_entries[0], ChatEntry::ToolBubble { collapsed, .. } if !*collapsed),
        "a non-empty header drag must not toggle collapse"
    );
    assert!(!state.subagent_view.header_drag_active);
}

#[test]
fn click_outside_header_bubble_does_not_toggle_it() {
    use crate::tui_reducer_state::ToolCallState;

    let mut state = AppState::new();
    let bubble_id = Uuid::new_v4();
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: bubble_id,
        name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
        state: Box::new(ToolCallState::Running {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            progress_arguments: vec![],
        }),
        collapsed: false,
    });
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id,
        agent_type: "reviewer".to_string(),
        task: "look into flaky test".to_string(),
        label: "Investigate flaky test".to_string(),
    });
    state.switch_to_subagent_view(run_id);
    state.layout.header_bubble = ratatui::layout::Rect::new(0, 0, 40, 4);
    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 5,
        row: 10,
        modifiers: KeyModifiers::NONE,
    };

    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());

    assert!(
        matches!(&state.chat_entries[0], ChatEntry::ToolBubble { collapsed, .. } if !*collapsed),
        "click below the header bubble must not toggle it"
    );
}

#[test]
fn mouse_click_outside_help_popup_closes_modal() {
    let mut state = AppState::new();
    state.focus = Focus::HelpPopup;
    // layout.help_popup.rect is default (0,0,0,0), so any click is "outside".
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 50,
        row: 20,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());
    assert_eq!(state.focus, Focus::MainInput);
}

#[test]
fn chat_drag_mouse_up_emits_copy_to_clipboard_effect() {
    // The Presenter must emit CopyToClipboard so the Driver can handle the
    // I/O without the test touching the OS clipboard.
    let mut state = AppState::new();
    state.conversation.chat_drag_active = true;
    state.conversation.chat_rendered_lines = vec!["hello world".to_string()];
    state.conversation.chat_selection = Some(ChatSelection {
        anchor_line: 0,
        anchor_col: 0,
        cursor_line: 0,
        cursor_col: 5,
    });
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 5,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    let effects = update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::CopyToClipboard(t) if t == "hello")),
        "expected CopyToClipboard(\"hello\"), got {effects:?}"
    );
    assert!(
        !state.conversation.chat_drag_active,
        "drag should be cleared"
    );
}

#[test]
fn help_popup_drag_mouse_up_emits_copy_to_clipboard_effect() {
    let mut state = AppState::new();
    state.focus = Focus::HelpPopup;
    state.layout.help_popup.rect = ratatui::layout::Rect::new(8, 3, 24, 6);
    state.layout.help_popup.content_area = ratatui::layout::Rect::new(10, 5, 20, 3);
    state.help_popup.help_rendered_lines = vec!["hello world".to_string()];

    let mouse_down = crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: 10,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_down), &empty_textarea());
    let mouse_drag = crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(crossterm::event::MouseButton::Left),
        column: 15,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse_drag), &empty_textarea());
    let mouse_up = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 15,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    let effects = update(&mut state, TuiEvent::Mouse(mouse_up), &empty_textarea());

    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::CopyToClipboard(text) if text == "hello")),
        "expected CopyToClipboard(\"hello\"), got {effects:?}"
    );
    assert!(
        !state.help_popup.help_drag_active,
        "help popup drag should be cleared"
    );
}

#[test]
fn status_popup_drag_selects_text_and_copies_it_on_release() {
    let mut state = AppState::new();
    state.focus = Focus::StatusPopup;
    state.layout.status_popup.rect = ratatui::layout::Rect::new(8, 3, 24, 6);
    state.layout.status_popup.content_area = ratatui::layout::Rect::new(10, 5, 20, 3);
    state.status_popup.rendered_lines = vec!["first".to_string(), "hello world".to_string()];
    state.status_popup.scroll_offset = 1;
    let mouse = |kind, column| crossterm::event::MouseEvent {
        kind,
        column,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    let left = crossterm::event::MouseButton::Left;
    update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Down(left), 10)),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Drag(left), 15)),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Up(left), 15)),
        &empty_textarea(),
    );

    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::CopyToClipboard(text) if text == "hello")),
        "expected CopyToClipboard(\"hello\"), got {effects:?}"
    );
    assert!(!state.status_popup.drag_active);
    assert!(
        state.show_status_popup(),
        "a drag inside keeps the popup open"
    );
}

#[test]
fn board_popup_drag_selects_text_and_copies_it_on_release() {
    let mut state = AppState::new();
    state.focus = Focus::BoardPopup;
    state.layout.board_popup.rect = ratatui::layout::Rect::new(8, 3, 24, 6);
    state.layout.board_popup.content_area = ratatui::layout::Rect::new(10, 5, 20, 3);
    state.board_popup.rendered_lines = vec!["first".to_string(), "hello world".to_string()];
    state.board_popup.scroll_offset = 1;
    let mouse = |kind, column, row| crossterm::event::MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    let left = crossterm::event::MouseButton::Left;
    update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Down(left), 10, 5)),
        &empty_textarea(),
    );
    update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Drag(left), 15, 5)),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Up(left), 15, 5)),
        &empty_textarea(),
    );

    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::CopyToClipboard(text) if text == "hello")),
        "expected CopyToClipboard(\"hello\"), got {effects:?}"
    );
    assert!(!state.board_popup.drag_active);
    assert!(matches!(state.focus, Focus::BoardPopup), "popup stays open");

    // A click on the popup border clears the selection; one outside closes.
    update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Down(left), 8, 3)),
        &empty_textarea(),
    );
    assert!(state.board_popup.selection.is_none());
    update(
        &mut state,
        TuiEvent::Mouse(mouse(MouseEventKind::Down(left), 0, 0)),
        &empty_textarea(),
    );
    assert!(!matches!(state.focus, Focus::BoardPopup));
}

#[test]
fn received_agent_message_title_and_border_click_toggle_the_body() {
    let mut state = AppState::new();
    state.push_agent_message_to(None, "parent".into(), String::new(), "message".into());
    let id = match &state.chat_entries[0] {
        ChatEntry::AgentMessage { id, .. } => *id,
        _ => panic!("expected agent message"),
    };
    state.conversation.bubble_title_rows = vec![(0, 2, id)];
    state.conversation.chat_rendered_lines = vec!["title".into(), "body".into(), String::new()];
    for (line, column, expected) in [(0, 3, false), (1, 0, true)] {
        state.conversation.chat_drag_active = true;
        state.conversation.chat_selection = Some(ChatSelection {
            anchor_line: line,
            anchor_col: column,
            cursor_line: line,
            cursor_col: column,
        });
        let event = crossterm::event::MouseEvent {
            kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
            column: column as u16,
            row: line as u16,
            modifiers: KeyModifiers::NONE,
        };
        update(&mut state, TuiEvent::Mouse(event), &empty_textarea());
        assert!(
            matches!(&state.chat_entries[0], ChatEntry::AgentMessage { collapsed, .. } if *collapsed == expected)
        );
    }
}

#[test]
fn selecting_received_agent_message_copies_without_toggling() {
    let mut state = AppState::new();
    state.tui_config.auto_expand_inter_agent_messages = true;
    state.push_agent_message_to(None, "parent".into(), String::new(), "message".into());
    let id = match &state.chat_entries[0] {
        ChatEntry::AgentMessage { id, .. } => *id,
        _ => panic!("expected agent message"),
    };
    state.conversation.bubble_title_rows = vec![(0, 1, id)];
    state.conversation.chat_rendered_lines = vec!["title".into(), "message".into()];
    state.conversation.chat_drag_active = true;
    state.conversation.chat_selection = Some(ChatSelection {
        anchor_line: 1,
        anchor_col: 0,
        cursor_line: 1,
        cursor_col: 7,
    });
    let event = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 7,
        row: 1,
        modifiers: KeyModifiers::NONE,
    };
    let effects = update(&mut state, TuiEvent::Mouse(event), &empty_textarea());
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::CopyToClipboard(text) if text == "message")));
    assert!(matches!(
        &state.chat_entries[0],
        ChatEntry::AgentMessage {
            collapsed: false,
            ..
        }
    ));
}

#[test]
fn click_on_thinking_bubble_title_row_toggles_collapsed() {
    let mut state = AppState::new();
    state.chat_entries.push(ChatEntry::ThinkingMessage {
        text: "reasoning".to_string(),
        collapsed: true,
        duration: std::time::Duration::from_secs(1),
    });
    // (start_row=0, end_row=2, entry_index=0) — title row is start (no
    // top-padding row separates the bubble start from its title).
    state.conversation.thinking_title_rows = vec![(0, 2, 0)];
    state.conversation.chat_drag_active = true;
    state.conversation.chat_rendered_lines = vec![String::new(), String::new(), String::new()];
    // A zero-width selection at the title row is a plain click, not a drag.
    state.conversation.chat_selection = Some(ChatSelection {
        anchor_line: 0,
        anchor_col: 3,
        cursor_line: 0,
        cursor_col: 3,
    });
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 3,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert!(matches!(
        &state.chat_entries[0],
        ChatEntry::ThinkingMessage { collapsed, .. } if !*collapsed
    ));
}

#[test]
fn click_on_streaming_thinking_bubble_title_row_toggles_partial_collapsed() {
    let mut state = AppState::new();
    state.turn_buffer.partial_thinking_text = "pondering...".to_string();
    state.turn_buffer.partial_thinking_collapsed = false;
    // (start_row=0, end_row=2, sentinel index) — title row is start (no
    // top-padding row separates the bubble start from its title).
    state.conversation.thinking_title_rows = vec![(
        0,
        2,
        crate::tui_reducer_state::STREAMING_THINKING_ENTRY_INDEX,
    )];
    state.conversation.chat_drag_active = true;
    state.conversation.chat_rendered_lines = vec![String::new(), String::new(), String::new()];
    // A zero-width selection at the title row is a plain click, not a drag.
    state.conversation.chat_selection = Some(ChatSelection {
        anchor_line: 0,
        anchor_col: 3,
        cursor_line: 0,
        cursor_col: 3,
    });
    let mouse = crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(crossterm::event::MouseButton::Left),
        column: 3,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert!(state.turn_buffer.partial_thinking_collapsed);
}

#[test]
fn single_click_on_spawn_bubble_title_toggles_collapsed_not_drill_in() {
    // A single click must behave exactly like every other bubble
    // (collapse/expand) — drilling in requires a second, fast click. The
    // toggle itself is deferred until the double-click window expires
    // (see `BubbleClickWindowExpired`) so bubble layout stays stable
    // while a confirming second click could still arrive.
    let mut state = AppState::new();
    let bubble_id = Uuid::new_v4();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id,
        agent_type: "reviewer".to_string(),
        task: "look into flaky test".to_string(),
        label: "Investigate flaky test".to_string(),
    });
    let mouse = spawn_bubble_click_fixture(&mut state, bubble_id);

    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert_eq!(state.active_view, ConversationView::Root);
    assert!(matches!(
        &state.chat_entries[0],
        ChatEntry::ToolBubble { collapsed, .. } if !*collapsed
    ));
    assert!(state.last_bubble_click.is_some());

    // The window expires with no confirming second click — now the
    // deferred toggle commits.
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::BubbleClickWindowExpired),
        &empty_textarea(),
    );

    assert!(matches!(
        &state.chat_entries[0],
        ChatEntry::ToolBubble { collapsed, .. } if *collapsed
    ));
    assert!(state.last_bubble_click.is_none());
}

#[test]
fn double_click_on_spawn_bubble_title_drills_into_subagent_view() {
    let mut state = AppState::new();
    let bubble_id = Uuid::new_v4();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id,
        agent_type: "reviewer".to_string(),
        task: "look into flaky test".to_string(),
        label: "Investigate flaky test".to_string(),
    });
    let mouse = spawn_bubble_click_fixture(&mut state, bubble_id);

    // First click: arms double-click detection, defers the toggle.
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());
    // A zero-width selection at the title row is a plain click, not a drag.
    state.conversation.chat_drag_active = true;
    state.conversation.chat_selection = Some(ChatSelection {
        anchor_line: 0,
        anchor_col: 3,
        cursor_line: 0,
        cursor_col: 3,
    });
    // Second click, same bubble, well within the double-click window.
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { run_id: r, .. } if r == run_id
    ));
    // The deferred toggle from the first click must not have committed —
    // the bubble was never collapsed, since the pair resolved as a
    // drill-in instead.
    assert!(matches!(
        &state.chat_entries[0],
        ChatEntry::ToolBubble { collapsed, .. } if !*collapsed
    ));
}

#[test]
fn double_click_on_finished_spawn_bubble_still_drills_in_via_subagent_conversations() {
    // Once the subagent finishes, `running_subagent` is cleared but its entry
    // in `subagent_conversations` survives — the bubble must still be
    // drillable.
    let mut state = AppState::new();
    let bubble_id = Uuid::new_v4();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id,
        agent_type: "reviewer".to_string(),
        task: "look into flaky test".to_string(),
        label: "Investigate flaky test".to_string(),
    });
    state.running_subagents.clear();
    let mouse = spawn_bubble_click_fixture(&mut state, bubble_id);

    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());
    state.conversation.chat_drag_active = true;
    state.conversation.chat_selection = Some(ChatSelection {
        anchor_line: 0,
        anchor_col: 3,
        cursor_line: 0,
        cursor_col: 3,
    });
    update(&mut state, TuiEvent::Mouse(mouse), &empty_textarea());

    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { run_id: r, .. } if r == run_id
    ));
}

use crossterm::event::MouseButton;

fn overlay_mouse(kind: MouseEventKind, column: u16, row: u16) -> TuiEvent {
    TuiEvent::Mouse(crossterm::event::MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

/// A visible list with a two-row footer below it, as `/models` draws it.
fn state_with_overlay_footer() -> AppState {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::Suggestions {
        choices: crate::slash_command::SLASH_COMMANDS.to_vec(),
        selected: 0,
    };
    state.layout.slash_overlay = crate::tui_reducer_state::SlashOverlayLayout {
        content_area: ratatui::layout::Rect::new(1, 5, 37, 2),
        detail_area: ratatui::layout::Rect::new(1, 10, 37, 2),
        detail_rows: vec![
            "Compaction effect: shared engine".to_string(),
            "second line".to_string(),
        ],
        ..Default::default()
    };
    state
}

#[test]
fn slash_overlay_footer_drag_copies_the_displayed_footer_text() {
    let mut state = state_with_overlay_footer();

    update(
        &mut state,
        overlay_mouse(MouseEventKind::Down(MouseButton::Left), 1, 10),
        &empty_textarea(),
    );
    update(
        &mut state,
        overlay_mouse(MouseEventKind::Drag(MouseButton::Left), 7, 11),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        overlay_mouse(MouseEventKind::Up(MouseButton::Left), 7, 11),
        &empty_textarea(),
    );

    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::CopyToClipboard(text)
                if text == "Compaction effect: shared engine\nsecond"
        )),
        "footer drag must copy the displayed footer text: {effects:?}"
    );
    assert!(
        !state.conversation.chat_drag_active,
        "a footer press must not start a chat selection underneath the popup"
    );
}

#[test]
fn slash_overlay_footer_drag_is_clamped_to_the_footer() {
    let mut state = state_with_overlay_footer();

    update(
        &mut state,
        overlay_mouse(MouseEventKind::Down(MouseButton::Left), 1, 10),
        &empty_textarea(),
    );
    // Dragging up into the list must not extend the footer selection there.
    update(
        &mut state,
        overlay_mouse(MouseEventKind::Drag(MouseButton::Left), 4, 2),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        overlay_mouse(MouseEventKind::Up(MouseButton::Left), 4, 2),
        &empty_textarea(),
    );

    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::CopyToClipboard(text) if text == "Com"
        )),
        "footer selection must stay in the footer: {effects:?}"
    );
}

fn left_click(column: u16, row: u16) -> TuiEvent {
    TuiEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

#[test]
fn clarify_buttons_answer_with_the_text_or_cancel() {
    for (click_ok, column) in [(true, 1), (false, 7)] {
        let mut state = AppState::new();
        let clarify_id = Uuid::new_v4();
        state.mode = TuiMode::ClarifyPending {
            id: clarify_id,
            question: "Pick one".to_string(),
            context: None,
            choices: None,
        };
        state.layout.clarify_ok_button = ratatui::layout::Rect::new(0, 10, 5, 1);
        state.layout.clarify_cancel_button = ratatui::layout::Rect::new(6, 10, 5, 1);
        let effects = update(
            &mut state,
            left_click(column, 10),
            &textarea_with("my answer"),
        );
        assert_eq!(state.mode, TuiMode::Pending);
        if click_ok {
            assert_eq!(
                effects,
                [
                    Effect::AnswerClarify {
                        id: clarify_id,
                        answer: "my answer".to_string(),
                    },
                    Effect::ClearTextarea,
                    Effect::RestoreSlashOverlay,
                ]
            );
        } else {
            assert_eq!(
                effects,
                [
                    Effect::AbortClarify { id: clarify_id },
                    Effect::RestoreSlashOverlay
                ]
            );
        }
    }
}

#[test]
fn back_button_click_returns_from_a_subagent_view_to_the_root() {
    let mut state = AppState::new();
    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);
    state.layout.subagent_back_button = ratatui::layout::Rect::new(0, 0, 10, 1);
    update(&mut state, left_click(3, 0), &empty_textarea());
    assert_eq!(state.active_view, ConversationView::Root);
}

#[test]
fn agents_popup_mouse_click_selects_double_click_activates_outside_closes() {
    use crate::tui_reducer_state::{AgentRowKey, SubagentRunInfo};
    use ratatui::layout::Rect;
    let mouse_at = |column: u16, row: u16| {
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    let mut state = AppState::new();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "default".to_string(),
        task: "task".to_string(),
        label: "label".to_string(),
    });
    state.open_agents_popup();
    state.layout.agents_popup.rect = Rect::new(10, 5, 40, 4);
    state.layout.agents_popup.row_hitboxes = vec![
        (Rect::new(11, 6, 38, 1), AgentRowKey::Root),
        (Rect::new(11, 7, 38, 1), AgentRowKey::Run(run_id)),
    ];

    update(&mut state, mouse_at(20, 7), &empty_textarea());
    assert!(state.show_agents_popup());
    update(&mut state, mouse_at(20, 7), &empty_textarea());
    assert!(!state.show_agents_popup());
    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { run_id: id, .. } if id == run_id
    ));

    state.open_agents_popup();
    update(&mut state, mouse_at(0, 0), &empty_textarea());
    assert!(!state.show_agents_popup());
}

fn model_choice(model_id: &str) -> ModelChoice {
    ModelChoice {
        configured: None,
        configuration_warnings: Vec::new(),
        reasoning_options: crate::llm::ReasoningEffortOptions::default(),
        label: crate::tui_reducer_state::ChoiceLabel {
            identity: format!("stub/{model_id}"),
            details: Vec::new(),
        },
        initial_reasoning_effort: None,
        catalog_context_length: None,
        selection: ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: "stub".to_string(),
            model: crate::llm::ModelInfo {
                pricing: None,
                score: None,
                max_output_tokens: None,
                reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                id: model_id.to_string(),
                context_length: None,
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
    }
}

#[test]
fn double_click_on_model_picker_entry_opens_parameters() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![model_choice("model-0"), model_choice("model-1")],
        filter: String::new(),
        selected: 0,
    };
    state.layout.input_area.rect = ratatui::layout::Rect::new(0, 10, 40, 2);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 6, 37, 3);
    update(&mut state, left_click(5, 8), &empty_textarea());
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker {
            parameters: None,
            ..
        }
    ));
    update(&mut state, left_click(5, 8), &empty_textarea());
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker {
            parameters: Some(_),
            selected: 1,
            ..
        }
    ));
}

#[test]
fn double_click_on_session_picker_row_selects_session() {
    use crate::tui_reducer_state::{SessionChoice, SessionPicker, SessionPickerPhase};
    let mut picker = SessionPicker::loading();
    picker.phase = SessionPickerPhase::Ready;
    picker.choices = (0..3)
        .map(|index| SessionChoice {
            session_id: Uuid::from_u128(index),
            title: "title".into(),
            last_used_at: "date".into(),
            ..Default::default()
        })
        .collect();
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::SessionPicker(picker);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(0, 4, 40, 3);
    assert!(update(&mut state, left_click(2, 6), &empty_textarea()).is_empty());
    let effects = update(&mut state, left_click(2, 6), &empty_textarea());
    assert!(matches!(
        effects.as_slice(),
        [Effect::SelectSession { source_id, .. }] if *source_id == Uuid::from_u128(2)
    ));
}

#[test]
fn double_click_on_command_suggestion_runs_the_command() {
    let mut state = AppState::new();
    let choices = crate::slash_command::slash_command_suggestions("/");
    let agents_index = choices
        .iter()
        .position(|info| info.command == crate::slash_command::SlashCommand::Agents)
        .expect("agents suggestion");
    state.slash_overlay = SlashOverlay::Suggestions {
        choices,
        selected: 0,
    };
    state.layout.input_area.rect = ratatui::layout::Rect::new(0, 10, 40, 2);
    state.layout.slash_overlay.content_area = ratatui::layout::Rect::new(1, 4, 37, 6);
    let row = 4 + agents_index as u16;
    update(&mut state, left_click(5, row), &empty_textarea());
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::Suggestions { selected, .. } if selected == agents_index
    ));
    update(&mut state, left_click(5, row), &empty_textarea());
    assert_eq!(state.focus, Focus::AgentsPopup);
}

#[test]
fn clicking_go_to_agent_switches_to_the_prompt_owner() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(SubagentRunInfo {
        run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "reviewer".to_string(),
        task: "task".to_string(),
        label: "label".to_string(),
    });
    state
        .subagent_conversations
        .get_mut(&run_id)
        .unwrap()
        .messages
        .push(ChatEntry::ToolBubble {
            id: tool_id,
            name: "bash".to_string(),
            state: Box::new(ToolCallState::Pending {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
            }),
            collapsed: true,
        });
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "bash".to_string(),
    };
    state.layout.go_to_agent_button = ratatui::layout::Rect::new(40, 5, 20, 1);

    let effects = update(&mut state, left_click(45, 5), &empty_textarea());

    assert!(effects.is_empty());
    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { run_id: viewed, .. } if viewed == run_id
    ));
}

#[test]
fn engine_save_page_footer_drag_copies_the_displayed_text() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![super::keyboard::picker_choice("connection", "first", None)],
        filter: String::new(),
        selected: 0,
    };
    state.open_model_parameters();
    state.open_engine_save_form();
    state.layout.slash_overlay = crate::tui_reducer_state::SlashOverlayLayout {
        content_area: ratatui::layout::Rect::new(1, 5, 37, 2),
        detail_area: ratatui::layout::Rect::new(1, 10, 37, 2),
        detail_rows: vec!["Saved to profile".to_string(), "second line".to_string()],
        ..Default::default()
    };

    update(
        &mut state,
        overlay_mouse(MouseEventKind::Down(MouseButton::Left), 1, 10),
        &empty_textarea(),
    );
    update(
        &mut state,
        overlay_mouse(MouseEventKind::Drag(MouseButton::Left), 5, 10),
        &empty_textarea(),
    );
    let effects = update(
        &mut state,
        overlay_mouse(MouseEventKind::Up(MouseButton::Left), 5, 10),
        &empty_textarea(),
    );

    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::CopyToClipboard(text) if text == "Save")),
        "save-page footer drag must copy the displayed text: {effects:?}"
    );
}

fn abort_mouse_state() -> (AppState, Uuid, Uuid) {
    let mut state = AppState::new();
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    for id in [first, second] {
        state.chat_entries.push(ChatEntry::ToolBubble {
            id,
            name: "bash".to_string(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({"command": "sleep 10"}),
                content_sections: vec![],
                title_arguments: vec![],
                progress_arguments: vec![],
            }),
            collapsed: true,
        });
    }
    state.layout.abort_buttons = vec![
        (ratatui::layout::Rect::new(40, 3, 6, 1), first),
        (ratatui::layout::Rect::new(40, 5, 6, 1), second),
    ];
    (state, first, second)
}

fn abort_click(column: u16, row: u16) -> TuiEvent {
    TuiEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

#[test]
fn abort_click_saves_exact_id_and_draft_without_starting_abort() {
    let (mut state, first, _) = abort_mouse_state();
    let effects = update(
        &mut state,
        abort_click(41, 3),
        &textarea_with("unrelated draft"),
    );
    assert_eq!(
        effects,
        vec![Effect::ClearTextarea, Effect::ParkSlashOverlay]
    );
    let dialog = state.abort_confirm.as_ref().expect("dialog opens");
    assert_eq!(dialog.id, first);
    assert_eq!(dialog.saved_draft, "unrelated draft");

    state.layout.abort_confirm = crate::tui_reducer_state::AbortConfirmLayout {
        rect: ratatui::layout::Rect::new(0, 8, 60, 5),
        abort_button: ratatui::layout::Rect::new(2, 11, 12, 1),
        back_button: ratatui::layout::Rect::new(16, 11, 11, 1),
    };
    let effects = update(
        &mut state,
        abort_click(3, 11),
        &textarea_with("wrong arguments"),
    );
    assert_eq!(
        effects,
        vec![
            Effect::AbortTool {
                id: first,
                reason: "wrong arguments".to_string(),
            },
            Effect::ClearTextarea,
            Effect::RestoreSlashOverlay,
        ]
    );
    assert!(state.abort_confirm.is_none());
}

#[test]
fn abort_dialog_mouse_is_modal_and_back_restores_saved_draft() {
    let (mut state, first, _) = abort_mouse_state();
    update(&mut state, abort_click(41, 3), &textarea_with("keep me"));
    state.layout.abort_confirm = crate::tui_reducer_state::AbortConfirmLayout {
        rect: ratatui::layout::Rect::new(0, 8, 60, 5),
        abort_button: ratatui::layout::Rect::new(2, 11, 12, 1),
        back_button: ratatui::layout::Rect::new(16, 11, 11, 1),
    };
    // A click on the other bubble cannot retarget or toggle the dialog's call.
    assert!(update(&mut state, abort_click(41, 5), &empty_textarea()).is_empty());
    assert_eq!(
        state.abort_confirm.as_ref().map(|dialog| dialog.id),
        Some(first)
    );
    assert_eq!(
        update(&mut state, abort_click(17, 11), &empty_textarea()),
        vec![
            Effect::SetInputText("keep me".to_string()),
            Effect::RestoreSlashOverlay,
        ]
    );
    assert!(state.abort_confirm.is_none());
}

#[test]
fn stale_abort_confirmation_closes_without_emitting_any_effect() {
    let (mut state, first, _) = abort_mouse_state();
    update(&mut state, abort_click(41, 3), &empty_textarea());
    state
        .chat_entries
        .retain(|entry| !matches!(entry, ChatEntry::ToolBubble { id, .. } if *id == first));
    state.layout.abort_confirm.abort_button = ratatui::layout::Rect::new(2, 11, 12, 1);
    assert!(update(&mut state, abort_click(3, 11), &empty_textarea()).is_empty());
    assert!(state.abort_confirm.is_none());
}
