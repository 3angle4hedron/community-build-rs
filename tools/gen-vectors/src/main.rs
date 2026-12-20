//! Writes vectors/community-build-v1.jsonl. Every expectation comes from the pure-Rust twin
//! (`community_build::rattle_wire::handle`), the oracle the Rattle core must match.
//!
//! usage: gen-vectors <out.jsonl>

use community_build::rattle_wire::{encode, handle, hex, ChangeReq, Request};
use serde_json::json;

fn ch(path: &str, action: &str, content: &str, patch: &str) -> ChangeReq {
    ChangeReq {
        path: path.into(),
        action: action.into(),
        content: content.into(),
        patch: patch.into(),
    }
}

fn mk(
    apply: bool,
    title: &str,
    branch: &str,
    bump: &str,
    commit: &str,
    changes: Vec<ChangeReq>,
    tests: &[&str],
) -> Request {
    Request {
        apply,
        title: title.into(),
        branch: branch.into(),
        bump: bump.into(),
        commit: commit.into(),
        changes,
        tests: tests.iter().map(|s| s.to_string()).collect(),
    }
}

fn add(lines: &mut Vec<String>, name: &str, req: &Request) -> String {
    let expect = handle(&encode(req));
    lines.push(
        json!({
            "name": name,
            "apply": req.apply,
            "title": req.title,
            "branch": req.branch,
            "bump": req.bump,
            "commit": req.commit,
            "changes": req.changes.iter().map(|c| json!({
                "path": c.path, "action": c.action, "content": c.content, "patch": c.patch
            })).collect::<Vec<_>>(),
            "tests": req.tests,
            "expect": expect,
        })
        .to_string(),
    );
    expect
}

fn add_raw(lines: &mut Vec<String>, name: &str, raw: &str, expect: &str) {
    let got = handle(raw);
    assert_eq!(got, expect, "raw vector {name}");
    lines.push(json!({ "name": name, "raw": raw, "expect": got }).to_string());
}

