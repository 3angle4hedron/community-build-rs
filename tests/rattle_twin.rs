//! Conformance: every vector in vectors/community-build-v1.jsonl must produce the recorded
//! response through the wire codec, both in-process (the Rust twin) and through the real Rattle
//! binary when `COMMUNITY_BUILD_RATTLE_CORE_BIN` names it (`rattle/check.sh` sets it). A vector
//! both sides pass is the only thing "agree" means.

use community_build::plan::Plan;
use community_build::rattle_wire::{encode, handle, hex, ChangeReq, Request, MAX_INPUT};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Write;
use std::process::{Command, Stdio};

fn vectors() -> Vec<Value> {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/vectors/community-build-v1.jsonl"
    ))
    .unwrap();
    text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn request(v: &Value) -> String {
    if let Some(raw) = v.get("raw") {
        return raw.as_str().unwrap().to_string();
    }
    let req = Request {
        apply: v["apply"].as_bool().unwrap(),
        title: v["title"].as_str().unwrap().to_string(),
        branch: v["branch"].as_str().unwrap().to_string(),
        bump: v["bump"].as_str().unwrap().to_string(),
        commit: v["commit"].as_str().unwrap().to_string(),
        changes: v["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| ChangeReq {
                path: c["path"].as_str().unwrap().to_string(),
                action: c["action"].as_str().unwrap().to_string(),
                content: c["content"].as_str().unwrap().to_string(),
                patch: c["patch"].as_str().unwrap().to_string(),
            })
            .collect(),
        tests: v["tests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap().to_string())
            .collect(),
    };
    encode(&req)
}

fn core_path() -> Option<String> {
    match std::env::var("COMMUNITY_BUILD_RATTLE_CORE_BIN") {
        Ok(path) => {
            assert!(
                std::path::Path::new(&path).is_file(),
                "COMMUNITY_BUILD_RATTLE_CORE_BIN {path} is not a file"
            );
            Some(path)
        }
        Err(_) => None,
    }
}

fn run_binary_bytes(binary: &str, req: &[u8]) -> String {
    let mut child =
        Command::new(binary).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(req).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "core exited {}", out.status);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.ends_with('\n'), "response must end in LF: {text:?}");
    text.trim_end_matches('\n').to_string()
}

fn run_binary(binary: &str, req: &str) -> String {
    run_binary_bytes(binary, req.as_bytes())
}

#[test]
fn vectors_pass_in_process() {
    let all = vectors();
    assert!(all.len() >= 100, "vector file shrank to {}", all.len());
    for v in &all {
        assert_eq!(handle(&request(v)), v["expect"].as_str().unwrap(), "{}", v["name"]);
    }
}

#[test]
fn vectors_pass_through_the_binary() {
    let Some(binary) = core_path() else {
        return;
    };
    for v in &vectors() {
        assert_eq!(
            run_binary(&binary, &request(v)),
            v["expect"].as_str().unwrap(),
            "{}",
            v["name"]
        );
    }
}

