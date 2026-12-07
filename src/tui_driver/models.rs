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

use crate::agent::AgentCommand;
use crate::llm::engine::{Engine, ModelSelection};
use crate::tui_reducer_state::{
    engine_choice_parts, extract_models_filter, matching_model_indices, model_choice_parts,
    AppState, ConfiguredBaseline, ModelChoice, SlashOverlay,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// How long `/models` waits for the provider's model list before giving up.
const MODEL_LIST_TIMEOUT: Duration = Duration::from_secs(15);

/// Result of a provider catalog request, including the two failures that need
/// distinct user-facing messages.
pub(super) enum ModelListResult {
    Models(Vec<crate::llm::ProviderModelOption>),
    PartialFailure {
        models: Vec<crate::llm::ProviderModelOption>,
        failures: Vec<String>,
    },
    ProviderError(anyhow::Error),
    Timeout,
}

/// A model catalog request owned by the TUI driver.
pub(super) struct PendingModelList {
    filter: Option<String>,
    task: tokio::task::JoinHandle<ModelListResult>,
}

/// Query one provider catalog without tying the request to the driver's event
/// loop.
pub(super) async fn fetch_model_list(engine: Arc<dyn Engine>) -> ModelListResult {
    match tokio::time::timeout(
        MODEL_LIST_TIMEOUT,
        engine.list_model_options_with_failures(),
    )
    .await
    {
        Ok(Ok((models, failures))) if !failures.is_empty() => {
            ModelListResult::PartialFailure { models, failures }
        }
        Ok(Ok((models, _))) => ModelListResult::Models(models),
        Ok(Err(error)) => ModelListResult::ProviderError(error),
        Err(_) => ModelListResult::Timeout,
    }
}

/// Start a model catalog request, cancelling any older request whose result is
/// no longer relevant to the visible picker.
pub(super) fn start_model_list(
    pending_model_list: &mut Option<PendingModelList>,
    filter: Option<String>,
    engine: &Arc<dyn Engine>,
) {
    abort_pending_model_list(pending_model_list);
    let task = tokio::spawn(fetch_model_list(Arc::clone(engine)));
    *pending_model_list = Some(PendingModelList { filter, task });
}

/// Cancel a model catalog request that is no longer needed by the UI.
pub(super) fn abort_pending_model_list(pending_model_list: &mut Option<PendingModelList>) {
    if let Some(pending) = pending_model_list.take() {
        pending.task.abort();
    }
}

/// Resume a `/models` catalog request that a pause (tool approval, clarify)
/// interrupted.
///
/// A result completing while the pause hid the overlay is discarded — the
/// result branch only applies to a visible `SlashOverlay::LoadingModels` —
/// so once `RestoreSlashOverlay` puts `LoadingModels` back, the request must
/// be made again for the picker to ever populate. When the original request
/// is still in flight, its pending handle remains and the existing result
/// branch applies it on arrival, so this is a no-op then.
pub(super) fn resume_interrupted_model_list(
    state: &AppState,
    pending_model_list: &mut Option<PendingModelList>,
    engine: &Arc<dyn Engine>,
    draft: &str,
) {
    if !matches!(state.slash_overlay, SlashOverlay::LoadingModels) {
        return;
    }
    if pending_model_list.is_some() {
        return;
    }
    start_model_list(
        pending_model_list,
        Some(extract_models_filter(draft)),
        engine,
    );
}

/// Wait for the current catalog request, or remain disabled when no request is
/// active so the main `select!` loop can continue handling other events.
pub(super) async fn wait_for_model_list(
    pending_model_list: &mut Option<PendingModelList>,
) -> Option<(Option<String>, ModelListResult)> {
    let Some(pending) = pending_model_list.as_mut() else {
        return std::future::pending().await;
    };
    let filter = pending.filter.clone();
    let result = match (&mut pending.task).await {
        Ok(result) => result,
        Err(error) => {
            ModelListResult::ProviderError(anyhow::anyhow!("model catalog task failed: {error}"))
        }
    };
    Some((filter, result))
}

/// Why some or all provider catalogs did not contribute models.
enum CatalogOutage {
    ProviderError(String),
    PartialFailure(Vec<String>),
    Timeout,
}

impl CatalogOutage {
    fn notice(&self, has_catalog_choices: bool, has_named_engines: bool) -> String {
        let source_summary = match (has_catalog_choices, has_named_engines) {
            (true, _) => "Available catalog choices are retained.",
            (false, true) => "Only configured engines are listed.",
            (false, false) => "No selectable models are available.",
        };
        match self {
            CatalogOutage::ProviderError(error) => {
                format!("Could not list models: {error}. {source_summary}")
            }
            CatalogOutage::PartialFailure(failures) => format!(
                "Some provider connections could not list models: {}. {source_summary}",
                failures.join("; ")
            ),
            CatalogOutage::Timeout => format!(
                "Could not list models: provider connections did not answer within {} s, so no \
                 catalog models were collected. {source_summary}",
                MODEL_LIST_TIMEOUT.as_secs()
            ),
        }
    }
}

/// Apply a completed model catalog request to the visible picker.
///
/// Named-engine shortcuts do not depend on catalog discovery: every shortcut
/// whose model is nonempty and permitted by its connection's allow list stays
/// selectable when the catalog is empty, filtered down to nothing, or
/// unavailable. The picker is only skipped when no shortcut and no catalog
/// model remains, with a notice that tells an outage from a lack of eligible
/// models. A text filter that matches nothing is a separate outcome shown
/// inside the open picker.
pub(super) fn apply_model_list_result(
    state: &mut AppState,
    filter: Option<String>,
    result: ModelListResult,
    engine: &Arc<dyn Engine>,
) {
    let (mut models, outage) = match result {
        ModelListResult::Models(models) => (models, None),
        ModelListResult::PartialFailure { models, failures } => {
            (models, Some(CatalogOutage::PartialFailure(failures)))
        }
        ModelListResult::ProviderError(error) => (
            Vec::new(),
            Some(CatalogOutage::ProviderError(error.to_string())),
        ),
        ModelListResult::Timeout => (Vec::new(), Some(CatalogOutage::Timeout)),
    };
    attach_model_scores(
        &mut models,
        &crate::llm::model_scores::cached_model_scores().scores,
    );
    let choices = assemble_model_choices(engine, models);
    if choices.is_empty() {
        state.slash_overlay = SlashOverlay::Hidden;
        state.push_notice(match &outage {
            Some(outage) => outage.notice(false, false),
            None => "No eligible models: no configured provider connection reported a model \
                     that its allowed_models setting permits."
                .to_string(),
        });
        return;
    }
    if let Some(outage) = &outage {
        let has_catalog_choices = choices.iter().any(|choice| choice.engine_name.is_none());
        let has_named_engines = choices.iter().any(|choice| choice.engine_name.is_some());
        state.push_notice(outage.notice(has_catalog_choices, has_named_engines));
    }

    let active_config = engine.config();
    let active_engine_name = engine.active_engine_name();
    let filter = filter.unwrap_or_default();
    let selected = matching_model_indices(&choices, &filter)
        .into_iter()
        .position(|index| {
            let choice = &choices[index];
            match choice.engine_name.as_deref() {
                Some(engine_name) => active_engine_name.as_deref() == Some(engine_name),
                None => {
                    choice.selection.provider_connection == active_config.provider_connection
                        && choice.selection.model.id == active_config.model
                }
            }
        })
        .unwrap_or(0);
    state.slash_overlay = SlashOverlay::ModelPicker {
        parameters: None,
        choices,
        filter,
        selected,
    };
}

/// Attach the user-supplied score to every catalog model it matches. A model
/// without an entry is only logged: a missing score is not an error.
pub(super) fn attach_model_scores(
    models: &mut [crate::llm::ProviderModelOption],
    scores: &crate::llm::ModelScores,
) {
    if scores.is_empty() {
        return;
    }
    for option in models {
        option.model.score = scores.lookup(&option.model.id).cloned();
        if option.model.score.is_none() {
            tracing::debug!(model = %option.model.id, "no model score entry");
        }
    }
}

/// Favorite rank of every `(connection, model id)` pair the engine reports,
/// in configured order per connection. Exact duplicates keep their first
/// position; pairs the allow list forbids are not favorites of any row.
fn favorite_ranks(engine: &Arc<dyn Engine>) -> HashMap<(String, String), usize> {
    let mut favorite_models = engine.favorite_models();
    favorite_models.sort_by(|left, right| left.0.cmp(&right.0));
    let mut ranks = HashMap::new();
    let mut next_rank_by_connection: HashMap<String, usize> = HashMap::new();
    for (provider_connection, model_ids) in favorite_models {
        for model_id in model_ids {
            if engine
                .ensure_provider_model_allowed(&provider_connection, &model_id)
                .is_err()
            {
                continue;
            }
            let identity = (provider_connection.clone(), model_id);
            if ranks.contains_key(&identity) {
                continue;
            }
            let next_rank = next_rank_by_connection
                .entry(provider_connection.clone())
                .or_default();
            ranks.insert(identity, *next_rank);
            *next_rank += 1;
        }
    }
    ranks
}

/// Build every picker row: named-engine shortcuts, then the catalog rows.
/// Display grouping (engines, favorites, remainder) is derived from each
/// row's data by the picker state, so the vector keeps catalog order.
fn assemble_model_choices(
    engine: &Arc<dyn Engine>,
    models: Vec<crate::llm::ProviderModelOption>,
) -> Vec<ModelChoice> {
    let active_config = engine.config();
    let active_reasoning_effort = engine.reasoning_effort();
    let active_runtime = engine.runtime_snapshot();
    let active_engine_name = engine.active_engine_name();
    let favorite_ranks = favorite_ranks(engine);
    let favorite_rank_of = |provider_connection: &str, model_id: &str| {
        favorite_ranks
            .get(&(provider_connection.to_string(), model_id.to_string()))
            .copied()
    };
    // Looked up so an engine shortcut can show the real context length and
    // advertised reasoning efforts of the model it names, rather than
    // reporting "unavailable" for a model the catalog does list.
    let catalog_by_identity: HashMap<(String, String), crate::llm::ModelInfo> = models
        .iter()
        .map(|option| {
            (
                (option.provider_connection.clone(), option.model.id.clone()),
                option.model.clone(),
            )
        })
        .collect();
    // Named engines (explicit `[engines.*]` tables, or their implicit
    // one-per-connection equivalent) are shortcuts to the provider/model/
    // config they name. They stay selectable independent of catalog
    // discovery as long as they name an allowed model.
    let engine_choices = engine
        .named_engine_info()
        .into_iter()
        // An implicit engine without a default model names nothing to select.
        .filter(|named_engine| !named_engine.config.model.is_empty())
        .filter(|named_engine| {
            engine
                .ensure_provider_model_allowed(
                    &named_engine.config.provider_connection,
                    &named_engine.config.model,
                )
                .is_ok()
        })
        .map(|named_engine| {
            let is_active = active_engine_name.as_deref() == Some(&named_engine.name);
            let live_runtime = named_engine.runtime.as_ref();
            let mut choice = build_named_choice(NamedChoiceSettings {
                engine_name: &named_engine.name,
                engine_config: named_engine.config.clone(),
                reasoning_effort: named_engine.reasoning_effort.clone(),
                initial_reasoning_effort: named_engine.reasoning_effort.clone(),
                context_length_override: live_runtime
                    .and_then(|runtime| runtime.context_length_override),
                max_output_tokens_override: live_runtime
                    .and_then(|runtime| runtime.max_output_tokens_override),
                fallback_model_info: named_engine.model_info.as_ref().or_else(|| {
                    active_runtime
                        .as_ref()
                        .filter(|runtime| is_active && runtime.model == named_engine.config.model)
                        .and_then(|runtime| runtime.model_info.as_ref())
                }),
                is_active,
                catalog_by_identity: &catalog_by_identity,
                favorite_rank_of: &favorite_rank_of,
                engine,
            });
            if let Some(profile) = named_engine.configured {
                let baseline = build_named_choice(NamedChoiceSettings {
                    engine_name: &named_engine.name,
                    reasoning_effort: profile.reasoning.clone(),
                    engine_config: profile,
                    initial_reasoning_effort: named_engine.reasoning_effort.clone(),
                    context_length_override: None,
                    max_output_tokens_override: None,
                    fallback_model_info: named_engine.model_info.as_ref(),
                    is_active,
                    catalog_by_identity: &catalog_by_identity,
                    favorite_rank_of: &favorite_rank_of,
                    engine,
                });
                choice.configured = Some(ConfiguredBaseline {
                    choice: Box::new(baseline),
                    modified: is_active && engine.active_engine_config_modified(),
                });
                choice.refresh_label();
            }
            choice
        });
    let model_choices = models.into_iter().map(|mut option| {
        let is_active = option.provider_connection == active_config.provider_connection
            && option.model.id == active_config.model;
        if is_active {
            option.reasoning_effort = active_reasoning_effort.clone();
        }
        let favorite_rank = favorite_rank_of(&option.provider_connection, &option.model.id);
        let mut choice = ModelChoice {
            label: model_choice_parts(&option),
            initial_reasoning_effort: option.reasoning_effort.clone(),
            reasoning_options: engine
                .selection_reasoning_options(&ModelSelection::ProviderModel(option.clone()))
                .unwrap_or_default(),
            catalog_context_length: option.model.context_length,
            selection: option,
            is_active,
            engine_name: None,
            selection_target: None,
            selection_preview_error: None,
            favorite_rank,
            configured: None,
            configuration_warnings: Vec::new(),
        };
        choice.refresh_label();
        choice
    });
    let mut choices: Vec<ModelChoice> = engine_choices.chain(model_choices).collect();
    for choice in &mut choices {
        match engine.preview_model_selection(&choice.to_model_selection()) {
            Ok(target) => choice.selection_target = Some(target),
            Err(error) => choice.selection_preview_error = Some(error.to_string()),
        }
        if let Some(baseline) = choice.configured.as_mut() {
            match engine.preview_model_selection(&baseline.choice.to_model_selection()) {
                Ok(target) => baseline.choice.selection_target = Some(target),
                Err(error) => baseline.choice.selection_preview_error = Some(error.to_string()),
            }
        }
    }
    choices
}

struct NamedChoiceSettings<'a> {
    engine_name: &'a str,
    engine_config: crate::llm::EngineConfig,
    reasoning_effort: Option<String>,
    /// Effort the engine currently runs; keeps the selection diff against it.
    initial_reasoning_effort: Option<String>,
    context_length_override: Option<usize>,
    max_output_tokens_override: Option<usize>,
    fallback_model_info: Option<&'a crate::llm::ModelInfo>,
    is_active: bool,
    catalog_by_identity: &'a HashMap<(String, String), crate::llm::ModelInfo>,
    favorite_rank_of: &'a dyn Fn(&str, &str) -> Option<usize>,
    engine: &'a Arc<dyn Engine>,
}

