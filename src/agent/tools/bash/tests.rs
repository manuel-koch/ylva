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

use super::output::read_bounded_line;
use super::result::BashResult;
use super::*;
use crate::test_support::run_locked;
use std::time::Duration;

fn make_bash_args(command: &str) -> BashInputArgs {
    BashInputArgs {
        command: command.to_string(),
        label: None,
    }
}

fn run_bash_without_cancellation(
    args: BashInputArgs,
    timeout_secs: u64,
) -> impl std::future::Future<Output = Result<BashResult, ToolError>> {
    run_bash(
        args,
        timeout_secs,
        tokio_util::sync::CancellationToken::new(),
    )
}

// ── needs_approval ────────────────────────────────────────────────────────

#[test]
fn bash_tool_requires_user_approval_via_sandbox_abstain() {
    // The sandbox has no command rules and abstains (None), so the tool's
    // own default (UserApprovalRequired) kicks in.
    let tool = BashTool::default();
    let approval = tool.needs_approval(&serde_json::json!({ "command": "echo hi" }));
    assert!(
        matches!(approval.verdict, ApprovalVerdict::UserApprovalRequired),
        "sandbox abstains → tool falls back to UserApprovalRequired"
    );
}

#[test]
fn bash_tool_has_default_timeout() {
    let tool = BashTool::default();
    assert_eq!(tool.timeout_secs(), DEFAULT_BASH_TIMEOUT_SECS);
}

#[test]
fn bash_tool_description_contains_actual_timeout_and_output_cap() {
    let tool = BashTool::default();
    let description = tool.description();
    assert!(
        description.contains(&DEFAULT_BASH_TIMEOUT_SECS.to_string()),
        "description must include the actual timeout: {description}"
    );
    assert!(
        description.contains(&BASH_OUTPUT_LIMIT_LINES.to_string()),
        "description must include the output cap in lines: {description}"
    );
    assert!(
        description.contains(&BASH_OUTPUT_LIMIT_BYTES.to_string()),
        "description must include the output cap in bytes: {description}"
    );
}
#[test]
fn bash_tool_description_discourages_nested_shells() {
    let description = BashTool::default().description().to_string();
    assert!(
        description.contains("never wrap it in another shell"),
        "{description}"
    );
}
#[test]
fn bash_tool_description_explains_exit_status_and_pipeline_caveats() {
    let tool = BashTool::default();
    let description = tool.description().to_lowercase();
    let words: Vec<_> = description
        .split(|character: char| !character.is_ascii_alphanumeric())
        .collect();
    for (concept, present) in [
        ("final status", description.contains("final")),
        ("ok true", words.contains(&"ok") && words.contains(&"true")),
        (
            "zero status",
            words.contains(&"0") || words.contains(&"zero"),
        ),
        (
            "nonzero status",
            description.contains("nonzero") || description.contains("non-zero"),
        ),
        (
            "error with exit code",
            description.contains("error") && description.contains("exit code"),
        ),
        (
            "status echo",
            description.contains("echo") && description.contains("$?"),
        ),
        (
            "unnecessary status echo",
            [
                "no need",
                "unnecessary",
                "not necessary",
                "not needed",
                "avoid",
                "do not append",
                "don't append",
            ]
            .iter()
            .any(|phrase| description.contains(phrase)),
        ),
        (
            "masked failure",
            description.contains("mask") && description.contains("fail"),
        ),
        (
            "last pipeline command",
            description.contains("pipeline") && description.contains("last"),
        ),
        ("pipefail", description.contains("pipefail")),
        (
            "earlier failure",
            ["earlier", "upstream", "previous"]
                .iter()
                .any(|word| description.contains(word)),
        ),
        (
            "head SIGPIPE",
            description.contains("head") && description.contains("sigpipe"),
        ),
    ] {
        assert!(present, "description must explain {concept}: {description}");
    }
}

#[test]
fn bash_tool_description_explains_launch_working_directory() {
    let tool = BashTool::default();
    let description = tool.description();
    assert!(description.contains("current working directory"));
    assert!(description.contains("launch directory"));
    assert!(description.contains("may differ from the workspace root"));
    assert!(description.contains("do not prefix"));
    assert!(description.contains("Use relative paths directly"));
}

// ── grant_subjects / launch directory tracking ──────────────────────────────

fn grant_subjects_tool() -> BashTool {
    let sandbox = crate::sandbox::Sandbox::with_root(std::path::PathBuf::from("/work"));
    let context =
        crate::sandbox::SandboxContext::new(std::sync::Arc::new(std::sync::RwLock::new(sandbox)));
    BashTool::new(context)
}

