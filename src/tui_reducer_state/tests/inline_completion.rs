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

//! Owner-local tests for pure inline skill-completion behavior.

use std::collections::BTreeMap;

use super::super::inline_completion::{
    active_query, filter_candidates, CompletionCandidate, CompletionState, CompletionVisibility,
    DraftSnapshot, LogicalDraftPosition, LogicalDraftRange, QueryOrigin, RawReferenceQuery,
    CONTEXT_SCAN_PREFIX_SCALARS, MAX_QUERY_SCALARS, MAX_QUERY_TERMS,
};
use crate::skills::policy::{EligibleSkill, SkillCompletionCatalog};

const STATE_ID: u64 = 42;
const REVISION: u64 = 11;

fn position(row: usize, column: usize) -> LogicalDraftPosition {
    LogicalDraftPosition { row, column }
}

fn range(start: LogicalDraftPosition, end: LogicalDraftPosition) -> LogicalDraftRange {
    LogicalDraftRange { start, end }
}

fn snapshot(text: &str) -> DraftSnapshot {
    let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let row = lines.len() - 1;
    let column = lines[row].chars().count();
    DraftSnapshot {
        lines,
        caret: position(row, column),
        marker_ranges: Vec::new(),
        selection_active: false,
    }
}

fn snapshot_with_caret(text: &str, caret: LogicalDraftPosition) -> DraftSnapshot {
    DraftSnapshot {
        caret,
        ..snapshot(text)
    }
}

fn catalog(names: &[&str]) -> SkillCompletionCatalog {
    let skills = names
        .iter()
        .map(|name| {
            (
                (*name).to_string(),
                EligibleSkill::new(*name, format!("{name} description")),
            )
        })
        .collect::<BTreeMap<_, _>>();
    SkillCompletionCatalog::from_eligible_skills(skills)
}

fn parse_query(text: &str) -> Option<RawReferenceQuery> {
    active_query(&snapshot(text))
}

fn names(candidates: &[CompletionCandidate]) -> Vec<&str> {
    candidates
        .iter()
        .map(|candidate| candidate.name.as_str())
        .collect()
}

fn create_completion_state(text: &str, catalog: &SkillCompletionCatalog) -> CompletionState {
    CompletionState::create(
        STATE_ID,
        REVISION,
        &snapshot(text),
        catalog,
        QueryOrigin::FreshTypedAt,
    )
    .expect("eligible query and candidates")
}

// Logical coordinates, raw token boundaries, escapes and limits.

#[test]
fn logical_positions_count_unicode_scalars_on_the_current_line_only() {
    let draft = snapshot("first α🦀\n  @RE");
    let query = active_query(&draft).expect("query");

    assert_eq!(draft.caret, position(1, 5));
    assert_eq!(query.range.start, position(1, 2));
    assert_eq!(query.range.end, position(1, 5));
    assert_eq!(query.raw, "@RE");
    assert_eq!(query.terms, ["RE"]);
}

#[test]
fn token_must_start_at_line_start_or_after_unescaped_same_line_whitespace() {
    assert!(parse_query("@review").is_some());
    assert!(parse_query(" \t@review").is_some());
    assert!(parse_query("email alice@example.com").is_none());
    assert!(parse_query("https://example.com/@review").is_none());
    assert!(parse_query("x@review").is_none());
    assert!(
        parse_query("foo\\ @review").is_some(),
        "@ after whitespace starts a new token"
    );
    assert!(parse_query("plain text").is_none());
    assert!(parse_query("").is_none());

    // There is deliberately no path/package classifier. These are valid raw
    // queries but cannot match the valid lowercase-ASCII skill-name grammar.
    let catalog = catalog(&["code-review"]);
    for text in ["@scope/name", "package @scope/name", "@/literal/path"] {
        assert!(parse_query(text).is_some());
        assert!(CompletionState::create(
            STATE_ID,
            REVISION,
            &snapshot(text),
            &catalog,
            QueryOrigin::FreshTypedAt,
        )
        .is_none());
    }
}

