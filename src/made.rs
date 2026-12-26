//! Which file in a build folder did no build make?
//!
//! Tools leave traces: a list of what they installed, the moment they did it, or a fixed layout. A file that
//! none of these explains is someone's own, and the folder is not selected. Builds also write their files in
//! company, while people add one at a time. The rules come from the output of real tools, and
//! `.github/real-projects.sh` makes that output again to test them.

use crate::kind::Kind;
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Files that people make and build tools do not, wherever they lie.
const PERSONAL: [&str; 42] = [
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "pages", "numbers", "psd", "ai", "indd", "sketch", "fig", "xd", "afdesign", "afphoto", "blend", "heic", "cr2", "nef",
    "dng", "mov", "mp4", "m4v", "avi", "mkv", "m4a", "wav", "aiff", "ipynb", "eml", "epub", "one", "vsdx", "kdbx", "pst", "gpx", "raw",
];
/// Files that both make. They count where no tool is known to put them, unless the project has one of the same name.
const EITHER: [&str; 60] = [
    "txt", "md", "markdown", "csv", "tsv", "pdf", "png", "jpg", "jpeg", "gif", "webp", "tiff", "bmp", "svg", "mp3", "json", "yaml", "yml", "toml", "ini", "cfg", "conf", "xml", "html", "htm", "css",
    "log", "sql", "py", "js", "mjs", "ts", "tsx", "jsx", "rs", "swift", "java", "kt", "cs", "vb", "fs", "c", "h", "cpp", "hpp", "go", "rb", "php", "sh", "bat", "ps1", "dmg", "7z", "bak", "zip", "tar", "gz", "tgz", "rar", "xz",
];
/// How much later than its installation a file may come and still belong to it. The tools write their record
/// last, or within seconds.
const LATER: Duration = Duration::from_secs(60);
/// How near in time the next machine-made file must be.
const COMPANY: Duration = Duration::from_secs(60);

struct File {
    path: PathBuf,
    /// The path inside the build folder, in lower case.
    parts: Vec<String>,
    meta: Metadata,
}
impl File {
    fn name(&self) -> &str {
        self.parts.last().map_or("", String::as_str)
    }
    fn ends(&self) -> &str {
        self.name().rsplit_once('.').map_or("", |n| if n.0.is_empty() { "" } else { n.1 })
    }
    fn personal(&self) -> bool {
        PERSONAL.contains(&self.ends())
    }
    fn either(&self) -> bool {
        self.personal() || EITHER.contains(&self.ends())
    }
    fn in_any(&self, folders: &[&str]) -> bool {
        self.parts[..self.parts.len() - 1].iter().any(|p| folders.contains(&p.as_str()))
    }
    fn newer_than(&self, moment: SystemTime) -> bool {
        arrived(&self.meta).is_some_and(|m| m > moment + LATER)
    }
    #[cfg(unix)]
    fn runs(&self) -> bool {
        use std::os::unix::fs::PermissionsExt;
        self.meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    fn runs(&self) -> bool {
        false
    }
}

/// When the file came to be in its place. A copy keeps the date of the original, but the system also notes when
/// the copy arrived. Files that share their content with other folders are noted for all of them at once, so
/// for those only the date of the content counts.
fn arrived(m: &Metadata) -> Option<SystemTime> {
    #[cfg(unix)]
    let noted = {
        use std::os::unix::fs::MetadataExt;
        (m.nlink() == 1).then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(m.ctime().max(0) as u64))
    };
    #[cfg(not(unix))]
    let noted = m.created().ok();
    m.modified().ok().max(noted)
}

