---
status: accepted
date: 2026-11-28
decision-makers: Manuel Koch
consulted:
informed:
---

# Validate workspace grants before recording trust

## Context and Problem Statement

ADR-0003 makes workspace configuration effective only after the user trusts its
content. ADR-0005 stores persistent tool-approval grants in the workspace profile's
`grants.toml`. Because those grants can approve tool calls, a trust operation must
not record approval for a file whose grants cannot be loaded or are semantically
invalid. At the same time, the file must remain covered by workspace trust even
when its contents are invalid, so changing it cannot evade the trust boundary.
How should trust status and trust recording treat `grants.toml`, including when
`--no-workspace-grants` is used?

## Decision Drivers

* Keep `grants.toml` inside the selected profile's workspace-trust fingerprint
* Do not record new trust for syntactically malformed or semantically invalid grants
* Do not let `--no-workspace-grants` bypass the normal workspace-trust check
* Keep disabling persistent grants separate from deciding whether workspace content is trusted

## Considered Options

* Keep grants trust-covered and validate when recording trust
* Exclude invalid grants from workspace trust
* Let `--no-workspace-grants` bypass trust handling for grants

## Decision Outcome

Chosen option: **Keep grants trust-covered and validate when recording trust**

* Workspace trust status fingerprints a present `grants.toml` regardless of
  whether it parses. Parseable TOML is normalized before hashing; content that
  cannot be normalized is hashed verbatim. Invalid content therefore remains
  within the trust boundary and edits to it change the fingerprint.
* Before recording trust, `ylva trust` validates a present grants file using the
  grant parser, including tool-specific semantic constraints. A validation error
  fails the command without recording a new trust approval.
* `--no-workspace-grants` does not skip the workspace-trust check and does not
  relax validation when trust is being recorded. After the normal trust check,
  the flag skips loading and saving persistent grants for that invocation.

## Consequences

* Good, because an invalid grants file cannot receive a new trust approval.
* Good, because malformed content remains covered, so edits cannot escape the
  workspace-trust fingerprint.
* Good, because disabling grant loading does not weaken the workspace trust boundary.
* Neutral, because trust status can fingerprint invalid content without validating
  it; grant loading and trust recording remain responsible for validation.
* Bad, because users who want to trust other workspace configuration must first
  repair a present invalid `grants.toml`, even if they intend to disable grants.

## Confirmation

* Trust tests verify that malformed grants remain covered and changes alter the
  trust status.
* CLI tests verify that `ylva trust` rejects malformed or semantically invalid
  grants without writing trust, including with `--no-workspace-grants`.
* Startup tests verify that `--no-workspace-grants` does not bypass a changed or
  untrusted workspace configuration.

## Pros and Cons of the Options

### Keep grants trust-covered and validate when recording trust

* Good, because grant changes remain subject to workspace trust and invalid files
  cannot be newly approved.
* Bad, because trust recording fails until an invalid file is repaired.

### Exclude invalid grants from workspace trust

* Good, because invalid grant content would not prevent trusting unrelated
  workspace configuration.
* Bad, because changing grants could evade the trust boundary or leave an
  inconsistent approval state.

### Let `--no-workspace-grants` bypass trust handling for grants

* Good, because the flag could be used to ignore a grants file entirely.
* Bad, because a loading preference would also weaken the workspace-trust check
  and make trust behavior depend on a runtime flag.

## Links

* Related: [ADR-0003](./0003-trust-workspace-configuration-by-content-hash.md)
  defines workspace trust by content hash.
* Related: [ADR-0005](./0005-keep-tool-approval-grants-separate-from-sandbox-rules.md)
  defines persistent grants; this ADR supplements its workspace-trust treatment
  without superseding its decision.
* Related: [ADR-0006](./0006-allow-several-tools-per-grants-toml-entry-and-merge-on-save.md)
  extends grants-file syntax and save behavior.
