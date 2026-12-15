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
use crate::llm::ModelInfo;
use crate::tui_reducer_state::{
    ChoiceLabel, EngineSaveFocus, GrantRowSelection, ModelChoice, PromptButton,
};

pub(super) fn picker_choice(
    connection: &str,
    model: &str,
    favorite_rank: Option<usize>,
) -> ModelChoice {
    let mut choice = ModelChoice {
        configured: None,
        configuration_warnings: Vec::new(),
        reasoning_options: crate::llm::ReasoningEffortOptions::default(),
        label: ChoiceLabel {
            identity: format!("{connection}/{model}"),
            details: Vec::new(),
        },
        initial_reasoning_effort: Some("medium".to_string()),
        selection: ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: connection.to_string(),
            model: ModelInfo {
                pricing: None,
                score: None,
                reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                id: model.to_string(),
                context_length: Some(65_536),
                max_output_tokens: None,
                reasoning_efforts: Some(vec!["low".to_string(), "medium".to_string()]),
                reasoning_default: Some("medium".to_string()),
                input_modalities: None,
            },
            reasoning_effort: Some("medium".to_string()),
        },
        is_active: true,
        engine_name: None,
        catalog_context_length: Some(65_536),
        selection_target: None,
        selection_preview_error: None,
        favorite_rank,
    };
    choice.refresh_label();
    choice
}

fn model_picker_state(parameters_open: bool) -> AppState {
    let mut state = AppState::new();
    let mut choices = vec![picker_choice("connection", "first", None)];
    if parameters_open {
        state.slash_overlay = SlashOverlay::ModelPicker {
            parameters: None,
            choices,
            filter: String::new(),
            selected: 0,
        };
        state.open_model_parameters();
    } else {
        choices.push(picker_choice("connection", "second", None));
        state.slash_overlay = SlashOverlay::ModelPicker {
            parameters: None,
            choices,
            filter: "connection".to_string(),
            selected: 1,
        };
    }
    state
}

fn key_event_with_modifiers(code: KeyCode, modifiers: KeyModifiers) -> crossterm::event::KeyEvent {
    crossterm::event::KeyEvent::new(code, modifiers)
}

#[test]
fn session_and_compact_commands_never_submit_prompts_in_either_view() {
    for subagent in [false, true] {
        for command in ["/session", "/compact"] {
            for suggestions in [false, true] {
                let mut state = AppState::new();
                if subagent {
                    let run_id = tracked_subagent(&mut state);
                    state.switch_to_subagent_view(run_id);
                }
                let textarea = TextareaContext {
                    text: if suggestions {
                        command[..3].into()
                    } else {
                        format!("{command} \n")
                    },
                    ..empty_textarea()
                };
                if suggestions {
                    state.refresh_slash_overlay(&textarea.text);
                }
                let effects = update(
                    &mut state,
                    TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
                    &textarea,
                );
                assert!(!effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::SubmitPrompt { .. })));
                if command == "/session" {
                    assert!(effects.contains(&Effect::ListSessions));
                } else if subagent {
                    assert!(!effects.contains(&Effect::Compact));
                    if suggestions {
                        // `/compact` is not suggested in a subagent view.
                        continue;
                    }
                    let run_id = state.viewed_subagent_run_id().expect("subagent view");
                    let is_notice = |entry: &ChatEntry| matches!(entry, ChatEntry::Notice { text } if text.contains("only in the root"));
                    assert!(state
                        .target_messages_mut(Some(run_id))
                        .iter()
                        .any(is_notice));
                    assert!(!state.chat_entries.iter().any(is_notice));
                } else {
                    assert!(effects.contains(&Effect::Compact));
                }
                assert!(state.queued_steer_texts.is_empty());
            }
        }
    }
}

#[test]
fn empty_session_picker_enter_does_not_dispatch_and_escape_cancels_loading() {
    use crate::tui_reducer_state::{SessionPicker, SessionPickerPhase};
    for phase in [
        SessionPickerPhase::Loading,
        SessionPickerPhase::Ready,
        SessionPickerPhase::Preparing,
    ] {
        let mut picker = SessionPicker::loading();
        picker.phase = phase;
        let mut state = AppState::new();
        state.slash_overlay = SlashOverlay::SessionPicker(picker);
        assert!(update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
            &empty_textarea()
        )
        .is_empty());
        assert_eq!(
            update(
                &mut state,
                TuiEvent::Input(InputEvent::Escape),
                &empty_textarea()
            ),
            vec![Effect::CancelSessionSelection, Effect::ClearTextarea]
        );
        assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
    }
}

#[test]
fn session_picker_owns_keyboard_action_selection_confirmation_and_cancellation() {
    use crate::tui_reducer_state::{
        SessionAction, SessionChoice, SessionPicker, SessionPickerPhase,
    };
    let mut picker = SessionPicker::loading();
    let source_id = Uuid::new_v4();
    picker.choices = vec![SessionChoice {
        session_id: source_id,
        title: "Untitled".into(),
        last_used_at: "date".into(),
        ..Default::default()
    }];
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::SessionPicker(picker);
    for event in [
        InputEvent::Paste("ordinary prompt".into()),
        InputEvent::KeyInput(key_event(KeyCode::Enter)),
    ] {
        assert!(update(&mut state, TuiEvent::Input(event), &empty_textarea()).is_empty());
    }
    let SlashOverlay::SessionPicker(picker) = &mut state.slash_overlay else {
        panic!()
    };
    picker.phase = SessionPickerPhase::Ready;
    for code in [
        KeyCode::Tab,
        KeyCode::Down,
        KeyCode::PageDown,
        KeyCode::Char('x'),
    ] {
        assert!(update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(code))),
            &empty_textarea()
        )
        .is_empty());
    }
    assert_eq!(
        update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
            &empty_textarea()
        ),
        vec![Effect::SelectSession {
            source_id,
            action: SessionAction::Clone
        }]
    );
    assert_eq!(
        update(
            &mut state,
            TuiEvent::Input(InputEvent::Escape),
            &empty_textarea()
        ),
        vec![Effect::CancelSessionSelection, Effect::ClearTextarea]
    );
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
    assert_eq!(SessionPicker::loading().action, SessionAction::Resume);
}

#[test]
fn session_picker_tab_moves_button_focus_and_enter_deletes_with_delete_focused() {
    use crate::tui_reducer_state::{
        SessionAction, SessionChoice, SessionPicker, SessionPickerPhase,
    };
    let source_id = Uuid::new_v4();
    let mut picker = SessionPicker::loading();
    picker.phase = SessionPickerPhase::Ready;
    picker.choices = vec![SessionChoice {
        session_id: source_id,
        title: "Untitled".into(),
        last_used_at: "date".into(),
        ..Default::default()
    }];
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::SessionPicker(picker);
    for code in [KeyCode::Tab, KeyCode::Tab] {
        update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(code))),
            &empty_textarea(),
        );
    }
    let SlashOverlay::SessionPicker(picker) = &state.slash_overlay else {
        panic!()
    };
    assert_eq!(picker.action, SessionAction::Delete);
    assert_eq!(
        update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
            &empty_textarea()
        ),
        vec![Effect::DeleteSession { source_id }]
    );
    let SlashOverlay::SessionPicker(picker) = &state.slash_overlay else {
        panic!()
    };
    assert_eq!(picker.phase, SessionPickerPhase::Deleting);
    // A second enter while deleting is ignored.
    assert!(update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &empty_textarea()
    )
    .is_empty());
}

