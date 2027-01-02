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

//! Headless end-to-end tests for the agent blackboard through the real
//! `AgentFactory`, with a scripted provider.

mod common;

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use ylva::{
    cli_driver::run_cli_to, default_registry, AgentConfig, AutoApproveTool, DeltaChunk, EngineImpl,
    Message, Provider, Sandbox, StreamEvent, ToolRegistryConfig, ToolSchema,
};

/// Scripted conversation: the root spawns two racing subagents and then
/// tries an oversize board write; each subagent claims the same key with
/// `set_if_absent`, reads the board and ends. Every `board_write` result a
/// subagent receives is recorded together with its label.
#[derive(Default)]
struct BoardRaceProvider {
    subagent_claim_results: Mutex<Vec<(String, String)>>,
    subagent_board_reads: Mutex<Vec<String>>,
    root_oversize_result: Mutex<Option<String>>,
}

fn tool_call(name: &str, arguments: serde_json::Value) -> StreamEvent {
    StreamEvent::Delta(DeltaChunk {
        tool_call_index: 0,
        tool_call_id: None,
        function_name: Some(name.to_string()),
        arguments_fragment: Some(arguments.to_string()),
    })
}

fn tool_result(messages: &[Message], tool: &str) -> Option<String> {
    messages.iter().rev().find_map(|message| match message {
        Message::ToolResult { value } if value.name == tool => Some(value.result.clone()),
        Message::ToolError { name, error, .. } if name == tool => Some(error.clone()),
        _ => None,
    })
}

fn tool_result_count(messages: &[Message], tool: &str) -> usize {
    messages
        .iter()
        .filter(|message| matches!(message, Message::ToolResult { value } if value.name == tool))
        .count()
}

impl Provider for BoardRaceProvider {
    fn chat<'a>(
        &'a self,
        messages: Vec<Message>,
        tools: Vec<ToolSchema>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, anyhow::Result<mpsc::Receiver<StreamEvent>>> {
        assert!(tools.iter().any(|tool| tool.name == "board_write"));
        assert!(tools.iter().any(|tool| tool.name == "board_read"));
        let is_subagent = tools.iter().any(|tool| tool.name == "agent_finish");
        let events = if is_subagent {
            let label = ["racer-a", "racer-b"]
                .into_iter()
                .find(|label| {
                    messages.iter().any(|message| {
                        matches!(message, Message::User { content, .. } if content.contains(label))
                    })
                })
                .expect("the task names the racer");
            if let Some(result) = tool_result(&messages, "board_read") {
                let mut reads = self.subagent_board_reads.lock().unwrap();
                reads.push(result);
                vec![StreamEvent::Text(format!("{label} done"))]
            } else if let Some(result) = tool_result(&messages, "board_write") {
                self.subagent_claim_results
                    .lock()
                    .unwrap()
                    .push((label.to_string(), result));
                vec![tool_call("board_read", serde_json::json!({"key": "claim"}))]
            } else {
                vec![tool_call(
                    "board_write",
                    serde_json::json!({"key": "claim", "text": label, "mode": "set_if_absent"}),
                )]
            }
        } else {
            match tool_result_count(&messages, "spawn_subagent") {
                0 => vec![tool_call(
                    "spawn_subagent",
                    serde_json::json!({"label": "A", "task": "racer-a claims the key"}),
                )],
                1 => vec![tool_call(
                    "spawn_subagent",
                    serde_json::json!({"label": "B", "task": "racer-b claims the key"}),
                )],
                _ => match tool_result(&messages, "board_write") {
                    None => vec![tool_call(
                        "board_write",
                        serde_json::json!({"key": "huge", "text": "x".repeat(9000)}),
                    )],
                    Some(result) => {
                        *self.root_oversize_result.lock().unwrap() = Some(result);
                        vec![StreamEvent::Text("root done".to_string())]
                    }
                },
            }
        };
        Box::pin(async move {
            let (tx, rx) = mpsc::channel(16);
            tokio::spawn(async move {
                for event in events {
                    let _ = tx.send(event).await;
                }
                let _ = tx.send(StreamEvent::Done).await;
            });
            Ok(rx)
        })
    }

    fn name(&self) -> &str {
        "mock"
    }

    fn list_models(&self) -> BoxFuture<'_, anyhow::Result<Vec<ylva::ModelInfo>>> {
        Box::pin(async { Ok(vec![]) })
    }
}

