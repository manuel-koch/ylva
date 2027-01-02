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

//! Mode status, keybinding hints and approval controls.

use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::agent::AgentMode;
use crate::theme::{
    approval_title_color, approve_background_color, approve_hover_background_color,
    button_text_color, deny_background_color, deny_hover_background_color, footer_status_color,
    muted_text_color, navigation_background_color, navigation_hover_background_color,
};
use crate::tui_reducer_state::{
    ActiveSubagentCounts, ChatEntry, ParameterField, PromptButton, SlashOverlay, ToolCallState,
};
use crate::tui_render_state::TuiState;

use super::{ButtonAreas, ConversationSource, SPINNER_FRAMES};

/// Question-mark animation frames, cycled while waiting for clarify input.
/// Each symbol is repeated so it holds for ~400 ms at a 60 ms tick rate.
const CLARIFY_FRAMES: &[char] = &[
    '?', '?', '?', '?', '?', '?', '?', '¿', '¿', '¿', '¿', '¿', '¿', '¿',
];

const SESSION_PICKER_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("↑/↓", "select"),
    FooterHint::key("tab", "button"),
    FooterHint::key("enter", "activate"),
    FooterHint::key("esc", "cancel"),
];

const SESSION_PICKER_PENDING_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("esc", "cancel"),
    FooterHint::key("F1", "help"),
];

#[derive(Clone, Copy)]
pub(super) struct FooterHint {
    key: Option<&'static str>,
    description: &'static str,
    /// Drawn in bold red instead of the muted hint style.
    alert: bool,
}

impl FooterHint {
    const fn key(key: &'static str, description: &'static str) -> Self {
        Self {
            key: Some(key),
            description,
            alert: false,
        }
    }

    const fn text(description: &'static str) -> Self {
        Self {
            key: None,
            description,
            alert: false,
        }
    }

    const fn alert(description: &'static str) -> Self {
        Self {
            key: None,
            description,
            alert: true,
        }
    }
}

const SUGGESTION_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("↑/↓", "select"),
    FooterHint::key("tab", "complete"),
    FooterHint::key("enter", "run"),
    FooterHint::key("esc", "close"),
    FooterHint::key("F1", "help"),
];
const LOADING_MODELS_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::text("loading models…"),
    FooterHint::key("esc", "close"),
    FooterHint::key("F1", "help"),
];
const MODEL_PICKER_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-x f", "favorite"),
    FooterHint::key("↑/↓", "select"),
    FooterHint::key("enter", "parameters"),
    FooterHint::key("esc", "cancel"),
    FooterHint::key("F1", "help"),
];
const MODEL_PARAMETER_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-x f", "favorite"),
    FooterHint::key("↑/↓", "parameter"),
    FooterHint::key("←/→", "adjust"),
    FooterHint::key("tab", "buttons"),
    FooterHint::key("esc", "back"),
    FooterHint::key("F1", "help"),
];
const MODEL_PARAMETER_RESET_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-x f", "favorite"),
    FooterHint::key("tab", "buttons"),
    FooterHint::key("enter", "reset"),
    FooterHint::key("esc", "back"),
    FooterHint::key("F1", "help"),
];
const MODEL_PARAMETER_APPLY_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-x f", "favorite"),
    FooterHint::key("tab", "buttons"),
    FooterHint::key("enter", "apply"),
    FooterHint::key("esc", "back"),
    FooterHint::key("F1", "help"),
];
const MODEL_PARAMETER_SAVE_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-x f", "favorite"),
    FooterHint::key("tab", "buttons"),
    FooterHint::key("enter", "save…"),
    FooterHint::key("esc", "back"),
    FooterHint::key("F1", "help"),
];
const ENGINE_SAVE_FIELD_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("tab", "next"),
    FooterHint::key("←/→", "mode"),
    FooterHint::key("esc", "back"),
    FooterHint::key("F1", "help"),
];
const ENGINE_SAVE_BUTTON_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("tab", "next"),
    FooterHint::key("enter", "save"),
    FooterHint::key("esc", "back"),
    FooterHint::key("F1", "help"),
];
const HELP_POPUP_IDLE_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("esc", "close"),
    FooterHint::key("ctrl-c", "quit"),
    FooterHint::key("F1", "close"),
];
const HELP_POPUP_BUSY_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("esc", "close"),
    FooterHint::key("ctrl-c", "cancel & quit"),
    FooterHint::key("F1", "close"),
];
const AGENTS_POPUP_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("↑/↓", "select"),
    FooterHint::key("enter", "switch"),
    FooterHint::key("esc", "close"),
];
const STATUS_POPUP_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("↑/↓", "scroll"),
    FooterHint::key("esc", "close"),
];
const BOARD_POPUP_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("↑/↓", "scroll"),
    FooterHint::key("esc", "close"),
];
const CLARIFY_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("tab", "focus OK/Cancel"),
    FooterHint::key("enter", "activate"),
    FooterHint::key("click", "choice"),
    FooterHint::key("ctrl-c", "cancel"),
    FooterHint::key("F1", "help"),
];
const ABORT_CONFIRM_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("tab", "focus Abort/Back"),
    FooterHint::key("enter", "activate"),
    FooterHint::key("esc/ctrl-c", "back"),
];
const APPROVAL_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("tab", "focus Approve/Deny"),
    FooterHint::key("enter", "activate"),
    FooterHint::key("ctrl-c", "deny"),
    FooterHint::key("F1", "help"),
];
const SUBAGENT_VIEW_DRAFT_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-c/esc", "clear draft"),
    FooterHint::key("F1", "help"),
];
const SUBAGENT_VIEW_BUSY_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-x p", "back to conversation"),
    FooterHint::key("F1", "help"),
];
const SUBAGENT_VIEW_IDLE_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("ctrl-x p", "back to conversation"),
    FooterHint::key("ctrl-c", "quit"),
    FooterHint::key("F1", "help"),
];
const BUSY_DRAFT_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("enter", "send"),
    FooterHint::key("ctrl-c/esc", "clear draft"),
    FooterHint::key("F1", "help"),
];
const BUSY_EMPTY_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("enter", "send"),
    FooterHint::key("esc", "cancel"),
    FooterHint::key("ctrl-c", "cancel & quit"),
    FooterHint::key("F1", "help"),
];
const IDLE_DRAFT_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("enter", "send"),
    FooterHint::key("esc", "clear draft"),
    FooterHint::key("ctrl-c", "quit"),
    FooterHint::key("F1", "help"),
];
const IDLE_EMPTY_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("enter", "send"),
    FooterHint::key("ctrl-c", "quit"),
    FooterHint::key("F1", "help"),
];
const INLINE_COMPLETION_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::key("↑/↓", "select"),
    FooterHint::key("tab/enter", "accept"),
    FooterHint::key("esc", "dismiss"),
];
const INLINE_COMPLETION_TINY_FOOTER_HINTS: &[FooterHint] = &[
    FooterHint::alert("Widen for selected name; esc dismisses, enter sends"),
    FooterHint::key("↑/↓", "select"),
];

