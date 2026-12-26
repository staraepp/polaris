//! Checkpoints: the state of a project folder at the start and end of each turn, kept as hidden git
//! refs, so a turn's changes can be undone. After the Electron app's `CheckpointStore`.
//!
//! A checkpoint is a commit that nobody checks out: made from a throwaway copy of the index (so the
//! real index, branches and stash stay as they were) with everything in the folder added, then
//! pointed at by `refs/polaris/checkpoints/<thread>/<name>`. Restoring puts the folder, and the
//! index, back to that commit and removes files that were not there.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Output;

const PREFIX: &str = "refs/polaris/checkpoints";

/// The ref for a thread's checkpoint `name`: `turn/0` is before its first turn, `turn/3` after its
/// third, `safety` the state just before the last restore.
pub fn ref_for(thread_id: &str, name: &str) -> String {
    let safe: String = thread_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{PREFIX}/{safe}/{name}")
}

pub fn turn_ref(thread_id: &str, turn: usize) -> String {
    ref_for(thread_id, &format!("turn/{turn}"))
}

fn git(dir: &Path, args: &[&str], index: Option<&Path>) -> Result<Output> {
    let mut c = crate::platform::cmd("git");
    c.arg("-C").arg(dir).args(args).env("GIT_TERMINAL_PROMPT", "0");
    if let Some(index) = index {
        c.env("GIT_INDEX_FILE", index);
    }
    c.output().with_context(|| format!("could not run git {}", args.first().copied().unwrap_or("")))
}

