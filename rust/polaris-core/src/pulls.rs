//! Pull requests, through the GitHub CLI the user is already signed in to.
//! Listing and reading never change anything; the actions run only when asked.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Who {
    #[default]
    Everyone,
    Mine,
    ReviewRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    None,
    Passing,
    Pending,
    Failing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pull {
    pub project_id: String,
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub author: String,
    pub url: String,
    pub state: String,
    pub draft: bool,
    pub head: String,
    pub base: String,
    pub additions: u64,
    pub deletions: u64,
    pub updated_at: u64,
    pub review: String,
    pub checks: Checks,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub author: String,
    /// "commented", "approved", "changes requested".
    pub kind: String,
    pub body: String,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub url: String,
    pub body: String,
    /// (name, state) of each check.
    pub checks: Vec<(String, Checks)>,
    pub notes: Vec<Note>,
    /// (path, added, removed).
    pub files: Vec<(String, u64, u64)>,
    pub mergeable: String,
    pub diff: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Comment(String),
    Approve,
    Merge,
    Close,
    Reopen,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub pulls: Vec<Pull>,
    /// Why some projects could not be read, one line each.
    pub errors: Vec<String>,
}

fn check_state(c: &Value) -> Checks {
    // Check runs have status/conclusion; commit statuses have state.
    let verdict = c["conclusion"].as_str().filter(|s| !s.is_empty()).or(c["state"].as_str()).unwrap_or_default();
    match verdict {
        "SUCCESS" | "NEUTRAL" | "SKIPPED" => Checks::Passing,
        "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => Checks::Failing,
        _ => Checks::Pending,
    }
}

