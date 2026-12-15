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

use uuid::Uuid;

use super::*;

fn key(text: &str) -> BoardKey {
    BoardKey::parse(text).expect("the fixture key is valid")
}

fn set(key_text: &str, text: &str) -> BoardOperation {
    BoardOperation::Set {
        key: key(key_text),
        text: text.to_string(),
    }
}

fn apply(state: &mut BoardState, author: BoardAuthor, operation: BoardOperation) -> BoardChange {
    state
        .apply(author, operation, "2026-01-01T00:00:00.000Z".to_string())
        .expect("the operation is accepted")
}

// ── key validation ───────────────────────────────────────────────────────

#[test]
fn board_key_accepts_letters_digits_underscore_and_dot() {
    for accepted in ["a", "plan.api", "Task_1", "v1.2.3", "_", "."] {
        assert_eq!(BoardKey::parse(accepted).unwrap().as_str(), accepted);
    }
}

#[test]
fn board_key_refuses_empty_and_foreign_characters_naming_the_allowed_format() {
    for refused in [
        "",
        "has space",
        "dash-ed",
        "slash/key",
        "ünïcode",
        "new\nline",
    ] {
        let error = BoardKey::parse(refused).expect_err("the key must be refused");
        let message = error.to_string();
        assert!(message.contains("letters, digits"), "{message}");
        assert!(message.contains("128"), "{message}");
    }
}

#[test]
fn board_key_length_limit_is_128_characters() {
    assert!(BoardKey::parse(&"k".repeat(128)).is_ok());
    assert!(BoardKey::parse(&"k".repeat(129)).is_err());
}

#[test]
fn board_key_is_case_sensitive() {
    let mut state = BoardState::default();
    apply(&mut state, BoardAuthor::Root, set("Plan", "upper"));
    apply(&mut state, BoardAuthor::Root, set("plan", "lower"));
    assert_eq!(state.entries().len(), 2);
}

// ── apply core behavior ──────────────────────────────────────────────────

#[test]
fn set_creates_an_open_entry_with_revision_author_and_timestamp() {
    let mut state = BoardState::default();
    let run_id = Uuid::new_v4();
    let change = apply(&mut state, BoardAuthor::Run(run_id), set("plan", "draft"));

    let entry = state.entry("plan").expect("the entry exists");
    assert_eq!(entry.text, "draft");
    assert_eq!(entry.revision, 1);
    assert_eq!(entry.author, BoardAuthor::Run(run_id));
    assert_eq!(entry.updated_at, "2026-01-01T00:00:00.000Z");
    assert_eq!(entry.status, BoardStatus::Open);
    assert_eq!(entry.claimant, None);
    assert_eq!(change.revision, 1);
    assert_eq!(change.entry.as_ref(), Some(entry));
}

#[test]
fn set_replaces_existing_text_and_bumps_the_revision() {
    let mut state = BoardState::default();
    apply(&mut state, BoardAuthor::Root, set("plan", "one"));
    apply(&mut state, BoardAuthor::Harness, set("plan", "two"));
    let entry = state.entry("plan").unwrap();
    assert_eq!((entry.text.as_str(), entry.revision), ("two", 2));
    assert_eq!(entry.author, BoardAuthor::Harness);
}

#[test]
fn append_extends_the_text_and_bumps_the_revision() {
    let mut state = BoardState::default();
    apply(&mut state, BoardAuthor::Root, set("log", "a"));
    apply(
        &mut state,
        BoardAuthor::Root,
        BoardOperation::Append {
            key: key("log"),
            text: "b".to_string(),
        },
    );
    let entry = state.entry("log").unwrap();
    assert_eq!((entry.text.as_str(), entry.revision), ("a\n\nb", 2));
}

#[test]
fn append_separates_writes_with_one_blank_line_only() {
    let mut state = BoardState::default();
    apply(&mut state, BoardAuthor::Root, set("log", "a\n"));
    for text in ["b\n\n", "c"] {
        apply(
            &mut state,
            BoardAuthor::Root,
            BoardOperation::Append {
                key: key("log"),
                text: text.to_string(),
            },
        );
    }
    assert_eq!(state.entry("log").unwrap().text, "a\n\nb\n\nc");
}

#[test]
fn append_to_a_missing_key_creates_the_entry() {
    let mut state = BoardState::default();
    apply(
        &mut state,
        BoardAuthor::Root,
        BoardOperation::Append {
            key: key("log"),
            text: "first".to_string(),
        },
    );
    assert_eq!(state.entry("log").unwrap().text, "first");
}

#[test]
fn set_if_absent_creates_then_refuses_naming_the_holder() {
    let mut state = BoardState::default();
    let holder = Uuid::new_v4();
    let operation = |text: &str| BoardOperation::SetIfAbsent {
        key: key("lock"),
        text: text.to_string(),
    };
    apply(&mut state, BoardAuthor::Run(holder), operation("mine"));

    let error = state
        .apply(
            BoardAuthor::Root,
            operation("theirs"),
            "2026-01-01T00:00:01.000Z".to_string(),
        )
        .expect_err("the second creation must be refused");
    assert!(error.to_string().contains(&holder.to_string()), "{error}");
    assert_eq!(state.entry("lock").unwrap().text, "mine");
    assert_eq!(state.revision(), 1);
}

#[test]
fn delete_removes_the_entry_and_bumps_the_revision() {
    let mut state = BoardState::default();
    apply(&mut state, BoardAuthor::Root, set("plan", "x"));
    let change = apply(
        &mut state,
        BoardAuthor::Root,
        BoardOperation::Delete { key: key("plan") },
    );
    assert!(state.entry("plan").is_none());
    assert_eq!(change.revision, 2);
    assert!(change.entry.is_none());
    assert_eq!(state.total_bytes(), 0);
}

#[test]
fn delete_of_a_missing_key_is_refused_without_a_revision() {
    let mut state = BoardState::default();
    let error = state
        .apply(
            BoardAuthor::Root,
            BoardOperation::Delete { key: key("none") },
            String::new(),
        )
        .expect_err("a missing key cannot be deleted");
    assert!(error.to_string().contains("none"), "{error}");
    assert_eq!(state.revision(), 0);
}

#[test]
fn the_revision_counter_is_shared_by_all_keys() {
    let mut state = BoardState::default();
    apply(&mut state, BoardAuthor::Root, set("a", "1"));
    apply(&mut state, BoardAuthor::Root, set("b", "1"));
    apply(&mut state, BoardAuthor::Root, set("a", "2"));
    assert_eq!(state.entry("a").unwrap().revision, 3);
    assert_eq!(state.entry("b").unwrap().revision, 2);
    assert_eq!(state.revision(), 3);
}

