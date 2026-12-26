//! What the app asks this computer.

use crate::kind::{entries, is_real_dir};
use crate::size::measure;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

/// A program that opens no window of its own.
pub fn quiet(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.stdin(std::process::Stdio::null());
    c
}

/// Whether the app runs with the powers of the system administrator, where every mistake counts more.
pub fn is_administrator() -> bool {
    #[cfg(unix)]
    {
        extern "C" {
            fn geteuid() -> u32;
        }
        // It takes nothing, changes nothing and cannot fail.
        unsafe { geteuid() == 0 }
    }
    #[cfg(not(unix))]
    false
}

pub fn home() -> Option<PathBuf> {
    let h = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    fs::canonicalize(h).ok()
}

/// Folders in the home folder that people keep projects in.
pub fn likely_folders(home: Option<&Path>) -> Vec<PathBuf> {
    const NAMES: [&str; 9] = ["developer", "projects", "code", "dev", "src", "repos", "github", "workspace", "sites"];
    let all = home.into_iter().flat_map(entries);
    let mut found: Vec<PathBuf> = all.filter(|e| e.file_name().to_str().is_some_and(|n| NAMES.contains(&n.to_lowercase().as_str()))).map(|e| e.path()).filter(|p| is_real_dir(p)).collect();
    found.sort();
    found
}

/// Where the last folder is remembered, as one line of text.
pub fn memory() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home().map(|h| h.join(".config")))?
    };
    Some(base.join("Cleansweep").join("folder.txt"))
}
pub fn remember(root: &Path) {
    if let (Some(file), Some(text)) = (memory(), root.to_str()) {
        let _ = file.parent().map(fs::create_dir_all);
        let _ = fs::write(file, text);
    }
}
pub fn remembered() -> Option<PathBuf> {
    let text = fs::read_to_string(memory()?).ok()?;
    fs::canonicalize(text.trim_end()).ok().filter(|p| p.is_dir())
}

/// Xcode writes to its folders while it is open.
pub fn xcode_is_open() -> bool {
    cfg!(target_os = "macos") && Command::new("/usr/bin/pgrep").args(["-x", "Xcode|xcodebuild"]).output().is_ok_and(|o| o.status.success())
}

/// Simulators whose iOS version is no longer installed. Only Xcode's own command removes them cleanly.
pub const SIMULATOR_COMMAND: &str = "xcrun simctl delete unavailable";
pub fn unavailable_ids(listing: &str) -> Vec<&str> {
    let is_id = |s: &&str| s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    listing.lines().filter(|l| l.contains("(unavailable")).filter_map(|l| l.split(['(', ')']).find(is_id)).collect()
}
pub fn old_simulators(home: Option<&Path>) -> Option<(usize, u64)> {
    let devices = home?.join("Library/Developer/CoreSimulator/Devices");
    if !cfg!(target_os = "macos") || !is_real_dir(&devices) {
        return None;
    }
    let o = Command::new("xcrun").args(["simctl", "list", "devices", "unavailable"]).output().ok()?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let ids = unavailable_ids(&text);
    let bytes = ids.iter().map(|id| measure(&devices.join(id), &AtomicBool::new(false), |_| ()).0.bytes).sum();
    (!ids.is_empty()).then_some((ids.len(), bytes))
}

/// Shows the Trash in Finder, Explorer or whatever shows files here.
pub fn open_bin() {
    let (program, place) = if cfg!(target_os = "macos") {
        ("open", home().map_or_else(|| "/".into(), |h| h.join(".Trash").into_os_string()))
    } else if cfg!(windows) {
        ("explorer", "shell:RecycleBinFolder".into())
    } else {
        ("xdg-open", "trash:///".into())
    };
    let _ = Command::new(program).arg(place).spawn();
}

pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}
