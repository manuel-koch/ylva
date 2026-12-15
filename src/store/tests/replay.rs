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

#[tokio::test]
async fn replay_uses_measurements_only_for_new_lifecycle_results() {
    let (directory, chats_root, _, path, _) = super::archive::fixture().await;
    let parent = Uuid::new_v4();
    let mut records = String::new();
    for duration in [
        None,
        Some(serde_json::Value::Null),
        Some(serde_json::json!({"secs":0,"nanos":500_000})),
    ] {
        let id = Uuid::new_v4();
        let start = serde_json::json!({"type":"subagent_start", "created_at":"2026-01-01T00:00:00Z", "id":id, "parent_session":parent, "agent_type":"default", "task":"task"});
        let mut result = serde_json::json!({"type":"subagent_result", "completed_at":"2026-01-01T00:00:10Z", "id":id, "parent_session":parent, "status":"cancelled"});
        if let Some(duration) = duration {
            result["run_duration"] = duration;
        }
        records.push_str(&format!("{start}\n{result}\n"));
    }
    std::fs::write(&path, records).unwrap();
    let runs = Store::read_subagent_runs(&path).unwrap();
    assert_eq!(runs[0].duration, Some(std::time::Duration::from_secs(10)));
    assert_eq!(runs[1].duration, None);
    assert_eq!(
        runs[2].duration,
        Some(std::time::Duration::from_micros(500))
    );
    drop((directory, chats_root));
}

#[tokio::test]
async fn clone_preserves_subagent_duration_availability_and_legacy_fallback() {
    let (directory, chats_root, identity, _path, _) = super::archive::fixture().await;
    let root = Store::resume(&chats_root, directory.path(), identity).unwrap();
    let mut ids = Vec::new();
    for duration in [
        None,
        Some(None),
        Some(Some(std::time::Duration::ZERO)),
        Some(Some(std::time::Duration::from_millis(12))),
    ] {
        let id = Uuid::new_v4();
        ids.push(id);
        root.record_event(StoreEvent::SubagentStart {
            version: EVENT_VERSION,
            created_at: "2026-01-01T00:00:00Z".into(),
            id,
            parent_session: identity,
            call_id: Uuid::new_v4(),
            agent_type: "default".into(),
            task: "task".into(),
            label: "label".into(),
        });
        root.record_event(StoreEvent::SubagentResult {
            version: EVENT_VERSION,
            completed_at: "2026-01-01T00:00:10Z".into(),
            id,
            parent_session: identity,
            call_id: Uuid::nil(),
            status: "cancelled".into(),
            result: None,
            sources: vec![],
            origin: Default::default(),
            run_duration: duration,
        });
    }
    root.flush().await;
    drop(root);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let cloned = Store::clone_session(&chats_root, directory.path(), identity, None).unwrap();
    cloned.flush().await;
    let runs = Store::read_subagent_runs(cloned.path()).unwrap();
    let durations: Vec<_> = ids
        .iter()
        .map(|id| runs.iter().find(|run| run.run_id == *id).unwrap().duration)
        .collect();
    assert_eq!(
        durations,
        [
            Some(std::time::Duration::from_secs(10)),
            None,
            Some(std::time::Duration::ZERO),
            Some(std::time::Duration::from_millis(12))
        ]
    );
}

#[tokio::test]
async fn last_use_takes_the_latest_top_level_timestamp_by_instant_not_line_order() {
    let (_directory, _chats_root, _identity, path, _bytes) = super::archive::fixture().await;
    let mut metadata = Store::read_session_meta(&path).unwrap().unwrap();
    metadata.created_at = "2020-01-01T00:00:00Z".into();
    let header = serde_json::to_string(&StoreEvent::Meta(metadata.clone())).unwrap();
    let derive = |events: &[serde_json::Value]| {
        let mut content = format!("{header}\n");
        for event in events {
            content.push_str(&serde_json::to_string(event).unwrap());
            content.push('\n');
        }
        crate::store::replay::last_used_at(content.as_bytes(), &metadata, &path)
    };
    for field in [
        "timestamp",
        "created_at",
        "changed_at",
        "completed_at",
        "compacted_at",
    ] {
        let mut event = serde_json::json!({"type": "future_event"});
        event[field] = serde_json::json!("2026-01-09T08:30:00Z");
        assert_eq!(derive(&[event]).unwrap(), "2026-01-09T08:30:00Z", "{field}");
    }
    assert_eq!(
        derive(&[
            serde_json::json!({"timestamp": "2026-01-09T10:00:00+02:00"}),
            serde_json::json!({"created_at": "2026-01-09T08:30:00Z"}),
            serde_json::json!({"changed_at": "2026-01-09T08:00:00Z"}),
            serde_json::json!({"completed_at": "2026-01-09T11:00:00+02:00"}),
            serde_json::json!({"compacted_at": "2026-01-09T08:59:59Z"}),
        ])
        .unwrap(),
        "2026-01-09T11:00:00+02:00"
    );
    for event in [
        serde_json::json!({"type": "message", "message": {"content": "2099-01-01T00:00:00Z", "timestamp": "2099-01-01T00:00:00Z"}}),
        serde_json::json!({"type": "message", "timestamp": ""}),
        serde_json::json!({"type": "model_projection", "projection": {}}),
        serde_json::json!({"timestamp": "2019-12-31T23:00:00-01:00"}),
    ] {
        assert_eq!(derive(&[event]).unwrap(), metadata.created_at);
    }
    for invalid in [
        serde_json::json!({"timestamp": "invalid"}),
        serde_json::json!({"changed_at": 42}),
    ] {
        assert!(derive(&[invalid]).is_err());
    }
}

