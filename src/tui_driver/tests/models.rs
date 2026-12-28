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

use super::super::models::{
    engine_configuration_warnings, start_startup_engine_check, switch_model,
    switch_model_recording, wait_for_startup_engine_check, ModelListResult, ModelSnapshot,
};
use super::*;

#[test]
fn picker_preview_and_confirmation_keep_explicit_compaction_fixed_and_implicit_compaction_following(
) {
    crate::test_support::run_locked(async {
        use crate::agent::tools::ToolRegistry;
        use crate::agent_factory::AgentFactory;
        use crate::llm::{EngineImpl, OpenAiCompatibleProvider, ProviderModelOption};
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;

        let make_option = |connection: &str, model: &str, context_length| ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: connection.to_string(),
            model: crate::llm::ModelInfo {
                pricing: None,
                score: None,
                max_output_tokens: None,
                id: model.to_string(),
                context_length: Some(context_length),
                reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                reasoning_efforts: None,
                reasoning_default: None,
                input_modalities: Some(Vec::new()),
            },
            reasoning_effort: None,
        };
        let catalog = vec![
            make_option("local", "configured-local", 131_072),
            make_option("local", "large-local", 262_144),
            make_option("cloud", "large-cloud", 262_144),
            make_option("cloud", "configured-cloud", 98_304),
        ];
        for explicit_compaction in [true, false] {
            for (engine_name, connection, model, expected_window) in [
                (Some("local-dense"), "local", "configured-local", 98_304),
                (None, "local", "large-local", 262_144),
                (None, "cloud", "large-cloud", 262_144),
                (Some("cloud-dense"), "cloud", "configured-cloud", 98_304),
                (None, "local", "configured-local", 98_304),
            ] {
                let mut profile = crate::config::ProfileConfig {
                    default_engine: "local-dense".to_string(),
                    ..Default::default()
                };
                if explicit_compaction {
                    profile.compaction.engine = Some("local-dense".to_string());
                }
                let mut engines = HashMap::new();
                for (name, connection, model) in [
                    ("local-dense", "local", "configured-local"),
                    ("cloud-dense", "cloud", "configured-cloud"),
                ] {
                    let engine_config = EngineConfig {
                        provider_connection: connection.to_string(),
                        model: model.to_string(),
                        temperature: None,
                        context_length: Some(98_304),
                        max_output_tokens: None,
                        api_base_url: Some("http://127.0.0.1:9/v1".to_string()),
                        api_key: None,
                        reasoning: None,
                        compact_target_ratio: 0.4,
                        soft_compaction_threshold: 0.5,
                        hard_compaction_threshold: 0.8,
                    };
                    let engine: Arc<dyn Engine> = Arc::new(EngineImpl::new(
                        Arc::new(OpenAiCompatibleProvider::new(
                            connection.to_string(),
                            "http://127.0.0.1:9/v1".to_string(),
                            model.to_string(),
                            None,
                        )),
                        engine_config,
                    ));
                    engines.insert(name.to_string(), engine);
                }
                let factory = AgentFactory::new(engines);
                let (agent, _updates) = factory
                    .create(&profile, "default", crate::agent::Role::Root)
                    .expect("agent with configured compaction");
                let engine = agent.engine();
                let (mut state, mut textarea, commands, _received_commands) = setup();
                state.engine_display = agent.engine_display_info();
                let initial_compaction = state
                    .engine_display
                    .compaction_engine
                    .clone()
                    .expect("compaction");
                let subagent_run_id = uuid::Uuid::new_v4();
                let mut subagent_display = state.engine_display.clone();
                subagent_display.inherits_parent_runtime = true;
                let subagent_compaction = subagent_display
                    .compaction_engine
                    .as_mut()
                    .expect("subagent compaction");
                subagent_compaction.follows_conversation = explicit_compaction;
                subagent_compaction.shares_conversation = explicit_compaction;
                state
                    .subagent_engine_displays
                    .insert(subagent_run_id, subagent_display);
                apply_model_list_result(
                    &mut state,
                    None,
                    ModelListResult::Models(catalog.clone()),
                    &engine,
                );
                let SlashOverlay::ModelPicker {
                    choices, selected, ..
                } = &mut state.slash_overlay
                else {
                    panic!("model picker");
                };
                *selected = choices
                    .iter()
                    .position(|choice| {
                        choice.engine_name.as_deref() == engine_name
                            && choice.selection.provider_connection == connection
                            && choice.selection.model.id == model
                    })
                    .expect("requested choice");
                let selection = choices[*selected].to_model_selection();
                assert_eq!(
                    choices[*selected]
                        .selection_target
                        .as_ref()
                        .expect("preview")
                        .context_length,
                    expected_window
                );

                let mut terminal =
                    ratatui::Terminal::new(TestBackend::new(120, 30)).expect("terminal");
                terminal
                    .draw(|frame| {
                        crate::render::render(
                            frame,
                            &mut state,
                            &mut textarea,
                            None,
                            None,
                            &ToolRegistry::new(),
                        );
                    })
                    .expect("picker frame");
                let buffer = terminal.backend().buffer();
                let detail = buffer
                    .content()
                    .chunks(buffer.area.width as usize)
                    .find(|row| {
                        row.iter()
                            .map(|cell| cell.symbol())
                            .collect::<String>()
                            .contains("Compaction uses")
                    })
                    .expect("compaction detail row");
                let color = detail
                    .iter()
                    .find(|cell| cell.symbol() == "C")
                    .expect("detail start")
                    .fg;
                assert_eq!(
                    color,
                    if explicit_compaction && expected_window != 98_304 {
                        Color::Rgb(255, 165, 0)
                    } else {
                        Color::DarkGray
                    },
                    "explicit={explicit_compaction}, selection={selection:?}"
                );

                execute_slash_effects(
                    &mut state,
                    vec![Effect::SwitchModel(selection)],
                    &engine,
                    &commands,
                )
                .await;
                assert_eq!(engine.effective_context_length(), expected_window);
                let actual_compaction = agent
                    .engine_display_info()
                    .compaction_engine
                    .expect("live compaction");
                assert_eq!(
                    state.engine_display.compaction_engine.as_ref(),
                    Some(&actual_compaction)
                );
                let subagent_display = &state.subagent_engine_displays[&subagent_run_id];
                assert_eq!(subagent_display.model, model);
                let subagent_compaction = subagent_display
                    .compaction_engine
                    .as_ref()
                    .expect("subagent compaction");
                if explicit_compaction {
                    assert_eq!(subagent_compaction.model, model);
                    assert_eq!(subagent_compaction.context_length, expected_window);
                } else {
                    assert_eq!(subagent_compaction.model, "configured-local");
                    assert_eq!(subagent_compaction.context_length, 98_304);
                    assert!(!subagent_compaction.shares_conversation);
                }
                if explicit_compaction {
                    assert_eq!(actual_compaction, initial_compaction);
                    assert!(
                        matches!(state.chat_entries.last(), Some(crate::tui_reducer_state::ChatEntry::Notice { text }) if text.contains("Compaction remains on 'local-dense'."))
                    );
                } else {
                    assert_eq!(actual_compaction.model, model);
                    assert_eq!(actual_compaction.context_length, expected_window);
                    assert!(actual_compaction.follows_conversation);
                }
            }
        }
    });
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_model_catalog_disables_waiting_until_a_new_request_starts() {
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["small"], "small");
    let mut pending_model_list = None;
    start_model_list(
        &mut pending_model_list,
        Some("old filter".to_string()),
        &engine,
    );
    abort_pending_model_list(&mut pending_model_list);
    assert!(pending_model_list.is_none());
    assert!(
        tokio::time::timeout(
            Duration::from_secs(1),
            wait_for_model_list(&mut pending_model_list)
        )
        .await
        .is_err(),
        "the select branch must remain disabled without a catalog request"
    );

    start_model_list(
        &mut pending_model_list,
        Some("new filter".to_string()),
        &engine,
    );
    let (filter, result) = wait_for_model_list(&mut pending_model_list)
        .await
        .expect("the replacement catalog request completes");
    assert_eq!(filter.as_deref(), Some("new filter"));
    assert!(
        matches!(result, ModelListResult::Models(models) if models.len() == 1 && models[0].model.id == "small")
    );
    abort_pending_model_list(&mut pending_model_list);
    assert!(pending_model_list.is_none());
}

