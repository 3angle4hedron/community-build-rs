//! Wire format v1 for the plan-gate decision core (see WIRE.md).
//!
//! The pure-Rust twin of `rattle/core/src/main.rt`: given one plan's gate fields and an `apply`
//! flag it answers the same line as the Rattle build — refuse, or `OK` with the mode (dry-run vs
//! apply), writable/note counts and the derived commit subject. It reuses the real decision
//! functions in [`crate::plan`] and [`crate::plan::Change`] so there is one source of truth.

use crate::plan::{
    change_is_writable, diff_target_paths, is_conventional_title, normalize_action,
    validate_test_command, Change, BRANCH_PREFIXES,
};

/// Largest request body the core accepts, before the `too_large` refusal.
pub const MAX_INPUT: usize = 1 << 20;

/// One decoded change entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeReq {
    /// Repo-relative path.
    pub path: String,
    /// Raw action string (normalized by the core before classification).
    pub action: String,
    /// Full new file text (may be empty).
    pub content: String,
    /// Unified diff (may be empty).
    pub patch: String,
}

/// One decoded request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// True when `--apply` was requested.
    pub apply: bool,
    /// Plan title.
    pub title: String,
    /// Plan branch.
    pub branch: String,
    /// Already-normalized version bump (`""`, `none`, `patch`, `minor`, `major`).
    pub bump: String,
    /// Full commit message.
    pub commit: String,
    /// Changes to classify and validate.
    pub changes: Vec<ChangeReq>,
    /// Extra cargo commands the plan asks to run.
    pub tests: Vec<String>,
}

/// The pure decision for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// `apply` or `dry-run`.
    pub mode: String,
    /// Writable change count.
    pub writable: usize,
    /// Note/empty change count.
    pub notes: usize,
    /// Derived commit/PR subject.
    pub subject: String,
    /// Plan branch.
    pub branch: String,
}

fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

/// Decode one lowercase-hex field to UTF-8 text.
pub fn unhex(s: &str) -> Result<String, &'static str> {
    if s.len() % 2 != 0 {
        return Err("bad_hex");
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let b = s.as_bytes();
    for pair in b.chunks(2) {
        let hi = nibble(pair[0]).ok_or("bad_hex")?;
        let lo = nibble(pair[1]).ok_or("bad_hex")?;
        out.push(hi << 4 | lo);
    }
    String::from_utf8(out).map_err(|_| "bad_utf8")
}

/// Encode text as lowercase hex pairs.
pub fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn count_field(s: &str, max: usize, code: &'static str) -> Result<usize, &'static str> {
    if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(code);
    }
    let n: usize = s.parse().map_err(|_| code)?;
    if n > max {
        return Err(code);
    }
    Ok(n)
}

/// Parse one request. Every deviation from the grammar is an error code, never a guess.
pub fn parse(input: &str) -> Result<Request, &'static str> {
    let body = input.strip_suffix('\n').ok_or("bad_header")?;
    let mut lines = body.split('\n');
    if lines.next() != Some("CB1 PLAN") {
        return Err("bad_header");
    }
    let apply_line = lines.next().ok_or("short_body")?;
    let apply = match apply_line.strip_prefix("APPLY ").ok_or("bad_apply")? {
        "0" => false,
        "1" => true,
        _ => return Err("bad_apply"),
    };
    let title_line = lines.next().ok_or("short_body")?;
    let title = unhex(title_line.strip_prefix("TITLE ").ok_or("bad_title")?)?;
    let branch_line = lines.next().ok_or("short_body")?;
    let branch = unhex(branch_line.strip_prefix("BRANCH ").ok_or("bad_branch")?)?;
    let bump_line = lines.next().ok_or("short_body")?;
    let bump = unhex(bump_line.strip_prefix("BUMP ").ok_or("bad_bump")?)?;
    let commit_line = lines.next().ok_or("short_body")?;
    let commit = unhex(commit_line.strip_prefix("COMMIT ").ok_or("bad_commit")?)?;
    let changes_line = lines.next().ok_or("short_body")?;
    let n = count_field(
        changes_line.strip_prefix("CHANGES ").ok_or("bad_changes")?,
        512,
        "bad_changes",
    )?;
    let mut changes = Vec::with_capacity(n);
    for _ in 0..n {
        let path_line = lines.next().ok_or("short_body")?;
        let path = unhex(path_line.strip_prefix("PATH ").ok_or("bad_path")?)?;
        let action_line = lines.next().ok_or("short_body")?;
        let action = unhex(action_line.strip_prefix("ACTION ").ok_or("bad_action")?)?;
        let content_line = lines.next().ok_or("short_body")?;
        let content = unhex(content_line.strip_prefix("CONTENT ").ok_or("bad_content")?)?;
        let patch_line = lines.next().ok_or("short_body")?;
        let patch = unhex(patch_line.strip_prefix("PATCH ").ok_or("bad_patch")?)?;
        changes.push(ChangeReq { path, action, content, patch });
    }
    let tests_line = lines.next().ok_or("short_body")?;
    let m = count_field(tests_line.strip_prefix("TESTS ").ok_or("bad_tests")?, 256, "bad_tests")?;
    let mut tests = Vec::with_capacity(m);
    for _ in 0..m {
        let test_line = lines.next().ok_or("short_body")?;
        tests.push(unhex(test_line.strip_prefix("TEST ").ok_or("bad_test")?)?);
    }
    if lines.next().is_some() {
        return Err("trailing_data");
    }
    Ok(Request { apply, title, branch, bump, commit, changes, tests })
}

