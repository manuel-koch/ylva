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
use crate::agent::tools::Tool;

fn result_event(id: Uuid, name: &str, result: String, complete: bool) -> AgentEvent {
    AgentEvent::ToolDone {
        id,
        name: name.into(),
        result: result.clone(),
        requires_complete_delivery: complete,
        display_result: Some(result),
        result_metadata: Some(serde_json::json!({"source": "/skill/SKILL.md"})),
        result_metadata_schema: None,
        summary: vec![],
        duration: Duration::ZERO,
        duration_measured: true,
        content_sections: vec![],
        attachments: vec![],
    }
}

fn delivery_run_state() -> (RunState, mpsc::Receiver<UiUpdate>) {
    let (mut state, updates) = run_state();
    state.engine = Arc::new(crate::EngineImpl::new(
        Arc::new(crate::MockProvider::new(vec![], Duration::ZERO)),
        crate::EngineConfig {
            context_length: Some(4_000),
            ..state.engine.config()
        },
    ));
    state.own_run_id = Some(Uuid::new_v4());
    (state, updates)
}

#[test]
fn ordinary_terminal_updates_match_persisted_duration_and_availability() {
    crate::test_support::run_locked(async {
        for (is_error, duration_measured, duration) in [
            (false, true, Duration::ZERO),
            (false, true, Duration::from_millis(123)),
            (false, false, Duration::from_secs(3)),
            (true, true, Duration::ZERO),
            (true, true, Duration::from_millis(123)),
            (true, false, Duration::from_secs(3)),
        ] {
            let (mut state, mut updates) = run_state();
            state.max_tool_iterations = 0;
            let id = Uuid::new_v4();
            let event = if is_error {
                AgentEvent::ToolError {
                    id,
                    name: "read".into(),
                    error: "failed".into(),
                    output: None,
                    is_output_truncated: false,
                    duration,
                    duration_measured,
                    content_sections: vec![],
                }
            } else {
                let mut event = result_event(id, "read", "ok".into(), false);
                if let AgentEvent::ToolDone {
                    duration: elapsed,
                    duration_measured: measured,
                    ..
                } = &mut event
                {
                    *elapsed = duration;
                    *measured = duration_measured;
                }
                event
            };
            state.handle_agent_event(1, event).await;
            let update = updates.recv().await.unwrap();
            let (ui_duration, ui_available) = match update {
                UiUpdate::ToolDone {
                    duration,
                    duration_available,
                    ..
                }
                | UiUpdate::ToolError {
                    duration,
                    duration_available,
                    ..
                } => (duration, duration_available),
                other => panic!("unexpected update: {other:?}"),
            };
            let outcome = state
                .context
                .messages()
                .iter()
                .find(|message| {
                    matches!(
                        message,
                        Message::ToolResult { .. } | Message::ToolError { .. }
                    )
                })
                .unwrap();
            let (persisted_duration, persisted_measured) = match outcome {
                Message::ToolResult { value } => (value.duration, value.duration_measured),
                Message::ToolError {
                    duration,
                    duration_measured,
                    ..
                } => (*duration, *duration_measured),
                _ => unreachable!(),
            };
            assert_eq!((ui_duration, ui_available), (duration, duration_measured));
            assert_eq!(
                (persisted_duration, persisted_measured),
                (ui_duration, ui_available)
            );
        }
    });
}

#[test]
fn complete_delivery_rechecks_live_allowance_and_queued_sharing() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = delivery_run_state();
        let id = Uuid::new_v4();
        let allowance = tool_output_token_limit(
            "load_skill",
            &state.context,
            &[],
            state.engine.effective_context_length(),
            &[],
        )
        .unwrap();
        let text = " instructions".repeat(allowance / 2 + 20);
        assert!(matches!(
            state.enforce_complete_delivery(result_event(id, "load_skill", text.clone(), true)),
            AgentEvent::ToolDone { .. }
        ));
        let tool = tools::read::ReadTool::new(crate::SandboxContext::new(Arc::new(
            std::sync::RwLock::new(crate::Sandbox::new()),
        )));
        state.pending_tools.push_back(PendingTool::new(
            tool.create_call(Uuid::new_v4(), serde_json::json!({"path":"unused"})),
        ));
        assert!(
            matches!(state.enforce_complete_delivery(result_event(id, "load_skill", text.clone(), true)), AgentEvent::ToolError { id: error_id, .. } if id == error_id)
        );
        state.pending_tools.clear();
        state
            .context
            .push_async_harness_notice(" live context change".repeat(allowance));
        assert!(matches!(
            state.enforce_complete_delivery(result_event(id, "load_skill", text.clone(), true)),
            AgentEvent::ToolError { .. }
        ));
        assert!(matches!(
            state.enforce_complete_delivery(result_event(id, "read", text.clone(), false)),
            AgentEvent::ToolDone { .. }
        ));
        assert!(matches!(
            state.enforce_complete_delivery(result_event(id, "agent_finish", text, true)),
            AgentEvent::ToolDone { .. }
        ));
    });
}

#[test]
fn complete_delivery_rejection_persists_one_error_and_never_success() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = delivery_run_state();
        state.max_tool_iterations = 0;
        let directory = tempfile::tempdir().unwrap();
        let store = crate::Store::create(
            directory.path(),
            directory.path(),
            Uuid::new_v4(),
            "mock",
            "model",
            None,
        )
        .unwrap();
        state.context.set_store(store.clone());
        let id = Uuid::new_v4();
        state.context.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            vec![ToolCallRequest {
                id,
                name: "load_skill".into(),
                arguments: serde_json::json!({"name":"example"}),
                persisted_title_arguments: vec![],
            }],
        );
        state
            .handle_agent_event(
                1,
                result_event(id, "load_skill", " too large".repeat(4_000), true),
            )
            .await;
        assert_eq!(state.context.messages().iter().filter(|message| matches!(message, Message::ToolError { id: error_id, error, duration_measured: true, .. } if *error_id == id && error.contains("complete result exceeds"))).count(), 1);
        assert!(!state
            .context
            .messages()
            .iter()
            .any(|message| matches!(message, Message::ToolResult { .. })));
        assert!(
            matches!(updates.recv().await, Some(UiUpdate::ToolError { id: error_id, duration: Duration::ZERO, duration_available: true, .. }) if id == error_id)
        );
        // A title command is a writer barrier after the queued transcript events.
        store.set_title("barrier".into()).await.unwrap();
        let replayed = crate::Store::read_messages(store.path()).unwrap();
        assert_eq!(replayed.iter().filter(|message| matches!(message, Message::ToolError { id: error_id, .. } if *error_id == id)).count(), 1);
        assert!(!replayed
            .iter()
            .any(|message| matches!(message, Message::ToolResult { .. })));
    });
}

#[test]
fn complete_delivery_success_is_unprojected_ordinary_results_remain_bounded_and_stale_results_drop()
{
    crate::test_support::run_locked(async {
        let (mut state, _updates) = delivery_run_state();
        state.max_tool_iterations = 0;
        let id = Uuid::new_v4();
        state
            .handle_agent_event(0, result_event(id, "load_skill", "stale".into(), true))
            .await;
        assert!(!state
            .context
            .messages()
            .iter()
            .any(|message| matches!(message, Message::ToolResult { .. })));
        state
            .handle_agent_event(
                1,
                result_event(id, "load_skill", "Complete body".into(), true),
            )
            .await;
        assert_eq!(
            state.context.messages().last(),
            state.context.model_messages().last()
        );
        let id = Uuid::new_v4();
        state
            .handle_agent_event(
                1,
                result_event(id, "read", " ordinary output".repeat(4_000), false),
            )
            .await;
        let model = state.context.model_messages();
        let canonical_result = state
            .context
            .messages()
            .iter()
            .find(|message| matches!(message, Message::ToolResult { value } if value.id == id))
            .unwrap();
        let projected_result = model
            .iter()
            .find(|message| matches!(message, Message::ToolResult { value } if value.id == id))
            .unwrap();
        assert!(
            canonical_result != projected_result,
            "ordinary result must retain its bounded projection"
        );
        assert!(
            matches!(canonical_result, Message::ToolResult { value } if value.result.len() > 50_000)
        );
    });
}

fn running_tool(id: Uuid, name: &str, user_abortable: bool) -> RunningTool {
    RunningTool::new(
        id,
        name.to_string(),
        user_abortable,
        CancellationToken::new(),
    )
}

fn run_state() -> (RunState, mpsc::Receiver<UiUpdate>) {
    let (ui_tx, ui_rx) = mpsc::channel(100);
    let (agent_tx, _agent_rx) = mpsc::channel(100);
    let (compaction, _compaction_rx) = compaction::CompactionRuntime::new(
        None,
        compaction::COMPACTION_SUMMARY_PROMPT.to_string(),
        Duration::from_secs(compaction::DEFAULT_COMPACTION_TIMEOUT_SECS),
    );
    (
        RunState {
            engine: crate::agent::tests::test_engine(),
            registry: Arc::new(ToolRegistry::new()),
            ui_tx,
            agent_tx,
            parent_cancel: None,
            system_prompt: None,
            own_run_id: None,
            subagent_manager: None,
            poll_pacing: Default::default(),
            max_tool_iterations: DEFAULT_MAX_TOOL_USE_ITERATIONS,
            batch_cap: MAX_EXECUTED_TOOL_CALLS_PER_BATCH,
            agent_type: None,
            current_store: Arc::new(Mutex::new(None)),
            store_for_commands: None,
            spawn_content_sections: HashMap::new(),
            is_subagent: true,
            context: Context::new(),
            compaction,
            startup_checks_finished: false,
            request_waiting_for_startup_checks: false,
            model_change_capacity_check: None,
            mode: AgentMode::Idle,
            current_cancel: None,
            active_tool: None,
            pending_steers: VecDeque::new(),
            parent_link: None,
            board: None,
            wait_interrupt: None,
            pending_model_changes: VecDeque::new(),
            pending_tools: VecDeque::new(),
            iterations: 0,
            clarify_started_at: None,
            generation: 1,
            cancelled_run_ids: std::collections::HashSet::new(),
            pending_subagent_finish_reprompt: false,
            iteration_cap_exceeded: None,
            stream_error: None,
            session_switch_frozen: false,
            finished_status: None,
            execution_span: tracing::Span::none(),
        },
        ui_rx,
    )
}

#[test]
fn grant_rechecks_link_to_the_published_subagent_request_without_reprompting() {
    let run_id = Uuid::new_v4();
    let call_id = Uuid::new_v4();
    let log = crate::test_support::capture_logs_with_format(
        crate::logging::LogFormat::Json,
        async {
            approval_trail::prime_trail_capture();
            let scope = tracing::info_span!("subagent", run_id = %run_id);
            async {
            let (mut state, mut updates) = run_state();
            state.execution_span = tracing::Span::current();
            state.own_run_id = Some(run_id);
            let sandbox = Arc::new(std::sync::RwLock::new(crate::Sandbox::new()));
            let grants = Arc::new(crate::grants::GrantState::new(
                sandbox.read().unwrap().sandbox_root.clone(),
            ));
            let mut registry = ToolRegistry::new();
            registry.register(Arc::new(tools::bash::BashTool::new(
                crate::SandboxContext::new(sandbox),
            )));
            state.registry = Arc::new(registry.with_grant_state(Some(grants.clone())));
            let command = "printf WATCH_INPUT_SECRET";
            let call = state.registry.create_call(
                "bash", call_id, serde_json::json!({"command": command}),
            ).unwrap();
            state.pending_tools.push_back(PendingTool::new(call));
            state.advance_tool_queue(false).await;
            assert!(matches!(updates.try_recv(), Ok(UiUpdate::ToolPending { id, run_id: Some(run), .. })
                if id == call_id && run == run_id));

            state.approve_pending_front_if_granted().await;
            assert!(updates.try_recv().is_err(), "an unmatched recheck must not reprompt");
            let grant = crate::grants::Grant::from_stored(crate::grants::GrantTool::Bash, None, Some(command)).unwrap();
            grants.add_temporary(grant);
            state.approve_pending_front_if_granted().await;
            assert!(matches!(updates.try_recv(), Ok(UiUpdate::ToolStart { id, .. }) if id == call_id));
            assert!(state.pending_tools.is_empty());
        }.instrument(scope).await;
        },
    );
    let records: Vec<serde_json::Value> = log
        .lines()
        .filter(|line| approval_trail::captured_trail_line(line))
        .map(|line| {
            assert!(!line.contains("WATCH_INPUT_SECRET"), "{line}");
            serde_json::from_str(line).unwrap()
        })
        .collect();
    let [pending, not_covered, covered, disposition] = records.as_slice() else {
        panic!("expected one admission, two rechecks and one disposition: {records:?}");
    };
    for record in &records {
        assert_eq!(record["level"], "INFO");
        assert_eq!(record["fields"]["tool_call_id"], call_id.to_string());
        assert!(
            record["spans"]
                .as_array()
                .unwrap()
                .iter()
                .any(|span| span["name"] == "subagent" && span["run_id"] == run_id.to_string()),
            "{record}"
        );
    }
    assert_eq!(pending["fields"]["phase"], "admission");
    for recheck in [not_covered, covered] {
        assert_eq!(recheck["fields"]["phase"], "grant_recheck");
        assert_eq!(recheck["fields"]["outcome"], "user_approval_required");
        assert_eq!(
            recheck["fields"]["parent_id"],
            pending["fields"]["record_id"]
        );
    }
    assert_ne!(
        not_covered["fields"]["record_id"],
        covered["fields"]["record_id"]
    );
    assert_eq!(disposition["fields"]["outcome"], "grant_matched");
    assert_eq!(
        disposition["fields"]["parent_id"],
        covered["fields"]["record_id"]
    );
    assert!(disposition["fields"]["grants"]
        .as_str()
        .unwrap()
        .starts_with("temporary:bash:"));
}