/// Footer hints for normal views; once a subagent exists the agents popup
/// hint is inserted before the trailing `F1` hint.
pub(super) fn footer_keybinding_hints(
    state: &TuiState,
    input_is_empty: bool,
) -> std::borrow::Cow<'static, [FooterHint]> {
    let hints = base_footer_keybinding_hints(state, input_is_empty);
    let shows_agents_hint = state.has_subagents
        && matches!(state.slash_overlay, SlashOverlay::Hidden)
        && hints.last().is_some_and(|hint| hint.key == Some("F1"));
    if !shows_agents_hint {
        return std::borrow::Cow::Borrowed(hints);
    }
    let mut with_agents = hints.to_vec();
    with_agents.insert(hints.len() - 1, FooterHint::key("ctrl-x a", "agents"));
    std::borrow::Cow::Owned(with_agents)
}

fn base_footer_keybinding_hints(state: &TuiState, input_is_empty: bool) -> &'static [FooterHint] {
    if state.abort_confirm.is_some() {
        return ABORT_CONFIRM_FOOTER_HINTS;
    }
    match &state.slash_overlay {
        SlashOverlay::Suggestions { .. } => SUGGESTION_FOOTER_HINTS,
        SlashOverlay::LoadingModels => LOADING_MODELS_FOOTER_HINTS,
        SlashOverlay::ModelPicker {
            parameters: Some(edit),
            ..
        } => match edit.fields.get(edit.cursor) {
            _ if edit
                .save_form
                .as_ref()
                .is_some_and(|form| form.focus.is_button()) =>
            {
                ENGINE_SAVE_BUTTON_FOOTER_HINTS
            }
            _ if edit.save_form.is_some() => ENGINE_SAVE_FIELD_FOOTER_HINTS,
            Some(ParameterField::Save) => MODEL_PARAMETER_SAVE_FOOTER_HINTS,
            Some(ParameterField::ResetToConfigured) => MODEL_PARAMETER_RESET_FOOTER_HINTS,
            Some(ParameterField::Apply) => MODEL_PARAMETER_APPLY_FOOTER_HINTS,
            _ => MODEL_PARAMETER_FOOTER_HINTS,
        },
        SlashOverlay::ModelPicker { .. } => MODEL_PICKER_FOOTER_HINTS,
        SlashOverlay::SessionPicker(picker) => {
            if picker.phase == crate::tui_reducer_state::SessionPickerPhase::Ready {
                SESSION_PICKER_FOOTER_HINTS
            } else {
                SESSION_PICKER_PENDING_FOOTER_HINTS
            }
        }
        SlashOverlay::Hidden => {
            let in_subagent_view = state.subagent_view.subagent_view_bubble.is_some();
            let parent_agent_is_busy = state.parent_agent_mode != AgentMode::Idle;
            if state.pending_approval.is_some() {
                APPROVAL_FOOTER_HINTS
            } else if state.clarify_banner_state.pending_clarify.is_some() {
                CLARIFY_FOOTER_HINTS
            } else if in_subagent_view && !input_is_empty {
                // Viewing a subagent's drill-in transcript: `enter send` is
                // omitted entirely — the subagent conversation doesn't accept
                // input (only one agent loop is driven at a time), and Enter
                // no longer steers the root agent from here either.
                SUBAGENT_VIEW_DRAFT_FOOTER_HINTS
            } else if in_subagent_view {
                // ctrl-x p navigates back to the root conversation.
                if parent_agent_is_busy {
                    SUBAGENT_VIEW_BUSY_FOOTER_HINTS
                } else {
                    SUBAGENT_VIEW_IDLE_FOOTER_HINTS
                }
            } else if state
                .inline_completion
                .layout
                .selected_row_is_usable(state.inline_completion.selected_name.as_deref())
            {
                INLINE_COMPLETION_FOOTER_HINTS
            } else if !state.inline_completion.candidates.is_empty() {
                INLINE_COMPLETION_TINY_FOOTER_HINTS
            } else if state.agent_mode != AgentMode::Idle && !input_is_empty {
                BUSY_DRAFT_FOOTER_HINTS
            } else if state.agent_mode != AgentMode::Idle {
                // Busy with an empty draft: Esc stops the turn, while ctrl-c
                // stops the turn and quits the TUI.
                BUSY_EMPTY_FOOTER_HINTS
            } else if !input_is_empty {
                // Idle with a draft: Esc clears it; ctrl-c quits on confirm.
                IDLE_DRAFT_FOOTER_HINTS
            } else {
                IDLE_EMPTY_FOOTER_HINTS
            }
        }
    }
}

