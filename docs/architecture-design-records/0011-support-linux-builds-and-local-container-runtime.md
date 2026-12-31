---
status: accepted
date: 2026-12-28
decision-makers: Manuel Koch
consulted:
informed:
---

# Support Linux builds and local container runtime

Supersedes [ADR-0002](./0002-use-release-plz-for-release-automation.md).

## Context and Problem Statement

Ylva was an unverified macOS-only target: `README.md` documented macOS only,
with Linux marked unverified and Windows unsupported. Users on Linux, and
benchmark harnesses that need reproducible Linux/headless agent execution, had
no supported way to build or run Ylva. macOS users could not conveniently run
Linux binaries either. Which platforms does Ylva claim to support, how are they
verified continuously, and how can a Linux build be run locally on macOS
without publishing any release artifacts?

## Decision Drivers

* Reproducible, native CI verification per architecture — no weaker aliased or
  emulated-approximation checks standing in for native ones
* Local-only container runtime; no published images or release binaries
* Provider credentials never baked into images or passed via Docker env
* Durable per-workspace session and trust state across container recreation
* One runtime image serving both headless and interactive TUI operation

## Considered Options

* Keep macOS only, drop Linux support
* Add native Linux CI and verify Linux support, keep runtime macOS-only
* Add native Linux CI plus a local-only Docker runtime image
* Add Linux CI plus published container images or release binaries

## Decision Outcome

Chosen option: **add native Linux CI plus a local-only Docker runtime image**.

* Ylva is verified on native glibc Linux for **x86_64 and aarch64**; Windows
  remains unsupported, musl remains unverified.
* CI is additive: `verify-macos-arm64` (explicit native `macos-26` runner),
  `verify-linux-amd64` (pinned `ubuntu-24.04`) and `verify-linux-arm64`
  (GitHub's native `ubuntu-24.04-arm` runner) run the same Makefile gates:
  `format-check`, `lint`, `test-coverage` (≥80% aggregate line coverage), and
  `audit` when dependencies changed. An aggregate `verify` job runs after all
  three platform jobs and fails unless every platform result is successful. No
  secrets and no live-provider tests.

  This entire platform and CI decision replaces ADR-0002's macOS-only CI.
* A **local-only** Debian Bookworm image (`ylva:local`, built via the
  `build-docker` Make target with `cargo build --release --locked`) runs the
  Linux binary on macOS. `/workspace` is the launch directory;
  `YLVA_HOME=/home/ylva/.ylva`; an unprivileged `ylva` user owns both.
* Each host workspace maps to its own named state volume at `/home/ylva/.ylva`
  holding dynamic state (`chats/<project_key>/<session_id>.jsonl`, lock and
  archive files, `trusted-workspaces.toml`). Volumes are never shared between
  host workspaces, because `project_key` and workspace-trust keys both derive
  from the canonical container path `/workspace`.
* The two known home-profile files are mounted read-only from the host to
  `/home/ylva/.ylva/profiles/default/config.toml` and `.../default/.env`.
  Profile creation, editing and `ylva connect` remain host-side; host changes
  apply on the next container start. Read-only is deliberate: the container
  must not become a second source of truth, and profile writes use an atomic
  write-and-rename that does not compose with single-file bind mounts.
* Provider secrets are never in the image, nor passed via `--env-file` or `-e`:
  mounted profile files are read at startup and the adjacent `.env` is not
  exported into the process environment (matching host behavior).
* ADR-0002's release decisions are carried forward unchanged: release-plz
  release-PR automation, GitHub-only releases, no published binaries, and —
  now explicitly — no published container images and no Linux release
  artifacts. Any future artifact publishing (images or binaries) is a separate
  release-design decision and out of scope here.
* Manual live-provider and E2E use inside Docker stays manual. The existing
  `tests/e2e/*.zsh` scripts honor a prebuilt binary override (`YLVA_BIN`) so
  containerized runs skip the `make` self-build; the scripts otherwise remain
  manual, without strict assertions and not converted into CI gates.

## Consequences

* Good, because Linux x86_64 and aarch64 are verified natively in CI on every
  PR and branch push, catching regressions early instead of "unverified".
* Good, because macOS users can run the Linux binary reproducibly in a local
  container with mounted host configuration and durable per-workspace state.
* Good, because state and trust survive container recreation, while the image
  itself stays stateless and credential-free.
* Bad, because image builds for the non-host architecture go through QEMU
  emulation and can take well over an hour; images are better built per
  architecture on native hosts.
* Bad, because `build.rs` falls back to `Commit: unknown` when the build
  context excludes `.git`; locally built images therefore carry no commit
  provenance unless a future build-argument mechanism is introduced.
* Bad, because Docker hardening flags (`--cap-drop ALL`,
  `--security-opt no-new-privileges`, no Docker socket mount) and Ylva's
  approval sandbox are only containment aids, not complete OS isolation.
* Bad, because container `localhost` is not the macOS host; host-local
  providers need `host.docker.internal` plus `--add-host`.
* Neutral, because maintaining three verified CI runners adds CI minutes and a
  Debian-bookworm base image to keep current (digest-pinned today).

## Confirmation

* Each PR and branch push reports the three platform checks
  (`verify-macos-arm64`, `verify-linux-amd64`, and `verify-linux-arm64`) and the
  aggregate required `verify` check, which succeeds only when all three succeed.
* Running `make build-docker` on macOS produces `ylva:local`; `docker run …`
  with mounted config shows the `Commit: unknown` version stamp, persists
  session files and `trusted-workspaces.toml` in the named state volume across
  container recreation, and fails safely on a fresh volume without
  configuration. `docs/docker.md` documents the exact commands.

## Pros and Cons of the Options

### Keep macOS only, drop Linux support

* Good, because zero maintenance and CI cost.
* Bad, because a documented FUSE harness that agents run headless on Linux is
  exactly the growing share of Ylva's use cases.

### Add native Linux CI, runtime stays macOS-only

* Good, because regressions are caught without looking after a runtime story.
* Bad, because an unverified runtime still leaves macOS users without a
  reproducible way to execute Linux builds.

### Add native Linux CI plus published images or release binaries

* Good, because installs get trivial and reproducible.
* Bad, because publishing artifacts is a security, signing, and support
  commitment; it does not fit the personal best-effort scope stated in
  `README.md`. Deferred to a separate decision.

## Links

* [Unsupported platforms note in README](../../README.md)
* [Docker runtime guide](../../docs/docker.md)
* [ADR-0002 carried-forward release decisions](./0002-use-release-plz-for-release-automation.md)