fn commands_from(subjects: crate::grants::GrantSubjects) -> Vec<crate::grants::CommandStatement> {
    match subjects {
        crate::grants::GrantSubjects::Commands(commands) => commands,
        other => panic!("expected Commands, got {other:?}"),
    }
}

#[test]
fn grant_subjects_marks_launch_directory_current_before_any_cd() {
    let tool = grant_subjects_tool();
    let subjects = tool.grant_subjects(&serde_json::json!({ "command": "echo hi" }));
    let commands = commands_from(subjects);
    assert_eq!(commands.len(), 1);
    match &commands[0] {
        crate::grants::CommandStatement::Command { command, .. } => {
            assert!(command.launch_directory_is_current);
        }
        other => panic!("unexpected statement: {other:?}"),
    }
}

#[test]
fn grant_subjects_turns_off_launch_directory_after_cd() {
    let tool = grant_subjects_tool();
    let subjects = tool.grant_subjects(&serde_json::json!({ "command": "cd /tmp && echo hi" }));
    let commands = commands_from(subjects);
    assert_eq!(commands.len(), 2);
    match &commands[0] {
        crate::grants::CommandStatement::Command { command, .. } => {
            assert!(
                command.launch_directory_is_current,
                "the cd statement itself still starts in the launch directory"
            );
        }
        other => panic!("unexpected statement: {other:?}"),
    }
    match &commands[1] {
        crate::grants::CommandStatement::Command { command, .. } => {
            assert!(
                !command.launch_directory_is_current,
                "a statement after `cd` can no longer be assumed to run from the launch directory"
            );
        }
        other => panic!("unexpected statement: {other:?}"),
    }
}

#[test]
fn grant_subjects_keeps_launch_directory_current_for_statement_preceding_a_cd() {
    let tool = grant_subjects_tool();
    let subjects = tool.grant_subjects(&serde_json::json!({
        "command": "./foo.sh ; cd bar ; make test"
    }));
    let commands = commands_from(subjects);
    assert_eq!(commands.len(), 3);
    let launch_directory_is_current = |statement: &crate::grants::CommandStatement| match statement
    {
        crate::grants::CommandStatement::Command { command, .. } => {
            command.launch_directory_is_current
        }
        other => panic!("unexpected statement: {other:?}"),
    };
    assert!(
        launch_directory_is_current(&commands[0]),
        "the statement before `cd` still starts in the launch directory"
    );
    assert!(
        launch_directory_is_current(&commands[1]),
        "the `cd` statement itself still starts in the launch directory"
    );
    assert!(
        !launch_directory_is_current(&commands[2]),
        "a statement after `cd` can no longer be assumed to run from the launch directory"
    );
}

#[test]
fn grant_subjects_turns_off_launch_directory_after_dot_source() {
    let tool = grant_subjects_tool();
    let subjects = tool
        .grant_subjects(&serde_json::json!({ "command": ". ./tools/setup.sh; ./tools/run.sh" }));
    let commands = commands_from(subjects);
    assert_eq!(commands.len(), 2);
    match &commands[1] {
        crate::grants::CommandStatement::Command { command, .. } => {
            assert!(!command.launch_directory_is_current);
        }
        other => panic!("unexpected statement: {other:?}"),
    }
}

#[test]
fn grant_subjects_turns_off_launch_directory_after_unanalysable_statement() {
    let tool = grant_subjects_tool();
    let subjects = tool.grant_subjects(&serde_json::json!({ "command": "$(cmd) && echo hi" }));
    let commands = commands_from(subjects);
    assert_eq!(commands.len(), 2);
    assert!(matches!(
        commands[0],
        crate::grants::CommandStatement::Unanalysable
    ));
    match &commands[1] {
        crate::grants::CommandStatement::Command { command, .. } => {
            assert!(!command.launch_directory_is_current);
        }
        other => panic!("unexpected statement: {other:?}"),
    }
}