#[test]
fn model_picker_list_forwards_left_and_right_to_the_filter_draft() {
    for code in [KeyCode::Left, KeyCode::Right] {
        let mut state = model_picker_state(false);
        let key_event = key_event_with_modifiers(code, KeyModifiers::NONE);
        let effects = update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event)),
            &textarea_with("/models connection"),
        );
        assert!(
            effects.contains(&Effect::TextareaKey(key_event)),
            "{code:?}"
        );
    }
}

#[test]
fn save_page_up_and_down_move_over_the_rows_without_reaching_the_buttons() {
    let mut state = model_picker_state(true);
    state.open_engine_save_form();
    let press = |state: &mut AppState, code: KeyCode| {
        update(
            state,
            TuiEvent::Input(InputEvent::KeyInput(key_event_with_modifiers(
                code,
                KeyModifiers::NONE,
            ))),
            &textarea_with(""),
        );
        state.engine_save_form().expect("save page").focus
    };
    assert_eq!(press(&mut state, KeyCode::Down), EngineSaveFocus::Name);
    assert_eq!(press(&mut state, KeyCode::Up), EngineSaveFocus::Name);
    state.cycle_engine_save_focus(false);
    assert_eq!(press(&mut state, KeyCode::Down), EngineSaveFocus::Save);
    assert_eq!(press(&mut state, KeyCode::Up), EngineSaveFocus::Name);
}

#[test]
fn toggle_favorite_chord_toggles_the_filtered_model_pair_and_preserves_input_state() {
    let mut state = model_picker_state(false);
    let textarea = textarea_with("/models connection");
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ToggleFavoriteModel),
        &textarea,
    );
    assert_eq!(
        effects,
        vec![Effect::SetFavoriteModel {
            provider_connection: "connection".to_string(),
            model_id: "second".to_string(),
            favorite: true,
        }]
    );
    assert_eq!(textarea.text, "/models connection");
    assert_eq!(state.selected_model().unwrap().selection.model.id, "second");
    assert_eq!(state.engine_display.model, "");
    assert!(state.queued_steer_texts.is_empty());
}
#[test]
fn toggle_favorite_chord_toggles_the_parameter_popup_choice_without_editing_its_draft() {
    let mut state = model_picker_state(true);
    let SlashOverlay::ModelPicker {
        parameters: Some(edit_before),
        ..
    } = &state.slash_overlay
    else {
        panic!("expected parameter popup");
    };
    let edit_before = edit_before.clone();
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ToggleFavoriteModel),
        &textarea_with("/models first"),
    );
    assert_eq!(
        effects,
        vec![Effect::SetFavoriteModel {
            provider_connection: "connection".to_string(),
            model_id: "first".to_string(),
            favorite: true,
        }]
    );
    let SlashOverlay::ModelPicker {
        parameters: Some(edit_after),
        ..
    } = &state.slash_overlay
    else {
        panic!("parameter popup should remain open");
    };
    assert_eq!(edit_after, &edit_before);
}

#[test]
fn plain_control_f_stays_filter_typing_everywhere() {
    // The favorite chord is exclusively `ctrl-x f` (resolved by the driver's
    // leader state and re-entering the presenter as
    // `InputEvent::ToggleFavoriteModel`). Plain `ctrl-f` keeps its readline
    // forward-char meaning in the filter draft; only a missing CONTROL
    // modifier (typing plain `f`) was never a toggle.
    let mut state = model_picker_state(false);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event_with_modifiers(
            KeyCode::Char('f'),
            KeyModifiers::CONTROL,
        ))),
        &textarea_with("/models connection"),
    );
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::SetFavoriteModel { .. })));

    let mut state = model_picker_state(false);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event_with_modifiers(
            KeyCode::Char('f'),
            KeyModifiers::NONE,
        ))),
        &textarea_with("/models connection"),
    );
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::SetFavoriteModel { .. })));
}

#[test]
fn toggle_favorite_chord_is_consumed_when_no_model_matches() {
    let mut state = model_picker_state(false);
    if let SlashOverlay::ModelPicker {
        filter, selected, ..
    } = &mut state.slash_overlay
    {
        *filter = "missing".to_string();
        *selected = 0;
    }
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ToggleFavoriteModel),
        &textarea_with("/models missing"),
    );
    assert!(effects.is_empty());
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));
}

#[test]
fn control_f_remains_owned_by_help_approval_and_clarify_modes() {
    let event = TuiEvent::Input(InputEvent::KeyInput(key_event_with_modifiers(
        KeyCode::Char('f'),
        KeyModifiers::CONTROL,
    )));

    let mut help = model_picker_state(false);
    help.focus = Focus::HelpPopup;
    assert!(update(&mut help, event.clone(), &empty_textarea()).is_empty());
    assert!(matches!(
        help.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));

    let mut approval = model_picker_state(false);
    approval.focus = Focus::ToolApproval {
        tool_id: Uuid::new_v4(),
        tool_name: "bash".to_string(),
    };
    assert_eq!(
        update(&mut approval, event.clone(), &empty_textarea()),
        vec![Effect::TextareaKey(key_event_with_modifiers(
            KeyCode::Char('f'),
            KeyModifiers::CONTROL,
        ))]
    );
    assert!(matches!(
        approval.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));

    let mut clarify = model_picker_state(false);
    clarify.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "choose".to_string(),
        context: None,
        choices: None,
    };
    assert_eq!(
        update(&mut clarify, event, &empty_textarea()),
        vec![Effect::TextareaKey(key_event_with_modifiers(
            KeyCode::Char('f'),
            KeyModifiers::CONTROL,
        ))]
    );
    assert!(matches!(
        clarify.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));
}

#[test]
fn model_picker_pages_selection_with_page_keys() {
    let mut state = AppState::new();
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: (0..10)
            .map(|index| ModelChoice {
                configured: None,
                configuration_warnings: Vec::new(),
                reasoning_options: crate::llm::ReasoningEffortOptions::default(),
                label: crate::tui_reducer_state::ChoiceLabel {
                    identity: format!("stub/model-{index}"),
                    details: Vec::new(),
                },
                initial_reasoning_effort: None,
                selection: ProviderModelOption {
                    context_length_override: None,
                    max_output_tokens_override: None,
                    provider_connection: "stub".to_string(),
                    model: crate::llm::ModelInfo {
                        pricing: None,
                        score: None,
                        reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                        id: format!("model-{index}"),
                        context_length: None,
                        max_output_tokens: None,
                        reasoning_efforts: None,
                        reasoning_default: None,
                        input_modalities: None,
                    },
                    reasoning_effort: None,
                },
                is_active: false,
                engine_name: None,
                catalog_context_length: None,
                selection_target: None,
                selection_preview_error: None,
                favorite_rank: None,
            })
            .collect(),
        filter: String::new(),
        selected: 5,
    };
    let textarea = empty_textarea();

    update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::PageUp))),
        &textarea,
    );
    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("model-2")
    );

    update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::PageDown))),
        &textarea,
    );
    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("model-5")
    );
}

#[test]
fn manual_navigation_to_subagent_view_prevents_auto_return() {
    // A user who already drilled in manually (e.g. clicked the spawn
    // bubble) should not get yanked back to Root the moment the subagent's
    // pending tool call resolves — only an *auto*-switch re-arms
    // auto-return.
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);
    assert!(!state.auto_switched_to_subagent);

    let id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: Some(run_id),
        }),
        &empty_textarea(),
    );
    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { .. }
    ));
    assert!(!state.auto_switched_to_subagent);

    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDenied { id }),
        &empty_textarea(),
    );
    assert!(
        matches!(state.active_view, ConversationView::Subagent { .. }),
        "manual navigation must not auto-return: {:?}",
        state.active_view
    );
}

