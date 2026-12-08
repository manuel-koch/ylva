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

//! Headless end-to-end tests for inter-agent communication through the real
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

/// Scripted conversation: the root spawns a subagent; the subagent asks its
/// parent a question and waits; the root answers via `steer_subagent`; the
/// subagent then ends. Every request's tool names are recorded.
struct QuestionAndReplyProvider {
    root_tool_names: Arc<Mutex<Vec<Vec<String>>>>,
    subagent_saw_reply: Arc<Mutex<bool>>,
}

fn tool_call(name: &str, arguments: serde_json::Value) -> StreamEvent {
    StreamEvent::Delta(DeltaChunk {
        tool_call_index: 0,
        tool_call_id: None,
        function_name: Some(name.to_string()),
        arguments_fragment: Some(arguments.to_string()),
    })
}

fn tool_result_count(messages: &[Message], tool: &str) -> usize {
    messages
        .iter()
        .filter(|message| matches!(message, Message::ToolResult { value } if value.name == tool))
        .count()
}

impl Provider for QuestionAndReplyProvider {
    fn chat<'a>(
        &'a self,
        messages: Vec<Message>,
        tools: Vec<ToolSchema>,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, anyhow::Result<mpsc::Receiver<StreamEvent>>> {
        let is_subagent = tools.iter().any(|tool| tool.name == "agent_finish");
        let events = if is_subagent {
            let reply = messages.iter().find_map(|message| match message {
                Message::ToolResult { value } if value.name == "message_parent" => {
                    Some(value.result.clone())
                }
                _ => None,
            });
            match reply {
                Some(text) => {
                    *self.subagent_saw_reply.lock().unwrap() = text.contains("use config.toml");
                    vec![StreamEvent::Text("subagent done".to_string())]
                }
                None => vec![tool_call(
                    "message_parent",
                    serde_json::json!({
                        "message": "which file should I read?",
                        "wait_for_reply_seconds": 30,
                    }),
                )],
            }
        } else {
            self.root_tool_names
                .lock()
                .unwrap()
                .push(tools.iter().map(|tool| tool.name.clone()).collect());
            let notice = messages.iter().find_map(|message| match message {
                Message::User { content, .. } if content.contains("[Message from subagent ") => {
                    Some(content.clone())
                }
                _ => None,
            });
            if tool_result_count(&messages, "spawn_subagent") == 0 {
                vec![tool_call(
                    "spawn_subagent",
                    serde_json::json!({"label": "Reader", "task": "read the file"}),
                )]
            } else if let (Some(notice), 0) =
                (notice, tool_result_count(&messages, "steer_subagent"))
            {
                let run_id = notice
                    .split("[Message from subagent ")
                    .nth(1)
                    .and_then(|rest| rest.split(' ').next())
                    .expect("notice names the sender")
                    .to_string();
                vec![tool_call(
                    "steer_subagent",
                    serde_json::json!({"run_id": run_id, "message": "use config.toml"}),
                )]
            } else {
                vec![StreamEvent::Text("root done".to_string())]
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

    fn list_models(&self) -> futures::future::BoxFuture<'_, anyhow::Result<Vec<ylva::ModelInfo>>> {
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

async fn run_scripted(
    provider: Arc<QuestionAndReplyProvider>,
    flags: &[AutoApproveTool],
) -> String {
    let engine: Arc<dyn ylva::Engine> =
        Arc::new(EngineImpl::new(provider, common::test_engine_config()));
    let mut factory = ylva::AgentFactory::new(std::collections::HashMap::from([(
        "default".to_string(),
        engine,
    )]))
    .with_auto_approve(AutoApproveTool::Spawn);
    for flag in flags {
        factory = factory.with_auto_approve(*flag);
    }
    let (agent, ui_rx) = factory
        .create(&spawning_profile(), "default", ylva::Role::Root)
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
async fn a_subagent_question_is_answered_by_the_parent_and_returned_as_the_wait_result() {
    let provider = Arc::new(QuestionAndReplyProvider {
        root_tool_names: Arc::default(),
        subagent_saw_reply: Arc::default(),
    });
    let output = run_scripted(
        Arc::clone(&provider),
        &[
            AutoApproveTool::SteerSubagent,
            AutoApproveTool::MessageParent,
        ],
    )
    .await;
    assert!(output.contains("root done"), "output: {output}");
    assert!(
        *provider.subagent_saw_reply.lock().unwrap(),
        "the subagent must receive the parent's reply as its message_parent result; output: {output}"
    );
    assert!(
        output.contains("message from parent: "),
        "the exchange is shown; output: {output}"
    );
    let root_tools = provider.root_tool_names.lock().unwrap();
    assert!(root_tools
        .iter()
        .all(|names| names.contains(&"get_subagent_status".to_string())
            && names.contains(&"steer_subagent".to_string())));
}

#[tokio::test]
async fn headless_runs_without_the_flags_do_not_offer_the_sending_tools() {
    let provider = Arc::new(QuestionAndReplyProvider {
        root_tool_names: Arc::default(),
        subagent_saw_reply: Arc::default(),
    });
    let _ = run_scripted(Arc::clone(&provider), &[]).await;
    let root_tools = provider.root_tool_names.lock().unwrap();
    assert!(!root_tools.is_empty());
    for names in root_tools.iter() {
        assert!(names.contains(&"get_subagent_status".to_string()));
        assert!(!names.contains(&"steer_subagent".to_string()));
    }
}