/// Shown instead of the keybinding hints while the grant dialog does not fit.
pub(super) fn grant_dialog_too_small_footer_hints() -> &'static [FooterHint] {
    const HINTS: &[FooterHint] = &[FooterHint::alert(
        "✗ Terminal too short for grant dialog (esc: back)",
    )];
    HINTS
}

pub(super) fn agents_popup_footer_hints() -> &'static [FooterHint] {
    AGENTS_POPUP_FOOTER_HINTS
}

pub(super) fn status_popup_footer_hints() -> &'static [FooterHint] {
    STATUS_POPUP_FOOTER_HINTS
}

pub(super) fn board_popup_footer_hints() -> &'static [FooterHint] {
    BOARD_POPUP_FOOTER_HINTS
}

pub(super) fn help_popup_footer_hints(state: &TuiState) -> &'static [FooterHint] {
    if state.parent_agent_mode == AgentMode::Idle {
        HELP_POPUP_IDLE_FOOTER_HINTS
    } else {
        HELP_POPUP_BUSY_FOOTER_HINTS
    }
}

/// Terminal width (in columns) below which the footer always uses the narrow
/// three-row layout.
pub(super) const FOOTER_NARROW_WIDTH_THRESHOLD: u16 = 70;

/// Number of footer rows: three when the terminal is below
/// [`FOOTER_NARROW_WIDTH_THRESHOLD`] or when the full readout (tokens with
/// cached share, cost, context usage) would not fit beside the widest current
/// hints on the two-row layout; otherwise two. The readout only degrades once
/// the three-row layout is in use. The widest of the empty- and non-empty-draft
/// hints is used, so typing never changes the footer height.
pub(super) fn footer_height(state: &TuiState, width: u16) -> u16 {
    if uses_narrow_footer(state, width) {
        3
    } else {
        2
    }
}

fn uses_narrow_footer(state: &TuiState, width: u16) -> bool {
    if width < FOOTER_NARROW_WIDTH_THRESHOLD {
        return true;
    }
    let candidates = footer_readout_candidates(
        &state.token_totals,
        state.cost_total_text.as_deref(),
        state.context_usage_text.as_deref(),
    );
    let Some(full_readout) = candidates.first() else {
        return false;
    };
    // The wider of the empty-draft and non-empty-draft hints, so typing
    // cannot make the readout degrade on the two-row layout.
    let widest_hints_width = [true, false]
        .into_iter()
        .map(|input_is_empty| hints_display_width(&footer_keybinding_hints(state, input_is_empty)))
        .max()
        .unwrap_or(0);
    // Same arithmetic as `draw_footer_context_usage`: the readout, its
    // leading column and the hints plus the reserved gap must fit.
    let required =
        full_readout.chars().count() + 1 + widest_hints_width + MINIMUM_HINTS_READOUT_GAP - 1;
    usize::from(width) < required
}

/// Footer rows for one frame, split according to the available width.
pub(super) enum FooterRows {
    /// Status text and engine label share the first row; keybinding
    /// hints and context usage share the second.
    Wide { status: Rect, controls: Rect },
    /// Status text and engine label on the first row, the readout (tokens,
    /// cost, context usage) on the second, keybinding hints on the third.
    Narrow {
        status: Rect,
        readout: Rect,
        controls: Rect,
    },
}

pub(super) fn split_footer_rows(area: Rect) -> FooterRows {
    // The height was chosen by `footer_height`.
    if area.height >= 3 {
        let [status, readout, controls] = Layout::vertical([Constraint::Length(1); 3]).areas(area);
        FooterRows::Narrow {
            status,
            readout,
            controls,
        }
    } else {
        let [status, controls] = Layout::vertical([Constraint::Length(1); 2]).areas(area);
        FooterRows::Wide { status, controls }
    }
}