// ── caps ─────────────────────────────────────────────────────────────────

fn refused(state: &mut BoardState, operation: BoardOperation) -> String {
    state
        .apply(BoardAuthor::Root, operation, String::new())
        .expect_err("the operation must be refused")
        .to_string()
}

#[test]
fn entry_text_is_capped_at_8_kib_in_utf8_bytes_and_never_truncated() {
    let mut state = BoardState::default();
    apply(
        &mut state,
        BoardAuthor::Root,
        set("exact", &"x".repeat(MAX_ENTRY_TEXT_BYTES)),
    );
    let message = refused(
        &mut state,
        set("over", &"x".repeat(MAX_ENTRY_TEXT_BYTES + 1)),
    );
    assert!(message.contains("8192"), "{message}");
    assert!(state.entry("over").is_none());
    // Multi-byte characters count by bytes.
    refused(
        &mut state,
        set("wide", &"é".repeat(MAX_ENTRY_TEXT_BYTES / 2 + 1)),
    );
}

#[test]
fn append_beyond_the_entry_cap_is_refused_and_changes_nothing() {
    let mut state = BoardState::default();
    apply(
        &mut state,
        BoardAuthor::Root,
        set("log", &"x".repeat(MAX_ENTRY_TEXT_BYTES)),
    );
    let message = refused(
        &mut state,
        BoardOperation::Append {
            key: key("log"),
            text: "y".to_string(),
        },
    );
    assert!(message.contains("8192"), "{message}");
    assert_eq!(state.entry("log").unwrap().text.len(), MAX_ENTRY_TEXT_BYTES);
    assert_eq!(state.revision(), 1);
}

#[test]
fn entry_count_is_capped_at_64_but_existing_keys_stay_writable() {
    let mut state = BoardState::default();
    for index in 0..MAX_ENTRY_COUNT {
        apply(
            &mut state,
            BoardAuthor::Root,
            set(&format!("k{index}"), "x"),
        );
    }
    let message = refused(&mut state, set("one_more", "x"));
    assert!(message.contains("64"), "{message}");
    apply(&mut state, BoardAuthor::Root, set("k0", "updated"));
}

#[test]
fn total_size_is_capped_at_128_kib_naming_the_cap() {
    let mut state = BoardState::default();
    let full_entries = MAX_TOTAL_BYTES / MAX_ENTRY_TEXT_BYTES;
    for index in 0..full_entries {
        apply(
            &mut state,
            BoardAuthor::Root,
            set(&format!("k{index}"), &"x".repeat(MAX_ENTRY_TEXT_BYTES)),
        );
    }
    assert_eq!(state.total_bytes(), MAX_TOTAL_BYTES);
    let message = refused(&mut state, set("extra", "x"));
    assert!(message.contains("131072"), "{message}");
}

// ── handle ───────────────────────────────────────────────────────────────

#[test]
fn blackboard_clones_share_state_and_signal_the_new_revision() {
    let board = Blackboard::default();
    let clone = board.clone();
    let mut receiver = board.subscribe();
    clone
        .apply(BoardAuthor::Root, set("plan", "x"))
        .expect("accepted");
    assert_eq!(board.revision(), 1);
    assert_eq!(board.snapshot().len(), 1);
    assert_eq!(*receiver.borrow_and_update(), 1);
}

#[test]
fn blackboard_refusal_does_not_signal() {
    let board = Blackboard::default();
    let receiver = board.subscribe();
    board
        .apply(
            BoardAuthor::Root,
            set("big", &"x".repeat(MAX_ENTRY_TEXT_BYTES + 1)),
        )
        .expect_err("refused");
    assert!(!receiver.has_changed().unwrap());
}

// ── display excerpt ──────────────────────────────────────────────────────

#[test]
fn excerpt_keeps_short_text_unchanged() {
    assert_eq!(board_excerpt("**bold** text"), "**bold** text");
    let exact = "a".repeat(EXCERPT_MAX_CHARS);
    assert_eq!(board_excerpt(&exact), exact);
}

#[test]
fn excerpt_is_at_most_120_characters_including_the_ellipsis() {
    let excerpt = board_excerpt(&"a".repeat(EXCERPT_MAX_CHARS + 1));
    assert_eq!(excerpt.chars().count(), EXCERPT_MAX_CHARS);
    assert!(excerpt.ends_with('…'));
    assert!(excerpt.starts_with(&"a".repeat(EXCERPT_MAX_CHARS - 1)));
}

#[test]
fn excerpt_cuts_on_character_boundaries() {
    let excerpt = board_excerpt(&"é".repeat(EXCERPT_MAX_CHARS + 5));
    assert_eq!(excerpt, format!("{}…", "é".repeat(EXCERPT_MAX_CHARS - 1)));
}

#[test]
fn excerpt_keeps_raw_markdown_syntax() {
    assert_eq!(board_excerpt("# Title\n`code`"), "# Title\n`code`");
}

// ── read selection ───────────────────────────────────────────────────────

fn populated_board() -> Blackboard {
    let board = Blackboard::default();
    for (key_text, text) in [
        ("plan.api", "a"),
        ("plan.ui", "b"),
        ("note.misc", "c"),
        ("planning", "d"),
    ] {
        board
            .apply(BoardAuthor::Root, set(key_text, text))
            .expect("accepted");
    }
    board
}

fn read_keys(result: &BoardReadResult) -> Vec<&str> {
    result
        .entries
        .iter()
        .map(|entry| entry.key.as_str())
        .collect()
}

#[test]
fn read_without_selector_returns_all_entries_ordered_by_key_with_the_revision() {
    let result = populated_board().read(&BoardReadSelection::default());
    assert_eq!(result.revision, 4);
    assert_eq!(
        read_keys(&result),
        ["note.misc", "plan.api", "plan.ui", "planning"]
    );
}

#[test]
fn read_by_key_returns_only_that_entry_and_nothing_for_a_missing_key() {
    let board = populated_board();
    let selection = |key: &str| BoardReadSelection {
        key: Some(key.to_string()),
        ..Default::default()
    };
    assert_eq!(read_keys(&board.read(&selection("plan.ui"))), ["plan.ui"]);
    assert!(board.read(&selection("plan")).entries.is_empty());
}

