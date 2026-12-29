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

//! Opt-in measurement of typed keys through the actual TUI event loop.

use super::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;
use tokio::sync::oneshot;
use ylva::skills::{Skill, SkillCatalog, SkillSource};
// Public completion limits; the implementation's constants are private to the
// library.
const CONTEXT_SCAN_PREFIX_SCALARS: usize = 4_096;
const MAX_QUERY_SCALARS: usize = 256;
const MAX_QUERY_TERMS: usize = 16;

const WIDTH: u16 = 120;
const HEIGHT: u16 = 32;
const REPEATS: usize = 25;
const SPECIAL_NAME: &str = "a-b-c-d-e-f-g-h-i-j-k-l-m-n-o-p";

struct FrameExpectation {
    input: String,
    candidate: Option<&'static str>,
    presented: oneshot::Sender<Instant>,
}

struct BenchmarkBackend {
    inner: InspectableTestBackend,
    expected: Arc<std::sync::Mutex<Option<FrameExpectation>>>,
}

impl Backend for BenchmarkBackend {
    type Error = std::convert::Infallible;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }
    fn append_lines(&mut self, count: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(count)
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)
    }
    fn clear(&mut self) -> Result<(), Self::Error> {
        self.inner.clear()
    }
    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(clear_type)
    }
    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }
    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }
    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()?;
        let presented_at = Instant::now();
        let mut expected = self.expected.lock().expect("frame expectation lock");
        if let Some(expectation) = expected.as_ref() {
            let text = rendered_text(self.inner.backend.buffer());
            let input = text.lines().rev().take(6).collect::<Vec<_>>().join("\n");
            let popup_matches = match expectation.candidate {
                Some(candidate) => text.contains(" Completion ") && text.contains(candidate),
                None => !text.contains(" Completion "),
            };
            if input.contains(&expectation.input) && popup_matches {
                let expectation = expected.take().expect("expectation still armed");
                let _ = expectation.presented.send(presented_at);
            }
        }
        Ok(())
    }
}

fn fixture_catalog() -> SkillCatalog {
    let description = format!("Unicode hint {}", "資料🦀".repeat(300));
    assert!(description.chars().count() <= 1024);
    let names = std::iter::once(SPECIAL_NAME.to_string())
        .chain((0..127).map(|index| format!("skill-{index:03}")));
    let skills: BTreeMap<_, _> = names
        .map(|name| {
            let path = PathBuf::from(format!("/benchmark/skills/{name}/SKILL.md"));
            let skill = Skill {
                name: name.clone(),
                description: description.clone(),
                body: "Example instructions".into(),
                source: SkillSource {
                    logical_path: path.clone(),
                    canonical_path: path,
                    root: PathBuf::from("/benchmark/skills"),
                },
                shadowed: Vec::new(),
                duplicates: Vec::new(),
                raw_bytes: description.len(),
            };
            (name, Arc::new(skill))
        })
        .collect();
    assert_eq!(skills.len(), 128);
    SkillCatalog {
        skills,
        diagnostics: Vec::new(),
    }
}

struct BenchmarkRun {
    actions: mpsc::Sender<AppAction>,
    last_buffer: Arc<std::sync::Mutex<Buffer>>,
    expected: Arc<std::sync::Mutex<Option<FrameExpectation>>>,
    handle: tokio::task::JoinHandle<ylva::TuiState>,
}

impl BenchmarkRun {
    fn new() -> Self {
        let provider = Arc::new(GatedProvider {
            request_started: tokio::sync::Semaphore::new(0),
            release_request: tokio::sync::Semaphore::new(0),
            release_response: Arc::new(tokio::sync::Semaphore::new(0)),
            requests: AtomicUsize::new(0),
        });
        let engine = Arc::new(EngineImpl::new(provider, common::test_engine_config()));
        let factory = ylva::AgentFactory::new(std::collections::HashMap::from([(
            "default".to_string(),
            engine as Arc<dyn Engine>,
        )]))
        .with_skill_catalog(Arc::new(fixture_catalog()), true);
        let (agent, updates) = factory
            .create(&ylva::ProfileConfig::default(), "default", ylva::Role::Root)
            .expect("create benchmark agent");
        assert_eq!(agent.skill_completion_catalog().skills().len(), 128);
        let (inner, last_buffer, _) = InspectableTestBackend::new(WIDTH, HEIGHT);
        let expected = Arc::new(std::sync::Mutex::new(None));
        let backend = BenchmarkBackend {
            inner,
            expected: Arc::clone(&expected),
        };
        let mut terminal = Terminal::new(backend).expect("benchmark terminal");
        let (actions, action_receiver) = mpsc::channel(64);
        let handle = tokio::spawn(async move {
            tui_driver::run_tui(
                &mut terminal,
                agent,
                updates,
                None,
                action_receiver,
                &mut NoopClipboard,
            )
            .await
            .expect("benchmark TUI completed")
        });
        Self {
            actions,
            last_buffer,
            expected,
            handle,
        }
    }

