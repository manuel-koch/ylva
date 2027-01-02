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

//! View layer — `render()` entry point for the Ylva TUI.
//!
//! Test-backend fixtures verify rendering and state synchronization; this module
//! participates in the aggregate coverage gate.
//!
//! Production frames borrow conversation content and move derived selection
//! buffers through a small legacy widget shell, then sync geometry to `AppState`.

use ratatui::Frame;
use ratatui_textarea::TextArea;

use crate::agent::tools::ToolRegistry;
use crate::tui_reducer_state::{
    ActiveSubagentCounts, AppState, BannerDragSelection, BubbleExpansionTarget, ChatEntry,
    ConversationView, Focus,
};
use crate::tui_render_state::TuiState;
use crate::tui_widgets::{self, ButtonAreas};

/// Draw one TUI frame.
///
/// Borrows the active transcript, delegates rendering to the shared widgets,
/// and syncs view geometry and moved selection buffers back to `state`.
/// The `registry` carries no rendering state of its own: tool bubbles look up
/// their display label in it while drawing (`Tool::title()`, e.g.
/// `Web Search (Brave)`) — the same on-demand lookup the CLI status line
/// performs — so a title is never copied into the view-model.
///
/// Called inside `terminal.draw(|frame| { render::render(frame, …); })`.
pub fn render(
    frame: &mut Frame,
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    hint: Option<&str>,
    mouse_pos: Option<(u16, u16)>,
    registry: &ToolRegistry,
) {
    render_internal(frame, state, textarea, hint, mouse_pos, registry, false);
}

pub(crate) fn render_expansion_feedback(
    frame: &mut Frame,
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    hint: Option<&str>,
    mouse_pos: Option<(u16, u16)>,
    registry: &ToolRegistry,
) {
    render_internal(frame, state, textarea, hint, mouse_pos, registry, true);
}

fn render_internal(
    frame: &mut Frame,
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    hint: Option<&str>,
    mouse_pos: Option<(u16, u16)>,
    registry: &ToolRegistry,
    expansion_feedback: bool,
) {
    let feedback_scroll = expansion_feedback.then_some((
        state.conversation.scroll_offset,
        state.conversation.scroll_locked,
    ));
    if !state.render_cache_tracking {
        state.render_cache.clear();
    }
    let mut render_state = project_snapshot(state, false);
    render_state.conversation.chat_rendered_lines =
        std::mem::take(&mut state.conversation.chat_rendered_lines);
    render_state.conversation.chat_rendered_line_prefix_widths =
        std::mem::take(&mut state.conversation.chat_rendered_line_prefix_widths);
    render_state.subagent_view.header_rendered_lines =
        std::mem::take(&mut state.subagent_view.header_rendered_lines);
    render_state
        .subagent_view
        .header_rendered_line_prefix_widths =
        std::mem::take(&mut state.subagent_view.header_rendered_line_prefix_widths);
    let mut cache = std::mem::take(&mut state.render_cache);
    let mut source = tui_widgets::ConversationSource::from_app(state);
    if expansion_feedback {
        source.expansion_feedback = state.pending_bubble_expansion;
    }
    cache.activate(source.run_id);
    let button_areas = tui_widgets::draw_borrowed(
        frame,
        &mut render_state,
        textarea,
        hint,
        mouse_pos,
        registry,
        &mut tui_widgets::BorrowedConversation {
            source: &source,
            cache: &mut cache,
        },
    );
    if let Some(target) = source.expansion_feedback {
        draw_expansion_indicator(frame, &render_state, target);
    }
    state.render_cache = cache;
    sync_from_draw(state, render_state, button_areas);
    if let Some((offset, locked)) = feedback_scroll {
        state.conversation.scroll_offset = offset;
        state.conversation.scroll_locked = locked;
    }
}

const EXPANSION_FEEDBACK_LABEL: &str = " Expanding… ";

fn draw_expansion_indicator(frame: &mut Frame, state: &TuiState, target: BubbleExpansionTarget) {
    use ratatui::{
        layout::Rect,
        style::{Modifier, Style},
        widgets::Paragraph,
    };

    let (area, title_row) = match target {
        BubbleExpansionTarget::Tool(id)
            if state
                .subagent_view
                .subagent_view_bubble
                .as_ref()
                .is_some_and(|bubble| bubble.0 == id) =>
        {
            (state.subagent_view.header_bubble_area, Some(0))
        }
        _ => {
            let absolute_row = match target {
                BubbleExpansionTarget::Tool(id) => state
                    .conversation
                    .bubble_title_rows
                    .iter()
                    .find(|(_, _, bubble_id)| *bubble_id == id)
                    .map(|(start, ..)| *start),
                BubbleExpansionTarget::Thinking(index) => state
                    .conversation
                    .thinking_title_rows
                    .iter()
                    .find(|(_, _, entry_index)| *entry_index == index)
                    .map(|(start, ..)| *start),
            };
            (
                state.conversation.chat_area,
                absolute_row.and_then(|row| row.checked_sub(state.conversation.scroll_offset)),
            )
        }
    };
    let Some(row) = title_row.filter(|row| *row < usize::from(area.height)) else {
        return;
    };
    let width = (ratatui::text::Line::from(EXPANSION_FEEDBACK_LABEL).width() as u16)
        .min(area.width.saturating_sub(3));
    if width == 0 {
        return;
    }
    frame.render_widget(
        Paragraph::new(EXPANSION_FEEDBACK_LABEL).style(
            Style::default()
                .fg(crate::theme::notice_color())
                .add_modifier(Modifier::BOLD),
        ),
        Rect::new(area.right() - width, area.y + row as u16, width, 1),
    );
}

/// Snapshot of the agents popup for one frame; rows are built only while it
/// is shown.
pub(crate) fn agents_popup_render_state(
    state: &AppState,
) -> crate::tui_render_state::AgentsPopupRenderState {
    if !state.show_agents_popup() {
        return Default::default();
    }
    let rows = state.agent_rows(std::time::Instant::now());
    crate::tui_render_state::AgentsPopupRenderState {
        show: true,
        selected_index: state.agents_popup_selected_index(&rows),
        rows,
        scroll_offset: state.agents_popup.scroll_offset,
        reveal_selection: state.agents_popup.reveal_selection,
        popup_rect: state.layout.agents_popup.rect,
        row_hitboxes: state.layout.agents_popup.row_hitboxes.clone(),
        visible_rows: state.layout.agents_popup.visible_rows,
    }
}

/// Snapshot of the status popup for one frame; empty unless it is shown.
pub(crate) fn status_popup_render_state(
    state: &AppState,
) -> crate::tui_render_state::StatusPopupRenderState {
    if !state.show_status_popup() {
        return Default::default();
    }
    crate::tui_render_state::StatusPopupRenderState {
        snapshot: state.status_popup.snapshot.clone(),
        scroll_offset: state.status_popup.scroll_offset,
        popup_rect: state.layout.status_popup.rect,
        visible_rows: state.layout.status_popup.visible_rows,
        content_area: state.layout.status_popup.content_area,
        rendered_lines: Vec::new(),
        selection: state.status_popup.selection,
    }
}

/// Snapshot of the board popup for one frame; empty unless it is shown.
pub(crate) fn board_popup_render_state(
    state: &AppState,
) -> crate::tui_render_state::BoardPopupRenderState {
    if !matches!(state.focus, crate::tui_reducer_state::Focus::BoardPopup) {
        return Default::default();
    }
    crate::tui_render_state::BoardPopupRenderState {
        snapshot: state.board_popup.snapshot.clone(),
        scroll_offset: state.board_popup.scroll_offset,
        popup_rect: state.layout.board_popup.rect,
        visible_rows: state.layout.board_popup.visible_rows,
        content_area: state.layout.board_popup.content_area,
        rendered_lines: Vec::new(),
        selection: state.board_popup.selection,
    }
}

/// Project the canonical [`AppState`] to the legacy [`TuiState`] snapshot
/// required by [`crate::tui_widgets::draw`].
///
/// Owned compatibility projection used by snapshot tests, not production frames.
#[cfg(test)]
fn project_for_draw(state: &AppState) -> TuiState {
    project_snapshot(state, true)
}

