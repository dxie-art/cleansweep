#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod demo;
mod kind;
mod made;
mod safe;
mod scan;
mod size;
mod system;
#[cfg(test)]
mod tests;
mod trash;

use crate::{kind::*, safe::*, scan::*, size::*, system::*, trash::*};
use eframe::egui::{self, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const BIN: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };
const SIDE: f32 = 224.0;
/// The Mac's window buttons lie on top of the sidebar.
const TOP: f32 = if cfg!(target_os = "macos") { 40.0 } else { 20.0 };
const AGES: [(u64, &str); 4] = [(30, "Untouched for 1 month"), (90, "Untouched for 3 months"), (180, "Untouched for 6 months"), (0, "Any age")];

/// Blue is what you are about to free. Pink is what deserves a look first. Everything else is ink on paper.
struct Look {
    page: Color32,
    ink: Color32,
    soft: Color32,
    line: Color32,
    fill: Color32,
    side: Color32,
    chosen: Color32,
    bar: Color32,
    glass: Color32,
    rim: Color32,
    blue: Color32,
    button: Color32,
    pink: Color32,
}
const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
const LIGHT: Look = Look {
    page: rgb(0xFBFBFD), ink: rgb(0x1D1D1F), soft: rgb(0x6A6A70), line: rgb(0xE2E2E4), fill: rgb(0xEFEFF1), side: rgb(0xF4F4F7), chosen: rgb(0xE4E4E9), bar: rgb(0xC9C9CF),
    glass: Color32::from_rgba_premultiplied(0xF4, 0xF4, 0xF5, 0xF5), rim: rgb(0xDADADD), blue: rgb(0x0062E6), button: rgb(0x0062E6), pink: rgb(0xC2255C),
};
const DARK: Look = Look {
    page: rgb(0x161617), ink: rgb(0xF5F5F7), soft: rgb(0x98989F), line: rgb(0x333335), fill: rgb(0x272729), side: rgb(0x1E1E20), chosen: rgb(0x3E3E43), bar: rgb(0x55555B),
    glass: Color32::from_rgba_premultiplied(0x2D, 0x2D, 0x30, 0xF5), rim: rgb(0x47474B), blue: rgb(0x4C9DFF), button: rgb(0x0A66E8), pink: rgb(0xFF7AA8),
};
fn look(ui: &Ui) -> &'static Look {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
fn text(words: impl Into<String>, font: FontId, color: Color32) -> RichText {
    let tight = if font.size > 30.0 { -0.022 } else if font.size > 18.0 { -0.012 } else { 0.0 };
    RichText::new(words).extra_letter_spacing(tight * font.size).font(font).color(color)
}
fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}
fn age(days: Option<u64>) -> String {
    match days {
        None => "No date".into(),
        Some(0) => "Today".into(),
        Some(d) if d < 60 => plural(d as usize, "day"),
        Some(d) if d < 365 => plural((d as usize / 30).min(11), "month"),
        Some(d) => plural(d as usize / 365, "year"),
    }
}

/// A line of text as a button.
fn button(ui: &mut Ui, words: &str, fill: Color32, enabled: bool) -> egui::Response {
    let l = look(ui);
    let ink = if fill == l.button { Color32::WHITE } else { l.ink };
    let b = egui::Button::new(text(words, medium(15.0), ink)).fill(fill).stroke(Stroke::NONE).corner_radius(20).min_size(vec2(72.0, 40.0));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(18.0, 8.0);
        ui.add_enabled(enabled, b).on_hover_cursor(egui::CursorIcon::PointingHand)
    })
    .inner
}
fn link(ui: &mut Ui, words: &str, size: f32) -> egui::Response {
    let l = look(ui);
    let r = ui.add(egui::Label::new(text(words, medium(size), l.ink)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, words));
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand2(vec2(5.0, 2.0)), 7.0, Stroke::new(2.0, l.blue), StrokeKind::Outside);
    }
    r
}

