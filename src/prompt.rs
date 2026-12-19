//! Prompt sent to the master brain: signals in, JSON plan out.

use crate::signal::Signal;

/// System instruction: the plan contract, nothing else.
pub const SYSTEM: &str = "You are the maintainer brain of a Rust project in the Hermes-cli-rs org. \
You triage community bug reports, feature requests and build requests into ONE small, reviewable change. \
Reply with a single JSON object and nothing else. Do not use tools. Do not wrap the JSON in prose. \
Schema: {\"title\": string, \"summary\": string, \"version_bump\": \"none\"|\"patch\"|\"minor\"|\"major\", \
\"branch\": string, \"changes\": [{\"path\": string, \"action\": \"create\"|\"update\"|\"note\", \"content\": string, \"instructions\": string}], \
\"tests\": [string], \"risk\": string}. Rules: branch must start with feat/ fix/ docs/ chore/ refactor/ test/ perf/ ci/ build/; \
paths are repo-relative; provide the full new file text in content for create/update (keep it short and honest); \
use action \"note\" with empty content when a human decision is needed; never propose reading secrets, touching .env or force-pushing; \
keep the change minimal, match the repo's existing style, licence MIT OR Apache-2.0; tests only when code changes.";

/// Build the user prompt from repo name and signals.
pub fn build_plan_prompt(repo: &str, signals: &[Signal], extra: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("Repository: {repo}\n"));
    out.push_str("Community signals to address in one change:\n");
    for s in signals {
        out.push_str(&format!(
            "\n--- {} ---\nTitle: {}\nLabels: {}\nAuthor: {}\nBody:\n{}\n",
            s.label(),
            s.title,
            if s.labels.is_empty() { "(none)".to_string() } else { s.labels.join(", ") },
            if s.author.is_empty() { "(unknown)".to_string() } else { s.author.clone() },
            truncate(s.body.trim(), 3000)
        ));
    }
    if !extra.trim().is_empty() {
        out.push_str(&format!("\nMaintainer direction: {}\n", extra.trim()));
    }
    out.push_str("\nReturn the JSON plan only.");
    out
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

    #[test]
    fn prompt_lists_each_signal() {
        let s = Signal {
            source: "github".into(),
            repo: "Hermes-cli-rs/Hermes-Agent-Rs".into(),
            number: Some(12),
            title: "Add build request template".into(),
            body: "Please add a build request issue form".into(),
            labels: vec!["enhancement".into()],
            author: "someone".into(),
            url: "https://github.com/x/y/issues/12".into(),
            created_at: String::new(),
        };
        let p = build_plan_prompt("Hermes-cli-rs/Hermes-Agent-Rs", &[s], "docs only");
        assert!(p.contains("Hermes-Agent-Rs#12"));
        assert!(p.contains("Add build request template"));
        assert!(p.contains("Maintainer direction: docs only"));
        assert!(p.ends_with("Return the JSON plan only."));
    }
}
