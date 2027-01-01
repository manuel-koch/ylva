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
Search for markdown files in the docs directory (non-recursive).
Report one found path per line!
__EOT__

separator

ylva << '__EOT__'
Search for markdown files in the docs directory (recursive).
Report one found path per line!
__EOT__

separator

ylva << '__EOT__'
Search for files in the workspace root (non-recursive).
Count the number of found files!
__EOT__

separator

ylva << '__EOT__'
Search for files/directories in the workspace root (recursive).
Clamp on 50 matched paths.
__EOT__

separator

ylva << '__EOT__'
How many files are in project ( incl. git ignored files and hidden files) ?
__EOT__

separator

ylva << '__EOT__'
How many files are in project ( excl. git ignored files and hidden files ) ?
__EOT__

separator

ylva << '__EOT__'
How many directories are in project ( incl. git ignored dirs and hidden dirs ) ?
__EOT__

separator

ylva << '__EOT__'
How many directories are in project ( excl. git ignored dirs and hidden dirs ) ?
__EOT__

separator

ylva << '__EOT__'
How many files/directories are in project ( incl. git ignored paths and hidden paths ) ?
__EOT__

separator

ylva << '__EOT__'
How many files/directories are in project ( excl. git ignored paths and hidden paths ) ?
__EOT__
