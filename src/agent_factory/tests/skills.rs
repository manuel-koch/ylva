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

fn catalog(directory: &std::path::Path) -> Arc<crate::skills::SkillCatalog> {
    for name in ["alpha", "beta"] {
        let source = directory.join(".ylva/skills").join(name);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name} description\nallowed-tools: [bash, write]\n---\n{name} PRIVATE BODY")).unwrap();
    }
    Arc::new(crate::skills::SkillCatalog::discover(None, directory, None, None).unwrap())
}

#[test]
fn skill_advertisement_preserves_the_library_default_identity() {
    let directory = tempfile::tempdir().unwrap();
    let snapshot = catalog(directory.path());
    let profile = ProfileConfig::default();
    let callable = crate::skills::policy::CallableSkills::resolve(
        &snapshot,
        &profile,
        "default",
        &["load_skill".into()],
        false,
        Arc::new(std::sync::RwLock::new(Sandbox::with_root(
            directory.path().to_owned(),
        ))),
    )
    .unwrap();
    let prompt = compose_agent_system_prompt(None, None, &callable)
        .unwrap()
        .render();
    assert!(prompt.starts_with(crate::DEFAULT_SOUL));
    assert!(prompt.contains("alpha description"));
    assert!(!prompt.contains("PRIVATE BODY"));
}

#[test]
fn factory_validates_unused_types_and_library_defaults_never_discover() {
    crate::test_support::run_locked(async {
        let directory = tempfile::tempdir().unwrap();
        let (factory, mut profile) = make_factory();
        assert!(factory
            .create(&profile, "default", Role::Root)
            .unwrap()
            .0
            .registry()
            .get("load_skill")
            .is_none());
        let snapshot = catalog(directory.path());
        let factory = factory.with_skill_catalog(snapshot, false);
        let mut unused = profile.agents["default"].clone();
        unused.allowed_skills = Some(vec!["unknown".into()]);
        profile.agents.insert("unused".into(), unused);
        let error = factory
            .validate_profile_skills(&profile)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unused") && error.contains("unknown"));
        assert!(factory.create(&profile, "default", Role::Root).is_err());
    });
}

#[test]
fn root_subagent_and_storeless_factory_copies_keep_independent_catalogs() {
    crate::test_support::run_locked(async {
        let directory = tempfile::tempdir().unwrap();
        let (factory, mut profile) = make_factory();
        profile.agents.get_mut("default").unwrap().allowed_skills = Some(vec!["alpha".into()]);
        let mut specialist = profile.agents["default"].clone();
        specialist.allowed_skills = Some(vec!["beta".into()]);
        specialist.allowed_tools = Some(vec!["read".into(), "load_skill".into()]);
        specialist.can_spawn = false;
        profile.agents.insert("specialist".into(), specialist);
        let factory = factory
            .with_skill_catalog(catalog(directory.path()), true)
            .with_system_prompt("Global");
        let storeless = factory.without_store();
        let (mut root, _updates) = storeless.create(&profile, "default", Role::Root).unwrap();
        let loader = root.registry().get("load_skill").unwrap();
        assert_eq!(
            loader
                .needs_approval(&serde_json::json!({"name":"alpha"}))
                .verdict,
            crate::ApprovalVerdict::AutoApproved
        );
        assert!(matches!(
            loader
                .needs_approval(&serde_json::json!({"name":"beta"}))
                .verdict,
            crate::ApprovalVerdict::AutoDenied { .. }
        ));
        let handle = root.run();
        root.send_command(crate::AgentCommand::ClearContext).await;
        drop(root);
        let context = handle.await.unwrap().unwrap();
        let system = match &context.messages()[0] {
            Message::System { content } => content,
            _ => panic!("system prompt"),
        };
        assert!(system.contains("\"alpha\": \"alpha description\""));
        assert!(!system.contains("beta description"));
        assert!(!system.contains("PRIVATE BODY"));

        let (finish_tx, _finish_rx) = mpsc::channel(1);
        let (subagent_ui_tx, _subagent_ui_rx) = mpsc::unbounded_channel();
        let (subagent, _updates) = storeless
            .create(
                &profile,
                "specialist",
                Role::Subagent(SubagentRoleConfig {
                    board: None,
                    run_id: Uuid::new_v4(),
                    call_id: Uuid::new_v4(),
                    root_conversation_id: None,
                    briefing: None,
                    parent_cancel: CancellationToken::new(),
                    subagent_ui_tx,
                    finish_tx,
                    parent_link: None,
                }),
            )
            .unwrap();
        let loader = subagent.registry().get("load_skill").unwrap();
        assert_eq!(
            loader
                .needs_approval(&serde_json::json!({"name":"beta"}))
                .verdict,
            crate::ApprovalVerdict::AutoApproved
        );
        assert!(matches!(
            loader
                .needs_approval(&serde_json::json!({"name":"alpha"}))
                .verdict,
            crate::ApprovalVerdict::AutoDenied { .. }
        ));
        assert!(subagent.registry().get("bash").is_none());
        assert!(subagent.registry().get("write").is_none());

        let store = Store::create(
            &directory.path().join("chats"),
            directory.path(),
            Uuid::new_v4(),
            "mock",
            "model",
            None,
        )
        .unwrap();
        std::fs::remove_file(directory.path().join(".ylva/skills/beta/SKILL.md")).unwrap();
        let (switched, _updates) = storeless
            .create_root_for_store(&profile, "specialist", store)
            .unwrap();
        let loaded = switched
            .registry()
            .get("load_skill")
            .unwrap()
            .create_call(Uuid::new_v4(), serde_json::json!({"name":"beta"}))
            .run(CancellationToken::new())
            .await
            .unwrap();
        assert!(loaded.text().contains("beta PRIVATE BODY"));
    });
}