/// Text on one line, cut to fit, with its middle at `y`.
fn line(ui: &Ui, x: f32, y: f32, width: f32, words: impl Into<String>, font: FontId, color: Color32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(words.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let r = Rect::from_min_size(Pos2::new(x, y - g.size().y / 2.0), g.size());
    ui.painter().galley(r.min, g, color);
    r
}
/// A path cut to fit by leaving out the folders at its start, because its end tells rows apart.
fn end_of_path(ui: &Ui, path: String, font: &FontId, width: f32) -> String {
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
fn arrow(ui: &Ui, at: Pos2, up: bool, color: Color32) {
    let d = if up { -2.0 } else { 2.0 };
    ui.painter().line(vec![at + vec2(-4.0, -d), at + vec2(0.0, d), at + vec2(4.0, -d)], Stroke::new(1.5, color));
}

/// What the sidebar shows on the right.
#[derive(Clone, Copy, PartialEq)]
enum View {
    All,
    Only(Kind),
    LeftAlone,
    Simulators,
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Name,
    Age,
    Size,
}

enum Moved {
    One(PathBuf, Result<Option<PathBuf>, String>),
    Done,
}

/// What the last button press did, shown until the next scan.
#[derive(Default)]
struct Outcome {
    moved: Vec<(Item, Option<PathBuf>)>,
    refused: Vec<(PathBuf, String)>,
    finished: bool,
}

struct App {
    root: Option<PathBuf>,
    sample: Option<demo::Demo>,
    home: Option<PathBuf>,
    items: Vec<Item>,
    picked: HashSet<PathBuf>,
    progress: Arc<Progress>,
    scan: Option<Receiver<Event>>,
    stopped_early: bool,
    moving: Option<Receiver<Moved>>,
    /// How many folders the move started with, and their size.
    moving_total: (usize, u64),
    outcome: Outcome,
    picked_total: (HashSet<PathBuf>, Size),
    confirm: bool,
    xcode_open: bool,
    /// What the rehearsal with the Trash found, once it is known.
    way_back: Option<WayBack>,
    rehearsal: Option<Receiver<WayBack>>,
    min_days: u64,
    view: View,
    order: Order,
    ascending: bool,
    icon: egui::TextureHandle,
    problem: Option<String>,
    simulators: Option<Receiver<Option<(usize, u64)>>>,
    old_simulators: Option<(usize, u64)>,
    copied: Option<f64>,
}

impl App {
    fn new(sample: Option<demo::Demo>, icon: egui::TextureHandle) -> App {
        let mut app = App {
            root: None,
            sample: None,
            home: home(),
            items: vec![],
            picked: HashSet::new(),
            progress: Arc::default(),
            scan: None,
            stopped_early: false,
            moving: None,
            moving_total: (0, 0),
            outcome: Outcome::default(),
            picked_total: Default::default(),
            confirm: false,
            xcode_open: false,
            way_back: None,
            rehearsal: None,
            min_days: AGES[0].0,
            view: View::All,
            order: Order::Size,
            ascending: false,
            icon,
            problem: None,
            simulators: None,
            old_simulators: None,
            copied: None,
        };
        if let Some(d) = sample {
            app.open_sample(d);
        }
        app
    }

    fn open_sample(&mut self, d: demo::Demo) {
        let root = d.root.clone();
        self.sample = Some(d);
        self.start(root);
    }

    fn start(&mut self, root: PathBuf) {
        let sample = self.sample.as_ref().is_some_and(|s| s.root == root);
        let no = if sample {
            None
        } else if is_administrator() {
            Some("Do not run this as the administrator. Open it as yourself.".to_string())
        } else if self.home.is_none() {
            Some("Your home folder could not be found, so nothing is searched.".to_string())
        } else {
            protected(&root, self.home.as_deref()).map(|why| format!("{} cannot be searched. {why} Choose the folder that holds your projects.", self.tilde(&root)))
        };
        if no.is_some() {
            self.problem = no;
            return;
        }
        self.progress.cancel.store(true, Ordering::Relaxed);
        self.progress = Arc::default();
        self.items.clear();
        self.picked.clear();
        self.outcome = Outcome::default();
        self.problem = None;
        self.old_simulators = None;
        self.view = View::All;
        if self.sample.as_ref().is_some_and(|s| s.root != root) {
            self.sample = None;
        }
        self.root = Some(root.clone());
        let places = if self.sample.is_some() { vec![] } else { xcode_places(self.home.as_deref()) };
        if self.sample.is_none() {
            remember(&root);
            let (tx, rx) = channel();
            let home = self.home.clone();
            self.simulators = Some(rx);
            std::thread::spawn(move || tx.send(old_simulators(home.as_deref())));
        }
        let (tx, rx) = channel();
        self.scan = Some(rx);
        let progress = self.progress.clone();
        std::thread::spawn(move || scan(&root, &places, progress, tx));
    }

    fn choose(&mut self) {
        let Some(p) = rfd::FileDialog::new().set_title("Choose the folder that holds your projects").pick_folder() else { return };
        match std::fs::canonicalize(&p) {
            Ok(p) => self.start(p),
            Err(e) => self.problem = Some(format!("Could not open {}: {e}", p.display())),
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let now = SystemTime::now();
        while let Some(e) = self.scan.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match e {
                Event::Found(i) => {
                    if i.is_easy(self.min_days, now) {
                        self.picked.insert(i.path.clone());
                    }
                    self.items.push(*i);
                }
                Event::Done { cancelled } => {
                    self.stopped_early = cancelled;
                    self.scan = None;
                }
            }
        }
        if let Some(found) = self.simulators.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.old_simulators = found;
            self.simulators = None;
        }
        while let Some(e) = self.moving.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match e {
                Moved::One(p, result) => {
                    self.picked.remove(&p);
                    match result {
                        Ok(to) => self.outcome.moved.extend(self.items.extract_if(.., |i| i.path == p).map(|i| (i, to.clone()))),
                        Err(why) => self.outcome.refused.push((p, why)),
                    }
                }
                Moved::Done => {
                    self.moving = None;
                    self.outcome.finished = true;
                }
            }
        }
        if let Some(way) = self.rehearsal.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.way_back = Some(way);
            self.rehearsal = None;
        }
        if self.scan.is_some() || self.moving.is_some() || self.simulators.is_some() || self.rehearsal.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    /// Selects everything of the chosen age that is easy to make again.
    fn preselect(&mut self, days: u64) {
        self.min_days = days;
        let now = SystemTime::now();
        self.picked = self.items.iter().filter(|i| i.is_easy(days, now)).map(|i| i.path.clone()).collect();
    }

    fn move_picked(&mut self) {
        let Some(root) = self.root.clone() else { return };
        let picked = self.picked_here();
        let jobs: Vec<_> = self.items.iter().filter(|i| picked.contains(&i.path)).map(|i| (i.path.clone(), i.found.clone(), i.caution.clone(), i.changed)).collect();
        let (home, sample) = (self.home.clone(), self.sample.as_ref().map(|s| s.root.clone()));
        let places = if sample.is_some() { vec![] } else { xcode_places(home.as_deref()) };
        self.moving_total = (jobs.len(), self.total().freed());
        self.outcome = Outcome::default();
        let (tx, rx) = channel();
        self.moving = Some(rx);
        std::thread::spawn(move || {
            let mut uses = (std::time::Instant::now(), Uses::now(home.as_deref()));
            for (path, found, shown, changed) in jobs {
                let kind = found.kind;
                if sample.is_none() && uses.0.elapsed() > Duration::from_secs(3) {
                    uses = (std::time::Instant::now(), Uses::now(home.as_deref()));
                }
                let ready = || {
                    if sample.is_none() {
                        if matches!(kind, Kind::Xcode | Kind::Device) && xcode_is_open() {
                            return Err("Xcode is open. Quit it, then try again.".into());
                        }
                        if let Some(name) = uses.1.program_in(&path, if kind == Kind::Xcode { &path } else { path.parent().unwrap_or(&path) }) {
                            return Err(format!("{name} is using it. Quit it, then try again."));
                        }
                    }
                    check_before_move(&path, kind, &root, &places, home.as_deref())?;
                    if sample.is_none() { look_again(&path, &found, shown.as_deref(), changed, &uses.1, home.as_deref()) } else { Ok(()) }
                };
                let result = ready().and_then(|()| match &sample {
                    Some(root) => demo::move_to_sample_bin(root, &path).map(Some),
                    None => to_bin(&path),
                });
                let lost = result.as_ref().is_err_and(|e| e == LOST);
                let _ = tx.send(Moved::One(path, result));
                if lost {
                    break;
                }
            }
            let _ = tx.send(Moved::Done);
        });
    }

    fn put_all_back(&mut self) {
        let moved = std::mem::take(&mut self.outcome.moved);
        self.outcome.refused.clear();
        for (item, to) in moved {
            match put_back(&item.path, to.as_deref()) {
                Ok(()) => self.items.push(item),
                Err(why) => {
                    self.outcome.refused.push((item.path.clone(), why));
                    self.outcome.moved.push((item, to));
                }
            }
        }
        if self.outcome.moved.is_empty() {
            self.outcome = Outcome::default();
            self.preselect(self.min_days);
        }
    }

    /// A path as people say it: ~ for the home folder, and relative to the chosen folder when inside it.
    fn tilde(&self, p: &Path) -> String {
        match self.home.as_deref().and_then(|h| p.strip_prefix(h).ok()) {
            Some(rest) if rest.as_os_str().is_empty() => "~".into(),
            Some(rest) => format!("~/{}", plain(rest).display()),
            None => plain(p).display().to_string(),
        }
    }
    fn relative(&self, p: &Path) -> String {
        self.root.as_deref().and_then(|r| p.strip_prefix(r).ok()).map_or_else(|| self.tilde(p), |r| plain(r).display().to_string())
    }

    /// The rows of the view, in the chosen order.
    fn rows(&self, now: SystemTime) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..self.items.len()).filter(|&n| self.shows(&self.items[n])).collect();
        rows.sort_by(|&a, &b| {
            let (a, b) = (&self.items[a], &self.items[b]);
            let order = match self.order {
                Order::Name => a.project_name().to_lowercase().cmp(&b.project_name().to_lowercase()),
                Order::Age => a.days(now).cmp(&b.days(now)),
                Order::Size => a.size.bytes.cmp(&b.size.bytes),
            };
            (if self.ascending { order } else { order.reverse() }).then_with(|| a.path.cmp(&b.path))
        });
        rows
    }
    fn shows(&self, i: &Item) -> bool {
        match self.view {
            View::All => i.locked.is_none(),
            View::Only(kind) => i.locked.is_none() && i.found.kind == kind,
            View::LeftAlone => i.locked.is_some(),
            View::Simulators => false,
        }
    }
    /// What is ticked in the view. The number and the button are about this and nothing else.
    fn picked_here(&self) -> HashSet<PathBuf> {
        self.items.iter().filter(|i| self.picked.contains(&i.path) && self.shows(i)).map(|i| i.path.clone()).collect()
    }
    fn total(&mut self) -> Size {
        let picked = self.picked_here();
        if self.picked_total.0 != picked {
            let size = combined(self.items.iter().filter(|i| picked.contains(&i.path)));
            self.picked_total = (picked, size);
        }
        self.picked_total.1
    }

    fn welcome(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let (mut open, mut choose, mut samples) = (None, false, false);
        let likely = likely_folders(self.home.as_deref());
        let height = 260.0 + 52.0 * likely.len() as f32;
        ui.add_space(((ui.available_height() - height) * 0.42).max(TOP));
        ui.vertical_centered(|ui| {
            ui.set_max_width(320.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.image((self.icon.id(), vec2(72.0, 72.0)));
            ui.add_space(6.0);
            ui.label(text("Where are your projects?", semibold(26.0), l.ink));
            ui.label(text("Cleansweep finds the build folders in them and moves the old ones to the Trash.".replace("Trash", BIN), regular(15.0), l.soft).line_height(Some(22.0)));
            if let Some(p) = &self.problem {
                ui.label(text(p, regular(15.0), l.pink));
            }
            ui.add_space(14.0);
            for (n, p) in likely.iter().enumerate() {
                if wide_button(ui, &self.tilde(p), n == 0).clicked() {
                    open = Some(p.clone());
                }
            }
            choose = wide_button(ui, if likely.is_empty() { "Choose folder" } else { "Choose another folder" }, likely.is_empty()).clicked();
            ui.add_space(8.0);
            samples = link(ui, "Try with samples", 15.0).clicked();
        });
        if let Some(p) = open {
            match std::fs::canonicalize(&p) {
                Ok(p) => self.start(p),
                Err(e) => self.problem = Some(format!("Could not open {}: {e}", p.display())),
            }
        } else if choose {
            self.choose();
        } else if samples {
            match demo::Demo::create() {
                Ok(d) => self.open_sample(d),
                Err(e) => self.problem = Some(format!("Could not make the samples: {e}")),
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let all = ui.max_rect();
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(TOP);
        let mut kinds: BTreeMap<Kind, u64> = BTreeMap::new();
        for i in self.items.iter().filter(|i| i.locked.is_none()) {
            *kinds.entry(i.found.kind).or_default() += i.size.bytes;
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        if matches!(self.view, View::Only(k) if !kinds.iter().any(|x| x.0 == k)) {
            self.view = View::All;
        }
        let mut rows = vec![(View::All, "All builds", kinds.iter().map(|k| k.1).sum::<u64>(), 0.0)];
        rows.extend(kinds.iter().enumerate().map(|(n, &(k, bytes))| (View::Only(k), k.label(), bytes, if n == 0 { 14.0 } else { 0.0 })));
        let alone: Vec<u64> = self.items.iter().filter(|i| i.locked.is_some()).map(|i| i.size.bytes).collect();
        if !alone.is_empty() {
            rows.push((View::LeftAlone, "Left alone", alone.iter().sum(), 14.0));
        }
        if let Some((_, bytes)) = self.old_simulators {
            rows.push((View::Simulators, "Old simulators", bytes, if alone.is_empty() { 14.0 } else { 0.0 }));
        }
        let unreadable = self.progress.unreadable.load(Ordering::Relaxed);
        let warning = if self.scan.is_some() {
            None
        } else if self.stopped_early {
            Some("Stopped early".to_string())
        } else {
            (unreadable > 0).then(|| format!("{} not readable", plural(unreadable, "folder")))
        };
        let warning = self.problem.clone().or(warning);
        let high = warning.as_ref().map_or(0.0, |w| ui.painter().layout(w.clone(), regular(13.0), l.pink, SIDE - 34.0).size().y + 6.0);
        let foot = Rect::from_min_max(Pos2::new(all.left() + 10.0, all.bottom() - 58.0 - high), all.max);
        let room = foot.top() - ui.cursor().top() - 12.0;
        egui::ScrollArea::vertical().max_height(room).auto_shrink(false).show(ui, |ui| {
            for (view, name, bytes, gap) in rows {
                ui.add_space(gap);
                let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                let chosen = self.view == view;
                let size = human(bytes);
                hit.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::RadioButton, true, chosen, format!("{name}, {size}")));
                if chosen || hit.hovered() {
                    ui.painter().rect_filled(r, 8.0, if chosen { l.chosen } else { l.fill });
                }
                if hit.has_focus() {
                    ui.painter().rect_stroke(r, 8.0, Stroke::new(2.0, l.blue), StrokeKind::Inside);
                }
                let sized = ui.painter().text(r.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, size, regular(13.0), if chosen { l.ink } else { l.soft });
                line(ui, r.left() + 10.0, r.center().y, sized.left() - r.left() - 18.0, name, if chosen { medium(15.0) } else { regular(15.0) }, l.ink);
                if hit.clicked() {
                    self.view = view;
                }
            }
        });
        let place = if self.sample.is_some() { "Sample projects".to_string() } else { self.root.as_deref().map_or(String::new(), |r| self.tilde(r)) };
        let (mut change, mut again, mut stop) = (false, false, false);
        ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 4.0);
            if let Some(w) = warning {
                ui.label(text(w, regular(13.0), l.pink));
            }
            ui.add(egui::Label::new(text(place, regular(14.0), l.soft)).truncate());
            ui.horizontal(|ui| {
                if self.scan.is_some() {
                    stop = link(ui, "Stop", 14.0).clicked();
                } else {
                    change = link(ui, "Change", 14.0).clicked();
                    again = link(ui, "Scan again", 14.0).clicked();
                }
            });
        });
        if stop {
            self.progress.cancel.store(true, Ordering::Relaxed);
        }
        if self.moving.is_none() && change {
            self.choose();
        } else if self.moving.is_none() && again {
            if let Some(root) = self.root.clone() {
                self.start(root);
            }
        }
    }

    /// The number, what it means, and what to do about it. Always in view.
    fn header(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 76.0), Sense::hover());
        let n = self.picked_here().len();
        let size = self.total();
        let (number, words) = match self.view {
            View::LeftAlone => {
                let locked = || self.items.iter().filter(|i| i.locked.is_some());
                (human(locked().map(|i| i.size.bytes).sum()), "stays where it is, because it may hold your own work".to_string())
            }
            View::Simulators => {
                let (n, bytes) = self.old_simulators.unwrap_or_default();
                (human(bytes), format!("in {} for iOS versions you no longer have", plural(n, "simulator")))
            }
            _ if self.moving.is_some() => {
                let done = self.outcome.moved.len() + self.outcome.refused.len() + 1;
                (human(self.moving_total.1), format!("Moving {} of {}", done.min(self.moving_total.0), self.moving_total.0))
            }
            _ => {
                let words = if self.scan.is_some() {
                    format!("so far, {} searched", plural(self.progress.folders.load(Ordering::Relaxed), "folder"))
                } else if self.items.is_empty() {
                    "No build folders here".into()
                } else if n == 0 {
                    "Nothing selected".into()
                } else {
                    format!("in {}", plural(n, "folder"))
                };
                (human(size.freed()), words)
            }
        };
        let mut left = ui.new_child(egui::UiBuilder::new().id_salt("number").max_rect(area));
        left.spacing_mut().item_spacing.y = 0.0;
        left.label(text(number, semibold(44.0), l.ink));
        left.label(text(words, regular(15.0), l.soft));
        if self.items.is_empty() || matches!(self.view, View::LeftAlone | View::Simulators) {
            return;
        }
        let right = Rect::from_min_size(Pos2::new(area.left(), area.top() + 8.0), vec2(area.width(), 44.0));
        let mut tools = ui.new_child(egui::UiBuilder::new().id_salt("tools").max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)));
        tools.spacing_mut().item_spacing.x = 10.0;
        let ready = n > 0 && self.scan.is_none() && self.moving.is_none();
        if button(&mut tools, &format!("Move to {BIN}"), l.button, ready).clicked() {
            self.confirm = true;
            self.xcode_open = self.sample.is_none() && xcode_is_open();
            if self.sample.is_none() && self.way_back.is_none() && self.rehearsal.is_none() {
                let (tx, rx) = channel();
                let home = self.home.clone();
                self.rehearsal = Some(rx);
                std::thread::spawn(move || tx.send(rehearse(home.as_deref())));
            }
        }
        let days = self.age_menu(&mut tools);
        if let Some(days) = days.filter(|_| self.moving.is_none()) {
            self.preselect(days);
        }
    }

    fn age_menu(&self, ui: &mut Ui) -> Option<u64> {
        let l = look(ui);
        let now = AGES.iter().find(|a| a.0 == self.min_days).map_or("", |a| a.1);
        let words = ui.painter().layout_no_wrap(now.into(), medium(15.0), l.ink);
        let (r, hit) = ui.allocate_exact_size(vec2(words.size().x + 48.0, 40.0), Sense::click());
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ComboBox, true, now));
        ui.painter().rect_filled(r, 20.0, if hit.hovered() { l.chosen } else { l.fill });
        if hit.has_focus() {
            ui.painter().rect_stroke(r, 20.0, Stroke::new(2.0, l.blue), StrokeKind::Inside);
        }
        ui.painter().galley(Pos2::new(r.left() + 18.0, r.center().y - words.size().y / 2.0), words, l.ink);
        arrow(ui, Pos2::new(r.right() - 20.0, r.center().y + 0.5), false, l.soft);
        let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand);
        let shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if ui.visuals().dark_mode { 90 } else { 26 }) };
        let frame = Frame::new().fill(l.page).stroke(Stroke::new(0.5, l.rim)).corner_radius(14).inner_margin(Margin::same(6)).shadow(shadow);
        let mut chosen = None;
        egui::Popup::menu(&hit).gap(6.0).frame(frame).show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (days, name) in AGES {
                let (r, item) = ui.allocate_exact_size(vec2(224.0, 34.0), Sense::click());
                item.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::RadioButton, true, days == self.min_days, name));
                if item.hovered() || item.has_focus() {
                    ui.painter().rect_filled(r, 9.0, l.chosen);
                }
                line(ui, r.left() + 12.0, r.center().y, 180.0, name, regular(15.0), l.ink);
                if days == self.min_days {
                    let c = Pos2::new(r.right() - 18.0, r.center().y);
                    ui.painter().line(vec![c + vec2(-4.6, 0.4), c + vec2(-1.4, 3.6), c + vec2(4.8, -3.4)], Stroke::new(2.0, l.blue));
                }
                if item.clicked() {
                    chosen = Some(days);
                }
            }
        });
        chosen
    }

    /// Where the columns end, from the right edge: age, the bar and the size.
    fn list(&mut self, ui: &mut Ui, now: SystemTime) {
        let l = look(ui);
        let rows = self.rows(now);
        if rows.is_empty() {
            return;
        }
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let columns = Columns::of(head, self.view == View::LeftAlone);
        for (order, name, x, right) in [(Order::Name, "Name", columns.name, false), (Order::Age, "Untouched", columns.age, true), (Order::Size, "Size", columns.size, true)] {
            let active = self.order == order;
            let color = if active { l.ink } else { l.soft };
            let words = ui.painter().layout_no_wrap(name.into(), if active { medium(13.0) } else { regular(13.0) }, color);
            let w = words.size().x;
            let left = if right { x - w } else { x };
            let r = Rect::from_min_max(Pos2::new(left - 16.0, head.top()), Pos2::new(left + w + 4.0, head.bottom()));
            let hit = ui.interact(r, ui.scope_id().with(name), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, format!("Sort by {name}")));
            if hit.has_focus() {
                ui.painter().rect_stroke(r, 6.0, Stroke::new(2.0, l.blue), StrokeKind::Inside);
            }
            ui.painter().galley(Pos2::new(left, head.center().y - words.size().y / 2.0), words, color);
            if active {
                let at = if right { left - 9.0 } else { left + w + 10.0 };
                arrow(ui, Pos2::new(at, head.center().y + 0.5), self.ascending, l.soft);
            }
            if hit.clicked() {
                self.ascending = if active { !self.ascending } else { order == Order::Name };
                self.order = order;
            }
        }
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, l.line));
        let largest = rows.iter().map(|&n| self.items[n].size.bytes).max().unwrap_or(1).max(1);
        let mut toggled = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        // The scroll bar runs in the margin, beside the sizes.
        let area = ui.available_rect_before_wrap();
        let mut wide = ui.new_child(egui::UiBuilder::new().id_salt("rows").max_rect(area.with_max_x(area.right() + 26.0)));
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut wide, |ui| {
            ui.add_space(4.0);
            for &n in &rows {
                if self.row(ui, n, columns, largest, now) {
                    toggled = Some(self.items[n].path.clone());
                }
            }
            ui.add_space(if self.outcome.finished { 120.0 } else { 20.0 });
        });
        if let Some(p) = toggled.filter(|_| self.moving.is_none()) {
            if !self.picked.remove(&p) {
                self.picked.insert(p);
            }
        }
    }

    fn row(&self, ui: &mut Ui, n: usize, columns: Columns, largest: u64, now: SystemTime) -> bool {
        let (l, i) = (look(ui), &self.items[n]);
        let (picked, locked) = (self.picked.contains(&i.path), i.locked.is_some());
        let (_, r) = ui.allocate_space(vec2(columns.size - ui.max_rect().left(), 42.0));
        let response = ui.interact(r, ui.scope_id().with(&i.path), if locked { Sense::hover() } else { Sense::click() });
        let (size, days) = (human(i.size.bytes), if i.orphan { "Project gone".to_string() } else { age(i.days(now)) });
        let (name, note) = (i.project_name(), i.locked.or(i.caution.as_deref()));
        response.widget_info(|| {
            let words = format!("{name}, {}, {size}, {days}{}", i.found.kind.label(), note.map_or(String::new(), |w| format!(". {w}")));
            egui::WidgetInfo::selected(egui::accesskit::Role::CheckBox, !locked, picked, words)
        });
        if response.gained_focus() {
            ui.scroll_to_rect(r.expand2(vec2(0.0, 60.0)), None);
        }
        if !ui.is_rect_visible(r) {
            return response.clicked();
        }
        let (p, y) = (ui.painter(), r.center().y);
        if response.hovered() || response.has_focus() {
            p.rect_filled(r.expand2(vec2(10.0, -1.0)), 10.0, l.fill);
        }
        if response.has_focus() {
            p.rect_stroke(r.expand2(vec2(10.0, -1.0)), 10.0, Stroke::new(2.0, l.blue), StrokeKind::Inside);
        }
        if !locked {
            let c = Pos2::new(r.left() + 10.0, y);
            if picked {
                p.circle_filled(c, 9.5, l.button);
                p.line(vec![c + vec2(-4.0, 0.3), c + vec2(-1.2, 3.1), c + vec2(4.2, -3.0)], Stroke::new(1.8, Color32::WHITE));
            } else {
                p.circle_stroke(c, 8.75, Stroke::new(1.5, l.soft.gamma_multiply(0.7)));
            }
        }
        line(ui, columns.name, y, columns.detail - columns.name - 14.0, name, regular(15.0), l.ink);
        let (room, font) = (columns.age - 104.0 - columns.detail, regular(13.0));
        let detail = match note {
            Some(w) => w.split_inclusive(". ").next().unwrap_or(w).trim_end_matches(['.', ' ']).to_string(),
            None => end_of_path(ui, self.relative(&i.path).replace("~/Library/Developer/", ""), &font, room),
        };
        line(ui, columns.detail, y, room, detail, font, if i.caution.is_some() && !locked { l.pink } else { l.soft });
        p.text(Pos2::new(columns.age, y), Align2::RIGHT_CENTER, days, regular(14.0), l.soft);
        let bar = Rect::from_min_size(Pos2::new(columns.bar, y - 2.5), vec2((BAR * i.size.bytes as f32 / largest as f32).max(5.0), 5.0));
        p.rect_filled(bar, 2.5, if picked { l.blue } else { l.bar });
        p.text(Pos2::new(columns.size, y), Align2::RIGHT_CENTER, size, medium(15.0), l.ink);
        let response = response.on_hover_ui(|ui| {
            ui.set_max_width(420.0);
            ui.label(text(self.tilde(&i.path), regular(14.0), l.ink));
            ui.label(text(format!("{}. To make it again: {}", i.found.kind.label(), i.found.kind.rebuild()), regular(14.0), l.soft));
            if let Some(why) = note {
                ui.label(text(why, regular(14.0), l.pink));
            }
            if i.size.linked_elsewhere > 0 {
                ui.label(text(format!("{} is shared with other folders and stays on disk.", human(i.size.linked_elsewhere)), regular(14.0), l.soft));
            }
        });
        !locked && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn simulator_note(&mut self, ui: &mut Ui) {
        let l = look(ui);
        ui.add_space(8.0);
        ui.label(text("Only Xcode can remove these cleanly, and it deletes them for good. If you just updated Xcode, open it once first, or it may count simulators you still use. Then run this in Terminal:", regular(15.0), l.ink));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_exact_size(vec2(0.0, 40.0), Sense::hover());
            ui.label(text(SIMULATOR_COMMAND, FontId::monospace(15.0), l.ink));
            ui.add_space(14.0);
            let time = ui.input(|i| i.time);
            let fresh = self.copied.is_some_and(|t| time - t < 1.6);
            if button(ui, if fresh { "Copied" } else { "Copy" }, l.fill, true).clicked() {
                ui.ctx().copy_text(SIMULATOR_COMMAND.to_string());
                self.copied = Some(time);
                ui.ctx().request_repaint_after(Duration::from_millis(1700));
            }
        });
    }

    /// What the last move did, and the way back. Floats over the list.
    fn result(&mut self, ctx: &egui::Context) {
        let freed = combined(self.outcome.moved.iter().map(|m| &m.0)).freed();
        let moved = !self.outcome.moved.is_empty();
        let (mut open, mut back, mut done) = (false, false, false);
        egui::Area::new(egui::Id::unique("result")).anchor(Align2::CENTER_BOTTOM, vec2(SIDE / 2.0, -20.0)).show(ctx, |ui| {
            let l = look(ui);
            let shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if ui.visuals().dark_mode { 100 } else { 30 }) };
            Frame::new().fill(l.glass).stroke(Stroke::new(0.5, l.rim)).corner_radius(24).inner_margin(Margin { left: 22, right: 12, top: 12, bottom: 12 }).shadow(shadow).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.vertical(|ui| {
                        ui.set_max_width(290.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(text(if moved { format!("{} moved to the {BIN}", human(freed)) } else { "Nothing moved".into() }, medium(15.0), l.ink));
                        if moved {
                            ui.label(text("Empty it to get the space back.", regular(14.0), l.soft));
                        }
                        let mut reasons: BTreeMap<&str, Vec<&Path>> = BTreeMap::new();
                        for (p, why) in &self.outcome.refused {
                            reasons.entry(why).or_default().push(p);
                        }
                        for (why, paths) in reasons {
                            let who = if let [one] = paths[..] { self.relative(one) } else { plural(paths.len(), "folder") };
                            let what = if why == LOST { format!("{who}: {why}") } else { format!("{who} stayed. {why}") };
                            ui.label(text(what, regular(14.0), l.pink));
                        }
                    });
                    ui.add_space(8.0);
                    if moved {
                        back = (self.sample.is_some() || self.way_back != Some(WayBack::ByHand)) && button(ui, "Put back", l.chosen, true).clicked();
                        open = self.sample.is_none() && button(ui, &format!("Open {BIN}"), l.chosen, true).clicked();
                    }
                    done = button(ui, "Done", l.chosen, true).clicked();
                });
            });
        });
        if open {
            open_bin();
        }
        if back {
            self.put_all_back();
        }
        if done {
            self.outcome = Outcome::default();
        }
    }

    fn confirm_box(&mut self, ctx: &egui::Context, now: SystemTime) {
        let (size, here) = (self.total(), self.picked_here());
        let n = here.len();
        let picked: Vec<&Item> = self.items.iter().filter(|i| here.contains(&i.path)).collect();
        let names = |it: Vec<&&Item>| {
            let mut v: Vec<String> = it.iter().map(|i| i.project_name()).collect();
            v.dedup();
            let more = v.len().saturating_sub(3);
            format!("{}{}", v[..v.len().min(3)].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })
        };
        let mut careful: BTreeMap<&str, Vec<&&Item>> = BTreeMap::new();
        for i in &picked {
            if let Some(why) = i.caution.as_deref() {
                careful.entry(why).or_default().push(i);
            }
        }
        let recent: Vec<&&Item> = picked.iter().filter(|i| !i.orphan && i.days(now).is_none_or(|d| d < 14)).collect();
        let xcode = picked.iter().any(|i| matches!(i.found.kind, Kind::Xcode | Kind::Device));
        let mut go = false;
        let l = if ctx.theme() == egui::Theme::Dark { &DARK } else { &LIGHT };
        let frame = Frame::new().fill(l.page).stroke(Stroke::new(0.5, l.rim)).corner_radius(20).inner_margin(Margin::same(24));
        let modal = egui::Modal::new(egui::Id::unique("confirm")).frame(frame).backdrop_color(Color32::from_black_alpha(70)).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(text(format!("Move {} to the {BIN}?", plural(n, "folder")), semibold(21.0), l.ink));
            let way = if self.sample.is_some() { Some(WayBack::Yes) } else { self.way_back };
            let promise = match way {
                None if cfg!(target_os = "macos") => "Checking the Trash. macOS may ask about Finder, which can put folders back.",
                None => "Checking the Trash.",
                Some(WayBack::Yes) => "You can put everything back.",
                Some(WayBack::ByHand) => "To put them back, drag them out of the Trash.",
                Some(WayBack::NoTrash) => "The Trash does not work here, so nothing can be moved.",
            };
            ui.label(text(format!("{}. {}", human(size.freed()), promise.replace("Trash", BIN)), regular(15.0), if way == Some(WayBack::NoTrash) { l.pink } else { l.soft }));
            if size.linked_elsewhere > 0 {
                ui.label(text(format!("{} more is shared with other folders and stays on disk.", human(size.linked_elsewhere)), regular(15.0), l.soft));
            }
            if xcode && self.xcode_open {
                ui.label(text("Xcode is open, so its folders will stay. Quit it first to move them too.", regular(15.0), l.pink));
            }
            if !recent.is_empty() {
                ui.label(text(format!("Changed in the last two weeks: {}.", names(recent)), regular(15.0), l.pink));
            }
            for (why, items) in careful {
                ui.label(text(format!("{}: {why}", names(items)), regular(15.0), l.pink));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                go = button(ui, &format!("Move to {BIN}"), l.button, matches!(way, Some(WayBack::Yes | WayBack::ByHand))).clicked();
                go || button(ui, "Cancel", l.fill, true).clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.confirm = false;
        }
        if go {
            self.move_picked();
        }
    }
}

