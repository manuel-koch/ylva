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
use crate::tui_reducer_state::AgentRowKey;
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use std::time::Duration;
use uuid::Uuid;

fn row(label: &str, status: AgentRowStatus) -> AgentRow {
    AgentRow {
        key: AgentRowKey::Run(Uuid::new_v4()),
        label: label.to_string(),
        status,
        outcome: None,
        is_current: false,
        elapsed: None,
        awaiting_input: false,
        depth: 1,
        is_last_sibling: false,
        tool_call_count: 0,
    }
}

fn draw(state: &mut TuiState, width: u16, height: u16) -> String {
    draw_with_input(state, width, height, input_rect(width, height))
}

/// The input box as `tui_widgets::draw` lays it out: full width, one row tall,
/// with the two-row footer below it.
fn input_rect(width: u16, height: u16) -> Rect {
    Rect::new(0, height.saturating_sub(3), width, 1)
}

fn draw_with_input(state: &mut TuiState, width: u16, height: u16, input_area: Rect) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    terminal
        .draw(|frame| draw_agents_popup(frame, state, input_area))
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn long_labels_are_elided_and_trailing_columns_stay_visible() {
    let mut running = row(&"x".repeat(200), AgentRowStatus::Running);
    running.elapsed = Some(Duration::from_secs(7));
    running.awaiting_input = true;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![running];
    let text = draw(&mut state, 80, 20);
    assert!(text.contains('…'));
    assert!(text.contains("7s"));
    assert!(text.contains(AWAITING_INPUT_GLYPH));
}

#[test]
fn duration_is_flush_right_when_awaiting_input() {
    let mut plain = row("plain", AgentRowStatus::Running);
    plain.elapsed = Some(Duration::from_secs(7));
    let mut waiting = row("waiting", AgentRowStatus::Running);
    waiting.elapsed = Some(Duration::from_secs(7));
    waiting.awaiting_input = true;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![plain, waiting];
    let text = draw(&mut state, 80, 20);
    let lines: Vec<&str> = text.lines().filter(|line| line.contains("7s")).collect();
    assert_eq!(lines.len(), 2);
    for line in lines {
        assert!(line.trim_end().ends_with("7s│"), "{line:?}");
    }
}

#[test]
fn missing_elapsed_is_omitted_and_hitboxes_are_recorded() {
    let mut finished = row("replayed", AgentRowStatus::Finished);
    finished.is_current = true;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![row("queued job", AgentRowStatus::Queued), finished];
    state.agents_popup.selected_index = 1;
    let text = draw(&mut state, 80, 20);
    assert_eq!(duration_text(&state.agents_popup.rows[1]), "");
    let mut measured_zero = state.agents_popup.rows[1].clone();
    measured_zero.elapsed = Some(Duration::ZERO);
    assert_eq!(duration_text(&measured_zero), "0s");
    let marked: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("replayed"))
        .collect();
    assert_eq!(marked.len(), 1);
    assert!(
        marked[0].contains(&format!("{FOCUS_MARKER}{CURRENT_MARKER} ")),
        "{:?}",
        marked[0]
    );
    let unmarked: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("queued job"))
        .collect();
    assert!(!unmarked[0].contains(FOCUS_MARKER) && !unmarked[0].contains(CURRENT_MARKER));
    assert_eq!(state.agents_popup.row_hitboxes.len(), 2);
    assert_eq!(state.agents_popup.visible_rows, 2);
}

#[test]
fn reveal_selection_scrolls_selected_row_into_view() {
    let mut state = TuiState::new();
    state.agents_popup.rows = (0..30)
        .map(|index| row(&format!("run {index}"), AgentRowStatus::Running))
        .collect();
    state.agents_popup.selected_index = 29;
    state.agents_popup.reveal_selection = true;
    let text = draw(&mut state, 80, 12);
    assert!(text.contains("run 29"));
    assert!(!state.agents_popup.reveal_selection);
    assert!(state.agents_popup.scroll_offset > 0);
}

#[test]
fn children_are_drawn_with_tree_branches() {
    let mut root = row("Root", AgentRowStatus::Root);
    root.depth = 0;
    root.is_last_sibling = true;
    let first = row("first", AgentRowStatus::Running);
    let mut last = row("last", AgentRowStatus::Finished);
    last.is_last_sibling = true;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![root, first, last];
    let text = draw(&mut state, 80, 20);
    assert!(text.contains("├─ first"));
    assert!(text.contains("└─ last"));
}

#[test]
fn status_and_duration_are_flush_right_with_a_three_space_gap() {
    let mut waiting = row("Copy the file", AgentRowStatus::Running);
    waiting.awaiting_input = true;
    waiting.elapsed = Some(Duration::from_secs(150));
    waiting.tool_call_count = 12;
    let mut running = row("Other topic", AgentRowStatus::Running);
    running.elapsed = Some(Duration::from_secs(190));
    running.tool_call_count = 3;
    let mut finished = row("Super duper task", AgentRowStatus::Finished);
    finished.outcome = Some(SubagentOutcome::Success);
    finished.elapsed = Some(Duration::from_secs(15));
    finished.tool_call_count = 5;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![waiting, running, finished];
    let text = draw(&mut state, 100, 12);
    let lines: Vec<&str> = text.lines().filter(|line| line.contains("s│")).collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("?   12 tools   2m30s│"), "{text}");
    assert!(lines[1].contains("⠋    3 tools   3m10s│"), "{text}");
    assert!(lines[2].contains("✓    5 tools     15s│"), "{text}");
}

