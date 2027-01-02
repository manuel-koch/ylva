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

//! Driver-owned textarea snapshots and completion reconciliation.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui_textarea::{CursorMove, TextArea};

use crate::skills::policy::SkillCompletionCatalog;
use crate::tui_reducer_state::{
    AppState, CompletionState, ConversationView, DraftPreservationContract, DraftSnapshot, Focus,
    LogicalDraftPosition, LogicalDraftRange, QueryOrigin, TuiMode,
};

/// Visible, unexpanded textarea contents at a logical scalar-coordinate caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LogicalDraftSnapshot {
    pub(super) lines: Vec<String>,
    pub(super) cursor: (usize, usize),
    pub(super) selection_active: bool,
}

impl LogicalDraftSnapshot {
    pub(super) fn capture(textarea: &TextArea<'_>) -> Self {
        let cursor = textarea.cursor();
        Self {
            lines: textarea.lines().to_vec(),
            cursor: (cursor.0, cursor.1),
            selection_active: textarea.selection_range().is_some(),
        }
    }

    pub(super) fn text_changed_from(&self, before: &Self) -> bool {
        self.lines != before.lines
    }

    pub(super) fn caret_changed_from(&self, before: &Self) -> bool {
        self.cursor != before.cursor
    }

    fn as_pure_snapshot(&self, marker_ranges: Vec<LogicalDraftRange>) -> DraftSnapshot {
        DraftSnapshot {
            lines: self.lines.clone(),
            caret: LogicalDraftPosition {
                row: self.cursor.0,
                column: self.cursor.1,
            },
            marker_ranges,
            selection_active: self.selection_active,
        }
    }
}

/// The external cause of a textarea mutation, retained separately from text
/// diffs because paste, history and typing can produce identical diffs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MutationProvenance {
    TypedKey,
    Paste,
    History,
    WholeDraftReplacement,
    Clear,
    CaretOnly,
    CompletionAcceptance,
    Domain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ClassifiedMutation {
    pub(super) provenance: MutationProvenance,
    pub(super) text_changed: bool,
    pub(super) caret_changed: bool,
}

pub(super) fn classify_mutation(
    provenance: MutationProvenance,
    before: &LogicalDraftSnapshot,
    after: &LogicalDraftSnapshot,
) -> ClassifiedMutation {
    let text_changed = after.text_changed_from(before);
    let caret_changed =
        after.caret_changed_from(before) || before.selection_active != after.selection_active;
    let provenance = if provenance == MutationProvenance::TypedKey && !text_changed {
        MutationProvenance::CaretOnly
    } else {
        provenance
    };
    ClassifiedMutation {
        provenance,
        text_changed,
        caret_changed,
    }
}

/// Return true only when this key inserted a new `@` at the old caret. This
/// deliberately does not infer freshness from a text diff alone: editing an
/// old pasted or recalled token must not activate completion.
pub(super) fn key_introduced_fresh_at(
    key_event: KeyEvent,
    before: &LogicalDraftSnapshot,
    after: &LogicalDraftSnapshot,
) -> bool {
    if key_event.code != KeyCode::Char('@')
        || key_event
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        || matches!(key_event.kind, KeyEventKind::Release)
        || before.selection_active
        || after.selection_active
        || before.cursor.0 != after.cursor.0
        || after.cursor.1 != before.cursor.1.saturating_add(1)
        || before.lines.len() != after.lines.len()
    {
        return false;
    }
    let row = before.cursor.0;
    let column = before.cursor.1;
    let (Some(before_line), Some(after_line)) = (before.lines.get(row), after.lines.get(row))
    else {
        return false;
    };
    if before
        .lines
        .iter()
        .enumerate()
        .any(|(index, line)| index != row && after.lines.get(index) != Some(line))
    {
        return false;
    }
    let Some((byte_offset, character)) = after_line.char_indices().nth(column) else {
        return false;
    };
    if character != '@' {
        return false;
    }
    let mut without_inserted_at = after_line.clone();
    without_inserted_at.remove(byte_offset);
    without_inserted_at == *before_line
}

fn marker_ranges(state: &AppState, lines: &[String], query_row: usize) -> Vec<LogicalDraftRange> {
    let Some(line) = lines.get(query_row) else {
        return Vec::new();
    };
    marker_ranges_on_line(state, line, query_row)
}