fn project_snapshot(state: &AppState, include_content: bool) -> TuiState {
    // The modal agents popup only overlays an outstanding approval (like it
    // does a clarify banner); the prompt stays drawn beneath it.
    let pending_approval = match &state.focus {
        Focus::ToolApproval { tool_id, tool_name } => Some((*tool_id, tool_name.clone())),
        Focus::AgentsPopup | Focus::StatusPopup
            if !matches!(
                state.mode,
                crate::tui_reducer_state::TuiMode::ClarifyPending { .. }
            ) =>
        {
            state.pending_tool_approval()
        }
        _ => None,
    }
    .map(|(tool_id, tool_name)| (tool_id, tool_name, serde_json::Value::Null));
    // A pending approval belongs to a subagent, not the root agent, when
    // its `tool_id` lives in any tracked subagent's own transcript rather than
    // `chat_entries` — this can be true even while `active_view == Root`
    // (the user manually navigated back to the root conversation via Esc
    // (empty draft) while a subagent's own tool call is still awaiting
    // approval), in which case the approval footer needs to say so
    // explicitly (see `tui_widgets::draw_approval_prompt`), since the
    // pending tool call is otherwise invisible from the root transcript.
    let pending_approval_is_subagent = pending_approval.as_ref().is_some_and(|(tool_id, _, _)| {
        state.subagent_conversations.values().any(|conversation| {
            conversation
                .messages
                .iter()
                .any(|entry| matches!(entry, ChatEntry::ToolBubble { id, .. } if id == tool_id))
        })
    });
    // Drill-in conversation model (Phase 6.10): while viewing a subagent, the
    // main chat area and in-flight stream text project from that subagent's own
    // transcript/accumulator instead of the root's — the root's own
    // stream/tool activity (and any other subagent's) keeps running in the
    // background but must not bleed into the transcript the user is
    // currently looking at.
    let showing_subagent_run_id = match &state.active_view {
        ConversationView::Subagent { run_id, .. } => Some(*run_id),
        ConversationView::Root => None,
    };
    let active_subagent_counts = if showing_subagent_run_id.is_some() {
        ActiveSubagentCounts::default()
    } else {
        state.active_subagent_counts()
    };
    let (
        chat_entries,
        partial_assistant_text,
        partial_thinking_text,
        thinking_started_at,
        partial_thinking_collapsed,
    ) = if let Some(conversation) =
        showing_subagent_run_id.and_then(|run_id| state.subagent_conversations.get(&run_id))
    {
        (
            if include_content {
                conversation.messages.clone()
            } else {
                Vec::new()
            },
            if include_content {
                conversation.turn_buffer.partial_assistant_text.clone()
            } else {
                String::new()
            },
            if include_content {
                conversation.turn_buffer.partial_thinking_text.clone()
            } else {
                String::new()
            },
            conversation.turn_buffer.thinking_started_at,
            conversation.turn_buffer.partial_thinking_collapsed,
        )
    } else {
        (
            if include_content {
                state.chat_entries.clone()
            } else {
                Vec::new()
            },
            if include_content {
                state.turn_buffer.partial_assistant_text.clone()
            } else {
                String::new()
            },
            if include_content {
                state.turn_buffer.partial_thinking_text.clone()
            } else {
                String::new()
            },
            state.turn_buffer.thinking_started_at,
            state.turn_buffer.partial_thinking_collapsed,
        )
    };
    // Drill-in conversation model (Phase 6.10): the subagent-view header
    // re-renders the *real* `spawn_subagent` `ToolBubble` from the root
    // conversation — same chrome, same collapsed state, same task/label/
    // agent_type content — rather than a separately-maintained header
    // string. `AppState::header_bubble_id` is the single source of truth for
    // which bubble that is (also used by `presenter::route_mouse` to route
    // header clicks to the same bubble's collapse toggle).
    let subagent_view_bubble = state.header_bubble_id().and_then(|bubble_id| {
        state.chat_entries.iter().find_map(|entry| match entry {
            ChatEntry::ToolBubble {
                id,
                name,
                state: bubble_state,
                collapsed,
            } if *id == bubble_id => Some((
                *id,
                name.clone(),
                if include_content {
                    (**bubble_state).clone()
                } else {
                    crate::tui_reducer_state::ToolCallState::Killed
                },
                *collapsed,
            )),
            _ => None,
        })
    });
    // Keep the root/parent status separately: the drilled-into subagent's own
    // streaming/tool-running/idle status, not the root's — see
    // `AppState::agent_mode_for_subagent` for why `agent_mode()` alone is wrong
    // here (it would gate the subagent's in-flight thinking/response bubble on
    // the root's `TuiMode` instead of the subagent's).
    let parent_agent_mode = state.agent_mode();
    let agent_mode = match &state.active_view {
        ConversationView::Subagent { run_id, .. } => state.agent_mode_for_subagent(*run_id),
        ConversationView::Root => parent_agent_mode,
    };
    let engine_display = showing_subagent_run_id
        .and_then(|run_id| state.subagent_engine_displays.get(&run_id))
        .map(|subagent_display| {
            let mut subagent_display = subagent_display.clone();
            if subagent_display.inherits_parent_runtime {
                subagent_display.engine_name = state.engine_display.engine_name.clone();
                subagent_display.provider_connection =
                    state.engine_display.provider_connection.clone();
                subagent_display.model = state.engine_display.model.clone();
                subagent_display.reasoning_effort = state.engine_display.reasoning_effort.clone();
                subagent_display.config_modified = state.engine_display.config_modified;
                if let Some(compaction) = &mut subagent_display.compaction_engine {
                    if compaction.follows_conversation {
                        compaction.config_modified = subagent_display.config_modified;
                        compaction.engine_name = subagent_display.engine_name.clone();
                        compaction.provider_connection =
                            subagent_display.provider_connection.clone();
                        compaction.model = subagent_display.model.clone();
                        if let Some(parent_compaction) = state
                            .engine_display
                            .compaction_engine
                            .as_ref()
                            .filter(|compaction| compaction.follows_conversation)
                        {
                            compaction.context_length = parent_compaction.context_length;
                        }
                        compaction.shares_conversation = true;
                    } else {
                        compaction.shares_conversation = compaction.shares_conversation
                            && !compaction.engine_name.is_empty()
                            && compaction.engine_name == subagent_display.engine_name;
                    }
                }
            }
            subagent_display
        })
        .unwrap_or_else(|| state.engine_display.clone());
    TuiState {
        display_metadata: state.display_metadata.clone(),
        parent_agent_mode,
        agent_mode,
        compacting: state
            .compaction_requests
            .contains_key(&showing_subagent_run_id),
        active_subagent_counts,
        has_subagents: !state.subagent_conversations.is_empty(),
        engine_display,
        chat_entries,
        subagent_started_at: state.subagent_started_at(),
        partial_assistant_text,
        partial_thinking_text,
        thinking_started_at,
        partial_thinking_collapsed,
        pending_model_notices: if include_content && showing_subagent_run_id.is_none() {
            state.pending_model_notices.clone()
        } else {
            Vec::new()
        },
        queued_steer_texts: if include_content && showing_subagent_run_id.is_none() {
            state.queued_steer_texts.clone()
        } else {
            Vec::new()
        },
        steer_indicator: state.steer_indicator && showing_subagent_run_id.is_none(),
        pending_approval,
        pending_approval_is_subagent,
        prompt_offers_go_to_agent: state.prompt_owner_elsewhere().is_some(),
        prompt_button_focus: state.focused_prompt_button(),
        deferred_prompt_count: state.deferred_prompt_count(),
        input_history: if include_content {
            state.input_history.clone()
        } else {
            Vec::new()
        },
        history_index: state.history_index,
        context_usage_text: state
            .active_context_usage()
            .map(crate::tui_reducer_state::format_context_usage_readout),
        cost_total_text: crate::llm::CostLedger::process().totals_text(),
        token_totals: crate::llm::TokenUsageLedger::process().totals(),
        draft: state.draft.clone(),
        input_area: state.layout.input_area.rect,
        toast: state.toast.clone(),
        spinner_frame: state.spinner_frame,
        input_scroll_top: state.input_scroll_top,
        slash_overlay: state.slash_overlay.clone(),
        slash_overlay_drag: state.slash_overlay_drag_selection(),
        slash_overlay_layout: state.layout.slash_overlay.clone(),
        inline_completion: crate::tui_render_state::InlineCompletionRenderState {
            candidates: state
                .completion
                .as_ref()
                .map_or_else(Vec::new, |completion| {
                    if completion.visibility
                        == crate::tui_reducer_state::CompletionVisibility::Visible
                    {
                        completion.candidates.clone()
                    } else {
                        Vec::new()
                    }
                }),
            selected_name: state
                .completion
                .as_ref()
                .and_then(|completion| completion.selected_name.clone()),
            first_visible_row: state
                .completion
                .as_ref()
                .map_or(0, |completion| completion.first_visible_row),
            drag_selection: state.inline_completion_drag_selection(),
            layout: state.layout.inline_completion.clone(),
        },
        help_popup: crate::tui_render_state::HelpPopupState {
            show_help: state.show_help(),
            help_scroll_offset: state.help_popup.help_scroll_offset,
            help_scroll_x: state.help_popup.help_scroll_x,
            help_popup_rect: state.layout.help_popup.rect,
            help_content_area: state.layout.help_popup.content_area,
            help_rendered_lines: state.help_popup.help_rendered_lines.clone(),
            help_selection: state.help_popup.help_selection,
            help_drag_active: state.help_popup.help_drag_active,
        },
        agents_popup: agents_popup_render_state(state),
        status_popup: status_popup_render_state(state),
        board_popup: board_popup_render_state(state),
        grant_dialog: state.visible_grant_dialog().cloned(),
        grant_dialog_layout: state.layout.grant_dialog.clone(),
        abort_confirm: state.abort_confirm.clone(),
        clarify_banner_state: crate::tui_render_state::ClarifyBannerState {
            pending_clarify: if let crate::tui_reducer_state::TuiMode::ClarifyPending {
                question,
                context,
                choices,
                ..
            } = &state.mode
            {
                Some((question.clone(), choices.clone(), context.clone()))
            } else {
                None
            },
            clarify_scroll_offset: state.clarify_banner_state.clarify_scroll_offset,
            clarify_banner_drag: match (
                state.clarify_banner_state.clarify_choice_mousedown,
                state.clarify_banner_state.clarify_banner_drag_end,
            ) {
                (Some((c1, r1)), Some((c2, r2))) => {
                    let ((start_row, start_col), (end_row, end_col)) = if (r1, c1) <= (r2, c2) {
                        ((r1, c1), (r2, c2))
                    } else {
                        ((r2, c2), (r1, c1))
                    };
                    Some(BannerDragSelection {
                        start_row,
                        start_col,
                        end_row,
                        end_col,
                    })
                }
                _ => None,
            },
            clarify_banner: ratatui::layout::Rect::default(),
            ok_button: ratatui::layout::Rect::default(),
            cancel_button: ratatui::layout::Rect::default(),
            go_to_agent_button: ratatui::layout::Rect::default(),
        },
        subagent_view: crate::tui_render_state::SubagentViewState {
            subagent_view_bubble,
            header_bubble_scroll_offset: state.subagent_view.header_bubble_scroll_offset,
            header_bubble_area: ratatui::layout::Rect::default(),
            back_button_area: ratatui::layout::Rect::default(),
            header_rendered_lines: if include_content {
                state.subagent_view.header_rendered_lines.clone()
            } else {
                Vec::new()
            },
            header_rendered_line_prefix_widths: if include_content {
                state
                    .subagent_view
                    .header_rendered_line_prefix_widths
                    .clone()
            } else {
                Vec::new()
            },
            header_selection: state.subagent_view.header_selection,
            header_drag_active: state.subagent_view.header_drag_active,
        },
        conversation: crate::tui_render_state::ConversationListState {
            scroll_offset: state.conversation.scroll_offset,
            scroll_locked: state.conversation.scroll_locked,
            chat_area_height: state.conversation.chat_area_height,
            chat_area: state.layout.chat_area.rect,
            chat_scrollbar: state.layout.chat_scrollbar,
            chat_rendered_lines: if include_content {
                state.conversation.chat_rendered_lines.clone()
            } else {
                Vec::new()
            },
            chat_rendered_line_prefix_widths: if include_content {
                state.conversation.chat_rendered_line_prefix_widths.clone()
            } else {
                Vec::new()
            },
            chat_selection: state.conversation.chat_selection,
            chat_drag_active: state.conversation.chat_drag_active,
            bubble_title_rows: state.conversation.bubble_title_rows.clone(),
            thinking_title_rows: state.conversation.thinking_title_rows.clone(),
        },
    }
}

