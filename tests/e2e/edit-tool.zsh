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
e2e_init || exit 1

# Fresh fixture for every run: reset the poem the prompts below edit.
cat << '__POEM__' > "${LOG_DIR}/poem.md"
A little lamp, so small and bright,
Dispelling shadows of the night.
A gentle glow, a steady beam,
Living out a lamp's soft dream.
__POEM__

YLVA_FLAGS="--auto-approve-edit"

ylva << '__EOT__'
Replace all occurance of "lamp" in `logs/poem.md` by "frog" using the `edit` tool!
__EOT__

separator

ylva << '__EOT__'
Replace first occurance of "lamp" in `logs/poem.md` by "frog" using the `edit` tool!
__EOT__

separator

ylva << '__EOT__'
Replace line 2+3 in `logs/poem.md` by one line "hello world" using the `edit` tool!
__EOT__