fn marker_ranges_on_line(state: &AppState, line: &str, query_row: usize) -> Vec<LogicalDraftRange> {
    state
        .pasted_blobs
        .visible_marker_ranges(line)
        .into_iter()
        .map(|(start, end)| LogicalDraftRange {
            start: LogicalDraftPosition {
                row: query_row,
                column: start,
            },
            end: LogicalDraftPosition {
                row: query_row,
                column: end,
            },
        })
        .collect()
}

pub(super) fn visible_marker_ranges(
    state: &AppState,
    textarea: &TextArea<'_>,
) -> Vec<LogicalDraftRange> {
    let cursor = textarea.cursor();
    let row = cursor.0;
    textarea
        .lines()
        .get(row)
        .map_or_else(Vec::new, |line| marker_ranges_on_line(state, line, row))
}

pub(crate) fn draft_snapshot(
    textarea: &crate::presenter::TextareaContext,
) -> Option<DraftSnapshot> {
    let (row, column) = textarea.logical_caret?;
    Some(DraftSnapshot {
        lines: textarea.text.split('\n').map(str::to_owned).collect(),
        caret: LogicalDraftPosition { row, column },
        marker_ranges: textarea.marker_ranges.clone(),
        selection_active: textarea.selection_active,
    })
}

fn query_origin(provenance: MutationProvenance) -> QueryOrigin {
    match provenance {
        MutationProvenance::TypedKey => QueryOrigin::FreshTypedAt,
        MutationProvenance::Paste => QueryOrigin::Paste,
        MutationProvenance::History => QueryOrigin::HistoryRecall,
        MutationProvenance::WholeDraftReplacement => QueryOrigin::WholeDraftReplacement,
        MutationProvenance::Clear => QueryOrigin::Clear,
        MutationProvenance::CaretOnly => QueryOrigin::CaretOnly,
        MutationProvenance::CompletionAcceptance => QueryOrigin::CompletionAcceptance,
        MutationProvenance::Domain => QueryOrigin::OutsideEdit,
    }
}

