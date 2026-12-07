# Backlog of issues

The backlog is tracked with **bd (Beads)**. Rules for using it and the closing
protocol: [AGENTS](../AGENTS.md) and
[development-workflow](./development-workflow.md#issue-tracking-beads). Run `bd prime`
for the full command reference; the `beads` skill gives further hints.

## Quick reference

```bash
bd ready                # Find available work
bd show <id>            # View issue details
bd update <id> --claim  # Claim work
bd close <id>           # Complete work
```

## Storage and sync

Issues live in a local Dolt DB. Sync uses `refs/dolt/data` on the git remote.
`.beads/issues.jsonl` is a passive, git-ignored export (not committed). See the Beads
[sync concepts](https://github.com/gastownhall/beads/blob/main/docs/core-concepts/sync-concepts.md)
for details and anti-patterns.
