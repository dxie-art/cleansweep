use crate::{kind::*, made::Judge, safe::*, scan::*, size::*, system::*, trash::*};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

/// What the search found.
fn listed(rx: Receiver<Event>) -> Vec<Arc<Item>> {
    rx.into_iter().filter_map(|e| if let Event::Found(i) = e { Some(i) } else { None }).collect()
}
/// The checks before a move that do not depend on what the search saw, for any folder.
fn check(path: &Path, kind: Kind, root: &Path, places: &[PathBuf], home: Option<&Path>) -> Result<(), String> {
    let found = Match { kind, project: path.to_path_buf(), marker: path.to_path_buf() };
    let item = Item { path: path.to_path_buf(), found, size: Size::default(), own: Size::default(), links: Links::new(), changed: None, locked: None, caution: None, orphan: false, workspace: None };
    check_before_move(&item, root, places, home, None)
}
fn by_hand(kind: Kind, dir: &Path, sources: &HashSet<String>) -> Option<String> {
    let mut judge = Judge::new(kind, dir, sources);
    measure(dir, &AtomicBool::new(false), |f| judge.see(f));
    judge.verdict()
}

struct Tree(PathBuf);
impl Tree {
    fn new(name: &str) -> Tree {
        let p = fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("cleansweep-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tree(p)
    }
    fn put(&self, rel: &str, bytes: usize, days: u64) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![1u8; bytes]).unwrap();
        let t = SystemTime::now() - Duration::from_secs(days * 86_400 + 60);
        File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        p
    }
    fn scan(&self) -> Vec<Arc<Item>> {
        let (tx, rx) = channel();
        scan(&self.0, &[], home(), OnceLock::new(), Arc::default(), tx);
        let mut v = listed(rx);
        v.sort_by(|a, b| a.path.cmp(&b.path));
        v
    }
    /// A scan with nothing running, so that the machine it runs on has no say.
    fn scan_alone(&self) -> Vec<Arc<Item>> {
        self.scan_from(&self.0, None)
    }
    fn scan_from(&self, root: &Path, home: Option<&Path>) -> Vec<Arc<Item>> {
        let (tx, rx) = channel();
        let uses = OnceLock::new();
        let _ = uses.set(Uses::default());
        scan(root, &xcode_places(home), home.map(Path::to_path_buf), uses, Arc::default(), tx);
        let mut v = listed(rx);
        v.sort_by(|a, b| a.path.cmp(&b.path));
        v
    }
    fn git(&self, dir: &str, args: &[&str]) {
        let all = [&["-c", "user.name=T", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"], args].concat();
        assert!(git(&self.0.join(dir), &all).unwrap().status.success(), "{dir} {args:?}");
    }
    fn found(&self) -> Vec<String> {
        self.scan().iter().map(|i| i.path.strip_prefix(&self.0).unwrap().to_string_lossy().replace('\\', "/")).collect()
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn finds_each_type_beside_its_marker() {
    let t = Tree::new("types");
    for f in [
        "a/package.json", "a/node_modules/x/package.json", "a/.next/o", "b/Cargo.toml", "b/target/o", "c/pom.xml", "c/target/o",
        "d/.venv/pyvenv.cfg", "e/build.gradle.kts", "e/build/o", "e/.gradle/o", "f/App.csproj", "f/bin/o", "f/obj/o",
        "g/pubspec.yaml", "g/build/o", "h/Package.swift", "h/.build/o", "DerivedData/App-abc/info.plist", "DerivedData/App-abc/Build/x",
    ] {
        t.put(f, 1, 1);
    }
    fs::write(t.0.join("DerivedData/App-abc/info.plist"), info_plist("/no/such")).unwrap();
    let kinds: Vec<Kind> = t.scan().iter().map(|i| i.found.kind).collect();
    use Kind::*;
    assert_eq!(kinds, [Xcode, Web, Node, Rust, Maven, Python, Gradle, Gradle, DotNet, DotNet, Flutter, Swift]);
}

#[test]
fn ignores_look_alikes() {
    let t = Tree::new("lookalikes");
    for f in [
        "photos/build/me.jpg", "archery/target/score.txt", "scripts/bin/run.sh", "notes/obj/a.txt", "x/node_modules/lib/index.js",
        "x/env/production.txt", "y/venv/readme.txt", "z/.next/a", "DerivedData/ModuleCache/a", "w/Target/a", "w/Cargo.toml/target/a",
    ] {
        t.put(f, 1, 1);
    }
    fs::create_dir_all(t.0.join("dirmarker/package.json")).unwrap();
    t.put("dirmarker/node_modules/a", 1, 1);
    t.put("file/package.json", 1, 1);
    t.put("file/node_modules", 1, 1);
    t.put("clone/Cargo.toml", 1, 1);
    t.put("clone/target/.git/HEAD", 1, 1);
    assert_eq!(t.found(), Vec::<String>::new());
}

#[test]
fn does_not_descend_into_output_or_program_folders() {
    let t = Tree::new("descend");
    t.put("a/package.json", 1, 1);
    t.put("a/node_modules/b/package.json", 1, 1);
    t.put("a/node_modules/b/node_modules/c.js", 1, 1);
    t.put(".editor/ext/package.json", 1, 1);
    t.put(".editor/ext/node_modules/c.js", 1, 1);
    assert_eq!(t.found(), ["a/node_modules"]);
}

#[test]
fn age_counts_the_last_change_and_the_last_build() {
    let t = Tree::new("age");
    t.put("a/Cargo.toml", 1, 400);
    t.put("a/src/main.rs", 1, 120);
    t.put("a/target/old.o", 1, 390);
    t.put("b/package.json", 1, 300);
    t.put("b/node_modules/fresh.js", 1, 2);
    let days: Vec<_> = t.scan().iter().map(|i| i.days(SystemTime::now())).collect();
    assert_eq!(days, [Some(120), Some(2)]);
}

#[test]
fn future_dates_count_as_today() {
    let now = SystemTime::now();
    assert_eq!(days_since(now + Duration::from_secs(9_999_999), now), 0);
    assert_eq!(days_since(now - Duration::from_secs(86_399), now), 0);
    assert_eq!(days_since(now - Duration::from_secs(86_400), now), 1);
}

#[test]
fn human_sizes() {
    assert_eq!(human(0), "0 KB");
    assert_eq!(human(999_000), "999 KB");
    assert_eq!(human(999_600), "1.0 MB");
    assert_eq!(human(1_500_000), "1.5 MB");
    assert_eq!(human(123_456_789), "123 MB");
    assert_eq!(human(2_340_000_000), "2.3 GB");
}

#[test]
fn repositories_inside_output_lock_it() {
    let t = Tree::new("nested");
    t.put("p/.venv/pyvenv.cfg", 1, 200);
    t.put("p/.venv/src/mylib/.git/HEAD", 1, 1);
    t.put("s/Package.swift", 1, 1);
    t.put("s/.build/checkouts/dep/.git/HEAD", 1, 1);
    t.put("s/.build/checkouts/dep/vendor/inner/.git", 1, 1);
    let locked: Vec<_> = t.scan().iter().map(|i| i.locked.is_some()).collect();
    assert_eq!(locked, [true, false]);
    assert!(check(&t.0.join("p/.venv"), Kind::Python, &t.0, &[], None).unwrap_err().contains("repository inside"));
}

#[test]
fn sample_bin_takes_only_sample_folders() {
    let t = Tree::new("samplebin");
    let mine = t.put("mine/node_modules/x", 1, 1);
    fs::create_dir_all(t.0.join("sample/code")).unwrap();
    assert!(crate::demo::move_to_sample_bin(&t.0.join("sample/code"), &t.0.join("mine/node_modules")).is_err());
    assert!(mine.exists());
}

#[cfg(unix)]
#[test]
fn hard_links_count_once_and_links_are_not_followed() {
    let t = Tree::new("links");
    let a = t.put("p/node_modules/a", 40_960, 1);
    fs::hard_link(&a, t.0.join("p/node_modules/b")).unwrap();
    let store = t.put("store/c", 81_920, 1);
    fs::hard_link(&store, t.0.join("p/node_modules/c")).unwrap();
    t.put("p/node_modules/d", 4_096, 1);
    t.put("big/file", 900_000, 1);
    std::os::unix::fs::symlink(t.0.join("big"), t.0.join("p/node_modules/big")).unwrap();
    let on_disk = |p: &str| on_disk(&fs::metadata(t.0.join(p)).unwrap()).0;
    let (own, links) = measure(&t.0.join("p/node_modules"), &AtomicBool::new(false), |_| ());
    let s = own.with_links(&links);
    assert_eq!(s.files, 3);
    assert_eq!(s.bytes, on_disk("p/node_modules/a") + on_disk("store/c") + on_disk("p/node_modules/d"));
    assert_eq!(s.linked_elsewhere, on_disk("store/c"));
}

#[cfg(unix)]
#[test]
fn files_shared_between_folders_count_once_in_totals() {
    let t = Tree::new("shared");
    t.put("a/package.json", 1, 1);
    t.put("b/package.json", 1, 1);
    let a = t.put("a/node_modules/x", 40_960, 1);
    t.put("b/node_modules/own", 4_096, 1);
    fs::hard_link(&a, t.0.join("b/node_modules/x")).unwrap();
    let on_disk = |p: &str| on_disk(&fs::metadata(t.0.join(p)).unwrap()).0;
    let (x, own) = (on_disk("a/node_modules/x"), on_disk("b/node_modules/own"));
    let items = t.scan();
    let both = combined(items.iter());
    assert_eq!((both.bytes, both.freed(), both.files), (x + own, x + own, 2));
    let one = combined(items[..1].iter());
    assert_eq!((one.bytes, one.freed()), (x, 0));
}

#[cfg(unix)]
#[test]
fn symlinked_folders_are_never_scanned_or_moved() {
    use std::os::unix::fs::symlink;
    let (t, outside) = (Tree::new("symlink"), Tree::new("outside"));
    outside.put("p/package.json", 1, 1);
    outside.put("p/node_modules/a", 1, 1);
    t.put("q/package.json", 1, 1);
    symlink(outside.0.join("p"), t.0.join("p")).unwrap();
    symlink(outside.0.join("p/node_modules"), t.0.join("q/node_modules")).unwrap();
    assert_eq!(t.found(), Vec::<String>::new());
    for p in ["p/node_modules", "q/node_modules"] {
        assert!(check(&t.0.join(p), Kind::Node, &t.0, &[], None).is_err(), "{p}");
    }
}

#[test]
fn rechecks_right_before_moving() {
    let t = Tree::new("recheck");
    let marker = t.put("root/a/package.json", 1, 1);
    t.put("root/a/node_modules/x", 1, 1);
    t.put("b/package.json", 1, 1);
    t.put("b/node_modules/x", 1, 1);
    let (root, dir) = (t.0.join("root"), t.0.join("root/a/node_modules"));
    assert_eq!(check(&dir, Kind::Node, &root, &[], None), Ok(()));
    assert!(check(&t.0.join("b/node_modules"), Kind::Node, &root, &[], None).unwrap_err().contains("outside"));
    assert!(check(&root.join("../b/node_modules"), Kind::Node, &root, &[], None).is_err());
    assert!(check(&dir, Kind::Node, &dir, &[], None).is_err());
    assert!(check(&dir, Kind::Node, &root, &[], Some(&dir)).unwrap_err().contains("home"));
    assert!(check(&dir, Kind::Node, &root, &[], Some(&dir.join("me"))).unwrap_err().contains("home"));
    assert!(check(Path::new("/"), Kind::Node, Path::new("/"), &[], None).unwrap_err().contains("disk root"));
    assert!(check(&dir, Kind::Rust, &root, &[], None).is_err());
    fs::remove_file(marker).unwrap();
    assert!(check(&dir, Kind::Node, &root, &[], None).unwrap_err().contains("marker"));
    fs::remove_dir_all(&dir).unwrap();
    assert!(check(&dir, Kind::Node, &root, &[], None).unwrap_err().contains("gone"));
}

#[test]
fn committed_output_is_refused() {
    let t = Tree::new("git");
    t.put("a/package.json", 1, 1);
    t.put("a/node_modules/x", 1, 1);
    let a = t.0.join("a");
    if git(&a, &["init", "-q"]).is_none() {
        return;
    }
    let run = |args: &[&str]| assert!(git(&a, args).unwrap().status.success());
    run(&["add", "package.json"]);
    assert_eq!(t.scan()[0].locked, None);
    run(&["add", "-f", "node_modules"]);
    assert!(t.scan()[0].locked.is_some());
    assert!(check(&a.join("node_modules"), Kind::Node, &t.0, &[], None).unwrap_err().contains("Git"));
    fs::write(a.join(".git/index"), "damaged").unwrap();
    assert!(t.scan()[0].locked.is_some_and(|w| w.contains("could not read")));
    assert!(check(&a.join("node_modules"), Kind::Node, &t.0, &[], None).is_err());
}

#[test]
fn cancel_stops_the_scan() {
    let t = Tree::new("cancel");
    t.put("a/package.json", 1, 1);
    t.put("a/node_modules/x", 1, 1);
    let progress = Arc::new(Progress::default());
    progress.cancel.store(true, Ordering::Relaxed);
    let (tx, rx) = channel();
    scan(&t.0, &[], home(), OnceLock::new(), progress, tx);
    assert!(matches!(rx.into_iter().collect::<Vec<_>>()[..], [Event::Done { cancelled: true }]));
}

/// Moves a real folder with the system Trash. Run it with XDG_DATA_HOME pointing at a temp folder.
#[test]
#[ignore]
fn moves_to_the_system_trash() {
    let t = Tree::new("trash");
    t.put("a/package.json", 1, 1);
    t.put("a/node_modules/x", 1, 1);
    let dir = t.0.join("a/node_modules");
    let trashed = to_bin(&dir).unwrap();
    assert!(!dir.exists() && t.0.join("a/package.json").exists());
    // A second folder of the same name, then each goes back to its own place.
    t.put("b/node_modules/y", 1, 1);
    let other = t.0.join("b/node_modules");
    let trashed_other = to_bin(&other).unwrap();
    put_back(&dir, trashed.as_deref()).unwrap();
    assert!(dir.join("x").exists() && !other.exists());
    t.put("b/node_modules/new", 1, 1);
    assert!(put_back(&other, trashed_other.as_deref()).unwrap_err().contains("new folder"));
    fs::remove_dir_all(&other).unwrap();
    put_back(&other, trashed_other.as_deref()).unwrap();
    assert!(other.join("y").exists() && !other.join("new").exists());
}

fn info_plist(workspace: &str) -> String {
    format!("<?xml version=\"1.0\"?>\n<plist version=\"1.0\">\n<dict>\n\t<key>LastAccessedDate</key>\n\t<date>2026-12-25T12:23:37Z</date>\n\t<key>WorkspacePath</key>\n\t<string>{workspace}</string>\n</dict>\n</plist>\n")
}

#[test]
fn finds_xcode_data_under_any_name_and_knows_when_its_project_is_gone() {
    let t = Tree::new("xcode");
    for dir in ["app/build/DerivedData", "app/build/dd2", "app/out", "DerivedData/Gone-gktsubpvcubigcaapqxtftgxkdby"] {
        t.put(&format!("{dir}/Build/Products/x"), 1, 1);
        t.put(&format!("{dir}/Logs/x"), 1, 1);
        t.put(&format!("{dir}/info.plist"), 1, 3);
    }
    let real = t.put("app/Tom & Ana.xcodeproj/project.pbxproj", 1, 1);
    let there = info_plist(&real.parent().unwrap().to_str().unwrap().replace('&', "&amp;"));
    for dir in ["app/build/DerivedData", "app/build/dd2", "app/out"] {
        fs::write(t.0.join(dir).join("info.plist"), &there).unwrap();
    }
    fs::write(t.0.join("DerivedData/Gone-gktsubpvcubigcaapqxtftgxkdby/info.plist"), info_plist("/no/such/Gone.xcodeproj")).unwrap();
    // Someone's own folder in one that is called DerivedData.
    t.put("DerivedData/notes/mine.txt", 1, 1);
    t.put("DerivedData/notes/info.plist", 1, 1);
    fs::write(t.0.join("DerivedData/notes/info.plist"), info_plist("/no/such/Notes")).unwrap();
    // Look-alikes: only one of the signs, and a project that is its own -derivedDataPath.
    t.put("other/info.plist", 1, 1);
    t.put("other/Build/x", 1, 1);
    for (dir, workspace) in [("whole", "whole".to_string()), ("inside", "inside/App.xcodeproj".into()), ("readme", "elsewhere".into())] {
        for f in ["Build/x", "Logs/x", "info.plist", "Sources/main.swift", if dir == "readme" { "README" } else { "Sources/b.swift" }] {
            t.put(&format!("{dir}/{f}"), 1, 1);
        }
        fs::write(t.0.join(dir).join("info.plist"), info_plist(t.0.join(workspace).to_str().unwrap())).unwrap();
    }
    let got: Vec<_> = t.scan().iter().map(|i| (i.project_name(), i.found.kind, i.orphan)).collect();
    let app = || ("Tom & Ana".to_string(), Kind::Xcode, false);
    assert_eq!(got, [("Gone".to_string(), Kind::Xcode, true), app(), app(), app()]);
}

#[test]
fn walks_each_place_once() {
    let p = |s: &str| PathBuf::from(s);
    let (home, xcode) = (p("/Users/me"), p("/Users/me/Library/Developer/Xcode/DerivedData"));
    let starts = |root: &str| starts(&p(root), std::slice::from_ref(&xcode), Some(&home));
    for root in ["/", "/Users", "/Users/me", "/Users/me/Developer"] {
        assert_eq!(starts(root), [p(root), xcode.clone()], "{root}");
    }
    for root in ["/Users/me/Library", "/Users/me/Library/Developer/Xcode/DerivedData", "/Users/me/Library/Developer/Xcode/DerivedData/App-x"] {
        assert_eq!(starts(root), [p(root)], "{root}");
    }
}

#[cfg(unix)]
#[test]
fn a_missing_disk_is_not_a_deleted_project() {
    assert!(is_gone(Path::new("/no/such/App.xcodeproj")));
    assert!(!is_gone(Path::new("/Volumes/No Such Disk/App.xcodeproj")));
    assert!(!is_gone(&std::env::temp_dir()));
}

/// The way back through Finder, for Macs that guard the Trash. Asks for permission to control Finder.
#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn finder_puts_a_renamed_folder_back() {
    let t = Tree::new("finder");
    t.put("it's \"a\"/target/old", 1, 1);
    t.put("b/target/new", 1, 1);
    let (a, b) = (t.0.join("it's \"a\"/target"), t.0.join("b/target"));
    let (first, second) = (to_bin(&b).unwrap().unwrap(), to_bin(&a).unwrap().unwrap());
    assert_ne!(first.file_name(), second.file_name());
    finder_put_back(&second, &a).unwrap();
    finder_put_back(&first, &b).unwrap();
    assert!(a.join("old").exists() && b.join("new").exists() && !first.exists() && !second.exists());
}

/// A copy of this very program, under the name of Xcode, keeps Xcode's folders where they are.
#[cfg(target_os = "macos")]
#[test]
fn waits_until_xcode_is_closed() {
    if std::env::var_os("STAY_OPEN").is_some() {
        return std::thread::sleep(Duration::from_secs(20));
    }
    let t = Tree::new("open");
    let xcode = t.0.join("Xcode");
    fs::copy(std::env::current_exe().unwrap(), &xcode).unwrap();
    let path = t.0.join("DerivedData/App");
    let found = Match { kind: Kind::Xcode, project: path.clone(), marker: path.join("info.plist") };
    let item = Item { path, found, size: Size::default(), own: Size::default(), links: Links::new(), changed: None, locked: None, caution: None, orphan: false, workspace: None };
    let ask = || check_before_move(&item, &t.0, &[], None, Some(&Uses::default())).unwrap_err();
    let mut running = Command::new(xcode).arg("waits_until").env("STAY_OPEN", "1").spawn().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let while_open = ask();
    running.kill().unwrap();
    running.wait().unwrap();
    assert!(while_open.starts_with("Xcode is open"), "{while_open}");
    assert!(!ask().starts_with("Xcode is open"));
}

/// Builds a package the ways people do, then reads back what Xcode really wrote. Needs Xcode.
#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn finds_what_xcode_really_writes() {
    let t = Tree::new("real");
    for name in ["Kit", "Own"] {
        t.put(&format!("{name}/Sources/{name}/a.swift"), 0, 1);
        fs::write(
            t.0.join(format!("{name}/Package.swift")),
            format!("// swift-tools-version:5.9\nimport PackageDescription\nlet package = Package(name: \"{name}\", products: [.library(name: \"{name}\", targets: [\"{name}\"])], targets: [.target(name: \"{name}\")])\n"),
        )
        .unwrap();
    }
    // With what an app has: a picture, texts and tests.
    for (f, text) in [("Kit/Sources/Kit/words.txt", "hi"), ("Kit/Sources/Kit/shot.png", "png"), ("Kit/Tests/KitTests/t.swift", "import XCTest\nfinal class T: XCTestCase { func testA() {} }\n")] {
        t.put(f, 1, 1);
        fs::write(t.0.join(f), text).unwrap();
    }
    let manifest = fs::read_to_string(t.0.join("Kit/Package.swift")).unwrap().replace(".target(name: \"Kit\")", ".target(name: \"Kit\", resources: [.process(\"words.txt\"), .process(\"shot.png\")]), .testTarget(name: \"KitTests\", dependencies: [\"Kit\"])");
    fs::write(t.0.join("Kit/Package.swift"), manifest).unwrap();
    let build = |name: &str, extra: &[&str]| {
        let mut c = Command::new("xcodebuild");
        c.current_dir(t.0.join(name)).args(["-quiet", "-scheme", name, "-destination", "platform=macOS,arch=arm64"]).args(extra).arg("build");
        assert!(c.status().unwrap().success(), "{name} {extra:?}");
    };
    build("Kit", &[]);
    build("Kit", &["-derivedDataPath", "build/DerivedData"]);
    build("Kit", &["-derivedDataPath", "build/other"]);
    let tested = Command::new("xcodebuild").current_dir(t.0.join("Kit")).args(["-quiet", "-scheme", "Kit", "-destination", "platform=macOS,arch=arm64", "-derivedDataPath", "build/other", "test"]).status().unwrap();
    let top: Vec<_> = fs::read_dir(t.0.join("Kit/build/other")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    eprintln!("the tests ran: {tested}. REAL Xcode has now written {top:?}");
    build("Own", &["-derivedDataPath", "."]);
    let home = home().unwrap();
    let places = xcode_places(Some(&home));
    let search = || {
        let (tx, rx) = channel();
        scan(&t.0, &places, Some(home.clone()), OnceLock::new(), Arc::default(), tx);
        let mut v = listed(rx);
        v.sort_by(|a, b| a.path.cmp(&b.path));
        v
    };
    let items = search();
    for i in &items {
        eprintln!("{} | {:?} | {} | {} | days {:?} | locked {:?}", i.project_name(), i.found.kind, human(i.size.bytes), i.path.display(), i.days(SystemTime::now()), i.locked);
    }
    let inside: Vec<_> = items.iter().filter(|i| i.path.starts_with(&t.0)).map(|i| (i.path.strip_prefix(&t.0).unwrap().to_str().unwrap(), i.project_name())).collect();
    assert_eq!(inside, [("Kit/build/DerivedData", "Kit".to_string()), ("Kit/build/other", "Kit".to_string())]);
    let kit = items.iter().find(|i| i.path.starts_with(&home) && i.project_name() == "Kit").expect("the standard folder");
    assert!(!kit.orphan && kit.locked.is_none());
    assert!(items.iter().any(|i| i.project_name() == "Module cache"));
    // None of what Xcode wrote looks like someone's own, and someone's own does.
    std::thread::sleep(Duration::from_secs(65));
    for i in &items {
        assert_eq!(by_hand(i.found.kind, &i.path, &HashSet::new()), None, "{}", i.path.display());
        let mut folders = vec![i.path.clone()];
        let mut n = 0;
        while n < folders.len() {
            folders.extend(fs::read_dir(&folders[n]).unwrap().flatten().filter(|e| e.file_type().unwrap().is_dir()).map(|e| e.path()));
            n += 1;
        }
        let (mut put, mut missed) = (0, vec![]);
        for folder in folders.iter().step_by((folders.len() / 25).max(1)) {
            for file in ["thesis.docx", "holiday.mov", "ideas.txt", "deploy.sh"] {
                let p = folder.join(file);
                fs::write(&p, "mine").unwrap();
                put += 1;
                if by_hand(i.found.kind, &i.path, &HashSet::new()).is_none() {
                    missed.push(p.clone());
                }
                fs::remove_file(&p).unwrap();
            }
        }
        eprintln!("REAL {}: {put} files put in, {} missed {:?}", i.path.display(), missed.len(), missed.iter().take(5).collect::<Vec<_>>());
        assert!(missed.is_empty());
    }
    // To the Trash and back, then once more, and Xcode makes it again.
    assert_eq!(check(&kit.path, Kind::Xcode, &t.0, &places, Some(&home)), Ok(()));
    let trashed = to_bin(&kit.path).unwrap();
    assert!(!kit.path.exists() && trashed.as_deref().is_some_and(Path::exists));
    put_back(&kit.path, trashed.as_deref()).unwrap();
    assert!(kit.path.join("Build").exists());
    to_bin(&kit.path).unwrap();
    build("Kit", &[]);
    assert!(kit.path.join("Build").exists());
    // Without its project, the folder is an orphan.
    fs::remove_dir_all(t.0.join("Kit")).unwrap();
    assert!(search().iter().any(|i| i.path == kit.path && i.orphan));
    to_bin(&kit.path).unwrap();
}

#[test]
fn searches_xcodes_own_places_beside_the_chosen_folder() {
    let t = Tree::new("places");
    t.put("me/Developer/a/Cargo.toml", 1, 1);
    t.put("me/Developer/a/target/x", 1, 1);
    for f in ["DerivedData/ModuleCache.noindex/x", "DerivedData/Odd.noindex/x", "iOS DeviceSupport/iPhone18,1 26.1 (23B85)/Symbols/x", "Archives/2026-01-01/App.xcarchive/Info.plist"] {
        t.put(&format!("me/Library/Developer/Xcode/{f}"), 1, 1);
    }
    let (home, root) = (t.0.join("me"), t.0.join("me/Developer"));
    let places = xcode_places(Some(&home));
    let (tx, rx) = channel();
    scan(&root, &places, crate::system::home(), OnceLock::new(), Arc::default(), tx);
    let mut got = listed(rx);
    got.sort_by_key(|i| i.path.clone());
    assert_eq!(got.iter().map(|i| i.project_name()).collect::<Vec<_>>(), ["a", "Module cache", "iPhone18,1 26.1 (23B85)"]);
    assert!(got[2].caution.is_some());
    // Movable because the places were searched, and only then.
    assert_eq!(check(&got[1].path, Kind::Xcode, &root, &places, Some(&home)), Ok(()));
    assert!(check(&got[1].path, Kind::Xcode, &root, &[], Some(&home)).unwrap_err().contains("outside"));
    assert!(check(&places[0], Kind::Xcode, &root, &places, Some(&home)).is_err());
}

#[test]
fn finds_output_in_claude_worktrees_without_making_the_project_look_new() {
    let t = Tree::new("claude");
    t.put("app/package.json", 1, 200);
    t.put("app/node_modules/x", 1, 201);
    t.put("app/.claude/settings.json", 1, 0);
    t.put("app/.claude/worktrees/fix/package.json", 1, 5);
    t.put("app/.claude/worktrees/fix/node_modules/x", 1, 6);
    t.put("app/.other/package.json", 1, 300);
    t.put("app/.other/node_modules/x", 1, 1);
    let got: Vec<_> = t.scan().iter().map(|i| (i.path.strip_prefix(&t.0).unwrap().to_string_lossy().replace('\\', "/"), i.days(SystemTime::now()))).collect();
    assert_eq!(got, [("app/.claude/worktrees/fix/node_modules".to_string(), Some(5)), ("app/node_modules".to_string(), Some(200))]);
}

#[test]
fn selects_only_what_is_old_and_beyond_doubt() {
    let t = Tree::new("easy");
    for name in ["old", "new", "nolock", "nogit", "notignored", "tracked", "byhand"] {
        let days = if name == "new" { 3 } else { 40 };
        t.put(&format!("{name}/package.json"), 1, days);
        t.put(&format!("{name}/node_modules/lib/index.js"), 1, days);
        t.put(&format!("{name}/node_modules/.package-lock.json"), 1, days);
        if name != "nolock" {
            let lock = t.put(&format!("{name}/package-lock.json"), 1, days);
            fs::write(&lock, r#"{"packages":{"node_modules/lib":{}}}"#).unwrap();
            File::options().write(true).open(&lock).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 86_400 + 60)).unwrap();
        }
        if name == "byhand" {
            t.put(&format!("{name}/node_modules/my-own/index.js"), 1, days);
        }
        t.put(&format!("{name}/.gitignore"), 0, days);
        if name != "notignored" {
            fs::write(t.0.join(name).join(".gitignore"), "node_modules\n").unwrap();
        }
        File::options().write(true).open(t.0.join(name).join(".gitignore")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 86_400 + 60)).unwrap();
        if name != "nogit" {
            t.git(name, &["init", "-q"]);
            t.git(name, &["add", "package.json", ".gitignore"]);
        }
    }
    t.git("tracked", &["add", "-f", "node_modules"]);
    let now = SystemTime::now();
    let items = t.scan_alone();
    let easy: Vec<_> = items.iter().filter(|i| i.is_easy(30, now)).map(|i| i.project_name()).collect();
    assert_eq!(easy, ["old"]);
    let why = |n: &str| items.iter().find(|i| i.project_name() == n).map(|i| i.locked.or(i.caution.as_deref()).unwrap_or("").to_string()).unwrap();
    assert_eq!((why("old"), why("new")), (String::new(), String::new()));
    assert!(why("nolock").starts_with("No lockfile") && why("nogit").starts_with("Not in Git") && why("notignored").starts_with("Git does not ignore"));
    assert!(why("tracked").starts_with("Git tracks") && why("byhand").starts_with("Has my-own"));
}

