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

use super::*;
use schemars::schema_for;
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, JsonSchema, Deserialize)]
#[expect(dead_code)]
struct TestArgs {
    field: String,
}

#[derive(Debug)]
struct SimpleOutput(String);

impl ToolCallResult for SimpleOutput {
    fn text(&self) -> String {
        self.0.clone()
    }
}

struct TestToolCall {
    id: uuid::Uuid,
    arguments: serde_json::Value,
    timeout_secs: u64,
}

impl ToolCall for TestToolCall {
    fn id(&self) -> uuid::Uuid {
        self.id
    }
    fn name(&self) -> &str {
        "test"
    }
    fn arguments(&self) -> &serde_json::Value {
        &self.arguments
    }
    fn timeout_secs(&self) -> u64 {
        self.timeout_secs
    }
    fn argument_order(&self, _key: &str) -> usize {
        usize::MAX
    }
    fn non_default_redacted_arguments(&self) -> Vec<(String, serde_json::Value)> {
        self.arguments
            .as_object()
            .into_iter()
            .flat_map(|map| map.iter())
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
    fn run(
        self: Box<Self>,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
        Box::pin(async move {
            let output: Box<dyn ToolCallResult> = Box::new(SimpleOutput("ok".to_string()));
            Ok(output)
        })
    }
}

#[derive(Debug, Default)]
struct TestTool;

impl Tool for TestTool {
    fn name(&self) -> &str {
        "test"
    }
    fn description(&self) -> &str {
        "a test tool"
    }
    fn input_schema(&self) -> Schema {
        schema_for!(TestArgs)
    }
    fn path_like_arguments(&self) -> &'static [&'static str] {
        &["field"]
    }
    fn needs_approval(&self, _arguments: &Value) -> ApprovalCheck {
        ApprovalCheck::new(
            ApprovalVerdict::AutoApproved,
            crate::DecisionMaker::Tool,
            crate::RuleOrigin::Programmatic,
        )
    }
    fn timeout_secs(&self) -> u64 {
        5
    }
    fn non_default_redacted_arguments(&self, arguments: &Value) -> Vec<(String, Value)> {
        self.non_default_arguments(arguments)
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect()
    }
    fn create_call(&self, id: uuid::Uuid, arguments: serde_json::Value) -> Box<dyn ToolCall> {
        Box::new(TestToolCall {
            id,
            arguments,
            timeout_secs: self.timeout_secs(),
        })
    }
}

// `TestTool` does not override `title` or `is_default_argument`, so these
// tests exercise the default trait method bodies.

#[test]
fn only_bash_and_board_wait_are_user_abortable() {
    let bash = bash::BashTool::default();
    assert!(bash.user_abortable());
    assert!(bash
        .create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({"command": "echo hello"}),
        )
        .user_abortable());

    let board_wait = board_wait::BoardWaitTool::new(
        crate::agent::blackboard::Blackboard::default(),
        crate::agent::blackboard::wake::WaitInterrupt::default(),
        1,
        1,
    );
    assert!(board_wait.user_abortable());
    assert!(board_wait
        .create_call(uuid::Uuid::new_v4(), serde_json::json!({"key": "result"}),)
        .user_abortable());

    let write = write::WriteTool::default();
    let edit = edit::EditTool::default();
    for tool in [&write as &dyn Tool, &edit as &dyn Tool] {
        assert!(!tool.user_abortable(), "{}", tool.name());
        assert!(
            !tool
                .create_call(
                    uuid::Uuid::new_v4(),
                    serde_json::json!({
                        "path": "/home/user/example.txt",
                        "content": "replacement",
                        "old_string": "original",
                        "new_string": "replacement",
                    }),
                )
                .user_abortable(),
            "{}",
            tool.name()
        );
    }

    let test_tool = TestTool;
    assert!(!test_tool.user_abortable());
    assert!(!test_tool
        .create_call(uuid::Uuid::new_v4(), serde_json::json!({"field": "value"}),)
        .user_abortable());
}

mod canonical_path;
mod registry;
mod sections;
mod titles;

#[test]
fn validate_args_with_schema_does_not_resolve_external_references() {
    let schema: Schema = serde_json::from_value(serde_json::json!({
        "type": "object",
        "properties": { "field": { "$ref": "http://127.0.0.1:1/schema.json" } }
    }))
    .expect("schema should deserialize");

    let result = validate_args_with_schema(&schema, &serde_json::json!({ "field": "value" }));

    assert!(result.is_err(), "external $ref must not be resolved");
}

