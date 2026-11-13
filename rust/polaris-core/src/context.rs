//! Starting a fresh chat: a compact summary of an old thread, and the /init prompt.

use crate::model::{Message, Thread};

/// What `/init` does in Claude Code: have the agent learn the project and write it down.
pub const INIT_PROMPT: &str = "Look through this project and write down what a future session needs to know: what it is, how it is laid out, how to build, run and test it, and the conventions to follow. Save it as CLAUDE.md (or AGENTS.md if the project already uses that name), updating the file if it exists. Keep it short and concrete.";

fn clip(s: &str, max: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        one
    } else {
        format!("{}…", one.chars().take(max).collect::<String>())
    }
}

/// Compresses a thread to what the next chat needs: what was asked, how each
/// request ended, and which files changed. No model call, so it is instant.
pub fn compact(thread: &Thread) -> String {
    let mut asks: Vec<(String, String)> = vec![];
    let mut files: Vec<String> = vec![];
    for m in &thread.messages {
        match m {
            Message::User { text, .. } => asks.push((clip(text, 300), String::new())),
            Message::Assistant { text } => {
                if let Some(last) = asks.last_mut() {
                    last.1 = clip(text, 500); // the last reply of a request wins
                }
            }
            Message::Changes { files: fs } => {
                for f in fs {
                    if !files.contains(&f.path) {
                        files.push(f.path.clone());
                    }
                }
            }
            _ => {}
        }
    }
    // Keep the most recent requests; the budget favors the end of the chat.
    let skipped = asks.len().saturating_sub(12);
    let mut out = format!("Context from an earlier chat (\"{}\"), compressed. Use it as background; the work below is new.\n", thread.title);
    if skipped > 0 {
        out.push_str(&format!("({skipped} earlier requests left out)\n"));
    }
    for (ask, reply) in asks.iter().skip(skipped) {
        out.push_str(&format!("\n- Asked: {ask}\n"));
        if !reply.is_empty() {
            out.push_str(&format!("  Result: {reply}\n"));
        }
    }
    if !files.is_empty() {
        let shown: Vec<_> = files.iter().take(40).cloned().collect();
        out.push_str(&format!("\nFiles changed: {}\n", shown.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FileChange, ProviderKind};

    #[test]
    fn compacts() {
        let mut t = Thread {
            id: "t".into(),
            project_id: "p".into(),
            provider: ProviderKind::Claude,
            title: "Fix bug".into(),
            session_id: None,
            model: None,
            effort: None,
            access: Default::default(),
            messages: vec![],
            updated_at: 0,
            seed: None,
        };
        t.messages.push(Message::User { text: "fix\nthe bug".into(), attachments: vec![] });
        t.messages.push(Message::Assistant { text: "first".into() });
        t.messages.push(Message::Assistant { text: "done".into() });
        t.messages.push(Message::Changes { files: vec![FileChange { path: "a.rs".into(), added: 1, removed: 0 }] });
        let s = compact(&t);
        assert!(s.contains("Asked: fix the bug") && s.contains("Result: done") && !s.contains("first"));
        assert!(s.contains("Files changed: a.rs"));
    }
}