#[test]
fn root_tool_pending_while_drilled_into_a_subagent_auto_switches_to_root_and_restores_the_subagent_view_on_resolve(
) {
    // Regression: a root-owned approval must not be stranded behind a
    // subagent's transcript the user happens to be drilled into — it
    // has to pull the view back to Root, then restore the subagent view
    // once the approval resolves.
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);
    assert!(!state.auto_switched_to_subagent);

    let id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id,
            name: "bash".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert_eq!(
        state.active_view,
        ConversationView::Root,
        "expected auto-switch to root for the root-owned approval"
    );
    assert!(state.auto_switched_to_subagent);

    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolDenied { id }),
        &empty_textarea(),
    );
    assert!(
        matches!(state.active_view, ConversationView::Subagent { run_id: r, .. } if r == run_id),
        "expected to return to the previously-viewed subagent, got {:?}",
        state.active_view
    );
    assert!(!state.auto_switched_to_subagent);
}

#[test]
fn ctrl_p_in_subagent_view_navigates_back_to_root_while_esc_does_not() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);

    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { .. }
    ));

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ParentView),
        &empty_textarea(),
    );
    assert_eq!(state.active_view, ConversationView::Root);
    assert!(effects.is_empty(), "{effects:?}");
}

#[test]
fn esc_with_non_empty_draft_in_subagent_view_clears_draft_instead_of_navigating() {
    let mut state = AppState::new();
    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &textarea_with("some draft"),
    );

    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { .. }
    ));
    assert!(matches!(effects.as_slice(), [Effect::ClearTextarea]));
}

#[test]
fn ctrl_c_while_idle_first_press_sets_double_press_abort_mode() {
    let mut state = AppState::new();
    state.mode = TuiMode::Idle;
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(
        matches!(state.mode, TuiMode::DoublePressAbort { ref return_to, .. } if matches!(**return_to, TuiMode::Idle)),
        "expected DoublePressAbort{{return_to: Idle}}, got {:?}",
        state.mode
    );
    assert!(!effects.contains(&Effect::Quit));
}

#[test]
fn ctrl_c_while_idle_second_press_returns_quit_effect() {
    let mut state = AppState::new();
    state.mode = TuiMode::DoublePressAbort {
        pressed_at: Instant::now(),
        return_to: Box::new(TuiMode::Idle),
        armed_by: ConfirmKey::CtrlC,
    };
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(effects.contains(&Effect::Quit));
}

#[test]
fn escape_after_ctrl_c_while_idle_clears_draft_instead_of_confirming_quit() {
    // Regression: pressing ctrl-c once (arming the quit confirm), then
    // Esc, must not be treated as the confirming second press. Esc
    // dismisses the pending quit and clears the draft instead.
    let mut state = AppState::new();
    state.mode = TuiMode::Idle;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(matches!(state.mode, TuiMode::DoublePressAbort { .. }));

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(!effects.contains(&Effect::Quit));
    assert_eq!(state.mode, TuiMode::Idle);
}

#[test]
fn ctrl_c_after_escape_while_streaming_does_not_quit() {
    // Regression: pressing Esc once (arming the cancel-only confirm),
    // then ctrl-c, must not be treated as ctrl-c's confirming second
    // press. ctrl-c instead starts its own fresh confirm window.
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(matches!(
        state.mode,
        TuiMode::DoublePressAbort {
            armed_by: ConfirmKey::Escape,
            ..
        }
    ));

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(!effects.contains(&Effect::StopAgent));
    assert!(!state.aborting_exit);
    assert!(matches!(
        state.mode,
        TuiMode::DoublePressAbort {
            armed_by: ConfirmKey::CtrlC,
            ..
        }
    ));
}

#[test]
fn ctrl_c_while_busy_first_press_records_confirm() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(
        matches!(state.mode, TuiMode::DoublePressAbort { ref return_to, .. } if matches!(**return_to, TuiMode::Streaming)),
        "expected DoublePressAbort{{return_to: Streaming}}"
    );
    assert!(!effects.contains(&Effect::StopAgent));
}

#[test]
fn ctrl_c_while_busy_second_press_returns_stop_agent_effect() {
    let mut state = AppState::new();
    state.mode = TuiMode::DoublePressAbort {
        pressed_at: Instant::now(),
        return_to: Box::new(TuiMode::Streaming),
        armed_by: ConfirmKey::CtrlC,
    };
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(effects.contains(&Effect::StopAgent));
    assert_eq!(state.mode, TuiMode::Aborting);
    assert!(
        state.aborting_exit,
        "aborting_exit must be set after double-press ctrl-c while busy"
    );
}

#[test]
fn double_ctrl_c_while_streaming_quits_after_stream_cancelled() {
    let mut state = AppState::new();
    // First ctrl-c: enters DoublePressAbort.
    state.mode = TuiMode::Streaming;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    // Second ctrl-c: sends StopAgent and sets aborting_exit.
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(effects.contains(&Effect::StopAgent));
    assert!(state.aborting_exit);
    // StreamCancelled arrives: must emit Quit.
    let effects = update(
        &mut state,
        TuiEvent::Domain(DomainEvent::StreamCancelled),
        &empty_textarea(),
    );
    assert!(
        effects.contains(&Effect::Quit),
        "StreamCancelled after double ctrl-c while streaming must emit Quit"
    );
}

#[test]
fn double_ctrl_c_while_tool_running_quits_after_tool_killed() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    // First ctrl-c.
    update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    // Second ctrl-c: stop agent, set aborting_exit.
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(effects.contains(&Effect::StopAgent));
    assert!(state.aborting_exit);
    // ToolKilled arrives (no StreamCancelled because no HTTP stream was active).
    let effects = update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolKilled {
            id: Uuid::new_v4(),
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(
        effects.contains(&Effect::Quit),
        "ToolKilled after double ctrl-c while tool running must emit Quit"
    );
    assert_eq!(state.mode, TuiMode::Idle, "mode must return to Idle");
}

#[test]
fn ctrl_c_while_tool_approval_denies_tool() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "test_tool".to_string(),
    };
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(effects.contains(&Effect::DenyTool {
        id: tool_id,
        reason: String::new(),
    }));
    assert!(effects.contains(&Effect::RestoreSlashOverlay));
    assert_eq!(state.focus, Focus::MainInput);
}

#[test]
fn escape_while_help_open_closes_help() {
    let mut state = AppState::new();
    state.focus = Focus::HelpPopup;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::MainInput);
}

#[test]
fn escape_while_tool_approval_only_drops_button_focus() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "test_tool".to_string(),
    };
    state.prompt_button_focus = Some(PromptButton::Deny);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(effects.is_empty());
    assert_eq!(state.prompt_button_focus, None);
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
}

fn grant_command(words: &[&str]) -> crate::grants::CommandStatement {
    crate::grants::CommandStatement::Command {
        command: crate::grants::CommandSubject {
            tokens: words
                .iter()
                .map(|word| crate::grants::CommandToken::new(*word, false))
                .collect(),
            launch_directory: std::path::PathBuf::from("/work"),
            launch_directory_is_current: true,
            has_unquoted_expansion: false,
            has_variable_assignment_prefix: false,
        },
        policy_approved: false,
    }
}

