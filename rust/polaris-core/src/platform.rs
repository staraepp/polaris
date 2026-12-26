//! What differs between Linux, macOS and Windows: the home folder, finding and
//! starting programs, opening links, native dialogs, fonts and the time zone.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Windows only: a window app must not flash a console for each helper it starts.
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

/// `std::process::Command::new`, without a console window on Windows.
pub fn cmd(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, NO_WINDOW);
    c
}

/// The same for tokio.
pub fn acmd(program: impl AsRef<OsStr>) -> tokio::process::Command {
    tokio::process::Command::from(cmd(program))
}

/// The file in `dir` at a path as git writes it: `/` between the parts, and any bytes on Unix.
pub fn git_path(dir: &Path, path: &[u8]) -> PathBuf {
    #[cfg(unix)]
    return dir.join(<OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(path));
    #[cfg(not(unix))]
    dir.join(String::from_utf8_lossy(path).as_ref())
}

/// `$HOME`; on Windows, where it is usually unset, `%USERPROFILE%`.
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The Forgejo CLI's (`fj`) sign-ins, where its `directories` crate puts them: the data folder
/// for `forgejo-cli` (`$XDG_DATA_HOME`, else `~/.local/share`, on Linux).
pub fn fj_keys_path() -> PathBuf {
    let base = if cfg!(target_os = "macos") {
        home().join("Library/Application Support/forgejo-cli.forgejo-cli")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData/Roaming")).join("forgejo-cli").join("forgejo-cli").join("data")
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".local/share")).join("forgejo-cli")
    };
    base.join("keys.json")
}

/// The file that starts this app: the AppImage itself when running from one,
/// since the program inside it only exists while it runs.
pub fn this_program() -> Option<PathBuf> {
    program_file(std::env::var_os("APPIMAGE").map(PathBuf::from), std::env::current_exe().ok())
}

fn program_file(appimage: Option<PathBuf>, running: Option<PathBuf>) -> Option<PathBuf> {
    appimage.filter(|p| p.is_file()).or(running)
}

/// The file names a program may have.
pub fn program_names(name: &str) -> Vec<String> {
    if cfg!(windows) && Path::new(name).extension().is_none() {
        // A real executable first: batch shims cannot take every argument.
        ["exe", "cmd", "bat"].iter().map(|e| format!("{name}.{e}")).collect()
    } else {
        vec![name.to_owned()]
    }
}

/// `path` with more folders after it, in this system's `PATH` form.
pub fn join_path(path: &str, more: impl IntoIterator<Item = PathBuf>) -> String {
    let all: Vec<PathBuf> = std::env::split_paths(path).filter(|p| !p.as_os_str().is_empty()).chain(more).collect();
    std::env::join_paths(all).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_owned())
}

/// Apps started from the Finder get a bare `PATH`: add where Homebrew and
/// friends put `git`, `gh` and the rest. Call before any thread starts.
pub fn repair_path() {
    if cfg!(target_os = "macos") {
        let path = std::env::var("PATH").unwrap_or_default();
        let more = ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from);
        let more: Vec<_> = more.into_iter().filter(|m| !std::env::split_paths(&path).any(|p| &p == m)).collect();
        // SAFETY: the caller runs this first in `main`.
        unsafe { std::env::set_var("PATH", join_path(&path, more)) };
    }
}

