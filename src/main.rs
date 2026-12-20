//! `community-build` CLI: scan | plan | build | release | status.

use clap::{Parser, Subcommand};
use community_build::state;
use community_build::{agent, brain, gate, gh, plan::Plan, release, signal};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Parser, Debug)]
#[command(
    name = "community-build",
    version,
    about = "Community release loop: issues and build requests -> master brain plan -> branch -> gates -> PR -> release"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Collect community signals: open GitHub issues and local errfix reports
    Scan {
        /// Repo as OWNER/NAME (repeatable)
        #[arg(long)]
        repo: Vec<String>,
        /// Only read local errfix reports (no GitHub call)
        #[arg(long)]
        local_only: bool,
        /// Maximum issues per repo
        #[arg(long, default_value_t = 100)]
        limit: u32,
        /// Machine-readable output
        #[arg(long)]
        json: bool,
    },
    /// Ask the master brain for a plan from selected issues
    Plan {
        /// Repo as OWNER/NAME
        #[arg(long)]
        repo: String,
        /// Comma-separated issue numbers; empty = every open issue
        #[arg(long, value_delimiter = ',')]
        from_issues: Vec<u64>,
        /// Local checkout used to gather the context pack (default derived from repo name)
        #[arg(long)]
        workdir: Option<PathBuf>,
        /// Also include local errfix reports
        #[arg(long)]
        local: bool,
        /// Extra direction for the master brain
        #[arg(long)]
        note: Option<String>,
        /// Machine-readable output
        #[arg(long)]
        json: bool,
    },
    /// Apply a plan on a branch, run the gates, open a PR (dry-run unless --apply)
    Build {
        /// Plan id or path to a plan JSON file
        #[arg(long)]
        plan: String,
        /// Local checkout to work in (default: ~/projects/community-build-rs for this repo)
        #[arg(long)]
        workdir: Option<PathBuf>,
        /// Write files, commit, push and open the PR
        #[arg(long)]
        apply: bool,
        /// Print what would happen and change nothing
        #[arg(long)]
        dry_run: bool,
        /// Apply locally but do not push or open a PR
        #[arg(long)]
        no_pr: bool,
        /// Machine-readable output
        #[arg(long)]
        json: bool,
    },
    /// Bump the version, changelog, tag and push (dry-run unless --apply)
    Release {
        /// Repo as OWNER/NAME
        #[arg(long)]
        repo: String,
        /// Local checkout (default derived from repo name)
        #[arg(long)]
        workdir: Option<PathBuf>,
        /// patch | minor | major
        #[arg(long, default_value = "patch")]
        bump: String,
        /// Summary line for the changelog
        #[arg(long)]
        note: Option<String>,
        /// GitHub login to thank in the changelog section (repeatable; credit a community fork)
        #[arg(long)]
        credit: Vec<String>,
        /// Commit, tag and push
        #[arg(long)]
        apply: bool,
        /// Machine-readable output
        #[arg(long)]
        json: bool,
    },
    /// Autonomous loop: labelled issues -> master brain plan -> fix -> gates -> PR -> CI -> merge -> release
    Agent {
        /// Repo as OWNER/NAME (repeatable; default $COMMUNITY_BUILD_REPOS or Lobotomy-Labs/community-build-rs)
        #[arg(long)]
        repo: Vec<String>,
        /// Local checkout (single-repo runs; default ~/projects/<repo-name>)
        #[arg(long)]
        workdir: Option<PathBuf>,
        /// Perform branch/commit/push/PR/merge/release writes (dry-run by default)
        #[arg(long)]
        apply: bool,
        /// Run exactly one pass (the default; accepted for explicit systemd/CI use)
        #[arg(long)]
        once: bool,
        /// Keep running passes every --interval seconds until the kill switch trips
        #[arg(long)]
        watch: bool,
        /// Seconds between passes in --watch and between CI polls
        #[arg(long, default_value_t = 30)]
        interval: u64,
        /// Seconds to wait for CI checks and the published release
        #[arg(long, default_value_t = 900)]
        ci_timeout: u64,
        /// Extra direction for the master brain
        #[arg(long)]
        note: Option<String>,
        /// Delegation when the plan has no writable changes: auto | claude | codex | lobotomy | local
        #[arg(long)]
        delegate: Option<String>,
        /// Machine-readable output
        #[arg(long)]
        json: bool,
    },
    /// Install the systemd user service + timer for `community-build agent --apply`
    #[command(name = "install-systemd")]
    InstallSystemd {
        /// Enable and start the timer after installing (`systemctl --user enable --now`)
        #[arg(long)]
        enable: bool,
        /// Target systemd user unit directory (default ~/.config/systemd/user)
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Show state, saved plans and recent actions
    Status {
        #[arg(long)]
        json: bool,
    },
}

