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

use crate::events::AppAction;
use crate::stop_signal::StopSignals;
use base64::Engine as _;
use crossterm::cursor::{Hide, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen, SetTitle,
};
use ratatui::{backend::CrosstermBackend, Terminal};
use std::io::{self, Write};
use tokio::sync::mpsc;

/// Abstracts writing text to the OS clipboard so the Driver can be tested
/// without side-effects on the host machine.
pub trait ClipboardSink: Send {
    /// Copy `text` to the clipboard and report which channel took it, or why
    /// the copy failed.
    fn write_text(&mut self, text: String) -> ClipboardOutcome;
}

/// Result of one clipboard copy routed by `[tui] clipboard`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardOutcome {
    /// The system clipboard holds the text.
    CopiedToSystemClipboard,
    /// The OSC 52 sequence was written to the terminal; whether the host
    /// terminal honors it is outside Ylva's control, so this is not a
    /// confirmation.
    EmittedViaOsc52,
    /// Nothing to write to: no clipboard provider exists (for example a
    /// container without a display).
    FailedNoClipboard,
    /// A clipboard write failed for a reason other than a missing provider
    /// (occupied, conversion failure, cap exceeded, terminal write error).
    FailedOther,
}

/// Classifies a native clipboard error once, so both copy sites share the
/// same failure semantics. Logs one diagnostic describing the failure.
fn clipboard_failure_outcome(error: &arboard::Error, text_len: usize) -> ClipboardOutcome {
    tracing::warn!(reason = %error, text_len = text_len, "Clipboard write failed");
    match error {
        arboard::Error::ClipboardNotSupported | arboard::Error::ContentNotAvailable => {
            ClipboardOutcome::FailedNoClipboard
        }
        arboard::Error::ClipboardOccupied
        | arboard::Error::ConversionFailure
        | arboard::Error::Unknown { .. } => ClipboardOutcome::FailedOther,
        _ => ClipboardOutcome::FailedOther,
    }
}

/// Retains one clipboard owner across writes. Linux serves clipboard contents
/// from the owner, so dropping it after each copy can make the text disappear.
fn write_with_retained_owner<Owner, Error>(
    owner: &mut Option<Owner>,
    text: String,
    create: impl FnOnce() -> Result<Owner, Error>,
    write: impl FnOnce(&mut Owner, String) -> Result<(), Error>,
) -> Result<(), Error> {
    if owner.is_none() {
        *owner = Some(create()?);
    }
    write(owner.as_mut().expect("clipboard owner initialized"), text)
}

/// Production implementation that delegates to [`arboard`].
#[derive(Default)]
pub struct ArboardClipboard {
    owner: Option<arboard::Clipboard>,
}

/// Hard cap on the OSC 52 payload; larger selections fail rather than risk
/// starving terminals with a truncated copy. Well below the terminal-side
/// limits of mainstream OSC 52 implementations.
pub const OSC_52_MAX_BYTES: usize = 100_000;

/// Emits `[tui] clipboard = "osc52"` copies as an OSC 52 escape sequence so
/// the *host* terminal receives the text. Works without any display server
/// (containers, SSH) but the terminal must support OSC 52; the write is never
/// acknowledged, so this channel cannot confirm success.
#[derive(Default)]
pub struct Osc52Clipboard;

impl Osc52Clipboard {
    /// Builds the raw OSC 52 set-clipboard sequence for `text`.
    pub(super) fn sequence(text: &str) -> String {
        format!(
            "\x1b]52;c;{}\x07",
            crate::agent::tools::STANDARD_BASE64.encode(text.as_bytes())
        )
    }
}

impl ClipboardSink for Osc52Clipboard {
    fn write_text(&mut self, text: String) -> ClipboardOutcome {
        if text.len() > OSC_52_MAX_BYTES {
            tracing::warn!(
                text_len = text.len(),
                cap = OSC_52_MAX_BYTES,
                "OSC 52 payload exceeded the cap; copy rejected"
            );
            return ClipboardOutcome::FailedOther;
        }
        let mut stdout = io::stdout();
        let result = stdout
            .write_all(Osc52Clipboard::sequence(&text).as_bytes())
            .and_then(|()| stdout.flush());
        if let Err(error) = result {
            tracing::warn!(%error, text_len = text.len(), "OSC 52 write to the terminal failed");
            return ClipboardOutcome::FailedOther;
        }
        ClipboardOutcome::EmittedViaOsc52
    }
}

