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

//! Persistent grants: `<workspace-root>/.ylva/profiles/<profile>/grants.toml`.
//!
//! The file holds `[[grants]]` entries (`tool`, `rule`, and `name` for
//! `load_skill`). `tool` is one tool name or a list of tool names that share
//! the entry's attributes. It is covered by workspace trust (ADR 0003) and
//! loaded only from the workspace. Saving adds the tool to the matching entry
//! or appends a new one, preserves unrelated entries and comments, refuses to
//! overwrite an edit made behind Ylva's back, and publishes atomically with
//! owner-only permissions for new files.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::Deserialize;
use toml_edit::{value, Array, ArrayOfTables, DocumentMut, Item, Table, Value};

use super::{Grant, GrantError, GrantTool};
use crate::home_relative_path::display_path;
use crate::private_fs::{create_private_dir_all, replace_file};
use crate::ylva_home::YLVA_DIR_NAME;

/// File name of the persistent grants inside a profile directory.
pub const GRANTS_FILE_NAME: &str = "grants.toml";

const NEW_FILE_MODE: u32 = 0o600;

#[derive(Debug, thiserror::Error)]
pub enum GrantStoreError {
    #[error("cannot read {}: {source}", display_path(path))]
    Unreadable {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid grants file {}: {reason}", display_path(path))]
    Malformed { path: PathBuf, reason: String },
    #[error(
        "{} changed since it was loaded; nothing was saved. Review the file, then retry \
         or use a one-time or temporary grant",
        display_path(path)
    )]
    ExternalEdit { path: PathBuf },
    #[error(
        "{} would be created inside the Ylva home; persistent grants belong to a workspace. \
         Use a one-time or temporary grant",
        display_path(path)
    )]
    YlvaHome { path: PathBuf },
    #[error(
        "cannot write {}: {source}{}",
        display_path(path),
        if *marker_created { " (the new .ylva directory was created and remains)" } else { "" }
    )]
    Write {
        path: PathBuf,
        marker_created: bool,
        #[source]
        source: io::Error,
    },
    #[error(
        "writing {} failed ({source}) but the new grant is in the file; it will apply after \
         restart and `ylva trust`, not in this run",
        display_path(path)
    )]
    PossiblyPublished {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("persistent grants are not available: {0}")]
    Unavailable(String),
}

/// What a successful save did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveOutcome {
    pub path: PathBuf,
    /// The save created the workspace `.ylva` directory.
    pub marker_created: bool,
    /// The identical entry was already in the file; nothing was written.
    pub already_present: bool,
    /// An existing entry with the same attributes gained the tool instead of
    /// a new entry being appended.
    pub added_to_existing_entry: bool,
}

/// The `tool` attribute of one `[[grants]]` entry: a single name or a list of
/// names that all share the entry's other attributes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ToolNames(Vec<String>);

impl ToolNames {
    /// The names in written order; a single name is a one-element list.
    fn as_slice(&self) -> &[String] {
        &self.0
    }
}

impl<'de> Deserialize<'de> for ToolNames {
    fn deserialize<D>(deserializer: D) -> Result<ToolNames, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ToolNamesVisitor;

        impl<'de> Visitor<'de> for ToolNamesVisitor {
            type Value = ToolNames;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a tool name or a list of tool names")
            }

