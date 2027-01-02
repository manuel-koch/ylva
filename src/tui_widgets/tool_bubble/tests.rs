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
fn tool_bubble_abbreviates_only_declared_home_path_attributes() {
    use crate::tui_reducer_state::ResultSection;

    let home = dirs::home_dir().expect("home directory");
    let home_path = home.join("ylva-render-test/file.rs").display().to_string();
    let sibling_path = format!("{}-backup/file.rs", home.display());
    for (path, expected_path) in [
        (home.display().to_string(), "~".to_string()),
        (home_path.clone(), "~/ylva-render-test/file.rs".to_string()),
        (sibling_path.clone(), sibling_path),
        (
            "relative/file.rs".to_string(),
            "relative/file.rs".to_string(),
        ),
    ] {
        for primary in [true, false] {
            for declared in [true, false] {
                let expected = if declared { &expected_path } else { &path };
                let mut title_arguments = vec![("path".into(), serde_json::json!(path))];
                if !primary {
                    title_arguments.insert(0, ("pattern".into(), serde_json::json!("needle")));
                }
                title_arguments.push(("label".into(), serde_json::json!(home_path)));
                let state = ToolCallState::Done {
                    duration_available: true,
                    arguments: serde_json::json!({"path": path, "label": home_path}),
                    title_arguments,
                    content_sections: vec![],
                    result_section: ResultSection::plain(""),
                    summary: vec![
                        ("path".into(), path.clone()),
                        ("label".into(), home_path.clone()),
                    ],
                    duration: std::time::Duration::ZERO,
                };
                for collapsed in [true, false] {
                    let mut lines = vec![];
                    append_tool_bubble_lines(
                        &mut lines,
                        ToolBubbleArgs {
                            id: uuid::Uuid::new_v4(),
                            name: "read",
                            state: &state,
                            collapsed,
                            spinner_frame: 0,
                            elapsed_seconds: None,
                            display_title_override: None,
                            subtype_argument: None,
                            path_like_arguments: if declared { &["path"] } else { &[] },
                            user_abortable: false,
                            abort_button_enabled: false,
                        },
                        &mut vec![],
                        1024,
                    );
                    let rendered = lines
                        .iter()
                        .flat_map(|line| &line.spans)
                        .map(|span| span.content.as_ref())
                        .collect::<String>();
                    if collapsed {
                        assert!(!rendered.contains("path="), "{rendered}");
                        assert!(!rendered.contains("label="), "{rendered}");
                        let invocation = if primary {
                            format!("Read {expected} {home_path}")
                        } else {
                            format!("Read needle {home_path}")
                        };
                        assert!(rendered.contains(&invocation), "{rendered}");
                        continue;
                    }
                    assert!(rendered.contains(&format!("path={expected}")), "{rendered}");
                    assert!(
                        rendered.contains(&format!("label={home_path}")),
                        "{rendered}"
                    );
                    let argument_line = if primary {
                        expected.to_string()
                    } else {
                        format!("path={expected}")
                    };
                    assert!(
                        lines.iter().any(|line| {
                            let text = line
                                .spans
                                .iter()
                                .map(|span| span.content.as_ref())
                                .collect::<String>();
                            text.trim_end().ends_with(&argument_line)
                        }),
                        "{rendered}"
                    );
                }
            }
        }
    }
}

#[test]
fn skill_source_uses_home_label_without_rewriting_instructions() {
    use crate::agent::tools::{ContentSection, Section};
    use crate::tui_reducer_state::ResultSection;

    let source = dirs::home_dir()
        .expect("home directory")
        .join(".agents/skills/example/SKILL.md")
        .display()
        .to_string();
    let instructions = format!("Keep this absolute reference: {source}");
    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({"name": "example"}),
        title_arguments: vec![("name".into(), serde_json::json!("example"))],
        result_section: ResultSection::plain(instructions.clone()),
        summary: vec![],
        duration: std::time::Duration::ZERO,
        content_sections: vec![
            Section::Content(ContentSection {
                label: Some("Source".into()),
                content: source,
                file_extension: None,
                line_number_offset: None,
            }),
            Section::Content(ContentSection {
                label: Some("Skill instructions".into()),
                content: instructions.clone(),
                file_extension: Some("md".into()),
                line_number_offset: None,
            }),
        ],
    };
    let mut lines = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "load_skill",
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut vec![],
        1024,
    );
    let rendered = lines
        .iter()
        .flat_map(|line| &line.spans)
        .map(|span| span.content.as_ref())
        .collect::<String>();
    assert!(rendered.contains("~/.agents/skills/example/SKILL.md"));
    assert!(rendered.contains(&instructions), "{rendered}");
}

