//! The search, and the last look before a move.

use crate::kind::*;
use crate::made::Judge;
use crate::safe::*;
use crate::size::*;
use crate::system::xcode_is_open;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

/// Everything known about a folder that speaks against moving it without a second look.
pub struct Doubts<'a> {
    pub found: &'a Match,
    pub path: &'a Path,
    pub size: Size,
    pub git: Git,
    pub uses: &'a Uses,
    pub home: Option<&'a Path>,
    /// A file inside that no build made.
    pub by_hand: Option<String>,
}

impl Doubts<'_> {
    /// The most serious doubt. A folder with one is listed, but never selected by the app itself.
    pub fn worst(&self) -> Option<String> {
        let by_hand = || self.by_hand.as_ref().map(|f| format!("Has {f}. No build made this. It may be yours."));
        self.about_use().map(str::to_string).or_else(by_hand).or_else(|| self.about_making_it_again().map(str::to_string))
    }

    fn about_use(&self) -> Option<&'static str> {
        use Kind::*;
        let (kind, project) = (self.found.kind, self.found.project.as_path());
        let hand_made = matches!(kind, Gradle | Flutter | Maven | DotNet | Rust | Swift);
        if self.uses.program_in(self.path, project).is_some() {
            return Some("In use. A program is running in this project.");
        }
        if self.uses.job_in(project) {
            return Some("Used by a background job. It stops working without this folder.");
        }
        if self.uses.link_into(self.path, project, kind) {
            return Some("Used by a command. Something outside the project points into it.");
        }
        if self.size.holds_archive || (hand_made && self.size.holds_release) {
            return Some("Holds a release build. You may need it to read crash reports.");
        }
        if hand_made && self.size.holds_data {
            return Some("Holds a database or a key. It may be the only copy.");
        }
        is_synced(self.path, self.home).then_some("In a synced folder. Your other computers lose it too.")
    }

    fn about_making_it_again(&self) -> Option<&'static str> {
        use Kind::*;
        let (kind, project) = (self.found.kind, self.found.project.as_path());
        let has = |names: &[&str]| first_file(project, names).is_some();
        match self.git {
            Git::NotIgnored => return Some("Git does not ignore it. It may hold new work."),
            Git::None if !kind.of_xcode() => return Some("Not in Git. Check that this is a project of yours, not a program."),
            _ => {}
        }
        match kind {
            Node if !has(&["package-lock.json", "pnpm-lock.yaml", "yarn.lock", "bun.lock", "bun.lockb", "npm-shrinkwrap.json"]) => {
                Some("No lockfile. A reinstall may pick different versions.")
            }
            Python if !has(&["uv.lock", "poetry.lock", "Pipfile.lock", "pdm.lock", "pylock.toml"]) => Some("No lockfile. A reinstall may pick different versions."),
            Device => Some("For one device. Xcode copies it again when you connect it."),
            _ => None,
        }
    }
}

/// The newest change, and the names of the files in lower case.
type Sources = (Option<SystemTime>, HashSet<String>);

/// Newest modified time and the names of the project's own files, leaving out build output and `.git`.
pub fn sources(project: &Path, cancel: &AtomicBool) -> Sources {
    let (mut newest, mut names) = (None, HashSet::new());
    let mut stack = vec![project.to_path_buf()];
    while let Some(d) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return (None, names);
        }
        for e in entries(&d) {
            let (Ok(t), p) = (e.file_type(), e.path()) else { continue };
            let name = e.file_name();
            if t.is_dir() {
                // Claude Code keeps other checkouts of the same project in .claude.
                if name != ".git" && name != ".claude" && name != "node_modules" && classify(&p).is_none() {
                    stack.push(p);
                }
            } else if t.is_file() && name != ".DS_Store" && name != "Thumbs.db" && name != "desktop.ini" {
                newest = newest.max(e.metadata().ok().and_then(|m| m.modified().ok()));
                names.insert(name.to_string_lossy().to_lowercase());
            }
        }
    }
    (newest, names)
}

pub fn days_since(t: SystemTime, now: SystemTime) -> u64 {
    now.duration_since(t).unwrap_or(Duration::ZERO).as_secs() / 86_400
}

/// Why a build folder must stay, whatever Git and the person say.
fn must_stay(kind: Kind, dir: &Path, size: &Size) -> Option<&'static str> {
    const OWN: [&str; 14] =
        ["bin", "scripts", "lib", "lib64", "include", "share", "etc", "man", "pyvenv.cfg", ".gitignore", "cachedir.tag", ".lock", ".ds_store", "pip-selfcheck.json"];
    if size.holds_repo {
        return Some("It has a git repository inside. That may be your own work.");
    }
    // A Python environment is only what the tools put there. People also write their code inside it.
    let strange = |e: std::io::Result<fs::DirEntry>| e.is_ok_and(|e| !e.file_name().to_str().is_some_and(|n| OWN.contains(&n.to_lowercase().as_str())));
    (kind == Kind::Python && fs::read_dir(dir).is_ok_and(|mut all| all.any(strange))).then_some("Other files are in it. They may be your own work.")
}

