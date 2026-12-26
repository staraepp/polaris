//! Discord Rich Presence, built in (after claude-rpc, MIT, github.com/rar-file/claude-rpc).
//!
//! claude-rpc is a separate daemon fed by Claude Code hooks. Here Polaris already
//! knows what is going on, so it talks to Discord's local IPC socket itself: no
//! daemon, no hooks, no Node. A background thread keeps the connection alive:
//! it reconnects when Discord starts later or restarts, answers pings and
//! re-asserts the card every few seconds, so the card is there whenever Polaris
//! is open and Discord is running. Local only: nothing but the Discord client on
//! this machine ever sees the card text.
//!
//! Wire format (unchanged Discord IPC): `<op: u32 LE><len: u32 LE><json>`;
//! op 0 handshake, 1 frame, 2 close, 3 ping, 4 pong.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// claude-rpc's bundled Discord application, so the card works with no setup.
/// Settings can point at another application id.
pub const DEFAULT_CLIENT_ID: &str = "1506443909406920948";

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;
/// Re-sending the same card keeps it alive across Discord hiccups and bridges.
const KEEPALIVE: Duration = Duration::from_secs(15);

pub fn encode_frame(op: u32, data: &Value) -> Vec<u8> {
    let body = data.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend(op.to_le_bytes());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

fn read_frame(s: &mut impl Read) -> std::io::Result<(u32, Value)> {
    let mut head = [0u8; 8];
    s.read_exact(&mut head)?;
    let op = u32::from_le_bytes(head[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    if len > 1 << 20 {
        return Err(std::io::Error::other("oversized frame"));
    }
    let mut body = vec![0u8; len];
    s.read_exact(&mut body)?;
    Ok((op, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

/// Discord's local socket on Linux and macOS.
#[cfg(unix)]
mod ipc {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    /// Every place Discord (native, Snap, Flatpak, Vesktop bridges) may keep its socket.
    pub fn socket_paths() -> Vec<PathBuf> {
        let base = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
            .iter()
            .find_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let mut dirs = vec![
            base.clone(),
            base.join("snap.discord"),
            base.join("app/com.discordapp.Discord"),
            base.join("app/com.discordapp.DiscordCanary"),
            base.join("app/dev.vencord.Vesktop"),
        ];
        if base != Path::new("/tmp") {
            dirs.push(PathBuf::from("/tmp"));
        }
        dirs.iter().flat_map(|d| (0..10).map(move |i| d.join(format!("discord-ipc-{i}")))).filter(|p| p.exists()).collect()
    }

    pub struct Pipe(UnixStream);

    impl Pipe {
        /// Reads and writes give up after five seconds until [`Pipe::ready`].
        pub fn connect(path: &Path) -> std::io::Result<Pipe> {
            let s = UnixStream::connect(path)?;
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
            Ok(Pipe(s))
        }
        pub fn ready(&mut self) {
            let _ = self.0.set_read_timeout(None);
        }
        pub fn try_clone(&self) -> std::io::Result<Pipe> {
            self.0.try_clone().map(Pipe)
        }
        pub fn close(&self) {
            let _ = self.0.shutdown(std::net::Shutdown::Both);
        }
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
}

/// Discord's named pipe on Windows.
#[cfg(windows)]
mod ipc {
    use std::fs::File;
    use std::io::{Error, ErrorKind, Read, Write};
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn PeekNamedPipe(pipe: *mut core::ffi::c_void, buffer: *mut u8, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
    }

    pub fn socket_paths() -> Vec<PathBuf> {
        (0..10).map(|i| PathBuf::from(format!(r"\\?\pipe\discord-ipc-{i}"))).collect()
    }

    /// A pipe handle serializes its operations, so a read must never sit
    /// waiting while we want to write: reads start only once data is there.
    pub struct Pipe {
        file: File,
        closed: Arc<AtomicBool>,
        timeout: Option<Duration>,
    }

    impl Pipe {
        pub fn connect(path: &Path) -> std::io::Result<Pipe> {
            let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
            Ok(Pipe { file, closed: Arc::default(), timeout: Some(Duration::from_secs(5)) })
        }
        pub fn ready(&mut self) {
            self.timeout = None;
        }
        pub fn try_clone(&self) -> std::io::Result<Pipe> {
            Ok(Pipe { file: self.file.try_clone()?, closed: self.closed.clone(), timeout: self.timeout })
        }
        pub fn close(&self) {
            self.closed.store(true, Ordering::SeqCst);
        }
        fn available(&self) -> std::io::Result<u32> {
            let mut n = 0;
            // SAFETY: the handle is open for the life of `self`; only `n` is written.
            let ok = unsafe { PeekNamedPipe(self.file.as_raw_handle().cast(), std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut n, std::ptr::null_mut()) };
            if ok == 0 { Err(Error::last_os_error()) } else { Ok(n) }
        }
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let since = Instant::now();
            while self.available()? == 0 {
                if self.closed.load(Ordering::SeqCst) {
                    return Err(ErrorKind::ConnectionAborted.into());
                }
                if self.timeout.is_some_and(|t| since.elapsed() > t) {
                    return Err(ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            self.file.read(buf)
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.file.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}

/// `POLARIS_DISCORD_DEBUG=1` prints the IPC conversation to stderr.
fn dbg_log(msg: &str) {
    if std::env::var_os("POLARIS_DISCORD_DEBUG").is_some() {
        eprintln!("[discord] {msg}");
    }
}

/// One live connection that has finished the handshake.
struct Conn {
    stream: Arc<Mutex<ipc::Pipe>>,
    dead: Arc<AtomicBool>,
}

impl Conn {
    fn open(client_id: &str) -> Option<Conn> {
        for path in ipc::socket_paths() {
            let Ok(mut s) = ipc::Pipe::connect(&path) else { continue };
            if s.write_all(&encode_frame(OP_HANDSHAKE, &json!({"v": 1, "client_id": client_id}))).is_err() {
                continue;
            }
            // The first frame back is READY (or an error / close for a bad client id).
            match read_frame(&mut s) {
                Ok((OP_FRAME, v)) if v["evt"] == "READY" => dbg_log(&format!("ready on {}", path.display())),
                other => {
                    dbg_log(&format!("handshake on {} failed: {other:?}", path.display()));
                    continue;
                }
            }
            s.ready();
            let Ok(reader) = s.try_clone() else { continue };
            let stream = Arc::new(Mutex::new(s));
            let dead = Arc::new(AtomicBool::new(false));
            let (w, d) = (stream.clone(), dead.clone());
            std::thread::spawn(move || {
                let mut reader = reader;
                loop {
                    match read_frame(&mut reader) {
                        Ok((OP_PING, v)) => {
                            if w.lock().map(|mut s| s.write_all(&encode_frame(OP_PONG, &v))).map_or(true, |r| r.is_err()) {
                                break;
                            }
                        }
                        Ok((OP_CLOSE, v)) => {
                            dbg_log(&format!("closed: {v}"));
                            break;
                        }
                        Err(e) => {
                            dbg_log(&format!("read error: {e}"));
                            break;
                        }
                        Ok((_, v)) => dbg_log(&format!("reply: {v}")),
                    }
                }
                d.store(true, Ordering::SeqCst);
            });
            return Some(Conn { stream, dead });
        }
        None
    }

    fn alive(&self) -> bool {
        !self.dead.load(Ordering::SeqCst)
    }

    fn send(&self, op: u32, v: &Value) -> bool {
        let ok = self.stream.lock().map(|mut s| s.write_all(&encode_frame(op, v)).is_ok()).unwrap_or(false);
        if !ok {
            self.dead.store(true, Ordering::SeqCst);
        }
        ok
    }

    fn set_activity(&self, nonce: u64, card: Option<&Card>) -> bool {
        let activity = card.map(Card::activity_json).unwrap_or(Value::Null);
        self.send(
            OP_FRAME,
            &json!({"cmd": "SET_ACTIVITY", "nonce": nonce.to_string(), "args": {"pid": std::process::id(), "activity": activity}}),
        )
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        // Clear the card on the way out; Discord also drops it when the socket closes.
        let _ = self.set_activity(0, None);
        if let Ok(s) = self.stream.lock() {
            s.close();
        }
    }
}

/// What the Discord profile shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Card {
    pub details: String,
    pub state: String,
    pub large_image: String,
    pub large_text: String,
    pub small_image: String,
    pub small_text: String,
    /// Unix seconds the elapsed timer counts from.
    pub start: Option<u64>,
    /// (label, url), at most two.
    pub buttons: Vec<(String, String)>,
}

impl Card {
    fn activity_json(&self) -> Value {
        // `status_display_type` 2: the member list shows the "Working with …" line.
        let mut a = json!({"name": "Polaris", "type": 0, "instance": false, "status_display_type": 2});
        let put = |a: &mut Value, k: &str, v: &str| {
            if !v.is_empty() {
                a[k] = json!(clip(v, 128));
            }
        };
        put(&mut a, "details", &self.details);
        put(&mut a, "state", &self.state);
        if let Some(s) = self.start {
            a["timestamps"] = json!({"start": s});
        }
        let mut assets = serde_json::Map::new();
        for (k, v) in [
            ("large_image", &self.large_image),
            ("large_text", &self.large_text),
            ("small_image", &self.small_image),
            ("small_text", &self.small_text),
        ] {
            if !v.is_empty() {
                assets.insert(k.into(), json!(clip(v, 256)));
            }
        }
        if !assets.is_empty() {
            a["assets"] = Value::Object(assets);
        }
        if !self.buttons.is_empty() {
            a["buttons"] = json!(self.buttons.iter().take(2).map(|(l, u)| json!({"label": clip(l, 32), "url": u})).collect::<Vec<_>>());
        }
        a
    }
}

/// Discord rejects fields over its limits; cut on a character boundary.
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

// ---- claude-rpc hand-off -------------------------------------------------
//
// Discord's profile shows one card, and a claude-rpc daemon (fed by the same
// Claude Code hooks Polaris turns fire) registered first wins, so Polaris's card
// never showed. While Polaris shows its card it snoozes claude-rpc through its
// own pause marker (`$TMPDIR/claude-rpc/pause.json`, `{ "until": <epoch ms> }`,
// what `claude-rpc pause` writes). The marker is short-lived and refreshed, so
// claude-rpc comes back by itself within a minute if Polaris dies; a longer
// pause the user set is left alone.

const PAUSE_LEASE_MS: u64 = 60_000;

fn claude_rpc_pause_path() -> PathBuf {
    std::env::temp_dir().join("claude-rpc").join("pause.json")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn pause_until(path: &Path) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["until"].as_f64())
        .map(|u| u as u64)
        .unwrap_or(0)
}

fn is_symlink(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// Keep claude-rpc snoozed for another lease; `false` when a user pause outlasts ours.
fn hold_claude_rpc(path: &Path) -> bool {
    let now = now_ms();
    if pause_until(path) > now + PAUSE_LEASE_MS * 2 {
        return false;
    }
    if let Some(dir) = path.parent() {
        if !dir.exists() {
            // Only step in when claude-rpc is installed and has made its state dir.
            return false;
        }
        // The folder is in the shared temp dir: never write through a symlink
        // another user may have planted there.
        if is_symlink(dir) {
            return false;
        }
    }
    if is_symlink(path) {
        return false;
    }
    let _ = std::fs::write(path, json!({"until": now + PAUSE_LEASE_MS}).to_string());
    true
}

/// Give claude-rpc its card back, unless the marker is now a user pause.
fn release_claude_rpc(path: &Path) {
    if pause_until(path) <= now_ms() + PAUSE_LEASE_MS * 2 {
        let _ = std::fs::remove_file(path);
    }
}

enum Cmd {
    Card(Option<Card>),
    Client(String),
}

/// Handle to the background connection thread.
pub struct Presence {
    tx: Sender<Cmd>,
}

impl Presence {
    pub fn start(client_id: &str) -> Presence {
        let (tx, rx) = mpsc::channel();
        let client = client_id.to_owned();
        std::thread::Builder::new().name("discord-presence".into()).spawn(move || run(rx, client)).ok();
        Presence { tx }
    }

    /// `None` clears the card (and lets the thread idle without connecting).
    pub fn set(&self, card: Option<Card>) {
        let _ = self.tx.send(Cmd::Card(card));
    }

    pub fn set_client_id(&self, id: &str) {
        let _ = self.tx.send(Cmd::Client(id.to_owned()));
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        // The thread may not outlive the process long enough to clean up itself.
        release_claude_rpc(&claude_rpc_pause_path());
    }
}

fn run(rx: mpsc::Receiver<Cmd>, mut client: String) {
    let mut card: Option<Card> = None;
    let mut nonce = 1u64;
    // Wait up to `d` for commands, folding them into the current state; `false` when the app is gone.
    let wait = |card: &mut Option<Card>, client: &mut String, d: Duration| -> Result<bool, ()> {
        match rx.recv_timeout(d) {
            Ok(c) => {
                let mut changed = apply(c, card, client);
                while let Ok(c) = rx.try_recv() {
                    changed |= apply(c, card, client);
                }
                Ok(changed)
            }
            Err(RecvTimeoutError::Timeout) => Ok(false),
            Err(RecvTimeoutError::Disconnected) => Err(()),
        }
    };
    loop {
        // No card to show: stay disconnected (a disabled card must not hold the socket).
        if card.is_none() {
            if wait(&mut card, &mut client, Duration::from_secs(2)).is_err() {
                return;
            }
            continue;
        }
        let Some(conn) = Conn::open(&client) else {
            // Discord is not running (yet): keep trying, so the card appears when it starts.
            if wait(&mut card, &mut client, Duration::from_secs(5)).is_err() {
                return;
            }
            continue;
        };
        let mut last_sent = Instant::now() - KEEPALIVE;
        let mut sent: Option<Card> = None;
        let pause = claude_rpc_pause_path();
        let mut holding = false;
        let mut last_hold = Instant::now() - KEEPALIVE;
        while conn.alive() {
            if last_hold.elapsed() >= KEEPALIVE {
                holding |= hold_claude_rpc(&pause);
                last_hold = Instant::now();
            }
            let before = client.clone();
            if wait(&mut card, &mut client, Duration::from_secs(1)).is_err() {
                if holding {
                    release_claude_rpc(&pause);
                }
                return;
            }
            if client != before || card.is_none() {
                break; // reconnect with the new id, or drop the connection
            }
            if sent != card || last_sent.elapsed() >= KEEPALIVE {
                nonce += 1;
                if !conn.set_activity(nonce, card.as_ref()) {
                    break;
                }
                sent = card.clone();
                last_sent = Instant::now();
            }
        }
        if holding {
            release_claude_rpc(&pause);
        }
        drop(conn);
        if wait(&mut card, &mut client, Duration::from_secs(3)).is_err() {
            return;
        }
    }
}

fn apply(c: Cmd, card: &mut Option<Card>, client: &mut String) -> bool {
    match c {
        Cmd::Card(c) => {
            let changed = *card != c;
            *card = c;
            changed
        }
        Cmd::Client(id) => {
            let id = if id.trim().is_empty() { DEFAULT_CLIENT_ID.to_owned() } else { id.trim().to_owned() };
            let changed = *client != id;
            *client = id;
            changed
        }
    }
}

// ---- what the card says ----------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Thinking,
    Working,
}

/// Everything the card draws from, gathered by the app.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub status: Option<Status>,
    pub model: String,
    /// Unix seconds the elapsed timer counts from.
    pub started: u64,
    pub github: Option<String>,
    pub show_project: bool,
    /// Where the work happens, from [`place`]: the project, and the thread when that is turned on.
    pub place: Option<String>,
}

/// Polaris's star, awake and asleep (`polaris-app/assets/discord`). Discord
/// fetches card art by URL, so these are pinned to the commit that added them.
const WORKING_IMG: &str = "https://raw.githubusercontent.com/staraepp/polaris/11e1ca54b68883f6c9baf95f6595de724eb4d799/rust/polaris-app/assets/discord/working.gif";
const IDLE_IMG: &str = "https://raw.githubusercontent.com/staraepp/polaris/11e1ca54b68883f6c9baf95f6595de724eb4d799/rust/polaris-app/assets/discord/idle.gif";

pub fn fmt_tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

pub fn fmt_cost(c: f64) -> String {
    if c < 10.0 { format!("${c:.2}") } else { format!("${c:.0}") }
}

/// What follows "In " on the card: the project (`Settings.discord_show_project`), with the thread
/// only when the user turned that on (`Settings.discord_show_names`). `None` with both off.
pub fn place(show_project: bool, show_thread: bool, project: Option<&str>, thread: Option<&str>) -> Option<String> {
    let project = project.filter(|_| show_project || show_thread)?;
    Some(match thread.filter(|_| show_thread) {
        Some(t) => format!("{project} / {t}"),
        None => project.to_owned(),
    })
}

/// The card for a snapshot: "Working with <model>", "In <place>" (or
/// "In a project" when there is none; the card's title already says Polaris), and
/// the star, awake while a turn runs and asleep otherwise.
pub fn render(s: &Snapshot) -> Card {
    let (verb, image) = match s.status.unwrap_or(Status::Idle) {
        Status::Working | Status::Thinking => ("Working", WORKING_IMG),
        Status::Idle => ("Idle", IDLE_IMG),
    };
    let mut buttons = vec![];
    if let (Some(url), true) = (&s.github, s.show_project) {
        buttons.push(("View on GitHub →".to_owned(), url.clone()));
    }
    Card {
        details: format!("{verb} with {}", s.model),
        state: match s.place.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => format!("In {p}"),
            None => "In a project".into(),
        },
        large_image: image.into(),
        large_text: "Polaris".into(),
        start: (s.started > 0).then_some(s.started),
        buttons,
        ..Card::default()
    }
}

/// `https://github.com/owner/repo` for a checkout whose `origin` is on GitHub. Reads
/// `.git/config` directly; no shell-out and no network.
pub fn github_url(project: &Path) -> Option<String> {
    let cfg = std::fs::read_to_string(project.join(".git/config")).ok()?;
    let mut in_origin = false;
    for line in cfg.lines().map(str::trim) {
        if line.starts_with('[') {
            in_origin = line.replace(' ', "") == "[remote\"origin\"]";
        } else if in_origin {
            if let Some(url) = line.strip_prefix("url").and_then(|r| r.trim_start().strip_prefix('=')) {
                let url = url.trim();
                let path = url
                    .strip_prefix("git@github.com:")
                    .or_else(|| url.strip_prefix("ssh://git@github.com/"))
                    .or_else(|| url.strip_prefix("https://github.com/"))
                    .or_else(|| url.strip_prefix("http://github.com/"))?;
                let path = path.trim_end_matches('/').trim_end_matches(".git");
                return (path.split('/').count() == 2).then(|| format!("https://github.com/{path}"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_layout() {
        let f = encode_frame(1, &json!({"a": 1}));
        assert_eq!(&f[0..4], &1u32.to_le_bytes());
        assert_eq!(&f[4..8], &7u32.to_le_bytes());
        assert_eq!(&f[8..], br#"{"a":1}"#);
        let (op, v) = read_frame(&mut &f[..]).unwrap();
        assert_eq!((op, v["a"].as_i64()), (1, Some(1)));
    }

    #[test]
    fn card_says_what_it_works_with() {
        let mut s = Snapshot { status: Some(Status::Working), model: "Claude Opus 5.5".into(), started: 100, github: Some("https://github.com/a/b".into()), show_project: true, place: None };
        let c = render(&s);
        assert_eq!((c.details.as_str(), c.state.as_str()), ("Working with Claude Opus 5.5", "In a project"));
        s.place = Some("polaris / Fix the sidebar".into());
        assert_eq!(render(&s).state, "In polaris / Fix the sidebar");
        assert!(c.large_image.ends_with("/working.gif") && c.buttons.len() == 1);
        s.status = Some(Status::Idle);
        s.show_project = false;
        let c = render(&s);
        assert_eq!(c.details, "Idle with Claude Opus 5.5");
        assert!(c.large_image.ends_with("/idle.gif") && c.buttons.is_empty());
    }

    #[test]
    fn the_card_names_the_project_and_the_thread_only_when_asked() {
        let at = |project, thread| place(project, thread, Some("polaris"), Some("Fix the sidebar"));
        assert_eq!(at(true, false).as_deref(), Some("polaris"));
        assert_eq!(at(true, true).as_deref(), Some("polaris / Fix the sidebar"));
        assert_eq!(at(false, false), None);
        assert_eq!(place(true, false, None, None), None);
    }

    #[test]
    fn the_card_names_nothing_until_the_user_turns_it_on() {
        use crate::model::Settings;
        let card = |st: &Settings| {
            let place = place(st.discord_show_project, st.discord_show_names, Some("secret"), Some("Fix it"));
            render(&Snapshot { github: Some("https://github.com/acme/secret".into()), show_project: st.discord_show_project, place, ..Default::default() })
        };
        // A new install, and a file from before, where the setting was on by default.
        for file in ["{}", r#"{"discord": true, "discord_show_project": true}"#] {
            let st: Settings = serde_json::from_str(file).unwrap();
            assert!(st.discord, "the card itself stays on");
            let c = card(&st);
            assert_eq!(c.state, "In a project", "{file}");
            assert!(c.buttons.is_empty(), "{file}");
        }
        // Turned on, it is kept in the state file.
        let on = Settings { discord_show_project: true, ..Default::default() };
        let kept: Settings = serde_json::from_str(&serde_json::to_string(&on).unwrap()).unwrap();
        let c = card(&kept);
        assert_eq!((c.state.as_str(), c.buttons.len()), ("In secret", 1));
    }

    #[test]
    fn limits_are_respected() {
        let c = Card { details: "x".repeat(300), ..Default::default() };
        assert_eq!(c.activity_json()["details"].as_str().unwrap().chars().count(), 128);
    }

    #[test]
    fn claude_rpc_lease_respects_user_pause() {
        let dir = std::env::temp_dir().join(format!("polaris-crpc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("pause.json");
        assert!(hold_claude_rpc(&p));
        assert!(pause_until(&p) > now_ms());
        release_claude_rpc(&p);
        assert!(!p.exists());
        let user = now_ms() + 3_600_000;
        std::fs::write(&p, json!({"until": user}).to_string()).unwrap();
        assert!(!hold_claude_rpc(&p));
        release_claude_rpc(&p);
        assert_eq!(pause_until(&p), user);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn github_remote() {
        let dir = std::env::temp_dir().join(format!("polaris-gh-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/config"), "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = git@github.com:me/repo.git\n").unwrap();
        assert_eq!(github_url(&dir).as_deref(), Some("https://github.com/me/repo"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
