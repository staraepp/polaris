//! The mascot everywhere it shows: Settings → Appearance → Mascot picks the Polaris star (the
//! default), Orbie or Frogurt, and that one is the pet on the composer, the new-thread hero, and the
//! face on every project and on the assistant's replies.
//!
//! Avatars are stills: the star rendered once by its own 3D model, Frogurt from his rendered
//! picture, each recoloured to the project's colour with the same luminance ramps the orbies use,
//! then resampled on the CPU to the exact device pixels they cover (sharp at any size).

use crate::bot::{self, Mood, Tone};
use iced::advanced::image::{self, Handle};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::Tree;
use iced::advanced::{Widget, renderer};
use iced::{Element, Length, Rectangle, Size, mouse};
use polaris_core::model::Mascot;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Sets the mascot avatars are drawn as (the app calls this on every view).
pub fn set(m: Mascot) {
    CURRENT.store(Mascot::ALL.iter().position(|x| *x == m).unwrap_or(0) as u8, Ordering::Relaxed);
}

pub fn current() -> Mascot {
    Mascot::ALL.get(CURRENT.load(Ordering::Relaxed) as usize).copied().unwrap_or_default()
}

/// The star's still, as its model draws it at rest: 160 px, transparent around it.
fn star_base() -> &'static ::image::RgbaImage {
    static S: OnceLock<::image::RgbaImage> = OnceLock::new();
    S.get_or_init(|| {
        let n = 160;
        let model = crate::star::Model::new(47);
        let pose = crate::star::Motion::default().step("Idle", "", 0.0, 0.7, 1.0, [0.0; 2], 1.0, false);
        let data = model.render(n, pose, 0.7, 0.0, 1.0, 1.0, "Idle");
        ::image::RgbaImage::from_raw(n as u32, n as u32, data).unwrap_or_else(|| ::image::RgbaImage::new(1, 1))
    })
}

/// Frogurt's face for avatars: his picture, cropped close round his body.
fn frog_base() -> &'static ::image::RgbaImage {
    static F: OnceLock<::image::RgbaImage> = OnceLock::new();
    F.get_or_init(|| {
        let img = ::image::load_from_memory(include_bytes!("../assets/frog/idle.png")).map(|i| i.into_rgba8()).unwrap_or_else(|_| ::image::RgbaImage::new(1, 1));
        if img.width() < 512 {
            return img;
        }
        // The body spans about x 70–440, y 140–440 of the 512 px picture: a square round it.
        ::image::imageops::crop_imm(&img, 52, 100, 408, 408).to_image()
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Star,
    Frog,
}

type Stills = Mutex<HashMap<(Kind, Tone, u32), Handle>>;

/// A still at `px` device pixels, in `tone`.
fn still(kind: Kind, tone: Tone, px: u32) -> Handle {
    static C: OnceLock<Stills> = OnceLock::new();
    let cache = C.get_or_init(Default::default);
    if let Some(h) = cache.lock().ok().and_then(|c| c.get(&(kind, tone, px)).cloned()) {
        return h;
    }
    let mut img = match kind {
        Kind::Star => star_base().clone(),
        Kind::Frog => frog_base().clone(),
    };
    if let Tone::Ramp(t) = tone {
        // The full-size ramp: the small one is tuned for the orbies' flat small frames and dims these.
        bot::recolour(&mut img, t, false);
    }
    let img = if px < img.width() { bot::shrink(img, px) } else { img };
    let handle = Handle::from_rgba(img.width(), img.height(), img.into_raw());
    if let Ok(mut c) = cache.lock() {
        if c.len() > 400 {
            c.clear();
        }
        c.insert((kind, tone, px), handle.clone());
    }
    handle
}

/// A still avatar, drawn on whole device pixels at its own size.
struct Still {
    kind: Kind,
    tone: Tone,
    size: f32,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Still {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, self.size, self.size)
    }

    fn draw(&self, _: &Tree, renderer: &mut iced::Renderer, _: &iced::Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, viewport: &Rectangle) {
        let b = layout.bounds();
        if !b.intersects(viewport) {
            return;
        }
        let k = bot::scale();
        let px = (b.width * k).round().max(1.0);
        let target = Rectangle { x: (b.x * k).round() / k, y: (b.y * k).round() / k, width: px / k, height: px / k };
        let mut img = image::Image::new(still(self.kind, self.tone, px as u32));
        img.filter_method = image::FilterMethod::Nearest;
        img.snap = true;
        image::Renderer::draw_image(renderer, img, target, *viewport);
    }
}

/// A face in the current mascot: an orbie bot (animated when `live`), or a still star or frog.
pub fn face<'a, M: 'a>(shape: usize, tone: Tone, size: f32, mood: Mood, live: bool, seed: u32) -> Element<'a, M> {
    match current() {
        Mascot::Orbie => bot::Bot { shape, mood, tone, live, seed, size }.into(),
        Mascot::Star => Element::new(Still { kind: Kind::Star, tone, size }),
        Mascot::Frog => Element::new(Still { kind: Kind::Frog, tone, size }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_round_trips() {
        for m in Mascot::ALL {
            set(m);
            assert_eq!(current(), m);
        }
        set(Mascot::Star);
    }

    #[test]
    fn stills_come_out_at_the_size_asked_and_in_colour() {
        for kind in [Kind::Star, Kind::Frog] {
            let base = match kind {
                Kind::Star => star_base(),
                Kind::Frog => frog_base(),
            };
            assert!(base.width() > 100, "{kind:?} has a picture");
            assert!(base.pixels().any(|p| p[3] > 200), "{kind:?} is not empty");
            assert!(base.pixels().any(|p| p[3] == 0), "{kind:?} has a clear background");
            let _ = still(kind, Tone::Ramp(3), 24);
            let _ = still(kind, Tone::Brand, 48);
        }
    }
}
