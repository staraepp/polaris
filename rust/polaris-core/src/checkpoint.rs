//! Checkpoints: the state of a project folder at the start and end of each turn, kept as hidden git
//! refs, so a turn's changes can be undone. After the Electron app's `CheckpointStore`.
//!
//! A checkpoint is a commit that nobody checks out: made from a throwaway copy of the index (so the
//! real index, branches and stash stay as they were) with everything in the folder added, then
//! pointed at by `refs/polaris/checkpoints/<thread>/<name>`. Restoring puts the folder, and the
//! index, back to that commit and removes files that were not there.
//!
//! What git ignores is not in a checkpoint, and which files those are changes with `.gitignore`. So
//! a restore first records the folder as a backup, and replaces or removes only what that holds.

use anyhow::{Context, Result, bail};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

/// Files by their path from the folder, as git writes them (`/` between the parts, any bytes).
type Paths = BTreeSet<Vec<u8>>;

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
    c.arg("-C").arg(dir).env("GIT_TERMINAL_PROMPT", "0");
    if let Some(index) = index {
        // `git add` passes over files outside a sparse checkout, also when they are there.
        c.args(["-c", "core.sparseCheckout=false"]).env("GIT_INDEX_FILE", index);
    }
    c.args(args).output().with_context(|| format!("could not run git {}", args.first().copied().unwrap_or("")))
}

