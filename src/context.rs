//! Compact repository context pack for the master brain.
//!
//! Before asking the brain for a plan, gather the real files the issue talks about (from `HEAD`,
//! capped), the file list and recent git history so the reply can contain concrete file contents
//! or unified diffs instead of vague notes.

use crate::signal::Signal;
use std::path::Path;
use std::process::Command;

const MAX_FILE_CHARS: usize = 6000;
const MAX_FILES: usize = 6;
const MAX_FILE_LIST: usize = 300;
const MAX_LOG_CHARS: usize = 2500;
const MAX_TOTAL_CHARS: usize = 28_000;

fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(dir).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Extract candidate repo-relative file paths mentioned in the issue text.
pub fn candidate_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split_whitespace() {
        let cand = raw
            .trim_matches(|c: char| {
                matches!(
                    c,
                    '`' | '\''
                        | '"'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | '{'
                        | '}'
                        | ','
                        | ';'
                        | ':'
                        | '!'
                        | '?'
                        | '*'
                )
            })
            .trim_start_matches('.')
            .trim_end_matches('.')
            .to_string();
        if cand.is_empty()
            || cand.starts_with('/')
            || cand.starts_with("http://")
            || cand.starts_with("https://")
            || cand.contains("..")
            || cand.starts_with('-')
        {
            continue;
        }
        let looks_path = cand.contains('/') || cand.contains('.');
        if !looks_path || cand.chars().count() > 160 {
            continue;
        }
        if !cand.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')) {
            continue;
        }
        if !out.contains(&cand) {
            out.push(cand);
        }
    }
    out
}

