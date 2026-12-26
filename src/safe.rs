//! What is off limits, what is in use, and what does Git say?

use crate::kind::{ends_in, entries, Kind, XCODE_PLACES};
use crate::system::{plain, quiet};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::OnceLock;

/// Folders that Dropbox, OneDrive and similar programs copy to other computers.
pub fn is_synced(path: &Path, home: Option<&Path>) -> bool {
    // With "Desktop & Documents Folders" on, iCloud Drive has both of them.
    let icloud = |h: &Path| ["Desktop", "Documents"].iter().any(|n| path.starts_with(h.join(n)) && fs::symlink_metadata(h.join("Library/Mobile Documents/com~apple~CloudDocs").join(n)).is_ok());
    if home.is_some_and(icloud) {
        return true;
    }
    let inside = home.and_then(|h| path.strip_prefix(h).ok()).unwrap_or(path);
    inside.components().filter_map(|c| c.as_os_str().to_str()).any(|n| {
        let n = n.to_lowercase();
        ["dropbox", "onedrive", "google drive", "my drive", "icloud drive", "iclouddrive", "syncthing", "nextcloud", "box sync"].iter().any(|s| n == *s || n.starts_with(&format!("{s} ")))
    })
}

pub const SYSTEM: &str = "This belongs to the system.";
pub const PROGRAM: &str = "This belongs to an installed program.";
pub const HIDDEN: &str = "This is a hidden folder, where programs keep their own files.";

/// Why no project can be in `dir`: it belongs to the system, to a program or to someone else. Checked for
/// the chosen folder, for every folder searched, and again before each move.
pub fn protected(dir: &Path, home: Option<&Path>) -> Option<&'static str> {
    // The samples and the tests live in the temp folder, which on Windows is inside the home folder. Each of
    // them counts as a computer of its own.
    static TEMP: OnceLock<Option<PathBuf>> = OnceLock::new();
    let own = TEMP.get_or_init(|| fs::canonicalize(std::env::temp_dir()).ok()).as_deref().and_then(|temp| {
        let name = dir.strip_prefix(temp).ok()?.components().next()?.as_os_str();
        name.to_str()?.starts_with("cleansweep-").then(|| temp.join(name))
    });
    let home = home.filter(|h| own.as_deref().is_none_or(|o| h.starts_with(o)));
    let in_home = home.and_then(|h| dir.strip_prefix(h).ok());
    let shown = in_home.or_else(|| dir.strip_prefix(own.as_deref()?).ok()).unwrap_or(dir);
    let mut names = vec![];
    for c in shown.components() {
        if let std::path::Component::Normal(n) = c {
            let Some(n) = n.to_str() else { return Some("Its name cannot be read as text.") };
            names.push(n.to_lowercase());
        }
    }
    let at = |n: usize| names.get(n).map_or("", String::as_str);
    if in_home.is_some() {
        let xcode = at(0) == "library" && at(1) == "developer" && at(2) == "xcode";
        if xcode && XCODE_PLACES.iter().any(|p| p.to_lowercase() == at(3)) {
            return None;
        }
        if ["library", "appdata", "applications"].contains(&at(0)) {
            return Some(PROGRAM);
        }
    } else {
        const MAC: [&str; 15] = ["system", "library", "applications", "usr", "bin", "sbin", "opt", "etc", "var", "dev", "cores", "network", "private", "nix", "home"];
        const LINUX: [&str; 19] =
            ["usr", "opt", "bin", "sbin", "lib", "lib32", "lib64", "libx32", "etc", "var", "proc", "sys", "dev", "boot", "run", "srv", "snap", "nix", "lost+found"];
        const WINDOWS: [&str; 11] =
            ["windows", "program files", "program files (x86)", "programdata", "perflogs", "recovery", "system volume information", "boot", "efi", "config.msi", "msocache"];
        let system: &[&str] = if cfg!(target_os = "macos") { &MAC } else if cfg!(windows) { &WINDOWS } else { &LINUX };
        let open = matches!((at(0), at(1), at(2)), ("private", "tmp", _) | ("private", "var", "folders") | ("run", "media", _));
        // Windows seen from Linux, in /mnt/c.
        if (system.contains(&at(0)) && !open) || (at(0) == "mnt" && at(2) == "windows") {
            return Some(SYSTEM);
        }
        // Anyone's own Library or AppData, even when this computer does not say whose home is where.
        if ["users", "home"].contains(&at(0)) && ["library", "appdata", "applications"].contains(&at(2)) {
            return Some(PROGRAM);
        }
        let homes = home.and_then(Path::parent).filter(|p| p.file_name().is_some_and(|n| n == "Users" || n == "home"));
        if let Some(who) = homes.and_then(|p| dir.strip_prefix(p).ok()).and_then(|p| p.components().next()) {
            if who.as_os_str() != "Shared" && who.as_os_str() != "Public" {
                return Some("This belongs to someone else on this computer.");
            }
        }
    }
    const PARTS: [&str; 10] =
        ["node_modules", "site-packages", "dist-packages", "program files", "program files (x86)", "windowsapps", "appdata", "steamapps", "steamlibrary", "epic games"];
    const PACKAGES: [&str; 8] = [".app", ".framework", ".bundle", ".plugin", ".appex", ".xcarchive", ".kext", ".pkg"];
    for (n, name) in names.iter().enumerate() {
        if (name.starts_with('.') || name.starts_with('$')) && !(name == ".claude" && at(n + 1) == "worktrees") {
            return Some(HIDDEN);
        }
        // An Electron program keeps its code in resources/app.
        if PARTS.contains(&name.as_str()) || ends_in(name, &PACKAGES) || (name == "resources" && at(n + 1) == "app") {
            return Some(PROGRAM);
        }
    }
    None
}