/// Active provider/model label. The full identity is shown when it fits;
/// otherwise the provider-only or model-only variant is shown, elided from its
/// beginning if necessary.
fn engine_label_text(state: &TuiState, max_chars: usize) -> String {
    let engine_display = &state.engine_display;
    let provider = if engine_display.config_modified {
        engine_display.provider_connection.as_str()
    } else {
        engine_display.engine_name.as_str()
    };
    let model = state.engine_display.model.as_str();
    let reasoning_effort = state
        .engine_display
        .reasoning_effort
        .as_deref()
        .filter(|reasoning_effort| *reasoning_effort != "default");

    match (provider.is_empty(), model.is_empty()) {
        (true, true) => String::new(),
        (true, false) => elide_model_with_optional_effort(model, reasoning_effort, max_chars),
        (false, true) => elide_identity_with_optional_effort(provider, reasoning_effort, max_chars),
        (false, false) => {
            let identity = format!("{provider} → {model}");
            let full_label = append_effort_if_it_fits(&identity, reasoning_effort, max_chars);
            if full_label.chars().count() <= max_chars {
                full_label
            } else {
                elide_model_with_optional_effort(model, reasoning_effort, max_chars)
            }
        }
    }
}

fn append_effort_if_it_fits(
    identity: &str,
    reasoning_effort: Option<&str>,
    max_chars: usize,
) -> String {
    let Some(reasoning_effort) = reasoning_effort else {
        return identity.to_string();
    };
    let effort_suffix = format!(" ({reasoning_effort})");
    let with_effort = format!("{identity}{effort_suffix}");
    if with_effort.chars().count() <= max_chars {
        with_effort
    } else {
        identity.to_string()
    }
}

fn elide_identity_with_optional_effort(
    identity: &str,
    reasoning_effort: Option<&str>,
    max_chars: usize,
) -> String {
    let full_label = append_effort_if_it_fits(identity, reasoning_effort, max_chars);
    if full_label.chars().count() <= max_chars {
        full_label
    } else {
        elide_balanced_tokens(identity, max_chars)
    }
}

fn elide_model_with_optional_effort(
    model: &str,
    reasoning_effort: Option<&str>,
    max_chars: usize,
) -> String {
    let full_label = append_effort_if_it_fits(model, reasoning_effort, max_chars);
    if full_label.chars().count() <= max_chars {
        full_label
    } else {
        elide_from_start(model, max_chars)
    }
}

fn elide_from_start(text: &str, max_chars: usize) -> String {
    let character_count = text.chars().count();
    if character_count <= max_chars {
        return text.to_string();
    }
    if max_chars == 0 {
        return String::new();
    }
    let visible_suffix: String = text
        .chars()
        .skip(character_count - max_chars.saturating_sub(1))
        .collect();
    format!("…{visible_suffix}")
}

/// Delimiters preserved verbatim when eliding a label.
const LABEL_SEPARATOR_CHARS: &[char] = &[' ', '→', '/', ':', '(', ')'];

/// Shorten label tokens evenly while preserving separators.
pub(super) fn elide_balanced_tokens(text: &str, max_chars: usize) -> String {
    let character_count = text.chars().count();
    if character_count <= max_chars {
        return text.to_string();
    }
    if max_chars == 0 {
        return String::new();
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for character in text.chars() {
        let is_separator = LABEL_SEPARATOR_CHARS.contains(&character);
        match pieces.last_mut() {
            Some(Piece::Token { chars, .. }) if !is_separator => chars.push(character),
            _ if is_separator => pieces.push(Piece::Separator(character)),
            _ => pieces.push(Piece::Token {
                chars: vec![character],
                display_width: 0,
            }),
        }
    }
    for piece in &mut pieces {
        if let Piece::Token {
            chars,
            display_width,
        } = piece
        {
            *display_width = chars.len();
        }
    }

    let separator_width = pieces
        .iter()
        .filter(|piece| matches!(piece, Piece::Separator(_)))
        .count();
    let mut total_width = separator_width
        + pieces
            .iter()
            .map(|piece| match piece {
                Piece::Token { display_width, .. } => *display_width,
                Piece::Separator(_) => 0,
            })
            .sum::<usize>();
    while total_width > max_chars {
        let widest_token = pieces
            .iter_mut()
            .filter_map(|piece| match piece {
                Piece::Token { display_width, .. } if *display_width > 1 => Some(display_width),
                _ => None,
            })
            .reduce(|widest, candidate| {
                if *candidate > *widest {
                    candidate
                } else {
                    widest
                }
            });
        let Some(widest_token) = widest_token else {
            break;
        };
        *widest_token -= 1;
        total_width -= 1;
    }
    if total_width > max_chars {
        let head: String = text.chars().take(max_chars - 1).collect();
        return format!("{head}…");
    }

    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Separator(character) => character.to_string(),
            Piece::Token {
                chars,
                display_width,
            } => elide_token(&chars, display_width),
        })
        .collect()
}

enum Piece {
    Separator(char),
    Token {
        chars: Vec<char>,
        display_width: usize,
    },
}

fn elide_token(chars: &[char], display_width: usize) -> String {
    if display_width >= chars.len() {
        return chars.iter().collect();
    }
    let kept_chars = display_width.saturating_sub(1);
    let head_count = kept_chars / 3;
    let tail_count = kept_chars - head_count;
    let head: String = chars[..head_count].iter().collect();
    let tail: String = chars[chars.len() - tail_count..].iter().collect();
    format!("{head}…{tail}")
}