#[test]
fn path_tools_propose_home_relative_grants() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let sandbox = Arc::new(std::sync::RwLock::new(crate::Sandbox::new()));
        let context = crate::SandboxContext::new(sandbox.clone());
        let grants = Arc::new(crate::grants::GrantState::new(
            sandbox.read().unwrap().sandbox_root.clone(),
        ));
        let mut registry = ToolRegistry::new();
        registry.register(Arc::new(tools::read::ReadTool::new(context.clone())));
        registry.register(Arc::new(tools::write::WriteTool::new(context.clone())));
        registry.register(Arc::new(tools::edit::EditTool::new(context.clone())));
        registry.register(Arc::new(tools::search::SearchTool::new(context.clone())));
        registry.register(Arc::new(tools::glob::GlobTool::new(context)));
        state.registry = Arc::new(registry.with_grant_state(Some(grants)));
        for (name, arguments) in [
            ("read", serde_json::json!({"path":"~/notes/example.txt"})),
            (
                "write",
                serde_json::json!({"path":"~/notes/example.txt", "content":"example"}),
            ),
            (
                "edit",
                serde_json::json!({"path":"~/notes/example.txt", "mode":"search_replace", "old_string":"a", "new_string":"b"}),
            ),
            (
                "search",
                serde_json::json!({"path":"~/notes/example.txt", "pattern":"example"}),
            ),
            (
                "glob",
                serde_json::json!({"pattern":"~/notes/example.txt/*"}),
            ),
        ] {
            let id = Uuid::new_v4();
            let call = state
                .registry
                .create_call(name, id, arguments.clone())
                .unwrap();
            let mut pending = PendingTool::new(call);
            pending.original_arguments = Some(arguments);
            state.pending_tools.push_back(pending);
            state
                .handle_command(Some(AgentCommand::RequestGrantPreview { id }))
                .await;
            let UiUpdate::GrantPreview { preview, .. } = updates.try_recv().unwrap() else {
                panic!("expected preview")
            };
            assert_eq!(
                preview.rows[0].rule.as_deref(),
                Some("~/notes/example.txt"),
                "{name}"
            );
            state.pending_tools.pop_front();
        }
    });
}

#[test]
fn saved_grant_notice_distinguishes_a_merged_tool_from_a_new_entry() {
    crate::test_support::run_locked(async {
        // The same pending `write` call is saved twice: once into a file that
        // already has an `edit` entry for the same rule (merged), once into an
        // empty file (appended).
        for (existing, merged) in [
            (
                Some("[[grants]]\ntool = \"edit\"\nrule = \"./out.md\"\n"),
                true,
            ),
            (None, false),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(directory.path()).unwrap();
            let grants_path = crate::grants::GrantStore::grants_path(&root, "default");
            if let Some(contents) = existing {
                std::fs::create_dir_all(grants_path.parent().unwrap()).unwrap();
                std::fs::write(&grants_path, contents).unwrap();
            }
            let (store, grants) = crate::grants::GrantStore::load(&root, "default", None).unwrap();
            let grant_state = Arc::new(crate::grants::GrantState::with_persistent(
                root.clone(),
                grants,
                Some(store),
            ));
            let sandbox = Arc::new(std::sync::RwLock::new(crate::Sandbox::with_root(
                root.clone(),
            )));
            let mut registry = ToolRegistry::new();
            registry.register(Arc::new(tools::write::WriteTool::new(
                crate::SandboxContext::new(sandbox),
            )));
            let (mut state, mut updates) = run_state();
            state.registry = Arc::new(registry.with_grant_state(Some(grant_state)));
            state.own_run_id = Some(Uuid::new_v4());
            let call_id = Uuid::new_v4();
            state.pending_tools.push_back(PendingTool::new(
                state
                    .registry
                    .create_call(
                        "write",
                        call_id,
                        serde_json::json!({"path": "./out.md", "content": "x"}),
                    )
                    .unwrap(),
            ));
            state.advance_tool_queue(false).await;
            while let Ok(update) = updates.try_recv() {
                if matches!(update, UiUpdate::ToolPending { .. }) {
                    break;
                }
            }

            state
                .handle_command(Some(AgentCommand::GrantAndApprove {
                    id: call_id,
                    requests: vec![crate::grants::GrantRequest {
                        draft: crate::grants::GrantDraft {
                            tool: crate::grants::GrantTool::Write,
                            name: None,
                            rule: Some("./out.md".to_string()),
                        },
                        scope: crate::grants::GrantScope::Persistent,
                    }],
                    reload_snapshot: false,
                }))
                .await;

            let mut notices = Vec::new();
            while let Ok(update) = updates.try_recv() {
                if let UiUpdate::Notice { text, .. } = update {
                    notices.push(text);
                }
            }
            let notice = notices
                .into_iter()
                .find(|text| text.contains("grants.toml"))
                .expect("a persistent grant is announced");
            let saved = std::fs::read_to_string(&grants_path).unwrap();
            if merged {
                assert_eq!(
                    notice,
                    "Added write './out.md' to the existing entry in grants.toml. The changed \
                     file needs `ylva trust` before the next start."
                );
                assert!(saved.contains("tool = [\"edit\", \"write\"]"), "{saved}");
            } else {
                assert_eq!(
                    notice,
                    "Saved grant write './out.md' to grants.toml. The changed file needs \
                     `ylva trust` before the next start."
                );
                assert!(saved.contains("tool = \"write\""), "{saved}");
            }
        }
    });
}

#[test]
fn text_trail_records_only_effective_human_responses_and_excludes_clarify() {
    let log = crate::test_support::capture_logs_with_format(
        crate::logging::LogFormat::Text,
        async {
            approval_trail::prime_trail_capture();
            for approve in [true, false] {
                let (mut state, mut updates) = run_state();
                let mut registry = ToolRegistry::new();
                registry.register(Arc::new(tools::bash::BashTool::new(
                    crate::SandboxContext::new(Arc::new(std::sync::RwLock::new(
                        crate::Sandbox::new(),
                    ))),
                )));
                state.registry = Arc::new(registry);
                let id = Uuid::new_v4();
                let call = state
                    .registry
                    .create_call(
                        "bash",
                        id,
                        serde_json::json!({"command": "printf NEVER_LOG_THIS_INPUT"}),
                    )
                    .unwrap();
                state.pending_tools.push_back(PendingTool::new(call));
                state.advance_tool_queue(false).await;
                assert!(matches!(
                    updates.try_recv(),
                    Ok(UiUpdate::ToolPending { .. })
                ));
                state
                    .handle_command(Some(AgentCommand::ApproveTool { id: Uuid::new_v4() }))
                    .await;
                assert!(updates.try_recv().is_err());
                state
                    .handle_command(Some(if approve {
                        AgentCommand::ApproveTool { id }
                    } else {
                        AgentCommand::DenyTool {
                            id,
                            reason: "NEVER_LOG_THIS_REASON".into(),
                        }
                    }))
                    .await;
                let update = updates.try_recv().unwrap();
                if approve {
                    assert!(
                        matches!(update, UiUpdate::ToolStart { id: started, .. } if started == id)
                    );
                } else {
                    assert!(
                        matches!(update, UiUpdate::ToolError { error, .. } if error.contains("NEVER_LOG_THIS_REASON"))
                    );
                }
            }

            let (mut state, mut updates) = run_state();
            let mut registry = ToolRegistry::new();
            registry.register(Arc::new(tools::clarify::ClarifyTool));
            state.registry = Arc::new(registry);
            let call = state
                .registry
                .create_call(
                    "clarify",
                    Uuid::new_v4(),
                    serde_json::json!({"question": "Pick one"}),
                )
                .unwrap();
            state.pending_tools.push_back(PendingTool::new(call));
            state.advance_tool_queue(false).await;
            assert!(matches!(
                updates.try_recv(),
                Ok(UiUpdate::ClarifyPending { .. })
            ));
            state
                .handle_command(Some(AgentCommand::AnswerClarify("private answer".into())))
                .await;
            assert!(matches!(updates.try_recv(), Ok(UiUpdate::ToolDone { .. })));
        },
    );
    let records: Vec<_> = log
        .lines()
        .filter(|line| approval_trail::captured_trail_line(line))
        .collect();
    assert_eq!(records.len(), 4, "{records:?}");
    assert!(records
        .iter()
        .all(|line| line.contains("INFO") && !line.contains("NEVER_LOG_THIS")));
    assert!(records[1].contains("approve_once") && records[1].contains("parent_id="));
    assert!(records[3].contains("human_denied") && records[3].contains("parent_id="));
}

#[test]
fn clarify_answer_and_cancellation_preserve_optional_interaction_timing() {
    crate::test_support::run_locked(async {
        for (command, has_start) in [
            (AgentCommand::AnswerClarify("answer".into()), true),
            (AgentCommand::AbortClarify, true),
            (
                AgentCommand::Stop {
                    reason: String::new(),
                },
                true,
            ),
            (AgentCommand::AnswerClarify("answer".into()), false),
            (AgentCommand::AbortClarify, false),
        ] {
            let (mut state, mut updates) = run_state();
            state.max_tool_iterations = 0;
            let mut registry = ToolRegistry::new();
            registry.register(Arc::new(tools::clarify::ClarifyTool));
            state.registry = Arc::new(registry);
            let call = state
                .registry
                .create_call(
                    "clarify",
                    Uuid::new_v4(),
                    serde_json::json!({"question":"Pick one"}),
                )
                .unwrap();
            state.pending_tools.push_back(PendingTool::new(call));
            state.advance_tool_queue(false).await;
            assert!(matches!(
                updates.try_recv(),
                Ok(UiUpdate::ClarifyPending { .. })
            ));
            state.clarify_started_at =
                has_start.then(|| std::time::Instant::now() - Duration::from_secs(2));
            state.handle_command(Some(command)).await;
            let outcome = state
                .context
                .messages()
                .iter()
                .find(|message| {
                    matches!(
                        message,
                        Message::ToolResult { .. } | Message::ToolError { .. }
                    )
                })
                .unwrap();
            let (duration, measured) = match outcome {
                Message::ToolResult { value } => (value.duration, value.duration_measured),
                Message::ToolError {
                    duration,
                    duration_measured,
                    ..
                } => (*duration, *duration_measured),
                _ => unreachable!(),
            };
            assert_eq!(measured, has_start);
            let update = updates.try_recv().expect("clarify terminal update");
            match update {
                UiUpdate::ToolDone {
                    duration: ui_duration,
                    duration_available,
                    ..
                }
                | UiUpdate::ToolError {
                    duration: ui_duration,
                    duration_available,
                    ..
                } => {
                    assert_eq!((ui_duration, duration_available), (duration, measured));
                }
                other => panic!("unexpected update: {other:?}"),
            }
            if has_start {
                assert!(duration >= Duration::from_secs(2));
            } else {
                assert_eq!(duration, Duration::ZERO);
            }
            assert!(state.clarify_started_at.is_none());
        }
    });
}

#[test]
fn cancelled_runs_do_not_forward_late_child_updates() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let run_id = Uuid::new_v4();
        state.cancelled_run_ids.insert(run_id);
        state
            .forward_subagent_update(UiUpdate::SubagentStarted {
                run_id,
                call_id: Uuid::new_v4(),
                agent_type: "default".into(),
                task: "task".into(),
                label: "label".into(),
            })
            .await;
        state
            .forward_subagent_update(UiUpdate::ClarifyPending {
                id: Uuid::new_v4(),
                question: "late question".into(),
                context: None,
                choices: None,
                run_id: Some(run_id),
            })
            .await;
        assert!(updates.try_recv().is_err());
    });
}

#[test]
fn a_model_change_is_applied_at_once_when_idle_and_deferred_while_busy() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let command = || AgentCommand::RecordModelChanged {
            parameters: Default::default(),
            provider_connection: "local".to_string(),
            model: "small".to_string(),
        };
        let applied_count = |updates: &mut mpsc::Receiver<UiUpdate>| {
            let mut count = 0;
            while let Ok(update) = updates.try_recv() {
                count += usize::from(matches!(update, UiUpdate::ModelChangeApplied));
            }
            count
        };
        state.handle_command(Some(command())).await;
        assert!(state.pending_model_changes.is_empty());
        assert_eq!(applied_count(&mut updates), 1);

        state.mode = AgentMode::Streaming;
        state.handle_command(Some(command())).await;
        assert_eq!(state.pending_model_changes.len(), 1);
        assert_eq!(
            applied_count(&mut updates),
            0,
            "a busy turn keeps it pending"
        );

        state.mode = AgentMode::Idle;
        state.apply_pending_model_changes().await;
        assert!(state.pending_model_changes.is_empty());
        assert_eq!(applied_count(&mut updates), 1);
    });
}

