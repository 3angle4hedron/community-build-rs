//! Autonomous fix loop: issues labelled `bug`+`errfix`+`auto-fix` -> master-brain plan ->
//! branch -> apply (local plan write, else headless `claude -p` / `codex exec`) -> gates ->
//! commit + PR -> wait CI -> squash merge on green -> tag + release.
//!
//! Safety: dry-run unless `--apply`; a kill switch (`COMMUNITY_BUILD_KILL=1` or the file
//! `<state>/KILL`) stops the pass immediately between every step; state lives in
//! `~/.local/share/community-build/agent-state.json` so processed issues are not re-run.

use crate::plan::Plan;
use crate::signal::Signal;
use crate::{brain, forks, gate, gh, release, state};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Labels an issue must carry to be picked up by the agent loop.
pub const REQUIRED_LABELS: [&str; 3] = ["bug", "errfix", "auto-fix"];
/// Default repository when no `--repo` / `COMMUNITY_BUILD_REPOS` is configured.
pub const DEFAULT_REPO: &str = "Lobotomy-Labs/community-build-rs";

/// Why a pass stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentErr {
    /// Kill switch tripped.
    Killed(String),
    /// Real failure.
    Failed(String),
}

impl From<String> for AgentErr {
    fn from(value: String) -> Self {
        AgentErr::Failed(value)
    }
}

impl std::fmt::Display for AgentErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentErr::Killed(r) => write!(f, "killed: {r}"),
            AgentErr::Failed(m) => write!(f, "{m}"),
        }
    }
}

/// Options for one agent pass.
#[derive(Clone, Debug)]
pub struct AgentOptions {
    /// Target repos (`OWNER/NAME`).
    pub repos: Vec<String>,
    /// Local checkout override (single-repo runs only).
    pub workdir: Option<PathBuf>,
    /// Perform writes (branch, commit, push, PR, merge, release). Dry-run when false.
    pub apply: bool,
    /// Merge the PR when CI is green (only with `apply`).
    pub merge: bool,
    /// Tag and release after merge (only with `apply`).
    pub release: bool,
    /// Seconds to wait for CI checks.
    pub ci_timeout_s: u64,
    /// Seconds between polls.
    pub poll_interval_s: u64,
    /// Extra direction for the master brain.
    pub note: Option<String>,
    /// `claude`, `codex`, `local` or unset (auto).
    pub delegate: Option<String>,
}

/// Result of one pass.
#[derive(Clone, Debug)]
pub struct AgentReport {
    /// True when the pass performed writes.
    pub apply: bool,
    /// True when stopped by the kill switch.
    pub killed: bool,
    /// Kill reason when `killed`.
    pub kill_reason: String,
    /// Per-issue results.
    pub results: Vec<Value>,
    /// Dry-run only: unmerged work on contributors' forks, with the planned next step.
    pub forks: Vec<Value>,
}

impl AgentReport {
    /// JSON shape printed by `--json`.
    pub fn to_json(&self) -> Value {
        json!({
            "apply": self.apply,
            "killed": self.killed,
            "kill_reason": self.kill_reason,
            "status": if self.killed { "killed" } else if self.results.iter().any(|r| r["status"] == "failed") { "failed" } else { "ok" },
            "count": self.results.len(),
            "results": self.results,
            "forks": self.forks,
        })
    }
    /// Process exit code: 0 ok/killed, 2 when any issue failed.
    pub fn exit_code(&self) -> i32 {
        if self.results.iter().any(|r| r["status"] == "failed") {
            2
        } else {
            0
        }
    }
}

/// Kill switch: `COMMUNITY_BUILD_KILL=1` (truthy) or `<state>/KILL` file.
pub fn kill_switch_reason() -> Option<String> {
    if let Ok(v) = std::env::var("COMMUNITY_BUILD_KILL") {
        let v = v.trim().to_ascii_lowercase();
        if !v.is_empty() && !matches!(v.as_str(), "0" | "false" | "no" | "off") {
            return Some("COMMUNITY_BUILD_KILL is set".to_string());
        }
    }
    let file = state::home().join("KILL");
    if file.exists() {
        return Some(format!("KILL file at {}", file.display()));
    }
    None
}

fn check_kill() -> Result<(), AgentErr> {
    match kill_switch_reason() {
        Some(r) => Err(AgentErr::Killed(r)),
        None => Ok(()),
    }
}