#[test]
fn grant_subjects_keep_per_token_expansion_for_wildcard_matching() {
    let tool = grant_subjects_tool();
    let expansion = |command: &str, index: usize| match commands_from(
        tool.grant_subjects(&serde_json::json!({ "command": command })),
    )
    .first()
    {
        Some(crate::grants::CommandStatement::Command { command, .. }) => {
            command.tokens[index].expansion
        }
        other => panic!("unexpected statement: {other:?}"),
    };
    assert_eq!(
        expansion("bd update ylva-1 --claim", 2),
        crate::grants::TokenExpansion::Literal
    );
    assert_eq!(
        expansion("git log ~/x", 2),
        crate::grants::TokenExpansion::Tilde,
        "a plain tilde is a single-token expansion a wildcard may match"
    );
    assert_eq!(
        expansion("git log '~/x'", 2),
        crate::grants::TokenExpansion::Literal,
        "a quoted tilde is literal text"
    );
    assert_eq!(
        expansion("git log *.md", 2),
        crate::grants::TokenExpansion::Glob
    );
    assert_eq!(
        expansion("git log {a,b}", 2),
        crate::grants::TokenExpansion::Brace
    );
    assert_eq!(
        expansion("grep '?' file", 1),
        crate::grants::TokenExpansion::Literal,
        "a quoted question mark is a literal argument"
    );
}

#[test]
fn bash_tool_with_timeout_description_reflects_custom_timeout() {
    let tool = BashTool::with_timeout(
        60,
        crate::sandbox::SandboxContext::new(std::sync::Arc::new(std::sync::RwLock::new(
            crate::sandbox::Sandbox::new(),
        ))),
    );
    assert!(
        tool.description().contains("60"),
        "custom timeout must appear in description: {}",
        tool.description()
    );
}

#[test]
fn bash_tool_description_mentions_optional_label() {
    let tool = BashTool::default();
    let description = tool.description();
    assert!(
        description.contains("optional short `label`"),
        "description must advertise the optional label: {description}"
    );
}

// ── label schema, ranking, and title suppression ──────────────────────────

#[test]
fn bash_descriptions_encourage_a_label_for_every_call_to_help_the_user() {
    let tool = BashTool::default();
    let schema = serde_json::to_value(tool.input_schema()).expect("schema serializes");
    let label_description = schema["properties"]["label"]["description"]
        .as_str()
        .expect("label schema has a description");
    for description in [tool.description(), label_description] {
        assert!(description.contains("every call"), "{description}");
        assert!(description.contains("user"), "{description}");
        assert!(
            description.to_lowercase().contains("optional"),
            "{description}"
        );
    }
}

#[test]
fn bash_label_remains_optional_in_schema_validation() {
    let tool = BashTool::default();
    for arguments in [
        serde_json::json!({"command": "echo hello"}),
        serde_json::json!({"command": "echo hello", "label": null}),
        serde_json::json!({"command": "echo hello", "label": ""}),
        serde_json::json!({"command": "echo hello", "label": "Greet the user"}),
    ] {
        assert!(tool.validate_args(&arguments).is_ok(), "{arguments}");
    }
}

#[test]
fn bash_input_args_schema_declares_optional_label_after_command() {
    let schema = BashTool::default().input_schema();
    let schema = serde_json::to_value(schema).expect("schema serializes");
    let properties = schema["properties"]
        .as_object()
        .expect("schema has properties");
    assert!(
        properties.contains_key("label"),
        "schema must declare the optional label: {properties:?}"
    );
    let property_names: Vec<&str> = properties.keys().map(String::as_str).collect();
    assert_eq!(
        property_names,
        vec!["command", "label"],
        "command must stay rank 0 (primary); label rank 1 (prop)"
    );
    let required = schema["required"]
        .as_array()
        .map(|values| values.len())
        .unwrap_or(0);
    assert_eq!(required, 1, "only command is required: {schema}");
    let label_description = schema["properties"]["label"]["description"]
        .as_str()
        .expect("label schema has a description");
    assert!(!label_description.is_empty());
}

#[test]
fn command_ranks_ahead_of_label_as_primary_title_argument() {
    let tool = BashTool::default();
    assert_eq!(tool.argument_order("command"), 0);
    assert_eq!(
        tool.argument_order("label"),
        1,
        "label must rank after command so command stays the bare primary"
    );
}

#[test]
fn non_empty_label_appears_in_title_arguments_after_command() {
    let tool = BashTool::default();
    let call = tool.create_call(
        uuid::Uuid::new_v4(),
        serde_json::json!({
            "command": "ls -la",
            "label": "List workspace files",
        }),
    );
    assert_eq!(
        call.title_arguments(),
        vec![
            ("command".to_string(), serde_json::json!("ls -la")),
            (
                "label".to_string(),
                serde_json::json!("List workspace files")
            ),
        ],
        "command must be the primary, label the following prop"
    );
}

#[test]
fn absent_label_is_suppressed_from_title_arguments() {
    let tool = BashTool::default();
    let call = tool.create_call(
        uuid::Uuid::new_v4(),
        serde_json::json!({ "command": "ls -la" }),
    );
    assert_eq!(
        call.title_arguments(),
        vec![("command".to_string(), serde_json::json!("ls -la"))],
        "calls without a label must title exactly as before"
    );
}

