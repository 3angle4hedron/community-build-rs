//! Community release loop: community signals -> master brain plan -> branch -> gates -> PR -> release.
//!
//! The crate is deliberately dependency-light: the master brain is an OpenAI-compatible
//! HTTP endpoint on loopback, GitHub is driven through the `gh` CLI, and git through `git`.

pub mod agent;
pub mod brain;
pub mod gate;
pub mod gh;
pub mod plan;
pub mod prompt;
pub mod release;
pub mod signal;
pub mod state;

use std::path::Path;

/// Version of the crate, used in `--version` and plan metadata.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Human name of the loop.
pub const LOOP_NAME: &str = "community-build";

/// Ask the master brain for a plan from `signals` and validate it.
pub fn plan_change(
    cfg: &brain::BrainConfig,
    repo: &str,
    signals: &[signal::Signal],
    numbers: &[u64],
    note: &str,
) -> Result<plan::Plan, String> {
    let user = prompt::build_plan_prompt(repo, signals, note);
    let reply = brain::chat(cfg, prompt::SYSTEM, &user, 600)?;
    let value = brain::extract_json(&reply)?;
    plan::Plan::from_value(&value, repo, numbers, &cfg.model)
}

/// Refuse paths that escape the repo, then join under `root`.
pub fn safe_join_check(root: &Path, rel: &str) -> Result<std::path::PathBuf, String> {
    plan::validate_path(rel)?;
    Ok(root.join(rel))
}