fn spawning_profile() -> ylva::ProfileConfig {
    ylva::ProfileConfig {
        default_engine: "default".to_string(),
        agents: std::collections::HashMap::from([(
            "default".to_string(),
            AgentConfig {
                engine: None,
                compaction: None,
                description: None,
                allowed_tools: None,
                allowed_skills: None,
                timeout_secs: None,
                max_tool_iterations: None,
                persona: None,
                can_spawn: true,
                tools: std::collections::HashMap::new(),
            },
        )]),
        ..ylva::ProfileConfig::default()
    }
}

fn unlimited_concurrency_profile() -> ylva::ProfileConfig {
    ylva::ProfileConfig {
        max_concurrent_subagents: None,
        ..spawning_profile()
    }
}

fn solo_profile() -> ylva::ProfileConfig {
    let mut profile = spawning_profile();
    profile.agents.get_mut("default").unwrap().can_spawn = false;
    profile
}

async fn run_scripted(
    provider: Arc<impl Provider + 'static>,
    profile: ylva::ProfileConfig,
) -> String {
    let engine: Arc<dyn ylva::Engine> =
        Arc::new(EngineImpl::new(provider, common::test_engine_config()));
    let factory = ylva::AgentFactory::new(std::collections::HashMap::from([(
        "default".to_string(),
        engine,
    )]))
    .with_auto_approve(AutoApproveTool::Spawn)
    .with_auto_approve(AutoApproveTool::SteerSubagent);
    let (agent, ui_rx) = factory
        .create(&profile, "default", ylva::Role::Root)
        .expect("factory creates root agent");
    let registry = Arc::new(
        default_registry(
            Arc::new(std::sync::RwLock::new(Sandbox::new())),
            ToolRegistryConfig::default(),
        )
        .expect("valid sandbox fixture"),
    );
    let mut output = Vec::new();
    run_cli_to(agent, ui_rx, registry, "go".to_string(), &mut output)
        .await
        .expect("headless run succeeds");
    String::from_utf8(output).expect("utf8 output")
}

#[tokio::test]
async fn two_subagents_racing_set_if_absent_yield_one_winner_and_caps_refuse_oversize_writes() {
    let provider = Arc::new(BoardRaceProvider::default());
    let output = run_scripted(Arc::clone(&provider), spawning_profile()).await;
    assert!(output.contains("root done"), "output: {output}");

    let claims = provider.subagent_claim_results.lock().unwrap();
    assert_eq!(claims.len(), 2, "both racers tried; output: {output}");
    let winners: Vec<_> = claims
        .iter()
        .filter(|(_, result)| result.contains("\"created\":true"))
        .collect();
    let losers: Vec<_> = claims
        .iter()
        .filter(|(_, result)| result.contains("already exists"))
        .collect();
    assert_eq!(winners.len(), 1, "claims: {claims:?}");
    assert_eq!(losers.len(), 1, "claims: {claims:?}");
    assert!(
        losers[0].1.contains("last written by "),
        "the loser is told the holder: {}",
        losers[0].1
    );

    let reads = provider.subagent_board_reads.lock().unwrap();
    assert_eq!(reads.len(), 2);
    for read in reads.iter() {
        assert!(read.contains(&winners[0].0), "both see the winner: {read}");
    }

    let oversize = provider.root_oversize_result.lock().unwrap().clone();
    assert!(
        oversize.is_some_and(|result| result.contains("byte limit per entry")),
        "output: {output}"
    );
    assert!(output.contains("[board]"), "writes are printed: {output}");
}

/// Scripted conversation: the root writes an open entry and spawns two
/// subagents that both try to claim it; the root then marks it done and
/// reads it back.
struct ClaimProvider {
    subagent_claim_results: Mutex<Vec<String>>,
    root_final_read: Mutex<Option<String>>,
    /// Keeps both claimants running until both claim attempts are made.
    both_attempted: tokio::sync::Barrier,
}

impl Default for ClaimProvider {
    fn default() -> Self {
        Self {
            subagent_claim_results: Mutex::default(),
            root_final_read: Mutex::default(),
            both_attempted: tokio::sync::Barrier::new(2),
        }
    }
}

