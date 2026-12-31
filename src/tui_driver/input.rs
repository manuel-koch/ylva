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

use super::{ClipboardOutcome, ClipboardSink};
use crate::events::AppAction;
use crate::presenter::TuiEvent;
use crate::tui_reducer_state::{
    AppState, HistoryDirection, InputEvent, SlashOverlay, LARGE_PASTE_CHAR_THRESHOLD,
};
use ratatui::style::Style;
use ratatui_textarea::TextArea;

use crate::presenter::TextareaContext;

/// Apply the standard Ylva textarea configuration: word-or-glyph wrapping and
/// no cursor-line underline decoration.
pub(super) fn configure_textarea(textarea: &mut TextArea<'_>) {
    textarea.set_wrap_mode(ratatui_textarea::WrapMode::WordOrGlyph);
    textarea.set_cursor_line_style(Style::default());
}

/// Snapshot of the textarea state the Presenter needs for routing decisions.
///
/// The cursor rows come from the textarea's wrapped screen map, so a
/// one-line draft wider than the input field counts as several rows —
/// exactly what the renderer draws. The screen map is only meaningful after
/// a frame has been rendered; before that the map falls back to one row per
/// logical line, which keeps the empty-input case (the only one that exists
/// before the first draw) correct.
pub(super) fn textarea_context(textarea: &TextArea<'_>) -> TextareaContext {
    let mut last_row_probe = textarea.clone();
    last_row_probe.move_cursor(ratatui_textarea::CursorMove::Bottom);
    last_row_probe.move_cursor(ratatui_textarea::CursorMove::End);
    let cursor = textarea.cursor();
    TextareaContext {
        is_empty: textarea.lines() == [""],
        text: textarea.lines().join("\n"),
        cursor_screen_row: textarea.screen_cursor().row,
        screen_row_is_last: textarea.screen_cursor().row == last_row_probe.screen_cursor().row,
        logical_caret: Some((cursor.0, cursor.1)),
        selection_active: textarea.selection_range().is_some(),
        marker_ranges: Vec::new(),
    }
}

/// Full context for the live event loop. The base context carries logical
/// coordinates for completion-capable tests; the caller adds marker ranges.
pub(super) fn completion_textarea_context(
    state: &AppState,
    textarea: &TextArea<'_>,
) -> TextareaContext {
    let mut context = textarea_context(textarea);
    let cursor = textarea.cursor();
    context.logical_caret = Some((cursor.0, cursor.1));
    context.selection_active = textarea.selection_range().is_some();
    context.marker_ranges = super::inline_completion::visible_marker_ranges(state, textarea);
    context
}

/// A plain `ctrl-p` event is what ParentView forwarding uses in contexts
/// where the chord does not navigate (see `parent_view_key_event` in the
/// presenter); the leader itself resolves `ctrl-x p` before that.
fn is_parent_view_key(event: &crossterm::event::KeyEvent) -> bool {
    use crossterm::event::{KeyCode, KeyModifiers};
    event.code == KeyCode::Char('p') && event.modifiers.contains(KeyModifiers::CONTROL)
}

/// Map an [`AppAction`] to the typed [`TuiEvent`] the Presenter accepts.
/// Returns `None` for actions that require no presenter call (e.g. `Resize`).
/// A resize is still observed: waking the loop draws the next frame, and
/// `frame::log_terminal_size_change` logs the changed size at draw time.
pub(super) fn app_action_to_tui_event(action: AppAction) -> Option<TuiEvent> {
    match action {
        AppAction::CtrlC => Some(TuiEvent::Input(InputEvent::CtrlC)),
        AppAction::Escape => Some(TuiEvent::Input(InputEvent::Escape)),
        AppAction::ShowHelp => Some(TuiEvent::Input(InputEvent::ShowHelp)),
        AppAction::Leader(_) => Some(TuiEvent::Input(InputEvent::ShowAgents)),
        AppAction::LeaderAgents => Some(TuiEvent::Input(InputEvent::ShowAgents)),
        AppAction::LeaderFavoriteModel => Some(TuiEvent::Input(InputEvent::ToggleFavoriteModel)),
        AppAction::LeaderStatus => Some(TuiEvent::Input(InputEvent::ShowStatus)),
        AppAction::LeaderParentView => Some(TuiEvent::Input(InputEvent::ParentView)),
        AppAction::StopSignal => Some(TuiEvent::Input(InputEvent::StopSignal)),
        AppAction::KeyInput(event) if is_parent_view_key(&event) => {
            Some(TuiEvent::Input(InputEvent::ParentView))
        }
        AppAction::KeyInput(event) => Some(TuiEvent::Input(InputEvent::KeyInput(event))),
        AppAction::Paste(text) => Some(TuiEvent::Input(InputEvent::Paste(text))),
        AppAction::MouseInput(mouse) => Some(TuiEvent::Mouse(mouse)),
        AppAction::Resize { .. } => None,
    }
}

