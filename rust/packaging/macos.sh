#!/bin/bash
# Joins the two builds into one universal app, as a .dmg and a .zip.
#   rust/packaging/macos.sh   (after building both Apple targets in release)
set -euo pipefail
rust=$(cd "$(dirname "$0")/.." && pwd)
dist=$rust/../dist
work=$(mktemp -d)
mkdir -p "$dist"
app="$work/Polaris Rust.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

lipo -create -output "$app/Contents/MacOS/polaris" \
  "$rust/target/aarch64-apple-darwin/release/polaris" \
  "$rust/target/x86_64-apple-darwin/release/polaris"
lipo "$app/Contents/MacOS/polaris" -verify_arch arm64 x86_64

icons=$work/polaris.iconset
mkdir -p "$icons"
for size in 16 32 128 256; do
  sips -z $size $size "$rust/polaris-app/assets/polaris.png" --out "$icons/icon_${size}x${size}.png" >/dev/null
done
cp "$icons/icon_32x32.png" "$icons/icon_16x16@2x.png"
cp "$icons/icon_256x256.png" "$icons/icon_128x128@2x.png"
iconutil -c icns -o "$app/Contents/Resources/polaris.icns" "$icons"
cp "$rust/../LICENSE" "$app/Contents/Resources/LICENSE"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$rust/Cargo.toml" | head -1)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Polaris Rust</string>
  <key>CFBundleDisplayName</key><string>Polaris Rust</string>
  <key>CFBundleIdentifier</key><string>app.polaris.rust</string>
  <key>CFBundleExecutable</key><string>polaris</string>
  <key>CFBundleIconFile</key><string>polaris</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>Polaris opens Terminal so you can sign in to an agent.</string>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

# Ad-hoc signature: Apple silicon refuses unsigned code. It is not notarized.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

ditto -c -k --keepParent "$app" "$dist/Polaris-macos-universal.zip"
mkdir "$work/dmg"
cp -R "$app" "$work/dmg/"
ln -s /Applications "$work/dmg/Applications"
# On build machines the first try can fail with "Resource busy".
for try in 1 2 3 4 5; do
  hdiutil create -volname "Polaris Rust" -srcfolder "$work/dmg" -fs HFS+ -ov -format UDZO "$dist/Polaris-macos-universal.dmg" && break
  [ "$try" = 5 ] && exit 1
  sleep 5
done
rm -rf "$work"
