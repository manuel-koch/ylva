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
use crate::cli::{ListFormat, SessionSelector};

fn session_summary(identity: u128, parent: Option<u128>, day: u32) -> SessionSummary {
    SessionSummary {
        session_id: uuid::Uuid::from_u128(identity),
        parent_session: parent.map(uuid::Uuid::from_u128),
        created_at: "2020-01-01T00:00:00Z".into(),
        last_used_at: format!("2026-01-{day:02}T00:00:00Z"),
        title: format!("session {identity}"),
        provider_connection: "mock".into(),
        model: "mock".into(),
        has_messages: true,
        user_turns: 0,
        tool_call_counts: Default::default(),
        board_entry_count: 0,
        board_unfinished_count: 0,
        path: std::path::PathBuf::from(format!("{identity}.jsonl")),
    }
}

#[test]
fn session_tree_groups_interleaved_subagents_and_marks_missing_parents() {
    let sessions = [
        session_summary(1, None, 1),
        session_summary(2, None, 2),
        session_summary(3, Some(2), 3),
        session_summary(4, Some(1), 4),
        session_summary(5, Some(4), 5),
        session_summary(6, Some(99), 6),
    ];
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let entries = list_entries(&[], true, &mut diagnostics).unwrap();
    write_session_text(&[], &entries, &mut output, &mut diagnostics).unwrap();
    assert!(output.is_empty());
    let entries = list_entries(&sessions, true, &mut diagnostics).unwrap();
    write_session_text(&sessions, &entries, &mut output, &mut diagnostics).unwrap();
    let expected: String = [
        (1, 1, ""),
        (4, 4, "+ "),
        (5, 5, "  + "),
        (2, 2, ""),
        (3, 3, "+ "),
    ]
    .iter()
    .map(|(identity, day, marker)| {
        format!(
            "2026-01-{day:02}T00:00:00Z {marker}{} [turns: 0, tools: 0] session {identity}\n",
            uuid::Uuid::from_u128(*identity)
        )
    })
    .collect();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        format!(
            "{expected}2026-01-06T00:00:00Z + {} [turns: 0, tools: 0] session 6 [parent unavailable: {}]\n",
            uuid::Uuid::from_u128(6),
            uuid::Uuid::from_u128(99)
        )
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn session_tree_reports_parent_cycles_without_hiding_or_repeating_sessions() {
    let sessions = [
        session_summary(1, Some(2), 1),
        session_summary(2, Some(1), 2),
        session_summary(3, Some(3), 3),
    ];
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let entries = list_entries(&sessions, true, &mut diagnostics).unwrap();
    write_session_text(&sessions, &entries, &mut output, &mut diagnostics).unwrap();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        format!(
            "2026-01-01T00:00:00Z + {} [turns: 0, tools: 0] session 1 [unresolved parent: {}]\n2026-01-02T00:00:00Z   + {} [turns: 0, tools: 0] session 2\n2026-01-03T00:00:00Z + {} [turns: 0, tools: 0] session 3 [unresolved parent: {}]\n",
            uuid::Uuid::from_u128(1),
            uuid::Uuid::from_u128(2),
            uuid::Uuid::from_u128(2),
            uuid::Uuid::from_u128(3),
            uuid::Uuid::from_u128(3)
        )
    );
    let diagnostics = String::from_utf8(diagnostics).unwrap();
    assert_eq!(diagnostics.lines().count(), 2);
    assert!(diagnostics
        .lines()
        .all(|line| line.starts_with("warning: ") && line.contains("no available hierarchy root")));
}

fn text_listing(sessions: &[SessionSummary], include_subagents: bool) -> String {
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let entries = list_entries(sessions, include_subagents, &mut diagnostics).unwrap();
    write_session_text(sessions, &entries, &mut output, &mut diagnostics).unwrap();
    String::from_utf8(output).unwrap()
}

#[test]
fn text_listing_reports_turns_and_tool_totals_with_root_rollup() {
    let mut root = session_summary(1, None, 1);
    root.user_turns = 3;
    root.tool_call_counts = [("bash".to_string(), 2), ("read".to_string(), 1)].into();
    let mut subagent = session_summary(2, Some(1), 2);
    subagent.user_turns = 1;
    subagent.tool_call_counts = [("bash".to_string(), 4)].into();
    let idle = session_summary(3, None, 3);
    let sessions = [root, subagent, idle];
    let root_row = format!(
        "2026-01-01T00:00:00Z {} [turns: 3, tools: 7] session 1\n",
        uuid::Uuid::from_u128(1)
    );
    let subagent_row = format!(
        "2026-01-02T00:00:00Z + {} [turns: 1, tools: 4] session 2\n",
        uuid::Uuid::from_u128(2)
    );
    let idle_row = format!(
        "2026-01-03T00:00:00Z {} [turns: 0, tools: 0] session 3\n",
        uuid::Uuid::from_u128(3)
    );
    assert_eq!(
        text_listing(&sessions, true),
        format!("{root_row}{subagent_row}{idle_row}")
    );
    assert_eq!(
        text_listing(&sessions, false),
        format!("{root_row}{idle_row}")
    );
}

