VIDEOPIZZA - video control for live shows
=========================================

STARTING
  Double-click  VideoPizza.exe
  It opens with an example show. From File you can open, save
  (.videopizza files) or create a new show.

WHAT YOU NEED (OPTIONAL)
  - Video files (MP4, MOV, AVI, MKV...): need ffmpeg.exe and ffprobe.exe beside
    VideoPizza.exe, or FFmpeg installed on the computer:
      winget install Gyan.FFmpeg
  - NDI output and input: need "NDI Tools" or "NDI Runtime" (from the NDI website).
  - Without these two, everything else works (PNG/JPG pictures, generated
    content, 3D stage, timeline, mapping, outputs on displays).

MAIN CONTROLS
  Stage / Feed           top centre: 3D stage, or mapping and outputs
  Right-click            on a screen or projector on the Stage: its properties
                         on empty Stage: settings
  Space                  play / stop
  Click a layer          opens its window
  Right-click the ruler  new sections and notes
  Track list             several tracks at once (play, pause, stop, jump)
  F1                     all the shortcuts

CONTROL FROM CLAUDE (MCP)
  videopizza-mcp.exe lets Claude read and control an open VideoPizza
  (play, position, tracks, layers, screens, outputs, screenshots).
  Claude Code:    claude mcp add videopizza "<this folder>\videopizza-mcp.exe"
  Claude Desktop: Help > Control from Claude (MCP) shows the line to copy.
  It only works on this computer. In Show mode MCP can only read.

FOLDERS
  VideoPizza.exe         the program
  videopizza-mcp.exe     the link for Claude (MCP)
  Source code\           the complete source code in Rust (eframe/egui)

REBUILDING FROM SOURCE (only if needed)
  1. Install Rust (rustup.rs) with the "stable-x86_64-pc-windows-gnu" toolchain
     and MinGW-w64 (winget install BrechtSanders.WinLibs.POSIX.UCRT).
  2. In the "Source code" folder run:   cargo build --release
  3. The program is in  target\release\videopizza.exe