#[test]
fn reads_unavailable_simulators() {
    let text = "== Devices ==\n-- Unavailable: com.apple.CoreSimulator.SimRuntime.iOS-18-0 --\n    iPhone 16 (E532DC3C-15C7-4959-93EC-4FB8FC0D4585) (Shutdown) (unavailable, runtime profile not found)\n    iPad Pro 11-inch (M4) (2897D55B-D852-4AE1-B583-58719982232E) (Shutdown) (unavailable, runtime profile not found)\n    iPhone 17 (8AE78EEB-4FA1-45F8-B224-9DD122CDDA18) (Shutdown) \n";
    assert_eq!(unavailable_ids(text), ["E532DC3C-15C7-4959-93EC-4FB8FC0D4585", "2897D55B-D852-4AE1-B583-58719982232E"]);
}

/// A disk with everything on it that must never move, for each kind of computer. The folders look exactly
/// like build output: right name, right file beside them, old.
#[test]
fn nothing_of_the_system_or_of_programs_is_ever_listed_or_moved() {
    let t = Tree::new("disk");
    let homes = if cfg!(target_os = "linux") { "home" } else { "Users" };
    let me = format!("{homes}/me");
    let mut never: Vec<String> = [
        "AppData/Local/Programs/Code/resources/app", "AppData/Roaming/npm", "Library/Application Support/Some App", "Applications/Tool", ".vscode/extensions/a.b-1.0",
        ".nvm/versions/node/v22/lib", ".cargo/registry/src/x/crate", ".npm-global/lib", ".config/tool", ".Trash/old", ".local/share/pipx/venvs/tool", ".claude/plugins/x",
        "Games/Chat/resources/app", "Portable/Editor.app/Contents/Resources/app", "SteamLibrary/steamapps/common/Game", "py/lib/site-packages/tool", "Library/Developer/Xcode/UserData/x",
        "Library/Developer/CoreSimulator/Devices/x", "Release/App.xcarchive/Products", "",
    ]
    .iter()
    .map(|p| format!("{me}/{p}"))
    .collect();
    never.push(format!("{homes}/somebody/app"));
    let system: &[&str] = if cfg!(windows) {
        &["Windows/x", "Program Files/nodejs/x", "Program Files (x86)/x", "ProgramData/x", "$Recycle.Bin/x", "Games/Some/resources/app"]
    } else if cfg!(target_os = "macos") {
        &["System/x", "Library/x", "Applications/Some.app/Contents/x", "usr/local/x", "opt/homebrew/x", "private/etc/x", "Volumes/Work/Some.app/Contents/x"]
    } else {
        &["usr/lib/x", "opt/some/x", "var/www/x", "etc/x", "srv/x", "snap/x", "media/me/disk/SteamLibrary/steamapps/common/x", "mnt/c/Windows/x", "mnt/c/Program Files/x"]
    };
    never.extend(system.iter().map(|p| p.to_string()));
    let outputs = ["package.json", "node_modules/a", ".next/a", "Cargo.toml", "target/a", "build.gradle", "build/a", "A.csproj", "bin/a", "obj/a", "Package.swift", ".build/a", ".venv/pyvenv.cfg", "venv/pyvenv.cfg"];
    for place in &never {
        for f in outputs {
            t.put(&format!("{place}/{f}"), 1, 400);
        }
        for f in ["Build/a", "Logs/a"] {
            t.put(&format!("{place}/dd/{f}"), 1, 400);
        }
        fs::write(t.0.join(place).join("dd/info.plist"), info_plist("/no/such")).unwrap();
    }
    // Real projects between them.
    let mine = [format!("{me}/Developer/app"), format!("{me}/Developer/app/.claude/worktrees/fix"), if cfg!(windows) { "code/tool".into() } else if cfg!(target_os = "macos") { "Volumes/Work/tool".into() } else { "media/me/disk/tool".into() }];
    for p in &mine {
        t.put(&format!("{p}/Cargo.toml"), 1, 400);
        t.put(&format!("{p}/target/a"), 1, 400);
    }
    let official = t.put(&format!("{me}/Library/Developer/Xcode/DerivedData/App-x/info.plist"), 1, 400);
    fs::write(official, info_plist("/no/such")).unwrap();
    let home = t.0.join(&me);
    let names = |v: Vec<Arc<Item>>| -> Vec<String> { v.iter().map(|i| i.path.strip_prefix(&t.0).unwrap().to_str().unwrap().replace('\\', "/")).collect() };
    let mut expected: Vec<String> = mine.iter().map(|p| format!("{p}/target")).chain([format!("{me}/Library/Developer/Xcode/DerivedData/App-x")]).collect();
    expected.sort();
    let mut got = names(t.scan_from(&t.0, Some(&home)));
    got.sort();
    assert_eq!(got, expected);
    // Without a known home folder, what programs keep in it is still off limits.
    let without = names(t.scan_from(&t.0, None));
    assert!(!without.iter().any(|p| p.contains("Library/") || p.contains("AppData/")), "{without:?}");
    // Chosen directly, or named directly at the moment of a move, they are refused as well.
    let mut asked = 0;
    for place in &never {
        let dir = t.0.join(place);
        if dir != home {
            assert!(protected(&dir, Some(&home)).is_some(), "{place} can be chosen");
        }
        for output in ["node_modules", ".next", "target", "build", "bin", "obj", ".build", ".venv", "venv", "dd"] {
            for kind in [Kind::Node, Kind::Web, Kind::Rust, Kind::Python, Kind::Gradle, Kind::DotNet, Kind::Swift, Kind::Xcode] {
                for root in [&t.0, &home, &dir] {
                    assert!(check(&dir.join(output), kind, root, &xcode_places(Some(&home)), Some(&home)).is_err(), "{place}/{output} as {kind:?}");
                    asked += 1;
                }
            }
        }
    }
    assert!(asked > 5000, "{asked}");
    assert_eq!(check(&home.join("Developer/app/target"), Kind::Rust, &home, &[], Some(&home)), Ok(()));
}