#[test]
fn compaction_switch_notices_explain_engine_selection_effects() {
    use crate::llm::engine::{CompactionEngineDisplayInfo, EngineDisplayInfo};

    let target = crate::llm::engine::ModelSelectionTarget {
        engine_name: Some("engine-b".to_string()),
        provider_connection: "mock".to_string(),
        model: "model-b".to_string(),
        context_length: 65_536,
        max_output_tokens: None,
    };
    let option = crate::llm::ProviderModelOption {
        max_output_tokens_override: None,
        provider_connection: "mock".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "model-b".to_string(),
            context_length: None,
            max_output_tokens: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: None,
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: None,
        context_length_override: None,
    };
    let named = ModelSelection::NamedEngine {
        engine_name: "engine-b".to_string(),
        option: option.clone(),
        reasoning_effort: crate::llm::engine::ReasoningEffortChange::Unchanged,
    };
    let provider_model = ModelSelection::ProviderModel(option);
    let mut display = EngineDisplayInfo {
        config_modified: false,
        engine_name: "engine-a".to_string(),
        provider_connection: "mock".to_string(),
        model: "model-a".to_string(),
        reasoning_effort: None,
        compaction_engine: Some(CompactionEngineDisplayInfo {
            config_modified: false,
            engine_name: "engine-a".to_string(),
            provider_connection: "mock".to_string(),
            model: "model-a".to_string(),
            context_length: 131_072,
            follows_conversation: true,
            shares_conversation: true,
        }),
        inherits_parent_runtime: false,
    };
    assert_eq!(
        compaction_switch_notice(&display, &target, &named).as_deref(),
        Some("Compaction now uses selected engine 'engine-b'.")
    );
    assert_eq!(
        compaction_switch_notice(&display, &target, &provider_model).as_deref(),
        Some("Compaction now uses selected model 'mock/model-b'.")
    );

    let compaction = display
        .compaction_engine
        .as_mut()
        .expect("summarizer details");
    compaction.follows_conversation = false;
    compaction.engine_name = "engine-a".to_string();
    assert_eq!(
        compaction_switch_notice(&display, &target, &named).as_deref(),
        Some("Compaction remains on 'engine-a'.")
    );

    let shared_target = crate::llm::engine::ModelSelectionTarget {
        engine_name: Some("engine-a".to_string()),
        provider_connection: "mock".to_string(),
        model: "model-a".to_string(),
        context_length: 131_072,
        max_output_tokens: None,
    };
    assert_eq!(
        compaction_switch_notice(&display, &shared_target, &named).as_deref(),
        Some("Compaction uses 'engine-a', shared with the conversation.")
    );
}

#[tokio::test]
async fn interrupted_model_list_discovery_resumes_after_the_pause() {
    // A result completing while a pause hid the overlay is discarded, so
    // once the pause restores `LoadingModels` the request must be made
    // again for the picker to ever populate.
    let (mut state, _, _cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["small", "large"], "large");
    let mut pending_model_list: Option<PendingModelList> = None;

    state.slash_overlay = SlashOverlay::LoadingModels;
    resume_interrupted_model_list(&state, &mut pending_model_list, &engine, "/models deep");
    assert!(
        pending_model_list.is_some(),
        "the discarded catalog request must be restarted"
    );

    let (filter, result) = wait_for_model_list(&mut pending_model_list)
        .await
        .expect("the restarted request must produce a result");
    pending_model_list = None;
    apply_model_list_result(&mut state, filter, result, &engine);
    let SlashOverlay::ModelPicker {
        choices, filter, ..
    } = &state.slash_overlay
    else {
        panic!("expected the models picker, got {:?}", state.slash_overlay);
    };
    assert_eq!(filter, "deep");
    assert_eq!(choices.len(), 2);

    let partial = ModelListResult::PartialFailure {
        models: vec![crate::llm::ProviderModelOption {
            context_length_override: None,
            max_output_tokens_override: None,
            provider_connection: "healthy".to_string(),
            model: crate::llm::ModelInfo {
                pricing: None,
                score: None,
                id: "available".to_string(),
                context_length: None,
                max_output_tokens: None,
                reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                reasoning_efforts: None,
                reasoning_default: None,
                input_modalities: None,
            },
            reasoning_effort: None,
        }],
        failures: vec!["offline: unavailable".to_string()],
    };
    apply_model_list_result(&mut state, None, partial, &engine);
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));
    assert!(state.chat_entries.iter().any(|entry| matches!(
        entry,
        crate::tui_reducer_state::ChatEntry::Notice { text }
            if text.contains("Some provider connections could not list models")
                && text.contains("offline: unavailable")
                && text.contains("Available catalog choices are retained.")
    )));

    let timed_out = ModelListResult::PartialFailure {
        models: Vec::new(),
        failures: vec!["example-provider: timed out after 10 s".to_string()],
    };
    apply_model_list_result(&mut state, None, timed_out, &engine);
    assert!(state.chat_entries.iter().any(|entry| matches!(
        entry,
        crate::tui_reducer_state::ChatEntry::Notice { text }
            if text.contains("Some provider connections could not list models: example-provider: timed out after 10 s.")
    )));

    let no_models_but_engine = ModelListResult::PartialFailure {
        models: Vec::new(),
        failures: vec!["offline: unavailable".to_string()],
    };
    let configured_engine: Arc<dyn Engine> = StubEngine::with_named_engine(
        &[],
        "configured-model",
        "configured",
        "configured-model",
        &[],
        None,
        None,
        None,
    );
    apply_model_list_result(&mut state, None, no_models_but_engine, &configured_engine);
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));
    assert!(state.chat_entries.iter().any(|entry| matches!(
        entry,
        crate::tui_reducer_state::ChatEntry::Notice { text }
            if text.contains("Some provider connections could not list models")
                && text.contains("Only configured engines are listed.")
    )));

    let no_models_without_engine = ModelListResult::PartialFailure {
        models: Vec::new(),
        failures: vec!["offline: unavailable".to_string()],
    };
    let failing_engine: Arc<dyn Engine> = StubEngine::with_models(&[], "");
    apply_model_list_result(&mut state, None, no_models_without_engine, &failing_engine);
    assert!(matches!(state.slash_overlay, SlashOverlay::Hidden));
    assert!(state.chat_entries.iter().any(|entry| matches!(
        entry,
        crate::tui_reducer_state::ChatEntry::Notice { text }
            if text.contains("Some provider connections could not list models")
                && text.contains("No selectable models are available.")
    )));

    // While the original request is still in flight, its result will be
    // applied on arrival — the helper must not start a second one.
    state.slash_overlay = SlashOverlay::LoadingModels;
    start_model_list(&mut pending_model_list, None, &engine);
    resume_interrupted_model_list(&state, &mut pending_model_list, &engine, "/models deep");
    let (filter, _) = wait_for_model_list(&mut pending_model_list)
        .await
        .expect("the original in-flight request completes");
    assert_eq!(filter, None, "an in-flight request must not be replaced");
    abort_pending_model_list(&mut pending_model_list);
}

#[test]
fn models_command_passes_a_typed_filter_instead_of_submitting_chat() {
    let (mut state, _textarea, _cmd_tx, _cmd_rx) = setup();
    let mut textarea = TextArea::default();

    let effects = submit(&mut state, &mut textarea, "/models deepseek");

    assert_eq!(
        effects,
        vec![
            Effect::SetInputText("/models deepseek".to_string()),
            Effect::ListModels {
                filter: Some("deepseek".to_string())
            }
        ]
    );
    assert!(
        !effects.contains(&Effect::SubmitPrompt { steer: false }),
        "a model filter is a slash-command argument, not a chat prompt"
    );
}

#[tokio::test]
async fn models_lists_the_candidates_and_preselects_the_active_model() {
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["small", "large"], "large");

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let SlashOverlay::ModelPicker {
        choices, selected, ..
    } = &state.slash_overlay
    else {
        panic!("expected a model picker, got {:?}", state.slash_overlay);
    };
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.selection.model.id.as_str())
            .collect::<Vec<_>>(),
        vec!["small", "large"]
    );
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.label.single_line())
            .collect::<Vec<_>>(),
        vec![
            "  stub/small  reasoning: unavailable",
            "  stub/large  reasoning: unavailable"
        ]
    );
    assert_eq!(*selected, 1);
}

#[tokio::test]
async fn models_omits_a_named_engine_that_has_no_model() {
    // A profile with provider connections and no default model yields an
    // implicit engine with an empty model, which names nothing to switch to.
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_named_engine(
        &["small", "large"],
        "small",
        "openrouter",
        "",
        &[],
        None,
        None,
        None,
    );

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("expected a model picker, got {:?}", state.slash_overlay);
    };
    assert!(choices.iter().all(|choice| choice.engine_name.is_none()));
    assert_eq!(choices.len(), 2);
}