#[test]
fn ignored_inputs_poll_again_instead_of_completing_an_idle_subagent() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let transcript = state.context.messages().to_vec();
        assert_eq!(
            state
                .handle_command(Some(AgentCommand::Prompt(String::new())))
                .await,
            LoopControl::PollAgain
        );
        assert_eq!(
            state
                .handle_agent_event(
                    0,
                    AgentEvent::StreamDone {
                        partial: "stale reply".to_string(),
                    },
                )
                .await,
            LoopControl::PollAgain
        );
        let run_id = Uuid::new_v4();
        state.cancelled_run_ids.insert(run_id);
        assert_eq!(
            state
                .handle_subagent_finish(crate::subagent_manager::FinishResult {
                    run_duration: None,
                    run_id,
                    call_id: Uuid::new_v4(),
                    origin: crate::subagent_manager::FinishResultOrigin::Runtime,
                    status: "success".to_string(),
                    result: Some("stale subagent result".to_string()),
                    error: None,
                    sources: vec![],
                })
                .await,
            LoopControl::PollAgain
        );
        assert_eq!(state.mode, AgentMode::Idle);
        assert_eq!(state.context.messages(), transcript);
        assert!(updates.try_recv().is_err());
        assert!(!state.cancelled_run_ids.contains(&run_id));
    });
}

#[test]
fn terminal_and_normal_handlers_preserve_distinct_completion_outcomes() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        assert_eq!(
            state
                .handle_command(Some(AgentCommand::DenyTool {
                    id: Uuid::new_v4(),
                    reason: String::new(),
                }))
                .await,
            LoopControl::CheckCompletion
        );
        assert_eq!(
            state
                .handle_agent_event(
                    1,
                    AgentEvent::StreamDone {
                        partial: "committed answer".to_string(),
                    },
                )
                .await,
            LoopControl::CheckCompletion
        );
        assert!(matches!(
            state.context.messages().last(),
            Some(Message::Assistant {
                content,
                status: AssistantStatus::Complete,
                ..
            }) if content == "committed answer"
        ));
        assert_eq!(
            updates.try_recv().expect("completion update"),
            UiUpdate::StreamDone
        );
        assert_eq!(state.handle_command(None).await, LoopControl::Finished);
    });
}

#[test]
fn session_replacement_barrier_is_idempotent_blocks_mutations_and_requires_shutdown_freeze() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        state.is_subagent = false;
        state.startup_checks_finished = true;
        assert_eq!(
            state.handle_command(Some(AgentCommand::Shutdown)).await,
            LoopControl::PollAgain
        );
        for _ in 0..2 {
            let (sender, receiver) = tokio::sync::oneshot::channel();
            assert_eq!(
                state
                    .handle_command(Some(AgentCommand::PrepareSessionSwitch {
                        reply: sender.into(),
                    }))
                    .await,
                LoopControl::PollAgain
            );
            assert!(receiver.await.expect("accepted barrier"));
        }
        let view = state.context.model_messages();
        let generation = state.generation;
        for command in [
            AgentCommand::Prompt("blocked prompt".to_string()),
            AgentCommand::ClearContext,
            AgentCommand::Compact,
            AgentCommand::RecordModelChanged {
                parameters: Default::default(),
                provider_connection: "blocked".to_string(),
                model: "blocked".to_string(),
            },
        ] {
            assert_eq!(
                state.handle_command(Some(command)).await,
                LoopControl::PollAgain
            );
            assert!(matches!(
                updates.recv().await,
                Some(UiUpdate::Notice { run_id: None, text })
                    if text.contains("not accepted")
            ));
        }
        assert_eq!(state.context.model_messages(), view);
        assert_eq!(state.generation, generation);
        assert!(state.pending_steers.is_empty());
        assert!(state.model_change_capacity_check.is_none());
        assert_eq!(
            state
                .handle_agent_event(
                    state.generation,
                    AgentEvent::StreamDone {
                        partial: "late event".to_string(),
                    },
                )
                .await,
            LoopControl::PollAgain
        );
        assert_eq!(
            state
                .handle_subagent_finish(crate::subagent_manager::FinishResult {
                    run_duration: None,
                    run_id: Uuid::new_v4(),
                    call_id: Uuid::new_v4(),
                    origin: crate::subagent_manager::FinishResultOrigin::Runtime,
                    status: "success".to_string(),
                    result: Some("late subagent".to_string()),
                    error: None,
                    sources: vec![],
                })
                .await,
            LoopControl::PollAgain
        );
        assert_eq!(state.context.model_messages(), view);
        state
            .handle_command(Some(AgentCommand::ApproveTool { id: Uuid::new_v4() }))
            .await;
        state
            .handle_command(Some(AgentCommand::Stop {
                reason: "still allowed".to_string(),
            }))
            .await;
        assert!(state.session_switch_frozen);
        assert_eq!(
            state
                .handle_command(Some(AgentCommand::CancelSessionSwitch))
                .await,
            LoopControl::PollAgain
        );
        assert!(!state.session_switch_frozen);
        state
            .handle_command(Some(AgentCommand::RecordModelChanged {
                parameters: Default::default(),
                provider_connection: "allowed".to_string(),
                model: "allowed".to_string(),
            }))
            .await;
        assert!(state.model_change_capacity_check.is_some());
        state.model_change_capacity_check = None;
        let (sender, receiver) = tokio::sync::oneshot::channel();
        state
            .handle_command(Some(AgentCommand::PrepareSessionSwitch {
                reply: sender.into(),
            }))
            .await;
        assert!(receiver.await.unwrap());
        assert_eq!(
            state.handle_command(Some(AgentCommand::Shutdown)).await,
            LoopControl::Finished
        );
    });
}

#[test]
fn session_replacement_barrier_checks_authoritative_pending_runtime_work() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        state.is_subagent = false;
        assert!(state.session_switch_quiescent());
        for mode in [
            AgentMode::Pending,
            AgentMode::Streaming,
            AgentMode::ToolPending,
            AgentMode::ToolRunning,
            AgentMode::ClarifyPending,
            AgentMode::Aborting,
        ] {
            state.mode = mode;
            assert!(!state.session_switch_quiescent());
            let (sender, receiver) = tokio::sync::oneshot::channel();
            state
                .handle_command(Some(AgentCommand::PrepareSessionSwitch {
                    reply: sender.into(),
                }))
                .await;
            assert!(!receiver.await.unwrap());
            assert!(!state.session_switch_frozen);
        }
        state.mode = AgentMode::Idle;
        state
            .pending_steers
            .push_back(PendingSteer::User("queued steer".to_string()));
        assert!(!state.session_switch_quiescent());
        state.pending_steers.clear();
        state.current_cancel = Some(CancellationToken::new());
        assert!(!state.session_switch_quiescent());
        state.current_cancel = None;
        state.active_tool = Some(running_tool(Uuid::new_v4(), "read", false));
        assert!(!state.session_switch_quiescent());
        state.active_tool = None;
        state.cancelled_run_ids.insert(Uuid::new_v4());
        assert!(!state.session_switch_quiescent());
        state.cancelled_run_ids.clear();
        state.pending_subagent_finish_reprompt = true;
        assert!(!state.session_switch_quiescent());
        state.pending_subagent_finish_reprompt = false;
        state.request_waiting_for_startup_checks = true;
        assert!(!state.session_switch_quiescent());
        state.request_waiting_for_startup_checks = false;
        state.model_change_capacity_check = Some(Box::pin(async { None }));
        assert!(!state.session_switch_quiescent());
        state.model_change_capacity_check = None;
        assert!(state.session_switch_quiescent());
        state.is_subagent = true;
        assert!(!state.session_switch_quiescent());
    });
}

#[test]
fn manual_command_noop_unavailable_and_subagent_notices_do_not_commit_messages() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let transcript = state.context.messages().to_vec();
        state.handle_command(Some(AgentCommand::Compact)).await;
        assert!(matches!(
            updates.recv().await,
            Some(UiUpdate::Notice { text, .. }) if text.contains("only in the root")
        ));
        state.is_subagent = false;
        state.handle_command(Some(AgentCommand::Compact)).await;
        assert!(matches!(
            updates.recv().await,
            Some(UiUpdate::Notice { text, run_id: None }) if text.contains("unavailable")
        ));
        let (compaction, _outcomes) = compaction::CompactionRuntime::new(
            Some(state.engine.clone()),
            "prompt".to_string(),
            Duration::from_secs(1),
        );
        state.compaction = compaction;
        state.handle_command(Some(AgentCommand::Compact)).await;
        assert!(matches!(
            updates.recv().await,
            Some(UiUpdate::Notice { text, run_id: None }) if text.contains("Nothing eligible")
        ));
        assert_eq!(state.context.messages(), transcript);
        assert!(state.pending_steers.is_empty());
    });
}

#[test]
fn session_replacement_barrier_counts_tool_subagent_and_summary_queues() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        state.is_subagent = false;
        let mut registry = ToolRegistry::new();
        registry.register(Arc::new(tools::clarify::ClarifyTool));
        state.pending_tools.push_back(PendingTool::new(
            registry
                .create_call(
                    "clarify",
                    Uuid::new_v4(),
                    serde_json::json!({"question": "Pick", "choices": ["a", "b"]}),
                )
                .expect("clarify"),
        ));
        assert!(!state.session_switch_quiescent());
        state.pending_tools.clear();
        let (subagent_updates, _subagent_receiver) = mpsc::unbounded_channel();
        let mut manager = crate::subagent_manager::SubagentManager::new(
            subagent_updates,
            Box::new(|_, _, _| crate::subagent_manager::SpawnOutcome {
                command_sender: None,
                handle: tokio::spawn(async {}),
            }),
            Some(1),
        );
        manager.spawn(
            "first task".to_string(),
            None,
            "default".to_string(),
            "first".to_string(),
            Uuid::new_v4(),
        );
        manager.spawn(
            "queued task".to_string(),
            None,
            "default".to_string(),
            "queued".to_string(),
            Uuid::new_v4(),
        );
        assert_eq!(manager.outstanding_count(), 2);
        state.subagent_manager = Some(manager);
        assert!(!state.session_switch_quiescent());
        state.subagent_manager.as_mut().unwrap().cancel_all().await;
        assert!(state.session_switch_quiescent());

        let summary_engine: Arc<dyn Engine> = Arc::new(crate::llm::EngineImpl::new(
            Arc::new(crate::llm::MockProvider::new(
                vec!["summary".to_string()],
                Duration::ZERO,
            )),
            state.engine.config(),
        ));
        let (compaction, mut outcomes) = compaction::CompactionRuntime::new(
            Some(summary_engine),
            "prompt".to_string(),
            Duration::from_secs(1),
        );
        state.compaction = compaction;
        state.context.push_user("previous task".to_string());
        state
            .context
            .push_assistant("previous answer".to_string(), AssistantStatus::Complete);
        state.context.push_user("latest task".to_string());
        state.compaction.schedule_manual_summary(
            &state.context,
            state.engine.as_ref(),
            state.generation,
        );
        assert!(!state.session_switch_quiescent());
        let outcome = outcomes.recv().await.expect("summary outcome");
        state.compaction.on_outcome(outcome, state.generation);
        assert!(!state.session_switch_quiescent());
        state.compaction.reset().await;
        assert!(state.session_switch_quiescent());
        state.session_switch_frozen = true;
        state.pending_subagent_finish_reprompt = true;
        let (sender, receiver) = tokio::sync::oneshot::channel();
        state
            .handle_command(Some(AgentCommand::PrepareSessionSwitch {
                reply: sender.into(),
            }))
            .await;
        assert!(!receiver.await.unwrap());
        assert!(state.session_switch_frozen);
        assert_eq!(
            state.handle_command(Some(AgentCommand::Shutdown)).await,
            LoopControl::PollAgain
        );
    });
}

#[test]
fn stop_returns_only_after_every_cancelled_subagent_task_has_finished() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        state.is_subagent = false;

        let finished_flags: Arc<Mutex<Vec<Arc<std::sync::atomic::AtomicBool>>>> =
            Arc::new(Mutex::new(Vec::new()));
        let recorded_flags = Arc::clone(&finished_flags);
        let spawn_fn: crate::subagent_manager::SpawnFn =
            Box::new(move |_request, cancellation_token, _subagent_ui_tx| {
                let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
                recorded_flags.lock().unwrap().push(Arc::clone(&finished));
                let handle = tokio::spawn(async move {
                    cancellation_token.cancelled().await;
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    finished.store(true, std::sync::atomic::Ordering::SeqCst);
                });
                crate::subagent_manager::SpawnOutcome {
                    command_sender: None,
                    handle,
                }
            });
        let (subagent_ui_tx, _subagent_ui_rx) = mpsc::unbounded_channel();
        let mut manager =
            crate::subagent_manager::SubagentManager::new(subagent_ui_tx, spawn_fn, Some(2));
        for index in 0..2 {
            manager.spawn(
                format!("task {index}"),
                None,
                "default".to_string(),
                format!("task {index}"),
                Uuid::new_v4(),
            );
        }
        state.subagent_manager = Some(manager);

        state
            .handle_command(Some(AgentCommand::Stop {
                reason: "test stop".to_string(),
            }))
            .await;

        let flags = finished_flags.lock().unwrap();
        assert_eq!(flags.len(), 2);
        for finished in flags.iter() {
            assert!(
                finished.load(std::sync::atomic::Ordering::SeqCst),
                "a cancelled subagent task was still running when Stop returned"
            );
        }
    });
}

