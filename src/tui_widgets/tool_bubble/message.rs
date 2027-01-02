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

//! Message-sending tool bubbles (`steer_subagent`, `message_parent`): the same
//! layout as a received message — a bold title and collapsible Markdown
//! message — in the tool border color, instead of the generic tool chrome.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::agent::tools::message_parent::MessageParentTool;
use crate::agent::tools::steer_subagent::SteerSubagentTool;
use crate::agent::tools::Section;
use crate::markdown::render_markdown;
use crate::theme::{error_color, tool_bubble_border_color};
use crate::tui_reducer_state::ToolCallState;

use super::super::bubbles::BubbleStyle;
use super::ToolBubbleArgs;

/// Whether `name` renders with the message layout.
pub(super) fn is_message_tool(name: &str) -> bool {
    name == SteerSubagentTool::NAME || name == MessageParentTool::NAME
}

pub(super) fn append_message_bubble(
    lines: &mut Vec<Line<'static>>,
    bubble: ToolBubbleArgs<'_>,
    style: &BubbleStyle,
    wrap_width: usize,
    chrome_only: bool,
) {
    let (arguments, title_arguments, sections, failure) = match bubble.state {
        ToolCallState::Pending {
            arguments,
            title_arguments,
            content_sections,
        }
        | ToolCallState::Running {
            arguments,
            title_arguments,
            content_sections,
            ..
        } => (Some(arguments), title_arguments, content_sections, None),
        ToolCallState::Done {
            arguments,
            title_arguments,
            content_sections,
            ..
        } => (Some(arguments), title_arguments, content_sections, None),
        ToolCallState::Denied {
            arguments,
            title_arguments,
            content_sections,
            error,
        } => (
            Some(arguments),
            title_arguments,
            content_sections,
            Some(error.as_str()),
        ),
        ToolCallState::Error {
            title_arguments,
            content_sections,
            error,
            ..
        } => (
            None,
            title_arguments,
            content_sections,
            Some(error.as_str()),
        ),
        ToolCallState::Killed => (None, &Vec::new(), &Vec::new(), Some("killed")),
    };

    let bold = Style::default().add_modifier(Modifier::BOLD);
    let (heading, subject) = if bubble.name == SteerSubagentTool::NAME {
        let recipient = title_arguments
            .iter()
            .find(|(key, _)| key == "run_id")
            .and_then(|(_, value)| value.as_str())
            .unwrap_or_default();
        ("Message to subagent:", recipient.to_string())
    } else {
        let wait_seconds = arguments
            .and_then(|arguments| arguments.get("wait_for_reply_seconds"))
            .and_then(serde_json::Value::as_u64)
            .filter(|seconds| *seconds > 0);
        (
            "Message to parent:",
            wait_seconds
                .map(|seconds| format!("waiting up to {seconds}s for a reply"))
                .unwrap_or_default(),
        )
    };
    let indicator = if bubble.collapsed { "▶ " } else { "▼ " };
    let mut title = vec![
        Span::styled(indicator, Style::default().fg(tool_bubble_border_color())),
        Span::styled(heading, bold.fg(tool_bubble_border_color())),
    ];
    if !subject.is_empty() {
        title.push(Span::styled(format!(" {subject}"), bold.fg(Color::White)));
    }
    lines.push(style.content_line(title, Style::default()));
    if chrome_only {
        return;
    }

    let message = sections.iter().find_map(|section| match section {
        Section::Content(content) => Some(content.content.as_str()),
        _ => None,
    });
    if !bubble.collapsed {
        if let Some(message) = message {
            for line in render_markdown(message, wrap_width.saturating_sub(2).max(1)) {
                let mut spans = vec![Span::raw("  ")];
                spans.extend(line.spans);
                lines.push(style.content_line(spans, Style::default()));
            }
        }
    }

    let no_reply = match bubble.state {
        ToolCallState::Done { result_section, .. } => no_reply_notice(&result_section.content),
        _ => None,
    };
    let failure = failure.map(str::to_string).or(no_reply);
    if let Some(failure) = failure {
        for line in textwrap::wrap(&failure, wrap_width.saturating_sub(2).max(1)) {
            lines.push(style.content_line(
                vec![
                    Span::raw("  "),
                    Span::styled(line.into_owned(), Style::default().fg(error_color())),
                ],
                Style::default(),
            ));
        }
    }
}

