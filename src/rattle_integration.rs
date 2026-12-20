//! Wiring to the Rattle build of the plan-gate decision core.
//!
//! The core is a separate process that speaks the wire format in `WIRE.md` on stdin/stdout
//! (never FFI). Rattle emits static x86-64 Linux only, so on every other target — or when the
//! binary is absent, exits non-zero or answers anything but a well-formed `OK`/`REFUSE` — the
//! pure-Rust twin in [`crate::rattle_wire`] answers instead, and the two are held identical by
//! the vectors and the differential sweep in `tests/rattle_twin.rs`.
//!
//! The compiler (`rattle build`) is not the core: this module must never point at
//! `~/.local/share/rattle-toolchain/rattle-main/rattle/build/rattle`. The core binary is looked
//! up at `COMMUNITY_BUILD_RATTLE_CORE_BIN` when set, then at the install path
//! `~/.local/share/community-build/community-build-rattle` (built by `rattle/build.sh`).

use crate::rattle_wire::{self, Decision, Request};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Result of one core invocation.
#[derive(Debug)]
pub struct RattleResult {
    /// Exit code of the core process.
    pub status: i32,
    /// Captured stdout.
    pub stdout: String,
    /// Captured stderr.
    pub stderr: String,
}

/// True when this build runs on the only target Rattle emits binaries for.
pub fn is_supported_target() -> bool {
    cfg!(all(target_arch = "x86_64", target_os = "linux"))
}

/// Path of the Rattle core binary, or `None` when no binary has been built/installed.
pub fn core_binary() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("COMMUNITY_BUILD_RATTLE_CORE_BIN") {
        if !path.is_empty() {
            let p = PathBuf::from(path);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut p = PathBuf::from(env!("HOME"));
    p.push(".local/share/community-build/community-build-rattle");
    if p.is_file() {
        return Some(p);
    }
    None
}

/// Run the core process on one wire request. `None` when the binary is missing or cannot spawn.
pub fn run_core(binary: &std::path::Path, request: &str) -> Option<RattleResult> {
    let mut child = Command::new(binary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    child.stdin.take().and_then(|mut stdin| stdin.write_all(request.as_bytes()).ok())?;
    let output = child.wait_with_output().ok()?;
    Some(RattleResult {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Outcome of the plan gate: a refusal code, or the decoded decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOutcome {
    /// The gate refused the plan with this code.
    Refused(String),
    /// The plan is valid and eligible for `decision.mode`.
    Go(Decision),
}

/// Decode a response line into a gate outcome, or `None` when malformed.
pub fn decode_response(line: &str) -> Option<GateOutcome> {
    if let Some(code) = line.strip_prefix("REFUSE ") {
        if code.is_empty() || code.contains(' ') {
            return None;
        }
        return Some(GateOutcome::Refused(code.to_string()));
    }
    let mut fields = line.split(' ');
    if fields.next() != Some("OK") {
        return None;
    }
    let mode = fields.next()?;
    if mode != "apply" && mode != "dry-run" {
        return None;
    }
    let writable: usize = fields.next()?.parse().ok()?;
    let notes: usize = fields.next()?.parse().ok()?;
    let subject = rattle_wire::unhex(fields.next()?).ok()?;
    let branch = rattle_wire::unhex(fields.next()?).ok()?;
    if fields.next().is_some() {
        return None;
    }
    Some(GateOutcome::Go(Decision { mode: mode.to_string(), writable, notes, subject, branch }))
}

/// Run the core binary and return its response line (LF stripped), or `None` on any failure.
fn ask_core(binary: &std::path::Path, request: &str) -> Option<String> {
    let res = run_core(binary, request)?;
    if res.status != 0 {
        return None;
    }
    Some(res.stdout.trim_end_matches('\n').to_string())
}

/// Twin outcome for a request, shaped like `decode_response` of the twin's own response line.
fn twin_outcome(request: &str) -> Option<GateOutcome> {
    decode_response(&rattle_wire::handle(request))
}

/// Decide via the Rattle core process when available, else via the Rust twin. Both paths answer
/// the same wire request, so the answer is identical by construction of the differential tests.
pub fn decide(req: &Request) -> GateOutcome {
    let request = rattle_wire::encode(req);
    if is_supported_target() {
        if let Some(binary) = core_binary() {
            if let Some(line) = ask_core(&binary, &request) {
                if let Some(outcome) = decode_response(&line) {
                    return outcome;
                }
            }
        }
    }
    twin_outcome(&request).unwrap_or_else(|| GateOutcome::Refused("bad_response".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rattle_wire::ChangeReq;

    fn sample() -> Request {
        Request {
            apply: false,
            title: "Add a docs note".into(),
            branch: "docs/community-7-docs".into(),
            bump: "none".into(),
            commit: String::new(),
            changes: vec![ChangeReq {
                path: "docs/x.md".into(),
                action: "create".into(),
                content: "hi\n".into(),
                patch: String::new(),
            }],
            tests: vec![],
        }
    }

    #[test]
    fn decide_always_answers_like_the_twin() {
        let req = sample();
        let got = decide(&req);
        let line = rattle_wire::handle(&rattle_wire::encode(&req));
        assert_eq!(got, twin_outcome(&rattle_wire::encode(&req)).unwrap());
        assert!(line.starts_with("OK "));
    }

    #[test]
    fn core_binary_never_points_at_the_rattle_compiler() {
        if let Some(path) = core_binary() {
            let text = path.to_string_lossy().to_string();
            assert!(
                !text.contains("rattle-toolchain"),
                "core binary must be the built core, not the compiler: {text}"
            );
        }
    }

    #[test]
    fn notes_only_apply_is_refused() {
        let mut req = sample();
        req.apply = true;
        req.changes[0].action = "note".into();
        req.changes[0].content = String::new();
        assert_eq!(decide(&req), GateOutcome::Refused("no_writable".into()));
    }
}