#[test]
fn each_doubt_is_noticed() {
    let t = Tree::new("doubts");
    let project = |name: &str, marker: &str, output: &str, inside: &str| {
        t.put(&format!("{name}/{marker}"), 1, 90);
        t.put(&format!("{name}/{output}/{inside}"), 1, 90);
        t.put(&format!("{name}/.gitignore"), 0, 90);
        fs::write(t.0.join(name).join(".gitignore"), format!("{output}\n")).unwrap();
        t.git(name, &["init", "-q"]);
        t.git(name, &["add", marker, ".gitignore"]);
    };
    project("plain", "Cargo.toml", "target", "debug/x.d");
    project("notes", "Cargo.toml", "target", "debug/results.csv");
    project("android", "build.gradle", "build", "outputs/apk/release/app-release.apk");
    project("androiddebug", "build.gradle", "build", "outputs/apk/debug/app-debug.apk");
    project("dotnet", "A.csproj", "bin", "Debug/net9.0/App.DB");
    project("secret", "pom.xml", "target", "classes/.env");
    project("archive", "Package.swift", ".build", "App.xcarchive/Info.plist");
    project("dropbox/Dropbox (Work)/app", "Cargo.toml", "target", "debug/x");
    let why = |i: &Item| i.caution.as_deref().map(|c| c.split('.').next().unwrap().to_string()).unwrap_or_default();
    let got: BTreeMap<String, String> = t.scan_alone().iter().map(|i| (i.project_name(), why(i))).collect();
    let expect = [
        ("android", "Holds a release build"), ("androiddebug", ""), ("app", "In a synced folder"), ("archive", "Holds a release build"),
        ("dotnet", "Holds a database or a key"), ("notes", "Has debug/results"), ("plain", ""), ("secret", "Holds a database or a key"),
    ];
    assert_eq!(got, expect.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
    // The same project, once something uses it.
    let (path, plainly) = (t.0.join("plain/target"), t.0.join("plain"));
    let found = classify(&path).unwrap();
    let doubt = |uses: Uses| Doubts { found: &found, path: &path, size: Size::default(), git: Git::Ignored, uses: &uses, home: None, by_hand: None }.worst().unwrap_or_default();
    let program = |name: &str, at: PathBuf, works_in: bool| Uses { programs: vec![(name.into(), at, works_in)], ..Uses::default() };
    assert_eq!(doubt(Uses::default()), "");
    assert!(doubt(program("node", plainly.clone(), true)).starts_with("In use"));
    assert!(doubt(program("bot", path.join("release/bot"), false)).starts_with("In use"));
    assert_eq!(doubt(program("-zsh", plainly.clone(), true)), "");
    assert_eq!(doubt(program("node", t.0.join("plainer"), true)), "");
    let job = |text: String| Uses { jobs: text, ..Uses::default() };
    let p = plain(&plainly).to_str().unwrap().to_string();
    assert!(doubt(job(format!("<string>{p}/run.sh</string>"))).starts_with("Used by a background"));
    assert!(doubt(job(format!("0 5 * * * cd {p} && ./run"))).starts_with("Used by a background"));
    assert_eq!(doubt(job(format!("<string>{p}er/run.sh</string>"))), "");
    assert!(doubt(Uses { links: vec![path.join("release/bot")], ..Uses::default() }).starts_with("Used by a command"));
}

#[test]
fn a_repository_around_everything_proves_nothing() {
    let t = Tree::new("around");
    t.put("package.json", 1, 1);
    fs::write(t.0.join(".gitignore"), "*\n").unwrap();
    t.git(".", &["init", "-q"]);
    t.put("tool/package.json", 1, 90);
    fs::write(t.put("tool/package-lock.json", 1, 90), "node_modules/lib").unwrap();
    t.put("tool/node_modules/lib/x.js", 1, 90);
    t.put("tool/node_modules/.package-lock.json", 1, 90);
    let items = t.scan_alone();
    assert!(items.iter().find(|i| i.project_name() == "tool").unwrap().caution.as_deref().unwrap().starts_with("Not in Git"));
}

#[test]
fn code_inside_a_python_environment_locks_it() {
    let t = Tree::new("env");
    for (name, extra) in [("clean", None), ("mixed", Some("mysite/manage.py")), ("single", Some("notes.txt"))] {
        for f in ["pyvenv.cfg", "bin/python", "lib/python3.13/site-packages/x.py", "include/x.h", ".gitignore"].into_iter().chain(extra) {
            t.put(&format!("{name}/env/{f}"), 1, 90);
        }
    }
    let locked: Vec<_> = t.scan_alone().iter().map(|i| i.locked == Some("Other files are in it. They may be your own work.")).collect();
    assert_eq!(locked, [false, true, true]);
    assert_eq!(check(&t.0.join("mixed/env"), Kind::Python, &t.0, &[], None), Err("Other files are in it. They may be your own work.".into()));
}

#[test]
fn reads_what_lsof_says() {
    let text = "p10\ncnode\nfcwd\nn/Users/me/app\nftxt\nn/usr/local/bin/node\np11\ncme\nfcwd\nn/x\n";
    assert_eq!(read_lsof(text, "11"), [("node".into(), "/Users/me/app".into(), true), ("node".into(), "/usr/local/bin/node".into(), false)]);
}

#[cfg(unix)]
#[test]
fn notices_programs_that_really_run() {
    let t = Tree::new("runs");
    t.put("a/target/x", 1, 1);
    t.put("b/target/x", 1, 1);
    let mut a = Command::new("sleep").arg("20").current_dir(t.0.join("a")).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let uses = Uses { programs: programs(), ..Uses::default() };
    let find = |p: &str| uses.program_in(&t.0.join(p).join("target"), &t.0.join(p)).map(str::to_string);
    let (in_a, in_b) = (find("a"), find("b"));
    a.kill().unwrap();
    a.wait().unwrap();
    assert_eq!((in_a.as_deref(), in_b), (Some("sleep"), None));
}

/// The search runs Git in many projects at once. That must not look like someone's program. Runs itself once more
/// with a slower Git, because the usual one is gone before anybody sees it.
#[cfg(unix)]
#[test]
fn does_not_mistake_its_own_git_for_a_program() {
    use std::os::unix::fs::PermissionsExt;
    let t = Tree::new(if std::env::var_os("SLOW_GIT").is_some() { "own-slow" } else { "own" });
    if std::env::var_os("SLOW_GIT").is_none() {
        let slow = t.put("slow/git", 1, 1);
        fs::write(&slow, "#!/bin/sh\ncd \"$2\" && sleep 0.0$(($$ % 9 + 1))\nPATH=${PATH#*:} exec git \"$@\"\n").unwrap();
        fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", t.0.join("slow").display(), std::env::var("PATH").unwrap());
        let me = Command::new(std::env::current_exe().unwrap()).arg("does_not_mistake").env("SLOW_GIT", "1").env("PATH", path).output().unwrap();
        assert!(me.status.success(), "{}", String::from_utf8_lossy(&me.stdout));
        return;
    }
    for n in 0..8 {
        t.put(&format!("p{n}/Cargo.toml"), 1, 90);
        t.put(&format!("p{n}/target/debug/a.d"), 1, 90);
        t.git(&format!("p{n}"), &["init", "-q"]);
        t.git(&format!("p{n}"), &["add", "Cargo.toml"]);
    }
    let in_use = |i: &Arc<Item>| i.caution.as_ref().is_some_and(|c| c.starts_with("In use"));
    assert_eq!((0..3).filter(|_| t.scan().iter().any(in_use)).count(), 0);
}

/// A button that moves under the pointer feels broken.
#[test]
fn buttons_keep_their_size_when_hovered_and_pressed() {
    use eframe::egui::{Context, Event, PointerButton, Pos2, RawInput};
    let ctx = Context::default();
    crate::look::theme(&ctx);
    let size = |events: Vec<Event>| {
        let mut rect = None;
        ctx.run_ui(RawInput { events, ..Default::default() }, |ui| rect = Some(crate::look::button(ui, "Move to Trash", true, 72.0, true).rect)).textures_delta.clear();
        rect.unwrap()
    };
    let (_, still) = (size(vec![]), size(vec![]));
    let pos = still.center();
    let press = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    size(vec![Event::PointerMoved(pos)]);
    assert_eq!(size(vec![]), still, "hovered");
    size(vec![press(true)]);
    assert_eq!(size(vec![]), still, "pressed");
    size(vec![press(false), Event::PointerMoved(Pos2::ZERO)]);
    assert_eq!(size(vec![]), still, "left");
}

/// Nothing in the app deletes for good, except the samples it made itself.
#[test]
fn only_the_samples_are_ever_deleted() {
    let mut files: Vec<_> = fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten().map(|e| e.path()).collect();
    files.retain(|p| !p.ends_with("tests.rs"));
    let count = |what: &str| files.iter().map(|p| (p.file_name().unwrap().to_str().unwrap(), fs::read_to_string(p).unwrap().matches(what).count())).filter(|c| c.1 > 0).collect::<Vec<_>>();
    assert!(files.len() > 8 && files.iter().all(|p| p.extension().unwrap() == "rs"));
    for word in ["remove_file", "purge", "empty_trash", "unlink", "DeleteItem", "rm -"] {
        assert_eq!(count(word), [], "{word}");
    }
    assert_eq!(count("remove_dir_all"), [("demo.rs", 1)]);
    // The rehearsal removes its own empty folder, with a call that fails on anything that is not empty.
    let mut all = count("fs::remove");
    all.sort();
    assert_eq!(all, [("demo.rs", 1), ("trash.rs", 1)]);
    // Files are written in one place in the app, the path of the last folder. The rest are the samples.
    assert_eq!(count("fs::write").iter().filter(|c| c.0 != "demo.rs").collect::<Vec<_>>(), [&("system.rs", 1)]);
}

/// Random piles of projects with someone's own files strewn in. Whatever the app selects by itself is moved,
/// and none of those files may go with it unless Git was told to ignore it.
#[test]
fn random_projects_never_lose_a_file() {
    let mut seed = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7_u64);
    let rounds = std::env::var("ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(25);
    let mut roll = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    const DIRS: [&str; 18] =
        ["app", "src", "lib", "build", "target", "bin", "obj", "env", ".venv", "node_modules", ".next", "DerivedData", "Build", "Logs", "docs", ".build", "resources", "web"];
    const MARKS: [&str; 15] = [
        "package.json", "package-lock.json", "Cargo.toml", "build.gradle", "pubspec.yaml", "pom.xml", "A.csproj", "pyvenv.cfg", "Package.swift", "info.plist", "uv.lock", "yarn.lock", "settings.gradle",
        "x.o", "y.o",
    ];
    const MINE: [&str; 10] = ["txt", "md", "csv", "docx", "png", "sh", "py", "json", "zip", "pages"];
    let later = |p: PathBuf| File::options().write(true).open(p).unwrap().set_modified(SystemTime::now() + Duration::from_secs(7200)).unwrap();
    let (mut selected, mut listed) = (0, 0);
    for round in 0..rounds {
        let t = Tree::new(&format!("random{round}"));
        let base = t.0.join("code");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(t.0.join("bin")).unwrap();
        let mut dirs = vec![String::from("code")];
        for _ in 0..14 {
            let d = format!("{}/{}", dirs[roll(dirs.len())], DIRS[roll(DIRS.len())]);
            fs::create_dir_all(t.0.join(&d)).unwrap();
            dirs.push(d);
        }
        for n in 0..45 {
            let d = &dirs[roll(dirs.len())];
            let name = if roll(3) == 0 { format!("mine-{n}.{}", MINE[roll(MINE.len())]) } else { MARKS[roll(MARKS.len())].to_string() };
            let p = t.put(&format!("{d}/{name}"), 1 + roll(50), 90);
            if name == "info.plist" {
                fs::write(&p, info_plist("/no/such")).unwrap();
            } else if name.starts_with("mine-") {
                later(p);
            }
        }
        // Whole projects too, each with a build folder that may hold someone's file.
        const PAIRS: [(&str, &str); 12] = [
            ("package.json", "node_modules"), ("package.json", ".next"), ("Cargo.toml", "target"), ("pom.xml", "target"), ("build.gradle", "build"), ("pubspec.yaml", "build"),
            ("A.csproj", "bin"), ("A.csproj", "obj"), ("Package.swift", ".build"), ("uv.lock", ".venv"), ("yarn.lock", "node_modules"), ("Cargo.toml", "target"),
        ];
        for n in 0..12 {
            let (d, (mark, out)) = (dirs[roll(dirs.len())].clone(), PAIRS[roll(PAIRS.len())]);
            let p = t.put(&format!("{d}/{mark}"), 3, 90);
            if mark.ends_with(".lock") {
                fs::write(p, format!("debug@1 {n}")).unwrap();
            }
            t.put(&format!("{d}/{out}/debug/made-{n}.o"), 20 + n, 90);
            if out == ".venv" {
                t.put(&format!("{d}/{out}/pyvenv.cfg"), 3, 90);
            }
            if roll(3) == 0 {
let mine = format!("{d}/{out}/{}mine-in-{n}.{}", ["", "debug/", "deep/er/"][roll(3)], MINE[roll(MINE.len())]);
                later(t.put(&mine, 60 + n, 90));
            }
        }
        for n in 0..2 + roll(4) {
            let mine_too = roll(4) == 0;
            let d = if n == 0 { "code".to_string() } else { dirs[roll(dirs.len())].clone() };
            let ignore: String = (0..4 + roll(9)).map(|_| format!("{}\n", DIRS[roll(DIRS.len())])).chain(mine_too.then(|| "!mine-*\n".to_string())).collect();
            fs::write(t.0.join(&d).join(".gitignore"), ignore).unwrap();
            t.git(&d, &["init", "-q"]);
            let _ = git(&t.0.join(&d), &["add", "."]);
        }
        let files = || -> BTreeMap<PathBuf, Vec<u8>> {
            let (mut all, mut stack) = (BTreeMap::new(), vec![t.0.clone()]);
            while let Some(d) = stack.pop() {
                for e in fs::read_dir(d).unwrap().flatten() {
                    if e.file_type().unwrap().is_dir() { stack.push(e.path()) } else { all.insert(e.path(), fs::read(e.path()).unwrap()); }
                }
            }
            all
        };
        let before = files();
        let items = t.scan_from(&base, None);
        listed += items.len();
        for i in items.iter().filter(|i| i.locked.is_none() && i.caution.is_none()) {
            selected += 1;
            if let Some(f) = before.keys().find(|f| f.starts_with(&i.path) && f.file_name().unwrap().to_str().unwrap().starts_with("mine-")) {
                panic!("round {round}: {} would go with {}", f.display(), i.path.display());
            }
        }
        // Then everything that can be ticked is moved, and every byte must be in its place or in the bin.
        for i in items.iter().filter(|i| i.locked.is_none()) {
            check(&i.path, i.found.kind, &base, &[], None).unwrap();
            crate::demo::move_to_sample_bin(&base, &i.path).unwrap();
        }
        let after = files();
        let mut had: Vec<&Vec<u8>> = before.values().collect();
        let mut has: Vec<&Vec<u8>> = after.values().collect();
        had.sort();
        has.sort();
        assert!(had == has, "round {round}: contents changed");
        for (p, bytes) in &before {
            if !items.iter().any(|i| i.locked.is_none() && p.starts_with(&i.path)) {
                assert_eq!(after.get(p), Some(bytes), "round {round}: {} moved", p.display());
            }
        }
    }
    eprintln!("{listed} listed, {selected} without a doubt, in {rounds} rounds");
    assert!(rounds < 20 || selected > 10, "the piles were too easy: {selected} of {listed}");
}

/// What Windows does in the cases where other programs lose files. Each leaves the folder where it was, or
/// in the Recycle Bin whole, and never deletes it. The workflow sets the Recycle Bin up before each of them.
#[cfg(windows)]
mod windows {
    use super::*;

    fn whole(dir: &Path) -> bool {
        fs::read(dir.join("deep/file.bin")).is_ok_and(|b| b.len() == 5_000_000) && dir.join("small.txt").exists()
    }
    fn folder(t: &Tree) -> PathBuf {
        t.put("a/Cargo.toml", 1, 1);
        t.put("a/target/small.txt", 1, 1);
        t.put("a/target/deep/file.bin", 5_000_000, 1);
        t.0.join("a/target")
    }
    /// Moves it. It must be in place, or come back whole.
    fn in_place_or_back(dir: &Path) -> String {
        let result = to_bin(dir);
        let said = format!("{result:?}");
        if result.is_ok() {
            assert!(!dir.exists(), "it said yes and did nothing");
            put_back(dir, None).unwrap();
        }
        assert!(whole(dir), "damaged or gone after {said}");
        said
    }

    #[test]
    #[ignore]
    fn bin_as_usual() {
        let t = Tree::new("usual");
        let said = in_place_or_back(&folder(&t));
        assert!(said.starts_with("Ok"), "{said}");
    }
    #[test]
    #[ignore]
    fn bin_switched_off_or_too_small() {
        let t = Tree::new("off");
        let said = in_place_or_back(&folder(&t));
        eprintln!("RESULT {said}");
        assert!(!said.contains("Users") && !said.contains("0x"), "not for people: {said}");
    }
    #[test]
    #[ignore]
    fn network_drive() {
        let t = Tree::new("net");
        let dir = folder(&t);
        let local = plain(&dir).to_str().unwrap().to_string();
        let share = PathBuf::from(format!(r"\\localhost\{}${}", &local[..1], &local[2..]));
        assert!(share.exists(), "{}", share.display());
        let result = to_bin(&share);
        eprintln!("RESULT {} {result:?}", share.display());
        if result.is_ok() {
            let _ = put_back(&share, None);
        }
        assert!(whole(&dir), "{result:?}");
    }
    #[test]
    #[ignore]
    fn program_running_from_it() {
        let t = Tree::new("runs");
        let dir = folder(&t);
        let exe = dir.join("tool.exe");
        fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut child = Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let result = to_bin(&dir);
        let alive = child.try_wait().unwrap().is_none();
        eprintln!("RESULT {result:?}, still running: {alive}");
        child.kill().unwrap();
        child.wait().unwrap();
        if result.is_ok() {
            put_back(&dir, None).unwrap();
        }
        assert!(alive && whole(&dir) && exe.exists());
    }
    #[test]
    #[ignore]
    fn very_long_paths() {
        let t = Tree::new("long");
        let dir = folder(&t);
        let deep = (0..30).fold(dir.clone(), |p, n| p.join(format!("node_modules-{n:02}")));
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("end.txt"), "end").unwrap();
        eprintln!("RESULT {}", in_place_or_back(&dir));
        assert_eq!(fs::read_to_string(deep.join("end.txt")).unwrap(), "end");
    }
    /// The link in the folder leads to files outside. They must live through the emptying of the bin.
    #[test]
    #[ignore]
    fn links_that_lead_outside() {
        let t = Tree::new("junction");
        let dir = folder(&t);
        let outside = t.put("mine/precious.txt", 9, 1);
        let link = dir.join("linked");
        let made = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(plain(&link)).arg(plain(&t.0.join("mine"))).output().unwrap();
        assert!(made.status.success() && link.join("precious.txt").exists());
        assert!(!is_real_dir(&link), "a junction counts as a folder");
        assert_eq!(measure(&dir, &AtomicBool::new(false), |_| ()).0.files, 2);
        to_bin(&dir).unwrap();
        assert!(outside.exists());
        // Explorer empties the bin with the same shell operation.
        let ours = in_bin(&dir).unwrap();
        assert_eq!(ours.len(), 1);
        trash::os_limited::purge_all(&ours).unwrap();
        assert!(in_bin(&dir).unwrap().is_empty(), "it was not emptied");
        eprintln!("RESULT emptied, and the file outside is there: {}", outside.exists());
        assert!(outside.exists(), "emptying the bin followed the link");
    }
    #[test]
    #[ignore]
    fn a_scheduled_task_is_noticed() {
        let t = Tree::new("task");
        t.put("bot/package.json", 1, 1);
        let bot = t.0.join("bot");
        let run = format!("{}\\run.cmd", plain(&bot).display());
        assert!(Command::new("schtasks").args(["/create", "/f", "/sc", "daily", "/tn", "cleansweep-test", "/tr", &run]).output().unwrap().status.success());
        let uses = Uses::now(None);
        let _ = Command::new("schtasks").args(["/delete", "/f", "/tn", "cleansweep-test"]).output();
        assert!(uses.job_in(&bot) && !uses.job_in(&t.0.join("bo")));
    }
}

