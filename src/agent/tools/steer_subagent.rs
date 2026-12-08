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

//! `steer_subagent`: send a message to a running direct subagent.
//!
//! Resolved by the agent loop against its `SubagentManager`;
//! [`SteerSubagentCall::run`] is never invoked.

use futures::FutureExt;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::{
    ContentSection, Section, Tool, ToolCall, ToolCallResult, ToolError, DEFAULT_TOOL_TIMEOUT_SECS,
};
use crate::sandbox::{ApprovalCheck, ApprovalVerdict, DecisionMaker, RuleOrigin};
use crate::subagent_messaging::validate_message;

/// `steer_subagent` arguments.
#[derive(Debug, Clone, JsonSchema, Deserialize)]
pub struct SteerSubagentArgs {
    /// The `run_id` of the direct subagent to message.
    pub run_id: String,
    /// Steering text, or the reply to a subagent that is waiting for one.
    /// Format it with Markdown (lists, `code`, fenced blocks); it is rendered
    /// as Markdown.
    pub message: String,
}

pub struct SteerSubagentTool {
    auto_approve: Option<RuleOrigin>,
    max_message_bytes: usize,
}

impl SteerSubagentTool {
    pub const NAME: &'static str = "steer_subagent";
    const DEFAULT_APPROVAL_RULE: &'static str = "steer_subagent.default";

    pub fn new(auto_approve: bool, max_message_bytes: usize) -> Self {
        Self::with_approval_override(
            auto_approve.then_some(RuleOrigin::Programmatic),
            max_message_bytes,
        )
    }

    pub(super) fn with_approval_override(
        auto_approve: Option<RuleOrigin>,
        max_message_bytes: usize,
    ) -> Self {
        SteerSubagentTool {
            auto_approve,
            max_message_bytes,
        }
    }
}

/// The `message` argument as a content section, so the approval dialog and
/// the tool bubble show what will be sent (body arguments stay out of the
/// title).
pub(super) fn message_content_sections(arguments: &Value) -> Vec<Section> {
    arguments
        .get("message")
        .and_then(Value::as_str)
        .filter(|message| !message.is_empty())
        .map(|message| {
            Section::Content(ContentSection {
                label: Some("Message".to_string()),
                content: message.to_string(),
                file_extension: Some("md".to_string()),
                line_number_offset: None,
            })
        })
        .into_iter()
        .collect()
}

/// Result text for a delivered message; `reply` marks the answer to a
/// subagent that was waiting for one.
pub fn delivered_result(run_id: Uuid, reply: bool) -> String {
    serde_json::json!({
        "status": if reply { "reply_delivered" } else { "delivered" },
        "run_id": run_id.to_string(),
    })
    .to_string()
}

pub struct SteerSubagentCall {
    id: Uuid,
    raw_arguments: Value,
}

impl Tool for SteerSubagentTool {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn description(&self) -> &str {
        "Send a message to one of your running subagents: new instructions, a correction, or \
         the answer to a subagent that is waiting for a reply. The subagent sees it before \
         its next decision; running work is never interrupted. The result only confirms \
         delivery (`delivered`, or `reply_delivered` when it answered a waiting subagent). \
         Use it to answer a question or give new direction, never to acknowledge a message \
         (\"received\", \"thanks\"): a one-way update from a subagent needs no response. \
         Write the message in Markdown, which is rendered for the recipient; it cannot change \
         the subagent's tools or approvals."
    }

    fn input_schema(&self) -> schemars::Schema {
        crate::agent::tools::tool_schema_for::<SteerSubagentArgs>()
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
        DEFAULT_TOOL_TIMEOUT_SECS
    }

    fn create_call(&self, id: Uuid, arguments: Value) -> Box<dyn ToolCall> {
        Box::new(SteerSubagentCall {
            id,
            raw_arguments: arguments,
        })
    }
}

impl ToolCall for SteerSubagentCall {
    fn id(&self) -> Uuid {
        self.id
    }

    fn name(&self) -> &str {
        SteerSubagentTool::NAME
    }

    fn arguments(&self) -> &Value {
        &self.raw_arguments
    }

    fn timeout_secs(&self) -> u64 {
        DEFAULT_TOOL_TIMEOUT_SECS
    }

    fn is_body_argument(&self, key: &str) -> bool {
        key == "message"
    }

    fn pending_content_sections(&self) -> Vec<Section> {
        message_content_sections(&self.raw_arguments)
    }

    fn argument_order(&self, key: &str) -> usize {
        SteerSubagentTool::new(false, usize::MAX).argument_order(key)
    }

    fn non_default_redacted_arguments(&self) -> Vec<(String, Value)> {
        SteerSubagentTool::new(false, usize::MAX)
            .non_default_redacted_arguments(&self.raw_arguments)
    }

    fn run(
        self: Box<Self>,
    ) -> futures::future::BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
        async move {
            Err(ToolError::failed(
                SteerSubagentTool::NAME,
                "steer_subagent must be resolved by the agent loop against its \
                 SubagentManager; it cannot be executed as a standalone tool call",
            ))
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_is_shown_as_a_content_section() {
        let call = SteerSubagentTool::new(false, 100).create_call(
            Uuid::nil(),
            serde_json::json!({"run_id": Uuid::nil().to_string(), "message": "focus on tests"}),
        );
        assert!(matches!(
            call.pending_content_sections().as_slice(),
            [Section::Content(section)] if section.content == "focus on tests"
        ));
    }

    #[test]
    fn schema_requires_run_id_and_message() {
        let tool = SteerSubagentTool::new(false, 100);
        assert_eq!(tool.name(), "steer_subagent");
        let run_id = Uuid::nil().to_string();
        assert!(tool
            .validate_args(&serde_json::json!({"run_id": run_id, "message": "hi"}))
            .is_ok());
        assert!(tool
            .validate_args(&serde_json::json!({"message": "hi"}))
            .is_err());
        assert!(tool
            .validate_args(&serde_json::json!({"run_id": run_id}))
            .is_err());
    }

    #[test]
    fn oversized_or_empty_message_is_rejected_naming_the_limit() {
        let tool = SteerSubagentTool::new(false, 4);
        let run_id = Uuid::nil().to_string();
        let error = tool
            .validate_args(&serde_json::json!({"run_id": run_id, "message": "12345"}))
            .unwrap_err();
        assert!(error.contains("max_agent_message_bytes"), "{error}");
        assert!(tool
            .validate_args(&serde_json::json!({"run_id": run_id, "message": ""}))
            .is_err());
    }

    #[test]
    fn approval_requires_the_user_unless_overridden() {
        let arguments = serde_json::json!({});
        assert_eq!(
            SteerSubagentTool::new(false, 10)
                .needs_approval(&arguments)
                .verdict,
            ApprovalVerdict::UserApprovalRequired
        );
        assert_eq!(
            SteerSubagentTool::new(true, 10)
                .needs_approval(&arguments)
                .verdict,
            ApprovalVerdict::AutoApproved
        );
    }

    #[test]
    fn delivered_result_distinguishes_reply_from_steer() {
        let run_id = Uuid::nil();
        let steer: Value = serde_json::from_str(&delivered_result(run_id, false)).unwrap();
        assert_eq!(steer["status"], "delivered");
        let reply: Value = serde_json::from_str(&delivered_result(run_id, true)).unwrap();
        assert_eq!(reply["status"], "reply_delivered");
        assert_eq!(reply["run_id"], run_id.to_string());
    }
}
