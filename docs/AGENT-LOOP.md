# The autonomous agent loop

`community-build agent` turns issues labelled **`bug` + `errfix` + `auto-fix`** into a merged PR
and a tagged release without a human in the loop. Dry-run is the default; `--apply` is the only
write path.

```mermaid
flowchart TD
    A[issues labelled bug + errfix + auto-fix] --> B[community-build agent --apply]
    B --> C[kill switch check<br/>COMMUNITY_BUILD_KILL=1 or state/KILL]
    C -->|tripped| Z[stop immediately, nothing written]
    C --> D[master brain plan<br/>127.0.0.1:8642, model lobotomy-agent]
    D --> E[clean checkout on main -> branch]
    E --> F{plan has writable files?}
    F -- yes --> G[write plan files]
    F -- no --> H[delegate: claude -p / codex exec headless]
    G --> I[gates: cargo fmt, clippy -D warnings, test, doc]
    H --> I
    I -- red --> X[branch left local, status failed, exit 2]
    I -- green --> J[commit -s + push + gh pr create]
    J --> K[wait CI checks]
    K -- red / timeout --> X2[PR left open for a human, status failed]
    K -- green --> L[gh pr merge --squash]
    L --> M[comment issue + sync main]
    M --> N[release: bump Cargo.toml + Cargo.lock + CHANGELOG, commit, tag, push]
    N --> O[wait for published GitHub release]
```

## Context pack and plan contract

Before the master brain is asked for a plan, `community-build` builds a compact **context pack**
from the local checkout: tracked file list (first 300 paths), recent `git log --oneline -12`,
and the **actual contents at `HEAD`** of every file the issue mentions (up to 6 files, 6000 chars
each, 28k total). When the issue names no file, orientation files (`README.md`, `Cargo.toml`,
`src/lib.rs`, `docs/LABELS.md`) are included.

The prompt requires a structured JSON plan with **real edits**:

```json
{
  "title": "Fix the demo function",
  "summary": "demo() returns 2",
  "version_bump": "patch",
  "branch": "fix/community-7-demo",
  "commit_message": "fix: make demo return 2",
  "test_commands": ["cargo test --locked"],
  "changes": [
    {"path": "src/lib.rs", "action": "update", "content": "…full new file text…"},
    {"path": "docs/GUIDE.md", "action": "patch", "patch": "--- a/docs/GUIDE.md\n+++ b/docs/GUIDE.md\n@@ …"}
  ],
  "tests": ["unit test proves demo() == 2"],
  "risk": "low"
}
```

- `changes[].content` is the **full new file text**; `changes[].patch` is a unified diff
  (`--- a/<path>` / `+++ b/<path>`). Aliases (`files`, `diff`, `commit`, `new_content`,
  `version`, `commands`) are accepted by the fallback parser, and a diff placed in `content`
  or a top-level `patch` string is recognised.
- If the brain answers note-only when a context pack was supplied, the CLI retries once with an
  explicit "no note-only plans, give contents or diffs" instruction. If the returned diff still
  fails `git apply --check` in the checkout, the agent resets the branch and delegates the edit
  to a headless agent (`lobotomy -z` default profile, then claude/codex) rather than failing.
- Validation: every path (including `+++ b/<path>` headers inside diffs) must stay inside the
  repo (no absolute paths, no `..`, no `.git`); every diff is checked with `git apply --check`
  **before any file is written**; test commands are restricted to safe `cargo …` lines; size
  caps apply.
- Apply is deterministic: content files are written, patches are applied with
  `git apply --whitespace=nowarn`, then `cargo fmt`, `clippy --all-targets -- -D warnings`,
  `test`, `doc` plus the plan's `test_commands` run. The PR opens only when all gates pass;
  commit/PR title uses the plan's Conventional `commit_message` (or a derived one).

## Commands

```sh
# dry-run by default: scans, asks the master brain for a plan, prints what would happen
community-build agent --repo Lobotomy-Labs/community-build-rs --json

# one full pass for real: branch -> fix -> gates -> PR -> wait CI -> merge -> tag + release
community-build agent --repo Lobotomy-Labs/community-build-rs --apply --json
community-build agent --repo Lobotomy-Labs/community-build-rs --apply --once

# keep running every 5 minutes until the kill switch trips
community-build agent --repo Lobotomy-Labs/community-build-rs --apply --watch --interval 300

# install the systemd user service + timer (one pass every 15 minutes)
community-build install-systemd --enable
```

