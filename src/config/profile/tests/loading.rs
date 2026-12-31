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

#[test]
fn profile_and_inline_agent_tool_timeouts_expand_environment_independently() {
    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(
        temporary.path(),
        "timeouts",
        r#"
[tools.bash]
timeout_secs = "${BASH_TIMEOUT}"
[tools.web_fetch]
timeout_secs = "${FETCH_TIMEOUT}"
[tools.web_search]
timeout_secs = "${SEARCH_TIMEOUT}"
[agents.worker.tools.web_fetch]
timeout_secs = "${WORKER_FETCH_TIMEOUT}"
[agents.specialist.tools.bash]
timeout_secs = "${WORKER_BASH_TIMEOUT}"
[agents.specialist.tools.web_fetch]
timeout_secs = "${WORKER_FETCH_TIMEOUT}"
[agents.specialist.tools.web_search]
timeout_secs = "${WORKER_SEARCH_TIMEOUT}"
"#,
    );
    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "timeouts",
        &HashMap::from([
            ("BASH_TIMEOUT".into(), "900".into()),
            ("FETCH_TIMEOUT".into(), "45".into()),
            ("SEARCH_TIMEOUT".into(), "60".into()),
            ("WORKER_BASH_TIMEOUT".into(), "1200".into()),
            ("WORKER_FETCH_TIMEOUT".into(), "90".into()),
            ("WORKER_SEARCH_TIMEOUT".into(), "75".into()),
        ]),
        None,
    )
    .unwrap();
    for (tool, expected) in [("bash", 900), ("web_fetch", 45), ("web_search", 60)] {
        assert_eq!(
            profile.effective_tool_timeout_secs(None, tool),
            Some(expected)
        );
    }
    assert_eq!(
        profile.effective_tool_timeout_secs(Some("worker"), "web_fetch"),
        Some(90)
    );
    assert_eq!(
        profile.effective_tool_timeout_secs(Some("worker"), "bash"),
        Some(900)
    );
    for (tool, expected) in [("bash", 1200), ("web_fetch", 90), ("web_search", 75)] {
        assert_eq!(
            profile.effective_tool_timeout_secs(Some("specialist"), tool),
            Some(expected)
        );
    }
}

#[test]
fn agent_type_files_expand_environment_in_tool_timeouts() {
    let environment = HashMap::from([
        ("BASH_TIMEOUT".into(), "900".into()),
        ("FETCH_TIMEOUT".into(), "45".into()),
        ("SEARCH_TIMEOUT".into(), "60".into()),
    ]);
    for (filename, contents) in [
        (
            "worker.toml",
            "[tools.bash]\ntimeout_secs = \"${BASH_TIMEOUT}\"\n\
             [tools.web_fetch]\ntimeout_secs = \"${FETCH_TIMEOUT}\"\n\
             [tools.web_search]\ntimeout_secs = \"${SEARCH_TIMEOUT}\"\n",
        ),
        (
            "worker.md",
            "+++\n[tools.bash]\ntimeout_secs = \"${BASH_TIMEOUT}\"\n\
             [tools.web_fetch]\ntimeout_secs = \"${FETCH_TIMEOUT}\"\n\
             [tools.web_search]\ntimeout_secs = \"${SEARCH_TIMEOUT}\"\n\
             +++\nKeep ${BASH_TIMEOUT} literal in the persona.\n",
        ),
        (
            "worker.md",
            "---\ntools:\n  bash:\n    timeout_secs: \"${BASH_TIMEOUT}\"\n\
             \x20 web_fetch:\n    timeout_secs: \"${FETCH_TIMEOUT}\"\n\
             \x20 web_search:\n    timeout_secs: \"${SEARCH_TIMEOUT}\"\n\
             ---\nKeep ${BASH_TIMEOUT} literal in the persona.\n",
        ),
    ] {
        let temporary = tempfile::tempdir().unwrap();
        let profiles_root = temporary.path().join("profiles");
        write_profile_config(&profiles_root, "work", "");
        write_agent_type_file(temporary.path(), &format!("agents/{filename}"), contents);

        let profile = ProfileConfig::load_with_environment_at_workspace_root(
            &profiles_root,
            "work",
            &environment,
            None,
        )
        .expect(filename);
        for (tool, expected) in [("bash", 900), ("web_fetch", 45), ("web_search", 60)] {
            assert_eq!(
                profile.effective_tool_timeout_secs(Some("worker"), tool),
                Some(expected),
                "{filename}: {tool}"
            );
        }
        if filename.ends_with(".md") {
            assert_eq!(
                profile.agents["worker"].persona.as_deref(),
                Some("Keep ${BASH_TIMEOUT} literal in the persona.")
            );
        }
    }
}

#[test]
fn undefined_environment_in_an_agent_file_reports_its_path() {
    let temporary = tempfile::tempdir().unwrap();
    let profiles_root = temporary.path().join("profiles");
    write_profile_config(&profiles_root, "work", "");
    write_agent_type_file(
        temporary.path(),
        "agents/worker.toml",
        "[tools.bash]\ntimeout_secs = \"${MISSING_TIMEOUT}\"\n",
    );
    let error = ProfileConfig::load_with_environment_at_workspace_root(
        &profiles_root,
        "work",
        &HashMap::new(),
        None,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        ConfigError::MissingEnvironmentVariable { ref path, ref name }
            if path.ends_with("worker.toml") && name == "MISSING_TIMEOUT"
    ));
}

#[test]
fn inline_tool_overrides_merge_with_agent_files_per_tool_and_field() {
    let temporary = tempfile::tempdir().unwrap();
    let profiles_root = temporary.path().join("profiles");
    write_agent_type_file(
        temporary.path(),
        "agents/worker.toml",
        r#"
[tools.bash]
timeout_secs = 600
rules = [{ rule = "backgrounded", verdict = "auto_denied" }]
[tools.web_fetch]
timeout_secs = 45
[tools.read]
rules = [{ rule = "dot_path", verdict = "auto_denied" }]
"#,
    );
    write_profile_config(
        &profiles_root,
        "work",
        r#"
[tools.bash]
rules = [{ command = ["echo", "**"], verdict = "auto_approved" }]
[agents.worker.tools.bash]
timeout_secs = 900
[agents.worker.tools.web_fetch]
rules = [{ rule = "network_request", verdict = "auto_approved" }]
[agents.worker.tools.write]
rules = []
"#,
    );

    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        &profiles_root,
        "work",
        &HashMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(
        profile.effective_tool_timeout_secs(Some("worker"), "bash"),
        Some(900)
    );
    assert!(matches!(
        &profile
            .effective_tool_rules(Some("worker"), "bash")
            .unwrap()[0],
        crate::sandbox::SandboxRuleConfig::Named {
            rule: crate::sandbox::NamedSandboxRule::Backgrounded,
            ..
        }
    ));
    assert_eq!(
        profile.effective_tool_timeout_secs(Some("worker"), "web_fetch"),
        Some(45)
    );
    assert_eq!(
        profile
            .effective_tool_rules(Some("worker"), "web_fetch")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        profile
            .effective_tool_rules(Some("worker"), "read")
            .unwrap()
            .len(),
        1
    );
    assert!(profile
        .effective_tool_rules(Some("worker"), "write")
        .unwrap()
        .is_empty());
}