/// A vector set that never expects a refusal would pass a core that accepts everything.
#[test]
fn vectors_cover_every_outcome_and_refusal_code() {
    let all = vectors();
    let seen: BTreeSet<String> = all
        .iter()
        .map(|v| {
            let e = v["expect"].as_str().unwrap();
            if let Some(mode) = e.strip_prefix("OK ") {
                format!("OK {}", mode.split(' ').next().unwrap())
            } else {
                e.to_string()
            }
        })
        .collect();
    for want in [
        "OK apply",
        "OK dry-run",
        "REFUSE empty_title",
        "REFUSE bad_branch_prefix",
        "REFUSE bad_branch_chars",
        "REFUSE empty_path",
        "REFUSE repo_relative",
        "REFUSE forbidden_path",
        "REFUSE empty_segment",
        "REFUSE content_too_large",
        "REFUSE patch_too_large",
        "REFUSE no_patch_target",
        "REFUSE patch_no_diff",
        "REFUSE bad_version_bump",
        "REFUSE commit_too_long",
        "REFUSE bad_test_command",
        "REFUSE no_writable",
        "REFUSE bad_header",
        "REFUSE bad_apply",
        "REFUSE bad_title",
        "REFUSE bad_branch",
        "REFUSE bad_bump",
        "REFUSE bad_commit",
        "REFUSE bad_changes",
        "REFUSE bad_path",
        "REFUSE bad_action",
        "REFUSE bad_content",
        "REFUSE bad_patch",
        "REFUSE bad_tests",
        "REFUSE bad_test",
        "REFUSE bad_hex",
        "REFUSE bad_utf8",
        "REFUSE short_body",
        "REFUSE trailing_data",
    ] {
        assert!(seen.contains(want), "no vector expects {want}");
    }
    // OK vectors must cover more than one writable/note mix and both apply and dry-run.
    let counts: BTreeSet<String> = all
        .iter()
        .filter_map(|v| {
            let e = v["expect"].as_str().unwrap();
            e.strip_prefix("OK ").map(|rest| {
                let parts: Vec<&str> = rest.split(' ').collect();
                format!("{} {} {}", parts[0], parts[1], parts[2])
            })
        })
        .collect();
    assert!(counts.len() >= 6, "only {} distinct mode/count shapes: {counts:?}", counts.len());
    assert!(counts.contains("apply 1 1"), "no mixed apply vector: {counts:?}");
    assert!(counts.contains("dry-run 0 1"), "no note-only dry-run vector: {counts:?}");
}

/// A well-formed request must never answer like a malformed one, and vice versa.
#[test]
fn malformed_requests_fail_loud_and_never_ok() {
    let binary = core_path();
    let good = encode(&Request {
        apply: false,
        title: "Add a docs note".into(),
        branch: "docs/community-7-docs".into(),
        bump: "none".into(),
        commit: String::new(),
        changes: vec![ChangeReq {
            path: "docs/x.md".into(),
            action: "create".into(),
            content: "hi\n".into(),
            patch: String::new(),
        }],
        tests: vec![],
    });
    assert!(handle(&good).starts_with("OK "));
    let cases: &[(&str, String, &str)] = &[
        ("empty", String::new(), "REFUSE bad_header"),
        ("no-final-lf", good.trim_end().to_string(), "REFUSE bad_header"),
        ("wrong-version", good.replace("CB1", "CB2"), "REFUSE bad_header"),
        ("crlf", good.replace('\n', "\r\n"), "REFUSE bad_header"),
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
        ("non-hex", good.replace(&hex("Add a docs note"), "zz6174"), "REFUSE bad_hex"),
        (
            "bad-utf8",
            format!(
                "CB1 PLAN\nAPPLY 0\nTITLE ff\nBRANCH {}\nBUMP \nCOMMIT \nCHANGES 0\nTESTS 0\n",
                hex("docs/x")
            ),
            "REFUSE bad_utf8",
        ),
        ("short-body", "CB1 PLAN\n".to_string(), "REFUSE short_body"),
        ("trailing", format!("{good}00\n"), "REFUSE trailing_data"),
    ];
    for (name, req, want) in cases {
        let got = handle(req);
        assert_eq!(&got, want, "{name}");
        assert!(!got.starts_with("OK"), "{name} must never answer OK");
        if let Some(binary) = &binary {
            let got = run_binary(binary, req);
            assert_eq!(&got, want, "{name} via binary");
            assert!(!got.starts_with("OK"), "{name} must never answer OK via binary");
        }
    }
}

#[test]
fn oversized_input_is_refused_by_the_binary() {
    let Some(binary) = core_path() else {
        return;
    };
    let big = "0".repeat(MAX_INPUT + 16);
    assert_eq!(run_binary(&binary, &big), "ERR too_large");
}

