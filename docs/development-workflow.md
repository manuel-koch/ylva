# Development workflow

## macOS developer setup (Homebrew)

Ylva's supported development platform is macOS. A Homebrew-managed Rust setup
needs the compiler, the coverage runner and LLVM tools, and the dependency
security auditor:

```shell
brew install rust cargo-llvm-cov llvm cargo-audit
```

- `cargo-llvm-cov` runs the coverage gate
- `llvm` provides the matching `llvm-cov` and `llvm-profdata` tools
- `cargo-audit` is needed for `make audit`

## Linux developer setup

For local development and verification on glibc Linux (x86_64 or aarch64), use
`rustup` for the Rust toolchain plus `rustup component add llvm-tools-preview`
as the `llvm-tools-preview` source, and install `cargo-llvm-cov` and
`cargo-audit` through `cargo install`. The confirmed native packages for a
clean build and full unprivileged test run are `ca-certificates`, `gcc`,
`libc6-dev`, and `git` (Debian/Ubuntu names). Run the test suite unprivileged:
root bypasses the mode-`000` skills fixtures (see
[known test issues](./known-test-issues.md#root-can-bypass-linux-permission-fixtures)).

CI verifies all three supported runners identically (see
[Continuous integration](#continuous-integration-and-releases)). The same
toolbox serves the macOS `verify-macos-arm64` job and the Linux platform
verification jobs (`format-check`, `lint`, `test-coverage`, conditional `audit`).

No `rustup` installation is required for the macOS setup. Add these lines to your
shell startup file (for example, `~/.zshrc`) so coverage can find Homebrew's
LLVM tools when running `make test-coverage`:

```shell
export LLVM_COV="$(brew --prefix llvm)/bin/llvm-cov"
export LLVM_PROFDATA="$(brew --prefix llvm)/bin/llvm-profdata"
```

Open a new shell after updating the file. If you also have `rustup` installed,
check that `command -v cargo` and `command -v rustc` select Homebrew's toolchain
before running the targets below.

To assist AI discovering content and relations of Ylva sourcecode we use `graphify`.
Install it via `uv tool install graphifyy`.
See make targets `graphify-update` and `graphify-watch`.

## Workflow

After implementing new functionality or fixing bugs, run `make format lint` and the
single mandatory test gate, `make test-coverage`.

`make test-coverage` runs the full test suite and enforces the coverage
threshold, so running `make test` in addition is redundant and is not required.

When dependencies change (`Cargo.toml` or `Cargo.lock`), also run `make audit`
(see [Dependency audit](#dependency-audit)).

When an implementation change can materially alter which calls existing persistent
`grants.toml` entries approve, bump `GRANT_SEMANTICS_REVISION` in
[`src/config/workspace_trust.rs`](../src/config/workspace_trust.rs). This requires
review and renewed workspace trust even when the file is unchanged; do not bump it
for unrelated changes. See
[ADR-0008](./architecture-design-records/0008-include-grant-semantics-in-workspace-trust.md).

The [styleguide](./styleguide.md) is authoritative for the UX/UI of TUI elements and,
where applicable, the CLI. Code changes that add or alter such elements follow it.
A deliberate deviation updates the styleguide in the same commit.

For new features come up with appropriate test case(s) to verify them.

Bugfixes MUST add or strengthen a test that fails before the fix and passes after ( RED before
GREEN ).

If test runs exhibit flaky results/errors, the tests must be fixed immediately,
don't postpone fixing (pre-existing) flaky tests!

Coverage threshold: **≥80% aggregate line coverage** is enforced by
`make test-coverage` (below the threshold the command fails).

The following `make` targets are available:

```shell
make format                          # Enforce consistent formatting on known files
make format-check                    # Verify formatting without changing files (cargo fmt --check + rumdl check)
make format-rust                     # Enforce consistent formatting on Rust files
make format-markdown                 # Enforce consistent formatting on Markdown files
make install-git-hooks               # Install lefthook git hooks and the commit message template
make uninstall-git-hooks             # Remove the git hooks and the commit message template
make test-git-conventions            # Test scripts/check-git-conventions.sh
make lint                            # cargo check + cargo clippy — fix all warnings before committing
make test-coverage                   # mandatory final test gate: run tests + print per-file coverage summary; fails if <80%
make test-coverage-missing           # same as test-coverage but also prints uncovered line numbers
make test                            # optional: cargo test — all tests must pass (no coverage check)
make test-e2e-persistence              # run live-provider persistence tests; missing variables fail
make build-debug                     # cargo build (debug)
make build-debug-and-run             # build debug binary and launch it
make build-debug-and-run-with-logs   # build debug binary and launch it with tracing logs enabled
make build-release                   # cargo build (release)
make build-release-and-run           # build release binary and launch it
make install                         # cargo install --path . → ~/.cargo/bin/ylva
make audit                           # cargo audit — fails on RustSec vulnerabilities in Cargo.lock
make outdated-dependencies           # cargo update --dry-run — show available upgrades
make upgrade-dependencies            # cargo update — apply dependency upgrades to Cargo.lock
make render-all-diagrams             # Render missing or outdated diagram SVGs with Docker
make build-docker                    # build the preliminary local image ylva:local for this host
```

The `Makefile` at the workspace root is the source of truth for `make` targets.
This section is a documentation mirror — when a target is added, removed, renamed,
or its command changes, update this section in the same commit (see
[AGENTS](../AGENTS.md) → *Docs are part of the change set*).
Other documents that reference `make` targets must delegate here rather than
re-list targets, otherwise the lists drift the next time the `Makefile` changes.

## Issue tracking (Beads)

Issues, features and follow-up work are tracked with `bd` (Beads); see
[backlog issues](./backlog-issues.md) for commands and storage. The consent rules in
[AGENTS](../AGENTS.md) (no commits, branches or pushes without explicit consent)
always win over Beads' own session-close guidance.

When ending a Beads-tracked piece of work:

1. File beads for remaining or follow-up work.
2. Run the [verification gates](#workflow) if code changed.
3. Update bead status: close finished work, update in-progress items.
4. Do not commit, push or run `bd dolt push` without consent. Report `git status` and
   the proposed commands instead. With consent, run `git pull --rebase`,
   `bd dolt push`, `git push`, then `git status`.
5. Hand off: summarize changes, validation, bead status and any blocked step. If a
   required sync or push is blocked, stop and report the exact command and error.

## Git hooks and conventions

Decisions are recorded in
[ADR-0001](./architecture-design-records/0001-use-lefthook-and-conventional-commits-for-git-conventions.md).
Install [lefthook](https://github.com/evilmartians/lefthook) (e.g. `brew install lefthook`),
then run `make install-git-hooks`. It installs the hooks and sets
`commit.template` to [`.gitmessage`](../.gitmessage).

Rules (implemented once in `scripts/check-git-conventions.sh`, shared with CI):

- no commits on `main` (skipped on detached HEAD and during rebase, merge or cherry-pick)
- branch names are `main` or `<prefix>/<lowercase-kebab>` with prefix one of
  `feature bugfix hotfix release chore docs refactor test`
- commit messages are [Conventional Commits](https://www.conventionalcommits.org/):
  `type(scope)!: description` with type one of
  `feat fix docs style refactor perf test build ci chore revert`; merge, revert,
  `fixup!`/`squash!` messages and trailers (e.g. `Co-authored-by`) are accepted
- pre-commit also runs `cargo fmt --check` (staged `*.rs`) and `rumdl check` (staged `*.md`);
  lint, tests and audit run only in CI

In an emergency, bypass the hooks with `git commit --no-verify`. Hooks are not a
security boundary: CI re-checks branch name and commit messages, and the `main`
ruleset requires a pull request with passing CI.

## Continuous integration and releases

[`ci.yml`](../.github/workflows/ci.yml) runs for pull requests and pushes to
non-`main` branches, without secrets or live-provider tests. Three architecture-specific jobs run
the same `make format-check`, `make lint`, `make test-coverage`, and conditional `make audit` gate:
`verify-macos-arm64` on `macos-26`, `verify-linux-amd64` on `ubuntu-24.04`, and
`verify-linux-arm64` on `ubuntu-24.04-arm`. The Linux jobs install the confirmed native packages
`ca-certificates`, `gcc`, `libc6-dev`, and `git`. After all three platform jobs finish, the
aggregate `verify` job succeeds only when every platform result is successful; this is the stable
required check for the `main` ruleset. The workflow also runs the git convention checks for the
branch name and every non-merge commit of a pull request, plus `make test-git-conventions`.

Pull requests are merged with merge commits, so each branch commit lands on `main`
and must be conventional. The
[pull request template](../.github/pull_request_template.md) holds the checklist.
[Dependabot](../.github/dependabot.yml) updates `cargo` and GitHub Actions weekly
using the `chore(deps)` prefix; minor/patch Cargo updates and all Actions
updates are grouped into one PR each, major Cargo updates stay separate.

Releases are automated by [release-plz](https://release-plz.dev/)
([ADR-0002](./architecture-design-records/0002-use-release-plz-for-release-automation.md)):
[`release.yml`](../.github/workflows/release.yml) opens a release PR bumping `Cargo.toml`,
`Cargo.lock` and `CHANGELOG.md` from conventional commits; merging it tags `vX.Y.Z` and creates the
GitHub release (no crates.io publishing; `git_only = true` makes release-plz compare against the
latest git tag). [`release-notes.yml`](../.github/workflows/release-notes.yml) runs when a release
is published (or manually via `workflow_dispatch` with a tag). It builds Ylva, runs it headless over
the commits since the previous tag following [release-notes-workflow](./release-notes-workflow.md)
with the restricted profile
[`.github/workflows/release-notes.config.toml`](../.github/workflows/release-notes.config.toml)
(`write`/`edit` only on `release-notes.md`, `bash` only for read-only `git log`/`show`/`diff`), and
replaces the GitHub release body with the curated notes. `CHANGELOG.md` stays release-plz-generated
and is not touched. Repository setup (maintainer, GitHub settings):

- repository secret `RELEASE_PLZ_TOKEN`: fine-grained PAT with contents and
  pull-requests write
- repository secret `OPENROUTER_API_KEY`: provider key for the release-notes job
- ruleset on `main`: require a pull request, the existing convention checks, and the passing
  aggregate `verify` check; allow only the merge-commit method, bypass for the PAT owner

## Diagram rendering

With Docker running, render a Mermaid source from the repository root:

```shell
make docs/diagrams/class-diagram.svg
```

Use `make render-all-diagrams` to render every `docs/diagrams/*.mmd` source
through the same `docs/diagrams/%.svg` pattern recipe. Each SVG depends on its
matching `.mmd` source and renders only when missing or older. Add `-B` to
force rendering. Generated `docs/diagrams/*.svg` files are ignored by Git.

The recipe uses `$<` for the source and `$@` for the target, with `$(notdir ...)`
to select container-relative filenames. Shell command substitutions use `$$`
so Make passes them through to the shell.

## Offline Bash policy replay

See the [sandbox evaluation README](../tests/sandbox_evaluation/README.md) for
exporting Copilot Bash invocations, extending JSON collections, evaluating
approval rules without executing commands, and running the tool tests.

## License headers

Every project-authored source file must carry the project's copyright and
Apache-2.0 license header, including Rust modules, unit and integration tests,
build scripts, shell scripts, and the Makefile. Use the header in
[`src/lib.rs`](../src/lib.rs) as the template, adapting the comment syntax to
the file type. Place it before code and module documentation; for executable
scripts, keep the shebang as the first line and put the header immediately after it.

When creating, splitting, or copying source files, ensure each resulting file
has its own header. Preserve valid existing copyright and license notices.
Generated files are exempt; third-party code retains its upstream notices and
must follow its own licensing terms rather than receiving the project's header.
Check headers as part of reviewing source changes.

## Dependency audit

`make audit` runs `cargo audit` against `Cargo.lock` and must exit 0 before
release. Accepted advisories are listed with a reason comment in
[`.cargo/audit.toml`](../.cargo/audit.toml).
Add an entry only with a reason; vulnerabilities are fixed by updating the
dependency, not ignored.

## Rust linter

Lint suppression (clippy or rustc, e.g. `dead_code`/`unused_variables`) is a
case-by-case call by the user, applied to the specific item that triggers it.
Blanket `#![allow(...)]` attributes are prohibited except for the required
`#![allow(dead_code)]` in
[integration-test shared helpers](#integration-test-shared-helpers-testscommon).
That narrow exception does not apply to ordinary production code.

```rust
#[expect(clippy::too_many_arguments)]
fn some_fn(...) { ... }
```

Outside that shared-helper exception, use `#[expect(...)]`, not `#[allow(...)]`:
it only suppresses the lint while the lint actually fires. Once the code changes
so it no longer fires, rustc warns `unfulfilled_lint_expectations` — remove the
now-obsolete attribute (or replace it with a freshly justified one).

`make lint` runs `--all-features`; also check default-features `cargo clippy`
for suppressions near `#[cfg(feature = ...)]` code, since expectations can be
fulfilled under one feature set and not the other.

### Anti-pattern: "params struct" to silence `too_many_arguments`

Do not introduce a single-use struct whose only job is to pack a function's
arguments together so the function itself takes one struct parameter instead
of many — especially when the body immediately destructures it back into the
same local names, e.g.:

```rust
// Don't do this just to dodge the lint:
struct FooParams<'a> {
    a: &'a str,
    b: bool,
    c: Option<u16>,
}

fn foo(params: FooParams<'_>) {
    let FooParams { a, b, c } = params; // immediately unpacked, no benefit
    ...
}
```

This adds a type and a destructuring block with no readability or reuse
benefit over the plain argument list it replaces. Before reaching for
`#[expect(...)]`, work through these in order:

1. **Extract a real struct** if the arguments are only ever used together as
   one meaningful, reusable value across multiple call sites (a real cohesive
   concept, not a lint dodge) — see `ToolBubbleArgs`/`ToolDonePayload` for
   examples of this being justified.
2. **Split the function** if it is doing more than one job (Fowler's "Long
   Parameter List"/"Long Method" smells) — each half then takes fewer args.
3. **Drop derivable args** — an argument computable from another argument
   already in the list (or from `self`/existing state) doesn't need to be
   passed in separately; compute it inside the function instead.
4. **Move the function onto the type it operates on** (`impl` method) if
   several args are really just that type's own fields — `&self`/`&mut self`
   then replaces those positional args.

Only once none of these genuinely fits — the arguments are unrelated,
single-use, and the function's responsibility is already minimal — suppress
the lint with `#[expect(clippy::too_many_arguments)]` as shown above, rather
than inventing a throwaway struct.

### Anti-pattern: magic values in docstring and strings

We should not add magic values to docstring or string when the real value
is actually a known constant we use in the implementation.
Thos texts will drift when the constant value gets changed !

Either rephrase the text without the constant value ( if that still makes
sense ) or embed the constant value in the docstring ( by reference ) or
format the string when the code runs ( to include the constant value ).

## Sample data and placeholders

Tests, fixtures, documentation examples and plans use neutral placeholders, not
content copied out of a user's report: hosts `example.com`/`example.org`, paths
`/home/user/...` or `./tools/sync.sh`, names `example-skill`.

A borrowed name also reads as a fact: a path from a user's machine looks like a
documented layout, and a version-pinned path looks like a supported dependency.
It is identifying as well — the artefact outlives the report.

Reproduce a user's literal path, host or file name only where the report itself
is the artefact ([backlog issues](./backlog-issues.md)). This rule concerns
*non-secret*, merely identifying content; sensitive values are covered by
[Logging](#logging) and by
[ADR-0003](./architecture-design-records/0003-trust-workspace-configuration-by-content-hash.md).
It applies to content you add or change — do not sweep the repository in an
unrelated commit.

## Logging

Diagnostics are emitted through the `tracing` facade macros
(`trace!`/`debug!`/`info!`/`warn!`/`error!`) with structured fields — never
`println!`/`eprintln!` (console output is user-facing) and never a subscriber
call; `src/logging.rs` owns the subscriber (level filter, a single file in the
`text` or `json` format selected via `--log-format`).

Correlate related events inside a `tracing` span so every log line is
attributable to its context. E.g. tool execution runs inside a `tool_execute`
span (carrying `tool` and `tool_call_id` fields) with a nested `tool_args` span.
See [Reading Ylva logs](./logging.md#text-and-json-logs) for how that context
is rendered. Use spans the same way for other long-running scopes (e.g. a
request/stream), and only for data safe to log.

Persisted work uses an immutable root `session` span. `/clear` replaces the
identity for new work; already-spawned request, tool, compaction, title and writer
tasks retain their original span. Subagent scopes carry `run_id` and
`parent_session_id`, including outcomes and transcript persistence. Instrument
async futures rather than keeping a span-enter guard across an await.
Session logging regressions capture both text and JSON through
`test_support::capture_logs_with_format` under subscriber isolation.

Sensitive values (API keys, credentials) MUST NOT be written to the log: call
sites MUST reduce them to a presence indicator (`set`/`unset`/`???`/`***`) before passing
them to a `tracing` macro.

### Tracing subscriber isolation in tests

See
[known-test-issues.md — Tracing subscriber isolation](known-test-issues.md#tracing-subscriber-isolation-in-tests)
for the root cause, required lock acquisition rules, and `run_locked` usage.

### Process-global cwd mutation in tests

See [known-test-issues.md — cwd mutation](known-test-issues.md#process-global-cwd-mutation-in-tests)
for why tests that read `current_dir()` must also hold `SUBSCRIBER_LOCK`.

## Planned implementations

Each implementation is driven by a dedicated plan document kept in
`docs/plans/<topic>.md` — one file per subject/feature. A plan states:

- the goal and scope (what "done" means),
- an ordered, independently-verifiable task checklist,
- for each task, the tests that must verify it,
- a **documentation step** that lists every `docs/*` file the change touches.

The plan is the source of truth for the work.

## Plan execution

When executing a plan:

- complete tasks in order; verify each via the test suite and linter before
  moving on (Testing Pyramid / TDD semantics).
- each committed change bundles implementation + tests + the **documentation
  update named in the plan's documentation step** — never commit code without
  its doc changes (see [AGENTS](../AGENTS.md) → *Docs are part of the change set*).
- before executing, check the change against the recorded decisions in
  [architecture-design-records](../docs/architecture-design-records/) and keep
  the implementation consistent with them; introduce a new record when the
  change deviates.
- if a plan doc is found to be out of date, update the plan to match the work;
  stale docs are bugs.

A plan step is "done" only when its docs are updated too. Partial completion is
not completion.

## Testing strategy and module layout

Choose test placement by the **boundary being verified**, not by test length,
the number of components involved, or whether the test uses async code:

| Boundary | Location | Access |
|---|---|---|
| Owner-local behavior, edge cases and internal invariants | `src/`, in an owner-local `#[cfg(test)] mod tests` | Private ancestor items and crate-internal APIs |
| Public API contracts and assembled component workflows | Root `tests/` | The library's public API, as an external consumer |
| Executable behavior, including startup and argument dispatch | Root `tests/`, spawning the compiled binary | The executable's inputs, outputs and persisted effects |
| Executable examples of public API usage | Rust documentation examples | Public API through doctests |

Keep both unit and integration coverage. Focus most edge-case checks at the
smallest meaningful owner boundary; use integration scenarios to verify wiring
and externally observable contracts rather than repeat every internal case.
Cross-owner assertions can remain at an internal facade when they check
crate-internal collaboration, not an external contract.

Prefer observable behavior over implementation details. Private access is
useful for internal invariants, but do not expose production internals solely
to let integration tests reach them. Integration tests import library items
through `ylva`; they cannot import items from `src/main.rs`. Keep reusable
behavior in the library and executable assembly in a thin `main.rs`.

### Organizing suites

Small, cohesive suites may stay inline at the end of their implementation file.
When a suite obscures its owner or has distinct responsibilities, extract it
without changing its testing boundary:

```text
src/
  engine.rs                 # implementation and #[cfg(test)] mod tests;
  engine/
    tests.rs                # owner-local fixtures and mod routing;
    tests/
      routing.rs            # responsibility-specific unit suite
  test_support.rs           # helpers shared only by unit suites
tests/
  agent_workflow.rs         # integration-test target and shared local fixtures
  agent_workflow/
    cancellation.rs         # explicitly included child suite
  cli_version.rs            # executable-level contract
```

A `tests/` directory under `src/` has no special Cargo meaning: it contains
ordinary modules included by the owner. Gate the owner-local test module with
`#[cfg(test)]`; its descendants and local fixtures inherit that gate.
There is no mandatory line-count threshold for splitting suites.

Cargo discovers root `tests/*.rs` files as separate test crates/executables.
Group related scenarios into a target with explicitly declared child modules
instead of creating a target for every scenario. Child files are not separate
targets; see the existing `tests/tools_agent_loop.rs` and
`tests/tui_render_state.rs` layouts below.

Share fixtures at the narrowest useful scope: the local suite first,
`src/test_support.rs` for multiple unit owners, and `tests/common` for multiple
integration targets. Do not duplicate helpers across those suites.

### Deterministic test dependencies

Default tests must work offline and without developer-specific configuration.
Use temporary directories, mock providers or loopback mock servers, and
controlled time where timing is part of the behavior. Isolate spawned binaries
with an environment allowlist and temporary working directory/Ylva home, as
described below. Real-provider scenarios must be explicit opt-in tests.
Generate representative large inputs instead of depending on an unrelated
production file's size or contents. Coordinate asynchronous workflows through
observable completion, events or explicit gates with bounded waits; a fixed
sleep is not proof that a turn completed. Optional platform-tool corroboration
must be explicit opt-in, not a default test that silently passes without tools.

Tests in the same test executable share process-global state and can run
concurrently. Follow the subscriber and cwd isolation rules in
[known-test-issues.md](known-test-issues.md), and avoid changing the test runner's
environment when a subprocess environment or injected dependency can express
the same scenario.

This layout follows the
[Rust Book's test organization guidance](https://doc.rust-lang.org/book/ch11-03-test-organization.html),
with the intentional shared-helper convention below.

## Integration-test shared helpers (`tests/common`)

Shared test-support code lives in `tests/common.rs` and is pulled into each
integration test (`tests/*.rs`) via `mod common;`, with helpers reached as
`common::<item>`.

- **Location.** `tests/common.rs`, **not** `tests/common/mod.rs` — a
  `tests/common.rs` + `tests/common/` directory pair is the established layout;
  adding `tests/common/mod.rs` collides and triggers `E0761]::file for module
  \`common\` found at both ...`.
  Cargo also discovers `tests/common.rs` as a standalone zero-test target.
  This is an accepted tradeoff of the project's file-per-module convention;
  the Rust Book's `tests/common/mod.rs` alternative avoids that extra target,
  but must not coexist with `tests/common.rs`.
- **Submodules.** Larger helpers go in `tests/common/<name>.rs` and are wired
  from `tests/common.rs` with `#[path = "common/<name>.rs"] pub mod <name>;`
  (see `mock_llm_server`).
- **Dead code.** Cargo compiles `tests/common.rs` into *every* test crate that
  declares `mod common;`, so any helper unused by a given test crate would warn
  as dead code. Therefore `tests/common.rs` and every submodule under
  `tests/common/` must start with `#![allow(dead_code)]`
  (see `tests/common/mock_llm_server.rs` for the established form). This is the
  narrow exception to the [Rust linter](#rust-linter) suppression rules;
  those rules still apply outside these shared helpers.
- **No duplication.** Add a new shared helper to `tests/common.rs` (small) or a
  new `tests/common/<name>.rs` submodule (larger); never copy a helper across
  test files. SSOT applies here.

### Spawning the compiled binary in an integration test

Most integration tests drive an `AgentLoop` in-process. When the behavior under
test only exists in the assembled product — argument parsing, provider
selection from the environment, or where a file lands under `${YLVA_HOME}` — spawn
the real binary instead:

- Launch it via `Command::new(env!("CARGO_BIN_EXE_ylva"))` (see
  `tests/cli_version.rs` for the minimal form, and
  `tests/store_persistence_e2e.rs` for the full pattern).
- Give it a `tempfile::TempDir` as **both** `YLVA_HOME` (`Command::env`) and its
  working directory (`Command::current_dir`). `YLVA_HOME` names the Ylva home
  directly, so state lives under `<tempdir>/chats` and `<tempdir>/profiles`.
  The fixed cwd makes any cwd-derived key deterministic. `YLVA_HOME` redirects
  Ylva's state and nothing else.
- Point it at a `common::mock_llm_server::MockLlmServer` through the same
  environment variable a user would use (`OLLAMA_BASE_URL`).
- Isolate the child's environment with an **allowlist**: `Command::env_clear()`
  first, then re-add only what the binary needs (`PATH`, `YLVA_HOME`, and the
  variables the test itself is exercising). A blocklist of `env_remove` calls
  stops isolating the test the day a variable is added or renamed, so nothing
  from the developer's or CI's ambient environment may survive by default.
- Because `Command::output()` blocks, run it from `spawn_blocking` under a
  `#[tokio::test(flavor = "multi_thread")]`, otherwise the mock server's accept
  loop is starved.
- **Live-provider variants.** Add `#[ignore]`d tests that forward whichever of
  `OLLAMA_*`/`OPENROUTER_*` the *test runner's own* environment already has
  (the names `tests/e2e/*/.envrc` export) into the same assertion helper, and
  fail with a clear configuration error when the required variable is unset.
  CI stays offline because the variants remain ignored; a developer who
  `direnv allow`ed one of the `tests/e2e/*` directories runs
  `cargo test --test store_persistence_e2e -- --ignored` against a real backend
  with no duplicated wiring or assertions.

## Unit-test shared helpers (`src/test_support.rs`)

Large owner-local suites use `#[cfg(test)] mod tests;` with `<owner>/tests.rs`;
responsibility-specific descendants live under `<owner>/tests/`, sharing fixtures from that local
parent (see `src/llm/engine/tests.rs`, `src/tui_reducer_state/tests.rs` and
`src/presenter/tests.rs`). Presenter cross-input effect-order assertions remain at the facade,
alongside shared local fixtures; its keyboard, mouse, domain and bubble suites live in
`presenter/tests/`. Public live/serialized/replayed tool-bubble buffer comparisons live in
`tests/tui_render_state/roundtrip.rs`, alongside the external rendering contracts. Driver
frame/title/history orchestration and cross-owner clarify routing assertions remain in
`tui_driver/tests.rs`, alongside shared fixtures; effects, input, models, terminal and update suites
live in `tui_driver/tests/`. Widget rendering suites follow the bubble, chat, footer, help and
tool-bubble owners under `tui_widgets/`; small pure selection, diff and path-label suites remain
beside their implementations. `tests/tui_render_state.rs` retains its integration target. Large
highlighting inputs are generated deterministically rather than read from implementation files.
Internal cache invalidation, layout identity, build-count and selection-storage reuse assertions
live in `src/render/cache_tests.rs`; integration suites retain visible rendering, selection and
driver workflows. Its explicitly declared descendants under `tests/tui_render_state/` cover cache,
bubbles, selection, overlays, subagent views and round trips; the target parent retains shared
fixtures. `tests/tools_agent_loop.rs` follows the same pattern, with queue/approval, cancellation
and subagent suites under `tests/tools_agent_loop/`. Descendants are not separate Cargo test
targets. Use `#[path = "<target>/<suite>.rs"] mod <suite>;` in the target parent: integration-test
roots resolve a plain `mod <suite>;` beside the root file, not under its same-named directory.
Persistence event, session-file, writer, replay, archive-transition and maintenance suites live
under `store/tests/`, with shared fixtures and cross-owner lifecycle assertions in `store/tests.rs`.
Sandbox suites live beside their private rule, path, command and network owners under
`sandbox/<owner>/tests.rs`, keeping private helpers private; they share the sandbox fixture from
`sandbox/tests.rs`, which also holds cross-owner assertions. Small boundary suites can remain beside
the extracted implementation (see `src/agent/tools/read/stream.rs` and
`src/agent/tools/read/windows.rs`). Cross-owner assertions stay at the facade. Agent unit fixtures
and cross-owner assertions live in `agent/tests.rs`, with request, compaction-update, queue,
execution, subagent and runtime suites under `agent/tests/`. Message and protocol tests follow their
owners; Context retains transcript tests with projection, recovery and token descendants.
`agent/runtime/tests.rs` checks handler control-flow outcomes directly. Request-fragment accumulator
cases live directly under `agent/request.rs`; command-dispatch logging remains at the agent runtime
facade, not the protocol type owner. Agent-type selection is tested at `agent_factory`, while
compiled binary tests verify startup dispatch and controlled stdin behavior.

Mixed configuration, lifecycle, protocol and rendering responsibilities use
owner-local suites under `agent_factory/tests/`, `agent/compaction/tests/`,
`config/profile/tests/`, `http/tests/`, `llm/openai_compatible_provider/tests/`
and `agent/tools/tests/`. Keep fixtures and cross-responsibility assertions in
each owner's `tests.rs`; responsibility-specific descendants do not become
independent Cargo targets.

Helpers shared only by unit tests (`#[cfg(test)]` modules inside `src/*.rs`)
live in `src/test_support.rs`, wired from `src/lib.rs` via
`#[cfg(test)] mod test_support;` so the module is compiled into test builds
only. It also owns `assert_all_properties_have_descriptions`, shared across
tool-schema suites. Its tracing helpers include `SharedLog` and `capture_logs`: `SharedLog` is a
synchronous in-memory `tracing` writer, and `capture_logs` runs an async body
under it and returns the captured text. The in-memory buffer is deliberate — a
file-backed `tracing_appender::non_blocking` writer races its worker thread, so
its output is not deterministic point-in-time.

Since integration tests run in their own crate, they cannot use this module —
shared integration-test helpers go in `tests/common` (see above). Never copy
`SharedLog`/`capture_logs` (or any other helper) into a per-module test block;
SSOT applies here as well.

## `cfg(test)` does not reach library code from integration tests

See
[known-test-issues.md — cfg(test) does not reach library code](known-test-issues.md#cfgtest-does-not-reach-library-code-from-integration-tests)
for the explanation and the required abstraction pattern.
