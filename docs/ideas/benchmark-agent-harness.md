# Benchmark Agent Harness

## USER 1

I haven an agent harness and want it to be listed/tested in web sites that list/compare/rate agent
harnesses. Be research for such websites and how an agent harness can be added or how to request
listing/rating it.

## ASSISTANT 2

I'll research websites that list, compare, or rate agent harnesses and how to get yours listed. Let
me search for the most relevant directories, benchmarks, and review platforms. Good initial results.
Let me now dig into the key platforms to find submission instructions and contact details. Here's a
breakdown of the main websites that list, compare, or benchmark agent harnesses, plus exactly how to
get yours added or tested on each.

---

## 1. Curated Directories & Comparison Lists

These sites catalog and rank harnesses editorially or by community votes. Getting listed is usually
a matter of submitting project details.

| Site | What it is | How to submit |
|------|-----------|---------------|
| **Best-of-Agent-Harnesses** (GitHub) | The largest curated, ranked list of agent harnesses (187+ projects). Rescored weekly with stars, autonomy, and recovery metrics [3]. | Open a GitHub issue with the repo URL, category, and description, **or** submit a pull request against `scripts/generate.py` in the repository [3]. Early projects can land on the “On the radar” section and graduate into the ranked list. |
| **AI Agents Directory** | A marketplace/discovery engine for AI agents and frameworks with category filters and side-by-side comparisons [4]. | Use the web form at `aiagentsdirectory.com/submit-agent`. You can paste a product URL and the form auto-drafts the listing. Free and premium sponsored placements are available [4]. |
| **AI Agents Info** (aiagentsinfo.com) | A research lab and directory that publishes original benchmark reports and an agent directory [1]. | Click “Submit free” on the site to request a listing. |
| **Agent Skills Hub** | A developer-focused directory with security reviews, install guides, and an interactive harness leaderboard/cost calculator [from search]. | Use their sponsor/showcase flow (`agentskillshub.dev/sponsor/`) or contact them to list an open-source repository for review. |

---

## 2. Benchmark & Leaderboard Platforms

These sites **run your harness against standardized tasks** and publish pass rates, costs, and speed
rankings. This is where you get objective ratings.

| Platform | What it tests | How to get rated |
|----------|--------------|------------------|
| **Harness Leaderboard** (Hugging Face — harness-hub) | Compares coding-agent harnesses on the same models. Community-driven [9]. | Open a new Discussion or Pull Request on the `harness-hub/harness-leaderboard` Hugging Face Space. Title it something like *“Add community harness: [Name] v[version]”* and include the repo URL, license, and language/runtime [9]. |
| **FrontierHarness Eval** | Open benchmark of 21+ harnesses on 5 models and 62 tasks in SE, science, data, ML, and security. Reports pass rate, cost, and speed [6]. | Click the **“Submit your harness”** link on `frontierharness.org`. The benchmark runs via the Harbor framework; you typically need to integrate your harness with Harbor so it can be executed reproducibly against their pinned task set [6]. |
| **Harness Arena** (MindStudio) | Head-to-head blind judging platform where the community scores harness outputs on real tasks [2]. | Sign in to the arena, choose **“new benchmark”** in the sidebar, upload a dataset (or use preloaded tasks), pick at least two harnesses to compare, select a model, and submit for evaluation [2]. |
| **SWE-bench Leaderboards** | The standard benchmark for software-engineering agents: real GitHub issues, Docker harness, verifier-based grading [7]. | Use the **`sb-cli`** tool to submit predictions to the SWE-bench API, then open a Pull Request to the `experiments` repository with a `README.md` and `metadata.yaml` describing your harness. Email `support@swebench.com` if you need quota for the test split [7]. |
| **HAL — Holistic Agent Leaderboard** (Princeton) | Standardized, cost-aware, third-party leaderboard across 9 benchmarks (GAIA, SWE-bench, CORE-Bench, etc.). Shows cost-performance trade-offs and reliability [8]. | Click **“Add Agent”** or **“Submit an Agent”** on `hal.cs.princeton.edu`. HAL runs your agent itself via their evaluation harness, so you submit agent code/configurations rather than just results [8]. |
| **GAIA Leaderboard** (Hugging Face) | Multi-step assistant benchmark requiring reasoning, web browsing, and tool use [10]. | Use the submission interface on the Hugging Face Space (`gaia-benchmark/leaderboard`). There is a “Submit a new model for evaluation” option on the page [10]. |

---

## 3. Review & Comparison Blogs / Indexes

These produce editorial “best of” roundups and side-by-side feature tables. There is usually no
formal submission form, but you can request coverage:

- **LangChain / Firecrawl / Builder.io “Best AI agent frameworks” guides** — Periodically updated
  editorial lists. Reach out to the authors or maintainers on GitHub/X/LinkedIn with a concise pitch
  and a working demo.
- **Artificial Analysis Coding Agent Index** — A composite score built from FrontierCode-AA,
  Terminal-Bench, and SWE-Atlas-QnA. Getting rated here typically requires appearing on the
  underlying benchmarks (e.g., FrontierHarness, Terminal-Bench).

---

## Recommended order of action