/// Sync the view-geometry fields that [`crate::tui_widgets::draw`] writes back into
/// the canonical [`AppState`] after each frame.
fn sync_from_draw(state: &mut AppState, rendered: TuiState, button_areas: Option<ButtonAreas>) {
    state.layout.input_area.rect = rendered.input_area;
    state.layout.chat_area.rect = rendered.conversation.chat_area;
    state.layout.chat_scrollbar = rendered.conversation.chat_scrollbar;
    state.layout.clarify_banner = rendered.clarify_banner_state.clarify_banner;
    state.layout.header_bubble = rendered.subagent_view.header_bubble_area;
    state.subagent_view.header_bubble_scroll_offset =
        rendered.subagent_view.header_bubble_scroll_offset;
    state.subagent_view.header_rendered_lines = rendered.subagent_view.header_rendered_lines;
    state.subagent_view.header_rendered_line_prefix_widths =
        rendered.subagent_view.header_rendered_line_prefix_widths;
    state.subagent_view.header_selection = rendered.subagent_view.header_selection;
    state.subagent_view.header_drag_active = rendered.subagent_view.header_drag_active;
    state.layout.agents_popup.rect = rendered.agents_popup.popup_rect;
    state.layout.agents_popup.row_hitboxes = rendered.agents_popup.row_hitboxes;
    state.layout.agents_popup.visible_rows = rendered.agents_popup.visible_rows;
    state.agents_popup.scroll_offset = rendered.agents_popup.scroll_offset;
    state.agents_popup.reveal_selection = rendered.agents_popup.reveal_selection;
    state.layout.status_popup.rect = rendered.status_popup.popup_rect;
    state.layout.status_popup.visible_rows = rendered.status_popup.visible_rows;
    state.layout.status_popup.content_area = rendered.status_popup.content_area;
    state.status_popup.scroll_offset = rendered.status_popup.scroll_offset;
    state.status_popup.rendered_lines = rendered.status_popup.rendered_lines;
    state.layout.board_popup.rect = rendered.board_popup.popup_rect;
    state.layout.board_popup.visible_rows = rendered.board_popup.visible_rows;
    state.layout.board_popup.content_area = rendered.board_popup.content_area;
    state.board_popup.scroll_offset = rendered.board_popup.scroll_offset;
    state.board_popup.rendered_lines = rendered.board_popup.rendered_lines;
    state.layout.grant_dialog = rendered.grant_dialog_layout;
    state.layout.help_popup.rect = rendered.help_popup.help_popup_rect;
    state.layout.help_popup.content_area = rendered.help_popup.help_content_area;
    state.layout.slash_overlay = rendered.slash_overlay_layout;
    if state.layout.inline_completion.detail_area != rendered.inline_completion.layout.detail_area
        || state.layout.inline_completion.detail_rows
            != rendered.inline_completion.layout.detail_rows
    {
        state.inline_completion_drag_start = None;
        state.inline_completion_drag_end = None;
    }
    state.layout.inline_completion = rendered.inline_completion.layout;
    if let Some(completion_state) = state.completion.as_mut() {
        completion_state.first_visible_row = rendered.inline_completion.first_visible_row;
    }
    let buttons = button_areas.unwrap_or(ButtonAreas {
        approve: ratatui::layout::Rect::default(),
        deny: ratatui::layout::Rect::default(),
        grant: ratatui::layout::Rect::default(),
        go_to_agent: rendered.clarify_banner_state.go_to_agent_button,
        abort_buttons: Vec::new(),
        abort_confirm: Default::default(),
    });
    state.layout.approve_button = buttons.approve;
    state.layout.deny_button = buttons.deny;
    state.layout.grant_button = buttons.grant;
    state.layout.go_to_agent_button = buttons.go_to_agent;
    state.layout.abort_buttons = buttons.abort_buttons;
    state.layout.abort_confirm = buttons.abort_confirm;
    state.layout.clarify_ok_button = rendered.clarify_banner_state.ok_button;
    state.layout.clarify_cancel_button = rendered.clarify_banner_state.cancel_button;
    state.layout.subagent_back_button = rendered.subagent_view.back_button_area;
    state.input_scroll_top = rendered.input_scroll_top;
    state.conversation.scroll_offset = rendered.conversation.scroll_offset;
    state.conversation.scroll_locked = rendered.conversation.scroll_locked;
    state.conversation.bubble_title_rows = rendered.conversation.bubble_title_rows;
    state.conversation.thinking_title_rows = rendered.conversation.thinking_title_rows;
    // Resolve a pending "scroll back to the drilled-in-from bubble"
    // navigation (armed by `AppState::switch_to_root_view`) now that
    // `bubble_title_rows` reflects this frame's *root* transcript (the very
    // frame after the switch, since `active_view` already flipped to `Root`
    // before this draw call ran) rather than the subagent's. Resolving by the
    // bubble's current row — instead of trusting the raw offset saved at
    // drill-in time — stays correct even if the root conversation grew while
    // the subagent view was open. Left unresolved (and silently dropped) if the
    // bubble is no longer present, leaving whatever `saved_root_scroll`
    // placeholder was already restored.
    if let Some(target_id) = state.pending_scroll_to_bubble.take() {
        if let Some((start_row, ..)) = state
            .conversation
            .bubble_title_rows
            .iter()
            .find(|(_, _, id)| *id == target_id)
        {
            state.conversation.scroll_offset = *start_row;
            state.conversation.scroll_locked = false;
        }
    }
    state.conversation.chat_rendered_lines = rendered.conversation.chat_rendered_lines;
    state.conversation.chat_rendered_line_prefix_widths =
        rendered.conversation.chat_rendered_line_prefix_widths;
    state.help_popup.help_scroll_offset = rendered.help_popup.help_scroll_offset;
    state.help_popup.help_scroll_x = rendered.help_popup.help_scroll_x;
    state.help_popup.help_rendered_lines = rendered.help_popup.help_rendered_lines;
    state.help_popup.help_selection = rendered.help_popup.help_selection;
    state.help_popup.help_drag_active = rendered.help_popup.help_drag_active;
    state.clarify_banner_state.clarify_scroll_offset =
        rendered.clarify_banner_state.clarify_scroll_offset;
    state.toast = rendered.toast;
}

