#!/bin/bash
# try-mac.sh <disk image> <signed|rehearsal>: installs the app the way people do, and opens it.
set -euo pipefail
echo "$(sw_vers -productVersion) on $(uname -m)"
# The window that opens with the disk image, on a light and on a dark Mac.
picture() { screencapture -x "/tmp/$1.png" || true; sips -s format jpeg -s formatOptions 70 -Z 1400 "/tmp/$1.png" --out "/tmp/$1.jpg" >/dev/null && { echo "PICTURE $1"; base64 -i "/tmp/$1.jpg" -b 160; echo "END $1"; }; }
for look in false true; do
  osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $look"
  open "$1"; sleep 6; picture disk_$look; hdiutil detach -quiet /Volumes/Cleansweep; sleep 1
done
place=$(mktemp -d); hdiutil attach -quiet -nobrowse -mountpoint "$place" "$1"
ls "$place"; app=/Applications/Cleansweep.app; ditto "$place/Cleansweep.app" $app; hdiutil detach -quiet "$place"
lipo -archs $app/Contents/MacOS/cleansweep; codesign --verify --strict --deep --verbose=2 $app
codesign -d --entitlements - --verbose=2 $app 2>&1 | grep -E "Authority|flags|Timestamp|apple-events"
# The icon as macOS shows it.
swift - $app /tmp/icon.png <<'S' && { echo "PICTURE icon"; base64 -i /tmp/icon.png -b 160; echo "END icon"; }
import AppKit
let icon = NSWorkspace.shared.icon(forFile: CommandLine.arguments[1]), n = 512
let to = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: n, pixelsHigh: n, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: to); icon.draw(in: NSRect(x: 0, y: 0, width: n, height: n))
try! to.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
S
if [ "$2" = signed ]; then
  # The questions that macOS asks when someone opens a download.
  spctl --assess --type open --context context:primary-signature --verbose=2 "$1"
  spctl --assess --type execute --verbose=2 $app
  xcrun stapler validate "$1"; xcrun stapler validate $app
fi
open $app --args --demo; sleep 8; picture open
pid=$(pgrep -x cleansweep) || { echo "It did not stay open."; ls ~/Library/Logs/DiagnosticReports | tail; exit 1; }
echo "It runs, as process $pid, with $(ls -d "$TMPDIR"cleansweep-sample-* | wc -l | tr -d ' ') set of samples"