#[tokio::test]
async fn leap_second_activity_is_compared_at_the_last_nanosecond() {
    let (directory, chats_root, _, path, _) = super::archive::fixture().await;
    let mut metadata = Store::read_session_meta(&path).unwrap().unwrap();
    metadata.created_at = "2016-12-31T23:59:59.999999999Z".into();
    let header = serde_json::to_string(&StoreEvent::Meta(metadata)).unwrap();
    std::fs::write(
        &path,
        format!(
            "{header}\n{{\"type\":\"future_event\",\"timestamp\":\"2016-12-31T23:59:60.5Z\"}}\n"
        ),
    )
    .unwrap();

    let summaries = Store::list_sessions(&chats_root, &project_key(directory.path())).unwrap();
    assert_eq!(summaries[0].last_used_at, "2016-12-31T23:59:59.999999999Z");
}

#[tokio::test]
async fn invalid_activity_timestamps_are_diagnosed_and_block_age_based_deletion() {
    let (directory, chats_root, _, path, _) = super::archive::fixture().await;
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend_from_slice(b"{\"type\":\"future_event\",\"timestamp\":\"invalid\"}\n");
    std::fs::write(&path, &bytes).unwrap();
    let key = project_key(directory.path());
    let (summaries, diagnostics) =
        Store::list_sessions_with_diagnostics(&chats_root, &key).unwrap();
    assert!(summaries.is_empty());
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("invalid activity timestamp in 'timestamp'"));
    let report = Store::maintain_sessions(
        &chats_root,
        &key,
        &crate::store::SessionSelection::Before(time::OffsetDateTime::now_utc()),
        crate::store::MaintenanceAction::Delete,
        false,
    )
    .unwrap();
    assert_eq!(report.failures.len(), 2);
    assert!(report.paths.is_empty());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[tokio::test]
async fn read_only_listing_never_mutates_a_file_with_a_corrupt_tail() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let session_id = Uuid::new_v4();
    {
        let store = Store::create(
            &chats_root,
            temp.path(),
            session_id,
            "openrouter",
            "gpt-4o",
            None,
        )
        .expect("store created");
        store.record_message(&user_message("only turn"));
        store.flush().await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let path = session_path(&chats_root, &project_key(temp.path()), session_id);
    let mut corrupted = std::fs::read_to_string(&path).expect("read");
    corrupted.push_str("{\"type\":\"mes");
    std::fs::write(&path, &corrupted).expect("write corrupt tail");
    let before = std::fs::read_to_string(&path).expect("read");

    let summaries =
        Store::list_sessions(&chats_root, &project_key(temp.path())).expect("listing succeeds");
    let messages = Store::read_messages(&path).expect("messages readable");

    assert_eq!(summaries.len(), 1);
    assert_eq!(messages.len(), 1, "corrupt tail skipped in memory");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        before,
        "a pure read must never mutate the session file"
    );
}

#[tokio::test]
async fn list_sessions_returns_newest_first_and_skips_headerless_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let key = project_key(temp.path());

    let older = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("older session");
    older.record_message(&user_message("older question"));
    older.record_message(&assistant_message("older reply"));
    older.flush().await;
    let newer = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        None,
    )
    .expect("newer session");
    newer.record_message(&user_message("newer question"));
    newer.record_message(&assistant_message("newer reply"));
    newer.flush().await;
    // Force a deterministic ordering independent of the one-second
    // timestamp resolution.
    rewrite_meta_created_at(older.path(), "2020-01-01T00:00:00Z");
    rewrite_meta_created_at(newer.path(), "2030-01-01T00:00:00Z");
    std::fs::write(
        project_directory(&chats_root, &key).join("garbage.jsonl"),
        "not json at all\n",
    )
    .expect("write garbage file");

    let summaries = Store::list_sessions(&chats_root, &key).expect("listing succeeds");

    assert_eq!(summaries.len(), 2, "unreadable file skipped: {summaries:?}");
    assert_eq!(summaries[0].session_id, newer.session_id());
    assert_eq!(summaries[0].title, "");
    assert_eq!(summaries[0].provider_connection, "ollama");
    assert_eq!(summaries[0].model, "llama3");
    assert_eq!(summaries[1].session_id, older.session_id());
}