1. **Quick win — directory presence**: Submit to **AI Agents Directory** [4] and open an issue/PR on
   **Best-of-Agent-Harnesses** [3] so buyers and researchers can discover you.
2. **Credibility — benchmark scores**: Integrate with **Harbor** and submit to
   **FrontierHarness Eval** [6] for a public pass-rate/cost score, or run **SWE-bench** via `sb-cli`
   [7] if you are a coding agent.
3. **Academic/robust validation**: Submit your agent to **HAL** [8] and **GAIA** [10]; these require
   agent-code submission and provide cost-controlled, third-party results.
4. **Community comparison**: Open a discussion on **Harness Leaderboard** [9] and consider running a
   custom benchmark on **Harness Arena** [2] to generate blind, community-judged ratings.

If you share a brief description of your harness (e.g., coding agent, personal assistant,
multi-agent orchestrator) and whether it is open-source, I can narrow this down to the 2–3
highest-leverage platforms for your specific case.

## USER 3

This is my harness: <https://github.com/manuel-koch/ylva>

## ASSISTANT 4

Great — **Ylva** is a Rust-based TUI/CLI agent-harness with multi-provider support, subagent
orchestration, tool-approval sandboxing, and session persistence. It fits squarely into the
“terminal coding agent / personal agent runtime” category.

Because Ylva is early-stage (0 stars, source-only install, macOS-first) but well-documented and
Apache-2.0 licensed, here is the concrete action plan I’d recommend, ordered by effort vs. impact.

---

## Immediate wins (low effort, high visibility)

### 1. Best-of-Agent-Harnesses — curated list

This is the most popular dedicated agent-harness list (1.8k stars, 187+ projects). Ylva belongs in
the **“Coding agent products (IDEs, CLIs, full suites)”** or **“Personal agent runtimes”** section.

**How to submit:**

- Go to: `https://github.com/RyanAlberts/best-of-Agent-Harnesses`
- Open a **New Issue** titled: *“Add harness: Ylva (Rust TUI/CLI agent harness)”*
- Include:
  - Repo URL: `https://github.com/manuel-koch/ylva`
  - Category suggestion: *Coding agent products* or *Personal agent runtimes*
  - Short description: *Rust TUI and CLI agent-harness with multi-provider support, subagent
    scheduling, tool-approval sandbox, and persistent sessions.*
  - License: Apache-2.0
  - Language: Rust

Alternative: submit a PR against `scripts/generate.py` if you are comfortable with the repo
structure.

### 2. AI Agents Directory — marketplace listing

Good for buyer/discovery traffic. They have a free tier.

**How to submit:**

- Go to: `https://aiagentsdirectory.com/submit-agent`
- Paste your repo URL into the AI-assist field; it will auto-draft the listing.
- Select categories like *AI Agent Framework*, *Coding Agents*, *CLI Tools*
- Pick **Open Source** and **Free**
- Upload a logo (even a simple text-based icon helps)

### 3. Harness Leaderboard (Hugging Face) — community benchmark

This is the easiest way to get Ylva objectively compared against Claude Code, Codex CLI, Pi,
OpenCode, etc. on the same models.

**How to submit:**

- Go to: `https://huggingface.co/spaces/harness-hub/harness-leaderboard/discussions`
- Click **“New discussion”**
- Title it: `Add community harness: Ylva v0.x.x`
- Include:
  - GitHub URL: `https://github.com/manuel-koch/ylva`
  - Language/runtime: Rust (compiled CLI/TUI)
  - License: Apache-2.0
  - Headless support? (Can it run without the TUI for benchmarking?)
  - Native ATIF or Harbor adapter? (If not, note that it runs via CLI)
  - Any existing benchmark results (even informal)

> **Note:** The Harness Leaderboard runs evaluations automatically, so they will likely need a way
> to invoke Ylva headlessly. If `ylva` can accept a task file or run non-interactively via CLI
> flags, mention that explicitly.

---

## Medium effort (benchmarking & ratings)

### 4. Harness Arena (MindStudio) — blind community judging

If you want human-rated comparisons against other harnesses on real tasks.

**How to submit:**

- Go to: `https://arena.frontierharness.org/participate/` (or
  `https://www.mindstudio.ai/blog/harness-arena-run-own-benchmark`)
- Sign in
- Create a **New Benchmark**, upload a small task dataset (or use preloaded coding tasks)
- Select Ylva + 1–2 competitor harnesses (e.g., Claude Code, Codex CLI)
- Pick a model (e.g., Claude Sonnet, GPT-4o)
- Submit and ask the community (or your network) to judge the outputs blind

### 5. FrontierHarness Eval — open coding benchmark

This is the gold-standard for coding-agent harness benchmarking (62 tasks, pass rate + cost +
speed). However, there is a catch:

- FrontierHarness runs via the **Harbor** framework (`harbor run -d frontier-harness-eval/...`)
- It expects reproducible, headless execution, typically in Docker/Linux
- Ylva is currently **macOS-only** with source-only installation

**Next step:** If you want FrontierHarness coverage, you’d need to either:

- Add Linux support and a Docker/headless mode, **or**
- Contact the FrontierHarness team via the **“Submit your harness”** link on `frontierharness.org`
  and ask if they support macOS runners or custom adapters

### 6. Agent Skills Hub — developer directory

