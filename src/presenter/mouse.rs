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

//! Pure mouse event handling.

use super::TextareaContext;
use crate::markdown::render_markdown;
use crate::terminal_text::{
    clarify_banner_wrap_width, clarify_choice_rows, slice_by_display_columns,
    terminal_display_width,
};
use crate::tui_reducer_state::{
    model_picker_row_entries, slash_overlay_text_rows, AppState, ChatEntry, ChatSelection, Effect,
    EngineSaveFocus, Focus, PickerRow, SlashOverlay, TuiMode,
};
use crossterm::event::MouseEventKind;

/// Extracts the plain text from the clarify banner rows between `from_row` and
/// `to_row` (absolute screen rows, inclusive). Used when the user drags to
/// select text in the banner.
fn extract_clarify_banner_text(
    state: &AppState,
    from_row: u16,
    from_col: u16,
    to_row: u16,
    to_col: u16,
) -> String {
    let TuiMode::ClarifyPending {
        ref question,
        ref choices,
        ref context,
        ..
    } = state.mode
    else {
        return String::new();
    };
    let banner = state.layout.clarify_banner;
    if banner.width == 0 {
        return String::new();
    }
    let wrap_width = clarify_banner_wrap_width(banner.width);
    let mut all_lines: Vec<String> = Vec::new();
    if let Some(ctx) = context.as_deref() {
        for md_line in render_markdown(ctx, wrap_width) {
            all_lines.push(md_line.spans.iter().map(|s| s.content.as_ref()).collect());
        }
        all_lines.push(String::new()); // spacer between context and question
    }
    let question_lines = render_markdown(question, wrap_width);
    if question_lines.is_empty() {
        all_lines.push(question.clone());
    } else {
        for md_line in question_lines {
            all_lines.push(md_line.spans.iter().map(|s| s.content.as_ref()).collect());
        }
    }
    if let Some(ref choices_list) = choices {
        for (index, choice) in choices_list.iter().enumerate() {
            all_lines.extend(clarify_choice_rows(index, choice, wrap_width));
        }
    }

    // Normalise drag direction so (start, start_col) is always before (end, end_col).
    let (start_row, start_col, end_row, end_col) = if (from_row, from_col) <= (to_row, to_col) {
        (from_row, from_col, to_row, to_col)
    } else {
        (to_row, to_col, from_row, from_col)
    };

    let min_row = (start_row.saturating_sub(banner.y) as usize)
        .saturating_add(state.clarify_banner_state.clarify_scroll_offset);
    let max_row = ((end_row.saturating_sub(banner.y) as usize)
        .saturating_add(state.clarify_banner_state.clarify_scroll_offset))
    .min(all_lines.len().saturating_sub(1));
    let start_col_offset = start_col.saturating_sub(banner.x) as usize;
    let end_col_offset = end_col.saturating_sub(banner.x) as usize;

    if min_row >= all_lines.len() {
        return String::new();
    }

    let selected: Vec<String> = all_lines[min_row..=max_row]
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let (col_start, col_end) = if min_row == max_row {
                // Single-row drag: apply both column offsets.
                (start_col_offset, end_col_offset)
            } else if index == 0 {
                // First line of a multi-row drag: trim from start column.
                (start_col_offset, usize::MAX)
            } else if index == max_row - min_row {
                // Last line of a multi-row drag: trim to end column.
                (0, end_col_offset)
            } else {
                // Middle lines: include in full.
                (0, usize::MAX)
            };
            slice_by_display_columns(line, col_start, col_end)
        })
        .collect();

    selected.join("\n")
}