#[tokio::test]
async fn past_explicit_user_messages_are_deduplicated_and_skip_current_and_subagents() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");

    let older = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("older session");
    older.record_message(&user_message("older prompt"));
    older.record_message(&user_message("duplicate prompt"));
    older.record_message(&user_message("older tail"));
    older.record_message(&Message::User {
        content: "implicit note".to_string(),
        kind: UserMessageKind::ImplicitToolNote,
    });
    older.flush().await;

    let newer = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("newer session");
    newer.record_message(&user_message("newer head"));
    newer.record_message(&user_message("duplicate prompt"));
    newer.record_message(&user_message("newer tail"));
    newer.flush().await;

    let subagent = older
        .write_subagent_transcript_for_run_store(
            Uuid::new_v4(),
            &Default::default(),
            &[user_message("subagent task")],
            &[],
        )
        .await
        .expect("subagent session");
    subagent.flush().await;

    let current = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "openrouter",
        "gpt-4o",
        None,
    )
    .expect("current session");
    current.record_message(&user_message("current prompt"));
    current.flush().await;

    rewrite_meta_created_at(older.path(), "2020-01-01T00:00:00Z");
    rewrite_meta_created_at(newer.path(), "2030-01-01T00:00:00Z");
    rewrite_meta_created_at(current.path(), "2040-01-01T00:00:00Z");

    assert_eq!(
        current
            .read_past_explicit_user_messages(50)
            .expect("history reads"),
        vec![
            "older prompt".to_string(),
            "older tail".to_string(),
            "newer head".to_string(),
            "duplicate prompt".to_string(),
            "newer tail".to_string()
        ]
    );
    assert_eq!(
        current
            .read_past_explicit_user_messages(1)
            .expect("limited history reads"),
        vec!["newer tail".to_string()]
    );
}

#[tokio::test]
async fn list_sessions_of_unknown_project_key_is_empty() {
    let temp = tempfile::tempdir().expect("tempdir");
    let summaries = Store::list_sessions(&temp.path().join("chats"), "deadbeef")
        .expect("listing an unknown project is not an error");
    assert!(summaries.is_empty());
}

#[tokio::test]
async fn read_subagent_runs_pairs_finished_and_orphaned_runs() {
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
    .expect("parent store created");
    let finished_run_id = Uuid::new_v4();
    let finished_call_id = Uuid::new_v4();
    let orphaned_run_id = Uuid::new_v4();
    let orphaned_call_id = Uuid::new_v4();

    store.record_subagent_start(
        finished_run_id,
        finished_call_id,
        "research",
        "find the regression",
        "Find regression",
    );
    store.record_subagent_result(
        finished_run_id,
        finished_call_id,
        "success",
        Some("found it".to_string()),
        vec!["src/agent.rs".to_string()],
        FinishResultOrigin::Agent,
    );
    store.record_subagent_start(
        orphaned_run_id,
        orphaned_call_id,
        "review",
        "review the patch",
        "Review patch",
    );
    store.flush().await;

    let runs = Store::read_subagent_runs(store.path()).expect("subagent records readable");
    assert_eq!(runs.len(), 2);

    let finished = runs
        .iter()
        .find(|run| run.run_id == finished_run_id)
        .expect("finished run present");
    assert_eq!(finished.call_id, finished_call_id);
    assert_eq!(finished.label, "Find regression");
    assert_eq!(finished.status.as_deref(), Some("success"));
    assert_eq!(finished.result.as_deref(), Some("found it"));
    assert_eq!(finished.sources, vec!["src/agent.rs".to_string()]);
    assert!(finished.completed_at.is_some());
    assert_eq!(
        finished.duration, None,
        "result recorded without loop timing"
    );

    let orphaned = runs
        .iter()
        .find(|run| run.run_id == orphaned_run_id)
        .expect("orphaned run present");
    assert_eq!(orphaned.call_id, orphaned_call_id);
    assert_eq!(orphaned.label, "Review patch");
    assert!(orphaned.completed_at.is_none());
    assert!(orphaned.status.is_none());
    assert!(orphaned.result.is_none());
    assert!(orphaned.duration.is_none());
}