/// Sleep up to `seconds`, checking the kill switch every second. Err(Killed) when tripped.
pub fn sleep_checking_kill(seconds: u64) -> Result<(), AgentErr> {
    let mut left = seconds;
    while left > 0 {
        check_kill()?;
        std::thread::sleep(Duration::from_secs(1));
        left -= 1;
    }
    check_kill()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Resolve the repo list: flags > `COMMUNITY_BUILD_REPOS` (comma separated) > default repo.
pub fn resolve_repos(flags: &[String]) -> Vec<String> {
    if !flags.is_empty() {
        return flags.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    if let Ok(v) = std::env::var("COMMUNITY_BUILD_REPOS") {
        let list: Vec<String> =
            v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        if !list.is_empty() {
            return list;
        }
    }
    vec![DEFAULT_REPO.to_string()]
}

/// Local checkout for `OWNER/NAME`: `~/projects/<name>`.
pub fn default_workdir(repo: &str) -> PathBuf {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    Path::new(&home).join("projects").join(name)
}

fn agent_state_path() -> PathBuf {
    state::home().join("agent-state.json")
}

fn load_agent_state() -> Value {
    std::fs::read_to_string(agent_state_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .filter(|v: &Value| v.is_object())
        .unwrap_or_else(|| json!({"version": 1, "processed": {}}))
}

/// True when an issue should be skipped (already has an open PR, merged, released or needs a human).
pub fn issue_already_processed(state: &Value, key: &str) -> bool {
    let status = state
        .get("processed")
        .and_then(|p| p.get(key))
        .and_then(|r| r.get("status"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    matches!(status, "pr-open" | "merged" | "released" | "needs-human")
}

/// Number of failed attempts recorded for one issue.
pub fn attempts_of(state: &Value, key: &str) -> u32 {
    state
        .get("processed")
        .and_then(|p| p.get(key))
        .and_then(|r| r.get("attempts"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32
}

/// Maximum attempts per issue (`COMMUNITY_BUILD_MAX_ATTEMPTS`, default 3).
pub fn max_attempts() -> u32 {
    std::env::var("COMMUNITY_BUILD_MAX_ATTEMPTS")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(3)
}

/// Maximum issues processed per pass (`COMMUNITY_BUILD_MAX_ISSUES`, default 5).
pub fn max_issues_per_pass() -> usize {
    std::env::var("COMMUNITY_BUILD_MAX_ISSUES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(5)
}

/// Comment on the issue about a failed attempt and label it `needs-human` once out of retries.
fn notify_failure(
    repo: &str,
    number: u64,
    msg: &str,
    attempts: u32,
    apply: bool,
    force_label: bool,
) {
    if !apply {
        return;
    }
    let max = max_attempts();
    let body = if attempts >= max || force_label {
        format!(
            "community-build agent: {msg} (attempt {attempts}/{max}) — labelled `needs-human`, leaving this for a human."
        )
    } else {
        format!(
            "community-build agent: {msg} (attempt {attempts}/{max}; retrying on the next pass)."
        )
    };
    let _ = gh::issue_comment(repo, number, &body);
    if attempts >= max || force_label {
        let _ = gh::add_label(repo, number, "needs-human");
    }
}

fn save_record(key: &str, record: Value) {
    let mut st = load_agent_state();
    if !st["processed"].is_object() {
        st["processed"] = json!({});
    }
    st["processed"][key] = record;
    st["last_run"] = json!(now());
    if let Ok(dir) = state::ensure() {
        let text = serde_json::to_string_pretty(&st).unwrap_or_else(|_| "{}".into());
        let _ = state::write_atomic(&dir.join("agent-state.json"), text.as_bytes());
    }
}

/// One full pass across the configured repos.
pub fn run(opts: &AgentOptions) -> Result<AgentReport, String> {
    let mut report = AgentReport {
        apply: opts.apply,
        killed: false,
        kill_reason: String::new(),
        results: vec![],
        forks: vec![],
    };
    let repos = resolve_repos(&opts.repos);
    if repos.is_empty() {
        return Err("agent needs at least one --repo OWNER/NAME".into());
    }
    let mut budget = max_issues_per_pass();
    for repo in &repos {
        match process_repo(repo, opts, &mut report.results, &mut budget) {
            Ok(()) => {}
            Err(AgentErr::Killed(reason)) => {
                report.killed = true;
                report.kill_reason = reason;
                let _ = state::log_record("agent", "killed by kill switch");
                break;
            }
            Err(AgentErr::Failed(msg)) => {
                report.results.push(json!({
                    "repo": repo, "status": "failed", "error": msg, "at": now()
                }));
                let _ = state::log_record("agent", &format!("{repo} failed: {msg}"));
            }
        }
    }
    if !opts.apply && !report.killed {
        for repo in &repos {
            // Informational, so a failure here does not fail the pass.
            match forks::scan(repo) {
                Ok(mut found) => report.forks.append(&mut found),
                Err(e) => report.forks.push(json!({"repo": repo, "status": "error", "next": e})),
            }
        }
    }
    let _ = state::log_record(
        "agent",
        &format!(
            "pass apply={} results={} killed={}",
            opts.apply,
            report.results.len(),
            report.killed
        ),
    );
    Ok(report)
}

fn process_repo(
    repo: &str,
    opts: &AgentOptions,
    results: &mut Vec<Value>,
    budget: &mut usize,
) -> Result<(), AgentErr> {
    check_kill()?;
    let signals = gh::list_issues_with_labels(repo, &REQUIRED_LABELS, 50)?;
    let st = load_agent_state();
    let max_attempts = max_attempts();
    let eligible: Vec<Signal> = signals
        .into_iter()
        .filter(|s| {
            let has_all = REQUIRED_LABELS
                .iter()
                .all(|want| s.labels.iter().any(|have| have.eq_ignore_ascii_case(want)));
            let key = match s.number {
                Some(n) => format!("{repo}#{n}"),
                None => return false,
            };
            has_all && !issue_already_processed(&st, &key) && attempts_of(&st, &key) < max_attempts
        })
        .collect();
    if eligible.is_empty() {
        results.push(json!({
            "repo": repo, "status": "idle",
            "message": format!("no open issues labelled {}", REQUIRED_LABELS.join("+")),
            "at": now()
        }));
        return Ok(());
    }
    for signal in eligible {
        check_kill()?;
        if *budget == 0 {
            results.push(json!({
                "repo": repo, "status": "budget",
                "message": format!("pass budget of {} issue(s) reached", max_issues_per_pass()),
                "at": now()
            }));
            break;
        }
        let number = signal.number.unwrap_or(0);
        let key = format!("{repo}#{number}");
        *budget = budget.saturating_sub(1);
        match process_issue(repo, &signal, opts) {
            Ok(mut value) => {
                value["repo"] = json!(repo);
                value["issue"] = json!(number);
                value["at"] = json!(now());
                results.push(value);
            }
            Err(AgentErr::Killed(r)) => return Err(AgentErr::Killed(r)),
            Err(AgentErr::Failed(msg)) => {
                let attempts = attempts_of(&load_agent_state(), &key) + 1;
                let status = if attempts >= max_attempts { "needs-human" } else { "failed" };
                save_record(
                    &key,
                    json!({"status": status, "issue": number, "error": msg, "attempts": attempts, "at": now()}),
                );
                notify_failure(repo, number, &msg, attempts, opts.apply, attempts >= max_attempts);
                results.push(json!({
                    "repo": repo, "issue": number, "title": signal.title,
                    "status": status, "error": msg, "attempts": attempts, "at": now()
                }));
                let _ = state::log_record("agent", &format!("{key} failed: {msg}"));
            }
        }
    }
    Ok(())
}

fn branch_exists(dir: &Path, branch: &str) -> bool {
    Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")])
        .current_dir(dir)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Pick `base`, or `base-2`, `base-3`… when a stale local branch already holds that name.
fn unique_branch(dir: &Path, base: &str) -> String {
    if !branch_exists(dir, base) {
        return base.to_string();
    }
    for n in 2..100 {
        let candidate = format!("{base}-{n}");
        if !branch_exists(dir, &candidate) {
            return candidate;
        }
    }
    base.to_string()
}

fn render_prompt(signal: &Signal, plan: &Plan) -> String {
    let body: String = signal.body.chars().take(3000).collect();
    let notes: Vec<String> =
        plan.notes().iter().map(|c| format!("- {}: {}", c.path, c.instructions)).collect();
    format!(
        "You are fixing one GitHub issue in the Rust repository in the current working directory.\n\
Repository: {repo}\nIssue #{num}: {title}\n{body}\n\n\
Plan summary: {summary}\n{notes}\n\n\
Make the minimal, working change in the working tree. Match the existing style. \
Do not commit, do not push, do not touch secrets, .env files or credentials. \
Run `cargo fmt --all` when done. Reply with a short list of the files you changed.\n",
        repo = signal.repo,
        num = signal.number.unwrap_or(0),
        title = signal.title,
        body = body,
        summary = plan.summary,
        notes = notes.join("\n"),
    )
}

fn find_on_path(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Delegate the fix to `claude -p`, `codex exec` or `lobotomy -z` (headless) when the brain plan
/// has no file content of its own.
fn delegate_agent(
    dir: &Path,
    signal: &Signal,
    plan: &Plan,
    choice: Option<&str>,
) -> Result<String, AgentErr> {
    let choice = choice
        .map(str::to_string)
        .or_else(|| std::env::var("COMMUNITY_BUILD_DELEGATE").ok())
        .unwrap_or_else(|| "auto".into())
        .to_ascii_lowercase();
    let tool = match choice.as_str() {
        "local" | "none" | "off" => {
            return Err(AgentErr::Failed(
                "plan has no writable changes and delegation is disabled (--delegate local)".into(),
            ));
        }
        "claude" => "claude",
        "codex" => "codex",
        "lobotomy" => "lobotomy",
        _ => {
            if find_on_path("lobotomy").is_some() {
                "lobotomy"
            } else if find_on_path("claude").is_some() {
                "claude"
            } else if find_on_path("codex").is_some() {
                "codex"
            } else {
                return Err(AgentErr::Failed(
                    "plan has no writable changes and none of lobotomy, claude or codex is on PATH"
                        .into(),
                ));
            }
        }
    };
    let prompt = render_prompt(signal, plan);
    let output = match tool {
        "claude" => Command::new("claude")
            .args([
                "-p",
                &prompt,
                "--permission-mode",
                "acceptEdits",
                "--allowedTools",
                "Edit,Write",
            ])
            .current_dir(dir)
            .output(),
        "codex" => Command::new("codex")
            .args(["exec", "--sandbox", "workspace-write", "--skip-git-repo-check", &prompt])
            .current_dir(dir)
            .output(),
        _ => Command::new("lobotomy")
            .args(["-z", &prompt])
            .env(
                "LOBOTOMY_PROFILE",
                std::env::var("COMMUNITY_BUILD_LOBOTOMY_PROFILE")
                    .unwrap_or_else(|_| "default".into()),
            )
            .current_dir(dir)
            .output(),
    }
    .map_err(|e| AgentErr::Failed(format!("run {tool}: {e}")))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let out = String::from_utf8_lossy(&output.stdout);
        let tail: String = format!("{err}{out}")
            .chars()
            .rev()
            .take(400)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        return Err(AgentErr::Failed(format!(
            "{tool} exited {}: {tail}",
            output.status.code().unwrap_or(-1)
        )));
    }
    let changed = gh::run("git", &["status", "--porcelain"], Some(dir))
        .map_err(|e| AgentErr::Failed(format!("git status after {tool}: {e}")))?;
    if changed.trim().is_empty() {
        return Err(AgentErr::Failed(format!("{tool} made no file changes")));
    }
    Ok(tool.to_string())
}

/// Wait for a PR's CI checks: Green/Failed, or Killed when the kill switch trips.
fn wait_for_checks(
    repo: &str,
    pr: &str,
    interval_s: u64,
    timeout_s: u64,
) -> Result<gh::CheckState, AgentErr> {
    let start = Instant::now();
    let interval = interval_s.max(1);
    loop {
        check_kill()?;
        let view = gh::pr_view(repo, pr)?;
        let pr_state = view.get("state").and_then(|v| v.as_str()).unwrap_or("");
        if pr_state == "MERGED" {
            return Ok(gh::CheckState::Green);
        }
        if pr_state == "CLOSED" {
            return Err(AgentErr::Failed(format!("PR {pr} was closed without merge")));
        }
        let cs = gh::rollup_state(view.get("statusCheckRollup").unwrap_or(&Value::Null));
        match cs {
            gh::CheckState::Green => return Ok(gh::CheckState::Green),
            gh::CheckState::Failed => return Ok(gh::CheckState::Failed),
            gh::CheckState::Pending | gh::CheckState::None => {}
        }
        if start.elapsed() >= Duration::from_secs(timeout_s) {
            return Err(AgentErr::Failed(format!(
                "CI checks not green after {timeout_s}s on PR {pr}"
            )));
        }
        sleep_checking_kill(interval)?;
    }
}

/// Wait for the published GitHub release of `tag`; `None` when the timeout elapses first.
fn wait_for_release(
    repo: &str,
    tag: &str,
    interval_s: u64,
    timeout_s: u64,
) -> Result<Option<String>, AgentErr> {
    let start = Instant::now();
    let interval = interval_s.max(1);
    loop {
        check_kill()?;
        if let gh::ReleaseState::Published(url) = gh::release_state(repo, tag) {
            return Ok(Some(url));
        }
        if start.elapsed() >= Duration::from_secs(timeout_s) {
            return Ok(None);
        }
        sleep_checking_kill(interval)?;
    }
}

fn process_issue(repo: &str, signal: &Signal, opts: &AgentOptions) -> Result<Value, AgentErr> {
    let number = signal.number.ok_or_else(|| AgentErr::Failed("issue has no number".into()))?;
    let key = format!("{repo}#{number}");
    let dir = opts.workdir.clone().unwrap_or_else(|| default_workdir(repo));
    check_kill()?;
    if opts.apply && !dir.join(".git").exists() {
        return Err(AgentErr::Failed(format!("{} is not a git checkout", dir.display())));
    }
    let context = crate::context::collect_context(repo, &dir, std::slice::from_ref(signal));
    let referenced = crate::context::referenced_files(&dir, std::slice::from_ref(signal));
    let cfg = brain::BrainConfig::from_env().map_err(AgentErr::Failed)?;
    let plan = crate::plan_change_with_context(
        &cfg,
        repo,
        std::slice::from_ref(signal),
        &[number],
        opts.note.as_deref().unwrap_or(""),
        &context,
    )
    .map_err(AgentErr::Failed)?;
    check_kill()?;
    if !opts.apply {
        return Ok(json!({
            "title": signal.title,
            "status": "planned",
            "dry_run": true,
            "plan": plan.id,
            "plan_title": plan.title,
            "branch": plan.branch,
            "version_bump": plan.version_bump,
            "commit_message": plan.commit_message,
            "test_commands": plan.test_commands,
            "changes": plan.writable_changes().iter().map(|c| c.path.clone()).collect::<Vec<_>>(),
            "change_bytes": plan.writable_changes().iter().map(|c| c.content.len().max(c.patch.len())).collect::<Vec<_>>(),
            "has_file_contents": plan.writable_changes().iter().any(|c| !c.content.trim().is_empty() || c.is_patch()),
            "notes": plan.notes().iter().map(|c| c.path.clone()).collect::<Vec<_>>(),
            "context_bytes": context.len(),
            "context_referenced_files": referenced,
            "workdir": dir.display().to_string(),
            "would_run": [
                format!("git -C {} switch -c {}", dir.display(), plan.branch),
                "apply plan changes (or delegate to claude -p / codex exec)",
                "cargo fmt --all -- --check",
                "cargo clippy --locked --all-targets -- -D warnings",
                "cargo test --locked",
                "commit -s + push + gh pr create",
                "wait CI -> gh pr merge --squash on green",
                "release patch + tag + push tag"
            ]
        }));
    }
    // Clean checkout, on main, up to date.
    let dirty = gh::run("git", &["status", "--porcelain"], Some(&dir))?;
    if !dirty.trim().is_empty() {
        return Err(AgentErr::Failed(format!(
            "{} has uncommitted changes; commit or stash them before the agent runs",
            dir.display()
        )));
    }
    let current_branch = gh::run("git", &["rev-parse", "--abbrev-ref", "HEAD"], Some(&dir))?;
    if current_branch != "main" {
        gh::run("git", &["switch", "main"], Some(&dir))?;
    }
    gh::run("git", &["fetch", "origin"], Some(&dir))?;
    gh::run("git", &["pull", "--ff-only"], Some(&dir))?;
    check_kill()?;
    let branch = unique_branch(&dir, &plan.branch);
    gh::run("git", &["checkout", "-b", &branch], Some(&dir))?;

    // Apply the fix: plan content first; a note-only plan or a patch that fails
    // `git apply --check` falls back to a headless agent in the checkout.
    let mut applied_by = String::from("plan");
    let mut applied_paths: Vec<String> = Vec::new();
    let mut plan_apply_error: Option<String> = None;
    if plan.writable_changes().is_empty() {
        applied_by = delegate_agent(&dir, signal, &plan, opts.delegate.as_deref())?;
    } else {
        match crate::apply::apply_plan_changes(&dir, &plan) {
            Ok(paths) => applied_paths = paths,
            Err(e) => {
                // Bad diff from the brain: reset the branch and let an agent edit the tree.
                let _ = gh::run("git", &["checkout", "--", "."], Some(&dir));
                let _ = gh::run("git", &["clean", "-fd"], Some(&dir));
                applied_by = match delegate_agent(&dir, signal, &plan, opts.delegate.as_deref()) {
                    Ok(tool) => tool,
                    Err(AgentErr::Failed(d)) => {
                        return Err(AgentErr::Failed(format!(
                            "plan apply failed: {e}; delegate failed: {d}"
                        )))
                    }
                    Err(other) => return Err(other),
                };
                plan_apply_error = Some(e);
            }
        }
    }
    check_kill()?;
    let mut gates = gate::run_gates(&dir, true);
    for cmd in &plan.test_commands {
        gates.push(gate::run_command_line(&dir, cmd));
    }
    let gates_ok = gate::all_ok(&gates);
    if !gates_ok {
        let failed: Vec<String> = gates
            .iter()
            .filter(|g| !g.ok)
            .map(|g| format!("{}: {}", g.name, g.output.chars().take(300).collect::<String>()))
            .collect();
        let attempts = attempts_of(&load_agent_state(), &key) + 1;
        let max = max_attempts();
        let status = if attempts >= max { "needs-human" } else { "failed" };
        save_record(
            &key,
            json!({"status": status, "issue": number, "branch": branch, "plan": plan.id,
                   "error": "gates failed", "gates": failed, "attempts": attempts, "at": now()}),
        );
        notify_failure(
            repo,
            number,
            "gates failed (fmt/clippy/test/doc)",
            attempts,
            opts.apply,
            attempts >= max,
        );
        return Ok(json!({
            "title": signal.title,
            "status": status,
            "plan": plan.id,
            "branch": branch,
            "gates_ok": false,
            "error": "gates failed",
            "attempts": attempts,
            "gates": gates,
        }));
    }
    let changes = gh::run("git", &["status", "--porcelain"], Some(&dir))?;
    if changes.trim().is_empty() {
        return Err(AgentErr::Failed("no changes to commit after gates".into()));
    }
    gh::run("git", &["add", "-A"], Some(&dir))?;
    let kind = branch.split('/').next().unwrap_or("feat");
    let subject = plan.subject(kind);
    let mut body_parts: Vec<String> = Vec::new();
    let commit_body = plan.commit_body();
    if !commit_body.is_empty() {
        body_parts.push(commit_body);
    }
    if !plan.summary.is_empty() {
        body_parts.push(plan.summary.clone());
    }
    for n in plan.notes() {
        body_parts.push(format!("Note ({}): {}", n.path, n.instructions));
    }
    body_parts.push(format!("Closes #{number}"));
    body_parts.push(format!("Plan: {}", plan.id));
    let body_text = body_parts.join("\n\n");
    gh::run(
        "git",
        &[
            "-c",
            "user.name=Hunter",
            "-c",
            "user.email=hunter@local",
            "commit",
            "-s",
            "-m",
            &subject,
            "-m",
            &body_text,
        ],
        Some(&dir),
    )?;
    check_kill()?;
    gh::run("git", &["push", "origin", &branch], Some(&dir))?;
    let (pr_number, pr_url) = match gh::open_pr_for_branch(repo, &branch)? {
        Some((n, url)) => (n, url),
        None => {
            let pr_body = format!(
                "{body_text}\n\nBuilt from community signal #{number} by `community-build agent` plan `{}` (master brain model `{}`).",
                plan.id, plan.model
            );
            let url = gh::create_pr_root(repo, &branch, &subject, &pr_body)?;
            let n = gh::number_from_url(&url)
                .ok_or_else(|| AgentErr::Failed(format!("could not parse PR number from {url}")))?;
            (n, url)
        }
    };
    let pr_ref = pr_number.to_string();
    save_record(
        &key,
        json!({"status": "pr-open", "issue": number, "branch": branch, "plan": plan.id,
               "pr_number": pr_number, "pr": pr_url, "at": now()}),
    );
    let _ = state::log_record("agent", &format!("{key} -> PR {pr_url}"));

    if !opts.merge {
        return Ok(json!({
            "title": signal.title, "status": "pr-open", "plan": plan.id, "branch": branch,
            "pr": pr_url, "pr_number": pr_number, "gates_ok": true, "applied_by": applied_by,
        }));
    }
    let checks = wait_for_checks(repo, &pr_ref, opts.poll_interval_s, opts.ci_timeout_s)?;
    check_kill()?;
    if checks != gh::CheckState::Green {
        let attempts = attempts_of(&load_agent_state(), &key) + 1;
        let max = max_attempts();
        let status = if attempts >= max { "needs-human" } else { "failed" };
        save_record(
            &key,
            json!({"status": status, "issue": number, "branch": branch, "plan": plan.id,
                   "pr_number": pr_number, "pr": pr_url, "error": "CI checks failed",
                   "attempts": attempts, "at": now()}),
        );
        notify_failure(
            repo,
            number,
            &format!("CI checks failed on {pr_url}; leaving the PR open for a human"),
            attempts,
            opts.apply,
            true,
        );
        return Ok(json!({
            "title": signal.title, "status": status, "plan": plan.id, "branch": branch,
            "pr": pr_url, "pr_number": pr_number, "gates_ok": true, "error": "CI checks failed",
            "attempts": attempts,
        }));
    }
    gh::merge_pr(repo, &pr_ref)?;
    let mut merged = false;
    for _ in 0..30 {
        let v = gh::pr_view(repo, &pr_ref)?;
        if v.get("state").and_then(|s| s.as_str()) == Some("MERGED") {
            merged = true;
            break;
        }
        sleep_checking_kill(2)?;
    }
    if !merged {
        return Err(AgentErr::Failed(format!("PR {pr_url} did not reach MERGED state")));
    }
    save_record(
        &key,
        json!({"status": "merged", "issue": number, "branch": branch, "plan": plan.id,
               "pr_number": pr_number, "pr": pr_url, "at": now()}),
    );
    let _ = state::log_record("agent", &format!("{key} merged {pr_url}"));
    let comment = format!("Fixed in {pr_url} (community-build plan `{}`).", plan.id);
    let comment_note = gh::issue_comment(repo, number, &comment).err();
    // Sync the local checkout with the merged main.
    gh::run("git", &["switch", "main"], Some(&dir))?;
    gh::run("git", &["fetch", "origin"], Some(&dir))?;
    gh::run("git", &["pull", "--ff-only"], Some(&dir))?;
    let mut result = json!({
        "title": signal.title, "status": "merged", "plan": plan.id, "branch": branch,
        "pr": pr_url, "pr_number": pr_number, "gates_ok": true, "applied_by": applied_by,
        "applied_paths": applied_paths, "context_bytes": context.len(), "gates": gates,
    });
    if let Some(e) = plan_apply_error {
        result["plan_apply_error"] = json!(e);
    }
    if let Some(e) = comment_note {
        result["issue_comment_error"] = json!(e);
    }
    if !opts.release {
        return Ok(result);
    }
    check_kill()?;
    let bump = match plan.version_bump.as_str() {
        "minor" | "major" | "patch" => plan.version_bump.as_str(),
        _ => "patch",
    };
    let rel_note = format!("Community fix #{number}: {}", plan.title);
    // Credit the people whose work this release carries: the reporter, the PR/fork owner and
    // every commit author in that PR. Best effort - a lookup failure never blocks the release.
    let mut credits: Vec<String> = vec![signal.author.clone()];
    if let Ok(a) = gh::pr_author(repo, &pr_ref) {
        credits.push(a);
    }
    credits.extend(gh::pr_commit_authors(repo, &pr_ref));
    let rel =
        release::apply_in_dir(&dir, bump, Some(&rel_note), &credits).map_err(AgentErr::Failed)?;
    let release_url = wait_for_release(repo, &rel.tag, opts.poll_interval_s, opts.ci_timeout_s)?;
    save_record(
        &key,
        json!({"status": "released", "issue": number, "branch": branch, "plan": plan.id,
               "pr_number": pr_number, "pr": pr_url, "release_tag": rel.tag,
               "release_url": release_url, "at": now()}),
    );
    let _ = state::log_record("agent", &format!("{key} released {}", rel.tag));
    result["status"] = json!("released");
    result["release_tag"] = json!(rel.tag);
    result["version"] = json!(rel.next);
    if let Some(url) = release_url {
        result["release_url"] = json!(url);
    } else {
        result["release_warning"] = json!(format!(
            "release workflow for {} not published within {}s",
            rel.tag, opts.ci_timeout_s
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_switch_env_and_file() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("COMMUNITY_BUILD_HOME", dir.path());
        std::env::remove_var("COMMUNITY_BUILD_KILL");
        assert_eq!(kill_switch_reason(), None);
        std::fs::write(dir.path().join("KILL"), "stop").unwrap();
        assert!(kill_switch_reason().unwrap().contains("KILL"));
        std::fs::remove_file(dir.path().join("KILL")).unwrap();
        std::env::set_var("COMMUNITY_BUILD_KILL", "1");
        assert!(kill_switch_reason().unwrap().contains("COMMUNITY_BUILD_KILL"));
        std::env::set_var("COMMUNITY_BUILD_KILL", "0");
        assert_eq!(kill_switch_reason(), None);
        std::env::remove_var("COMMUNITY_BUILD_KILL");
        std::env::remove_var("COMMUNITY_BUILD_HOME");
    }

    #[test]
    fn processed_issue_skip_logic() {
        let st = json!({"processed": {
            "o/r#1": {"status": "released"},
            "o/r#2": {"status": "pr-open"},
            "o/r#3": {"status": "merged"},
            "o/r#4": {"status": "failed"},
            "o/r#5": {"status": "planned"},
            "o/r#6": {"status": "needs-human"}
        }});
        assert!(issue_already_processed(&st, "o/r#1"));
        assert!(issue_already_processed(&st, "o/r#2"));
        assert!(issue_already_processed(&st, "o/r#3"));
        assert!(!issue_already_processed(&st, "o/r#4"));
        assert!(!issue_already_processed(&st, "o/r#5"));
        assert!(!issue_already_processed(&st, "o/r#99"));
        assert!(issue_already_processed(&st, "o/r#6"));
        assert_eq!(attempts_of(&json!({"processed": {"o/r#4": {"attempts": 2}}}), "o/r#4"), 2);
        assert_eq!(attempts_of(&json!({}), "o/r#4"), 0);
    }

    #[test]
    fn budget_and_attempt_defaults_are_sane() {
        std::env::remove_var("COMMUNITY_BUILD_MAX_ATTEMPTS");
        std::env::remove_var("COMMUNITY_BUILD_MAX_ISSUES");
        assert_eq!(max_attempts(), 3);
        assert_eq!(max_issues_per_pass(), 5);
        std::env::set_var("COMMUNITY_BUILD_MAX_ATTEMPTS", "2");
        std::env::set_var("COMMUNITY_BUILD_MAX_ISSUES", "1");
        assert_eq!(max_attempts(), 2);
        assert_eq!(max_issues_per_pass(), 1);
        std::env::remove_var("COMMUNITY_BUILD_MAX_ATTEMPTS");
        std::env::remove_var("COMMUNITY_BUILD_MAX_ISSUES");
    }

    #[test]
    fn resolves_repos_from_flags_env_or_default() {
        assert_eq!(resolve_repos(&["a/b".into()]), vec!["a/b".to_string()]);
        std::env::set_var("COMMUNITY_BUILD_REPOS", "x/y, z/w");
        assert_eq!(resolve_repos(&[]), vec!["x/y".to_string(), "z/w".to_string()]);
        std::env::remove_var("COMMUNITY_BUILD_REPOS");
        assert_eq!(resolve_repos(&[]), vec![DEFAULT_REPO.to_string()]);
    }

    #[test]
    fn report_exit_codes() {
        let ok = AgentReport {
            apply: true,
            killed: false,
            kill_reason: String::new(),
            results: vec![json!({"status": "released"})],
            forks: vec![],
        };
        assert_eq!(ok.exit_code(), 0);
        assert_eq!(ok.to_json()["status"], "ok");
        let killed = AgentReport {
            apply: true,
            killed: true,
            kill_reason: "KILL".into(),
            results: vec![],
            forks: vec![],
        };
        assert_eq!(killed.exit_code(), 0);
        assert_eq!(killed.to_json()["status"], "killed");
        let failed = AgentReport {
            apply: true,
            killed: false,
            kill_reason: String::new(),
            results: vec![json!({"status": "failed"})],
            forks: vec![],
        };
        assert_eq!(failed.exit_code(), 2);
        assert_eq!(failed.to_json()["status"], "failed");
    }
}