#[test]
fn auto_approve_tool_maps_the_inter_agent_tools() {
    assert_eq!(
        AutoApproveTool::from_tool_name("get_subagent_status"),
        Some(AutoApproveTool::Spawn)
    );
    assert_eq!(
        AutoApproveTool::from_tool_name("steer_subagent"),
        Some(AutoApproveTool::SteerSubagent)
    );
    assert_eq!(
        AutoApproveTool::from_tool_name("message_parent"),
        Some(AutoApproveTool::MessageParent)
    );
    assert_eq!(
        AutoApproveTool::SteerSubagent.cli_flag(),
        "--auto-approve-steer-subagent"
    );
    assert_eq!(
        AutoApproveTool::MessageParent.cli_flag(),
        "--auto-approve-message-parent"
    );
    for name in ["get_subagent_status", "steer_subagent", "message_parent"] {
        assert!(is_registered_tool_name(name), "{name}");
    }
}

#[test]
fn spawn_subagent_description_states_the_delegation_rules_before_the_result_format() {
    let tool = spawn_subagent::SpawnSubagentTool::new(false);
    let description = tool.description();
    for rule in [
        "Independent work",
        "disjoint",
        "owns the files",
        "end this response immediately",
        "instead of polling",
        "changed paths",
        "board entries first",
        "name their keys in the task prompt",
        "`board_wait`",
        "shared key prefix",
        "`keys`",
        "`since_revision`",
    ] {
        assert!(description.contains(rule), "missing rule: {rule}");
    }
    assert!(
        description.find("end this response immediately") < description.find("subagent_accepted"),
        "rules must precede the result format"
    );
}

#[test]
fn status_and_steer_descriptions_restrict_their_use() {
    let status = get_subagent_status::GetSubagentStatusTool::new(false);
    assert!(status
        .description()
        .contains("only to answer a user question or to diagnose a stuck subagent"));
    let steer = steer_subagent::SteerSubagentTool::new(false, 1024);
    assert!(steer.description().contains("only to correct course"));
}

mod board_tools {
    use super::*;
    use crate::agent::blackboard::{Blackboard, BoardAuthor};
    use crate::sandbox::ApprovalVerdict;
    use board_read::BoardReadTool;
    use board_write::BoardWriteTool;

    async fn call(
        tool: &dyn Tool,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        tool.validate_args(&arguments)?;
        match tool
            .create_call(uuid::Uuid::new_v4(), arguments)
            .run(tokio_util::sync::CancellationToken::new())
            .await
        {
            Ok(result) => Ok(serde_json::from_str(&result.text()).expect("result is JSON")),
            Err(error) => Err(error.to_string()),
        }
    }

    fn wait_tool(board: &Blackboard) -> board_wait::BoardWaitTool {
        board_wait::BoardWaitTool::new(
            board.clone(),
            crate::agent::blackboard::wake::WaitInterrupt::default(),
            600,
            3600,
        )
    }

