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

use std::time::Duration;

use futures::FutureExt;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::{Section, Tool, ToolCall, ToolCallResult, ToolError};
use crate::agent::blackboard::wake::{WaitInterrupt, WaitOutcome, WaitRequest};
use crate::agent::blackboard::Blackboard;
use crate::sandbox::{ApprovalCheck, ApprovalVerdict};

/// Seconds added to the wait so the generic tool timeout never fires first.
const TIMEOUT_MARGIN_SECS: u64 = 30;

#[derive(Debug, Clone, JsonSchema, Deserialize)]
pub struct BoardWaitArgs {
    /// Wait for a new revision of exactly this key. Give exactly one of `key`,
    /// `prefix` or `keys`.
    #[serde(default)]
    pub key: Option<String>,
    /// Wait for a new revision of any key starting with this literal string.
    #[serde(default)]
    pub prefix: Option<String>,
    /// Wait for a new revision of any of these keys (at most 64).
    #[serde(default)]
    pub keys: Option<Vec<String>>,
    /// With no cursor, return an already-final entry or wait until one becomes
    /// `done` or `failed`. With a cursor, require a later final revision.
    #[serde(default)]
    pub until_final: bool,
    /// Wake for matching changes strictly after this board revision, including
    /// changes that happened before this call started.
    #[serde(default)]
    pub since_revision: Option<u64>,
    /// Longest wait in seconds; defaults to the profile's default and is
    /// capped at the profile's maximum.
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    /// Always set this when waiting for a result from a specific subagent: pass
    /// the `run_id` returned by `spawn_subagent`. The wait then also ends when
    /// that run has ended for any reason, even before this call. Without it, a
    /// subagent that ends without writing the key leaves you waiting for the
    /// full timeout.
    #[serde(default)]
    pub until_run_ended: Option<String>,
}

/// The wait length in seconds: the request or the default, at least one
/// second and at most `max_seconds`.
pub fn effective_timeout_seconds(
    requested: Option<u64>,
    default_seconds: u64,
    max_seconds: u64,
) -> u64 {
    requested.unwrap_or(default_seconds).clamp(1, max_seconds)
}

/// Suspends the calling agent, without model requests, until another agent
/// changes the shared board.
pub struct BoardWaitTool {
    board: Blackboard,
    interrupt: WaitInterrupt,
    default_seconds: u64,
    max_seconds: u64,
}

impl BoardWaitTool {
    pub const NAME: &'static str = "board_wait";
    const APPROVAL_RULE: &'static str = "board_wait.default";

    pub fn new(
        board: Blackboard,
        interrupt: WaitInterrupt,
        default_seconds: u64,
        max_seconds: u64,
    ) -> Self {
        BoardWaitTool {
            board,
            interrupt,
            default_seconds,
            max_seconds,
        }
    }
}

pub struct BoardWaitCall {
    id: Uuid,
    raw_arguments: Value,
    board: Blackboard,
    interrupt: WaitInterrupt,
    default_seconds: u64,
    max_seconds: u64,
}

impl BoardWaitCall {
    fn effective_seconds(&self) -> u64 {
        let requested = self
            .raw_arguments
            .get("timeout_seconds")
            .and_then(Value::as_u64);
        effective_timeout_seconds(requested, self.default_seconds, self.max_seconds)
    }
}

fn parse_watch_run(run_id: Option<&str>) -> Result<Option<Uuid>, String> {
    run_id
        .map(|text| {
            Uuid::parse_str(text)
                .map_err(|_| format!("`until_run_ended` '{text}' is not a run_id (UUID)"))
        })
        .transpose()
}

#[derive(Debug)]
struct BoardWaitOutcome {
    result: String,
    outcome: &'static str,
    revision: u64,
    sections: Vec<Section>,
}

impl ToolCallResult for BoardWaitOutcome {
    fn text(&self) -> String {
        self.result.clone()
    }

    fn display_text(&self) -> Option<String> {
        None
    }

    fn display_summary(&self) -> Vec<(String, String)> {
        vec![
            ("outcome".to_string(), self.outcome.to_string()),
            ("revision".to_string(), self.revision.to_string()),
        ]
    }

    fn content_sections(&self) -> Vec<Section> {
        self.sections.clone()
    }
}

fn outcome_json(outcome: &WaitOutcome) -> Value {
    let mut result = serde_json::json!({ "outcome": outcome.as_str() });
    match outcome {
        WaitOutcome::Revision {
            entries,
            deleted_keys,
        } => {
            result["entries"] = entries.iter().map(|entry| entry.to_json()).collect();
            if !deleted_keys.is_empty() {
                result["deleted_keys"] = serde_json::json!(deleted_keys);
            }
        }
        WaitOutcome::Deleted { keys } => {
            result["deleted_keys"] = serde_json::json!(keys);
        }
        WaitOutcome::WriterEnded { run_id, reason }
        | WaitOutcome::ClaimantEnded { run_id, reason }
        | WaitOutcome::WatchedRunEnded { run_id, reason } => {
            result["ended_run"] = serde_json::json!({
                "run_id": run_id.to_string(),
                "reason": reason.as_str(),
            });
        }
        WaitOutcome::MessageReceived => {
            result["reason"] = "a message was received; other agents keep running".into();
        }
        WaitOutcome::RootCancelled => {
            result["reason"] = "the root agent ended or was cancelled".into();
        }
        WaitOutcome::Timeout => {
            result["reason"] = "the timeout elapsed without a matching change".into();
        }
    }
    result
}

