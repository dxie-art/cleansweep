<img src="icon.svg" width="72" alt="">

# Cleansweep

Building software fills your disk with folders you can build again: `node_modules`, `target`, Xcode's DerivedData. Cleansweep finds them across all your projects and moves the old ones to the Trash.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
  <img src="docs/screenshot.png" width="720" alt="Cleansweep: the kinds of build folders with their sizes on the left, and on the right 54.6 MB in 11 folders, a Move to Trash button, and the list of folders with age and size">
</picture>

## Use

Choose the folder that holds your projects. Cleansweep lists the build folders in it, selects those that nobody has touched for a month and that are safe to make again, and shows how much space that is. Change the time, tick or untick folders, and press **Move to Trash**. **Put back** undoes it.

The sidebar narrows the list to one kind. The number and the button are then about that kind only.

It remembers the folder and scans it again the next time.

## Get it

**[Download Cleansweep](https://github.com/dxie-art/cleansweep/releases/latest)** for Mac, Windows or Linux.

- **Mac**: open `Cleansweep.dmg` and drag the app to Applications. For macOS 11 or later, with Apple silicon or Intel.
- **Windows**: run `Cleansweep.exe`, there is nothing to install. For Windows 10 or later. It is not signed yet, so Windows warns you the first time: choose More info, then Run anyway.
- **Linux**: unpack `Cleansweep-Linux.tar.gz` and run `cleansweep`. For 64-bit Intel and AMD, from the age of Ubuntu 22.04. The window needs `libxkbcommon-x11`.

You also need [Git](https://git-scm.com), so that Cleansweep can see which projects are yours.

To build it yourself, with [Rust](https://rustup.rs):

```
git clone https://github.com/dxie-art/cleansweep
cd cleansweep
cargo run --release -- --demo  # look around with sample projects in a temp folder
cargo run --release            # your own projects
```

## What it finds

A folder's name is never enough. It is listed only when the file that proves what it is sits with it.

| Folder | Proof |
| --- | --- |
| `node_modules`, `.next`, `.nuxt`, `.svelte-kit`, `.parcel-cache` | `package.json` beside it |
| `target` | `Cargo.toml` or `pom.xml` beside it |
| `.venv`, `venv`, `env` | `pyvenv.cfg` inside it |
| `build`, `.gradle` | `build.gradle`, `settings.gradle` or their `.kts` forms beside it |
| `build`, `.dart_tool` | `pubspec.yaml` beside it |
| `bin`, `obj` | a `.csproj`, `.fsproj` or `.vbproj` beside it |
| `.build` | `Package.swift` beside it |
| Folders in Xcode's DerivedData, and its shared caches | `info.plist` inside it, or Xcode's own name for the cache |
| Any folder made with `xcodebuild -derivedDataPath` | Xcode's own files inside it, and nothing else |
| Xcode's device support files | `Symbols` inside it |

Xcode's folders in `~/Library` are always searched. Hidden folders and installed programs are not, except `.claude/worktrees`.

On a Mac it also counts simulators for iOS versions you no longer have. Only Xcode can remove those cleanly, and for good, so Cleansweep gives you the command and does not run it.

Xcode Archives are never listed. They cannot be built again, and you need them to read crash reports.

## What is selected for you

Only folders beyond doubt: the project is tracked by Git, Git ignores the build folder, there is a lockfile, and neither the project nor the build changed for the time you choose. Also Xcode data that is old, or whose project no longer exists.

Everything else is listed without a tick, with the reason in pink:

- It has a file that no build made. The app names it.
- A program is running in the project, a background job uses it, or a command links into it.
- It is not in Git, or Git sees new files in it.
- It holds a release build, a database or a key.
- It has no lockfile, so a reinstall may pick different versions.
- It is in a synced folder, such as Dropbox or iCloud Drive. Your other computers would lose it too.
- It is device support for Xcode.

## Safety

**Nothing is deleted.** Folders go to the Trash or the Recycle Bin, whole. The app has no code that deletes anything but its own samples and one empty folder of its own, and a test makes sure of that. Where Windows cannot recycle, the folder stays.

**Some places cannot be searched or moved, even if you choose them:** the system, installed programs, other people's folders, and hidden folders, where programs keep their own files. On a Mac or Linux, the app also refuses to run as the administrator.

**Some folders are never moved:** those with files that Git tracks, a Git repository inside, or files next to a Python environment's own. If Git is missing or cannot answer, nothing in a repository is moved.

**Your own files are noticed**, even those that Git ignores. The app has to explain every file in a build folder before it selects the folder. npm, yarn, pnpm and Python keep records of what they installed and when. Compilers use a fixed layout, and write their files in company, while people add one at a time.

**It promises only what works on your computer.** Before the first move, the app sends an empty folder of its own to the Trash and takes it out again. Some Macs guard the Trash even from the app that filled it. Then Finder does it, and macOS asks once whether Cleansweep may control Finder. If you say no, the app tells you to drag folders out yourself.

**Every check runs again right before each move.** A folder in use stays, and so do Xcode's folders while Xcode is open. If anything changed since the search, the folder stays. If a moved folder cannot be found in the Trash, the app stops at once.

Links are never followed. There is no network access. The only thing saved is the path of the last folder. A search uses at most half the computer's processors.

### How this is tested

- A made-up disk with system folders, installed programs and other people's files that look exactly like build folders. None may be listed, and over 5,000 attempts to move them must fail.
- Random piles of projects with someone's own files strewn in. No file may be lost.
- The real output of twelve tools, with thousands of personal files hidden in it, some with old dates, and packages changed by hand. Each must be noticed, and nothing else.
- On a real Mac: real Xcode builds and the real Trash, with every file compared before and after. Then with the Trash closed to the app, the way macOS closes it, and with Finder refusing to help.
- On a real PC: the program used with the mouse, and the Recycle Bin switched off, too small and forbidden by policy, a network drive, a running program, very long paths, and links that lead outside.

## Good to know

- Age is the last change to the project's own files or the last build, whichever is newer. `.git` and `.claude` do not count. A fresh clone looks new.
- Sizes are estimates. Files that pnpm shares between projects are counted once and stay on disk while another folder uses them. This works on macOS and Linux.
- Inside a tool's own subfolders, two of your files can still pass for the tool's: one that lands there within a minute of a build, and one of the kind the tool writes there itself, such as a script among a website's scripts.

## Tests

```
cargo test
```

More tests move real folders to the system Trash and back, build a package with Xcode, and search the output of whatever tools are installed:

```
.github/real-projects.sh /tmp/real    # in an empty folder; wait a minute afterwards
REAL=/tmp/real cargo test -- --ignored
```

MIT licensed. The fonts, Inter and Geist Mono, are under the SIL Open Font License. On a Mac, Cleansweep uses the system's San Francisco instead.