#[test]
fn unescaped_whitespace_ends_the_raw_token_without_inspection_after_caret() {
    let draft = snapshot_with_caret("before @one two @three", position(0, 11));
    let query = active_query(&draft).expect("first token");
    assert_eq!(query.raw, "@one");
    assert_eq!(query.range, range(position(0, 7), position(0, 11)));

    let suffix = snapshot_with_caret("before @one Suffix @ignored", position(0, 11));
    assert_eq!(active_query(&suffix).expect("query").raw, "@one");
}

#[test]
fn only_space_and_backslash_escapes_decode() {
    assert_eq!(
        parse_query("@foo\\ bar").expect("query").terms,
        ["foo", "bar"]
    );
    assert_eq!(
        parse_query("@foo\\\\bar").expect("query").terms,
        ["foo\\bar"]
    );
    assert!(
        parse_query("@foo\\").is_none(),
        "trailing escape is invalid"
    );
    assert!(
        parse_query("@foo\\q").is_none(),
        "unsupported escape is invalid"
    );
    assert!(
        parse_query("@foo\\\tbar").is_none(),
        "escaped tab is unsupported"
    );
    assert!(
        parse_query("@foo\\\nbar").is_none(),
        "a token cannot cross a newline"
    );
}

#[test]
fn empty_and_repeated_terms_are_ignored_and_deduplicated_ascii_case_insensitively() {
    let query = parse_query("@\\ \\ Foo\\ foo\\ FOO\\ \\ bar").expect("query");
    assert_eq!(query.terms, ["Foo", "bar"]);
    assert_eq!(
        parse_query("@").expect("bare at").terms,
        Vec::<String>::new()
    );
    assert_eq!(
        parse_query("@\\ ").expect("empty terms").terms,
        Vec::<String>::new()
    );
}

#[test]
fn raw_scalar_and_decoded_term_limits_are_inclusive() {
    assert_eq!(MAX_QUERY_SCALARS, 256);
    assert_eq!(MAX_QUERY_TERMS, 16);

    let maximum = format!("@{}", "a".repeat(MAX_QUERY_SCALARS - 1));
    assert!(parse_query(&maximum).is_some());
    let excessive = format!("@{}", "a".repeat(MAX_QUERY_SCALARS));
    assert!(parse_query(&excessive).is_none());

    let unicode_maximum = format!("@{}", "🦀".repeat(MAX_QUERY_SCALARS - 1));
    assert!(parse_query(&unicode_maximum).is_some());
    let unicode_excessive = format!("@{}", "🦀".repeat(MAX_QUERY_SCALARS));
    assert!(parse_query(&unicode_excessive).is_none());

    let sixteen = (0..16)
        .map(|index| format!("t{index}"))
        .collect::<Vec<_>>()
        .join("\\ ");
    let seventeen = (0..17)
        .map(|index| format!("t{index}"))
        .collect::<Vec<_>>()
        .join("\\ ");
    assert_eq!(
        parse_query(&format!("@{sixteen}"))
            .expect("16 terms")
            .terms
            .len(),
        16
    );
    assert!(parse_query(&format!("@{seventeen}")).is_none());

    let repeated = vec!["same"; 16].join("\\ ");
    assert_eq!(
        parse_query(&format!("@{repeated}"))
            .expect("deduplicated within term bound")
            .terms,
        ["same"]
    );
    let seventeen_repeated = vec!["same"; 17].join("\\ ");
    assert!(
        parse_query(&format!("@{seventeen_repeated}")).is_none(),
        "duplicate terms count toward the input bound"
    );
    let repeated_with_empty_terms = format!("@\\ {}\\ ", vec!["same"; 16].join("\\ "));
    assert_eq!(
        parse_query(&repeated_with_empty_terms)
            .expect("empty terms do not count")
            .terms,
        ["same"]
    );
}

#[test]
fn invalid_queries_and_non_fresh_origins_have_no_completion_state() {
    let excessive = format!("@{}", "x".repeat(MAX_QUERY_SCALARS));
    for text in ["@foo\\", "@foo\\q", excessive.as_str()] {
        assert!(CompletionState::create(
            STATE_ID,
            REVISION,
            &snapshot(text),
            &catalog(&["foo"]),
            QueryOrigin::FreshTypedAt,
        )
        .is_none());
    }

    for origin in [
        QueryOrigin::Paste,
        QueryOrigin::HistoryRecall,
        QueryOrigin::WholeDraftReplacement,
        QueryOrigin::Clear,
        QueryOrigin::CaretOnly,
        QueryOrigin::CompletionAcceptance,
        QueryOrigin::OutsideEdit,
    ] {
        assert!(CompletionState::create(
            STATE_ID,
            REVISION,
            &snapshot("@foo"),
            &catalog(&["foo"]),
            origin,
        )
        .is_none());
    }
}

