//! Settings → Appearance: your own themes (editable, shared as the Electron
//! app's theme files) and a picture behind the window.

use crate::app::*;
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{Column, column, container, image, row, slider, space};
use iced::{Alignment, Background, Border, Color, Length, Task};
use polaris_core::themes::{CustomTheme, parse_color, parse_file, serialize_file};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const DIM: std::ops::RangeInclusive<u32> = 30..=90;
const BLUR_MAX: u32 = 24;
/// How solid a transparent window may be, percent: never so thin that text is lost.
const OPACITY: std::ops::RangeInclusive<u32> = 20..=95;
pub(crate) const MATUGEN_THEME_ID: &str = "matugen-live";
const IMAGE_MAX_BYTES: u64 = 25 * 1024 * 1024;
/// The editable colors, in the order shown.
const ROLES: [(&str, &str); 10] = [
    ("canvas", "Page"),
    ("surfaceRaised", "Cards"),
    ("text", "Text"),
    ("mutedForeground", "Muted text"),
    ("border", "Borders"),
    ("accent", "Accent and links"),
    ("messageAction", "Buttons and switches"),
    ("messageActionForeground", "Button text"),
    ("sidebar", "Sidebar"),
    ("sidebarRowActive", "Selected row"),
];

/// Blur is the desktop's work; winit can ask for it on macOS and over KDE's Wayland protocol.
const BLUR_NOTE: &str = if cfg!(target_os = "windows") {
    "Not available on Windows yet: the window is see-through without blur."
} else if cfg!(target_os = "macos") {
    "Takes effect after a restart."
} else {
    "Takes effect after a restart, on KDE Plasma (Wayland). Hyprland and some other desktops blur see-through windows by their own settings instead."
};