#[test]
fn running_rows_animate_with_the_spinner_and_outcomes_have_distinct_glyphs() {
    let mut cancelled = row("Cancelled one", AgentRowStatus::Finished);
    cancelled.outcome = Some(SubagentOutcome::Cancelled);
    let mut failed = row("Failed one", AgentRowStatus::Finished);
    failed.outcome = Some(SubagentOutcome::Error);
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![row("Busy", AgentRowStatus::Running), cancelled, failed];
    state.spinner_frame = 1;
    let text = draw(&mut state, 100, 12);
    assert!(text.contains("⠙"), "{text}");
    assert!(text.contains("⊘") && text.contains("✗"), "{text}");
    state.spinner_frame = 2;
    assert!(draw(&mut state, 100, 12).contains("⠹"));
}

#[test]
fn tool_counts_are_flush_right_and_root_and_queued_rows_show_their_count() {
    let mut root = row("Root (main conversation)", AgentRowStatus::Root);
    root.depth = 0;
    root.is_last_sibling = true;
    root.tool_call_count = 7;
    let mut queued = row("Queued subagent", AgentRowStatus::Queued);
    queued.tool_call_count = 0;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![root, queued];
    let text = draw(&mut state, 100, 12);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("tools"))
        .map(|line| line.trim_end())
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with("7 tools   │"), "{lines:?}");
    assert!(lines[1].ends_with("0 tools   │"), "{lines:?}");
    assert!(lines[0].contains("Root (main conversation)"));
    assert!(lines[1].contains(QUEUED_GLYPH));
}

#[test]
fn a_wide_tool_count_column_stays_right_aligned_on_every_row() {
    let mut wide = row("many calls", AgentRowStatus::Running);
    wide.tool_call_count = 1_234_567;
    let mut narrow = row("few calls", AgentRowStatus::Running);
    narrow.tool_call_count = 2;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![wide, narrow];
    let text = draw(&mut state, 100, 12);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("tools"))
        .map(|line| line.trim_end())
        .collect();
    assert_eq!(lines.len(), 2);
    for line in lines {
        assert!(line.trim_end().ends_with("tools   │"), "{line:?}");
    }
    assert!(text.contains("1234567 tools"), "{text}");
    assert!(text.contains("  2 tools"), "{text}");
}

#[test]
fn a_narrow_terminal_elides_the_label_and_keeps_the_tool_count() {
    let mut running = row(&"x".repeat(60), AgentRowStatus::Running);
    running.tool_call_count = 42;
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![running];
    let text = draw(&mut state, 30, 12);
    assert!(text.contains('…'), "{text}");
    assert!(text.contains("42 tools"), "{text}");
}

#[test]
fn overflowing_rows_reserve_a_scrollbar_column_at_the_right_edge() {
    let mut state = TuiState::new();
    state.agents_popup.rows = (0..20)
        .map(|index| {
            let mut agent = row(&format!("Agent {index}"), AgentRowStatus::Running);
            agent.elapsed = Some(Duration::from_secs(5));
            agent
        })
        .collect();
    let text = draw(&mut state, 100, 10);
    assert!(text.contains("5s↑│") && text.contains("5s↓│"), "{text}");
    let hitbox = state.agents_popup.row_hitboxes[0].0;
    assert_eq!(hitbox.width, state.agents_popup.popup_rect.width - 3);

    state.agents_popup.rows.truncate(3);
    let text = draw(&mut state, 100, 10);
    assert!(!text.contains("↑") && !text.contains("┃"), "{text}");
}

#[test]
fn panel_sits_flush_above_the_input_with_its_width_and_grows_upward() {
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![row("first", AgentRowStatus::Running)];
    let input_area = Rect::new(0, 20, 60, 1);
    draw_with_input(&mut state, 60, 24, input_area);
    let popup = state.agents_popup.popup_rect;
    assert_eq!(popup.x, input_area.x);
    assert_eq!(popup.width, input_area.width);
    assert_eq!(popup.bottom(), input_area.y);
    assert_eq!(popup.height, 3, "one content row plus both border rows");

    // One more row adds one row of height, keeping the bottom edge in place.
    state
        .agents_popup
        .rows
        .push(row("second", AgentRowStatus::Running));
    draw_with_input(&mut state, 60, 24, input_area);
    let grown = state.agents_popup.popup_rect;
    assert_eq!(grown.height, 4);
    assert_eq!(grown.bottom(), input_area.y);
}

#[test]
fn panel_content_is_capped_at_two_thirds_of_the_space_above_the_input() {
    let mut state = TuiState::new();
    state.agents_popup.rows = (0..40)
        .map(|index| row(&format!("run {index}"), AgentRowStatus::Running))
        .collect();
    let input_area = Rect::new(0, 30, 80, 1);
    draw_with_input(&mut state, 80, 40, input_area);
    // (30 - 1) * 2 / 3 == 19 content rows within a 21-row panel.
    assert_eq!(state.agents_popup.popup_rect.height, 21);
    assert_eq!(state.agents_popup.visible_rows, 19);
}

#[test]
fn panel_is_skipped_when_the_input_leaves_no_room() {
    let mut state = TuiState::new();
    state.agents_popup.rows = vec![row("first", AgentRowStatus::Running)];
    for (width, height, input_area) in [
        (3, 24, Rect::new(0, 20, 3, 1)),
        (60, 24, Rect::new(0, 2, 60, 1)),
    ] {
        draw_with_input(&mut state, width, height, input_area);
        assert_eq!(state.agents_popup.popup_rect, Rect::default());
        assert!(state.agents_popup.row_hitboxes.is_empty());
        assert_eq!(state.agents_popup.visible_rows, 0);
    }
}