/// Build a named-engine picker row from one settings view: the live settings
/// or the engine's configured baseline.
fn build_named_choice(settings: NamedChoiceSettings<'_>) -> ModelChoice {
    let NamedChoiceSettings {
        engine_name,
        engine_config,
        reasoning_effort,
        initial_reasoning_effort,
        context_length_override,
        max_output_tokens_override,
        fallback_model_info,
        is_active,
        catalog_by_identity,
        favorite_rank_of,
        engine,
    } = settings;
    // Looked up so an engine shortcut can show the real context length and
    // advertised reasoning efforts of the model it names, rather than
    // reporting "unavailable" for a model the catalog does list.
    let catalog_model = catalog_by_identity
        .get(&(
            engine_config.provider_connection.clone(),
            engine_config.model.clone(),
        ))
        .or(fallback_model_info.filter(|model| model.id == engine_config.model));
    let model = crate::llm::ModelInfo {
        pricing: catalog_model.and_then(|model| model.pricing),
        score: catalog_model.and_then(|model| model.score.clone()),
        id: engine_config.model.clone(),
        context_length: engine_config
            .context_length
            .or_else(|| catalog_model.and_then(|model| model.context_length)),
        max_output_tokens: catalog_model.and_then(|model| model.max_output_tokens),
        reasoning_evidence: catalog_model
            .map(|model| model.reasoning_evidence)
            .unwrap_or_default(),
        reasoning_efforts: catalog_model.and_then(|model| model.reasoning_efforts.clone()),
        reasoning_default: catalog_model.and_then(|model| model.reasoning_default.clone()),
        input_modalities: catalog_model.and_then(|model| model.input_modalities.clone()),
    };
    let favorite_rank = favorite_rank_of(&engine_config.provider_connection, &model.id);
    let selection = crate::llm::ProviderModelOption {
        context_length_override,
        max_output_tokens_override,
        provider_connection: engine_config.provider_connection,
        model,
        reasoning_effort,
    };
    let configuration_warnings = engine_configuration_warnings(
        catalog_model,
        &selection,
        engine_config.context_length,
        engine_config.max_output_tokens,
        engine,
    );
    let mut choice = ModelChoice {
        label: engine_choice_parts(engine_name, &selection),
        initial_reasoning_effort,
        reasoning_options: engine
            .selection_reasoning_options(&ModelSelection::NamedEngine {
                engine_name: engine_name.to_string(),
                option: selection.clone(),
                reasoning_effort: crate::llm::ReasoningEffortChange::Unchanged,
            })
            .unwrap_or_default(),
        selection,
        is_active,
        engine_name: Some(engine_name.to_string()),
        catalog_context_length: catalog_model.and_then(|model| model.context_length),
        selection_target: None,
        selection_preview_error: None,
        favorite_rank,
        configured: None,
        configuration_warnings,
    };
    choice.refresh_label();
    choice
}

