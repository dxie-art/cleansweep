#!/bin/bash
# try-mac.sh <disk image> <signed|rehearsal>: installs the app the way people do, and opens it.
set -euo pipefail
echo "$(sw_vers -productVersion) on $(uname -m)"
place=$(mktemp -d); hdiutil attach -quiet -nobrowse -mountpoint "$place" "$1"
ls "$place"; app=/Applications/Cleansweep.app; ditto "$place/Cleansweep.app" $app; hdiutil detach -quiet "$place"
lipo -archs $app/Contents/MacOS/cleansweep; codesign --verify --strict --deep --verbose=2 $app
codesign -d --entitlements - --verbose=2 $app 2>&1 | grep -E "Authority|flags|Timestamp|apple-events"
if [ "$2" = signed ]; then
  # The questions that macOS asks when someone opens a download.
  spctl --assess --type open --context context:primary-signature --verbose=2 "$1"
  spctl --assess --type execute --verbose=2 $app
  xcrun stapler validate "$1"; xcrun stapler validate $app
fi
open $app --args --demo; sleep 8; screencapture -x /tmp/open.png || true
pid=$(pgrep -x cleansweep) || { echo "It did not stay open."; ls ~/Library/Logs/DiagnosticReports | tail; exit 1; }
echo "It runs, as process $pid, with $(ls -d "$TMPDIR"cleansweep-sample-* | wc -l | tr -d ' ') set of samples"
sips -s format jpeg -s formatOptions 50 -Z 1000 /tmp/open.png --out /tmp/open.jpg >/dev/null && { echo "PICTURE open"; base64 -i /tmp/open.jpg -b 160; echo "END open"; }