Flags: `--repo OWNER/NAME` (repeatable; default `COMMUNITY_BUILD_REPOS` or
`Lobotomy-Labs/community-build-rs`), `--workdir DIR`, `--apply`, `--once`, `--watch`,
`--interval SECS` (default 30; also CI poll interval, capped at 30), `--ci-timeout SECS` (default
900; CI and release wait), `--note TEXT`, `--delegate auto|claude|codex|local`, `--json`.

## Kill switch

Either one stops the pass immediately — before any gh/git call and between every step:

```sh
export COMMUNITY_BUILD_KILL=1
# or
touch ~/.local/share/community-build/KILL          # remove to re-enable
```

`COMMUNITY_BUILD_KILL=0|false|no|off` counts as unset. The agent reports
`{"killed": true, "kill_reason": ...}` in JSON and exits 0. The systemd service is one-shot, so
a tripped kill switch also prevents the timer's next run from doing anything.

## State

| Path | Content |
|---|---|
| `~/.local/share/community-build/agent-state.json` | processed issues (`repo#number` -> status, branch, PR, release tag) |
| `~/.local/share/community-build/state.json` | action log (`agent`, `agent-dry-run`, releases) |
| `~/.local/share/community-build/KILL` | kill switch file |

An issue is skipped once its state is `pr-open`, `merged` or `released`; `failed` records are
retried on the next pass.

## Delegation

The master brain normally returns the full file content in its plan (`changes[].content`), which
the agent writes directly. When a plan has no writable changes (notes only), the agent delegates
the edit to a headless coding CLI in the checkout:

- `claude -p <prompt> --permission-mode acceptEdits --allowedTools Edit,Write`
- `codex exec --sandbox workspace-write --skip-git-repo-check <prompt>`
- `lobotomy -z <prompt>` with `LOBOTOMY_PROFILE=default` — the Lobotomy Labs default-profile agent worker
  (`COMMUNITY_BUILD_LOBOTOMY_PROFILE` overrides the profile)

`--delegate claude|codex|lobotomy|auto|local` (or `COMMUNITY_BUILD_DELEGATE`) selects the tool;
`auto` picks the first available of claude, codex, lobotomy. `local` disables delegation and fails
the issue instead.

## systemd user units

`deploy/community-build-agent.service` (Type=oneshot, `community-build agent --apply` over the
public Lobotomy-Labs repo list in `COMMUNITY_BUILD_REPOS`) and
`deploy/community-build-agent.timer` (`OnBootSec=5min`, `OnUnitActiveSec=15min`) are installed by:

```sh
community-build install-systemd --enable
# writes ~/.config/systemd/user/community-build-agent.{service,timer}
# runs systemctl --user daemon-reload && systemctl --user enable --now community-build-agent.timer
systemctl --user list-timers community-build-agent.timer
journalctl --user -u community-build-agent.service -n 50
```

Without `--enable` it only writes the units and prints the enable command. The service inherits
the user's `~/.lobotomy/.env` for the master-brain key and needs `gh`, `git`, `cargo` on
`PATH` (`~/.cargo/bin` is included in the unit).

## Retry caps, budget and failure handling

- **Attempts cap:** every failed attempt increments `attempts` on the issue's state record.
  After `COMMUNITY_BUILD_MAX_ATTEMPTS` (default 3) the record becomes `needs-human` and the issue
  is skipped on later passes.
- **Pass budget:** at most `COMMUNITY_BUILD_MAX_ISSUES` (default 5) issues are processed per
  pass across all repos; remaining eligible issues wait for the next pass (`status: budget`).
- **Failures:** a failed attempt comments on the issue (`attempt n/max; retrying…`). When the
  retries are exhausted — or CI is red — the issue gets the `needs-human` label and a final
  comment; PRs with red CI stay open for a human.
- **Kill switch** stops a pass immediately (`status: killed`, exit 0).

## Safety rules

- Dry-run unless `--apply`; the agent refuses a dirty workdir or a non-`main` branch (it
  switches to `main` only when clean, then `git pull --ff-only`).
- Branch is created from the plan; a stale local branch with the same name gets a `-2` suffix.
- Every commit carries a DCO sign-off (`commit -s`) with the Conventional Commit title required
  by the repo's `community.yml` check.
- Gates run before commit: a red fmt/clippy/test/doc leaves the branch local and reports
  `failed` (exit 2).
- PRs merge only on green CI (`gh pr merge --squash`); a red or timed-out check leaves the PR
  open for a human and comments on the issue.
- Release bumps `Cargo.toml`, `Cargo.lock` and `CHANGELOG.md`, pushes `main` and the annotated
  tag, then waits for `release.yml` to publish the GitHub release.
- Secrets never enter state, plans, prompts or logs; the brain key comes from
  `COMMUNITY_BUILD_BRAIN_KEY` or `~/.lobotomy/.env`.