/// On a Mac or Linux: the Trash is emptied by removing what is in it. A link in there is only a link.
#[cfg(unix)]
#[test]
fn a_link_in_a_moved_folder_leads_nowhere_dangerous() {
    let t = Tree::new("linkout");
    let precious = t.put("mine/precious.txt", 9, 1);
    t.put("code/a/Cargo.toml", 1, 1);
    t.put("code/a/target/x", 1, 1);
    fs::create_dir_all(t.0.join("bin")).unwrap();
    std::os::unix::fs::symlink(t.0.join("mine"), t.0.join("code/a/target/linked")).unwrap();
    let moved = crate::demo::move_to_sample_bin(&t.0.join("code"), &t.0.join("code/a/target")).unwrap();
    assert!(moved.join("linked").is_symlink());
    fs::remove_dir_all(&moved).unwrap();
    assert!(precious.exists());
}

/// The samples must be found on every system, wherever its temp folder is.
#[test]
fn the_samples_can_be_searched() {
    let d = crate::demo::Demo::create().unwrap();
    let (tx, rx) = channel();
    scan(&d.root, &[], home(), OnceLock::new(), Arc::default(), tx);
    let items = listed(rx);
    assert_eq!(items.len(), 17);
    let now = SystemTime::now();
    let easy = items.iter().filter(|i| i.is_easy(30, now)).count();
    assert_eq!(easy, 11, "{:?}", items.iter().map(|i| (i.project_name(), i.caution.clone())).collect::<Vec<_>>());
    for i in items.iter().filter(|i| i.locked.is_none()) {
        assert_eq!(check(&i.path, i.found.kind, &d.root, &[], home().as_deref()), Ok(()));
    }
}

