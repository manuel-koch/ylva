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

YLVA_FLAGS="--auto-approve-write"

ylva << '__EOT__'
Create file `logs/poem.md` with the following content:

```text
Lorem ipsum hello world!
Mary had a little lamb!
And everywhere Mary went,
the little lamb would surely follow her.
```
__EOT__
