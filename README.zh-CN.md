<div align="center">
  <img src="assets/forma.png" width="96" height="96" alt="Forma 图标" />
  <h1>Forma</h1>
  <p>
    <strong>常驻系统托盘的轻量单文件媒体格式转换与快速视频剪辑工具（Windows）</strong><br />
    基于 Rust、GPUI 与静态链接裁剪版 FFmpeg 7.1 LTS（C17 媒体引擎）构建 —— 免安装、零外部依赖。
  </p>

  <p>
    <a href="https://github.com/XYZ1024-alt/Forma/releases"><img src="https://img.shields.io/github/v/release/XYZ1024-alt/Forma?label=release" alt="最新版本" /></a>
    <a href="https://github.com/XYZ1024-alt/Forma/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/XYZ1024-alt/Forma/release.yml?branch=main&label=build" alt="构建状态" /></a>
    <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20(x64)-0078D4" alt="平台：Windows 10/11 x64" />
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

- **常驻系统托盘，即用即收** —— 静默驻留于 Windows 系统托盘，左键点击即可在托盘旁呼出 GPU 加速渲染的 `580 × 552` 悬浮工作台；支持文件直接拖放、窗口置顶（Pin），以及失焦自动收起。
- **纯粹单文件，零外部依赖** —— 深度裁剪的 FFmpeg 7.1.5 LTS 核心库与编解码器（`x264`、`libvpx`、`dav1d`、`libwebp`、`lame`、`opus`、`libvorbis`）直接静态编译进单个 `Forma.exe`，无需安装、无需外置 `ffmpeg.exe` 子进程，也不会在运行时向临时目录释放动态库。
- **批量媒体格式转换** —— 支持同类型图片、视频或音频批量处理，内置三档质量预设（`高画质/高音质`、`均衡`、`小体积`）与 `10%–100%` 自定义质量滑杆、按媒体类型定制的尺寸/分辨率预设、高质量视频转 GIF 动图（Lanczos 缩放 + 双遍调色板 `palettegen`/`paletteuse`）以及视频提取音频。
- **轻量快速视频剪辑** —— 提供带起止帧实时缩略图预览与精确时间码输入的可交互裁剪时间轴，支持音量调节（`0%–200%` 及一键静音）、倍速播放（`0.5x`–`2x`）、顺时针旋转（`90°`/`180°`/`270°`）、水平/垂直翻转，以及常用比例裁剪（`16:9`、`9:16`、`1:1`、`4:3`）。
- **快速无损直出裁剪** —— 当视频仅做时间段裁剪且保持原封装格式、未启用音频/倍速/画面变换滤镜时，自动采用流拷贝（Stream Copy）极速无损导出并写入 `+faststart`；仅在涉及滤镜变换或换封装时自动切换为重编码。
- **安全防覆盖输出** —— 先写入隐藏临时文件 `.forma-part-*`，完成后原子重命名为 `<原文件名>_converted.<扩展名>` 或 `<原文件名>_edited.<扩展名>`（重名自动递增序号），绝不覆盖源文件，并在完成页直观展示转换前后总体积对比。
- **原生桌面细节打磨** —— 支持 **跟随系统 / 浅色 / 深色** 主题切换（同步适配 Windows 11 圆角与原生深色窗口属性），内置 **简体中文 / English** 一键即时切换。

## 支持格式一览