impl ClipboardSink for ArboardClipboard {
    fn write_text(&mut self, text: String) -> ClipboardOutcome {
        let text_len = text.len();
        let write = write_with_retained_owner(
            &mut self.owner,
            text,
            arboard::Clipboard::new,
            |clipboard, text| clipboard.set_text(text),
        );
        match write {
            Ok(()) => ClipboardOutcome::CopiedToSystemClipboard,
            Err(error) => clipboard_failure_outcome(&error, text_len),
        }
    }
}

/// No-op clipboard used in tests so that no OS clipboard is touched.
pub struct NoopClipboard;

impl ClipboardSink for NoopClipboard {
    fn write_text(&mut self, _text: String) -> ClipboardOutcome {
        ClipboardOutcome::CopiedToSystemClipboard
    }
}

/// `[tui] clipboard = "auto"` routing: try native first, fall back to the
/// OSC 52 emission when native cannot take the text, and stick to whichever
/// channel first succeeded so later copies keep one consistent toast wording.
pub struct AutoClipboard<N, O> {
    native: N,
    osc52: O,
    /// Channel the most recent successful write used, persisted across
    /// copies; `None` until one channel takes the text.
    channel: Option<AutoChannel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AutoChannel {
    Native,
    Osc52,
}

impl<N, O> Default for AutoClipboard<N, O>
where
    N: Default,
    O: Default,
{
    fn default() -> Self {
        AutoClipboard {
            native: N::default(),
            osc52: O::default(),
            channel: None,
        }
    }
}

#[cfg(test)]
impl<N, O> AutoClipboard<N, O>
where
    N: ClipboardSink,
    O: ClipboardSink,
{
    #[cfg(test)]
    fn new(native: N, osc52: O) -> Self {
        AutoClipboard {
            native,
            osc52,
            channel: None,
        }
    }

    /// Channel the most recent successful write used, for tests.
    #[cfg(test)]
    fn sticky_channel(&self) -> Option<AutoChannel> {
        self.channel
    }
}

impl<N, O> ClipboardSink for AutoClipboard<N, O>
where
    N: ClipboardSink,
    O: ClipboardSink,
{
    fn write_text(&mut self, text: String) -> ClipboardOutcome {
        if self.channel == Some(AutoChannel::Osc52) {
            return self.osc52.write_text(text);
        }
        let native_outcome = self.native.write_text(text.clone());
        match native_outcome {
            ClipboardOutcome::CopiedToSystemClipboard => {
                self.channel = Some(AutoChannel::Native);
                native_outcome
            }
            ClipboardOutcome::EmittedViaOsc52 => {
                self.channel = Some(AutoChannel::Osc52);
                native_outcome
            }
            // Native failed; offer the same text to the host terminal instead.
            ClipboardOutcome::FailedNoClipboard | ClipboardOutcome::FailedOther => {
                let fallback_outcome = self.osc52.write_text(text);
                if fallback_outcome == ClipboardOutcome::EmittedViaOsc52 {
                    self.channel = Some(AutoChannel::Osc52);
                }
                fallback_outcome
            }
        }
    }
}

/// The clipboard sink `[tui] clipboard` selects for one TUI session. A dedicated
/// enum instead of `Box<dyn ClipboardSink>` keeps every channel concrete and
/// testable while the trait object still flows through the event loop.
pub enum SelectedClipboard {
    Native(ArboardClipboard),
    Osc52(Osc52Clipboard),
    Auto(Box<AutoClipboard<ArboardClipboard, Osc52Clipboard>>),
}

/// Choose the clipboard sink `[tui] clipboard` selects for one TUI session.
pub fn clipboard_sink_for_mode(mode: crate::config::ClipboardMode) -> SelectedClipboard {
    match mode {
        crate::config::ClipboardMode::Native => {
            SelectedClipboard::Native(ArboardClipboard::default())
        }
        crate::config::ClipboardMode::Osc52 => SelectedClipboard::Osc52(Osc52Clipboard),
        crate::config::ClipboardMode::Auto => SelectedClipboard::Auto(Box::default()),
    }
}

impl ClipboardSink for SelectedClipboard {
    fn write_text(&mut self, text: String) -> ClipboardOutcome {
        match self {
            SelectedClipboard::Native(sink) => sink.write_text(text),
            SelectedClipboard::Osc52(sink) => sink.write_text(text),
            SelectedClipboard::Auto(sink) => sink.write_text(text),
        }
    }
}

const DEFAULT_TERMINAL_TITLE: &str = "Ylva Agent Harness";

/// Format the terminal title without allowing model output to inject terminal
/// control characters into the title escape sequence.
pub(super) fn format_terminal_title(session_title: Option<&str>) -> String {
    let sanitized_title = session_title
        .unwrap_or_default()
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if sanitized_title.is_empty() {
        DEFAULT_TERMINAL_TITLE.to_string()
    } else {
        format!("{sanitized_title} - {DEFAULT_TERMINAL_TITLE}")
    }
}

pub(super) fn set_terminal_title(session_title: Option<&str>) -> io::Result<()> {
    let mut stdout = io::stdout();
    execute!(stdout, SetTitle(format_terminal_title(session_title)))
}

/// Saves and restores the title around the TUI session where the terminal
/// supports the standard xterm title stack controls.
pub(super) struct TerminalTitleGuard;

impl TerminalTitleGuard {
    pub(super) fn new() -> io::Result<Self> {
        let mut stdout = io::stdout();
        write!(stdout, "\x1b[22;0t")?;
        stdout.flush()?;
        Ok(Self)
    }
}

impl Drop for TerminalTitleGuard {
    fn drop(&mut self) {
        let result = (|| -> io::Result<()> {
            let mut stdout = io::stdout();
            write!(stdout, "\x1b[23;0t")?;
            stdout.flush()
        })();
        if let Err(error) = result {
            tracing::debug!(%error, "could not restore the terminal title");
        }
    }
}

#[cfg(test)]
thread_local! {
    static RESTORE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static GUARD_DROP_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// RAII guard restoring the terminal to its pre-TUI state.
pub(super) struct TerminalGuard;

pub(super) fn initialize_terminal(
) -> io::Result<(TerminalGuard, Terminal<CrosstermBackend<io::Stdout>>)> {
    initialize_with_guard(enable_raw_mode, || {
        install_restoring_panic_hook();
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            Hide,
            EnableMouseCapture,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES),
            EnableBracketedPaste,
            SetTitle(format_terminal_title(None)),
        )?;
        Terminal::new(CrosstermBackend::new(stdout))
    })
}

