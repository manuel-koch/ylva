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
Use search tool to find markdown files that contain the
case-insensitive word `tool`.
__EOT__

separator

ylva << '__EOT__'
Use search tool to find Rust source files that contain the
case-sensitive word `SearchTool`, provide 4 lines of context for each match.
__EOT__

separator

ylva << '__EOT__'
Use search tool to find Rust source files that contain the
case-sensitive word `BashTool`.
Report only the paths that matched.
__EOT__

separator

ylva << '__EOT__'
Use search tool to find Rust source files that contain the
case-sensitive regexp `\w+Tool`.
Report only the matched regexp without path/line info.
__EOT__
