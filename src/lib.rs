//! Community release loop: community signals -> master brain plan -> branch -> gates -> PR -> release.
//!
//! The crate is deliberately dependency-light: the master brain is an OpenAI-compatible
//! HTTP endpoint on loopback, GitHub is driven through the `gh` CLI, and git through `git`.

pub mod agent;
pub mod apply;
pub mod brain;
pub mod context;
pub mod forks;
pub mod gate;
pub mod gh;
pub mod plan;
pub mod prompt;
pub mod rattle_integration;
pub mod rattle_wire;
pub mod release;
pub mod signal;
pub mod state;

use std::path::Path;

/// Version of the crate, used in `--version` and plan metadata.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Human name of the loop.
pub const LOOP_NAME: &str = "community-build";

/// Return the loop name and version, e.g. `community-build v0.1.2`.
pub fn loop_banner() -> String {
    format!("{} v{}", LOOP_NAME, VERSION)
}

/// Ask the master brain for a plan from `signals` and validate it.
pub fn plan_change(
    cfg: &brain::BrainConfig,
    repo: &str,
    signals: &[signal::Signal],
    numbers: &[u64],
    note: &str,
) -> Result<plan::Plan, String> {
    plan_change_with_context(cfg, repo, signals, numbers, note, "")
}

/// Ask the master brain for a plan with a compact repository context pack. When the reply is
/// note-only (no file contents/patches) and a context pack was provided, retry once with a
/// corrective instruction that demands concrete edits.
pub fn plan_change_with_context(
    cfg: &brain::BrainConfig,
    repo: &str,
    signals: &[signal::Signal],
    numbers: &[u64],
    note: &str,
    context: &str,
) -> Result<plan::Plan, String> {
    let user = prompt::build_plan_prompt_with_context(repo, signals, note, context);
    let reply = brain::chat(cfg, prompt::SYSTEM, &user, 600)?;
    let value = brain::extract_json(&reply)?;
    let plan = plan::Plan::from_value(&value, repo, numbers, &cfg.model)?;
    if plan.writable_changes().is_empty() && !context.trim().is_empty() {
        let retry = format!(
            "{user}\n\nYour previous reply was note-only (changes had no file content or patch). \
Reply again with a JSON plan whose `changes` contain REAL full file contents in `content` \
(complete file text, no placeholders) or a unified diff in `patch` with `--- a/<path>` and \
`+++ b/<path>` headers. Do not use action `note` for a concrete change."
        );
        let reply2 = brain::chat(cfg, prompt::SYSTEM, &retry, 600)?;
        let value2 = brain::extract_json(&reply2)?;
        return plan::Plan::from_value(&value2, repo, numbers, &cfg.model);
    }
    Ok(plan)
}

/// Refuse paths that escape the repo, then join under `root`.
pub fn safe_join_check(root: &Path, rel: &str) -> Result<std::path::PathBuf, String> {
    plan::validate_path(rel)?;
    Ok(root.join(rel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_banner_starts_with_name_and_version_prefix() {
        assert!(loop_banner().starts_with("community-build v"));
    }
}