#[test]
fn allowed_skills_preserves_omission_empty_and_replacement_across_formats() {
    use crate::config::agent_type_file::parse_agent_type_contents;
    let mut config = parse_agent_type_contents(
        Path::new("worker.md"),
        "---\nallowed_skills: [alpha, beta]\n---\nPersona",
    )
    .unwrap()
    .config;
    assert_eq!(config.allowed_skills.as_ref().unwrap(), &["alpha", "beta"]);
    let overrides = toml::from_str::<AgentConfigOverrides>("allowed_skills = [\"gamma\"]").unwrap();
    apply_agent_config_overrides(&mut config, overrides);
    assert_eq!(config.allowed_skills.as_ref().unwrap(), &["gamma"]);
    apply_agent_config_overrides(&mut config, AgentConfigOverrides::default());
    assert_eq!(config.allowed_skills.as_ref().unwrap(), &["gamma"]);
    apply_agent_config_overrides(&mut config, toml::from_str("allowed_skills = []").unwrap());
    assert_eq!(config.allowed_skills, Some(vec![]));
    assert!(
        parse_agent_type_contents(Path::new("worker.toml"), "can_spawn = false")
            .unwrap()
            .config
            .allowed_skills
            .is_none()
    );
    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(
        temporary.path(),
        "skills",
        "[agents.default]\nallowed_skills = [\"${SKILL_NAME}\"]",
    );
    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "skills",
        &HashMap::from([("SKILL_NAME".into(), "alpha".into())]),
        None,
    )
    .unwrap();
    assert_eq!(
        profile.agents["default"].allowed_skills.as_ref().unwrap(),
        &["alpha"]
    );
}
#[test]
fn yaml_frontmatter_accepts_boolean_and_number_forms_and_rejects_duplicates() {
    use crate::config::agent_type_file::parse_agent_type_contents;
    let config = parse_agent_type_contents(
        Path::new("worker.md"),
        "---\ncan_spawn: true\ntimeout_secs: 120\n---\nPersona",
    )
    .unwrap()
    .config;
    assert!(config.can_spawn);
    assert_eq!(config.timeout_secs, Some(120));
    let config = parse_agent_type_contents(
        Path::new("worker.md"),
        "---\ncan_spawn: \"false\"\ntimeout_secs: \"120\"\n---\nPersona",
    )
    .unwrap()
    .config;
    assert!(!config.can_spawn);
    let duplicate = parse_agent_type_contents(
        Path::new("worker.md"),
        "---\nunknown_key: 1\nunknown_key: 2\n---\nPersona",
    );
    assert!(duplicate.is_err());
    let malformed =
        parse_agent_type_contents(Path::new("worker.md"), "---\ncan_spawn: [\n---\nPersona")
            .unwrap_err()
            .to_string();
    assert!(
        malformed.contains("worker.md") && malformed.contains("line"),
        "{malformed}"
    );
}

#[test]
fn a_toml_fixture_loads_into_the_expected_profile() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "work",
        r#"
default_engine = "fast"
default_model = "gemma4:e4b-mlx"
theme = "light"
input_history_limit = 25

[compaction]
engine = "cheap"
timeout_sec = 180

[engines.fast]
provider_connection = "ollama"
api_base_url = "http://localhost:11434"
temperature = 0.2

[engines.cheap]
provider_connection = "openrouter"
model = "some/cheap-model"
api_base_url = "https://openrouter.ai"
context_length = 32000

[engines.thinking]
provider_connection = "openrouter"
model = "some/thinking-model"
api_base_url = "https://openrouter.ai"
context_length = "265K"
reasoning = "xhigh"

[agents.default]
engine = "fast"
description = "General-purpose agent for ordinary tasks."
allowed_tools = ["read", "glob"]
can_spawn = true

[agents.explorer]
timeout_secs = 120
persona = "You explore code."
"#,
    );

    let profile = ProfileConfig::load(temp.path(), "work").expect("the fixture loads");

    assert_eq!(profile.default_engine, "fast");
    assert_eq!(profile.compaction_engine_name(), "cheap");
    assert_eq!(profile.compaction.timeout_sec, 180);
    assert_eq!(profile.theme, ThemeName::Light);
    assert_eq!(profile.input_history_limit, 25);

    let fast = profile.engines.get("fast").expect("the fast engine");
    assert_eq!(fast.provider_connection, "ollama");
    assert_eq!(
        fast.model, "gemma4:e4b-mlx",
        "an engine naming no model inherits default_model"
    );
    assert_eq!(fast.temperature, Some(0.2));
    assert_eq!(
        fast.context_length, None,
        "an unset context_length in TOML stays None; it is resolved lazily \
             against the provider catalog and only then the built-in default"
    );

    let cheap = profile.engines.get("cheap").expect("the cheap engine");
    assert_eq!(cheap.model, "some/cheap-model", "an explicit model wins");
    assert_eq!(cheap.context_length, Some(32_000));

    let thinking = profile
        .engines
        .get("thinking")
        .expect("the thinking engine");
    assert_eq!(
        thinking.context_length,
        Some(265_000),
        "a 'K'-suffixed context_length expands using decimal token units"
    );
    assert_eq!(
        thinking.reasoning.as_deref(),
        Some("xhigh"),
        "an explicit reasoning field seeds the engine's initial reasoning effort"
    );

    let default_agent = profile.agents.get("default").expect("the default agent");
    assert_eq!(default_agent.engine.as_deref(), Some("fast"));
    assert_eq!(
        default_agent.description.as_deref(),
        Some("General-purpose agent for ordinary tasks.")
    );
    assert!(default_agent.can_spawn);
    let explorer = profile.agents.get("explorer").expect("the explorer agent");
    assert_eq!(explorer.timeout_secs, Some(120));
    assert!(
        !explorer.can_spawn,
        "can_spawn defaults to false when the table omits it"
    );
}

#[test]
fn named_provider_connections_and_environment_interpolation_load() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "multiple",
        r#"
default_engine = "ollama/local"

[provider_connections.ollama-local]
provider = "ollama"
api_base_url = "${OLLAMA_LOCAL_URL}"

[provider_connections.ollama-cloud]
provider = "ollama"
api_base_url = "https://ollama.com"
api_key = "${OLLAMA_CLOUD_API_KEY}"

[engines."ollama/local"]
provider_connection = "ollama-local"
model = "local-model"

