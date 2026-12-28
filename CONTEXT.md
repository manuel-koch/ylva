# Ylva Domain Language

Ylva is an agent-harness for model-driven conversations, controlled tools, and
delegated work. This glossary defines the canonical terms for that domain.

## Workspace and configuration

**Launch directory**:
The directory Ylva was started from, canonicalized (symlinks resolved).
It is the sandbox root and the default workspace root.
_Avoid_: cwd, working directory, git root

**Project key**:
The hash grouping persisted sessions into one project. It derives from the
launch directory, except inside a linked git worktree, where it derives from
the equivalent path in the main worktree so worktrees of one repository share
sessions. Workspace trust and the sandbox stay per launch directory.
_Avoid_: session group, repository id

**Workspace root**:
The top-level directory that defines the active workspace for a Ylva run.
It is identified by the nearest workspace marker, or defaults to the launch
directory when no marker exists. Workspace-local configuration is scoped to
the marked workspace when present.
_Avoid_: project root, repository root

**Sandbox root**:
The canonicalized launch directory anchoring relative tool paths and
filesystem-device comparisons. It may be below the workspace root or exist
at the same path; without a workspace marker, both roots are the launch directory.
Hidden-path checks are independent of either boundary.

**Ylva home**:
The per-user Ylva home that contains user-level configuration and persisted
history.
_Avoid_: home root

**Model score**:
A user-supplied rating of a model, read from `model-scores.toml` in the Ylva home and
shown in the `/models` picker. It is a unitless, higher-is-better number chosen by the
user, not a measurement.
_Avoid_: benchmark, rank, rating source

**Configuration layer**:
A scope at which Ylva provides a configuration resource: workspace, Ylva home,
or built-in.

**Built-in default**:
A code-owned fallback used when no workspace or Ylva home configuration
supplies a value.

**Trusted instruction file**:
An `AGENTS.md` or `CLAUDE.md` whose content is appended to the global baseline
of the system prompt. Which file names are trusted, where they are discovered,
and how they are composed is code-owned; arbitrary Markdown is never loaded.
_Avoid_: agents file, conventions file

**Status popup**:
The modal opened by `/status` showing the viewed agent's engine, agent type
and context breakdown.

**Context breakdown**:
Estimated token usage of a Context grouped by origin (system prompt parts,
tool schemas, compaction summary, user, assistant, tool calls). Advisory
estimates, shown as percentages of the effective context window.

**Prompt origin**:
The source of a system prompt section (soul layer, instruction safety
preamble, instruction file, agent persona, skill advertisement), identified by
a sentinel label rather than an absolute path.

**Profile**:
A named configuration that selects engines and supplies settings for agents.

**Agent type**:
A named specialization describing an agent's persona, tools, delegation
ability, and execution settings.

**Root agent type selection**:
The agent type a root conversation runs as: an explicit `--agent` wins, a
resume otherwise continues with the type the session last stored, and a fresh
session starts as `default`.
_Avoid_: active agent, chosen persona

**Tool-use iteration limit**:
The per-agent-type cap (`max_tool_iterations`) on consecutive tool-use rounds
a single turn may spend; it defaults to 50 for root and subagent loops and a
value of zero is rejected.
_Avoid_: tool loop cap, max iterations

**Compaction prompt**:
The instruction framing a compaction summary request, resolved from
`COMPACTION.md` like the global SOUL (workspace, Ylva home, built-in) and
supplied to the compact engine.
_Avoid_: summary system prompt

## Agent identity and execution

**Global SOUL**:
The shared Ylva identity and behavioral baseline for every agent context. It is
separate from an agent type and is combined with trusted instruction content
and type-specific instructions.
_Avoid_: default system prompt

**Persona**:
Identity and behavioral guidance presented to a model. The global SOUL is the
shared persona; an agent type may add one specialization that extends the
global SOUL rather than replacing it.

**Agent role**:
The execution position of an agent: root for the user's conversation or
subagent for delegated work.

**Root agent**:
The agent that owns the user's active conversation and coordinates subagents.