#[test]
fn read_by_prefix_matches_the_literal_string() {
    let board = populated_board();
    let result = board.read(&BoardReadSelection {
        prefix: Some("plan.".to_string()),
        ..Default::default()
    });
    assert_eq!(read_keys(&result), ["plan.api", "plan.ui"]);
    let regex_like = board.read(&BoardReadSelection {
        prefix: Some("plan.*".to_string()),
        ..Default::default()
    });
    assert!(regex_like.entries.is_empty());
}

#[test]
fn read_since_revision_returns_only_entries_changed_after_it() {
    let board = populated_board();
    board
        .apply(BoardAuthor::Root, set("plan.api", "changed"))
        .expect("accepted");
    let result = board.read(&BoardReadSelection {
        since_revision: Some(3),
        ..Default::default()
    });
    assert_eq!(result.revision, 5);
    assert_eq!(read_keys(&result), ["plan.api", "planning"]);
}

#[test]
fn read_never_reports_deleted_entries() {
    let board = populated_board();
    board
        .apply(
            BoardAuthor::Root,
            BoardOperation::Delete {
                key: key("plan.ui"),
            },
        )
        .expect("accepted");
    let result = board.read(&BoardReadSelection {
        since_revision: Some(0),
        ..Default::default()
    });
    assert_eq!(result.revision, 5);
    assert!(!read_keys(&result).contains(&"plan.ui"));
}

// ── concurrency ──────────────────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_set_if_absent_yields_exactly_one_success() {
    let board = Blackboard::default();
    let tasks: Vec<_> = (0..32)
        .map(|_| {
            let board = board.clone();
            let author = BoardAuthor::Run(Uuid::new_v4());
            tokio::spawn(async move {
                board.apply(
                    author,
                    BoardOperation::SetIfAbsent {
                        key: key("claim"),
                        text: "mine".to_string(),
                    },
                )
            })
        })
        .collect();
    let mut accepted = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(_) => accepted += 1,
            Err(error) => assert!(matches!(error, BoardError::KeyExists { .. })),
        }
    }
    assert_eq!(accepted, 1);
    assert_eq!(board.revision(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writes_to_one_key_have_totally_ordered_revisions_and_none_are_lost() {
    let board = Blackboard::default();
    let tasks: Vec<_> = (0..50)
        .map(|index| {
            let board = board.clone();
            tokio::spawn(async move {
                board
                    .apply(BoardAuthor::Root, set("shared", &index.to_string()))
                    .expect("accepted")
                    .revision
            })
        })
        .collect();
    let mut revisions = Vec::new();
    for task in tasks {
        revisions.push(task.await.unwrap());
    }
    revisions.sort_unstable();
    assert_eq!(revisions, (1..=50).collect::<Vec<u64>>());
    assert_eq!(board.snapshot()[0].revision, 50);
}

// ── change observer ──────────────────────────────────────────────────────

#[derive(Default)]
struct RecordingObserver {
    changes: Mutex<Vec<BoardChange>>,
}

impl BoardObserver for RecordingObserver {
    fn board_changed(&self, change: &BoardChange) {
        self.changes.lock().unwrap().push(change.clone());
    }
}

#[test]
fn observer_sees_every_accepted_write_and_delete_but_no_refusal() {
    let board = Blackboard::default();
    let observer = Arc::new(RecordingObserver::default());
    board.set_observer(observer.clone());
    let run = BoardAuthor::Run(Uuid::new_v4());
    board.apply(run, set("plan", "x")).expect("accepted");
    board
        .apply(
            run,
            BoardOperation::SetIfAbsent {
                key: key("plan"),
                text: "y".to_string(),
            },
        )
        .expect_err("refused");
    board
        .apply(
            BoardAuthor::Root,
            set("big", &"x".repeat(MAX_ENTRY_TEXT_BYTES + 1)),
        )
        .expect_err("refused");
    board
        .apply(
            BoardAuthor::Root,
            BoardOperation::Delete { key: key("plan") },
        )
        .expect("accepted");
    let changes = observer.changes.lock().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].author, run);
    assert_eq!(changes[0].revision, 1);
    assert!(changes[0].entry.is_some());
    assert_eq!(changes[1].author, BoardAuthor::Root);
    assert_eq!(changes[1].revision, 2);
    assert!(changes[1].entry.is_none());
    assert!(!changes[1].timestamp.is_empty());
}

// ── publisher ────────────────────────────────────────────────────────────

#[tokio::test]
async fn publisher_sends_a_display_update_and_a_store_event_per_accepted_change() {
    let chats_root = tempfile::tempdir().unwrap();
    let store = crate::store::Store::create(
        chats_root.path(),
        std::path::Path::new("/home/user/project"),
        Uuid::new_v4(),
        "provider",
        "model",
        None,
    )
    .unwrap();
    let (ui_sender, mut ui_receiver) = tokio::sync::mpsc::channel(8);
    let board = Blackboard::default();
    board.set_observer(Arc::new(BoardPublisher::new(
        ui_sender,
        Arc::new(Mutex::new(Some(store.clone()))),
    )));
    board
        .apply(BoardAuthor::Root, set("plan", "**x**"))
        .unwrap();
    board
        .apply(
            BoardAuthor::Root,
            set("big", &"x".repeat(MAX_ENTRY_TEXT_BYTES + 1)),
        )
        .expect_err("refused");
    board
        .apply(
            BoardAuthor::Root,
            BoardOperation::Delete { key: key("plan") },
        )
        .unwrap();
    store.flush().await;

    let crate::agent::UiUpdate::BoardChange {
        key,
        revision,
        deleted,
        text,
        ..
    } = ui_receiver.try_recv().unwrap()
    else {
        panic!("expected a board change");
    };
    assert_eq!(
        (key.as_str(), revision, deleted, text.as_str()),
        ("plan", 1, false, "**x**")
    );
    assert!(matches!(
        ui_receiver.try_recv().unwrap(),
        crate::agent::UiUpdate::BoardChange {
            deleted: true,
            revision: 2,
            ..
        }
    ));
    assert!(ui_receiver.try_recv().is_err());
    let events = crate::store::Store::read_events(store.path()).unwrap();
    let board_events: Vec<_> = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                crate::store::StoreEvent::BoardWrite { .. }
                    | crate::store::StoreEvent::BoardDelete { .. }
            )
        })
        .collect();
    assert_eq!(board_events.len(), 2);
}

// ── status, claims and run ends ──────────────────────────────────────────

