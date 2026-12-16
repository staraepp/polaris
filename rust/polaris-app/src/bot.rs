//! Orbie and the project bots: the real `bot-avatars` library (MIT) the
//! Electron app uses, rendered ahead of time by `tools/bake-bots` and played
//! back here, so the plush fur, the lighting and the motion are the library's
//! own. Each shape is stored once in a reference colour; other colours are a
//! lookup by luminance (`ramps.bin`). Orbie's brand-green frames are stored as
//! they are.

use iced::advanced::image::{self, Handle};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, renderer};
use iced::{Element, Event, Length, Rectangle, Size, mouse};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Orbie itself is the library's ball.
pub const ORBIE_SHAPE: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Working,
    Sleeping,
}

/// A body colour. The numbers are ramp positions in `ramps.bin` (`bake.py`, `TONES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    /// Orbie's own frames in the dark theme's brand green.
    Brand,
    Ramp(u8),
}

const TONES: usize = 46;
const BRAND_LIGHT: u8 = 37;
const TIER_DARK: u8 = 38;
const TIER_LIGHT: u8 = 42;

impl Tone {
    pub fn orbie(dark: bool) -> Tone {
        if dark { Tone::Brand } else { Tone::Ramp(BRAND_LIGHT) }
    }

    /// A project's generated colour (Tailwind 400 in dark, 600 in light).
    pub fn project(name: &str, dark: bool) -> Tone {
        Tone::Ramp(project_hue(name) + if dark { 0 } else { 18 })
    }

    /// The effort tier's colour a working bot takes; `slot` is low, medium, xhigh, max.
    pub fn tier(slot: u8, dark: bool) -> Tone {
        Tone::Ramp(slot.min(3) + if dark { TIER_DARK } else { TIER_LIGHT })
    }
}

/// The project's generated colour index (`projectIdentity.ts`: base-31 hash over the name).
pub fn project_hue(name: &str) -> u8 {
    let seed = name.trim().to_lowercase();
    let seed = if seed.is_empty() { "project".to_owned() } else { seed };
    // JS iterates code points, as `chars()` does.
    seed.chars().fold(0u32, |i, ch| (i * 31 + ch as u32) % 18) as u8
}

pub fn seed_of(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

// ------------------------------------------------------------------ assets

macro_rules! sheets {
    ($($name:literal),*) => { [$(include_bytes!(concat!("../assets/bots/", $name, ".bots")).as_slice()),*] };
}

/// Library order (`BOT_AVATAR_TYPES`), then Orbie.
const SHEETS: [&[u8]; 19] = sheets!(
    "clover", "flower", "triangle", "square", "blob", "ghost", "circle", "drop", "star", "droid", "mech", "alien", "hexagon", "cat", "cloud",
    "pill", "pebble", "puddle", "orbie"
);
const ORBIE_SHEET: usize = 18;
const RAMPS: &[u8] = include_bytes!("../assets/bots/ramps.bin");

/// Clip order inside a sheet.
const IDLE: usize = 0;
const WORKING: usize = 1;
const SLEEPING: usize = 2;
const STILL: usize = 3;
const ASLEEP: usize = 4;
const SMALL_STILL: usize = 5;
const SMALL_ASLEEP: usize = 6;

struct Clip {
    fps: f32,
    frames: Vec<&'static [u8]>,
}

fn parse(data: &'static [u8]) -> Option<Vec<Clip>> {
    let mut at = 0usize;
    let mut take = |n: usize| {
        let s = data.get(at..at + n)?;
        at += n;
        Some(s)
    };
    if take(4)? != b"PBOT" {
        return None;
    }
    let u32_of = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let count = u32_of(take(4)?);
    let mut clips = vec![];
    for _ in 0..count {
        let name = take(1)?[0] as usize;
        take(name)?;
        let fps = take(2)?;
        let fps = u16::from_le_bytes([fps[0], fps[1]]) as f32;
        let n = u32_of(take(4)?);
        let mut frames = vec![];
        for _ in 0..n {
            let len = u32_of(take(4)?);
            frames.push(take(len)?);
        }
        clips.push(Clip { fps, frames });
    }
    Some(clips)
}

fn sheets() -> &'static Vec<Vec<Clip>> {
    static S: OnceLock<Vec<Vec<Clip>>> = OnceLock::new();
    S.get_or_init(|| SHEETS.iter().map(|d| parse(d).unwrap_or_default()).collect())
}

