"""community-build Lobotomy Labs plugin: drive the community release loop.

Surfaces:

* slash command ``/community [status | scan --repo R | plan --repo R --from-issues N | help]``
* CLI subcommand ``lobotomy community ...`` (passthrough to the Rust binary)

Thin glue: the Rust binary ``community-build`` (community-build-rs) does scan/plan/build/release.
"""

from __future__ import annotations

import argparse
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

USAGE = (
    "Usage: /community [status | scan --repo OWNER/NAME | plan --repo OWNER/NAME --from-issues 12,34 | help]\n"
    "  scan:   open GitHub issues + local errfix reports -> signals\n"
    "  plan:   master brain (default Lobotomy Labs profile) -> validated JSON plan\n"
    "  build:  community-build build --plan <id> --dry-run|--apply  (CLI)\n"
    "  release: community-build release --repo OWNER/NAME --bump patch --apply  (CLI)\n"
    "  agent:   community-build agent --repo OWNER/NAME [--apply]  (dry-run by default; kill switch state/KILL)\n"
    "Examples: /community · /community scan --repo Lobotomy-Labs/Lobotomy Labs-Agent-Rs · /community status"
)

INSTALL_HOWTO = (
    "community-build binary not found. Install it:\n"
    "  curl -fsSL https://raw.githubusercontent.com/Lobotomy-Labs/community-build-rs/main/install.sh | sh\n"
    "or build from a clone: cargo build --release --locked && cp target/release/community-build ~/.local/bin/"
)


def find_binary() -> str | None:
    explicit = os.environ.get("COMMUNITY_BUILD_BIN")
    if explicit and Path(explicit).is_file():
        return explicit
    local = Path.home() / ".local" / "bin" / "community-build"
    if local.is_file():
        return str(local)
    return shutil.which("community-build")


def run_binary(tokens: list[str]) -> tuple[int, str]:
    binary = find_binary()
    if not binary:
        return 127, INSTALL_HOWTO
    try:
        proc = subprocess.run(
            [binary, *tokens], capture_output=True, text=True, timeout=900, check=False
        )
    except subprocess.TimeoutExpired:
        return 124, "community-build: timed out"
    out = proc.stdout or ""
    err = proc.stderr or ""
    return proc.returncode, (out + ("\n" + err if err.strip() else "")).strip()


def _slash(raw_args: str = "") -> str:
    try:
        tokens = shlex.split((raw_args or "").strip())
    except ValueError as exc:
        return f"community-build: {exc}\n{USAGE}"
    if not tokens or tokens[0] in ("help", "-h", "--help"):
        return USAGE if not tokens else USAGE
    if tokens[0] == "status":
        _code, text = run_binary(["status", "--json"])
        return text
    if tokens[0] in ("scan", "plan", "build", "release", "agent", "install-systemd"):
        _code, text = run_binary(tokens)
        return text
    return f"community-build: unknown command {tokens[0]}\n{USAGE}"


def _cli_setup(parser: Any) -> None:
    parser.add_argument(
        "rest",
        nargs=argparse.REMAINDER,
        help="scan | plan | build | release | agent | install-systemd | status",
    )


def _cli_run(args: Any) -> None:
    tokens = [str(t) for t in (getattr(args, "rest", None) or [])]
    if not tokens or tokens[0] in ("help", "-h", "--help"):
        print(USAGE)
        return
    binary = find_binary()
    if not binary:
        print(INSTALL_HOWTO, file=sys.stderr)
        raise SystemExit(2)
    proc = subprocess.run([binary, *tokens], check=False)
    raise SystemExit(proc.returncode or 0)


def register(ctx: Any) -> None:
    ctx.register_command(
        "community",
        _slash,
        description="Community release loop: scan issues, plan with the master brain, build, release, autonomous agent",
        args_hint="[status|scan --repo OWNER/NAME|plan --repo OWNER/NAME --from-issues N|agent --repo OWNER/NAME]",
    )
    ctx.register_cli_command(
        "community-build",
        "Community release loop (scan | plan | build | release | agent | install-systemd | status)",
        _cli_setup,
        _cli_run,
    )
