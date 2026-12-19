//! Version bump arithmetic and release helpers (SemVer per GIT-STANDARD.md).

/// Parse `MAJOR.MINOR.PATCH` (ignores prerelease/build tags).
pub fn parse_version(v: &str) -> Result<(u64, u64, u64), String> {
    let core = v.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(format!("version `{v}` is not MAJOR.MINOR.PATCH"));
    }
    let n = |s: &str| s.parse::<u64>().map_err(|_| format!("version `{v}` has a non-numeric part"));
    Ok((n(parts[0])?, n(parts[1])?, n(parts[2])?))
}

/// Next version for `bump` (`patch`, `minor`, `major`, `none`).
pub fn bump_version(current: &str, bump: &str) -> Result<String, String> {
    let (maj, min, pat) = parse_version(current)?;
    match bump {
        "" | "none" => Ok(format!("{maj}.{min}.{pat}")),
        "patch" => Ok(format!("{maj}.{min}.{}", pat + 1)),
        "minor" => Ok(format!("{maj}.{}.0", min + 1)),
        "major" => Ok(format!("{}.0.0", maj + 1)),
        other => Err(format!("unknown bump `{other}` (use patch, minor, major)")),
    }
}

/// Replace the `version = "x.y.z"` line in a Cargo.toml text.
pub fn set_cargo_version(cargo_toml: &str, version: &str) -> Result<String, String> {
    let mut done = false;
    let mut out = String::new();
    for line in cargo_toml.lines() {
        if !done && line.trim_start().starts_with("version") && line.contains("= \"") {
            let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
            out.push_str(&format!("{indent}version = \"{version}\"\n"));
            done = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !done {
        return Err("no version line in Cargo.toml".into());
    }
    Ok(out)
}

/// Read the version from a Cargo.toml text.
pub fn cargo_version(cargo_toml: &str) -> Option<String> {
    for line in cargo_toml.lines() {
        let t = line.trim();
        if t.starts_with("version") && t.contains("= \"") {
            let v = t.split('"').nth(1)?;
            return Some(v.to_string());
        }
    }
    None
}

/// Prepend a release section to CHANGELOG.md.
pub fn prepend_changelog(existing: &str, version: &str, notes: &str, date: &str) -> String {
    let section = format!("## v{version} — {date}\n\n{notes}\n\n");
    if let Some(pos) = existing.find("\n## ") {
        format!("{}{}{}", &existing[..pos + 1], section, &existing[pos + 1..])
    } else {
        format!("{}\n\n{section}", existing.trim_end()).trim_end().to_string() + "\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bumps_each_part() {
        assert_eq!(bump_version("0.1.0", "patch").unwrap(), "0.1.1");
        assert_eq!(bump_version("0.1.0", "minor").unwrap(), "0.2.0");
        assert_eq!(bump_version("0.1.0", "major").unwrap(), "1.0.0");
        assert_eq!(bump_version("0.1.0", "none").unwrap(), "0.1.0");
        assert_eq!(bump_version("v1.2.3", "patch").unwrap(), "1.2.4");
        assert!(bump_version("0.1", "patch").is_err());
    }

    #[test]
    fn rewrites_cargo_version_once() {
        let src = "[package]\nname = \"x\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\n";
        let out = set_cargo_version(src, "0.2.0").unwrap();
        assert_eq!(cargo_version(&out).unwrap(), "0.2.0");
        assert!(out.contains("serde = \"1\""));
    }

    #[test]
    fn prepends_changelog_section() {
        let old = "# Changelog\n\nIntro.\n\n## v0.1.0 — 2026-01-01\n\n- first\n";
        let new = prepend_changelog(old, "0.1.1", "- fix one", "2026-02-02");
        assert!(new.find("## v0.1.1").unwrap() < new.find("## v0.1.0").unwrap());
        assert!(new.contains("- fix one"));
    }
}

/// Name prefix of a release-notes file's first heading: `# community-build-rs v0.2.0` ->
/// `community-build-rs`.
pub fn release_notes_title(existing: &str) -> Option<String> {
    let first = existing.lines().next()?.trim();
    let rest = first.strip_prefix('#')?.trim();
    let name = rest.split(" v").next().unwrap_or("").trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

/// Prepend a top-level `# <title> vX.Y.Z` section to a release-notes file (newest first). The
/// release workflow publishes this file as the GitHub release body, so credits written here reach
/// the release page too.
pub fn prepend_release_notes(existing: &str, title: &str, version: &str, notes: &str) -> String {
    let head = format!("# {title} v{version}\n\n{}\n", notes.trim_end_matches('\n'));
    if existing.trim().is_empty() {
        return format!("{head}\n");
    }
    format!("{head}\n{}", existing.trim_start())
}

/// Clean contributor handles: `@` stripped, surrounding space dropped, empty or spaced-out
/// entries dropped, order kept, repeats removed (GitHub logins compare case-insensitively).
pub fn clean_contributors(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in list {
        let h = raw.trim().trim_start_matches('@').trim();
        if h.is_empty() || h.contains(char::is_whitespace) {
            continue;
        }
        if out.iter().any(|x| x.eq_ignore_ascii_case(h)) {
            continue;
        }
        out.push(h.to_string());
    }
    out
}

/// `### Thanks` block for a changelog / release section: one `@login` per line, naming the people
/// whose community fork, PR or report the release carries. Empty when nobody is named.
pub fn credits_block(contributors: &[String]) -> String {
    let handles = clean_contributors(contributors);
    if handles.is_empty() {
        return String::new();
    }
    let mut out = String::from("### Thanks\n\n");
    for h in handles {
        out.push_str(&format!("- @{h}\n"));
    }
    out
}

/// Body of a release section: the change note, then the `### Thanks` block when there is one.
pub fn release_notes(note: Option<&str>, contributors: &[String]) -> String {
    let base = format!("### Changed\n\n- {}\n", note.unwrap_or("Community release"));
    let credits = credits_block(contributors);
    if credits.is_empty() {
        base
    } else {
        format!("{base}\n{credits}")
    }
}

/// Replace the `version = "x.y.z"` line of package `pkg` inside a Cargo.lock text.
pub fn set_lock_package_version(lock: &str, pkg: &str, version: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut in_pkg = false;
    let mut done = false;
    for line in lock.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_pkg = false;
        }
        if t == format!("name = \"{pkg}\"") {
            in_pkg = true;
        } else if in_pkg && !done && t.starts_with("version = \"") {
            out.push_str(&format!("version = \"{version}\"\n"));
            done = true;
            in_pkg = false;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !done {
        return Err(format!("package `{pkg}` not found in Cargo.lock"));
    }
    Ok(out)
}

/// What `apply_in_dir` did.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ReleaseOutcome {
    /// Previous version.
    pub current: String,
    /// Released version.
    pub next: String,
    /// Tag pushed.
    pub tag: String,
    /// Local checkout used.
    pub workdir: String,
}

/// Bump, commit, push main, tag and push the tag in an existing clean checkout.
/// Runs `cargo`-free: only Cargo.toml, Cargo.lock, CHANGELOG.md are edited.
pub fn apply_in_dir(
    dir: &std::path::Path,
    bump: &str,
    note: Option<&str>,
    contributors: &[String],
) -> Result<ReleaseOutcome, String> {
    let cargo_path = dir.join("Cargo.toml");
    let cargo = std::fs::read_to_string(&cargo_path)
        .map_err(|e| format!("read {}: {e}", cargo_path.display()))?;
    let _current = cargo_version(&cargo).ok_or("no version in Cargo.toml")?;
    let dirty = crate::gh::run("git", &["status", "--porcelain"], Some(dir))?;
    if !dirty.is_empty() {
        return Err(format!(
            "{} has uncommitted changes; commit them before release",
            dir.display()
        ));
    }
    crate::gh::run("git", &["switch", "main"], Some(dir))?;
    crate::gh::run("git", &["fetch", "origin"], Some(dir))?;
    crate::gh::run("git", &["pull", "--ff-only"], Some(dir))?;
    let cargo = std::fs::read_to_string(&cargo_path)
        .map_err(|e| format!("read {}: {e}", cargo_path.display()))?;
    let current = cargo_version(&cargo).ok_or("no version in Cargo.toml")?;
    let next = bump_version(&current, bump)?;
    let tag = format!("v{next}");
    let new_cargo = set_cargo_version(&cargo, &next)?;
    std::fs::write(&cargo_path, new_cargo).map_err(|e| format!("write Cargo.toml: {e}"))?;
    let lock_path = dir.join("Cargo.lock");
    let pkg_name = cargo
        .lines()
        .find_map(|l| l.trim().strip_prefix("name = \"").and_then(|r| r.split('"').next()))
        .unwrap_or("")
        .to_string();
    if !pkg_name.is_empty() && lock_path.is_file() {
        let lock = std::fs::read_to_string(&lock_path).unwrap_or_default();
        let new_lock = set_lock_package_version(&lock, &pkg_name, &next)?;
        std::fs::write(&lock_path, new_lock).map_err(|e| format!("write Cargo.lock: {e}"))?;
    }
    let changelog_path = dir.join("CHANGELOG.md");
    let old = std::fs::read_to_string(&changelog_path).unwrap_or_else(|_| "# Changelog\n".into());
    let notes = release_notes(note, contributors);
    let date = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let new_cl = prepend_changelog(&old, &next, &notes, &date);
    std::fs::write(&changelog_path, new_cl).map_err(|e| format!("write CHANGELOG.md: {e}"))?;
    let mut staged: Vec<String> =
        vec!["Cargo.toml".into(), "Cargo.lock".into(), "CHANGELOG.md".into()];
    // RELEASE_NOTES.md is the file the release workflow publishes as the GitHub release body, so
    // the same section (credits included) goes there when the repo keeps one.
    let rn_path = dir.join("RELEASE_NOTES.md");
    if rn_path.is_file() {
        let old_rn = std::fs::read_to_string(&rn_path).unwrap_or_default();
        let title = release_notes_title(&old_rn).unwrap_or_else(|| pkg_name.clone());
        let new_rn = prepend_release_notes(&old_rn, &title, &next, &notes);
        std::fs::write(&rn_path, new_rn).map_err(|e| format!("write RELEASE_NOTES.md: {e}"))?;
        staged.push("RELEASE_NOTES.md".into());
    }
    let mut add_args: Vec<&str> = vec!["add"];
    add_args.extend(staged.iter().map(String::as_str));
    crate::gh::run("git", &add_args, Some(dir))?;
    crate::gh::run(
        "git",
        &[
            "-c",
            "user.name=Hunter",
            "-c",
            "user.email=hunter@local",
            "commit",
            "-s",
            "-m",
            &format!("chore(release): {tag}"),
        ],
        Some(dir),
    )?;
    crate::gh::run("git", &["push", "origin", "main"], Some(dir))?;
    crate::gh::run(
        "git",
        &["-c", "user.name=Hunter", "-c", "user.email=hunter@local", "tag", "-a", &tag, "-m", &tag],
        Some(dir),
    )?;
    crate::gh::run("git", &["push", "origin", &tag], Some(dir))?;
    Ok(ReleaseOutcome { current, next, tag, workdir: dir.display().to_string() })
}

#[cfg(test)]
mod apply_tests {
    use super::*;

    #[test]
    fn updates_lock_package_version_only_for_root_package() {
        let lock = "version = 4\n\n[[package]]\nname = \"foo\"\nversion = \"0.1.0\"\nsource = \"registry\"\n\n[[package]]\nname = \"bar\"\nversion = \"9.9.9\"\n";
        let out = set_lock_package_version(lock, "foo", "0.1.1").unwrap();
        assert!(out.contains("name = \"foo\"\nversion = \"0.1.1\""));
        assert!(out.contains("name = \"bar\"\nversion = \"9.9.9\""));
        assert!(set_lock_package_version(lock, "missing", "1.0.0").is_err());
    }
}

#[cfg(test)]
mod credit_tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn thanks_block_names_each_contributor_once() {
        let block = credits_block(&v(&["@alice", "bob", "ALICE", "  @carol  ", "", "not a login"]));
        assert_eq!(block, "### Thanks\n\n- @alice\n- @bob\n- @carol\n");
    }

    #[test]
    fn no_contributors_leaves_the_note_alone() {
        let note = release_notes(Some("Community fix #7: crash on start"), &[]);
        assert_eq!(note, "### Changed\n\n- Community fix #7: crash on start\n");
        assert!(!note.contains("### Thanks"));
    }

    #[test]
    fn fork_author_is_credited_in_the_release_section() {
        let notes = release_notes(Some("Community fix #7: crash on start"), &v(&["forkbuilder"]));
        assert!(notes.starts_with("### Changed"));
        assert!(notes.ends_with("### Thanks\n\n- @forkbuilder\n"));
    }

    #[test]
    fn release_notes_file_gets_the_same_section_on_top() {
        let old = "# community-build-rs v0.2.0\n\n- old thing\n";
        assert_eq!(release_notes_title(old).as_deref(), Some("community-build-rs"));
        let notes = release_notes(Some("Community fix #7: crash on start"), &v(&["forkbuilder"]));
        let new = prepend_release_notes(old, "community-build-rs", "0.2.1", &notes);
        assert!(new.starts_with("# community-build-rs v0.2.1\n\n### Changed\n"));
        assert!(new.contains("- @forkbuilder"));
        assert!(new.find("v0.2.1").unwrap() < new.find("v0.2.0").unwrap());
        assert!(new.contains("- old thing"));
    }
}
