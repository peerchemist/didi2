#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "Usage: $0 [build|dmg|install] [--universal]"
    echo "Build Didi2.app, create a DMG, or install into ~/Applications (override with INSTALL_DIR)."
}
action=${1:-build}
if [[ $# -gt 0 ]]; then shift; fi
case "$action" in
    -h|--help) usage; exit 0 ;;
    build|dmg|install) ;;
    *) usage >&2; exit 2 ;;
esac
if [[ $(uname -s) != Darwin ]]; then
    echo "This script requires macOS and the Xcode Command Line Tools." >&2
    exit 1
fi
cd "$(dirname "$0")/.."
root=$PWD
host=$(rustc -vV | sed -n 's/^host: //p')
case "${1:-}" in
    '') targets=("$host"); suffix=${host%%-*} ;;
    --universal) targets=(aarch64-apple-darwin x86_64-apple-darwin); suffix=universal ;;
    *) usage >&2; exit 2 ;;
esac
if [[ $# -gt 1 ]]; then usage >&2; exit 2; fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-11.0}
if [[ $suffix == universal ]]; then rustup target add "${targets[@]}"; fi
binaries=()
for target in "${targets[@]}"; do
    cargo build --release --locked --target "$target" --target-dir "$root/target"
    binaries+=("$root/target/$target/release/didi2")
done

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
app="$staging/Didi2.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$root/dist"
if [[ ${#binaries[@]} == 1 ]]; then
    cp "${binaries[0]}" "$app/Contents/MacOS/didi2"
else
    lipo -create "${binaries[@]}" -output "$app/Contents/MacOS/didi2"
    lipo "$app/Contents/MacOS/didi2" -verify_arch arm64
    lipo "$app/Contents/MacOS/didi2" -verify_arch x86_64
fi
chmod 755 "$app/Contents/MacOS/didi2"
cp assets/didi2.icns "$app/Contents/Resources/Didi2.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>didi2</string>
  <key>CFBundleIdentifier</key><string>org.alchemydoo.didi2</string>
  <key>CFBundleName</key><string>Didi2</string>
  <key>CFBundleDisplayName</key><string>Didi2</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleIconFile</key><string>Didi2.icns</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>${version%%[-+]*}</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --all-architectures --strict "$app"
rm -rf "$root/dist/Didi2.app"
ditto "$app" "$root/dist/Didi2.app"
echo "Built: $root/dist/Didi2.app"

case "$action" in
    dmg)
        ln -s /Applications "$staging/Applications"
        hdiutil create -volname Didi2 -srcfolder "$staging" -ov -format UDZO \
            "$root/dist/didi2-$version-macos-$suffix.dmg"
        ;;
    install)
        install_dir=${INSTALL_DIR:-"$HOME/Applications"}
        mkdir -p "$install_dir"
        # Stage and verify before replacing an installed copy.
        installation=$(mktemp -d "$install_dir/.didi2.XXXXXX")
        trap 'rm -rf "$staging" "$installation"' EXIT
        ditto "$app" "$installation/Didi2.app"
        codesign --verify --all-architectures --strict "$installation/Didi2.app"
        if [[ -e "$install_dir/Didi2.app" ]]; then
            mv "$install_dir/Didi2.app" "$installation/previous.app"
        fi
        if ! mv "$installation/Didi2.app" "$install_dir/Didi2.app"; then
            # Preserve the backup if restoring it also fails.
            trap 'rm -rf "$staging"' EXIT
            if [[ -e "$installation/previous.app" ]]; then
                mv "$installation/previous.app" "$install_dir/Didi2.app"
            fi
            rm -rf "$installation"
            exit 1
        fi
        /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister \
            -f "$install_dir/Didi2.app"
        echo "Installed: $install_dir/Didi2.app"
        ;;
esac
