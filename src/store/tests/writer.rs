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

fn completed_subagent_messages(arguments: serde_json::Value) -> Vec<Message> {
    let tool_call_id = Uuid::new_v4();
    vec![
        user_message("Inspect the module."),
        Message::Assistant {
            content: String::new(),
            status: AssistantStatus::Complete,
            tool_calls: vec![ToolCallRequest {
                id: tool_call_id,
                name: crate::agent::tools::agent_finish::AgentFinishTool::NAME.into(),
                arguments,
                persisted_title_arguments: Vec::new(),
            }],
        },
        Message::ToolResult {
            value: crate::agent::ToolResult {
                id: tool_call_id,
                name: crate::agent::tools::agent_finish::AgentFinishTool::NAME.into(),
                result: "Reported outcome to the parent agent.".into(),
                attachments: Vec::new(),
                result_section_id: None,
                result_metadata: None,
                result_metadata_schema: None,
                summary: Vec::new(),
                content_sections: Vec::new(),
                duration: std::time::Duration::ZERO,
                duration_measured: false,
            },
        },
    ]
}

#[tokio::test]
async fn subagent_titles_use_completed_outcomes_and_rebuild_them_on_resume() {
    let directory = tempfile::tempdir().unwrap();
    let parent = Store::create(
        &directory.path().join("chats"),
        directory.path(),
        Uuid::new_v4(),
        "mock",
        "mock",
        None,
    )
    .unwrap();
    for (arguments, response_kind, outcome) in [
        (
            serde_json::json!({"status": "success", "result": "Three commands.", "error": "Ignored error."}),
            "subagent_result",
            "Three commands.",
        ),
        (
            serde_json::json!({"status": "failure", "error": "Access denied.", "result": "Ignored result."}),
            "subagent_error",
            "Access denied.",
        ),
        (
            serde_json::json!({"result": "Inferred success."}),
            "subagent_result",
            "Inferred success.",
        ),
        (
            serde_json::json!({"error": "Inferred failure."}),
            "subagent_error",
            "Inferred failure.",
        ),
    ] {
        let mut messages = completed_subagent_messages(arguments);
        messages.insert(1, assistant_message("Intermediate commentary."));
        let subagent = parent
            .write_subagent_transcript_store(Some(("mock", "mock")), &messages)
            .await
            .unwrap();
        let prompt = subagent
            .title_prompt()
            .expect("completed outcomes make a subagent title ready");
        assert!(prompt.contains("<user_message>\nInspect the module.\n</user_message>"));
        assert!(prompt.contains(&format!("<{response_kind}>\n{outcome}\n</{response_kind}>")));
        assert!(!prompt.contains("Reported outcome"));
        assert!(!prompt.contains("Intermediate commentary"));
        assert!(!prompt.contains("Ignored"));
        assert_eq!(Store::read_messages(subagent.path()).unwrap(), messages);
        let identity = subagent.session_id();
        drop(subagent);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let resumed =
            Store::resume(&directory.path().join("chats"), directory.path(), identity).unwrap();
        assert_eq!(resumed.title_prompt().unwrap(), prompt);
        resumed.set_title("Existing title".into()).await.unwrap();
        assert!(resumed.title_prompt().is_none());
    }
}

