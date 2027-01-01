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

#
# Manual e2e check for the `web_search` tool — run by hand, never by a Make
# gate. The profile picks its backend through YLVA_WEB_SEARCH_BACKEND in the
# gitignored tests/e2e/custom/profiles/default/.env:
#
#   YLVA_WEB_SEARCH_BACKEND=searxng   # default: the local SearXNG instance
#   YLVA_WEB_SEARCH_BACKEND=brave     # Brave Search; the same .env must also
#                                     # define BRAVE_API_KEY (the token is
#                                     # read through ${BRAVE_API_KEY}
#                                     # interpolation only, never from the
#                                     # process environment implicitly)

source_script_path="${(%):-%x}"
LOG_PREFIX=$(basename "${source_script_path}" .zsh)
source "${source_script_path:h}/lib.zsh"
e2e_init || exit 1

YLVA_FLAGS="--auto-approve-web-search"

ylva << '__EOT__'
Do a web research about agent-harnesses, overview of available agents,
best performance/usability.
__EOT__

separator

ylva << '__EOT__'
Do a web research about search-website that can be used to search for
given terms.
Check whether they can return structured data or just html.
Check whether they have contrains like rate-limits, bot-detection,
need authentification/api-key etc.
__EOT__
