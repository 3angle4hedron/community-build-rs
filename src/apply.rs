//! Deterministic plan application: validate every path, `git apply --check` every unified diff
//! before writing anything, then write full-content changes and apply diffs.

use crate::plan::{diff_target_paths, validate_patch_paths, Plan};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Run `git apply --check` (or apply) on a unified diff fed on stdin.
pub fn git_apply(dir: &Path, patch: &str, check_only: bool) -> Result<(), String> {
    let mut args: Vec<&str> = vec!["apply", "--whitespace=nowarn"];
    if check_only {
        args.push("--check");
    }
    args.push("-");
    let mut child = Command::new("git")
        .args(&args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("run git apply: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(patch.as_bytes()).map_err(|e| format!("write patch to git apply: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("wait git apply: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg: String = err.trim().chars().take(600).collect();
        return Err(format!("git apply{} failed: {msg}", if check_only { " --check" } else { "" }));
    }
    Ok(())
}

/// Apply all writable changes of `plan` under `dir` deterministically.
///
/// Returns the repo-relative paths touched. Patches are all checked with `git apply --check`
/// before any file is written, so a bad patch fails with no partial writes.
pub fn apply_plan_changes(dir: &Path, plan: &Plan) -> Result<Vec<String>, String> {
    let writable = plan.writable_changes();
    if writable.is_empty() {
        return Ok(Vec::new());
    }
    for c in &writable {
        crate::safe_join_check(dir, &c.path)?;
        if c.is_patch() {
            validate_patch_paths(&c.patch)?;
            git_apply(dir, &c.patch, true)
                .map_err(|e| format!("patch for {} does not apply: {e}", c.path))?;
        } else if c.content.is_empty() {
            return Err(format!("change {} has no content or patch", c.path));
        }
    }
    let mut touched: Vec<String> = Vec::new();
    for c in &writable {
        if c.is_patch() {
            continue;
        }
        let target = crate::safe_join_check(dir, &c.path)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        std::fs::write(&target, c.content.as_bytes())
            .map_err(|e| format!("write {}: {e}", target.display()))?;
    }
    for c in &writable {
        if c.is_patch() {
            git_apply(dir, &c.patch, false)
                .map_err(|e| format!("apply patch for {}: {e}", c.path))?;
            for p in diff_target_paths(&c.patch)? {
                if !touched.contains(&p) {
                    touched.push(p);
                }
            }
        } else if !touched.contains(&c.path) {
            touched.push(c.path.clone());
        }
    }
    Ok(touched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Plan;
    use serde_json::json;
    use std::fs;
    use std::process::Command;

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(".gitattributes"), "a.txt text eol=lf\n").unwrap();
        fs::write(root.join("a.txt"), "old\n").unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["add", "-A"],
            vec![
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "-m",
                "init",
            ],
        ] {
            let out = Command::new("git").args(&args).current_dir(root).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
        dir
    }

    #[test]
    fn writes_full_content_and_applies_unified_diff() {
        let dir = repo();
        let root = dir.path();
        let patch =
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+patched\n";
        let v = json!({
            "title": "Patch a and add b",
            "branch": "fix/x",
            "changes": [
                {"path": "b/new.txt", "action": "create", "content": "hello\n"},
                {"path": "a.txt", "action": "patch", "patch": patch}
            ]
        });
        let plan = Plan::from_value(&v, "o/r", &[], "m").unwrap();
        let touched = apply_plan_changes(root, &plan).unwrap();
        assert_eq!(touched, vec!["b/new.txt".to_string(), "a.txt".to_string()]);
        // git apply checks out through core.autocrlf on Windows, so normalize CRLF before comparing.
        assert_eq!(
            fs::read_to_string(root.join("a.txt")).unwrap().replace("\r\n", "\n"),
            "patched\n"
        );
        assert_eq!(fs::read_to_string(root.join("b/new.txt")).unwrap(), "hello\n");
    }

    #[test]
    fn bad_patch_fails_check_before_any_write() {
        let dir = repo();
        let root = dir.path();
        let bad = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-does-not-match\n+new\n";
        let v = json!({
            "title": "Bad patch with content sibling",
            "branch": "fix/x",
            "changes": [
                {"path": "c.txt", "action": "create", "content": "should not be written\n"},
                {"path": "a.txt", "action": "patch", "patch": bad}
            ]
        });
        let plan = Plan::from_value(&v, "o/r", &[], "m").unwrap();
        let err = apply_plan_changes(root, &plan).unwrap_err();
        assert!(err.contains("does not apply"), "{err}");
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "old\n");
        assert!(!root.join("c.txt").exists());
    }

    #[test]
    fn refuses_paths_that_escape_the_repo() {
        let dir = repo();
        let root = dir.path();
        let plan = Plan {
            id: "p".into(),
            title: "evil".into(),
            summary: String::new(),
            branch: "fix/x".into(),
            version_bump: "patch".into(),
            changes: vec![crate::plan::Change {
                path: "../escape.txt".into(),
                action: "create".into(),
                content: "x".into(),
                patch: String::new(),
                instructions: String::new(),
            }],
            tests: vec![],
            test_commands: vec![],
            commit_message: String::new(),
            risk: String::new(),
            issues: vec![],
            repo: "o/r".into(),
            created_at: String::new(),
            model: String::new(),
        };
        let err = apply_plan_changes(root, &plan).unwrap_err();
        assert!(err.contains("repo-relative") || err.contains("not allowed"), "{err}");
        assert!(!dir.path().parent().unwrap().join("escape.txt").exists());
    }
}
