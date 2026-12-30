# Known Test Issues

Workarounds and explanations for persistent test-environment quirks.

## Tracing subscriber isolation in tests

### Issue

Concurrent `tracing` subscriber registration corrupts per-callsite interest
caches, causing log events to be silently dropped in test runs.

`with_default(subscriber, ...)` calls `Dispatch::new(subscriber)` internally,
which adds the dispatcher to a process-global `LOCKED_DISPATCHERS` list and
then rebuilds every callsite's interest by ANDing together all live dispatchers
(`Interest::and`). When two tests run `with_default` concurrently, an
INFO-only dispatcher from one test can AND with the DEBUG dispatcher from
`capture_logs`, yielding `Interest::never()` for DEBUG callsites — causing
those events to be silently dropped even though the capturing subscriber is
interested. The same applies to `init_logging`, which calls
`set_global_default` → `rebuild_interest_cache` and can reset callsite
interests globally.

A subtler variant: a callsite is only registered on its **first** access.
`capture_logs` calls `rebuild_interest_cache()` before running the body, which
updates all *already-registered* callsites. But if a concurrent test (without
the lock) first accesses a callsite from a thread with no subscriber, the
callsite is registered with `Dispatch::none()` → `Interest::never()`. Later,
when `capture_logs`'s body hits that callsite, the cached "never" causes the
event to be dropped — `rebuild_interest_cache()` never saw it because it
wasn't registered yet when that was called.

### Workaround

Any unit test that calls `tracing::subscriber::with_default(...)` or
`init_logging(...)` **must** acquire `SUBSCRIBER_LOCK` for the entire duration:

```rust
let _lock = crate::test_support::SUBSCRIBER_LOCK
    .lock()
    .expect("subscriber mutex poisoned");
```

Any test that calls a function exercised by `capture_logs` tests (such as
`read_file`, `write_file`, or `glob_files`) **must** use `run_locked` instead
of `#[tokio::test]`:

```rust
#[test]
fn my_test() {
    crate::test_support::run_locked(async {
        // async test body
    });
}
```

Holding `SUBSCRIBER_LOCK` for the full duration of the `with_default` closure
(and the surrounding `Dispatch` lifetime) serialises subscriber registration
across tests and prevents this class of flaky failure.

Presenter log-capture tests also prime their shared domain-event callsite
inside `capture_logs`, then rebuild interest before the assertion's event.
Other presenter tests can concurrently first-register that same callsite
without a subscriber; refreshing after the priming call completes avoids
the first-registration race. Priming supplements the capture helper's lock;
it does not replace subscriber isolation.

Factory subagent-lifecycle tests also hold the shared lock while exercising
transcript-writing and subagent-driver callsites. Factory subagent-session and agent
session-span capture tests prime shared Store callsites under the capture
subscriber, then rebuild interest before the asserted operations. Store tests
can first-register those callsites without a subscriber; the priming pass keeps
both captured events and their session spans observable under concurrency.

## Process-global cwd mutation in tests

### Issue

`init_logging_relative_filename_uses_current_directory` temporarily changes the
process-global current working directory (`std::env::set_current_dir`) while
holding `SUBSCRIBER_LOCK`. Any test that reads `std::env::current_dir()` without
holding the lock can race with this mutation and observe an unexpected cwd,
causing spurious assertion failures.

### Workaround

Any test that reads or depends on the current working directory **must** also
acquire `SUBSCRIBER_LOCK` for the duration of the read:

```rust
let _lock = crate::test_support::SUBSCRIBER_LOCK
    .lock()
    .expect("subscriber mutex poisoned");
let cwd = std::env::current_dir().expect("cwd");
```

## Hidden temporary-directory ancestors affect path approval

### Issue

`dot_path` checks every component of the resolved absolute path, including
ancestors above the launch directory. The default `tempfile::tempdir()` prefix
is `.tmp`, so otherwise ordinary files below that directory match the rule.
For tests that require visible paths, use a non-hidden temporary-directory
prefix, such as `tempfile::Builder::new().prefix("ylva-").tempdir()`. The sandbox
suites share `make_visible_temporary_directory` for this purpose. Tests of hidden
files should create explicit dot-prefixed components rather than accidentally
matching a hidden fixture ancestor.

## Paused Tokio sleep rounds fractional deadlines

### Issue

Tokio's millisecond timer granularity also applies with a paused clock. A
sampled throttle jitter strictly below its maximum can produce an observed
sleep equal to that maximum after deadline rounding. Web-search throttle tests
therefore allow one timer tick above the calculated interval-plus-jitter bound.
Separate pure tests still enforce the strict random-jitter band. Testing the
observed sleep against the strict jitter bound caused intermittent failures
and poisoned the subscriber lock held by `run_locked_paused`, cascading into
otherwise unrelated tests.

## Session writer releases its file lock asynchronously

### Issue