/// Files that tools also write alone, long after a build: they keep no company, and are company for others.
fn by_machine(kind: Kind, f: &File) -> bool {
    const REPORTS: [&str; 9] = ["reports", "surefire-reports", "failsafe-reports", "test-results", "site", "jacoco", "criterion", "nextest", "apidocs"];
    const OUTPUT: [&str; 33] = [
        "o", "d", "rlib", "rmeta", "so", "dylib", "dll", "exe", "pdb", "a", "lib", "timestamp", "class", "dex", "lst", "bin", "lock", "jar", "aar", "probe", "cache", "stamp", "dill", "swiftmodule", "swiftdeps", "dia", "swiftdoc",
        "tab", "properties", "options", "idx", "snapshot", "pcm",
    ];
    // The results of tests and measurements, made again without building anything.
    if f.in_any(&REPORTS) && ["xml", "html", "json", "svg"].contains(&f.ends()) {
        return true;
    }
    match kind {
        // A site being worked on is written in pieces, at any moment.
        Kind::Web => !f.either() || (["js", "mjs", "json", "ts", "css", "html"].contains(&f.ends()) && web_own(f)),
        Kind::Swift => OUTPUT.contains(&f.ends()) || f.name().starts_with("swift-version-") || (["json", "yaml"].contains(&f.ends()) && notes(f)),
        // Xcode looks through the project whenever it is open, and notes what it finds.
        Kind::Xcode => !f.either(),
        _ => OUTPUT.contains(&f.ends()) || [".rustc_info.json", ".rustdoc_fingerprint.json", "cachedir.tag"].contains(&f.name()),
    }
}

/// The first file in `dir` that nothing explains, as a path inside it. `sources` are the names of the
/// project's own files, in lower case: tools copy those.
pub fn by_hand(kind: Kind, dir: &Path, sources: &HashSet<String>) -> Option<String> {
    let judge: Box<dyn Fn(&File) -> bool> = match kind {
        Kind::Node => {
            if let Some(name) = not_installed(dir) {
                return Some(name);
            }
            let installed = installed_at(dir);
            Box::new(move |f| node(f, installed))
        }
        Kind::Python => {
            let records = Records::read(dir);
            Box::new(move |f| records.explains(f))
        }
        Kind::Rust => Box::new(rust),
        Kind::Maven => Box::new(maven),
        Kind::DotNet => Box::new(dotnet),
        // Gradle's own notes in .gradle, never a file for people.
        Kind::Gradle if dir.ends_with(".gradle") => Box::new(|f| !f.either()),
        Kind::Gradle | Kind::Flutter => Box::new(gradle),
        Kind::Swift => Box::new(swift),
        Kind::Web => Box::new(|f| web(f, sources)),
        // A cache that all of Xcode's projects share: nothing in it is for people.
        Kind::Xcode if dir.to_string_lossy().ends_with(".noindex") => Box::new(|f| !f.either()),
        Kind::Xcode => Box::new(xcode),
        // Copied from the device as a whole.
        Kind::Device => return None,
    };
    // Packages come with everything, and have a record that says when. In a cache, every file comes alone.
    let packages = matches!(kind, Kind::Node | Kind::Python);
    let company = !packages && !dir.to_string_lossy().ends_with(".noindex") && !dir.ends_with(".gradle");
    let name = |f: &File| Some(f.path.strip_prefix(dir).unwrap_or(&f.path).to_string_lossy().replace('\\', "/"));
    let (mut machines, mut others) = (vec![], vec![]);
    let mut stack = vec![(dir.to_path_buf(), vec![])];
    while let Some((folder, parts)) = stack.pop() {
        for e in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
            let raw = e.file_name().to_string_lossy().to_lowercase();
            let mut parts: Vec<String> = parts.clone();
            parts.push(raw.clone());
            if meta.is_dir() {
                stack.push((e.path(), parts));
            } else if meta.is_file() && ![".ds_store", "thumbs.db", "desktop.ini"].contains(&raw.as_str()) {
                let f = File { path: e.path(), parts, meta };
                if !judge(&f) && (packages || !sources.contains(f.name())) {
                    return name(&f);
                }
                if company {
                    if by_machine(kind, &f) { machines.extend(arrived(&f.meta)) } else { others.push(f) }
                }
            }
        }
    }
    machines.sort();
    let alone = |f: &&File| {
        let Some(at) = arrived(&f.meta) else { return true };
        let n = machines.partition_point(|m| *m < at);
        let near = |m: Option<&SystemTime>| m.is_some_and(|m| m.duration_since(at).unwrap_or_else(|e| e.duration()) <= COMPANY);
        !near(machines.get(n)) && !near(n.checked_sub(1).and_then(|n| machines.get(n)))
    };
    // An output without a single machine-made file has nothing to compare with, and was judged by its layout.
    others.iter().filter(|_| !machines.is_empty()).find(alone).and_then(name)
}

// ---- Node

const NODE_RECORDS: [&str; 3] = [".package-lock.json", ".yarn-integrity", ".modules.yaml"];