fn grant_draft(rule: &str) -> crate::grants::GrantDraft {
    crate::grants::GrantDraft {
        tool: crate::grants::GrantTool::Bash,
        name: None,
        rule: Some(rule.to_string()),
    }
}

/// A bash call `make test && cargo build` with one proposed rule per command.
fn grant_preview(id: Uuid) -> crate::agent::GrantPreview {
    crate::agent::GrantPreview {
        id,
        rows: vec![grant_draft("make test"), grant_draft("cargo build")],
        already_allowed: 0,
        other_parts: false,
        refusal: None,
        persistent_unavailable: None,
        marker_to_create: None,
        subjects: crate::grants::GrantSubjects::Commands(vec![
            grant_command(&["make", "test"]),
            grant_command(&["cargo", "build"]),
        ]),
        workspace_root: std::path::PathBuf::from("/work"),
    }
}

fn state_with_grant_dialog(
    preview_for: impl FnOnce(Uuid) -> crate::agent::GrantPreview,
) -> (AppState, Uuid) {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "bash".to_string(),
    };
    state.open_grant_dialog(preview_for(tool_id));
    (state, tool_id)
}

fn press(state: &mut AppState, code: KeyCode) -> Vec<Effect> {
    update(
        state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(code))),
        &empty_textarea(),
    )
}

#[test]
fn double_clicking_a_rule_starts_editing_it_without_cycling_the_selection() {
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    state.click_grant_rule(1);
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(dialog.editing.is_none());
    assert_eq!(
        dialog.focused,
        crate::tui_reducer_state::GrantDialogFocus::Row(1)
    );
    let selection = dialog.rows[1].selection;
    state.click_grant_rule(1);
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert_eq!(dialog.editing.as_ref().map(|edit| edit.row), Some(1));
    assert_eq!(dialog.rows[1].selection, selection);
}

#[test]
fn the_grant_button_requests_a_preview_and_keeps_the_prompt() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "bash".to_string(),
    };
    state.prompt_button_focus = Some(PromptButton::Grant);
    let effects = press(&mut state, KeyCode::Enter);
    assert_eq!(effects, vec![Effect::RequestGrantPreview { id: tool_id }]);
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
    assert!(state.grant_dialog.is_none());
}

fn grant_request(rule: &str, scope: crate::grants::GrantScope) -> crate::grants::GrantRequest {
    crate::grants::GrantRequest {
        draft: grant_draft(rule),
        scope,
    }
}

#[test]
fn the_grant_dialog_confirms_every_row_as_temporary_by_default_once() {
    use crate::grants::GrantScope::Temporary;
    let (mut state, tool_id) = state_with_grant_dialog(grant_preview);
    let effects = press(&mut state, KeyCode::Enter);
    assert_eq!(
        effects,
        vec![Effect::GrantTool {
            id: tool_id,
            requests: vec![
                grant_request("make test", Temporary),
                grant_request("cargo build", Temporary)
            ],
            reload_snapshot: false,
        }]
    );
    assert!(state.grant_dialog.is_some());
    assert!(press(&mut state, KeyCode::Enter).is_empty());
}

#[test]
fn rows_are_selected_per_row_and_an_empty_selection_cannot_be_confirmed() {
    use crate::grants::GrantScope::Persistent;
    let (mut state, tool_id) = state_with_grant_dialog(grant_preview);
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Char(' '));
    press(&mut state, KeyCode::Tab);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().rows[1].selection,
        GrantRowSelection::OneTime
    );
    let effects = press(&mut state, KeyCode::Enter);
    assert_eq!(
        effects,
        vec![Effect::GrantTool {
            id: tool_id,
            requests: vec![grant_request("make test", Persistent)],
            reload_snapshot: false,
        }]
    );
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    for row in 0..2 {
        state.focus_grant_row(row);
        press(&mut state, KeyCode::Left);
    }
    press(&mut state, KeyCode::Tab);
    assert!(press(&mut state, KeyCode::Enter).is_empty());
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Tab);
    assert_eq!(press(&mut state, KeyCode::Enter).len(), 1);
}

#[test]
fn the_rule_caret_moves_and_edits_happen_at_the_caret() {
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Enter);
    let rule = |state: &AppState| {
        state.grant_dialog.as_ref().unwrap().rows[0]
            .draft
            .rule
            .clone()
            .unwrap()
    };
    press(&mut state, KeyCode::Home);
    press(&mut state, KeyCode::Char('x'));
    assert_eq!(rule(&state), "xmake test");
    press(&mut state, KeyCode::Delete);
    press(&mut state, KeyCode::Delete);
    assert_eq!(rule(&state), "xke test");
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Left);
    press(&mut state, KeyCode::Backspace);
    assert_eq!(rule(&state), "ke test");
    press(&mut state, KeyCode::End);
    press(&mut state, KeyCode::Char('!'));
    assert_eq!(rule(&state), "ke test!");
    assert_eq!(
        state
            .grant_dialog
            .as_ref()
            .unwrap()
            .editing
            .as_ref()
            .map(|edit| edit.cursor),
        Some(8)
    );
}

#[test]
fn an_edited_rule_is_validated_and_restored_on_cancel() {
    use crate::grants::GrantScope::Temporary;
    let (mut state, tool_id) = state_with_grant_dialog(grant_preview);
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Enter);
    update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(crossterm::event::KeyEvent::new(
            KeyCode::Char('u'),
            KeyModifiers::CONTROL,
        ))),
        &empty_textarea(),
    );
    for character in "git push".chars() {
        press(&mut state, KeyCode::Char(character));
    }
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(dialog.row_error(0).is_some());
    assert!(!dialog.can_confirm());
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert_eq!(dialog.rows[0].draft.rule.as_deref(), Some("make test"));
    assert!(dialog.editing.is_none());

    press(&mut state, KeyCode::Enter);
    press(&mut state, KeyCode::Backspace);
    press(&mut state, KeyCode::Backspace);
    press(&mut state, KeyCode::Backspace);
    press(&mut state, KeyCode::Backspace);
    press(&mut state, KeyCode::Char('*'));
    press(&mut state, KeyCode::Enter);
    state.focus_grant_row(1);
    press(&mut state, KeyCode::Left);
    let effects = press(&mut state, KeyCode::Tab);
    assert!(effects.is_empty());
    let effects = press(&mut state, KeyCode::Enter);
    assert_eq!(
        effects,
        vec![Effect::GrantTool {
            id: tool_id,
            requests: vec![grant_request("make *", Temporary)],
            reload_snapshot: false,
        }]
    );
}

