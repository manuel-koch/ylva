# Implementation notes

This is a contributor reference. Keep details only when code alone does not
explain them: cross-module interactions, constraints or workarounds, and design
decisions behind behavior described in [features](./features.md). Do not add
module inventories, constants or field lists; read the source.

## Inline completion ownership and reconciliation

Completion states belong to an input context and remain separate from candidate-source policy. For
example, the skill reference source projects metadata from the same resolved callable snapshot used
by the loader; it does not create a second eligibility or permission source. Driver reconciliation
compares post-effect draft snapshots with input provenance so paste and history cannot create
completion states. The completion state independently tracks visibility, dismissal, parking,
suppression, unmatched queries, and incomplete escapes. Higher-priority input owners may park a
completion state; when ownership returns, reconciliation revalidates its identity and current draft
before restoring it. Candidate source-generation changes also require revalidation, and acceptance
checks the current candidate, draft, and render geometry again.

## Session lifecycle ownership

- Session discovery/preparation runs as blocking tasks scoped by initiating
  root and picker IDs; stale results cannot publish. Durable clone outcomes
  survive cancellation and are reported explicitly.
- Switching freezes mutations through the outer loop's `PrepareSessionSwitch`
  barrier and rechecks quiescence before publication. Publication joins the
  old loop, replaces channels/engine/tools/replay, retargets the exit guard
  and drops obsolete stores. Subagent drill-in reads the *current* store (also
  after `/clear`), never a startup capture.
- The TUI keeps a *storeless* configuration factory so it does not pin the
  startup session lock after replacement; provider connection limiters stay
  shared. Likewise `AgentLoop::run` takes (not clones) the loop's store handle,
  so after `/clear` only the current-store handle and the context own the
  session; a leftover clone would keep the former session locked and make
  `/session` → Resume fail as "already open".
- `SessionExitGuard` observes the shared current-store handle so `/clear` does
  not leave a stale startup identity; the binary prints it only after terminal
  restoration.
- With no `[engines.*]`/`[provider_connections.*]` tables,
  `startup::engines::engines_from_environment` builds engines from the
  environment and fails with setup guidance when none is configured; there is
  no implicit `MockProvider`. `provider = "mock"` remains available through
  explicit configuration and test setup only.
- `ylva profile` and `ylva session` dispatch before profile/provider
  initialization (`session` also before stdin consumption).
- Profile shims are planned as a whole before writing; duplicate claims are
  rejected and only unclaimed regular files are pruned. Shims only
  `exec ylva --profile`: a home shim inherits the caller's `YLVA_HOME`, a
  workspace shim first `cd`s to the root derived from its own path (`$0`).
  Unsafe operations exit 2 before anything is written.
- Session listing keeps the library's descending order but uses last-use
  timestamps, so roots and sibling groups print least recently used first.
  Missing parents are annotated and parent cycles produce diagnostics without
  hiding sessions.
- Locks: identity locks are independent of the raw file inode (including
  across title replacement); writer tasks hold the lock until their queue
  drains. `last_used_at` comes from the resolved transcript, never from
  metadata or mtimes. Date-based maintenance revalidates it after exclusion
  and skips a group used again since discovery. `store/archive.rs` is the
  single representation resolver for all replay readers and makes durable,
  lossless transitions.
- Tracing: `Store` owns an immutable session span; handlers snapshot it per
  async scope and spawned work instruments its own future, so rollover never
  mutates an existing span. Each admitted subagent run keeps its parent store.
- Provider request identity is distinct from transcript identity: root,
  subagent, title and compaction calls use the root conversation UUID, while a
  subagent transcript keeps its own session UUID. A subagent store derives the
  request identity from its persisted `parent_session`, including after resume;
  `/clear` and clones deliberately start new root identities.
- Manual compaction is a typed outer-loop command. Candidates are estimated
  before mutating/persisting the live view and must strictly reduce it. The
  presenter rejects it in a subagent view before Enter suppression, so it
  never reaches a subagent or hidden root. Request IDs stay out of
  user-facing notices.

