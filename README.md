<div align="center">
  <img src="assets/forma.png" width="96" height="96" alt="Forma logo" />
  <h1>Forma</h1>
  <p>
    <strong>A lightweight, single-binary system-tray media converter and quick video editor for Windows, macOS, and Linux</strong><br />
    Built with Rust, GPUI, and a statically linked FFmpeg 7.1 LTS C17 media engine — zero external FFmpeg dependency.
  </p>

  <p>
    <a href="https://github.com/XYZ1024-alt/Forma/releases"><img src="https://img.shields.io/github/v/release/XYZ1024-alt/Forma?label=release" alt="Latest Release" /></a>
    <a href="https://github.com/XYZ1024-alt/Forma/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/XYZ1024-alt/Forma/release.yml?branch=main&label=build" alt="Build Status" /></a>
    <img src="https://img.shields.io/badge/platform-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-0078D4" alt="Platform: Windows, macOS, Linux" />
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

- **Cross-Platform Tray Studio Workflow** — Lives quietly in the Windows system tray, macOS menu bar (`LSUIElement` accessory app), or Linux StatusNotifier tray (with standalone window fallback on desktops without a tray host). Toggle a GPU-accelerated `580 × 552` studio window, drag and drop files directly onto it, or pin it on top.
- **Truly Self-Contained Single Binary** — Trimmed FFmpeg 7.1.5 LTS libraries and codecs (`x264`, `libvpx`, `dav1d`, `libwebp`, `lame`, `opus`, `libvorbis`) are compiled and statically linked directly into the Forma executable. No external `ffmpeg` subprocess and no runtime library extraction.
- **Batch Media Conversion** — Convert homogeneous batches of images, videos, or audio files with intuitive quality presets (`High`, `Balanced`, `Small`), a `10%–100%` custom quality slider, per-media sizing presets, animated GIF generation (two-pass Lanczos + `palettegen`/`paletteuse`), and audio extraction from video.
- **Quick Video Editing** — Trim clips on an interactive timeline with live start/end frame thumbnails and exact timecode input, adjust volume (`0%–200%` or mute) and playback speed (`0.5x`–`2x`), rotate (`90°`/`180°`/`270°`), flip horizontally/vertically, or crop to common aspect ratios (`16:9`, `9:16`, `1:1`, `4:3`).
- **Fast Lossless Stream-Copy Trim** — When trimming a video in its original container without audio, speed, or geometry filters, Forma remuxes streams directly with zero re-encoding and automatic `+faststart` optimization, falling back to full transcoding only when edits require it.
- **Safe Non-Destructive Output** — Writes to temporary `.forma-part-*` files first and atomically publishes to `<name>_converted.<ext>` or `<name>_edited.<ext>` (auto-incrementing if a file exists), never overwriting source files, with total before/after size comparison upon completion.
- **Polished Native Experience** — Built-in **System / Light / Dark** theme switching synchronized with Windows 11 DWM rounded dark chrome and macOS `NSAppearance`, native Wayland/X11 support on Linux, plus one-click **English / 简体中文** UI language switching.

## Supported Formats

| Media Type | Input Extensions | Output Formats | Controls & Highlights |
| :--- | :--- | :--- | :--- |
| **Image** | `jpg`, `jpeg`, `png`, `webp`, `bmp`, `tif`, `tiff`, `gif` | `JPG`, `PNG`, `WEBP`, `BMP`, `TIFF`, `GIF` | Scale (`Original`, `75%`, `50%`, `25%`), quality presets & custom slider |
| **Video** | `mp4`, `mkv`, `webm`, `mov`, `avi`<br />*(decodes H.264, HEVC, VP8/VP9, AV1 via `dav1d`, ProRes, MPEG-2/4)* | **Video:** `MP4`, `MKV`, `WEBM`, `MOV`, `AVI`<br />**Animated:** `GIF`<br />**Extract Audio:** `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | Resolution (`Original`, `1080p`, `720p`, `480p`), GIF width (`Auto`, `720px`, `480px`, `360px`), lossless trim & transforms |
| **Audio** | `mp3`, `wav`, `flac`, `m4a`, `aac`, `ogg`, `opus` | `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | Bitrate / quality presets & custom slider |

