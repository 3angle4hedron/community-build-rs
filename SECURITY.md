# Security

- **Report privately.** Use GitHub's [private vulnerability reporting](https://github.com/Lobotomy-Labs/community-build-rs/security/advisories/new)
  (Security tab → Report a vulnerability). Do not open a public issue for a vulnerability.
- **Scope.** The updater builds from untrusted-in-principle community input, so these are the
  security-relevant boundaries:
  - the master-brain key (`COMMUNITY_BUILD_BRAIN_KEY` or `API_SERVER_KEY` in `~/.lobotomy/.env`)
    is only sent to the loopback brain URL (`http://127.0.0.1:8642/v1` by default) and never
    written into plan files, logs or the PR body;
  - `https://` brain URLs are refused: the client speaks plain HTTP to loopback only;
  - plan paths are validated (`plan::validate_path`): repo-relative only, no absolute paths,
    no `~`, no `..`, no `.git`; the binary refuses symlinked escapes by joining validated
    relative paths under the workdir;
  - the binary never force-pushes, never pushes to `main` from `build`, and refuses a
    `--workdir` with uncommitted changes for `--apply`;
  - `--apply` is required for every write; the default is a dry run;
  - no shell is used: `git` and `gh` are invoked with fixed argv arrays.
- **CI supply chain.** Workflows use pinned major versions of `actions/*`, `permissions:
  contents: read` by default, and `cargo audit` runs on dependency changes and weekly.
- **Report a problem** at https://github.com/Lobotomy-Labs/community-build-rs/issues (non-security).
