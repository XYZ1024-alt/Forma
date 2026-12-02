<div align="center">
  <img src="assets/forma.png" width="96" height="96" alt="Forma 图标" />
  <h1>Forma</h1>
  <p>
    <strong>跨平台常驻系统托盘的轻量单文件媒体格式转换与快速视频剪辑工具（Windows / macOS / Linux）</strong><br />
    基于 Rust、GPUI 与静态链接裁剪版 FFmpeg 7.1 LTS（C17 媒体引擎）构建 —— 零外置 FFmpeg 依赖。
  </p>

  <p>
    <a href="https://github.com/XYZ1024-alt/Forma/releases"><img src="https://img.shields.io/github/v/release/XYZ1024-alt/Forma?label=release" alt="最新版本" /></a>
    <a href="https://github.com/XYZ1024-alt/Forma/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/XYZ1024-alt/Forma/release.yml?branch=main&label=build" alt="构建状态" /></a>
    <img src="https://img.shields.io/badge/platform-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-0078D4" alt="平台：Windows · macOS · Linux" />
    <img src="https://img.shields.io/badge/FFmpeg-7.1.5%20static-007808" alt="FFmpeg 7.1.5 静态链接" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT%20(source)%20%C2%B7%20GPLv2%2B%20(binary)-blue" alt="许可证" /></a>
  </p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
  </p>
</div>

---

## 界面预览

<p align="center">
  <img src="assets/screenshots/convert.zh-CN.png" width="440" alt="批量格式转换" />
  &nbsp;
  <img src="assets/screenshots/video-edit.zh-CN.png" width="440" alt="快速视频剪辑" />
</p>

## 核心特性

- **跨平台托盘工作台，即用即收** —— 静默驻留于 Windows 系统托盘、macOS 菜单栏（无 Dock 图标的 `LSUIElement` 轻量应用）或 Linux StatusNotifier 托盘（无托盘宿主桌面自动降级为独立窗口）。一键呼出 GPU 加速渲染的 `580 × 552` 工作台，支持文件直接拖放与窗口置顶（Pin）。
- **纯粹单文件，零外置 FFmpeg 依赖** —— 深度裁剪的 FFmpeg 7.1.5 LTS 核心库与编解码器（`x264`、`libvpx`、`dav1d`、`libwebp`、`lame`、`opus`、`libvorbis`）直接静态编译进可执行文件，无需外置 `ffmpeg` 子进程，也不会在运行时向临时目录释放动态库。
- **批量媒体格式转换** —— 支持同类型图片、视频或音频批量处理，内置三档质量预设（`高画质/高音质`、`均衡`、`小体积`）与 `10%–100%` 自定义质量滑杆、按媒体类型定制的尺寸/分辨率预设、高质量视频转 GIF 动图（Lanczos 缩放 + 双遍调色板 `palettegen`/`paletteuse`）以及视频提取音频。
- **轻量快速视频剪辑** —— 提供带起止帧实时缩略图预览与精确时间码输入的可交互裁剪时间轴，支持音量调节（`0%–200%` 及一键静音）、倍速播放（`0.5x`–`2x`）、顺时针旋转（`90°`/`180°`/`270°`）、水平/垂直翻转，以及常用比例裁剪（`16:9`、`9:16`、`1:1`、`4:3`）。
- **快速无损直出裁剪** —— 当视频仅做时间段裁剪且保持原封装格式、未启用音频/倍速/画面变换滤镜时，自动采用流拷贝（Stream Copy）极速无损导出并写入 `+faststart`；仅在涉及滤镜变换或换封装时自动切换为重编码。
- **安全防覆盖输出** —— 先写入隐藏临时文件 `.forma-part-*`，完成后原子重命名为 `<原文件名>_converted.<扩展名>` 或 `<原文件名>_edited.<扩展名>`（重名自动递增序号，兼容 exFAT/FAT32 等无硬链接磁盘），绝不覆盖源文件，并在完成页直观展示转换前后总体积对比。
- **原生桌面细节打磨** —— 支持 **跟随系统 / 浅色 / 深色** 主题切换（同步适配 Windows 11 圆角深色窗口与 macOS `NSAppearance`），Linux 原生兼容 X11 与 Wayland，并内置 **简体中文 / English** 一键即时切换。

## 支持格式一览

| 媒体类型 | 支持输入扩展名 | 支持输出格式 | 参数控制与特性 |
| :--- | :--- | :--- | :--- |
| **图片** | `jpg`, `jpeg`, `png`, `webp`, `bmp`, `tif`, `tiff`, `gif` | `JPG`, `PNG`, `WEBP`, `BMP`, `TIFF`, `GIF` | 缩放比例（`原图`、`75%`、`50%`、`25%`）、质量预设与自定义滑杆 |
| **视频** | `mp4`, `mkv`, `webm`, `mov`, `avi`<br />*（支持解码 H.264、HEVC、VP8/VP9、`dav1d` AV1、ProRes、MPEG-2/4 等）* | **视频：** `MP4`, `MKV`, `WEBM`, `MOV`, `AVI`<br />**动图：** `GIF`<br />**提取音频：** `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | 分辨率（`原尺寸`、`1080p`、`720p`、`480p`）、GIF 宽度（`自动`、`720px`、`480px`、`360px`）、无损裁剪与画面变换 |
| **音频** | `mp3`, `wav`, `flac`, `m4a`, `aac`, `ogg`, `opus` | `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | 码率 / 音质预设与自定义滑杆 |

