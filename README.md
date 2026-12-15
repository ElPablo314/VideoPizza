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