fn rollup(list: &Value) -> Checks {
    let states: Vec<Checks> = list.as_array().into_iter().flatten().map(check_state).collect();
    [Checks::Failing, Checks::Pending, Checks::Passing].into_iter().find(|s| states.contains(s)).unwrap_or(Checks::None)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn time(v: &Value) -> u64 {
    v.as_str().and_then(crate::usage::parse_iso).unwrap_or(0)
}

/// `https://host/owner/repo/pull/5` → `owner/repo`.
pub fn repository(url: &str) -> String {
    let path: Vec<&str> = url.split('/').skip(3).take(2).collect();
    path.join("/")
}

pub fn parse_list(json: &str, project_id: &str) -> Result<Vec<Pull>> {
    let v: Vec<Value> = serde_json::from_str(json).context("Unexpected answer from gh")?;
    Ok(v.iter()
        .map(|p| Pull {
            project_id: project_id.to_owned(),
            repository: repository(p["url"].as_str().unwrap_or_default()),
            number: p["number"].as_u64().unwrap_or(0),
            title: text(&p["title"]),
            author: text(&p["author"]["login"]),
            url: text(&p["url"]),
            state: text(&p["state"]).to_lowercase(),
            draft: p["isDraft"].as_bool().unwrap_or(false),
            head: text(&p["headRefName"]),
            base: text(&p["baseRefName"]),
            additions: p["additions"].as_u64().unwrap_or(0),
            deletions: p["deletions"].as_u64().unwrap_or(0),
            updated_at: time(&p["updatedAt"]),
            review: match p["reviewDecision"].as_str() {
                Some("APPROVED") => "Approved".into(),
                Some("CHANGES_REQUESTED") => "Changes requested".into(),
                Some("REVIEW_REQUIRED") => "Review required".into(),
                _ => String::new(),
            },
            checks: rollup(&p["statusCheckRollup"]),
        })
        .collect())
}

pub fn parse_detail(json: &str, url: &str, diff: String) -> Result<Detail> {
    let v: Value = serde_json::from_str(json).context("Unexpected answer from gh")?;
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    let mut notes: Vec<Note> = list("comments")
        .iter()
        .map(|c| Note { author: text(&c["author"]["login"]), kind: "commented".into(), body: text(&c["body"]), at: time(&c["createdAt"]) })
        .chain(list("reviews").iter().filter_map(|r| {
            let kind = match r["state"].as_str()? {
                "APPROVED" => "approved",
                "CHANGES_REQUESTED" => "requested changes",
                "COMMENTED" if !r["body"].as_str().unwrap_or_default().is_empty() => "reviewed",
                _ => return None,
            };
            Some(Note { author: text(&r["author"]["login"]), kind: kind.into(), body: text(&r["body"]), at: time(&r["submittedAt"]) })
        }))
        .collect();
    notes.sort_by_key(|n| n.at);
    Ok(Detail {
        url: url.to_owned(),
        body: text(&v["body"]),
        checks: list("statusCheckRollup").iter().map(|c| (c["name"].as_str().or(c["context"].as_str()).unwrap_or("check").to_owned(), check_state(c))).collect(),
        notes,
        files: list("files").iter().map(|f| (text(&f["path"]), f["additions"].as_u64().unwrap_or(0), f["deletions"].as_u64().unwrap_or(0))).collect(),
        mergeable: text(&v["mergeable"]),
        diff,
    })
}

async fn gh(dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<String> {
    let program = crate::sandbox::find_in_path("gh", &std::env::var("PATH").unwrap_or_default()).context("The GitHub CLI (gh) is not installed.")?;
    let mut child = crate::platform::acmd(program)
        .args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("could not start gh")?;
    if let Some(input) = stdin {
        child.stdin.take().context("gh stdin")?.write_all(input.as_bytes()).await?;
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), child.wait_with_output()).await.context("gh took too long")??;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("{}", err.lines().find(|l| !l.trim().is_empty()).unwrap_or("gh failed").trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Pull requests of every project folder that has a GitHub remote, newest first.
/// `projects` are (id, folder).
pub async fn list(projects: Vec<(String, PathBuf)>, state: State, who: Who) -> Listing {
    let state = match state {
        State::Open => "open",
        State::Merged => "merged",
        State::Closed => "closed",
    };
    let mut jobs = tokio::task::JoinSet::new();
    for (id, dir) in projects {
        jobs.spawn(async move {
            let mut args = vec!["pr", "list", "--state", state, "--limit", "30", "--json", "number,title,author,url,state,isDraft,headRefName,baseRefName,additions,deletions,updatedAt,reviewDecision,statusCheckRollup"];
            match who {
                Who::Everyone => {}
                Who::Mine => args.extend(["--author", "@me"]),
                Who::ReviewRequested => args.extend(["--search", "review-requested:@me"]),
            }
            let found = gh(&dir, &args, None).await.and_then(|j| parse_list(&j, &id));
            (dir, found)
        });
    }
    let mut out = Listing::default();
    while let Some(Ok((dir, found))) = jobs.join_next().await {
        match found {
            Ok(p) => out.pulls.extend(p),
            Err(e) => {
                let e = e.to_string();
                // Folders without a repository or a GitHub remote have no pull requests.
                if !["not a git repository", "no git remotes", "known GitHub host"].iter().any(|k| e.contains(k)) {
                    out.errors.push(format!("{}: {e}", dir.file_name().unwrap_or_default().to_string_lossy()));
                }
            }
        }
    }
    out.pulls.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.url.cmp(&b.url)));
    // Two folders of one repository list the same pull requests.
    let mut seen = std::collections::HashSet::new();
    out.pulls.retain(|p| seen.insert(p.url.clone()));
    out.errors.sort();
    out
}

fn checked(url: &str) -> Result<&str> {
    if url.starts_with("https://") && url.contains("/pull/") { Ok(url) } else { bail!("Not a pull request address: {url}") }
}

pub async fn detail(dir: PathBuf, url: String) -> Result<Detail> {
    let url_ = checked(&url)?;
    let view_args = ["pr", "view", url_, "--json", "body,comments,reviews,files,statusCheckRollup,mergeable"];
    let diff_args = ["pr", "diff", url_];
    let view = gh(&dir, &view_args, None).await?;
    let diff = gh(&dir, &diff_args, None).await.unwrap_or_else(|e| format!("The diff could not be read: {e}"));
    parse_detail(&view, &url, diff)
}

pub async fn act(dir: PathBuf, url: String, action: Action) -> Result<()> {
    let url = checked(&url)?;
    match action {
        Action::Comment(body) => gh(&dir, &["pr", "comment", url, "--body-file", "-"], Some(&body)).await?,
        Action::Approve => gh(&dir, &["pr", "review", url, "--approve"], None).await?,
        Action::Merge => gh(&dir, &["pr", "merge", url, "--merge"], None).await?,
        Action::Close => gh(&dir, &["pr", "close", url], None).await?,
        Action::Reopen => gh(&dir, &["pr", "reopen", url], None).await?,
    };
    Ok(())
}

/// Switches the project folder to the pull request's branch. Refuses over
/// uncommitted work.
pub async fn checkout(dir: PathBuf, url: String) -> Result<()> {
    let url = checked(&url)?;
    let status = crate::platform::acmd("git").arg("-C").arg(&dir).args(["status", "--porcelain", "--untracked-files=no"]).output().await?;
    if !status.status.success() {
        bail!("This project is not a git repository.");
    }
    if !status.stdout.is_empty() {
        bail!("Commit or stash your changes first: checking out would carry them to another branch.");
    }
    gh(&dir, &["pr", "checkout", url], None).await?;
    Ok(())
}

// ------------------------------------------------------------ new pull requests

/// Whether the GitHub CLI is on `PATH`.
pub fn gh_found() -> bool {
    crate::sandbox::find_in_path("gh", &std::env::var("PATH").unwrap_or_default()).is_some()
}

/// What a new pull request from a folder would hold, read with git only
/// (nothing is fetched: the base is as of the last fetch).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub gh: bool,
    /// The branch checked out now.
    pub branch: String,
    /// The remote pushed to: the branch's upstream remote, else `origin`.
    pub remote: String,
    /// The repository's default branch, the suggested base.
    pub base: String,
    /// Branches on the remote, for picking another base.
    pub bases: Vec<String>,
    /// Commits on this branch that the base lacks, newest first.
    pub commits: Vec<crate::git::Commit>,
    /// What those commits change, against where the branch left the base.
    pub files: Vec<crate::model::FileChange>,
    /// Uncommitted changes in the folder.
    pub uncommitted: Vec<crate::model::FileChange>,
    /// `owner/name` of the GitHub repository the folder was cloned from (its
    /// `origin`), the default target. `None` when that is not on GitHub.
    pub origin_repo: Option<String>,
    /// `owner/name` of the GitHub repository the branch is pushed to (`remote`).
    pub push_repo: Option<String>,
    /// The commit where this branch left the base: the target repository must have it.
    pub fork_point: Option<String>,
    /// Git has no name or email to sign a commit with (`user.name`, `user.email`).
    pub needs_identity: bool,
}

impl Outline {
    /// On the base branch itself: the pull request needs a branch of its own.
    pub fn needs_branch(&self, base: &str) -> bool {
        self.branch == base || self.branch == "HEAD"
    }

    /// A title to start from: the one commit's subject, else the branch name in words.
    pub fn suggested_title(&self) -> String {
        match self.commits.as_slice() {
            [one] => one.subject.clone(),
            _ if self.needs_branch(&self.base) => String::new(),
            _ => {
                let name = self.branch.rsplit('/').next().unwrap_or(&self.branch).replace(['-', '_'], " ");
                let mut c = name.trim().chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }
        }
    }

    /// A description to start from: the commits, oldest first, as a list.
    pub fn suggested_body(&self) -> String {
        if self.commits.len() < 2 {
            return String::new();
        }
        self.commits.iter().rev().map(|c| format!("- {}", c.subject)).collect::<Vec<_>>().join("\n")
    }
}

