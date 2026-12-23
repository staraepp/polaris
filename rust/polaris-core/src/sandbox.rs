//! Isolated agent runs with bubblewrap (`bwrap`).
//!
//! Inside the sandbox the agent sees: a read-only system (`/usr`, `/etc`, ...),
//! an empty `$HOME` (tmpfs), a private `/tmp`, and the project folder
//! read-write. Everything else on the machine (other repos, `~/.ssh`, browser
//! profiles, ...) does not exist for it. The network stays on because the agent
//! has to reach its API. The agent's own data (`~/.claude`, `~/.codex`, OpenCode's) is
//! mounted so login and history keep working, but the files in it that make a
//! CLI *run* something (settings, hooks, plugins, skills) are read-only, so a
//! sandboxed agent cannot plant a command that later runs outside.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio::process::Command;

#[derive(Clone, Debug)]
pub struct SandboxSpec {
    pub project_dir: PathBuf,
    pub home: PathBuf,
    /// Absolute path of the agent binary on the host.
    pub program: PathBuf,
    /// Host `$PATH`, used to find tools installed under `$HOME`.
    pub path_env: String,
    /// Mount the project read-only too (supervised access).
    pub read_only: bool,
}

/// Home subpaths the agents need to log in and keep their session history.
const WRITABLE_HOME: &[&str] = &[".claude", ".claude.json", ".codex", ".gemini", ".cursor", ".config/cursor", ".grok", ".pi", ".local/share/opencode", ".local/state/opencode"];
const READONLY_HOME: &[&str] = &[".gitconfig", ".config/git", ".local/share/claude", ".config/claude", ".config/opencode", ".local/share/cursor-agent"];
/// Inside the writable folders: what configures commands to run. The flag says
/// whether it is a folder, so a missing one can be created and then locked.
const LOCKED: &[(&str, bool)] = &[
    (".claude/settings.json", false),
    (".claude/settings.local.json", false),
    (".claude/CLAUDE.md", false),
    (".claude/hooks", true),
    (".claude/plugins", true),
    (".claude/skills", true),
    (".claude/commands", true),
    (".claude/agents", true),
    (".codex/config.toml", false),
    (".codex/AGENTS.md", false),
    (".codex/skills", true),
    // Antigravity: its MCP servers, plugins and rules run or steer commands.
    (".gemini/config", true),
    (".gemini/settings.json", false),
    (".gemini/GEMINI.md", false),
    (".cursor/mcp.json", false),
    (".cursor/hooks.json", false),
    (".cursor/plugins", true),
    (".cursor/rules", true),
    (".cursor/skills", true),
    // Grok Build and Pi also keep their own programs in here.
    (".grok/config.toml", false),
    (".grok/bin", true),
    (".grok/downloads", true),
    (".grok/hooks", true),
    (".grok/plugins", true),
    (".grok/skills", true),
    (".pi/agent/settings.json", false),
    (".pi/agent/models.json", false),
    (".pi/agent/AGENTS.md", false),
    (".pi/agent/bin", true),
    (".pi/agent/install", true),
    (".pi/agent/extensions", true),
    (".pi/agent/skills", true),
    (".pi/agent/prompts", true),
];

/// Creates the missing [`LOCKED`] entries of agents that are set up here, so
/// they can be mounted read-only instead of being free to create.
fn prepare_locked(home: &Path) {
    for (rel, dir) in LOCKED {
        let p = home.join(rel);
        if p.exists() || !p.parent().is_some_and(Path::is_dir) {
            continue;
        }
        if *dir {
            std::fs::create_dir(&p).ok();
        } else {
            crate::store::write_private(&p, if rel.ends_with(".json") { b"{}\n" } else { b"" }).ok();
        }
    }
}

pub fn bwrap_available() -> bool {
    find_in_path("bwrap", &std::env::var("PATH").unwrap_or_default()).is_some()
}

pub fn find_in_path(name: &str, path_env: &str) -> Option<PathBuf> {
    let names = crate::platform::program_names(name);
    std::env::split_paths(path_env)
        .flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>())
        .find(|p| p.is_file())
}

/// `$PATH` with the program's own folder on it: an npm-installed CLI needs the
/// `node` that sits next to it.
pub fn path_for(program: &Path) -> String {
    let path = std::env::var("PATH").unwrap_or_default();
    match program.parent().filter(|d| d.is_absolute()) {
        Some(dir) if !std::env::split_paths(&path).any(|d| d == dir) => {
            std::env::join_paths(std::iter::once(dir.to_owned()).chain(std::env::split_paths(&path))).map_or(path, |p| p.to_string_lossy().into_owned())
        }
        _ => path,
    }
}