/// Engine settings the catalog does not advertise. A model missing from the
/// catalog makes every setting unadvertised, so it is the only warning then.
/// An effort the provider accepts as unverified is already labelled elsewhere.
pub(super) fn engine_configuration_warnings(
    catalog_model: Option<&crate::llm::ModelInfo>,
    selection: &crate::llm::ProviderModelOption,
    configured_context_length: Option<usize>,
    configured_max_output_tokens: Option<usize>,
    engine: &Arc<dyn Engine>,
) -> Vec<String> {
    let Some(catalog_model) = catalog_model else {
        return vec!["model not in catalog".to_string()];
    };
    let exceeds_catalog = |configured: Option<usize>, advertised: Option<usize>| matches!((configured, advertised), (Some(configured), Some(advertised)) if configured > advertised);
    let mut warnings = Vec::new();
    if exceeds_catalog(
        selection
            .context_length_override
            .or(configured_context_length),
        catalog_model.context_length,
    ) {
        warnings.push("context not advertised".to_string());
    }
    if exceeds_catalog(
        selection
            .max_output_tokens_override
            .or(configured_max_output_tokens),
        catalog_model.max_output_tokens,
    ) {
        warnings.push("max output not advertised".to_string());
    }
    if selection.reasoning_effort.is_some()
        && engine
            .resolve_selection_reasoning(&ModelSelection::ProviderModel(selection.clone()))
            .is_err()
    {
        let alternatives = catalog_model
            .reasoning_efforts
            .as_ref()
            .filter(|efforts| !efforts.is_empty())
            .map(|efforts| format!(" (available: {})", efforts.join(", ")))
            .unwrap_or_default();
        warnings.push(format!("reasoning not advertised{alternatives}"));
    }
    warnings
}

