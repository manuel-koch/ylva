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

//! Tool title projection, argument layout and animated chrome.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::highlight::{active_theme, highlighted_lines_cached, syntect_fg_span};
use crate::text_normalization::sanitize_inline_title;
use crate::theme::{content_color, error_color, tool_bubble_border_color};
use crate::tui_reducer_state::ToolCallState;

use std::time::Duration;

use super::super::bubbles::BubbleStyle;
use super::super::elapsed::{format_duration, format_elapsed};
use super::super::{QUEUED_GLYPH, SPINNER_FRAMES};
use super::ToolBubbleArgs;

/// A `key=value` result summary pair and the style it renders with.
pub(super) struct SummaryPair {
    pub(super) text: String,
    pub(super) style: Style,
}

/// The finished call's `key=value` summary pairs, rendered in the expanded
/// body's `Result:` section rather than in the title.
pub(super) fn summary_pairs(bubble: &ToolBubbleArgs<'_>) -> Vec<SummaryPair> {
    let ToolCallState::Done { summary, .. } = bubble.state else {
        return vec![];
    };
    let is_subagent = bubble.name == crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME;
    let dim_white = Style::default()
        .fg(content_color())
        .add_modifier(Modifier::DIM);
    let failure_status = Style::default()
        .fg(error_color())
        .add_modifier(Modifier::BOLD);
    summary
        .iter()
        .map(|(key, value)| SummaryPair {
            text: format!(
                "{key}={}",
                if bubble.path_like_arguments.contains(&key.as_str()) {
                    crate::home_relative_path::display_path(std::path::Path::new(value))
                } else {
                    value.clone()
                }
            ),
            style: if is_subagent && key == "status" && value == "failure" {
                failure_status
            } else {
                dim_white
            },
        })
        .collect()
}