#[test]
fn load_skill_bubble_keeps_name_primary_and_source_in_expanded_body() {
    use crate::agent::tools::{load_skill::LoadSkillTool, Tool};
    use crate::skills::policy::{loader_context, CallableSkills};
    use std::sync::{Arc, RwLock};

    crate::test_support::run_locked(async {
        let directory = tempfile::tempdir().unwrap();
        let source_directory = directory.path().join(".ylva/skills/unslop");
        std::fs::create_dir_all(&source_directory).unwrap();
        let source = source_directory.join("SKILL.md");
        std::fs::write(
            &source,
            "---\nname: unslop\ndescription: Improve prose\n---\nSkill body",
        )
        .unwrap();
        let snapshot =
            crate::skills::SkillCatalog::discover(None, directory.path(), None, None).unwrap();
        let profile = crate::ProfileConfig::default();
        let sandbox = Arc::new(RwLock::new(crate::Sandbox::with_root(
            directory.path().to_owned(),
        )));
        let callable = CallableSkills::resolve(
            &snapshot,
            &profile,
            "default",
            &[LoadSkillTool::NAME.into()],
            false,
            sandbox.clone(),
        )
        .unwrap();
        let tool = LoadSkillTool::new(
            Arc::new(callable),
            loader_context(sandbox, &profile, "default").expect("valid sandbox fixture"),
        );
        let arguments = serde_json::json!({"name": "unslop"});
        let result = tool
            .create_call(uuid::Uuid::new_v4(), arguments.clone())
            .run(tokio_util::sync::CancellationToken::new())
            .await
            .unwrap();
        let canonical_source = source
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(result.metadata().unwrap()["name"], "unslop");
        assert!(result
            .metadata_schema()
            .unwrap()
            .pointer("/properties/name")
            .is_some());
        let legacy_sections = result
            .content_sections()
            .into_iter()
            .filter(|section| {
                !matches!(section, crate::agent::tools::Section::Content(content)
                    if content.label.as_deref() == Some("Source"))
            })
            .collect::<Vec<_>>();
        let legacy_summary = vec![
            ("name".to_string(), "unslop".to_string()),
            ("source".to_string(), canonical_source.clone()),
        ];
        for (summary, content_sections, metadata) in [
            (
                result.display_summary(),
                result.content_sections(),
                result.metadata(),
            ),
            (
                legacy_summary.clone(),
                legacy_sections.clone(),
                result.metadata(),
            ),
            (legacy_summary, legacy_sections, None),
        ] {
            let call_id = uuid::Uuid::new_v4();
            let messages = vec![
                crate::agent::Message::Assistant {
                    content: String::new(),
                    status: crate::agent::AssistantStatus::Complete,
                    tool_calls: vec![crate::agent::ToolCallRequest {
                        id: call_id,
                        name: LoadSkillTool::NAME.into(),
                        arguments: arguments.clone(),
                        persisted_title_arguments: tool.non_default_redacted_arguments(&arguments),
                    }],
                },
                crate::agent::Message::ToolResult {
                    value: crate::agent::ToolResult {
                        id: call_id,
                        name: LoadSkillTool::NAME.into(),
                        result: result.text(),
                        attachments: vec![],
                        result_section_id: None,
                        result_metadata: metadata,
                        result_metadata_schema: None,
                        summary,
                        content_sections,
                        duration: std::time::Duration::ZERO,
                        duration_measured: false,
                    },
                },
            ];
            let persisted = serde_json::to_value(&messages).unwrap();
            let entries = crate::tui_reducer_state::project_messages(&messages);
            assert_eq!(serde_json::to_value(&messages).unwrap(), persisted);
            let crate::tui_reducer_state::ChatEntry::ToolBubble { state, .. } = &entries[0] else {
                panic!("expected replayed skill bubble");
            };
            for collapsed in [true, false] {
                let mut lines = vec![];
                append_tool_bubble_lines(
                    &mut lines,
                    ToolBubbleArgs {
                        id: uuid::Uuid::new_v4(),
                        name: LoadSkillTool::NAME,
                        state,
                        collapsed,
                        spinner_frame: 0,
                        elapsed_seconds: None,
                        display_title_override: None,
                        subtype_argument: None,
                        path_like_arguments: &[],
                        user_abortable: false,
                        abort_button_enabled: false,
                    },
                    &mut vec![],
                    512,
                );
                let title = lines[0]
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>();
                let expected_title = if collapsed {
                    "▶ Load Skill unslop"
                } else {
                    "▼ Load Skill"
                };
                assert!(title.contains(expected_title), "{title}");
                assert!(!title.contains("0.000s"), "{title}");
                assert!(!title.contains(&canonical_source), "{title}");
                assert!(!title.contains("name="), "{title}");
                let body = lines[1..]
                    .iter()
                    .flat_map(|line| &line.spans)
                    .map(|span| span.content.as_ref())
                    .collect::<String>();
                if collapsed {
                    assert!(body.is_empty(), "{body}");
                } else {
                    assert_eq!(body.matches("Source:").count(), 1, "{body}");
                    assert!(body.contains(&canonical_source), "{body}");
                    assert!(body.contains("Skill instructions:"), "{body}");
                    assert!(body.contains("Skill body"), "{body}");
                }
            }
        }
    });
}