[engines."ollama/cloud"]
provider_connection = "ollama-cloud"
model = "cloud-model"
"#,
    );
    let environment = HashMap::from([
        (
            "OLLAMA_LOCAL_URL".to_string(),
            "http://localhost:11434".to_string(),
        ),
        (
            "OLLAMA_CLOUD_API_KEY".to_string(),
            "cloud-secret".to_string(),
        ),
    ]);

    let profile = ProfileConfig::load_with_environment(temp.path(), "multiple", &environment)
        .expect("the multiple-provider profile loads");

    assert_eq!(profile.provider_connections.len(), 2);
    assert_eq!(
        profile.provider_connections["ollama-local"].provider,
        crate::config::ProviderKind::Ollama
    );
    assert_eq!(
        profile.provider_connections["ollama-local"]
            .api_base_url
            .as_deref(),
        Some("http://localhost:11434")
    );
    assert_eq!(
        profile.provider_connections["ollama-cloud"]
            .api_key
            .as_deref(),
        Some("cloud-secret")
    );
    assert_eq!(
        profile.engines["ollama/local"].provider_connection,
        "ollama-local"
    );
}

#[test]
fn copilot_connection_loads_without_base_url_and_interpolates_token() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "copilot",
        r#"
default_engine = "gpt"

[provider_connections.copilot]
provider = "copilot"
api_key = "${COPILOT_GITHUB_TOKEN}"

[engines.gpt]
provider_connection = "copilot"
model = "gpt-4o"
"#,
    );
    let environment = HashMap::from([("COPILOT_GITHUB_TOKEN".to_string(), "ghu_x".to_string())]);

    let profile = ProfileConfig::load_with_environment(temp.path(), "copilot", &environment)
        .expect("the copilot profile loads");

    let connection = &profile.provider_connections["copilot"];
    assert_eq!(connection.provider, crate::config::ProviderKind::Copilot);
    assert_eq!(connection.api_base_url, None);
    assert_eq!(connection.api_key.as_deref(), Some("ghu_x"));
}

#[test]
fn numeric_and_boolean_environment_interpolation_loads() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "typed-values",
        r#"
input_history_limit = "${INPUT_HISTORY_LIMIT}"

[engines.local]
provider_connection = "ollama"
temperature = "${TEMPERATURE}"
context_length = "${CONTEXT_LENGTH}"

[agents.worker]
timeout_secs = "${TIMEOUT_SECONDS}"
can_spawn = "${CAN_SPAWN}"
"#,
    );
    let environment = HashMap::from([
        ("TEMPERATURE".to_string(), "0.2".to_string()),
        ("CONTEXT_LENGTH".to_string(), "1.2M".to_string()),
        ("INPUT_HISTORY_LIMIT".to_string(), "17".to_string()),
        ("TIMEOUT_SECONDS".to_string(), "120".to_string()),
        ("CAN_SPAWN".to_string(), "true".to_string()),
    ]);

    let profile = ProfileConfig::load_with_environment(temp.path(), "typed-values", &environment)
        .expect("the typed-value profile loads");

    assert_eq!(profile.engines["local"].temperature, Some(0.2));
    assert_eq!(profile.engines["local"].context_length, Some(1_200_000));
    assert_eq!(profile.input_history_limit, 17);
    assert_eq!(profile.agents["worker"].timeout_secs, Some(120));
    assert!(profile.agents["worker"].can_spawn);
}

#[test]
fn missing_environment_interpolation_is_a_profile_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "missing-variable",
        r#"
[provider_connections.cloud]
provider = "ollama"
api_base_url = "https://ollama.com"
api_key = "${MISSING_API_KEY}"
"#,
    );

    let error =
        ProfileConfig::load_with_environment(temp.path(), "missing-variable", &HashMap::new())
            .expect_err("missing variables must fail profile loading");

    assert!(error.to_string().contains("MISSING_API_KEY"), "{error}");
}

#[test]
fn a_missing_config_file_falls_back_to_the_default_profile_only_via_load_or_default() {
    let temp = tempfile::tempdir().expect("tempdir");
    let profile = ProfileConfig::load_or_default(temp.path(), "never-written")
        .expect("a missing file is not an error for the implicit default profile");
    assert_eq!(profile.default_engine, DEFAULT_PROFILE_NAME);
    assert!(profile.engines.is_empty());
    assert_eq!(profile.theme, ThemeName::Dark);
    assert!(
        profile
            .agents
            .get(DEFAULT_PROFILE_NAME)
            .expect("a default agent type")
            .can_spawn
    );
}

#[test]
fn the_code_default_profile_is_the_implicit_floor() {
    let temp = tempfile::tempdir().expect("tempdir");
    let profiles_root = temp.path().join(PROFILES_DIRECTORY_NAME);
    let profile = ProfileConfig::load_or_default_with_environment_at_workspace_root(
        &profiles_root,
        DEFAULT_PROFILE_NAME,
        &HashMap::new(),
        None,
    )
    .expect("the code default profile is used");

    assert_eq!(profile.default_engine, DEFAULT_PROFILE_NAME);
    assert!(profile.engines.is_empty());
    assert_eq!(profile.theme, ThemeName::Dark);
    assert_eq!(profile.input_history_limit, 50);
}

#[test]
fn project_profile_replaces_the_home_profile_for_the_same_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home_profiles_root = temp.path().join("home").join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    write_profile_config(
        &home_profiles_root,
        DEFAULT_PROFILE_NAME,
        "theme = \"light\"\n",
    );
    let project_config = workspace_root
        .join(".ylva")
        .join(PROFILES_DIRECTORY_NAME)
        .join(DEFAULT_PROFILE_NAME)
        .join(PROFILE_CONFIG_FILE_NAME);
    std::fs::create_dir_all(project_config.parent().expect("project config parent"))
        .expect("mkdir");
    std::fs::write(&project_config, "theme = \"dark\"\n").expect("write project config");

    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        &home_profiles_root,
        DEFAULT_PROFILE_NAME,
        &HashMap::new(),
        Some(&workspace_root),
    )
    .expect("the project profile loads");

    assert_eq!(profile.theme, ThemeName::Dark);
}

#[test]
fn global_agent_type_file_is_loaded_for_a_profile() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("home");
    let profiles_root = home.join(PROFILES_DIRECTORY_NAME);
    write_profile_config(&profiles_root, "work", "theme = \"dark\"\n");
    write_agent_type_file(
        &home,
        "agents/research.md",
        "+++\ncan_spawn = false\n+++\nInvestigate evidence.\n",
    );

    let profile = ProfileConfig::load(&profiles_root, "work").expect("profile loads");
    let research = profile.agents.get("research").expect("global agent type");
    assert!(!research.can_spawn);
    assert_eq!(research.persona.as_deref(), Some("Investigate evidence."));
}

#[test]
fn malformed_markdown_agent_type_file_is_a_named_load_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("home");
    let profiles_root = home.join(PROFILES_DIRECTORY_NAME);
    write_profile_config(&profiles_root, "work", "theme = \"dark\"\n");
    write_agent_type_file(
        &home,
        "agents/research.md",
        "This file is missing frontmatter.\n",
    );

    let error =
        ProfileConfig::load(&profiles_root, "work").expect_err("malformed agent file fails");
    let message = error.to_string();
    assert!(message.contains("malformed agent-type file"), "{message}");
    assert!(message.contains("research.md"), "{message}");
}