#[test]
fn active_selection_suppresses_detection_and_creation() {
    let mut draft = snapshot("@foo");
    draft.selection_active = true;
    assert!(active_query(&draft).is_none());
    assert!(CompletionState::create(
        STATE_ID,
        REVISION,
        &draft,
        &catalog(&["foo"]),
        QueryOrigin::FreshTypedAt,
    )
    .is_none());
}

// Filtering, deterministic ranking and navigation.

#[test]
fn every_term_must_match_ascii_case_insensitively_in_any_order() {
    let catalog = catalog(&["code-review", "review-code", "code-format", "other"]);
    let query = parse_query("@REVIEW\\ code").expect("query");
    assert_eq!(
        names(&filter_candidates(&query, &catalog)),
        ["code-review", "review-code"]
    );

    let reversed = parse_query("@code\\ REVIEW").expect("query");
    assert_eq!(
        names(&filter_candidates(&reversed, &catalog)),
        ["code-review", "review-code"]
    );
    assert!(filter_candidates(&parse_query("@missing").expect("query"), &catalog).is_empty());
}

#[test]
fn non_ascii_terms_do_not_match_skill_names() {
    let catalog = catalog(&["code-review", "café"]);
    assert!(filter_candidates(&parse_query("@é").expect("query"), &catalog).is_empty());
    assert!(filter_candidates(&parse_query("@🦀").expect("query"), &catalog).is_empty());
    assert!(filter_candidates(&parse_query("@café").expect("query"), &catalog).is_empty());
}

#[test]
fn exact_full_name_is_first_then_case_insensitive_name_and_verbatim_tie_break() {
    let catalog = catalog(&["Code", "code", "code-review", "Code-review", "alpha"]);
    let bare = parse_query("@").expect("bare query");
    assert_eq!(
        names(&filter_candidates(&bare, &catalog)),
        ["alpha", "Code", "code", "Code-review", "code-review"]
    );

    let exact = parse_query("@code").expect("exact query");
    let candidates = filter_candidates(&exact, &catalog);
    assert_eq!(
        names(&candidates),
        ["Code", "code", "Code-review", "code-review"]
    );
    assert!(candidates[0].rank.exact_full_name());
    assert!(candidates[1].rank.exact_full_name());
    assert!(!candidates[2].rank.exact_full_name());
    assert_eq!(candidates[0].insertion, "skill Code");
}

#[test]
fn bare_at_returns_the_whole_catalog_in_stable_deterministic_order() {
    let catalog = catalog(&["zeta", "alpha", "middle"]);
    let first = filter_candidates(&parse_query("@").expect("query"), &catalog);
    let second = filter_candidates(&parse_query("@").expect("query"), &catalog);
    assert_eq!(names(&first), ["alpha", "middle", "zeta"]);
    assert_eq!(first, second);
}

#[test]
fn candidates_carry_single_line_metadata_and_exact_insertion() {
    let skills = BTreeMap::from([(
        "code-review".to_string(),
        EligibleSkill::new("code-review", "first line\nsecond\u{0000}line"),
    )]);
    let catalog = SkillCompletionCatalog::from_eligible_skills(skills);
    let candidates = filter_candidates(&parse_query("@code").expect("query"), &catalog);
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].hint, "first line second\\u{0}line");
    assert_eq!(candidates[0].insertion, "skill code-review");
    assert!(!candidates[0].insertion.ends_with(' '));
}

#[test]
fn new_completion_state_selects_first_and_navigation_saturates_without_wrapping() {
    let catalog = catalog(&["alpha", "beta", "gamma"]);
    let mut completion_state = create_completion_state("@", &catalog);
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpha"));
    assert_eq!(completion_state.query.state_id, STATE_ID);
    assert_eq!(
        completion_state.query.catalog_generation,
        catalog.generation()
    );
    assert_eq!(completion_state.query.draft_revision, REVISION);
    assert_eq!(completion_state.query.origin, QueryOrigin::FreshTypedAt);
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);

    completion_state.navigate(-1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpha"));
    completion_state.navigate(1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("beta"));
    completion_state.navigate(1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("gamma"));
    completion_state.navigate(1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("gamma"));
    completion_state.navigate(-1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("beta"));
}