See [persistence](persistence.md) and
[Session commands](cli-options.md#session-commands).

## Layered configuration and persona assembly

- `<ylva_…>` block delimiters do not establish trust. Recovery clips block
  bodies while reserving both tags and recognizes legacy handoff prefixes;
  existing transcript text is never rewritten.
- Unknown config keys use `serde_ignored` plus a Levenshtein suggestion from
  the flat `KNOWN_KEYS`. `SandboxRuleConfig` parses through a strict
  `deny_unknown_fields` raw struct so errors name the key.

  > **Keep `KNOWN_KEYS` in sync** when a config key is added, renamed or
  > removed; otherwise typos still warn, but without a suggestion.

- `ProviderKind` is a closed enum, so a typo fails at load.
- Request tasks use `spawn_supervised` (logs panics; the model stream also
  sends `AgentEvent::StreamError`). Layout code uses `saturating_u16`, not
  `as u16`.
- Skills: `AgentFactory` carries one immutable discovery snapshot and the
  host's approval capability across roots, subagents, `/clear` and session
  switches. One callable catalog per agent type drives prompt advertisement,
  loader membership and sidecar sandbox identities so they cannot drift.
  Subagents do not inherit the parent's filtered catalog.
- Loader approval uses recorded canonical paths without reopening sources.
  Unlike ordinary tools, an unconfigured loader *replaces* the sandbox floor
  with empty rules. Duplicate/shadowed copies never become permission grants
  or fallback sources. Sidecar access is a separate read-policy decision.
- Skill instructions enter context as ordinary tool results, not system
  messages. `requires_complete_delivery` is checked in `runtime/events.rs`
  against the live allowance (after generation checks, before insertion) to
  prevent partial delivery; it estimates the full serialized `ToolEnvelope`.
- Trusted-instruction discovery has a pure core so tests avoid mutating the
  process environment.
- `AgentFactory` validates every agent type's explicit engine reference before
  store or CLI/TUI startup, also for environment-discovered engines.
- Workspace trust gates startup before loading workspace configuration; library
  `ProfileConfig::load*` wrappers are ungated. Trust approval validates the
  grants content being fingerprinted, while status checks still fingerprint
  invalid content so changes cannot bypass review. A present grants file also
  contributes the code-owned grant-semantics revision to both checks; bump it
  when changes can materially alter persistent-grant coverage. See
  [workspace trust](./configuration.md#workspace-trust) for the covered files.
- `COMPACTION.md` resolves like `SOUL.md`. The summary request's code-owned
  framing marks message boundaries so source text is not mistaken for
  compaction instructions. Subagent report reduction is deterministic and
  never starts an LLM request.

See [configuration](./configuration.md),
[skills](configuration.md#agent-skills) and
[skill commands](cli-options.md#skill-commands).

## Engine runtime and provider request configuration

- Configured baseline: `Engine::configured_engine_config` returns the immutable profile
  `EngineConfig` (`EngineImpl::config` field; routers delegate to the active engine);
  `NamedEngineInfo` carries it with the live `runtime`. `active_engine_config_modified`
  compares the live `runtime_snapshot` with it on four fields only: model, reasoning
  effort, `context_length_override`, `max_output_tokens_override`. Effective
  `context_length`/`max_output_tokens` are excluded because catalog adoption legitimately
  changes them. A profile effort dropped by hydration counts as modified. The flag feeds
  `EngineDisplayInfo::config_modified` (footer label, compaction notice) and is independent
  of `active_engine_name()`, which keeps its routing meaning.
- A `ModelSelection::NamedEngine` is absolute: the engine ends up with exactly the
  option's model, effort and overrides (`None` clears a session override). Picker named
  rows therefore carry the live overrides, and `ModelChoice::configured` holds a baseline
  row used by the `Reset` popup row.
- `ModelChoice::configuration_warnings` is computed once per named row (live and baseline)
  by `engine_configuration_warnings` in `tui_driver/models.rs`: a model absent from the
  catalog yields `model not in catalog`; otherwise limits above the catalog's and an effort
  for which `Engine::resolve_selection_reasoning` errors yield one segment each.
  `refresh_label` appends them to the row's details, and the overlay renderer colours any
  row with warnings (the highlighted row keeps the selection style).
- The same rules run against the live engine in `active_engine_warnings`
  (`tui_driver/models.rs`), one `list_models()` call with the catalog timeout. `switch_model`
  calls it after applying a named engine; `start_startup_engine_check` spawns it for the
  engine active at startup plus the explicit utility engine (`TitleDriver` profile and
  factory) and explicit compaction engine (`AgentLoop::explicit_compaction_engine`),
  and every agent type's explicit `engine` / `compaction.engine`, with one catalog
  query per engine name and one notice per role, and the event loop awaits it through
  `wait_for_startup_engine_check`. Both push `ChatEntry::WarningNotice`, the orange sibling
  of `Notice`.
- `EngineImpl` and `OpenAiCompatibleProvider` share one
  `EngineRuntimeConfigHandle`. The provider snapshots it before building a
  request and releases the lock before network I/O: updates affect later
  requests, never an in-flight one.
- Catalog hydration runs once per model selection before the first chat; a
  `/models` selection supplies the metadata itself and a direct model-only
  switch invalidates it. Hydration checks request policy before catalog I/O, including calls
  from routers or attachment projection. It rechecks the complete captured runtime and
  selection revision before publishing evidence, so stale results cannot alter a newer
  selection. Other providers retain
  lazy drop-to-default profile validation.
- `ReasoningEffortPolicy` is a provider-neutral trait. Its strict default preserves exact
  advertised membership, untouched named shortcuts, and lazy profile drop-to-default.
  `EdenAiReasoningEffortPolicy` owns schema validation, explicit/default named edits,
  request checks, hydration requirements, profile retention, override choices and warning
  wording. General engine code delegates these rules without inspecting provider identity.
- Runtime ownership is separate from reasoning. `Provider::bind_engine_runtime` optionally
  returns a connection clone bound to the fresh engine-owned handle. Bound engines publish
  validated model/effort/metadata/context candidates atomically without provider setters.
  Providers declining binding retain the legacy shared-handle/setter contract.
  EdenAI opts into binding; selecting a reasoning policy never implies runtime ownership.
- Picker rows carry `ReasoningEffortOptions`, immutable display data resolved from the exact
  selection target. They contain filtered advertised values, separately labelled unverified
  choices and capability visibility, not a provider-kind policy enum. Named rows resolve their
  exact engine key, while raw rows retain representative-provider routing.
- EdenAI owns one schema-derived gateway effort policy shared by profiles, target preview,
  selection, and request validation. Catalog evidence distinguishes unavailable, unsupported,
  supported, malformed, and contradictory data without inventing advertised members.
  Effort provenance is live-only and belongs to the selected model in the runtime snapshot.
- The EdenAI Chat Completions customizer sends the validated explicit effort at top-level
  `reasoning_effort` alongside `session_id`. Default omits the field. A fallible request
  boundary checks the same snapshot before network I/O, including direct provider calls and
  writes through runtime handles. Backend rejections retain model/effort and backend details,
  without a changed-effort retry. EdenAI's stream adapter also projects readable
  `reasoning_items[].summary[].text` fragments into `StreamEvent::Thinking`; it ignores encrypted
  payloads and empty summaries. The shared Chat Completions parser remains provider-neutral.
  A single SSE delta can carry display and tool data simultaneously; the transport
  forwards both so the agent can assemble complete tool arguments. EdenAI only
  projects reasoning summaries when the shared parser returns no standard events.
- Unverified notice state belongs to a live engine, not the shared connection. The agent's
  pre-dispatch callback forwards notices with acknowledgment before chat I/O; failed chat
  also drains pending notices. Default resets deduplication. Independent runtime handles
  keep independent settings and warning state while retaining shared concurrency limits.
- `ModelSelection` keeps named-engine shortcuts distinct from raw catalog
  options. Preview and confirmation share one resolution: named choices
  activate their exact map key; raw catalog choices use the active engine for
  that connection, or the sorted representative for another. The typed
  selection travels to the driver so equal provider/model pairs do not erase
  engine identity. Picker display metadata is a snapshot only; Engine runtime
  handles remain the source of request settings. Filtering matches engine
  name, connection and model ID, never formatted display text.
- `EngineConfig::context_length_for_model` scopes an override to the original
  configured model.
- `EngineImpl::configured_copy` gives explicit compaction engines their original
  settings with independent request handles but shared HTTP clients and
  concurrency limits. Equal engine names do *not* imply shared settings.
- Allowed-model policy is owned by the provider connection and travels with
  every engine built from it (including `configured_copy`), so subagent,
  utility and compaction engines inherit it. Checks must run before any state
  mutation. Independently bound engines validate a complete candidate before coherent runtime
  publication. Routers publish active routing only after successful application; rejected
  switches do not partially update settings.
- One semaphore per provider connection bounds concurrency. Catalog calls hold
  a permit until the body is read; streamed chat until the stream closes.
  Retries of `429`/`5xx` (honoring `Retry-After`) stay under the same permit.
  The limiter also owns a `RetryCooldown` ("not before" deadline shared by
  clones): `send_with_retry` awaits it before every attempt and extends it
  when a `429`/`503` carries `Retry-After`, so parallel requests pause
  together. `retry_delay` adds `[0, RETRY_AFTER_JITTER_SECONDS)` jitter (none
  for `Retry-After: 0`). Such responses get `MAX_RETRIES_WITH_RETRY_AFTER`
  retries within `RETRY_AFTER_TOTAL_WAIT_MAX_SECONDS`; all else keeps
  `MAX_RETRIES`. JSON helpers use a private, inert cooldown.
- Provider clients use a connect timeout and an *idle* read timeout, neither
  configurable: the idle limit applies to headers and between chunks, so
  stalled servers fail while long, steadily streaming responses survive.
- `/models` catalog listing: `EngineRouter` bounds each provider connection with
  `CATALOG_CONNECTION_TIMEOUT` (below the driver's overall timeout) and reports a hung
  connection as a partial failure, so healthy connections' models still list. The
  overall timeout stays a backstop and discards every model when it fires.
- Output limit: `EngineConfig::max_output_tokens_for_model` resolves the
  configured value (configured model only, clamped to `ModelInfo::max_output_tokens`);
  `EngineRuntimeConfig` holds `max_output_tokens` plus the picker's
  `max_output_tokens_override`. The chat request sets `max_tokens` before the
  provider's `request_body_customizer` (Copilot renames it); the Responses body
  takes it as a parameter. Stream `finish_reason == "length"` or `response.incomplete`
  is remembered and, just before the terminal event (the usage frame arrives after
  the stop reason), becomes a one-shot `StreamEvent::OutputTruncated`. Reported output
  tokens below the requested limit mean the server's context window ran out (Ollama
  reports `length` for that too), and the notice says so. The agent loop sends
  after the stream's terminal event so the UI renders it as a red
  `ChatEntry::TruncationTrailer` directly below the cut-off bubble.
  `send_with_retry` logs each failed attempt's body, and the chat request
  runs inside a `chat_request` span carrying `dump_id`.
  Session-title requests run on `Engine::with_output_limit_cap`, an independent copy
  of the engine's current selection capped at `TITLE_MAX_OUTPUT_TOKENS` (2048),
  so the shared engine's limit is untouched.
- Compaction output limit: `generate_summary` (`src/agent/compaction.rs`) raises a
  configured limit to the largest usable value — the window left after the summary
  request (reasoning tokens count, so the summary text size is no bound), clamped to
  the catalog maximum — through `Engine::with_minimum_output_limit`, a per-request copy that leaves
  the conversation's limit and session overrides untouched, and logs a warning. No
  limit stays no limit. A summary that ends in `OutputTruncated` fails
  (`SummaryFailed`, reason shown) like any failed compaction, so a partial summary
  never replaces history.

## Model scores in the `/models` picker

- Scores are attached to `ModelInfo` when `/models` populates, so a row never
  reads the file while rendering. The parsed file lives in a process-level
  cache with the catalog's 30-minute lifetime, keyed by path; startup uses the
  same cache so `--strict-config` validation and the picker share one load.
- Score lookup strips leading tokens only from the normalized catalog name,
  not score keys. This retains distinctions in trailing model variants but can
  assign an unrelated or sibling model's rating when a short suffix matches.
- The file sits in the Ylva home to stay with the rest of the per-user state.

## Tool-result wire protocol

Each `role: "tool"` message carries JSON derived from `ToolEnvelope`:

```json
{
  "ok": true,
  "result": "...",
  "duration_ms": 12,
  "result_metadata": { "field": "value" },
  "result_metadata_schema": {
    "field": { "type": "...", "description": "..." }
  }
}
```

A failure is `{ "ok": false, "error": "..." }`, with `duration_ms` when
measured. Metadata and schema are omitted when absent; the schema is generated
from the populated fields, so it follows the data. Provider serialization and
token budgeting share the same envelope construction. The execution boundary
owns ordinary timing; the subagent loop owns its separate completion timing,
which is captured before UI drain and transcript work. The parent-stop timing
boundary is sampled immediately before cancellation is signalled because the
token does not expose its internal signal instant. See
[tool reference](./tool-reference.md#tools-to-be-used-by-models).

- The per-response tool-call limit (`MAX_TOOL_CALLS_PER_RESPONSE`) rejects the
  *whole* response: the stream is cancelled, the partial batch discarded, a
  hidden harness notice recorded, one tool-use iteration charged and the model
  re-prompted. No execution, approval or failure bubble exists for it. It is
  distinct from `max_tool_iterations` and from the lower per-batch *execution*
  cap, which closes excess positions as not-executed.
- Unknown tool names resolve synchronously during batch admission, after the
  full assistant batch entered `Context` and before the serial queue starts.
  They must **not** enqueue `AgentEvent::ToolError`: that path clears the
  active tool's cancellation token and advances the queue, which could start
  overlapping requests and reset another stream's pending approval to idle.
- Every cancelled call must still produce exactly one tool result. A user abort
  rewrites that result to the abort headline, preserves any gathered output and
  advances the remaining batch; a whole-turn `Stop` writes the running call's
  owed error before returning to idle. The `ToolKilled` path writes the running
  call's owed tool result so the requesting assistant message has a matching tool
  message on the next provider request; resume-only hydration cannot repair the
  live turn.

## Cooperative tool cancellation

`ToolCall::run` receives the call's `CancellationToken`, and the executor polls
the tool before its biased drop branch. A cooperating tool can therefore return
its own result in the cancellation poll instead of losing everything accumulated
in its future. `bash` opts in and returns collected stdout/stderr as truncated
partial output; `board_wait` is user-abortable through the ordinary drop path
because its wait carries no partial output. These are the only tools that expose
the user-abort affordance; `write`, `edit` and all other tools keep the drop
fallback, which also preserves `Stop` behavior for every tool. The runtime
records the running call id, name, abortability and cancellation reason, and
rechecks the id on every abort command so a stale confirmation cannot cancel a
later call. Its confirmation reserves two rows in the lower TUI region like tool
approval instead of covering the conversation with a popup.

## Binary result projection

- Text reads keep only the selected window but validate to EOF. Autodetection
  is UTF-8 first; the first raw chunk recognizes media, then the same open
  handle is re-read.
- `ToolCallResult::text()` is the complete model-facing result;
  `display_text()` is an optional UI projection. For Base64 `read` it is
  `None` and the result is persisted with `result_section_ids::HIDDEN`:
  replay hides the UI section but keeps the model transcript intact.
- `ToolAttachment` references the result's Base64 instead of copying it. The
  provider serializer adds a wire-only `role: "user"` message after the
  tool-response group for models advertising the modality; it is never stored.
- The provider's request dump redacts headers and embedded data-URI payloads
  in a cloned body; the live request is untouched.

## Startup orchestration

`main.rs` alone calls `std::process::exit`, dropping the log guard first so
buffered events reach the logfile. `startup::run` returns
`StartupRun { session_id, result }`: setup failures are `Err`, while an app
failure travels in `result` so `main.rs` can log it inside the session span.

## YAML parsing policy

Agent-type and skill frontmatter use `serde-saphyr` through `yaml_options()`
in `lib.rs` (agent types via `with_deserializer_from_str_with_options`, so
`serde_ignored` still reports unknown keys):

- `no_schema`: unquoted numbers/booleans/nulls are not coerced to strings, so
  `name: 123` or `name: ~` fail.
- `with_snippet` off: single-line errors with line and column.
- Duplicate keys are rejected and alias expansion is budgeted (defaults).
- `strict_booleans` stays off because `bool_or_string` already accepts string
  forms.

## Model-facing JSON schemas

Derive every schema a model reads with `tool_schema_for` (re-exported as
`ylva::tool_schema_for` for integration tests), never `schemars::schema_for!`.
The helper pins Draft-07 (`definitions`, `#/definitions/...`) so provider
payloads do not change with schemars' default 2020-12 dialect, and joins
hard-wrapped doc-comment lines into spaces (blank lines stay paragraph breaks)
because schemars 1.x keeps the source newlines in `description`.

## Path-like argument normalization

`ToolRegistry::create_call` expands tokens in arguments declared by
`Tool::path_like_arguments()`, then rewrites absolute paths under the
current directory to relative form. Both happen before sandbox approval,
so approval checks see the path the tool will use. `startup::run` exports
the resolved `YLVA_HOME`, so sentinel paths work in path tools and `bash`. See
[tool reference](./tool-reference.md#tools-to-be-used-by-models).

Display does not re-resolve paths at render time. `read`/`write`/`edit`
project the canonical path from the `ApprovedTarget` they captured at
call-creation time — the same value their open/write verification uses —
while `search` (its `path`) and `glob` (the pattern's root) resolve with
`SandboxContext::resolve_path` the same way their approval checks do. The
shared `canonical_path_title_arguments` helper appends the
`canonical_path` prop only when the resolved path differs from the
supplied spelling, comparing lexically (folding `.`/`..`) and accepting
the macOS `/private` ancestor alias, so a non-symlink spelling difference
never produces a duplicate-looking prop.

## Sandbox policy and the `cross_filesystem` rule

- Configured rules replace the default floor; appended rules still run last;
  last match wins.
- `Sandbox::sandbox_root` is the canonicalized launch directory.
  `matches_outside_workspace` derives the workspace root from it on each
  evaluation; without a marker both roots are the same path. Floor, configured
  `outside_workspace` rules and snapshot checks all use this comparison.
  Relative paths and `cross_filesystem` keep the launch-directory anchor.
- `evaluate_path` judges `canonicalize_best_effort(absolute(path))` — the value
  `ApprovedTarget` opens — without lexically collapsing `..` first (`link/..`
  leaves the symlink's target directory). For nonexistent targets the walk-up
  keeps trailing `..` components and collapses them once the existing anchor is
  canonical. Snapshot checks keep the lexical `normalize` of already-canonical
  identities.
- `matches_dot_path` checks every component of the resolved absolute path
  without stripping either root (including hidden launch ancestors and paths
  outside the workspace). Enumeration keeps an explicit dot-path bypass.
- Path globs go through `path_glob_matches` (`sandbox/rules.rs`), which
  requires literal separators and literal leading dots. The `glob` crate's `**`
  then skips dot-prefixed directories too, so the bare `**` pattern is
  special-cased to match everything: the `--auto-approve-*` catch-all rules and
  profile catch-alls must keep covering hidden paths.
- `resolve_device` reads `st_dev` on every check (no cache, so remounts apply
  immediately); a nonexistent target uses its deepest existing canonicalized
  ancestor. No device on non-Unix.

See [configuration](./configuration.md#sandbox-tool-approval-rules).

### Argument-conditioned command rules

- Shell extraction remains in `sandbox/bash_command_extractor.rs`; unsupported
  shell structures still contribute approval-required outcomes. Only literal
  fd duplication/closing and redirection to/from the exact `/dev/null` are
  ignored for rule matching; all other redirects remain unsupported. Private
  `sandbox/command_arguments.rs` owns static command grammars, alias identities,
  option arity and command-specific placement. It never executes tools or
  resolves their binaries. Tables cite their tool/OS documentation and review
  dates. Unknown or conflicting forms reduce convenience instead of guessing.
  First-argument, ASCII-digit-only `head`/`tail` counts (`-N`) use the
  `-n`/`--lines` identity and retain their attached value placement; suffixed
  or later legacy forms remain incomplete. The shared numeric-count recognizer
  also maps `git log -N` to `-n`/`--max-count` anywhere before `--`, excluding
  consumed option values and other Git subcommands.
  Git's dedicated `check-ignore` option scope recognizes `-v`/`--verbose`,
  honors `--`, and requires an explicit path; stdin and other reporting modes
  remain incomplete.
- A single registry (`grammar_for` in `command_arguments.rs`) maps command names
  to a `Grammar`; `supports_command` and `parse` both derive from it. Option-table
  grammars carry a `permutes_options` flag (true for `grep`, `rg`) that lets
  `parse_options` accept options after operands. `sed`, `printf` and `cd` have
  dedicated parsers. `command_arguments/sed.rs` holds the pure script validator
  (a fixed floor of non-writing commands with simple addresses) that exposes the
  trimmed commands as `ArgumentAnalysis::script_commands`; `-e` values are
  validated, otherwise the first operand. `ArgumentConditions` compiles the
  required `allowed_scripts` regexes (anchored, `regex` crate) and requires every
  script command to match one; `requires_allowed_scripts` flags such grammars.
  `printf` rejects any option as first argument; `cd` needs
  exactly one operand other than `-`.
- `git.rs` has one `SUBCOMMANDS` table (name, identity, option scopes, optional
  nested subcommands). `stash` nests `list`/`show`, producing two identities.
- `sandbox/rules.rs` compiles condition globs and validates the shared semantic
  contract used by profile loading and direct construction. Conditions are
  command-only; the selector's literal first token chooses the grammar.
  `SandboxContext::with_configured_rules` and `with_tool_rules` return errors,
  propagated through the registry, agent factory and skill policy. A malformed
  veto cannot be skipped after an unconditional allow, even with a CLI override.
- `sandbox/command.rs` first applies the unchanged argv-shape matcher and then
  lazily reuses one argument analysis across matching conditional rules.
  Assignment prefixes are ineligible; paths and wrappers cannot select a bare
  grammar. Unconditional rules never trigger argument parsing.
- Presence matching uses confident option/subcommand identities, including
  aliases, but excludes operands and option values. Unknown arity ends evidence
  collection without erasing earlier evidence. Complete allow-list matching
  additionally requires an entirely understood parse. Neither operation owns a
  verdict; existing last-match ordering, default-floor replacement, strictest
  script aggregation, unmatched-command handling and final CLI precedence stay
  in their existing owners.

See [argument conditions](configuration.md#bash-command-rules) for the roster,
examples and limitations. This policy is not an execution sandbox.

## `read`/`write`/`edit` approval-to-use binding

`create_call` runs before approval, so each call captures an `ApprovedTarget`
holding the canonical path the sandbox judged. Before use it re-canonicalizes
the requested path and refuses the call if it differs (symlink or parent
swapped while approval was pending), then opens by canonical path with
`O_NOFOLLOW` on Unix so a symlink planted in the final component fails. Check
and open are not atomic and parents are not pinned (no `openat`-style
handling): a swap inside that tiny window remains possible.

The verdict and `ApprovedTarget` share the same resolution, so the mismatch
check also covers the verdict: a path whose resolution changed after approval
is refused, not re-prompted.

## `bash` tool process-group cleanup

On Unix, `run_bash` kills the process group with `SIGKILL` on timeout or
cancellation so grandchildren do not outlive the command. See
[tool reference](./tool-reference.md#tools-to-be-used-by-models).

Memory-safety invariants for captured output:

- Both pipe readers feed one mutex-guarded collector (lock order = arrival
  order). After a cap is hit the readers keep draining so the command never
  blocks on a full pipe, but retain nothing. A single unterminated line is
  clipped while reading, so it cannot grow memory either. Lines decode
  lossily, so invalid UTF-8 does not end a reader.
- Web fetch bounds the body with a `BoundedBuffer`, cutting a chunk *before*
  storing it; media overflow fails, text overflow is truncated on a UTF-8
  boundary. Provider error bodies are read only up to a small prefix.
  That snippet reaches logs and the UI deliberately (users need it to
  diagnose provider failures) and is not redacted; request headers (API keys)
  are never part of it.

Security-relevant HTTP behavior:

- `http::redacted_url_for_display` is the single URL form for `tracing` fields
  and error strings: query values and userinfo are redacted, the fragment is
  dropped. `reqwest` errors are logged via `without_url()`. The opt-in request
  dump deliberately keeps the raw query.
- `HttpFetchBackend` uses a fresh client per hop with
  `redirect::Policy::none()` and follows `Location` itself. Each hop resolves
  the host, rejects private/reserved addresses (IPv4-mapped and NAT64
  unwrapped) unless the hop's key passes `check_private_address` (the
  `network_private_address` rule; configured rules only, so the CLI catch-all
  never grants it), and pins the client to the checked addresses with
  `resolve_to_addrs`, closing the DNS-rebinding gap. The hop `deny` closure
  consults `check_network_request` only when the hop's `scheme://host[:port]`
  differs from the requested URL's, and only `AutoDenied` refuses.

## CLI driver

- The CLI shares the executing agent's registry for tool display and approval,
  keeping titles and decisions consistent with the agent's configuration.
- With `--auto-approve-spawn` the process stays alive after the root's
  `StreamDone` until every spawned call reaches a terminal outcome: the
  `spawn_subagent` result reports admission, not completion.
- SIGINT/SIGTERM become `AgentCommand::Stop`; the loop ends when the agent
  reports idle, which includes a root `ToolKilled` because a stop during a
  tool run emits no stream event. The TUI feeds the same `RunOutcome` recorder
  from `UiUpdate`s, the `DenyTool` effect and external signals in any state.
  `SubmitPrompt` with `steer: false` resets it and `StopAgent` records
  nothing, so only the latest turn decides the exit code
  ([exit codes](./cli-options.md#exit-codes)).

See [features](./features.md#cli-mode).

## Context management and compaction

### Runtime structure

- `agent/runtime.rs` owns the single mutable run state and a biased select
  coordinator; receivers stay in the coordinator, generation/cancellation and
  queued work in its owned state.
- `Context` keeps the full transcript (`messages`, never pruned) separately
  from per-message `entries` (cached token estimates, `view_start`, compaction
  state, transcript-indexed `model_overrides`). The model view is: system
  block, summary/recovery handoff, latest task anchor, retained tail with
  bounded overrides. Background summaries get an immutable prefix snapshot.
- `summary_boundary_for_target` estimates removable tokens from `model_view_start`
  so each boundary advances past the previously compacted/dropped prefix; with too
  little visible tail it returns `None`, avoiding summary requests that cannot
  advance the view.

### Token estimation

- Estimates use `cl100k_base` as a text-level approximation, not the
  provider's tokenizer. The tool-definition count is cached per schema
  snapshot, keyed by exact name, description and serialized parameter text
  (including JSON field order).
- The transport estimates the serialized JSON body (after provider fields and
  tools) and calls the estimate callback *before* awaiting the response, so
  the footer follows the latest request even when the provider is slow.
- After a summary or synchronous drop the loop emits a model-view estimate
  until a later request estimate replaces it; startup and `RecordModelChanged`
  emit one too, so fresh/resumed sessions and window-changing switches refresh
  the footer. Headless runs drop usage updates.
- `YLVA_TOKEN_USAGE_DUMP_PATH` writes metadata-only records pairing the local
  estimate with provider-reported usage; it never serializes messages,
  credentials or bodies and is not session data or billed usage
  ([CLI options](./cli-options.md#debug)).
- `YLVA_RUN_REPORT_PATH` is backed by one process-wide, mutex-guarded recorder
  in `run_report.rs`, started once the session store opened and finished with
  the run's exit code (also on SIGHUP, which exits directly). Counters are fed
  from the transport (per request, after the `CostLedger` record so the cost
  is included), the agent loop (turns) and tool execution, so root, subagent,
  title and compaction work all land in one flat total. `run_bash` removes the
  variable so a nested `ylva` cannot overwrite the outer report
  ([CLI options](./cli-options.md#run-report-ylva_run_report_path)).
- `YLVA_SESSION_ID` for `bash` children comes from `active_session.rs`, a
  tokio task-local scoped around each tool task in `PendingTool::execute`
  instead of an exported process variable: `/clear`, session switches and
  concurrent subagents make the session differ per call. The ID is
  `own_run_id.or(session_id)`: a subagent's session ID equals its run ID.

### Model usage cost ledger

- `llm/usage_cost.rs` defines `RequestCost` and `CostLedger`, a cloneable,
  mutex-guarded per-currency total. `CostLedger::process()` is the
  process-wide ledger that providers use by default, so every engine (root,
  subagent, utility, compaction) shares one total without per-caller plumbing;
  providers accept an own ledger only for tests.
- Reported costs are not part of the OpenAI Chat Completions protocol, so the shared
  `OpenAiCompatibleProvider` transport only offers a `UsageCostParser` hook (default: none) applied
  to every SSE payload, independent of `parse_sse_payload` because usage-only frames have no
  choices. `OpenRouterProvider` supplies the parser for its `usage.cost` field (USD) and
  `CopilotProvider` for `usage.copilot_usage.total_nano_aiu` (AIC) and `EdenAiProvider` for the
  top-level `cost` (USD, `usage.cost` accepted too); Ollama and plain OpenAI-compatible providers
  report none. The first cost frame of a request is recorded immediately, before the terminal stream
  event is sent, so the redraw that follows completion already sees it, and so failed or cancelled
  streams keep a cost already reported. Each record is logged at `debug` level (connection, model,
  amount, currency).
- The TUI render state carries `cost_total_text`, read from the ledger on every
  redraw (no event of its own); the footer places it left of the context
  usage and drops it first when the row is narrow. In the three-row footer
  layout the engine/model label is right-aligned on the status row and the
  readout has its own right-aligned row. If the full provider/model label does
  not fit, the provider is omitted; an oversized model is elided from its beginning.
  Reasoning effort appears only when it fits in full. `resume_hint_text` appends
  the `Costs:` line from the same ledger at exit. Costs never enter
  `SessionExitSnapshot` or the store.
- `MockProvider::with_reported_cost` scripts a cost for tests.
- `OpenRouterProvider` sets its app attribution headers via the shared
  `extra_headers` (lowercase names: `HeaderName::from_static` panics on
  uppercase). The referer comes from `CARGO_PKG_REPOSITORY`. Its request-body
  customizers add the root conversation UUID as `session_id` to both Chat
  Completions and Responses for Logs → Sessions grouping and sticky routing.
  Responses customization is opt-in because its standard fields differ from
  Chat; Copilot therefore does not inherit OpenRouter's field.
- `EdenAiProvider` sends one `x-edenai-tags: app=ylva,version=<version>`
  header the same way (built with `concat!`/`env!`, so pre-release versions
  must keep satisfying EdenAI's tag value rules, which a unit test checks).
  It is a usage label, not attribution, and no other provider sends it.
  Its request-body customizer (which, like every customizer, also receives the
  per-chat session id) sets the body `session_id` when one is known, for
  EdenAI's cache-affine sticky routing. Like OpenRouter, it receives the root
  conversation identity shared by subagent, title and compaction calls.

### Model usage token ledger

- `TokenUsageLedger::process()` in `llm/usage_cost.rs` mirrors the cost ledger: one process-wide
  total shared by all engines, in memory only, each field `None` until a provider reported it
  (unknown is not zero). The shared transport records it once per request after the stream ends,
  as growth since the last frame of the same request (usage values are cumulative and may repeat),
  so the footer counters are current when completion redraws and failed or cancelled streams keep
  what was reported. `resume_hint_text` prints it as the `Tokens:` line; the render state carries
  `token_totals`, read on every redraw like `cost_total_text`, and the footer picks the widest
  readout variant that fits (`footer_readout_candidates`).

### Policy and scheduling

- `CompactionRuntime::sweep` runs only from the outer loop at safe boundaries
  (after completed turns, before tool-loop follow-ups). It applies a finished
  summary, honors a forced fallback, then re-evaluates thresholds read from
  the *active* engine, so a `/models` switch re-prices the budget next turn.
- An explicit compaction engine uses an independent copy of its named engine's
  original configuration; otherwise it follows the live conversation engine.
  Engine and timeout precedence are independent, and the deadline comes from
  `[compaction]`, not the compact engine's own settings.
- Scheduling after each tool outcome uses only completed eligible prefixes and
  never applies snapshots inside an open batch.
- `start_request` is the shared preflight for every continuation: apply ready
  state, defer oversized requests until an existing summary's absolute
  deadline, then measure staged recovery. Generation and request identity are
  checked before clearing in-flight state; each waiting continuation is
  consumed once; preflight notices are acknowledged by the outer loop before
  dispatch to preserve order. An idle subagent waits for its in-flight summary
  and resumes if its view changed.
- A runaway summary (`COMPACTION_SUMMARY_MAX_BYTES`) fails like an empty one:
  history kept, fallback policy applies.
- The `· Compacting` footer activity is per conversation and never touches
  `AgentMode` or input routing. Failure/timeout clears it immediately; success
  keeps it until `sweep` actually applies the snapshot, so it never implies
  completion before the view changed. Request IDs stop a late completion from
  clearing a newer indicator.

### Capacity checks

- Startup checks cover every agent type; the first conversation request waits
  for them so a fast CLI turn cannot exit before unused types are checked.
  Identical warnings are merged. Model switches schedule an immediate recheck
  polled alongside commands, so controls never block on catalog metadata.
- Startup, request and switch checks share an async lock so they neither
  duplicate the root warning nor race its catalog lookup. Neither check clips
  sources or changes policy.
- `EngineDisplayInfo` compaction-engine data is view-only; it is not stored in
  session provider/model records.

### Hard-limit recovery

`Context::recover_model_view` runs staged reducers: clip older outcomes, drop
older safe groups (leaving a real-content handoff/anchor), clip retained
outcomes, shorten summary/handoff, and only then shorten the request itself.
The safe ceiling reserves reply, safety margin and overhead; marker costs are
reserved before truncation. An irreducible valid continuation fails explicitly
before dispatch. A recognized provider context rejection retries once with a
tighter request-local ceiling, only before response text or tool-call
accumulation. No operations are replayed. A later summary reaching its
boundary supersedes the recovery handoff.

### Tool batch budgeting

- The remaining allowance is divided among unresolved budgeted calls (all but
  `agent_finish`); `advance_tool_queue` skips a call whose share is below the
  minimum useful size and approval recomputes the allowance. A `BTreeMap`
  assembles calls in original index order; unknown/invalid/denied slots are
  never backfilled.
- Canonical output is always preserved; only *model-only* overrides are
  enforced after execution. Tools keep their own source byte/line/network
  limits; the harness never destructively enforces context pressure through
  execution-time output hooks. Binary payload and descriptor are kept whole or
  omitted together.
- Subagent event projection keeps valid structured lifecycle JSON and reduces
  only result/error text.
- Subagent completion is checked against the parent's view at delivery. An
  oversized report gets a deterministic model-only reduction
  (`result_reduced=true`, `result_summarized=false`); canonical records and
  drill-in bubbles keep the full report and their flags stay false.

### Persistence of compaction state

- `StoreEvent::Compaction` has two boundaries: `boundary` (live context
  restore) and `transcript_boundary` (TUI marker; system prompts excluded as
  they are never persisted). `CompactionApplied` carries `run_id` end to end;
  an unknown ID is logged and discarded, never treated as root compaction.
- `StoreEvent::ModelProjection` is versioned by `projection_revision` with
  transcript-relative coordinates. Replay takes the highest revision at
  unchanged or advancing boundaries, validates IDs/names and safe cuts, and
  rebases against rebuilt system messages. Dirty state is recorded before
  dispatch and after sweeps; hydration never duplicates synthetic messages in
  the canonical transcript. Clone copies the events.
- Subagent replay reads messages and the latest boundary together
  (`Store::read_session_state`); snapshots without a boundary load without a
  marker.
- Replayed subagent runs have no live timer or `SubagentDone`; their status
  and duration come from the persisted `SubagentRunRecord`.
- The provider binds a request-scoped failure callback to the response dump so
  compaction timeouts can append their reason after the stream future was
  dropped.

Compaction diagnostics are advisory local estimates without message content;
negative savings are valid.

## Persistence ownership and session cloning

See [persistence](./persistence.md) for on-disk contracts.

- `Store` clones share one locked file and one writer task. The writer keeps
  its lock after replacing the metadata inode and drains queued events when
  the last handle drops. Replay never touches title-generation state.
- `private_fs::replace_file` is the single atomic, durable publish path: a
  create-new temp file beside the target with the final mode set *before*
  publishing, `fsync`, `rename()`, directory `fsync`; the temp file is removed
  on failure so the old file stays intact. Title rewrite, archive transitions,
  the workspace `.gitignore` update and shim scripts all use it. New files are
  `0600`/directories `0700` on Unix by default.
- `Store::set_title` rewrites the first line via temp file plus `rename()`. If
  the writer cannot reopen the file afterwards it **fails closed**: later
  events are dropped (and logged) and later title writes error, rather than
  appending to the replaced inode.
- Subagent titles: the terminal result (via `AgentFinishArgs::resolved_status`,
  shared with execution) wins over intermediate assistant text; root
  eligibility remains text-reply based. Title generation is bounded in bytes
  and time; on expiry the future is dropped (cancelling the stream) and there
  is no fallback title.
- `Store::clone_session` reads the source under a nonblocking exclusive lock
  held only for the read, and rejects a subagent transcript or missing header
  before creating anything. It writes a fresh header (`cloned_from`,
  `parent_session = None`) plus every event except the source header,
  rebasing `subagent_start`/`subagent_result` onto the new id. The source is
  never repaired, rewritten or appended to; subagent transcript files stay in
  place and are reused as read-only history. `--clone` requires
  `--conversation-id` (clap `requires`).

## Tool-approval grants

- Grants are evaluated after the sandbox verdict and can only satisfy an
  approval requirement, not replace the verdict. Policy and grant matching
  use the same resolved subject.
- Grant wildcard matching judges expansion per token, not per command: `?` and
  a trailing `*` cover literal arguments and a leading `~` (a single-token
  expansion), while unquoted glob and brace expansion can change the argument
  count and stay uncovered. The command-wide flag this replaced also excluded
  `~` and matched `$`/`~` text after dequoting, which wrongly refused quoted
  literal text.
- One `GrantState` is shared by the root loop and every subagent through the
  factory and tool registry. Its generation counter is a `watch` channel: a
  waiting loop rechecks only the published front call. Keeping the original
  policy check with that call lets a host response or grant wake-up explain
  how the request was resolved without attributing that action to the sandbox.
  An unchanged pending recheck does not republish the prompt; the presenter
  drops the prompt when the call starts.
- The grant dialog is a sub-state of the approval prompt (`AppState::grant_dialog`),
  not a `Focus`. *Grant…* sends `RequestGrantPreview`; the agent answers with
  `UiUpdate::GrantPreview` (rows plus the call's grant subjects), since only it
  holds the tool objects. The dialog validates edited rows with the same
  `validate_draft` the agent applies; that shared check needs one uncovered
  command to match, while runtime approval still requires every analysable
  statement of the call to be covered. *Grant* sends `GrantAndApprove` with the
  selected, possibly edited drafts; the agent re-validates each against the
  pending call and never trusts UI text. The TUI keeps the prompt and the
  dialog until the call starts; a refused or failed grant arrives as
  `UiUpdate::GrantFailed` and the dialog offers retry, changing the rows or going back.
  The failure reason is shown only in the dialog; no transcript notice is added
  (the dialog text stays in place for retrying and disappears with the resolved
  approval). Reloading is its own *Reload* button (`GrantDialogFocus::Reload`,
  effect `ReloadGrants` → `AgentCommand::ReloadGrants`), shown after a
  reloadable failure and focused by it; it only re-bases the store on the reviewed
  file — nothing is saved, no grant is activated and the pending call stays pending.
  The failure carries a `reloaded` flag: the used button renders muted, is skipped
  by the focus cycle and ignores activations until a further failure re-offers it.
  A plain *Grant* after a failure never reloads. The footer never drops *Grant…*:
  narrow terminals get compact labels.
- `grants.toml` is trust-covered and compared as parsed TOML; saving changes the
  fingerprint on purpose so a hostile edit cannot ride along.
- A `[[grants]]` entry may name several tools (`tool = ["read", "edit"]`); the
  store expands it into one `Grant` per tool and de-duplicates identical
  `(tool, matcher)` grants, because evaluation and the logged reference stay
  per-tool. Saving merges into the entry with the same stored attributes
  instead of appending a duplicate. The merge copies the old `tool` value's
  decor onto the new array before replacing it: the `toml_edit` value and
  `Table::insert` APIs drop a same-line comment otherwise. An entry that
  already holds a list is extended in place, so its own style survives and a
  list is never collapsed back to a scalar.

## Subagent delegation internals

- `spawn_subagent` returns the tool's single admission result; the terminal
  outcome arrives later as a hidden harness notice because the protocol allows
  one result per `tool_call_id`. The root gets one continuation after all
  spawned work finishes. `Stop` and `/clear` cancel running and queued work
  (awaiting every cancelled task) without resuming the root.
- Queued spawns beyond `max_concurrent_subagents` run FIFO; `None` internally
  means unlimited. The cap spans the one-level delegation tree
  (subagent-role registries do not expose `spawn_subagent`).
- "End your response when no independent work remains" and "give a
  self-contained answer when `all_done`" are model guidance, not enforcement;
  ending a response leaves subagents running. Completion notices keep this
  guidance in canonical and reduced projections.
- Pending approval/clarify updates carry `run_id`; replies are wrapped in
  `AgentCommand::ForSubagent`. A stale or unknown `run_id` is logged and
  dropped.
- Approvals and clarify questions share the strict-FIFO
  `AppState::pending_approval_order`. A clarify arriving behind another prompt
  is parked in `queued_clarifies` and shown by `resume_pending_tool_approval`
  when it reaches the head. `Effect::AnswerClarify`/`AbortClarify` carry the
  clarify `id`, which the driver maps to the asking `run_id`.
- Ordering: streamed text/thinking is tagged with the subagent's `run_id` in
  the factory's forward task, so concurrent streams are never misattributed.
  The shared subagent UI channel is unbounded (no update dropped, never blocks
  the root loop). Each subagent reports finish on a private capacity-1
  channel that the driver forwards only after that subagent's UI forwarder has
  drained, so its last UI update always precedes its finish; the root loop
  also drains queued subagent UI updates before handling a finish.
- The TUI shows only the head of the FIFO approval queue; a subagent awaiting
  a later prompt stays blocked without pausing its siblings.
- Prompt deferral (`tui_reducer_state/prompt.rs`): the presenter never reads the clock. The driver
  calls `AppState::note_keystroke(Instant::now())` for input actions and a timer arm sends
  `DomainEvent::TypingSettled` at `typing_settles_at()` (idle delay `PROMPT_IDLE_DELAY`, capped by
  `PROMPT_DEFERRAL_CAP`). While `is_typing()`, arriving approvals/clarifies only join the queue and
  `resume_pending_tool_approval` is a no-op; `TypingSettled` releases the head.
  `AppState::prompt_button_focus` holds the `PromptButton` focused by `tab`; `enter` activates only
  that button. `PromptButton::GoToAgent` is offered only when the prompt's owner is not the viewed
  conversation; the owner is the conversation whose transcript holds the prompt's tool bubble.
  `InputEvent::ParentView` (`ctrl-x p`) navigates back from a subagent view and is otherwise
  forwarded to the textarea as plain `ctrl-p` (cursor up).
- **Double-click:** `DoubleClickTracker` is shared by the agents popup and
  the slash-overlay lists; the second click acts like `enter`.
- **Agents popup:** `Focus::AgentsPopup` is modal. Awaiting-input is derived
  from transcripts, not from `pending_approval_order`. The root row label is
  `AppState::session_title`, which the Driver refreshes on activation and
  title updates. Live durations rely on the existing spinner tick.
  A prompt that takes focus from the open popup saves it in
  `agents_popup_restore` on arrival (the only point where the popup closes
  automatically, so a user close never leaves a snapshot). The single restore
  point is the no-prompt branch of `resume_pending_tool_approval`; a clarify
  answer must call `resume_deferred_prompt` after `mode` leaves
  `ClarifyPending`, otherwise the restore (and any approval queued behind the
  clarify) would wait for an unrelated resume. `StreamCancelled`/`AgentIdle`
  clear the snapshot because abort paths set focus directly.

### Drill-in TUI conversation view internals

See [features](./features.md#drill-in-tui-conversation-view).

- `SubagentStarted` binds `run_id` to the exact `spawn_subagent` bubble id;
  drill-in resolves that id, not the most recently started subagent.
- Elapsed timers are keyed by bubble id so root bubble and drill-in header
  share one; each render samples whole seconds once for title and cache key so
  subsecond redraws reuse cached chrome. Completed durations keep
  millisecond precision.
- `active_view`, `running_subagents` and `subagent_conversations` are separate;
  finished conversations stay available. `SubagentManager` consumes subagent
  stream lifecycle events so they cannot change the root TUI mode.
- `note_interactive_pause` switches to the view owning a pending bubble
  (root for `None`/unknown `run_id`) regardless of what is on screen, saving
  `pre_pause_view`, and skips the switch if that view is already open so a
  manual drill-in triggers no automatic return. Overlapping pauses preserve the
  first `parked_slash_overlay`; restoration waits until no approval owns the
  input.

## Implementation diagrams

These diagrams describe internal code structure and selected implemented behavior,
not user-facing workflows, planned features, or exhaustive generated inventories.

### Diagram scope

- [Interface and ownership diagram](diagrams/class-diagram.mmd): selected application,
  agent, engine/provider, configuration, and driver relationships. Boxes marked
  `module` are Rust modules, not structs. Members are selective and signatures
  omit async/channel wrappers. `RunState`, not the retained `AgentLoop` handle,
  owns the running context; shared handles use aggregation.
- [Reducer state diagram](diagrams/tui-reducer-state-diagram.mmd): separate projections of
  `TuiMode`, `Focus`, and the completion state, not an exhaustive product of valid combinations.
  `ConversationView`, `SlashOverlay`, compaction activity, and per-subagent state are independent
  dimensions. The `/status` and `/agents` popups are `Focus` states reached from `MainInput` (or,
  for the status popup, from the `StatusSnapshot` domain event); both close back through the
  outstanding approval or the main input. An idle root mode does not imply that all subagents have
  finished. Edges describe the current presenter, including immediate ctrl-c denial in approval
  focus.
- [Turn-execution sequence](diagrams/turn-execution-sequence.mmd): model requests,
  serial tool advancement, approval/error paths, and safe steer injection.
- [Subagent lifecycle](diagrams/subagent-lifecycle-sequence.mmd): admission versus
  completion, FIFO scheduling, routed interaction, cancellation, and the final
  aggregate continuation.
- [Compaction data flow](diagrams/compaction-data-flow.mmd): immutable transcript
  versus model-only summaries, bounded projections, preflight, recovery, and replay.
- [Session lifecycle](diagrams/session-lifecycle-state-diagram.mmd): root startup,
  clear, and TUI picker preparation/publication.
- [Session storage](diagrams/session-storage-state-diagram.mmd): the separate
  offline raw/archive representation lifecycle and explicit deletion.
- [Configuration and policy flow](diagrams/configuration-policy-flow.mmd): distinct
  resource precedence rules, per-agent engine/tool/skill resolution, prompt
  composition, and approval enforcement, including the loader's empty-rules
  default and independent sidecar read policy.
- [TUI event flow](diagrams/tui-event-flow.mmd): driver orchestration, pure
  reduction, ordered effects, completion reconciliation and validated replacement, asynchronous
  result handling, and render feedback including completion hitboxes.

All Mermaid sources live in `docs/diagrams/` and are authoritative. See
[diagram rendering](development-workflow.md#diagram-rendering) for generating
SVGs from one or all sources; generated SVGs are ignored by Git.

## TUI internals

The TUI uses a fixed key map, not configurable; see
[keybindings](keybindings.md).

The TUI renders the same headless `AgentLoop`; it does not own agent state.
The presenter is a pure reducer emitting ordered effects without terminal or
channel I/O. Pending approval/clarify destinations stay driver-local and are
recorded *before* reducer transitions. Catalog cancellation, agent shutdown,
terminal teardown and title restoration keep a fixed order.

- User-facing paths go through `display_path` (home shown as `~`); logs,
  tracing fields, dump files and agent tool results keep absolute paths.
- Scrollbar clicks map through the published `ChatScrollbarLayout` (exact
  maximum offset), not the selection-line count, which can include a trailing
  spacer. Help and slash-overlay hit-testing take priority.
- Input height and hit-testing use ratatui-textarea's native wrapped screen
  map, not a `textwrap` approximation. The real viewport top is read after
  rendering from an origin cursor clamped with `CursorMove::InViewport` on a
  clone, so recalled/replaced drafts cannot inherit a stale offset.
- Input-history recall (`↑`/`↓`) keys off the same wrapped screen map: the
  driver snapshots the cursor's *rendered* row (`screen_cursor().row`) plus a
  cloned-probe last-row check into `TextareaContext`, because a long one-line
  draft is one logical row but several rendered ones — a logical-row check
  made `↑` replace a wrapped draft with a history entry. The screen map only
  exists after the first frame, but until then the input is empty, so the
  fallback (one row per logical line) never affects a visible draft.
- `paste_text` first rejects any paste over `MAX_PASTE_BYTES` (1 MiB) with a
  toast, before dedenting. crossterm buffers the whole bracketed paste before
  emitting the event, so the cap bounds Ylva's copies and blob storage, not
  that first allocation.
- `tui_driver::terminal::restore_terminal` is the single restore routine,
  called by `TerminalGuard::drop`, a panic hook installed by
  `initialize_terminal` (restores before the previous hook prints), and a
  SIGHUP task that restores and exits `129`.
- `paste_text` inserts the dedented text with one `TextArea::insert_str` call.
  Per-character `input` re-wrapped the whole draft for every key
  (`push_history` → `screen_map_load`), making a paste O(n²) and freezing the
  single-threaded event loop (including ctrl-c) for large pastes.
- Pastes above `LARGE_PASTE_CHAR_THRESHOLD` (1,000 chars, measured on the dedented text) insert a
  one-line marker instead. `PastedBlobs` (`tui_reducer_state/pasted_blobs.rs`, held in
  `AppState::pasted_blobs`) stores marker → text; markers are numbered per draft.
  `Effect::SubmitPrompt` expands markers still present verbatim before `dedent` and sends, then
  clears the store; `ClearTextarea` clears it too. Approvals and clarifies leave the draft and its
  blobs in place. History recall (`set_input_text`) never creates markers; history entries are the
  expanded sent text.
- Continuous mouse motion (wheel scroll, drag, hover) is coalesced: when more
  actions are queued after such an event, the event loop skips the next frame
  (`skip_frame`), so a burst over a long draft, e.g. drag-selecting text,
  costs one frame instead of one per event. Presses and releases always draw.
- Button hover never overrides focus, in every dialog that has buttons
  (approval/clarify prompts, `/session`, `/models` parameter popup): the shared
  `button_style` draws a focused button filled even when hovered, and the
  event loop clears `mouse_pos` when a key action moves the focus
  (`prompt_button_focus`, the session picker's action, or the parameter
  cursor). Pointer motion leaves focus untouched.
- The picker's *Delete* calls `Store::delete_session_family` (`store/maintenance.rs`),
  not the bulk `maintain_sessions` path. It reads only file headers
  project-wide (raw first line, or the `.meta.json` sidecar for archives) and
  parses events solely for the target, its clone family (connected via
  `cloned_from`) and their subagents, since only clones copy a source's
  subagent events. Descendants reachable from the rest of the family are
  retained; the rest are deleted via `process_group`. Unreadable unrelated
  files neither block nor slow the deletion.
- Measured (release build, 100x40 terminal): a frame with a ~1 MB / 28,000
  line draft in the textarea takes ~27 ms, below the 50 ms budget, so the
  per-frame `lines().join("\n")` and measurement clones are left as is.
- Bare `ctrl-*` letters are not available as general TUI shortcuts: terminals
  send them as control bytes, and readline already assigns common ones to
  editing actions (for example, `ctrl-a`, `ctrl-e`, `ctrl-f`, and `ctrl-p`).
  Intercepting those keys would break normal prompt editing. `ctrl-shift-*`
  combinations are not reliably distinguishable without the kitty keyboard
  protocol, so they cannot serve as portable bindings.
- `alt-<letter>` is dead on macOS layouts: the Option key composes
  characters (`option+a` → `å`) unless the user sacrifices composition
  terminal-wide with `option_as_alt`.
- `F9`–`F12` are grabbed by macOS (Mission Control, volume, brightness);
  `cmd-*` never reaches the pty. `F1`–`F8` survive everywhere (laptops need
  `fn`), but the pool is finite.
- Ylva uses `F1` for help and `ctrl-x` as its leader key. The bare `ctrl-x`
  byte reaches the pty unchanged in every terminal and readline leaves it
  available for rarely used macro commands; followed by an ordinary letter,
  it provides an effectively unlimited two-key budget. The chord state lives in the Driver
  (`tui_driver/leader.rs`), outside `AppState` (which `/clear` and `/session`
  replace), and expires after two seconds; `esc` and `ctrl-c` cancel it and
  a second `ctrl-x` re-arms. Completed chords are re-injected as their
  resolved `AppAction`, so every context (modal popups, approvals, clarify)
  handles them through the normal path.
- Every keybound feature also has a slash-command equivalent (`/agents`,
  `/models`, `/compact`, `/session`), so an undeliverable key is an
  inconvenience, not a lockout.

Current leader chords:

- `ctrl-x a`: agents popup, same as `/agents`
- `ctrl-x p`: back to the parent conversation from a subagent drill-in view
- `ctrl-x f`: toggle `/models` favorite
- `ctrl-x s`: status popup, same as `/status`

Leader chords are intercepted before focus routing, so they work from any focus.
Completed chords re-enter the presenter as dedicated `InputEvent`s (`ShowAgents`,
`ToggleFavoriteModel`, `ParentView`, `ShowStatus`), not as synthesized raw keys, so bare
`ctrl-a`/`ctrl-f`/`ctrl-p` keep their readline meanings in every draft.
`ctrl-c` (the universal interrupt/quit convention) is the one intentional
bare-`ctrl` exception.

### Conversation layout cache

- `ConversationRenderCache` shares immutable styled rows via `Arc`, keyed by
  slot/revision, width, theme, collapse state and rendering/title variant.
  Cheap chrome (titles, spinners, elapsed timers) is cached separately from
  expensive bodies, so chrome updates never reparse bodies.
- `render::render` borrows transcript, turn buffer, queued steers and header
  through `ConversationSource`; selection vectors move into the legacy shell
  and back instead of being cloned per frame.
- Expansion feedback: before the normal frame the driver draws the *collapsed*
  layout with an `Expanding…` title; only after that draw succeeds does
  `BubbleExpansionFeedbackShown` allow the expanded layout. The feedback frame
  preserves scroll state so a temporary collapsed bottom cannot re-enable
  auto-scroll. Collapse, clear and view navigation discard pending feedback.
- Invalidation is revision-based and opt-in (`enable_render_cache`): mutation
  helpers advance revisions; no warm lookup hashes or compares payloads.
  Callers editing public `AppState` fields directly must call
  `invalidate_render_cache`; `AppState::new` callers take a conservative
  rebuild path. Collapse is a layout dependency, not a content revision.
  Compaction insertion invalidates the owning transcript; background subagent
  updates leave an unrelated active transcript valid. Root queued steers are
  omitted from a subagent's view.
- Only visible rows are cloned/highlighted; offsets stay `usize` so bottoms
  beyond `u16::MAX` work. Cached base styles never receive selection overlays,
  and selection uses terminal-width graphemes, not cells.
- Optional expanded layouts retained after collapse share
  `COLLAPSED_BODY_BUDGET_BYTE_SIZE`, a derived-layout allocation estimate (not
  resident memory) counting shared allocations once. Over-budget optional
  layouts are not retained; others evict least-recently-retained. Required
  current layouts stay resident even if oversized.

### Tool bubble auto-expansion

- `ProfileConfig::tui` (`TuiConfig`) reaches the reducer through
  `TuiRuntime::tui_config` into `AppState::tui_config`; the `/new`-style state
  reset in the event loop carries it over. `auto_expand_tool` names are checked
  against `agent::tools::is_registered_tool_name` at profile load and reported
  as `ConfigWarning`s of kind `UnknownToolName`, which `--strict-config`
  escalates like unknown keys.
- Arrival: every bubble creation site in `presenter/tool_bubbles.rs` takes its
  `collapsed` value from `AppState::tool_bubble_arrives_collapsed` (the single
  rule). It sets neither `pending_bubble_expansion` nor `scroll_locked`.
- Approval: `expand_bubble_for_approval` runs where `Focus::ToolApproval` is
  armed (`push_tool_pending_bubble`) and where a queued approval is promoted
  (`show_tool_approval`). It records bubbles it expanded in
  `AppState::approval_auto_expanded`.
  `collapse_resolved_approval_expansions`, called first in
  `resolve_possible_interactive_pause`, collapses recorded bubbles that are no
  longer `Pending`; `toggle_tool_bubble_collapsed` drops the record so manual
  toggles win.

### Favorites

- Picker display order is derived from each row's group and `favorite_rank`,
  never stored: the choice vector is not reordered because a parameter popup
  holds an index into it. Favorited named-engine shortcuts stay in the engine
  group; only catalog rows move to the favorites group.
- `FavoriteSaveOwner` lives in the event loop's locals, outside `AppState`
  (which `/clear` and `/session` replace), so saves and membership survive
  popup closure and session changes. The write capability is captured from the
  document actually loaded, not from a guessed path.
- `Effect::SetFavoriteModel` carries the desired membership, not a toggle, so a
  replayed request cannot flip state. It is driver-owned and never an agent
  command.
- Membership is published only after a confirmed save and is applied to the
  open picker and the overlay parked in `parked_slash_overlay`.

### Engine saves

- Favorites and engine saves share one `FavoriteModelsWriter` (the startup
  profile snapshot) behind one `FavoriteSaveOwner`, which runs one blocking write
  at a time, so neither kind can invalidate the other's snapshot.
- `Effect::SaveEngine` carries only the origin's *name*: `Effect` is `Eq` and
  `EngineConfig` is not, so the driver resolves the value from `EngineSaveContext`.
- The TUI root is always an `EngineRouter` (`with_routed_roots`), transparent
  while it holds one engine, so a saved engine can be registered later. Updating
  an engine replaces its router entry even when active, like a `/models` switch:
  in-flight requests keep their instance and the completion handler re-applies
  the selection. Subagents of an existing root keep their snapshot.
- `[ Save & apply ]` activates only while the save page is still pending at
  completion. The completion handler is synchronous because the store trait
  object is not `Sync`; it returns the activation for the event loop to await.
  `switch_model_recording` records model history only when connection, model or
  parameters changed (for an updated active engine: since before its replacement).

### Model-change notices

- The agent applies a model change (store event, then `UiUpdate::ModelChangeApplied`)
  before it injects queued steers, after a tool round and at `StreamDone` too, so
  live order matches replay order. Until that update the TUI keeps the notice in
  `pending_model_notices`.
- Replay skips the first and any repeated `model_changed` event, since every
  process start writes one.

## Slash commands

Draft normalization, model-filter extraction, suggestions and help all derive
from the constants and allowlist in `slash_command.rs`. Engine-dependent
effects are handled by the driver, not the reducer; `/models` runs in a
cancellable background task so input and agent updates continue. The parked
slash overlay (`Effect::ParkSlashOverlay`/`RestoreSlashOverlay`) keeps fetched
model choices across an approval/clarify; the draft is never parked. See
[features](./features.md#slash-commands).

## Status popup

`/status` is a driver round trip because only the agent loop owns `Context`.
The presenter emits `Effect::ShowStatus{run_id}` (viewed subagent id or none);
the driver sends `AgentCommand::RequestStatus` (wrapped in `ForSubagent` for a
subagent). The loop answers with `UiUpdate::StatusSnapshot`, mapped to
`DomainEvent::StatusSnapshot`, which opens `Focus::StatusPopup` (modal) via
`AppState::open_status_popup`. When a subagent loop exits, `RunState::into_final_context`
publishes its exact final snapshot into the `FinishedStatusRegistry` shared with the root's
`SubagentManager` (`finished_status`), and the root loop answers a later request for that run
from it. For a finished subagent without a kept snapshot (e.g. after a resume) the
root loop rebuilds the snapshot from the persisted subagent transcript
(`StatusSnapshot::from_finished_subagent`, `agent/finished_status.rs`, via
`Store::read_subagent_session_state`): model, parameters and context length from
the latest `model_changed`, agent type and allowed tools from the header, a `Context`
hydrated from the messages plus the latest compaction snapshot. The allowed tools
are persisted in the subagent header because the popup lists only them, which keeps
calls to unknown tools out; transcripts written before that list was persisted
are treated as having an empty allowed-tools list. System prompt and tool schemas
are not persisted, so those segments are dropped and the popup adds a note
(`finished_subagent`). An unreadable transcript yields a notice in
the subagent's own view.

`StatusSnapshot::tool_call_counts` counts every assistant tool call by name over the whole
transcript (`tool_call_counts`, `agent/finished_status.rs`). The popup sums all counts for its
Tools label, even when a call's name is absent from the allowed-tools list; per-tool counts are
shown only for allowed tools.

`StatusSnapshot::timeline` (`agent/status_timeline.rs`) merges `model_changed` and `compaction`
events in file order; identical consecutive model entries (every process start records one) are
dropped. A loop with a session store flushes it and reads the events, so the history covers startup
and resume; a loop without one (a running subagent) falls back to the active model plus
`Context::compaction_history`, without timestamps. The popup renders it as a "History" list of one
text line per event, prefixed with the UTC date and time (`YYYY-MM-DD HH:MMZ`, blank when unknown)
so multi-day sessions stay readable (long lines wrap with a hanging indent under the event text
instead of being truncated): model lines show the model and only the parameters that changed,
compaction lines show `before → after tokens (change)` or `effect not recorded`, followed by the
average reduction.

The snapshot is built in `RunState::status_snapshot`. Its `ContextBreakdown`
(`context_breakdown.rs`) comes from `Context::context_breakdown`
(`agent/context/breakdown.rs`), which splits message 0 by the
`SystemPromptOrigins` (`system_prompt_origins.rs`). The prompt string is
rendered from those origins, so they stay the single source of truth; sources
are sentinel labels, never absolute paths. Percentages use
`max(effective context length, used)` as the denominator. The widget
(`tui_widgets/status_popup.rs`) writes its rect, visible rows and clamped
scroll offset back through `sync_from_draw`. The popup is always the terminal
width minus six columns wide (three-column margin on each side) and spans the
full height of the conversation list (`conversation.chat_area`; 80% of the frame as a
fallback before the first chat draw). When the content overflows it keeps a
one-column gap between the text and the scrollbar. Text selection mirrors the
help popup: `StatusPopupState` keeps the plain text of every line as drawn
(`rendered_lines`) plus `selection`/`drag_active`; the widget writes
`layout.status_popup.content_area` each frame, left-drag inside it selects (in
absolute line coordinates, so it survives scrolling) and releasing copies a
non-empty selection to the clipboard.

## Steer ordering

While an agent is busy, the presenter shows a new steer as queued and the loop
keeps it outside `Context`. After `SteerApplied`, the loop commits it after the
current round's emitted messages, so persisted order matches what the model
saw. If the round is cancelled first, the steer is not sent.

## Interrupted response streams

The provider reports a broken stream as a typed `StreamInterrupted` error
(carrying the idle gap) so `start_request` can tell it from provider error
frames, which are never retried. The retry re-sends the identical request and
drops the partial text, thinking and tool-call fragments, so the context never
sees them; the UI has already rendered them and shows them again after the
retry, which the notice explains. Subagents benefit equally because a stream
error otherwise fails the whole delegation and discards its work. Gateways that
drop silent connections (observed at about 15 s during long reasoning) are the
motivating case.

## Copilot provider

- Copilot reuses the OpenAI-compatible transport instead of a separate one
  (see [provider notes](./provider-notes.md#copilot)). Its two
  differences are a per-request base URL and bearer token (the session
  token's `endpoints.api` and the exchanged token) and a few headers, so the
  transport has a `RequestAuthorizer` hook rather than a Copilot branch.
  `ProviderSelection::OpenAiCompatible` carries an empty `base_url` for it.
- The transport speaks both Chat Completions and the Responses API
  (`openai_responses`). The Responses body is projected from the serialized
  Chat Completions messages, keeping one source of truth for attachment and
  tool-outcome handling. The protocol is chosen per request through the
  provider's `ModelCatalog` (`uses_responses_api`); only Copilot's catalog
  answers true, for models whose `supported_endpoints` list `/responses` but
  not `/chat/completions`. A catalog whose `is_loaded` is false is listed once
  by the first chat; if that load fails the request uses Chat Completions.
  Responses streams end with `response.completed`, not `[DONE]`.
- Model discovery is provider-shaped, so the transport holds a
  `ModelCatalog` trait object (`with_model_catalog`) instead of parsing
  `/models` itself: `parse` turns a body into `ModelInfo`s (and may record
  state), `is_loaded` and `uses_responses_api` default to `true`/`false`.
  `DefaultModelCatalog` keeps only ids, so plain OpenAI-compatible backends
  advertise no context length, modalities or efforts. `OpenRouterModelCatalog`
  (`openrouter_provider.rs`), `CopilotModelCatalog`
  (`copilot_provider/catalog.rs`) and `EdenAiModelCatalog`
  (`edenai_provider.rs`) hold their provider's shape; Ollama keeps its native
  `/api/tags` + `/api/show` parsing. Generic helpers
  (`order_reasoning_efforts`, `parse_input_modality_names`,
  `parse_reasoning_object`) live in `llm.rs`.
- The 2 s request spacing and the exchange single-flight both live in
  `CopilotAuth::authorize()`, so every clone of a connection (subagents,
  `with_runtime_config`) shares one clock. HTTP retries inside a chat request
  do not pass through it and are not spaced.
- `X-Initiator` is derived from the `Message` list, not the serialized body:
  the body cannot tell an implicit user message (tool note, compaction
  trigger) from one the user wrote.
- `ylva connect` is provider-agnostic in `src/connect_command.rs`; each
  provider kind implements the `ConnectFlow` trait in
  `src/connect_command/providers.rs` (`kind`, optional `env_variables`,
  `connect`) and returns a `NewConnection` (the provider-specific
  `[provider_connections.<name>]` keys plus the `.env` entries they refer
  to). The core adds `provider`, writes the files, and seeds the workspace
  `.gitignore` when `.env` entries exist. A new provider only adds a flow
  and a `ConnectCommand` variant.
- `ylva connect` validates the config and `.env` before the browser flow or
  the questions (using the flow's declared `env_variables`), so a refused
  name fails early; the entries returned by `connect` are checked again
  before writing. The EdenAI/Ollama/OpenRouter key is
  read with crossterm raw mode to avoid echo; piped stdin falls back to one
  line per answer.

## Release check

- The GitHub request sits behind the `ReleaseFetcher` trait in
  `src/version_check.rs`: integration tests cannot rely on `cfg(test)` guards
  in library code, so tests inject a stub instead of reaching the network.
- The last-check timestamp is also written when the request fails, so an
  offline machine retries once per interval rather than on every start; the
  previously cached version is kept.
- The late result reaches the TUI through `TuiDisplayMetadata`, which survives
  session switches, and is part of the intro render-cache key.

## Inter-agent messages

- A child's `message_parent` is a real tool that sends over the parent's
  `SubagentManager` channel; `get_subagent_status` and `steer_subagent` resolve inside
  the tool queue (like `spawn_subagent`) because they need the manager.
- Parent-to-child text arrives as `AgentCommand::ParentMessage`. While a reply wait is open
  (`ParentLink.pending_reply`) it completes the wait; otherwise it joins `pending_steers` as a
  `PendingSteer::AgentMessage` (a harness notice recorded with `UserMessageKind::AgentMessage`,
  which keeps the sender and raw text so resume rebuilds the bubble and the session listing counts a
  parent's message as active input), drained by the same safe-point injection as user steers.
  Wake-ups of an idle parent bump `iterations` like every other re-prompt.
- The UI shows a received message when the model actually receives it, not on arrival:
  `UiUpdate::AgentMessageQueued` stages it per run and `AgentMessagesCommitted` moves it to the
  transcript tail at the injection safe point. Discarding `pending_steers` (stream error, tool-call
  limit, cancel) also commits, so staged messages never linger. Only a reply to an open
  `message_parent` wait, or an idle recipient without pending tools, shows immediately. The staged
  view model owns the bubble ID and expansion state before delivery, so queued messages use the same
  Markdown body, mouse hit-testing and expansion feedback as committed ones; commit moves that
  identity and state into the transcript without reapplying the arrival configuration.
- `PendingTool::execute` drops a non-cooperating tool future on cancel, so
  `message_parent` clears its open wait with a drop guard.

## Shared blackboard

- One `Blackboard` handle per root agent is created by the agent factory and cloned into every
  spawn configuration, like `ParentLink`, so nesting depth does not matter and there is no global
  registry. This is the one shared channel next to the per-link transport (see
  [ADR 0010](./architecture-design-records/0010-shared-blackboard-per-agent-tree.md)).
- Every rule (key format, caps, claim race, revision counter) is decided by one `apply` call under
  the board mutex; tools only parse and render. A `watch` counter signals changes.
- `board_wait` evaluates a pure wake predicate against the locked state, then awaits the signal,
  its timeout, tool cancellation or the agent's `WaitInterrupt`. User, parent and child messages
  interrupt a board wait while remaining queued for the next safe point. Run endings are written
  into the board by `SubagentManager` at finish, failure and
  cancellation with a board-wide sequence, so "ended during the wait" is a sequence comparison.
- Writer and claimant end rules only see runs that already appear on a matching entry, so a
  subagent that ends without ever writing the key is invisible to them. `until_run_ended` adds an
  explicit run to the predicate; it is checked last, so board changes win.
- A root claimant never counts as ended; only subagent runs have run endings. Deletions are kept
  in a revision-stamped log because a deleted entry no longer exists for the wake predicate. The
  board is closed by a drop guard when the root loop returns for any reason (and on Stop), so
  waiting subagents are never stranded; the next idle root prompt reopens it.
- `board_read` shares the parent's poll pacer with `get_subagent_status`; `board_wait` bypasses it.
- Changes are persisted by a board subscriber, not by the tools; resume restores state and reopens
  `in_progress` entries as the harness. Compaction never touches the board; the post-compaction
  index notice (keys, statuses, revisions, no texts) is queued as a normal harness message, so the
  default compaction prompt only asks the summary to keep the board keys the agent waits on,
  claimed or delegated (with run ids) and the dependent next step.

## Linux porting: clipboard owner and macOS path alias

- Linux clipboard writes go through one retained `arboard::Clipboard` owner
  for the TUI lifetime (`ArboardClipboard` owns the owner; the trait
  `ClipboardSink` keeps tests on a no-op). This is required because X11/Wayland
  clipboard data is served by the owning process — dropping the owner after
  each copy can make the text disappear. Persistence after exit is not
  promised without a clipboard manager.
- Source-filesystem layout is otherwise portable; the only `cfg`-gated leak is
  the macOS `/private` path-alias disclosure rule
  (`cfg(target_os = "macos")`), because `/var`→`/private/var` aliasing is a
  macOS artifact.
