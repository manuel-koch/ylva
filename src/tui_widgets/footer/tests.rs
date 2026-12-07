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
fn button_style_fills_only_focused_or_hovered_buttons() {
    let (normal, hover) = (Color::Green, Color::LightGreen);
    assert_eq!(button_style(normal, hover, false, false).bg, None);
    assert_eq!(button_style(normal, hover, false, true).bg, Some(normal));
    assert_eq!(button_style(normal, hover, true, false).bg, Some(hover));
}

#[test]
fn plural_noun_uses_singular_only_for_one() {
    assert_eq!(plural_noun(1, "message", "messages"), "message");
    assert_eq!(plural_noun(0, "message", "messages"), "messages");
    assert_eq!(plural_noun(2, "message", "messages"), "messages");
}

#[test]
fn footer_is_narrow_below_the_threshold_and_wide_without_a_readout_above_it() {
    let state = TuiState::new();
    assert_eq!(footer_height(&state, FOOTER_NARROW_WIDTH_THRESHOLD - 1), 3);
    assert_eq!(footer_height(&state, FOOTER_NARROW_WIDTH_THRESHOLD), 2);
    assert_eq!(footer_height(&state, FOOTER_NARROW_WIDTH_THRESHOLD + 40), 2);
}

#[test]
fn footer_turns_narrow_when_the_full_readout_does_not_fit_beside_the_hints() {
    let state = TuiState {
        token_totals: sample_token_totals(),
        cost_total_text: Some("0.12 USD".to_string()),
        context_usage_text: Some("64.2K (45%)".to_string()),
        ..TuiState::new()
    };
    let readout = "↑12.3K (66%) ↓2.4K · 0.12 USD · 64.2K (45%)";
    let required = (hints_display_width(IDLE_DRAFT_FOOTER_HINTS)
        + readout.chars().count()
        + MINIMUM_HINTS_READOUT_GAP) as u16;
    assert_eq!(footer_height(&state, required), 2);
    assert_eq!(footer_height(&state, required - 1), 3);
    assert_eq!(footer_height(&state, FOOTER_NARROW_WIDTH_THRESHOLD - 1), 3);
}

#[test]
fn split_footer_rows_follows_the_area_height() {
    let narrow = Rect::new(0, 0, 200, 3);
    assert!(matches!(
        split_footer_rows(narrow),
        FooterRows::Narrow { .. }
    ));
    let wide = Rect::new(0, 0, 20, 2);
    assert!(matches!(split_footer_rows(wide), FooterRows::Wide { .. }));
}

#[test]
fn elide_balanced_tokens_keeps_text_that_fits() {
    assert_eq!(elide_balanced_tokens("openrouter", 10), "openrouter");
    assert_eq!(elide_balanced_tokens("openrouter", 0), "");
}

#[test]
fn elide_balanced_tokens_never_elides_separator_characters() {
    let label = "openrouter → anthropic/claude-fable-5.1:batch";
    let elided = elide_balanced_tokens(label, 30);
    assert_eq!(elided.chars().count(), 30);
    assert!(elided.contains(" → "), "{elided:?}");
    assert!(elided.contains('/') && elided.contains(':'), "{elided:?}");
    assert!(elided.matches('…').count() >= 1, "{elided:?}");
}

#[test]
fn elide_balanced_tokens_balances_the_budget_across_tokens() {
    let elided = elide_balanced_tokens("openrouter → anthropic/claude-fable-5.1:batch", 30);
    let widths: Vec<usize> = elided
        .split(|character| LABEL_SEPARATOR_CHARS.contains(&character))
        .filter(|token| !token.is_empty())
        .map(|token| token.chars().count())
        .collect();
    let widest = widths.iter().max().unwrap();
    let narrowest = widths.iter().min().unwrap();
    // Tokens that were already narrower than the shrink level stay intact, so
    // the spread is bounded by that intact token rather than by zero.
    assert!(widest - narrowest <= 2, "{elided:?} widths {widths:?}");
    assert!(elided.matches('…').count() >= 2, "{elided:?}");
}

