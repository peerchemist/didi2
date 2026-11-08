#!/usr/bin/env bash
set -euo pipefail

version=${1:?version required}
arm_binary=${2:?Apple Silicon binary required}
intel_binary=${3:?Intel binary required}
output=${4:?DMG path required}
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
app="$staging/Didi2.app"
mkdir -p "$app/Contents/MacOS" "$(dirname "$output")"
lipo -create "$arm_binary" "$intel_binary" -output "$app/Contents/MacOS/didi2"
lipo "$app/Contents/MacOS/didi2" -verify_arch arm64
lipo "$app/Contents/MacOS/didi2" -verify_arch x86_64
chmod 755 "$app/Contents/MacOS/didi2"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>didi2</string>
  <key>CFBundleIdentifier</key><string>org.alchemydoo.didi2</string>
  <key>CFBundleName</key><string>Didi2</string>
  <key>CFBundleDisplayName</key><string>Didi2</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>${version%%[-+]*}</string>
  <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET:-11.0}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ln -s /Applications "$staging/Applications"
hdiutil create -volname Didi2 -srcfolder "$staging" -ov -format UDZO "$output"
