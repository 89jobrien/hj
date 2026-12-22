//! Repository discovery, project naming, and `.ctx` path initialization.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, anyhow, bail};
use walkdir::WalkDir;

use crate::sanitize_name;

#[derive(Debug, Clone)]
pub struct RepoContext {
    pub repo_root: PathBuf,
    pub cwd: PathBuf,
    pub base_name: String,
}

#[derive(Debug, Clone)]
pub struct HandoffPaths {
    pub repo_root: PathBuf,
    pub ctx_dir: PathBuf,
    pub handoff_path: PathBuf,
    pub state_path: PathBuf,
    pub rendered_path: PathBuf,
    pub handover_path: PathBuf,
    pub project: String,
    pub base_name: String,
}

#[derive(Debug, Clone)]
pub struct RefreshReport {
    pub ctx_dir: PathBuf,
}

/// Finds the enclosing Git repository and canonicalizes the working directory.
pub fn discover(cwd: &Path) -> Result<RepoContext> {
    let repo_root =
        git_output(cwd, ["rev-parse", "--show-toplevel"]).context("not in a git repository")?;
    let repo_root = PathBuf::from(repo_root.trim());
    let cwd = fs::canonicalize(cwd).context("failed to canonicalize current directory")?;
    let base_name = repo_root
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| anyhow!("repo root has no basename"))?
        .to_string();

    Ok(RepoContext {
        repo_root,
        cwd,
        base_name,
    })
}

impl RepoContext {
    /// Derives a sanitized project name from the nearest supported manifest.
    pub fn project_name(&self) -> Result<String> {
        derive_project_name(&self.cwd, &self.repo_root)
    }

    /// Resolves the managed handoff, state, and rendered document paths.
    ///
    /// Project resolution order: explicit override, an existing repo-level
    /// file, the sole existing per-package file, then the nearest manifest.
    pub fn paths(&self, explicit_project: Option<&str>) -> Result<HandoffPaths> {
        let project = match explicit_project {
            Some(project) => sanitize_name(project),
            None => self.resolve_project_name()?,
        };
        let ctx_dir = self.repo_root.join(".ctx");
        let handoff_path = ctx_dir.join(format!("HANDOFF.{project}.{}.yaml", self.base_name));
        let state_path = ctx_dir.join(format!("HANDOFF.{project}.{}.state.json", self.base_name));
        let rendered_path = ctx_dir.join("HANDOFF.md");
        let handover_path = ctx_dir.join("HANDOVER.md");

        Ok(HandoffPaths {
            repo_root: self.repo_root.clone(),
            ctx_dir,
            handoff_path,
            state_path,
            rendered_path,
            handover_path,
            project,
            base_name: self.base_name.clone(),
        })
    }

    /// Picks the project name for the current repo.
    ///
    /// Existing files win over manifest derivation so every checkout keeps
    /// using the file it already has: the repo-level
    /// `HANDOFF.<repo>.<repo>.yaml` first, then a sole
    /// `HANDOFF.<package>.<repo>.yaml`. New repos fall back to the nearest
    /// manifest name.
    fn resolve_project_name(&self) -> Result<String> {
        let candidates = self.existing_handoff_projects()?;
        let repo_level = sanitize_name(&self.base_name);

        if candidates.iter().any(|project| project == &repo_level) {
            return Ok(repo_level);
        }
        if candidates.len() == 1 {
            return Ok(candidates[0].clone());
        }
        self.project_name()
    }

    /// Project names of the HANDOFF files already present in `.ctx/`,
    /// excluding state files.
    fn existing_handoff_projects(&self) -> Result<Vec<String>> {
        let ctx_dir = self.repo_root.join(".ctx");
        if !ctx_dir.is_dir() {
            return Ok(Vec::new());
        }

        let suffix = format!(".{}.yaml", self.base_name);
        let mut projects = Vec::new();
        for entry in fs::read_dir(&ctx_dir)? {
            let path = entry?.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if !name.starts_with("HANDOFF.") || !name.ends_with(&suffix) {
                continue;
            }
            let project = name
                .strip_prefix("HANDOFF.")
                .and_then(|rest| rest.strip_suffix(&suffix))
                .unwrap_or_default();
            if !project.is_empty() && !project.contains('.') {
                projects.push(project.to_string());
            }
        }
        projects.sort();
        projects.dedup();
        Ok(projects)
    }