/// The same for a build folder: also not one that lies directly in the home folder or on a disk.
pub fn protected_item(path: &Path, home: Option<&Path>) -> Option<&'static str> {
    let project = path.parent()?;
    if home == Some(project) || project.parent().is_none() {
        return Some("It is not in a project folder of its own.");
    }
    protected(project, home)
}

/// What runs, starts by itself or is linked from elsewhere, at one moment.
#[derive(Default)]
pub struct Uses {
    /// The program's name, a file or folder it uses, and whether that is the folder it works in.
    pub programs: Vec<(String, PathBuf, bool)>,
    /// The settings of background jobs, as text.
    pub jobs: String,
    pub links: Vec<PathBuf>,
}

impl Uses {
    pub fn now(home: Option<&Path>) -> Uses {
        Uses { programs: programs(), jobs: jobs(home), links: links(home) }
    }
    /// A program that works in the project, or runs from or has loaded something in the folder. A shell that
    /// was left open does not count.
    pub fn program_in(&self, path: &Path, project: &Path) -> Option<&str> {
        const SHELLS: [&str; 14] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "tcsh", "nu", "pwsh", "login", "tmux", "screen", "tmux: server", "tmux: client"];
        let counts = |(name, at, works_in): &&(String, PathBuf, bool)| {
            at.starts_with(path) || (*works_in && at.starts_with(project) && !SHELLS.contains(&name.trim_start_matches('-')))
        };
        self.programs.iter().find(counts).map(|p| p.0.as_str())
    }
    pub fn job_in(&self, project: &Path) -> bool {
        let project = plain(project);
        let Some(p) = project.to_str().filter(|p| p.len() > 1) else { return false };
        let ends = |rest: &str| !rest.chars().next().is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
        self.jobs.match_indices(p).any(|(n, _)| ends(&self.jobs[n + p.len()..]))
    }
    pub fn link_into(&self, path: &Path, project: &Path, kind: Kind) -> bool {
        self.links.iter().any(|l| l.starts_with(path) || (kind == Kind::Node && l.starts_with(project)))
    }
}

/// Reads `lsof -Fpcn`: a line for each program (p, c), then its files (f, n).
#[cfg(any(target_os = "macos", test))]
pub fn read_lsof(text: &str, me: &str) -> Vec<(String, PathBuf, bool)> {
    let (mut found, mut name, mut mine, mut works_in) = (vec![], String::new(), false, false);
    for line in text.lines().filter(|l| l.is_char_boundary(1)) {
        let (tag, rest) = line.split_at(1.min(line.len()));
        match tag {
            "p" => mine = rest == me,
            "c" => name = rest.to_string(),
            "f" => works_in = rest == "cwd",
            "n" if !mine && rest.starts_with('/') => found.push((name.clone(), PathBuf::from(rest), works_in)),
            _ => {}
        }
    }
    found
}
#[cfg(target_os = "macos")]
pub fn programs() -> Vec<(String, PathBuf, bool)> {
    // Working folders, and programs with everything they have loaded.
    let o = Command::new("/usr/sbin/lsof").args(["-w", "-n", "-P", "-b", "-d", "cwd,txt", "-Fpcfn"]).output();
    o.map_or(vec![], |o| read_lsof(&String::from_utf8_lossy(&o.stdout), &std::process::id().to_string()))
}
#[cfg(target_os = "linux")]
pub fn programs() -> Vec<(String, PathBuf, bool)> {
    let mut found = vec![];
    for e in entries(Path::new("/proc")) {
        let p = e.path();
        if e.file_name().to_str().is_none_or(|n| n.parse::<u32>().is_ok_and(|n| n == std::process::id()) || !n.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        let name = fs::read_to_string(p.join("comm")).unwrap_or_default().trim().to_string();
        found.extend(fs::read_link(p.join("cwd")).map(|d| (name.clone(), d, true)));
        found.extend(fs::read_link(p.join("exe")).map(|d| (name.clone(), d, false)));
        let maps = fs::read_to_string(p.join("maps")).unwrap_or_default();
        let mut loaded: Vec<&str> = maps.lines().filter_map(|l| l.find('/').map(|n| &l[n..])).collect();
        loaded.dedup();
        found.extend(loaded.into_iter().map(|f| (name.clone(), PathBuf::from(f), false)));
    }
    found
}
/// Windows itself refuses to move a folder that a program uses.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn programs() -> Vec<(String, PathBuf, bool)> {
    vec![]
}

