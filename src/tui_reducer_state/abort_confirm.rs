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

//! Confirmation prompt for aborting one exact running tool call.

use uuid::Uuid;

use super::{AppState, ChatEntry, Effect, ToolCallState};

/// The button with keyboard focus in the abort confirmation prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbortConfirmFocus {
    Abort,
    Back,
}

/// State of the abort confirmation prompt.
///
/// The id and tool name are captured when the prompt opens and are never
/// re-resolved from whichever call happens to be running when the user confirms.
/// `saved_draft` is the input text moved out of the textarea while the reason is typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbortConfirmState {
    pub id: Uuid,
    pub saved_draft: String,
    pub focus: AbortConfirmFocus,
    pub tool_name: String,
}

impl AppState {
    /// Whether the exact call id still has a running bubble in any transcript.
    pub fn tool_bubble_is_running(&self, id: Uuid) -> bool {
        fn is_running(entries: &[ChatEntry], id: Uuid) -> bool {
            entries.iter().any(|entry| {
                matches!(
                    entry,
                    ChatEntry::ToolBubble { id: entry_id, state, .. }
                        if *entry_id == id && matches!(state.as_ref(), ToolCallState::Running { .. })
                )
            })
        }
        is_running(&self.chat_entries, id)
            || self
                .subagent_conversations
                .values()
                .any(|conversation| is_running(&conversation.messages, id))
    }

    /// Open the prompt for `id`, moving the current draft out of the input.
    /// Returns `false` for a stale or already-finished call, or while another
    /// lower-region prompt is visible. The tool name is resolved from that
    /// exact call and retained with the prompt state.
    pub fn open_abort_confirm(&mut self, id: Uuid, saved_draft: String) -> bool {
        let Some(tool_name) = self
            .chat_entries
            .iter()
            .chain(
                self.subagent_conversations
                    .values()
                    .flat_map(|conversation| conversation.messages.iter()),
            )
            .find_map(|entry| match entry {
                ChatEntry::ToolBubble {
                    id: entry_id,
                    name,
                    state,
                    ..
                } if *entry_id == id && matches!(state.as_ref(), ToolCallState::Running { .. }) => {
                    Some(name.clone())
                }
                _ => None,
            })
        else {
            return false;
        };
        if self.prompt_is_visible() {
            return false;
        }
        self.abort_confirm = Some(AbortConfirmState {
            id,
            saved_draft,
            focus: AbortConfirmFocus::Abort,
            tool_name: tool_name.clone(),
        });
        tracing::info!(
            tool_call_id = %id,
            tool = %tool_name,
            action = "opened",
            "abort tool confirmation"
        );
        true
    }

    /// Close the prompt and return its state so the caller can restore the draft.
    pub fn close_abort_confirm(&mut self) -> Option<AbortConfirmState> {
        self.abort_confirm.take()
    }

    /// Close the prompt only when `id` is the call it was opened for.
    pub fn close_abort_confirm_for(&mut self, id: Uuid) -> Option<AbortConfirmState> {
        if self
            .abort_confirm
            .as_ref()
            .is_some_and(|dialog| dialog.id == id)
        {
            self.close_abort_confirm()
        } else {
            None
        }
    }

    pub fn cycle_abort_confirm_focus(&mut self) {
        if let Some(dialog) = self.abort_confirm.as_mut() {
            dialog.focus = match dialog.focus {
                AbortConfirmFocus::Abort => AbortConfirmFocus::Back,
                AbortConfirmFocus::Back => AbortConfirmFocus::Abort,
            };
        }
    }

    /// Close without aborting and restore the saved draft. A queued prompt is
    /// shown before the draft restoration effect is executed by the Driver.
    pub fn cancel_abort_confirm(&mut self) -> Vec<Effect> {
        let Some(dialog) = self.close_abort_confirm() else {
            return vec![];
        };
        tracing::info!(
            tool_call_id = %dialog.id,
            tool = %dialog.tool_name,
            action = "back",
            "abort tool confirmation"
        );
        self.resume_deferred_prompt();
        vec![
            Effect::SetInputText(dialog.saved_draft),
            Effect::RestoreSlashOverlay,
        ]
    }

    /// Confirm only while the captured id is still running. A terminal update
    /// may have closed the prompt already; a stale click/keypress emits nothing.
    pub fn confirm_abort_tool(&mut self, reason: String) -> Vec<Effect> {
        let Some(dialog) = self.abort_confirm.clone() else {
            return vec![];
        };
        let id = dialog.id;
        if !self.tool_bubble_is_running(id) {
            self.abort_confirm = None;
            self.resume_deferred_prompt();
            return vec![];
        }
        self.abort_confirm = None;
        tracing::info!(
            tool_call_id = %dialog.id,
            tool = %dialog.tool_name,
            action = "abort",
            "abort tool confirmation"
        );
        self.resume_deferred_prompt();
        vec![
            Effect::AbortTool { id, reason },
            Effect::ClearTextarea,
            Effect::RestoreSlashOverlay,
        ]
    }

