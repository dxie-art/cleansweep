#!/bin/bash
# sign-mac.sh <identity>: signs out/Cleansweep.app and puts it into out/Cleansweep.dmg. "-" signs without a name.
# With APPLE_KEY (the text of the .p8 file), APPLE_KEY_ID and APPLE_ISSUER_ID, Apple checks both as well.
set -euo pipefail
identity=$1; app=out/Cleansweep.app; dmg=out/Cleansweep.dmg
time=--timestamp; [ "$identity" = - ] && time=--timestamp=none

# Apple looks for malware and answers with a ticket. The ticket is attached, so that it also counts offline.
checked() { # <file to send> <file that gets the ticket>
  [ -n "${APPLE_KEY:-}" ] || return 0
  key=$(mktemp); printf '%s\n' "$APPLE_KEY" > "$key"
  access=(--key "$key" --key-id "$APPLE_KEY_ID" --issuer "$APPLE_ISSUER_ID")
  xcrun notarytool submit "$1" "${access[@]}" --wait --timeout 40m --output-format json > out/answer.json || true
  status=$(plutil -extract status raw out/answer.json || echo "no answer"); echo "Apple on $1: $status"
  if [ "$status" != Accepted ]; then
    cat out/answer.json; xcrun notarytool log "$(plutil -extract id raw out/answer.json)" "${access[@]}" || true
    rm -f "$key"; exit 1
  fi
  rm -f "$key"; xcrun stapler staple "$2"
}

# The entitlement is what Apple asks for before a signed app may ask Finder for help. GitHub's Macs do not insist on
# it, but others are said to refuse without a question.
codesign --force --options runtime $time --entitlements package/mac.entitlements --sign "$identity" $app
codesign --verify --strict --verbose=2 $app
ditto -c -k --keepParent $app out/app.zip; checked out/app.zip $app; rm out/app.zip

# An image that can still be changed, to give the disk its icon, and then one that cannot.
ditto $app out/disk/Cleansweep.app; hdiutil create -quiet -volname Cleansweep -srcfolder out/disk -fs HFS+ -format UDRW -ov out/draft.dmg
at=$(mktemp -d); hdiutil attach -quiet -nobrowse -noautoopen -mountpoint "$at" out/draft.dmg; xcrun SetFile -a C "$at"; rm -rf "$at/.fseventsd"; hdiutil detach -quiet "$at"
hdiutil convert -quiet out/draft.dmg -format ULFO -ov -o $dmg; rm -r out/draft.dmg out/disk
codesign --force $time --sign "$identity" $dmg
checked $dmg $dmg
