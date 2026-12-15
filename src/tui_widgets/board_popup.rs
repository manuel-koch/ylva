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

//! Board popup rendering (`/board`): every entry of the shared board with its
//! status, claimant, author, revision and timestamp, the text rendered as
//! markdown.

use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::agent::blackboard::{
    author_label, BoardAuthor, BoardSnapshot, BoardStatus, MAX_ENTRY_COUNT, MAX_TOTAL_BYTES,
};
use crate::theme::{
    chat_scrollbar_color, chat_selection_bg, content_color, muted_text_color, popup_border_color,
    popup_heading_color,
};
use crate::tui_render_state::TuiState;

use super::chat::{apply_selection_highlight_to_line, render_chat_scrollbar};

/// Rows the one-cell padding adds above and below the text.
const PADDING_ROWS: usize = 2;
/// Columns the one-cell padding and the scrollbar gutter take from the text.
const PADDING_COLUMNS: u16 = 2;

fn status_label(status: BoardStatus, claimant: Option<BoardAuthor>) -> String {
    match claimant {
        Some(claimant) => format!("{} ({})", status.as_str(), author_label(claimant)),
        None => status.as_str().to_string(),
    }
}

/// The popup body: a header line, then one block per entry.
pub(super) fn board_lines(snapshot: &BoardSnapshot, width: usize) -> Vec<Line<'static>> {
    let mut lines = vec![Line::styled(
        format!(
            "Revision {} · {}/{} entries · {}/{} bytes",
            snapshot.revision,
            snapshot.entries.len(),
            MAX_ENTRY_COUNT,
            snapshot.total_bytes,
            MAX_TOTAL_BYTES
        ),
        Style::default().fg(muted_text_color()),
    )];
    if snapshot.entries.is_empty() {
        lines.push(Line::default());
        lines.push(Line::styled(
            "The board is empty.",
            Style::default().fg(content_color()),
        ));
        return lines;
    }
    let mut entries: Vec<_> = snapshot.entries.iter().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.revision));
    for entry in entries {
        lines.push(Line::default());
        lines.push(Line::from(vec![
            Span::styled(
                entry.key.to_string(),
                Style::default()
                    .fg(popup_heading_color())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {}", status_label(entry.status, entry.claimant)),
                Style::default().fg(content_color()),
            ),
        ]));
        lines.push(Line::styled(
            format!(
                "{} · r{} · {}",
                author_label(entry.author),
                entry.revision,
                entry.updated_at
            ),
            Style::default().fg(muted_text_color()),
        ));
        lines.extend(crate::markdown::render_markdown(&entry.text, width));
    }
    lines
}

/// Draw the board popup with the same rect as the agents popup: above the
/// input box, as tall as its text needs up to the shared cap.
pub(super) fn draw_board_popup(frame: &mut Frame, state: &mut TuiState, input_area: Rect) {
    let Some(snapshot) = state.board_popup.snapshot.as_ref() else {
        return;
    };
    let text_width = usize::from(input_area.width.saturating_sub(2 + PADDING_COLUMNS));
    let wanted_rows = board_lines(snapshot, text_width).len() + PADDING_ROWS;
    let Some(popup) = super::floating_panel_rect(input_area, wanted_rows) else {
        state.board_popup.popup_rect = Rect::default();
        state.board_popup.content_area = Rect::default();
        state.board_popup.visible_rows = 0;
        return;
    };
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(popup_border_color()))
        .title(" Board ")
        .title_alignment(Alignment::Left)
        .padding(Padding::uniform(1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let visible_rows = inner.height as usize;
    let full_lines = board_lines(snapshot, inner.width as usize);
    let overflows = full_lines.len() > visible_rows;
    let content_width = inner.width.saturating_sub(2 * u16::from(overflows));
    let lines = if overflows {
        board_lines(snapshot, content_width as usize)
    } else {
        full_lines
    };
    let line_count = lines.len();
    let mut lines = lines;
    let rendered_lines: Vec<String> = lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    if let Some(selection) = state.board_popup.selection.filter(|s| !s.is_empty()) {
        let (start_line, start_column, end_line, end_column) = selection.normalized();
        for (line_index, line) in lines.iter_mut().enumerate() {
            if line_index < start_line || line_index > end_line {
                continue;
            }
            let column_start = if line_index == start_line {
                start_column
            } else {
                0
            };
            let column_end = if line_index == end_line {
                end_column
            } else {
                usize::MAX
            };
            apply_selection_highlight_to_line(line, column_start, column_end, chat_selection_bg());
        }
    }
    let scroll_offset = state
        .board_popup
        .scroll_offset
        .min(line_count.saturating_sub(visible_rows));
    let visible: Vec<Line> = lines
        .into_iter()
        .skip(scroll_offset)
        .take(visible_rows)
        .collect();
    frame.render_widget(
        Paragraph::new(visible),
        Rect::new(inner.x, inner.y, content_width, inner.height),
    );
    if overflows {
        render_chat_scrollbar(
            frame,
            Rect::new(inner.x + content_width + 1, inner.y, 1, inner.height),
            scroll_offset,
            line_count - visible_rows,
            line_count,
            visible_rows,
            chat_scrollbar_color(),
        );
    }
    state.board_popup.content_area = Rect::new(inner.x, inner.y, content_width, inner.height);
    state.board_popup.rendered_lines = rendered_lines;
    state.board_popup.scroll_offset = scroll_offset;
    state.board_popup.popup_rect = popup;
    state.board_popup.visible_rows = visible_rows;
}

#[cfg(test)]
mod tests;