fn start(program: &str, args: &[&OsStr]) {
    if let Ok(mut child) = cmd(program).args(args).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

/// The openers to try for a path, in order: program and the arguments before
/// the path (`None` marks the D-Bus file-manager call, which takes a URI).
///
/// On Linux `gio open` comes first: `xdg-open` outside a known desktop (Hyprland,
/// Sway, ...) cannot read a quoted `Exec=` line and then hands folders to a web
/// browser. For a folder the file manager's D-Bus service is next, and
/// `xdg-open` is last.
pub fn openers(os: &str, is_dir: bool) -> Vec<(&'static str, Vec<&'static str>)> {
    match os {
        "windows" => vec![("explorer", vec![])],
        "macos" => vec![("open", vec![])],
        _ => {
            let mut v = vec![("gio", vec!["open"])];
            if is_dir {
                v.push((
                    "gdbus",
                    vec![
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.FileManager1",
                        "--object-path",
                        "/org/freedesktop/FileManager1",
                        "--method",
                        "org.freedesktop.FileManager1.ShowFolders",
                    ],
                ));
            }
            v.push(("xdg-open", vec![]));
            v
        }
    }
}

/// The arguments after an opener's own: the path, or for the D-Bus call the
/// folder's `file://` URI as a GVariant string list and an empty startup id.
fn opener_args(program: &str, path: &Path) -> Vec<std::ffi::OsString> {
    if program == "gdbus" {
        // `file_uri` percent-encodes quotes and backslashes, so the literal is safe.
        let uri = file_uri(path);
        vec![format!("['{uri}']").into(), "".into()]
    } else {
        vec![path.as_os_str().to_owned()]
    }
}

/// `file://` URI for an absolute path, with everything but unreserved
/// characters and `/` percent-encoded.
pub fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Opens a folder or file with whatever the system uses for it, without
/// waiting: the first opener that exists is started.
pub fn open_path(path: &Path) {
    let path = path.to_owned();
    std::thread::spawn(move || {
        let is_dir = path.is_dir();
        for (program, pre) in openers(std::env::consts::OS, is_dir) {
            let mut c = cmd(program);
            c.args(pre).args(opener_args(program, &path));
            c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            if let Ok(mut child) = c.spawn() {
                match child.wait() {
                    Ok(s) if s.success() || cfg!(windows) => return,
                    _ => continue,
                }
            }
        }
    });
}

/// Like `open_path`, but says when nothing could open it. An opener still
/// running after two seconds has started a program and counts as success.
pub async fn open_path_checked(path: PathBuf) -> Result<(), String> {
    let is_dir = path.is_dir();
    let mut last = String::from("no program to open folders was found");
    for (program, pre) in openers(std::env::consts::OS, is_dir) {
        let mut c = acmd(program);
        c.args(&pre).args(opener_args(program, &path)).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
        let Ok(mut child) = c.spawn() else { continue };
        let mut err = child.stderr.take();
        match tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await {
            Err(_) => {
                // Still running: it found something to open with. Let it finish on its own.
                tokio::spawn(async move { child.wait().await });
                return Ok(());
            }
            // Explorer exits 1 even when it opened the folder.
            Ok(Ok(status)) if status.success() || cfg!(windows) => return Ok(()),
            Ok(_) => {
                let mut s = String::new();
                if let Some(e) = err.as_mut() {
                    let _ = tokio::io::AsyncReadExt::read_to_string(e, &mut s).await;
                }
                last = format!("{program}: {}", s.trim().lines().last().unwrap_or("failed"));
            }
        }
    }
    Err(last)
}

/// Opens a link. Callers check the scheme first.
pub fn open_url(url: &str) {
    if cfg!(windows) {
        // Not through `cmd /c start`, which would read `&` in the link as a command.
        start("rundll32", &["url.dll,FileProtocolHandler".as_ref(), url.as_ref()]);
    } else {
        let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        start(program, &[url.as_ref()]);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    File,
    Files,
    Folder,
}

/// One dialog program to try, with its arguments. `extensions` limits a file
/// dialog and may be empty. Titles and extensions come from Polaris's own code.
pub fn dialogs(os: &str, pick: Pick, title: &str, extensions: &[&str]) -> Vec<(&'static str, Vec<String>)> {
    let patterns: Vec<String> = extensions.iter().map(|e| format!("*.{e}")).collect();
    match os {
        "macos" => {
            let of_type = if extensions.is_empty() { String::new() } else { format!(" of type {{{}}}", extensions.iter().map(|e| format!("\"{e}\"")).collect::<Vec<_>>().join(", ")) };
            let script = match pick {
                Pick::File => format!("POSIX path of (choose file with prompt \"{title}\"{of_type})"),
                Pick::Folder => format!("POSIX path of (choose folder with prompt \"{title}\")"),
                Pick::Files => format!(
                    "set out to \"\"\nrepeat with f in (choose file with prompt \"{title}\"{of_type} with multiple selections allowed)\nset out to out & POSIX path of f & linefeed\nend repeat\nout"
                ),
            };
            vec![("osascript", vec!["-e".into(), script])]
        }
        "windows" => {
            let body = match pick {
                Pick::Folder => format!("$d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '{title}'; if ($d.ShowDialog() -ne 'OK') {{ exit 1 }}; $d.SelectedPath"),
                Pick::File | Pick::Files => {
                    let filter = if patterns.is_empty() { "All files|*.*".to_owned() } else { format!("Files|{}", patterns.join(";")) };
                    format!(
                        "$d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '{title}'; $d.Filter = '{filter}'; $d.Multiselect = ${}; if ($d.ShowDialog() -ne 'OK') {{ exit 1 }}; $d.FileNames",
                        pick == Pick::Files
                    )
                }
            };
            let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; {body}");
            vec![("powershell", vec!["-NoProfile".into(), "-STA".into(), "-Command".into(), script])]
        }
        _ => {
            let mut kde = vec!["--title".to_owned(), title.to_owned()];
            let mut gtk = vec!["--file-selection".to_owned(), format!("--title={title}")];
            match pick {
                Pick::Folder => {
                    kde.extend(["--getexistingdirectory".into(), ".".into()]);
                    gtk.push("--directory".into());
                }
                Pick::File | Pick::Files => {
                    kde.extend(["--getopenfilename".into(), ".".into()]);
                    if !patterns.is_empty() {
                        let list = patterns.join(" ");
                        kde.push(format!("{list}|Files ({list})"));
                        let upper: Vec<String> = patterns.iter().map(|p| p.to_uppercase()).collect();
                        gtk.push(format!("--file-filter=Files | {list} {}", upper.join(" ")));
                    }
                    if pick == Pick::Files {
                        kde.extend(["--multiple".into(), "--separate-output".into()]);
                        gtk.extend(["--multiple".into(), "--separator=\n".into()]);
                    }
                }
            }
            vec![("kdialog", kde), ("zenity", gtk)]
        }
    }
}

/// Shows the system's dialog; empty when cancelled or none is available.
/// On Linux the xdg portal goes first when the desktop has one.
pub async fn pick(kind: Pick, title: &str, extensions: &[&str]) -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let title = title.to_owned();
        let extensions: Vec<String> = extensions.iter().map(|e| e.to_string()).collect();
        let shown = tokio::task::spawn_blocking(move || {
            let exts: Vec<&str> = extensions.iter().map(String::as_str).collect();
            crate::portal::pick(kind, &title, &exts)
        })
        .await;
        if let Ok(crate::portal::Outcome::Picked(paths)) = shown {
            return paths;
        }
    }
    for (program, args) in dialogs(std::env::consts::OS, kind, title, extensions) {
        let Ok(out) = acmd(program).args(args).output().await else { continue };
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect();
        }
        // Exit 1 is "cancelled"; other codes mean this dialog is broken, try the next.
        if out.status.code() == Some(1) {
            break;
        }
    }
    vec![]
}