#[test]
fn oversized_input_is_too_large_even_when_the_cut_splits_a_utf8_sequence() {
    let Some(binary) = core_path() else {
        return;
    };
    let mut data = b"CB1 PLAN\n".to_vec();
    data.resize(MAX_INPUT - 1, b'a');
    data.extend_from_slice("€".as_bytes());
    assert!(data.len() > MAX_INPUT);
    assert_eq!(run_binary_bytes(&binary, &data), "ERR too_large");
}

#[test]
fn encode_parse_round_trip() {
    let req = Request {
        apply: true,
        title: "t".into(),
        branch: "fix/x".into(),
        bump: "patch".into(),
        commit: "fix: x".into(),
        changes: vec![ChangeReq {
            path: "src/lib.rs".into(),
            action: "update".into(),
            content: "c".into(),
            patch: "p".into(),
        }],
        tests: vec!["cargo test --locked".into()],
    };
    let text = encode(&req);
    let parsed = community_build::rattle_wire::parse(&text).unwrap();
    assert_eq!(parsed, req);
}

/// The twin reproduces the real plan functions it mirrors: a parsed plan goes through the wire
/// codec and must yield the same subject, counts and verdict as `Plan` itself.
#[test]
fn twin_agrees_with_the_real_plan_functions() {
    let v = serde_json::json!({
        "title": "Fix demo function",
        "summary": "Make demo return 2",
        "version_bump": "patch",
        "branch_name": "fix/community-7-demo",
        "commit": "fix: make demo return 2",
        "files": [{
            "file": "src/lib.rs",
            "new_content": "pub fn demo() -> u32 {\n    2\n}\n"
        }, {
            "path": "docs/note.md",
            "action": "note",
            "instructions": "decide"
        }],
        "test_commands": ["cargo test --locked"]
    });
    let plan = Plan::from_value(&v, "o/r", &[7], "m").unwrap();
    let req = community_build::rattle_wire::request_from_plan(&plan, true);
    let line = handle(&encode(&req));
    assert_eq!(
        line,
        format!(
            "OK apply {} {} {} {}",
            plan.writable_changes().len(),
            plan.notes().len(),
            hex(&plan.subject("fix")),
            hex(&plan.branch)
        )
    );
    // Same plan with notes only: applying is refused, dry-run counts one note.
    let v = serde_json::json!({
        "title": "Needs human",
        "branch": "fix/x",
        "changes": [{"path": "docs/x.md", "action": "note", "instructions": "decide"}]
    });
    let plan = Plan::from_value(&v, "o/r", &[], "m").unwrap();
    let req = community_build::rattle_wire::request_from_plan(&plan, true);
    assert_eq!(handle(&encode(&req)), "REFUSE no_writable");
    let req = community_build::rattle_wire::request_from_plan(&plan, false);
    assert_eq!(
        handle(&encode(&req)),
        format!("OK dry-run 0 1 {} {}", hex(&plan.subject("fix")), hex(&plan.branch))
    );
}