#[test]
fn split_tool_layout_preserves_chrome_body_and_hit_ranges() {
    use crate::agent::tools::{ContentSection, Section};
    use crate::tui_reducer_state::ResultSection;

    let content_sections = vec![Section::Content(ContentSection {
        label: Some("Command".to_string()),
        content: "first command\nsecond command".to_string(),
        file_extension: None,
        line_number_offset: None,
    })];
    let title_arguments = vec![
        (
            "command".to_string(),
            serde_json::json!("first command\nsecond command"),
        ),
        (
            "label".to_string(),
            serde_json::json!("first label\nsecond label"),
        ),
    ];
    let states = [
        ToolCallState::Pending {
            arguments: serde_json::json!({}),
            content_sections: content_sections.clone(),
            title_arguments: title_arguments.clone(),
        },
        ToolCallState::Running {
            arguments: serde_json::json!({}),
            content_sections: content_sections.clone(),
            title_arguments: title_arguments.clone(),
            progress_arguments: vec![],
        },
        ToolCallState::Done {
            duration_available: true,
            arguments: serde_json::json!({}),
            content_sections: content_sections.clone(),
            title_arguments: title_arguments.clone(),
            result_section: ResultSection::plain("plain output"),
            summary: vec![],
            duration: std::time::Duration::from_millis(50),
        },
        ToolCallState::Error {
            duration_available: false,
            content_sections: content_sections.clone(),
            title_arguments: title_arguments.clone(),
            error: "tool execution failed".to_string(),
            duration: std::time::Duration::from_millis(50),
        },
        ToolCallState::Denied {
            arguments: serde_json::json!({}),
            content_sections,
            title_arguments,
            error: "approval denied".to_string(),
        },
        ToolCallState::Killed,
    ];
    for state in &states {
        for collapsed in [true, false] {
            for width in [20, 80] {
                let bubble = ToolBubbleArgs {
                    id: uuid::Uuid::new_v4(),
                    name: "bash",
                    state,
                    collapsed,
                    spinner_frame: 0,
                    elapsed_seconds: None,
                    display_title_override: None,
                    subtype_argument: None,
                    path_like_arguments: &[],
                    user_abortable: false,
                    abort_button_enabled: false,
                };
                let mut complete = vec![Line::from("preceding entry")];
                let mut hit_ranges = vec![];
                let body_start =
                    append_tool_layout(&mut complete, bubble, &mut hit_ranges, width, false);
                assert_eq!(hit_ranges, vec![(1, complete.len() - 1, bubble.id)]);

                let mut chrome = vec![Line::from("preceding entry")];
                let mut chrome_hit_ranges = vec![];
                let chrome_end =
                    append_tool_layout(&mut chrome, bubble, &mut chrome_hit_ranges, width, true);
                assert_eq!(body_start, chrome_end);
                assert_eq!(&complete[..body_start], &chrome);
                assert!(chrome_hit_ranges.is_empty());
                if matches!(
                    state,
                    ToolCallState::Error { .. } | ToolCallState::Denied { .. }
                ) {
                    let diagnostic = if matches!(state, ToolCallState::Error { .. }) {
                        "tool execution failed"
                    } else {
                        "approval denied"
                    };
                    let chrome_text = chrome
                        .iter()
                        .flat_map(|line| &line.spans)
                        .filter(|span| span.style.fg == Some(crate::theme::error_color()))
                        .map(|span| span.content.trim())
                        .collect::<Vec<_>>()
                        .join(" ");
                    assert!(chrome_text.contains(diagnostic));
                }

                let style = BubbleStyle::new(tool_bubble_border_color());
                let mut parts = vec![Line::from("preceding entry")];
                let extra_sections = title::append_tool_chrome(&mut parts, bubble, &style, width);
                body::append_tool_body(&mut parts, bubble, &style, &extra_sections, width);
                assert_eq!(complete, parts);
                if collapsed || matches!(state, ToolCallState::Killed) {
                    assert_eq!(complete.len(), body_start);
                } else {
                    let body_text = complete[body_start..]
                        .iter()
                        .flat_map(|line| &line.spans)
                        .map(|span| span.content.as_ref())
                        .collect::<String>();
                    assert_eq!(body_text.matches("first command").count(), 1);
                    assert_eq!(body_text.matches("first label").count(), 1);
                    let merged = bubble.content_sections(&extra_sections);
                    let labels = merged
                        .iter()
                        .map(|section| match section {
                            Section::Content(content) => content.label.as_deref().unwrap(),
                            _ => panic!("expected content sections"),
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(labels, ["Command", "label"]);
                }
            }
        }
    }
}

#[test]
fn tool_bubble_renders_markdown_content_section_as_prose_not_code() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::agent::tools::{ContentSection, Section};
    use crate::tui_reducer_state::{ResultSection, ToolCallState};

    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({"task": "# Investigate the bug"}),
        result_section: ResultSection::plain("ok"),
        content_sections: vec![Section::Content(ContentSection {
            label: Some("Task".to_string()),
            content: "# Investigate the bug\n\n- check logs\n- reproduce it".to_string(),
            file_extension: Some("md".to_string()),
            line_number_offset: None,
        })],
        summary: vec![],
        duration: std::time::Duration::ZERO,
        title_arguments: vec![],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "spawn_subagent",
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );

    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();

    // Markdown list rendering turns `- item` into a bullet-prefixed line
    // (`• item`); the syntect code-highlighting path would never do
    // this — it passes raw text through verbatim with a line-number-style
    // gutter instead. Bullet rendering is therefore proof the markdown
    // path (not the code path) handled this section.
    assert!(
        rendered.contains("Investigate the bug"),
        "expected heading text in rendered bubble, got: {rendered:?}"
    );
    assert!(
        rendered.contains('•'),
        "expected markdown bullet rendering, got: {rendered:?}"
    );
    assert!(
        rendered.contains("check logs") && rendered.contains("reproduce it"),
        "expected bullet items in rendered bubble, got: {rendered:?}"
    );
}

#[test]
fn tool_bubble_renders_execution_error_content_literally() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::agent::tools::{ContentSection, Section};
    use crate::tui_reducer_state::{ResultSection, ToolCallState};

    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({}),
        result_section: ResultSection::plain(""),
        content_sections: vec![Section::Content(ContentSection {
            label: Some("Error".to_string()),
            content: "unknown engine: local-discovery_".to_string(),
            file_extension: None,
            line_number_offset: None,
        })],
        summary: vec![],
        duration: std::time::Duration::ZERO,
        title_arguments: vec![],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "spawn_subagent",
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );

    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        rendered.contains("unknown engine: local-discovery_"),
        "execution diagnostic should remain literal, got: {rendered:?}"
    );
    assert!(
        !rendered.contains("local-discovery _"),
        "execution diagnostic should not be reformatted as Markdown, got: {rendered:?}"
    );
}

