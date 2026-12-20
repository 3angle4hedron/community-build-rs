//! Contributors' forks that hold unmerged work.
//!
//! Read-only: lists forks, branches and pull requests through `gh` and says what
//! the next step is for each. Nothing here comments, checks out, runs or merges
//! fork code; CI status is the only evidence of "finished" it reports.

use crate::gh::{self, CheckState};
use serde_json::{json, Value};

/// Upper bound on forks, and on branches per fork, inspected in one pass.
const PAGE: u32 = 100;

/// Run `gh` and parse its JSON output.
fn gh_json(args: &[&str]) -> Result<Value, String> {
    let raw = gh::gh_at_root(args)?;
    serde_json::from_str(&raw).map_err(|e| format!("gh {} JSON: {e}", args[0]))
}

fn text<'a>(v: &'a Value, pointer: &str) -> &'a str {
    v.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Percent-encode the characters a git branch name may hold that would cut a URL short.
fn encode_ref(branch: &str) -> String {
    branch.replace('%', "%25").replace('#', "%23").replace('?', "%3F")
}

/// Names of the checks that did not pass.
fn failing_checks(rollup: &Value) -> Vec<String> {
    items(rollup)
        .iter()
        .filter(|c| gh::rollup_state(&json!([c])) == CheckState::Failed)
        .map(|c| {
            let name = text(c, "/name");
            if name.is_empty() { text(c, "/context") } else { name }.to_string()
        })
        .collect()
}

/// The next step for one fork branch; `pr` is its open pull request, if any.
fn next_step(pr: Option<&Value>, behind: u64) -> (&'static str, String) {
    let Some(pr) = pr else {
        return (
            "no-pr",
            "no pull request: review the diff, then ask the author to open one".into(),
        );
    };
    if pr["isDraft"] == true {
        return ("draft", "draft pull request: not finished, leave it with the author".into());
    }
    if text(pr, "/mergeable") == "CONFLICTING" {
        return ("conflicting", "conflicts with main: ask the author to rebase".into());
    }
    let rollup = &pr["statusCheckRollup"];
    match gh::rollup_state(rollup) {
        CheckState::Green if behind > 0 => {
            ("ready", format!("checks green, {behind} behind main: review, rebase, re-check"))
        }
        CheckState::Green => ("ready", "checks green: review the diff before merging".into()),
        CheckState::Pending => ("pending", "checks still running: look again later".into()),
        CheckState::Failed => {
            let names = failing_checks(rollup).join(", ");
            ("failing", format!("return to the author, failing: {names}"))
        }
        CheckState::None => ("unchecked", "no checks ran: approve CI or run the gates".into()),
    }
}

/// Fork branches of `repo` that are ahead of its `main`, each with a planned next step.
///
/// Branches whose head was already merged or closed in a pull request are left out,
/// as are copies of upstream branches.
pub fn scan(repo: &str) -> Result<Vec<Value>, String> {
    let forks = gh_json(&["api", &format!("repos/{repo}/forks?per_page={PAGE}")])?;
    if items(&forks).is_empty() {
        return Ok(Vec::new());
    }
    let prs = gh_json(&[
        "pr",
        "list",
        "-R",
        repo,
        "--state",
        "all",
        "--limit",
        "500",
        "--json",
        "number,url,state,isDraft,mergeable,headRefName,headRefOid,headRepositoryOwner,statusCheckRollup",
    ])?;
    let mut out = Vec::new();
    for fork in items(&forks) {
        if let Some(reason) = crate::agent::kill_switch_reason() {
            return Err(format!("fork scan stopped: {reason}"));
        }
        let name = text(fork, "/full_name");
        let owner = text(fork, "/owner/login");
        // One unreadable fork (deleted, blocked) must not hide the others.
        match scan_fork(repo, name, owner, items(&prs)) {
            Ok(mut found) => out.append(&mut found),
            Err(e) => out.push(json!({"repo": repo, "fork": name, "status": "error", "next": e})),
        }
    }
    Ok(out)
}

fn scan_fork(repo: &str, name: &str, owner: &str, prs: &[Value]) -> Result<Vec<Value>, String> {
    let branches = gh_json(&["api", &format!("repos/{name}/branches?per_page={PAGE}")])?;
    let mut out = Vec::new();
    for branch in items(&branches) {
        let head = text(branch, "/name");
        let sha = text(branch, "/commit/sha");
        let open = prs.iter().find(|p| {
            text(p, "/state") == "OPEN"
                && text(p, "/headRefName") == head
                && text(p, "/headRepositoryOwner/login") == owner
        });
        // A known head with no open PR of this fork's is merged, closed or upstream's own.
        if open.is_none() && prs.iter().any(|p| text(p, "/headRefOid") == sha) {
            continue;
        }
        let range = format!("repos/{repo}/compare/main...{owner}:{}", encode_ref(head));
        let cmp = gh_json(&["api", &range, "--jq", "{ahead_by, behind_by}"])?;
        let ahead = cmp["ahead_by"].as_u64().unwrap_or(0);
        if ahead == 0 {
            continue;
        }
        let behind = cmp["behind_by"].as_u64().unwrap_or(0);
        let (status, next) = next_step(open, behind);
        out.push(json!({
            "repo": repo, "fork": name, "branch": head, "ahead": ahead, "behind": behind,
            "pr": open.map(|p| text(p, "/url")).unwrap_or(""),
            "status": status, "next": next,
        }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(extra: Value) -> Value {
        let mut base = json!({"isDraft": false, "mergeable": "MERGEABLE", "statusCheckRollup": []});
        for (k, v) in extra.as_object().unwrap() {
            base[k] = v.clone();
        }
        base
    }

    fn check(name: &str, conclusion: &str) -> Value {
        json!({"name": name, "status": "COMPLETED", "conclusion": conclusion})
    }

    #[test]
    fn next_step_follows_the_evidence() {
        assert_eq!(next_step(None, 0).0, "no-pr");
        assert_eq!(next_step(Some(&pr(json!({"isDraft": true}))), 0).0, "draft");
        assert_eq!(next_step(Some(&pr(json!({"mergeable": "CONFLICTING"}))), 0).0, "conflicting");
        assert_eq!(next_step(Some(&pr(json!({}))), 0).0, "unchecked");
        let green = pr(json!({"statusCheckRollup": [check("rust", "SUCCESS")]}));
        assert_eq!(next_step(Some(&green), 0).0, "ready");
        assert!(next_step(Some(&green), 2).1.contains("2 behind"));
        let red =
            pr(json!({"statusCheckRollup": [check("lint", "SUCCESS"), check("test", "FAILURE")]}));
        let (status, next) = next_step(Some(&red), 0);
        assert_eq!(status, "failing");
        assert!(next.ends_with("failing: test"), "{next}");
    }

    #[test]
    fn branch_names_survive_the_compare_url() {
        assert_eq!(encode_ref("fix/#12?50%"), "fix/%2312%3F50%25");
    }
}
