//! Composer effects: effort tiers, the beam palettes and which layer wins.
//! Ported from `apps/web/src/polaris/fx/` (`effortTier.ts`, `beamLooks.ts`,
//! `composerFx.css`, `composerFxState.ts`).

use iced::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    None,
    Low,
    Medium,
    High,
    XHigh,
    Max,
    /// A level that did not resolve: the grey fallback.
    Neutral,
}

/// Tier for a picker level. Explicit names win; "ultra…" is max.
pub fn tier_for(level: Option<&str>) -> Tier {
    let Some(l) = level else { return Tier::Neutral };
    let l = l.trim().to_lowercase();
    if l.is_empty() {
        return Tier::Neutral;
    }
    if l.starts_with("ultra") {
        return Tier::Max;
    }
    match l.as_str() {
        "off" | "none" => Tier::None,
        "minimal" | "low" => Tier::Low,
        "medium" => Tier::Medium,
        "high" => Tier::High,
        "xhigh" | "extra high" | "extrahigh" => Tier::XHigh,
        "max" => Tier::Max,
        _ => Tier::Neutral,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub palette: Vec<Color>,
    /// Seconds per revolution (or breath).
    pub duration: f32,
    pub strength: f32,
    /// Low tier: the whole border breathes instead of a head circling.
    pub pulse: bool,
    /// High tier: the library's rainbow, hue drifting with time.
    pub rainbow: bool,
    pub brightness: f32,
    /// Whole border fades in and out together (the low-usage warning).
    pub flash: bool,
}

fn hexes(list: &[u32]) -> Vec<Color> {
    list.iter().map(|h| Color::from_rgb8((h >> 16) as u8, (h >> 8) as u8, *h as u8)).collect()
}

/// Final colors from `composerFx.css` (light and dark).
pub fn look(tier: Tier, dark: bool) -> Option<Look> {
    let (palette, duration, strength, pulse, rainbow, brightness) = match (tier, dark) {
        (Tier::None, _) => return None,
        (Tier::Low, false) => (hexes(&[0x1d4ed8, 0x2563eb, 0x1e40af, 0x3b82f6]), 2.3, 0.75, true, false, 1.0),
        (Tier::Low, true) => (hexes(&[0x3b82f6, 0x2563eb, 0x60a5fa, 0x1d6bff]), 2.3, 0.75, true, false, 1.0),
        (Tier::Medium, false) => (hexes(&[0xd99a00, 0xc28a00, 0xe6a700, 0xb07d00]), 1.96, 0.9, false, false, 1.0),
        (Tier::Medium, true) => (hexes(&[0xf5c542, 0xffe9a8, 0xf2b824, 0xfff3d1]), 1.96, 0.9, false, false, 1.0),
        (Tier::High, _) => (vec![], 1.5, 1.0, false, true, 1.0),
        (Tier::XHigh, false) => (hexes(&[0x0d9488, 0x0891b2, 0x0f766e, 0x06b6d4]), 1.3, 1.0, false, false, 1.0),
        (Tier::XHigh, true) => (hexes(&[0x2dd4bf, 0x22d3ee, 0x5eead4, 0x67e8f9]), 1.3, 1.0, false, false, 1.0),
        (Tier::Max, false) => (hexes(&[0x4a90c8, 0x8fc4ea, 0x2f6fa3, 0xb8dcf5]), 1.1, 1.0, false, false, 1.5),
        (Tier::Max, true) => (hexes(&[0xf0f9ff, 0xbae6fd, 0xe0f2fe, 0x7dd3fc]), 1.1, 1.0, false, false, 1.5),
        (Tier::Neutral, _) => (hexes(&[if dark { 0x9ca3af } else { 0x6b7280 }]), 2.0, 1.0, false, false, 1.0),
    };
    Some(Look { palette, duration, strength, pulse, rainbow, brightness, flash: false })
}

/// The subtle idle beam (`--polaris-beam-idle`).
pub fn idle_look(dark: bool) -> Look {
    Look {
        palette: if dark { hexes(&[0x2fbf95, 0x5ad8b0, 0x1fa37e]) } else { hexes(&[0x0f8a6c, 0x14a37f, 0x0b6e57]) },
        duration: GLOW_SECS,
        strength: 0.5,
        pulse: false,
        rainbow: false,
        brightness: 1.0,
        flash: false,
    }
}

/// What the composer border is saying, most important first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glow {
    /// You are typing: rainbow.
    Typing,
    /// The agent is working hard: gold.
    Gold,
    /// The agent is working lightly: silver.
    Silver,
    /// Nothing is running and little usage is left: a slow red flash.
    LowQuota,
}

