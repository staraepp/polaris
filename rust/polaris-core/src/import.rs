//! Brings threads over from the Electron app's database (`statev2.sqlite`).
//! The source is only ever read: the database and its WAL are copied to a
//! temp folder first, and queried there with the `sqlite3` CLI.

use crate::model::*;
use crate::store::Store;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn default_db() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".polaris/userdata/statev2.sqlite")
}

fn query<T: for<'de> Deserialize<'de>>(db: &Path, sql: &str) -> Result<Vec<T>> {
    let out = Command::new("sqlite3").args(["-readonly", "-json"]).arg(db).arg(sql).output().context("sqlite3 is not installed")?;
    if !out.status.success() {
        bail!("sqlite3: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    if out.stdout.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(vec![]);
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

#[derive(Deserialize)]
struct P {
    project_id: String,
    title: String,
    workspace_root: String,
}
#[derive(Deserialize)]
struct T {
    thread_id: String,
    project_id: String,
    title: String,
    default_provider: String,
    updated_at: String,
    native: Option<String>,
}
#[derive(Deserialize)]
struct M {
    thread_id: String,
    role: String,
    text: Option<String>,
}

/// ISO-8601 (`2026-11-09T20:16:16.485Z`) to unix seconds, without a date crate.
fn iso_secs(s: &str) -> u64 {
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let (y, m, d) = (n(0, 4), n(5, 7), n(8, 10));
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    (days * 86400 + n(11, 13) * 3600 + n(14, 16) * 60 + n(17, 19)).max(0) as u64
}

/// What an import found and did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Projects the Electron app has (not deleted there).
    pub found: usize,
    /// Projects that were not in Polaris yet.
    pub added: Vec<String>,
    /// Projects Polaris already had (their new threads are still brought over).
    pub already: usize,
    /// Projects whose folder no longer exists, by name.
    pub missing: Vec<String>,
    pub threads: usize,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Found {} project(s): {} added", self.found, self.added.len())?;
        if self.already > 0 {
            write!(f, ", {} already here", self.already)?;
        }
        if !self.missing.is_empty() {
            write!(f, ", {} skipped because the folder is gone ({})", self.missing.len(), self.missing.join(", "))?;
        }
        write!(f, ". {} new thread(s).", self.threads)
    }
}

/// Imports every project the Electron app has, with their threads (user and
/// assistant text). Running it again only adds what is new.
pub fn from_electron(store: &mut Store, source: &Path) -> Result<Report> {
    if !source.exists() {
        bail!("{} does not exist", source.display());
    }
    let tmp = std::env::temp_dir().join(new_id("polaris-import"));
    // Owner-only: the copy holds whole conversations and /tmp is shared.
    crate::store::private_dir(&tmp)?;
    let db = tmp.join("state.sqlite");
    std::fs::copy(source, &db)?;
    for ext in ["-wal", "-shm"] {
        let mut s = source.as_os_str().to_owned();
        s.push(ext);
        if Path::new(&s).exists() {
            let mut d = db.as_os_str().to_owned();
            d.push(ext);
            let _ = std::fs::copy(&s, &d);
        }
    }
    let result = (|| -> Result<Report> {
        let projects: Vec<P> = query(&db, "select project_id,title,workspace_root from projection_projects where deleted_at is null")?;
        let threads: Vec<T> = query(
            &db,
            "select t.thread_id,t.project_id,t.title,t.default_provider,t.updated_at, \
             (select json_extract(p.payload_json,'$.nativeThreadRef.nativeId') from orchestration_v2_projection_provider_threads p \
              where p.thread_id=t.thread_id order by p.updated_at desc limit 1) as native \
             from orchestration_v2_projection_threads t where t.deleted_at is null and t.archived_at is null",
        )?;
        let messages: Vec<M> = query(
            &db,
            "select thread_id, role, json_extract(payload_json,'$.text') as text from orchestration_v2_projection_messages \
             where role in ('user','assistant') order by created_at, message_id",
        )?;

        let mut report = Report { found: projects.len(), ..Default::default() };
        for p in &projects {
            let path = PathBuf::from(&p.workspace_root);
            if !path.exists() {
                report.missing.push(p.title.clone());
                continue;
            }
            // A project Polaris already has keeps its name and its hidden state.
            let existing = path.canonicalize().ok().and_then(|c| store.state.projects.iter().find(|x| x.path == c).map(|x| x.id.clone()));
            let pid = match existing {
                Some(id) => {
                    report.already += 1;
                    id
                }
                None => {
                    let id = store.add_project(&path)?;
                    store.rename_project(&id, p.title.clone())?;
                    report.added.push(p.title.clone());
                    id
                }
            };
            for t in threads.iter().filter(|t| t.project_id == p.project_id) {
                let id = format!("e-{}", t.thread_id);
                if store.state.threads.iter().any(|x| x.id == id) {
                    continue;
                }
                let provider = if t.default_provider.to_lowercase().contains("codex") { ProviderKind::Codex } else { ProviderKind::Claude };
                let native = t.native.clone().filter(|n| !n.is_empty() && !n.contains("pending") && !n.contains('%'));
                let msgs = messages
                    .iter()
                    .filter(|m| m.thread_id == t.thread_id)
                    .filter_map(|m| {
                        let text = m.text.clone().filter(|x| !x.trim().is_empty())?;
                        Some(if m.role == "user" { Message::User { text, attachments: vec![] } } else { Message::Assistant { text } })
                    })
                    .collect();
                store.state.threads.push(Thread {
                    id,
                    project_id: pid.clone(),
                    provider,
                    title: t.title.clone(),
                    session_id: native,
                    model: None,
                    effort: None,
                    access: Default::default(),
                    messages: msgs,
                    updated_at: iso_secs(&t.updated_at),
                    seed: None,
                });
                report.threads += 1;
            }
        }
        store.save()?;
        Ok(report)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_parse() {
        assert_eq!(iso_secs("1970-01-02T00:00:00.000Z"), 86400);
        assert_eq!(iso_secs("2026-11-09T20:16:16.485Z"), 1794255376);
    }
}
