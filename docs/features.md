# Ylva agent-harness features

## General

- Rust-based terminal AI agent, runnable as a CLI or TUI
- Implements agent-harness functionality
- Verified on macOS (arm64) and Linux (x86_64, aarch64, glibc); a local-only
  Docker image (`make build-docker` → `ylva:local`) runs the Linux build on
  any host with Docker, supporting headless `--prompt`, interactive TUI
  (`docker run -it`), and state persistence across container recreation via a
  per-workspace named volume — see the [Docker runtime guide](./docker.md)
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
and CLI options. Skills can also be recalled inline with `@`; see
[skill references](#skill-references).

## Inline completion

In the root conversation, type a fresh `@` at the start of the draft or after whitespace to recall
something to insert inline. A bare `@` lists the available candidates; type a query to narrow them.
The popup is non-modal, so you can continue editing your draft, including while the root agent is
busy.

Candidates come from candidate sources. Each source owns its entries, their hints and the text they
insert; trigger, matching, key handling, dismissal and input ownership are identical for every
source. The popup is always titled `Completion`, and each source names itself in a section heading
above its rows. Rows show names only, eliding names that cannot fit while retaining the full name
for selection and insertion; a divider separates them from up to three lines of the selected
candidate's description, which updates with the selection. Description text uses the
available width before grapheme-safe truncation. Left-drag selects visible description text and
release copies a non-empty selection. When available height permits, the popup reserves at least two
candidate and two description rows and may use all rows above the input; in more constrained space,
the candidate list takes priority and the description can be reduced or omitted with its divider.
Skill references are the first source, headed `Skills`; see [skill references](#skill-references).

All query terms must occur in the candidate name, in any order, using ASCII case-insensitive
substring matching. Separate terms with a backslash followed by a space, as in `@foo\ bar`; `\\`
represents a literal backslash. An exact full-name match comes first; other matches are ordered
case-insensitively by name, with exact spelling as the tie-breaker.

An incomplete or unsupported escape, more than 256 Unicode scalar values including `@`, or more
than 16 nonempty terms makes the query invalid. It remains ordinary text.

Use `↑`/`↓` to select without wrapping. Press `tab`, plain `enter`, or double-click a suggestion to
insert it in place of the active `@` token through the caret. Text before the token and after the
caret stays intact, no trailing space is added, and the caret lands after the inserted text.

Insertion does not send or steer the draft, run anything, call a tool, read or attach a file, or
change approvals or grants.

`esc` dismisses the popup without changing the draft or caret. The unchanged query stays dismissed;
editing that token or moving the caret away and back rearms it. Unlike this popup, the slash-command
overlay clears the draft on `esc`. When no usable match is shown, `enter` keeps its normal send or
busy-steer behavior. Editing a fresh query back to a match can reopen suggestions. `shift-enter` and
`alt-enter` still insert a newline.

Pasting, recalling history, or moving through existing text never starts completion. Editing an old
pasted or recalled `@` token does not activate it, but a later freshly typed `@` can. Completion is
excluded in quoted spans, inline or fenced code, and collapsed paste markers. Context detection is
bounded to 4,096 visible Unicode scalar values and fails closed when it cannot establish a safe
context. The deterministic scanner is not a full Markdown parser: unclosed quotes and code spans
remain excluded; quote spans use backslash escaping, inline code closes only on a matching
delimiter-run length, and fenced blocks close only with a matching marker character and sufficient
run length. This is deterministic and fail-closed on malformed or out-of-bound context, but is not
full Markdown parsing. An `@` within an email, URL, or other token does not meet the trigger
boundary. A freshly typed handle such as `@alice` can match a candidate; use `esc` when it is
intended as literal text.

Approval, clarify, and other dialogs retain input priority. In a subagent view, completion does not
open: typing and paste still edit the input, `esc` clears it, and plain `enter` does not send or
steer. See [completion keys](./keybindings.md#inline-completion) and the
[popup presentation](./styleguide.md#inline-completion).

### Skill references

Skill candidates are listed under a `Skills` section heading. A skill suggestion inserts
`skill <verbatim-name>` as ordinary prompt text. It does not load the skill and grants no
permission: a later `load_skill` call remains subject to the ordinary policy and approval rules.
Skill candidates use the root agent's immutable callable skill snapshot. Filesystem edits do not
reload it during a run; restart Ylva to pick up changes. `/clear` keeps the snapshot, while a
prepared session may select another root agent's callable set. See
[skill configuration](configuration.md#agent-skills) for eligibility and approval.

## Build Info

Use `ylva --version` to print build provenance (`Version`, `Commit`,
`Built`, `Profile`, `Features`), followed by the Ylva home (`YLVA_HOME`, or
`~/.ylva`) and the workspace root discovered from the current directory. Paths
under the operating-system home directory print with a leading `~`; other paths
print in full. An unresolved home or undiscovered workspace prints
`not resolved` or `not discovered`.

Locally built [Docker images](./docker.md) exclude `.git` from the build
context, so `build.rs` cannot run Git there and those binaries always report
`Commit:  unknown`.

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
[Bash command rules](./configuration.md#bash-command-rules).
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
resolved path is the physical location that is opened; see
[path resolution](./configuration.md#sandbox-tool-approval-rules). Path tools can instead use
configurable rule lists,
including the opt-in `cross_filesystem` rule that matches paths on a
different filesystem (device) than the sandbox root.
Custom glob rules have important limitations for hidden paths; wildcard deny rules can miss paths.
See [custom glob matching](./configuration.md#sandbox-tool-approval-rules) before relying on them.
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

CLI and TUI conversations are appended as they happen, so a killed process leaves committed
messages intact. Sessions are grouped by the canonical launch directory; linked Git worktrees map
to the equivalent path of the main checkout and share sessions.

Every start begins a fresh session, without a startup picker. `--conversation-id <uuid>` resumes
and appends to an existing session; an unknown ID is an error. Adding `--clone` instead creates a
new identity, replaying the root source without changing it; only roots can be cloned and an open
source is refused. The TUI offers a [session picker](#slash-commands) during a run. Tool metadata
and completed or interrupted subagent runs remain visible after resume; subagent transcripts load
on first drill-in. An exclusive session lock prevents simultaneous writers. Archives can be read
and cloned; resuming restores the raw session. See [resume](./persistence.md#resume-contract),
[clone](./persistence.md#clone-contract), [locking](./persistence.md#locking) and
[archive recovery](./persistence.md#manual-maintenance-and-archive-recovery).

`ylva session list` and explicit maintenance commands operate on saved sessions; there is no
automatic maintenance. See [session commands](./cli-options.md#session-commands). Export reads plain
or archived sessions without starting a model or restoring archives and can include linked subagents
in portable Markdown or source-referenced JSONL bundles. **Sanitization is best effort**: review
output before sharing; `--raw -f jsonl` preserves captured bytes. An optional manifest helps verify
sources and identify partial results. See [exporting sessions](./cli-options.md#exporting-sessions)
and [export snapshots](./persistence.md#session-export-snapshots).

Subagent runs record start/result pairs in the parent and have their own transcripts. Titles are
concise utility-engine summaries: roots use the first explicit user message and first non-empty
completed assistant reply, while subagents can use their original task and completed `agent_finish`
result or error. Tool-call envelopes alone do not count as a reply. Without `utility_engine`, the
TUI uses the conversation's current engine, including after `/models`. The isolated title exchange
is retried on resume after failure or interruption; existing titles are unchanged, with no
task-label fallback or automatic backfill. On exit, Ylva prints the active ID, available title and a
ready-to-paste resume command to stderr. Resume retains the stored root agent type unless `--agent`
overrides it; the override becomes the stored selection. See
[session metadata](./persistence.md#meta).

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
  [context-usage readout lifecycle](#tui-interaction-and-behavior) for request, startup,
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
  Failure notices include the provider's error and underlying causes when available. Thresholds,
  precedence and engine settings are in [configuration](./configuration.md#engine-configuration).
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
- **Response backstop.** A response exceeding 12 distinct tool calls is rejected as a whole
  before any call runs; a hidden notice asks the model to continue and the rejection consumes a
  tool-use iteration. This is separate from the six-position execution cap below.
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
- **In the TUI.** A view-only divider marks the summarized boundary, both live and on replay;
  it is never sent to the model or added to input history. The marker belongs to the compacted
  root or subagent transcript, even when another view is open. A resumed subagent's marker loads
  on first drill-in and is cached with its transcript. Compaction refreshes the footer estimate
  immediately; the next request replaces it with its serialized request estimate.

### Manual compaction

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

## Model usage costs

Ylva totals the cost that the provider itself reports for completed model
requests during one run.

- **What counts.** Only provider-reported costs; there are no price tables and no token-based
  estimates. See [provider notes](./provider-notes.md#usage-and-cost-reporting) for provider
  fields, currencies, evidence and omissions. Root, subagent, session-title and
  compaction requests all count, including requests that failed or were cancelled after the provider
  reported a cost.
- **Scope.** The total spans the whole process, is kept separately per
  currency, and is not reset by `/clear` or a session switch. It is never
  persisted or stored in session data. Tracking is best-effort; the
  provider's own billing is authoritative.
- **Footer.** The live TUI total appears alongside context usage in every view, including
  subagent views, once a cost has been reported. See the
  [footer specification](./styleguide.md#toasts-footer-and-selection).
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
- **Footer.** The live counter shows input and output totals and, when reported, cached input as a
  share of input tokens. See the
  [footer specification](./styleguide.md#toasts-footer-and-selection).
- **Exit.** When any value was reported, the exit output (TUI and headless
  CLI) adds a line after `Costs:` (or after `Title:` when there is none) and
  before `Resume with:`: `Tokens:  12.3K in (8.1K cached, 66%) · 2.4K out`.
  The cached part appears only when a provider reported cache hits; the
  percentage is cached over input tokens.

## TUI mode

Interactive terminal UI launched automatically when stdout is a terminal
(see [TUI interaction and behavior](#tui-interaction-and-behavior)). When stdout is not a terminal
(piped or redirected), Ylva falls back to the CLI driver.

The TUI window title is `<session title> - Ylva Agent Harness` once the
generated session title has been persisted. Untitled or newly cleared sessions
use `Ylva Agent Harness` until generation completes. The previous terminal
title is restored when the TUI exits.

### Clipboard ownership on Linux

On Linux, the X11/Wayland clipboard serves paste requests from the process
that copied the text: Ylva keeps one clipboard owner alive for the whole TUI
run, so copies stay pasteable while Ylva is running. After Ylva exits, the
data vanishes unless a clipboard manager on the desktop captures it first —
copying inside a container behaves the same and is lost with the container;
for TUI-in-container runs hold `Shift` while selecting (and
`Shift` + right-click for the context menu) to copy via the **host** terminal
instead, see the [Docker runtime guide](./docker.md#run-interactively-tui).
macOS and Windows retrievals do not depend on the owner.

Every mouse-selection copy routes through the `[tui] clipboard`
[configuration](./configuration.md#tui-configuration) (default `auto`):
`native` writes the system clipboard; `osc52` emits the base64 OSC 52 escape
so the **host** terminal receives the copy without any display server (the
terminal must support it); `auto` tries native and falls back to OSC 52 when
native cannot take the text. Success wording matches the channel used
(`✓ Copied to clipboard` vs `✓ Copied via terminal (OSC 52)` — OSC 52 delivery
is not acknowledged by the terminal), and every failure shows a
`✗ Copy failed …` toast instead of staying silent.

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

**CLI engine selection and model listing.**

`--engine <name>` selects an explicit engine for one chat run; see
[engine selection](cli-options.md#engine-selection).

The `ylva models` command lists provider catalogs without starting a session; see the
[listing contract](cli-options.md#models-command).

### Model picker workflow

Submitting `/models [filter]` fetches each connection's catalog once and keeps the draft as
`/models <filter>`. Typing filters the fetched engine names and `provider_connection/model`
identities without another request. Every case-insensitive filter word may appear anywhere in the
engine name, connection or model ID, in any order; engine names match only named-engine shortcuts,
not raw rows. Display metadata is not searched. A filter with no matches leaves the picker open so
you can keep editing. The information area shows the full highlighted choice and compaction preview.
See [picker presentation](./styleguide.md#model-and-session-pickers) and
[controls](./keybindings.md#slash-command-overlay).

Opening a highlighted model previews parameters rather than switching. Context length and output
limit use the same base-10 token ladder: 1K, 2K, 4K, 8K, 16K, 32K, then 32K steps to 256K and
64K steps above that. An off-ladder value first moves to the next step in that direction. Catalog
limits cap either parameter; without one the output limit stops at 256K. Moving output below 1K
returns to unlimited. Reasoning effort cycles through advertised values or separately labelled
EdenAI overrides and the provider default without wrapping. An advertised default slot selects the
provider default rather than an explicit override; a named engine whose model is absent from the
catalog offers only default. Cancelling parameters discards the edits, and cancelling the list
clears the draft without switching.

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
membership is an exact, case-sensitive provider-connection preference toggled from the highlighted
row in either the list or parameter popup; it does not switch the model or alter parameter drafts.
See [picker controls](./keybindings.md#slash-command-overlay). Favorites not currently returned by
discovery remain configured but are hidden. Groups are introduced by non-selectable `Engines`,
`Favorites` and `Models` headings (bold, in the popup heading color); favorites are marked with `⚑`,
and model names stay aligned with or without it. Favorites keep their configured order within each
connection. Partial catalog outages retain available choices and add a notice naming failed
connections; total outages continue to show available named-engine shortcuts. Selecting a shortcut
activates that exact engine's current Engine runtime settings, even when another engine uses the
same connection and model. A raw catalog entry keeps provider-based routing: it changes the active
engine for its connection, or the deterministic representative engine for another connection. Engine
rows whose settings the connection's catalog does not advertise get extra detail segments and render
in the theme's orange warning colour; they stay selectable. The picker title shows the number of
rows, as `(visible/total)` while the filter hides some. `model not in catalog` replaces all other
warnings when the catalog lacks the model; otherwise `context not advertised` and
`max output not advertised` mean the configured value exceeds the catalog's limit, and
`reasoning not advertised` means the configured effort is rejected by the provider's reasoning
policy; the catalog's advertised efforts follow as `(available: low, high, max)` (efforts accepted
as unverified keep their `(unverified)` label instead). Nothing is flagged for a limit the catalog
does not state. The same warnings appear as an orange `✗` transcript notice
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

For EdenAI, incomplete model information can offer separately labelled unverified gateway-valid
reasoning choices; they do not guarantee upstream acceptance or effect. Explicitly unsupported or
invalid evidence prevents an explicit effort. Named-engine shortcuts remain available during a
catalog outage. See [EdenAI provider limitations](./provider-notes.md#edenai) and
[reasoning validation](./configuration.md#reasoning-validation).

Applying a named-engine shortcut uses exactly its displayed runtime settings (model, effort and
overrides), restoring its configured model if a raw pick moved the engine away. Modified named rows
are labelled `(modified)`. Named rows can reset the draft to the configured baseline; raw rows
cannot. Previewing or cancelling changes no settings. Applying effort edits is session-only and
resume does not restore them. See [picker controls](./keybindings.md#slash-command-overlay).

From the parameters page, `[ Save… ]` opens the *save page*, which persists the draft as a named
engine (`[engines.<name>]`) in the profile file Ylva loaded at startup; there is no destination
choice. Rows of an explicit engine offer *Create new engine* (copies the origin's table without
credentials) or *Update engine* through a `◂ value ▸` mode selector; raw catalog rows offer creation
only, with the model as the suggested name. New names must be slugs (letters, digits, `-`, `_`, `.`,
`/`) and may not collide with any engine in use, explicit or implicit. The page previews the engine
table that will be written (an update shows the changed lines with their old values), the
destination file, and any re-trust guidance, as read-only text in the info area below the controls
(next to the compaction and model details). The controls always get their rows first; the info area
takes the remaining height (at least three rows) and scrolls with the mouse wheel (with a scrollbar)
when it is longer. In the model list the info area scrolls the same way. Only parameters you changed
are written: untouched context/output limits stay unset and a provider-default effort stays default.
The engine refers to a `[provider_connections.*]` table of the same file and never copies endpoints
or credentials; without such a table, or without a profile file, the page shows setup guidance
instead of saving. Focus starts on the name; `enter` only commits on a focused `[ Save ]` or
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

Models can use tools for files, shell commands, web access, questions and delegation. See the
[tool reference](./tool-reference.md) for arguments, defaults, result and media contracts, approval
details, and board cursor and race rules. The index covers file and shell tools (`read`, `write`,
`edit`, `glob`, `bash`, `search`), web tools (`web_search`, `web_fetch`), interaction (`clarify`)
and delegation/shared notes (`spawn_subagent`, `agent_finish`, board tools). The reference also
covers [`load_skill`](./tool-reference.md#load_skill);
[direct messaging and status tools](#inter-agent-communication) are described separately from the
shared board. Tool calls return structured success or error results; unknown tool names do not
interrupt other calls in a batch. The next model request waits for all known calls in the batch,
including approval. See [context management](#context-management-and-compaction) for execution and
result-budget safeguards.

### `read`

[Read files](./tool-reference.md#read).

### `write`

[Write files](./tool-reference.md#write).

### Binary attachments for `read`

[Binary attachments](./tool-reference.md#binary-attachments-for-read).

### `edit`

[Edit files](./tool-reference.md#edit).

### `glob`

[Find paths](./tool-reference.md#glob).

### `bash`

[Run shell commands](./tool-reference.md#bash).

### `search`

[Search file contents](./tool-reference.md#search).

### `web_search`

[Search the web](./tool-reference.md#web_search).

### `web_fetch`

[Fetch web content](./tool-reference.md#web_fetch).

### `clarify`

[Ask the user](./tool-reference.md#clarify) (TUI only).

### `board_write`, `board_read` and `board_wait`

[Shared board tools](./tool-reference.md#board_write-board_read-and-board_wait) provide shared
working notes for the agent tree. They differ from
[direct inter-agent messages](#inter-agent-communication).

### `spawn_subagent`

[Spawn a subagent](./tool-reference.md#spawn_subagent); see also
[subagent delegation](#subagent-delegation).

### `agent_finish`

[Report a subagent outcome](./tool-reference.md#agent_finish).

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

- `get_subagent_status` (parent): reports each direct subagent's `run_id`, label, state (`queued`,
  `running`, `waiting_for_reply`, `finished`, `failed`, `cancelled`), turn and tool-call counts,
  runtime in seconds and last activity. Pass `run_id` for one subagent. It is approved like
  `spawn_subagent` and can be granted like `web_search` and `spawn_subagent` (an unconditional row
  in the grant dialog). A parent's first schema-valid, approved call runs immediately. Later
  approved calls of the parent share one poll pacer with `board_read`: the delay before the next
  call grows 5, 10, 20, 40, then 60 seconds per call that returned nothing new, and restarts at 5
  seconds after a call whose result differs from the previous one of its kind. A status snapshot is
  compared without elapsed runtime; a board read is compared by selector and board revision.
  Targeted and list calls share the pacer, including calls with a malformed or unknown ID and calls
  returning an empty list. `board_wait` is not paced. Denied and schema-invalid calls do not consume
  the interval. When necessary, a call waits asynchronously and reads fresh data after the delay;
  the wait is cancellable and subagent completion remains responsive. Stopping cancels a pending
  call without resetting the ladder; clearing the conversation resets it. Pacing reduces polling
  rather than eliminating it; completion notices still arrive automatically.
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
shows as a dimmed bubble with a `· queued` suffix and becomes the regular bubble when it is
delivered to the model, so the transcript order matches what the model saw. Click the title or left
border to expand (`▼`) or collapse (`▶`) committed and queued message bubbles alike; expanding a
queued message reveals its Markdown body without delivering it or changing transcript order. They
start collapsed by default, including sent and received bubbles on replay; set `[tui]
auto_expand_inter_agent_messages` to `true` to start them expanded. A queued message keeps its
identity and manual expansion state when committed. Sending bubbles also follow `auto_expand_tool`
and `auto_expand_approval`. The tool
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

See [TUI interaction and behavior](#tui-interaction-and-behavior).

## TUI interaction and behavior

- **Layout:** The conversation, input and footer adapt to the terminal size. The footer identifies
  the active engine/model for the viewed transcript and shows root running/queued subagent counts.
  See the [footer specification](./styleguide.md#toasts-footer-and-selection).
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
- **Tool approval sub-mode:** Approve leaves input text untouched; Deny submits it as the reason
  and clears it. A bare `enter` or `esc` never resolves approval; `ctrl-c` denies immediately
  without a reason or interrupting the conversation. The original draft stays parked until all
  outstanding approvals resolve. See [approval controls](./keybindings.md#tui-keybindings) and
  [grant workflow](#tool-approval-grants).
- **Prompts wait while you type:** an approval or clarify prompt that arrives
  while you are typing is queued instead of shown, so a keystroke cannot answer
  it. It appears after 1.5 s without keystrokes, or at the latest 10 s after
  the typing burst began. The footer shows `⏳ N prompt(s) waiting (finish
  typing)` meanwhile. Clarify prompts use `[ ✓ Answer ]  [ ✗ Cancel ]` buttons with
  the same focus rules. When you view another conversation than the prompt's
  owner, a `[ ⇢ Go to agent ]` button (click, or `tab` then `enter`) switches
  to it; the prompt stays pending.
- **Double-press `ctrl-c`/`esc` to quit/cancel:** when no completion or other input owner takes
  precedence, while pending or streaming with normal root input focused and empty, the first press
  shows a per-key
  hint (`esc`: cancel only; `ctrl-c`: cancel & quit) and a second press within
  2 seconds confirms that key's action. A non-empty busy draft is cleared
  instead. Approval, clarify, and overlay controls take precedence; see
  [keybindings](keybindings.md). While idle, `ctrl-c` double-press quits and
  `esc` immediately clears the input. After an interrupt, the TUI waits for the
  agent's terminal idle update before applying the selected quit-or-stay-open
  behavior. An external
  SIGINT or SIGTERM skips the double-press: an idle TUI quits at once, and a
  running turn is stopped before the TUI quits with exit code `130`.
- **Agents popup (`ctrl-x a` or `/agents`):** Shows the root and its subagent runs; queued runs
  cannot be selected. Opening a row changes the view, not the draft or pending approval. Prompt
  arrival temporarily closes the popup and restores its selection and scroll after the last prompt
  resolves, unless it was closed, replaced or aborted. Counts include each transcript's tool bubbles
  from the moment they are pending; root counts include its spawn calls, subagent counts only their
  own, and queued rows show zero. Resume recovers counts without loading each transcript; absent
  counts show zero. Elapsed time is live while running, frozen on completion, and recovered on
  replay when available. See the [Agents popup specification](./styleguide.md#agents-popup) and
  [controls](./keybindings.md#tui-keybindings).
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
- **Tool bubble collapse/expand:** Click the title or border to toggle arguments and results,
  including in a subagent header. `[tui] auto_expand_tool` expands listed tools by default;
  `[tui] auto_expand_approval` expands the bubble awaiting approval until resolved. Older sessions'
  `Result`/`Partial result` output labels are migrated to `Output`/`Partial output`. Home-relative
  path labels do not change execution or saved data. See
  [conversation rendering](./styleguide.md#conversation-layout-and-rendering) and
  [TUI configuration](./configuration.md#tui-configuration).
- **Expansion feedback:** expanding a tool or thinking bubble first shows
  `Expanding…` on its collapsed title, before rendering the body. This also
  applies to subagent transcripts and their header bubble. The static indicator
  disappears when the expanded content is displayed; cold layout still runs
  synchronously, so the indicator does not animate during that work.
- **Running-tool abort:** a running `bash` or `board_wait` bubble shows a `[ ⊘ ]`
  button immediately left of its live duration. Clicking it opens an `Abort {tool}` confirmation
  prompt above the input, bound to that exact call without covering the conversation. The input
  accepts an optional reason; confirming cancels only that call, including when a subagent
  owns it, while the rest of the tool batch and the turn continue. Other tools
  show no button, and confirming after the call finished sends nothing. Opening
  the dialog parks any existing draft and closing without confirming restores it.
  The model receives exactly one tool error, `Tool '<name>' was aborted by the
  user.` with the optional reason after a colon, and is requested again. Output
  gathered before an aborted `bash` call was cancelled is retained: the bubble
  shows it as `Partial output`, and the model receives it under
  `Output (truncated):`. The aborted bubble shows the same full error text as
  the model. Stopping the whole turn still cancels every tool, but now also
  records the running call's single owed tool error so the next provider request
  has a result for every requested call.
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
- **Toast notifications:** transient messages auto-dismiss after ~1.5 seconds; see the
  [styleguide](./styleguide.md#toasts-footer-and-selection).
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
- **Markdown rendering:** User, assistant and clarify text render Markdown and syntax highlighting
  live while streaming. Supported syntax includes bold, italic, inline and fenced code, lists,
  headings, blockquotes, horizontal rules and tables; plain text wraps normally. Code-tab expansion
  is display-only. Unsupported links, images and HTML degrade to plain text. See
  [conversation rendering](./styleguide.md#conversation-layout-and-rendering).
- **Selectable colour theme:** the `theme` key of the selected profile (see
  [configuration](./configuration.md#profile-file)) picks `dark` (default,
  for dark terminal backgrounds) or `light` (for light ones). It switches the
  syntax-highlighting palette and the UI palette.
- **Thinking bubble:** Extended thinking depends on the model's reasoning setting, not its provider.
  The bubble can be expanded or collapsed, and its live timer uses whole seconds before the final
  millisecond-precision duration. See
  [conversation rendering](./styleguide.md#conversation-layout-and-rendering).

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

The TUI approval prompt offers *Grant…* alongside one-time Approve and Deny. Its second page
proposes editable rules for the pending call: resolved paths, skill name and source, web origin,
tool-wide grants, or one row per simple Bash command. Commands already allowed are counted, while
ungrantable parts such as subshells and destructive wildcards can only be approved once. The dialog
explains selected scopes and consequences, including file modifications, wildcard breadth, Bash
launch-directory/environment semantics, saved-file location and workspace trust. See
[grant policy](./configuration.md#tool-approval-grants) and
[dialog controls](./keybindings.md#tui-keybindings).

Each row defaults to *temporary* and can be changed to *one-time* or *persistent*. At least one
selected row must be reusable. *Grant* approves the call and creates the selected grants; one-time
rows and ungrantable parts are not covered beyond that call. A notice describes the result. Grants
cannot override denials, schema errors or `clarify`. See
[grant scopes and precedence](./configuration.md#tool-approval-grants) for persistence, trust and
pending-call behavior.

Rules are validated live and must match a pending part not already allowed by policy. For Bash a
rule keeps the command's program, and `make test` cannot become `make test *` (widen it as
`make *`). A placeholder rule is validated with the same matcher the agent uses: `bd update ?
--claim` grants the same command shape with another argument, while an arity mismatch (`bd update
? ? --claim` or `bd update ?`) reports that each `?` matches exactly one argument, and a plain
literal mismatch keeps the generic error. An invalid or non-covering selected rule disables *Grant*
with a visible explanation; in particular, a wildcard that does not spell a hidden component can
miss a hidden target. The disabled reason is always visible, including for an open edit, a pending
answer, an all-one-time selection or a refusal. A call with no grantable part explains why and can
only be approved once.

If a rule is rejected or saving fails, the dialog stays open and shows the reason there, not in a
transcript notice. If `grants.toml` changed on disk, *Reload* allows retrying without resolving the
pending approval; *Back* returns to the one-time prompt. A later refused save re-offers *Reload*.
See [grant configuration](./configuration.md#tool-approval-grants) for save and reload guarantees.

### Editing a proposed rule

Edit a rule in the dialog; keeping it revalidates it, while cancelling restores its previous value.
While a Bash rule is edited, the hint explains that `*` matches one or more arguments and `?`
exactly one, and that a `./` program is anchored at the launch directory. A selected rule containing
a `?` placeholder adds a note that each `?` matches exactly one argument in its position and counts
as a rule that covers more than the approved command. *Grant* remains disabled while an edit is
open. *Back* or `esc` first cancels the edit without leaving the dialog, and *Reload* is inert until
editing ends. See [grant controls](./keybindings.md#tui-keybindings).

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

See the [model picker workflow](#model-picker-workflow) for filtering, parameter limits, preview,
save and apply behavior; [keybindings](./keybindings.md#slash-command-overlay) lists controls.

| Command | Effect | Result bubble |
| --- | --- | --- |
| `/models [filter]` | Open the [model picker](#model-picker-workflow). | Persisted — provider connection/model recorded; engine identity and reasoning effort remain live-only |
| `/clear` (alias `/reset`) | Drops the conversation and continues in a brand-new session file; earlier prompts stay recallable with `↑`. | Transient |
| `/session` | Opens the recent-session picker in either conversation view. Focus Resume, Clone, or Delete, then activate it on a root session. | Transient; activation and subsequent work use the selected persisted identity |
| `/agents` | Opens the Agents popup (same as `ctrl-x a`); available while busy and in either conversation view. | Transient |
| `/board` | Opens a modal, scrollable popup listing the shared board (revision, entry and byte usage against the 64-entry / 128 KiB caps, and each entry's key, status, claimant, author, revision and Markdown text). Available while busy; `esc` closes it. | Transient |
| `/status` | Inspect the viewed agent’s [setup, history and context usage](#status-popup). | Transient |
| `/compact` | Requests a useful completed-prefix summary in the root conversation, regardless of automatic thresholds. | Transient outcomes; an applied summary is persisted |

### Status popup

The Status popup covers the viewed root or subagent, including a finished subagent. Current setup
shows its agent type, engine, provider connection, model and configured parameters, and allowed
tools. The Tools total counts every tool call requested by that agent, including denied, failed,
skipped or no-longer-allowed calls, but excludes delegated agents' calls. Allowed tools are ordered
by call count then name; a disallowed tool's calls count in the total but do not appear in the list.
The Board line lists shared entries newest revision first, or `none` when empty, and is absent
without a board.

Context usage is an advisory estimate, grouped by system prompt (soul layer, trusted instruction
files by sentinel source, persona and skills), tool schemas, compaction summary, user messages,
assistant messages, tool calls and results. Percentages show each origin's share of the effective
window and of used context, with the free remainder. History lists model changes and changed
parameters and compactions with UTC timestamps, before/after token estimates, reductions and an
average reduction. A finished subagent's live outcome is retained; on resume it is rebuilt from the
persisted transcript ([Run outcome](../CONTEXT.md#run-outcome)). On resume the system prompt and
tool schemas are unavailable because they were not recorded; allowed tools come from the transcript
header, so older transcripts without that field list none. The popup is available while busy. See
the [Status UI specification](./styleguide.md#status-popup) and
[controls](./keybindings.md#status-popup).

### Session picker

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
