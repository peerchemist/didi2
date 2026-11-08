# Didi2

A compact Rust / **Slint 1.18.1** directory music player inspired by the classic light [1by1 layout](https://mpesch3.de/1by1.html): transport toolbar, folder tree, file table, seek/volume bars, and a large now-playing display.

Didi2 explicitly selects Slint's **Winit backend and software renderer**. The earlier Slint implementation has been restored; FLTK is retained only in an archived comparison baseline. The measured memory targets remain unmet on the tested Mac; see the [historical toolkit comparison](docs/memory.md) and [memory research](docs/alternatives.md).

![Didi2 Slint interface](docs/screenshot.png)

## Build and run

Use current stable Rust and the platform's native build tools. macOS requires the Xcode Command Line Tools; Windows requires the Rust MSVC toolchain and Visual Studio C++ build tools.

Debian/Ubuntu build dependencies:

```sh
sudo apt install build-essential pkg-config libasound2-dev libfontconfig1-dev libx11-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
```

```sh
cargo run --release -- ~/Music
cargo run --release -- /path/to/track.flac
cargo run --release -- --no-session /path/to/Music
```

The package and executable are named `didi2`; the display name is **Didi2**. A file argument starts playback. Without an argument, the last playing folder/position is restored, falling back to the last browsed folder or system Music directory. Restored sessions wait for Play.

macOS has been built and run locally. Windows/Linux have a build/test CI matrix; those CI jobs and runtime tests have not been executed in this workspace. No installers or app bundles are provided.

## Audio stack

- **Rodio 0.23**: playback control, seeking, volume and mixing.
- **Symphonia 0.5.5**: streaming decoding of MP3, FLAC, Ogg/Vorbis, PCM WAV and AAC, including AAC in M4A/MP4.
- **CPAL 0.18.2**: OS audio output; CoreAudio on the tested Mac.

Files are decoded on demand; entire tracks are not loaded into memory. Device initialization happens only on first playback. The audio engine is unchanged from both historical toolkit baselines. GStreamer is not used.

## Controls and behavior

- Enter an absolute path, relative path or `~/Music` in the address field and press Enter.
- Click a folder to browse; click its chevron to expand/collapse. Drag the divider to resize the folder pane.
- Double-click a file or select it and press Enter to play.
- Space: play/pause. Esc: stop. Up/down: select. Left/right: seek five seconds. Alt+Up: parent folder. F5: refresh. Text fields retain editing keys.
- Click/drag seek and volume controls. Hover toolbar buttons for hints; `?` opens the shortcut guide.
- Click a column heading to sort, again to reverse. Filenames use natural numeric ordering. Modified dates are UTC.
- The right-hand text field filters filenames. Starting a track captures the visible list as its queue; later browsing, filtering or sorting does not alter that queue.
- Shuffle visits each queued file once. Repeat loops the queue. Previous restarts the current track after three seconds, otherwise selects the preceding queued track.
- The sun icon toggles light/dark appearance.

Slint list views provide the folder/file interface. Directory scans and audio control run on background threads; results/snapshots use bounded channels. There is no whole-library database, artwork scan or background metadata indexing.

Configuration is stored under the platform configuration directory at `didi2/session.json` on normal close. `--no-session` disables reads and writes. Hidden folders and directory symlinks are omitted from the tree; explicit paths can still open them. Titles come from filenames, and duration is read for the playing track only.

Still outside this implementation: saved playlists/M3U, global media keys/MPRIS, gapless playback/crossfades, equalizers, cover art/tags, file management and a native folder chooser. Track transitions occur on the control tick and are not gapless.

## Source layout

| File | Responsibility |
| --- | --- |
| `ui/app.slint` | Classic player interface, icons, light/dark palette and shortcuts |
| `build.rs` | Compile the Slint interface |
| `src/main.rs` | Controller, filtering, captured queue, events and session coordination |
| `src/library.rs` | Background filesystem browsing and lazy tree expansion |
| `src/audio.rs` | Streaming audio engine |
| `src/settings.rs` | JSON session persistence |
| `examples/memory_floor.rs` | Blank Slint window using the same software renderer |
| `examples/audio_only.rs` | Production audio worker without UI initialization |
| `examples/process_floor.rs` | Minimal Rust/std process without UI or audio |
| `scripts/measure_memory.py` | Per-process RSS / Windows working-set budget check |
| `docs/*-baseline-source.tar.gz` | Archived sources and lockfiles for historical comparisons |

The design study used the public [1by1 screenshots/features](https://mpesch3.de/1by1.html) and the [previous GTK didi source](https://codeberg.org/alchemydoo/didi).

## Validation and measurement

```sh
cargo fmt --all --check
cargo test --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked --bin didi2 --examples
```

Tests cover filesystem scanning, natural sorting, WAV decoding/seeking, queue boundaries, repeat, shuffle termination, filtering/navigation during playback, stale end events, stop state and playback errors. Slint controller tests use its testing backend and need no display or audio device.

Capture the running window as a PPM image:

```sh
target/release/didi2 /path/to/track.wav --no-session --snapshot /tmp/didi2.ppm --quit-after 4
```

Measure the active release using a chosen RSS budget in decimal MB:

```sh
python3 scripts/measure_memory.py /path/to/Music --limit-mb 50
python3 scripts/measure_memory.py /path/to/track.flac --limit-mb 50
```

The script exits 1 if the sampled peak reaches the budget. Results include shared resident pages. Short runs do not guarantee all codecs, directories, window sizes or platforms satisfy a memory bound.

Rebuild both archived toolkit baselines independently (Python 3.12+; the FLTK build also requires CMake and its native build dependencies):

```sh
python3 scripts/prepare_slint_baseline.py
python3 scripts/prepare_fltk_baseline.py
python3 scripts/compare_toolkits.py --repeats 3 --seconds 8
```

These archives preserve the original `didi` package name and the code used for historical measurements. The comparison alternates toolkit order and checks that the audio implementation is identical. It does not benchmark the renamed active application.

Isolate audio independently from windowing, using an audio file longer than the measurement interval:

```sh
cargo build --release --locked --examples
python3 scripts/compare_audio.py /path/to/track.wav --repeats 3 --seconds 8
```