/// A branch name from a title: `Fix the open folder button` → `fix-the-open-folder-button`.
pub fn branch_from_title(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 48 {
            break;
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn git_sync(dir: &Path, args: &[&str]) -> Option<String> {
    let out = crate::platform::cmd("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn numstat(out: &str) -> Vec<crate::model::FileChange> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            let (a, r, path) = (it.next()?, it.next()?, it.next()?);
            Some(crate::model::FileChange { path: path.to_owned(), added: a.parse().unwrap_or(0), removed: r.parse().unwrap_or(0) })
        })
        .collect()
}

/// `refs/remotes/origin/HEAD` → `main`, for `remote` `origin`.
fn default_branch(dir: &Path, remote: &str, bases: &[String]) -> String {
    let head = git_sync(dir, &["symbolic-ref", "--quiet", "--short", &format!("refs/remotes/{remote}/HEAD")]);
    if let Some(b) = head.as_deref().and_then(|h| h.strip_prefix(&format!("{remote}/"))) {
        return b.to_owned();
    }
    ["main", "master", "trunk", "develop"].into_iter().find(|b| bases.iter().any(|x| x == b)).map(str::to_owned).or_else(|| bases.first().cloned()).unwrap_or_else(|| "main".into())
}

/// Reads what a pull request from `dir` against `base` (the default branch
/// when `None`) would hold. Blocking; run it off the UI thread.
pub fn outline(dir: &Path, base: Option<&str>) -> Result<Outline> {
    let branch = git_sync(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).context("This folder is not a git repository.")?;
    let remotes = git_sync(dir, &["remote"]).unwrap_or_default();
    let upstream_remote = git_sync(dir, &["config", &format!("branch.{branch}.remote")]);
    let remote = upstream_remote
        .filter(|r| remotes.lines().any(|l| l == r))
        .or_else(|| remotes.lines().find(|l| *l == "origin").map(str::to_owned))
        .or_else(|| remotes.lines().next().map(str::to_owned))
        .context("This repository has no remote to push to. Add one first (git remote add origin …).")?;
    let prefix = format!("{remote}/");
    let bases: Vec<String> = git_sync(dir, &["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", &format!("refs/remotes/{remote}")])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix(&prefix))
        .filter(|b| *b != "HEAD")
        .map(str::to_owned)
        .collect();
    let base = base.map(str::to_owned).unwrap_or_else(|| default_branch(dir, &remote, &bases));
    // Compare with the remote's copy of the base when there is one, else the local branch.
    let against = [format!("{remote}/{base}"), base.clone()].into_iter().find(|r| git_sync(dir, &["rev-parse", "--verify", "--quiet", r]).is_some());
    let (commits, files) = match &against {
        Some(a) => {
            let format = "--format=%h\u{1f}%s\u{1f}%an\u{1f}%cr";
            let log = git_sync(dir, &["log", "-n", "50", format, &format!("{a}..HEAD")]).unwrap_or_default();
            let commits = log
                .lines()
                .filter_map(|l| {
                    let mut it = l.split('\u{1f}');
                    Some(crate::git::Commit { hash: it.next()?.to_owned(), subject: it.next()?.to_owned(), author: it.next()?.to_owned(), when: it.next()?.to_owned() })
                })
                .collect();
            (commits, numstat(&git_sync(dir, &["diff", "--numstat", &format!("{a}...HEAD")]).unwrap_or_default()))
        }
        None => (vec![], vec![]),
    };
    let fork_point = against.as_deref().and_then(|a| git_sync(dir, &["merge-base", a, "HEAD"])).filter(|h| !h.is_empty());
    let repo_of = |name: &str| git_sync(dir, &["remote", "get-url", name]).as_deref().and_then(github_repo);
    let origin_repo = repo_of("origin").or_else(|| repo_of(&remote));
    let push_repo = repo_of(&remote);
    let needs_identity = git_sync(dir, &["var", "GIT_COMMITTER_IDENT"]).is_none();
    Ok(Outline { gh: gh_found(), branch, remote, base, bases, commits, files, uncommitted: crate::git::changes(dir), origin_repo, push_repo, fork_point, needs_identity })
}

// ------------------------------------------------------- the target repository

/// `owner/name` from a GitHub remote address: `https://github.com/o/r(.git)`,
/// `git@github.com:o/r.git` or `ssh://git@github.com/o/r`. `None` for other hosts.
pub fn github_repo(url: &str) -> Option<String> {
    let u = url.trim();
    let rest = u
        .strip_prefix("git@github.com:")
        .or_else(|| u.strip_prefix("ssh://git@github.com/"))
        .or_else(|| u.strip_prefix("ssh://github.com/"))
        .or_else(|| {
            let no_scheme = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://"))?;
            // A user name before the host (https://user@github.com/o/r).
            let host_path = no_scheme.rsplit_once('@').map_or(no_scheme, |(_, h)| h);
            host_path.strip_prefix("github.com/").or_else(|| host_path.strip_prefix("www.github.com/"))
        })?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let owner = parts.next()?;
    let name = parts.next()?.trim_end_matches(".git");
    valid_repo(owner, name).then(|| format!("{owner}/{name}"))
}

fn valid_repo(owner: &str, name: &str) -> bool {
    let ok = |s: &str, extra: &str| !s.is_empty() && s.len() <= 100 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    ok(owner, "-") && ok(name, "-._") && name != "." && name != ".."
}

/// What was typed as the target: `owner/name` or a GitHub address of it.
pub fn parse_repo_input(input: &str) -> Result<String, String> {
    let t = input.trim();
    if let Some(r) = github_repo(t) {
        return Ok(r);
    }
    let t = t.trim_end_matches('/').trim_end_matches(".git");
    match t.split_once('/') {
        Some((o, n)) if !n.contains('/') && valid_repo(o, n) => Ok(format!("{o}/{n}")),
        _ => Err(format!("“{}” is not a GitHub repository. Write owner/name or paste its github.com address.", input.trim())),
    }
}

/// A GitHub repository that passed the checks, as the dialog needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepoCheck {
    /// `owner/name` as GitHub writes it.
    pub repo: String,
    pub url: String,
    pub default_branch: String,
    pub branches: Vec<String>,
    /// The repository at the root of its fork network.
    pub network: String,
    pub fork_of: Option<String>,
    /// Your sign-in may push to this repository.
    pub push: bool,
    /// You may push to the repository the branch goes to; when not, the
    /// branch goes to your fork of it instead.
    pub can_push_branch: bool,
}