/// Tracks a mouse press inside the input box so drag events can start a
/// text selection on first movement.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct MouseDrag {
    moved: bool,
}

impl MouseDrag {
    pub(super) fn place_cursor(
        &mut self,
        state: &mut AppState,
        textarea: &mut TextArea<'_>,
        column: u16,
        row: u16,
    ) {
        if move_input_cursor_to_mouse(
            textarea,
            state.layout.input_area.rect,
            state.input_scroll_top,
            column,
            row,
        ) {
            textarea.cancel_selection();
            *self = Self::default();
        }
    }

    pub(super) fn start_selection(&mut self, textarea: &mut TextArea<'_>) {
        textarea.start_selection();
        self.moved = true;
    }

    pub(super) fn extend_selection(
        &mut self,
        state: &AppState,
        textarea: &mut TextArea<'_>,
        column: u16,
        row: u16,
    ) {
        let input_area = state.layout.input_area.rect;
        if input_area.contains(ratatui::layout::Position::new(column, row)) && column > input_area.x
        {
            if !self.moved {
                self.start_selection(textarea);
            }
            move_input_cursor_to_mouse(textarea, input_area, state.input_scroll_top, column, row);
        }
    }

    pub(super) fn finalize_selection(
        &mut self,
        state: &mut AppState,
        textarea: &mut TextArea<'_>,
        clipboard: &mut dyn ClipboardSink,
    ) {
        if self.moved {
            textarea.copy();
            let yanked = textarea.yank_text();
            if !yanked.is_empty() {
                let outcome = clipboard.write_text(yanked);
                state.set_toast(clipboard_toast_message(outcome));
            }
        }
        *self = Self::default();
    }
}

/// Toast wording for one clipboard outcome. The single source shared by both
/// copy sites (selection inside the input, and `Effect::CopyToClipboard` for
/// every chat/drag selection): success per channel, a `✗` failure toast that
/// names the problem and the Shift+drag way out.
pub(super) fn clipboard_toast_message(outcome: ClipboardOutcome) -> &'static str {
    match outcome {
        ClipboardOutcome::CopiedToSystemClipboard => "✓ Copied to clipboard",
        ClipboardOutcome::EmittedViaOsc52 => "✓ Copied via terminal (OSC 52)",
        ClipboardOutcome::FailedNoClipboard => {
            "✗ Copy failed: no clipboard available; Shift+drag copies via the terminal"
        }
        ClipboardOutcome::FailedOther => {
            "✗ Copy failed: clipboard write error; Shift+drag copies via the terminal"
        }
    }
}

pub(super) fn clear_textarea(textarea: &mut TextArea<'_>) {
    *textarea = TextArea::default();
    configure_textarea(textarea);
}

pub(super) fn set_input_text(textarea: &mut TextArea<'_>, text: &str) {
    let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    *textarea = TextArea::from(lines);
    configure_textarea(textarea);
    // End of *text*, not end of line: `End` alone stops at the end of the
    // first logical line, so a multi-line entry would recall with the
    // cursor mid-text and `↓` would page through it before recalling.
    textarea.move_cursor(ratatui_textarea::CursorMove::Bottom);
    textarea.move_cursor(ratatui_textarea::CursorMove::End);
}

/// Hard upper bound on a single paste. Anything larger exceeds the context of
/// most LLMs anyway and is rejected to protect against memory blow-ups.
pub(super) const MAX_PASTE_BYTES: usize = 1024 * 1024;

pub(super) fn paste_text(state: &mut AppState, textarea: &mut TextArea<'_>, text: &str) {
    if text.len() > MAX_PASTE_BYTES {
        state.set_toast(format!(
            "✗ Paste rejected: larger than {} MB",
            MAX_PASTE_BYTES / (1024 * 1024)
        ));
        return;
    }
    state.exit_input_history_browsing(&textarea.lines().join("\n"));
    let dedented_text = dedent(text);
    // One chunk insert refreshes the textarea's screen map once; per-key
    // input would re-wrap the whole draft for every character.
    match state
        .pasted_blobs
        .collapse(&dedented_text, LARGE_PASTE_CHAR_THRESHOLD)
    {
        Some(marker) => textarea.insert_str(marker),
        None => textarea.insert_str(dedented_text),
    };
}

