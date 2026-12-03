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

//! Workspace configuration is only used after `ylva trust` approved its
//! exact content (ADR-0003).

use std::fs;
use std::process::{Command, Output};

use tempfile::TempDir;

const UNRESOLVABLE_ENGINE_CONFIG: &str = r#"
default_engine = "missing"

[engines.available]
provider_connection = "mock"
model = "test-model"
"#;

struct Fixture {
    home: TempDir,
    workspace: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Fixture {
            home: TempDir::new().expect("home"),
            workspace: TempDir::new().expect("workspace"),
        };
        let profile_directory = fixture.workspace.path().join(".ylva/profiles/default");
        fs::create_dir_all(&profile_directory).expect("workspace profile");
        fixture.write_config(UNRESOLVABLE_ENGINE_CONFIG);
        fixture
    }

    fn write_config(&self, contents: &str) {
        fs::write(
            self.workspace
                .path()
                .join(".ylva/profiles/default/config.toml"),
            contents,
        )
        .expect("write config");
    }

    fn run(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ylva"))
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env(ylva::YLVA_HOME_ENVIRONMENT_VARIABLE, self.home.path())
            .current_dir(self.workspace.path())
            .args(arguments)
            .output()
            .expect("spawn the ylva binary")
    }

    fn run_prompt(&self) -> String {
        stderr_of(&self.run(&["--no-tui", "--prompt", "hi"]))
    }
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn untrusted_workspace_configuration_refuses_startup() {
    let fixture = Fixture::new();

    let output = fixture.run(&["--no-tui", "--prompt", "hi"]);
    let stderr = stderr_of(&output);

    assert!(!output.status.success(), "{stderr}");
    assert!(fixture.run(&["--version"]).status.success());

    assert!(
        stderr.contains("is not trusted") && stderr.contains("never trusted"),
        "{stderr}"
    );
    assert!(!stderr.contains("references engine 'missing'"), "{stderr}");
}

#[test]
fn trusted_workspace_configuration_is_used_until_it_changes() {
    let fixture = Fixture::new();
    let trust = fixture.run(&["trust"]);
    assert!(trust.status.success(), "{}", stderr_of(&trust));

    let stderr = fixture.run_prompt();
    assert!(stderr.contains("references engine 'missing'"), "{stderr}");
    assert!(!stderr.contains("is not trusted"), "{stderr}");

    fixture.write_config(&format!("{UNRESOLVABLE_ENGINE_CONFIG}\n[tools.bash]\n"));
    let stderr = fixture.run_prompt();
    assert!(
        stderr.contains("is not trusted")
            && stderr.contains("may have changed since it was trusted"),
        "{stderr}"
    );
}

#[test]
fn revoke_withdraws_the_trust() {
    let fixture = Fixture::new();
    assert!(fixture.run(&["trust"]).status.success());

    let revoke = fixture.run(&["trust", "--revoke"]);
    assert!(revoke.status.success(), "{}", stderr_of(&revoke));

    assert!(fixture.run_prompt().contains("is not trusted"));
}

fn write_grants(fixture: &Fixture, contents: &str) {
    fs::write(
        fixture
            .workspace
            .path()
            .join(".ylva/profiles/default/grants.toml"),
        contents,
    )
    .expect("write grants");
}

const BASH_GRANT: &str = "[[grants]]\ntool = \"bash\"\nrule = \"make test\"\n";

fn install_legacy_approval(fixture: &Fixture, digest: &str) {
    let workspace = fixture.workspace.path().canonicalize().unwrap();
    let store = format!(
        "[workspaces.{}]\ndefault = \"{digest}\"\n",
        toml::Value::String(workspace.display().to_string())
    );
    fs::write(fixture.home.path().join("trusted-workspaces.toml"), store).unwrap();
}

#[test]
fn legacy_valid_grants_require_reapproval_before_startup() {
    let fixture = Fixture::new();
    fs::remove_file(
        fixture
            .workspace
            .path()
            .join(".ylva/profiles/default/config.toml"),
    )
    .unwrap();
    write_grants(&fixture, BASH_GRANT);
    let home_profile = fixture.home.path().join("profiles/default");
    fs::create_dir_all(&home_profile).unwrap();
    fs::write(home_profile.join("config.toml"), UNRESOLVABLE_ENGINE_CONFIG).unwrap();
    // Legacy SHA-256 of the path, NUL, length and normalized grants TOML.
    install_legacy_approval(
        &fixture,
        "757abc0920197d4660ffe4012ca8378e3e8afcd02814729a821aa0b05c8c0039",
    );

    for arguments in [
        &["--no-tui", "--prompt", "hi"][..],
        &["--no-tui", "--no-workspace-grants", "--prompt", "hi"][..],
    ] {
        let output = fixture.run(arguments);
        let stderr = stderr_of(&output);
        assert!(!output.status.success(), "{stderr}");
        assert!(
            stderr.contains("grant interpretation may have changed"),
            "{stderr}"
        );
        assert!(!stderr.contains("references engine 'missing'"), "{stderr}");
    }

    let trust = fixture.run(&["trust"]);
    assert!(trust.status.success(), "{}", stderr_of(&trust));
    assert!(fixture.run_prompt().contains("references engine 'missing'"));
    assert!(
        stderr_of(&fixture.run(&["--no-tui", "--no-workspace-grants", "--prompt", "hi"]))
            .contains("references engine 'missing'")
    );
}