#[test]
fn profile_agent_type_file_shadows_global_only_for_that_profile() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("home");
    let profiles_root = home.join(PROFILES_DIRECTORY_NAME);
    write_profile_config(&profiles_root, "work", "theme = \"dark\"\n");
    write_profile_config(&profiles_root, "other", "theme = \"dark\"\n");
    write_agent_type_file(
        &home,
        "agents/research.toml",
        "persona = \"global\"\ncan_spawn = true\n",
    );
    write_agent_type_file(
        &home,
        "profiles/work/agents/research.toml",
        "persona = \"profile\"\ncan_spawn = false\n",
    );

    let work = ProfileConfig::load(&profiles_root, "work").expect("work profile loads");
    let other = ProfileConfig::load(&profiles_root, "other").expect("other profile loads");
    assert_eq!(work.agents["research"].persona.as_deref(), Some("profile"));
    assert!(!work.agents["research"].can_spawn);
    assert_eq!(other.agents["research"].persona.as_deref(), Some("global"));
    assert!(other.agents["research"].can_spawn);
}

#[test]
fn project_agent_type_file_shadows_profile_and_global_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("home");
    let profiles_root = home.join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    write_profile_config(&profiles_root, DEFAULT_PROFILE_NAME, "theme = \"dark\"\n");
    let project_config = workspace_root
        .join(YLVA_DIR_NAME)
        .join(PROFILES_DIRECTORY_NAME)
        .join(DEFAULT_PROFILE_NAME)
        .join(PROFILE_CONFIG_FILE_NAME);
    std::fs::create_dir_all(project_config.parent().expect("project config parent"))
        .expect("mkdir");
    std::fs::write(&project_config, "theme = \"dark\"\n").expect("write project config");
    write_agent_type_file(&home, "agents/research.toml", "persona = \"global\"\n");
    write_agent_type_file(
        &home,
        "profiles/default/agents/research.toml",
        "persona = \"profile\"\n",
    );
    write_agent_type_file(
        &workspace_root,
        ".ylva/agents/research.toml",
        "persona = \"project\"\n",
    );

    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        &profiles_root,
        DEFAULT_PROFILE_NAME,
        &HashMap::new(),
        Some(&workspace_root),
    )
    .expect("project profile loads");
    assert_eq!(
        profile.agents["research"].persona.as_deref(),
        Some("project")
    );
}

#[test]
fn project_environment_is_used_for_project_profile_interpolation() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("home");
    let profiles_root = home.join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    write_profile_config(&profiles_root, DEFAULT_PROFILE_NAME, "theme = \"light\"\n");

    let project_config = workspace_root
        .join(YLVA_DIR_NAME)
        .join(PROFILES_DIRECTORY_NAME)
        .join(DEFAULT_PROFILE_NAME)
        .join(PROFILE_CONFIG_FILE_NAME);
    std::fs::create_dir_all(project_config.parent().expect("project config parent"))
        .expect("mkdir");
    std::fs::write(
        &project_config,
        r#"
[provider_connections.project]
provider = "ollama"
api_base_url = "${YLVA_PHASE10_2_PROJECT_URL}"
"#,
    )
    .expect("write project config");

    let project_environment = workspace_root
        .join(YLVA_DIR_NAME)
        .join(PROFILES_DIRECTORY_NAME)
        .join(DEFAULT_PROFILE_NAME)
        .join(PROFILE_ENV_FILE_NAME);
    std::fs::create_dir_all(project_environment.parent().expect("project env parent"))
        .expect("mkdir");
    std::fs::write(
        &project_environment,
        "YLVA_PHASE10_2_PROJECT_URL=http://project.example\n",
    )
    .expect("write project environment");

    let environment = load_profile_environment_at_workspace_root(
        Some(&profile_env_path(&profiles_root, DEFAULT_PROFILE_NAME)),
        Some(&workspace_root),
        DEFAULT_PROFILE_NAME,
    )
    .expect("load project environment");
    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        &profiles_root,
        DEFAULT_PROFILE_NAME,
        &environment,
        Some(&workspace_root),
    )
    .expect("project profile loads");

    assert_eq!(
        profile.provider_connections["project"]
            .api_base_url
            .as_deref(),
        Some("http://project.example")
    );
}

#[test]
fn inline_agent_fields_override_a_file_definition() {
    let temp = tempfile::tempdir().expect("tempdir");
    let profiles_root = temp.path().join("home").join(PROFILES_DIRECTORY_NAME);
    write_profile_config(
        &profiles_root,
        "work",
        r#"
[agents.research]
persona = "Be concise."
timeout_secs = 30

[agents.research.compaction]
engine = "summary"
timeout_sec = 240
"#,
    );
    write_agent_type_file(
        &temp.path().join("home"),
        "agents/research.md",
        "+++\ncan_spawn = true\n+++\nInvestigate evidence.\n",
    );

    let profile = ProfileConfig::load(&profiles_root, "work").expect("profile loads");
    let research = profile.agents.get("research").expect("research agent type");
    assert_eq!(
        research.persona.as_deref(),
        Some("Be concise."),
        "the inline persona replaces the file-sourced persona"
    );
    assert_eq!(research.timeout_secs, Some(30));
    assert_eq!(
        research
            .compaction
            .as_ref()
            .and_then(|settings| settings.engine.as_deref()),
        Some("summary")
    );
    assert_eq!(
        research
            .compaction
            .as_ref()
            .and_then(|settings| settings.timeout_sec),
        Some(240)
    );
    assert!(research.can_spawn);
}

#[test]
fn same_scope_project_agent_file_and_inline_table_are_rejected() {
    let temp = tempfile::tempdir().expect("tempdir");
    let profiles_root = temp.path().join("home").join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    let project_config = workspace_root
        .join(YLVA_DIR_NAME)
        .join(PROFILES_DIRECTORY_NAME)
        .join(DEFAULT_PROFILE_NAME)
        .join(PROFILE_CONFIG_FILE_NAME);
    std::fs::create_dir_all(project_config.parent().expect("project config parent"))
        .expect("mkdir");
    std::fs::write(&project_config, "[agents.research]\npersona = \"inline\"\n")
        .expect("write project config");
    write_agent_type_file(
        &workspace_root,
        ".ylva/agents/research.md",
        "+++\n+++\nfile body\n",
    );

    let error = ProfileConfig::load_with_environment_at_workspace_root(
        &profiles_root,
        DEFAULT_PROFILE_NAME,
        &HashMap::new(),
        Some(&workspace_root),
    )
    .expect_err("same-scope project definitions must conflict");
    let message = error.to_string();
    assert!(message.contains("research"), "{message}");
    assert!(message.contains("project"), "{message}");
    assert!(message.contains("config.toml"), "{message}");
    assert!(message.contains("research.md"), "{message}");
}

