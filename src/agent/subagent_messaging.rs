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

//! Inter-agent messaging primitives: the message sent from a subagent to its
//! parent, the link a subagent holds to its parent, message validation and the
//! fixed notice labels shown to the recipient model.

use std::sync::{Arc, Mutex};

use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::agent::AgentMessageSender;
use crate::subagent_manager::SubagentProgress;

/// A message from a subagent to its parent, delivered through the parent's
/// `SubagentManager` channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentMessage {
    /// The run that sent the message.
    pub sender_run_id: Uuid,
    /// The message body, validated against `max_agent_message_bytes`.
    pub text: String,
    /// Whether the sender blocks on a reply: the parent's answer is then
    /// returned as the sender's tool result instead of queued as a notice.
    pub awaiting_reply: bool,
}

/// Shared slot holding the sender half of a pending reply.
pub type PendingReply = Arc<Mutex<Option<oneshot::Sender<String>>>>;

/// What a subagent holds to talk to its parent. Cloned into the
/// `message_parent` tool and the subagent's loop.
#[derive(Debug, Clone)]
pub struct ParentLink {
    pub own_run_id: Uuid,
    pub message_sender: mpsc::Sender<SubagentMessage>,
    /// Set while `message_parent` waits for a reply; consumed by the loop when
    /// the parent's answer arrives.
    pub pending_reply: PendingReply,
    pub progress: SubagentProgress,
}

/// Why a message was refused before delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageValidationError {
    Empty,
    TooLarge {
        size_bytes: usize,
        limit_bytes: usize,
    },
}

impl std::fmt::Display for MessageValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MessageValidationError::Empty => formatter.write_str("message must not be empty"),
            MessageValidationError::TooLarge {
                size_bytes,
                limit_bytes,
            } => write!(
                formatter,
                "message is {size_bytes} bytes, over the max_agent_message_bytes limit of {limit_bytes} bytes; shorten it"
            ),
        }
    }
}

/// Checks `text` is non-blank and within `limit_bytes` UTF-8 bytes. Text is
/// never truncated.
pub fn validate_message(text: &str, limit_bytes: usize) -> Result<(), MessageValidationError> {
    if text.trim().is_empty() {
        return Err(MessageValidationError::Empty);
    }
    if text.len() > limit_bytes {
        return Err(MessageValidationError::TooLarge {
            size_bytes: text.len(),
            limit_bytes,
        });
    }
    Ok(())
}

/// Summary entry on a `message_parent` result that carries the parent's
/// reply; the session listing counts such a result as active parent input.
pub const PARENT_REPLY_SUMMARY: (&str, &str) = ("reply", "received");

/// Notice appended to a subagent's context for a parent message.
pub fn parent_message_notice(text: &str) -> String {
    format!("[Message from your parent agent] {text}")
}

/// Notice appended to a parent's context for a subagent message.
pub fn subagent_message_notice(run_id: Uuid, label: &str, text: &str) -> String {
    format!(
        "[Message from subagent {run_id} ({label})] {text}\n\n\
         (No acknowledgement needed. Use steer_subagent only to answer a question or give new direction.)"
    )
}

/// Notice appended to the recipient's context for a message from `sender`.
pub fn agent_message_notice(sender: &AgentMessageSender, text: &str) -> String {
    match sender {
        AgentMessageSender::Parent => parent_message_notice(text),
        AgentMessageSender::Subagent { run_id, label } => {
            subagent_message_notice(*run_id, label, text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_blank_messages_are_rejected() {
        assert_eq!(validate_message("", 10), Err(MessageValidationError::Empty));
        assert_eq!(
            validate_message(" \n\t", 10),
            Err(MessageValidationError::Empty)
        );
    }

    #[test]
    fn oversized_message_is_rejected_naming_the_limit_and_observed_size() {
        let error = validate_message("abcdef", 5).expect_err("over the limit");
        assert_eq!(
            error,
            MessageValidationError::TooLarge {
                size_bytes: 6,
                limit_bytes: 5
            }
        );
        let text = error.to_string();
        assert!(text.contains("max_agent_message_bytes"), "{text}");
        assert!(text.contains('6') && text.contains('5'), "{text}");
    }

    #[test]
    fn message_at_the_limit_is_accepted() {
        assert_eq!(validate_message("abcde", 5), Ok(()));
    }

    #[test]
    fn limit_counts_utf8_bytes_not_characters() {
        // "äö" is 2 characters but 4 bytes.
        assert_eq!(
            validate_message("äö", 3),
            Err(MessageValidationError::TooLarge {
                size_bytes: 4,
                limit_bytes: 3
            })
        );
        assert_eq!(validate_message("äö", 4), Ok(()));
    }

    #[test]
    fn notices_carry_the_fixed_labels() {
        assert_eq!(
            parent_message_notice("go on"),
            "[Message from your parent agent] go on"
        );
        let run_id = Uuid::nil();
        assert_eq!(
            subagent_message_notice(run_id, "scan repo", "done?"),
            format!(
                "[Message from subagent {run_id} (scan repo)] done?\n\n\
                 (No acknowledgement needed. Use steer_subagent only to answer a question or give new direction.)"
            )
        );
    }
}