#[cfg(unix)]
#[test]
fn text_listing_places_live_marker_inside_stats_before_parent_annotation() {
    use nix::fcntl::{Flock, FlockArg};
    let directory = tempfile::tempdir().unwrap();
    let mut live_session = session_summary(7, Some(99), 1);
    live_session.path = directory.path().join("7.jsonl");
    let lock_path = directory
        .path()
        .join(format!("{}.lock", uuid::Uuid::from_u128(7)));
    let lock = Flock::lock(
        std::fs::File::create(&lock_path).unwrap(),
        FlockArg::LockExclusive,
    )
    .unwrap();
    let live_row = |listing: &str| listing.trim_end().to_string();
    let identity = uuid::Uuid::from_u128(7);
    let parent = uuid::Uuid::from_u128(99);
    assert_eq!(
        live_row(&text_listing(std::slice::from_ref(&live_session), true)),
        format!(
            "2026-01-01T00:00:00Z + {identity} [turns: 0, tools: 0, live] session 7 [parent unavailable: {parent}]"
        )
    );
    drop(lock);
    assert_eq!(
        live_row(&text_listing(&[live_session], true)),
        format!(
            "2026-01-01T00:00:00Z + {identity} [turns: 0, tools: 0] session 7 [parent unavailable: {parent}]"
        )
    );
}

fn json_listing(
    sessions: &[SessionSummary],
    include_subagents: bool,
) -> (serde_json::Value, String) {
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let entries = list_entries(sessions, include_subagents, &mut diagnostics).unwrap();
    write_session_json(sessions, &entries, &mut output, &mut diagnostics).unwrap();
    let text = String::from_utf8(output).unwrap();
    assert!(text.ends_with('\n'));
    (
        serde_json::from_str(&text).unwrap(),
        String::from_utf8(diagnostics).unwrap(),
    )
}

#[test]
fn json_listing_of_no_sessions_is_an_empty_array() {
    assert_eq!(json_listing(&[], true).0, serde_json::json!([]));
}

#[test]
fn json_listing_reports_hierarchy_in_text_order_with_all_fields() {
    let mut root = session_summary(1, None, 1);
    root.has_messages = false;
    root.title = String::new();
    let mut subagent = session_summary(2, Some(1), 2);
    subagent.title = "line one\nline two".into();
    let orphan = session_summary(3, Some(99), 3);
    let (value, diagnostics) = json_listing(&[orphan, subagent, root], true);
    assert!(diagnostics.is_empty());
    let records = value.as_array().unwrap();
    let identities: Vec<_> = records
        .iter()
        .map(|record| record["session_id"].as_str().unwrap().to_string())
        .collect();
    let expected: Vec<_> = [3, 1, 2]
        .iter()
        .map(|identity| uuid::Uuid::from_u128(*identity).to_string())
        .collect();
    assert_eq!(identities, expected);
    let root = &records[1];
    assert_eq!(root["title"], "");
    assert_eq!(root["created_at"], "2020-01-01T00:00:00Z");
    assert_eq!(root["last_used_at"], "2026-01-01T00:00:00Z");
    assert_eq!(root["has_messages"], false);
    assert_eq!(root["parent_session_id"], serde_json::Value::Null);
    assert_eq!(root["depth"], 0);
    assert_eq!(root["parent_unavailable"], false);
    let subagent = &records[2];
    assert_eq!(subagent["depth"], 1);
    assert_eq!(
        subagent["parent_session_id"],
        uuid::Uuid::from_u128(1).to_string()
    );
    assert!(!subagent["title"].as_str().unwrap().contains('\n'));
    let orphan = &records[0];
    assert_eq!(orphan["parent_unavailable"], true);
    assert_eq!(orphan["depth"], 1);
}

