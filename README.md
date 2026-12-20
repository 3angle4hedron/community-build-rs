<div align="center">

# community-build-rs

**Community release loop for the Lobotomy stack — issues, feature and build requests become a master-brain plan, a branch, a gated PR and the next version.**

[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![CI](https://img.shields.io/github/actions/workflow/status/Lobotomy-Labs/community-build-rs/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Lobotomy-Labs/community-build-rs/actions/workflows/ci.yml)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square)](#license)
[![version](https://img.shields.io/badge/version-0.2.0-informational?style=flat-square)](https://github.com/Lobotomy-Labs/community-build-rs/releases/latest)

</div>

---

## What this part is

**What:** a Rust CLI and library (`community-build`) that runs the community release loop:

1. **scan** — collect open GitHub issues from Lobotomy-Labs repos (`gh issue list`) plus open local
   `errfix` error reports into one signal list.
2. **plan** — send the selected signals plus a **context pack** (tracked file list, recent git
   log, and the real file contents at `HEAD` of files the issue mentions) to the **master brain**
   (the default Lobotomy Labs profile's OpenAI-compatible API on `127.0.0.1:8642/v1`, model
   `lobotomy-agent`). The brain answers with one structured JSON plan: title, summary, branch,
   version bump, commit message, test commands, and concrete changes — full new file contents or
   unified diffs (validated with `git apply --check`), tests and risk. A note-only reply gets one
   corrective retry; aliases like `files`/`diff`/`commit` are parsed as fallback.
3. **build** — apply the plan deterministically on a `feat/…` branch in the local checkout
   (full-content writes + `git apply` patches, every path checked inside the repo), run the repo gates
   (`cargo fmt`, `cargo clippy -D warnings`, `cargo test`, `cargo doc`), commit with a Conventional
   Commit message, push and open the PR. Dry-run unless `--apply`.
4. **release** — bump the version in `Cargo.toml`, prepend the CHANGELOG section, commit
   `chore(release): vX.Y.Z`, push `main`, create and push the annotated tag; the repo's
   `release.yml` builds the artifacts and publishes the GitHub release. Dry-run unless `--apply`.

**Why:** features and fixes should come from the people using the tools. The loop gives every
issue, feature request and build request a path to a reviewed PR and a tagged release without the
maintainer doing the bookkeeping by hand, and without a bot writing to `main`.

**Autonomous loop:** `community-build agent [--apply] [--once|--watch]` picks open issues
labelled `bug`+`errfix`+`auto-fix`, plans with the master brain, applies the fix (plan content,
or `claude -p` / `codex exec` when the plan is notes-only), runs the gates, commits, opens a PR,
waits for CI, squash-merges on green, then tags and releases. Dry-run by default. Kill switch:
`COMMUNITY_BUILD_KILL=1` or `~/.local/share/community-build/KILL`. Units:
`community-build install-systemd --enable`. See [docs/AGENT-LOOP.md](docs/AGENT-LOOP.md).

**Interfaces:** `community-build scan | plan | build | release | agent | install-systemd | status`
· slash `/community` and `lobotomy community` (OG plugin)
· skill `engineering/community-build`.

**Health:** `community-build status --json`

**Depends on:** the local `lobotomy` gateway API on `127.0.0.1:8642` (master brain), `gh`, `git`,
`cargo`; optional `errfix` report store at `~/.local/share/errfix/reports.json`.

**Used by:** maintainers and contributors of every Lobotomy-Labs repo; the Lobotomy stack
(`stack.json` part, `install_order` 28).

## Install

```sh
# from a clone
sh install.sh

# or fetch the release binary + skill
curl -fsSL https://raw.githubusercontent.com/Lobotomy-Labs/community-build-rs/main/install.sh | sh
```

## Usage

```sh
# what is the community asking for?
community-build scan --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --json

# turn issues 12 and 34 into a plan (saved under ~/.local/share/community-build/plans/)
community-build plan --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --from-issues 12,34

# see what building that plan would do (no writes)
community-build build --plan <plan-id> --dry-run --json

# do it: branch, write, gates, commit, push, PR
community-build build --plan <plan-id> --apply

# next version: dry-run first, then apply
community-build release --repo Lobotomy-Labs/errfix-rs --bump patch
community-build release --repo Lobotomy-Labs/errfix-rs --bump patch --apply

# credit the people behind a community fork in the changelog section (repeatable)
community-build release --repo Lobotomy-Labs/errfix-rs --bump patch \
  --note "fix: crash on an empty config" --credit forker --credit coauthor --apply

community-build status

# autonomous loop: dry-run first, then apply (one pass), or watch until the kill switch
community-build agent --repo Lobotomy-Labs/community-build-rs --json
community-build agent --repo Lobotomy-Labs/community-build-rs --apply --json
community-build agent --repo Lobotomy-Labs/community-build-rs --apply --watch --interval 300
community-build install-systemd --enable
```

## Safety

- **Dry-run is the default** for `build`, `release` and `agent`; `--apply` is required to write.
- **Fork work** is listed by `agent` dry runs: branches on contributors' forks that are ahead of
  `main`, with their pull request, check result and next step. Read-only; never merged.
- **Retry cap + budget** for the agent: `COMMUNITY_BUILD_MAX_ATTEMPTS` (default 3 per issue),
  `COMMUNITY_BUILD_MAX_ISSUES` (default 5 per pass); failures comment on the issue and label it
  `needs-human` when retries run out or CI is red.
- **Kill switch** for the agent: `COMMUNITY_BUILD_KILL=1` or the file
  `~/.local/share/community-build/KILL` stops the pass before any gh/git call and between steps.
- **No direct push to `main`.** Builds land on `feat/…|fix/…|docs/…` branches; only a green PR
  merges. Release commits only bump the version and changelog, then tag.
- **Paths are checked** against the repo root (no absolute paths, no `..`, no `.git`).
- **The plan is validated** before anything runs: branch prefix, path shape, size limits.
- **Gates before commit**: a failing fmt, clippy, test or doc run leaves the branch local and
  exits 2; nothing is pushed.
- **Secrets stay out.** The master brain key is read from `COMMUNITY_BUILD_BRAIN_KEY` or
  `API_SERVER_KEY` in `~/.lobotomy/.env`; it is never printed or written to plan files.
- **A `--workdir` with uncommitted changes is refused** for `--apply`.

## Loop diagram

See [docs/COMMUNITY-LOOP.md](docs/COMMUNITY-LOOP.md) for the Mermaid flow and
[CONTRIBUTING.md](CONTRIBUTING.md) for how people contribute.

```text
issues / feature requests / build requests / errfix reports
        │  community-build scan
        ▼
  signals ──► master brain (default Lobotomy Labs profile, :8642)
        │  community-build plan  → plan JSON (branch, changes, bump)
        ▼
  branch ──► write ──► fmt · clippy · test · doc ──► commit ──► push ──► PR
        │  community-build build --apply                                   │
        ▼                                                                 ▼
  merge to main ──► community-build release --apply ──► tag vX.Y.Z ──► release.yml artifacts
```

## Layout

```
community-build-rs/
├── src/            agent.rs apply.rs brain.rs context.rs forks.rs gate.rs gh.rs main.rs plan.rs prompt.rs release.rs signal.rs state.rs
├── tests/          mock_brain.rs (mock master-brain HTTP server)
├── plugin/         OG Lobotomy Labs plugin (slash /community, lobotomy community)
├── skills/         engineering/community-build skill
├── docs/           COMMUNITY-LOOP.md, AGENT-LOOP.md, LABELS.md
├── deploy/         community-build-agent.service + .timer (systemd user units)
├── .github/        workflows (ci, release, audit, community), issue + PR templates
├── install.sh      build or fetch binary, install skill + plugin
├── stack-part.json self-description for lobotomy-stack
└── CHANGELOG.md  RELEASE_NOTES.md  CONTRIBUTING.md  SECURITY.md  CODE_OF_CONDUCT.md
```

## Docs

- [docs/COMMUNITY-LOOP.md](docs/COMMUNITY-LOOP.md) — the flow, the commands and the gates
- [docs/AGENT-LOOP.md](docs/AGENT-LOOP.md) — the autonomous updater, its kill switch and systemd units
- [docs/LABELS.md](docs/LABELS.md) — labels, good first issues, how work is picked
- [CONTRIBUTING.md](CONTRIBUTING.md) — fork → branch → PR, DCO, gates, releases
- [SECURITY.md](SECURITY.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- [CHANGELOG.md](CHANGELOG.md) · [RELEASE_NOTES.md](RELEASE_NOTES.md) · [stack-part.json](stack-part.json)

## Rattle core

The pure decisions live in a Rattle core (`rattle/core/src/main.rt`, Rust dialect, `--unproved`) with a Rust twin,
golden vectors and a differential sweep; `rattle/check.sh` builds the core and runs the vectors and
the sweep against the twin. See [rattle/README.md](rattle/README.md).

```sh
bash rattle/build.sh
bash rattle/check.sh
```

## License

MIT OR Apache-2.0. See [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE).

<!-- STACK:AUTO:START stack -->
<!-- generated by lobotomy-stack stack-sync; edit stack.json / POSITIONING.md / HOW-IT-WORKS.md there, then run: stack-sync apply -->
### Why this stack is better

Everything is Rust: one binary per job, egui for GUIs, no Python/Node runtimes in the stack logic and shell only glues Rust binaries. Every part stays its own repo and visible folder under one stack repo, bound by a machine-readable manifest; `stack-sync` keeps the paradigm, parts and system map live across all parts. Local models abstain until trained and verified, contracts use fixed argv and token-gated HTTP, and every claim is measured and fact-checked against code or real output — no fake consensus, no invented numbers.

#### The live stack

| Part | Role |
|---|---|
| [lobotomy-powerkit](https://github.com/Lobotomy-Labs/lobotomy-powerkit) | setup and control plane |
| [littlebit-lobotomy-rs](https://github.com/Lobotomy-Labs/littlebit-lobotomy-rs) | local skill runtime and tiny models |
| [lobby-multiplayer-rs](https://github.com/Lobotomy-Labs/lobby-multiplayer-rs) | multi-agent build board and group council |
| [free-council-rs](https://github.com/Lobotomy-Labs/free-council-rs) | free LLM tracker, key page and councils |
| [lobby-hub-rs](https://github.com/Lobotomy-Labs/lobby-hub-rs) | group-question HTTP hub |
| [lobotomy-tui-rs](https://github.com/Lobotomy-Labs/lobotomy-tui-rs) | terminal front-end |
| [researcher-loop-rs](https://github.com/Lobotomy-Labs/researcher-loop-rs) | free research worker feeding LittleBit |
| [audit-agent-rs](https://github.com/Lobotomy-Labs/audit-agent-rs) | repo and stack audit CLI |
| [powerkit-android](https://github.com/Lobotomy-Labs/powerkit-android) | one-click hub and Android app |
| [bot-avatars-rs](https://github.com/Lobotomy-Labs/bot-avatars-rs) | procedural + realistic-anime avatar generator |
| [platform-dev-rs](https://github.com/Lobotomy-Labs/platform-dev-rs) | multi-platform dev, emulation and phone CLI + skills + plugin |
| [config-ref-rs](https://github.com/Lobotomy-Labs/config-ref-rs) | agent CLI ( Code) config interop and inspector |
| [license-guard-rs](https://github.com/Lobotomy-Labs/license-guard-rs) | licence policy check and licence-writing CLI + skill |
| [host-exec-rs](https://github.com/Lobotomy-Labs/host-exec-rs) | token-gated loopback host-command bridge |
| [agent-cli-rs](https://github.com/Lobotomy-Labs/agent-cli-rs) | clean-room agentic coding CLI |
| [imgrid-rs](https://github.com/Lobotomy-Labs/imgrid-rs) | image-grid cut/pack and text-to-PNG token savings CLI + skill |
| triad-forge-rs | self-authorized security testing (web DAST, SAST sinks, LLM probes, AI-defense adversary) + SARIF and fix queue |
| secure-tree-rs | repo inventory, git-bundle backup, restore proof, encrypted single-repo snapshot and GitHub hardening CLI + skill |
| ciphersphere-rs | encrypted messaging core: identities, sealed envelopes, encrypted group state, local blind relay |
| ballast-rs | investor toolkit: measured strategies, portfolio sizing and drift, bootstrap projections, risk quiz, live quotes |
| jarvis-vr-rs | voice assistant core, VR client protocol hub and installable WebXR app for Lobotomy Labs |
| demiurge-rs | Demiurge studio core (Rust): requests, kinds, measured gate, pricing, catalogue, storefront serve/export, egui floor window |
| announce-rs | release announcer for X and LinkedIn |
| oldpy-rs | parity smoke test |
| lobotomy-port-rs | port a machine's prior AI setup into Lobotomy Labs — scan, plan, safe apply, Rust rebuild plans |
| [artbridge-rs](https://github.com/Lobotomy-Labs/artbridge-rs) | bridge and control client for 19 installed design apps |
| [token-spend-rs](https://github.com/Lobotomy-Labs/token-spend-rs) | token cost and spend analysis |
| [errfix-rs](https://github.com/Lobotomy-Labs/errfix-rs) | report errors and fix them |
| [community-build-rs](https://github.com/Lobotomy-Labs/community-build-rs) | community release loop: issues and build requests -> master brain plan -> PR -> release |
| [lane-router-rs](https://github.com/Lobotomy-Labs/lane-router-rs) | lane router: work category -> model chain, reasoning effort, fallback and picker |
| [dag-run-rs](https://github.com/Lobotomy-Labs/dag-run-rs) | DAG node runs: goal -> graph of nodes, parallel ready nodes, write-scope isolation, repair and verify |
| [skill-router-rs](https://github.com/Lobotomy-Labs/skill-router-rs) | skill router: index the shared skill library and route a task to the expert skills that fit |
| [lobotomy-parity-rs](https://github.com/Lobotomy-Labs/lobotomy-parity-rs) | parity agent group: capability snapshot, parity matrix across every Lobotomy Labs version, per-version builder agents, check/build/release, timer |
| [lobotomy-backup-rs](https://github.com/Lobotomy-Labs/lobotomy-backup-rs) | profile backup, verify and restore |
| [skill-review-rs](https://github.com/Lobotomy-Labs/skill-review-rs) | skill revision review, approve, rollback, protect |
| [gateway-trust-rs](https://github.com/Lobotomy-Labs/gateway-trust-rs) | gateway TLS pinning and credential hygiene audit |
| [context-meter-rs](https://github.com/Lobotomy-Labs/context-meter-rs) | chat context usage estimate and compaction planner |

- **How it works together:** [HOW-IT-WORKS.md](https://github.com/Lobotomy-Labs/lobotomy-stack/blob/main/HOW-IT-WORKS.md)
- **Stack manifest:** [stack.json](https://github.com/Lobotomy-Labs/lobotomy-stack/blob/main/stack.json) · stack version `0.5.0` · this part `community-build-rs` (commit record lives in stack.json, not here: a part README citing its own commit hash can never be committed in sync)
- **Self-description:** `stack-part.json` · **Canonical excerpt:** [POSITIONING.md](https://github.com/Lobotomy-Labs/lobotomy-stack/blob/main/POSITIONING.md)
<!-- STACK:AUTO:END stack -->