    /// Initializes `.ctx` under the repository root.
    ///
    /// Writes only `.ctx/.initialized`: no `.gitignore` management and no
    /// per-package state stubs. Handoff artifacts are non-sensitive by design
    /// and safe to version-control; a state file is written on demand by
    /// `hj handoff` for the project being closed.
    pub fn refresh(&self, force: bool) -> Result<RefreshReport> {
        let ctx_dir = self.repo_root.join(".ctx");
        let token = ctx_dir.join(".initialized");
        if token.exists() && !force {
            return Ok(RefreshReport { ctx_dir });
        }

        fs::create_dir_all(&ctx_dir).context("failed to create .ctx directory")?;
        let today = today(&self.repo_root)?;
        fs::write(&token, format!("{today}\n"))
            .with_context(|| format!("failed to write {}", token.display()))?;

        Ok(RefreshReport { ctx_dir })
    }

    /// Moves a legacy root-level handoff to `target`, preferring `git mv`.
    pub fn migrate_root_handoff(&self, target: &Path) -> Result<Option<PathBuf>> {
        let old = find_root_handoff(&self.repo_root)?;
        let Some(old) = old else {
            return Ok(None);
        };

        let parent = target
            .parent()
            .ok_or_else(|| anyhow!("target handoff has no parent directory"))?;
        fs::create_dir_all(parent)?;

        let status = Command::new("git")
            .arg("-C")
            .arg(&self.repo_root)
            .arg("mv")
            .arg(&old)
            .arg(target)
            .status();

        match status {
            Ok(result) if result.success() => Ok(Some(target.to_path_buf())),
            _ => {
                fs::rename(&old, target).with_context(|| {
                    format!(
                        "failed to move legacy handoff {} -> {}",
                        old.display(),
                        target.display()
                    )
                })?;
                Ok(Some(target.to_path_buf()))
            }
        }
    }
}

/// Returns the current Git branch name for `repo_root`.
pub fn branch_name(repo_root: &Path) -> Result<String> {
    Ok(git_output(repo_root, ["branch", "--show-current"])?
        .trim()
        .to_string())
}

/// Returns the abbreviated commit ID at `HEAD`.
pub fn current_short_head(repo_root: &Path) -> Result<String> {
    Ok(git_output(repo_root, ["rev-parse", "--short", "HEAD"])?
        .trim()
        .to_string())
}

/// Returns the local date in `YYYY-MM-DD` format.
pub fn today(cwd: &Path) -> Result<String> {
    Ok(command_output("date", cwd, ["+%Y-%m-%d"])?
        .trim()
        .to_string())
}

/// Derives a project name from `cwd`, then the repository root, then the directory name.
pub fn derive_project_name(cwd: &Path, repo_root: &Path) -> Result<String> {
    if let Some(name) = manifest_name(cwd)? {
        return Ok(sanitize_name(&name));
    }
    if let Some(name) = manifest_name(repo_root)? {
        return Ok(sanitize_name(&name));
    }

    let name = cwd
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| anyhow!("current directory has no basename"))?;
    Ok(sanitize_name(name))
}

