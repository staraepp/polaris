//! Installing, updating and signing in to the agent CLIs. Installing runs the
//! maker's own installer, exactly the command the UI shows first.

use crate::model::ProviderKind;
use crate::provider::locate;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

const LIMIT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Install,
    Update,
}

/// The maker's installer. Each puts the program in the home folder; none needs
/// root or administrator rights.
pub fn install_command(p: ProviderKind) -> &'static str {
    if cfg!(windows) {
        match p {
            ProviderKind::Claude => "irm https://claude.ai/install.ps1 | iex",
            ProviderKind::Codex => "irm https://chatgpt.com/codex/install.ps1 | iex",
            // OpenCode publishes no Windows script; this needs Node.js.
            ProviderKind::OpenCode => "npm install -g opencode-ai",
            ProviderKind::Antigravity => "irm https://antigravity.google/cli/install.ps1 | iex",
            ProviderKind::Cursor => "irm 'https://cursor.com/install?win32=true' | iex",
            ProviderKind::Grok => "irm https://x.ai/cli/unified/install.ps1 | iex",
            ProviderKind::Pi => "irm https://pi.dev/install.ps1 | iex",
            ProviderKind::Acp => "",
        }
    } else {
        match p {
            ProviderKind::Claude => "curl -fsSL https://claude.ai/install.sh | bash",
            ProviderKind::Codex => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
            ProviderKind::OpenCode => "curl -fsSL https://opencode.ai/install | bash",
            ProviderKind::Antigravity => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
            ProviderKind::Cursor => "curl -fsSL https://cursor.com/install | bash",
            ProviderKind::Grok => "curl -fsSL https://x.ai/cli/unified/install.sh | bash",
            // Runs on Node.js, which must be there already (22.19 or newer).
            ProviderKind::Pi => "curl -fsSL https://pi.dev/install.sh | sh",
            ProviderKind::Acp => "",
        }
    }
}

/// The shell that runs [`install_command`], and what it needs.
fn installer(p: ProviderKind) -> (Command, &'static [&'static str]) {
    let script = install_command(p);
    if cfg!(windows) {
        let mut c = crate::platform::acmd("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"]).arg(format!("$ErrorActionPreference = 'Stop'; {script}"));
        (c, if matches!(p, ProviderKind::OpenCode | ProviderKind::Pi) { &["powershell", "npm"] } else { &["powershell"] })
    } else {
        let mut c = crate::platform::acmd("bash");
        // Without pipefail a failed download would count as success.
        c.arg("-c").arg(format!("set -o pipefail; {script}"));
        (c, if p == ProviderKind::Pi { &["bash", "curl", "npm"] } else { &["bash", "curl"] })
    }
}

fn update_arg(p: ProviderKind) -> &'static str {
    match p {
        ProviderKind::OpenCode => "upgrade",
        _ => "update",
    }
}

/// What the action runs, as shown to the user before it does.
pub fn shown(p: ProviderKind, action: Action) -> String {
    match action {
        Action::Install => install_command(p).to_owned(),
        Action::Update => format!("{} {}", p.binary(), update_arg(p)),
    }
}