/// Reads `gh api repos/{repo}`; refuses what cannot take a pull request.
pub fn parse_repo_info(json: &str) -> Result<RepoCheck, String> {
    let v: Value = serde_json::from_str(json).map_err(|_| "GitHub sent an answer that could not be read.".to_owned())?;
    let repo = text(&v["full_name"]);
    if repo.is_empty() {
        return Err("GitHub did not describe the repository.".into());
    }
    if v["archived"].as_bool() == Some(true) {
        return Err(format!("{repo} is archived: it takes no pull requests."));
    }
    let default_branch = text(&v["default_branch"]);
    if default_branch.is_empty() || v["size"].as_u64() == Some(0) && v["pushed_at"].is_null() {
        return Err(format!("{repo} is empty: it has no branch to merge into."));
    }
    let network = Some(text(&v["source"]["full_name"])).filter(|s| !s.is_empty()).unwrap_or_else(|| repo.clone());
    let fork_of = Some(text(&v["parent"]["full_name"])).filter(|s| !s.is_empty());
    let push = v["permissions"]["push"].as_bool().unwrap_or(false);
    Ok(RepoCheck { url: text(&v["html_url"]), repo, default_branch, branches: vec![], network, fork_of, push, can_push_branch: push })
}

/// Checks that `repo` can take a pull request from this branch: it exists and
/// you can see it, is neither archived nor empty, is in the same fork network
/// as `push_repo` (where the branch goes), and has `fork_point`, the commit the
/// branch starts from, so it holds this project's history.
pub async fn check_repo(dir: PathBuf, repo: String, push_repo: Option<String>, fork_point: Option<String>) -> Result<RepoCheck, String> {
    let api = |path: String| {
        let dir = dir.clone();
        async move { gh(&dir, &["api", &path], None).await.map_err(|e| e.to_string()) }
    };
    let mut check = match api(format!("repos/{repo}")).await {
        Ok(json) => parse_repo_info(&json)?,
        Err(e) if e.contains("Not Found") || e.contains("404") => return Err(format!("{repo} was not found on GitHub, or your gh sign-in cannot see it.")),
        Err(e) => return Err(e),
    };
    let Some(push) = push_repo else {
        return Err("Your branch is pushed to a remote that is not on GitHub, so GitHub cannot open a pull request from it.".into());
    };
    if !push.eq_ignore_ascii_case(&check.repo) {
        let pushed = parse_repo_info(&api(format!("repos/{push}")).await?)?;
        if !pushed.network.eq_ignore_ascii_case(&check.network) {
            return Err(format!(
                "{} is not related to {push}, where your branch is pushed: GitHub only opens pull requests within one repository and its forks.",
                check.repo
            ));
        }
        check.can_push_branch = pushed.push;
    }
    if let Some(sha) = fork_point
        && api(format!("repos/{}/commits/{sha}", check.repo)).await.is_err()
    {
        return Err(format!(
            "{} does not have the commit your branch starts from ({}): it is not this project's repository.",
            check.repo,
            &sha[..sha.len().min(7)]
        ));
    }
    let names = api(format!("repos/{}/branches?per_page=100", check.repo)).await?;
    check.branches = serde_json::from_str::<Value>(&names).ok().and_then(|v| v.as_array().map(|a| a.iter().map(|b| text(&b["name"])).filter(|n| !n.is_empty()).collect())).unwrap_or_default();
    // The default branch first, then the rest as GitHub lists them.
    check.branches.retain(|b| b != &check.default_branch);
    check.branches.insert(0, check.default_branch.clone());
    Ok(check)
}

/// The remote of this folder that points at `repo` on GitHub, if any.
pub fn remote_for(dir: &Path, repo: &str) -> Option<String> {
    let remotes = git_sync(dir, &["remote"])?;
    remotes.lines().find(|r| git_sync(dir, &["remote", "get-url", r]).as_deref().and_then(github_repo).is_some_and(|g| g.eq_ignore_ascii_case(repo))).map(str::to_owned)
}

/// A name for a new remote: `fork`, else the GitHub login, else `fork-2`, ...
fn free_remote_name(taken: &[&str], login: &str) -> String {
    let mut names = vec!["fork".to_owned(), login.to_owned()];
    names.extend((2..).take(50).map(|n| format!("fork-{n}")));
    names.into_iter().find(|n| !taken.contains(&n.as_str())).unwrap_or_else(|| "fork-polaris".into())
}

/// Your fork of `upstream` on GitHub, made when you have none: GitHub's fork
/// call answers with the fork you already have, or makes one. `(owner/name, login)`.
async fn ensure_fork(dir: &Path, upstream: &str) -> Result<(String, String)> {
    let json = gh(dir, &["api", "-X", "POST", &format!("repos/{upstream}/forks")], None).await.context("GitHub could not make a fork")?;
    parse_fork(&json, upstream).map_err(anyhow::Error::msg)
}

/// The fork GitHub answered with, after checking it is one of `upstream`.
pub fn parse_fork(json: &str, upstream: &str) -> Result<(String, String), String> {
    let v: Value = serde_json::from_str(json).map_err(|_| "GitHub sent an answer about the fork that could not be read.".to_owned())?;
    let fork = text(&v["full_name"]);
    let login = text(&v["owner"]["login"]);
    let parent = text(&v["parent"]["full_name"]);
    let source = text(&v["source"]["full_name"]);
    if fork.is_empty() || login.is_empty() {
        return Err("GitHub did not say where the fork is.".into());
    }
    if ![parent.as_str(), source.as_str()].iter().any(|p| p.eq_ignore_ascii_case(upstream)) && !fork.eq_ignore_ascii_case(upstream) {
        return Err(format!("GitHub answered with {fork}, which is not a fork of {upstream}."));
    }
    Ok((fork, login))
}

/// What "Create pull request" does, chosen in the dialog.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The GitHub repository (`owner/name`) the pull request is opened in.
    pub repo: String,
    pub base: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
    /// Start this branch first (when on the base branch).
    pub new_branch: Option<String>,
    /// Commit every uncommitted change first, with the title as the message.
    pub commit: bool,
    /// Name and email to commit with, when git has none.
    pub identity: Option<(String, String)>,
    /// Also keep them for every repository (`git config --global`).
    pub save_identity: bool,
    /// You cannot push to the branch's repository: push to your fork of it
    /// (made when you have none) and open the pull request from there.
    pub via_fork: bool,
}

