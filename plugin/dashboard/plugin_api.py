"""Dashboard backend for the community-build plugin.

GET /api/plugins/community-build/status
    -> whether the `community-build` binary is on PATH (.exe/.cmd/.bat included),
       its `--version` output, the state directory summary (saved plans, logged
       actions, kill switch) and the local errfix report queue.

Read-only: never creates directories or state, never uses shell=True, and every
subprocess call has a short timeout. Mirrors src/state.rs and src/signal.rs.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
from pathlib import Path
from typing import Any

from fastapi import APIRouter
from fastapi.responses import JSONResponse

router = APIRouter()

_SUFFIXES = ("", ".exe", ".cmd", ".bat")
_INSTALL_HOWTO = (
    "community-build binary not found. Install it: "
    "curl -fsSL https://raw.githubusercontent.com/Hermes-cli-rs/community-build-rs/main/install.sh | sh "
    "or build from a clone: cargo build --release --locked && cp target/release/community-build ~/.local/bin/"
)


def _home() -> Path:
    raw = os.environ.get("HOME") or os.environ.get("USERPROFILE")
    return Path(raw) if raw else Path.home()


def _which_all(name: str) -> str | None:
    for suffix in _SUFFIXES:
        found = shutil.which(name + suffix)
        if found:
            return found
    return None


def _find_binary() -> str | None:
    explicit = os.environ.get("COMMUNITY_BUILD_BIN")
    if explicit and Path(explicit).is_file():
        return explicit
    local_bin = _home() / ".local" / "bin"
    for suffix in _SUFFIXES:
        candidate = local_bin / ("community-build" + suffix)
        if candidate.is_file():
            return str(candidate)
    return _which_all("community-build")


def _binary_info() -> dict[str, Any]:
    path = _find_binary()
    info: dict[str, Any] = {"found": path is not None, "path": path, "version": None, "error": None}
    if not path:
        return info
    try:
        proc = subprocess.run(
            [path, "--version"], capture_output=True, text=True, timeout=5, check=False
        )
    except subprocess.TimeoutExpired:
        info["error"] = "timed out running --version"
        return info
    except OSError as exc:
        info["error"] = str(exc)
        return info
    out = (proc.stdout or "").strip().splitlines()
    if out:
        info["version"] = out[0].strip()
    elif proc.returncode != 0:
        info["error"] = (proc.stderr or "").strip() or f"exit code {proc.returncode}"
    return info


def _state_home() -> Path:
    if os.environ.get("COMMUNITY_BUILD_HOME"):
        return Path(os.environ["COMMUNITY_BUILD_HOME"])
    xdg = os.environ.get("XDG_DATA_HOME")
    base = Path(xdg) if xdg else _home() / ".local" / "share"
    return base / "community-build"


def _truthy(value: str | None) -> bool:
    return (value or "").strip().lower() in ("1", "true", "yes", "on")


def _state_info() -> dict[str, Any]:
    home = _state_home()
    info: dict[str, Any] = {
        "home": str(home),
        "exists": home.is_dir(),
        "plans_dir": str(home / "plans"),
        "plans": 0,
        "records": 0,
        "last_record": None,
        "state_file": str(home / "state.json"),
        "kill_file": (home / "KILL").is_file(),
        "kill_env": _truthy(os.environ.get("COMMUNITY_BUILD_KILL")),
        "error": None,
    }
    info["killed"] = bool(info["kill_file"] or info["kill_env"])
    plans_dir = home / "plans"
    if plans_dir.is_dir():
        try:
            info["plans"] = sum(1 for p in plans_dir.iterdir() if p.suffix == ".json")
        except OSError as exc:
            info["error"] = str(exc)
    state_file = home / "state.json"
    if state_file.is_file():
        try:
            state = json.loads(state_file.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            info["error"] = str(exc)
            return info
        records = state.get("records") if isinstance(state, dict) else None
        if isinstance(records, list):
            info["records"] = len(records)
            if records and isinstance(records[-1], dict):
                last = records[-1]
                info["last_record"] = {
                    "time": last.get("time", ""),
                    "kind": last.get("kind", ""),
                    "detail": last.get("detail", ""),
                }
    return info


def _errfix_path() -> Path:
    explicit = os.environ.get("ERRFIX_REPORTS")
    if explicit:
        return Path(explicit)
    return _home() / ".local" / "share" / "errfix" / "reports.json"


def _errfix_info() -> dict[str, Any]:
    path = _errfix_path()
    info: dict[str, Any] = {"path": str(path), "exists": path.is_file(), "open": 0, "error": None}
    if not path.is_file():
        return info
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        info["error"] = str(exc)
        return info
    errors = value.get("errors") if isinstance(value, dict) else None
    if not isinstance(errors, list):
        return info
    for err in errors:
        if not isinstance(err, dict):
            continue
        status = err.get("status", "open")
        if err.get("resolved") is True or status in ("resolved", "closed", "fixed"):
            continue
        if not str(err.get("title") or "").strip():
            continue
        info["open"] += 1
    return info


@router.get("/status")
def community_build_status() -> Any:
    """Report binary, state directory and errfix queue status (read-only)."""
    binary = _binary_info()
    payload: dict[str, Any] = {
        "ok": True,
        "binary": binary,
        "state": _state_info(),
        "errfix": _errfix_info(),
    }
    if not binary["found"]:
        payload["install_hint"] = _INSTALL_HOWTO
    return JSONResponse(status_code=200, content=payload)