/// Extract the plain text from one region of a slash overlay between two
/// screen positions. `rows` are the region's text rows; `first_row` is the
/// index of the row drawn at the top of `area`. `leading_chrome` is the
/// number of marker columns drawn before the row text, which copies skip.
fn extract_overlay_region_text(
    rows: &[String],
    area: ratatui::layout::Rect,
    first_row: usize,
    leading_chrome: u16,
    start: (u16, u16),
    end: (u16, u16),
) -> String {
    if area.is_empty() || rows.is_empty() {
        return String::new();
    }

    let position = |(column, row): (u16, u16)| {
        let last_row = area.y.saturating_add(area.height.saturating_sub(1));
        let clamped_row = row.clamp(area.y, last_row);
        let clamped_column = column.clamp(area.x, area.x.saturating_add(area.width));
        let row_index = first_row + clamped_row.saturating_sub(area.y) as usize;
        let content_column = clamped_column
            .saturating_sub(area.x)
            .saturating_sub(leading_chrome) as usize;
        (row_index, content_column)
    };

    let start = position(start);
    let end = position(end);
    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    if start.0 >= rows.len() {
        return String::new();
    }
    let end_row = end.0.min(rows.len().saturating_sub(1));

    rows[start.0..=end_row]
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let (column_start, column_end) = if start.0 == end_row {
                (start.1, end.1)
            } else if index == 0 {
                (start.1, usize::MAX)
            } else if index == end_row - start.0 {
                (0, end.1)
            } else {
                (0, usize::MAX)
            };
            slice_by_display_columns(line, column_start, column_end)
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// Whether a screen cell lies in the overlay's footer text (`detail_area`).
fn is_in_overlay_detail_area(state: &AppState, column: u16, row: u16) -> bool {
    let detail_area = state.layout.slash_overlay.detail_area;
    !detail_area.is_empty() && detail_area.contains(ratatui::layout::Position::new(column, row))
}

/// The region a slash-overlay drag belongs to, decided by where it started.
/// Each region is its own selection, so drags never cross into another one.
fn slash_overlay_drag_region(state: &AppState, start: (u16, u16)) -> ratatui::layout::Rect {
    if is_in_overlay_detail_area(state, start.0, start.1) {
        state.layout.slash_overlay.detail_area
    } else {
        state.layout.slash_overlay.content_area
    }
}

/// Begin a text drag when a press lands on selectable overlay text (list row
/// or footer text); otherwise the press is ignored.
fn start_slash_overlay_text_drag(state: &mut AppState, column: u16, row: u16) -> Vec<Effect> {
    let layout = &state.layout.slash_overlay;
    let on_text = layout.row_at(column, row).is_some()
        || (is_in_overlay_detail_area(state, column, row) && !layout.detail_rows.is_empty());
    if on_text {
        state.slash_overlay_drag_start = Some((column, row));
        state.slash_overlay_drag_end = Some((column, row));
    }
    vec![]
}

/// Clamp a drag position to the region the drag started in.
fn clamp_to_region(area: ratatui::layout::Rect, (column, row): (u16, u16)) -> (u16, u16) {
    let last_row = area.y.saturating_add(area.height.saturating_sub(1));
    (
        column.clamp(area.x, area.x.saturating_add(area.width)),
        row.clamp(area.y, last_row),
    )
}

/// Copy text for a finished slash-overlay drag. Dispatches to the list rows
/// or the footer lines depending on where the drag started.
fn extract_slash_overlay_text(state: &AppState, start: (u16, u16), end: (u16, u16)) -> String {
    if is_in_overlay_detail_area(state, start.0, start.1) {
        let layout = &state.layout.slash_overlay;
        return extract_overlay_region_text(
            &layout.detail_rows,
            layout.detail_area,
            0,
            0,
            start,
            end,
        );
    }
    let layout = &state.layout.slash_overlay;
    let rows = slash_overlay_text_rows(&state.slash_overlay, layout.row_layout);
    // The two leading marker columns are presentation chrome, so copied text
    // starts at the row content rather than including the marker.
    extract_overlay_region_text(
        &rows,
        layout.content_area,
        layout.first_visible_row,
        2,
        start,
        end,
    )
}

// ─── Mouse routing ────────────────────────────────────────────────────────────

pub(super) fn route_mouse(
    state: &mut AppState,
    event: crossterm::event::MouseEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    if state.abort_confirm.is_some() {
        return route_abort_confirm_mouse(state, event, textarea);
    }
    let column = event.column;
    let row = event.row;

    match event.kind {
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
            let scroll_up = matches!(event.kind, MouseEventKind::ScrollUp);
            let b = state.layout.clarify_banner;
            let in_clarify_banner =
                column >= b.x && column < b.x + b.width && row >= b.y && row < b.y + b.height;
            let hb = state.layout.header_bubble;
            let in_header_bubble =
                column >= hb.x && column < hb.x + hb.width && row >= hb.y && row < hb.y + hb.height;
            if state.visible_grant_dialog().is_some() {
                state.scroll_grant_dialog(if scroll_up { -1 } else { 1 });
                return vec![];
            }
            if crate::tui_driver::inline_completion::completion_owner_eligible(state)
                && state
                    .completion
                    .as_ref()
                    .is_some_and(|completion_state| completion_state.can_capture_keys(true))
                && state
                    .layout
                    .inline_completion
                    .panel_area
                    .contains((column, row).into())
                && state.layout.inline_completion.is_usable()
            {
                state.inline_completion_drag_start = None;
                state.inline_completion_drag_end = None;
                if let Some(completion_state) = state.completion.as_mut() {
                    completion_state.first_visible_row = if scroll_up {
                        completion_state.first_visible_row.saturating_sub(1)
                    } else {
                        completion_state.first_visible_row.saturating_add(1).min(
                            completion_state
                                .candidates
                                .len()
                                .saturating_sub(state.layout.inline_completion.visible_rows),
                        )
                    };
                    // Keep the highlighted candidate inside the scrolled viewport;
                    // the renderer keeps the selection visible on every frame.
                    let visible_end = completion_state.first_visible_row
                        + state.layout.inline_completion.visible_rows;
                    if let Some(selected_index) =
                        completion_state.candidates.iter().position(|candidate| {
                            Some(&candidate.name) == completion_state.selected_name.as_ref()
                        })
                    {
                        let selected_index = selected_index
                            .clamp(completion_state.first_visible_row, visible_end - 1);
                        completion_state.selected_name =
                            Some(completion_state.candidates[selected_index].name.clone());
                    }
                }
                return vec![];
            }
            if matches!(state.focus, Focus::HelpPopup) {
                if scroll_up {
                    state.help_scroll_up(1);
                } else {
                    state.help_scroll_down(1);
                }
            } else if matches!(state.focus, Focus::AgentsPopup) {
                state.agents_popup_scroll(if scroll_up { -1 } else { 1 });
            } else if matches!(state.focus, Focus::StatusPopup) {
                state.status_popup_scroll(if scroll_up { -1 } else { 1 });
            } else if matches!(state.focus, Focus::BoardPopup) {
                state.board_popup_scroll(if scroll_up { -1 } else { 1 });
            } else if matches!(state.slash_overlay, SlashOverlay::ModelPicker { .. })
                && is_in_overlay_detail_area(state, column, row)
                && state.layout.slash_overlay.detail_total_rows
                    > state.layout.slash_overlay.detail_rows.len()
            {
                let layout = &mut state.layout.slash_overlay;
                layout.detail_first_visible_row = if scroll_up {
                    layout.detail_first_visible_row.saturating_sub(1)
                } else {
                    layout.detail_first_visible_row + 1
                };
            } else if matches!(
                state.slash_overlay,
                SlashOverlay::ModelPicker { .. } | SlashOverlay::SessionPicker(_)
            ) && !matches!(state.focus, Focus::ToolApproval { .. })
            {
                state.move_slash_selection(if scroll_up { -1 } else { 1 });
            } else if in_clarify_banner {
                if scroll_up {
                    state.clarify_scroll_up(1);
                } else {
                    state.clarify_scroll_down(1);
                }
            } else if in_header_bubble {
                if scroll_up {
                    state.header_bubble_scroll_up(1);
                } else {
                    state.header_bubble_scroll_down(1);
                }
            } else if state.layout.input_area.contains(column, row) {
                // Input area scroll is driver-owned (textarea); emit a key effect.
                // Use a synthetic ScrollUp/Down via a placeholder effect.
                // The driver handles input scroll via PlaceCursorAtMousePos or
                // direct textarea.scroll calls. We use a raw mouse effect pass-through.
                // Since we can't embed mouse events in Effect, we emit nothing
                // and rely on the driver's fallback scroll handler for input.
                // (Input area scroll is a driver concern; see tui_driver.rs.)
            } else {
                if scroll_up {
                    state.scroll_up(1);
                } else {
                    state.scroll_down(1);
                }
            }
            vec![]
        }

        MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
            // Exact running-call abort targets take precedence over popups,
            // scrollbars, chat selection, title toggling and drill-in.
            let position = (column, row).into();
            if let Some(id) = state
                .layout
                .abort_buttons
                .iter()
                .find(|(area, _)| area.contains(position))
                .map(|(_, id)| *id)
            {
                let saved_draft = state.pasted_blobs.expand(&textarea.text);
                if state.open_abort_confirm(id, saved_draft) {
                    return vec![Effect::ClearTextarea, Effect::ParkSlashOverlay];
                }
                return vec![];
            }
            if state.visible_grant_dialog().is_some() {
                return click_grant_dialog(state, column, row);
            }
            if matches!(state.focus, Focus::BoardPopup) {
                if !state.layout.board_popup.hit(column, row) {
                    state.close_board_popup();
                } else if let Some((line, column)) = state.board_popup_content_position(column, row)
                {
                    state.board_popup.selection = Some(ChatSelection {
                        anchor_line: line,
                        anchor_col: column,
                        cursor_line: line,
                        cursor_col: column,
                    });
                    state.board_popup.drag_active = true;
                } else {
                    state.board_popup.selection = None;
                }
                return vec![];
            }
            if matches!(state.focus, Focus::StatusPopup) {
                if !state.layout.status_popup.hit(column, row) {
                    state.close_status_popup();
                } else if let Some((line, column)) =
                    state.status_popup_content_position(column, row)
                {
                    state.status_popup.selection = Some(ChatSelection {
                        anchor_line: line,
                        anchor_col: column,
                        cursor_line: line,
                        cursor_col: column,
                    });
                    state.status_popup.drag_active = true;
                } else {
                    state.status_popup.selection = None;
                }
                return vec![];
            }
            if matches!(state.focus, Focus::AgentsPopup) {
                if !state.layout.agents_popup.hit(column, row) {
                    state.close_agents_popup();
                } else if let Some(key) = state.layout.agents_popup.row_key_at(column, row) {
                    let now = std::time::Instant::now();
                    if state.agents_popup_click(key, now) {
                        return state.activate_agents_popup_selection(now);
                    }
                }
                return vec![];
            }

            // Close modal on click outside.
            if matches!(state.focus, Focus::HelpPopup) {
                if !state.layout.help_popup.hit(column, row) {
                    state.restore_focus_after_help();
                    state.help_popup.help_scroll_offset = 0;
                    state.help_popup.help_scroll_x = 0;
                    state.clear_help_selection();
                } else if let Some((line, column)) = state.help_popup_content_position(column, row)
                {
                    state.help_popup.help_selection = Some(ChatSelection {
                        anchor_line: line,
                        anchor_col: column,
                        cursor_line: line,
                        cursor_col: column,
                    });
                    state.help_popup.help_drag_active = true;
                } else {
                    state.clear_help_selection();
                }
                return vec![];
            }

            // A click on a rendered slash-overlay row starts a possible text
            // drag and highlights the row; a double-click on it acts like
            // Enter (model picker: open parameters; session picker: resume
            // or clone; suggestions: run the command).
            if state.slash_overlay.is_visible() {
                if let SlashOverlay::SessionPicker(picker) = &mut state.slash_overlay {
                    if picker.phase == crate::tui_reducer_state::SessionPickerPhase::Ready {
                        let layout = &state.layout.slash_overlay;
                        let clicked_action = [
                            (
                                layout.resume_action,
                                crate::tui_reducer_state::SessionAction::Resume,
                            ),
                            (
                                layout.clone_action,
                                crate::tui_reducer_state::SessionAction::Clone,
                            ),
                            (
                                layout.delete_action,
                                crate::tui_reducer_state::SessionAction::Delete,
                            ),
                        ]
                        .into_iter()
                        .find(|(area, _)| area.contains((column, row).into()))
                        .map(|(_, action)| action);
                        if let Some(action) = clicked_action {
                            picker.action = action;
                            return super::keyboard::confirm_session_picker_selection(picker);
                        } else if let Some(index) = state.layout.slash_overlay.row_at(column, row) {
                            if index < picker.choices.len() {
                                picker.selected = index;
                                if state
                                    .slash_overlay_click
                                    .register(index, std::time::Instant::now())
                                {
                                    return super::keyboard::confirm_session_picker_selection(
                                        picker,
                                    );
                                }
                            }
                        }
                        // Not on a button: the text may be selected for copying.
                        return start_slash_overlay_text_drag(state, column, row);
                    }
                    return vec![];
                }
                if matches!(
                    state.slash_overlay,
                    SlashOverlay::ModelPicker {
                        parameters: Some(_),
                        ..
                    }
                ) {
                    let save_page_open = state
                        .model_parameters_mut()
                        .is_some_and(|edit| edit.save_form.is_some());
                    if save_page_open {
                        if let Some(focus) = state
                            .layout
                            .slash_overlay
                            .engine_save_control_at(column, row)
                        {
                            state.focus_engine_save_control(focus);
                            if focus.is_button() || focus == EngineSaveFocus::Mode {
                                return state.activate_engine_save_focus();
                            }
                            return vec![];
                        }
                        // Not on a control: the text may be selected for copying.
                        return start_slash_overlay_text_drag(state, column, row);
                    }
                    if let Some((parameter_row, delta)) =
                        state.layout.slash_overlay.parameter_glyph_at(column, row)
                    {
                        if let Some(edit) = state.model_parameters_mut() {
                            edit.cursor = parameter_row;
                        }
                        state.adjust_model_parameter(delta);
                        return vec![];
                    }
                    if let Some(field_index) =
                        state.layout.slash_overlay.parameter_button_at(column, row)
                    {
                        if let Some(edit) = state.model_parameters_mut() {
                            edit.cursor = field_index;
                        }
                        if state.activate_model_parameter_row() {
                            return super::keyboard::switch_to_highlighted_model(state);
                        }
                        return vec![];
                    }
                    if let Some(parameter_row) = state.layout.slash_overlay.row_at(column, row) {
                        let row_entries = &state.layout.slash_overlay.parameter_row_entries;
                        let parameter_row = row_entries
                            .get(parameter_row)
                            .copied()
                            .unwrap_or(parameter_row);
                        if let Some(edit) = state.model_parameters_mut() {
                            if parameter_row < edit.fields.len() {
                                edit.cursor = parameter_row;
                            }
                        }
                    }
                }
                if let Some(overlay_row) = state.layout.slash_overlay.row_at(column, row) {
                    state.slash_overlay_drag_start = Some((column, row));
                    state.slash_overlay_drag_end = Some((column, row));
                    let row_layout = state.layout.slash_overlay.row_layout;
                    if let SlashOverlay::ModelPicker {
                        choices,
                        filter,
                        selected,
                        parameters: None,
                    } = &mut state.slash_overlay
                    {
                        // Group header rows are not selectable: a click on one
                        // keeps the current highlight.
                        if let Some(PickerRow::Entry(entry_index)) =
                            model_picker_row_entries(choices, filter, row_layout)
                                .get(overlay_row)
                                .copied()
                        {
                            *selected = entry_index;
                            if state
                                .slash_overlay_click
                                .register(entry_index, std::time::Instant::now())
                            {
                                state.open_model_parameters();
                            }
                        }
                    } else if let SlashOverlay::Suggestions { choices, selected } =
                        &mut state.slash_overlay
                    {
                        if overlay_row < choices.len() {
                            *selected = overlay_row;
                            if state
                                .slash_overlay_click
                                .register(overlay_row, std::time::Instant::now())
                            {
                                return super::keyboard::activate_selected_slash_suggestion(state);
                            }
                        }
                    }
                    return vec![];
                }
                // A press on the footer text (e.g. the compaction preview)
                // starts its own selection; it never reaches the chat below.
                if is_in_overlay_detail_area(state, column, row)
                    && !state.layout.slash_overlay.detail_rows.is_empty()
                {
                    state.slash_overlay_drag_start = Some((column, row));
                    state.slash_overlay_drag_end = Some((column, row));
                    return vec![];
                }
            }

            if state.layout.inline_completion.is_usable()
                && crate::tui_driver::inline_completion::completion_owner_eligible(state)
                && state
                    .completion
                    .as_ref()
                    .is_some_and(|completion| completion.can_capture_keys(true))
            {
                let layout = &state.layout.inline_completion;
                if layout.detail_area.contains((column, row).into()) {
                    state.completion_click = None;
                    if ((row - layout.detail_area.y) as usize) < layout.detail_rows.len() {
                        state.inline_completion_drag_start = Some((column, row));
                        state.inline_completion_drag_end = Some((column, row));
                    }
                    return vec![];
                }
                let clicked_name = state
                    .layout
                    .inline_completion
                    .candidate_name_at(column, row)
                    .map(str::to_owned);
                if let Some(name) = clicked_name {
                    let is_current_candidate =
                        state.completion.as_ref().is_some_and(|completion_state| {
                            completion_state.can_capture_keys(true)
                                && completion_state
                                    .candidates
                                    .iter()
                                    .any(|candidate| candidate.name == name)
                        });
                    if !is_current_candidate {
                        state.completion_click = None;
                        return vec![];
                    }
                    state.inline_completion_drag_start = None;
                    state.inline_completion_drag_end = None;
                    let completion_state = state
                        .completion
                        .as_mut()
                        .expect("validated candidate has a completion state");
                    completion_state.selected_name = Some(name.clone());
                    let click_identity = (
                        completion_state.query.state_id,
                        completion_state.query.draft_revision,
                        completion_state.query.catalog_generation,
                        name,
                    );
                    let now = std::time::Instant::now();
                    let double_click =
                        state
                            .completion_click
                            .as_ref()
                            .is_some_and(|(previous, clicked_at)| {
                                *previous == click_identity
                                    && now.duration_since(*clicked_at)
                                        < crate::tui_reducer_state::DOUBLE_CLICK_WINDOW
                            });
                    state.completion_click = if double_click {
                        None
                    } else {
                        Some((click_identity, now))
                    };
                    if double_click {
                        let contract =
                            crate::tui_driver::inline_completion::draft_snapshot(textarea)
                                .and_then(|draft| {
                                    state.completion.as_ref().and_then(|completion_state| {
                                        completion_state.acceptance(
                                            &draft,
                                            &state.skill_completion_catalog,
                                            state.completion_revision,
                                            true,
                                        )
                                    })
                                });
                        if let Some(contract) = contract {
                            return vec![Effect::ReplaceInlineCompletionSpan(contract)];
                        }
                    }
                    return vec![];
                }
                if state
                    .layout
                    .inline_completion
                    .panel_area
                    .contains((column, row).into())
                {
                    state.completion_click = None;
                    return vec![];
                }
            }

            if let Some(offset) = state.layout.chat_scrollbar.offset_at(column, row) {
                state.conversation.scroll_offset = offset;
                state.conversation.scroll_locked =
                    offset == state.layout.chat_scrollbar.maximum_scroll_offset;
                return vec![];
            }

            // The back button of the subagent header returns to the parent view.
            if state
                .layout
                .subagent_back_button
                .contains((column, row).into())
            {
                state.switch_to_parent_view();
                return vec![];
            }

            // A header click is held until mouse-up so a drag can select and
            // copy its rendered text instead of toggling the bubble.
            let hb = state.layout.header_bubble;
            let in_header_bubble =
                column >= hb.x && column < hb.x + hb.width && row >= hb.y && row < hb.y + hb.height;
            if in_header_bubble {
                if let Some((anchor_line, anchor_col)) =
                    state.header_bubble_content_position(column, row)
                {
                    state.subagent_view.header_selection = Some(ChatSelection {
                        anchor_line,
                        anchor_col,
                        cursor_line: anchor_line,
                        cursor_col: anchor_col,
                    });
                    state.subagent_view.header_drag_active = true;
                }
                return vec![];
            }

            if state.prompt_owner_elsewhere().is_some()
                && state
                    .layout
                    .go_to_agent_button
                    .contains((column, row).into())
            {
                return state.go_to_prompt_owner();
            }

            // Approve / Deny button clicks while in tool-approval focus.
            if let Focus::ToolApproval { tool_id, .. } = state.focus {
                let approve = state.layout.approve_button;
                let deny = state.layout.deny_button;
                let in_approve = column >= approve.x
                    && column < approve.x + approve.width
                    && row >= approve.y
                    && row < approve.y + approve.height;
                let in_deny = column >= deny.x
                    && column < deny.x + deny.width
                    && row >= deny.y
                    && row < deny.y + deny.height;
                if in_approve {
                    state.focus = Focus::MainInput;
                    return vec![
                        Effect::ApproveTool { id: tool_id },
                        Effect::RestoreSlashOverlay,
                    ];
                }
                if state.layout.grant_button.contains((column, row).into()) {
                    return vec![Effect::RequestGrantPreview { id: tool_id }];
                }
                if in_deny {
                    state.focus = Focus::MainInput;
                    return vec![
                        Effect::DenyTool {
                            id: tool_id,
                            reason: state.pasted_blobs.expand(&textarea.text),
                        },
                        Effect::ClearTextarea,
                        Effect::RestoreSlashOverlay,
                    ];
                }
            }

            // Clarify OK / Cancel button clicks.
            if matches!(state.mode, TuiMode::ClarifyPending { .. }) {
                let position = (column, row).into();
                let ok_clicked = state.layout.clarify_ok_button.contains(position);
                let cancel_clicked = state.layout.clarify_cancel_button.contains(position);
                if ok_clicked || cancel_clicked {
                    let TuiMode::ClarifyPending { id, .. } = state.mode else {
                        return vec![];
                    };
                    state.mode = TuiMode::Pending;
                    if cancel_clicked {
                        return vec![Effect::AbortClarify { id }, Effect::RestoreSlashOverlay];
                    }
                    return vec![
                        Effect::AnswerClarify {
                            id,
                            answer: state.pasted_blobs.expand(&textarea.text),
                        },
                        Effect::ClearTextarea,
                        Effect::RestoreSlashOverlay,
                    ];
                }
            }

            let in_chat = state.layout.chat_area.contains(column, row);
            let in_input = state.layout.input_area.contains(column, row);

            // Clarify banner: record mousedown for the whole banner area so the
            // user can drag-select any text (question or choices). The choice is
            // filled on mouseup only when the position matches (click, not drag).
            if matches!(state.mode, TuiMode::ClarifyPending { .. }) {
                let banner = state.layout.clarify_banner;
                if !banner.is_empty()
                    && column >= banner.x
                    && column < banner.x + banner.width
                    && row >= banner.y
                    && row < banner.y + banner.height
                {
                    state.clarify_banner_state.clarify_choice_mousedown = Some((column, row));
                    state.clarify_banner_state.clarify_banner_drag_end = None;
                    return vec![];
                }
            }

            if in_chat {
                let anchor_line = state
                    .conversation
                    .scroll_offset
                    .saturating_add((row.saturating_sub(state.layout.chat_area.rect.y)) as usize);
                let anchor_col = (column.saturating_sub(state.layout.chat_area.rect.x)) as usize;
                state.conversation.chat_selection = Some(ChatSelection {
                    anchor_line,
                    anchor_col,
                    cursor_line: anchor_line,
                    cursor_col: anchor_col,
                });
                state.conversation.chat_drag_active = true;
                vec![]
            } else if in_input {
                vec![Effect::PlaceCursorAtMousePos { column, row }]
            } else {
                vec![]
            }
        }

        MouseEventKind::Drag(crossterm::event::MouseButton::Left) => {
            if state.inline_completion_drag_start.is_some() {
                if state.inline_completion_drag_selection().is_some() {
                    let area = state.layout.inline_completion.detail_area;
                    if !area.is_empty() {
                        state.inline_completion_drag_end =
                            Some(clamp_to_region(area, (column, row)));
                    }
                }
                return vec![];
            }
            if state.slash_overlay.is_visible() {
                if let Some(start) = state.slash_overlay_drag_start {
                    let region = slash_overlay_drag_region(state, start);
                    state.slash_overlay_drag_end = Some(clamp_to_region(region, (column, row)));
                    return vec![];
                }
            }
            if state.board_popup.drag_active {
                if let Some((line, column)) = state.board_popup_drag_position(column, row) {
                    if let Some(selection) = state.board_popup.selection.as_mut() {
                        selection.cursor_line = line;
                        selection.cursor_col = column;
                    }
                }
                return vec![];
            }
            if state.status_popup.drag_active {
                if let Some((line, column)) = state.status_popup_drag_position(column, row) {
                    if let Some(selection) = state.status_popup.selection.as_mut() {
                        selection.cursor_line = line;
                        selection.cursor_col = column;
                    }
                }
                return vec![];
            }
            if state.help_popup.help_drag_active {
                if let Some((line, column)) = state.help_popup_drag_position(column, row) {
                    if let Some(selection) = state.help_popup.help_selection.as_mut() {
                        selection.cursor_line = line;
                        selection.cursor_col = column;
                    }
                }
                return vec![];
            }
            if state.subagent_view.header_drag_active {
                if let Some((line, column)) = state.header_bubble_drag_position(column, row) {
                    if let Some(selection) = state.subagent_view.header_selection.as_mut() {
                        selection.cursor_line = line;
                        selection.cursor_col = column;
                    }
                }
                return vec![];
            }
            // Banner drag: update the highlight endpoint; suppress input selection.
            if state
                .clarify_banner_state
                .clarify_choice_mousedown
                .is_some()
            {
                state.clarify_banner_state.clarify_banner_drag_end = Some((column, row));
                return vec![];
            }
            if state.conversation.chat_drag_active {
                if let Some(sel) = state.conversation.chat_selection.as_mut() {
                    sel.cursor_line = state.conversation.scroll_offset.saturating_add(
                        (row.saturating_sub(state.layout.chat_area.rect.y)) as usize,
                    );
                    sel.cursor_col =
                        (column.saturating_sub(state.layout.chat_area.rect.x)) as usize;
                }
                vec![]
            } else {
                vec![Effect::ExtendInputSelection { column, row }]
            }
        }

        MouseEventKind::Up(crossterm::event::MouseButton::Left) => {
            let selection = state.inline_completion_drag_selection();
            if let Some(start) = state.inline_completion_drag_start.take() {
                let end = state.inline_completion_drag_end.take();
                if selection.is_some() {
                    if let Some(end) = end {
                        let layout = &state.layout.inline_completion;
                        let text = extract_overlay_region_text(
                            &layout.detail_rows,
                            layout.detail_area,
                            0,
                            0,
                            start,
                            end,
                        );
                        if !text.is_empty() {
                            return vec![Effect::CopyToClipboard(text)];
                        }
                    }
                }
                return vec![];
            }
            if state.layout.inline_completion.is_usable()
                && crate::tui_driver::inline_completion::completion_owner_eligible(state)
                && state
                    .completion
                    .as_ref()
                    .is_some_and(|completion| completion.can_capture_keys(true))
                && state
                    .layout
                    .inline_completion
                    .panel_area
                    .contains((column, row).into())
            {
                return vec![];
            }
            if !state.slash_overlay.is_visible() {
                state.slash_overlay_drag_start = None;
                state.slash_overlay_drag_end = None;
            }
            if let Some(start) = state.slash_overlay_drag_start.take() {
                let end = match state.slash_overlay_drag_end.take() {
                    Some(end) => end,
                    None => clamp_to_region(slash_overlay_drag_region(state, start), (column, row)),
                };
                let text = extract_slash_overlay_text(state, start, end);
                if !text.is_empty() {
                    return vec![Effect::CopyToClipboard(text)];
                }
                return vec![];
            }
            // Clarify banner: click selects a choice; drag copies selected text.
            if let Some((down_col, down_row)) =
                state.clarify_banner_state.clarify_choice_mousedown.take()
            {
                let drag_end = state.clarify_banner_state.clarify_banner_drag_end.take();
                if let Some((up_col, up_row)) =
                    drag_end.or(if column == down_col && row == down_row {
                        None
                    } else {
                        Some((column, row))
                    })
                {
                    // Drag — extract the text of selected banner rows and copy.
                    let text =
                        extract_clarify_banner_text(state, down_row, down_col, up_row, up_col);
                    if !text.is_empty() {
                        return vec![Effect::CopyToClipboard(text)];
                    }
                    return vec![];
                }
                // Click — fill textarea with choice text if on a choice row.
                if let TuiMode::ClarifyPending {
                    ref question,
                    ref context,
                    choices: Some(ref choices_list),
                    ..
                } = state.mode.clone()
                {
                    let banner = state.layout.clarify_banner;
                    let wrap_width = clarify_banner_wrap_width(banner.width);
                    let context_rows = context
                        .as_deref()
                        .map_or(0, |ctx| render_markdown(ctx, wrap_width).len() as u16);
                    let context_spacer = u16::from(context.is_some());
                    let question_rows = render_markdown(question, wrap_width).len().max(1) as u16;
                    let choices_start_row = context_rows + context_spacer + question_rows;
                    let relative_row = row.saturating_sub(banner.y);
                    let content_row =
                        relative_row as usize + state.clarify_banner_state.clarify_scroll_offset;
                    if let Some(mut choice_row) =
                        content_row.checked_sub(choices_start_row as usize)
                    {
                        for (index, choice_text) in choices_list.iter().enumerate() {
                            let rows = clarify_choice_rows(index, choice_text, wrap_width);
                            if let Some(rendered) = rows.get(choice_row) {
                                let column_offset = usize::from(column.saturating_sub(banner.x));
                                let indentation =
                                    rendered.len() - rendered.trim_start_matches(' ').len();
                                if column_offset >= indentation
                                    && column_offset < terminal_display_width(rendered)
                                {
                                    return vec![Effect::SetInputText(choice_text.clone())];
                                }
                                break;
                            }
                            choice_row -= rows.len();
                        }
                    }
                }
                return vec![];
            }

            if state.board_popup.drag_active {
                state.board_popup.drag_active = false;
                if let Some(text) = state.extract_board_selection_text() {
                    if !text.is_empty() {
                        return vec![Effect::CopyToClipboard(text)];
                    }
                }
                return vec![];
            }
            if state.status_popup.drag_active {
                state.status_popup.drag_active = false;
                if let Some(text) = state.extract_status_selection_text() {
                    if !text.is_empty() {
                        return vec![Effect::CopyToClipboard(text)];
                    }
                }
                return vec![];
            }
            if state.help_popup.help_drag_active {
                state.help_popup.help_drag_active = false;
                if let Some(text) = state.extract_help_selection_text() {
                    if !text.is_empty() {
                        return vec![Effect::CopyToClipboard(text)];
                    }
                }
                return vec![];
            }

            if state.subagent_view.header_drag_active {
                state.subagent_view.header_drag_active = false;
                let selection = state.subagent_view.header_selection;
                if let Some(text) = state.extract_header_selection_text() {
                    if !text.is_empty() {
                        return vec![Effect::CopyToClipboard(text)];
                    }
                }
                if selection.is_some_and(|selection| !selection.is_empty()) {
                    return vec![];
                }
                state.subagent_view.header_selection = None;
                state.toggle_header_bubble_collapsed();
                return vec![];
            }

            if !state.conversation.chat_drag_active
                && state.layout.chat_scrollbar.offset_at(column, row).is_some()
            {
                return vec![];
            }

            if state.conversation.chat_drag_active {
                state.conversation.chat_drag_active = false;
                let selected_text = state.extract_chat_selection_text();
                if let Some(text) = selected_text {
                    if !text.is_empty() {
                        return vec![Effect::CopyToClipboard(text)];
                    }
                }
                // Plain click — toggle bubble if clicked on title row.
                if let Some(sel) = state.conversation.chat_selection {
                    let clicked_line = sel.anchor_line;
                    let clicked_col = sel.anchor_col;
                    if let Some((_, _, bubble_id)) = state
                        .conversation
                        .bubble_title_rows
                        .iter()
                        .find(|(start, end, _)| {
                            clicked_line == *start
                                || (clicked_col == 0
                                    && clicked_line >= *start
                                    && clicked_line <= *end)
                        })
                        .copied()
                    {
                        // A double-click on a `spawn_subagent` bubble's title
                        // drills into *that bubble's own* conversation view
                        // instead of toggling collapse — distinct from the
                        // single-click collapse/expand every bubble
                        // (including spawn bubbles) always supports.
                        // `run_id_for_bubble` still resolves a finished
                        // subagent's bubble (entries in `subagent_conversations`
                        // are kept indefinitely), and correctly disambiguates
                        // between multiple concurrent/queued `spawn_subagent`
                        // bubbles rather than assuming "the" single subagent.
                        //
                        // The first click on a spawn bubble does NOT toggle
                        // collapse immediately — it only arms
                        // `last_bubble_click`. Toggling immediately would
                        // change the bubble's rendered height and could shift
                        // a bottom-pinned auto-scroll before the second click
                        // arrives, breaking the row lookup that correlates it
                        // back to this bubble. Deferring the toggle until
                        // `BubbleClickWindowExpired` fires (see
                        // `bubble_click_timeout` in tui_driver.rs) keeps the
                        // layout stable across both clicks of a double-click.
                        let is_spawn_bubble = state.chat_entries.iter().any(|entry| {
                            matches!(entry, ChatEntry::ToolBubble { id, name, .. }
                                if *id == bubble_id && name == crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME)
                        });
                        if is_spawn_bubble {
                            let now = std::time::Instant::now();
                            let is_double_click = matches!(
                                state.last_bubble_click,
                                Some((last_id, clicked_at))
                                    if last_id == bubble_id
                                        && now.duration_since(clicked_at)
                                            < crate::tui_reducer_state::DOUBLE_CLICK_WINDOW
                            );
                            if is_double_click {
                                state.last_bubble_click = None;
                                if let Some(run_id) = state.run_id_for_bubble(bubble_id) {
                                    if state.subagent_needs_lazy_load(run_id) {
                                        return vec![Effect::LoadSubagentTranscript { run_id }];
                                    }
                                    state.switch_to_subagent_view(run_id);
                                } else {
                                    state.toggle_tool_bubble_collapsed(bubble_id);
                                }
                            } else {
                                state.last_bubble_click = Some((bubble_id, now));
                            }
                        } else {
                            state.toggle_tool_bubble_collapsed(bubble_id);
                        }
                    } else if let Some((_, _, entry_index)) = state
                        .conversation
                        .thinking_title_rows
                        .iter()
                        .find(|(start, end, _)| {
                            clicked_line == *start
                                || (clicked_col == 0
                                    && clicked_line >= *start
                                    && clicked_line <= *end)
                        })
                        .copied()
                    {
                        if entry_index == crate::tui_reducer_state::STREAMING_THINKING_ENTRY_INDEX {
                            state.toggle_partial_thinking_collapsed();
                        } else {
                            state.toggle_thinking_collapsed(entry_index);
                        }
                    }
                }
                state.conversation.chat_selection = None;
                vec![]
            } else {
                vec![Effect::FinalizeInputSelection]
            }
        }

        _ => vec![],
    }
}

