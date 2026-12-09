# Bash approval: remaining gaps and enhancements

This document keeps only deferred ideas. For the implemented approval contract,
see [`bash` command rules](../configuration.md#bash-command-rules).

The remaining distinction is between an **approval convenience** and an enforced
execution boundary: argument-aware rules cannot guarantee read-only or harmless
execution when executables, environment, configuration and filesystem state remain
uncontrolled.

## Executable drift detection

Bare command names do not identify trusted binaries. A workspace executable or a
user-writable directory in `PATH` can supply an evil twin of `cat`, for example.
Inherited shell state such as `BASH_ENV`, exported functions and tool-specific
environment variables can also change execution without appearing in argv.

Bash selects and executes commands; Ylva does not select each executable in a
script. Explore a best-effort **drift check**, not executable pinning:

- Capture Ylva's startup `PATH` and discover commands eligible for auto-approval
  against that baseline. Record canonical executable paths and content hashes.
- Before auto-approval, repeat discovery using the captured `PATH` and compare
  canonical paths and content hashes with the startup baseline.
- Require approval when a path or content hash changes, or when resolution,
  canonicalization or fingerprinting fails or is ambiguous.

Prefer Bash's `command -v` over external `which` for discovery: `which` generally
searches `PATH` without representing Bash's full command resolution. A function,
builtin or other result without an identifiable executable file cannot be treated
as a successful file comparison. Lookup context and baseline handling for these
cases still need design.

### Explain withheld auto-approval

A detected change must produce a specific explanation in the approval prompt,
not silently fall back to a generic request. For example:

- "Auto-approval withheld: `cat` now resolves to `/new/path/cat`; at startup it
  resolved to `/usr/bin/cat`."
- "Auto-approval withheld: the contents of `/usr/bin/cat` changed since startup."

Report failed or ambiguous checks explicitly as well. Refer to an earlier
auto-approved execution only if that execution was actually recorded; otherwise
describe the comparison against the startup baseline. Verdict provenance and
explanations are part of this enhancement, not an optional extra.

### Limits of the claim

Startup `PATH` and its executables are not necessarily trustworthy. Matching paths
establish only the same resolved location; content hashes additionally detect
changed bytes, not whether those bytes are safe.

A separate lookup cannot prove what a later script executes. Files can change
between checking and execution, and earlier commands in the script can change
`PATH`, functions or other shell state. Tool configuration, pagers, plugins and
helpers can also change what runs. These remain outside the guarantees of the
drift check; enforcing execution restrictions is outside this proposal's scope.

The claim is only that Ylva detects observed resolution or content changes against
its startup baseline and withholds auto-approval. An unchanged result is not proof
of read-only execution or unchanged behavior.

## Out of scope: Bash file-access limitation

Bash operands are not checked against the path rules used by dedicated tools.
An auto-approved read-style Bash command can therefore read outside the workspace
or access secrets such as `~/.ssh/id_rsa`, credentials or another project's `.env`.

Bash operand checks cannot establish an access boundary: shell state, expansion
and filesystem changes affect which files are accessed. Earlier commands can
change that state, and even literal absolute paths can resolve differently after
filesystem changes.

**Do not pursue operand path scoping as an auto-approval mechanism.** Its limited
veto value does not justify grammar-level path classification without establishing
the paths actually accessed. Prefer dedicated `read`, `glob` and `search` for
scoped access. Enforcing Bash file-access restrictions is outside this proposal's
scope.

## Out of scope: OS-enforced execution isolation

OS-enforced isolation is outside this approval-convenience proposal. It would
introduce a separate execution model, platform-specific maintenance and
compatibility problems: even read-style commands may need writable temporary,
cache, lock or state paths. Restricting those writes can cause unexpected tool
failures; allowing exceptions adds policy complexity.

Such a security boundary would require separate product justification, design and
an architecture decision record. It is not a planned enhancement here. Bash
auto-approval does not promise read-only execution.

### If it were ever pursued: macOS Seatbelt design notes

Seatbelt is the macOS kernel-enforced process sandbox used for per-process
policies. Its policy language, SBPL, is a TinyScheme dialect. A profile can start
with default denial and selectively allow required operations; for example, an
allow for writes beneath a workspace followed by a deny for other writes. Policy
surfaces include file reads and writes, outbound network, process execution,
Mach service lookup (which can mediate desktop/browser control), signals and
other operations. This is distinct from the entitlement-based App Sandbox, which
requires signing/provisioning and applies at the app level.

The key properties for a shell tool are that confinement is **irreversible**
(the confined process cannot widen its policy) and **inherited** (descendants
remain confined). This could constrain what commands actually access, unlike
operand checks or executable drift observations. A command cannot escape merely
by changing `PATH` or shell state. The harness must choose carefully where the
boundary is applied:

- `/usr/bin/sandbox-exec -p <profile> -- <command> ...` runs the target in a
  separate sandboxed process, leaving Ylva unrestricted. Apple marks the CLI
  deprecated, though it still ships and is used by Chromium and others.
- The `libsandbox.dylib` C API (`sandbox_init` /
  `sandbox_init_with_parameters`) applies the profile to the calling process and
  all descendants. Because this is irreversible, Ylva would need to fork first or
  use a helper that applies the sandbox and then execs the command if the harness
  must stay unrestricted. The library remains available, but the API is also
  marked deprecated in headers and is a private/formally unsupported surface.
- A per-command helper is an alternative when another process owns spawning,
  including async process APIs; the helper can establish its own process group so
  cancellation can terminate the command tree.

The implementation trade-off is not simply CLI versus FFI. Keep policy generation
and execution separated: generate/validate profiles, run one command under the
profile, capture exit status and sandbox violations, and attach policy/backend
provenance to the result. Candidate Rust approaches include:

| Approach | Relevant trade-off |
| --- | --- |
| `procage` | Uses `libsandbox` on macOS and Landlock + seccomp + namespaces on Linux; offers child spawning, async support, violation reporting and policy receipts. It is pre-1.0, so its API may change. |
| Microsoft MXC (`mxc-sdk`) | JSON filesystem/network policy with Seatbelt on macOS and platform backends elsewhere; includes audit/learning mode to observe accesses and help converge on a policy. Its Seatbelt profile builder is also available separately. |
| Per-command `sandbox-exec` wrappers | Keep the harness unrestricted and can be lightweight, but depend on Apple's deprecated CLI and require profile generation/maintenance. |
| Raw `sandbox_init` FFI (`nono` is a reference) | Avoids a helper CLI and can be minimal, but inherits the irreversible in-process boundary and private API risk. |
| Cross-platform sandbox crates | Options such as `ai-sandbox` aim to map OS-specific mechanisms (Seatbelt, Bubblewrap/seccomp/Landlock, Windows restricted tokens, Capsicum or pledge) behind one API; support and semantics still differ by OS. |

Other Rust projects illustrate the range: `mxc-alpha-seatbelt-common` focuses on
profile building and a Seatbelt runner; `byob-sandbox`, `crabpot-macos`,
`harness-rs-sandbox`, `wardstone` and `sandbox-runtime` wrap generated or
hand-written SBPL with `sandbox-exec`. A hand-rolled SBPL profile plus
`std::process::Command` is the minimal-dependency option. These are research
candidates, not selected dependencies.

Two operational ideas are particularly relevant to Ylva even without adopting a
sandbox. First, violation reporting can turn denied operations from opaque
`EPERM` failures into explainable records (operation, process, target and rule)
and make compatibility failures easier to diagnose. Keep these records separate
from the tool approval trail: they explain runtime enforcement, not the approval
decision. Second, audit/learning mode can record observed access and help
discover necessary exceptions before enforcement. Such observations support
policy authoring; they are not proof that a policy is safe or complete. Policy
digests, backend/tier and any relaxations should accompany results for provenance.

Caveats: deny-by-default profiles need tuning because ordinary tools and
toolchains may read system program files and may need temporary, cache, lock or
state writes; network access is commonly denied unless explicitly allowed. Every
exception increases policy complexity. Path rules alone do not settle hard-link
and symlink risks or prevent secrets from being exposed through another allowed
channel; link/hand-off audits and network controls may be needed. SBPL behavior
must be tested across supported macOS versions and architectures (including
ARM64/x64). A macOS-only Seatbelt implementation is not a cross-platform
boundary; Linux, Windows and other systems need their own enforcement backend and
must not be assumed semantically identical.

## Additional veto layers

- Evaluate optional heuristic scanning via
  [shell hardening with `tirith`](shell-hardening-with-tirith.md). Keep it an
  external subprocess and an additive restriction, never an approval source.
- An LLM judge could provide additional warnings for ambiguous commands, but is
  prompt-injectable, unreliable and adds latency. Consider it only as a veto or
  explanation aid, never as authority to auto-approve.

## Grammar coverage and adversarial validation

Extend the grammar roster only when repeated approvals demonstrate a useful
read-only subset. `awk` remains a potential narrowly scoped addition;
its program operands need dedicated validation, not just option allow-lists.
User-defined grammars are a possible later extension, not a prerequisite.

Deferred candidates:

- `diff`: `--to-file` and `-D` quirks.
- `jq`: `$ENV` exposure and `-f` program files.
- `stat`: `-f` conflicts between BSD and GNU.
- `fold`, `paste`, `column`: safe under broad rules, so a grammar adds little.

Further validation could include:

- A curated GTFOBins/LOOBins bypass corpus covering execution, writes and
  exfiltration, replayed against the actual approving rules.
- Broader fuzz/property testing of shell extraction and argument parsing,
  including cross-platform option conflicts and sequences of shell-state changes.
- Re-reviewing supported spellings against new OS/tool releases before expanding
  accepted forms.

These enhancements should build on the existing parse cases, generated
unknown-arity/bundle checks and
[offline Bash policy replay runner](../../tests/sandbox_evaluation/README.md),
not duplicate them. Recognizing an option is not approving it; evaluate bypass
expectations against the complete policy.

## Complementary sensitive-output redaction

[Redact sensitive info](redact-sensitive-info.md) proposes filtering sensitive
values from tool results; it is not an implemented protection to rely on.
Even if added, it would not enforce filesystem or execution restrictions:

- Secrets outside the selected profile environment need separate coverage.
- Transformed values can evade literal matching.
- Exfiltration may bypass tool results entirely.
- Execution-time side effects occur before result redaction.

## References

- [GTFOBins](https://gtfobins.org) and its
  [source/data](https://github.com/GTFOBins/GTFOBins.github.io): candidate bypass
  corpus for Unix binaries.
- [LOOBins](https://www.loobins.io): macOS techniques.
- [LOLBAS](https://lolbas-project.github.io): Windows techniques.
- Potential prior art to verify before adoption: OpenAI Codex CLI, Claude Code
  permission/sandbox documentation and OpenCode permission-prefix handling.

## Extend grammar / analysis

The notes below compare these examples with the explicit
[`sample.config.toml`](../../tests/sandbox_evaluation/sample.config.toml), not
an unknown active profile. It is an evaluation policy, not the default: the
unconfigured Bash floor supplies no general command approvals. An explicit
rule list replaces the floor, and rule order matters. Every extracted command
must be approved; unsupported statements still require approval regardless of
ordinary per-command rules. Check the effective profile and approval trail
before attributing an observed prompt to a specific cause.

These proposals are approval conveniences, not read-only or execution guarantees.
Cargo and its external subcommands can run tools, access the network, or write
files depending on configuration and state. Prefer narrowly scoped rules and
replay both intended examples and adversarial variants before broadening a policy.
Any extractor change must also be checked against grant matching and denial
precedence; if it materially changes persistent-grant coverage, follow
[ADR-0008](../architecture-design-records/0008-include-grant-semantics-in-workspace-trust.md).

How could we improve handling for commands like this rather static snippet ?

```bash
if [ -f graphify-out/graph.json ]; then
    command -v graphify
    graphify query 'Cargo.toml Cargo.lock cargo audit serde dependency versions security advisories CI verification' --budget 1200
else
    printf 'No existing graph\n'
fi
```

**Analysis:** The entire `if` is currently unanalysable, so adding command rules
alone cannot approve it. A possible extractor enhancement could walk the condition
and *both* branches, requiring every potentially executed command to pass policy
and preserving denials. It must fail closed on unsupported nested constructs,
redirections, substitutions and shell-state changes; merely assuming the file
condition or choosing one branch at analysis time is insufficient. Support for
`[`/`test` would also need explicit, limited operand semantics and approval.

The sample already allows `command -v` and `printf`, but has no `graphify` rule.
For this exact invocation, an exact argv rule is possible once control flow is
supported; a `graphify query **` rule would be much broader and should follow a
review of its options and effects. A dedicated `graphify` argument grammar could
allow a reviewed query subset, but cannot guarantee that querying has no side
effects. Alternatively, split the existence check and query into separate calls,
using `glob` for the check and an explicit query rule; this avoids new control-flow
analysis but changes the call structure.

The following snippets should have been auto-approved, are rules missing or do we need to enhance
grammar too ?

```bash
cargo --version
rustc --version
command -v cargo-audit || true
printf '\nProject cargo config files:\n'
find .cargo -maxdepth 1 -type f -print
printf '\nLockfile tracking:\n'
git ls-files Cargo.lock
printf '\nRust toolchain files:\n'
ls rust-toolchain* 2>/dev/null || true
```

**Analysis:** Under the sample policy, `command -v`, `true`, `printf`, `find`,
`git ls-files` and `ls` are already covered; `||`, `;` and the literal
`2>/dev/null` are understood. The sample also permits the unquoted glob; the
default floor instead requires approval for it. Add exact rules for
`cargo --version` and `rustc --version` to cover the missing commands without a
new grammar.

The sample's `unquoted_glob` and `unquoted_brace_expansion` auto-approval rules
are broader than allowing expansion: they can approve an otherwise unmatched
command containing a glob or brace expansion. For example, an unrecognized
`some-command *` can be approved unless a later rule overrides it. Replace those
positive rules with approval-required structural rules ordered after command
approvals, retaining the background-deny rule, if that stricter policy is wanted.
A glob may also expand into multiple or option-like arguments; using `glob` to
enumerate files avoids this policy broadening.

```bash
rustc --version
git status --short
cargo audit --quiet
```

**Analysis:** The sample covers `git status --short`, but has no `rustc` or
`cargo audit` rule. Exact rules for the two missing argv shapes suffice; no
command grammar is needed for these fixed forms. For repeated variants, consider
a narrowly scoped Cargo/audit grammar plus positive option lists, rather than
`cargo audit **`, which could also cover `audit fix` and other operations.
`cargo audit` may fetch/update its advisory database, and
[upstream warns](https://github.com/RustSec/rustsec/tree/main/cargo-audit#installation)
that a missing lockfile can cause Cargo to generate one and execute project code.
Those effects require an explicit policy decision even for this apparent check.

```bash
cargo audit --no-fetch
printf '\ncargo audit exit status: %s\n' "$?"
```

**Analysis:** An exact `cargo audit --no-fetch` rule covers the first command,
but the quoted `$?` makes `printf` unanalysable before its existing rule can
match. Supporting only a quoted status expansion in a non-command-name argument
is a plausible extractor extension; preserve its dynamic nature and restrict
what command/argument positions may consume it rather than treating it as an
arbitrary literal or approving other parameter expansions. `--no-fetch` avoids
the advisory fetch, not the other state-dependent effects noted above. Omitting
the `printf` and inspecting the tool's exit status avoids this enhancement.

```bash
git status --short
git diff -- Cargo.lock Cargo.toml .cargo/audit.toml
cargo audit --version
```

**Analysis:** Both Git invocations are covered by the sample; an exact
`cargo audit --version` rule covers the remaining command without new grammar.
Do not infer that a general `cargo audit **` rule is equally narrow.

```bash
command -v cargo
cargo --version
command -v cargo-llvm-cov
rustc --version
command -v llvm-cov
df -h .
```

**Analysis:** The sample already covers the `command -v` forms and `df -h`;
the exact `cargo --version` and `rustc --version` rules proposed above complete
this script. No grammar change is needed.

```bash
cargo fmt --check
result=$?
printf '\ncargo fmt --check exit: %s\n' "$result"
exit "$result"
```

**Analysis:** The sample's broad `cargo fmt **` rule already covers the first
command, but the standalone assignment and variable expansions make the rest
unanalysable; `exit *` does not match an unextractable argument. One possible
extension is tightly scoped status capture and quoted use in approved positions,
tracking that the variable contains only the previous exit status. Reject
arbitrary assignments, reassignment, indirect/complex expansion and dynamic
command names; shell variables such as `PATH`, `IFS`, `BASH_ENV` and special
parameters can alter later behavior. An inherited variable may have attributes
or be a nameref, so an arbitrary name is not necessarily a fresh local value.
Also account for implicit assignment:
Bash `printf '%n' name` writes a variable, even without `-v`, and the current
`printf` grammar does not validate the format. This can change shell state even
without status tracking; review the existing rule as well. A status tracker must
invalidate such writes or only accept reviewed formats; format reuse and escaping
need careful analysis. This is more involved than supporting `$?` alone. Prefer
simply running `cargo fmt --check` and using the tool's exit status. The sample
also approves plain `cargo fmt`, which may rewrite files;
if that is not intended, replace the broad rule with an exact `--check` rule or
a carefully reviewed Cargo/fmt grammar.

```bash
git diff --check -- Cargo.lock
cargo tree --locked -i serde_core@1.0.230 --depth 0
cargo tree --locked -i serde_derive@1.0.230 --depth 0
```

**Analysis:** The sample covers `git diff --check`; it has no `cargo tree` rule.
Exact rules for the two fixed calls work today. If this pattern recurs, a Cargo
`tree` grammar with reviewed `--locked`, `-i` and `--depth` identities could
cover changing package operands, while rejecting unreviewed options and other
subcommands. An `only_arguments` allow-list alone does not require `--locked`;
requiring it needs an additional condition. Cargo configuration, dependency
resolution, caches and network behavior still need review; `--locked` is not a
general no-side-effects flag.

```bash
set -o pipefail
cargo llvm-cov report --quiet | tail -3
```

**Analysis:** The extractor already walks pipelines; the sample's `set`
grammar/rule covers `pipefail`, and its `tail` rule covers legacy `-3`. The
[configuration reference](../configuration.md#bash-command-rules) incorrectly
says `set` has no grammar, contradicting its own description of the supported
subset; that statement needs correction. Only `cargo llvm-cov report --quiet`
needs an exact rule for this fixed invocation.
A recurring use case could justify a reviewed `llvm-cov report` grammar, excluding
other subcommands and output/open options unless explicitly wanted. The report
uses prior coverage data and may write intermediate artifacts; Cargo configuration
and external tools remain outside the guarantee. Do not blanket-approve
`cargo llvm-cov **`, which also covers test, run and clean operations.