            fn visit_str<E>(self, name: &str) -> Result<ToolNames, E>
            where
                E: de::Error,
            {
                Ok(ToolNames(vec![name.to_string()]))
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<ToolNames, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut names = Vec::new();
                while let Some(name) = sequence.next_element::<String>()? {
                    names.push(name);
                }
                Ok(ToolNames(names))
            }
        }

        deserializer.deserialize_any(ToolNamesVisitor)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredGrant {
    tool: ToolNames,
    name: Option<String>,
    rule: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredGrantsFile {
    #[serde(default)]
    grants: Vec<StoredGrant>,
}

/// Parse and validate the contents of a grants file.
pub(crate) fn parse_grants(contents: &str, path: &Path) -> Result<Vec<Grant>, GrantStoreError> {
    Ok(parse_grants_with_origin(contents, path)?
        .into_iter()
        .map(|(_index, grant)| grant)
        .collect())
}

/// Parse and validate the contents of a grants file, keeping the index of the
/// `[[grants]]` entry each grant came from. An entry naming several tools
/// expands to one grant per tool in written order, and identical grants are
/// de-duplicated keeping the first occurrence.
fn parse_grants_with_origin(
    contents: &str,
    path: &Path,
) -> Result<Vec<(usize, Grant)>, GrantStoreError> {
    let malformed = |reason: String| GrantStoreError::Malformed {
        path: path.to_path_buf(),
        reason,
    };
    let file: StoredGrantsFile =
        toml::from_str(contents).map_err(|error| malformed(error.to_string()))?;
    let mut grants: Vec<(usize, Grant)> = Vec::new();
    for (index, stored) in file.grants.iter().enumerate() {
        let names = stored.tool.as_slice();
        if names.is_empty() {
            return Err(malformed(format!(
                "grants[{index}]: 'tool' must name at least one tool"
            )));
        }
        for (position, name) in names.iter().enumerate() {
            if names[..position].contains(name) {
                return Err(malformed(format!(
                    "grants[{index}]: 'tool' names '{name}' twice"
                )));
            }
        }
        for name in names {
            let tool = GrantTool::from_name(name)
                .ok_or_else(|| malformed(format!("grants[{index}]: unknown tool '{name}'")))?;
            let grant = Grant::from_stored(tool, stored.name.as_deref(), stored.rule.as_deref())
                .map_err(|GrantError(reason)| {
                    malformed(if names.len() > 1 {
                        format!("grants[{index}]: tool '{name}': {reason}")
                    } else {
                        format!("grants[{index}]: {reason}")
                    })
                })?;
            if !grants.iter().any(|(_entry, existing)| existing == &grant) {
                grants.push((index, grant));
            }
        }
    }
    Ok(grants)
}

/// Writer for one profile's workspace `grants.toml`.
///
/// Callers serialize saves (see `GrantState`). The store remembers the
/// content it loaded or last saved and refuses to overwrite anything else.
#[derive(Debug)]
pub struct GrantStore {
    path: PathBuf,
    workspace_root: PathBuf,
    ylva_home: Option<PathBuf>,
    snapshot: Option<Vec<u8>>,
}

impl GrantStore {
    /// The grants file of `profile_name` in `workspace_root`.
    pub fn grants_path(workspace_root: &Path, profile_name: &str) -> PathBuf {
        workspace_root
            .join(YLVA_DIR_NAME)
            .join(crate::config::PROFILES_DIRECTORY_NAME)
            .join(profile_name)
            .join(GRANTS_FILE_NAME)
    }

    /// Read and validate the grants of `profile_name`. A missing file means
    /// no grants (there is no home fallback).
    pub fn load(
        workspace_root: &Path,
        profile_name: &str,
        ylva_home: Option<PathBuf>,
    ) -> Result<(GrantStore, Vec<Grant>), GrantStoreError> {
        let path = Self::grants_path(workspace_root, profile_name);
        let snapshot = read_optional(&path)?;
        let grants = match &snapshot {
            Some(bytes) => parse_grants(&String::from_utf8_lossy(bytes), &path)?,
            None => Vec::new(),
        };
        Ok((
            GrantStore {
                path,
                workspace_root: workspace_root.to_path_buf(),
                ylva_home,
                snapshot,
            },
            grants,
        ))
    }

    /// A store for saving only, without reading the file: used when loading
    /// is disabled for the invocation is *not* wanted, so this is for tests
    /// and tooling that start from a known empty state.
    pub fn without_existing_file(
        workspace_root: &Path,
        profile_name: &str,
        ylva_home: Option<PathBuf>,
    ) -> GrantStore {
        GrantStore {
            path: Self::grants_path(workspace_root, profile_name),
            workspace_root: workspace_root.to_path_buf(),
            ylva_home,
            snapshot: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The workspace `.ylva` directory a save would have to create, if it
    /// does not exist yet (creating it makes the directory a workspace).
    pub fn marker_to_create(&self) -> Option<PathBuf> {
        let marker = self.workspace_root.join(YLVA_DIR_NAME);
        (!marker.exists()).then_some(marker)
    }

    /// Why a persistent save is impossible, if so: the `.ylva` directory
    /// would be the Ylva home.
    pub fn refusal(&self) -> Option<GrantStoreError> {
        let marker = self.workspace_root.join(YLVA_DIR_NAME);
        let home = self.ylva_home.as_ref()?;
        let same = marker == *home
            || matches!(
                (std::fs::canonicalize(&marker), std::fs::canonicalize(home)),
                (Ok(marker), Ok(home)) if marker == home
            );
        same.then_some(GrantStoreError::YlvaHome { path: marker })
    }

    /// Accept the file as it is now as the content to build on, after the
    /// user reviewed an external edit. Grants found in it stay inactive in
    /// this run. Fails when the file cannot be read or is malformed.
    pub fn reload_snapshot(&mut self) -> Result<(), GrantStoreError> {
        let current = read_optional(&self.path)?;
        if let Some(bytes) = &current {
            parse_grants(&String::from_utf8_lossy(bytes), &self.path)?;
        }
        self.snapshot = current;
        Ok(())
    }

    /// Save `grant`: add its tool to the `[[grants]]` entry whose attributes
    /// are identical to the grant's, or append a new entry.
    pub fn save_grant(&mut self, grant: &Grant) -> Result<SaveOutcome, GrantStoreError> {
        if let Some(refusal) = self.refusal() {
            return Err(refusal);
        }
        let current = read_optional(&self.path)?;
        if current != self.snapshot {
            return Err(GrantStoreError::ExternalEdit {
                path: self.path.clone(),
            });
        }
        let existing_text = current
            .as_deref()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let existing_grants = parse_grants_with_origin(&existing_text, &self.path)?;
        if existing_grants
            .iter()
            .any(|(_index, existing)| existing == grant)
        {
            return Ok(SaveOutcome {
                path: self.path.clone(),
                marker_created: false,
                already_present: true,
                added_to_existing_entry: false,
            });
        }
        let malformed = |error: toml_edit::TomlError| GrantStoreError::Malformed {
            path: self.path.clone(),
            reason: error.to_string(),
        };
        let mut document: DocumentMut = existing_text.parse().map_err(malformed)?;
        let array = document
            .entry("grants")
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or_else(|| GrantStoreError::Malformed {
                path: self.path.clone(),
                reason: "`grants` must be an array of tables".to_string(),
            })?;
        let added_to_existing_entry = match merge_target_entry(array, &existing_grants, grant) {
            Some(index) => {
                let entry = array.get_mut(index).expect("index from the parsed entries");
                add_tool_to_entry(entry, grant);
                true
            }
            None => {
                array.push(new_entry(grant));
                false
            }
        };
        let serialized = document.to_string().into_bytes();

        let marker_created = self.marker_to_create().is_some();
        let publish = || -> io::Result<()> {
            create_private_dir_all(self.path.parent().unwrap_or_else(|| Path::new(".")))?;
            replace_file(&self.path, &serialized, existing_mode(&self.path))
        };
        match publish() {
            Ok(()) => {
                self.snapshot = Some(serialized);
                Ok(SaveOutcome {
                    path: self.path.clone(),
                    marker_created,
                    already_present: false,
                    added_to_existing_entry,
                })
            }
            Err(source) => {
                let published = std::fs::read(&self.path).ok().as_deref() == Some(&serialized);
                if published {
                    self.snapshot = Some(serialized);
                    Err(GrantStoreError::PossiblyPublished {
                        path: self.path.clone(),
                        source,
                    })
                } else {
                    Err(GrantStoreError::Write {
                        path: self.path.clone(),
                        marker_created: marker_created && !self.marker_to_create().is_some(),
                        source,
                    })
                }
            }
        }
    }
}

/// The `[[grants]]` entry a new `grant` belongs into: the first entry whose
/// stored attributes are identical (preferring one that already holds a list),
/// otherwise the first single-tool entry. `None` when a new entry is needed.
///
/// Only entries that expand to `grant`'s matcher kind and stored attributes
/// qualify; an entry whose rule merely *covers* the new grant is never
/// extended, and a path rule never merges into a command rule with the same
/// text.
fn merge_target_entry(
    entries: &ArrayOfTables,
    existing: &[(usize, Grant)],
    grant: &Grant,
) -> Option<usize> {
    let matches = |entry: &(usize, Grant)| entry_matches_grant(&entry.1, grant);
    let is_list = |entry: &(usize, Grant)| {
        entries
            .get(entry.0)
            .and_then(|table| table.get("tool"))
            .is_some_and(Item::is_array)
    };
    existing
        .iter()
        .filter(|entry| matches(entry))
        .find(|entry| is_list(entry))
        .or_else(|| existing.iter().find(|entry| matches(entry)))
        .map(|(index, _grant)| *index)
}

/// Whether a stored entry describes the same matcher kind and stored
/// attributes as `grant` (the rule text as stored, and the skill name).
fn entry_matches_grant(existing: &Grant, grant: &Grant) -> bool {
    existing.stored_name() == grant.stored_name()
        && existing.stored_rule() == grant.stored_rule()
        && std::mem::discriminant(&existing.matcher) == std::mem::discriminant(&grant.matcher)
}

/// A fresh `[[grants]]` entry for `grant`.
fn new_entry(grant: &Grant) -> Table {
    let mut entry = Table::new();
    entry["tool"] = value(grant.tool.name());
    if let Some(name) = grant.stored_name() {
        entry["name"] = value(name);
    }
    if let Some(rule) = grant.stored_rule() {
        entry["rule"] = value(rule);
    }
    entry
}

/// Add `grant`'s tool to the existing `entry`, keeping the entry's decor.
///
/// A scalar `tool` keeps its value decor (a same-line comment would be lost
/// otherwise), and an existing list is extended in place so its own style and
/// trailing comma survive.
fn add_tool_to_entry(entry: &mut Table, grant: &Grant) {
    let Some(existing) = entry.get_mut("tool") else {
        return;
    };
    if let Some(array) = existing.as_array_mut() {
        array.push(grant.tool.name());
        return;
    }
    let old_decor = existing
        .as_value()
        .map(|old| old.decor().clone())
        .unwrap_or_default();
    let mut array = Array::new();
    for name in existing
        .as_str()
        .into_iter()
        .chain(std::iter::once(grant.tool.name()))
    {
        array.push(name);
    }
    let mut replacement = Value::Array(array);
    *replacement.decor_mut() = old_decor;
    *existing = Item::Value(replacement);
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, GrantStoreError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(GrantStoreError::Unreadable {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Existing files keep their permissions; new files are owner-only.
fn existing_mode(path: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(path) {
            return metadata.permissions().mode() & 0o777;
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    NEW_FILE_MODE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(directory.path()).unwrap();
        (directory, root)
    }

    fn read_grant() -> Grant {
        Grant::from_stored(GrantTool::Read, None, Some("./src/main.rs")).unwrap()
    }

    /// Write `contents` as the profile's grants file and read it back.
    fn load_grants(root: &Path, contents: &str) -> Result<Vec<Grant>, GrantStoreError> {
        let path = GrantStore::grants_path(root, "default");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        GrantStore::load(root, "default", None).map(|(_store, grants)| grants)
    }

    fn malformed_reason(root: &Path, contents: &str) -> String {
        match load_grants(root, contents) {
            Err(GrantStoreError::Malformed { reason, .. }) => reason,
            other => panic!("expected a malformed file, got {other:?}"),
        }
    }

    #[test]
    fn missing_file_means_no_grants() {
        let (_directory, root) = workspace();
        let (_store, grants) = GrantStore::load(&root, "default", None).unwrap();
        assert!(grants.is_empty());
    }

    #[test]
    fn entries_are_loaded_and_validated() {
        let (_directory, root) = workspace();
        let path = GrantStore::grants_path(&root, "default");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "[[grants]]\ntool = \"read\"\nrule = \"./src/*\"\n\n[[grants]]\ntool = \"web_search\"\n\n\
             [[grants]]\ntool = \"load_skill\"\nname = \"x\"\nrule = \"./s/SKILL.md\"\n",
        )
        .unwrap();
        let (_store, grants) = GrantStore::load(&root, "default", None).unwrap();
        assert_eq!(grants.len(), 3);
        assert_eq!(grants[1].tool, GrantTool::WebSearch);
    }

    #[test]
    fn persisted_web_fetch_grants_accept_default_port_spellings_and_preserve_scope() {
        let (_directory, root) = workspace();
        for (rule, expected_rule, matching, different) in [
            (
                "http://example.com",
                "http://example.com",
                "http://example.com:80/page",
                "http://example.com:8080/page",
            ),
            (
                "http://example.com:80",
                "http://example.com",
                "http://example.com/page",
                "https://example.com/page",
            ),
            (
                "https://example.com",
                "https://example.com",
                "https://example.com:443/page",
                "https://example.com:8443/page",
            ),
            (
                "https://example.com:443",
                "https://example.com",
                "https://example.com/page",
                "https://example.org/page",
            ),
            (
                "https://example.com:8443",
                "https://example.com:8443",
                "https://example.com:8443/page",
                "https://example.com/page",
            ),
        ] {
            let contents = format!("[[grants]]\ntool = \"web_fetch\"\nrule = \"{rule}\"\n");
            let grants = load_grants(&root, &contents).unwrap();
            assert_eq!(grants.len(), 1, "{rule}");
            assert_eq!(grants[0].tool, GrantTool::WebFetch);
            assert_eq!(
                grants[0].stored_rule().as_deref(),
                Some(expected_rule),
                "{rule}"
            );
            for (url, expected) in [(matching, true), (different, false)] {
                let subject = crate::grants::GrantSubject::Origin(
                    crate::grants::OriginRule::origin_of(url).unwrap(),
                );
                assert_eq!(
                    grants[0].covers(&subject, &root),
                    expected,
                    "{rule} vs {url}"
                );
            }
        }
    }

    #[test]
    fn a_tool_list_entry_expands_to_one_grant_per_tool_in_written_order() {
        let (_directory, root) = workspace();
        let grants = load_grants(
            &root,
            "[[grants]]\ntool = [\"read\", \"edit\", \"search\"]\nrule = \"./tools/sync.sh\"\n\n\
             [[grants]]\ntool = \"read\"\nrule = \"./other.sh\"\n",
        )
        .unwrap();
        let tools: Vec<GrantTool> = grants.iter().map(|grant| grant.tool).collect();
        assert_eq!(
            tools,
            vec![
                GrantTool::Read,
                GrantTool::Edit,
                GrantTool::Search,
                GrantTool::Read
            ]
        );
        assert_eq!(grants[0].stored_rule().as_deref(), Some("./tools/sync.sh"));
        assert_eq!(grants[2].stored_rule().as_deref(), Some("./tools/sync.sh"));
        assert_eq!(grants[3].stored_rule().as_deref(), Some("./other.sh"));
    }

    #[test]
    fn placeholder_rules_load_save_and_cover_matching_commands() {
        let (_directory, root) = workspace();
        let grants = load_grants(
            &root,
            "[[grants]]\ntool = \"bash\"\nrule = \"bd update ? --claim\"\n\n\
             [[grants]]\ntool = \"bash\"\nrule = \"git log '~/x'\"\n\n\
             [[grants]]\ntool = \"bash\"\nrule = \"grep '$VAR' file\"\n",
        )
        .unwrap();
        assert_eq!(grants.len(), 3);
        for grant in &grants {
            assert_eq!(grant.tool, GrantTool::Bash);
        }
        assert_eq!(
            grants[0].stored_rule().as_deref(),
            Some("bd update ? --claim")
        );
        let command = |words: &[(&str, bool)]| {
            crate::grants::GrantSubject::Command(crate::grants::CommandSubject {
                tokens: words
                    .iter()
                    .map(|(word, quoted)| crate::grants::CommandToken::new(*word, *quoted))
                    .collect(),
                launch_directory: root.clone(),
                launch_directory_is_current: true,
                has_variable_assignment_prefix: false,
            })
        };
        assert!(grants[0].covers(
            &command(&[
                ("bd", false),
                ("update", false),
                ("ISSUE_ID", false),
                ("--claim", false)
            ]),
            &root
        ));
        assert!(!grants[0].covers(
            &command(&[("bd", false), ("update", false), ("--claim", false)]),
            &root
        ));
        // `git log '~/x'` is a quoted literal rule; a quoted literal argument
        // matches it.
        assert!(grants[1].covers(
            &command(&[("git", false), ("log", false), ("~/x", true)]),
            &root
        ));
        // `grep '$VAR' file` is a quoted literal rule for a quoted literal
        // argument.
        assert!(grants[2].covers(
            &command(&[("grep", false), ("$VAR", true), ("file", false)]),
            &root
        ));
        assert!(!grants[2].covers(
            &command(&[("grep", false), ("$VAR", false), ("file", false)]),
            &root
        ));

        let (_save_directory, save_root) = workspace();
        let (mut store, _grants) = GrantStore::load(&save_root, "default", None).unwrap();
        store.save_grant(&grants[0]).unwrap();
        let saved = std::fs::read_to_string(store.path()).unwrap();
        assert!(saved.contains("rule = \"bd update ? --claim\""), "{saved}");
        let (_, reloaded) = GrantStore::load(&save_root, "default", None).unwrap();
        assert_eq!(
            reloaded,
            vec![grants[0].clone()],
            "the saved placeholder rule loads back unchanged"
        );
    }

    #[test]
    fn malformed_or_dynamic_placeholder_rules_are_rejected_when_loaded() {
        let (_directory, root) = workspace();
        for rule in [
            "bd update ?? --claim",
            "bd update ?x --claim",
            "? update --claim",
            "bd update ? $VAR",
            "bd update ? *.md",
            "bd update ? {a,b}",
            "rm ?",
            "python3 ?",
        ] {
            let contents = format!("[[grants]]\ntool = \"bash\"\nrule = \"{rule}\"\n");
            let error = load_grants(&root, &contents).unwrap_err();
            assert!(
                matches!(error, GrantStoreError::Malformed { .. }),
                "{rule:?}: {error}"
            );
        }
    }

    #[test]
    fn a_one_element_list_loads_like_a_scalar() {
        let (_directory, root) = workspace();
        let listed = load_grants(&root, "[[grants]]\ntool = [\"read\"]\nrule = \"./a\"\n").unwrap();
        let (_directory, scalar_root) = workspace();
        let scalar = load_grants(
            &scalar_root,
            "[[grants]]\ntool = \"read\"\nrule = \"./a\"\n",
        )
        .unwrap();
        assert_eq!(listed, scalar);
    }

    #[test]
    fn identical_grants_from_several_entries_collapse_to_one() {
        let (_directory, root) = workspace();
        let grants = load_grants(
            &root,
            "[[grants]]\ntool = [\"read\", \"edit\"]\nrule = \"./a\"\n\n\
             [[grants]]\ntool = \"read\"\nrule = \"./a\"\n",
        )
        .unwrap();
        assert_eq!(grants.len(), 2);
        assert_eq!(grants[0].tool, GrantTool::Read);
        assert_eq!(grants[1].tool, GrantTool::Edit);
    }

    #[test]
    fn tool_list_errors_name_the_entry_and_the_offending_tool() {
        let (_directory, root) = workspace();
        assert_eq!(
            malformed_reason(&root, "[[grants]]\ntool = []\nrule = \"./a\"\n"),
            "grants[0]: 'tool' must name at least one tool"
        );
        assert_eq!(
            malformed_reason(
                &root,
                "[[grants]]\ntool = \"web_search\"\n\n[[grants]]\ntool = [\"read\", \"read\"]\n"
            ),
            "grants[1]: 'tool' names 'read' twice"
        );
        assert_eq!(
            malformed_reason(
                &root,
                "[[grants]]\ntool = [\"read\", \"nope\"]\nrule = \"./a\"\n"
            ),
            "grants[0]: unknown tool 'nope'"
        );
        let mixed = malformed_reason(
            &root,
            "[[grants]]\ntool = [\"read\", \"load_skill\"]\nrule = \"./a\"\n",
        );
        assert_eq!(
            mixed,
            "grants[0]: tool 'load_skill': a 'load_skill' grant requires 'name'"
        );
        let surplus = malformed_reason(
            &root,
            "[[grants]]\ntool = [\"read\", \"web_fetch\"]\nrule = \"./a\"\n",
        );
        assert!(surplus.contains("tool 'web_fetch'"), "{surplus}");
    }

    #[test]
    fn malformed_files_are_rejected_with_a_clear_error() {
        let (_directory, root) = workspace();
        let path = GrantStore::grants_path(&root, "default");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for contents in [
            "not toml [",
            "[[grants]]\ntool = \"nope\"\nrule = \"x\"\n",
            "[[grants]]\ntool = \"read\"\n",
            "[[grants]]\ntool = \"read\"\nrule = \"**\"\n",
            "[[grants]]\ntool = \"read\"\nrule = \"./a\"\nextra = 1\n",
            "[[grants]]\ntool = \"web_search\"\nrule = \"x\"\n",
            "[[grants]]\ntool = \"load_skill\"\nrule = \"./a\"\n",
            "[[grants]]\ntool = \"bash\"\nrule = \"python3 -c x\"\n",
            "version = 1\n",
            "[[grants]]\ntool = []\nrule = \"./a\"\n",
            "[[grants]]\ntool = [\"read\", \"read\"]\nrule = \"./a\"\n",
            "[[grants]]\ntool = [\"read\", \"web_search\"]\nrule = \"./a\"\n",
            "[[grants]]\ntool = [\"read\", \"load_skill\"]\nrule = \"./a\"\n",
            "[[grants]]\ntool = 5\nrule = \"./a\"\n",
            "[[grants]]\ntool = [1]\nrule = \"./a\"\n",
        ] {
            std::fs::write(&path, contents).unwrap();
            let error = GrantStore::load(&root, "default", None).unwrap_err();
            assert!(
                matches!(error, GrantStoreError::Malformed { .. }),
                "{contents:?}: {error}"
            );
        }
    }

    #[test]
    fn save_grant_creates_a_private_file_and_marker() {
        let (_directory, root) = workspace();
        let (mut store, _grants) = GrantStore::load(&root, "default", None).unwrap();
        assert!(store.marker_to_create().is_some());
        let outcome = store.save_grant(&read_grant()).unwrap();
        assert!(outcome.marker_created);
        let contents = std::fs::read_to_string(store.path()).unwrap();
        assert!(contents.contains("tool = \"read\""));
        assert!(contents.contains("rule = \"./src/main.rs\""));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let (_store, grants) = GrantStore::load(&root, "default", None).unwrap();
        assert_eq!(grants, vec![read_grant()]);
    }

    #[test]
    fn save_grant_preserves_comments_unrelated_entries_and_permissions() {
        let (_directory, root) = workspace();
        let path = GrantStore::grants_path(&root, "default");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "# my notes\n[[grants]]\ntool = \"web_search\" # trailing\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        let (mut store, _grants) = GrantStore::load(&root, "default", None).unwrap();
        let outcome = store.save_grant(&read_grant()).unwrap();
        assert!(!outcome.marker_created);
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.starts_with("# my notes\n[[grants]]\ntool = \"web_search\" # trailing\n"));
        assert!(contents.contains("rule = \"./src/main.rs\""));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o640
            );
        }
    }

    #[test]
    fn save_grant_is_idempotent_for_an_identical_entry() {
        let (_directory, root) = workspace();
        let (mut store, _grants) = GrantStore::load(&root, "default", None).unwrap();
        store.save_grant(&read_grant()).unwrap();
        let outcome = store.save_grant(&read_grant()).unwrap();
        assert!(outcome.already_present);
        let contents = std::fs::read_to_string(store.path()).unwrap();
        assert_eq!(contents.matches("[[grants]]").count(), 1);
    }

    #[test]
    fn external_edits_are_never_overwritten() {
        let (_directory, root) = workspace();
        let (mut store, _grants) = GrantStore::load(&root, "default", None).unwrap();
        store.save_grant(&read_grant()).unwrap();
        let edited = "# edited\n".to_string() + &std::fs::read_to_string(store.path()).unwrap();
        std::fs::write(store.path(), &edited).unwrap();
        let error = store
            .save_grant(&Grant::from_stored(GrantTool::WebSearch, None, None).unwrap())
            .unwrap_err();
        assert!(
            matches!(error, GrantStoreError::ExternalEdit { .. }),
            "{error}"
        );
        assert_eq!(std::fs::read_to_string(store.path()).unwrap(), edited);
    }

    #[test]
    fn reloading_the_snapshot_accepts_a_reviewed_edit_and_keeps_it() {
        let (_directory, root) = workspace();
        let (mut store, _grants) = GrantStore::load(&root, "default", None).unwrap();
        store.save_grant(&read_grant()).unwrap();
        let edited = "# edited\n".to_string() + &std::fs::read_to_string(store.path()).unwrap();
        std::fs::write(store.path(), &edited).unwrap();
        store.reload_snapshot().unwrap();
        store
            .save_grant(&Grant::from_stored(GrantTool::WebSearch, None, None).unwrap())
            .unwrap();
        let saved = std::fs::read_to_string(store.path()).unwrap();
        assert!(saved.starts_with("# edited"), "{saved}");
        assert!(saved.contains("web_search"), "{saved}");
        std::fs::write(store.path(), "grants = 1").unwrap();
        assert!(store.reload_snapshot().is_err());
    }

    #[test]
    fn file_created_behind_the_stores_back_is_an_external_edit() {
        let (_directory, root) = workspace();
        let (mut store, _grants) = GrantStore::load(&root, "default", None).unwrap();
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(store.path(), "").unwrap();
        assert!(matches!(
            store.save_grant(&read_grant()),
            Err(GrantStoreError::ExternalEdit { .. })
        ));
    }

    #[test]
    fn saving_into_the_ylva_home_is_refused() {
        let (_directory, root) = workspace();
        let home = root.join(YLVA_DIR_NAME);
        let (mut store, _grants) = GrantStore::load(&root, "default", Some(home)).unwrap();
        assert!(matches!(
            store.save_grant(&read_grant()),
            Err(GrantStoreError::YlvaHome { .. })
        ));
        assert!(!root.join(YLVA_DIR_NAME).exists());
    }

    #[test]
    fn malformed_existing_file_blocks_saving() {
        let (_directory, root) = workspace();
        let path = GrantStore::grants_path(&root, "default");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "broken [").unwrap();
        assert!(GrantStore::load(&root, "default", None).is_err());
    }

    /// Load a store over `contents`, save `grant` and return the outcome and
    /// the file as it is afterwards.
    fn save_into(root: &Path, contents: &str, grant: &Grant) -> (SaveOutcome, String) {
        let path = GrantStore::grants_path(root, "default");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        let (mut store, _grants) = GrantStore::load(root, "default", None).unwrap();
        let outcome = store.save_grant(grant).unwrap();
        (outcome, std::fs::read_to_string(&path).unwrap())
    }

    fn grant(tool: GrantTool, rule: &str) -> Grant {
        Grant::from_stored(tool, None, Some(rule)).unwrap()
    }

    #[test]
    fn saving_a_grant_of_the_same_rule_extends_the_existing_entry() {
        let (_directory, root) = workspace();
        let (outcome, contents) = save_into(
            &root,
            "[[grants]]\ntool = \"read\"\nrule = \"./src/main.rs\"\n",
            &grant(GrantTool::Edit, "./src/main.rs"),
        );
        assert!(outcome.added_to_existing_entry);
        assert!(!outcome.already_present);
        assert_eq!(
            contents,
            "[[grants]]\ntool = [\"read\", \"edit\"]\nrule = \"./src/main.rs\"\n"
        );
    }

    #[test]
    fn saving_prefers_an_existing_list_entry_over_a_single_tool_entry() {
        let (_directory, root) = workspace();
        let (_outcome, contents) = save_into(
            &root,
            "[[grants]]\ntool = \"read\"\nrule = \"./a\"\n\n\
             [[grants]]\ntool = [\"read\", \"search\"]\nrule = \"./a\"\n",
            &grant(GrantTool::Edit, "./a"),
        );
        assert_eq!(
            contents,
            "[[grants]]\ntool = \"read\"\nrule = \"./a\"\n\n\
             [[grants]]\ntool = [\"read\", \"search\", \"edit\"]\nrule = \"./a\"\n"
        );
    }

    #[test]
    fn saving_a_covered_tool_changes_nothing() {
        let (_directory, root) = workspace();
        let contents = "[[grants]]\ntool = [\"read\", \"edit\"]\nrule = \"./a\"\n";
        let (outcome, saved) = save_into(&root, contents, &grant(GrantTool::Read, "./a"));
        assert!(outcome.already_present);
        assert!(!outcome.added_to_existing_entry);
        assert_eq!(saved, contents);
    }

    #[test]
    fn a_wider_or_narrower_rule_appends_a_new_entry() {
        let (_directory, root) = workspace();
        for other in ["./src/**/*", "./src/main.rs"] {
            let (outcome, contents) = save_into(
                &root,
                "[[grants]]\ntool = \"read\"\nrule = \"./*\"\n",
                &grant(GrantTool::Read, other),
            );
            assert!(!outcome.added_to_existing_entry);
            assert_eq!(contents.matches("[[grants]]").count(), 2, "{contents}");
            assert!(
                contents.contains(&format!("rule = \"{other}\"")),
                "{contents}"
            );
        }
    }

    #[test]
    fn a_command_rule_never_merges_with_a_path_rule_of_the_same_text() {
        let (_directory, root) = workspace();
        let (outcome, contents) = save_into(
            &root,
            "[[grants]]\ntool = \"bash\"\nrule = \"./a\"\n",
            &grant(GrantTool::Read, "./a"),
        );
        assert!(!outcome.added_to_existing_entry);
        assert_eq!(contents.matches("[[grants]]").count(), 2, "{contents}");
    }

    #[test]
    fn merging_keeps_comments_and_the_entry_style() {
        let (_directory, root) = workspace();
        let (outcome, contents) = save_into(
            &root,
            "# my notes\n[[grants]]\ntool = \"web_search\" # untouched\n\n\
             # above the entry\n[[grants]]\ntool = \"read\" # same line\nrule = \"./a\"\n",
            &grant(GrantTool::Edit, "./a"),
        );
        assert!(outcome.added_to_existing_entry, "{contents}");
        assert!(
            contents.contains("# above the entry\n[[grants]]"),
            "{contents}"
        );
        assert!(
            contents.contains("tool = [\"read\", \"edit\"] # same line"),
            "{contents}"
        );
        assert!(
            contents.starts_with("# my notes\n[[grants]]\ntool = \"web_search\" # untouched\n"),
            "{contents}"
        );
    }

    #[test]
    fn merging_keeps_the_style_of_an_existing_list() {
        let (_directory, root) = workspace();
        let (outcome, contents) = save_into(
            &root,
            "[[grants]]\ntool = [ \"read\", \"search\", ]\nrule = \"./a\"\n",
            &grant(GrantTool::Edit, "./a"),
        );
        assert!(outcome.added_to_existing_entry, "{contents}");
        assert_eq!(
            contents,
            "[[grants]]\ntool = [ \"read\", \"search\", \"edit\", ]\nrule = \"./a\"\n"
        );
    }

    #[test]
    fn saving_against_inline_table_grants_is_refused() {
        let (_directory, root) = workspace();
        let path = GrantStore::grants_path(&root, "default");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "grants = [{ tool = \"read\", rule = \"./a\" }]\n").unwrap();
        let (mut store, grants) = GrantStore::load(&root, "default", None).unwrap();
        assert_eq!(grants.len(), 1);
        let error = store
            .save_grant(&grant(GrantTool::Edit, "./a"))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("`grants` must be an array of tables"),
            "{error}"
        );
    }
}