pub(super) fn append_tool_chrome(
    lines: &mut Vec<Line<'static>>,
    bubble: ToolBubbleArgs<'_>,
    style: &BubbleStyle,
    wrap_width: usize,
) -> Vec<crate::agent::tools::Section> {
    let ToolBubbleArgs {
        id: _,
        name,
        state,
        collapsed,
        spinner_frame,
        elapsed_seconds,
        display_title_override,
        subtype_argument,
        path_like_arguments,
        ..
    } = bubble;
    let [bar, margin] = style.prefix_spans();

    // Format arguments for the title:
    // - primary arg (schema rank 0): value only, rendered in bold.
    // - remaining args: `key=value` pairs, rendered dim.
    // - body arguments (declared by the tool) are omitted from the title.
    // `Running`'s interim `progress_arguments` (e.g. `spawn_subagent`
    // reporting `status=running`/`queued` + `run_id`) are combined with the
    // call's real `title_arguments` — kept as a separate owned buffer here
    // since `Done` has no equivalent field, so once the call truly finishes
    // these interim values are naturally gone rather than lingering stale.
    let combined_title_arguments: Vec<(String, serde_json::Value)> = match state {
        ToolCallState::Running {
            title_arguments,
            progress_arguments,
            ..
        } => title_arguments
            .iter()
            .chain(progress_arguments.iter())
            .cloned()
            .collect(),
        ToolCallState::Pending {
            title_arguments, ..
        }
        | ToolCallState::Done {
            title_arguments, ..
        }
        | ToolCallState::Denied {
            title_arguments, ..
        }
        | ToolCallState::Error {
            title_arguments, ..
        } => title_arguments.clone(),
        _ => vec![],
    };
    let is_subagent = name == crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME;
    let is_bash = name == crate::agent::tools::bash::BashTool::NAME;
    let is_queued_subagent = is_subagent
        && combined_title_arguments
            .iter()
            .any(|(key, value)| key == "status" && value == "queued");
    // Keep the subagent status and run identifier in state for rendering and
    // routing, but do not expose these internal values in the title.
    let title_arguments: Vec<(String, serde_json::Value)> = combined_title_arguments
        .into_iter()
        .filter(|(key, _)| !is_subagent || (key != "run_id" && key != "status"))
        .collect();
    // The tool's own `Tool::title()` label when the registry knows it (e.g.
    // `spawn_subagent` → `Spawn Subagent`, `web_search` → `Web Search
    // (Brave)`), otherwise the title-cased tool name (see
    // `ToolBubbleArgs::display_title_override`), then folded with the call's
    // per-call subtype — `Spawn Subagent (local-discovery)` — which also
    // leaves the props.
    let base_title = display_title_override
        .map(str::to_string)
        .unwrap_or_else(|| crate::agent::tools::title_case_tool_name(name));
    let (display_title, title_arguments) = crate::agent::tools::display_title_with_subtype(
        &base_title,
        subtype_argument,
        &title_arguments,
    );
    let title_arguments = title_arguments.as_slice();
    let is_board_wait = name == crate::agent::tools::board_wait::BoardWaitTool::NAME;
    let display_value = |key: &str, value: String| {
        if path_like_arguments.contains(&key) {
            crate::home_relative_path::display_path(std::path::Path::new(&value))
        } else if is_board_wait && key == "prefix" {
            // The wait covers any key below the prefix.
            format!("{value}*")
        } else {
            value
        }
    };
    // Only strings and numbers qualify as the bare (keyless) primary arg.
    // Booleans need their key name to be meaningful, so they stay in props.
    let scalar_primary = |v: &serde_json::Value| -> Option<String> {
        match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            // A `board_wait` key list is the target and shows comma-separated.
            serde_json::Value::Array(keys) if is_board_wait => Some(
                keys.iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            _ => None,
        }
    };
    let scalar_prop_value = |v: &serde_json::Value| -> Option<String> {
        match v {
            serde_json::Value::Bool(b) => Some(b.to_string()),
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    // Multiline scalar values (e.g. edit's `old_string`/`new_string`) would
    // otherwise embed raw newlines into the single-line title/args area,
    // breaking its layout. Replace them with a visible placeholder so the
    // title stays single-line, and stash the untouched value as its own
    // expandable content section so the full text remains readable.
    let mut extra_content_sections: Vec<crate::agent::tools::Section> = vec![];
    let is_board_write = name == crate::agent::tools::board_write::BoardWriteTool::NAME;
    let mut multiline_section = |key: &str, value: &str| {
        // Board entry text is markdown.
        let is_board_text = is_board_write && key == "text";
        extra_content_sections.push(crate::agent::tools::Section::Content(
            crate::agent::tools::ContentSection {
                label: Some(key.to_string()),
                content: value.to_string(),
                file_extension: is_board_text.then(|| "md".to_string()),
                line_number_offset: None,
            },
        ));
    };
    let mut iter = title_arguments.iter().peekable();
    // Consume the first entry only if it is a bare-worthy scalar.
    let primary_text: Option<String> = iter
        .next_if(|(key, value)| !(is_bash && key == "label") && scalar_primary(value).is_some())
        .and_then(|(k, v)| {
            scalar_primary(v).map(|s| {
                let s = display_value(k, s);
                if s.contains('\n') {
                    multiline_section(k, &s);
                    sanitize_inline_title(&s)
                } else {
                    s
                }
            })
        });
    // `board_write` shows its multiline `text` as a body section, so the
    // expanded Arguments list leaves it out (the collapsed title keeps it).
    let mut property_lines: Vec<String> = Vec::new();
    let mut expanded_property_lines: Vec<String> = Vec::new();
    for (k, v) in iter {
        let Some(value) = scalar_prop_value(v) else {
            continue;
        };
        let value = display_value(k, value);
        let multiline = value.contains('\n');
        let display_value = if multiline {
            multiline_section(k, &value);
            sanitize_inline_title(&value)
        } else {
            value
        };
        let line = format!("{k}={display_value}");
        if !(is_board_write && multiline) {
            expanded_property_lines.push(line.clone());
        }
        property_lines.push(line);
    }

    let content_sections = bubble.content_sections(&extra_content_sections);

    // The expanded arguments are redundant when the body sections already
    // carry every title argument (bash: the `Label`/`Command` sections cover
    // `label`/`command`), so it is skipped; the collapsed title line always
    // keeps the args. Data-driven by section labels — tools whose sections
    // don't cover their title keys (`edit`, `write`, `spawn_subagent`) keep
    // rendering the arguments as before, as do old persisted bubbles whose
    // sections predate this rule.
    let content_section_labels: Vec<String> = content_sections
        .iter()
        .filter_map(|section| match section {
            crate::agent::tools::Section::Content(content) => {
                content.label.as_deref().map(str::to_lowercase)
            }
            _ => None,
        })
        .collect();
    let args_covered_by_sections = !content_sections.is_empty()
        && title_arguments
            .iter()
            .all(|(key, _)| content_section_labels.contains(&key.to_lowercase()));

    let dim_white = Style::default()
        .fg(content_color())
        .add_modifier(Modifier::DIM);

    // The duration is `time_text`, right-aligned in the title row; the
    // `key=value` summary pairs render in the expanded `Result:` section.
    let has_summary_pairs = !summary_pairs(&bubble).is_empty();
    let time_text: String = match state {
        ToolCallState::Running { .. }
            if name == crate::agent::tools::board_wait::BoardWaitTool::NAME =>
        {
            // Counts down when the call gave a timeout, else counts up.
            let timeout_seconds = title_arguments
                .iter()
                .find(|(key, _)| key == "timeout_seconds")
                .and_then(|(_, value)| value.as_u64());
            elapsed_seconds
                .map(|elapsed| match timeout_seconds {
                    Some(timeout) => format!(
                        "{} left",
                        format_elapsed(Duration::from_secs(timeout.saturating_sub(elapsed)))
                    ),
                    None => format_elapsed(Duration::from_secs(elapsed)),
                })
                .unwrap_or_default()
        }
        ToolCallState::Running { .. }
            if (is_subagent && !is_queued_subagent)
                || name == crate::agent::tools::bash::BashTool::NAME =>
        {
            elapsed_seconds
                .map(|elapsed_seconds| format_elapsed(Duration::from_secs(elapsed_seconds)))
                .unwrap_or_default()
        }
        ToolCallState::Done {
            duration,
            duration_available: true,
            ..
        } => format_duration(*duration),
        ToolCallState::Error {
            duration,
            duration_available: true,
            ..
        } => format_duration(*duration),
        _ => String::new(),
    };
    // Bash labels get their own row; other tools retain their inline label.
    let label_text: Option<String> = title_arguments
        .iter()
        .skip(if is_bash {
            0
        } else {
            usize::from(primary_text.is_some())
        })
        .find(|(key, _)| key == "label")
        .and_then(|(_, value)| scalar_prop_value(value))
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            if is_bash {
                value
            } else {
                sanitize_inline_title(&value)
            }
        });

    let has_args =
        primary_text.as_ref().is_some_and(|s| !s.is_empty()) || !property_lines.is_empty();
    let has_expandable_body = !content_sections.is_empty()
        || matches!(state, ToolCallState::Done { result_section, .. } if !result_section.content.is_empty())
        || has_args
        || has_summary_pairs;
    let expand_indicator = if has_expandable_body {
        if collapsed {
            "▶"
        } else {
            "▼"
        }
    } else {
        " "
    };

    // Build the indicator + tool-name prefix.
    let title_prefix = format!("{expand_indicator} {display_title}");

    // ── Title rendering ─────────────────────────────────────────────────────
    // Two display modes controlled by `collapsed`:
    //
    //   Collapsed — `{prefix} {primary_arg} {label}  {time}`, except bash's
    //     label renders on the following row. The time is right-aligned; the
    //     title is truncated with "…" (dim white) to keep it visible.
    //
    //   Expanded — sections:
    //     Line 1: `{prefix}  {time}`, prefix in border colour, time right-aligned.
    //     Next lines: the primary arg (bold white), then, under an underlined
    //             `Arguments:` label, the remaining args one `key=value` per
    //             line (dim white), each width-wrapped at `wrap_width - 2`
    //             with a two-space indent. Only when present and not already
    //             fully covered by body sections.
    //   Result summary pairs and tool output render in the body, see `body`.

    let prefix_char_len = title_prefix.chars().count();

    let primary_content_len: usize = primary_text
        .as_ref()
        .map_or(0, |primary| primary.chars().count());

    let bold_white = Style::default()
        .fg(content_color())
        .add_modifier(Modifier::BOLD);

    let spinner_or_margin: Span = if is_queued_subagent {
        // Queued (not yet actually running): a static glyph, not the
        // animated spinner, since nothing is actively executing yet — the
        // subagent is only waiting for the currently running one to finish.
        Span::styled(
            format!("{QUEUED_GLYPH} "),
            Style::default().fg(tool_bubble_border_color()),
        )
    } else if matches!(state, ToolCallState::Running { .. }) {
        let spinner_char = SPINNER_FRAMES[spinner_frame as usize % SPINNER_FRAMES.len()];
        Span::styled(
            format!("{spinner_char} "),
            Style::default().fg(tool_bubble_border_color()),
        )
    } else {
        margin.clone()
    };

    // Helper: emit one title row with per-region char styling.
    // `line_text` is the display string for the prefix+args portion of the row.
    // `prefix_end` and `primary_end` are char-index boundaries within `line_text`.
    // `truncated` appends a dim TRUNCATION_MARKER when the args were truncated.
    // The time is always rendered right-aligned after the optional marker so it
    // stays visible even when args are truncated.
    const TRUNCATION_MARKER: &str = "…";
    let time_char_len = time_text.chars().count();
    let abort_button_reserved = bubble.abort_button_reserved_width();
    let shows_abort_button = bubble.shows_abort_button();
    let push_time_aligned = |spans: &mut Vec<Span<'static>>, used_chars: usize| {
        let trailing_len = time_char_len + abort_button_reserved;
        if trailing_len == 0 {
            return;
        }
        let padding = wrap_width.saturating_sub(used_chars + trailing_len).max(1);
        spans.push(Span::raw(" ".repeat(padding)));
        if shows_abort_button {
            spans.push(Span::styled(
                super::ABORT_BUTTON_LABEL,
                Style::default().fg(crate::theme::deny_background_color()),
            ));
            spans.push(Span::raw(" "));
        }
        if time_char_len > 0 {
            spans.push(Span::styled(time_text.clone(), dim_white));
        }
    };
    let emit_styled_line = |lines: &mut Vec<Line>,
                            line_text: &str,
                            prefix_end: usize,
                            primary_end: usize,
                            truncated: bool| {
        let chars: Vec<char> = line_text.chars().collect();
        let total = chars.len();
        let pe = prefix_end.min(total);
        let ae = primary_end.min(total);
        let mut spans: Vec<Span> = vec![bar.clone(), spinner_or_margin.clone()];
        if pe > 0 {
            spans.push(Span::styled(
                chars[..pe].iter().collect::<String>(),
                Style::default().fg(tool_bubble_border_color()),
            ));
        }
        if ae > pe {
            spans.push(Span::styled(
                chars[pe..ae].iter().collect::<String>(),
                bold_white,
            ));
        }
        if total > ae {
            spans.push(Span::styled(
                chars[ae..].iter().collect::<String>(),
                dim_white,
            ));
        }
        if truncated {
            spans.push(Span::styled(TRUNCATION_MARKER, dim_white));
        }
        let used_chars = total + usize::from(truncated);
        push_time_aligned(&mut spans, used_chars);
        lines.push(Line::from(spans));
    };

    if collapsed {
        // ── Collapsed: title args truncated to always show the time ──
        // Only the primary argument and optional inline label are shown. Sanitize
        // control characters that would break single-line rendering: newlines
        // and tabs in the bash command must become visible inline glyphs.
        let mut collapsed_args = String::new();
        if let Some(primary) = primary_text.as_ref().filter(|primary| !primary.is_empty()) {
            collapsed_args.push(' ');
            collapsed_args.push_str(primary);
        }
        if let Some(label) = label_text.as_ref().filter(|_| !is_bash) {
            collapsed_args.push(' ');
            collapsed_args.push_str(label);
        }
        let sanitized_args = sanitize_inline_title(&collapsed_args);
        let sanitized_args_chars: Vec<char> = sanitized_args.chars().collect();

        // Reserve space (plus one gap column) for the right-aligned time.
        // One extra column is needed when truncating to leave room for
        // TRUNCATION_MARKER.
        let time_reserved = if time_char_len > 0 {
            time_char_len + 1
        } else {
            0
        } + abort_button_reserved;
        let available_for_args = wrap_width
            .saturating_sub(prefix_char_len)
            .saturating_sub(time_reserved);
        let args_fit = sanitized_args_chars.len() <= available_for_args;
        let truncated = !args_fit;
        let display_args_len = if truncated {
            available_for_args.saturating_sub(TRUNCATION_MARKER.chars().count())
        } else {
            sanitized_args_chars.len()
        };
        let raw_display_args: String = sanitized_args_chars[..display_args_len].iter().collect();
        // A cut that lands on a space would render `word …` — drop the
        // trailing whitespace so the marker hugs the last visible character.
        let display_args = raw_display_args.trim_end();
        let display_text = format!("{title_prefix}{display_args}");

        // Region boundaries (prefix → border colour, primary arg → bold, rest → dim).
        let display_text_len = display_text.chars().count();
        let prefix_end = prefix_char_len.min(display_text_len);
        // Primary arg starts right after the leading space that `args_after_prefix` prepends.
        let primary_start = prefix_char_len + 1; // skip the space
        let primary_end = if primary_content_len > 0 {
            (primary_start + primary_content_len).min(display_text_len)
        } else {
            prefix_end
        };
        emit_styled_line(lines, &display_text, prefix_end, primary_end, truncated);
        if let Some(label) = label_text.as_ref().filter(|_| is_bash) {
            let content_width = wrap_width.saturating_sub(2).max(1);
            for text in label
                .lines()
                .flat_map(|line| textwrap::wrap(line, content_width))
            {
                for highlighted in highlighted_lines_cached(&text, None, active_theme()) {
                    let mut spans = vec![bar.clone(), margin.clone(), Span::raw("  ")];
                    spans.extend(
                        highlighted
                            .into_iter()
                            .map(|(style, token)| syntect_fg_span(style, token)),
                    );
                    lines.push(Line::from(spans));
                }
            }
        }
    } else {
        // ── Expanded: line 1 = prefix + right-aligned time; then args, summary ──

        // Line 1: prefix in border colour, time right-aligned in dim white.
        let mut first_spans: Vec<Span<'static>> = vec![
            bar.clone(),
            spinner_or_margin.clone(),
            Span::styled(
                title_prefix.clone(),
                Style::default().fg(tool_bubble_border_color()),
            ),
        ];
        push_time_aligned(&mut first_spans, prefix_char_len);
        lines.push(Line::from(first_spans));

        // Lines 2+: the primary argument, then the remaining arguments one
        // `key=value` per line under an underlined `Arguments:` label. Skipped
        // when the body sections already carry every title argument (see
        // `args_covered_by_sections` above).
        if has_args && !args_covered_by_sections {
            let arg_wrap_width = wrap_width.saturating_sub(2).max(1);
            let indented_line = |text: String, text_style: Style| {
                Line::from(vec![
                    bar.clone(),
                    margin.clone(),
                    Span::styled("  ", Style::default()),
                    Span::styled(text, text_style),
                ])
            };
            if let Some(primary) = primary_text.as_ref().filter(|primary| !primary.is_empty()) {
                for chunk in textwrap::wrap(primary, arg_wrap_width) {
                    lines.push(indented_line(chunk.into_owned(), bold_white));
                }
            }
            if !expanded_property_lines.is_empty() {
                lines.push(Line::from(vec![bar.clone(), margin.clone()]));
                super::body::push_section_label(lines, style, "Arguments:");
                for property in &expanded_property_lines {
                    for chunk in textwrap::wrap(property, arg_wrap_width) {
                        lines.push(indented_line(chunk.into_owned(), dim_white));
                    }
                }
            }
        }
    }
    // Error/Denied second title line (shown even when collapsed).
    let maybe_error = match state {
        ToolCallState::Error { error, .. } | ToolCallState::Denied { error, .. } => Some(error),
        _ => None,
    };
    if let Some(error) = maybe_error {
        // "  " prefix (2 chars) inside the bar+margin prefix → wrap text tighter.
        let error_wrap_width = wrap_width.saturating_sub(2).max(1);
        for wrapped in textwrap::wrap(error, error_wrap_width) {
            let error_label = format!("  {wrapped}");
            lines.push(Line::from(vec![
                bar.clone(),
                margin.clone(),
                Span::styled(error_label, Style::default().fg(error_color())),
            ]));
        }
    }

    extra_content_sections
}
