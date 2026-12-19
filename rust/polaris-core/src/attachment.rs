//! Files attached to a prompt.
//!
//! Same scheme as the Electron app: a copy of the file is kept under
//! `~/.polaris/attachments`, the prompt gets a line with its path (so the agent
//! can read or copy it), and an image of a type the models accept is also sent
//! inline (Claude: a base64 `image` block; Codex: a `data:` URL).

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Largest file we copy in.
pub const MAX_BYTES: u64 = 25 * 1024 * 1024;
/// Largest image sent inline (Claude's API refuses images over 5 MB).
pub const MAX_INLINE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    /// The stored copy.
    pub path: PathBuf,
    /// The original file name, for display.
    pub name: String,
    pub mime: String,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }

    /// An image the models take inline.
    pub fn inline_image(&self) -> bool {
        matches!(self.mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp")
            && std::fs::metadata(&self.path).is_ok_and(|m| m.len() <= MAX_INLINE_BYTES)
    }

    /// `data:<mime>;base64,...` for the stored copy.
    pub fn data_url(&self) -> Result<String> {
        Ok(format!("data:{};base64,{}", self.mime, self.base64()?))
    }

    pub fn base64(&self) -> Result<String> {
        let bytes = std::fs::read(&self.path).with_context(|| format!("reading attachment {}", self.name))?;
        Ok(base64(&bytes))
    }
}

pub fn dir() -> PathBuf {
    crate::store::home_dir().join("attachments")
}

pub fn mime_for(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "md" | "txt" | "log" | "csv" | "toml" | "yaml" | "yml" | "rs" | "ts" | "tsx" | "js" | "py" | "html" | "css" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Copies `src` into the attachment store.
pub fn import(src: &Path) -> Result<Attachment> {
    import_into(src, &dir())
}

pub fn import_into(src: &Path, store: &Path) -> Result<Attachment> {
    let meta = std::fs::metadata(src).with_context(|| format!("cannot read {}", src.display()))?;
    if !meta.is_file() {
        bail!("{} is not a file", src.display());
    }
    if meta.len() > MAX_BYTES {
        bail!("{} is larger than {} MB", src.display(), MAX_BYTES / 1024 / 1024);
    }
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_owned();
    // Keep the name readable but safe as a path component.
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    std::fs::create_dir_all(store)?;
    let dest = store.join(format!("{}-{safe}", crate::model::new_id("att")));
    std::fs::copy(src, &dest).with_context(|| format!("copying {}", src.display()))?;
    Ok(Attachment { path: dest, mime: mime_for(src).to_owned(), name })
}

/// The prompt with one `[Attached ...]` line per file.
pub fn prompt_with_paths(text: &str, attachments: &[Attachment]) -> String {
    let mut out = text.to_owned();
    for a in attachments {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        let kind = if a.is_image() { "image" } else { "file" };
        out.push_str(&format!("[Attached {kind} \"{}\" is saved at: {}]", a.name, a.path.display()));
    }
    out
}

/// Stores raw bytes (a pasted image) as an attachment.
pub fn import_bytes(name: &str, mime: &str, bytes: &[u8], store: &Path) -> Result<Attachment> {
    if bytes.len() as u64 > MAX_BYTES {
        bail!("{name} is larger than {} MB", MAX_BYTES / 1024 / 1024);
    }
    std::fs::create_dir_all(store)?;
    let dest = store.join(format!("{}-{name}", crate::model::new_id("att")));
    std::fs::write(&dest, bytes)?;
    Ok(Attachment { path: dest, name: name.to_owned(), mime: mime.to_owned() })
}

/// The local files named by a `text/uri-list` (or `x-special/gnome-copied-files`) clipboard payload.
pub fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("file://"))
        // `file://host/path`: only the local host is a file we can read.
        .map(|rest| rest.strip_prefix("localhost").unwrap_or(rest))
        .filter(|rest| rest.starts_with('/'))
        .map(|rest| PathBuf::from(percent_decode(rest)))
        .collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = hex {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn ext_for(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "img",
    }
}

/// What a paste puts in the composer.
#[derive(Debug, Clone)]
pub enum Pasted {
    /// Copied files, or an image, to attach.
    Files(Vec<Attachment>),
    /// Text to type in.
    Text(String),
    /// Nothing could be read: the caller asks the window's own clipboard.
    Nothing,
}

