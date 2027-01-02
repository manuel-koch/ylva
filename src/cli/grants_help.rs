// Copyright © 2026 Manuel Koch
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

pub(super) const GRANTS_HELP: &str =
    "Tool-approval grants are reusable approvals for ordinary approval requests. They
never override sandbox denials, disabled tools or mandatory human interaction.
Approvals are not OS isolation: commands run with your user's permissions.

Temporary grants are shared with subagents until /clear or a session switch.
Persistent grants are in <workspace-root>/.ylva/profiles/<profile>/grants.toml.
They are covered by workspace trust; saving changes requires renewed trust on
the next launch. --no-workspace-grants skips loading and saving persistent
grants during a run, but does not bypass validation when establishing trust.

File-tool rules match resolved paths; ./ anchors them at the workspace root.
write and edit grants permit later content changes, not just the current content.
load_skill matches name and source path; web_fetch matches the initial URL's
origin (redirects may reach other public origins); web_search, spawn_subagent
and get_subagent_status grants are unconditional.

Bash grants match one simple command and whole arguments literally. A
standalone unquoted ? in an argument position matches exactly one argument, so
a variable middle argument can be granted (`bd update ? --claim`). A trailing
* matches one or more additional arguments; ** is invalid. A ? after the
trailing * is invalid, and partial forms (`foo?`, `??`, `?foo`) and a ? in
program position must be quoted to be literal. Each simple command must be
approved by policy or a grant. Unquoted globs and brace expansion,
variable-assignment prefixes and unanalysable constructs are not covered. A
plain or quoted ~ argument is a single-token expansion and may be matched by
? or a trailing *; quoted literal '$VAR' or '~/x' stays literal text. Parameter
expansion and command substitution are never covered. Inline-code interpreters,
wrappers, / and destructive programs with a ? or trailing * cannot be granted.

A Bash program rule starting with ./ is anchored at the launch directory, not
the workspace root. ./tools/run.sh matches the same target invoked as
tools/run.sh or by an equivalent absolute path, but not a bare PATH lookup or
another path with the same basename. Other program rules match literally.
Resolution follows symlinks and normalizes missing path tails; filesystem changes
can change coverage. After a statement may change the shell directory, later
relative invocations are not covered by ./ rules; absolute invocations still
may match when their resolved target is under the launch directory.

Upgrade caveat: existing ./ Bash rules change meaning even when grants.toml
is unchanged, and wildcard rules now cover plain tilde arguments while quoted
literal '$VAR' and '~/x' text became grantable. Review existing rules before
renewing workspace trust after upgrading; a grant-semantics revision change
requires reapproval when a grants file exists.";
