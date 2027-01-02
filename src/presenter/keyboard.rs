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

//! Pure keyboard event handling.

use super::TextareaContext;
use crate::agent::AgentMode;
use crate::slash_command::{
    parse_slash_command_invocation, SlashCommand, SlashCommandInvocation, MODELS_COMMAND_NAME,
};
use crate::tui_reducer_state::{
    AbortConfirmFocus, AppState, ConfirmKey, ConversationView, Effect, EngineSaveFocus, Focus,
    HistoryDirection, InputEvent, NameCursorMove, PromptButton, SlashOverlay, TuiMode,
    UserMessageState, HELP_HORIZONTAL_SCROLL_COLUMNS,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::Instant;
use uuid::Uuid;

// ─── Keyboard routing ─────────────────────────────────────────────────────────

pub(super) fn route_keyboard(
    state: &mut AppState,
    event: InputEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    if state.abort_confirm.is_some() {
        return keyboard_abort_confirm(state, event, textarea);
    }
    if event == InputEvent::ShowStatus {
        return toggle_status_popup(state);
    }
    match &state.focus {
        Focus::HelpPopup => keyboard_help(state, event),
        Focus::AgentsPopup => keyboard_agents_popup(state, event),
        Focus::StatusPopup => keyboard_status_popup(state, event),
        Focus::BoardPopup => keyboard_board_popup(state, event),
        Focus::ToolApproval { .. } if state.visible_grant_dialog().is_some() => {
            keyboard_grant_dialog(state, event)
        }
        Focus::ToolApproval { .. } => keyboard_approval(state, event, textarea),
        Focus::MainInput => keyboard_main(state, event, textarea),
    }
}

/// The abort dialog is modal without adding a `TuiMode` or `Focus` variant:
/// its exact call id in `AppState::abort_confirm` owns this routing ahead of
/// approvals, popups, slash commands and normal prompt submission.
fn keyboard_abort_confirm(
    state: &mut AppState,
    event: InputEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    match event {
        InputEvent::Escape | InputEvent::CtrlC => state.cancel_abort_confirm(),
        // External signals still stop the process; this is not the ctrl-c key.
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::Paste(text) => vec![Effect::Paste(text)],
        InputEvent::ParentView => vec![Effect::TextareaKey(parent_view_key_event())],
        InputEvent::KeyInput(key_event) if is_focus_cycle_key(&key_event).is_some() => {
            state.cycle_abort_confirm_focus();
            vec![]
        }
        InputEvent::KeyInput(key_event) if is_activation_key(&key_event) => {
            match state.abort_confirm.as_ref().map(|dialog| dialog.focus) {
                Some(AbortConfirmFocus::Abort) => {
                    state.confirm_abort_tool(state.pasted_blobs.expand(&textarea.text))
                }
                Some(AbortConfirmFocus::Back) => state.cancel_abort_confirm(),
                None => vec![],
            }
        }
        InputEvent::KeyInput(key_event) => vec![Effect::TextareaKey(key_event)],
        // The dialog owns every other key as reason input. In particular these
        // leader chords are text/edit gestures, not global popups or commands.
        InputEvent::ShowHelp => vec![Effect::TextareaKey(KeyEvent::new(
            KeyCode::F(1),
            KeyModifiers::NONE,
        ))],
        InputEvent::ShowAgents => vec![Effect::TextareaKey(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::NONE,
        ))],
        InputEvent::ToggleFavoriteModel => vec![Effect::TextareaKey(KeyEvent::new(
            KeyCode::Char('f'),
            KeyModifiers::NONE,
        ))],
        InputEvent::ShowStatus => vec![Effect::TextareaKey(KeyEvent::new(
            KeyCode::Char('s'),
            KeyModifiers::NONE,
        ))],
    }
}

/// `ctrl-x s`: close the status popup when open, otherwise request a snapshot
/// of the viewed conversation from any focus (modal popups, approvals, busy).
fn toggle_status_popup(state: &mut AppState) -> Vec<Effect> {
    if state.show_status_popup() {
        state.close_status_popup();
        return vec![];
    }
    vec![Effect::ShowStatus {
        run_id: state.viewed_subagent_run_id(),
    }]
}

