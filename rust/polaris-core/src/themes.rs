//! Custom themes: colors by role, read and written in the Electron app's theme
//! file format (version 1), so a file works in both.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

/// 0xRRGGBB by role name (`canvas`, `text`, `messageAction`, ...).
pub type Colors = BTreeMap<String, u32>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomTheme {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub light: Colors,
    #[serde(default)]
    pub dark: Colors,
    /// The theme has one appearance only (`true` = dark).
    #[serde(default)]
    pub only_dark: Option<bool>,
}

fn byte(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u32
}

fn rgb(r: f32, g: f32, b: f32) -> u32 {
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// CSS `oklch(l c h)` to sRGB.
fn oklch(l: f32, c: f32, h: f32) -> u32 {
    let h = h.to_radians();
    let (a, b) = (c * h.cos(), c * h.sin());
    let l3 = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m3 = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s3 = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let enc = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
    };
    rgb(
        enc(4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3),
        enc(-1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3),
        enc(-0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3),
    )
}

/// `#rgb`, `#rrggbb[aa]`, `rgb()`/`rgba()` and `oklch()`. Transparency is dropped.
pub fn parse_color(s: &str) -> Option<u32> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        if !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        return match h.len() {
            3 | 4 => {
                let d: String = h.chars().take(3).flat_map(|c| [c, c]).collect();
                u32::from_str_radix(&d, 16).ok()
            }
            6 | 8 => u32::from_str_radix(&h[..6], 16).ok(),
            _ => None,
        };
    }
    let (name, rest) = s.split_once('(')?;
    let parts: Vec<&str> = rest.strip_suffix(')')?.split(['/', ',', ' ']).filter(|p| !p.is_empty()).collect();
    let n = |i: usize, percent: f32| -> Option<f32> {
        let p = parts.get(i)?;
        match p.strip_suffix('%') {
            Some(v) => v.parse::<f32>().ok().map(|v| v / 100.0 * percent),
            None => p.trim_end_matches("deg").parse().ok(),
        }
    };
    match name {
        "rgb" | "rgba" => Some(rgb(n(0, 255.0)? / 255.0, n(1, 255.0)? / 255.0, n(2, 255.0)? / 255.0)),
        "oklch" => Some(oklch(n(0, 1.0)?, n(1, 0.4)?, if parts.get(2) == Some(&"none") { 0.0 } else { n(2, 360.0)? })),
        _ => None,
    }
}

pub fn id_from(name: &str) -> String {
    let mut id = String::new();
    for c in name.trim().to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.ends_with('-') && !id.is_empty() {
            id.push('-');
        }
    }
    let id: String = id.trim_end_matches('-').chars().take(48).collect();
    if id.is_empty() { "theme".into() } else { id }
}

fn colors(v: &Value) -> Colors {
    // Unknown roles and unreadable values are skipped, as the web app does.
    v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), parse_color(v.as_str()?)?))).collect()
}

pub fn parse_file(json: &str) -> Result<CustomTheme> {
    let v: Value = serde_json::from_str(json).context("Theme files must contain a JSON object.")?;
    if v["version"].as_u64() != Some(1) {
        bail!("This theme file uses an unsupported version. Expected 1.");
    }
    let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty() && n.chars().count() <= 48).context("Theme files need a name (48 characters or fewer).")?;
    let dark = match v["appearance"].as_str() {
        Some("dark") => true,
        Some("light") => false,
        _ => bail!("Theme files need an appearance of \"light\" or \"dark\"."),
    };
    if !v["colors"].is_object() {
        bail!("Theme files need a colors object.");
    }
    let base = colors(&v["colors"]);
    let other = &v["variants"][if dark { "light" } else { "dark" }];
    let (only_dark, other) = if other.is_object() { (None, colors(other)) } else { (Some(dark), Colors::new()) };
    let id = id_from(v["id"].as_str().unwrap_or(name));
    let (light, dark_colors) = if dark { (other, base) } else { (base, other) };
    Ok(CustomTheme { id, label: name.to_owned(), light, dark: dark_colors, only_dark })
}