pub fn jobs(home: Option<&Path>) -> String {
    let mut text = String::new();
    let mut folders: Vec<PathBuf> = ["/Library/LaunchAgents", "/Library/LaunchDaemons", "/etc/systemd/system", "/etc/cron.d"].iter().map(PathBuf::from).collect();
    folders.extend(home.into_iter().flat_map(|h| ["Library/LaunchAgents", ".config/systemd/user", ".pm2"].map(|p| h.join(p))));
    for f in folders.iter().flat_map(|d| entries(d)) {
        let known = f.path().extension().and_then(|x| x.to_str()).is_none_or(|x| ["plist", "service", "timer", "pm2"].contains(&x));
        if known && f.metadata().is_ok_and(|m| m.is_file() && m.len() < 4_000_000) {
            text += &fs::read(f.path()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            text.push('\n');
        }
    }
    let list = if cfg!(windows) { quiet("schtasks").args(["/query", "/xml"]).output() } else { quiet("crontab").arg("-l").output() };
    text += &list.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    match home.and_then(Path::to_str) {
        Some(h) => text.replace("$HOME/", &format!("{h}/")).replace("~/", &format!("{h}/")),
        None => text,
    }
}

/// Where the links in the folders for commands lead, `npm link` included.
pub fn links(home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> =
        ["/usr/local/bin", "/opt/homebrew/bin", "/usr/local/lib/node_modules", "/opt/homebrew/lib/node_modules"].iter().map(PathBuf::from).collect();
    folders.extend(home.into_iter().flat_map(|h| ["bin", ".local/bin", ".cargo/bin", ".npm-global/bin", ".npm-global/lib/node_modules"].map(|p| h.join(p))));
    let all = folders.iter().flat_map(|d| entries(d));
    all.filter(|e| e.file_type().is_ok_and(|t| t.is_symlink())).filter_map(|e| fs::canonicalize(e.path()).ok()).collect()
}

pub fn git(dir: &Path, args: &[&str]) -> Option<std::process::Output> {
    let mut c = quiet("git");
    c.arg("-C").arg(plain(dir)).args(["-c", "core.fsmonitor=false"]).args(args);
    c.env("LC_ALL", "C").env("GIT_OPTIONAL_LOCKS", "0").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    c.output().ok()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Git {
    /// No repository. Mercurial and Subversion count as none, because they are not asked.
    None,
    Ignored,
    /// Git sees files inside that it neither tracks nor ignores.
    NotIgnored,
}

/// What git thinks of `dir`, or why it must stay.
pub fn ask_git(dir: &Path, kind: Kind) -> Result<Git, &'static str> {
    const UNSURE: &str = "Git could not read this repository. It may track files in here.";
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str())) else { return Err(UNSURE) };
    if !parent.ancestors().any(|a| a.join(".git").exists()) {
        return Ok(Git::None);
    }
    // One line for each file in the folder: ? for a new one that Git does not ignore, another letter for one it tracks.
    let list = match git(parent, &["ls-files", "-t", "--cached", "--others", "--exclude-standard", "--directory", "--", name]) {
        Some(o) if o.status.success() => o.stdout,
        Some(_) => return Err(UNSURE),
        None => return Err("Git is not installed. Without it, nobody can tell what is yours in here."),
    };
    let has = |new: bool| list.split(|b| *b == b'\n').filter_map(|line| line.first()).any(|letter| (*letter == b'?') == new);
    if has(false) {
        return Err("Git tracks files in here.");
    }
    // A repository around the project, such as one for the whole home folder, says nothing about it.
    if !kind.of_xcode() && !git(parent, &["ls-files", "--", ":(glob)*"]).is_some_and(|o| o.status.success() && !o.stdout.is_empty()) {
        return Ok(Git::None);
    }
    Ok(if has(true) { Git::NotIgnored } else { Git::Ignored })
}