pub fn has_dialog() -> bool {
    #[cfg(target_os = "linux")]
    if crate::portal::available() {
        return true;
    }
    let path = std::env::var("PATH").unwrap_or_default();
    cfg!(any(windows, target_os = "macos")) || ["kdialog", "zenity"].iter().any(|p| crate::sandbox::find_in_path(p, &path).is_some())
}

/// The command that lists installed font families, one per line.
pub fn font_list_command() -> Command {
    if cfg!(windows) {
        let mut c = cmd("powershell");
        c.args(["-NoProfile", "-Command", "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Drawing; (New-Object System.Drawing.Text.InstalledFontCollection).Families.Name"]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = cmd("osascript");
        c.args(["-l", "JavaScript", "-e", "ObjC.import('AppKit'); ObjC.deepUnwrap($.NSFontManager.sharedFontManager.availableFontFamilies).join('\\n')"]);
        c
    } else {
        let mut c = cmd("fc-list");
        c.args([":", "family"]);
        c
    }
}

/// Local time minus UTC, in seconds.
#[cfg(windows)]
pub fn local_offset() -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(out: *mut SystemTime);
        fn GetSystemTime(out: *mut SystemTime);
    }
    let (mut local, mut utc) = (SystemTime::default(), SystemTime::default());
    // SAFETY: both only fill the struct they are given, laid out as SYSTEMTIME.
    unsafe {
        GetSystemTime(&mut utc);
        GetLocalTime(&mut local);
    }
    let seconds = |t: &SystemTime| i64::from(t.hour) * 3600 + i64::from(t.minute) * 60;
    let mut diff = seconds(&local) - seconds(&utc);
    // The two can fall on different days; offsets run from -12 to +14 hours.
    if local.day != utc.day {
        let local_is_later = (local.year, local.month, local.day) > (utc.year, utc.month, utc.day);
        diff += if local_is_later { 86_400 } else { -86_400 };
    }
    diff
}

