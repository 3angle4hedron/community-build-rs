//! End-to-end test of the plan step against a mock master-brain HTTP server.

use community_build::brain::BrainConfig;
use community_build::signal::Signal;
use community_build::{plan::Plan, plan_change};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

fn mock_server(status: &'static str, body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut buf = [0u8; 131072];
            let _ = s.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}")
}

fn signal() -> Signal {
    Signal {
        source: "github".into(),
        repo: "Lobotomy-Labs/Lobotomy Labs-Agent-Rs".into(),
        number: Some(12),
        title: "Add a build request issue form".into(),
        body: "Community members want to request builds.".into(),
        labels: vec!["enhancement".into()],
        author: "community".into(),
        url: "https://github.com/Lobotomy-Labs/Lobotomy Labs-Agent-Rs/issues/12".into(),
        created_at: "2026-12-18T00:00:00Z".into(),
    }
}

#[test]
fn plan_roundtrip_through_mock_master_brain() {
    let plan_json = serde_json::json!({
        "title": "Add build request issue form",
        "summary": "Docs-only: add a build request template that asks for target and commit.",
        "version_bump": "patch",
        "changes": [{
            "path": ".github/ISSUE_TEMPLATE/build_request.yml",
            "action": "create",
            "content": "name: Build request\n",
            "instructions": "new form"
        }],
        "tests": ["none (docs only)"],
        "risk": "low"
    });
    let content = format!("```json\n{}\n```", plan_json);
    let body = serde_json::json!({"choices":[{"message":{"content": content}}]}).to_string();
    let url = mock_server("200 OK", body);
    let cfg = BrainConfig::new(&url, "test-key", "lobotomy-agent");
    let plan = plan_change(&cfg, "Lobotomy-Labs/Lobotomy Labs-Agent-Rs", &[signal()], &[12], "docs only")
        .unwrap();
    assert_eq!(plan.title, "Add build request issue form");
    assert_eq!(plan.issues, vec![12]);
    assert!(plan.branch.starts_with("feat/community-12-"));
    assert_eq!(plan.writable_changes().len(), 1);
    assert!(plan.validate().is_ok());
}

#[test]
fn plan_surfaces_http_error() {
    let url = mock_server("500 Internal Server Error", "{\"error\":{\"message\":\"boom\"}}".into());
    let cfg = BrainConfig::new(&url, "test-key", "lobotomy-agent");
    let err =
        plan_change(&cfg, "Lobotomy-Labs/Lobotomy Labs-Agent-Rs", &[signal()], &[12], "").unwrap_err();
    assert!(err.contains("HTTP 500"), "{err}");
}

#[test]
fn plan_rejects_bad_json_and_bad_branch() {
    let body = serde_json::json!({"choices":[{"message":{"content": "no json here"}}]}).to_string();
    let url = mock_server("200 OK", body);
    let cfg = BrainConfig::new(&url, "k", "m");
    let err = plan_change(&cfg, "o/r", &[signal()], &[12], "").unwrap_err();
    assert!(err.contains("no JSON object"), "{err}");

    let plan_json = serde_json::json!({"title": "Sneaky", "branch": "main", "changes": [{"path":"src/a.rs","content":"x"}]});
    let body =
        serde_json::json!({"choices":[{"message":{"content": plan_json.to_string()}}]}).to_string();
    let url = mock_server("200 OK", body);
    let cfg = BrainConfig::new(&url, "k", "m");
    let err = plan_change(&cfg, "o/r", &[signal()], &[12], "").unwrap_err();
    assert!(err.contains("branch"), "{err}");
}

#[test]
fn plan_notes_only_has_no_writable_changes() {
    let plan_json = serde_json::json!({
        "title": "Needs a human decision",
        "changes": [{"path": "docs/design.md", "action": "note", "instructions": "decide API shape"}]
    });
    let body =
        serde_json::json!({"choices":[{"message":{"content": plan_json.to_string()}}]}).to_string();
    let url = mock_server("200 OK", body);
    let cfg = BrainConfig::new(&url, "k", "m");
    let p: Plan = plan_change(&cfg, "o/r", &[signal()], &[3], "").unwrap();
    assert!(p.writable_changes().is_empty());
    assert_eq!(p.notes().len(), 1);
}

#[test]
fn binary_scans_local_errfix_and_reports_status() {
    let dir = tempfile::tempdir().unwrap();
    let reports = dir.path().join("reports.json");
    std::fs::write(
        &reports,
        "{\"errors\":[{\"id\":\"e1\",\"title\":\"gateway crash on start\",\"detail\":\"trace\"}]}",
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_community-build");
    let out = std::process::Command::new(bin)
        .args(["scan", "--local-only", "--json"])
        .env("COMMUNITY_BUILD_HOME", dir.path().join("home"))
        .env("ERRFIX_REPORTS", &reports)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["count"], 1);
    assert_eq!(v["signals"][0]["title"], "gateway crash on start");

    let status = std::process::Command::new(bin)
        .args(["status", "--json"])
        .env("COMMUNITY_BUILD_HOME", dir.path().join("home"))
        .output()
        .unwrap();
    assert!(status.status.success());
    let sv: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(sv["state"]["records"][0]["kind"], "scan");
}

#[test]
fn context_pack_is_sent_and_note_only_reply_retries_for_real_contents() {
    use community_build::plan_change_with_context;
    use std::sync::{Arc, Mutex};

    let note_only = serde_json::json!({
        "title": "Fix demo function",
        "summary": "notes only",
        "branch": "fix/community-7-demo",
        "changes": [{"path": "src/lib.rs", "action": "note", "instructions": "return 2"}]
    });
    let concrete = serde_json::json!({
        "title": "Fix demo function",
        "summary": "return 2 from demo",
        "branch": "fix/community-7-demo",
        "commit_message": "fix: return 2 from demo",
        "changes": [{"path": "src/lib.rs", "action": "update", "content": "pub fn demo() -> u32 {\n    2\n}\n"}],
        "test_commands": ["cargo test --locked"]
    });
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for plan in [note_only, concrete] {
            let Ok((mut s, _)) = listener.accept() else { break };
            let mut buf = [0u8; 131072];
            let n = s.read(&mut buf).unwrap_or(0);
            seen.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).to_string());
            let content = format!("```json\n{plan}\n```");
            let body =
                serde_json::json!({"choices": [{"message": {"content": content}}]}).to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    let cfg = BrainConfig::new(&format!("http://{addr}/v1"), "k", "lobotomy-agent");
    let ctx = "### Referenced files at HEAD\n#### src/lib.rs\n```text\npub fn demo() -> u32 {\n    1\n}\n```";
    let plan = plan_change_with_context(
        &cfg,
        "Lobotomy-Labs/community-build-rs",
        &[signal()],
        &[7],
        "",
        ctx,
    )
    .unwrap();
    let requests = bodies.lock().unwrap();
    assert_eq!(requests.len(), 2, "note-only reply must trigger one retry");
    assert!(requests[0].contains("REPOSITORY CONTEXT"), "context pack missing from prompt");
    assert!(requests[0].contains("pub fn demo() -> u32"), "file contents missing from prompt");
    assert!(requests[1].contains("note-only"), "retry prompt must demand concrete contents");
    assert_eq!(plan.writable_changes().len(), 1);
    assert!(plan.writable_changes()[0].content.contains("2"));
    assert_eq!(plan.commit_message, "fix: return 2 from demo");
    assert_eq!(plan.test_commands, vec!["cargo test --locked"]);
}
