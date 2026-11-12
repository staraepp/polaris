//! Read-only git facts for the right-hand panel.

use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitInfo {
    pub branch: Option<String>,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
