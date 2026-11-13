//! Creating projects: clone a repository (GitHub, GitLab, ... or any URL) or make a new folder.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Stdio;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    GitHub,
    GitLab,
    Bitbucket,
    Forgejo,
    Azure,
    Url,
}

impl Host {
    pub fn label(self) -> &'static str {
        match self {
            Host::GitHub => "GitHub",
            Host::GitLab => "GitLab",
            Host::Bitbucket => "Bitbucket",
            Host::Forgejo => "Forgejo / Gitea",
            Host::Azure => "Azure DevOps",
            Host::Url => "Git URL",
        }
    }

    /// What to type, as in the Electron app's Add project flow.
    pub fn hint(self) -> &'static str {
        match self {
            Host::GitHub => "owner/repo",
            Host::GitLab => "group/project",
            Host::Bitbucket => "workspace/repository",
            Host::Forgejo => "https://host/owner/repo",
            Host::Azure => "https://dev.azure.com/org/project/_git/repo",
            Host::Url => "URL",
        }
    }
}

fn looks_like_url(s: &str) -> bool {
    s.contains("://") || s.starts_with("git@") || s.starts_with("ssh://")
}

/// The clone URL for what the user typed. A full URL is always used as is.
pub fn clone_url(host: Host, input: &str) -> Result<String> {
    let input = input.trim().trim_end_matches('/');
    if input.is_empty() {
        bail!("Enter a repository");
    }
    // A leading dash would be read by `git clone` as an option (for example
    // `--upload-pack=<command>`), and whitespace or control characters never
    // belong in a clone URL.
    if input.starts_with('-') || input.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("That is not a valid repository");
    }
    if looks_like_url(input) {
        return Ok(input.to_owned());
    }
    let valid = input.split('/').count() >= 2;
    let base = match host {
        Host::GitHub => "https://github.com/",
        Host::GitLab => "https://gitlab.com/",
        Host::Bitbucket => "https://bitbucket.org/",
        Host::Forgejo | Host::Azure | Host::Url => bail!("Enter the full clone URL"),
    };
    if !valid {
        bail!("Use the form {}", host.hint());
    }
    Ok(format!("{base}{input}.git"))
}

/// Folder name git would use: the last path segment without `.git`.
pub fn dir_name(url: &str) -> String {
    let last = url.trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or("repo");
    last.strip_suffix(".git").unwrap_or(last).to_owned()
}

pub fn expand_home(p: &str) -> PathBuf {
    let p = p.trim();
    match p.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None if p == "~" => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()),
        None => PathBuf::from(p),
    }
}

/// Clones into `<parent>/<name>` and returns that folder. Never prompts for credentials.
pub async fn clone_repo(host: Host, input: &str, parent: &Path) -> Result<PathBuf> {
    let url = clone_url(host, input)?;
    std::fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let name = dir_name(&url);
    if name.is_empty() || name == "." || name == ".." {
        bail!("Cannot tell a folder name from that URL");
    }
    let dest = parent.join(name);
    if dest.exists() && std::fs::read_dir(&dest).map(|mut d| d.next().is_some()).unwrap_or(false) {
        bail!("{} already exists and is not empty", dest.display());
    }
    let mut cmd = tokio::process::Command::new("git");
    // `--` ends option parsing; the protocol allowlist blocks `ext::` (runs a
    // command) and other transports a pasted URL could use.
    cmd.arg("clone").arg("--").arg(&url).arg(&dest).env("GIT_TERMINAL_PROMPT", "0").env("GIT_ALLOW_PROTOCOL", "https:http:ssh:git:file").stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let out = cmd.output().await.context("git is not installed")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("git clone failed");
        bail!("{}", last.trim());
    }
    Ok(dest)
}

/// Creates `<parent>/<name>` (and runs `git init` when asked).
pub fn create_folder(parent: &Path, name: &str, git_init: bool) -> Result<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        bail!("Enter a folder name");
    }
    let dest = parent.join(name);
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    std::fs::create_dir_all(&dest)?;
    if git_init {
        let _ = std::process::Command::new("git").arg("init").arg("-q").arg(&dest).status();
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(clone_url(Host::GitHub, "staraepp/polaris").unwrap(), "https://github.com/staraepp/polaris.git");
        assert_eq!(clone_url(Host::GitLab, "g/p").unwrap(), "https://gitlab.com/g/p.git");
        assert_eq!(clone_url(Host::Url, "git@host:o/r.git").unwrap(), "git@host:o/r.git");
        assert!(clone_url(Host::GitHub, "justname").is_err());
        assert!(clone_url(Host::Forgejo, "o/r").is_err());
        assert_eq!(dir_name("https://github.com/a/b.git"), "b");
        assert_eq!(dir_name("git@host:o/r.git"), "r");
    }

    #[test]
    fn refuses_option_injection_and_odd_input() {
        assert!(clone_url(Host::Url, "--upload-pack=touch /tmp/x://").is_err());
        assert!(clone_url(Host::Url, "-c core.sshCommand=x://y").is_err());
        assert!(clone_url(Host::GitHub, "--config=a/b").is_err());
        assert!(clone_url(Host::Url, "https://host/a b").is_err());
        assert!(clone_url(Host::Url, "https://host/a\nb").is_err());
        assert!(clone_url(Host::GitHub, "a/b").is_ok());
    }
}