Lists harnesses with security reviews and install guides.

**How to submit:**

- Go to: `https://agentskillshub.dev/sponsor/` or look for their tool submission process
- Ylva’s built-in `AGENTS.md` / `CLAUDE.md` support and skill-loading (`load_skill`) make it a
  natural fit for their ecosystem

---

## Higher effort (academic/rigorous validation)

### 7. HAL (Holistic Agent Leaderboard — Princeton)

HAL is a third-party, cost-aware leaderboard across 9 benchmarks (GAIA, SWE-bench, Mind2Web, etc.).
They evaluate the **agent code itself**, not just results.

**How to submit:**

- Go to: `https://hal.cs.princeton.edu/`
- Click **“Add Agent”**
- You submit your agent configuration/code and they run it
- Good fit because Ylva is a harness, not just a model wrapper, and HAL specifically measures
  harness + model pairings

### 8. SWE-bench Leaderboard

If Ylva can resolve real GitHub issues via its tool loop (bash, file edit, search).

**How to submit:**

- Follow the `sb-cli` workflow: `https://www.swebench.com/sb-cli/submit-to-leaderboard/`
- You need to generate predictions JSON on SWE-bench Verified or SWE-bench Pro
- Then fork the `experiments` repo and open a PR
- Note: This is a significant integration effort (needs Docker, issue resolution loop, patch
  generation)

---

## My recommended priority order for Ylva specifically

| Priority | Platform | Why | Effort |
|----------|----------|-----|--------|
| **1** | Best-of-Agent-Harnesses | Exact audience; discoverability boost | 10 min (open issue) |
| **2** | AI Agents Directory | SEO/directory presence; free | 15 min (web form) |
| **3** | Harness Leaderboard (HF) | Objective comparison; credibility | 15 min (open discussion) |
| **4** | Harness Arena | Community-judged blind ratings | 1–2 hours (set up benchmark) |
| **5** | HAL | Academic rigor; multi-benchmark | 2–4 hours (integration) |
| **6** | FrontierHarness / SWE-bench | Coding benchmark prestige | High (needs Linux/CI headless support) |

---

## Quick practical tips before you submit

1. **Add a screenshot or ASCII cast** to your README. Listings with visuals get clicked more. Tools
   like `vhs` or `asciinema` work well for TUIs.
2. **Clarify headless mode**: If Ylva can run non-interactively (e.g.,
   `ylva --headless --task-file task.md`), say so explicitly. Benchmark platforms need this.
3. **Add a one-line install script** beyond `cargo install --path .`. Even a simple
   `cargo install --git https://github.com/manuel-koch/ylva` lowers friction for evaluators.
4. **Tag a release**: `v0.1.0` via GitHub Releases makes you look more stable than a raw commit
   hash.

Would you like me to draft the exact text for the GitHub issue to Best-of-Agent-Harnesses or the
Hugging Face Harness Leaderboard discussion?

## USER 5

Ylva runs tui and headless and it has releases.

## ASSISTANT 6

Perfect — that removes two major barriers for benchmarks and listings.

Here is the updated priority list now that Ylva is **headless + released**:

| Priority | Platform | What changed |
|----------|----------|--------------|
| **1** | **Harness Leaderboard** (Hugging Face) | 🟢 You now qualify. They run harnesses headlessly and need a release tag to pin. |
| **2** | **Best-of-Agent-Harnesses** | 🟢 Straightforward listing request. |
| **3** | **AI Agents Directory** | 🟢 Standard web form. |
| **4** | **Harness Arena** | 🟢 Can run headless against preloaded coding tasks. |
| **5** | **FrontierHarness Eval** | 🟡 Still needs Linux/Docker verification, but headless mode makes it feasible. Contact them. |
| **6** | **HAL** | 🟢 Can now submit agent code for third-party eval across 9 benchmarks. |
| **7** | **SWE-bench** | 🟢 Headless + releases = you can run the benchmark and submit via `sb-cli`. |

---

## Ready-to-paste drafts

Pick one and I’ll finalize it, or I can do both:

**A. GitHub Issue — Best-of-Agent-Harnesses** (30 seconds to submit)  
**B. Hugging Face Discussion — Harness Leaderboard** (30 seconds to submit)  

Which one do you want first, or should I draft **both** for you to copy-paste right now?

## USER 7

Are test scenarois publicly available ? I want to check if ylva can handle the tasks before
submitting my agent harness. How to prepare before submitting it?

## ASSISTANT 8

Great question. Let me check which benchmark tasks are public and how their evaluation protocols
work, so you can test-drive Ylva locally before submitting. Yes — many of the benchmark tasks are
public, and you can run them locally before submitting Ylva. Here is exactly what is available and
how to prepare.

---

## Which test scenarios are publicly available?

