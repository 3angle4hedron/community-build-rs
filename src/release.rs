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
    let notes = format!("### Changed\n\n- {}\n", note.unwrap_or("Community release"));
    let new_cl =
        prepend_changelog(&old, &next, &notes, &chrono::Utc::now().format("%Y-%m-%d").to_string());
    std::fs::write(&changelog_path, new_cl).map_err(|e| format!("write CHANGELOG.md: {e}"))?;
    crate::gh::run("git", &["add", "Cargo.toml", "Cargo.lock", "CHANGELOG.md"], Some(dir))?;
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
