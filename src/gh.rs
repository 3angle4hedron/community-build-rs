//! GitHub access through the authenticated `gh` CLI (no HTTP token handling here).

use crate::signal::{sort_signals, Signal};
use std::process::Command;

/// Run a command, returning trimmed stdout or a readable error with stderr.
pub fn run(cmd: &str, args: &[&str], cwd: Option<&std::path::Path>) -> Result<String, String> {
    let mut c = Command::new(cmd);
    c.args(args);
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    let out = c.output().map_err(|e| format!("run {cmd}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let out_s = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "{cmd} {} failed ({}): {}",
            args.join(" "),
            out.status.code().unwrap_or(-1),
            truncate((err.to_string() + &out_s).trim(), 600)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// List open issues in `repo` (`OWNER/NAME`) as signals.
pub fn list_issues(repo: &str, limit: u32) -> Result<Vec<Signal>, String> {
    let limit_s = limit.to_string();
    let raw = run(
        "gh",
        &[
            "issue",
            "list",
            "-R",
            repo,
            "--state",
            "open",
            "--limit",
            &limit_s,
            "--json",
            "number,title,body,labels,author,url,createdAt",
        ],
        None,
    )?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("gh issue list JSON: {e}"))?;
    let mut out = Vec::new();
    if let Some(items) = value.as_array() {
        for it in items {
            let number = it.get("number").and_then(|v| v.as_u64());
            let title = it.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if title.is_empty() {
                continue;
            }
            let labels = it
                .get("labels")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|l| {
                            l.get("name").and_then(|n| n.as_str()).map(|s| s.to_string())
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let author =
                it.pointer("/author/login").and_then(|v| v.as_str()).unwrap_or("").to_string();
            out.push(Signal {
                source: "github".into(),
                repo: repo.to_string(),
                number,
                title,
                body: it.get("body").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                labels,
                author,
                url: it.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                created_at: it.get("createdAt").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            });
        }
    }
    sort_signals(&mut out);
    Ok(out)
}

/// Pick the named issues out of `all`; error when a requested number is missing.
pub fn select_issues(all: &[Signal], numbers: &[u64]) -> Result<Vec<Signal>, String> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for n in numbers {
        match all.iter().find(|s| s.number == Some(*n)) {
            Some(s) => out.push(s.clone()),
            None => missing.push(*n),
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "issue(s) not found among open issues: {}",
            missing.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")
        ));
    }
    sort_signals(&mut out);
    Ok(out)
}

/// Open a PR for `branch` against `main` in `repo`.
pub fn create_pr(repo: &str, branch: &str, title: &str, body: &str) -> Result<String, String> {
    run(
        "gh",
        &[
            "pr", "create", "-R", repo, "--base", "main", "--head", branch, "--title", title,
            "--body", body,
        ],
        None,
    )
}

/// Check that `gh` is authenticated and print the account.
pub fn whoami() -> Result<String, String> {
    run("gh", &["auth", "status"], None)
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(n: u64) -> Signal {
        Signal {
            source: "github".into(),
            repo: "o/r".into(),
            number: Some(n),
            title: format!("issue {n}"),
            body: String::new(),
            labels: vec![],
            author: String::new(),
            url: String::new(),
            created_at: String::new(),
        }
    }

    #[test]
    fn selects_and_reports_missing() {
        let all = vec![sig(2), sig(1)];
        let got = select_issues(&all, &[1, 2]).unwrap();
        assert_eq!(got[0].number, Some(1));
        let err = select_issues(&all, &[9]).unwrap_err();
        assert!(err.contains("9"));
    }
}
