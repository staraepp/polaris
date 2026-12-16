//! Git worktrees: a second checkout of a project on its own branch, so an agent can work without
//! touching the folder you are in. After the Electron app's `GitWorkflowService`.
//!
//! They live under `<home>/worktrees/<project folder>-<hash>/<name>`, never inside the project.
//! Removing one leaves its branch alone: it may hold the only copy of the work.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = crate::platform::cmd("git").arg("-C").arg(dir).args(args).env("GIT_TERMINAL_PROMPT", "0").output().context("could not run git")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("{}", err.lines().find(|l| !l.trim().is_empty()).unwrap_or("git failed").trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// A name usable in a branch and a folder: lowercase words joined by dashes.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let s = out.trim_end_matches('-');
    s.chars().take(40).collect::<String>().trim_end_matches('-').to_owned()
}

fn branch_exists(repo: &Path, branch: &str) -> bool {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok()
}

/// The branch checked out in `repo`, if it is on one.
pub fn current_branch(repo: &Path) -> Option<String> {
    git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]).ok().filter(|b| b != "HEAD")
}

/// A folder name for a project: its own name and a short hash of its path, so two projects with the
/// same name do not share a folder.
fn project_folder(repo: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    repo.hash(&mut h);
    let name = repo.file_name().map(|n| slug(&n.to_string_lossy())).filter(|n| !n.is_empty()).unwrap_or_else(|| "project".into());
    format!("{name}-{:06x}", h.finish() & 0xff_ffff)
}

/// Makes a worktree of `repo` on a new branch `polaris/<name>`, starting from `base` (the current
/// HEAD when none), under `root`.
pub fn create(repo: &Path, root: &Path, name: &str, base: Option<&str>) -> Result<Worktree> {
    let slug = Some(slug(name)).filter(|s| !s.is_empty()).unwrap_or_else(|| "work".into());
    let mut branch = format!("polaris/{slug}");
    let mut n = 1;
    let parent = root.join(project_folder(repo));
    let mut path = parent.join(&slug);
    while branch_exists(repo, &branch) || path.exists() {
        n += 1;
        branch = format!("polaris/{slug}-{n}");
        path = parent.join(format!("{slug}-{n}"));
    }
    std::fs::create_dir_all(&parent).context("could not make the worktrees folder")?;
    let mut args = vec!["worktree", "add", "-b", &branch];
    let path_str = path.to_string_lossy().into_owned();
    args.push(&path_str);
    if let Some(base) = base.filter(|b| !b.trim().is_empty()) {
        args.push(base);
    }
    git(repo, &args)?;
    Ok(Worktree { path, branch })
}

/// Takes a worktree away. Refuses when it has uncommitted work unless `force`. The branch stays.
pub fn remove(repo: &Path, path: &Path, force: bool) -> Result<()> {
    if !force && dirty(path) {
        bail!("This worktree has uncommitted changes. Commit or discard them first.");
    }
    let p = path.to_string_lossy().into_owned();
    if force {
        git(repo, &["worktree", "remove", "--force", &p])?;
    } else {
        git(repo, &["worktree", "remove", &p])?;
    }
    Ok(())
}

/// Whether a worktree has uncommitted changes (including new files).
pub fn dirty(path: &Path) -> bool {
    git(path, &["status", "--porcelain"]).map(|s| !s.is_empty()).unwrap_or(false)
}