fn apply_status(
    state: &mut BoardState,
    author: BoardAuthor,
    operation: BoardOperation,
    status: BoardStatus,
) -> Result<BoardChange, BoardError> {
    state.apply_with_status(
        author,
        operation,
        Some(status),
        "2026-01-01T00:00:00.000Z".to_string(),
    )
}

fn change_status(key_text: &str) -> BoardOperation {
    BoardOperation::ChangeStatus { key: key(key_text) }
}

/// A board holding an open entry `task`, plus a claimant run and another run.
fn board_with_open_task() -> (BoardState, Uuid, Uuid) {
    let mut state = BoardState::default();
    apply(&mut state, BoardAuthor::Root, set("task", "do it"));
    (state, Uuid::new_v4(), Uuid::new_v4())
}

fn claimed_board() -> (BoardState, Uuid, Uuid) {
    let (mut state, claimant, other) = board_with_open_task();
    apply_status(
        &mut state,
        BoardAuthor::Run(claimant),
        change_status("task"),
        BoardStatus::InProgress,
    )
    .expect("the claim is accepted");
    (state, claimant, other)
}

#[test]
fn new_entries_default_to_open_without_a_claimant() {
    let (state, _, _) = board_with_open_task();
    let entry = state.entry("task").unwrap();
    assert_eq!(entry.status, BoardStatus::Open);
    assert_eq!(entry.claimant, None);
}

#[test]
fn claiming_an_open_entry_records_the_claimant_and_keeps_the_text() {
    let (state, claimant, _) = claimed_board();
    let entry = state.entry("task").unwrap();
    assert_eq!(entry.status, BoardStatus::InProgress);
    assert_eq!(entry.claimant, Some(BoardAuthor::Run(claimant)));
    assert_eq!(entry.text, "do it");
    assert_eq!(entry.revision, 2);
}

#[test]
fn a_second_claim_is_refused_naming_the_claimant() {
    let (mut state, claimant, other) = claimed_board();
    let error = apply_status(
        &mut state,
        BoardAuthor::Run(other),
        change_status("task"),
        BoardStatus::InProgress,
    )
    .expect_err("the second claim is refused");
    assert!(
        error
            .to_string()
            .contains(&author_label(BoardAuthor::Run(claimant))),
        "{error}"
    );
    assert_eq!(
        state.entry("task").unwrap().claimant,
        Some(BoardAuthor::Run(claimant))
    );
    assert_eq!(state.revision(), 2);
}

#[test]
fn claiming_a_done_or_failed_entry_is_refused() {
    for finished in [BoardStatus::Done, BoardStatus::Failed] {
        let (mut state, _, other) = board_with_open_task();
        apply_status(
            &mut state,
            BoardAuthor::Root,
            change_status("task"),
            finished,
        )
        .unwrap();
        let error = apply_status(
            &mut state,
            BoardAuthor::Run(other),
            change_status("task"),
            BoardStatus::InProgress,
        )
        .expect_err("the claim is refused");
        assert!(error.to_string().contains(finished.as_str()), "{error}");
    }
}

#[test]
fn the_root_agent_can_claim_an_open_entry_and_is_named_as_claimant() {
    let (mut state, _, other) = board_with_open_task();
    let change = apply_status(
        &mut state,
        BoardAuthor::Root,
        change_status("task"),
        BoardStatus::InProgress,
    )
    .expect("the root claim succeeds");
    assert_eq!(change.entry.unwrap().claimant, Some(BoardAuthor::Root));
    let error = apply_status(
        &mut state,
        BoardAuthor::Run(other),
        set("task", "mine"),
        BoardStatus::Open,
    )
    .expect_err("a subagent cannot touch a root-claimed entry");
    assert!(error.to_string().contains("root"), "{error}");
}

#[test]
fn the_root_cannot_take_a_claim_held_by_a_live_subagent_until_it_ended() {
    let (mut state, claimant, _) = claimed_board();
    let error = apply_status(
        &mut state,
        BoardAuthor::Root,
        change_status("task"),
        BoardStatus::InProgress,
    )
    .expect_err("the claim is held");
    assert_eq!(
        error,
        BoardError::ClaimedByOther {
            key: "task".to_string(),
            claimant: author_label(BoardAuthor::Run(claimant)),
        }
    );
    state.record_run_ended(claimant, RunEndReason::Failed);
    apply_status(
        &mut state,
        BoardAuthor::Root,
        change_status("task"),
        BoardStatus::InProgress,
    )
    .expect("takeover after the claimant ended");
    assert_eq!(
        state.entry("task").unwrap().claimant,
        Some(BoardAuthor::Root)
    );
}

#[test]
fn a_harness_claim_is_refused() {
    let (mut state, _, _) = board_with_open_task();
    let error = apply_status(
        &mut state,
        BoardAuthor::Harness,
        change_status("task"),
        BoardStatus::InProgress,
    )
    .expect_err("refused");
    assert_eq!(error, BoardError::HarnessCannotClaim);
}

#[test]
fn the_claimant_sets_done_or_failed_and_the_claimant_is_cleared() {
    for finished in [BoardStatus::Done, BoardStatus::Failed] {
        let (mut state, claimant, _) = claimed_board();
        apply_status(
            &mut state,
            BoardAuthor::Run(claimant),
            change_status("task"),
            finished,
        )
        .unwrap();
        let entry = state.entry("task").unwrap();
        assert_eq!(entry.status, finished);
        assert_eq!(entry.claimant, None);
    }
}

#[test]
fn the_root_agent_may_change_an_in_progress_entry() {
    let (mut state, _, _) = claimed_board();
    apply(&mut state, BoardAuthor::Root, set("task", "new text"));
    apply_status(
        &mut state,
        BoardAuthor::Root,
        change_status("task"),
        BoardStatus::Done,
    )
    .unwrap();
    assert_eq!(state.entry("task").unwrap().status, BoardStatus::Done);
}

#[test]
fn a_third_agent_cannot_change_an_in_progress_entry_and_the_claimant_is_named() {
    let (mut state, claimant, other) = claimed_board();
    let label = author_label(BoardAuthor::Run(claimant));
    let attempts = [
        set("task", "hijack"),
        BoardOperation::Append {
            key: key("task"),
            text: "x".to_string(),
        },
        BoardOperation::Delete { key: key("task") },
        change_status("task"),
    ];
    for operation in attempts {
        let error = state
            .apply_with_status(
                BoardAuthor::Run(other),
                operation,
                Some(BoardStatus::Done),
                "2026-01-01T00:00:00.000Z".to_string(),
            )
            .expect_err("the change is refused");
        assert!(error.to_string().contains(&label), "{error}");
    }
    let entry = state.entry("task").unwrap();
    assert_eq!(entry.text, "do it");
    assert_eq!(entry.status, BoardStatus::InProgress);
    assert_eq!(state.revision(), 2);
}