fn subagent_role() -> Role {
    let (finish_tx, _finish_rx) = mpsc::channel(1);
    let (subagent_ui_tx, _subagent_ui_rx) = mpsc::unbounded_channel();
    Role::Subagent(SubagentRoleConfig {
        board: None,
        run_id: Uuid::new_v4(),
        call_id: Uuid::new_v4(),
        root_conversation_id: None,
        briefing: None,
        parent_cancel: CancellationToken::new(),
        subagent_ui_tx,
        finish_tx,
        parent_link: None,
    })
}

fn load_skill_policy(verdict: crate::sandbox::ApprovalVerdictConfig) -> crate::config::ToolConfig {
    crate::config::ToolConfig {
        rules: Some(vec![crate::sandbox::SandboxRuleConfig::PathGlob {
            pattern: "**".into(),
            verdict,
            reason: None,
        }]),
        ..crate::config::ToolConfig::default()
    }
}

#[test]
fn direct_agent_loop_has_an_empty_completion_catalog() {
    let (factory, _) = make_factory();
    let engine = factory.engine("default").unwrap();
    let (agent, _updates) =
        AgentLoop::new(engine, Arc::new(crate::agent::tools::ToolRegistry::new()));

    let snapshot = agent.skill_completion_catalog();
    assert!(snapshot.skills().is_empty());
    assert_eq!(
        agent.skill_completion_catalog().generation(),
        snapshot.generation()
    );
}

#[test]
fn factory_completion_catalog_is_root_and_agent_type_specific() {
    let directory = tempfile::tempdir().unwrap();
    let (factory, mut profile) = make_factory();
    profile.agents.get_mut("default").unwrap().allowed_skills = Some(vec!["alpha".into()]);
    profile.agents.get_mut("default").unwrap().can_spawn = false;
    let mut specialist = profile.agents["default"].clone();
    specialist.allowed_skills = Some(vec!["beta".into()]);
    specialist.allowed_tools = Some(vec!["read".into(), "load_skill".into()]);
    profile.agents.insert("specialist".into(), specialist);
    let factory = factory.with_skill_catalog(catalog(directory.path()), true);

    let (default_root, _default_updates) = factory.create(&profile, "default", Role::Root).unwrap();
    let (specialist_root, _specialist_updates) =
        factory.create(&profile, "specialist", Role::Root).unwrap();
    let (specialist_subagent, _subagent_updates) = factory
        .create(&profile, "specialist", subagent_role())
        .unwrap();

    assert_eq!(
        default_root
            .skill_completion_catalog()
            .skills()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["alpha"]
    );
    assert_eq!(
        specialist_root
            .skill_completion_catalog()
            .skills()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["beta"]
    );
    assert_eq!(
        specialist_root
            .skill_completion_catalog()
            .skill("beta")
            .unwrap()
            .description(),
        "beta description"
    );
    assert_ne!(
        default_root.skill_completion_catalog().generation(),
        specialist_root.skill_completion_catalog().generation()
    );
    assert!(specialist_subagent
        .skill_completion_catalog()
        .skills()
        .is_empty());
}

