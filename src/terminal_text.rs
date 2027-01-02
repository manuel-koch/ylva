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

use ratatui::text::{Line, Span};

/// Text width for the clarify banner, reserving its rightmost column for scroll indicators.
pub(crate) fn clarify_banner_wrap_width(banner_width: u16) -> usize {
    usize::from(banner_width.saturating_sub(1)).max(1)
}

/// Visual rows for a numbered clarify choice, shared by rendering and input handling.
pub(crate) fn clarify_choice_rows(index: usize, choice: &str, width: usize) -> Vec<String> {
    let prefix = format!("{}. ", index + 1);
    if width <= prefix.len() {
        return textwrap::wrap(&format!("{prefix}{choice}"), width.max(1))
            .into_iter()
            .map(|line| line.into_owned())
            .collect();
    }
    let indent = " ".repeat(prefix.len());
    let options = textwrap::Options::new(width.max(1))
        .initial_indent(&prefix)
        .subsequent_indent(&indent);
    textwrap::wrap(choice, options)
        .into_iter()
        .map(|line| line.into_owned())
        .collect()
}

pub(crate) fn terminal_display_width(text: &str) -> usize {
    Line::from(text).width()
}

/// The part of `text` drawn between display columns `start_column` (inclusive)
/// and `end_column` (exclusive). A wide character belongs to the selection when
/// its first cell is inside; zero-width characters follow the character they
/// attach to.
pub(crate) fn slice_by_display_columns(
    text: &str,
    start_column: usize,
    end_column: usize,
) -> String {
    let mut column = 0;
    let mut included = start_column == 0 && end_column > 0;
    let mut slice = String::new();
    for character in text.chars() {
        let mut buffer = [0; 4];
        let width = Span::raw(&*character.encode_utf8(&mut buffer)).width();
        if width > 0 {
            included = column >= start_column && column < end_column;
            column += width;
        }
        if included {
            slice.push(character);
        }
    }
    slice
}

/// Flatten untrusted metadata into one safe terminal row. Control characters,
/// line/paragraph separators and bidirectional formatting controls cannot be
/// allowed to inject terminal commands or additional visual rows.
pub(crate) fn terminal_single_line(text: &str) -> String {
    let flattened = text.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::skills::terminal_safe(&flattened)
}

/// Prepare a description hint for one completion row and fit its display budget.
pub(crate) fn completion_hint(description: &str, width: usize) -> String {
    truncate_with_ellipsis(&terminal_single_line(description), width)
}

/// Truncate to a display-cell budget without splitting a grapheme cluster.
/// The ellipsis itself is included in the budget. If even the ellipsis does
/// not fit, return an empty string rather than a partial glyph.
pub(crate) fn truncate_with_ellipsis(text: &str, width: usize) -> String {
    if terminal_display_width(text) <= width {
        return text.to_string();
    }
    const ELLIPSIS: &str = "…";
    let ellipsis_width = terminal_display_width(ELLIPSIS);
    if width < ellipsis_width {
        return String::new();
    }
    let content_width = width - ellipsis_width;
    let span = Span::raw(text);
    let mut column = 0;
    let mut truncated = String::new();
    for grapheme in span.styled_graphemes(ratatui::style::Style::default()) {
        let grapheme_width = Span::raw(grapheme.symbol).width();
        if column + grapheme_width > content_width {
            break;
        }
        truncated.push_str(grapheme.symbol);
        column += grapheme_width;
    }
    while truncated.ends_with(char::is_whitespace) {
        truncated.pop();
    }
    truncated.push_str(ELLIPSIS);
    truncated
}

#[cfg(test)]
mod tests {
    use super::{
        clarify_choice_rows, completion_hint, slice_by_display_columns, terminal_display_width,
        terminal_single_line, truncate_with_ellipsis,
    };

    #[test]
    fn completion_hints_are_single_line_and_ellipsize_without_splitting_graphemes() {
        assert_eq!(
            terminal_single_line("  first\nsecond\u{1b}[31m\u{2028}third\u{202e}  "),
            "first second\\u{1b}[31m third\\u{202e}"
        );
        assert_eq!(completion_hint("e\u{301}😀日本語", 7), "e\u{301}😀日…");
        assert_eq!(truncate_with_ellipsis("abc   def", 5), "abc…");
        assert_eq!(completion_hint(" \n\t ", 10), "");
    }

    #[test]
    fn ellipsis_respects_display_width_and_grapheme_boundaries() {
        assert_eq!(truncate_with_ellipsis("abcdef", 4), "abc…");
        assert_eq!(truncate_with_ellipsis("日本語", 5), "日本…");
        assert_eq!(truncate_with_ellipsis("e\u{301}xyz", 3), "e\u{301}x…");
        assert_eq!(truncate_with_ellipsis("😀😀", 3), "😀…");
        assert_eq!(truncate_with_ellipsis("abc", 0), "");
        assert_eq!(truncate_with_ellipsis("abc", 3), "abc");
        for width in 0..12 {
            assert!(
                terminal_display_width(&truncate_with_ellipsis("a😀e\u{301}日本語", width))
                    <= width
            );
        }
    }

    #[test]
    fn clarify_rows_wrap_unicode_long_words_and_explicit_newlines() {
        let rows = clarify_choice_rows(0, "日本語 日本語\nabcdefghijk", 9);
        assert_eq!(
            rows,
            vec!["1. 日本語", "   日本語", "   abcdef", "   ghijk"]
        );
        assert!(rows.iter().all(|row| terminal_display_width(row) <= 9));
        let narrow = clarify_choice_rows(0, "abcdef", 2);
        assert!(narrow.iter().all(|row| terminal_display_width(row) <= 2));
        assert!(narrow.join("").contains("abcdef"));
        assert_eq!(clarify_choice_rows(0, "", 9), vec!["1. "]);
    }

    #[test]
    fn display_column_slices_respect_wide_and_zero_width_characters() {
        assert_eq!(slice_by_display_columns("abcdef", 1, 4), "bcd");
        assert_eq!(slice_by_display_columns("日本語", 0, 2), "日");
        assert_eq!(slice_by_display_columns("日本語", 2, 6), "本語");
        assert_eq!(slice_by_display_columns("a日b", 1, 3), "日");
        assert_eq!(slice_by_display_columns("e\u{301}x", 0, 1), "e\u{301}");
        assert_eq!(slice_by_display_columns("e\u{301}x", 1, 2), "x");
        assert_eq!(slice_by_display_columns("a😀b", 1, 3), "😀");
        assert_eq!(slice_by_display_columns("abc", 2, usize::MAX), "c");
        assert_eq!(slice_by_display_columns("abc", 5, 9), "");
    }
}