#[test]
fn a_path_grant_dialog_reports_hidden_target_and_tilde_causes() {
    use crate::tui_reducer_state::GrantRowSelection;
    let marker = crate::grants::GrantSubjects::Single(crate::grants::GrantSubject::Path(
        std::path::PathBuf::from(
            "/home/user/.cargo/registry/src/crates/index.example-1.2.3/.cargo-ok",
        ),
    ));
    let path_draft = |rule: &str| crate::grants::GrantDraft {
        tool: crate::grants::GrantTool::Search,
        name: None,
        rule: Some(rule.to_string()),
    };
    let preview_for = |id: Uuid| crate::agent::GrantPreview {
        id,
        rows: vec![path_draft("/home/user/.cargo/registry/src/**")],
        already_allowed: 0,
        other_parts: false,
        refusal: None,
        persistent_unavailable: None,
        marker_to_create: None,
        subjects: marker.clone(),
        workspace_root: std::path::PathBuf::from("/home/user"),
    };
    let (mut state, _) = state_with_grant_dialog(preview_for);
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(!dialog.can_confirm());
    let reason = dialog.confirm_disabled_reason().expect("a reason");
    assert!(
        reason.contains("hidden file"),
        "the hidden-basename mismatch names the cause, {reason:?}"
    );

    // Keeping the edited explicit-basename rule re-enables confirmation.
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Enter);
    if let Some(dialog) = state.grant_dialog.as_mut() {
        dialog.rows[0].draft.rule = Some("/home/user/.cargo/registry/src/**/.cargo-ok".to_string());
    }
    assert!(press(&mut state, KeyCode::Enter).is_empty(), "enter keeps");
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(dialog.can_confirm());
    assert!(dialog.confirm_disabled_reason().is_none());

    // While the tilde rule is edited the disabled reason names the edit.
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Enter);
    if let Some(dialog) = state.grant_dialog.as_mut() {
        dialog.rows[0].draft.rule = Some("~/notes".to_string());
    }
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(!dialog.can_confirm());
    let reason = dialog.confirm_disabled_reason().expect("a reason");
    assert!(
        reason.contains("Enter"),
        "while editing, the reason explains how to keep, {reason:?}"
    );
    press(&mut state, KeyCode::Enter);
    let dialog = state.grant_dialog.as_ref().unwrap();
    let reason = dialog.confirm_disabled_reason().expect("a reason");
    assert!(
        reason.contains("hidden file"),
        "after keeping, the uncovered hidden target is the cause: {reason:?}"
    );
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert_eq!(
        dialog.rows[0].selection,
        GrantRowSelection::Temporary,
        "the kept rule stays selected as drafted"
    );
}

#[test]
fn confirming_after_a_failed_grant_retries_saving_without_reloading() {
    use crate::grants::GrantScope::Persistent;
    let (mut state, tool_id) = state_with_grant_dialog(grant_preview);
    for row in 0..2 {
        state.focus_grant_row(row);
        press(&mut state, KeyCode::Right);
    }
    press(&mut state, KeyCode::Tab);
    press(&mut state, KeyCode::Enter);
    state.grant_dialog_failed(tool_id, "file changed".to_string(), true);
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(!dialog.awaiting_answer);
    assert!(dialog.failure.is_some());
    // The failure focused the reload button; go back to Grant first.
    state.cycle_grant_focus(true);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        crate::tui_reducer_state::GrantDialogFocus::Confirm
    );
    let effects = press(&mut state, KeyCode::Enter);
    assert!(matches!(
        effects.as_slice(),
        [Effect::GrantTool { reload_snapshot: false, requests, .. }]
            if requests.iter().all(|request| request.scope == Persistent)
    ));
    state.grant_dialog_failed(tool_id, "disk full".to_string(), false);
    assert!(matches!(
        press(&mut state, KeyCode::Enter).as_slice(),
        [Effect::GrantTool {
            reload_snapshot: false,
            ..
        }]
    ));
    state.grant_dialog_failed(tool_id, "disk full".to_string(), false);
    for row in 0..2 {
        state.focus_grant_row(row);
        press(&mut state, KeyCode::Left);
    }
    assert!(state
        .grant_dialog
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .all(|row| row.selection == GrantRowSelection::Temporary));
    state.grant_dialog_failed(Uuid::new_v4(), "other".to_string(), false);
    assert_eq!(
        state
            .grant_dialog
            .as_ref()
            .unwrap()
            .failure
            .as_ref()
            .unwrap()
            .reason,
        "disk full"
    );
}

#[test]
fn a_reloadable_failure_focuses_the_reload_button_and_reloading_sends_no_approval() {
    use crate::tui_reducer_state::GrantDialogFocus;
    let (mut state, tool_id) = state_with_grant_dialog(grant_preview);
    state.grant_dialog_failed(tool_id, "file changed".to_string(), true);
    // The reloadable failure moves the keyboard focus onto the reload button,
    // which sits between Grant and Back in the tab cycle.
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        GrantDialogFocus::Reload
    );
    press(&mut state, KeyCode::Tab);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        GrantDialogFocus::Back
    );
    press(&mut state, KeyCode::BackTab);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        GrantDialogFocus::Reload
    );
    // Its activation reloads the grant file without approving anything.
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        vec![Effect::ReloadGrants]
    );

    // A non-reloadable failure offers no reload stop and its activation does
    // nothing; the tab cycle goes Grant → Back without it.
    state.grant_dialog_failed(tool_id, "disk full".to_string(), false);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        GrantDialogFocus::Confirm
    );
    press(&mut state, KeyCode::Tab);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        GrantDialogFocus::Back
    );
    press(&mut state, KeyCode::BackTab);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        GrantDialogFocus::Confirm
    );
    assert!(state.reload_grant_dialog().is_empty());
}

#[test]
fn grant_after_a_reloadable_failure_no_longer_reloads_and_reload_clears_nothing() {
    use crate::grants::GrantScope::Persistent;
    let (mut state, tool_id) = state_with_grant_dialog(grant_preview);
    for row in 0..2 {
        state.focus_grant_row(row);
        press(&mut state, KeyCode::Right);
    }
    press(&mut state, KeyCode::Tab);
    press(&mut state, KeyCode::Enter);
    state.grant_dialog_failed(tool_id, "file changed".to_string(), true);
    // Reloading keeps the failure note and the selected rows; nothing is
    // approved and the approval stays pending. A toast confirms the reload.
    let effects = state.reload_grant_dialog();
    assert_eq!(effects, vec![Effect::ReloadGrants]);
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(dialog.failure.is_some());
    assert!(!dialog.awaiting_answer);
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
    assert_eq!(
        state.toast.as_ref().map(|(message, _)| message.as_str()),
        Some("✓ Reloaded grants.toml as the base to save into.")
    );
    // A second reload is refused: the used button is muted and inert until a
    // further failure re-offers it.
    assert!(state.reload_grant_dialog().is_empty());
    assert!(
        state
            .grant_dialog
            .as_ref()
            .unwrap()
            .failure
            .as_ref()
            .unwrap()
            .reloaded
    );
    // Focus stays on the used Reload stop; the cycle treats it as Grant, so
    // moving backward lands on Row(0) and a forward step reaches Back. Move
    // focus explicitly to Grant before confirming; the plain confirm retries
    // the save without reloading the file.
    state.focus_grant_row(0);
    state.cycle_grant_focus(false);
    assert_eq!(
        state.grant_dialog.as_ref().unwrap().focused,
        crate::tui_reducer_state::GrantDialogFocus::Confirm
    );
    let effects = press(&mut state, KeyCode::Enter);
    assert!(matches!(
        effects.as_slice(),
        [Effect::GrantTool { reload_snapshot: false, requests, .. }]
            if requests.iter().all(|request| request.scope == Persistent)
    ));
}

#[test]
fn the_grant_dialog_goes_back_without_resolving_the_prompt() {
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    press(&mut state, KeyCode::Tab);
    assert!(press(&mut state, KeyCode::Enter).is_empty());
    assert!(state.grant_dialog.is_none());

    state.open_grant_dialog(grant_preview(match &state.focus {
        Focus::ToolApproval { tool_id, .. } => *tool_id,
        _ => unreachable!(),
    }));
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(effects.is_empty());
    assert!(state.grant_dialog.is_none());
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
}

