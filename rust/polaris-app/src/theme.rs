//! Design tokens copied from `apps/web/src/index.css` (light and dark).
//! oklch values are converted at startup so they match the web exactly.

use iced::Color;

#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub dark: bool,
    /// Text size multiplier from Settings → Appearance.
    pub scale: f32,
    pub background: Color,
    pub foreground: Color,
    pub card: Color,
    pub muted: Color,
    pub muted_foreground: Color,
    pub accent: Color,
    pub border: Color,
    pub input: Color,
    pub primary: Color,
    pub primary_text: Color,
    pub primary_hover: Color,
    pub primary_subtle: Color,
    pub primary_foreground: Color,
    pub sidebar: Color,
    pub sidebar_control: Color,
    pub row_hover: Color,
    #[allow(dead_code)]
    pub row_active: Color,
    pub error: Color,
    pub error_surface: Color,
    pub success: Color,
    pub warning: Color,
}

use polaris_core::themes::Colors;

fn palette_colors(p: &crate::palettes::Palette) -> Colors {
    [
        ("canvas", p.canvas),
        ("surface", p.surface),
        ("surfaceRaised", p.surface_raised),
        ("text", p.text),
        ("mutedForeground", p.muted_foreground),
        ("border", p.border),
        ("input", p.input),
        ("accent", p.accent),
        ("messageAction", p.message_action),
        ("messageActionHover", p.message_action_hover),
        ("messageActionForeground", p.message_action_foreground),
        ("sidebar", p.sidebar),
        ("sidebarRowHover", p.sidebar_row_hover),
        ("sidebarRowActive", p.sidebar_row_active),
        ("error", p.error),
        ("errorSurface", p.error_surface),
        ("warning", p.warning),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn hex(h: u32) -> Color {
    Color::from_rgb8((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

pub fn mix_pub(under: Color, over: Color, amount: f32) -> Color {
    mix(under, over, amount)
}

/// Source-over blend of `over` (with its own alpha) on `under`.
fn mix(under: Color, over: Color, amount: f32) -> Color {
    let f = |a: f32, b: f32| a * (1.0 - amount) + b * amount;
    Color::from_rgb(f(under.r, over.r), f(under.g, over.g), f(under.b, over.b))
}

/// A border color as the browser shows it: `border` composited over the
/// surface's `bg`. Iced's quad shader *replaces* the background with the
/// border color instead of blending, so a translucent border (the web's
/// `white/6%`) would otherwise punch a dark, jagged ring into rounded corners.
pub fn edge(bg: Color, border: Color) -> Color {
    if border.a >= 0.999 {
        return border;
    }
    let a = border.a + bg.a * (1.0 - border.a);
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let f = |b: f32, u: f32| (b * border.a + u * bg.a * (1.0 - border.a)) / a;
    Color::from_rgba(f(border.r, bg.r), f(border.g, bg.g), f(border.b, bg.b), a)
}

/// CSS `oklch(l c h)` to sRGB.
pub fn oklch(l: f32, c: f32, h_deg: f32) -> Color {
    let h = h_deg.to_radians();
    let (a, b) = (c * h.cos(), c * h.sin());
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    let enc = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
    };
    Color::from_rgb(enc(r), enc(g), enc(bl))
}

impl Tokens {
    /// These tokens for a see-through window: cards let `solid` (0 to 1) of themselves show.
    /// Dialogs and pop-ups keep the solid tokens, so they stay readable over the page.
    pub fn glass(self, solid: f32) -> Self {
        let thin = |c: Color| alpha(c, c.a * solid);
        Self { card: thin(self.card), muted: thin(self.muted), ..self }
    }

    /// Scaled text size.
    pub fn s(&self, px: f32) -> f32 {
        (px * self.scale).round()
    }

    pub fn light() -> Self {
        let white = Color::WHITE;
        let zinc25 = oklch(0.992, 0.0, 0.0);
        let primary = oklch(0.5, 0.125, 168.0);
        let background = zinc25;
        Self {
            dark: false,
            scale: 1.0,
            background,
            foreground: hex(0x27272a),
            card: white,
            muted: hex(0xfafafa),
            muted_foreground: hex(0x71717a),
            accent: hex(0xf4f4f5),
            border: hex(0xe4e4e7),
            input: hex(0xe4e4e7),
            primary,
            primary_text: primary,
            primary_hover: mix(background, primary, 0.9),
            primary_subtle: alpha(primary, 0.12),
            primary_foreground: white,
            sidebar: hex(0xfafafa),
            sidebar_control: hex(0xf4f4f5),
            row_hover: zinc25,
            row_active: white,
            error: hex(0xdc2626),
            error_surface: alpha(hex(0xdc2626), 0.1),
            success: hex(0x16a34a),
            warning: hex(0xd97706),
        }
    }

    pub fn dark() -> Self {
        let white = Color::WHITE;
        // Sampled from the Electron app (dark): page #121212, composer #171717,
        // sidebar #0c0c0c.
        let background = hex(0x121212);
        let card = hex(0x171717);
        let primary = oklch(0.52, 0.13, 168.0);
        let red = mix(hex(0xef4444), white, 0.1);
        Self {
            dark: true,
            scale: 1.0,
            background,
            foreground: hex(0xf5f5f5),
            card,
            muted: alpha(white, 0.03),
            muted_foreground: mix(hex(0x737373), white, 0.1),
            accent: alpha(white, 0.04),
            border: alpha(white, 0.06),
            input: alpha(white, 0.08),
            primary,
            primary_text: oklch(0.77, 0.16, 166.0),
            primary_hover: mix(background, primary, 0.9),
            primary_subtle: alpha(primary, 0.18),
            primary_foreground: white,
            sidebar: hex(0x0c0c0c),
            sidebar_control: alpha(white, 0.03),
            row_hover: alpha(white, 0.04),
            row_active: alpha(white, 0.04),
            error: red,
            error_surface: alpha(red, 0.16),
            success: hex(0x4ade80),
            warning: hex(0xfbbf24),
        }
    }

    /// The look for a theme id: Polaris's own tokens, or a built-in palette.
    pub fn themed(id: &str, dark: bool) -> Self {
        let base = if dark { Tokens::dark() } else { Tokens::light() };
        match crate::palettes::THEMES.iter().find(|p| p.0 == id) {
            Some((_, _, light, night)) => base.with_colors(&palette_colors(if dark { night } else { light })),
            None => base,
        }
    }

    /// A user's theme over the Polaris look; roles it leaves out keep ours.
    pub fn custom(theme: &polaris_core::themes::CustomTheme, dark: bool) -> Self {
        let dark = theme.only_dark.unwrap_or(dark);
        let base = if dark { Tokens::dark() } else { Tokens::light() };
        let mut colors = base.colors();
        colors.extend(if dark { &theme.dark } else { &theme.light }.clone());
        base.with_colors(&colors)
    }

    /// These tokens as theme colors by role (translucent ones flattened).
    pub fn colors(&self) -> Colors {
        let flat = |c: Color| {
            let c = mix(self.background, c, c.a);
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            b(c.r) << 16 | b(c.g) << 8 | b(c.b)
        };
        [
            ("canvas", self.background),
            ("surface", self.card),
            ("surfaceRaised", self.card),
            ("text", self.foreground),
            ("mutedForeground", self.muted_foreground),
            ("border", self.border),
            ("input", self.input),
            ("accent", self.primary_text),
            ("messageAction", self.primary),
            ("messageActionHover", self.primary_hover),
            ("messageActionForeground", self.primary_foreground),
            ("sidebar", self.sidebar),
            ("sidebarRowHover", self.row_hover),
            ("sidebarRowActive", self.row_active),
            ("error", self.error),
            ("errorSurface", self.error_surface),
            ("warning", self.warning),
        ]
        .into_iter()
        .map(|(k, c)| (k.to_owned(), flat(c)))
        .collect()
    }

    fn with_colors(self, c: &Colors) -> Self {
        let get = |role: &str, or: Color| c.get(role).copied().map(hex).unwrap_or(or);
        let dark = self.dark;
        let text = get("text", self.foreground);
        let raised = get("surfaceRaised", self.card);
        let accent = get("accent", self.primary_text);
        let action = get("messageAction", self.primary);
        Self {
            background: get("canvas", self.background),
            foreground: text,
            card: if dark { raised } else { get("surface", self.card) },
            muted: raised,
            muted_foreground: get("mutedForeground", self.muted_foreground),
            accent: alpha(text, if dark { 0.06 } else { 0.05 }),
            border: alpha(get("border", self.border), 0.7),
            input: get("input", self.input),
            primary: action,
            primary_text: accent,
            primary_hover: get("messageActionHover", action),
            primary_subtle: alpha(accent, 0.18),
            primary_foreground: get("messageActionForeground", self.primary_foreground),
            sidebar: get("sidebar", self.sidebar),
            sidebar_control: alpha(text, 0.04),
            row_hover: get("sidebarRowHover", self.row_hover),
            row_active: get("sidebarRowActive", self.row_active),
            error: get("error", self.error),
            error_surface: get("errorSurface", self.error_surface),
            warning: get("warning", self.warning),
            ..self
        }
    }

    pub fn iced_theme(&self) -> iced::Theme {
        iced::Theme::custom(
            if self.dark { "Polaris Dark" } else { "Polaris Light" }.to_string(),
            iced::theme::Palette {
                background: self.background,
                text: self.foreground,
                primary: self.primary,
                success: self.success,
                warning: self.warning,
                danger: self.error,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_thins_cards_only() {
        let t = Tokens::light();
        let g = t.glass(0.5);
        assert_eq!((g.card.a, g.muted.a), (0.5, 0.5));
        assert_eq!((g.foreground, g.background, g.sidebar), (t.foreground, t.background, t.sidebar));
        // Already translucent colors get thinner, never more solid.
        assert!(Tokens::dark().glass(0.5).muted.a < Tokens::dark().muted.a);
    }

    #[test]
    fn oklch_matches_css() {
        // oklch(0.5 0.125 168) is a dark teal-green; sanity-check the channels.
        let c = oklch(0.5, 0.125, 168.0);
        assert!(c.g > c.r && c.g > c.b, "{c:?}");
        assert!(c.g < 0.6 && c.r < 0.1);
        // White stays white.
        let w = oklch(1.0, 0.0, 0.0);
        assert!((w.r - 1.0).abs() < 0.01 && (w.g - 1.0).abs() < 0.01);
    }
}

/// A colour per agent of a thread, so their tabs and messages are easy to tell apart.
/// The first is the theme's primary; the rest turn its hue by the golden angle, keeping
/// its lightness and saturation, so every theme gets its own matching set.
pub fn lane(t: Tokens, i: usize) -> Color {
    if i == 0 {
        return t.primary_text;
    }
    let (h, s, l) = to_hsl(t.primary_text);
    crate::fx::hsl(h + i as f32 * 137.5, s.max(0.45), l.clamp(0.45, 0.7))
}

fn to_hsl(c: Color) -> (f32, f32, f32) {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if max == c.r {
        60.0 * ((c.g - c.b) / d).rem_euclid(6.0)
    } else if max == c.g {
        60.0 * ((c.b - c.r) / d + 2.0)
    } else {
        60.0 * ((c.r - c.g) / d + 4.0)
    };
    (h, s, l)
}

#[cfg(test)]
mod lane_tests {
    use super::*;

    #[test]
    fn hsl_round_trips() {
        for c in [Color::from_rgb(0.2, 0.7, 0.4), Color::from_rgb(0.9, 0.3, 0.1), Color::from_rgb(0.3, 0.3, 0.8)] {
            let (h, s, l) = to_hsl(c);
            let back = crate::fx::hsl(h, s, l);
            assert!((back.r - c.r).abs() < 0.01 && (back.g - c.g).abs() < 0.01 && (back.b - c.b).abs() < 0.01, "{c:?} → {back:?}");
        }
    }
}
