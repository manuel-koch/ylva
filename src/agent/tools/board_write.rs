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

use futures::FutureExt;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::{
    ContentSection, Section, Tool, ToolCall, ToolCallResult, ToolError, DEFAULT_TOOL_TIMEOUT_SECS,
};
use crate::agent::blackboard::{Blackboard, BoardAuthor, BoardKey, BoardOperation, BoardStatus};
use crate::sandbox::{ApprovalCheck, ApprovalVerdict};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, JsonSchema, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardWriteMode {
    /// Replace the entry text, creating the entry when it does not exist.
    #[default]
    Set,
    /// Add `text` to the end of the entry text.
    Append,
    /// Create the entry only when the key does not exist; otherwise the call
    /// is refused and names the holder.
    SetIfAbsent,
    /// Remove the entry; `text` is ignored.
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, JsonSchema, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardWriteStatus {
    /// Work not started; also reopens an entry.
    Open,
    /// Claims an open entry for you; refused when someone else holds it.
    InProgress,
    /// Work finished.
    Done,
    /// Work could not be finished.
    Failed,
}

impl From<BoardWriteStatus> for BoardStatus {
    fn from(status: BoardWriteStatus) -> Self {
        match status {
            BoardWriteStatus::Open => BoardStatus::Open,
            BoardWriteStatus::InProgress => BoardStatus::InProgress,
            BoardWriteStatus::Done => BoardStatus::Done,
            BoardWriteStatus::Failed => BoardStatus::Failed,
        }
    }
}

#[derive(Debug, Clone, JsonSchema, Deserialize)]
pub struct BoardWriteArgs {
    /// Entry key: 1 to 128 characters of letters, digits, '_' and '.'
    /// (case-sensitive), e.g. `plan.api` or `todo.1`.
    pub key: String,
    /// Entry text in markdown, subject to the board's per-entry byte limit.
    /// It is rendered as markdown for the user. Required for `set`, `append` and
    /// `set_if_absent`; ignored for `delete`; optional with `set` when only
    /// `status` changes.
    #[serde(default)]
    pub text: Option<String>,
    /// How to change the entry. Defaults to `set`.
    #[serde(default)]
    pub mode: BoardWriteMode,
    /// Optional status change in the same call. `in_progress` on an open
    /// entry claims it (the root agent may claim too); only the claimant or
    /// the root agent may then change the entry.
    #[serde(default)]
    pub status: Option<BoardWriteStatus>,
}

/// Writes entries of the shared board as one agent.
pub struct BoardWriteTool {
    board: Blackboard,
    author: BoardAuthor,
}

impl BoardWriteTool {
    pub const NAME: &'static str = "board_write";
    const APPROVAL_RULE: &'static str = "board_write.default";

    pub fn new(board: Blackboard, author: BoardAuthor) -> Self {
        BoardWriteTool { board, author }
    }
}

pub struct BoardWriteCall {
    id: Uuid,
    raw_arguments: Value,
    board: Blackboard,
    author: BoardAuthor,
}

/// The `text` argument as a Markdown content section, so the tool bubble
/// shows the entry body instead of a `text=` argument line. A `delete`
/// ignores `text`, so it has no section.
fn text_content_sections(arguments: &Value) -> Vec<Section> {
    if arguments.get("mode").and_then(Value::as_str) == Some("delete") {
        return vec![];
    }
    arguments
        .get("text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(|text| {
            Section::Content(ContentSection {
                label: Some("Text".to_string()),
                content: text.to_string(),
                file_extension: Some("md".to_string()),
                line_number_offset: None,
            })
        })
        .into_iter()
        .collect()
}

#[derive(Debug)]
struct BoardWriteOutcome {
    result: String,
    revision: u64,
    sections: Vec<Section>,
}

impl ToolCallResult for BoardWriteOutcome {
    fn text(&self) -> String {
        self.result.clone()
    }

    fn display_text(&self) -> Option<String> {
        None
    }

    fn display_summary(&self) -> Vec<(String, String)> {
        super::board_read::revision_summary(self.revision)
    }

    fn content_sections(&self) -> Vec<Section> {
        self.sections.clone()
    }
}

impl Tool for BoardWriteTool {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn description(&self) -> &str {
        static DESCRIPTION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        DESCRIPTION.get_or_init(|| {
            format!(
                "Write to the shared notes board: keep personal task notes and todos, record decisions \
                 and findings, and share results with other agents. Entries are keyed, bounded ({} \
                 bytes per entry, {} entries, {} bytes total) and persist for the whole session; \
                 use `board_read` to read them back. `mode` is `set` (default, replace), `append` (joined to the existing text by a blank line), \
                 `set_if_absent` (create only if the key is free, otherwise refused naming the holder, \
                 e.g. to claim work) or `delete`. `text` is markdown. `status` (`open`, `in_progress`, \
                 `done`, `failed`) changes the entry status in the same call; `in_progress` on an \
                 open entry claims it (any agent, root included; refused naming the claimant if taken), \
                 and an in_progress entry can then only be changed by its claimant or the root agent \
                 until the claimant's run ends. Omit `text` to change only the status. \
                 Result: {{\"key\",\"revision\",\"status\",\"claimant\"?,\"created\"}}. Writing needs no approval.",
                crate::agent::blackboard::MAX_ENTRY_TEXT_BYTES,
                crate::agent::blackboard::MAX_ENTRY_COUNT,
                crate::agent::blackboard::MAX_TOTAL_BYTES,
            )
        })
    }