#[tokio::test]
async fn models_lists_an_engine_shortcut_with_its_catalog_reasoning_efforts() {
    // Reproduces a profile's `[engines.<name>]` table naming a model the
    // catalog *does* advertise reasoning efforts for — the shortcut must
    // show those efforts (and the configured one), not "unavailable".
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_named_engine(
        &["small", "thinking"],
        "small",
        "openrouter",
        "thinking",
        &["low", "high", "max"],
        Some("max"),
        Some(32_000),
        Some(999_999),
    );

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("expected a model picker, got {:?}", state.slash_overlay);
    };
    let shortcut = choices
        .iter()
        .find(|choice| choice.engine_name.is_some())
        .expect("the named engine must appear as a shortcut");
    assert_eq!(
        shortcut.selection.model.reasoning_efforts,
        Some(vec![
            "low".to_string(),
            "high".to_string(),
            "max".to_string()
        ]),
        "the shortcut's model must carry the catalog's advertised reasoning efforts"
    );
    assert_eq!(
        shortcut.selection.model.context_length,
        Some(32_000),
        "the shortcut must show the engine's own configured context_length, \
         not the provider's advertised one (999_999)"
    );
    assert_eq!(
        shortcut.catalog_context_length,
        Some(999_999),
        "the popup must cap at the provider's advertised window, not the configured 32_000"
    );
    assert_eq!(
        shortcut.label.single_line(),
        "  openrouter → stub/thinking  context: 32K  reasoning: max",
        "the shortcut must show its configured reasoning effort instead of 'unavailable'"
    );
    let baseline = shortcut
        .configured
        .as_ref()
        .expect("a named row carries its configured baseline");
    assert!(!baseline.modified);
    assert_eq!(baseline.choice.selection.context_length_override, None);
    assert!(
        choices
            .iter()
            .filter(|choice| choice.engine_name.is_none())
            .all(|choice| choice.configured.is_none()),
        "raw catalog rows have no configured baseline"
    );
}

#[tokio::test]
async fn models_lists_an_engine_shortcut_with_its_catalog_reasoning_default() {
    // The catalog's provider-advertised default effort must reach the
    // shortcut row, so its default slot reads `default (medium)` instead
    // of a bare `default`.
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let mut stub = StubEngine::with_named_engine(
        &["small", "thinking"],
        "small",
        "openrouter",
        "thinking",
        &["low", "high"],
        None,
        Some(32_000),
        None,
    );
    for model in Arc::get_mut(&mut stub)
        .expect("the stub engine is uniquely owned")
        .models
        .iter_mut()
    {
        if model.id == "thinking" {
            model.reasoning_default = Some("medium".to_string());
        }
    }
    let engine: Arc<dyn Engine> = stub;

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("expected a model picker, got {:?}", state.slash_overlay);
    };
    let shortcut = choices
        .iter()
        .find(|choice| choice.engine_name.is_some())
        .expect("the named engine must appear as a shortcut");
    assert_eq!(
        shortcut.selection.model.reasoning_default,
        Some("medium".to_string()),
        "the shortcut's model must carry the catalog's advertised default effort"
    );
    assert_eq!(
        shortcut.label.single_line(),
        "  openrouter → stub/thinking  context: 32K  reasoning: default (medium)",
        "the shortcut's default slot must name the advertised default"
    );
}

#[tokio::test]
async fn models_lists_an_engine_shortcut_falling_back_to_the_catalogs_context_length() {
    // When the profile's `[engines.<name>]` table doesn't set
    // `context_length`, the shortcut must show the provider's advertised
    // context length for the model instead of silently defaulting.
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_named_engine(
        &["small", "thinking"],
        "small",
        "openrouter",
        "thinking",
        &["low", "high", "max"],
        Some("max"),
        None,
        Some(999_999),
    );

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("expected a model picker, got {:?}", state.slash_overlay);
    };
    let shortcut = choices
        .iter()
        .find(|choice| choice.engine_name.is_some())
        .expect("the named engine must appear as a shortcut");
    assert_eq!(
        shortcut.selection.model.context_length,
        Some(999_999),
        "an unconfigured context_length must fall back to the catalog's advertised value"
    );
    assert_eq!(shortcut.catalog_context_length, Some(999_999));
    assert_eq!(
        shortcut.label.single_line(),
        "  openrouter → stub/thinking  context: 1000K  reasoning: max"
    );
}

#[tokio::test]
async fn models_lists_an_engine_shortcut_without_inventing_context_metadata() {
    // When neither TOML nor the catalog advertise a context length, the
    // picker must not present the engine's context fallback as catalog metadata.
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_named_engine(
        &["small", "thinking"],
        "small",
        "openrouter",
        "thinking",
        &["low", "high", "max"],
        Some("max"),
        None,
        None,
    );

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("expected a model picker, got {:?}", state.slash_overlay);
    };
    let shortcut = choices
        .iter()
        .find(|choice| choice.engine_name.is_some())
        .expect("the named engine must appear as a shortcut");
    assert_eq!(
        shortcut.selection.model.context_length, None,
        "an unconfigured, unadvertised context_length must remain unknown in the picker"
    );
}

#[tokio::test]
async fn models_preselects_the_active_model_within_an_initial_filter() {
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> =
        StubEngine::with_models(&["small", "deepseek-v3", "large"], "large");

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels {
            filter: Some("DEEPSEEK".to_string()),
        }],
        &engine,
        &cmd_tx,
    )
    .await;

    // The catalog always holds every fetched model — filtering only
    // narrows what is displayed/selectable, so further typing can
    // widen the results again without another provider round-trip.
    let SlashOverlay::ModelPicker {
        choices, filter, ..
    } = &state.slash_overlay
    else {
        panic!(
            "expected a filtered model picker, got {:?}",
            state.slash_overlay
        );
    };
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.selection.model.id.as_str())
            .collect::<Vec<_>>(),
        vec!["small", "deepseek-v3", "large"]
    );
    assert_eq!(filter, "DEEPSEEK");
    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("deepseek-v3")
    );
}

#[tokio::test]
async fn models_keeps_the_picker_open_when_an_initial_filter_matches_nothing() {
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["small", "large"], "large");

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels {
            filter: Some("missing".to_string()),
        }],
        &engine,
        &cmd_tx,
    )
    .await;

    // No auto-hide/notice on a no-match filter: the picker stays open
    // so the user can keep editing the filter (e.g. backspace) to
    // recover matches, without re-fetching the catalog.
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));
    assert_eq!(state.selected_model(), None);
}

#[tokio::test]
async fn typing_after_models_narrows_the_already_open_picker_without_clearing_the_draft() {
    let (mut state, mut textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> =
        StubEngine::with_models(&["small", "deepseek-v3", "large"], "large");
    let mut mouse_drag = MouseDrag::default();
    let mut clipboard = NoopClipboard;
    let mut pending_run_ids = PendingRunIds::default();

    // Submit "/models": the picker opens and the draft is normalized to
    // "/models " (not cleared), ready for more typing.
    let effects = submit(&mut state, &mut textarea, "/models");
    let (slash_effects, other_effects) = split_slash_effects(effects);
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        other_effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;
    execute_slash_effects(&mut state, slash_effects, &engine, &cmd_tx).await;
    state.refresh_slash_overlay(&textarea.lines().join("\n"));

    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker { .. }
    ));
    assert_eq!(textarea.lines().join("\n"), "/models ");

    // Keep typing: each keystroke must land in the still-open picker's
    // filter, not be dropped or start a disconnected fresh draft.
    for ch in "deepseek".chars() {
        let ctx = textarea_ctx_from(&textarea);
        let effects = presenter::update(
            &mut state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Char(ch)))),
            &ctx,
        );
        execute_effects(
            &mut state,
            &mut textarea,
            &cmd_tx,
            effects,
            &mut mouse_drag,
            &mut clipboard,
            &mut pending_run_ids,
        )
        .await;
        state.refresh_slash_overlay(&textarea.lines().join("\n"));
    }

    assert_eq!(textarea.lines().join("\n"), "/models deepseek");
    let SlashOverlay::ModelPicker {
        choices, filter, ..
    } = &state.slash_overlay
    else {
        panic!("expected the model picker to stay open while typing a live filter");
    };
    assert_eq!(filter, "deepseek");
    // The full catalog is still cached — only the display/selection is
    // narrowed — so no second provider round-trip was needed.
    assert_eq!(choices.len(), 3);
    assert_eq!(
        state
            .selected_model()
            .map(|choice| choice.selection.model.id.as_str()),
        Some("deepseek-v3")
    );

    // Reported regression: Esc while the (still-open, live-filtered)
    // picker is showing must close the popup AND clear the "/models
    // deepseek" residue from the draft — not leave either behind.
    let ctx = textarea_ctx_from(&textarea);
    let effects = presenter::update(&mut state, TuiEvent::Input(InputEvent::Escape), &ctx);
    execute_effects(
        &mut state,
        &mut textarea,
        &cmd_tx,
        effects,
        &mut mouse_drag,
        &mut clipboard,
        &mut pending_run_ids,
    )
    .await;

    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
    assert_eq!(textarea.lines().join("\n"), "");
}