pub fn login_args(p: ProviderKind) -> &'static [&'static str] {
    match p {
        ProviderKind::Codex | ProviderKind::Antigravity | ProviderKind::Cursor | ProviderKind::Grok | ProviderKind::Acp => &["login"],
        // Pi signs in to one provider at a time, picked inside it with /login.
        ProviderKind::Pi => &[],
        ProviderKind::Claude | ProviderKind::OpenCode => &["auth", "login"],
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Auth {
    /// With how, when the CLI says. Never an address or a key.
    SignedIn(String),
    SignedOut,
    Unknown,
}

/// Reads what the CLI's own status command printed.
pub fn parse_auth(p: ProviderKind, out: &str, ok: bool) -> Auth {
    match p {
        ProviderKind::Claude => {
            let Some(v) = out.find('{').and_then(|i| serde_json::from_str::<serde_json::Value>(&out[i..]).ok()) else { return Auth::Unknown };
            match v["loggedIn"].as_bool() {
                Some(true) => Auth::SignedIn(v["subscriptionType"].as_str().map(|s| format!("{s} plan")).unwrap_or_default()),
                Some(false) => Auth::SignedOut,
                None => Auth::Unknown,
            }
        }
        ProviderKind::Codex => {
            if out.contains("Not logged in") {
                return Auth::SignedOut;
            }
            match out.lines().find_map(|l| l.trim().strip_prefix("Logged in ")) {
                // An API key follows a dash, partly masked: leave it out.
                Some(how) if ok => Auth::SignedIn(how.split(" - ").next().unwrap_or_default().to_owned()),
                _ => Auth::Unknown,
            }
        }
        // "Signed in as <address> (Google OAuth)." Only the method is kept, never the address.
        ProviderKind::Acp => Auth::Unknown,
        ProviderKind::Antigravity => {
            let lower = out.to_ascii_lowercase();
            if ok && lower.contains("signed in") {
                let how = out.rsplit_once('(').and_then(|(_, r)| r.split_once(')')).map(|(m, _)| m.trim().to_owned()).unwrap_or_default();
                Auth::SignedIn(how)
            } else if lower.contains("not signed in") || (!ok && lower.contains("sign in")) {
                Auth::SignedOut
            } else {
                Auth::Unknown
            }
        }
        // "Logged in as <address>": the address is dropped.
        ProviderKind::Cursor => {
            if out.contains("Not logged in") {
                Auth::SignedOut
            } else if ok && out.contains("Logged in") {
                Auth::SignedIn(String::new())
            } else {
                Auth::Unknown
            }
        }
        // `grok models` starts with "You are logged in with grok.com." or that you are not.
        ProviderKind::Grok => {
            let lower = out.to_ascii_lowercase();
            if lower.contains("not authenticated") || lower.contains("not logged in") {
                Auth::SignedOut
            } else if ok && lower.contains("logged in") {
                Auth::SignedIn(String::new())
            } else {
                Auth::Unknown
            }
        }
        // Read from its model list instead (`check`).
        ProviderKind::Pi => Auth::Unknown,
        ProviderKind::OpenCode => {
            if out.contains("No authenticated") || out.split(|c: char| !c.is_alphanumeric() && c != ' ').any(|part| part.trim() == "0 credentials") {
                Auth::SignedOut
            } else if ok && !out.trim().is_empty() {
                Auth::SignedIn(String::new())
            } else {
                Auth::Unknown
            }
        }
    }
}

async fn output(program: &Path, args: &[&str]) -> Option<(String, bool)> {
    let mut c = crate::platform::acmd(program);
    c.args(args).env("PATH", crate::sandbox::path_for(program)).stdin(Stdio::null()).kill_on_drop(true);
    let o = tokio::time::timeout(Duration::from_secs(20), c.output()).await.ok()?.ok()?;
    Some((format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.success()))
}

#[derive(Clone, Debug)]
pub struct Status {
    pub provider: ProviderKind,
    pub path: Option<PathBuf>,
    pub version: String,
    pub auth: Auth,
}

pub async fn check(p: ProviderKind) -> Status {
    let mut status = Status { provider: p, path: locate(p), version: String::new(), auth: Auth::Unknown };
    let Some(path) = status.path.clone() else { return status };
    if let Some((v, true)) = output(&path, &["--version"]).await {
        status.version = v.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_owned();
    }
    let args: &[&str] = match p {
        ProviderKind::Claude => &["auth", "status"],
        ProviderKind::Codex => &["login", "status"],
        // 2.x would otherwise start its background service to answer.
        ProviderKind::OpenCode if crate::provider::opencode::is_v2(&status.version) => &["auth", "list", "--standalone"],
        ProviderKind::OpenCode => &["auth", "list"],
        ProviderKind::Antigravity => &["login", "--status"],
        ProviderKind::Cursor => &["status"],
        ProviderKind::Grok => &["models"],
        // Pi offers the models of the providers it has a sign-in or key for, and no others.
        ProviderKind::Pi => {
            status.auth = match crate::provider::pi::fetch_models(&path).await {
                Ok(m) if m.is_empty() => Auth::SignedOut,
                Ok(_) => Auth::SignedIn(String::new()),
                Err(_) => Auth::Unknown,
            };
            return status;
        }
        ProviderKind::Acp => return status,
    };
    if let Some((out, ok)) = output(&path, args).await {
        status.auth = parse_auth(p, &plain(&out), ok);
    }
    status
}

/// A line of terminal output without colors, cursor codes or overwritten text.
pub fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
        } else if c == '\n' || !c.is_control() {
            out.push(c);
        }
    }
    out
}

/// Progress bars redraw with `\r`: keep what ends up visible.
async fn forward(from: impl AsyncRead + Unpin, to: UnboundedSender<String>) {
    let mut lines = BufReader::new(from).split(b'\n');
    while let Ok(Some(bytes)) = lines.next_segment().await {
        let text = String::from_utf8_lossy(&bytes);
        let last = text.split('\r').rev().map(plain).find(|s| !s.trim().is_empty());
        if let Some(line) = last {
            to.send(line).ok();
        }
    }
}

async fn stream(c: Command, lines: &UnboundedSender<String>) -> Result<()> {
    stream_for(c, lines, LIMIT).await
}