#[tokio::test]
async fn read_latest_agent_type_follows_the_last_agent_type_changed_record() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        Some("default"),
    )
    .expect("store created");

    assert_eq!(
        Store::read_latest_agent_type(store.path()).expect("readable"),
        Some("default".to_string()),
        "before any override the header's type is the active one"
    );

    store.record_agent_type_changed("researcher");
    store.flush().await;
    assert_eq!(
        Store::read_latest_agent_type(store.path()).expect("readable"),
        Some("researcher".to_string()),
        "an override supersedes the header without rewriting it"
    );

    store.record_agent_type_changed("default");
    store.flush().await;
    let events = read_events(store.path());
    let StoreEvent::Meta(meta) = &events[0] else {
        panic!("first line must be the meta header")
    };
    assert_eq!(
        meta.agent_type.as_deref(),
        Some("default"),
        "the header still names the type resolved at creation"
    );
    assert_eq!(
        Store::read_latest_agent_type(store.path()).expect("readable"),
        Some("default".to_string()),
        "the last override wins over every earlier one"
    );
}

#[tokio::test]
async fn compaction_events_carry_the_transcript_relative_boundary_for_replay() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        None,
    )
    .expect("store created");
    store.record_message(&user_message("first turn"));
    // The live boundary counts the two rebuilt system prompts; the
    // persisted transcript does not contain them.
    store.record_compaction(&crate::store::CompactionRecord {
        boundary: 5,
        transcript_boundary: Some(3),
        summary: "summarized prefix".into(),
        effect: None,
    });
    store.flush().await;

    let events = read_events(store.path());
    let compaction = events
        .iter()
        .find_map(|event| match event {
            StoreEvent::Compaction {
                boundary,
                transcript_boundary,
                ..
            } => Some((*boundary, *transcript_boundary)),
            _ => None,
        })
        .expect("the compaction event");
    assert_eq!(compaction, (5, Some(3)));

    let state = Store::read_session_state(store.path()).expect("state readable");
    assert_eq!(
        state.compaction.map(|snapshot| snapshot.boundary),
        Some(5),
        "the model-view boundary is unchanged for the context restore"
    );
    assert_eq!(
        state.compaction_transcript_boundary,
        Some(3),
        "replay-only readers get the cut without the system prompts"
    );
    store.record_compaction(&crate::store::CompactionRecord {
        boundary: 4,
        transcript_boundary: Some(4),
        summary: "newer prefix after fewer rebuilt systems".into(),
        effect: None,
    });
    store.record_compaction(&crate::store::CompactionRecord {
        boundary: 9,
        transcript_boundary: Some(3),
        summary: "stale prefix with more rebuilt systems".into(),
        effect: None,
    });
    store.flush().await;
    let state = Store::read_session_state(store.path()).expect("new state readable");
    assert_eq!(state.compaction_transcript_boundary, Some(4));
    let snapshot = state.compaction.expect("latest snapshot");
    assert_eq!(snapshot.boundary, 4);
    assert_eq!(snapshot.summary, "newer prefix after fewer rebuilt systems");
}

#[tokio::test]
async fn resumed_interrupted_batch_compaction_marker_precedes_the_retained_turn() {
    use crate::agent::{compaction::CompactionSnapshot, Context};
    use crate::tui_reducer_state::{AppState, ChatEntry};

    let directory = tempfile::tempdir().expect("directory");
    let store = Store::create(
        &directory.path().join("chats"),
        directory.path(),
        Uuid::new_v4(),
        "mock",
        "model",
        None,
    )
    .expect("store");
    let completed = Uuid::new_v4();
    let interrupted = Uuid::new_v4();
    store.record_message(&user_message("first task"));
    store.record_message(&Message::Assistant {
        content: String::new(),
        status: AssistantStatus::Complete,
        tool_calls: [completed, interrupted]
            .into_iter()
            .map(|id| ToolCallRequest {
                id,
                name: "read".into(),
                arguments: serde_json::Value::Null,
                persisted_title_arguments: vec![],
            })
            .collect(),
    });
    store.record_message(&Message::User {
        content: crate::prompt::format_prompt_block(
            crate::prompt::PromptBlockKind::HarnessNotice,
            "Harness notice; not from the user.\ncompleted subagent",
        ),
        kind: UserMessageKind::ImplicitToolNote,
    });
    store.record_message(&Message::ToolError {
        id: completed,
        name: "read".into(),
        error: "completed".into(),
        display_error: None,
        duration: std::time::Duration::ZERO,
        duration_measured: false,
        content_sections: vec![],
    });
    store.flush().await;

    let mut resumed = Context::new();
    resumed.set_store(store.clone());
    let early_boundary = resumed.messages().len();
    resumed.push_user("second task".into());
    resumed.record_compaction(early_boundary, "first summary", None);
    assert!(resumed.set_compaction(CompactionSnapshot {
        boundary: early_boundary,
        summary: "first summary".into(),
    }));
    store.flush().await;
    let early_state = Store::read_session_state(store.path()).expect("first snapshot");
    assert_eq!(early_state.compaction_transcript_boundary, Some(5));
    assert_eq!(early_state.replay_compaction_boundary(), Some(4));
    resumed.push_assistant("second answer".into(), AssistantStatus::Complete);
    let boundary = resumed.messages().len();
    resumed.push_user("retained task".into());
    resumed.record_compaction(boundary, "summary", None);
    assert!(resumed.set_compaction(CompactionSnapshot {
        boundary,
        summary: "summary".into(),
    }));
    store.flush().await;
    let before = std::fs::read(store.path()).expect("transcript");
    let state = Store::read_session_state(store.path()).expect("replay");
    assert_eq!(state.compaction_transcript_boundary, Some(7));
    assert_eq!(state.replay_compaction_boundary(), Some(6));
    assert_eq!(state.messages.len(), 7);
    let mut tui = AppState::new();
    tui.replay_messages(
        &state.messages,
        &[],
        state.replay_compaction_boundary(),
        &state.model_changes,
    );
    let marker = tui
        .chat_entries
        .iter()
        .position(|entry| matches!(entry, ChatEntry::CompactionMarker { .. }))
        .expect("compaction marker");
    assert!(matches!(
        tui.chat_entries.get(marker + 1),
        Some(ChatEntry::UserMessage { text, .. }) if text == "retained task"
    ));
    assert_eq!(std::fs::read(store.path()).expect("transcript"), before);
    let mut again = Context::new();
    again.set_store(store.clone());
    assert_eq!(
        again.compaction().expect("summary restored").boundary,
        boundary
    );
    assert_eq!(again.model_messages(), resumed.model_messages());
}

