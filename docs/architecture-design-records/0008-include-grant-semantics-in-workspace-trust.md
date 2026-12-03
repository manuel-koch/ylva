---
status: accepted
date: 2026-12-03
decision-makers: Manuel Koch
consulted:
informed:
---

# Include grant semantics in workspace trust

Supplements [ADR-0003](./0003-trust-workspace-configuration-by-content-hash.md)
with a grant-semantics revision in the workspace trust fingerprint.

## Context and Problem Statement

Workspace trust currently identifies approved configuration by its normalized
content. An upgrade can change how a persistent grant matches tool calls without
changing the grants file, so an earlier approval can silently acquire different
coverage. How can users review such interpretation changes without demanding
reapproval on every application update?

## Decision Drivers

* Require renewed approval when persistent-grant interpretation changes materially.
* Preserve content-based workspace trust, validation, and denial precedence.
* Avoid invalidating approvals for profiles without a grants file.
* Make the current grant rules available without workspace trust or local docs.

## Considered Options

* Include a grant-semantics revision in the workspace fingerprint
* Keep the content-only fingerprint
* Use the application version in the workspace fingerprint

## Decision Outcome

Chosen option: **Include a grant-semantics revision in the workspace fingerprint**

Keep the workspace/profile trust and content normalization of ADR-0003, and
continue to cover and validate grants as specified in ADR-0005 and ADR-0007.
When the selected profile has a `grants.toml`, include a code-owned, clearly
framed grant-semantics revision in its workspace fingerprint, even when the file
is empty or invalid. A profile without the file retains its previous fingerprint.
Maintainers bump the revision when changes can materially affect the coverage
of persistent grants. It is not the application version or a file format version.

Previously trusted fingerprints with a grants file are not accepted as a
fallback. A mismatch blocks startup until review and `ylva trust`, including
when `--no-workspace-grants` is set. The mismatch message names either content
or grant interpretation as a possible cause. Current grant semantics are
available through built-in CLI help without loading a profile or trusting a
workspace.

## Consequences

* Good, because changed persistent-grant semantics trigger renewed user approval.
* Good, because ordinary releases and profiles without grants do not need reapproval.
* Neutral, because the aggregate fingerprint cannot distinguish a file edit from
  an interpretation change; the user reviews all covered configuration.
* Bad, because a revision bump also affects files whose grants are unchanged in practice.
* Bad, because maintainers must remember to bump the revision; it does not detect
  filesystem or symlink changes, and switching binary versions may require reapproval.

## Confirmation

* Trust tests cover legacy fingerprints, revision changes, absent and invalid
  grants, formatting-only edits, and trust recording.
* CLI tests cover startup refusal, the no-workspace-grants flag, reapproval and
  built-in help without workspace trust.

## Pros and Cons of the Options

### Include a grant-semantics revision in the workspace fingerprint

* Good, because reapproval tracks intentionally changed grant interpretation.
* Bad, because a manual revision can be missed and may invalidate unaffected grants.

### Keep the content-only fingerprint

* Good, because upgrades do not invalidate existing trust.
* Bad, because changed grant interpretation can silently widen existing approvals.

### Use the application version in the workspace fingerprint

* Good, because any new binary version triggers review.
* Bad, because unrelated releases cause unnecessary reapproval.

## Links

* [ADR-0005](./0005-keep-tool-approval-grants-separate-from-sandbox-rules.md)
  defines persistent grants and approval precedence.
* [ADR-0006](./0006-allow-several-tools-per-grants-toml-entry-and-merge-on-save.md)
  defines grants-file merge behavior.
* [ADR-0007](./0007-validate-workspace-grants-before-recording-trust.md)
  specifies grant validation and the no-workspace-grants flag.