/// Runs `c`, sending each output line, and stops it and what it started after `limit`.
pub(crate) async fn stream_for(mut c: Command, lines: &UnboundedSender<String>, limit: Duration) -> Result<()> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    c.process_group(0);
    let mut child = c.spawn().context("could not start the installer")?;
    let group = child.id();
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let run = async {
        let (_, _, status) = tokio::join!(
            async {
                if let Some(o) = out {
                    forward(o, lines.clone()).await
                }
            },
            async {
                if let Some(e) = err {
                    forward(e, lines.clone()).await
                }
            },
            child.wait()
        );
        status
    };
    match tokio::time::timeout(limit, run).await {
        Ok(status) => {
            let status = status?;
            if !status.success() {
                bail!("The command failed ({status}). The last lines above say why.");
            }
            Ok(())
        }
        Err(_) => {
            // Our own installer and whatever it started, nothing else.
            if let Some(id) = group {
                stop_tree(id).await;
            }
            bail!("Stopped after {} minutes without finishing.", limit.as_secs() / 60);
        }
    }
}

async fn stop_tree(id: u32) {
    let mut c = if cfg!(windows) {
        let mut c = crate::platform::acmd("taskkill");
        c.args(["/T", "/F", "/PID", &id.to_string()]);
        c
    } else {
        // `-id` is the process group made for this child.
        let mut c = crate::platform::acmd("kill");
        c.args(["-TERM", "--", &format!("-{id}")]);
        c
    };
    c.status().await.ok();
}

/// Installs or updates, sending each line of output. Succeeds only if the
/// program can be found afterwards.
pub async fn run(p: ProviderKind, action: Action, lines: UnboundedSender<String>) -> Result<()> {
    let command = match action {
        Action::Install => {
            let (mut c, needs) = installer(p);
            let path = std::env::var("PATH").unwrap_or_default();
            for need in needs {
                if crate::sandbox::find_in_path(need, &path).is_none() {
                    bail!("The installer needs {need}. Install it, then try again.");
                }
            }
            // No terminal to answer questions on.
            c.env("CODEX_NON_INTERACTIVE", "1");
            c
        }
        Action::Update => {
            let program = locate(p).with_context(|| format!("{} is not installed.", p.label()))?;
            let mut c = crate::platform::acmd(&program);
            c.arg(update_arg(p)).env("PATH", crate::sandbox::path_for(&program));
            c
        }
    };
    stream(command, &lines).await?;
    if locate(p).is_none() {
        bail!("The installer finished, but `{}` is still not where Polaris looks.", p.binary());
    }
    Ok(())
}

/// Terminals tried in order, each with what goes before the command.
const TERMINALS: [(&str, &[&str]); 8] = [
    ("xdg-terminal-exec", &[]),
    ("kitty", &[]),
    ("foot", &[]),
    ("ghostty", &["-e"]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("alacritty", &["-e"]),
    ("xterm", &["-e"]),
];

pub fn choose_terminal(preferred: Option<&str>, has: impl Fn(&str) -> bool) -> Option<(String, &'static [&'static str])> {
    if let Some(t) = preferred.filter(|t| !t.is_empty() && has(t)) {
        let before = TERMINALS.iter().find(|(n, _)| t.ends_with(n)).map_or(&["-e"][..], |(_, b)| b);
        return Some((t.to_owned(), before));
    }
    TERMINALS.iter().find(|(n, _)| has(n)).map(|(n, b)| ((*n).to_owned(), *b))
}

/// Signing in asks questions and opens a browser, so it gets a real terminal
/// that stays open until the user has read the result.
pub fn sign_in(p: ProviderKind) -> Result<()> {
    let program = locate(p).with_context(|| format!("{} is not installed.", p.label()))?;
    if cfg!(target_os = "macos") {
        return spawn(mac_terminal(&program, login_args(p)));
    }
    #[cfg(windows)]
    return spawn(windows_console(&program, login_args(p)));
    #[cfg(not(windows))]
    linux_terminal(p, &program)
}

fn spawn(mut c: std::process::Command) -> Result<()> {
    let mut child = c.spawn().context("could not open a terminal")?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Asks Terminal.app to run the command; the text is passed as an argument,
/// quoted for its shell, never spliced into the script.
fn mac_terminal(program: &Path, args: &[&str]) -> std::process::Command {
    let line = std::iter::once(program.to_string_lossy().as_ref()).chain(args.iter().copied()).map(crate::remote::quote).collect::<Vec<_>>().join(" ");
    let mut c = crate::platform::cmd("osascript");
    c.args(["-e", "on run argv", "-e", "tell application \"Terminal\"", "-e", "activate", "-e", "do script (item 1 of argv)", "-e", "end tell", "-e", "end run"]).arg(line);
    c
}

/// A new PowerShell window that stays open.
#[cfg(windows)]
fn windows_console(program: &Path, args: &[&str]) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const NEW_CONSOLE: u32 = 0x0000_0010;
    let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let line = std::iter::once(program.to_string_lossy().as_ref()).chain(args.iter().copied()).map(quote).collect::<Vec<_>>().join(" ");
    let mut c = std::process::Command::new("powershell");
    c.args(["-NoProfile", "-NoExit", "-Command", &format!("& {line}")]).creation_flags(NEW_CONSOLE);
    c
}