#[tokio::test]
async fn model_picker_parameter_popup_cycles_reasoning_effort_and_applies_on_enter() {
    let (mut state, textarea, _cmd_tx, _cmd_rx) = setup();
    let selection = crate::llm::ProviderModelOption {
        context_length_override: None,
        max_output_tokens_override: None,
        provider_connection: "stub".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "thinking".to_string(),
            context_length: None,
            max_output_tokens: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: Some(vec!["low".to_string(), "high".to_string()]),
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: None,
    };
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![ModelChoice {
            configured: None,
            configuration_warnings: Vec::new(),
            label: crate::tui_reducer_state::ChoiceLabel {
                identity: "stub/thinking".to_string(),
                details: vec!["reasoning: default".to_string()],
            },
            reasoning_options: crate::llm::ReasoningEffortOptions::default(),
            initial_reasoning_effort: selection.reasoning_effort.clone(),
            catalog_context_length: None,
            selection,
            is_active: false,
            engine_name: None,
            selection_target: None,
            selection_preview_error: None,
            favorite_rank: None,
        }],
        filter: String::new(),
        selected: 0,
    };
    let context = textarea_ctx_from(&textarea);
    let press = |state: &mut AppState, code: KeyCode| {
        presenter::update(
            state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(code))),
            &context,
        )
    };

    // In the list, left/right move the filter draft's cursor, not the model.
    assert_eq!(
        press(&mut state, KeyCode::Right),
        vec![Effect::TextareaKey(key_event(KeyCode::Right))]
    );
    assert_eq!(
        state
            .selected_model()
            .expect("selected")
            .selection
            .reasoning_effort,
        None
    );

    // Enter opens the popup; the context row is first, reasoning second.
    assert!(press(&mut state, KeyCode::Enter).is_empty());
    assert!(matches!(
        state.slash_overlay,
        SlashOverlay::ModelPicker {
            parameters: Some(_),
            ..
        }
    ));
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Left);
    let SlashOverlay::ModelPicker {
        parameters: Some(edit),
        ..
    } = &state.slash_overlay
    else {
        panic!("the parameter popup must stay open while adjusting");
    };
    assert_eq!(edit.reasoning_effort.as_deref(), Some("low"));
    assert_eq!(
        state
            .selected_model()
            .expect("selected")
            .selection
            .reasoning_effort,
        None,
        "the draft must not reach the choice before confirmation"
    );

    // One tab focuses Apply; Enter then switches with the adjusted effort.
    press(&mut state, KeyCode::Tab);
    let effects = press(&mut state, KeyCode::Enter);
    assert!(matches!(
        effects.last(),
        Some(Effect::SwitchModel(ModelSelection::ProviderModel(option)))
            if option.reasoning_effort.as_deref() == Some("low")
    ));
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
}

#[tokio::test]
async fn model_picker_parameter_popup_esc_returns_to_the_list_and_discards_the_draft() {
    let (mut state, textarea, _cmd_tx, _cmd_rx) = setup();
    let selection = crate::llm::ProviderModelOption {
        context_length_override: None,
        max_output_tokens_override: None,
        provider_connection: "stub".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "thinking".to_string(),
            context_length: None,
            max_output_tokens: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: Some(vec!["low".to_string()]),
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: None,
    };
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices: vec![ModelChoice {
            configured: None,
            configuration_warnings: Vec::new(),
            label: crate::tui_reducer_state::ChoiceLabel {
                identity: "stub/thinking".to_string(),
                details: vec!["reasoning: default".to_string()],
            },
            reasoning_options: crate::llm::ReasoningEffortOptions::default(),
            initial_reasoning_effort: None,
            catalog_context_length: None,
            selection,
            is_active: false,
            engine_name: None,
            selection_target: None,
            selection_preview_error: None,
            favorite_rank: None,
        }],
        filter: String::new(),
        selected: 0,
    };
    let context = textarea_ctx_from(&textarea);
    let press = |state: &mut AppState, code: KeyCode| {
        presenter::update(
            state,
            TuiEvent::Input(InputEvent::KeyInput(key_event(code))),
            &context,
        )
    };

    press(&mut state, KeyCode::Enter);
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Right);
    // A terminal reports a bare Esc as `InputEvent::Escape`, not a key event.
    let effects = presenter::update(&mut state, TuiEvent::Input(InputEvent::Escape), &context);
    assert!(
        effects.is_empty(),
        "esc inside the popup must not clear the draft"
    );

    assert!(
        matches!(
            state.slash_overlay,
            SlashOverlay::ModelPicker {
                parameters: None,
                ..
            }
        ),
        "esc must return to the model list, not close the picker"
    );
    assert_eq!(
        state
            .selected_model()
            .expect("selected")
            .selection
            .reasoning_effort,
        None,
        "esc must discard the popup draft"
    );
}

#[tokio::test]
async fn confirming_a_picked_model_switches_the_engine_and_records_the_change() {
    let (mut state, _textarea, cmd_tx, mut cmd_rx) = setup();
    let stub = StubEngine::with_models(&["small", "large"], "large");
    let engine: Arc<dyn Engine> = stub.clone();

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;
    // Move the selection off the active model, then confirm it.
    state.move_slash_selection(-1);
    let picked = state
        .selected_model()
        .expect("a highlighted model")
        .selection
        .clone();
    let ctx = TextareaContext {
        is_empty: true,
        text: String::new(),
        cursor_screen_row: 0,
        screen_row_is_last: true,
        ..TextareaContext::default()
    };
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &ctx,
    );
    assert!(effects.is_empty(), "the first Enter only opens the popup");
    state.cycle_model_parameter_focus(false);
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &ctx,
    );
    assert_eq!(
        effects,
        vec![
            Effect::ClearTextarea,
            Effect::SwitchModel(ModelSelection::ProviderModel(picked))
        ]
    );
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);

    execute_slash_effects(&mut state, effects, &engine, &cmd_tx).await;

    assert_eq!(
        *stub.switched_to.lock().expect("stub switch lock"),
        vec!["small".to_string()]
    );
    assert_eq!(engine.config().model, "small");
    // The confirmation is a TUI-only notice — never injected into the
    // conversation (see `Effect::SwitchModel`'s handler for why a
    // mid-conversation `role:"system"` message is unsafe).
    assert!(matches!(
        state.chat_entries.last(),
        Some(crate::tui_reducer_state::ChatEntry::Notice { text }) if text.contains("small")
    ));
    let command = cmd_rx.try_recv().expect("a model-changed command");
    assert!(matches!(
        command,
        AgentCommand::RecordModelChanged { model, .. } if model == "small"
    ));
    assert!(cmd_rx.try_recv().is_err(), "no further commands are sent");
}