    async fn key(&self, character: char) {
        send(
            &self.actions,
            AppAction::KeyInput(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)),
        )
        .await;
    }

    async fn type_text(&self, text: &str) {
        for character in text.chars() {
            self.key(character).await;
        }
    }

    fn expect_frame(
        &self,
        input: &str,
        candidate: Option<&'static str>,
    ) -> oneshot::Receiver<Instant> {
        let (presented, receiver) = oneshot::channel();
        let previous = self
            .expected
            .lock()
            .expect("frame expectation lock")
            .replace(FrameExpectation {
                input: input.to_string(),
                candidate,
                presented,
            });
        assert!(previous.is_none());
        receiver
    }

    async fn wait(&self, receiver: oneshot::Receiver<Instant>) -> Instant {
        tokio::time::timeout(Duration::from_secs(30), receiver)
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "presented frame timeout:\n{}",
                    rendered_text(&self.last_buffer.lock().unwrap())
                )
            })
            .expect("benchmark backend closed")
    }

    async fn close(self) {
        drop(self.actions);
        tokio::time::timeout(Duration::from_secs(30), self.handle)
            .await
            .expect("benchmark shutdown")
            .expect("benchmark TUI joined");
    }
}

struct Scenario {
    name: &'static str,
    padding: usize,
    prefix: String,
    trigger: char,
    expected_input: String,
    candidate: Option<&'static str>,
}

fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        Scenario {
            name: "broad",
            padding: 0,
            prefix: String::new(),
            trigger: '@',
            expected_input: "@".into(),
            candidate: Some(SPECIAL_NAME),
        },
        Scenario {
            name: "narrow",
            padding: 0,
            prefix: "@skill-12".into(),
            trigger: '6',
            expected_input: "@skill-126".into(),
            candidate: Some("skill-126"),
        },
        Scenario {
            name: "exact",
            padding: 0,
            prefix: "@skill-00".into(),
            trigger: '1',
            expected_input: "@skill-001".into(),
            candidate: Some("skill-001"),
        },
        Scenario {
            name: "no-match",
            padding: 0,
            prefix: "@skill-".into(),
            trigger: 'z',
            expected_input: "@skill-z".into(),
            candidate: None,
        },
    ];
    let terms = (b'a'..b'a' + MAX_QUERY_TERMS as u8)
        .map(|letter| (letter as char).to_string())
        .collect::<Vec<_>>()
        .join("\\ ");
    let mut terms_prefix = format!("@{terms}");
    let last = terms_prefix.pop().expect("last term");
    scenarios.push(Scenario {
        name: "maximum-terms",
        padding: 0,
        prefix: terms_prefix,
        trigger: last,
        expected_input: "l\\ m\\ n\\ o\\ p".into(),
        candidate: Some(SPECIAL_NAME),
    });
    scenarios.push(Scenario {
        name: "maximum-length",
        padding: 0,
        prefix: format!("@{}q", "a".repeat(MAX_QUERY_SCALARS - 3)),
        trigger: 'z',
        expected_input: format!("{}qz", "a".repeat(10)),
        candidate: None,
    });
    for (name, padding, candidate) in [
        (
            "context-below",
            CONTEXT_SCAN_PREFIX_SCALARS - 2,
            Some(SPECIAL_NAME),
        ),
        (
            "context-at",
            CONTEXT_SCAN_PREFIX_SCALARS - 1,
            Some(SPECIAL_NAME),
        ),
        ("context-above", CONTEXT_SCAN_PREFIX_SCALARS, None),
    ] {
        scenarios.push(Scenario {
            name,
            padding,
            prefix: String::new(),
            trigger: '@',
            expected_input: "@".into(),
            candidate,
        });
    }
    scenarios
}