#[test]
fn stop_cancels_two_running_subagents_and_one_queued_subagent() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        state.is_subagent = false;

        let cancelled_tokens = Arc::new(Mutex::new(Vec::new()));
        let recorded_tokens = Arc::clone(&cancelled_tokens);
        let spawn_fn: crate::subagent_manager::SpawnFn =
            Box::new(move |_request, cancellation_token, _subagent_ui_tx| {
                recorded_tokens.lock().unwrap().push(cancellation_token);
                crate::subagent_manager::SpawnOutcome {
                    command_sender: None,
                    handle: tokio::spawn(async {}),
                }
            });
        let (subagent_ui_tx, _subagent_ui_rx) = mpsc::unbounded_channel();
        let directory = tempfile::tempdir().unwrap();
        let store = crate::Store::create(
            directory.path(),
            directory.path(),
            Uuid::new_v4(),
            "mock",
            "model",
            None,
        )
        .unwrap();
        let mut manager =
            crate::subagent_manager::SubagentManager::new(subagent_ui_tx, spawn_fn, Some(2))
                .with_store(store.clone());
        let call_ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
        let run_ids: Vec<Uuid> = call_ids
            .iter()
            .enumerate()
            .map(|(index, call_id)| {
                manager
                    .spawn(
                        format!("task {index}"),
                        None,
                        "default".to_string(),
                        format!("task {index}"),
                        *call_id,
                    )
                    .run_id()
            })
            .collect();
        assert_eq!(manager.outstanding_count(), 3);
        assert_eq!(manager.queue_len(), 1);
        state.subagent_manager = Some(manager);

        state
            .handle_command(Some(AgentCommand::Stop {
                reason: "test stop".to_string(),
            }))
            .await;

        let mut cancelled_tool_done_ids = Vec::new();
        let mut cancelled_subagent_done_run_ids = Vec::new();
        while let Ok(update) = updates.try_recv() {
            match update {
                UiUpdate::ToolDone { id, summary, .. } => {
                    if summary
                        .iter()
                        .any(|(key, value)| key == "status" && value == "cancelled")
                    {
                        cancelled_tool_done_ids.push(id);
                    }
                }
                UiUpdate::SubagentDone { run_id, status, .. } if status == "cancelled" => {
                    cancelled_subagent_done_run_ids.push(run_id);
                }
                _ => {}
            }
        }
        store.flush().await;
        let recorded = crate::Store::read_subagent_runs(store.path()).unwrap();
        assert_eq!(recorded.len(), 2, "queued-only run is not persisted");
        assert!(recorded
            .iter()
            .all(|run| run.status.as_deref() == Some("cancelled") && run.duration.is_none()));
        assert_eq!(cancelled_tool_done_ids.len(), 3);
        for call_id in call_ids {
            assert!(cancelled_tool_done_ids.contains(&call_id));
        }
        let manager = state.subagent_manager.as_ref().unwrap();
        assert_eq!(manager.outstanding_count(), 0);
        assert_eq!(manager.queue_len(), 0);
        for run_id in &run_ids {
            assert!(state.cancelled_run_ids.contains(run_id));
        }
        let messages_before_late_finish = state.context.messages().to_vec();
        assert_eq!(
            state
                .handle_subagent_finish(crate::subagent_manager::FinishResult {
                    run_id: run_ids[0],
                    call_id: call_ids[0],
                    origin: crate::subagent_manager::FinishResultOrigin::Agent,
                    status: "success".to_string(),
                    result: Some("late result".to_string()),
                    error: None,
                    sources: vec![],
                    run_duration: Some(Duration::from_secs(99)),
                })
                .await,
            LoopControl::PollAgain
        );
        assert_eq!(state.context.messages(), messages_before_late_finish);
        store.flush().await;
        let persisted = crate::Store::read_subagent_runs(store.path()).unwrap();
        assert_eq!(persisted.len(), 2);
        assert!(persisted
            .iter()
            .all(|run| run.status.as_deref() == Some("cancelled")));
        assert_eq!(cancelled_subagent_done_run_ids.len(), 3);
        for run_id in state.cancelled_run_ids.iter() {
            assert!(cancelled_subagent_done_run_ids.contains(run_id));
        }
        assert!(cancelled_tokens
            .lock()
            .unwrap()
            .iter()
            .all(CancellationToken::is_cancelled));
    });
}

#[test]
fn clear_context_cancels_every_running_and_queued_subagent() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        state.is_subagent = false;

        let cancelled_tokens = Arc::new(Mutex::new(Vec::new()));
        let recorded_tokens = Arc::clone(&cancelled_tokens);
        let spawn_fn: crate::subagent_manager::SpawnFn =
            Box::new(move |_request, cancellation_token, _subagent_ui_tx| {
                recorded_tokens.lock().unwrap().push(cancellation_token);
                crate::subagent_manager::SpawnOutcome {
                    command_sender: None,
                    handle: tokio::spawn(async {}),
                }
            });
        let (subagent_ui_tx, _subagent_ui_rx) = mpsc::unbounded_channel();
        let mut manager =
            crate::subagent_manager::SubagentManager::new(subagent_ui_tx, spawn_fn, Some(2));
        let run_ids: Vec<Uuid> = (0..3)
            .map(|index| {
                manager
                    .spawn(
                        format!("task {index}"),
                        None,
                        "default".to_string(),
                        format!("task {index}"),
                        Uuid::new_v4(),
                    )
                    .run_id()
            })
            .collect();
        state.subagent_manager = Some(manager);
        state.context.push_user("pre-clear content".to_string());

        state.handle_command(Some(AgentCommand::ClearContext)).await;

        let manager = state.subagent_manager.as_ref().unwrap();
        assert_eq!(manager.outstanding_count(), 0);
        assert_eq!(manager.queue_len(), 0);
        assert!(!state.context.messages().iter().any(|message| {
            matches!(message, crate::agent::Message::User { content, .. } if content == "pre-clear content")
        }));
        for run_id in run_ids {
            assert!(state.cancelled_run_ids.contains(&run_id));
        }
        assert!(cancelled_tokens
            .lock()
            .unwrap()
            .iter()
            .all(CancellationToken::is_cancelled));
    });
}

#[test]
fn busy_manual_command_snapshots_immediately_excludes_queued_steers_and_stop_cancels_it() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        state.is_subagent = false;
        let (compaction, _outcomes) = compaction::CompactionRuntime::new(
            Some(state.engine.clone()),
            "prompt".to_string(),
            Duration::from_secs(1),
        );
        state.compaction = compaction;
        state.context.push_user("previous task".to_string());
        state
            .context
            .push_assistant("previous answer".to_string(), AssistantStatus::Complete);
        state.context.push_user("latest task".to_string());
        state.mode = AgentMode::Streaming;
        state.current_cancel = Some(CancellationToken::new());
        state
            .pending_steers
            .push_back(PendingSteer::User("not committed".to_string()));
        let transcript = state.context.messages().to_vec();
        state.handle_command(Some(AgentCommand::Compact)).await;
        assert!(state.compaction.summary_pending());
        assert_eq!(state.mode, AgentMode::Streaming);
        assert!(!state.current_cancel.as_ref().unwrap().is_cancelled());
        assert_eq!(state.pending_steers.len(), 1);
        state.handle_command(Some(AgentCommand::Compact)).await;
        assert_eq!(state.context.messages(), transcript);
        state
            .handle_command(Some(AgentCommand::Stop {
                reason: "cancel".to_string(),
            }))
            .await;
        assert!(!state.compaction.summary_pending());
        let mut notices = Vec::new();
        while let Ok(update) = updates.try_recv() {
            if let UiUpdate::Notice { text, run_id } = update {
                assert_eq!(run_id, None);
                notices.push(text);
            }
        }
        assert_eq!(notices.len(), 3);
        assert_eq!(notices[0], "Started manual context compaction.");
        assert_eq!(
            notices[1],
            "Already compacting; no additional summary was queued."
        );
        assert_eq!(
            notices[2],
            "Manual context compaction cancelled; the model view is unchanged."
        );
    });
}

#[test]
fn busy_manual_summary_waits_for_a_completed_turn_and_releases_the_stream_barrier() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        state.is_subagent = false;
        let summary_engine: Arc<dyn Engine> = Arc::new(crate::llm::EngineImpl::new(
            Arc::new(crate::llm::MockProvider::new(
                vec!["short summary".to_string()],
                Duration::ZERO,
            )),
            state.engine.config(),
        ));
        let (compaction, mut outcomes) = compaction::CompactionRuntime::new(
            Some(summary_engine),
            "prompt".to_string(),
            Duration::from_secs(1),
        );
        state.compaction = compaction;
        state.context.push_user("previous task ".repeat(500));
        state
            .context
            .push_assistant("previous answer ".repeat(500), AssistantStatus::Complete);
        let boundary = state.context.messages().len();
        state.context.push_user("latest task".to_string());
        state.mode = AgentMode::Streaming;
        state.current_cancel = Some(CancellationToken::new());
        state.handle_command(Some(AgentCommand::Compact)).await;
        state
            .compaction
            .on_outcome(outcomes.recv().await.unwrap(), state.generation);
        assert!(state.context.compaction().is_none());
        assert!(!state.session_switch_quiescent());
        state
            .handle_agent_event(
                state.generation,
                AgentEvent::StreamDone {
                    partial: "latest completed answer".to_string(),
                },
            )
            .await;
        assert_eq!(state.context.compaction().unwrap().boundary, boundary);
        assert!(state.current_cancel.is_none());
        assert!(state.session_switch_quiescent());
        assert_eq!(
            &state.context.model_messages()[state.context.leading_system_len() + 1..],
            &state.context.messages()[boundary..],
        );
    });
}

#[test]
fn a_finishing_subagent_publishes_its_final_status() {
    let (mut state, _updates) = run_state();
    let run_id = Uuid::new_v4();
    let registry = crate::agent::FinishedStatusRegistry::default();
    state.own_run_id = Some(run_id);
    state.finished_status = Some(registry.clone());

    let context = state.into_final_context();

    assert!(!context.messages().is_empty());
    let snapshot = registry.get(run_id).expect("snapshot published");
    assert_eq!(snapshot.run_id, Some(run_id));
    assert!(!snapshot.finished_subagent);
}

fn parent_link_for_test() -> crate::subagent_messaging::ParentLink {
    let (message_sender, _receiver) = mpsc::channel(4);
    crate::subagent_messaging::ParentLink {
        own_run_id: Uuid::new_v4(),
        message_sender,
        pending_reply: Default::default(),
        progress: crate::subagent_manager::SubagentProgress::new(Default::default()),
    }
}

fn harness_notice_count(state: &RunState) -> usize {
    state
        .context
        .messages()
        .iter()
        .filter(|message| matches!(message, Message::User { .. }))
        .count()
}

#[test]
fn a_child_message_to_a_busy_parent_is_queued_and_never_interrupts() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        state.mode = AgentMode::ToolPending;
        state.active_tool = Some(running_tool(Uuid::new_v4(), "read", false));
        state
            .handle_subagent_message(crate::subagent_messaging::SubagentMessage {
                sender_run_id: Uuid::new_v4(),
                text: "found the answer".to_string(),
                awaiting_reply: false,
            })
            .await;
        assert_eq!(state.mode, AgentMode::ToolPending);
        assert!(!state.active_tool.as_ref().unwrap().cancel.is_cancelled());
        assert_eq!(state.pending_steers.len(), 1);
        assert!(matches!(
            state.pending_steers.front(),
            Some(PendingSteer::AgentMessage {
                sender: crate::agent::AgentMessageSender::Subagent { .. },
                text,
            }) if text == "found the answer"
        ));
        assert!(matches!(
            updates.try_recv(),
            Ok(UiUpdate::AgentMessageQueued { text, .. }) if text.contains("found the answer")
        ));
        let injected = inject_pending_steers(&mut state.pending_steers, &mut state.context);
        assert!(injected.harness_notice && !injected.user_steer);
        assert_eq!(harness_notice_count(&state), 1);
    });
}

#[test]
fn discarding_pending_steers_releases_queued_agent_messages_in_the_ui() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        state
            .pending_steers
            .push_back(PendingSteer::User("typed".to_string()));
        state.discard_pending_steers().await;
        assert!(updates.try_recv().is_err(), "no agent message was queued");

        state.pending_steers.push_back(PendingSteer::AgentMessage {
            sender: crate::agent::AgentMessageSender::Parent,
            text: "narrow it".to_string(),
        });
        state.discard_pending_steers().await;
        assert!(state.pending_steers.is_empty());
        assert!(matches!(
            updates.try_recv(),
            Ok(UiUpdate::AgentMessagesCommitted { run_id: None })
        ));
    });
}