impl Tool for BoardWaitTool {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn description(&self) -> &str {
        "Wait for other agents: suspends you without model requests until the shared board \
         changes, instead of polling `board_read` or `get_subagent_status`. Pointless without \
         subagents. When waiting for a result from a specific subagent, ALWAYS also pass its \
         `run_id` (from `spawn_subagent`) as `until_run_ended`: a subagent that already ended \
         without writing the key would otherwise keep you waiting until the timeout. \
         Give exactly one of `key`, `prefix` or `keys` (up to 64 keys). With \
         `until_final` and no cursor, an already done or failed entry returns immediately. \
         Use a shared key prefix or `keys` to follow several agents. \
         Pass `since_revision` from `board_read` or a prior wait to catch matching changes \
         after that revision, including changes before this wait. With a cursor, `until_final` \
         requires a newer done or failed entry. Reuse the returned `revision` to wait again. \
         A result can include both `entries` and `deleted_keys`; handle both before advancing. \
         A last writer's failure or cancellation wakes only if it occurs after the wait starts. \
         `until_run_ended` also wakes when that run ends for any reason, even before this call; \
         board changes still take precedence. Also wakes when a waited key is deleted, when the claimant of an in_progress entry \
         ends, when you receive a message, when the root \
         agent is cancelled, or at `timeout_seconds`. A key that does not exist yet wakes the \
         wait once created. Result: {\"outcome\":\"revision\"|\"deleted\"|\"writer_ended\"|\
         \"claimant_ended\"|\"watched_run_ended\"|\"message_received\"|\"root_cancelled\"|\"timeout\",\
         \"revision\",\"entries\"?,\"deleted_keys\"?,\"ended_run\"?,\"reason\"?}. Returned entry text is \
         markdown."
    }

    fn input_schema(&self) -> schemars::Schema {
        crate::agent::tools::tool_schema_for::<BoardWaitArgs>()
    }

    fn validate_args(&self, arguments: &Value) -> Result<(), String> {
        super::validate_args_with_schema(&self.input_schema(), arguments)?;
        let args: BoardWaitArgs =
            serde_json::from_value(arguments.clone()).map_err(|error| error.to_string())?;
        parse_watch_run(args.until_run_ended.as_deref())?;
        WaitRequest::new(args.key, args.prefix, args.keys, args.until_final)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn needs_approval(&self, _arguments: &Value) -> ApprovalCheck {
        ApprovalCheck::tool(ApprovalVerdict::AutoApproved, Self::APPROVAL_RULE)
    }

    fn user_abortable(&self) -> bool {
        true
    }

    fn grant_subjects(&self, _arguments: &Value) -> crate::grants::GrantSubjects {
        crate::grants::GrantSubjects::Single(crate::grants::GrantSubject::Unconditional)
    }

    fn is_default_argument(&self, key: &str, value: &Value) -> bool {
        key == "until_final" && value.as_bool() == Some(false)
    }

    fn non_default_redacted_arguments(&self, arguments: &Value) -> Vec<(String, Value)> {
        self.non_default_arguments(arguments)
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect()
    }

    fn timeout_secs(&self) -> u64 {
        self.max_seconds + TIMEOUT_MARGIN_SECS
    }

    fn create_call(&self, id: Uuid, arguments: Value) -> Box<dyn ToolCall> {
        Box::new(BoardWaitCall {
            id,
            raw_arguments: arguments,
            board: self.board.clone(),
            interrupt: self.interrupt.clone(),
            default_seconds: self.default_seconds,
            max_seconds: self.max_seconds,
        })
    }
}

impl ToolCall for BoardWaitCall {
    fn id(&self) -> Uuid {
        self.id
    }

    fn name(&self) -> &str {
        BoardWaitTool::NAME
    }

    fn arguments(&self) -> &Value {
        &self.raw_arguments
    }

    fn timeout_secs(&self) -> u64 {
        self.effective_seconds() + TIMEOUT_MARGIN_SECS
    }

    fn user_abortable(&self) -> bool {
        true
    }

    fn argument_order(&self, key: &str) -> usize {
        self.as_tool().argument_order(key)
    }

    fn is_default_argument(&self, key: &str, value: &Value) -> bool {
        key == "until_final" && value.as_bool() == Some(false)
    }

    fn non_default_redacted_arguments(&self) -> Vec<(String, Value)> {
        self.as_tool()
            .non_default_redacted_arguments(&self.raw_arguments)
    }

    fn run(
        self: Box<Self>,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
        async move {
            let failed = |message: String| ToolError::failed(BoardWaitTool::NAME, message);
            let args: BoardWaitArgs = serde_json::from_value(self.raw_arguments.clone())
                .map_err(|error| failed(error.to_string()))?;
            let mut request = WaitRequest::new(args.key, args.prefix, args.keys, args.until_final)
                .map_err(|error| failed(error.to_string()))?;
            request.since_revision = args.since_revision;
            request.watch_run = parse_watch_run(args.until_run_ended.as_deref()).map_err(failed)?;
            let timeout = Duration::from_secs(self.effective_seconds());
            let result = self
                .board
                .wait_with_revision(&request, timeout, &self.interrupt)
                .await;
            let mut body = outcome_json(&result.outcome);
            body["revision"] = result.revision.into();
            let sections = match &result.outcome {
                WaitOutcome::Revision { entries, .. } => {
                    super::board_read::entry_text_sections(entries)
                }
                _ => vec![],
            };
            Ok(Box::new(BoardWaitOutcome {
                result: body.to_string(),
                outcome: result.outcome.as_str(),
                revision: result.revision,
                sections,
            }) as Box<dyn ToolCallResult>)
        }
        .boxed()
    }
}

impl BoardWaitCall {
    fn as_tool(&self) -> BoardWaitTool {
        BoardWaitTool::new(
            self.board.clone(),
            self.interrupt.clone(),
            self.default_seconds,
            self.max_seconds,
        )
    }
}