fn refresh_engine_display_after_selection(
    state: &mut AppState,
    engine: &Arc<dyn Engine>,
    target: &crate::llm::engine::ModelSelectionTarget,
) {
    let runtime_display = crate::llm::engine::EngineDisplayInfo::from_engine(engine.as_ref());
    let mut conversation_display = state.engine_display.clone();
    if !runtime_display.engine_name.is_empty() {
        conversation_display.engine_name = runtime_display.engine_name;
    }
    conversation_display.provider_connection = runtime_display.provider_connection;
    conversation_display.model = runtime_display.model;
    conversation_display.reasoning_effort = runtime_display.reasoning_effort;
    conversation_display.config_modified = runtime_display.config_modified;
    let conversation_engine_name = conversation_display.engine_name.clone();
    let conversation_provider_connection = conversation_display.provider_connection.clone();
    let conversation_model = conversation_display.model.clone();
    refresh_compaction_display(
        &mut conversation_display,
        target,
        &conversation_engine_name,
        &conversation_provider_connection,
        &conversation_model,
    );
    state.engine_display = conversation_display.clone();

    for subagent_display in state.subagent_engine_displays.values_mut() {
        if subagent_display.inherits_parent_runtime {
            subagent_display.engine_name = conversation_display.engine_name.clone();
            subagent_display.provider_connection = conversation_display.provider_connection.clone();
            subagent_display.model = conversation_display.model.clone();
            subagent_display.reasoning_effort = conversation_display.reasoning_effort.clone();
            subagent_display.config_modified = conversation_display.config_modified;
        }
        let subagent_engine_name = subagent_display.engine_name.clone();
        let subagent_provider_connection = subagent_display.provider_connection.clone();
        let subagent_model = subagent_display.model.clone();
        refresh_compaction_display(
            subagent_display,
            target,
            &subagent_engine_name,
            &subagent_provider_connection,
            &subagent_model,
        );
    }
}