**Subagent**:
An agent running a delegated task on behalf of a root agent. A subagent has its
own agent type and task briefing while remaining part of the root agent's work.
_Avoid_: child agent, child

**Blackboard**:
The bounded, keyed set of Markdown notes shared by a root agent and all its
subagents for one run. It is working memory, not a delivery channel.
_Avoid_: shared memory, scratchpad

**Blackboard Entry**:
One keyed note on the blackboard with text, a revision, an author and a status
(`open`, `in_progress`, `done`, `failed`).
_Avoid_: board note, blackboard item

**Blackboard Claim**:
Marking a board entry `in_progress` for one agent; the first writer wins and the
claim is released when the claimant ends.

**Blackboard Wait**:
A `board_wait` call that blocks an agent until a board entry changes, the claimant
or writer ends, a message arrives or a timeout elapses.
_Avoid_: poll

**Briefing**:
Task-specific instructions and context supplied to a subagent by its parent.

**Context**:
The ordered model-facing message history belonging to one agent run.

**System prompt**:
The complete instruction message presented to a model for an agent context,
including the global SOUL with its trusted instruction content and any
applicable agent-type guidance.
_Avoid_: root agent's initial system message

**Transcript**:
The durable, ordered record of a conversation's messages as persisted and
replayed in the UI. Compaction never prunes it: every original message stays
browsable before and after a resume.
_Avoid_: history, chat log

**Model view**:
The ordered message list actually sent to a model for a request: the leading
system block, an optional compaction summary/recovery handoff, the latest task
anchor, and the retained tail with bounded model-only result overrides.
_Avoid_: prompt payload, request messages

**Tool**:
A named capability that an agent can invoke, such as reading files, editing
files, searching, running commands, spawning agents, or asking the user for clarification.

**Skill**:
A reusable set of instructions defined by a directory's YAML-frontmatter
`SKILL.md`. Discovery retains its name, description, instruction body, and
canonical source identity; `load_skill` delivers the body on demand as ordinary
tool-result content, not a system message. A skill grants no permissions.

**Skill catalog**:
The immutable per-process discovery snapshot, with deterministic winning
sources and shadowed/duplicate/rejected provenance. Duplicates are canonical
aliases or same-name copies matching the winner's complete instruction file
and resource fingerprint; they do not add fallback sources or permissions.
Each agent type resolves its own
callable catalog through tool permissions, `allowed_skills`, sandbox rules,
and the host's approval capability.

**Skill completion catalog**:
The immutable root-callable skill names and descriptions used for inline completion. It is not a
separate permission policy or a live filesystem view.

**Inline completion**:
A non-modal TUI aid that suggests plain-text insertions for a freshly typed
eligible `@` query in the root conversation. Candidates come from candidate
sources; accepting a candidate replaces the query with that candidate's
insertion text without sending the prompt or running anything.
_Avoid_: skill invocation, skill mention, snippet expansion

**Candidate source**:
The owner of one kind of inline-completion candidate: its entries, their hints
and the text each entry inserts. Trigger, matching, key handling, dismissal and
input ownership are shared across sources.
_Avoid_: completion provider, completion backend

**Skill reference**:
The first candidate source: it offers the root agent's callable skills and
inserts ordinary `skill <name>` prompt text. It does not load the skill, send the
prompt or grant permission.
_Avoid_: skill completion, skill autocomplete, skill suggestion source

**Active reference query**:
The freshly typed eligible `@` token through the caret, including its raw spelling,
search terms and replacement range. It is transient and does not include text after the caret.

**Completion candidate**:
One insertable entry offered by a candidate source: its verbatim name, an
optional hint and the text it inserts. Accepting it inserts text rather than
invoking anything.

**Completion state**:
The transient inline-completion state joining at most one active reference query with its
candidates, selection and visibility. It lives only in the TUI and is never persisted.
_Avoid_: completion session

**Sandbox**:
The filesystem boundary that governs which paths tools may access and when user
approval is required.

**Argument**:
Any token after the executable name in a command's argv. It is an **option**,
an **option value**, a **subcommand** or an **operand**.

