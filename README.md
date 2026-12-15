<p align="center"><img src="guide/img/icon.png" width="140" alt="VideoPizza"></p>

# VideoPizza

**A free media server for live shows**, for Windows: a 3D stage, a beat-based timeline,
mapping onto LED screens and projectors, and outputs to displays and to the network over NDI.

![VideoPizza](guide/img/01-stage.jpg)

## What it does

- **3D stage**: LED screens, projection surfaces, projectors with their beams, and the audience.
  The screens already show the content you are programming.
- **Beat-based timeline** (BPM, bars, sections, cues) with layers, keyframes, several tracks at
  once, and section play/loop.
- **Layers**: video (including HAP and 4K, decoded on the graphics card), pictures, audio, colours,
  gradients, strobe, chevron, test patterns, noise, kaleidoscope, **live inputs** (capture cards,
  webcams) and **NDI inputs**.
- **Mapping**: virtual outputs made of regions, with keystone, warp and point correction; video
  spread across several screens.
- **Outputs**: full screen on the connected displays, and on the network as **NDI** sources.
- **Timecode** (MTC and LTC) and **MIDI control** with learn.
- **Show mode**: locks the computer to the show (no notifications, sleep or Alt+Tab).
- **Chat with Claude** and an **MCP** server (`videopizza-mcp.exe`): commands in plain words, from
  loading the videos in a folder to creating screens and outputs.

The full guide, with pictures, is in [`guide/VideoPizza Guide.pdf`](guide/VideoPizza%20Guide.pdf).

## Pictures

| | |
|---|---|
| ![Layer window](guide/img/02-editor.jpg) Every layer value in one window, with keyframes | ![Mapping](guide/img/11-mapping.jpg) Mapping: stage screens on the left, an output and its regions on the right |
| ![Warping](guide/img/12-deform.jpg) Keystone and warp on a region | ![Outputs](guide/img/13-outputs.jpg) Displays on the graphics card and NDI outputs |
| ![Tracks](guide/img/05-tracks.jpg) Several tracks playing together | ![Chat with Claude](guide/img/16-chat.jpg) Chat with Claude: commands in plain words |
| ![Screen properties](guide/img/06-objmenu.jpg) Right-click a screen for its properties | ![NDI input](guide/img/17-ndi.jpg) An NDI input layer receiving VideoPizza's own NDI output |

## Performance

Measured on 15 December 2026 with `tools/benchmark.ps1`. Each run plays 1 to 8 full-screen 4K
video layers together on a 3840×2160 LED screen of the 3D stage: 5 seconds of warm-up, then 10
seconds of measurement.

Computer: ASUS TUF Gaming F16 laptop, Intel Core i7-14650HX, NVIDIA GeForce RTX 5070 Laptop GPU,
16 GB RAM, 1920×1200 display at 165 Hz (so 165 fps is the ceiling).
Videos: H.264 3840×2160 at 60 fps; HAP 3840×2160 at 60, 30 and 29.97 fps.

| Video | Drawing on | Layers | Output fps | Video frames/s on the card | Decoded frames on time |
|---|---|---:|---:|---:|---:|
| H.264 4K | graphics card | 1 | 165 | 60 | 98 % |
| H.264 4K | graphics card | 2 | 165 | 120 | 97 % |
| H.264 4K | graphics card | 4 | 158 | 240 | 89 % |
| H.264 4K | graphics card | 8 | 130 | 50 | 0 % |
| HAP 4K | graphics card | 1 | 165 | 60 | 100 % |
| HAP 4K | graphics card | 2 | 165 | 90 | 100 % |
| HAP 4K | graphics card | 4 | 160 | 150 | 100 % |
| HAP 4K | graphics card | 8 | 159 | 300 | 100 % |
| H.264 4K | processor | 1 | 28 | – | 96 % |
| H.264 4K | processor | 2 | 21 | – | 93 % |
| H.264 4K | processor | 4 | 13 | – | 76 % |
| HAP 4K | processor | 1 | 26 | – | 100 % |
| HAP 4K | processor | 2 | 22 | – | 100 % |
| HAP 4K | processor | 4 | 14 | – | 100 % |

What it means:
- On the graphics card, **up to 4 H.264 4K60 videos** play together at full rate (240 video frames
  per second), decoded by the NVIDIA card. At 8 the video decoder can't keep up: the program still
  draws at 130 fps, but the videos stall.