fn refresh_compaction_display(
    display: &mut crate::llm::engine::EngineDisplayInfo,
    target: &crate::llm::engine::ModelSelectionTarget,
    conversation_engine_name: &str,
    conversation_provider_connection: &str,
    conversation_model: &str,
) {
    let config_modified = display.config_modified;
    let Some(compaction) = &mut display.compaction_engine else {
        return;
    };
    let selected_summarizer = compaction.shares_conversation
        && (target.engine_name.as_deref() == Some(compaction.engine_name.as_str())
            || (target.engine_name.is_none() && compaction.engine_name.is_empty()));
    if compaction.follows_conversation {
        compaction.engine_name = conversation_engine_name.to_string();
        compaction.provider_connection = conversation_provider_connection.to_string();
        compaction.model = conversation_model.to_string();
        compaction.context_length = target.context_length;
    } else if selected_summarizer {
        compaction.provider_connection = target.provider_connection.clone();
        compaction.model = target.model.clone();
        compaction.context_length = target.context_length;
    }
    compaction.shares_conversation = compaction.follows_conversation
        || (compaction.shares_conversation && compaction.engine_name == conversation_engine_name);
    if compaction.shares_conversation {
        compaction.config_modified = config_modified;
    }
}

pub(super) fn compaction_switch_notice(
    engine_display: &crate::llm::engine::EngineDisplayInfo,
    target: &crate::llm::engine::ModelSelectionTarget,
    selection: &ModelSelection,
) -> Option<String> {
    let compaction = engine_display.compaction_engine.as_ref()?;
    if compaction.follows_conversation {
        // Only a named-engine pick names an engine; a provider-model pick
        // names the model, since the backing engine is an implementation detail.
        return Some(match selection {
            ModelSelection::NamedEngine { engine_name, .. } if !compaction.config_modified => {
                format!("Compaction now uses selected engine '{engine_name}'.")
            }
            ModelSelection::NamedEngine { .. } => format!(
                "Compaction now uses selected engine '{}/{}'.",
                target.provider_connection, target.model
            ),
            ModelSelection::ProviderModel(_) => format!(
                "Compaction now uses selected model '{}/{}'.",
                target.provider_connection, target.model
            ),
        });
    }

    let target_is_compaction_engine = compaction.shares_conversation
        && match target.engine_name.as_deref() {
            Some(target_name) if !compaction.engine_name.is_empty() => {
                target_name == compaction.engine_name
            }
            None => compaction.engine_name.is_empty() && compaction.shares_conversation,
            _ => false,
        };
    if target_is_compaction_engine {
        let target_name = target
            .engine_name
            .as_deref()
            .filter(|name| !name.is_empty() && !compaction.config_modified);
        let target_name = match target_name {
            Some(name) => name.to_string(),
            None if compaction.config_modified => {
                format!("{}/{}", target.provider_connection, target.model)
            }
            None => target.provider_connection.clone(),
        };
        Some(format!(
            "Compaction uses '{target_name}', shared with the conversation."
        ))
    } else {
        let compaction_engine_name = if compaction.engine_name.is_empty() {
            format!("{}/{}", compaction.provider_connection, compaction.model)
        } else {
            compaction.engine_name.clone()
        };
        Some(format!("Compaction remains on '{compaction_engine_name}'."))
    }
}

