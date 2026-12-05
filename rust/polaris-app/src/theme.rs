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
        let Some((_, _, light, night)) = crate::palettes::THEMES.iter().find(|p| p.0 == id) else { return base };
        let p = if dark { night } else { light };
        Self {
            background: hex(p.canvas),
            foreground: hex(p.text),
            card: hex(if dark { p.surface_raised } else { p.surface }),
            muted: hex(p.surface_raised),
            muted_foreground: hex(p.muted_foreground),
            accent: alpha(hex(p.text), if dark { 0.06 } else { 0.05 }),
            border: alpha(hex(p.border), 0.7),
            input: hex(p.input),
            primary: hex(p.message_action),
            primary_text: hex(p.accent),
            primary_hover: hex(p.message_action_hover),
            primary_subtle: alpha(hex(p.accent), 0.18),
            primary_foreground: hex(p.message_action_foreground),
            sidebar: hex(p.sidebar),
            sidebar_control: alpha(hex(p.text), 0.04),
            row_hover: hex(p.sidebar_row_hover),
            row_active: hex(p.sidebar_row_active),
            error: hex(p.error),
            error_surface: hex(p.error_surface),
            warning: hex(p.warning),
            ..base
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
