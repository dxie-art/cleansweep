#!/bin/bash
# Opens the packaged app on the Mac and uses it with the mouse, on a 1024 by 768 screen.
swiftc -O .github/ui.swift -o /tmp/ui 2>&1 | grep error:
ui() { /tmp/ui "$@"; sleep 1.2; }
picture() { screencapture -x "/tmp/$1.png"; sips -s format jpeg -s formatOptions 60 "/tmp/$1.png" --out "/tmp/$1.jpg" >/dev/null; echo "PICTURE $1"; base64 -i "/tmp/$1.jpg" -b 160; echo "END $1"; }
state() { echo "$1: old has [$(ls ~/Developer/old | tr '\n' ' ')], Trash has [$(ls ~/.Trash | tr '\n' ' ')]"; }
rm -rf ~/Developer; mkdir -p ~/Developer
for p in old new bot; do
  mkdir -p ~/Developer/$p/target/debug/deps; echo '[package]' > ~/Developer/$p/Cargo.toml; echo target > ~/Developer/$p/.gitignore
  head -c 30000000 /dev/urandom > ~/Developer/$p/target/debug/deps/liba.rlib
  git -C ~/Developer/$p init -q; git -C ~/Developer/$p add .; git -C ~/Developer/$p -c user.name=T -c user.email=t@example.invalid commit -qm x
done
for p in old bot; do find ~/Developer/$p -not -path '*/.git/*' -type f -exec touch -t 202601010000 {} +; done
(cd ~/Developer/bot && exec python3 -c 'import time; time.sleep(900)' >/dev/null 2>&1) & bot=$!
# An installed program with files that look like a project.
mkdir -p ~/Library/Application\ Support/Chat/resources/app/node_modules/a; echo '{}' > ~/Library/Application\ Support/Chat/resources/app/package.json; echo x > ~/Library/Application\ Support/Chat/resources/app/node_modules/a/i.js
prints() { (cd ~ && find Developer Library/Application\ Support/Chat Library/Developer/Xcode Documents Desktop -type f -not -name .DS_Store -print0 2>/dev/null | sort -z | xargs -0 shasum | shasum | cut -c1-16); }

# Control: may an ordinary app look into the Trash on this machine?
mkdir -p /tmp/Control.app/Contents/MacOS
echo 'import Foundation; let r: String; do { r = "allowed, \(try FileManager.default.contentsOfDirectory(atPath: NSHomeDirectory() + "/.Trash").count) items" } catch { r = "refused: \(error.localizedDescription)" }; try! r.write(toFile: "/tmp/control.txt", atomically: true, encoding: .utf8)' > /tmp/control.swift
swiftc /tmp/control.swift -o /tmp/Control.app/Contents/MacOS/Control
plutil -create xml1 /tmp/Control.app/Contents/Info.plist
plutil -insert CFBundleExecutable -string Control /tmp/Control.app/Contents/Info.plist
plutil -insert CFBundleIdentifier -string art.dxie.control /tmp/Control.app/Contents/Info.plist
codesign --force --sign - /tmp/Control.app; open /tmp/Control.app; sleep 3
echo "CONTROL an ordinary app reading the Trash: $(cat /tmp/control.txt 2>/dev/null || echo 'no answer, probably waiting for permission')"; csrutil status

xcrun simctl shutdown all
id=$(xcrun simctl create Old "$(xcrun simctl list devicetypes | grep -m1 -oE 'com.apple.*iPhone-17[^)]*')" 2>/dev/null)
# The service writes this file too, so it may take more than one try until Xcode itself calls the simulator unavailable.
old=0; for try in 1 2 3 4 5; do
  sudo pkill -9 -f CoreSimulatorService; sleep 1
  plutil -replace runtime -string com.apple.CoreSimulator.SimRuntime.iOS-17-0 ~/Library/Developer/CoreSimulator/Devices/$id/device.plist
  old=$(xcrun simctl list devices unavailable | grep -c "(unavailable"); [ "$old" -gt 0 ] && break
done
echo "SIMULATORS that Xcode calls unavailable: $old, after $try tries, made as '$id'"; [ "$old" -gt 0 ] || bad="$bad simulator-setup"

rm -rf ~/Library/Application\ Support/Cleansweep
open out/Cleansweep.app; sleep 5; picture first_run
ui press "~/Developer"; sleep 4; picture found
echo "== as VoiceOver reads it"; ui tree
ui drag 600 45 620 65; picture dragged; ui drag 620 65 600 45
state "before"; one=$(prints)
ui press "Move to Trash"; picture confirm
ui press "Move to Trash" lowest; sleep 1; picture moved; state "moved"
ui press "Put back"; state "put back"; two=$(prints)
echo "FINGERPRINT of every file, before $one and after moving and putting back $two: $([ "$one" = "$two" ] && echo the same || echo DIFFERENT)"; [ "$one" = "$two" ] || bad="$bad fingerprint"
ui press "bot, *"; ui press "Move to Trash"; picture running; ui press "Move to Trash" lowest; sleep 2; picture refused
[ -d ~/Developer/bot/target ] || bad="$bad bot"; echo "bot, while it runs: [$(ls ~/Developer/bot | tr '\n' ' ')]"; ui press "Put back"; ui press "Done"; kill $bot
ui press "Old simulators*" | tee /tmp/pressed; grep -q "^pressing" /tmp/pressed || bad="$bad simulators"; picture simulators
cp /bin/sleep /tmp/Xcode; codesign --force --sign - /tmp/Xcode; /tmp/Xcode 60 & sleep 1; echo "Xcode stands in as process: $(pgrep -x 'Xcode|xcodebuild')"
ui press "All builds*"; ui press "Untouched for 1 month"; picture menu; ui press "Any age"; ui press "Move to Trash"
ui press "Move to Trash" lowest; sleep 2; picture xcode_open; state "with Xcode open"; echo "DerivedData has [$(ls ~/Library/Developer/Xcode/DerivedData | tr '\n' ' ')]"
kill %1; ui press "Done"; pkill -x cleansweep; sleep 1
osascript -e 'tell application "System Events" to tell appearance preferences to set dark mode to true'
open out/Cleansweep.app; sleep 6; picture reopened
pkill -x cleansweep; sleep 1; open out/Cleansweep.app --args "$HOME/Library/Application Support"; sleep 4; picture forbidden
echo "Chat still has [$(ls ~/Library/Application\ Support/Chat/resources/app | tr '\n' ' ')]"