impl Provider for ClaimProvider {
    fn chat<'a>(
        &'a self,
        messages: Vec<Message>,
        tools: Vec<ToolSchema>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, anyhow::Result<mpsc::Receiver<StreamEvent>>> {
        let is_subagent = tools.iter().any(|tool| tool.name == "agent_finish");
        let mut wait_for_both_attempts = false;
        let events = if is_subagent {
            match tool_result(&messages, "board_write") {
                Some(result) => {
                    self.subagent_claim_results.lock().unwrap().push(result);
                    wait_for_both_attempts = true;
                    vec![StreamEvent::Text("claim attempted".to_string())]
                }
                None => vec![tool_call(
                    "board_write",
                    serde_json::json!({"key": "task", "status": "in_progress"}),
                )],
            }
        } else {
            let writes = tool_result_count(&messages, "board_write");
            let spawns = tool_result_count(&messages, "spawn_subagent");
            match (writes, spawns) {
                (0, 0) => vec![tool_call(
                    "board_write",
                    serde_json::json!({"key": "task", "text": "run the checks"}),
                )],
                (1, 0) => ["A", "B"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, label)| {
                        StreamEvent::Delta(DeltaChunk {
                            tool_call_index: index,
                            tool_call_id: Some(format!("spawn-{label}")),
                            function_name: Some("spawn_subagent".to_string()),
                            arguments_fragment: Some(
                                serde_json::json!({"label": label, "task": "claim the task entry"})
                                    .to_string(),
                            ),
                        })
                    })
                    .collect(),
                (1, _) if self.subagent_claim_results.lock().unwrap().len() < 2 => {
                    vec![StreamEvent::Text("waiting for the claims".to_string())]
                }
                (1, _) => vec![tool_call(
                    "board_write",
                    serde_json::json!({"key": "task", "status": "done"}),
                )],
                _ => match tool_result(&messages, "board_read") {
                    None => vec![tool_call("board_read", serde_json::json!({"key": "task"}))],
                    Some(result) => {
                        *self.root_final_read.lock().unwrap() = Some(result);
                        vec![StreamEvent::Text("root done".to_string())]
                    }
                },
            }
        };
        Box::pin(async move {
            if wait_for_both_attempts {
                self.both_attempted.wait().await;
            }
            let (tx, rx) = mpsc::channel(16);
            tokio::spawn(async move {
                for event in events {
                    let _ = tx.send(event).await;
                }
                let _ = tx.send(StreamEvent::Done).await;
            });
            Ok(rx)
        })
    }

    fn name(&self) -> &str {
        "mock"
    }

    fn list_models(&self) -> BoxFuture<'_, anyhow::Result<Vec<ylva::ModelInfo>>> {
        Box::pin(async { Ok(vec![]) })
    }
}

#[tokio::test]
async fn claim_race_has_one_claimant_and_the_root_may_finish_the_in_progress_entry() {
    let provider = Arc::new(ClaimProvider::default());
    let output = run_scripted(Arc::clone(&provider), unlimited_concurrency_profile()).await;
    assert!(output.contains("root done"), "output: {output}");

    let results = provider.subagent_claim_results.lock().unwrap();
    assert_eq!(results.len(), 2, "both tried; output: {output}");
    let winners: Vec<_> = results
        .iter()
        .filter(|result| result.contains("\"status\":\"in_progress\""))
        .collect();
    assert_eq!(winners.len(), 1, "results: {results:?}");
    let claimant = serde_json::from_str::<serde_json::Value>(winners[0]).unwrap()["claimant"]
        .as_str()
        .expect("the winner is told it is the claimant")
        .to_string();
    let refusal = results
        .iter()
        .find(|result| result.contains("claimed by"))
        .expect("the loser is refused");
    assert!(
        refusal.contains(&claimant[..8]),
        "names the claimant: {refusal}"
    );

    let read = provider.root_final_read.lock().unwrap().clone().unwrap();
    let entry = &serde_json::from_str::<serde_json::Value>(&read).unwrap()["entries"][0];
    assert_eq!(entry["status"], "done", "{read}");
    assert_eq!(entry["text"], "run the checks");
    assert!(entry.get("claimant").is_none(), "{read}");
}