async fn trial(run: &BenchmarkRun, scenario: &Scenario) -> Duration {
    if scenario.padding > 0 {
        // Keep each paste below the collapse threshold while building one visible
        // logical line. The final space makes '@' a fresh token boundary.
        let mut remaining = scenario.padding - 2;
        while remaining > 0 {
            let count = remaining.min(900);
            send(&run.actions, AppAction::Paste("x".repeat(count))).await;
            remaining -= count;
        }
        // Observe a sentinel after the space, then its removal, so the entire
        // context is processed before the measured trigger is sent.
        let receiver = run.expect_frame("Q", None);
        send(&run.actions, AppAction::Paste("v Q".into())).await;
        run.wait(receiver).await;
        let receiver = run.expect_frame("xxxxv", None);
        send(
            &run.actions,
            AppAction::KeyInput(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
        )
        .await;
        run.wait(receiver).await;
    }
    run.type_text(&scenario.prefix).await;
    // Order a fresh presentation barrier behind all preparation actions.
    if !scenario.prefix.is_empty() {
        let receiver = run.expect_frame("!", None);
        run.key('!').await;
        run.wait(receiver).await;
        let before = scenario
            .prefix
            .chars()
            .rev()
            .take(12)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>();
        let before_candidate = match scenario.name {
            "narrow" => Some("skill-120"),
            "exact" | "no-match" => Some("skill-000"),
            "maximum-terms" => Some(SPECIAL_NAME),
            _ => None,
        };
        let receiver = run.expect_frame(&before, before_candidate);
        send(
            &run.actions,
            AppAction::KeyInput(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
        )
        .await;
        run.wait(receiver).await;
    }
    let receiver = run.expect_frame(&scenario.expected_input, scenario.candidate);
    let started = Instant::now();
    run.key(scenario.trigger).await;
    let elapsed = run.wait(receiver).await.duration_since(started);

    // The distinct ordinary character must appear after the measured key,
    // regardless of whether the popup remains visible or is closed.
    let receiver = run.expect_frame("!", None);
    run.key('!').await;
    run.wait(receiver).await;
    send(&run.actions, AppAction::Escape).await;
    wait_for_frame(&run.last_buffer, |buffer| {
        let text = rendered_text(buffer);
        !text.lines().rev().take(6).any(|line| line.contains('!')) && !text.contains(" Completion ")
    })
    .await;
    elapsed
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opt-in release-mode maintainer responsiveness benchmark"]
async fn inline_skill_completion_responsiveness() {
    if cfg!(debug_assertions) {
        panic!("run this benchmark with --release");
    }
    let run = BenchmarkRun::new();
    wait_for_frame(&run.last_buffer, |buffer| {
        rendered_text(buffer).contains("Idle")
    })
    .await;
    let scenarios = scenarios();
    for scenario in &scenarios {
        println!("warming {}", scenario.name);
        trial(&run, scenario).await;
    }
    let mut samples = Vec::new();
    for _ in 0..REPEATS {
        for scenario in &scenarios {
            let elapsed = trial(&run, scenario).await;
            println!("sample,{},{}", scenario.name, elapsed.as_nanos());
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    let percentile = |percent: usize| samples[(samples.len() * percent).div_ceil(100) - 1];
    let within = samples
        .iter()
        .filter(|elapsed| **elapsed <= Duration::from_millis(150))
        .count();
    println!(
        "samples={} unit=nanoseconds p50={} p95={} p99={} max={} within_150ms={:.2}%",
        samples.len(),
        percentile(50).as_nanos(),
        percentile(95).as_nanos(),
        percentile(99).as_nanos(),
        samples.last().unwrap().as_nanos(),
        within as f64 * 100.0 / samples.len() as f64
    );
    println!(
        "profile=release terminal={}x{} architecture={} os={}",
        WIDTH,
        HEIGHT,
        std::env::consts::ARCH,
        std::env::consts::OS
    );
    println!(
        "Record the machine model and commit separately; use an otherwise idle maintainer machine."
    );
    run.close().await;
}