/// Keep the current palette while a generator is replacing or rewriting its file.
pub fn refresh_file(current: &mut Option<CustomTheme>, path: &Path) {
    const MAX_BYTES: u64 = 64 * 1024;
    let Ok(metadata) = path.metadata() else { return };
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return;
    }
    let Ok(file) = std::fs::File::open(path) else { return };
    let mut json = String::new();
    if file.take(MAX_BYTES + 1).read_to_string(&mut json).is_err() || json.len() as u64 > MAX_BYTES {
        return;
    }
    let Ok(theme) = parse_file(&json) else { return };
    let valid = match theme.only_dark {
        Some(true) => !theme.dark.is_empty(),
        Some(false) => !theme.light.is_empty(),
        None => !theme.light.is_empty() && !theme.dark.is_empty(),
    };
    if valid && current.as_ref() != Some(&theme) {
        *current = Some(theme);
    }
}

pub fn serialize_file(t: &CustomTheme) -> String {
    let map = |c: &Colors| Value::Object(c.iter().map(|(k, v)| (k.clone(), json!(format!("#{v:06x}")))).collect::<Map<_, _>>());
    let (appearance, base, variants) = match t.only_dark {
        Some(true) => ("dark", &t.dark, None),
        Some(false) => ("light", &t.light, None),
        None => ("light", &t.light, Some(json!({"dark": map(&t.dark)}))),
    };
    let mut file = json!({"version": 1, "id": t.id, "name": t.label, "appearance": appearance, "colors": map(base)});
    if let Some(v) = variants {
        file["variants"] = v;
    }
    format!("{}\n", serde_json::to_string_pretty(&file).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_in_every_form() {
        assert_eq!(parse_color("#FfF"), Some(0xffffff));
        assert_eq!(parse_color("#10203080"), Some(0x102030));
        assert_eq!(parse_color("rgb(16 32 48 / 50%)"), Some(0x102030));
        assert_eq!(parse_color("oklch(1 0 0)"), Some(0xffffff));
        assert_eq!(parse_color("oklch(0% 0 none)"), Some(0));
        assert_eq!((parse_color("red"), parse_color("#12345")), (None, None));
    }

    #[test]
    fn generated_theme_reloads_and_keeps_last_valid_colors() {
        let folder = std::env::temp_dir().join(crate::model::new_id("polaris-theme-test"));
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("theme.json");
        let mut current = None;
        refresh_file(&mut current, &file);
        assert!(current.is_none());

        let theme = |color: &str| format!(r##"{{"version":1,"name":"Generated","appearance":"light","colors":{{"canvas":"{color}"}},"variants":{{"dark":{{"canvas":"#000"}}}}}}"##);
        std::fs::write(&file, theme("#fff")).unwrap();
        refresh_file(&mut current, &file);
        let first = current.clone().unwrap();
        assert_eq!(first.light["canvas"], 0xffffff);
        assert_eq!(first.dark["canvas"], 0x000000);

        for invalid in ["{", &theme("invalid"), &" ".repeat(65_537)] {
            std::fs::write(&file, invalid).unwrap();
            refresh_file(&mut current, &file);
            assert_eq!(current.as_ref(), Some(&first));
        }
        std::fs::remove_file(&file).unwrap();
        refresh_file(&mut current, &file);
        assert_eq!(current.as_ref(), Some(&first));

        let replacement = folder.join("replacement.json");
        std::fs::write(&replacement, theme("#eee")).unwrap();
        std::fs::rename(replacement, &file).unwrap();
        refresh_file(&mut current, &file);
        assert_eq!(current.unwrap().light["canvas"], 0xeeeeee);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn theme_files_round_trip() {
        let t = parse_file(r##"{"version":1,"name":"My Theme!","appearance":"light","colors":{"canvas":"#fff","bogus":"x"},"variants":{"dark":{"canvas":"#000"}}}"##).unwrap();
        assert_eq!((t.id.as_str(), t.light["canvas"], t.dark["canvas"], t.only_dark), ("my-theme", 0xffffff, 0, None));
        assert!(!t.light.contains_key("bogus"));
        assert_eq!(parse_file(&serialize_file(&t)).unwrap(), t);
        let one = parse_file(r##"{"version":1,"name":"N","appearance":"dark","colors":{"text":"#eee"}}"##).unwrap();
        assert_eq!(one.only_dark, Some(true));
        assert_eq!(parse_file(&serialize_file(&one)).unwrap(), one);
        assert!(parse_file(r#"{"version":2}"#).is_err());
    }
}