#[tokio::test(start_paused = true)]
async fn board_wait_tool_returns_an_already_final_entry() {
    use ylva::agent::blackboard::wake::WaitInterrupt;
    use ylva::agent::blackboard::Blackboard;
    use ylva::agent::blackboard::BoardAuthor;
    use ylva::agent::tools::board_wait::BoardWaitTool;
    use ylva::agent::tools::board_write::BoardWriteTool;
    use ylva::agent::tools::Tool;

    let board = Blackboard::default();
    let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
    let arguments = serde_json::json!({"key": "result.a", "text": "complete", "status": "done"});
    write.validate_args(&arguments).unwrap();
    write
        .create_call(uuid::Uuid::new_v4(), arguments)
        .run(CancellationToken::new())
        .await
        .unwrap();

    let wait = BoardWaitTool::new(board, WaitInterrupt::default(), 30, 30);
    let arguments = serde_json::json!({"key": "result.a", "until_final": true});
    wait.validate_args(&arguments).unwrap();
    let started = tokio::time::Instant::now();
    let result = wait
        .create_call(uuid::Uuid::new_v4(), arguments)
        .run(CancellationToken::new())
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
    assert_eq!(result["outcome"], "revision", "{result}");
    assert_eq!(result["entries"][0]["key"], "result.a");
    assert_eq!(result["entries"][0]["status"], "done");
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

#[tokio::test(start_paused = true)]
async fn board_wait_cursor_finds_changes_after_read_and_supports_repeated_waits() {
    use ylva::agent::blackboard::{wake::WaitInterrupt, Blackboard, BoardAuthor};
    use ylva::agent::tools::{
        board_read::BoardReadTool, board_wait::BoardWaitTool, board_write::BoardWriteTool, Tool,
    };

    let board = Blackboard::default();
    let read = BoardReadTool::new(board.clone());
    let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
    let wait = BoardWaitTool::new(board, WaitInterrupt::default(), 30, 30);
    let result = read
        .create_call(uuid::Uuid::new_v4(), serde_json::json!({}))
        .run(CancellationToken::new())
        .await
        .unwrap();
    let cursor = serde_json::from_str::<serde_json::Value>(&result.text()).unwrap()["revision"]
        .as_u64()
        .unwrap();
    for key in ["result.a", "result.b"] {
        let arguments = serde_json::json!({"key": key, "text": "complete", "status": "done"});
        write
            .create_call(uuid::Uuid::new_v4(), arguments)
            .run(CancellationToken::new())
            .await
            .unwrap();
    }
    let arguments =
        serde_json::json!({"prefix": "result.", "until_final": true, "since_revision": cursor});
    wait.validate_args(&arguments).unwrap();
    let result = wait
        .create_call(uuid::Uuid::new_v4(), arguments)
        .run(CancellationToken::new())
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
    assert_eq!(result["outcome"], "revision", "{result}");
    assert_eq!(result["revision"], 2, "{result}");
    assert_eq!(result["entries"].as_array().unwrap().len(), 2);
    let arguments = serde_json::json!({"prefix": "result.", "until_final": true, "since_revision": result["revision"]});
    let result = wait
        .create_call(uuid::Uuid::new_v4(), arguments)
        .run(CancellationToken::new())
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
    assert_eq!(result["outcome"], "timeout", "{result}");
    assert_eq!(result["revision"], 2, "{result}");
}

#[tokio::test(start_paused = true)]
async fn board_wait_cursor_preserves_both_deletions_and_changed_entries() {
    use ylva::agent::blackboard::{wake::WaitInterrupt, Blackboard, BoardAuthor};
    use ylva::agent::tools::{board_wait::BoardWaitTool, board_write::BoardWriteTool, Tool};

    for target in [
        serde_json::json!({"prefix": "result."}),
        serde_json::json!({"keys": ["result.a", "result.b"]}),
    ] {
        let board = Blackboard::default();
        let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
        let wait = BoardWaitTool::new(board, WaitInterrupt::default(), 30, 30);
        for (key, text) in [("result.a", "old"), ("result.b", "draft")] {
            write
                .create_call(
                    uuid::Uuid::new_v4(),
                    serde_json::json!({"key": key, "text": text}),
                )
                .run(CancellationToken::new())
                .await
                .unwrap();
        }
        write
            .create_call(
                uuid::Uuid::new_v4(),
                serde_json::json!({"key": "result.a", "mode": "delete"}),
            )
            .run(CancellationToken::new())
            .await
            .unwrap();
        write
            .create_call(
                uuid::Uuid::new_v4(),
                serde_json::json!({"key": "result.b", "status": "done"}),
            )
            .run(CancellationToken::new())
            .await
            .unwrap();
        let mut arguments = target;
        arguments["since_revision"] = 2.into();
        arguments["until_final"] = true.into();
        let result = wait
            .create_call(uuid::Uuid::new_v4(), arguments)
            .run(CancellationToken::new())
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
        assert_eq!(result["revision"], 4, "{result}");
        assert_eq!(result["entries"][0]["key"], "result.b", "{result}");
        assert_eq!(
            result["deleted_keys"],
            serde_json::json!(["result.a"]),
            "{result}"
        );
        let arguments = serde_json::json!({"prefix": "result.", "until_final": true, "since_revision": result["revision"]});
        let result = wait
            .create_call(uuid::Uuid::new_v4(), arguments)
            .run(CancellationToken::new())
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
        assert_eq!(result["outcome"], "timeout", "{result}");
    }
}

#[tokio::test(start_paused = true)]
async fn board_wait_detects_deleted_entries_restored_from_persistence() {
    use ylva::agent::blackboard::{
        wake::WaitInterrupt, Blackboard, BoardAuthor, BoardKey, BoardOperation, BoardState,
    };
    use ylva::agent::tools::{board_wait::BoardWaitTool, Tool};

    let mut state = BoardState::default();
    let key = BoardKey::parse("result.a").unwrap();
    state
        .apply(
            BoardAuthor::Root,
            BoardOperation::Set {
                key: key.clone(),
                text: "draft".into(),
            },
            String::new(),
        )
        .unwrap();
    state.restore_removal(&key, 2);
    let board = Blackboard::default();
    board.restore(state);
    let wait = BoardWaitTool::new(board, WaitInterrupt::default(), 30, 30);
    let result = wait
        .create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({"key": "result.a", "since_revision": 1}),
        )
        .run(CancellationToken::new())
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
    assert_eq!(result["outcome"], "deleted", "{result}");
    assert_eq!(result["deleted_keys"], serde_json::json!(["result.a"]));
    assert_eq!(result["revision"], 2);
}