fn main() {
    let out = std::env::args().nth(1).expect("usage: gen-vectors <out.jsonl>");
    let mut lines: Vec<String> = Vec::new();

    let good_patch =
        "diff --git a/docs/x.md b/docs/x.md\n--- a/docs/x.md\n+++ b/docs/x.md\n@@ -1 +1 @@\n-old\n+new\n";
    let crlf_patch = "--- a/docs/x.md\r\n+++ b/docs/x.md\r\n@@ -1 +1 @@\r\n-old\r\n+new\r\n";

    // ---- OK dry-run: create / update / patch / note classification
    let e = add(
        &mut lines,
        "dry-run-create-content",
        &mk(
            false,
            "Add a docs note",
            "docs/community-7-docs",
            "none",
            "",
            vec![ch("docs/x.md", "create", "hi\n", "")],
            &[],
        ),
    );
    assert_eq!(
        e,
        format!(
            "OK dry-run 1 0 {} {}",
            hex("docs(community): Add a docs note"),
            hex("docs/community-7-docs")
        )
    );
    let e = add(
        &mut lines,
        "dry-run-note-only",
        &mk(
            false,
            "Needs a human decision",
            "fix/community-8-human",
            "",
            "",
            vec![ch("docs/x.md", "note", "", "")],
            &[],
        ),
    );
    assert_eq!(
        e,
        format!(
            "OK dry-run 0 1 {} {}",
            hex("fix(community): Needs a human decision"),
            hex("fix/community-8-human")
        )
    );
    let e = add(
        &mut lines,
        "dry-run-zero-changes",
        &mk(false, "Empty plan", "feat/empty", "none", "", vec![], &[]),
    );
    assert_eq!(
        e,
        format!("OK dry-run 0 0 {} {}", hex("feat(community): Empty plan"), hex("feat/empty"))
    );
    let e = add(
        &mut lines,
        "apply-create-content",
        &mk(
            true,
            "Add file",
            "feat/community-1-add",
            "patch",
            "",
            vec![ch("src/new.rs", "create", "pub fn x() {}\n", "")],
            &[],
        ),
    );
    assert_eq!(
        e,
        format!(
            "OK apply 1 0 {} {}",
            hex("feat(community): Add file"),
            hex("feat/community-1-add")
        )
    );
    let e = add(
        &mut lines,
        "apply-patch-diff",
        &mk(
            true,
            "Patch docs",
            "docs/x",
            "none",
            "",
            vec![ch("docs/x.md", "patch", "", good_patch)],
            &[],
        ),
    );
    assert_eq!(e, format!("OK apply 1 0 {} {}", hex("docs(community): Patch docs"), hex("docs/x")));
    let e = add(
        &mut lines,
        "apply-mixed-create-and-note",
        &mk(
            true,
            "Create plus note",
            "feat/mixed",
            "minor",
            "",
            vec![ch("src/a.rs", "create", "x\n", ""), ch("docs/b.md", "note", "decide later", "")],
            &[],
        ),
    );
    assert_eq!(
        e,
        format!("OK apply 1 1 {} {}", hex("feat(community): Create plus note"), hex("feat/mixed"))
    );
    add(
        &mut lines,
        "dry-run-two-writable-one-note",
        &mk(
            false,
            "Two creates and a note",
            "feat/multi",
            "",
            "",
            vec![
                ch("src/a.rs", "create", "a\n", ""),
                ch("src/b.rs", "update", "b\n", ""),
                ch("docs/c.md", "note", "later", ""),
            ],
            &[],
        ),
    );
    add(
        &mut lines,
        "dry-run-one-writable-one-note",
        &mk(
            false,
            "One create and a note",
            "feat/one",
            "",
            "",
            vec![ch("src/a.rs", "create", "a\n", ""), ch("docs/c.md", "note", "later", "")],
            &[],
        ),
    );
    add(
        &mut lines,
        "dry-run-mixed-note-content",
        &mk(
            false,
            "Note with content",
            "fix/n",
            "",
            "",
            vec![ch("docs/x.md", "note", "ignored body", "")],
            &[],
        ),
    );
    add(
        &mut lines,
        "dry-run-patch-action-content-only",
        &mk(
            false,
            "Patch action content only",
            "fix/a",
            "",
            "",
            vec![ch("docs/x.md", "patch", "just text", "")],
            &[],
        ),
    );
    add(
        &mut lines,
        "dry-run-unknown-action-with-content",
        &mk(
            false,
            "Unknown action",
            "fix/a",
            "",
            "",
            vec![ch("docs/x.md", "weird", "text", "")],
            &[],
        ),
    );
    add(
        &mut lines,
        "dry-run-unknown-action-with-patch",
        &mk(
            false,
            "Unknown action patch",
            "fix/a",
            "",
            "",
            vec![ch("docs/x.md", "weird", "", good_patch)],
            &[],
        ),
    );

    // ---- action aliases (normalize_action)
    for (alias, expect_writable) in [
        ("modify", 1),
        ("change", 1),
        ("replace", 1),
        ("full", 1),
        ("rewrite", 1),
        ("new", 1),
        ("add", 1),
        ("UPDATE", 1),
        ("  create  ", 1),
    ] {
        let e = add(
            &mut lines,
            &format!("action-alias-content-{alias}"),
            &mk(false, "Alias", "feat/a", "", "", vec![ch("src/x.rs", alias, "body\n", "")], &[]),
        );
        assert_eq!(e.split(' ').nth(2).unwrap(), expect_writable.to_string(), "alias {alias}: {e}");
    }
    for alias in ["diff", "unified_diff", "apply", "PATCH"] {
        let e = add(
            &mut lines,
            &format!("action-alias-patch-{alias}"),
            &mk(
                false,
                "Alias patch",
                "feat/a",
                "",
                "",
                vec![ch("docs/x.md", alias, "", good_patch)],
                &[],
            ),
        );
        assert_eq!(e.split(' ').nth(2).unwrap(), "1", "alias {alias}: {e}");
    }
    for (name, action, content) in [
        ("empty-action-content", "", "body\n"),
        ("empty-action-no-content", "", ""),
        ("empty-action-whitespace-content", "", "   "),
    ] {
        add(
            &mut lines,
            name,
            &mk(
                false,
                "Default action",
                "feat/a",
                "",
                "",
                vec![ch("src/x.rs", action, content, "")],
                &[],
            ),
        );
    }
    add(
        &mut lines,
        "empty-action-whitespace-patch",
        &mk(false, "Default patch", "fix/a", "", "", vec![ch("docs/x.md", "", "", "   \n")], &[]),
    );
    add(
        &mut lines,
        "note-action-with-patch-ignored",
        &mk(
            false,
            "Note wins over patch",
            "fix/a",
            "",
            "",
            vec![ch("docs/x.md", "note", "", good_patch)],
            &[],
        ),
    );

    // ---- subjects: conventional commits and derived branch kinds
    for (name, commit, branch, title, want_subject) in [
        (
            "subject-conventional-fix",
            "fix: tighten the gate",
            "fix/a",
            "Ignored title",
            "fix: tighten the gate",
        ),
        (
            "subject-conventional-scope",
            "feat(api): add route",
            "feat/a",
            "Ignored",
            "feat(api): add route",
        ),
        (
            "subject-conventional-bang",
            "fix!: break the api",
            "fix/a",
            "Ignored",
            "fix!: break the api",
        ),
        (
            "subject-conventional-revert",
            "revert: drop change",
            "fix/a",
            "Ignored",
            "revert: drop change",
        ),
        ("subject-conventional-trim", "  chore: trim me  ", "chore/a", "Ignored", "chore: trim me"),
        (
            "subject-multiline-first",
            "docs: first line\nsecond line",
            "docs/a",
            "Ignored",
            "docs: first line",
        ),
        (
            "subject-nonconventional",
            "Update stuff",
            "docs/a",
            "Update the guide",
            "docs(community): Update the guide",
        ),
        ("subject-empty-summary", "fix:   ", "fix/a", "No summary", "fix(community): No summary"),
        ("subject-bad-kind", "nope: x", "fix/a", "Bad kind", "fix(community): Bad kind"),
        ("subject-feat-kind", "nope", "feat/a", "Feat kind", "feat(community): Feat kind"),
        ("subject-fix-kind", "nope", "fix/a", "Fix kind", "fix(community): Fix kind"),
        ("subject-docs-kind", "nope", "docs/a", "Docs kind", "docs(community): Docs kind"),
        ("subject-chore-kind", "nope", "chore/a", "Chore kind", "chore(community): Chore kind"),
        (
            "subject-refactor-kind",
            "nope",
            "refactor/a",
            "Refactor kind",
            "refactor(community): Refactor kind",
        ),
        ("subject-test-kind", "nope", "test/a", "Test kind", "test(community): Test kind"),
        ("subject-perf-kind", "nope", "perf/a", "Perf kind", "perf(community): Perf kind"),
        ("subject-ci-kind", "nope", "ci/a", "Ci kind", "ci(community): Ci kind"),
        ("subject-build-kind", "nope", "build/a", "Build kind", "build(community): Build kind"),
    ] {
        let e = add(&mut lines, name, &mk(false, title, branch, "", commit, vec![], &[]));
        assert_eq!(
            e.split(' ').nth(4).map(|h| community_build::rattle_wire::unhex(h).unwrap()),
            Some(want_subject.to_string()),
            "subject {name}: {e}"
        );
    }
    add(
        &mut lines,
        "subject-title-newlines-replaced",
        &mk(false, "Line one\nLine two\rLine three", "feat/a", "", "", vec![], &[]),
    );
    let long_title = "A".repeat(80);
    let e = add(
        &mut lines,
        "subject-title-truncated-64",
        &mk(false, &long_title, "feat/a", "", "", vec![], &[]),
    );
    let subj = community_build::rattle_wire::unhex(e.split(' ').nth(4).unwrap()).unwrap();
    assert_eq!(subj.chars().count(), "feat(community): ".len() + 64, "truncated subject: {subj}");
    add(
        &mut lines,
        "subject-title-unicode",
        &mk(false, "Corrige l'erreur — 错误 élégante", "fix/a", "", "", vec![], &[]),
    );
    add(
        &mut lines,
        "subject-title-exactly-64",
        &mk(false, &"B".repeat(64), "fix/a", "", "", vec![], &[]),
    );

    // ---- branches
    for (name, branch) in [
        ("branch-dots-underscores".to_string(), "fix/a_b.c-d".to_string()),
        ("branch-nested-slashes".to_string(), "feat/community-12/a/b".to_string()),
        ("branch-len-90".to_string(), format!("feat/{}", "a".repeat(85))),
    ] {
        add(&mut lines, &name, &mk(false, "Branch ok", &branch, "", "", vec![], &[]));
    }
    for (name, branch) in [
        ("branch-no-prefix".to_string(), "main".to_string()),
        ("branch-wrong-prefix".to_string(), "feature/x".to_string()),
        ("branch-prefix-case".to_string(), "Fix/x".to_string()),
        ("branch-bare-prefix".to_string(), "feat".to_string()),
        ("branch-empty".to_string(), String::new()),
        ("branch-space".to_string(), "feat/x y".to_string()),
        ("branch-at".to_string(), "feat/x@y".to_string()),
        ("branch-unicode".to_string(), "feat/é".to_string()),
        ("branch-len-91".to_string(), format!("feat/{}", "a".repeat(86))),
        ("branch-colon".to_string(), "fix/a:b".to_string()),
    ] {
        let e = add(&mut lines, &name, &mk(false, "Branch", &branch, "", "", vec![], &[]));
        assert!(e.starts_with("REFUSE bad_branch_"), "{name}: {e}");
    }

    // ---- titles
    add(&mut lines, "title-empty", &mk(false, "", "feat/a", "", "", vec![], &[]));
    add(&mut lines, "title-spaces", &mk(false, "   ", "feat/a", "", "", vec![], &[]));

    // ---- paths
    for (name, path) in [
        ("path-ok-docs", "docs/GUIDE.md"),
        ("path-ok-nested", "src/plan/mod.rs"),
        ("path-ok-github-template", ".github/ISSUE_TEMPLATE/build_request.yml"),
        ("path-ok-dotfile", ".gitignore"),
        ("path-ok-dots", "a/b.c.d/e_f"),
    ] {
        let e = add(
            &mut lines,
            name,
            &mk(false, "Path", "fix/a", "", "", vec![ch(path, "create", "x\n", "")], &[]),
        );
        assert!(e.starts_with("OK "), "{name}: {e}");
    }
    for (name, path, want) in [
        ("path-empty", "", "REFUSE empty_path"),
        ("path-absolute", "/etc/passwd", "REFUSE repo_relative"),
        ("path-home", "~/x", "REFUSE repo_relative"),
        ("path-backslash", "a\\b", "REFUSE repo_relative"),
        ("path-traversal", "../etc/passwd", "REFUSE forbidden_path"),
        ("path-inner-traversal", "a/../b", "REFUSE forbidden_path"),
        ("path-git", ".git/config", "REFUSE forbidden_path"),
        ("path-inner-git", "a/.git/config", "REFUSE forbidden_path"),
        ("path-github-secrets", ".github/secrets/x", "REFUSE forbidden_path"),
        ("path-github-secrets-2", "secrets/.github/x", "REFUSE forbidden_path"),
        ("path-empty-segment", "a//b", "REFUSE empty_segment"),
        ("path-trailing-slash", "docs/", "REFUSE empty_segment"),
        ("path-inner-empty", "a/b//c", "REFUSE empty_segment"),
    ] {
        let e = add(
            &mut lines,
            name,
            &mk(false, "Path", "fix/a", "", "", vec![ch(path, "create", "x\n", "")], &[]),
        );
        assert_eq!(e, want, "{name}");
    }

    // ---- sizes
    let big_content = "x".repeat(400_001);
    let e = add(
        &mut lines,
        "content-too-large",
        &mk(
            false,
            "Big content",
            "fix/a",
            "",
            "",
            vec![ch("src/x.rs", "create", &big_content, "")],
            &[],
        ),
    );
    assert_eq!(e, "REFUSE content_too_large");
    add(
        &mut lines,
        "content-exactly-limit",
        &mk(
            false,
            "Limit content",
            "fix/a",
            "",
            "",
            vec![ch("src/x.rs", "create", &"x".repeat(400_000), "")],
            &[],
        ),
    );
    let big_patch = "x".repeat(400_001);
    let e = add(
        &mut lines,
        "patch-too-large",
        &mk(
            false,
            "Big patch",
            "fix/a",
            "",
            "",
            vec![ch("docs/x.md", "patch", "", &big_patch)],
            &[],
        ),
    );
    assert_eq!(e, "REFUSE patch_too_large");
    add(
        &mut lines,
        "path-checked-before-size",
        &mk(
            false,
            "Bad path big",
            "fix/a",
            "",
            "",
            vec![ch("../evil", "create", &big_content, "")],
            &[],
        ),
    );

    // ---- patches
    for (name, patch) in [
        ("patch-ok-b-prefix", good_patch),
        ("patch-ok-no-b-prefix", "--- a/x\n+++ docs/x.md\n@@ -1 +1 @@\n-a\n+b\n"),
        ("patch-ok-quoted-path", "--- \"a/x\"\n+++ \"b/docs/x.md\"\n@@ -1 +1 @@\n-a\n+b\n"),
        (
            "patch-ok-devnull-then-file",
            "--- /dev/null\n+++ /dev/null\n+++ b/docs/x.md\n@@ -1 +0,0 @@\n-a\n",
        ),
        ("patch-ok-multiple-targets", "+++ b/docs/a.md\n+++ b/docs/b.md\n"),
        ("patch-ok-crlf", crlf_patch),
        ("patch-ok-leading-space", "+++   b/docs/x.md   \n"),
    ] {
        let e = add(
            &mut lines,
            name,
            &mk(false, "Patch", "fix/a", "", "", vec![ch("docs/x.md", "patch", "", patch)], &[]),
        );
        assert!(e.starts_with("OK "), "{name}: {e}");
    }
    for (name, patch, want) in [
        ("patch-no-target", "no diff headers here", "REFUSE no_patch_target"),
        ("patch-devnull-only", "--- a/x\n+++ /dev/null\n", "REFUSE no_patch_target"),
        ("patch-empty-target", "+++   \n", "REFUSE no_patch_target"),
        ("patch-target-traversal", "--- a/ok\n+++ b/../evil\n", "REFUSE forbidden_path"),
        ("patch-target-absolute", "+++ /etc/passwd\n", "REFUSE repo_relative"),
        ("patch-target-git", "+++ b/.git/config\n", "REFUSE forbidden_path"),
        ("patch-target-empty-seg", "+++ b/a//b\n", "REFUSE empty_segment"),
        ("patch-target-github-secrets", "+++ b/.github/secrets/x\n", "REFUSE forbidden_path"),
    ] {
        let e = add(
            &mut lines,
            name,
            &mk(false, "Patch", "fix/a", "", "", vec![ch("docs/x.md", "patch", "", patch)], &[]),
        );
        assert_eq!(e, want, "{name}");
    }
    add(
        &mut lines,
        "patch-no-diff",
        &mk(
            false,
            "Patch action empty",
            "fix/a",
            "",
            "",
            vec![ch("docs/x.md", "patch", "", "")],
            &[],
        ),
    );
    add(
        &mut lines,
        "patch-action-from-alias-no-diff",
        &mk(false, "Diff alias empty", "fix/a", "", "", vec![ch("docs/x.md", "diff", "", "")], &[]),
    );
    add(
        &mut lines,
        "patch-content-validated-as-patch",
        &mk(false, "Content diff", "fix/a", "", "", vec![ch("docs/x.md", "", good_patch, "")], &[]),
    );

    // ---- version bump
    for bump in ["", "none", "patch", "minor", "major"] {
        add(
            &mut lines,
            &format!("bump-ok-{}", if bump.is_empty() { "empty" } else { bump }),
            &mk(false, "Bump", "fix/a", bump, "", vec![], &[]),
        );
    }
    for (name, bump) in [
        ("bump-bad-hotfix", "hotfix"),
        ("bump-bad-upper", "PATCH"),
        ("bump-bad-spaces", "major "),
        ("bump-bad-none-extra", "none-ish"),
    ] {
        let e = add(&mut lines, name, &mk(false, "Bump", "fix/a", bump, "", vec![], &[]));
        assert_eq!(e, "REFUSE bad_version_bump", "{name}");
    }

    // ---- commit message length
    add(
        &mut lines,
        "commit-too-long",
        &mk(false, "Commit", "fix/a", "", &"a".repeat(4001), vec![], &[]),
    );
    add(
        &mut lines,
        "commit-exactly-limit",
        &mk(false, "Commit", "fix/a", "", &"a".repeat(4000), vec![], &[]),
    );
    add(
        &mut lines,
        "commit-too-long-multibyte",
        &mk(false, "Commit", "fix/a", "", &"é".repeat(4001), vec![], &[]),
    );

    // ---- test commands
    for (name, cmd) in [
        ("testcmd-ok-test", "cargo test --locked"),
        ("testcmd-ok-clippy", "cargo clippy --all-targets -- -D warnings"),
        ("testcmd-ok-fmt", "cargo fmt --all -- --check"),
        ("testcmd-ok-doc", "cargo doc --no-deps"),
        ("testcmd-ok-build", "cargo build --release"),
        ("testcmd-ok-check", "cargo check --all-targets"),
        ("testcmd-ok-weird-chars", "cargo test --features a=b,c/d:e+f_g"),
    ] {
        let e = add(&mut lines, name, &mk(false, "Tests", "fix/a", "", "", vec![], &[cmd]));
        assert!(e.starts_with("OK "), "{name}: {e}");
    }
    for (name, cmd) in [
        ("testcmd-bad-rm", "rm -rf /"),
        ("testcmd-bad-semicolon", "cargo test; rm -rf /"),
        ("testcmd-bad-empty", ""),
        ("testcmd-bad-spaces", "   "),
        ("testcmd-bad-only-cargo", "cargo"),
        ("testcmd-bad-subcommand", "cargo run"),
        ("testcmd-bad-pipe", "cargo test | tee out"),
        ("testcmd-bad-var", "cargo test $X"),
        ("testcmd-bad-quote", "cargo test 'x'"),
        ("testcmd-bad-npm", "npm test"),
        ("testcmd-bad-cargo-case", "Cargo test"),
    ] {
        let e = add(&mut lines, name, &mk(false, "Tests", "fix/a", "", "", vec![], &[cmd]));
        assert_eq!(e, "REFUSE bad_test_command", "{name}");
    }
    add(
        &mut lines,
        "testcmd-second-bad",
        &mk(false, "Tests", "fix/a", "", "", vec![], &["cargo test", "rm -rf /"]),
    );

    // ---- apply eligibility
    add(
        &mut lines,
        "apply-notes-only-refused",
        &mk(
            true,
            "Needs human",
            "fix/a",
            "",
            "",
            vec![ch("docs/x.md", "note", "instructions", "")],
            &[],
        ),
    );
    add(
        &mut lines,
        "apply-zero-changes-refused",
        &mk(true, "Nothing", "fix/a", "", "", vec![], &[]),
    );
    add(
        &mut lines,
        "apply-patch-action-content-only-refused",
        &mk(true, "No diff", "fix/a", "", "", vec![ch("docs/x.md", "patch", "text", "")], &[]),
    );

    // ---- precedence: validation order matches Plan::validate
    add(
        &mut lines,
        "order-title-before-branch",
        &mk(false, "", "main", "bad", "", vec![ch("../x", "create", "x", "")], &["rm -rf /"]),
    );
    add(
        &mut lines,
        "order-branch-before-path",
        &mk(false, "T", "main", "bad", "", vec![ch("../x", "create", "x", "")], &["rm -rf /"]),
    );
    add(
        &mut lines,
        "order-path-before-bump",
        &mk(false, "T", "fix/a", "bad", "", vec![ch("../x", "create", "x", "")], &["rm -rf /"]),
    );
    let long_commit = "a".repeat(4001);
    add(&mut lines, "order-bump-before-commit", &mk(false, "T", "fix/a", "bad", "", vec![], &[]));
    add(
        &mut lines,
        "order-bump-before-commit-long",
        &mk(false, "T", "fix/a", "bad", &long_commit, vec![], &["rm -rf /"]),
    );
    add(
        &mut lines,
        "order-commit-before-testcmd",
        &mk(false, "T", "fix/a", "", &long_commit, vec![], &["rm -rf /"]),
    );
    add(
        &mut lines,
        "order-testcmd-before-no-writable",
        &mk(true, "T", "fix/a", "", "", vec![], &["rm -rf /"]),
    );

    // ---- malformed wire bodies (raw)
    let sample = mk(
        false,
        "Add a docs note",
        "docs/community-7-docs",
        "none",
        "",
        vec![ch("docs/x.md", "", "hi\n", "")],
        &[],
    );
    let good = encode(&sample);
    add_raw(&mut lines, "raw-empty", "", "REFUSE bad_header");
    add_raw(&mut lines, "raw-no-final-lf", good.trim_end(), "REFUSE bad_header");
    add_raw(&mut lines, "raw-wrong-version", &good.replace("CB1", "CB2"), "REFUSE bad_header");
    add_raw(&mut lines, "raw-crlf", &good.replace('\n', "\r\n"), "REFUSE bad_header");
    add_raw(
        &mut lines,
        "raw-crlf-lines",
        &good.replace("CB1 PLAN\n", "CB1 PLAN\r\n"),
        "REFUSE bad_header",
    );
    add_raw(&mut lines, "raw-bad-apply", &good.replace("APPLY 0", "APPLY 2"), "REFUSE bad_apply");
    add_raw(
        &mut lines,
        "raw-bad-apply-empty",
        &good.replace("APPLY 0", "APPLY "),
        "REFUSE bad_apply",
    );
    add_raw(&mut lines, "raw-bad-title", &good.replace("TITLE ", "TITL "), "REFUSE bad_title");
    add_raw(&mut lines, "raw-bad-branch", &good.replace("BRANCH ", "BRANC "), "REFUSE bad_branch");
    add_raw(&mut lines, "raw-bad-bump", &good.replace("BUMP ", "BMP "), "REFUSE bad_bump");
    add_raw(&mut lines, "raw-bad-commit", &good.replace("COMMIT ", "COMMT "), "REFUSE bad_commit");
    add_raw(
        &mut lines,
        "raw-bad-changes",
        &good.replace("CHANGES 1", "CHANGES x"),
        "REFUSE bad_changes",
    );
    add_raw(
        &mut lines,
        "raw-bad-changes-count",
        &good.replace("CHANGES 1", "CHANGES 513"),
        "REFUSE bad_changes",
    );
    add_raw(&mut lines, "raw-bad-path", &good.replace("PATH ", "PTH "), "REFUSE bad_path");
    add_raw(&mut lines, "raw-bad-action", &good.replace("ACTION ", "ACTN "), "REFUSE bad_action");
    add_raw(
        &mut lines,
        "raw-bad-content",
        &good.replace("CONTENT ", "CONTNT "),
        "REFUSE bad_content",
    );
    add_raw(&mut lines, "raw-bad-patch", &good.replace("PATCH ", "PTCH "), "REFUSE bad_patch");
    add_raw(&mut lines, "raw-bad-tests", &good.replace("TESTS 0", "TESTS x"), "REFUSE bad_tests");
    add_raw(
        &mut lines,
        "raw-bad-tests-count",
        &good.replace("TESTS 0", "TESTS 257"),
        "REFUSE bad_tests",
    );
    add_raw(
        &mut lines,
        "raw-bad-test",
        &good.replace("TESTS 0\n", "TESTS 1\nX \n"),
        "REFUSE bad_test",
    );
    add_raw(
        &mut lines,
        "raw-odd-hex",
        &good.replace(&format!("TITLE {}", hex("Add a docs note")), "TITLE 6"),
        "REFUSE bad_hex",
    );
    add_raw(
        &mut lines,
        "raw-upper-hex",
        &good.replace(
            &format!("PATH {}", hex("docs/x.md")),
            &format!("PATH {}", hex("docs/x.md").to_uppercase()),
        ),
        "REFUSE bad_hex",
    );
    add_raw(
        &mut lines,
        "raw-non-hex",
        &good.replace(&format!("TITLE {}", hex("Add a docs note")), "TITLE zz6174"),
        "REFUSE bad_hex",
    );
    add_raw(
        &mut lines,
        "raw-bad-utf8",
        &format!(
            "CB1 PLAN\nAPPLY 0\nTITLE ff\nBRANCH {}\nBUMP \nCOMMIT \nCHANGES 0\nTESTS 0\n",
            hex("docs/x")
        ),
        "REFUSE bad_utf8",
    );
    add_raw(&mut lines, "raw-trailing-line", &format!("{good}00\n"), "REFUSE trailing_data");
    add_raw(&mut lines, "raw-short-body", "CB1 PLAN\nAPPLY 0\n", "REFUSE short_body");
    add_raw(
        &mut lines,
        "raw-short-changes",
        "CB1 PLAN\nAPPLY 0\nTITLE 61\nBRANCH 61\nBUMP \nCOMMIT \nCHANGES 1\n",
        "REFUSE short_body",
    );
    add_raw(
        &mut lines,
        "raw-short-tests",
        "CB1 PLAN\nAPPLY 0\nTITLE 61\nBRANCH 61\nBUMP \nCOMMIT \nCHANGES 0\n",
        "REFUSE short_body",
    );

    assert!(lines.len() >= 100, "only {} vectors", lines.len());
    std::fs::write(&out, lines.join("\n") + "\n").unwrap();
    println!("wrote {} vectors to {}", lines.len(), out);
}