**Option**:
An argument in a command's argv that modifies behavior (`-l`, `--decode`),
also called flag or switch. Argument conditions (`only_arguments`,
`with_arguments`) match options and subcommands by identity.

**Subcommand**:
An argument in a command's argv that selects a mode (`status` in `git status`).
Like options, it has an identity that argument conditions match.

**Option value**:
The argument in a command's argv consumed by a value-taking option (`64` in `-l 64`).
Argument conditions never match it.

**Operand**:
An argument in a command's argv the command acts on: an input or output file,
a pattern, a directory. Argument conditions never match it, but a grammar may
limit how many are allowed (`xxd in out` has two operands; the second is an output file).
_Avoid_: using "argument" for operands only

**Inter-agent message**:
Text ( preferable markdown formated ) exchanged between a parent agent and one of its
direct subagents with `steer_subagent` or `message_parent`. It reaches the recipient
as a labelled notice at a safe point and never cancels running work.
_Avoid_: "steer" for agent-to-agent messages when the user's queued input is meant

**Tool availability**:
Whether a tool is registered for an agent (`allowed_tools`, `can_spawn`). Availability never grants
approval: an available tool may still need approval before each call.

**Tool approval**:
The decision that lets one available tool call run: automatic (sandbox rules or `--auto-approve-*`
flags) or by the user. The CLI has no interactive approval, so an unapproved call is denied.

