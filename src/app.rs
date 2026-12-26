//! What the window shows, and what its buttons do.

use crate::{demo, kind::*, look::*, safe::*, scan::*, size::*, system::*, trash::*};
use eframe::egui::{self, vec2, Align2, Color32, CursorIcon, FontId, Frame, Margin, Pos2, Rect, Sense, Stroke, Ui};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const BIN: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };
const SIDE: f32 = 224.0;
/// The Mac's window buttons lie on top of the sidebar.
const TOP: f32 = if cfg!(target_os = "macos") { 40.0 } else { 20.0 };
const AGES: [(u64, &str); 4] = [(30, "Untouched for 1 month"), (90, "Untouched for 3 months"), (180, "Untouched for 6 months"), (0, "Any age")];

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}
pub fn age(days: Option<u64>) -> String {
    match days {
        None => "No date".into(),
        Some(0) => "Today".into(),
        Some(d) if d < 60 => plural(d as usize, "day"),
        Some(d) if d < 365 => plural((d as usize / 30).min(11), "month"),
        Some(d) => plural(d as usize / 365, "year"),
    }
}

/// Does `work` beside the window, which reads the answers when they come.
fn aside<T: Send + 'static>(work: impl FnOnce(Sender<T>) + Send + 'static) -> Option<Receiver<T>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || work(tx));
    Some(rx)
}
fn answer<T>(from: &Option<Receiver<T>>) -> Option<T> {
    from.as_ref().and_then(|rx| rx.try_recv().ok())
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
    moved: Vec<(Arc<Item>, Option<PathBuf>)>,
    refused: Vec<(PathBuf, String)>,
    finished: bool,
}

pub struct App {
    root: Option<PathBuf>,
    sample: Option<demo::Demo>,
    home: Option<PathBuf>,
    items: Vec<Arc<Item>>,
    picked: HashSet<PathBuf>,
    /// The picked folders in view and what they come to, as last added up.
    total: (Vec<Arc<Item>>, Size),
    progress: Arc<Progress>,
    scan: Option<Receiver<Event>>,
    stopped_early: bool,
    moving: Option<Receiver<Moved>>,
    /// How many folders the move started with, and their size.
    moving_total: (usize, u64),
    outcome: Outcome,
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
    pub problem: Option<String>,
    simulators: Option<Receiver<Option<(usize, u64)>>>,
    old_simulators: Option<(usize, u64)>,
    copied: Option<f64>,
}

impl App {
    pub fn new(icon: egui::TextureHandle) -> App {
        App {
            root: None,
            sample: None,
            home: home(),
            items: vec![],
            picked: HashSet::new(),
            total: Default::default(),
            progress: Arc::default(),
            scan: None,
            stopped_early: false,
            moving: None,
            moving_total: (0, 0),
            outcome: Outcome::default(),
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
        }
    }

    pub fn open_sample(&mut self) {
        match demo::Demo::create() {
            Ok(d) => {
                let root = d.root.clone();
                self.sample = Some(d);
                self.start(root);
            }
            Err(e) => self.problem = Some(format!("Could not make the samples: {e}")),
        }
    }

