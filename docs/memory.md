# FLTK versus Slint: measured results

This historical report compares **FLTK 1.4.5 / fltk-rs 1.5.23** with Slint 1.18.1. The active project is now **Didi2**, restored to Slint with software rendering; both measured source baselines remain archived. The audio code remains byte-for-byte identical: Rodio 0.23, Symphonia 0.5.5, CPAL 0.18.2, with CoreAudio output on this Mac.

**FLTK reduced executable size and playback CPU use in this test, but did not reduce resident memory. Neither GUI implementation meets the hard 30 MB total RSS requirement on this machine.** Audio-only playback measured below 18 MB, so the audio engine is not the primary source of the 120+ MB GUI process footprint.

## Matched toolkit comparison

Measured 2026-11-08 on macOS 27.2 / Apple Silicon, Rust 1.99.1, release builds, 900 × 500 logical-pixel windows on the same 2× display. Slint explicitly selected Winit/software. FLTK used native Cocoa/CoreGraphics drawing with OpenGL disabled. Both were built with the same release optimization/LTO settings.

Each cell below summarizes **three separate runs**. Runs lasted eight seconds with a three-second warmup and roughly 200 ms RSS samples. The two toolkits ran sequentially, alternating order between repetitions; no compilation or screenshot capture occurred during measurement.

| Scenario | Slint median peak RSS (MB) | FLTK median peak RSS (MB) | Slint median steady RSS (MB) | FLTK median steady RSS (MB) |
| --- | ---: | ---: | ---: | ---: |
| Blank window, no audio code used | 117.95 | 130.94 | 117.84 | 130.89 |
| Player browsing four files | 123.70 | 126.86 | 123.58 | 126.79 |
| Player streaming WAV | 127.21 | 131.42 | 127.13 | 131.28 |

Memory units are **decimal MB (1,000,000 bytes)**, including shared resident pages. These are sampled peaks, not OS-recorded lifetime peaks. Median steady RSS is the median of each run's mean after warmup.

One FLTK playback run reached **165.87 MB**, with a steady mean of 145.82 MB; another settled at 116.64 MB. This variation is retained in the report, not discarded. Slint playback peaks ranged from 126.63 to 127.34 MB. The median table should not be mistaken for a maximum-memory guarantee or a tightly controlled laboratory comparison. Independently launched processes have different mapped pages and allocator state, so subtracting the blank-window figure from the full player is not a reliable component accounting method.

| Other measurement | Slint | FLTK |
| --- | ---: | ---: |
| Player executable | 11,000,544 bytes (10.49 MiB) | 2,780,944 bytes (2.65 MiB) |
| Blank-window executable | 7,681,472 bytes | 796,768 bytes |
| Median steady playback CPU, one core = 100% | 17.86% | 5.55% |

The FLTK player executable is **74.7% smaller**. The CPU figures are coarse measurements from process CPU-time deltas over approximately five steady-state seconds, not a codec benchmark. Playback CPU ranges were 17.07–18.38% for Slint and 4.55–6.92% for FLTK. They include drawing, event handling, and identical audio processing; they suggest lower rendering/control overhead here, without establishing an all-platform performance result.

Raw per-run measurements, binary hashes, source hash, CPU samples, and summaries: [toolkit-comparison.json](toolkit-comparison.json).

## Isolating Rust and the audio stack

The same WAV was tested in a separate executable that imports the production `src/audio.rs` directly and never uses or initializes FLTK or Slint. A folder argument measures the executable before creating the audio worker/device; a file argument starts streaming playback. A third executable references only Rust's standard library and sleeps.

Again, three runs per case, eight seconds each, with a three-second warmup:

| Isolated process | Median peak RSS (MB) | Highest sampled RSS (MB) |
| --- | ---: | ---: |
| Rust/std process, no audio or GUI references | 1.84 | 1.84 |
| Audio executable, device/worker unopened | 5.83 | 5.83 |
| Same audio executable streaming WAV | 17.74 | 17.78 |

Raw results: [audio-comparison.json](audio-comparison.json).

`otool -L` confirmed that the audio-only executable links AudioToolbox, CoreAudio, Foundation, and CoreFoundation, but neither Cocoa/AppKit nor FLTK. The pure Rust process links only libSystem. The blank FLTK window links native UI frameworks but does not link AudioToolbox/CoreAudio or reference Rodio/CPAL. Thus the blank-window budget failure does not require Rust audio playback code, and the tested audio-only workload stays below 30 MB.

This does not prove that every codec/output-device combination stays below 30 MB, nor compare Rodio with GStreamer. The fixture is uncompressed PCM WAV; other codecs need their own measurements. RSS includes native frameworks and shared pages and is not Rust heap usage.

## Workload and reproduction

The fixture contains four generated silent, 30-second, 44.1 kHz stereo 16-bit PCM WAV files and four empty subdirectories. Playback opens the first WAV. The player uses the same queue logic, audio code, session-disabled mode, decoder features, and volume in both toolkits. The scripts verify the audio source hash against the archived Slint source.

```sh
# Rebuild the archived FLTK baseline in an isolated target directory
python3 scripts/prepare_fltk_baseline.py

# Rebuild the archived Slint baseline in an isolated target directory (Python 3.12+)
python3 scripts/prepare_slint_baseline.py

# Generate fixtures and run matched comparisons
python3 scripts/compare_toolkits.py --repeats 3 --seconds 8

# Isolate audio from all GUI code
python3 scripts/compare_audio.py "target/comparison/fixture/Music/01 - Opening.wav" --repeats 3 --seconds 8
```

The original measured Slint executables are preserved locally under `target/comparison/slint/`. Their complete source and lockfile are archived at [slint-baseline-source.tar.gz](slint-baseline-source.tar.gz); they are not active application dependencies. Rebuilding that baseline on another machine may change binary hashes and measurements.

For a single budget check:

```sh
python3 scripts/measure_memory.py /path/to/Music
python3 scripts/measure_memory.py /path/to/track.flac
```

`measure_memory.py` exits **1** if sampled peak RSS is at least 30 MB. It uses `/proc` RSS on Linux, `ps` RSS on macOS, and working set (including shared resident pages) on Windows. CPU sampling is available on macOS/Linux. `compare_toolkits.py` and `compare_audio.py` record both passes and failures without stopping on an expected budget failure.

Windows and Linux runtime/memory measurements remain outstanding. Passing either platform would not satisfy the all-platform target while macOS fails. Larger folders, different codecs, repeated navigation, resizing, display scale, and longer sessions also require coverage before claiming a hard memory bound.

The earlier one-run Slint measurements remain available as historical data: [idle](software-idle.json), [playback](software-playback.json), [blank window](software-blank-window.json). Their slightly different numbers should not replace the matched repeated comparison above.