#[derive(Debug, Clone)]
pub enum LookMsg {
    /// Makes an editable copy of the current look.
    Customize,
    Rename(String),
    Color(&'static str, String),
    Delete,
    ImportTheme,
    ThemeFile(Option<PathBuf>),
    ExportTheme,
    PickImage,
    ImageFile(Option<PathBuf>),
    RemoveImage,
    Show(bool),
    Dim(u32),
    Blur(u32),
    ApplyBlur,
    /// Transparent mode, how solid it is, and blur behind the window.
    Transparent(bool),
    Opacity(u32),
    GlassBlur(bool),
    Ready(Option<image::Handle>),
    /// Your own sidebar banner.
    PickBanner,
    BannerFile(Option<PathBuf>),
    RemoveBanner,
}

#[derive(Default)]
pub struct Looks {
    pub backdrop: Option<image::Handle>,
    /// Half-typed color fields.
    pub typed: HashMap<&'static str, String>,
    pub note: Option<String>,
    pub matugen: Option<CustomTheme>,
}

fn background_path(name: &str) -> PathBuf {
    polaris_core::store::home_dir().join(name)
}

/// Decodes, shrinks and blurs the picture off the UI thread.
fn prepare(path: PathBuf, blur: u32) -> Task<Msg> {
    let work = move || {
        let picture = ::image::ImageReader::open(&path).ok()?.with_guessed_format().ok()?.decode().ok()?;
        let width = if blur > 0 { 960 } else { 1920 };
        let picture = if picture.width() > width { picture.resize(width, u32::MAX, ::image::imageops::FilterType::Triangle) } else { picture };
        let mut pixels = picture.to_rgba8();
        if blur > 0 {
            pixels = ::image::imageops::fast_blur(&pixels, blur as f32 * 0.6);
        }
        let (w, h) = pixels.dimensions();
        Some(image::Handle::from_rgba(w, h, pixels.into_raw()))
    };
    Task::perform(async move { tokio::task::spawn_blocking(work).await.ok().flatten() }, |h| Msg::Look(LookMsg::Ready(h)))
}

async fn dialog(title: &'static str, extensions: &'static [&'static str]) -> Option<PathBuf> {
    polaris_core::platform::pick(polaris_core::platform::Pick::File, title, extensions).await.into_iter().next()
}

impl App {
    pub fn custom_theme(&self) -> Option<&CustomTheme> {
        let id = &self.settings().theme;
        self.store.state.themes.iter().find(|t| &t.id == id)
    }

    pub(crate) fn refresh_matugen(&mut self) {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| polaris_core::platform::home().join(".cache"));
        polaris_core::themes::refresh_file(&mut self.looks.matugen, &cache.join("matugen/polaris-theme.json"));
    }

    /// The tokens a theme id would give.
    pub fn theme_tokens(&self, id: &str, dark: bool) -> Tokens {
        let custom = if id == MATUGEN_THEME_ID {
            self.looks.matugen.as_ref()
        } else {
            self.store.state.themes.iter().find(|t| t.id == id)
        };
        match custom {
            Some(theme) => Tokens::custom(theme, dark),
            None => Tokens::themed(id, dark),
        }
    }

    /// The picture to draw behind the window, when one should show. Transparent mode shows the
    /// desktop there instead.
    pub fn backdrop(&self) -> Option<&image::Handle> {
        let st = self.settings();
        self.looks.backdrop.as_ref().filter(|_| st.background_enabled && !st.calm && !st.transparent)
    }

    /// How solid the window is (0 to 1) in transparent mode; `None` when the mode is off.
    pub fn glass(&self) -> Option<f32> {
        let st = self.settings();
        st.transparent.then(|| st.transparent_opacity.clamp(*OPACITY.start(), *OPACITY.end()) as f32 / 100.0)
    }

    pub fn load_backdrop(&self) -> Task<Msg> {
        let st = self.settings();
        match &st.background {
            Some(name) if st.background_enabled => prepare(background_path(name), st.background_blur),
            _ => Task::none(),
        }
    }

    fn free_id(&self, wanted: &str) -> String {
        let taken = |id: &str| matches!(id, "polaris" | MATUGEN_THEME_ID) || crate::palettes::THEMES.iter().any(|t| t.0 == id) || self.store.state.themes.iter().any(|t| t.id == id);
        std::iter::once(wanted.to_owned()).chain((2..).map(|n| format!("{wanted}-{n}"))).find(|id| !taken(id)).unwrap_or_default()
    }

    fn add_theme(&mut self, theme: CustomTheme) {
        self.store.state.settings.theme = theme.id.clone();
        self.store.state.themes.push(theme);
        self.looks.typed.clear();
        self.persist();
    }

    pub fn look_update(&mut self, msg: LookMsg) -> Task<Msg> {
        self.looks.note = None;
        match msg {
            LookMsg::Customize => {
                let from = self.settings().theme.clone();
                let label = format!("My theme {}", self.store.state.themes.len() + 1);
                let theme = CustomTheme {
                    id: self.free_id(&polaris_core::themes::id_from(&label)),
                    light: self.theme_tokens(&from, false).colors(),
                    dark: self.theme_tokens(&from, true).colors(),
                    label,
                    only_dark: None,
                };
                self.add_theme(theme);
            }
            LookMsg::Rename(label) => {
                let id = self.settings().theme.clone();
                if let Some(t) = self.store.state.themes.iter_mut().find(|t| t.id == id) {
                    t.label = label.chars().take(48).collect();
                    self.persist();
                }
            }
            LookMsg::Color(role, value) => {
                let dark = self.tokens().dark;
                let id = self.settings().theme.clone();
                if let Some(color) = parse_color(&value)
                    && let Some(t) = self.store.state.themes.iter_mut().find(|t| t.id == id)
                {
                    let colors = if dark { &mut t.dark } else { &mut t.light };
                    colors.insert(role.to_owned(), color);
                    // Roles that follow an edited one.
                    match role {
                        "surfaceRaised" => drop(colors.insert("surface".into(), color)),
                        "messageAction" => drop(colors.insert("messageActionHover".into(), color)),
                        "border" => drop(colors.insert("input".into(), color)),
                        _ => {}
                    }
                    self.persist();
                }
                self.looks.typed.insert(role, value);
            }
            LookMsg::Delete => {
                let id = self.settings().theme.clone();
                self.store.state.themes.retain(|t| t.id != id);
                self.store.state.settings.theme = "polaris".into();
                self.looks.typed.clear();
                self.persist();
            }
            LookMsg::ImportTheme => {
                return Task::perform(dialog("Import a theme", &["json"]), |p| Msg::Look(LookMsg::ThemeFile(p)));
            }
            LookMsg::ThemeFile(Some(path)) => {
                let read = std::fs::metadata(&path).map_err(anyhow::Error::from).and_then(|m| {
                    anyhow::ensure!(m.len() <= 1024 * 1024, "That file is too large to be a theme.");
                    parse_file(&std::fs::read_to_string(&path)?)
                });
                match read {
                    Ok(mut theme) => {
                        theme.id = self.free_id(&theme.id);
                        self.add_theme(theme);
                    }
                    Err(e) => self.looks.note = Some(format!("{e:#}")),
                }
            }
            LookMsg::ExportTheme => {
                if let Some(theme) = self.custom_theme() {
                    let home = polaris_core::platform::home();
                    let dir = [home.join("Downloads"), home].into_iter().find(|d| d.is_dir()).unwrap_or_default();
                    let path = (1..).map(|n| dir.join(if n == 1 { format!("{}.json", theme.id) } else { format!("{}-{n}.json", theme.id) })).find(|p| !p.exists()).unwrap_or_default();
                    self.looks.note = Some(match std::fs::write(&path, serialize_file(theme)) {
                        Ok(()) => format!("Saved to {}", path.display()),
                        Err(e) => format!("Could not save: {e}"),
                    });
                }
            }
            LookMsg::PickImage => {
                return Task::perform(dialog("Choose a background", &["png", "jpg", "jpeg", "webp", "gif"]), |p| Msg::Look(LookMsg::ImageFile(p)));
            }
            LookMsg::ImageFile(Some(path)) => match self.keep_background(&path) {
                Ok(()) => return self.load_backdrop(),
                Err(e) => self.looks.note = Some(format!("{e:#}")),
            },
            LookMsg::RemoveImage => {
                if let Some(name) = self.store.state.settings.background.take() {
                    std::fs::remove_file(background_path(&name)).ok();
                }
                self.store.state.settings.background_enabled = false;
                self.looks.backdrop = None;
                self.persist();
            }
            LookMsg::Show(on) => {
                self.store.state.settings.background_enabled = on;
                self.persist();
                return self.load_backdrop();
            }
            LookMsg::Dim(v) => {
                self.store.state.settings.background_dim = v.clamp(*DIM.start(), *DIM.end());
                self.persist();
            }
            LookMsg::Blur(v) => self.store.state.settings.background_blur = v.min(BLUR_MAX),
            LookMsg::ApplyBlur => {
                self.persist();
                return self.load_backdrop();
            }
            LookMsg::Transparent(on) => {
                self.store.state.settings.transparent = on;
                self.persist();
            }
            LookMsg::Opacity(v) => {
                self.store.state.settings.transparent_opacity = v.clamp(*OPACITY.start(), *OPACITY.end());
                self.persist();
            }
            LookMsg::GlassBlur(on) => {
                self.store.state.settings.transparent_blur = on;
                self.persist();
            }
            LookMsg::Ready(handle) => {
                if handle.is_none() {
                    self.looks.note = Some("That picture could not be read.".into());
                }
                self.looks.backdrop = handle;
            }
            LookMsg::PickBanner => {
                return Task::perform(dialog("Choose a sidebar banner", &["png", "jpg", "jpeg", "webp", "gif"]), |p| Msg::Look(LookMsg::BannerFile(p)));
            }
            LookMsg::BannerFile(Some(path)) => {
                if let Err(e) = self.keep_banner(&path) {
                    self.looks.note = Some(format!("{e:#}"));
                }
            }
            LookMsg::RemoveBanner => {
                if let Some(name) = self.store.state.settings.banner.take() {
                    std::fs::remove_file(background_path(&name)).ok();
                }
                self.persist();
            }
            LookMsg::ThemeFile(None) | LookMsg::ImageFile(None) | LookMsg::BannerFile(None) => {}
        }
        Task::none()
    }

    /// Copies the picked picture into Polaris's folder.
    fn keep_background(&mut self, from: &Path) -> anyhow::Result<()> {
        let ext = from.extension().and_then(|x| x.to_str()).unwrap_or_default().to_ascii_lowercase();
        anyhow::ensure!(["png", "jpg", "jpeg", "webp", "gif"].contains(&ext.as_str()), "Pick a PNG, JPEG, WebP or GIF picture. Video backgrounds are not supported.");
        let size = std::fs::metadata(from)?.len();
        anyhow::ensure!(size > 0 && size <= IMAGE_MAX_BYTES, "The picture must be under 25 MB.");
        let name = format!("background.{ext}");
        let home = polaris_core::store::home_dir();
        polaris_core::store::private_dir(&home)?;
        let bytes = std::fs::read(from)?;
        if let Some(old) = self.store.state.settings.background.take() {
            std::fs::remove_file(background_path(&old)).ok();
        }
        polaris_core::store::write_private(&home.join(&name), &bytes)?;
        self.store.state.settings.background = Some(name);
        self.store.state.settings.background_enabled = true;
        self.persist();
        Ok(())
    }

    /// Copies the picked banner into Polaris's folder. A new name each time, so the picture is not served from cache.
    fn keep_banner(&mut self, from: &Path) -> anyhow::Result<()> {
        let ext = from.extension().and_then(|x| x.to_str()).unwrap_or_default().to_ascii_lowercase();
        anyhow::ensure!(["png", "jpg", "jpeg", "webp", "gif"].contains(&ext.as_str()), "Pick a PNG, JPEG, WebP or GIF picture.");
        let size = std::fs::metadata(from)?.len();
        anyhow::ensure!(size > 0 && size <= IMAGE_MAX_BYTES, "The picture must be under 25 MB.");
        let home = polaris_core::store::home_dir();
        polaris_core::store::private_dir(&home)?;
        let name = format!("banner-{}.{ext}", polaris_core::model::now_secs());
        polaris_core::store::write_private(&home.join(&name), &std::fs::read(from)?)?;
        if let Some(old) = self.store.state.settings.banner.replace(name) {
            std::fs::remove_file(background_path(&old)).ok();
        }
        self.store.state.settings.sidebar_artwork = true;
        self.persist();
        Ok(())
    }

    pub fn s_banner(&self, t: Tokens) -> El<'_> {
        let st = self.settings();
        let small = |label: &'static str, msg: LookMsg, danger: bool| crate::settings_view::small_button(t, label, Msg::Look(msg), danger);
        let mut buttons = row![small(if st.banner.is_some() { "Change…" } else { "Choose picture…" }, LookMsg::PickBanner, false)].spacing(8);
        if st.banner.is_some() {
            buttons = buttons.push(small("Remove", LookMsg::RemoveBanner, true));
        }
        let rows = vec![crate::settings_view::setting_row(
            t,
            "Banner",
            "Your own picture at the top of the sidebar, fading into it. Without one the theme's artwork shows. It stays on this computer; Sidebar artwork below turns it off, and so does Calm mode.",
            buttons.into(),
        )];
        crate::settings_view::card(t, Some("Sidebar"), rows)
    }

