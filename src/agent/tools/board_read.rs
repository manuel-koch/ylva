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
use crate::agent::blackboard::{Blackboard, BoardEntry, BoardReadSelection};
use crate::sandbox::{ApprovalCheck, ApprovalVerdict};

#[derive(Debug, Clone, JsonSchema, Deserialize)]
pub struct BoardReadArgs {
    /// Read exactly this entry.
    #[serde(default)]
    pub key: Option<String>,
    /// Read the entries whose key starts with this literal string.
    #[serde(default)]
    pub prefix: Option<String>,
    /// Read only entries changed after this board revision.
    #[serde(default)]
    pub since_revision: Option<u64>,
}

/// Reads entries of the shared board.
pub struct BoardReadTool {
    board: Blackboard,
}

impl BoardReadTool {
    pub const NAME: &'static str = "board_read";
    const APPROVAL_RULE: &'static str = "board_read.default";

    pub fn new(board: Blackboard) -> Self {
        BoardReadTool { board }
    }
}

pub struct BoardReadCall {
    id: Uuid,
    raw_arguments: Value,
    board: Blackboard,
}

#[derive(Debug)]
struct BoardReadOutcome {
    result: String,
    sections: Vec<Section>,
    revision: u64,
}

/// One Markdown section per non-empty entry text, labelled with the key, so
/// the tool bubble renders the text instead of the escaped JSON.
pub(super) fn entry_text_sections(entries: &[BoardEntry]) -> Vec<Section> {
    entries
        .iter()
        .filter(|entry| !entry.text.is_empty())
        .map(|entry| {
            Section::Content(ContentSection {
                label: Some(entry.key.to_string()),
                content: entry.text.clone(),
                file_extension: Some("md".to_string()),
                line_number_offset: None,
            })
        })
        .collect()
}

/// The `revision` summary pair shown instead of the hidden JSON result.
pub(crate) fn revision_summary(revision: u64) -> Vec<(String, String)> {
    vec![("revision".to_string(), revision.to_string())]
}

impl ToolCallResult for BoardReadOutcome {
    fn text(&self) -> String {
        self.result.clone()
    }

    fn display_text(&self) -> Option<String> {
        None
    }

    fn display_summary(&self) -> Vec<(String, String)> {
        revision_summary(self.revision)
    }

    fn content_sections(&self) -> Vec<Section> {
        self.sections.clone()
    }
}

impl Tool for BoardReadTool {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn description(&self) -> &str {
        "Read the shared notes board: your own task notes and todos, and entries written by \
         other agents. Pass `key` for one entry, `prefix` for the keys starting with a literal \
         string, `since_revision` for only entries changed after that board revision; with no \
         selector every entry is returned. Prefer a key or prefix for large boards: full results \
         are subject to the model's available tool-result budget. Read-only; needs no approval. Result: \
         {\"revision\",\"entries\":[{\"key\",\"text\",\"author\",\"revision\",\"updated_at\",\
         \"status\",\"claimant\"?}]}. Entry text is markdown. Deleted entries are not reported."
    }

    fn input_schema(&self) -> schemars::Schema {
        crate::agent::tools::tool_schema_for::<BoardReadArgs>()
    }

    fn needs_approval(&self, _arguments: &Value) -> ApprovalCheck {
        ApprovalCheck::tool(ApprovalVerdict::AutoApproved, Self::APPROVAL_RULE)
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
        Box::new(BoardReadCall {
            id,
            raw_arguments: arguments,
            board: self.board.clone(),
        })
    }
}

impl ToolCall for BoardReadCall {
    fn id(&self) -> Uuid {
        self.id
    }

    fn name(&self) -> &str {
        BoardReadTool::NAME
    }

    fn arguments(&self) -> &Value {
        &self.raw_arguments
    }

    fn timeout_secs(&self) -> u64 {
        DEFAULT_TOOL_TIMEOUT_SECS
    }

    fn argument_order(&self, key: &str) -> usize {
        BoardReadTool::new(self.board.clone()).argument_order(key)
    }

    fn non_default_redacted_arguments(&self) -> Vec<(String, Value)> {
        BoardReadTool::new(self.board.clone()).non_default_redacted_arguments(&self.raw_arguments)
    }

    fn run(
        self: Box<Self>,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
        async move {
            let args: BoardReadArgs = serde_json::from_value(self.raw_arguments.clone())
                .map_err(|error| ToolError::failed(BoardReadTool::NAME, error.to_string()))?;
            let result = self.board.read(&BoardReadSelection {
                key: args.key,
                prefix: args.prefix,
                since_revision: args.since_revision,
            });
            let body = serde_json::json!({
                "revision": result.revision,
                "entries": result.entries.iter().map(|entry| entry.to_json()).collect::<Vec<_>>(),
            });
            // One Markdown section per entry so the bubble renders the text
            // instead of showing it escaped inside the JSON result.
            let sections = entry_text_sections(&result.entries);
            Ok(Box::new(BoardReadOutcome {
                result: body.to_string(),
                sections,
                revision: result.revision,
            }) as Box<dyn ToolCallResult>)
        }
        .boxed()
    }
}
