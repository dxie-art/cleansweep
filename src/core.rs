use crate::made;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Kind {
    Node,
    Web,
    Rust,
    Python,
    Gradle,
    Maven,
    DotNet,
    Flutter,
    Swift,
    Xcode,
    Device,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Node => "Node packages",
            Kind::Web => "Web builds",
            Kind::Rust => "Rust",
            Kind::Python => "Python env",
            Kind::Gradle => "Gradle",
            Kind::Maven => "Maven",
            Kind::DotNet => ".NET",
            Kind::Flutter => "Flutter",
            Kind::Swift => "Swift package",
            Kind::Xcode => "Xcode data",
            Kind::Device => "Device support",
        }
    }
    pub fn rebuild(self) -> &'static str {
        match self {
            Kind::Node => "Run your package manager's install (npm, pnpm, yarn or bun)",
            Kind::Web => "Run the project's build or dev script",
            Kind::Rust => "cargo build",
            Kind::Python => "Create the environment again, then reinstall its requirements",
            Kind::Gradle => "gradlew build",
            Kind::Maven => "mvn package",
            Kind::DotNet => "dotnet build",
            Kind::Flutter => "flutter pub get, then flutter build",
            Kind::Swift => "swift build",
            Kind::Xcode => "Build the project in Xcode",
            Kind::Device => "Connect the device to Xcode again",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Match {
    pub kind: Kind,
    pub project: PathBuf,
    pub marker: PathBuf,
}

const OUTPUT_NAMES: [&str; 15] = [
    "node_modules", ".next", ".nuxt", ".svelte-kit", ".parcel-cache", "target", ".venv", "venv", "env", "build",
    ".gradle", "bin", "obj", ".dart_tool", ".build",
];

fn is_real_file(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

fn first_file(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().map(|n| dir.join(n)).find(|p| is_real_file(p))
}

fn file_with_extension(dir: &Path, extensions: &[&str]) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.extension().and_then(|x| x.to_str()).is_some_and(|x| extensions.iter().any(|w| x.eq_ignore_ascii_case(w)))
            && is_real_file(p)
    })
}

/// Caches that all projects share, beside their folders in Xcode's own DerivedData.
const SHARED_CACHES: [(&str, &str); 3] =
    [("ModuleCache.noindex", "Module cache"), ("CompilationCache.noindex", "Compilation cache"), ("SDKStatCaches.noindex", "SDK cache")];

/// `xcodebuild -derivedDataPath` makes a folder with any name, or uses one that is already there, even the
/// project itself. So Xcode must have written there which project it built, that project must lie elsewhere,
/// and beside Xcode's own two files there may only be folders. What is in those is looked at file by file.
fn is_xcode_data(dir: &Path) -> bool {
    const FILES: [&str; 3] = ["info.plist", "scm.plist", ".DS_Store"];
    let named = dir.parent().and_then(Path::file_name).is_some_and(|n| n == "DerivedData");
    let built = ["Build", "Index.noindex", "Index"].iter().any(|n| is_real_dir(&dir.join(n)));
    let elsewhere = || workspace(&dir.join("info.plist")).is_none_or(|w| !w.starts_with(dir) && !fs::canonicalize(&w).is_ok_and(|w| w.starts_with(dir)));
    let only_folders = || {
        fs::read_dir(dir).is_ok_and(|mut all| {
            all.all(|e| {
                e.is_ok_and(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let project = [".xcodeproj", ".xcworkspace", ".playground", ".git", ".swiftpm"].iter().any(|x| name.ends_with(x));
                    FILES.contains(&name.as_str()) || (e.file_type().is_ok_and(|t| t.is_dir()) && !project)
                })
            })
        })
    };
    says_workspace(dir) && (named || is_real_dir(&dir.join("Logs"))) && built && elsewhere() && only_folders()
}
fn says_workspace(dir: &Path) -> bool {
    let info = dir.join("info.plist");
    is_real_file(&info) && fs::metadata(&info).is_ok_and(|m| m.len() < 1_000_000) && fs::read(&info).is_ok_and(|b| b.windows(13).any(|w| w == b"WorkspacePath"))
}