#[test]
fn bash_exit_error_collapsed_shows_header_only_and_expanded_output_is_neutral() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::agent::tools::{ContentSection, Section};
    use crate::tui_reducer_state::ToolCallState;

    let state = ToolCallState::Error {
        duration_available: false,
        error: "Tool 'bash' failed: command exited with code 1".to_string(),
        title_arguments: vec![],
        duration: std::time::Duration::ZERO,
        content_sections: vec![Section::Content(ContentSection {
            label: Some("Output".to_string()),
            content: "bash_output_marker".to_string(),
            file_extension: None,
            line_number_offset: None,
        })],
    };
    let render = |collapsed: bool| {
        let mut lines: Vec<Line<'static>> = vec![];
        let mut bubble_title_rows = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "bash",
                state: &state,
                collapsed,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut bubble_title_rows,
            80,
        );
        lines
    };
    let text_of = |lines: &[Line<'static>]| -> String {
        lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .map(|span| span.content.as_ref())
            .collect()
    };

    let collapsed = render(true);
    let collapsed_text = text_of(&collapsed);
    assert!(
        collapsed_text.contains("command exited with code 1"),
        "collapsed bubble must show the header, got: {collapsed_text:?}"
    );
    assert!(
        !collapsed_text.contains("bash_output_marker"),
        "collapsed bubble must hide the output, got: {collapsed_text:?}"
    );

    let expanded = render(false);
    let expanded_text = text_of(&expanded);
    assert!(
        expanded_text.contains("bash_output_marker"),
        "expanded bubble must show the output, got: {expanded_text:?}"
    );
    let output_in_error_color = expanded
        .iter()
        .flat_map(|line| line.spans.iter())
        .any(|span| {
            span.content.contains("bash_output_marker")
                && span.style.fg == Some(crate::theme::error_color())
        });
    assert!(
        !output_in_error_color,
        "output must not be rendered in the error color"
    );
}

#[test]
fn edit_error_bubble_collapsed_shows_error_only_and_expanded_shows_searched_text() {
    // An `edit` call whose diff could not be computed (`old_string` not
    // found) has no diff section, so `old_string`/`new_string` stay in the
    // title arguments as the only place the searched-for text is visible.
    // Like every other tool, the collapsed bubble must show only the title
    // and the error line — the `old_string=`/`new_string=` arguments lines
    // (and the full values) render only when the user expands the bubble.
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let state = ToolCallState::Error {
        duration_available: false,
        error: "Tool 'edit' failed: `old_string` not found in 'README.md'".to_string(),
        title_arguments: vec![
            ("path".into(), serde_json::json!("README.md")),
            ("mode".into(), serde_json::json!("search_replace")),
            ("old_string".into(), serde_json::json!("sentinel-old")),
            ("new_string".into(), serde_json::json!("sentinel-new")),
        ],
        duration: std::time::Duration::ZERO,
        content_sections: vec![],
    };
    let render = |collapsed: bool| {
        let mut lines: Vec<Line<'static>> = vec![];
        let mut bubble_title_rows = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "edit",
                state: &state,
                collapsed,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &["path"],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut bubble_title_rows,
            80,
        );
        lines
    };
    let text_of = |lines: &[Line<'static>]| -> String {
        lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .map(|span| span.content.as_ref())
            .collect()
    };

    let collapsed_text = text_of(&render(true));
    assert!(
        collapsed_text.contains("`old_string` not found"),
        "collapsed bubble must show the error, got: {collapsed_text:?}"
    );
    assert!(
        !collapsed_text.contains("old_string=") && !collapsed_text.contains("sentinel-old"),
        "collapsed bubble must hide the searched-for text, got: {collapsed_text:?}"
    );

    let expanded_text = text_of(&render(false));
    assert!(
        expanded_text.contains("old_string=sentinel-old"),
        "expanded bubble must show the searched-for text, got: {expanded_text:?}"
    );
}

#[test]
fn replayed_error_bubble_shows_only_measured_duration_including_zero() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::agent::Message;
    use crate::tui_reducer_state::{project_messages, ChatEntry};

    for (duration_measured, duration, expected) in [
        (false, std::time::Duration::from_secs(3), false),
        (true, std::time::Duration::ZERO, true),
        (true, std::time::Duration::from_millis(123), true),
    ] {
        let id = uuid::Uuid::new_v4();
        let entries = project_messages(&[Message::ToolError {
            id,
            name: "read".into(),
            error: "failed".into(),
            display_error: None,
            duration,
            duration_measured,
            content_sections: vec![],
        }]);
        let ChatEntry::ToolBubble { state, .. } = &entries[0] else {
            panic!("expected a tool bubble");
        };
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id,
                name: "read",
                state,
                collapsed: true,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            80,
        );
        let text: String = lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .map(|span| span.content.as_ref())
            .collect();
        let timing = if duration.is_zero() {
            "0.000s"
        } else if duration.as_secs() == 3 {
            "3.000s"
        } else {
            "0.123s"
        };
        assert_eq!(text.contains(timing), expected, "{text}");
    }
}

#[test]
fn completed_subagent_bubble_omits_unknown_duration_but_shows_measured_zero() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::{ResultSection, ToolCallState};

    for (duration_available, expected) in [(false, false), (true, true)] {
        let state = ToolCallState::Done {
            arguments: serde_json::json!({}),
            result_section: ResultSection::plain(""),
            content_sections: vec![],
            summary: vec![],
            duration: std::time::Duration::ZERO,
            duration_available,
            title_arguments: vec![],
        };
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "spawn_subagent",
                state: &state,
                collapsed: true,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            80,
        );
        let text: String = lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text.contains("0.000s"), expected, "{text}");
    }
}