#[tokio::test(start_paused = true)]
async fn board_wait_interruption_does_not_skip_matching_changes_and_its_cursor() {
    use ylva::agent::blackboard::{wake::WaitInterrupt, Blackboard, BoardAuthor};
    use ylva::agent::tools::{board_wait::BoardWaitTool, board_write::BoardWriteTool, Tool};

    let board = Blackboard::default();
    let interrupt = WaitInterrupt::default();
    let write = BoardWriteTool::new(board.clone(), BoardAuthor::Root);
    let wait = BoardWaitTool::new(board, interrupt.clone(), 30, 30);
    interrupt.fire();
    write
        .create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({"key": "result.a", "text": "one"}),
        )
        .run(CancellationToken::new())
        .await
        .unwrap();
    let arguments = serde_json::json!({"key": "result.a", "since_revision": 0});
    let result = wait
        .create_call(uuid::Uuid::new_v4(), arguments)
        .run(CancellationToken::new())
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
    assert_eq!(result["outcome"], "revision", "{result}");
    assert_eq!(result["revision"], 1, "{result}");
    let arguments = serde_json::json!({"key": "result.a", "since_revision": result["revision"]});
    let result = wait
        .create_call(uuid::Uuid::new_v4(), arguments)
        .run(CancellationToken::new())
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
    assert_eq!(result["outcome"], "message_received", "{result}");
    assert_eq!(result["revision"], 1, "{result}");
    write
        .create_call(
            uuid::Uuid::new_v4(),
            serde_json::json!({"key": "result.a", "text": "two"}),
        )
        .run(CancellationToken::new())
        .await
        .unwrap();
    let arguments = serde_json::json!({"key": "result.a", "since_revision": result["revision"]});
    let result = wait
        .create_call(uuid::Uuid::new_v4(), arguments)
        .run(CancellationToken::new())
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result.text()).unwrap();
    assert_eq!(result["outcome"], "revision", "{result}");
    assert_eq!(result["entries"][0]["text"], "two", "{result}");
    assert_eq!(result["revision"], 2, "{result}");
}

#[derive(Clone, Copy, PartialEq)]
enum WaitScenario {
    DelayedWrite,
    ClaimantEnds,
    Timeout,
    WriterFails,
    FinalStatusGate,
    ListedKeys,
}

/// The root waits on the board while a subagent acts (or nobody does); the
/// provider records what the root's wait returned and how many requests the
/// root made.
struct WaitProvider {
    scenario: WaitScenario,
    root_requests: std::sync::atomic::AtomicUsize,
    requests_when_wait_returned: Mutex<Option<usize>>,
    write_issued_at: Mutex<Option<std::time::Instant>>,
    root_resumed_at: Mutex<Option<std::time::Instant>>,
    wait_result: Mutex<Option<String>>,
}

impl WaitProvider {
    fn new(scenario: WaitScenario) -> Self {
        Self {
            scenario,
            root_requests: Default::default(),
            requests_when_wait_returned: Mutex::default(),
            write_issued_at: Mutex::default(),
            root_resumed_at: Mutex::default(),
            wait_result: Mutex::default(),
        }
    }
}