/// Text types, best first. Wayland apps offer the MIME names, X11 ones the atoms.
const TEXT_TYPES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];

/// The text type to read from what the clipboard offers, if any.
pub fn text_type(types: &str) -> Option<&'static str> {
    TEXT_TYPES.into_iter().find(|t| types.lines().any(|l| l.trim().eq_ignore_ascii_case(t)))
}

/// What the system clipboard holds: copied files, then text, then an image.
/// Text wins over an image offered beside it (a spreadsheet's cells come with a
/// picture of them); an image alone is attached. Reads through `wl-paste`
/// (Wayland) or `xclip` (X11), since the window library's own clipboard misses
/// what many Wayland apps copy; with neither it returns `Nothing`.
pub async fn from_clipboard() -> Result<Pasted> {
    use std::time::Duration;

    // With POLARIS_X11, main hides WAYLAND_DISPLAY from the window library and saves it here.
    let wayland = std::env::var("POLARIS_WAYLAND_DISPLAY").or_else(|_| std::env::var("WAYLAND_DISPLAY")).ok();
    let run = |ty: Option<String>| {
        let wayland = wayland.clone();
        async move {
            let attempts: Vec<(&str, Vec<String>)> = {
                let mut v = vec![];
                if wayland.is_some() {
                    let mut a: Vec<String> = vec!["--no-newline".into()];
                    match &ty {
                        Some(t) => a.extend(["--type".into(), t.clone()]),
                        None => a = vec!["--list-types".into()],
                    }
                    v.push(("wl-paste", a));
                }
                let mut a: Vec<String> = vec!["-selection".into(), "clipboard".into(), "-t".into()];
                a.push(ty.clone().unwrap_or_else(|| "TARGETS".into()));
                a.push("-o".into());
                v.push(("xclip", a));
                v
            };
            for (bin, a) in attempts {
                let mut cmd = crate::platform::acmd(bin);
                cmd.args(a).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true);
                if let Some(w) = &wayland {
                    cmd.env("WAYLAND_DISPLAY", w);
                }
                if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(3), cmd.output()).await {
                    if out.status.success() {
                        return Some(out.stdout);
                    }
                }
            }
            None
        }
    };

    let Some(types) = run(None).await else { return Ok(Pasted::Nothing) };
    let types = String::from_utf8_lossy(&types).into_owned();
    let has = |t: &str| types.lines().any(|l| l.trim() == t);

    for t in ["text/uri-list", "x-special/gnome-copied-files"] {
        if has(t) {
            if let Some(bytes) = run(Some(t.into())).await {
                let paths = parse_uri_list(&String::from_utf8_lossy(&bytes));
                if !paths.is_empty() {
                    return paths.iter().map(|p| import(p)).collect::<Result<Vec<_>>>().map(Pasted::Files);
                }
            }
        }
    }

    if let Some(ty) = text_type(&types) {
        return Ok(match run(Some(ty.into())).await {
            Some(bytes) if !bytes.is_empty() => Pasted::Text(String::from_utf8_lossy(&bytes).into_owned()),
            _ => Pasted::Nothing,
        });
    }

    let image = if has("image/png") { Some("image/png".to_owned()) } else { types.lines().map(str::trim).find(|l| l.starts_with("image/")).map(str::to_owned) };
    if let Some(mime) = image {
        if let Some(bytes) = run(Some(mime.clone())).await.filter(|b| !b.is_empty()) {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let name = format!("pasted-image-{secs}.{}", ext_for(&mime));
            return Ok(Pasted::Files(vec![import_bytes(&name, &mime, &bytes, &dir())?]));
        }
    }
    Ok(Pasted::Nothing)
}