#[test]
fn failed_subagent_status_is_red_in_root_and_header_bubble_titles() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::theme::error_color;
    use crate::tui_reducer_state::{ResultSection, ToolCallState};
    use ratatui::style::Modifier;

    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({"label": "Inspect change"}),
        result_section: ResultSection::plain(""),
        content_sections: vec![],
        summary: vec![("status".to_string(), "failure".to_string())],
        duration: std::time::Duration::from_millis(123),
        title_arguments: vec![("label".to_string(), serde_json::json!("Inspect change"))],
    };

    for display_title_override in [None, Some("Subagent")] {
        for collapsed in [true, false] {
            let mut lines: Vec<Line<'static>> = vec![];
            let mut bubble_title_rows = vec![];
            append_tool_bubble_lines(
                &mut lines,
                ToolBubbleArgs {
                    id: uuid::Uuid::new_v4(),
                    name: "spawn_subagent",
                    state: &state,
                    collapsed,
                    spinner_frame: 0,
                    elapsed_seconds: None,
                    display_title_override,
                    subtype_argument: None,
                    path_like_arguments: &[],
                    user_abortable: false,
                    abort_button_enabled: false,
                },
                &mut bubble_title_rows,
                80,
            );

            let failure_status_span = lines
                .iter()
                .flat_map(|line| line.spans.iter())
                .find(|span| span.content.as_ref() == "status=failure");
            if collapsed {
                assert!(failure_status_span.is_none(), "status belongs to the body");
                continue;
            }
            let failure_status_span =
                failure_status_span.expect("failed subagent status should be rendered");
            assert_eq!(failure_status_span.style.fg, Some(error_color()));
            assert!(
                failure_status_span
                    .style
                    .add_modifier
                    .contains(Modifier::BOLD),
                "failed subagent status should be bold"
            );
        }
    }
}

#[test]
fn queued_subagent_bubble_shows_static_glyph_not_spinner() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let state = ToolCallState::Running {
        arguments: serde_json::json!({"task": "investigate"}),
        content_sections: vec![],
        title_arguments: vec![],
        progress_arguments: vec![("status".to_string(), serde_json::json!("queued"))],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "spawn_subagent",
            state: &state,
            collapsed: false,
            spinner_frame: 3,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );

    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        rendered.contains('≡'),
        "expected static queued glyph, got: {rendered:?}"
    );
    assert!(
        !rendered.contains("status=queued"),
        "queued state should be communicated by the glyph, not the title: {rendered:?}"
    );
    for spinner_char in crate::tui_widgets::SPINNER_FRAMES {
        assert!(
            !rendered.contains(*spinner_char),
            "queued bubble must not show the animated spinner, got: {rendered:?}"
        );
    }
}

#[test]
fn running_subagent_bubble_shows_spinner_not_queued_glyph() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let state = ToolCallState::Running {
        arguments: serde_json::json!({"task": "investigate"}),
        content_sections: vec![],
        title_arguments: vec![],
        progress_arguments: vec![("status".to_string(), serde_json::json!("running"))],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "spawn_subagent",
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );

    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        rendered.contains(crate::tui_widgets::SPINNER_FRAMES[0]),
        "expected animated spinner glyph, got: {rendered:?}"
    );
    assert!(
        !rendered.contains('≡'),
        "running bubble must not show the static queued glyph, got: {rendered:?}"
    );
}

#[test]
fn running_bash_bubble_shows_elapsed_seconds() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let state = ToolCallState::Running {
        arguments: serde_json::json!({"command": "sleep 10"}),
        content_sections: vec![],
        title_arguments: vec![("command".to_string(), serde_json::json!("sleep 10"))],
        progress_arguments: vec![],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "bash",
            state: &state,
            collapsed: true,
            spinner_frame: 0,
            elapsed_seconds: Some(7),
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );

    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();
    assert!(rendered.contains("7s"), "got: {rendered:?}");
}

fn running_board_wait_title(title_arguments: Vec<(String, serde_json::Value)>) -> String {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let state = ToolCallState::Running {
        arguments: serde_json::json!({}),
        content_sections: vec![],
        title_arguments,
        progress_arguments: vec![],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "board_wait",
            state: &state,
            collapsed: true,
            spinner_frame: 0,
            elapsed_seconds: Some(7),
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );
    lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect()
}

#[test]
fn running_board_wait_bubble_shows_target_and_remaining_timeout() {
    let rendered = running_board_wait_title(vec![
        ("key".to_string(), serde_json::json!("plan.api")),
        ("timeout_seconds".to_string(), serde_json::json!(60)),
    ]);
    assert!(rendered.contains("plan.api"), "got: {rendered:?}");
    assert!(rendered.contains("53s left"), "got: {rendered:?}");
}

#[test]
fn running_board_wait_bubble_shows_listed_keys_compactly() {
    let rendered = running_board_wait_title(vec![(
        "keys".to_string(),
        serde_json::json!(["result.a", "result.b", "result.c"]),
    )]);
    assert!(
        rendered.contains("result.a") && rendered.contains("result.c"),
        "got: {rendered:?}"
    );
    assert!(!rendered.contains('['), "got: {rendered:?}");
}

#[test]
fn running_board_wait_bubble_without_a_timeout_counts_up() {
    let rendered =
        running_board_wait_title(vec![("prefix".to_string(), serde_json::json!("plan."))]);
    assert!(rendered.contains("plan.*"), "got: {rendered:?}");
    assert!(
        rendered.contains("7s") && !rendered.contains("left"),
        "got: {rendered:?}"
    );
}

#[test]
fn subagent_bubble_hides_run_id_from_title() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let run_id = uuid::Uuid::new_v4();
    let state = ToolCallState::Running {
        arguments: serde_json::json!({"label": "Inspect change"}),
        content_sections: vec![],
        title_arguments: vec![("label".to_string(), serde_json::json!("Inspect change"))],
        progress_arguments: vec![
            ("status".to_string(), serde_json::json!("running")),
            ("run_id".to_string(), serde_json::json!(run_id.to_string())),
        ],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "spawn_subagent",
            state: &state,
            collapsed: true,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );

    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        rendered.contains("Inspect change"),
        "the subagent label should remain visible: {rendered:?}"
    );
    assert!(
        !rendered.contains("status=running"),
        "the live subagent status should be communicated by the indicator, not the title: {rendered:?}"
    );
    assert!(
        !rendered.contains("run_id") && !rendered.contains(&run_id.to_string()),
        "the internal run identifier must not appear in the title: {rendered:?}"
    );
}

