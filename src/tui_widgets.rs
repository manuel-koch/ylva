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

//! ratatui layout and widgets for the Ylva TUI.
//!
//! Test-backend fixtures verify buffers and rendering geometry. This facade and
//! all widget subagents participate in the aggregate coverage gate.

mod abort_confirm;
mod agents_popup;
mod board_popup;
mod bubbles;
mod chat;
mod elapsed;
mod footer;
mod grant_dialog;
mod help;
mod overlays;
mod status_popup;
mod tool_bubble;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use ratatui_textarea::TextArea;
use uuid::Uuid;

use crate::agent::tools::ToolRegistry;
use crate::conversation_render_cache::ConversationRenderCache;
use crate::markdown::render_markdown;
use crate::saturating_cast::saturating_u16;
use crate::theme::{
    chat_selection_bg, input_border_color, muted_text_color, navigation_background_color,
    navigation_hover_background_color, separator_line_color, subagent_view_header_bg_color,
    subagent_view_separator_color, user_message_bg_color,
};
use crate::tui_reducer_state::BubbleExpansionTarget;
use crate::tui_reducer_state::ChatEntry;
use crate::tui_render_state::TuiState;

use abort_confirm::{draw_abort_confirm, ABORT_CONFIRM_HEIGHT};
use agents_popup::draw_agents_popup;
use board_popup::draw_board_popup;
use chat::{
    apply_selection_highlight_to_line, draw_cached_chat_with_hover, draw_chat_with_hover,
    line_alignment_offset, prepare_cached_header, render_chat_scrollbar,
    rendered_line_selection_data,
};
use footer::{
    agents_popup_footer_hints, board_popup_footer_hints, draw_approval_prompt, draw_normal_footer,
    footer_keybinding_hints, grant_dialog_too_small_footer_hints, help_popup_footer_hints,
    status_popup_footer_hints, APPROVAL_PROMPT_HEIGHT,
};
use grant_dialog::draw_grant_dialog;
use help::draw_help_popup;
use overlays::{
    draw_clarify_banner, draw_clarify_buttons, draw_inline_completion, draw_slash_overlay,
    draw_toast,
};
use status_popup::draw_status_popup;
use tool_bubble::{
    abort_button_column, abort_button_width, append_tool_bubble_lines, ToolBubbleArgs,
};

pub(crate) struct ConversationSource<'a> {
    pub expansion_feedback: Option<BubbleExpansionTarget>,
    pub run_id: Option<uuid::Uuid>,
    entries: &'a [ChatEntry],
    turn: &'a crate::tui_reducer_state::TurnBuffer,
    queued: &'a [String],
    queued_agents: &'a [crate::tui_reducer_state::QueuedAgentMessage],
    pending_notices: &'a [String],
    header: Option<(usize, &'a ChatEntry)>,
    revisions: &'a std::collections::HashMap<(Option<uuid::Uuid>, usize), u64>,
    title_revisions: &'a std::collections::HashMap<uuid::Uuid, u64>,
    stream_revision: u64,
    queued_revision: u64,
}

impl<'a> ConversationSource<'a> {
    pub fn from_app(state: &'a crate::tui_reducer_state::AppState) -> Self {
        let run_id = match state.active_view {
            crate::tui_reducer_state::ConversationView::Root => None,
            crate::tui_reducer_state::ConversationView::Subagent { run_id, .. } => Some(run_id),
        };
        let subagent = run_id.and_then(|run_id| state.subagent_conversations.get(&run_id));
        Self {
            expansion_feedback: None,
            run_id,
            entries: subagent.map_or(state.chat_entries.as_slice(), |subagent| subagent.messages.as_slice()),
            turn: subagent.map_or(&state.turn_buffer, |subagent| &subagent.turn_buffer),
            queued: if run_id.is_none() { &state.queued_steer_texts } else { &[] },
            queued_agents: state.queued_agent_messages_of(run_id),
            pending_notices: if run_id.is_none() { &state.pending_model_notices } else { &[] },
            header: state.header_bubble_id().and_then(|bubble_id| {
                state.chat_entries.iter().enumerate().find(
                    |(_, entry)| matches!(entry, ChatEntry::ToolBubble { id, .. } if *id == bubble_id),
                )
            }),
            revisions: &state.render_revisions,
            title_revisions: &state.render_title_revisions,
            stream_revision: state.render_stream_revisions.get(&run_id).copied().unwrap_or_default(),
            queued_revision: state.queued_render_revision,
        }
    }
}

