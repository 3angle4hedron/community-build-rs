//! Community signals: GitHub issues + local errfix error reports.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One unit of community demand.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Signal {
    /// `github` for a GitHub issue, `errfix` for a local error report.
    pub source: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub number: Option<u64>,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub created_at: String,
}

impl Signal {
    /// Compact one-line label for humans and prompts.
    pub fn label(&self) -> String {
        match (&self.number, self.source.as_str()) {
            (Some(n), "github") => {
                format!("{repo}#{n} {title}", repo = self.repo, n = n, title = self.title)
            }
            _ => format!("[{}] {}", self.source, self.title),
        }
    }
}

/// Sort key: GitHub first by repo+number, then local reports by title (deterministic output).
pub fn sort_signals(list: &mut [Signal]) {
    list.sort_by(|a, b| {
        (a.source != "github", &a.repo, a.number, &a.title).cmp(&(
            b.source != "github",
            &b.repo,
            b.number,
            &b.title,
        ))
    });
}

/// Path of the local errfix report store.
pub fn errfix_reports_path() -> PathBuf {
    if let Ok(p) = std::env::var("ERRFIX_REPORTS") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".local").join("share").join("errfix").join("reports.json")
}

/// Read open errfix reports (missing file = no signals).
pub fn scan_errfix() -> Result<Vec<Signal>, String> {
    let path = errfix_reports_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("errfix reports JSON: {e}"))?;
    let mut out = Vec::new();
    if let Some(errors) = value.get("errors").and_then(|v| v.as_array()) {
        for err in errors {
            let status = err.get("status").and_then(|v| v.as_str()).unwrap_or("open");
            let resolved = err.get("resolved").and_then(|v| v.as_bool()).unwrap_or(false);
            if resolved || matches!(status, "resolved" | "closed" | "fixed") {
                continue;
            }
            let title = err.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if title.is_empty() {
                continue;
            }
            let detail = err
                .get("detail")
                .or_else(|| err.get("signature"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let id = err.get("id").and_then(|v| v.as_str()).unwrap_or("");
            out.push(Signal {
                source: "errfix".into(),
                repo: String::new(),
                number: None,
                title,
                body: detail.chars().take(2000).collect(),
                labels: vec!["errfix".into()],
                author: String::new(),
                url: format!("errfix://{id}"),
                created_at: err.get("time").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            });
        }
    }
    sort_signals(&mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serializes tests that touch the process-global ERRFIX_REPORTS env var;
    /// cargo runs tests in parallel threads and they would otherwise clobber each other.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn reads_errfix_reports_and_skips_resolved() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("reports.json");
        std::fs::write(
            &p,
            r#"{"errors":[{"id":"e1","title":"gateway warning","detail":"boom"},{"id":"e2","title":"fixed one","resolved":true},{"id":"e3","title":"closed one","status":"closed"}]}"#,
        )
        .unwrap();
        std::env::set_var("ERRFIX_REPORTS", &p);
        let got = scan_errfix().unwrap();
        std::env::remove_var("ERRFIX_REPORTS");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "gateway warning");
        assert_eq!(got[0].url, "errfix://e1");
    }

    #[test]
    fn missing_store_is_empty() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ERRFIX_REPORTS", "/nonexistent/errfix/reports.json");
        let got = scan_errfix().unwrap();
        std::env::remove_var("ERRFIX_REPORTS");
        assert!(got.is_empty());
    }
}