#[tokio::test]
async fn selecting_a_named_engine_shortcut_activates_that_exact_engine() {
    use crate::llm::EngineRouter;

    let (mut state, textarea, cmd_tx, _cmd_rx) = setup();
    let engine_a = StubEngine::with_models(&["shared-model"], "shared-model");
    let engine_b = StubEngine::with_models(&["shared-model"], "shared-model");
    {
        let engine_config = &mut *engine_a.config.lock().expect("engine A config lock");
        engine_config.temperature = Some(0.1);
        engine_config.context_length = Some(8_192);
        engine_config.soft_compaction_threshold = 0.6;
    }
    {
        let engine_config = &mut *engine_b.config.lock().expect("engine B config lock");
        engine_config.temperature = Some(0.8);
        engine_config.context_length = Some(32_768);
        engine_config.soft_compaction_threshold = 0.8;
    }
    let router = EngineRouter::new(
        HashMap::from([
            (
                "engine-a".to_string(),
                Arc::clone(&engine_a) as Arc<dyn Engine>,
            ),
            (
                "engine-b".to_string(),
                Arc::clone(&engine_b) as Arc<dyn Engine>,
            ),
        ]),
        "engine-a",
    )
    .expect("router");
    let engine: Arc<dyn Engine> = Arc::new(router);

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let SlashOverlay::ModelPicker {
        choices, selected, ..
    } = &state.slash_overlay
    else {
        panic!("expected the model picker, got {:?}", state.slash_overlay);
    };
    assert_eq!(
        choices
            .iter()
            .filter(|choice| choice.is_active)
            .filter_map(|choice| choice.engine_name.as_deref())
            .collect::<Vec<_>>(),
        vec!["engine-a"],
        "only the active named engine is marked active when sibling shortcuts share a model"
    );
    assert_eq!(*selected, 0, "the active engine shortcut is preselected");

    state.move_slash_selection(1);
    assert_eq!(
        state
            .selected_model()
            .and_then(|choice| choice.engine_name.as_deref()),
        Some("engine-b"),
        "the test must select engine B's named shortcut"
    );
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea_ctx_from(&textarea),
    );
    assert!(effects.is_empty(), "the first Enter only opens the popup");
    state.cycle_model_parameter_focus(false);
    let effects = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &textarea_ctx_from(&textarea),
    );
    execute_slash_effects(&mut state, effects, &engine, &cmd_tx).await;

    assert_eq!(
        engine.active_engine_name().as_deref(),
        Some("engine-b"),
        "the exact named shortcut, not a provider representative, must become active"
    );
    assert_eq!(
        engine_a.config().model,
        "shared-model",
        "activating engine B must not mutate engine A"
    );
    assert_eq!(engine_b.config().model, "shared-model");
    assert_eq!(engine.config().temperature, Some(0.8));
    assert_eq!(engine.config().context_length, Some(32_768));
    assert_eq!(engine.config().soft_compaction_threshold, 0.8);
    assert_eq!(engine_a.config().temperature, Some(0.1));
    assert_eq!(engine_a.config().context_length, Some(8_192));
    assert_eq!(engine_a.config().soft_compaction_threshold, 0.6);

    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;
    let SlashOverlay::ModelPicker {
        choices, selected, ..
    } = &state.slash_overlay
    else {
        panic!(
            "expected the reopened model picker, got {:?}",
            state.slash_overlay
        );
    };
    assert!(
        choices.iter().any(|choice| {
            choice.engine_name.as_deref() == Some("engine-b") && choice.is_active
        }),
        "reopening the picker must mark the active same-model engine by name"
    );
    assert_eq!(
        state
            .selected_model()
            .and_then(|choice| choice.engine_name.as_deref()),
        Some("engine-b"),
        "reopening the picker must preselect the exact active engine"
    );
    assert_eq!(*selected, 1);
}

#[tokio::test]
async fn escape_dismisses_the_model_picker_without_switching() {
    let (mut state, textarea, cmd_tx, _cmd_rx) = setup();
    let stub = StubEngine::with_models(&["small", "large"], "large");
    let engine: Arc<dyn Engine> = stub.clone();
    execute_slash_effects(
        &mut state,
        vec![Effect::ListModels { filter: None }],
        &engine,
        &cmd_tx,
    )
    .await;

    let ctx = textarea_ctx_from(&textarea);
    presenter::update(&mut state, TuiEvent::Input(InputEvent::Escape), &ctx);

    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
    assert!(stub
        .switched_to
        .lock()
        .expect("stub switch lock")
        .is_empty());
}

fn restricted_stub_with_favorites(
    model_ids: &[&str],
    engine_model: &str,
    patterns: &[&str],
    favorites: &[&str],
) -> Arc<StubEngine> {
    let base = StubEngine::with_named_engine(
        model_ids,
        engine_model,
        "shortcut",
        engine_model,
        &[],
        None,
        None,
        None,
    );
    let base = Arc::try_unwrap(base).unwrap_or_else(|_| panic!("the stub engine is unshared"));
    let patterns: Vec<String> = patterns.iter().map(|pattern| pattern.to_string()).collect();
    Arc::new(StubEngine {
        favorite_models: vec![(
            "stub".to_string(),
            favorites.iter().map(|id| id.to_string()).collect(),
        )],
        model_policy: Some(
            crate::config::ModelPolicy::compile(Some(&patterns)).expect("valid patterns"),
        ),
        ..base
    })
}

fn picker_rows(state: &AppState) -> Vec<(Option<String>, String, bool)> {
    let SlashOverlay::ModelPicker {
        choices, filter, ..
    } = &state.slash_overlay
    else {
        panic!("expected a model picker, got {:?}", state.slash_overlay);
    };
    crate::tui_reducer_state::matching_model_indices(choices, filter)
        .into_iter()
        .map(|index| {
            let choice = &choices[index];
            (
                choice.engine_name.clone(),
                choice.selection.model.id.clone(),
                choice.is_favorite(),
            )
        })
        .collect()
}

#[test]
fn picker_orders_engines_then_favorites_in_configured_order_then_the_rest() {
    let engine: Arc<dyn Engine> = restricted_stub_with_favorites(
        &["alpha", "bravo", "charlie", "delta"],
        "alpha",
        &["*"],
        &["delta", "missing", "bravo", "delta", "charlie"],
    );
    let mut state = AppState::new();
    let models = ModelListResult::Models(
        ["alpha", "bravo", "charlie", "delta"]
            .iter()
            .map(|id| crate::llm::ProviderModelOption {
                context_length_override: None,
                max_output_tokens_override: None,
                provider_connection: "stub".to_string(),
                model: crate::llm::ModelInfo {
                    pricing: None,
                    score: None,
                    id: id.to_string(),
                    context_length: None,
                    max_output_tokens: None,
                    reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                    reasoning_efforts: None,
                    reasoning_default: None,
                    input_modalities: None,
                },
                reasoning_effort: None,
            })
            .collect(),
    );

    apply_model_list_result(&mut state, None, models, &engine);

    let rows = picker_rows(&state);
    assert_eq!(
        rows.iter()
            .map(|(engine_name, id, favorite)| (engine_name.is_some(), id.as_str(), *favorite))
            .collect::<Vec<_>>(),
        vec![
            (true, "alpha", false),
            (false, "delta", true),
            (false, "bravo", true),
            (false, "charlie", true),
            (false, "alpha", false),
        ],
        "named engine, favorites in array order (duplicates and absent IDs dropped), rest"
    );
}

#[test]
fn shortcuts_stay_selectable_when_the_catalog_is_unavailable_or_empty() {
    let engine: Arc<dyn Engine> =
        restricted_stub_with_favorites(&[], "openai/gpt-6-luna", &["openai/*"], &[]);
    for result in [
        ModelListResult::Timeout,
        ModelListResult::ProviderError(anyhow::anyhow!("offline")),
        ModelListResult::Models(Vec::new()),
    ] {
        let mut state = AppState::new();
        apply_model_list_result(&mut state, None, result, &engine);
        assert_eq!(
            picker_rows(&state),
            vec![(
                Some("shortcut".to_string()),
                "openai/gpt-6-luna".to_string(),
                false
            )]
        );
    }
}

#[test]
fn disallowed_shortcuts_are_not_listed_and_outcomes_stay_distinguishable() {
    let engine: Arc<dyn Engine> =
        restricted_stub_with_favorites(&[], "legacy/model", &["openai/*"], &[]);

    let mut outage_state = AppState::new();
    apply_model_list_result(&mut outage_state, None, ModelListResult::Timeout, &engine);
    assert!(matches!(outage_state.slash_overlay, SlashOverlay::Hidden));
    assert!(outage_state.chat_entries.iter().any(|entry| matches!(
        entry,
        crate::tui_reducer_state::ChatEntry::Notice { text }
            if text.contains("did not answer")
    )));

    let mut empty_state = AppState::new();
    apply_model_list_result(
        &mut empty_state,
        None,
        ModelListResult::Models(Vec::new()),
        &engine,
    );
    assert!(matches!(empty_state.slash_overlay, SlashOverlay::Hidden));
    assert!(empty_state.chat_entries.iter().any(|entry| matches!(
        entry,
        crate::tui_reducer_state::ChatEntry::Notice { text }
            if text.contains("No eligible models")
    )));
}

#[test]
fn a_filter_matching_nothing_keeps_the_picker_open_with_favorites_intact() {
    let engine: Arc<dyn Engine> =
        restricted_stub_with_favorites(&[], "openai/gpt-6-luna", &["openai/*"], &[]);
    let mut state = AppState::new();

    apply_model_list_result(
        &mut state,
        Some("zzz".to_string()),
        ModelListResult::Timeout,
        &engine,
    );

    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("expected an open picker");
    };
    assert_eq!(choices.len(), 1);
    assert!(picker_rows(&state).is_empty());
}