#[test]
fn footer_shows_full_provider_model_when_identity_fits() {
    let state = TuiState {
        engine_display: crate::llm::engine::EngineDisplayInfo {
            engine_name: "openrouter".to_string(),
            model: "model".to_string(),
            ..crate::llm::engine::EngineDisplayInfo::default()
        },
        ..TuiState::new()
    };

    assert_eq!(engine_label_text(&state, 19), "openrouter → model");
}

#[test]
fn footer_shows_only_model_when_full_provider_model_identity_does_not_fit() {
    let state = TuiState {
        engine_display: crate::llm::engine::EngineDisplayInfo {
            engine_name: "openrouter".to_string(),
            model: "anthropic/claude-fable-5.1:batch".to_string(),
            ..crate::llm::engine::EngineDisplayInfo::default()
        },
        ..TuiState::new()
    };

    assert_eq!(engine_label_text(&state, 35), state.engine_display.model);
}

#[test]
fn footer_elides_model_from_the_start_when_model_alone_does_not_fit() {
    let state = TuiState {
        engine_display: crate::llm::engine::EngineDisplayInfo {
            engine_name: "openrouter".to_string(),
            model: "anthropic/claude-fable-5.1:batch".to_string(),
            ..crate::llm::engine::EngineDisplayInfo::default()
        },
        ..TuiState::new()
    };

    let label = engine_label_text(&state, 20);
    assert!(label.starts_with('…'), "{label:?}");
    assert!(label.ends_with("-5.1:batch"), "{label:?}");
}

#[test]
fn elide_balanced_tokens_with_budget_of_one_is_just_the_ellipsis() {
    assert_eq!(elide_balanced_tokens("openrouter", 1), "…");
}

#[test]
fn footer_omits_reasoning_effort_when_it_would_be_elided() {
    let state = TuiState {
        engine_display: crate::llm::engine::EngineDisplayInfo {
            engine_name: "provider".to_string(),
            model: "model".to_string(),
            reasoning_effort: Some("high".to_string()),
            ..crate::llm::engine::EngineDisplayInfo::default()
        },
        ..TuiState::new()
    };

    let label = engine_label_text(&state, 10);
    assert!(!label.contains("high"), "{label:?}");
    assert!(!label.contains('('), "{label:?}");
}

#[test]
fn elide_balanced_tokens_falls_back_to_truncation_when_separators_do_not_fit() {
    assert_eq!(elide_balanced_tokens("a → b → c", 3), "a …");
}

fn render_row(width: u16, draw: impl FnOnce(&mut Frame, Rect)) -> String {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut terminal = Terminal::new(TestBackend::new(width, 1)).expect("terminal");
    terminal
        .draw(|frame| draw(frame, Rect::new(0, 0, width, 1)))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    (0..width)
        .map(|column| buffer.cell((column, 0)).unwrap().symbol())
        .collect()
}

#[test]
fn context_usage_row_puts_cost_left_of_usage_and_drops_it_first() {
    let render = |width| {
        render_row(width, |frame, area| {
            draw_footer_context_usage(
                frame,
                area,
                &Default::default(),
                Some("0.12 USD"),
                Some("64.2K (45%)"),
                9,
            );
        })
    };
    assert_eq!(render(60).trim(), "0.12 USD · 64.2K (45%)");
    // 9 controls columns + 12 usage columns fit; the cost does not.
    assert_eq!(render(22).trim(), "64.2K (45%)");
    assert_eq!(render(15).trim(), "");
}

#[test]
fn context_usage_row_shows_cost_without_context_usage() {
    let line = render_row(40, |frame, area| {
        draw_footer_context_usage(frame, area, &Default::default(), Some("<0.01 USD"), None, 9);
    });
    assert_eq!(line.trim(), "<0.01 USD");
    let hidden = render_row(40, |frame, area| {
        draw_footer_context_usage(frame, area, &Default::default(), None, None, 9);
    });
    assert_eq!(hidden.trim(), "");
}

#[test]
fn narrow_status_row_right_aligns_the_engine_label() {
    let state = TuiState {
        engine_display: crate::llm::engine::EngineDisplayInfo {
            engine_name: "e".to_string(),
            model: "m".to_string(),
            ..crate::llm::engine::EngineDisplayInfo::default()
        },
        cost_total_text: Some("0.12 USD".to_string()),
        ..TuiState::new()
    };
    let line = render_row(30, |frame, area| {
        draw_footer_row(frame, area, " Idle", Color::Reset, &state);
    });
    assert!(
        line.starts_with(" Idle") && line.ends_with("e → m"),
        "{line:?}"
    );
    assert!(!line.contains("USD"), "{line:?}");
}

