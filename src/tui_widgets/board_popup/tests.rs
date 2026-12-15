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
use crate::agent::blackboard::{BoardEntry, BoardKey};
use uuid::Uuid;

fn entry(key: &str, text: &str, status: BoardStatus, claimant: Option<BoardAuthor>) -> BoardEntry {
    BoardEntry {
        key: BoardKey::parse(key).unwrap(),
        text: text.to_string(),
        author: BoardAuthor::Root,
        revision: 3,
        updated_at: "2026-01-01T00:00:00.000Z".to_string(),
        status,
        claimant,
    }
}

fn plain(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

#[test]
fn an_empty_board_shows_the_header_and_an_empty_state() {
    let lines = plain(&board_lines(&BoardSnapshot::default(), 60));
    assert_eq!(lines[0], "Revision 0 · 0/64 entries · 0/131072 bytes");
    assert!(lines.iter().any(|line| line == "The board is empty."));
}

#[test]
fn each_entry_shows_key_status_claimant_author_revision_and_markdown_text() {
    let claimant = Uuid::new_v4();
    let snapshot = BoardSnapshot {
        revision: 4,
        total_bytes: 12,
        entries: vec![
            entry("plan", "**bold** words", BoardStatus::Open, None),
            entry(
                "task",
                "doing",
                BoardStatus::InProgress,
                Some(BoardAuthor::Run(claimant)),
            ),
        ],
    };
    let lines = plain(&board_lines(&snapshot, 60));
    assert!(lines.contains(&"plan · open".to_string()));
    assert!(lines.contains(&format!(
        "task · in_progress ({})",
        author_label(BoardAuthor::Run(claimant))
    )));
    assert!(lines.contains(&"root · r3 · 2026-01-01T00:00:00.000Z".to_string()));
    assert!(
        lines.contains(&"bold words".to_string()),
        "markdown markers are rendered, not shown: {lines:?}"
    );
}

#[test]
fn entries_are_listed_most_recently_updated_first() {
    let mut older = entry("older", "a", BoardStatus::Open, None);
    older.revision = 2;
    let mut newest = entry("newest", "b", BoardStatus::Open, None);
    newest.revision = 9;
    let mut middle = entry("middle", "c", BoardStatus::Open, None);
    middle.revision = 5;
    let snapshot = BoardSnapshot {
        revision: 9,
        total_bytes: 3,
        entries: vec![middle, older, newest],
    };
    let lines = plain(&board_lines(&snapshot, 60));
    let position = |key: &str| lines.iter().position(|line| line.starts_with(key)).unwrap();
    assert!(position("newest") < position("middle"));
    assert!(position("middle") < position("older"));
}

#[test]
fn the_popup_records_its_text_and_highlights_the_selection() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut state = TuiState::new();
    state.board_popup.snapshot = Some(BoardSnapshot {
        revision: 1,
        total_bytes: 5,
        entries: vec![entry("plan", "hello world", BoardStatus::Open, None)],
    });
    // The text line "hello world" follows the header, a blank line, the
    // key line and the author line.
    state.board_popup.selection = Some(crate::tui_reducer_state::ChatSelection {
        anchor_line: 4,
        anchor_col: 0,
        cursor_line: 4,
        cursor_col: 5,
    });
    let input_area = Rect::new(2, 20, 76, 4);
    let mut terminal = Terminal::new(TestBackend::new(80, 30)).expect("terminal");
    terminal
        .draw(|frame| draw_board_popup(frame, &mut state, input_area))
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();

    assert_eq!(state.board_popup.rendered_lines[4], "hello world");
    let area = state.board_popup.content_area;
    assert!(area.width > 0 && area.height > 0);
    // Same rect as the agents popup: input edge and width, bottom edge directly above the input.
    let popup = state.board_popup.popup_rect;
    assert_eq!((popup.x, popup.width), (input_area.x, input_area.width));
    assert_eq!(popup.y + popup.height, input_area.y);
    assert_eq!(
        Some(popup),
        crate::tui_widgets::floating_panel_rect(input_area, 5 + 2)
    );
    let selected = buffer[(area.x, area.y + 4)].bg;
    let unselected = buffer[(area.x + 8, area.y + 4)].bg;
    assert_eq!(selected, crate::theme::chat_selection_bg());
    assert_ne!(unselected, selected);
}

#[test]
fn a_long_board_is_capped_like_the_agents_popup_and_scrolls() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut state = TuiState::new();
    state.board_popup.snapshot = Some(BoardSnapshot {
        revision: 1,
        total_bytes: 0,
        entries: (0..30)
            .map(|index| entry(&format!("key{index}"), "text", BoardStatus::Open, None))
            .collect(),
    });
    let input_area = Rect::new(0, 24, 80, 4);
    let mut terminal = Terminal::new(TestBackend::new(80, 30)).expect("terminal");
    terminal
        .draw(|frame| draw_board_popup(frame, &mut state, input_area))
        .expect("draw");
    let popup = state.board_popup.popup_rect;
    let capped = crate::tui_widgets::maximum_panel_content_height(input_area) + 2;
    assert_eq!(popup.height, capped);
    assert_eq!(popup.y + popup.height, input_area.y);
    assert!(state.board_popup.visible_rows < 30 * 4);
    assert_eq!(
        state.board_popup.content_area.width,
        input_area.width - 2 - 2 - 2,
        "border, padding and scrollbar gutter"
    );
}
