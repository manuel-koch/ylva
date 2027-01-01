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

#[test]
fn user_bubble_displays_tabs_in_pasted_fenced_code() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut state = TuiState::new();
    state.chat_entries.push(ChatEntry::UserMessage {
        text:
            "```text\n$ print-report\nid\t7\tmonthly-inventory-report-with-a-long-filename.txt\n```"
                .to_owned(),
        state: UserMessageState::Sent,
    });
    let mut terminal = Terminal::new(TestBackend::new(36, 10)).expect("terminal");
    terminal
        .draw(|frame| draw_chat(frame, frame.area(), &mut state, &ToolRegistry::new()))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let row = |y| -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect()
    };
    let first = row(3);
    assert!(first.starts_with("▌  2 │ id  7   monthly"), "{first:?}");
    let continuation = row(4);
    assert!(continuation.starts_with("▌      "), "{continuation:?}");
    assert!(state.conversation.chat_rendered_lines[3].starts_with("2 │ id  7   monthly"));
}

#[test]
fn scrollbar_thumb_sits_at_bottom_at_max_offset() {
    let total = 30usize;
    let visible = 10usize;
    let track_height = visible;
    let max_offset = total - visible;
    let (thumb_top, thumb_size) =
        compute_scrollbar_thumb(track_height, total, visible, max_offset, max_offset);
    assert_eq!(
        thumb_top + thumb_size,
        track_height,
        "thumb bottom must reach the last track row at max offset"
    );
}

#[test]
fn scrollbar_thumb_sits_at_top_at_zero_offset() {
    let total = 30usize;
    let visible = 10usize;
    let track_height = visible;
    let max_offset = total - visible;
    let (thumb_top, _thumb_size) =
        compute_scrollbar_thumb(track_height, total, visible, 0, max_offset);
    assert_eq!(thumb_top, 0, "thumb must start at row 0 at zero offset");
}

#[test]
fn scrollbar_thumb_never_overflows_track() {
    let total = 30usize;
    let visible = 10usize;
    let track_height = visible;
    let max_offset = total - visible;
    for offset in 0..=max_offset {
        let (thumb_top, thumb_size) =
            compute_scrollbar_thumb(track_height, total, visible, offset, max_offset);
        assert!(
            thumb_top + thumb_size <= track_height,
            "thumb overflows at offset {offset}: top={thumb_top} size={thumb_size}"
        );
    }
}

#[test]
fn scrollbar_keeps_arrows_at_two_rows() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut terminal = Terminal::new(TestBackend::new(1, 2)).expect("terminal");
    terminal
        .draw(|frame| {
            render_chat_scrollbar(frame, frame.area(), 0, 10, 12, 2, Color::Gray);
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer[(0, 0)].symbol(), "↑");
    assert_eq!(buffer[(0, 1)].symbol(), "↓");
}

#[test]
fn pending_model_notice_renders_before_queued_steer() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut state = TuiState::new();
    state.queued_steer_texts = vec!["queued message".to_string()];
    state.pending_model_notices = vec!["model changed notice".to_string()];
    let mut terminal = Terminal::new(TestBackend::new(60, 20)).expect("terminal");
    terminal
        .draw(|frame| draw_chat(frame, frame.area(), &mut state, &ToolRegistry::new()))
        .expect("draw");
    let lines = &state.conversation.chat_rendered_lines;
    let position = |needle: &str| lines.iter().position(|line| line.contains(needle));
    let notice_row = position("model changed notice").expect("notice rendered");
    let steer_row = position("queued message").expect("steer rendered");
    assert!(notice_row < steer_row, "{lines:?}");
}