#[cfg(not(windows))]
pub fn local_offset() -> i64 {
    cmd("date").arg("+%z").output().ok().and_then(|o| crate::settle::parse_offset(String::from_utf8_lossy(&o.stdout).trim())).unwrap_or(0)
}

/// The flag for the folder, for terminals whose windows are opened by an already running process
/// (which would use its own folder); the others start where they are run.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn terminal_dir_flag(name: &str) -> Option<&'static str> {
    match name.rsplit('/').next().unwrap_or(name) {
        "gnome-terminal" | "ghostty" => Some("--working-directory="),
        _ => None,
    }
}

/// Launch an interactive terminal without interpolating a path into shell code.
pub fn open_terminal(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let result = cmd("open").args(["-a", "Terminal"]).arg(dir).spawn();
    #[cfg(windows)]
    let result = cmd("wt.exe").arg("-d").arg(dir).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = {
        let path = std::env::var("PATH").unwrap_or_default();
        let has = |t: &str| crate::sandbox::find_in_path(t, &path).is_some() || Path::new(t).is_file();
        let name = crate::setup::choose_terminal(std::env::var("TERMINAL").ok().as_deref(), has)
            .map(|(name, _)| name)
            .or_else(|| has("x-terminal-emulator").then(|| "x-terminal-emulator".to_owned()))
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no terminal found. Set $TERMINAL to yours"))?;
        let mut c = cmd(&name);
        c.current_dir(dir);
        if let Some(flag) = terminal_dir_flag(&name) {
            let mut arg = std::ffi::OsString::from(flag);
            arg.push(dir);
            c.arg(arg);
        }
        // Polaris runs through XWayland; give the terminal the real session back.
        if std::env::var_os("WAYLAND_DISPLAY").is_none()
            && let Some(d) = std::env::var_os("POLARIS_WAYLAND_DISPLAY")
        {
            c.env("WAYLAND_DISPLAY", d);
        }
        c.spawn()
    };
    let mut child = result?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

/// Stops an agent process the way Ctrl+C would, so it can save its state, then kills it
/// if it is still running after `grace`. Returns at once; the waiting happens on a thread.
/// A sandboxed agent runs under bubblewrap, which would kill it outright on SIGTERM, so
/// the signal goes to the program bubblewrap started instead. Windows has no SIGTERM, so
/// there the process is killed right away.
pub fn terminate(mut child: tokio::process::Child, grace: std::time::Duration) {
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let targets = signal_targets(pid, &|p| {
            let comm = std::fs::read_to_string(format!("/proc/{p}/comm")).unwrap_or_default();
            let kids = std::fs::read_dir(format!("/proc/{p}/task")).into_iter().flatten().flatten()
                .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
                .flat_map(|s| s.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>())
                .collect();
            (comm.trim() == "bwrap", kids)
        });
        let sent = !targets.is_empty()
            && cmd("kill").arg("-TERM").args(targets.iter().map(u32::to_string))
                .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .status().is_ok_and(|s| s.success());
        if sent {
            std::thread::spawn(move || {
                let until = std::time::Instant::now() + grace;
                while std::time::Instant::now() < until {
                    if !matches!(child.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                let _ = child.start_kill();
            });
            return;
        }
    }
    let _ = grace;
    let _ = child.start_kill();
}

/// The processes to send SIGTERM: `pid` itself, or, while it is bubblewrap, what it started.
/// `inspect` gives a process's (is bubblewrap, children).
#[cfg_attr(not(unix), allow(dead_code))]
fn signal_targets(pid: u32, inspect: &dyn Fn(u32) -> (bool, Vec<u32>)) -> Vec<u32> {
    let mut level = vec![pid];
    for _ in 0..4 {
        let mut next = vec![];
        let mut wrapped = false;
        for &p in &level {
            let (bwrap, kids) = inspect(p);
            if bwrap {
                wrapped = true;
                next.extend(kids);
            } else {
                next.push(p);
            }
        }
        if !wrapped {
            return level;
        }
        level = next;
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_folders_never_go_to_xdg_open_first() {
        let dir = openers("linux", true);
        let names: Vec<_> = dir.iter().map(|(p, _)| *p).collect();
        assert_eq!(names, ["gio", "gdbus", "xdg-open"]);
        assert!(dir[1].1.contains(&"org.freedesktop.FileManager1.ShowFolders"));
        let file: Vec<_> = openers("linux", false).iter().map(|(p, _)| *p).collect();
        assert_eq!(file, ["gio", "xdg-open"]);
        assert_eq!(openers("macos", true)[0].0, "open");
        assert_eq!(openers("windows", true)[0].0, "explorer");
    }

    #[test]
    fn sigterm_skips_bubblewrap_to_reach_the_agent() {
        // 10 = outer bwrap, 11 = bwrap's pid 1, 12 = the agent, 13 = a tool the agent runs.
        let tree = |p: u32| match p {
            10 => (true, vec![11]),
            11 => (true, vec![12]),
            12 => (false, vec![13]),
            _ => (false, vec![]),
        };
        assert_eq!(signal_targets(10, &tree), [12]);
        assert_eq!(signal_targets(12, &tree), [12]);
        // bubblewrap that has not started its program yet: nothing to signal, so kill.
        assert!(signal_targets(10, &|p| (true, if p == 10 { vec![11] } else { vec![] })).is_empty());
    }

    #[test]
    fn terminals_that_share_a_process_are_told_the_folder() {
        assert_eq!(terminal_dir_flag("/usr/bin/ghostty"), Some("--working-directory="));
        assert_eq!(terminal_dir_flag("gnome-terminal"), Some("--working-directory="));
        assert_eq!(terminal_dir_flag("kitty"), None);
    }

    #[test]
    fn file_uris_are_percent_encoded() {
        assert_eq!(file_uri(Path::new("/home/a b/it's#1")), "file:///home/a%20b/it%27s%231");
        let args = opener_args("gdbus", Path::new("/tmp/x'y"));
        assert_eq!(args[0], "['file:///tmp/x%27y']");
        assert_eq!(opener_args("gio", Path::new("/tmp/x"))[0], "/tmp/x");
    }

    #[test]
    fn every_system_has_a_dialog() {
        let mac = dialogs("macos", Pick::File, "Choose", &["png"]);
        assert_eq!(mac[0].0, "osascript");
        assert!(mac[0].1[1].contains(r#"of type {"png"}"#));
        let win = dialogs("windows", Pick::Files, "Choose", &["ttf", "otf"]);
        assert!(win[0].1[3].contains("*.ttf;*.otf") && win[0].1[3].contains("$d.Multiselect = $true"));
        let linux = dialogs("linux", Pick::Folder, "Choose", &[]);
        assert_eq!((linux[0].0, linux[1].0), ("kdialog", "zenity"));
        assert!(linux[1].1.contains(&"--directory".to_owned()));
    }

    #[test]
    fn an_appimage_starts_itself() {
        let image = std::env::current_exe().unwrap();
        let inside = PathBuf::from("/tmp/.mount_x/usr/bin/polaris");
        assert_eq!(program_file(Some(image.clone()), Some(inside.clone())), Some(image));
        assert_eq!(program_file(Some("/no/such/file".into()), Some(inside.clone())), Some(inside));
    }

    #[test]
    fn paths_join_in_the_systems_form() {
        let joined = join_path("", [PathBuf::from("a"), PathBuf::from("b")]);
        assert_eq!(std::env::split_paths(&joined).count(), 2);
        assert!(local_offset().abs() <= 14 * 3600);
    }
}
