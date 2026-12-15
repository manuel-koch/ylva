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

//! Board popup (`/board`): a read-only snapshot of the shared board and its
//! scroll position.

use super::{AppState, ChatSelection, Focus};
use crate::agent::blackboard::BoardSnapshot;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardPopupState {
    pub snapshot: Option<BoardSnapshot>,
    pub scroll_offset: usize,
    /// Plain text of every content line as last drawn; selection coordinates
    /// index into it.
    pub rendered_lines: Vec<String>,
    pub selection: Option<ChatSelection>,
    pub drag_active: bool,
}

impl AppState {
    /// Opens the popup on the current board contents; a missing board shows
    /// the empty state.
    pub fn open_board_popup(&mut self) {
        self.focus = Focus::BoardPopup;
        self.clear_help_selection();
        self.board_popup = BoardPopupState {
            snapshot: Some(
                self.board
                    .as_ref()
                    .map(|board| board.display_snapshot())
                    .unwrap_or_default(),
            ),
            ..Default::default()
        };
    }

    /// Closes the popup, resuming an outstanding approval like the help popup.
    pub fn close_board_popup(&mut self) {
        self.restore_focus_after_help();
        self.board_popup = BoardPopupState::default();
    }

    /// Scrolls the popup by `rows` (negative = up); the renderer clamps the
    /// offset to the content.
    pub fn board_popup_scroll(&mut self, rows: isize) {
        self.board_popup.scroll_offset = self.board_popup.scroll_offset.saturating_add_signed(rows);
    }

    /// Content position (absolute line, column) under a screen cell, or `None`
    /// outside the text area.
    pub fn board_popup_content_position(&self, column: u16, row: u16) -> Option<(usize, usize)> {
        let content_area = self.layout.board_popup.content_area;
        if !content_area.contains((column, row).into()) {
            return None;
        }
        Some((
            self.board_popup.scroll_offset + row.saturating_sub(content_area.y) as usize,
            column.saturating_sub(content_area.x) as usize,
        ))
    }

    /// Like [`Self::board_popup_content_position`], clamped into the text area
    /// so a drag may leave it.
    pub fn board_popup_drag_position(&self, column: u16, row: u16) -> Option<(usize, usize)> {
        let content_area = self.layout.board_popup.content_area;
        if content_area.width == 0 || content_area.height == 0 {
            return None;
        }
        let clamped_column = column.clamp(
            content_area.x,
            content_area.x + content_area.width.saturating_sub(1),
        );
        let clamped_row = row.clamp(
            content_area.y,
            content_area.y + content_area.height.saturating_sub(1),
        );
        Some((
            self.board_popup.scroll_offset + (clamped_row - content_area.y) as usize,
            (clamped_column - content_area.x) as usize,
        ))
    }

    /// The text covered by the current board-popup selection.
    pub fn extract_board_selection_text(&self) -> Option<String> {
        super::selection::extract_selection_text(
            self.board_popup.selection.as_ref(),
            &self.board_popup.rendered_lines,
            &[],
        )
    }
}