#[cfg(not(windows))]
fn linux_terminal(p: ProviderKind, program: &Path) -> Result<()> {
    let path = std::env::var("PATH").unwrap_or_default();
    let preferred = std::env::var("TERMINAL").ok();
    let (terminal, before) = choose_terminal(preferred.as_deref(), |t| crate::sandbox::find_in_path(t, &path).is_some() || Path::new(t).is_file())
        .context("No terminal found. Copy the command and run it yourself.")?;
    let mut c = crate::platform::cmd(terminal);
    c.args(before)
        .args(["sh", "-c", "\"$0\" \"$@\"; printf '\\nPress Enter to close.'; read -r _"])
        .arg(program)
        .args(login_args(p))
        .env("PATH", crate::sandbox::path_for(program));
    // Polaris runs through XWayland; give the terminal the real session back.
    if std::env::var_os("WAYLAND_DISPLAY").is_none()
        && let Some(d) = std::env::var_os("POLARIS_WAYLAND_DISPLAY")
    {
        c.env("WAYLAND_DISPLAY", d);
    }
    spawn(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProviderKind::*;

    #[test]
    fn sign_in_state_from_each_cli() {
        assert_eq!(parse_auth(Claude, r#"{"loggedIn":true,"email":"a@b.c","subscriptionType":"max"}"#, true), Auth::SignedIn("max plan".into()));
        assert_eq!(parse_auth(Claude, r#"{"loggedIn":false}"#, false), Auth::SignedOut);
        assert_eq!(parse_auth(Codex, "WARNING: x\nNot logged in\n", false), Auth::SignedOut);
        assert_eq!(parse_auth(Codex, "Logged in using an API key - sk-ab***yz", true), Auth::SignedIn("using an API key".into()));
        assert_eq!(parse_auth(OpenCode, "No authenticated integrations\n", true), Auth::SignedOut);
        assert_eq!(parse_auth(OpenCode, "└  0 credentials", true), Auth::SignedOut);
        assert_eq!(parse_auth(OpenCode, "OpenCode  Personal  stored", true), Auth::SignedIn(String::new()));
        assert_eq!(parse_auth(OpenCode, "", false), Auth::Unknown);
        let agy = parse_auth(Antigravity, "Signed in as someone@example.com (Google OAuth).\n", true);
        assert_eq!(agy, Auth::SignedIn("Google OAuth".into()), "the method, never the address");
        assert_eq!(parse_auth(Antigravity, "Not signed in. Run `agy login`.", false), Auth::SignedOut);
        assert_eq!(parse_auth(Antigravity, "", false), Auth::Unknown);
        assert_eq!(parse_auth(Cursor, "Not logged in\n", true), Auth::SignedOut);
        assert_eq!(parse_auth(Cursor, "✓ Logged in as a@b.c", true), Auth::SignedIn(String::new()), "never the address");
        assert_eq!(parse_auth(Grok, "You are not authenticated.\n\nDefault model: default\n", true), Auth::SignedOut);
        assert_eq!(parse_auth(Grok, "You are logged in with grok.com.\n\n* grok-4.7 (default)\n", true), Auth::SignedIn(String::new()));
        assert_eq!(parse_auth(Grok, "boom", false), Auth::Unknown);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn output_is_cleaned_and_a_failure_is_a_failure() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut c = Command::new("bash");
        c.arg("-c").arg("set -o pipefail; printf '\\033[32mone\\033[0m\\n10%%\\r100%%\\n'; false | cat");
        assert!(stream(c, &tx).await.is_err());
        assert_eq!((rx.recv().await.unwrap(), rx.recv().await.unwrap()), ("one".to_owned(), "100%".to_owned()));
    }

    #[test]
    fn installers_fit_the_system() {
        for p in ProviderKind::ALL {
            let (_, needs) = installer(p);
            assert_eq!(needs.contains(&"powershell"), cfg!(windows));
        }
        let c = mac_terminal(Path::new("/Users/a b/claude"), &["auth", "login"]);
        assert_eq!(c.get_args().last().unwrap(), "'/Users/a b/claude' 'auth' 'login'");
    }

    #[test]
    fn terminals() {
        assert_eq!(choose_terminal(Some("foot"), |_| true).unwrap().0, "foot");
        assert_eq!(choose_terminal(None, |t| t == "konsole").unwrap(), ("konsole".to_owned(), &["-e"][..]));
        assert!(choose_terminal(None, |_| false).is_none());
    }
}
