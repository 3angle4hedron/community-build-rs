<div align="center">

# community-build-rs

**Community release loop for the Hermes stack — issues, feature and build requests become a master-brain plan, a branch, a gated PR and the next version.**

[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![CI](https://img.shields.io/github/actions/workflow/status/Hermes-cli-rs/community-build-rs/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Hermes-cli-rs/community-build-rs/actions/workflows/ci.yml)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square)](#license)
[![version](https://img.shields.io/badge/version-0.1.0-informational?style=flat-square)](https://github.com/Hermes-cli-rs/community-build-rs/releases/latest)

</div>

---

## What this part is

**What:** a Rust CLI and library (`community-build`) that runs the community release loop:

1. **scan** — collect open GitHub issues from Hermes-cli-rs repos (`gh issue list`) plus open local
   `errfix` error reports into one signal list.
2. **plan** — send the selected signals to the **master brain** (the default Hermes profile's
   OpenAI-compatible API on `127.0.0.1:8642/v1`, model `hermes-agent`). The brain answers with one
   JSON plan: title, summary, branch, version bump, file changes (full content), tests and risk.
3. **build** — apply the plan on a `feat/…` branch in the local checkout, run the repo gates
   (`cargo fmt`, `cargo clippy -D warnings`, `cargo test`, `cargo doc`), commit with a Conventional
   Commit message, push and open the PR. Dry-run unless `--apply`.
4. **release** — bump the version in `Cargo.toml`, prepend the CHANGELOG section, commit
   `chore(release): vX.Y.Z`, push `main`, create and push the annotated tag; the repo's
   `release.yml` builds the artifacts and publishes the GitHub release. Dry-run unless `--apply`.

**Why:** features and fixes should come from the people using the tools. The loop gives every
issue, feature request and build request a path to a reviewed PR and a tagged release without the
maintainer doing the bookkeeping by hand, and without a bot writing to `main`.

**Interfaces:** `community-build scan | plan | build | release | status`
· slash `/community` and `hermes community` (OG plugin)
· skill `engineering/community-build`.

**Health:** `community-build status --json`

**Depends on:** the local `hermes` gateway API on `127.0.0.1:8642` (master brain), `gh`, `git`,
`cargo`; optional `errfix` report store at `~/.local/share/errfix/reports.json`.

**Used by:** maintainers and contributors of every Hermes-cli-rs repo; the Hermes stack
(`stack.json` part, `install_order` 28).

## Install

```sh
# from a clone
sh install.sh

# or fetch the release binary + skill
curl -fsSL https://raw.githubusercontent.com/Hermes-cli-rs/community-build-rs/main/install.sh | sh
```

## Usage

```sh
# what is the community asking for?
community-build scan --repo Hermes-cli-rs/Hermes-Agent-Rs --json

# turn issues 12 and 34 into a plan (saved under ~/.local/share/community-build/plans/)
community-build plan --repo Hermes-cli-rs/Hermes-Agent-Rs --from-issues 12,34

# see what building that plan would do (no writes)
community-build build --plan <plan-id> --dry-run --json

# do it: branch, write, gates, commit, push, PR
community-build build --plan <plan-id> --apply

# next version: dry-run first, then apply
community-build release --repo Hermes-cli-rs/errfix-rs --bump patch
community-build release --repo Hermes-cli-rs/errfix-rs --bump patch --apply

community-build status
```

## Safety

- **Dry-run is the default** for `build` and `release`; `--apply` is required to write.
- **No direct push to `main`.** Builds land on `feat/…|fix/…|docs/…` branches; only a green PR
  merges. Release commits only bump the version and changelog, then tag.
- **Paths are checked** against the repo root (no absolute paths, no `..`, no `.git`).
- **The plan is validated** before anything runs: branch prefix, path shape, size limits.
- **Gates before commit**: a failing fmt, clippy, test or doc run leaves the branch local and
  exits 2; nothing is pushed.
- **Secrets stay out.** The master brain key is read from `COMMUNITY_BUILD_BRAIN_KEY` or
  `API_SERVER_KEY` in `~/.hermes/.env`; it is never printed or written to plan files.
- **A `--workdir` with uncommitted changes is refused** for `--apply`.

## Loop diagram

See [docs/COMMUNITY-LOOP.md](docs/COMMUNITY-LOOP.md) for the Mermaid flow and
[CONTRIBUTING.md](CONTRIBUTING.md) for how people contribute.

```text
issues / feature requests / build requests / errfix reports
        │  community-build scan
        ▼
  signals ──► master brain (default Hermes profile, :8642)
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
├── src/            brain.rs gh.rs signal.rs plan.rs prompt.rs gate.rs release.rs state.rs main.rs
├── tests/          mock_brain.rs (mock master-brain HTTP server)
├── plugin/         OG Hermes plugin (slash /community, hermes community)
├── skills/         engineering/community-build skill
├── docs/           COMMUNITY-LOOP.md, LABELS.md
├── .github/        workflows (ci, release, audit, community), issue + PR templates
├── install.sh      build or fetch binary, install skill + plugin
├── stack-part.json self-description for hermes-stack
└── CHANGELOG.md  RELEASE_NOTES.md  CONTRIBUTING.md  SECURITY.md  CODE_OF_CONDUCT.md
```

## Docs

- [docs/COMMUNITY-LOOP.md](docs/COMMUNITY-LOOP.md) — the flow, the commands and the gates
- [docs/LABELS.md](docs/LABELS.md) — labels, good first issues, how work is picked
- [CONTRIBUTING.md](CONTRIBUTING.md) — fork → branch → PR, DCO, gates, releases
- [SECURITY.md](SECURITY.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- [CHANGELOG.md](CHANGELOG.md) · [RELEASE_NOTES.md](RELEASE_NOTES.md) · [stack-part.json](stack-part.json)

## License

MIT OR Apache-2.0. See [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE).