#[test]
fn same_scope_profile_agent_file_and_inline_table_are_rejected() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("home");
    let profiles_root = home.join(PROFILES_DIRECTORY_NAME);
    write_profile_config(
        &profiles_root,
        "work",
        "[agents.research]\npersona = \"inline\"\n",
    );
    write_agent_type_file(
        &home,
        "profiles/work/agents/research.md",
        "+++\n+++\nfile body\n",
    );

    let error = ProfileConfig::load(&profiles_root, "work")
        .expect_err("same-scope profile definitions must conflict");
    let message = error.to_string();
    assert!(message.contains("research"), "{message}");
    assert!(message.contains("profile"), "{message}");
    assert!(message.contains("config.toml"), "{message}");
    assert!(message.contains("research.md"), "{message}");
}

#[test]
fn inline_profile_override_of_a_global_agent_type_is_allowed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("home");
    let profiles_root = home.join(PROFILES_DIRECTORY_NAME);
    write_profile_config(
        &profiles_root,
        "work",
        "[agents.research]\npersona = \"Use concise findings.\"\n",
    );
    write_agent_type_file(&home, "agents/research.md", "+++\n+++\nglobal body\n");

    let profile = ProfileConfig::load(&profiles_root, "work")
        .expect("cross-scope inline adaptation is valid");
    assert_eq!(
        profile.agents["research"].persona.as_deref(),
        Some("Use concise findings."),
        "the inline persona replaces the file-sourced persona"
    );
}

#[test]
fn missing_config_fallback_still_loads_project_agent_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let profiles_root = temp.path().join("home").join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    write_agent_type_file(
        &workspace_root,
        ".ylva/agents/research.toml",
        "persona = \"project body\"\n",
    );

    let profile = ProfileConfig::load_or_default_with_environment_at_workspace_root(
        &profiles_root,
        DEFAULT_PROFILE_NAME,
        &HashMap::new(),
        Some(&workspace_root),
    )
    .expect("missing default config falls back");
    assert_eq!(
        profile.agents["research"].persona.as_deref(),
        Some("project body")
    );
    assert!(
        profile.agents[DEFAULT_PROFILE_NAME].can_spawn,
        "the code-owned default remains available"
    );
}

#[test]
fn profile_config_source_path_matches_profile_layer_precedence() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home_profiles_root = temp.path().join("home").join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    write_profile_config(
        &home_profiles_root,
        DEFAULT_PROFILE_NAME,
        "theme = \"light\"\n",
    );
    let workspace_config = workspace_root
        .join(YLVA_DIR_NAME)
        .join(PROFILES_DIRECTORY_NAME)
        .join(DEFAULT_PROFILE_NAME)
        .join(PROFILE_CONFIG_FILE_NAME);
    std::fs::create_dir_all(workspace_config.parent().expect("workspace config parent"))
        .expect("mkdir");
    std::fs::write(&workspace_config, "theme = \"dark\"\n").expect("write workspace config");

    assert_eq!(
        profile_config_source_path(
            &home_profiles_root,
            DEFAULT_PROFILE_NAME,
            Some(&workspace_root)
        )
        .expect("resolve workspace profile path"),
        Some(workspace_config.clone())
    );

    std::fs::remove_file(&workspace_config).expect("remove workspace config");
    assert_eq!(
        profile_config_source_path(
            &home_profiles_root,
            DEFAULT_PROFILE_NAME,
            Some(&workspace_root)
        )
        .expect("resolve home profile path"),
        Some(
            home_profiles_root
                .join(DEFAULT_PROFILE_NAME)
                .join(PROFILE_CONFIG_FILE_NAME)
        )
    );
}

#[test]
fn an_explicitly_named_missing_profile_is_a_hard_error_via_load() {
    let temp = tempfile::tempdir().expect("tempdir");
    let error = ProfileConfig::load(temp.path(), "never-written").expect_err(
        "an explicitly requested profile that does not exist must not silently fall back",
    );
    assert!(
        matches!(&error, ConfigError::ProfileNotFound { profile_name, .. } if profile_name == "never-written"),
        "{error:?}"
    );
    let message = error.to_string();
    assert!(message.contains("never-written"), "{message}");
    assert!(message.contains("not found"), "{message}");
}

#[test]
fn a_malformed_config_file_is_a_clear_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(temp.path(), "broken", "default_engine = [not toml");
    let error = ProfileConfig::load(temp.path(), "broken")
        .expect_err("malformed TOML must not be silently ignored");
    let message = error.to_string();
    assert!(message.contains("malformed profile config"), "{message}");
    assert!(message.contains("config.toml"), "{message}");
}

#[test]
fn a_config_file_without_agents_still_gets_the_default_agent_type() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(temp.path(), "bare", "theme = \"dark\"\n");
    let profile = ProfileConfig::load(temp.path(), "bare").expect("the fixture loads");
    assert!(profile.agents.contains_key(DEFAULT_PROFILE_NAME));
}

#[test]
fn a_config_file_with_specialized_agents_still_gets_a_spawn_capable_default_agent() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "specialized",
        r#"
[agents.local-discovery]
engine = "ollama/local"
"#,
    );

    let profile = ProfileConfig::load(temp.path(), "specialized").expect("the fixture loads");
    let default_agent = profile
        .agents
        .get(DEFAULT_PROFILE_NAME)
        .expect("the implicit default agent type");
    assert!(default_agent.can_spawn);
    assert_eq!(
        profile
            .agents
            .get("local-discovery")
            .and_then(|agent| agent.engine.as_deref()),
        Some("ollama/local")
    );
}

#[test]
fn an_explicit_default_agent_config_is_not_replaced_by_implicit_defaults() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "custom-default",
        r#"
[agents.default]
can_spawn = false

[agents.local-discovery]
engine = "ollama/local"
"#,
    );

    let profile = ProfileConfig::load(temp.path(), "custom-default").expect("the fixture loads");
    assert!(
        !profile
            .agents
            .get(DEFAULT_PROFILE_NAME)
            .expect("the configured default agent type")
            .can_spawn
    );
}

#[test]
fn profile_config_field_access() {
    let profile = ProfileConfig {
        default_engine: "default".to_string(),
        compaction: CompactionConfig::default(),
        agents: HashMap::from([(
            "main".to_string(),
            AgentConfig {
                engine: Some("fast".to_string()),
                compaction: None,
                description: None,
                allowed_tools: Some(vec!["bash".to_string()]),
                allowed_skills: None,
                timeout_secs: Some(120),
                max_tool_iterations: None,
                persona: Some("You are a helpful assistant.".to_string()),
                can_spawn: false,
                tools: HashMap::new(),
            },
        )]),
        ..ProfileConfig::default()
    };

    assert_eq!(profile.default_engine, "default");
    assert!(profile.compaction.engine.is_none());

    let agent_config = profile.agents.get("main").unwrap();
    assert_eq!(agent_config.engine.as_deref(), Some("fast"));
    assert_eq!(
        agent_config.allowed_tools.as_deref(),
        Some(["bash".to_string()].as_slice())
    );
    assert_eq!(agent_config.timeout_secs, Some(120));
    assert_eq!(
        agent_config.persona.as_deref(),
        Some("You are a helpful assistant.")
    );
    assert!(!agent_config.can_spawn);
}

