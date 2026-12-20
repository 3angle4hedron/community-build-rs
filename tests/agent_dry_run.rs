//! Integration test for `community-build agent` dry-run + kill switch against a fake `gh` and a
//! mock master brain (no network, no writes to GitHub or git).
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
            let mut buf = [0u8; 131072];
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
  *"repos/o/r/forks"*)
    printf '%s' '[{"full_name":"c/r","owner":{"login":"c"}}]'
    ;;
  *"pr list"*)
    printf '%s' '[{"number":1,"url":"u/1","state":"MERGED","headRefName":"old","headRefOid":"m1","headRepositoryOwner":{"login":"c"}},{"number":2,"url":"u/2","state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","headRefName":"wip","headRefOid":"o1","headRepositoryOwner":{"login":"c"},"statusCheckRollup":[{"name":"rust","status":"COMPLETED","conclusion":"FAILURE"}]}]'
    ;;
  *"repos/c/r/branches"*)
    printf '%s' '[{"name":"main","commit":{"sha":"same"}},{"name":"old","commit":{"sha":"m1"}},{"name":"wip","commit":{"sha":"o1"}},{"name":"idea","commit":{"sha":"n1"}}]'
    ;;
  *"compare/main...c:main"*)
    printf '%s' '{"ahead_by":0,"behind_by":3}'
    ;;
  *"compare/main...c:wip"*|*"compare/main...c:idea"*)
    printf '%s' '{"ahead_by":2,"behind_by":0}'
    ;;
  *)
    printf 'unexpected gh call\n' >&2
    exit 9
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

fn issue_json() -> String {
    serde_json::json!([{
        "number": 12,
        "title": "Add a smoke test note",
        "body": "Add a docs note proving the agent loop works.",
        "labels": [{"name": "bug"}, {"name": "errfix"}, {"name": "auto-fix"}],
        "author": {"login": "community"},
        "url": "https://github.com/o/r/issues/12",
        "createdAt": "2026-12-18T00:00:00Z"
    }])
    .to_string()
}

#[test]
fn agent_dry_run_plans_eligible_issue_without_writes() {
    let dir = tempfile::tempdir().unwrap();
    let (bin, log) = fake_gh(dir.path());
    let plan = serde_json::json!({
        "title": "Add a smoke test note",
        "summary": "Docs-only note.",
        "version_bump": "patch",
        "changes": [{
            "path": "docs/AGENT-SMOKE.md",
            "action": "create",
            "content": "# Agent smoke test\n",
            "instructions": "add note"
        }]
    });
    let url = mock_brain(&plan);
    let out = Command::new(BIN)
        .args(["agent", "--repo", "o/r", "--json"])
        .env("COMMUNITY_BUILD_HOME", dir.path().join("home"))
        .env("COMMUNITY_BUILD_BRAIN_URL", url)
        .env("COMMUNITY_BUILD_BRAIN_KEY", "test-key")
        .env("COMMUNITY_BUILD_MODEL", "lobotomy-agent")
        .env("FAKE_GH_LOG", &log)
        .env("FAKE_GH_ISSUES", issue_json())
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()))
        .env_remove("COMMUNITY_BUILD_KILL")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["apply"], false);
    assert_eq!(v["status"], "ok");
    assert_eq!(v["killed"], false);
    assert_eq!(v["results"][0]["status"], "planned");
    assert_eq!(v["results"][0]["dry_run"], true);
    assert_eq!(v["results"][0]["branch"], "feat/community-12-add-a-smoke-test-note");
    assert_eq!(v["results"][0]["changes"][0], "docs/AGENT-SMOKE.md");
    let forks = v["forks"].as_array().unwrap();
    let seen: Vec<(&str, &str)> = forks
        .iter()
        .map(|f| (f["branch"].as_str().unwrap(), f["status"].as_str().unwrap()))
        .collect();
    assert_eq!(seen, [("wip", "failing"), ("idea", "no-pr")], "{forks:?}");
    let gh_log = fs::read_to_string(&log).unwrap();
    assert!(!gh_log.contains("pr merge") && !gh_log.contains("comment"));
    assert!(gh_log.contains(
        "issue list -R o/r --state open --limit 50 --label bug --label errfix --label auto-fix"
    ));
    assert!(!gh_log.contains("issue create"));
    assert!(!gh_log.contains("pr create"));
}

#[test]
fn agent_kill_switch_env_stops_before_any_call() {
    let dir = tempfile::tempdir().unwrap();
    let (bin, log) = fake_gh(dir.path());
    let out = Command::new(BIN)
        .args(["agent", "--repo", "o/r", "--apply", "--json"])
        .env("COMMUNITY_BUILD_HOME", dir.path().join("home"))
        .env("COMMUNITY_BUILD_KILL", "1")
        .env("FAKE_GH_LOG", &log)
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["killed"], true);
    assert_eq!(v["status"], "killed");
    assert_eq!(v["apply"], true);
    assert_eq!(fs::read_to_string(&log).unwrap().trim(), "");
}

#[test]
fn agent_kill_file_stops_before_any_call() {
    let dir = tempfile::tempdir().unwrap();
    let (bin, log) = fake_gh(dir.path());
    let home = dir.path().join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("KILL"), "stop").unwrap();
    let out = Command::new(BIN)
        .args(["agent", "--repo", "o/r", "--json"])
        .env("COMMUNITY_BUILD_HOME", &home)
        .env("FAKE_GH_LOG", &log)
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()))
        .env_remove("COMMUNITY_BUILD_KILL")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["killed"], true);
    assert!(v["kill_reason"].as_str().unwrap().contains("KILL"));
    assert_eq!(fs::read_to_string(&log).unwrap().trim(), "");
}