/// The `bwrap` arguments (without the program and its arguments).
pub fn bwrap_args(spec: &SandboxSpec) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    let mut push = |parts: &[&std::ffi::OsStr]| a.extend(parts.iter().map(|p| (*p).to_owned()));
    let s = |x: &'static str| std::ffi::OsStr::new(x);

    push(&[s("--die-with-parent"), s("--new-session")]);
    push(&[s("--unshare-user"), s("--unshare-pid"), s("--unshare-ipc")]);
    push(&[s("--unshare-uts"), s("--unshare-cgroup-try")]);

    // System, read-only. Merged-/usr distros symlink /bin, /lib, ... into /usr.
    for dir in ["/usr", "/etc", "/opt"] {
        if Path::new(dir).exists() {
            push(&[s("--ro-bind"), dir.as_ref(), dir.as_ref()]);
        }
    }
    for dir in ["/bin", "/sbin", "/lib", "/lib64"] {
        let p = Path::new(dir);
        if let Ok(target) = std::fs::read_link(p) {
            push(&[s("--symlink"), target.as_os_str(), dir.as_ref()]);
        } else if p.exists() {
            push(&[s("--ro-bind"), dir.as_ref(), dir.as_ref()]);
        }
    }
    // resolv.conf is usually a symlink into /run.
    if Path::new("/run/systemd/resolve").exists() {
        push(&[
            s("--ro-bind"),
            s("/run/systemd/resolve"),
            s("/run/systemd/resolve"),
        ]);
    }
    push(&[s("--proc"), s("/proc"), s("--dev"), s("/dev")]);
    push(&[s("--tmpfs"), s("/tmp"), s("--tmpfs"), s("/var/tmp")]);

    // Empty home, then add back only what the agent needs.
    push(&[s("--tmpfs"), spec.home.as_os_str()]);
    let mut ro_dirs: Vec<PathBuf> = std::env::split_paths(&spec.path_env)
        .filter(|d| d.starts_with(&spec.home) && d.exists())
        .collect();
    if let Ok(real) = spec.program.canonicalize() {
        if let Some(dir) = real.parent() {
            if dir.starts_with(&spec.home) {
                ro_dirs.push(dir.to_owned());
            }
        }
    }
    for rel in READONLY_HOME {
        ro_dirs.push(spec.home.join(rel));
    }
    ro_dirs.sort();
    ro_dirs.dedup();
    for d in ro_dirs.iter().filter(|d| d.exists() && **d != spec.project_dir) {
        push(&[s("--ro-bind"), d.as_os_str(), d.as_os_str()]);
    }
    for rel in WRITABLE_HOME {
        let p = spec.home.join(rel);
        if p.exists() {
            push(&[s("--bind"), p.as_os_str(), p.as_os_str()]);
        }
    }

    for (rel, _) in LOCKED {
        let p = spec.home.join(rel);
        if p.exists() {
            push(&[s("--ro-bind"), p.as_os_str(), p.as_os_str()]);
        }
    }

    // The one place the agent may write.
    push(&[
        s(if spec.read_only { "--ro-bind" } else { "--bind" }),
        spec.project_dir.as_os_str(),
        spec.project_dir.as_os_str(),
    ]);
    push(&[s("--chdir"), spec.project_dir.as_os_str()]);
    push(&[s("--setenv"), s("HOME"), spec.home.as_os_str()]);
    push(&[s("--setenv"), s("POLARIS_SANDBOX"), s("1")]);
    a
}

/// Builds the command that runs `program args...` for a project, sandboxed or not.
pub fn command(
    program: &Path,
    args: &[OsString],
    project_dir: &Path,
    sandboxed: bool,
    read_only: bool,
) -> anyhow::Result<Command> {
    let mut cmd;
    if sandboxed {
        let path_env = path_for(program);
        let bwrap = find_in_path("bwrap", &path_env).ok_or_else(|| {
            anyhow::anyhow!("bubblewrap (bwrap) is not installed; install it or turn the sandbox off for this project")
        })?;
        let spec = SandboxSpec {
            project_dir: project_dir.to_owned(),
            home: crate::platform::home(),
            program: program.to_owned(),
            path_env,
            read_only,
        };
        prepare_locked(&spec.home);
        cmd = crate::platform::acmd(bwrap);
        cmd.args(bwrap_args(&spec)).arg("--").arg(program).args(args);
    } else {
        cmd = crate::platform::acmd(program);
        cmd.args(args).current_dir(project_dir);
    }
    cmd.env("PATH", path_for(program));
    cmd.kill_on_drop(true);
    Ok(cmd)
}

/// bubblewrap, and so these tests, are Linux only.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::model::new_id;

    #[test]
    fn command_hooks_are_locked_and_supervised_is_read_only() {
        let home = std::env::temp_dir().join(new_id("sbxhome"));
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        prepare_locked(&home);
        assert!(home.join(".claude/hooks").is_dir());
        assert_eq!(std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(), "{}\n");
        assert!(!home.join(".codex").exists(), "agents that are not set up stay untouched");

        let spec = SandboxSpec { project_dir: "/tmp/p".into(), home: home.clone(), program: "/bin/sh".into(), path_env: String::new(), read_only: true };
        let args = bwrap_args(&spec);
        let mounted = |flag: &str, path: &Path| args.windows(2).any(|w| w[0] == flag && w[1] == path.as_os_str());
        assert!(mounted("--bind", &home.join(".claude")));
        assert!(mounted("--ro-bind", &home.join(".claude/settings.json")));
        assert!(mounted("--ro-bind", &home.join(".claude/hooks")));
        assert!(mounted("--ro-bind", Path::new("/tmp/p")));
        std::fs::remove_dir_all(home).ok();
    }

    #[test]
    fn project_is_writable_and_rest_of_home_is_hidden() {
        if !bwrap_available() {
            eprintln!("skipping: bwrap not installed");
            return;
        }
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        let root = std::env::temp_dir().join(new_id("sbx"));
        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        // A "secret" in the real home that must be invisible inside.
        let secret = home.join(format!(".polaris-sbx-secret-{}", new_id("s")));
        std::fs::write(&secret, "x").unwrap();

        let script = format!(
            "touch ok.txt && ! test -e '{}' && ! touch /usr/nope 2>/dev/null",
            secret.display()
        );
        let sh = PathBuf::from("/bin/sh");
        let mut cmd = command(&sh, &["-c".into(), script.into()], &project, true, false).unwrap();
        let status = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async { cmd.status().await.unwrap() });
        std::fs::remove_file(&secret).ok();
        if !status.success() && !project.join("ok.txt").exists() {
            // bwrap may be unusable here (no unprivileged user namespaces in CI).
            eprintln!("skipping: bwrap could not start");
            return;
        }
        assert!(status.success(), "sandbox script failed");
        assert!(project.join("ok.txt").exists(), "project folder is writable");
    }
}