#[tokio::test]
async fn incomplete_or_invalid_finish_calls_do_not_make_subagent_titles_ready() {
    let directory = tempfile::tempdir().unwrap();
    let parent = Store::create(
        &directory.path().join("chats"),
        directory.path(),
        Uuid::new_v4(),
        "mock",
        "mock",
        None,
    )
    .unwrap();
    let valid = serde_json::json!({"status": "success", "result": "A result."});
    let mut incomplete = completed_subagent_messages(valid.clone());
    incomplete.pop();
    let mut mismatched = completed_subagent_messages(valid.clone());
    if let Message::ToolResult { value } = &mut mismatched[2] {
        value.id = Uuid::new_v4();
    }
    let mut unrelated = completed_subagent_messages(valid.clone());
    if let Message::ToolResult { value } = &mut unrelated[2] {
        value.name = "read".into();
    }
    let mut unrelated_call = completed_subagent_messages(valid);
    if let Message::Assistant { tool_calls, .. } = &mut unrelated_call[1] {
        tool_calls[0].name = "read".into();
    }
    let mut failed = completed_subagent_messages(serde_json::json!({"result": "A result."}));
    if let Message::ToolResult { value } = &failed[2] {
        failed[2] = Message::ToolError {
            id: value.id,
            name: value.name.clone(),
            error: "Finish execution failed.".into(),
            display_error: None,
            duration: std::time::Duration::ZERO,
            duration_measured: false,
            content_sections: Vec::new(),
        };
    }
    for messages in [
        incomplete,
        mismatched,
        unrelated,
        unrelated_call,
        failed,
        completed_subagent_messages(
            serde_json::json!({"status": "invalid", "result": "A result."}),
        ),
        completed_subagent_messages(serde_json::json!({"status": "success", "result": "  "})),
        completed_subagent_messages(serde_json::json!({"status": "failure", "error": ""})),
    ] {
        let subagent = parent
            .write_subagent_transcript_store(None, &messages)
            .await
            .unwrap();
        assert!(subagent.title_prompt().is_none());
        assert!(subagent.title().is_empty());
    }
    for message in completed_subagent_messages(serde_json::json!({"result": "A result."})) {
        parent.record_message(&message);
    }
    assert!(
        parent.title_prompt().is_none(),
        "root title eligibility remains text-reply based"
    );
    parent.flush().await;
    let parent_identity = parent.session_id();
    drop(parent);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let resumed = Store::resume(
        &directory.path().join("chats"),
        directory.path(),
        parent_identity,
    )
    .unwrap();
    assert!(resumed.title_prompt().is_none());
}

#[tokio::test]
async fn round_trip_writes_meta_header_then_events_in_order() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let session_id = Uuid::new_v4();
    let store = Store::create(
        &chats_root,
        temp.path(),
        session_id,
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("store created");

    store.record_message(&user_message("hello store"));
    store.record_message(&Message::Assistant {
        content: "hi there".to_string(),
        status: AssistantStatus::Complete,
        tool_calls: vec![],
    });
    store.flush().await;

    let events = read_events(store.path());
    assert_eq!(events.len(), 3, "meta + two messages: {events:?}");
    let StoreEvent::Meta(meta) = &events[0] else {
        panic!("first line must be the meta header, got {:?}", events[0]);
    };
    assert_eq!(meta.schema_version, SCHEMA_VERSION);
    assert_eq!(meta.session_id, session_id);
    assert_eq!(meta.project_key, project_key(temp.path()));
    assert_eq!(
        meta.title, "",
        "the store does not copy conversation text into the title"
    );
    assert!(matches!(
        &events[1],
        StoreEvent::Message { message: Message::User { content, .. }, .. } if content == "hello store"
    ));
    assert!(matches!(
        &events[2],
        StoreEvent::Message { message: Message::Assistant { content, .. }, .. } if content == "hi there"
    ));
}

#[tokio::test]
async fn a_user_message_is_durable_on_disk_before_any_reply_arrives() {
    // Every commit must be flushed to disk immediately, even though the
    // meta header's title is only finalized once the turn completes.
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("store created");

    store.record_message(&user_message("are you still there"));
    store.flush().await;

    assert!(
        store.title_prompt().is_none(),
        "a user message without a completed reply is not title-ready"
    );
    let events = read_events(store.path());
    assert_eq!(events.len(), 2, "meta + the user message: {events:?}");
    let StoreEvent::Meta(meta) = &events[0] else {
        panic!("first line must be the meta header, got {:?}", events[0]);
    };
    assert_eq!(meta.title, "", "title stays empty until the turn completes");
    assert!(matches!(
        &events[1],
        StoreEvent::Message { message: Message::User { content, .. }, .. }
            if content == "are you still there"
    ));
}

#[tokio::test]
async fn an_interrupted_assistant_reply_does_not_make_title_ready() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("store created");

    store.record_message(&user_message("unfinished question"));
    store.record_message(&Message::Assistant {
        content: "partial reply".to_string(),
        status: AssistantStatus::Interrupted,
        tool_calls: Vec::new(),
    });
    store.flush().await;

    assert!(
        store.title_prompt().is_none(),
        "interrupted replies must not trigger title generation"
    );
}