#[test]
fn agent_config_defaults_to_no_engine_override() {
    let agent_config = AgentConfig {
        engine: None,
        compaction: None,
        description: None,
        allowed_tools: None,
        allowed_skills: None,
        timeout_secs: None,
        max_tool_iterations: None,
        persona: None,
        can_spawn: true,
        tools: HashMap::new(),
    };

    assert!(agent_config.engine.is_none());
    assert!(agent_config.allowed_tools.is_none());
    assert!(agent_config.timeout_secs.is_none());
    assert!(agent_config.persona.is_none());
    assert!(agent_config.can_spawn);
}

fn load_max_concurrent_subagents(setting_toml: &str) -> Result<Option<usize>, ConfigError> {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(temp.path(), "concurrency", setting_toml);
    ProfileConfig::load(temp.path(), "concurrency")
        .map(|profile| profile.max_concurrent_subagents_limit())
}

#[test]
fn max_concurrent_subagents_defaults_to_four() {
    assert_eq!(
        ProfileConfig::default().max_concurrent_subagents_limit(),
        Some(4)
    );
    assert_eq!(
        load_max_concurrent_subagents("theme = \"dark\"\n").expect("the fixture loads"),
        Some(4)
    );
}

#[test]
fn max_concurrent_subagents_accepts_an_explicit_positive_integer() {
    assert_eq!(
        load_max_concurrent_subagents("max_concurrent_subagents = 7\n").expect("loads"),
        Some(7)
    );
}

#[test]
fn max_concurrent_subagents_accepts_the_string_form() {
    assert_eq!(
        load_max_concurrent_subagents("max_concurrent_subagents = \" 3 \"\n").expect("loads"),
        Some(3)
    );
}

#[test]
fn max_concurrent_subagents_zero_and_negative_mean_unlimited() {
    assert_eq!(
        load_max_concurrent_subagents("max_concurrent_subagents = 0\n").expect("loads"),
        None
    );
    assert_eq!(
        load_max_concurrent_subagents("max_concurrent_subagents = -2\n").expect("loads"),
        None
    );
    assert_eq!(
        load_max_concurrent_subagents("max_concurrent_subagents = \"0\"\n").expect("loads"),
        None
    );
}

#[test]
fn max_concurrent_subagents_rejects_a_non_integer_string() {
    let error = load_max_concurrent_subagents("max_concurrent_subagents = \"many\"\n")
        .expect_err("a non-integer string must be rejected");
    assert!(
        error.to_string().contains("max_concurrent_subagents"),
        "{error}"
    );
}

fn load_profile_with(setting_toml: &str) -> Result<ProfileConfig, ConfigError> {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(temp.path(), "messaging", setting_toml);
    ProfileConfig::load(temp.path(), "messaging")
}

#[test]
fn inter_agent_messaging_settings_default_to_300_seconds_and_16384_bytes() {
    let defaults = ProfileConfig::default();
    assert_eq!(defaults.max_subagent_reply_wait_seconds, 300);
    assert_eq!(defaults.max_agent_message_bytes, 16384);
    let loaded = load_profile_with("theme = \"dark\"\n").expect("the fixture loads");
    assert_eq!(loaded.max_subagent_reply_wait_seconds, 300);
    assert_eq!(loaded.max_agent_message_bytes, 16384);
}

#[test]
fn inter_agent_messaging_settings_accept_explicit_positive_values() {
    let loaded = load_profile_with(
        "max_subagent_reply_wait_seconds = 45\nmax_agent_message_bytes = \"2048\"\n",
    )
    .expect("loads");
    assert_eq!(loaded.max_subagent_reply_wait_seconds, 45);
    assert_eq!(loaded.max_agent_message_bytes, 2048);
}

#[test]
fn inter_agent_messaging_settings_reject_zero_and_negative_values_naming_the_key() {
    for key in ["max_subagent_reply_wait_seconds", "max_agent_message_bytes"] {
        for value in ["0", "-3"] {
            let error = load_profile_with(&format!("{key} = {value}\n"))
                .expect_err("a non-positive value must be rejected");
            assert!(error.to_string().contains(key), "{error}");
        }
    }
}

#[test]
fn board_wait_settings_default_to_600_and_3600_seconds() {
    let defaults = ProfileConfig::default();
    assert_eq!(defaults.default_board_wait_seconds, 600);
    assert_eq!(defaults.max_board_wait_seconds, 3600);
    let loaded = load_profile_with("theme = \"dark\"\n").expect("the fixture loads");
    assert_eq!(loaded.default_board_wait_seconds, 600);
    assert_eq!(loaded.max_board_wait_seconds, 3600);
}

#[test]
fn board_wait_settings_accept_explicit_positive_values() {
    let loaded =
        load_profile_with("default_board_wait_seconds = 30\nmax_board_wait_seconds = \"90\"\n")
            .expect("loads");
    assert_eq!(loaded.default_board_wait_seconds, 30);
    assert_eq!(loaded.max_board_wait_seconds, 90);
}

#[test]
fn board_wait_settings_reject_zero_and_negative_values_naming_the_key() {
    for key in ["default_board_wait_seconds", "max_board_wait_seconds"] {
        for value in ["0", "-3"] {
            let error = load_profile_with(&format!("{key} = {value}\n"))
                .expect_err("a non-positive value must be rejected");
            assert!(error.to_string().contains(key), "{error}");
        }
    }
}

#[test]
fn board_wait_default_above_maximum_is_rejected_naming_both_keys() {
    let error =
        load_profile_with("default_board_wait_seconds = 100\nmax_board_wait_seconds = 50\n")
            .expect_err("a default above the maximum must be rejected");
    let message = error.to_string();
    assert!(message.contains("default_board_wait_seconds"), "{message}");
    assert!(message.contains("max_board_wait_seconds"), "{message}");
}

#[test]
fn board_wait_default_above_default_maximum_is_rejected() {
    load_profile_with("default_board_wait_seconds = 4000\n")
        .expect_err("the default must not exceed the default maximum");
}

// ── provider-connection favorites and allowed models ─────────────────────

fn load_with_environment(
    root: &Path,
    name: &str,
    environment: &HashMap<String, String>,
) -> Result<ProfileConfig, ConfigError> {
    ProfileConfig::load_with_environment_at_workspace_root(root, name, environment, None)
}

#[test]
fn provider_connection_accepts_edenai_and_rejects_unknown_kinds() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "eden",
        r#"
[provider_connections.gateway]
provider = "edenai"
api_base_url = "https://api.edenai.run"
"#,
    );
    let profile = load_with_environment(temp.path(), "eden", &HashMap::new()).expect("loads");
    assert_eq!(
        profile.provider_connections["gateway"].provider,
        crate::config::ProviderKind::Edenai
    );

    write_profile_config(
        temp.path(),
        "unknown",
        "[provider_connections.gateway]\nprovider = \"nonexistent\"\n",
    );
    assert!(load_with_environment(temp.path(), "unknown", &HashMap::new()).is_err());
}

