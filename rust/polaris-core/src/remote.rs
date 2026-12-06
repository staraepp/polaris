//! SSH hosts: a project can live on another machine, and its agent runs there.
//! Polaris starts the system `ssh` with keys and host trust as you set them
//! up; it never stores or asks for a password.

use anyhow::{Result, bail};
use std::ffi::{OsStr, OsString};
use std::process::Stdio;
use tokio::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    /// `host`, `user@host` or a name from `~/.ssh/config`.
    pub target: String,
    pub port: Option<u16>,
}

/// Rejects anything `ssh` could read as an option or that is not a host name.
pub fn check_target(target: &str) -> Result<()> {
    let ok = !target.is_empty()
        && !target.starts_with('-')
        && target.chars().all(|c| c.is_ascii_alphanumeric() || "._-@:[]%+".contains(c));
    if !ok {
        bail!("Use a host name, user@host, or a name from ~/.ssh/config.");
    }
    Ok(())
}

pub fn check_dir(dir: &str) -> Result<()> {
    if !(dir.starts_with('/') || dir == "~" || dir.starts_with("~/")) || dir.chars().any(char::is_control) {
        bail!("Give the full path of the folder on that machine, such as /home/me/app or ~/app.");
    }
    Ok(())
}

/// One word of a POSIX shell command, whatever it contains.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A folder for `cd`: quoted, with a leading `~` still meaning the remote home.
fn quote_dir(dir: &str) -> String {
    match dir.strip_prefix('~') {
        Some(rest) => format!("\"$HOME\"{}", if rest.is_empty() { String::new() } else { quote(rest) }),
        None => quote(dir),
    }
}

/// Where agent installers put their binaries; a non-interactive shell often lacks these.
const PATHS: &str = r#"PATH="$HOME/.local/bin:$HOME/.npm-global/bin:$HOME/.opencode/bin:$HOME/.bun/bin:/usr/local/bin:$PATH"; export PATH"#;

/// The script the remote `sh` runs. Closing the connection does not stop a
/// remote process that has no terminal, so a watcher pokes stderr and kills
/// the agent once nothing is listening: Stop really stops it.
pub fn script(program: &str, args: &[OsString], envs: &[(&str, String)], dir: &str) -> Result<String> {
    let mut run = String::new();
    for (name, value) in envs {
        run.push_str(&format!("{name}={} ", quote(value)));
    }
    run.push_str(&quote(program));
    for a in args {
        let Some(a) = OsStr::to_str(a) else { bail!("An argument is not valid text.") };
        run.push(' ');
        run.push_str(&quote(a));
    }
    Ok(format!(
        "cd {} || exit 66\n{PATHS}\nexec 3<&0\n{run} <&3 3<&- &\np=$!\nexec 3<&-\n\
         ( trap '' PIPE; while kill -0 $p 2>/dev/null; do sleep 2 >/dev/null 2>&1; echo >&2 || {{ kill $p; sleep 3; kill -9 $p; }} 2>/dev/null; done ) </dev/null >/dev/null &\n\
         w=$!\nwait $p\ns=$?\nkill $w 2>/dev/null\nexit $s\n",
        quote_dir(dir)
    ))
}

fn ssh(remote: &Remote) -> Result<Command> {
    check_target(&remote.target)?;
    let mut c = crate::platform::acmd("ssh");
    c.args(["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "ServerAliveInterval=15", "-o", "ForwardAgent=no"]);
    if let Some(p) = remote.port {
        c.arg("-p").arg(p.to_string());
    }
    c.arg("--").arg(&remote.target);
    c.kill_on_drop(true);
    Ok(c)
}

/// The command that runs `program` in `dir` on the remote machine.
pub fn command(remote: &Remote, program: &str, args: &[OsString], envs: &[(&str, String)], dir: &str) -> Result<Command> {
    check_dir(dir)?;
    let mut c = ssh(remote)?;
    c.arg(format!("sh -c {}", quote(&script(program, args, envs, dir)?)));
    Ok(c)
}

/// What to tell someone whose connection failed.
fn explain(stderr: &str) -> String {
    let last = stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("ssh failed");
    if stderr.contains("Host key verification failed") {
        "This machine's key is not trusted yet. Connect once in a terminal with ssh and accept it.".into()
    } else if stderr.contains("Permission denied") {
        "Sign-in was refused. Polaris only uses keys: set one up so ssh connects without asking for a password.".into()
    } else {
        last.chars().take(200).collect()
    }
}

/// Connects and reports which agent CLIs the machine has; with `dir`, also
/// that the folder exists.
pub async fn probe(remote: &Remote, dir: Option<&str>) -> Result<Vec<String>> {
    let cd = match dir {
        Some(d) => {
            check_dir(d)?;
            format!("cd {} || exit 66\n", quote_dir(d))
        }
        None => String::new(),
    };
    let script = format!("{cd}{PATHS}\nfor a in claude codex opencode; do command -v $a >/dev/null 2>&1 && echo \"agent:$a\"; done; true\n");
    let mut c = ssh(remote)?;
    let out = c.arg(format!("sh -c {}", quote(&script))).stdin(Stdio::null()).output().await?;
    if out.status.code() == Some(66) {
        bail!("Connected, but that folder does not exist there.");
    }
    if !out.status.success() {
        bail!("{}", explain(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.strip_prefix("agent:")).map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn hosts_that_look_like_options_are_refused() {
        assert!(check_target("me@box.local").is_ok());
        for bad in ["", "-oProxyCommand=x", "a b", "a;b", "$(x)"] {
            assert!(check_target(bad).is_err(), "{bad}");
        }
        assert!(check_dir("~/app").is_ok() && check_dir("app").is_err());
    }

    #[cfg(unix)]
    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        c
    }

    /// Runs the real script through the same two layers of shell ssh gives it.
    #[cfg(unix)]
    #[tokio::test]
    async fn script_passes_arguments_input_and_status_unchanged() {
        let nasty = "it's \"$(touch /tmp/never)\"; `x` \\ \n*";
        let s = script("sh", &["-c".into(), "printf '%s|' \"$V\" \"$1\" \"$PWD\"; cat; exit 7".into(), "x".into(), nasty.into()], &[("V", "a b'c".into())], "/tmp").unwrap();
        let mut child = sh(&format!("sh -c {}", quote(&s))).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"input").await.unwrap();
        let out = child.wait_with_output().await.unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), format!("a b'c|{nasty}|/tmp|input"));
        assert_eq!(out.status.code(), Some(7));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agent_stops_when_the_connection_goes_away() {
        let mark = std::env::temp_dir().join(format!("polaris-remote-{}", std::process::id()));
        let run = format!("trap 'echo stopped > {}; exit' TERM; echo up; i=0; while [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done", mark.display());
        let mut child = sh(&script("sh", &["-c".into(), run.into()], &[], "/").unwrap()).spawn().unwrap();
        let mut out = child.stdout.take().unwrap();
        out.read_exact(&mut [0; 3]).await.unwrap();
        // What sshd does when the client goes: it closes its ends of the pipes.
        drop((out, child.stderr.take(), child.stdin.take()));
        tokio::time::timeout(std::time::Duration::from_secs(15), child.wait()).await.expect("script kept running").unwrap();
        assert_eq!(std::fs::read_to_string(&mark).unwrap().trim(), "stopped");
        std::fs::remove_file(mark).ok();
    }
}
