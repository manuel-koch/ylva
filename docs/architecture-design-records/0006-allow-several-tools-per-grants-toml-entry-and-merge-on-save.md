---
status: accepted
date: 2026-11-28
decision-makers: Manuel Koch
consulted:
informed:
---

# Allow several tools per grants.toml entry and merge on save

## Context and Problem Statement

A persistent tool-approval grant (ADR-0005) describes one tool and one matcher,
and `grants.toml` needs one `[[grants]]` entry per tool. Approving `read`,
`edit` and `search` for the same file therefore repeats the same `rule` three
times, which is easy to get wrong — one forgotten tool means the prompt
returns — and hard to review.

```toml
[[grants]]
tool = "read"
rule = "./tools/sync.sh"

[[grants]]
tool = "edit"
rule = "./tools/sync.sh"

[[grants]]
tool = "search"
rule = "./tools/sync.sh"
```

How can the file stop repeating a rule per tool, and what should saving a grant
do when an entry already holds that rule — without changing where grants live,
which tools they may cover, or the workspace-trust contract of ADR-0003?

## Decision Drivers

* One stored rule should not have to be repeated once per tool
* Existing files (`tool = "read"`) must keep loading unchanged
* A malformed or surprising file must never silently broaden or narrow approvals
* Saving a grant is reviewed in `git diff`; it must not reformat unrelated
  entries or drop comments
* `Grant` stays "one tool + one matcher", so matching, evaluation and the
  logged grant reference are unaffected
* `grants.toml` stays covered by the workspace trust of ADR-0003, where any
  effective content change revokes the approval

## Considered Options

* Accept a tool list and merge matching entries on save
* Accept a tool list but keep appending one entry per tool
* No new syntax; add a command that compacts the file

## Decision Outcome

Chosen option: **Accept a tool list and merge matching entries on save**

* `tool` accepts one tool name or a non-empty list of tool names that all share
  the entry's other attributes (`rule`, and `name` for `load_skill`). An entry
  is expanded into one `Grant` per tool in written order, so "first match wins"
  in `GrantState::evaluate` stays deterministic and the per-tool reference in
  the log is unchanged. Identical `(tool, matcher)` grants after expansion are
  de-duplicated, keeping the first occurrence.
* An empty list, a repeated name and a list whose tools cannot share the
  attributes are rejected with a `Malformed` error naming the entry and the
  offending tool. A malformed file stays a startup error.
* Saving a grant whose stored attributes are *identical* to an existing entry
  adds the tool to that entry (writing `tool` as a list) instead of appending a
  near-duplicate. An entry whose rule merely covers the new grant is never
  extended, and matcher kinds never merge. If the file already covers the grant
  nothing is written. Otherwise an entry is appended as before.
* A merge edits only the touched entry: a scalar `tool` keeps its value decor
  (a same-line comment would otherwise be lost) and an existing list is
  extended in place, so its style and trailing comma survive. A single-tool
  entry stays scalar and a list is never collapsed back to a scalar.
* Nothing else changes: grants still live in the profile's `grants.toml`, are
  still covered by the workspace trust of ADR-0003, are still evaluated only
  after an ordinary `UserApprovalRequired` verdict, and still never change
  `ApprovalCheck` (ADR-0005).

## Consequences

* Good, because one rule is written once for all tools it applies to.
* Good, because reading and reviewing a grants file no longer requires matching
  repeated rule texts by eye.
* Good, because the trust contract is untouched: a formatting-only edit of a
  list entry keeps the approval, while adding or removing a tool name revokes it.
* Neutral, because `grants.toml` now has two spellings for a single tool
  (scalar and one-element list); parsing treats them identically.
* Bad, because the write path must preserve TOML decor through `toml_edit`,
  which is easy to get wrong and needs its own tests.
* Bad, because a long list renders on one line and is harder to read than
  repeated entries; a deliberate multi-line layout is left to a follow-up.

## Confirmation

* Unit tests of the store cover expansion order, de-duplication, every rejected
  list shape, the merge target choice (existing list before single-tool entry),
  comment and trailing-comma preservation, and the refusal to save into an
  inline-table `grants` value.
* Workspace-trust tests cover a list entry whose formatting-only re-spelling
  keeps `WorkspaceTrust::Trusted` and whose tool names, added or changed, yield
  `WorkspaceTrust::Changed`; integration tests run the binary over a list-form
  grants file with and without `--no-workspace-grants`.
* The approval notice distinguishes the merged wording from the appended one in
  the runtime tests.

## Pros and Cons of the Options

### Accept a tool list and merge matching entries on save

The `tool` attribute of one entry becomes a list, and saving adds a tool to the
entry with the same stored attributes.

* Good, because it removes the noise and keeps one rule in one place.
* Good, because the merge keeps the reviewed `git diff` as small as the change
  Ylva actually made.
* Bad, because it makes the write path the second place where the stored format
  is interpreted, next to loading.

### Accept a tool list but keep appending one entry per tool

Parsing accepts lists, but saving still appends a new single-tool entry.

* Good, because it is a self-contained parsing change with no decor handling.
* Bad, because the file drifts back to one entry per tool as soon as a grant is
  saved from the dialog, so the noise returns.

### No new syntax; add a command that compacts the file

Keep one entry per tool and add an explicit command that merges equal rules.

* Good, because loading and the write path stay untouched.
* Bad, because the user must know and remember the command; the noise returns
  until it is run, and the file has to be reviewed twice.

## Links

* [ADR-0005](./0005-keep-tool-approval-grants-separate-from-sandbox-rules.md)
* [ADR-0003](./0003-trust-workspace-configuration-by-content-hash.md)