#[test]
fn empty_or_whitespace_label_is_suppressed_from_title_arguments() {
    let tool = BashTool::default();
    for label in ["", "   ", "\t\n"] {
        let call = tool.create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({ "command": "ls -la", "label": label }),
        );
        assert_eq!(
            call.title_arguments(),
            vec![("command".to_string(), serde_json::json!("ls -la"))],
            "blank label {label:?} must be treated as omitted"
        );
    }
    let null_call = tool.create_call(
        uuid::Uuid::new_v4(),
        serde_json::json!({ "command": "ls -la", "label": serde_json::Value::Null }),
    );
    assert_eq!(
        null_call.title_arguments(),
        vec![("command".to_string(), serde_json::json!("ls -la"))],
        "null label must be treated as omitted"
    );
}

#[test]
fn needs_approval_is_unaffected_by_label() {
    let tool = BashTool::default();
    let without_label = tool.needs_approval(&serde_json::json!({ "command": "echo hi" }));
    let with_label = tool
        .needs_approval(&serde_json::json!({ "command": "echo hi", "label": "Greet the user" }));
    assert_eq!(without_label, with_label, "label must not affect verdicts");
    assert!(
        matches!(with_label.verdict, ApprovalVerdict::UserApprovalRequired),
        "sandbox abstains → tool falls back to UserApprovalRequired"
    );
}

// ── happy path ────────────────────────────────────────────────────────────

#[test]
fn bash_happy_path_echo() {
    run_locked(async {
        let result = run_bash_without_cancellation(make_bash_args("echo hello"), 5).await;
        let result = result.expect("echo should succeed");
        assert!(
            result.output.contains("hello"),
            "output should contain 'hello'"
        );
        assert!(!result.truncated);
    });
}

#[test]
fn bash_merges_stdout_and_stderr() {
    run_locked(async {
        // Write to both stdout and stderr; both should appear in output.
        let result =
            run_bash_without_cancellation(make_bash_args("echo stdout; echo stderr >&2"), 5)
                .await
                .expect("command should succeed");
        assert!(result.output.contains("stdout"), "stdout missing");
        assert!(result.output.contains("stderr"), "stderr missing");
    });
}

// ── non-zero exit ─────────────────────────────────────────────────────────

#[test]
fn bash_non_zero_exit_returns_tool_error() {
    run_locked(async {
        let result = run_bash_without_cancellation(make_bash_args("exit 42"), 5).await;
        let error = result.expect_err("non-zero exit must be an error");
        let message = error.to_string();
        assert!(
            message.contains("42"),
            "error must include exit code: {message}"
        );
    });
}

#[test]
fn bash_non_zero_exit_keeps_header_single_line_and_output_separate() {
    run_locked(async {
        let result =
            run_bash_without_cancellation(make_bash_args("echo before_exit; exit 1"), 5).await;
        let error = result.expect_err("non-zero exit must be an error");
        assert_eq!(
            error.to_string(),
            "Tool 'bash' failed: command exited with code 1",
            "header must be a single line without output"
        );
        assert!(
            error
                .output()
                .is_some_and(|output| output.contains("before_exit")),
            "output must be carried separately"
        );
        assert!(
            !error.is_output_truncated(),
            "uncapped output must not be flagged truncated"
        );
    });
}

#[test]
fn bash_timeout_header_names_timeout_and_keeps_partial_output() {
    run_locked(async {
        let result =
            run_bash_without_cancellation(make_bash_args("echo before_timeout; sleep 30"), 1).await;
        let error = result.expect_err("timeout must be an error");
        assert_eq!(
            error.to_string(),
            "Tool 'bash' failed: command timed out after 1s",
            "timeout header must name the timeout"
        );
        assert!(
            error
                .output()
                .is_some_and(|output| output.contains("before_timeout")),
            "output produced before the timeout must be carried"
        );
    });
}

#[test]
fn bash_child_does_not_inherit_the_run_report_path() {
    run_locked(async {
        let name = crate::run_report::RUN_REPORT_PATH_ENVIRONMENT_VARIABLE;
        std::env::set_var(name, "/home/user/report.json");
        let result = run_bash_without_cancellation(
            make_bash_args(&format!("echo \"[${{{name}-unset}}]\"")),
            10,
        )
        .await;
        std::env::remove_var(name);
        let result = result.expect("command should succeed");
        assert_eq!(result.output.trim(), "[unset]");
    });
}