/// Reads a project name from Cargo, Python, Poetry, or Go metadata in `dir`.
pub fn manifest_name(dir: &Path) -> Result<Option<String>> {
    let cargo = dir.join("Cargo.toml");
    if cargo.exists() {
        let contents = fs::read_to_string(&cargo)
            .with_context(|| format!("failed to read {}", cargo.display()))?;
        let manifest: toml::Value = toml::from_str(&contents)
            .with_context(|| format!("failed to parse {}", cargo.display()))?;
        if let Some(name) = manifest
            .get("package")
            .and_then(|value| value.get("name"))
            .and_then(toml::Value::as_str)
        {
            return Ok(Some(name.to_string()));
        }
    }

    let pyproject = dir.join("pyproject.toml");
    if pyproject.exists() {
        let contents = fs::read_to_string(&pyproject)
            .with_context(|| format!("failed to read {}", pyproject.display()))?;
        let manifest: toml::Value = toml::from_str(&contents)
            .with_context(|| format!("failed to parse {}", pyproject.display()))?;
        let project_name = manifest
            .get("project")
            .and_then(|value| value.get("name"))
            .and_then(toml::Value::as_str)
            .or_else(|| {
                manifest
                    .get("tool")
                    .and_then(|value| value.get("poetry"))
                    .and_then(|value| value.get("name"))
                    .and_then(toml::Value::as_str)
            });
        if let Some(name) = project_name {
            return Ok(Some(name.to_string()));
        }
    }

    let go_mod = dir.join("go.mod");
    if go_mod.exists() {
        let contents = fs::read_to_string(&go_mod)
            .with_context(|| format!("failed to read {}", go_mod.display()))?;
        for line in contents.lines() {
            if let Some(module) = line.strip_prefix("module ") {
                let name = module
                    .split('/')
                    .next_back()
                    .unwrap_or(module)
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    return Ok(Some(name));
                }
            }
        }
    }

    Ok(None)
}

/// Recursively collects unique project names from supported manifests.
pub fn scan_package_names(repo_root: &Path) -> Result<Vec<String>> {
    let mut packages = Vec::new();

    for entry in WalkDir::new(repo_root)
        .into_iter()
        .filter_entry(|entry| !is_ignored_dir(entry.path()))
    {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }

        let Some(file_name) = entry.file_name().to_str() else {
            continue;
        };

        let manifest_dir = entry.path().parent().unwrap_or(repo_root);
        let maybe_name = match file_name {
            "Cargo.toml" | "pyproject.toml" | "go.mod" => manifest_name(manifest_dir)?,
            _ => None,
        };

        if let Some(name) = maybe_name {
            let name = sanitize_name(&name);
            if !packages.iter().any(|existing: &String| existing == &name) {
                packages.push(name);
            }
        }
    }

    if packages.is_empty() {
        packages.push(
            repo_root
                .file_name()
                .and_then(OsStr::to_str)
                .map(sanitize_name)
                .ok_or_else(|| anyhow!("repo root has no basename"))?,
        );
    }

    packages.sort();
    Ok(packages)
}

/// Returns the lexicographically first root-level `HANDOFF.*.yaml` file.
pub fn find_root_handoff(repo_root: &Path) -> Result<Option<PathBuf>> {
    let mut matches = Vec::new();
    for entry in fs::read_dir(repo_root)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if name.starts_with("HANDOFF.") && name.ends_with(".yaml") {
            matches.push(path);
        }
    }
    matches.sort();
    Ok(matches.into_iter().next())
}

/// Returns whether traversal should skip the directory at `path`.
pub fn is_ignored_dir(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(OsStr::to_str),
        Some(
            ".git"
                | "target"
                | "vendor"
                | "__pycache__"
                | "worktrees"
                | ".tmp-dogfood"
                | "examples"
        )
    )
}

/// Runs `git` in `cwd` and returns its standard output.
pub fn git_output<I, S>(cwd: &Path, args: I) -> Result<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    command_output("git", cwd, args)
}