#[test]
fn hidden_parked_suppressed_or_empty_completion_states_do_not_navigate_or_capture() {
    let catalog = catalog(&["alpha", "beta"]);
    let mut completion_state = create_completion_state("@", &catalog);
    completion_state.dismiss();
    completion_state.navigate(1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpha"));
    assert!(completion_state
        .selected_candidate_for_acceptance(true)
        .is_none());
    assert!(!completion_state.can_capture_keys(false));

    assert!(completion_state.rearm_after_edit(REVISION + 1, &snapshot("@"), &catalog));
    completion_state.park();
    completion_state.navigate(1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpha"));
    assert!(!completion_state.can_capture_keys(true));

    assert!(completion_state.restore_parked(REVISION + 1, &snapshot("@"), &catalog, true));
    completion_state.suppress();
    completion_state.navigate(1);
    assert!(!completion_state.can_capture_keys(true));
    assert!(completion_state
        .selected_candidate_for_acceptance(true)
        .is_none());

    assert!(CompletionState::create(
        STATE_ID,
        REVISION,
        &snapshot("@missing"),
        &catalog,
        QueryOrigin::FreshTypedAt,
    )
    .is_none());
}

#[test]
fn visible_geometry_is_required_for_capture_and_acceptance() {
    let catalog = catalog(&["alpha"]);
    let mut completion_state = create_completion_state("@", &catalog);
    assert!(completion_state.can_capture_keys(true));
    assert!(!completion_state.can_capture_keys(false));
    assert!(completion_state
        .selected_candidate_for_acceptance(true)
        .is_some());
    assert!(completion_state
        .selected_candidate_for_acceptance(false)
        .is_none());
    completion_state.dismiss();
    assert!(completion_state
        .selected_candidate_for_acceptance(true)
        .is_none());
}

#[test]
fn scroll_offset_is_clamped_and_keeps_selection_visible() {
    let catalog = catalog(&["a00", "a01", "a02", "a03", "a04", "a05"]);
    let mut completion_state = create_completion_state("@", &catalog);
    completion_state.navigate(5);
    completion_state.reveal_selected(3);
    assert_eq!(completion_state.first_visible_row, 3);
    completion_state.reveal_selected(2);
    assert_eq!(completion_state.first_visible_row, 4);
    completion_state.navigate(-5);
    completion_state.reveal_selected(3);
    assert_eq!(completion_state.first_visible_row, 0);
    completion_state.reveal_selected(0);
    assert_eq!(completion_state.first_visible_row, 0);
}

// Deterministic bounded quote/inline/fenced scanning.

#[test]
fn quoted_spans_exclude_completion_and_closed_quotes_allow_it() {
    assert!(parse_query("\"@review").is_none());
    assert!(parse_query("'@review").is_none());
    assert!(parse_query("\"before @review").is_none());
    assert!(parse_query("\"before\" @review").is_some());
    assert!(parse_query("'before' @review").is_some());
    assert!(parse_query("\"double ' @review").is_none());
    assert!(parse_query("'single \" @review").is_none());
    assert!(
        parse_query("\"` @review").is_none(),
        "backtick inside quote is content"
    );
    assert!(
        parse_query("`@review\"").is_none(),
        "quote inside inline code is content"
    );
}

#[test]
fn escaped_quote_does_not_close_and_apostrophes_inside_words_do_not_open() {
    assert!(parse_query("\"before\\\" @review").is_none());
    assert!(parse_query("\"before\\\"\" @review").is_some());
    assert!(parse_query("don't @review").is_some());
    assert!(parse_query("users' @review").is_some());
    assert!(parse_query("'quoted' @review").is_some());
    assert!(parse_query("'quoted @review").is_none());
}

#[test]
fn inline_code_requires_an_identical_length_closing_run_and_can_cross_lines() {
    assert!(parse_query("`@review").is_none());
    assert!(parse_query("``@review").is_none());
    assert!(parse_query("`` `@review").is_none());
    assert!(parse_query("``code`` @review").is_some());
    assert!(parse_query("``code` @review").is_none());
    assert!(parse_query("`code`` @review").is_none());
    assert!(parse_query("`code`` ` @review").is_some());
    assert!(parse_query("`code\nmore @review").is_none());
    assert!(parse_query("`code\nmore` @review").is_some());
    assert!(parse_query("```@review").is_none(), "fence at line start");
}

#[test]
fn fences_use_matching_character_sufficient_length_and_whitespace_only_close() {
    assert!(parse_query("```\n@review").is_none());
    assert!(parse_query("   ~~~\n@review").is_none());
    assert!(
        parse_query("    ~~~\n@review").is_some(),
        "four spaces is not a fence"
    );
    assert!(
        parse_query("    ```\n@review").is_none(),
        "four-space backticks are inline code"
    );
    assert!(parse_query("```\ncode\n```\n@review").is_some());
    assert!(
        parse_query("````\ncode\n```\n@review").is_none(),
        "short close does not close"
    );
    assert!(parse_query("````\ncode\n`````  \n@review").is_some());
    assert!(
        parse_query("```\ncode\n~~~\n@review").is_none(),
        "different delimiter"
    );
    assert!(parse_query("```\ncode\n``` trailing\n@review").is_none());
    assert!(
        parse_query("\"```\n@review").is_none(),
        "quote takes precedence"
    );
    assert!(parse_query("\"```\" @review").is_some());
}

#[test]
fn delimiter_precedence_is_deterministic() {
    assert!(parse_query("`@code` @review").is_some());
    assert!(parse_query("\" `@review \"").is_none());
    assert!(parse_query("\"`code`\" @review").is_some());
    assert!(parse_query("`\"quoted\"` @review").is_some());
    assert!(
        parse_query("before ~~~\n@review").is_some(),
        "fence only opens at line start"
    );
}

#[test]
fn scanner_prefix_bound_is_fixed_and_fail_closed() {
    assert_eq!(CONTEXT_SCAN_PREFIX_SCALARS, 4_096);

    let below = format!("{}\n@review", "a".repeat(CONTEXT_SCAN_PREFIX_SCALARS - 8));
    assert!(parse_query(&below).is_some());

    let over = format!("{}\n@review", "a".repeat(CONTEXT_SCAN_PREFIX_SCALARS - 7));
    assert!(
        parse_query(&over).is_none(),
        "4,097 scalars exceed the fixed prefix"
    );

    let above = format!("{}\n@review", "a".repeat(CONTEXT_SCAN_PREFIX_SCALARS));
    assert!(
        parse_query(&above).is_none(),
        "over-budget input cannot establish state"
    );

    let old_open_quote = format!("\"{}\n@review", "a".repeat(CONTEXT_SCAN_PREFIX_SCALARS));
    assert!(parse_query(&old_open_quote).is_none());

    let old_closed_quote = format!(
        "\"old\" {}\n@review",
        "a".repeat(CONTEXT_SCAN_PREFIX_SCALARS)
    );
    assert!(
        parse_query(&old_closed_quote).is_none(),
        "fixed prefix cannot be assumed safe"
    );
}

#[test]
fn collapsed_marker_intersection_is_rejected_without_expanding_markers() {
    let marker = "[Pasted text #1: 2 lines, 1,001 chars]";
    let text = format!("before {marker} @review");
    let mut draft = snapshot(&text);
    let marker_start = "before ".chars().count();
    draft.marker_ranges.push(range(
        position(0, marker_start),
        position(0, marker_start + marker.chars().count()),
    ));
    assert!(
        active_query(&draft).is_some(),
        "adjacent token does not intersect"
    );

    let mut intersecting = snapshot(&format!("before {marker}@review"));
    intersecting.marker_ranges.push(range(
        position(0, marker_start),
        position(0, marker_start + marker.chars().count() + 1),
    ));
    assert!(active_query(&intersecting).is_none());
}

// Dismissal, rearm, parking, suppression and reconciliation.

#[test]
fn dismissal_is_hidden_and_unchanged_input_stays_dismissed() {
    let catalog = catalog(&["alpha", "alpine"]);
    let mut completion_state = create_completion_state("@al", &catalog);
    completion_state.dismiss();
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);
    assert!(completion_state.query.dismissed);
    assert!(!completion_state.query.caret_away);

    completion_state.reconcile_unchanged(REVISION, &snapshot("@al"), &catalog);
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);
    assert!(completion_state.query.dismissed);
}

