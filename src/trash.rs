//! To the Trash and back.

use crate::kind::is_real_dir;
use crate::system::memory;
#[cfg(not(target_os = "macos"))]
use crate::system::plain;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Moves a folder to the Trash. On macOS the answer is where it went, so that `put_back` can find it.
#[cfg(target_os = "macos")]
pub fn to_bin(path: &Path) -> Result<Option<PathBuf>, String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let text = path.to_str().ok_or("Its name cannot be read as text.")?;
    let (url, mut to) = (NSURL::fileURLWithPath(&NSString::from_str(text)), None);
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut to))
        .map_err(|e| format!("The system refused to move it: {}", e.localizedDescription()))?;
    let to = to.and_then(|u| u.path()).map(|p| PathBuf::from(p.to_string()));
    // `exists` would say no where the Trash is guarded, so only the answer itself counts.
    to.map(Some).ok_or(LOST.into())
}
#[cfg(not(target_os = "macos"))]
pub fn to_bin(path: &Path) -> Result<Option<PathBuf>, String> {
    trash::delete(path).map_err(reason)?;
    match in_bin(path) {
        Ok(true) => Ok(None),
        _ => Err(LOST.into()),
    }
}
/// Why the system said no, without the path and the number around it.
#[cfg(not(target_os = "macos"))]
pub fn reason(e: trash::Error) -> String {
    let all = match e {
        trash::Error::Os { description, .. } | trash::Error::Unknown { description } => description,
        e => e.to_string(),
    };
    let core = all.rsplit(": ").next().unwrap_or(&all).split(" (0x").next().unwrap_or(&all);
    format!("The system refused: {core}.")
}
/// The app stops at once when it reads this.
pub const LOST: &str = "The system took it, but it cannot be found in the Trash. Nothing else was moved.";
#[cfg(not(target_os = "macos"))]
pub fn in_bin(path: &Path) -> Result<bool, trash::Error> {
    Ok(trash::os_limited::list()?.iter().any(|i| i.original_path() == plain(path)))
}

/// Takes a folder out of the Trash again. Never replaces anything.
pub fn put_back(path: &Path, trashed: Option<&Path>) -> Result<(), String> {
    if fs::symlink_metadata(path).is_ok() {
        return Err("There is a new folder with this name.".into());
    }
    if !path.parent().is_some_and(is_real_dir) {
        return Err("The project it belongs to is gone.".into());
    }
    if let Some(from) = trashed {
        return match fs::rename(from, path) {
            // macOS guards the Trash from most apps. Finder may take things out, if the person agrees.
            Err(e) if cfg!(target_os = "macos") && e.kind() == std::io::ErrorKind::PermissionDenied => finder_put_back(from, path),
            done => done.map_err(|e| format!("Drag it out of the Trash instead: {e}")),
        };
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut same: Vec<_> = trash::os_limited::list().map_err(|e| e.to_string())?.into_iter().filter(|i| i.original_path() == plain(path)).collect();
        same.sort_by_key(|i| i.time_deleted);
        let last = same.pop().ok_or("It is no longer in the Trash.")?;
        trash::os_limited::restore_all([last]).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    Err("macOS did not say where it went. Drag it out of the Trash instead.".into())
}

/// Asks Finder to take `from` out of the Trash, back to `to`. Only Finder looks into the Trash here: macOS
/// may keep this app from even seeing what lies there.
pub fn finder_put_back(from: &Path, to: &Path) -> Result<(), String> {
    const SCRIPT: &str = "on run {trashName, toPath, wantedName}
        set theFolder to (POSIX file toPath) as alias
        tell application \"Finder\"
            set found to (every item of trash whose name is trashName)
            if (count of found) is not 1 then error \"not one item with this name\"
            set theResult to move (item 1 of found) to theFolder
            if name of theResult is not wantedName then set name of theResult to wantedName
        end tell
    end run";
    let (Some(parent), Some(name), Some(old)) = (to.parent(), to.file_name(), from.file_name()) else { return Err("It has no place to go back to.".into()) };
    let answer = Command::new("/usr/bin/osascript").args(["-e", SCRIPT]).arg(old).arg(parent).arg(name).output();
    if answer.as_ref().is_ok_and(|o| o.status.success()) && is_real_dir(to) {
        return Ok(());
    }
    eprintln!("Finder: {}", answer.map_or_else(|e| e.to_string(), |o| String::from_utf8_lossy(&o.stderr).trim().to_string()));
    Err("macOS did not let Cleansweep take it out. Drag it out of the Trash instead.".into())
}

/// Whether folders can come back out of the Trash on this computer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum WayBack {
    Yes,
    /// Nothing can be moved to the Trash at all.
    NoTrash,
    /// They go there, but the person has to take them out.
    ByHand,
}

/// Sends an empty folder of its own to the Trash and takes it out again, so that the app promises only what
/// works here. macOS may ask the person about Finder during this.
pub fn rehearse(home: Option<&Path>) -> WayBack {
    let Some(place) = memory().and_then(|m| m.parent().map(Path::to_path_buf)).filter(|_| home.is_some()) else { return WayBack::ByHand };
    let test = place.join(format!("cleansweep-check-{}", std::process::id()));
    if fs::create_dir_all(&place).and_then(|()| fs::create_dir(&test)).is_err() {
        return WayBack::ByHand;
    }
    let way = match to_bin(&test) {
        Err(_) => WayBack::NoTrash,
        Ok(to) if put_back(&test, to.as_deref()).is_ok() => WayBack::Yes,
        Ok(_) => WayBack::ByHand,
    };
    // Only this one empty folder: `remove_dir` cannot remove anything that has something in it.
    let _ = fs::remove_dir(&test);
    way
}