| Benchmark / Platform | Are tasks public? | Where to find them | How to run locally |
|----------------------|-------------------|-------------------|-------------------|
| **FrontierHarness Eval** | ✅ **Fully public** — 62 terminal-based tasks | GitHub repo `frontier-harness-eval/eval` [1]. Task definitions are in `datasets/`; you can inspect them with `harbor download <package>@<digest>`. | Install `uv` + Harbor + Runta CLI, then run: `harbor run -d frontier-harness-eval/frontier-harness-eval@v1.1.0 -a oracle -e runta -l 1` [1]. Replace `oracle` with your Ylva adapter. |
| **Harness Leaderboard** (HF) | ⚠️ **Partially public**. The leaderboard runs **Terminal-Bench 2.1** and **DeepSWE v1.1**. All trajectories (~2.4 TB) are in a public bucket and browsable via the Trajectory Analyser API [4]. | Terminal-Bench tasks are public. DeepSWE instances are public on Hugging Face (`datasets/SWE-bench/SWE-bench_Verified` is the closest public analog). | You can query the Trajectory Analyser API to see exactly what tasks look like and how other harnesses fail [4]. Full task datasets for Terminal-Bench can usually be pulled from its own repository. |
| **SWE-bench** | ✅ **Fully public** — 500 verified instances | Hugging Face Dataset: `SWE-bench/SWE-bench_Verified` [2]. Each row has the issue text, base commit, and test patch. | Run via Docker with the `swebench` harness or `sb-cli`. See `www.swebench.com/SWE-bench/guides/evaluation/`. |
| **HAL (Princeton)** | ✅ Uses public benchmarks | GAIA, SWE-bench Verified Mini, AssistantBench, TAU-bench, etc. All are already public datasets. | Follow HAL's `hal-harness` GitHub repo to run their unified harness on any of these benchmarks. |
| **Harness Arena** (MindStudio) | ⚠️ **Preloaded tasks are public**; custom tasks require upload | You can browse the battle log and judge existing tasks without an account. | Sign in, pick preloaded coding tasks, select Ylva + a competitor, and submit. |

---

## How to prepare Ylva before submitting

### 1. Fix the platform blocker (critical)

Ylva is currently **macOS only**; Linux is “unverified” [from your README].  
Every major benchmark runs harnesses inside **Linux containers/Docker** (FrontierHarness, Harness
Leaderboard, SWE-bench, HAL).  
**Action:** Verify Ylva compiles and runs on Linux, or provide a Docker image that runs it
headlessly. Without this, most platforms cannot evaluate it.

### 2. Ensure headless mode is robust

Benchmarks run batch jobs without a TTY. Make sure Ylva can:

- Accept a task prompt/file via CLI flags (e.g., `ylva --headless --task-file task.md`)
- Run the full loop without opening the TUI
- Exit with a non-zero code on failure and zero on success
- Time out gracefully (benchmarks enforce task-level timeouts)

### 3. Smoke-test against public tasks yourself

**Easiest first step — FrontierHarness (1 task):**

```bash
# Install dependencies
curl -LsSf https://astral.sh/uv/install.sh | sh
uv tool install "harbor[runta]"
npm install -g @runta/runta-cli   # or brew install runta-dev/tap/runta

# Run 1 public task with Ylva
export RUNTA_CONFIG=~/.config/runta/config.toml
harbor run -d frontier-harness-eval/frontier-harness-eval@v1.1.0 \
  -a <your-ylva-agent-config> -e runta -l 1 \
  --override-storage-mb 32768
```

If that passes, run the full 62 by removing `-l 1` [1].

**Second step — SWE-bench Verified (5–10 issues):** Pull the dataset and try resolving a few issues
locally to verify Ylva’s git/bash/file-edit loop works in a Dockerized repo.

### 4. Check tool compatibility

Benchmarks expect these tools to work well:

- **bash/shell** — with long-running commands (builds, tests)
- **file read / edit / write** — diff-returning edits reduce re-reads by models
- **search / grep** — regex search across repo
- **web_search / web_fetch** — for Terminal-Bench and GAIA tasks
- **spawn_subagent** — used in some arenas

From the Harness Leaderboard analysis: harnesses that return **diffs after edits** and
**truncate long output** (head+tail) score significantly higher [4].

### 5. Prepare submission artifacts

**For Harness Leaderboard (HF):**

- Open a **Discussion** on `harness-hub/harness-leaderboard` titled
  *“Add community harness: Ylva vX.Y.Z”* [9]
- Include: repo URL, license (Apache-2.0), language (Rust), headless mode confirmation, latest
  release tag
- They are designing a `community/<id>/manifest.json` format for automated checks [3]; if available
  by the time you submit, use it.

**For FrontierHarness Eval:**

- Contact them via the **“Submit your harness”** link on `frontierharness.org` [6]
- You will need a Harbor adapter so `-a <ylva>` works in their runner
- Be ready to run all 62 tasks × 4 attempts

**For SWE-bench:**

- Use `sb-cli` to generate `preds.json`
- Fork the `experiments` repo and open a PR with `README.md` + `metadata.yaml` [7]

### 6. Polish before submitting

- **One-line install:** `cargo install --git https://github.com/manuel-koch/ylva` lowers friction.
- **Tagged release:** You already have releases — make sure the latest is stable.
- **README screenshot:** Add an `asciinema` or `vhs` cast; listings with visuals get more clicks.
- **AGENTS.md / CLAUDE.md support:** Ylva already reads these — mention it; directories love
  harnesses that support instruction files.

---

## Recommended prep order

