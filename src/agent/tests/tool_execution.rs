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

#[test]
fn user_visible_tool_failures_are_written_to_the_log() {
    let log = capture_logs(async {
        let script = vec![MockEvent::Delta(DeltaChunk {
            tool_call_index: 0,
            tool_call_id: Some("call-1".to_string()),
            function_name: Some("missing_tool".to_string()),
            arguments_fragment: Some("{}".to_string()),
        })];
        let engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
            Arc::new(MockProvider::with_script(script, Duration::from_millis(0))),
            EngineConfig {
                provider_connection: "mock".to_string(),
                model: "test-model".to_string(),
                max_output_tokens: None,
                temperature: None,
                context_length: None,
                api_base_url: None,
                api_key: None,
                reasoning: None,

                compact_target_ratio: 0.5,
                soft_compaction_threshold: 0.7,
                hard_compaction_threshold: 0.9,
            },
        ));
        let (mut agent, mut ui_rx) = AgentLoop::new(engine, Arc::new(ToolRegistry::new()));
        let handle = agent.run();
        agent
            .send_command(AgentCommand::Prompt("trigger tool failure".to_string()))
            .await;

        loop {
            let update = ui_rx
                .recv()
                .await
                .expect("agent should emit a tool error update");
            if matches!(update, UiUpdate::ToolError { .. }) {
                break;
            }
        }

        drop(agent);
        handle
            .await
            .expect("agent task should not panic")
            .expect("agent should stop cleanly after the channel closes");
    });

    assert!(
        log.contains("tool failed"),
        "user-visible tool failures must be logged: {log}"
    );
    assert!(
        log.contains("Unknown tool 'missing_tool'"),
        "the log must include the tool failure diagnostic: {log}"
    );
}

#[test]
fn tool_execution_log_events_carry_spanned_tool_call_id() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let write_path = dir.path().join("out.txt");
    let log = capture_logs(async {
        let id = Uuid::new_v4();
        let (agent_tx, mut agent_rx) = mpsc::channel(8);
        let registry = tools::default_registry(
            std::sync::Arc::new(std::sync::RwLock::new(crate::sandbox::Sandbox::new())),
            tools::ToolRegistryConfig::default(),
        )
        .expect("valid sandbox fixture");
        let pending = PendingTool::new(
            registry
                .create_call(
                    "write",
                    id,
                    serde_json::json!({
                        "path": write_path.display().to_string(),
                        // Deliberately not lowercase-hex-only: a `Uuid::new_v4()`
                        // (used below as `tool_call_id`) is rendered into the log
                        // and consists solely of lowercase hex digits and hyphens,
                        // so a hex-only content literal (e.g. "abc") can rarely but
                        // genuinely collide with a random id substring and false-
                        // positive the "must not log content" assertion below.
                        "content": "XYZ",
                    }),
                )
                .expect("write tool registered"),
        );
        let _cancel = pending.execute(agent_tx, 0, None, None);
        tokio::time::timeout(Duration::from_secs(2), async {
            while let Some((_generation, event)) = agent_rx.recv().await {
                if matches!(event, AgentEvent::ToolDone { .. }) {
                    break;
                }
            }
        })
        .await
        .expect("tool completes in time");
    });
    let contents = log;
    assert!(
        contents.contains("tool_execute{tool=write"),
        "tool span with its tool field must be rendered: {contents}"
    );
    assert!(
        contents.contains("tool_call_id="),
        "tool call id must be attached to the tool's log events: {contents}"
    );
    assert!(
        contents.contains("wrote file"),
        "the write tool's log event must be inside the tool span: {contents}"
    );
    assert!(
        !contents.contains("XYZ"),
        "the write tool must not log the written content: {contents}"
    );
    let written = std::fs::read_to_string(&write_path).expect("read written file");
    assert_eq!(written, "XYZ");
}

struct SlowFirstPollCall {
    inner: Box<dyn ToolCall>,
}

impl ToolCall for SlowFirstPollCall {
    fn id(&self) -> Uuid {
        self.inner.id()
    }
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn arguments(&self) -> &serde_json::Value {
        self.inner.arguments()
    }
    fn timeout_secs(&self) -> u64 {
        0
    }
    fn argument_order(&self, key: &str) -> usize {
        self.inner.argument_order(key)
    }
    fn non_default_redacted_arguments(&self) -> Vec<(String, serde_json::Value)> {
        self.inner.non_default_redacted_arguments()
    }
    fn run(
        self: Box<Self>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'static, Result<Box<dyn tools::ToolCallResult>, tools::ToolError>> {
        Box::pin(async move {
            std::thread::sleep(Duration::from_millis(30));
            std::future::pending().await
        })
    }
}

struct CooperatingCancellationCall {
    id: Uuid,
    arguments: serde_json::Value,
    started: Arc<tokio::sync::Notify>,
    cancellation_delay: Duration,
}