## 下载与快速上手

前往 [**GitHub Releases**](https://github.com/XYZ1024-alt/Forma/releases) 下载对应平台的发布包（均附带 `.sha256` 校验文件）：

### Windows 10/11 (x64)

1. 下载 `Forma-windows-x86_64-v*.zip`。
2. *（可选）* 在 PowerShell 中校验压缩包 SHA-256 哈希：
   ```powershell
   $expected = (Get-Content .\Forma-windows-x86_64-v0.1.0.zip.sha256).Split(' ')[0]
   $actual = (Get-FileHash .\Forma-windows-x86_64-v0.1.0.zip -Algorithm SHA256).Hash.ToLower()
   $expected -eq $actual
   ```
3. 解压到任意目录并运行 `Forma.exe`。左键点击系统托盘图标呼出/隐藏面板，右键可打开菜单或退出。

### macOS（Apple Silicon，macOS 11+）

1. 下载 `Forma-macos-aarch64-v*.dmg`。
2. *（可选）* 校验 SHA-256：`shasum -a 256 -c Forma-macos-aarch64-v*.dmg.sha256`
3. 双击 `.dmg` 并将 `Forma.app` 拖入 `Applications`（应用程序）文件夹。
4. 由于 CI 构建使用 ad-hoc 签名（未经过付费 Apple Developer ID 公证），首次启动若被 macOS 门禁拦截，可执行一次：
   ```bash
   xattr -cr /Applications/Forma.app
   ```
5. 启动 `Forma.app` 后点击顶部菜单栏图标即可呼出面板（支持 `Cmd+1`/`Cmd+2` 切换标签、`Cmd+W` 隐藏、`Cmd+Q` 退出）。

### Linux（x64，支持 X11 与 Wayland）

1. 下载 `Forma-linux-x86_64-v*.tar.gz`。
2. *（可选）* 校验 SHA-256：`sha256sum -c Forma-linux-x86_64-v*.tar.gz.sha256`
3. 解压后可直接运行 `./forma`，或执行内置安装脚本安装到当前用户目录 `~/.local`：
   ```bash
   tar -xzf Forma-linux-x86_64-v*.tar.gz
   cd Forma-linux-x86_64
   ./install.sh   # 安装二进制、图标、桌面快捷方式与许可证到 ~/.local
   ```
4. 在支持 StatusNotifier 托盘的桌面环境（KDE Plasma、XFCE、启用 AppIndicator 扩展的 GNOME、Waybar 等）中会自动注册托盘图标，点击关闭或按 `Esc` 收起到托盘；在无托盘宿主的桌面上则以常规窗口运行，关闭窗口即退出。

## 从源码构建

### 环境要求

- **Rust `1.95.0`**（仓库内置 [`rust-toolchain.toml`](rust-toolchain.toml)，使用 `rustup` 时会自动匹配版本）
- **Windows x64**：Visual Studio Build Tools（「使用 C++ 的桌面开发」/ MSVC x64 工具链）与 PowerShell
- **macOS（Apple Silicon / Intel）**：需安装完整 **Xcode**（GPUI 编译 Metal 着色器依赖 `xcrun metal`）
- **Linux x64（Ubuntu 24.04 / Debian）**：
  ```bash
  sudo apt-get install -y build-essential pkg-config \
    libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-xkb-dev \
    libx11-xcb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libfontconfig1-dev libfreetype-dev libexpat1-dev libvulkan-dev libssl-dev
  ```

### 1. 拉取预编译裁剪版 FFmpeg 静态库包

Forma 编译时需要链接固定版本的裁剪版 FFmpeg 7.1.5 LTS 静态库包（含 `include/`、`lib/`、`licenses/` 与 `manifest.json`），托管于 GitHub Packages（`ghcr.io/xyz1024-alt/forma-ffmpeg-libs`）：

```powershell
# Windows (PowerShell)
./scripts/fetch-ffmpeg-libs.ps1
```

```bash
# macOS / Linux
./scripts/fetch-ffmpeg-libs.sh
```

*（也可以通过 [`scripts/build-ffmpeg-libs.sh`](scripts/build-ffmpeg-libs.sh) 从上游源码自行编译静态库包，或通过环境变量 `FORMA_FFMPEG_LIB_DIR` 指定已有静态库目录。）*

### 2. 开发运行与测试

```bash
# 启动开发构建
cargo run

# 运行单元测试与静态链接媒体引擎集成测试
cargo test --bin forma
```

### 3. 打包发布产物

```powershell
# Windows x64 -> dist/Forma-windows-x86_64-v<版本号>.zip + .sha256
./scripts/package-windows.ps1
```

```bash
# macOS -> dist/Forma-macos-<arch>-v<版本号>.dmg + .sha256
./scripts/package-macos.sh

# Linux -> dist/Forma-linux-<arch>-v<版本号>.tar.gz + .sha256
./scripts/package-linux.sh
```

### GitHub Actions 一键跨平台构建与发版

- **预构建 FFmpeg 静态库（`.github/workflows/ffmpeg-libs.yml`）**：在 Actions 页面手动触发即可为 Windows x64、macOS Apple Silicon 和 Linux x64 构建并发布静态库到 GitHub Packages（`ghcr.io/xyz1024-alt/forma-ffmpeg-libs:<版本>-<目标三元组>`），不占用 Releases 页面。
- **一键三端发版（`.github/workflows/release.yml`）**：在 Actions 页面一键触发，自动并行完成 Windows（`.zip`）、macOS（`.dmg`）、Linux（`.tar.gz`）的测试与打包，并将三端产物和 `.sha256` 校验文件统一发布到同一个 `v<版本号>` GitHub Release。预构建 FFmpeg 静态库会自动从 GHCR 复用；若某平台尚未发布对应包，CI 会自动回退从源码编译。

## 架构概览

```text
┌───────────────────────────────────────────────────────────────────┐
│                   Rust 界面层 (GPUI 0.2.2)                         │
│   src/ui/ (convert_view, edit_view, widgets, theme, i18n)         │
│   src/tray.rs (Win/macOS: tray-icon · Linux: ksni D-Bus SNI)      │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  异步通道唤醒 + 协作式取消
┌─────────────────────────────────▼─────────────────────────────────┐
│               业务编排与跨平台适配层 (Rust 2024)                    │
│    src/formats.rs · src/video_edit.rs · src/conversion.rs         │
│    src/platform.rs (Win32 / AppKit / X11+Wayland) · media_ffi.rs  │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  可重入 C17 ABI（UTF-8，无可变全局状态）
┌─────────────────────────────────▼─────────────────────────────────┐
│                C17 媒体引擎 (csrc/forma_media.c)                   │
│       元数据探测 · RGBA 缩略帧提取 · 无损流拷贝裁剪 · 滤镜转码       │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  编译期静态链接 (build.rs)
┌─────────────────────────────────▼─────────────────────────────────┐
│             裁剪版 FFmpeg 7.1.5 LTS 静态库集合                     │
│  avfilter · avformat · avcodec · swscale · swresample · avutil    │
│  + x264 · libvpx · dav1d · libwebp · lame · opus · vorbis · zlib  │
└───────────────────────────────────────────────────────────────────┘
```

- **[`src/ui/`](src/ui/) 与 [`src/tray.rs`](src/tray.rs)** —— 基于 GPUI 构建的无边框工作台，包含自定义时间轴与滑杆控件、防抖缩略帧加载、跨平台系统托盘、原生深浅色同步及中英双语国际化。
- **[`src/platform.rs`](src/platform.rs)** —— 平台原生窗口适配层：Windows 下处理 Win32 无边框悬浮窗与 DWM 深色圆角；macOS 下通过 `objc2-app-kit` 配置无 Dock 菜单栏应用、多 DPI 菜单栏定位、`NSPanel` 行为与 `NSAppearance`；Linux 下结合 `x11rb` 与 Wayland 协议处理托盘显隐、置顶与拖拽。
- **[`src/formats.rs`](src/formats.rs)、[`src/video_edit.rs`](src/video_edit.rs)、[`src/conversion.rs`](src/conversion.rs)** —— 负责编解码参数映射、FFmpeg 滤镜图拼接、后台工作线程调度、单调进度估算以及原子化文件安全落盘。
- **[`csrc/forma_media.h`](csrc/forma_media.h) 与 [`csrc/forma_media.c`](csrc/forma_media.c)** —— 线程安全、可重入的 C17 媒体引擎，在进程内直接调用 FFmpeg C API，基于 `AVIO` 中断回调实现毫秒级协作取消，彻底告别外部命令行进程开销。
- **[`build.rs`](build.rs) 与 [`scripts/`](scripts/)** —— 校验 `manifest.json` 的目标三元组与 CRT 一致性，使用 `cc` 编译 C17 引擎并按拓扑顺序静态链接全部归档库，并提供 Windows / macOS / Linux 各自的打包脚本。

## 许可证

- **项目源码：** 本仓库中的 Forma Rust 与 C17 源代码采用 [**MIT License**](LICENSE) 授权。
- **预编译二进制文件：** 官方发布包静态链接了启用 `--enable-gpl` 的 FFmpeg 7.1.5 与 `libx264`（`GPLv2+`）。因此，组合后的可执行文件（`Forma.exe`、`Forma.app`、`forma`）均遵循 **GNU General Public License v2.0 or later (GPLv2+)** 分发，完整的 FFmpeg 及第三方组件许可证文本均随附于每个发布包的 `licenses/` 目录中。
