# Ylva agent-harness CLI options

Reference for Ylva's command-line interface. Parsing is backed by `clap`
(derive model in `src/cli.rs`); the tables below describe the resulting
surface. `--engine` selects a configured engine for one chat run; `models`
provides read-only catalog discovery.

## Flags

| Flag | Type | Accepted values | Default | Description |
| --- | --- | --- | --- | --- |
| `--version` | none | — | — | Print build provenance (`Version`, `Commit`, `Built`, `Profile`, `Features`), the Ylva home (`Ylva home:`), and the workspace root (`Workspace root:`) for the current directory, then exit. Paths under `$HOME` are shown with a leading `~`. When a newer release is cached by the daily check, the `Version:` line is followed by `(vX.Y.Z available: <url>)` (no network request). Takes precedence over all other arguments. |
| `--help` | none | — | — | Print usage (all flags and subcommands) to stdout and exit with code `0`. |
| `grants` | subcommand | — | — | Explain tool-approval grant rules without loading a profile or trusting a workspace. `grants --help` displays the same reference. |
| `init [--workspace] [--force]` | subcommand | `--workspace`, `--force` | — | Write configuration starters and exit before provider/session startup. Without `--workspace`, writes `SOUL.md`, `profiles/default/config.toml`, and an annotated `profiles/default/.env` under `YLVA_HOME` (or `${HOME}/.ylva`); `--workspace` writes the default profile config and `.env` starters plus `.gitignore` under the discovered workspace root's `.ylva/`; both modes write-if-missing unless `--force` is supplied. The workspace `.gitignore` lists `.env`, `.envrc`, and `chats/`; an existing one keeps its lines and only the missing entries are appended. Agent-type files are not seeded. |
| `--no-tui` | none | — | — | Force headless (CLI) mode even when stdout is a terminal. Useful for scripting or debugging without the TUI. |
| `--no-workspace-grants` | none | — | — | Do not load or save persistent grants during a run. Temporary grants stay available in the TUI; the grant dialog reports that persistent grants are unavailable. Workspace trust still covers `grants.toml`, and establishing trust still requires it to be valid. See [tool-approval grants](configuration.md#tool-approval-grants). |
| `--color=<mode>` | enum | `auto`, `no`, `yes` | `auto` | Select CLI color behavior: detect terminal support, force no colors, or force colors. Has no effect on TUI rendering. |
| `--prompt <text>` | string | any text | *none* | Initial user turn sent to the agent. Resolved with the precedence described below. |
| `--profile <name>` | string | a profile name: 1–64 ASCII characters, starting with a letter or digit, then letters, digits, `_`, or `-` | `default` | An invalid name is a usage error (exit code `2`). Resolve `<workspace-root>/.ylva/profiles/<name>/config.toml`, then `~/.ylva/profiles/<name>/config.toml`. When `--profile` is given explicitly, a missing file at both disk layers is a hard error (exit code `2`) naming the profile. With no `--profile` flag, the implicit `default` profile uses `ProfileConfig::default()` when no disk file exists. A malformed or unreadable file at the winning layer is always an error. See `docs/configuration.md`. |
| `--log-file <path>` | path | any writable file path | *none* | Write logs to this file. A leading `~` and `$ENVVAR`/`${ENVVAR}` tokens are expanded, as for other path arguments. The file is opened in truncate/overwrite mode on each start, so logs never accumulate across runs. |
| `--log-level <level>` | enum | `trace`, `debug`, `info`, `warn`, `error` | `info` | Minimum severity written. Selecting a level includes it and all higher-severity levels (`trace < debug < info < warn < error`). |
| `--log-format <format>` | enum | `text`, `json` | `text` | Output format. `text` is human-readable; `json` produces JSONL (one JSON object per line). |
| `--agent <type>` | string | any agent type available in the selected profile | see below | Root agent type to run as. On a fresh session it defaults to `default`; on a resume it defaults to the type the session last stored. An explicit value always wins and becomes the latest stored selection, so later resumes without the flag continue under it. A type that is absent from the selected profile is a startup error (exit code `2`), unless the flag explicitly names an available type that resolves a stale stored name. See [Resuming a session](#resuming-a-session). |
| `--engine <name>` | string | an explicit `[engines.<name>]` key in the selected profile | root agent's configured engine | Select that engine's complete resolved configuration for this run's root agent by changing only its in-memory engine mapping. Unknown, empty or whitespace-only names exit `2` before provider requests or session writes. Chat-only; rejected with every subcommand. No profile writes or CLI-specific catalog check. See [Engine selection](#engine-selection). |
| `--conversation-id <uuid>` | uuid | any persisted session id | *none* | Resume the named session: its `.jsonl` file is re-attached for append instead of a fresh session being started. An unknown id is a hard error (exit code `2`) — never a silent fresh session. With `--clone` it names the session to copy instead. See `docs/persistence.md`. |
| `--clone` | none | — | — | Copy the session named by `--conversation-id` into a **brand-new** session instead of resuming it: the source's full logical event stream is replayed into the new file, the source file stays byte-for-byte unchanged, and all new writes go to the clone. Requires `--conversation-id <uuid>` (exit code `2` without it), and the source must be a root session that no other Ylva process holds open — a subagent transcript or a locked source is a hard error (exit code `2`) that creates nothing. See [Clone contract](persistence.md#clone-contract). |
| `--auto-approve-read` | none | — | — | Skip the human-approval prompt for `read` tool calls. |
| `--auto-approve-write` | none | — | — | Skip the human-approval prompt for `write` tool calls. |
| `--auto-approve-glob` | none | — | — | Skip the human-approval prompt for `glob` tool calls. |
| `--auto-approve-bash` | none | — | — | Skip the human-approval prompt for `bash` tool calls. |
| `--auto-approve-search` | none | — | — | Skip the human-approval prompt for `search` tool calls. |
| `--auto-approve-edit` | none | — | — | Skip the human-approval prompt for `edit` tool calls. |
| `--auto-approve-web-search` | none | — | — | Skip the human-approval prompt for `web_search` tool calls. |
| `--auto-approve-web-fetch` | none | — | — | Skip the human-approval prompt for `web_fetch` tool calls. |
| `--auto-approve-spawn` | none | — | — | Skip the human-approval prompt for `spawn_subagent` and `get_subagent_status` tool calls. See `can_spawn` in `docs/configuration.md` and "Subagent delegation" in `docs/features.md`. |
| `--auto-approve-steer-subagent` | none | — | — | Skip the human-approval prompt for `steer_subagent` tool calls. Without it a headless run does not offer `steer_subagent` to the agent. See "Inter-agent communication" in `docs/features.md`. |
| `--auto-approve-message-parent` | none | — | — | Skip the human-approval prompt for `message_parent` tool calls. Without it a headless subagent does not get `message_parent`. See "Inter-agent communication" in `docs/features.md`. |
| `--strict-config` | none | — | — | Treat configuration warnings (unknown keys, unknown tool names) and problems in `model-scores.toml` as a startup error (exit code 2) instead of a warning. |
| `--max-concurrent-subagents <N>` | signed integer | any integer | profile setting | Override the profile's maximum number of simultaneously running subagents for this run. A value `<= 0` means unlimited. |

`--auto-approve-*` flags grant approval, not availability: the tool must also be available
(`allowed_tools`, `can_spawn`). Listing a tool in `allowed_tools` never approves it, and the CLI has
no interactive approval, so an unapproved call is denied with a message naming the matching flag. To
let a headless run delegate read-only work, give the subagent type `allowed_tools = ["read"]` and
run `ylva --profile example --auto-approve-spawn --auto-approve-read --prompt "Summarize ./docs"`.

An invalid `--color`, `--log-level`, `--log-format`, or `--conversation-id`
value, an unknown flag, a flag missing its required value (for any
value-taking flag, including `--profile`), `--clone` without
`--conversation-id`, or a `--log-file` that cannot be opened (for example, its
containing directory does not exist) prints a usage error to stderr and exits
with code `2` — the error names the attempted path or flag. Repeating
`--color` or `--prompt` uses the last occurrence; other
value-taking flags may not be repeated.

`--color`, `--log-file`, `--log-level`, and `--log-format` are global, so they work
before or after a subcommand. Every other top-level flag, including `--profile`
and `--no-tui`, must come before the subcommand (`ylva --no-tui init --workspace`).
The `grants`, `init`, `session`, `profile`, and `skill` subcommands ignore `--profile` and never
load a profile. `--engine` is rejected with **every**
subcommand, including `models`, `connect`, and `trust`, with exit `2` before
command dispatch or side effects, even when placed before the subcommand.
`ylva --profile work models` lists all connections in that profile.
The `init` subcommand also exits with code `2` when its target root cannot be
resolved or a seeded file cannot be written.

See [Reading Ylva logs](./logging.md) for event fields and an approval trail example.

When the CLI writes to a terminal, its section headers and tool status lines
use the same semantic colors as the TUI. Colors are disabled automatically for
non-terminal output, `TERM=dumb`, or when the standard `NO_COLOR` environment
variable is set when `--color=auto` is selected. Use `--color=no` to disable
them explicitly, or `--color=yes` to force them even for non-terminal output,
`TERM=dumb`, or `NO_COLOR`. The flag only affects CLI output, not the TUI.

## Exit codes

These are the exit codes Ylva intentionally returns. The top-level `--help`
summarizes them. Shell-reported statuses for unhandled signals or failures to
launch the executable are not Ylva exit codes.

| Code | Meaning |
| --- | --- |
| `0` | Success |
| `1` | General execution error |
| `2` | Usage, startup, or command setup error |
| `3` | Approval required but denied |
| `129` | SIGHUP in the TUI |
| `130` | User interruption (SIGINT or SIGTERM) |

### Chat exit codes

Chat startup errors such as an unresolvable profile or agent type, an unknown
`--conversation-id`, or a `--log-file` that cannot be opened return `2`. After
startup, provider or stream failures, a root-level tool-use iteration cap, and
other execution errors return `1`. A denied tool approval counts as `3` but
does not stop the run; headless mode denies approvals it cannot ask for.

When several outcomes occur in one chat run, the highest-precedence one sets the code:
`130`, then `1`, then `3`, then `0`. A usage or startup error (`2`) ends the
process before a run starts, so it never competes with them. TUI SIGHUP is an
immediate exit with code `129`, outside this run-outcome precedence.

Headless ctrl-c (SIGINT) and SIGTERM are cooperative. The first signal stops the
agent, the run ends through the normal path, the resume hint is printed, and the
process exits `130`. Later signals during that shutdown do not force an exit.
The CLI does not handle SIGHUP.

In the TUI, only the latest turn counts. A new prompt starts a fresh outcome, and a
steer joins the running turn. ctrl-c and Esc stop a turn without setting `130`,
because ctrl-c is also how the TUI quits. An external SIGINT or SIGTERM always sets
`130` in the TUI, in any state: it quits an idle TUI at once, and it stops a running
turn (including a live subagent) before quitting. The TUI then restores the
terminal and prints the resume hint, as on every other TUI exit. Both handled
signals use `130`, the shell convention `128 + 2` for SIGINT.

### Subcommand exit codes

Invalid CLI arguments return `2` regardless of command. Successful `--help`,
`help [COMMAND]`, and `--version` requests return `0`.

#### `connect` exit codes

These apply to `copilot`, `edenai`, `ollama`, and `openrouter`.

| Code | Outcome |
| --- | --- |
| `0` | Connection setup succeeds. |
| `2` | Setup fails, including login, configuration, or write failures. |

#### `init` exit codes

| Code | Outcome |
| --- | --- |
| `0` | Starter-file setup succeeds. |
| `2` | Starter-file setup fails. |

#### `models` exit codes

| Code | Outcome |
| --- | --- |
| `0` | At least one catalog responds, even if empty, or `--only-engines` lists successfully. |
| `1` | All catalogs fail, or writing results or catalog diagnostics fails. |
| `2` | Profile or command setup fails. |

#### `profile` exit codes

| Code | Outcome |
| --- | --- |
| `0` | The operation succeeds, including an empty `list`. |
| `1` | The editor launched by `edit` exits unsuccessfully. |
| `2` | The operation is refused or fails with an I/O error, including failure to start the editor. `shims` also returns this code on non-Unix platforms. |

#### `session` exit codes

| Command | Code | Outcome |
| --- | --- | --- |
| `list` | `0` | Listing succeeds, including an empty project or per-transcript warnings. |
| `list` | `2` | Listing fails. |
| `delete`, `compress`, `decompress` | `0` | Success, including no-ops and successful dry runs. |
| `delete`, `compress`, `decompress` | `1` | One or more targets or groups fail. |
| `delete`, `compress`, `decompress` | `2` | Invalid selector, unknown explicit ID, or command-level failure. |
| `export` | `0` | Success. Intentional media or Base64 omissions and incomplete-tail warnings do not by themselves fail an export. |
| `export` | `1` | A source is unavailable, discovery is incomplete, content is withheld, or execution fails. Independent outputs can still succeed. |
| `export` | `2` | Invalid arguments or layout, scanner setup failure, unsupported platform, or a destination conflict found in preflight. No transcript or manifest is published. |
| `export` | `130` | SIGINT or SIGTERM interrupts export. Work stops and any active scanner is reaped. |

#### `skill` exit codes

| Code | Outcome |
| --- | --- |
| `0` | `list` succeeds, including an empty result or discovery warnings. |
| `2` | `list` fails. |

#### `trust` exit codes

| Code | Outcome |
| --- | --- |
| `0` | Trust or revocation succeeds. |
| `2` | Workspace resolution or the operation fails. |

## Skill commands

`ylva skill list` discovers the complete local skill catalog without loading
a profile, initializing providers, consuming stdin, or creating profiles or
sessions. It ignores a preceding `--profile`. Winners sort by name:

```text
example
  Description: Example instructions, with continuation lines aligned beneath
               the first description line.
  Source:      /absolute/canonical/example/SKILL.md
  Body tokens: ~1.2K
  Shadowed:    /other/example/SKILL.md

other-skill
  Description: Another skill.
  Source:      /absolute/canonical/other-skill/SKILL.md
  Body tokens: ~567
```

Entries are separated by one blank line, and label values share one aligned
column. Descriptions preserve logical line/paragraph breaks and wrap to the
terminal width detected at runtime, with continuation lines indented beneath
the description text. If terminal dimensions are unavailable, wrapping uses
80 columns. Paths and provenance remain intact on single terminal-safe lines;
all untrusted control characters are escaped. Paths beneath the user's home
directory use a `~` prefix, including source, shadowed/duplicate provenance,
and warning paths. Paths outside home remain absolute; canonical source
identities are unchanged.

`Body tokens:` estimates the winning skill's instruction body using Ylva's
shared local `cl100k_base` tokenizer. Frontmatter, the loader's source footer,
tool-envelope framing, and sidecar resources are excluded. The `~` indicates
an estimate, not a token limit, provider-specific count, or billed usage.
Counts use the TUI footer's compact decimal notation: `~950`, `~1.2K`,
or `~1.2M`. These are tokens, not bytes.

`ylva skill list --color=auto|yes|no` uses the global CLI color policy, with
`auto` as the default. Supported terminal output renders skill names in bold;
redirected output, `TERM=dumb`, and `NO_COLOR` remain
plain in auto mode. `yes` forces ANSI styling, and `no` disables it.
The flag may also precede `skill`.

`Shadowed:` identifies lower-priority same-name sources with differing content,
or sources whose equality could not be established. These follow their winner
in precedence order, showing only the canonical source path without root or
discovery suffixes.
`Duplicate:` is reserved for canonical aliases and verified identical copies of
the winner, hidden unless `ylva skill list --with-duplicates` is requested.
Sharing a name alone does not make a source a duplicate. Content comparison includes
the complete instruction file and bounded resource fingerprints; see
[skill configuration](configuration.md#agent-skills) for comparison limits
and conservative handling of unavailable comparisons. Duplicates show only
their location, without root or discovery suffixes: the discovered path for an
alias of the winner's canonical file, otherwise the duplicate's canonical path.

```text
  Source:      ~/.agents/skills/example/SKILL.md
  Duplicate:   ~/.claude/skills/example/SKILL.md
```

Full source provenance remains in the catalog, not in the listing.
Rejected candidates produce stderr warnings, not usable
records. Empty discovery prints `No skills discovered.`. Empty/partial listings
still exit `0` when warnings occur; fatal initialization/output failures exit
`2`. This is the unfiltered discovery view, not an agent's callable catalog.
See [skill configuration](configuration.md#agent-skills).

## Engine selection

`ylva --profile work --engine fast --prompt 'Explain this code'` selects the explicit
`[engines.fast]` entry for a headless or TUI chat run. It uses the engine's complete resolved
connection, model, reasoning, context window, output limit and other settings, including ordinary
profile defaults. It does not construct an engine from a provider/model pair or accept implicit
connection or environment-discovered engines.

Engines saved from the TUI (`/models` → `[ Save… ]`, see
[features](./features.md#slash-commands)) are ordinary explicit `[engines.<name>]`
entries: a later launch can select them with `--engine`, once a changed workspace
profile has been re-trusted.

Selection happens after resolving the fresh, restored or explicitly requested
root agent type. Only that type's in-memory `engine` mapping changes; its
persona, tools and permissions, other types' mappings, engine definitions and
`default_engine` stay unchanged. No profile file is written. Existing subagent
sharing still applies, including subagents using the same agent-type mapping;
there is no new per-instance isolation. Explicit compaction and utility
engines stay fixed even if their name matches the chosen engine. Unset roles
retain their usual following/fallback rules.

The flag is value-taking and non-repeatable. Unknown, empty or whitespace-only
names exit `2` before provider requests or fresh/resumed/cloned session writes.
Normal named-engine validation, hydration and catalog advisories apply; no
extra blocking catalog fetch/check, model-absence gate or reasoning-reset
policy is introduced. An explicit `--engine` is retained in the shell-safe
resume hint; an unset flag is omitted.

## Models command

`ylva models` lists the model catalogs of the selected profile's provider
connections without starting a session, initializing a chat, or consuming
stdin. It loads the profile using normal workspace trust, `.env`, interpolation,
process-environment precedence, warning/strict-config and credential-supplementation
rules. Untrusted or changed workspace configuration is refused before provider
access, with no silent home fallback. With neither explicit engines nor
connections, normal environment discovery applies.

The command covers every connection, including those unused by explicit engines, independently of
chat engine selection. It queries each connection's catalog once with a 15-second total
catalog/enrichment budget per connection, applies allowlists (unless `--all`) and local model
scores, and prints, per connection, one line per model followed by an indented line of its details

Example output of `ylva models`:

```text
openrouter:
  ⚑ anthropic/claude-sonnet-4.5
      context: 1M  output: 64K  reasoning: low/*medium/high  score: 8.0
    openai/gpt-5-mini
      context: 400K  output: 128K  reasoning: low/*medium/high

local-ollama:
    qwen3:8b
      context: 128K  reasoning: unavailable
```

Each model line shows the `<model-id>` under its `<provider-connection>:` header; a `⚑` prefix marks
models in the connection's `favorite_models` list. Favorites come first in configured order;
unavailable favorites are hidden without changing preferences. Remaining rows and connection groups
sort deterministically without duplicates. `ylva models --all` skips each connection's
`allowed_models` filter and lists every model the provider advertises. `--only-favorites` lists only
models in a connection's `favorite_models` (connections without favorites are omitted).
`--only-engines` instead lists the profile's explicit `[engines.*]` entries by name, each followed
by an indented line with its connection, model and configured parameters (`context`, `output`,
`reasoning`, `temperature`), without querying any catalog; a `⚑` marks engines whose model is a
favorite, and with `--only-favorites` only those are listed. `--all` has no effect on
`--only-engines`. Plain model lines are indented to match, detail segments are separated by two
spaces, and groups have a blank separator. The detail segments mirror the `/models` picker: context
length, selectable reasoning efforts (the provider's default prefixed with `*`) (`unavailable` when
the catalog reports none), the model's `model-scores.toml` summary when one exists, and a capability
marker when the catalog evidence is unsupported, invalid, or conflicting. A connection whose catalog
reports no models prints a connection header followed by `no models reported`.

There is no provider filter. `--engine` is rejected, including before `models`;
selection flags cannot silently restrict a listing.
All external/configured text and diagnostics are terminal-safe single-line text
before intentional styling; sensitive credentials/endpoint details are not exposed.
Model names render in bold when colors are enabled.

Partial failures produce stderr warnings naming failed connections. The command
makes no profile, favorite or selection writes and opens no session. See
[`models` exit codes](#models-exit-codes).

See [configuration](configuration.md#top-level-profile-fields) for how provider
connections and their model policies are configured, and
[`/models`](features.md#slash-commands) for the in-session picker.

## Session commands

Session commands run before profile loading, workspace trust checks, or
model-provider initialization and do not read prompt input from stdin.

### Exporting sessions

`ylva session export [OPTIONS] <UUID>...` reads active or inactive transcripts
from the same project as `ylva session list`, including sessions shared by
linked git worktrees. It accepts explicit root or subagent UUIDs, not `--all`
or `--before`. Recorded subagents are included recursively by default.
`--no-subagents` exports only the explicit UUIDs; it does not filter out
parent-side calls or results. Repeated UUID arguments are deduplicated.

Export is read-only and does not take the session's writer lock. It warns on
stderr that exports of active sessions or subagents may be partial: each
snapshot includes only what was saved when that transcript was captured.
Parent and subagent snapshots may be taken at different times, and subagents
not yet recorded in the parent snapshot may be absent. The warning does not
mean Ylva detected an active session and does not change the exit status.

Set `session_id` to a UUID from the listing. For example:

```shell
ylva session export --no-subagents "$session_id"
ylva session export -f jsonl -o 'exports/{session_id}' --manifest manifest.json "$session_id"
ylva session export --no-subagents -f jsonl --raw -o recovery.jsonl "$session_id"
```

`-f`/`--format` accepts `md` (the default) or `jsonl`. By default both formats
are sanitized. Install a trusted local
[TruffleHog](https://github.com/trufflesecurity/trufflehog#installation)
executable separately. `trufflehog --version` should report its version, and
the executable must be on an absolute `PATH` entry and not writable by group
or others. Ylva checks the JSON stdin interface at startup, uses the same
executable throughout, disables verification, updates and ignore tags, and
treats scan errors as failures. Ylva never installs the scanner or falls back
to raw export. Review sanitized exports before sharing; no scanner can prove
that a transcript is free of secrets.

`--raw` skips scanning and redaction, needs no scanner, and warns on stderr.
Only raw JSONL copies the captured logical bytes exactly, including any
incomplete tail. Both Markdown modes omit typed media; sanitized formats
also omit known Base64 `write` and `read` payloads and previews, even when
they encode text. Markdown groups unambiguous call/result pairs and links
bundled parents and children. Its text may contain active HTML, links, or
remote images; use a trusted viewer with those features disabled.

`-o`/`--output PATH` determines the layout after discovery:

- A leading `~/` resolves under `$HOME`, even when quoted. This requires an
  absolute `HOME`.
- For one unique included UUID, omit `-o` for stdout or use `-o FILE`.
- For multiple included UUIDs, including unavailable children, `-o` is
  required. With one root, `-o DIR` names its bundle. With multiple roots,
  `DIR/session-1/`, `DIR/session-2/`, and so on follow the first appearance of
  each requested UUID.
- A path containing `{project_key}`, `{project_key_short}`, `{session_id}`,
  `{session_title}`, or `{format}` is a template for each root's bundle
  directory, even with one transcript. Quote the template to pass it literally
  to Ylva. `{format}` is `md` or `jsonl`. `{project_key_short}` is the first 16
  hexadecimal digits of `{project_key}`, the same 64-bit short form Ylva uses
  for hashed approval-log identifiers.
- `{session_title}` uses the root's title from the captured transcript, after
  redaction unless `--raw` is set. It uses up to 64 lowercase ASCII letters,
  digits and hyphens, replacing runs of other characters with one hyphen and
  trimming leading and trailing separators. Missing, withheld, and unusable
  titles become `untitled`. Use `-o 'exports/{session_title}-{session_id}'`
  to avoid collisions between equal slugs. Even sanitized title slugs can
  reveal private information in paths, stderr, and the manifest; `--raw`
  does not redact the title at all.
- Each bundle has `session.<format>` and available
  `subagent-<number>.<format>` files. Children are numbered breadth-first in
  parent-event order. Missing children reserve their numbers, and shared
  children get one copy per referring bundle.

`--manifest PATH` writes one [versioned metadata report](persistence.md#export-manifest-version-1)
for the entire invocation, not one per session. The report is always JSON,
regardless of `--format`. Choose a path outside all bundles. A leading `~/`
resolves under an absolute `$HOME`, even when quoted, but `--output`
placeholders are not expanded in `--manifest`. Ylva adds or replaces the
filename extension with `.json` before checking destinations. The report
contains paths, UUIDs and hashes, but no transcript content. Treat it as
sensitive. Diagnostics and publication reports go to stderr and abbreviate
paths under the user's home directory with `~`. Manifest paths are unchanged.

Ylva stages file exports privately, then checks the staged destinations and
the requested manifest before publishing any output. In stdout mode it checks
the manifest before writing payload bytes. Every actual bundle must be new or
empty. `--force` permits replacing only an unchanged standalone file or
manifest; it does not permit overwriting a nonempty bundle. Ylva resolves
parent directory aliases and rejects final symlinks, non-regular file
destinations, and paths inside the chat store. It creates private files and
missing directories and publishes each file separately. Late failures leave
earlier outputs and created directories in place. These checks cover only
paths opened by the exporter, not shell redirects or the global `--log-file`
path. Keep those disjoint from source and export paths.

See [`session` exit codes](#session-exit-codes).

After successful preflight Ylva attempts the manifest even if all transcripts
failed to stage or a later interruption stopped publication. An earlier
interruption produces no manifest. Stderr is authoritative for the manifest's
own outcome. An `uncertain` file may already exist, and a failed stdout write
may leave a partial payload. File publication is not a transaction and does
not protect against every race with external writers.

See [export snapshots](persistence.md#session-export-snapshots) for source
guarantees and the JSONL record format.

#### Markdown export examples

The [parent](../tests/fixtures/session-export/session.md.txt) and
[subagent](../tests/fixtures/session-export/subagent-1.md.txt) samples are
the exact Markdown output tested against the
[source transcripts](../tests/fixtures/session-export/transcripts.json).
The `.txt` suffix preserves the exported Markdown as test data, including
repeated role headings. In a real bundle the files are named `session.md`
and `subagent-1.md`.

The [Markdown pseudotemplate](export-session-markdown-template.md) documents
the renderer's layout; it is not a runtime configuration file.

### Listing and maintenance

`ylva session list [--include-subagents] [--format <text|json>]` lists every session for the
canonicalized launch directory as
`<timestamp> <session-id> [turns: N, tools: M[, live]] <title>`. The timestamp is last-use
time: the latest persisted event timestamp, with creation time as the baseline when no later
timestamp exists. Resuming records a new startup event; committing messages and other timestamped
activity advances last use. Listing, title rewrites, source cloning, and maintenance do not advance
it. Titles are rendered on one safe line. By default only roots are shown, least recently used
first.

`turns` is the session's active input (see `user_turns` in [JSON output](#json-output)) and `tools`
the total number of tool calls; a session without activity prints `[turns: 0, tools: 0]`. Values
equal the JSON `user_turns` and the sum of `tool_call_counts` (see [JSON output](#json-output)): a
root row rolls up tool calls over itself and all its subagents, also without `--include-subagents`,
while every non-root row reports only its own calls, so summing all rows double-counts subagent
calls. The per-tool breakdown is available in JSON and the `/session` popup.

On Unix, the stats field ends with `, live` if an exclusive session lock was held when
checked. This means the session can be open and idle, not necessarily generating
a response. The marker also applies to subagents shown with `--include-subagents`.

With `--include-subagents`, subagents appear immediately below their stored
parent, with a `+` marker after the timestamp and two additional spaces per deeper
nesting level:

```text
<last-used-at> <root-uuid> [turns: 3, tools: 9] Root title
<last-used-at> + <subagent-uuid> [turns: 1, tools: 4] Subagent title
<last-used-at>   + <nested-subagent-uuid> [turns: 1, tools: 2] Nested title
```

Roots and siblings are ordered by last use, oldest first, with UUID tie-breakers. This is a
parent-grouped listing, not a globally chronological timeline. Subagents with
missing or unreadable parents remain visible with `[parent unavailable: <uuid>]` after the title.
Parent cycles produce warnings without hiding sessions. Grouping follows the
stored parent identity; shared subagent transcripts are not duplicated under clones.

#### JSON output

`--format json` (default `text`) writes one JSON array to stdout, one object per
session, in exactly the order and set the text mode prints for the same flags
(empty inventory: `[]`). The array is flat; hierarchy is expressed by
`parent_session_id` and `depth`. Warnings and diagnostics stay on stderr and
the exit code does not depend on the format (see
[session exit codes](#session-exit-codes)).

| Field | Type | Meaning |
| --- | --- | --- |
| `session_id` | string | Session UUID |
| `title` | string | Title on one safe line; may be empty |
| `last_used_at` | string | RFC 3339 last use, as printed by text mode |
| `created_at` | string | RFC 3339 creation time |
| `has_messages` | boolean | Whether the session has committed messages |
| `parent_session_id` | string or `null` | Stored parent UUID; `null` for roots |
| `depth` | integer | `0` for roots, `1` and deeper for subagents |
| `live` | boolean or `null` | Writer lock held; `null` where the lock cannot be checked (non-Unix or check error, which also warns on stderr) |
| `parent_unavailable` | boolean | `true` only when the parent session is missing or unreadable; parent cycles only warn on stderr |
| `user_turns` | integer | The session's own active input: user messages, and for subagents also parent messages and replies to a waiting `message_parent`; hidden harness notices are not counted; `0` without messages |
| `tool_call_counts` | object | Tool name to call count, alphabetical keys, `{}` when none |

`tool_call_counts` of a root session (`parent_session_id` `null`) is rolled up
over itself and all its subagents, also without `--include-subagents`, matching
the `/session` popup. Every non-root row reports only its own calls, so summing
all rows double-counts subagent calls.

Conventions: `snake_case` names, RFC 3339 timestamps, explicit `null` rather
than omitted fields. Changes are additive only and there is no schema version
field, so consumers must ignore unknown fields.

Listing is read-only, includes active sessions, and reports unreadable entries
on stderr. Session commands do not load provider configuration, read piped prompts,
or start a conversation.

`ylva session delete`, `ylva session compress`, and `ylva session decompress`
require exactly one selector: one or more positional UUIDs, `--before <date>`,
`--all`, or `--untitled` (delete only). Selectors act on the current project's
sessions, which includes those launched from other git worktrees of the same
repository. Examples:

```shell
ylva session delete <uuid> <uuid> --dry-run
ylva session delete --before 2026-01-01
ylva session delete --untitled --dry-run
ylva session compress --all
ylva session decompress --before 2026-01-01T12:00:00+02:00
```

Date-only input means UTC midnight; timestamps require an RFC 3339 offset.
Leap-second handling is described in [persistence](persistence.md#listing-sessions).
Selection compares last-use times strictly before that instant, not session
creation times. Last use is revalidated under the identity lock: a session/group
used again after discovery is skipped if it no longer qualifies. There is no
recent-session limit or cross-project option. Bulk compression/decompression
includes subagent transcripts; bulk deletion selects roots and unshared
descendants. Shared descendants referenced by surviving roots/clones are kept
and reported, and explicit deletion of a referenced subagent is refused.
`--untitled` applies to plain and archived root sessions with a missing, empty,
or whitespace-only title. Ylva checks the title again under the identity lock
and skips the deletion group if a selected root has acquired a title.

`--dry-run` previews the selected operation without changing files, directories,
or creating locks. Deletion prints one `would delete <uuid>` line per selected
session, including descendants. Compression/decompression previews list selected
sessions as `would compress <uuid>` or `would uncompress <uuid>`, respectively,
without listing storage files. Active writers are refused even in previews. Without
`--dry-run`, a valid selector executes; no `--yes` flag is required. Unknown
explicit IDs fail before any target changes. Independent targets/groups
continue after runtime failures with diagnostics on stderr. See
[`session` exit codes](#session-exit-codes). No-ops print
`already compressed <uuid>` or `already uncompressed <uuid>`,
including in previews.

Normal maintenance prints one `deleted <uuid>`, `compressed <uuid>`, or
`decompressed <uuid>` line per changed session, including deleted descendants.
Neither maintenance nor its preview lists storage files.
Retained-descendant notices and errors remain visible; file-level errors identify
the affected path.

You do not need to close every Ylva session in the project. Other sessions may
remain open while maintenance processes unlocked targets. To maintain an open
target, close that session first; a locked root also blocks deletion of its
descendant group.

Logging flags work before or after session subcommands, without loading provider
configuration. Optional logfile logging never replaces console diagnostics.
For locking, archive recovery and platform constraints, see
[persistence](persistence.md#manual-maintenance-and-archive-recovery).

## Profile commands

A profile directory holding only `grants.toml` is listed with `(grants only)`;
`profile delete` and its dry run mention that `grants.toml` is removed too.

`ylva profile` manages profile directories. Like `init` and `session`, it runs
before any profile is loaded and never starts a session. Without `--workspace`
it acts on `profiles/` under `YLVA_HOME` (or `${HOME}/.ylva`); with
`--workspace` it acts on `<workspace-root>/.ylva/profiles/`. `--workspace`
without a discovered workspace root exits `2`. Unlike `init --workspace`, it
does not fall back to the current directory. Profile names follow the
`--profile` name rule.

`profile list` without `--workspace` merges both locations: when the current
directory is inside a workspace, that workspace's profiles come first, then the
Ylva home's. Only `list` merges; `create`, `edit`, `delete`, and `shims` keep
the home-by-default behavior above.

```shell
ylva profile list
ylva profile create work --shim-name office
ylva profile edit work
ylva profile delete work --dry-run
ylva profile shims --workspace
```

- `list` prints one line per profile directory as `<name>  <directory>`, followed
  by any marks. Rows are grouped by scope: the workspace's rows first, then the
  home's, with a blank line between the groups. Names are sorted within each group.
  Names and directories are padded into aligned columns separated by two spaces,
  with no header. A directory
  under `$HOME` is shown with a leading `~` (for example `~/.ylva/profiles/work`),
  and so is the `No profiles in <directory>` line. Marks:
  - `(shadowed by workspace)` marks a home profile whose name the current
    workspace also defines. Ylva loads the workspace profile in that case, so
    the home row is inactive. It appears only in the merged view, and only when
    the current directory is inside a workspace.
  - `(implicit default)` marks the `default` row, the profile used when no
    `--profile` flag is given. It appears only when `profiles/default/` exists,
    because the built-in default needs no directory.
  - `(no config.toml)` when `config.toml` is missing.
  - `(invalid name)` for a directory whose name fails the name rule.
  - `(invalid config)` when `config.toml` cannot be read or does not parse as TOML.

  Each mark is its own parenthesized tag, with `(implicit default)` first.
  `list` is read-only and exits `0` for all marks.
- `create <name>` seeds `config.toml` and `.env` with the same starters that
  `init` writes for `default`. If either file exists, it exits `2` and changes
  nothing, unless `--force` is given; `--force` overwrites only those two files.
  With `--workspace`, a missing `.ylva/.gitignore` is seeded too; an existing one
  is never overwritten, but any of its missing `.env`, `.envrc`, and `chats/`
  entries are appended. `--shim-name <shim-name>` sets the profile's shim name
  (see [shims](#shims)). After the `Shim <path>` line, it prints the same PATH
  hint as `shims`. Add the shims directory to `PATH` as that hint shows; for
  per-workspace setup, see
  [configuration](configuration.md#managing-profiles-and-shims).
- `delete <name>` removes `profiles/<name>/` and everything in it, with no
  prompt and no `--yes`, as `session delete` does. It prints
  `Deleted profile "<name>" at <directory>`. `--dry-run` prints
  `would delete "<name>" at <directory>` and changes nothing. A missing profile, or a target
  `config.toml` that cannot be read or parsed, exits `2` with nothing removed.
  `delete default` is allowed; the implicit default then falls back to the
  built-in default.
- `edit <name>` opens `profiles/<name>/config.toml` in `$VISUAL`, then
  `$EDITOR`; blank values count as unset. It exits `2` when the profile or its
  `config.toml` is missing (run `create` first) and when neither variable is
  set. The editor value is evaluated by `sh -c` (shell quoting, arguments and
  expansions apply, as for `git`), so `code --wait` works; the profile file path
  is passed as a separate argument and never re-parsed.
  A non-zero editor exit returns `1`. After a successful edit, the scope's
  shims are reconciled. Scope-wide configuration validation for reconciliation
  happens after the editor runs. Editor changes persist even if subsequent
  validation or shim reconciliation fails; Ylva does not roll them back.
- `shims [--workspace]` reconciles the scope's shims (see below), then prints
  one aligned `<profile>  <path>` row per shim, followed by a PATH hint. Add the
  shims directory to `PATH` as that hint shows; for per-workspace setup,
  see [configuration](configuration.md#managing-profiles-and-shims).

On non-Unix platforms, `profile shims` is unavailable, and `create`, `edit`, and
`delete` skip shim work. See [`profile` exit codes](#profile-exit-codes).

### Shims

Each non-default profile with a `config.toml` gets a shim: a POSIX `sh` script that runs
`ylva --profile '<name>' "$@"`, so `ylva-work --help` behaves like
`ylva --profile work --help`. Home shims go in `$YLVA_HOME/shims/`; workspace
shims go in `<workspace-root>/.ylva/shims/`. A shim is named `ylva-<name>`
unless the profile sets a top-level `shim_name` key in `config.toml`, before
any `[table]`, which replaces the whole file name. `create --shim-name` writes
that key for you. A shim name must pass the profile name rule and must not be
`ylva`.
Profile `default` gets no shim, so a `shim_name` in `default` is an error.
A home profile and a workspace profile with the same name are not refused
or renamed, `PATH` order decides which shim runs.

A shim sets no environment. A home shim runs `ylva` with the `YLVA_HOME` of the
shell that launched it, so it stores chats where plain `ylva --profile <name>`
does in that shell. Export `YLVA_HOME` before running a shim to use another Ylva
home. A workspace shim `cd`s to the workspace root first.

`create`, `edit` (after a successful editor run), `delete`, and `shims`
reconcile their scope. Each claimed shim is written, and every other regular
file in the shims directory is removed. Subdirectories are never touched, and
symlinked shims are not supported. Ylva owns the shims directory, so keep other
files out of it. `list` and `--dry-run` never reconcile.

Shim reconciliation plans every shim write and removal before applying them.
Planning exits `2` without writing or removing shims when two profiles in one
scope claim the same shim name, when any in-scope `config.toml` is unreadable
or invalid, or when any in-scope `shim_name` is invalid. The whole scope is
checked, so a broken config in another profile also blocks reconciliation.
`create` and `delete` perform this check before changing profile files;
`edit` runs the editor first and retains its changes even when this check fails.
The planning guarantee is not a rollback guarantee for editor changes or for
I/O failures while applying an accepted shim plan.

`profile shims` first reports any shims it removed. It then lists the shims in
scope, one row each, with the profile name first and the shim path after it.
Names are padded into a column, as in `list`, and there is no header. The PATH
hint follows, as `#` comment lines so it can be pasted without changing `PATH`
by accident. It starts with `# Update your PATH to use shims:`, then
`# export PATH="<directory>:$PATH"`, single-quoting the directory when it
contains shell-special characters. The last line states whether the shims
directory is on `PATH`: `# <directory> is already on PATH` or
`# <directory> is not on PATH`. A directory under `$HOME` is shown as `~/<rest>`,
and its export line is `# export PATH=~/<rest>:"$PATH"`: the unquoted `~` lets
the shell expand it, and only `<rest>` is quoted when needed. With no shims in
scope, it prints `No shims in <directory>` and no PATH hint. For per-workspace
`PATH` setup, see
[configuration](configuration.md#managing-profiles-and-shims).

## Trust command

`ylva [--profile <profile>] trust [--revoke]` approves the current workspace's
profile configuration (`.ylva/profiles/<profile>/config.toml`, `.env` and
`grants.toml`, plus `.ylva/agents/**`) and lists the covered files. Before
recording trust, it validates a present grants file, including its semantic
rules; invalid or unreadable grants cause the command to fail without recording
a new approval. Fix the file and retry. `--no-workspace-grants` does not bypass
this validation or remove grants from trust coverage. Until approved, and after
an effective content change or a grant-semantics revision change, Ylva refuses
to start in the workspace. `ylva grants` explains the current grant rules without
loading a profile or trusting a workspace. `--revoke` withdraws the approval,
even if the grants file is invalid. The command needs a discovered workspace
root and does not load a profile. See [workspace trust](configuration.md#workspace-trust).

## Connect commands

`ylva [--profile <profile>] connect <provider> [--name <name>] [--workspace]`
adds a provider connection to the selected profile and stores its secret for you.
`<provider>` is `copilot`, `edenai`, `ollama` or `openrouter`.

Every action

- adds `[provider_connections.<name>]` to the profile's `config.toml`,
  keeping its other content. The name defaults to the provider name; an
  existing table of that name is an error.
- stores the secret in the profile's `.env` (owner-only) and references it as
  `api_key = "${<variable>}"`. The variable is `COPILOT_GITHUB_TOKEN`,
  `OLLAMA_API_KEY`, `OPENROUTER_API_KEY` or `EDENAI_API_KEY` for the default name, which the
  environment auto-detection also reads, and `<VARIABLE>_<NAME>`
  (upper-cased, other characters replaced by `_`) when `--name` is given. The
  default variable is refreshed on re-run; a named variable that already
  exists is an error.

The profile comes from the top-level `--profile` flag, which must precede the
subcommand (`ylva --profile work connect copilot`); the default profile is
used otherwise. It must already exist (`ylva init` or `ylva profile create`).
`--workspace` selects that profile in the current workspace
(`<workspace>/.ylva/profiles`, found as for `ylva profile --workspace`)
instead of the Ylva home's, e.g. `ylva --profile work connect copilot
--workspace`; it must have been created with `ylva profile create --workspace`.
When a secret is stored there, the workspace `.gitignore` is seeded so `.env`
stays out of version control. Secrets are never printed.

- `ylva connect copilot` logs in with the OAuth device flow: it prints a
  verification URL and a user code and waits for authorization (ctrl-c
  cancels). The stored secret is the GitHub token; no `api_base_url` is
  written.
- `ylva connect edenai`, `ylva connect ollama` and `ylva connect openrouter`
  ask for the base URL (default `https://api.edenai.run`,
  `http://localhost:11434` and `https://openrouter.ai`, written as
  `api_base_url`) and the API key (input hidden; piped stdin is read as one
  line per answer). The key is optional for Ollama and required for
  OpenRouter and EdenAI. Without a key no `.env` entry and no `api_key` are written.
- Re-running for an existing connection name is refused (also before the
  login) when `config.toml` already defines it or, for a named connection,
  `.env` already defines its variable. `--force` replaces the connection and
  overwrites its variables, e.g. to refresh an expired Copilot token with
  `ylva connect copilot --force`.
- `--force` keeps the replaced connection's `favorite_models` and `allowed_models`
  (see [Favorite and allowed models](./configuration.md#favorite-and-allowed-models))
  when its `provider` is the same kind as the one being connected: both keys
  are retained verbatim from the raw `config.toml`, including order, comments,
  formatting and `${...}` references; only the keys connect writes
  (`provider`, `api_base_url`, `api_key`) are replaced. The command is
  rejected, before any prompt or login and without changing `config.toml` or
  `.env`, when
  - the existing connection has another provider kind and carries either
    list: the restrictions cannot be carried over, so remove or move them
    first (or pick another `--name`); an allowlist is never dropped silently;
  - a retained list is not an array of strings, `allowed_models` is empty or
    has a malformed pattern, or a retained favorite is not permitted by the
    retained `allowed_models`. Entries containing `${...}` cannot be checked
    because their value depends on the runtime environment.

## Resuming a session

Launches start a fresh session unless `--conversation-id` or `--clone` is supplied.

On exit — with any code in the [exit-code table](#exit-codes), as long as a
session was persisted — Ylva prints the session id and a ready-to-paste
command to stderr:

```text
Session: dbe9a693-d709-4670-89cd-6162e6ae3e11
Title:   Example session title
Resume with: ylva --conversation-id dbe9a693-d709-4670-89cd-6162e6ae3e11
```

The title line is omitted while untitled. The hint identifies the session active
at shutdown, including a replacement created by `/clear`; printing it does not
start or wait for a new title-generation request.

A resume also restores the root agent type the session last stored; an
explicit `--agent <type>` on the resume wins instead and is persisted as the
session's latest selection, while sessions written before agent-type metadata
existed continue as `default`.

When the run used an explicit `--profile <name>`, the hint includes it too
(`--profile <name>` is otherwise omitted, since the implicit default profile
needs no flag to resume with the same configuration). Under the approved
engine-selection target, an explicit `--engine <name>` is also retained with
shell-safe quoting; it selects that engine's current profile configuration on
resume, not a frozen copy of its settings. An unset flag is omitted, not inferred
from session history or later `/models` choices. See
`docs/persistence.md` for how `--conversation-id` re-attaches the session
file, and `--clone` starts a copy of it instead.

For resume or clone within a running TUI, see
[`/session`](features.md#slash-commands).

## Prompt resolution

The initial user turn (`--prompt`) is resolved by precedence:

1. `--prompt <text>`
2. piped stdin read to EOF — only when stdin is **not** a terminal (something
   is piped in)

In the TUI, an initial turn that is a [slash command](features.md) (e.g.
`--prompt '/models'`) runs the command instead of being sent to the model.
The CLI has no slash commands, so there the text always goes to the model.

## Environment variables

`YLVA_NO_VERSION_CHECK=1` (any non-empty value except `0`) disables the daily
[release check](features.md#new-release-hint) and its hint in the TUI and in
`--version`. It wins over `enabled` in `~/.ylva/version-check.toml`.

Provider environments are loaded from the selected profile's optional
`.env` file (`~/.ylva/profiles/<profile>/.env`) and from the process
environment. An already-exported process variable takes precedence. In the
[container runtime](./docker.md) the mounted profile `.env` supplies exactly
this file-based source; do not duplicate its values via Docker `--env-file` or
`-e`, since exported variables would take precedence over the mounted profile
and any child process Ylva spawns in the container (for example `bash` tool
executions) would inherit those exported secrets unchanged. TOML
string values may reference the merged environment as `${ENV_VAR}`; a
missing reference is a startup error. Named
`[provider_connections.<name>]` tables are constructed independently, even
when they share the same implementation. `/models` queries every named
connection and displays connection-qualified model choices. When no explicit
engines or provider connections are configured, the supported environment
providers are discovered instead. When none is configured either, an ordinary
conversation (TUI or headless) does not start: Ylva prints setup guidance
pointing to `ylva connect <provider>` and the profile
configuration, and exits with code 2 (usage or startup error). There is no
implicit mock provider. Help, version, and the `profile`, `connect`, `init`,
`trust` and `session` commands do not need a provider.

In the TUI, `/models` presents named-engine shortcuts before raw catalog
choices. Shortcuts activate the exact current Engine runtime; raw catalog
choices retain provider-connection routing. The picker previews how each
selection affects the conversation's summarizer.

| Variable | Default | Description |
| --- | --- | --- |
| `OLLAMA_BASE_URL` | — | Origin of the Ollama server (for example, `http://localhost:11434`). The provider derives its `/v1` chat and native `/api` model endpoints. A non-empty value configures the Ollama backend. |
| `OLLAMA_MODEL` | `gemma4:e4b-mlx` | Ollama model. |
| `OLLAMA_API_KEY` | — | Optional Ollama API key. |
| `OPENROUTER_BASE_URL` | `https://openrouter.ai` | OpenRouter origin. The provider derives `/api/v1` for chat and model discovery. Unlike Ollama, OpenRouter is a single hosted service, so this has a working default and never has to be set manually. |
| `OPENROUTER_MODEL` | `deepseek/deepseek-v4-flash-0731` | OpenRouter model. |
| `OPENROUTER_API_KEY` | — | OpenRouter API key. Setting `OPENROUTER_API_KEY` (or `OPENROUTER_MODEL`) alone is enough to configure OpenRouter — `OPENROUTER_BASE_URL` does not need to be exported. |
| `EDENAI_BASE_URL` | `https://api.edenai.run` | EdenAI origin. The provider derives `/v3` for chat and model discovery. Like OpenRouter, a single hosted service, so the default rarely needs changing. |
| `EDENAI_MODEL` | `openai/gpt-latest` | EdenAI model. |
| `EDENAI_API_KEY` | — | EdenAI API key. Setting `EDENAI_API_KEY` (or `EDENAI_MODEL`, `EDENAI_BASE_URL`) alone is enough to configure EdenAI. |
| `COPILOT_GITHUB_TOKEN` | — | Long-lived GitHub OAuth (`ghu_…`) token for Copilot. A non-empty value auto-detects a `copilot` connection. `GH_TOKEN` is never read. |
| `COPILOT_MODEL` | `gpt-4o` | Model for the auto-detected Copilot connection. |

For explicit provider connections, `api_key` values in `config.toml` remain
authoritative. When omitted, `OLLAMA_API_KEY`, `OPENROUTER_API_KEY`, `EDENAI_API_KEY` or
`COPILOT_GITHUB_TOKEN` fills the connection based on its `provider`
implementation kind. API keys and expanded environment values are never written to logs.

### Paths

| Variable | Default | Description |
| --- | --- | --- |
| `YLVA_HOME` | `${HOME}/.ylva` | Ylva's home directly (chat store `chats/` and profiles `profiles/`). Set it to redirect Ylva's own state. See [persistence](./persistence.md#relocating-the-ylva-home-with-ylva_home). |

### Debug

| Variable | Default | Description |
| --- | --- | --- |
| `YLVA_REQUEST_DUMP_PATH` | — | When set, every outbound HTTP request is dumped, including model catalogs, Ollama metadata, chat/SSE, and web search. Request and response files share a timestamp and per-request id. A relative directory is resolved against the process working directory. Removed from the environment of every `bash` tool child. |
| `YLVA_TOKEN_USAGE_DUMP_PATH` | — | When set, append one metadata-only JSONL record per model request to this file. Records pair the pre-send `cl100k_base` estimate of the serialized Chat Completions body with provider-reported input usage for that request when present. Each record includes its UTC request timestamp and session ID when associated with a persisted session (`null` for standalone utility requests). A relative path is resolved against the process working directory. No conversation content, credentials, or request payload is written. This is diagnostic data, not billed usage, and is independent of `YLVA_REQUEST_DUMP_PATH` and session persistence. Removed from the environment of every `bash` tool child. |
| `YLVA_RUN_REPORT_PATH` | — | When set, Ylva keeps one JSON file up to date with the live state of the current chat run (headless or TUI): at startup, after every completed model request and at exit. A relative path is resolved against the process working directory at startup. Removed from the environment of every `bash` tool child. See [Run report](#run-report-ylva_run_report_path). |

#### Token usage dump (`YLVA_TOKEN_USAGE_DUMP_PATH`)

`YLVA_TOKEN_USAGE_DUMP_PATH` names a single append-only JSONL file. Each record
contains a request correlation ID, UTC timestamp, nullable session ID, provider
implementation and connection, model, local estimated input-token count and
estimate source, and nullable `reported_input_tokens`/`reported_source` fields.
OpenAI-compatible streams request usage and recognize `usage.prompt_tokens` or
`usage.input_tokens`; provider support varies, so a missing or interrupted observation
is `null`, never zero.
The local estimate tokenizes the exact serialized request JSON with
`cl100k_base`; it is a consistent comparison baseline, not a prediction of the
provider's model-native token count.

#### Run report (`YLVA_RUN_REPORT_PATH`)

With the variable unset nothing is written. With it set, the file is rewritten
atomically (temporary file in the same directory, then `rename`, so a reader
never sees a partial file) once the session store opened (`exit_code: null`),
after every completed model request (root, subagent, compaction and title
requests) and at exit. Only chat runs write it, never `ylva session`,
`profile` or other subcommands. Write failures are logged and ignored; they
never fail a run. A hard kill (`SIGKILL`) leaves `exit_code: null`; SIGINT and
SIGTERM still produce the final write.

The report is a flat JSON object. Consumers must ignore unknown fields; fields
are only ever added.

| Field | Meaning |
| --- | --- |
| `session_id` | Session the run appends to. |
| `started_at`, `updated_at` | RFC 3339 UTC timestamps. |
| `exit_code` | `null` while running, then the process exit code (see [Exit codes](#exit-codes)). |
| `turns` | Completed model responses, run-wide (subagents included). |
| `tool_calls` | All tool calls that reached an outcome, run-wide (subagents included): the sum of the next three. |
| `tool_calls_completed`, `tool_calls_failed`, `tool_calls_denied` | Calls that returned a result; calls that errored, timed out or were cancelled; calls that were never executed because the user, a policy or the batch limits refused them. |
| `tool_calls_by_name` | Object keyed by tool name (empty until a call ends), each value `{total, completed, failed, denied}`. |
| `estimated_input_tokens` | Sum of the local `cl100k_base` request estimates, run-wide. |
| `reported_input_tokens`, `reported_output_tokens`, `reported_reasoning_tokens` | Sums of provider-reported prompt/input, completion (reasoning included) and reasoning tokens. Each is `null` until some request reports it, never zero. |
| `board` | Final shared board of the root agent: `{revision, total_bytes, entries: [{key, text, author, revision, updated_at, status, claimant?}]}`. Omitted when the run has no board. |
| `costs` | Array of `{amount, currency}` per currency. Omitted until a request reports a cost: absence means unknown, not free. |

In headless runs every board change is also printed as a `[board] <author> <key> r<revision>`
line (see the [styleguide](./styleguide.md#cli)).

A report with `exit_code: null` and an old `updated_at` belongs to a run that
was killed. Costs of `bash` children (for example a nested `ylva`) are not
metered, which is why the variable is removed from their environment.

#### HTTP request and response dumps (`YLVA_REQUEST_DUMP_PATH`)

`YLVA_REQUEST_DUMP_PATH` is a path template: the directory and filename stem are
extracted and the request is written as
`<stem>_<timestamp>_<dump_id>_request.jsonl`. Its first line contains the
request's `scheme`/`host`/`path`/`query`/`headers`; `Authorization`, `Cookie`,
and API-key-style header values are redacted as `<REDACTED>`, and so is every
header whose name ends in `-token` (matched case-insensitively — this covers
Brave's `X-Subscription-Token`). Its second line is
the compact JSON request body, or `null` for a request without a body. Base64
tool-result payloads and inline image/file data are replaced with stable
redaction markers while roles, IDs, media types, filenames, and other safe
metadata remain. Client-level default headers, such as Ylva's `User-Agent`, are
not included in the header projection. The live request is not changed. The
dump keeps the raw `query` string (unlike logs and error messages, which redact
query values), so treat dump files as sensitive.

The paired response is written as
`<stem>_<timestamp>_<dump_id>_response.<extension>`. The extension and file
contents follow the response `Content-Type`: `text/event-stream` uses `.jsonl`
with one line per SSE `data:` payload, `application/json` uses `.json` with the
original buffered bytes, `text/html` uses `.html`, `text/plain` uses `.txt`,
and common XML, JavaScript, image, and PDF types use their corresponding
extensions. Unknown buffered types use `.bin`. Buffered responses are written
as their original bytes rather than JSON-encoded strings. Transport failures
without response headers use `.jsonl` and are recorded as `[transport] ...`
markers.

A request that is dropped before its response completes (an outer timeout or a
cancellation) appends `[failure] abandoned after N ms ...` to the same response
file and logs a `warn` with the redacted URL, operation and `dump_id`; the warning
is also logged when dumps are disabled. The Copilot sign-in requests (device code,
access token, session-token exchange) are dumped with their response bodies
omitted (`[redacted] HTTP <status> response body omitted`), and the device code
in the access-token request body is replaced by `[redacted]`. The release check
is dumped like any other request.

### Set for `bash` tool calls

Ylva sets these in the environment of every `bash` tool call. It never reads them.

| Variable | Description |
| --- | --- |
| `YLVA_SESSION_ID` | Session ID of the conversation that issued the call: the root conversation's current session (it follows `/clear` and session switches) or, in a subagent, that subagent's own session ID (its run ID). |

Any value inherited from an outer process is replaced or removed, so a nested
`ylva` never sees its parent's ID. `YLVA_RUN_REPORT_PATH` is removed from these
calls, so a nested `ylva` cannot overwrite the outer
[run report](#run-report-ylva_run_report_path).