#[test]
fn narrow_readout_row_drops_cost_when_too_narrow() {
    let state = TuiState {
        cost_total_text: Some("0.12 USD".to_string()),
        context_usage_text: Some("64.2K (45%)".to_string()),
        ..TuiState::new()
    };
    let tight = render_row(14, |frame, area| {
        draw_footer_readout_row(frame, area, &state)
    });
    assert!(
        !tight.contains("USD") && tight.contains("64.2K (45%)"),
        "{tight:?}"
    );
}

#[test]
fn agents_hint_appears_before_help_only_once_a_subagent_exists() {
    let keys = |state: &TuiState| {
        footer_keybinding_hints(state, true)
            .iter()
            .filter_map(|hint| hint.key)
            .collect::<Vec<_>>()
    };
    let mut state = TuiState::new();
    assert_eq!(keys(&state), ["enter", "ctrl-c", "F1"]);
    state.has_subagents = true;
    assert_eq!(keys(&state), ["enter", "ctrl-c", "ctrl-x a", "F1"]);
}

#[test]
fn approval_prompt_offers_go_to_agent_button_only_for_other_conversations() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    for offers_go_to_agent in [false, true] {
        let state = TuiState {
            prompt_offers_go_to_agent: offers_go_to_agent,
            ..TuiState::new()
        };
        let mut terminal = Terminal::new(TestBackend::new(80, 2)).expect("terminal");
        let mut areas = None;
        terminal
            .draw(|frame| {
                areas = Some(draw_approval_prompt(
                    frame,
                    frame.area(),
                    &state,
                    "bash",
                    true,
                    None,
                ));
            })
            .expect("draw");
        let areas = areas.expect("button areas");
        assert_eq!(!areas.go_to_agent.is_empty(), offers_go_to_agent);
        if offers_go_to_agent {
            assert!(areas.go_to_agent.x >= areas.deny.x + areas.deny.width);
            let row: String = (0..80)
                .map(|x| terminal.backend().buffer()[(x, 1)].symbol().to_string())
                .collect();
            assert!(row.contains("Go to agent"), "{row:?}");
        }
    }
}

#[test]
fn approval_prompt_always_keeps_the_grant_button_even_on_tiny_terminals() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    for width in [80u16, 45, 40, 30, 26, 20] {
        let state = TuiState::new();
        let mut terminal = Terminal::new(TestBackend::new(width, 2)).expect("terminal");
        let mut areas = None;
        terminal
            .draw(|frame| {
                areas = Some(draw_approval_prompt(
                    frame,
                    frame.area(),
                    &state,
                    "bash",
                    false,
                    None,
                ));
            })
            .expect("draw");
        let areas = areas.expect("button areas");
        assert!(!areas.grant.is_empty(), "width {width}");
        assert!(areas.grant.x >= areas.deny.right(), "width {width}");
        if width >= 26 {
            let row: String = (0..width)
                .map(|x| terminal.backend().buffer()[(x, 1)].symbol().to_string())
                .collect();
            assert!(row.contains("Grant…"), "width {width}: {row:?}");
            assert!(row.contains("Approve") && row.contains("Deny"), "{row:?}");
        }
    }
}

fn display_with_config_modified(config_modified: bool) -> TuiState {
    TuiState {
        engine_display: crate::llm::engine::EngineDisplayInfo {
            engine_name: "copilot-haiku".to_string(),
            provider_connection: "copilot".to_string(),
            model: "haiku".to_string(),
            config_modified,
            ..crate::llm::engine::EngineDisplayInfo::default()
        },
        ..TuiState::new()
    }
}

#[test]
fn footer_shows_the_engine_name_while_the_configuration_is_unmodified() {
    let state = display_with_config_modified(false);

    assert_eq!(engine_label_text(&state, 40), "copilot-haiku → haiku");
}