fn tracked_files(dir: &Path) -> Vec<String> {
    git_out(dir, &["ls-files"])
        .map(|s| s.lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

fn read_at_head(dir: &Path, rel: &str) -> Option<String> {
    if dir.join(".git").exists() {
        if let Some(text) = git_out(dir, &["show", &format!("HEAD:{rel}")]) {
            return Some(text);
        }
    }
    std::fs::read_to_string(dir.join(rel)).ok()
}

/// Referenced files that actually exist in the checkout, in issue order.
pub fn referenced_files(dir: &Path, signals: &[Signal]) -> Vec<String> {
    let tracked = tracked_files(dir);
    let mut text = String::new();
    for s in signals {
        text.push_str(&s.title);
        text.push('\n');
        text.push_str(&s.body);
        text.push('\n');
    }
    let mut out = Vec::new();
    for cand in candidate_paths(&text) {
        let exists = tracked.iter().any(|t| t == &cand) || dir.join(&cand).is_file();
        if exists && !out.contains(&cand) {
            out.push(cand);
        }
    }
    out
}

/// Build the compact context pack: file list, recent log and referenced file contents at HEAD.
pub fn collect_context(repo: &str, dir: &Path, signals: &[Signal]) -> String {
    let mut out = String::new();
    out.push_str(&format!("Repository: {repo}\n"));
    if !dir.join(".git").exists() {
        out.push_str(&format!(
            "Local checkout not available at {} — base the plan on the issue and repo conventions.\n",
            dir.display()
        ));
    } else {
        let head = git_out(dir, &["rev-parse", "--short", "HEAD"]).unwrap_or_default();
        let branch = git_out(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
        out.push_str(&format!("Checkout: {} at {branch} {head}\n", dir.display()));
    }
    let log = git_out(dir, &["log", "--oneline", "-12"]).unwrap_or_default();
    if !log.is_empty() {
        out.push_str("\n### Recent commits\n```text\n");
        out.push_str(&truncate(&log, MAX_LOG_CHARS));
        out.push_str("\n```\n");
    }
    let files = tracked_files(dir);
    if !files.is_empty() {
        out.push_str(&format!(
            "\n### Tracked files (first {}, total {})\n```text\n",
            files.len().min(MAX_FILE_LIST),
            files.len()
        ));
        for f in files.iter().take(MAX_FILE_LIST) {
            out.push_str(f);
            out.push('\n');
        }
        out.push_str("```\n");
    }
    let mut refs = referenced_files(dir, signals);
    if refs.is_empty() {
        // No file named in the issue: include orientation files when present.
        for f in ["README.md", "Cargo.toml", "src/lib.rs", "docs/LABELS.md"] {
            if dir.join(f).is_file() {
                refs.push(f.to_string());
            }
        }
    }
    refs.truncate(MAX_FILES);
    if !refs.is_empty() {
        out.push_str("\n### Referenced files at HEAD\n");
        for rel in &refs {
            if let Some(text) = read_at_head(dir, rel) {
                out.push_str(&format!(
                    "\n#### {rel} ({} lines, showing up to {MAX_FILE_CHARS} chars)\n```text\n{}\n```\n",
                    text.lines().count(),
                    truncate(&text, MAX_FILE_CHARS)
                ));
            } else {
                out.push_str(&format!("\n#### {rel} (new or not present in the checkout)\n"));
            }
        }
    }
    out.push_str(
        "\nUse these real files to produce CONCRETE edits: full new file text in `content` \
(when creating a file or rewriting one completely) or a unified diff in `patch` \
(`--- a/<path>` / `+++ b/<path>`). Never return a note-only plan when a concrete change is \
possible; no placeholders like \"...\" or \"rest unchanged\".\n",
    );
    truncate(&out, MAX_TOTAL_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sig(title: &str, body: &str) -> Signal {
        Signal {
            source: "github".into(),
            repo: "o/r".into(),
            number: Some(7),
            title: title.into(),
            body: body.into(),
            labels: vec!["bug".into(), "errfix".into(), "auto-fix".into()],
            author: "x".into(),
            url: String::new(),
            created_at: String::new(),
        }
    }

    fn git_fixture(dir: &Path) {
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n")
            .unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn demo() -> u32 {\n    1\n}\n").unwrap();
        fs::write(dir.join("docs/GUIDE.md"), "# Guide\nold line\n").unwrap();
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
                "initial commit",
            ],
        ] {
            let out = Command::new("git").args(&args).current_dir(dir).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[test]
    fn parses_candidate_paths_from_issue_text() {
        let paths = candidate_paths(
            "Update `src/lib.rs` and docs/GUIDE.md; see https://example.com/a/b and /home/x/y and ../etc/passwd",
        );
        assert!(paths.contains(&"src/lib.rs".to_string()), "{paths:?}");
        assert!(paths.contains(&"docs/GUIDE.md".to_string()), "{paths:?}");
        assert!(!paths.iter().any(|p| p.starts_with("http")), "{paths:?}");
        assert!(!paths.iter().any(|p| p.starts_with('/')), "{paths:?}");
        assert!(!paths.iter().any(|p| p.contains("..")), "{paths:?}");
    }

    #[test]
    fn context_pack_has_head_contents_log_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir_all(&root).unwrap();
        git_fixture(&root);
        let s =
            sig("Add demo function docs", "Change src/lib.rs to return 2 and update docs/GUIDE.md");
        let ctx = collect_context("o/r", &root, &[s]);
        assert!(ctx.contains("Repository: o/r"), "{ctx}");
        assert!(ctx.contains("initial commit"), "{ctx}");
        assert!(ctx.contains("Referenced files at HEAD"), "{ctx}");
        assert!(ctx.contains("#### src/lib.rs"), "{ctx}");
        assert!(ctx.contains("pub fn demo() -> u32"), "{ctx}");
        assert!(ctx.contains("#### docs/GUIDE.md"), "{ctx}");
        assert!(ctx.contains("# Guide"), "{ctx}");
        assert!(ctx.contains("Tracked files"), "{ctx}");
        assert!(ctx.contains("Never return a note-only plan"), "{ctx}");
    }

    #[test]
    fn context_pack_handles_missing_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope");
        let ctx = collect_context("o/r", &missing, &[sig("Fix a thing", "Do the thing")]);
        assert!(ctx.contains("Local checkout not available"), "{ctx}");
        assert!(ctx.contains("Repository: o/r"), "{ctx}");
    }
}