/// Warnings for the active engine's live settings. A failed or slow catalog
/// lookup yields none, so an unreachable provider never produces a false warning.
async fn active_engine_warnings(engine: &Arc<dyn Engine>) -> Vec<String> {
    let Ok(Ok(models)) = tokio::time::timeout(MODEL_LIST_TIMEOUT, engine.list_models()).await
    else {
        return Vec::new();
    };
    let config = engine.config();
    let catalog_model = models.iter().find(|model| model.id == config.model);
    let option = crate::llm::ProviderModelOption {
        provider_connection: config.provider_connection.clone(),
        model: catalog_model.cloned().unwrap_or(crate::llm::ModelInfo {
            pricing: None,
            score: None,
            id: config.model.clone(),
            max_output_tokens: None,
            context_length: None,
            reasoning_evidence: crate::llm::ReasoningEvidence::Unknown,
            reasoning_efforts: None,
            reasoning_default: None,
            input_modalities: None,
        }),
        reasoning_effort: engine.reasoning_effort(),
        context_length_override: None,
        max_output_tokens_override: None,
    };
    engine_configuration_warnings(
        catalog_model,
        &option,
        config.context_length,
        config.max_output_tokens,
        engine,
    )
}

fn engine_warning_notice(subject: &str, warnings: &[String]) -> String {
    format!(
        "{subject} has settings the provider catalog does not advertise: {}.",
        warnings.join(", ")
    )
}

