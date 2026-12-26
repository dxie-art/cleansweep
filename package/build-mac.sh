#!/bin/bash
# build-mac.sh: builds out/Cleansweep.app for Apple silicon and Intel, and out/disk, what lies beside it in the disk
# image. sign-mac.sh signs the app and makes the image.
set -euo pipefail
export MACOSX_DEPLOYMENT_TARGET=11.0 # the same as in Info.plist
rustup target add aarch64-apple-darwin x86_64-apple-darwin
for cpu in aarch64 x86_64; do cargo build --release --locked --target $cpu-apple-darwin; done
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
app=out/Cleansweep.app/Contents
rm -rf out; mkdir -p $app/MacOS $app/Resources
lipo -create target/{aarch64,x86_64}-apple-darwin/release/cleansweep -output $app/MacOS/cleansweep
# The icon in layers, which macOS 26 lights by itself, and the picture for older ones.
xcrun actool package/Cleansweep.icon --compile $app/Resources --app-icon Cleansweep --platform macosx --target-device mac \
  --minimum-deployment-target 11.0 --output-partial-info-plist out/icon.plist --output-format human-readable-text --warnings --errors
[ -f $app/Resources/Assets.car ]; rm -f $app/Resources/Cleansweep.icns; cp icon.icns $app/Resources/
cp package/Info.plist $app/
plutil -replace CFBundleShortVersionString -string "$version" $app/Info.plist
plutil -replace CFBundleVersion -string "$version" $app/Info.plist

# Finder keeps the look of a window in a hidden file. dmgbuild knows how to write it, so an image is made only for that.
python3 -m venv out/venv && out/venv/bin/pip install -q dmgbuild==2.0.0
out/venv/bin/dmgbuild -s package/disk.py Cleansweep out/model.dmg
mkdir out/disk; at=$(mktemp -d); hdiutil attach -quiet -nobrowse -readonly -mountpoint "$at" out/model.dmg
cp "$at"/.DS_Store "$at"/.background.tiff out/disk/; cp icon.icns out/disk/.VolumeIcon.icns; ln -s /Applications out/disk/Applications
hdiutil detach -quiet "$at"; rm -r out/venv out/model.dmg out/icon.plist