pub(crate) struct BorrowedConversation<'a> {
    pub source: &'a ConversationSource<'a>,
    pub cache: &'a mut ConversationRenderCache,
}

/// The user-message input field grows with content but is capped at this
/// fraction of the terminal height. Adjust here to change the maximum visible
/// height of the input area.
const USER_MESSAGE_INPUT_HEIGHT_TERMINAL_FRACTION: u16 = 3;

/// Braille spinner animation frames, cycled while the agent is busy.
const SPINNER_FRAMES: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// Static glyph of a queued subagent run, shared by the tool bubble title and
/// the agents popup.
const QUEUED_GLYPH: &str = "≡";

/// Cap on the content rows every panel floating above the input box (the
/// slash-command overlay and the agents popup) may use: two thirds of the
/// space above the input, so a long list cannot hide the conversation.
pub(crate) fn maximum_panel_content_height(input_area: Rect) -> u16 {
    (input_area.y.saturating_sub(1) * 2 / 3).max(1)
}

/// Border rows of a panel floating above the input box.
const PANEL_BORDER_HEIGHT: u16 = 2;
/// Narrowest input box a floating panel still renders in; below this it is
/// skipped, like the slash overlay.
const MINIMUM_PANEL_WIDTH: u16 = 4;
/// Rows the terminal must leave above the input for a floating panel: the
/// border plus one content row.
const MINIMUM_PANEL_TOP: u16 = 3;

