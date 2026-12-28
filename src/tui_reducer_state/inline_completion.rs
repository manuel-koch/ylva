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

//! Pure query and completion-state behavior for inline completion.

use crate::skills::policy::{CatalogGeneration, SkillCompletionCatalog};

pub const MAX_QUERY_SCALARS: usize = 256;
pub const MAX_QUERY_TERMS: usize = 16;
/// Maximum visible Unicode scalars examined immediately before the caret.
/// If reliable quote/code state cannot be established in this prefix, the
/// query fails closed rather than guessing that the context is eligible.
pub const CONTEXT_SCAN_PREFIX_SCALARS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogicalDraftPosition {
    pub row: usize,
    pub column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LogicalDraftRange {
    pub start: LogicalDraftPosition,
    pub end: LogicalDraftPosition,
}

impl LogicalDraftRange {
    fn intersects(self, other: Self) -> bool {
        self.start.row == other.start.row
            && self.end.row == other.end.row
            && self.start.column < other.end.column
            && other.start.column < self.end.column
    }
}

/// Visible logical draft input. Paste bodies are never present here: collapsed
/// markers are represented only by their visible marker ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSnapshot {
    pub lines: Vec<String>,
    pub caret: LogicalDraftPosition,
    pub marker_ranges: Vec<LogicalDraftRange>,
    pub selection_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawReferenceQuery {
    pub range: LogicalDraftRange,
    pub raw: String,
    pub terms: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryOrigin {
    FreshTypedAt,
    Paste,
    HistoryRecall,
    WholeDraftReplacement,
    Clear,
    CaretOnly,
    CompletionAcceptance,
    OutsideEdit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveReferenceQuery {
    pub state_id: u64,
    pub catalog_generation: CatalogGeneration,
    pub draft_revision: u64,
    pub range: LogicalDraftRange,
    pub raw: String,
    pub terms: Vec<String>,
    pub origin: QueryOrigin,
    pub dismissed: bool,
    pub caret_away: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CandidateRank {
    exact: bool,
}

impl CandidateRank {
    pub fn exact_full_name(self) -> bool {
        self.exact
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionCandidate {
    pub name: String,
    pub hint: String,
    pub insertion: String,
    pub rank: CandidateRank,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionVisibility {
    Hidden,
    Visible,
    Parked,
    Suppressed,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftPreservationContract {
    pub expected_revision: u64,
    pub expected_range: LogicalDraftRange,
    pub expected_raw: String,
    pub expected_catalog_generation: CatalogGeneration,
    pub candidate_name: String,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionState {
    pub query: ActiveReferenceQuery,
    pub candidates: Vec<CompletionCandidate>,
    pub selected_name: Option<String>,
    pub first_visible_row: usize,
    pub visibility: CompletionVisibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextState {
    Normal,
    SingleQuote,
    DoubleQuote,
    InlineCode(usize),
    FencedCode(u8, usize),
}

#[derive(Debug, Clone, Copy)]
struct ScanResult {
    eligible: bool,
}
pub fn active_query(draft: &DraftSnapshot) -> Option<RawReferenceQuery> {
    if draft.selection_active {
        return None;
    }
    let line = draft.lines.get(draft.caret.row)?;
    let prefix = bounded_scalar_prefix(line, draft.caret.column, CONTEXT_SCAN_PREFIX_SCALARS)?;
    let raw_start = token_start(prefix)?;
    let raw = &prefix[raw_start..];
    let raw_scalars = raw.chars().count();
    if raw_scalars > MAX_QUERY_SCALARS {
        return None;
    }
    let query_range = LogicalDraftRange {
        start: LogicalDraftPosition {
            row: draft.caret.row,
            column: draft.caret.column - raw_scalars,
        },
        end: draft.caret,
    };
    if draft
        .marker_ranges
        .iter()
        .any(|marker| query_range.intersects(*marker))
    {
        return None;
    }
    if !context_eligible(draft).eligible {
        return None;
    }
    let terms = decode_terms(&raw[1..])?;
    Some(RawReferenceQuery {
        range: query_range,
        raw: raw.to_string(),
        terms,
    })
}

fn pending_escaped_space(draft: &DraftSnapshot) -> Option<(LogicalDraftRange, String)> {
    let line = draft.lines.get(draft.caret.row)?;
    let prefix = bounded_scalar_prefix(line, draft.caret.column, CONTEXT_SCAN_PREFIX_SCALARS)?;
    if !prefix.ends_with('\\') {
        return None;
    }
    let mut with_space = draft.clone();
    with_space.lines[draft.caret.row].insert(prefix.len(), ' ');
    with_space.caret.column += 1;
    let query = active_query(&with_space)?;
    Some((
        LogicalDraftRange {
            start: query.range.start,
            end: draft.caret,
        },
        query.raw.strip_suffix(' ')?.to_owned(),
    ))
}

fn scalar_prefix(line: &str, column: usize) -> Option<&str> {
    bounded_scalar_prefix(line, column, CONTEXT_SCAN_PREFIX_SCALARS)
}

fn bounded_scalar_prefix(line: &str, column: usize, limit: usize) -> Option<&str> {
    if column > limit {
        return None;
    }
    let mut scalars = 0;
    for (byte_index, character) in line.char_indices() {
        if scalars == column {
            return Some(&line[..byte_index]);
        }
        if scalars == limit {
            return None;
        }
        scalars += 1;
        if scalars == column {
            return Some(&line[..byte_index + character.len_utf8()]);
        }
    }
    (scalars == column).then_some(line)
}

fn token_start(prefix: &str) -> Option<usize> {
    let mut characters = prefix.char_indices().rev().peekable();
    while let Some((byte_index, character)) = characters.next() {
        if character == '@' {
            let boundary_ok = characters
                .peek()
                .is_none_or(|(_, previous)| previous.is_whitespace());
            return boundary_ok.then_some(byte_index);
        }
        if character.is_whitespace() && !is_escaped(prefix, byte_index) {
            return None;
        }
    }
    None
}

fn is_escaped(text: &str, byte_index: usize) -> bool {
    let backslashes = text[..byte_index]
        .chars()
        .rev()
        .take_while(|character| *character == '\\')
        .count();
    backslashes % 2 == 1
}

fn decode_terms(raw: &str) -> Option<Vec<String>> {
    let mut terms = Vec::new();
    let mut current = String::new();
    let mut nonempty_term_count = 0;
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => match characters.next()? {
                ' ' => push_term(&mut terms, &mut current, &mut nonempty_term_count)?,
                '\\' => current.push('\\'),
                _ => return None,
            },
            character => current.push(character),
        }
    }
    push_term(&mut terms, &mut current, &mut nonempty_term_count)?;
    Some(terms)
}

fn push_term(
    terms: &mut Vec<String>,
    current: &mut String,
    nonempty_term_count: &mut usize,
) -> Option<()> {
    if !current.is_empty() {
        *nonempty_term_count += 1;
        if *nonempty_term_count > MAX_QUERY_TERMS {
            return None;
        }
        if !terms.iter().any(|term| term.eq_ignore_ascii_case(current)) {
            terms.push(std::mem::take(current));
        }
        current.clear();
    }
    Some(())
}

pub fn filter_candidates(
    query: &RawReferenceQuery,
    catalog: &SkillCompletionCatalog,
) -> Vec<CompletionCandidate> {
    let mut candidates = catalog
        .skills()
        .values()
        .filter(|skill| {
            query.terms.iter().all(|term| {
                term.is_ascii()
                    && skill
                        .name()
                        .to_ascii_lowercase()
                        .contains(&term.to_ascii_lowercase())
            })
        })
        .map(|skill| CompletionCandidate {
            name: skill.name().to_string(),
            hint: single_line_hint(skill.description()),
            insertion: format!("skill {}", skill.name()),
            rank: CandidateRank {
                exact: query.terms.len() == 1 && query.terms[0].eq_ignore_ascii_case(skill.name()),
            },
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| {
        right
            .rank
            .exact
            .cmp(&left.rank.exact)
            .then_with(|| {
                left.name
                    .to_ascii_lowercase()
                    .cmp(&right.name.to_ascii_lowercase())
            })
            .then_with(|| left.name.cmp(&right.name))
    });
    candidates
}

fn single_line_hint(description: &str) -> String {
    let flattened = description
        .chars()
        .map(|character| {
            if character.is_whitespace() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    crate::skills::terminal_safe(&flattened)
        .split(' ')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl CompletionState {
    pub fn create(
        state_id: u64,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
        origin: QueryOrigin,
    ) -> Option<Self> {
        if origin != QueryOrigin::FreshTypedAt {
            return None;
        }
        let raw = active_query(draft)?;
        let candidates = filter_candidates(&raw, catalog);
        if candidates.is_empty() {
            return None;
        }
        let selected_name = candidates.first().map(|candidate| candidate.name.clone());
        Some(Self {
            query: ActiveReferenceQuery {
                state_id,
                catalog_generation: catalog.generation(),
                draft_revision,
                range: raw.range,
                raw: raw.raw,
                terms: raw.terms,
                origin,
                dismissed: false,
                caret_away: false,
            },
            candidates,
            selected_name,
            first_visible_row: 0,
            visibility: CompletionVisibility::Visible,
        })
    }

    pub fn is_closed(&self) -> bool {
        self.visibility == CompletionVisibility::Closed
    }

    pub fn invalidate(&mut self) {
        self.visibility = CompletionVisibility::Closed;
        self.candidates.clear();
        self.selected_name = None;
    }

    pub fn dismiss(&mut self) {
        if matches!(
            self.visibility,
            CompletionVisibility::Visible | CompletionVisibility::Hidden
        ) {
            self.query.dismissed = true;
            self.query.caret_away = false;
            self.visibility = CompletionVisibility::Hidden;
        }
    }

    pub fn park(&mut self) {
        if matches!(
            self.visibility,
            CompletionVisibility::Visible | CompletionVisibility::Hidden
        ) {
            self.visibility = CompletionVisibility::Parked;
        }
    }

    pub fn suppress(&mut self) {
        if !self.is_closed() {
            self.visibility = CompletionVisibility::Suppressed;
        }
    }

    pub fn can_capture_keys(&self, geometry_usable: bool) -> bool {
        geometry_usable
            && self.visibility == CompletionVisibility::Visible
            && !self.query.dismissed
            && !self.candidates.is_empty()
            && self.selected_name.is_some()
    }

    pub fn selected_candidate_for_acceptance(
        &self,
        geometry_usable: bool,
    ) -> Option<&CompletionCandidate> {
        self.can_capture_keys(geometry_usable)
            .then(|| self.selected_candidate())
            .flatten()
    }

    fn selected_candidate(&self) -> Option<&CompletionCandidate> {
        let selected = self.selected_name.as_deref()?;
        self.candidates
            .iter()
            .find(|candidate| candidate.name == selected)
    }

    pub fn navigate(&mut self, delta: isize) {
        if self.visibility != CompletionVisibility::Visible || self.query.dismissed {
            return;
        }
        let Some(selected) = self.selected_name.as_deref() else {
            return;
        };
        let Some(index) = self
            .candidates
            .iter()
            .position(|candidate| candidate.name == selected)
        else {
            return;
        };
        let next = if delta.is_negative() {
            index.saturating_sub(delta.unsigned_abs())
        } else {
            index
                .saturating_add(delta as usize)
                .min(self.candidates.len().saturating_sub(1))
        };
        self.selected_name = self
            .candidates
            .get(next)
            .map(|candidate| candidate.name.clone());
    }

    pub fn reveal_selected(&mut self, visible_rows: usize) {
        if visible_rows == 0 {
            self.first_visible_row = 0;
            return;
        }
        let Some(selected) = self.selected_name.as_deref() else {
            return;
        };
        let Some(index) = self
            .candidates
            .iter()
            .position(|candidate| candidate.name == selected)
        else {
            return;
        };
        if index < self.first_visible_row {
            self.first_visible_row = index;
        } else if index >= self.first_visible_row + visible_rows {
            self.first_visible_row = index + 1 - visible_rows;
        }
        self.first_visible_row = self
            .first_visible_row
            .min(self.candidates.len().saturating_sub(visible_rows));
    }

    fn pending_escape_matches(
        &self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
    ) -> bool {
        !self.query.dismissed
            && self.candidates.is_empty()
            && self.query.draft_revision == draft_revision
            && self.query.catalog_generation == catalog.generation()
            && pending_escaped_space(draft)
                .is_some_and(|(range, raw)| range == self.query.range && raw == self.query.raw)
    }

    fn dismissed_away_matches(
        &self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
    ) -> bool {
        if !self.query.dismissed || !self.query.caret_away {
            return false;
        }
        let mut original_caret_draft = draft.clone();
        original_caret_draft.caret = self.query.range.end;
        self.identity_matches(draft_revision, &original_caret_draft, catalog)
    }

    pub fn reconcile_unchanged(
        &mut self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
    ) -> bool {
        if self.is_closed() || self.visibility == CompletionVisibility::Suppressed {
            return false;
        }
        if self.visibility == CompletionVisibility::Hidden
            && self.pending_escape_matches(draft_revision, draft, catalog)
        {
            return true;
        }
        if self.visibility == CompletionVisibility::Hidden
            && self.dismissed_away_matches(draft_revision, draft, catalog)
        {
            return true;
        }
        if !self.identity_matches(draft_revision, draft, catalog) {
            self.invalidate();
            return false;
        }
        true
    }

    pub fn rearm_after_edit(
        &mut self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
    ) -> bool {
        if self.is_closed() || self.visibility == CompletionVisibility::Suppressed {
            return false;
        }
        let Some(raw) = active_query(draft) else {
            // A typed trailing backslash is temporarily invalid, but may become
            // the supported escaped space on the next keystroke. Keep its
            // provenance without exposing a popup or capturing any keys.
            if let Some((range, raw)) = pending_escaped_space(draft) {
                if range.start != self.query.range.start {
                    self.invalidate();
                    return false;
                }
                self.query.draft_revision = draft_revision;
                self.query.range = range;
                self.query.raw = raw;
                self.query.dismissed = false;
                self.query.caret_away = false;
                self.candidates.clear();
                self.selected_name = None;
                self.visibility = CompletionVisibility::Hidden;
                return true;
            }
            self.invalidate();
            return false;
        };
        let candidates = filter_candidates(&raw, catalog);
        self.query.draft_revision = draft_revision;
        self.query.catalog_generation = catalog.generation();
        self.query.range = raw.range;
        self.query.raw = raw.raw;
        self.query.terms = raw.terms;
        self.query.dismissed = false;
        self.query.caret_away = false;
        self.candidates = candidates;
        self.selected_name = self
            .candidates
            .first()
            .map(|candidate| candidate.name.clone());
        self.first_visible_row = 0;
        self.visibility = if self.visibility == CompletionVisibility::Parked {
            CompletionVisibility::Parked
        } else if self.candidates.is_empty() {
            CompletionVisibility::Hidden
        } else {
            CompletionVisibility::Visible
        };
        true
    }

    pub fn caret_leaves(&mut self, draft_revision: u64, draft: &DraftSnapshot) -> bool {
        if self.is_closed() || self.visibility == CompletionVisibility::Suppressed {
            return false;
        }
        let caret_inside = draft.caret.row == self.query.range.start.row
            && draft.caret.column >= self.query.range.start.column
            && draft.caret.column <= self.query.range.end.column;
        if caret_inside {
            return true;
        }
        if self.query.dismissed {
            self.query.caret_away = true;
            self.query.draft_revision = draft_revision;
            self.visibility = if self.visibility == CompletionVisibility::Parked {
                CompletionVisibility::Parked
            } else {
                CompletionVisibility::Hidden
            };
            true
        } else {
            self.invalidate();
            false
        }
    }

    pub fn reconcile_caret(
        &mut self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
    ) -> bool {
        if !self.query.dismissed || !self.query.caret_away {
            return self.reconcile_unchanged(draft_revision, draft, catalog);
        }
        let unchanged = self.identity_matches(draft_revision, draft, catalog);
        if unchanged {
            self.query.dismissed = false;
            self.query.caret_away = false;
            self.visibility = if self.visibility == CompletionVisibility::Parked {
                CompletionVisibility::Parked
            } else {
                CompletionVisibility::Visible
            };
            true
        } else {
            // A changed token is handled as an edit by the driver, not as a
            // caret-away/back rearm. Keep dismissal until that edit arrives.
            self.query.caret_away = false;
            false
        }
    }

    pub fn restore_parked(
        &mut self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
        root_view_eligible: bool,
    ) -> bool {
        if self.visibility != CompletionVisibility::Parked {
            return false;
        }
        if root_view_eligible
            && (self.pending_escape_matches(draft_revision, draft, catalog)
                || self.dismissed_away_matches(draft_revision, draft, catalog))
        {
            self.visibility = CompletionVisibility::Hidden;
            return true;
        }
        if !root_view_eligible || !self.identity_matches(draft_revision, draft, catalog) {
            self.invalidate();
            return false;
        }
        self.visibility = if self.query.dismissed || self.candidates.is_empty() {
            CompletionVisibility::Hidden
        } else {
            CompletionVisibility::Visible
        };
        true
    }

    pub fn reconcile_catalog(
        &mut self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
    ) -> bool {
        if self.is_closed() || self.visibility == CompletionVisibility::Suppressed {
            return false;
        }
        if active_query(draft).is_none() {
            self.invalidate();
            return false;
        }
        let previous_visibility = self.visibility;
        let previous_dismissal = self.query.dismissed;
        let retained_selection = self.selected_name.clone();
        if !self.rearm_after_edit(draft_revision, draft, catalog) {
            return false;
        }
        if self.candidates.is_empty() {
            self.invalidate();
            return false;
        }
        self.visibility = previous_visibility;
        self.query.dismissed = previous_dismissal;
        if let Some(selected) = retained_selection {
            if self
                .candidates
                .iter()
                .any(|candidate| candidate.name == selected)
            {
                self.selected_name = Some(selected);
            }
        }
        true
    }

    pub fn acceptance(
        &self,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
        draft_revision: u64,
        geometry_usable: bool,
    ) -> Option<DraftPreservationContract> {
        let candidate = self.selected_candidate_for_acceptance(geometry_usable)?;
        if !self.identity_matches(draft_revision, draft, catalog)
            || !catalog.skills().contains_key(&candidate.name)
        {
            return None;
        }
        let raw = active_query(draft)?;
        if raw.range != self.query.range
            || raw.raw != self.query.raw
            || filter_candidates(&raw, catalog)
                .iter()
                .all(|current| current.name != candidate.name)
        {
            return None;
        }
        Some(DraftPreservationContract {
            expected_revision: draft_revision,
            expected_range: self.query.range,
            expected_raw: self.query.raw.clone(),
            expected_catalog_generation: catalog.generation(),
            candidate_name: candidate.name.clone(),
            replacement: candidate.insertion.clone(),
        })
    }

    fn identity_matches(
        &self,
        draft_revision: u64,
        draft: &DraftSnapshot,
        catalog: &SkillCompletionCatalog,
    ) -> bool {
        if self.query.origin != QueryOrigin::FreshTypedAt
            || self.query.draft_revision != draft_revision
            || self.query.catalog_generation != catalog.generation()
            || draft.selection_active
            || draft.caret != self.query.range.end
        {
            return false;
        }
        let Some(line) = draft.lines.get(draft.caret.row) else {
            return false;
        };
        let Some(prefix) = scalar_prefix(line, draft.caret.column) else {
            return false;
        };
        let raw_start = prefix
            .len()
            .checked_sub(self.query.raw.len())
            .filter(|start| prefix.is_char_boundary(*start));
        raw_start.is_some_and(|start| {
            prefix[start..] == self.query.raw
                && active_query(draft).is_some_and(|query| {
                    query.range == self.query.range && query.raw == self.query.raw
                })
        })
    }
}

fn context_eligible(draft: &DraftSnapshot) -> ScanResult {
    context_eligible_impl(draft, |_| {})
}

fn context_eligible_impl<F>(draft: &DraftSnapshot, mut observe: F) -> ScanResult
where
    F: FnMut(char),
{
    if draft.caret.row >= draft.lines.len() {
        return ScanResult { eligible: false };
    }

    // Append no more than the fixed prefix immediately before the caret. The
    // first attempted scalar beyond the budget fails closed immediately, so
    // neither a long caret line nor earlier rows are fully built or counted.
    // Caret validity is established by the same bounded walk, not a separate
    // whole-line count.
    let mut flat = String::new();
    let mut scalars = 0;
    let mut caret_valid = false;
    'rows: for (row, line) in draft.lines.iter().enumerate() {
        if row > draft.caret.row {
            break;
        }
        if row > 0 {
            scalars += 1;
            if scalars > CONTEXT_SCAN_PREFIX_SCALARS {
                return ScanResult { eligible: false };
            }
            observe('\n');
            flat.push('\n');
        }
        let mut column = 0;
        for character in line.chars() {
            if row == draft.caret.row && column == draft.caret.column {
                caret_valid = true;
                break 'rows;
            }
            scalars += 1;
            if scalars > CONTEXT_SCAN_PREFIX_SCALARS {
                return ScanResult { eligible: false };
            }
            observe(character);
            flat.push(character);
            column += 1;
        }
        if row == draft.caret.row {
            caret_valid = column == draft.caret.column;
            break;
        }
    }
    if !caret_valid {
        return ScanResult { eligible: false };
    }

    let characters = flat.char_indices().collect::<Vec<_>>();
    let mut state = ContextState::Normal;
    let mut index = 0;
    let mut line_start = true;
    let mut line_prefix_spaces = 0;
    while index < characters.len() {
        let (byte_index, character) = characters[index];
        match state {
            ContextState::Normal => match character {
                '\n' => {
                    line_start = true;
                    line_prefix_spaces = 0;
                    index += 1;
                }
                ' ' if line_start && line_prefix_spaces < 4 => {
                    line_prefix_spaces += 1;
                    index += 1;
                }
                '\'' if line_start || index == 0 || characters[index - 1].1.is_whitespace() => {
                    state = ContextState::SingleQuote;
                    line_start = false;
                    index += 1;
                }
                '"' => {
                    state = ContextState::DoubleQuote;
                    line_start = false;
                    index += 1;
                }
                '`' | '~' => {
                    let delimiter = character;
                    let run = delimiter_run(&characters, index, delimiter);
                    if line_start && line_prefix_spaces <= 3 && run >= 3 {
                        state = ContextState::FencedCode(delimiter as u8, run);
                    } else if delimiter == '`' {
                        state = ContextState::InlineCode(run);
                    } else {
                        // Tildes have no inline-code meaning. Treat this run
                        // as ordinary text rather than leaving Normal state
                        // with no delimiter state to close it.
                        state = ContextState::Normal;
                    }
                    line_start = false;
                    index += run;
                }
                _ => {
                    line_start = false;
                    index += 1;
                }
            },
            ContextState::SingleQuote => {
                if character == '\''
                    && !is_escaped(&flat, byte_index)
                    && characters
                        .get(index + 1)
                        .is_none_or(|(_, next)| next.is_whitespace())
                {
                    state = ContextState::Normal;
                }
                update_line_start(character, &mut line_start, &mut line_prefix_spaces);
                index += 1;
            }
            ContextState::DoubleQuote => {
                if character == '"' && !is_escaped(&flat, byte_index) {
                    state = ContextState::Normal;
                }
                update_line_start(character, &mut line_start, &mut line_prefix_spaces);
                index += 1;
            }
            ContextState::InlineCode(opening_run) => {
                if character == '`' {
                    let closing_run = delimiter_run(&characters, index, '`');
                    if closing_run == opening_run {
                        state = ContextState::Normal;
                    }
                    index += closing_run;
                } else {
                    index += 1;
                }
                update_line_start(character, &mut line_start, &mut line_prefix_spaces);
            }
            ContextState::FencedCode(delimiter, opening_run) => {
                if line_start && character == delimiter as char {
                    let closing_run = delimiter_run(&characters, index, delimiter as char);
                    let suffix_start = index + closing_run;
                    let suffix_end = characters[suffix_start..]
                        .iter()
                        .position(|(_, character)| *character == '\n')
                        .map(|offset| suffix_start + offset)
                        .unwrap_or(characters.len());
                    let whitespace_only = characters[suffix_start..suffix_end]
                        .iter()
                        .all(|(_, character)| character.is_whitespace());
                    if closing_run >= opening_run && whitespace_only {
                        state = ContextState::Normal;
                        index = suffix_end;
                        line_start = false;
                        continue;
                    }
                }
                update_line_start(character, &mut line_start, &mut line_prefix_spaces);
                index += 1;
            }
        }
    }

    ScanResult {
        eligible: matches!(state, ContextState::Normal),
    }
}

fn delimiter_run(characters: &[(usize, char)], start: usize, delimiter: char) -> usize {
    characters[start..]
        .iter()
        .take_while(|(_, character)| *character == delimiter)
        .count()
}

fn update_line_start(character: char, line_start: &mut bool, line_prefix_spaces: &mut usize) {
    if character == '\n' {
        *line_start = true;
        *line_prefix_spaces = 0;
    } else {
        *line_start = false;
    }
}

#[cfg(test)]
pub(crate) fn context_scan_reads_for_test(draft: &DraftSnapshot) -> usize {
    let mut reads = 0;
    context_eligible_impl(draft, |_| reads += 1);
    reads
}