fn keyboard_help(state: &mut AppState, event: InputEvent) -> Vec<Effect> {
    match event {
        InputEvent::ShowHelp | InputEvent::Escape => {
            // Closing help resumes an outstanding tool approval rather than
            // the main input — otherwise the slash-command-capable input
            // would take over while a tool still awaits its verdict.
            state.restore_focus_after_help();
            state.help_popup.help_scroll_offset = 0;
            state.help_popup.help_scroll_x = 0;
            state.clear_help_selection();
            vec![]
        }
        InputEvent::ShowAgents => {
            state.help_popup.help_scroll_offset = 0;
            state.help_popup.help_scroll_x = 0;
            state.open_agents_popup();
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::CtrlC => handle_ctrl_c_generic(state, true),
        InputEvent::ToggleFavoriteModel | InputEvent::ShowStatus => vec![],
        InputEvent::ParentView => vec![],
        InputEvent::KeyInput(key_event) => {
            match key_event.code {
                KeyCode::Up => {
                    state.help_scroll_up(1);
                }
                KeyCode::Down => {
                    state.help_scroll_down(1);
                }
                KeyCode::Left => {
                    state.help_scroll_left(HELP_HORIZONTAL_SCROLL_COLUMNS);
                }
                KeyCode::Right => {
                    state.help_scroll_right(HELP_HORIZONTAL_SCROLL_COLUMNS);
                }
                KeyCode::PageUp => {
                    state.help_scroll_up(3);
                }
                KeyCode::PageDown => {
                    state.help_scroll_down(3);
                }
                _ => {}
            }
            vec![]
        }
        InputEvent::Paste(_) => vec![],
    }
}

fn keyboard_status_popup(state: &mut AppState, event: InputEvent) -> Vec<Effect> {
    match event {
        InputEvent::Escape => {
            state.close_status_popup();
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::CtrlC => handle_ctrl_c_generic(state, true),
        InputEvent::ShowAgents => {
            state.close_status_popup();
            state.open_agents_popup();
            vec![]
        }
        InputEvent::KeyInput(key_event) => {
            let page = state
                .layout
                .status_popup
                .visible_rows
                .saturating_sub(1)
                .max(1) as isize;
            match key_event.code {
                KeyCode::Up => state.status_popup_scroll(-1),
                KeyCode::Down => state.status_popup_scroll(1),
                KeyCode::PageUp => state.status_popup_scroll(-page),
                KeyCode::PageDown => state.status_popup_scroll(page),
                KeyCode::Home => state.status_popup_scroll(isize::MIN),
                KeyCode::End => state.status_popup_scroll(isize::MAX),
                _ => {}
            }
            vec![]
        }
        _ => vec![],
    }
}

fn keyboard_board_popup(state: &mut AppState, event: InputEvent) -> Vec<Effect> {
    match event {
        InputEvent::Escape => {
            state.close_board_popup();
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::CtrlC => handle_ctrl_c_generic(state, true),
        InputEvent::KeyInput(key_event) => {
            let page = state
                .layout
                .board_popup
                .visible_rows
                .saturating_sub(1)
                .max(1) as isize;
            match key_event.code {
                KeyCode::Up => state.board_popup_scroll(-1),
                KeyCode::Down => state.board_popup_scroll(1),
                KeyCode::PageUp => state.board_popup_scroll(-page),
                KeyCode::PageDown => state.board_popup_scroll(page),
                KeyCode::Home => state.board_popup_scroll(isize::MIN),
                KeyCode::End => state.board_popup_scroll(isize::MAX),
                _ => {}
            }
            vec![]
        }
        _ => vec![],
    }
}

fn keyboard_agents_popup(state: &mut AppState, event: InputEvent) -> Vec<Effect> {
    match event {
        InputEvent::ShowAgents | InputEvent::Escape => {
            state.close_agents_popup();
            vec![]
        }
        InputEvent::ToggleFavoriteModel | InputEvent::ShowStatus => vec![],
        InputEvent::ShowHelp => {
            state.focus = Focus::HelpPopup;
            state.clear_help_selection();
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::CtrlC => handle_ctrl_c_generic(state, true),
        InputEvent::ParentView | InputEvent::Paste(_) => vec![],
        InputEvent::KeyInput(key_event) => {
            let page = state
                .layout
                .agents_popup
                .visible_rows
                .saturating_sub(1)
                .max(1) as isize;
            let now = Instant::now();
            match key_event.code {
                KeyCode::Up => state.agents_popup_move_selection(-1, now),
                KeyCode::Down => state.agents_popup_move_selection(1, now),
                KeyCode::PageUp => state.agents_popup_move_selection(-page, now),
                KeyCode::PageDown => state.agents_popup_move_selection(page, now),
                KeyCode::Enter => return state.activate_agents_popup_selection(now),
                _ => {}
            }
            vec![]
        }
    }
}

/// Plain `ctrl-p` as the textarea sees it, for contexts where the
/// `ctrl-x p` parent-view chord does not navigate.
///
/// Outside a subagent view the ParentView input is forwarded to the
/// textarea as this event, which `ratatui-textarea` maps to cursor-up
/// (readline "previous line").
fn parent_view_key_event() -> crossterm::event::KeyEvent {
    crossterm::event::KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL)
}

/// A bare `Enter` (no newline-inserting modifier) activates a prompt button.
fn is_activation_key(key_event: &crossterm::event::KeyEvent) -> bool {
    key_event.code == KeyCode::Enter
        && !key_event
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
}

fn is_focus_cycle_key(key_event: &crossterm::event::KeyEvent) -> Option<bool> {
    match key_event.code {
        KeyCode::Tab => Some(false),
        KeyCode::BackTab => Some(true),
        _ => None,
    }
}

/// Keys of the grant dialog. While a rule is edited, typing edits it, ←/→/Home/End
/// move the caret, Enter keeps it and Esc restores it. Otherwise ↑/↓ move the focus over the rows,
/// Tab cycles the first row and the buttons, ←/→ or Space change the focused
/// row's selection, Enter edits the focused rule,
/// Enter on a button activates it and Esc goes back.
fn keyboard_grant_dialog(state: &mut AppState, event: InputEvent) -> Vec<Effect> {
    let editing = state
        .grant_dialog
        .as_ref()
        .is_some_and(|dialog| dialog.editing.is_some());
    if editing {
        match event {
            InputEvent::Escape | InputEvent::CtrlC => state.end_grant_edit(false),
            InputEvent::StopSignal => return handle_stop_signal(state),
            InputEvent::KeyInput(key_event) => match key_event.code {
                KeyCode::Enter => state.end_grant_edit(true),
                KeyCode::Backspace => state.delete_grant_edit(false),
                KeyCode::Delete => state.delete_grant_edit_forward(),
                KeyCode::Left => state.move_grant_edit_cursor(NameCursorMove::Left),
                KeyCode::Right => state.move_grant_edit_cursor(NameCursorMove::Right),
                KeyCode::Home => state.move_grant_edit_cursor(NameCursorMove::Start),
                KeyCode::End => state.move_grant_edit_cursor(NameCursorMove::End),
                KeyCode::Char('u') if key_event.modifiers.contains(KeyModifiers::CONTROL) => {
                    state.delete_grant_edit(true)
                }
                KeyCode::Char(character)
                    if !key_event
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    state.type_grant_edit(&character.to_string())
                }
                _ => {}
            },
            InputEvent::Paste(text) => state.type_grant_edit(&text),
            _ => {}
        }
        return vec![];
    }
    match event {
        InputEvent::Escape | InputEvent::CtrlC => {
            state.close_grant_dialog();
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::KeyInput(key_event) if is_focus_cycle_key(&key_event).is_some() => {
            state.cycle_grant_focus(is_focus_cycle_key(&key_event) == Some(true));
            vec![]
        }
        InputEvent::KeyInput(key_event) if is_activation_key(&key_event) => {
            state.activate_grant_dialog_focus()
        }
        InputEvent::KeyInput(key_event) => {
            match key_event.code {
                KeyCode::Up => state.move_grant_row_focus(true),
                KeyCode::Down => state.move_grant_row_focus(false),
                KeyCode::Left => state.cycle_grant_focused(false),
                KeyCode::Right => state.cycle_grant_focused(true),
                KeyCode::Char(' ') => state.toggle_grant_focused(),
                KeyCode::PageUp | KeyCode::PageDown => {
                    let page =
                        state.layout.grant_dialog.body_rows.saturating_sub(1).max(1) as isize;
                    state.scroll_grant_dialog(if key_event.code == KeyCode::PageUp {
                        -page
                    } else {
                        page
                    });
                }
                KeyCode::Home => state.scroll_grant_dialog(isize::MIN),
                KeyCode::End => state.scroll_grant_dialog(isize::MAX),
                _ => {}
            }
            vec![]
        }
        _ => vec![],
    }
}

fn keyboard_approval(
    state: &mut AppState,
    event: InputEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    let tool_id = match &state.focus {
        Focus::ToolApproval { tool_id, .. } => *tool_id,
        _ => return vec![],
    };
    match event {
        InputEvent::CtrlC => {
            state.focus = Focus::MainInput;
            // No reason given — deny silently without an implicit user message.
            vec![
                Effect::DenyTool {
                    id: tool_id,
                    reason: String::new(),
                },
                Effect::RestoreSlashOverlay,
            ]
        }
        // Esc never resolves an approval; it only drops button focus.
        InputEvent::Escape => {
            state.prompt_button_focus = None;
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::KeyInput(key_event) if is_focus_cycle_key(&key_event).is_some() => {
            state.cycle_prompt_button(is_focus_cycle_key(&key_event) == Some(true));
            vec![]
        }
        InputEvent::KeyInput(key_event) if is_activation_key(&key_event) => {
            match state.focused_prompt_button() {
                Some(PromptButton::Approve) => {
                    state.focus = Focus::MainInput;
                    // The text in the input field is ignored and kept.
                    vec![
                        Effect::ApproveTool { id: tool_id },
                        Effect::RestoreSlashOverlay,
                    ]
                }
                Some(PromptButton::Grant) => vec![Effect::RequestGrantPreview { id: tool_id }],
                Some(PromptButton::Deny) => {
                    state.focus = Focus::MainInput;
                    vec![
                        Effect::DenyTool {
                            id: tool_id,
                            reason: state.pasted_blobs.expand(&textarea.text),
                        },
                        Effect::ClearTextarea,
                        Effect::RestoreSlashOverlay,
                    ]
                }
                Some(PromptButton::GoToAgent) => state.go_to_prompt_owner(),
                _ => vec![],
            }
        }
        InputEvent::KeyInput(key_event) => vec![Effect::TextareaKey(key_event)],
        InputEvent::ParentView => vec![Effect::TextareaKey(parent_view_key_event())],
        InputEvent::ToggleFavoriteModel | InputEvent::ShowStatus => vec![],
        InputEvent::ShowHelp => {
            state.focus = Focus::HelpPopup;
            state.clear_help_selection();
            vec![]
        }
        InputEvent::ShowAgents => {
            state.open_agents_popup();
            vec![]
        }
        InputEvent::Paste(text) => vec![Effect::Paste(text)],
    }
}

fn keyboard_main(
    state: &mut AppState,
    event: InputEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    if matches!(state.mode, TuiMode::ClarifyPending { .. }) {
        return keyboard_clarify(state, event, textarea);
    }
    if matches!(state.slash_overlay, SlashOverlay::SessionPicker(_)) {
        return keyboard_session_picker(state, event);
    }
    match event {
        InputEvent::ShowHelp => {
            state.focus = Focus::HelpPopup;
            state.clear_help_selection();
            vec![]
        }
        InputEvent::ShowAgents => {
            state.open_agents_popup();
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::CtrlC => handle_ctrl_c_generic(state, textarea.is_empty),
        InputEvent::ToggleFavoriteModel => toggle_highlighted_model_favorite(state),
        InputEvent::ShowStatus => vec![],
        InputEvent::ParentView
            if matches!(state.active_view, ConversationView::Subagent { .. }) =>
        {
            state.switch_to_parent_view();
            vec![]
        }
        InputEvent::ParentView => handle_key_main(state, parent_view_key_event(), textarea),
        InputEvent::Escape => handle_escape_main(state, textarea),
        InputEvent::Paste(text) => vec![Effect::Paste(text)],
        InputEvent::KeyInput(key_event) => handle_key_main(state, key_event, textarea),
    }
}
/// Leaves `ClarifyPending` for `Pending`, returning the id of the clarify
/// question that was on screen.
fn take_clarify_id(state: &mut AppState) -> Option<Uuid> {
    let TuiMode::ClarifyPending { id, .. } = state.mode else {
        return None;
    };
    state.mode = TuiMode::Pending;
    Some(id)
}

fn keyboard_clarify(
    state: &mut AppState,
    event: InputEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    match event {
        InputEvent::ShowHelp => {
            state.focus = Focus::HelpPopup;
            state.clear_help_selection();
            vec![]
        }
        InputEvent::ShowAgents => {
            state.open_agents_popup();
            vec![]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::CtrlC => {
            let Some(id) = take_clarify_id(state) else {
                return vec![];
            };
            vec![Effect::AbortClarify { id }, Effect::RestoreSlashOverlay]
        }
        // Esc drops button focus and clears typed text; aborting needs the
        // Cancel button.
        InputEvent::Escape => {
            state.prompt_button_focus = None;
            if textarea.is_empty {
                vec![]
            } else {
                vec![Effect::ClearTextarea]
            }
        }
        InputEvent::Paste(text) => vec![Effect::Paste(text)],
        InputEvent::ParentView
            if matches!(state.active_view, ConversationView::Subagent { .. }) =>
        {
            state.switch_to_parent_view();
            vec![]
        }
        InputEvent::ParentView => vec![Effect::TextareaKey(parent_view_key_event())],
        InputEvent::ToggleFavoriteModel | InputEvent::ShowStatus => vec![],
        InputEvent::KeyInput(key_event) if is_focus_cycle_key(&key_event).is_some() => {
            state.cycle_prompt_button(is_focus_cycle_key(&key_event) == Some(true));
            vec![]
        }
        InputEvent::KeyInput(key_event) if is_activation_key(&key_event) => {
            match state.focused_prompt_button() {
                Some(PromptButton::ClarifyOk) => {
                    let Some(id) = take_clarify_id(state) else {
                        return vec![];
                    };
                    vec![
                        Effect::AnswerClarify {
                            id,
                            answer: state.pasted_blobs.expand(&textarea.text),
                        },
                        Effect::ClearTextarea,
                        Effect::RestoreSlashOverlay,
                    ]
                }
                Some(PromptButton::ClarifyCancel) => {
                    let Some(id) = take_clarify_id(state) else {
                        return vec![];
                    };
                    vec![Effect::AbortClarify { id }, Effect::RestoreSlashOverlay]
                }
                Some(PromptButton::GoToAgent) => state.go_to_prompt_owner(),
                _ => vec![],
            }
        }
        InputEvent::KeyInput(key_event) if key_event.code == KeyCode::Up => {
            state.clarify_scroll_up(1);
            vec![]
        }
        InputEvent::KeyInput(key_event) if key_event.code == KeyCode::Down => {
            state.clarify_scroll_down(1);
            vec![]
        }
        InputEvent::KeyInput(key_event) if key_event.code == KeyCode::PageUp => {
            state.clarify_scroll_up(5);
            vec![]
        }
        InputEvent::KeyInput(key_event) if key_event.code == KeyCode::PageDown => {
            state.clarify_scroll_down(5);
            vec![]
        }
        InputEvent::KeyInput(key_event) => vec![Effect::TextareaKey(key_event)],
    }
}

/// Returns the mode a `DoublePressAbort` wraps, or `mode` itself when it
/// isn't one. Used to detect the *real* underlying state (e.g. truly Idle)
/// even while a confirm window armed by the other key is pending.
fn effective_mode(mode: &TuiMode) -> &TuiMode {
    match mode {
        TuiMode::DoublePressAbort { return_to, .. } => return_to,
        other => other,
    }
}

/// External SIGINT/SIGTERM, whatever the focus. Idle quits at once. A run in
/// progress (including a live subagent) is stopped, and the TUI quits when the
/// agent reports it idle or killed (`domain_aborting`).
fn handle_stop_signal(state: &mut AppState) -> Vec<Effect> {
    if matches!(state.agent_mode(), AgentMode::Idle) {
        return vec![Effect::Quit];
    }
    tracing::info!("external stop signal: entering Aborting, stop requested");
    state.mode = TuiMode::Aborting;
    state.aborting_exit = true;
    vec![Effect::StopAgent]
}

/// ctrl-c logic for non-approval contexts.
fn handle_ctrl_c_generic(state: &mut AppState, textarea_is_empty: bool) -> Vec<Effect> {
    let mode_is_idle = matches!(effective_mode(&state.mode), TuiMode::Idle);

    // Busy with non-empty input: clear the textarea first.
    if !mode_is_idle && !textarea_is_empty {
        let effects = vec![Effect::ClearTextarea];
        // Reset double-press state by restoring mode if in double-press.
        if let TuiMode::DoublePressAbort { return_to, .. } = std::mem::replace(
            &mut state.mode,
            TuiMode::Idle, // placeholder, overwritten below
        ) {
            state.mode = *return_to;
        }
        return effects;
    }

    let current_mode = std::mem::replace(&mut state.mode, TuiMode::Idle);

    match current_mode {
        TuiMode::DoublePressAbort {
            return_to,
            armed_by: ConfirmKey::CtrlC,
            ..
        } => {
            if matches!(*return_to, TuiMode::Idle) {
                // Idle double-press → quit.
                state.mode = TuiMode::Idle;
                vec![Effect::Quit]
            } else {
                // Busy double-press → stop agent and exit TUI on done.
                tracing::info!("double ctrl-c: entering Aborting, stop requested");
                state.mode = TuiMode::Aborting;
                state.aborting_exit = true;
                vec![Effect::StopAgent]
            }
        }
        TuiMode::DoublePressAbort {
            return_to,
            armed_by: ConfirmKey::Escape,
            ..
        } => {
            // Esc armed the pending confirm, not ctrl-c: this ctrl-c press
            // does not confirm Esc's action. Start ctrl-c's own fresh
            // confirm window against the real underlying mode instead.
            state.mode = TuiMode::DoublePressAbort {
                pressed_at: Instant::now(),
                return_to,
                armed_by: ConfirmKey::CtrlC,
            };
            vec![]
        }
        mode => {
            // First press: enter double-press abort mode.
            state.mode = TuiMode::DoublePressAbort {
                pressed_at: Instant::now(),
                return_to: Box::new(mode),
                armed_by: ConfirmKey::CtrlC,
            };
            vec![]
        }
    }
}

fn handle_escape_main(state: &mut AppState, textarea: &TextareaContext) -> Vec<Effect> {
    // An open slash overlay is the innermost dismissible thing on screen, so
    // it consumes Esc before the draft-clearing / abort-confirm ladder.
    //
    // Every slash overlay (including `Suggestions`) is purely a function of
    // the current draft text (see `AppState::refresh_slash_overlay`, called
    // by the Driver after every action). Hiding the overlay here without
    // also clearing the draft would be undone on the very next recompute —
    // the same still-matching text would immediately reopen it, making Esc
    // look like a no-op. So Esc always clears the draft alongside hiding
    // the overlay, matching the plain "Esc clears a non-empty draft"
    // behavior below.
    // The parameter popup is the innermost layer of the model picker: Esc
    // returns to the model list and keeps the draft, discarding only the
    // popup's edits.
    if let SlashOverlay::ModelPicker {
        parameters: Some(_),
        ..
    } = state.slash_overlay
    {
        state.leave_model_parameters();
        return vec![];
    }
    if state.slash_overlay.is_visible() {
        state.slash_overlay = SlashOverlay::Hidden;
        state.history_index = None;
        state.draft = String::new();
        return vec![Effect::ClearTextarea];
    }

    if matches!(state.active_view, ConversationView::Root)
        && state.history_index.is_none()
        && !state.slash_overlay.is_visible()
        && !state.focus.is_modal()
        && !matches!(state.focus, Focus::ToolApproval { .. })
        && !matches!(state.mode, TuiMode::ClarifyPending { .. })
        && state.grant_dialog.is_none()
        && state.completion.as_ref().is_some_and(|completion_state| {
            completion_state.visibility == crate::tui_reducer_state::CompletionVisibility::Visible
                && !completion_state.query.dismissed
        })
    {
        if let Some(completion_state) = state.completion.as_mut() {
            completion_state.dismiss();
        }
        state.layout.inline_completion = Default::default();
        state.inline_completion_drag_start = None;
        state.inline_completion_drag_end = None;
        state.completion_click = None;
        return vec![];
    }

    let mode_is_idle = matches!(effective_mode(&state.mode), TuiMode::Idle);

    if mode_is_idle {
        // Idle: clear textarea and reset history. This always executes
        // immediately (single press, never quits) even when a ctrl-c
        // confirm window is pending — Esc dismisses that pending quit
        // rather than confirming it.
        state.history_index = None;
        state.draft = String::new();
        state.mode = TuiMode::Idle;
        return vec![Effect::ClearTextarea];
    }

    // Busy with non-empty input: clear first.
    if !textarea.is_empty {
        state.history_index = None;
        state.draft = String::new();
        // Reset double-press state.
        if let TuiMode::DoublePressAbort { return_to, .. } =
            std::mem::replace(&mut state.mode, TuiMode::Idle)
        {
            state.mode = *return_to;
        }
        return vec![Effect::ClearTextarea];
    }

    // Busy with empty input: double-press → stop, but stay in the TUI.
    // Unlike ctrl-c, Esc does not set aborting_exit; the TUI remains open
    // when StreamCancelled transitions mode to Idle.
    let current_mode = std::mem::replace(&mut state.mode, TuiMode::Idle);
    match current_mode {
        TuiMode::DoublePressAbort {
            return_to,
            armed_by: ConfirmKey::Escape,
            ..
        } => {
            // Enter Aborting for visual feedback ("Aborting…" in footer +
            // spinner) but leave aborting_exit = false so the Driver stays open.
            state.mode = TuiMode::Aborting;
            let _ = return_to;
            vec![Effect::StopAgent]
        }
        TuiMode::DoublePressAbort {
            return_to,
            armed_by: ConfirmKey::CtrlC,
            ..
        } => {
            // ctrl-c armed the pending confirm, not Esc: this Esc press
            // does not confirm ctrl-c's quit. Start Esc's own fresh
            // confirm window against the real underlying mode instead.
            state.mode = TuiMode::DoublePressAbort {
                pressed_at: Instant::now(),
                return_to,
                armed_by: ConfirmKey::Escape,
            };
            vec![]
        }
        mode => {
            state.mode = TuiMode::DoublePressAbort {
                pressed_at: Instant::now(),
                return_to: Box::new(mode),
                armed_by: ConfirmKey::Escape,
            };
            vec![]
        }
    }
}

/// Translate a recognized slash command into its effects.
///
/// `/clear`, `/session`, `/compact` and `/agents` clear the input first so the command line never
/// lingers as a draft. `/models` instead normalizes the draft to the
/// canonical `/models <filter>` form and leaves it in the textarea: the
/// picker it opens stays keyed off that text, so further typing narrows the
/// already-fetched catalog live instead of being silently dropped. None of
/// these commands commits a user bubble: a command is an instruction to the
/// TUI, not a turn in the conversation.
fn slash_command_effects(state: &mut AppState, invocation: SlashCommandInvocation) -> Vec<Effect> {
    if matches!(state.active_view, ConversationView::Subagent { .. })
        && invocation.command == SlashCommand::Compact
    {
        state.push_notice_to(
            state.viewed_subagent_run_id(),
            "Manual compaction is available only in the root conversation.".into(),
        );
        return vec![Effect::ClearTextarea];
    }
    match invocation.command {
        SlashCommand::Models => {
            let filter = invocation.argument;
            let normalized_draft = format!(
                "{MODELS_COMMAND_NAME} {}",
                filter.clone().unwrap_or_default()
            );
            vec![
                Effect::SetInputText(normalized_draft),
                Effect::ListModels { filter },
            ]
        }
        SlashCommand::Clear => vec![Effect::ClearTextarea, Effect::ClearConversation],
        SlashCommand::Session => vec![Effect::ClearTextarea, Effect::ListSessions],
        SlashCommand::Agents => {
            state.open_agents_popup();
            vec![Effect::ClearTextarea]
        }
        SlashCommand::Compact => vec![Effect::ClearTextarea, Effect::Compact],
        SlashCommand::Board => {
            state.open_board_popup();
            vec![Effect::ClearTextarea]
        }
        SlashCommand::Status => vec![
            Effect::ClearTextarea,
            Effect::ShowStatus {
                run_id: state.viewed_subagent_run_id(),
            },
        ],
    }
}

fn keyboard_session_picker(state: &mut AppState, event: InputEvent) -> Vec<Effect> {
    match event {
        InputEvent::Escape => {
            state.slash_overlay = SlashOverlay::Hidden;
            vec![Effect::CancelSessionSelection, Effect::ClearTextarea]
        }
        InputEvent::StopSignal => handle_stop_signal(state),
        InputEvent::CtrlC => handle_ctrl_c_generic(state, true),
        InputEvent::ShowHelp => {
            state.focus = Focus::HelpPopup;
            vec![]
        }
        InputEvent::ShowAgents => {
            state.open_agents_popup();
            vec![]
        }
        InputEvent::ToggleFavoriteModel | InputEvent::ShowStatus => vec![],
        InputEvent::ParentView => vec![],
        InputEvent::KeyInput(key) => {
            let page_entry_count = state.layout.slash_overlay.page_entry_count();
            let SlashOverlay::SessionPicker(picker) = &mut state.slash_overlay else {
                return vec![];
            };
            if picker.phase != crate::tui_reducer_state::SessionPickerPhase::Ready {
                return vec![];
            }
            match key.code {
                KeyCode::Up => picker.move_selection(-1),
                KeyCode::Down => picker.move_selection(1),
                KeyCode::PageUp => picker.move_selection(-page_entry_count),
                KeyCode::PageDown => picker.move_selection(page_entry_count),
                KeyCode::Tab => picker.cycle_action(false),
                KeyCode::BackTab => picker.cycle_action(true),
                KeyCode::Enter if key.modifiers.is_empty() => {
                    return confirm_session_picker_selection(picker);
                }
                _ => {}
            }
            vec![]
        }
        InputEvent::Paste(_) => vec![],
    }
}

/// Run the focused button on the highlighted session (`enter`, double-click
/// on a row, or click on a button).
pub(super) fn confirm_session_picker_selection(
    picker: &mut crate::tui_reducer_state::SessionPicker,
) -> Vec<Effect> {
    let Some(source_id) = picker.selected().map(|choice| choice.session_id) else {
        return vec![];
    };
    match picker.action {
        crate::tui_reducer_state::SessionAction::Delete => {
            picker.phase = crate::tui_reducer_state::SessionPickerPhase::Deleting;
            picker.error = None;
            vec![Effect::DeleteSession { source_id }]
        }
        action => vec![Effect::SelectSession { source_id, action }],
    }
}

/// Run the highlighted command suggestion (`enter` or double-click).
pub(super) fn activate_selected_slash_suggestion(state: &mut AppState) -> Vec<Effect> {
    let Some(command) = state.selected_slash_command().map(|info| info.command) else {
        return vec![];
    };
    state.slash_overlay = SlashOverlay::Hidden;
    slash_command_effects(
        state,
        SlashCommandInvocation {
            command,
            argument: None,
        },
    )
}

/// Toggle the favorite of the highlighted `/models` picker row
/// (`ctrl-x f`). A no-op when no model is highlighted — including when the
/// picker is not open at all.
fn toggle_highlighted_model_favorite(state: &mut AppState) -> Vec<Effect> {
    state
        .highlighted_model_identity()
        .map(|(provider_connection, model_id, is_favorite)| {
            vec![Effect::SetFavoriteModel {
                provider_connection,
                model_id,
                favorite: !is_favorite,
            }]
        })
        .unwrap_or_default()
}

/// Keys while the `/models` picker is open. The list selects and opens the
/// parameter popup, and typing falls through to the draft so it narrows the
/// list. The popup owns every key, so the filter cannot change under it.
/// Returns `None` when the key is left to the normal draft handling.
fn handle_model_picker_key(
    state: &mut AppState,
    key_event: crossterm::event::KeyEvent,
) -> Option<Vec<Effect>> {
    let code = key_event.code;
    let parameters_open = matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker {
            parameters: Some(_),
            ..
        }
    );
    if parameters_open {
        if state.engine_save_form().is_some() {
            return Some(handle_engine_save_key(state, key_event));
        }
        match code {
            KeyCode::Up => state.move_slash_selection(-1),
            KeyCode::Down => state.move_slash_selection(1),
            KeyCode::Left => state.adjust_model_parameter(-1),
            KeyCode::Right => state.adjust_model_parameter(1),
            KeyCode::Tab => state.cycle_model_parameter_focus(false),
            KeyCode::BackTab => state.cycle_model_parameter_focus(true),
            KeyCode::Enter if state.activate_model_parameter_row() => {
                return Some(switch_to_highlighted_model(state));
            }
            _ => {}
        }
        return Some(vec![]);
    }
    match code {
        KeyCode::Up => state.move_slash_selection(-1),
        KeyCode::Down => state.move_slash_selection(1),
        KeyCode::PageUp => {
            let page_entry_count = state.layout.slash_overlay.page_entry_count();
            state.move_slash_selection(-page_entry_count);
        }
        KeyCode::PageDown => {
            let page_entry_count = state.layout.slash_overlay.page_entry_count();
            state.move_slash_selection(page_entry_count);
        }
        KeyCode::Enter => state.open_model_parameters(),
        _ => return None,
    }
    Some(vec![])
}

/// Keys on the engine save page. Text fields never submit: only Enter on a
/// focused button does. Esc is handled by the global escape ladder.
fn handle_engine_save_key(
    state: &mut AppState,
    key_event: crossterm::event::KeyEvent,
) -> Vec<Effect> {
    match key_event.code {
        KeyCode::Tab => state.cycle_engine_save_focus(false),
        KeyCode::BackTab => state.cycle_engine_save_focus(true),
        KeyCode::Up => state.move_engine_save_row_focus(true),
        KeyCode::Down => state.move_engine_save_row_focus(false),
        KeyCode::Left | KeyCode::Right
            if state
                .engine_save_form()
                .is_some_and(|form| form.focus == EngineSaveFocus::Mode) =>
        {
            state.toggle_engine_save_mode();
        }
        KeyCode::Left => state.engine_save_move_name_cursor(NameCursorMove::Left),
        KeyCode::Right => state.engine_save_move_name_cursor(NameCursorMove::Right),
        KeyCode::Home => state.engine_save_move_name_cursor(NameCursorMove::Start),
        KeyCode::End => state.engine_save_move_name_cursor(NameCursorMove::End),
        KeyCode::Delete => state.engine_save_delete(),
        KeyCode::Backspace => state.engine_save_backspace(),
        KeyCode::Enter => return state.activate_engine_save_focus(),
        KeyCode::Char(' ')
            if state
                .engine_save_form()
                .is_some_and(|form| form.focus == EngineSaveFocus::Mode) =>
        {
            state.toggle_engine_save_mode();
        }
        KeyCode::Char(character)
            if !key_event
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            state.engine_save_insert_char(character);
        }
        _ => {}
    }
    Vec::new()
}

/// Close the picker and switch to the highlighted choice, applying any
/// parameters confirmed in the popup.
pub(super) fn switch_to_highlighted_model(state: &mut AppState) -> Vec<Effect> {
    let picked = state
        .selected_model()
        .map(|choice| choice.to_model_selection());
    state.slash_overlay = SlashOverlay::Hidden;
    let mut effects = vec![Effect::ClearTextarea];
    if let Some(model) = picked {
        effects.push(Effect::SwitchModel(model));
    }
    effects
}

fn handle_key_main(
    state: &mut AppState,
    key_event: crossterm::event::KeyEvent,
    textarea: &TextareaContext,
) -> Vec<Effect> {
    // The command suggestion overlay owns navigation, completion, and plain
    // Enter while it is open. Tab replaces the partial command with the
    // canonical name of the highlighted entry; Enter activates that entry.
    // The normal textarea handler remains available when no command
    // suggestions are shown.
    if matches!(state.slash_overlay, SlashOverlay::Suggestions { .. }) {
        match key_event.code {
            KeyCode::Up => {
                state.move_slash_selection(-1);
                return vec![];
            }
            KeyCode::Down => {
                state.move_slash_selection(1);
                return vec![];
            }
            KeyCode::Tab => {
                if let Some(command) = state.selected_slash_command() {
                    return vec![Effect::SetInputText(command.name.to_string())];
                }
            }
            KeyCode::Enter
                if key_event.modifiers.is_empty() && state.selected_slash_command().is_some() =>
            {
                return activate_selected_slash_suggestion(state);
            }
            _ => {}
        }
    }

    // The model picker owns navigation, reasoning-effort selection, and
    // confirmation while it is open; every other key (including plain
    // typing) falls through to the normal input handling.
    if matches!(state.slash_overlay, SlashOverlay::ModelPicker { .. }) {
        if let Some(effects) = handle_model_picker_key(state, key_event) {
            return effects;
        }
    }

    let completion_owner = crate::tui_driver::inline_completion::completion_owner_eligible(state);
    let selected_completion_row = state
        .completion
        .as_ref()
        .and_then(|completion_state| completion_state.selected_name.as_deref());
    let completion_row_is_usable = state
        .layout
        .inline_completion
        .selected_row_is_usable(selected_completion_row);
    if completion_owner
        && state.layout.inline_completion.is_usable()
        && key_event.modifiers.is_empty()
    {
        match key_event.code {
            KeyCode::Up | KeyCode::Down => {
                if let Some(completion_state) = state.completion.as_mut() {
                    if completion_state.can_capture_keys(true) {
                        let previous_selection = completion_state.selected_name.clone();
                        completion_state.navigate(if key_event.code == KeyCode::Up {
                            -1
                        } else {
                            1
                        });
                        if completion_state.selected_name != previous_selection {
                            state.inline_completion_drag_start = None;
                            state.inline_completion_drag_end = None;
                        }
                        return vec![];
                    }
                }
            }
            KeyCode::Tab | KeyCode::Enter if completion_row_is_usable => {
                let contract = crate::tui_driver::inline_completion::draft_snapshot(textarea)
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
            _ => {}
        }
    }

    match key_event.code {
        // shift-enter or alt-enter: insert a newline, exit history browsing.
        KeyCode::Enter
            if key_event.modifiers.contains(KeyModifiers::SHIFT)
                || key_event.modifiers.contains(KeyModifiers::ALT) =>
        {
            vec![Effect::ExitBrowsing, Effect::TextareaKey(key_event)]
        }

        KeyCode::Enter => {
            if let Some(invocation) = parse_slash_command_invocation(&textarea.text) {
                if matches!(
                    invocation.command,
                    SlashCommand::Session
                        | SlashCommand::Compact
                        | SlashCommand::Agents
                        | SlashCommand::Status
                        | SlashCommand::Board
                ) {
                    state.slash_overlay = SlashOverlay::Hidden;
                    return slash_command_effects(state, invocation);
                }
            }
            // Viewing a subagent's drill-in transcript: the subagent
            // conversation doesn't accept input (only one agent loop is
            // driven at a time), and silently steering the *root* agent
            // while a different (subagent) transcript is on screen would be
            // misleading — the user would have no visual confirmation of
            // which conversation their message actually went to. So Enter
            // is a no-op here until per-subagent steering exists (see
            // `docs/known-test-issues.md`).
            if matches!(state.active_view, ConversationView::Subagent { .. }) {
                return vec![];
            }
            let raw_text = &textarea.text;
            if raw_text.trim().is_empty() {
                return vec![];
            }
            // Parsed from the *raw* draft, not the dedented text: the
            // trigger is a `/` in the very first cell of the input, so an
            // indented line stays ordinary chat.
            if let Some(invocation) = parse_slash_command_invocation(raw_text) {
                state.slash_overlay = SlashOverlay::Hidden;
                return slash_command_effects(state, invocation);
            }
            // Bubble and input history must hold the real text, not markers.
            let text = dedent(&state.pasted_blobs.expand(raw_text));
            let mode_is_idle = matches!(state.mode, TuiMode::Idle);
            if mode_is_idle {
                state.push_user_bubble(text.clone(), UserMessageState::Sent);
                state.mode = TuiMode::Pending;
            } else {
                // Stage rather than commit: chronologically-earlier
                // thinking/tool-call content for the in-flight round may not
                // be in `chat_entries` yet (see `queue_steer_message`).
                state.queue_steer_message(text.clone());
            }
            vec![
                Effect::SubmitPrompt {
                    steer: !mode_is_idle,
                },
                Effect::ClearTextarea,
            ]
        }

        KeyCode::PageUp => {
            state.scroll_up(3);
            vec![]
        }

        KeyCode::PageDown => {
            state.scroll_down(3);
            vec![]
        }

        KeyCode::Home | KeyCode::End => vec![Effect::TextareaKey(key_event)],

        KeyCode::Up => {
            // Recall only from the visually first *rendered* row: a long
            // one-line draft wraps, and `↑` must move within it (the
            // textarea's own cursor handling is screen-row aware) instead
            // of replacing the draft with a history entry.
            if textarea.cursor_screen_row == 0 {
                // While already browsing, the textarea holds a recalled
                // entry — saving it would overwrite the preserved draft.
                if state.history_index.is_none() {
                    state.draft = textarea.text.clone();
                }
                vec![Effect::LoadHistory {
                    direction: HistoryDirection::Up,
                }]
            } else {
                vec![Effect::TextareaKey(key_event)]
            }
        }

        KeyCode::Down => {
            // Mirror image of `↑`: recall only from the visually last
            // rendered row.
            if textarea.screen_row_is_last {
                vec![Effect::LoadHistory {
                    direction: HistoryDirection::Down,
                }]
            } else {
                vec![Effect::TextareaKey(key_event)]
            }
        }

        // Cursor movement only (no text edit): stays inside the history
        // browse session; the textarea's own movements keep the wrap-aware
        // cursor rows. Only an actual text edit exits browsing.
        KeyCode::Left | KeyCode::Right => vec![Effect::TextareaKey(key_event)],

        _ => {
            // Any key that edits the text exits history browsing; pure
            // cursor-movement keys (Home/End/Left/Right and the Up/Down
            // in-draft branches) deliberately do not. This also covers
            // edit keys the Presenter does not special-case (Delete,
            // Backspace, plain character typing, Tab).
            vec![Effect::ExitBrowsing, Effect::TextareaKey(key_event)]
        }
    }
}
// ─── Dedent helper ────────────────────────────────────────────────────────────

/// Remove common leading whitespace and strip leading/trailing blank lines.
fn dedent(text: &str) -> String {
    let dedented = textwrap::dedent(text);
    let lines: Vec<&str> = dedented.lines().collect();
    let Some(start) = lines.iter().position(|line| !line.trim().is_empty()) else {
        return String::new();
    };
    let end = lines
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map(|index| index + 1)
        .unwrap_or(lines.len());
    lines[start..end].join("\n")
}