/// Background catalog check of the engines in use at startup; resolves to one
/// warning notice per engine with warnings.
pub(super) type StartupEngineCheck = tokio::task::JoinHandle<Vec<String>>;

/// Check the conversation engine plus the explicit utility and compaction
/// engines. Each target pairs the engine name and notice subject with its
/// engine; every role gets its own notice, but the catalog is queried once
/// per engine name.
pub(super) fn start_startup_engine_check(
    engine: &Arc<dyn Engine>,
    extra_targets: Vec<(String, String, Arc<dyn Engine>)>,
) -> Option<StartupEngineCheck> {
    let mut targets = Vec::new();
    if let Some(engine_name) = engine.active_engine_name() {
        targets.push((
            engine_name.clone(),
            format!("Engine '{engine_name}'"),
            Arc::clone(engine),
        ));
    }
    targets.extend(extra_targets);
    if targets.is_empty() {
        return None;
    }
    Some(tokio::spawn(async move {
        let mut notices = Vec::new();
        let mut warnings_by_engine: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for (engine_name, subject, engine) in targets {
            let warnings = match warnings_by_engine.get(&engine_name) {
                Some(cached) => cached.clone(),
                None => {
                    let fresh = active_engine_warnings(&engine).await;
                    warnings_by_engine.insert(engine_name, fresh.clone());
                    fresh
                }
            };
            if !warnings.is_empty() {
                notices.push(engine_warning_notice(&subject, &warnings));
            }
        }
        notices
    }))
}

/// Resolves once with the startup check's notices, then stays disabled so the
/// main `select!` loop can continue handling other events.
pub(super) async fn wait_for_startup_engine_check(
    startup_engine_check: &mut Option<StartupEngineCheck>,
) -> Vec<String> {
    let Some(check) = startup_engine_check.as_mut() else {
        return std::future::pending().await;
    };
    let result = check.await.unwrap_or_default();
    *startup_engine_check = None;
    result
}

pub(super) async fn switch_model(
    state: &mut AppState,
    selection: &ModelSelection,
    engine: &Arc<dyn Engine>,
    cmd_tx: &mpsc::Sender<AgentCommand>,
) {
    switch_model_recording(state, selection, engine, cmd_tx, None).await;
}

/// What model history compares to decide whether a switch changed anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ModelSnapshot {
    provider_connection: String,
    model: String,
    parameters: crate::store::ModelParameters,
}

impl ModelSnapshot {
    pub(super) fn of(engine: &dyn Engine) -> Self {
        let config = engine.config();
        Self {
            provider_connection: config.provider_connection,
            model: config.model,
            parameters: crate::store::ModelParameters::from_engine(engine),
        }
    }
}