fn draw_footer_status(frame: &mut Frame, area: Rect, text: &str, color: Color) {
    frame.render_widget(
        Paragraph::new(Line::styled(text.to_string(), Style::default().fg(color))),
        area,
    );
}

/// Render a footer row with the status text on the left and the active
/// engine label aligned to the right.
fn draw_footer_row(
    frame: &mut Frame,
    area: Rect,
    left_text: &str,
    left_color: Color,
    state: &TuiState,
) {
    // The status text keeps its full width; the label gets the rest of the
    // row minus one leading separator column and is elided to fit.
    let label_budget = (area.width as usize)
        .saturating_sub(left_text.chars().count())
        .saturating_sub(1);
    let engine_label = engine_label_text(state, label_budget);
    if engine_label.is_empty() || label_budget == 0 {
        draw_footer_status(frame, area, left_text, left_color);
        return;
    }

    let label_text = format!(" {}", elide_balanced_tokens(&engine_label, label_budget));
    let label_width = label_text.chars().count() as u16;
    let [left_area, label_area] = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Fill(1), Constraint::Length(label_width)])
        .areas(area);
    draw_footer_status(frame, left_area, left_text, left_color);
    frame.render_widget(
        Paragraph::new(Line::styled(
            label_text,
            Style::default().fg(muted_text_color()),
        ))
        .alignment(Alignment::Right),
        label_area,
    );
}

/// Readout variants for the footer, widest first: tokens with cached share,
/// tokens, cost, context usage only. Each variant joins its present parts with
/// ` · ` (`↑12.3K (66%) ↓2.4K · 0.12 USD · 64.2K (45%)`); empty and repeated
/// variants are skipped.
fn footer_readout_candidates(
    tokens: &crate::llm::RequestTokenUsage,
    cost: Option<&str>,
    usage: Option<&str>,
) -> Vec<String> {
    let token_variants = [
        crate::llm::format_footer_token_totals(tokens, true),
        crate::llm::format_footer_token_totals(tokens, false),
        None,
    ];
    let mut candidates: Vec<String> = Vec::new();
    for (tokens, cost) in token_variants
        .into_iter()
        .map(|tokens| (tokens, cost))
        .chain([(None, None)])
    {
        let text = [tokens.as_deref(), cost, usage]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        if !text.is_empty() && candidates.last() != Some(&text) {
            candidates.push(text);
        }
    }
    candidates
}

/// Narrow-layout readout row: the widest readout variant that fits,
/// right-aligned. The context usage is kept even when it does not fit.
/// Renders nothing when no readout is available.
fn draw_footer_readout_row(frame: &mut Frame, area: Rect, state: &TuiState) {
    let candidates = footer_readout_candidates(
        &state.token_totals,
        state.cost_total_text.as_deref(),
        state.context_usage_text.as_deref(),
    );
    let readout = candidates
        .iter()
        .find(|candidate| (area.width as usize) > 1 + candidate.chars().count())
        .or_else(|| {
            state
                .context_usage_text
                .as_ref()
                .and_then(|usage| candidates.iter().find(|candidate| *candidate == usage))
        });
    let Some(readout) = readout else {
        return;
    };
    frame.render_widget(
        Paragraph::new(Line::styled(
            format!("{readout} "),
            Style::default().fg(muted_text_color()),
        ))
        .alignment(ratatui::layout::Alignment::Right),
        area,
    );
}

