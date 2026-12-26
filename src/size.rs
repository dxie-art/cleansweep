//! How large is a folder, and what is in it?

use crate::scan::Item;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Size {
    pub bytes: u64,
    /// Part of `bytes` in files that also have hard links outside this folder.
    pub linked_elsewhere: u64,
    pub files: u64,
    /// A git repository sits inside, other than Swift's own dependency checkouts.
    pub holds_repo: bool,
    /// An Xcode archive, a finished app for phones, or files that look like someone's data.
    pub holds_archive: bool,
    pub holds_release: bool,
    pub holds_data: bool,
    /// The last time anything inside was written.
    pub newest: Option<SystemTime>,
}

pub fn is_release(name: &str) -> bool {
    name == "mapping.txt" || ([".apk", ".aab", ".ipa"].iter().any(|x| name.ends_with(x)) && !name.contains("debug"))
}
pub fn is_data(name: &str) -> bool {
    const ENDS: [&str; 10] = [".db", ".sqlite", ".sqlite3", ".mdf", ".jks", ".keystore", ".p12", ".pfx", ".pem", ".mobileprovision"];
    // Swift keeps its own notes in these two.
    !["build.db", "manifest.db"].contains(&name) && (name == ".env" || name.starts_with(".env.") || ENDS.iter().any(|x| name.ends_with(x)))
}

#[derive(Clone, Copy, Debug)]
pub struct Linked {
    pub bytes: u64,
    pub names: u64,
    pub seen: u64,
}

/// Hard-linked files by device and inode.
pub type Links = HashMap<(u64, u64), Linked>;

impl Size {
    pub fn with_links(mut self, links: &Links) -> Size {
        for l in links.values() {
            self.bytes += l.bytes;
            self.files += 1;
            if l.seen < l.names {
                self.linked_elsewhere += l.bytes;
            }
        }
        self
    }
    pub fn freed(&self) -> u64 {
        self.bytes - self.linked_elsewhere
    }
}

#[cfg(unix)]
pub fn disk_bytes(m: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    m.blocks() * 512
}
#[cfg(not(unix))]
pub fn disk_bytes(m: &fs::Metadata) -> u64 {
    m.len()
}

#[cfg(unix)]
pub fn hard_link_id(m: &fs::Metadata) -> Option<((u64, u64), u64)> {
    use std::os::unix::fs::MetadataExt;
    (m.nlink() > 1).then(|| ((m.dev(), m.ino()), m.nlink()))
}
#[cfg(not(unix))]
pub fn hard_link_id(_: &fs::Metadata) -> Option<((u64, u64), u64)> {
    None
}

/// Adds up a folder without following links. Hard-linked files are returned apart (unix only).
pub fn measure(dir: &Path, cancel: &AtomicBool) -> (Size, Links) {
    let mut size = Size::default();
    let mut linked = Links::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(m) = fs::symlink_metadata(e.path()) else { continue };
            if e.file_name() == ".git" && !d.strip_prefix(dir).is_ok_and(|inner| inner.iter().any(|n| n == "checkouts")) {
                size.holds_repo = true;
            }
            if m.is_file() && e.file_name() != ".DS_Store" {
                size.newest = size.newest.max(m.modified().ok());
            }
            if let Some(name) = e.file_name().to_str().map(str::to_lowercase) {
                size.holds_archive |= m.is_dir() && name.ends_with(".xcarchive");
                size.holds_release |= m.is_file() && is_release(&name);
                size.holds_data |= m.is_file() && is_data(&name);
            }
            if m.is_dir() {
                stack.push(e.path());
            } else if m.is_file() {
                match hard_link_id(&m) {
                    Some((id, names)) => linked.entry(id).or_insert(Linked { bytes: disk_bytes(&m), names, seen: 0 }).seen += 1,
                    None => {
                        size.bytes += disk_bytes(&m);
                        size.files += 1;
                    }
                }
            }
        }
    }
    (size, linked)
}

/// Total of several folders. A file linked from more than one of them counts once, and counts as
/// freed when every one of its names is in these folders.
pub fn combined<'a>(items: impl Iterator<Item = &'a Item>) -> Size {
    let (mut total, mut all) = (Size::default(), Links::new());
    for i in items {
        total.bytes += i.own.bytes;
        total.files += i.own.files;
        for (&id, l) in &i.links {
            all.entry(id).or_insert(Linked { seen: 0, ..*l }).seen += l.seen;
        }
    }
    total.with_links(&all)
}

pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut v = bytes as f64 / 1000.0;
    let mut u = 0;
    while v >= 999.5 && u < 3 {
        v /= 1000.0;
        u += 1;
    }
    if v >= 100.0 || u == 0 { format!("{v:.0} {}", UNITS[u]) } else { format!("{v:.1} {}", UNITS[u]) }
}