**Tool approval trail**:
Linked diagnostic events that explain why a tool call was automatically
approved, automatically denied, or required user approval. The **approval
verdict** is the result of the policy check; the **disposition** is how a
pending request was resolved, for example by the user or a matching grant.
See [Tool approval trail](docs/logging.md#tool-approval-trail) for log details.

**Grant**: A user-owned, reusable approval for similar future calls of one tool. A grant only
satisfies an ordinary approval request; it never overrides a denial, a schema error or a tool that
needs a human answer, and it does not change sandbox rules
([ADR-0005](docs/architecture-design-records/0005-keep-tool-approval-grants-separate-from-sandbox-rules.md)).

**Temporary grant**:
A grant kept in memory, shared by the root conversation and its subagents until
the conversation is cleared or replaced, or Ylva exits.

**Persistent grant**:
A grant stored in the workspace profile's `grants.toml`. It is covered by
workspace trust.

**Token estimate**:
An approximate token count produced locally with `tiktoken-rs` `cl100k_base`.
The compaction budget estimates the model view and active tool definitions;
the TUI footer shows the serialized JSON request-body estimate during requests
and the model-view estimate after compaction changes the view. Serialized-body
estimates count that body as text. Neither estimate reproduces provider request
processing or the selected model's tokenizer.
An opt-in per-request diagnostic dump records this local estimate beside any
provider-reported prompt/input token count observed on the same request. The
provider count reflects the serving side's accounting when available. Local
estimates are advisory and are never billed usage.
_Avoid_: token count, usage, summarizer

**Reported input-token count**:
A provider-reported prompt/input token count for one completed model request,
when the provider returns it. It is distinct from the local token estimate and
may be unavailable when usage is omitted or a stream is interrupted.
_Avoid_: billed usage, exact token estimate

**Context window**:
The active model's effective token capacity. An engine's configured
`context_length` applies to its configured model; other model selections use
the provider catalog or the built-in default.
_Avoid_: max context, token limit

**Compaction**:
Replacing the oldest summarized part of the model view with a durable summary
so a long conversation keeps fitting its context window, while the transcript
stays intact and browsable.
_Avoid_: truncation, history compression, summarizer

**Compaction boundary**:
The transcript index where the summarized prefix ends and the verbatim tail
begins. It never separates a tool call from its one matching result.
_Avoid_: cut point, split index

**Compaction thresholds**:
The per-engine usage fractions of the context window that decide when to act:
the soft threshold schedules a useful completed-prefix summary after a turn or
tool outcome. At a hard-limit request boundary, an existing summary gets only
its remaining deadline before bounded lossy recovery. The target is best-effort;
the separate safe request ceiling gates every continuation.

**Safe request ceiling**:
The effective context window minus a 10% reply reserve, 5% safety margin, and
512 estimated tokens of request overhead. The model view plus schemas must fit
this advisory local ceiling before dispatch; it is not a provider-token guarantee.

**Result allowance**:
The remaining safe request budget, shared by unresolved budgeted calls after
192 estimated tokens of error framing per queued call. Calls need at least
256 estimated tokens to start; canonical output stays intact while its model
projection is bounded.
Complete-delivery results, such as skills, instead fail explicitly if their
entire success envelope cannot fit; they are never successful partial loads.

**Batch-count backstop**:
Only the first six requested tool positions can execute, with no backfill for
unknown, invalid, denied, or budget-skipped calls. Each skipped call has one
not-executed outcome; only the model can explicitly resubmit it in a later round.
The separate stream-accumulation backstop is 12 calls; exceeding it rejects the
whole response before any tool executes.

**Per-agent compaction settings**:
An agent type may override the profile's compaction engine and summary timeout.
Each omitted override inherits independently. Root and subagent runs use the
settings resolved for their own agent type.
An explicitly selected compaction engine retains its configured model and
settings independently of conversation model switches. When neither layer
selects one, compaction follows the agent's active conversation engine.

## Models and providers

**LLM**:
The language model selected to generate an agent's responses. Configuration and
provider APIs may refer to the selected LLM as a `model`.

**Provider**:
The service integration that communicates with a model.

**Provider connection**:
A named endpoint and credential configuration for one provider. Multiple
connections may use the same provider.

**Copilot session token**:
The short-lived credential (about 25–30 minutes) a Copilot connection exchanges
from its long-lived GitHub OAuth token before each request; held in memory only
and refreshed ahead of expiry.

**Provider request concurrency cap**:
The maximum number of simultaneous requests sent through a provider connection;
it is shared by engines and agents using that connection.

**Engine**:
A reusable model configuration that binds a model to a provider connection
and engine settings.

**Reasoning effort provenance**:
Live evidence for an effective explicit effort on the selected model. An advertised effort
is an exact catalog member; an unverified effort is gateway-valid without model-specific
confirmation. Provider default means no explicit effort is sent. Provenance is not persisted
in session metadata and does not establish upstream acceptance or visible thinking.

**Engine runtime**:
The live model selection and effective settings an agent uses for model
requests. It starts from the engine's profile configuration and can change
through `/models` without changing that configuration.
_Avoid_: runtime, runtime configuration, runtime selection

## Persistence

**Conversation**:
The user-visible exchange owned by a root agent, including work performed by
delegated subagents.

**Session**:
The persisted record of one conversation run, including its messages and
delegation events.

**Root session**:
A session owned by a root agent, distinct from a subagent's persisted transcript.
_Avoid_: top-level session

**Conversation ID**:
The identifier used to reopen a persisted session for continuation.

**Session archive**:
A losslessly compressed representation of a session's complete transcript.
It is distinct from compaction, which changes the model view rather than the
transcript.
_Avoid_: compacted session, pruned history

**Shared subagent transcript**:
A subagent's persisted transcript referenced by more than one root session,
including session clones.
_Avoid_: copied child history

**Session clone**:
A new session that replays another session's logical events under its own
session ID, linked back by `cloned_from`. The source file is only read — it
is never repaired, appended to, or rewritten — and all new writes go to the
clone. Only root sessions can be cloned.
_Avoid_: copy, fork, duplicate

## Run outcome

**Run outcome**:
The terminal result recorded while a run is active: interrupted, failed,
approval denied, or successful. It maps to exactly one exit code. Tool results
do not contribute to it. "Interrupted" means an external SIGINT or SIGTERM aborted the run; a
user stop (ctrl-c or Esc in the TUI) does not count. In the TUI the outcome
covers only the latest turn: a new prompt starts a fresh one, and a steer joins
the running turn. An external signal sets it in any TUI state, including idle.
_Avoid_: final status, result code

**Exit code**:
The documented process status that ends a Ylva process. Its table is the
contract in `docs/cli-options.md`.
_Avoid_: return code, status code