- **HAP** goes straight to the graphics card: **8 HAP 4K videos** play together with every frame
  on time (300 video frames per second, the sum of the clips' rates) and the program at ~160 fps.
  HAP is the format to use for big shows.
- Drawing on the processor (only a fallback, for computers without OpenGL 3.3) manages one or two
  4K videos at 20–30 fps.

Run `tools/benchmark.ps1 -H264 <4K file.mp4> -HapFolder <folder of HAP .mov files>` to measure
your own computer; the results are written to `target/bench/results.md`.

## Download and use

The program needs no installation: just VideoPizza.exe, with `ffmpeg.exe` and `ffprobe.exe`
beside it to read video and audio (from [ffmpeg.org](https://ffmpeg.org/download.html), for
example the [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) builds).

The ready-to-use zip (program, FFmpeg, guide, example show and test media) is attached to every
[release](../../releases).

Optional:
- [NDI Tools](https://ndi.video/tools/) to send and receive video over the network;
- [Claude Code](https://claude.com/claude-code) for the Chat with Claude.

It needs 64-bit Windows 10 or 11 with a graphics card that supports OpenGL 3.3.

## Building

You need [Rust](https://rustup.rs) (stable), with the GNU (`x86_64-pc-windows-gnu`) or MSVC
toolchain:

```
cargo build --release
```

This makes `target/release/videopizza.exe` (the program) and `target/release/videopizza-mcp.exe`
(the MCP server). Put `ffmpeg.exe` and `ffprobe.exe` beside them.
The icon is built into the program with `windres` (GNU) or `rc` (MSVC); without them the program
still builds.

`dist/package.ps1` makes a folder ready to give away (program, FFmpeg, guide, example show,
test media) and its zip.

### How the code is organised

| File | What it holds |
|---|---|
| `src/app.rs` | main window, menus, program state |
| `src/model.rs`, `src/fields.rs` | shows, tracks, layers and their values |
| `src/timeline.rs`, `src/editors.rs` | timeline and layer windows |
| `src/gpu.rs`, `src/render.rs` | drawing on the graphics card (OpenGL) and on the processor |
| `src/view3d.rs`, `src/stage_menu.rs` | 3D stage and object properties |
| `src/outputs.rs`, `src/warp.rs`, `src/displays.rs` | mapping, warping, outputs on displays |
| `src/video.rs`, `src/hap.rs`, `src/media.rs`, `src/audio.rs` | reading video, HAP, pictures and audio |
| `src/live.rs`, `src/ndi.rs` | live inputs, NDI sending and receiving |
| `src/control.rs`, `src/midi.rs` | timecode and MIDI |
| `src/remote*.rs`, `src/bin/videopizza-mcp.rs`, `src/chat.rs` | control from Claude (MCP) and chat |

Tests use the `PALCO_*` switches and `--screenshot <file.png>` (see `guide/shots.ps1` and the
scripts in `tools/`).

Shows saved by older versions, whose layer and clip names were in Italian, still open the same.

## Automatic tests and releases

* `cargo test` runs the tests (model, timeline, warp, timecode, files for the chat, MCP protocol).
* The **Tests** workflow (`.github/workflows/tests.yml`) builds and tests the code on every push
  and every pull request.
* Pushing a tag such as `v0.2.0` (`git tag v0.2.0` then `git push origin v0.2.0`) makes the
  **Release** workflow build, test, create the GitHub release and attach the ready-to-use zip
  (`dist/release.ps1`: program, FFmpeg, guide, example show and test media). A tag with a dash,
  like `v0.1.0-beta`, becomes a pre-release. A release published by hand on GitHub gets the zip
  too. The same package can be tried locally with `tools/release_test.ps1`.

## Contributing

Reports and ideas are welcome in *Issues*; for changes, open a *Pull request*.
Write in English or Italian.

## Licence

VideoPizza is free software under the **GNU GPL v3 or later** (see [LICENSE](LICENSE)): you can
use, study, change and share it, and anyone who distributes changed versions must publish their
code under the same licence.

FFmpeg is a separate project with its own licence and is not included in this repository.
NDI® is a registered trademark of Vizrt NDI AB; VideoPizza uses the NDI runtime installed on the
computer and includes none of its files.
