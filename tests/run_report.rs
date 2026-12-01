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

//! The opt-in live run report (`YLVA_RUN_REPORT_PATH`) of a headless run,
//! asserted through the compiled binary.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;
use ylva::YLVA_HOME_ENVIRONMENT_VARIABLE;

mod common;

use common::mock_llm_server::{content_frame, tool_call_frame, MockLlmConfig, MockLlmServer};

fn usage_frame() -> String {
    let payload = serde_json::json!({
        "choices": [],
        "usage": {
            "prompt_tokens": 11,
            "completion_tokens": 7,
            "completion_tokens_details": {"reasoning_tokens": 3}
        }
    });
    format!("data: {payload}\n\n")
}

async fn run_headless(
    home: &Path,
    provider_base_url: &str,
    report_path: Option<&str>,
    extra_arguments: &[&str],
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ylva"));
    command
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env(YLVA_HOME_ENVIRONMENT_VARIABLE, home)
        .env("OLLAMA_BASE_URL", provider_base_url)
        .current_dir(home)
        .args(["--no-tui", "--prompt", "run it"])
        .args(extra_arguments)
        .stdin(Stdio::null());
    if let Some(report_path) = report_path {
        command.env("YLVA_RUN_REPORT_PATH", report_path);
    }
    tokio::task::spawn_blocking(move || command.output().expect("run ylva"))
        .await
        .expect("join")
}

fn read_report(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path).expect("report file")).expect("valid JSON")
}

#[tokio::test(flavor = "multi_thread")]
async fn final_report_carries_counters_and_reported_usage() {
    let server = MockLlmServer::start(MockLlmConfig {
        frames: vec![content_frame("hello"), usage_frame()],
        end_after_frames: true,
        ..MockLlmConfig::default()
    })
    .await
    .expect("mock server starts");
    let home = TempDir::new().unwrap();

    let output = run_headless(
        home.path(),
        &server.base_url(),
        Some("reports/run.json"),
        &[],
    )
    .await;

    assert_eq!(output.status.code(), Some(0));
    let report = read_report(&home.path().join("reports/run.json"));
    assert_eq!(report["exit_code"], 0);
    assert_eq!(report["turns"], 1);
    assert_eq!(report["tool_calls"], 0);
    assert_eq!(report["tool_calls_by_name"], serde_json::json!({}));
    // Every model request (the reply and the title request) reports the same usage.
    let requests = report["reported_input_tokens"].as_u64().unwrap() / 11;
    assert!(requests >= 1);
    assert_eq!(report["reported_input_tokens"], 11 * requests);
    assert_eq!(report["reported_output_tokens"], 7 * requests);
    assert_eq!(report["reported_reasoning_tokens"], 3 * requests);
    assert!(report["estimated_input_tokens"].as_u64().unwrap() > 0);
    assert!(report.get("costs").is_none());
    assert!(report["session_id"].as_str().is_some());
    assert!(report["started_at"].as_str().unwrap().ends_with('Z'));
    let leftovers: Vec<_> = std::fs::read_dir(home.path().join("reports"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "no temporary file may remain");
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_failure_is_reported_as_general_error() {
    let server = MockLlmServer::start(MockLlmConfig {
        statuses: vec![400],
        fallback_status: 400,
        ..MockLlmConfig::default()
    })
    .await
    .expect("mock server starts");
    let home = TempDir::new().unwrap();

    let output = run_headless(home.path(), &server.base_url(), Some("run.json"), &[]).await;

    assert_eq!(output.status.code(), Some(1));
    let report = read_report(&home.path().join("run.json"));
    assert_eq!(report["exit_code"], 1);
    assert!(report["reported_input_tokens"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn unset_variable_creates_no_report() {
    let server = MockLlmServer::start(MockLlmConfig {
        frames: vec![content_frame("hello")],
        end_after_frames: true,
        ..MockLlmConfig::default()
    })
    .await
    .expect("mock server starts");
    let home = TempDir::new().unwrap();

    let output = run_headless(home.path(), &server.base_url(), None, &[]).await;

    assert_eq!(output.status.code(), Some(0));
    assert!(!home.path().join("run.json").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn bash_children_neither_see_nor_overwrite_the_report() {
    let server = MockLlmServer::start_with_connection_frames(
        MockLlmConfig {
            frames: vec![content_frame("done")],
            end_after_frames: true,
            ..MockLlmConfig::default()
        },
        vec![
            vec![tool_call_frame(
                0,
                "bash",
                r#"{"command":"echo \"[${YLVA_RUN_REPORT_PATH-unset}]\" > child-view.txt; echo \"$YLVA_SESSION_ID\" > child-session.txt; echo clobbered > \"${YLVA_RUN_REPORT_PATH:-ignored.txt}\""}"#,
            )],
            vec![content_frame("done")],
        ],
    )
    .await
    .expect("mock server starts");
    let home = TempDir::new().unwrap();

    let output = run_headless(
        home.path(),
        &server.base_url(),
        Some("run.json"),
        &["--auto-approve-bash"],
    )
    .await;

    assert_eq!(output.status.code(), Some(0));
    let child_view = std::fs::read_to_string(home.path().join("child-view.txt")).unwrap();
    assert_eq!(child_view.trim(), "[unset]");
    let report = read_report(&home.path().join("run.json"));
    let child_session = std::fs::read_to_string(home.path().join("child-session.txt")).unwrap();
    assert_eq!(child_session.trim(), report["session_id"].as_str().unwrap());
    assert_eq!(report["tool_calls"], 1);
    assert_eq!(report["tool_calls_completed"], 1);
    assert_eq!(report["tool_calls_by_name"]["bash"]["total"], 1);
    assert_eq!(report["tool_calls_by_name"]["bash"]["completed"], 1);
    assert_eq!(report["turns"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn denied_tool_calls_are_counted_per_tool() {
    let server = MockLlmServer::start_with_connection_frames(
        MockLlmConfig {
            frames: vec![content_frame("done")],
            end_after_frames: true,
            ..MockLlmConfig::default()
        },
        vec![
            vec![tool_call_frame(0, "bash", r#"{"command":"echo hi"}"#)],
            vec![content_frame("done")],
        ],
    )
    .await
    .expect("mock server starts");
    let home = TempDir::new().unwrap();

    run_headless(home.path(), &server.base_url(), Some("run.json"), &[]).await;

    let report = read_report(&home.path().join("run.json"));
    assert_eq!(report["tool_calls"], 1);
    assert_eq!(report["tool_calls_denied"], 1);
    assert_eq!(report["tool_calls_completed"], 0);
    assert_eq!(report["tool_calls_by_name"]["bash"]["denied"], 1);
}