    /// The sidebar banner: your picture if you chose one.
    pub fn banner_path(&self) -> Option<PathBuf> {
        self.settings().banner.as_ref().map(|n| background_path(n)).filter(|p| p.is_file())
    }

    pub fn s_custom_themes(&self, t: Tokens) -> El<'_> {
        let small = |label: &'static str, msg: LookMsg, danger: bool| crate::settings_view::small_button(t, label, Msg::Look(msg), danger);
        let mut rows: Vec<El<'_>> = vec![crate::settings_view::setting_row(
            t,
            "Your themes",
            "Copy the current theme and change its colors, or import a theme file from the Electron app.",
            row![small("Customize current", LookMsg::Customize, false), small("Import…", LookMsg::ImportTheme, false)].spacing(8).into(),
        )];
        if let Some(theme) = self.custom_theme() {
            let name = crate::fields::input("Theme name", &theme.label, |v| Msg::Look(LookMsg::Rename(v)), |i| {
                i.font(crate::uifont::current()).size(t.s(13.0)).padding([6, 10]).width(220).style(move |_, s| input_style(t, s))
            });
            rows.push(crate::settings_view::setting_row(t, "Name", "", row![name, small("Export", LookMsg::ExportTheme, false), small("Delete", LookMsg::Delete, true)].spacing(8).align_y(Alignment::Center).into()));
            let dark = t.dark;
            let current = self.theme_tokens(&theme.id, dark).colors();
            let own = if dark { &theme.dark } else { &theme.light };
            let mut grid = Column::new().spacing(10);
            for pair in ROLES.chunks(2) {
                let mut line = iced::widget::Row::new().spacing(24);
                for (role, label) in pair {
                    let value = own.get(*role).or_else(|| current.get(*role)).copied().unwrap_or(0);
                    let shown = format!("#{value:06x}");
                    let typed = self.looks.typed.get(role).filter(|v| parse_color(v).is_none_or(|c| c == value)).cloned().unwrap_or(shown);
                    let swatch = Color::from_rgb8((value >> 16) as u8, (value >> 8) as u8, value as u8);
                    let field = crate::fields::input("#rrggbb", &typed, move |v| Msg::Look(LookMsg::Color(role, v)), |i| {
                        i.font(crate::uifont::code_font()).size(t.s(12.0)).padding([5, 8]).width(104).style(move |_, s| input_style(t, s))
                    });
                    let dot = container(space().width(20).height(20)).style(move |_| container::Style { background: Some(Background::Color(swatch)), border: Border { color: Color::from_rgba(0.5, 0.5, 0.5, 0.5), width: 1.0, radius: 6.0.into() }, ..Default::default() });
                    line = line.push(row![dot, text(*label).size(t.s(12.5)).width(Length::Fill), field].spacing(10).align_y(Alignment::Center).width(Length::FillPortion(1)));
                }
                grid = grid.push(line);
            }
            let mode = if dark { "dark" } else { "light" };
            rows.push(container(column![text(format!("Colors of the {mode} appearance. Switch the color scheme above to edit the other.")).size(t.s(12.0)).color(t.muted_foreground), grid].spacing(12)).padding([14, 16]).into());
        }
        crate::settings_view::card(t, None, rows)
    }

    pub fn s_transparency(&self, t: Tokens) -> El<'_> {
        use crate::settings_view::{setting_row, sw};
        let st = self.settings();
        let mut rows = vec![setting_row(
            t,
            "Transparent mode",
            "See the desktop and other windows through Polaris. Dialogs and menus stay solid. Takes the place of your background picture while on.",
            sw(t, st.transparent, |on| Msg::Look(LookMsg::Transparent(on))),
        )];
        if st.transparent {
            let solid = slider(OPACITY, st.transparent_opacity, |v| Msg::Look(LookMsg::Opacity(v))).width(220);
            rows.push(setting_row(t, "Opacity", &format!("{}%. Lower shows more of what is behind.", st.transparent_opacity), solid.into()));
            rows.push(setting_row(t, "Blur what is behind", BLUR_NOTE, sw(t, st.transparent_blur, |on| Msg::Look(LookMsg::GlassBlur(on)))));
        }
        crate::settings_view::card(t, Some("Transparency"), rows)
    }

    pub fn s_background(&self, t: Tokens) -> El<'_> {
        let st = self.settings();
        let small = |label: &'static str, msg: LookMsg, danger: bool| crate::settings_view::small_button(t, label, Msg::Look(msg), danger);
        let mut buttons = row![small(if st.background.is_some() { "Change…" } else { "Choose picture…" }, LookMsg::PickImage, false)].spacing(8);
        if st.background.is_some() {
            buttons = buttons.push(small("Remove", LookMsg::RemoveImage, true));
        }
        let mut rows: Vec<El<'_>> = vec![crate::settings_view::setting_row(t, "Picture", "Your own image behind the whole window. It stays on this computer. Calm mode hides it.", buttons.into())];
        if st.background.is_some() {
            rows.push(crate::settings_view::setting_row(t, "Show it", "", crate::settings_view::sw(t, st.background_enabled, |on| Msg::Look(LookMsg::Show(on)))));
            let dim = slider(DIM, st.background_dim, |v| Msg::Look(LookMsg::Dim(v))).width(220);
            rows.push(crate::settings_view::setting_row(t, "Dim", &format!("{}% of the page color over the picture.", st.background_dim), dim.into()));
            let blur = slider(0..=BLUR_MAX, st.background_blur, |v| Msg::Look(LookMsg::Blur(v))).on_release(Msg::Look(LookMsg::ApplyBlur)).width(220);
            rows.push(crate::settings_view::setting_row(t, "Blur", &format!("{} px", st.background_blur), blur.into()));
        }
        if let Some(note) = &self.looks.note {
            rows.push(container(text(note.clone()).size(t.s(12.0)).color(t.muted_foreground)).padding([12, 16]).into());
        }
        crate::settings_view::card(t, Some("Background"), rows)
    }
}