#[test]
fn reopening_is_allowed_for_the_claimant_and_the_root_agent_only() {
    let (mut state, claimant, other) = claimed_board();
    assert!(apply_status(
        &mut state,
        BoardAuthor::Run(other),
        change_status("task"),
        BoardStatus::Open,
    )
    .is_err());
    apply_status(
        &mut state,
        BoardAuthor::Run(claimant),
        change_status("task"),
        BoardStatus::Open,
    )
    .unwrap();
    assert_eq!(state.entry("task").unwrap().claimant, None);

    let (mut state, _, _) = claimed_board();
    apply_status(
        &mut state,
        BoardAuthor::Root,
        change_status("task"),
        BoardStatus::Open,
    )
    .unwrap();
    assert_eq!(state.entry("task").unwrap().status, BoardStatus::Open);
}

#[test]
fn once_the_claimants_run_ended_any_agent_may_reopen_change_or_delete() {
    for reason in [
        RunEndReason::Finished,
        RunEndReason::Failed,
        RunEndReason::Cancelled,
    ] {
        let (mut state, claimant, other) = claimed_board();
        state.record_run_ended(claimant, reason);
        assert_eq!(
            state.entry("task").unwrap().status,
            BoardStatus::InProgress,
            "the entry stays in_progress"
        );
        apply_status(
            &mut state,
            BoardAuthor::Run(other),
            change_status("task"),
            BoardStatus::Open,
        )
        .expect("reopen after the claimant ended");
        apply(
            &mut state,
            BoardAuthor::Run(other),
            BoardOperation::Delete { key: key("task") },
        );
    }
}

#[test]
fn an_agent_may_take_over_a_claim_whose_claimant_ended() {
    let (mut state, claimant, other) = claimed_board();
    state.record_run_ended(claimant, RunEndReason::Failed);
    apply_status(
        &mut state,
        BoardAuthor::Run(other),
        change_status("task"),
        BoardStatus::InProgress,
    )
    .unwrap();
    assert_eq!(
        state.entry("task").unwrap().claimant,
        Some(BoardAuthor::Run(other))
    );
}

#[test]
fn open_done_and_failed_entries_are_changeable_by_any_agent() {
    for status in [BoardStatus::Open, BoardStatus::Done, BoardStatus::Failed] {
        let (mut state, _, other) = board_with_open_task();
        apply_status(&mut state, BoardAuthor::Root, change_status("task"), status).unwrap();
        apply(&mut state, BoardAuthor::Run(other), set("task", "edited"));
        apply(
            &mut state,
            BoardAuthor::Run(other),
            BoardOperation::Delete { key: key("task") },
        );
    }
}

#[test]
fn a_write_with_status_changes_text_and_status_in_one_revision() {
    let (mut state, claimant, _) = board_with_open_task();
    let change = apply_status(
        &mut state,
        BoardAuthor::Run(claimant),
        set("task", "started"),
        BoardStatus::InProgress,
    )
    .unwrap();
    assert_eq!(change.revision, 2);
    assert_eq!(
        change.entry.unwrap().claimant,
        Some(BoardAuthor::Run(claimant))
    );
}

#[test]
fn status_change_of_a_missing_key_is_refused() {
    let mut state = BoardState::default();
    let error = apply_status(
        &mut state,
        BoardAuthor::Root,
        change_status("missing"),
        BoardStatus::Done,
    )
    .expect_err("the key does not exist");
    assert!(matches!(error, BoardError::KeyNotFound { .. }));
}

#[test]
fn run_ends_get_increasing_sequence_numbers_and_the_first_end_wins() {
    let mut state = BoardState::default();
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    assert_eq!(state.record_run_ended(first, RunEndReason::Failed), 1);
    assert_eq!(state.record_run_ended(second, RunEndReason::Finished), 2);
    assert_eq!(state.record_run_ended(first, RunEndReason::Cancelled), 1);
    assert_eq!(state.end_sequence(), 2);
    assert_eq!(state.run_end(first).unwrap().reason, RunEndReason::Failed);
}

#[test]
fn blackboard_record_run_ended_signals_subscribers() {
    let board = Blackboard::default();
    let receiver = board.subscribe();
    board.record_run_ended(Uuid::new_v4(), RunEndReason::Cancelled);
    assert!(receiver.has_changed().unwrap());
}

// ── wake evaluation ──────────────────────────────────────────────────────

mod wake_rules {
    use super::*;
    use crate::agent::blackboard::wake::{
        evaluate, WaitBaseline, WaitInterrupt, WaitOutcome, WaitRequest, WaitRequestError,
    };

    fn key_request(key_text: &str, until_final: bool) -> WaitRequest {
        WaitRequest::new(Some(key_text.to_string()), None, None, until_final).unwrap()
    }

    fn prefix_request(prefix: &str) -> WaitRequest {
        WaitRequest::new(None, Some(prefix.to_string()), None, false).unwrap()
    }

    fn revision_keys(outcome: Option<WaitOutcome>) -> Vec<String> {
        match outcome {
            Some(WaitOutcome::Revision { entries, .. }) => {
                entries.iter().map(|entry| entry.key.to_string()).collect()
            }
            other => panic!("expected a revision outcome, got {other:?}"),
        }
    }

    #[test]
    fn a_request_needs_exactly_one_of_key_prefix_and_keys() {
        let keys = || Some(vec!["a".to_string()]);
        for request in [
            WaitRequest::new(Some("a".into()), Some("b".into()), None, false),
            WaitRequest::new(Some("a".into()), None, keys(), false),
            WaitRequest::new(None, Some("b".into()), keys(), false),
        ] {
            assert_eq!(request, Err(WaitRequestError::MultipleTargets));
        }
        assert_eq!(
            WaitRequest::new(None, None, None, false),
            Err(WaitRequestError::NoTarget)
        );
        let message = WaitRequestError::NoTarget.to_string();
        assert!(
            message.contains("`key`") && message.contains("`prefix`") && message.contains("`keys`")
        );
    }

