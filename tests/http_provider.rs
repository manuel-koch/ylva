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

mod common;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use ylva::llm::ProviderRegistry;
use ylva::{
    AgentCommand, AgentLoop, AssistantStatus, EdenAiProvider, Engine, EngineConfig, EngineImpl,
    InputModality, Message, OllamaProvider, OpenAiCompatibleProvider, OpenRouterProvider, Provider,
    ProviderConnectionConfig, ProviderModelOption, StreamEvent, ToolAttachment, ToolRegistry,
    ToolResult, UiUpdate, UserMessageKind, DEFAULT_SOUL, TOOL_PROTOCOL_SYSTEM_PROMPT,
};

use common::collect_until;
use common::mock_llm_server::{
    content_frame, tool_call_frame, MockLlmConfig, MockLlmServer, OllamaThinking,
};

#[path = "http_provider/mixed_sse.rs"]
mod mixed_sse;

mod tool_duration_workflow {
    use super::*;
    use futures::future::BoxFuture;
    use serde_json::{json, Value};
    use std::sync::atomic::AtomicBool;
    use std::sync::RwLock;
    use ylva::{
        default_registry, ApprovalCheck, ApprovalVerdict, DecisionMaker, RuleOrigin, Sandbox,
        Store, Tool, ToolCall, ToolCallResult, ToolError, ToolRegistryConfig,
    };

    #[derive(schemars::JsonSchema)]
    struct TimeoutArguments {}

    struct TimeoutTool {
        started: Arc<AtomicBool>,
    }

    struct TimeoutCall {
        id: uuid::Uuid,
        arguments: Value,
        started: Arc<AtomicBool>,
    }

    impl Tool for TimeoutTool {
        fn name(&self) -> &str {
            "controlled_timeout"
        }
        fn description(&self) -> &str {
            "Wait until the outer timeout."
        }
        fn input_schema(&self) -> schemars::Schema {
            ylva::tool_schema_for::<TimeoutArguments>()
        }
        fn needs_approval(&self, _: &Value) -> ApprovalCheck {
            ApprovalCheck::new(
                ApprovalVerdict::AutoApproved,
                DecisionMaker::Tool,
                RuleOrigin::Programmatic,
            )
        }
        fn timeout_secs(&self) -> u64 {
            1
        }
        fn non_default_redacted_arguments(&self, _: &Value) -> Vec<(String, Value)> {
            vec![]
        }
        fn create_call(&self, id: uuid::Uuid, arguments: Value) -> Box<dyn ToolCall> {
            Box::new(TimeoutCall {
                id,
                arguments,
                started: Arc::clone(&self.started),
            })
        }
    }

    impl ToolCall for TimeoutCall {
        fn id(&self) -> uuid::Uuid {
            self.id
        }
        fn name(&self) -> &str {
            "controlled_timeout"
        }
        fn arguments(&self) -> &Value {
            &self.arguments
        }
        fn timeout_secs(&self) -> u64 {
            1
        }
        fn argument_order(&self, _: &str) -> usize {
            usize::MAX
        }
        fn non_default_redacted_arguments(&self) -> Vec<(String, Value)> {
            vec![]
        }
        fn run(
            self: Box<Self>,
            _cancel: CancellationToken,
        ) -> BoxFuture<'static, Result<Box<dyn ToolCallResult>, ToolError>> {
            Box::pin(async move {
                self.started.store(true, Ordering::SeqCst);
                std::future::pending().await
            })
        }
    }

    fn tool_envelope(request: &Value, id: uuid::Uuid) -> Value {
        let tool_message = request["messages"]
            .as_array()
            .expect("chat messages")
            .iter()
            .find(|message| message["role"] == "tool" && message["tool_call_id"] == id.to_string())
            .expect("tool outcome in later request");
        serde_json::from_str(tool_message["content"].as_str().expect("tool content"))
            .expect("JSON tool envelope")
    }

    async fn drive_turn(
        agent: &AgentLoop,
        updates: &mut mpsc::Receiver<UiUpdate>,
    ) -> Vec<UiUpdate> {
        tokio::time::timeout(Duration::from_secs(20), async {
            let mut observed = Vec::new();
            loop {
                let update = updates.recv().await.expect("agent update");
                match &update {
                    UiUpdate::ToolPending { id, .. } => {
                        agent
                            .send_command(AgentCommand::ApproveTool { id: *id })
                            .await;
                    }
                    UiUpdate::Error { message, .. } => panic!("agent error: {message}"),
                    _ => {}
                }
                let done = matches!(update, UiUpdate::StreamDone);
                observed.push(update);
                if done {
                    return observed;
                }
            }
        })
        .await
        .expect("agent turn deadline")
    }

    fn registry_for(directory: &std::path::Path) -> ToolRegistry {
        let sandbox = Arc::new(RwLock::new(Sandbox {
            sandbox_root: directory.to_path_buf(),
        }));
        default_registry(sandbox, ToolRegistryConfig::default()).expect("registry")
    }

    fn outcome(updates: &[UiUpdate]) -> (uuid::Uuid, Duration) {
        updates
            .iter()
            .find_map(|update| match update {
                UiUpdate::ToolDone {
                    id,
                    duration,
                    duration_available,
                    ..
                }
                | UiUpdate::ToolError {
                    id,
                    duration,
                    duration_available,
                    ..
                } => {
                    assert!(
                        *duration_available,
                        "executed tool duration must be available"
                    );
                    Some((*id, *duration))
                }
                _ => None,
            })
            .expect("tool outcome update")
    }

    fn assert_duration(envelope: &Value, duration: Duration) {
        assert_eq!(
            envelope["duration_ms"].as_u64(),
            Some(u64::try_from(duration.as_millis()).expect("test duration fits u64")),
            "wire duration must equal the UI measurement: {envelope}"
        );
    }

    async fn run_tool(name: &str, arguments: Value, registry: ToolRegistry) -> (Value, Duration) {
        let server = MockLlmServer::start_with_connection_frames(
            MockLlmConfig {
                end_after_frames: true,
                ..Default::default()
            },
            vec![
                vec![tool_call_frame(0, name, &arguments.to_string())],
                vec![content_frame("finished")],
            ],
        )
        .await
        .expect("mock server");
        let (mut agent, mut updates) = AgentLoop::new(
            Arc::new(EngineImpl::new(
                provider_for(&server),
                common::test_engine_config(),
            )),
            Arc::new(registry),
        );
        let handle = agent.run();
        agent
            .send_command(AgentCommand::Prompt("Run the tool".to_string()))
            .await;
        let observed = drive_turn(&agent, &mut updates).await;
        let (id, duration) = outcome(&observed);
        let requests = captured_chat_requests(&server);
        assert_eq!(requests.len(), 2, "one call and one continuation");
        let envelope = tool_envelope(&requests[1], id);
        drop(agent);
        handle.await.expect("agent task").expect("agent loop");
        server.abort();
        (envelope, duration)
    }

    #[tokio::test]
    async fn later_http_request_reports_bash_success_duration_and_metadata() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let (envelope, duration) = run_tool(
            "bash",
            json!({"command": "printf 'hello\\n'"}),
            registry_for(directory.path()),
        )
        .await;
        assert_eq!(envelope["ok"], true);
        assert_eq!(envelope["result"], "hello\n");
        assert_eq!(envelope["result_metadata"], json!({"output_bytes": 6}));
        assert!(envelope["result_metadata_schema"].is_object());
        assert_duration(&envelope, duration);
    }

    #[tokio::test]
    async fn later_http_request_reports_bash_nonzero_duration_and_output() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let (envelope, duration) = run_tool(
            "bash",
            json!({"command": "printf 'failure output\\n'; exit 7"}),
            registry_for(directory.path()),
        )
        .await;
        assert_eq!(envelope["ok"], false);
        let error = envelope["error"].as_str().expect("failure error");
        assert!(error.contains("command exited with code 7"), "{error}");
        assert!(error.contains("failure output"), "{error}");
        assert!(envelope.get("result_metadata").is_none());
        assert!(envelope.get("result_metadata_schema").is_none());
        assert_duration(&envelope, duration);
    }

    #[tokio::test]
    async fn later_http_request_reports_read_duration_and_original_metadata() {
        let directory = tempfile::Builder::new()
            .prefix("ylva-")
            .tempdir()
            .expect("temporary directory");
        let file = directory.path().join("example.txt");
        std::fs::write(&file, "alpha\nbeta").expect("fixture file");
        let (envelope, duration) = run_tool(
            "read",
            json!({"path": file}),
            registry_for(directory.path()),
        )
        .await;
        assert_eq!(envelope["ok"], true);
        assert_eq!(envelope["result"], "alpha\nbeta");
        assert_eq!(
            envelope["result_metadata"],
            json!({"read_bytes": 10, "read_lines": 2})
        );
        assert!(envelope["result_metadata_schema"].is_object());
        assert_duration(&envelope, duration);
    }

    #[tokio::test]
    async fn later_http_request_reports_outer_timeout_duration() {
        let started = Arc::new(AtomicBool::new(false));
        let mut registry = ToolRegistry::new();
        registry.register(Arc::new(TimeoutTool {
            started: Arc::clone(&started),
        }));
        let (envelope, duration) = run_tool("controlled_timeout", json!({}), registry).await;
        assert!(started.load(Ordering::SeqCst), "tool future was polled");
        assert_eq!(envelope["ok"], false);
        assert!(envelope["error"]
            .as_str()
            .expect("timeout error")
            .contains("Tool 'controlled_timeout' timed out after 1s"));
        assert!(envelope.get("result_metadata").is_none());
        assert!(
            duration >= Duration::from_millis(900),
            "timeout duration {duration:?}"
        );
        assert_duration(&envelope, duration);
    }

    #[tokio::test]
    async fn resumed_http_request_preserves_persisted_success_and_failure_durations() {
        let server = MockLlmServer::start_with_connection_frames(
            MockLlmConfig {
                end_after_frames: true,
                ..Default::default()
            },
            vec![
                vec![
                    tool_call_frame(
                        0,
                        "bash",
                        &json!({"command": "printf 'persisted success\\n'"}).to_string(),
                    ),
                    tool_call_frame(
                        1,
                        "bash",
                        &json!({"command": "printf 'persisted failure\\n'; exit 7"}).to_string(),
                    ),
                ],
                vec![content_frame("first turn complete")],
                vec![content_frame("resumed turn complete")],
            ],
        )
        .await
        .expect("mock server");
        let directory = tempfile::tempdir().expect("temporary directory");
        let chats = directory.path().join("chats");
        let session_id = uuid::Uuid::new_v4();
        let store = Store::create(
            &chats,
            directory.path(),
            session_id,
            "test",
            "mock-model",
            None,
        )
        .expect("create session");
        let registry = Arc::new(registry_for(directory.path()));
        let engine = Arc::new(EngineImpl::new(
            provider_for(&server),
            common::test_engine_config(),
        ));
        let (mut agent, mut updates) = AgentLoop::new(engine.clone(), registry.clone());
        agent = agent.with_store(store.clone());
        let handle = agent.run();
        agent
            .send_command(AgentCommand::Prompt("Run both tools".to_string()))
            .await;
        let observed = drive_turn(&agent, &mut updates).await;
        let outcomes = observed
            .iter()
            .filter_map(|update| match update {
                UiUpdate::ToolDone {
                    id,
                    name,
                    duration,
                    duration_available,
                    ..
                } if name == "bash" => {
                    assert!(*duration_available);
                    Some((*id, *duration, true))
                }
                UiUpdate::ToolError {
                    id,
                    duration,
                    duration_available,
                    ..
                } => {
                    assert!(*duration_available);
                    Some((*id, *duration, false))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(outcomes.len(), 2);
        assert!(outcomes[0].2);
        assert!(!outcomes[1].2);
        let requests = captured_chat_requests(&server);
        assert_eq!(requests.len(), 2);
        let live_envelopes = outcomes
            .iter()
            .map(|(id, _, _)| tool_envelope(&requests[1], *id))
            .collect::<Vec<_>>();
        assert_eq!(live_envelopes[0]["ok"], true);
        assert_eq!(live_envelopes[0]["result"], "persisted success\n");
        assert_eq!(
            live_envelopes[0]["result_metadata"],
            json!({"output_bytes": 18})
        );
        assert_eq!(live_envelopes[1]["ok"], false);
        assert!(live_envelopes[1]["error"]
            .as_str()
            .expect("error")
            .contains("persisted failure"));
        store.flush().await;
        drop(agent);
        let context = handle.await.expect("agent task").expect("agent loop");
        drop(context);
        drop(store);
        // Store's writer drops its file lock asynchronously after all handles close.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let resumed_store =
            Store::resume(&chats, directory.path(), session_id).expect("resume session");
        let (mut resumed_agent, mut resumed_updates) = AgentLoop::new(engine, registry);
        resumed_agent = resumed_agent.with_store(resumed_store);
        let resumed_handle = resumed_agent.run();
        resumed_agent
            .send_command(AgentCommand::Prompt(
                "Continue the conversation".to_string(),
            ))
            .await;
        drive_turn(&resumed_agent, &mut resumed_updates).await;
        let requests = captured_chat_requests(&server);
        assert_eq!(requests.len(), 3);
        for (index, (id, duration, _)) in outcomes.iter().enumerate() {
            let replayed_envelope = tool_envelope(&requests[2], *id);
            assert_eq!(
                replayed_envelope, live_envelopes[index],
                "replay must preserve the complete envelope"
            );
            assert_duration(&replayed_envelope, *duration);
        }
        drop(resumed_agent);
        resumed_handle
            .await
            .expect("resumed agent task")
            .expect("resumed agent loop");
        server.abort();
    }
}

/// A provider (`Provider` trait object) pointed at a running [`MockLlmServer`]
/// with a fixed model. Trait-typed so consumers are decoupled from the concrete
/// HTTP provider. Use [`openai_compatible_provider_for`] when calling `.chat()` directly —
/// rust-analyzer's inference across the `dyn Provider` boundary is unreliable.
fn provider_for(server: &MockLlmServer) -> Arc<dyn Provider> {
    Arc::new(OpenAiCompatibleProvider::new(
        "test".to_string(),
        server.base_url(),
        "mock-model".into(),
        None,
    ))
}

/// The concrete HTTP provider pointed at a running [`MockLlmServer`]. Used by
/// the tests that call `.chat()` directly, so the IDE can infer the stream type
/// without crossing the `dyn Provider` trait-object boundary.
fn openai_compatible_provider_for(server: &MockLlmServer) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        "test".to_string(),
        server.base_url(),
        "mock-model".into(),
        None,
    )
}

