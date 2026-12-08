---
status: accepted
date: 2026-12-10
decision-makers: Manuel Koch
consulted:
informed:
---

# Link-based inter-agent transport

## Context and Problem Statement

Parents and subagents need to exchange progress queries, steering and questions while
subagents run. Every tool call must still receive exactly one result before later
conversation messages ([ADR-0005](./0005-keep-tool-approval-grants-separate-from-sandbox-rules.md)
keeps approval separate and is unaffected). How do agents reach each other without a
global bus or breaking the tool-call protocol?

## Decision Drivers

* Messages only travel between a parent and its direct children.
* Keep the tool-call protocol and an append-only history.
* Never cancel running work to deliver a message.
* Bound loops between agents by the existing iteration cap.

## Considered Options

* Per-parent link: a child holds a `ParentLink`, the parent holds each child's command channel
* A global agent bus addressed by `run_id`
* Poll shared state on every turn

## Decision Outcome

Chosen option: **Per-parent link**.

A child sends through a bounded channel owned by its parent's `SubagentManager`; the
parent sends with `AgentCommand::ParentMessage` over the child's existing command
channel. A message reaches the model as a labelled hidden harness notice at the next safe
point (after the current tool results), or as the result of a waiting `message_parent`
call. A wake-up of an idle parent counts against the same iteration budget as other
re-prompts. Progress is a shared record the loop updates and `get_subagent_status` reads.

## Consequences

* Good, because addressing is structural: a sibling or foreign `run_id` is not reachable.
* Good, because history stays append-only and no tool call gets two results.
* Neutral, because delivery is at safe points, not immediate.
* Bad, because a waiting subagent keeps its concurrency slot.

## Confirmation

* Runtime tests cover queueing while busy, reply routing and progress counts.
* `tests/inter_agent_communication.rs` runs a question-and-reply exchange headlessly.

## Pros and Cons of the Options

### Per-parent link

* Good, because it reuses existing channels and the safe-point steer mechanism.

### Global agent bus

* Bad, because it needs addressing rules and permission checks for arbitrary pairs.

### Poll shared state on every turn

* Bad, because it adds a model-visible step even when nothing changed.