pub(super) fn draw_normal_footer(
    frame: &mut Frame,
    footer_area: Rect,
    state: &TuiState,
    footer_hints: &[FooterHint],
    hint: Option<&str>,
    source: Option<&ConversationSource<'_>>,
) {
    let waiting_text = (state.deferred_prompt_count > 0).then(|| {
        let noun = if state.deferred_prompt_count == 1 {
            "prompt"
        } else {
            "prompts"
        };
        format!(
            "⏳ {} {noun} waiting (finish typing)",
            state.deferred_prompt_count
        )
    });
    let hint = hint.or(waiting_text.as_deref());
    let thinking = source.map_or(!state.partial_thinking_text.is_empty(), |source| {
        !source.turn.partial_thinking_text.is_empty()
    });
    let responding = source.map_or(!state.partial_assistant_text.is_empty(), |source| {
        !source.turn.partial_assistant_text.is_empty()
    });
    let header_state = if let Some(source) = source {
        source.header.and_then(|(_, entry)| {
            if let ChatEntry::ToolBubble { state, .. } = entry {
                Some(state.as_ref())
            } else {
                None
            }
        })
    } else {
        state
            .subagent_view
            .subagent_view_bubble
            .as_ref()
            .map(|(_, _, state, _)| state)
    };
    let mode_word = match state.agent_mode {
        AgentMode::Idle => "Idle",
        AgentMode::Pending => "Sending…",
        AgentMode::Streaming => {
            if thinking && !responding {
                "Thinking…"
            } else {
                "Streaming…"
            }
        }
        AgentMode::ToolPending => "Awaiting approval…",
        AgentMode::ToolRunning => "Running tool…",
        AgentMode::ClarifyPending => "Waiting for answer…",
        AgentMode::Aborting => "Aborting…",
    };
    // While drilled into a subagent's transcript, `agent_mode` follows the
    // visible subagent and `parent_agent_mode` retains the root loop's status.
    // Once the subagent bubble reaches a terminal state (Done/Error/Denied/
    // Killed) but the root is still busy (e.g. producing its final reply or
    // running another subagent), the plain mode word would misleadingly read
    // "Idle" or "Streaming…" without saying which agent is active. Override
    // with an explicit "done, but parent busy" message in that case; once the
    // root also goes `Idle`, the plain `mode_word` above is unambiguous.
    let mode_word = match header_state {
        Some(bubble_state)
            if state.parent_agent_mode != AgentMode::Idle
                && matches!(
                    bubble_state,
                    ToolCallState::Done { .. }
                        | ToolCallState::Error { .. }
                        | ToolCallState::Denied { .. }
                        | ToolCallState::Killed
                ) =>
        {
            "Subagent done, parent working…"
        }
        // The subagent bubble is still `Running` (the subagent itself hasn't
        // finished) — `state.agent_mode` reports `ToolRunning` for the whole
        // lifetime of a live subagent (see `AppState::agent_mode`), which reads
        // correctly on the *root* footer ("a tool — the subagent — is
        // running") but is misleading here: while looking at the subagent's own
        // transcript, "Running tool…" implies the *subagent itself* is
        // executing a tool call, when most of the time it's just
        // streaming/thinking. Only keep the plain "Running tool…" word when
        // the subagent's own transcript (already projected into
        // `state.chat_entries` while viewing it) shows one of *its own* tool
        // bubbles still `Running`; otherwise say explicitly whether the
        // subagent is thinking, streaming, or (before its first token
        // arrives) just generically working — `state.partial_thinking_text`/
        // `state.partial_assistant_text` are the *subagent's own* accumulators
        // here (see `render::project_for_draw`'s subagent projection), not the
        // root's.
        Some(ToolCallState::Running { .. }) => {
            let entries = source.map_or(state.chat_entries.as_slice(), |source| source.entries);
            let subagent_running_own_tool = entries.iter().any(|entry| {
                matches!(
                    entry,
                    ChatEntry::ToolBubble { state, .. } if matches!(state.as_ref(), ToolCallState::Running { .. })
                )
            });
            if subagent_running_own_tool {
                "Running tool…"
            } else if thinking && !responding {
                "Subagent thinking…"
            } else if responding {
                "Subagent streaming…"
            } else {
                "Subagent working…"
            }
        }
        _ => mode_word,
    };
    let spinner_mode = if state.agent_mode == AgentMode::Idle {
        state.parent_agent_mode
    } else {
        state.agent_mode
    };
    let spinner_prefix = if spinner_mode == AgentMode::ClarifyPending {
        let index = state.spinner_frame as usize % CLARIFY_FRAMES.len();
        format!("{} ", CLARIFY_FRAMES[index])
    } else if spinner_mode != AgentMode::Idle {
        let index = state.spinner_frame as usize % SPINNER_FRAMES.len();
        format!("{} ", SPINNER_FRAMES[index])
    } else {
        String::new()
    };
    let row_1_text = if let Some(hint) = hint {
        hint.to_string()
    } else {
        let mut row_1_text = format!(" {spinner_prefix}{mode_word}");
        if state.compacting {
            row_1_text.push_str(" · Compacting…");
        }
        if let Some(active_subagent_label) =
            active_subagent_footer_label(state.active_subagent_counts)
        {
            row_1_text.push_str(" · ");
            row_1_text.push_str(&active_subagent_label);
        }
        if state.steer_indicator {
            let queued_count =
                source.map_or(state.queued_steer_texts.len(), |source| source.queued.len());
            // "Queued" is the state the user actually cares about (not yet seen
            // by the LLM); "steer" is internal jargon for how such a message
            // reaches the model, so it's kept out of user-facing text.
            let queued_label = format!(
                "{queued_count} {} queued",
                plural_noun(queued_count, "message", "messages")
            );
            row_1_text.push_str(" ⋮ ");
            row_1_text.push_str(&queued_label);
        }
        row_1_text
    };
    match split_footer_rows(footer_area) {
        FooterRows::Wide { status, controls } => {
            draw_footer_row(frame, status, &row_1_text, footer_status_color(), state);
            draw_footer_hints(
                frame,
                controls,
                footer_hints,
                &state.token_totals,
                state.cost_total_text.as_deref(),
                state.context_usage_text.as_deref(),
            );
        }
        FooterRows::Narrow {
            status,
            readout,
            controls,
        } => {
            draw_footer_row(frame, status, &row_1_text, footer_status_color(), state);
            draw_footer_readout_row(frame, readout, state);
            draw_footer_hints(
                frame,
                controls,
                footer_hints,
                &crate::llm::RequestTokenUsage::default(),
                None,
                None,
            );
        }
    }
}

fn active_subagent_footer_label(counts: ActiveSubagentCounts) -> Option<String> {
    let mut status_labels = Vec::with_capacity(2);
    if counts.running > 0 {
        status_labels.push(format!("{} running", counts.running));
    }
    if counts.queued > 0 {
        status_labels.push(format!("{} queued", counts.queued));
    }

    (!status_labels.is_empty()).then(|| format!("Subagents: {}", status_labels.join(", ")))
}

pub(super) fn plural_noun<'a>(
    count: usize,
    singular_noun: &'a str,
    plural_noun: &'a str,
) -> &'a str {
    if count == 1 {
        singular_noun
    } else {
        plural_noun
    }
}

