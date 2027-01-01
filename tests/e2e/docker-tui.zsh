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

source_script_path="${(%):-%x}"
LOG_PREFIX=$(basename "${source_script_path}" .zsh)
source "${source_script_path:h}/lib.zsh"

LOG_DIR=./tmp
LOG_FORMAT=${LOG_FORMAT:-text}
YLVA_PROFILE=${YLVA_PROFILE:-default}

e2e_build_run_paths

# One-time: create a dedicated state volume for this workspace.
YLVA_STATE_VOLUME=ylva-state
docker volume ls -q | grep -E "^${YLVA_STATE_VOLUME}\$" || docker volume create ${YLVA_STATE_VOLUME}

echo Running ylva TUI in container...
docker run --rm --interactive --tty \
  --volume "$(pwd):/workspace" \
  --volume ${YLVA_STATE_VOLUME}:/home/ylva/.ylva \
  --volume "${HOME}/.ylva/profiles/${YLVA_PROFILE}/config.toml:/home/ylva/.ylva/profiles/${YLVA_PROFILE}/config.toml:ro" \
  --volume "${HOME}/.ylva/profiles/${YLVA_PROFILE}/.env:/home/ylva/.ylva/profiles/${YLVA_PROFILE}/.env:ro" \
  --add-host=host.docker.internal:host-gateway \
  --env YLVA_REQUEST_DUMP_PATH=${YLVA_REQUEST_DUMP_PATH} \
  --env YLVA_TOKEN_USAGE_DUMP_PATH=${YLVA_TOKEN_USAGE_DUMP_PATH} \
  --env YLVA_RUN_REPORT_PATH=${YLVA_RUN_REPORT_PATH} \
  ylva:local \
    --log-file ${LOG_PATH} \
    --log-level DEBUG --log-format ${LOG_FORMAT} \
    --strict-config \
    --profile "${YLVA_PROFILE}" \
    "$@"
