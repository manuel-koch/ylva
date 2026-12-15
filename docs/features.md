# Ylva agent-harness features

## General

- Rust-based terminal AI agent, runnable as a CLI or TUI
- Implements agent-harness functionality
- Unknown configuration keys are reported once at startup with file, key path
  and a *did you mean* suggestion: as a notice in the TUI conversation, on
  stderr in CLI mode, and in the log. `--strict-config` makes them fatal.

## Agent Skills

Agent Skills are reusable, task-specific instructions that agents load when
needed. Ylva discovers them from local user and workspace folders.

- Choose which skills each agent type can use.
- Skills provide guidance, not extra file, shell, or subagent permissions.
  Loading a skill does not execute scripts.
- Load-skill bubbles show the name and duration; expand to see the source and
  instructions, including in resumed conversations.
- Restart Ylva to pick up skill changes. Previously loaded instructions remain
  in saved conversations.

See [skill configuration](configuration.md#agent-skills) for setup and access
controls, and [skill commands](cli-options.md#skill-commands) for listing skills
and CLI options.

## Build Info

Use `ylva --version` to print build provenance (`Version`, `Commit`,
`Built`, `Profile`, `Features`), followed by the Ylva home (`YLVA_HOME`, or
`~/.ylva`) and the workspace root discovered from the current directory. Paths
under the operating-system home directory print with a leading `~`; other paths
print in full. An unresolved home or undiscovered workspace prints
`not resolved` or `not discovered`.

## New-release hint

At TUI startup Ylva checks the GitHub Releases API for a newer release, at most once per 24 hours
and without blocking startup. When a newer version is known, the startup logo shows
`vX.Y.Z available: <release URL>` under the `profile:` line, and the F1 help dialog shows it on its
`Version:` line. `ylva --version` notes it on the `Version:` line, right after the current
version, from the cached result only; it never touches the network. A failed request is silent
(logged only), pre-releases are ignored, and the headless CLI never checks.

The last check time and the latest version found are cached in
`~/.ylva/version-check.toml` (see [persistence](./persistence.md#version-check-cache)),
so starts within the interval show the hint without a request. Opt out with
`enabled = false` in that file or `YLVA_NO_VERSION_CHECK=1`; see
[CLI options](./cli-options.md#environment-variables).

## Logging

Ylva can write text or JSON logs for TUI and CLI runs, including an `INFO`
approval trail for tool calls. See [Reading Ylva logs](./logging.md) for
diagnostic fields, a worked approval trail, and what to review before sharing
a logfile. Use the [CLI flags](./cli-options.md#flags) to enable logging.

## CLI mode

Non-interactive, one-shot session: the initial user turn is sent to the
agent, and the assistant response is streamed to stdout as it arrives. The
committed session is persisted incrementally.
CLI prints the identifier of the persisted session on exit via `stderr`.
Argument parsing is `clap`-backed (see [CLI options](./cli-options.md)):
`--help` prints usage to stdout and exits successfully; unknown flags and
missing values are usage errors. Exit codes are a contract for scripts and CI:
each run ends with one documented code (see [exit codes](./cli-options.md#exit-codes)).
ctrl-c or SIGTERM stops a headless run cooperatively and exits with the interruption code.

Selected automatically when stdout is not a terminal, or forced via `--no-tui`.

When CLI stdout is a color-capable terminal, section headers and tool status
lines use the same semantic colors as their TUI bubbles. Colors are disabled
for non-terminal output, `TERM=dumb`, or `NO_COLOR` in `--color=auto` mode.
Use `--color=no` to force plain output or `--color=yes` to force colors;
these modes affect CLI output only and do not affect the TUI.
Tool-call status blocks are separated from preceding assistant output by a
blank line, while each call's completion status remains adjacent to its
invocation.

Initial user turn resolution: `--prompt <text>`, else piped stdin read to EOF
(only when stdin is not a terminal) — e.g. `echo '…' | ylva`. In the TUI, an
initial turn that is a slash command (e.g. `--prompt '/models'`) runs the
command rather than being sent to the model.

Tool approval is host-driven: `read`/`glob` are auto-approved when the
sandbox abstains; `write` and `edit` require explicit user approval by
default; `bash` requires user approval by default but is subject to
structural sandbox rules (backgrounded commands, variable-assignment
prefixes, unquoted glob/brace expansion) and configurable `[tools.bash]`
rules — see "`bash` command rules" in
[configuration](./configuration.md#bash-command-rules). Command rules can use
argument allow-lists or presence filters backed by conservative built-in
grammars; unknown/ambiguous syntax prevents complete allow-list matches.
First-argument legacy numeric `head`/`tail` options such as `-20` match
the same filters as `-n`/`--lines`; `git log -N` matches `-n`/`--max-count`
filters before the `--` terminator.
`git check-ignore` supports explicit path operands and `-v`/`--verbose`,
including `--` termination; other reporting/input modes remain unsupported.
Every `bash` call runs with `YLVA_SESSION_ID` set to the session ID of the calling
conversation (a subagent's own session ID in subagents) so
scripts can correlate their work with the session
([CLI options](./cli-options.md#set-for-bash-tool-calls)).
These are approval heuristics, not proof of read-only execution or enforced
isolation: they do not pin executables, scope Bash operand paths, or prevent
secret reads and exfiltration. Explicit unconditional command approvals remain
user-owned opt-outs. For ordinary path tools,
when no tool-specific rules are configured, a built-in floor applies: a path
outside the workspace root (the launch directory
when no workspace marker exists) — or a dot-prefixed
component anywhere in the resolved absolute path, except for `glob` enumeration,
which only lists paths — requires
user approval instead of being auto-approved or rejected outright. The
resolved path is the physical location that is opened: symlinks are followed
and `..` is applied after them, so `link/..` is judged relative to the
symlink's target. Path tools can instead use configurable rule lists,
including the opt-in `cross_filesystem` rule that matches paths on a
different filesystem (device) than the sandbox root.
Custom glob rules keep wildcards within one path component and never match
dot-prefixed components unless the pattern spells the dot; only the bare `**`
catch-all matches everything, and `auto_denied` globs with other wildcards are
config errors — see
[custom glob matching](./configuration.md#sandbox-tool-approval-rules).
A profile-level `[tools.<name>]` or higher-precedence
`[agents.<type>.tools.<name>]` explicit `rules` list fully replaces, rather
than supplements, the lower-tier rules. Omitting `rules` inherits them, even
when the table configures a timeout — see
[sandbox rule replacement and precedence](./configuration.md#sandbox-tool-approval-rules).
`load_skill` is an exception: without configured rules, it auto-approves eligible
skill instructions instead of applying the ordinary floor — see
[skill loader policy](./configuration.md#agent-skills).
`--auto-approve-write` and `--auto-approve-edit` append catch-all approval rules
after the applicable rule list, so these flags retain final precedence.

Unknown tool names return per-call errors to the model without interrupting
other calls in the batch. The next model request starts only after the batch's
known tools have completed, including any pending user approval.

Tool status lines render as `[tool] <title> …` (e.g. `[tool] Read docs/features.md [limit=32]`);
bracketed props come from the tool's title arguments ranked by schema field
order, so a labeled `bash` call renders `[tool] Bash echo hi [label=Greet the user]`.
The first-ranked argument is the call's payload (`terms`, `command`, `path`)
and is shown inline; both it and every bracketed prop are truncated with a
trailing `…` once they pass their display budget (80 and 40 characters)
instead of being replaced by a length placeholder, so a long query or command
still shows its head and the status line never wraps.

In CLI mode a tool line is printed once the outcome is known
(`done`, `error`, `killed`, or `denied`); there is no line when the tool
starts, so its content is not printed twice. A tool still running after
2 seconds gets a single `[tool] <title> running…` line so long calls
(`bash`, `web_fetch`, `web_search`) show they are alive. Lines from a subagent are
prefixed with `[subagent <run_id>]` so concurrent subagents can be told apart.

`--auto-approve-spawn` lets a spawned subagent (see [Subagent delegation](#subagent-delegation)) run
to completion before the one-shot CLI process exits, instead of exiting as soon as the parent turn
finishes. Without this flag, `spawn_subagent` is denied outright in CLI mode, even when the agent
can spawn: availability (`can_spawn`) is not approval, and the denial names this flag. The TUI
prompts for approval instead. See [CLI options](./cli-options.md) for a constrained example. See
[implementation notes](./implementation-notes.md#cli-driver) for details.

Provider configuration is loaded from the selected profile's optional `.env`
file and the process environment; see [CLI options — Environment
variables](./cli-options.md#environment-variables).

## Session Persistence

Every conversation is appended to a JSON Lines file under
`${YLVA_HOME:-${HOME}/.ylva}/chats/<project_key>/<session_id>.jsonl` as it happens
for TUI and CLI alike. A killed `ylva` process leaves everything already committed
intact.

- Sessions are grouped per project by a hash of the canonicalized launch
  directory, so the same checkout always lands in the same folder. Linked git
  worktrees map to the equivalent path of the main checkout and share its
  sessions.
- `ylva session list` discovers raw and archived sessions, least recently used first.
  Each row shows `[turns: N, tools: M]` (same values as the JSON listing); on Unix, sessions
  with a held writer lock add `, live` inside it.
  `--include-subagents` groups subagents beneath their parents with nested `+`
  markers; timestamps show the latest persisted activity, not creation time.
  `--format json` prints the same sessions as a machine-readable JSON array,
  including turn and tool-call counts ([fields](cli-options.md#json-output)).
  Manual `delete`, `compress`, and `decompress` commands accept UUIDs,
  `--before`, or `--all` and support read-only previews. `--before` compares last
  use, preserving recently resumed sessions regardless of their creation age.
  `delete --untitled` selects root sessions with no nonblank title. There is no
  automatic maintenance. See [Session commands](cli-options.md#session-commands).
- Every start begins a **fresh** session: Ylva never auto-resumes and shows no
  startup picker.
- `--conversation-id <uuid> --clone` starts a **new** session that replays
  an existing one: the source file is left byte-for-byte unchanged, the clone
  gets its own session id with a `cloned_from` link in its header, and all new
  writes go to the clone. Only root sessions can be cloned, and a source
  another Ylva process holds open fails cleanly without creating anything.
  See the [clone contract](persistence.md#clone-contract).
- `--conversation-id <uuid>` re-attaches an existing session, replays its
  prior transcript into the next headless request and the TUI chat view, and
  appends the new turn; an unknown id is an error rather than a silent fresh
  session. Tool bubbles retain their persisted metadata, and completed or
  interrupted subagent runs remain drillable; a subagent's own transcript is
  loaded lazily on first drill-in. See the [resume contract](persistence.md#resume-contract)
  for compatibility and orphan-recovery details.
- A session is exclusively locked while open, so a second Ylva cannot
  interleave writes or maintain the same identity, even across title replacement
  and archive restoration.
- Lossless gzip archives remain discoverable, readable and cloneable. Explicit
  resume restores raw JSONL under lock. Deletion preserves descendants shared
  with surviving roots/clones. See
  [archive recovery](persistence.md#manual-maintenance-and-archive-recovery).
- [`ylva session export`](cli-options.md#exporting-sessions) reads plain or
  archived sessions without restoring them or starting a model. Export linked
  subagents as portable bundles, with readable Markdown or source-referenced
  JSONL. Sanitization uses a local scanner and is best effort; `--raw -f jsonl`
  preserves every captured byte. Use an optional metadata manifest to verify
  sources and check for partial results.
- Subagent runs record a start/result pair in the parent session and write
  their own transcript alongside it.
- Session titles are concise summaries generated by the configured utility
  engine (without `utility_engine`, the TUI uses the conversation's current
  engine, including after `/models`). Roots use the first explicit user
  message and first non-empty completed assistant reply; tool-call envelopes
  alone do not count as the reply.
  Subagents can instead use their original task and completed `agent_finish`
  result or error, so tool-only runs can receive generated titles.
  The utility exchange is isolated from the visible conversation and is retried
  on resume if it fails or is interrupted. Existing titles remain unchanged;
  there is no task-label fallback or automatic backfilling.
- On exit, Ylva prints the final active session id, its persisted title when
  available, and a ready-to-paste
  `ylva --conversation-id <uuid>` command to stderr, so resuming never
  requires hunting through the chats directory.
- The root agent type is part of the session's metadata: a resume continues
  with the type the session last stored unless `--agent <type>` says
  otherwise, and an explicit override is persisted as the session's latest
  selection so the next resume keeps it.

See [persistence](./persistence.md) for the on-disk format and the full resume
contract.

## Context management and compaction

A long conversation must keep fitting the active model's context window
without losing anything the user can still read.

- **Compaction-engine capacity warnings.** CLI and TUI check the selected root and all
  configured agent types at startup, even before any user prompt or subagent
  spawn. Equivalent startup warnings are consolidated into one notice listing
  all affected agent types; different capacity conditions remain separate.
  They warn when a root or subagent's soft compaction trigger, including prompt
  and request overhead, can exceed its selected compaction engine's effective
  context window. `/models` switches recheck capacity immediately, even while
  idle, without repeating an unchanged warning on the next prompt. They also
  warn before an actual oversized summary request. Warnings are advisory:
  attempts still run and existing failure recovery is unchanged. Each agent
  type can select its own compaction engine. When neither the profile nor
  agent type explicitly selects one, compaction follows that agent's active
  conversation engine. An explicitly selected compaction engine retains its
  named engine's configured model and settings in an independent Engine
  runtime, even when the conversation uses the same engine name. See
  [per-agent configuration](./configuration.md#per-agent-configuration).
- **Transcript vs. model view.** The transcript is the durable, ordered
  record of every message and never loses one. The *model view* is what a
  request actually carries: the leading system block, an optional compaction
  summary/recovery handoff, latest task anchor, and retained tail with bounded
  model-only result overrides. Original tool bodies, metadata, and display
  sections remain canonical. The outer
  agent loop is the only writer of both; background summarization only ever
  receives an immutable snapshot of the prefix it summarizes.
- **Token estimates.** The compaction budget estimates the model view and
  active tool definitions using `tiktoken-rs` `cl100k_base`. The footer instead
  estimates tokens for the serialized JSON Chat Completions request body
  sent by OpenAI-compatible providers, including its roles, JSON structure,
  tools, and provider-specific fields. It counts the JSON body as text. It does
  not reproduce provider-side request processing or the selected model's
  tokenizer, so it is not the serving model's actual input-token usage.
  The footer can also show a model-view estimate; see the
  [context-usage readout lifecycle](#tui-architecture) for request, startup,
  model-selection, compaction, and clear updates. The footer shows the
  token estimate and percentage without an estimate-source label. With
  `YLVA_TOKEN_USAGE_DUMP_PATH` set, Ylva appends a metadata-only JSONL record
  with the same local estimate, a UTC
  timestamp, its session ID when available, and any provider-reported
  prompt/input count received for that request. The provider count reflects
  serving-side accounting when available. Neither estimate is billed usage.
  The compaction estimate and serialized-body estimate can differ because they
  count different representations.
  Providers may omit usage, and interrupted streams retain an unavailable value
  rather than reporting zero. See [CLI options — Debug](./cli-options.md#debug).
  With `YLVA_RUN_REPORT_PATH` set, Ylva also keeps one JSON file with the live
  run totals (turns, tool calls, token estimates, provider-reported tokens and
  the model usage costs) up to date for an external supervisor; see
  [run report](./cli-options.md#run-report-ylva_run_report_path).
- **Automatic compaction.** A completed turn or tool outcome at the soft
  threshold (default `0.7`) schedules one useful completed-prefix summary,
  including the prior summary/handoff as source. An open tool-call group is
  excluded; later admitted tools continue without soft-pressure cancellation.
  Results apply only at a safe boundary. Empty or task-only prefixes do not
  repeatedly schedule futile summaries. Generation/request IDs reject late
  outcomes. The root/subagent-scoped `· Compacting…` indicator remains active
  until application on success and clears on failure, timeout, stop, or clear.
  Failure notices include the provider's error and underlying causes when available.
- **Bounded continuation.** Every request is checked against the local safe
  ceiling: window minus 10% reply reserve, 5% safety margin, and 512 estimated
  tokens of overhead. At hard pressure (default `0.9`) or above that ceiling,
  an already-running summary gets only its remaining original timeout; commands
  remain responsive. Empty, failed, growing, or inadequate summaries lead to
  measured lossy recovery, not unbounded waits/retries. Recovery first clips
  older outcomes, removes older complete groups with a real-content handoff,
  clips retained outcomes, then shortens summary/handoff. The latest explicit
  request remains verbatim unless shortening is necessary to fit the ceiling.
  The target (default `0.5`) is best-effort, not permission to erase the task.
  Omission markers count toward the budget; tool IDs and matching outcomes remain
  paired. If immutable instructions/schemas plus a valid task cannot fit, the
  turn stops with an actionable error. A recognized provider context rejection
  can retry once with 25% extra request-local margin, only before any response
  text/tool-call deltas; completed or partial operations are never replayed.
- **Tool batches and results.** Only the first six requested positions are
  eligible, in their original order, across all tools and root/subagent runs.
  Unknown, invalid, denied, or budget-skipped positions are not backfilled.
  Remaining result allowance is shared across unresolved calls after reserved
  error framing; a call needs at least 256 estimated tokens to start, and approval
  rechecks the current allowance. Insufficient allowance can pause only for an
  existing summary within its remaining deadline, otherwise each call closes
  with one explicit not-executed error. The model must resubmit only skipped
  operations in smaller batches; the harness never retries them automatically.
  Skipped rounds still consume the tool-use iteration limit. All large tool
  results, partial errors, and subagent reports receive bounded model projections;
  source/network safety caps remain separate. Binary payloads and descriptors
  stay whole or are omitted together with an explicit textual notice.
- **Notices and diagnostics.** Scheduling, waiting, summary application, budget
  pauses, skipped calls, lossy reduction, and irreducible failure are distinguished
  without implying that clipping was successful summarization. Original content
  remains browsable. Applied summaries/recovery refresh the model-view estimate.
  Metadata-only reduction logs record trigger, request identity, safe boundary,
  stage, before/after estimates, projected/clipped counts, admitted/skipped calls,
  batch cap, remaining allowance, and terminal reason. Local estimates remain
  advisory, not provider-reported usage or billed tokens.
- **Summary generation.** Compaction summarizes earlier conversation to reduce
  model context while retaining the information needed to continue the work.
  Summary guidelines can be customized through
  [`COMPACTION.md`](./configuration.md#compaction-summary-prompt-compactionmd).
  See [engine configuration](./configuration.md#engine-configuration) for
  engine and timeout settings.
- **Scope.** Root and subagent contexts compact independently using the
  settings resolved for their agent type. Subagents wait for pending summaries
  before reporting completion and resume work after compaction changes their
  model view. In the TUI, `/compact` requests manual compaction of the root
  conversation only; see [slash commands](#slash-commands).
- **Persistence and resume.** Each applied snapshot appends a `compaction`
  event (never a rewrite); bounded overrides/handoffs append `model_projection`
  events, selected by revision even at the same boundary. Resume and clone
  restore the model view across rebuilt system blocks without duplicating
  synthetic transcript messages. See the
  [persistence format](./persistence.md#compaction).
- **In the TUI.** The transcript keeps every message and shows a
  `── compaction · N messages summarized ──` divider at the boundary (both
  on replay and when a summary is applied live), and the footer's
  key-hints row right-aligns the latest usage readout (`64.2K (45%)`).
  Compaction refreshes it immediately from the compacted
  model view; the next request replaces it with that serialized request's
  estimate.

## Model usage costs

Ylva totals the cost that the provider itself reports for completed model
requests during one run.

- **What counts.** Only provider-reported costs; there are no price tables and no token-based
  estimates. Currently OpenRouter reports a cost (USD, `usage.cost`), EdenAI one (USD, top-level
  `cost`) and Copilot one in `AIC` (`usage.copilot_usage.total_nano_aiu`); Ollama (local
  and Cloud) and plain OpenAI-compatible providers report none and contribute nothing; see
  [provider notes](./provider-notes.md#usage-and-cost-reporting). Root, subagent, session-title and
  compaction requests all count, including requests that failed or were cancelled after the provider
  reported a cost.
- **Scope.** The total spans the whole process, is kept separately per
  currency, and is not reset by `/clear` or a session switch. It is never
  persisted or stored in session data. Tracking is best-effort; the
  provider's own billing is authoritative.
- **Footer.** The TUI footer shows the total left of the context usage
  readout (`0.12 USD · 64.2K (45%)`) in every view, including subagent views.
  In the three-row layout the readout has its own row below the status row.
  Amounts use two decimals, currencies are joined with ` + `, a non-zero
  total below 0.01 shows as `<0.01 USD`, and nothing is shown until a request
  reported a cost. On narrow widths the cost is dropped before the context
  usage readout.
- **Exit.** When at least one cost was recorded, the exit output (TUI and
  headless CLI) adds a `Costs:   <value> <currency>` line between `Title:` and
  `Resume with:`.

## Model usage tokens

Ylva totals the input and output tokens that providers report for model
requests during one run, and how many input tokens were served from the
provider's prompt cache.

- **What counts.** Only provider-reported values, never estimates. Requests
  from root, subagent, session-title and compaction engines all count. A
  provider that omits a field contributes nothing to it, so totals can
  undercount; see [provider notes](./provider-notes.md#usage-and-cost-reporting).
- **Scope.** Process-wide, not reset by `/clear` or a session switch, never
  persisted.
- **Footer.** The TUI footer shows the totals as a live counter left of the cost:
  `↑12.3K (66%) ↓2.4K · 0.12 USD · 64.2K (45%)`. `↑` is input and `↓` output tokens; the percentage
  after `↑` is the share of input tokens the provider served from its cache. Each part appears only
  once a provider reported it. When the row is too narrow the percentage is dropped first, then the
  tokens, then the cost; the context usage stays. The same order applies to the readout row of the
  three-row footer layout. At least three blank columns separate the key hints from the readout. The
  footer has two rows (status with the engine label right-aligned; hints and readout). It grows to
  three rows (status with the engine label right-aligned; readout right-aligned; hints) below 70
  columns, or when the full readout would not fit beside the shortest idle hints (`enter`, `ctrl-c`,
  `F1`); the choice ignores the current hints so typing never changes the height.
- **Exit.** When any value was reported, the exit output (TUI and headless
  CLI) adds a line after `Costs:` (or after `Title:` when there is none) and
  before `Resume with:`: `Tokens:  12.3K in (8.1K cached, 66%) · 2.4K out`.
  The cached part appears only when a provider reported cache hits; the
  percentage is cached over input tokens.

## TUI mode

Interactive terminal UI launched automatically when stdout is a terminal
(see [TUI Architecture](#tui-architecture)). When stdout is not a terminal
(piped or redirected), Ylva falls back to the CLI driver.

The TUI window title is `<session title> - Ylva Agent Harness` once the
generated session title has been persisted. Untitled or newly cleared sessions
use `Ylva Agent Harness` until generation completes. The previous terminal
title is restored when the TUI exits.

## Model Provider

Currently the following AI model providers are supported:

- Ollama (OpenAI-compatible chat plus native model discovery endpoints)
- OpenRouter (via OpenAI-compatible endpoints; requests carry app attribution
  headers identifying Ylva, see [provider notes](./provider-notes.md#openrouter))
- EdenAI (via its OpenAI-compatible `/v3` endpoints; requests carry a usage tag
  with the application name and version, see [provider notes](./provider-notes.md#edenai))
- Copilot (via OpenAI-compatible endpoints, using the Responses API for models
  that only support it; log in with `ylva connect copilot`)

An optional per-engine `max_output_tokens` limits the tokens a model may emit;
see [configuration](./configuration.md#output-limit-max_output_tokens). When the provider
reports a response cut off at that limit, a red trailer appears below the truncated
response or thinking bubble.

`ylva connect <provider>` sets up a connection for any of them: Copilot with a
device-flow login, EdenAI, Ollama and OpenRouter by asking for the base URL
and API key. It updates the profile's `config.toml` and `.env`; see
[connect commands](./cli-options.md#connect-commands).

A provider connection's `allowed_models` list (see
[favorite and allowed models](./configuration.md#favorite-and-allowed-models))
is enforced for every profile-built engine: initial, default, agent, named, raw
and direct selections, subagents, utility requests and compaction. A disallowed
selection is rejected before any model, reasoning, window, modality or active
engine state changes, and a chat request with a disallowed (or, under a
restriction, unbound) model fails before anything is sent.

Named provider connections are constructed independently, so multiple connections can use the same
implementation (for example, local Ollama and Ollama-Cloud). The conversation footer shows the
active named engine and model while the live configuration equals the engine's configured baseline
(model, reasoning effort, context-length override, output-limit override); once a `/models` pick or
parameter edit deviates, it shows `provider_connection → model` instead, and the compaction switch
notice names `provider_connection/model` likewise. Direct unnamed engines show only the model.
`/models` queries each connection once, reuses a successful result for 30 minutes within the run
(failures are retried on the next `/models`), renders the model name (the ID after its last `/`) in
bold, shows the provider catalog price as a `price: input/output $ per 1M` segment (USD per million
tokens, or `AIC per 1M` for Copilot AI credits; `price: free` for zero; a provider-advertised
long-context tier adds `long-context price:` lines under the selected row, without a context-size
boundary; nothing when the catalog advertises none; display-only, never part of the cost total),
shows an optional user-supplied `score:` segment from `model-scores.toml` (see
[model scores](./configuration.md#model-scores)), and lists configured named engine shortcuts before
favorite models and the remaining raw `provider_connection/model` catalog entries. Favorite
membership is an exact, case-sensitive provider-connection preference saved with ctrl-f from the
highlighted row in either the list or parameter popup; it does not switch the model or alter
parameter drafts. Favorites not currently returned by discovery remain configured but are hidden.
Groups are introduced by non-selectable `Engines`, `Favorites` and `Models` headings (bold, in the
popup heading color); favorites are marked with `⚑`, and model names stay aligned with or without
it. Favorites keep their configured order within each connection. Partial catalog outages retain
available choices and add a notice naming failed connections; total outages continue to show
available named-engine shortcuts. Selecting a shortcut activates that exact engine's current Engine
runtime settings, even when another engine uses the same connection and model. A raw catalog entry
keeps provider-based routing: it changes the active engine for its connection, or the deterministic
representative engine for another connection. Engine rows whose settings the connection's catalog
does not advertise get extra detail segments and render in the theme's orange warning colour; they
stay selectable. The picker title shows the number of rows, as `(visible/total)` while the filter
hides some. `model not in catalog` replaces all other warnings when the catalog lacks the model;
otherwise `context not advertised` and `max output not advertised` mean the configured value exceeds
the catalog's limit, and `reasoning not advertised` means the configured effort is rejected by the
provider's reasoning policy; the catalog's advertised efforts follow as
`(available: low, high, max)` (efforts accepted as unverified keep their `(unverified)` label
instead). Nothing is flagged for a limit the catalog does not state. The same warnings appear as an
orange `✗` transcript notice
(`Engine '<name>' has settings the provider catalog does not advertise: …`) after applying a named
engine and once shortly after startup when a named engine is active; an unreachable catalog produces
no warning. The startup check also covers an explicit `utility_engine`, an explicit compaction
engine, and each agent type's explicit `engine` and `compaction.engine`
(`Utility engine '<name>' …`, `Compaction engine '<name>' …`, `Agent '<type>' engine '<name>' …`,
`Agent '<type>' compaction engine '<name>' …`); engines that follow the conversation engine are
already covered; roles sharing one engine each get their own notice. The picker detail previews the
provider-connection/model and effective context window compaction will use for the highlighted
selection, without repeating the active conversation engine and model already shown in the TUI
footer. It uses the form `Compaction uses <provider_connection>/<model>, context: <window>`. The
detail turns orange when a fixed compaction engine would retain a different effective context window
than the highlighted choice, including raw catalog models from the same provider connection. A
different provider connection or model alone does not indicate a context-window mismatch. While the
parameter popup is open, the detail uses the popup's edited context length, so it previews the
window before `enter` confirms it; `esc` restores the stored window. Compaction that follows the
conversation selection shows the resulting pair without a mismatch warning. Explicit compaction
keeps its configured model and window across selections, even with the same engine name. Switch
notices describe the resulting compaction-engine selection.

Model discovery shows whether reasoning is supported, unsupported, or unknown, and
which effort choices are available. Some reasoning-capable models expose no adjustable
effort. Ollama models with selectable thinking levels offer those levels in the picker;
models without them use their own default behavior.

For EdenAI, model-advertised choices are separate from unverified overrides. When model
information is incomplete or unavailable, `/models` offers gateway-valid choices labelled
`unverified`, plus a provider-default reset. These choices do not prove that the upstream
model accepts or honors the effort. Explicitly unsupported or invalid model information
prevents applying an explicit effort. Named-engine shortcuts remain available during a
catalog outage. See [provider notes](./provider-notes.md#edenai) for provider limitations.

**CLI engine selection and model listing.**

`--engine <name>` selects an explicit engine for one chat run; see
[engine selection](cli-options.md#engine-selection).

The `ylva models` command lists provider catalogs without starting a session; see the
[listing contract](cli-options.md#models-command).

When the provider identifies a default among its choices, the picker marks that choice,
for example `medium (default)`. Selecting it uses the provider default rather than an
explicit override. Otherwise the picker has a separate `default` entry, with the known
default shown when available.

The `/models` parameter popup steps through the default and available efforts using
`←`/`→`, stopping at both ends. Ordinary advertised choices appear from weaker to stronger;
EdenAI's unverified choices remain separately labelled. Each picker row shows the current
effort or default, independently of reasoning capability. `◂`/`▸` mark the directions that
can still move. The footer shows the controls for the open overlay.

The popup ends with an `[ ✓ Apply ]` button; `enter` on it applies the selected model and parameter
edits, while `enter` on a value row does nothing. A named-engine shortcut applies exactly the
settings shown in its row: model, effort and overrides; it restores the configured model if a raw
pick moved the engine away. Named rows of an engine that deviates from its configuration are
labelled `(modified)`. The popup of a named row has an additional `[ Reset ]` button after
`[ Save… ]`: `enter` on it reloads the draft from the engine's configured baseline (without
confirming); `esc` discards the edits. `tab` / `shift-tab` cycle value rows → `[ ✓ Apply ]` →
`[ Save… ]` → `[ Reset ]`; `↑`/`↓` move only between the value rows (`↑` from a button returns to
them). `[ Reset ]` is shown disabled and skipped while the draft already equals the configured
baseline. Raw catalog rows have no `[ Reset ]` button. Previewing or cancelling does not change
settings. Effort edits applied with `[ ✓ Apply ]` are session-only and are not restored when
resuming a session.

After `[ ✓ Apply ]`, `[ Save… ]` opens the *save page*, which persists the draft as a named engine
(`[engines.<name>]`) in the profile file Ylva loaded at startup; there is no destination choice.
Rows of an explicit engine offer *Create new engine* (copies the origin's table without credentials)
or *Update engine* through a `◂ value ▸` mode selector; raw catalog rows offer creation only, with
the model as the suggested name. New names must be slugs (letters, digits, `-`, `_`, `.`, `/`) and
may not collide with any engine in use, explicit or implicit. The page previews the engine table
that will be written (an update shows the changed lines with their old values), the destination
file, and any re-trust guidance, as read-only text in the info area below the controls (next to the
compaction and model details). The controls always get their rows first; the info area takes the
remaining height (at least three rows) and scrolls with the mouse wheel (with a scrollbar) when it
is longer. In the model list the info area scrolls the same way. Only parameters you changed are
written: untouched context/output limits stay unset and a provider-default effort stays default. The
engine refers to a `[provider_connections.*]` table of the same file and never copies endpoints or
credentials; without such a table, or without a profile file, the page shows setup guidance instead
of saving. Focus starts on the name; `enter` only commits on a focused `[ Save ]` or
`[ Save & apply ]` button, `←`/`→` switch the mode (on the name field they move the caret). The save
buttons are disabled, skipped by tab and explained by a `✗` line while the new name is empty,
invalid, reserved (`default`) or already in use. `esc` returns to the parameters page with the draft
intact (a second `esc` discards it). Saving a new engine keeps the active engine unchanged and makes
it available in the picker and `/models` of the running session; `[ Save & apply ]` also activates
it and closes the picker. A workspace profile that changed needs re-trusting before the next launch
(the notice says how; trust is never modified). Updating the engine that is currently active takes
effect in the running session right away (the next request uses the saved settings, like a `/models`
switch); updating any other engine applies to new sessions and the next launch. Edits to the file
made outside Ylva after startup stop further saves until Ylva is restarted. Action buttons share a
row while they fit the popup width and wrap onto further rows when they do not.

A "Switched to…" notice for a `/models` switch made while a turn is running waits below the live
response and joins the transcript when the next request starts, where the switch took effect. A
resumed session shows the same notices in the same order.

An explicit EdenAI profile effort or a deliberately selected unverified override is enough
to opt in. No extra switch or confirmation dialog is required. Invalid choices fail without
silently falling back to default. Other providers retain their existing validation behavior;
see [reasoning validation](./configuration.md#reasoning-validation).

Unverified warnings appear before requests in CLI and TUI, even if the request fails,
without repeating for tool continuations. Selecting default clears the explicit effort;
returning to an unverified effort warns again. Agents sharing the same live engine share
this warning behavior; independently configured engines do not. Higher effort does not
guarantee readable thinking.

- Every outbound HTTP request (model listing, chat/SSE, Ollama metadata
  calls, and the opt-out [GitHub release check](#new-release-hint)) carries a
  dedicated `User-Agent: ylva/<version>` header so remote servers can identify
  the client.
- Outbound requests are capped at
  `MAX_CONCURRENT_PROVIDER_REQUESTS` concurrent requests per provider
  connection, shared across model discovery, metadata lookups, and chat. JSON
  catalog/detail GET and POST requests retry HTTP `429` and `5xx` responses
  with bounded exponential backoff and honor `Retry-After` delta-seconds or
  HTTP-date values when provided. A `429`/`503` carrying `Retry-After` closes
  a cooldown shared by every request of the same provider connection: no
  request starts a new attempt before that delay elapsed, and each retry adds
  up to 3 s of random jitter so parallel agents do not retry in lockstep. Such
  responses are retried up to 6 times within about 90 s of total waiting
  (other retryable failures keep 3 retries); the final error states the retry
  count and waited time, e.g. `after 6 retries over 74s`. Waits stop promptly
  on cancellation.
  Chat requests use the same retry policy before streaming begins; a provider
  error frame is surfaced as a conversation error instead of a successful
  empty reply. A stream that breaks midway (connection reset, or a close
  without `[DONE]`) is re-sent automatically, up to 2 times with a 2 s and 4 s
  backoff, for the root agent and subagents alike. The partial response is
  discarded and a notice announces each retry; when retries run out, the error
  names the silence before the failure, e.g. `no data for 15.6 s`.

### HTTP retries

All provider connections share the bounded retry and `Retry-After` cooldown
policy described above. In particular, OpenRouter admission-control responses
may carry a `Retry-After` of about 10 seconds even when sufficient credits are
available.

## Tools to be used by models

The following tools can be used by AI models during a conversation turn.

Each tool call succeeds or fails with a structured result (`ok`/`result`/
`error`, plus optional metadata) reported back to the model. When available,
`duration_ms` is the elapsed monotonic time, truncated to whole milliseconds
and separate from tool-specific metadata. Measured zero is retained; unknown
measurements are omitted. Ordinary calls measure execution after approval,
including returned errors and timeouts, but excluding queue and approval wait.
`clarify` measures the interaction from prompt dispatch to answer or
cancellation. `spawn_subagent` measures synchronous admission; its later
completion notice reports the distinct subagent run duration as optional
`run_duration_ms`. For a parent stop, the run measurement ends at loop return
or the earlier cancellation request immediately before signalling. Queued-only
cancellations have no run duration. Tool descriptions sent to the model include
their argument schema. See
[implementation notes](./implementation-notes.md#tool-result-wire-protocol)
for the wire format.

The initial tool protocol prompt and every model-facing tool description state
that Ylva accepts at most `MAX_TOOL_CALLS_PER_RESPONSE` (12) distinct tool calls
across all tools in one assistant response. If a response exceeds that limit,
Ylva discards the whole batch before any call executes, adds a concise hidden
harness notice to the next model request, and counts the rejection against the
per-turn `max_tool_iterations` budget. This bounds stream-side accumulation and
the UI work caused by a pathological tool-call batch. The iteration budget is
separate: it limits tool-use rounds over a turn, not calls within one response.
The 12-call accumulation backstop tolerates modest overshoot of the six-position
execution cap without accumulating dozens of skipped outcomes.

Independently, Ylva executes at most `MAX_EXECUTED_TOOL_CALLS_PER_BATCH` (6)
calls of one response, for root and subagent runs alike. Calls at later
requested positions — unknown or invalid calls count too — are not executed;
each gets one explicit not-executed error asking the model to resubmit only
those calls in smaller batches. A skipped round still consumes an iteration.
All tools except `agent_finish` share the remaining request allowance: a call whose share
falls below 256 estimated tokens is skipped with the same kind of error
instead of being started. Its committed output stays intact; a bounded textual
model projection uses its share, and whole binary descriptors/payloads can be
omitted together. Running tools are not cancelled for context pressure.

Path arguments given as absolute paths inside the current working directory
are displayed/executed in cwd-relative form for consistency; this does not
affect sandbox approval checks. A `~`/`~/` prefix or any
`$ENVVAR`/`${ENVVAR}` token in a path argument is expanded before use —
plain string substitution in Rust, never a shell — so a sentinel source such
as `$YLVA_HOME/AGENTS.md` can
be passed verbatim. Only path-like arguments (`path`, and `glob`'s
`pattern`) are expanded; free-form values such as `bash`'s `command` or
`write`'s `content` are passed through verbatim. Expansion happens before
sandbox evaluation and never
bypasses an approval check. See
[implementation notes](./implementation-notes.md#path-like-argument-normalization).

When a supplied path argument resolves elsewhere in the filesystem
(typically because the supplied path is a symlink), the policy and grants
judge the resolved location. The path tools `read`, `write`, `edit`,
`search` (its `path`) and `glob` (the pattern's root directory) then append
a `canonical_path=…` entry to the rendered invocation, so the approval
bubble names the location the call actually touches; for `glob` the value is
the pattern's root, not an expanded pattern. Entries are omitted when the
resolved location matches the supplied spelling (including redundant `./`
or `..` segments and macOS `/private` ancestor aliases).

### `read`

Read file content from `path` using `mode`/`offset`/`limit` and the
per-call `encoding` argument. When `mode` is omitted, the read autodetects:
valid UTF-8 text is read by lines (so `offset`/`limit` keep their 0-based
line meaning), a whole binary file recognized as PNG/JPEG/WebP/GIF/PDF is
returned as Base64 with a typed attachment, and any other binary content —
or a ranged read of binary content — fails with a retry hint to use an
explicit `mode: "bytes"`. Set `mode` to `lines`/`chars`/`bytes` to force a
unit; explicit modes are honored as requested and fail when they cannot
apply. In `lines` mode, `offset` is a 0-based line index and `limit` is a
line count. Text-oriented `lines` and `chars` reads require valid UTF-8 and
fail with an error that suggests retrying with `mode: "bytes"` (and
`encoding: "base64"` for binary data) instead of inserting replacement
characters. `bytes` reads with the default `utf8` encoding retain the
existing lossy decoding behavior. `encoding` defaults to `utf8`; set
`encoding: "base64"` together with an explicit `mode: "bytes"` to return
the selected raw bytes exactly as standard padded Base64 with no line
breaks. Byte `offset`/`limit` slicing happens before Base64 encoding.
Base64 output remains available in the model-facing result text. Memory use
follows the selected window rather than the file size: `bytes` seeks to
`offset` and reads at most `limit` bytes, and the `lines`/`chars`/autodetect
paths stream fixed-size chunks while validating UTF-8 to EOF — whole-file
buffering remains only for results returned whole (a `bytes` selection
within the cap and the complete recognized media read that bypasses it).
When the selected decoded bytes are valid UTF-8, the user-facing tool bubble
uses the normal text metadata (`read_bytes` and `read_lines`) and a decoded
content preview; opaque or invalid UTF-8 bytes show only `read_bytes`
metadata and no content section. Output is capped at 262144 raw selected
bytes (256 KiB) (`truncated` field present in result metadata when capped):
content past the cap is discarded silently with no in-text marker and the
content section is labeled `Partial output`, the same vocabulary capped
`bash` and `search` output uses. The cap wins over a larger explicit
`limit`; complete recognized media reads (PNG/JPEG/WebP/GIF/PDF Base64
attachments) are exempt, because a truncated image or PDF is unusable and
`media_type` is only recognized for complete files. An exempt whole file is
still limited to 8388608 bytes (8 MiB): a larger complete media file fails
with an explicit size error instead of being truncated or loaded unbounded.
Per-call `limit` and byte caps bound the returned source output. The common
agent path separately bounds its model-only projection using advisory
`cl100k_base` accounting; canonical media stays complete even when its payload
and descriptors are omitted from the model view together.
The `read file` debug event records full-source `source_size_bytes` and
`source_lines` alongside `raw_selected_bytes`/`raw_selected_lines` after the
tool's byte cap. The later `read result size` event records
`returned_bytes`/`returned_lines` after tool-local caps, plus the
truncation flag. Source line counts are unavailable for binary reads and
partial byte ranges.
Continue a capped read with `offset`/`limit`. Reads auto-approve when the sandbox abstains; a path
outside the workspace root (the launch directory when no workspace marker exists)
or with a dot-prefixed component anywhere in its resolved absolute path requires user
approval instead. Any explicit verdict from a configured `[tools.read]`
rule list — including the opt-in `cross_filesystem` rule (a path on a
different filesystem than the sandbox root) — is honored as-is.

### `write`

Write `content` to `path`, with the per-call `encoding` defaulting
to `utf8`. Set `encoding: "base64"` to decode standard padded Base64 and
write the resulting arbitrary bytes; invalid input fails before any parent
directory or target-file change. Requires user approval before execution
(approval-gated). UTF-8 writes retain their content previews, shown under a
`Content:` section. Base64 writes
whose decoded bytes are valid UTF-8 also show the decoded text preview;
opaque or invalid UTF-8 bytes show only the byte-count confirmation and
metadata. Content payloads are redacted from logs and argument spans. There
is no CLI/profile configuration setting or size limit added by this feature.

### Binary attachments for `read`

Binary `read`/`write` support remains an exact transport and UI-safety layer,
with provider-aware input for explicit Base64 `read` results added on top:

- Complete Base64 byte reads are inspected after slicing with magic-number
  detection. Only PNG, JPEG, WebP, GIF, and PDF signatures become typed
  attachments; partial ranges and unrecognized bytes remain ordinary Base64.
- `ToolResult` stores a provider-neutral image or PDF/file descriptor that
  references the existing Base64 result. It does not own a second payload.
- Model discovery supplies conservative input capabilities. OpenRouter reads
  `architecture.input_modalities`, EdenAI `capabilities.input_modalities`;
  plain OpenAI-compatible backends advertise none; Ollama maps `/api/show`'s `vision`
  capability to image support only. The active model's capabilities are
  discovered automatically before the first chat request, so recognized
  attachments are projected without requiring a `/models` re-selection.
  Unknown and known text-only models retain text-only behavior.
- Capable Chat Completions requests keep tool responses contiguous, replace a
  supported result's long text with an `[image attached]` or `[file attached]`
  marker, then add a hidden wire-only user message with text before the media
  part. Images use `image_url`; PDFs use a `file` part and are never sent as
  `image_url`.
- Unsupported or unknown modalities keep the complete Base64 result in the
  tool message. Synthetic user messages are not persisted or rendered in the
  TUI/CLI. Request dumps redact Base64 and inline media payloads while retaining
  safe roles, IDs, media types, and filenames.

### `edit`

Patch an existing file in-place. The file must already exist (use `write`
to create new files). Two modes:

- **SearchReplace** — supply `old_string` and `new_string`; replaces the **first**
  occurrence by default. Set `replace_all: true` to replace every occurrence in one
  call (useful when renaming a symbol throughout a file). Returns an error if
  `old_string` is not found.
- **LineRange** — supply `start_line`, `end_line` (1-based, inclusive) and
  `new_string`; replaces those lines. Returns an error if the range is out of
  bounds or `start_line > end_line`.

A unified diff preview is shown before the user approves the call, with a
two-column line-number gutter (old file | new file) so each added, removed, and
context line is annotated with its position in the old and/or new file.
Requires user approval by default.

### `glob`

Search for paths using a glob `pattern`, including wildcards like `*`, `?`, `**`, `[...]`.
Patterns are resolved relative to cwd unless absolute; to search beneath a sub-directory, include
that directory in the pattern (for example, `docs/**/*.md`). There is no separate `path`
argument. Bare `**` matches directories; use `**/*` to match files and directories recursively.
The search root is never a match and is always excluded from returned paths and all
counts, regardless of the pattern or option flags; only descendants are eligible. Hidden files
(dot-prefixed names) are **included by default**, matching `find . -type f` behaviour. Optional
`dot_ignore` (default `false`); set to `true` to exclude any path component that starts with `.`.
Optional `git_ignore` (default `true`) skips paths matched by `.gitignore` rules; it does not
exclude the `.git` directory or other dot-prefixed paths. Set `dot_ignore` to `true` to exclude
them. Set `git_ignore` to `false` to use plain glob matching without gitignore rules. Optional
`only_files` / `only_dirs` filters restrict results to files or directories only (mutually
exclusive; both `true` returns an error). A symlink counts as its **target's** type: a symlinked
file is counted and filtered as a file, and a symlinked directory as a directory — yet traversal
never follows symlinks, so a symlinked directory is listed but its target's children never appear
(except beneath an explicitly pattern-rooted symlink, whose spelling the caller supplied). A
dangling symlink (missing or unreadable target) is counted as a file in unfiltered results but
passes no type filter. Every result line whose match is a symlink is annotated `path -> target`
with its canonical target, or the raw `read_link` spelling when the link is dangling; non-symlink
lines stay bare. Optional `limit` caps the result count; omit it for
no result-count limit rather than using an arbitrary large value.
Result metadata contains flat `files`, `directories`, and `total` counts, where `total` is the
sum of the other two fields, plus a boolean `truncated`. `truncated` is `false` when all
matching paths are returned and `true` when `limit` omits additional paths; it does not report
an omission count. Optional `only_count` returns no paths and exposes the same counts; the result
text retains the matching total.
Returned paths obey the call's `limit`; source truncation is reported in metadata.
The common agent path separately bounds the model-only body without reducing
canonical paths or structured counts, using advisory `cl100k_base` estimates; the
token budget truncates whole result lines, so the tail of an annotated
`path -> target` line may be cut.
CLI/TUI summaries use a tool-provided display projection: `glob` omits zero-valued `files` and
`directories` and `truncated=false`. It omits `total` when either type count is zero, because
the total is then inferable, except that an empty result displays `total=0`; the complete
metadata remains available to the LLM/API.
Paths inside the workspace root (the launch directory when no workspace marker exists)
are auto-approved; paths outside require user
approval. A configured `cross_filesystem` rule is evaluated against the
pattern's root directory, not against each match.

### `bash`

Execute a shell command or multi-line script via `bash -c` from the
launch directory, which anchors tool execution even when the discovered
configuration workspace root is above it. Use relative paths directly; change
directories only when the command needs a different working directory. See
[sandbox roots and nested launches](configuration.md#sandbox-tool-approval-rules).
Requires explicit human approval before execution. An
optional `label` (3–8 word purpose of the command) describes what the
command will do. The tool description and schema encourage models to include a
meaningful label on every call to help users understand it when reviewing approval.
The collapsed bubble shows it below the command title in the same color as
expanded label content; the CLI status line shows it as a `label=…` prop,
including while the call is pending approval —
and the expanded bubble body leads with a `Label` section followed by a
`Command` section in every state (then an `Output` section with the
command output once completed — or `Partial output` when the output cap
truncated the capture). A successful result (`ok: true`) means the final shell
exit status was zero. A non-zero exit fails the call with the one-line header
`command exited with code N` and the captured output as an `Output` section
(`Partial output` when truncated); a timeout fails it with
`command timed out after Ns` and any output captured before the kill, under
the same section rules. A timeout does not report an exit code. The error header
remains visible when the bubble is collapsed, after the optional label; the output
appears only when expanded, in the neutral content color rather than the error
color. The model receives the header followed by `Output:` or
`Output (truncated):` and the output. Output truncation does not prevent exit
status reporting when the command completes. There is no structured `exit_code`
field. When those sections carry both arguments the expanded args line is hidden.

The tool description explains that appending `echo EXIT=$?` to inspect the
status is unnecessary and can mask a failure: the shell's final status becomes
the echo's status. By default a pipeline reports the last command's status, so
an earlier failure can be hidden; `set -o pipefail` makes an earlier failure
count. With `pipefail`, a consumer such as `head` can close the pipe early and
cause an upstream command to fail with `SIGPIPE`, even when the requested output
was obtained.
An absent or blank `label` is omitted everywhere, and approval behavior
does not depend on it. stdout and stderr are merged in true arrival order.
Output is capped at 1000 whole output lines or 65536 bytes, whichever is
hit first (`truncated` field present in result metadata when capped).
Excess lines are discarded; a line that alone exceeds the remaining byte budget
is kept as a UTF-8-safe prefix up to the byte cap so oversized first lines
still yield non-empty output.
Default timeout: 300 s, configurable via `[tools.bash].timeout_secs` or
`[agents.<type>.tools.bash].timeout_secs`; see
[Bash configuration](./configuration.md#bash-configuration). On timeout or cancellation the entire
process (including any child processes it spawned) is killed. See
[implementation notes](./implementation-notes.md#bash-tool-process-group-cleanup).
The tool description explicitly tells the model never to use it to sleep,
poll, or otherwise wait for a spawned subagent — the harness delivers each
subagent's completion automatically.

### `search`

Search file contents using a regular-expression `pattern` within a
directory tree (defaults to cwd when `path` is omitted). Respects `.gitignore`.
Binary files are skipped. Results formatted in grep style: `filepath:lineno: content` for matches
and `filepath-lineno- content` for context lines. One structured result section per
matching file. Optional `glob` (e.g. `**/*.rs`, `*.txt`) restricts which files are searched,
matched against each file's path relative to the search root. Optional
`case_sensitive` (default `false`) and `context_lines` (default `0`). Optional
`files_with_matches: true` returns only matched file paths (no line content), like
`grep -l`. Optional `only_matches: true` returns only the matched substrings — one
entry per occurrence, ignoring context lines, like `grep -o`. `files_with_matches` and
`only_matches` are mutually exclusive. Result paths mirror the form of the input: a
relative `path` argument produces relative result paths; an absolute argument produces
absolute result paths. Output is capped at 1000 whole output lines (`truncated` field
present in result metadata when capped). Existing line/byte caps bound source
output; context pressure separately reduces its model-only body without changing
canonical output or metadata, using advisory `cl100k_base` estimates.
Paths inside the workspace root (the launch directory when no workspace marker exists)
are auto-approved unless another rule requires approval, such as `dot_path`
for a dot-prefixed component anywhere in the resolved absolute path; paths outside require
user approval.

### `web_search`

Search the web for `terms` and return ranked results from the configured backend; see
[web-search configuration](./configuration.md#web-search-configuration). `text` lists numbered
titles and URLs, with structured snippets normalized and truncated to 300 characters. The `limit`
argument supports at most 20 results; when omitted, the configured result limit applies. Results
that are blocked or cannot be parsed produce an error rather than a silently empty response. See
[tool-approval rules](./configuration.md#sandbox-tool-approval-rules).

### `web_fetch`

Fetch a URL using HTTP `GET`; only absolute `http://` and `https://` URLs are
accepted. HTML is converted to readable Markdown; supported text content is
returned as text. Recognized PNG, JPEG, WebP, GIF, and PDF responses are returned
as Base64 attachments up to 8 MiB; larger media responses fail. Returned text is
capped at 64 KiB and marked as truncated when necessary. See
[web-fetch configuration](./configuration.md#web-fetch-configuration) and
[tool-approval rules](./configuration.md#sandbox-tool-approval-rules).

Redirects are followed by the backend under a non-interactive hop policy:
at most 10 hops, `http`/`https` only, and no loopback, private, link-local
or otherwise reserved destination address unless a `network_private_address`
rule permits it (checked on every hop, including
the first; the connection is pinned to the checked addresses). Approval and
host-scoped `network_request` `target` rules apply to the requested URL;
a hop to a different host is refused only by an explicit `deny` rule (see
`docs/configuration.md`). Requires user approval
before execution unless a `[tools.web_fetch]` `network_request` rule or
`--auto-approve-web-fetch` states a verdict.

### `clarify`

Ask the user a question in the TUI and wait for their answer.
Optional `context` adds supporting detail. Optional `choices` supplies up to
5 numbered answers; choices wrap to the banner width and clicking any visible
text row copies the complete choice into the input box. The banner scrolls when
its content exceeds the available height. Use the Answer button to submit; see
[keybindings](keybindings.md) for controls. The TUI renders the question in a
banner above the footer. This tool is not registered in headless CLI mode, so it
never appears in the headless `tools` array.

### `board_write`, `board_read` and `board_wait`

Agents of one run (root and subagents) share a board of Markdown notes keyed by name. It is
volatile working memory with at most 64 entries, 128 KiB of text in total and 8 KiB per entry;
keys match the documented key format. It is persisted as `board_write` /
`board_delete` events in the root transcript and restored on resume; entries still `in_progress`
are reopened after resume with a notice.

- `board_write` takes `key`, `text` and `mode` (`set` default, `append`, `set_if_absent`, `delete`).
  `append` joins the new text to non-empty existing text with a blank line (no extra newlines if
  the entry already ends with one), so Markdown paragraphs stay separate.
  `set_if_absent` is the atomic key claim: the loser is told the holder. Setting `status` to
  `in_progress` on an open entry claims it; any agent, the root agent included, can claim, and a
  held claim is refused naming the claimant. Refusals (invalid key, byte limit, entry cap, total
  cap, key already held) are tool errors.
- `board_read` takes `key`, `prefix` or `since_revision`; without them it returns every entry as
  `{revision, entries}`. Repeated unchanged reads are paced. Prefer key or prefix reads for large
  boards because results are subject to the model's available tool-result budget. In the
  TUI/CLI the three tools hide the JSON result: entry text (read, and the entries a wait woke
  with) shows as Markdown sections labelled with the key, and the result pairs show `revision`
  (plus `outcome` for a wait). The model still receives the JSON.
- All three are auto-approved and part of the default tool lists, subject to `allowed_tools`.
- `board_wait` blocks until the board changes instead of polling. It takes exactly one of `key`,
  `prefix` or `keys` (up to 64 keys), optional `until_final` (wake only when the entry is `done` or
  `failed`), optional `since_revision` and optional `timeout_seconds` (default
  `default_board_wait_seconds`, capped at `max_board_wait_seconds`, see
  [configuration](configuration.md)) and optional `until_run_ended` (a subagent `run_id`; the wait
  also ends when that run has ended for any reason, even before the call, so a subagent that
  finishes without writing the awaited key does not leave the waiter idle until the timeout).
  Without a cursor, `until_final` also returns entries that were already final; an ordinary wait
  starts at the current revision. To avoid a gap between a read and a wait, pass the read's
  `revision` as `since_revision`. Use each returned revision as the next cursor when following
  several subagents under a shared prefix or listed keys. Wake rules apply per listed key. A result
  can contain changed entries and deleted keys; handle both before advancing the cursor. The cursor
  tracks board revisions, not prior writer-end events. The result's `outcome` is `revision`,
  `deleted` (a waited key was deleted), `writer_ended`, `claimant_ended`, `watched_run_ended` (the
  `until_run_ended` run ended and no board change matched), `message_received`, `root_cancelled`
  (the board closes when the root agent is stopped or its loop ends; a new prompt reopens it) or
  `timeout`. A message for the waiting agent ends the wait without stopping other agents. Waits are
  not paced.
- After a compaction is applied, a non-empty board is announced once to the agent as a harness
  notice listing key, status and revision of each entry (no text); `board_read` fetches the
  entries, which compaction never changes.
- Changes by subagents and the harness show as collapsed `Board Update` tool bubbles in the TUI,
  expandable to the full markdown text (the root's own writes are already visible as their
  `board_write` tool bubble, whose expanded form shows `text` once, as markdown, and whose title
  carries the status like the Board Update title), as `[board]` lines in the CLI, in the run report
  and as a `## Board` section in the Markdown export; `/board` slash-command opens the popup, where
  mouse-dragging selects text and copies it to the clipboard on release.

### `spawn_subagent`

Delegate a self-contained `task` (plus a required `label`
summarising the delegated task for display, and optional `briefing` and
`agent_type`) to a subagent that runs concurrently with the parent. `label`
is shown as the tool-call bubble's primary title text — including while
collapsed. An explicitly chosen `agent_type` qualifies the title instead of
appearing as a bracketed prop — `Spawn Subagent (local-discovery) …` in the
root conversation, `Subagent (local-discovery) …` in the drill-in header —
while the default type is omitted entirely. Only available to agents allowed
to spawn subagents (no nesting —
delegation is one level deep). Requires user approval unless
`--auto-approve-spawn` is set. The call resolves immediately with an
admission event containing the `run_id`, `tool_call_id`, `label`, and
outstanding-run count; this is not the subagent's outcome. A terminal
completion event later carries the same correlation fields plus
`status`, `result`/`error`, `sources`, `outstanding_count`, and `all_done`.
Completion order is not a reliable ordering signal. The profile-level
`max_concurrent_subagents` setting defaults to `4`; a positive value caps
simultaneous subagent runs, while `0` or a negative value means unlimited. Spawns
beyond the cap wait in FIFO order. The cap applies across the delegation tree
(delegation is currently one level deep; subagents cannot spawn further
subagents). Provider request concurrency is a separate limit: each provider
connection allows at most `MAX_CONCURRENT_PROVIDER_REQUESTS` (4) concurrently
open requests, held for the whole streamed response, so root, subagents, title
generation and compaction share it regardless of `max_concurrent_subagents`;
excess agents wait for a free permit. Its description
lists every configured agent type and its optional
model-facing `description`, so the parent can choose a suitable type instead
of guessing names.
`--max-concurrent-subagents <N>` overrides the profile value for the current
run; `N <= 0` means unlimited.
The description tells the parent to continue only genuinely independent work;
when none remains, it must end its response immediately without waiting
narration, timing speculation, or continued thinking about pending results.
Ending the response neither cancels subagents nor completes the user's task:
the harness resumes the parent after all outstanding subagents finish.
See
[Subagent delegation](#subagent-delegation).

### `agent_finish`

Only available to subagents (a root agent never sees
it). Reports `status` (`"success"` or `"failure"`), an optional `result` /
`error`, and optional `sources`, then ends the subagent's turn. `status` is
requested as mandatory but tolerated as missing: if a model omits it, it is
inferred as `"failure"` when `error` is set and `"success"` otherwise,
rather than the call being auto-denied for a schema violation. The parent
receives this through the `spawn_subagent` lifecycle event — it never sees
the subagent's own conversation, only the `result`/`error` string, so a subagent
should make its `result` self-contained rather than referencing
"earlier"/"above" content the parent cannot see. The handoff should be
concise and non-redundant, proportional to the task. It must not include
meta-commentary or self-review narration about the subagent's process (e.g.
"Self-Correction/Review:") — only the finished deliverable belongs there.
In the TUI the bubble title shows only the `status`; `result` (Markdown),
`error` and `sources` render in the expanded body under `Error:`, `Sources:` and
`Result:` (result last, matching the subagent header bubble). If a subagent goes idle
without calling `agent_finish`, the parent instead receives a synthesized
result built from the subagent's last assistant message; if the subagent hits
its max-tool-iterations cap first, the parent receives a clear failure
instead, so it isn't mistaken for the subagent's own conclusion. A subagent is
told its tool-use iteration budget up front so it can pace itself. Provider
and stream failures are also reported as clear failures rather than being
synthesized as empty or unstructured results.

## Subagent delegation

One level of agent delegation lets a root agent hand off a self-contained
task to a subagent that runs **concurrently** with the parent — the
parent keeps processing its own messages and tools while the subagent works.

- Up to the profile's `max_concurrent_subagents` limit run at once (default
  `4`); `0` or a negative value removes the subagent-scheduler cap. Additional
  calls wait in FIFO order and start as running subagents finish. Running
  subagents additionally share the provider connection's concurrent-request
  cap (4), so excess agents wait for a free permit before they can stream.
  Callers still
  correlate results by `run_id`, `tool_call_id`, and `label`, not completion
  order.
- `--max-concurrent-subagents <N>` overrides the profile setting for one run;
  `N <= 0` means unlimited.
- Each subagent's outcome (success, failure, or cancellation) is reported back
  to the parent as a structured hidden harness event. Intermediate events are
  recorded without forcing an acknowledgement turn; once `all_done` is true,
  the parent receives one continuation so it can aggregate the results without
  waiting for a new user message.
- Stopping the parent (`ctrl-c`/`esc`) or clearing its context (`/clear`)
  cancels every running and queued subagent, settling each spawn call as cancelled.
- A subagent's own tool calls go through the same approval flow as the
  parent's — a subagent is never auto-denied just for being a subagent. Approval
  prompts and `clarify` questions share one queue and are presented one at a
  time in strict arrival order; a prompt on screen is never displaced by a later
  one, and a subagent waiting behind another prompt stays blocked while other
  subagents continue running.
- Use `--auto-approve-spawn` to skip the human-approval prompt for `spawn_subagent` and
  `get_subagent_status` calls;
  `allowed_tools` cannot grant it and the CLI has no prompt (mirrors `--auto-approve-edit` /
  `--auto-approve-write`).
- Inter-agent communication: see [below](#inter-agent-communication).
- Concurrent subagents share a filesystem. They may write the same file at the
  same time; the scheduler does not serialize or merge those writes.
- A subagent spawned after a root `/models` switch uses the root's active
  provider/model when it resolves the same named engine. An explicit engine
  override for that subagent uses its own named engine selection.
- Agent configuration selects a complete named engine; it cannot override
  individual engine properties. Define a specialized named engine when a
  subagent needs different model, temperature, context, reasoning, or connection
  settings.
- A change to a shared engine applies to the next LLM request, not to a
  request that is already streaming. A subagent can therefore use the new
  selection on a later request in the same run.

See [implementation notes](./implementation-notes.md#subagent-delegation-internals)
for the full mechanics.

### Inter-agent communication

Parents and their direct subagents can talk while the subagents run. Three tools
cover it; each message travels in-process and never cancels running work.

- `get_subagent_status` (parent): reports each direct subagent's `run_id`, label,
  state (`queued`, `running`, `waiting_for_reply`, `finished`, `failed`,
  `cancelled`), turn and tool-call counts, runtime in seconds and last activity.
  Pass `run_id` for one subagent. It is approved like `spawn_subagent`. A parent's first
  schema-valid, approved call runs immediately. Later approved calls of the parent share one
  poll pacer with `board_read`: the delay before the next call grows 5, 10, 20, 40, then 60
  seconds per call that returned nothing new, and restarts at 5 seconds after a call whose
  result differs from the previous one of its kind. A status snapshot is compared without
  elapsed runtime; a board read is compared by selector and board revision. Targeted and list
  calls share the pacer, including calls with a malformed or unknown ID and calls returning an
  empty list. `board_wait` is not paced. Denied and schema-invalid calls do not consume the
  interval. When necessary, a call waits asynchronously and reads fresh data after the
  delay; the wait is cancellable and subagent completion remains responsive. Stopping
  cancels a pending call without resetting the ladder; clearing the conversation resets it.
  Pacing reduces polling rather than eliminating it; completion
  notices still arrive automatically.
- `steer_subagent` (parent): sends `message` to the running direct subagent `run_id`. The
  subagent receives it at its next safe point, as a labelled notice after the
  current tool result. A target that has ended is reported with its terminal state.
  If the subagent is waiting for an answer, the message becomes that answer
  (`reply_delivered`). Needs approval: `--auto-approve-steer-subagent`; a headless run
  without the flag does not offer the tool.
- `message_parent` (subagent): sends `message` to the parent. One-way by default; with
  `wait_for_reply_seconds` the subagent waits (no model request, concurrency slot
  kept) for the parent's answer, capped by `max_subagent_reply_wait_seconds`, and
  gets `no_reply` on timeout. Needs approval: `--auto-approve-message-parent`.

Both sending tools can also be approved from the grant dialog. A grant is unconditional, like the
`spawn_subagent` grant: it covers every later call of that tool, temporarily or persistently.

A message to an idle parent wakes it with the labelled notice, which tells it that no
acknowledgement is needed and `steer_subagent` is only for answers or new direction; the wake-up
counts against `max_tool_iterations`, so two agents cannot message each other forever. If the parent
is busy the notice is queued. Messages longer than `max_agent_message_bytes` are rejected. The
sending tool shows the same layout in the tool border color (`Message to parent:` plus
`waiting up to Ns for a reply` when it waits, or `Message to subagent: <label> (<short run id>)`;
the full Markdown message below when expanded; a failure or the no-reply outcome remains visible
when collapsed, and a reply is not repeated because it arrives as the recipient notice); the
recipient shows the message as a bubble with the notice-colored left border: a bold title
(`Message from parent:` in the subagent's conversation,
`Message from subagent: <label> (<short run id>)` in the parent's) above the Markdown body. A
message that the recipient has not yet processed (it is busy with a model request or tools) first
shows as a dimmed `· queued` line and becomes the bubble when it is delivered to the model, so the
transcript order matches what the model saw. Click the title or left border to expand (`▼`) or
collapse (`▶`) either kind of message bubble. They start collapsed by default, including sent and
received bubbles on replay; set `[tui] auto_expand_inter_agent_messages` to `true` to start them
expanded. Sending bubbles also follow `auto_expand_tool` and `auto_expand_approval`. The tool
descriptions ask the model to write messages in Markdown. Messages persist as hidden transcript
messages that record the sender and raw text, and as tool results, so a resumed session shows the
same bubbles. `allowed_tools` can remove the three tools from an agent.

### Drill-in TUI conversation view

The TUI presents a spawned subagent's own conversation as a first-class,
full-screen view — not just a summary bubble — while the parent keeps
streaming/running tools in the background:

- Double-clicking a `spawn_subagent` tool bubble's title switches to that
  specific subagent's transcript. `ctrl-p` or the `← Back` button above the header
  navigates back to the root conversation.
- Spawning a subagent never switches your view automatically — you stay on
  whatever you were looking at. The view only auto-switches when a tool
  approval or clarify question actually pauses for input, and it always
  switches to wherever that pause lives — the root conversation, the
  pausing subagent's own transcript, or a *different* subagent's transcript
  than the one you're currently drilled into — so an approval is never
  stranded behind an unrelated conversation; it auto-returns afterward only
  if the switch itself was automatic (a manual drill-in is never yanked
  away).
- Overlapping root and subagent tool approvals remain actionable: approving
  or denying one restores the controls and conversation view for another
  outstanding approval. The original input draft stays parked until all
  outstanding approvals are resolved.
- While viewing a subagent's transcript, a header above it shows the original
  `spawn_subagent` bubble (task/label/agent type) so context isn't lost.
  Completed subagent bubbles highlight `status=failure` in red in both the root
  conversation and this drill-in header.
  Typing while merely *watching* a running subagent is a no-op rather than
  silently steering the wrong agent (root vs. subagent) — the footer omits
  `enter send` in that state to make this clear.
- Both the header-to-chat divider and the chat-to-input divider, plus the
  conversation scrollbar (track/thumb/arrows), are tinted to match the
  `spawn_subagent` bubble's own border color while drilled in, instead of
  the root conversation's neutral divider/scrollbar color.
- The header bubble (collapsed or expanded, including its scrollbar column)
  and the divider below it sit on a dim rose background tint
  (`SUBAGENT_VIEW_HEADER_BG_COLOR`), so the header reads as distinct from the
  scrollable transcript.
- A subagent's transcript remains browsable after it finishes — nothing is
  discarded when a subagent completes.
- The footer/header spinner keeps animating for as long as the subagent's
  tool call is running, including while the subagent itself is paused
  waiting for its own tool approval.
- Several subagent transcripts can stream independently. Each text and thinking
  fragment is assigned to its originating subagent run.
- If a tool approval is pending for a subagent while you've navigated back to
  the root view, the approval prompt is prefixed `"Subagent tool '<name>'
  requests your approval:"` so it's clear the approval belongs to a
  backgrounded subagent, not the root agent.

See [implementation notes](./implementation-notes.md#drill-in-tui-conversation-view-internals)
for the full mechanics.

## TUI Architecture

- **Layout:** a scrollable chat-history area, a variable-height input box
  (capped at 1/3 of the terminal height), a `─` separator line, and a dynamic
  footer whose layout adapts to the available width. Key names in the key-hints row are
  bold, action text is normal, and multiple hints use a ` · ` separator. The
  mode/hint row also shows the
  active `named-engine → selected model-id` engine label for the transcript on
  screen, including an explicit reasoning effort in parentheses when it fits
  and the selected subagent while drilled in. When the full provider/model
  label does not fit, the provider is omitted; the model is elided from its
  beginning only if it does not fit by itself. In the main conversation
  it also shows separate counts for running and queued subagents in a compact
  `Subagents: <running> running,
  <queued> queued` label; finished subagents are excluded, zero-valued
  categories are omitted, and the counts are hidden while viewing a subagent
  transcript. No sidebar.
- **Compaction marker:** when a conversation compacts, the transcript keeps
  every message and a non-message divider (`── compaction · N messages
  summarized ──`) marks where the verbatim tail begins. It is inserted from
  the persisted snapshot on replay — so it survives resume in the same
  position — and added live when a summary is applied mid-session. It is a
  view-only entry: it is never sent to the model and never seeds input
  history. Live markers belong only to the compacted root or subagent
  transcript, regardless of which conversation is currently displayed;
  subagent compaction never adds a marker to the root transcript.
  After resume, a subagent's persisted marker is restored with its transcript
  on first drill-in and cached for subsequent drill-ins.
  See the [resume contract](persistence.md#resume-contract) for how
  the model view and the transcript stay separate.
- **Context-usage readout:** the key-hints row (or tool-approval button row)
  right-aligns the latest available local estimate against the active context window —
  e.g. `64.2K (45%)`. It updates as each request starts, before the provider
  responds, and retains that serialized-request estimate unless a startup,
  model-selection, or compaction update replaces it. Before any turn, a fresh
  or resumed session shows a baseline
  model-view estimate (system prompt, restored messages, and tool schemas),
  so the readout is populated immediately. A `/models` switch re-reports the
  same model-view estimate against the new active window, so the percentage
  follows the window change. When compaction applies a summary or drops context,
  the readout switches to the refreshed model-view estimate, including active
  tool definitions. `/clear` (alias `/reset`) removes the previous session's
  readout; it stays hidden until the new session reports an estimate, without
  an immediate startup baseline. While drilled into a subagent
  transcript, it shows that subagent's latest estimate and context
  window; subagent updates remain isolated from the root and other subagent
  readouts. A finished subagent's last readout remains
  available while its transcript is browsed. The estimate is not billed usage
  and can differ from the compaction budget's model-view estimate; the
  percentage is its fill of the window rounded to a whole percent and clamped
  at `100%`. It follows the dynamic footer layout and is dropped when there is no
  room. Headless output has no footer and ignores the update.
- **Input always active:** the input box is never disabled. `enter` sends
  unconditionally — while the model is streaming, the message is queued as a
  pending steer (shown dimmed, then committed once the model has seen it),
  and `ctrl-c`/`esc` interrupt the current round. Interrupting marks any
  staged steers as cancelled (not sent), retaining the text in input history
  so it can be recovered with `↑`.
- **Tool approval sub-mode:** when a tool awaits approval a two-row prompt
  (title and `[ ✓ Approve ]  [ ✗ Deny ]`, mouse-clickable) appears above the
  input field, so the denial reason is typed directly below the buttons. The
  regular footer stays below the input with approval-specific key hints. A
  bare `enter` or `esc`
  never resolves an approval: `tab`/`shift-tab` focus a button (idle
  buttons are outlined in their colour; only the focused or hovered one is
  drawn filled, so a freshly shown prompt has no apparent selection; focus
  always wins over hover: moving the mouse never drops keyboard focus, and
  `tab` clears the mouse hover highlight) and
  `enter` activates only the focused one. Approve
  leaves the input text alone (it is dimmed while Approve is focused, as a
  hint it is not used); Deny sends the input text as the reason and clears
  the field. `ctrl-c` denies immediately without a reason; it uses no
  double-press confirmation and does not interrupt the whole conversation.
  The input field keeps the user's draft throughout; only a parked slash
  overlay is restored after all outstanding approvals resolve.
- **Prompts wait while you type:** an approval or clarify prompt that arrives
  while you are typing is queued instead of shown, so a keystroke cannot answer
  it. It appears after 1.5 s without keystrokes, or at the latest 10 s after
  the typing burst began. The footer shows `⏳ N prompt(s) waiting (finish
  typing)` meanwhile. Clarify prompts use `[ ✓ Answer ]  [ ✗ Cancel ]` buttons with
  the same focus rules. When you view another conversation than the prompt's
  owner, a `[ ⇢ Go to agent ]` button (click, or `tab` then `enter`) switches
  to it; the prompt stays pending.
- **Double-press `ctrl-c`/`esc` to quit/cancel:** while pending or streaming,
  with normal root input focused and empty, the first press shows a per-key
  hint (`esc`: cancel only; `ctrl-c`: cancel & quit) and a second press within
  2 seconds confirms that key's action. A non-empty busy draft is cleared
  instead. Approval, clarify, and overlay controls take precedence; see
  [keybindings](keybindings.md). While idle, `ctrl-c` double-press quits and
  `esc` immediately clears the input. After an interrupt, the TUI waits for the
  agent's terminal idle update before applying the selected quit-or-stay-open
  behavior. An external
  SIGINT or SIGTERM skips the double-press: an idle TUI quits at once, and a
  running turn is stopped before the TUI quits with exit code `130`.
- **Agents popup (`ctrl-x a` or `/agents`):** a modal tree of the root conversation and the
  session's subagent runs, one level deep (`├─`/`└─`). Order: root, running (oldest first), queued,
  finished (newest first; replayed runs last). Each agent is one line: the focus marker `▸` on the
  selected row, the marker `●` on the viewed conversation, the elided label, then the status glyph,
  the tool-call count and the elapsed time flush right, three spaces apart.
  - **Label:** the root row shows the session title once generated, else
    `Root (main conversation)`. A subagent row shows its label followed by
    the short run id, e.g. `Count docs (1234abcd)`.
  - **Prompts:** a tool approval or clarify question that arrives while the popup is open closes
    it; once the last outstanding prompt is resolved, denied or cancelled, the popup returns with
    the same row selected and scroll position (the root row if that agent is gone). It stays
    closed if you closed it yourself, if another popup is open by then, or after an abort.
  - **Status:** a single glyph that leaves the width to the label: the animated spinner
    (running), `≡` (queued, as in the tool bubble title), `✓` (success), `✗` (error), `⊘`
    (cancelled), or a highlighted `?` (waiting for user input; replaces the spinner while a tool
    approval or clarify answer is pending). Replayed runs show their stored status; the root row
    has none.
  - **Tool-call count:** how many tool bubbles the row's transcript has
    triggered (e.g. `12 tools`), in any state — a call counts the moment it is
    pending, not only once it has finished. The root row counts the root
    transcript (its own `spawn_subagent` calls included), each subagent row its
    own transcript; queued rows show `0 tools`. On a resumed session the
    counts are recovered from the persisted transcripts without lazily loading
    each one; rows without a recorded count show `0 tools`.
  - **Elapsed time:** live while running, frozen when finished, recovered from
    the stored run on replay, `–` when unknown.
  - **Actions:** `enter` or a double-click switches to the row's conversation
    (replayed transcripts load on demand); queued rows are not selectable.
  - **Side effects:** none on the draft or a pending approval/clarify, whose
    prompt stays drawn beneath the popup. The footer shows `ctrl-x a agents`
    (before `F1`) once the session has a subagent run.
- **Help popup (`F1`):** toggles a centered popup with the full keybinding
  table, the selected profile and its config path, the resolved Ylva
  home, the discovered workspace root, and build-info values. An unavailable
  path is shown explicitly. Paths beneath the operating-system home directory
  use `~` notation when applicable; other paths remain absolute. Mouse-dragging
  across visible popup text copies the selection to the clipboard, including
  text reached after scrolling. The footer switches to popup controls while
  the popup is open.
- **Smart auto-scroll:** the chat follows the newest output by default; the
  mouse wheel and `PageUp`/`PageDown`/`End` scroll the history directly (no
  focus needed). Scrolling up disables auto-scroll; scrolling back down to
  the bottom (or pressing `End`) re-enables it. A completed response respects
  whatever scroll-lock state the user left it in, rather than jumping back to
  the bottom.
- **Wordmark:** while the conversation is empty, a centered ASCII-art "Ylva"
  wordmark is displayed with the version and git commit on one line and the
  selected profile on the next line. Mouse-dragging across those lines
  copies the selected text to the clipboard. Once the first message is sent,
  the wordmark disappears.
- **Input history:** `↑` on the first rendered line loads the previous sent
  message (draft is saved); `↓` restores it; any edit while browsing copies
  the entry to a fresh draft. The trigger follows the *rendered* cursor
  position, so `↑`/`↓` first move within a word-wrapped draft that spans
  several screen lines and only recall history from the visually first/last
  line. A recalled message lands with the cursor on its visually first
  rendered row after `↑` and its visually last rendered row after `↓`: the
  same key pressed again continues browsing in the same direction with a
  single press, while the opposite key first moves inside the recalled
  message and only recalls in the other direction once the cursor has
  actually reached its visually last/first rendered row. History includes
  explicit user messages from prior root sessions in the same project,
  ordered oldest to newest, up to the configured `input_history_limit`
  (default `50`); subagent prompts are excluded, and duplicate prompts are
  collapsed by exact text with the newest occurrence retained. Recalled
  messages are loaded verbatim, never collapsed into a placeholder.
- **Line navigation:** `Fn+Left`/`Fn+Right` move the input cursor to the
  start/end of the current line, wrapping to the previous/next line.
- **Starts empty:** the TUI launches with an empty input box and no auto-sent
  turn. An explicit `--prompt` or piped stdin still auto-sends on startup.
- **Sending state:** after `enter` (or an auto-sent initial prompt) the footer
  shows `"Sending…"` until the first stream event arrives.
- **Footer distinguishes thinking / responding / tool execution:** while
  streaming, the footer shows `"Thinking…"` when the model is emitting
  extended-thinking/reasoning tokens with no assistant text yet,
  `"Streaming…"` once assistant text is flowing, and `"Running tool…"` once a
  tool is actually executing. It keeps showing `"Running tool…"` while a
  spawned subagent is still working, even once the parent's own turn has
  settled, and shows a subagent-specific status while drilled into a running
  subagent's transcript (e.g. `"Subagent thinking…"`, `"Subagent
  streaming…"`, or `"Subagent done, parent working…"`) so it's never
  ambiguous which agent — parent or subagent — is doing what.
- **Queued subagent bubbles** show a static `≡` glyph instead of the animated
  spinner while waiting for an available scheduler slot under the profile's
  [`max_concurrent_subagents` setting](configuration.md#top-level-profile-fields). The
  internal `run_id` used to correlate subagent lifecycle events is omitted from
  the bubble title in both the root and subagent conversation views, and live
  `running`/`queued` state is communicated by the indicator and footer rather
  than a `status=...` title property.
- **Input as a message:** the input box renders like a sent user message — a
  colored left border, no full frame and no `"Input"` title. Long text
  word-wraps inside the box, and the box grows with its content up to the
  1/3 height cap.
- **Mouse editing:** a left-click in the input box places the cursor at the
  clicked character; a left-drag selects text. The same drag gesture selects
  visible text in the chat bubbles, subagent-view header bubble, and
  slash-command overlay (including the `/models` footer), copying it to the
  clipboard on release.
  `read`/`glob` tool status lines and approval buttons remain mouse-clickable.
- **shift-enter / alt-enter:** insert a newline through the terminal's
  modified-key encoding. Kitty keyboard protocol terminals (iTerm2, kitty,
  WezTerm) report the modifier directly; terminals that encode shift-enter as
  a line feed (such as Zed's terminal) are normalized to the same action.
- **Message dedenting:** submitted messages are automatically dedented —
  common leading whitespace is stripped and leading/trailing blank-only lines
  are removed. This makes pasting indented code snippets or quoted text send
  cleanly.
- **Multiline paste:** the TUI supports pasting multiline text via the
  terminal's bracketed-paste protocol. Pasted text is dedented before
  insertion. A paste longer than 1,000 characters is shown as a one-line
  placeholder such as `[Pasted text #1: 3,200 lines, 120,000 chars]`; on send
  every placeholder still present verbatim is replaced by the pasted text. A
  placeholder the user edited is sent as plain text. Large pastes insert
  instantly and never block the TUI. A paste larger than 1 MiB is rejected with
  a toast and leaves the input unchanged.
- **Terminal restore:** the terminal (alternate screen, mouse capture,
  bracketed paste, raw mode) is restored on every exit path, including a panic
  in any thread or task and SIGHUP (exit `129`).
- **Tool bubble titles:** a bubble's title line is the tool's own display
  label (`Tool::title()`) rather than a re-derivation from its name, so
  `web_search` and `web_fetch` name the backend the profile selects — e.g.
  `Web Search (Brave)` — exactly as the CLI status line prints it. A tool
  the registry does not know falls back to its title-cased name. A subtype
  the model picks per call (`Tool::subtype_argument()`, e.g.
  `spawn_subagent`'s `agent_type`) is folded into that label as
  `({value})` — `Spawn Subagent (local-discovery)` — and dropped from the
  bracketed props, so the variant is rendered once.
- **Tool bubble collapse/expand:** clicking a tool bubble's title line or its
  left-border bar toggles whether the bubble's arguments and result are shown
  (expanded, `▼`) or hidden (collapsed, `▶`). A collapsed bubble shows the tool
  title, its main argument and optional label, with the running or final duration
  right-aligned (the left part is truncated with `…` before the duration is).
  Bash labels appear on a second row and wrap at word boundaries; error details
  follow the label. Remaining arguments render only when expanded. This
  also applies to the subagent drill-in header bubble. The profile's
  `[tui] auto_expand_tool` makes listed tools' bubbles arrive expanded and
  `[tui] auto_expand_approval` expands the bubble awaiting approval until the
  approval resolves (see [TUI configuration](./configuration.md#tui-configuration)).
  An expanded bubble is
  laid out as title, the main argument, an underlined `Arguments:` section
  listing the remaining arguments one `key=value` per line (e.g. `read`'s
  `mode=lines`, `offset=926`), an underlined `Result:` section listing the
  call's `key=value` summary pairs (e.g. `status=failure`), the sections
  describing the call (`Label:`, `Command:`, `Task:`, …) and, last, the tool
  output under `Output:` (`Partial output:` when truncated). Tools label their
  output section `Output`/`Partial output` (older sessions saved with
  `Result`/`Partial result` were migrated).
- **Home-relative tool paths:** TUI path labels use `~` for the home directory,
  without changing execution or saved data.
- **Expansion feedback:** expanding a tool or thinking bubble first shows
  `Expanding…` on its collapsed title, before rendering the body. This also
  applies to subagent transcripts and their header bubble. The static indicator
  disappears when the expanded content is displayed; cold layout still runs
  synchronously, so the indicator does not animate during that work.
- **Tool duration:** when a tool finishes, its execution time is shown in the
  bubble title. Running `spawn_subagent` bubbles also show a live elapsed timer
  in the root conversation and drill-in header, starting when the subagent
  actually begins execution (not while queued). Running `bash` bubbles show
  the same live timer, starting when the call begins running. Running timers
  display whole seconds, truncated rather than rounded, so subsecond redraws
  do not change the readout. Durations from one minute on read `1m30s`
  (`1h02m` from one hour), as in the Agents popup. Spinner and streamed-output updates keep their
  existing cadence. The timer continues while the subagent waits for approval
  and is replaced by the final duration with millisecond precision on completion
  (`1m30s` from one minute on). Finished tool bubbles and Agents popup rows
  omit unavailable durations, including never-started runs, but show measured
  zero. Old lifecycle records can use a timestamp-derived display-only fallback;
  it is never reported to the model as a measurement.
- **Toast notifications:** transient messages appear in the bottom-right
  corner (e.g., `"✓ Copied to clipboard"`) and auto-dismiss after ~1.5 seconds.
- **Scrollbar:** the chat scrollbar's thumb reaches the very bottom of the
  track at the end of the list (and the top at the start). Left-clicking its
  top/bottom arrow jumps to the start/end; clicking the track jumps to the
  corresponding position in the root or subagent conversation. Jumping to the
  end re-enables auto-scroll; other positions disable it.
- **Large expanded results:** root/subagent transcripts and the subagent header
  reuse unchanged entry layouts and paint only visible rows. Scrolling and
  selection do not repeatedly parse completed results; spinners and elapsed
  titles stay live. Full content, exact Markdown, selection/copy, collapse
  controls, and scroll heights are preserved, including documents exceeding
  the terminal library's narrow scroll-offset range. Cold expansion, changed
  stream content, resize, and view switches still require synchronous layout.
  Optional collapsed layouts share a code-owned memory allowance; active
  layouts are not evicted to satisfy it. No new configuration or keybinding
  is required.
  Selection/copy uses terminal columns and keeps wide Unicode and combining
  graphemes intact.
- **Markdown rendering:** assistant messages, user messages, the clarify
  banner's question/context text, and a user's clarify answer render Markdown
  instead of plain wrapped text. Supported: **bold**/*italic*, `inline code`
  (distinct color), fenced code blocks (dim, no word reflow, syntax-highlighted
  when a language tag is given), bullet/numbered lists (nested lists are
  indented under their parent item), headings, blockquotes,
  horizontal rules, and tables. Tables fit the bubble width,
  including by character-wrapping unbroken cell content when necessary.
  Code block tabs expand to four-column stops for display and selection
  without changing the message text.
  Styled Markdown rows use terminal display widths, including for wide
  Unicode glyphs, so content stays inside the bubble. Plain text with no
  Markdown syntax wraps as plain text. Unsupported syntax (links, images,
  HTML) degrades to plain text rather than crashing or dropping content.
  Markdown and syntax highlighting are applied live while a response streams.
- **Selectable colour theme:** the `theme` key of the selected profile (see
  [configuration](./configuration.md#profile-file)) picks `dark` (default,
  for dark terminal backgrounds) or `light` (for light ones). It switches the
  syntax-highlighting palette and the UI palette.
- **Thinking bubble:** extended-thinking/reasoning output gets its own
  bubble: dim-blue border, Markdown rendering, shown before the assistant's
  reply. Starts expanded; title shows a live elapsed timer while streaming,
  truncated to whole seconds, then the total duration with millisecond
  precision once done. Click the title or left border to
  expand/collapse, same as tool bubbles. Depends on the model having
  extended-thinking/reasoning enabled, not on the provider. Interleaved
  thinking, replies, and tool calls each flush into their own bubble in
  order.

## Engine & Profile Configuration

### Named engine configuration

Backends are described by named engine entries, each specifying the provider,
model, sampling parameters, and connection details. Multiple engines can be defined
and referenced by name, for example a fast local Ollama engine for chat and
a more capable OpenRouter model for heavier tasks.

See [engine configuration](configuration.md#engine-configuration) for fields
and [profile file resolution](configuration.md#profile-file) for discovery,
precedence, and provider discovery. A conversation never starts without a
configured provider: Ylva exits with setup guidance instead of using a mock.

### Profile selection and resolution

A profile groups engine settings with optional per-agent overrides. Agent types
customize personas, tools, and delegation; their descriptions are advertised in
the `spawn_subagent` tool definition. The `default` agent type is always available.

See [profile file resolution](configuration.md#profile-file) for profile
selection and fallback rules,
[agent-type files](configuration.md#agent-type-files) for supported formats and
source precedence, and
[per-agent configuration](configuration.md#per-agent-configuration) for field
overrides, including the built-in default agent's spawning permission.

### Profile management and shims

`ylva profile` lists, creates, edits, and deletes home or workspace profiles.
Profile shims provide launcher scripts for named profiles.

See [profile commands](cli-options.md#profile-commands) for command behavior,
the [shim reference](cli-options.md#shims) for naming and restrictions, and
[managing profiles and shims](configuration.md#managing-profiles-and-shims)
for scope, environment, and `PATH` setup.

### Workspace configuration trust

Workspace profile configuration (`config.toml`, `.env`, `grants.toml`, `.ylva/agents/**`) blocks
startup until approved with `ylva trust`; effective content changes or a bumped grant-semantics
revision require reapproval. Trust validates grants before recording approval. See
[workspace trust](configuration.md#workspace-trust) and the
[trust command](cli-options.md#trust-command).

### Tool-approval grants

The grant dialog follows the [styleguide](./styleguide.md).

When a tool call needs approval, the TUI footer offers a *Grant…* button next to *Approve* and
*Deny*. It is always shown; on a terminal too narrow for the decorated labels the three buttons use
compact labels. *Grant…* opens a second page with one row per proposed grant. Each row shows a value
selector like the model parameters (`◂ temporary ▸`; `←`/`→` cycle `one-time`, `temporary`,
`persistent`; default `temporary`), the tool and an editable rule (`enter` or a double-click edits
it), separated by blank lines: the exact resolved path (`read`, `write`, `edit`, `search`, `glob`),
the skill name and source (`load_skill`), the canonical origin (`web_fetch`), the tool itself
(`web_search`, `spawn_subagent`), or one rule per simple command of a `bash` call. A `web_fetch`
origin omits default ports and retains non-default ports; explicit defaults remain accepted and
match their omitted equivalents (see [grant rules](./configuration.md#tool-approval-grants)). For
`bash`, commands already allowed by policy or an existing grant get no row and are counted as "N
more commands are already allowed"; parts that can only be approved once (subshells, heredocs,
`python -c`, destructive wildcards, …) get no row and are explained by the footnote "Other parts of
this call can only be approved once.". Below the rows, notes name the consequences of the selected
rows (file-modifying tools, trailing `*`, wider rules, Bash launch-directory and environment
semantics — with a concrete `./tools/run.sh`/`tools/run.sh`/absolute-path example — the `.ylva`
directory a save would create, the need for `ylva trust`). An absolute Bash program under the
launch directory is proposed as `./<relative-path>`; the dialog
reserves the room of the persistent notes so changing a selection never resizes it. The page scrolls
(mouse wheel, `pgup`/`pgdn`/`home`/`end`) when it does not fit, with a scrollbar and pinned buttons.
On a terminal under 7 rows the dialog is not drawn and the footer shows a bold red hint (`esc` still
goes back).

Editing a rule validates it live with the same parsers the agent uses: it must be a valid rule and
match a part of the pending call that policy does not already approve (a `bash` rule keeps the
program of the command and `make test` cannot become `make test *`, widen it as `make *`). An
invalid row shows its error and keeps *Grant* disabled while it is selected; *Esc* restores the
previous rule. *Grant* needs at least one row that is not `one-time`. It approves the pending call
and creates the selected grants (persistent ones are saved first, so a failed save adds nothing
temporary). A notice shows what was granted. A call without any grantable part shows the reason on
the second page and can only be approved once. Rows left `one-time` and ungrantable parts of the
call are not covered; the call itself still runs once as approved.

When *Grant* is disabled the reason is always visible (including while the body is scrolled) in
the pinned notes area or on the row itself: the call's refusal, an open rule edit, a pending
answer, an all-`one-time` selection, or the selected row's validation error. For a hidden target
this identifies a valid glob that does not cover the call's hidden file.

If creating the grants fails (a rejected rule, a save refused, `grants.toml` changed behind Ylva's
back), the dialog stays open and shows the reason — this is the only place it is reported, no
transcript notice is added. When the save was refused because `grants.toml` changed on disk, a
*Reload* button appears beside *Grant* and takes the focus: `enter` on it accepts the file as it
is now (the reviewed content is kept and the grants found in it stay inactive in this run), with a
`✓` toast as confirmation; nothing is saved and the approval stays pending, so *Grant* then saves
with the reloaded base. The used *Reload* button turns muted — a later refusal re-offers it.
*Grant* retries without reloading (after changing the rows if wanted), and
*Back* returns to the prompt to approve once. The approval stays pending throughout.

- *Temporary* grants are in memory: in memory, shared by the root conversation
  and its subagents until `/clear` or a session switch.
- *Persistent* grants are appended to `<workspace-root>/.ylva/profiles/<profile>/grants.toml`,
  or — when an entry already holds the same rule — added to that entry, whose `tool` then
  becomes a list. They are loaded at the next start (disable with
  `--no-workspace-grants`). Saving
  changes a trusted file, so run `ylva trust` before the next start. The notice says
  whether a new entry was written or the tool was added to the existing entry.
- Grants only satisfy ordinary approval requests. Denials, schema errors and
  `clarify` are never covered. Headless mode runs covered calls and still denies
  the rest.
- A grant added while an approval is pending releases every pending call it
  covers, also in other conversations.

See [grant configuration](configuration.md#tool-approval-grants) for the file format and
matching rules.

When the proposed rule still covers nothing even though the tree looks
right, the resolved target is often a hidden file. Path
wildcards do not match dot-prefixed components unless the pattern spells
them, so `/Users/johndoe/.cargo/registry/src/**` covers ordinary descendants
but never that a dotted basename; `/Users/johndoe/.cargo/registry/src/**/.*`
spells it without broadly matching other hidden files.

When *Grant* stays disabled after such a rule, the dialog names what blocks it (refusal, open edit,
pending answer, all-`one-time` selection, or the selected row's validation error); for a hidden
target this identifies a valid glob that does not cover the call's hidden file. The reason stays
pinned in the notes area above the buttons so it remains visible while the body is scrolled.

### Editing a proposed rule

`enter` (or a double-click on the rule) starts editing; while editing a muted
note stays pinned in the notes area above the buttons so the keys remain visible
with the body scrolled: `enter` keeps the edited rule and `esc` restores the
previous one. *Grant* stays disabled while the edit is open and names this as
the reason next to the button; a kept edit ends the edit so *Grant* can be
used again. During the edit *Back* is shown muted and, like keyboard `esc`,
its click ends the edit restoring the rule without leaving the dialog (only a
second click after the edit ends goes back), and *Reload* is inert. A kept
rule revalidates live: a valid glob that misses the pending call (typically a hidden basename the
rule does not spell) reports that the rule does not cover the call's hidden
file rather than implying the glob is malformed.

### Layered global persona and initialization

Root and subagent contexts share a global SOUL enriched by trusted `AGENTS.md`
and `CLAUDE.md` instructions. Each agent type can add a persona that extends
this baseline. Instruction content steers the model without overriding
code-enforced tool policy or sandbox constraints.

See [global persona](configuration.md#global-persona-soulmd) for SOUL resolution
and system-prompt composition, and
[trusted instruction files](configuration.md#trusted-instruction-files) for exact
discovery, precedence, framing, source-path handling, limits, and failure rules.

`ylva init` scaffolds home or workspace configuration, and
`ylva profile create <name>` scaffolds a named profile. See
[configuration](configuration.md#profile-file) for generated files and reseeding
behavior.

## Slash commands

Typing `/` as the **first character** of the draft-message input opens a
command overlay above the conversation; it narrows as the command is typed.
Canonical command names appear first, followed by aliases as separate selectable
entries. `/reset` appears alongside `/clear` and invokes the same action;
typing `/re` suggests `/reset`, and `tab` preserves that spelling.
`↑`/`↓` highlight a command, `tab` completes the highlighted command, and
`enter` activates it even when only a partial command has been typed.
The command set is a fixed allowlist — a leading `/` that matches nothing in
it (e.g. `/foo`) remains ordinary chat text when no suggestion is selected
and is sent to the model unchanged, as is any `/` that is not the first
character of the input.

The `/models` picker displays provider-reported context lengths as `context: <count>` labels using
compact decimal formatting: `K` is 1,000 and `M` is 1,000,000, rounded to one decimal without a
trailing `.0` (`128000` appears as `context: 128K`; `131072` as `context: 131.1K`; `1000000` as
`context: 1M`). These are provider-reported context lengths, not byte sizes.
Rows of models that advertise a non-text input modality append a bracketed marker with one
upper-case letter per modality — `[I]` for image, `[F]` for file, `[IF]` for both; known text-only
models and models whose modalities the provider did not advertise get no marker. Submitting
`/models` (with or without an initial argument, e.g. `/models deepseek`) fetches the full catalog
once and does *not* clear the input — the draft stays as `/models <filter>` so the picker can be
narrowed by continuing to type. Every keystroke re-derives the filter from the draft and re-applies
it to the already-fetched engine names and `provider_connection/model` identities without another
provider round-trip. A multi-word filter (e.g. `/models deepseek v3`) matches when every word
appears somewhere in the engine name, provider connection, or model ID, case-insensitively and in
any order — not the joined phrase as one substring. Engine names match only their named-engine
shortcuts, not raw catalog rows for the same model. Display metadata such as reasoning effort and
context length is not searched. A filter that matches nothing keeps the panel open with a "Nothing
matched your model filter." message rather than vanishing, so the user can keep editing it. The info
area below the list shows the highlighted choice in full (engine, provider connection, model and all
its parameters), so it stays identifiable even when the list row is cut off on a narrow terminal. It
also previews the compaction engine used by the highlighted choice. The picker uses the full space
above the input; longer lists scroll. The picker chooses its row layout from the visible models.
While every visible single-line label fits the panel, each model takes one row. As soon as one does
not fit, every visible model takes two rows: an identity row (`engine → provider/model`, elided to
fit) and an indented details row carrying the context, reasoning and modality markers. Clicking
either row highlights that model. The model currently serving the conversation is shown by its
identity text in bold green instead of a text suffix. `enter` on a highlighted model opens its
parameter popup instead of switching. The popup lists one row per parameter, each a label followed
by its value: the effective context length and, when selectable efforts or EdenAI unverified
overrides are available, the reasoning effort. `↑`/`↓` move between the rows; `←`/`→` adjust the
highlighted value. The context length and the output limit move along one base-10 token ladder: 1K,
2K, 4K, 8K, 16K, 32K, then 32K steps up to 256K (64K, 96K, 128K, …) and 64K steps above that. An
off-ladder value first lands on the next ladder value in that direction. Neither exceeds the
catalog's limit when one is reported (that limit becomes the last step); without a catalog limit the
output limit stops at 256K. Moving the output limit smaller from 1K returns to unlimited. A `◂`
before a value means it can move smaller and a `▸` after it means it can move greater; a missing
arrow marks a bound (for example the 1K floor or the advertised window). With the mouse, a click
selects a row, a click on `◂`/`▸` steps the value, and the buttons can be clicked; the item under
the pointer is highlighted. Reasoning effort moves through the advertised efforts in order, or
separately labelled EdenAI gateway overrides, with a provider-default slot and without wrapping.
When the advertised default is `medium`, that effort cannot be chosen on its own; its slot selects
the provider default. Its edit is session-only and is not written to the profile. When a named
engine keeps a profile effort but the provider catalog does not list its model, the popup offers
only the provider default. In the popup, `enter` on the focused `[ ✓ Apply ]` button confirms the
model and parameters and switches; `esc` returns to the model list and discards the parameter edits.
`esc` in the list cancels and clears the input.

| Command | Effect | Result bubble |
| --- | --- | --- |
| `/models [filter]` | Queries every configured provider connection once, lists named-engine shortcuts before raw `provider_connection/model` catalog entries, and previews compaction effects. A shortcut activates that exact engine's existing Engine runtime settings; a raw catalog row retains provider-based routing. `filter` narrows choices live without re-querying. `↑`/`↓`, the mouse wheel, and left-click select (left-click only highlights; a double-click acts like `enter`); page keys move by a page; `enter` opens the parameter popup (context length and reasoning effort) for the highlighted model; `esc` cancels. | Persisted — the provider connection/model is recorded; engine identity and reasoning effort remain live-only |
| `/clear` (alias `/reset`) | Drops the conversation and continues in a brand-new session file; earlier prompts stay recallable with `↑`. | Transient |
| `/session` | Opens the recent-session picker in either conversation view. Focus Resume, Clone, or Delete, then activate it on a root session. | Transient; activation and subsequent work use the selected persisted identity |
| `/agents` | Opens the Agents popup (same as `ctrl-x a`); available while busy and in either conversation view. | Transient |
| `/board` | Opens a modal, scrollable popup listing the shared board (revision, entry and byte usage against the 64-entry / 128 KiB caps, and each entry's key, status, claimant, author, revision and Markdown text). Available while busy; `esc` closes it. | Transient |
| `/status` | Opens a modal Status popup (also `ctrl-x s`, from any focus) for the viewed agent (root or drilled-in subagent): a "Current setup" section (agent type, engine, provider connection, model with configured parameters, and allowed tools. The Tools label shows the total number of tool calls requested by the viewed agent across its whole transcript, including calls that are denied, fail, are skipped or are not currently allowed; it does not include calls made by delegated agents. Allowed tools are sorted by call count, then name, each used tool followed by its requested call count in parentheses; calls to tools that are not allowed contribute to the total but are not listed; a Board line follows the Tools line as `Board (n)` with every board entry as `key (status)`, newest revision first like the `/board` popup, wrapped like Tools, `none` for an empty board and absent without a board), and estimated context usage as percentages of the effective context window (the title shows the used and free share of the window; two stacked bars, one relative to the window and one relative to the used context, plus a titled table by origin with `% window`, `% used` and `Tokens` columns (the `% window` column is dropped first on narrow terminals) and the free remainder). A History section lists model changes (with the parameters that changed) and compactions (estimated tokens before, after and reduction) in order as text lines with their UTC date and time, plus the average reduction. A finished subagent can be inspected too: its live completion outcome is retained, and after resume it is rebuilt from the persisted transcript (see [Run outcome](../CONTEXT.md#run-outcome)) (without system prompt and tool schemas, which are not recorded; allowed tools come from the subagent transcript header, so transcripts written before that was recorded list none). Left-drag selects text; releasing copies it to the clipboard. Available while busy. Context groups: system prompt (soul layer, trusted instruction files by sentinel source, persona, skills), tool schemas, compaction summary, user messages, assistant messages, tool calls and results. Token figures are advisory estimates. The popup is the terminal width minus six columns wide and uses the full height of the conversation list and scrolls with a scrollbar, separated from the text by one column, when the content overflows. | Transient |
| `/compact` | Requests a useful completed-prefix summary in the root conversation, regardless of automatic thresholds. | Transient outcomes; an applied summary is persisted |

`/session` and `/compact` are TUI-only; they do not change headless CLI parsing
or session maintenance commands. The session picker is available only within
a running TUI, not at startup.

`/session` lists **root sessions** in the active store's launch-directory group, excluding the
active session and subagent transcripts. It includes archives and clones; sessions without any
message are hidden (and are discarded when the session that created them ends). Newest persisted
activity comes first, with descending UUID as the tie-breaker. Rows show local date/time with a UTC
offset before the sanitized title; empty titles display `Untitled`. Below the buttons, a muted
footer describes the highlighted session when the list is loaded and the terminal is tall enough:
`Session:` (full UUID), `Turns:` (typed user messages of the root session, without hidden harness
notices), `Board:` (`<n> entries, <m> unfinished` — open or in progress — or `none`) and
`Tools (total):` call counts per tool, most used first (`Tools: none` without calls). Tool calls of
the root session and all its subagents are counted. The tools line wraps between entries with
indented follow-up lines and, when the dialog has no room for all of them, ends with `…`. Dragging
over the list rows or the footer text selects it and copies it to the clipboard on release. Browsing
is allowed while busy, but activation requires root work, queued steers, queued/running subagents,
and running/pending compaction to be quiescent.

The popup title is `Sessions`; the *Resume* and *Clone* buttons are green (`[ ✓ Resume ]`,
`[ ✓ Clone ]`) and the *Delete* button is red (`[ ✗ Delete ]`); see the
[styleguide](./styleguide.md#buttons).
The focused button is filled; hovering another button lightens it but never takes the focus away.
Keybinding hints appear only in the TUI footer. The popup shows status or errors only when relevant,
without repeating footer controls. Each open focuses **Resume**. `Tab`/`Shift-Tab` move button focus
(keyboard focus overrides any mouse hover highlight); arrows, page keys, and wheel navigate rows.
`enter` activates the focused button on the highlighted row, a click on a button activates it on the
highlighted row, and a double-click on a row acts like `enter`; a single click on a row only
highlights it. *Delete* removes the highlighted root session and its subagent transcripts from
disk (no confirmation; it must be focused first, and focus returns to *Resume* afterwards) and drops
it from the list; subagent transcripts still referenced by a clone of the session are kept. A
refused or failed deletion keeps the row and shows the error. Loading,
`Resuming`/`Cloning`, and `Deleting` remain responsive to cancellation and quit; other mutations are
blocked during the operation. `esc` dismisses and clears the draft without changing the
conversation. Selection errors keep the picker, focused button, and old view. Cancelled or
superseded results never activate a target.

Activation restores the stored root agent type (`default` for legacy sessions)
and constructs fresh conversation engines from that type's **current profile**
configuration. The profile and workspace stay unchanged; launch `--agent` and
the previous session's live `/models` selection do not override this operation.
Missing types, locked/missing/invalid sources, and preparation failures are
explicit errors, not fresh-session fallbacks. Resume hydrates without
duplicating messages; Clone uses the existing [clone contract](persistence.md#clone-contract).
A clone durably created before cancellation or activation failure is retained
and reported as `warning: Clone created but not activated: <id>` on stderr, including after
terminal restoration on quit.

`/compact` is not offered in the slash suggestions of a subagent view; typing
it there still refuses explicitly, with the notice shown in that subagent view. It immediately
snapshots an eligible completed prefix, even while the root is busy, retaining
the latest explicit task and every subsequent message verbatim. Queued steers
are not yet part of that snapshot. An unchanged/one-task/empty context produces
a no-op notice; an already-pending summary produces `Already compacting` without
queueing another pass or restarting its deadline.
The agent type's resolved compaction engine, prompt, capacity warnings, and
timeout still apply. At a safe boundary, application requires strictly lower
model-view token estimates and intact task/tool-pair boundaries. Failure,
timeout, empty summaries, and `No reduction` leave the view unchanged and
do not themselves trigger lossy fallback. Independent request-pressure recovery
and automatic subagent compaction are unchanged. Original messages and tool
bubbles remain browsable, including after resume, with the persisted marker
and refreshed footer estimate.
