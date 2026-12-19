//! On-disk state: `~/.local/share/community-build/` (override with `COMMUNITY_BUILD_HOME`).

use std::fs;
use std::path::{Path, PathBuf};

/// Root state directory.
pub fn home() -> PathBuf {
    if let Ok(dir) = std::env::var("COMMUNITY_BUILD_HOME") {
        return PathBuf::from(dir);
    }
    let base = std::env::var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|_| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".local").join("share")
    });
    base.join("community-build")
}

/// Create the state directory (and subdirs) and return its path.
pub fn ensure() -> Result<PathBuf, String> {
    let dir = home();
    fs::create_dir_all(dir.join("plans")).map_err(|e| format!("create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Path of the signal/plan state file.
pub fn state_file() -> PathBuf {
    home().join("state.json")
}

/// Directory holding saved plans.
pub fn plans_dir() -> PathBuf {
    home().join("plans")
}

/// Directory holding saved signals.
pub fn signals_file() -> PathBuf {
    home().join("signals.json")
}

/// Append one action record to `state.json`.
pub fn log_record(kind: &str, detail: &str) -> Result<(), String> {
    let dir = ensure()?;
    let path = dir.join("state.json");
    let mut state: serde_json::Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({"version": 1, "records": []}));
    if !state["records"].is_array() {
        state["records"] = serde_json::json!([]);
    }
    if let Some(recs) = state["records"].as_array_mut() {
        recs.push(serde_json::json!({
            "time": chrono::Utc::now().to_rfc3339(),
            "kind": kind,
            "detail": detail,
        }));
        if recs.len() > 500 {
            let drop = recs.len() - 500;
            recs.drain(0..drop);
        }
    }
    let text = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
    write_atomic(&path, text.as_bytes())
}

/// Save JSON atomically (write temp then rename), 0600 on unix.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}