/// When the packages were installed. Bun keeps no record, but writes every package at that moment.
fn installed_at(dir: &Path) -> Option<SystemTime> {
    let written = |p: PathBuf| fs::metadata(p).ok().and_then(|m| arrived(&m));
    if let Some(t) = NODE_RECORDS.iter().find_map(|r| written(dir.join(r))) {
        return Some(t);
    }
    let all = fs::read_dir(dir).ok()?.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.'));
    all.filter_map(|e| written(e.path().join("package.json"))).max()
}

/// A folder among the packages that the lockfile does not know. People put their own code there too.
fn not_installed(dir: &Path) -> Option<String> {
    const LOCKS: [&str; 6] = ["package-lock.json", "npm-shrinkwrap.json", "yarn.lock", "pnpm-lock.yaml", "bun.lock", "bun.lockb"];
    let project = dir.parent()?;
    // In a workspace, the lockfile is further up.
    let lock = project.ancestors().take(6).find_map(|p| LOCKS.iter().find_map(|l| fs::read(p.join(l)).ok()))?;
    let known = String::from_utf8_lossy(&lock);
    let listed = |name: &str| known.match_indices(name).any(|(n, _)| {
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.'));
        edge(known[..n].chars().next_back()) && edge(known[n + name.len()..].chars().next())
    });
    for e in fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        if kind.is_file() {
            return Some(name);
        }
        if name.starts_with('@') {
            for inner in fs::read_dir(e.path()).into_iter().flatten().flatten() {
                let full = format!("{name}/{}", inner.file_name().to_string_lossy());
                if !inner.file_type().is_ok_and(|t| t.is_symlink()) && !listed(&full) {
                    return Some(full);
                }
            }
        } else if !listed(&name) {
            return Some(name);
        }
    }
    None
}

fn node(f: &File, installed: Option<SystemTime>) -> bool {
    let top = f.parts[0].as_str();
    if top == ".bin" {
        return ["", "cmd", "ps1", "exe", "bunx"].contains(&f.ends());
    }
    // Tools keep their caches here, and write to them at any time.
    if top.starts_with('.') && top != ".pnpm" && top != ".bun" {
        return !f.personal();
    }
    // Native parts can be compiled again later.
    f.in_any(&[".cache"]) || matches!(f.ends(), "node" | "o" | "d" | "a") || installed.is_some_and(|t| !f.newer_than(t))
}

// ---- Python

/// What `pip` and `uv` wrote down about every package: its files, and when.
struct Records {
    files: HashSet<PathBuf>,
    last: Option<SystemTime>,
}
impl Records {
    fn read(dir: &Path) -> Records {
        let mut all = Records { files: HashSet::new(), last: None };
        let mut places = vec![dir.join("Lib/site-packages")];
        for lib in ["lib", "lib64"] {
            places.extend(fs::read_dir(dir.join(lib)).into_iter().flatten().flatten().map(|e| e.path().join("site-packages")));
        }
        for site in places {
            for e in fs::read_dir(&site).into_iter().flatten().flatten() {
                let record = e.path().join("RECORD");
                let Ok(text) = fs::read_to_string(&record) else { continue };
                all.last = all.last.max(fs::metadata(&record).ok().and_then(|m| arrived(&m)));
                for row in text.lines() {
                    let name = match row.strip_prefix('"') {
                        Some(rest) => rest.split('"').next().unwrap_or(rest),
                        None => row.split(',').next().unwrap_or(row),
                    };
                    all.files.insert(key(&site.join(name)));
                }
            }
        }
        all
    }
    fn explains(&self, f: &File) -> bool {
        const OWN: [&str; 9] = ["pyvenv.cfg", ".gitignore", "cachedir.tag", ".lock", "pip-selfcheck.json", "_virtualenv.py", "_virtualenv.pth", "distutils-precedence.pth", "easy-install.pth"];
        if f.ends() == "pyc" {
            return true;
        }
        if self.files.contains(&key(&f.path)) {
            return !self.last.is_some_and(|t| f.newer_than(t));
        }
        let scripts = f.parts.len() == 2 && ["bin", "scripts"].contains(&f.parts[0].as_str());
        let stem = f.name().split('.').next().unwrap_or("");
        OWN.contains(&f.name()) || (scripts && (stem.starts_with("python") || ["activate", "activate_this", "deactivate", "pydoc"].contains(&stem)))
    }
}
/// A path without its detours, in one spelling.
fn key(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        if c == Component::ParentDir { out.pop(); } else if c != Component::CurDir { out.push(c); }
    }
    PathBuf::from(out.to_string_lossy().replace("/lib64/", "/lib/").to_lowercase())
}

