//! Colour themes, fonts and widget shapes.

use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::{self, Color32, CornerRadius, Stroke};
use raw_window_handle::HasWindowHandle;

pub struct Palette {
    pub name: &'static str,
    pub light: bool,
    /// The window's colour fade, top to bottom.
    fade: [(f32, Color32); 4],
    /// Menus and pop-ups, which must not be see-through.
    popup: Color32,
    accent: Color32,
    highlight: Color32,
    text: Color32,
    muted: Color32,
    /// Three soft lights behind the glass.
    glows: [Color32; 3],
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const fn part(channel: u8, alpha: u8) -> u8 {
    (channel as u16 * alpha as u16 / 255) as u8
}

const fn glow(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    // Premultiplied by hand, as the plain constructor is not const.
    Color32::from_rgba_premultiplied(part(r, a), part(g, a), part(b, a), a)
}

/// Words and marks drawn on the accent: white is hard to read on the logo's green.
pub const ON_ACCENT: Color32 = rgb(14, 22, 8);

/// Near-black with the logo's green.
pub const PALETTES: [Palette; 1] = [Palette {
    name: "Prism",
    light: false,
    fade: [(0.0, rgb(19, 24, 17)), (0.22, rgb(14, 17, 13)), (0.6, rgb(13, 15, 12)), (1.0, rgb(13, 16, 12))],
    popup: rgb(27, 33, 25),
    accent: rgb(126, 186, 58),
    highlight: rgb(156, 210, 92),
    text: rgb(232, 236, 229),
    muted: rgb(142, 152, 136),
    glows: [glow(126, 186, 58, 22), glow(90, 170, 70, 16), glow(70, 120, 40, 14)],
}];

/// The sidebar's tint: a deeper green at the top and the bottom.
const SIDE: [(f32, Color32); 4] =
    [(0.0, rgb(50, 70, 34)), (0.35, rgb(34, 44, 28)), (0.7, rgb(27, 32, 25)), (1.0, rgb(32, 49, 23))];
/// The same as the sidebar's width in views.rs.
const SIDE_WIDTH: f32 = 200.0;

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn palette() -> &'static Palette {
    &PALETTES[CURRENT.load(Ordering::Relaxed)]
}

/// A see-through line or fill that shows on both dark and light themes.
fn veil(alpha: u8) -> Color32 {
    if palette().light {
        Color32::from_black_alpha(alpha)
    } else {
        Color32::from_white_alpha(alpha)
    }
}

pub fn border() -> Color32 {
    veil(34)
}
pub fn accent() -> Color32 {
    palette().accent
}
pub fn highlight() -> Color32 {
    palette().highlight
}
pub fn selected() -> Color32 {
    veil(if palette().light { 28 } else { 44 })
}
pub fn muted() -> Color32 {
    palette().muted
}
pub fn green() -> Color32 {
    if palette().light { rgb(20, 130, 80) } else { rgb(134, 198, 62) }
}
pub fn red() -> Color32 {
    if palette().light { rgb(190, 30, 45) } else { rgb(255, 122, 128) }
}
/// The darkening behind the sidebar.

/// Switches the colours. The title bar is set separately.
pub fn select(ctx: &egui::Context, name: &str) {
    let index = PALETTES.iter().position(|p| p.name == name).unwrap_or(0);
    CURRENT.store(index, Ordering::Relaxed);
    style(ctx);
}

/// Inter, under the SIL Open Font License (assets/Inter-OFL.txt).
const INTER: &[u8] = include_bytes!("../assets/Inter.ttf");

/// Fonts that ship with the system, for the letters Inter lacks. From each list the first one
/// found is used: Latin and Cyrillic, the Indian scripts, then Chinese and Japanese.
const SYSTEM_FONTS: [&[&str]; 9] = [
    &[
        r"C:\Windows\Fonts\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    ],
    // Windows has one font for all the Indian scripts; elsewhere each has its own.
    &[
        r"C:\Windows\Fonts\Nirmala.ttc",
        r"C:\Windows\Fonts\Nirmala.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansTamil-Regular.ttf",
        "/System/Library/Fonts/Supplemental/Tamil Sangam MN.ttc",
    ],
    &[
        "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
        "/System/Library/Fonts/Kohinoor.ttc",
    ],
    &[
        "/usr/share/fonts/truetype/noto/NotoSansTelugu-Regular.ttf",
        "/System/Library/Fonts/KohinoorTelugu.ttc",
    ],
    &[
        "/usr/share/fonts/truetype/noto/NotoSansMalayalam-Regular.ttf",
        "/System/Library/Fonts/Supplemental/Malayalam Sangam MN.ttc",
    ],
    &[
        "/usr/share/fonts/truetype/noto/NotoSansKannada-Regular.ttf",
        "/System/Library/Fonts/Supplemental/Kannada Sangam MN.ttc",
    ],
    &[
        "/usr/share/fonts/truetype/noto/NotoSansBengali-Regular.ttf",
        "/System/Library/Fonts/KohinoorBangla.ttc",
    ],
    &[
        r"C:\Windows\Fonts\msyh.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/System/Library/Fonts/PingFang.ttc",
    ],
    &[
        r"C:\Windows\Fonts\YuGothM.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    ],
];

/// Loads Inter and the system's fonts. Chinese and Japanese share letters that they draw a
/// little differently, so for Japanese its font is asked first.
pub fn fonts(ctx: &egui::Context, japanese: bool) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), egui::FontData::from_static(INTER).into());
    let mut order = vec!["inter".to_string()];
    let mut lists = SYSTEM_FONTS.to_vec();
    if japanese {
        let last = lists.len() - 1;
        lists.swap(last - 1, last);
    }
    for (number, list) in lists.into_iter().enumerate() {
        if let Some(bytes) = list.iter().find_map(|path| std::fs::read(path).ok()) {
            let name = format!("system{number}");
            fonts.font_data.insert(name.clone(), egui::FontData::from_owned(bytes).into());
            order.push(name);
        }
    }
    if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        family.splice(0..0, order);
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    fonts(ctx, false);
    style(ctx);
}