#[test]
fn a_parent_message_answers_an_open_reply_wait_and_is_otherwise_queued() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let link = parent_link_for_test();
        state.parent_link = Some(link.clone());
        state.mode = AgentMode::ToolPending;

        let (reply_sender, mut reply_receiver) = tokio::sync::oneshot::channel();
        *link.pending_reply.lock().unwrap() = Some(reply_sender);
        state
            .handle_command(Some(AgentCommand::ParentMessage {
                text: "use the cache".to_string(),
            }))
            .await;
        assert_eq!(reply_receiver.try_recv().unwrap(), "use the cache");
        assert!(matches!(
            updates.try_recv(),
            Ok(UiUpdate::AgentMessage { text, .. }) if text == "use the cache"
        ));
        assert!(
            state.pending_steers.is_empty(),
            "a reply is not also queued"
        );

        state
            .handle_command(Some(AgentCommand::ParentMessage {
                text: "also check logs".to_string(),
            }))
            .await;
        assert_eq!(state.mode, AgentMode::ToolPending, "never cancels work");
        assert!(matches!(
            updates.try_recv(),
            Ok(UiUpdate::AgentMessageQueued { text, .. }) if text == "also check logs"
        ));
        assert!(matches!(
            state.pending_steers.front(),
            Some(PendingSteer::AgentMessage {
                sender: crate::agent::AgentMessageSender::Parent,
                text,
            }) if text == "also check logs"
        ));
        let injected = inject_pending_steers(&mut state.pending_steers, &mut state.context);
        assert!(injected.harness_notice && !injected.user_steer);
        assert!(state.context.messages().iter().any(|message| matches!(
            message,
            Message::User {
                content,
                kind: crate::agent::UserMessageKind::AgentMessage {
                    sender: crate::agent::AgentMessageSender::Parent,
                    text,
                },
            } if content.contains("also check logs") && text == "also check logs"
        )));
    });
}

#[test]
fn child_progress_counts_turns_and_tool_calls_when_linked() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        let link = parent_link_for_test();
        state.parent_link = Some(link.clone());
        state
            .handle_agent_event(
                1,
                AgentEvent::StreamDone {
                    partial: "done".to_string(),
                },
            )
            .await;
        assert_eq!(link.progress.snapshot().turn_count, 1);
    });
}

#[test]
fn waking_an_idle_parent_counts_against_the_iteration_cap() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        state.max_tool_iterations = 1;
        state.iterations = 1;
        state
            .handle_subagent_message(crate::subagent_messaging::SubagentMessage {
                sender_run_id: Uuid::new_v4(),
                text: "ping".to_string(),
                awaiting_reply: false,
            })
            .await;
        assert!(
            state.iteration_cap_exceeded.is_some() || state.mode != AgentMode::Streaming,
            "the wake-up must not bypass max_tool_iterations"
        );
        assert_ne!(state.mode, AgentMode::Streaming);
    });
}

struct CapturedChild {
    run_id: Uuid,
    link: crate::subagent_messaging::ParentLink,
    commands: mpsc::Receiver<AgentCommand>,
}

type CapturedChildren = Arc<Mutex<Vec<CapturedChild>>>;

/// Manager whose spawned children are inert tasks, with their progress,
/// parent link and command receiver captured for the test to drive.
fn manager_capturing_children(
    max_concurrent_subagents: Option<usize>,
) -> (crate::subagent_manager::SubagentManager, CapturedChildren) {
    let captured: CapturedChildren = Arc::default();
    let recorded = Arc::clone(&captured);
    let spawn_fn: crate::subagent_manager::SpawnFn =
        Box::new(move |request, _cancellation_token, _subagent_ui_tx| {
            let (command_sender, commands) = mpsc::channel(8);
            recorded.lock().unwrap().push(CapturedChild {
                run_id: request.run_id,
                link: crate::subagent_messaging::ParentLink {
                    own_run_id: request.run_id,
                    message_sender: request.parent_message_sender.clone(),
                    pending_reply: Default::default(),
                    progress: request.progress.clone(),
                },
                commands,
            });
            crate::subagent_manager::SpawnOutcome {
                command_sender: Some(command_sender),
                handle: tokio::spawn(async {}),
            }
        });
    let (subagent_ui_tx, _subagent_ui_rx) = mpsc::unbounded_channel();
    (
        crate::subagent_manager::SubagentManager::new(
            subagent_ui_tx,
            spawn_fn,
            max_concurrent_subagents,
        ),
        captured,
    )
}

fn spawn_child(manager: &mut crate::subagent_manager::SubagentManager, label: &str) -> Uuid {
    manager
        .spawn(
            format!("task {label}"),
            None,
            "default".to_string(),
            label.to_string(),
            Uuid::new_v4(),
        )
        .run_id()
}

/// Resolves one subagent tool call and returns the call id with the outcome
/// recorded in the conversation (`Ok` result text or `Err` error text).
async fn resolve_subagent_call(
    state: &mut RunState,
    tool: &dyn Tool,
    arguments: serde_json::Value,
) -> (Uuid, Result<String, String>) {
    let call_id = Uuid::new_v4();
    let pending = PendingTool::new(tool.create_call(call_id, arguments));
    crate::agent::tool_queue::subagent_tools::resolve_subagent_tool(
        pending,
        &mut state.subagent_manager,
        &mut state.context,
        &state.ui_tx,
        state.own_run_id,
    )
    .await;
    let outcomes: Vec<Result<String, String>> = state
        .context
        .messages()
        .iter()
        .filter_map(|message| match message {
            Message::ToolResult { value } if value.id == call_id => Some(Ok(value.result.clone())),
            Message::ToolError { id, error, .. } if *id == call_id => Some(Err(error.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(outcomes.len(), 1, "exactly one outcome per tool call");
    (call_id, outcomes.into_iter().next().unwrap())
}

#[test]
fn child_completion_waits_for_last_running_tool_result() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        let (mut manager, _) = manager_capturing_children(None);
        let call_id = Uuid::new_v4();
        let run_id = manager
            .spawn(
                "task".into(),
                None,
                "default".into(),
                "child".into(),
                call_id,
            )
            .run_id();
        state.subagent_manager = Some(manager);
        state.mode = AgentMode::ToolPending;
        let tool_id = Uuid::new_v4();
        state.context.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            vec![crate::agent::ToolCallRequest {
                id: tool_id,
                name: "read".into(),
                arguments: serde_json::json!({}),
                persisted_title_arguments: vec![],
            }],
        );
        state.active_tool = Some(running_tool(Uuid::new_v4(), "read", false));
        state
            .handle_subagent_finish(crate::subagent_manager::FinishResult {
                run_id,
                call_id,
                origin: crate::subagent_manager::FinishResultOrigin::Runtime,
                status: "success".into(),
                result: Some("completed child".into()),
                error: None,
                sources: vec![],
                run_duration: None,
            })
            .await;
        assert!(!state.context.messages().iter().any(|message| matches!(message, Message::User { content, .. } if content.contains("completed child"))));
        state.context.push_tool_error(
            tool_id,
            "read".into(),
            "done".into(),
            None,
            false,
            Duration::ZERO,
            false,
            vec![],
        );
        state.context.flush_deferred_harness_notices(
            &state.registry.schemas(),
            state.engine.effective_context_length(),
        );
        let messages = state.context.messages();
        let outcome = messages
            .iter()
            .position(|message| matches!(message, Message::ToolError { id, .. } if *id == tool_id))
            .unwrap();
        let notice = messages.iter().position(|message| matches!(message, Message::User { content, .. } if content.contains("completed child"))).unwrap();
        assert!(outcome < notice);
    });
}

#[test]
fn status_pacing_includes_approved_invalid_ids_and_resets_on_clear() {
    crate::test_support::run_locked_paused(async {
        let (mut state, _updates) = run_state();
        let (manager, _) = manager_capturing_children(None);
        state.subagent_manager = Some(manager);
        let tool = tools::get_subagent_status::GetSubagentStatusTool::new(true);
        let first = PendingTool::new(
            tool.create_call(Uuid::new_v4(), serde_json::json!({"run_id":"not-a-uuid"})),
        );
        assert!(
            !state
                .poll_pacing
                .start(
                    first,
                    &mut state.subagent_manager,
                    &mut state.context,
                    &state.ui_tx,
                    None
                )
                .await
        );
        assert!(
            matches!(state.context.messages().last(), Some(Message::ToolError { error, .. }) if error.contains("not a valid UUID"))
        );
        tokio::time::advance(Duration::from_secs(2)).await;
        let second = PendingTool::new(tool.create_call(Uuid::new_v4(), serde_json::json!({})));
        assert!(
            state
                .poll_pacing
                .start(
                    second,
                    &mut state.subagent_manager,
                    &mut state.context,
                    &state.ui_tx,
                    None
                )
                .await
        );
        assert_eq!(
            state.poll_pacing.deadline().unwrap() - tokio::time::Instant::now(),
            Duration::from_secs(3)
        );
        state.handle_command(Some(AgentCommand::ClearContext)).await;
        let third = PendingTool::new(tool.create_call(Uuid::new_v4(), serde_json::json!({})));
        assert!(
            !state
                .poll_pacing
                .start(
                    third,
                    &mut state.subagent_manager,
                    &mut state.context,
                    &state.ui_tx,
                    None
                )
                .await
        );
        assert!(
            matches!(state.context.messages().last(), Some(Message::ToolResult { value }) if value.result.contains("subagents"))
        );
    });
}

#[test]
fn status_pacing_cancel_keeps_interval_and_leaves_no_stale_timer() {
    crate::test_support::run_locked_paused(async {
        let (mut state, _updates) = run_state();
        let (manager, _) = manager_capturing_children(None);
        state.subagent_manager = Some(manager);
        let tool = tools::get_subagent_status::GetSubagentStatusTool::new(true);
        macro_rules! start {
            () => {{
                let call =
                    PendingTool::new(tool.create_call(Uuid::new_v4(), serde_json::json!({})));
                state
                    .poll_pacing
                    .start(
                        call,
                        &mut state.subagent_manager,
                        &mut state.context,
                        &state.ui_tx,
                        None,
                    )
                    .await
            }};
        }
        assert!(!start!());
        assert!(start!());
        let deadline = state.poll_pacing.deadline().unwrap();
        state
            .poll_pacing
            .cancel(&mut state.context, &state.ui_tx, None)
            .await;
        assert!(!state.poll_pacing.is_waiting());
        assert!(state.poll_pacing.deadline().is_none());
        assert!(
            matches!(state.context.messages().last(), Some(Message::ToolError { error, .. }) if error.contains("cancelled"))
        );
        assert!(start!(), "a cancelled wait must not reset the interval");
        assert_eq!(state.poll_pacing.deadline(), Some(deadline));
        state
            .poll_pacing
            .cancel(&mut state.context, &state.ui_tx, None)
            .await;
        tokio::time::advance(Duration::from_secs(5)).await;
        assert!(!start!());
    });
}

async fn poll_start(state: &mut RunState, call: Box<dyn crate::agent::tools::ToolCall>) -> bool {
    state
        .poll_pacing
        .start(
            PendingTool::new(call),
            &mut state.subagent_manager,
            &mut state.context,
            &state.ui_tx,
            None,
        )
        .await
}

async fn poll_wait_for_delay(state: &mut RunState) -> Duration {
    let delay = state.poll_pacing.deadline().unwrap() - tokio::time::Instant::now();
    tokio::time::advance(delay).await;
    state
        .poll_pacing
        .finish(
            &mut state.subagent_manager,
            &mut state.context,
            &state.ui_tx,
            None,
        )
        .await;
    delay
}

#[test]
fn poll_pacing_ladder_grows_across_status_and_board_reads_and_caps_at_sixty_seconds() {
    crate::test_support::run_locked_paused(async {
        let (mut state, _updates) = run_state();
        let (manager, _) = manager_capturing_children(None);
        state.subagent_manager = Some(manager);
        let board = crate::agent::blackboard::Blackboard::default();
        let status_tool = tools::get_subagent_status::GetSubagentStatusTool::new(true);
        let board_tool = tools::board_read::BoardReadTool::new(board);
        let status = || status_tool.create_call(Uuid::new_v4(), serde_json::json!({}));
        let board_read = || board_tool.create_call(Uuid::new_v4(), serde_json::json!({}));

        assert!(!poll_start(&mut state, status()).await);
        let mut delays = Vec::new();
        for index in 0..7 {
            let call = if index % 2 == 0 {
                board_read()
            } else {
                status()
            };
            assert!(poll_start(&mut state, call).await);
            delays.push(poll_wait_for_delay(&mut state).await.as_secs());
        }
        assert_eq!(delays, vec![5, 10, 20, 40, 60, 60, 60]);
    });
}

#[test]
fn a_paced_board_read_reports_entry_text_as_markdown_sections_to_the_ui() {
    crate::test_support::run_locked_paused(async {
        let (mut state, mut updates) = run_state();
        let board = crate::agent::blackboard::Blackboard::default();
        board
            .apply(
                crate::agent::blackboard::BoardAuthor::Harness,
                crate::agent::blackboard::BoardOperation::Set {
                    key: crate::agent::blackboard::BoardKey::parse("plan").unwrap(),
                    text: "# Plan".to_string(),
                },
            )
            .unwrap();
        let board_tool = tools::board_read::BoardReadTool::new(board);
        assert!(
            !poll_start(
                &mut state,
                board_tool.create_call(Uuid::new_v4(), serde_json::json!({}))
            )
            .await
        );
        let mut sections = None;
        while let Ok(update) = updates.try_recv() {
            if let UiUpdate::ToolDone {
                content_sections,
                result_section,
                summary,
                ..
            } = update
            {
                assert_eq!(result_section.id, "hidden");
                assert_eq!(summary, vec![("revision".to_string(), "1".to_string())]);
                sections = Some(content_sections);
            }
        }
        assert!(matches!(
            sections.expect("tool done").as_slice(),
            [tools::Section::Content(section)]
                if section.label.as_deref() == Some("plan")
                    && section.content == "# Plan"
                    && section.file_extension.as_deref() == Some("md")
        ));
    });
}

