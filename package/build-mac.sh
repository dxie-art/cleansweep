#!/bin/bash
# build-mac.sh: builds out/Cleansweep.app for Apple silicon and Intel. sign-mac.sh signs it.
set -euo pipefail
export MACOSX_DEPLOYMENT_TARGET=11.0 # the same as in Info.plist
rustup target add aarch64-apple-darwin x86_64-apple-darwin
for cpu in aarch64 x86_64; do cargo build --release --locked --target $cpu-apple-darwin; done
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
app=out/Cleansweep.app/Contents
rm -rf out; mkdir -p $app/MacOS $app/Resources
lipo -create target/{aarch64,x86_64}-apple-darwin/release/cleansweep -output $app/MacOS/cleansweep
cp icon.icns $app/Resources/
cp package/Info.plist $app/
plutil -replace CFBundleShortVersionString -string "$version" $app/Info.plist
plutil -replace CFBundleVersion -string "$version" $app/Info.plist