/// Reconcile ephemeral completion from the final post-effect textarea. Only a
/// key that inserted a fresh `@` can create a completion state; caret movement never
/// discovers completion in old text.
pub(super) fn reconcile_completion(
    state: &mut AppState,
    textarea: &TextArea<'_>,
    catalog: &SkillCompletionCatalog,
    before: &LogicalDraftSnapshot,
    provenance: MutationProvenance,
    key_event: Option<KeyEvent>,
) {
    let after = LogicalDraftSnapshot::capture(textarea);
    let mutation = classify_mutation(provenance, before, &after);
    let fresh_at = key_event.is_some_and(|key| key_introduced_fresh_at(key, before, &after));
    tracing::debug!(
        key = ?key_event,
        ?provenance,
        ?mutation,
        fresh_at,
        catalog_len = catalog.skills().len(),
        catalog_generation = format!("{:?}", catalog.generation()),
        cursor_row = after.cursor.0,
        cursor_column = after.cursor.1,
        line_count = after.lines.len(),
        "inline completion reconciliation"
    );
    let completion_identity = state.completion.as_ref().map(|completion| {
        (
            completion.query.state_id,
            completion.query.catalog_generation,
            completion.selected_name.clone(),
        )
    });
    if mutation.text_changed || mutation.caret_changed || !completion_owner_eligible(state) {
        state.inline_completion_drag_start = None;
        state.inline_completion_drag_end = None;
    }
    // The revision identifies draft *text*, not caret movement. Acceptance
    // independently revalidates the caret/range/raw token, so advancing the
    // text revision for arrows would both reject valid acceptance and prevent
    // dismissed caret-away-and-back rearm after two distinct caret revisions.
    let revision = state
        .completion_revision
        .wrapping_add(u64::from(mutation.text_changed));
    state.completion_revision = revision;

    if !matches!(state.active_view, ConversationView::Root) {
        if let Some(completion_state) = state.completion.as_mut() {
            completion_state.suppress();
        }
        state.layout.inline_completion = Default::default();
        return;
    }

    let markers = marker_ranges(state, &after.lines, after.cursor.0);
    let draft = after.as_pure_snapshot(markers);
    let owner_eligible = completion_owner_eligible(state);
    tracing::debug!(
        owner_eligible,
        active_view = ?state.active_view,
        mode = ?state.mode,
        focus = ?state.focus,
        pending_approval_count = state.pending_approval_order.len(),
        grant_dialog_open = state.grant_dialog.is_some(),
        "inline completion ownership"
    );
    let non_fresh_replacement = matches!(
        mutation.provenance,
        MutationProvenance::Paste
            | MutationProvenance::History
            | MutationProvenance::WholeDraftReplacement
            | MutationProvenance::Clear
            | MutationProvenance::CompletionAcceptance
    ) || (mutation.provenance == MutationProvenance::Domain
        && mutation.text_changed);

    if non_fresh_replacement {
        if let Some(completion_state) = state.completion.as_mut() {
            completion_state.invalidate();
        }
        state.completion = None;
        state.layout.inline_completion = Default::default();
        return;
    }

    if let Some(completion_state) = state.completion.as_mut() {
        if completion_state.visibility == crate::tui_reducer_state::CompletionVisibility::Suppressed
        {
            // Returning to the root never blindly restores a suppressed
            // completion state; only a genuinely typed fresh `@` may create a new one.
        } else if completion_state.query.catalog_generation != catalog.generation() {
            completion_state.reconcile_catalog(revision, &draft, catalog);
        } else if after.selection_active {
            completion_state.invalidate();
        } else if completion_state.visibility
            == crate::tui_reducer_state::CompletionVisibility::Parked
        {
            // Parking owns the completion state while a higher-priority input owner is
            // active. Draft/caret changes made by that owner are revalidated
            // together when the owner closes; they must not mutate a parked
            // completion state into a different diagram state in the meantime.
        } else if mutation.text_changed {
            let inside = edit_is_inside_completion(completion_state, before, &after);
            if inside {
                completion_state.rearm_after_edit(revision, &draft, catalog);
            } else {
                completion_state.invalidate();
            }
        } else if mutation.caret_changed {
            if completion_state.query.dismissed {
                let caret_inside = after.cursor.0 == completion_state.query.range.end.row
                    && after.cursor.1 >= completion_state.query.range.start.column
                    && after.cursor.1 <= completion_state.query.range.end.column;
                if caret_inside {
                    completion_state.reconcile_caret(revision, &draft, catalog);
                } else {
                    completion_state.caret_leaves(revision, &draft);
                }
            } else {
                completion_state.caret_leaves(revision, &draft);
            }
        } else if !owner_eligible {
            completion_state.park();
        } else {
            completion_state.reconcile_unchanged(revision, &draft, catalog);
        }
    }

    if state.completion.as_ref().is_none_or(|completion_state| {
        completion_state.is_closed()
            || completion_state.visibility
                == crate::tui_reducer_state::CompletionVisibility::Suppressed
    }) && fresh_at
        && owner_eligible
    {
        let state_id = state.next_completion_state_id;
        state.next_completion_state_id = state_id.wrapping_add(1);
        state.completion = CompletionState::create(
            state_id,
            revision,
            &draft,
            catalog,
            query_origin(mutation.provenance),
        );
        tracing::debug!(
            created = state.completion.is_some(),
            state_id,
            revision,
            "inline completion creation result"
        );
    }

    tracing::debug!(
        completion = ?state.completion.as_ref().map(|completion| {
            (
                completion.query.state_id,
                completion.query.raw.len(),
                completion.candidates.len(),
                completion.visibility,
            )
        }),
        "inline completion reconciliation result"
    );

    if !owner_eligible {
        if let Some(completion_state) = state.completion.as_mut() {
            completion_state.park();
        }
    } else if state.completion.as_ref().is_some_and(|completion_state| {
        completion_state.visibility == crate::tui_reducer_state::CompletionVisibility::Parked
    }) {
        if let Some(completion_state) = state.completion.as_mut() {
            completion_state.restore_parked(revision, &draft, catalog, true);
        }
    }

    if state
        .completion
        .as_ref()
        .is_some_and(CompletionState::is_closed)
    {
        state.completion = None;
    }
    let current_identity = state.completion.as_ref().map(|completion| {
        (
            completion.query.state_id,
            completion.query.catalog_generation,
            completion.selected_name.clone(),
        )
    });
    if current_identity != completion_identity {
        state.inline_completion_drag_start = None;
        state.inline_completion_drag_end = None;
    }
    if mutation.text_changed || mutation.caret_changed || fresh_at {
        state.layout.inline_completion = Default::default();
    }
}

fn edit_is_inside_completion(
    completion: &CompletionState,
    before: &LogicalDraftSnapshot,
    after: &LogicalDraftSnapshot,
) -> bool {
    if before.lines.len() != after.lines.len() || before.cursor.0 != after.cursor.0 {
        return false;
    }
    let row = completion.query.range.start.row;
    if before.cursor.0 != row {
        return false;
    }
    let unchanged_prefix = before
        .lines
        .iter()
        .enumerate()
        .all(|(index, line)| index == row || after.lines.get(index) == Some(line));
    unchanged_prefix
        && before.cursor.1 >= completion.query.range.start.column
        && before.cursor.1 <= completion.query.range.end.column
}