echo "== A Mac that guards its Trash"
# What macOS does to an app without Full Disk Access, done here with its sandbox: the app may put things into
# the Trash, but neither look into it nor take anything out. The helper that speaks to Finder is left out of
# the sandbox, because Finder takes no orders from there, and on a real Mac it is in none.
cat > /tmp/guard.sb <<G
(version 1)
(allow default)
(deny file-read-data file-write-unlink (subpath "$HOME/.Trash"))
G
# As if the person said no to Finder: here the helper is held back too.
cp /tmp/guard.sb /tmp/guard-no-finder.sb
echo '(allow process-exec (with no-sandbox) (literal "/usr/bin/osascript"))' >> /tmp/guard.sb
mkdir -p ~/.Trash/proof; echo "GUARD look: $(sandbox-exec -f /tmp/guard.sb ls ~/.Trash 2>&1 | tail -1) / take out: $(sandbox-exec -f /tmp/guard.sb mv ~/.Trash/proof /tmp/proof 2>&1 | tail -1)"
fresh() { for p in old bot; do rm -rf ~/Developer/$p/target; mkdir -p ~/Developer/$p/target/debug/deps; head -c 20000000 /dev/urandom > ~/Developer/$p/target/debug/deps/liba.rlib; touch -t 202601010000 ~/Developer/$p/target/debug/deps/liba.rlib; done; }
# Both projects that are moved here, each file by its contents.
every() { (cd ~/Developer && find old bot -type f -not -path '*/.git/*' -print0 | sort -z | xargs -0 shasum); }
guarded() {
  pkill -x cleansweep; sleep 1; fresh; every > /tmp/one
  sandbox-exec -f "$1" out/Cleansweep.app/Contents/MacOS/cleansweep ~/Developer 2>/tmp/guarded.log & sleep 6
  ui press "Move to Trash"; sleep 4; picture "$2_confirm"
  ui press "Move to Trash" lowest; sleep 2; picture "$2_moved"; state "$2, moved"
  if ui press "Put back" | tee /tmp/pressed | grep -q "^no "; then offered=no; else offered=yes; fi; cat /tmp/pressed; sleep 5; picture "$2_back"; state "$2, put back"
  every > /tmp/two; head -5 /tmp/guarded.log
  # Finder leaves a note of its own in folders it works in, as it does everywhere. Any other difference counts.
  diff /tmp/one /tmp/two | grep '^[<>]' | tee /tmp/different | cut -c1-160; echo "GUARD $2: $(wc -l < /tmp/one | tr -d ' ') files compared, $(grep -c 'DS_Store$' /tmp/different) new notes of Finder, $(grep -vc 'DS_Store$' /tmp/different) other differences"
  back=$(grep -qv 'DS_Store$' /tmp/different && echo no || echo yes)
  echo "GUARD $2: Put back offered: $offered. Everything back, byte for byte: $back."
  # It may only offer what works.
  [ "$offered" = "$3" ] && [ "$back" = "$3" ] || bad="$bad $2"
}
guarded /tmp/guard.sb guarded yes
guarded /tmp/guard-no-finder.sb nofinder no
pkill -x cleansweep
[ -d ~/Library/Application\ Support/Chat/resources/app/node_modules/a ] || bad="$bad chat"
# May an app that is signed like this one ask Finder for help? macOS must put the question to the person.
cat > /tmp/ask.swift <<'S'
import Foundation
let p = Process(), out = Pipe(); p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript"); p.arguments = ["-e", "tell application \"Finder\" to get name of home"]; p.standardOutput = out; p.standardError = out
try! p.run(); let end = Date() + 8; while p.isRunning && Date() < end { usleep(100_000) }
let answer = p.isRunning ? "macOS asks the person" : String(data: out.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)!
try! answer.write(toFile: "/tmp/ask.txt", atomically: true, encoding: .utf8); p.terminate()
S
a=/tmp/Ask.app/Contents; mkdir -p $a/MacOS; swiftc /tmp/ask.swift -o $a/MacOS/ask; plutil -create xml1 $a/Info.plist
plutil -insert CFBundleExecutable -string ask $a/Info.plist; plutil -insert CFBundleIdentifier -string art.dxie.ask $a/Info.plist; plutil -insert NSAppleEventsUsageDescription -string "A test." $a/Info.plist
codesign --force --options runtime --entitlements package/mac.entitlements --sign - /tmp/Ask.app; open /tmp/Ask.app; sleep 10
echo "FINDER $(cat /tmp/ask.txt)"; picture finder_question; grep -q "asks the person" /tmp/ask.txt || bad="$bad entitlement"
echo "WRONG:${bad:- nothing}"; [ -z "$bad" ]