fn command_output<I, S>(program: &str, cwd: &Path, args: I) -> Result<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .with_context(|| format!("failed to run {program}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("{program} failed: {}", stderr.trim());
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn parses_package_name_from_cargo_manifest() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"hj-cli\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();

        assert_eq!(
            manifest_name(dir.path()).unwrap().as_deref(),
            Some("hj-cli")
        );
    }

    #[test]
    fn derive_project_name_falls_back_to_dir_basename() {
        let dir = tempfile::tempdir().unwrap();
        let result = derive_project_name(dir.path(), dir.path()).unwrap();
        let expected = dir
            .path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_ascii_lowercase()
            .replace([' ', '/'], "-");
        assert_eq!(result, expected);
    }

    #[test]
    fn find_root_handoff_finds_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("HANDOFF.test.repo.yaml"), "project: test\n").unwrap();
        fs::write(dir.path().join("README.md"), "# hello\n").unwrap();

        let found = find_root_handoff(dir.path()).unwrap();
        assert!(found.is_some());
        let path = found.unwrap();
        assert!(
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("HANDOFF.")
        );
    }

    #[test]
    fn refresh_leaves_gitignore_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let gitignore = dir.path().join(".gitignore");
        fs::write(&gitignore, "target/\n").unwrap();
        let context = RepoContext {
            repo_root: dir.path().to_path_buf(),
            cwd: dir.path().to_path_buf(),
            base_name: "demo".into(),
        };

        context.refresh(true).unwrap();

        assert_eq!(fs::read_to_string(&gitignore).unwrap(), "target/\n");
    }

    #[test]
    fn refresh_creates_no_state_stubs() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["alpha", "beta"] {
            let package = dir.path().join("crates").join(name);
            fs::create_dir_all(&package).unwrap();
            fs::write(
                package.join("Cargo.toml"),
                format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
            )
            .unwrap();
        }
        let context = RepoContext {
            repo_root: dir.path().to_path_buf(),
            cwd: dir.path().to_path_buf(),
            base_name: "demo".into(),
        };

        context.refresh(true).unwrap();

        let ctx = dir.path().join(".ctx");
        let stubs: Vec<String> = fs::read_dir(&ctx)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".state.json"))
            .collect();
        assert!(stubs.is_empty(), "unexpected state stubs: {stubs:?}");
        assert!(ctx.join(".initialized").is_file());
    }

    fn context(root: &Path) -> RepoContext {
        RepoContext {
            repo_root: root.to_path_buf(),
            cwd: root.to_path_buf(),
            base_name: "demo".into(),
        }
    }

    #[test]
    fn paths_prefer_existing_repo_level_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".ctx")).unwrap();
        fs::write(
            dir.path().join(".ctx/HANDOFF.demo.demo.yaml"),
            "project: demo\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(".ctx/HANDOFF.other.demo.yaml"),
            "project: other\n",
        )
        .unwrap();

        let paths = context(dir.path()).paths(None).unwrap();

        assert_eq!(paths.project, "demo");
        assert!(paths.handoff_path.ends_with(".ctx/HANDOFF.demo.demo.yaml"));
    }

    #[test]
    fn paths_use_sole_per_package_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".ctx")).unwrap();
        fs::write(
            dir.path().join(".ctx/HANDOFF.crate-a.demo.yaml"),
            "project: crate-a\n",
        )
        .unwrap();

        let paths = context(dir.path()).paths(None).unwrap();

        assert_eq!(paths.project, "crate-a");
        assert!(
            paths
                .handoff_path
                .ends_with(".ctx/HANDOFF.crate-a.demo.yaml")
        );
    }

    #[test]
    fn paths_ignore_state_files_and_fall_back_to_manifest() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".ctx")).unwrap();
        fs::write(dir.path().join(".ctx/HANDOFF.demo.demo.state.json"), "{}").unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"manifest-name\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();

        let paths = context(dir.path()).paths(None).unwrap();

        assert_eq!(paths.project, "manifest-name");
    }

    #[test]
    fn paths_fall_back_to_manifest_when_multiple_files_ambiguous() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".ctx")).unwrap();
        fs::write(dir.path().join(".ctx/HANDOFF.a.demo.yaml"), "project: a\n").unwrap();
        fs::write(dir.path().join(".ctx/HANDOFF.b.demo.yaml"), "project: b\n").unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();

        let paths = context(dir.path()).paths(None).unwrap();

        assert_eq!(paths.project, "demo");
    }

    #[test]
    fn explicit_project_skips_scan() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".ctx")).unwrap();
        fs::write(
            dir.path().join(".ctx/HANDOFF.demo.demo.yaml"),
            "project: demo\n",
        )
        .unwrap();

        let paths = context(dir.path()).paths(Some("chosen")).unwrap();

        assert_eq!(paths.project, "chosen");
        assert!(
            paths
                .handoff_path
                .ends_with(".ctx/HANDOFF.chosen.demo.yaml")
        );
    }

    #[test]
    fn paths_prefer_repo_level_file_over_manifest() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".ctx")).unwrap();
        fs::write(
            dir.path().join(".ctx/HANDOFF.demo.demo.yaml"),
            "project: demo\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"manifest-name\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();

        let paths = context(dir.path()).paths(None).unwrap();

        assert_eq!(paths.project, "demo");
    }
}