    #[test]
    fn a_keys_list_must_be_non_empty_valid_and_at_most_the_entry_cap() {
        assert_eq!(
            WaitRequest::new(None, None, Some(vec![]), false),
            Err(WaitRequestError::EmptyKeys)
        );
        let invalid = WaitRequest::new(None, None, Some(vec!["a".into(), "bad key".into()]), false)
            .unwrap_err();
        assert_eq!(
            invalid,
            WaitRequestError::InvalidKey {
                key: "bad key".to_string()
            }
        );
        assert!(invalid.to_string().contains(&allowed_key_format()));
        let many = |count: usize| (0..count).map(|index| format!("k{index}")).collect();
        assert!(WaitRequest::new(None, None, Some(many(MAX_ENTRY_COUNT)), false).is_ok());
        assert_eq!(
            WaitRequest::new(None, None, Some(many(MAX_ENTRY_COUNT + 1)), false),
            Err(WaitRequestError::TooManyKeys {
                count: MAX_ENTRY_COUNT + 1
            })
        );
    }

    fn keys_request(keys: &[&str], until_final: bool) -> WaitRequest {
        WaitRequest::new(
            None,
            None,
            Some(keys.iter().map(|key| key.to_string()).collect()),
            until_final,
        )
        .unwrap()
    }

    #[test]
    fn a_wait_on_keys_wakes_for_any_listed_key_and_reports_all_matches() {
        let mut state = BoardState::default();
        apply(&mut state, BoardAuthor::Root, set("a", "1"));
        let baseline = WaitBaseline::of(&state);
        apply(&mut state, BoardAuthor::Root, set("unlisted", "x"));
        let request = keys_request(&["a", "b", "c"], false);
        assert_eq!(evaluate(&state, &request, baseline), None);
        apply(&mut state, BoardAuthor::Root, set("c", "3"));
        apply(&mut state, BoardAuthor::Root, set("b", "2"));
        assert_eq!(
            revision_keys(evaluate(&state, &request, baseline)),
            ["b", "c"]
        );
    }

    #[test]
    fn a_missing_listed_key_does_not_wake_until_it_is_created() {
        let mut state = BoardState::default();
        let baseline = WaitBaseline::of(&state);
        let request = keys_request(&["never", "late"], false);
        assert_eq!(evaluate(&state, &request, baseline), None);
        apply(&mut state, BoardAuthor::Root, set("late", "x"));
        assert_eq!(
            revision_keys(evaluate(&state, &request, baseline)),
            ["late"]
        );
    }

    #[test]
    fn a_wait_on_keys_applies_until_final_deletion_and_run_end_rules_per_key() {
        let mut state = BoardState::default();
        apply(&mut state, BoardAuthor::Root, set("a", "1"));
        apply(&mut state, BoardAuthor::Root, set("b", "2"));
        let baseline = WaitBaseline::of(&state);
        let request = keys_request(&["a", "b"], true);
        apply(&mut state, BoardAuthor::Root, set("a", "progress"));
        assert_eq!(evaluate(&state, &request, baseline), None);
        apply_status(
            &mut state,
            BoardAuthor::Root,
            set("b", "2"),
            BoardStatus::Done,
        )
        .unwrap();
        assert_eq!(revision_keys(evaluate(&state, &request, baseline)), ["b"]);

        let mut state = BoardState::default();
        apply(&mut state, BoardAuthor::Root, set("a", "1"));
        apply(&mut state, BoardAuthor::Root, set("b", "2"));
        let baseline = WaitBaseline::of(&state);
        apply(
            &mut state,
            BoardAuthor::Root,
            BoardOperation::Delete { key: key("b") },
        );
        assert_eq!(
            evaluate(&state, &keys_request(&["a", "b"], false), baseline),
            Some(WaitOutcome::Deleted {
                keys: vec!["b".to_string()]
            })
        );

        let mut state = BoardState::default();
        let writer = Uuid::new_v4();
        apply(&mut state, BoardAuthor::Run(writer), set("b", "2"));
        let baseline_after_write = WaitBaseline::of(&state);
        state.record_run_ended(writer, RunEndReason::Failed);
        assert!(matches!(
            evaluate(
                &state,
                &keys_request(&["a", "b"], false),
                baseline_after_write
            ),
            Some(WaitOutcome::WriterEnded { .. })
        ));
    }

    #[test]
    fn nothing_changed_keeps_waiting() {
        let mut state = BoardState::default();
        apply(&mut state, BoardAuthor::Root, set("a", "x"));
        let baseline = WaitBaseline::of(&state);
        assert_eq!(evaluate(&state, &key_request("a", false), baseline), None);
        assert_eq!(
            evaluate(&state, &key_request("missing", false), baseline),
            None
        );
    }

    #[test]
    fn a_new_revision_on_the_key_or_prefix_wakes_and_other_keys_do_not() {
        let mut state = BoardState::default();
        apply(&mut state, BoardAuthor::Root, set("plan.a", "x"));
        let baseline = WaitBaseline::of(&state);
        apply(&mut state, BoardAuthor::Root, set("other", "y"));
        assert_eq!(
            evaluate(&state, &key_request("plan.a", false), baseline),
            None
        );
        assert_eq!(evaluate(&state, &prefix_request("plan."), baseline), None);
        apply(&mut state, BoardAuthor::Root, set("plan.b", "z"));
        assert_eq!(
            revision_keys(evaluate(&state, &prefix_request("plan."), baseline)),
            ["plan.b"]
        );
        assert_eq!(
            evaluate(&state, &key_request("plan.a", false), baseline),
            None
        );
        apply(&mut state, BoardAuthor::Root, set("plan.a", "v2"));
        assert_eq!(
            revision_keys(evaluate(&state, &key_request("plan.a", false), baseline)),
            ["plan.a"]
        );
    }

    #[test]
    fn a_key_created_during_the_wait_wakes_it() {
        let mut state = BoardState::default();
        let baseline = WaitBaseline::of(&state);
        apply(&mut state, BoardAuthor::Root, set("late", "x"));
        assert_eq!(
            revision_keys(evaluate(&state, &key_request("late", false), baseline)),
            ["late"]
        );
    }

