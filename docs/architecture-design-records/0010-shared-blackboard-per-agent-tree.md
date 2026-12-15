---
status: accepted
date: 2026-12-11
decision-makers: Manuel Koch
consulted:
informed:
---

# Shared blackboard per agent tree

Supplements [ADR-0009](./0009-link-based-inter-agent-transport.md).

## Context and Problem Statement

Link-based transport lets a parent and its direct subagents talk, but siblings and
grandparents cannot see each other's results, so the root re-reads files and polls
`get_subagent_status` to learn what others found. Agents of one run need a common
place to publish and claim notes that survives compaction. How do they share state
without a global agent bus and without breaking the append-only tool-call protocol
([ADR-0005](./0005-keep-tool-approval-grants-separate-from-sandbox-rules.md) keeps
approval separate and is unaffected)?

## Decision Drivers

* Depth of the delegation tree must not matter.
* Concurrent writers need atomic claims and deterministic caps.
* A waiting agent must wake on change instead of polling.
* Messages and the board must not duplicate each other's role.
* Board tools touch no files, so they need no sandbox or grant rules.

## Considered Options

* One shared board per root, handed to every agent
* Link-based relay through parents only
* Global agent bus addressed by run id

## Decision Outcome

Chosen option: **One shared board per root, handed to every agent**.

The factory creates one `Blackboard` handle for a root agent and clones it into every
spawn configuration, like `ParentLink`. All rules (key format, caps, claims, revisions)
are decided inside the board under one lock. Agents use `board_write`, `board_read` and
`board_wait`; messages from ADR-0009 stay the channel for direct conversation and for
interrupting a wait. The root agent can claim entries like any agent but never counts as
ended; the board closes, waking every wait, when the root loop ends or is stopped.
Changes are persisted in the root session and restored on resume.

## Consequences

* Good, because any agent reads what any other wrote, at any depth.
* Good, because claims and caps are race-free by construction.
* Good, because waiting needs no polling and stays interruptible by messages.
* Neutral, because the board is working memory: bounded in entries and bytes.
* Bad, because ADR-0009's "no shared registry" reasoning no longer holds for state; the
  board is the one shared structure and its handle must be passed explicitly.

## Confirmation

* `tests/agent_blackboard.rs` runs multi-agent claim, wait, resume and compaction scenarios
  headlessly.
* Board unit tests cover caps, claim races and wake predicates.

## Pros and Cons of the Options

### One shared board per root, handed to every agent

* Good, because it reuses the spawn-configuration path used for `ParentLink`.
* Bad, because it adds a second shared channel next to the per-link one.

### Link-based relay through parents only

* Good, because it adds no new structure.
* Bad, because every sibling exchange costs parent turns and parent context.

### Global agent bus addressed by run id

* Bad, because it needs addressing rules and permission checks for arbitrary pairs.
