//! How it looks: colours, type and the few things that are drawn by hand.

use eframe::egui::{self, vec2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui};
use std::path::Path;
use std::sync::Arc;

/// Blue is what you are about to free. Pink is what deserves a look first. Everything else is ink on paper.
pub struct Look {
    pub page: Color32,
    pub ink: Color32,
    pub soft: Color32,
    pub line: Color32,
    pub fill: Color32,
    pub side: Color32,
    pub chosen: Color32,
    pub bar: Color32,
    pub glass: Color32,
    pub rim: Color32,
    pub blue: Color32,
    pub button: Color32,
    pub pink: Color32,
}
pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
pub const LIGHT: Look = Look {
    page: rgb(0xFBFBFD), ink: rgb(0x1D1D1F), soft: rgb(0x6A6A70), line: rgb(0xE2E2E4), fill: rgb(0xEFEFF1), side: rgb(0xF4F4F7), chosen: rgb(0xE4E4E9), bar: rgb(0xC9C9CF),
    glass: Color32::from_rgba_premultiplied(0xF4, 0xF4, 0xF5, 0xF5), rim: rgb(0xDADADD), blue: rgb(0x0062E6), button: rgb(0x0062E6), pink: rgb(0xC2255C),
};
pub const DARK: Look = Look {
    page: rgb(0x161617), ink: rgb(0xF5F5F7), soft: rgb(0x98989F), line: rgb(0x333335), fill: rgb(0x272729), side: rgb(0x1E1E20), chosen: rgb(0x3E3E43), bar: rgb(0x55555B),
    glass: Color32::from_rgba_premultiplied(0x2D, 0x2D, 0x30, 0xF5), rim: rgb(0x47474B), blue: rgb(0x4C9DFF), button: rgb(0x0A66E8), pink: rgb(0xFF7AA8),
};
pub fn look(ui: &Ui) -> &'static Look {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn text(words: impl Into<String>, font: FontId, color: Color32) -> RichText {
    let tight = if font.size > 30.0 { -0.022 } else if font.size > 18.0 { -0.012 } else { 0.0 };
    RichText::new(words).extra_letter_spacing(tight * font.size).font(font).color(color)
}
/// A paragraph.
pub fn say(ui: &mut Ui, words: impl Into<String>, size: f32, color: Color32) {
    ui.label(text(words, regular(size), color));
}

/// A line of text as a button, at least as wide as `width`.
pub fn button(ui: &mut Ui, words: &str, fill: Color32, width: f32, enabled: bool) -> Response {
    let l = look(ui);
    let ink = if fill == l.button { Color32::WHITE } else { l.ink };
    let b = egui::Button::new(text(words, medium(15.0), ink)).fill(fill).stroke(Stroke::NONE).corner_radius(20).min_size(vec2(width, 40.0));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(18.0, 8.0);
        ui.add_enabled(enabled, b).on_hover_cursor(CursorIcon::PointingHand)
    })
    .inner
}
pub fn link(ui: &mut Ui, words: &str, size: f32) -> Response {
    let l = look(ui);
    let r = ui.add(egui::Label::new(text(words, medium(size), l.ink)).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, words));
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand2(vec2(5.0, 2.0)), 7.0, Stroke::new(2.0, l.blue), StrokeKind::Outside);
    }
    r
}