/// Typing beats working (the draft is what you are looking at); working beats the quota warning.
pub fn pick_glow(typing: bool, running: bool, heavy: bool, quota_low: bool) -> Option<Glow> {
    if typing {
        Some(Glow::Typing)
    } else if running {
        Some(if heavy { Glow::Gold } else { Glow::Silver })
    } else if quota_low {
        Some(Glow::LowQuota)
    } else {
        None
    }
}

/// Typing, working and the low-usage warning all move at this one slow speed (seconds per lap).
pub const GLOW_SECS: f32 = 6.0;

pub fn glow_look(g: Glow, dark: bool) -> Look {
    let base = Look { palette: vec![], duration: GLOW_SECS, strength: 1.0, pulse: false, rainbow: false, brightness: 1.0, flash: false };
    match g {
        Glow::Typing => Look { rainbow: true, brightness: 1.3, ..base },
        Glow::Gold => Look {
            palette: hexes(if dark { &[0xf5c542, 0xffe08a, 0xe0a800, 0xfff0b3] } else { &[0xd99a00, 0xc28a00, 0xe6a700, 0xb07d00] }),
            brightness: 1.5,
            ..base
        },
        Glow::Silver => Look {
            palette: hexes(if dark { &[0xe5e7eb, 0xc0c4cc, 0xf3f4f6, 0x9ca3af] } else { &[0x9ca3af, 0x6b7280, 0xb4bac4, 0x4b5563] }),
            brightness: 1.4,
            ..base
        },
        Glow::LowQuota => Look {
            palette: hexes(if dark { &[0xef4444, 0xff6b6b, 0xdc2626] } else { &[0xdc2626, 0xb91c1c, 0xef4444] }),
            brightness: 1.5,
            flash: true,
            ..base
        },
    }
}

/// Reasoning tiers that count as "working very much".
pub fn heavy_tier(tier: Tier) -> bool {
    matches!(tier, Tier::High | Tier::XHigh | Tier::Max)
}

pub fn hsl(h: f32, s: f32, l: f32) -> Color {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    Color::from_rgb(r + m, g + m, b + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glow_priority() {
        assert_eq!(pick_glow(true, true, true, true), Some(Glow::Typing));
        assert_eq!(pick_glow(false, true, true, true), Some(Glow::Gold));
        assert_eq!(pick_glow(false, true, false, true), Some(Glow::Silver));
        assert_eq!(pick_glow(false, false, false, true), Some(Glow::LowQuota));
        assert_eq!(pick_glow(false, false, false, false), None);
        assert!(glow_look(Glow::LowQuota, true).flash && glow_look(Glow::Typing, false).rainbow);
        assert!(heavy_tier(Tier::Max) && !heavy_tier(Tier::Medium));
    }

    #[test]
    fn tiers() {
        assert_eq!(tier_for(Some("High")), Tier::High);
        assert_eq!(tier_for(Some("ultrathink")), Tier::Max);
        assert_eq!(tier_for(None), Tier::Neutral);
        assert_eq!(tier_for(Some("off")), Tier::None);
        assert!(look(Tier::None, true).is_none());
    }
}