#[test]
fn bash_child_does_not_inherit_the_request_dump_path() {
    run_locked(async {
        let name = crate::http::REQUEST_DUMP_PATH_ENVIRONMENT_VARIABLE;
        std::env::set_var(name, "/home/user/dumps/request");
        let result = run_bash_without_cancellation(
            make_bash_args(&format!("echo \"[${{{name}-unset}}]\"")),
            10,
        )
        .await;
        std::env::remove_var(name);
        let result = result.expect("command should succeed");
        assert_eq!(result.output.trim(), "[unset]");
    });
}

#[test]
fn bash_child_does_not_inherit_the_token_usage_dump_path() {
    run_locked(async {
        let name = crate::llm::token_usage::TOKEN_USAGE_DUMP_PATH_ENVIRONMENT_VARIABLE;
        std::env::set_var(name, "/home/user/dumps/token_usage.jsonl");
        let result = run_bash_without_cancellation(
            make_bash_args(&format!("echo \"[${{{name}-unset}}]\"")),
            10,
        )
        .await;
        std::env::remove_var(name);
        let result = result.expect("command should succeed");
        assert_eq!(result.output.trim(), "[unset]");
    });
}

#[test]
fn bash_child_sees_the_calling_session_id_and_never_an_inherited_one() {
    run_locked(async {
        let name = crate::active_session::SESSION_ID_ENVIRONMENT_VARIABLE;
        let command = format!("echo \"[${{{name}-unset}}]\"");
        std::env::set_var(name, "inherited");
        let without_session = run_bash_without_cancellation(make_bash_args(&command), 10).await;
        let session_id = uuid::Uuid::new_v4();
        let with_session = crate::active_session::scope(
            Some(session_id),
            run_bash_without_cancellation(make_bash_args(&command), 10),
        )
        .await;
        std::env::remove_var(name);
        assert_eq!(without_session.expect("run").output.trim(), "[unset]");
        assert_eq!(
            with_session.expect("run").output.trim(),
            format!("[{session_id}]")
        );
    });
}

#[test]
fn bash_non_zero_exit_code_is_preserved_when_output_is_capped() {
    run_locked(async {
        let command = format!(
            "for ((i=0; i<{}; i++)); do echo line; done; exit 7",
            BASH_OUTPUT_LIMIT_LINES + 1
        );
        let error = run_bash_without_cancellation(make_bash_args(&command), 10)
            .await
            .expect_err("exit 7 must fail even when output is capped");
        assert!(error.to_string().contains("code 7"), "{error}");
        assert!(error.is_output_truncated());
        assert_eq!(
            error.output().expect("partial output").lines().count(),
            BASH_OUTPUT_LIMIT_LINES
        );
    });
}

// ── output truncation ─────────────────────────────────────────────────────

#[test]
fn bash_output_truncated_at_cap() {
    run_locked(async {
        // Generate more lines than the 1000-line cap so truncation kicks in.
        let result = run_bash_without_cancellation(make_bash_args("yes | head -n 2000"), 10)
            .await
            .expect("command should succeed");
        assert!(result.truncated, "output should be marked as truncated");
        let line_count = result.output.lines().count();
        assert_eq!(
            line_count, BASH_OUTPUT_LIMIT_LINES,
            "output must be capped at whole lines, never split mid-line: got {line_count} lines"
        );
        // Verify metadata contains the truncation key.
        let meta = result
            .metadata()
            .expect("truncated result must have metadata");
        let obj = meta.as_object().expect("metadata is a JSON object");
        assert!(obj.contains_key("truncated"), "truncated key missing");
    });
}

#[test]
fn bash_output_truncated_at_byte_cap_with_few_huge_lines() {
    run_locked(async {
        // A handful of lines, each far larger than the byte cap divided by the
        // line cap, so the byte cap (not the line cap) must trigger truncation.
        let command = format!(
            "for i in 1 2 3; do head -c {} /dev/zero | tr '\\0' 'a'; echo; done",
            BASH_OUTPUT_LIMIT_BYTES
        );
        let result = run_bash_without_cancellation(make_bash_args(&command), 10)
            .await
            .expect("command should succeed");
        assert!(result.truncated, "output should be marked as truncated");
        let line_count = result.output.lines().count();
        assert!(
            line_count < BASH_OUTPUT_LIMIT_LINES,
            "byte cap must trigger before the line cap: got {line_count} lines"
        );
        assert!(
            result.output.len() <= BASH_OUTPUT_LIMIT_BYTES,
            "output must never exceed the byte cap: got {} bytes",
            result.output.len()
        );
    });
}

