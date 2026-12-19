//! `community-build` CLI: scan | plan | build | release | status.

use clap::{Parser, Subcommand};
use community_build::state;
use community_build::{brain, gate, gh, plan::Plan, release, signal};
use serde_json::json;
use std::path::{Path, PathBuf};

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
        /// Commit, tag and push
        #[arg(long)]
        apply: bool,
        /// Machine-readable output
        #[arg(long)]
        json: bool,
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
        Cmd::Plan { repo, from_issues, local, note, json } => {
            cmd_plan(&repo, &from_issues, local, note.as_deref(), json)
        }
        Cmd::Build { plan, workdir, apply, dry_run, no_pr, json } => {
            cmd_build(&plan, workdir, apply && !dry_run, no_pr, json)
        }
        Cmd::Release { repo, workdir, bump, note, apply, json } => {
            cmd_release(&repo, workdir, &bump, note.as_deref(), apply, json)
        }
        Cmd::Status { json } => cmd_status(json),
    }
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
    let plan = community_build::plan_change(&cfg, repo, &chosen, numbers, note.unwrap_or(""))?;
    let path = plan.save()?;
    state::log_record("plan", &format!("{} -> {}", plan.id, path.display()))?;
    if json {
        println!("{}", json!({"plan": plan, "path": path.display().to_string()}));
    } else {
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
            println!("  change:  {} [{}] {} bytes", c.path, c.action, c.content.len());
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
    let mut written = Vec::new();
    for c in plan.writable_changes() {
        community_build::safe_join_check(&dir, &c.path)?;
        let target = dir.join(&c.path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        std::fs::write(&target, c.content.as_bytes())
            .map_err(|e| format!("write {}: {e}", target.display()))?;
        written.push(c.path.clone());
    }
    let gates = gate::run_gates(&dir, true);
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
    let kind = plan.branch.split('/').next().unwrap_or("feat");
    let subject = format!("{kind}(community): {}", plan.title);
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
    let dirty = gh::run("git", &["status", "--porcelain"], Some(&dir))?;
    if !dirty.is_empty() {
        return Err(format!(
            "{} has uncommitted changes; commit them before release --apply",
            dir.display()
        ));
    }
    gh::run("git", &["switch", "main"], Some(&dir))?;
    gh::run("git", &["pull", "--ff-only"], Some(&dir))?;
    let new_cargo = release::set_cargo_version(&cargo, &next)?;
    std::fs::write(&cargo_path, new_cargo).map_err(|e| format!("write Cargo.toml: {e}"))?;
    let changelog_path = dir.join("CHANGELOG.md");
    let old = std::fs::read_to_string(&changelog_path).unwrap_or_else(|_| "# Changelog\n".into());
    let notes = format!("### Changed\n\n- {}\n", note.unwrap_or("Community release"));
    let new_cl = release::prepend_changelog(
        &old,
        &next,
        &notes,
        &chrono::Utc::now().format("%Y-%m-%d").to_string(),
    );
    std::fs::write(&changelog_path, new_cl).map_err(|e| format!("write CHANGELOG.md: {e}"))?;
    gh::run("git", &["add", "Cargo.toml", "CHANGELOG.md"], Some(&dir))?;
    gh::run("git", &["commit", "-m", &format!("chore(release): {tag}")], Some(&dir))?;
    gh::run("git", &["push", "origin", "main"], Some(&dir))?;
    gh::run("git", &["tag", "-a", &tag, "-m", &tag], Some(&dir))?;
    gh::run("git", &["push", "origin", &tag], Some(&dir))?;
    state::log_record("release", &format!("{repo} {tag}"))?;
    emit(&report, json, &format!("released {tag} for {repo}"));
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