#[cfg(test)]
#[path = "render/cache_tests.rs"]
mod cache_tests;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::tui_reducer_state::{ChatEntry, SubagentRunInfo, ToolCallState};

    #[test]
    fn expansion_feedback_reuses_collapsed_layouts_before_building_large_bodies() {
        use crate::tui_reducer_state::{ResultSection, STREAMING_THINKING_ENTRY_INDEX};
        use ratatui::{backend::TestBackend, Terminal};
        use std::time::Duration;

        for surface in [
            "root-tool",
            "subagent-tool",
            "header",
            "thinking",
            "subagent-thinking",
            "streaming",
        ] {
            let mut state = AppState::new();
            state.enable_render_cache();
            let bubble_id = Uuid::new_v4();
            let content = "Cold expansion body marker\n\n".repeat(2_000);
            let entry = if surface.ends_with("thinking") {
                ChatEntry::ThinkingMessage {
                    text: content.clone(),
                    collapsed: true,
                    duration: Duration::from_secs(1),
                }
            } else {
                ChatEntry::ToolBubble {
                    id: bubble_id,
                    name: if surface == "header" {
                        "spawn_subagent"
                    } else {
                        "read"
                    }
                    .to_string(),
                    state: Box::new(ToolCallState::Done {
                        duration_available: true,
                        arguments: serde_json::json!({}),
                        title_arguments: Vec::new(),
                        content_sections: Vec::new(),
                        result_section: ResultSection::plain(content.clone()),
                        summary: Vec::new(),
                        duration: Duration::from_secs(1),
                    }),
                    collapsed: true,
                }
            };
            if surface.starts_with("subagent-") || surface == "header" {
                let run_id = Uuid::new_v4();
                let mut entry = Some(entry);
                let header_bubble_id = if surface == "header" {
                    bubble_id
                } else {
                    Uuid::new_v4()
                };
                if surface == "header" {
                    state.chat_entries.push(entry.take().unwrap());
                } else {
                    push_spawn_bubble(&mut state, header_bubble_id, "reviewer", "Review");
                }
                state.start_subagent_run(SubagentRunInfo {
                    run_id,
                    bubble_id: header_bubble_id,
                    agent_type: "reviewer".to_string(),
                    task: "Review".to_string(),
                    label: "Review".to_string(),
                });
                if surface != "header" {
                    state
                        .subagent_conversations
                        .get_mut(&run_id)
                        .unwrap()
                        .messages
                        .push(entry.take().unwrap());
                }
                state.switch_to_subagent_view(run_id);
            } else if surface == "streaming" {
                state.turn_buffer.partial_thinking_text = content;
                state.turn_buffer.partial_thinking_collapsed = true;
            } else {
                state.chat_entries.push(entry);
            }
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            let mut textarea = TextArea::default();
            let registry = ToolRegistry::new();
            terminal
                .draw(|frame| render(frame, &mut state, &mut textarea, None, None, &registry))
                .unwrap();
            let body_builds = state.render_cache.body_layout_builds;
            match surface {
                "header" => state.toggle_header_bubble_collapsed(),
                "thinking" | "subagent-thinking" => state.toggle_thinking_collapsed(0),
                "streaming" => state.toggle_partial_thinking_collapsed(),
                _ => state.toggle_tool_bubble_collapsed(bubble_id),
            }
            let target = if surface.ends_with("thinking") {
                BubbleExpansionTarget::Thinking(0)
            } else if surface == "streaming" {
                BubbleExpansionTarget::Thinking(STREAMING_THINKING_ENTRY_INDEX)
            } else {
                BubbleExpansionTarget::Tool(bubble_id)
            };
            assert_eq!(state.pending_bubble_expansion, Some(target), "{surface}");
            let scroll_before_feedback = (
                state.conversation.scroll_offset,
                state.conversation.scroll_locked,
            );
            terminal
                .draw(|frame| {
                    render_expansion_feedback(
                        frame,
                        &mut state,
                        &mut textarea,
                        None,
                        None,
                        &registry,
                    )
                })
                .unwrap();
            let text: String = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            assert!(text.contains(EXPANSION_FEEDBACK_LABEL), "{surface}");
            assert!(!text.contains("Cold expansion body marker"), "{surface}");
            assert_eq!(
                state.render_cache.body_layout_builds, body_builds,
                "{surface}"
            );
            assert_eq!(
                (
                    state.conversation.scroll_offset,
                    state.conversation.scroll_locked
                ),
                scroll_before_feedback,
                "{surface}",
            );
            crate::presenter::update(
                &mut state,
                crate::presenter::TuiEvent::Domain(
                    crate::tui_reducer_state::DomainEvent::BubbleExpansionFeedbackShown,
                ),
                &crate::presenter::TextareaContext {
                    is_empty: true,
                    text: String::new(),
                    cursor_screen_row: 0,
                    screen_row_is_last: true,
                    ..Default::default()
                },
            );
            assert_eq!(state.pending_bubble_expansion, None);
            terminal
                .draw(|frame| render(frame, &mut state, &mut textarea, None, None, &registry))
                .unwrap();
            let text: String = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            assert!(text.contains("Cold expansion body marker"), "{surface}");
            assert!(!text.contains(EXPANSION_FEEDBACK_LABEL), "{surface}");
            assert!(
                state.render_cache.body_layout_builds > body_builds,
                "{surface}"
            );
        }
    }

    #[test]
    fn scrollbar_clicks_move_the_rendered_conversation_to_the_requested_position() {
        assert_scrollbar_click_positions(false, false);
    }

    #[test]
    fn scrollbar_clicks_move_the_rendered_subagent_conversation() {
        assert_scrollbar_click_positions(true, false);
    }

    #[test]
    fn scrollbar_clicks_work_with_the_owned_render_projection() {
        assert_scrollbar_click_positions(false, true);
    }

    fn assert_scrollbar_click_positions(subagent_view: bool, owned_projection: bool) {
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        use ratatui::{backend::TestBackend, Terminal};

        let mut state = AppState::new();
        let message = ChatEntry::AssistantMessage {
            text: (0..200).map(|index| format!("Line {index}\n\n")).collect(),
            interrupted: false,
        };
        if subagent_view {
            let run_id = Uuid::new_v4();
            let bubble_id = Uuid::new_v4();
            push_spawn_bubble(&mut state, bubble_id, "reviewer", "Review");
            state.start_subagent_run(SubagentRunInfo {
                run_id,
                bubble_id,
                agent_type: "reviewer".to_string(),
                task: "Review".to_string(),
                label: "Review".to_string(),
            });
            state
                .subagent_conversations
                .get_mut(&run_id)
                .unwrap()
                .messages
                .push(message);
            state.switch_to_subagent_view(run_id);
        } else {
            state.chat_entries.push(message);
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut textarea = TextArea::default();
        let registry = ToolRegistry::new();
        let draw = |frame: &mut Frame, state: &mut AppState, textarea: &mut TextArea<'_>| {
            if owned_projection {
                let mut projected = project_for_draw(state);
                let buttons =
                    tui_widgets::draw(frame, &mut projected, textarea, None, None, &registry);
                sync_from_draw(state, projected, buttons);
            } else {
                render(frame, state, textarea, None, None, &registry);
            }
        };
        terminal
            .draw(|frame| draw(frame, &mut state, &mut textarea))
            .unwrap();
        let maximum = state.conversation.scroll_offset;
        assert!(maximum > 0);
        let area = state.layout.chat_area.rect;
        let track_height = usize::from(area.height - 2);
        for (row, expected) in [
            (area.y, 0),
            (area.y + 1, 0),
            (
                area.y + 1 + (track_height / 2) as u16,
                maximum * (track_height / 2) / (track_height - 1),
            ),
            (area.bottom() - 2, maximum),
            (area.bottom() - 1, maximum),
        ] {
            let effects = crate::presenter::update(
                &mut state,
                crate::presenter::TuiEvent::Mouse(MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: area.right(),
                    row,
                    modifiers: KeyModifiers::NONE,
                }),
                &crate::presenter::TextareaContext {
                    is_empty: true,
                    text: String::new(),
                    cursor_screen_row: 0,
                    screen_row_is_last: true,
                    ..Default::default()
                },
            );
            assert!(effects.is_empty());
            assert_eq!(state.conversation.scroll_offset, expected, "row {row}");
            assert_eq!(state.conversation.scroll_locked, expected == maximum);
            assert!(!state.conversation.chat_drag_active);
            let effects = crate::presenter::update(
                &mut state,
                crate::presenter::TuiEvent::Mouse(MouseEvent {
                    kind: MouseEventKind::Up(MouseButton::Left),
                    column: area.right(),
                    row,
                    modifiers: KeyModifiers::NONE,
                }),
                &crate::presenter::TextareaContext {
                    is_empty: true,
                    text: String::new(),
                    cursor_screen_row: 0,
                    screen_row_is_last: true,
                    ..Default::default()
                },
            );
            assert!(effects.is_empty());
            terminal
                .draw(|frame| draw(frame, &mut state, &mut textarea))
                .unwrap();
            assert_eq!(state.conversation.scroll_offset, expected);
        }
        state.chat_entries.clear();
        if subagent_view {
            state
                .subagent_conversations
                .values_mut()
                .for_each(|conversation| conversation.messages.clear());
        }
        terminal
            .draw(|frame| draw(frame, &mut state, &mut textarea))
            .unwrap();
        assert!(state.layout.chat_scrollbar.rect.is_empty());
        assert_eq!(state.layout.chat_scrollbar.maximum_scroll_offset, 0);
    }

    /// Pushes a `spawn_subagent` `ToolBubble` into `state.chat_entries` (the
    /// root transcript) whose title arguments mirror `run_id`'s
    /// `SubagentRunInfo`, so `project_for_draw` can find it as the subagent-view
    /// header source.
    fn push_spawn_bubble(state: &mut AppState, bubble_id: Uuid, agent_type: &str, task: &str) {
        state.chat_entries.push(ChatEntry::ToolBubble {
            id: bubble_id,
            name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({ "agent_type": agent_type, "task": task }),
                content_sections: vec![],
                title_arguments: vec![
                    ("agent_type".to_string(), serde_json::json!(agent_type)),
                    ("task".to_string(), serde_json::json!(task)),
                ],
                progress_arguments: vec![],
            }),
            collapsed: false,
        });
    }

    #[test]
    fn project_for_draw_uses_root_transcript_and_no_header_by_default() {
        let mut state = AppState::new();
        state.chat_entries.push(ChatEntry::AssistantMessage {
            text: "root reply".to_string(),
            interrupted: false,
        });
        let run_id = Uuid::new_v4();
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id: Uuid::new_v4(),
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        state
            .subagent_conversations
            .get_mut(&run_id)
            .unwrap()
            .messages
            .push(ChatEntry::AssistantMessage {
                text: "subagent reply".to_string(),
                interrupted: false,
            });

        let projected = project_for_draw(&state);

        assert_eq!(projected.chat_entries.len(), 1);
        assert!(
            matches!(&projected.chat_entries[0], ChatEntry::AssistantMessage { text, .. } if text == "root reply")
        );
        assert!(projected.subagent_view.subagent_view_bubble.is_none());
    }

    #[test]
    fn project_for_draw_counts_active_root_subagents_but_not_finished_or_subagent_view_runs() {
        let mut state = AppState::new();
        let running_bubble_id = Uuid::new_v4();
        let queued_bubble_id = Uuid::new_v4();
        for (bubble_id, status) in [(running_bubble_id, "running"), (queued_bubble_id, "queued")] {
            state.chat_entries.push(ChatEntry::ToolBubble {
                id: bubble_id,
                name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
                state: Box::new(ToolCallState::Running {
                    arguments: serde_json::json!({}),
                    content_sections: vec![],
                    title_arguments: vec![],
                    progress_arguments: vec![(
                        "status".to_string(),
                        serde_json::Value::String(status.to_string()),
                    )],
                }),
                collapsed: true,
            });
        }
        state.chat_entries.push(ChatEntry::ToolBubble {
            id: Uuid::new_v4(),
            name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
            state: Box::new(ToolCallState::Done {
                duration_available: true,
                arguments: serde_json::json!({}),
                result_section: crate::tui_reducer_state::ResultSection::plain("finished"),
                content_sections: vec![],
                summary: vec![],
                duration: std::time::Duration::ZERO,
                title_arguments: vec![],
            }),
            collapsed: true,
        });

        let root_projection = project_for_draw(&state);
        assert_eq!(
            root_projection.active_subagent_counts,
            ActiveSubagentCounts {
                running: 1,
                queued: 1,
            }
        );

        let run_id = Uuid::new_v4();
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id: running_bubble_id,
            agent_type: "reviewer".to_string(),
            task: "inspect the change".to_string(),
            label: "Inspect change".to_string(),
        });
        state.switch_to_subagent_view(run_id);

        let subagent_projection = project_for_draw(&state);
        assert_eq!(
            subagent_projection.active_subagent_counts,
            ActiveSubagentCounts::default(),
            "the main-conversation count must not be shown in a subagent transcript"
        );
    }

    #[test]
    fn project_for_draw_selects_the_identity_of_the_visible_conversation() {
        let mut state = AppState::new();
        state.engine_display = crate::llm::engine::EngineDisplayInfo {
            config_modified: false,
            engine_name: "openrouter".to_string(),
            provider_connection: "openrouter".to_string(),
            model: "root-model".to_string(),
            reasoning_effort: None,
            compaction_engine: None,
            inherits_parent_runtime: false,
        };

        let root_projection = project_for_draw(&state);
        assert_eq!(
            root_projection.engine_display.provider_connection,
            "openrouter"
        );
        assert_eq!(root_projection.engine_display.model, "root-model");

        let run_id = Uuid::new_v4();
        let bubble_id = Uuid::new_v4();
        push_spawn_bubble(&mut state, bubble_id, "reviewer", "look into flaky test");
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        state.subagent_engine_displays.insert(
            run_id,
            crate::llm::engine::EngineDisplayInfo {
                config_modified: false,
                engine_name: "ollama/local2".to_string(),
                provider_connection: "ollama".to_string(),
                model: "subagent-model".to_string(),
                reasoning_effort: None,
                compaction_engine: None,
                inherits_parent_runtime: false,
            },
        );
        state.switch_to_subagent_view(run_id);

        let subagent_projection = project_for_draw(&state);
        assert_eq!(
            subagent_projection.engine_display.provider_connection,
            "ollama"
        );
        assert_eq!(subagent_projection.engine_display.model, "subagent-model");
    }

    #[test]
    fn inherited_subagent_projection_tracks_parent_engine_and_implicit_summarizer() {
        let run_id = Uuid::new_v4();
        let bubble_id = Uuid::new_v4();
        let mut state = AppState::new();
        state.engine_display = crate::llm::engine::EngineDisplayInfo {
            config_modified: false,
            engine_name: "engine-b".to_string(),
            provider_connection: "mock".to_string(),
            model: "model-b".to_string(),
            reasoning_effort: Some("high".to_string()),
            compaction_engine: Some(crate::llm::engine::CompactionEngineDisplayInfo {
                config_modified: false,
                engine_name: "engine-b".to_string(),
                provider_connection: "mock".to_string(),
                model: "model-b".to_string(),
                context_length: 65_536,
                follows_conversation: true,
                shares_conversation: true,
            }),
            inherits_parent_runtime: false,
        };
        push_spawn_bubble(&mut state, bubble_id, "reviewer", "inspect the change");
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "inspect the change".to_string(),
            label: "Inspect change".to_string(),
        });
        state.subagent_engine_displays.insert(
            run_id,
            crate::llm::engine::EngineDisplayInfo {
                config_modified: false,
                engine_name: "engine-a".to_string(),
                provider_connection: "mock".to_string(),
                model: "model-a".to_string(),
                reasoning_effort: None,
                compaction_engine: Some(crate::llm::engine::CompactionEngineDisplayInfo {
                    config_modified: false,
                    engine_name: "engine-a".to_string(),
                    provider_connection: "mock".to_string(),
                    model: "model-a".to_string(),
                    context_length: 131_072,
                    follows_conversation: true,
                    shares_conversation: true,
                }),
                inherits_parent_runtime: true,
            },
        );
        state.switch_to_subagent_view(run_id);

        let subagent_projection = project_for_draw(&state);
        assert_eq!(subagent_projection.engine_display.engine_name, "engine-b");
        assert_eq!(subagent_projection.engine_display.model, "model-b");
        let summarizer = subagent_projection
            .engine_display
            .compaction_engine
            .expect("implicit subagent summarizer");
        assert_eq!(summarizer.engine_name, "engine-b");
        assert_eq!(summarizer.model, "model-b");
        assert_eq!(summarizer.context_length, 65_536);
        assert!(summarizer.follows_conversation);
        assert!(summarizer.shares_conversation);
    }

    #[test]
    fn project_for_draw_sources_subagent_transcript_and_header_bubble_when_viewing_subagent() {
        let mut state = AppState::new();
        let run_id = Uuid::new_v4();
        let bubble_id = Uuid::new_v4();
        push_spawn_bubble(&mut state, bubble_id, "reviewer", "look into flaky test");
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        state
            .subagent_conversations
            .get_mut(&run_id)
            .unwrap()
            .messages
            .push(ChatEntry::AssistantMessage {
                text: "subagent reply".to_string(),
                interrupted: false,
            });
        state.switch_to_subagent_view(run_id);

        let projected = project_for_draw(&state);

        assert_eq!(projected.chat_entries.len(), 1);
        assert!(
            matches!(&projected.chat_entries[0], ChatEntry::AssistantMessage { text, .. } if text == "subagent reply")
        );
        let (header_bubble_id, header_name, _state, collapsed) = projected
            .subagent_view
            .subagent_view_bubble
            .expect("header bubble must be set while viewing the subagent");
        assert_eq!(header_bubble_id, bubble_id);
        assert_eq!(
            header_name,
            crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME
        );
        assert!(
            !collapsed,
            "must mirror the root bubble's own collapsed state"
        );
    }

    #[test]
    fn drilled_in_view_tints_chat_dividers_with_the_subagent_bubble_color() {
        // The header-to-chat and chat-to-input divider lines are tinted the
        // same pinkish/magenta as the `spawn_subagent` bubble's own border
        // while drilled into a subagent, unlike the root conversation's neutral
        // dividers — a persistent cue that survives scrolling (an indentation
        // approach was tried first but discarded as visually odd alongside
        // the bubble chrome; see docs/features.md's drill-in section).
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;
        use ratatui::Terminal;
        use ratatui_textarea::TextArea;

        fn divider_colors(state: &AppState) -> Vec<Color> {
            let mut projected = project_for_draw(state);
            let backend = TestBackend::new(60, 20);
            let mut terminal = Terminal::new(backend).expect("terminal");
            let mut textarea = TextArea::default();
            terminal
                .draw(|frame| {
                    crate::tui_widgets::draw(
                        frame,
                        &mut projected,
                        &mut textarea,
                        None,
                        None,
                        &ToolRegistry::new(),
                    );
                })
                .expect("draw");
            let buffer = terminal.backend().buffer().clone();
            let mut colors = Vec::new();
            for row in 0..20u16 {
                let mut row_is_divider = true;
                let mut row_color = None;
                for column in 0..60u16 {
                    let cell = buffer.cell((column, row)).unwrap();
                    if cell.symbol() != "─" {
                        row_is_divider = false;
                        break;
                    }
                    row_color = cell.style().fg;
                }
                if row_is_divider {
                    colors.push(row_color.expect("divider row must set an fg color"));
                }
            }
            colors
        }

        let root_state = AppState::new();
        assert_eq!(
            divider_colors(&root_state),
            vec![Color::White],
            "root view has a single, neutral chat/input divider"
        );

        let mut subagent_state = AppState::new();
        let run_id = Uuid::new_v4();
        let bubble_id = Uuid::new_v4();
        push_spawn_bubble(
            &mut subagent_state,
            bubble_id,
            "reviewer",
            "look into flaky test",
        );
        subagent_state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        subagent_state.switch_to_subagent_view(run_id);

        let subagent_colors = divider_colors(&subagent_state);
        assert_eq!(
            subagent_colors.len(),
            2,
            "subagent view has both a header-to-chat and a chat-to-input divider: {subagent_colors:?}"
        );
        assert!(
            subagent_colors.iter().all(|color| *color == Color::Magenta),
            "both dividers must be tinted like the subagent bubble border while drilled in: {subagent_colors:?}"
        );
    }

    #[test]
    fn drilled_in_view_tints_the_chat_scrollbar_with_the_subagent_bubble_color() {
        // The conversation scrollbar (track/thumb/arrows) picks up the same
        // pinkish/magenta tint as the chat dividers while drilled into a
        // subagent, instead of the root conversation's neutral scrollbar color.
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;
        use ratatui::Terminal;
        use ratatui_textarea::TextArea;

        fn scrollbar_colors(state: &AppState) -> Vec<Color> {
            let mut projected = project_for_draw(state);
            let backend = TestBackend::new(60, 20);
            let mut terminal = Terminal::new(backend).expect("terminal");
            let mut textarea = TextArea::default();
            terminal
                .draw(|frame| {
                    crate::tui_widgets::draw(
                        frame,
                        &mut projected,
                        &mut textarea,
                        None,
                        None,
                        &ToolRegistry::new(),
                    );
                })
                .expect("draw");
            let buffer = terminal.backend().buffer().clone();
            let mut colors = Vec::new();
            for row in 0..20u16 {
                for column in 0..60u16 {
                    let cell = buffer.cell((column, row)).unwrap();
                    if matches!(cell.symbol(), "┃" | "│" | "↑" | "↓") {
                        if let Some(color) = cell.style().fg {
                            colors.push(color);
                        }
                    }
                }
            }
            colors
        }

        // Enough messages to overflow a 20-row terminal and force the
        // scrollbar to actually render.
        let mut root_state = AppState::new();
        for index in 0..30 {
            root_state.chat_entries.push(ChatEntry::AssistantMessage {
                text: format!("root reply {index}"),
                interrupted: false,
            });
        }
        let root_colors = scrollbar_colors(&root_state);
        assert!(
            !root_colors.is_empty(),
            "root scrollbar must render once content overflows the viewport"
        );
        assert!(
            root_colors.iter().all(|color| *color == Color::White),
            "root scrollbar must stay the neutral color: {root_colors:?}"
        );

        let mut subagent_state = AppState::new();
        let run_id = Uuid::new_v4();
        let bubble_id = Uuid::new_v4();
        push_spawn_bubble(
            &mut subagent_state,
            bubble_id,
            "reviewer",
            "look into flaky test",
        );
        subagent_state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        let conversation = subagent_state
            .subagent_conversations
            .get_mut(&run_id)
            .unwrap();
        for index in 0..30 {
            conversation.messages.push(ChatEntry::AssistantMessage {
                text: format!("subagent reply {index}"),
                interrupted: false,
            });
        }
        subagent_state.switch_to_subagent_view(run_id);

        let subagent_colors = scrollbar_colors(&subagent_state);
        assert!(
            !subagent_colors.is_empty(),
            "subagent scrollbar must render once content overflows the viewport"
        );
        assert!(
            subagent_colors.iter().all(|color| *color == Color::Magenta),
            "subagent scrollbar must be tinted like the subagent bubble border while drilled in: {subagent_colors:?}"
        );
    }

    #[test]
    fn project_for_draw_flags_pending_approval_belonging_to_a_subagent() {
        let mut state = AppState::new();
        let tool_id = Uuid::new_v4();
        let run_id = Uuid::new_v4();
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id: Uuid::new_v4(),
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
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

        let projected = project_for_draw(&state);

        assert!(projected.pending_approval_is_subagent);
    }

    #[test]
    fn project_for_draw_keeps_a_pending_approval_while_the_agents_popup_is_open() {
        let mut state = AppState::new();
        let tool_id = Uuid::new_v4();
        state.chat_entries.push(ChatEntry::ToolBubble {
            id: tool_id,
            name: "bash".to_string(),
            state: Box::new(ToolCallState::Pending {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
            }),
            collapsed: true,
        });
        state.pending_approval_order.push(tool_id);
        state.focus = Focus::AgentsPopup;

        let projected = project_for_draw(&state);

        assert_eq!(
            projected.pending_approval.map(|(id, name, _)| (id, name)),
            Some((tool_id, "bash".to_string()))
        );

        state.pending_approval_order.clear();
        assert!(project_for_draw(&state).pending_approval.is_none());
    }

    #[test]
    fn project_for_draw_does_not_flag_a_root_pending_approval_as_a_subagent_approval() {
        let mut state = AppState::new();
        let tool_id = Uuid::new_v4();
        state.chat_entries.push(ChatEntry::ToolBubble {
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

        let projected = project_for_draw(&state);

        assert!(!projected.pending_approval_is_subagent);
    }

    #[test]
    fn project_for_draw_reports_streaming_agent_mode_while_viewing_an_actively_running_subagent() {
        // Regression test: while a `spawn_subagent` bubble is `Running` in
        // the root transcript, the root's own `agent_mode()` maps to
        // `ToolRunning` (its `TuiMode` is `Idle`/`Streaming` but a root
        // `ToolBubble` is `Running`). Before this fix, `project_for_draw`
        // used that *root* `agent_mode()` unconditionally, so a drilled-into
        // subagent's own in-flight thinking/response text never rendered as a
        // streaming bubble (`tui_widgets::draw` only shows it when
        // `agent_mode == AgentMode::Streaming`) — it only appeared once
        // flushed into a committed `ChatEntry`, i.e. no visible
        // in-progress-thinking bubble for subagents (see
        // docs/known-test-issues.md).
        let mut state = AppState::new();
        let run_id = Uuid::new_v4();
        let bubble_id = Uuid::new_v4();
        push_spawn_bubble(&mut state, bubble_id, "reviewer", "look into flaky test");
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        state.switch_to_subagent_view(run_id);
        state
            .subagent_conversations
            .get_mut(&run_id)
            .unwrap()
            .turn_buffer
            .partial_thinking_text = "pondering...".to_string();

        // Sanity check on the premise: the root's own agent_mode is
        // `ToolRunning`, not `Streaming`, because of the still-running
        // `spawn_subagent` bubble.
        assert_eq!(state.agent_mode(), crate::agent::AgentMode::ToolRunning);

        let projected = project_for_draw(&state);

        assert_eq!(projected.agent_mode, crate::agent::AgentMode::Streaming);
        assert_eq!(projected.partial_thinking_text, "pondering...");
    }

    #[test]
    fn project_for_draw_reports_idle_agent_mode_while_viewing_a_finished_subagent() {
        let mut state = AppState::new();
        let run_id = Uuid::new_v4();
        let bubble_id = Uuid::new_v4();
        push_spawn_bubble(&mut state, bubble_id, "reviewer", "look into flaky test");
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        state.switch_to_subagent_view(run_id);
        // The subagent finished: `running_subagent` is cleared (mirrors
        // `SubagentDone` handling), but the transcript/view stays around.
        state.running_subagents.clear();

        let projected = project_for_draw(&state);

        assert_eq!(projected.agent_mode, crate::agent::AgentMode::Idle);
    }

    #[test]
    fn footer_reports_parent_activity_when_viewing_finished_subagent_with_running_sibling() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        use ratatui_textarea::TextArea;

        let mut state = AppState::new();
        let finished_run_id = Uuid::new_v4();
        let finished_bubble_id = Uuid::new_v4();
        state.chat_entries.push(ChatEntry::ToolBubble {
            id: finished_bubble_id,
            name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
            state: Box::new(ToolCallState::Done {
                duration_available: true,
                arguments: serde_json::json!({}),
                result_section: crate::tui_reducer_state::ResultSection::plain("finished"),
                content_sections: vec![],
                summary: vec![],
                duration: std::time::Duration::ZERO,
                title_arguments: vec![],
            }),
            collapsed: false,
        });
        state.start_subagent_run(SubagentRunInfo {
            run_id: finished_run_id,
            bubble_id: finished_bubble_id,
            agent_type: "reviewer".to_string(),
            task: "finished task".to_string(),
            label: "Finished task".to_string(),
        });

        let running_run_id = Uuid::new_v4();
        let running_bubble_id = Uuid::new_v4();
        push_spawn_bubble(&mut state, running_bubble_id, "reviewer", "running task");
        state.start_subagent_run(SubagentRunInfo {
            run_id: running_run_id,
            bubble_id: running_bubble_id,
            agent_type: "reviewer".to_string(),
            task: "running task".to_string(),
            label: "Running task".to_string(),
        });
        // The first subagent finished (`SubagentDone`); only the sibling is still running.
        state.running_subagents.remove(&finished_run_id);
        state.switch_to_subagent_view(finished_run_id);

        assert_eq!(state.agent_mode(), crate::agent::AgentMode::ToolRunning);
        let mut projected = project_for_draw(&state);
        assert_eq!(projected.agent_mode, crate::agent::AgentMode::Idle);

        let backend = TestBackend::new(60, 20);
        let mut terminal = Terminal::new(backend).expect("terminal");
        let mut textarea = TextArea::default();
        terminal
            .draw(|frame| {
                crate::tui_widgets::draw(
                    frame,
                    &mut projected,
                    &mut textarea,
                    None,
                    None,
                    &ToolRegistry::new(),
                );
            })
            .expect("draw");

        let buffer = terminal.backend().buffer().clone();
        let rendered: String = (0..20u16)
            .flat_map(|row| (0..60u16).map(move |column| (column, row)))
            .map(|(column, row)| buffer.cell((column, row)).unwrap().symbol().to_string())
            .collect();
        assert!(
            rendered.contains("Subagent done, parent working"),
            "footer must report the running sibling parent instead of Idle: {rendered:?}"
        );
    }

    #[test]
    fn sync_from_draw_resolves_pending_scroll_to_bubble_to_its_current_row() {
        // Regression test: Esc (empty draft) must land on the drilled-in-from bubble's
        // *current* row, not a raw offset saved before the root
        // conversation grew while the subagent view was open.
        let mut state = AppState::new();
        let bubble_id = Uuid::new_v4();
        state.pending_scroll_to_bubble = Some(bubble_id);
        state.conversation.scroll_offset = 3; // stale fallback, must be overridden below
        state.conversation.scroll_locked = true;

        let mut rendered = TuiState::new();
        rendered.conversation.bubble_title_rows = vec![(0, 4, Uuid::new_v4()), (5, 9, bubble_id)];
        rendered.conversation.scroll_offset = 3;
        rendered.conversation.scroll_locked = true;

        sync_from_draw(&mut state, rendered, None);

        assert_eq!(state.conversation.scroll_offset, 5);
        assert!(!state.conversation.scroll_locked);
        assert!(state.pending_scroll_to_bubble.is_none());
    }

    #[test]
    fn sync_from_draw_leaves_fallback_scroll_when_pending_bubble_is_no_longer_present() {
        // E.g. the drilled-into bubble scrolled out of `chat_entries`
        // entirely (should not happen in practice, but must degrade
        // gracefully rather than panic or silently jump elsewhere).
        let mut state = AppState::new();
        state.pending_scroll_to_bubble = Some(Uuid::new_v4());
        state.conversation.scroll_offset = 7;
        state.conversation.scroll_locked = false;

        let mut rendered = TuiState::new();
        rendered.conversation.bubble_title_rows = vec![(0, 4, Uuid::new_v4())];
        rendered.conversation.scroll_offset = 7;
        rendered.conversation.scroll_locked = false;

        sync_from_draw(&mut state, rendered, None);

        assert_eq!(state.conversation.scroll_offset, 7);
        assert!(!state.conversation.scroll_locked);
        assert!(state.pending_scroll_to_bubble.is_none());
    }

    /// Render one frame of `state` through `registry` into a `TestBackend`
    /// buffer and return its plain text, so a test can assert what a bubble's
    /// title line reads.
    fn rendered_chat_text(state: &AppState, registry: &ToolRegistry) -> String {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        use ratatui_textarea::TextArea;

        const COLUMNS: u16 = 100;
        const ROWS: u16 = 24;

        let mut projected = project_for_draw(state);
        let mut terminal = Terminal::new(TestBackend::new(COLUMNS, ROWS)).expect("terminal");
        let mut textarea = TextArea::default();
        terminal
            .draw(|frame| {
                crate::tui_widgets::draw(
                    frame,
                    &mut projected,
                    &mut textarea,
                    None,
                    None,
                    registry,
                );
            })
            .expect("draw");
        let buffer = terminal.backend().buffer().clone();
        let mut rendered = String::new();
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                rendered.push_str(buffer.cell((column, row)).expect("cell").symbol());
            }
            rendered.push('\n');
        }
        rendered
    }

    /// The registry `default_registry` builds from a brave-configured profile
    /// — the same `[web_search]` section the CLI hands its display registry.
    fn brave_web_search_registry() -> ToolRegistry {
        crate::agent::tools::default_registry(
            std::sync::Arc::new(std::sync::RwLock::new(crate::sandbox::Sandbox::new())),
            crate::agent::tools::ToolRegistryConfig {
                web_search: crate::config::WebSearchConfig {
                    backend: "brave".to_string(),
                    backends: crate::config::WebSearchBackendsConfig {
                        searxng: None,
                        brave: Some(crate::config::BraveBackendConfig {
                            api_key: Some("test-subscription-token".to_string()),
                        }),
                    },
                    ..crate::config::WebSearchConfig::default()
                },
                ..crate::agent::tools::ToolRegistryConfig::default()
            },
        )
        .expect("valid sandbox fixture")
    }

    fn push_web_search_bubble(state: &mut AppState) {
        state.chat_entries.push(ChatEntry::ToolBubble {
            id: Uuid::new_v4(),
            name: crate::agent::tools::web_search::WebSearchTool::NAME.to_string(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({ "terms": "agent-harnesses" }),
                content_sections: vec![],
                title_arguments: vec![("terms".to_string(), serde_json::json!("agent-harnesses"))],
                progress_arguments: vec![],
            }),
            collapsed: false,
        });
    }

    #[test]
    fn tool_bubble_title_asks_the_tool_for_its_label_at_render_time() {
        let mut state = AppState::new();
        push_web_search_bubble(&mut state);

        let with_backend = rendered_chat_text(&state, &brave_web_search_registry());
        assert!(
            with_backend.contains("Web Search (Brave)"),
            "the bubble title must name the backend the registry's tool reports: {with_backend:?}"
        );

        // A registry without that tool (e.g. a directly-constructed one)
        // falls back to the title-cased name instead of inventing a backend.
        let without_backend = rendered_chat_text(&state, &ToolRegistry::new());
        assert!(
            without_backend.contains("Web Search"),
            "the fallback still titles the bubble: {without_backend:?}"
        );
        assert!(
            !without_backend.contains("Brave"),
            "the fallback must not claim a backend: {without_backend:?}"
        );
    }

    fn running_bash_state(id: Uuid) -> AppState {
        let mut state = AppState::new();
        state.chat_entries.push(ChatEntry::ToolBubble {
            id,
            name: crate::agent::tools::bash::BashTool::NAME.to_string(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({"command": "sleep 10"}),
                content_sections: vec![],
                title_arguments: vec![("command".to_string(), serde_json::json!("sleep 10"))],
                progress_arguments: vec![],
            }),
            collapsed: true,
        });
        state
    }

    fn abort_registry() -> ToolRegistry {
        let mut registry = ToolRegistry::new();
        registry.register(std::sync::Arc::new(
            crate::agent::tools::bash::BashTool::default(),
        ));
        registry
    }

    #[test]
    fn cached_render_records_exact_abort_hit_rect_and_paint_time_hover() {
        let id = Uuid::new_v4();
        let mut state = running_bash_state(id);
        let registry = abort_registry();
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).expect("terminal");
        let mut textarea = ratatui_textarea::TextArea::default();
        terminal
            .draw(|frame| render(frame, &mut state, &mut textarea, None, None, &registry))
            .expect("draw");
        let [(area, hit_id)] = state.layout.abort_buttons.as_slice() else {
            panic!("one exact abort hit area: {:?}", state.layout.abort_buttons);
        };
        let (area, hit_id) = (*area, *hit_id);
        assert_eq!(hit_id, id);
        assert!(area.width > 0 && area.height == 1);
        let buffer = terminal.backend().buffer();
        let idle_style = buffer[(area.x, area.y)].style();

        terminal
            .draw(|frame| {
                render(
                    frame,
                    &mut state,
                    &mut textarea,
                    None,
                    Some((area.x, area.y)),
                    &registry,
                );
            })
            .expect("hover draw");
        assert_eq!(state.layout.abort_buttons, vec![(area, id)]);
        let hovered_style = terminal.backend().buffer()[(area.x, area.y)].style();
        assert_ne!(idle_style.bg, hovered_style.bg);
        assert_eq!(
            hovered_style.bg,
            Some(crate::theme::deny_hover_background_color())
        );
        assert_eq!(hovered_style.fg, Some(crate::theme::button_text_color()));
    }

    #[test]
    fn abort_prompt_reserves_space_and_keeps_cancelled_command_visible() {
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let mut state = running_bash_state(first);
        state.chat_entries.push(ChatEntry::ToolBubble {
            id: second,
            name: crate::agent::tools::bash::BashTool::NAME.to_string(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
                progress_arguments: vec![],
            }),
            collapsed: true,
        });
        let registry = abort_registry();
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).expect("terminal");
        let mut textarea = ratatui_textarea::TextArea::default();
        terminal
            .draw(|frame| render(frame, &mut state, &mut textarea, None, None, &registry))
            .expect("draw");
        let chat_area_without_prompt = state.layout.chat_area.rect;

        assert!(state.open_abort_confirm(first, "draft".to_string()));
        terminal
            .draw(|frame| render(frame, &mut state, &mut textarea, None, None, &registry))
            .expect("draw with abort prompt");
        assert_eq!(
            state
                .layout
                .abort_buttons
                .iter()
                .map(|(_, id)| *id)
                .collect::<Vec<_>>(),
            vec![first]
        );
        let prompt = state.layout.abort_confirm.rect;
        assert!(!prompt.is_empty());
        assert_eq!(
            state.layout.chat_area.rect.height + 2,
            chat_area_without_prompt.height,
            "the prompt must reserve lower-region rows instead of covering chat"
        );
        assert_eq!(prompt.y, state.layout.chat_area.rect.bottom() + 1);
        assert_eq!(state.layout.input_area.rect.y, prompt.bottom());
        let text = (0..24)
            .map(|row| {
                (0..80)
                    .map(|column| terminal.backend().buffer()[(column, row)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains("sleep 10"),
            "the cancelled command stays visible: {text}"
        );
        assert!(text.contains(" Abort bash "), "{text}");
        assert!(text.contains("[ ✗ Abort ]"), "{text}");
        assert!(text.contains("[ ← Back ]"), "{text}");
    }

    #[test]
    fn drill_in_header_keeps_the_subagent_title_despite_the_registries_label() {
        let mut state = AppState::new();
        let bubble_id = Uuid::new_v4();
        push_spawn_bubble(&mut state, bubble_id, "reviewer", "look into flaky test");
        let run_id = Uuid::new_v4();
        state.start_subagent_run(SubagentRunInfo {
            run_id,
            bubble_id,
            agent_type: "reviewer".to_string(),
            task: "look into flaky test".to_string(),
            label: "Investigate flaky test".to_string(),
        });
        state.switch_to_subagent_view(run_id);
        let mut registry = crate::agent::tools::default_registry(
            std::sync::Arc::new(std::sync::RwLock::new(crate::sandbox::Sandbox::new())),
            crate::agent::tools::ToolRegistryConfig::default(),
        )
        .expect("valid sandbox fixture");
        registry.register(std::sync::Arc::new(
            crate::agent::tools::spawn_subagent::SpawnSubagentTool::new(false),
        ));

        let rendered = rendered_chat_text(&state, &registry);

        assert!(
            rendered.contains("Subagent (reviewer)"),
            "the header keeps its short title and still shows the subtype: {rendered:?}"
        );
        assert!(
            !rendered.contains("agent_type"),
            "the subtype is part of the title, not a prop: {rendered:?}"
        );
        assert!(
            !rendered.contains("Spawn Subagent"),
            "the header's shortened title must win over the tool's own label: {rendered:?}"
        );
    }
}
