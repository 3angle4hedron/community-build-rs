# Changelog

## v0.1.2 — 2026-12-19

### Changed

- Community fix #3: Add loop_banner helper to src/lib.rs


## v0.1.1 — 2026-12-19

### Changed

- Community fix #1: docs: add autonomous agent loop smoke note


## 0.1.0

- `community-build scan [--repo OWNER/NAME]… [--local-only] [--json]`: open GitHub issues +
  open local errfix reports into one signal list, saved to `~/.local/share/community-build/signals.json`.
- `community-build plan --repo R --from-issues 12,34 [--local] [--note TEXT] [--json]`: sends the
  selected signals to the master brain (`http://127.0.0.1:8642/v1`, model `hermes-agent`) and
  validates the returned JSON plan (branch prefix, repo-relative paths, size limit, version bump).
- `community-build build --plan ID [--workdir DIR] [--apply] [--dry-run] [--no-pr] [--json]`:
  branch, write, `cargo fmt` / `clippy -D warnings` / `test` / `doc`, commit, push, `gh pr create`.
  Dry-run by default; a failing gate stops before commit/push and exits 2.
- `community-build release --repo R [--bump patch|minor|major] [--apply] [--json]`: version bump in
  `Cargo.toml`, CHANGELOG section, `chore(release): vX.Y.Z`, push, annotated tag, push tag.
- `community-build status [--json]`: state, saved plans, last actions.
- Minimal loopback HTTP client for the master brain (stdlib TCP, no TLS); chunked and
  content-length bodies; JSON extracted from fenced or wrapped replies.
- OG Hermes plugin `community-build`: slash `/community`, CLI `hermes community`.
- Skill `engineering/community-build`.
- Tests: 15 unit + 5 integration against a mock master-brain HTTP server.
