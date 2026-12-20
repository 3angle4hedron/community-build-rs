//! The master brain's plan for one community change.
//!
//! A plan carries concrete edits: full new file contents (`content`) or unified diffs (`patch`,
//! applied with `git apply --check` before anything is written), plus a commit message and
//! optional extra cargo test commands. Parsing is deliberately lenient about field names so a
//! model reply that uses `files`/`diff`/`commit` aliases still produces a usable plan.

use crate::state;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

/// One file change proposed by the master brain.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Change {
    /// Repo-relative path.
    pub path: String,
    /// `create`, `update`, `patch` or `note` (note = human instruction, nothing written).
    #[serde(default)]
    pub action: String,
    /// Full new file text for create/update.
    #[serde(default)]
    pub content: String,
    /// Unified diff for `patch` changes (`git apply` compatible).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub patch: String,
    /// Why this change, or what a human should do for a `note`.
    #[serde(default)]
    pub instructions: String,
}

impl Change {
    /// True when this change carries a unified diff.
    pub fn is_patch(&self) -> bool {
        !self.patch.trim().is_empty()
    }
}

/// True when a change writes or applies files (full content or unified diff); `note` and empty
/// changes are not writable.
pub fn change_is_writable(c: &Change) -> bool {
    if c.action == "note" {
        return false;
    }
    if c.is_patch() {
        return true;
    }
    !c.content.is_empty() && matches!(c.action.as_str(), "" | "create" | "update" | "modify")
}

/// A complete plan produced from community signals.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Plan {
    #[serde(default)]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub version_bump: String,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub tests: Vec<String>,
    /// Extra cargo commands the plan asks to verify after the built-in gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_commands: Vec<String>,
    /// Full commit message; the first line is the PR title when non-empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commit_message: String,
    #[serde(default)]
    pub risk: String,
    #[serde(default)]
    pub issues: Vec<u64>,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub model: String,
}

/// Allowed branch prefixes (GIT-STANDARD.md section 2).
pub const BRANCH_PREFIXES: &[&str] =
    &["feat/", "fix/", "docs/", "chore/", "refactor/", "test/", "perf/", "ci/", "build/"];

fn field_str(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| x.as_str()) {
            if !s.trim().is_empty() {
                return s.to_string();
            }
        }
    }
    String::new()
}

