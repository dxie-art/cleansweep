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

pub const OUTPUT_NAMES: [&str; 15] = [
    "node_modules", ".next", ".nuxt", ".svelte-kit", ".parcel-cache", "target", ".venv", "venv", "env", "build",
    ".gradle", "bin", "obj", ".dart_tool", ".build",
];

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

pub fn first_file(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().map(|n| dir.join(n)).find(|p| is_real_file(p))
}

pub fn file_with_extension(dir: &Path, extensions: &[&str]) -> Option<PathBuf> {
    entries(dir).map(|e| e.path()).find(|p| {
        p.extension().and_then(|x| x.to_str()).is_some_and(|x| extensions.iter().any(|w| x.eq_ignore_ascii_case(w)))
            && is_real_file(p)
    })
}

/// Caches that all projects share, beside their folders in Xcode's own DerivedData.
pub const SHARED_CACHES: [(&str, &str); 3] =
    [("ModuleCache.noindex", "Module cache"), ("CompilationCache.noindex", "Compilation cache"), ("SDKStatCaches.noindex", "SDK cache")];

/// `xcodebuild -derivedDataPath` makes a folder with any name, or uses one that is already there, even the
/// project itself. So Xcode must have written there which project it built, that project must lie elsewhere,
/// and beside Xcode's own two files there may only be folders. What is in those is looked at file by file.
pub fn is_xcode_data(dir: &Path) -> bool {
    const FILES: [&str; 3] = ["info.plist", "scm.plist", ".DS_Store"];
    let named = dir.parent().and_then(Path::file_name).is_some_and(|n| n == "DerivedData");
    let built = ["Build", "Index.noindex", "Index"].iter().any(|n| is_real_dir(&dir.join(n)));
    let elsewhere = || workspace(&dir.join("info.plist")).is_none_or(|w| !w.starts_with(dir) && !fs::canonicalize(&w).is_ok_and(|w| w.starts_with(dir)));
    let only_folders = || {
        fs::read_dir(dir).is_ok_and(|mut all| {
            all.all(|e| {
                e.is_ok_and(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let project = ends_in(&name, &[".xcodeproj", ".xcworkspace", ".playground", ".git", ".swiftpm"]);
                    FILES.contains(&name.as_str()) || (e.file_type().is_ok_and(|t| t.is_dir()) && !project)
                })
            })
        })
    };
    says_workspace(dir) && (named || is_real_dir(&dir.join("Logs"))) && built && elsewhere() && only_folders()
}
pub fn says_workspace(dir: &Path) -> bool {
    let info = dir.join("info.plist");
    is_real_file(&info) && fs::metadata(&info).is_ok_and(|m| m.len() < 1_000_000) && fs::read(&info).is_ok_and(|b| b.windows(13).any(|w| w == b"WorkspacePath"))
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

pub const XCODE_PLACES: [&str; 5] = ["DerivedData", "iOS DeviceSupport", "watchOS DeviceSupport", "tvOS DeviceSupport", "visionOS DeviceSupport"];

/// Where Xcode keeps what it can make again. Searched as well as the chosen folder.
pub fn xcode_places(home: Option<&Path>) -> Vec<PathBuf> {
    let Some(xcode) = home.map(|h| h.join("Library/Developer/Xcode")) else { return vec![] };
    XCODE_PLACES.iter().map(|n| xcode.join(n)).filter(|p| is_real_dir(p)).collect()
}
