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

use super::{equals, flag, optional, required, OptionSpec};

// All provenance reviewed 2026-10-21. These are selected spellings, not
// exhaustive OS grammars. GNU long options are accepted only in full.
// BSD/GNU arity conflicts (notably ls -I/-T and tail -f) are omitted.
// Options after operands are incomplete except for grep and ripgrep, which permute.
// GNU grep: options may follow operands unless POSIXLY_CORRECT is set
// (residual risk, see docs/configuration.md); BSD/macOS grep verified on Darwin.
// https://www.gnu.org/software/grep/manual/html_node/Usage.html
// https://www.gnu.org/software/libc/manual/html_node/Using-Getopt.html (permutation)
// https://www.gnu.org/software/coreutils/manual/html_node/Common-options.html
// https://www.gnu.org/software/coreutils/manual/html_node/cat-invocation.html
// https://man.freebsd.org/cgi/man.cgi?query=cat&sektion=1
// https://keith.github.io/xcode-man-pages/cat.1.html
pub(super) const CAT: &[OptionSpec] = &[
    flag(&["-b", "--number-nonblank"]),
    flag(&["-n", "--number"]),
    flag(&["-s", "--squeeze-blank"]),
    flag(&["-v", "--show-nonprinting"]),
    flag(&["-E", "--show-ends"]),
    flag(&["-T", "--show-tabs"]),
    flag(&["-A", "--show-all"]),
    flag(&["-e"]),
    flag(&["-t"]),
    flag(&["-u"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// https://www.gnu.org/software/coreutils/manual/html_node/ls-invocation.html
// https://man.freebsd.org/cgi/man.cgi?query=ls&sektion=1
// https://keith.github.io/xcode-man-pages/ls.1.html
pub(super) const LS: &[OptionSpec] = &[
    flag(&["-a", "--all"]),
    flag(&["-A", "--almost-all"]),
    flag(&["-l"]),
    flag(&["-h", "--human-readable"]),
    flag(&["-d", "--directory"]),
    flag(&["-R", "--recursive"]),
    flag(&["-r", "--reverse"]),
    flag(&["-t"]),
    flag(&["-S"]),
    flag(&["-1"]),
    flag(&["-i", "--inode"]),
    flag(&["-s", "--size"]),
    flag(&["-L", "--dereference"]),
    flag(&["-H", "--dereference-command-line"]),
    flag(&["-F", "--classify"]),
    flag(&["-p"]),
    flag(&["-C"]),
    flag(&["-m"]),
    flag(&["-n", "--numeric-uid-gid"]),
    flag(&["-G"]),
    optional(&["--color"]),
    required(&["--sort"]),
    required(&["--time"]),
    required(&["--time-style"]),
    required(&["--format"]),
    required(&["--block-size"]),
    required(&["--ignore"]),
    required(&["--hide"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// https://www.gnu.org/software/coreutils/manual/html_node/head-invocation.html
// https://man.freebsd.org/cgi/man.cgi?query=head&sektion=1
// https://keith.github.io/xcode-man-pages/head.1.html
// First-argument digits-only -N is recognized as -n by parse_options.
pub(super) const HEAD: &[OptionSpec] = &[
    required(&["-n", "--lines"]),
    required(&["-c", "--bytes"]),
    flag(&["-q", "--quiet", "--silent"]),
    flag(&["-v", "--verbose"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// https://www.gnu.org/software/coreutils/manual/html_node/tail-invocation.html
// https://man.freebsd.org/cgi/man.cgi?query=tail&sektion=1
// https://keith.github.io/xcode-man-pages/tail.1.html
// GNU -f has an optional attached value, BSD -f does not: only the
// unambiguous long --follow spelling is admitted.
// First-argument digits-only -N is recognized as -n by parse_options.
pub(super) const TAIL: &[OptionSpec] = &[
    required(&["-n", "--lines"]),
    required(&["-c", "--bytes"]),
    optional(&["--follow"]),
    flag(&["-F"]),
    flag(&["--retry"]),
    required(&["--pid"]),
    required(&["--sleep-interval"]),
    flag(&["-q", "--quiet", "--silent"]),
    flag(&["-v", "--verbose"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// https://www.gnu.org/software/coreutils/manual/html_node/wc-invocation.html
// https://man.freebsd.org/cgi/man.cgi?query=wc&sektion=1
// https://keith.github.io/xcode-man-pages/wc.1.html
pub(super) const WC: &[OptionSpec] = &[
    flag(&["-c", "--bytes"]),
    flag(&["-m", "--chars"]),
    flag(&["-l", "--lines"]),
    flag(&["-w", "--words"]),
    flag(&["-L", "--max-line-length"]),
    required(&["--files0-from"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// https://www.gnu.org/software/grep/manual/html_node/Command_002dline-Options.html
// https://man.freebsd.org/cgi/man.cgi?query=grep&sektion=1
// https://keith.github.io/xcode-man-pages/grep.1.html
pub(super) const GREP: &[OptionSpec] = &[
    flag(&["-E", "--extended-regexp"]),
    flag(&["-F", "--fixed-strings"]),
    flag(&["-G", "--basic-regexp"]),
    flag(&["-i", "--ignore-case"]),
    flag(&["-v", "--invert-match"]),
    flag(&["-w", "--word-regexp"]),
    flag(&["-x", "--line-regexp"]),
    flag(&["-n", "--line-number"]),
    flag(&["-H", "--with-filename"]),
    flag(&["-h", "--no-filename"]),
    flag(&["-r", "--recursive"]),
    flag(&["-R", "--dereference-recursive"]),
    flag(&["-l", "--files-with-matches"]),
    flag(&["-L", "--files-without-match"]),
    flag(&["-c", "--count"]),
    flag(&["-o", "--only-matching"]),
    flag(&["-q", "--quiet", "--silent"]),
    flag(&["-s", "--no-messages"]),
    flag(&["-a", "--text"]),
    flag(&["-I"]),
    required(&["-e", "--regexp"]),
    required(&["-f", "--file"]),
    required(&["-m", "--max-count"]),
    required(&["-A", "--after-context"]),
    required(&["-B", "--before-context"]),
    // Leave the legacy short -C forms outside this conservative subset.
    required(&["--context"]),
    required(&["--include"]),
    required(&["--exclude"]),
    required(&["--exclude-dir"]),
    optional(&["--color", "--colour"]),
    flag(&["--help"]),
    flag(&["-V", "--version"]),
];

// ripgrep 14.1.1; unlike BSD getopt, its parser accepts interspersed options.
// https://github.com/BurntSushi/ripgrep/blob/14.1.1/crates/core/flags/defs.rs
// https://github.com/BurntSushi/ripgrep/blob/14.1.1/crates/core/flags/parse.rs
pub(super) const RIPGREP: &[OptionSpec] = &[
    flag(&["-i", "--ignore-case"]),
    flag(&["-s", "--case-sensitive"]),
    flag(&["-S", "--smart-case"]),
    flag(&["-F", "--fixed-strings"]),
    flag(&["-v", "--invert-match"]),
    flag(&["-w", "--word-regexp"]),
    flag(&["-x", "--line-regexp"]),
    flag(&["-n", "--line-number"]),
    flag(&["-N", "--no-line-number"]),
    flag(&["-l", "--files-with-matches"]),
    flag(&["--files-without-match"]),
    flag(&["--files"]),
    flag(&["--type-list"]),
    flag(&["-c", "--count"]),
    flag(&["--count-matches"]),
    flag(&["-o", "--only-matching"]),
    flag(&["-q", "--quiet"]),
    flag(&["--hidden"]),
    flag(&["-u", "--unrestricted"]),
    flag(&["-L", "--follow"]),
    flag(&["-a", "--text"]),
    flag(&["--no-config"]),
    flag(&["--no-ignore"]),
    flag(&["--no-heading"]),
    flag(&["--heading"]),
    flag(&["--column"]),
    flag(&["--json"]),
    flag(&["-0", "--null"]),
    flag(&["--null-data"]),
    flag(&["-P", "--pcre2"]),
    flag(&["-U", "--multiline"]),
    required(&["-e", "--regexp"]),
    required(&["-f", "--file"]),
    required(&["-g", "--glob"]),
    required(&["--iglob"]),
    required(&["-t", "--type"]),
    required(&["-T", "--type-not"]),
    required(&["-m", "--max-count"]),
    required(&["-A", "--after-context"]),
    required(&["-B", "--before-context"]),
    required(&["-C", "--context"]),
    required(&["--color"]),
    required(&["--colors"]),
    required(&["--pre"]),
    required(&["--pre-glob"]),
    required(&["-r", "--replace"]),
    required(&["--sort"]),
    required(&["--sortr"]),
    required(&["--max-depth"]),
    required(&["--encoding", "-E"]),
    required(&["--hostname-bin"]),
    flag(&["--no-pre"]),
    flag(&["-h", "--help"]),
    flag(&["-V", "--version"]),
];

// https://www.gnu.org/software/coreutils/manual/html_node/sort-invocation.html
// https://man.freebsd.org/cgi/man.cgi?query=sort&sektion=1
// https://keith.github.io/xcode-man-pages/sort.1.html
pub(super) const SORT: &[OptionSpec] = &[
    flag(&["-b", "--ignore-leading-blanks"]),
    flag(&["-d", "--dictionary-order"]),
    flag(&["-f", "--ignore-case"]),
    flag(&["-g", "--general-numeric-sort"]),
    flag(&["-i", "--ignore-nonprinting"]),
    flag(&["-M", "--month-sort"]),
    flag(&["-n", "--numeric-sort"]),
    flag(&["-r", "--reverse"]),
    flag(&["-s", "--stable"]),
    flag(&["-u", "--unique"]),
    flag(&["-m", "--merge"]),
    flag(&["-c", "--check"]),
    flag(&["-C"]),
    required(&["-k", "--key"]),
    required(&["-t", "--field-separator"]),
    required(&["-o", "--output"]),
    required(&["-S", "--buffer-size"]),
    required(&["-T", "--temporary-directory"]),
    required(&["--compress-program"]),
    required(&["--files0-from"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// rumdl 0.3.2 `check`, report-only (`rumdl check --help`). Omitted: -f/--fix and
// --preflight (write files); -c/--config (config files and inline overrides can
// configure code-block tools that run programs); --only-code-block-tools;
// -w/--watch; --stdin* modes; --stdin-batch-targets (reads a file);
// --cache-dir (chooses where the cache is written); global options before the
// subcommand. `--no-code-block-tools` stays so a rule can insist on it.
pub(super) const RUMDL_CHECK: &[OptionSpec] = &[
    flag(&["--diff"]),
    required(&["-d", "--disable"]),
    required(&["-e", "--enable", "--rules"]),
    required(&["--extend-enable"]),
    required(&["--extend-disable"]),
    flag(&["--no-code-block-tools"]),
    required(&["--exclude"]),
    flag(&["--no-exclude"]),
    required(&["--include"]),
    required(&["--color"]),
    optional(&["--respect-gitignore"]),
    flag(&["-q", "--quiet"]),
    flag(&["--no-config", "--isolated"]),
    flag(&["--show-full-path"]),
    flag(&["--stderr"]),
    flag(&["--no-cache"]),
    flag(&["--deny-config-warnings"]),
    flag(&["-v", "--verbose"]),
    flag(&["--statistics"]),
    required(&["--output-format"]),
    required(&["--flavor"]),
    flag(&["-s", "--silent"]),
    required(&["--fail-on"]),
];

// Reviewed 2026-12-08. xxd 2025-08-24 (`xxd -h` on macOS) and the Vim xxd manual:
// https://vimhelp.org/xxd.txt.html
// The second operand is an output file, so the grammar admits one operand only.
// `-r` writes to stdout unless an output operand is given and stays recognized.
pub(super) const XXD: &[OptionSpec] = &[
    flag(&["-a"]),
    flag(&["-b"]),
    flag(&["-C"]),
    flag(&["-E"]),
    flag(&["-e"]),
    flag(&["-i"]),
    flag(&["-p", "-ps"]),
    flag(&["-u"]),
    flag(&["-d"]),
    flag(&["-r"]),
    flag(&["-v"]),
    flag(&["-h"]),
    required(&["-c"]),
    required(&["-g"]),
    required(&["-l"]),
    required(&["-o"]),
    required(&["-s"]),
    required(&["-n"]),
    required(&["-R"]),
];

// Reviewed 2026-12-08. BSD/macOS `man base64` (bintrans) and GNU coreutils:
// https://www.gnu.org/software/coreutils/manual/html_node/base64-invocation.html
// Omitted: -o/--output (BSD, writes a file), -i (BSD input file, GNU
// --ignore-garbage) and -b (BSD only). -D is BSD only (decode).
pub(super) const BASE64: &[OptionSpec] = &[
    flag(&["-d", "-D", "--decode"]),
    required(&["-w", "--wrap"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// Reviewed 2026-12-08. GNU coreutils only (absent on macOS):
// https://www.gnu.org/software/coreutils/manual/html_node/base32-invocation.html
pub(super) const BASE32: &[OptionSpec] = &[
    flag(&["-d", "--decode"]),
    flag(&["-i", "--ignore-garbage"]),
    required(&["-w", "--wrap"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// Reviewed 2026-12-08. BSD `man uniq` (macOS) and GNU coreutils:
// https://www.gnu.org/software/coreutils/manual/html_node/uniq-invocation.html
// The second operand is an output file. Omitted: -D/--all-repeated and --group
// (differing spellings) and -w (GNU only).
pub(super) const UNIQ: &[OptionSpec] = &[
    flag(&["-c", "--count"]),
    flag(&["-d", "--repeated"]),
    flag(&["-u", "--unique"]),
    flag(&["-i", "--ignore-case"]),
    required(&["-f", "--skip-fields"]),
    required(&["-s", "--skip-chars"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// Reviewed 2026-12-08. BSD `man od` (macOS) and GNU coreutils:
// https://www.gnu.org/software/coreutils/manual/html_node/od-invocation.html
// Omitted: -i, -I, -l, -L (BSD/GNU conflicts), -S, -w and other GNU-only options.
pub(super) const OD: &[OptionSpec] = &[
    required(&["-A", "--address-radix"]),
    required(&["-t", "--format"]),
    required(&["-j", "--skip-bytes"]),
    required(&["-N", "--read-bytes"]),
    flag(&["-v", "--output-duplicates"]),
    flag(&["-a"]),
    flag(&["-b"]),
    flag(&["-c"]),
    flag(&["-d"]),
    flag(&["-f"]),
    flag(&["-o"]),
    flag(&["-x"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// Reviewed 2026-12-08. macOS `strings` usage and GNU binutils:
// https://sourceware.org/binutils/docs/binutils/strings.html
// Omitted: GNU-only options and the BSD `-arch`/`-number` forms.
pub(super) const STRINGS: &[OptionSpec] = &[
    flag(&["-a"]),
    flag(&["-o"]),
    required(&["-n"]),
    required(&["-t"]),
];

// Reviewed 2026-12-08. macOS `man shasum` (Perl) and the same script on GNU systems.
// Omitted: -p, -U, -0 (not portable across variants).
pub(super) const SHASUM: &[OptionSpec] = &[
    required(&["-a", "--algorithm"]),
    flag(&["-b", "--binary"]),
    flag(&["-t", "--text"]),
    flag(&["-c", "--check"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// Reviewed 2026-12-08. BSD `man du` (macOS) and GNU coreutils:
// https://www.gnu.org/software/coreutils/manual/html_node/du-invocation.html
// Only spellings with the same meaning on both. Omitted: -A, -B, -I, -g, -l, -n, -t.
pub(super) const DU: &[OptionSpec] = &[
    flag(&["-a", "--all"]),
    flag(&["-c", "--total"]),
    flag(&["-h", "--human-readable"]),
    flag(&["-k"]),
    flag(&["-m"]),
    flag(&["-s", "--summarize"]),
    flag(&["-x", "--one-file-system"]),
    flag(&["-H"]),
    flag(&["-L", "--dereference"]),
    flag(&["-P", "--no-dereference"]),
    required(&["-d", "--max-depth"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// Reviewed 2026-12-08. BSD `man df` (macOS) and GNU coreutils:
// https://www.gnu.org/software/coreutils/manual/html_node/df-invocation.html
// Omitted: -P, -t, -T (differing meanings).
pub(super) const DF: &[OptionSpec] = &[
    flag(&["-a", "--all"]),
    flag(&["-h", "--human-readable"]),
    flag(&["-H"]),
    flag(&["-k"]),
    flag(&["-m"]),
    flag(&["-i", "--inodes"]),
    flag(&["-l", "--local"]),
    flag(&["--help"]),
    flag(&["--version"]),
];

// Reviewed 2026-12-08. `man file` 5.41 (macOS) and file(1) of the same upstream:
// https://man7.org/linux/man-pages/man1/file.1.html
// Omitted: -C and -m/--magic-file/-M (magic compilation and custom magic),
// -f (reads names from a file), -i/-I (differ between variants), -z, -s.
pub(super) const FILE: &[OptionSpec] = &[
    flag(&["-b", "--brief"]),
    flag(&["-L", "--dereference"]),
    flag(&["-h", "--no-dereference"]),
    flag(&["--mime-type"]),
    flag(&["--mime-encoding"]),
    flag(&["--help"]),
];

// Display-only subset shared by the documented BSD/macOS and GNU forms.
// Bare non-format operands can set the system clock, so they stay incomplete.
// https://www.gnu.org/software/coreutils/manual/html_node/Options-for-date.html
// https://keith.github.io/xcode-man-pages/date.1.html
pub(super) const DATE: &[OptionSpec] = &[
    flag(&["-u", "--utc", "--universal"]),
    required(&["-z", "--output-zone"]),
    required(&["-r", "--reference"]),
    flag(&["-R", "--rfc-email"]),
    flag(&["--resolution"]),
    flag(&["--debug"]),
];

// Reviewed 2026-12-08. BSD `man stat` (macOS) and GNU coreutils:
// https://www.gnu.org/software/coreutils/manual/html_node/stat-invocation.html
// Read-only metadata display. `-f` is a format on BSD and a filesystem-status
// flag on GNU; treating it as taking a value only makes the analysis stricter.
// Omitted: -t/--terse (conflicting arity), -n, -q, -s, --printf, --cached.
pub(super) const STAT: &[OptionSpec] = &[
    required(&["-f"]),
    required(&["-c"]),
    equals(&["--format"]),
    flag(&["-L", "--dereference"]),
    flag(&["-F"]),
    flag(&["-x"]),
    flag(&["-l"]),
    flag(&["-r"]),
    flag(&["--help"]),
    flag(&["--version"]),
];