impl ToolCall for CooperatingCancellationCall {
    fn id(&self) -> Uuid {
        self.id
    }
    fn name(&self) -> &str {
        "cooperating"
    }
    fn arguments(&self) -> &serde_json::Value {
        &self.arguments
    }
    fn timeout_secs(&self) -> u64 {
        30
    }
    fn argument_order(&self, _key: &str) -> usize {
        usize::MAX
    }
    fn non_default_redacted_arguments(&self) -> Vec<(String, serde_json::Value)> {
        vec![]
    }
    fn run(
        self: Box<Self>,
        cancel: CancellationToken,
    ) -> BoxFuture<'static, Result<Box<dyn tools::ToolCallResult>, tools::ToolError>> {
        Box::pin(async move {
            self.started.notify_one();
            cancel.cancelled().await;
            tokio::time::sleep(self.cancellation_delay).await;
            Err(tools::ToolError::failed_with_output(
                "cooperating",
                "aborted by user",
                "collected output".to_string(),
                true,
            ))
        })
    }
}

#[test]
fn cooperating_tool_result_wins_over_cancellation_drop() {
    crate::test_support::run_locked(async {
        let started = Arc::new(tokio::sync::Notify::new());
        let (sender, mut receiver) = mpsc::channel(2);
        let cancel = PendingTool::new(Box::new(CooperatingCancellationCall {
            id: Uuid::new_v4(),
            arguments: serde_json::json!({}),
            started: Arc::clone(&started),
            cancellation_delay: Duration::ZERO,
        }))
        .execute(sender, 0, None, None);

        tokio::time::timeout(Duration::from_secs(1), started.notified())
            .await
            .expect("cooperating tool starts");
        cancel.cancel();

        let (_, event) = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
            .await
            .expect("cooperating tool returns its own outcome")
            .expect("event channel remains open");
        match event {
            AgentEvent::ToolError {
                error,
                output,
                is_output_truncated,
                duration_measured,
                content_sections,
                ..
            } => {
                assert!(error.contains("aborted by user"), "{error}");
                assert_eq!(output.as_deref(), Some("collected output"));
                assert!(is_output_truncated);
                assert!(duration_measured);
                assert!(content_sections.iter().any(|section| matches!(
                    section,
                    tools::Section::Content(tools::ContentSection { label, content, .. })
                        if label.as_deref() == Some("Partial output")
                            && content == "collected output"
                )));
            }
            other => panic!("expected cooperating ToolError, got {other:?}"),
        }
    });
}

#[test]
fn cooperative_tool_can_finish_partial_output_after_cancellation() {
    crate::test_support::run_locked(async {
        let started = Arc::new(tokio::sync::Notify::new());
        let (sender, mut receiver) = mpsc::channel(2);
        let cancel = PendingTool::new(Box::new(CooperatingCancellationCall {
            id: Uuid::new_v4(),
            arguments: serde_json::json!({}),
            started: Arc::clone(&started),
            cancellation_delay: Duration::from_millis(50),
        }))
        .execute(sender, 0, None, None);

        tokio::time::timeout(Duration::from_secs(1), started.notified())
            .await
            .expect("cooperating tool starts");
        cancel.cancel();

        let (_, event) = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
            .await
            .expect("cooperating tool returns its own outcome")
            .expect("event channel remains open");
        match event {
            AgentEvent::ToolError { output, .. } => {
                assert_eq!(output.as_deref(), Some("collected output"));
            }
            other => panic!("expected cooperating ToolError, got {other:?}"),
        }
    });
}

#[test]
fn bash_cancellation_through_executor_preserves_partial_output() {
    crate::test_support::run_locked(async {
        let directory = tempfile::TempDir::new().expect("tempdir");
        let started_marker = directory.path().join("started");
        let command = format!(
            "printf 'first line\\nsecond line\\n'; touch '{}'; sleep 30",
            started_marker.display()
        );
        let sandbox =
            crate::SandboxContext::new(Arc::new(std::sync::RwLock::new(crate::Sandbox::new())));
        let tool = tools::bash::BashTool::with_timeout(30, sandbox);
        let call = tools::Tool::create_call(
            &tool,
            Uuid::new_v4(),
            serde_json::json!({"command": command}),
        );
        let (sender, mut receiver) = mpsc::channel(2);
        let cancel = PendingTool::new(call).execute(sender, 0, None, None);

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

        let (_, event) = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
            .await
            .expect("bash returns after cancellation")
            .expect("event channel remains open");
        match event {
            AgentEvent::ToolError {
                output,
                is_output_truncated,
                content_sections,
                ..
            } => {
                let output = output.expect("partial output reaches the tool event");
                assert!(output.contains("first line"), "{output:?}");
                assert!(output.contains("second line"), "{output:?}");
                assert!(is_output_truncated);
                assert!(content_sections.iter().any(|section| matches!(
                    section,
                    tools::Section::Content(tools::ContentSection { label, content, .. })
                        if label.as_deref() == Some("Partial output") && content == &output
                )));
            }
            other => panic!("expected bash ToolError, got {other:?}"),
        }
    });
}