fn field_strings(v: &Value, keys: &[&str]) -> Vec<String> {
    for k in keys {
        match v.get(*k) {
            Some(Value::Array(items)) => {
                let list: Vec<String> = items
                    .iter()
                    .filter_map(|item| match item {
                        Value::String(s) => Some(s.clone()),
                        Value::Object(_) => {
                            let s = field_str(item, &["command", "cmd", "text", "name"]);
                            if s.is_empty() {
                                None
                            } else {
                                Some(s)
                            }
                        }
                        _ => None,
                    })
                    .filter(|s| !s.trim().is_empty())
                    .collect();
                if !list.is_empty() {
                    return list;
                }
            }
            Some(Value::String(s)) if !s.trim().is_empty() => {
                return s
                    .lines()
                    .map(|l| l.trim().trim_start_matches("- ").to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
            }
            _ => {}
        }
    }
    Vec::new()
}

fn looks_like_diff(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("diff --git ") || t.starts_with("--- ") || t.contains("\n--- ")
}

/// Normalize an action alias (`modify` -> `update`, `diff` -> `patch`, ...) and default an empty
/// action from whether the change carries a patch or content.
pub fn normalize_action(action: &str, has_patch: bool, has_content: bool) -> String {
    let a = action.trim().to_ascii_lowercase();
    let base = match a.as_str() {
        "" => {
            if has_patch {
                "patch"
            } else if has_content {
                "update"
            } else {
                "note"
            }
        }
        "modify" | "change" | "replace" | "full" | "rewrite" => "update",
        "new" | "add" => "create",
        "diff" | "unified_diff" | "apply" => "patch",
        other => other,
    };
    base.to_string()
}

fn change_from_value(item: &Value) -> Result<Change, String> {
    match item {
        Value::String(s) => {
            let patch = s.to_string();
            let paths = diff_target_paths(&patch)?;
            let path = paths.into_iter().next().unwrap_or_default();
            Ok(Change {
                path,
                action: "patch".into(),
                content: String::new(),
                patch,
                instructions: String::new(),
            })
        }
        Value::Object(_) => {
            let mut path = field_str(item, &["path", "file", "filename", "file_path", "name"]);
            let mut content = field_str(
                item,
                &["content", "new_content", "file_content", "contents", "full_content", "text"],
            );
            let mut patch = field_str(item, &["patch", "diff", "unified_diff", "unified_patch"]);
            let mut action = field_str(item, &["action", "op", "operation", "type"]);
            let instructions =
                field_str(item, &["instructions", "instruction", "why", "note", "notes", "reason"]);
            // A model may put a diff in `content`.
            if patch.is_empty() && !content.is_empty() && looks_like_diff(&content) {
                patch = std::mem::take(&mut content);
            }
            if patch.is_empty()
                && !content.is_empty()
                && normalize_action(&action, false, true) == "patch"
            {
                patch = std::mem::take(&mut content);
            }
            if path.is_empty() && !patch.is_empty() {
                if let Ok(paths) = diff_target_paths(&patch) {
                    path = paths.into_iter().next().unwrap_or_default();
                }
            }
            action = normalize_action(&action, !patch.is_empty(), !content.is_empty());
            Ok(Change { path, action, content, patch, instructions })
        }
        _ => Err("change entry must be an object or a unified diff string".into()),
    }
}

impl Plan {
    /// Normalise and validate a plan from model JSON, accepting field aliases.
    pub fn from_value(
        value: &Value,
        repo: &str,
        issues: &[u64],
        model: &str,
    ) -> Result<Plan, String> {
        if !value.is_object() {
            return Err("plan must be a JSON object".into());
        }
        let summary = field_str(value, &["summary", "description", "rationale"]);
        let mut title = field_str(value, &["title", "name"]).trim().to_string();
        if title.is_empty() {
            title = summary.lines().next().unwrap_or("").trim().chars().take(80).collect();
        }
        let branch = field_str(value, &["branch", "branch_name"]);
        let raw_bump = field_str(value, &["version_bump", "version", "bump"]).to_ascii_lowercase();
        let version_bump = if raw_bump.contains("major") {
            "major".to_string()
        } else if raw_bump.contains("minor") {
            "minor".to_string()
        } else if raw_bump.contains("patch") {
            "patch".to_string()
        } else if raw_bump.is_empty() || raw_bump.contains("none") {
            "none".to_string()
        } else {
            raw_bump
        };
        let mut changes: Vec<Change> = Vec::new();
        let mut saw_changes_array = false;
        for key in ["changes", "files", "edits"] {
            if let Some(Value::Array(items)) = value.get(key) {
                saw_changes_array = true;
                for item in items {
                    changes.push(change_from_value(item)?);
                }
                break;
            }
        }
        if !saw_changes_array {
            if let Some(Value::Array(items)) = value.get("patches") {
                if items.iter().any(|i| i.is_object()) {
                    for item in items {
                        changes.push(change_from_value(item)?);
                    }
                    saw_changes_array = true;
                }
            }
        }
        if let Some(Value::String(diff)) = value.get("patch").filter(|v| v.is_string()) {
            if !diff.trim().is_empty() {
                changes.push(change_from_value(&Value::String(diff.clone()))?);
            }
        }
        if !saw_changes_array {
            if let Some(Value::Array(patch_list)) = value.get("patches") {
                for p in patch_list {
                    if let Value::String(s) = p {
                        changes.push(change_from_value(&Value::String(s.clone()))?);
                    }
                }
            }
        }
        let mut plan = Plan {
            id: field_str(value, &["id"]),
            title,
            summary,
            branch,
            version_bump,
            changes,
            tests: field_strings(value, &["tests", "test_plan"]),
            test_commands: field_strings(
                value,
                &["test_commands", "verify_commands", "verification_commands", "commands"],
            ),
            commit_message: field_str(
                value,
                &["commit_message", "commit", "commit_msg", "message", "pr_title"],
            ),
            risk: field_str(value, &["risk", "risks"]),
            issues: issues.to_vec(),
            repo: repo.to_string(),
            created_at: field_str(value, &["created_at"]),
            model: model.to_string(),
        };
        plan.title = plan.title.trim().to_string();
        if plan.title.is_empty() {
            return Err("plan has no title".into());
        }
        if plan.created_at.is_empty() {
            plan.created_at = chrono::Utc::now().to_rfc3339();
        }
        if plan.branch.is_empty() {
            plan.branch = default_branch(&plan.title, issues);
        }
        if plan.id.is_empty() {
            plan.id = default_id(repo, issues, &plan.title);
        }
        plan.validate()?;
        Ok(plan)
    }

    /// Reject unsafe branches and paths before anything touches a worktree.
    pub fn validate(&self) -> Result<(), String> {
        if self.title.is_empty() {
            return Err("plan has no title".into());
        }
        if !BRANCH_PREFIXES.iter().any(|p| self.branch.starts_with(p)) {
            return Err(format!(
                "branch `{}` must start with one of {}",
                self.branch,
                BRANCH_PREFIXES.join(" ")
            ));
        }
        if self.branch.len() > 90
            || !self
                .branch
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
        {
            return Err(format!(
                "branch `{}` has characters outside [A-Za-z0-9/_.-] or is too long",
                self.branch
            ));
        }
        for c in &self.changes {
            validate_path(&c.path)?;
            if c.content.len() > 400_000 {
                return Err(format!("change {} is too large for an automatic apply", c.path));
            }
            if c.patch.len() > 400_000 {
                return Err(format!("patch for {} is too large for an automatic apply", c.path));
            }
            if !c.patch.trim().is_empty() {
                validate_patch_paths(&c.patch)?;
            }
            if c.action == "patch" && c.patch.trim().is_empty() && c.content.is_empty() {
                return Err(format!("patch change {} has no diff", c.path));
            }
        }
        if !matches!(self.version_bump.as_str(), "" | "none" | "patch" | "minor" | "major") {
            return Err(format!(
                "version_bump `{}` must be none, patch, minor or major",
                self.version_bump
            ));
        }
        if self.commit_message.chars().count() > 4000 {
            return Err("commit_message is too long".into());
        }
        for cmd in &self.test_commands {
            validate_test_command(cmd)?;
        }
        Ok(())
    }

    /// Changes that write/apply files (full content or unified diff).
    pub fn writable_changes(&self) -> Vec<&Change> {
        self.changes.iter().filter(|c| change_is_writable(c)).collect()
    }

    /// Changes that are human notes.
    pub fn notes(&self) -> Vec<&Change> {
        self.changes.iter().filter(|c| !change_is_writable(c)).collect()
    }

    /// Subject line for commit/PR: first line of `commit_message` when it is a Conventional
    /// Commit, else derived from the branch kind and title.
    pub fn subject(&self, kind: &str) -> String {
        let first = self.commit_message.lines().next().unwrap_or("").trim();
        if !first.is_empty() && is_conventional_title(first) {
            return first.to_string();
        }
        let safe_kind =
            if BRANCH_PREFIXES.iter().any(|p| p == &format!("{kind}/")) { kind } else { "feat" };
        let title: String = self.title.replace(['\n', '\r'], " ").chars().take(64).collect();
        format!("{safe_kind}(community): {title}")
    }

    /// Remaining lines of `commit_message` after the subject line.
    pub fn commit_body(&self) -> String {
        let mut lines = self.commit_message.lines();
        let first = lines.next().unwrap_or("");
        if !is_conventional_title(first.trim()) {
            return String::new();
        }
        lines.collect::<Vec<_>>().join("\n").trim().to_string()
    }

    /// Save under `<state>/plans/<id>.json` and return the path.
    pub fn save(&self) -> Result<PathBuf, String> {
        let dir = state::ensure()?;
        let path = dir.join("plans").join(format!("{}.json", self.id));
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        state::write_atomic(&path, text.as_bytes())?;
        Ok(path)
    }

    /// Load a plan by id or path.
    pub fn load(id_or_path: &str) -> Result<Plan, String> {
        let path = if id_or_path.ends_with(".json") || id_or_path.contains('/') {
            PathBuf::from(id_or_path)
        } else {
            state::plans_dir().join(format!("{id_or_path}.json"))
        };
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("read plan {}: {e}", path.display()))?;
        let raw: Value = serde_json::from_str(&text)
            .map_err(|e| format!("plan JSON {}: {e}", path.display()))?;
        let plan: Plan = match serde_json::from_value::<Plan>(raw.clone()) {
            Ok(p) if !p.id.is_empty() && !p.branch.is_empty() => p,
            _ => {
                let issues: Vec<u64> = raw
                    .get("issues")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|n| n.as_u64()).collect())
                    .unwrap_or_default();
                let repo = raw.get("repo").and_then(|v| v.as_str()).unwrap_or("");
                let model = raw.get("model").and_then(|v| v.as_str()).unwrap_or("");
                Plan::from_value(&raw, repo, &issues, model)?
            }
        };
        plan.validate()?;
        Ok(plan)
    }
}