    #[test]
    fn until_final_wakes_only_on_done_or_failed() {
        let (mut state, claimant, _) = board_with_open_task();
        let baseline = WaitBaseline::of(&state);
        let request = key_request("task", true);
        apply_status(
            &mut state,
            BoardAuthor::Run(claimant),
            change_status("task"),
            BoardStatus::InProgress,
        )
        .unwrap();
        apply(
            &mut state,
            BoardAuthor::Run(claimant),
            set("task", "progress"),
        );
        assert_eq!(evaluate(&state, &request, baseline), None);
        for final_status in [BoardStatus::Done, BoardStatus::Failed] {
            let mut finished = BoardState::default();
            apply(&mut finished, BoardAuthor::Root, set("task", "x"));
            let baseline = WaitBaseline::of(&finished);
            apply_status(
                &mut finished,
                BoardAuthor::Root,
                change_status("task"),
                final_status,
            )
            .unwrap();
            assert_eq!(
                revision_keys(evaluate(&finished, &request, baseline)),
                ["task"]
            );
        }
    }

    #[test]
    fn a_failed_or_cancelled_last_writer_during_the_wait_wakes_it() {
        for reason in [RunEndReason::Failed, RunEndReason::Cancelled] {
            let mut state = BoardState::default();
            let writer = Uuid::new_v4();
            apply(
                &mut state,
                BoardAuthor::Run(writer),
                set("result", "partial"),
            );
            let baseline = WaitBaseline::of(&state);
            state.record_run_ended(writer, reason);
            assert_eq!(
                evaluate(&state, &key_request("result", false), baseline),
                Some(WaitOutcome::WriterEnded {
                    run_id: writer,
                    reason
                })
            );
            assert!(matches!(
                evaluate(&state, &prefix_request("res"), baseline),
                Some(WaitOutcome::WriterEnded { .. })
            ));
        }
    }

    #[test]
    fn a_normal_finish_of_the_last_writer_does_not_wake_a_wait_on_an_open_entry() {
        let mut state = BoardState::default();
        let writer = Uuid::new_v4();
        apply(
            &mut state,
            BoardAuthor::Run(writer),
            set("result", "partial"),
        );
        let baseline = WaitBaseline::of(&state);
        state.record_run_ended(writer, RunEndReason::Finished);
        assert_eq!(
            evaluate(&state, &key_request("result", false), baseline),
            None
        );
    }

    #[test]
    fn writer_ends_before_the_baseline_and_missing_keys_do_not_wake() {
        let mut state = BoardState::default();
        let writer = Uuid::new_v4();
        apply(
            &mut state,
            BoardAuthor::Run(writer),
            set("result", "partial"),
        );
        state.record_run_ended(writer, RunEndReason::Failed);
        let baseline = WaitBaseline::of(&state);
        assert_eq!(
            evaluate(&state, &key_request("result", false), baseline),
            None
        );
        assert_eq!(
            evaluate(&state, &key_request("missing", false), baseline),
            None
        );
    }

    #[test]
    fn the_claimant_ending_during_the_wait_wakes_with_any_reason() {
        for reason in [
            RunEndReason::Finished,
            RunEndReason::Failed,
            RunEndReason::Cancelled,
        ] {
            let (mut state, claimant, _) = claimed_board();
            let baseline = WaitBaseline::of(&state);
            assert_eq!(evaluate(&state, &key_request("task", true), baseline), None);
            state.record_run_ended(claimant, reason);
            assert_eq!(
                evaluate(&state, &key_request("task", true), baseline),
                Some(WaitOutcome::ClaimantEnded {
                    run_id: claimant,
                    reason
                })
            );
        }
    }

    #[test]
    fn a_claimant_that_ended_before_the_wait_wakes_it_immediately() {
        let (mut state, claimant, _) = claimed_board();
        state.record_run_ended(claimant, RunEndReason::Failed);
        let baseline = WaitBaseline::of(&state);
        assert_eq!(
            evaluate(&state, &key_request("task", false), baseline),
            Some(WaitOutcome::ClaimantEnded {
                run_id: claimant,
                reason: RunEndReason::Failed
            })
        );
    }

    #[test]
    fn a_watched_run_that_ended_without_writing_wakes_the_wait() {
        let watched = Uuid::new_v4();
        for reason in [
            RunEndReason::Finished,
            RunEndReason::Failed,
            RunEndReason::Cancelled,
        ] {
            let mut state = BoardState::default();
            let mut request = key_request("result", false);
            request.watch_run = Some(watched);
            let baseline = WaitBaseline::of(&state);
            assert_eq!(evaluate(&state, &request, baseline), None);
            state.record_run_ended(watched, reason);
            assert_eq!(
                evaluate(&state, &request, baseline),
                Some(WaitOutcome::WatchedRunEnded {
                    run_id: watched,
                    reason
                })
            );
            // A run that ended before the wait started still wakes it.
            assert!(evaluate(&state, &request, WaitBaseline::of(&state)).is_some());
            // Without the watch the same state keeps waiting.
            assert_eq!(
                evaluate(&state, &key_request("result", false), baseline),
                None
            );
        }
    }

    #[test]
    fn a_board_change_wins_over_a_watched_run_that_ended() {
        let (mut state, claimant, _) = claimed_board();
        let baseline = WaitBaseline::of(&state);
        state.record_run_ended(claimant, RunEndReason::Finished);
        let mut request = key_request("task", false);
        request.watch_run = Some(claimant);
        assert!(matches!(
            evaluate(&state, &request, baseline),
            Some(WaitOutcome::ClaimantEnded { .. })
        ));
    }

    #[test]
    fn a_closed_board_wakes_every_wait() {
        let mut state = BoardState::default();
        let baseline = WaitBaseline::of(&state);
        state.closed = true;
        assert_eq!(
            evaluate(&state, &key_request("anything", true), baseline),
            Some(WaitOutcome::RootCancelled)
        );
    }

    #[test]
    fn deleting_a_waited_key_or_a_key_under_a_waited_prefix_wakes_the_wait() {
        let mut state = BoardState::default();
        apply(&mut state, BoardAuthor::Root, set("plan.a", "x"));
        apply(&mut state, BoardAuthor::Root, set("other", "y"));
        let baseline = WaitBaseline::of(&state);
        apply(
            &mut state,
            BoardAuthor::Root,
            BoardOperation::Delete { key: key("other") },
        );
        assert_eq!(
            evaluate(&state, &key_request("plan.a", false), baseline),
            None
        );
        apply(
            &mut state,
            BoardAuthor::Root,
            BoardOperation::Delete { key: key("plan.a") },
        );
        let expected = Some(WaitOutcome::Deleted {
            keys: vec!["plan.a".to_string()],
        });
        assert_eq!(
            evaluate(&state, &key_request("plan.a", false), baseline),
            expected
        );
        assert_eq!(
            evaluate(&state, &key_request("plan.a", true), baseline),
            expected
        );
        assert_eq!(
            evaluate(&state, &prefix_request("plan."), baseline),
            expected
        );
        let later = WaitBaseline::of(&state);
        assert_eq!(evaluate(&state, &key_request("plan.a", false), later), None);
    }