/// Where the columns of the list are.
#[derive(Clone, Copy)]
struct Columns {
    name: f32,
    detail: f32,
    age: f32,
    bar: f32,
    size: f32,
}
const BAR: f32 = 64.0;
impl Columns {
    fn of(r: Rect, locked: bool) -> Columns {
        let name = r.left() + if locked { 0.0 } else { 32.0 };
        let (size, bar) = (r.right(), r.right() - 78.0 - BAR);
        Columns { name, detail: name + ((r.width() - 260.0) * 0.4).min(230.0), age: bar - 22.0, bar, size }
    }
}

/// A button as wide as the column it is in.
fn wide_button(ui: &mut Ui, words: &str, strong: bool) -> egui::Response {
    let l = look(ui);
    let (fill, ink) = if strong { (l.button, Color32::WHITE) } else { (l.fill, l.ink) };
    let b = egui::Button::new(text(words, medium(15.0), ink)).fill(fill).stroke(Stroke::NONE).corner_radius(20).min_size(vec2(280.0, 40.0));
    ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn open_bin() {
    let (program, place) = if cfg!(target_os = "macos") {
        ("open", home().map_or_else(|| "/".into(), |h| h.join(".Trash").into_os_string()))
    } else if cfg!(windows) {
        ("explorer", "shell:RecycleBinFolder".into())
    } else {
        ("xdg-open", "trash:///".into())
    };
    let _ = std::process::Command::new(program).arg(place).spawn();
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _f: &mut eframe::Frame) {
        let (now, ctx) = (SystemTime::now(), ui.ctx().clone());
        self.receive(&ctx);
        let l = look(ui);
        let page = Frame::new().fill(l.page);
        if self.root.is_none() {
            egui::CentralPanel::default().frame(page).show(ui, |ui| self.welcome(ui));
            return;
        }
        let side = Frame::new().fill(l.side).inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 14 });
        egui::Panel::left("side").exact_size(SIDE).resizable(false).show_separator_line(false).frame(side).show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default().frame(page.inner_margin(Margin { left: 30, right: 30, top: 0, bottom: 0 })).show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().vline(r.left() - 30.0, r.y_range(), Stroke::new(1.0, l.line));
            ui.add_space(TOP + 4.0);
            self.header(ui);
            ui.add_space(22.0);
            if self.view == View::Simulators {
                self.simulator_note(ui);
            } else {
                self.list(ui, now);
            }
        });
        if self.outcome.finished {
            self.result(&ctx);
        }
        if self.confirm {
            self.confirm_box(&ctx, now);
        }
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