/// Recolours reference-colour pixels by their luminance.
pub(crate) fn recolour(rgba: &mut [u8], tone: u8, small: bool) {
    let at = (usize::from(small) * TONES + usize::from(tone).min(TONES - 1)) * 768;
    let Some(table) = RAMPS.get(at..at + 768) else { return };
    for p in rgba.chunks_exact_mut(4) {
        if p[3] == 0 {
            continue;
        }
        let l = (p[0] as usize * 54 + p[1] as usize * 183 + p[2] as usize * 19) >> 8;
        p[..3].copy_from_slice(&table[l * 3..l * 3 + 3]);
    }
}

type Key = (usize, usize, usize, Tone, u32);

/// The window's scale factor, as `f32` bits: frames are resampled to the exact device pixels they
/// cover, so a 192 px frame shown at 24 px stays sharp instead of being thinned by the GPU's filter.
static SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

pub fn set_scale(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
}

pub(crate) fn scale() -> f32 {
    f32::from_bits(SCALE.load(std::sync::atomic::Ordering::Relaxed))
}
/// Decoded frames kept at most (about 150 KB each).
const CACHE: usize = 500;

/// A frame at `px` device pixels square (0: as stored).
fn frame(sheet: usize, clip: usize, index: usize, tone: Tone, px: u32) -> Option<Handle> {
    static C: OnceLock<Mutex<HashMap<Key, Handle>>> = OnceLock::new();
    let cache = C.get_or_init(Default::default);
    let key = (sheet, clip, index, tone, px);
    if let Some(h) = cache.lock().ok()?.get(&key) {
        return Some(h.clone());
    }
    let bytes = sheets().get(sheet)?.get(clip)?.frames.get(index)?;
    let img = ::image::load_from_memory_with_format(bytes, ::image::ImageFormat::WebP).ok()?;
    let mut rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    if let Tone::Ramp(t) = tone {
        recolour(&mut rgba, t, clip >= SMALL_STILL);
    }
    // Shrink on the CPU with a proper filter: the GPU's bilinear sampling at 1/8 size skips most
    // of the picture and leaves it soft and grainy. Premultiplied, so edges do not darken.
    let (rgba, w, h) = if px > 0 && px < w {
        (shrink(rgba, px), px, px)
    } else {
        (rgba, w, h)
    };
    let handle = Handle::from_rgba(w, h, rgba.into_raw());
    let mut c = cache.lock().ok()?;
    if c.len() >= CACHE {
        c.clear();
    }
    c.insert(key, handle.clone());
    Some(handle)
}

