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

//! Selected-profile loading for startup.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::config::FavoriteModelsWriter;
use crate::home_relative_path::display_path;
use crate::{Cli, ProfileConfig};

/// Load the selected profile together with the favorite-save capability
/// captured from the same document, or return exit-worthy error text.
///
/// An explicitly named profile (`--profile <name>`) with no config file is a
/// hard error: the user asked for that specific profile, so silently
/// substituting the in-code default would hide a real typo/misconfiguration.
/// Only the implicit default profile (no `--profile` flag at all) tolerates a
/// missing file, so Ylva still runs out of the box without ever writing one.
pub(crate) fn load_profile(
    explicit_profile_name: Option<&str>,
    environment: &HashMap<String, String>,
    workspace_root: Option<&Path>,
) -> Result<(ProfileConfig, Option<FavoriteModelsWriter>), String> {
    match explicit_profile_name {
        Some(profile_name) => {
            let profiles_root =
                crate::default_profiles_root().map_err(|error| error.to_string())?;
            ProfileConfig::load_with_favorite_writer(
                &profiles_root,
                profile_name,
                environment,
                workspace_root,
                false,
            )
            .map_err(|error| error.to_string())
        }
        None => {
            let profiles_root = match crate::default_profiles_root() {
                Ok(profiles_root) => profiles_root,
                Err(error) => {
                    tracing::warn!(%error, "no home directory; using the default profile");
                    return Ok((ProfileConfig::default(), None));
                }
            };
            ProfileConfig::load_with_favorite_writer(
                &profiles_root,
                crate::DEFAULT_PROFILE_NAME,
                environment,
                workspace_root,
                true,
            )
            .map_err(|error| error.to_string())
        }
    }
}

/// Workspace root to load the selected profile's workspace layer from.
///
/// Startup refuses to continue when the workspace ships configuration that was
/// never approved with `ylva trust`, or changed since, rather than silently
/// running with different settings than the workspace intends.
pub(crate) fn trusted_profile_workspace_root(
    explicit_profile_name: Option<&str>,
    workspace_root: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    use crate::config::workspace_trust::{workspace_trust, WorkspaceTrust};

    let Some(workspace_root) = workspace_root else {
        return Ok(None);
    };
    let profile_name = explicit_profile_name.unwrap_or(crate::DEFAULT_PROFILE_NAME);
    let reason = match crate::ylva_home()
        .ok_or_else(|| "the Ylva home cannot be resolved".to_string())
        .and_then(|ylva_home| {
            workspace_trust(&ylva_home, workspace_root, profile_name)
                .map_err(|error| error.to_string())
        }) {
        Ok(WorkspaceTrust::NoConfiguration | WorkspaceTrust::Trusted) => {
            return Ok(Some(workspace_root.to_path_buf()))
        }
        Ok(WorkspaceTrust::Untrusted) => "it was never trusted".to_string(),
        Ok(WorkspaceTrust::Changed) => "workspace configuration content or grant interpretation may have changed since it was trusted".to_string(),
        Err(error) => format!("its trust status is unavailable: {error}"),
    };
    let trust_command = if explicit_profile_name.is_some() {
        format!("ylva --profile {profile_name} trust")
    } else {
        "ylva trust".to_string()
    };
    Err(format!(
        "workspace configuration of profile '{profile_name}' in {} is not trusted: {reason}; \
         review its configuration and grants (`ylva grants` explains grant rules), \
         then run `{trust_command}` to use it",
        display_path(&workspace_root.join(crate::YLVA_DIR_NAME))
    ))
}

/// Shared grant state for this run. Persistent grants are read from the
/// selected profile's workspace `grants.toml` (already covered by the trust
/// check) unless `--no-workspace-grants` is set; temporary grants always work.
pub(crate) fn build_grant_state(
    disable_workspace_grants: bool,
    workspace_root: Option<&Path>,
    current_directory: Option<&Path>,
    explicit_profile_name: Option<&str>,
) -> Result<crate::grants::SharedGrantState, String> {
    let Some(grant_root) = workspace_root.or(current_directory) else {
        return Ok(Arc::new(crate::grants::GrantState::new(PathBuf::new())));
    };
    if disable_workspace_grants {
        return Ok(Arc::new(crate::grants::GrantState::new(
            grant_root.to_path_buf(),
        )));
    }
    let profile_name = explicit_profile_name.unwrap_or(crate::DEFAULT_PROFILE_NAME);
    let (store, grants) =
        crate::grants::GrantStore::load(grant_root, profile_name, crate::ylva_home())
            .map_err(|error| error.to_string())?;
    Ok(Arc::new(crate::grants::GrantState::with_persistent(
        grant_root.to_path_buf(),
        grants,
        Some(store),
    )))
}

/// Describe the profile file whose configuration is being materialized.
///
/// `ProfileConfig` intentionally remains independent of its on-disk source,
/// so startup adds this context when a later profile-construction step fails.
pub(super) fn selected_profile_context(
    explicit_profile_name: Option<&str>,
    workspace_root: Option<&Path>,
) -> String {
    let profile_name = explicit_profile_name.unwrap_or(crate::DEFAULT_PROFILE_NAME);
    match selected_profile_path(explicit_profile_name, workspace_root) {
        Ok(Some(path)) => format!("profile '{profile_name}' at {}", display_path(&path)),
        Ok(None) => format!("profile '{profile_name}' (built-in default)"),
        Err(error) => format!("profile '{profile_name}' (config path unavailable: {error})"),
    }
}