fn theme(ctx: &egui::Context) {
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

fn main() -> eframe::Result {
    let arg = std::env::args_os().nth(1);
    let sample = arg.as_ref().is_some_and(|a| a == "--demo").then(demo::Demo::create).and_then(Result::ok);
    let folder = arg.filter(|a| a != "--demo");
    let viewport = egui::ViewportBuilder::default().with_inner_size([980.0, 680.0]).with_min_inner_size([860.0, 480.0]);
    #[cfg(target_os = "macos")]
    let viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions { viewport: viewport.with_icon(icon), ..Default::default() };
    let opened = eframe::run_native(
        "Cleansweep",
        options,
        Box::new(|cc| {
            theme(&cc.egui_ctx);
            let quiet = sample.is_some();
            let icon = eframe::icon_data::from_png_bytes(include_bytes!("../icon.png"))?;
            let picture = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
            let mut app = App::new(sample, cc.egui_ctx.load_texture("icon", picture, egui::TextureOptions::LINEAR));
            match folder {
                Some(arg) => match std::fs::canonicalize(&arg) {
                    Ok(root) if root.is_dir() => app.start(root),
                    _ => app.problem = Some(format!("Could not open {}. Choose a folder instead.", Path::new(&arg).display())),
                },
                None if !quiet => {
                    if let Some(root) = remembered() {
                        app.start(root);
                    }
                }
                None => {}
            }
            Ok(Box::new(app))
        }),
    );
    // Without this, a double click would do nothing at all.
    if let Err(e) = &opened {
        let words = format!("The window could not be opened. Nothing was searched or moved.\n\n{e}");
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Cleansweep").set_description(words).show();
    }
    opened
}