`Store` spawns a writer task that owns the session file and its nonblocking
exclusive `flock`. Dropping the `Store` only closes the command channel: the
task notices the closure on its next poll and only then drops the file
handle. A test that drops a store and immediately opens the same session file
again — `Store::resume`, `Store::create`, or `Store::clone_session` — can
observe `StoreError::SessionLocked` for the file it just released, which is
flaky rather than deterministic.

### Workaround

After dropping the store, let the Tokio scheduler run the writer task before
re-opening:

```rust
drop(store);
tokio::time::sleep(std::time::Duration::from_millis(50)).await;
// now resume or clone that session
```

The store tests follow this pattern (see
`resume_appends_to_the_existing_file_without_overwriting_it` and the
`cloning_*` tests in `src/store/tests.rs`; append-resume coverage lives in
`src/store/tests/session_file.rs`).

## `cfg(test)` does not reach library code from integration tests

### Issue

The Rust compiler sets `cfg(test)` only for the crate currently being compiled
as a test harness. For integration tests (`tests/*.rs`) the `ylva` library is
compiled as a normal dependency — **`cfg(test)` is NOT set** for library source
files when the caller is an integration test.

Practical consequence: `#[cfg(not(test))]` guards inside `src/` do **not**
prevent execution when called from `tests/*.rs`. Any side-effect that must be
suppressed in tests (OS clipboard writes, network calls, file I/O, …) must be
abstracted via a trait or closure injected by the caller, so integration tests
can pass a no-op implementation while unit tests continue using `#[cfg(test)]`
guards for their own call sites.

### Workaround

Abstract the side-effectful operation behind a trait or callback parameter and
inject a no-op implementation from integration test call sites. Do not rely on
`#[cfg(not(test))]` in library code to suppress behaviour from integration
tests.

## Undrained `AgentLoop` ui channel stalls `run()`

### Issue

`AgentLoop::new` gives the loop a **bounded** `ui_tx` (capacity 100), and each
tool round emits several `UiUpdate`s (`StreamStarted`, `StreamDone`,
`ToolDone`, …). The TUI and CLI drivers drain `ui_rx` while the agent runs, so
production never fills the channel. A test that instead drains `ui_rx` only
**after** `run()` returns does: after roughly 34 tool rounds
`ui_tx.send().await` parks the whole agent loop, the iteration cap never trips,
and `run()` never returns — the test shows up as a timeout hang.

Because such a test usually runs inside `run_locked` (it panics while holding
`SUBSCRIBER_LOCK`), the hang's timeout panic poisons the mutex and cascades
into unrelated tests failing with `subscriber mutex poisoned`.

Raising `MAX_TOOL_USE_ITERATIONS` moves the stall point: a test that fit under
the limit at 30 iterations (31 rounds ≈ 93 of 100 slots) can stall at 50.

### Workaround

Drain `ui_rx` **concurrently** with `run()`, mirroring the drivers: a
`tokio::select!` loop over the run handle and `ui_rx.recv()`, followed by a
non-blocking `try_recv` drain to pick up updates `run()` posted just before it
returned. See `subagent_role_iteration_cap_exceeded_returns_err_not_unstructured_ok`
in `src/agent/tests/subagents.rs` for the pattern. Queue/approval,
cancellation and subagent integration cases retain the `tools_agent_loop`
target, with their implementations under `tests/tools_agent_loop/`.

A test that awaits the agent's join handle while still holding its `AgentLoop`
also hangs: the loop exits only after every `AgentLoop` handle is dropped. Call
`drop(agent)` before `handle.await`; see
`subagent_completion_is_delivered_after_the_subagent_tool_done_that_precedes_it` in
`tests/tools_agent_loop/subagents.rs`.

## Root can bypass Linux permission fixtures

### Issue

The skills tests for unreadable roots and uncomparable resources create
mode-`000` fixtures. Running the suite as root on Linux lets root read those
fixtures anyway, so
`skills::tests::unreadable_roots_directories_and_files_are_visible_omissions`
and
`skills::tests::uncomparable_resources_remain_shadowed_and_warn_without_rejecting_skills`
fail. This is a test-environment mismatch, not a missing native package or a
production permission failure.

### Workaround

Run the Linux test and coverage gates as an unprivileged user with a fresh,
writable `HOME` and writable Cargo target/cache directories. Do not weaken or
skip the permission assertions to accommodate a root run.

## Fixed-delay shutdown can discard an unfinished TUI turn

Closing the action channel tells `run_tui` to stop; it does not wait for an
assistant turn to finish. A fixed delay before closure can expire during cold
tokenizer initialization or a busy test run, leaving only the sent user bubble.
Tests asserting completed output must wait for observable completion before
closing the channel, not merely for elapsed time. See
`typed_enter_creates_sent_user_bubble_and_assistant` in
`tests/tui_render_state/bubbles.rs`, which observes the completed rendered frame.