| 媒体类型 | 支持输入扩展名 | 支持输出格式 | 参数控制与特性 |
| :--- | :--- | :--- | :--- |
| **图片** | `jpg`, `jpeg`, `png`, `webp`, `bmp`, `tif`, `tiff`, `gif` | `JPG`, `PNG`, `WEBP`, `BMP`, `TIFF`, `GIF` | 缩放比例（`原图`、`75%`、`50%`、`25%`）、质量预设与自定义滑杆 |
| **视频** | `mp4`, `mkv`, `webm`, `mov`, `avi`<br />*（支持解码 H.264、HEVC、VP8/VP9、`dav1d` AV1、ProRes、MPEG-2/4 等）* | **视频：** `MP4`, `MKV`, `WEBM`, `MOV`, `AVI`<br />**动图：** `GIF`<br />**提取音频：** `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | 分辨率（`原尺寸`、`1080p`、`720p`、`480p`）、GIF 宽度（`自动`、`720px`、`480px`、`360px`）、无损裁剪与画面变换 |
| **音频** | `mp3`, `wav`, `flac`, `m4a`, `aac`, `ogg`, `opus` | `MP3`, `WAV`, `FLAC`, `M4A`, `OGG`, `OPUS` | 码率 / 音质预设与自定义滑杆 |

## 下载与快速上手

### 免安装便携版（Windows 10/11 x64）

1. 前往 [**GitHub Releases**](https://github.com/XYZ1024-alt/Forma/releases) 下载最新的 `Forma-windows-x86_64-v*.zip`（可同时下载 `.sha256` 校验文件）。
2. *（可选）* 在 PowerShell 中校验压缩包 SHA-256 哈希：
   ```powershell
   $expected = (Get-Content .\Forma-windows-x86_64-v0.1.0.zip.sha256).Split(' ')[0]
   $actual = (Get-FileHash .\Forma-windows-x86_64-v0.1.0.zip -Algorithm SHA256).Hash.ToLower()
   $expected -eq $actual
   ```
3. 解压到任意目录，双击运行 `Forma.exe`。
4. **基本操作：**
   - **左键点击**系统托盘中的 Forma 图标，呼出或隐藏主面板。
   - 直接将文件拖入窗口（或点击选择文件），设置目标格式或剪辑参数后即可开始处理。
   - 顶部工具栏支持切换标签页（`格式转换` / `视频剪辑`）、窗口置顶、切换主题（`跟随系统` / `浅色` / `深色`）以及中英文界面切换。
   - **右键点击**系统托盘图标并选择 **退出 Forma** 即可完全退出程序。

> **平台说明：** 当前预编译发布包面向 **Windows 10/11 (x64)**；代码中的平台抽象层与静态 FFmpeg 构建脚本已为后续 macOS / Linux 跨平台扩展预留接口。

## 从源码构建

### 环境要求

- **Windows 10/11 x64** 及 **Visual Studio Build Tools**（勾选「使用 C++ 的桌面开发」/ MSVC x64 工具链）
- **Rust `1.95.0`**（仓库内置 [`rust-toolchain.toml`](rust-toolchain.toml)，使用 `rustup` 时会自动匹配版本）
- **PowerShell**（`pwsh` 或 Windows PowerShell 5.1+）

### 1. 拉取预编译裁剪版 FFmpeg 静态库包

Forma 编译时需要链接固定版本的裁剪版 FFmpeg 7.1.5 LTS 静态库包（含 `include/`、`lib/`、`licenses/` 与 `manifest.json`）。运行以下脚本即可自动下载、校验 SHA-256 并解压至 `.cache/ffmpeg-libs/x86_64-pc-windows-msvc`：

```powershell
./scripts/fetch-ffmpeg-libs.ps1
```

*（你也可以通过 [`scripts/build-ffmpeg-libs.sh`](scripts/build-ffmpeg-libs.sh) 从上游源码自行编译静态库包，或通过环境变量 `FORMA_FFMPEG_LIB_DIR` 指定已有静态库目录。）*

### 2. 开发运行与测试

```powershell
# 启动开发构建
cargo run

# 运行单元测试与媒体引擎集成测试
cargo test --bin forma
```

### 3. 打包便携发布版

```powershell
./scripts/package-windows.ps1
```

执行后将在 `dist/` 下生成包含 `Forma.exe` 与全套第三方许可证（`licenses/`）的便携目录，以及带版本号的 `Forma-windows-x86_64-v<版本号>.zip` 和 `.sha256` 校验文件。

## 架构概览

```text
┌───────────────────────────────────────────────────────────────────┐
│                   Rust 界面层 (GPUI 0.2.2)                         │
│   src/ui/ (convert_view, edit_view, widgets, theme, i18n, tray)   │
└─────────────────────────────────┬─────────────────────────────────┘
                                  │  异步通道唤醒 + 协作式取消
┌─────────────────────────────────▼─────────────────────────────────┐
│               业务编排与平台适配层 (Rust 2024)                      │
│    src/formats.rs · src/video_edit.rs · src/conversion.rs         │
│    src/platform.rs (Win32 悬浮窗/DWM) · src/media_ffi.rs (FFI)    │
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

- **[`src/ui/`](src/ui/)** —— 基于 GPUI 构建的无边框系统托盘悬浮工作台，包含自定义时间轴与滑杆控件、防抖缩略帧加载、原生深浅色同步及中英双语国际化。
- **[`src/formats.rs`](src/formats.rs)、[`src/video_edit.rs`](src/video_edit.rs)、[`src/conversion.rs`](src/conversion.rs)** —— 负责编解码参数映射、FFmpeg 滤镜图拼接、后台工作线程调度、单调进度估算以及原子化文件安全落盘。
- **[`csrc/forma_media.h`](csrc/forma_media.h) 与 [`csrc/forma_media.c`](csrc/forma_media.c)** —— 线程安全、可重入的 C17 媒体引擎，在进程内直接调用 FFmpeg C API，基于 `AVIO` 中断回调实现毫秒级协作取消，彻底告别外部命令行进程开销。
- **[`build.rs`](build.rs) 与 [`scripts/`](scripts/)** —— 校验 `manifest.json` 的目标三元组与 `/MD` CRT 一致性，使用 `cc` 编译 C17 引擎并按拓扑顺序静态链接全部归档库，同时嵌入 Windows Per-Monitor V2 高分屏清单与多尺寸应用图标。

## 许可证

- **项目源码：** 本仓库中的 Forma Rust 与 C17 源代码采用 [**MIT License**](LICENSE) 授权。
- **预编译二进制文件：** 官方发布的便携版二进制静态链接了启用 `--enable-gpl` 的 FFmpeg 7.1.5 与 `libx264`（`GPLv2+`）。因此，组合后的 `Forma.exe` 可执行文件遵循 **GNU General Public License v2.0 or later (GPLv2+)** 分发，完整的 FFmpeg 及第三方组件许可证文本均随附于每个发布压缩包的 `licenses/` 目录中。
