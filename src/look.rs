//! How it looks: colours, type and the few things that are drawn by hand.

use eframe::egui::epaint::{PathShape, PathStroke, RectShape};
use eframe::egui::{self, vec2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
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
    pub sheet: Color32,
    pub blue: Color32,
    pub button: Color32,
    pub pink: Color32,
    /// Buttons that are not the main one.
    pub control: Color32,
    /// The edge of glass, where the light meets it and where it leaves.
    pub edge: (Color32, Color32),
    /// How strong shadows are.
    pub shade: f32,
}
const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
const fn white(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}
pub const LIGHT: Look = Look {
    page: rgb(0xFCFCFE), ink: rgb(0x1D1D1F), soft: rgb(0x6A6A70), line: rgb(0xE6E6EA), fill: rgb(0xF1F1F5), side: rgb(0xF6F6F9), chosen: rgb(0xE6E7EC), bar: rgb(0xC9C9CF),
    sheet: rgb(0xFFFFFF), blue: rgb(0x0062E6), button: rgb(0x0A68EC), pink: rgb(0xC2255C),
    control: rgb(0xFFFFFF), edge: (Color32::from_black_alpha(14), Color32::from_black_alpha(30)), shade: 1.0,
};
pub const DARK: Look = Look {
    page: rgb(0x161618), ink: rgb(0xF5F5F7), soft: rgb(0x9A9AA1), line: rgb(0x2E2E31), fill: rgb(0x262629), side: rgb(0x202023), chosen: rgb(0x3A3A3F), bar: rgb(0x55555B),
    sheet: rgb(0x2A2A2D), blue: rgb(0x4C9DFF), button: rgb(0x0F69E6), pink: rgb(0xFF7AA8),
    control: rgb(0x333337), edge: (white(56), white(16)), shade: 3.2,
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

/// A pane of glass: it throws a soft shadow from its height, the light falls on it from above, and its edge catches
/// some of that light.
pub fn glass(ui: &Ui, r: Rect, radius: f32, fill: Color32, edge: (Color32, Color32), height: f32) {
    let (p, l) = (ui.painter(), look(ui));
    // A near shadow that says it lies on something, and a far one that says how high.
    for (down, blur, alpha) in [(0.5, 2.0, 16.0), (height * 0.5, height * 2.2, 13.0)] {
        let dark = Color32::from_black_alpha((alpha * l.shade) as u8);
        p.add(RectShape::filled(r.translate(vec2(0.0, down)), radius, dark).with_blur_width(blur));
    }
    p.rect_filled(r, radius, fill);
    let shine = if ui.visuals().dark_mode { white(12) } else { Color32::from_white_alpha(40) };
    ramp(ui, r, radius, shine, true);
    let around = |c: Pos2, from: f32| (0..=8).map(move |n| c + (radius - 0.5) * Vec2::angled((from + n as f32 / 8.0) * std::f32::consts::FRAC_PI_2));
    let i = r.shrink(radius);
    let points = around(i.right_bottom(), 0.0).chain(around(i.left_bottom(), 1.0)).chain(around(i.left_top(), 2.0)).chain(around(i.right_top(), 3.0));
    // Where a side has no length, two corners meet in one point, which must be there only once.
    let mut points: Vec<Pos2> = points.collect();
    points.push(points[0]);
    points.dedup_by(|a, b| a.distance(*b) < 0.01);
    points.pop();
    let stroke = PathStroke::new_uv(1.0, move |r, at| edge.0.lerp_to_gamma(edge.1, ((at.y - r.top()) / r.height()).clamp(0.0, 1.0)));
    p.add(PathShape { points, closed: true, fill: Color32::TRANSPARENT, stroke });
}
/// A color that runs out from the top to the bottom, or from the bottom to the top.
pub fn ramp(ui: &Ui, r: Rect, radius: f32, color: Color32, down: bool) {
    let id = egui::Id::unique("ramp");
    let texture = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let shades = (0..64).map(|n| white(255 - n * 4)).collect();
        let t = ui.ctx().load_texture("ramp", egui::ColorImage::new([1, 64], shades), egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    // Half a step from the ends, so that the picture does not run into itself.
    let (from, to) = if down { (0.008, 0.992) } else { (0.992, 0.008) };
    ui.painter().add(RectShape::filled(r, radius, color).with_texture(texture.id(), Rect::from_min_max(Pos2::new(0.0, from), Pos2::new(1.0, to))));
}
/// How far the pointer has come to rest on something: 0 to 1, softly.
fn warmth(ui: &Ui, on: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(on.id, on.hovered(), 0.12)
}
/// The body of a button. `strong` is the one thing to do on a page.
pub fn capsule(ui: &Ui, on: &Response, strong: bool) {
    let (l, r) = (look(ui), on.rect);
    let (warm, pressed) = (warmth(ui, on), on.is_pointer_button_down_on());
    let fill = if strong { l.button } else { l.control };
    let (toward, by) = if pressed { (Color32::BLACK, 0.12) } else if strong || ui.visuals().dark_mode { (Color32::WHITE, 0.08 * warm) } else { (l.fill, warm) };
    let edge = if strong { (white(110), white(24)) } else { l.edge };
    glass(ui, r, r.height() / 2.0, fill.lerp_to_gamma(toward, by), edge, if pressed { 1.5 } else { 4.0 });
    ring(ui, on, r.expand(3.0), r.height() / 2.0 + 3.0);
}
/// A line of text as a button, at least as wide as `width`.
pub fn button(ui: &mut Ui, words: &str, strong: bool, width: f32, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let ink = if strong { Color32::WHITE } else { look(ui).ink };
        let line = ui.painter().layout_no_wrap(words.into(), medium(15.0), ink);
        let (r, hit) = ui.allocate_exact_size(vec2((line.size().x + 36.0).max(width), 40.0), Sense::click());
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, words));
        capsule(ui, &hit, strong);
        ui.painter().galley(r.center() - line.size() / 2.0, line, ink);
        hit.on_hover_cursor(CursorIcon::PointingHand)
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
/// A sheet that floats high above the page.
pub fn sheet(l: &Look, radius: u8, margin: Margin) -> Frame {
    Frame::new().fill(l.sheet).stroke(l.outline()).corner_radius(radius).inner_margin(margin).shadow(l.shadow(10))
}
impl Look {
    fn outline(&self) -> Stroke {
        Stroke::new(1.0, self.edge.0.lerp_to_gamma(self.edge.1, 0.4))
    }
    fn shadow(&self, down: i8) -> egui::Shadow {
        egui::Shadow { offset: [0, down], blur: 3 * down as u8 + 6, spread: 0, color: Color32::from_black_alpha((38.0 * self.shade) as u8) }
    }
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
            // Of these, the notes that appear beside the pointer are made.
            s.visuals.window_fill = l.sheet;
            s.visuals.window_stroke = l.outline();
            s.visuals.popup_shadow = l.shadow(6);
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

