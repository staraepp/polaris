//! A picture that fills its box like `ContentFit::Cover` and has its top-left corner rounded in the
//! pixels themselves. iced keeps rounded corners for quads but not for images, so the sidebar's
//! artwork used to fill the window's rounded corner square. Rendered on the CPU at the exact device
//! pixels it covers (cached per size), with an anti-aliased corner, and drawn on whole pixels.

use iced::advanced::image::{self, Handle};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::Tree;
use iced::advanced::{Widget, renderer};
use iced::{Element, Length, Rectangle, Size, mouse};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// The window's corner radius. Everything that touches a window corner follows it: an edge 1 px
/// inside the window's border uses `WINDOW_RADIUS - 1`, so the curves stay concentric.
pub const WINDOW_RADIUS: f32 = 12.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Bytes(&'static [u8]),
    File(PathBuf),
}

pub struct Cover {
    source: Source,
    height: f32,
    /// Top-left corner radius in logical pixels.
    radius: f32,
    fade: bool,
}

impl Cover {
    /// Thins the picture to nothing at its lower edge, for a see-through surface.
    pub fn fading(self) -> Self {
        Self { fade: true, ..self }
    }
}

pub fn cover(source: Source, height: f32, radius: f32) -> Cover {
    Cover { source, height, radius, fade: false }
}

type Key = (Source, u32, u32, u32, bool);

fn render(source: &Source, w: u32, h: u32, r: f32, fade: bool) -> Option<Handle> {
    static C: OnceLock<Mutex<HashMap<Key, Option<Handle>>>> = OnceLock::new();
    let cache = C.get_or_init(Default::default);
    let key = (source.clone(), w, h, (r * 100.0) as u32, fade);
    if let Some(h) = cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return h;
    }
    let made = (|| {
        let img = match source {
            Source::Bytes(b) => ::image::load_from_memory(b).ok()?,
            Source::File(p) => ::image::open(p).ok()?,
        }
        .into_rgba8();
        let picture = rounded(covered(&img, w, h), r);
        Some(Handle::from_rgba(w, h, if fade { faded(picture) } else { picture }.into_raw()))
    })();
    if let Ok(mut c) = cache.lock() {
        if c.len() > 32 {
            c.clear();
        }
        c.insert(key, made.clone());
    }
    made
}

/// Scales `img` to cover `w × h` and crops the middle, as `ContentFit::Cover` does.
fn covered(img: &::image::RgbaImage, w: u32, h: u32) -> ::image::RgbaImage {
    let (iw, ih) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let s = (w as f32 / iw).max(h as f32 / ih);
    let (sw, sh) = (((iw * s).ceil() as u32).max(w), ((ih * s).ceil() as u32).max(h));
    let scaled = ::image::imageops::resize(img, sw, sh, ::image::imageops::FilterType::CatmullRom);
    ::image::imageops::crop_imm(&scaled, (sw - w) / 2, (sh - h) / 2, w, h).to_image()
}

/// Clears what lies outside a quarter circle of radius `r` at the top-left, anti-aliased by the
/// pixel centre's distance to the curve.
fn rounded(mut img: ::image::RgbaImage, r: f32) -> ::image::RgbaImage {
    if r <= 0.0 {
        return img;
    }
    let n = r.ceil() as u32;
    for y in 0..n.min(img.height()) {
        for x in 0..n.min(img.width()) {
            let (dx, dy) = (r - (x as f32 + 0.5), r - (y as f32 + 0.5));
            if dx <= 0.0 || dy <= 0.0 {
                continue;
            }
            let cover = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let p = img.get_pixel_mut(x, y);
            p[3] = (p[3] as f32 * cover).round() as u8;
        }
    }
    img
}

/// Fades the picture out downwards: full at the top, gone at the last row.
fn faded(mut img: ::image::RgbaImage) -> ::image::RgbaImage {
    let last = img.height().saturating_sub(1).max(1) as f32;
    for (_, y, p) in img.enumerate_pixels_mut() {
        let down = y as f32 / last;
        // Smoothstep, so neither end shows a line.
        let keep = 1.0 - down * down * (3.0 - 2.0 * down);
        p[3] = (p[3] as f32 * keep).round() as u8;
    }
    img
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Cover {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fixed(self.height), Size::ZERO))
    }

    fn draw(&self, _: &Tree, renderer: &mut iced::Renderer, _: &iced::Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, viewport: &Rectangle) {
        let b = layout.bounds();
        if !b.intersects(viewport) || b.width < 1.0 || b.height < 1.0 {
            return;
        }
        let k = crate::bot::scale();
        let (x, y) = ((b.x * k).round(), (b.y * k).round());
        let (w, h) = (((b.x + b.width) * k).round() - x, ((b.y + b.height) * k).round() - y);
        let Some(handle) = render(&self.source, w as u32, h as u32, self.radius * k, self.fade) else { return };
        let mut img = image::Image::new(handle);
        img.filter_method = image::FilterMethod::Nearest;
        img.snap = true;
        image::Renderer::draw_image(renderer, img, Rectangle { x: x / k, y: y / k, width: w / k, height: h / k }, *viewport);
    }
}

impl<'a, Message: 'a> From<Cover> for Element<'a, Message> {
    fn from(c: Cover) -> Self {
        Element::new(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corner_is_cut_round_and_the_rest_kept() {
        let img = ::image::RgbaImage::from_pixel(40, 30, ::image::Rgba([10, 200, 90, 255]));
        let out = rounded(img, 12.0);
        assert_eq!(out.get_pixel(0, 0)[3], 0, "the very corner is clear");
        assert_eq!(out.get_pixel(12, 0)[3], 255, "past the curve along the top");
        assert_eq!(out.get_pixel(0, 12)[3], 255, "past the curve down the side");
        assert_eq!(out.get_pixel(20, 20)[3], 255);
        // On the curve, a pixel is partly covered: smooth, not stepped.
        let edge = (0..12).map(|x| out.get_pixel(x, 3)[3]).filter(|a| *a > 0 && *a < 255).count();
        assert!(edge >= 1, "anti-aliased along the curve");
        // Mirror pixels across the diagonal match: the curve is symmetric.
        for i in 0..12 {
            for j in 0..12 {
                assert_eq!(out.get_pixel(i, j)[3], out.get_pixel(j, i)[3]);
            }
        }
    }

    #[test]
    fn a_fading_picture_ends_clear() {
        let out = faded(::image::RgbaImage::from_pixel(4, 40, ::image::Rgba([10, 200, 90, 255])));
        assert_eq!((out.get_pixel(1, 0)[3], out.get_pixel(1, 39)[3]), (255, 0));
        assert!((1..40).all(|y| out.get_pixel(1, y)[3] <= out.get_pixel(1, y - 1)[3]), "never brightens on the way down");
    }

    #[test]
    fn cover_fills_the_box_from_the_middle() {
        let mut img = ::image::RgbaImage::from_pixel(100, 50, ::image::Rgba([0, 0, 0, 255]));
        for y in 0..50 {
            img.put_pixel(50, y, ::image::Rgba([255, 255, 255, 255]));
        }
        let out = covered(&img, 40, 40);
        assert_eq!(out.dimensions(), (40, 40));
        assert!((0..40).any(|x| out.get_pixel(x, 20)[0] > 128), "the middle column survives the crop");
    }
}