fn gateway_picker_engine(effort: Option<&str>) -> Arc<dyn Engine> {
    let connection = "not-a-provider-kind";
    let model = "upstream/model";
    let config = EngineConfig {
        provider_connection: connection.to_string(),
        model: model.to_string(),
        temperature: None,
        context_length: Some(32_000),
        max_output_tokens: None,
        api_base_url: Some("http://127.0.0.1:9".to_string()),
        api_key: None,
        reasoning: effort.map(str::to_string),
        compact_target_ratio: 0.4,
        soft_compaction_threshold: 0.5,
        hard_compaction_threshold: 0.8,
    };
    let engine: Arc<dyn Engine> = Arc::new(crate::llm::EngineImpl::new(
        Arc::new(crate::llm::EdenAiProvider::new(
            connection.to_string(),
            "http://127.0.0.1:9".to_string(),
            model.to_string(),
            None,
        )),
        config,
    ));
    Arc::new(
        crate::llm::engine::EngineRouter::new(
            HashMap::from([("gateway-shortcut".to_string(), engine)]),
            "gateway-shortcut",
        )
        .expect("router"),
    )
}

#[tokio::test]
async fn gateway_shortcut_after_catalog_failure_applies_enter_without_acknowledgment() {
    let engine = gateway_picker_engine(Some("medium"));
    let (mut state, _textarea, commands, mut received_commands) = setup();
    apply_model_list_result(&mut state, None, ModelListResult::Timeout, &engine);
    let choice = state.selected_model().expect("shortcut");
    assert!(choice
        .label
        .details_text()
        .contains("reasoning: medium (unverified)"));
    assert_eq!(choice.selection.model.reasoning_efforts, None);
    assert!(matches!(
        choice.to_model_selection(),
        ModelSelection::NamedEngine {
            reasoning_effort: crate::llm::engine::ReasoningEffortChange::Unchanged,
            ..
        }
    ));
    let context = TextareaContext {
        is_empty: true,
        text: String::new(),
        cursor_screen_row: 0,
        screen_row_is_last: true,
        ..TextareaContext::default()
    };
    let first_enter = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &context,
    );
    assert!(first_enter.is_empty());
    state.move_model_parameter_cursor(1);
    state.adjust_model_parameter(1);
    state.cycle_model_parameter_focus(false);
    let confirm = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &context,
    );
    assert!(matches!(
        confirm.as_slice(),
        [Effect::ClearTextarea, Effect::SwitchModel(_)]
    ));
    execute_slash_effects(&mut state, confirm, &engine, &commands).await;
    assert_eq!(engine.reasoning_effort().as_deref(), Some("high"));
    assert!(matches!(
        received_commands.try_recv(),
        Ok(AgentCommand::RecordModelChanged { .. })
    ));
    assert_eq!(state.slash_overlay, SlashOverlay::Hidden);
}

#[tokio::test]
async fn rejected_gateway_picker_selection_publishes_no_model_change_or_settings() {
    let engine = gateway_picker_engine(Some("medium"));
    let (mut state, _textarea, commands, mut received_commands) = setup();
    apply_model_list_result(&mut state, None, ModelListResult::Timeout, &engine);
    let mut choice = state.selected_model().expect("shortcut").clone();
    let before = engine.config();
    let before_runtime = engine.runtime_snapshot().expect("runtime snapshot");
    choice.selection.reasoning_effort = Some("invalid".to_string());
    choice.selection.context_length_override = Some(64_000);
    execute_slash_effects(
        &mut state,
        vec![Effect::SwitchModel(choice.to_model_selection())],
        &engine,
        &commands,
    )
    .await;
    assert!(received_commands.try_recv().is_err());
    assert_eq!(engine.config().model, before.model);
    assert_eq!(engine.config().context_length, before.context_length);
    assert_eq!(engine.reasoning_effort().as_deref(), Some("medium"));
    let after_runtime = engine.runtime_snapshot().expect("runtime snapshot");
    assert_eq!(after_runtime.context_length, before_runtime.context_length);
    assert_eq!(
        after_runtime.context_length_override,
        before_runtime.context_length_override
    );
    assert_eq!(
        after_runtime.input_modalities,
        before_runtime.input_modalities
    );
    assert_eq!(after_runtime.model_info, before_runtime.model_info);
    assert_eq!(
        engine.active_engine_name().as_deref(),
        Some("gateway-shortcut")
    );
    assert!(
        state.chat_entries.iter().any(|entry| matches!(entry,
        crate::tui_reducer_state::ChatEntry::Notice { text } if text.contains("Could not switch")))
    );
}

#[test]
fn gateway_catalog_evidence_reaches_named_and_raw_picker_rows() {
    let engine = gateway_picker_engine(Some("medium"));
    let mut state = AppState::new();
    let option = crate::llm::ProviderModelOption {
        provider_connection: "not-a-provider-kind".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "upstream/model".to_string(),
            context_length: Some(128_000),
            reasoning_evidence: crate::llm::ReasoningEvidence::Supported,
            max_output_tokens: None,
            reasoning_efforts: Some(Vec::new()),
            reasoning_default: None,
            input_modalities: Some(vec![crate::llm::InputModality::Image]),
        },
        reasoning_effort: None,
        context_length_override: None,
        max_output_tokens_override: None,
    };
    apply_model_list_result(
        &mut state,
        None,
        ModelListResult::Models(vec![option]),
        &engine,
    );
    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("picker");
    };
    assert_eq!(choices.len(), 2);
    for choice in choices {
        assert_eq!(
            choice.selection.model.reasoning_evidence,
            crate::llm::ReasoningEvidence::Supported
        );
        assert_eq!(choice.selection.model.reasoning_efforts, Some(Vec::new()));
        assert!(choice
            .label
            .details_text()
            .contains("reasoning: medium (unverified)"));
        assert!(choice.label.details_text().contains("[I]"));
    }
}

#[tokio::test]
async fn gateway_shortcut_escape_keeps_profile_effort_and_default_reset_applies() {
    let engine = gateway_picker_engine(Some("medium"));
    let (mut state, _textarea, commands, mut received_commands) = setup();
    apply_model_list_result(
        &mut state,
        None,
        ModelListResult::ProviderError(anyhow::anyhow!("offline")),
        &engine,
    );
    state.open_model_parameters();
    state.move_model_parameter_cursor(1);
    state.adjust_model_parameter(-3);
    let context = TextareaContext {
        is_empty: true,
        text: String::new(),
        cursor_screen_row: 0,
        screen_row_is_last: true,
        ..TextareaContext::default()
    };
    let escape = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Esc))),
        &context,
    );
    assert!(escape.is_empty());
    assert_eq!(
        state
            .selected_model()
            .unwrap()
            .selection
            .reasoning_effort
            .as_deref(),
        Some("medium")
    );
    assert_eq!(engine.reasoning_effort().as_deref(), Some("medium"));
    assert!(received_commands.try_recv().is_err());
    state.open_model_parameters();
    state.move_model_parameter_cursor(1);
    state.adjust_model_parameter(-3);
    state.cycle_model_parameter_focus(false);
    let confirm = presenter::update(
        &mut state,
        TuiEvent::Input(InputEvent::KeyInput(key_event(KeyCode::Enter))),
        &context,
    );
    execute_slash_effects(&mut state, confirm, &engine, &commands).await;
    assert_eq!(engine.reasoning_effort(), None);
    assert_eq!(
        engine.effective_reasoning_provenance(),
        crate::llm::ReasoningEffortProvenance::ProviderDefault
    );
    assert!(matches!(
        received_commands.try_recv(),
        Ok(AgentCommand::RecordModelChanged { .. })
    ));
}

#[test]
fn gateway_shortcut_outage_retains_active_runtime_capability_evidence() {
    let engine = gateway_picker_engine(Some("medium"));
    let option = crate::llm::ProviderModelOption {
        provider_connection: "not-a-provider-kind".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "upstream/model".to_string(),
            context_length: Some(128_000),
            reasoning_evidence: crate::llm::ReasoningEvidence::Supported,
            reasoning_efforts: Some(vec!["medium".to_string(), "high".to_string()]),
            max_output_tokens: None,
            reasoning_default: Some("medium".to_string()),
            input_modalities: Some(vec![crate::llm::InputModality::Image]),
        },
        reasoning_effort: Some("medium".to_string()),
        context_length_override: None,
        max_output_tokens_override: None,
    };
    engine
        .select_model(&ModelSelection::ProviderModel(option))
        .expect("advertised selection");
    let mut state = AppState::new();
    apply_model_list_result(&mut state, None, ModelListResult::Timeout, &engine);
    let choice = state.selected_model().expect("shortcut");
    assert_eq!(
        choice.selection.model.reasoning_evidence,
        crate::llm::ReasoningEvidence::Supported
    );
    assert_eq!(
        choice.selection.model.reasoning_efforts,
        Some(vec!["medium".to_string(), "high".to_string()])
    );
    assert!(choice.label.details_text().contains("reasoning: medium"));
    assert!(!choice.label.details_text().contains("(unverified)"));
    assert!(choice
        .label
        .details_text()
        .contains("reasoning capability: supported"));
}