/// The subagent-view header shortens the `spawn_subagent` bubble's title to
/// `"Subagent"` via `ToolBubbleArgs::display_title_override`, dropping
/// the "Spawn" prefix that's only meaningful from the root
/// conversation's point of view (regression test for the header always
/// reading "Spawn Subagent ..." even though it sits directly above the
/// subagent's own transcript).
#[test]
fn display_title_override_replaces_title_cased_tool_name() {
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let state = ToolCallState::Running {
        arguments: serde_json::json!({"task": "investigate"}),
        content_sections: vec![],
        title_arguments: vec![],
        progress_arguments: vec![],
    };
    let mut lines: Vec<Line<'static>> = vec![];
    let mut bubble_title_rows = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "spawn_subagent",
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: Some("Subagent"),
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut bubble_title_rows,
        80,
    );

    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        rendered.contains("Subagent"),
        "expected the overridden title, got: {rendered:?}"
    );
    assert!(
        !rendered.contains("Spawn Subagent"),
        "the plain title-cased tool name must not also appear, got: {rendered:?}"
    );
}

#[test]
fn collapsed_bash_shows_label_below_primary_and_right_aligned_time() {
    use crate::tui_reducer_state::ResultSection;

    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({}),
        title_arguments: vec![
            ("command".into(), serde_json::json!("make test")),
            ("label".into(), serde_json::json!("run tests")),
            ("timeout".into(), serde_json::json!(30)),
        ],
        content_sections: vec![],
        result_section: ResultSection::plain(""),
        summary: vec![("exit".into(), "0".into())],
        duration: std::time::Duration::from_millis(1500),
    };
    let render = |collapsed: bool, width: usize| -> Vec<String> {
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "bash",
                state: &state,
                collapsed,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            width,
        );
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    };

    let collapsed = render(true, 40);
    assert_eq!(collapsed.len(), 2);
    assert_eq!(
        collapsed[0],
        format!("▌  ▶ Bash make test{}1.500s", " ".repeat(40 - 16 - 6))
    );
    assert_eq!(collapsed[1], "▌    run tests");

    let truncated = render(true, 20);
    assert!(
        truncated[0].ends_with("…  1.500s") || truncated[0].ends_with("… 1.500s"),
        "{}",
        truncated[0]
    );
    assert_eq!(truncated[0].chars().count(), 3 + 20);
    assert_eq!(truncated[1], "▌    run tests");

    let expanded = render(false, 40);
    assert!(expanded[0].starts_with("▌  ▼ Bash") && expanded[0].ends_with("1.500s"));
    assert!(expanded.iter().any(|line| line.contains("timeout=30")));
    assert!(expanded.iter().any(|line| line.contains("exit=0")));
}

#[test]
fn collapsed_bash_label_matches_expanded_content_style() {
    use crate::agent::tools::{ContentSection, Section};

    let state = ToolCallState::Pending {
        arguments: serde_json::json!({"command": "echo hi", "label": "Greet the user"}),
        title_arguments: vec![
            ("command".into(), serde_json::json!("echo hi")),
            ("label".into(), serde_json::json!("Greet the user")),
        ],
        content_sections: vec![Section::Content(ContentSection {
            label: Some("Label".into()),
            content: "Greet the user".into(),
            file_extension: None,
            line_number_offset: None,
        })],
    };
    let render = |collapsed| {
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "bash",
                state: &state,
                collapsed,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            80,
        );
        lines
    };
    let collapsed = render(true);
    let expanded = render(false);
    let label_span = |lines: &[ratatui::text::Line<'static>]| {
        lines
            .iter()
            .flat_map(|line| &line.spans)
            .find(|span| span.content == "Greet the user")
            .expect("label content")
            .style
    };
    assert_eq!(label_span(&collapsed), label_span(&expanded));
}

#[test]
fn collapsed_bash_label_is_visible_in_each_call_state() {
    use crate::tui_reducer_state::ResultSection;

    let title_arguments = vec![
        ("command".into(), serde_json::json!("echo hi")),
        ("label".into(), serde_json::json!("Greet the user")),
    ];
    let states = [
        ToolCallState::Pending {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: title_arguments.clone(),
        },
        ToolCallState::Running {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: title_arguments.clone(),
            progress_arguments: vec![],
        },
        ToolCallState::Done {
            duration_available: true,
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: title_arguments.clone(),
            result_section: ResultSection::plain(""),
            summary: vec![],
            duration: std::time::Duration::from_secs(2),
        },
        ToolCallState::Denied {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments: title_arguments.clone(),
            error: "denied".into(),
        },
        ToolCallState::Error {
            duration_available: false,
            content_sections: vec![],
            title_arguments,
            error: "failed".into(),
            duration: std::time::Duration::ZERO,
        },
    ];
    for state in &states {
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "bash",
                state,
                collapsed: true,
                spinner_frame: 0,
                elapsed_seconds: Some(3),
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            80,
        );
        let rows: Vec<String> = lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect();
        assert!(rows[0].contains("echo hi"), "{rows:?}");
        assert!(rows[1].contains("Greet the user"), "{rows:?}");
        if matches!(
            state,
            ToolCallState::Denied { .. } | ToolCallState::Error { .. }
        ) {
            assert!(
                rows[2].contains(if matches!(state, ToolCallState::Denied { .. }) {
                    "denied"
                } else {
                    "failed"
                }),
                "{rows:?}"
            );
        }
    }
}