#[test]
fn poll_pacing_resets_when_a_board_read_returns_new_information() {
    crate::test_support::run_locked_paused(async {
        let (mut state, _updates) = run_state();
        let board = crate::agent::blackboard::Blackboard::default();
        let board_tool = tools::board_read::BoardReadTool::new(board.clone());
        let read = || board_tool.create_call(Uuid::new_v4(), serde_json::json!({}));

        assert!(!poll_start(&mut state, read()).await);
        for expected in [5, 10, 20] {
            assert!(poll_start(&mut state, read()).await);
            assert_eq!(poll_wait_for_delay(&mut state).await.as_secs(), expected);
        }
        board
            .apply(
                crate::agent::blackboard::BoardAuthor::Harness,
                crate::agent::blackboard::BoardOperation::Set {
                    key: crate::agent::blackboard::BoardKey::parse("plan").unwrap(),
                    text: "changed".to_string(),
                },
            )
            .unwrap();
        assert!(poll_start(&mut state, read()).await);
        assert_eq!(poll_wait_for_delay(&mut state).await.as_secs(), 40);
        assert!(poll_start(&mut state, read()).await);
        assert_eq!(
            poll_wait_for_delay(&mut state).await.as_secs(),
            5,
            "the read that saw the change restarts the ladder"
        );
    });
}

#[test]
fn poll_pacing_ignores_the_elapsed_time_of_a_status_snapshot() {
    crate::test_support::run_locked_paused(async {
        let (mut state, _updates) = run_state();
        let (manager, _) = manager_capturing_children(None);
        state.subagent_manager = Some(manager);
        let status_tool = tools::get_subagent_status::GetSubagentStatusTool::new(true);
        let status = || status_tool.create_call(Uuid::new_v4(), serde_json::json!({}));
        assert!(!poll_start(&mut state, status()).await);
        for expected in [5, 10] {
            assert!(poll_start(&mut state, status()).await);
            assert_eq!(poll_wait_for_delay(&mut state).await.as_secs(), expected);
        }
    });
}

fn tool_error_event(
    id: Uuid,
    name: &str,
    error: &str,
    output: Option<String>,
    is_output_truncated: bool,
    content_sections: Vec<tools::Section>,
) -> AgentEvent {
    AgentEvent::ToolError {
        id,
        name: name.into(),
        error: error.into(),
        output,
        is_output_truncated,
        duration: Duration::from_millis(7),
        duration_measured: true,
        content_sections,
    }
}

fn tool_errors_for(state: &RunState, id: Uuid) -> Vec<&Message> {
    state
        .context
        .messages()
        .iter()
        .filter(
            |message| matches!(message, Message::ToolError { id: error_id, .. } if *error_id == id),
        )
        .collect()
}

#[test]
fn running_tool_record_is_cleared_on_every_terminal_event() {
    crate::test_support::run_locked(async {
        for terminal in ["done", "error", "killed"] {
            let (mut state, _updates) = run_state();
            let id = Uuid::new_v4();
            state.active_tool = Some(running_tool(id, "read", false));
            let event = match terminal {
                "done" => result_event(id, "read", "ok".into(), false),
                "error" => tool_error_event(id, "read", "failed", None, false, vec![]),
                "killed" => AgentEvent::ToolKilled {
                    id,
                    name: "read".into(),
                },
                _ => unreachable!(),
            };
            state.handle_agent_event(state.generation, event).await;
            assert!(
                state.active_tool.is_none(),
                "{terminal} must clear the running record"
            );
        }
    });
}

#[test]
fn matching_abort_cancels_the_running_tool_and_records_its_reason() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let id = Uuid::new_v4();
        state.active_tool = Some(running_tool(id, "bash", true));
        assert_eq!(
            state
                .handle_command(Some(AgentCommand::AbortTool {
                    id,
                    reason: "wrong arguments".into(),
                }))
                .await,
            LoopControl::PollAgain
        );
        let running = state.active_tool.as_ref().unwrap();
        assert!(running.cancel.is_cancelled());
        assert_eq!(
            running.cancel_reason,
            Some(CancelReason::UserAbort {
                reason: "wrong arguments".into()
            })
        );
        assert!(
            updates.try_recv().is_err(),
            "abort emits no immediate UI update"
        );
    });
}

#[test]
fn stale_non_abortable_absent_repeated_and_post_stop_aborts_are_no_ops() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let id = Uuid::new_v4();
        for abort_id in [id, Uuid::new_v4()] {
            assert_eq!(
                state
                    .handle_command(Some(AgentCommand::AbortTool {
                        id: abort_id,
                        reason: "no running call".into(),
                    }))
                    .await,
                LoopControl::PollAgain
            );
        }
        state.active_tool = Some(running_tool(id, "write", false));
        state
            .handle_command(Some(AgentCommand::AbortTool {
                id,
                reason: "not abortable".into(),
            }))
            .await;
        state
            .handle_command(Some(AgentCommand::AbortTool {
                id: Uuid::new_v4(),
                reason: "stale".into(),
            }))
            .await;
        let running = state.active_tool.as_ref().unwrap();
        assert!(!running.cancel.is_cancelled());
        assert_eq!(running.cancel_reason, None);

        state.active_tool = Some(running_tool(id, "bash", true));
        state
            .handle_command(Some(AgentCommand::AbortTool {
                id,
                reason: "first".into(),
            }))
            .await;
        state
            .handle_command(Some(AgentCommand::AbortTool {
                id,
                reason: "second".into(),
            }))
            .await;
        assert_eq!(
            state.active_tool.as_ref().unwrap().cancel_reason,
            Some(CancelReason::UserAbort {
                reason: "first".into()
            }),
            "a repeated abort must not replace the first reason"
        );

        state
            .handle_command(Some(AgentCommand::Stop {
                reason: String::new(),
            }))
            .await;
        state
            .handle_command(Some(AgentCommand::AbortTool {
                id,
                reason: "after stop".into(),
            }))
            .await;
        assert_eq!(
            state.active_tool.as_ref().unwrap().cancel_reason,
            Some(CancelReason::RunStop),
            "an abort after Stop must not change the terminal reason"
        );
        while let Ok(update) = updates.try_recv() {
            assert!(
                !matches!(
                    update,
                    UiUpdate::ToolError { .. } | UiUpdate::ToolKilled { .. }
                ),
                "no-op aborts must not emit terminal tool updates: {update:?}"
            );
        }
    });
}

#[test]
fn abort_tool_is_allowed_by_the_session_replacement_barrier() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        state.is_subagent = false;
        state.session_switch_frozen = true;
        let id = Uuid::new_v4();
        state.active_tool = Some(running_tool(id, "bash", true));
        assert_eq!(
            state
                .handle_command(Some(AgentCommand::AbortTool {
                    id,
                    reason: "stop this call".into(),
                }))
                .await,
            LoopControl::PollAgain
        );
        assert!(state.active_tool.as_ref().unwrap().cancel.is_cancelled());
        assert!(updates.try_recv().is_err());
    });
}

#[test]
fn user_abort_writes_exact_wording_with_and_without_a_reason() {
    crate::test_support::run_locked(async {
        for (reason, expected) in [
            ("", "Tool 'bash' was aborted by the user."),
            (
                "wrong arguments",
                "Tool 'bash' was aborted by the user: wrong arguments",
            ),
        ] {
            let (mut state, mut updates) = run_state();
            let id = Uuid::new_v4();
            state.active_tool = Some(running_tool(id, "bash", true));
            state
                .handle_command(Some(AgentCommand::AbortTool {
                    id,
                    reason: reason.into(),
                }))
                .await;
            state
                .handle_agent_event(
                    state.generation,
                    tool_error_event(id, "bash", "aborted by user", None, false, vec![]),
                )
                .await;
            let errors = tool_errors_for(&state, id);
            assert_eq!(errors.len(), 1);
            assert!(matches!(errors[0], Message::ToolError { error, .. } if error == expected));
            assert!(!expected.contains("denial"));
            assert!(matches!(
                updates.try_recv(),
                Ok(UiUpdate::ToolError { id: update_id, error, .. })
                    if update_id == id && error == expected
            ));
            assert!(!matches!(
                updates.try_recv(),
                Ok(UiUpdate::ToolKilled { .. })
            ));
        }
    });
}

#[test]
fn user_abort_preserves_output_truncation_duration_and_content_sections() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let id = Uuid::new_v4();
        let sections = vec![tools::Section::Content(tools::ContentSection {
            label: Some("Output".into()),
            content: "partial stdout".into(),
            file_extension: None,
            line_number_offset: None,
        })];
        state.active_tool = Some(running_tool(id, "bash", true));
        state
            .handle_command(Some(AgentCommand::AbortTool {
                id,
                reason: String::new(),
            }))
            .await;
        state
            .handle_agent_event(
                state.generation,
                tool_error_event(
                    id,
                    "bash",
                    "aborted by user",
                    Some("partial stdout".into()),
                    true,
                    sections.clone(),
                ),
            )
            .await;
        let errors = tool_errors_for(&state, id);
        assert_eq!(errors.len(), 1);
        assert!(matches!(
            errors[0],
            Message::ToolError {
                error,
                display_error,
                duration,
                duration_measured: true,
                content_sections,
                ..
            } if error.contains("Output (truncated):\npartial stdout")
                && display_error.as_deref() == Some("Tool 'bash' was aborted by the user.")
                && *duration == Duration::from_millis(7)
                && *content_sections == sections
        ));
        assert!(matches!(
            updates.try_recv(),
            Ok(UiUpdate::ToolError {
                duration,
                duration_available: true,
                content_sections,
                ..
            }) if duration == Duration::from_millis(7) && content_sections == sections
        ));
    });
}

#[test]
fn stop_writes_exactly_one_running_tool_error_and_never_re_requests() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        let id = Uuid::new_v4();
        state.active_tool = Some(running_tool(id, "read", false));
        state
            .handle_command(Some(AgentCommand::Stop {
                reason: String::new(),
            }))
            .await;
        assert_eq!(
            state.active_tool.as_ref().unwrap().cancel_reason,
            Some(CancelReason::RunStop)
        );
        state
            .handle_agent_event(
                state.generation,
                AgentEvent::ToolKilled {
                    id,
                    name: "read".into(),
                },
            )
            .await;
        assert_eq!(tool_errors_for(&state, id).len(), 1);
        assert!(state.active_tool.is_none());
        assert!(state.pending_tools.is_empty());
        assert!(state.current_cancel.is_none());
        assert_eq!(state.mode, AgentMode::Idle);
    });
}

#[test]
fn aborting_board_wait_drop_fallback_continues_the_batch_and_re_requests() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let (agent_sender, mut agent_events) = mpsc::channel(10);
        state.agent_tx = agent_sender;
        let board = crate::agent::blackboard::Blackboard::default();
        let interrupt = crate::agent::blackboard::wake::WaitInterrupt::default();
        state.wait_interrupt = Some(interrupt.clone());
        let wait_tool = Arc::new(tools::board_wait::BoardWaitTool::new(
            board, interrupt, 30, 30,
        ));
        let mut registry = ToolRegistry::new();
        registry.register(wait_tool.clone());
        state.registry = Arc::new(registry);
        state.is_subagent = false;
        state.mode = AgentMode::ToolPending;
        let ids = [Uuid::new_v4(), Uuid::new_v4()];
        let arguments = serde_json::json!({"key":"result"});
        state.context.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            ids.iter()
                .map(|id| ToolCallRequest {
                    id: *id,
                    name: "board_wait".into(),
                    arguments: arguments.clone(),
                    persisted_title_arguments: vec![],
                })
                .collect(),
        );
        for id in ids {
            state.pending_tools.push_back(PendingTool::new(
                wait_tool.create_call(id, arguments.clone()),
            ));
        }
        state.advance_tool_queue(false).await;
        assert!(matches!(updates.try_recv(), Ok(UiUpdate::ToolStart { id, .. }) if id == ids[0]));
        let running = state.active_tool.as_ref().unwrap();
        assert_eq!(running.id, ids[0]);
        assert!(running.user_abortable, "board_wait opts into user abort");

        state
            .handle_command(Some(AgentCommand::AbortTool {
                id: ids[0],
                reason: "no longer needed".into(),
            }))
            .await;
        // board_wait ignores its token, so the executor's drop fallback reports
        // ToolKilled; the runtime must still turn it into an abort ToolError.
        let (generation, event) = tokio::time::timeout(Duration::from_secs(1), agent_events.recv())
            .await
            .expect("the aborted wait reports through the drop fallback")
            .unwrap();
        assert!(matches!(&event, AgentEvent::ToolKilled { id, .. } if *id == ids[0]));
        state.handle_agent_event(generation, event).await;

        let errors = tool_errors_for(&state, ids[0]);
        assert_eq!(errors.len(), 1, "exactly one failed result for the abort");
        assert!(
            matches!(
                errors[0],
                Message::ToolError { error, .. }
                    if error == "Tool 'board_wait' was aborted by the user: no longer needed"
            ),
            "unexpected board_wait abort result: {:?}",
            errors[0]
        );
        let mut saw_abort_error = false;
        let mut saw_second_start = false;
        while let Ok(update) = updates.try_recv() {
            match update {
                UiUpdate::ToolError { id, error, .. } if id == ids[0] => {
                    assert_eq!(
                        error,
                        "Tool 'board_wait' was aborted by the user: no longer needed"
                    );
                    saw_abort_error = true;
                }
                UiUpdate::ToolKilled { .. } => panic!("user abort must not emit ToolKilled"),
                UiUpdate::ToolStart { id, .. } if id == ids[1] => saw_second_start = true,
                _ => {}
            }
        }
        assert!(saw_abort_error, "the abort reaches the UI as ToolError");
        assert!(saw_second_start, "the second queued call still runs");
        assert_eq!(state.active_tool.as_ref().unwrap().id, ids[1]);

        // Finishing the second call drains the queue and re-requests the model.
        state
            .handle_agent_event(
                state.generation,
                result_event(
                    ids[1],
                    "board_wait",
                    "{\"outcome\":\"revision\"}".into(),
                    false,
                ),
            )
            .await;
        assert!(state.pending_tools.is_empty());
        assert!(state.active_tool.is_none());
        assert_eq!(state.mode, AgentMode::Streaming);
        assert!(state.current_cancel.is_some(), "the turn is re-requested");
    });
}