pub(crate) fn completion_owner_eligible(state: &AppState) -> bool {
    matches!(state.active_view, ConversationView::Root)
        && state.history_index.is_none()
        && !state.slash_overlay.is_visible()
        && state.pending_tool_approval().is_none()
        && !matches!(state.focus, Focus::ToolApproval { .. })
        && !matches!(state.mode, TuiMode::ClarifyPending { .. })
        && !matches!(
            state.focus,
            Focus::HelpPopup | Focus::AgentsPopup | Focus::StatusPopup | Focus::BoardPopup
        )
        && state.grant_dialog.is_none()
}

/// Validate every preservation identity before the first textarea mutation.
/// Rejected acceptance leaves text, caret and selection untouched.
pub(super) fn replace_validated_span(
    state: &mut AppState,
    textarea: &mut TextArea<'_>,
    catalog: &SkillCompletionCatalog,
    contract: &DraftPreservationContract,
) -> bool {
    let Some(completion_state) = state.completion.as_ref() else {
        return false;
    };
    if !matches!(state.active_view, ConversationView::Root)
        || !completion_owner_eligible(state)
        || !state
            .layout
            .inline_completion
            .selected_row_is_usable(completion_state.selected_name.as_deref())
        || state.completion_revision != contract.expected_revision
        || completion_state.query.catalog_generation != contract.expected_catalog_generation
        || catalog.generation() != contract.expected_catalog_generation
        || completion_state.query.range != contract.expected_range
        || completion_state.query.raw != contract.expected_raw
        || completion_state.selected_name.as_deref() != Some(contract.candidate_name.as_str())
        || completion_state
            .candidates
            .iter()
            .all(|candidate| candidate.name != contract.candidate_name)
        || catalog.skill(&contract.candidate_name).is_none()
        || contract.replacement != format!("skill {}", contract.candidate_name)
    {
        return false;
    }

    let snapshot = LogicalDraftSnapshot::capture(textarea);
    if snapshot.selection_active
        || snapshot.cursor
            != (
                contract.expected_range.end.row,
                contract.expected_range.end.column,
            )
    {
        return false;
    }
    let Some(line) = snapshot.lines.get(contract.expected_range.start.row) else {
        return false;
    };
    if contract.expected_range.start.row != contract.expected_range.end.row {
        return false;
    }
    let Some(start) = scalar_byte_offset(line, contract.expected_range.start.column) else {
        return false;
    };
    let Some(end) = scalar_byte_offset(line, contract.expected_range.end.column) else {
        return false;
    };
    if start > end || line[start..end] != contract.expected_raw {
        return false;
    }
    let markers = marker_ranges(state, &snapshot.lines, snapshot.cursor.0);
    if !completion_state
        .acceptance(
            &snapshot.as_pure_snapshot(markers),
            catalog,
            contract.expected_revision,
            true,
        )
        .is_some_and(|current| current == *contract)
    {
        return false;
    }

    // All checks precede this first mutation. Work on a clone so an
    // unexpected textarea API failure cannot partially alter the draft.
    // Logical coordinates must not be navigated through the wrapped screen
    // map: acceptance can change that map before the next frame is drawn.
    let mut replacement_textarea = textarea.clone();
    replacement_textarea.cancel_selection();
    if !move_to_logical_position(
        &mut replacement_textarea,
        contract.expected_range.end.row,
        contract.expected_range.end.column,
    ) {
        return false;
    }
    replacement_textarea.start_selection();
    if !move_to_logical_position(
        &mut replacement_textarea,
        contract.expected_range.start.row,
        contract.expected_range.start.column,
    ) {
        return false;
    }
    replacement_textarea.insert_str(&contract.replacement);
    replacement_textarea.cancel_selection();
    *textarea = replacement_textarea;
    state.completion = None;
    state.layout.inline_completion = Default::default();
    true
}

fn scalar_byte_offset(line: &str, column: usize) -> Option<usize> {
    if column == line.chars().count() {
        return Some(line.len());
    }
    line.char_indices().nth(column).map(|(index, _)| index)
}

fn move_to_logical_position(textarea: &mut TextArea<'_>, row: usize, column: usize) -> bool {
    let (Ok(logical_row), Ok(logical_column)) = (u16::try_from(row), u16::try_from(column)) else {
        return false;
    };
    textarea.move_cursor(CursorMove::Jump(logical_row, logical_column));
    textarea.cursor() == (row, column)
}