#[test]
fn gateway_outage_retains_inactive_named_engine_evidence() {
    let configured = gateway_picker_engine(Some("medium"));
    let mut configuration = configured.config();
    configuration.provider_connection = "inactive-connection".to_string();
    let inactive: Arc<dyn Engine> = Arc::new(crate::llm::EngineImpl::new(
        Arc::new(crate::llm::EdenAiProvider::new(
            configuration.provider_connection.clone(),
            "http://127.0.0.1:9".to_string(),
            configuration.model.clone(),
            None,
        )),
        configuration.clone(),
    ));
    let evidence = crate::llm::ModelInfo {
        pricing: None,
        score: None,
        id: configuration.model.clone(),
        context_length: Some(128_000),
        max_output_tokens: None,
        reasoning_evidence: crate::llm::ReasoningEvidence::Supported,
        reasoning_efforts: Some(vec!["medium".to_string(), "high".to_string()]),
        reasoning_default: None,
        input_modalities: Some(vec![crate::llm::InputModality::Image]),
    };
    inactive
        .switch_model_option(&crate::llm::ProviderModelOption {
            provider_connection: configuration.provider_connection,
            model: evidence.clone(),
            reasoning_effort: Some("medium".to_string()),
            context_length_override: None,
            max_output_tokens_override: None,
        })
        .expect("advertised selection");
    let engine: Arc<dyn Engine> = Arc::new(
        crate::llm::engine::EngineRouter::new(
            HashMap::from([
                ("active".to_string(), configured),
                ("inactive".to_string(), inactive),
            ]),
            "active",
        )
        .expect("router"),
    );
    let mut state = AppState::new();
    apply_model_list_result(&mut state, None, ModelListResult::Timeout, &engine);
    let SlashOverlay::ModelPicker { choices, .. } = &state.slash_overlay else {
        panic!("picker");
    };
    let choice = choices
        .iter()
        .find(|choice| choice.engine_name.as_deref() == Some("inactive"))
        .expect("inactive shortcut");
    let mut displayed_evidence = evidence;
    displayed_evidence.context_length = Some(32_000);
    assert_eq!(choice.selection.model, displayed_evidence);
    assert_eq!(choice.catalog_context_length, Some(128_000));
    assert!(!choice.label.details_text().contains("unverified"));
}

/// Stub whose named-engine selection always succeeds and reports a fixed effort.
struct EffortStubEngine(Arc<StubEngine>);

impl Engine for EffortStubEngine {
    fn chat<'a>(
        &'a self,
        messages: Vec<crate::agent::Message>,
        tools: Vec<crate::llm::ToolSchema>,
        cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<mpsc::Receiver<crate::agent::StreamEvent>>>
    {
        self.0.chat(messages, tools, cancel)
    }

    fn config(&self) -> EngineConfig {
        self.0.config()
    }

    fn list_models(
        &self,
    ) -> futures::future::BoxFuture<'_, anyhow::Result<Vec<crate::llm::ModelInfo>>> {
        self.0.list_models()
    }

    fn switch_model(&self, model: &str) -> anyhow::Result<()> {
        self.0.switch_model(model)
    }

    fn reasoning_effort(&self) -> Option<String> {
        Some("medium".to_string())
    }

    fn select_model(&self, _selection: &ModelSelection) -> anyhow::Result<()> {
        Ok(())
    }

    fn active_engine_name(&self) -> Option<String> {
        Some("haiku-engine".to_string())
    }
}

/// Switch to the named stub engine; returns the confirmation notice and the
/// warning notice, if one followed it.
async fn named_engine_switch_notices(catalog_models: &[&str]) -> (String, Option<String>) {
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let stub = StubEngine::with_models(catalog_models, "haiku");
    let engine: Arc<dyn Engine> = Arc::new(EffortStubEngine(stub));
    let selection = ModelSelection::NamedEngine {
        engine_name: "haiku-engine".to_string(),
        option: crate::llm::ProviderModelOption {
            provider_connection: "stub".to_string(),
            model: crate::llm::ModelInfo {
                pricing: None,
                score: None,
                id: "haiku".to_string(),
                max_output_tokens: None,
                context_length: None,
                reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                reasoning_efforts: None,
                reasoning_default: None,
                input_modalities: None,
            },
            reasoning_effort: Some("medium".to_string()),
            context_length_override: None,
            max_output_tokens_override: None,
        },
        reasoning_effort: crate::llm::ReasoningEffortChange::Unchanged,
    };
    switch_model(&mut state, &selection, &engine, &cmd_tx).await;
    let mut entries = state.chat_entries.iter().rev();
    match (entries.next(), entries.next()) {
        (
            Some(ChatEntry::WarningNotice { text: warning }),
            Some(ChatEntry::Notice { text: notice }),
        ) => (notice.clone(), Some(warning.clone())),
        (Some(ChatEntry::Notice { text: notice }), _) => (notice.clone(), None),
        other => panic!("unexpected notices: {other:?}"),
    }
}

/// Engine whose request preparation queues an uncertainty warning.
struct RequestNoticeEngine {
    inner: Arc<dyn Engine>,
    queued: std::sync::Mutex<Vec<String>>,
}

impl Engine for RequestNoticeEngine {
    fn chat<'a>(
        &'a self,
        messages: Vec<crate::agent::Message>,
        tools: Vec<crate::llm::ToolSchema>,
        cancel: tokio_util::sync::CancellationToken,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<mpsc::Receiver<crate::agent::StreamEvent>>>
    {
        self.inner.chat(messages, tools, cancel)
    }

    fn config(&self) -> EngineConfig {
        self.inner.config()
    }

    fn list_models(
        &self,
    ) -> futures::future::BoxFuture<'_, anyhow::Result<Vec<crate::llm::ModelInfo>>> {
        self.inner.list_models()
    }

    fn switch_model(&self, model: &str) -> anyhow::Result<()> {
        self.inner.switch_model(model)
    }

    fn select_model(&self, _selection: &ModelSelection) -> anyhow::Result<()> {
        Ok(())
    }

    fn prepare_request_notices(&self) -> anyhow::Result<()> {
        self.queued
            .lock()
            .unwrap()
            .push("effort is unverified".to_string());
        Ok(())
    }

    fn take_pending_notices(&self) -> Vec<String> {
        std::mem::take(&mut *self.queued.lock().unwrap())
    }
}

#[tokio::test]
async fn request_time_engine_warning_joins_the_switch_notice() {
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = Arc::new(RequestNoticeEngine {
        inner: StubEngine::with_models(&["opus"], "opus"),
        queued: std::sync::Mutex::default(),
    });
    let selection = ModelSelection::ProviderModel(crate::llm::ProviderModelOption {
        provider_connection: "stub".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "opus".to_string(),
            max_output_tokens: None,
            context_length: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: None,
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: None,
        context_length_override: None,
        max_output_tokens_override: None,
    });

    switch_model(&mut state, &selection, &engine, &cmd_tx).await;

    assert!(matches!(
        state.chat_entries.last(),
        Some(ChatEntry::Notice { text }) if text.contains("Switched to") && text.contains("effort is unverified")
    ));
    assert!(engine.take_pending_notices().is_empty());
}

#[tokio::test]
async fn a_switch_during_a_turn_stages_its_notice_until_the_agent_applies_it() {
    let (mut state, _textarea, cmd_tx, _cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["haiku", "opus"], "haiku");
    let selection = ModelSelection::ProviderModel(crate::llm::ProviderModelOption {
        provider_connection: "stub".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "opus".to_string(),
            max_output_tokens: None,
            context_length: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: None,
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: None,
        context_length_override: None,
        max_output_tokens_override: None,
    });
    state.mode = crate::tui_reducer_state::TuiMode::Streaming;

    switch_model(&mut state, &selection, &engine, &cmd_tx).await;

    assert!(state.chat_entries.is_empty(), "{:?}", state.chat_entries);
    assert_eq!(state.pending_model_notices.len(), 1);
    state.apply_staged_model_notice();
    assert!(matches!(
        state.chat_entries.last(),
        Some(ChatEntry::Notice { text }) if text.contains("opus")
    ));
}

