---
name: community-build
description: "Use when driving the community loop: scan issues and build requests, ask the master brain for a plan, build a gated PR, or cut the next version."
version: 1.0.0
author: community-build-rs contributors
license: MIT OR Apache-2.0
platforms: [linux]
metadata:
  hermes:
    tags: [community, updater, release, github, issues, master-brain]
    category: engineering
    related_skills: [errfix, github, repo-ci-release-template]
---

# community-build

Community release loop: issues, feature requests and build requests -> master brain plan ->
branch -> gates -> PR -> next-version release.

## Use it when

- Hunter or a contributor says "build what the community asked for", "turn issue 12 into a PR",
  "what are people asking for in <repo>", "cut the next version", "run the community loop".
- You need a planned, reviewed change from GitHub issues + local errfix reports.

## Commands

```sh
community-build scan --repo Hermes-cli-rs/<repo> --json
community-build plan --repo Hermes-cli-rs/<repo> --from-issues 12,34
community-build build --plan <id> --dry-run --json
community-build build --plan <id> --workdir <checkout> --apply
community-build release --repo Hermes-cli-rs/<repo> --bump patch      # dry-run
community-build release --repo Hermes-cli-rs/<repo> --bump patch --apply
community-build status --json

# autonomous loop: issues labelled bug + errfix + auto-fix -> plan -> fix -> gates -> PR -> CI -> merge -> release
community-build agent --repo Hermes-cli-rs/<repo> --json                 # dry-run
community-build agent --repo Hermes-cli-rs/<repo> --apply --once        # one full pass
community-build agent --repo Hermes-cli-rs/<repo> --apply --watch --interval 300
community-build install-systemd --enable                                # user service + timer
```

## Rules

- Dry-run first; `--apply` is the only write path.
- The master brain is the default Hermes profile API: `http://127.0.0.1:8642/v1`, model
  `hermes-agent`; key from `COMMUNITY_BUILD_BRAIN_KEY` or `API_SERVER_KEY` in `~/.hermes/.env`.
  Model `default` is rejected (`unknown_execution`); use `hermes-agent` or the id `/v1/models` lists.
- `build --apply` needs a clean workdir on `main`. Red gates leave the branch local and exit 2.
- `release --apply` bumps Cargo.toml + CHANGELOG, pushes main, pushes the annotated tag; the
  repo's `release.yml` publishes the release. Never hand-edit a published release.
- State and plans: `~/.local/share/community-build/`.
- Never sweep another worker's dirty files into the commit; stage only the plan's paths.
- Report what the gates printed; a plan is not a merge.
- The agent loop is dry-run unless `--apply`. Kill switch: `COMMUNITY_BUILD_KILL=1` or
  `~/.local/share/community-build/KILL` (checked before every step; exits 0 with
  `killed: true`). State: `~/.local/share/community-build/agent-state.json`.
- The agent only starts from a clean checkout on `main`; it commits with `commit -s` (DCO),
  merges only on green CI (`gh pr merge --squash`), then bumps Cargo.toml + Cargo.lock +
  CHANGELOG and pushes the annotated tag; it waits for `release.yml` to publish the release.
- The master-brain prompt includes a context pack (tracked files, recent log, HEAD contents of
  referenced files) and demands concrete edits: full file text in `changes[].content` or a
  unified diff in `changes[].patch`, plus `commit_message` and optional `test_commands`.
  Note-only replies trigger one corrective retry; if still note-only the agent delegates to
  `claude -p` / `codex exec` headless (`--delegate auto|claude|codex|local`).
- Every path (including diff `+++ b/<path>`) must stay inside the repo; diffs are checked with
  `git apply --check` before any write; only safe `cargo` commands are accepted in
  `test_commands`; PR opens only after all gates pass.

## Verification

```sh
community-build status --json
cargo test --locked          # in the repo you are changing
```
