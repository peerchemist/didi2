# Didi2

A compact directory music player written in Rust and Slint, inspired by the classic [1by1 interface](https://mpesch3.de/1by1.html).

Didi2 uses Slint's software renderer. Audio playback uses Rodio, Symphonia and CPAL, with streaming support for MP3, FLAC, Ogg/Vorbis, WAV and AAC/M4A.

## Run

Use current stable Rust and your platform's native build tools. On macOS, install the Xcode Command Line Tools. On Windows, use the Rust MSVC toolchain and Visual Studio C++ build tools.

Debian/Ubuntu dependencies:

```sh
sudo apt install build-essential pkg-config libasound2-dev libfontconfig1-dev libx11-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
```

```sh
cargo run --release -- ~/Music
cargo run --release -- /path/to/track.flac
```

Opening a file starts playback. Without a path, Didi2 restores the last session. Settings are stored under the platform configuration directory at `didi2/session.json`; `--no-session` disables session persistence.

## Controls

Browse folders on the left and double-click a track to play it. Use the toolbar for transport, shuffle, repeat and theme controls. The address field opens a folder; the filter field searches filenames. Click column headings to sort.

Space toggles playback, Esc stops, Enter plays the selection, left/right seeks, Alt+Up opens the parent folder, and F5 refreshes. The `?` button opens the shortcut guide.