#[test]
fn abort_command_log_contains_id_and_reason_length_but_never_reason_text() {
    let reason = "SENSITIVE_ABORT_REASON";
    let log = crate::test_support::capture_logs(async {
        let (mut state, _updates) = run_state();
        let id = Uuid::new_v4();
        state.active_tool = Some(running_tool(id, "bash", true));
        state
            .handle_command(Some(AgentCommand::AbortTool {
                id,
                reason: reason.to_string(),
            }))
            .await;
    });
    assert!(log.contains("abort_tool"), "{log}");
    assert!(
        log.contains(&format!("reason_len={}", reason.len())),
        "{log}"
    );
    assert!(
        !log.contains(reason),
        "reason text must never be logged: {log}"
    );
}

#[test]
fn stop_defers_notices_until_the_cancelled_running_tool_reports() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        let (mut manager, _) = manager_capturing_children(None);
        let call_id = Uuid::new_v4();
        let run_id = manager
            .spawn(
                "task".into(),
                None,
                "default".into(),
                "child".into(),
                call_id,
            )
            .run_id();
        state.subagent_manager = Some(manager);
        state.mode = AgentMode::ToolPending;
        let tool_id = Uuid::new_v4();
        state.context.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            vec![crate::agent::ToolCallRequest {
                id: tool_id,
                name: "read".into(),
                arguments: serde_json::json!({}),
                persisted_title_arguments: vec![],
            }],
        );
        state.active_tool = Some(running_tool(tool_id, "read", false));
        state
            .handle_subagent_finish(crate::subagent_manager::FinishResult {
                run_id,
                call_id,
                origin: crate::subagent_manager::FinishResultOrigin::Runtime,
                status: "success".into(),
                result: Some("completed child".into()),
                error: None,
                sources: vec![],
                run_duration: None,
            })
            .await;
        state
            .handle_command(Some(AgentCommand::Stop {
                reason: String::new(),
            }))
            .await;
        let has_notice = |state: &RunState| {
            state.context.messages().iter().any(|message| matches!(message, Message::User { content, .. } if content.contains("completed child")))
        };
        assert!(
            !has_notice(&state),
            "the running tool still owes its result"
        );
        let generation = state.generation;
        state
            .handle_agent_event(
                generation,
                AgentEvent::ToolKilled {
                    id: tool_id,
                    name: "read".into(),
                },
            )
            .await;
        assert!(has_notice(&state));
        assert!(state.active_tool.is_none());
        assert_eq!(
            state
                .context
                .messages()
                .iter()
                .filter(
                    |message| matches!(message, Message::ToolError { id, .. } if *id == tool_id)
                )
                .count(),
            1,
            "the stopped running call owes exactly one tool error"
        );
        assert!(state.current_cancel.is_none(), "Stop must not re-request");
        assert_eq!(state.mode, AgentMode::Idle);
    });
}

#[test]
fn status_calls_with_two_running_subagents_each_get_exactly_one_result() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        let (mut manager, _captured) = manager_capturing_children(None);
        let first = spawn_child(&mut manager, "first");
        let second = spawn_child(&mut manager, "second");
        state.subagent_manager = Some(manager);
        let status_tool =
            crate::agent::tools::get_subagent_status::GetSubagentStatusTool::new(true);

        let (_, list) =
            resolve_subagent_call(&mut state, &status_tool, serde_json::json!({})).await;
        let listed: serde_json::Value = serde_json::from_str(&list.unwrap()).unwrap();
        let run_ids: Vec<&str> = listed["subagents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["run_id"].as_str().unwrap())
            .collect();
        assert_eq!(run_ids, [first.to_string(), second.to_string()]);

        let (_, single) = resolve_subagent_call(
            &mut state,
            &status_tool,
            serde_json::json!({"run_id": second.to_string()}),
        )
        .await;
        let entry: serde_json::Value = serde_json::from_str(&single.unwrap()).unwrap();
        assert_eq!(entry["run_id"], second.to_string());
        assert_eq!(entry["state"], "running");

        let (_, unknown) = resolve_subagent_call(
            &mut state,
            &status_tool,
            serde_json::json!({"run_id": Uuid::new_v4().to_string()}),
        )
        .await;
        assert!(unknown.unwrap_err().contains("not a direct subagent"));
    });
}

#[test]
fn steering_reaches_a_running_child_and_is_refused_once_it_ended() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        let (mut manager, captured) = manager_capturing_children(None);
        let child = spawn_child(&mut manager, "worker");
        state.subagent_manager = Some(manager);
        let steer_tool = crate::agent::tools::steer_subagent::SteerSubagentTool::new(true, 4096);

        let (_, delivered) = resolve_subagent_call(
            &mut state,
            &steer_tool,
            serde_json::json!({"run_id": child.to_string(), "message": "focus on tests"}),
        )
        .await;
        let delivered: serde_json::Value = serde_json::from_str(&delivered.unwrap()).unwrap();
        assert_eq!(delivered["status"], "delivered");
        assert!(matches!(
            captured.lock().unwrap()[0].commands.try_recv(),
            Ok(AgentCommand::ParentMessage { text }) if text == "focus on tests"
        ));

        captured.lock().unwrap()[0]
            .link
            .progress
            .set_state(crate::subagent_manager::SubagentState::WaitingForReply);
        let (_, reply) = resolve_subagent_call(
            &mut state,
            &steer_tool,
            serde_json::json!({"run_id": child.to_string(), "message": "use the cache"}),
        )
        .await;
        assert!(reply.unwrap().contains("reply_delivered"));

        captured.lock().unwrap()[0]
            .link
            .progress
            .finish(crate::subagent_manager::SubagentState::Finished, None);
        let (_, ended) = resolve_subagent_call(
            &mut state,
            &steer_tool,
            serde_json::json!({"run_id": child.to_string(), "message": "too late"}),
        )
        .await;
        assert!(ended.unwrap_err().contains("already ended"));
    });
}

#[test]
fn a_waiting_subagent_keeps_its_concurrency_slot() {
    crate::test_support::run_locked(async {
        let (mut manager, captured) = manager_capturing_children(Some(1));
        let waiting = spawn_child(&mut manager, "waiting");
        let queued = spawn_child(&mut manager, "queued");
        assert_eq!(manager.queue_len(), 1);

        captured.lock().unwrap()[0]
            .link
            .progress
            .set_state(crate::subagent_manager::SubagentState::WaitingForReply);
        assert!(!manager.has_free_slot(), "waiting is not finished");
        assert_eq!(manager.queue_len(), 1);
        assert_eq!(
            captured.lock().unwrap().len(),
            1,
            "queued child not started"
        );

        manager.on_subagent_finished(waiting);
        assert_eq!(manager.queue_len(), 0);
        assert_eq!(captured.lock().unwrap()[1].run_id, queued);
    });
}

#[test]
fn messaging_follows_direct_links_only_in_a_three_level_chain() {
    crate::test_support::run_locked(async {
        // root -> middle -> leaf; `middle` is a RunState with its own manager.
        let (mut root_manager, _root_children) = manager_capturing_children(None);
        let middle_id = spawn_child(&mut root_manager, "middle");

        let (mut middle, mut middle_updates) = run_state();
        let (mut middle_manager, middle_children) = manager_capturing_children(None);
        let leaf_id = spawn_child(&mut middle_manager, "leaf");
        let mut middle_inbox = middle_manager.take_message_receiver().unwrap();
        middle.own_run_id = Some(middle_id);
        middle.subagent_manager = Some(middle_manager);
        let steer_tool = crate::agent::tools::steer_subagent::SteerSubagentTool::new(true, 4096);

        // Downwards: the middle agent reaches its own child ...
        let (_, delivered) = resolve_subagent_call(
            &mut middle,
            &steer_tool,
            serde_json::json!({"run_id": leaf_id.to_string(), "message": "go"}),
        )
        .await;
        assert!(delivered.is_ok());
        // ... but not itself, its parent's other children, or a made-up id.
        for foreign in [middle_id, Uuid::new_v4()] {
            let (_, rejected) = resolve_subagent_call(
                &mut middle,
                &steer_tool,
                serde_json::json!({"run_id": foreign.to_string(), "message": "go"}),
            )
            .await;
            assert!(rejected.unwrap_err().contains("not a direct subagent"));
        }

        // Upwards: the leaf's message lands in the middle agent's inbox.
        let leaf_link = middle_children.lock().unwrap()[0].link.clone();
        leaf_link
            .message_sender
            .send(crate::subagent_messaging::SubagentMessage {
                sender_run_id: leaf_id,
                text: "leaf finding".to_string(),
                awaiting_reply: false,
            })
            .await
            .unwrap();
        let message = middle_inbox.recv().await.unwrap();
        assert_eq!(message.sender_run_id, leaf_id);
        middle.handle_subagent_message(message).await;
        let mut shown = false;
        while let Ok(update) = middle_updates.try_recv() {
            shown |= matches!(update, UiUpdate::AgentMessage { .. });
        }
        assert!(shown, "the leaf's message is shown to the middle agent");
    });
}

#[test]
fn inter_agent_notices_and_results_replay_as_ordinary_messages() {
    crate::test_support::run_locked(async {
        let directory = tempfile::tempdir().unwrap();
        let store = crate::Store::create(
            directory.path(),
            directory.path(),
            Uuid::new_v4(),
            "mock",
            "model",
            None,
        )
        .unwrap();
        let (mut state, _updates) = run_state();
        let child = Uuid::new_v4();
        state.context.push_async_harness_notice(
            crate::subagent_messaging::subagent_message_notice(child, "Reader", "found it"),
        );
        let result_id = Uuid::new_v4();
        state.context.push_tool_result(ToolResult {
            id: result_id,
            name: "steer_subagent".to_string(),
            result: crate::agent::tools::steer_subagent::delivered_result(child, false),
            attachments: vec![],
            result_section_id: None,
            result_metadata: None,
            result_metadata_schema: None,
            summary: vec![],
            content_sections: vec![],
            duration: Duration::from_millis(1),
            duration_measured: true,
        });
        for message in state.context.messages() {
            store.record_message(message);
        }
        store.flush().await;

        let replayed = crate::Store::read_messages(store.path()).unwrap();
        assert_eq!(replayed, state.context.messages());
        let tail = &replayed[replayed.len() - 2..];
        assert!(matches!(
            &tail[0],
            Message::User { content, kind: crate::agent::UserMessageKind::ImplicitToolNote }
                if content.contains("found it") && content.contains(&child.to_string())
        ));
        assert!(matches!(
            &tail[1],
            Message::ToolResult { value } if value.id == result_id && value.result.contains("delivered")
        ));
    });
}

#[test]
fn an_approved_steer_call_is_resolved_by_the_loop_not_executed_standalone() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let (mut manager, captured) = manager_capturing_children(None);
        let child = spawn_child(&mut manager, "worker");
        state.subagent_manager = Some(manager);
        let tool = crate::agent::tools::steer_subagent::SteerSubagentTool::new(false, 4096);
        let id = Uuid::new_v4();
        state
            .pending_tools
            .push_back(PendingTool::new(tool.create_call(
                id,
                serde_json::json!({"run_id": child.to_string(), "message": "focus on tests"}),
            )));
        state.advance_tool_queue(false).await;
        assert!(matches!(
            updates.try_recv(),
            Ok(UiUpdate::ToolPending { .. })
        ));

        state
            .handle_command(Some(AgentCommand::ApproveTool { id }))
            .await;

        assert!(matches!(
            captured.lock().unwrap()[0].commands.try_recv(),
            Ok(AgentCommand::ParentMessage { text }) if text == "focus on tests"
        ));
        let mut done = false;
        while let Ok(update) = updates.try_recv() {
            assert!(!matches!(update, UiUpdate::ToolError { .. }), "{update:?}");
            done |= matches!(update, UiUpdate::ToolDone { id: done_id, .. } if done_id == id);
        }
        assert!(done);
    });
}