impl Provider for WaitProvider {
    fn chat<'a>(
        &'a self,
        messages: Vec<Message>,
        tools: Vec<ToolSchema>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, anyhow::Result<mpsc::Receiver<StreamEvent>>> {
        let is_subagent = tools.iter().any(|tool| tool.name == "agent_finish");
        let mut delay = std::time::Duration::ZERO;
        let events = if is_subagent {
            let writes = tool_result_count(&messages, "board_write");
            match (self.scenario, tool_result(&messages, "board_write")) {
                (WaitScenario::WriterFails, Some(_)) => vec![tool_call(
                    "agent_finish",
                    serde_json::json!({"status": "failure", "error": "could not finish"}),
                )],
                (WaitScenario::WriterFails, None) => {
                    delay = std::time::Duration::from_millis(300);
                    vec![tool_call(
                        "board_write",
                        serde_json::json!({"key": "result", "text": "draft"}),
                    )]
                }
                (WaitScenario::FinalStatusGate, _) if writes == 0 => vec![tool_call(
                    "board_write",
                    serde_json::json!({"key": "gate", "text": "draft"}),
                )],
                (WaitScenario::FinalStatusGate, _) if writes == 1 => {
                    delay = std::time::Duration::from_millis(500);
                    vec![tool_call(
                        "board_write",
                        serde_json::json!({"key": "gate", "status": "done"}),
                    )]
                }
                (_, Some(_)) => vec![StreamEvent::Text("subagent done".to_string())],
                (WaitScenario::ClaimantEnds, None) => {
                    delay = std::time::Duration::from_millis(300);
                    vec![tool_call(
                        "board_write",
                        serde_json::json!({"key": "task", "status": "in_progress"}),
                    )]
                }
                _ => {
                    delay = std::time::Duration::from_millis(300);
                    *self.write_issued_at.lock().unwrap() = Some(std::time::Instant::now() + delay);
                    let key = if self.scenario == WaitScenario::ListedKeys {
                        "result.b"
                    } else {
                        "result"
                    };
                    vec![tool_call(
                        "board_write",
                        serde_json::json!({"key": key, "text": "finished"}),
                    )]
                }
            }
        } else {
            let request_number = self
                .root_requests
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1;
            let spawned = tool_result_count(&messages, "spawn_subagent") > 0;
            let wait_arguments = match self.scenario {
                WaitScenario::DelayedWrite => {
                    serde_json::json!({"key": "result", "timeout_seconds": 30})
                }
                WaitScenario::ClaimantEnds => {
                    serde_json::json!({"key": "task", "until_final": true, "timeout_seconds": 30})
                }
                WaitScenario::Timeout => serde_json::json!({"key": "never", "timeout_seconds": 1}),
                WaitScenario::WriterFails => {
                    serde_json::json!({"key": "result", "until_final": true, "timeout_seconds": 30})
                }
                WaitScenario::FinalStatusGate => {
                    serde_json::json!({"key": "gate", "until_final": true, "timeout_seconds": 30})
                }
                WaitScenario::ListedKeys => serde_json::json!({
                    "keys": ["result.a", "result.b", "result.c"],
                    "timeout_seconds": 30
                }),
            };
            if let Some(result) = tool_result(&messages, "board_wait") {
                self.requests_when_wait_returned
                    .lock()
                    .unwrap()
                    .get_or_insert(request_number);
                self.root_resumed_at
                    .lock()
                    .unwrap()
                    .get_or_insert(std::time::Instant::now());
                self.wait_result.lock().unwrap().get_or_insert(result);
                vec![StreamEvent::Text("root done".to_string())]
            } else if self.scenario == WaitScenario::Timeout || spawned {
                vec![tool_call("board_wait", wait_arguments)]
            } else if self.scenario == WaitScenario::ClaimantEnds
                && tool_result_count(&messages, "board_write") == 0
            {
                vec![tool_call(
                    "board_write",
                    serde_json::json!({"key": "task", "text": "run the checks"}),
                )]
            } else {
                vec![tool_call(
                    "spawn_subagent",
                    serde_json::json!({"label": "W", "task": "do the work"}),
                )]
            }
        };
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            let (tx, rx) = mpsc::channel(16);
            tokio::spawn(async move {
                for event in events {
                    let _ = tx.send(event).await;
                }
                let _ = tx.send(StreamEvent::Done).await;
            });
            Ok(rx)
        })
    }

    fn name(&self) -> &str {
        "mock"
    }

    fn list_models(&self) -> BoxFuture<'_, anyhow::Result<Vec<ylva::ModelInfo>>> {
        Box::pin(async { Ok(vec![]) })
    }
}

fn parsed_wait_result(provider: &WaitProvider) -> serde_json::Value {
    let result = provider
        .wait_result
        .lock()
        .unwrap()
        .clone()
        .expect("wait returned");
    serde_json::from_str(&result).expect("wait result is JSON")
}