/// [`switch_model`] that, given the `unchanged_from` state, records model
/// history only if the connection, model or parameters differ from it.
pub(super) async fn switch_model_recording(
    state: &mut AppState,
    selection: &ModelSelection,
    engine: &Arc<dyn Engine>,
    cmd_tx: &mpsc::Sender<AgentCommand>,
    unchanged_from: Option<ModelSnapshot>,
) {
    let preview = engine.preview_model_selection(selection);
    match engine.select_model(selection) {
        Ok(()) => {
            let config = engine.config();
            let confirmation = match selection {
                ModelSelection::NamedEngine { engine_name, .. } => format!(
                    "Switched to engine '{engine_name}' ({}/{}).",
                    config.provider_connection, config.model
                ),
                ModelSelection::ProviderModel(option) => {
                    match option.model.reasoning_efforts.as_ref() {
                        Some(_) => format!(
                            "Switched to {}/{} (reasoning: {}).",
                            config.provider_connection,
                            config.model,
                            option.reasoning_effort.as_deref().unwrap_or("default")
                        ),
                        None => format!(
                            "Switched to {}/{}.",
                            config.provider_connection, config.model
                        ),
                    }
                }
            };
            let mut confirmation_parts = vec![confirmation];
            // Queue the engine's request-time uncertainty warning now, so it
            // reads as part of the switch rather than landing below the first
            // message sent with the new model. Delivery is deduplicated.
            let request_notices = if engine.prepare_request_notices().is_ok() {
                engine.take_pending_notices()
            } else {
                Vec::new()
            };
            let has_request_notices = !request_notices.is_empty();
            confirmation_parts.extend(request_notices);
            if let Some(effort) = engine.reasoning_effort() {
                if engine.effective_reasoning_provenance()
                    == crate::llm::ReasoningEffortProvenance::Unverified
                {
                    // The engine's own warning already states it in full.
                    if !has_request_notices {
                        confirmation_parts
                            .push(format!("Reasoning effort: {effort} (unverified)."));
                    }
                } else if matches!(selection, ModelSelection::NamedEngine { .. })
                    || matches!(selection, ModelSelection::ProviderModel(option) if option.model.reasoning_efforts.is_none())
                {
                    confirmation_parts.push(format!("Reasoning effort: {effort}."));
                }
            }
            match preview {
                Ok(target) => {
                    // The notice describes the selection just applied, so it
                    // needs the post-selection modified state.
                    let mut notice_display = state.engine_display.clone();
                    if let Some(compaction) = notice_display.compaction_engine.as_mut() {
                        compaction.config_modified = engine.active_engine_config_modified();
                    }
                    if let Some(effect) =
                        compaction_switch_notice(&notice_display, &target, selection)
                    {
                        confirmation_parts.push(effect);
                    }
                    refresh_engine_display_after_selection(state, engine, &target);
                }
                Err(error) => {
                    confirmation_parts
                        .push(format!("Could not resolve compaction effect: {error}."));
                }
            }
            // TUI-only: never injected into the conversation, since a
            // mid-conversation `role:"system"` message is rejected by
            // some providers/chat templates and the switch is already
            // durably recorded below via `RecordModelChanged`.
            let snapshot = ModelSnapshot::of(engine.as_ref());
            let records_change = unchanged_from.as_ref() != Some(&snapshot);
            let confirmation = confirmation_parts.join(" ");
            // The agent applies a switch at its next request, so while a turn
            // is running the notice waits for that echo instead of landing
            // above the reply it did not affect.
            if records_change && !matches!(state.mode, crate::tui_reducer_state::TuiMode::Idle) {
                state.stage_model_notice(confirmation);
            } else {
                state.push_notice(confirmation);
            }
            if let ModelSelection::NamedEngine { engine_name, .. } = selection {
                let warnings = active_engine_warnings(engine).await;
                if !warnings.is_empty() {
                    state.push_warning_notice(engine_warning_notice(
                        &format!("Engine '{engine_name}'"),
                        &warnings,
                    ));
                }
            }
            // Read both values from the live engine because a
            // selection may have changed the active provider as well
            // as its model.
            if records_change {
                let _ = cmd_tx
                    .send(AgentCommand::RecordModelChanged {
                        provider_connection: snapshot.provider_connection,
                        model: snapshot.model,
                        parameters: snapshot.parameters,
                    })
                    .await;
            }
        }
        Err(error) => {
            state.push_notice(format!(
                "Could not switch to {}/{}: {error}",
                selection.provider_connection(),
                selection.model_id()
            ));
        }
    }
}
