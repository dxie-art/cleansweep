//! Is this folder build output, and whose? The marker file beside it decides, not its name.

use std::fs;
use std::path::{Path, PathBuf};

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
    /// Kept by Xcode itself, so that there is no project of files around it.
    pub fn of_xcode(self) -> bool {
        matches!(self, Kind::Xcode | Kind::Device)
    }
    pub fn label(self) -> &'static str {
        self.words().0
    }
    /// How to make it again.
    pub fn rebuild(self) -> &'static str {
        self.words().1
    }
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Kind::Node => ("Node packages", "Run your package manager's install (npm, pnpm, yarn or bun)"),
            Kind::Web => ("Web builds", "Run the project's build or dev script"),
            Kind::Rust => ("Rust", "cargo build"),
            Kind::Python => ("Python env", "Create the environment again, then reinstall its requirements"),
            Kind::Gradle => ("Gradle", "gradlew build"),
            Kind::Maven => ("Maven", "mvn package"),
            Kind::DotNet => (".NET", "dotnet build"),
            Kind::Flutter => ("Flutter", "flutter pub get, then flutter build"),
            Kind::Swift => ("Swift package", "swift build"),
            Kind::Xcode => ("Xcode data", "Build the project in Xcode"),
            Kind::Device => ("Device support", "Connect the device to Xcode again"),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Match {
    pub kind: Kind,
    pub project: PathBuf,
    pub marker: PathBuf,
}

/// What lies in a folder, without what cannot be read.
pub fn entries(dir: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(dir).into_iter().flatten().flatten()
}

pub fn ends_in(name: &str, endings: &[&str]) -> bool {
    endings.iter().any(|e| name.ends_with(e))
}

