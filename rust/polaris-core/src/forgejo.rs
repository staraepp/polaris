//! Forgejo (and Gitea-compatible) servers, for pull requests.
//!
//! Sign-in is the Forgejo CLI's (`fj`, codeberg.org/forgejo-contrib/forgejo-cli): Polaris reads
//! the token `fj auth login` stored in its `keys.json` and never writes that file. When the server
//! refuses an expired token, `fj whoami` is run once so `fj` refreshes it itself, then the request
//! is tried again. Requests go to the server's REST API (`/api/v1`) with `curl`, HTTPS only; the
//! token travels in a curl config on stdin, never on the command line.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;

/// Whether the Forgejo CLI is on `PATH`.
pub fn fj_found() -> bool {
    crate::sandbox::find_in_path("fj", &std::env::var("PATH").unwrap_or_default()).is_some()
}

/// Where `fj` keeps its sign-ins.
fn keys_path() -> PathBuf {
    crate::platform::fj_keys_path()
}

/// `(host, token)` of every sign-in in a `keys.json`. Hosts are written as `fj` writes them:
/// the server's host, with a port or sub-path when it has one (`git.example.com`).
pub fn parse_keys(json: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return vec![] };
    v["hosts"].as_object().into_iter().flatten().filter_map(|(host, login)| Some((host.clone(), login["token"].as_str().filter(|t| !t.is_empty())?.to_owned()))).collect()
}

fn read_keys() -> Vec<(String, String)> {
    std::fs::read_to_string(keys_path()).map(|s| parse_keys(&s)).unwrap_or_default()
}

/// The servers `fj` is signed in to.
pub fn known_hosts() -> Vec<String> {
    read_keys().into_iter().map(|(h, _)| h).collect()
}

/// The server (as `fj` names it) that `url` without its scheme starts with, longest first.
pub fn host_of<'h>(rest: &str, hosts: &'h [String]) -> Option<&'h String> {
    hosts.iter().filter(|h| rest.len() > h.len() && rest.starts_with(h.as_str()) && rest.as_bytes()[h.len()] == b'/').max_by_key(|h| h.len())
}

/// `(host, owner/name)` from a remote address on one of `hosts`: `https://host/o/r(.git)`,
/// `git@host:o/r.git` or `ssh://git@host(:port)/o/r`. SSH remotes match on the host name alone.
pub fn remote_repo(url: &str, hosts: &[String]) -> Option<(String, String)> {
    let u = url.trim();
    let (host, path) = if let Some(rest) = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")) {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
        let host = host_of(rest, hosts)?;
        (host.clone(), &rest[host.len() + 1..])
    } else {
        // ssh://[user@]host[:port]/o/r or [user@]host:o/r
        let (name, path) = match u.strip_prefix("ssh://") {
            Some(rest) => {
                let rest = rest.split_once('@').map_or(rest, |(_, h)| h);
                let (hp, path) = rest.split_once('/')?;
                (hp.split(':').next()?, path)
            }
            None => {
                let rest = u.split_once('@').map_or(u, |(_, h)| h);
                let (name, path) = rest.split_once(':')?;
                (name, path)
            }
        };
        let host = hosts.iter().find(|h| h.split(['/', ':']).next() == Some(name))?;
        (host.clone(), path)
    };
    let mut parts = path.trim_end_matches('/').split('/');
    let (owner, name) = (parts.next()?, parts.next()?.trim_end_matches(".git"));
    if parts.next().is_some() || !valid(owner) || !valid(name) {
        return None;
    }
    Some((host, format!("{owner}/{name}")))
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
}

/// `(host, owner/name, number)` from a pull request's page: `https://host/o/r/pulls/5`.
pub fn pull_address(url: &str, hosts: &[String]) -> Option<(String, String, u64)> {
    let rest = url.strip_prefix("https://")?;
    let host = host_of(rest, hosts)?;
    let (repo, number) = rest[host.len() + 1..].trim_end_matches('/').split_once("/pulls/")?;
    let number = number.split(['/', '#', '?']).next()?.parse().ok()?;
    let mut parts = repo.split('/');
    let (o, n) = (parts.next()?, parts.next()?);
    (parts.next().is_none() && valid(o) && valid(n)).then(|| (host.clone(), format!("{o}/{n}"), number))
}

