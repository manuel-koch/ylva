# Ylva in Docker

Build and run the local-only Linux image of Ylva on macOS (or any host that
runs Docker). The image is not published anywhere; `ylva:local` exists only on
your machine. This complements [Linux platform support](../README.md) and the
persistence contract in [persistence.md](./persistence.md).

## Build

```shell
make build-docker
```

Builds the local image `ylva:local` with `cargo build --release --locked`
inside a digest-pinned Rust Bookworm builder and packages it into a Debian
Bookworm slim runtime for your host architecture. The runtime contains
`ca-certificates`, `bash`, `git`, `zsh`, and `python3` — no Rust or Cargo.

Building a *different* architecture than your host (for example amd64 from an
arm64 Mac) goes through QEMU emulation and can take hours; build per
architecture on a native machine when you can.

Building for the other architecture directly, without a dedicated Make target:

```shell
docker buildx build --platform linux/amd64 --tag ylva:local-amd64 --load .
```

Both builds read `.dockerignore`-filtered context only. `.git`, `target`,
`tmp`, docs, CI files, session state and every credential-shaped file
(`.env*`, `*.pem`, `*.key`, `*credentials*`, `*secret*`) are excluded, so no
host secret or repository history enters the image. Consequently `build.rs`
cannot run Git and the binary reports:

```text
Commit:  unknown
```

This is expected for locally built images; the stamp is only meaningful for
release builds. The image is around 210 MB and exposes exactly one binary:

- `/usr/local/bin/ylva` — the Ylva release binary, owned by the unprivileged
  runtime user.

## Run headless with a mounted provider profile

State and config have separate homes inside the container:

| Mount | Read-only | Purpose |
|---|---|---|
| `${HOME}/.ylva/profiles/${YLVA_PROFILE}/config.toml` → `/home/ylva/.ylva/profiles/${YLVA_PROFILE}/config.toml` | yes | Profile configuration (providers, engines, models) |
| `${HOME}/.ylva/profiles/${YLVA_PROFILE}/.env` → `/home/ylva/.ylva/profiles/${YLVA_PROFILE}/.env` | yes | Provider secrets referenced by `${ENV_VAR}` interpolation |
| `<host-workspace>` → `/workspace` | no | Launch directory — your project |
| named volume → `/home/ylva/.ylva` | no (implicit) | Sessions, workspace trust, all other dynamic state |

> [!NOTE]
> One named state volume per host workspace. Never reuse a volume for a
> different host workspace: session `project_key`s and workspace-trust keys
> both derive from the canonical container path `/workspace`, so a shared
> volume would mix sessions and inherit trust across unrelated projects.
> Trust is recorded per profile under that same workspace; switching profiles
> does not need a different volume.
> See [persistence.md](./persistence.md).

Commands read the profile from the `YLVA_PROFILE` variable — pre-set it to any
existing profile directory name; the snippets default it to `default` — and
expand `"${HOME}"` and `$(pwd)` against your host paths, so the profile and
workspace mounts paste as-is; the named volume stays literal (unless you pick
another name). Never pass real credentials in a command, in `--env-file`, or
with `-e` — the container reads the mounted profile files itself at startup.

```shell
# One-time: create a dedicated state volume for this workspace.
YLVA_PROFILE=${YLVA_PROFILE:-default}
docker volume create ylva-state-my-project

# Headless run: --interactive only; Ylva runs CLI mode via the explicit
# --no-tui and streams the response to the container's stdout.
docker run --rm --interactive \
  --volume "$(pwd):/workspace" \
  --volume ylva-state-my-project:/home/ylva/.ylva \
  --volume "${HOME}/.ylva/profiles/${YLVA_PROFILE}/config.toml:/home/ylva/.ylva/profiles/${YLVA_PROFILE}/config.toml:ro" \
  --volume "${HOME}/.ylva/profiles/${YLVA_PROFILE}/.env:/home/ylva/.ylva/profiles/${YLVA_PROFILE}/.env:ro" \
  --add-host=host.docker.internal:host-gateway \
  ylva:local --profile "${YLVA_PROFILE}" --no-tui --prompt "Summarize the changes in ./CHANGES.md"
```

