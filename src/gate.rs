//! Local CI gates: fmt, clippy, tests — run in the repo worktree before any commit.

use serde::Serialize;
use std::path::Path;
use std::process::Command;

/// Result of one gate command.
#[derive(Serialize, Clone, Debug)]
pub struct GateResult {
    pub name: String,
    pub cmd: String,
    pub ok: bool,
    pub output: String,
}

fn run_one(dir: &Path, name: &str, bin: &str, args: &[&str], env: &[(&str, &str)]) -> GateResult {
    let mut c = Command::new(bin);
    c.args(args).current_dir(dir);
    for (k, v) in env {
        c.env(k, v);
    }
    let cmd = format!("{bin} {}", args.join(" "));
    match c.output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stderr).to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            if !stdout.trim().is_empty() {
                text.push_str(&stdout);
            }
            let trimmed = text.trim();
            GateResult {
                name: name.to_string(),
                cmd,
                ok: out.status.success(),
                output: tail(trimmed, 1500),
            }
        }
        Err(e) => GateResult {
            name: name.to_string(),
            cmd,
            ok: false,
            output: format!("could not run: {e}"),
        },
    }
}

/// Format first (when `fix_format`), then check fmt, clippy and tests.
pub fn run_gates(dir: &Path, fix_format: bool) -> Vec<GateResult> {
    if fix_format {
        let _ = Command::new("cargo").args(["fmt", "--all"]).current_dir(dir).output();
    }
    vec![
        run_one(dir, "fmt", "cargo", &["fmt", "--all", "--", "--check"], &[]),
        run_one(
            dir,
            "clippy",
            "cargo",
            &["clippy", "--locked", "--all-targets", "--", "-D", "warnings"],
            &[],
        ),
        run_one(dir, "test", "cargo", &["test", "--locked"], &[]),
        run_one(
            dir,
            "doc",
            "cargo",
            &["doc", "--locked", "--no-deps"],
            &[("RUSTDOCFLAGS", "-D warnings")],
        ),
    ]
}

/// Run an extra validated `cargo ...` command line from a plan as a gate result.
pub fn run_command_line(dir: &Path, cmdline: &str) -> GateResult {
    let parts: Vec<&str> = cmdline.split_whitespace().collect();
    if parts.is_empty() {
        return GateResult {
            name: "plan-command".into(),
            cmd: cmdline.to_string(),
            ok: false,
            output: "empty command".into(),
        };
    }
    run_one(dir, "plan-command", parts[0], &parts[1..], &[])
}

/// True when every gate passed.
pub fn all_ok(results: &[GateResult]) -> bool {
    results.iter().all(|r| r.ok)
}

fn tail(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        s.to_string()
    } else {
        chars[chars.len() - n..].iter().collect()
    }
}
