# Didi2

Didi2 is a Rust and Slint rewrite of Didi, a music player for local directories written in Python with GTK4. Its compact layout is inspired by the classic [1by1 interface](https://mpesch3.de/1by1.html).

Didi2 is built for listeners with extensive, well-organized music collections. Browse your collection by folder and play tracks exclusively from your local filesystem.

One design goal is to use less than **35 MB of RAM** during playback. Didi2 uses Slint's software renderer. Audio playback uses Rodio, Symphonia and CPAL and supports MP3, FLAC, Ogg/Vorbis, WAV and AAC/M4A.

Didi2 is mostly vibe coded with AI coding assistants.

![Didi2 in dark mode playing a FLAC track, with the folder tree on the left and the album's tracks on the right](screenshots/image.png)

## Run

Use current stable Rust and your platform's native build tools. On macOS, install the Xcode Command Line Tools. On Windows, use the Rust MSVC toolchain and Visual Studio C++ build tools.

Debian/Ubuntu build dependencies (native Wayland):

```sh
sudo apt install build-essential pkg-config libdbus-1-dev libasound2-dev libfontconfig1-dev libxkbcommon-dev libwayland-dev
```

```sh
cargo run --release -- ~/Music
cargo run --release -- /path/to/track.flac
```

Opening a file starts playback. Without a path, Didi2 restores the last session. Settings, including the last window size, are stored under the platform configuration directory at `didi2/session.json`; `--no-session` disables session persistence.

## Build and install on Linux

Run the per-user installer:

```sh
./scripts/linux.sh install
```

This runs `cargo build -r --locked`, installs the stripped release binary to `~/.bin/didi2`, and adds a desktop launcher and scalable app icon under `~/.local/share`. No root access is needed. Set `BIN_DIR` or `XDG_DATA_HOME` to override those locations.

Use `./scripts/linux.sh build` to build without installing, or `./scripts/linux.sh uninstall` to remove the installed binary, launcher and icon.

## Build and install on macOS

With Rust and the Xcode Command Line Tools installed, run:

```sh
./scripts/macos.sh install
open /Applications/Didi2.app
```

This builds an optimized release for your Mac, bundles the executable and [original Didi icon](https://codeberg.org/alchemydoo/didi/src/branch/master/didi.svg), ad-hoc signs the app, and replaces the existing app in `/Applications`. Quit Didi2 before reinstalling and use an account that can write to `/Applications`. To install elsewhere, use e.g. `INSTALL_DIR=~/Applications ./scripts/macos.sh install`.

Use `./scripts/macos.sh build` to create only `dist/Didi2.app`, or `./scripts/macos.sh dmg` to create a DMG with the app and an Applications shortcut. Add `--universal` to either command to build for both Intel and Apple Silicon; otherwise only your Rust toolchain's native architecture is built. GitHub Actions uses the same script for its universal DMG. Local builds require no Apple developer account or notarization credentials.

## Controls

Browse folders on the left and double-click a track to play it. Use the toolbar for transport, shuffle, repeat and theme controls. The address field opens a folder; the filter field searches filenames. Click column headings to sort.

Space toggles playback, Esc stops, Enter plays the selection, left/right seeks, Alt+Up opens the parent folder, and Ctrl+R re-reads the current folder from disk. The current folder is also re-read automatically when its files change on disk. The **About** button opens the app version and shortcut guide; close it with Escape, the Close button, or a click outside the dialog.

## Playlists

The virtual **Playlists** folder stays at the top of the folder tree. Select a playlist to browse and play its files using the same list and controls as a directory. Playlist order is preserved unless you sort a column; shuffle returns to that order when switched off.

Right-click a track to add it to an existing or new playlist. In a playlist, right-click a track and choose **Remove from playlist** to remove it. Playlist edits save immediately.

Right-click a playlist name in the sidebar to **Rename** or **Delete** it. Confirming deletion removes its playlist file.

Playlists are JSON files in `didi2/playlists/`, beside `session.json` in the platform configuration directory. You can also create or edit them directly, then press Ctrl+R to refresh.

```json
{
  "name": "Favourites",
  "files": [
    "/absolute/path/to/first.flac",
    "/absolute/path/to/second.mp3"
  ]
}
```

Each file entry must be an absolute path on the current machine. Missing files remain visible as **Missing**. An empty `files` list is valid. Playlist filenames come from their initial names, with numeric suffixes for collisions. Playlists store the name and file list. Playlist views omit modification times.

## System media controls

Media controls are enabled by default on Linux and macOS. Play, pause, next and previous use the same playback queue as the toolbar.

On Linux, Didi2 exposes MPRIS2 on your desktop session bus as `org.mpris.MediaPlayer2.didi2.instance<PID>`. GNOME/KDE media controls can discover it. For custom keyboard shortcuts, install `playerctl` and bind these commands in your desktop or window manager:

```sh
playerctl --player=didi2 play-pause
playerctl --player=didi2 next
playerctl --player=didi2 previous
playerctl --player=didi2 stop
```

Separate `play` and `pause` commands are also supported, along with position seeking, volume and filename-based track metadata:

```sh
playerctl --player=didi2 position 5+
playerctl --player=didi2 volume 0.5
playerctl --player=didi2 metadata
```

On macOS, Didi2 registers native Now Playing metadata and Play/Pause, Next and Previous commands for system media controls and media keys. macOS decides which active player receives the keys.

If the desktop media service is unavailable, local playback continues. To build without system media integration:

```sh
cargo run --release --no-default-features -- ~/Music
```

## Desktop appearance

Didi2 selects a compact macOS appearance on macOS, an Adwaita-inspired appearance in GNOME, and a Breeze-inspired appearance in KDE Plasma. Linux detection uses `XDG_CURRENT_DESKTOP`, falling back to session variables. Other desktops use the classic layout. The Linux styles are drawn by Slint and do not require GTK or Qt.

New configurations follow the system light/dark preference. The sun button selects and saves a manual light/dark preference; existing saved preferences are preserved. Use `--color-scheme=system` to return to following the system.

You can preview or override the desktop style on any platform:

```sh
cargo run --release -- --style=macos ~/Music
cargo run --release -- --style=adwaita --color-scheme=dark ~/Music
cargo run --release -- --style=breeze --color-scheme=light ~/Music
cargo run --release -- --style=classic ~/Music
```

Styles adapt the palette, sidebar, row spacing, selection shapes, toolbar buttons, sliders and now-playing panel. They retain the compact directory-player layout and software renderer. Adwaita/Breeze appearances use their standard palettes; custom GTK or Plasma theme files are not imported.

## License

Didi2 is available under the [MIT License](LICENSE).

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev/)
