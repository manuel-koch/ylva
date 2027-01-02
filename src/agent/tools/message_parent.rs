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

//! `message_parent`: send a message from a subagent to its parent, optionally
//! waiting for the parent's reply.

use std::time::Duration;

use futures::FutureExt;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::oneshot;
use uuid::Uuid;

use super::{Section, Tool, ToolCall, ToolCallResult, ToolError};
use crate::sandbox::{ApprovalCheck, ApprovalVerdict, DecisionMaker, RuleOrigin};
use crate::subagent_manager::SubagentState;
use crate::subagent_messaging::{validate_message, ParentLink, SubagentMessage};

/// Seconds added to the reply wait so the tool timeout never fires first.
const TIMEOUT_MARGIN_SECS: u64 = 30;

/// `message_parent` arguments.
#[derive(Debug, Clone, JsonSchema, Deserialize)]
pub struct MessageParentArgs {
    /// Feedback, a question or a request for missing information. Format it
    /// with Markdown (lists, `code`, fenced blocks); it is rendered as Markdown.
    pub message: String,
    /// Seconds to wait for the parent's reply. Omit to send one-way.
    #[serde(default)]
    pub wait_for_reply_seconds: Option<u64>,
}

pub struct MessageParentTool {
    link: ParentLink,
    auto_approve: Option<RuleOrigin>,
    max_message_bytes: usize,
    max_reply_wait_seconds: u64,
}

impl MessageParentTool {
    pub const NAME: &'static str = "message_parent";
    const DEFAULT_APPROVAL_RULE: &'static str = "message_parent.default";

    pub(super) fn new(
        link: ParentLink,
        auto_approve: Option<RuleOrigin>,
        max_message_bytes: usize,
        max_reply_wait_seconds: u64,
    ) -> Self {
        MessageParentTool {
            link,
            auto_approve,
            max_message_bytes,
            max_reply_wait_seconds,
        }
    }
}

/// Clears the open reply wait and restores the running state however the
/// tool call ends, including cancellation that drops the future.
struct ReplyWaitGuard {
    link: ParentLink,
}

impl Drop for ReplyWaitGuard {
    fn drop(&mut self) {
        self.link
            .pending_reply
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if self.link.progress.state() == SubagentState::WaitingForReply {
            self.link.progress.set_state(SubagentState::Running);
        }
    }
}

/// The message section, labelled with the reply wait when one was requested.
fn message_sections(arguments: &Value) -> Vec<Section> {
    let wait_seconds = arguments
        .get("wait_for_reply_seconds")
        .and_then(Value::as_u64)
        .filter(|seconds| *seconds > 0);
    let mut sections = super::steer_subagent::message_content_sections(arguments);
    if let (Some(seconds), Some(Section::Content(section))) = (wait_seconds, sections.first_mut()) {
        section.label = Some(format!("Message (waiting up to {seconds}s for a reply)"));
    }
    sections
}

pub struct MessageParentCall {
    id: Uuid,
    raw_arguments: Value,
    link: ParentLink,
    max_reply_wait_seconds: u64,
}

#[derive(Debug)]
struct MessageParentOutcome {
    text: String,
    // The parent's answer, as opposed to a `sent` or `no_reply` status.
    is_reply: bool,
    // Keeps the sent message visible in the finished bubble.
    sections: Vec<Section>,
}

impl ToolCallResult for MessageParentOutcome {
    fn text(&self) -> String {
        self.text.clone()
    }

    fn content_sections(&self) -> Vec<Section> {
        self.sections.clone()
    }

    fn display_summary(&self) -> Vec<(String, String)> {
        if self.is_reply {
            let (key, value) = crate::subagent_messaging::PARENT_REPLY_SUMMARY;
            vec![(key.to_string(), value.to_string())]
        } else {
            Vec::new()
        }
    }
}