#[tokio::test]
async fn an_empty_tool_call_completion_does_not_hide_the_first_text_reply() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("store created");

    store.record_message(&user_message("count the files"));
    store.record_message(&Message::Assistant {
        content: String::new(),
        status: AssistantStatus::Complete,
        tool_calls: vec![ToolCallRequest {
            id: Uuid::new_v4(),
            name: "glob".to_string(),
            arguments: serde_json::json!({"pattern": "**/*"}),
            persisted_title_arguments: Vec::new(),
        }],
    });
    assert!(
        store.title_prompt().is_none(),
        "an assistant tool-call envelope is not the completed text reply"
    );

    let session_id = store.session_id();
    store.flush().await;
    drop(store);
    tokio::task::yield_now().await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let resumed = Store::resume(&chats_root, temp.path(), session_id).expect("resume succeeds");
    resumed.record_message(&assistant_message("There are 42 files."));
    let prompt = resumed
        .title_prompt()
        .expect("the first text reply should make the title ready");
    assert!(prompt.contains("<assistant_message>\nThere are 42 files."));
    assert!(!prompt.contains("<assistant_message>\n</assistant_message>"));
}

#[tokio::test]
async fn resuming_a_session_rebuilds_title_prompt_inputs() {
    // A prior run committed a user message and was killed before the
    // assistant replied: the title is still empty on disk. Resuming and
    // completing the turn should rebuild both prompt inputs from the
    // transcript rather than relying on in-memory state from the crashed
    // process.
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let session_id = Uuid::new_v4();
    let first_run = Store::create(
        &chats_root,
        temp.path(),
        session_id,
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("store created");
    first_run.record_message(&user_message("orphaned question"));
    first_run.flush().await;
    drop(first_run);
    // Give the writer task a chance to observe the dropped senders and
    // release the advisory lock before re-opening the same session.
    tokio::task::yield_now().await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let resumed = Store::resume(&chats_root, temp.path(), session_id).expect("resume succeeds");
    resumed.record_message(&assistant_message("late reply"));
    resumed.flush().await;

    let prompt = resumed.title_prompt().expect("title prompt is ready");
    assert!(prompt.contains("<user_message>\norphaned question"));
    assert!(prompt.contains("<assistant_message>\nlate reply"));
    assert!(prompt.contains("Return only one bare title"));
    let events = read_events(resumed.path());
    let StoreEvent::Meta(meta) = &events[0] else {
        panic!("first line must be the meta header, got {:?}", events[0]);
    };
    assert_eq!(meta.title, "");
}

#[tokio::test]
async fn set_title_trims_and_bounds_only_the_metadata_line() {
    let long = "x".repeat(TITLE_MAX_CHARS * 2);
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("store created");
    store.record_message(&user_message("preserve this user message"));
    store.record_message(&assistant_message("preserve this assistant reply"));
    store.flush().await;
    let events_before_title = read_events(store.path());
    store
        .set_title(format!("  {long}\nignored "))
        .await
        .expect("title rewrite succeeds");
    let StoreEvent::Meta(meta) = &read_events(store.path())[0] else {
        panic!("first line must be the meta header")
    };
    assert_eq!(meta.title.chars().count(), TITLE_MAX_CHARS);
    assert!(meta.title.chars().all(|character| character == 'x'));
    let events_after_title = read_events(store.path());
    assert_eq!(
        events_after_title[1..],
        events_before_title[1..],
        "title rewrite must preserve every event after the metadata line"
    );
    let bytes_after_first_title = std::fs::read(store.path()).expect("session file readable");
    store
        .set_title("a different title".to_string())
        .await
        .expect("idempotent title rewrite succeeds");
    assert_eq!(
        std::fs::read(store.path()).expect("session file readable"),
        bytes_after_first_title,
        "a second title write must not alter the session file"
    );
}

#[tokio::test]
async fn record_model_changed_persists_every_switch_independent_of_meta() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    // Deliberately a different initial provider/model than the ones
    // switched to below, so the assertion can't pass by accident.
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        None,
    )
    .expect("store created");

    store.record_model_changed("openrouter", "gpt-4o", &Default::default());
    store.record_model_changed("openrouter", "gpt-4o-mini", &Default::default());
    store.flush().await;

    let events = read_events(store.path());
    let StoreEvent::Meta(meta) = &events[0] else {
        panic!("first line must be the meta header")
    };
    assert_eq!(
        (meta.provider_connection.as_str(), meta.model.as_str()),
        ("ollama", "llama3"),
        "meta keeps the provider/model resolved at creation, never rewritten by later switches"
    );
    let changes: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            StoreEvent::ModelChanged {
                provider_connection,
                model,
                ..
            } => Some((provider_connection, model)),
            _ => None,
        })
        .collect();
    assert_eq!(
        changes,
        vec![
            (&"openrouter".to_string(), &"gpt-4o".to_string()),
            (&"openrouter".to_string(), &"gpt-4o-mini".to_string()),
        ],
        "every switch is recorded, in order, independent of `meta`: {events:?}"
    );
}