/// Real output of real tools, made by `.github/real-projects.sh` in the folder that REAL names. None of it may
/// be taken for someone's own work, and none of someone's work for output.
#[test]
#[ignore]
fn tells_real_output_from_what_people_put_there() {
    let root = fs::canonicalize(std::env::var("REAL").expect("REAL names the folder")).unwrap();
    let (tx, rx) = channel();
    let uses = OnceLock::new();
    let _ = uses.set(Uses::default());
    scan(&root, &[], None, uses, Arc::default(), tx);
    let mut items = listed(rx);
    items.sort_by(|a, b| a.path.cmp(&b.path));
    assert!(items.len() >= 5, "too few tools: {}", items.len());
    if let Some((n, of)) = std::env::var("SHARE").ok().and_then(|s| s.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()))) {
        items = items.into_iter().enumerate().filter(|(k, _)| k % of == n).map(|(_, i)| i).collect();
    }
    let mut wrong = vec![];
    let mut asked = 0;
    for i in &items {
        let project = i.path.parent().unwrap();
        let names = sources(project, &AtomicBool::new(false)).1;
        let name = i.path.strip_prefix(&root).unwrap().display().to_string();
        let hand = || by_hand(i.found.kind, &i.path, &names);
        eprintln!("REAL {name}: {} files, {}. {}", i.size.files, human(i.size.bytes), i.locked.or(i.caution.as_deref()).unwrap_or("no doubt"));
        if let Some(f) = hand() {
            wrong.push(format!("{name}: a build made {f}"));
            continue;
        }
        if i.locked.is_some() {
            wrong.push(format!("{name}: {:?}", i.locked));
        }
        // LOOK only asks whether the output itself raises an alarm.
        if std::env::var("LOOK").is_ok() {
            continue;
        }
        // Someone's files, in every folder up to three deep and in some of the deepest.
        let mut folders = vec![i.path.clone()];
        let (mut n, mut all) = (0, vec![]);
        while n < folders.len() {
            for e in fs::read_dir(&folders[n]).unwrap().flatten().filter(|e| e.file_type().unwrap().is_dir()) {
                folders.push(e.path());
            }
            n += 1;
        }
        let depth = |p: &Path| p.strip_prefix(&i.path).unwrap().components().count();
        let places: usize = std::env::var("PLACES").ok().and_then(|p| p.parse().ok()).unwrap_or(100);
        all.extend(folders.iter().filter(|p| depth(p) < 2).take(places * 6 / 10));
        all.extend(folders.iter().filter(|p| depth(p) >= 2).step_by((folders.len() * 10 / (places * 4)).max(1)));
        let (mut clear, mut soft) = (0, 0);
        for folder in &all {
            for (n, file) in ["thesis.docx", "budget.xlsx", "holiday.mov", "analysis.ipynb", "ideas.txt", "customers.csv", "deploy.sh"].into_iter().enumerate() {
                let p = folder.join(file);
                fs::write(&p, "mine").unwrap();
                // Made there after the build, or copied there with a date from long before it.
                let date = if (n + asked / 7) % 2 == 0 { SystemTime::now() + Duration::from_secs(3600) } else { SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000) };
                File::options().write(true).open(&p).unwrap().set_modified(date).unwrap();
                let seen = hand().is_some();
                fs::remove_file(&p).unwrap();
                asked += 1;
                let sure = ["docx", "xlsx", "mov", "ipynb"].iter().any(|x| file.ends_with(x));
                if !seen {
                    wrong.push(format!("{name}: missed {}", p.strip_prefix(&i.path).unwrap().display()));
                }
                (clear, soft) = (clear + usize::from(!seen && sure), soft + usize::from(!seen && !sure));
            }
        }
        // Someone changed an installed package by hand. This leaves a mark, so it comes last.
        if std::env::var("EDIT").is_ok() && matches!(i.found.kind, Kind::Node | Kind::Python) {
            let file = folders.iter().rev().flat_map(|d| fs::read_dir(d).unwrap().flatten()).map(|e| e.path()).find(|p| {
                let inside = p.strip_prefix(&i.path).unwrap();
                p.extension().is_some_and(|x| x == "js" || x == "py") && is_real_file(p) && !inside.starts_with(".bin") && !inside.starts_with(".cache")
            });
            let file = file.unwrap();
            let mut text = fs::read(&file).unwrap();
            text.push(b'\n');
            fs::write(&file, text).unwrap();
            let said = hand();
            eprintln!("     edited {}: {said:?}", file.strip_prefix(&i.path).unwrap().display());
            if said.is_none() {
                wrong.push(format!("{name}: missed the edit of {}", file.display()));
            }
        }
        eprintln!("     {} places: {clear} documents missed, {soft} of {} plain files missed", all.len(), all.len() * 3);
    }
    eprintln!("REAL {} folders, {asked} files put in", items.len());
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