impl Tool for MessageParentTool {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn description(&self) -> &str {
        "Send a message to the parent agent that spawned you: feedback, a question, or a \
         request for missing information. Omit `wait_for_reply_seconds` to send one-way and \
         keep working (result: {\"status\":\"sent\"}). Set it to wait that many seconds for \
         the parent's answer, which becomes the tool result; on timeout the result is \
         {\"status\":\"no_reply\",\"waited_seconds\":N} and you should finish with a blocked \
         outcome via agent_finish rather than guess. Durable results belong on the board or in `agent_finish`, not in messages. The parent receives the message as a notice \
         and does not acknowledge it, so only set `wait_for_reply_seconds` when you cannot \
         continue without an answer. Write the message in Markdown, which is rendered for the \
         recipient; it cannot change your tools or approvals."
    }

    fn input_schema(&self) -> schemars::Schema {
        crate::agent::tools::tool_schema_for::<MessageParentArgs>()
    }

    fn validate_args(&self, arguments: &Value) -> Result<(), String> {
        super::validate_args_with_schema(&self.input_schema(), arguments)?;
        let message = arguments
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        validate_message(message, self.max_message_bytes).map_err(|error| error.to_string())
    }

    fn needs_approval(&self, _arguments: &Value) -> ApprovalCheck {
        if let Some(origin) = &self.auto_approve {
            ApprovalCheck::new(
                ApprovalVerdict::AutoApproved,
                DecisionMaker::Tool,
                origin.clone(),
            )
        } else {
            ApprovalCheck::tool(
                ApprovalVerdict::UserApprovalRequired,
                Self::DEFAULT_APPROVAL_RULE,
            )
        }
    }

    fn grant_subjects(&self, _arguments: &Value) -> crate::grants::GrantSubjects {
        crate::grants::GrantSubjects::Single(crate::grants::GrantSubject::Unconditional)
    }

    fn non_default_redacted_arguments(&self, arguments: &Value) -> Vec<(String, Value)> {
        self.non_default_arguments(arguments)
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect()
    }

    fn timeout_secs(&self) -> u64 {
        self.max_reply_wait_seconds + TIMEOUT_MARGIN_SECS
    }

    fn create_call(&self, id: Uuid, arguments: Value) -> Box<dyn ToolCall> {
        Box::new(MessageParentCall {
            id,
            raw_arguments: arguments,
            link: self.link.clone(),
            max_reply_wait_seconds: self.max_reply_wait_seconds,
        })
    }
}

impl MessageParentCall {
    async fn deliver(self) -> Result<Box<dyn ToolCallResult>, ToolError> {
        let args: MessageParentArgs = serde_json::from_value(self.raw_arguments.clone())
            .map_err(|error| ToolError::failed(MessageParentTool::NAME, error.to_string()))?;
        let outcome = |text: String, is_reply: bool| {
            Box::new(MessageParentOutcome {
                text,
                is_reply,
                sections: message_sections(&self.raw_arguments),
            }) as Box<dyn ToolCallResult>
        };
        let wait_seconds = args
            .wait_for_reply_seconds
            .filter(|seconds| *seconds > 0)
            .map(|seconds| seconds.min(self.max_reply_wait_seconds));
        let parent_gone = || {
            ToolError::failed(
                MessageParentTool::NAME,
                "the parent agent is no longer available to receive messages",
            )
        };
        let message = SubagentMessage {
            sender_run_id: self.link.own_run_id,
            text: args.message,
            awaiting_reply: wait_seconds.is_some(),
        };
        let Some(wait_seconds) = wait_seconds else {
            self.link
                .message_sender
                .send(message)
                .await
                .map_err(|_| parent_gone())?;
            return Ok(outcome(
                serde_json::json!({"status": "sent"}).to_string(),
                false,
            ));
        };

        let (reply_sender, reply_receiver) = oneshot::channel::<String>();
        // Open the wait before sending so a fast reply cannot be missed.
        *self
            .link
            .pending_reply
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reply_sender);
        self.link.progress.set_state(SubagentState::WaitingForReply);
        let _guard = ReplyWaitGuard {
            link: self.link.clone(),
        };
        self.link
            .message_sender
            .send(message)
            .await
            .map_err(|_| parent_gone())?;
        match tokio::time::timeout(Duration::from_secs(wait_seconds), reply_receiver).await {
            Ok(Ok(reply)) => Ok(outcome(reply, true)),
            Ok(Err(_)) => Err(parent_gone()),
            Err(_) => Ok(outcome(
                serde_json::json!({"status": "no_reply", "waited_seconds": wait_seconds})
                    .to_string(),
                false,
            )),
        }
    }
}

