# Tool reference

## Tools to be used by models

The following tools can be used by AI models during a conversation turn, subject
to each agent's configured capabilities and tool permissions.

Approval rules are heuristics, not enforced isolation or proof of read-only
execution: they do not pin executables, scope Bash operand paths, or prevent
secret reads and exfiltration. See the
[tool-approval policy](./configuration.md#sandbox-tool-approval-rules) for
rules, precedence and grants.

For direct parent–subagent communication, see
[inter-agent communication](./features.md#inter-agent-communication). Direct
messages and the shared board have distinct roles: messages travel between a
parent and its direct subagents; the board shares notes across agents in a run.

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
process (including any child processes it spawned) is killed. In the TUI a running
`bash` call can also be aborted by the user after confirmation, optionally with
a typed reason. The model then receives `Tool 'bash' was aborted by the user.`
(or the same headline followed by `: <reason>`), plus any output gathered before
cancellation under `Output (truncated):`; the bubble labels that output
`Partial output`. Only the aborted call is cancelled, and the remaining batch
continues. See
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
[configuration](./configuration.md#sandbox-tool-approval-rules)). Requires user approval
before execution unless a `[tools.web_fetch]` `network_request` rule or
`--auto-approve-web-fetch` states a verdict.

### `load_skill`

Load the complete instructions for an exact name from the agent's advertised
skill catalog; `name` is not a path. Relative references resolve against the
returned source directory. Loading does not load sidecars, execute scripts, or
grant permissions. See [Agent Skills](./configuration.md#agent-skills) for
discovery, access control and approval policy.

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
keys are 1–128 case-sensitive ASCII letters, digits, `_` or `.`. It is persisted as `board_write` /
`board_delete` events in the root transcript and restored on resume; entries still `in_progress`
are reopened after resume with a notice.

- `board_write` takes `key`, `text` and `mode` (`set` default, `append`, `set_if_absent`, `delete`).
  `append` joins the new text to non-empty existing text with a blank line (no extra newlines if
  the entry already ends with one), so Markdown paragraphs stay separate.
  `set_if_absent` is the atomic key claim: the loser is told the holder. Setting `status` to
  `in_progress` on an open entry claims it; any agent, the root agent included, can claim, and a
  held claim is refused naming the claimant. Status may be `open` (also reopens an entry),
  `in_progress`, `done` or `failed`. Only the claimant or the root agent may change an
  in-progress entry until its claimant's run ends. `text` is required for `set`, `append` and
  `set_if_absent`, except `set` may omit it for a status-only change; `delete` ignores it.
  Refusals (invalid key, byte limit, entry cap, total cap, key already held) are tool errors.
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
  not paced. In the TUI a running `board_wait` call can be aborted by the user after confirmation,
  optionally with a reason; the model receives an `aborted by user` tool error and the rest of the
  batch continues. It has no partial output to preserve.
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
[Subagent delegation](./features.md#subagent-delegation).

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
