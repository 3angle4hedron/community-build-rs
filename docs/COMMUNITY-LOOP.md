# The community loop

**Built by community, for community.** Issues, bug reports, feature requests and build requests
are the input; a reviewed pull request and a tagged release are the output.

```mermaid
flowchart TD
    A[GitHub issue: bug / feature / build request] --> C
    B[Local errfix error report] --> C
    C[community-build scan<br/>signals.json] --> D[community-build plan --repo R --from-issues N]
    D --> E[master brain<br/>default Lobotomy Labs profile :8642<br/>model lobotomy-agent]
    E --> F[plan JSON<br/>title, branch, changes, bump, tests, risk]
    F --> G{validate plan<br/>branch prefix · repo-relative paths · size}
    G -- invalid --> X[stop, nothing written]
    G -- ok --> H[community-build build --apply]
    H --> I[branch feat/… from main]
    I --> J[write planned files]
    J --> K[cargo fmt · clippy -D warnings · test · doc]
    K -- red --> X2[branch left local, exit 2, no commit]
    K -- green --> L[commit -s + push + gh pr create]
    L --> M[ci.yml + audit.yml + community.yml on the PR]
    M --> N[maintainer review · squash merge to main]
    N --> O[community-build release --apply]
    O --> P[bump Cargo.toml + CHANGELOG · chore release: vX.Y.Z · tag vX.Y.Z]
    P --> Q[release.yml: build artifacts + SHA256SUMS + GitHub release]
    Q --> R[next version in the community's hands]
```

## Commands

```sh
# 1. signals
community-build scan --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --json
community-build scan --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --local-only   # errfix reports only

# 2. plan (master brain; saved under ~/.local/share/community-build/plans/)
community-build plan --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --from-issues 12,34
community-build plan --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --note "docs only, no code"

# 3. build: dry-run, then apply
community-build build --plan <plan-id> --dry-run --json
community-build build --plan <plan-id> --workdir ~/projects/lobotomy-mobile --apply

# 4. release: dry-run, then apply
community-build release --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --bump patch
community-build release --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs --bump patch --apply
```

## Configuration

| Variable | Default | Purpose |
|---|---|---|
| `COMMUNITY_BUILD_HOME` | `~/.local/share/community-build` | state, signals and plans |
| `COMMUNITY_BUILD_BRAIN_URL` | `http://127.0.0.1:8642/v1` | master brain base URL (http loopback only) |
| `COMMUNITY_BUILD_BRAIN_KEY` | `API_SERVER_KEY` from `~/.lobotomy/.env` | bearer token for the brain |
| `COMMUNITY_BUILD_MODEL` | `lobotomy-agent` | model name the brain exposes |
| `ERRFIX_REPORTS` | `~/.local/share/errfix/reports.json` | local error reports |

## State

| Path | Content |
|---|---|
| `~/.local/share/community-build/state.json` | last actions (`scan`, `plan`, `build`, `release`) |
| `~/.local/share/community-build/signals.json` | last scan result |
| `~/.local/share/community-build/plans/<id>.json` | saved plan (branch, changes, bump, tests, risk) |

## Gates and safety

- Dry-run is default for `build` and `release`; `--apply` writes.
- `build --apply` refuses a dirty workdir, refuses a branch other than `main`, runs the four gates
  before commit, and stops (exit 2) without pushing when any gate is red.
- `release --apply` only bumps the version, changelog, commit, tag and push; it does not invent a
  release by hand — `release.yml` publishes when the tag arrives.
- The binary never force-pushes and never pushes `main` from `build`.

## Master brain

The brain is the default Lobotomy Labs profile's OpenAI-compatible API. The model name is the execution
the profile exposes (`lobotomy-agent` on the local gateway; `/v1/models` lists it). A `plan` call
sends a system contract, the issue bodies and a **context pack** (file list, recent commits and
the real contents at HEAD of referenced files) and expects one JSON object with concrete edits:
`title`, `summary`, `version_bump`, `branch`, `commit_message`, `test_commands`, `changes[]`
(`content` full new file text or `patch` unified diff), `tests[]`, `risk`. Diffs are validated
with `git apply --check`; every path must stay inside the repo.