/// Packages come with files of every kind, so only the record of their installation can tell.
#[test]
fn installed_packages_are_known_by_their_record() {
    let t = Tree::new("record");
    let later = |p: &PathBuf| File::options().write(true).open(p).unwrap().set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
    let ask = |kind, dir: &str| by_hand(kind, &t.0.join(dir), &HashSet::new());
    // Node: the lockfile knows the packages, and the record knows when they came.
    fs::write(t.put("web/package-lock.json", 1, 9), r#"{"node_modules/@a/b":{},"node_modules/c":{}}"#).unwrap();
    for f in [".package-lock.json", "@a/b/notes.docx", "c/readme.txt", "c/x.js"] {
        t.put(&format!("web/node_modules/{f}"), 1, 9);
    }
    assert_eq!(ask(Kind::Node, "web/node_modules"), None);
    let edited = t.0.join("web/node_modules/c/x.js");
    later(&edited);
    assert_eq!(ask(Kind::Node, "web/node_modules").as_deref(), Some("c/x.js"));
    t.put("web/node_modules/c/x.js", 1, 9);
    fs::rename(t.0.join("web/node_modules/c"), t.0.join("web/node_modules/cc")).unwrap();
    assert_eq!(ask(Kind::Node, "web/node_modules").as_deref(), Some("cc"));
    // Python: the record names every file.
    let site = "py/.venv/lib/python3.13/site-packages";
    for f in ["py/.venv/pyvenv.cfg", "py/.venv/bin/python3", "py/.venv/bin/activate.fish", "py/.venv/bin/tool", &format!("{site}/lib/a.py"), &format!("{site}/lib/data.csv"), &format!("{site}/lib/__pycache__/a.pyc")] {
        t.put(f, 1, 9);
    }
    fs::write(t.put(&format!("{site}/lib-1.dist-info/RECORD"), 1, 9), "lib/a.py,sha256=x,1\nlib/data.csv,,\n../../../bin/tool,,\nlib-1.dist-info/RECORD,,\n").unwrap();
    assert_eq!(ask(Kind::Python, "py/.venv"), None);
    for mine in ["bin/deploy.sh".to_string(), "lib/python3.13/site-packages/mine.py".into(), "lib/python3.13/site-packages/lib/extra.csv".into()] {
        let p = t.put(&format!("py/.venv/{mine}"), 1, 9);
        assert_eq!(ask(Kind::Python, "py/.venv"), Some(mine));
        fs::remove_file(p).unwrap();
    }
    later(&t.0.join(format!("{site}/lib/a.py")));
    assert_eq!(ask(Kind::Python, "py/.venv").as_deref(), Some("lib/python3.13/site-packages/lib/a.py"));
}

#[test]
fn xcodes_shared_caches_are_xcodes() {
    let t = Tree::new("caches");
    for f in ["generic/lock", "generic/v1.1/actions.db", "1OWCZJYTF40B2/SwiftShims.pcm", "modules.timestamp", "Session.modulevalidation"] {
        t.put(&format!("CompilationCache.noindex/{f}"), 1, 9);
    }
    let ask = || by_hand(Kind::Xcode, &t.0.join("CompilationCache.noindex"), &HashSet::new());
    assert_eq!(ask(), None);
    t.put("CompilationCache.noindex/generic/ideas.txt", 1, 9);
    assert_eq!(ask().as_deref(), Some("generic/ideas.txt"));
}

/// Hours can pass between the search and the move.
#[test]
fn notices_what_changed_since_the_search() {
    let t = Tree::new("since");
    for (f, days) in [("a/Cargo.toml", 90), ("a/src/main.rs", 90), ("a/target/debug/deps/x.rlib", 90)] {
        t.put(f, 1, days);
    }
    fs::write(t.0.join("a/.gitignore"), "target\n").unwrap();
    File::options().write(true).open(t.0.join("a/.gitignore")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(90 * 86_400)).unwrap();
    t.git("a", &["init", "-q"]);
    t.git("a", &["add", "."]);
    let item = t.scan_alone().remove(0);
    let again = || check_before_move(&item, &t.0, &[], None, Some(&Uses::default()));
    assert_eq!((item.caution.as_deref(), again()), (None, Ok(())));
    // A build, an edit, a note of someone's, and a program: each stops the move.
    let x = t.put("a/target/debug/deps/x.rlib", 1, 1);
    assert!(again().unwrap_err().contains("used since"));
    drop(x);
    t.put("a/target/debug/deps/x.rlib", 1, 90);
    t.put("a/src/main.rs", 1, 0);
    assert!(again().unwrap_err().contains("used since"));
    t.put("a/src/main.rs", 1, 90);
    let note = t.put("a/target/debug/ideas.txt", 1, 91);
    assert!(again().unwrap_err().contains("debug/ideas.txt"));
    fs::remove_file(note).unwrap();
    assert_eq!(again(), Ok(()));
    let busy = Uses { programs: vec![("node".into(), t.0.join("a"), true)], ..Uses::default() };
    assert!(check_before_move(&item, &t.0, &[], None, Some(&busy)).unwrap_err().contains("node is using it"));
}

/// Documentation lies where Rust puts it. But this file came hours after everything else, and alone.
#[test]
fn a_file_that_comes_alone_is_someones() {
    let t = Tree::new("alone");
    let kept = t.put("target/doc/ideas.txt", 1, 9);
    t.put("target/debug/deps/a.rlib", 1, 9);
    let ask = || by_hand(Kind::Rust, &t.0.join("target"), &HashSet::new());
    assert_eq!(ask(), None);
    File::options().write(true).open(kept).unwrap().set_modified(SystemTime::now() + Duration::from_secs(3 * 3600)).unwrap();
    assert_eq!(ask().as_deref(), Some("doc/ideas.txt"));
}

#[test]
fn putting_back_never_replaces_anything() {
    let t = Tree::new("back");
    t.put("bin/target-1/old", 1, 1);
    let (from, to) = (t.0.join("bin/target-1"), t.0.join("a/target"));
    assert!(put_back(&to, Some(&from)).unwrap_err().contains("project it belongs to is gone"));
    fs::create_dir_all(&to).unwrap();
    assert!(put_back(&to, Some(&from)).unwrap_err().contains("new folder"));
    assert!(from.join("old").exists());
    fs::remove_dir(&to).unwrap();
    assert_eq!(put_back(&to, Some(&from)), Ok(()));
    assert!(to.join("old").exists() && !from.exists());
}

/// Tools also come back alone, long after the last build. Nothing of that is someone's own.
#[test]
fn tools_may_come_back_later() {
    let t = Tree::new("later");
    let build = [
        (Kind::Rust, "target", "debug/deps/a.rlib", vec![".rustc_info.json", "criterion/a/report/index.html", "criterion/a/new/estimates.json", "debug/.cargo-lock"]),
        (Kind::Maven, "target", "classes/A.class", vec!["surefire-reports/TEST-a.xml", "surefire-reports/a.txt", "site/jacoco/jacoco.csv", "site/jacoco/index.html"]),
        (Kind::Gradle, "build", "classes/A.class", vec!["reports/problems/problems-report.html", "test-results/test/TEST-a.xml"]),
        (Kind::Gradle, ".gradle", "8.14/executionHistory/executionHistory.bin", vec!["file-system.probe", "8.14/fileChanges/last-build.bin", "vcs-1/gc.properties"]),
        (Kind::Web, ".next", "BUILD_ID", vec!["server/app/page.js", "server/pages-manifest.json", "types/app/page.ts", "trace"]),
        (Kind::DotNet, "obj", "Debug/net9.0/A.dll", vec!["project.assets.json", "project.nuget.cache"]),
        (Kind::Swift, ".build", "arm64-apple-macosx/debug/A.build/a.o", vec!["workspace-state.json", "debug.yaml", "arm64-apple-macosx/debug/Modules/A.abi.json", "arm64-apple-macosx/debug/description.json", "arm64-apple-macosx/debug/swift-version-7974D3F7F03D5E95.txt"]),
        (Kind::Xcode, "DerivedData", "Build/Products/Debug/a.o", vec!["Index.noindex/DataStore/v5/units/a.o-2ABC", "Logs/Build/LogStoreManifest.plist", "Logs/Build/x.xcactivitylog", "info.plist"]),
        (Kind::Xcode, "ModuleCache.noindex", "1OWCZJYTF40B2/a.pcm", vec!["Session.modulevalidation", "modules.timestamp"]),
    ];
    for (n, (kind, dir, made, later)) in build.into_iter().enumerate() {
        let dir = format!("{n}/{dir}");
        t.put(&format!("{dir}/{made}"), 1, 9);
        for (hour, f) in later.iter().enumerate() {
            // The two of a pair come together, and an hour or more after everything else.
            let p = t.put(&format!("{dir}/{f}"), 1, 9);
            File::options().write(true).open(&p).unwrap().set_modified(SystemTime::now() + Duration::from_secs(3600 * (1 + hour as u64 / 2))).unwrap();
        }
        let ask = || by_hand(kind, &t.0.join(&dir), &HashSet::new());
        assert_eq!(ask(), None, "{kind:?} {dir}");
        // And in the middle of all that, someone's note is still seen.
        for f in ["ideas.txt", "holiday.mov"] {
            let p = t.put(&format!("{dir}/{f}"), 1, 9);
            assert_eq!(ask().as_deref(), Some(f), "{kind:?} {dir}");
            fs::remove_file(p).unwrap();
        }
    }
}