#[test]
fn replay_boundary_survives_repeated_interruptions_notices_and_projections() {
    use crate::agent::{compaction::CompactionSnapshot, Context};

    crate::test_support::run_locked(async {
        let directory = tempfile::tempdir().expect("directory");
        let store = Store::create(
            &directory.path().join("chats"),
            directory.path(),
            Uuid::new_v4(),
            "mock",
            "model",
            None,
        )
        .expect("store");
        let mut first = Context::new();
        first.set_store(store.clone());
        let spawn_call = Uuid::new_v4();
        first.push_user("initial task".into());
        first.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            vec![ToolCallRequest {
                id: spawn_call,
                name: "spawn_subagent".into(),
                arguments: serde_json::Value::Null,
                persisted_title_arguments: vec![],
            }],
        );
        for text in ["first notice", "second notice"] {
            store.record_message(&Message::User {
                content: crate::prompt::format_prompt_block(
                    crate::prompt::PromptBlockKind::HarnessNotice,
                    &format!("Harness notice; not from the user.\n{text}"),
                ),
                kind: UserMessageKind::ImplicitToolNote,
            });
        }
        store.flush().await;
        let first_bytes = std::fs::read(store.path()).expect("first transcript");

        let mut second = Context::new();
        second.set_store(store.clone());
        assert!(second.messages().iter().any(|message| matches!(
            message,
            Message::ToolError { id, error, .. }
                if *id == spawn_call && error.contains("may have started")
        )));
        assert_eq!(std::fs::read(store.path()).unwrap(), first_bytes);
        second.push_user("second task".into());
        second.push_assistant_tool_call(
            String::new(),
            AssistantStatus::Complete,
            vec![ToolCallRequest {
                id: Uuid::new_v4(),
                name: "read".into(),
                arguments: serde_json::Value::Null,
                persisted_title_arguments: vec![],
            }],
        );
        store.record_message(&Message::User {
            content: crate::prompt::format_prompt_block(
                crate::prompt::PromptBlockKind::HarnessNotice,
                "Harness notice; not from the user.\nthird notice",
            ),
            kind: UserMessageKind::ImplicitToolNote,
        });
        store.flush().await;
        let second_bytes = std::fs::read(store.path()).expect("second transcript");

        let mut third = Context::new();
        third.set_store(store.clone());
        assert_eq!(std::fs::read(store.path()).unwrap(), second_bytes);
        third.push_user("third task".into());
        third.push_async_harness_notice("full projected notice".into());
        let boundary = third.messages().len();
        third.push_user("retained task".into());
        third.record_compaction(boundary, "summary", None);
        assert!(third.set_compaction(CompactionSnapshot {
            boundary,
            summary: "summary".into(),
        }));
        store.record_model_projection(crate::agent::compaction::ModelProjectionSnapshot {
            projection_revision: 1,
            transcript_start: 11,
            message_overrides: vec![],
            summary_override: None,
            handoff: None,
            anchor: None,
        });
        store.flush().await;
        let final_bytes = std::fs::read(store.path()).expect("final transcript");
        let state = Store::read_session_state(store.path()).expect("state");
        assert_eq!(state.compaction_transcript_boundary, Some(11));
        assert_eq!(state.replay_compaction_boundary(), Some(9));
        assert!(
            matches!(&state.messages[9], Message::User { content, .. } if content == "retained task")
        );
        assert!(state.model_projection.is_some());
        assert_eq!(std::fs::read(store.path()).unwrap(), final_bytes);
        let mut final_context = Context::new();
        final_context.set_store(store.clone());
        assert_eq!(final_context.compaction().unwrap().boundary, boundary);
        assert_eq!(final_context.model_messages(), third.model_messages());
        assert_eq!(std::fs::read(store.path()).unwrap(), final_bytes);
    });
}