#[tokio::test]
async fn subagent_records_link_to_the_parent_session() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let parent_id = Uuid::new_v4();
    let store = Store::create(
        &chats_root,
        temp.path(),
        parent_id,
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("store created");
    let run_id = Uuid::new_v4();

    store.record_message(&user_message("delegate this"));
    store.record_subagent_start(
        run_id,
        Uuid::new_v4(),
        "research",
        "investigate the bug",
        "Investigate",
    );
    store.record_subagent_result(
        run_id,
        Uuid::new_v4(),
        "success",
        Some("found it".to_string()),
        vec!["src/agent.rs".to_string()],
        FinishResultOrigin::Agent,
    );
    store.flush().await;

    let events = read_events(store.path());
    let start = events
        .iter()
        .find(|event| matches!(event, StoreEvent::SubagentStart { .. }))
        .expect("a subagent_start record");
    let StoreEvent::SubagentStart {
        id,
        parent_session,
        agent_type,
        task,
        ..
    } = start
    else {
        unreachable!()
    };
    assert_eq!(*id, run_id);
    assert_eq!(*parent_session, parent_id);
    assert_eq!(agent_type, "research");
    assert_eq!(task, "investigate the bug");

    let result = events
        .iter()
        .find(|event| matches!(event, StoreEvent::SubagentResult { .. }))
        .expect("a subagent_result record");
    let StoreEvent::SubagentResult {
        id,
        parent_session,
        status,
        sources,
        origin,
        ..
    } = result
    else {
        unreachable!()
    };
    assert_eq!(*id, run_id);
    assert_eq!(*parent_session, parent_id);
    assert_eq!(status, "success");
    assert_eq!(sources, &["src/agent.rs".to_string()]);
    assert_eq!(*origin, FinishResultOrigin::Agent);
}

#[tokio::test]
async fn a_failed_reopen_after_title_rewrite_fails_the_writer_closed() {
    use crate::store::session_file::{open_locked_session_file, write_meta_line};
    use crate::store::writer::SessionWriter;

    let temp = tempfile::tempdir().expect("tempdir");
    let template = Store::create(
        &temp.path().join("chats"),
        temp.path(),
        Uuid::new_v4(),
        "mock",
        "mock",
        None,
    )
    .expect("template store");
    template.flush().await;
    let StoreEvent::Meta(meta) = read_events(template.path()).remove(0) else {
        panic!("first line must be the meta header")
    };

    let session_id = Uuid::new_v4();
    let path = temp.path().join(format!("{session_id}.jsonl"));
    let mut file = open_locked_session_file(&path, session_id, false).expect("open");
    let meta = SessionMeta { session_id, ..meta };
    let meta_line_len = write_meta_line(&mut file, &path, &meta).expect("meta written");
    let (_command_tx, command_rx) = tokio::sync::mpsc::channel(1);
    let mut writer = SessionWriter {
        file,
        path: path.clone(),
        session_id,
        meta_awaiting_title: Some((meta, meta_line_len)),
        command_rx,
        reopen_file: |_, _| Err(std::io::Error::other("simulated reopen failure")),
        failure: None,
    };

    assert!(writer.set_title("Generated title").is_err());
    let published = std::fs::read(&path).expect("published file readable");

    writer.append(StoreEvent::ModelChanged {
        version: 1,
        changed_at: "2026-01-01T00:00:00Z".into(),
        provider_connection: "mock".into(),
        model: "other".into(),
        parameters: Default::default(),
    });
    assert_eq!(std::fs::read(&path).unwrap(), published);
    let error = writer.set_title("Another title").unwrap_err().to_string();
    assert!(error.contains("could not be reopened"), "{error}");
}