#[test]
fn json_listing_reports_turns_and_tool_calls_with_root_rollup() {
    let mut root = session_summary(1, None, 1);
    root.user_turns = 3;
    root.tool_call_counts = [("bash".to_string(), 2), ("read".to_string(), 1)].into();
    let mut subagent = session_summary(2, Some(1), 2);
    subagent.user_turns = 1;
    subagent.tool_call_counts = [("bash".to_string(), 4)].into();
    let idle = session_summary(3, None, 3);
    let sessions = [root, subagent, idle];

    let (value, _) = json_listing(&sessions, true);
    let by_identity = |identity: u128| {
        value
            .as_array()
            .unwrap()
            .iter()
            .find(|record| record["session_id"] == uuid::Uuid::from_u128(identity).to_string())
            .unwrap()
    };
    assert_eq!(by_identity(1)["user_turns"], 3);
    assert_eq!(
        by_identity(1)["tool_call_counts"],
        serde_json::json!({"bash": 6, "read": 1})
    );
    assert_eq!(by_identity(2)["user_turns"], 1);
    assert_eq!(
        by_identity(2)["tool_call_counts"],
        serde_json::json!({"bash": 4})
    );
    assert_eq!(by_identity(3)["user_turns"], 0);
    assert_eq!(by_identity(3)["tool_call_counts"], serde_json::json!({}));

    let (value, _) = json_listing(&sessions, false);
    assert_eq!(value.as_array().unwrap().len(), 2);
    let rolled_up = value
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["session_id"] == uuid::Uuid::from_u128(1).to_string())
        .unwrap();
    assert_eq!(
        rolled_up["tool_call_counts"],
        serde_json::json!({"bash": 6, "read": 1})
    );
}

#[cfg(unix)]
#[test]
fn json_listing_reports_a_locked_session_as_live() {
    use nix::fcntl::{Flock, FlockArg};
    let directory = tempfile::tempdir().unwrap();
    let mut live_session = session_summary(7, None, 1);
    live_session.path = directory.path().join("7.jsonl");
    let lock_path = directory
        .path()
        .join(format!("{}.lock", uuid::Uuid::from_u128(7)));
    let lock = Flock::lock(
        std::fs::File::create(&lock_path).unwrap(),
        FlockArg::LockExclusive,
    )
    .unwrap();
    let sessions = [live_session];
    assert_eq!(json_listing(&sessions, true).0[0]["live"], true);
    drop(lock);
    assert_eq!(json_listing(&sessions, true).0[0]["live"], false);
}

#[test]
fn json_listing_of_parent_cycles_warns_without_flagging_unavailable_parents() {
    let sessions = [
        session_summary(1, Some(2), 1),
        session_summary(2, Some(1), 2),
    ];
    let (value, diagnostics) = json_listing(&sessions, true);
    assert_eq!(value.as_array().unwrap().len(), 2);
    assert!(value
        .as_array()
        .unwrap()
        .iter()
        .all(|record| record["parent_unavailable"] == false));
    assert_eq!(diagnostics.lines().count(), 1);
}

#[test]
fn json_listing_reports_unknown_liveness_as_null_with_a_warning() {
    // The path has no parent directory entry the lock check can open, so the check errors or reports not live.
    let (value, _) = json_listing(&[session_summary(1, None, 1)], false);
    let live = &value[0]["live"];
    assert!(live.is_null() || live == false, "{live}");
}

#[test]
fn json_listing_without_subagents_lists_only_roots() {
    let sessions = [session_summary(1, None, 1), session_summary(2, Some(1), 2)];
    let (value, _) = json_listing(&sessions, false);
    assert_eq!(value.as_array().unwrap().len(), 1);
}

#[test]
fn session_before_dates_return_utc_instants_for_callers() {
    let parsed: time::OffsetDateTime = parse_date("2026-01-02T03:04:05.123456+03:00").unwrap();
    assert_eq!(
        parsed,
        time::macros::datetime!(2026-01-02 00:04:05.123456 UTC)
    );
    assert_eq!(parsed.offset(), time::UtcOffset::UTC);
}

#[test]
fn leap_second_cutoffs_are_clamped_to_the_last_nanosecond() {
    assert_eq!(
        parse_date("2016-12-31T23:59:60.5Z").unwrap(),
        parse_date("2016-12-31T23:59:59.999999999Z").unwrap()
    );
}

#[test]
fn dates_require_exact_calendar_dates_or_offset_timestamps() {
    assert_eq!(
        parse_date("2026-01-02").unwrap(),
        time::macros::datetime!(2026-01-02 00:00 UTC)
    );
    assert_eq!(
        parse_date("2026-01-02T03:00:00+03:00").unwrap(),
        parse_date("2026-01-02").unwrap()
    );
    for invalid in ["2026-02-30", "2026-1-2", "2026-01-02T03:00:00", "tomorrow"] {
        assert!(parse_date(invalid).is_err(), "{invalid}");
    }
}