Startup order inside the container:

1. Ylva finds `YLVA_HOME=/home/ylva/.ylva` and reads the mounted profile.
2. `${ENV_VAR}` values in `config.toml` resolve against the mounted `.env`.
3. Sessions, locks, archive files, and `trusted-workspaces.toml` are created
   inside the state volume and outlive the container.

### Profiles stay read-only

Both profile files are mounted `:ro`, so every command that rewrites
`config.toml` or `.env` fails inside the container — for example
`ylva connect <provider>`, `ylva profile edit <name>`, `ylva profile create`,
and saving model favorites from the TUI, which persists `favorite_models`
membership into the loaded profile file. Run those on the host instead; a
host-side change is picked up on the next container start, because Ylva reads
the profile once at startup.

### Host file permissions and UID mapping

Ylva runs as the unprivileged `ylva` user that the image creates with
`useradd --system`; in the current image that is uid/gid `999` (`docker run
--rm --entrypoint id ylva:local` shows it). Mounted files are read as that uid:

- On Docker Desktop (macOS) bind mounts appear owned by the container user, so
  host ownership does not block reads — a host `0600` profile file is readable
  inside the container.
- On a Docker host that preserves host UIDs (Docker Engine on Linux) the host
  ownership is what counts: the two mounted profile files must be readable by
  uid `999`. Either make them world-readable (`0644` for `config.toml`) or give
  the file to that uid (`sudo chown 999 .env`), which keeps a secret `.env`
  from becoming world-readable. Directories on the path to the mount must be
  traversable by the same uid.
- Do not "fix" ownership with `--user`: the state volume at
  `/home/ylva/.ylva` is owned by `999:999`, so overriding the user makes it
  unwritable and session, trust, and archive writes fail with
  `Permission denied`.
- Writes into `/workspace` (file tools, `bash` tool output) need the same
  access as the container uid. On a Linux host either match that ownership on
  a copy of the project or accept that the container cannot modify the
  checkout.

### Persistence across recreation

Everything Ylva writes below `/home/ylva/.ylva` lands in the named volume:
dynamically created `chats/<project_key>/<session_uuid>.jsonl` files, lock
files, archived sessions, and workspace-trust approvals. Recreate the
container with the same `--volume ylva-state-my-project:/home/ylva/.ylva` and
the same workspace mount, then list and resume existing sessions as usual.
A workspace-trust decision granted inside the container likewise persists.

### Providers on the macOS host

The container's `localhost` is *not* your Mac. For an Ollama or other
host-local provider use `host.docker.internal` in `config.toml`:

```toml
[provider_connections.ollama]
base_url = "http://host.docker.internal:11434"
```

plus the `--add-host=host.docker.internal:host-gateway` flag shown above.

## Run interactively (TUI)

Keep `--interactive --tty` (so stdout is a terminal and Ylva launches its TUI)
and drop `--no-tui --prompt ...` for an interactive session; the mounts are
the same as the headless run above:

```shell
docker run --rm --interactive --tty \
  --volume "$(pwd):/workspace" \
  --volume ylva-state-my-project:/home/ylva/.ylva \
  --volume "${HOME}/.ylva/profiles/${YLVA_PROFILE}/config.toml:/home/ylva/.ylva/profiles/${YLVA_PROFILE}/config.toml:ro" \
  --volume "${HOME}/.ylva/profiles/${YLVA_PROFILE}/.env:/home/ylva/.ylva/profiles/${YLVA_PROFILE}/.env:ro" \
  ylva:local --profile "${YLVA_PROFILE}"
```