/// Draw the keybinding hints on the footer's second row, with the model-view
/// readout (`64.2K (45%)`), preceded by the cost total, pinned to the right
/// end of the same row when reported. On a row too narrow to hold everything
/// without colliding, the cost is dropped first, then the readout, rather
/// than allowed to overwrite the hints.
/// Smallest number of blank columns between the keybinding hints and the
/// right-aligned readout, so the two never read as one text.
const MINIMUM_HINTS_READOUT_GAP: usize = 3;

/// Columns the hints take: a leading column, then each hint (key, space,
/// description) joined with ` · `.
fn hints_display_width(hints: &[FooterHint]) -> usize {
    let hint_width = |hint: &FooterHint| {
        let key_width = hint.key.map_or(0, |key| {
            key.chars().count() + usize::from(!hint.description.is_empty())
        });
        key_width + hint.description.chars().count()
    };
    1 + hints.iter().map(hint_width).sum::<usize>() + 3 * hints.len().saturating_sub(1)
}

fn draw_footer_hints(
    frame: &mut Frame,
    area: Rect,
    hints: &[FooterHint],
    token_totals: &crate::llm::RequestTokenUsage,
    cost_total_text: Option<&str>,
    context_usage_text: Option<&str>,
) {
    let normal_style = Style::default().fg(muted_text_color());
    let key_style = normal_style.add_modifier(Modifier::BOLD);
    // One span group per hint (separator included), so hints can be dropped
    // whole instead of being cut mid-word.
    let hint_spans: Vec<Vec<Span>> = hints
        .iter()
        .enumerate()
        .map(|(index, hint)| {
            let mut spans = Vec::with_capacity(4);
            if index > 0 {
                spans.push(Span::styled(" · ", normal_style));
            }
            if let Some(key) = hint.key {
                spans.push(Span::styled(key, key_style));
                if !hint.description.is_empty() {
                    spans.push(Span::styled(" ", normal_style));
                }
            }
            let style = if hint.alert {
                Style::default()
                    .fg(deny_background_color())
                    .add_modifier(Modifier::BOLD)
            } else {
                normal_style
            };
            spans.push(Span::styled(hint.description, style));
            spans
        })
        .collect();
    let group_width = |group: &Vec<Span>| -> usize {
        group.iter().map(|span| span.content.chars().count()).sum()
    };
    let hints_width = hints_display_width(hints);
    // The readout keeps at least `MINIMUM_HINTS_READOUT_GAP` columns to the
    // hints: its own leading column plus the extra reserve passed here.
    let minimum_controls_width = (hints_width + MINIMUM_HINTS_READOUT_GAP - 1) as u16;
    let hints_area = draw_footer_context_usage(
        frame,
        area,
        token_totals,
        cost_total_text,
        context_usage_text,
        minimum_controls_width,
    );

    // Show whole hints only: drop trailing hints that do not fit. The first
    // hint stays even when it alone is too wide (it is then clipped).
    let mut used_width = 1;
    let mut spans = vec![Span::styled(" ", normal_style)];
    for (index, group) in hint_spans.into_iter().enumerate() {
        used_width += group_width(&group);
        if index > 0 && used_width > hints_area.width as usize {
            break;
        }
        spans.extend(group);
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), hints_area);
}

fn draw_footer_context_usage(
    frame: &mut Frame,
    area: Rect,
    token_totals: &crate::llm::RequestTokenUsage,
    cost_total_text: Option<&str>,
    context_usage_text: Option<&str>,
    minimum_controls_width: u16,
) -> Rect {
    let fits = |text: &str| {
        let width = text.chars().count() as u16 + 1;
        area.width >= width.saturating_add(minimum_controls_width)
    };
    let readout = footer_readout_candidates(token_totals, cost_total_text, context_usage_text)
        .into_iter()
        .find(|candidate| fits(candidate));
    if let Some(usage) = readout.as_deref() {
        let usage_width = usage.chars().count() as u16 + 1;
        let [controls_area, usage_area] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(usage_width)]).areas(area);
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(" {usage}"),
                Style::default().fg(muted_text_color()),
            ))
            .alignment(Alignment::Right),
            usage_area,
        );
        return controls_area;
    }
    area
}

/// Only a focused or hovered button is drawn filled, and focus always wins
/// over hover; idle buttons are outlined in their colour, so a freshly shown prompt (no focus) never looks
/// as if a button were selected.
pub(super) fn button_style(
    normal: Color,
    hover: Color,
    is_hovered: bool,
    is_focused: bool,
) -> Style {
    if is_focused {
        Style::default()
            .fg(button_text_color())
            .bg(normal)
            .add_modifier(Modifier::BOLD)
    } else if is_hovered {
        Style::default()
            .fg(button_text_color())
            .bg(hover)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(normal)
    }
}

pub(super) const GO_TO_AGENT_LABEL: &str = " [ ⇢ Go to agent ] ";

/// Draw the go-to-agent button of a prompt that belongs to another conversation.
pub(super) fn draw_go_to_agent_button(
    frame: &mut Frame,
    area: Rect,
    is_focused: bool,
    is_hovered: bool,
) {
    let style = button_style(
        navigation_background_color(),
        navigation_hover_background_color(),
        is_hovered,
        is_focused,
    );
    frame.render_widget(Paragraph::new(Line::styled(GO_TO_AGENT_LABEL, style)), area);
}

