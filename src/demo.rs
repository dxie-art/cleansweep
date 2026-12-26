use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// A sample tree in the system temp folder, removed again when dropped.
pub struct Demo {
    base: PathBuf,
    pub root: PathBuf,
}

fn put(p: &Path, kb: usize, days: u64) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, vec![b'x'; kb * 1024]).unwrap();
    let t = SystemTime::now() - Duration::from_secs(days * 86_400 + 60);
    File::options().write(true).open(p).and_then(|f| f.set_modified(t)).unwrap();
}

impl Demo {
    pub fn create() -> std::io::Result<Demo> {
        let base = fs::canonicalize(std::env::temp_dir())?.join(format!("cleansweep-sample-{}", std::process::id()));
        let root = base.join("code");
        // It is deleted on exit, so it must be new: this fails if anything is there.
        fs::create_dir(&base)?;
        fs::create_dir(base.join("bin"))?;
        let projects: [(&str, &str, &str, &str, usize, u64); 15] = [
            ("shop/storefront", "package.json", "src/app.ts", "node_modules", 9200, 214),
            ("shop/storefront", "package.json", "src/app.ts", ".next", 3100, 214),
            ("shop/admin", "package.json", "src/main.ts", "node_modules", 6400, 3),
            ("archive/2023-landing", "package.json", "index.js", "node_modules", 5100, 902),
            ("tools/log-viewer", "Cargo.toml", "src/main.rs", "target", 11800, 131),
            ("tools/image-resize", "Cargo.toml", "src/lib.rs", "target", 4700, 47),
            ("tools/tiny-parser", "Cargo.toml", "src/lib.rs", "target", 2100, 1),
            ("ml/price-model", "pyproject.toml", "train.py", ".venv", 7400, 365),
            ("ml/scratch", "notes.py", "try.py", "venv", 2600, 498),
            ("android/fieldnotes", "build.gradle.kts", "app/Main.kt", "build", 3900, 88),
            ("android/fieldnotes", "build.gradle.kts", "app/Main.kt", ".gradle", 900, 88),
            ("work/invoice-service", "pom.xml", "src/App.java", "target", 1800, 610),
            ("work/label-printer", "LabelPrinter.csproj", "Program.cs", "bin", 1500, 270),
            ("work/label-printer", "LabelPrinter.csproj", "Program.cs", "obj", 700, 270),
            ("mobile/trail-map", "pubspec.yaml", "lib/main.dart", "build", 3300, 19),
        ];
        for (project, marker, source, output, kb, days) in projects {
            let p = root.join(project);
            put(&p.join(marker), 1, days);
            put(&p.join(source), 2, days);
            for n in 0..kb / 100 {
                // Where the real tools put theirs.
                let part = match output {
                    "node_modules" => format!("part-{n}/index.js"),
                    ".next" => format!("cache/part-{n}.pack"),
                    ".venv" | "venv" => format!("lib/part-{n}.pyc"),
                    "bin" | "obj" => format!("Debug/part-{n}.dll"),
                    ".gradle" => format!("8.14/part-{n}.bin"),
                    "build" => format!("intermediates/part-{n}.bin"),
                    _ if marker == "pom.xml" => format!("classes/Part{n}.class"),
                    _ => format!("debug/deps/part-{n}.rlib"),
                };
                put(&p.join(output).join(part), 100, days);
            }
            if output.contains("venv") {
                put(&p.join(output).join("pyvenv.cfg"), 1, days);
            }
        }
        for (project, days) in [("shop/storefront", 214), ("shop/admin", 3), ("archive/2023-landing", 902)] {
            put(&root.join(project).join("node_modules/.package-lock.json"), 1, days);
        }
        let lock = root.join("shop/storefront/package-lock.json");
        fs::write(&lock, (0..100).map(|n| format!("\"node_modules/part-{n}\"\n")).collect::<String>())?;
        File::options().write(true).open(&lock)?.set_modified(SystemTime::now() - Duration::from_secs(214 * 86_400 + 60))?;
        put(&root.join("photos/build/keep-me.txt"), 1, 30);
        // Xcode's data for a project that no longer exists, and a folder that Git tracks.
        let gone = root.join("DerivedData/Fieldbook-gktsubpvcubigcaapqxtftgxkdby");
        put(&gone.join("Build/Products/app.bin"), 8300, 12);
        fs::write(gone.join("info.plist"), "<plist><dict><key>WorkspacePath</key><string>/no/such/Fieldbook.xcodeproj</string></dict></plist>")?;
        let tracked = root.join("archive/print-shop");
        put(&tracked.join("package.json"), 1, 700);
        put(&tracked.join("node_modules/part.bin"), 1200, 700);
        for args in [&["init", "-q"][..], &["add", "-f", "-A"]] {
            let _ = Command::new("git").arg("-C").arg(&tracked).args(args).output();
        }
        put(&root.join("ml/price-model/uv.lock"), 1, 365);
        let mut names: Vec<(&str, u64)> = projects.iter().map(|p| (p.0, p.5)).collect();
        names.dedup();
        for (project, days) in names.into_iter().filter(|p| p.0 != "ml/scratch") {
            let p = root.join(project);
            put(&p.join(".gitignore"), 1, days);
            fs::write(p.join(".gitignore"), "node_modules\n.next\ntarget\n.venv\nbuild\n.gradle\nbin\nobj\n")?;
            let run = |args: &[&str]| {
                let _ = Command::new("git").arg("-C").arg(&p).args(["-c", "user.name=Sample", "-c", "user.email=sample@example.invalid", "-c", "commit.gpgsign=false"]).args(args).output();
            };
            run(&["init", "-q"]);
            run(&["add", "-A"]);
            run(&["commit", "-q", "-m", "Sample"]);
            File::options().write(true).open(p.join(".gitignore"))?.set_modified(SystemTime::now() - Duration::from_secs(days * 86_400 + 60))?;
        }
        Ok(Demo { base, root })
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// Moves a sample folder to the bin beside the sample root. That bin is deleted on exit, so nothing else may enter it.
pub fn move_to_sample_bin(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if path == root || !path.starts_with(root) {
        return Err("This is not one of the sample folders.".into());
    }
    let bin = root.with_file_name("bin");
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let free = (1..).map(|n| bin.join(format!("{name}-{n}"))).find(|p| !p.exists()).unwrap();
    fs::rename(path, &free).map(|()| free).map_err(|e| e.to_string())
}