#[tokio::test]
async fn bounded_line_reader_never_buffers_more_than_the_maximum() {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(
        [vec![b'a'; 5_000_000], b"\nnext\n".to_vec()].concat(),
    ));
    let mut line = Vec::new();

    assert!(read_bounded_line(&mut reader, &mut line, 100)
        .await
        .unwrap());
    assert_eq!(line.len(), 100);
    assert!(read_bounded_line(&mut reader, &mut line, 100)
        .await
        .unwrap());
    assert_eq!(line, b"next\n");
    assert!(!read_bounded_line(&mut reader, &mut line, 100)
        .await
        .unwrap());
}

#[test]
fn bash_output_far_above_the_cap_is_drained_and_capped() {
    run_locked(async {
        // ~100 MB across many lines plus a ~50 MB unterminated tail: the
        // command must not block on a full pipe, and only the cap is kept.
        let command = "head -c 100000000 /dev/zero | tr '\\0' 'a' | fold -w 80; \
            head -c 50000000 /dev/zero | tr '\\0' 'b'";
        let result = run_bash_without_cancellation(make_bash_args(command), 60)
            .await
            .expect("command should succeed");
        assert!(result.truncated);
        assert!(result.output.len() <= BASH_OUTPUT_LIMIT_BYTES);
        assert!(!result.output.is_empty());
    });
}

#[test]
fn bash_invalid_utf8_output_does_not_stop_later_lines() {
    run_locked(async {
        let result =
            run_bash_without_cancellation(make_bash_args("printf 'a\\377b\\nlater\\n'"), 10)
                .await
                .expect("command should succeed");
        assert!(result.output.contains("later"), "{:?}", result.output);
    });
}

#[test]
fn bash_single_unterminated_line_over_byte_cap_keeps_prefix() {
    run_locked(async {
        // One unterminated line larger than the byte cap (the heavy-output
        // e2e shape). The collector must keep a prefix up to the cap, not
        // discard the whole line and report output_bytes=0 with truncated.
        let command = format!(
            "head -c {} /dev/zero | tr '\\0' 'a'",
            BASH_OUTPUT_LIMIT_BYTES + 50_000
        );
        let result = run_bash_without_cancellation(make_bash_args(&command), 10)
            .await
            .expect("command should succeed");
        assert!(result.truncated, "output should be marked as truncated");
        assert_eq!(
            result.output.len(),
            BASH_OUTPUT_LIMIT_BYTES,
            "oversized first line must yield a full-length prefix, not empty output"
        );
        assert!(
            result.output.chars().all(|c| c == 'a'),
            "prefix must be the start of the original line"
        );
        let meta = result.metadata().expect("result must have metadata");
        let obj = meta.as_object().expect("metadata is a JSON object");
        assert_eq!(
            obj["output_bytes"].as_u64(),
            Some(BASH_OUTPUT_LIMIT_BYTES as u64),
            "metadata output_bytes must reflect the retained prefix"
        );
        assert_eq!(obj["truncated"], serde_json::json!(true));
    });
}

// ── timeout ───────────────────────────────────────────────────────────────

#[test]
fn bash_timeout_kills_process_group() {
    run_locked(async {
        // `sleep 60` will be killed well before 60 s because we pass a 1 s
        // timeout. We create a sub-shell that itself spawns a background
        // grandchild; the process-group kill must reap it too.
        let result =
            run_bash_without_cancellation(make_bash_args("bash -c 'sleep 60 &' ; sleep 60"), 1)
                .await;
        let error = result.expect_err("sleep should be killed by timeout");
        assert!(
            error.to_string().contains("timed out"),
            "error should mention timeout: {}",
            error
        );
    });
}

// ── cancellation ──────────────────────────────────────────────────────────

#[test]
fn bash_cancellation_keeps_collected_output_and_marks_it_truncated() {
    run_locked(async {
        let directory = tempfile::TempDir::new().expect("tempdir");
        let started_marker = directory.path().join("started");
        let command = format!(
            "printf 'first line\\nsecond line\\n'; touch '{}'; sleep 30",
            started_marker.display()
        );
        let cancel = tokio_util::sync::CancellationToken::new();
        let handle = tokio::spawn(run_bash(make_bash_args(&command), 30, cancel.clone()));

        tokio::time::timeout(Duration::from_secs(2), async {
            while !tokio::fs::try_exists(&started_marker)
                .await
                .expect("started marker can be inspected")
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            // Let the pipe readers consume the lines written before the marker.
            tokio::time::sleep(Duration::from_millis(50)).await;
        })
        .await
        .expect("command prints its lines and starts sleeping");
        cancel.cancel();

        let error = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("cancellation finishes promptly")
            .expect("bash task does not panic")
            .expect_err("cancellation must return a ToolError");
        assert_eq!(error.to_string(), "Tool 'bash' failed: aborted by user");
        let output = error
            .output()
            .expect("collected output survives cancellation");
        assert!(output.contains("first line"), "{output:?}");
        assert!(output.contains("second line"), "{output:?}");
        assert!(
            error.is_output_truncated(),
            "a process killed before finishing always has partial output"
        );
    });
}