#[test]
fn provider_connection_favorites_and_allowed_models_load_in_order() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "prefs",
        r#"
[provider_connections.openrouter]
provider = "openrouter"
api_base_url = "https://openrouter.ai"
favorite_models = ["openai/gpt-6-luna", "Anthropic/Claude-Haiku", "openai/gpt-6-luna"]
allowed_models = ["anthropic/*haiku*", "openai/gpt-6*"]
"#,
    );

    let profile = load_with_environment(temp.path(), "prefs", &HashMap::new()).expect("loads");
    let connection = &profile.provider_connections["openrouter"];

    assert_eq!(
        connection.favorite_models,
        vec![
            "openai/gpt-6-luna",
            "Anthropic/Claude-Haiku",
            "openai/gpt-6-luna"
        ],
        "favorites keep exact spelling, order, and duplicates"
    );
    let policy = connection.model_policy().expect("policy compiles");
    assert!(policy.allows("anthropic/claude-HAIKU-5"));
    assert!(policy.allows("OPENAI/gpt-6-luna"));
    assert!(!policy.allows("openai/gpt-5"));
}

#[test]
fn omitted_preferences_mean_no_favorites_and_unrestricted_models() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "old",
        "[provider_connections.local]\nprovider = \"ollama\"\napi_base_url = \"http://localhost:11434\"\n",
    );

    let profile = load_with_environment(temp.path(), "old", &HashMap::new()).expect("loads");
    let connection = &profile.provider_connections["local"];

    assert!(connection.favorite_models.is_empty());
    assert_eq!(connection.allowed_models, None);
    assert!(connection
        .model_policy()
        .expect("policy")
        .allows("anything/at-all"));
}

#[test]
fn explicit_empty_allowed_models_is_a_configuration_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "empty",
        "[provider_connections.local]\nprovider = \"ollama\"\nallowed_models = []\n",
    );

    let error = load_with_environment(temp.path(), "empty", &HashMap::new())
        .expect_err("an explicit empty allow list is rejected");

    assert!(error.to_string().contains("allowed_models"), "{error}");
}

#[test]
fn malformed_allowed_model_pattern_is_a_configuration_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "malformed",
        "[provider_connections.local]\nprovider = \"ollama\"\nallowed_models = [\"ok*\", \"bad[\"]\n",
    );

    let error = load_with_environment(temp.path(), "malformed", &HashMap::new())
        .expect_err("a malformed pattern is rejected");

    assert!(error.to_string().contains("bad["), "{error}");
}

#[test]
fn allowed_models_and_favorites_expand_environment_references() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "interpolated",
        "[provider_connections.local]\nprovider = \"ollama\"\nfavorite_models = [\"${FAVORITE}\"]\nallowed_models = [\"${FAMILY}*\"]\n",
    );
    let environment = HashMap::from([
        ("FAVORITE".to_string(), "llama3:8b".to_string()),
        ("FAMILY".to_string(), "llama".to_string()),
    ]);

    let profile = load_with_environment(temp.path(), "interpolated", &environment).expect("loads");
    let connection = &profile.provider_connections["local"];

    assert_eq!(connection.favorite_models, vec!["llama3:8b"]);
    assert!(connection
        .model_policy()
        .expect("policy")
        .allows("llama3:8b"));
}

#[test]
fn configured_engine_model_outside_its_connection_allow_list_is_rejected() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "conflict",
        r#"
default_engine = "main"
[provider_connections.cloud]
provider = "openrouter"
allowed_models = ["anthropic/*"]
[engines.main]
provider_connection = "cloud"
model = "openai/gpt-6"
"#,
    );

    let error = load_with_environment(temp.path(), "conflict", &HashMap::new())
        .expect_err("a disallowed configured model is rejected");

    let message = error.to_string();
    assert!(
        message.contains("openai/gpt-6") && message.contains("cloud"),
        "{message}"
    );
}

#[test]
fn default_model_inherited_by_an_engine_is_checked_against_the_allow_list() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "inherited",
        r#"
default_engine = "main"
default_model = "openai/gpt-6"
[provider_connections.cloud]
provider = "openrouter"
allowed_models = ["anthropic/*"]
[engines.main]
provider_connection = "cloud"
"#,
    );

    let error = load_with_environment(temp.path(), "inherited", &HashMap::new())
        .expect_err("the inherited default model is checked");

    assert!(error.to_string().contains("openai/gpt-6"), "{error}");
}

#[test]
fn default_model_applied_to_an_implicit_engine_is_checked_against_the_allow_list() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "implicit",
        r#"
default_model = "openai/gpt-6"
[provider_connections.cloud]
provider = "openrouter"
allowed_models = ["anthropic/*"]
"#,
    );

    let error = load_with_environment(temp.path(), "implicit", &HashMap::new())
        .expect_err("the implicit engine's default model is checked");

    assert!(error.to_string().contains("openai/gpt-6"), "{error}");
}

#[test]
fn implicit_engine_without_a_model_is_discovery_only_and_loads() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "discovery",
        "[provider_connections.cloud]\nprovider = \"openrouter\"\nallowed_models = [\"anthropic/*\"]\n",
    );

    load_with_environment(temp.path(), "discovery", &HashMap::new())
        .expect("an empty implicit engine needs no model up front");
}

#[test]
fn configured_favorite_outside_the_allow_list_is_rejected() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "favorite-conflict",
        r#"
[provider_connections.cloud]
provider = "openrouter"
favorite_models = ["anthropic/claude-haiku", "openai/gpt-6"]
allowed_models = ["anthropic/*"]
"#,
    );

    let error = load_with_environment(temp.path(), "favorite-conflict", &HashMap::new())
        .expect_err("a disallowed favorite is rejected");

    assert!(error.to_string().contains("openai/gpt-6"), "{error}");
}

#[test]
fn favorites_are_exact_and_never_treated_as_patterns() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_profile_config(
        temp.path(),
        "exact",
        "[provider_connections.cloud]\nprovider = \"openrouter\"\nfavorite_models = [\"vendor/model-*\"]\n",
    );

    let profile = load_with_environment(temp.path(), "exact", &HashMap::new()).expect("loads");

    assert_eq!(
        profile.provider_connections["cloud"].favorite_models,
        vec!["vendor/model-*"]
    );
}

#[test]
fn workspace_profile_replaces_home_preferences_as_a_whole_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home_root = temp.path().join("home").join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    write_profile_config(
        &home_root,
        "shared",
        "[provider_connections.cloud]\nprovider = \"openrouter\"\nfavorite_models = [\"home/model\"]\nallowed_models = [\"home/*\"]\n",
    );
    write_profile_config(
        &workspace_root
            .join(crate::ylva_home::YLVA_DIR_NAME)
            .join(PROFILES_DIRECTORY_NAME),
        "shared",
        "[provider_connections.cloud]\nprovider = \"openrouter\"\n",
    );

    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        &home_root,
        "shared",
        &HashMap::new(),
        Some(&workspace_root),
    )
    .expect("loads");

    let connection = &profile.provider_connections["cloud"];
    assert!(connection.favorite_models.is_empty());
    assert_eq!(connection.allowed_models, None);
}