| Step | Action | Effort |
|------|--------|--------|
| 1 | **Make Ylva run on Linux** (or in Docker) | 2–4 hours |
| 2 | **Run 1 FrontierHarness task locally** | 30 min |
| 3 | **Run 5 SWE-bench Verified issues locally** | 1–2 hours |
| 4 | **Open HF Harness Leaderboard Discussion** | 15 min |
| 5 | **Run full FrontierHarness 62-task suite** | 2–4 hours |
| 6 | **Submit to FrontierHarness + SWE-bench** | 1 hour |

If you want, I can draft the exact body text for the Harness Leaderboard Discussion post, or help
you write a manifest/adapter stub for Harbor.

## USER 9

Can your one-line cargo install be adapted to install latest or known released version instrad of
HEAD?

## ASSISTANT 10

Yes — there are several ways to make `cargo install` pull a **pinned release** instead of `HEAD`.
Here are the practical options, from easiest to most robust:

---

## Option 1: Use `--tag` (immediate, no extra work)

```bash
cargo install --git https://github.com/manuel-koch/ylva --tag v0.1.0
```

Add `--locked` to respect the exact dependency versions from `Cargo.lock` at that tag:

```bash
cargo install --git https://github.com/manuel-koch/ylva --tag v0.1.0 --locked
```

**For your users:** You can publish a one-liner that dynamically picks the latest tag:

```bash
cargo install --git https://github.com/manuel-koch/ylva --tag $(curl -s https://api.github.com/repos/manuel-koch/ylva/releases/latest | jq -r '.tag_name')
```

---

## Option 2: Publish to crates.io (best UX)

If you publish Ylva to crates.io, users can simply:

```bash
cargo install ylva
```

`cargo install` from crates.io **defaults to the latest published version** (not HEAD), and
`--locked` pins dependencies.

**Trade-off:** Requires setting up crates.io publishing in your CI (e.g., via `release-plz`, which
you already have configured in the repo).

---

## Option 3: Provide pre-built binaries via GitHub Releases (fastest install)

Since Ylva is a Rust CLI/TUI, many users prefer not to compile from source. You can extend your
existing `release-plz` setup to build binaries for:

- `x86_64-unknown-linux-gnu`
- `aarch64-unknown-linux-gnu`
- `x86_64-apple-darwin`
- `aarch64-apple-darwin`

And attach them to GitHub Releases. Then users install with:

```bash
# Example using cargo-binstall (downloads pre-built binary)
cargo binstall ylva

# Or a shell one-liner
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/manuel-koch/ylva/main/install.sh | sh
```

---

## What to put in your README

If you stay with git-based installation, recommend the **tag + locked** approach:

```markdown
# Install

```bash
# Latest release (pinned)
cargo install --git https://github.com/manuel-koch/ylva --tag v0.1.0 --locked

# Or from source (HEAD, development)
cargo install --git https://github.com/manuel-koch/ylva --locked
```

```text

This signals stability to benchmark evaluators who need reproducible installs.

---

### Bottom line for benchmark submission

Directories and benchmarks (Harness Leaderboard, FrontierHarness) strongly prefer **install commands they can pin**. If you add a one-liner with `--tag` to your README, you can quote it directly in submission forms. Would you like me to update the draft submission text to use the tagged install?

### USER
So I should lea e the „—path“ install advertised by README.md ( if the git repo is already cloned and make can be run ) and additionally advertise the „—git“ install method or plain cargo install ?

### ASSISTANT
Yes — keep both, but make the distinction clear:

| Audience | Command | Why |
|----------|---------|-----|
| **Developers / contributors** (repo already cloned) | `cargo install --path . --locked` | Builds from the local working tree; useful when hacking on Ylva. |
| **End users / benchmark evaluators** (no clone needed) | `cargo install --git https://github.com/manuel-koch/ylva --tag vX.Y.Z --locked` | Installs a **pinned release** directly from GitHub without cloning. |
| **Future: crates.io users** | `cargo install ylva` | Plain install once you publish. |

### Recommended README structure

```markdown
## Installation

### From source (latest release, no clone needed)
```bash
cargo install --git https://github.com/manuel-koch/ylva --tag v0.1.0 --locked
```

## From cloned repository (for development)

```bash
git clone https://github.com/manuel-koch/ylva
cd ylva
cargo install --path . --locked
```

## Using Make (installs git hooks)

```bash
make install-git-hooks
cargo install --path . --locked
```

```text

### Key detail for benchmarks

Evaluators copy-paste install commands into Docker/CI. The `--git --tag` form is far more useful to them than `--path .`, because it works without a manual clone step. If you add it, quote that line in your Harness Leaderboard / FrontierHarness submissions.

Would you like me to draft a PR-ready README snippet?

### USER
What is harbour?

### ASSISTANT
**Harbor** is an open evaluation harness (command-line framework) designed to run agent benchmarks. In the context of agent harnesses, it is the infrastructure layer that:

- **Defines benchmark datasets** as versioned, runnable task suites (e.g., `frontier-harness-eval@v1.1.0` with its 62 terminal tasks).
- **Manages compute environments** by spinning up isolated test machines/containers for each task attempt.
- **Orchestrates agent runs** by taking your harness (e.g., Ylva), feeding it task prompts, and recording every tool call, file edit, and model interaction.
- **Grades results** using verifier scripts that check whether the agent actually solved the task, then reports pass rates, costs, speed, and full trajectories.