fn main() {
    let cli = Cli::parse();
    let code = match run(cli) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("community-build: {e}");
            1
        }
    };
    std::process::exit(code);
}

fn run(cli: Cli) -> Result<i32, String> {
    match cli.cmd {
        Cmd::Scan { repo, local_only, limit, json } => cmd_scan(&repo, local_only, limit, json),
        Cmd::Plan { repo, from_issues, workdir, local, note, json } => {
            cmd_plan(&repo, &from_issues, workdir, local, note.as_deref(), json)
        }
        Cmd::Build { plan, workdir, apply, dry_run, no_pr, json } => {
            cmd_build(&plan, workdir, apply && !dry_run, no_pr, json)
        }
        Cmd::Release { repo, workdir, bump, note, credit, apply, json } => {
            cmd_release(&repo, workdir, &bump, note.as_deref(), &credit, apply, json)
        }
        Cmd::Agent {
            repo,
            workdir,
            apply,
            once,
            watch,
            interval,
            ci_timeout,
            note,
            delegate,
            json,
        } => {
            cmd_agent(repo, workdir, apply, once, watch, interval, ci_timeout, note, delegate, json)
        }
        Cmd::InstallSystemd { enable, dir } => cmd_install_systemd(enable, dir),
        Cmd::Status { json } => cmd_status(json),
    }
}

fn emit_agent(report: &agent::AgentReport, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report.to_json()).unwrap_or_else(|_| "{}".into())
        );
        return;
    }
    if report.killed {
        println!("community-build agent: killed — {}", report.kill_reason);
    }
    if report.results.is_empty() && !report.killed {
        println!("community-build agent: no eligible issues");
    }
    for r in &report.results {
        let repo = r.get("repo").and_then(|v| v.as_str()).unwrap_or("");
        let issue = r.get("issue").and_then(|v| v.as_u64());
        let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let title = r.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let label = match issue {
            Some(n) => format!("{repo}#{n}"),
            None => repo.to_string(),
        };
        println!("  {status:<9} {label} {title}");
        for key in ["plan", "branch", "pr", "release_tag", "release_url", "error", "message"] {
            if let Some(v) = r.get(key).and_then(|v| v.as_str()) {
                if !v.is_empty() {
                    println!("            {key}: {v}");
                }
            }
        }
    }
    if !report.forks.is_empty() {
        println!("fork work not yet merged (nothing is merged or posted):");
    }
    for f in &report.forks {
        let get = |k: &str| f.get(k).and_then(|v| v.as_str()).unwrap_or("");
        let who = if get("fork").is_empty() { get("repo") } else { get("fork") };
        let ahead = f.get("ahead").and_then(|v| v.as_u64()).unwrap_or(0);
        println!("  {:<11} {who} {} (+{ahead}) {}", get("status"), get("branch"), get("pr"));
        println!("              next: {}", get("next"));
    }
}

#[allow(clippy::too_many_arguments)]
fn cmd_agent(
    repo: Vec<String>,
    workdir: Option<PathBuf>,
    apply: bool,
    once: bool,
    watch: bool,
    interval: u64,
    ci_timeout: u64,
    note: Option<String>,
    delegate: Option<String>,
    json: bool,
) -> Result<i32, String> {
    let opts = agent::AgentOptions {
        repos: repo,
        workdir,
        apply,
        merge: apply,
        release: apply,
        ci_timeout_s: ci_timeout,
        poll_interval_s: interval.clamp(1, 30),
        note,
        delegate,
    };
    if watch && !once {
        loop {
            if let Some(reason) = agent::kill_switch_reason() {
                println!("community-build agent: killed — {reason}");
                return Ok(0);
            }
            let report = agent::run(&opts)?;
            emit_agent(&report, json);
            if report.killed {
                return Ok(0);
            }
            if let Err(agent::AgentErr::Killed(reason)) =
                agent::sleep_checking_kill(interval.max(1))
            {
                println!("community-build agent: killed — {reason}");
                return Ok(0);
            }
        }
    }
    if let Some(reason) = agent::kill_switch_reason() {
        let report = agent::AgentReport {
            apply,
            killed: true,
            kill_reason: reason,
            results: Vec::new(),
            forks: Vec::new(),
        };
        emit_agent(&report, json);
        return Ok(0);
    }
    let report = agent::run(&opts)?;
    emit_agent(&report, json);
    Ok(report.exit_code())
}

