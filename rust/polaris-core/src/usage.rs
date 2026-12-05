//! Claude subscription usage: how much of the 5-hour session and the weekly
//! limit is used. Same read Claude Code's own `/usage` does: the OAuth token in
//! `~/.claude/.credentials.json` is sent to Anthropic's usage endpoint, nowhere
//! else. `curl` does the HTTPS (no extra crate); the token goes over stdin so it
//! never shows up in the process list. Read-only: the token file is not changed,
//! and an expired token is reported, not refreshed (Claude Code refreshes it).

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::PathBuf;
use tokio::io::AsyncWriteExt;

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub label: String,
    /// 0..=100.
    pub used: f32,
    /// Unix seconds.
    pub resets_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub plan: Option<String>,
    pub windows: Vec<Window>,
    pub fetched_at: u64,
}

fn credentials_path() -> PathBuf {
    let home = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::platform::home().join(".claude"));
    home.join(".credentials.json")
}

pub async fn fetch() -> Result<Usage> {
    let raw = std::fs::read_to_string(credentials_path()).context("Not signed in to Claude Code (no credentials found)")?;
    let creds: Value = serde_json::from_str(&raw).context("Could not read Claude Code's credentials")?;
    let oauth = &creds["claudeAiOauth"];
    let token = oauth["accessToken"].as_str().context("Claude Code is signed in without a subscription (no usage to show)")?;
    if let Some(exp) = oauth["expiresAt"].as_u64() {
        if exp / 1000 < crate::model::now_secs() {
            bail!("The Claude sign-in has expired. Run Claude Code once to refresh it.");
        }
    }
    let plan = oauth["subscriptionType"].as_str().map(str::to_owned);
    let (code, body) = get_with_token(
        token,
        "https://api.anthropic.com/api/oauth/usage",
        &["anthropic-beta: oauth-2025-04-20"],
        "Claude Code",
    )
    .await?;
    if code != "200" {
        bail!("Anthropic answered {code} for the usage request");
    }
    parse(&body, plan)
}

/// A read-only HTTPS GET with a bearer token, through `curl`: returns the
/// status code and body.
pub(crate) async fn get_with_token(token: &str, url: &str, headers: &[&str], owner: &str) -> Result<(String, String)> {
    // The token goes into a curl config file on stdin: a quote, backslash or
    // line break in it would end the header and add options of its own.
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '\\') {
        bail!("{owner}'s sign-in token looks malformed. Sign in again.");
    }
    let mut config = format!("header = \"Authorization: Bearer {token}\"\nheader = \"Accept: application/json\"\n");
    for h in headers {
        config.push_str(&format!("header = \"{h}\"\n"));
    }
    let mut child = crate::platform::acmd("curl")
        // `-q` first: ignore ~/.curlrc. `--proto =https`: never follow a redirect to another scheme.
        .args(["-q", "-sS", "-m", "15", "--proto", "=https", "--config", "-", "-w", "\n%{http_code}", url])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("curl is needed to read usage and was not found")?;
    child.stdin.take().context("curl stdin")?.write_all(config.as_bytes()).await?;
    let out = child.wait_with_output().await?;
    if !out.status.success() {
        bail!("Could not reach {url} ({})", String::from_utf8_lossy(&out.stderr).trim());
    }
    let body = String::from_utf8_lossy(&out.stdout);
    let (json, code) = body.rsplit_once('\n').unwrap_or((&body, ""));
    Ok((code.trim().to_owned(), json.to_owned()))
}

pub fn parse(json: &str, plan: Option<String>) -> Result<Usage> {
    let v: Value = serde_json::from_str(json).context("Unexpected usage response")?;
    let mut windows = vec![];
    for (key, label) in [
        ("five_hour", "Session (5 h)"),
        ("seven_day", "Weekly"),
        ("seven_day_sonnet", "Weekly · Sonnet"),
        ("seven_day_opus", "Weekly · Opus"),
    ] {
        let w = &v[key];
        if let Some(used) = w["utilization"].as_f64() {
            windows.push(Window {
                label: label.to_owned(),
                used: (used as f32).clamp(0.0, 100.0),
                resets_at: w["resets_at"].as_str().and_then(parse_iso),
            });
        }
    }
    if windows.is_empty() {
        bail!("No usage limits reported for this account");
    }
    Ok(Usage { plan, windows, fetched_at: crate::model::now_secs() })
}

/// `2026-11-12T21:20:00.489985+00:00` to unix seconds.
pub(crate) fn parse_iso(s: &str) -> Option<u64> {
    let (date, rest) = s.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let time: String = rest.chars().take(8).collect();
    let mut t = time.split(':').map(|p| p.parse::<i64>().ok());
    let (hh, mm, ss) = (t.next()??, t.next()??, t.next()??);
    let tail = &rest[8.min(rest.len())..];
    let tail = tail.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match tail.chars().next() {
        Some(sign @ ('+' | '-')) => {
            let (oh, om) = tail[1..].split_once(':').unwrap_or((&tail[1..], "0"));
            let secs = oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60;
            if sign == '+' { secs } else { -secs }
        }
        _ => 0,
    };
    // Days from civil (Howard Hinnant).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss - offset).ok()
}

/// Unix seconds to ISO 8601 (UTC), for tests that need a recent timestamp.
#[cfg(test)]
pub(crate) fn tests_iso(secs: u64) -> String {
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days since 1970 to a calendar date (Howard Hinnant's `civil_from_days`).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z", rest / 3600, rest / 60 % 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_to_unix() {
        assert_eq!(parse_iso("1970-01-02T00:00:00+00:00"), Some(86_400));
        assert_eq!(parse_iso("2026-11-12T21:20:00.489985+00:00"), parse_iso("2026-11-12T21:20:00+00:00"));
        assert_eq!(parse_iso("2000-03-01T01:00:00+01:00"), Some(951_868_800));
    }

    #[test]
    fn reads_windows() {
        let j = r#"{"five_hour":{"utilization":87.0,"resets_at":"2026-11-12T21:20:00.489985+00:00"},"seven_day":{"utilization":21.0,"resets_at":null},"seven_day_opus":null}"#;
        let u = parse(j, None).unwrap();
        assert_eq!(u.windows.len(), 2);
        assert_eq!(u.windows[0].used, 87.0);
        assert!(u.windows[0].resets_at.is_some() && u.windows[1].resets_at.is_none());
    }
}
