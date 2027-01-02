//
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

//! Confirmation prompt for cancelling one exact running tool call.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::theme::{
    approval_title_color, deny_background_color, deny_hover_background_color,
    navigation_background_color, navigation_hover_background_color,
};
use crate::tui_reducer_state::{AbortConfirmFocus, AbortConfirmLayout, AbortConfirmState};

use super::footer::button_style;

const ABORT_TITLE_PREFIX: &str = " Abort ";
const ABORT_LABEL: &str = " [ ✗ Abort ] ";
const BACK_LABEL: &str = " [ ← Back ] ";

/// Rows the confirmation prompt occupies: title and buttons. The optional
/// reason remains in the shared input field immediately below this prompt.
pub(super) const ABORT_CONFIRM_HEIGHT: u16 = 2;

/// Paint the confirmation prompt in the lower TUI region and return its hit
/// geometry. Like tool approval, this reserves layout space instead of covering
/// the conversation with a floating popup.
pub(super) fn draw_abort_confirm(
    frame: &mut Frame,
    dialog: Option<&AbortConfirmState>,
    area: Rect,
    mouse_pos: Option<(u16, u16)>,
) -> AbortConfirmLayout {
    let Some(dialog) = dialog else {
        return AbortConfirmLayout::default();
    };
    if area.height < ABORT_CONFIRM_HEIGHT || area.width == 0 {
        return AbortConfirmLayout::default();
    }

    let title_area = Rect::new(area.x, area.y, area.width, 1);
    let controls_area = Rect::new(area.x, area.y + 1, area.width, 1);
    frame.render_widget(
        Paragraph::new(Line::styled(
            format!("{ABORT_TITLE_PREFIX}{} ", dialog.tool_name),
            Style::default().fg(approval_title_color()),
        )),
        title_area,
    );

    // Match the approval prompt's one-column button inset and compact fallback.
    let [_, buttons_area] = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(1), Constraint::Fill(1)])
        .areas(controls_area);
    let decorated = [ABORT_LABEL, BACK_LABEL];
    let compact = ["[Abort]", "[Back]"];
    let width_of = |label: &str| label.chars().count() as u16;
    let decorated_total = decorated.iter().map(|label| width_of(label)).sum::<u16>() + 2;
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
    let abort_button = place(labels[0], buttons_area.right());
    let back_button = place(labels[1], buttons_area.right());

    let pointer = mouse_pos.map(|(column, row)| ratatui::layout::Position::new(column, row));
    let hovered = |area: Rect| pointer.is_some_and(|position| area.contains(position));
    frame.render_widget(
        Paragraph::new(Span::styled(
            labels[0],
            button_style(
                deny_background_color(),
                deny_hover_background_color(),
                hovered(abort_button),
                dialog.focus == AbortConfirmFocus::Abort,
            ),
        )),
        abort_button,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(
            labels[1],
            button_style(
                navigation_background_color(),
                navigation_hover_background_color(),
                hovered(back_button),
                dialog.focus == AbortConfirmFocus::Back,
            ),
        )),
        back_button,
    );

    AbortConfirmLayout {
        rect: area,
        abort_button,
        back_button,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use uuid::Uuid;

    fn dialog(focus: AbortConfirmFocus) -> AbortConfirmState {
        AbortConfirmState {
            id: Uuid::new_v4(),
            saved_draft: String::new(),
            focus,
            tool_name: "bash".to_string(),
        }
    }

    fn render(
        dialog: &AbortConfirmState,
        mouse_pos: Option<(u16, u16)>,
    ) -> (String, AbortConfirmLayout) {
        let mut terminal = Terminal::new(TestBackend::new(60, 4)).expect("terminal");
        let mut layout = AbortConfirmLayout::default();
        terminal
            .draw(|frame| {
                layout = draw_abort_confirm(
                    frame,
                    Some(dialog),
                    Rect::new(0, 0, 60, ABORT_CONFIRM_HEIGHT),
                    mouse_pos,
                );
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        let text = (0..4)
            .map(|row| {
                (0..60)
                    .map(|column| buffer[(column, row)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        (text, layout)
    }

    #[test]
    fn prompt_has_tool_title_and_exact_button_geometry() {
        let (text, layout) = render(&dialog(AbortConfirmFocus::Abort), None);
        assert!(text.contains(" Abort bash "), "{text}");
        assert!(text.contains("[ ✗ Abort ]"), "{text}");
        assert!(text.contains("[ ← Back ]"), "{text}");
        assert_eq!(layout.rect, Rect::new(0, 0, 60, ABORT_CONFIRM_HEIGHT));
        assert_eq!(layout.abort_button.y, 1);
        assert!(layout
            .abort_button
            .contains((layout.abort_button.x, 1).into()));
        assert!(layout.back_button.x >= layout.abort_button.right());
    }

    #[test]
    fn hover_is_applied_at_paint_time_without_changing_layout() {
        let dialog = dialog(AbortConfirmFocus::Back);
        let (_, idle) = render(&dialog, None);
        let (_, hovered) = render(
            &dialog,
            Some((idle.abort_button.x + 1, idle.abort_button.y)),
        );
        assert_eq!(idle, hovered);

        let mut terminal = Terminal::new(TestBackend::new(60, 4)).expect("terminal");
        terminal
            .draw(|frame| {
                draw_abort_confirm(
                    frame,
                    Some(&dialog),
                    Rect::new(0, 0, 60, ABORT_CONFIRM_HEIGHT),
                    Some((idle.abort_button.x + 1, idle.abort_button.y)),
                );
            })
            .expect("draw");
        let cell = &terminal.backend().buffer()[(idle.abort_button.x + 1, idle.abort_button.y)];
        assert_eq!(cell.style().bg, Some(deny_hover_background_color()));
    }

    #[test]
    fn hidden_or_insufficiently_high_prompt_has_no_hit_areas() {
        let mut terminal = Terminal::new(TestBackend::new(30, 4)).expect("terminal");
        let mut layout = AbortConfirmLayout::default();
        terminal
            .draw(|frame| {
                let hidden = draw_abort_confirm(frame, None, Rect::new(0, 0, 30, 2), None);
                assert_eq!(hidden, AbortConfirmLayout::default());
                layout = draw_abort_confirm(
                    frame,
                    Some(&dialog(AbortConfirmFocus::Abort)),
                    Rect::new(0, 0, 30, 1),
                    None,
                );
            })
            .expect("draw");
        assert_eq!(layout, AbortConfirmLayout::default());
    }

    #[test]
    fn narrow_prompt_keeps_compact_action_buttons() {
        let mut terminal = Terminal::new(TestBackend::new(20, 2)).expect("terminal");
        let mut layout = AbortConfirmLayout::default();
        terminal
            .draw(|frame| {
                layout = draw_abort_confirm(
                    frame,
                    Some(&dialog(AbortConfirmFocus::Abort)),
                    Rect::new(0, 0, 20, ABORT_CONFIRM_HEIGHT),
                    None,
                );
            })
            .expect("draw");
        assert!(!layout.abort_button.is_empty());
        assert!(!layout.back_button.is_empty());
        let buttons: String = (0..20)
            .map(|column| terminal.backend().buffer()[(column, 1)].symbol())
            .collect();
        assert!(
            buttons.contains("Abort") && buttons.contains("Back"),
            "{buttons:?}"
        );
    }
}