#[test]
fn collapsed_bash_label_wraps_and_blank_labels_are_omitted() {
    for (label, expected_rows) in [
        (None, vec!["▌  ▶ Bash echo hi"]),
        (Some("   "), vec!["▌  ▶ Bash echo hi"]),
        (Some("\n\t"), vec!["▌  ▶ Bash echo hi"]),
        (
            Some("Inspect workspace files"),
            vec!["▌  ▶ Bash echo hi", "▌    Inspect", "▌    workspace files"],
        ),
        (
            Some("12345678901234567890"),
            vec!["▌  ▶ Bash echo hi", "▌    1234567890123456", "▌    7890"],
        ),
        (
            Some("First\nsecond"),
            vec!["▌  ▶ Bash echo hi", "▌    First", "▌    second"],
        ),
    ] {
        let mut title_arguments = vec![("command".into(), serde_json::json!("echo hi"))];
        if let Some(label) = label {
            title_arguments.push(("label".into(), serde_json::json!(label)));
        }
        let state = ToolCallState::Pending {
            arguments: serde_json::json!({}),
            content_sections: vec![],
            title_arguments,
        };
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "bash",
                state: &state,
                collapsed: true,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            18,
        );
        let rows: Vec<String> = lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect();
        assert_eq!(rows, expected_rows, "label {label:?}");
    }
}

#[test]
fn collapsed_bash_label_is_not_a_command_when_command_is_missing() {
    let state = ToolCallState::Pending {
        arguments: serde_json::json!({"label": "Inspect files"}),
        content_sections: vec![],
        title_arguments: vec![("label".into(), serde_json::json!("Inspect files"))],
    };
    let mut lines = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "bash",
            state: &state,
            collapsed: true,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut vec![],
        40,
    );
    let rows: Vec<String> = lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    assert_eq!(rows, ["▌  ▶ Bash", "▌    Inspect files"]);
}

#[test]
fn expanded_body_lists_result_pairs_first_and_output_last() {
    use crate::agent::tools::{ContentSection, Section};
    use crate::tui_reducer_state::ResultSection;

    let section = |label: &str, content: &str| {
        Section::Content(ContentSection {
            label: Some(label.into()),
            content: content.into(),
            file_extension: None,
            line_number_offset: None,
        })
    };
    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({}),
        title_arguments: vec![],
        content_sections: vec![
            section("Output", "printed-text"),
            section("Label", "Greet"),
            section("Command", "echo hello"),
        ],
        result_section: ResultSection::plain(""),
        summary: vec![("output_bytes".into(), "6".into())],
        duration: std::time::Duration::from_millis(38),
    };
    let mut lines = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "bash",
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut vec![],
        60,
    );
    let rendered: String = lines
        .iter()
        .flat_map(|line| line.spans.iter().map(|span| span.content.as_ref()))
        .collect();
    let position = |needle: &str| rendered.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(position("Result:") < position("output_bytes=6"));
    assert!(position("output_bytes=6") < position("Label:"));
    assert!(position("Label:") < position("Command:"));
    assert!(position("Command:") < position("Output:"));
    assert!(position("Output:") < position("printed-text"));
}

#[test]
fn expanded_arguments_render_under_arguments_section() {
    use crate::tui_reducer_state::ResultSection;

    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({}),
        title_arguments: vec![
            ("path".into(), serde_json::json!("docs/configuration.md")),
            ("mode".into(), serde_json::json!("lines")),
            ("offset".into(), serde_json::json!(926)),
        ],
        result_section: ResultSection::plain(String::new()),
        summary: vec![],
        duration: std::time::Duration::ZERO,
        content_sections: vec![],
    };
    let mut lines = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "read",
            state: &state,
            collapsed: false,
            spinner_frame: 0,
            elapsed_seconds: None,
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: false,
            abort_button_enabled: false,
        },
        &mut vec![],
        80,
    );
    let rows: Vec<String> = lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    let tail: Vec<&str> = rows
        .iter()
        .map(|row| row.trim_start_matches(|c| c != ' ').trim())
        .collect();
    assert!(tail[1].ends_with("docs/configuration.md"), "{rows:?}");
    assert_eq!(tail[2], "", "{rows:?}");
    assert!(rows[3].ends_with("Arguments:"), "{rows:?}");
    assert!(rows[4].ends_with("mode=lines"), "{rows:?}");
    assert!(rows[5].ends_with("offset=926"), "{rows:?}");
}

#[test]
fn board_write_expanded_arguments_omit_the_multiline_text_but_keep_other_arguments() {
    use crate::tui_reducer_state::ResultSection;

    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({}),
        title_arguments: vec![
            ("key".into(), serde_json::json!("plan")),
            ("text".into(), serde_json::json!("first line\nsecond line")),
            ("status".into(), serde_json::json!("done")),
        ],
        result_section: ResultSection::plain(String::new()),
        summary: vec![],
        duration: std::time::Duration::ZERO,
        content_sections: vec![],
    };
    let render = |name: &'static str, collapsed: bool| -> String {
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name,
                state: &state,
                collapsed,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            80,
        );
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let expanded = render("board_write", false);
    assert!(expanded.contains("status=done"), "{expanded}");
    assert!(!expanded.contains("text="), "{expanded}");
    assert!(!expanded.contains('↵'), "{expanded}");
    assert!(render("write", false).contains("text=first line↵second line"));
}