### Why it matters for Ylva

The **Harness Leaderboard** (Hugging Face) and **FrontierHarness Eval** both require integrating with Harbor so that your harness can be invoked as `harbor run -a <your-agent>`. It is essentially the standardized "test runner" that makes benchmark results reproducible and comparable across different harnesses.

### Quick analogy

If Ylva is the **student**, Harbor is the **exam proctor**: it hands out the same test paper to every student, watches them work in an isolated room, collects the answer sheet, and grades it objectively.

Would you like help writing a Harbor adapter stub so Ylva can plug into it?

### USER
Yes, give more hints on integrating ylva into harbor.

### ASSISTANT
Here are concrete hints for integrating **Ylva** (a Rust CLI binary) into **Harbor** (a Python evaluation framework), based on Harbor's agent architecture and how FrontierHarness Eval wraps CLI harnesses.

---

### How Harbor expects agents to work

Harbor agents implement `BaseAgent` with two key methods [1]:

```python
class BaseAgent(ABC):
    @abstractmethod
    async def setup(self, environment: BaseEnvironment) -> None: ...
    @abstractmethod
    async def run(self, instruction: str, environment: BaseEnvironment, context: AgentContext) -> None: ...
```

For **CLI harnesses** like Ylva, Harbor provides a **`command_agent.py`** pattern in FrontierHarness
Eval [2] that wraps an external binary instead of writing Python agent logic.

---

## Integration path for Ylva (recommended)

Since Ylva is a compiled Rust binary, the smoothest path is a **Harbor CLI adapter** — a thin Python
wrapper that installs Ylva and invokes it for each task.

### Step 1: Make Ylva runnable headless via CLI flags

Ensure Ylva accepts a single-shot execution mode Harbor can call:

```bash
ylva --headless \
     --task-file /workspace/instruction.md \
     --output-dir /workspace/output \
     --model-proxy-url http://localhost:4011 \
     --auto-approve-all
```

Key requirements:

- Read the task prompt from a file path (Harbor writes `instruction.md` into the environment).
- Write results/session artifacts to a known path Harbor can inspect.
- Point at Harbor's model proxy (an OpenAI-compatible endpoint, usually `127.0.0.1:4011`) instead of
  calling providers directly.
- Exit `0` on success, non-zero on failure.
- Respect timeouts (Harbor kills the container after the task timeout).

### Step 2: Create a Harbor adapter Python file

Create a file like `ylva_harbor_adapter.py` in your repo or a separate package:

```python
# ylva_harbor_adapter.py
import asyncio
import subprocess
from pathlib import Path
from harbor.agents.base import BaseAgent
from harbor.models.agent import AgentContext
from harbor.environments.base import BaseEnvironment

class YlvaAgent(BaseAgent):
    capabilities = AgentCapabilities()  # Add features as needed

    @staticmethod
    def name() -> str:
        return "ylva"

    def version(self) -> str | None:
        return "0.1.0"

    async def setup(self, environment: BaseEnvironment) -> None:
        # Install Ylva inside the sandbox if not already present.
        # Harbor environments start fresh per task, so either:
        #   - Bake ylva into a custom Dockerfile, or
        #   - Install from source here.
        install_script = [
            "cargo", "install",
            "--git", "https://github.com/manuel-koch/ylva",
            "--tag", "v0.1.0", "--locked"
        ]
        await environment.execute(install_script)

    async def run(self, instruction: str, environment: BaseEnvironment, context: AgentContext) -> None:
        # Write instruction to the path Ylva expects
        task_path = Path("/workspace/instruction.md")
        await environment.write_file(task_path, instruction)

        # Run Ylva headless
        proc = await environment.execute([
            "ylva",
            "--headless",
            "--task-file", str(task_path),
            "--model-proxy-url", "http://localhost:4011",
            "--auto-approve-all",
            "--output-dir", "/workspace/ylva_out"
        ])

        # Harbor's verifier will grade /workspace; Ylva should leave its edits there.
```

Then invoke it with:

```bash
harbor run --dataset frontier-harness-eval@v1.1.0 \
           --agent ylva_harbor_adapter:YlvaAgent \
           -e runta
```

If Harbor doesn't find it by import path, use the absolute module path or a local file reference.

### Step 3: Follow FrontierHarness's `command_agent.py` pattern [2]

FrontierHarness Eval has a simpler wrapper — `adapters/command_agent.py` that runs harnesses from
shell scripts rather than writing a custom Python class. This may be easier for a Rust binary.

Typical flow:

1. Harbor provides an install script (e.g., `scripts/install_ylva.sh`) that compiles or downloads
   the Ylva binary.
2. Harbor provides a run script (e.g., `scripts/run_ylva.sh`) that calls `ylva --headless ...`.
3. The adapter executes these scripts inside the sandbox.

Look at `frontier-harness-eval/eval/adapters/command_agent.py` for the exact interface.

### Step 4: Model proxy wiring

Harbor injects a **LiteLLM proxy** inside the sandbox at `127.0.0.1:4011` [2]. It accepts
OpenAI/Anthropic/Gemini requests and forwards them to the configured model provider. Your adapter
must tell Ylva to send all model calls to this proxy, not to real provider endpoints.

