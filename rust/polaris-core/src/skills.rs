//! Lists Claude Code / Codex skills (`SKILL.md` with `name` and `description` frontmatter).

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

/// Reads `name:` and `description:` from the frontmatter block.
pub fn parse_frontmatter(text: &str) -> Option<(String, String)> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let (mut name, mut desc) = (None, String::new());
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        if let Some(v) = l.strip_prefix("name:") {
            name = Some(v.trim().trim_matches('"').to_owned());
        } else if let Some(v) = l.strip_prefix("description:") {
            desc = v.trim().trim_matches('"').to_owned();
        }
    }
    Some((name?, desc))
}

fn scan(dir: &Path, out: &mut Vec<Skill>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let file = e.path().join("SKILL.md");
        if let Ok(text) = std::fs::read_to_string(&file) {
            if let Some((name, description)) = parse_frontmatter(&text) {
                out.push(Skill { name, description, path: file });
            }
        }
    }
}

/// Personal skills plus each project's own.
pub fn list(home: &Path, projects: &[PathBuf]) -> Vec<Skill> {
    let mut out = vec![];
    scan(&home.join(".claude/skills"), &mut out);
    scan(&home.join(".codex/skills"), &mut out);
    scan(&home.join(".config/opencode/skills"), &mut out);
    scan(&home.join(".agents/skills"), &mut out);
    scan(&home.join(".codex/skills/.system"), &mut out);
    for p in projects {
        scan(&p.join(".claude/skills"), &mut out);
        scan(&p.join(".agents/skills"), &mut out);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter() {
        let t = "---\nname: demo\ndescription: \"Does a thing\"\n---\nbody";
        assert_eq!(parse_frontmatter(t), Some(("demo".into(), "Does a thing".into())));
        assert_eq!(parse_frontmatter("no frontmatter"), None);
    }
}