/// Whether the project of Xcode's build data was deleted. A disk that is not connected does not count.
fn is_gone(project: &Path) -> bool {
    let missing = |p: &Path| fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let disk = project.strip_prefix("/Volumes").ok().and_then(|p| p.iter().next()).map(|n| Path::new("/Volumes").join(n));
    missing(project) && !disk.is_some_and(|d| missing(&d))
}

/// The project that Xcode's build data belongs to, as Xcode wrote it down.
fn workspace(info: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(info).ok()?;
    let value = text.split_once("<key>WorkspacePath</key>")?.1.split_once("<string>")?.1.split_once("</string>")?.0;
    Some(PathBuf::from(value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")))
}

/// Decides whether `dir` is build output. The name only nominates a folder; the marker file decides.
pub fn classify(dir: &Path) -> Option<Match> {
    let name = dir.file_name()?.to_str()?;
    let parent = dir.parent()?;
    let in_derived_data = parent.file_name().is_some_and(|n| n == "DerivedData");
    let in_xcode = |p: &Path| p.parent().is_some_and(|x| x.ends_with("Library/Developer/Xcode"));
    if in_derived_data && in_xcode(parent) && SHARED_CACHES.iter().any(|c| c.0 == name) && is_real_dir(dir) {
        return Some(Match { kind: Kind::Xcode, project: dir.to_path_buf(), marker: dir.to_path_buf() });
    }
    if in_xcode(parent) && parent.file_name()?.to_str()?.ends_with(" DeviceSupport") && is_real_dir(dir) && is_real_dir(&dir.join("Symbols")) {
        return Some(Match { kind: Kind::Device, project: dir.to_path_buf(), marker: dir.join("Symbols") });
    }
    if !is_real_dir(dir) || dir.join(".git").exists() {
        return None;
    }
    // Xcode owns its own place. Anywhere else, one file that is not Xcode's is enough to say no.
    if is_xcode_data(dir) || (in_derived_data && in_xcode(parent) && says_workspace(dir)) {
        return Some(Match { kind: Kind::Xcode, project: dir.to_path_buf(), marker: dir.join("info.plist") });
    }
    if !OUTPUT_NAMES.contains(&name) {
        return None;
    }
    const GRADLE: [&str; 4] = ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"];
    let beside = |kind, names: &[&str]| first_file(parent, names).map(|m| (kind, m));
    let (kind, marker) = match name {
        "node_modules" => beside(Kind::Node, &["package.json"]),
        ".next" | ".nuxt" | ".svelte-kit" | ".parcel-cache" => beside(Kind::Web, &["package.json"]),
        "target" => beside(Kind::Rust, &["Cargo.toml"]).or_else(|| beside(Kind::Maven, &["pom.xml"])),
        ".venv" | "venv" | "env" => first_file(dir, &["pyvenv.cfg"]).map(|m| (Kind::Python, m)),
        "build" => beside(Kind::Gradle, &GRADLE).or_else(|| beside(Kind::Flutter, &["pubspec.yaml"])),
        ".gradle" => beside(Kind::Gradle, &GRADLE),
        "bin" | "obj" => file_with_extension(parent, &["csproj", "fsproj", "vbproj"]).map(|m| (Kind::DotNet, m)),
        ".dart_tool" => beside(Kind::Flutter, &["pubspec.yaml"]),
        ".build" => beside(Kind::Swift, &["Package.swift"]),
        _ => None,
    }?;
    Some(Match { kind, project: parent.to_path_buf(), marker })
}

/// Everything known about a folder that speaks against moving it without a second look.
struct Doubts<'a> {
    found: &'a Match,
    path: &'a Path,
    size: Size,
    git: Git,
    uses: &'a Uses,
    home: Option<&'a Path>,
    /// The names of the project's own files.
    sources: &'a HashSet<String>,
}

impl Doubts<'_> {
    /// The most serious doubt. A folder with one is listed, but never selected by the app itself.
    fn worst(&self) -> Option<String> {
        self.about_use().map(str::to_string).or_else(|| made::by_hand(self.found.kind, self.path, self.sources).map(|f| format!("{BY_HAND}{f}. No build made this. It may be yours.")))
            .or_else(|| self.about_making_it_again().map(str::to_string))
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
            Git::None if !matches!(kind, Xcode | Device) => return Some("Not in Git. Check that this is a project of yours, not a program."),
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
const BY_HAND: &str = "Has ";

/// Folders that Dropbox, OneDrive and similar programs copy to other computers.
fn is_synced(path: &Path, home: Option<&Path>) -> bool {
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

const SYSTEM: &str = "This belongs to the system.";
const PROGRAM: &str = "This belongs to an installed program.";
const HIDDEN: &str = "This is a hidden folder, where programs keep their own files.";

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
        if PARTS.contains(&name.as_str()) || PACKAGES.iter().any(|p| name.ends_with(p)) || (name == "resources" && at(n + 1) == "app") {
            return Some(PROGRAM);
        }
    }
    None
}

/// The same for a build folder: also not one that lies directly in the home folder or on a disk.
fn protected_item(path: &Path, home: Option<&Path>) -> Option<&'static str> {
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
    programs: Vec<(String, PathBuf, bool)>,
    /// The settings of background jobs, as text.
    jobs: String,
    links: Vec<PathBuf>,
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
    fn job_in(&self, project: &Path) -> bool {
        let project = plain(project);
        let Some(p) = project.to_str().filter(|p| p.len() > 1) else { return false };
        let ends = |rest: &str| !rest.chars().next().is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
        self.jobs.match_indices(p).any(|(n, _)| ends(&self.jobs[n + p.len()..]))
    }
    fn link_into(&self, path: &Path, project: &Path, kind: Kind) -> bool {
        self.links.iter().any(|l| l.starts_with(path) || (kind == Kind::Node && l.starts_with(project)))
    }
}

