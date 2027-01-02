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

//! The TUI event loop: multiplexes terminal actions, agent updates, timers
//! and session switches.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEventKind};
use ratatui::backend::Backend;
use ratatui::Terminal;
use ratatui_textarea::TextArea;
use tokio::select;
use tokio::sync::mpsc;
use tracing::Instrument;

use super::effects::{
    action_key, execute_effects, execute_slash_effects, split_slash_effects, PendingRunIds,
};
use super::favorites::{
    apply_engine_completion, apply_favorite_completion, start_favorite_saves, SaveCompletion,
};
use super::frame::{draw_frame, log_terminal_size_change};
use super::inline_completion::{reconcile_completion, LogicalDraftSnapshot, MutationProvenance};
use super::input::{
    app_action_to_tui_event, completion_textarea_context, configure_textarea,
    scroll_input_at_mouse, MouseDrag,
};
use super::leader::LeaderChord;
use super::models::{
    abort_pending_model_list, apply_model_list_result, resume_interrupted_model_list,
    start_model_list, start_startup_engine_check, switch_model_recording, wait_for_model_list,
    wait_for_startup_engine_check, ModelSnapshot, PendingModelList,
};
use super::runtime::TuiRuntime;
use super::sessions::{picker_mut, selection_error, SessionResult, SessionTasks};
use super::terminal::set_terminal_title;
use super::timers::{
    bubble_click_timeout, confirm_timeout, spinner_should_tick, typing_settle_timeout,
};
use super::title::trigger_title_on_stream_done;
use super::updates::{app_state_to_tui_state, prepare_subagent_replay_effects, process_one_update};
use super::{ActionOutcome, ClipboardSink, CHANNEL_CAPACITY, SPINNER_TICK_INTERVAL};
use crate::agent::{AgentCommand, AgentLoop, UiUpdate};
use crate::events::AppAction;
use crate::presenter::{self, TuiEvent};
use crate::run_outcome::RunOutcome;
use crate::tui_reducer_state::{
    AppState, DomainEvent, Effect, SlashOverlay, TuiMode, UserMessageState,
};
use crate::tui_render_state::TuiState;

/// Key presses that type `text` on one line and submit it with Enter.
fn slash_command_key_actions(text: &str) -> impl Iterator<Item = AppAction> + '_ {
    text.chars()
        .map(|character| {
            AppAction::KeyInput(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE))
        })
        .chain(std::iter::once(AppAction::KeyInput(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        ))))
}

/// Next queued startup action, else the next action from the terminal bridge.
async fn next_action(
    startup_actions: &mut std::collections::VecDeque<AppAction>,
    action_rx: &mut mpsc::Receiver<AppAction>,
) -> Option<AppAction> {
    match startup_actions.pop_front() {
        Some(action) => Some(action),
        None => action_rx.recv().await,
    }
}