fn style(ctx: &egui::Context) {
    let colors = palette();
    ctx.set_theme(if colors.light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);

        let visuals = &mut style.visuals;
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = colors.popup;
        visuals.window_stroke = Stroke::new(1.0, border());
        visuals.window_corner_radius = CornerRadius::same(14);
        visuals.extreme_bg_color = if colors.light {
            Color32::from_white_alpha(170)
        } else {
            Color32::from_black_alpha(80)
        };
        visuals.selection.bg_fill = colors.accent;
        visuals.selection.stroke = Stroke::new(1.0, ON_ACCENT);

        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, border());
        widgets.noninteractive.fg_stroke = Stroke::new(1.0, colors.text);
        for (widget, fill) in [
            (&mut widgets.inactive, veil(20)),
            (&mut widgets.hovered, veil(38)),
            (&mut widgets.active, selected()),
            (&mut widgets.open, selected()),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.corner_radius = CornerRadius::same(8);
            widget.fg_stroke = Stroke::new(1.0, colors.text);
            // Keeps text boxes visible against the background.
            widget.bg_stroke = Stroke::new(1.0, border());
        }
    });
}

/// A filled green button for the main action.
pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).color(ON_ACCENT).strong()).fill(palette().accent)
}

/// A rectangle painted with colours that change from top to bottom.
fn bands(painter: &egui::Painter, rect: egui::Rect, colors: &[(f32, Color32)]) {
    let mut mesh = egui::Mesh::default();
    for &(position, color) in colors {
        let y = egui::lerp(rect.top()..=rect.bottom(), position);
        mesh.colored_vertex(egui::pos2(rect.left(), y), color);
        mesh.colored_vertex(egui::pos2(rect.right(), y), color);
    }
    for band in 0..colors.len() as u32 - 1 {
        let top = band * 2;
        mesh.add_triangle(top, top + 1, top + 2);
        mesh.add_triangle(top + 1, top + 2, top + 3);
    }
    painter.add(mesh);
}

/// Paints the window's colour fade and the sidebar's.
pub fn background(painter: &egui::Painter, rect: egui::Rect) {
    bands(painter, rect, &palette().fade);
    // Coloured light for the glass panels to sit on.
    let light = |x: f32, y: f32| egui::pos2(egui::lerp(rect.x_range(), x), egui::lerp(rect.y_range(), y));
    let size = rect.width();
    let [first, second, third] = palette().glows;
    crate::glass::glow(painter, light(0.92, 0.05), size * 0.45, first);
    crate::glass::glow(painter, light(0.08, 0.95), size * 0.4, second);
    crate::glass::glow(painter, light(0.55, 0.62), size * 0.35, third);
    let mut side = rect;
    side.set_width(SIDE_WIDTH);
    bands(painter, side, &SIDE);
    painter.vline(side.right(), side.y_range(), Stroke::new(1.0, border()));
}

#[cfg(windows)]
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        window: isize,
        attribute: u32,
        value: *const u32,
        size: u32,
    ) -> i32;
}

/// Other systems draw the window their own way.
#[cfg(not(windows))]
pub fn title_bar(_window: &impl HasWindowHandle) {}

/// Rounds the window's corners and colours its edge. Windows 10 ignores this.
#[cfg(windows)]
pub fn title_bar(window: &impl HasWindowHandle) {
    let Ok(handle) = window.window_handle() else { return };
    let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    // Windows stores colours as 0x00BBGGRR.
    let edge = palette().fade[0].1;
    for (attribute, value) in [
        // DWMWA_WINDOW_CORNER_PREFERENCE: rounded.
        (33, 2),
        // DWMWA_BORDER_COLOR
        (34, u32::from_le_bytes([edge.r(), edge.g(), edge.b(), 0])),
    ] {
        // SAFETY: the handle belongs to our open window and `value` outlives the call.
        unsafe {
            DwmSetWindowAttribute(handle.hwnd.get(), attribute, &value, 4);
        }
    }
}