#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub found: Match,
    pub size: Size,
    pub own: Size,
    pub links: Links,
    pub changed: Option<SystemTime>,
    pub locked: Option<&'static str>,
    pub caution: Option<String>,
    /// Xcode's build data whose project no longer exists.
    pub orphan: bool,
    /// The project's name, where Xcode wrote it down.
    pub workspace: Option<String>,
}

impl Item {
    pub fn days(&self, now: SystemTime) -> Option<u64> {
        self.changed.map(|t| days_since(t, now))
    }
    /// Old enough, and nothing about it needs a second look.
    pub fn is_easy(&self, days: u64, now: SystemTime) -> bool {
        self.locked.is_none() && self.caution.is_none() && (self.orphan || self.days(now).is_some_and(|d| d >= days))
    }
    pub fn project_name(&self) -> String {
        if let Some(name) = SHARED_CACHES.iter().find(|c| self.found.marker == self.path && self.path.ends_with(c.0)) {
            return name.1.to_string();
        }
        if let Some(name) = &self.workspace {
            return name.clone();
        }
        let n = self.found.project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match (self.found.kind, n.rsplit_once('-')) {
            (Kind::Xcode, Some((name, hash))) if hash.len() == 28 => name.to_string(),
            _ => n,
        }
    }
}

pub enum Event {
    Found(Arc<Item>),
    Done { cancelled: bool },
}

#[derive(Default)]
pub struct Progress {
    pub cancel: AtomicBool,
    pub folders: AtomicUsize,
    pub unreadable: AtomicUsize,
}

pub struct Scan {
    progress: Arc<Progress>,
    tx: Sender<Event>,
    home: Option<PathBuf>,
    uses: OnceLock<Uses>,
    projects: Mutex<HashMap<PathBuf, Arc<OnceLock<Sources>>>>,
}

impl Scan {
    fn stopped(&self) -> bool {
        self.progress.cancel.load(Ordering::Relaxed)
    }

    fn walk<'s>(&'s self, dir: PathBuf, scope: &rayon::Scope<'s>) {
        if self.stopped() {
            return;
        }
        self.progress.folders.fetch_add(1, Ordering::Relaxed);
        let Ok(entries) = fs::read_dir(&dir) else {
            self.progress.unreadable.fetch_add(1, Ordering::Relaxed);
            return;
        };
        for e in entries.flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let p = e.path();
            if let Some(found) = classify(&p) {
                if protected_item(&p, self.home.as_deref()).is_none() {
                    scope.spawn(move |_| self.inspect(p, found));
                }
            } else if protected(&p, self.home.as_deref()).is_none() {
                scope.spawn(move |s| self.walk(p, s));
            } else if e.file_name() == ".claude" && is_real_dir(&p.join("worktrees")) {
                scope.spawn(move |s| self.walk(p.join("worktrees"), s));
            }
        }
    }

    fn inspect(&self, path: PathBuf, found: Match) {
        if self.stopped() {
            return;
        }
        let cell = self.projects.lock().unwrap().entry(found.project.clone()).or_default().clone();
        let (changed, sources) = cell.get_or_init(|| {
            if self.stopped() || found.kind.of_xcode() {
                (fs::metadata(&found.marker).and_then(|m| m.modified()).ok(), HashSet::new())
            } else {
                sources(&found.project, &self.progress.cancel)
            }
        });
        let mut judge = Judge::new(found.kind, &path, sources);
        let (own, links) = measure(&path, &self.progress.cancel, |f| judge.see(f));
        let (size, by_hand) = (own.with_links(&links), judge.verdict());
        // Used is used, whether the project changed or only what it built.
        let changed = (*changed).max(size.newest);
        // Before the first question to Git, so that this does not find the app's own.
        let home = self.home.as_deref();
        let uses = self.uses.get_or_init(|| Uses::now(home));
        let git = ask_git(&path, found.kind);
        let locked = must_stay(found.kind, &path, &size).or(git.err());
        if !self.stopped() {
            let caution = git.ok().filter(|_| locked.is_none()).and_then(|git| Doubts { found: &found, path: &path, size, git, uses, home, by_hand }.worst());
            let of = if found.kind == Kind::Xcode { workspace(&found.marker) } else { None };
            // Only in Xcode's shared place: beside the project, a different path means the project was moved.
            let orphan = path.parent().and_then(Path::file_name).is_some_and(|n| n == "DerivedData") && of.as_deref().is_some_and(is_gone);
            let workspace = of.and_then(|w| Some(w.file_name()?.to_str()?.trim_end_matches(".xcodeproj").trim_end_matches(".xcworkspace").to_string()));
            let _ = self.tx.send(Event::Found(Arc::new(Item { path, found, size, own, links, changed, locked, caution, orphan, workspace })));
        }
    }
}