If Ylva's providers (Copilot, EdenAI, Ollama, OpenRouter) are hardcoded, you need to either:

- Add an **OpenAI-compatible custom endpoint** provider to Ylva that points to
  `http://localhost:4011`, or
- Set environment variables (e.g., `OPENAI_BASE_URL=http://localhost:4011`) that Ylva respects.

### Step 5: Trajectory format (optional but helpful)

Harbor records agent trajectories in **ATIF** format for auditing [1]. If you want full trajectory
support, your adapter should capture Ylva's session transcript and convert it to ATIF. If you only
care about pass/fail, Harbor can derive a basic trajectory from the environment logs.

---

## Specific checklist for Ylva

| What Harbor needs | What to do in Ylva |
|-------------------|-------------------|
| Headless execution | Ensure `ylva --headless` skips the TUI and runs the tool loop |
| Task input as file | Accept `--task-file` or read `instruction.md` from CWD |
| Model proxy target | Add `--model-proxy-url` or env var to override provider endpoints |
| Workspace filesystem | Make file edits in `/workspace` (or CWD) so verifier sees them |
| Timeout compliance | Exit when SIGTERM arrives; don't hang on model calls |
| Install without GUI | `cargo install --git ... --tag vX.Y.Z --locked` must work headless |
| Return code | Exit `0` if task completed, non-zero if loop error/timeout |

---

## Suggested next step

1. **Open a Discussion on the Harness Leaderboard** with a title like
   *"Add community harness: Ylva"* and ask whether they prefer:
   - A Python adapter class (like `BaseAgent`)
   - A `command_agent.py` shell-script pair
   - A `manifest.json` (their new community format) [3]

2. **Prototype locally** using Harbor's Docker environment:

   ```bash
   harbor run --dataset terminal-bench@2.0 \
              --agent path.to.ylva_adapter:YlvaAgent \
              -e docker -t hello-world/hello-world
   ```

Would you like me to draft a Python adapter stub or a shell-script adapter based on
`command_agent.py`?

## Implementation status (2026-12-31)

Notes on what the prep checklist above asked for and what Ylva now actually has. Everything here
is implemented and documented; the decision that delivered the Linux and container support is
[ADR-0011](../architecture-design-records/0011-support-linux-builds-and-local-container-runtime.md).

### Platform blocker: resolved