fn ok(dir: &Path, args: &[&str], index: Option<&Path>) -> Result<String> {
    let out = git(dir, args, index)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("git {}: {}", args.first().copied().unwrap_or(""), err.lines().find(|l| !l.trim().is_empty()).unwrap_or("failed").trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Whether `dir` is inside a git working tree.
pub fn is_repo(dir: &Path) -> bool {
    git(dir, &["rev-parse", "--is-inside-work-tree"], None).is_ok_and(|o| o.status.success())
}

/// A copy of the real index to work in, or an empty one when there is none yet.
pub(crate) struct TempIndex(pub(crate) PathBuf);

impl TempIndex {
    pub(crate) fn new(dir: &Path) -> Result<TempIndex> {
        let real = ok(dir, &["rev-parse", "--git-path", "index"], None)?;
        let real = if Path::new(&real).is_absolute() { PathBuf::from(real) } else { dir.join(real) };
        let path = std::env::temp_dir().join(format!("polaris-index-{}-{}", std::process::id(), crate::model::new_id("ix")));
        if real.exists() {
            std::fs::copy(&real, &path).context("could not copy the index")?;
        }
        Ok(TempIndex(path))
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Records the folder as it is now under `checkpoint`, replacing what was there.
pub fn capture(dir: &Path, checkpoint: &str) -> Result<()> {
    if !is_repo(dir) {
        bail!("This folder is not a git repository.");
    }
    let index = TempIndex::new(dir)?;
    let env = Some(index.0.as_path());
    // A fresh index would miss files git already tracks but a stale copy may have wrong; adding
    // everything over the copy (with removals) makes it match the folder.
    ok(dir, &["add", "-A", "--", "."], env)?;
    let tree = ok(dir, &["write-tree"], env)?;
    if tree.is_empty() {
        bail!("git write-tree returned nothing");
    }
    // A commit needs an author; do not depend on the user's config having one.
    let commit = {
        let out = crate::platform::cmd("git")
            .arg("-C")
            .arg(dir)
            .args(["commit-tree", &tree, "-m", &format!("polaris checkpoint {checkpoint}")])
            .env("GIT_AUTHOR_NAME", "Polaris")
            .env("GIT_AUTHOR_EMAIL", "polaris@localhost")
            .env("GIT_COMMITTER_NAME", "Polaris")
            .env("GIT_COMMITTER_EMAIL", "polaris@localhost")
            .env("GIT_INDEX_FILE", &index.0)
            .output()
            .context("could not run git commit-tree")?;
        if !out.status.success() {
            bail!("git commit-tree: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    ok(dir, &["update-ref", checkpoint, &commit], None)?;
    Ok(())
}

/// Whether a checkpoint exists.
pub fn exists(dir: &Path, checkpoint: &str) -> bool {
    git(dir, &["rev-parse", "--verify", "--quiet", &format!("{checkpoint}^{{commit}}")], None).is_ok_and(|o| o.status.success())
}

/// Puts the folder and the index back to a checkpoint, removing files it did not have. False if
/// there is no such checkpoint.
pub fn restore(dir: &Path, checkpoint: &str) -> Result<bool> {
    let Ok(commit) = ok(dir, &["rev-parse", "--verify", "--quiet", &format!("{checkpoint}^{{commit}}")], None) else { return Ok(false) };
    // An empty checkpoint has nothing for `git restore`'s pathspec to match.
    let tracked = ok(dir, &["ls-files", "--cached", &format!("--with-tree={commit}"), "-z", "--", "."], None)?;
    if !tracked.is_empty() {
        ok(dir, &["restore", "--source", &commit, "--worktree", "--staged", "--", "."], None)?;
    }
    let clean = git(dir, &["clean", "-fd", "--", "."], None)?;
    if !clean.status.success() {
        bail!("git clean: {}", String::from_utf8_lossy(&clean.stderr).trim());
    }
    if git(dir, &["rev-parse", "--verify", "--quiet", "HEAD"], None).is_ok_and(|o| o.status.success()) {
        ok(dir, &["reset", "--quiet", "--", "."], None)?;
    }
    Ok(true)
}

/// Removes checkpoints (those missing are fine).
pub fn delete(dir: &Path, checkpoints: &[String]) {
    for c in checkpoints {
        let _ = git(dir, &["update-ref", "-d", c], None);
    }
}

/// Every checkpoint of a thread, oldest turn first.
pub fn list(dir: &Path, thread_id: &str) -> Vec<String> {
    let prefix = ref_for(thread_id, "turn/");
    let mut refs: Vec<(usize, String)> = ok(dir, &["for-each-ref", "--format=%(refname)", &prefix], None)
        .unwrap_or_default()
        .lines()
        .filter_map(|r| r.strip_prefix(&prefix).and_then(|n| n.parse().ok()).map(|n| (n, r.to_owned())))
        .collect();
    refs.sort();
    refs.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("polaris-cp-{}", crate::model::new_id("t")));
        fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| assert!(crate::platform::cmd("git").arg("-C").arg(&dir).args(args).output().unwrap().status.success(), "{args:?}");
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "t@example.com"]);
        run(&["config", "user.name", "T"]);
        // Keep the bytes exact on Windows too (git's autocrlf would add CRLF on restore).
        run(&["config", "core.autocrlf", "false"]);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "first"]);
        dir
    }

    #[test]
    fn a_checkpoint_brings_the_folder_back() {
        let dir = repo();
        let before = turn_ref("thread-1", 0);
        capture(&dir, &before).unwrap();
        assert!(exists(&dir, &before));

        // A turn: edits a tracked file, adds a new one, deletes nothing.
        fs::write(dir.join("a.txt"), "two\n").unwrap();
        fs::write(dir.join("new.txt"), "x\n").unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/deep.txt"), "y\n").unwrap();
        let after = turn_ref("thread-1", 1);
        capture(&dir, &after).unwrap();
        assert_eq!(list(&dir, "thread-1"), [before.clone(), after.clone()]);

        // Restoring to before the turn undoes all of it.
        assert!(restore(&dir, &before).unwrap());
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        assert!(!dir.join("new.txt").exists() && !dir.join("sub/deep.txt").exists());

        // And forward again to the end of the turn.
        assert!(restore(&dir, &after).unwrap());
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "two\n");
        assert_eq!(fs::read_to_string(dir.join("sub/deep.txt")).unwrap(), "y\n");

        // The index and the branch were not touched by capturing: nothing is staged.
        let staged = ok(&dir, &["diff", "--cached", "--name-only"], None).unwrap();
        assert!(staged.is_empty(), "restoring leaves nothing staged: {staged}");
        assert_eq!(ok(&dir, &["rev-parse", "--abbrev-ref", "HEAD"], None).unwrap(), "main");
        assert_eq!(ok(&dir, &["log", "--format=%s"], None).unwrap(), "first", "no commit on the branch");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restoring_a_deleted_file_and_a_missing_checkpoint() {
        let dir = repo();
        let before = turn_ref("t", 0);
        capture(&dir, &before).unwrap();
        fs::remove_file(dir.join("a.txt")).unwrap();
        assert!(restore(&dir, &before).unwrap());
        assert!(dir.join("a.txt").exists());
        assert!(!restore(&dir, &turn_ref("t", 9)).unwrap(), "no such checkpoint");
        delete(&dir, &[before.clone()]);
        assert!(!exists(&dir, &before));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn it_works_in_a_repo_with_no_commits_and_refuses_a_plain_folder() {
        let dir = std::env::temp_dir().join(format!("polaris-cp-{}", crate::model::new_id("e")));
        fs::create_dir_all(&dir).unwrap();
        assert!(capture(&dir, &turn_ref("t", 0)).is_err(), "not a repository");
        assert!(crate::platform::cmd("git").arg("-C").arg(&dir).args(["init", "-q"]).output().unwrap().status.success());
        let before = turn_ref("t", 0);
        capture(&dir, &before).unwrap();
        fs::write(dir.join("made.txt"), "x").unwrap();
        assert!(restore(&dir, &before).unwrap());
        assert!(!dir.join("made.txt").exists(), "a file made after the empty checkpoint goes");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ref_names_are_safe() {
        assert_eq!(turn_ref("th/../x y", 2), "refs/polaris/checkpoints/th____x_y/turn/2");
    }
}