#[test]
fn clicking_back_while_editing_restores_the_rule_like_esc() {
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Enter);
    for character in "git push".chars() {
        press(&mut state, KeyCode::Char(character));
    }
    // Simulate the drawn Back button's hit area, as the View records it.
    state.layout.grant_dialog.back_button = ratatui::layout::Rect::new(10, 5, 12, 1);
    let effects = update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            column: 12,
            row: 5,
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    assert!(effects.is_empty(), "{effects:?}");
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(dialog.editing.is_none(), "the click ended the edit");
    assert_eq!(
        dialog.rows[0].draft.rule.as_deref(),
        Some("make test"),
        "the edit was restored, not kept"
    );
    // A further Back click (now unedited) still leaves the dialog for the
    // approval prompt.
    let effects = update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            column: 12,
            row: 5,
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    assert!(effects.is_empty());
    assert!(state.grant_dialog.is_none());
}

#[test]
fn reload_click_is_refused_while_a_rule_is_edited() {
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    state.grant_dialog_failed(
        state
            .grant_dialog
            .as_ref()
            .map(|dialog| dialog.preview.id)
            .unwrap(),
        "file changed".to_string(),
        true,
    );
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Enter);
    state.layout.grant_dialog.reload_button = ratatui::layout::Rect::new(30, 5, 14, 1);
    let effects = update(
        &mut state,
        TuiEvent::Mouse(crossterm::event::MouseEvent {
            column: 32,
            row: 5,
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            modifiers: KeyModifiers::NONE,
        }),
        &empty_textarea(),
    );
    assert!(
        effects.is_empty(),
        "editing keeps the reload inert: {effects:?}"
    );
    let dialog = state.grant_dialog.as_ref().unwrap();
    assert!(dialog.editing.is_some(), "the edit stays active");
    assert!(
        dialog
            .failure
            .as_ref()
            .is_some_and(|failure| !failure.reloaded),
        "no reload happened: `reloaded` stayed false"
    );
}

#[test]
fn the_grant_dialog_refuses_what_cannot_be_granted() {
    let (mut state, _) = state_with_grant_dialog(|id| crate::agent::GrantPreview {
        refusal: Some("this call cannot be granted".to_string()),
        ..grant_preview(id)
    });
    assert!(press(&mut state, KeyCode::Enter).is_empty());
    assert!(state.grant_dialog.is_some());

    let (mut state, _) = state_with_grant_dialog(|id| crate::agent::GrantPreview {
        persistent_unavailable: Some("no profile directory".to_string()),
        ..grant_preview(id)
    });
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Right);
    assert!(state
        .grant_dialog
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .all(|row| row.selection != GrantRowSelection::Persistent));
}

#[test]
fn the_grant_dialog_scrolls_within_the_drawn_content() {
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    state.layout.grant_dialog.maximum_scroll = 3;
    state.layout.grant_dialog.body_rows = 4;
    press(&mut state, KeyCode::PageDown);
    assert_eq!(state.grant_dialog.as_ref().unwrap().scroll_offset, 3);
    state.scroll_grant_dialog(-1);
    assert_eq!(state.grant_dialog.as_ref().unwrap().scroll_offset, 2);
    press(&mut state, KeyCode::Home);
    assert_eq!(state.grant_dialog.as_ref().unwrap().scroll_offset, 0);
    press(&mut state, KeyCode::End);
    assert_eq!(state.grant_dialog.as_ref().unwrap().scroll_offset, 3);
}

#[test]
fn ctrl_c_in_the_grant_dialog_goes_back_without_quitting() {
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::CtrlC),
        &empty_textarea(),
    );
    assert!(effects.is_empty(), "{effects:?}");
    assert!(state.grant_dialog.is_none());
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
}

#[test]
fn a_grant_dialog_for_another_prompt_is_not_opened() {
    let mut state = AppState::new();
    state.focus = Focus::ToolApproval {
        tool_id: Uuid::new_v4(),
        tool_name: "bash".to_string(),
    };
    state.open_grant_dialog(grant_preview(Uuid::new_v4()));
    assert!(state.grant_dialog.is_none());
}

#[test]
fn escape_while_busy_empty_input_triggers_confirm() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(
        matches!(state.mode, TuiMode::DoublePressAbort { .. }),
        "expected DoublePressAbort after first Escape"
    );
    // Second press → stop agent but stay in TUI (mode should be Aborting
    // for visual feedback, but aborting_exit must stay false).
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(effects.contains(&Effect::StopAgent));
    assert!(
        matches!(state.mode, TuiMode::Aborting),
        "Esc second press must set Aborting for visual feedback"
    );
    assert!(
        !state.aborting_exit,
        "Esc second press must not set aborting_exit — TUI must stay open"
    );
}

#[test]
fn show_help_toggles_focus_to_help_popup() {
    let mut state = AppState::new();
    state.focus = Focus::MainInput;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowHelp),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::HelpPopup);
    update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowHelp),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::MainInput);
}

#[test]
fn stop_signal_quits_when_idle_in_every_focus() {
    for focus in [Focus::MainInput, Focus::HelpPopup] {
        let mut state = AppState::new();
        state.focus = focus.clone();
        let effects = update(
            &mut state,
            TuiEvent::Input(InputEvent::StopSignal),
            &empty_textarea(),
        );
        assert_eq!(effects, vec![Effect::Quit], "focus {focus:?}");
        assert_eq!(state.mode, TuiMode::Idle, "focus {focus:?}");
    }
}

#[test]
fn stop_signal_stops_busy_agent_in_every_focus() {
    let tool_id = Uuid::new_v4();
    let busy_cases = [
        (TuiMode::Pending, Focus::MainInput),
        (TuiMode::Streaming, Focus::MainInput),
        (TuiMode::Streaming, Focus::HelpPopup),
        (
            TuiMode::Streaming,
            Focus::ToolApproval {
                tool_id,
                tool_name: "shell".to_string(),
            },
        ),
        (
            TuiMode::ClarifyPending {
                id: Uuid::new_v4(),
                question: "which?".to_string(),
                context: None,
                choices: None,
            },
            Focus::MainInput,
        ),
    ];
    for (mode, focus) in busy_cases {
        let mut state = AppState::new();
        state.mode = mode.clone();
        state.focus = focus.clone();
        let effects = update(
            &mut state,
            TuiEvent::Input(InputEvent::StopSignal),
            &empty_textarea(),
        );
        assert_eq!(effects, vec![Effect::StopAgent], "{mode:?} / {focus:?}");
        assert_eq!(state.mode, TuiMode::Aborting, "{mode:?} / {focus:?}");
        assert!(state.aborting_exit, "{mode:?} / {focus:?}");
    }
}

#[test]
fn stop_signal_stops_idle_root_while_subagent_still_runs() {
    let mut state = AppState::new();
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: Uuid::new_v4(),
        name: crate::agent::tools::spawn_subagent::SpawnSubagentTool::NAME.to_string(),
        state: Box::new(ToolCallState::Running {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            progress_arguments: vec![],
        }),
        collapsed: false,
    });
    assert_eq!(state.mode, TuiMode::Idle);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::StopSignal),
        &empty_textarea(),
    );
    assert_eq!(effects, vec![Effect::StopAgent]);
    assert_eq!(state.mode, TuiMode::Aborting);
    assert!(state.aborting_exit);
}

#[test]
fn enter_with_text_returns_submit_prompt_effect() {
    let mut state = AppState::new();
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea_with("hello"),
    );
    assert!(effects.contains(&Effect::SubmitPrompt { steer: false }));
    assert!(effects.contains(&Effect::ClearTextarea));
}