    /// A terminal event for the captured call closes the prompt and restores
    /// the draft. Terminal events for every other call leave it untouched.
    pub fn close_abort_confirm_for_terminal(&mut self, id: Uuid) -> Vec<Effect> {
        let Some(dialog) = self.close_abort_confirm_for(id) else {
            return vec![];
        };
        self.resume_deferred_prompt();
        vec![
            Effect::SetInputText(dialog.saved_draft),
            Effect::RestoreSlashOverlay,
        ]
    }
}

#[cfg(test)]
mod logging_tests {
    use super::*;

    fn state_with_running_bash(id: Uuid) -> AppState {
        let mut state = AppState::new();
        state.chat_entries.push(ChatEntry::ToolBubble {
            id,
            name: "bash".to_string(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
                progress_arguments: vec![],
            }),
            collapsed: true,
        });
        state
    }

    #[test]
    fn abort_confirmation_logs_open_abort_and_back_without_reason_text() {
        // Prime the shared callsite and refresh its interest before the
        // assertion capture, following the presenter logging-test workaround.
        crate::test_support::capture_logs(async {
            let id = Uuid::new_v4();
            let mut state = state_with_running_bash(id);
            assert!(state.open_abort_confirm(id, String::new()));
            let _ = state.confirm_abort_tool(String::new());
        });
        tracing::callsite::rebuild_interest_cache();

        let log = crate::test_support::capture_logs(async {
            let abort_id = Uuid::new_v4();
            let mut state = state_with_running_bash(abort_id);
            assert!(state.open_abort_confirm(abort_id, String::new()));
            let _ = state.confirm_abort_tool("SENSITIVE_ABORT_REASON".to_string());

            let back_id = Uuid::new_v4();
            let mut state = state_with_running_bash(back_id);
            assert!(state.open_abort_confirm(back_id, String::new()));
            let _ = state.cancel_abort_confirm();
        });

        assert_eq!(log.matches("abort tool confirmation").count(), 4, "{log}");
        assert!(log.contains("action=\"opened\""), "{log}");
        assert!(log.contains("action=\"abort\""), "{log}");
        assert!(log.contains("action=\"back\""), "{log}");
        assert!(
            !log.contains("SENSITIVE_ABORT_REASON"),
            "reason text must never be logged: {log}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running_bubble(id: Uuid) -> ChatEntry {
        ChatEntry::ToolBubble {
            id,
            name: "bash".to_string(),
            state: Box::new(ToolCallState::Running {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
                progress_arguments: vec![],
            }),
            collapsed: true,
        }
    }

    #[test]
    fn open_and_confirm_target_only_the_exact_running_id() {
        let mut state = AppState::new();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        state.chat_entries.push(running_bubble(first));

        assert!(state.open_abort_confirm(first, "draft".to_string()));
        let prompt = state.abort_confirm.as_ref().expect("prompt opens");
        assert_eq!(prompt.id, first);
        assert_eq!(prompt.tool_name, "bash");
        state.chat_entries.push(running_bubble(second));
        assert_eq!(
            state.abort_confirm.as_ref().map(|prompt| prompt.id),
            Some(first)
        );
        assert!(state.tool_bubble_is_running(first));
        assert!(!state.tool_bubble_is_running(Uuid::new_v4()));

        state.cycle_abort_confirm_focus();
        assert_eq!(
            state.abort_confirm.as_ref().map(|dialog| dialog.focus),
            Some(AbortConfirmFocus::Back)
        );
        let closed = state
            .close_abort_confirm_for(first)
            .expect("matching dialog");
        assert_eq!(closed.saved_draft, "draft");
        assert!(state.abort_confirm.is_none());
    }

    #[test]
    fn stale_or_finished_calls_cannot_open_or_close_another_calls_dialog() {
        let mut state = AppState::new();
        let running = Uuid::new_v4();
        let finished = Uuid::new_v4();
        state.chat_entries.push(running_bubble(running));
        state.chat_entries.push(ChatEntry::ToolBubble {
            id: finished,
            name: "bash".to_string(),
            state: Box::new(ToolCallState::Killed),
            collapsed: true,
        });

        assert!(!state.open_abort_confirm(finished, String::new()));
        assert!(!state.open_abort_confirm(Uuid::new_v4(), String::new()));
        assert!(state.open_abort_confirm(running, String::new()));
        assert!(state.close_abort_confirm_for(finished).is_none());
        assert!(state.abort_confirm.is_some());
    }
}