    #[test]
    fn a_root_claimant_never_counts_as_ended() {
        let mut state = BoardState::default();
        apply(&mut state, BoardAuthor::Root, set("task", "x"));
        apply_status(
            &mut state,
            BoardAuthor::Root,
            change_status("task"),
            BoardStatus::InProgress,
        )
        .unwrap();
        state.record_run_ended(Uuid::new_v4(), RunEndReason::Failed);
        let baseline = WaitBaseline::of(&state);
        assert_eq!(
            evaluate(&state, &key_request("task", false), baseline),
            None
        );
    }

    #[test]
    fn outcomes_have_their_wire_names() {
        assert_eq!(
            WaitOutcome::Deleted { keys: Vec::new() }.as_str(),
            "deleted"
        );
        assert_eq!(WaitOutcome::Timeout.as_str(), "timeout");
        assert_eq!(WaitOutcome::MessageReceived.as_str(), "message_received");
        assert_eq!(WaitOutcome::RootCancelled.as_str(), "root_cancelled");
    }

    // ── async wait loop, paused time ─────────────────────────────────────

    const LONG: std::time::Duration = std::time::Duration::from_secs(3600);

    #[tokio::test(start_paused = true)]
    async fn wait_wakes_on_a_later_write_without_waiting_for_the_timeout() {
        let board = Blackboard::default();
        let writer_board = board.clone();
        let started = tokio::time::Instant::now();
        let writer = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            writer_board
                .apply(BoardAuthor::Root, set("result", "done"))
                .unwrap();
        });
        let outcome = board
            .wait(
                &key_request("result", false),
                LONG,
                &WaitInterrupt::default(),
            )
            .await;
        writer.await.unwrap();
        assert!(matches!(outcome, WaitOutcome::Revision { .. }));
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
    }

    #[tokio::test(start_paused = true)]
    async fn wait_always_ends_at_its_timeout() {
        let board = Blackboard::default();
        let started = tokio::time::Instant::now();
        let outcome = board
            .wait(
                &key_request("never", false),
                std::time::Duration::from_secs(600),
                &WaitInterrupt::default(),
            )
            .await;
        assert_eq!(outcome, WaitOutcome::Timeout);
        assert_eq!(started.elapsed(), std::time::Duration::from_secs(600));
    }

    #[tokio::test(start_paused = true)]
    async fn a_message_ends_the_wait_and_a_message_before_the_wait_is_remembered_once() {
        let board = Blackboard::default();
        let interrupt = WaitInterrupt::default();
        let firing = interrupt.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            firing.fire();
        });
        let outcome = board.wait(&key_request("k", false), LONG, &interrupt).await;
        assert_eq!(outcome, WaitOutcome::MessageReceived);

        interrupt.fire();
        let remembered = board.wait(&key_request("k", false), LONG, &interrupt).await;
        assert_eq!(remembered, WaitOutcome::MessageReceived);
        let after = board
            .wait(
                &key_request("k", false),
                std::time::Duration::from_secs(1),
                &interrupt,
            )
            .await;
        assert_eq!(after, WaitOutcome::Timeout);
    }

    #[tokio::test(start_paused = true)]
    async fn closing_the_board_and_a_run_end_wake_a_running_wait() {
        let board = Blackboard::default();
        let closer = board.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            closer.close();
        });
        let outcome = board
            .wait(&key_request("k", false), LONG, &WaitInterrupt::default())
            .await;
        assert_eq!(outcome, WaitOutcome::RootCancelled);
        board.reopen();
        let reopened = board
            .wait(
                &key_request("k", false),
                std::time::Duration::from_secs(1),
                &WaitInterrupt::default(),
            )
            .await;
        assert_eq!(reopened, WaitOutcome::Timeout);

        let (claimed, claimant, _) = claimed_board();
        let board = Blackboard::default();
        board.restore(claimed);
        let ender = board.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            ender.record_run_ended(claimant, RunEndReason::Cancelled);
        });
        let outcome = board
            .wait(&key_request("task", true), LONG, &WaitInterrupt::default())
            .await;
        assert!(matches!(outcome, WaitOutcome::ClaimantEnded { .. }));
    }
}

// ── index notice ─────────────────────────────────────────────────────────

#[test]
fn index_notice_lists_key_status_and_revision_per_entry_without_text() {
    let board = Blackboard::default();
    board
        .apply(BoardAuthor::Root, set("plan.api", "secret body one"))
        .unwrap();
    board
        .apply(BoardAuthor::Root, set("task.tests", "secret body two"))
        .unwrap();
    board
        .apply_with_status(
            BoardAuthor::Root,
            BoardOperation::ChangeStatus {
                key: BoardKey::parse("plan.api").unwrap(),
            },
            Some(BoardStatus::Done),
        )
        .unwrap();
    let notice = board
        .index_notice()
        .expect("a non-empty board has an index");
    assert_eq!(
        notice,
        "[Board index after compaction] 2 entries, revision 3:\n\
         - plan.api (done, r3)\n\
         - task.tests (open, r2)\n\
         Use board_read to fetch entries."
    );
    assert!(!notice.contains("secret"));
}

#[test]
fn index_notice_is_absent_for_an_empty_board() {
    assert_eq!(Blackboard::default().index_notice(), None);
}

#[test]
fn index_notice_uses_the_singular_for_one_entry() {
    let board = Blackboard::default();
    board.apply(BoardAuthor::Root, set("note", "x")).unwrap();
    assert!(board
        .index_notice()
        .unwrap()
        .starts_with("[Board index after compaction] 1 entry, revision 1:"));
}

#[test]
fn index_notice_size_stays_bounded_by_the_entry_count_and_key_length_caps() {
    let board = Blackboard::default();
    for index in 0..MAX_ENTRY_COUNT {
        let key_text = format!("{index:03}{}", "k".repeat(MAX_KEY_CHARS - 3));
        board
            .apply(BoardAuthor::Root, set(&key_text, &"t".repeat(1000)))
            .unwrap();
    }
    let notice = board.index_notice().unwrap();
    assert_eq!(notice.lines().count(), MAX_ENTRY_COUNT + 2);
    assert!(notice.len() < MAX_ENTRY_COUNT * (MAX_KEY_CHARS + 24) + 200);
}