/// Escapes a value for a double-quoted string in a curl config file.
fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

async fn token(host: &str) -> Result<String> {
    read_keys().into_iter().find(|(h, _)| h == host).map(|(_, t)| t).with_context(|| format!("Not signed in to {host}. Run: fj -H {host} auth login"))
}

/// Lets `fj` refresh an expired sign-in (it writes its own file).
async fn refresh(host: &str) {
    let mut cmd = crate::platform::acmd("fj");
    cmd.args(["-H", host, "whoami"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(30), cmd.status()).await;
}

async fn send(host: &str, token: &str, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, String)> {
    if !token.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '\\') {
        bail!("The fj sign-in for {host} looks malformed. Sign in again: fj -H {host} auth login");
    }
    let url = format!("https://{host}/api/v1/{}", path.trim_start_matches('/'));
    let mut config = format!("header = \"Authorization: token {token}\"\nheader = \"Accept: application/json\"\nrequest = {}\nurl = {}\n", quoted(method), quoted(&url));
    if let Some(b) = body {
        config.push_str("header = \"Content-Type: application/json\"\n");
        config.push_str(&format!("data-binary = {}\n", quoted(&b.to_string())));
    }
    let mut child = crate::platform::acmd("curl")
        // `-q` first: ignore ~/.curlrc. `--proto =https`: never follow a redirect to another scheme.
        .args(["-q", "-sS", "-m", "60", "--proto", "=https", "--config", "-", "-w", "\n%{http_code}"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("curl is needed for Forgejo pull requests and was not found")?;
    child.stdin.take().context("curl stdin")?.write_all(config.as_bytes()).await?;
    let out = child.wait_with_output().await?;
    if !out.status.success() {
        bail!("Could not reach {host} ({})", String::from_utf8_lossy(&out.stderr).trim());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = text.rsplit_once('\n').unwrap_or((&text, ""));
    Ok((code.trim().parse().unwrap_or(0), body.to_owned()))
}

/// Calls the server's API and returns the raw answer. An expired sign-in is refreshed by `fj`
/// once; an error answer becomes its `message`.
pub async fn call(host: &str, method: &str, path: &str, body: Option<&Value>) -> Result<String> {
    let mut code_body = send(host, &token(host).await?, method, path, body).await?;
    if code_body.0 == 401 {
        refresh(host).await;
        code_body = send(host, &token(host).await?, method, path, body).await?;
    }
    let (code, text) = code_body;
    if (200..300).contains(&code) {
        return Ok(text);
    }
    let said = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["message"].as_str().map(str::to_owned)).filter(|m| !m.trim().is_empty());
    match code {
        401 => bail!("{host} refused the fj sign-in. Sign in again: fj -H {host} auth login"),
        404 => bail!("{host}: not found{}", said.map(|m| format!(" ({m})")).unwrap_or_default()),
        _ => bail!("{host} answered {code}{}", said.map(|m| format!(": {m}")).unwrap_or_default()),
    }
}

/// `call`, read as JSON.
pub async fn json(host: &str, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
    let text = call(host, method, path, body).await?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).with_context(|| format!("Unexpected answer from {host}"))
}

/// The variable that carries the token to git's credential helper.
pub const GIT_TOKEN_ENV: &str = "POLARIS_FORGEJO_TOKEN";

/// Git options that sign in to `host` with the token in `GIT_TOKEN_ENV`. Your own helpers are
/// left out, so none of them saves a token that `fj` will replace. Git asks this helper only for
/// `https://` addresses on that server, so the token goes nowhere else.
pub fn git_sign_in(host: &str) -> [String; 4] {
    // Git looks sign-ins up by server; `fj` also names a sub-path.
    let server = host.split('/').next().unwrap_or(host);
    let helper = format!("!f() {{ if test \"$1\" = get; then echo username=oauth2; echo \"password=${GIT_TOKEN_ENV}\"; fi; }}; f");
    ["-c".into(), "credential.helper=".into(), "-c".into(), format!("credential.https://{server}.helper={helper}")]
}

/// A token `host` accepts now: asks it who you are first, which lets `fj` refresh an expired one.
pub async fn working_token(host: &str) -> Result<String> {
    get(host, "user").await?;
    token(host).await
}

pub async fn get(host: &str, path: &str) -> Result<Value> {
    json(host, "GET", path, None).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosts() -> Vec<String> {
        vec!["git.buwryy.net".into(), "example.org/git".into(), "codeberg.org".into()]
    }

    #[test]
    fn keys_give_hosts_and_tokens() {
        let json = r#"{"hosts":{"git.buwryy.net":{"type":"OAuth","token":"abc","refresh_token":"r","expires_at":[2026,1,0,0,0,0,0,0,0]},"codeberg.org":{"type":"Application","token":"xyz"},"empty":{"type":"Application","token":""}},"aliases":{},"default_ssh":[]}"#;
        let mut k = parse_keys(json);
        k.sort();
        assert_eq!(k, vec![("codeberg.org".into(), "xyz".into()), ("git.buwryy.net".into(), "abc".into())]);
        assert!(parse_keys("not json").is_empty());
    }

    #[test]
    fn remotes_on_known_servers() {
        let h = hosts();
        let want = Some(("git.buwryy.net".to_owned(), "arthur/polaris".to_owned()));
        assert_eq!(remote_repo("https://git.buwryy.net/arthur/polaris.git", &h), want);
        assert_eq!(remote_repo("https://arthur@git.buwryy.net/arthur/polaris/", &h), want);
        assert_eq!(remote_repo("git@git.buwryy.net:arthur/polaris.git", &h), want);
        assert_eq!(remote_repo("ssh://git@git.buwryy.net:2222/arthur/polaris.git", &h), want);
        assert_eq!(remote_repo("https://example.org/git/o/r", &h), Some(("example.org/git".into(), "o/r".into())));
        assert_eq!(remote_repo("https://github.com/o/r", &h), None);
        assert_eq!(remote_repo("https://git.buwryy.net.evil.com/o/r", &h), None);
        assert_eq!(remote_repo("https://git.buwryy.net/o/r/extra", &h), None);
    }

    #[test]
    fn pull_addresses() {
        let h = hosts();
        assert_eq!(pull_address("https://git.buwryy.net/arthur/polaris/pulls/12", &h), Some(("git.buwryy.net".into(), "arthur/polaris".into(), 12)));
        assert_eq!(pull_address("https://example.org/git/o/r/pulls/3#issuecomment-1", &h), Some(("example.org/git".into(), "o/r".into(), 3)));
        assert_eq!(pull_address("https://github.com/o/r/pull/3", &h), None);
        assert_eq!(pull_address("http://git.buwryy.net/o/r/pulls/3", &h), None);
    }

    #[test]
    fn git_signs_in_to_that_server_only() {
        use std::io::Write;
        let ask = |host: &str, url: &str| {
            let mut child = std::process::Command::new("git")
                .args(git_sign_in(host))
                .args(["credential", "fill"])
                .env(GIT_TOKEN_ENV, "s3cret")
                .env("GIT_TERMINAL_PROMPT", "0")
                // An empty askpass: never open a dialog on the machine running the tests.
                .env("GIT_ASKPASS", "")
                .env("SSH_ASKPASS", "")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(format!("url={url}\n\n").as_bytes()).unwrap();
            String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
        };
        assert!(ask("git.buwryy.net", "https://git.buwryy.net/a/p.git").contains("password=s3cret"));
        assert!(ask("git.buwryy.net", "https://arthur@git.buwryy.net/a/p.git").contains("password=s3cret"));
        assert!(ask("example.org/git", "https://example.org/git/o/r").contains("password=s3cret"));
        assert!(ask("example.org:3000", "https://example.org:3000/o/r").contains("password=s3cret"));
        for other in ["http://git.buwryy.net/a/p.git", "https://github.com/a/p.git", "https://git.buwryy.net.evil.com/a/p"] {
            assert!(!ask("git.buwryy.net", other).contains("s3cret"), "{other}");
        }
        assert!(!git_sign_in("git.buwryy.net").concat().contains("s3cret"), "the token is never on the command line");
    }

    #[test]
    fn config_strings_cannot_break_out() {
        assert_eq!(quoted("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    }
}