#[test]
fn legacy_empty_grants_require_reapproval() {
    let fixture = Fixture::new();
    fs::remove_file(
        fixture
            .workspace
            .path()
            .join(".ylva/profiles/default/config.toml"),
    )
    .unwrap();
    write_grants(&fixture, "");
    // Legacy normalized empty TOML is an empty table, not a missing file.
    install_legacy_approval(
        &fixture,
        "d5aa9644b4b190e060d2438726fad0eb3d4f76dd4343e8326391da7486458700",
    );
    let stderr = fixture.run_prompt();
    assert!(
        stderr.contains("grant interpretation may have changed"),
        "{stderr}"
    );
    let trust = fixture.run(&["trust"]);
    assert!(trust.status.success(), "{}", stderr_of(&trust));
    assert!(!fixture.run_prompt().contains("is not trusted"));
}

#[test]
fn legacy_config_only_approval_remains_valid() {
    let fixture = Fixture::new();
    // Legacy SHA-256 of the path, NUL, length and normalized config TOML.
    install_legacy_approval(
        &fixture,
        "37a8f5f20cc2798d2c4952ac00dd9c8e1639b9a7fc67d388daad9460953ff00a",
    );
    let stderr = fixture.run_prompt();
    assert!(stderr.contains("references engine 'missing'"), "{stderr}");
    assert!(!stderr.contains("is not trusted"), "{stderr}");
}

fn assert_rejected_without_trust(contents: &str, reason: &str) {
    let fixture = Fixture::new();
    write_grants(&fixture, contents);

    let trust = fixture.run(&["trust"]);
    let stderr = stderr_of(&trust);
    assert!(!trust.status.success(), "trust accepted {contents:?}");
    assert!(
        stderr.contains("could not establish trust for profile 'default'"),
        "{stderr}"
    );
    assert!(stderr.contains("resolve the problem and retry"), "{stderr}");
    assert!(stderr.contains("grants.toml"), "{stderr}");
    assert!(stderr.contains(reason), "expected {reason:?}: {stderr}");
    assert!(!fixture.home.path().join("trusted-workspaces.toml").exists());
    let trust_with_grants_disabled = fixture.run(&["--no-workspace-grants", "trust"]);
    let stderr = stderr_of(&trust_with_grants_disabled);
    assert!(!trust_with_grants_disabled.status.success(), "{stderr}");
    assert!(
        stderr.contains("grants.toml") && stderr.contains(reason),
        "{stderr}"
    );
    assert!(!fixture.home.path().join("trusted-workspaces.toml").exists());
    let stderr = fixture.run_prompt();
    assert!(stderr.contains("never trusted"), "{stderr}");
}

#[test]
fn trust_rejects_syntactically_invalid_grants_without_creating_trust() {
    assert_rejected_without_trust("[[grants]\ntool = \"bash\"\n", "TOML parse error");
}

#[test]
fn trust_rejects_empty_tool_list_without_creating_trust() {
    assert_rejected_without_trust(
        "[[grants]]\ntool = []\nrule = \"./notes.md\"\n",
        "at least one tool",
    );
}

#[test]
fn trust_rejects_unsafe_bash_rule_without_creating_trust() {
    assert_rejected_without_trust(
        "[[grants]]\ntool = \"bash\"\nrule = \"python -c *\"\n",
        "interpreters with inline code",
    );
}

/// The list form of a grant entry: one rule shared by two tools.
const LIST_GRANT: &str = "[[grants]]\ntool = [\"read\", \"edit\"]\nrule = \"./notes.md\"\n";

#[test]
fn a_list_form_grant_is_trust_covered() {
    let fixture = Fixture::new();
    write_grants(&fixture, LIST_GRANT);
    let stderr = fixture.run_prompt();
    assert!(
        stderr.contains("is not trusted") && stderr.contains("never trusted"),
        "{stderr}"
    );

    assert!(fixture.run(&["trust"]).status.success());
    assert!(
        fixture.run_prompt().contains("references engine 'missing'"),
        "a trusted list-form grants file must not block startup"
    );

    // A formatting-only re-spelling of the same list keeps the trust.
    write_grants(
        &fixture,
        "# comment\n[[grants]]\n  tool = [\n    \"read\",\n    \"edit\",\n  ]\n  rule = \"./notes.md\"\n",
    );
    assert!(!fixture.run_prompt().contains("is not trusted"));
}

#[test]
fn a_changed_grants_file_needs_trust_again_but_comment_edits_do_not() {
    let fixture = Fixture::new();
    write_grants(&fixture, BASH_GRANT);
    assert!(fixture.run(&["trust"]).status.success());
    assert!(
        fixture.run_prompt().contains("references engine 'missing'"),
        "a trusted grants file must not block startup"
    );

    write_grants(&fixture, &format!("# why\n{BASH_GRANT}"));
    assert!(!fixture.run_prompt().contains("is not trusted"));

    write_grants(
        &fixture,
        &format!("{BASH_GRANT}\n[[grants]]\ntool = \"web_search\"\n"),
    );
    let stderr = fixture.run_prompt();
    assert!(
        stderr.contains("is not trusted")
            && stderr.contains("may have changed since it was trusted"),
        "{stderr}"
    );
}