// ---- Compiled languages

fn rust(f: &File) -> bool {
    const TOOLS: [&str; 10] = ["doc", "package", "tmp", "criterion", "nextest", "rust-analyzer", "cxxbridge", "miri", "wheels", "semver-checks"];
    const INSIDE: [&str; 7] = ["build", "deps", "incremental", "examples", ".fingerprint", "native", "bundle"];
    const MADE: [&str; 17] = ["d", "rlib", "rmeta", "so", "dylib", "dll", "lib", "a", "exe", "pdb", "exp", "wasm", "o", "dwp", "cargo-lock", "cargo-build-lock", "cargo-artifact-lock"];
    let top = f.parts[0].as_str();
    if f.parts.len() == 1 {
        return [".rustc_info.json", ".rustdoc_fingerprint.json", ".future-incompat-report.json", "cachedir.tag"].contains(&top);
    }
    if TOOLS.contains(&top) || top.starts_with("flycheck") || top.starts_with("llvm-cov") {
        return !f.personal();
    }
    // [target triple/]profile/...
    let rest = if top.matches('-').count() >= 2 { &f.parts[1..] } else { &f.parts[..] };
    if rest.len() > 2 {
        return !f.personal() && (INSIDE.contains(&rest[1].as_str()) || rest[1].ends_with(".dsym"));
    }
    let name = f.name();
    MADE.contains(&f.ends()) || [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"].contains(&name) || (!name.contains('.') && f.runs())
}

fn maven(f: &File) -> bool {
    const TOOLS: [&str; 16] = [
        "generated-sources", "generated-test-sources", "maven-archiver", "maven-status", "surefire-reports", "failsafe-reports", "site", "apidocs", "reports", "antrun", "jacoco", "quarkus-app", "javadoc-bundle-options",
        "archive-tmp", "dependency", "dependency-maven-plugin-markers",
    ];
    if f.in_any(&TOOLS) || f.in_any(&["meta-inf"]) {
        return !f.personal();
    }
    // A packed release lies beside the program it packs: shop-1.4-bin.zip and shop-1.4.jar.
    if f.parts.len() == 1 && ["zip", "tar", "gz", "tgz"].contains(&f.ends()) {
        let beside = f.path.parent().and_then(|p| fs::read_dir(p).ok()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase());
        let programs = beside.filter_map(|n| ["jar", "war", "ear"].iter().find_map(|x| n.strip_suffix(&format!(".{x}")).map(str::to_string)));
        return programs.into_iter().any(|p| f.name().starts_with(&p));
    }
    ["class", "jar", "war", "ear", "aar", "original", "exec", "asc", "sha1", "md5", "lst", "kotlin_module"].contains(&f.ends()) || !f.either()
}

fn gradle(f: &File) -> bool {
    const TOOLS: [&str; 24] = [
        "classes", "docs", "scripts", "generated", "tmp", "reports", "test-results", "outputs", "intermediates", "kotlin", "jacoco", "publications", "kspcaches", "native", "buildoutputcleanup", "vcs-1", "flutter_assets",
        "ios", "macos", "web", "windows", "linux", "native_assets", "unit_test_assets",
    ];
    let archives = f.in_any(&["libs", "distributions"]) && ["jar", "war", "aar", "zip", "tar", "tgz", "gz", "klib", "module", "pom"].contains(&f.ends());
    // An installed program is a copy: its scripts and libraries.
    archives || (f.in_any(&["install", "meta-inf"]) && !f.personal()) || if f.in_any(&TOOLS) { !f.personal() } else { !f.either() }
}

/// Swift's own notes: beside its folders, and in the one named after the machine and the kind of build.
fn notes(f: &File) -> bool {
    match f.parts.len() {
        1 => f.name() == "workspace-state.json" || f.ends() == "yaml",
        n => (n <= 3 || f.in_any(&["modules"])) && f.parts[0].matches('-').count() >= 2,
    }
}
fn swift(f: &File) -> bool {
    const TOOLS: [&str; 9] = ["checkouts", "repositories", "artifacts", "registry", "prebuilts", "plugins", "index", "index-build", "modulecache"];
    let made = f.in_any(&TOOLS) || f.parts[..f.parts.len() - 1].iter().any(|p| [".build", ".bundle", ".resources", ".dsym", ".xctest", ".product", ".noindex"].iter().any(|e| p.ends_with(e)));
    if f.name().starts_with("swift-version-") && f.ends() == "txt" {
        return true;
    }
    if made { !f.personal() || f.in_any(&["checkouts", "repositories"]) } else { !f.either() || (["json", "yaml"].contains(&f.ends()) && notes(f)) }
}

fn dotnet(f: &File) -> bool {
    let name = f.name();
    if f.in_any(&["refs", "ref", "runtimes", "generated", "staticwebassets", "scopedcss", "nuget"]) {
        return !f.personal();
    }
    let settings = [".deps.json", ".runtimeconfig.json", ".runtimeconfig.dev.json", ".sourcelink.json", ".assets.json", ".dgspec.json", ".nuget.cache", ".filelistabsolute.txt"].iter().any(|e| name.ends_with(e))
        || name.contains("staticwebassets")
        || name.starts_with("publishoutputs.")
        || name.contains(".nuget.g.")
        || name == "rpswa.dswa.cache.json"
        || (f.ends() == "cs" && ["assemblyinfo", "assemblyattributes", ".g.", "globalusings"].iter().any(|w| name.contains(w)));
    // The documentation of a library has its name.
    let about_library = f.ends() == "xml" && f.path.with_extension("dll").exists();
    settings || about_library || !f.either()
}

/// Where Next, Nuxt, SvelteKit and Parcel write, and the names of what lies beside those folders.
fn web_own(f: &File) -> bool {
    const FOLDERS: [&str; 13] = ["static", "server", "cache", "types", "client", "output", "diagnostics", "standalone", "dev", "analyze", "dist", "generated", "build"];
    const NAMES: [&str; 12] = [
        "package.json", "tsconfig.json", "jsconfig.json", "export-marker.json", "export-detail.json", "required-server-files.json", "required-server-files.js", "nuxt.json", "nuxt.d.ts", "ambient.d.ts", "non-ambient.d.ts",
        "routes.d.ts",
    ];
    let name = f.name();
    f.in_any(&FOLDERS) || (f.parts.len() == 1 && (name.contains("manifest") || name.ends_with(".nft.json") || NAMES.contains(&name)))
}
fn web(f: &File, sources: &HashSet<String>) -> bool {
    if f.personal() {
        // A picture or film of the site gets a code into its name: film.a1b2c3d4.mov.
        let plain = f.name().split('.').next().map(|n| format!("{n}.{}", f.ends())).unwrap_or_default();
        return f.name().matches('.').count() > 1 && sources.contains(&plain);
    }
    // Beside its code, a website build has pictures, packed caches and the licences of what it uses.
    let known = match f.ends() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" => f.in_any(&["static", "client", "media", "output"]),
        "gz" => f.in_any(&["cache"]),
        "txt" => f.name().contains("license"),
        "js" | "mjs" | "json" | "ts" | "css" | "html" | "xml" => true,
        _ => false,
    };
    !f.either() || (known && web_own(f))
}

fn xcode(f: &File) -> bool {
    const BUNDLES: [&str; 11] = [".app", ".framework", ".bundle", ".xctest", ".swiftmodule", ".dsym", ".appex", ".xcframework", ".doccarchive", ".xcresult", ".docc"];
    const OWN: [&str; 7] = ["build", "logs", "index", "modulecache", "sourcepackages", "textindex", "testresults"];
    if f.parts.len() == 1 {
        return ["info.plist", "scm.plist"].contains(&f.name());
    }
    let folders = &f.parts[..f.parts.len() - 1];
    let bundle = folders.iter().any(|p| BUNDLES.iter().any(|e| p.ends_with(e)));
    if f.in_any(&["sourcepackages"]) || bundle {
        return true;
    }
    if folders.iter().any(|p| p.ends_with(".noindex")) || f.in_any(&["logs", "index", "modulecache", "textindex", "include", "testresults"]) {
        return !f.personal();
    }
    // A folder that Xcode is not known to make: only what machines write is taken for its own.
    if !OWN.contains(&f.parts[0].as_str()) {
        return by_machine(Kind::Xcode, f);
    }
    !f.either()
}
