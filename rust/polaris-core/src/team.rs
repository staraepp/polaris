//! Several agents in one project. Each turn can start with a short briefing
//! about the other agents working in the same folder (what they were asked,
//! what they are doing, which files they changed), so they keep out of each
//! other's way; and a turn's file changes are credited to the agent that made
//! them when others worked at the same time.

use crate::model::{FileChange, Message, ProviderKind, Thread};

/// Another agent in the same project, as the briefing sees it.
pub struct Mate<'a> {
    pub thread: &'a Thread,
    /// Working right now.
    pub running: bool,
    /// What it is doing now ("Bash", "Thinking"), when running.
    pub doing: Option<String>,
}

/// Threads that ran within this many seconds count as teammates.
pub const RECENT_SECS: u64 = 2 * 60 * 60;

fn clip(s: &str, max: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max { one } else { format!("{}…", one.chars().take(max).collect::<String>().trim_end()) }
}

/// Files a thread changed, newest first, without repeats.
pub fn changed_files(t: &Thread) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for m in t.messages.iter().rev() {
        if let Message::Changes { files } = m {
            for f in files {
                if !out.contains(&f.path) {
                    out.push(f.path.clone());
                }
            }
        }
    }
    out
}

fn last_request(t: &Thread) -> Option<&str> {
    t.messages.iter().rev().find_map(|m| if let Message::User { text, .. } = m { Some(text.as_str()).filter(|s| !s.trim().is_empty()) } else { None })
}

fn provider_name(p: ProviderKind) -> &'static str {
    p.label()
}

/// The note that goes ahead of a prompt, or `None` with nobody else around.
pub fn briefing(mates: &[Mate]) -> Option<String> {
    if mates.is_empty() {
        return None;
    }
    let mut s = String::from(
        "[Polaris: other agents share this project folder. Work alongside them: do not undo, overwrite or reformat changes you did not make, avoid editing the files they are changing unless your task needs it (then make small, targeted edits), and do not run git commands that discard or rewrite work (checkout of files, reset, stash, clean, rebase). If your task conflicts with theirs, say so in your reply.]\n",
    );
    for m in mates.iter().take(6) {
        let state = match (&m.running, &m.doing) {
            (true, Some(d)) => format!("working now ({d})"),
            (true, None) => "working now".to_owned(),
            (false, _) => "finished recently".to_owned(),
        };
        s.push_str(&format!("- \"{}\" ({}), {state}", clip(&m.thread.title, 60), provider_name(m.thread.provider)));
        if let Some(r) = last_request(m.thread) {
            s.push_str(&format!(". Asked: {}", clip(r, 220)));
        }
        let files = changed_files(m.thread);
        if !files.is_empty() {
            let shown: Vec<&str> = files.iter().take(12).map(String::as_str).collect();
            s.push_str(&format!(". Changed: {}", shown.join(", ")));
            if files.len() > 12 {
                s.push_str(&format!(" and {} more", files.len() - 12));
            }
        }
        s.push('\n');
    }
    Some(s)
}

/// Keeps the changes this turn's own tool calls point at, when other agents
/// worked in the folder at the same time (otherwise every change is this turn's).
/// A file counts as its own when a tool call names it (an edit's path, or a
/// command that mentions it).
pub fn own_changes(changes: Vec<FileChange>, tool_summaries: &[&str], shared: bool) -> Vec<FileChange> {
    if !shared {
        return changes;
    }
    changes
        .into_iter()
        .filter(|f| {
            let name = std::path::Path::new(&f.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            tool_summaries.iter().any(|s| s.ends_with(&f.path) || s.contains(&f.path) || (!name.is_empty() && s.contains(&name)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(title: &str, msgs: Vec<Message>) -> Thread {
        let mut t: Thread = serde_json::from_str(r#"{"id":"t","project_id":"p","provider":"claude","title":""}"#).unwrap();
        t.title = title.into();
        t.messages = msgs;
        t
    }

    #[test]
    fn briefing_names_mates_and_their_files() {
        assert_eq!(briefing(&[]), None);
        let other = thread(
            "Fix login",
            vec![
                Message::User { text: "Fix the login form".into(), attachments: vec![] },
                Message::Changes { files: vec![FileChange { path: "src/login.rs".into(), added: 3, removed: 1 }] },
            ],
        );
        let b = briefing(&[Mate { thread: &other, running: true, doing: Some("Bash".into()) }]).unwrap();
        assert!(b.contains("\"Fix login\" (Claude Code), working now (Bash)"));
        assert!(b.contains("Asked: Fix the login form"));
        assert!(b.contains("Changed: src/login.rs"));
    }

    #[test]
    fn shared_turns_keep_only_their_files() {
        let changes = vec![FileChange { path: "src/a.rs".into(), added: 1, removed: 0 }, FileChange { path: "src/b.rs".into(), added: 2, removed: 0 }];
        assert_eq!(own_changes(changes.clone(), &["/repo/src/a.rs"], false).len(), 2);
        let kept = own_changes(changes, &["/repo/src/a.rs", "cargo test"], true);
        assert_eq!(kept.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["src/a.rs"]);
    }
}