/// Mouse input is captured by the abort confirmation prompt. Only its two
/// buttons activate actions; the input below remains available for positioning
/// the reason caret.
fn route_abort_confirm_mouse(
    state: &mut AppState,
    event: crossterm::event::MouseEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    if !matches!(
        event.kind,
        MouseEventKind::Down(crossterm::event::MouseButton::Left)
    ) {
        return vec![];
    }
    let position = (event.column, event.row).into();
    let layout = state.layout.abort_confirm;
    if layout.abort_button.contains(position) {
        if let Some(dialog) = state.abort_confirm.as_mut() {
            dialog.focus = crate::tui_reducer_state::AbortConfirmFocus::Abort;
        }
        return state.confirm_abort_tool(state.pasted_blobs.expand(&textarea.text));
    }
    if layout.back_button.contains(position) {
        if let Some(dialog) = state.abort_confirm.as_mut() {
            dialog.focus = crate::tui_reducer_state::AbortConfirmFocus::Back;
        }
        return state.cancel_abort_confirm();
    }
    if state.layout.input_area.contains(event.column, event.row) {
        return vec![Effect::PlaceCursorAtMousePos {
            column: event.column,
            row: event.row,
        }];
    }
    vec![]
}

/// A click inside the grant dialog; the prompt beneath it is unreachable until
/// the dialog closes, and a click outside the dialog goes back. While a rule
/// is being edited, *Back* performs the same action as the keyboard `esc`
/// (ending the edit without keeping it, restoring the rule and staying in the
/// dialog), matching the button's muted rendering during the edit.
fn click_grant_dialog(state: &mut AppState, column: u16, row: u16) -> Vec<Effect> {
    let position = (column, row).into();
    let layout = state.layout.grant_dialog.clone();
    if layout.confirm_button.contains(position) {
        return state.confirm_grant_dialog();
    }
    if layout.reload_button.contains(position) {
        return state.reload_grant_dialog();
    }
    let on_back = layout.back_button.contains(position);
    if on_back || !layout.rect.contains(position) {
        let editing = state
            .visible_grant_dialog()
            .is_some_and(|dialog| dialog.editing.is_some());
        if on_back && editing {
            state.end_grant_edit(false);
            return vec![];
        }
        state.close_grant_dialog();
    } else if let Some(index) = layout
        .rules
        .iter()
        .position(|areas| areas.iter().any(|area| area.contains(position)))
    {
        state.click_grant_rule(index);
    } else if let Some(index) = layout.rows.iter().position(|area| area.contains(position)) {
        state.end_grant_edit(true);
        state.focus_grant_row(index);
        state.cycle_grant_row(index, true);
    }
    vec![]
}