/// Map a `validate_path` failure to its refusal code (precedence matches `plan::validate_path`).
fn path_code(path: &str) -> Result<(), &'static str> {
    if path.is_empty() {
        return Err("empty_path");
    }
    if path.starts_with('/') || path.starts_with('~') || path.contains('\\') {
        return Err("repo_relative");
    }
    if path
        .split('/')
        .any(|seg| seg == ".." || seg == ".git" || (seg == ".github" && path.contains("secrets")))
    {
        return Err("forbidden_path");
    }
    if path.split('/').any(|seg| seg.is_empty()) {
        return Err("empty_segment");
    }
    Ok(())
}

/// Validate one change's patch targets, returning the first failure code.
fn patch_code(patch: &str) -> Result<(), &'static str> {
    if diff_target_paths(patch).is_err() {
        let mut targets = 0usize;
        for line in patch.lines() {
            let Some(rest) = line.strip_prefix("+++ ") else {
                continue;
            };
            let p = rest.trim().trim_matches('"');
            if p == "/dev/null" || p.is_empty() {
                continue;
            }
            let p = p.strip_prefix("b/").unwrap_or(p);
            path_code(p)?;
            targets += 1;
        }
        if targets == 0 {
            return Err("no_patch_target");
        }
        return Err("bad_patch_path");
    }
    Ok(())
}

fn branch_prefix_ok(branch: &str) -> bool {
    BRANCH_PREFIXES.iter().any(|p| branch.starts_with(p))
}

fn branch_chars_ok(branch: &str) -> bool {
    branch.len() <= 90
        && branch.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
}

fn to_change(c: &ChangeReq) -> Change {
    let action = normalize_action(&c.action, !c.patch.is_empty(), !c.content.is_empty());
    Change {
        path: c.path.clone(),
        action,
        content: c.content.clone(),
        patch: c.patch.clone(),
        instructions: String::new(),
    }
}

/// Decide the plan gate for a parsed request.
pub fn decide(req: &Request) -> Result<Decision, &'static str> {
    if req.title.is_empty() {
        return Err("empty_title");
    }
    if !branch_prefix_ok(&req.branch) {
        return Err("bad_branch_prefix");
    }
    if !branch_chars_ok(&req.branch) {
        return Err("bad_branch_chars");
    }
    let changes: Vec<Change> = req.changes.iter().map(to_change).collect();
    for c in &changes {
        path_code(&c.path)?;
        if c.content.len() > 400_000 {
            return Err("content_too_large");
        }
        if c.patch.len() > 400_000 {
            return Err("patch_too_large");
        }
        if !c.patch.trim().is_empty() {
            patch_code(&c.patch)?;
        }
        if c.action == "patch" && c.patch.trim().is_empty() && c.content.is_empty() {
            return Err("patch_no_diff");
        }
    }
    if !matches!(req.bump.as_str(), "" | "none" | "patch" | "minor" | "major") {
        return Err("bad_version_bump");
    }
    if req.commit.chars().count() > 4000 {
        return Err("commit_too_long");
    }
    for cmd in &req.tests {
        if validate_test_command(cmd).is_err() {
            return Err("bad_test_command");
        }
    }
    let writable = changes.iter().filter(|c| change_is_writable(c)).count();
    let notes = changes.len() - writable;
    if req.apply && writable == 0 {
        return Err("no_writable");
    }
    let subject = subject_for(req);
    Ok(Decision {
        mode: if req.apply { "apply".into() } else { "dry-run".into() },
        writable,
        notes,
        subject,
        branch: req.branch.clone(),
    })
}

