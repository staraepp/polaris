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
use std::os::unix::net::UnixStream;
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

/// Every place Discord (native, Snap, Flatpak, Vesktop bridges) may keep its socket.
fn socket_paths() -> Vec<PathBuf> {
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

/// `POLARIS_DISCORD_DEBUG=1` prints the IPC conversation to stderr.
fn dbg_log(msg: &str) {
    if std::env::var_os("POLARIS_DISCORD_DEBUG").is_some() {
        eprintln!("[discord] {msg}");
    }
}

/// One live connection that has finished the handshake.
struct Conn {
    stream: Arc<Mutex<UnixStream>>,
    dead: Arc<AtomicBool>,
}

impl Conn {
    fn open(client_id: &str) -> Option<Conn> {
        for path in socket_paths() {
            let Ok(mut s) = UnixStream::connect(&path) else { continue };
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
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
            let _ = s.set_read_timeout(None);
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
            let _ = s.shutdown(std::net::Shutdown::Both);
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
        let mut a = json!({"name": "Polaris", "type": 0, "instance": false});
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

/// Everything the card can draw from, gathered by the app.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub status: Option<Status>,
    pub project: Option<String>,
    pub model: String,
    pub tool: Option<String>,
    /// File name (not the full path) the tool touches, when it names one.
    pub file: Option<String>,
    pub tool_secs: Option<u64>,
    /// Tokens used since Polaris was opened.
    pub tokens: u64,
    /// Messages in the active thread.
    pub messages: usize,
    pub started: u64,
    pub now: u64,
    pub session_used: Option<f32>,
    pub weekly_used: Option<f32>,
    pub cost_today: f64,
    pub cost_total: f64,
    pub turns_total: usize,
    pub threads: usize,
    pub github: Option<String>,
    pub show_project: bool,
}

const WORKING_IMG: &str = "https://cdn.qualit.ly/clawd-working-building.gif";
const THINKING_IMG: &str = "https://cdn.qualit.ly/clawd-working-typing.gif";
const IDLE_IMG: &str = "https://cdn.qualit.ly/clawd-sleeping.gif";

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

fn fmt_elapsed(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m", secs / 60),
        _ => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
    }
}

/// The card for a snapshot. Idle rotates through the lifetime frames, as claude-rpc's does.
pub fn render(s: &Snapshot) -> Card {
    let status = s.status.unwrap_or(Status::Idle);
    let project = s.project.as_deref().filter(|_| s.show_project);
    let in_project = |verb: &str| match project {
        Some(p) => format!("Using Polaris · {verb} in {p}"),
        None => format!("Using Polaris · {verb}"),
    };
    let tokens = (s.tokens > 0).then(|| format!("{} tokens", fmt_tokens(s.tokens)));
    let join = |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let (details, state, big, small, small_text) = match status {
        Status::Working => (
            in_project("Working"),
            join(vec![
                s.tool.clone(),
                s.file.clone().filter(|_| s.show_project),
                s.tool_secs.map(fmt_elapsed),
                tokens,
            ]),
            WORKING_IMG,
            "working",
            "Working",
        ),
        Status::Thinking => (
            in_project("Thinking"),
            join(vec![Some(s.model.clone()), (s.messages > 0).then(|| format!("{} messages", s.messages)), tokens]),
            THINKING_IMG,
            "thinking",
            "Thinking",
        ),
        Status::Idle => {
            let mut frames: Vec<(String, String)> = vec![(
                in_project("Idle"),
                join(vec![Some(s.model.clone()), (s.cost_today > 0.0).then(|| format!("{} today", fmt_cost(s.cost_today)))]),
            )];
            if let Some(w) = s.weekly_used {
                frames.push((
                    "Using Polaris · Usage".into(),
                    join(vec![Some(format!("{w:.0}% weekly")), s.session_used.map(|v| format!("{v:.0}% of 5 h session"))]),
                ));
            }
            if s.cost_total > 0.0 {
                frames.push((format!("Using Polaris · {} today", fmt_cost(s.cost_today)), format!("{} all-time", fmt_cost(s.cost_total))));
            }
            if s.turns_total > 0 {
                frames.push((
                    "Using Polaris · Lifetime".into(),
                    format!("{} turns · {} threads", s.turns_total, s.threads),
                ));
            }
            let (d, st) = frames[(s.now / 20) as usize % frames.len()].clone();
            (d, st, IDLE_IMG, "idle", "Idle")
        }
    };
    let mut buttons = vec![];
    if let (Some(url), true) = (&s.github, s.show_project) {
        buttons.push(("View on GitHub →".to_owned(), url.clone()));
    }
    Card {
        details,
        state,
        large_image: big.into(),
        large_text: join(vec![
            Some("Using Polaris".into()),
            Some(s.model.clone()),
            Some(fmt_elapsed(s.now.saturating_sub(s.started))).filter(|_| s.started > 0),
        ]),
        small_image: small.into(),
        small_text: small_text.into(),
        start: (s.started > 0).then_some(s.started),
        buttons,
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
    fn working_card_names_polaris_and_hides_project_on_request() {
        let mut s = Snapshot {
            status: Some(Status::Working),
            project: Some("secret".into()),
            model: "Claude Opus 5.5".into(),
            tool: Some("Edit".into()),
            file: Some("main.rs".into()),
            started: 100,
            now: 160,
            show_project: true,
            ..Default::default()
        };
        let c = render(&s);
        assert_eq!(c.details, "Using Polaris · Working in secret");
        assert!(c.state.contains("Edit") && c.state.contains("main.rs"));
        assert!(c.large_text.starts_with("Using Polaris"));
        s.show_project = false;
        let c = render(&s);
        assert!(!c.details.contains("secret") && !c.state.contains("main.rs"));
    }

    #[test]
    fn idle_card_rotates_and_skips_empty_frames() {
        let mut s = Snapshot { project: Some("p".into()), model: "M".into(), show_project: true, now: 0, ..Default::default() };
        assert_eq!(render(&s).details, "Using Polaris · Idle in p");
        s.weekly_used = Some(40.0);
        s.now = 20;
        assert_eq!(render(&s).details, "Using Polaris · Usage");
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