pub(super) async fn run_tui_with_title<B>(
    terminal: &mut Terminal<B>,
    agent: AgentLoop,
    ui_rx: mpsc::Receiver<UiUpdate>,
    initial_prompt: Option<String>,
    mut action_rx: mpsc::Receiver<AppAction>,
    clipboard: &mut dyn ClipboardSink,
    tui_runtime: TuiRuntime,
) -> anyhow::Result<(TuiState, RunOutcome)>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut agent = agent;
    let mut ui_rx = ui_rx;
    let TuiRuntime {
        driver: title_driver,
        update_rx: mut title_update_rx,
        display_metadata,
        mut version_hint_receiver,
        input_history_limit,
        tui_config,
        exit_snapshot,
        unactivated_clones,
        startup_notice,
        mut favorite_owner,
        favorite_shutdown_reports,
    } = tui_runtime;
    let mut exit_guard = agent.exit_guard(exit_snapshot);
    let mut state = AppState::new();
    state.skill_completion_catalog = agent.skill_completion_catalog().clone();
    state.display_metadata = display_metadata;
    state.tui_config = tui_config;
    state.engine_save_context = favorite_owner.engine_save_context(
        title_driver
            .iter()
            .flat_map(|driver| driver.factory.engine_map().into_keys()),
    );
    state.enable_render_cache();
    state.board = agent.board();
    let mut textarea = TextArea::default();
    configure_textarea(&mut textarea);
    let mut replay_store = agent.store();
    state.session_title = replay_store.as_ref().map(|store| store.title());
    if let Some(store) = replay_store.as_ref() {
        // One read rebuilds both the transcript and the compaction marker's
        // position; a snapshot written before the transcript-relative
        // boundary existed simply replays without a marker.
        let mut model_changes = Vec::new();
        let mut board_events = Vec::new();
        let messages = match crate::store::Store::read_session_state(store.path()) {
            Ok(session_state) => {
                state.replay_compaction_boundary = session_state.replay_compaction_boundary();
                model_changes = session_state.model_changes;
                board_events = session_state.events;
                session_state.messages
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %store.path().display(),
                    "could not replay TUI session messages"
                );
                Vec::new()
            }
        };
        let subagent_runs = match crate::store::Store::read_subagent_runs(store.path()) {
            Ok(subagent_runs) => subagent_runs,
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %store.path().display(),
                    "could not replay subagent-run lifecycle records"
                );
                Vec::new()
            }
        };
        state.replay_messages(
            &messages,
            &subagent_runs,
            state.replay_compaction_boundary,
            &model_changes,
        );
        state.replay_board_events(&board_events);
        match store.read_past_explicit_user_messages(input_history_limit) {
            Ok(prior_messages) => state.prepend_input_history(prior_messages),
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %store.path().display(),
                    "could not load prior session input history"
                );
            }
        }
    }
    if let Some(notice) = startup_notice {
        state.push_notice_to(None, notice);
    }
    let mut cmd_tx = agent.command_sender();
    let mut engine = agent.engine();
    state.engine_display = agent.engine_display_info();

    // Driver-local tracking — not part of AppState.
    let mut mouse_pos: Option<(u16, u16)> = None;
    let mut mouse_drag = MouseDrag::default();
    let mut pending_run_ids = PendingRunIds::default();
    let mut leader_chord = LeaderChord::default();
    let mut pending_model_list: Option<PendingModelList> = None;
    let mut startup_engine_check = {
        let mut extra_targets = Vec::new();
        if let Some(driver) = &title_driver {
            if let Some(name) = driver.profile.utility_engine.as_deref() {
                if let Some(utility_engine) = driver.factory.engine(name) {
                    extra_targets.push((
                        name.to_string(),
                        format!("Utility engine '{name}'"),
                        utility_engine,
                    ));
                }
            }
            let mut agent_types: Vec<_> = driver.profile.agents.keys().collect();
            agent_types.sort();
            for agent_type in agent_types {
                let agent_config = &driver.profile.agents[agent_type];
                if let Some(name) = agent_config.engine.as_deref() {
                    if let Some(agent_engine) = driver.factory.engine(name) {
                        extra_targets.push((
                            name.to_string(),
                            format!("Agent '{agent_type}' engine '{name}'"),
                            agent_engine,
                        ));
                    }
                }
                let compaction_name = agent_config
                    .compaction
                    .as_ref()
                    .and_then(|compaction| compaction.engine.as_deref());
                if let Some(name) = compaction_name {
                    if let Some(compaction_engine) = driver.factory.engine(name) {
                        extra_targets.push((
                            name.to_string(),
                            format!("Agent '{agent_type}' compaction engine '{name}'"),
                            compaction_engine,
                        ));
                    }
                }
            }
        }
        if let Some((name, compaction_engine)) = agent.explicit_compaction_engine() {
            extra_targets.push((
                name.clone(),
                format!("Compaction engine '{name}'"),
                compaction_engine,
            ));
        }
        start_startup_engine_check(&engine, extra_targets)
    };
    let mut session_tasks = SessionTasks::new();
    let mut title_updates_open = true;
    let mut version_hints_open = version_hint_receiver.is_some();
    let mut active_title_session_id = replay_store.as_ref().map(|store| store.session_id());

    let mut handle = Some(agent.run());

    if let Some(title_driver) = &title_driver {
        title_driver.trigger(&agent);
    }

    let mut spinner_tick = tokio::time::interval(SPINNER_TICK_INTERVAL);
    spinner_tick.tick().await;

    let event_loop_result: anyhow::Result<()> = async {
    // Slash commands from `--prompt` replay as typed keys so they take the
    // exact path of an interactive submit instead of reaching the model.
    let mut startup_actions: std::collections::VecDeque<AppAction> =
        std::collections::VecDeque::new();
    if let Some(prompt) = initial_prompt {
        if crate::slash_command::parse_slash_command_invocation(&prompt).is_some() {
            startup_actions.extend(slash_command_key_actions(&prompt));
        } else if !prompt.is_empty() {
            state.push_user_bubble(prompt.clone(), UserMessageState::Sent);
            state.mode = TuiMode::Pending;
            cmd_tx.send(AgentCommand::Prompt(prompt)).await?;
        }
    }

    // Set after continuous mouse motion (wheel scroll, drag, hover) while more
    // actions are queued: a burst then costs one frame instead of one per
    // event, so scrolling or selecting in a huge draft does not lag behind
    // the mouse.
    let mut skip_frame = false;
    // Last terminal size a drawn frame observed, for the change-diffed
    // `terminal size` diagnostic log. A skipped mouse-burst frame defers both
    // the draw and the log; the reference size stays the last drawn one.
    let mut logged_terminal_size: Option<(u16, u16)> = None;
    loop {
        replay_store = agent.store();
        let completion_catalog = state.skill_completion_catalog.clone();
        reconcile_completion(
            &mut state,
            &textarea,
            &completion_catalog,
            &LogicalDraftSnapshot::capture(&textarea),
            MutationProvenance::Domain,
            None,
        );
        if !std::mem::take(&mut skip_frame) {
            log_terminal_size_change(&mut logged_terminal_size, terminal);
            draw_frame(terminal, &mut state, &mut textarea, &agent, mouse_pos)?;
        }

        let textarea_ctx = completion_textarea_context(&state, &textarea);

        select! {
            session_result = session_tasks.receiver.recv() => {
                let Some(session_result) = session_result else { continue };
                match session_result {
                    SessionResult::Listed { session_id, picker_id, result } => {
                        if agent.store().map(|store| store.session_id()) != Some(session_id) {
                            continue;
                        }
                        match result {
                            Ok((choices, diagnostics)) => {
                                if let Some(picker) = picker_mut(&mut state, picker_id) {
                                    picker.choices = choices;
                                    picker.phase = crate::tui_reducer_state::SessionPickerPhase::Ready;
                                    if !diagnostics.is_empty() {
                                        picker.error = Some(diagnostics.join("; "));
                                    }
                                    for diagnostic in diagnostics {
                                        tracing::warn!(%diagnostic, "session picker listing diagnostic");
                                    }
                                }
                            }
                            Err(error) => selection_error(&mut state, picker_id, error.to_string()),
                        }
                    }
                    SessionResult::Deleted { session_id, picker_id, deleted_id, result } => {
                        if agent.store().map(|store| store.session_id()) != Some(session_id) {
                            continue;
                        }
                        match result {
                            Ok(()) => {
                                if let Some(picker) = picker_mut(&mut state, picker_id) {
                                    picker.remove_choice(deleted_id);
                                    picker.phase = crate::tui_reducer_state::SessionPickerPhase::Ready;
                                }
                            }
                            Err(error) => selection_error(&mut state, picker_id, error.to_string()),
                        }
                        if let Some(picker) = picker_mut(&mut state, picker_id) {
                            picker.action = crate::tui_reducer_state::SessionAction::Resume;
                        }
                    }
                    SessionResult::Prepared { session_id, picker_id, created_clone, result } => {
                        let current = agent.store().map(|store| store.session_id()) == Some(session_id);
                        let wanted = current && picker_mut(&mut state, picker_id)
                            .is_some_and(|picker| picker.phase == crate::tui_reducer_state::SessionPickerPhase::Preparing);
                        match result {
                            Ok(mut prepared) if wanted => {
                                abort_pending_model_list(&mut pending_model_list);
                                let shutdown = async {
                                    cmd_tx.send(AgentCommand::Shutdown).await?;
                                    let mut old_handle = handle.take().expect("active runtime");
                                    // Drain old updates while joining so its bounded UI channel cannot deadlock shutdown.
                                    loop {
                                        select! {
                                            context = &mut old_handle => { drop(context??); break; }
                                            Some(_) = ui_rx.recv() => {}
                                        }
                                    }
                                    anyhow::Ok(())
                                }.await;
                                if let Err(error) = shutdown {
                                    if let Some(clone_id) = created_clone {
                                        report_unactivated_clone(&mut state, &unactivated_clones, clone_id);
                                    }
                                    return Err(error);
                                }
                                agent = prepared.agent;
                                ui_rx = prepared.updates;
                                cmd_tx = agent.command_sender();
                                engine = agent.engine();
                                if let Some(previous_store) = exit_guard
                                    .current_store
                                    .lock()
                                    .expect("current store mutex")
                                    .as_ref()
                                {
                                    previous_store.discard_if_empty();
                                }
                                exit_guard.current_store = agent.current_store_handle();
                                let display_metadata = state.display_metadata.clone();
                                let tui_config = state.tui_config.clone();
                                let engine_save_context = state.engine_save_context.clone();
                                state = AppState::new();
                                state.skill_completion_catalog =
                                    agent.skill_completion_catalog().clone();
                                state.display_metadata = display_metadata;
                                state.tui_config = tui_config;
                                state.engine_save_context = engine_save_context;
                                state.enable_render_cache();
                                state.board = agent.board();
                                state.replay_compaction_boundary = prepared.transcript.replay_compaction_boundary();
                                state.replay_messages(&prepared.transcript.messages, &prepared.subagent_runs, state.replay_compaction_boundary, &prepared.transcript.model_changes);
                                state.replay_board_events(&prepared.transcript.events);
                                state.prepend_input_history(std::mem::take(&mut prepared.input_history));
                                state.engine_display = agent.engine_display_info();
                                pending_run_ids = PendingRunIds::default();
                                mouse_drag = MouseDrag::default();
                                super::input::clear_textarea(&mut textarea);
                                replay_store = agent.store();
                                active_title_session_id = replay_store.as_ref().map(|store| store.session_id());
                                if let Some(store) = replay_store.as_ref() {
                                    state.session_title = Some(store.title());
                                    let configuration = engine.config();
                                    store.record_model_changed(&configuration.provider_connection, &configuration.model, &crate::store::ModelParameters::from_engine(engine.as_ref()));
                                    if let Err(error) = set_terminal_title(Some(&store.title())) {
                                        tracing::warn!(%error, "could not set activated session title");
                                    }
                                    tracing::info!(session_id = %store.session_id(), cloned = created_clone.is_some(), "session activated");
                                }
                                handle = Some(agent.run());
                                if let Some(driver) = &title_driver { driver.trigger(&agent); }
                            }
                            result => {
                                let newer_preparation = [
                                    Some(&state.slash_overlay),
                                    state.parked_slash_overlay.as_ref(),
                                ].into_iter().flatten().any(|overlay| matches!(
                                    overlay, SlashOverlay::SessionPicker(picker)
                                    if picker.phase == crate::tui_reducer_state::SessionPickerPhase::Preparing && picker.identity != picker_id
                                ));
                                if current && !newer_preparation
                                {
                                    if let Err(error) = cmd_tx.try_send(AgentCommand::CancelSessionSwitch) {
                                        tracing::warn!(%error, "could not release session replacement barrier");
                                        state.push_notice(format!("Could not release session replacement barrier: {error}"));
                                    }
                                }
                                if let Err(error) = result {
                                    if wanted { selection_error(&mut state, picker_id, error.to_string()); }
                                }
                                if let Some(clone_id) = created_clone {
                                    report_unactivated_clone(&mut state, &unactivated_clones, clone_id);
                                }
                            }
                        }
                    }
                }
            }
            title_update = title_update_rx.recv(), if title_updates_open => {
                match title_update {
                    Some(update) if active_title_session_id == Some(update.session_id) => {
                        state.session_title = Some(update.title.clone());
                        if let Err(error) = set_terminal_title(Some(&update.title)) {
                            tracing::warn!(
                                %error,
                                "could not update the terminal title with the session title"
                            );
                        }
                    }
                    Some(update) => {
                        tracing::debug!(
                            session_id = %update.session_id,
                            stage = "stale_terminal_update",
                            "ignored a session-title update for an inactive session"
                        );
                    }
                    None => {
                        title_updates_open = false;
                    }
                }
            }

            version_hint = async {
                match version_hint_receiver.as_mut() {
                    Some(receiver) => receiver.recv().await,
                    None => std::future::pending().await,
                }
            }, if version_hints_open => {
                match version_hint {
                    Some(hint) => state.display_metadata.new_version_hint = Some(hint),
                    None => version_hints_open = false,
                }
            }

            save_completion = favorite_owner.next_completion() => {
                // Applied whatever the popup or session currently shows: the
                // owner and its membership outlive every AppState.
                match save_completion {
                    SaveCompletion::Favorite(completion) => {
                        apply_favorite_completion(&mut state, &engine, &completion);
                    }
                    SaveCompletion::Engine(completion) => {
                        let follow_up = apply_engine_completion(
                            &mut state,
                            &completion,
                            &favorite_owner,
                            title_driver.as_ref(),
                            &engine,
                        );
                        if follow_up.picker_closed {
                            super::input::clear_textarea(&mut textarea);
                        }
                        if let Some(selection) = follow_up.activation {
                            let unchanged_from = follow_up
                                .previous_state
                                .unwrap_or_else(|| ModelSnapshot::of(engine.as_ref()));
                            switch_model_recording(
                                &mut state,
                                &selection,
                                &engine,
                                &cmd_tx,
                                Some(unchanged_from),
                            )
                            .await;
                        }
                    }
                }
            }

            startup_warnings = wait_for_startup_engine_check(&mut startup_engine_check) => {
                for text in startup_warnings {
                    state.push_warning_notice(text);
                }
            }

            model_list_result = wait_for_model_list(&mut pending_model_list) => {
                let Some((filter, result)) = model_list_result else {
                    continue;
                };
                pending_model_list = None;
                if matches!(state.slash_overlay, SlashOverlay::LoadingModels) {
                    apply_model_list_result(&mut state, filter, result, &engine);
                    state.refresh_slash_overlay(&textarea.lines().join("\n"));
                }
            }

            action = next_action(&mut startup_actions, &mut action_rx) => {
                let Some(mut action) = action else { break };

                // Track mouse position for hover highlight on buttons. Hover
                // never takes keyboard focus away; a key action that moves
                // button focus clears the hover instead.
                if let AppAction::MouseInput(mouse) = &action {
                    mouse_pos = Some((mouse.column, mouse.row));
                }

                // Input-area scroll wheel is not handled by the Presenter
                // (it returns vec![] for that case); the Driver applies it
                // directly to the textarea; rendering syncs its viewport.
                if let AppAction::MouseInput(mouse) = action {
                    // Presses and releases always draw; continuous motion
                    // (wheel, drag, hover) only needs the last frame of a burst.
                    let continuous_motion = matches!(
                        mouse.kind,
                        MouseEventKind::ScrollUp
                            | MouseEventKind::ScrollDown
                            | MouseEventKind::Drag(_)
                            | MouseEventKind::Moved
                    );
                    if state.abort_confirm.is_none()
                        && scroll_input_at_mouse(&state, &mut textarea, mouse)
                    {
                        skip_frame = !action_rx.is_empty();
                        continue;
                    }

                    let mouse_context = completion_textarea_context(&state, &textarea);
                    let effects =
                        presenter::update(&mut state, TuiEvent::Mouse(mouse), &mouse_context);
                    let effects =
                        prepare_subagent_replay_effects(&mut state, effects, replay_store.as_ref());
                    if execute_effects(
                        &mut state, &mut textarea, &cmd_tx, effects, &mut mouse_drag, clipboard,
                        &mut pending_run_ids,
                    )
                    .instrument(agent.session_span())
                    .await
                        == ActionOutcome::Quit
                    {
                        break;
                    }
                    // Mouse actions can change the draft too — the approval
                    // approve/deny buttons restore the snapshot saved when the
                    // pause started — so mirror the key-action path below:
                    // resume a discarded catalog request, then re-derive the
                    // suggestion overlay from the restored draft.
                    resume_interrupted_model_list(
                        &state,
                        &mut pending_model_list,
                        &engine,
                        &textarea.lines().join("\n"),
                    );
                    state.refresh_slash_overlay(&textarea.lines().join("\n"));
                    skip_frame = continuous_motion && !action_rx.is_empty();
                    continue;
                }

                // ctrl-c/Esc do not come through here: only an external signal
                // interrupts the run, whatever the TUI is showing.
                if matches!(action, AppAction::StopSignal) {
                    pending_run_ids.record_stop_signal();
                }
                // The `ctrl-x` leader chord lives here, outside `AppState`
                // (which `/clear` and `/session` replace), like the
                // double-press confirm windows. Arming keys must not defer
                // prompts; completed chords resolve to actions that are
                // processed exactly as if they had arrived from the bridge.
                let now = std::time::Instant::now();
                if matches!(action, AppAction::Leader(_)) {
                    leader_chord.arm(now);
                } else if let Some(resolved) = leader_chord.key_event(action_key(&action), now) {
                    action = resolved;
                }
                // Keys pressed in the help popup never edit the draft, so they
                // must not defer prompts (closing help with Esc would
                // otherwise hide the approval until the idle delay passes).
                if !state.focus.is_modal()
                    && matches!(
                        action,
                        AppAction::KeyInput(_) | AppAction::Paste(_) | AppAction::Escape | AppAction::CtrlC
                    )
                {
                    state.note_keystroke(std::time::Instant::now());
                }
                if matches!(action, AppAction::Leader(_)) {
                    // Armed, nothing to route yet.
                    continue;
                }
                let Some(event) = app_action_to_tui_event(action) else { continue };
                let was_loading_models = matches!(state.slash_overlay, SlashOverlay::LoadingModels);
                let focus_before = state.prompt_button_focus;
                let session_action_before = session_picker_action(&state);
                let parameter_cursor_before = state.model_parameters_mut().map(|edit| edit.cursor);
                let grant_focus_before = state.grant_dialog.as_ref().map(|dialog| dialog.focused);
                let abort_focus_before = state.abort_confirm.as_ref().map(|dialog| dialog.focus);
                let engine_save_focus_before = state.engine_save_form().map(|form| form.focus);
                let is_key_event = matches!(event, TuiEvent::Input(_));
                let effects = presenter::update(&mut state, event, &textarea_ctx);
                // Keyboard focus change replaces the pointer hover highlight.
                if state.prompt_button_focus.is_some() && state.prompt_button_focus != focus_before {
                    mouse_pos = None;
                }
                if is_key_event
                    && session_action_before.is_some()
                    && session_picker_action(&state) != session_action_before
                {
                    mouse_pos = None;
                }
                if is_key_event
                    && grant_focus_before.is_some()
                    && state.grant_dialog.as_ref().map(|dialog| dialog.focused) != grant_focus_before
                {
                    mouse_pos = None;
                }
                if is_key_event
                    && abort_focus_before.is_some()
                    && state.abort_confirm.as_ref().map(|dialog| dialog.focus) != abort_focus_before
                {
                    mouse_pos = None;
                }
                if is_key_event
                    && engine_save_focus_before.is_some()
                    && state.engine_save_form().map(|form| form.focus) != engine_save_focus_before
                {
                    mouse_pos = None;
                }
                if is_key_event
                    && parameter_cursor_before.is_some()
                    && state.model_parameters_mut().map(|edit| edit.cursor) != parameter_cursor_before
                {
                    mouse_pos = None;
                }
                // Slash-command effects are the only ones needing the engine,
                // and only key input can produce them.
                let (slash_effects, effects) = split_slash_effects(effects);
                let effects =
                    prepare_subagent_replay_effects(&mut state, effects, replay_store.as_ref());
                if execute_effects(
                    &mut state, &mut textarea, &cmd_tx, effects, &mut mouse_drag, clipboard,
                    &mut pending_run_ids,
                )
                .instrument(agent.session_span())
                .await
                    == ActionOutcome::Quit
                {
                    break;
                }
                // A pause that just restored `SlashOverlay::LoadingModels`
                // needs its discarded catalog request made again.
                resume_interrupted_model_list(
                    &state,
                    &mut pending_model_list,
                    &engine,
                    &textarea.lines().join("\n"),
                );
                let (model_list_effects, immediate_slash_effects): (Vec<_>, Vec<_>) =
                    slash_effects.into_iter().partition(|effect| {
                        matches!(effect, Effect::ListModels { .. })
                    });
                let mut started_model_list = false;
                for effect in model_list_effects {
                    if let Effect::ListModels { filter } = effect {
                        state.slash_overlay = SlashOverlay::LoadingModels;
                        start_model_list(&mut pending_model_list, filter, &engine);
                        started_model_list = true;
                    }
                }
                    let (session_effects, immediate_slash_effects): (Vec<_>, Vec<_>) =
                        immediate_slash_effects.into_iter().partition(|effect| matches!(
                            effect, Effect::ListSessions | Effect::SelectSession { .. } | Effect::DeleteSession { .. } | Effect::CancelSessionSelection
                        ));
                    for effect in session_effects {
                        match effect {
                            Effect::ListSessions => session_tasks.list(&mut state, agent.store()),
                            Effect::SelectSession { source_id, action } => {
                                session_tasks.prepare(&mut state, source_id, action, &agent, title_driver.as_ref());
                            }
                            Effect::DeleteSession { source_id } => {
                                session_tasks.delete(&mut state, source_id, agent.store());
                            }
                            Effect::CancelSessionSelection => {
                                session_tasks.cancel();
                                if let Err(error) = cmd_tx.try_send(AgentCommand::CancelSessionSwitch) {
                                    tracing::warn!(%error, "could not cancel session replacement");
                                    state.push_notice(format!("Could not cancel session replacement: {error}"));
                                }
                            }
                            _ => {}
                        }
                    }
                let (favorite_effects, immediate_slash_effects): (Vec<_>, Vec<_>) =
                    immediate_slash_effects.into_iter().partition(|effect| {
                        matches!(
                            effect,
                            Effect::SetFavoriteModel { .. } | Effect::SaveEngine(_)
                        )
                    });
                start_favorite_saves(&mut state, &mut favorite_owner, favorite_effects);
                let clear_conversation_requested = immediate_slash_effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::ClearConversation));
                execute_slash_effects(
                    &mut state,
                    immediate_slash_effects,
                    &engine,
                    &cmd_tx,
                )
                .instrument(agent.session_span())
                .await;
                if clear_conversation_requested && title_driver.is_some() {
                    active_title_session_id = None;
                    if let Err(error) = set_terminal_title(None) {
                        tracing::warn!(%error, "could not reset the terminal title");
                    }
                }
                if was_loading_models
                    && !started_model_list
                    && !matches!(state.slash_overlay, SlashOverlay::LoadingModels)
                {
                    abort_pending_model_list(&mut pending_model_list);
                }
                // The suggestion overlay tracks the draft, so it is
                // recomputed after every key that may have changed it.
                state.refresh_slash_overlay(&textarea.lines().join("\n"));
            }

            update = ui_rx.recv() => {
                let Some(update) = update else { break };

                let update_context = completion_textarea_context(&state, &textarea);
                if process_one_update(
                    &mut state, &mut textarea, &cmd_tx, &update_context, &update, &mut mouse_drag,
                    clipboard, &mut pending_run_ids,
                )
                .instrument(agent.session_span())
                .await
                    == ActionOutcome::Quit
                {
                    break;
                }
                trigger_title_on_stream_done(
                    &update,
                    title_driver.as_ref(),
                    &agent,
                    &mut active_title_session_id,
                );

                let mut drain_quit = false;
                for _ in 0..CHANNEL_CAPACITY {
                    match ui_rx.try_recv() {
                        Ok(next) => {
                            let update_context = completion_textarea_context(&state, &textarea);
                            if process_one_update(
                                &mut state, &mut textarea, &cmd_tx, &update_context,
                                &next, &mut mouse_drag, clipboard, &mut pending_run_ids,
                            )
                            .instrument(agent.session_span())
                            .await
                                == ActionOutcome::Quit
                            {
                                drain_quit = true;
                                break;
                            }
                            trigger_title_on_stream_done(
                                &next,
                                title_driver.as_ref(),
                                &agent,
                                &mut active_title_session_id,
                            );
                        }
                        Err(_) => break,
                    }
                }
                if drain_quit {
                    break;
                }
            }

            _ = confirm_timeout(&state) => {
                let timer_context = completion_textarea_context(&state, &textarea);
                let effects = presenter::update(
                    &mut state,
                    TuiEvent::Domain(DomainEvent::ConfirmExpired),
                    &timer_context,
                );
                let effects =
                    prepare_subagent_replay_effects(&mut state, effects, replay_store.as_ref());
                execute_effects(
                    &mut state, &mut textarea, &cmd_tx, effects, &mut mouse_drag, clipboard,
                    &mut pending_run_ids,
                )
                .instrument(agent.session_span())
                .await;
            }

            _ = typing_settle_timeout(&state) => {
                let timer_context = completion_textarea_context(&state, &textarea);
                let effects = presenter::update(
                    &mut state,
                    TuiEvent::Domain(DomainEvent::TypingSettled),
                    &timer_context,
                );
                let effects =
                    prepare_subagent_replay_effects(&mut state, effects, replay_store.as_ref());
                execute_effects(
                    &mut state, &mut textarea, &cmd_tx, effects, &mut mouse_drag, clipboard,
                    &mut pending_run_ids,
                )
                .instrument(agent.session_span())
                .await;
            }

            _ = bubble_click_timeout(&state) => {
                let timer_context = completion_textarea_context(&state, &textarea);
                let effects = presenter::update(
                    &mut state,
                    TuiEvent::Domain(DomainEvent::BubbleClickWindowExpired),
                    &timer_context,
                );
                let effects =
                    prepare_subagent_replay_effects(&mut state, effects, replay_store.as_ref());
                execute_effects(
                    &mut state, &mut textarea, &cmd_tx, effects, &mut mouse_drag, clipboard,
                    &mut pending_run_ids,
                )
                .instrument(agent.session_span())
                .await;
            }

            _ = spinner_tick.tick() => {
                if spinner_should_tick(&state) {
                    state.spinner_frame = state.spinner_frame.wrapping_add(1);
                }
            }
        }
    }

    Ok(())
    }.await;

    abort_pending_model_list(&mut pending_model_list);
    // A started favorite write is never cancelled: shutdown waits for it and
    // reports its outcome.
    if let Some(completion) = favorite_owner.finish().await {
        let profile_name = state.display_metadata.profile_name.clone();
        if let SaveCompletion::Favorite(favorite) = &completion {
            apply_favorite_completion(&mut state, &engine, favorite);
        }
        let report = completion.shutdown_report(&profile_name);
        favorite_shutdown_reports
            .lock()
            .expect("favorite report mutex")
            .push(report);
    }
    // Updates drained during teardown are not recorded in the run outcome:
    // closing the agent cancels its streams, which is not a user interruption.
    {
        let finishing = session_tasks.finish();
        tokio::pin!(finishing);
        loop {
            select! {
                () = &mut finishing => break,
                Some(_) = ui_rx.recv() => {}
            }
        }
    }
    while let Ok(result) = session_tasks.receiver.try_recv() {
        if let SessionResult::Prepared {
            created_clone: Some(clone_id),
            ..
        } = result
        {
            report_unactivated_clone(&mut state, &unactivated_clones, clone_id);
        }
    }
    drop(cmd_tx);
    drop(agent);
    if let Some(mut handle) = handle {
        loop {
            select! {
                result = &mut handle => { result??; break; }
                Some(_) = ui_rx.recv() => {}
            }
        }
    }
    event_loop_result?;
    Ok((app_state_to_tui_state(state), pending_run_ids.run_outcome))
}

pub(super) fn report_unactivated_clone(
    state: &mut AppState,
    unactivated_clones: &Arc<std::sync::Mutex<Vec<uuid::Uuid>>>,
    clone_id: uuid::Uuid,
) {
    tracing::warn!(%clone_id, "clone created but not activated");
    state.push_notice(format!("Clone created but not activated: {clone_id}"));
    unactivated_clones
        .lock()
        .expect("clone notice mutex")
        .push(clone_id);
}

/// The focused button of the open `/session` picker.
fn session_picker_action(state: &AppState) -> Option<crate::tui_reducer_state::SessionAction> {
    match &state.slash_overlay {
        SlashOverlay::SessionPicker(picker) => Some(picker.action),
        _ => None,
    }
}
