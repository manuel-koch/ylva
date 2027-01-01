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

ylva << '__EOT__'
Read lines 31 to 32 of (big file!) tests/e2e/read-tool.zsh and do a spell check.
Repoort only the findiings. Do not chaange anything!
__EOT__

separator

ylva << '__EOT__'
Read the first 10 characters of tests/e2e/read-tool.zsh.
Report only the plain read text snippet as-is.
__EOT__

separator

ylva << '__EOT__'
Read the first 32 bytes of tests/e2e/read-tool.zsh.
Report only the plain read data snippet as-is.
__EOT__

separator

ylva << '__EOT__'
What content does `.rumdl.toml` have ?
__EOT__