fn ok(dir: &Path, args: &[&str], index: Option<&Path>) -> Result<String> {
    let out = git(dir, args, index)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("git {}: {}", args.first().copied().unwrap_or(""), err.lines().find(|l| !l.trim().is_empty()).unwrap_or("failed").trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The paths a command run with `-z` lists.
fn paths(dir: &Path, args: &[&str], index: Option<&Path>) -> Result<Paths> {
    let out = git(dir, args, index)?;
    if !out.status.success() {
        bail!("git {}: {}", args.first().copied().unwrap_or(""), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect())
}

/// Runs `git update-index <flag>` on these paths, taken literally. Nothing to do without any.
fn update_index<'a>(dir: &Path, flag: &str, paths: impl Iterator<Item = &'a [u8]>, index: &Path) -> Result<()> {
    let input: Vec<u8> = paths.flat_map(|p| p.iter().copied().chain([0])).collect();
    if input.is_empty() {
        return Ok(());
    }
    let mut c = crate::platform::cmd("git");
    c.arg("-C").arg(dir).args(["update-index", flag, "-z", "--stdin"]).env("GIT_INDEX_FILE", index);
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().context("could not run git update-index")?;
    // Git stops reading when it fails; its own message says more than the broken pipe.
    let sent = std::io::Write::write_all(&mut child.stdin.take().unwrap(), &input);
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("git update-index: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(sent?)
}

/// Whether `dir` is inside a git working tree.
pub fn is_repo(dir: &Path) -> bool {
    git(dir, &["rev-parse", "--is-inside-work-tree"], None).is_ok_and(|o| o.status.success())
}

/// A copy of the real index to work in, or an empty one when there is none yet.
struct TempIndex(PathBuf);

impl TempIndex {
    fn new(dir: &Path) -> Result<TempIndex> {
        let real = ok(dir, &["rev-parse", "--git-path", "index"], None)?;
        let real = if Path::new(&real).is_absolute() { PathBuf::from(real) } else { dir.join(real) };
        let copy = TempIndex(std::env::temp_dir().join(format!("polaris-index-{}-{}", std::process::id(), crate::model::new_id("ix"))));
        if real.exists() {
            std::fs::copy(&real, &copy.0).context("could not copy the index")?;
            // Git looks again at files changed in the second the index was written, so that time
            // has to come along.
            let written = std::fs::metadata(&real)?.modified()?;
            std::fs::File::options().write(true).open(&copy.0)?.set_modified(written)?;
        }
        Ok(copy)
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Records the folder as it is now under `checkpoint`, replacing what was there.
pub fn capture(dir: &Path, checkpoint: &str) -> Result<()> {
    record(dir, checkpoint, &Paths::new()).map(drop)
}

/// Records the folder under `checkpoint`: every file but the ignored ones, and of those the ones
/// that putting the files of `target` in the folder would replace. Returns the files that holds,
/// with the index they are in.
fn record(dir: &Path, checkpoint: &str, target: &Paths) -> Result<(TempIndex, Paths)> {
    if !is_repo(dir) {
        bail!("This folder is not a git repository.");
    }
    let index = TempIndex::new(dir)?;
    let env = Some(index.0.as_path());
    // `git add` also passes over files marked "assume unchanged" (a lowercase tag here) or "skip
    // worktree" (an S, which most often means that the file is not there).
    let tagged = paths(dir, &["ls-files", "-v", "-z", "--", "."], env)?;
    let marked = |has: fn(u8) -> bool| tagged.iter().filter(move |t| has(t[0])).map(|t| &t[2..]);
    let there = |path: &&[u8]| crate::platform::git_path(dir, path).symlink_metadata().is_ok();
    update_index(dir, "--no-assume-unchanged", marked(|tag| tag.is_ascii_lowercase()), &index.0)?;
    update_index(dir, "--no-skip-worktree", marked(|tag| tag.eq_ignore_ascii_case(&b'S')).filter(there), &index.0)?;
    // A fresh index would miss files git already tracks but a stale copy may have wrong; adding
    // everything over the copy (with removals) makes it match the folder.
    ok(dir, &["add", "-A", "--", "."], env)?;
    let mut held = paths(dir, &["ls-files", "-z", "--", "."], env)?;
    let ignored = in_the_way(dir, target, &held)?;
    update_index(dir, "--add", ignored.iter().map(Vec::as_slice), &index.0)?;
    held.extend(ignored);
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
    Ok((index, held))
}

/// The files outside `held` that git would replace to put those of `target` in the folder. Refuses
/// when it would delete a whole folder to put a file there, with something in it that is not held.
fn in_the_way(dir: &Path, target: &Paths, held: &Paths) -> Result<Paths> {
    let mut found = Paths::new();
    for path in target.difference(held) {
        // From the top down: a file can also stand where the checkpoint has a folder.
        let ends = path.iter().enumerate().filter(|(_, b)| **b == b'/').map(|(i, _)| i).chain([path.len()]);
        for end in ends {
            let at = crate::platform::git_path(dir, &path[..end]);
            match std::fs::symlink_metadata(&at) {
                Err(_) => break,
                Ok(m) if !m.is_dir() => {
                    if !held.contains(&path[..end]) {
                        found.insert(path[..end].to_vec());
                    }
                    break;
                }
                Ok(_) if end == path.len() => {
                    let held: HashSet<PathBuf> = held.iter().map(|p| crate::platform::git_path(dir, p)).collect();
                    if holds_more(&at, &held) {
                        bail!("{} was a file at the checkpoint and is now a folder with files in it that git ignores. Move it away, then restore again. Nothing was changed.", String::from_utf8_lossy(path));
                    }
                }
                Ok(_) => {}
            }
        }
    }
    Ok(found)
}

/// Whether `folder` has a file that is not in `held`.
fn holds_more(folder: &Path, held: &HashSet<PathBuf>) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else { return true };
    entries.into_iter().any(|e| match e {
        Ok(e) if e.file_type().is_ok_and(|t| t.is_dir()) => holds_more(&e.path(), held),
        Ok(e) => !held.contains(&e.path()),
        Err(_) => true,
    })
}

/// Whether a checkpoint exists.
pub fn exists(dir: &Path, checkpoint: &str) -> bool {
    git(dir, &["rev-parse", "--verify", "--quiet", &format!("{checkpoint}^{{commit}}")], None).is_ok_and(|o| o.status.success())
}

/// Puts the folder and the index back to a checkpoint, removing files it did not have. The folder as
/// it was is recorded under `backup` first, and a file that does not hold is left alone. False if
/// there is no such checkpoint.
pub fn restore(dir: &Path, checkpoint: &str, backup: &str) -> Result<bool> {
    let Ok(commit) = ok(dir, &["rev-parse", "--verify", "--quiet", &format!("{checkpoint}^{{commit}}")], None) else { return Ok(false) };
    let target = paths(dir, &["ls-tree", "-r", "-z", "--name-only", &commit], None)?;
    let (index, held) = record(dir, backup, &target)?;
    put_back(dir, &commit, &target, &index, &held).with_context(|| format!("Not everything was restored. Previous files saved at {backup}"))?;
    Ok(true)
}

fn put_back(dir: &Path, commit: &str, target: &Paths, index: &TempIndex, held: &Paths) -> Result<()> {
    let env = Some(index.0.as_path());
    // The real index is only unstaged, first because that fails when another git has it. The files
    // go by the copy: git then removes none by itself, and "assume unchanged" marks stay.
    ok(dir, &["reset", "--quiet", "--", "."], None)?;
    ok(dir, &["read-tree", "--reset", "-i", commit], env)?;
    // An empty checkpoint has nothing for the pathspec to match.
    if !target.is_empty() {
        ok(dir, &["restore", "--worktree", "--", "."], env)?;
    }
    // Not `git clean`: it goes by the `.gitignore` just put back, so it would also take files that
    // were ignored until now, such as an `.env` made since. The backup has none of those.
    let new = paths(dir, &["ls-files", "--others", "--exclude-standard", "-z", "--", "."], env)?;
    let mut stuck = None;
    for path in new.intersection(held) {
        let file = crate::platform::git_path(dir, path);
        if let Err(e) = std::fs::remove_file(&file) {
            stuck.get_or_insert(format!("could not remove {}: {e}", String::from_utf8_lossy(path)));
        }
        // Folders left empty go too.
        file.ancestors().skip(1).take_while(|d| *d != dir && std::fs::remove_dir(d).is_ok()).for_each(drop);
    }
    match stuck {
        Some(why) => bail!(why),
        None => Ok(()),
    }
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

    fn run(dir: &Path, args: &[&str]) {
        let out = git(dir, args, None).unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn write(dir: &Path, name: &str, text: &str) {
        let file = dir.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// What a file says, or nothing if it is not there.
    fn read(dir: &Path, name: &str) -> String {
        fs::read_to_string(dir.join(name)).unwrap_or_default()
    }

    fn repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("polaris-cp-{}", crate::model::new_id("t")));
        fs::create_dir_all(&dir).unwrap();
        run(&dir, &["init", "-q", "-b", "main"]);
        run(&dir, &["config", "user.email", "t@example.com"]);
        run(&dir, &["config", "user.name", "T"]);
        // Keep the bytes exact on Windows too (git's autocrlf would add CRLF on restore).
        run(&dir, &["config", "core.autocrlf", "false"]);
        write(&dir, "a.txt", "one\n");
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-q", "-m", "first"]);
        dir
    }

    /// The checkpoint most tests go back to, and where the folder as it was then goes.
    fn refs() -> (String, String) {
        (turn_ref("t", 0), ref_for("t", "safety"))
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
        let backup = ref_for("thread-1", "safety");
        assert!(restore(&dir, &before, &backup).unwrap());
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        assert!(!dir.join("new.txt").exists() && !dir.join("sub").exists());

        // And forward again to the end of the turn.
        assert!(restore(&dir, &after, &backup).unwrap());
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
        assert!(restore(&dir, &before, &refs().1).unwrap());
        assert!(dir.join("a.txt").exists());
        assert!(!restore(&dir, &turn_ref("t", 9), &refs().1).unwrap(), "no such checkpoint");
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
        assert!(restore(&dir, &before, &refs().1).unwrap());
        assert!(!dir.join("made.txt").exists(), "a file made after the empty checkpoint goes");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Which files are ignored can differ between the checkpoint, the restore and after it.
    #[test]
    fn a_restore_leaves_ignored_files_alone_whatever_happened_to_gitignore() {
        let (first, backup) = refs();
        for commit in [false, true] {
            // Ignored only since the checkpoint.
            let dir = repo();
            capture(&dir, &first).unwrap();
            write(&dir, ".gitignore", ".env\ndata/\n");
            write(&dir, ".env", "KEY=1");
            write(&dir, "data/rows.db", "rows");
            write(&dir, "new.txt", "x");
            if commit {
                run(&dir, &["add", "-A"]);
                run(&dir, &["commit", "-q", "-m", "ignore"]);
            }
            assert!(restore(&dir, &first, &backup).unwrap());
            assert_eq!((read(&dir, ".env"), read(&dir, "data/rows.db")), ("KEY=1".into(), "rows".into()));
            assert!(!dir.join(".gitignore").exists() && !dir.join("new.txt").exists(), "files made since go");
            fs::remove_dir_all(&dir).unwrap();

            // Ignored only at the checkpoint.
            let dir = repo();
            write(&dir, ".gitignore", ".env\n");
            write(&dir, ".env", "KEY=1");
            capture(&dir, &first).unwrap();
            write(&dir, ".gitignore", "");
            if commit {
                run(&dir, &["add", "-A"]);
                run(&dir, &["commit", "-q", "-m", "no longer ignore"]);
            }
            assert!(restore(&dir, &first, &backup).unwrap());
            assert_eq!((read(&dir, ".env"), read(&dir, ".gitignore")), ("KEY=1".into(), ".env\n".into()));
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn an_ignored_file_that_a_restore_replaces_is_in_the_backup() {
        let (first, backup) = refs();
        let dir = repo();
        write(&dir, "local.env", "KEY=old");
        write(&dir, "logs/a.log", "old");
        capture(&dir, &first).unwrap();
        // Since then both are ignored; one was edited, one is a file where there was a folder.
        fs::remove_dir_all(dir.join("logs")).unwrap();
        write(&dir, ".gitignore", "local.env\nlogs\n");
        write(&dir, "local.env", "KEY=new");
        write(&dir, "logs", "a file");
        assert!(restore(&dir, &first, &backup).unwrap());
        assert_eq!((read(&dir, "local.env"), read(&dir, "logs/a.log")), ("KEY=old".into(), "old".into()));
        assert!(restore(&dir, &backup, &backup).unwrap());
        assert_eq!((read(&dir, "local.env"), read(&dir, "logs")), ("KEY=new".into(), "a file".into()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_with_ignored_files_in_the_way_stops_a_restore() {
        let (first, backup) = refs();
        let dir = repo();
        write(&dir, "out", "a file");
        capture(&dir, &first).unwrap();
        fs::remove_file(dir.join("out")).unwrap();
        write(&dir, ".gitignore", "*.log\n");
        write(&dir, "out/deep/keep.log", "x");
        write(&dir, "a.txt", "two\n");
        let why = restore(&dir, &first, &backup).unwrap_err().to_string();
        assert!(why.starts_with("out was a file"), "{why}");
        assert_eq!((read(&dir, "out/deep/keep.log"), read(&dir, "a.txt")), ("x".into(), "two\n".into()), "nothing changed");
        assert!(!exists(&dir, &backup));
        // Without ignored files in it the folder makes way.
        fs::remove_file(dir.join("out/deep/keep.log")).unwrap();
        write(&dir, "out/new.txt", "x");
        assert!(restore(&dir, &first, &backup).unwrap());
        assert_eq!((read(&dir, "out"), read(&dir, "a.txt")), ("a file".into(), "one\n".into()));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// `git add` says nothing about the edits it passes over.
    #[test]
    fn edits_that_git_overlooks_are_kept_too() {
        let (first, backup) = refs();
        for mark in ["--assume-unchanged", "--skip-worktree"] {
            let dir = repo();
            run(&dir, &["update-index", mark, "a.txt"]);
            let tag = ok(&dir, &["ls-files", "-v"], None).unwrap();
            write(&dir, "a.txt", "mine\n");
            capture(&dir, &first).unwrap();
            write(&dir, "a.txt", "agent\n");
            assert!(restore(&dir, &first, &backup).unwrap());
            assert_eq!(read(&dir, "a.txt"), "mine\n", "{mark}");
            assert_eq!(ok(&dir, &["ls-files", "-v"], None).unwrap(), tag, "the mark stays");
            assert!(restore(&dir, &backup, &backup).unwrap());
            assert_eq!(read(&dir, "a.txt"), "agent\n", "{mark}");
            fs::remove_dir_all(&dir).unwrap();
        }

        // A file outside a sparse checkout that is there all the same, and one that is not.
        let dir = repo();
        write(&dir, "in/x.txt", "x");
        write(&dir, "out/absent.txt", "x");
        write(&dir, "out/there.txt", "x");
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-q", "-m", "folders"]);
        run(&dir, &["sparse-checkout", "set", "--cone", "in"]);
        write(&dir, "out/there.txt", "mine");
        capture(&dir, &first).unwrap();
        write(&dir, "out/there.txt", "agent");
        assert!(restore(&dir, &first, &backup).unwrap());
        assert_eq!(read(&dir, "out/there.txt"), "mine");
        assert!(!dir.join("out/absent.txt").exists());
        fs::remove_dir_all(&dir).unwrap();

        // A second edit of the same size, in the second the index was written.
        let dir = repo();
        let set = |file: &str, millis: u64| fs::File::options().write(true).open(dir.join(file)).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_000 + millis)).unwrap();
        set("a.txt", 100);
        run(&dir, &["add", "a.txt"]);
        write(&dir, "a.txt", "two\n");
        set("a.txt", 900);
        set(".git/index", 500);
        capture(&dir, &first).unwrap();
        assert_eq!(ok(&dir, &["show", &format!("{first}:a.txt")], None).unwrap(), "two");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_project_in_a_subfolder_leaves_the_rest_of_the_repository_alone() {
        let (first, backup) = refs();
        let root = repo();
        let dir = root.join("app");
        write(&dir, "a[1].txt", "one");
        capture(&dir, &first).unwrap();
        write(&dir, "a[1].txt", "two");
        write(&dir, "sub/é [2] ☕.txt", "x");
        write(&root, "a.txt", "edited");
        write(&root, "other.txt", "x");
        run(&root, &["add", "other.txt"]);
        assert!(restore(&dir, &first, &backup).unwrap());
        assert_eq!(read(&dir, "a[1].txt"), "one");
        assert!(!dir.join("sub").exists());
        assert_eq!((read(&root, "a.txt"), read(&root, "other.txt")), ("edited".into(), "x".into()));
        assert_eq!(ok(&root, &["diff", "--cached", "--name-only"], None).unwrap(), "other.txt", "still staged");
        assert!(restore(&dir, &backup, &backup).unwrap());
        assert_eq!((read(&dir, "a[1].txt"), read(&dir, "sub/é [2] ☕.txt")), ("two".into(), "x".into()));
        fs::remove_dir_all(&root).unwrap();
    }

    /// Where a disk ignores case both names are one file, which must not go with the new name.
    #[test]
    fn a_file_renamed_only_in_case_comes_back() {
        let (first, backup) = refs();
        let dir = repo();
        write(&dir, "README.md", "read me");
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-q", "-m", "upper"]);
        capture(&dir, &first).unwrap();
        run(&dir, &["mv", "README.md", "Readme.md"]);
        run(&dir, &["commit", "-q", "-m", "lower"]);
        assert!(restore(&dir, &first, &backup).unwrap());
        assert_eq!(read(&dir, "README.md"), "read me");
        let names = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name());
        assert_eq!(names.filter(|n| n.eq_ignore_ascii_case("readme.md")).count(), 1, "one of the two names");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ref_names_are_safe() {
        assert_eq!(turn_ref("th/../x y", 2), "refs/polaris/checkpoints/th____x_y/turn/2");
    }
}