    fn input_schema(&self) -> schemars::Schema {
        crate::agent::tools::tool_schema_for::<BoardWriteArgs>()
    }

    fn validate_args(&self, arguments: &Value) -> Result<(), String> {
        super::validate_args_with_schema(&self.input_schema(), arguments)?;
        let args: BoardWriteArgs =
            serde_json::from_value(arguments.clone()).map_err(|error| error.to_string())?;
        let status_only = args.mode == BoardWriteMode::Set && args.status.is_some();
        if args.mode != BoardWriteMode::Delete && !status_only && args.text.is_none() {
            return Err(
                "`text` is required unless `mode` is `delete` or only `status` changes".to_string(),
            );
        }
        Ok(())
    }

    fn needs_approval(&self, _arguments: &Value) -> ApprovalCheck {
        ApprovalCheck::tool(ApprovalVerdict::AutoApproved, Self::APPROVAL_RULE)
    }

    fn grant_subjects(&self, _arguments: &Value) -> crate::grants::GrantSubjects {
        crate::grants::GrantSubjects::Single(crate::grants::GrantSubject::Unconditional)
    }

    fn is_default_argument(&self, key: &str, value: &Value) -> bool {
        key == "mode" && value.as_str() == Some("set")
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
        Box::new(BoardWriteCall {
            id,
            raw_arguments: arguments,
            board: self.board.clone(),
            author: self.author,
        })
    }
}

impl BoardWriteCall {
    fn write(&self) -> Result<Box<dyn ToolCallResult>, ToolError> {
        let failed = |message: String| ToolError::failed(BoardWriteTool::NAME, message);
        let args: BoardWriteArgs = serde_json::from_value(self.raw_arguments.clone())
            .map_err(|error| failed(error.to_string()))?;
        let key = BoardKey::parse(&args.key).map_err(|error| failed(error.to_string()))?;
        let status_only =
            args.mode == BoardWriteMode::Set && args.text.is_none() && args.status.is_some();
        let text = args.text.unwrap_or_default();
        let operation = match args.mode {
            BoardWriteMode::Set if status_only => BoardOperation::ChangeStatus { key },
            BoardWriteMode::Set => BoardOperation::Set { key, text },
            BoardWriteMode::Append => BoardOperation::Append { key, text },
            BoardWriteMode::SetIfAbsent => BoardOperation::SetIfAbsent { key, text },
            BoardWriteMode::Delete => BoardOperation::Delete { key },
        };
        let change = self
            .board
            .apply_with_status(self.author, operation, args.status.map(BoardStatus::from))
            .map_err(|error| failed(error.to_string()))?;
        let mut result = serde_json::json!({
            "key": change.key.as_str(),
            "revision": change.revision,
            "created": change.created,
        });
        match &change.entry {
            Some(entry) => {
                result["status"] = serde_json::json!(entry.status.as_str());
                if let Some(claimant) = entry.claimant {
                    result["claimant"] = serde_json::json!(claimant.to_string());
                }
            }
            None => result["status"] = serde_json::json!("deleted"),
        }
        Ok(Box::new(BoardWriteOutcome {
            result: result.to_string(),
            revision: change.revision,
            sections: text_content_sections(&self.raw_arguments),
        }))
    }
}

impl ToolCall for BoardWriteCall {
    fn id(&self) -> Uuid {
        self.id
    }

    fn name(&self) -> &str {
        BoardWriteTool::NAME
    }

    fn arguments(&self) -> &Value {
        &self.raw_arguments
    }

    fn timeout_secs(&self) -> u64 {
        DEFAULT_TOOL_TIMEOUT_SECS
    }

    fn argument_order(&self, key: &str) -> usize {
        BoardWriteTool::new(self.board.clone(), self.author).argument_order(key)
    }

    fn is_body_argument(&self, key: &str) -> bool {
        key == "text"
    }

    fn pending_content_sections(&self) -> Vec<Section> {
        text_content_sections(&self.raw_arguments)
    }

    /// The key becomes the shared board heading with the status the call
    /// sets (open when absent); the revision is only known after the call.
    fn title_arguments(&self) -> Vec<(String, Value)> {
        let mut arguments = self.default_title_arguments();
        let status = self
            .raw_arguments
            .get("status")
            .and_then(|status| serde_json::from_value::<BoardWriteStatus>(status.clone()).ok())
            .map_or(BoardStatus::Open, BoardStatus::from);
        let deleted = self.raw_arguments.get("mode").and_then(Value::as_str) == Some("delete");
        for (name, value) in &mut arguments {
            if let (true, Some(key)) = (name == "key", value.as_str()) {
                *value = Value::String(crate::agent::blackboard::board_change_heading(
                    key, None, status, deleted,
                ));
            }
        }
        arguments
    }

    fn is_default_argument(&self, key: &str, value: &Value) -> bool {
        key == "mode" && value.as_str() == Some("set")
    }

    fn non_default_redacted_arguments(&self) -> Vec<(String, Value)> {
        BoardWriteTool::new(self.board.clone(), self.author)
            .non_default_redacted_arguments(&self.raw_arguments)
    }

    fn run(
        self: Box<Self>,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
        async move { self.write() }.boxed()
    }
}