/// Why a name and email cannot sign a commit, if they cannot.
pub fn check_identity(name: &str, email: &str) -> Result<(), String> {
    let bad = |s: &str| s.chars().any(|c| c.is_control() || c == '<' || c == '>');
    if name.trim().is_empty() || bad(name) {
        return Err("Write the name to sign the commit with.".into());
    }
    let e = email.trim();
    match e.split_once('@') {
        Some((user, host)) if !user.is_empty() && host.contains('.') && !bad(e) && !e.contains(char::is_whitespace) => Ok(()),
        _ => Err(format!("“{e}” is not an email address.")),
    }
}

/// A name and a private email for commits, from the GitHub account `gh` is
/// signed in to: its name (else login) and its `…@users.noreply.github.com` address.
pub async fn github_identity(dir: PathBuf) -> Result<(String, String)> {
    let v: Value = serde_json::from_str(&gh(&dir, &["api", "user"], None).await?)?;
    let login = text(&v["login"]);
    let id = v["id"].as_u64().context("GitHub did not say who you are")?;
    let name = Some(text(&v["name"])).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| login.clone());
    Ok((name, format!("{id}+{login}@users.noreply.github.com")))
}

/// Why a plan cannot run, before anything is changed.
pub fn check_plan(outline: &Outline, plan: &Plan) -> Result<(), String> {
    if !outline.gh {
        return Err("The GitHub CLI (gh) was not found. Install it from cli.github.com and sign in with gh auth login.".into());
    }
    if plan.title.trim().is_empty() {
        return Err("Give the pull request a title.".into());
    }
    if plan.repo.trim().is_empty() {
        return Err("Pick the GitHub repository the pull request goes to.".into());
    }
    if outline.push_repo.is_none() {
        return Err(format!("Your branch is pushed to {}, which is not on GitHub.", outline.remote));
    }
    if plan.base.trim().is_empty() {
        return Err("Pick the branch to merge into.".into());
    }
    match &plan.new_branch {
        Some(b) if b.trim().is_empty() => return Err("Name the new branch.".into()),
        Some(b) if b == &plan.base => return Err(format!("The new branch needs another name than {}.", plan.base)),
        Some(b) if b.starts_with('-') || b.contains(char::is_whitespace) || b.contains("..") => return Err(format!("{b} is not a valid branch name.")),
        None if outline.needs_branch(&plan.base) => return Err(format!("You are on {}: name a new branch for the pull request.", plan.base)),
        _ => {}
    }
    if plan.commit && !outline.uncommitted.is_empty() && outline.needs_identity {
        match &plan.identity {
            Some((name, email)) => check_identity(name, email)?,
            None => return Err("Git has no name and email to sign the commit with: fill them in.".into()),
        }
    }
    if outline.commits.is_empty() && !(plan.commit && !outline.uncommitted.is_empty()) {
        return Err(format!("Nothing to propose: this branch has no commits that {} lacks.", plan.base));
    }
    Ok(())
}

async fn git_run(dir: &Path, args: &[&str], secs: u64) -> Result<String> {
    let out = crate::platform::acmd("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        // Never wait on a password prompt nobody can see.
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(std::time::Duration::from_secs(secs), out).await.context("git took too long")??;
    if !out.status.success() {
        // Git says some things ("nothing to commit") on stdout.
        let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let line = text.lines().rev().find(|l| !l.trim().is_empty() && !l.starts_with("hint:")).unwrap_or("git failed").trim().to_owned();
        let step = args.iter().find(|a| !a.starts_with('-') && !a.contains('=')).copied().unwrap_or_default();
        bail!("git {step}: {line}");
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Starts the branch and commits if asked, pushes the branch, and opens the
/// pull request with `gh`. Returns its address.
pub async fn create(dir: PathBuf, outline: Outline, plan: Plan) -> Result<String> {
    check_plan(&outline, &plan).map_err(anyhow::Error::msg)?;
    let commit = plan.commit && !outline.uncommitted.is_empty();
    // Everything that can be checked is checked before anything changes.
    let ident: Vec<String> = match plan.identity.as_ref().filter(|_| commit && outline.needs_identity) {
        Some((name, email)) => vec!["-c".into(), format!("user.name={}", name.trim()), "-c".into(), format!("user.email={}", email.trim())],
        None => vec![],
    };
    if let Some(b) = &plan.new_branch {
        git_run(&dir, &["check-ref-format", "--branch", b], 10).await.map_err(|_| anyhow::anyhow!("{b} is not a valid branch name."))?;
    }
    if commit {
        let mut args: Vec<&str> = ident.iter().map(String::as_str).collect();
        args.extend(["var", "GIT_COMMITTER_IDENT"]);
        git_run(&dir, &args, 10).await.map_err(|_| anyhow::anyhow!("Git has no name and email to sign the commit with: fill them in."))?;
        if plan.save_identity
            && let Some((name, email)) = &plan.identity
        {
            git_run(&dir, &["config", "--global", "user.name", name.trim()], 10).await?;
            git_run(&dir, &["config", "--global", "user.email", email.trim()], 10).await?;
        }
    }
    let mut branch = outline.branch.clone();
    if let Some(b) = &plan.new_branch {
        git_run(&dir, &["switch", "-c", b], 30).await?;
        branch = b.clone();
    }
    let moved = |e: anyhow::Error| if plan.new_branch.is_some() { anyhow::anyhow!("{e:#} (You are now on branch {branch}; your changes are kept. Try again.)") } else { e };
    // Only what is still uncommitted now: a second try after a failed push must not fail here.
    let pending = git_run(&dir, &["status", "--porcelain"], 30).await.map(|s| !s.trim().is_empty()).unwrap_or(true);
    if commit && pending {
        git_run(&dir, &["add", "-A"], 60).await.map_err(moved)?;
        let mut args: Vec<&str> = ident.iter().map(String::as_str).collect();
        args.extend(["commit", "-m", plan.title.trim()]);
        git_run(&dir, &args, 60).await.map_err(moved)?;
    }
    let refspec = format!("HEAD:refs/heads/{branch}");
    // The repository the branch ends up in, for naming the head.
    let pushed_to = if plan.via_fork {
        let upstream = outline.push_repo.clone().unwrap_or_default();
        let (fork, login) = ensure_fork(&dir, &upstream).await.map_err(moved)?;
        let remote = match remote_for(&dir, &fork) {
            Some(r) => r,
            None => {
                let remotes = git_sync(&dir, &["remote"]).unwrap_or_default();
                let name = free_remote_name(&remotes.lines().collect::<Vec<_>>(), &login);
                git_run(&dir, &["remote", "add", &name, &format!("https://github.com/{fork}.git")], 10).await.map_err(moved)?;
                name
            }
        };
        // A new fork takes GitHub a moment to be ready for pushes.
        let mut tries = 0;
        loop {
            match git_run(&dir, &["push", "-u", &remote, &refspec], 180).await {
                Ok(_) => break,
                Err(e) if tries < 5 && { let m = e.to_string(); m.contains("not found") || m.contains("404") || m.contains("403") } => {
                    tries += 1;
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                }
                Err(e) => return Err(moved(e)),
            }
        }
        Some(fork)
    } else {
        git_run(&dir, &["push", "-u", &outline.remote, &refspec], 180).await.map_err(moved)?;
        outline.push_repo.clone()
    };
    // From another repository (a fork) the head is named with its owner (`owner:branch`).
    let head = match pushed_to.as_deref().and_then(|p| p.split_once('/')) {
        Some((owner, _)) if !pushed_to.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&plan.repo)) => format!("{owner}:{branch}"),
        _ => branch.clone(),
    };
    let mut args = vec!["pr", "create", "--repo", plan.repo.as_str(), "--base", plan.base.as_str(), "--head", head.as_str(), "--title", plan.title.trim(), "--body-file", "-"];
    if plan.draft {
        args.push("--draft");
    }
    let out = gh(&dir, &args, Some(&plan.body)).await?;
    out.lines().rev().map(str::trim).find(|l| l.starts_with("https://")).map(str::to_owned).context("gh did not say where the pull request is")
}

// ------------------------------------------------- descriptions by an agent

/// Most diff text handed to the agent; the rest is cut with a note.
pub const DESCRIBE_DIFF_MAX: usize = 60_000;

/// The changes a pull request would carry, as one diff for the agent to read:
/// the branch's commits against the base and, when they will be committed
/// first, the uncommitted changes. Blocking.
pub fn describe_diff(dir: &Path, outline: &Outline, base: &str, with_uncommitted: bool) -> String {
    let remote_base = format!("{}/{base}", outline.remote);
    let against = [remote_base.as_str(), base].into_iter().find(|r| git_sync(dir, &["rev-parse", "--verify", "--quiet", r]).is_some());
    let mut out = String::new();
    if let Some(a) = against {
        out.push_str(&git_sync(dir, &["diff", "--stat", "--patch", &format!("{a}...HEAD")]).unwrap_or_default());
    }
    if with_uncommitted && !outline.uncommitted.is_empty() {
        out.push_str("\n\n# Not committed yet (will be committed with the pull request)\n");
        out.push_str(&crate::git::diff_text(dir, &outline.uncommitted));
    }
    cap(out, DESCRIBE_DIFF_MAX)
}

fn cap(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push_str("\n\n[diff cut here: too long to include whole]");
    }
    s
}