#[tokio::test]
async fn replay_boundary_is_not_shifted_by_a_batch_interrupted_after_the_snapshot() {
    use crate::agent::{compaction::CompactionSnapshot, Context};

    let directory = tempfile::tempdir().expect("directory");
    let store = Store::create(
        &directory.path().join("chats"),
        directory.path(),
        Uuid::new_v4(),
        "mock",
        "model",
        None,
    )
    .expect("store");
    let mut context = Context::new();
    context.set_store(store.clone());
    context.push_user("first task".into());
    context.push_assistant("first answer".into(), AssistantStatus::Complete);
    let boundary = context.messages().len();
    context.push_user("retained task".into());
    context.record_compaction(boundary, "first summary", None);
    assert!(context.set_compaction(CompactionSnapshot {
        boundary,
        summary: "first summary".into(),
    }));
    context.push_assistant_tool_call(
        String::new(),
        AssistantStatus::Complete,
        vec![ToolCallRequest {
            id: Uuid::new_v4(),
            name: "read".into(),
            arguments: serde_json::Value::Null,
            persisted_title_arguments: vec![],
        }],
    );
    store.flush().await;
    let state = Store::read_session_state(store.path()).expect("state");
    assert_eq!(state.compaction_transcript_boundary, Some(2));
    assert_eq!(state.replay_compaction_boundary(), Some(2));
    assert!(
        matches!(&state.messages[2], Message::User { content, .. } if content == "retained task")
    );
}

#[tokio::test]
async fn replay_boundary_handles_legacy_empty_and_hidden_tails() {
    let directory = tempfile::tempdir().expect("directory");
    let store = Store::create(
        &directory.path().join("chats"),
        directory.path(),
        Uuid::new_v4(),
        "mock",
        "model",
        None,
    )
    .expect("store");
    store.record_message(&user_message("task"));
    store.record_message(&Message::User {
        content: "hidden note".into(),
        kind: UserMessageKind::ImplicitToolNote,
    });
    store.record_compaction(&CompactionRecord {
        boundary: 2,
        transcript_boundary: Some(1),
        summary: "task".into(),
        effect: None,
    });
    store.flush().await;
    let state = Store::read_session_state(store.path()).expect("state");
    assert_eq!(state.replay_compaction_boundary(), Some(2));
    store.record_compaction(&CompactionRecord {
        boundary: 3,
        transcript_boundary: Some(2),
        summary: "whole transcript".into(),
        effect: None,
    });
    store.flush().await;
    let state = Store::read_session_state(store.path()).expect("state");
    assert_eq!(state.replay_compaction_boundary(), Some(2));
    store.record_compaction(&CompactionRecord {
        boundary: 4,
        transcript_boundary: None,
        summary: "legacy".into(),
        effect: None,
    });
    store.flush().await;
    let state = Store::read_session_state(store.path()).expect("state");
    assert_eq!(state.replay_compaction_boundary(), None);
}

#[tokio::test]
async fn compaction_events_round_trip_and_the_latest_snapshot_wins() {
    use crate::agent::compaction::CompactionSnapshot;

    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        None,
    )
    .expect("store created");
    store.record_message(&user_message("first turn"));
    store.record_compaction(&crate::store::CompactionRecord {
        boundary: 3,
        transcript_boundary: Some(3),
        summary: "first summary".into(),
        effect: None,
    });
    store.record_compaction(&crate::store::CompactionRecord {
        boundary: 7,
        transcript_boundary: Some(7),
        summary: "second summary".into(),
        effect: None,
    });
    store.flush().await;

    let events = read_events(store.path());
    let compactions: Vec<(u32, usize, String)> = events
        .iter()
        .filter_map(|event| match event {
            StoreEvent::Compaction {
                version,
                boundary,
                summary,
                ..
            } => Some((*version, *boundary, summary.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        compactions,
        vec![
            (EVENT_VERSION, 3, "first summary".to_string()),
            (EVENT_VERSION, 7, "second summary".to_string()),
        ],
        "each snapshot is appended, in order, with the event version stamped on it"
    );

    let state = Store::read_session_state(store.path()).expect("state readable");
    assert_eq!(
        state.events.len(),
        events.len(),
        "the full event stream comes back for replay and cloning"
    );
    assert_eq!(state.messages, vec![user_message("first turn")]);
    assert_eq!(
        state.compaction,
        Some(CompactionSnapshot {
            boundary: 7,
            summary: "second summary".to_string(),
        }),
        "the newest snapshot supersedes the older one"
    );
}

#[tokio::test]
async fn a_session_written_before_compaction_existed_reads_back_without_a_snapshot() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        None,
    )
    .expect("store created");
    store.record_message(&user_message("legacy turn"));
    store.flush().await;

    let state = Store::read_session_state(store.path()).expect("state readable");
    assert_eq!(state.messages, vec![user_message("legacy turn")]);
    assert!(
        state.compaction.is_none(),
        "a legacy session has no snapshot to restore: {state:?}"
    );
    assert!(!state
        .events
        .iter()
        .any(|event| matches!(event, StoreEvent::Compaction { .. })));
}

