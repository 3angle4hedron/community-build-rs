//! End-to-end apply test: mock master brain returns a real unified diff, the agent applies it
//! on a branch, runs the Rust gates (the added test must pass), commits, pushes and opens a PR
//! with the expected body — all against a temp git repo and a fake `gh`.
//! Unix-only: the fake `gh` is a chmod +x /bin/sh script; the crate itself checks on Windows.

#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

const BIN: &str = env!("CARGO_BIN_EXE_community-build");

fn mock_brain(plan_json: &Value) -> String {
    let content = format!("```json\n{plan_json}\n```");
    let body = serde_json::json!({"choices": [{"message": {"content": content}}]}).to_string();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut buf = [0u8; 262144];
            let _ = s.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}/v1")
}

fn fake_gh(dir: &Path) -> (PathBuf, PathBuf) {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let log = dir.join("gh.log");
    fs::write(&log, "").unwrap();
    let path = bin.join("gh");
    fs::write(
        &path,
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_GH_LOG"
case "$*" in
  *"issue list"*)
    printf '%s' "$FAKE_GH_ISSUES"
    ;;
  *"label list"*)
    printf '[{"name":"bug"},{"name":"errfix"},{"name":"auto-fix"},{"name":"needs-human"}]'
    ;;
  *"label create"*)
    printf 'created\n'
    ;;
  *"pr list"*)
    printf '[]'
    ;;
  *"pr create"*)
    printf 'https://github.com/o/r/pull/55\n'
    ;;
  *"pr view"*)
    if grep -q "pr merge" "$FAKE_GH_LOG"; then
      printf '{"state":"MERGED","url":"https://github.com/o/r/pull/55","number":55}'
    else
      printf '{"state":"OPEN","url":"https://github.com/o/r/pull/55","number":55,"statusCheckRollup":[{"status":"COMPLETED","conclusion":"SUCCESS"}]}'
    fi
    ;;
  *"release view"*)
    printf '{"isDraft":false,"url":"https://github.com/o/r/releases/tag/v0.1.1","tagName":"v0.1.1"}'
    ;;
  *)
    printf 'ok\n'
    ;;
esac
exit 0
"#,
    )
    .unwrap();
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).unwrap();
    (bin, log)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn agent_applies_mock_diff_branch_tests_pr_body_and_releases() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let bare = root.join("remote.git");
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    Command::new("git").args(["init", "--bare", "-b", "main"]).arg(&bare).output().unwrap();
    git(root, &["init", "-b", "main", work.to_str().unwrap()]);
    git(&work, &["config", "user.name", "Test"]);
    git(&work, &["config", "user.email", "test@example.com"]);

    fs::write(
        work.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::create_dir_all(work.join("src")).unwrap();
    fs::write(work.join("src/lib.rs"), "pub fn demo() -> u32 {\n    1\n}\n").unwrap();
    fs::write(work.join("CHANGELOG.md"), "# Changelog\n\n## 0.1.0\n\n- initial\n").unwrap();
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(lock.status.success(), "{}", String::from_utf8_lossy(&lock.stderr));
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-s", "-m", "chore: initial"]);
    git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&work, &["push", "-u", "origin", "main"]);

    let patch = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,8 @@\n pub fn demo() -> u32 {\n-    1\n+    2\n }\n+\n+#[test]\n+fn demo_is_two() {\n+    assert_eq!(demo(), 2);\n+}\n";
    let plan = serde_json::json!({
        "title": "Return 2 from demo",
        "summary": "demo() must return 2; add a unit test proving it.",
        "version_bump": "patch",
        "branch": "fix/community-12-demo-two",
        "commit_message": "fix: return 2 from demo",
        "test_commands": [],
        "tests": ["demo_is_two"],
        "changes": [{"path": "src/lib.rs", "action": "patch", "patch": patch}]
    });
    let url = mock_brain(&plan);
    let (bin, log) = fake_gh(root);
    let issue = serde_json::json!([{
        "number": 12,
        "title": "demo() returns 1 instead of 2",
        "body": "src/lib.rs: demo() should return 2. Please add a test.",
        "labels": [{"name": "bug"}, {"name": "errfix"}, {"name": "auto-fix"}],
        "author": {"login": "community"},
        "url": "https://github.com/o/r/issues/12",
        "createdAt": "2026-12-18T00:00:00Z"
    }])
    .to_string();

    let out = Command::new(BIN)
        .args(["agent", "--repo", "o/r", "--workdir", work.to_str().unwrap(), "--apply", "--json"])
        .env("COMMUNITY_BUILD_HOME", root.join("home"))
        .env("COMMUNITY_BUILD_BRAIN_URL", url)
        .env("COMMUNITY_BUILD_BRAIN_KEY", "test-key")
        .env("COMMUNITY_BUILD_MODEL", "lobotomy-agent")
        .env("FAKE_GH_LOG", &log)
        .env("FAKE_GH_ISSUES", &issue)
        .env("CARGO_NET_OFFLINE", "true")
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()))
        .env_remove("COMMUNITY_BUILD_KILL")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "agent failed: {}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let r = &v["results"][0];
    assert_eq!(r["status"], "released", "{v}");
    assert_eq!(r["applied_by"], "plan");
    assert_eq!(r["applied_paths"][0], "src/lib.rs");
    assert_eq!(r["gates_ok"], true);
    assert_eq!(r["pr_number"], 55);
    assert_eq!(r["release_tag"], "v0.1.1");
    // The plan's patch produced a passing unit test in the gate output.
    assert!(r["plan"].as_str().unwrap().starts_with("p-"));
    let gates = r["gates"].to_string();
    assert!(gates.contains("demo_is_two"), "test gate output: {gates}");
    assert!(gates.contains("\"name\":\"test\""), "gates: {gates}");

    // Branch was pushed with the patched lib.rs (and the new test).
    let branch_src = git(&bare, &["show", "fix/community-12-demo-two:src/lib.rs"]);
    assert!(branch_src.contains("assert_eq!(demo(), 2)"), "{branch_src}");
    let branch = git(&bare, &["rev-parse", "--verify", "refs/heads/fix/community-12-demo-two"]);
    assert!(!branch.is_empty());

    // Main was bumped and tagged after the merge.
    let main_cargo = git(&bare, &["show", "main:Cargo.toml"]);
    assert!(main_cargo.contains("version = \"0.1.1\""), "{main_cargo}");
    let tag = git(&bare, &["tag", "-l", "v0.1.1"]);
    assert_eq!(tag, "v0.1.1");

    // PR body closed the issue and referenced the plan, and gh logged the merge.
    let log_text = fs::read_to_string(&log).unwrap();
    assert!(log_text.contains("pr create"), "{log_text}");
    assert!(log_text.contains("Closes #12"), "{log_text}");
    assert!(log_text.contains("Plan:"), "{log_text}");
    assert!(log_text.contains("pr merge 55"), "{log_text}");
    assert!(log_text.contains("issue comment 12"), "{log_text}");
    assert!(!log_text.contains("needs-human"), "{log_text}");
}