    #[test]
    fn wait_timeout_defaults_and_is_capped_by_the_profile() {
        use board_wait::effective_timeout_seconds as effective;
        assert_eq!(effective(None, 600, 3600), 600);
        assert_eq!(effective(Some(0), 600, 3600), 1);
        assert_eq!(effective(Some(90_000), 600, 3600), 3600);
        let tool = wait_tool(&Blackboard::default());
        let call = tool.create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({"key": "a", "timeout_seconds": 90_000}),
        );
        assert_eq!(call.timeout_secs(), 3600 + 30);
    }

    #[test]
    fn wait_validation_requires_exactly_one_target_and_description_is_pointed() {
        let tool = wait_tool(&Blackboard::default());
        assert!(tool.validate_args(&serde_json::json!({})).is_err());
        assert!(tool
            .validate_args(&serde_json::json!({"key": "a", "prefix": "b"}))
            .is_err());
        assert!(tool
            .validate_args(&serde_json::json!({"prefix": "plan."}))
            .is_ok());
        assert!(tool.description().contains("Pointless without subagents"));
        assert!(tool.description().contains("markdown"));
        assert!(tool.description().contains("ALWAYS also pass its `run_id`"));
    }

    #[test]
    fn wait_validation_checks_until_run_ended_is_a_run_id() {
        let tool = wait_tool(&Blackboard::default());
        assert!(tool
            .validate_args(&serde_json::json!({
                "key": "a",
                "until_run_ended": uuid::Uuid::new_v4().to_string()
            }))
            .is_ok());
        assert!(tool
            .validate_args(&serde_json::json!({"key": "a", "until_run_ended": "nope"}))
            .unwrap_err()
            .contains("until_run_ended"));
    }

    #[tokio::test]
    async fn wait_shows_woken_entry_text_as_markdown_and_hides_the_json() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        call(
            &write,
            serde_json::json!({"key": "result", "text": "# Done", "status": "done"}),
        )
        .await
        .unwrap();
        let result = wait_tool(&board)
            .create_call(
                uuid::Uuid::new_v4(),
                serde_json::json!({"key": "result", "until_final": true}),
            )
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .expect("wait succeeds");
        assert!(matches!(
            result.content_sections().as_slice(),
            [Section::Content(ContentSection { label: Some(label), content, .. })]
                if label == "result" && content == "# Done"
        ));
        assert_eq!(result.display_text(), None);
        assert_eq!(result.display_summary()[0].0, "outcome");
        assert!(result.text().contains("\"entries\""));
    }

    #[tokio::test]
    async fn wait_returns_watched_run_ended_when_the_run_already_finished() {
        let board = Blackboard::default();
        let run_id = uuid::Uuid::new_v4();
        board.record_run_ended(run_id, crate::agent::blackboard::RunEndReason::Finished);
        let call = wait_tool(&board).create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({
                "key": "result",
                "until_run_ended": run_id.to_string(),
                "timeout_seconds": 600
            }),
        );
        let result = call
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .expect("wait succeeds");
        let body: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
        assert_eq!(body["outcome"], "watched_run_ended");
        assert_eq!(body["ended_run"]["run_id"], run_id.to_string());
        assert_eq!(body["ended_run"]["reason"], "finished");
    }

    #[test]
    fn wait_validation_accepts_keys_and_refuses_bad_lists_naming_the_rule() {
        let tool = wait_tool(&Blackboard::default());
        assert!(tool
            .validate_args(&serde_json::json!({"keys": ["result.a", "result.b"]}))
            .is_ok());
        let several = tool
            .validate_args(&serde_json::json!({"key": "a", "keys": ["b"]}))
            .unwrap_err();
        assert!(
            several.contains("`key`") && several.contains("`keys`"),
            "{several}"
        );
        assert!(tool
            .validate_args(&serde_json::json!({"keys": []}))
            .unwrap_err()
            .contains("empty"));
        let invalid = tool
            .validate_args(&serde_json::json!({"keys": ["ok", "no spaces"]}))
            .unwrap_err();
        assert!(
            invalid.contains("no spaces") && invalid.contains("allowed format"),
            "{invalid}"
        );
        let too_many: Vec<String> = (0..65).map(|index| format!("k{index}")).collect();
        assert!(tool
            .validate_args(&serde_json::json!({ "keys": too_many }))
            .unwrap_err()
            .contains("64"));
        let description = tool.description();
        for rule in ["`keys`", "shared key prefix", "`since_revision`"] {
            assert!(description.contains(rule), "missing: {rule}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn wait_on_keys_reports_every_matching_entry_and_deleted_keys() {
        let board = Blackboard::default();
        let writer = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        for key in ["a", "b"] {
            writer
                .create_call(
                    uuid::Uuid::new_v4(),
                    serde_json::json!({"key": key, "text": "x"}),
                )
                .run(tokio_util::sync::CancellationToken::new())
                .await
                .unwrap();
        }
        let tool = wait_tool(&board);
        let waiting = tokio::spawn({
            let board = board.clone();
            let tool = wait_tool(&board);
            async move { call(&tool, serde_json::json!({"keys": ["a", "b"]})).await }
        });
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        writer
            .create_call(
                uuid::Uuid::new_v4(),
                serde_json::json!({"key": "b", "text": "y"}),
            )
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .unwrap();
        let woken = waiting.await.unwrap().unwrap();
        assert_eq!(woken["outcome"], "revision");
        assert_eq!(woken["entries"][0]["key"], "b");

        let waiting =
            tokio::spawn(async move { call(&tool, serde_json::json!({"keys": ["a", "b"]})).await });
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        writer
            .create_call(
                uuid::Uuid::new_v4(),
                serde_json::json!({"key": "a", "mode": "delete"}),
            )
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .unwrap();
        let woken = waiting.await.unwrap().unwrap();
        assert_eq!(woken["outcome"], "deleted");
        assert_eq!(woken["deleted_keys"], serde_json::json!(["a"]));
    }

    #[tokio::test(start_paused = true)]
    async fn wait_reports_a_timeout_and_a_later_revision() {
        let board = Blackboard::default();
        let tool = wait_tool(&board);
        let timed_out = call(&tool, serde_json::json!({"key": "a", "timeout_seconds": 5}))
            .await
            .unwrap();
        assert_eq!(timed_out["outcome"], "timeout");
        let waiting = tokio::spawn({
            let board = board.clone();
            let tool = wait_tool(&board);
            async move { call(&tool, serde_json::json!({"key": "a"})).await }
        });
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        BoardWriteTool::new(board, BoardAuthor::Root)
            .create_call(
                uuid::Uuid::new_v4(),
                serde_json::json!({"key": "a", "text": "hi"}),
            )
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .unwrap();
        let woken = waiting.await.unwrap().unwrap();
        assert_eq!(woken["outcome"], "revision");
        assert_eq!(woken["entries"][0]["key"], "a");
    }

    #[test]
    fn descriptions_lead_with_shared_notes_and_state_that_text_is_markdown() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let read = BoardReadTool::new(board);
        assert!(write
            .description()
            .starts_with("Write to the shared notes board"));
        assert!(write
            .description()
            .contains("personal task notes and todos"));
        assert!(write.description().contains("`text` is markdown"));
        for limit in [
            crate::agent::blackboard::MAX_ENTRY_TEXT_BYTES,
            crate::agent::blackboard::MAX_ENTRY_COUNT,
            crate::agent::blackboard::MAX_TOTAL_BYTES,
        ] {
            assert!(write.description().contains(&limit.to_string()));
        }
        assert!(read
            .description()
            .starts_with("Read the shared notes board"));
        assert!(read.description().contains("Entry text is markdown"));
        let schema = write.input_schema().as_value().to_string();
        assert!(schema.contains("markdown"), "{schema}");
    }

    #[test]
    fn write_title_shows_the_key_with_the_status_the_call_sets() {
        let write = BoardWriteTool::new(Blackboard::default(), BoardAuthor::Root);
        let title_key = |arguments: serde_json::Value| {
            write
                .create_call(uuid::Uuid::new_v4(), arguments)
                .title_arguments()[0]
                .1
                .clone()
        };
        assert_eq!(
            title_key(serde_json::json!({"key": "plan", "text": "x"})),
            "plan"
        );
        assert_eq!(
            title_key(serde_json::json!({"key": "plan", "status": "done"})),
            "plan · done"
        );
        assert_eq!(
            title_key(serde_json::json!({"key": "plan", "mode": "delete"})),
            "plan · deleted"
        );
    }

    #[tokio::test]
    async fn write_shows_text_as_a_markdown_body_section_before_and_after_the_call() {
        let write = BoardWriteTool::new(Blackboard::default(), BoardAuthor::Root);
        let text_of = |sections: Vec<crate::agent::tools::Section>| {
            sections
                .into_iter()
                .map(|section| match section {
                    crate::agent::tools::Section::Content(content) => {
                        (content.label, content.content, content.file_extension)
                    }
                    other => panic!("unexpected section {other:?}"),
                })
                .collect::<Vec<_>>()
        };
        let expected = vec![(
            Some("Text".to_string()),
            "**plan**".to_string(),
            Some("md".to_string()),
        )];
        let call = write.create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({"key": "plan", "text": "**plan**"}),
        );
        assert!(call.is_body_argument("text"));
        assert_eq!(text_of(call.pending_content_sections()), expected);
        let outcome = call
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .expect("write succeeds");
        assert_eq!(text_of(outcome.content_sections()), expected);

        for arguments in [
            serde_json::json!({"key": "plan", "status": "done"}),
            serde_json::json!({"key": "plan", "mode": "delete", "text": "ignored"}),
        ] {
            let call = write.create_call(uuid::Uuid::new_v4(), arguments);
            assert!(call.pending_content_sections().is_empty());
            let outcome = call
                .run(tokio_util::sync::CancellationToken::new())
                .await
                .expect("write succeeds");
            assert!(outcome.content_sections().is_empty());
        }
    }

    #[tokio::test]
    async fn write_then_read_round_trips_and_defaults_to_set() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let read = BoardReadTool::new(board);
        let written = call(
            &write,
            serde_json::json!({"key": "plan.api", "text": "# Plan"}),
        )
        .await
        .unwrap();
        assert_eq!(
            written,
            serde_json::json!({"key": "plan.api", "revision": 1, "created": true, "status": "open"})
        );
        let again = call(&write, serde_json::json!({"key": "plan.api", "text": "v2"}))
            .await
            .unwrap();
        assert_eq!(again["created"], false);
        let read_back = call(&read, serde_json::json!({"prefix": "plan."}))
            .await
            .unwrap();
        assert_eq!(read_back["revision"], 2);
        assert_eq!(read_back["entries"][0]["text"], "v2");
        assert_eq!(read_back["entries"][0]["author"], "root");
        assert_eq!(read_back["entries"][0]["status"], "open");
    }

    #[tokio::test]
    async fn read_exposes_each_non_empty_entry_text_as_a_markdown_section() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let read = BoardReadTool::new(board);
        call(&write, serde_json::json!({"key": "plan.a", "text": "# A"}))
            .await
            .unwrap();
        call(&write, serde_json::json!({"key": "plan.b", "text": ""}))
            .await
            .unwrap();
        let outcome = read
            .create_call(uuid::Uuid::new_v4(), serde_json::json!({"prefix": "plan."}))
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .unwrap();
        assert!(matches!(
            outcome.content_sections().as_slice(),
            [Section::Content(ContentSection { label: Some(label), content, file_extension: Some(extension), .. })]
                if label == "plan.a" && content == "# A" && extension == "md"
        ));
        assert!(outcome.text().contains("\"plan.a\""));
        assert_eq!(outcome.display_text(), None);
        assert_eq!(
            outcome.display_summary(),
            vec![("revision".to_string(), "2".to_string())]
        );
    }

    #[tokio::test]
    async fn board_write_and_read_support_a_detailed_five_kibibyte_result() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let read = BoardReadTool::new(board);
        let text = "x".repeat(5 * 1024);
        call(&write, serde_json::json!({"key": "result", "text": text}))
            .await
            .expect("a detailed result fits in one entry");
        let result = call(&read, serde_json::json!({"key": "result"}))
            .await
            .unwrap();
        assert_eq!(result["entries"][0]["text"], text);
    }

    #[tokio::test]
    async fn board_accepts_more_than_sixty_four_kibibytes_across_entries() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let read = BoardReadTool::new(board);
        let text = "x".repeat(4096);
        for index in 0..17 {
            call(
                &write,
                serde_json::json!({"key": format!("result.{index}"), "text": text}),
            )
            .await
            .expect("the board accommodates multiple detailed results");
        }
        let result = call(&read, serde_json::json!({"prefix": "result."}))
            .await
            .unwrap();
        assert_eq!(result["entries"].as_array().unwrap().len(), 17);
    }

    #[tokio::test]
    async fn set_if_absent_refusal_names_the_holder_and_caps_are_tool_errors() {
        let board = Blackboard::default();
        let first = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let run_id = uuid::Uuid::new_v4();
        let second = BoardWriteTool::new(board, BoardAuthor::Run(run_id));
        call(
            &first,
            serde_json::json!({"key": "k", "text": "x", "mode": "set_if_absent"}),
        )
        .await
        .unwrap();
        let refusal = call(
            &second,
            serde_json::json!({"key": "k", "text": "y", "mode": "set_if_absent"}),
        )
        .await
        .unwrap_err();
        assert!(
            refusal.contains("already exists") && refusal.contains("root"),
            "{refusal}"
        );
        let oversize = call(
            &second,
            serde_json::json!({"key": "big", "text": "x".repeat(crate::agent::blackboard::MAX_ENTRY_TEXT_BYTES + 1)}),
        )
        .await
        .unwrap_err();
        assert!(
            oversize.contains(&crate::agent::blackboard::MAX_ENTRY_TEXT_BYTES.to_string()),
            "{oversize}"
        );
        let invalid = call(&second, serde_json::json!({"key": "bad key", "text": "x"}))
            .await
            .unwrap_err();
        assert!(invalid.contains("letters, digits"), "{invalid}");
    }

    #[tokio::test]
    async fn append_and_delete_modes_work_and_text_is_required_except_for_delete() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        call(&write, serde_json::json!({"key": "k", "text": "a"}))
            .await
            .unwrap();
        call(
            &write,
            serde_json::json!({"key": "k", "text": "b", "mode": "append"}),
        )
        .await
        .unwrap();
        assert_eq!(board.snapshot()[0].text, "a\n\nb");
        assert!(write
            .validate_args(&serde_json::json!({"key": "k", "mode": "append"}))
            .is_err());
        let deleted = call(&write, serde_json::json!({"key": "k", "mode": "delete"}))
            .await
            .unwrap();
        assert_eq!(deleted["status"], "deleted");
        assert!(board.snapshot().is_empty());
    }

    #[tokio::test]
    async fn claim_then_status_only_done_and_refusals_name_the_claimant() {
        let board = Blackboard::default();
        let root = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let claimant_id = uuid::Uuid::new_v4();
        let claimant = BoardWriteTool::new(board.clone(), BoardAuthor::Run(claimant_id));
        let other = BoardWriteTool::new(board, BoardAuthor::Run(uuid::Uuid::new_v4()));
        call(&root, serde_json::json!({"key": "task", "text": "work"}))
            .await
            .unwrap();
        let claimed = call(
            &claimant,
            serde_json::json!({"key": "task", "status": "in_progress"}),
        )
        .await
        .unwrap();
        assert_eq!(claimed["status"], "in_progress");
        assert_eq!(claimed["claimant"], claimant_id.to_string());
        assert_eq!(claimed["created"], false);

        let second_claim = call(
            &other,
            serde_json::json!({"key": "task", "status": "in_progress"}),
        )
        .await
        .unwrap_err();
        assert!(
            second_claim.contains("claimed by subagent"),
            "{second_claim}"
        );
        let hijack = call(&other, serde_json::json!({"key": "task", "text": "mine"}))
            .await
            .unwrap_err();
        assert!(hijack.contains("claimed by subagent"), "{hijack}");

        let done = call(
            &claimant,
            serde_json::json!({"key": "task", "status": "done"}),
        )
        .await
        .unwrap();
        assert_eq!(done["status"], "done");
        assert!(done.get("claimant").is_none());
    }

    #[test]
    fn status_is_in_the_schema_and_text_stays_required_for_append_with_status() {
        let write = BoardWriteTool::new(Blackboard::default(), BoardAuthor::Root);
        assert!(write
            .input_schema()
            .as_value()
            .to_string()
            .contains("in_progress"));
        assert!(write
            .validate_args(&serde_json::json!({"key": "k", "status": "done"}))
            .is_ok());
        assert!(write
            .validate_args(&serde_json::json!({"key": "k", "mode": "append", "status": "done"}))
            .is_err());
        assert!(write.description().contains("claims it"));
    }

    #[test]
    fn board_tools_need_no_approval() {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let read = BoardReadTool::new(board);
        let arguments = serde_json::json!({"key": "k", "text": "x"});
        assert_eq!(
            write.needs_approval(&arguments).verdict,
            ApprovalVerdict::AutoApproved
        );
        assert_eq!(
            read.needs_approval(&arguments).verdict,
            ApprovalVerdict::AutoApproved
        );
    }

    #[test]
    fn registry_offers_board_tools_without_a_subagent_manager_subject_to_allowed_tools() {
        let sandbox = Arc::new(std::sync::RwLock::new(crate::sandbox::Sandbox::new()));
        let registry = |allowed_tools: Vec<String>, board: Option<Blackboard>| {
            default_registry(
                Arc::clone(&sandbox),
                ToolRegistryConfig {
                    allowed_tools,
                    board,
                    ..ToolRegistryConfig::default()
                },
            )
            .unwrap()
        };
        let with_defaults = registry(
            DEFAULT_CLI_TOOLS
                .iter()
                .map(|name| name.to_string())
                .collect(),
            Some(Blackboard::default()),
        );
        assert!(with_defaults.get("board_write").is_some());
        assert!(with_defaults.get("board_read").is_some());
        assert!(with_defaults.get("spawn_subagent").is_none());
        assert!(registry(vec!["read".into()], Some(Blackboard::default()))
            .get("board_write")
            .is_none());
        assert!(registry(
            DEFAULT_CLI_TOOLS
                .iter()
                .map(|name| name.to_string())
                .collect(),
            None
        )
        .get("board_read")
        .is_none());
        assert!(is_registered_tool_name("board_write") && is_registered_tool_name("board_read"));
    }
}
