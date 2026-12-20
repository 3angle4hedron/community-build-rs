//! Prompt sent to the master brain: repository context + signals in, concrete JSON plan out.

use crate::signal::Signal;

/// System instruction: the plan contract, including real file contents or unified diffs.
pub const SYSTEM: &str = "You are the maintainer brain of a Rust project in the Lobotomy-Labs org. \
You triage community bug reports, feature requests and build requests into ONE small, reviewable change. \
Reply with a single JSON object and nothing else. Do not use tools. Do not wrap the JSON in prose. \
Schema: {\"title\": string, \"summary\": string, \"version_bump\": \"none\"|\"patch\"|\"minor\"|\"major\", \
\"branch\": string, \"commit_message\": string, \"test_commands\": [string], \
\"changes\": [{\"path\": string, \"action\": \"create\"|\"update\"|\"patch\"|\"note\", \
\"content\": string, \"patch\": string, \"instructions\": string}], \"tests\": [string], \"risk\": string}. \
Rules: branch must start with feat/ fix/ docs/ chore/ refactor/ test/ perf/ ci/ build/; paths are repo-relative. \
A real repository context pack (tracked file list, recent commits and referenced files at HEAD) is included below: \
use it to produce CONCRETE edits. For every file you create or change you MUST provide either the FULL new file text \
in `content` (never an excerpt, never placeholders like \"...\" or \"rest unchanged\") or a unified diff \
(`--- a/<path>` / `+++ b/<path>` hunks) in `patch` (or as the whole `content`). \
Set `commit_message` to a Conventional Commit (e.g. \"fix(cli): ...\") and list any extra `cargo` verification \
commands in `test_commands`. Only use action \"note\" when a human decision is genuinely required; \
never return a note-only plan for a concrete change request. Never propose reading secrets, touching .env or \
force-pushing; keep the change minimal, match the repo's existing style, licence MIT OR Apache-2.0; tests only \
when code changes.";

/// Build the user prompt from repo name, signals and the compact context pack.
pub fn build_plan_prompt_with_context(
    repo: &str,
    signals: &[Signal],
    extra: &str,
    context: &str,
) -> String {
    let mut out = String::new();
    out.push_str(&format!("Repository: {repo}\n"));
    if !context.trim().is_empty() {
        out.push_str("\n=== REPOSITORY CONTEXT (real files at HEAD) ===\n");
        out.push_str(context.trim());
        out.push_str("\n=== END REPOSITORY CONTEXT ===\n");
    }
    out.push_str("\nCommunity signals to address in one change:\n");
    for s in signals {
        out.push_str(&format!(
            "\n--- {} ---\nTitle: {}\nLabels: {}\nAuthor: {}\nBody:\n{}\n",
            s.label(),
            s.title,
            if s.labels.is_empty() { "(none)".to_string() } else { s.labels.join(", ") },
            if s.author.is_empty() { "(unknown)".to_string() } else { s.author.clone() },
            truncate(s.body.trim(), 4000)
        ));
    }
    if !extra.trim().is_empty() {
        out.push_str(&format!("\nMaintainer direction: {}\n", extra.trim()));
    }
    out.push_str("\nProduce full file contents in changes[].content or a unified diff in changes[].patch. Return the JSON plan only.");
    out
}

/// Build the user prompt from repo name and signals (no context pack).
pub fn build_plan_prompt(repo: &str, signals: &[Signal], extra: &str) -> String {
    build_plan_prompt_with_context(repo, signals, extra, "")
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal() -> Signal {
        Signal {
            source: "github".into(),
            repo: "Lobotomy-Labs/Lobotomy Labs-Agent-Rs".into(),
            number: Some(12),
            title: "Add build request template".into(),
            body: "Please add a build request issue form".into(),
            labels: vec!["enhancement".into()],
            author: "someone".into(),
            url: "https://github.com/x/y/issues/12".into(),
            created_at: String::new(),
        }
    }

    #[test]
    fn prompt_lists_each_signal() {
        let p = build_plan_prompt("Lobotomy-Labs/Lobotomy Labs-Agent-Rs", &[signal()], "docs only");
        assert!(p.contains("Lobotomy Labs-Agent-Rs#12"));
        assert!(p.contains("Add build request template"));
        assert!(p.contains("Maintainer direction: docs only"));
        assert!(p.contains("Return the JSON plan only."));
    }

    #[test]
    fn prompt_includes_context_pack_and_demands_concrete_contents() {
        let ctx = "### Referenced files at HEAD\n#### src/lib.rs\n```text\npub fn demo() {}\n```";
        let p = build_plan_prompt_with_context("o/r", &[signal()], "", ctx);
        assert!(p.contains("=== REPOSITORY CONTEXT"), "{p}");
        assert!(p.contains("pub fn demo() {}"), "{p}");
        assert!(p.contains("changes[].content"), "{p}");
        assert!(SYSTEM.contains("FULL new file text"), "{}", SYSTEM);
        assert!(SYSTEM.contains("unified diff"), "{}", SYSTEM);
        assert!(SYSTEM.contains("commit_message"), "{}", SYSTEM);
        assert!(SYSTEM.contains("test_commands"), "{}", SYSTEM);
    }
}
