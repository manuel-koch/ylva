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

# Hand-run against a configured live model; not part of `make test-coverage`.
# Compare the parent's board_read / board_wait / get_subagent_status call counts
# in the run reports of the baseline and the board run of the comparison prompt.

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
            "$@" \
            | tee ${OUT_PATH}
}

function seperator() {
    echo
    echo "----------------------------------------------------------"
    echo
}

# expect: the parent waits on the result key without further model requests and
#         continues with the subagent's text
ylva << '__EOT__'
Write a board entry "task.count_docs" with the text "Count the markdown files
in docs". Spawn a subagent that counts the markdown files in the docs directory
and writes the number to the board entry "result.count_docs" with status done.
Then wait on that key with board_wait and report the number.
When you have received the result number of docs, close the board entry "task.count_docs".
__EOT__

seperator

# expect: exactly one subagent holds the claim, the other reports the holder
ylva << '__EOT__'
Write an open board entry "task.shared". Spawn two subagents; each must try to
claim it with `board_write` mode `set_if_absent` on the key "claim.shared" and
report whether it won. Report which one won and what the loser was told.
__EOT__

seperator

# expect: the parent wakes only on done or failed, not on interim revisions
ylva << '__EOT__'
Spawn a subagent that writes interim progress to the board entry "gate.tests"
twice with status `in_progress` and then sets it to `done`. Meanwhile wait on
"gate.tests" with `board_wait` and `until_final=true`.
Report the outcome.
__EOT__

seperator

# expect: outcome claimant_ended or writer_ended naming the failed run
ylva << '__EOT__'
Spawn two subagents that each append their findings to the same board entry
"report.shared" using `board_write` mode `append`: one lists the Markdown files in
docs, the other lists the Rust files in src/agent/tools. Wait on "report.shared"
with `board_wait`, then read the entry with `board_read` and report whether the
two findings are separated by a blank line.
__EOT__

seperator

ylva << '__EOT__'
Spawn a subagent that claims "job.export" with status `in_progress` and then
finishes as failed without completing it. Wait on "job.export" with `board_wait`
and report the outcome and the ended run.
__EOT__

seperator

# expect: the wait ends with message_received long before its timeout
ylva << '__EOT__'
Spawn a subagent that calls `board_wait` on the key "never.written" with
`timeout_seconds=600`. Check its state with `get_subagent_status`, then steer it
with steer_subagent: "Stop waiting and finish.".
Report what the wait returned.
__EOT__

seperator

# expect: growing delays between status polls (about 5, 10, 20, 40 s), visible in
#         the tool durations of the log and the run report
# precondition: the subagent must still run after the last poll; each
#         long-running.bash call takes as many seconds as its argument, so the
#         four calls below keep it busy for about 150 s
ylva --auto-approve-bash << '__EOT__'
Spawn one subagent with this task: run just `tests/e2e/long-running.bash <N>`
three times, one after the other, with N = 5, 15, and 30. Report when
each run finished.

While it runs, do not wait with `board_wait` and do not do any other work: call
`get_subagent_status` on it exactly five times in a row, each time right after the
previous result. After the fifth call, stop polling and wait for the subagent to
finish.

Report the status you saw in each call and the subagent's report.
__EOT__

seperator

# expect: with a small context window the conversation is compacted between the
#         items, and the agent continues from the board index notice
# precondition: profile "small-context" has an engine with a small
#         `context_length` (for example "16K", see docs/configuration.md) so the
#         soft compaction threshold is reached while reading the files below
ylva --profile small-context << '__EOT__'
Without spawning subagents, record this task list on the board under the key
"notes.tasks", one line per item with its status:

1. Read docs/features.md and list its main headings.
2. Read docs/configuration.md and list its main headings.
3. Read docs/persistence.md and list its main headings.

Work through the items in order. Update "notes.tasks" after each item and keep
the headings of finished items in separate entries "notes.item1", "notes.item2"
and "notes.item3". When the conversation context was summarized, continue from
the board instead of starting over. Finish by reporting all three heading lists.
__EOT__

seperator

# Comparison prompt: run once on a build without the board (baseline) and once
# with it, then compare the parent's read and status call counts in the reports.
ylva << '__EOT__'
Spawn three subagents with disjoint tasks:

- (1) summarize the Rust files under src/agent/tools
- (2) summarize the Rust files under src/config
- (3) summarize the Markdown files under docs/architecture-design-records.

Each subagent should write its summary under its own board key "summary.<topic>"
(topic: tools, config or adrs) when finished.

Do not poll; wait for the subagents, then give me one combined overview.
__EOT__