#[test]
fn agent_message_bubble_shows_direction_and_wrapped_text() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut state = TuiState::new();
    state.chat_entries.push(ChatEntry::AgentMessage {
        from: "subagent".to_string(),
        subject: "Count docs (1234abcd)".to_string(),
        text: "please also check the **configuration** file before continuing".to_string(),
        id: uuid::Uuid::new_v4(),
        collapsed: false,
    });
    let mut terminal = Terminal::new(TestBackend::new(30, 20)).expect("terminal");
    terminal
        .draw(|frame| draw_chat(frame, frame.area(), &mut state, &ToolRegistry::new()))
        .expect("draw");
    let lines = &state.conversation.chat_rendered_lines;
    let has = |needle: &str| lines.iter().any(|line| line.contains(needle));
    assert!(
        has("Message from subagent: Count docs (1234abcd)"),
        "{lines:?}"
    );
    assert!(has("configuration file"), "{lines:?}");
}

#[test]
fn expanded_agent_message_body_is_indented_past_the_title() {
    let mut lines = vec![];
    crate::tui_widgets::bubbles::append_agent_message_lines(
        &mut lines, "parent", "", "go on", false, 40, false,
    );
    let rendered: Vec<String> = lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    assert_eq!(rendered[1], "▌    go on", "{rendered:?}");
}

fn board_note(key: &str, revision: u64, text: &str) -> crate::tui_reducer_state::BoardChangeNote {
    crate::tui_reducer_state::BoardChangeNote {
        key: key.to_string(),
        revision,
        status: crate::agent::blackboard::BoardStatus::Done,
        deleted: false,
        text: text.to_string(),
    }
}

fn draw_board_updates(
    notes: Vec<crate::tui_reducer_state::BoardChangeNote>,
    expanded: bool,
) -> Vec<String> {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut app = crate::tui_reducer_state::AppState::new();
    for note in notes {
        app.push_board_change("subagent a9bd70d7".to_string(), note);
    }
    let mut state = TuiState::new();
    state.chat_entries = app.chat_entries.clone();
    if expanded {
        for entry in &mut state.chat_entries {
            if let ChatEntry::ToolBubble { collapsed, .. } = entry {
                *collapsed = false;
            }
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).expect("terminal");
    terminal
        .draw(|frame| draw_chat(frame, frame.area(), &mut state, &ToolRegistry::new()))
        .expect("draw");
    state.conversation.chat_rendered_lines.to_vec()
}

#[test]
fn a_collapsed_board_update_is_one_tool_bubble_title_row() {
    let lines = draw_board_updates(
        vec![board_note("result.count_docs", 2, "# Done\nbody")],
        false,
    );
    let has = |needle: &str| lines.iter().any(|line| line.contains(needle));
    assert!(
        has("▶ Board Update (subagent a9bd70d7) result.count_docs r2 · done"),
        "{lines:?}"
    );
    assert!(!has("body"), "collapsed hides the text: {lines:?}");
}

#[test]
fn an_expanded_board_update_shows_the_full_text_as_markdown_and_the_status() {
    let long_text = format!("**bold** start {}", "word ".repeat(60));
    let lines = draw_board_updates(vec![board_note("plan", 1, &long_text)], true);
    let has = |needle: &str| lines.iter().any(|line| line.contains(needle));
    assert!(has("▼ Board Update (subagent a9bd70d7)"), "{lines:?}");
    assert!(
        has("bold start"),
        "markdown markers are rendered: {lines:?}"
    );
    assert!(!has("**bold**"), "{lines:?}");
    let joined = lines.join(" ");
    assert_eq!(
        joined.matches("word").count(),
        60,
        "no excerpt cut: {lines:?}"
    );
    assert!(has("status=done"), "{lines:?}");
}

#[test]
fn consecutive_board_updates_each_get_their_own_bubble() {
    let lines = draw_board_updates(
        vec![board_note("k1", 1, "x"), board_note("k2", 2, "y")],
        false,
    );
    assert!(lines.iter().any(|line| line.contains("k1 r1")), "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("k2 r2")), "{lines:?}");
}

#[test]
fn a_deleted_board_entry_shows_deleted_in_the_title() {
    let mut deleted = board_note("old.key", 3, "");
    deleted.deleted = true;
    let lines = draw_board_updates(vec![deleted], false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("old.key r3 · deleted")),
        "{lines:?}"
    );
}