#[test]
fn edit_inside_rearms_and_reselects_first() {
    let catalog = catalog(&["alpha", "alpine", "beta"]);
    let mut completion_state = create_completion_state("@al", &catalog);
    completion_state.navigate(1);
    completion_state.dismiss();
    assert!(completion_state.rearm_after_edit(REVISION + 1, &snapshot("@alp"), &catalog));
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);
    assert!(!completion_state.query.dismissed);
    assert!(!completion_state.query.caret_away);
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpha"));
}

#[test]
fn dismissed_caret_away_and_back_rearms_only_with_unchanged_token() {
    let catalog = catalog(&["alpha", "alpine"]);
    let mut completion_state = create_completion_state("@al", &catalog);
    completion_state.dismiss();
    assert!(completion_state.caret_leaves(REVISION, &snapshot("@al suffix")));
    assert!(completion_state.query.caret_away);
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);

    assert!(completion_state.reconcile_caret(REVISION, &snapshot("@al"), &catalog));
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);
    assert!(!completion_state.query.dismissed);
    assert!(!completion_state.query.caret_away);

    completion_state.dismiss();
    assert!(completion_state.caret_leaves(REVISION, &snapshot("@al suffix")));
    assert!(!completion_state.reconcile_caret(REVISION + 1, &snapshot("@alp"), &catalog));
    assert!(
        completion_state.query.dismissed,
        "changed token does not use caret rearm"
    );
}