## Download & Usage

Download the latest release archive (and matching `.sha256` checksum) from [**GitHub Releases**](https://github.com/XYZ1024-alt/Forma/releases):

### Windows 10/11 (x64)

1. Download `Forma-windows-x86_64-v*.zip`.
2. *(Optional)* Verify SHA-256 in PowerShell:
   ```powershell
   $expected = (Get-Content .\Forma-windows-x86_64-v0.1.0.zip.sha256).Split(' ')[0]
   $actual = (Get-FileHash .\Forma-windows-x86_64-v0.1.0.zip -Algorithm SHA256).Hash.ToLower()
   $expected -eq $actual
   ```
3. Extract anywhere and launch `Forma.exe`. Left-click the system tray icon to toggle the studio popup, or right-click to open the menu and quit.

### macOS (Apple Silicon, macOS 11+)

1. Download `Forma-macos-aarch64-v*.dmg`.
2. *(Optional)* Verify SHA-256: `shasum -a 256 -c Forma-macos-aarch64-v*.dmg.sha256`
3. Open the `.dmg` and drag `Forma.app` into `Applications`.
4. Because CI builds are ad-hoc signed (without a paid Apple Developer ID), if macOS Gatekeeper blocks the first launch, clear the quarantine attribute once:
   ```bash
   xattr -cr /Applications/Forma.app
   ```
5. Launch `Forma.app` — click the Forma icon in the menu bar to toggle the studio popup (`Cmd+1` / `Cmd+2` switch tabs, `Cmd+W` hides, `Cmd+Q` quits).

### Linux (x64, X11 & Wayland)

1. Download `Forma-linux-x86_64-v*.tar.gz`.
2. *(Optional)* Verify SHA-256: `sha256sum -c Forma-linux-x86_64-v*.tar.gz.sha256`
3. Extract and either run `./forma` directly or install into `~/.local`:
   ```bash
   tar -xzf Forma-linux-x86_64-v*.tar.gz
   cd Forma-linux-x86_64
   ./install.sh   # installs binary, icon, desktop entry, and licenses to ~/.local
   ```
4. On desktops with a StatusNotifier tray host (KDE Plasma, XFCE, GNOME with AppIndicator, Waybar, etc.), Forma registers a system tray icon (left-click or menu toggles the window; Close/`Esc` hides to tray). On desktops without a tray host, Forma runs as a regular desktop window and exits when closed.

## Building from Source

### Prerequisites

- **Rust `1.95.0`** (automatically selected via [`rust-toolchain.toml`](rust-toolchain.toml) when using `rustup`)
- **Windows x64**: Visual Studio Build Tools (*Desktop development with C++* / MSVC x64) + PowerShell
- **macOS (Apple Silicon / Intel)**: Full **Xcode** (required for `xcrun metal` to compile GPUI's Metal shaders)
- **Linux x64 (Ubuntu 24.04 / Debian)**:
  ```bash
  sudo apt-get install -y build-essential pkg-config \
    libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-xkb-dev \
    libx11-xcb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libfontconfig1-dev libfreetype-dev libexpat1-dev libvulkan-dev libssl-dev
  ```

### 1. Fetch the Prebuilt Static FFmpeg Bundle

Forma links against a pinned, trimmed FFmpeg 7.1.5 LTS static library bundle (`include/`, `lib/`, `licenses/`, `manifest.json`) hosted as OCI artifacts on GitHub Packages (`ghcr.io/xyz1024-alt/forma-ffmpeg-libs`):

```powershell
# Windows (PowerShell)
./scripts/fetch-ffmpeg-libs.ps1
```

```bash
# macOS / Linux
./scripts/fetch-ffmpeg-libs.sh
```

*(Alternatively, build the static FFmpeg bundle from upstream source tarballs yourself via [`scripts/build-ffmpeg-libs.sh`](scripts/build-ffmpeg-libs.sh), or point `FORMA_FFMPEG_LIB_DIR` to an existing bundle directory.)*

### 2. Run & Test

```bash
# Run Forma in development mode
cargo run

# Run the unit and statically-linked media engine test suite
cargo test --bin forma
```

### 3. Package a Release Archive

```powershell
# Windows x64 -> dist/Forma-windows-x86_64-v<version>.zip + .sha256
./scripts/package-windows.ps1
```

```bash
# macOS -> dist/Forma-macos-<arch>-v<version>.dmg + .sha256
./scripts/package-macos.sh

# Linux -> dist/Forma-linux-<arch>-v<version>.tar.gz + .sha256
./scripts/package-linux.sh
```

### CI One-Click Multi-Platform Release

- **Prebuilt FFmpeg Static Libs (`.github/workflows/ffmpeg-libs.yml`)**: Run manually to build and publish trimmed FFmpeg 7.1.5 bundles for Windows x64, macOS Apple Silicon, and Linux x64 to GitHub Packages (`ghcr.io/xyz1024-alt/forma-ffmpeg-libs:<version>-<target>`), keeping the Releases page dedicated exclusively to Forma app releases.
- **One-Click Release (`.github/workflows/release.yml`)**: Run manually from the Actions tab to build, test, and package Windows (`.zip`), macOS (`.dmg`), and Linux (`.tar.gz`) in parallel and attach all archives + `.sha256` checksums to a single GitHub Release `v<version>`. Prebuilt FFmpeg bundles are reused automatically from GHCR when present, with automatic source-build fallback if any target's bundle is not yet published.

## Architecture Overview

```text
┌───────────────────────────────────────────────────────────────────┐
│                   Rust UI Layer (GPUI 0.2.2)                      │
│   src/ui/ (convert_view, edit_view, widgets, theme, i18n)         │
│   src/tray.rs (tray-icon on Win/macOS · ksni SNI on Linux)        │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  async channels + cooperative cancel
┌─────────────────────────────────▼─────────────────────────────────┐
│             Domain & Platform Layer (Rust 2024)                   │
│    src/formats.rs · src/video_edit.rs · src/conversion.rs         │
│    src/platform.rs (Win32 / AppKit / X11+Wayland) · media_ffi.rs  │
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

- **[`src/ui/`](src/ui/) & [`src/tray.rs`](src/tray.rs)** — Frameless studio UI rendered with GPUI, custom interactive timeline and sliders, debounced frame thumbnail previews, cross-platform system tray integration, theme synchronization, and `zh-CN` / `en` localization.
- **[`src/platform.rs`](src/platform.rs)** — Native platform glue: Win32 popup/DWM chrome on Windows, AppKit `NSApplicationActivationPolicy::Accessory` / `NSPanel` / multi-DPI menu-bar anchoring / `NSAppearance` on macOS, and X11 (`x11rb`) + Wayland lifecycle helpers on Linux.
- **[`src/formats.rs`](src/formats.rs), [`src/video_edit.rs`](src/video_edit.rs), [`src/conversion.rs`](src/conversion.rs)** — Codec parameter resolution, filtergraph construction, background worker orchestration, monotonic progress tracking, and atomic file publishing.
- **[`csrc/forma_media.h`](csrc/forma_media.h) & [`csrc/forma_media.c`](csrc/forma_media.c)** — Thread-safe, re-entrant C17 media engine calling FFmpeg's C APIs directly in-process with `AVIO` interrupt-driven cooperative cancellation and zero child processes.
- **[`build.rs`](build.rs) & [`scripts/`](scripts/)** — Validates `manifest.json` target/CRT compatibility, compiles `forma_media.c` via `cc`, links static archives in topological order, and packages platform-native releases with full license bundles.

## License

- **Source Code:** Forma's Rust and C17 source code in this repository is licensed under the [**MIT License**](LICENSE).
- **Prebuilt Binaries:** Official releases statically link FFmpeg 7.1.5 configured with `--enable-gpl` and `libx264` (`GPLv2+`). Consequently, the combined executables (`Forma.exe`, `Forma.app`, `forma`) are distributed under **GNU General Public License v2.0 or later (GPLv2+)**, with all corresponding FFmpeg and third-party license texts included in the `licenses/` directory of every release package.
