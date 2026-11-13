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

/// What the system clipboard holds that we can attach: copied files, or an image.
/// Reads through `wl-paste` (Wayland) or `xclip` (X11); with neither, or with only
/// text on the clipboard, it returns nothing and the caller pastes text as usual.
pub async fn from_clipboard() -> Result<Vec<Attachment>> {
    use std::time::Duration;
    use tokio::process::Command;

    // Polaris may have hidden WAYLAND_DISPLAY from the window library; main saves it.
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
                let mut cmd = Command::new(bin);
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

    let Some(types) = run(None).await else { return Ok(vec![]) };
    let types = String::from_utf8_lossy(&types).into_owned();
    let has = |t: &str| types.lines().any(|l| l.trim() == t);

    for t in ["text/uri-list", "x-special/gnome-copied-files"] {
        if has(t) {
            if let Some(bytes) = run(Some(t.into())).await {
                let paths = parse_uri_list(&String::from_utf8_lossy(&bytes));
                if !paths.is_empty() {
                    return paths.iter().map(|p| import(p)).collect();
                }
            }
        }
    }

    let image = if has("image/png") { Some("image/png".to_owned()) } else { types.lines().map(str::trim).find(|l| l.starts_with("image/")).map(str::to_owned) };
    if let Some(mime) = image {
        if let Some(bytes) = run(Some(mime.clone())).await.filter(|b| !b.is_empty()) {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let name = format!("pasted-image-{secs}.{}", ext_for(&mime));
            return Ok(vec![import_bytes(&name, &mime, &bytes, &dir())?]);
        }
    }
    Ok(vec![])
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
}