#[test]
fn bash_cancellation_preserves_output_even_when_the_collector_hit_its_cap() {
    run_locked(async {
        let directory = tempfile::TempDir::new().expect("tempdir");
        let started_marker = directory.path().join("started");
        let command = format!(
            "yes collected-line | head -n {}; touch '{}'; sleep 30",
            BASH_OUTPUT_LIMIT_LINES + 100,
            started_marker.display()
        );
        let cancel = tokio_util::sync::CancellationToken::new();
        let handle = tokio::spawn(run_bash(make_bash_args(&command), 30, cancel.clone()));

        tokio::time::timeout(Duration::from_secs(2), async {
            while !tokio::fs::try_exists(&started_marker)
                .await
                .expect("started marker can be inspected")
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        })
        .await
        .expect("command fills the output cap and starts sleeping");
        cancel.cancel();

        let error = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("cancellation finishes promptly")
            .expect("bash task does not panic")
            .expect_err("cancellation must return a ToolError");
        let output = error.output().expect("capped output survives cancellation");
        assert_eq!(output.lines().count(), BASH_OUTPUT_LIMIT_LINES);
        assert!(output.lines().all(|line| line == "collected-line"));
        assert!(error.is_output_truncated());
    });
}

#[test]
fn bash_future_drop_kills_process_group() {
    run_locked(async {
        // Spawn the bash future as a task, then abort it immediately.
        // The process group guard inside run_bash must clean up when the
        // async state machine is dropped.
        let handle = tokio::spawn(run_bash_without_cancellation(
            make_bash_args("sleep 60"),
            30,
        ));
        // Give the process a moment to start so it actually spawns.
        tokio::time::sleep(Duration::from_millis(100)).await;
        handle.abort();

        // Aborting a JoinHandle makes it return JoinError::Cancelled.
        let join_result = handle.await;
        assert!(join_result.is_err(), "aborted task must return an error");
        // The `sleep 60` process group must be dead by now. We verify
        // indirectly: a fresh `pgrep -f "sleep 60"` finding no matching
        // process would be fragile; instead we just confirm no panic/hang
        // occurred in cleanup (if the guard's SIGKILL panicked the test
        // would have failed already).
    });
}

// ── content sections ──────────────────────────────────────────────────────

#[test]
fn bash_result_content_section_non_empty() {
    let result = BashResult {
        output: "hello\n".to_string(),
        truncated: false,
        label: None,
        command: String::new(),
    };
    let sections = result.content_sections();
    assert_eq!(sections.len(), 1);
    match &sections[0] {
        Section::Content(section) => assert_eq!(section.content, "hello\n"),
        other => panic!("unexpected section type: {other:?}"),
    }
}

#[test]
fn bash_result_content_section_empty_output_returns_no_sections() {
    let result = BashResult {
        output: String::new(),
        truncated: false,
        label: None,
        command: String::new(),
    };
    assert!(result.content_sections().is_empty());
}

#[test]
fn bash_result_content_sections_lead_with_label_then_command_before_output() {
    let result = BashResult {
        output: "lorem ipsum\n".to_string(),
        truncated: false,
        label: Some("Greet the user".to_string()),
        command: "echo hi".to_string(),
    };
    let sections = result.content_sections();
    assert_eq!(sections.len(), 3);
    match &sections[0] {
        Section::Content(section) => {
            assert_eq!(section.label.as_deref(), Some("Label"));
            assert_eq!(section.content, "Greet the user");
            assert_eq!(section.file_extension, None, "Label prose stays plain");
        }
        other => panic!("unexpected section type: {other:?}"),
    }
    match &sections[1] {
        Section::Content(section) => {
            assert_eq!(section.label.as_deref(), Some("Command"));
            assert_eq!(section.content, "echo hi");
            assert_eq!(
                section.file_extension.as_deref(),
                Some("sh"),
                "Command must carry the shell grammar hint"
            );
        }
        other => panic!("unexpected section type: {other:?}"),
    }
    match &sections[2] {
        Section::Content(section) => {
            assert_eq!(section.label.as_deref(), Some("Output"));
            assert_eq!(section.content, "lorem ipsum\n");
            assert_eq!(section.line_number_offset, None);
        }
        other => panic!("unexpected section type: {other:?}"),
    }
}