/// Differential check of the Rattle build against the twin on pseudo-random requests. Only runs
/// when `COMMUNITY_BUILD_RATTLE_CORE_BIN` names that build; fixed vectors cannot cover the cross
/// product of titles, branches, paths, actions, patches, commit shapes and unicode.
#[test]
fn other_build_agrees_with_the_twin_on_random_requests() {
    let Some(binary) = core_path() else {
        return;
    };
    const TITLES: &[&str] = &[
        "",
        "Add a build request template",
        "Fix demo function",
        "  spaced title  ",
        "Line\nbreak\rtitle",
        "Corrige l'erreur — 错误 élégante",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "Café au lait 4000",
        "Needs human",
    ];
    const BRANCHES: &[&str] = &[
        "feat/community-12-add",
        "fix/x",
        "docs/community-3-guide",
        "chore/a_b.c-d",
        "refactor/a/b",
        "test/a",
        "perf/a",
        "ci/a",
        "build/a",
        "main",
        "feature/x",
        "Fix/x",
        "feat/",
        "feat/x y",
        "feat/é",
        "",
    ];
    const BUMPS: &[&str] = &["", "none", "patch", "minor", "major", "hotfix", "PATCH"];
    const COMMITS: &[&str] = &[
        "",
        "fix: tighten the gate",
        "feat(api): add route",
        "docs!: breaking docs",
        "revert: drop change",
        "  chore: trim me  ",
        "fix:   ",
        "nope: bad kind",
        "Update stuff",
        "docs: first line\nsecond line\n\nbody",
        "fix: line one\r\nline two",
        "échec: unicode summary",
    ];
    const PATHS: &[&str] = &[
        "docs/x.md",
        "src/lib.rs",
        "a/b/c.rs",
        ".github/ISSUE_TEMPLATE/build_request.yml",
        ".gitignore",
        "",
        "/etc/passwd",
        "~/x",
        "a\\b",
        "../etc/passwd",
        "a/../b",
        ".git/config",
        "a/.git/config",
        ".github/secrets/x",
        "secrets/.github/x",
        "a//b",
        "docs/",
        "path with space",
    ];
    const ACTIONS: &[&str] = &[
        "", "create", "update", "modify", "note", "patch", "diff", "new", "add", "weird", "UPDATE",
    ];
    const CONTENTS: &[&str] = &["", "x", "body\n", "   ", "pub fn demo() {}\n"];
    const PATCHES: &[&str] = &[
        "",
        "--- a/docs/x.md\n+++ b/docs/x.md\n@@ -1 +1 @@\n-old\n+new\n",
        "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-x\n+y\n",
        "--- a/x\n+++ b/../evil\n",
        "--- a/x\n+++ /dev/null\n",
        "+++ b/docs/a.md\n+++ b/docs/b.md\n",
        "no headers here",
        "+++ b/docs/x.md\r\n@@ -1 +1 @@\r\n-a\r\n+b\r\n",
        "   \n",
    ];
    const TESTS: &[&str] = &[
        "cargo test --locked",
        "cargo clippy --all-targets -- -D warnings",
        "cargo fmt --all -- --check",
        "rm -rf /",
        "cargo test; rm -rf /",
        "cargo",
        "",
    ];
    let mut state: u64 = 0x9E3779B97F4A7C15;
    let mut next = move || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    let mut covered: BTreeSet<String> = BTreeSet::new();
    for i in 0..1200 {
        let n = next() % 4;
        let mut changes = Vec::new();
        for _ in 0..n {
            changes.push(ChangeReq {
                path: PATHS[next() % PATHS.len()].to_string(),
                action: ACTIONS[next() % ACTIONS.len()].to_string(),
                content: CONTENTS[next() % CONTENTS.len()].to_string(),
                patch: PATCHES[next() % PATCHES.len()].to_string(),
            });
        }
        let m = next() % 3;
        let tests: Vec<String> = (0..m).map(|_| TESTS[next() % TESTS.len()].to_string()).collect();
        let req = Request {
            apply: next() % 2 == 0,
            title: TITLES[next() % TITLES.len()].to_string(),
            branch: BRANCHES[next() % BRANCHES.len()].to_string(),
            bump: BUMPS[next() % BUMPS.len()].to_string(),
            commit: COMMITS[next() % COMMITS.len()].to_string(),
            changes,
            tests,
        };
        let wire = encode(&req);
        let twin = handle(&wire);
        let head = twin.split(' ').take(3).collect::<Vec<_>>().join(" ");
        covered.insert(head);
        let got = run_binary(&binary, &wire);
        assert_eq!(got, twin, "case {i}: {req:?}");
    }
    assert!(covered.len() >= 12, "sweep only hit {} outcome shapes: {covered:?}", covered.len());
    assert!(covered.iter().any(|c| c.starts_with("OK apply")), "sweep hit no apply: {covered:?}");
    assert!(
        covered.iter().any(|c| c.starts_with("OK dry-run")),
        "sweep hit no dry-run: {covered:?}"
    );
    assert!(covered.iter().any(|c| c == "REFUSE no_writable"), "sweep hit no no_writable");
}