/// Text on one line, cut to fit, with its middle at `y`.
pub fn line(ui: &Ui, x: f32, y: f32, width: f32, words: impl Into<String>, font: FontId, color: Color32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(words.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let r = Rect::from_min_size(Pos2::new(x, y - g.size().y / 2.0), g.size());
    ui.painter().galley(r.min, g, color);
    r
}
/// A path cut to fit by leaving out the folders at its start, because its end tells rows apart.
pub fn end_of_path(ui: &Ui, path: String, font: &FontId, width: f32) -> String {
    let fits = |s: &str| ui.painter().layout_no_wrap(s.into(), font.clone(), Color32::BLACK).size().x <= width;
    let (mut rest, mut shown) = (path.as_str(), path.clone());
    while !fits(&shown) {
        let Some((_, end)) = rest.split_once(['/', '\\']) else { break };
        rest = end;
        shown = format!("…/{rest}");
    }
    shown
}
/// A small arrow that points down, or up.
pub fn arrow(ui: &Ui, at: Pos2, up: bool, color: Color32) {
    let d = if up { -2.0 } else { 2.0 };
    ui.painter().line(vec![at + vec2(-4.0, -d), at + vec2(0.0, d), at + vec2(4.0, -d)], Stroke::new(1.5, color));
}

/// The mark of something chosen, drawn around `at`.
pub fn tick(ui: &Ui, at: Pos2, width: f32, points: [(f32, f32); 3], color: Color32) {
    ui.painter().line(points.map(|(x, y)| at + vec2(x, y)).to_vec(), Stroke::new(width, color));
}
/// Shows where the keyboard is.
pub fn ring(ui: &Ui, on: &Response, r: Rect, radius: f32) {
    if on.has_focus() {
        ui.painter().rect_stroke(r, radius, Stroke::new(2.0, look(ui).blue), StrokeKind::Inside);
    }
}
/// A sheet that lies above the page.
pub fn sheet(l: &Look, fill: Color32, radius: u8, margin: Margin) -> Frame {
    Frame::new().fill(fill).stroke(Stroke::new(0.5, l.rim)).corner_radius(radius).inner_margin(margin)
}
/// Falls `down` that far, and is as strong as the two numbers say on light and on dark.
pub fn shadow(ui: &Ui, down: i8, light: u8, dark: u8) -> egui::Shadow {
    let black = Color32::from_black_alpha(if ui.visuals().dark_mode { dark } else { light });
    egui::Shadow { offset: [0, down], blur: 3 * down as u8, spread: 0, color: black }
}

/// San Francisco where the Mac has it, Inter and Geist Mono everywhere else.
fn fonts(ctx: &egui::Context) {
    use egui::epaint::text::VariationCoords;
    let system = |name: &str| std::fs::read(Path::new("/System/Library/Fonts").join(name)).ok().filter(|_| cfg!(target_os = "macos"));
    let sans = system("SFNS.ttf").unwrap_or_else(|| include_bytes!("../fonts/inter.ttf").to_vec());
    let mono = system("SFNSMono.ttf").unwrap_or_else(|| include_bytes!("../fonts/geist-mono.ttf").to_vec());
    let mut all = egui::FontDefinitions::default();
    let fallback = all.families[&FontFamily::Proportional].clone();
    for (name, weight) in [("regular", 400.0), ("medium", 500.0), ("semibold", 600.0)] {
        let mut data = egui::FontData::from_owned(sans.clone());
        data.tweak.coords = VariationCoords::new([(b"wght", weight), (b"opsz", if name == "semibold" { 28.0 } else { 17.0 })]);
        all.font_data.insert(name.into(), Arc::new(data));
        let family = if name == "regular" { FontFamily::Proportional } else { FontFamily::Name(name.into()) };
        all.families.insert(family, std::iter::once(name.to_string()).chain(fallback.clone()).collect());
    }
    all.font_data.insert("mono".into(), Arc::new(egui::FontData::from_owned(mono)));
    all.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "mono".into());
    ctx.set_fonts(all);
}

pub fn theme(ctx: &egui::Context) {
    fonts(ctx);
    ctx.set_theme(egui::ThemePreference::System);
    ctx.options_mut(|o| o.fallback_theme = egui::Theme::Light);
    for (theme, l) in [(egui::Theme::Light, &LIGHT), (egui::Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |s| {
            s.visuals.panel_fill = l.page;
            s.visuals.window_fill = l.page;
            s.visuals.window_stroke = Stroke::new(0.5, l.rim);
            s.visuals.window_corner_radius = CornerRadius::same(16);
            s.visuals.menu_corner_radius = CornerRadius::same(12);
            s.visuals.selection.bg_fill = l.blue;
            s.visuals.selection.stroke = Stroke::new(2.0, l.blue);
            s.visuals.widgets.active.expansion = 0.0;
            s.visuals.widgets.hovered.expansion = 0.0;
            s.spacing.window_margin = Margin::same(24);
            s.spacing.menu_margin = Margin::same(12);
            s.interaction.selectable_labels = false;
        });
    }
}

