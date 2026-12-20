# Unreleased

- `community-build agent` dry runs list unmerged work on contributors' forks (branches ahead of
  `main`, with or without a pull request) and the planned next step for each, under `forks` in
  `--json`. Read-only: nothing is checked out, commented on or merged.

# community-build-rs v0.2.0

- Retry caps + per-pass budget; failures comment on the issue and label `needs-human` when out
  of retries or CI is red.
- `lobotomy` delegation fallback (`lobotomy -z`, default profile) when the master brain returns
  note-only plans.
- Timer service covers the public Lobotomy-Labs repo list.
- End-to-end mock-diff test: apply → branch → tests → PR body → merge → release.
- Release sections credit the people behind the change: the `### Thanks` block names the issue
  reporter, the PR / community-fork owner and every commit author in the merged PR;
  `community-build release --credit <login>` (repeatable) adds anyone else.

# community-build-rs v0.1.0

Community release loop: issues and build requests -> master brain plan -> branch -> gates -> PR ->
next-version release.

- `scan` open GitHub issues and local errfix reports into one signal list.
- `plan` asks the master brain (default Lobotomy Labs profile API, model `lobotomy-agent`) for a validated
  JSON plan: branch, changes with full content, version bump, tests, risk.
- `build` applies a plan on a branch, runs fmt/clippy/test/doc, commits, pushes and opens a PR
  (dry-run by default; failing gates stop before commit).
- `release` bumps `Cargo.toml` + CHANGELOG, commits `chore(release): vX.Y.Z`, tags and pushes so
  `release.yml` publishes the artifacts.
- Dry-run by default, path/branch validation, no secrets in outputs, `--workdir` refuses dirty trees.
- Slash `/community` + `lobotomy community`, skill `engineering/community-build`.
- Install: `curl -fsSL https://raw.githubusercontent.com/Lobotomy-Labs/community-build-rs/main/install.sh | sh`

## v0.2.1 — 2026-12-19

### Changed

- Community fix #5: docs(readme): list apply.rs and context.rs in the src tree


## v0.2.0 — 2026-12-19

### Changed

- Community loop: retry caps, pass budget, needs-human failures, lobotomy delegate, service repo list, mock-diff apply test