fn subject_for(req: &Request) -> String {
    let first = req.commit.lines().next().unwrap_or("").trim();
    if !first.is_empty() && is_conventional_title(first) {
        return first.to_string();
    }
    let kind = req.branch.split('/').next().unwrap_or("");
    let safe_kind =
        if BRANCH_PREFIXES.iter().any(|p| *p == format!("{kind}/")) { kind } else { "feat" };
    let title: String = req.title.replace(['\n', '\r'], " ").chars().take(64).collect();
    format!("{safe_kind}(community): {title}")
}

/// Full request-to-response step: always exactly one line without the LF.
pub fn handle(input: &str) -> String {
    match parse(input).and_then(|req| decide(&req)) {
        Err(code) => format!("REFUSE {code}"),
        Ok(d) => format!(
            "OK {} {} {} {} {}",
            d.mode,
            d.writable,
            d.notes,
            hex(&d.subject),
            hex(&d.branch)
        ),
    }
}

/// Encode a request; the inverse of `parse` for valid inputs.
pub fn encode(req: &Request) -> String {
    let mut out = String::from("CB1 PLAN\n");
    out.push_str(&format!("APPLY {}\n", if req.apply { 1 } else { 0 }));
    out.push_str(&format!("TITLE {}\n", hex(&req.title)));
    out.push_str(&format!("BRANCH {}\n", hex(&req.branch)));
    out.push_str(&format!("BUMP {}\n", hex(&req.bump)));
    out.push_str(&format!("COMMIT {}\n", hex(&req.commit)));
    out.push_str(&format!("CHANGES {}\n", req.changes.len()));
    for c in &req.changes {
        out.push_str(&format!("PATH {}\n", hex(&c.path)));
        out.push_str(&format!("ACTION {}\n", hex(&c.action)));
        out.push_str(&format!("CONTENT {}\n", hex(&c.content)));
        out.push_str(&format!("PATCH {}\n", hex(&c.patch)));
    }
    out.push_str(&format!("TESTS {}\n", req.tests.len()));
    for t in &req.tests {
        out.push_str(&format!("TEST {}\n", hex(t)));
    }
    out
}