/// The chosen folder and the places that a walk from it does not reach. A walk that passes through the
/// home folder leaves Library out.
pub fn starts(root: &Path, places: &[PathBuf], home: Option<&Path>) -> Vec<PathBuf> {
    let reached = |p: &Path| root.starts_with(p) || (p.starts_with(root) && !home.is_some_and(|h| h.starts_with(root)));
    std::iter::once(root.to_path_buf()).chain(places.iter().filter(|p| !reached(p)).cloned()).collect()
}

/// Scans `root` (already canonical) and `places`, and sends each finding as it is measured. Blocks until
/// finished. What is in use is found out once, and only when something was found.
pub fn scan(root: &Path, places: &[PathBuf], home: Option<PathBuf>, uses: OnceLock<Uses>, progress: Arc<Progress>, tx: Sender<Event>) {
    let s = Scan { progress, tx, home, uses, projects: Mutex::default() };
    let all = starts(root, places, s.home.as_deref());
    // Half the computer at most, so that everything else keeps running well.
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
    match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
        Ok(pool) => pool.scope(|scope| all.into_iter().for_each(|p| s.walk(p, scope))),
        Err(_) => rayon::scope(|scope| all.into_iter().for_each(|p| s.walk(p, scope))),
    }
    let _ = s.tx.send(Event::Done { cancelled: s.stopped() });
}

/// Everything that must hold at the moment a folder is moved, maybe hours after the search. Whoever ticked it has
/// seen its age and its caution, and nothing else. For the samples, nobody looks at what is in use.
pub fn check_before_move(item: &Item, root: &Path, places: &[PathBuf], home: Option<&Path>, uses: Option<&Uses>) -> Result<(), String> {
    let (path, found, kind) = (item.path.as_path(), &item.found, item.found.kind);
    if uses.is_some() && kind.of_xcode() && xcode_is_open() {
        return Err("Xcode is open. Quit it, then try again.".into());
    }
    if let Some(name) = uses.and_then(|u| u.program_in(path, &found.project)) {
        return Err(format!("{name} is using it. Quit it, then try again."));
    }
    if path.parent().is_none() {
        return Err("This is a disk root.".into());
    }
    if home.is_some_and(|h| h.starts_with(path)) {
        return Err("This is, or contains, your home folder.".into());
    }
    if !std::iter::once(root).chain(places.iter().map(PathBuf::as_path)).any(|p| path != p && path.starts_with(p)) {
        return Err("This is outside the folder you scanned.".into());
    }
    if let Some(why) = protected_item(path, home) {
        return Err(why.into());
    }
    if !is_real_dir(path) {
        return Err("The folder is gone, or is now a link.".into());
    }
    if fs::canonicalize(path).ok().as_deref() != Some(path) {
        return Err("Part of its path is now a link to somewhere else.".into());
    }
    if classify(path).map(|m| m.kind) != Some(kind) {
        return Err("Its marker file is gone, so it may not be build output.".into());
    }
    if std::env::current_exe().and_then(fs::canonicalize).is_ok_and(|e| e.starts_with(path)) {
        return Err("Cleansweep is running from inside this folder.".into());
    }
    let git = ask_git(path, kind)?;
    let go = AtomicBool::new(false);
    let (latest, sources) = if uses.is_none() || kind.of_xcode() { (None, HashSet::new()) } else { sources(&found.project, &go) };
    let mut judge = Judge::new(kind, path, &sources);
    let (own, links) = measure(path, &go, |f| judge.see(f));
    if let Some(why) = must_stay(kind, path, &own) {
        return Err(why.into());
    }
    let Some(uses) = uses else { return Ok(()) };
    if latest.max(own.newest) > item.changed {
        return Err("It was used since the search. Scan again.".into());
    }
    let doubt = Doubts { found, path, size: own.with_links(&links), git, uses, home, by_hand: judge.verdict() }.worst();
    match doubt.filter(|now| item.caution.as_ref() != Some(now)) {
        Some(now) => Err(format!("Something changed since the search. {now}")),
        None => Ok(()),
    }
}