#[tokio::test]
async fn reading_a_session_state_never_touches_the_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        None,
    )
    .expect("store created");
    store.record_message(&user_message("turn"));
    store.record_compaction(&crate::store::CompactionRecord {
        boundary: 1,
        transcript_boundary: Some(1),
        summary: "summarized".into(),
        effect: None,
    });
    store.flush().await;
    let path = store.path().to_path_buf();
    let session_id = store.session_id();
    let before = std::fs::read(&path).expect("session file readable");
    // Release the writer lock so the resume below is the process that
    // opens the file, exactly as a later `--conversation-id` run would.
    drop(store);

    // The dropped handle's writer task releases the advisory lock
    // asynchronously, so retry briefly — exactly what a later process
    // would do after the previous one exited.
    let resumed = {
        let mut attempts = 0;
        loop {
            match Store::resume(&chats_root, temp.path(), session_id) {
                Ok(resumed) => break resumed,
                Err(StoreError::SessionLocked { .. }) if attempts < 100 => {
                    attempts += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                Err(error) => panic!("resume succeeds: {error}"),
            }
        }
    };
    resumed.flush().await;
    let state = Store::read_session_state(&path).expect("state readable");
    assert_eq!(state.compaction.map(|snapshot| snapshot.boundary), Some(1));
    drop(resumed);

    let after = std::fs::read(&path).expect("session file readable");
    assert_eq!(
        before, after,
        "a resume plus a state read must not append, rewrite or repair anything"
    );
}

/// Rewrite the `created_at` of a session file's `meta` line so ordering
/// assertions do not depend on wall-clock resolution.
fn rewrite_meta_created_at(path: &Path, created_at: &str) {
    let content = std::fs::read_to_string(path).expect("read");
    let mut lines: Vec<String> = content.lines().map(str::to_string).collect();
    let mut event: serde_json::Value = serde_json::from_str(&lines[0]).expect("meta line is JSON");
    event["created_at"] = serde_json::json!(created_at);
    lines[0] = serde_json::to_string(&event).expect("serialize");
    std::fs::write(path, format!("{}\n", lines.join("\n"))).expect("write");
}

#[tokio::test]
async fn model_changes_are_placed_by_transcript_position_and_skip_repeated_starts() {
    let temp = tempfile::tempdir().expect("temp dir");
    let chats_root = temp.path().join("chats");
    let store = Store::create(
        &chats_root,
        temp.path(),
        Uuid::new_v4(),
        "ollama",
        "llama3",
        None,
    )
    .expect("store created");
    let parameters = crate::store::ModelParameters::default();
    store.record_model_changed("ollama", "llama3", &parameters);
    store.record_message(&user_message("first turn"));
    store.record_model_changed("ollama", "llama3", &parameters);
    store.record_message(&user_message("second turn"));
    store.record_model_changed("openai", "gpt", &parameters);
    store.flush().await;

    let state = Store::read_session_state(store.path()).expect("state readable");
    assert_eq!(state.model_changes.len(), 1);
    assert_eq!(state.model_changes[0].transcript_index, 2);
    assert_eq!(
        state.model_changes[0].notice_text(),
        "Switched to openai/gpt."
    );
}