    pub fn start(&mut self, root: PathBuf) {
        let sample = self.sample.take_if(|s| s.root == root);
        let no = if sample.is_some() {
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
        self.sample = sample;
        self.root = Some(root.clone());
        let (places, progress, home) = (self.places(), self.progress.clone(), self.home.clone());
        if self.sample.is_none() {
            remember(&root);
            let home = home.clone();
            self.simulators = aside(move |tx| _ = tx.send(old_simulators(home.as_deref())));
        }
        self.scan = aside(move |tx| scan(&root, &places, home, OnceLock::new(), progress, tx));
    }
    /// What is searched beside the chosen folder.
    fn places(&self) -> Vec<PathBuf> {
        if self.sample.is_some() { vec![] } else { xcode_places(self.home.as_deref()) }
    }

    fn open(&mut self, p: &Path) {
        match std::fs::canonicalize(p) {
            Ok(p) => self.start(p),
            Err(e) => self.problem = Some(format!("Could not open {}: {e}", p.display())),
        }
    }
    fn choose(&mut self) {
        if let Some(p) = rfd::FileDialog::new().set_title("Choose the folder that holds your projects").pick_folder() {
            self.open(&p);
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let now = SystemTime::now();
        while let Some(e) = answer(&self.scan) {
            match e {
                Event::Found(i) => {
                    if i.is_easy(self.min_days, now) {
                        self.picked.insert(i.path.clone());
                    }
                    self.items.push(i);
                }
                Event::Done { cancelled } => {
                    self.stopped_early = cancelled;
                    self.scan = None;
                }
            }
        }
        if let Some(found) = answer(&self.simulators) {
            self.old_simulators = found;
            self.simulators = None;
        }
        while let Some(e) = answer(&self.moving) {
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
        if let Some(way) = answer(&self.rehearsal) {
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
        let (picked, size) = self.total().clone();
        let (home, places, sample) = (self.home.clone(), self.places(), self.sample.as_ref().map(|s| s.root.clone()));
        self.moving_total = (picked.len(), size.freed());
        self.outcome = Outcome::default();
        self.moving = aside(move |tx| {
            let look = || (Instant::now(), Uses::now(home.as_deref()));
            let mut uses = look();
            for i in picked {
                if sample.is_none() && uses.0.elapsed() > Duration::from_secs(3) {
                    uses = look();
                }
                let ready = check_before_move(&i, &root, &places, home.as_deref(), sample.is_none().then_some(&uses.1));
                let result = ready.and_then(|()| match &sample {
                    Some(root) => demo::move_to_sample_bin(root, &i.path).map(Some),
                    None => to_bin(&i.path),
                });
                let lost = result.as_ref().is_err_and(|e| e == LOST);
                let _ = tx.send(Moved::One(i.path.clone(), result));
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

    fn shows(&self, i: &Item) -> bool {
        match self.view {
            View::All => i.locked.is_none(),
            View::Only(kind) => i.locked.is_none() && i.found.kind == kind,
            View::LeftAlone => i.locked.is_some(),
            View::Simulators => false,
        }
    }
    /// The rows of the view, in the chosen order.
    fn rows(&self, now: SystemTime) -> Vec<Arc<Item>> {
        let mut rows: Vec<_> = self.items.iter().filter(|i| self.shows(i)).cloned().collect();
        rows.sort_by(|a, b| {
            let order = match self.order {
                Order::Name => a.project_name().to_lowercase().cmp(&b.project_name().to_lowercase()),
                Order::Age => a.days(now).cmp(&b.days(now)),
                Order::Size => a.size.bytes.cmp(&b.size.bytes),
            };
            (if self.ascending { order } else { order.reverse() }).then_with(|| a.path.cmp(&b.path))
        });
        rows
    }
    /// What is ticked in the view, and what it comes to. The number and the button are about this and nothing else.
    fn total(&mut self) -> &(Vec<Arc<Item>>, Size) {
        let here = || self.items.iter().filter(|i| self.picked.contains(&i.path) && self.shows(i));
        if !here().map(Arc::as_ptr).eq(self.total.0.iter().map(Arc::as_ptr)) {
            self.total = (here().cloned().collect(), combined(here()));
        }
        &self.total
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
            ui.label(text(format!("Cleansweep finds the build folders in them and moves the old ones to the {BIN}."), regular(15.0), l.soft).line_height(Some(22.0)));
            if let Some(p) = &self.problem {
                say(ui, p, 15.0, l.pink);
            }
            ui.add_space(14.0);
            let mut wide = |words: &str, strong| button(ui, words, if strong { l.button } else { l.fill }, 280.0, true).clicked();
            for (n, p) in likely.iter().enumerate() {
                if wide(&self.tilde(p), n == 0) {
                    open = Some(p.clone());
                }
            }
            choose = wide(if likely.is_empty() { "Choose folder" } else { "Choose another folder" }, likely.is_empty());
            ui.add_space(8.0);
            samples = link(ui, "Try with samples", 15.0).clicked();
        });
        if let Some(p) = open {
            self.open(&p);
        } else if choose {
            self.choose();
        } else if samples {
            self.open_sample();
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
        if matches!(self.view, View::Only(k) if !kinds.contains_key(&k)) {
            self.view = View::All;
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        // Each row with the space above it.
        let mut rows = vec![(View::All, "All builds", kinds.iter().map(|k| k.1).sum::<u64>(), 0.0)];
        rows.extend(kinds.iter().enumerate().map(|(n, &(k, bytes))| (View::Only(k), k.label(), bytes, if n == 0 { 14.0 } else { 0.0 })));
        let alone = self.items.iter().any(|i| i.locked.is_some());
        if alone {
            rows.push((View::LeftAlone, "Left alone", self.left_alone(), 14.0));
        }
        if let Some((_, bytes)) = self.old_simulators {
            rows.push((View::Simulators, "Old simulators", bytes, if alone { 0.0 } else { 14.0 }));
        }
        let unreadable = self.progress.unreadable.load(Ordering::Relaxed);
        let warning = match &self.problem {
            Some(p) => Some(p.clone()),
            None if self.scan.is_some() => None,
            None if self.stopped_early => Some("Stopped early".to_string()),
            None => (unreadable > 0).then(|| format!("{} not readable", plural(unreadable, "folder"))),
        };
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
                ring(ui, &hit, r, 8.0);
                let sized = ui.painter().text(r.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, size, regular(13.0), if chosen { l.ink } else { l.soft });
                line(ui, r.left() + 10.0, r.center().y, sized.left() - r.left() - 18.0, name, if chosen { medium(15.0) } else { regular(15.0) }, l.ink);
                if hit.clicked() {
                    self.view = view;
                }
            }
        });
        let place = if self.sample.is_some() { "Sample projects".to_string() } else { self.root.as_deref().map_or(String::new(), |r| self.tilde(r)) };
        let (mut change, mut again) = (false, false);
        ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 4.0);
            if let Some(w) = warning {
                say(ui, w, 13.0, l.pink);
            }
            ui.add(egui::Label::new(text(place, regular(14.0), l.soft)).truncate());
            ui.horizontal(|ui| {
                if self.scan.is_none() {
                    change = link(ui, "Change", 14.0).clicked();
                    again = link(ui, "Scan again", 14.0).clicked();
                } else if link(ui, "Stop", 14.0).clicked() {
                    self.progress.cancel.store(true, Ordering::Relaxed);
                }
            });
        });
        if self.moving.is_none() && change {
            self.choose();
        } else if let Some(root) = self.root.clone().filter(|_| self.moving.is_none() && again) {
            self.start(root);
        }
    }
    fn left_alone(&self) -> u64 {
        self.items.iter().filter(|i| i.locked.is_some()).map(|i| i.size.bytes).sum()
    }

    /// The number, what it means, and what to do about it. Always in view.
    fn header(&mut self, ui: &mut Ui) {
        let l = look(ui);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 76.0), Sense::hover());
        let (picked, size) = self.total();
        let (n, freed) = (picked.len(), size.freed());
        let (bytes, words) = match self.view {
            View::LeftAlone => (self.left_alone(), "stays where it is, because it may hold your own work".to_string()),
            View::Simulators => {
                let (n, bytes) = self.old_simulators.unwrap_or_default();
                (bytes, format!("in {} for iOS versions you no longer have", plural(n, "simulator")))
            }
            _ if self.moving.is_some() => {
                let done = self.outcome.moved.len() + self.outcome.refused.len() + 1;
                (self.moving_total.1, format!("Moving {} of {}", done.min(self.moving_total.0), self.moving_total.0))
            }
            _ if self.scan.is_some() => (freed, format!("so far, {} searched", plural(self.progress.folders.load(Ordering::Relaxed), "folder"))),
            _ if self.items.is_empty() => (freed, "No build folders here".into()),
            _ if n == 0 => (freed, "Nothing selected".into()),
            _ => (freed, format!("in {}", plural(n, "folder"))),
        };
        let mut left = ui.new_child(egui::UiBuilder::new().id_salt("number").max_rect(area));
        left.spacing_mut().item_spacing.y = 0.0;
        left.label(text(human(bytes), semibold(44.0), l.ink));
        say(&mut left, words, 15.0, l.soft);
        if self.items.is_empty() || matches!(self.view, View::LeftAlone | View::Simulators) {
            return;
        }
        let right = Rect::from_min_size(Pos2::new(area.left(), area.top() + 8.0), vec2(area.width(), 44.0));
        let mut tools = ui.new_child(egui::UiBuilder::new().id_salt("tools").max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)));
        tools.spacing_mut().item_spacing.x = 10.0;
        let ready = n > 0 && self.scan.is_none() && self.moving.is_none();
        if button(&mut tools, &format!("Move to {BIN}"), l.button, 72.0, ready).clicked() {
            self.confirm = true;
            self.xcode_open = self.sample.is_none() && xcode_is_open();
            if self.sample.is_none() && self.way_back.is_none() && self.rehearsal.is_none() {
                let home = self.home.clone();
                self.rehearsal = aside(move |tx| _ = tx.send(rehearse(home.as_deref())));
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
        ring(ui, &hit, r, 20.0);
        ui.painter().galley(Pos2::new(r.left() + 18.0, r.center().y - words.size().y / 2.0), words, l.ink);
        arrow(ui, Pos2::new(r.right() - 20.0, r.center().y + 0.5), false, l.soft);
        let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
        let frame = sheet(l, l.page, 14, Margin::same(6)).shadow(shadow(ui, 6, 26, 90));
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
                    tick(ui, Pos2::new(r.right() - 18.0, r.center().y), 2.0, [(-4.6, 0.4), (-1.4, 3.6), (4.8, -3.4)], l.blue);
                }
                if item.clicked() {
                    chosen = Some(days);
                }
            }
        });
        chosen
    }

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
            let hit = ui.interact(r, ui.scope_id().with(name), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, format!("Sort by {name}")));
            ring(ui, &hit, r, 6.0);
            ui.painter().galley(Pos2::new(left, head.center().y - words.size().y / 2.0), words, color);
            if active {
                arrow(ui, Pos2::new(if right { left - 9.0 } else { left + w + 10.0 }, head.center().y + 0.5), self.ascending, l.soft);
            }
            if hit.clicked() {
                self.ascending = if active { !self.ascending } else { order == Order::Name };
                self.order = order;
            }
        }
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, l.line));
        let largest = rows.iter().map(|i| i.size.bytes).max().unwrap_or(1).max(1);
        let mut toggled = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        // The scroll bar runs in the margin, beside the sizes.
        let area = ui.available_rect_before_wrap();
        let mut wide = ui.new_child(egui::UiBuilder::new().id_salt("rows").max_rect(area.with_max_x(area.right() + 26.0)));
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut wide, |ui| {
            ui.add_space(4.0);
            for i in &rows {
                if self.row(ui, i, columns, largest, now) {
                    toggled = Some(i.path.clone());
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

    /// Draws one folder. The answer is whether it was clicked.
    fn row(&self, ui: &mut Ui, i: &Item, columns: Columns, largest: u64, now: SystemTime) -> bool {
        let l = look(ui);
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
        let (p, y, around) = (ui.painter(), r.center().y, r.expand2(vec2(10.0, -1.0)));
        if response.hovered() || response.has_focus() {
            p.rect_filled(around, 10.0, l.fill);
        }
        ring(ui, &response, around, 10.0);
        let c = Pos2::new(r.left() + 10.0, y);
        if picked && !locked {
            p.circle_filled(c, 9.5, l.button);
            tick(ui, c, 1.8, [(-4.0, 0.3), (-1.2, 3.1), (4.2, -3.0)], Color32::WHITE);
        } else if !locked {
            p.circle_stroke(c, 8.75, Stroke::new(1.5, l.soft.gamma_multiply(0.7)));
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
            say(ui, self.tilde(&i.path), 14.0, l.ink);
            say(ui, format!("{}. To make it again: {}", i.found.kind.label(), i.found.kind.rebuild()), 14.0, l.soft);
            if let Some(why) = note {
                say(ui, why, 14.0, l.pink);
            }
            if i.size.linked_elsewhere > 0 {
                say(ui, format!("{} is shared with other folders and stays on disk.", human(i.size.linked_elsewhere)), 14.0, l.soft);
            }
        });
        !locked && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    fn simulator_note(&mut self, ui: &mut Ui) {
        let l = look(ui);
        ui.add_space(8.0);
        say(ui, "Only Xcode can remove these cleanly, and it deletes them for good. If you just updated Xcode, open it once first, or it may count simulators you still use. Then run this in Terminal:", 15.0, l.ink);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_exact_size(vec2(0.0, 40.0), Sense::hover());
            ui.label(text(SIMULATOR_COMMAND, FontId::monospace(15.0), l.ink));
            ui.add_space(14.0);
            let time = ui.input(|i| i.time);
            let fresh = self.copied.is_some_and(|t| time - t < 1.6);
            if button(ui, if fresh { "Copied" } else { "Copy" }, l.fill, 72.0, true).clicked() {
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
        let (mut back, mut done) = (false, false);
        egui::Area::new(egui::Id::unique("result")).anchor(Align2::CENTER_BOTTOM, vec2(SIDE / 2.0, -20.0)).show(ctx, |ui| {
            let l = look(ui);
            sheet(l, l.glass, 24, Margin { left: 22, right: 12, top: 12, bottom: 12 }).shadow(shadow(ui, 8, 30, 100)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.vertical(|ui| {
                        ui.set_max_width(290.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(text(if moved { format!("{} moved to the {BIN}", human(freed)) } else { "Nothing moved".into() }, medium(15.0), l.ink));
                        if moved {
                            say(ui, "Empty it to get the space back.", 14.0, l.soft);
                        }
                        let mut reasons: BTreeMap<&str, Vec<&Path>> = BTreeMap::new();
                        for (p, why) in &self.outcome.refused {
                            reasons.entry(why).or_default().push(p);
                        }
                        for (why, paths) in reasons {
                            let who = if let [one] = paths[..] { self.relative(one) } else { plural(paths.len(), "folder") };
                            say(ui, if why == LOST { format!("{who}: {why}") } else { format!("{who} stayed. {why}") }, 14.0, l.pink);
                        }
                    });
                    ui.add_space(8.0);
                    let mut small = |words: &str| button(ui, words, l.chosen, 72.0, true).clicked();
                    if moved {
                        back = (self.sample.is_some() || self.way_back != Some(WayBack::ByHand)) && small("Put back");
                        if self.sample.is_none() && small(&format!("Open {BIN}")) {
                            open_bin();
                        }
                    }
                    done = small("Done");
                });
            });
        });
        if back {
            self.put_all_back();
        }
        if done {
            self.outcome = Outcome::default();
        }
    }

    fn confirm_box(&mut self, ctx: &egui::Context, now: SystemTime) {
        let (picked, size) = self.total().clone();
        let names = |of: Vec<&Arc<Item>>| {
            let mut v: Vec<String> = of.iter().map(|i| i.project_name()).collect();
            v.dedup();
            let more = v.len().saturating_sub(3);
            format!("{}{}", v[..v.len().min(3)].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })
        };
        let mut careful: BTreeMap<&str, Vec<&Arc<Item>>> = BTreeMap::new();
        for i in &picked {
            if let Some(why) = i.caution.as_deref() {
                careful.entry(why).or_default().push(i);
            }
        }
        let recent: Vec<_> = picked.iter().filter(|i| !i.orphan && i.days(now).is_none_or(|d| d < 14)).collect();
        let way = if self.sample.is_some() { Some(WayBack::Yes) } else { self.way_back };
        let promise = match way {
            None if cfg!(target_os = "macos") => "Checking the Trash. macOS may ask about Finder, which can put folders back.".into(),
            None => format!("Checking the {BIN}."),
            Some(WayBack::Yes) => "You can put everything back.".into(),
            Some(WayBack::ByHand) => format!("To put them back, drag them out of the {BIN}."),
            Some(WayBack::NoTrash) => format!("The {BIN} does not work here, so nothing can be moved."),
        };
        let mut go = false;
        let l = if ctx.theme() == egui::Theme::Dark { &DARK } else { &LIGHT };
        let modal = egui::Modal::new(egui::Id::unique("confirm")).frame(sheet(l, l.page, 20, Margin::same(24))).backdrop_color(Color32::from_black_alpha(70)).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(text(format!("Move {} to the {BIN}?", plural(picked.len(), "folder")), semibold(21.0), l.ink));
            say(ui, format!("{}. {promise}", human(size.freed())), 15.0, if way == Some(WayBack::NoTrash) { l.pink } else { l.soft });
            if size.linked_elsewhere > 0 {
                say(ui, format!("{} more is shared with other folders and stays on disk.", human(size.linked_elsewhere)), 15.0, l.soft);
            }
            if self.xcode_open && picked.iter().any(|i| i.found.kind.of_xcode()) {
                say(ui, "Xcode is open, so its folders will stay. Quit it first to move them too.", 15.0, l.pink);
            }
            if !recent.is_empty() {
                say(ui, format!("Changed in the last two weeks: {}.", names(recent)), 15.0, l.pink);
            }
            for (why, items) in careful {
                say(ui, format!("{}: {why}", names(items)), 15.0, l.pink);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                go = button(ui, &format!("Move to {BIN}"), l.button, 72.0, matches!(way, Some(WayBack::Yes | WayBack::ByHand))).clicked();
                go || button(ui, "Cancel", l.fill, 72.0, true).clicked()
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

/// Where the columns of the list are: the two that begin with their text, then those that end with it.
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