#[test]
fn enter_with_text_in_subagent_view_is_a_no_op() {
    // Regression test: Enter must not silently steer the *root* agent
    // while the user is looking at a subagent's drill-in transcript —
    // there is no visual confirmation of which conversation the message
    // would go to, and the subagent conversation itself does not accept
    // input.
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea_with("hello"),
    );

    assert!(effects.is_empty(), "expected no effects, got {effects:?}");
    assert!(
        state.queued_steer_texts.is_empty(),
        "must not queue a steer to the root agent"
    );
    assert_eq!(
        state.mode,
        TuiMode::Streaming,
        "must not touch the root agent's TuiMode"
    );
}

#[test]
fn enter_while_approval_without_button_focus_does_nothing() {
    let mut state = AppState::new();
    state.focus = Focus::ToolApproval {
        tool_id: Uuid::new_v4(),
        tool_name: "test_tool".to_string(),
    };
    for text in ["", "deny reason"] {
        let effects = update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
            &textarea_with(text),
        );
        assert!(effects.is_empty(), "{effects:?}");
        assert!(matches!(state.focus, Focus::ToolApproval { .. }));
    }
}

#[test]
fn tab_cycles_approval_buttons_and_enter_activates_the_focused_one() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "test_tool".to_string(),
    };
    let tab = TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Tab)));
    update(&mut state, tab.clone(), &empty_textarea());
    assert_eq!(state.prompt_button_focus, Some(PromptButton::Approve));
    update(&mut state, tab.clone(), &empty_textarea());
    assert_eq!(state.prompt_button_focus, Some(PromptButton::Deny));
    update(&mut state, tab.clone(), &empty_textarea());
    assert_eq!(state.prompt_button_focus, Some(PromptButton::Grant));
    update(&mut state, tab, &empty_textarea());
    assert_eq!(state.prompt_button_focus, Some(PromptButton::Approve));

    // Approve leaves the typed text alone.
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea_with("ignored"),
    );
    assert_eq!(
        effects,
        vec![
            Effect::ApproveTool { id: tool_id },
            Effect::RestoreSlashOverlay
        ]
    );
}

#[test]
fn enter_on_focused_deny_uses_and_clears_the_text() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "test_tool".to_string(),
    };
    state.prompt_button_focus = Some(PromptButton::Deny);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea_with("deny reason"),
    );
    assert_eq!(
        effects,
        vec![
            Effect::DenyTool {
                id: tool_id,
                reason: "deny reason".to_string(),
            },
            Effect::ClearTextarea,
            Effect::RestoreSlashOverlay,
        ]
    );
}

#[test]
fn clarify_digit_passes_through_to_textarea() {
    let mut state = AppState::new();
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick one".to_string(),
        context: None,
        choices: Some(vec!["alpha".to_string(), "beta".to_string()]),
    };
    let key = key_event(KeyCode::Char('2'));
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key)),
        &empty_textarea(),
    );
    assert_eq!(
        effects,
        vec![Effect::TextareaKey(key_event(KeyCode::Char('2')))]
    );
}

#[test]
fn clarify_enter_answers_only_with_ok_focused() {
    let mut state = AppState::new();
    let clarify_id = Uuid::new_v4();
    state.mode = TuiMode::ClarifyPending {
        id: clarify_id,
        question: "Pick one".to_string(),
        context: None,
        choices: None,
    };
    let enter = TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter)));
    let effects = update(
        &mut state,
        enter.clone(),
        &textarea_with("free-form answer"),
    );
    assert!(effects.is_empty());
    assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));

    update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Tab))),
        &empty_textarea(),
    );
    assert_eq!(state.prompt_button_focus, Some(PromptButton::ClarifyOk));
    let effects = update(&mut state, enter, &textarea_with("free-form answer"));
    assert_eq!(state.mode, TuiMode::Pending);
    assert_eq!(
        effects,
        vec![
            Effect::AnswerClarify {
                id: clarify_id,
                answer: "free-form answer".to_string(),
            },
            Effect::ClearTextarea,
            Effect::RestoreSlashOverlay,
        ]
    );
}

#[test]
fn clarify_cancel_button_aborts_question_but_esc_does_not() {
    let mut state = AppState::new();
    let clarify_id = Uuid::new_v4();
    state.mode = TuiMode::ClarifyPending {
        id: clarify_id,
        question: "Pick one".to_string(),
        context: None,
        choices: None,
    };
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(effects.is_empty());

    state.prompt_button_focus = Some(PromptButton::ClarifyCancel);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &empty_textarea(),
    );
    assert_eq!(state.mode, TuiMode::Pending);
    assert!(effects.contains(&Effect::AbortClarify { id: clarify_id }));
    assert!(effects.contains(&Effect::RestoreSlashOverlay));
}

#[test]
fn clarify_esc_with_non_empty_input_clears_input_and_button_focus() {
    let mut state = AppState::new();
    state.mode = TuiMode::ClarifyPending {
        id: Uuid::new_v4(),
        question: "Pick one".to_string(),
        context: None,
        choices: None,
    };
    state.prompt_button_focus = Some(PromptButton::ClarifyOk);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &textarea_with("partial answer"),
    );
    assert_eq!(state.prompt_button_focus, None);
    assert!(
        matches!(state.mode, TuiMode::ClarifyPending { .. }),
        "mode must stay ClarifyPending when input is not empty"
    );
    assert_eq!(effects, vec![Effect::ClearTextarea]);
}

#[test]
fn keyboard_in_help_mode_scrolls_help() {
    let mut state = AppState::new();
    state.focus = Focus::HelpPopup;
    state.help_popup.help_scroll_offset = 5;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Down))),
        &empty_textarea(),
    );
    assert_eq!(state.help_popup.help_scroll_offset, 6);
}

#[test]
fn closing_help_during_an_outstanding_approval_returns_to_the_approval_focus() {
    // Regression: closing the help popup used to drop focus to
    // `Focus::MainInput` even while a tool still awaited its verdict —
    // handing the slash-command-capable main input to the user and
    // hiding the approval controls.
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowHelp),
        &empty_textarea(),
    );
    assert!(effects.is_empty());
    assert!(matches!(state.focus, Focus::HelpPopup));

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert_eq!(
        state.focus,
        Focus::ToolApproval {
            tool_id,
            tool_name: "write".to_string()
        },
        "closing help must resume the approval focus while the verdict is outstanding"
    );
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::DenyTool { .. })),
        "closing help must not resolve the approval"
    );
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::RestoreSlashOverlay)),
        "closing help must not restore the input — the pause is still active"
    );
}

fn show_agents(state: &mut AppState) {
    update(
        state,
        TuiEvent::Input(InputEvent::ShowAgents),
        &empty_textarea(),
    );
}

#[test]
fn show_agents_toggles_popup_from_main_input() {
    let mut state = AppState::new();
    show_agents(&mut state);
    assert_eq!(state.focus, Focus::AgentsPopup);
    show_agents(&mut state);
    assert_eq!(state.focus, Focus::MainInput);
}

#[test]
fn agents_popup_esc_closes_and_help_key_switches_to_help() {
    let mut state = AppState::new();
    show_agents(&mut state);
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::MainInput);

    update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowHelp),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::HelpPopup);
}

