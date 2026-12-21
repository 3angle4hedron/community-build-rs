---
name: community-build
description: "Use when driving the community loop: scan issues and build requests, ask the master brain for a plan, build a gated PR, or cut the next version."
version: 1.0.0
author: community-build-rs contributors
license: MIT OR Apache-2.0
platforms: [linux]
metadata:
  lobotomy:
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
community-build scan --repo Lobotomy-Labs/<repo> --json
community-build plan --repo Lobotomy-Labs/<repo> --from-issues 12,34
community-build build --plan <id> --dry-run --json
community-build build --plan <id> --workdir <checkout> --apply
community-build release --repo Lobotomy-Labs/<repo> --bump patch      # dry-run
community-build release --repo Lobotomy-Labs/<repo> --bump patch --apply
community-build agent [--repo R ...] [--workdir DIR] [--apply] [--json]   # auto-fix labelled issues
community-build install-systemd --enable                              # 15-min user timer
community-build status --json
```

## Rules

- Dry-run first; `--apply` is the only write path.
- The master brain is the default Lobotomy Labs profile API: `http://127.0.0.1:8642/v1`, model
  `lobotomy-agent`; key from `COMMUNITY_BUILD_BRAIN_KEY` or `API_SERVER_KEY` in `~/.lobotomy/.env`.
  Model `default` is rejected (`unknown_execution`); use `lobotomy-agent` or the id `/v1/models` lists.
- `build --apply` needs a clean workdir on `main`. Red gates leave the branch local and exit 2.
- `release --apply` bumps Cargo.toml + CHANGELOG, pushes main, pushes the annotated tag; the
  repo's `release.yml` publishes the release. Never hand-edit a published release.
- **Credit the people behind the change.** Every release section carries a `### Thanks` block
  citing the issue reporter, the PR / community-fork owner and every commit author in the merged
  PR; `release --credit <login>` (repeatable) adds anyone else. The same section goes into
  CHANGELOG.md and RELEASE_NOTES.md, which the release workflow publishes as the GitHub release
  body.
- **A prose plan cannot be applied.** `build --apply` refuses a plan whose changes carry only a
  `note`/`summary` and no file content (`writes []`, repo untouched). When the master brain returns
  notes, re-ask with the concrete requirement: for every changed file give the path and the full
  new content (or an exact old/new patch), not a description — then `build --dry-run` should list
  the writes before `--apply`.
- **`agent` is the autonomous loop.** It picks open issues labelled `bug`+`errfix`+`auto-fix`,
  plans with the context pack, branches, applies content/patches, runs fmt/clippy/test/doc,
  commits with `-s`, pushes, opens a PR, waits for CI, squash-merges on green, comments the issue,
  bumps version + tag and waits for the release. Dry-run unless `--apply`.
- **Bad brain diff or note-only plan → headless agent fallback.** If a patch fails
  `git apply --check`, the branch is reset and the edit is delegated to `lobotomy -z` with
  `lobotomy -z` with `LOBOTOMY_PROFILE=default` (then claude/codex; `--delegate` overrides). This is how a real
  brain failure still ships a PR.
- **Retry caps + budget + kill switch.** `COMMUNITY_BUILD_MAX_ATTEMPTS` (default 3) marks an
  issue `needs-human` after repeated failures; `COMMUNITY_BUILD_MAX_ISSUES` (default 5) caps a
  pass. Failures comment on the issue; exhausted/red-CI issues get the `needs-human` label.
  `COMMUNITY_BUILD_KILL=1` or `~/.local/share/community-build/KILL` stops a pass (exit 0).
- **Timer.** `install-systemd --enable` installs a 15-minute user timer whose service sets
  `COMMUNITY_BUILD_REPOS` to the public Lobotomy-Labs repo list and runs `agent --apply`.
- **The plan is only as good as the issue text.** Issues opened from the error reporter carry a
  signature hash + sanitised log excerpt; quote them at the master brain verbatim so the plan targets
  the real stack frame instead of generic advice.
- State and plans: `~/.local/share/community-build/`.
- Never sweep another worker's dirty files into the commit; stage only the plan's paths.
- Report what the gates printed; a plan is not a merge.

## Verification

```sh
community-build status --json
systemctl --user list-timers community-build-agent.timer
cargo test --locked          # in the repo you are changing (agent_apply.rs proves mock diff -> PR body -> release)
```

## Lessons learned


<!-- absorbed 2026-12-18 -->
- 2026-12-18 — The autonomous agent must create commits with `git commit -s` (signed-off-by) and a Conventional Commit PR title, because `community.yml` enforces both on pull requests and `pr merge --squash` cannot proceed on a red `dco`/`title` check. Evidence: real agent run PR #2 showed checks `rust=SUCCESS, dco=SUCCESS, title=SUCCESS, welcome=SKIPPED`.
- 2026-12-18 — `release --apply` / `agent` release must bump the root package version in `Cargo.lock` alongside `Cargo.toml`, because `release.yml` runs `cargo test --locked --release` and fails on a stale lock file version. Evidence: v0.1.1 release workflow published `community-build-v0.1.1-x86_64-linux` + `SHA256SUMS.txt` after `apply_in_dir` rewrote both files.
<!-- absorbed 2026-12-18 -->
- 2026-12-18 — Before asking the master brain for a plan, send a context pack with the real HEAD contents of every file the issue names (plus tracked file list and recent git log) and require full new file text or a unified diff; without it the model returns note-only plans that apply cannot patch. Evidence: with 4565 bytes of context (src/lib.rs at HEAD) the brain returned a 687-byte unified diff that passed `git apply --check` and produced merged PR #4 / release v0.1.2.