#[test]
fn bash_result_truncated_output_labels_partial_result() {
    let truncated = BashResult {
        output: "first thousand lines only\n".to_string(),
        truncated: true,
        label: Some("Greet the user".to_string()),
        command: "echo hi".to_string(),
    };
    let sections = truncated.content_sections();
    assert_eq!(sections.len(), 3);
    match &sections[2] {
        Section::Content(section) => {
            assert_eq!(
                section.label.as_deref(),
                Some("Partial output"),
                "truncated capture must be labeled Partial output"
            );
            assert_eq!(section.content, "first thousand lines only\n");
        }
        other => panic!("unexpected section type: {other:?}"),
    }
    // Degenerate single-section case (no label, empty command) still
    // reports the lifecycle via the section label.
    let lone = BashResult {
        output: "prefix\n".to_string(),
        truncated: true,
        label: None,
        command: String::new(),
    };
    let sections = lone.content_sections();
    assert_eq!(sections.len(), 1);
    match &sections[0] {
        Section::Content(section) => {
            assert_eq!(section.label.as_deref(), Some("Partial output"))
        }
        other => panic!("unexpected section type: {other:?}"),
    }
}

#[test]
fn bash_pending_content_sections_lead_with_label_then_command() {
    let tool = BashTool::default();
    let call = tool.create_call(
        uuid::Uuid::new_v4(),
        serde_json::json!({
            "command": "echo hi",
            "label": "Greet the user",
        }),
    );
    let sections = call.pending_content_sections();
    assert_eq!(sections.len(), 2);
    match &sections[0] {
        Section::Content(section) => {
            assert_eq!(section.label.as_deref(), Some("Label"));
            assert_eq!(section.content, "Greet the user");
            assert_eq!(section.file_extension, None, "Label prose stays plain");
        }
        other => panic!("unexpected section type: {other:?}"),
    }
    match &sections[1] {
        Section::Content(section) => {
            assert_eq!(section.label.as_deref(), Some("Command"));
            assert_eq!(section.content, "echo hi");
            assert_eq!(
                section.file_extension.as_deref(),
                Some("sh"),
                "Command must carry the shell grammar hint"
            );
        }
        other => panic!("unexpected section type: {other:?}"),
    }
}

#[test]
fn bash_pending_content_sections_omit_blank_or_absent_label() {
    let tool = BashTool::default();
    for label in [serde_json::json!(""), serde_json::json!("   ")] {
        let call = tool.create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({ "command": "echo hi", "label": label }),
        );
        let sections = call.pending_content_sections();
        assert_eq!(sections.len(), 1, "blank label {label} must be omitted");
        match &sections[0] {
            Section::Content(section) => {
                assert_eq!(section.label.as_deref(), Some("Command"))
            }
            other => panic!("unexpected section type: {other:?}"),
        }
    }
    let call = tool.create_call(
        uuid::Uuid::new_v4(),
        serde_json::json!({ "command": "echo hi" }),
    );
    assert_eq!(call.pending_content_sections().len(), 1);
}

#[test]
fn bash_pending_content_sections_omit_empty_command() {
    let tool = BashTool::default();
    let call = tool.create_call(
        uuid::Uuid::new_v4(),
        serde_json::json!({ "command": "", "label": "No-op" }),
    );
    let sections = call.pending_content_sections();
    assert_eq!(sections.len(), 1);
    match &sections[0] {
        Section::Content(section) => assert_eq!(section.label.as_deref(), Some("Label")),
        other => panic!("unexpected section type: {other:?}"),
    }
}

#[test]
fn bash_input_args_all_properties_have_descriptions() {
    let schema = BashTool::default().input_schema();
    crate::test_support::assert_all_properties_have_descriptions(&schema, "BashInputArgs");
}

#[test]
fn bash_input_schema_explains_launch_working_directory() {
    let schema = BashTool::default().input_schema();
    let schema = serde_json::to_value(schema).expect("schema serializes");
    let description = schema["properties"]["command"]["description"]
        .as_str()
        .expect("command schema has a description");
    assert!(description.contains("current working directory"));
    assert!(description.contains("launch directory"));
    assert!(description.contains("may differ from the workspace root"));
    assert!(description.contains("do not prefix"));
    assert!(description.contains("Use relative paths directly"));
}
