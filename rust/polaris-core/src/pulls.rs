//! Pull requests, through the GitHub CLI the user is already signed in to.
//! Listing and reading never change anything; the actions run only when asked.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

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
    let mut child = Command::new(program)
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
    let status = Command::new("git").arg("-C").arg(&dir).args(["status", "--porcelain", "--untracked-files=no"]).output().await?;
    if !status.status.success() {
        bail!("This project is not a git repository.");
    }
    if !status.stdout.is_empty() {
        bail!("Commit or stash your changes first: checking out would carry them to another branch.");
    }
    gh(&dir, &["pr", "checkout", url], None).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