#[test]
fn agents_popup_enter_switches_to_selected_subagent() {
    let mut state = AppState::new();
    let run_id = Uuid::new_v4();
    state.start_subagent_run(crate::tui_reducer_state::SubagentRunInfo {
        run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "default".to_string(),
        task: "task".to_string(),
        label: "label".to_string(),
    });
    show_agents(&mut state);
    for code in [KeyCode::Down, KeyCode::Enter] {
        update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(code))),
            &empty_textarea(),
        );
    }
    assert_eq!(state.focus, Focus::MainInput);
    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { run_id: id, .. } if id == run_id
    ));
}

#[test]
fn show_agents_from_tool_approval_returns_to_approval_on_close() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    update(
        &mut state,
        TuiEvent::Domain(DomainEvent::ToolPending {
            id: tool_id,
            name: "write".to_string(),
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            run_id: None,
        }),
        &empty_textarea(),
    );
    show_agents(&mut state);
    assert_eq!(state.focus, Focus::AgentsPopup);
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
}

fn subagent_with_pending_prompt(state: &mut AppState, prompt_id: Uuid) -> Uuid {
    let run_id = Uuid::new_v4();
    state.start_subagent_run(crate::tui_reducer_state::SubagentRunInfo {
        run_id,
        bubble_id: Uuid::new_v4(),
        agent_type: "reviewer".to_string(),
        task: "task".to_string(),
        label: "label".to_string(),
    });
    state
        .subagent_conversations
        .get_mut(&run_id)
        .unwrap()
        .messages
        .push(ChatEntry::ToolBubble {
            id: prompt_id,
            name: "bash".to_string(),
            state: Box::new(ToolCallState::Pending {
                arguments: serde_json::json!({}),
                content_sections: vec![],
                title_arguments: vec![],
            }),
            collapsed: true,
        });
    run_id
}

#[test]
fn go_to_agent_button_is_offered_and_switches_to_the_prompt_owner() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    let run_id = subagent_with_pending_prompt(&mut state, tool_id);
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "bash".to_string(),
    };
    let tab = TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Tab)));
    for expected in [
        PromptButton::Approve,
        PromptButton::Deny,
        PromptButton::Grant,
        PromptButton::GoToAgent,
    ] {
        update(&mut state, tab.clone(), &empty_textarea());
        assert_eq!(state.prompt_button_focus, Some(expected));
    }

    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &empty_textarea(),
    );

    assert!(effects.is_empty());
    assert!(matches!(
        state.active_view,
        ConversationView::Subagent { run_id: viewed, .. } if viewed == run_id
    ));
    assert_eq!(state.prompt_button_focus, None);
    // The prompt stays pending, but no longer offers the button.
    assert!(matches!(state.focus, Focus::ToolApproval { .. }));
    assert_eq!(state.prompt_owner_elsewhere(), None);
}

#[test]
fn go_to_agent_button_is_not_offered_while_viewing_the_prompt_owner() {
    let mut state = AppState::new();
    let tool_id = Uuid::new_v4();
    let run_id = subagent_with_pending_prompt(&mut state, tool_id);
    state.switch_to_subagent_view(run_id);
    state.focus = Focus::ToolApproval {
        tool_id,
        tool_name: "bash".to_string(),
    };
    let tab = TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Tab)));
    for _ in 0..4 {
        update(&mut state, tab.clone(), &empty_textarea());
    }
    assert_eq!(state.prompt_button_focus, Some(PromptButton::Approve));
}

#[test]
fn go_to_agent_from_a_subagent_view_returns_to_the_root_owning_a_clarify() {
    let mut state = AppState::new();
    let clarify_id = Uuid::new_v4();
    state.chat_entries.push(ChatEntry::ToolBubble {
        id: clarify_id,
        name: "clarify".to_string(),
        state: Box::new(ToolCallState::Running {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: vec![],
            progress_arguments: vec![],
        }),
        collapsed: true,
    });
    let run_id = subagent_with_pending_prompt(&mut state, Uuid::new_v4());
    state.switch_to_subagent_view(run_id);
    state.mode = TuiMode::ClarifyPending {
        id: clarify_id,
        question: "which?".to_string(),
        choices: None,
        context: None,
    };
    state.prompt_button_focus = Some(PromptButton::GoToAgent);

    update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &empty_textarea(),
    );

    assert_eq!(state.active_view, ConversationView::Root);
    assert!(matches!(state.mode, TuiMode::ClarifyPending { .. }));
}

#[test]
fn status_command_requests_status_for_the_viewed_agent_even_when_busy() {
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    let textarea = TextareaContext {
        text: "/status \n".into(),
        ..empty_textarea()
    };
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea,
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::ShowStatus { run_id: None })));

    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea,
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::ShowStatus { run_id: Some(id) } if *id == run_id)));
}

#[test]
fn status_chord_requests_status_from_any_focus_and_toggles_the_popup_closed() {
    let textarea = empty_textarea();
    let mut state = AppState::new();
    state.mode = TuiMode::Streaming;
    state.focus = Focus::AgentsPopup;
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowStatus),
        &textarea,
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::ShowStatus { run_id: None })));

    let run_id = tracked_subagent(&mut state);
    state.switch_to_subagent_view(run_id);
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowStatus),
        &textarea,
    );
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::ShowStatus { run_id: Some(id) } if *id == run_id)));

    state.focus = Focus::StatusPopup;
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowStatus),
        &textarea,
    );
    assert!(effects.is_empty());
    assert!(!state.show_status_popup());
}

#[test]
fn agents_chord_switches_from_the_status_popup_to_the_agents_popup() {
    let mut state = AppState::new();
    state.focus = Focus::StatusPopup;
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::ShowAgents),
        &empty_textarea(),
    );
    assert!(effects.is_empty());
    assert_eq!(state.focus, Focus::AgentsPopup);
    assert!(!state.show_status_popup());
}

#[test]
fn status_popup_escape_closes_it() {
    let mut state = AppState::new();
    state.focus = Focus::StatusPopup;
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::MainInput);
}

#[test]
fn the_board_command_opens_the_popup_and_escape_closes_it() {
    let mut state = AppState::new();
    let textarea = textarea_with("/board");
    let effects = update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(crossterm::event::KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        ))),
        &textarea,
    );
    assert_eq!(state.focus, Focus::BoardPopup);
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::ClearTextarea)));
    update(
        &mut state,
        TuiEvent::Input(InputEvent::Escape),
        &empty_textarea(),
    );
    assert_eq!(state.focus, Focus::MainInput);
}

#[test]
fn arrows_move_over_rows_only_and_tab_cycles_first_row_and_buttons() {
    use crate::tui_reducer_state::GrantDialogFocus;
    let (mut state, _) = state_with_grant_dialog(grant_preview);
    let focused = |state: &AppState| state.grant_dialog.as_ref().unwrap().focused;
    state.focus_grant_row(0);
    press(&mut state, KeyCode::Up);
    assert_eq!(focused(&state), GrantDialogFocus::Row(0));
    press(&mut state, KeyCode::Down);
    assert_eq!(focused(&state), GrantDialogFocus::Row(1));
    press(&mut state, KeyCode::Down);
    assert_eq!(focused(&state), GrantDialogFocus::Row(1));
    press(&mut state, KeyCode::Tab);
    assert_eq!(focused(&state), GrantDialogFocus::Confirm);
    press(&mut state, KeyCode::Tab);
    assert_eq!(focused(&state), GrantDialogFocus::Back);
    press(&mut state, KeyCode::Tab);
    assert_eq!(focused(&state), GrantDialogFocus::Row(0));
}
