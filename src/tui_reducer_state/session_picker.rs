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

//! Pure state for the root-session picker.

use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionAction {
    #[default]
    Resume,
    Clone,
    Delete,
}

impl SessionAction {
    /// Buttons in display and tab order.
    pub const ALL: [Self; 3] = [Self::Resume, Self::Clone, Self::Delete];

    pub fn label(self) -> &'static str {
        match self {
            Self::Resume => "Resume",
            Self::Clone => "Clone",
            Self::Delete => "Delete",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionChoice {
    pub session_id: Uuid,
    pub title: String,
    pub last_used_at: String,
    /// Number of user messages in the root session.
    pub user_turns: usize,
    /// Tool calls of the root session and all its subagents, most used first.
    pub tool_call_counts: Vec<(String, usize)>,
    /// Entries on the board when the session ended.
    pub board_entry_count: usize,
    /// Board entries still open or in progress.
    pub board_unfinished_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPickerPhase {
    Loading,
    Ready,
    Preparing,
    Deleting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPicker {
    pub identity: Uuid,
    pub choices: Vec<SessionChoice>,
    pub selected: usize,
    pub action: SessionAction,
    pub phase: SessionPickerPhase,
    pub error: Option<String>,
}

impl SessionPicker {
    pub fn loading() -> Self {
        Self {
            identity: Uuid::new_v4(),
            choices: Vec::new(),
            selected: 0,
            action: SessionAction::Resume,
            phase: SessionPickerPhase::Loading,
            error: None,
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(delta)
            .min(self.choices.len().saturating_sub(1));
    }

    /// Focus the next (or previous) button, wrapping around.
    pub fn cycle_action(&mut self, backwards: bool) {
        let count = SessionAction::ALL.len();
        let index = SessionAction::ALL
            .iter()
            .position(|action| *action == self.action)
            .unwrap_or_default();
        let next = if backwards {
            (index + count - 1) % count
        } else {
            (index + 1) % count
        };
        self.action = SessionAction::ALL[next];
    }

    /// Drop a deleted session from the list, keeping the selection in range.
    pub fn remove_choice(&mut self, session_id: Uuid) {
        self.choices
            .retain(|choice| choice.session_id != session_id);
        self.selected = self.selected.min(self.choices.len().saturating_sub(1));
    }

    pub fn selected(&self) -> Option<&SessionChoice> {
        self.choices.get(self.selected)
    }

    pub fn status(&self) -> String {
        match self.phase {
            SessionPickerPhase::Loading => "Loading sessions...".into(),
            SessionPickerPhase::Preparing => match self.action {
                SessionAction::Resume => "Resuming...".into(),
                SessionAction::Clone => "Cloning...".into(),
                SessionAction::Delete => "Deleting...".into(),
            },
            SessionPickerPhase::Deleting => "Deleting...".into(),
            SessionPickerPhase::Ready => self.error.clone().unwrap_or_else(|| {
                if self.choices.is_empty() {
                    "No other root sessions.".into()
                } else {
                    String::new()
                }
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_saturates_and_empty_picker_has_no_selection() {
        let mut picker = SessionPicker::loading();
        picker.move_selection(isize::MAX);
        assert_eq!(picker.selected, 0);
        assert!(picker.selected().is_none());
        picker.phase = SessionPickerPhase::Ready;
        assert_eq!(picker.status(), "No other root sessions.");
        picker.choices = (0..3)
            .map(|index| SessionChoice {
                session_id: Uuid::from_u128(index),
                title: "Untitled".into(),
                last_used_at: "date".into(),
                ..Default::default()
            })
            .collect();
        picker.move_selection(isize::MAX);
        assert_eq!(picker.selected, 2);
        picker.move_selection(isize::MIN);
        assert_eq!(picker.selected, 0);
        assert!(picker.status().is_empty());
    }

    #[test]
    fn status_tracks_operation_and_retains_failures() {
        let mut picker = SessionPicker::loading();
        assert_eq!(picker.status(), "Loading sessions...");
        picker.phase = SessionPickerPhase::Preparing;
        assert_eq!(picker.status(), "Resuming...");
        picker.action = SessionAction::Clone;
        assert_eq!(picker.status(), "Cloning...");
        picker.phase = SessionPickerPhase::Ready;
        picker.error = Some("Clone failed".into());
        assert_eq!(picker.status(), "Clone failed");
        assert_ne!(picker.identity, SessionPicker::loading().identity);
        assert_eq!(SessionPicker::loading().action, SessionAction::Resume);
    }

    #[test]
    fn button_focus_cycles() {
        let mut picker = SessionPicker::loading();
        picker.cycle_action(false);
        assert_eq!(picker.action, SessionAction::Clone);
        picker.cycle_action(false);
        assert_eq!(picker.action, SessionAction::Delete);
        picker.cycle_action(false);
        assert_eq!(picker.action, SessionAction::Resume);
        picker.cycle_action(true);
        assert_eq!(picker.action, SessionAction::Delete);
    }

    #[test]
    fn removing_a_choice_keeps_selection_in_range() {
        let mut picker = SessionPicker::loading();
        picker.choices = (0..3)
            .map(|index| SessionChoice {
                session_id: Uuid::from_u128(index),
                title: "Untitled".into(),
                last_used_at: "date".into(),
                ..Default::default()
            })
            .collect();
        picker.selected = 2;
        picker.remove_choice(Uuid::from_u128(2));
        assert_eq!(picker.selected, 1);
        picker.remove_choice(Uuid::from_u128(0));
        picker.remove_choice(Uuid::from_u128(1));
        assert_eq!(picker.selected, 0);
        assert!(picker.choices.is_empty());
    }
}