pub(super) fn scroll_input_at_mouse(
    state: &AppState,
    textarea: &mut TextArea<'_>,
    mouse: crossterm::event::MouseEvent,
) -> bool {
    use crossterm::event::MouseEventKind;

    if matches!(
        mouse.kind,
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
    ) && state.layout.input_area.contains(mouse.column, mouse.row)
        && !state.focus.is_modal()
        && !matches!(state.slash_overlay, SlashOverlay::SessionPicker(_))
    {
        let delta = if matches!(mouse.kind, MouseEventKind::ScrollUp) {
            -1i16
        } else {
            1i16
        };
        textarea.scroll(ratatui_textarea::Scrolling::Delta {
            rows: delta,
            cols: 0,
        });
        true
    } else {
        false
    }
}

/// Dedent `text`: remove the common leading whitespace from all non-empty
/// lines (via `textwrap::dedent`), then strip leading/trailing blank-only lines.
pub(super) fn dedent(text: &str) -> String {
    let dedented = textwrap::dedent(text);
    let lines: Vec<&str> = dedented.lines().collect();
    let Some(start) = lines.iter().position(|l| !l.trim().is_empty()) else {
        return String::new();
    };
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map(|i| i + 1)
        .unwrap_or(lines.len());
    lines[start..end].join("\n")
}

/// Place the cursor using the textarea's own wrapped screen map.
/// Returns `false` for points outside the content area.
fn move_input_cursor_to_mouse(
    textarea: &mut TextArea<'_>,
    area: ratatui::layout::Rect,
    scroll_top: usize,
    column: u16,
    row: u16,
) -> bool {
    use ratatui_textarea::CursorMove;

    if !area.contains(ratatui::layout::Position::new(column, row)) || column <= area.x {
        return false;
    }
    let target_row = scroll_top.saturating_add((row - area.y) as usize);
    let target_column = (column - area.x - 1) as usize;

    // The dependency exposes screen positions but not screen-to-data conversion.
    // Its native movements preserve wrapping, tabs, and Unicode display widths.
    textarea.move_cursor(CursorMove::Head);
    loop {
        let current_row = textarea.screen_cursor().row;
        if current_row == target_row {
            break;
        }
        textarea.move_cursor(if current_row < target_row {
            CursorMove::Down
        } else {
            CursorMove::Up
        });
        if textarea.screen_cursor().row == current_row {
            textarea.move_cursor(CursorMove::End);
            return true;
        }
    }
    loop {
        let previous_cursor = textarea.cursor();
        textarea.move_cursor(CursorMove::Forward);
        let screen_cursor = textarea.screen_cursor();
        if screen_cursor.row != target_row || screen_cursor.col > target_column {
            textarea.move_cursor(CursorMove::Back);
            break;
        }
        if textarea.cursor() == previous_cursor {
            break;
        }
    }
    true
}

/// Loads a history entry into the textarea. Returns `true` when a history
/// entry was loaded. `↑` lands the cursor on the visually first rendered
/// row ("read from the start"); `↓` lands it on the visually last rendered
/// row ("continue at the end"), so the opposite key recalls again with a
/// single press. A fresh textarea has no wrapped screen map before its
/// next render, so `Jump` would resolve in logical coordinates; the
/// screen-space `Up`/`Down` moves walk from the `End` position to the
/// requested boundary of the actual rendered rows.
pub(super) fn load_history_into_textarea(
    direction: HistoryDirection,
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
) -> bool {
    let current = textarea.lines().join("\n");
    if let Some(loaded) = state.navigate_input_message_history(direction, &current) {
        set_input_text(textarea, &loaded);
        // The fresh textarea starts with the fallback screen map (one row
        // per logical line). After the next render the wrapped map may have
        // more rows, but the *logical* bottom still maps to the last
        // rendered row — so both placements below are render-stable.
        match direction {
            HistoryDirection::Up => {
                textarea.move_cursor(ratatui_textarea::CursorMove::Top);
                textarea.move_cursor(ratatui_textarea::CursorMove::Head);
            }
            // `↓` continues at the end: `set_input_text` already put the
            // cursor on the last row of the fallback map, which corresponds
            // to the last logical line — the last rendered row once the
            // wrapped map is built on the next draw.
            HistoryDirection::Down => {}
        }
        true
    } else {
        false
    }
}