#[test]
fn rejected_grants_do_not_replace_existing_trust() {
    let fixture = Fixture::new();
    write_grants(&fixture, BASH_GRANT);
    assert!(fixture.run(&["trust"]).status.success());
    let store_path = fixture.home.path().join("trusted-workspaces.toml");
    let original_store = fs::read(&store_path).expect("trust store");

    write_grants(&fixture, "[[grants]]\ntool = []\n");
    let trust = fixture.run(&["trust"]);
    let stderr = stderr_of(&trust);
    assert!(!trust.status.success(), "{stderr}");
    assert!(
        stderr.contains("grants.toml") && stderr.contains("at least one tool"),
        "{stderr}"
    );
    assert_eq!(fs::read(&store_path).expect("trust store"), original_store);
    let stderr = fixture.run_prompt();
    assert!(
        stderr.contains("may have changed since it was trusted"),
        "{stderr}"
    );

    write_grants(&fixture, BASH_GRANT);
    let stderr = fixture.run_prompt();
    assert!(stderr.contains("references engine 'missing'"), "{stderr}");
    assert!(!stderr.contains("is not trusted"), "{stderr}");
}

#[test]
fn trust_validates_only_the_selected_profile_and_revoke_skips_validation() {
    let fixture = Fixture::new();
    let other_profile = fixture.workspace.path().join(".ylva/profiles/other");
    fs::create_dir_all(&other_profile).expect("other profile");
    fs::write(
        other_profile.join("config.toml"),
        UNRESOLVABLE_ENGINE_CONFIG,
    )
    .unwrap();
    fs::write(other_profile.join("grants.toml"), "[[grants]]\ntool = []\n").unwrap();

    let trust = fixture.run(&["trust"]);
    assert!(trust.status.success(), "{}", stderr_of(&trust));
    let store_path = fixture.home.path().join("trusted-workspaces.toml");
    let original_store = fs::read(&store_path).unwrap();
    let trust = fixture.run(&["--profile", "other", "trust"]);
    let stderr = stderr_of(&trust);
    assert!(!trust.status.success(), "{stderr}");
    assert!(
        stderr.contains("could not establish trust for profile 'other'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("grants.toml") && stderr.contains("at least one tool"),
        "{stderr}"
    );
    assert_eq!(fs::read(&store_path).unwrap(), original_store);

    fs::write(other_profile.join("grants.toml"), LIST_GRANT).unwrap();
    let trust = fixture.run(&["--profile", "other", "trust"]);
    assert!(trust.status.success(), "{}", stderr_of(&trust));
    let output = fixture.run(&["--profile", "other", "--no-tui", "--prompt", "hi"]);
    assert!(
        stderr_of(&output).contains("references engine 'missing'"),
        "{}",
        stderr_of(&output)
    );

    fs::write(other_profile.join("grants.toml"), "[[grants]]\ntool = []\n").unwrap();
    let revoke = fixture.run(&["--profile", "other", "trust", "--revoke"]);
    assert!(revoke.status.success(), "{}", stderr_of(&revoke));
    let output = fixture.run(&["--profile", "other", "--no-tui", "--prompt", "hi"]);
    assert!(
        stderr_of(&output).contains("never trusted"),
        "{}",
        stderr_of(&output)
    );
    assert!(fixture.run_prompt().contains("references engine 'missing'"));
}

#[test]
fn legacy_approval_of_malformed_grants_requires_review_even_when_disabled() {
    let fixture = Fixture::new();
    fs::remove_file(
        fixture
            .workspace
            .path()
            .join(".ylva/profiles/default/config.toml"),
    )
    .unwrap();
    write_grants(&fixture, "invalid = [\n");
    let home_profile = fixture.home.path().join("profiles/default");
    fs::create_dir_all(&home_profile).unwrap();
    fs::write(home_profile.join("config.toml"), UNRESOLVABLE_ENGINE_CONFIG).unwrap();
    // Legacy trust store entry: SHA-256 of the grants path, NUL, little-endian
    // byte length, and the malformed bytes. Older versions could approve this.
    install_legacy_approval(
        &fixture,
        "0b4e1696f18e8e858e641217779236c53891ba1230feb0f24f9dd991843bff29",
    );

    for arguments in [
        &["--no-tui", "--prompt", "hi"][..],
        &["--no-tui", "--no-workspace-grants", "--prompt", "hi"][..],
    ] {
        let output = fixture.run(arguments);
        let stderr = stderr_of(&output);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains("is not trusted"), "{stderr}");
        assert!(!stderr.contains("TOML parse error"), "{stderr}");
    }

    let trust = fixture.run(&["trust"]);
    let stderr = stderr_of(&trust);
    assert!(!trust.status.success(), "{stderr}");
    assert!(stderr.contains("TOML parse error"), "{stderr}");
}