#[test]
fn outer_timeout_reports_actual_time_after_tool_first_poll() {
    crate::test_support::run_locked(async {
        let registry = tools::default_registry(
            Arc::new(std::sync::RwLock::new(crate::sandbox::Sandbox::new())),
            tools::ToolRegistryConfig::default(),
        )
        .expect("registry");
        let inner = registry
            .create_call(
                "bash",
                Uuid::new_v4(),
                serde_json::json!({"command":"true"}),
            )
            .unwrap();
        let (sender, mut receiver) = mpsc::channel(2);
        PendingTool::new(Box::new(SlowFirstPollCall { inner })).execute(sender, 0, None, None);
        let (_, event) = tokio::time::timeout(Duration::from_secs(3), receiver.recv())
            .await
            .unwrap()
            .unwrap();
        match event {
            AgentEvent::ToolError {
                duration,
                duration_measured,
                ..
            } => {
                assert!(duration_measured);
                assert!(duration >= Duration::from_millis(25), "{duration:?}")
            }
            other => panic!("expected timeout, got {other:?}"),
        }
    });
}

#[test]
fn cancellation_before_first_poll_never_emits_a_measured_outcome() {
    crate::test_support::run_locked(async {
        let registry = tools::default_registry(
            Arc::new(std::sync::RwLock::new(crate::sandbox::Sandbox::new())),
            tools::ToolRegistryConfig::default(),
        )
        .expect("registry");
        let inner = registry
            .create_call(
                "bash",
                Uuid::new_v4(),
                serde_json::json!({"command":"true"}),
            )
            .unwrap();
        let (sender, mut receiver) = mpsc::channel(2);
        let cancel =
            PendingTool::new(Box::new(SlowFirstPollCall { inner })).execute(sender, 0, None, None);
        cancel.cancel();
        let (_, event) = tokio::time::timeout(Duration::from_secs(3), receiver.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(event, AgentEvent::ToolKilled { .. }));
    });
}

#[test]
fn bash_outcomes_keep_output_and_measured_duration() {
    crate::test_support::run_locked(async {
        let sandbox =
            crate::SandboxContext::new(Arc::new(std::sync::RwLock::new(crate::Sandbox::new())));
        let tool = tools::bash::BashTool::with_timeout(1, sandbox);
        for (command, succeeds) in [
            ("echo success", true),
            ("echo failed; exit 3", false),
            ("echo partial; sleep 30", false),
        ] {
            let (sender, mut receiver) = mpsc::channel(2);
            let call = tools::Tool::create_call(
                &tool,
                Uuid::new_v4(),
                serde_json::json!({"command":command}),
            );
            PendingTool::new(call).execute(sender, 0, None, None);
            let (_, event) = tokio::time::timeout(Duration::from_secs(8), receiver.recv())
                .await
                .unwrap()
                .unwrap();
            match event {
                AgentEvent::ToolDone {
                    result,
                    duration_measured,
                    ..
                } if succeeds => {
                    assert!(duration_measured);
                    assert!(result.contains("success"));
                }
                AgentEvent::ToolError {
                    output,
                    duration,
                    duration_measured,
                    ..
                } if !succeeds => {
                    assert!(duration_measured);
                    assert!(output.unwrap().contains(if command.contains("partial") {
                        "partial"
                    } else {
                        "failed"
                    }));
                    if command.contains("partial") {
                        assert!(duration >= Duration::from_millis(800));
                    }
                }
                other => panic!("unexpected outcome: {other:?}"),
            }
        }
    });
}

#[test]
fn bash_tool_receives_the_session_id_passed_to_execute() {
    crate::test_support::run_locked(async {
        let (agent_tx, mut agent_rx) = mpsc::channel(8);
        let registry = tools::default_registry(
            std::sync::Arc::new(std::sync::RwLock::new(crate::sandbox::Sandbox::new())),
            tools::ToolRegistryConfig::default(),
        )
        .expect("valid sandbox fixture");
        let session_id = Uuid::new_v4();
        let pending = PendingTool::new(
            registry
                .create_call(
                    "bash",
                    Uuid::new_v4(),
                    serde_json::json!({"command": "echo \"$YLVA_SESSION_ID\""}),
                )
                .expect("bash tool registered"),
        );
        let _cancel = pending.execute(agent_tx, 0, None, Some(session_id));
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some((_generation, event)) = agent_rx.recv().await {
                if let AgentEvent::ToolDone { result, .. } = event {
                    return result;
                }
            }
            panic!("no tool result");
        })
        .await
        .expect("tool completes in time");
        assert!(result.contains(&session_id.to_string()), "{result}");
    });
}