#[test]
fn load_with_favorite_writer_captures_the_loaded_document() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home_profiles_root = temp.path().join("home").join(PROFILES_DIRECTORY_NAME);
    let workspace_root = temp.path().join("project");
    write_profile_config(
        &home_profiles_root,
        DEFAULT_PROFILE_NAME,
        "[provider_connections.local]\nprovider = \"ollama\"\n",
    );
    let environment = HashMap::new();

    let (profile, writer) = ProfileConfig::load_with_favorite_writer(
        &home_profiles_root,
        DEFAULT_PROFILE_NAME,
        &environment,
        Some(&workspace_root),
        false,
    )
    .expect("home profile loads");
    assert!(profile.provider_connections.contains_key("local"));
    let mut writer = writer.expect("a home profile file backs the writer");
    let outcome = writer
        .set_favorite("local", "llama3", true)
        .expect("save through the captured writer");
    assert_eq!(outcome.layer, crate::config::FavoriteSourceLayer::Home);

    let missing_root = temp.path().join("missing");
    let (_, no_writer) = ProfileConfig::load_with_favorite_writer(
        &missing_root,
        DEFAULT_PROFILE_NAME,
        &environment,
        None,
        true,
    )
    .expect("built-in defaults load");
    assert!(no_writer.is_none());
    assert!(ProfileConfig::load_with_favorite_writer(
        &missing_root,
        DEFAULT_PROFILE_NAME,
        &environment,
        None,
        false,
    )
    .is_err());
}

#[test]
fn tui_section_defaults_to_no_auto_expansion() {
    let profile = ProfileConfig::default();
    assert!(profile.tui.auto_expand_tool.is_empty());
    assert!(!profile.tui.auto_expand_approval);
    assert!(!profile.tui.auto_expand_inter_agent_messages);

    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(temporary.path(), "plain", "theme = \"dark\"");
    let loaded = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "plain",
        &HashMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(loaded.tui, TuiConfig::default());
    assert!(loaded.config_warnings.is_empty());
}

#[test]
fn inter_agent_message_expansion_defaults_to_false_in_existing_tui_section() {
    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(
        temporary.path(),
        "existing",
        "[tui]\nauto_expand_approval = true\n",
    );
    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "existing",
        &HashMap::new(),
        None,
    )
    .unwrap();
    assert!(!profile.tui.auto_expand_inter_agent_messages);
    assert!(profile.config_warnings.is_empty());
}

#[test]
fn inter_agent_message_expansion_reads_explicit_boolean_values() {
    for enabled in [false, true] {
        let temporary = tempfile::tempdir().unwrap();
        write_profile_config(
            temporary.path(),
            "expand",
            &format!("[tui]\nauto_expand_inter_agent_messages = {enabled}\n"),
        );
        let profile = ProfileConfig::load_with_environment_at_workspace_root(
            temporary.path(),
            "expand",
            &HashMap::new(),
            None,
        )
        .unwrap();
        assert_eq!(profile.tui.auto_expand_inter_agent_messages, enabled);
        assert!(profile.config_warnings.is_empty());
    }
}

#[test]
fn tui_section_reads_valid_values_without_warnings() {
    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(
        temporary.path(),
        "expand",
        "[tui]\nauto_expand_tool = [\"read\", \"write\", \"spawn_subagent\"]\nauto_expand_approval = true\n",
    );
    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "expand",
        &HashMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(
        profile.tui.auto_expand_tool,
        ["read", "write", "spawn_subagent"]
    );
    assert!(profile.tui.auto_expand_approval);
    assert!(profile.config_warnings.is_empty());
}

#[test]
fn tui_section_rejects_wrong_types() {
    for contents in [
        "[tui]\nauto_expand_tool = \"read\"\n",
        "[tui]\nauto_expand_tool = [1]\n",
        "[tui]\nauto_expand_approval = \"yes\"\n",
        "[tui]\nauto_expand_inter_agent_messages = \"yes\"\n",
        "[tui]\nclipboard = 5\n",
        "[tui]\nclipboard = [\"native\"]\n",
    ] {
        let temporary = tempfile::tempdir().unwrap();
        write_profile_config(temporary.path(), "bad", contents);
        let result = ProfileConfig::load_with_environment_at_workspace_root(
            temporary.path(),
            "bad",
            &HashMap::new(),
            None,
        );
        assert!(
            matches!(result, Err(ConfigError::Malformed { .. })),
            "{contents}"
        );
    }
}

#[test]
fn tui_clipboard_defaults_to_auto_mode() {
    let profile = ProfileConfig::default();
    assert_eq!(profile.tui.clipboard, ClipboardMode::Auto);

    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(temporary.path(), "plain", "theme = \"dark\"");
    let loaded = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "plain",
        &HashMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(loaded.tui.clipboard, ClipboardMode::Auto);
    assert!(loaded.config_warnings.is_empty());
}

#[test]
fn tui_clipboard_accepts_all_modes() {
    for (contents, expected) in [
        ("[tui]\nclipboard = \"native\"\n", ClipboardMode::Native),
        ("[tui]\nclipboard = \"osc52\"\n", ClipboardMode::Osc52),
        ("[tui]\nclipboard = \"auto\"\n", ClipboardMode::Auto),
    ] {
        let temporary = tempfile::tempdir().unwrap();
        write_profile_config(temporary.path(), "modes", contents);
        let profile = ProfileConfig::load_with_environment_at_workspace_root(
            temporary.path(),
            "modes",
            &HashMap::new(),
            None,
        )
        .unwrap();
        assert_eq!(profile.tui.clipboard, expected, "{contents}");
        assert!(profile.config_warnings.is_empty(), "{contents}");
    }
}

#[test]
fn tui_clipboard_rejects_unknown_mode() {
    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(temporary.path(), "bad", "[tui]\nclipboard = \"xdg\"\n");
    let result = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "bad",
        &HashMap::new(),
        None,
    );
    assert!(matches!(result, Err(ConfigError::Malformed { .. })));
}

#[test]
fn unknown_auto_expand_tool_names_are_reported_case_sensitively() {
    let temporary = tempfile::tempdir().unwrap();
    write_profile_config(
        temporary.path(),
        "typo",
        "[tui]\nauto_expand_tool = [\"Read\", \"bash\", \"edti\"]\n",
    );
    let profile = ProfileConfig::load_with_environment_at_workspace_root(
        temporary.path(),
        "typo",
        &HashMap::new(),
        None,
    )
    .unwrap();
    let notice = profile.config_warnings_notice().expect("warnings expected");
    assert_eq!(profile.config_warnings.len(), 2);
    assert!(notice.contains("unknown tool name `Read`"), "{notice}");
    assert!(notice.contains("unknown tool name `edti`"), "{notice}");
    assert!(!notice.contains("`bash`"), "{notice}");
}