#[test]
fn footer_shows_the_connection_instead_of_the_engine_name_once_modified() {
    let state = display_with_config_modified(true);

    assert_eq!(engine_label_text(&state, 40), "copilot → haiku");
}

fn sample_token_totals() -> crate::llm::RequestTokenUsage {
    crate::llm::RequestTokenUsage {
        input_tokens: Some(12_300),
        output_tokens: Some(2_400),
        cached_input_tokens: Some(8_118),
    }
}

#[test]
fn context_usage_row_degrades_tokens_then_cost_as_width_shrinks() {
    let render = |width| {
        render_row(width, |frame, area| {
            draw_footer_context_usage(
                frame,
                area,
                &sample_token_totals(),
                Some("0.12 USD"),
                Some("64.2K (45%)"),
                9,
            );
        })
    };
    let full = "↑12.3K (66%) ↓2.4K · 0.12 USD · 64.2K (45%)";
    assert_eq!(render(70).trim(), full);
    let without_share = "↑12.3K ↓2.4K · 0.12 USD · 64.2K (45%)";
    assert_eq!(render(full.chars().count() as u16 + 10).trim(), full);
    assert_eq!(
        render(full.chars().count() as u16 + 9).trim(),
        without_share
    );
    assert_eq!(
        render(without_share.chars().count() as u16 + 10).trim(),
        without_share
    );
    assert_eq!(
        render(without_share.chars().count() as u16 + 9).trim(),
        "0.12 USD · 64.2K (45%)"
    );
    assert_eq!(render(22).trim(), "64.2K (45%)");
}

#[test]
fn narrow_readout_row_shows_tokens_and_degrades_before_dropping_usage() {
    let state = TuiState {
        engine_display: crate::llm::engine::EngineDisplayInfo {
            engine_name: "e".to_string(),
            model: "m".to_string(),
            ..crate::llm::engine::EngineDisplayInfo::default()
        },
        token_totals: sample_token_totals(),
        cost_total_text: Some("0.12 USD".to_string()),
        context_usage_text: Some("64.2K (45%)".to_string()),
        ..TuiState::new()
    };
    let wide = render_row(69, |frame, area| {
        draw_footer_readout_row(frame, area, &state)
    });
    assert_eq!(wide.trim(), "↑12.3K (66%) ↓2.4K · 0.12 USD · 64.2K (45%)");
    let tight = render_row(14, |frame, area| {
        draw_footer_readout_row(frame, area, &state)
    });
    assert!(
        !tight.contains('↑') && !tight.contains("USD") && tight.contains("64.2K (45%)"),
        "{tight:?}"
    );
}

#[test]
fn readout_keeps_at_least_three_columns_to_the_hints() {
    let hints = [
        FooterHint {
            key: Some("enter"),
            description: "send",
            alert: false,
        },
        FooterHint {
            key: Some("F1"),
            description: "help",
            alert: false,
        },
    ];
    let hints_text = " enter send · F1 help";
    let usage = "64.2K (45%)";
    for width in 20..60u16 {
        let line = render_row(width, |frame, area| {
            draw_footer_hints(frame, area, &hints, &Default::default(), None, Some(usage));
        });
        if let Some(usage_start) = line.find(usage) {
            let hints_end = line.find("help").expect("hints") + "help".len();
            assert!(
                usage_start >= hints_end + 3 && line.starts_with(hints_text),
                "width {width}: {line:?}"
            );
        } else {
            assert!(
                width < (hints_text.len() + usage.len() + 3) as u16,
                "width {width}: {line:?}"
            );
        }
    }
}

#[test]
fn hints_are_dropped_whole_instead_of_being_cut() {
    let hints = [
        FooterHint::key("enter", "send"),
        FooterHint::key("ctrl-c", "quit"),
        FooterHint::key("F1", "help"),
    ];
    let render = |width| {
        render_row(width, |frame, area| {
            draw_footer_hints(frame, area, &hints, &Default::default(), None, None);
        })
    };
    assert_eq!(render(40).trim_end(), " enter send · ctrl-c quit · F1 help");
    assert_eq!(render(30).trim_end(), " enter send · ctrl-c quit");
    assert_eq!(render(20).trim_end(), " enter send");
    assert_eq!(render(8).trim_end(), " enter s");
}
