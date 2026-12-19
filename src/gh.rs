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
    list_issues_with_labels(repo, &[], limit)
}

/// List open issues in `repo` carrying every label in `labels` (GitHub AND semantics).
pub fn list_issues_with_labels(
    repo: &str,
    labels: &[&str],
    limit: u32,
) -> Result<Vec<Signal>, String> {
    let limit_s = limit.to_string();
    let mut args: Vec<String> = vec![
        "issue".into(),
        "list".into(),
        "-R".into(),
        repo.to_string(),
        "--state".into(),
        "open".into(),
        "--limit".into(),
        limit_s,
    ];
    for l in labels {
        args.push("--label".into());
        args.push((*l).to_string());
    }
    args.extend(["--json".into(), "number,title,body,labels,author,url,createdAt".into()]);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let raw = run("gh", &refs, None)?;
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

/// Run `gh` from `/` so local repository detection never interferes (`-R` is always passed).
pub fn gh_at_root(args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("gh");
    c.args(args).current_dir("/");
    let out = c.output().map_err(|e| format!("run gh: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "gh {} failed ({}): {}",
            args.first().copied().unwrap_or(""),
            out.status.code().unwrap_or(-1),
            truncate((err.to_string() + &stdout).trim(), 600)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Comment on an issue in `repo`.
pub fn issue_comment(repo: &str, number: u64, body: &str) -> Result<String, String> {
    let num = number.to_string();
    gh_at_root(&["issue", "comment", &num, "-R", repo, "--body", body])
}

/// Add a label to an issue in `repo`, creating the label first when it does not exist.
pub fn add_label(repo: &str, number: u64, label: &str) -> Result<String, String> {
    let num = number.to_string();
    let first = gh_at_root(&["issue", "edit", &num, "-R", repo, "--add-label", label]);
    if first.is_ok() {
        return first;
    }
    let _ = gh_at_root(&[
        "label",
        "create",
        label,
        "-R",
        repo,
        "--color",
        "d4c5f9",
        "--description",
        "Needs a human decision or manual fix",
    ]);
    gh_at_root(&["issue", "edit", &num, "-R", repo, "--add-label", label])
}

/// Find an open PR for `branch` in `repo`; returns `(number, url)` when it exists.
pub fn open_pr_for_branch(repo: &str, branch: &str) -> Result<Option<(u64, String)>, String> {
    let raw = gh_at_root(&[
        "pr",
        "list",
        "-R",
        repo,
        "--head",
        branch,
        "--state",
        "open",
        "--json",
        "number,url",
        "--limit",
        "5",
    ])?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("gh pr list JSON: {e}"))?;
    if let Some(first) = value.as_array().and_then(|a| a.first()) {
        let number = first.get("number").and_then(|v| v.as_u64()).unwrap_or(0);
        let url = first.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if number > 0 {
            return Ok(Some((number, url)));
        }
    }
    Ok(None)
}

/// Open a PR and return its URL (root cwd; `-R` is explicit).
pub fn create_pr_root(repo: &str, branch: &str, title: &str, body: &str) -> Result<String, String> {
    gh_at_root(&[
        "pr", "create", "-R", repo, "--base", "main", "--head", branch, "--title", title, "--body",
        body,
    ])
}

/// Parse a PR/issue number from its URL.
pub fn number_from_url(url: &str) -> Option<u64> {
    url.trim_end_matches('/').rsplit('/').next()?.parse::<u64>().ok()
}

/// State of the CI checks on a PR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckState {
    /// No checks reported yet.
    None,
    /// Some check is still queued or running.
    Pending,
    /// Every check completed successfully (skipped/neutral allowed).
    Green,
    /// At least one check failed/cancelled/timed out.
    Failed,
}

/// Read a PR's state and check rollup from `gh pr view --json`.
pub fn pr_view(repo: &str, pr: &str) -> Result<serde_json::Value, String> {
    let raw = gh_at_root(&[
        "pr",
        "view",
        pr,
        "-R",
        repo,
        "--json",
        "state,mergeable,statusCheckRollup,url,number,headRefName",
    ])?;
    serde_json::from_str(&raw).map_err(|e| format!("gh pr view JSON: {e}"))
}

/// Classify a `statusCheckRollup` array (CheckRun + StatusContext entries).
pub fn rollup_state(rollup: &serde_json::Value) -> CheckState {
    let items = match rollup.as_array() {
        Some(a) if !a.is_empty() => a,
        _ => return CheckState::None,
    };
    let mut pending = false;
    for it in items {
        // StatusContext: {"state": "SUCCESS"|"PENDING"|"FAILURE"|"ERROR", "context": ...}
        if let Some(state) = it.get("state").and_then(|v| v.as_str()) {
            match state.to_ascii_uppercase().as_str() {
                "SUCCESS" => {}
                "PENDING" | "EXPECTED" => pending = true,
                _ => return CheckState::Failed,
            }
            continue;
        }
        // CheckRun: {"status": "QUEUED"|"IN_PROGRESS"|"COMPLETED", "conclusion": ...}
        let status = it.get("status").and_then(|v| v.as_str()).unwrap_or("COMPLETED");
        if !status.eq_ignore_ascii_case("COMPLETED") {
            pending = true;
            continue;
        }
        let conclusion =
            it.get("conclusion").and_then(|v| v.as_str()).unwrap_or("").to_ascii_uppercase();
        match conclusion.as_str() {
            "SUCCESS" | "SKIPPED" | "NEUTRAL" => {}
            "" => pending = true,
            _ => return CheckState::Failed,
        }
    }
    if pending {
        CheckState::Pending
    } else {
        CheckState::Green
    }
}

/// Login of the account that opened a PR. A PR from a community fork carries the fork owner's
/// login here, which is who a release has to credit for the change.
pub fn pr_author(repo: &str, pr: &str) -> Result<String, String> {
    let raw = gh_at_root(&["pr", "view", pr, "-R", repo, "--json", "author"])?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("gh pr view JSON: {e}"))?;
    Ok(v.pointer("/author/login").and_then(|s| s.as_str()).unwrap_or("").to_string())
}

/// Author logins of the commits in a PR (a community fork can carry several people). Best effort:
/// an error or an empty list never blocks a release.
pub fn pr_commit_authors(repo: &str, pr: &str) -> Vec<String> {
    let path = format!("repos/{repo}/pulls/{pr}/commits");
    match gh_at_root(&["api", &path, "--jq", ".[].author.login"]) {
        Ok(out) => out
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && l != "null")
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Squash-merge a PR and return the output line.
pub fn merge_pr(repo: &str, pr: &str) -> Result<String, String> {
    gh_at_root(&["pr", "merge", pr, "-R", repo, "--squash"])
}

/// Publish state of a GitHub release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReleaseState {
    /// Release exists and is published.
    Published(String),
    /// Release exists as a draft or the workflow has not finished.
    Pending,
    /// No release yet.
    Missing,
}

/// Check `gh release view <tag>` for a published release.
pub fn release_state(repo: &str, tag: &str) -> ReleaseState {
    match gh_at_root(&["release", "view", tag, "-R", repo, "--json", "isDraft,url,tagName"]) {
        Ok(raw) => {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                let draft = v.get("isDraft").and_then(|d| d.as_bool()).unwrap_or(false);
                if draft {
                    return ReleaseState::Pending;
                }
                let url = v.get("url").and_then(|u| u.as_str()).unwrap_or("").to_string();
                if url.is_empty() {
                    ReleaseState::Pending
                } else {
                    ReleaseState::Published(url)
                }
            } else {
                ReleaseState::Pending
            }
        }
        Err(_) => ReleaseState::Missing,
    }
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
    fn parses_pr_urls() {
        assert_eq!(number_from_url("https://github.com/o/r/pull/123"), Some(123));
        assert_eq!(number_from_url("https://github.com/o/r/pull/123/"), Some(123));
        assert_eq!(number_from_url("nope"), None);
    }

    #[test]
    fn classifies_check_rollups() {
        let green = serde_json::json!([
            {"__typename": "CheckRun", "name": "rust", "status": "COMPLETED", "conclusion": "SUCCESS"},
            {"__typename": "CheckRun", "name": "optional", "status": "COMPLETED", "conclusion": "SKIPPED"},
            {"__typename": "StatusContext", "context": "ci", "state": "SUCCESS"}
        ]);
        assert_eq!(rollup_state(&green), CheckState::Green);
        let pending = serde_json::json!([
            {"__typename": "CheckRun", "name": "rust", "status": "IN_PROGRESS", "conclusion": ""}
        ]);
        assert_eq!(rollup_state(&pending), CheckState::Pending);
        let failed = serde_json::json!([
            {"__typename": "CheckRun", "name": "rust", "status": "COMPLETED", "conclusion": "FAILURE"}
        ]);
        assert_eq!(rollup_state(&failed), CheckState::Failed);
        assert_eq!(rollup_state(&serde_json::json!([])), CheckState::None);
        assert_eq!(rollup_state(&serde_json::Value::Null), CheckState::None);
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