/// Creates the restoring guard as soon as raw mode is enabled, so a failure in
/// any later setup step still restores the terminal.
fn initialize_with_guard<T>(
    enable_raw: impl FnOnce() -> io::Result<()>,
    setup: impl FnOnce() -> io::Result<T>,
) -> io::Result<(TerminalGuard, T)> {
    enable_raw()?;
    let guard = TerminalGuard;
    let value = setup()?;
    Ok((guard, value))
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        #[cfg(test)]
        GUARD_DROP_COUNT.with(|count| count.set(count.get() + 1));
        restore_terminal();
    }
}

/// Undo every terminal mode the TUI enabled. Idempotent and best-effort, so it
/// is safe to call from the guard, a panic hook and a signal handler alike.
fn restore_terminal() {
    #[cfg(test)]
    RESTORE_COUNT.with(|count| count.set(count.get() + 1));
    let _ = execute!(
        io::stdout(),
        LeaveAlternateScreen,
        Show,
        DisableMouseCapture,
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste,
    );
    let _ = disable_raw_mode();
}

/// Restore the terminal before the previous panic hook prints its message, so
/// the message lands on the normal screen and a panic in any thread or task
/// (which the guard never sees) cannot leave mouse capture enabled.
fn install_restoring_panic_hook() {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        restore_terminal();
        previous_hook(panic_info);
    }));
}