/// Find and paint the visible running-tool abort buttons. Geometry is derived
/// from each frame's actual rows, so scrolling and cache reuse cannot leave a
/// stale hit target; hover is likewise a paint-time concern, never a layout key.
fn paint_abort_buttons(
    frame: &mut Frame,
    rows: &[Line<'static>],
    area: Rect,
    row_offset: usize,
    title_rows: &[(usize, usize, Uuid)],
    mouse_pos: Option<(u16, u16)>,
) -> Vec<(Rect, Uuid)> {
    let mut buttons = Vec::new();
    for (start, _, id) in title_rows {
        let Some(visible_row) = start.checked_sub(row_offset) else {
            continue;
        };
        if visible_row >= rows.len() || visible_row >= usize::from(area.height) {
            continue;
        }
        let Some(column) = abort_button_column(&rows[visible_row]) else {
            continue;
        };
        let width = abort_button_width().min(usize::from(area.width));
        let Some(x) = usize::from(area.x).checked_add(column) else {
            continue;
        };
        let Ok(x) = u16::try_from(x) else {
            continue;
        };
        if x >= area.right() {
            continue;
        }
        let width = width.min(usize::from(area.right() - x));
        let Ok(width) = u16::try_from(width) else {
            continue;
        };
        let button = Rect::new(x, area.y + visible_row as u16, width, 1);
        let hovered = mouse_pos.is_some_and(|(column, row)| {
            button.contains(ratatui::layout::Position::new(column, row))
        });
        if hovered {
            frame.render_widget(
                Paragraph::new(Span::styled(
                    tool_bubble::ABORT_BUTTON_LABEL,
                    footer::button_style(
                        crate::theme::deny_background_color(),
                        crate::theme::deny_hover_background_color(),
                        true,
                        false,
                    ),
                )),
                button,
            );
        }
        buttons.push((button, *id));
    }
    buttons
}

/// Rect of a panel floating above the input box, shared by the agents and
/// board popups: the input's left edge and width, its bottom edge directly
/// above the input, and a height of `content_rows` plus the border, capped by
/// [`maximum_panel_content_height`]. `None` when the terminal is too small.
pub(crate) fn floating_panel_rect(input_area: Rect, content_rows: usize) -> Option<Rect> {
    floating_panel_rect_with_content_height_cap(
        input_area,
        content_rows,
        maximum_panel_content_height(input_area),
    )
}

/// Variant of [`floating_panel_rect`] with an explicit content-height cap.
/// The cap excludes the panel's border rows.
pub(crate) fn floating_panel_rect_with_content_height_cap(
    input_area: Rect,
    content_rows: usize,
    content_height_cap: u16,
) -> Option<Rect> {
    if input_area.width < MINIMUM_PANEL_WIDTH || input_area.y < MINIMUM_PANEL_TOP {
        return None;
    }
    let content_height = u16::try_from(content_rows)
        .unwrap_or(u16::MAX)
        .min(content_height_cap.max(1));
    let panel_height = content_height.saturating_add(PANEL_BORDER_HEIGHT);
    Some(Rect::new(
        input_area.x,
        input_area.y.saturating_sub(panel_height),
        input_area.width,
        panel_height,
    ))
}

/// Clickable approval button rects returned by `draw` when in approval sub-mode.
pub struct ButtonAreas {
    pub approve: Rect,
    pub deny: Rect,
    /// Opens the grant dialog. Zero-sized for the clarify banner.
    pub grant: Rect,
    /// Zero-sized unless the prompt belongs to another conversation.
    pub go_to_agent: Rect,
    /// Running-call abort hit rectangles captured while painting this frame.
    pub abort_buttons: Vec<(Rect, Uuid)>,
    /// Geometry of the abort confirmation prompt, when open.
    pub abort_confirm: crate::tui_reducer_state::AbortConfirmLayout,
}

/// Draw the full TUI frame. Returns `Some(ButtonAreas)` when in tool approval
/// sub-mode (`pending_approval` is `Some`), `None` otherwise.
///
/// `state` is taken mutably so the manual scroll offset can be clamped to the
/// rendered content height (preventing silent over-scroll).
pub fn draw(
    frame: &mut Frame,
    state: &mut TuiState,
    textarea: &mut TextArea<'_>,
    hint: Option<&str>,
    mouse_pos: Option<(u16, u16)>,
    registry: &ToolRegistry,
) -> Option<ButtonAreas> {
    draw_internal(frame, state, textarea, hint, mouse_pos, registry, None)
}

pub(crate) fn draw_borrowed(
    frame: &mut Frame,
    state: &mut TuiState,
    textarea: &mut TextArea<'_>,
    hint: Option<&str>,
    mouse_pos: Option<(u16, u16)>,
    registry: &ToolRegistry,
    conversation: &mut BorrowedConversation<'_>,
) -> Option<ButtonAreas> {
    draw_internal(
        frame,
        state,
        textarea,
        hint,
        mouse_pos,
        registry,
        Some(conversation),
    )
}

fn draw_internal(
    frame: &mut Frame,
    state: &mut TuiState,
    textarea: &mut TextArea<'_>,
    hint: Option<&str>,
    mouse_pos: Option<(u16, u16)>,
    registry: &ToolRegistry,
    mut conversation: Option<&mut BorrowedConversation<'_>>,
) -> Option<ButtonAreas> {
    let full_area = frame.area();
    // Drill-in conversation model (Phase 6.10): while viewing a subagent
    // conversation, reserve a header above the chat area that re-renders the
    // real `spawn_subagent` tool bubble from the root conversation (same
    // chrome, same collapsed/expanded state, same task/label/agent_type
    // content) — so the drill-in view always shows exactly what the user
    // clicked into, without a separately-maintained synthetic header text.
    // Absent while viewing `Root`. A 1-char scrollbar column is reserved on
    // the right (mirroring the chat area's own content/scrollbar split) and
    // a separator row is rendered below it, mirroring the separator between
    let mut header_lines: Vec<Line<'static>> = Vec::new();
    let mut abort_buttons = Vec::new();
    let mut header_title_rows = Vec::new();
    if conversation.is_none() {
        if let Some((bubble_id, name, bubble_state, collapsed)) =
            &state.subagent_view.subagent_view_bubble
        {
            let header_row_width = full_area.width.saturating_sub(1) as usize;
            let mut discarded_title_rows = std::mem::take(&mut header_title_rows);
            // The header sits directly above the subagent's own transcript, so
            // "Spawn" (relevant only from the root conversation's point of view)
            // is dropped in favor of the shorter "Subagent". Every other tool
            // bubble asks its own tool for the label, like the CLI status line.
            let header_tool = registry.get(name);
            let display_title_override =
                if name == crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME {
                    Some("Subagent".to_string())
                } else {
                    header_tool.as_ref().map(|tool| tool.title())
                };
            let subtype_argument = header_tool
                .as_ref()
                .and_then(|tool| tool.subtype_argument());
            append_tool_bubble_lines(
                &mut header_lines,
                ToolBubbleArgs {
                    id: *bubble_id,
                    name,
                    state: bubble_state,
                    collapsed: *collapsed,
                    spinner_frame: state.spinner_frame,
                    elapsed_seconds: state
                        .subagent_started_at
                        .get(bubble_id)
                        .map(|started| started.elapsed().as_secs()),
                    display_title_override: display_title_override.as_deref(),
                    subtype_argument,
                    path_like_arguments: header_tool
                        .as_ref()
                        .map_or(&[], |tool| tool.path_like_arguments()),
                    user_abortable: header_tool
                        .as_ref()
                        .is_some_and(|tool| tool.user_abortable()),
                    abort_button_enabled: state
                        .abort_confirm
                        .as_ref()
                        .is_none_or(|dialog| dialog.id == *bubble_id),
                },
                &mut discarded_title_rows,
                header_row_width.saturating_sub(4).max(1),
            );
            header_title_rows = discarded_title_rows;
        }
    }
    let header_total = if let Some(conversation) = conversation.as_mut() {
        header_title_rows = prepare_cached_header(
            conversation,
            state,
            registry,
            full_area.width.saturating_sub(1),
        );
        conversation.cache.header.height
    } else {
        header_lines.len()
    };
    let (header_area, area) = if header_total == 0 {
        (None, full_area)
    } else {
        // Cap the header at 40 % of the terminal, matching the clarify-banner
        // convention, so an expanded bubble with a long result never crowds
        // out the chat area entirely.
        let max_header_height = saturating_u16((full_area.height as usize * 40 / 100).max(1));
        let header_height = saturating_u16(header_total.min(max_header_height as usize));
        let [back_button_row, header_area, header_separator_area, rest] = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(header_height),
                Constraint::Length(1),
                Constraint::Fill(1),
            ])
            .areas(full_area);
        (
            Some((back_button_row, header_area, header_separator_area)),
            rest,
        )
    };
    // The input box grows to fit its (word-wrapped) content, capped at 1/3 of
    // the terminal height. Wrapped row count, not logical line count, drives
    // the height so long lines grow the box instead of scrolling it.
    let max_input = (area.height / USER_MESSAGE_INPUT_HEIGHT_TERMINAL_FRACTION).max(3);
    let input_width = area.width.saturating_sub(1).max(1);
    let wrapped_rows = {
        let mut measurement = TextArea::from(textarea.lines().to_vec());
        measurement.set_wrap_mode(textarea.wrap_mode());
        measurement.set_tab_length(textarea.tab_length());
        let measurement_area = Rect::new(0, 0, input_width, 1);
        ratatui::widgets::Widget::render(
            &measurement,
            measurement_area,
            &mut ratatui::buffer::Buffer::empty(measurement_area),
        );
        measurement.move_cursor(ratatui_textarea::CursorMove::Bottom);
        measurement.move_cursor(ratatui_textarea::CursorMove::End);
        measurement.screen_cursor().row + 1
    };
    let input_height = saturating_u16(wrapped_rows.min(max_input as usize).max(1));

    // Tool approval and abort confirmation reserve a title-and-button row above
    // the input so their controls sit immediately above the optional reason.
    // The regular footer stays below the input; neither prompt covers chat.
    //
    // The footer is one area whose height (2 wide / 3 narrow rows, chosen by width and readout length) comes from
    // `footer::footer_height`; its row split happens inside the footer
    // drawing functions.
    let approval_pending = state.pending_approval.is_some();
    let clarify_banner_content_height = state
        .clarify_banner_state
        .pending_clarify
        .as_ref()
        .map(|(question, choices, context)| {
            let width = crate::terminal_text::clarify_banner_wrap_width(area.width);
            let context_rows = context
                .as_deref()
                .map_or(0, |ctx| saturating_u16(render_markdown(ctx, width).len()));
            let context_spacer = u16::from(context.is_some());
            let question_rows = saturating_u16(render_markdown(question, width).len().max(1));
            let choice_rows = choices.as_ref().map_or(0, |choices| {
                choices
                    .iter()
                    .enumerate()
                    .map(|(index, choice)| {
                        crate::terminal_text::clarify_choice_rows(index, choice, width).len()
                    })
                    .sum()
            });
            context_rows
                .saturating_add(context_spacer)
                .saturating_add(question_rows)
                .saturating_add(saturating_u16(choice_rows))
        })
        .unwrap_or(0);
    // Cap the visible height so the banner never consumes more than 40 % of
    // the terminal.  When content is taller the user can scroll.
    let clarify_banner_height = if clarify_banner_content_height > 0 {
        let max_banner_height = (area.height * 40 / 100).max(3);
        clarify_banner_content_height.min(max_banner_height)
    } else {
        0
    };
    let footer_height = footer::footer_height(state, area.width);
    let lower_prompt_height = if approval_pending {
        APPROVAL_PROMPT_HEIGHT
    } else if state.abort_confirm.is_some() {
        ABORT_CONFIRM_HEIGHT
    } else if clarify_banner_height > 0 {
        clarify_banner_height + 1
    } else {
        0
    };
    let [chat_area, separator_area, lower_prompt_area, input_area, footer_area] = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(lower_prompt_height),
            Constraint::Length(input_height),
            Constraint::Length(footer_height),
        ])
        .areas(area);
    let abort_confirm_pending = !approval_pending && state.abort_confirm.is_some();
    let clarification_pending =
        !approval_pending && !abort_confirm_pending && clarify_banner_height > 0;
    let clarify_area = clarification_pending.then_some(lower_prompt_area);
    let approval_area = approval_pending.then_some(lower_prompt_area);
    let abort_confirm_area = abort_confirm_pending.then_some(lower_prompt_area);

    if let Some((back_button_row, header_area, header_separator_area)) = header_area {
        let [header_content_area, header_scrollbar_area] = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Fill(1), Constraint::Length(1)])
            .areas(header_area);
        state.subagent_view.header_bubble_area = header_content_area;

        let total_lines = header_total;
        let visible = header_content_area.height as usize;
        let max_offset = total_lines.saturating_sub(visible);
        // Clamp (rather than trust) the stored offset: the bubble's content
        // height can shrink between frames (e.g. collapsing it, or a shorter
        // subagent result replacing a longer in-progress one), which would
        // otherwise leave the offset pointing past the end of the content.
        let row_offset = state
            .subagent_view
            .header_bubble_scroll_offset
            .min(max_offset);
        state.subagent_view.header_bubble_scroll_offset = row_offset;

        if let Some(conversation) = conversation.as_mut() {
            header_lines = conversation.cache.header.visible_rows(row_offset, visible);
            conversation.cache.painted_rows += header_lines.len();
        } else {
            let (rendered_lines, prefix_widths) =
                rendered_line_selection_data(&header_lines, header_content_area.width);
            state.subagent_view.header_rendered_lines = rendered_lines;
            state.subagent_view.header_rendered_line_prefix_widths = prefix_widths;
            header_lines = header_lines
                .into_iter()
                .skip(row_offset)
                .take(visible)
                .collect();
        }

        if let Some(selection) = state.subagent_view.header_selection {
            if !selection.is_empty() {
                let (start_line, start_col, end_line, end_col) = selection.normalized();
                for (index, line) in header_lines.iter_mut().enumerate() {
                    let index = index + row_offset;
                    if index < start_line || index > end_line {
                        continue;
                    }
                    let column_start = if index == start_line { start_col } else { 0 };
                    let column_end = if index == end_line {
                        end_col
                    } else {
                        usize::MAX
                    };
                    let alignment_offset = line_alignment_offset(line, header_content_area.width);
                    apply_selection_highlight_to_line(
                        line,
                        column_start.saturating_sub(alignment_offset),
                        column_end.saturating_sub(alignment_offset),
                        chat_selection_bg(),
                    );
                }
            }
        }

        // Tint the whole header block (content, scrollbar column and the
        // divider below) so the drill-in header reads as distinct from the
        // scrollable transcript; cells the content leaves untouched keep it.
        for tinted_area in [back_button_row, header_area, header_separator_area] {
            frame.render_widget(
                Block::default().style(Style::default().bg(subagent_view_header_bg_color())),
                tinted_area,
            );
        }
        let paragraph = Paragraph::new(header_lines.clone());
        frame.render_widget(paragraph, header_content_area);
        abort_buttons.extend(paint_abort_buttons(
            frame,
            &header_lines,
            header_content_area,
            row_offset,
            &header_title_rows,
            mouse_pos,
        ));

        // The button is inset by two columns so its `[` (after one padding
        // space) sits above the header's expand/collapse indicator; the
        // hover highlight and hit area cover only the button itself.
        let back_label = " [ ← Back ] ";
        let back_inset = 2.min(back_button_row.width);
        let back_width =
            saturating_u16(back_label.chars().count()).min(back_button_row.width - back_inset);
        let back_button_area = Rect::new(
            back_button_row.x + back_inset,
            back_button_row.y,
            back_width,
            back_button_row.height,
        );
        let back_hovered = mouse_pos.is_some_and(|(column, row)| {
            back_button_area.contains(ratatui::layout::Position::new(column, row))
        });
        let back_style = footer::button_style(
            navigation_background_color(),
            navigation_hover_background_color(),
            back_hovered,
            false,
        );
        frame.render_widget(
            Paragraph::new(Span::styled(back_label, back_style)),
            back_button_area,
        );
        state.subagent_view.back_button_area = back_button_area;

        // Show the scroll indicators/scrollbar only when the bubble's full
        // content overflows the clamped header height. Tinted
        // `subagent_view_separator_color()` — this scrollbar only ever renders
        // while the header bubble (i.e. the subagent view) is showing.
        if total_lines > visible {
            render_chat_scrollbar(
                frame,
                header_scrollbar_area,
                row_offset,
                max_offset,
                total_lines,
                visible,
                subagent_view_separator_color(),
            );
        }

        // Separator between the header bubble and the chat area below it —
        // mirrors the separator between the chat area and the input/footer
        // panel, so the header never reads as part of the scrollable
        // conversation-list. Tinted `subagent_view_separator_color()` (always the
        // case here — this branch only runs while a header bubble, i.e. the
        // subagent view, is showing) rather than the neutral root-view color.
        let header_separator_line = "─".repeat(header_separator_area.width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                header_separator_line,
                Style::default()
                    .fg(subagent_view_separator_color())
                    .add_modifier(Modifier::DIM),
            ))),
            header_separator_area,
        );
    } else {
        state.subagent_view.header_bubble_area = Rect::default();
        state.subagent_view.back_button_area = Rect::default();
        state.subagent_view.header_rendered_lines.clear();
        state
            .subagent_view
            .header_rendered_line_prefix_widths
            .clear();
    }

    abort_buttons.extend(if let Some(conversation) = conversation.as_mut() {
        draw_cached_chat_with_hover(frame, chat_area, state, registry, conversation, mouse_pos)
    } else {
        draw_chat_with_hover(frame, chat_area, state, registry, mouse_pos)
    });

    // Thin solid line separating the conversation area from the lower panel.
    // Tinted the same pinkish/magenta as the header separator while viewing a
    // subagent's drill-in transcript, so the cue survives scrolling even once
    // the (non-scrolling) header bubble is out of view — the neutral color is
    // reserved for the root conversation.
    let in_subagent_view = state.subagent_view.subagent_view_bubble.is_some();
    let separator_color = if in_subagent_view {
        subagent_view_separator_color()
    } else {
        separator_line_color()
    };
    let separator_line = "─".repeat(separator_area.width as usize);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            separator_line,
            Style::default()
                .fg(separator_color)
                .add_modifier(Modifier::DIM),
        ))),
        separator_area,
    );

    // The input box is styled like a sent message: a colored left border, no
    // full frame, no "Input" title. The current mode/steer/approval state is
    // conveyed by the footer, not a border title.
    // Use `▌` (half-block) for the left border so it matches the thick bar
    // rendered by user-message bubbles.
    textarea.set_block(
        Block::default()
            .borders(Borders::LEFT)
            .border_set(ratatui::symbols::border::Set {
                vertical_left: "▌",
                top_left: "▌",
                bottom_left: "▌",
                ..ratatui::symbols::border::PLAIN
            })
            .border_style(
                Style::default()
                    .fg(input_border_color())
                    .add_modifier(Modifier::DIM),
            )
            .style(Style::default().bg(user_message_bg_color())),
    );
    frame.render_widget(&*textarea, input_area);
    // Text typed into the field is discarded by Approve; dim it while that
    // button has focus so the outcome is visible before activating it.
    if approval_pending
        && state.prompt_button_focus == Some(crate::tui_reducer_state::PromptButton::Approve)
    {
        let buffer = frame.buffer_mut();
        for row in input_area.top()..input_area.bottom() {
            for column in input_area.left()..input_area.right() {
                if let Some(cell) = buffer.cell_mut((column, row)) {
                    cell.modifier.insert(Modifier::DIM);
                }
            }
        }
    }

    // InViewport clamps an origin cursor to the actual rendered viewport top.
    // Probe a clone so cursor movement and draft replacement cannot desync it.
    let mut viewport_probe = textarea.clone();
    viewport_probe.move_cursor(ratatui_textarea::CursorMove::Jump(0, 0));
    viewport_probe.move_cursor(ratatui_textarea::CursorMove::InViewport);
    state.input_scroll_top = viewport_probe.screen_cursor().row;

    // Show ↑/↓ based on the tracked viewport position, not the cursor row.
    if wrapped_rows > input_height as usize && input_area.height >= 1 && input_area.width >= 1 {
        let input_indicator_style = Style::default()
            .fg(input_border_color())
            .add_modifier(Modifier::DIM);
        if state.input_scroll_top > 0 {
            frame.render_widget(
                Paragraph::new("↑").style(input_indicator_style),
                Rect::new(input_area.x + input_area.width - 1, input_area.y, 1, 1),
            );
        }
        if state.input_scroll_top + (input_height as usize) < wrapped_rows && input_area.height > 1
        {
            frame.render_widget(
                Paragraph::new("↓").style(input_indicator_style),
                Rect::new(
                    input_area.x + input_area.width - 1,
                    input_area.y + input_area.height - 1,
                    1,
                    1,
                ),
            );
        }
    }

    // When a tool approval or abort confirmation is pending and the input field
    // is empty, overlay a dimmed placeholder hint so the user knows the field
    // accepts the optional reason. The overlay sits one column to the right of
    // the `▌` border character.
    let input_is_empty = textarea.lines() == [""];
    if (approval_pending || abort_confirm_pending)
        && input_is_empty
        && input_area.width > 1
        && input_area.height > 0
    {
        let placeholder = if approval_pending {
            "Optional reason, used only by Deny…"
        } else {
            "Optional reason, used only by Abort…"
        };
        let placeholder_area = Rect {
            x: input_area.x + 1,
            y: input_area.y,
            width: input_area.width - 1,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::styled(
                placeholder,
                Style::default()
                    .fg(muted_text_color())
                    .bg(user_message_bg_color()),
            )),
            placeholder_area,
        );
    }

    draw_slash_overlay(
        frame,
        input_area,
        &state.slash_overlay,
        state.slash_overlay_drag,
        &state.engine_display,
        &mut state.slash_overlay_layout,
        mouse_pos,
    );
    if state.slash_overlay == crate::tui_reducer_state::SlashOverlay::Hidden
        && state.pending_approval.is_none()
        && state.clarify_banner_state.pending_clarify.is_none()
        && !state.help_popup.show_help
        && !state.agents_popup.show
        && state.status_popup.snapshot.is_none()
        && state.board_popup.snapshot.is_none()
        && state.grant_dialog.is_none()
        && state.abort_confirm.is_none()
        && state.subagent_view.subagent_view_bubble.is_none()
    {
        draw_inline_completion(frame, input_area, &mut state.inline_completion);
    } else {
        state.inline_completion.layout = Default::default();
    }

    // Store the input rect for mouse click/drag handling in the event loop.
    state.input_area = input_area;
    // Store the clarify banner rect for mouse click-to-choose handling.
    let (clarify_area, clarify_button_row) = match clarify_area {
        Some(full_area) => {
            let [banner_area, button_row] = Layout::vertical([
                Constraint::Length(full_area.height.saturating_sub(1)),
                Constraint::Length(1),
            ])
            .areas(full_area);
            (Some(banner_area), Some(button_row))
        }
        None => (None, None),
    };
    state.clarify_banner_state.clarify_banner = clarify_area.unwrap_or_default();
    state.clarify_banner_state.ok_button = Rect::default();
    state.clarify_banner_state.cancel_button = Rect::default();
    state.clarify_banner_state.go_to_agent_button = Rect::default();
    if let Some(button_row) = clarify_button_row {
        let areas = draw_clarify_buttons(
            frame,
            button_row,
            state.prompt_button_focus,
            state.prompt_offers_go_to_agent,
            mouse_pos,
        );
        state.clarify_banner_state.ok_button = areas.approve;
        state.clarify_banner_state.cancel_button = areas.deny;
        state.clarify_banner_state.go_to_agent_button = areas.go_to_agent;
    }

    if let (Some(clarify_area), Some((question, choices, context))) = (
        clarify_area,
        state.clarify_banner_state.pending_clarify.as_ref(),
    ) {
        draw_clarify_banner(
            frame,
            clarify_area,
            question,
            choices.as_ref(),
            context.as_deref(),
            state.clarify_banner_state.clarify_banner_drag,
            &mut state.clarify_banner_state.clarify_scroll_offset,
            clarify_banner_content_height as usize,
        );
    }

    let footer_source = conversation
        .as_ref()
        .map(|conversation| conversation.source);
    let grant_dialog_too_small =
        state.grant_dialog.is_some() && grant_dialog::grant_dialog_required_height() > input_area.y;
    let footer_hints = if state.abort_confirm.is_some() {
        footer_keybinding_hints(state, input_is_empty)
    } else if grant_dialog_too_small {
        std::borrow::Cow::Borrowed(grant_dialog_too_small_footer_hints())
    } else if state.board_popup.snapshot.is_some() {
        std::borrow::Cow::Borrowed(board_popup_footer_hints())
    } else if state.status_popup.snapshot.is_some() {
        std::borrow::Cow::Borrowed(status_popup_footer_hints())
    } else if state.agents_popup.show {
        std::borrow::Cow::Borrowed(agents_popup_footer_hints())
    } else if state.help_popup.show_help {
        std::borrow::Cow::Borrowed(help_popup_footer_hints(state))
    } else {
        footer_keybinding_hints(state, input_is_empty)
    };
    draw_normal_footer(
        frame,
        footer_area,
        state,
        &footer_hints,
        hint,
        footer_source,
    );
    // The help popup covers the prompt, so its buttons are not clickable then.
    let button_areas = match (approval_area, state.pending_approval.clone()) {
        (Some(approval_area), Some((_, name, _))) => {
            let areas = draw_approval_prompt(
                frame,
                approval_area,
                state,
                &name,
                state.pending_approval_is_subagent,
                mouse_pos,
            );
            (!state.help_popup.show_help).then_some(areas)
        }
        _ => None,
    };

    if state.help_popup.show_help {
        draw_help_popup(frame, state);
    }
    if state.agents_popup.show {
        draw_agents_popup(frame, state, input_area);
    }
    if state.status_popup.snapshot.is_some() {
        draw_status_popup(frame, state);
    }
    if state.board_popup.snapshot.is_some() {
        draw_board_popup(frame, state, input_area);
    }
    if state.grant_dialog.is_some() {
        draw_grant_dialog(frame, state, input_area, mouse_pos);
    }
    let abort_dialog_open = state.abort_confirm.is_some();
    let abort_confirm_layout = draw_abort_confirm(
        frame,
        state.abort_confirm.as_ref(),
        abort_confirm_area.unwrap_or_default(),
        mouse_pos,
    );

    // Dismiss any toast whose display window has elapsed, then render it.
    state.clear_expired_toast();
    if let Some((message, _)) = state.toast.clone() {
        draw_toast(frame, area, &message);
    }

    let mut button_areas = button_areas.unwrap_or(ButtonAreas {
        approve: Rect::default(),
        deny: Rect::default(),
        grant: Rect::default(),
        go_to_agent: state.clarify_banner_state.go_to_agent_button,
        abort_buttons: Vec::new(),
        abort_confirm: Default::default(),
    });
    let has_abort_buttons = !abort_buttons.is_empty();
    button_areas.abort_buttons = abort_buttons;
    button_areas.abort_confirm = abort_confirm_layout;
    (abort_dialog_open
        || has_abort_buttons
        || state.pending_approval.is_some()
        || state.clarify_banner_state.pending_clarify.is_some())
    .then_some(button_areas)
}