/// Repo-relative path only; no absolute, no `..`, no `.git`.
pub fn validate_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("change has an empty path".into());
    }
    if path.starts_with('/') || path.starts_with('~') || path.contains('\\') {
        return Err(format!("change path `{path}` must be repo-relative"));
    }
    if path
        .split('/')
        .any(|seg| seg == ".." || seg == ".git" || seg == ".github" && path.contains("secrets"))
    {
        return Err(format!("change path `{path}` is not allowed"));
    }
    if path.split('/').any(|seg| seg.is_empty()) {
        return Err(format!("change path `{path}` has an empty segment"));
    }
    Ok(())
}

/// True for `<type>(scope)?: summary` Conventional Commit titles accepted by CI.
pub fn is_conventional_title(line: &str) -> bool {
    let types =
        ["feat", "fix", "docs", "chore", "refactor", "test", "perf", "build", "ci", "revert"];
    let Some((head, summary)) = line.split_once(':') else {
        return false;
    };
    if summary.trim().is_empty() {
        return false;
    }
    let head = head.trim().trim_end_matches('!');
    let kind = head.split('(').next().unwrap_or("");
    types.contains(&kind)
}

/// Validate one cargo command accepted from a plan.
pub fn validate_test_command(cmd: &str) -> Result<(), String> {
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    if parts.is_empty() || parts[0] != "cargo" {
        return Err(format!("test command `{cmd}` must start with `cargo`"));
    }
    let sub = parts.get(1).copied().unwrap_or("");
    if !matches!(sub, "fmt" | "clippy" | "test" | "doc" | "build" | "check") {
        return Err(format!("test command `{cmd}` uses an unsupported cargo subcommand"));
    }
    if parts.iter().any(|p| {
        p.chars().any(|c| {
            !(c.is_ascii_alphanumeric()
                || matches!(c, '-' | '_' | '.' | '=' | '/' | ',' | ':' | '+'))
        })
    }) {
        return Err(format!("test command `{cmd}` has unsafe characters"));
    }
    Ok(())
}