/// Reads `lsof -Fpcn`: a line for each program (p, c), then its files (f, n).
#[cfg(any(target_os = "macos", test))]
fn read_lsof(text: &str, me: &str) -> Vec<(String, PathBuf, bool)> {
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
fn programs() -> Vec<(String, PathBuf, bool)> {
    // Working folders, and programs with everything they have loaded.
    let o = Command::new("/usr/sbin/lsof").args(["-w", "-n", "-P", "-b", "-d", "cwd,txt", "-Fpcfn"]).output();
    o.map_or(vec![], |o| read_lsof(&String::from_utf8_lossy(&o.stdout), &std::process::id().to_string()))
}
#[cfg(target_os = "linux")]
fn programs() -> Vec<(String, PathBuf, bool)> {
    let mut found = vec![];
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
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
fn programs() -> Vec<(String, PathBuf, bool)> {
    vec![]
}

fn jobs(home: Option<&Path>) -> String {
    let mut text = String::new();
    let mut folders: Vec<PathBuf> = ["/Library/LaunchAgents", "/Library/LaunchDaemons", "/etc/systemd/system", "/etc/cron.d"].iter().map(PathBuf::from).collect();
    folders.extend(home.into_iter().flat_map(|h| ["Library/LaunchAgents", ".config/systemd/user", ".pm2"].map(|p| h.join(p))));
    for f in folders.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()) {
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
fn links(home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> =
        ["/usr/local/bin", "/opt/homebrew/bin", "/usr/local/lib/node_modules", "/opt/homebrew/lib/node_modules"].iter().map(PathBuf::from).collect();
    folders.extend(home.into_iter().flat_map(|h| ["bin", ".local/bin", ".cargo/bin", ".npm-global/bin", ".npm-global/lib/node_modules"].map(|p| h.join(p))));
    let all = folders.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten());
    all.filter(|e| e.file_type().is_ok_and(|t| t.is_symlink())).filter_map(|e| fs::canonicalize(e.path()).ok()).collect()
}

/// A program that opens no window of its own.
fn quiet(program: &str) -> Command {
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

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Size {
    pub bytes: u64,
    /// Part of `bytes` in files that also have hard links outside this folder.
    pub linked_elsewhere: u64,
    pub files: u64,
    /// A git repository sits inside, other than Swift's own dependency checkouts.
    pub holds_repo: bool,
    /// An Xcode archive, a finished app for phones, or files that look like someone's data.
    holds_archive: bool,
    holds_release: bool,
    holds_data: bool,
    /// The last time anything inside was written.
    newest: Option<SystemTime>,
}

fn is_release(name: &str) -> bool {
    name == "mapping.txt" || ([".apk", ".aab", ".ipa"].iter().any(|x| name.ends_with(x)) && !name.contains("debug"))
}
fn is_data(name: &str) -> bool {
    const ENDS: [&str; 10] = [".db", ".sqlite", ".sqlite3", ".mdf", ".jks", ".keystore", ".p12", ".pfx", ".pem", ".mobileprovision"];
    // Swift keeps its own notes in these two.
    !["build.db", "manifest.db"].contains(&name) && (name == ".env" || name.starts_with(".env.") || ENDS.iter().any(|x| name.ends_with(x)))
}

#[derive(Clone, Copy, Debug)]
pub struct Linked {
    bytes: u64,
    names: u64,
    seen: u64,
}

/// Hard-linked files by device and inode.
pub type Links = HashMap<(u64, u64), Linked>;

impl Size {
    fn with_links(mut self, links: &Links) -> Size {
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
fn disk_bytes(m: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    m.blocks() * 512
}
#[cfg(not(unix))]
fn disk_bytes(m: &fs::Metadata) -> u64 {
    m.len()
}

#[cfg(unix)]
fn hard_link_id(m: &fs::Metadata) -> Option<((u64, u64), u64)> {
    use std::os::unix::fs::MetadataExt;
    (m.nlink() > 1).then(|| ((m.dev(), m.ino()), m.nlink()))
}
#[cfg(not(unix))]
fn hard_link_id(_: &fs::Metadata) -> Option<((u64, u64), u64)> {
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

/// Newest modified time and the names of the project's own files, leaving out build output and `.git`.
fn sources(project: &Path, cancel: &AtomicBool) -> (Option<SystemTime>, HashSet<String>) {
    let (mut newest, mut names) = (None, HashSet::new());
    let mut stack = vec![project.to_path_buf()];
    while let Some(d) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return (None, names);
        }
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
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

fn git(dir: &Path, args: &[&str]) -> Option<std::process::Output> {
    let mut c = quiet("git");
    c.arg("-C").arg(plain(dir)).args(["-c", "core.fsmonitor=false"]).args(args);
    c.env("LC_ALL", "C").env("GIT_OPTIONAL_LOCKS", "0").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    c.output().ok()
}

fn repo_root(p: &Path) -> Option<&Path> {
    p.ancestors().find(|a| a.join(".git").exists())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Git {
    /// No repository. Mercurial and Subversion count as none, because they are not asked.
    None,
    Ignored,
    /// Git sees files inside that it neither tracks nor ignores.
    NotIgnored,
}

/// What git thinks of `dir`, or why it must stay.
fn ask_git(dir: &Path, kind: Kind) -> Result<Git, &'static str> {
    const UNSURE: &str = "Git could not read this repository. It may track files in here.";
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str())) else { return Err(UNSURE) };
    if repo_root(parent).is_none() {
        return Ok(Git::None);
    }
    let list = |args: &[&str]| match git(parent, &[&["ls-files"], args, &["--", name]].concat()) {
        Some(o) if o.status.success() => Ok(!o.stdout.is_empty()),
        Some(_) => Err(UNSURE),
        None => Err("Git is not installed. Without it, nobody can tell what is yours in here."),
    };
    if list(&[])? {
        return Err("Git tracks files in here.");
    }
    // A repository around the project, such as one for the whole home folder, says nothing about it.
    if !matches!(kind, Kind::Xcode | Kind::Device) && !git(parent, &["ls-files", "--", ":(glob)*"]).is_some_and(|o| o.status.success() && !o.stdout.is_empty()) {
        return Ok(Git::None);
    }
    Ok(if list(&["--others", "--exclude-standard", "--directory"])? { Git::NotIgnored } else { Git::Ignored })
}

/// A Python environment is only what the tools put there. People also write their code inside it.
fn has_strangers(kind: Kind, dir: &Path) -> bool {
    const OWN: [&str; 14] =
        ["bin", "scripts", "lib", "lib64", "include", "share", "etc", "man", "pyvenv.cfg", ".gitignore", "cachedir.tag", ".lock", ".ds_store", "pip-selfcheck.json"];
    kind == Kind::Python && fs::read_dir(dir).is_ok_and(|mut all| all.any(|e| e.is_ok_and(|e| !e.file_name().to_str().is_some_and(|n| OWN.contains(&n.to_lowercase().as_str())))))
}
const STRANGERS: &str = "Other files are in it. They may be your own work.";

const HOLDS_REPO: &str = "It has a git repository inside. That may be your own work.";

#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub found: Match,
    pub size: Size,
    own: Size,
    links: Links,
    pub changed: Option<SystemTime>,
    pub locked: Option<&'static str>,
    pub caution: Option<String>,
    /// Xcode's build data whose project no longer exists.
    pub orphan: bool,
    /// The project's name, where Xcode wrote it down.
    workspace: Option<String>,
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
    Found(Box<Item>),
    Done { cancelled: bool },
}

#[derive(Default)]
pub struct Progress {
    pub cancel: AtomicBool,
    pub folders: AtomicUsize,
    pub unreadable: AtomicUsize,
}

pub fn home() -> Option<PathBuf> {
    let h = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    fs::canonicalize(h).ok()
}

const XCODE_PLACES: [&str; 5] = ["DerivedData", "iOS DeviceSupport", "watchOS DeviceSupport", "tvOS DeviceSupport", "visionOS DeviceSupport"];

/// Where Xcode keeps what it can make again. Searched as well as the chosen folder.
pub fn xcode_places(home: Option<&Path>) -> Vec<PathBuf> {
    let Some(xcode) = home.map(|h| h.join("Library/Developer/Xcode")) else { return vec![] };
    XCODE_PLACES.iter().map(|n| xcode.join(n)).filter(|p| is_real_dir(p)).collect()
}

struct Scan {
    progress: Arc<Progress>,
    tx: Sender<Event>,
    home: Option<PathBuf>,
    uses: OnceLock<Uses>,
    projects: Mutex<HashMap<PathBuf, Arc<OnceLock<(Option<SystemTime>, HashSet<String>)>>>>,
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
        let (own, links) = measure(&path, &self.progress.cancel);
        let size = own.with_links(&links);
        let cell = self.projects.lock().unwrap().entry(found.project.clone()).or_default().clone();
        let (changed, sources) = cell.get_or_init(|| {
            if self.stopped() || matches!(found.kind, Kind::Xcode | Kind::Device) {
                (fs::metadata(&found.marker).and_then(|m| m.modified()).ok(), HashSet::new())
            } else {
                sources(&found.project, &self.progress.cancel)
            }
        });
        // Used is used, whether the project changed or only what it built.
        let changed = (*changed).max(size.newest);
        let (git, locked) = match ask_git(&path, found.kind) {
            _ if size.holds_repo => (Git::None, Some(HOLDS_REPO)),
            _ if has_strangers(found.kind, &path) => (Git::None, Some(STRANGERS)),
            Ok(git) => (git, None),
            Err(why) => (Git::None, Some(why)),
        };
        if !self.stopped() {
            let home = self.home.as_deref();
            let uses = self.uses.get_or_init(|| Uses::now(home));
            let caution = if locked.is_some() { None } else { Doubts { found: &found, path: &path, size, git, uses, home, sources }.worst() };
            let of = if found.kind == Kind::Xcode { workspace(&found.marker) } else { None };
            // Only in Xcode's shared place: beside the project, a different path means the project was moved.
            let orphan = path.parent().and_then(Path::file_name).is_some_and(|n| n == "DerivedData") && of.as_deref().is_some_and(is_gone);
            let workspace = of.and_then(|w| Some(w.file_name()?.to_str()?.trim_end_matches(".xcodeproj").trim_end_matches(".xcworkspace").to_string()));
            let _ = self.tx.send(Event::Found(Box::new(Item { path, found, size, own, links, changed, locked, caution, orphan, workspace })));
        }
    }
}

/// The chosen folder and the places that a walk from it does not reach. A walk that passes through the
/// home folder leaves Library out.
fn starts(root: &Path, places: &[PathBuf], home: Option<&Path>) -> Vec<PathBuf> {
    let reached = |p: &Path| root.starts_with(p) || (p.starts_with(root) && !home.is_some_and(|h| h.starts_with(root)));
    std::iter::once(root.to_path_buf()).chain(places.iter().filter(|p| !reached(p)).cloned()).collect()
}

/// Scans `root` (already canonical) and `places`, and sends each finding as it is measured. Blocks until finished.
pub fn scan(root: &Path, places: &[PathBuf], progress: Arc<Progress>, tx: Sender<Event>) {
    scan_as(root, places, home(), OnceLock::new(), progress, tx);
}

fn scan_as(root: &Path, places: &[PathBuf], home: Option<PathBuf>, uses: OnceLock<Uses>, progress: Arc<Progress>, tx: Sender<Event>) {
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

/// Looks again right before a move, maybe hours after the search. Whoever ticked the folder has seen `shown`
/// and the age from `changed`, and nothing else.
pub fn look_again(path: &Path, found: &Match, shown: Option<&str>, changed: Option<SystemTime>, uses: &Uses, home: Option<&Path>) -> Result<(), String> {
    let go = AtomicBool::new(false);
    let git = ask_git(path, found.kind)?;
    let (latest, sources) = if matches!(found.kind, Kind::Xcode | Kind::Device) { (None, HashSet::new()) } else { sources(&found.project, &go) };
    let (own, links) = measure(path, &go);
    if latest.max(own.newest) > changed {
        return Err("It was used since the search. Scan again.".into());
    }
    match (Doubts { found, path, size: own.with_links(&links), git, uses, home, sources: &sources }).worst() {
        Some(now) if shown != Some(now.as_str()) => Err(format!("Something changed since the search. {now}")),
        _ => Ok(()),
    }
}

/// Every check that must hold at the moment a folder is moved.
pub fn check_before_move(path: &Path, kind: Kind, root: &Path, places: &[PathBuf], home: Option<&Path>) -> Result<(), String> {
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
    ask_git(path, kind)?;
    if measure(path, &AtomicBool::new(false)).0.holds_repo {
        return Err(HOLDS_REPO.into());
    }
    if has_strangers(kind, path) {
        return Err(STRANGERS.into());
    }
    Ok(())
}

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
fn reason(e: trash::Error) -> String {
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
fn in_bin(path: &Path) -> Result<bool, trash::Error> {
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
fn finder_put_back(from: &Path, to: &Path) -> Result<(), String> {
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

/// Folders in the home folder that people keep projects in.
pub fn likely_folders(home: Option<&Path>) -> Vec<PathBuf> {
    const NAMES: [&str; 9] = ["developer", "projects", "code", "dev", "src", "repos", "github", "workspace", "sites"];
    let all = home.and_then(|h| fs::read_dir(h).ok()).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = all.filter(|e| e.file_name().to_str().is_some_and(|n| NAMES.contains(&n.to_lowercase().as_str()))).map(|e| e.path()).filter(|p| is_real_dir(p)).collect();
    found.sort();
    found
}

/// Where the last folder is remembered, as one line of text.
fn memory() -> Option<PathBuf> {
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
    let bytes = ids.iter().map(|id| measure(&devices.join(id), &AtomicBool::new(false)).0.bytes).sum();
    (!ids.is_empty()).then_some((ids.len(), bytes))
}

pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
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

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