#[test]
fn active_caret_away_and_invalid_or_outside_edits_close_the_create_completion_state() {
    let catalog = catalog(&["alpha"]);
    let mut completion_state = create_completion_state("@al", &catalog);
    assert!(!completion_state.caret_leaves(REVISION, &snapshot("@al suffix")));
    assert!(completion_state.is_closed());

    let mut completion_state = create_completion_state("@al", &catalog);
    completion_state.invalidate();
    assert!(completion_state.is_closed());

    let mut completion_state = create_completion_state("@al", &catalog);
    assert!(!completion_state.rearm_after_edit(REVISION + 1, &snapshot("plain"), &catalog));
    assert!(completion_state.is_closed());
}

#[test]
fn parking_preserves_active_and_dismissed_states_on_full_revalidation() {
    let catalog = catalog(&["alpha"]);
    let mut active = create_completion_state("@al", &catalog);
    active.park();
    assert_eq!(active.visibility, CompletionVisibility::Parked);
    assert!(active.restore_parked(REVISION, &snapshot("@al"), &catalog, true));
    assert_eq!(active.visibility, CompletionVisibility::Visible);

    let mut dismissed = create_completion_state("@al", &catalog);
    dismissed.dismiss();
    dismissed.park();
    assert_eq!(dismissed.visibility, CompletionVisibility::Parked);
    assert!(dismissed.query.dismissed);
    assert!(dismissed.restore_parked(REVISION, &snapshot("@al"), &catalog, true));
    assert_eq!(dismissed.visibility, CompletionVisibility::Hidden);
    assert!(dismissed.query.dismissed, "parking never auto-reopens");

    let mut stale = create_completion_state("@al", &catalog);
    stale.park();
    assert!(!stale.restore_parked(REVISION, &snapshot("@al"), &catalog, false));
    assert!(stale.is_closed());
}