/// The clipboard's text, read right away for a text field's Ctrl+V (iced's own clipboard
/// misses what many Wayland apps copy). `primary` reads the middle-click selection. Uses
/// `wl-paste` (Wayland) or `xclip` (X11) and gives up after a second; `None` on other systems,
/// when neither tool is there, or when the clipboard holds no text, so the caller falls back to
/// the window's clipboard.
pub fn clipboard_text_blocking(primary: bool) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let wayland = std::env::var("POLARIS_WAYLAND_DISPLAY").or_else(|_| std::env::var("WAYLAND_DISPLAY")).ok().filter(|w| !w.is_empty());
    let run = |bin: &str, args: &[&str]| -> Option<Vec<u8>> {
        let mut cmd = crate::platform::cmd(bin);
        cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        if let Some(w) = &wayland {
            cmd.env("WAYLAND_DISPLAY", w);
        }
        output_within(cmd, std::time::Duration::from_secs(1))
    };
    let mut attempts: Vec<(&str, Vec<&str>, Vec<&str>)> = vec![];
    if wayland.is_some() {
        let p: Vec<&str> = if primary { vec!["--primary"] } else { vec![] };
        let mut list = p.clone();
        list.push("--list-types");
        let mut get = p;
        get.extend(["--no-newline", "--type"]);
        attempts.push(("wl-paste", list, get));
    }
    let sel = if primary { "primary" } else { "clipboard" };
    attempts.push(("xclip", vec!["-selection", sel, "-t", "TARGETS", "-o"], vec!["-selection", sel, "-o", "-t"]));
    for (bin, list, get) in attempts {
        let Some(types) = run(bin, &list) else { continue };
        let ty = text_type(&String::from_utf8_lossy(&types))?;
        let mut args = get;
        args.push(ty);
        return run(bin, &args).map(|b| String::from_utf8_lossy(&b).into_owned());
    }
    None
}

/// Runs `cmd` and returns its stdout if it exits successfully within `limit`; killed otherwise.
fn output_within(mut cmd: std::process::Command, limit: std::time::Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let deadline = std::time::Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let buf = reader.join().ok()?;
                return status.success().then_some(buf);
            }
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_in_the_best_type_offered() {
        assert_eq!(text_type("text/html\ntext/plain\nUTF8_STRING\n"), Some("UTF8_STRING"));
        assert_eq!(text_type("TEXT\nSTRING\n"), Some("STRING"));
        assert_eq!(text_type("text/plain;charset=utf-8\ntext/plain\n"), Some("text/plain;charset=utf-8"));
        assert_eq!(text_type("image/png\n"), None);
        assert_eq!(text_type("text/html\n"), None);
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn reads_copied_file_uris() {
        let list = "# copied\nfile:///home/a/my%20shot.png\nfile://localhost/tmp/b.txt\nhttps://x.y/z\nfile://otherhost/c\n";
        assert_eq!(parse_uri_list(list), vec![PathBuf::from("/home/a/my shot.png"), PathBuf::from("/tmp/b.txt")]);
        // GNOME's format has the action on the first line.
        assert_eq!(parse_uri_list("copy\nfile:///tmp/a%25b"), vec![PathBuf::from("/tmp/a%b")]);
    }

    #[test]
    fn imports_a_copy_and_describes_it() {
        let root = std::env::temp_dir().join(crate::model::new_id("att-test"));
        std::fs::create_dir_all(&root).unwrap();
        let src = root.join("my shot.png");
        std::fs::write(&src, b"png").unwrap();
        let a = import_into(&src, &root.join("store")).unwrap();
        assert_eq!(a.name, "my shot.png");
        assert!(a.is_image() && a.inline_image());
        assert!(a.path.starts_with(root.join("store")) && a.path.exists());
        assert_eq!(a.data_url().unwrap(), "data:image/png;base64,cG5n");
        let p = prompt_with_paths("look", std::slice::from_ref(&a));
        assert!(p.starts_with("look\n\n[Attached image \"my shot.png\" is saved at: "));
        assert!(import_into(&root, &root).is_err(), "folders are refused");
        std::fs::remove_dir_all(root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn output_within_returns_stdout_and_stops_slow_programs() {
        use std::process::Stdio;
        use std::time::{Duration, Instant};
        let mut quick = std::process::Command::new("sh");
        quick.args(["-c", "printf hello"]).stdout(Stdio::piped());
        assert_eq!(output_within(quick, Duration::from_secs(5)).as_deref(), Some(&b"hello"[..]));

        let mut failing = std::process::Command::new("sh");
        failing.args(["-c", "printf x; exit 1"]).stdout(Stdio::piped());
        assert_eq!(output_within(failing, Duration::from_secs(5)), None);

        let mut slow = std::process::Command::new("sleep");
        slow.arg("10").stdout(Stdio::piped());
        let started = Instant::now();
        assert_eq!(output_within(slow, Duration::from_millis(200)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