/// Target paths touched by a unified diff (`+++ b/...` / `+++ path`).
pub fn diff_target_paths(patch: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for line in patch.lines() {
        let rest = match line.strip_prefix("+++ ") {
            Some(r) => r,
            None => continue,
        };
        let p = rest.trim().trim_matches('"');
        if p == "/dev/null" || p.is_empty() {
            continue;
        }
        let p = p.strip_prefix("b/").unwrap_or(p);
        validate_path(p)?;
        if !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    if out.is_empty() {
        return Err("unified diff has no `+++ b/<path>` target file".into());
    }
    Ok(out)
}

/// Validate every target path in a unified diff stays inside the repo.
pub fn validate_patch_paths(patch: &str) -> Result<(), String> {
    diff_target_paths(patch).map(|_| ())
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.chars().take(40).collect()
}

/// Derive a branch name from the title and issue numbers.
pub fn default_branch(title: &str, issues: &[u64]) -> String {
    let prefix = if title.to_ascii_lowercase().starts_with("fix")
        || title.to_ascii_lowercase().contains("bug")
    {
        "fix"
    } else if title.to_ascii_lowercase().starts_with("doc") {
        "docs"
    } else {
        "feat"
    };
    let nums: Vec<String> = issues.iter().map(|n| n.to_string()).collect();
    let slug = slug(title);
    if nums.is_empty() {
        format!("{prefix}/community-{slug}")
    } else {
        format!("{prefix}/community-{}-{slug}", nums.join("-"))
    }
}

/// Stable plan id from repo, issues and time.
pub fn default_id(repo: &str, issues: &[u64], title: &str) -> String {
    let name = repo.rsplit('/').next().unwrap_or(repo).to_ascii_lowercase();
    let nums: Vec<String> = issues.iter().map(|n| n.to_string()).collect();
    let ns = if nums.is_empty() { "0".to_string() } else { nums.join("-") };
    format!("p-{}-{}-{}-{}", name, ns, slug(title), chrono::Utc::now().format("%Y%m%d%H%M%S"))
}

/// Canonical JSON snapshot of a plan (used by tests and tooling).
pub fn plan_json(plan: &Plan) -> Value {
    json!(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_branch_and_paths() {
        let v = json!({
            "title": "Add a build request template",
            "summary": "docs only",
            "version_bump": "patch",
            "changes": [{"path": ".github/ISSUE_TEMPLATE/build_request.yml", "action": "create", "content": "name: Build request\\n"}]
        });
        let p =
            Plan::from_value(&v, "Lobotomy-Labs/Lobotomy Labs-Agent-Rs", &[12], "lobotomy-agent").unwrap();
        assert!(p.branch.starts_with("feat/community-12-"), "{}", p.branch);
        assert_eq!(p.writable_changes().len(), 1);
        assert!(p.id.starts_with("p-lobotomy-agent-rs-12-"));
    }

    #[test]
    fn rejects_traversal_and_bad_branch() {
        let v = json!({"title": "x", "branch": "main", "changes": [{"path":"../etc/passwd","content":"x"}]});
        let err = Plan::from_value(&v, "o/r", &[], "m").unwrap_err();
        assert!(err.contains("branch"), "{err}");

        let v = json!({"title": "x", "changes": [{"path":"../etc/passwd","content":"x"}]});
        let err = Plan::from_value(&v, "o/r", &[], "m").unwrap_err();
        assert!(err.contains("repo-relative") || err.contains("not allowed"), "{err}");
        assert!(validate_path(".git/config").is_err());
        assert!(validate_path("src/lib.rs").is_ok());
    }

    #[test]
    fn accepts_alias_fields_full_contents_commit_message_and_test_commands() {
        let v = json!({
            "name": "Fix demo function",
            "description": "Make demo return 2",
            "version": "patch",
            "branch_name": "fix/community-7-demo",
            "commit": "fix: make demo return 2",
            "files": [{
                "file": "src/lib.rs",
                "new_content": "pub fn demo() -> u32 {\n    2\n}\n"
            }],
            "test_commands": ["cargo test --locked", "cargo clippy --locked --all-targets -- -D warnings"],
            "risk": "low"
        });
        let p = Plan::from_value(&v, "o/r", &[7], "m").unwrap();
        assert_eq!(p.title, "Fix demo function");
        assert_eq!(p.version_bump, "patch");
        assert_eq!(p.branch, "fix/community-7-demo");
        assert_eq!(p.commit_message, "fix: make demo return 2");
        assert_eq!(p.changes.len(), 1);
        assert_eq!(p.changes[0].path, "src/lib.rs");
        assert_eq!(p.changes[0].action, "update");
        assert!(p.changes[0].content.contains("2"));
        assert_eq!(p.test_commands.len(), 2);
        assert_eq!(p.writable_changes().len(), 1);
        assert!(p.notes().is_empty());
    }

    #[test]
    fn accepts_unified_diff_change_and_validates_paths() {
        let diff = "diff --git a/docs/GUIDE.md b/docs/GUIDE.md\n--- a/docs/GUIDE.md\n+++ b/docs/GUIDE.md\n@@ -1,2 +1,2 @@\n # Guide\n-old line\n+new line\n";
        let v = json!({
            "title": "Update guide",
            "branch": "docs/community-3-guide",
            "changes": [{"path": "docs/GUIDE.md", "action": "patch", "diff": diff}],
            "commit_message": "docs: update guide line"
        });
        let p = Plan::from_value(&v, "o/r", &[3], "m").unwrap();
        assert_eq!(p.writable_changes().len(), 1);
        assert!(p.changes[0].is_patch());
        assert_eq!(diff_target_paths(&p.changes[0].patch).unwrap(), vec!["docs/GUIDE.md"]);

        // A model may put the diff in `content` or omit the path.
        let v =
            json!({"title": "Update guide", "branch": "docs/x", "changes": [{"content": diff}]});
        let p = Plan::from_value(&v, "o/r", &[], "m").unwrap();
        assert!(p.writable_changes()[0].is_patch());
        assert_eq!(p.changes[0].path, "docs/GUIDE.md");

        // Top-level patch string is accepted too.
        let v = json!({"title": "Update guide", "branch": "docs/x", "patch": diff});
        let p = Plan::from_value(&v, "o/r", &[], "m").unwrap();
        assert_eq!(p.writable_changes().len(), 1);

        // Path traversal hidden inside a diff is rejected.
        let bad = "--- a/ok\n+++ b/../evil\n@@ -1 +1 @@\n-x\n+y\n";
        let v = json!({"title": "evil", "changes": [{"path": "ok", "patch": bad}]});
        let err = Plan::from_value(&v, "o/r", &[], "m").unwrap_err();
        assert!(err.contains("repo-relative") || err.contains("not allowed"), "{err}");
        assert!(diff_target_paths(bad).is_err());
        assert!(validate_patch_paths("no diff headers here").is_err());
    }

    #[test]
    fn rejects_unsafe_test_commands_and_notes_are_not_writable() {
        let v = json!({"title": "x", "branch": "fix/x", "test_commands": ["rm -rf /"]});
        assert!(Plan::from_value(&v, "o/r", &[], "m").is_err());
        let v = json!({"title": "x", "branch": "fix/x", "test_commands": ["cargo test; rm -rf /"]});
        assert!(Plan::from_value(&v, "o/r", &[], "m").is_err());

        let v = json!({"title": "Needs human", "branch": "fix/x", "changes": [{"path": "docs/x.md", "action": "note", "instructions": "decide"}]});
        let p = Plan::from_value(&v, "o/r", &[], "m").unwrap();
        assert!(p.writable_changes().is_empty());
        assert_eq!(p.notes().len(), 1);
        assert!(validate_test_command("cargo test --locked").is_ok());
    }

    #[test]
    fn roundtrips_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("COMMUNITY_BUILD_HOME", dir.path());
        let v = json!({"title": "Docs tweak", "changes": []});
        let p = Plan::from_value(&v, "o/r", &[7], "m").unwrap();
        let path = p.save().unwrap();
        let back = Plan::load(path.to_str().unwrap()).unwrap();
        assert_eq!(back.id, p.id);
        let back2 = Plan::load(&p.id).unwrap();
        assert_eq!(back2.title, "Docs tweak");
        std::env::remove_var("COMMUNITY_BUILD_HOME");
    }
}