#[test]
fn unchanged_dismissed_caret_away_survives_parking_without_reopening() {
    let catalog = catalog(&["alpha"]);
    let mut completion_state = create_completion_state("prefix @al", &catalog);
    completion_state.dismiss();
    let mut away = snapshot("prefix @al");
    away.caret = position(0, 0);
    assert!(completion_state.caret_leaves(REVISION, &away));
    completion_state.park();
    assert!(completion_state.restore_parked(REVISION, &away, &catalog, true));
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);
    assert!(completion_state.query.dismissed);
    assert!(completion_state.query.caret_away);
    assert!(completion_state.reconcile_caret(REVISION, &snapshot("prefix @al"), &catalog));
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);

    for invalidation in ["revision", "token", "selection", "catalog", "root"] {
        let mut completion_state = create_completion_state("prefix @al", &catalog);
        completion_state.dismiss();
        assert!(completion_state.caret_leaves(REVISION, &away));
        completion_state.park();
        let mut changed = away.clone();
        if invalidation == "token" {
            changed.lines[0] = "prefix @ax".into();
        }
        if invalidation == "selection" {
            changed.selection_active = true;
        }
        let other_catalog = self::catalog(&["alpha", "alpine"]);
        assert!(
            !completion_state.restore_parked(
                REVISION + u64::from(invalidation == "revision"),
                &changed,
                if invalidation == "catalog" {
                    &other_catalog
                } else {
                    &catalog
                },
                invalidation != "root",
            ),
            "{invalidation} must invalidate parked dismissed query"
        );
        assert!(completion_state.is_closed());
    }
}

#[test]
fn suppression_is_not_restorable_or_reconciled_into_a_create_completion_state() {
    let catalog = catalog(&["alpha"]);
    let mut completion_state = create_completion_state("@al", &catalog);
    completion_state.suppress();
    assert_eq!(
        completion_state.visibility,
        CompletionVisibility::Suppressed
    );
    assert!(!completion_state.restore_parked(REVISION, &snapshot("@al"), &catalog, true));
    assert_eq!(
        completion_state.visibility,
        CompletionVisibility::Suppressed
    );
    completion_state.reconcile_catalog(REVISION, &snapshot("@al"), &catalog);
    assert_eq!(
        completion_state.visibility,
        CompletionVisibility::Suppressed
    );
}

#[test]
fn catalog_reconciliation_preserves_state_selection_and_dismissal() {
    let original = catalog(&["alpha", "alpine", "beta"]);
    let mut completion_state = create_completion_state("@al", &original);
    completion_state.navigate(1);
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpine"));

    let replacement = catalog(&["alpine", "alpha", "new-al"]);
    completion_state.reconcile_catalog(REVISION, &snapshot("@al"), &replacement);
    assert_eq!(
        completion_state.query.catalog_generation,
        replacement.generation()
    );
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpine"));
    assert_eq!(
        names(&completion_state.candidates),
        ["alpha", "alpine", "new-al"]
    );
    assert_eq!(completion_state.visibility, CompletionVisibility::Visible);

    completion_state.dismiss();
    completion_state.reconcile_catalog(REVISION, &snapshot("@al"), &original);
    assert_eq!(completion_state.visibility, CompletionVisibility::Hidden);
    assert!(completion_state.query.dismissed);

    assert!(completion_state.rearm_after_edit(REVISION, &snapshot("@al"), &original));
    completion_state.park();
    completion_state.reconcile_catalog(REVISION, &snapshot("@al"), &replacement);
    assert_eq!(completion_state.visibility, CompletionVisibility::Parked);
}

#[test]
fn catalog_reconciliation_falls_back_to_first_and_closes_when_empty_or_invalid() {
    let original = catalog(&["alpha", "alpine"]);
    let mut completion_state = create_completion_state("@al", &original);
    completion_state.navigate(1);
    let replacement = catalog(&["alpha", "other"]);
    completion_state.reconcile_catalog(REVISION, &snapshot("@al"), &replacement);
    assert_eq!(completion_state.selected_name.as_deref(), Some("alpha"));

    let empty = SkillCompletionCatalog::from_eligible_skills(BTreeMap::new());
    completion_state.reconcile_catalog(REVISION, &snapshot("@al"), &empty);
    assert!(completion_state.is_closed());

    let mut invalid = create_completion_state("@al", &original);
    invalid.reconcile_catalog(REVISION, &snapshot("@al\\"), &replacement);
    assert!(invalid.is_closed());
}

#[test]
fn acceptance_identity_rejects_stale_revision_range_raw_generation_and_membership() {
    let original = catalog(&["alpha", "alpine"]);
    let completion_state = create_completion_state("@al", &original);
    let draft = snapshot("@al");
    assert!(completion_state
        .acceptance(&draft, &original, REVISION, true)
        .is_some());
    assert!(completion_state
        .acceptance(&draft, &original, REVISION + 1, true)
        .is_none());
    assert!(completion_state
        .acceptance(&snapshot("@alp"), &original, REVISION, true)
        .is_none());
    assert!(completion_state
        .acceptance(&draft, &original, REVISION, false)
        .is_none());

    let replacement = catalog(&["alpha", "alpine"]);
    assert!(completion_state
        .acceptance(&draft, &replacement, REVISION, true)
        .is_none());

    let removed = catalog(&["other"]);
    assert!(completion_state
        .acceptance(&draft, &removed, REVISION, true)
        .is_none());
}

