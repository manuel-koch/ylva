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

YLVA=${CARGO_TARGET_DIR:-./target}/debug/ylva
ROOT_DIR=$(git rev-parse --show-toplevel)
LOG_DIR=${ROOT_DIR}/tmp
LOG_FORMAT=text
PREFIX=$(basename $0 .zsh)

cd ${ROOT_DIR}
[[ -d "${LOG_DIR}" ]] || mkdir -p "${LOG_DIR}"
[[ -f "${LOG_DIR}/.gitignore" ]] || echo "**" > "${LOG_DIR}/.gitignore"
make build-debug

function ylva() {
    PREFIX_TIMESTAMPED="${LOG_DIR}/${PREFIX}_$(date +%Y%m%d%H%M%S)"
    LOG_PATH="${PREFIX_TIMESTAMPED}.log"
    OUT_PATH="${PREFIX_TIMESTAMPED}.txt"
    export YLVA_REQUEST_DUMP_PATH=${PREFIX_TIMESTAMPED}.json
    export YLVA_TOKEN_USAGE_DUMP_PATH=${LOG_DIR}/token_stats.jsonl
    export YLVA_RUN_REPORT_PATH=${PREFIX_TIMESTAMPED}_report.json
    ${YLVA} --no-tui --color=yes \
            --log-file ${LOG_PATH} \
            --log-level DEBUG --log-format ${LOG_FORMAT} \
            --strict-config \
            --auto-approve-spawn \
            --auto-approve-steer-subagent \
            --auto-approve-message-parent \
            | tee ${OUT_PATH}
}

# Variant without the sending flags, for the "flag withheld" scenario.
function ylva_without_sending_flags() {
    PREFIX_TIMESTAMPED="${LOG_DIR}/${PREFIX}_$(date +%Y%m%d%H%M%S)"
    LOG_PATH="${PREFIX_TIMESTAMPED}.log"
    OUT_PATH="${PREFIX_TIMESTAMPED}.txt"
    export YLVA_REQUEST_DUMP_PATH=${PREFIX_TIMESTAMPED}.json
    export YLVA_TOKEN_USAGE_DUMP_PATH=${LOG_DIR}/token_stats.jsonl
    export YLVA_RUN_REPORT_PATH=${PREFIX_TIMESTAMPED}_report.json
    ${YLVA} --no-tui --color=yes \
            --log-file ${PREFIX_TIMESTAMPED}.log \
            --log-level DEBUG --log-format ${LOG_FORMAT} \
            --strict-config \
            --auto-approve-spawn \
            | tee ${PREFIX_TIMESTAMPED}.txt
}

function seperator() {
    echo
    echo "----------------------------------------------------------"
    echo
}

# expect: get_subagent_status reports state, turn and tool-call counts and runtime
#         while the subagent works
ylva << '__EOT__'
Spawn a subagent that analyses the current implementation of ylva: it should
read the Rust sources under src/agent and write a short architecture summary
(main modules, how the agent loop and tool queue interact). After spawning it,
do your own work meanwhile instead of waiting: read docs/implementation-notes.md
and docs/features.md and list the five most important points from each. Then
call get_subagent_status and tell me its state, turn count and tool-call count.
After that, read docs/persistence.md, call get_subagent_status once more and tell
me how the counts changed.
__EOT__

seperator

# expect: steer_subagent returns delivered; the subagent narrows its scope;
#         the bubble shows the message
ylva << '__EOT__'
Spawn a subagent to analyse the current implementation of ylva: it should read
every Rust file under `src/agent` and summarize each module.

After spawning it, do your own work meanwhile instead of waiting:
read docs/implementation-notes.md and list its main sections.

Then steer the subagent with steer_subagent to summarize only
`src/agent/tool_queue.rs` and `src/agent/runtime.rs` from now on,
and report its final result.
__EOT__

seperator

# expect: the subagent uses message_parent one-way ('sent') and keeps working;
#         the parent sees a labelled notice
ylva << '__EOT__'
Spawn a subagent to count the markdown files in the docs directory. Instruct it
to send one intermediate finding to you with message_parent (no reply needed)
and then finish. Summarize both messages for me.
__EOT__

seperator

# expect: the subagent waits for a reply, the parent answers via steer_subagent
#         (reply_delivered), the subagent continues"
ylva << '__EOT__'
Spawn a subagent to pick a greeting. Instruct it to ask you with message_parent
(wait_for_reply_seconds 120) whether to use "hello" or "hi", then print the
answer you give. Answer "hi" when it asks.
__EOT__

seperator

# expect: message_parent returns no_reply after the short wait; the subagent
#         finishes as blocked
ylva << '__EOT__'
Spawn a subagent to pick a greeting. Instruct it to ask you with message_parent
(wait_for_reply_seconds 5) whether to use "hello" or "hi", and to finish as
blocked if there is no answer. Do NOT answer its question; just report what the
subagent returns.
__EOT__

seperator

# expect: the oversized message is rejected naming max_agent_message_bytes
#         and the subagent recovers
ylva << '__EOT__'
Spawn a subagent. Instruct it to first try to send you a message of 100000
characters with message_parent, and when that is refused, send a short summary
instead and finish.
__EOT__

seperator

# expect: steer_subagent should trigger abort for current work of the subagent
ylva << '__EOT__'
Spawn a subagent named "Reviewer" with this task: for every Rust file directly in
src/agent/tools/, read the file, then write a one-sentence summary of what the tool
does and how it is approved. Read the files one at a time, in alphabetical order,
and report only after the last one.

Right after spawning, check its progress with get_subagent_status. If it is still
running, steer it with steer_subagent: "Skip the remaining files. Report what you
have now." Then call get_subagent_status once more. Tell me exactly what each
call returned and whether the subagent was still running when you steered it.
__EOT__

seperator

# expect: steer_subagent is not offered / denied; the run names
#         --auto-approve-steer-subagent
ylva_without_sending_flags << '__EOT__'
Spawn a subagent to count the markdown files in the docs directory, then try to
steer it with steer_subagent to stop. Tell me exactly what happened.
__EOT__