#[test]
fn board_write_text_section_renders_as_markdown() {
    use crate::tui_reducer_state::ResultSection;

    let state = ToolCallState::Done {
        duration_available: true,
        arguments: serde_json::json!({}),
        title_arguments: vec![(
            "text".into(),
            serde_json::json!("Count the files\nin **docs**"),
        )],
        result_section: ResultSection::plain(String::new()),
        summary: vec![],
        duration: std::time::Duration::ZERO,
        content_sections: vec![],
    };
    let render = |name: &'static str| -> String {
        let mut lines = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name,
                state: &state,
                collapsed: false,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &[],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut vec![],
            80,
        );
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let board = render("board_write");
    assert!(board.contains("Count the files in docs"), "{board}");
    assert!(!board.contains("**"), "{board}");
    assert!(
        render("write").contains("Count the files\nin **docs**")
            || render("write").contains("in **docs**")
    );
}

#[test]
fn canonical_path_prop_is_abbreviated_like_other_path_arguments() {
    // The disclosure prop carries an absolute resolved path; when the tool
    // declares it path-like, the title renders it home-relative just like
    // `path` values — visible in the collapsed line and in the expanded
    // `Arguments:` props.
    use super::{append_tool_bubble_lines, ToolBubbleArgs};
    use crate::tui_reducer_state::ToolCallState;

    let home_relative = crate::home_relative_path::display_path(std::path::Path::new(
        "/some/absolute/resolved/target.rs",
    ));
    let state = ToolCallState::Pending {
        arguments: serde_json::json!({"path": "link.sh"}),
        content_sections: vec![],
        title_arguments: vec![
            ("path".to_string(), serde_json::json!("link.sh")),
            (
                "canonical_path".to_string(),
                serde_json::json!("/some/absolute/resolved/target.rs"),
            ),
        ],
    };
    let render = |collapsed: bool| {
        let mut lines: Vec<Line<'static>> = vec![];
        let mut bubble_title_rows = vec![];
        append_tool_bubble_lines(
            &mut lines,
            ToolBubbleArgs {
                id: uuid::Uuid::new_v4(),
                name: "edit",
                state: &state,
                collapsed,
                spinner_frame: 0,
                elapsed_seconds: None,
                display_title_override: None,
                subtype_argument: None,
                path_like_arguments: &["path", "canonical_path"],
                user_abortable: false,
                abort_button_enabled: false,
            },
            &mut bubble_title_rows,
            120,
        );
        lines
    };
    let text_of = |lines: &[Line<'static>]| -> String {
        lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .map(|span| span.content.as_ref())
            .collect()
    };
    let rendered = text_of(&render(false));
    assert!(
        rendered.contains(&format!("canonical_path={home_relative}")),
        "the disclosure prop must render home-abbreviated in the expanded args: \
         {rendered:?}"
    );
    // The collapsed line intentionally shows only the primary argument (the
    // path the model supplied); the resolved location appears on expand.
    let collapsed = text_of(&render(true));
    assert!(
        !collapsed.contains("canonical_path="),
        "the collapsed line keeps the supplied path only: {collapsed:?}"
    );
}

fn abort_title(collapsed: bool, enabled: bool, abortable: bool, width: usize) -> Line<'static> {
    let state = ToolCallState::Running {
        arguments: serde_json::json!({"command": "a very long command that must be truncated"}),
        content_sections: vec![],
        title_arguments: vec![(
            "command".to_string(),
            serde_json::json!("a very long command that must be truncated"),
        )],
        progress_arguments: vec![],
    };
    let mut lines = vec![];
    append_tool_bubble_lines(
        &mut lines,
        ToolBubbleArgs {
            id: uuid::Uuid::new_v4(),
            name: "bash",
            state: &state,
            collapsed,
            spinner_frame: 0,
            elapsed_seconds: Some(12),
            display_title_override: None,
            subtype_argument: None,
            path_like_arguments: &[],
            user_abortable: abortable,
            abort_button_enabled: enabled,
        },
        &mut vec![],
        width,
    );
    lines.remove(0)
}

#[test]
fn abort_button_sits_immediately_left_of_duration_in_both_title_modes() {
    for collapsed in [true, false] {
        let line = abort_title(collapsed, true, true, 60);
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(text.ends_with("[ ⊘ ] 12s"), "{collapsed}: {text:?}");
        assert_eq!(line.width(), 3 + 60, "{collapsed}: {text:?}");
        let button = line
            .spans
            .iter()
            .find(|span| span.content == super::ABORT_BUTTON_LABEL)
            .expect("abort span");
        assert_eq!(button.style.fg, Some(crate::theme::deny_background_color()));
        assert!(super::abort_button_column(&line).is_some());
    }
}

#[test]
fn abort_button_requires_running_abortable_and_dialog_enabled_call() {
    for (enabled, abortable) in [(false, true), (true, false), (false, false)] {
        for collapsed in [true, false] {
            let line = abort_title(collapsed, enabled, abortable, 60);
            let text: String = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect();
            assert!(!text.contains("[ ⊘ ]"), "{text:?}");
            assert!(text.ends_with("12s"), "{text:?}");
            assert!(super::abort_button_column(&line).is_none());
        }
    }
}

#[test]
fn non_running_abortable_call_never_shows_abort_button() {
    let state = ToolCallState::Done {
        arguments: serde_json::json!({}),
        content_sections: vec![],
        title_arguments: vec![],
        result_section: crate::tui_reducer_state::ResultSection::plain(""),
        summary: vec![],
        duration: std::time::Duration::from_secs(12),
        duration_available: true,
    };
    let bubble = ToolBubbleArgs {
        id: uuid::Uuid::new_v4(),
        name: "bash",
        state: &state,
        collapsed: true,
        spinner_frame: 0,
        elapsed_seconds: None,
        display_title_override: None,
        subtype_argument: None,
        path_like_arguments: &[],
        user_abortable: true,
        abort_button_enabled: true,
    };
    assert!(!bubble.shows_abort_button());
    assert_eq!(bubble.abort_button_reserved_width(), 0);
}
