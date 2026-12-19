//! The master brain's plan for one community change.

use crate::state;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One file change proposed by the master brain.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Change {
    /// Repo-relative path.
    pub path: String,
    /// `create`, `update` or `note` (note = human instruction, nothing written).
    #[serde(default)]
    pub action: String,
    /// Full new file text for create/update.
    #[serde(default)]
    pub content: String,
    /// Why this change, or what a human should do for a `note`.
    #[serde(default)]
    pub instructions: String,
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

impl Plan {
    /// Normalise and validate a plan from model JSON.
    pub fn from_value(
        value: &serde_json::Value,
        repo: &str,
        issues: &[u64],
        model: &str,
    ) -> Result<Plan, String> {
        let mut plan: Plan =
            serde_json::from_value(value.clone()).map_err(|e| format!("plan shape: {e}"))?;
        plan.title = plan.title.trim().to_string();
        if plan.title.is_empty() {
            return Err("plan has no title".into());
        }
        plan.repo = repo.to_string();
        plan.issues = issues.to_vec();
        plan.model = model.to_string();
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
        }
        if !matches!(self.version_bump.as_str(), "" | "none" | "patch" | "minor" | "major") {
            return Err(format!(
                "version_bump `{}` must be none, patch, minor or major",
                self.version_bump
            ));
        }
        Ok(())
    }

    /// Changes that write files (`content` present, action create/update).
    pub fn writable_changes(&self) -> Vec<&Change> {
        self.changes
            .iter()
            .filter(|c| {
                !c.content.is_empty()
                    && matches!(c.action.as_str(), "" | "create" | "update" | "modify")
            })
            .collect()
    }

    /// Changes that are human notes.
    pub fn notes(&self) -> Vec<&Change> {
        self.changes.iter().filter(|c| c.content.is_empty() || c.action == "note").collect()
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
        let plan: Plan = serde_json::from_str(&text)
            .map_err(|e| format!("plan JSON {}: {e}", path.display()))?;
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
            Plan::from_value(&v, "Hermes-cli-rs/Hermes-Agent-Rs", &[12], "hermes-agent").unwrap();
        assert!(p.branch.starts_with("feat/community-12-"), "{}", p.branch);
        assert_eq!(p.writable_changes().len(), 1);
        assert!(p.id.starts_with("p-hermes-agent-rs-12-"));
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
