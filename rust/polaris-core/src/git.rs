//! Read-only git facts for the right-hand panel.

use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitInfo {
    pub branch: Option<String>,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = crate::platform::cmd("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Branch plus the size of the uncommitted diff. `None` when not a git repo.
pub fn info(dir: &Path) -> Option<GitInfo> {
    let branch = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let mut g = GitInfo { branch: Some(branch), ..Default::default() };
    // Tracked changes (staged and not), then untracked files count as added files.
    for line in git(dir, &["diff", "--numstat", "HEAD"]).unwrap_or_default().lines() {
        let mut it = line.split('\t');
        g.added += it.next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
        g.removed += it.next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
        g.files += 1;
    }
    g.files += git(dir, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default().lines().count();
    Some(g)
}

/// Commits the branch is ahead of and behind its upstream, from the last fetch (nothing is
/// fetched here). `None` without an upstream.
pub fn ahead_behind(dir: &Path) -> Option<(usize, usize)> {
    parse_ahead_behind(&git(dir, &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"])?)
}

fn parse_ahead_behind(out: &str) -> Option<(usize, usize)> {
    let mut it = out.split_whitespace().map(|n| n.parse::<usize>().ok());
    Some((it.next()??, it.next()??))
}

/// Per-file uncommitted changes, sorted by path (see `snapshot`).
pub fn changes(dir: &Path) -> Vec<FileChange> {
    let mut v: Vec<FileChange> = snapshot(dir).into_iter().map(|(path, (added, removed))| FileChange { path, added, removed }).collect();
    v.sort_by(|a, b| a.path.cmp(&b.path));
    v
}

use crate::model::FileChange;
use std::collections::HashMap;

/// Per-file uncommitted changes right now (tracked diff against HEAD, plus untracked files as all-added).
pub fn snapshot(dir: &Path) -> HashMap<String, (usize, usize)> {
    let mut m = HashMap::new();
    for line in git(dir, &["diff", "--numstat", "HEAD"]).unwrap_or_default().lines() {
        let mut it = line.splitn(3, '\t');
        let (a, r, path) = (it.next(), it.next(), it.next());
        if let Some(path) = path {
            m.insert(
                path.to_owned(),
                (a.and_then(|n| n.parse().ok()).unwrap_or(0), r.and_then(|n| n.parse().ok()).unwrap_or(0)),
            );
        }
    }
    for path in git(dir, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default().lines() {
        let lines = std::fs::read_to_string(dir.join(path)).map(|t| t.lines().count()).unwrap_or(0);
        m.insert(path.to_owned(), (lines, 0));
    }
    m
}

/// Files whose change differs between two snapshots, sorted by path.
pub fn delta(before: &HashMap<String, (usize, usize)>, after: &HashMap<String, (usize, usize)>) -> Vec<FileChange> {
    let mut out: Vec<FileChange> = vec![];
    for (path, &(a, r)) in after {
        let (ba, br) = before.get(path).copied().unwrap_or((0, 0));
        if (a, r) != (ba, br) {
            out.push(FileChange { path: path.clone(), added: a.saturating_sub(ba), removed: r.saturating_sub(br) + ba.saturating_sub(a) });
        }
    }
    for (path, &(ba, br)) in before {
        if !after.contains_key(path) {
            out.push(FileChange { path: path.clone(), added: 0, removed: ba + br });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Unified diff text of the given files against HEAD (untracked files shown as additions).
pub fn diff_text(dir: &Path, files: &[FileChange]) -> String {
    let mut out = String::new();
    for f in files {
        let d = git(dir, &["diff", "HEAD", "--", &f.path]).unwrap_or_default();
        if d.is_empty() {
            if let Ok(t) = std::fs::read_to_string(dir.join(&f.path)) {
                out.push_str(&format!("+++ {}\n", f.path));
                for l in t.lines() {
                    out.push('+');
                    out.push_str(l);
                    out.push('\n');
                }
            }
        } else {
            out.push_str(&d);
            out.push('\n');
        }
    }
    out
}

/// One commit for the project panel's history.
#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub when: String,
}

const SEP: char = '\u{1f}';

/// The last `n` commits on the current branch, newest first.
pub fn commits(dir: &Path, n: usize) -> Vec<Commit> {
    let format = format!("--format=%h{SEP}%s{SEP}%an{SEP}%cr");
    parse_commits(&git(dir, &["log", "-n", &n.to_string(), &format]).unwrap_or_default())
}

fn parse_commits(out: &str) -> Vec<Commit> {
    out.lines()
        .filter_map(|line| {
            let mut it = line.split(SEP);
            Some(Commit { hash: it.next()?.to_owned(), subject: it.next()?.to_owned(), author: it.next()?.to_owned(), when: it.next()?.to_owned() })
        })
        .collect()
}

/// Local branches, the most recently committed first.
pub fn branches(dir: &Path) -> Vec<String> {
    git(dir, &["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/heads"])
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Switches to a local branch. Git refuses when uncommitted work would be overwritten; its message is returned.
pub fn switch(dir: &Path, branch: &str) -> Result<(), String> {
    if !branches(dir).iter().any(|b| b == branch) {
        return Err(format!("No local branch named {branch}."));
    }
    let out = crate::platform::cmd("git").arg("-C").arg(dir).args(["switch", "--no-guess", branch]).output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

/// One commit's message, file list and patch. Only hex hashes are accepted.
pub fn show(dir: &Path, hash: &str) -> String {
    if hash.is_empty() || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    git(dir, &["show", "--stat", "--patch", "--format=commit %H%nAuthor: %an%nDate:   %ad%n%n    %s%n", hash]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commits_parse_and_skip_broken_lines() {
        let out = format!("abc123{SEP}Fix it{SEP}Ann{SEP}2 hours ago\nbroken line\n");
        let c = parse_commits(&out);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].hash.as_str(), c[0].subject.as_str(), c[0].when.as_str()), ("abc123", "Fix it", "2 hours ago"));
    }

    #[test]
    fn ahead_behind_parses() {
        assert_eq!(parse_ahead_behind("2\t5\n"), Some((2, 5)));
        assert_eq!(parse_ahead_behind(""), None);
        assert_eq!(parse_ahead_behind("x 1"), None);
    }

    #[test]
    fn show_refuses_anything_but_a_hash() {
        let dir = std::env::temp_dir();
        assert_eq!(show(&dir, "--output=/tmp/x"), "");
        assert_eq!(show(&dir, ""), "");
    }

    #[test]
    fn delta_only_reports_new_work() {
        let mut before = HashMap::new();
        before.insert("a.rs".to_owned(), (3, 1));
        before.insert("same.rs".to_owned(), (2, 2));
        let mut after = before.clone();
        after.insert("a.rs".to_owned(), (10, 1));
        after.insert("new.rs".to_owned(), (5, 0));
        let d = delta(&before, &after);
        let names: Vec<&str> = d.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["a.rs", "new.rs"]);
        assert_eq!(d[0].added, 7);
        assert_eq!(d[1].added, 5);
    }
}