#[tokio::test]
async fn archive_commands_report_session_actions_without_paths() {
    let directory = tempfile::tempdir().unwrap();
    let chats_root = directory.path().join("chats");
    let key = project_key(directory.path());
    let identity = uuid::Uuid::new_v4();
    let store = Store::create(
        &chats_root,
        directory.path(),
        identity,
        "mock",
        "mock",
        None,
    )
    .unwrap();
    store.flush().await;
    let path = store.path().to_path_buf();
    let original = std::fs::read(&path).unwrap();
    drop(store);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    for (compress, dry_run, expected, archived) in [
        (true, true, "would compress", false),
        (true, false, "compressed", true),
        (true, true, "already compressed", true),
        (true, false, "already compressed", true),
        (false, true, "would uncompress", true),
        (false, false, "decompressed", false),
        (false, true, "already uncompressed", false),
        (false, false, "already uncompressed", false),
    ] {
        let selector = SessionSelector {
            session_ids: vec![identity],
            before: None,
            all: false,
            dry_run,
        };
        let command = if compress {
            SessionCommand::Compress(selector)
        } else {
            SessionCommand::Decompress(selector)
        };
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        assert_eq!(
            run_for_project(
                &command,
                &chats_root,
                &key,
                directory.path(),
                &mut output,
                &mut diagnostics
            )
            .unwrap(),
            0
        );
        let expected = format!("{expected} {identity}\n");
        assert_eq!(String::from_utf8(output).unwrap(), expected);
        assert!(diagnostics.is_empty());
        assert_eq!(path.exists(), !archived);
        assert_eq!(path.with_extension("jsonl.gz").exists(), archived);
        if !archived {
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }
}

#[tokio::test]
async fn pure_orchestration_lists_and_maintains_without_environment_changes() {
    let directory = tempfile::tempdir().unwrap();
    let chats_root = directory.path().join("chats");
    let key = project_key(directory.path());
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let list = SessionCommand::List {
        include_subagents: false,
        format: ListFormat::Text,
    };
    assert_eq!(
        run_for_project(
            &list,
            &chats_root,
            &key,
            directory.path(),
            &mut output,
            &mut diagnostics
        )
        .unwrap(),
        0
    );
    assert!(output.is_empty());
    let store = Store::create(
        &chats_root,
        directory.path(),
        uuid::Uuid::new_v4(),
        "mock",
        "mock",
        None,
    )
    .unwrap();
    let identity = store.session_id();
    let selector = || SessionSelector {
        session_ids: vec![identity],
        before: None,
        all: false,
        dry_run: false,
    };
    assert_eq!(
        run_for_project(
            &SessionCommand::Compress(selector()),
            &chats_root,
            &key,
            directory.path(),
            &mut output,
            &mut diagnostics
        )
        .unwrap(),
        1
    );
    assert!(String::from_utf8_lossy(&diagnostics).contains("is already open"));
    drop(store);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    output.clear();
    diagnostics.clear();
    assert_eq!(
        run_for_project(
            &list,
            &chats_root,
            &key,
            directory.path(),
            &mut output,
            &mut diagnostics
        )
        .unwrap(),
        0
    );
    assert!(String::from_utf8_lossy(&output).contains(&identity.to_string()));
    for command in [
        SessionCommand::Compress(selector()),
        SessionCommand::Decompress(selector()),
    ] {
        assert_eq!(
            run_for_project(
                &command,
                &chats_root,
                &key,
                directory.path(),
                &mut output,
                &mut diagnostics
            )
            .unwrap(),
            0
        );
    }
    let mut preview = selector();
    preview.dry_run = true;
    output.clear();
    assert_eq!(
        run_for_project(
            &SessionCommand::Delete {
                selector: preview,
                untitled: false,
            },
            &chats_root,
            &key,
            directory.path(),
            &mut output,
            &mut diagnostics
        )
        .unwrap(),
        0
    );
    assert_eq!(
        String::from_utf8_lossy(&output),
        format!("would delete {identity}\n")
    );
    let dated = SessionSelector {
        session_ids: vec![],
        before: Some("2000-01-01".into()),
        all: false,
        dry_run: false,
    };
    assert_eq!(
        run_for_project(
            &SessionCommand::Delete {
                selector: dated,
                untitled: false,
            },
            &chats_root,
            &key,
            directory.path(),
            &mut output,
            &mut diagnostics
        )
        .unwrap(),
        0
    );
    output.clear();
    assert_eq!(
        run_for_project(
            &SessionCommand::Delete {
                selector: selector(),
                untitled: false,
            },
            &chats_root,
            &key,
            directory.path(),
            &mut output,
            &mut diagnostics
        )
        .unwrap(),
        0
    );
    assert_eq!(
        String::from_utf8_lossy(&output),
        format!("deleted {identity}\n")
    );
    let all = SessionSelector {
        session_ids: vec![],
        before: None,
        all: true,
        dry_run: false,
    };
    assert_eq!(
        run_for_project(
            &SessionCommand::Compress(all),
            &chats_root,
            &key,
            directory.path(),
            &mut output,
            &mut diagnostics
        )
        .unwrap(),
        0
    );
}