/// Resolve the profile config path selected by the same layering used to load
/// the active profile.
pub(super) fn selected_profile_path(
    explicit_profile_name: Option<&str>,
    workspace_root: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    let profile_name = explicit_profile_name.unwrap_or(crate::DEFAULT_PROFILE_NAME);
    let profiles_root = match crate::default_profiles_root() {
        Ok(profiles_root) => profiles_root,
        Err(error) if explicit_profile_name.is_some() => {
            return Err(error.to_string());
        }
        Err(_) => return Ok(None),
    };
    crate::profile_config_source_path(&profiles_root, profile_name, workspace_root)
        .map_err(|error| error.to_string())
}

/// Load the merged environment belonging to the selected profile.
///
/// Missing `.env` files are normal; malformed or unusable files are startup
/// errors. Process environment values take precedence over profile-file
/// values.
pub(crate) fn load_selected_profile_environment(
    explicit_profile_name: Option<&str>,
    workspace_root: Option<&Path>,
) -> Result<HashMap<String, String>, String> {
    let profile_name = explicit_profile_name.unwrap_or(crate::DEFAULT_PROFILE_NAME);
    let profile_env_path = match crate::default_profiles_root() {
        Ok(root) => Some(crate::profile_env_path(&root, profile_name)),
        Err(error) if explicit_profile_name.is_some() => {
            return Err(format!("cannot resolve profile environment: {error}"));
        }
        Err(error) => {
            tracing::warn!(%error, "no home directory; using process environment");
            None
        }
    };
    crate::load_profile_environment_at_workspace_root(
        profile_env_path.as_deref(),
        workspace_root,
        profile_name,
    )
    .map_err(|error| format!("cannot load profile environment: {error}"))
}

pub(super) fn apply_cli_profile_overrides(cli: &Cli, profile: &mut ProfileConfig) {
    if let Some(max_concurrent_subagents) = cli.max_concurrent_subagents {
        profile.apply_max_concurrent_subagents_override(max_concurrent_subagents);
    }
}

/// Select an explicit named engine for the root agent in memory only.
/// Other agent types and fixed utility/compaction configuration remain unchanged.
pub(super) fn apply_cli_engine_selection(
    profile: &mut ProfileConfig,
    engine_name: Option<&str>,
    root_agent_type: &str,
) -> Result<(), String> {
    let Some(engine_name) = engine_name else {
        return Ok(());
    };
    if engine_name.trim().is_empty() || !profile.engines.contains_key(engine_name) {
        return Err(format!("unknown engine '{engine_name}' selected by --engine; no [engines.{engine_name}] table exists in the selected profile"));
    }
    let agent = profile
        .agents
        .get_mut(root_agent_type)
        .ok_or_else(|| format!("unknown root agent type '{root_agent_type}'"))?;
    agent.engine = Some(engine_name.to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn engine_selection_changes_only_the_selected_agent_mapping() {
        let mut profile = ProfileConfig::default();
        let mut selected: crate::EngineConfig =
            toml::from_str("provider_connection = 'mock'").unwrap();
        selected.model = "new-model".to_string();
        selected.context_length = Some(32000);
        profile.engines.insert("fast".to_string(), selected.clone());
        let agent = profile.agents["default"].clone();
        profile.agents.insert("specialist".to_string(), agent);
        profile.utility_engine = Some("fixed".to_string());
        apply_cli_engine_selection(&mut profile, Some("fast"), "specialist").unwrap();
        assert_eq!(profile.engine_name_for("specialist"), "fast");
        assert_eq!(profile.engine_name_for("default"), "default");
        assert_eq!(profile.utility_engine_name(), "fixed");
        assert_eq!(profile.engines["fast"].model, selected.model);
        assert_eq!(profile.engines["fast"].context_length, Some(32000));
        assert_eq!(profile.default_engine, "default");
        assert!(apply_cli_engine_selection(&mut profile, Some("missing"), "specialist").is_err());
        assert!(apply_cli_engine_selection(&mut profile, None, "specialist").is_ok());
    }

    #[test]
    fn cli_max_concurrent_subagents_overrides_profile_and_zero_means_unlimited() {
        let mut profile = ProfileConfig {
            max_concurrent_subagents: Some(2),
            ..ProfileConfig::default()
        };
        let cli = Cli::try_parse_from(["ylva", "--max-concurrent-subagents", "7"]).unwrap();
        apply_cli_profile_overrides(&cli, &mut profile);
        assert_eq!(profile.max_concurrent_subagents_limit(), Some(7));
        let cli = Cli::try_parse_from(["ylva", "--max-concurrent-subagents", "0"]).unwrap();
        apply_cli_profile_overrides(&cli, &mut profile);
        assert_eq!(profile.max_concurrent_subagents_limit(), None);
    }
}