/// The no-reply outcome of a waiting `message_parent` call. A reply itself is
/// not shown here: it arrives as a "Message from parent" notice.
fn no_reply_notice(result: &str) -> Option<String> {
    let value = serde_json::from_str::<serde_json::Value>(result).ok()?;
    (value.get("status").and_then(serde_json::Value::as_str) == Some("no_reply")).then(|| {
        format!(
            "No reply after {}s.",
            value
                .get("waited_seconds")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tools::ContentSection;
    use crate::tui_reducer_state::ResultSection;

    fn render(name: &str, state: &ToolCallState, collapsed: bool) -> Vec<String> {
        let mut lines = vec![];
        append_message_bubble(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::nil(),
                name,
                state,
                collapsed,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &BubbleStyle::new(tool_bubble_border_color()),
            60,
            false,
        );
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    }

    fn message_sections(text: &str) -> Vec<Section> {
        vec![Section::Content(ContentSection {
            label: None,
            content: text.to_string(),
            file_extension: Some("md".to_string()),
            line_number_offset: None,
        })]
    }

    #[test]
    fn the_cached_chat_splits_the_title_row_from_the_message_body() {
        use crate::tui_widgets::tool_bubble::append_tool_layout;
        let state = ToolCallState::Pending {
            arguments: serde_json::json!({"message": "hello there"}),
            content_sections: message_sections("hello there"),
            title_arguments: vec![],
        };
        let bubble = ToolBubbleArgs {
            id: uuid::Uuid::nil(),
            name: MessageParentTool::NAME,
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        };
        let mut full = vec![];
        let body_start = append_tool_layout(&mut full, bubble, &mut vec![], 60, false);
        assert_eq!(body_start, 1);
        assert!(full.len() > body_start, "the body follows the title row");
        let mut chrome = vec![];
        assert_eq!(
            append_tool_layout(&mut chrome, bubble, &mut vec![], 60, true),
            1
        );
        assert_eq!(chrome.len(), 1);
    }

    #[test]
    fn a_collapsed_message_parent_bubble_hides_message_and_reply() {
        let state = ToolCallState::Done {
            arguments: serde_json::json!({"message": "**which** one?", "wait_for_reply_seconds": 5}),
            result_section: ResultSection::plain("use hello"),
            content_sections: message_sections("**which** one?"),
            summary: vec![],
            duration: std::time::Duration::from_secs(2),
            duration_available: true,
            title_arguments: vec![],
        };
        let rendered = render(MessageParentTool::NAME, &state, true);
        assert_eq!(
            rendered[0].trim_end(),
            "▌  ▶ Message to parent: waiting up to 5s for a reply",
            "a sent message shows no duration marker"
        );
        assert!(rendered[0].contains("▶"), "{rendered:?}");
        assert!(
            !rendered.iter().any(|line| line.contains("which one?")),
            "{rendered:?}"
        );
        let expanded = render(MessageParentTool::NAME, &state, false);
        assert!(expanded[0].contains("▼"), "{expanded:?}");
        assert!(
            expanded.iter().any(|line| line.contains("which one?")),
            "{expanded:?}"
        );
        assert!(!rendered.iter().any(|line| line.contains("Reply:")));
        assert!(!rendered.iter().any(|line| line.contains("use hello")));
    }

    #[test]
    fn a_steer_bubble_names_the_recipient_and_hides_the_delivery_status() {
        let state = ToolCallState::Done {
            arguments: serde_json::Value::Null,
            result_section: ResultSection::plain(r#"{"status":"delivered"}"#),
            content_sections: message_sections("use config.toml"),
            summary: vec![],
            duration: std::time::Duration::ZERO,
            duration_available: false,
            title_arguments: vec![("run_id".into(), serde_json::json!("Reader (1234abcd)"))],
        };
        let rendered = render(SteerSubagentTool::NAME, &state, false);
        assert!(rendered[0].contains("Message to subagent: Reader (1234abcd)"));

        assert!(
            rendered.iter().any(|line| line == "▌    use config.toml"),
            "the body is indented past the title: {rendered:?}"
        );
        assert!(!rendered.iter().any(|line| line.contains("delivered")));
    }

    #[test]
    fn collapsed_messages_keep_failures_and_no_reply_visible() {
        let error = ToolCallState::Denied {
            arguments: serde_json::json!({}),
            title_arguments: vec![],
            content_sections: message_sections("secret body"),
            error: "Denied by user".into(),
        };
        let rendered = render(SteerSubagentTool::NAME, &error, true);
        assert!(rendered.iter().any(|line| line.contains("Denied by user")));
        assert!(!rendered.iter().any(|line| line.contains("secret body")));
        let timeout = ToolCallState::Done {
            arguments: serde_json::json!({}),
            title_arguments: vec![],
            content_sections: message_sections("secret body"),
            result_section: ResultSection::plain(r#"{"status":"no_reply","waited_seconds":5}"#),
            summary: vec![],
            duration: std::time::Duration::ZERO,
            duration_available: false,
        };
        let rendered = render(MessageParentTool::NAME, &timeout, true);
        assert!(rendered
            .iter()
            .any(|line| line.contains("No reply after 5s.")));
        assert!(!rendered.iter().any(|line| line.contains("secret body")));
    }

    #[test]
    fn only_the_no_reply_outcome_is_shown() {
        assert_eq!(no_reply_notice(r#"{"status":"sent"}"#), None);
        assert_eq!(no_reply_notice("use hello"), None);
        assert_eq!(
            no_reply_notice(r#"{"status":"no_reply","waited_seconds":5}"#).as_deref(),
            Some("No reply after 5s.")
        );
    }
}