/// Commits made on the worktree's branch since it left `base`.
pub fn ahead(path: &Path, base: &str) -> usize {
    git(path, &["rev-list", "--count", &format!("{base}..HEAD")]).ok().and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// The worktrees of a repo, the main checkout first.
pub fn list(repo: &Path) -> Vec<Worktree> {
    let Ok(text) = git(repo, &["worktree", "list", "--porcelain"]) else { return vec![] };
    parse_list(&text)
}

fn parse_list(text: &str) -> Vec<Worktree> {
    let mut out = vec![];
    let (mut path, mut branch): (Option<PathBuf>, Option<String>) = (None, None);
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if let Some(path) = path.take() {
                out.push(Worktree { path, branch: branch.take().unwrap_or_else(|| "(detached)".into()) });
            }
            branch = None;
        } else if let Some(p) = line.strip_prefix("worktree ") {
            path = Some(PathBuf::from(p));
        } else if let Some(b) = line.strip_prefix("branch ") {
            branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("polaris-wt-{}", crate::model::new_id("r")));
        fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| assert!(crate::platform::cmd("git").arg("-C").arg(&dir).args(args).output().unwrap().status.success(), "{args:?}");
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "t@example.com"]);
        run(&["config", "user.name", "T"]);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "first"]);
        dir
    }

    #[test]
    fn names_become_slugs() {
        assert_eq!(slug("Fix the Login Bug!"), "fix-the-login-bug");
        assert_eq!(slug("  --a__b--  "), "a-b");
        assert_eq!(slug("日本語"), "");
        assert!(slug(&"x".repeat(100)).len() <= 40);
    }

    #[test]
    fn a_worktree_is_its_own_checkout_on_its_own_branch() {
        let repo = repo();
        let root = std::env::temp_dir().join(format!("polaris-wt-root-{}", crate::model::new_id("w")));
        let wt = create(&repo, &root, "Add search", None).unwrap();
        assert_eq!(wt.branch, "polaris/add-search");
        assert!(wt.path.starts_with(&root) && wt.path.join("a.txt").exists());
        assert_eq!(current_branch(&wt.path).as_deref(), Some("polaris/add-search"));
        assert_eq!(current_branch(&repo).as_deref(), Some("main"), "the main checkout stays put");

        // Work in the worktree does not show in the main folder.
        fs::write(wt.path.join("b.txt"), "new\n").unwrap();
        assert!(dirty(&wt.path) && !dirty(&repo));
        assert!(!repo.join("b.txt").exists());
        assert!(remove(&repo, &wt.path, false).is_err(), "uncommitted work is protected");

        // A second one with the same name gets its own branch and folder.
        let again = create(&repo, &root, "Add search", None).unwrap();
        assert_eq!(again.branch, "polaris/add-search-2");
        assert_ne!(again.path, wt.path);
        let listed = list(&repo);
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].branch, "main");
        assert!(listed.iter().any(|w| w.branch == "polaris/add-search"));

        remove(&repo, &wt.path, true).unwrap();
        remove(&repo, &again.path, false).unwrap();
        assert!(!wt.path.exists());
        assert!(branch_exists(&repo, "polaris/add-search"), "the branch outlives its folder");
        assert_eq!(list(&repo).len(), 1);
        fs::remove_dir_all(&repo).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn it_counts_commits_and_starts_from_a_base() {
        let repo = repo();
        let root = std::env::temp_dir().join(format!("polaris-wt-root-{}", crate::model::new_id("c")));
        let wt = create(&repo, &root, "x", Some("main")).unwrap();
        assert_eq!(ahead(&wt.path, "main"), 0);
        fs::write(wt.path.join("c.txt"), "c").unwrap();
        git(&wt.path, &["add", "."]).unwrap();
        git(&wt.path, &["-c", "user.email=t@e.com", "-c", "user.name=T", "commit", "-q", "-m", "c"]).unwrap();
        assert_eq!(ahead(&wt.path, "main"), 1);
        assert!(create(&repo, &root, "y", Some("no-such-branch")).is_err());
        fs::remove_dir_all(&repo).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn it_reads_porcelain_listings() {
        let text = "worktree /a\nHEAD abc\nbranch refs/heads/main\n\nworktree /b\nHEAD def\ndetached\n";
        assert_eq!(parse_list(text), [Worktree { path: "/a".into(), branch: "main".into() }, Worktree { path: "/b".into(), branch: "(detached)".into() }]);
    }
}