#[tokio::test]
async fn user_turns_count_only_active_input() {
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
    .expect("session");
    let parent_reply = |summary: Vec<(String, String)>| Message::ToolResult {
        value: crate::agent::ToolResult {
            id: Uuid::new_v4(),
            name: "message_parent".to_string(),
            result: "answer".to_string(),
            attachments: vec![],
            result_section_id: None,
            result_metadata: None,
            result_metadata_schema: None,
            summary,
            content_sections: vec![],
            duration: std::time::Duration::ZERO,
            duration_measured: false,
        },
    };
    let (reply_key, reply_value) = crate::subagent_messaging::PARENT_REPLY_SUMMARY;
    store.record_message(&user_message("task"));
    store.record_message(&Message::User {
        content: "steer".to_string(),
        kind: UserMessageKind::ParentMessage,
    });
    store.record_message(&Message::User {
        content: "hidden notice".to_string(),
        kind: UserMessageKind::ImplicitToolNote,
    });
    store.record_message(&Message::User {
        content: "notice".to_string(),
        kind: UserMessageKind::AgentMessage {
            sender: crate::agent::AgentMessageSender::Parent,
            text: "steer".to_string(),
        },
    });
    store.record_message(&Message::User {
        content: "notice".to_string(),
        kind: UserMessageKind::AgentMessage {
            sender: crate::agent::AgentMessageSender::Subagent {
                run_id: Uuid::new_v4(),
                label: "Reader".to_string(),
            },
            text: "done".to_string(),
        },
    });
    store.record_message(&parent_reply(vec![(
        reply_key.to_string(),
        reply_value.to_string(),
    )]));
    store.record_message(&parent_reply(vec![]));
    store.flush().await;

    let key = project_key(temp.path());
    let summary = Store::list_sessions(&chats_root, &key).unwrap().remove(0);
    assert_eq!(summary.user_turns, 4);

    // Messages without a kind, or with one this build does not know, never count.
    let mut transcript = std::fs::read_to_string(&summary.path).unwrap();
    for message in [
        serde_json::json!({"role": "user", "content": "legacy"}),
        serde_json::json!({"role": "user", "content": "other", "kind": "future_kind"}),
    ] {
        transcript.push_str(&format!(
            "{}\n",
            serde_json::json!({"type": "message", "message": message})
        ));
    }
    std::fs::write(&summary.path, transcript).unwrap();
    let summary = Store::list_sessions(&chats_root, &key).unwrap().remove(0);
    assert_eq!(summary.user_turns, 4);
}

#[tokio::test]
async fn session_summary_counts_board_entries_and_unfinished_ones() {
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
    .expect("session");
    store.record_message(&user_message("task"));
    store.flush().await;
    let key = project_key(temp.path());
    let summary = Store::list_sessions(&chats_root, &key).unwrap().remove(0);
    assert_eq!(
        (summary.board_entry_count, summary.board_unfinished_count),
        (0, 0)
    );

    let mut transcript = std::fs::read_to_string(&summary.path).unwrap();
    let write = |key: &str, status: &str| {
        serde_json::json!({"type": "board_write", "version": 1, "timestamp": "2030-01-01T00:00:00Z",
            "revision": 1, "key": key, "text": "t", "author": "root", "status": status, "claimant": null})
    };
    let delete = serde_json::json!({"type": "board_delete", "version": 1,
        "timestamp": "2030-01-01T00:00:00Z", "revision": 4, "key": "gone", "author": "root"});
    for event in [
        write("a", "open"),
        write("b", "in_progress"),
        write("c", "done"),
        write("gone", "open"),
        delete,
    ] {
        transcript.push_str(&format!("{event}\n"));
    }
    std::fs::write(&summary.path, transcript).unwrap();
    let summary = Store::list_sessions(&chats_root, &key).unwrap().remove(0);
    assert_eq!(
        (summary.board_entry_count, summary.board_unfinished_count),
        (3, 2)
    );
}

#[test]
fn board_events_fold_into_entries_revision_and_totals() {
    let claimant = Uuid::new_v4();
    let write = |revision, key: &str, text: &str, status: &str, claimant: Option<String>| {
        StoreEvent::BoardWrite {
            version: 1,
            timestamp: "2026-01-01T00:00:00.000Z".to_string(),
            revision,
            key: key.to_string(),
            text: text.to_string(),
            author: "root".to_string(),
            status: status.to_string(),
            claimant,
        }
    };
    let events = vec![
        write(1, "plan", "first", "open", None),
        write(
            2,
            "task",
            "claimed",
            "in_progress",
            Some(claimant.to_string()),
        ),
        write(3, "plan", "second", "open", None),
        write(4, "gone", "x", "open", None),
        StoreEvent::BoardDelete {
            version: 1,
            timestamp: "2026-01-01T00:00:01.000Z".to_string(),
            revision: 5,
            key: "gone".to_string(),
            author: "root".to_string(),
        },
        write(6, "bad key", "skipped", "open", None),
    ];
    let board = super::super::replay::board_state_from_events(&events);
    assert_eq!(board.revision(), 5);
    assert_eq!(board.entries().len(), 2);
    assert_eq!(board.entry("plan").unwrap().text, "second");
    assert_eq!(
        board.entry("task").unwrap().claimant,
        Some(crate::agent::blackboard::BoardAuthor::Run(claimant))
    );
    assert_eq!(board.total_bytes(), "second".len() + "claimed".len());
    assert_eq!(board.unfinished_count(), 2);
}