/// On SIGHUP restore the terminal and exit immediately. SIGHUP is not a stop
/// request, so it bypasses the graceful stop path. Must run inside a Tokio
/// runtime.
fn install_hangup_restore() -> io::Result<()> {
    let mut hangup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?;
    tokio::spawn(async move {
        if hangup.recv().await.is_some() {
            restore_terminal();
            let hangup_code = u8::from(crate::ExitCode::Hangup);
            crate::run_report::finish(hangup_code);
            std::process::exit(i32::from(hangup_code));
        }
    });
    Ok(())
}

/// Bridge external SIGINT/SIGTERM to `AppAction::StopSignal`. Must run inside a Tokio runtime.
pub(super) fn install_stop_signal_relay(action_tx: mpsc::Sender<AppAction>) -> anyhow::Result<()> {
    let mut stop_signals = StopSignals::install()?;
    install_hangup_restore()?;
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = action_tx.closed() => break,
                received = stop_signals.recv() => {
                    if received.is_none() || action_tx.send(AppAction::StopSignal).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_owner_is_retained_across_writes() {
        #[derive(Default)]
        struct FakeOwner {
            writes: Vec<String>,
        }

        let mut owner = None;
        let mut creations = 0;
        for text in ["first", "second"] {
            write_with_retained_owner(
                &mut owner,
                text.to_string(),
                || {
                    creations += 1;
                    Ok::<_, ()>(FakeOwner::default())
                },
                |owner, text| {
                    owner.writes.push(text);
                    Ok::<_, ()>(())
                },
            )
            .expect("fake clipboard write");
        }

        assert_eq!(creations, 1);
        assert_eq!(owner.expect("retained owner").writes, ["first", "second"]);
    }

    #[test]
    fn dropping_the_guard_restores_the_terminal() {
        RESTORE_COUNT.with(|count| count.set(0));

        drop(TerminalGuard);

        assert_eq!(RESTORE_COUNT.with(std::cell::Cell::get), 1);
    }

    #[test]
    fn restoring_twice_does_not_fail() {
        restore_terminal();
        restore_terminal();
    }

    /// Scripted sinks for the auto-routing tests: one per channel.
    #[derive(Default)]
    struct ScriptedSink {
        outcome: Option<ClipboardOutcome>,
        writes: Vec<String>,
    }

    impl ScriptedSink {
        fn returning(outcome: ClipboardOutcome) -> Self {
            ScriptedSink {
                outcome: Some(outcome),
                writes: Vec::new(),
            }
        }
    }

    impl ClipboardSink for ScriptedSink {
        fn write_text(&mut self, text: String) -> ClipboardOutcome {
            self.writes.push(text);
            self.outcome.expect("outcome scripted")
        }
    }

    #[test]
    fn osc52_sequence_encodes_base64_and_terminates_with_bel() {
        let sequence = Osc52Clipboard::sequence("alpha beta");
        assert!(sequence.starts_with("\x1b]52;c;"));
        assert!(sequence.ends_with("\x07"));
        let payload = sequence
            .strip_prefix("\x1b]52;c;")
            .and_then(|rest| rest.strip_suffix('\x07'))
            .expect("sequence shape");
        use base64::Engine as _;
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(payload)
                .expect("base64 payload"),
            b"alpha beta"
        );
    }

    #[test]
    fn osc52_payload_over_the_cap_is_rejected() {
        let mut clipboard = Osc52Clipboard;
        let outcome = clipboard.write_text("x".repeat(OSC_52_MAX_BYTES + 1));
        assert_eq!(outcome, ClipboardOutcome::FailedOther);
    }

    #[test]
    fn auto_routes_native_success_and_pins_the_channel() {
        let mut auto = AutoClipboard::new(
            ScriptedSink::returning(ClipboardOutcome::CopiedToSystemClipboard),
            ScriptedSink::returning(ClipboardOutcome::EmittedViaOsc52),
        );
        assert_eq!(
            auto.write_text("first".to_string()),
            ClipboardOutcome::CopiedToSystemClipboard
        );
        // Sticky native: the OSC 52 sink is never consulted again.
        assert_eq!(
            auto.write_text("second".to_string()),
            ClipboardOutcome::CopiedToSystemClipboard
        );
        assert_eq!(auto.sticky_channel(), Some(AutoChannel::Native));
        assert!(auto.osc52.writes.is_empty());
        assert_eq!(auto.native.writes, ["first", "second"]);
    }

    #[test]
    fn auto_falls_back_to_osc52_when_native_fails() {
        for native_failure in [
            ClipboardOutcome::FailedNoClipboard,
            ClipboardOutcome::FailedOther,
        ] {
            let mut auto = AutoClipboard::new(
                ScriptedSink::returning(native_failure),
                ScriptedSink::returning(ClipboardOutcome::EmittedViaOsc52),
            );
            assert_eq!(
                auto.write_text("same text".to_string()),
                ClipboardOutcome::EmittedViaOsc52,
                "{native_failure:?}: native failure must offer the text to the terminal"
            );
            assert_eq!(auto.native.writes, ["same text"]);
            assert_eq!(auto.osc52.writes, ["same text"]);
        }
    }

    #[test]
    fn auto_sticks_to_osc52_after_the_first_fallback_success() {
        let mut auto = AutoClipboard::new(
            ScriptedSink::returning(ClipboardOutcome::FailedNoClipboard),
            ScriptedSink::returning(ClipboardOutcome::EmittedViaOsc52),
        );
        assert_eq!(
            auto.write_text("first".to_string()),
            ClipboardOutcome::EmittedViaOsc52
        );
        assert_eq!(
            auto.write_text("second".to_string()),
            ClipboardOutcome::EmittedViaOsc52
        );
        assert_eq!(auto.sticky_channel(), Some(AutoChannel::Osc52));
        assert_eq!(auto.native.writes, ["first"], "native is tried once");
        assert_eq!(auto.osc52.writes, ["first", "second"]);
    }

    #[test]
    fn auto_notifies_the_failure_when_both_channels_fail() {
        let mut auto = AutoClipboard::new(
            ScriptedSink::returning(ClipboardOutcome::FailedNoClipboard),
            ScriptedSink::returning(ClipboardOutcome::FailedOther),
        );
        assert_eq!(
            auto.write_text("lost".to_string()),
            ClipboardOutcome::FailedOther
        );
        assert_eq!(auto.sticky_channel(), None);
    }

    #[test]
    fn auto_routes_osc52_native_success_pins_osc52_channel() {
        // A scripted native sink returning EmittedViaOsc52 is unrealistic for
        // production Arboard — the sticky pinning covers the generic contract.
        let mut auto = AutoClipboard::new(
            ScriptedSink::returning(ClipboardOutcome::EmittedViaOsc52),
            ScriptedSink::returning(ClipboardOutcome::EmittedViaOsc52),
        );
        assert_eq!(
            auto.write_text("first".to_string()),
            ClipboardOutcome::EmittedViaOsc52
        );
        assert_eq!(auto.sticky_channel(), Some(AutoChannel::Osc52));
        let consulted: Vec<String> = Vec::new();
        assert_eq!(
            auto.osc52.writes, consulted,
            "pinned channel skips the fallback"
        );
    }

    #[test]
    fn mode_selection_maps_every_configured_mode() {
        use crate::config::ClipboardMode;
        // Auto and Osc52 own the OSC 52 path; Native holds the arboard sink.
        assert!(matches!(
            clipboard_sink_for_mode(ClipboardMode::Native),
            SelectedClipboard::Native(_)
        ));
        assert!(matches!(
            clipboard_sink_for_mode(ClipboardMode::Osc52),
            SelectedClipboard::Osc52(_)
        ));
        assert!(matches!(
            clipboard_sink_for_mode(ClipboardMode::Auto),
            SelectedClipboard::Auto(_)
        ));
    }

    #[test]
    fn failed_setup_after_raw_mode_drops_the_guard() {
        GUARD_DROP_COUNT.with(|count| count.set(0));

        let result =
            initialize_with_guard(|| Ok(()), || Err::<(), _>(io::Error::other("setup failed")));

        assert!(result.is_err());
        assert_eq!(GUARD_DROP_COUNT.with(std::cell::Cell::get), 1);
    }

    #[test]
    fn failed_raw_mode_does_not_create_a_guard() {
        GUARD_DROP_COUNT.with(|count| count.set(0));

        let result = initialize_with_guard(|| Err(io::Error::other("no tty")), || Ok(()));

        assert!(result.is_err());
        assert_eq!(GUARD_DROP_COUNT.with(std::cell::Cell::get), 0);
    }
}