pub fn is_real_file(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

pub fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// The first of `names` that is a file in `dir`.
pub fn first_file(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().map(|n| dir.join(n)).find(|p| is_real_file(p))
}

/// Caches that all projects share, beside their folders in Xcode's own DerivedData.
pub const SHARED_CACHES: [(&str, &str); 3] =
    [("ModuleCache.noindex", "Module cache"), ("CompilationCache.noindex", "Compilation cache"), ("SDKStatCaches.noindex", "SDK cache")];

/// Whether Xcode wrote there which project it built.
fn says_workspace(dir: &Path) -> bool {
    let info = dir.join("info.plist");
    fs::symlink_metadata(&info).is_ok_and(|m| m.is_file() && m.len() < 1_000_000) && fs::read(&info).is_ok_and(|b| b.windows(13).any(|w| w == b"WorkspacePath"))
}

/// `xcodebuild -derivedDataPath` makes a folder with any name, or uses one that is already there, even the
/// project itself. So the project must lie elsewhere, and beside Xcode's own two files there may only be
/// folders. What is in those is looked at file by file.
fn only_xcodes(dir: &Path) -> bool {
    let has = |names: &[&str]| names.iter().any(|n| is_real_dir(&dir.join(n)));
    let named = dir.parent().and_then(Path::file_name).is_some_and(|n| n == "DerivedData");
    let elsewhere = || workspace(&dir.join("info.plist")).is_none_or(|w| !w.starts_with(dir) && !fs::canonicalize(&w).is_ok_and(|w| w.starts_with(dir)));
    let expected = |e: fs::DirEntry| {
        let name = e.file_name().to_string_lossy().into_owned();
        ["info.plist", "scm.plist", ".DS_Store"].contains(&name.as_str())
            || (e.file_type().is_ok_and(|t| t.is_dir()) && !ends_in(&name, &[".xcodeproj", ".xcworkspace", ".playground", ".git", ".swiftpm"]))
    };
    (named || has(&["Logs"])) && has(&["Build", "Index.noindex", "Index"]) && elsewhere() && fs::read_dir(dir).is_ok_and(|mut all| all.all(|e| e.is_ok_and(expected)))
}

/// Whether the project of Xcode's build data was deleted. A disk that is not connected does not count.
pub fn is_gone(project: &Path) -> bool {
    let missing = |p: &Path| fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let disk = project.strip_prefix("/Volumes").ok().and_then(|p| p.iter().next()).map(|n| Path::new("/Volumes").join(n));
    missing(project) && !disk.is_some_and(|d| missing(&d))
}

/// The project that Xcode's build data belongs to, as Xcode wrote it down.
pub fn workspace(info: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(info).ok()?;
    let value = text.split_once("<key>WorkspacePath</key>")?.1.split_once("<string>")?.1.split_once("</string>")?.0;
    Some(PathBuf::from(value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")))
}

/// Decides whether `dir` is build output. The name only nominates a folder; the marker file decides.
pub fn classify(dir: &Path) -> Option<Match> {
    let (name, parent) = (dir.file_name()?.to_str()?, dir.parent()?);
    let place = parent.file_name().filter(|_| parent.parent().is_some_and(|x| x.ends_with("Library/Developer/Xcode"))).and_then(|n| n.to_str()).unwrap_or("");
    let found = |kind, project: &Path, marker| is_real_dir(dir).then(|| Match { kind, project: project.to_path_buf(), marker });
    if place == "DerivedData" && SHARED_CACHES.iter().any(|c| c.0 == name) {
        return found(Kind::Xcode, dir, dir.to_path_buf());
    }
    if place.ends_with(" DeviceSupport") && is_real_dir(&dir.join("Symbols")) {
        return found(Kind::Device, dir, dir.join("Symbols"));
    }
    // Xcode owns its own place. Anywhere else, one file that is not Xcode's is enough to say no.
    let (kind, project, marker) = if says_workspace(dir) && (place == "DerivedData" || only_xcodes(dir)) {
        (Kind::Xcode, dir, dir.join("info.plist"))
    } else {
        let (kind, marker) = by_name(name, dir, parent)?;
        (kind, parent, marker)
    };
    found(kind, project, marker).filter(|_| !dir.join(".git").exists())
}
/// What a folder with this name is, if the right file lies beside it.
fn by_name(name: &str, dir: &Path, parent: &Path) -> Option<(Kind, PathBuf)> {
    const GRADLE: [&str; 4] = ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"];
    let beside = |kind, names: &[&str]| first_file(parent, names).map(|m| (kind, m));
    let dotnet = |p: &PathBuf| p.extension().and_then(|x| x.to_str()).is_some_and(|x| ["csproj", "fsproj", "vbproj"].contains(&x.to_ascii_lowercase().as_str())) && is_real_file(p);
    match name {
        "node_modules" => beside(Kind::Node, &["package.json"]),
        ".next" | ".nuxt" | ".svelte-kit" | ".parcel-cache" => beside(Kind::Web, &["package.json"]),
        "target" => beside(Kind::Rust, &["Cargo.toml"]).or_else(|| beside(Kind::Maven, &["pom.xml"])),
        ".venv" | "venv" | "env" => first_file(dir, &["pyvenv.cfg"]).map(|m| (Kind::Python, m)),
        "build" => beside(Kind::Gradle, &GRADLE).or_else(|| beside(Kind::Flutter, &["pubspec.yaml"])),
        ".gradle" => beside(Kind::Gradle, &GRADLE),
        "bin" | "obj" => entries(parent).map(|e| e.path()).find(dotnet).map(|m| (Kind::DotNet, m)),
        ".dart_tool" => beside(Kind::Flutter, &["pubspec.yaml"]),
        ".build" => beside(Kind::Swift, &["Package.swift"]),
        _ => None,
    }
}

pub const XCODE_PLACES: [&str; 5] = ["DerivedData", "iOS DeviceSupport", "watchOS DeviceSupport", "tvOS DeviceSupport", "visionOS DeviceSupport"];

/// Where Xcode keeps what it can make again. Searched as well as the chosen folder.
pub fn xcode_places(home: Option<&Path>) -> Vec<PathBuf> {
    let Some(xcode) = home.map(|h| h.join("Library/Developer/Xcode")) else { return vec![] };
    XCODE_PLACES.iter().map(|n| xcode.join(n)).filter(|p| is_real_dir(p)).collect()
}