/// Resamples a square frame to `px` square (Catmull-Rom: sharp, no ringing round the eyes), in premultiplied alpha.
pub(crate) fn shrink(mut rgba: ::image::RgbaImage, px: u32) -> ::image::RgbaImage {
    for p in rgba.pixels_mut() {
        let a = p[3] as u32;
        for c in 0..3 {
            p[c] = ((p[c] as u32 * a + 127) / 255) as u8;
        }
    }
    let mut out = ::image::imageops::resize(&rgba, px, px, ::image::imageops::FilterType::CatmullRom);
    for p in out.pixels_mut() {
        let a = p[3] as u32;
        if a > 0 {
            for c in 0..3 {
                p[c] = ((p[c] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    out
}

// ------------------------------------------------------------------ widget

/// Below this many logical pixels a bot is drawn smooth (`ORBIE_SMALL_BELOW_PX`):
/// fur at that size is only noise.
const SMALL_BELOW: f32 = 22.0;
/// The library's canvas is this much larger than the bot, and sits this much
/// higher, to leave room for hops (`BOT_AVATAR_OVERSCAN`, `BOT_AVATAR_RISE`).
const OVERSCAN: f32 = 1.5;
const RISE: f32 = 0.1;

pub struct Bot {
    pub shape: usize,
    pub mood: Mood,
    pub tone: Tone,
    /// Animate this one (header, dashboard, working rows). Others hold still.
    pub live: bool,
    /// Desynchronises bots that are on screen together.
    pub seed: u32,
    pub size: f32,
}

impl Bot {
    /// Sheet and tone to draw: Orbie's brand frames are their own sheet.
    fn source(&self) -> (usize, Tone) {
        match self.tone {
            Tone::Brand => (ORBIE_SHEET, Tone::Brand),
            tone => (self.shape % ORBIE_SHEET, tone),
        }
    }

    /// Clip and frame at `t` seconds.
    fn pick(&self, t: f32) -> (usize, usize) {
        let small = self.size < SMALL_BELOW;
        let asleep = self.mood == Mood::Sleeping;
        if !self.live || small {
            let clip = match (small, asleep) {
                (true, false) => SMALL_STILL,
                (true, true) => SMALL_ASLEEP,
                (false, false) => STILL,
                (false, true) => ASLEEP,
            };
            return (clip, 0);
        }
        let clip = match self.mood {
            Mood::Idle => IDLE,
            Mood::Working => WORKING,
            Mood::Sleeping => SLEEPING,
        };
        let Some(c) = sheets().get(self.source().0).and_then(|s| s.get(clip)) else { return (clip, 0) };
        let n = c.frames.len().max(1);
        let offset = (self.seed % n as u32) as usize;
        (clip, ((t * c.fps) as usize + offset) % n)
    }

    fn fps(&self) -> Option<f32> {
        let (clip, _) = self.pick(0.0);
        (self.live && clip <= SLEEPING).then(|| sheets().get(self.source().0).and_then(|s| s.get(clip)).map_or(12.0, |c| c.fps))
    }
}

struct State {
    start: Instant,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Bot {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State { start: Instant::now() })
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, self.size, self.size)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(iced::window::Event::Rescaled(s)) = event {
            set_scale(*s);
        }
        if !matches!(event, Event::Window(iced::window::Event::RedrawRequested(_))) || !layout.bounds().intersects(viewport) {
            return;
        }
        if let Some(fps) = self.fps() {
            // Wake at the next frame boundary, not at the display's rate.
            let elapsed = tree.state.downcast_ref::<State>().start.elapsed().as_secs_f32();
            let wait = ((elapsed * fps).floor() + 1.0) / fps - elapsed;
            shell.request_redraw_at(Instant::now() + Duration::from_secs_f32(wait.max(0.001)));
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        if !b.intersects(viewport) {
            return;
        }
        let (clip, index) = self.pick(tree.state.downcast_ref::<State>().start.elapsed().as_secs_f32());
        let (sheet, tone) = self.source();
        // On whole device pixels, at the frame's own size: one texel per pixel, nothing to blur.
        let k = scale();
        let side = b.width * OVERSCAN;
        let px = (side * k).round().max(1.0);
        let x = ((b.x - (side - b.width) / 2.0) * k).round() / k;
        let y = ((b.y - (side - b.width) / 2.0 - b.width * RISE) * k).round() / k;
        let Some(handle) = frame(sheet, clip, index, tone, px as u32) else { return };
        let target = Rectangle { x, y, width: px / k, height: px / k };
        let mut img = image::Image::new(handle);
        img.filter_method = image::FilterMethod::Nearest;
        img.snap = true;
        image::Renderer::draw_image(renderer, img, target, *viewport);
    }
}

impl<'a, Message: 'a> From<Bot> for Element<'a, Message> {
    fn from(b: Bot) -> Self {
        Element::new(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sheet_holds_all_clips_and_decodes() {
        for (i, s) in sheets().iter().enumerate() {
            assert_eq!(s.len(), 7, "sheet {i}");
            for c in s {
                assert!(!c.frames.is_empty());
            }
            assert!(s[IDLE].frames.len() > 60 && s[WORKING].frames.len() > 30);
            assert!(frame(i, STILL, 0, Tone::Ramp(1), 0).is_some() && frame(i, STILL, 0, Tone::Ramp(1), 24).is_some());
        }
        assert_eq!(RAMPS.len(), 2 * TONES * 768);
    }

    #[test]
    fn small_and_still_bots_do_not_animate() {
        let mut b = Bot { shape: 0, mood: Mood::Working, tone: Tone::Brand, live: true, seed: 7, size: 18.0 };
        assert_eq!((b.pick(3.0), b.fps()), ((SMALL_STILL, 0), None));
        b.size = 56.0;
        assert_eq!(b.pick(3.0).0, WORKING);
        assert!(b.fps().is_some());
        b.live = false;
        assert_eq!(b.pick(3.0), (STILL, 0));
    }

    #[test]
    fn project_colors_follow_the_web_hash() {
        // "a" = 97 → 97 % 18 = 7 → emerald.
        assert_eq!(project_hue("a"), 7);
        assert_eq!(Tone::project("a", false), Tone::Ramp(25));
    }
}