/// What the agent is asked: write the description, from the facts given, and nothing else.
pub fn describe_prompt(outline: &Outline, base: &str, branch: &str, title: &str, diff: &str) -> String {
    let commits: String = outline.commits.iter().rev().map(|c| format!("- {} {}\n", c.hash, c.subject)).collect();
    let title = if title.trim().is_empty() { "(none yet)" } else { title.trim() };
    format!(
        "Write the description for a GitHub pull request.\n\n\
         Reply with the description only, in GitHub Markdown: no preamble, no closing remarks, not wrapped in a code block. \
         Start with a short summary of what the change does and why, then a \"Changes\" list of the notable changes, \
         and add a \"Testing\" section only if the diff shows tests. Be concise and concrete; do not invent facts the diff does not show. \
         Do not edit files or run commands: everything needed is below.\n\n\
         Branch: {branch} → {base}\nTitle: {title}\n\nCommits:\n{commits}\nDiff:\n```diff\n{diff}\n```\n",
        commits = if commits.is_empty() { "(none yet)\n".to_owned() } else { commits },
    )
}

/// The agent's reply as a description: trimmed, and out of a code block if it wrapped itself in one.
pub fn clean_description(reply: &str) -> String {
    let t = reply.trim();
    if let Some(rest) = t.strip_prefix("```")
        && let Some((_lang, body)) = rest.split_once('\n')
        && let Some(inner) = body.trim_end().strip_suffix("```")
    {
        return inner.trim().to_owned();
    }
    t.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(subject: &str) -> crate::git::Commit {
        crate::git::Commit { hash: "abc".into(), subject: subject.into(), author: "a".into(), when: "now".into() }
    }

    #[test]
    fn a_new_pull_request_starts_from_the_branch() {
        let mut o = Outline { gh: true, branch: "fix/open-folder".into(), remote: "origin".into(), base: "main".into(), ..Default::default() };
        assert_eq!(o.suggested_title(), "Open folder");
        o.commits = vec![commit("Open folders with gio")];
        assert_eq!(o.suggested_title(), "Open folders with gio");
        assert_eq!(o.suggested_body(), "");
        o.commits.insert(0, commit("Second"));
        assert_eq!(o.suggested_body(), "- Open folders with gio\n- Second");
        assert_eq!(branch_from_title("Fix the “Open folder” button!"), "fix-the-open-folder-button");
        assert_eq!(branch_from_title("  "), "");
    }

    #[test]
    fn plans_are_checked_before_anything_changes() {
        let o = Outline { gh: true, branch: "main".into(), remote: "origin".into(), base: "main".into(), push_repo: Some("o/r".into()), ..Default::default() };
        let plan = Plan { repo: "o/r".into(), base: "main".into(), title: "T".into(), ..Default::default() };
        assert!(check_plan(&o, &plan).unwrap_err().contains("new branch"));
        let on_branch = Plan { new_branch: Some("fix".into()), ..plan.clone() };
        assert!(check_plan(&o, &on_branch).unwrap_err().contains("Nothing to propose"));
        let with_work = Outline { uncommitted: vec![crate::model::FileChange { path: "a".into(), added: 1, removed: 0 }], ..o.clone() };
        assert!(check_plan(&with_work, &Plan { commit: true, ..on_branch.clone() }).is_ok());
        assert!(check_plan(&with_work, &Plan { commit: true, new_branch: Some("main".into()), ..on_branch.clone() }).is_err());
        assert!(check_plan(&with_work, &Plan { commit: true, new_branch: Some("-x".into()), ..on_branch.clone() }).is_err());
        assert!(check_plan(&Outline { gh: false, ..with_work.clone() }, &Plan { commit: true, ..on_branch }).unwrap_err().contains("gh"));
        assert!(check_plan(&with_work, &Plan { title: " ".into(), ..plan.clone() }).unwrap_err().contains("title"));
        let to = Plan { commit: true, new_branch: Some("fix".into()), ..plan };
        assert!(check_plan(&with_work, &Plan { repo: String::new(), ..to.clone() }).unwrap_err().contains("repository"));
        assert!(check_plan(&Outline { push_repo: None, ..with_work }, &to).unwrap_err().contains("not on GitHub"));
    }

    #[test]
    fn the_agent_is_asked_for_the_description_only() {
        let o = Outline { branch: "fix".into(), remote: "origin".into(), base: "main".into(), commits: vec![commit("Second"), commit("First")], ..Default::default() };
        let p = describe_prompt(&o, "main", "fix", "Fix it", "+a");
        assert!(p.contains("Branch: fix → main") && p.contains("Title: Fix it") && p.contains("```diff\n+a\n```"));
        assert!(p.find("First").unwrap() < p.find("Second").unwrap(), "oldest commit first");
        assert!(describe_prompt(&o, "main", "fix", " ", "").contains("Title: (none yet)"));
        assert_eq!(clean_description("```markdown\n## Summary\nX\n```\n"), "## Summary\nX");
        assert_eq!(clean_description("  plain\n"), "plain");
        assert_eq!(cap("ééé".into(), 3), "é\n\n[diff cut here: too long to include whole]");
    }

    #[test]
    fn github_repositories_are_read_from_addresses() {
        for url in ["https://github.com/o/r.git", "https://github.com/o/r", "git@github.com:o/r.git", "ssh://git@github.com/o/r", "https://user@github.com/o/r/", "https://www.github.com/o/r"] {
            assert_eq!(github_repo(url).as_deref(), Some("o/r"), "{url}");
        }
        assert_eq!(github_repo("https://gitlab.com/o/r.git"), None);
        assert_eq!(github_repo("https://github.com/o"), None);
        assert_eq!(parse_repo_input(" staraepp/polaris ").unwrap(), "staraepp/polaris");
        assert_eq!(parse_repo_input("https://github.com/staraepp/polaris/pulls").unwrap(), "staraepp/polaris");
        assert!(parse_repo_input("polaris").is_err());
        assert!(parse_repo_input("a/b/c").is_err());
        assert!(parse_repo_input("-x/y").is_err());
        assert!(parse_repo_input("o/r; rm").is_err());
    }

    #[test]
    fn repositories_that_cannot_take_a_pull_request_are_refused() {
        let ok = parse_repo_info(r#"{"full_name":"me/r","html_url":"https://github.com/me/r","default_branch":"main","size":10,"pushed_at":"2026-01-01T00:00:00Z","archived":false,"source":{"full_name":"up/r"},"parent":{"full_name":"up/r"}}"#).unwrap();
        assert_eq!((ok.repo.as_str(), ok.default_branch.as_str(), ok.network.as_str(), ok.fork_of.as_deref()), ("me/r", "main", "up/r", Some("up/r")));
        let own = parse_repo_info(r#"{"full_name":"up/r","default_branch":"main","size":1}"#).unwrap();
        assert_eq!(own.network, "up/r", "a repository that is no fork is its own network");
        assert!(parse_repo_info(r#"{"full_name":"a/b","default_branch":"main","archived":true}"#).unwrap_err().contains("archived"));
        assert!(parse_repo_info(r#"{"full_name":"a/b","default_branch":"","size":0,"pushed_at":null}"#).unwrap_err().contains("empty"));
        assert!(parse_repo_info("not json").is_err());
    }

    #[test]
    fn commits_need_a_name_and_an_email() {
        assert!(check_identity("Ann", "1+ann@users.noreply.github.com").is_ok());
        assert!(check_identity(" ", "a@b.c").is_err());
        assert!(check_identity("Ann", "ann").is_err());
        assert!(check_identity("Ann", "a b@c.d").is_err());
        assert!(check_identity("Ann <x>", "a@b.c").is_err());
        let o = Outline { gh: true, branch: "fix".into(), remote: "origin".into(), base: "main".into(), push_repo: Some("o/r".into()), needs_identity: true, uncommitted: vec![crate::model::FileChange { path: "a".into(), added: 1, removed: 0 }], ..Default::default() };
        let plan = Plan { repo: "o/r".into(), base: "main".into(), title: "T".into(), commit: true, ..Default::default() };
        assert!(check_plan(&o, &plan).unwrap_err().contains("name and email"));
        assert!(check_plan(&o, &Plan { identity: Some(("Ann".into(), "a@b.c".into())), ..plan.clone() }).is_ok());
        assert!(check_plan(&o, &Plan { commit: false, ..plan }).unwrap_err().contains("Nothing to propose"), "no commit, no identity needed");
    }

    #[test]
    fn pushing_rights_are_read_and_forks_get_a_free_remote_name() {
        let r = parse_repo_info(r#"{"full_name":"up/r","default_branch":"main","size":1,"permissions":{"pull":true,"push":false}}"#).unwrap();
        assert!(!r.push && !r.can_push_branch);
        let r = parse_repo_info(r#"{"full_name":"up/r","default_branch":"main","size":1,"permissions":{"push":true}}"#).unwrap();
        assert!(r.push && r.can_push_branch);
        assert_eq!(free_remote_name(&["origin"], "me"), "fork");
        assert_eq!(free_remote_name(&["origin", "fork"], "me"), "me");
        assert_eq!(free_remote_name(&["origin", "fork", "me"], "me"), "fork-2");
    }

    #[test]
    fn forks_are_read_from_githubs_answer() {
        let ok = r#"{"full_name":"me/polaris","owner":{"login":"me"},"parent":{"full_name":"up/polaris"},"source":{"full_name":"up/polaris"}}"#;
        assert_eq!(parse_fork(ok, "up/polaris").unwrap(), ("me/polaris".to_owned(), "me".to_owned()));
        let deep = r#"{"full_name":"me/p","owner":{"login":"me"},"parent":{"full_name":"mid/p"},"source":{"full_name":"up/p"}}"#;
        assert!(parse_fork(deep, "up/p").is_ok() && parse_fork(deep, "mid/p").is_ok());
        assert!(parse_fork(r#"{"full_name":"me/x","owner":{"login":"me"}}"#, "up/p").unwrap_err().contains("not a fork"));
        assert!(parse_fork("{}", "up/p").is_err());
    }

    #[test]
    fn numstat_lines_become_file_changes() {
        let f = numstat("3\t1\tsrc/a.rs\n-\t-\tlogo.png\n");
        assert_eq!((f[0].path.as_str(), f[0].added, f[0].removed), ("src/a.rs", 3, 1));
        assert_eq!((f[1].added, f[1].removed), (0, 0));
    }

    #[test]
    fn outline_reads_a_real_repository() {
        let root = std::env::temp_dir().join(format!("polaris-pr-{}", std::process::id()));
        let (origin, work) = (root.join("origin.git"), root.join("work"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&work).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args)
                .env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t")
                .output().unwrap().status.success();
            assert!(ok, "git {args:?}");
        };
        git(&root, &["init", "--bare", "-b", "main", origin.to_str().unwrap()]);
        git(&work, &["init", "-b", "main"]);
        git(&work, &["remote", "add", "origin", origin.to_str().unwrap()]);
        std::fs::write(work.join("a.txt"), "one\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-m", "First"]);
        git(&work, &["push", "-u", "origin", "main"]);
        git(&work, &["switch", "-c", "feature/two-things"]);
        std::fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
        git(&work, &["commit", "-am", "Add two"]);
        std::fs::write(work.join("b.txt"), "new\n").unwrap();

        let o = outline(&work, None).unwrap();
        assert_eq!((o.branch.as_str(), o.remote.as_str(), o.base.as_str()), ("feature/two-things", "origin", "main"));
        assert_eq!(o.bases, ["main"]);
        assert_eq!((o.origin_repo.as_deref(), o.push_repo.as_deref()), (None, None), "a local origin is not GitHub");
        assert_eq!(o.fork_point.as_deref().map(str::len), Some(40));
        git(&work, &["remote", "add", "mine", "git@github.com:me/work.git"]);
        assert_eq!(remote_for(&work, "Me/Work").as_deref(), Some("mine"));
        assert_eq!(remote_for(&work, "other/work"), None);
        git(&work, &["remote", "remove", "mine"]);
        assert_eq!(o.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), ["Add two"]);
        assert_eq!((o.files.len(), o.files[0].added), (1, 1));
        assert_eq!(o.uncommitted.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["b.txt"]);
        assert!(!o.needs_branch("main"));
        let d = describe_diff(&work, &o, "main", true);
        assert!(d.contains("+two") && d.contains("b.txt"), "{d}");
        assert!(!describe_diff(&work, &o, "main", false).contains("b.txt"));

        // From the base branch: a new branch, the work committed, pushed; then
        // gh refuses (no GitHub remote, or no gh at all) and says so.
        git(&work, &["stash", "-u"]);
        git(&work, &["switch", "main"]);
        git(&work, &["stash", "pop"]);
        let o = outline(&work, None).unwrap();
        assert!(o.needs_branch("main") && o.commits.is_empty());
        let plan = Plan { repo: "o/r".into(), base: "main".into(), title: "Add b".into(), new_branch: Some("add-b".into()), commit: true, identity: Some(("T".into(), "t@t.io".into())), ..Default::default() };
        let o_needed = o.needs_identity;
        let o = Outline { gh: true, push_repo: Some("o/r".into()), ..o };
        let r = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(create(work.clone(), o, plan));
        assert!(r.is_err());
        let pushed = std::process::Command::new("git").arg("-C").arg(&origin).args(["log", "--format=%s", "add-b"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&pushed.stdout).lines().next(), Some("Add b"));
        let author = std::process::Command::new("git").arg("-C").arg(&origin).args(["log", "-1", "--format=%an <%ae>", "add-b"]).output().unwrap();
        let author = String::from_utf8_lossy(&author.stdout).trim().to_owned();
        assert!(author == "T <t@t.io>" || !o_needed, "signed with the given name: {author}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_gh_answers() {
        let list = r#"[{"number":7,"title":"T","author":{"login":"a"},"url":"https://github.com/o/r/pull/7","state":"OPEN","isDraft":false,"headRefName":"h","baseRefName":"main","additions":3,"deletions":1,"updatedAt":"2026-11-01T10:00:00Z","reviewDecision":"APPROVED","statusCheckRollup":[{"status":"COMPLETED","conclusion":"SUCCESS"},{"status":"IN_PROGRESS","conclusion":""}]}]"#;
        let p = &parse_list(list, "x").unwrap()[0];
        assert_eq!((p.repository.as_str(), p.state.as_str(), p.checks, p.review.as_str()), ("o/r", "open", Checks::Pending, "Approved"));
        assert!(p.updated_at > 0);
        let view = r#"{"body":"b","comments":[{"author":{"login":"c"},"body":"hi","createdAt":"2026-11-02T00:00:00Z"}],"reviews":[{"author":{"login":"d"},"state":"APPROVED","body":"","submittedAt":"2026-11-01T00:00:00Z"},{"author":{"login":"e"},"state":"COMMENTED","body":""}],"files":[{"path":"a","additions":1,"deletions":0}],"statusCheckRollup":[{"context":"ci","state":"FAILURE"}],"mergeable":"MERGEABLE"}"#;
        let d = parse_detail(view, &p.url, String::new()).unwrap();
        assert_eq!(d.notes.iter().map(|n| n.author.as_str()).collect::<Vec<_>>(), ["d", "c"]);
        assert_eq!(d.checks, [("ci".to_owned(), Checks::Failing)]);
        assert!(checked("--repo=x").is_err() && checked(&p.url).is_ok());
    }
}
