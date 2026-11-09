#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "Usage: $0 [build|install|uninstall]"
    echo "Build Didi2 or install it for the current Linux user."
}

action=${1:-install}
case "$action" in
    -h|--help) usage; exit 0 ;;
    build|install|uninstall) ;;
    *) usage >&2; exit 2 ;;
esac
if [[ $# -gt 1 ]]; then
    usage >&2
    exit 2
fi
if [[ $(uname -s) != Linux ]]; then
    echo "This script is for Linux." >&2
    exit 1
fi

cd "$(dirname "$0")/.."
root=$PWD
bin_dir=${BIN_DIR:-"$HOME/.bin"}
data_home=${XDG_DATA_HOME:-"$HOME/.local/share"}
application_dir="$data_home/applications"
icon_theme_dir="$data_home/icons/hicolor"
icon_dir="$icon_theme_dir/scalable/apps"
binary="$bin_dir/didi2"
desktop_file="$application_dir/didi2.desktop"
icon="$icon_dir/didi2.svg"

refresh_desktop() {
    if [[ -d $application_dir ]] && command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$application_dir"
    fi
}

refresh_icons() {
    if [[ -d $icon_theme_dir ]] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache --force --ignore-theme-index --quiet "$icon_theme_dir"
    fi
}

if [[ $action == uninstall ]]; then
    rm -f "$binary" "$desktop_file" "$icon"
    refresh_desktop
    refresh_icons
    echo "Removed: $binary"
    echo "Removed: $desktop_file"
    echo "Removed: $icon"
    exit 0
fi

cargo build -r --locked
release_binary="$root/target/release/didi2"
if [[ ! -x $release_binary ]]; then
    echo "Cargo did not produce $release_binary" >&2
    exit 1
fi

if [[ $action == build ]]; then
    echo "Built: $release_binary"
    exit 0
fi

mkdir -p "$bin_dir" "$application_dir" "$icon_dir"

# Replace the executable atomically so reinstalling is safe while Didi2 is open.
binary_stage=$(mktemp "$bin_dir/.didi2.XXXXXX")
desktop_stage=$(mktemp "$application_dir/.didi2.XXXXXX.desktop")
trap 'rm -f "$binary_stage" "$desktop_stage"' EXIT
install -m 755 "$release_binary" "$binary_stage"
mv -f "$binary_stage" "$binary"
install -m 644 "$root/assets/didi2.svg" "$icon"

# Desktop Exec values do not expand ~ or environment variables. Quote the
# absolute path and escape the characters reserved by the desktop-entry spec.
desktop_exec=${binary//\\/\\\\}
desktop_exec=${desktop_exec//\$/\\\$}
desktop_exec=${desktop_exec//\`/\\\`}
desktop_exec=${desktop_exec//\"/\\\"}
desktop_exec=${desktop_exec//%/%%}
if [[ $desktop_exec == *$'\n'* || $desktop_exec == *$'\r'* ]]; then
    echo "The installation path cannot contain a newline." >&2
    exit 1
fi

printf '%s\n' \
    '[Desktop Entry]' \
    'Type=Application' \
    'Version=1.0' \
    'Name=Didi2' \
    'GenericName=Music Player' \
    'Comment=Compact directory music player' \
    "Exec=\"$desktop_exec\" %f" \
    'Icon=didi2' \
    'Terminal=false' \
    'StartupNotify=true' \
    'StartupWMClass=didi2' \
    'Categories=AudioVideo;Audio;Player;' \
    'Keywords=music;audio;player;directory;' \
    'MimeType=audio/aac;audio/flac;audio/mp4;audio/mpeg;audio/ogg;audio/vnd.wave;audio/x-m4a;audio/x-wav;' \
    > "$desktop_stage"

if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "$desktop_stage"
fi
chmod 644 "$desktop_stage"
mv -f "$desktop_stage" "$desktop_file"
refresh_desktop
refresh_icons

echo "Installed: $binary"
echo "Launcher:  $desktop_file"
echo "Icon:      $icon"