#[tokio::test]
async fn a_waiting_root_makes_no_requests_and_resumes_within_two_seconds_of_the_write() {
    let provider = Arc::new(WaitProvider::new(WaitScenario::DelayedWrite));
    let output = run_scripted(Arc::clone(&provider), unlimited_concurrency_profile()).await;
    assert!(output.contains("root done"), "output: {output}");

    let result = parsed_wait_result(&provider);
    assert_eq!(result["outcome"], "revision", "{result}");
    assert_eq!(result["entries"][0]["key"], "result");
    // spawn request, wait request and the request after it: nothing while waiting.
    assert_eq!(
        *provider.requests_when_wait_returned.lock().unwrap(),
        Some(3)
    );
    let written = provider.write_issued_at.lock().unwrap().unwrap();
    let resumed = provider.root_resumed_at.lock().unwrap().unwrap();
    assert!(
        resumed.saturating_duration_since(written) < std::time::Duration::from_secs(2),
        "resumed too late"
    );
}

#[tokio::test]
async fn a_wait_for_a_final_status_ends_when_the_claimant_ends_without_finishing() {
    let provider = Arc::new(WaitProvider::new(WaitScenario::ClaimantEnds));
    let output = run_scripted(Arc::clone(&provider), unlimited_concurrency_profile()).await;
    assert!(output.contains("root done"), "output: {output}");

    let result = parsed_wait_result(&provider);
    assert_eq!(result["outcome"], "claimant_ended", "{result}");
    assert!(result["ended_run"]["run_id"].is_string(), "{result}");
}

#[tokio::test]
async fn a_wait_without_a_matching_change_times_out() {
    let provider = Arc::new(WaitProvider::new(WaitScenario::Timeout));
    let output = run_scripted(Arc::clone(&provider), spawning_profile()).await;
    assert!(output.contains("root done"), "output: {output}");
    assert_eq!(parsed_wait_result(&provider)["outcome"], "timeout");
}

#[tokio::test]
async fn a_wait_for_a_final_status_ends_when_the_last_writer_fails() {
    let provider = Arc::new(WaitProvider::new(WaitScenario::WriterFails));
    let output = run_scripted(Arc::clone(&provider), unlimited_concurrency_profile()).await;
    assert!(output.contains("root done"), "output: {output}");

    let result = parsed_wait_result(&provider);
    assert_eq!(result["outcome"], "writer_ended", "{result}");
    assert_eq!(result["ended_run"]["reason"], "failed", "{result}");
}

#[tokio::test]
async fn a_final_status_wait_ignores_interim_revisions_and_resumes_on_done() {
    let provider = Arc::new(WaitProvider::new(WaitScenario::FinalStatusGate));
    let output = run_scripted(Arc::clone(&provider), unlimited_concurrency_profile()).await;
    assert!(output.contains("root done"), "output: {output}");

    let result = parsed_wait_result(&provider);
    assert_eq!(result["outcome"], "revision", "{result}");
    assert_eq!(result["entries"][0]["status"], "done", "{result}");
    assert_eq!(result["entries"][0]["revision"], 2, "{result}");
}

/// A subagent waits on a key nobody writes; the root steers it, which must
/// end the subagent's wait without cancelling it.
#[derive(Default)]
struct SteerProvider {
    subagent_wait_result: Mutex<Option<String>>,
}

impl Provider for SteerProvider {
    fn chat<'a>(
        &'a self,
        messages: Vec<Message>,
        tools: Vec<ToolSchema>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, anyhow::Result<mpsc::Receiver<StreamEvent>>> {
        let is_subagent = tools.iter().any(|tool| tool.name == "agent_finish");
        let mut delay = std::time::Duration::ZERO;
        let events = if is_subagent {
            match tool_result(&messages, "board_wait") {
                Some(result) => {
                    self.subagent_wait_result
                        .lock()
                        .unwrap()
                        .get_or_insert(result);
                    vec![StreamEvent::Text("subagent done".to_string())]
                }
                None => vec![tool_call(
                    "board_wait",
                    serde_json::json!({"key": "never", "timeout_seconds": 60}),
                )],
            }
        } else if let Some(spawn_result) = tool_result(&messages, "spawn_subagent") {
            if tool_result(&messages, "steer_subagent").is_some() {
                vec![StreamEvent::Text("root done".to_string())]
            } else {
                let run_id = serde_json::from_str::<serde_json::Value>(&spawn_result)
                    .ok()
                    .and_then(|value| value["run_id"].as_str().map(str::to_string))
                    .expect("spawn result names the run");
                delay = std::time::Duration::from_millis(500);
                vec![tool_call(
                    "steer_subagent",
                    serde_json::json!({"run_id": run_id, "message": "stop waiting, use the cache"}),
                )]
            }
        } else {
            vec![tool_call(
                "spawn_subagent",
                serde_json::json!({"label": "S", "task": "wait for the result"}),
            )]
        };
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            let (tx, rx) = mpsc::channel(16);
            tokio::spawn(async move {
                for event in events {
                    let _ = tx.send(event).await;
                }
                let _ = tx.send(StreamEvent::Done).await;
            });
            Ok(rx)
        })
    }

    fn name(&self) -> &str {
        "mock"
    }

    fn list_models(&self) -> BoxFuture<'_, anyhow::Result<Vec<ylva::ModelInfo>>> {
        Box::pin(async { Ok(vec![]) })
    }
}

