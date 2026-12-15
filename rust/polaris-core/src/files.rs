//! Folder listings for the project panel's file tree.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// Folders first, then files, each by name without case. `.git` is left out.
/// An unreadable folder lists as empty.
pub fn list_dir(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<Entry> = read
        .flatten()
        .filter(|e| e.file_name() != ".git")
        .map(|e| {
            // Follow symlinks for the folder test, so a linked folder opens like one.
            let is_dir = std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir());
            Entry { name: e.file_name().to_string_lossy().into_owned(), path: e.path(), is_dir }
        })
        .collect();
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// Folders a search never walks into: version control, dependencies and build output.
const SKIP: &[&str] = &[".git", "node_modules", "target", ".venv", "venv", "__pycache__", "dist", "build", ".next", ".cache"];

/// Files and folders under `dir` whose name contains `query` (no case), as paths relative to
/// `dir`, shortest first, at most `limit`. Walks at most `budget` entries, so a huge folder
/// answers quickly, and skips the folders in `SKIP`.
pub fn search(dir: &Path, query: &str, limit: usize, budget: usize) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let (mut out, mut seen, mut queue) = (vec![], 0usize, std::collections::VecDeque::from([dir.to_path_buf()]));
    while let Some(d) = queue.pop_front() {
        let Ok(read) = std::fs::read_dir(&d) else { continue };
        for e in read.flatten() {
            seen += 1;
            if seen > budget {
                queue.clear();
                break;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            // No following links here: a link to a parent folder would loop.
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            if is_dir && SKIP.contains(&name.as_str()) {
                continue;
            }
            if name.to_lowercase().contains(&q) {
                out.push(e.path().strip_prefix(dir).unwrap_or(&e.path()).to_string_lossy().into_owned());
            }
            if is_dir {
                queue.push_back(e.path());
            }
        }
    }
    out.sort_by_key(|p| (p.len(), p.to_lowercase()));
    out.truncate(limit);
    out
}

/// Files that would start a program when opened with the default app:
/// desktop launchers, Windows programs and scripts, and anything executable.
pub fn launches_something(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ["desktop", "exe", "bat", "cmd", "com", "msi", "ps1", "vbs", "app", "command", "appimage", "sh", "jar"].contains(&ext.as_str()) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_first_and_no_git() {
        let dir = std::env::temp_dir().join(format!("polaris-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("b.txt"), "").unwrap();
        std::fs::write(dir.join("A.md"), "").unwrap();
        let names: Vec<String> = list_dir(&dir).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["src", "A.md", "b.txt"]);
        std::fs::create_dir_all(dir.join("src/deep")).unwrap();
        std::fs::write(dir.join("src/deep/main.rs"), "").unwrap();
        std::fs::create_dir_all(dir.join("node_modules/main")).unwrap();
        assert_eq!(search(&dir, "MAIN", 10, 1000), ["src/deep/main.rs"].map(|p| p.replace('/', std::path::MAIN_SEPARATOR_STR)), "skips dependencies, ignores case");
        assert_eq!(search(&dir, "", 10, 1000), Vec::<String>::new());
        assert!(search(&dir, "b", 10, 1).len() <= 1, "stops at the budget");
        assert!(launches_something(Path::new("x/run.desktop")));
        assert!(!launches_something(&dir.join("A.md")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
