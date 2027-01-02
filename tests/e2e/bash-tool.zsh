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
Run `python3` to find out which version it is and where the python interpreter
is located.
__EOT__

separator

ylva --auto-approve-bash << '__EOT__'
Run `python3` to find out which version it is and where the python interpreter
is located. Supply a label for bash tool too.
__EOT__

separator

ylva << '__EOT__'
Run the following command exactly like given (as-is, don't re-write/collapse linebreaks ) in bash:
```shell
for n in $(seq 1 5) ; do
  echo "$(date) lorem ipsum"
  sleep 3
done
```
__EOT__

separator

ylva --auto-approve-bash << '__EOT__'
Run the following command exactly like given (as-is, don't re-write/collapse linebreaks, supply a label for it ) in bash:
```shell
for n in $(seq 1 5) ; do
  echo "$(date) lorem ipsum"
  sleep 3
done
```
__EOT__


separator

ylva --auto-approve-spawn --auto-approve-bash << '__EOT__'
Run the following two tasks sequentially in same subagent and let it report the output:
- read documents and summarize each document by five sentences
    - `docs/cli-options.md`
    - `docs/configuration.md`
    - `docs/persistence.md`
    - `docs/architecture-design-records/0001-use-lefthook-and-conventional-commits-for-git-conventions.md`
- run `tests/e2e/long-running.bash 5`

While the subagent is busy, do the following:

Run the following command exactly like given (as-is, don't re-write/collapse linebreaks, supply a label for it ) in bash:
```shell
for n in $(seq 1 30) ; do
  echo "$(date) lorem ipsum"
  sleep 3
done
```
__EOT__