#[test]
fn acceptance_returns_only_the_validated_span_replacement() {
    let catalog = catalog(&["alpha"]);
    let draft = snapshot_with_caret("prefix @al suffix", position(0, 10));
    let completion_state = CompletionState::create(
        STATE_ID,
        REVISION,
        &draft,
        &catalog,
        QueryOrigin::FreshTypedAt,
    )
    .expect("completion state");
    let acceptance = completion_state
        .acceptance(&draft, &catalog, REVISION, true)
        .expect("valid acceptance");
    assert_eq!(acceptance.expected_revision, REVISION);
    assert_eq!(acceptance.expected_range.start, position(0, 7));
    assert_eq!(acceptance.expected_range.end, position(0, 10));
    assert_eq!(acceptance.expected_raw, "@al");
    assert_eq!(acceptance.expected_catalog_generation, catalog.generation());
    assert_eq!(acceptance.candidate_name, "alpha");
    assert_eq!(acceptance.replacement, "skill alpha");
}

// Deterministic generated corpus and bounded scanner work.

#[test]
fn generated_128_candidate_filtering_is_deterministic_and_bounded() {
    let generated = (0..128)
        .map(|index| format!("skill-{index:03}-review"))
        .collect::<Vec<_>>();
    let references = generated.iter().map(String::as_str).collect::<Vec<_>>();
    let catalog = catalog(&references);
    let query = parse_query("@REVIEW\\ 042").expect("query");

    let first = filter_candidates(&query, &catalog);
    assert_eq!(names(&first), ["skill-042-review"]);
    for _ in 0..32 {
        assert_eq!(filter_candidates(&query, &catalog), first);
    }
    assert_eq!(
        filter_candidates(&parse_query("@").expect("bare"), &catalog).len(),
        128
    );
}

#[test]
fn scanner_work_is_bounded_below_at_and_above_the_prefix_limit() {
    for (prefix_scalars, expected_reads) in [
        (
            CONTEXT_SCAN_PREFIX_SCALARS - 9,
            CONTEXT_SCAN_PREFIX_SCALARS - 1,
        ),
        (CONTEXT_SCAN_PREFIX_SCALARS - 8, CONTEXT_SCAN_PREFIX_SCALARS),
        (CONTEXT_SCAN_PREFIX_SCALARS - 7, CONTEXT_SCAN_PREFIX_SCALARS),
        (CONTEXT_SCAN_PREFIX_SCALARS, CONTEXT_SCAN_PREFIX_SCALARS),
        (
            CONTEXT_SCAN_PREFIX_SCALARS + 4_096,
            CONTEXT_SCAN_PREFIX_SCALARS,
        ),
    ] {
        let draft = snapshot(&format!("{}\n@review", "a".repeat(prefix_scalars)));
        let observed_reads = super::super::inline_completion::context_scan_reads_for_test(&draft);
        assert_eq!(observed_reads, expected_reads);
        let eligible = active_query(&draft).is_some();
        assert_eq!(eligible, prefix_scalars <= CONTEXT_SCAN_PREFIX_SCALARS - 8);
    }

    let mut over_budget_line = snapshot(&format!("{}@review", "a".repeat(100_000)));
    over_budget_line.caret = position(0, 100_007);
    assert_eq!(
        super::super::inline_completion::context_scan_reads_for_test(&over_budget_line),
        CONTEXT_SCAN_PREFIX_SCALARS,
        "a long caret line is not counted before rejection"
    );
    assert!(active_query(&over_budget_line).is_none());

    let unicode = snapshot(&format!("{} 🦀\n@review", "🦀".repeat(2_000)));
    assert_eq!(
        super::super::inline_completion::context_scan_reads_for_test(&unicode),
        2_010,
        "the observer counts Unicode scalars, not UTF-8 bytes"
    );
    assert!(active_query(&unicode).is_some());
}