#[tokio::test]
async fn steering_a_subagent_ends_its_board_wait_long_before_the_timeout() {
    let provider = Arc::new(SteerProvider::default());
    let started = std::time::Instant::now();
    let output = run_scripted(Arc::clone(&provider), unlimited_concurrency_profile()).await;
    assert!(output.contains("root done"), "output: {output}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20));

    let result = provider
        .subagent_wait_result
        .lock()
        .unwrap()
        .clone()
        .expect("the subagent's wait returned");
    let result: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["outcome"], "message_received", "{result}");
}

/// A single agent that never spawns: it writes a note, then reads the board
/// `reads` times and ends. Records the tool names it was offered and each
/// `board_read` result.
struct SoloNotesProvider {
    reads: usize,
    offered_tools: Mutex<Vec<String>>,
}

impl SoloNotesProvider {
    fn new(reads: usize) -> Self {
        Self {
            reads,
            offered_tools: Mutex::new(Vec::new()),
        }
    }
}

impl Provider for SoloNotesProvider {
    fn chat<'a>(
        &'a self,
        messages: Vec<Message>,
        tools: Vec<ToolSchema>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, anyhow::Result<mpsc::Receiver<StreamEvent>>> {
        *self.offered_tools.lock().unwrap() = tools.iter().map(|tool| tool.name.clone()).collect();
        let events = if tool_result(&messages, "board_write").is_none() {
            vec![tool_call(
                "board_write",
                serde_json::json!({"key": "todo.checks", "text": "run the checks"}),
            )]
        } else if tool_result_count(&messages, "board_read") < self.reads {
            vec![tool_call(
                "board_read",
                serde_json::json!({"key": "todo.checks"}),
            )]
        } else {
            vec![StreamEvent::Text("solo done".to_string())]
        };
        Box::pin(async move {
            let (tx, rx) = mpsc::channel(16);
            tokio::spawn(async move {
                for event in events {
                    let _ = tx.send(event).await;
                }
                let _ = tx.send(StreamEvent::Done).await;
            });
            Ok(rx)
        })
    }

    fn name(&self) -> &str {
        "mock"
    }

    fn list_models(&self) -> BoxFuture<'_, anyhow::Result<Vec<ylva::ModelInfo>>> {
        Box::pin(async { Ok(vec![]) })
    }
}

#[tokio::test]
async fn an_agent_without_subagents_keeps_durable_notes_on_the_board() {
    let provider = Arc::new(SoloNotesProvider::new(1));
    let output = run_scripted(Arc::clone(&provider), solo_profile()).await;
    assert!(output.contains("solo done"), "output: {output}");
    let offered = provider.offered_tools.lock().unwrap();
    assert!(offered.iter().any(|name| name == "board_write"));
    assert!(offered.iter().any(|name| name == "board_read"));
    assert!(!offered.iter().any(|name| name == "spawn_subagent"));
}

#[tokio::test(start_paused = true)]
async fn repeated_unchanged_board_reads_are_delayed_with_a_growing_interval() {
    let provider = Arc::new(SoloNotesProvider::new(4));
    let started = tokio::time::Instant::now();
    let output = run_scripted(Arc::clone(&provider), solo_profile()).await;
    assert!(output.contains("solo done"), "output: {output}");
    // The first read is immediate; the repeats wait 5, 10 and 20 seconds.
    let elapsed = started.elapsed();
    assert!(
        elapsed >= std::time::Duration::from_secs(35)
            && elapsed < std::time::Duration::from_secs(40),
        "elapsed: {elapsed:?}"
    );
}

#[tokio::test]
async fn a_wait_on_three_listed_keys_wakes_when_any_one_is_written() {
    let provider = Arc::new(WaitProvider::new(WaitScenario::ListedKeys));
    let output = run_scripted(Arc::clone(&provider), unlimited_concurrency_profile()).await;
    assert!(output.contains("root done"), "output: {output}");

    let result = parsed_wait_result(&provider);
    assert_eq!(result["outcome"], "revision", "{result}");
    assert_eq!(result["entries"].as_array().unwrap().len(), 1, "{result}");
    assert_eq!(result["entries"][0]["key"], "result.b");
}