const AGENT_SERVICE: &str = include_str!("../deploy/community-build-agent.service");
const AGENT_TIMER: &str = include_str!("../deploy/community-build-agent.timer");

fn cmd_install_systemd(enable: bool, dir: Option<PathBuf>) -> Result<i32, String> {
    let base = dir.unwrap_or_else(|| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Path::new(&home).join(".config"))
            .join("systemd")
            .join("user")
    });
    std::fs::create_dir_all(&base).map_err(|e| format!("create {}: {e}", base.display()))?;
    let service = base.join("community-build-agent.service");
    let timer = base.join("community-build-agent.timer");
    std::fs::write(&service, AGENT_SERVICE)
        .map_err(|e| format!("write {}: {e}", service.display()))?;
    std::fs::write(&timer, AGENT_TIMER).map_err(|e| format!("write {}: {e}", timer.display()))?;
    println!("installed {}", service.display());
    println!("installed {}", timer.display());
    let _ = Command::new("systemctl").args(["--user", "daemon-reload"]).status();
    if enable {
        let out = Command::new("systemctl")
            .args(["--user", "enable", "--now", "community-build-agent.timer"])
            .output()
            .map_err(|e| format!("systemctl --user enable: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "systemctl --user enable failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        println!("enabled and started community-build-agent.timer");
    } else {
        println!("enable with: systemctl --user enable --now community-build-agent.timer");
    }
    Ok(0)
}

fn cmd_scan(repos: &[String], local_only: bool, limit: u32, json: bool) -> Result<i32, String> {
    let mut signals = signal::scan_errfix()?;
    if !local_only {
        if repos.is_empty() {
            return Err("scan needs at least one --repo OWNER/NAME (or --local-only)".into());
        }
        for r in repos {
            let mut got = gh::list_issues(r, limit)?;
            signals.append(&mut got);
        }
    }
    signal::sort_signals(&mut signals);
    let dir = state::ensure()?;
    let text = serde_json::to_string_pretty(&signals).map_err(|e| e.to_string())?;
    state::write_atomic(&dir.join("signals.json"), text.as_bytes())?;
    state::log_record("scan", &format!("{} signal(s)", signals.len()))?;
    if json {
        println!("{}", json!({"signals": signals, "count": signals.len()}));
    } else {
        println!("{} signal(s)", signals.len());
        for s in &signals {
            println!("  {:<7} {}", s.source, s.label());
        }
    }
    Ok(0)
}

fn cmd_plan(
    repo: &str,
    numbers: &[u64],
    workdir: Option<PathBuf>,
    local: bool,
    note: Option<&str>,
    json: bool,
) -> Result<i32, String> {
    let mut all = gh::list_issues(repo, 100)?;
    if local {
        all.append(&mut signal::scan_errfix()?);
    }
    let chosen: Vec<signal::Signal> =
        if numbers.is_empty() { all.clone() } else { gh::select_issues(&all, numbers)? };
    if chosen.is_empty() {
        return Err(format!("no open issues in {repo} to plan from"));
    }
    let cfg = brain::BrainConfig::from_env()?;
    let dir = workdir.unwrap_or_else(|| default_workdir(repo));
    let context = community_build::context::collect_context(repo, &dir, &chosen);
    let referenced = community_build::context::referenced_files(&dir, &chosen);
    let plan = community_build::plan_change_with_context(
        &cfg,
        repo,
        &chosen,
        numbers,
        note.unwrap_or(""),
        &context,
    )?;
    let path = plan.save()?;
    state::log_record("plan", &format!("{} -> {}", plan.id, path.display()))?;
    if json {
        println!(
            "{}",
            json!({
                "plan": plan,
                "path": path.display().to_string(),
                "context_bytes": context.len(),
                "context_referenced_files": referenced,
            })
        );
    } else {
        println!(
            "  context: {} bytes · referenced files: {}",
            context.len(),
            if referenced.is_empty() { "(none)".to_string() } else { referenced.join(", ") }
        );
        println!("plan {}  {}", plan.id, plan.title);
        if !plan.summary.is_empty() {
            println!("  summary: {}", plan.summary);
        }
        println!("  branch:  {}", plan.branch);
        println!(
            "  bump:    {}",
            if plan.version_bump.is_empty() { "none" } else { &plan.version_bump }
        );
        println!("  saved:   {}", path.display());
        for c in &plan.changes {
            println!(
                "  change:  {} [{}] content={} bytes patch={} bytes",
                c.path,
                c.action,
                c.content.len(),
                c.patch.len()
            );
        }
        if !plan.commit_message.is_empty() {
            println!("  commit:  {}", plan.commit_message.lines().next().unwrap_or(""));
        }
        if !plan.test_commands.is_empty() {
            println!("  tests:   {}", plan.test_commands.join(" · "));
        }
        for n in &plan.notes() {
            println!("  note:    {} {}", n.path, n.instructions);
        }
    }
    Ok(0)
}

/// Resolve the local checkout for a repo slug (`OWNER/NAME`).
pub fn default_workdir(repo: &str) -> PathBuf {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    std::path::Path::new(&home).join("projects").join(name)
}

fn cmd_build(
    plan_ref: &str,
    workdir: Option<PathBuf>,
    apply: bool,
    no_pr: bool,
    json: bool,
) -> Result<i32, String> {
    let plan = Plan::load(plan_ref)?;
    let gate_req = community_build::rattle_wire::request_from_plan(&plan, apply);
    let decided = community_build::rattle_integration::decide(&gate_req);
    let dir = workdir.unwrap_or_else(|| default_workdir(&plan.repo));
    if !dir.join(".git").exists() {
        return Err(format!("{} is not a git checkout (use --workdir)", dir.display()));
    }
    let dirty = gh::run("git", &["status", "--porcelain"], Some(&dir))?;
    if !dirty.is_empty() && apply {
        return Err(format!(
            "{} has uncommitted changes; commit or stash them before --apply",
            dir.display()
        ));
    }
    let subject = match &decided {
        community_build::rattle_integration::GateOutcome::Refused(code)
            if code == "no_writable" =>
        {
            return Err("plan has no writable changes (notes only); nothing to commit".into());
        }
        community_build::rattle_integration::GateOutcome::Refused(code) => {
            return Err(format!("plan gate refused the plan: {code}"));
        }
        community_build::rattle_integration::GateOutcome::Go(decision) => decision.subject.clone(),
    };
    let mut report = json!({
        "plan": plan.id,
        "repo": plan.repo,
        "workdir": dir.display().to_string(),
        "branch": plan.branch,
        "apply": apply,
        "writes": plan.writable_changes().iter().map(|c| c.path.clone()).collect::<Vec<_>>(),
        "notes": plan.notes().iter().map(|c| c.path.clone()).collect::<Vec<_>>(),
    });
    if !apply {
        report["would_run"] = json!([
            format!("git -C {} checkout -b {}", dir.display(), plan.branch),
            "cargo fmt --all -- --check",
            "cargo clippy --locked --all-targets -- -D warnings",
            "cargo test --locked",
            format!("git push -u origin {}", plan.branch),
        ]);
        report["dry_run"] = json!(true);
        emit(&report, json, &format!("dry-run: plan {} on branch {}", plan.id, plan.branch));
        return Ok(0);
    }
    // Branch, write, gate, commit, push, PR.
    let base = gh::run("git", &["rev-parse", "--abbrev-ref", "HEAD"], Some(&dir))?;
    if base != "main" {
        return Err(format!("{} is on `{base}`, not main; switch to main first", dir.display()));
    }
    gh::run("git", &["checkout", "-b", &plan.branch], Some(&dir))?;
    let written = community_build::apply::apply_plan_changes(&dir, &plan)?;
    let mut gates = gate::run_gates(&dir, true);
    for cmd in &plan.test_commands {
        gates.push(gate::run_command_line(&dir, cmd));
    }
    report["gates"] = json!(gates);
    let ok = gate::all_ok(&gates);
    report["gates_ok"] = json!(ok);
    if !ok {
        state::log_record("build", &format!("{} gates failed on {}", plan.id, plan.branch))?;
        emit(
            &report,
            json,
            &format!("gates failed for plan {} (branch {} left in place)", plan.id, plan.branch),
        );
        return Ok(2);
    }
    let mut add: Vec<&str> = vec!["add"];
    for w in &written {
        add.push(w);
    }
    if written.is_empty() {
        return Err("plan has no writable changes (notes only); nothing to commit".into());
    }
    gh::run("git", &add, Some(&dir))?;
    let refs = if plan.issues.is_empty() {
        String::new()
    } else {
        format!(
            "\n\nRefs: {}",
            plan.issues.iter().map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ")
        )
    };
    let body = format!("{}{refs}\n\nPlan: {}", plan.summary, plan.id);
    gh::run("git", &["commit", "-m", &subject, "-m", body.trim_start_matches('\n')], Some(&dir))?;
    report["commit"] = json!(subject);
    if no_pr {
        report["pushed"] = json!(false);
        emit(&report, json, &format!("committed on {} (no push: --no-pr)", plan.branch));
        return Ok(0);
    }
    gh::run("git", &["push", "-u", "origin", &plan.branch], Some(&dir))?;
    let pr_body = format!(
        "{}\n\nBuilt from community signals by `community-build` plan `{}` (master brain model `{}`).\n\n{}",
        plan.summary,
        plan.id,
        plan.model,
        refs.trim()
    );
    let url = gh::create_pr(&plan.repo, &plan.branch, &plan.title, pr_body.trim())?;
    report["pr"] = json!(url);
    state::log_record("build", &format!("{} -> {}", plan.id, url))?;
    emit(&report, json, &format!("opened PR {url}"));
    Ok(0)
}

fn cmd_release(
    repo: &str,
    workdir: Option<PathBuf>,
    bump: &str,
    note: Option<&str>,
    credit: &[String],
    apply: bool,
    json: bool,
) -> Result<i32, String> {
    let dir = workdir.unwrap_or_else(|| default_workdir(repo));
    let cargo_path = dir.join("Cargo.toml");
    let cargo = std::fs::read_to_string(&cargo_path)
        .map_err(|e| format!("read {}: {e}", cargo_path.display()))?;
    let current = release::cargo_version(&cargo).ok_or("no version in Cargo.toml")?;
    let next = release::bump_version(&current, bump)?;
    let tag = format!("v{next}");
    let mut report =
        json!({"repo": repo, "current": current, "next": next, "tag": tag, "apply": apply});
    if !apply {
        report["would_run"] = json!([
            format!("edit {} -> version \"{next}\"", cargo_path.display()),
            format!("prepend CHANGELOG.md section v{next}"),
            format!("git commit -m \"chore(release): {tag}\""),
            "git push origin main",
            format!("git tag -a {tag} -m \"{tag}\" && git push origin {tag}")
        ]);
        emit(&report, json, &format!("dry-run: {current} -> {next} (tag {tag})"));
        return Ok(0);
    }
    let outcome = release::apply_in_dir(&dir, bump, note, credit)?;
    report["current"] = json!(outcome.current);
    report["next"] = json!(outcome.next);
    report["tag"] = json!(outcome.tag);
    state::log_record("release", &format!("{repo} {}", outcome.tag))?;
    emit(&report, json, &format!("released {} for {repo}", outcome.tag));
    Ok(0)
}

fn cmd_status(json: bool) -> Result<i32, String> {
    let dir = state::ensure()?;
    let state_text =
        std::fs::read_to_string(dir.join("state.json")).unwrap_or_else(|_| "{}".into());
    let state: serde_json::Value = serde_json::from_str(&state_text).unwrap_or_else(|_| json!({}));
    let mut plans = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir.join("plans")) {
        for e in rd.flatten() {
            if e.path().extension().and_then(|s| s.to_str()) == Some("json") {
                plans.push(e.path().display().to_string());
            }
        }
    }
    plans.sort();
    let out = json!({"home": dir.display().to_string(), "plans": plans, "state": state});
    if json {
        println!("{out}");
    } else {
        println!("state: {}", dir.display());
        println!("plans: {}", plans.len());
        if let Some(recs) = state.get("records").and_then(|v| v.as_array()) {
            for r in recs.iter().rev().take(10) {
                println!(
                    "  {} {:<8} {}",
                    r.get("time").and_then(|v| v.as_str()).unwrap_or(""),
                    r.get("kind").and_then(|v| v.as_str()).unwrap_or(""),
                    r.get("detail").and_then(|v| v.as_str()).unwrap_or("")
                );
            }
        }
    }
    Ok(0)
}

fn emit(report: &serde_json::Value, json: bool, line: &str) {
    if json {
        println!("{report}");
    } else {
        println!("{line}");
    }
}

#[allow(dead_code)]
fn _unused(_p: &Path) {}