/// Consume a provider receiver until `Done`, returning the streamed text chunks
/// in order. Panics if the stream errors or ends early.
async fn drain_text_until_done(rx: &mut mpsc::Receiver<StreamEvent>) -> Vec<String> {
    let mut texts = Vec::new();
    loop {
        match rx.recv().await {
            Some(StreamEvent::Text(text)) => texts.push(text),
            Some(StreamEvent::Done) => return texts,
            Some(other) => panic!("unexpected stream event while draining: {other:?}"),
            None => panic!("provider stream ended without [DONE]"),
        }
    }
}

#[tokio::test]
async fn list_models_reads_the_providers_model_endpoint() {
    let config = MockLlmConfig {
        models: vec!["small-model".to_string(), "large-model".to_string()],
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    let models = provider
        .list_models()
        .await
        .expect("the mock answers GET /models with a 200");

    assert_eq!(
        models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        vec!["small-model", "large-model"]
    );
}

#[tokio::test]
async fn openrouter_provider_lists_models_from_openai_catalog() {
    let config = MockLlmConfig {
        models: vec!["openai/gpt-oss-120b".to_string()],
        model_path: Some("/api/v1/models".to_string()),
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = OpenRouterProvider::new(
        "openrouter".to_string(),
        server.base_url(),
        "openai/gpt-oss-120b".to_string(),
        Some("test-key".to_string()),
    );
    let models = provider
        .list_models()
        .await
        .expect("OpenRouter should answer its OpenAI-compatible model endpoint");

    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "openai/gpt-oss-120b");
}

#[tokio::test]
async fn openrouter_catalog_preserves_image_and_file_capabilities() {
    let config = MockLlmConfig {
        models: vec!["provider/multimodal".to_string()],
        model_path: Some("/api/v1/models".to_string()),
        model_input_modalities: Some(vec![
            "text".to_string(),
            "image".to_string(),
            "file".to_string(),
        ]),
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = OpenRouterProvider::new(
        "openrouter".to_string(),
        server.base_url(),
        "provider/multimodal".to_string(),
        Some("test-key".to_string()),
    );

    let models = provider.list_models().await.expect("catalog response");
    assert_eq!(
        models[0].input_modalities,
        Some(vec![InputModality::Image, InputModality::File])
    );
}

#[tokio::test]
async fn ollama_provider_lists_native_models_and_loads_details() {
    let config = MockLlmConfig {
        models: vec!["gemma4:latest".to_string(), "qwen3:8b".to_string()],
        ollama_context_length: Some(131_072),
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = OllamaProvider::new(
        "ollama-local".to_string(),
        server.base_url(),
        "gemma4:latest".to_string(),
        None,
    );
    let models = provider
        .list_models()
        .await
        .expect("Ollama should answer its native model endpoints");

    assert_eq!(
        models
            .iter()
            .map(|model| (model.id.as_str(), model.context_length))
            .collect::<Vec<_>>(),
        vec![
            ("gemma4:latest", Some(131_072)),
            ("qwen3:8b", Some(131_072)),
        ]
    );
}

#[tokio::test]
async fn ollama_catalog_limits_parallel_model_detail_requests() {
    let models = (0..24)
        .map(|index| format!("model-{index}"))
        .collect::<Vec<_>>();
    let server = MockLlmServer::start_ollama_catalog(models.clone(), Duration::from_millis(30))
        .await
        .expect("bind catalog server");
    let provider = OllamaProvider::new(
        format!("catalog-cap-test-{}", uuid::Uuid::new_v4()),
        server.base_url(),
        "model-0".to_string(),
        None,
    );

    let listed_models = provider.list_models().await.expect("catalog response");

    assert_eq!(listed_models.len(), models.len());
    assert!(
        server.maximum_show_requests() <= ylva::llm::MAX_CONCURRENT_PROVIDER_REQUESTS,
        "observed {} parallel metadata requests, above configured cap {}",
        server.maximum_show_requests(),
        ylva::llm::MAX_CONCURRENT_PROVIDER_REQUESTS,
    );
}

#[tokio::test]
async fn ollama_details_map_vision_to_image_without_file_support() {
    let config = MockLlmConfig {
        models: vec!["gemma4:vision".to_string()],
        ollama_context_length: Some(131_072),
        ollama_capabilities: Some(vec!["completion".to_string(), "vision".to_string()]),
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = OllamaProvider::new(
        "ollama-local".to_string(),
        server.base_url(),
        "gemma4:vision".to_string(),
        None,
    );

    let models = provider.list_models().await.expect("catalog response");
    assert_eq!(models[0].input_modalities, Some(vec![InputModality::Image]));
    assert!(!models[0]
        .input_modalities
        .as_ref()
        .expect("known capabilities")
        .contains(&InputModality::File));
}

/// A fixture exercising Ollama's `/api/show` `thinking` metadata: the
/// `thinking` capability advertised on `/api/tags` first yields `Some([])`,
/// which the show response must upgrade to the selectable levels plus the
/// advertised default.
#[tokio::test]
async fn ollama_show_thinking_levels_upgrade_the_capability_derived_catalog() {
    let config = MockLlmConfig {
        models: vec!["qwen3:8b".to_string()],
        ollama_capabilities: Some(vec!["completion".to_string(), "thinking".to_string()]),
        ollama_thinking: Some(OllamaThinking {
            values: vec![
                serde_json::json!(false),
                serde_json::json!("medium"),
                serde_json::json!("xhigh"),
            ],
            default: serde_json::json!("medium"),
        }),
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = OllamaProvider::new(
        "ollama-local".to_string(),
        server.base_url(),
        "qwen3:8b".to_string(),
        None,
    );

    let models = provider.list_models().await.expect("catalog response");

    assert_eq!(
        models[0].reasoning_efforts,
        Some(vec![
            "none".to_string(),
            "medium".to_string(),
            "xhigh".to_string(),
        ]),
        "the capability-derived Some([]) must be upgraded by thinking.values"
    );
    assert_eq!(models[0].reasoning_default, Some("medium".to_string()));
}

/// The configured reasoning effort reaches the wire: Ollama's
/// OpenAI-compatible chat endpoint receives the top-level
/// `reasoning_effort` field, and the value survives the engine's pre-chat
/// catalog validation because the mock advertises it as a level.
#[tokio::test]
async fn ollama_chat_request_carries_the_runtime_reasoning_effort() {
    let config = MockLlmConfig {
        models: vec!["qwen3:8b".to_string()],
        ollama_capabilities: Some(vec!["completion".to_string(), "thinking".to_string()]),
        ollama_thinking: Some(OllamaThinking {
            values: vec![
                serde_json::json!("low"),
                serde_json::json!("medium"),
                serde_json::json!("high"),
            ],
            default: serde_json::json!("low"),
        }),
        frames: vec![content_frame("ok")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = Arc::new(OllamaProvider::new(
        "ollama".to_string(),
        server.base_url(),
        "qwen3:8b".to_string(),
        None,
    ));
    let engine = EngineImpl::new(
        provider,
        EngineConfig {
            provider_connection: "ollama".to_string(),
            model: "qwen3:8b".to_string(),
            max_output_tokens: None,
            temperature: None,
            context_length: None,
            api_base_url: Some(server.base_url()),
            api_key: None,
            reasoning: Some("medium".to_string()),

            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    );

    let mut receiver = engine
        .chat(Vec::new(), Vec::new(), CancellationToken::new())
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;

    let request = server
        .request_bodies()
        .into_iter()
        .filter_map(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .find(|value| value.get("messages").is_some())
        .expect("captured chat request");
    assert_eq!(
        request["reasoning_effort"], "medium",
        "the top-level reasoning_effort field must be serialized: {request}"
    );
}

fn image_tool_message(encoded: &str) -> Message {
    Message::ToolResult {
        value: ToolResult {
            id: uuid::Uuid::new_v4(),
            name: "read".to_string(),
            result: encoded.to_string(),
            attachments: vec![ToolAttachment::Image {
                media_type: "image/png".to_string(),
            }],
            result_section_id: None,
            result_metadata: Some(serde_json::json!({
                "read_bytes": 8,
                "encoding": "base64",
                "media_type": "image/png",
            })),
            result_metadata_schema: None,
            summary: vec![],
            content_sections: vec![],
            duration: Duration::ZERO,
            duration_measured: false,
        },
    }
}

#[tokio::test]
async fn openrouter_request_projects_selected_image_capability_once() {
    let config = MockLlmConfig {
        models: vec!["provider/vision".to_string()],
        model_path: Some("/api/v1/models".to_string()),
        model_input_modalities: Some(vec!["image".to_string()]),
        frames: vec![content_frame("ok")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = Arc::new(OpenRouterProvider::new(
        "openrouter".to_string(),
        server.base_url(),
        "provider/vision".to_string(),
        Some("test-key".to_string()),
    ));
    let engine = EngineImpl::new(
        provider,
        EngineConfig {
            provider_connection: "openrouter".to_string(),
            model: "provider/vision".to_string(),
            max_output_tokens: None,
            temperature: None,
            context_length: None,
            api_base_url: Some(server.base_url()),
            api_key: Some("test-key".to_string()),
            reasoning: None,

            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    );
    let models = engine.list_models().await.expect("model catalog");
    engine
        .switch_model_option(&ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: "openrouter".to_string(),
            model: models[0].clone(),
            reasoning_effort: None,
        })
        .expect("select capable model");
    let encoded = "OPENROUTER_IMAGE_SENTINEL";
    let mut receiver = engine
        .chat(
            vec![image_tool_message(encoded)],
            vec![],
            CancellationToken::new(),
        )
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;

    let request = server
        .request_bodies()
        .into_iter()
        .find_map(|body| {
            let value: serde_json::Value = serde_json::from_str(&body).ok()?;
            if value.get("messages").is_some() {
                Some(value)
            } else {
                None
            }
        })
        .expect("captured chat request");
    assert_eq!(request["messages"].as_array().expect("messages").len(), 2);
    assert_eq!(request["messages"][0]["role"], "tool");
    assert_eq!(request["messages"][1]["role"], "user");
    assert_eq!(request["messages"][1]["content"][1]["type"], "image_url");
    assert_eq!(request.to_string().matches(encoded).count(), 1);
}

#[tokio::test]
async fn ollama_vision_request_uses_compatibility_image_shape_and_pdf_fallback() {
    let config = MockLlmConfig {
        models: vec!["vision-model".to_string()],
        ollama_capabilities: Some(vec!["completion".to_string(), "vision".to_string()]),
        frames: vec![content_frame("ok")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = Arc::new(OllamaProvider::new(
        "ollama".to_string(),
        server.base_url(),
        "vision-model".to_string(),
        None,
    ));
    let engine = EngineImpl::new(
        provider,
        EngineConfig {
            provider_connection: "ollama".to_string(),
            model: "vision-model".to_string(),
            max_output_tokens: None,
            temperature: None,
            context_length: None,
            api_base_url: Some(server.base_url()),
            api_key: None,
            reasoning: None,

            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    );
    let models = engine.list_models().await.expect("model catalog");
    engine
        .switch_model_option(&ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: "ollama".to_string(),
            model: models[0].clone(),
            reasoning_effort: None,
        })
        .expect("select vision model");

    let encoded = "OLLAMA_IMAGE_SENTINEL";
    let mut receiver = engine
        .chat(
            vec![image_tool_message(encoded)],
            vec![],
            CancellationToken::new(),
        )
        .await
        .expect("image chat request");
    let _ = drain_text_until_done(&mut receiver).await;

    let image_request = server
        .request_bodies()
        .into_iter()
        .filter_map(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .find(|value| value.get("messages").is_some())
        .expect("captured image chat request");
    assert!(image_request["messages"][1]["content"][1]["image_url"].is_string());
    assert_eq!(image_request.to_string().matches(encoded).count(), 1);

    let pdf = Message::ToolResult {
        value: ToolResult {
            id: uuid::Uuid::new_v4(),
            name: "read".to_string(),
            result: "OLLAMA_PDF_SENTINEL".to_string(),
            attachments: vec![ToolAttachment::File {
                media_type: "application/pdf".to_string(),
                filename: "report.pdf".to_string(),
            }],
            result_section_id: None,
            result_metadata: Some(serde_json::json!({"encoding": "base64"})),
            result_metadata_schema: None,
            summary: vec![],
            content_sections: vec![],
            duration: Duration::ZERO,
            duration_measured: false,
        },
    };
    let mut receiver = engine
        .chat(vec![pdf], vec![], CancellationToken::new())
        .await
        .expect("pdf fallback request");
    let _ = drain_text_until_done(&mut receiver).await;
    let pdf_request = server
        .request_bodies()
        .into_iter()
        .filter_map(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .rfind(|value| value.get("messages").is_some())
        .expect("captured pdf chat request");
    assert_eq!(
        pdf_request["messages"].as_array().expect("messages").len(),
        1
    );
    assert!(pdf_request["messages"][0]["content"]
        .as_str()
        .expect("tool envelope")
        .contains("OLLAMA_PDF_SENTINEL"));
    assert!(pdf_request.to_string().contains("OLLAMA_PDF_SENTINEL"));
    assert!(!pdf_request.to_string().contains("image_url"));
}

#[tokio::test]
async fn generic_openai_compatible_provider_keeps_unknown_capability_as_text() {
    let config = MockLlmConfig {
        frames: vec![content_frame("ok")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = openai_compatible_provider_for(&server);
    let encoded = "GENERIC_UNKNOWN_SENTINEL";
    let mut receiver = provider
        .chat(
            vec![image_tool_message(encoded)],
            vec![],
            CancellationToken::new(),
        )
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;
    let request = server
        .request_bodies()
        .into_iter()
        .find_map(|body| {
            let value: serde_json::Value = serde_json::from_str(&body).ok()?;
            if value.get("messages").is_some() {
                Some(value)
            } else {
                None
            }
        })
        .expect("captured chat request");
    assert_eq!(request["messages"].as_array().expect("messages").len(), 1);
    assert!(request["messages"][0]["content"]
        .as_str()
        .expect("tool envelope")
        .contains(encoded));
    assert!(!request.to_string().contains("image_url"));
}

#[tokio::test]
async fn generic_openai_compatible_catalog_can_opt_into_image_projection() {
    let config = MockLlmConfig {
        models: vec!["generic/vision".to_string()],
        model_input_modalities: Some(vec!["image".to_string()]),
        frames: vec![content_frame("ok")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = Arc::new(OpenAiCompatibleProvider::new(
        "generic".to_string(),
        server.base_url(),
        "generic/vision".to_string(),
        None,
    ));
    let engine = EngineImpl::new(
        provider,
        EngineConfig {
            provider_connection: "generic".to_string(),
            model: "generic/vision".to_string(),
            max_output_tokens: None,
            temperature: None,
            context_length: None,
            api_base_url: Some(server.base_url()),
            api_key: None,
            reasoning: None,

            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    );
    let models = engine.list_models().await.expect("model catalog");
    engine
        .switch_model_option(&ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: "generic".to_string(),
            model: models[0].clone(),
            reasoning_effort: None,
        })
        .expect("select advertised image model");
    let encoded = "GENERIC_KNOWN_SENTINEL";
    let mut receiver = engine
        .chat(
            vec![image_tool_message(encoded)],
            vec![],
            CancellationToken::new(),
        )
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;
    let request = server
        .request_bodies()
        .into_iter()
        .find_map(|body| {
            let value: serde_json::Value = serde_json::from_str(&body).ok()?;
            if value.get("messages").is_some() {
                Some(value)
            } else {
                None
            }
        })
        .expect("captured chat request");
    assert_eq!(request["messages"][1]["content"][1]["type"], "image_url");
    assert!(request["messages"][1]["content"][1]["image_url"]["url"].is_string());
    assert_eq!(request.to_string().matches(encoded).count(), 1);
}

#[tokio::test]
async fn named_ollama_connection_uses_native_model_discovery() {
    let config = MockLlmConfig {
        models: vec!["gemma4:latest".to_string()],
        ollama_context_length: Some(32_768),
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider_config = ProviderConnectionConfig {
        provider: ylva::config::ProviderKind::Ollama,
        api_base_url: Some(server.base_url()),
        api_key: None,
        favorite_models: Vec::new(),
        allowed_models: None,
    };
    let engine_config = EngineConfig {
        provider_connection: "ollama-local".to_string(),
        model: "gemma4:latest".to_string(),
        max_output_tokens: None,
        temperature: None,
        context_length: None,
        api_base_url: None,
        api_key: None,
        reasoning: None,

        compact_target_ratio: 0.5,
        soft_compaction_threshold: 0.7,
        hard_compaction_threshold: 0.9,
    };
    let provider = ProviderRegistry::provider_from_provider_config(
        "ollama-local",
        &provider_config,
        &engine_config,
    )
    .expect("named Ollama connection should build");

    let models = provider
        .list_models()
        .await
        .expect("the registry should select native Ollama discovery");

    assert_eq!(models[0].id, "gemma4:latest");
    assert_eq!(models[0].context_length, Some(32_768));
}

#[tokio::test]
async fn outbound_requests_carry_the_ylva_user_agent() {
    let config = MockLlmConfig {
        models: vec!["small-model".to_string()],
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    provider
        .list_models()
        .await
        .expect("the mock answers GET /models with a 200");

    let expected_user_agent = format!("ylva/{}", ylva::BUILD_INFO.version);
    let request_headers = server.request_headers();
    let user_agent = request_headers
        .iter()
        .flatten()
        .find(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        .map(|(_, value)| value.as_str())
        .expect("the outbound request must carry a User-Agent header");
    assert_eq!(user_agent, expected_user_agent);
}

#[tokio::test]
async fn list_models_reports_a_non_success_status_as_an_error() {
    let config = MockLlmConfig {
        statuses: vec![500, 500, 500, 500],
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    let error = provider
        .list_models()
        .await
        .expect_err("a 500 must not be reported as an empty model list");

    assert!(
        error.to_string().contains("500"),
        "the status should surface in the error: {error}"
    );
}

#[tokio::test]
async fn set_model_changes_the_model_sent_on_the_next_request() {
    let config = MockLlmConfig {
        frames: vec![content_frame("ok")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    provider
        .set_model("switched-model")
        .expect("the OpenAI-compatible provider supports switching");

    let mut rx = provider
        .chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("chat should still succeed after the switch");
    let texts = drain_text_until_done(&mut rx).await;
    assert_eq!(texts, vec!["ok"]);
}

#[tokio::test]
async fn switching_model_during_stream_keeps_in_flight_request_on_original_model() {
    let config = MockLlmConfig {
        frames: vec![content_frame("first response")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = Arc::new(OpenAiCompatibleProvider::new(
        "test".to_string(),
        server.base_url(),
        "initial-model".to_string(),
        None,
    ));
    let engine = EngineImpl::new(
        provider,
        EngineConfig {
            provider_connection: "test".to_string(),
            model: "initial-model".to_string(),
            max_output_tokens: None,
            temperature: None,
            context_length: None,
            api_base_url: Some(server.base_url()),
            api_key: None,
            reasoning: None,

            compact_target_ratio: 0.5,
            soft_compaction_threshold: 0.7,
            hard_compaction_threshold: 0.9,
        },
    );

    let mut first_stream = engine
        .chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("first chat request should start");
    engine
        .switch_model("switched-model")
        .expect("the engine supports model switching");
    let first_texts = drain_text_until_done(&mut first_stream).await;

    let mut second_stream = engine
        .chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("second chat request should start");
    let second_texts = drain_text_until_done(&mut second_stream).await;

    let request_models = server
        .request_bodies()
        .into_iter()
        .map(|body| {
            serde_json::from_str::<serde_json::Value>(&body).expect("mock request body is JSON")
                ["model"]
                .as_str()
                .expect("chat request includes a model")
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(first_texts, vec!["first response"]);
    assert_eq!(second_texts, vec!["first response"]);
    assert_eq!(
        request_models,
        vec!["initial-model".to_string(), "switched-model".to_string()]
    );
}

#[tokio::test]
async fn text_streaming_emits_chunks_in_order_then_done() {
    let config = MockLlmConfig {
        frames: vec![
            content_frame("Hello"),
            content_frame(" "),
            content_frame("there"),
        ],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    let mut rx = provider
        .chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap_or_else(|error| {
            panic!("provider chat should succeed against a 200 mock: {error:#?}")
        });

    let texts = drain_text_until_done(&mut rx).await;
    assert_eq!(texts, vec!["Hello", " ", "there"]);
    assert_eq!(
        server.cumulative_connections(),
        1,
        "a 200 stream must need only one connection"
    );
    server.abort();
}

#[tokio::test]
async fn cancel_mid_stream_yields_cancelled_and_releases_connection() {
    // Default config streams forever with generated frames (no [DONE]).
    let server = MockLlmServer::start(MockLlmConfig::default())
        .await
        .expect("bind failed");
    let live = server.live_counter();

    let provider = openai_compatible_provider_for(&server);
    let cancel = tokio_util::sync::CancellationToken::new();
    let mut rx = provider
        .chat(Vec::new(), Vec::new(), cancel.clone())
        .await
        .expect("provider chat should succeed");

    // Receive a couple of live tokens so the socket is genuinely established.
    let texts = drain_text_count(&mut rx, 3).await;
    assert_eq!(texts.len(), 3);
    assert!(server.live_connections() > 0);

    cancel.cancel();
    let cancelled = tokio::time::timeout(Duration::from_secs(5), async { rx.recv().await })
        .await
        .expect("cancel must promptly yield a terminal event");
    assert!(matches!(cancelled, Some(StreamEvent::Cancelled)));

    // The dropped request future must close the underlying TCP socket: the
    // mock server's live-connection counter returns to zero (Spike 2 pattern).
    for _ in 0..200 {
        if live.load(Ordering::SeqCst) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        live.load(Ordering::SeqCst),
        0,
        "server must observe the client disconnect via cooperative cancel"
    );
    server.abort();
}

#[tokio::test]
async fn retry_after_500_then_succeeds() {
    let config = MockLlmConfig {
        statuses: vec![500],
        frames: vec![content_frame("recovered")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    let mut rx = provider
        .chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("chat should eventually succeed after a retry");

    let texts = tokio::time::timeout(Duration::from_secs(20), drain_text_until_done(&mut rx))
        .await
        .expect("retry + stream must complete within timeout");
    assert_eq!(texts, vec!["recovered"]);
    assert!(
        server.cumulative_connections() >= 2,
        "a 500 then success must open at least two connections"
    );
    server.abort();
}

#[tokio::test]
async fn persistent_500_yields_pre_stream_error() {
    let config = MockLlmConfig {
        statuses: vec![500; 5],
        fallback_status: 500,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    let result = tokio::time::timeout(
        Duration::from_secs(40),
        provider.chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        ),
    )
    .await
    .expect("retries must finish within timeout");

    let message = result
        .expect_err("persistent 500 must exhaust retries and return an error")
        .to_string();
    assert!(
        message.contains("mock 500"),
        "the error should surface the backend's response body: {message}"
    );
    server.abort();
}

#[tokio::test]
async fn non_retryable_status_reports_error_with_backend_body() {
    let config = MockLlmConfig {
        statuses: vec![404],
        frames: vec![content_frame("must not be reached")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");

    let provider = openai_compatible_provider_for(&server);
    let message = provider
        .chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect_err("a 4xx is a terminal pre-stream failure")
        .to_string();
    assert!(
        message.contains("HTTP 404"),
        "error should name the status code: {message}"
    );
    assert!(
        message.contains("Not Found"),
        "error should include the backend's explanation body: {message}"
    );
    assert_eq!(
        server.cumulative_connections(),
        1,
        "a 4xx must never be retried"
    );
    server.abort();
}

#[tokio::test]
async fn agent_loop_round_trip_commits_streamed_text() {
    let config = MockLlmConfig {
        frames: vec![content_frame("The "), content_frame("answer.")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = provider_for(&server);

    let (mut agent, mut ui_rx) = AgentLoop::new(
        Arc::new(EngineImpl::new(provider, common::test_engine_config())),
        Arc::new(ToolRegistry::new()),
    );
    agent
        .send_command(AgentCommand::Prompt("question".into()))
        .await;
    let handle = agent.run();

    collect_until(&mut ui_rx, |update| matches!(update, UiUpdate::StreamDone)).await;

    drop(agent);
    let context = handle
        .await
        .expect("agent loop task panicked")
        .expect("agent loop returned an error");

    assert_eq!(
        context.messages(),
        &[
            Message::System {
                content: DEFAULT_SOUL.to_string(),
            },
            Message::System {
                content: TOOL_PROTOCOL_SYSTEM_PROMPT.to_string(),
            },
            Message::User {
                content: "question".to_string(),
                kind: UserMessageKind::Explicit,
            },
            Message::Assistant {
                content: "The answer.".to_string(),
                status: AssistantStatus::Complete,
                tool_calls: Vec::new(),
            },
        ]
    );
    server.abort();
}

/// The real `OpenAiCompatibleProvider` surfaces a `delta.tool_calls` SSE frame as a raw
/// `StreamEvent::Delta` (assembly stays in the agent; this proves the
/// provider-level tool-call path over real HTTP/SSE, complementing the
/// `parse_sse_payload` unit tests). The full ReAct+tool loop on the live
/// provider is the `main.rs` demo path.
#[tokio::test]
async fn real_provider_surfaces_tool_call_delta_over_http() {
    let config = MockLlmConfig {
        frames: vec![tool_call_frame(0, "read", "{\"path\":\"a.txt\"}")],
        end_after_frames: true,
        ..Default::default()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = openai_compatible_provider_for(&server);
    let mut rx = provider
        .chat(
            Vec::new(),
            Vec::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("chat should succeed");
    match rx.recv().await {
        Some(StreamEvent::Delta(delta)) => {
            assert_eq!(delta.tool_call_index, 0);
            assert_eq!(delta.function_name.as_deref(), Some("read"));
            assert_eq!(
                delta.arguments_fragment.as_deref(),
                Some("{\"path\":\"a.txt\"}")
            );
        }
        other => panic!("expected Delta, got {other:?}"),
    }
    assert!(matches!(rx.recv().await, Some(StreamEvent::Done)));
    server.abort();
}

#[tokio::test]
async fn agent_loop_rejects_model_response_with_too_many_tool_calls() {
    use ylva::MAX_TOOL_CALLS_PER_RESPONSE;
    assert_eq!(MAX_TOOL_CALLS_PER_RESPONSE, 12);
    let frames = (0..=MAX_TOOL_CALLS_PER_RESPONSE)
        .map(|index| tool_call_frame(index, "read", "{}"))
        .collect();
    let server = MockLlmServer::start_with_connection_frames(
        MockLlmConfig {
            end_after_frames: true,
            ..Default::default()
        },
        vec![
            frames,
            vec![content_frame("Recovered after the rejected batch.")],
        ],
    )
    .await
    .expect("bind failed");
    let provider = provider_for(&server);
    let (mut agent, mut ui_rx) = AgentLoop::new(
        Arc::new(EngineImpl::new(provider, common::test_engine_config())),
        Arc::new(ToolRegistry::new()),
    );
    agent
        .send_command(AgentCommand::Prompt("call some tools".into()))
        .await;
    let handle = agent.run();

    let updates = collect_until(&mut ui_rx, |update| matches!(update, UiUpdate::StreamDone)).await;

    let chat_requests = server
        .request_bodies()
        .into_iter()
        .filter_map(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .filter(|body| body.get("messages").is_some())
        .collect::<Vec<_>>();
    assert_eq!(
        chat_requests.len(),
        2,
        "the rejected response is retried once"
    );
    assert!(chat_requests[1]["messages"]
        .to_string()
        .contains("exceeded the limit of 12 tool calls. None of those calls were executed"));
    assert!(updates.iter().any(|update| matches!(
        update,
        UiUpdate::AppendText(text) if text == "Recovered after the rejected batch."
    )));
    assert!(
        !updates
            .iter()
            .any(|update| matches!(update, UiUpdate::ToolStart { .. })),
        "no tool may execute from an incomplete, over-limit response"
    );

    drop(agent);
    handle
        .await
        .expect("agent loop task panicked")
        .expect("agent loop returned an error");
    server.abort();
}

#[tokio::test]
async fn agent_loop_surfaces_provider_sse_error_to_the_conversation() {
    let provider_error = serde_json::json!({
        "error": {
            "code": 502,
            "message": "Upstream provider unavailable",
            "metadata": { "error_type": "provider_unavailable" }
        }
    });
    let server = MockLlmServer::start_with_connection_frames(
        MockLlmConfig {
            end_after_frames: true,
            ..Default::default()
        },
        vec![vec![format!("data: {provider_error}\n\n")]],
    )
    .await
    .expect("bind error-frame provider server");
    let (mut agent, mut ui_receiver) = AgentLoop::new(
        Arc::new(EngineImpl::new(
            provider_for(&server),
            common::test_engine_config(),
        )),
        Arc::new(ToolRegistry::new()),
    );
    let handle = agent.run();
    agent
        .send_command(AgentCommand::Prompt("start work".to_string()))
        .await;

    let error_message = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(UiUpdate::Error {
                message,
                run_id: None,
            }) = ui_receiver.recv().await
            {
                break message;
            }
        }
    })
    .await
    .expect("provider failure is surfaced to the UI");
    assert_eq!(
        error_message,
        "provider returned HTTP 502: Upstream provider unavailable (provider_unavailable)"
    );

    drop(agent);
    handle
        .await
        .expect("agent loop task panicked")
        .expect("agent loop stopped cleanly");
    server.abort();
}

async fn drain_text_count(rx: &mut mpsc::Receiver<StreamEvent>, count: usize) -> Vec<String> {
    let mut texts = Vec::new();
    loop {
        match rx.recv().await {
            Some(StreamEvent::Text(text)) => {
                texts.push(text);
                if texts.len() >= count {
                    return texts;
                }
            }
            Some(other) => panic!("unexpected stream event while counting: {other:?}"),
            None => panic!("provider stream ended before {count} texts"),
        }
    }
}

/// Verifies that cancellation closes the underlying TCP socket, confirmed with
/// the OS socket table (`lsof`/`netstat`) rather than only the mock server's
/// live-connection counter. Opt in only on hosts with supported socket tools.
#[tokio::test]
#[ignore = "requires platform-specific lsof/netstat socket-table output"]
async fn cancel_closes_socket_verified_via_os_tools() {
    let server = MockLlmServer::start(MockLlmConfig::default())
        .await
        .expect("bind failed");
    let port = server.addr.port();

    let provider = openai_compatible_provider_for(&server);
    let cancel = tokio_util::sync::CancellationToken::new();
    let mut rx = provider
        .chat(Vec::new(), Vec::new(), cancel.clone())
        .await
        .expect("provider chat should succeed");

    let _ = drain_text_count(&mut rx, 2).await;
    cancel.cancel();
    let _ = rx.recv().await; // StreamEvent::Cancelled

    // Poll the OS socket table until no live (ESTABLISHED/CLOSE_WAIT) entry
    // remains for the server's port, i.e. the socket closed promptly.
    let mut socket_lines = lingering_socket_lines(port);
    for _ in 0..100 {
        if socket_lines.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        socket_lines = lingering_socket_lines(port);
    }
    assert!(
        socket_lines.is_empty(),
        "socket must close promptly on cancel; lingering: {socket_lines:?}"
    );
    server.abort();
}

/// Inspect the OS socket table for live (ESTABLISHED / CLOSE_WAIT) entries on
/// `port`, via `lsof` then `netstat`. Absent tools simply report nothing.
fn lingering_socket_lines(port: u16) -> Vec<String> {
    let mut findings = Vec::new();
    if let Ok(output) = std::process::Command::new("lsof")
        .args(["-i", &format!(":{port}")])
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if is_lingering_line(line) {
                findings.push(format!("lsof: {line}"));
            }
        }
    }
    if let Ok(output) = std::process::Command::new("netstat").args(["-an"]).output() {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if line.contains(&format!(":{port}")) && is_lingering_line(line) {
                findings.push(format!("netstat: {line}"));
            }
        }
    }
    findings
}

fn is_lingering_line(line: &str) -> bool {
    line.contains("ESTABLISHED") || line.contains("CLOSE_WAIT")
}

/// Header names OpenRouter sends for app attribution. Deliberate copies of the
/// private constants in `src/llm/openrouter_provider.rs`, kept independent so a
/// careless rename there fails these tests instead of silently passing.
const OPENROUTER_ATTRIBUTION_HEADER_NAMES: [&str; 3] = [
    "http-referer",
    "x-openrouter-title",
    "x-openrouter-categories",
];

/// Header name EdenAI uses for its usage tag. Deliberate copy of
/// `USAGE_TAGS_HEADER` in `src/llm/edenai_provider.rs`, kept independent so a
/// careless rename there fails these tests instead of silently passing.
const EDENAI_TAGS_HEADER_NAME: &str = "x-edenai-tags";

fn finite_chat_config() -> MockLlmConfig {
    MockLlmConfig {
        frames: vec![content_frame("ok")],
        end_after_frames: true,
        ..Default::default()
    }
}

fn captured_header_value(server: &MockLlmServer, header_name: &str) -> Vec<Option<String>> {
    server
        .request_headers()
        .iter()
        .map(|request| {
            request
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(header_name))
                .map(|(_, value)| value.clone())
        })
        .collect()
}

/// Asserts that a provider without app attribution (e.g. Ollama) sent none of
/// the attribution headers used by other providers.
fn assert_no_attribution_headers(server: &MockLlmServer) {
    assert!(!server.request_headers().is_empty());
    for header_name in OPENROUTER_ATTRIBUTION_HEADER_NAMES
        .iter()
        .chain(&[EDENAI_TAGS_HEADER_NAME])
    {
        assert!(
            captured_header_value(server, header_name)
                .iter()
                .all(Option::is_none),
            "{header_name} must not be sent"
        );
    }
}

#[tokio::test]
async fn openrouter_provider_sends_attribution_headers_on_chat_and_model_listing() {
    let config = MockLlmConfig {
        models: vec!["some/model".to_string()],
        model_path: Some("/api/v1/models".to_string()),
        ..finite_chat_config()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = OpenRouterProvider::new(
        "openrouter".to_string(),
        server.base_url(),
        "some/model".to_string(),
        Some("test-key".to_string()),
    );

    provider.list_models().await.expect("model listing");
    let mut receiver = provider
        .chat(Vec::new(), Vec::new(), CancellationToken::new())
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;

    let expected = [
        "https://github.com/manuel-koch/ylva",
        "Ylva",
        "cli-agent,personal-agent",
    ];
    assert_eq!(server.request_headers().len(), 2);
    for (header_name, expected_value) in OPENROUTER_ATTRIBUTION_HEADER_NAMES.iter().zip(expected) {
        assert_eq!(
            captured_header_value(&server, header_name),
            vec![Some(expected_value.to_string()); 2],
            "{header_name} must be sent on chat and model listing"
        );
    }
}

#[tokio::test]
async fn openrouter_attribution_headers_survive_runtime_config_cloning() {
    let server = MockLlmServer::start(finite_chat_config())
        .await
        .expect("bind failed");
    let provider = OpenRouterProvider::new(
        "openrouter".to_string(),
        server.base_url(),
        "some/model".to_string(),
        None,
    );
    let handle = provider.runtime_config_handle().expect("runtime config");
    let cloned = provider
        .with_runtime_config(handle)
        .expect("runtime config clone");

    let mut receiver = cloned
        .chat(Vec::new(), Vec::new(), CancellationToken::new())
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;

    assert_eq!(
        captured_header_value(&server, "x-openrouter-title"),
        vec![Some("Ylva".to_string())]
    );
}

#[tokio::test]
async fn non_openrouter_providers_send_no_attribution_headers() {
    let server = MockLlmServer::start(finite_chat_config())
        .await
        .expect("bind failed");
    let provider = openai_compatible_provider_for(&server);
    let mut receiver = provider
        .chat(Vec::new(), Vec::new(), CancellationToken::new())
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;
    provider.list_models().await.expect("model listing");
    assert_no_attribution_headers(&server);

    let ollama_server =
        MockLlmServer::start_ollama_catalog(vec!["gemma4:latest".to_string()], Duration::ZERO)
            .await
            .expect("bind failed");
    let ollama = OllamaProvider::new(
        "ollama-local".to_string(),
        ollama_server.base_url(),
        "gemma4:latest".to_string(),
        None,
    );
    ollama.list_models().await.expect("model listing");
    assert_no_attribution_headers(&ollama_server);
}

#[tokio::test]
async fn edenai_provider_lists_models_from_its_v3_catalog() {
    let server = MockLlmServer::start(edenai_reasoning_server_config())
        .await
        .expect("bind server");
    let models = edenai_provider_for(&server)
        .list_models()
        .await
        .expect("EdenAI catalog");

    assert_eq!(models.len(), 2);
    assert_eq!(models[0].id, "upstream/reasoning");
    assert_eq!(models[0].context_length, Some(32768));
    assert_eq!(models[0].input_modalities, Some(vec![InputModality::Image]));
    assert_eq!(
        models[0].reasoning_evidence,
        ylva::llm::ReasoningEvidence::Supported
    );
    assert_eq!(models[0].reasoning_efforts, Some(vec![]));
    assert!(
        !models[0].advertises_reasoning_effort("medium"),
        "unverified gateway choices cannot become model advertisement"
    );
    assert_eq!(
        models[1].reasoning_efforts,
        Some(vec![
            "low".to_string(),
            "medium".to_string(),
            "high".to_string()
        ])
    );
    assert_eq!(models[1].reasoning_default.as_deref(), Some("low"));
}

#[tokio::test]
async fn edenai_model_listing_reads_top_level_reasoning_details() {
    let catalog = serde_json::json!({"data": [
        {"id":"current", "capabilities":{"supports_reasoning":true},
         "reasoning":{"supported_efforts":["low","high"],"default_effort":"low"}},
        {"id":"legacy", "capabilities":{"supports_reasoning":true,
         "reasoning":{"supported_efforts":["high"],"default_effort":"high"}}},
        {"id":"precedence", "capabilities":{"supports_reasoning":true,
         "reasoning":{"supported_efforts":["high"]}},
         "reasoning":{"supported_efforts":["low"],"default_effort":"low"}},
        {"id":"null", "capabilities":{"supports_reasoning":true,
         "reasoning":{"supported_efforts":["high"]}}, "reasoning":null},
        {"id":"malformed", "capabilities":{"supports_reasoning":true,
         "reasoning":{"supported_efforts":["high"]}}, "reasoning":[]},
        {"id":"conflict", "capabilities":{"supports_reasoning":false},
         "reasoning":{"supported_efforts":["high"]}}
    ]});
    let server = MockLlmServer::start(MockLlmConfig {
        model_catalog_body: Some(catalog),
        ..edenai_reasoning_server_config()
    })
    .await
    .expect("bind server");
    let models = edenai_provider_for(&server)
        .list_models()
        .await
        .expect("EdenAI catalog");
    let model = |id: &str| models.iter().find(|model| model.id == id).expect("model");
    assert_eq!(
        model("current").reasoning_efforts,
        Some(vec!["low".into(), "high".into()])
    );
    assert_eq!(model("current").reasoning_default.as_deref(), Some("low"));
    assert_eq!(model("legacy").reasoning_efforts, Some(vec!["high".into()]));
    assert_eq!(
        model("precedence").reasoning_efforts,
        Some(vec!["low".into()])
    );
    assert_eq!(model("null").reasoning_efforts, Some(vec![]));
    assert_eq!(
        model("malformed").reasoning_evidence,
        ylva::llm::ReasoningEvidence::Invalid
    );
    assert_eq!(
        model("conflict").reasoning_evidence,
        ylva::llm::ReasoningEvidence::Conflicting
    );
}

#[tokio::test]
async fn edenai_model_listing_validates_maximum_output_tokens() {
    let catalog = serde_json::json!({"data": [
        {"id": "valid", "max_output_tokens": 8192},
        {"id": "one", "max_output_tokens": 1},
        {"id": "boundary", "max_output_tokens": u64::MAX},
        {"id": "missing"},
        {"id": "null", "max_output_tokens": null},
        {"id": "zero", "max_output_tokens": 0},
        {"id": "negative", "max_output_tokens": -1},
        {"id": "fraction", "max_output_tokens": 1.5},
        {"id": "float", "max_output_tokens": 2.0},
        {"id": "string", "max_output_tokens": "8192"},
        {"id": "boolean", "max_output_tokens": true},
        {"id": "object", "max_output_tokens": {}},
        {"id": "oversized", "max_output_tokens": 1e100}
    ]});
    let server = MockLlmServer::start(MockLlmConfig {
        model_catalog_body: Some(catalog),
        ..edenai_reasoning_server_config()
    })
    .await
    .expect("bind server");
    let provider = edenai_provider_for(&server);
    let models = provider.list_models().await.expect("EdenAI catalog");
    for (id, expected) in [
        ("valid", Some(8192)),
        ("one", Some(1)),
        ("boundary", usize::try_from(u64::MAX).ok()),
        ("missing", None),
        ("null", None),
        ("zero", None),
        ("negative", None),
        ("fraction", None),
        ("float", None),
        ("string", None),
        ("boolean", None),
        ("object", None),
        ("oversized", None),
    ] {
        let model = models.iter().find(|model| model.id == id).expect(id);
        assert_eq!(model.max_output_tokens, expected, "model {id}");
        assert_eq!(
            provider.cached_model_info(id).expect(id).max_output_tokens,
            expected,
            "cached model {id}"
        );
    }
}

#[tokio::test]
async fn edenai_provider_sends_usage_tags_on_chat_and_model_listing() {
    let config = MockLlmConfig {
        models: vec!["some/model".to_string()],
        model_path: Some("/v3/models".to_string()),
        ..finite_chat_config()
    };
    let server = MockLlmServer::start(config).await.expect("bind failed");
    let provider = EdenAiProvider::new(
        "edenai".to_string(),
        server.base_url(),
        "some/model".to_string(),
        Some("test-key".to_string()),
    );

    provider.list_models().await.expect("model listing");
    let mut receiver = provider
        .chat(Vec::new(), Vec::new(), CancellationToken::new())
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;

    let expected_tags = format!("app=ylva,version={}", env!("CARGO_PKG_VERSION"));
    assert_eq!(
        captured_header_value(&server, EDENAI_TAGS_HEADER_NAME),
        vec![Some(expected_tags); 2],
        "tags must be sent on chat and model listing"
    );
    for header_name in OPENROUTER_ATTRIBUTION_HEADER_NAMES {
        assert!(captured_header_value(&server, header_name)
            .iter()
            .all(Option::is_none));
    }
}

#[tokio::test]
async fn edenai_usage_tags_survive_runtime_config_cloning() {
    let server = MockLlmServer::start(finite_chat_config())
        .await
        .expect("bind failed");
    let provider = EdenAiProvider::new(
        "edenai".to_string(),
        server.base_url(),
        "some/model".to_string(),
        None,
    );
    let handle = provider.runtime_config_handle().expect("runtime config");
    let cloned = provider
        .with_runtime_config(handle)
        .expect("runtime config clone");

    let mut receiver = cloned
        .chat(Vec::new(), Vec::new(), CancellationToken::new())
        .await
        .expect("chat request");
    let _ = drain_text_until_done(&mut receiver).await;

    assert!(captured_header_value(&server, EDENAI_TAGS_HEADER_NAME)[0]
        .as_deref()
        .is_some_and(|tags| tags.starts_with("app=ylva,")));
}

fn edenai_reasoning_catalog() -> serde_json::Value {
    serde_json::json!({"data": [
        {
            "id": "upstream/reasoning",
            "context_length": 32768,
            "capabilities": {
                "supports_reasoning": true,
                "supports_function_calling": true,
                "input_modalities": ["text", "image"],
                "output_modalities": ["text"]
            }
        },
        {
            "id": "upstream/advertised",
            "context_length": 65536,
            "capabilities": {
                "supports_reasoning": true,
                "supports_function_calling": true,
                "input_modalities": ["text"],
                "output_modalities": ["text"],
                "reasoning": {"supported_efforts": ["low", "medium", "high"], "default_effort": "low"}
            }
        }
    ]})
}

fn edenai_reasoning_server_config() -> MockLlmConfig {
    MockLlmConfig {
        model_path: Some("/v3/models".to_string()),
        model_catalog_body: Some(edenai_reasoning_catalog()),
        ..finite_chat_config()
    }
}

fn edenai_engine_config(server: &MockLlmServer, model: &str, effort: Option<&str>) -> EngineConfig {
    let reasoning = effort
        .map(|effort| format!("reasoning = {effort:?}\n"))
        .unwrap_or_default();
    toml::from_str(&format!(
        "provider_connection = \"gateway-work\"\nmodel = {model:?}\ntemperature = 0.25\napi_base_url = {:?}\napi_key = \"test-key\"\n{reasoning}",
        server.base_url()
    ))
    .expect("profile engine configuration")
}

fn edenai_provider_for(server: &MockLlmServer) -> Arc<dyn Provider> {
    Arc::new(EdenAiProvider::new(
        "gateway-work".to_string(),
        server.base_url(),
        "upstream/reasoning".to_string(),
        Some("test-key".to_string()),
    ))
}

fn captured_chat_requests(server: &MockLlmServer) -> Vec<serde_json::Value> {
    server
        .request_bodies()
        .iter()
        .filter_map(|body| serde_json::from_str::<serde_json::Value>(body).ok())
        .filter(|body| body.get("messages").is_some())
        .collect()
}

#[tokio::test]
async fn edenai_profile_and_typed_selections_serialize_effort_and_preserve_request_metadata() {
    let server = MockLlmServer::start(edenai_reasoning_server_config())
        .await
        .expect("bind server");
    let engine = EngineImpl::new(
        edenai_provider_for(&server),
        edenai_engine_config(&server, "upstream/reasoning", Some("medium")),
    );
    let session_id = uuid::Uuid::new_v4();
    #[derive(schemars::JsonSchema)]
    struct ToolArguments {}
    let tools = vec![ylva::ToolSchema {
        name: "inspect".to_string(),
        description: "Inspect the fixture".to_string(),
        parameters: serde_json::to_value(ylva::tool_schema_for::<ToolArguments>())
            .expect("tool schema"),
    }];
    assert!(
        !tools.is_empty(),
        "fixture must exercise tool serialization"
    );
    let mut receiver = engine
        .chat_with_session_id(
            vec![],
            tools.clone(),
            CancellationToken::new(),
            Some(session_id),
        )
        .await
        .expect("configured effort request");
    drain_text_until_done(&mut receiver).await;

    let models = engine.list_models().await.expect("catalog");
    let model = models
        .iter()
        .find(|model| model.id == "upstream/reasoning")
        .expect("reasoning model");
    let mut selection = ProviderModelOption {
        max_output_tokens_override: None,
        provider_connection: "gateway-work".to_string(),
        model: model.clone(),
        reasoning_effort: Some("medium".to_string()),
        context_length_override: None,
    };
    engine
        .switch_model_option(&selection)
        .expect("unverified typed selection");
    let mut receiver = engine
        .chat_with_session_id(
            vec![],
            tools.clone(),
            CancellationToken::new(),
            Some(session_id),
        )
        .await
        .expect("selected effort request");
    drain_text_until_done(&mut receiver).await;
    selection.reasoning_effort = None;
    engine
        .switch_model_option(&selection)
        .expect("default reset");
    let mut receiver = engine
        .chat_with_session_id(
            vec![],
            tools.clone(),
            CancellationToken::new(),
            Some(session_id),
        )
        .await
        .expect("default request");
    drain_text_until_done(&mut receiver).await;

    let requests = captured_chat_requests(&server);
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[0], requests[1],
        "profile and selection must construct the same request"
    );
    assert_eq!(requests[0]["reasoning_effort"], "medium");
    assert!(
        requests[2].get("reasoning_effort").is_none(),
        "default must omit the field: {}",
        requests[2]
    );
    for request in &requests {
        assert_eq!(request["model"], "upstream/reasoning");
        assert_eq!(request["session_id"], session_id.to_string());
        assert_eq!(request["stream"], true);
        assert_eq!(request["stream_options"]["include_usage"], true);
        assert_eq!(request["temperature"], 0.25);
        assert_eq!(
            request["tools"],
            serde_json::json!(tools
                .iter()
                .map(ylva::ToolSchema::to_request_value)
                .collect::<Vec<_>>())
        );
    }
    assert!(captured_header_value(&server, "authorization")
        .iter()
        .all(|value| value.as_deref() == Some("Bearer test-key")));
    let expected_tags = format!("app=ylva,version={}", env!("CARGO_PKG_VERSION"));
    assert!(captured_header_value(&server, EDENAI_TAGS_HEADER_NAME)
        .iter()
        .all(|value| value.as_ref() == Some(&expected_tags)));
}

#[tokio::test]
async fn edenai_invalid_profile_effort_never_posts_even_with_known_modalities_or_failed_catalog() {
    for known_modalities in [false, true] {
        for failed_catalog in [false, true] {
            let server = MockLlmServer::start(MockLlmConfig {
                fallback_status: if failed_catalog { 400 } else { 200 },
                ..edenai_reasoning_server_config()
            })
            .await
            .expect("bind server");
            let engine = EngineImpl::new(
                edenai_provider_for(&server),
                edenai_engine_config(&server, "upstream/reasoning", Some("ultra")),
            );
            if known_modalities {
                engine.set_input_modalities(Some(vec![InputModality::Image]));
            }
            for _ in 0..2 {
                let error = engine
                    .chat(vec![], vec![], CancellationToken::new())
                    .await
                    .expect_err("invalid effort");
                let error = format!("{error:#}");
                assert!(
                    error.contains("ultra") && error.contains("upstream/reasoning"),
                    "context must identify model and effort: {error}"
                );
            }
            assert!(
                captured_chat_requests(&server).is_empty(),
                "invalid profile cannot fall back or POST"
            );
        }
    }
}

#[tokio::test]
async fn edenai_direct_runtime_writes_cannot_bypass_gateway_validation() {
    let server = MockLlmServer::start(edenai_reasoning_server_config())
        .await
        .expect("bind server");
    let provider = edenai_provider_for(&server);
    let handle = provider.runtime_config_handle().expect("runtime config");
    handle.write().expect("runtime lock").reasoning_effort = Some("ultra".to_string());
    let error = provider
        .chat(vec![], vec![], CancellationToken::new())
        .await
        .expect_err("invalid direct call");
    assert!(format!("{error:#}").contains("ultra"));
    assert!(captured_chat_requests(&server).is_empty());
}

#[tokio::test]
async fn edenai_http_parameter_rejections_preserve_context_and_do_not_retry_with_default() {
    for status in [400, 422] {
        let server = MockLlmServer::start(MockLlmConfig {
            statuses: vec![200, status],
            error_body: Some(serde_json::json!({"error": {"message": "adapter rejected reasoning_effort", "code": "unsupported_parameter", "detail": "backend-detail-sentinel"}})),
            ..edenai_reasoning_server_config()
        }).await.expect("bind server");
        let engine = EngineImpl::new(
            edenai_provider_for(&server),
            edenai_engine_config(&server, "upstream/reasoning", Some("medium")),
        );
        let error = engine
            .chat(vec![], vec![], CancellationToken::new())
            .await
            .expect_err("parameter rejection");
        let error = format!("{error:#}");
        for expected in [
            "upstream/reasoning",
            "medium",
            "backend-detail-sentinel",
            &status.to_string(),
        ] {
            assert!(
                error.contains(expected),
                "missing {expected:?} in error: {error}"
            );
        }
        let requests = captured_chat_requests(&server);
        assert_eq!(requests.len(), 1, "parameter rejection must not retry");
        assert_eq!(requests[0]["reasoning_effort"], "medium");
        assert_eq!(engine.reasoning_effort().as_deref(), Some("medium"));
    }
}

#[tokio::test]
async fn edenai_streamed_parameter_rejection_preserves_context_without_fallback() {
    let server = MockLlmServer::start(MockLlmConfig {
        frames: vec![format!("data: {}\n\n", serde_json::json!({"error": {"message": "backend-stream-sentinel unsupported reasoning_effort", "code": "unsupported_parameter"}}))],
        ..edenai_reasoning_server_config()
    }).await.expect("bind server");
    let engine = EngineImpl::new(
        edenai_provider_for(&server),
        edenai_engine_config(&server, "upstream/reasoning", Some("medium")),
    );
    let mut receiver = engine
        .chat(vec![], vec![], CancellationToken::new())
        .await
        .expect("stream headers");
    let event = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
        .await
        .expect("stream error deadline")
        .expect("stream error event");
    let StreamEvent::Error(error) = event else {
        panic!("expected error, got {event:?}");
    };
    let error = format!("{error:#}");
    for expected in ["upstream/reasoning", "medium", "backend-stream-sentinel"] {
        assert!(
            error.contains(expected),
            "missing {expected:?} in error: {error}"
        );
    }
    assert_eq!(captured_chat_requests(&server).len(), 1);
    assert_eq!(engine.reasoning_effort().as_deref(), Some("medium"));
}

#[tokio::test]
async fn edenai_configured_copies_share_connection_without_leaking_live_selections() {
    let server = MockLlmServer::start(edenai_reasoning_server_config())
        .await
        .expect("bind server");
    let engine = EngineImpl::new(
        edenai_provider_for(&server),
        edenai_engine_config(&server, "upstream/reasoning", Some("medium")),
    );
    let copy = engine
        .configured_copy()
        .expect("independent configured runtime");
    let models = engine.list_models().await.expect("catalog");
    engine
        .switch_model_option(&ProviderModelOption {
            max_output_tokens_override: None,
            provider_connection: "gateway-work".to_string(),
            model: models
                .iter()
                .find(|model| model.id == "upstream/advertised")
                .expect("advertised model")
                .clone(),
            reasoning_effort: Some("high".to_string()),
            context_length_override: Some(8192),
        })
        .expect("change original runtime");
    let (original_result, copy_result) = tokio::join!(
        engine.chat(vec![], vec![], CancellationToken::new()),
        copy.chat(vec![], vec![], CancellationToken::new())
    );
    drain_text_until_done(&mut original_result.expect("original request")).await;
    drain_text_until_done(&mut copy_result.expect("copy request")).await;
    let requests = captured_chat_requests(&server);
    assert_eq!(requests.len(), 2);
    assert!(requests
        .iter()
        .any(|request| request["model"] == "upstream/advertised"
            && request["reasoning_effort"] == "high"));
    assert!(requests
        .iter()
        .any(|request| request["model"] == "upstream/reasoning"
            && request["reasoning_effort"] == "medium"));
    assert_eq!(copy.config().model, "upstream/reasoning");
    assert_eq!(copy.reasoning_effort().as_deref(), Some("medium"));
    assert_eq!(engine.effective_context_length(), 8192);
    assert_ne!(copy.effective_context_length(), 8192);
}

#[tokio::test]
async fn edenai_in_flight_request_keeps_the_model_and_effort_snapshot_after_selection_changes() {
    let server = MockLlmServer::start(edenai_reasoning_server_config())
        .await
        .expect("bind server");
    let engine = Arc::new(EngineImpl::new(
        edenai_provider_for(&server),
        edenai_engine_config(&server, "upstream/reasoning", Some("medium")),
    ));
    let models = engine.list_models().await.expect("catalog");
    let request_serialized = Arc::new(tokio::sync::Notify::new());
    let release_request = Arc::new(tokio::sync::Notify::new());
    let request_engine = Arc::clone(&engine);
    let request_started = Arc::clone(&request_serialized);
    let request_release = Arc::clone(&release_request);
    let in_flight = tokio::spawn(async move {
        request_engine
            .chat_with_session_id_and_estimate(
                vec![],
                vec![],
                CancellationToken::new(),
                None,
                Box::new(move |_, _| {
                    Box::pin(async move {
                        request_started.notify_one();
                        request_release.notified().await;
                    })
                }),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), request_serialized.notified())
        .await
        .expect("request serialization deadline");
    engine
        .switch_model_option(&ProviderModelOption {
            max_output_tokens_override: None,
            provider_connection: "gateway-work".to_string(),
            model: models
                .iter()
                .find(|model| model.id == "upstream/advertised")
                .expect("target model")
                .clone(),
            reasoning_effort: Some("high".to_string()),
            context_length_override: None,
        })
        .expect("switch while first request is pending");
    release_request.notify_one();
    let mut receiver = in_flight
        .await
        .expect("request task")
        .expect("in-flight request");
    drain_text_until_done(&mut receiver).await;
    let mut receiver = engine
        .chat(vec![], vec![], CancellationToken::new())
        .await
        .expect("new selection request");
    drain_text_until_done(&mut receiver).await;
    let requests = captured_chat_requests(&server);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["model"], "upstream/reasoning");
    assert_eq!(requests[0]["reasoning_effort"], "medium");
    assert_eq!(requests[1]["model"], "upstream/advertised");
    assert_eq!(requests[1]["reasoning_effort"], "high");
}

#[tokio::test]
async fn edenai_gateway_efforts_remain_exact_when_model_or_catalog_is_unavailable() {
    for failed_catalog in [false, true] {
        let server = MockLlmServer::start(MockLlmConfig {
            statuses: if failed_catalog { vec![400] } else { vec![] },
            ..edenai_reasoning_server_config()
        })
        .await
        .expect("bind server");
        let engine = EngineImpl::new(
            edenai_provider_for(&server),
            edenai_engine_config(&server, "upstream/absent", Some("disable")),
        );
        for effort in [
            "disable", "none", "minimal", "low", "medium", "high", "max", "xhigh",
        ] {
            engine
                .set_reasoning_effort(Some(effort))
                .expect("gateway effort selection");
            let mut receiver = engine
                .chat(vec![], vec![], CancellationToken::new())
                .await
                .expect("unavailable evidence must permit explicit gateway value");
            drain_text_until_done(&mut receiver).await;
            assert_eq!(
                captured_chat_requests(&server)
                    .last()
                    .expect("captured request")["reasoning_effort"],
                effort
            );
        }
        assert_eq!(
            captured_chat_requests(&server).len(),
            8,
            "each explicit value must make one request, without aliases or fallback"
        );
    }
}

#[tokio::test]
async fn edenai_rejected_typed_or_direct_model_switch_leaves_runtime_and_next_body_unchanged() {
    let mut catalog = edenai_reasoning_catalog();
    catalog["data"].as_array_mut().expect("models").push(serde_json::json!({
        "id": "upstream/unsupported",
        "context_length": 1024,
        "capabilities": {"supports_reasoning": false, "input_modalities": ["text"], "output_modalities": ["text"]}
    }));
    let server = MockLlmServer::start(MockLlmConfig {
        model_catalog_body: Some(catalog),
        ..edenai_reasoning_server_config()
    })
    .await
    .expect("bind server");
    let engine = EngineImpl::new(
        edenai_provider_for(&server),
        edenai_engine_config(&server, "upstream/reasoning", Some("medium")),
    );
    let models = engine.list_models().await.expect("catalog");
    let original = models
        .iter()
        .find(|model| model.id == "upstream/reasoning")
        .expect("original model");
    engine
        .switch_model_option(&ProviderModelOption {
            max_output_tokens_override: None,
            provider_connection: "gateway-work".to_string(),
            model: original.clone(),
            reasoning_effort: Some("medium".to_string()),
            context_length_override: Some(16384),
        })
        .expect("initial complete selection");
    let model_before = engine.config().model;
    let effort_before = engine.reasoning_effort();
    let modalities_before = engine.input_modalities();
    let context_before = engine.effective_context_length();
    let unsupported = models
        .iter()
        .find(|model| model.id == "upstream/unsupported")
        .expect("unsupported target");
    engine
        .switch_model_option(&ProviderModelOption {
            max_output_tokens_override: None,
            provider_connection: "gateway-work".to_string(),
            model: unsupported.clone(),
            reasoning_effort: Some("high".to_string()),
            context_length_override: Some(512),
        })
        .expect_err("typed selection rejected");
    engine
        .switch_model("upstream/unsupported")
        .expect_err("direct switch rejected");
    assert_eq!(engine.config().model, model_before);
    assert_eq!(engine.reasoning_effort(), effort_before);
    assert_eq!(engine.input_modalities(), modalities_before);
    assert_eq!(engine.effective_context_length(), context_before);
    assert!(captured_chat_requests(&server).is_empty());
    let mut receiver = engine
        .chat(vec![], vec![], CancellationToken::new())
        .await
        .expect("original selection remains usable");
    drain_text_until_done(&mut receiver).await;
    let requests = captured_chat_requests(&server);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["model"], "upstream/reasoning");
    assert_eq!(requests[0]["reasoning_effort"], "medium");
}

#[tokio::test]
async fn edenai_engines_constructed_from_the_same_provider_have_independent_runtime_handles() {
    let server = MockLlmServer::start(edenai_reasoning_server_config())
        .await
        .expect("bind server");
    let connection = edenai_provider_for(&server);
    let original = EngineImpl::new(
        Arc::clone(&connection),
        edenai_engine_config(&server, "upstream/reasoning", Some("medium")),
    );
    let sibling = EngineImpl::new(
        connection,
        edenai_engine_config(&server, "upstream/advertised", Some("low")),
    );
    original
        .set_reasoning_effort(Some("high"))
        .expect("original runtime effort");
    let (original_result, sibling_result) = tokio::join!(
        original.chat(vec![], vec![], CancellationToken::new()),
        sibling.chat(vec![], vec![], CancellationToken::new()),
    );
    drain_text_until_done(&mut original_result.expect("original request")).await;
    drain_text_until_done(&mut sibling_result.expect("sibling request")).await;
    let requests = captured_chat_requests(&server);
    assert_eq!(requests.len(), 2);
    assert!(requests
        .iter()
        .any(|request| request["model"] == "upstream/reasoning"
            && request["reasoning_effort"] == "high"));
    assert!(requests
        .iter()
        .any(|request| request["model"] == "upstream/advertised"
            && request["reasoning_effort"] == "low"));
    assert_eq!(original.config().model, "upstream/reasoning");
    assert_eq!(sibling.config().model, "upstream/advertised");
    assert_eq!(sibling.reasoning_effort().as_deref(), Some("low"));
}
