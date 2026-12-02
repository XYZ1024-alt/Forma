<div align="center">
  <img src="assets/forma.png" width="96" height="96" alt="Forma logo" />
  <h1>Forma</h1>
  <p>
    <strong>A lightweight, single-binary system-tray media converter and quick video editor for Windows</strong><br />
    Built with Rust, GPUI, and a statically linked FFmpeg 7.1 LTS C17 media engine — zero installer, zero external dependencies.
  </p>

  <p>
    <a href="https://github.com/XYZ1024-alt/Forma/releases"><img src="https://img.shields.io/github/v/release/XYZ1024-alt/Forma?label=release" alt="Latest Release" /></a>
    <a href="https://github.com/XYZ1024-alt/Forma/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/XYZ1024-alt/Forma/release.yml?branch=main&label=build" alt="Build Status" /></a>
    <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20(x64)-0078D4" alt="Platform: Windows 10/11 x64" />
    <img src="https://img.shields.io/badge/FFmpeg-7.1.5%20static-007808" alt="FFmpeg 7.1.5 static" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT%20(source)%20%C2%B7%20GPLv2%2B%20(binary)-blue" alt="License" /></a>
  </p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

---

## Preview

<p align="center">
  <img src="assets/screenshots/convert.png" width="440" alt="Batch Format Conversion" />
  &nbsp;
  <img src="assets/screenshots/video-edit.png" width="440" alt="Quick Video Editing" />
</p>

## Features

- **System-Tray Studio Workflow** — Lives quietly in the Windows system tray. Left-click the tray icon to toggle a GPU-accelerated `580 × 552` popup anchored to your tray, drag and drop files directly onto the window, pin it on top when needed, or let it auto-hide on focus loss.
- **Truly Self-Contained Single Binary** — Trimmed FFmpeg 7.1.5 LTS libraries and codecs (`x264`, `libvpx`, `dav1d`, `libwebp`, `lame`, `opus`, `libvorbis`) are compiled and statically linked directly into `Forma.exe`. No installer, no external `ffmpeg.exe` subprocess, and no runtime temp extraction.
- **Batch Media Conversion** — Convert homogeneous batches of images, videos, or audio files with intuitive quality presets (`High`, `Balanced`, `Small`), a `10%–100%` custom quality slider, per-media sizing presets, animated GIF generation (two-pass Lanczos + `palettegen`/`paletteuse`), and audio extraction from video.
- **Quick Video Editing** — Trim clips on an interactive timeline with live start/end frame thumbnails and exact timecode input, adjust volume (`0%–200%` or mute) and playback speed (`0.5x`–`2x`), rotate (`90°`/`180°`/`270°`), flip horizontally/vertically, or crop to common aspect ratios (`16:9`, `9:16`, `1:1`, `4:3`).
- **Fast Lossless Stream-Copy Trim** — When trimming a video in its original container without audio, speed, or geometry filters, Forma remuxes streams directly with zero re-encoding and automatic `+faststart` optimization, falling back to full transcoding only when edits require it.
- **Safe Non-Destructive Output** — Writes to temporary `.forma-part-*` files first and atomically publishes to `<name>_converted.<ext>` or `<name>_edited.<ext>` (auto-incrementing if a file exists), never overwriting source files, with total before/after size comparison upon completion.
- **Polished Native Experience** — Built-in **System / Light / Dark** theme switching with Windows 11 rounded corners and dark-mode chrome sync, plus one-click **English / 简体中文** UI language switching.

## Supported Formats

| Media Type | Input Extensions | Output Formats | Controls & Highlights |
| :--- | :--- | :--- | :--- |
| **Image** | `jpg`, `jpeg`, `png`, `webp`, `bmp`, `tif`, `tiff`, `gif` | `JPG`, `PNG`, `WEBP`, `BMP`, `TIFF`, `GIF` | Scale (`Original`, `75%`, `50%`, `25%`), quality presets & custom slider |
| **Video** | `mp4`, `mkv`, `webm`, `mov`, `avi`<br />*(decodes H.264, HEVC, VP8/VP9, AV1 via `dav1d`, ProRes, MPEG-2/4)* | **Video:** `MP4`, `MKV`, `WEBM`, `MOV`, `AVI`<br />**Animated:** `GIF`<br />**Extract Audio:** `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | Resolution (`Original`, `1080p`, `720p`, `480p`), GIF width (`Auto`, `720px`, `480px`, `360px`), lossless trim & transforms |
| **Audio** | `mp3`, `wav`, `flac`, `m4a`, `aac`, `ogg`, `opus` | `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | Bitrate / quality presets & custom slider |

## Download & Usage

### Portable Release (Windows 10/11 x64)