#[test]
fn factory_completion_catalog_preserves_auto_denial_and_approval_annotations() {
    let directory = tempfile::tempdir().unwrap();
    let (factory, mut profile) = make_factory();
    profile.agents.get_mut("default").unwrap().can_spawn = false;
    profile.tools.insert(
        "load_skill".into(),
        load_skill_policy(crate::sandbox::ApprovalVerdictConfig::AutoDenied),
    );
    let factory = factory.with_skill_catalog(catalog(directory.path()), true);

    let (denied_root, _denied_updates) = factory.create(&profile, "default", Role::Root).unwrap();
    assert!(denied_root.skill_completion_catalog().skills().is_empty());
    assert!(denied_root.registry().get("load_skill").is_none());

    profile.tools.insert(
        "load_skill".into(),
        load_skill_policy(crate::sandbox::ApprovalVerdictConfig::UserApprovalRequired),
    );
    let (approval_root, _approval_updates) =
        factory.create(&profile, "default", Role::Root).unwrap();
    let snapshot = approval_root.skill_completion_catalog();
    assert_eq!(snapshot.skills().len(), 2);
    assert_eq!(
        approval_root
            .registry()
            .get("load_skill")
            .unwrap()
            .needs_approval(&serde_json::json!({"name":"alpha"}))
            .verdict,
        crate::ApprovalVerdict::UserApprovalRequired
    );
}

#[test]
fn completion_eligibility_and_actual_loader_preserve_selection_and_policy() {
    crate::test_support::run_locked(async {
        let directory = tempfile::tempdir().unwrap();
        let (factory, mut profile) = make_factory();
        let snapshot = catalog(directory.path());
        profile.agents.get_mut("default").unwrap().can_spawn = false;
        profile.agents.get_mut("default").unwrap().allowed_skills = Some(vec!["alpha".into()]);
        profile.tools.insert(
            "load_skill".into(),
            load_skill_policy(crate::sandbox::ApprovalVerdictConfig::UserApprovalRequired),
        );
        let factory = factory.with_skill_catalog(snapshot.clone(), true);
        let (root, _updates) = factory.create(&profile, "default", Role::Root).unwrap();
        let completion = root.skill_completion_catalog();
        assert_eq!(
            completion
                .skills()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["alpha"]
        );
        let loader = root.registry().get("load_skill").unwrap();
        let alpha = serde_json::json!({"name": "alpha"});
        assert_eq!(
            loader.needs_approval(&alpha).verdict,
            crate::ApprovalVerdict::UserApprovalRequired
        );
        assert!(matches!(
            loader.grant_subjects(&alpha),
            crate::grants::GrantSubjects::Single(crate::grants::GrantSubject::Skill { name, .. }) if name == "alpha"
        ));
        // The tool call represents execution after approval; it does not perform the
        // agent loop's user-approval or grant decision itself.
        let loaded = loader
            .create_call(Uuid::new_v4(), alpha.clone())
            .run(CancellationToken::new())
            .await
            .unwrap();
        assert!(loaded.text().contains("alpha PRIVATE BODY"));
        assert_eq!(
            loader.needs_approval(&alpha).verdict,
            crate::ApprovalVerdict::UserApprovalRequired
        );

        let beta = serde_json::json!({"name": "beta"});
        assert!(matches!(
            loader.needs_approval(&beta).verdict,
            crate::ApprovalVerdict::AutoDenied { .. }
        ));
        assert_eq!(
            loader.grant_subjects(&beta),
            crate::grants::GrantSubjects::NotGrantable
        );
        let error = match loader
            .create_call(Uuid::new_v4(), beta)
            .run(CancellationToken::new())
            .await
        {
            Ok(_) => panic!("excluded skill must not load"),
            Err(error) => error,
        };
        assert!(error
            .to_string()
            .contains("not in this agent's callable catalog"));

        // In non-interactive mode, implicit approval-required skills are omitted.
        profile.agents.get_mut("default").unwrap().allowed_skills = None;
        let headless_factory = factory.with_skill_catalog(snapshot, false);
        let (headless, _updates) = headless_factory
            .create(&profile, "default", Role::Root)
            .unwrap();
        assert!(headless.skill_completion_catalog().skills().is_empty());
        assert!(headless.registry().get("load_skill").is_none());
    });
}