/// Rows the approval prompt occupies: title and buttons.
pub(super) const APPROVAL_PROMPT_HEIGHT: u16 = 2;

/// Draw the approval title and buttons above the input field.
/// Returns the button `Rect`s for mouse hit-testing.
pub(super) fn draw_approval_prompt(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    tool_name: &str,
    is_subagent: bool,
    mouse_pos: Option<(u16, u16)>,
) -> ButtonAreas {
    let title = if is_subagent {
        // The pending tool call belongs to a subagent, not the root agent —
        // this can be shown while viewing the root conversation (the user
        // navigated back via ctrl-x p while the subagent's own tool call is
        // still awaiting approval), where the pending call is otherwise
        // invisible, so make the title unambiguous about which agent it's
        // asking on behalf of.
        format!(" Subagent tool '{tool_name}' requests your approval:")
    } else {
        format!(" Tool '{tool_name}' requests your approval:")
    };

    // Buttons are only activated explicitly (click, or Tab to focus then
    // Enter); typed text never changes what a bare Enter does.
    let approve_focused = state.prompt_button_focus == Some(PromptButton::Approve);
    let deny_focused = state.prompt_button_focus == Some(PromptButton::Deny);
    let grant_focused = state.prompt_button_focus == Some(PromptButton::Grant);
    let [title_area, controls_area] = Layout::vertical([Constraint::Length(1); 2]).areas(area);
    draw_footer_status(frame, title_area, &title, approval_title_color());
    // Indent buttons by 1 char so they align with the leading space of the
    // approval title above.
    let [_, buttons_area] = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(1), Constraint::Fill(1)])
        .areas(controls_area);
    // The three core buttons are always drawn; a terminal too narrow for the
    // decorated labels gets compact ones, and below that they are clipped.
    let decorated = [" [ ✓ Approve ] ", " [ ✗ Deny ] ", " [ ✓ Grant… ] "];
    let compact = ["[Approve]", "[Deny]", "[Grant…]"];
    let width_of = |label: &str| label.chars().count() as u16;
    let decorated_total = decorated.iter().map(|label| width_of(label)).sum::<u16>() + 2 * 2;
    let (labels, gap) = if decorated_total <= buttons_area.width {
        (decorated, 2)
    } else {
        (compact, 1)
    };
    let mut next_x = buttons_area.x;
    let mut place = |label: &str, limit: u16| -> Rect {
        let start = next_x.min(limit);
        let width = width_of(label).min(limit - start);
        next_x = start + width + gap;
        Rect::new(start, buttons_area.y, width, 1)
    };
    let approve_area = place(labels[0], buttons_area.right());
    let deny_area = place(labels[1], buttons_area.right());
    let grant_area = place(labels[2], buttons_area.right());
    let approve_label = labels[0];
    let deny_label = labels[1];
    let grant_label = labels[2];
    // Go to agent is optional: it is left out when it does not fit whole.
    let go_to_width = if state.prompt_offers_go_to_agent {
        GO_TO_AGENT_LABEL.chars().count() as u16
    } else {
        0
    };
    let go_to_area = if go_to_width > 0 && next_x + go_to_width <= buttons_area.right() {
        Rect::new(next_x, buttons_area.y, go_to_width, 1)
    } else {
        Rect::default()
    };

    let pointer = mouse_pos.map(|(col, row)| ratatui::layout::Position::new(col, row));
    let approve_hovered = pointer.is_some_and(|pos| approve_area.contains(pos));
    let deny_hovered = pointer.is_some_and(|pos| deny_area.contains(pos));

    let approve_style = button_style(
        approve_background_color(),
        approve_hover_background_color(),
        approve_hovered,
        approve_focused,
    );
    let deny_style = button_style(
        deny_background_color(),
        deny_hover_background_color(),
        deny_hovered,
        deny_focused,
    );

    frame.render_widget(
        Paragraph::new(Line::styled(approve_label, approve_style)).alignment(Alignment::Left),
        approve_area,
    );
    frame.render_widget(
        Paragraph::new(Line::styled(deny_label, deny_style)).alignment(Alignment::Left),
        deny_area,
    );
    let grant_style = button_style(
        approve_background_color(),
        approve_hover_background_color(),
        pointer.is_some_and(|pos| grant_area.contains(pos)),
        grant_focused,
    );
    frame.render_widget(
        Paragraph::new(Line::styled(grant_label, grant_style)).alignment(Alignment::Left),
        grant_area,
    );

    if state.prompt_offers_go_to_agent {
        draw_go_to_agent_button(
            frame,
            go_to_area,
            state.prompt_button_focus == Some(PromptButton::GoToAgent),
            pointer.is_some_and(|pos| go_to_area.contains(pos)),
        );
    }

    ButtonAreas {
        approve: approve_area,
        deny: deny_area,
        grant: grant_area,
        go_to_agent: if state.prompt_offers_go_to_agent {
            go_to_area
        } else {
            Rect::default()
        },
        abort_buttons: Vec::new(),
        abort_confirm: Default::default(),
    }
}

#[cfg(test)]
mod tests;