1. Download the latest `Forma-windows-x86_64-v*.zip` (and optional `.sha256` checksum) from [**GitHub Releases**](https://github.com/XYZ1024-alt/Forma/releases).
2. *(Optional)* Verify the archive integrity in PowerShell:
   ```powershell
   $expected = (Get-Content .\Forma-windows-x86_64-v0.1.0.zip.sha256).Split(' ')[0]
   $actual = (Get-FileHash .\Forma-windows-x86_64-v0.1.0.zip -Algorithm SHA256).Hash.ToLower()
   $expected -eq $actual
   ```
3. Extract the archive anywhere and launch `Forma.exe`.
4. **Using Forma:**
   - **Left-click** the Forma icon in the system tray to open or hide the studio popup.
   - Drag files onto the window (or click to browse), pick your target format or video edits, and export.
   - Use the top bar to switch tabs (`Convert` / `Video Edit`), pin the window on top, cycle themes (`System` / `Light` / `Dark`), or switch language (`EN` / `中`).
   - **Right-click** the system tray icon and choose **Quit Forma** to exit completely.

> **Platform support:** Prebuilt releases currently target **Windows 10/11 (x64)**. Platform abstractions and static FFmpeg build scripts are structured with future macOS and Linux expansion in mind.

## Building from Source

### Prerequisites

- **Windows 10/11 x64** with **Visual Studio Build Tools** (Desktop development with C++ / MSVC x64 toolchain)
- **Rust `1.95.0`** (automatically selected via [`rust-toolchain.toml`](rust-toolchain.toml) when using `rustup`)
- **PowerShell** (`pwsh` or Windows PowerShell 5.1+)

### 1. Fetch the Prebuilt Static FFmpeg Bundle

Forma links against a pinned, trimmed FFmpeg 7.1.5 LTS static library bundle (`include/`, `lib/`, `licenses/`, `manifest.json`). Download and verify it into `.cache/ffmpeg-libs/x86_64-pc-windows-msvc`:

```powershell
./scripts/fetch-ffmpeg-libs.ps1
```

*(Alternatively, build the static FFmpeg bundle from upstream source tarballs yourself via [`scripts/build-ffmpeg-libs.sh`](scripts/build-ffmpeg-libs.sh), or point `FORMA_FFMPEG_LIB_DIR` to an existing bundle directory.)*

### 2. Run & Test

```powershell
# Run Forma in development mode
cargo run

# Run the unit and media engine test suite
cargo test --bin forma
```

### 3. Package a Portable Release Archive

```powershell
./scripts/package-windows.ps1
```

Produces `dist/Forma-windows-x86_64/Forma.exe`, bundled third-party licenses under `dist/Forma-windows-x86_64/licenses/`, and a versioned `dist/Forma-windows-x86_64-v<version>.zip` + `.sha256`.

## Architecture Overview

```text
┌───────────────────────────────────────────────────────────────────┐
│                   Rust UI Layer (GPUI 0.2.2)                      │
│   src/ui/ (convert_view, edit_view, widgets, theme, i18n, tray)   │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  async channels + cooperative cancel
┌─────────────────────────────────▼─────────────────────────────────┐
│             Domain & Job Orchestration (Rust 2024)                │
│    src/formats.rs · src/video_edit.rs · src/conversion.rs         │
│    src/platform.rs (Win32 popup/DWM) · src/media_ffi.rs (FFI)     │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  re-entrant C17 ABI (UTF-8, zero globals)
┌─────────────────────────────────▼─────────────────────────────────┐
│              C17 Media Engine (csrc/forma_media.c)                │
│   probe · RGBA thumbnail · lossless remux trim · filter/transcode │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  static link (build.rs)
┌─────────────────────────────────▼─────────────────────────────────┐
│            Trimmed Static FFmpeg 7.1.5 LTS Libraries              │
│  avfilter · avformat · avcodec · swscale · swresample · avutil    │
│  + x264 · libvpx · dav1d · libwebp · lame · opus · vorbis · zlib  │
└───────────────────────────────────────────────────────────────────┘
```

- **[`src/ui/`](src/ui/)** — Frameless system-tray studio UI rendered with GPUI, custom interactive timeline and sliders, debounced frame thumbnail previews, theme synchronization, and `zh-CN` / `en` localization.
- **[`src/formats.rs`](src/formats.rs), [`src/video_edit.rs`](src/video_edit.rs), [`src/conversion.rs`](src/conversion.rs)** — Codec parameter resolution, filtergraph construction, background worker orchestration, monotonic progress tracking, and atomic file publishing.
- **[`csrc/forma_media.h`](csrc/forma_media.h) & [`csrc/forma_media.c`](csrc/forma_media.c)** — Thread-safe, re-entrant C17 media engine calling FFmpeg's C APIs directly in-process with `AVIO` interrupt-driven cooperative cancellation and zero child processes.
- **[`build.rs`](build.rs) & [`scripts/`](scripts/)** — Validates `manifest.json` CRT/target compatibility, compiles `forma_media.c` via `cc`, links static archives in topological order, and embeds the Windows Per-Monitor V2 DPI manifest and application icon.

## License

- **Source Code:** Forma's Rust and C17 source code in this repository is licensed under the [**MIT License**](LICENSE).
- **Prebuilt Binaries:** Official portable builds statically link FFmpeg 7.1.5 configured with `--enable-gpl` and `libx264` (`GPLv2+`). Consequently, the combined `Forma.exe` binary is distributed under **GNU General Public License v2.0 or later (GPLv2+)**, with all corresponding FFmpeg and third-party license texts included in the `licenses/` directory of every release archive.