impl ToolCall for MessageParentCall {
    fn id(&self) -> Uuid {
        self.id
    }

    fn name(&self) -> &str {
        MessageParentTool::NAME
    }

    fn arguments(&self) -> &Value {
        &self.raw_arguments
    }

    fn timeout_secs(&self) -> u64 {
        self.max_reply_wait_seconds + TIMEOUT_MARGIN_SECS
    }

    fn is_body_argument(&self, key: &str) -> bool {
        key == "message"
    }

    fn pending_content_sections(&self) -> Vec<Section> {
        message_sections(&self.raw_arguments)
    }

    fn argument_order(&self, key: &str) -> usize {
        match key {
            "message" => 0,
            // Shown in the message section label; as a title argument it
            // would render as a bare number.
            _ => usize::MAX,
        }
    }

    fn non_default_redacted_arguments(&self) -> Vec<(String, Value)> {
        self.raw_arguments
            .as_object()
            .map(|object| {
                object
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn run(
        self: Box<Self>,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
        async move { (*self).deliver().await }.boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subagent_manager::{SubagentProgress, SubagentRunTiming};
    use tokio::sync::mpsc;

    fn tool_with_receiver(
        max_message_bytes: usize,
        max_wait: u64,
    ) -> (MessageParentTool, mpsc::Receiver<SubagentMessage>) {
        let (message_sender, receiver) = mpsc::channel(4);
        let link = ParentLink {
            own_run_id: Uuid::new_v4(),
            message_sender,
            pending_reply: Default::default(),
            progress: SubagentProgress::new(SubagentRunTiming::default()),
        };
        (
            MessageParentTool::new(link, None, max_message_bytes, max_wait),
            receiver,
        )
    }

    #[test]
    fn the_reply_wait_is_not_a_bare_title_argument_but_labels_the_message() {
        let (tool, _receiver) = tool_with_receiver(100, 60);
        let call = tool.create_call(
            Uuid::nil(),
            serde_json::json!({"message": "hi?", "wait_for_reply_seconds": 5}),
        );
        assert!(call.title_arguments().is_empty());
        assert!(matches!(
            call.pending_content_sections().as_slice(),
            [Section::Content(section)] if section.label.as_deref().is_some_and(|label| label.contains("5s"))
        ));
    }

    #[test]
    fn the_message_is_shown_as_a_content_section() {
        let (tool, _receiver) = tool_with_receiver(100, 5);
        let call = tool.create_call(Uuid::nil(), serde_json::json!({"message": "found it"}));
        assert!(matches!(
            call.pending_content_sections().as_slice(),
            [Section::Content(section)] if section.content == "found it"
        ));
    }

    #[test]
    fn schema_requires_message_and_limits_its_size() {
        let (tool, _receiver) = tool_with_receiver(4, 60);
        assert!(tool
            .validate_args(&serde_json::json!({"message": "abc"}))
            .is_ok());
        assert!(tool.validate_args(&serde_json::json!({})).is_err());
        let error = tool
            .validate_args(&serde_json::json!({"message": "abcde"}))
            .unwrap_err();
        assert!(error.contains("max_agent_message_bytes"), "{error}");
        assert_eq!(tool.timeout_secs(), 60 + TIMEOUT_MARGIN_SECS);
    }

    #[tokio::test]
    async fn one_way_message_is_sent_and_reports_sent() {
        let (tool, mut receiver) = tool_with_receiver(100, 60);
        let call = tool.create_call(Uuid::new_v4(), serde_json::json!({"message": "need help"}));
        let result = call
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .expect("sent");
        assert_eq!(result.text(), "{\"status\":\"sent\"}");
        assert!(result.display_summary().is_empty());
        assert!(matches!(
            result.content_sections().as_slice(),
            [Section::Content(section)] if section.content == "need help"
        ));
        let message = receiver.recv().await.expect("message delivered");
        assert_eq!(message.text, "need help");
        assert!(!message.awaiting_reply);
    }

    #[tokio::test]
    async fn waiting_call_returns_the_reply_and_clears_the_wait() {
        let (tool, mut receiver) = tool_with_receiver(100, 60);
        let link = tool.link.clone();
        let call = tool.create_call(
            Uuid::new_v4(),
            serde_json::json!({"message": "which file?", "wait_for_reply_seconds": 30}),
        );
        let handle = tokio::spawn(call.run(tokio_util::sync::CancellationToken::new()));
        let message = receiver.recv().await.expect("message delivered");
        assert!(message.awaiting_reply);
        assert_eq!(link.progress.state(), SubagentState::WaitingForReply);
        let reply_sender = link
            .pending_reply
            .lock()
            .unwrap()
            .take()
            .expect("an open wait");
        reply_sender.send("use main.rs".to_string()).unwrap();
        let result = handle.await.unwrap().expect("reply");
        assert_eq!(result.text(), "use main.rs");
        assert_eq!(
            result.display_summary(),
            vec![("reply".to_string(), "received".to_string())]
        );
        assert_eq!(link.progress.state(), SubagentState::Running);
        assert!(link.pending_reply.lock().unwrap().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_call_times_out_with_no_reply_capped_by_the_setting() {
        let (tool, mut receiver) = tool_with_receiver(100, 5);
        let link = tool.link.clone();
        let call = tool.create_call(
            Uuid::new_v4(),
            serde_json::json!({"message": "anyone?", "wait_for_reply_seconds": 500}),
        );
        let result = call
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .expect("timeout is a result");
        let value: Value = serde_json::from_str(&result.text()).unwrap();
        assert_eq!(value["status"], "no_reply");
        assert_eq!(value["waited_seconds"], 5);
        assert!(result.display_summary().is_empty());
        assert!(receiver.recv().await.is_some());
        assert!(link.pending_reply.lock().unwrap().is_none());
        assert_ne!(link.progress.state(), SubagentState::WaitingForReply);
        assert!(tool.description().contains("finish with a blocked"));
    }

    #[tokio::test]
    async fn dropping_the_call_future_cleans_up_the_open_wait() {
        let (tool, mut receiver) = tool_with_receiver(100, 60);
        let link = tool.link.clone();
        let call = tool.create_call(
            Uuid::new_v4(),
            serde_json::json!({"message": "hello", "wait_for_reply_seconds": 30}),
        );
        let handle = tokio::spawn(call.run(tokio_util::sync::CancellationToken::new()));
        receiver.recv().await.expect("message delivered");
        handle.abort();
        let _ = handle.await;
        assert!(link.pending_reply.lock().unwrap().is_none());
        assert_eq!(link.progress.state(), SubagentState::Running);
    }

    #[tokio::test]
    async fn missing_parent_is_reported_as_an_error() {
        let (tool, receiver) = tool_with_receiver(100, 60);
        drop(receiver);
        let call = tool.create_call(Uuid::new_v4(), serde_json::json!({"message": "hi"}));
        let error = call
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .expect_err("parent gone");
        assert!(error.to_string().contains("no longer available"), "{error}");
    }
}