/// Encode the request for a real plan (used by the CLI wiring).
pub fn request_from_plan(plan: &crate::plan::Plan, apply: bool) -> Request {
    Request {
        apply,
        title: plan.title.clone(),
        branch: plan.branch.clone(),
        bump: plan.version_bump.clone(),
        commit: plan.commit_message.clone(),
        changes: plan
            .changes
            .iter()
            .map(|c| ChangeReq {
                path: c.path.clone(),
                action: c.action.clone(),
                content: c.content.clone(),
                patch: c.patch.clone(),
            })
            .collect(),
        tests: plan.test_commands.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::validate_path;

    fn sample() -> Request {
        Request {
            apply: false,
            title: "Add a docs note".into(),
            branch: "docs/community-7-docs".into(),
            bump: "none".into(),
            commit: String::new(),
            changes: vec![ChangeReq {
                path: "docs/x.md".into(),
                action: "".into(),
                content: "hi\n".into(),
                patch: String::new(),
            }],
            tests: vec![],
        }
    }

    #[test]
    fn encode_parse_round_trip() {
        let req = sample();
        let text = encode(&req);
        assert_eq!(parse(&text).unwrap(), req);
    }

    #[test]
    fn derive_subject_and_writability() {
        let req = sample();
        assert_eq!(
            handle(&encode(&req)),
            format!(
                "OK dry-run 1 0 {} {}",
                hex("docs(community): Add a docs note"),
                hex("docs/community-7-docs")
            )
        );
        let mut with_commit = sample();
        with_commit.commit = "fix: tighten the gate".into();
        with_commit.branch = "fix/x".into();
        assert_eq!(
            handle(&encode(&with_commit)),
            format!("OK dry-run 1 0 {} {}", hex("fix: tighten the gate"), hex("fix/x"))
        );
    }

    #[test]
    fn path_codes_match_validate_path() {
        let cases = [
            "",
            "/etc/passwd",
            "~/x",
            "a\\b",
            "../x",
            "a/../b",
            ".git/config",
            ".github/secrets/x",
            "a//b",
            "src/lib.rs",
            "docs/guide.md",
        ];
        for p in cases {
            assert_eq!(path_code(p).is_ok(), validate_path(p).is_ok(), "path {p:?}");
        }
    }

    #[test]
    fn patch_codes_match_diff_target_paths() {
        let good = "--- a/ok\n+++ b/ok\n@@ -1 +1 @@\n-x\n+y\n";
        assert_eq!(patch_code(good).is_ok(), diff_target_paths(good).is_ok());
        let bad = "--- a/ok\n+++ b/../evil\n@@ -1 +1 @@\n-x\n+y\n";
        assert_eq!(patch_code(bad), Err("forbidden_path"));
        assert_eq!(patch_code("no headers"), Err("no_patch_target"));
    }

    #[test]
    fn malformed_requests_never_ok() {
        let good = encode(&sample());
        let cases: &[(&str, String, &str)] = &[
            ("empty", String::new(), "REFUSE bad_header"),
            ("no-final-lf", good.trim_end().to_string(), "REFUSE bad_header"),
            ("wrong-version", good.replace("CB1", "CB2"), "REFUSE bad_header"),
            ("bad-apply", good.replace("APPLY 0", "APPLY 2"), "REFUSE bad_apply"),
            ("bad-title", good.replace("TITLE ", "TITL "), "REFUSE bad_title"),
            ("bad-branch", good.replace("BRANCH ", "BRANC "), "REFUSE bad_branch"),
            ("bad-bump", good.replace("BUMP ", "BMP "), "REFUSE bad_bump"),
            ("bad-commit", good.replace("COMMIT ", "COMMT "), "REFUSE bad_commit"),
            ("bad-changes", good.replace("CHANGES 1", "CHANGES x"), "REFUSE bad_changes"),
            ("bad-path", good.replace("PATH ", "PTH "), "REFUSE bad_path"),
            ("bad-action", good.replace("ACTION ", "ACTN "), "REFUSE bad_action"),
            ("bad-content", good.replace("CONTENT ", "CONTNT "), "REFUSE bad_content"),
            ("bad-patch", good.replace("PATCH ", "PTCH "), "REFUSE bad_patch"),
            ("bad-tests", good.replace("TESTS 0", "TESTS x"), "REFUSE bad_tests"),
            ("bad-test", good.replace("TESTS 0\n", "TESTS 1\nX \n"), "REFUSE bad_test"),
            ("odd-hex", good.replace(&hex("Add a docs note"), "6"), "REFUSE bad_hex"),
            (
                "upper-hex",
                good.replace(
                    &format!("PATH {}", hex("docs/x.md")),
                    &format!("PATH {}", hex("docs/x.md").to_uppercase()),
                ),
                "REFUSE bad_hex",
            ),
            (
                "bad-utf8",
                format!(
                    "CB1 PLAN\nAPPLY 0\nTITLE ff\nBRANCH {}\nBUMP \nCOMMIT \nCHANGES 0\nTESTS 0\n",
                    hex("docs/x")
                ),
                "REFUSE bad_utf8",
            ),
            ("trailing-line", format!("{good}00\n"), "REFUSE trailing_data"),
            ("short-body", "CB1 PLAN\nAPPLY 0\n".to_string(), "REFUSE short_body"),
            ("crlf", good.replace('\n', "\r\n"), "REFUSE bad_header"),
        ];
        for (name, req, want) in cases {
            let got = handle(req);
            assert_eq!(got, *want, "{name}");
        }
    }
}