#[test]
fn inter_agent_tools_offer_an_unconditional_grant() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let sandbox = Arc::new(std::sync::RwLock::new(crate::Sandbox::new()));
        let grants = Arc::new(crate::grants::GrantState::new(
            sandbox.read().unwrap().sandbox_root.clone(),
        ));
        let mut registry = ToolRegistry::new();
        registry.register(Arc::new(tools::steer_subagent::SteerSubagentTool::new(
            false, 4096,
        )));
        state.registry = Arc::new(registry.with_grant_state(Some(grants)));
        let id = Uuid::new_v4();
        let call = state
            .registry
            .create_call(
                "steer_subagent",
                id,
                serde_json::json!({"run_id": Uuid::new_v4().to_string(), "message": "go"}),
            )
            .unwrap();
        state.pending_tools.push_back(PendingTool::new(call));
        state
            .handle_command(Some(AgentCommand::RequestGrantPreview { id }))
            .await;
        let UiUpdate::GrantPreview { preview, .. } = updates.try_recv().unwrap() else {
            panic!("expected preview")
        };
        assert_eq!(preview.refusal, None);
        assert_eq!(preview.rows.len(), 1);
    });
}

#[test]
fn child_message_wakes_parent_board_wait_and_is_delivered_after_the_tool_result() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let (agent_sender, mut agent_events) = mpsc::channel(10);
        state.agent_tx = agent_sender;
        let board = crate::agent::blackboard::Blackboard::default();
        let interrupt = crate::agent::blackboard::wake::WaitInterrupt::default();
        state.wait_interrupt = Some(interrupt.clone());
        let wait_tool = Arc::new(tools::board_wait::BoardWaitTool::new(
            board, interrupt, 30, 30,
        ));
        let mut registry = ToolRegistry::new();
        registry.register(wait_tool.clone());
        state.registry = Arc::new(registry);
        let (mut manager, children) = manager_capturing_children(None);
        let child_id = spawn_child(&mut manager, "reader");
        let mut child_messages = manager.take_message_receiver().unwrap();
        let child_link = children.lock().unwrap()[0].link.clone();
        state.subagent_manager = Some(manager);
        state.is_subagent = false;
        state.mode = AgentMode::ToolPending;

        let call_id = Uuid::new_v4();
        let arguments = serde_json::json!({"key": "result.reader"});
        state.context.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            vec![ToolCallRequest {
                id: call_id,
                name: "board_wait".into(),
                arguments: arguments.clone(),
                persisted_title_arguments: vec![],
            }],
        );
        state
            .pending_tools
            .push_back(PendingTool::new(wait_tool.create_call(call_id, arguments)));
        state.advance_tool_queue(false).await;
        assert!(matches!(updates.try_recv(), Ok(UiUpdate::ToolStart { id, .. }) if id == call_id));
        tokio::task::yield_now().await;
        assert!(
            agent_events.try_recv().is_err(),
            "board wait is still pending"
        );

        child_link
            .message_sender
            .send(crate::subagent_messaging::SubagentMessage {
                sender_run_id: child_id,
                text: "please clarify the task".into(),
                awaiting_reply: true,
            })
            .await
            .unwrap();
        state
            .handle_subagent_message(child_messages.recv().await.unwrap())
            .await;
        assert!(!state.active_tool.as_ref().unwrap().cancel.is_cancelled());
        let (generation, event) = tokio::time::timeout(Duration::from_secs(1), agent_events.recv())
            .await
            .expect("child message must wake the board wait")
            .expect("board wait result");
        assert!(matches!(&event, AgentEvent::ToolDone { id, result, .. }
            if *id == call_id && serde_json::from_str::<serde_json::Value>(result).unwrap()["outcome"] == "message_received"));
        state.handle_agent_event(generation, event).await;
        let messages = state.context.messages();
        let result_index = messages
            .iter()
            .position(|message| {
                matches!(message,
            Message::ToolResult { value } if value.id == call_id)
            })
            .unwrap();
        let notice_index = messages
            .iter()
            .position(|message| {
                matches!(message,
            Message::User { content, .. } if content.contains("please clarify the task"))
            })
            .unwrap();
        assert!(
            result_index < notice_index,
            "tool result precedes the message notice"
        );
        assert_eq!(
            state.mode,
            AgentMode::Streaming,
            "parent resumes to read the message"
        );
    });
}

#[test]
fn queued_message_interrupts_each_board_wait_in_the_same_batch() {
    crate::test_support::run_locked(async {
        let (mut state, mut updates) = run_state();
        let (agent_sender, mut agent_events) = mpsc::channel(10);
        state.agent_tx = agent_sender;
        let board = crate::agent::blackboard::Blackboard::default();
        let interrupt = crate::agent::blackboard::wake::WaitInterrupt::default();
        state.wait_interrupt = Some(interrupt.clone());
        let wait_tool = Arc::new(tools::board_wait::BoardWaitTool::new(
            board, interrupt, 30, 30,
        ));
        let mut registry = ToolRegistry::new();
        registry.register(wait_tool.clone());
        state.registry = Arc::new(registry);
        state.is_subagent = false;
        state.mode = AgentMode::ToolPending;
        let ids = [Uuid::new_v4(), Uuid::new_v4()];
        let arguments = serde_json::json!({"key":"result"});
        state.context.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            ids.iter()
                .map(|id| ToolCallRequest {
                    id: *id,
                    name: "board_wait".into(),
                    arguments: arguments.clone(),
                    persisted_title_arguments: vec![],
                })
                .collect(),
        );
        for id in ids {
            state.pending_tools.push_back(PendingTool::new(
                wait_tool.create_call(id, arguments.clone()),
            ));
        }
        state.advance_tool_queue(false).await;
        assert!(matches!(updates.try_recv(), Ok(UiUpdate::ToolStart { id, .. }) if id == ids[0]));
        state
            .handle_subagent_message(crate::subagent_messaging::SubagentMessage {
                sender_run_id: Uuid::new_v4(),
                text: "please inspect the logs".into(),
                awaiting_reply: false,
            })
            .await;
        for expected_id in ids {
            let (generation, event) =
                tokio::time::timeout(Duration::from_secs(1), agent_events.recv())
                    .await
                    .expect("each wait must wake while the notice is pending")
                    .unwrap();
            assert!(matches!(&event, AgentEvent::ToolDone { id, result, .. }
                if *id == expected_id && serde_json::from_str::<serde_json::Value>(result).unwrap()["outcome"] == "message_received"));
            state.handle_agent_event(generation, event).await;
        }
        let messages = state.context.messages();
        let last_result = messages
            .iter()
            .position(|message| {
                matches!(message,
            Message::ToolResult { value } if value.id == ids[1])
            })
            .unwrap();
        let notice = messages
            .iter()
            .position(|message| {
                matches!(message,
            Message::User { content, .. } if content.contains("please inspect the logs"))
            })
            .unwrap();
        assert!(last_result < notice);
    });
}

#[test]
fn discarded_message_does_not_interrupt_a_later_board_wait() {
    crate::test_support::run_locked_paused(async {
        for discard in ["stop", "clear", "stream error", "tool limit"] {
            let (mut state, _updates) = run_state();
            let board = crate::agent::blackboard::Blackboard::default();
            let interrupt = crate::agent::blackboard::wake::WaitInterrupt::default();
            state.wait_interrupt = Some(interrupt.clone());
            state.is_subagent = false;
            state.mode = AgentMode::Streaming;
            state
                .handle_subagent_message(crate::subagent_messaging::SubagentMessage {
                    sender_run_id: Uuid::new_v4(),
                    text: "please inspect the logs".into(),
                    awaiting_reply: false,
                })
                .await;
            match discard {
                "stop" => {
                    state
                        .handle_command(Some(AgentCommand::Stop {
                            reason: String::new(),
                        }))
                        .await;
                }
                "clear" => {
                    state.handle_command(Some(AgentCommand::ClearContext)).await;
                }
                "stream error" => {
                    state
                        .handle_agent_event(
                            state.generation,
                            AgentEvent::StreamError("error".into()),
                        )
                        .await;
                }
                "tool limit" => {
                    state
                        .handle_agent_event(
                            state.generation,
                            AgentEvent::ToolCallLimitExceeded { limit: 6 },
                        )
                        .await;
                }
                _ => unreachable!(),
            }
            assert!(state.pending_steers.is_empty());
            let wait_tool = tools::board_wait::BoardWaitTool::new(board, interrupt, 30, 30);
            let call = wait_tool.create_call(Uuid::new_v4(), serde_json::json!({"key":"result"}));
            let wait = call.run(CancellationToken::new());
            tokio::pin!(wait);
            let early = tokio::time::timeout(Duration::from_secs(1), &mut wait).await;
            assert!(
                early.is_err(),
                "message discarded by {discard} must not wake a later wait"
            );
        }
    });
}

#[test]
fn delivered_message_does_not_interrupt_a_later_board_wait() {
    crate::test_support::run_locked_paused(async {
        for mode in [AgentMode::Streaming, AgentMode::ToolPending] {
            let (mut state, _updates) = run_state();
            let board = crate::agent::blackboard::Blackboard::default();
            let interrupt = crate::agent::blackboard::wake::WaitInterrupt::default();
            state.wait_interrupt = Some(interrupt.clone());
            state.is_subagent = false;
            state.mode = mode;

            state
                .handle_subagent_message(crate::subagent_messaging::SubagentMessage {
                    sender_run_id: Uuid::new_v4(),
                    text: "please inspect the logs".to_string(),
                    awaiting_reply: false,
                })
                .await;
            let event = match mode {
                AgentMode::Streaming => AgentEvent::StreamDone {
                    partial: "finished streaming".to_string(),
                },
                AgentMode::ToolPending => {
                    let id = Uuid::new_v4();
                    state.context.push_assistant_tool_call(
                        String::new(),
                        AssistantStatus::Complete,
                        vec![ToolCallRequest {
                            id,
                            name: "read".to_string(),
                            arguments: serde_json::json!({}),
                            persisted_title_arguments: vec![],
                        }],
                    );
                    result_event(id, "read", "finished tool".to_string(), false)
                }
                _ => unreachable!(),
            };
            state.handle_agent_event(state.generation, event).await;
            assert!(state.context.messages().iter().any(|message| matches!(
                message,
                Message::User { content, .. } if content.contains("please inspect the logs")
            )));

            let wait_tool = tools::board_wait::BoardWaitTool::new(board.clone(), interrupt, 30, 30);
            let call = wait_tool.create_call(Uuid::new_v4(), serde_json::json!({"key":"result"}));
            let wait = call.run(CancellationToken::new());
            tokio::pin!(wait);
            let early = tokio::time::timeout(Duration::from_secs(1), &mut wait).await;
            if let Ok(result) = early {
                panic!(
                    "the message already delivered during {mode:?} must not wake a later wait: {}",
                    result
                        .map(|value| value.text())
                        .unwrap_or_else(|error| error.to_string())
                );
            }
            board
                .apply(
                    crate::agent::blackboard::BoardAuthor::Harness,
                    crate::agent::blackboard::BoardOperation::Set {
                        key: crate::agent::blackboard::BoardKey::parse("result").unwrap(),
                        text: "complete".to_string(),
                    },
                )
                .unwrap();
            let result = tokio::time::timeout(Duration::from_secs(1), &mut wait)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&result.text()).unwrap()["outcome"],
                "revision"
            );
        }
    });
}

#[test]
fn queued_messages_interrupt_a_board_wait_without_cancelling_work() {
    crate::test_support::run_locked(async {
        let (mut state, _updates) = run_state();
        let interrupt = crate::agent::blackboard::wake::WaitInterrupt::default();
        state.wait_interrupt = Some(interrupt.clone());
        state.mode = AgentMode::ToolPending;

        state
            .handle_command(Some(AgentCommand::Prompt("new direction".to_string())))
            .await;
        assert_eq!(state.mode, AgentMode::ToolPending, "never cancels work");
        tokio::time::timeout(Duration::from_secs(1), interrupt.interrupted())
            .await
            .expect("a queued user message interrupts the wait");

        state.parent_link = Some(parent_link_for_test());
        state
            .handle_command(Some(AgentCommand::ParentMessage {
                text: "check the logs".to_string(),
            }))
            .await;
        tokio::time::timeout(Duration::from_secs(1), interrupt.interrupted())
            .await
            .expect("a parent message interrupts the wait");
    });
}

#[test]
fn the_board_is_closed_when_the_root_loop_ends_but_not_when_a_subagent_ends() {
    let board = crate::agent::blackboard::Blackboard::default();
    drop(RootBoardCloser::new(Some(board.clone()), true));
    assert!(!board.is_closed());
    drop(RootBoardCloser::new(Some(board.clone()), false));
    assert!(board.is_closed());
    board.reopen();
    assert!(!board.is_closed(), "a new root prompt can reopen the board");
}

#[test]
fn only_the_root_closes_the_board_on_stop_and_reopens_it_on_the_next_prompt() {
    crate::test_support::run_locked(async {
        let board = crate::agent::blackboard::Blackboard::default();
        let (mut subagent_state, _updates) = run_state();
        subagent_state.board = Some(board.clone());
        subagent_state.is_subagent = true;
        subagent_state
            .handle_command(Some(AgentCommand::Stop {
                reason: "stop".to_string(),
            }))
            .await;
        assert!(!board.is_closed(), "a subagent stop leaves the board open");

        let (mut root_state, _updates) = run_state();
        root_state.board = Some(board.clone());
        root_state.is_subagent = false;
        root_state
            .handle_command(Some(AgentCommand::Stop {
                reason: "stop".to_string(),
            }))
            .await;
        assert!(board.is_closed());

        root_state.mode = AgentMode::Idle;
        root_state
            .handle_command(Some(AgentCommand::Prompt("again".to_string())))
            .await;
        assert!(!board.is_closed(), "the next root prompt reopens the board");
    });
}
