#!/bin/zsh
# Copyright © 2026 Manuel Koch
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

#
# Shared boilerplate for the manual e2e scripts in this directory. Each script
# sources it once right after the license header and runs the setup function.
# A modifier directly inside the `source` argument is treated literally, so
# the script names itself first:
#
#   source_script_path="${(%):-%x}"
#   source "${source_script_path:h}/lib.zsh"
#   e2e_init
#
# `${(%):-%x}` expands to the executing script's path, so `PREFIX` and the
# relative `source` path stay correct regardless of the invocation cwd.
#
# Provided by `e2e_init`:
#   YLVA       — resolved Ylva binary path: `${YLVA_BIN}` (prebuilt, no
#                self-build) when set to an existing executable file, otherwise
#                `make build-debug` followed by the default debug binary
#   ROOT_DIR   — repository root via `git rev-parse --show-toplevel`
#   LOG_DIR    — `<ROOT_DIR>/tmp`, created with a `.gitignore` if missing
#   LOG_FORMAT — log format for every prompt, defaults to `text`; set it in
#                the script header before `e2e_init` to override
#   PREFIX     — executing script basename without its `.zsh` suffix, naming
#                every log/output file the script writes
#
# Support functions:
#   ylva [flags] << '__EOT__' ... — run one prompt: fresh timestamped `.log`,
#                                  `.txt` (via `tee`), request-dump `.json` and
#                                  run-report paths, exported `YLVA_*` dump
#                                  variables and the shared token-stats file;
#                                  fixed base flags (`--no-tui --color=yes
#                                  --log-file … --log-level DEBUG
#                                  --log-format … --strict-config`), then
#                                  `YLVA_FLAGS`, then call args
#   ylva_tui [args]               — run the interactive TUI instead of the
#                                  headless loop: same timestamped log/dump
#                                  files and `YLVA_*` exports as `ylva`, but
#                                  no `--no-tui`, no `tee` and no prompt
#                                  redirect (the terminal stays attached);
#                                  args are forwarded after the fixed flags,
#                                  e.g. `ylva_tui --profile small-context`
#
#   separator                     — print the blank-lines banner between
#                                  prompt sections
# Script-header knob:
#   YLVA_FLAGS — extra CLI flags applied to every `ylva` and `ylva_tui` call
#                of the script (word-split, e.g. `YLVA_FLAGS="--auto-approve-spawn"`);
#                leave unset in scripts that pass their flags per call

# Resolve paths and the log directory from the executing script's location.
# The helpers are called from `e2e_init`, which scripts call from top level so
# `${(%):-%x}` still refers to the calling script.
function e2e_resolve_paths() {
    local sourcing_script="${(%):-%x}"
    ROOT_DIR=$(git rev-parse --show-toplevel)
    LOG_DIR=${ROOT_DIR}/tmp
    LOG_FORMAT=${LOG_FORMAT:-text}
    PREFIX=$(basename "${sourcing_script}" .zsh)
    cd "${ROOT_DIR}" || exit 1
    [[ -d "${LOG_DIR}" ]] || mkdir -p "${LOG_DIR}"
    [[ -f "${LOG_DIR}/.gitignore" ]] || echo "**" > "${LOG_DIR}/.gitignore"
}

# Resolve `${YLVA}`: honor the prebuilt-binary override `YLVA_BIN` (see
# docs/docker.md) without self-building, otherwise self-build via
# `make build-debug` and use the default debug path. Returns non-zero when the
# override names a missing or non-executable file.
function e2e_resolve_ylva() {
    if [[ -n "${YLVA_BIN}" ]]; then
        if [[ ! -f "${YLVA_BIN}" || ! -x "${YLVA_BIN}" ]]; then
            echo "YLVA_BIN '${YLVA_BIN}' is not an existing, executable file" >&2
            return 1
        fi
        YLVA="${YLVA_BIN}"
        return 0
    fi
    YLVA=${CARGO_TARGET_DIR:-./target}/debug/ylva
    [[ -x "${YLVA}" ]] || make build-debug
}

# One-time script setup: resolve paths and `${YLVA}`, then name the binary on
# stderr so a misresolved override is visible before the first prompt runs.
function e2e_init() {
    e2e_resolve_paths
    e2e_resolve_ylva || return 1
    echo "e2e ${PREFIX}: YLVA '${YLVA}'" >&2
}

function separator() {
    echo
    echo "----------------------------------------------------------"
    echo
}

# Build a fresh per-run artifact path set: one timestamped prefix naming the
# `.log`, `.txt`, request-dump `.json` and run-report paths, plus the shared
# token-stats file, exported through the `YLVA_*` dump environment variables.
# Sets `PREFIX_TIMESTAMPED`, `LOG_PATH`, `OUT_PATH` for the call functions.
function e2e_build_run_paths() {
    PREFIX_TIMESTAMPED="${LOG_DIR}/${PREFIX}_$(date +%Y%m%d%H%M%S)"
    LOG_PATH="${PREFIX_TIMESTAMPED}.log"
    OUT_PATH="${PREFIX_TIMESTAMPED}.txt"
    export YLVA_REQUEST_DUMP_PATH="${PREFIX_TIMESTAMPED}.json"
    export YLVA_TOKEN_USAGE_DUMP_PATH="${LOG_DIR}/token_stats.jsonl"
    export YLVA_RUN_REPORT_PATH="${PREFIX_TIMESTAMPED}_report.json"
}

# Start one interactive TUI run. Same per-run timestamped log/dump files, same
# `YLVA_*` exports and the same flag order as `ylva`, but without `--no-tui`,
# without `tee` and without a prompt redirect — the terminal stays attached so
# the user drives the session. argv is forwarded after the fixed flags.
function ylva_tui() {
    e2e_build_run_paths
    ${YLVA} --log-file ${LOG_PATH} \
            --log-level DEBUG --log-format ${LOG_FORMAT} \
            --strict-config \
            ${YLVA_FLAGS:+${=YLVA_FLAGS}} \
            "$@"
}

# Run one prompt. Call args and `YLVA_FLAGS` are appended after the fixed
# base flags; argparse keeps the last occurrence of a repeated flag, so a
# per-call flag wins over the same flag in `YLVA_FLAGS`.
function ylva() {
    e2e_build_run_paths
    ${YLVA} --no-tui --color=yes \
            --log-file ${LOG_PATH} \
            --log-level DEBUG --log-format ${LOG_FORMAT} \
            --strict-config \
            ${YLVA_FLAGS:+${=YLVA_FLAGS}} \
            $* \
            | tee ${OUT_PATH}
}