The TUI needs a real terminal on standard input. Clipboard copy from the TUI
is routed by the `[tui] clipboard` config
([TUI configuration](./configuration.md#tui-configuration), default `auto`).
Inside the container the `native` channel needs a display or a clipboard
bridge; `osc52` and the `auto` fallback emit the OSC 52 escape sequence, so
whether the copy reaches the **host** clipboard depends on the host terminal
supporting OSC 52 — Ylva cannot change that where the terminal lacks it.
OSC 52 copies are capped by Ylva at 100 000 bytes, and a failed copy always
shows a `✗ Copy failed …` toast, so silence is never the failure mode.

While Ylva enables mouse reporting, clicks and drags go to Ylva, not the
terminal. From the host side this leaves two ways to copy:

- With `[tui] clipboard = "auto"` (default) or `"osc52"`, release the drag:
  the selection is offered to the host terminal via OSC 52.
- Hold `Shift` while dragging/selecting (bypasses mouse reporting) and copy
  with your terminal's selection binding; `Shift` + right-click opens the
  terminal's native context menu. This bypass works in most modern terminal
  emulators (verified with Zed).

The same limitations apply to any TUI run in the container.

## Startup safety

Never start a container against a fresh state volume without mounted profile
files: Ylva fails safely when no profile can be loaded, and this is the clean
way to verify your mounts resolve. If you see "workspace root: not
discovered", the `/workspace` mount is missing or points at an empty
directory.

## Security limitations

Read these together; they define what the setup does and does not protect.

- The image is local-only. It has not been scanned, signed, or published; it
  contains exactly one binary, base-tool packages, and no provider secrets.
  Inspect history with `docker history ylva:local` before relying on it.
- Mounted profile `.env` files ride on macOS file permissions; any same-UID
  process inside the container can read them. A read-only mount prevents
  *modification* and *erasure* of secrets from inside the container, not
  reading. The unprivileged `ylva` runtime user keeps container processes out
  of root jobs, but is still same-UID for the mounted files.
- Values in the mounted `.env` are **not** exported into Ylva's process
  environment; exported ambient variables (if you set them on the host or with
  `-e`) remain inherited by production child processes exactly as documented
  in [cli-options.md](cli-options.md) environment-variable wording.
- Ylva's approval sandbox remains in effect but is application-level policy,
  not OS isolation. Standard hardening for the container beyond the defaults:

  ```shell
  docker run ... --cap-drop ALL --security-opt no-new-privileges ...
  ```

  Do not mount the Docker socket into the container under any circumstances.
  Neither these flags nor the sandbox stops a determined same-UID process from
  reading mounted secrets.

## Manual E2E with the image binary

The repo's manual end-to-end scripts accept a prebuilt binary instead of
self-building:

```shell
YLVA_BIN=/usr/local/bin/ylva zsh tests/e2e/read-tool.zsh
```

Containerized E2E needs the full repository checkout (including `.git`), a
writable `tmp/`, `zsh`, `git`, provider configuration, network access, and —
for workspace-dependent cases — approved workspace trust. `make` and Rust are
only necessary on the legacy self-build path (no `YLVA_BIN`).

## Troubleshooting

| Symptom | Likely cause / fix |
|---|---|
| `Commit: unknown` in `--version` | Expected; see [Build](#build). |
| Startup fails, no profile | Fresh state volume without both profile mounts resolved. |
| "workspace root: not discovered" | `/workspace` not mounted or empty. |
| Provider unreachable | Container `localhost` ≠ host; use `host.docker.internal` + `--add-host`. |
| Clipboard text disappears | `native` copy is container-scoped and the owner dies with the container unless a bridge exists. Keep `[tui] clipboard = "auto"` (default) so the copy falls back to OSC 52 toward the host terminal (relies on terminal support — see [Run interactively](#run-interactively-tui)), or use the `Shift` drag-select bypass. |
| Trust prompt every start | Reused the workspace but changed the state volume name; one volume per workspace. |