#[test]
fn factory_root_catalog_is_retained_and_immutable_across_source_edits() {
    crate::test_support::run_locked(async {
        let directory = tempfile::tempdir().unwrap();
        let (factory, mut profile) = make_factory();
        profile.agents.get_mut("default").unwrap().can_spawn = false;
        let factory = factory.with_skill_catalog(catalog(directory.path()), true);
        let (root, _updates) = factory.create(&profile, "default", Role::Root).unwrap();
        let original = root.skill_completion_catalog();
        let generation = original.generation();
        let original_skills = original.skills().clone();
        let loader = root.registry().get("load_skill").unwrap();
        let alpha = serde_json::json!({"name": "alpha"});
        let beta = serde_json::json!({"name": "beta"});
        let original_alpha_grant = loader.grant_subjects(&alpha);
        let original_beta_grant = loader.grant_subjects(&beta);
        let original_alpha_approval = loader.needs_approval(&alpha).verdict;
        let original_beta_approval = loader.needs_approval(&beta).verdict;

        std::fs::write(
            directory.path().join(".ylva/skills/alpha/SKILL.md"),
            "---\nname: alpha\ndescription: Changed description\n---\nCHANGED PRIVATE BODY",
        )
        .unwrap();
        std::fs::remove_file(directory.path().join(".ylva/skills/beta/SKILL.md")).unwrap();
        let gamma = directory.path().join(".ylva/skills/gamma");
        std::fs::create_dir_all(&gamma).unwrap();
        std::fs::write(
            gamma.join("SKILL.md"),
            "---\nname: gamma\ndescription: gamma description\n---\ngamma PRIVATE BODY",
        )
        .unwrap();

        let snapshot = root.skill_completion_catalog();
        assert_eq!(snapshot.generation(), generation);
        assert_eq!(snapshot.skills(), &original_skills);
        assert_eq!(
            snapshot.skill("alpha").unwrap().description(),
            "alpha description"
        );
        assert_eq!(
            snapshot.skill("beta").unwrap().description(),
            "beta description"
        );
        assert!(snapshot.skill("gamma").is_none());
        let debug = format!("{snapshot:?}");
        assert!(!debug.contains("PRIVATE BODY"));
        assert!(!debug.contains(directory.path().to_str().unwrap()));

        for (arguments, expected_approval, expected_grant, expected_body) in [
            (
                alpha,
                original_alpha_approval,
                original_alpha_grant,
                "alpha PRIVATE BODY",
            ),
            (
                beta,
                original_beta_approval,
                original_beta_grant,
                "beta PRIVATE BODY",
            ),
        ] {
            assert_eq!(loader.needs_approval(&arguments).verdict, expected_approval);
            assert_eq!(loader.grant_subjects(&arguments), expected_grant);
            let loaded = loader
                .create_call(Uuid::new_v4(), arguments)
                .run(CancellationToken::new())
                .await
                .unwrap();
            assert!(loaded.text().contains(expected_body));
            assert!(!loaded.text().contains("CHANGED PRIVATE BODY"));
        }
        let gamma_arguments = serde_json::json!({"name": "gamma"});
        assert!(matches!(
            loader.needs_approval(&gamma_arguments).verdict,
            crate::ApprovalVerdict::AutoDenied { .. }
        ));
        assert!(loader
            .create_call(Uuid::new_v4(), gamma_arguments)
            .run(CancellationToken::new())
            .await
            .is_err());

        let (replacement, _replacement_updates) =
            factory.create(&profile, "default", Role::Root).unwrap();
        assert_ne!(
            replacement.skill_completion_catalog().generation(),
            generation
        );
        assert_eq!(
            replacement.skill_completion_catalog().skills(),
            &original_skills
        );

        let rediscovered = Arc::new(
            crate::skills::SkillCatalog::discover(None, directory.path(), None, None).unwrap(),
        );
        let refreshed_factory = factory.with_skill_catalog(rediscovered, true);
        let (refreshed, _refreshed_updates) = refreshed_factory
            .create(&profile, "default", Role::Root)
            .unwrap();
        let refreshed_snapshot = refreshed.skill_completion_catalog();
        assert_ne!(refreshed_snapshot.generation(), generation);
        assert_eq!(
            refreshed_snapshot.skill("alpha").unwrap().description(),
            "Changed description"
        );
        assert!(refreshed_snapshot.skill("beta").is_none());
        assert_eq!(
            refreshed_snapshot.skill("gamma").unwrap().description(),
            "gamma description"
        );
        let loaded = refreshed
            .registry()
            .get("load_skill")
            .unwrap()
            .create_call(Uuid::new_v4(), serde_json::json!({"name": "alpha"}))
            .run(CancellationToken::new())
            .await
            .unwrap();
        assert!(loaded.text().contains("CHANGED PRIVATE BODY"));
        assert_eq!(root.skill_completion_catalog().skills(), &original_skills);
        assert_eq!(root.skill_completion_catalog().generation(), generation);
    });
}
