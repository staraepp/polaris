use crate::model::*;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Polaris's data folder: `$POLARIS_HOME`, else `~/.polaris`.
pub fn home_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("POLARIS_HOME") {
        return PathBuf::from(p);
    }
    crate::platform::home().join(".polaris")
}

/// Creates `dir` (and parents) readable only by the owner. State holds whole
/// conversations, so other local users get no access. An existing folder is
/// left as it is.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    #[allow(unused_mut)]
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    // On Windows the user's profile is already closed to other users.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Writes a file readable only by the owner (0600), replacing any old copy.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(path)?;
    f.write_all(bytes)
}

/// All state lives in one JSON file, written atomically.
pub struct Store {
    path: PathBuf,
    pub state: State,
}

impl Store {
    pub fn open_default() -> Result<Self> {
        Self::open(home_dir().join("rust-state.json"))
    }

    pub fn open(path: PathBuf) -> Result<Self> {
        let state = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("{} is not valid state", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        Ok(Self { path, state })
    }

    pub fn save(&self) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            private_dir(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        write_private(&tmp, &serde_json::to_vec_pretty(&self.state)?)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn add_project(&mut self, path: &Path) -> Result<String> {
        let id = self.put_project(path)?;
        self.save()?;
        Ok(id)
    }

    /// `add_project` without saving, for adding several.
    pub(crate) fn put_project(&mut self, path: &Path) -> Result<String> {
        let path = path.canonicalize().with_context(|| format!("{}", path.display()))?;
        if let Some(existing) = self.state.projects.iter_mut().find(|p| p.path == path) {
            existing.hidden = false;
            return Ok(existing.id.clone());
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let id = new_id("project");
        self.state.projects.push(Project {
            id: id.clone(),
            name,
            path,
            hidden: false,
            isolated: self.state.settings.isolate_new_projects,
            remote: None,
            created_at: now_secs(),
            computer: false,
        });
        Ok(id)
    }

    pub fn add_remote_project(&mut self, host_id: &str, dir: &str) -> Result<String> {
        crate::remote::check_dir(dir)?;
        let dir = if dir.len() > 1 { dir.trim_end_matches('/') } else { dir };
        let at = RemoteDir { host_id: host_id.to_owned(), dir: dir.to_owned() };
        if let Some(existing) = self.state.projects.iter_mut().find(|p| p.remote.as_ref() == Some(&at)) {
            existing.hidden = false;
            let id = existing.id.clone();
            self.save()?;
            return Ok(id);
        }
        let name = dir.rsplit('/').next().filter(|n| !n.is_empty() && *n != "~").unwrap_or("remote").to_owned();
        let id = new_id("project");
        self.state.projects.push(Project {
            id: id.clone(),
            name,
            path: Path::new("/nonexistent/polaris-remote").join(&id),
            hidden: false,
            isolated: false,
            created_at: now_secs(),
            remote: Some(at),
            computer: false,
        });
        self.save()?;
        Ok(id)
    }

    pub fn project_mut(&mut self, id: &str) -> Option<&mut Project> {
        self.state.projects.iter_mut().find(|p| p.id == id)
    }

    pub fn set_hidden(&mut self, id: &str, hidden: bool) -> Result<()> {
        if let Some(p) = self.project_mut(id) {
            p.hidden = hidden;
        }
        self.save()
    }

    pub fn set_sandbox(&mut self, id: &str, on: bool) -> Result<()> {
        if let Some(p) = self.project_mut(id) {
            p.isolated = on;
        }
        self.save()
    }

    pub fn rename_project(&mut self, id: &str, name: String) -> Result<()> {
        if let Some(p) = self.project_mut(id) {
            p.name = name;
        }
        self.save()
    }

    /// Removes the project and its threads from Polaris. Never touches files on disk.
    pub fn delete_project(&mut self, id: &str) -> Result<()> {
        self.state.projects.retain(|p| p.id != id);
        self.state.threads.retain(|t| t.project_id != id);
        self.save()
    }

    /// The "Computer" project (your home folder), made the first time a computer thread is asked for.
    pub fn computer_project(&mut self) -> Result<String> {
        if let Some(p) = self.state.projects.iter_mut().find(|p| p.computer) {
            p.hidden = false;
            return Ok(p.id.clone());
        }
        let home = crate::platform::home();
        let id = new_id("project");
        self.state.projects.push(Project {
            id: id.clone(),
            name: "Computer".into(),
            path: home.canonicalize().unwrap_or(home),
            hidden: false,
            isolated: self.state.settings.isolate_new_projects,
            remote: None,
            created_at: now_secs(),
            computer: true,
        });
        self.save()?;
        Ok(id)
    }

    pub fn add_thread(&mut self, project_id: &str, provider: ProviderKind) -> Result<String> {
        let id = new_id("thread");
        self.state.threads.push(Thread::new(id.clone(), project_id.to_owned(), provider, "New thread".into(), now_secs()));
        self.save()?;
        Ok(id)
    }

    pub fn thread_mut(&mut self, id: &str) -> Option<&mut Thread> {
        self.state.threads.iter_mut().find(|t| t.id == id)
    }

    /// Adds another agent to a thread (to its lead, when `thread_id` is itself an added one):
    /// a thread of its own in the same project, shown as a tab of the lead.
    pub fn add_agent(&mut self, thread_id: &str, provider: ProviderKind) -> Result<String> {
        let lead_id = self.state.lead_of(thread_id).to_owned();
        let lead = self.state.threads.iter().find(|t| t.id == lead_id).context("That thread no longer exists.")?;
        let mut t = Thread::new(new_id("thread"), lead.project_id.clone(), provider, lead.title.clone(), now_secs());
        t.access = lead.access;
        t.worktree = lead.worktree.clone();
        t.lead = Some(lead_id);
        let id = t.id.clone();
        self.state.threads.push(t);
        self.save()?;
        Ok(id)
    }

    /// Deletes a thread, with the agents added to it.
    pub fn delete_thread(&mut self, id: &str) -> Result<()> {
        self.state.threads.retain(|t| t.id != id && t.lead.as_deref() != Some(id));
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("polaris-test-{name}-{}", new_id("x")));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn hide_delete_and_persist() {
        let dir = tmp("store");
        let proj = tmp("proj");
        let mut s = Store::open(dir.join("s.json")).unwrap();
        let id = s.add_project(&proj).unwrap();
        let t = s.add_thread(&id, ProviderKind::Claude).unwrap();
        assert_eq!(s.add_project(&proj).unwrap(), id, "same path is not duplicated");

        s.set_hidden(&id, true).unwrap();
        let s2 = Store::open(dir.join("s.json")).unwrap();
        assert!(s2.state.projects[0].hidden);
        assert_eq!(s2.state.threads.len(), 1);

        // Adding a hidden project again brings it back.
        s.add_project(&proj).unwrap();
        assert!(!s.state.projects[0].hidden);

        s.delete_project(&id).unwrap();
        assert!(s.state.projects.is_empty() && s.state.threads.is_empty());
        assert!(s.thread_mut(&t).is_none());
        assert!(proj.exists(), "deleting never touches the folder");
    }

    #[test]
    fn agents_join_a_thread() {
        let dir = tmp("crew");
        let proj = tmp("crew-proj");
        let mut s = Store::open(dir.join("s.json")).unwrap();
        let p = s.add_project(&proj).unwrap();
        let lead = s.add_thread(&p, ProviderKind::Claude).unwrap();
        let other = s.add_thread(&p, ProviderKind::Claude).unwrap();
        let checkout = crate::model::WorktreeRef { path: proj.join("checkout"), branch: "feature".into(), base: None };
        s.thread_mut(&lead).unwrap().worktree = Some(checkout.clone());
        let a = s.add_agent(&lead, ProviderKind::Codex).unwrap();
        // Adding from an added agent joins the same lead, not a chain.
        let b = s.add_agent(&a, ProviderKind::OpenCode).unwrap();
        assert_eq!(s.thread_mut(&b).unwrap().worktree.as_ref(), Some(&checkout));
        let ids = |s: &Store, id: &str| s.state.crew(id).iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&s, &lead), [lead.clone(), a.clone(), b.clone()]);
        assert_eq!(ids(&s, &b), ids(&s, &lead), "any agent finds the whole crew");
        assert_eq!(s.state.lead_of(&b), lead);
        assert_eq!(ids(&s, &other), vec![other.clone()]);
        let reopened = Store::open(dir.join("s.json")).unwrap();
        assert_eq!(ids(&reopened, &a), ids(&s, &lead), "kept in the state file");

        s.delete_thread(&a).unwrap();
        assert_eq!(ids(&s, &lead), [lead.clone(), b.clone()], "removing one agent keeps the others");
        s.delete_thread(&lead).unwrap();
        assert!(s.thread_mut(&b).is_none(), "deleting the thread deletes its agents");
        assert!(s.thread_mut(&other).is_some());
    }

    #[test]
    fn one_computer_project() {
        let dir = tmp("computer");
        let mut s = Store::open(dir.join("s.json")).unwrap();
        let a = s.computer_project().unwrap();
        assert_eq!(s.computer_project().unwrap(), a, "made once");
        let p = &s.state.projects[0];
        assert!(p.computer && p.name == "Computer" && p.remote.is_none());
        let s2 = Store::open(dir.join("s.json")).unwrap();
        assert!(s2.state.projects[0].computer, "kept in the state file");
    }
}

impl Store {
    pub fn add_doc(&mut self) -> Result<String> {
        let id = new_id("doc");
        self.state.docs.push(Doc { id: id.clone(), title: "Untitled".into(), text: String::new(), updated_at: now_secs() });
        self.save()?;
        Ok(id)
    }

    pub fn doc_mut(&mut self, id: &str) -> Option<&mut Doc> {
        self.state.docs.iter_mut().find(|d| d.id == id)
    }

    pub fn delete_doc(&mut self, id: &str) -> Result<()> {
        self.state.docs.retain(|d| d.id != id);
        self.save()
    }
}