#[tokio::test]
async fn activation_after_a_save_records_history_only_for_an_actual_change() {
    let selection = |model: &str| {
        ModelSelection::ProviderModel(crate::llm::ProviderModelOption {
            provider_connection: "stub".to_string(),
            model: crate::llm::ModelInfo {
                pricing: None,
                score: None,
                id: model.to_string(),
                max_output_tokens: None,
                context_length: None,
                reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
                reasoning_efforts: None,
                reasoning_default: None,
                input_modalities: None,
            },
            reasoning_effort: None,
            context_length_override: None,
            max_output_tokens_override: None,
        })
    };
    let (mut state, _textarea, cmd_tx, mut cmd_rx) = setup();
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["haiku", "opus"], "haiku");

    let unchanged_from = Some(ModelSnapshot::of(engine.as_ref()));
    switch_model_recording(
        &mut state,
        &selection("haiku"),
        &engine,
        &cmd_tx,
        unchanged_from.clone(),
    )
    .await;
    assert!(cmd_rx.try_recv().is_err(), "nothing changed");

    switch_model_recording(
        &mut state,
        &selection("opus"),
        &engine,
        &cmd_tx,
        unchanged_from,
    )
    .await;
    assert!(matches!(
        cmd_rx.try_recv(),
        Ok(AgentCommand::RecordModelChanged { model, .. }) if model == "opus"
    ));

    switch_model(&mut state, &selection("opus"), &engine, &cmd_tx).await;
    assert!(
        cmd_rx.try_recv().is_ok(),
        "ordinary /models switches always record"
    );

    // A snapshot taken before the engine was replaced still counts as a change.
    let before = ModelSnapshot::of(engine.as_ref());
    switch_model_recording(
        &mut state,
        &selection("haiku"),
        &engine,
        &cmd_tx,
        Some(before),
    )
    .await;
    assert!(cmd_rx.try_recv().is_ok(), "haiku differs from opus");
}

#[tokio::test]
async fn named_engine_switch_adds_an_orange_notice_for_a_model_missing_from_the_catalog() {
    let (notice, warning) = named_engine_switch_notices(&["other"]).await;
    assert!(notice.contains("Reasoning effort: medium."), "{notice}");
    assert_eq!(
        warning.as_deref(),
        Some("Engine 'haiku-engine' has settings the provider catalog does not advertise: model not in catalog.")
    );
}

#[tokio::test]
async fn named_engine_switch_for_a_cataloged_model_never_reports_a_missing_model() {
    let (_, warning) = named_engine_switch_notices(&["haiku"]).await;
    assert!(
        !warning.unwrap_or_default().contains("model not in catalog"),
        "the model is listed"
    );
}

#[tokio::test]
async fn startup_check_warns_when_the_active_engine_model_is_not_in_the_catalog() {
    let engine: Arc<dyn Engine> = Arc::new(EffortStubEngine(StubEngine::with_models(
        &["other"],
        "haiku",
    )));
    let mut check = start_startup_engine_check(&engine, Vec::new());
    let notices = wait_for_startup_engine_check(&mut check).await;
    assert_eq!(
        notices,
        vec!["Engine 'haiku-engine' has settings the provider catalog does not advertise: model not in catalog.".to_string()]
    );
    assert!(check.is_none(), "the check resolves only once");
}

#[tokio::test]
async fn startup_check_is_skipped_without_a_named_engine() {
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["haiku"], "haiku");
    assert!(start_startup_engine_check(&engine, Vec::new()).is_none());
}

#[tokio::test]
async fn startup_check_warns_for_each_role_sharing_a_misconfigured_engine() {
    let conversation: Arc<dyn Engine> = StubEngine::with_models(&["haiku"], "haiku");
    let missing = || -> Arc<dyn Engine> {
        Arc::new(EffortStubEngine(StubEngine::with_models(
            &["other"],
            "haiku",
        )))
    };
    let extra_targets = vec![
        (
            "haiku-engine".to_string(),
            "Utility engine 'haiku-engine'".to_string(),
            missing(),
        ),
        (
            "haiku-engine".to_string(),
            "Compaction engine 'haiku-engine'".to_string(),
            missing(),
        ),
    ];
    let mut check = start_startup_engine_check(&conversation, extra_targets);
    let notices = wait_for_startup_engine_check(&mut check).await;
    assert_eq!(
        notices,
        vec![
            "Utility engine 'haiku-engine' has settings the provider catalog does not advertise: model not in catalog.".to_string(),
            "Compaction engine 'haiku-engine' has settings the provider catalog does not advertise: model not in catalog.".to_string(),
        ]
    );
}

fn warning_option(effort: Option<&str>) -> crate::llm::ProviderModelOption {
    crate::llm::ProviderModelOption {
        provider_connection: "stub".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: "m".to_string(),
            max_output_tokens: Some(50),
            context_length: Some(100),
            reasoning_evidence: crate::llm::ReasoningEvidence::Supported,
            reasoning_efforts: Some(vec!["low".to_string()]),
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: effort.map(str::to_string),
        context_length_override: None,
        max_output_tokens_override: None,
    }
}

#[test]
fn engine_warnings_flag_a_model_missing_from_the_catalog_only_once() {
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["m"], "m");
    let option = warning_option(Some("high"));
    assert_eq!(
        engine_configuration_warnings(None, &option, Some(1_000), None, &engine),
        vec!["model not in catalog".to_string()]
    );
}

#[test]
fn engine_warnings_flag_each_unadvertised_setting() {
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["m"], "m");
    let option = warning_option(Some("high"));
    assert_eq!(
        engine_configuration_warnings(Some(&option.model), &option, Some(101), Some(51), &engine),
        vec![
            "context not advertised".to_string(),
            "max output not advertised".to_string(),
            "reasoning not advertised (available: low)".to_string(),
        ]
    );
}

#[test]
fn engine_warnings_are_empty_for_advertised_or_unstated_settings() {
    let engine: Arc<dyn Engine> = StubEngine::with_models(&["m"], "m");
    let option = warning_option(Some("low"));
    assert!(engine_configuration_warnings(
        Some(&option.model),
        &option,
        Some(100),
        Some(50),
        &engine
    )
    .is_empty());
    let mut unstated = warning_option(None);
    unstated.model.context_length = None;
    unstated.model.max_output_tokens = None;
    assert!(engine_configuration_warnings(
        Some(&unstated.model),
        &unstated,
        Some(9_999),
        Some(9_999),
        &engine
    )
    .is_empty());
}

#[test]
fn picker_score_suffix_fallback_displays_the_most_specific_match() {
    let scores = crate::llm::model_scores::parse_model_scores(
        "\"vendor-gpt-6.1-sol\" = 91\n\
         \"gpt-6.1-sol\" = { low = 60, high = 80 }\n\
         sol = 20\n\
         \"alpha-gpt-6-1-mini\" = 66\n",
    );
    assert!(scores.problems.is_empty());
    let option = |model_id: &str| crate::llm::ProviderModelOption {
        context_length_override: None,
        max_output_tokens_override: None,
        provider_connection: "connection".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: model_id.to_string(),
            context_length: None,
            max_output_tokens: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: None,
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: None,
    };
    let mut models = vec![
        option("provider/VENDOR-GPT-6-1-SOL@eu"),
        option("provider/region-gateway-gpt-6-1-sol"),
        option("provider/other-sol"),
        option("provider/beta-gpt-6-1-mini"),
    ];
    super::super::models::attach_model_scores(&mut models, &scores.scores);
    for (model, expected) in models.iter().zip([
        Some("score: 91"),
        Some("score: 60–80"),
        Some("score: 20"),
        None,
    ]) {
        let label = crate::tui_reducer_state::model_choice_parts(model);
        assert_eq!(
            label
                .details
                .iter()
                .find(|detail| detail.starts_with("score: "))
                .map(String::as_str),
            expected,
            "model {}",
            model.model.id
        );
    }
}

#[test]
fn attach_model_scores_matches_normalized_names_and_skips_unmatched_models() {
    let scores = crate::llm::model_scores::parse_model_scores("\"gpt-5\" = 80\n").scores;
    let option = |model_id: &str| crate::llm::ProviderModelOption {
        context_length_override: None,
        max_output_tokens_override: None,
        provider_connection: "connection".to_string(),
        model: crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: model_id.to_string(),
            context_length: None,
            max_output_tokens: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: None,
            reasoning_default: None,
            input_modalities: None,
        },
        reasoning_effort: None,
    };
    let mut models = vec![option("openai/gpt-5"), option("gpt-5-mini")];
    super::super::models::attach_model_scores(&mut models, &scores);
    assert_eq!(
        models[0].model.score,
        Some(crate::llm::ModelScore::Plain(80.0))
    );
    assert_eq!(models[1].model.score, None);
}