- **Linux is a supported platform.** Ylva is verified on macOS (arm64) and Linux (x86_64, aarch64,
  glibc); Windows stays unsupported. See
  [README status and support](../../README.md#status-and-support).
- **Native CI per architecture.** `verify-macos-arm64` on `macos-26`, `verify-linux-amd64` on
  `ubuntu-24.04`, and `verify-linux-arm64` on `ubuntu-24.04-arm` each run the full
  `make format-check`, `make lint`, `make test-coverage` (≥80% aggregate line coverage) and
  conditional `make audit` gate, with no secrets and no live-provider tests. The aggregate `verify`
  job reports success only when all three platform jobs succeed. See
  [continuous integration](../development-workflow.md#continuous-integration-and-releases).
- **Source build prerequisites on Linux** are just `gcc`, `libc6-dev`, `git`, and
  `ca-certificates` — no X11 development, OpenSSL, CMake, pkg-config or clang.

### Docker: available locally, not published

- `make build-docker` builds `ylva:local` for the host architecture from a digest-pinned Rust
  Bookworm builder into a Debian Bookworm slim runtime containing `ca-certificates`, `bash`,
  `git`, `zsh`, and `python3`. The binary is `/usr/local/bin/ylva`, run as the unprivileged
  `ylva` user (uid/gid 999) with `YLVA_HOME=/home/ylva/.ylva`, `WORKDIR /workspace`, and
  `ENTRYPOINT ["ylva"]`, so arguments pass straight through.
- **One image serves headless and interactive runs**: pass `--no-tui --prompt ...` for
  scripted runs or keep `--interactive --tty` for the TUI. See
  [Ylva in Docker](../docker.md).
- **Config and state are separated.** `config.toml` and `.env` are mounted read-only from the
  host at `/home/ylva/.ylva/profiles/<profile>/`; a per-workspace named volume at
  `/home/ylva/.ylva` holds `chats/<project_key>/<session_id>.jsonl`, locks, archives, and
  `trusted-workspaces.toml`. Never share one volume between two host workspaces — both
  `project_key` and trust keys derive from the container path `/workspace`. See
  [persistence](../persistence.md).
- **No secrets in the image or the command line.** Do not use `--env-file` or `-e`; the container
  reads the mounted profile `.env` itself. Exported variables would win over the mounted profile
  and would be inherited by child processes Ylva spawns.
- **Host-local providers need the gateway URL**: container `localhost` is not the host, so an
  Ollama on the host uses `base_url = "http://host.docker.internal:11434"` plus
  `--add-host=host.docker.internal:host-gateway`.
- **Local only.** ADR-0011 explicitly keeps container images and Linux release binaries
  unpublished, alongside the existing release-plz, GitHub-only release and no-published-binaries
  decisions. Publishing artifacts would be a separate ADR.

### Headless execution: what exists and what differs from the wish list

- Real flags are `--no-tui` (CLI mode is also selected automatically when stdout is not a
  terminal) plus `--prompt <text>`; a piped stdin is read to EOF as the initial turn when stdin is
  not a terminal. There is no `--headless`, `--task-file`, `--output-dir`, or
  `--model-proxy-url` flag. See [CLI flags](../cli-options.md#flags) and
  [prompt resolution](../cli-options.md#prompt-resolution).
- **Exit codes are a stable contract**: `0` success, `1` execution error, `2` usage/startup,
  `3` approval required but denied, `129` SIGHUP in the TUI, `130` SIGINT/SIGTERM. A denied
  approval counts as `3` but does not stop the run; headless mode denies approvals it cannot ask
  for. ctrl-c and SIGTERM stop a run cooperatively. See
  [exit codes](../cli-options.md#exit-codes).
- **Approvals must be granted per tool**: `--auto-approve-read`, `-write`, `-glob`, `-bash`,
  `-search`, `-edit`, `-web-search`, `-web-fetch`, `-spawn`, `-steer-subagent`,
  `-message-parent`. There is no catch-all flag, and a flag grants approval but not availability —
  the tool must also pass `allowed_tools`/`can_spawn`. `clarify` is not available in headless
  mode.
- **The session id is printed on stderr at exit**, which is the handle a benchmark runner needs
  for post-hoc inspection.
- **Reproducibility levers**: `--profile`, `--engine`, `--agent`, `--conversation-id` (resume) and
  `--clone`, plus isolated per-run homes via `YLVA_HOME`. A benchmark adapter should pin an
  explicit profile and engine rather than rely on environment discovery.
- **Machine-readable observability for grading and trajectories**: `YLVA_RUN_REPORT_PATH` writes
  one flat JSON run report (rewritten atomically at startup, after every completed model request
  and at exit, including `exit_code`; field-level detail in
  [run report](../cli-options.md#run-report-ylva_run_report_path)); `YLVA_TOKEN_USAGE_DUMP_PATH`
  appends one metadata-only JSONL record per model request;
  `YLVA_REQUEST_DUMP_PATH` dumps requests and responses with credentials and media redacted;
  `--log-format json` produces JSONL logs. `ylva session list --format json` and
  `ylva session export -f jsonl` (plus a manifest) expose stored transcripts to a harness.

### Harbor integration: still the real gap

- **Model proxy wiring is not solved.** The supported `provider` kinds are `copilot`, `edenai`,
  `mock`, `ollama`, and `openrouter`; there is no generic OpenAI-compatible provider kind and no
  `--model-proxy-url`. Pointing every request at Harbor's in-sandbox LiteLLM proxy therefore needs
  a provider/override design decision first. See
  [provider connections](../configuration.md#profile-configuration).
- **No Harbor adapter exists yet** — no `BaseAgent` subclass, no `command_agent.py` script pair,
  no `manifest.json`. Headless mode and the run report are the pieces an adapter would build on.
- **ATIF trajectory export is not implemented**; the closest artifacts are the JSON run report,
  the JSONL session export, and the request/token dumps listed above.

### Tool surface relative to benchmark expectations

- Available tools: `read`, `write`, `edit`, `glob`, `bash`, `search`, `web_search`, `web_fetch`,
  `load_skill`, `board_write`/`board_read`/`board_wait`, `spawn_subagent`,
  `get_subagent_status`, `steer_subagent`, `message_parent`, `agent_finish`, and `clarify` (TUI
  only). See [tool reference](../tool-reference.md).
- **`edit` does not return a diff to the model.** The model-facing result is
  `Edited '<path>': N replacement(s) made` (or `replaced lines S–E`) with structured metadata;
  the unified diff is the approval preview, not a tool result. The note above that harnesses
  returning diffs after edits score higher is therefore still an open improvement.
- **Long output is truncated with explicit flags**: `read` caps results at 256 KiB with a
  `truncated` metadata field, and `glob`/`search` report `truncated` counts plus token-budget
  trimming.
- **Manual E2E scripts can run against the image binary**: the 12 `tests/e2e/*.zsh` scripts honor
  `YLVA_BIN` (validated for existence and executability before any side effect) and
  `tests/e2e/docker-tui.zsh` is a reusable, credential-free container script that creates the
  state volume and mounts workspace plus both read-only profile files. See
  [manual E2E with the image binary](../docker.md#manual-e2e-with-the-image-binary).
- **Clipboard inside containers** works but is container-scoped: `[tui] clipboard = "auto"`
  (default) falls back to OSC 52 toward the host terminal, and a failed copy always shows a
  `✗ Copy failed …` toast. See
  [clipboard ownership on Linux](../features.md#clipboard-ownership-on-linux).

### Install and listing polish

- **Pinned install from git is implemented**: `cargo install --git
  https://github.com/manuel-koch/ylva --tag <release-tag> --locked`, with
  `cargo install --path . --locked` documented for a local checkout.
- **Still open from the earlier advice**: crates.io publishing (release-plz runs with `git_only`,
  no published crate), pre-built release binaries or `install.sh` (explicitly out of scope in
  ADR-0011), and a README screenshot or `asciinema`/`vhs` cast for directory listings.
