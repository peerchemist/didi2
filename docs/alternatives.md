Historical research: this report predates the decision to restore Slint and rename the active application Didi2. Its FLTK references describe the implementation measured at that time.

Memory alternatives researched on 2026-11-08. Target: towards **50 decimal MB of process RSS**, retaining the classic 1by1 interface and desktop portability.

The most promising UI experiment is a small custom renderer, optionally using Nuklear for widget state, over minimal platform window backends. Keep the existing Rust/audio core while measuring that experiment. This offers control over allocations and drawing, but **no researched alternative has demonstrated a complete player below 50 MB RSS on this Mac**. A full rewrite is premature until a representative window with text and a scrolling list passes a memory gate.

Local evidence:

| Program / configuration | Sampled peak RSS, decimal MB | Evidence |
| --- | ---: | --- |
| Pure Rust sleeping process | 1.84 | Median of three runs |
| Existing audio-only WAV playback | 17.74 | Median of three runs |
| Slint player, WAV playback | 127.21 | Median of three runs |
| FLTK player, WAV playback | 131.42 | Median of three runs; one run reached 165.87 |
| Native AppKit, normal titled blank window | 84.72 / 84.80 | Two exploratory runs |
| Native AppKit, titled, no Dock presence | 77.12 | One exploratory run |
| Native AppKit, borderless, no Dock presence | 67.17 | One exploratory run; changes desktop behavior |

All probes ran sequentially on macOS 27.2 arm64, for eight seconds with three seconds of warmup. Normal windows are 900×500 logical pixels on the Retina display. The native probe is Objective-C and contains neither Rust nor an audio library. These are short experiments on one OS, not universal minimums or full-player forecasts. Audio-only and GUI measurements cannot simply be added because they can share framework costs. No Windows/Linux runtime measurements were made.

Reducing the native window to 450×250 gave 84.92 MB; enabling a layer-backed content view also gave 84.92 MB. Neither solved the baseline overhead. See [native results](research/native-window.json), [additional variants](research/native-window-extra.json), and [earlier repeated comparisons](memory.md).

| Alternative | Why consider it | Decision / limitation |
| --- | --- | --- |
| Keep FLTK and profile its macOS backend | Lowest migration cost; existing UI works | Investigate backing surfaces and redraw allocations first. Does not yet meet the target. |
| Nuklear with custom CPU drawing and small native window adapters | Explicit memory control, skinnable widgets, no mandatory renderer | Best candidate for a bounded UI experiment. Requires window/input/font integration and accessibility work; AppKit baseline remains. |
| Direct native controls through Rust bindings | Removes the general-purpose toolkit layer | Native blank window already costs about 85 MB here. Separate Windows/macOS/Linux frontends add substantial maintenance. |
| SDL3 software surface + Nuklear | Attractive portable presentation layer in principle | The explicitly non-accelerated surface path failed on macOS in the tested SDL 3.4.20 build. Do not recommend this as a verified cross-platform CPU-only solution. |
| miniaudio replacing Rodio/CPAL | Small C API with explicit device/buffer configuration | Best audio alternative to benchmark separately; no measured saving yet. The existing audio-only process is already 17.74 MB. |
| BASS | Streaming API across Windows/macOS/Linux and codec add-ons | Another audio candidate, with proprietary licensing terms; no RSS comparison performed. |

[Nuklear](https://github.com/Immediate-Mode-UI/Nuklear) provides UI state and drawing commands, not OS windows or rendering. Its allocation controls therefore cannot cap AppKit, font, compositor, or driver allocations. For this player, use one bounded command buffer, bounded font caching, visible-row drawing and event-driven repainting. Avoid a continuous 60 Hz loop. Existing lazy directory loading and streamed audio should remain.

For an audio experiment, use miniaudio's low-level device API with a decoder worker and a bounded PCM queue, or its explicit streaming mode. Its high-level default can load an entire file; `MA_SOUND_FLAG_STREAM` requests streaming. WAV/MP3/FLAC are built in; matching current additional formats requires decoder integrations. See the [manual](https://miniaud.io/docs/manual/index.html). This is a candidate, not evidence that C uses less memory than Rust. [BASS](https://www.un4seen.com/bass.html) supports file streams and adjustable buffers; its non-commercial/commercial licensing distinction needs to fit the intended distribution.

I would not prioritize another port to default egui/eframe, a webview, or libui-ng for this particular target. Egui's standard integration uses GPU rendering; that provides no demonstrated saving here ([egui](https://github.com/emilk/egui)). [minifb explicitly always uses the GPU on macOS](https://docs.rs/minifb/latest/minifb/struct.WindowOptions.html). [libui-ng](https://github.com/libui-ng/libui-ng) is mid-alpha and uses GTK on Unix. These are architectural reasons to deprioritize them, not matched memory benchmarks.

SDL probe details: SDL 3.4.20 was built static/MinSizeRel with audio, joystick, haptic, sensor, camera, GPU, renderer, OpenGL, OpenGLES, Metal and Vulkan disabled. Before requesting a window surface, the probe sets `SDL_HINT_FRAMEBUFFER_ACCELERATION` to `0`, as documented by [SDL](https://wiki.libsdl.org/SDL3/SDL_HINT_FRAMEBUFFER_ACCELERATION). `SDL_GetWindowSurface` then fails with `Window framebuffer support not available`. Inspection of the downloaded release's `src/video/cocoa/SDL_cocoavideo.m` shows no native framebuffer callbacks; `src/video/SDL_video.c` requires those when the texture path is disabled. This does not rule out SDL with accelerated presentation or a custom backend. The failed probe has no valid RSS result.

A diagnostic [FLTK memory map](research/fltk-vmmap.txt) showed about 13.3 MiB resident in malloc zones and 13.9 MiB resident IOSurfaces, alongside framework mappings and graphics allocations. This is a different run from the repeated comparison. Its reported physical footprint was 40.4 MiB at capture, with a 101.1 MiB peak. Neither that footprint nor the sum of vmmap's shared mappings replaces the agreed process-RSS metric. Changing Rust allocators is unlikely to eliminate an approximately 80 MB gap when the measured resident heap is much smaller.

Recommended sequence: first profile/reduce the existing FLTK backing surfaces and test a minimal custom window with text and scrolling on each desktop OS. Require roughly 30–35 MB RSS from the UI experiment to leave headroom under a 50 MB full-player budget; this is an engineering gate, not an additive memory prediction. If it fails on macOS, do not undertake the full port on the assumption that it will hit 50 MB. Separately benchmark miniaudio against the existing audio probe with identical WAV, MP3 and FLAC inputs. Integrate a replacement only after it produces a useful measured saving while retaining seek, device handling and format coverage.

Probe reproduction (from repository root; native probe requires macOS):

```sh
clang -Os -fobjc-arc -framework Cocoa docs/research/native_window.m -o target/research/native_window
DIDI_PROBE_MODE=regular python3 scripts/measure_memory.py /tmp --binary target/research/native_window --seconds 8 --limit-mb 50
DIDI_PROBE_MODE=borderless-accessory python3 scripts/measure_memory.py /tmp --binary target/research/native_window --seconds 8 --limit-mb 50
```

The SDL probe source and CMake project are in `docs/research/sdl-probe`. Configure SDL with the settings above, then configure this project with `-DSDL3_DIR=/absolute/path/to/SDL-build`. The native results' executable hashes differ between batches because the second build added the borderless modes; the regular-window implementation is unchanged. Production player code was not changed during this research.
