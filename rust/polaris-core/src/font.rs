//! Custom interface font: read the family name out of a TTF/OTF file and keep a copy.

use crate::model::CustomFont;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

pub fn fonts_dir() -> PathBuf {
    crate::store::home_dir().join("fonts")
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

/// The family name (name ID 16, else 1) of a TrueType/OpenType font.
pub fn family_name(b: &[u8]) -> Option<String> {
    if !matches!(b.get(0..4)?, [0, 1, 0, 0] | b"OTTO" | b"true") {
        return None;
    }
    let tables = u16_at(b, 4)?;
    let name_off = (0..tables).find_map(|i| {
        let rec = 12 + i * 16;
        (b.get(rec..rec + 4)? == b"name").then(|| u32_at(b, rec + 8)).flatten()
    })?;
    let count = u16_at(b, name_off + 2)?;
    let strings = name_off + u16_at(b, name_off + 4)?;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let r = name_off + 6 + i * 12;
        let (platform, id) = (u16_at(b, r)?, u16_at(b, r + 6)?);
        if id != 1 && id != 16 {
            continue;
        }
        let (len, off) = (u16_at(b, r + 8)?, u16_at(b, r + 10)?);
        let raw = b.get(strings + off..strings + off + len)?;
        let text = match platform {
            0 | 3 => String::from_utf16(&raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()).ok()?,
            1 => raw.iter().map(|&c| c as char).collect(),
            _ => continue,
        };
        // Prefer the typographic family (16), then Windows names over Mac ones.
        let rank = (id == 16) as u8 * 2 + (platform != 1) as u8;
        if !text.is_empty() && best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, t)| t)
}

/// Copies a font file into the fonts folder after checking that it is a font.
pub fn install(src: &Path) -> Result<CustomFont> {
    // A font is a few MB at most; refuse anything huge before reading it all.
    const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;
    let len = std::fs::metadata(src).with_context(|| format!("reading {}", src.display()))?.len();
    if len > MAX_FONT_BYTES {
        bail!("That font file is too large (over 32 MB).");
    }
    let bytes = std::fs::read(src).with_context(|| format!("reading {}", src.display()))?;
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "ttf" && ext != "otf" {
        bail!("Choose a .ttf or .otf file.");
    }
    let Some(family) = family_name(&bytes) else {
        bail!("{} is not a usable font file.", src.display());
    };
    let dir = fonts_dir();
    crate::store::private_dir(&dir)?;
    let file = format!("custom.{ext}");
    // Only one custom font at a time; drop the other extension's copy.
    for old in ["custom.ttf", "custom.otf"] {
        let _ = std::fs::remove_file(dir.join(old));
    }
    std::fs::write(dir.join(&file), &bytes)?;
    Ok(CustomFont { file, family })
}

/// Installed font families, from fontconfig (`fc-list`). Empty when fontconfig is missing.
pub fn system_families() -> Vec<String> {
    let Ok(out) = std::process::Command::new("fc-list").args([":", "family"]).output() else { return vec![] };
    let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        // One face lists every alias ("Name,Other Name"): the first is the primary family.
        .filter_map(|l| l.split(',').next())
        .map(|n| n.trim().replace("\\-", "-"))
        .filter(|n| !n.is_empty() && !n.starts_with('.'))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

pub fn load(font: &CustomFont) -> Option<Vec<u8>> {
    // The name comes from the state file: only ever read our own two files.
    if font.file != "custom.ttf" && font.file != "custom.otf" {
        return None;
    }
    std::fs::read(fonts_dir().join(&font.file)).ok()
}

pub fn remove() {
    for f in ["custom.ttf", "custom.otf"] {
        let _ = std::fs::remove_file(fonts_dir().join(f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal sfnt with one `name` table holding family "Test Sans" (Windows, UTF-16BE).
    fn tiny() -> Vec<u8> {
        let name: Vec<u16> = "Test Sans".encode_utf16().collect();
        let mut s = vec![];
        for u in &name {
            s.extend(u.to_be_bytes());
        }
        let mut table = vec![0, 0, 0, 1, 0, 18]; // format, count, string offset
        for v in [3u16, 1, 0x409, 1, s.len() as u16, 0] {
            table.extend(v.to_be_bytes());
        }
        table.extend(&s);
        let mut f = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        f.extend(b"name");
        f.extend([0u8; 4]);
        f.extend(28u32.to_be_bytes());
        f.extend((table.len() as u32).to_be_bytes());
        f.extend(table);
        f
    }

    #[test]
    fn reads_family() {
        assert_eq!(family_name(&tiny()).as_deref(), Some("Test Sans"));
        assert_eq!(family_name(b"not a font"), None);
    }
}
