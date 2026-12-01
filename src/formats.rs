use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context as _, Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputFormat {
    Jpg,
    Png,
    Webp,
    Bmp,
    Tiff,
    Gif,
    Mp4,
    Mkv,
    Webm,
    Mov,
    Avi,
    Mp3,
    Wav,
    Flac,
    M4a,
    Ogg,
    Opus,
}

pub const IMAGE_FORMATS: &[OutputFormat] = &[
    OutputFormat::Jpg,
    OutputFormat::Png,
    OutputFormat::Webp,
    OutputFormat::Bmp,
    OutputFormat::Tiff,
    OutputFormat::Gif,
];

pub const VIDEO_FORMATS: &[OutputFormat] = &[
    OutputFormat::Mp4,
    OutputFormat::Mkv,
    OutputFormat::Webm,
    OutputFormat::Mov,
    OutputFormat::Avi,
];

pub const AUDIO_FORMATS: &[OutputFormat] = &[
    OutputFormat::Mp3,
    OutputFormat::Wav,
    OutputFormat::Flac,
    OutputFormat::M4a,
    OutputFormat::Ogg,
    OutputFormat::Opus,
];

pub const VIDEO_OUTPUT_FORMATS: &[OutputFormat] = &[
    OutputFormat::Mp4,
    OutputFormat::Mkv,
    OutputFormat::Webm,
    OutputFormat::Mov,
    OutputFormat::Avi,
    OutputFormat::Gif,
    OutputFormat::Mp3,
    OutputFormat::Wav,
    OutputFormat::Flac,
    OutputFormat::M4a,
    OutputFormat::Ogg,
    OutputFormat::Opus,
];

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff", "gif", "mp4", "mkv", "webm", "mov", "avi",
    "mp3", "wav", "flac", "m4a", "aac", "ogg", "opus",
];

pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "avi"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum QualityPreset {
    High,
    #[default]
    Standard,
    Compact,
}

pub const QUALITY_PRESETS: &[QualityPreset] = &[
    QualityPreset::High,
    QualityPreset::Standard,
    QualityPreset::Compact,
];

pub const MIN_CUSTOM_QUALITY: u8 = 10;
pub const MAX_CUSTOM_QUALITY: u8 = 100;
pub const DEFAULT_CUSTOM_QUALITY: u8 = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QualitySetting {
    Preset(QualityPreset),
    Custom(u8),
}

impl Default for QualitySetting {
    fn default() -> Self {
        Self::Preset(QualityPreset::Standard)
    }
}

impl QualitySetting {
    pub fn custom(percent: u8) -> Self {
        Self::Custom(percent.clamp(MIN_CUSTOM_QUALITY, MAX_CUSTOM_QUALITY))
    }

    #[allow(dead_code)]
    pub const fn preset(self) -> Option<QualityPreset> {
        match self {
            Self::Preset(preset) => Some(preset),
            Self::Custom(_) => None,
        }
    }

    #[allow(dead_code)]
    pub const fn custom_percent(self) -> Option<u8> {
        match self {
            Self::Preset(_) => None,
            Self::Custom(percent) => Some(percent),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ImageScalePreset {
    #[default]
    Original,
    P75,
    P50,
    P25,
}

pub const IMAGE_SCALE_PRESETS: &[ImageScalePreset] = &[
    ImageScalePreset::Original,
    ImageScalePreset::P75,
    ImageScalePreset::P50,
    ImageScalePreset::P25,
];

impl ImageScalePreset {
    pub const fn percent(self) -> Option<u8> {
        match self {
            Self::Original => None,
            Self::P75 => Some(75),
            Self::P50 => Some(50),
            Self::P25 => Some(25),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoResolutionPreset {
    #[default]
    Original,
    P1080,
    P720,
    P480,
}

pub const VIDEO_RESOLUTION_PRESETS: &[VideoResolutionPreset] = &[
    VideoResolutionPreset::Original,
    VideoResolutionPreset::P1080,
    VideoResolutionPreset::P720,
    VideoResolutionPreset::P480,
];

impl VideoResolutionPreset {
    pub const fn max_short_edge(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GifWidthPreset {
    #[default]
    Auto,
    W720,
    W480,
    W360,
}

pub const GIF_WIDTH_PRESETS: &[GifWidthPreset] = &[
    GifWidthPreset::Auto,
    GifWidthPreset::W720,
    GifWidthPreset::W480,
    GifWidthPreset::W360,
];

impl GifWidthPreset {
    pub const fn max_width(self) -> Option<u32> {
        match self {
            Self::Auto => None,
            Self::W720 => Some(720),
            Self::W480 => Some(480),
            Self::W360 => Some(360),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeControlKind {
    ImageScale,
    VideoResolution,
    GifWidth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedGifParams {
    pub max_width: u32,
    pub fps: u8,
    pub max_colors: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConversionOptions {
    pub quality: QualitySetting,
    pub image_scale: ImageScalePreset,
    pub video_resolution: VideoResolutionPreset,
    pub gif_width: GifWidthPreset,
    pub output_dir: Option<PathBuf>,
}

fn custom_quality_t(percent: u8) -> f64 {
    f64::from(percent.clamp(MIN_CUSTOM_QUALITY, MAX_CUSTOM_QUALITY) - MIN_CUSTOM_QUALITY)
        / f64::from(MAX_CUSTOM_QUALITY - MIN_CUSTOM_QUALITY)
}

fn snap_bitrate(ladder: &[u16], t: f64) -> u16 {
    debug_assert!(!ladder.is_empty());
    let max_index = ladder.len() - 1;
    let index = ((t * max_index as f64).round() as usize).min(max_index);
    ladder[index]
}

pub fn resolve_gif_params(quality: QualitySetting, gif_width: GifWidthPreset) -> ResolvedGifParams {
    let (auto_width, fps, max_colors) = match quality {
        QualitySetting::Preset(QualityPreset::High) => (720, 15, 256),
        QualitySetting::Preset(QualityPreset::Standard) => (480, 12, 192),
        QualitySetting::Preset(QualityPreset::Compact) => (360, 8, 128),
        QualitySetting::Custom(percent) => {
            let t = custom_quality_t(percent);
            let fps = (6.0 + 14.0 * t).round() as u8;
            let max_colors = (64.0 + 192.0 * t).round() as u16;
            let auto_w = (((320.0 + 400.0 * t) / 16.0).round() as u32) * 16;
            (auto_w, fps, max_colors)
        }
    };
    let max_width = gif_width.max_width().unwrap_or(auto_width);
    ResolvedGifParams {
        max_width,
        fps,
        max_colors,
    }
}

pub fn resolve_video_params(format: OutputFormat, quality: QualitySetting) -> Option<(u8, u16)> {
    const H264_AUDIO_LADDER: &[u16] = &[96, 128, 160, 192, 256, 320];
    const WEBM_AUDIO_LADDER: &[u16] = &[64, 96, 128, 160, 192, 256];

    match format {
        OutputFormat::Mp4 | OutputFormat::Mov | OutputFormat::Mkv => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => (18, 192),
            QualitySetting::Preset(QualityPreset::Standard) => (23, 128),
            QualitySetting::Preset(QualityPreset::Compact) => (28, 96),
            QualitySetting::Custom(percent) => {
                let t = custom_quality_t(percent);
                let crf = (34.0 - 20.0 * t).round() as u8;
                let audio_kbps = snap_bitrate(H264_AUDIO_LADDER, t);
                (crf, audio_kbps)
            }
        }),
        OutputFormat::Webm => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => (26, 160),
            QualitySetting::Preset(QualityPreset::Standard) => (32, 128),
            QualitySetting::Preset(QualityPreset::Compact) => (38, 96),
            QualitySetting::Custom(percent) => {
                let t = custom_quality_t(percent);
                let crf = (44.0 - 24.0 * t).round() as u8;
                let audio_kbps = snap_bitrate(WEBM_AUDIO_LADDER, t);
                (crf, audio_kbps)
            }
        }),
        OutputFormat::Avi => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => (3, 192),
            QualitySetting::Preset(QualityPreset::Standard) => (5, 128),
            QualitySetting::Preset(QualityPreset::Compact) => (8, 96),
            QualitySetting::Custom(percent) => {
                let t = custom_quality_t(percent);
                let qscale = (12.0 - 10.0 * t).round() as u8;
                let audio_kbps = snap_bitrate(H264_AUDIO_LADDER, t);
                (qscale, audio_kbps)
            }
        }),
        _ => None,
    }
}

pub fn resolve_image_quality(format: OutputFormat, quality: QualitySetting) -> Option<u8> {
    match format {
        OutputFormat::Jpg => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => 2,
            QualitySetting::Preset(QualityPreset::Standard) => 5,
            QualitySetting::Preset(QualityPreset::Compact) => 10,
            QualitySetting::Custom(percent) => {
                let t = custom_quality_t(percent);
                (18.0 - 16.0 * t).round() as u8
            }
        }),
        OutputFormat::Webp => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => 90,
            QualitySetting::Preset(QualityPreset::Standard) => 75,
            QualitySetting::Preset(QualityPreset::Compact) => 55,
            QualitySetting::Custom(percent) => {
                percent.clamp(MIN_CUSTOM_QUALITY, MAX_CUSTOM_QUALITY)
            }
        }),
        _ => None,
    }
}

pub fn resolve_audio_quality(format: OutputFormat, quality: QualitySetting) -> Option<u16> {
    const MP3_LADDER: &[u16] = &[64, 96, 128, 160, 192, 224, 256, 320];
    const M4A_LADDER: &[u16] = &[64, 96, 128, 160, 192, 256, 320];
    const OPUS_LADDER: &[u16] = &[48, 64, 96, 128, 160, 192, 256];

    match format {
        OutputFormat::Mp3 => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => 320,
            QualitySetting::Preset(QualityPreset::Standard) => 192,
            QualitySetting::Preset(QualityPreset::Compact) => 128,
            QualitySetting::Custom(percent) => snap_bitrate(MP3_LADDER, custom_quality_t(percent)),
        }),
        OutputFormat::M4a => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => 256,
            QualitySetting::Preset(QualityPreset::Standard) => 192,
            QualitySetting::Preset(QualityPreset::Compact) => 128,
            QualitySetting::Custom(percent) => snap_bitrate(M4A_LADDER, custom_quality_t(percent)),
        }),
        OutputFormat::Ogg => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => 7,
            QualitySetting::Preset(QualityPreset::Standard) => 5,
            QualitySetting::Preset(QualityPreset::Compact) => 3,
            QualitySetting::Custom(percent) => {
                (1.0 + 8.0 * custom_quality_t(percent)).round() as u16
            }
        }),
        OutputFormat::Opus => Some(match quality {
            QualitySetting::Preset(QualityPreset::High) => 192,
            QualitySetting::Preset(QualityPreset::Standard) => 128,
            QualitySetting::Preset(QualityPreset::Compact) => 96,
            QualitySetting::Custom(percent) => snap_bitrate(OPUS_LADDER, custom_quality_t(percent)),
        }),
        _ => None,
    }
}

static TEMPORARY_FILE_COUNTER: AtomicU64 = AtomicU64::new(1);

fn push_args(args: &mut Vec<String>, items: &[&str]) {
    args.extend(items.iter().map(|item| (*item).to_owned()));
}

impl OutputFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Gif => "gif",
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Mov => "mov",
            Self::Avi => "avi",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::M4a => "m4a",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Jpg => "JPG",
            Self::Png => "PNG",
            Self::Webp => "WEBP",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Gif => "GIF",
            Self::Mp4 => "MP4",
            Self::Mkv => "MKV",
            Self::Webm => "WEBM",
            Self::Mov => "MOV",
            Self::Avi => "AVI",
            Self::Mp3 => "MP3",
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::M4a => "M4A",
            Self::Ogg => "OGG",
            Self::Opus => "OPUS",
        }
    }

    pub const fn kind(self) -> MediaKind {
        match self {
            Self::Jpg | Self::Png | Self::Webp | Self::Bmp | Self::Tiff | Self::Gif => {
                MediaKind::Image
            }
            Self::Mp4 | Self::Mkv | Self::Webm | Self::Mov | Self::Avi => MediaKind::Video,
            Self::Mp3 | Self::Wav | Self::Flac | Self::M4a | Self::Ogg | Self::Opus => {
                MediaKind::Audio
            }
        }
    }

    pub const fn is_animated_gif(self, input_kind: MediaKind) -> bool {
        matches!((input_kind, self), (MediaKind::Video, Self::Gif))
    }

    pub const fn supports_quality(self, input_kind: MediaKind) -> bool {
        match self {
            Self::Jpg
            | Self::Webp
            | Self::Mp4
            | Self::Mkv
            | Self::Webm
            | Self::Mov
            | Self::Avi
            | Self::Mp3
            | Self::M4a
            | Self::Ogg
            | Self::Opus => true,
            Self::Gif => self.is_animated_gif(input_kind),
            Self::Png | Self::Bmp | Self::Tiff | Self::Wav | Self::Flac => false,
        }
    }

    pub const fn size_control_kind(self, input_kind: MediaKind) -> Option<SizeControlKind> {
        if self.is_animated_gif(input_kind) {
            return Some(SizeControlKind::GifWidth);
        }
        match self.kind() {
            MediaKind::Image => Some(SizeControlKind::ImageScale),
            MediaKind::Video => Some(SizeControlKind::VideoResolution),
            MediaKind::Audio => None,
        }
    }

    pub const fn tracks_duration_progress(self, input_kind: MediaKind) -> bool {
        !matches!(input_kind, MediaKind::Image)
    }

    pub fn ffmpeg_args(self, input_kind: MediaKind, options: &ConversionOptions) -> Vec<String> {
        let mut args = Vec::new();

        if self.is_animated_gif(input_kind) {
            let ResolvedGifParams {
                max_width,
                fps,
                max_colors,
            } = resolve_gif_params(options.quality, options.gif_width);
            let filtergraph = format!(
                "fps={fps},scale='min({max_width},iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors={max_colors}[p];[s1][p]paletteuse"
            );

            push_args(&mut args, &["-map", "0:v:0", "-an", "-vf"]);
            args.push(filtergraph);
            push_args(&mut args, &["-c:v", "gif", "-loop", "0"]);
            return args;
        }

        match self.kind() {
            MediaKind::Image => {
                push_args(&mut args, &["-map", "0:v:0", "-frames:v", "1", "-an"]);
                if let Some(percent) = options.image_scale.percent() {
                    let factor = match percent {
                        75 => "0.75",
                        50 => "0.5",
                        25 => "0.25",
                        other => unreachable!("unsupported image scale percent: {other}"),
                    };
                    args.push("-vf".to_owned());
                    args.push(format!(
                        "scale='max(1,round(iw*{factor}))':'max(1,round(ih*{factor}))':flags=lanczos"
                    ));
                }
            }
            MediaKind::Video => {
                push_args(&mut args, &["-map", "0:v:0", "-map", "0:a?"]);
                if let Some(s) = options.video_resolution.max_short_edge() {
                    args.push("-vf".to_owned());
                    args.push(format!(
                        "scale=w='if(gte(iw,ih),max(2,trunc(iw*min(ih,{s})/ih/2)*2),max(2,trunc(min(iw,{s})/2)*2))':h='if(gte(iw,ih),max(2,trunc(min(ih,{s})/2)*2),max(2,trunc(ih*min(iw,{s})/iw/2)*2))':flags=lanczos"
                    ));
                }
            }
            MediaKind::Audio => {
                push_args(&mut args, &["-vn", "-map", "0:a:0"]);
            }
        }

        match self {
            Self::Jpg => {
                let qscale = resolve_image_quality(self, options.quality)
                    .expect("JPG resolves image quality")
                    .to_string();
                push_args(&mut args, &["-c:v", "mjpeg", "-q:v", &qscale]);
            }
            Self::Png => push_args(&mut args, &["-c:v", "png"]),
            Self::Webp => {
                let quality = resolve_image_quality(self, options.quality)
                    .expect("WebP resolves image quality")
                    .to_string();
                push_args(&mut args, &["-c:v", "libwebp", "-quality", &quality]);
            }
            Self::Bmp => push_args(&mut args, &["-c:v", "bmp"]),
            Self::Tiff => push_args(&mut args, &["-c:v", "tiff"]),
            Self::Gif => push_args(&mut args, &["-c:v", "gif"]),
            Self::Mp4 | Self::Mov | Self::Mkv | Self::Webm | Self::Avi => {
                args.extend(video_encoder_args_with_setting(self, options.quality, true));
            }
            Self::Mp3 => {
                let bitrate = resolve_audio_quality(self, options.quality)
                    .expect("MP3 resolves audio quality");
                let bitrate_arg = format!("{bitrate}k");
                push_args(&mut args, &["-c:a", "libmp3lame", "-b:a", &bitrate_arg]);
            }
            Self::Wav => push_args(&mut args, &["-c:a", "pcm_s16le"]),
            Self::Flac => push_args(&mut args, &["-c:a", "flac"]),
            Self::M4a => {
                let bitrate = resolve_audio_quality(self, options.quality)
                    .expect("M4A resolves audio quality");
                let bitrate_arg = format!("{bitrate}k");
                push_args(&mut args, &["-c:a", "aac", "-b:a", &bitrate_arg]);
            }
            Self::Ogg => {
                let qscale = resolve_audio_quality(self, options.quality)
                    .expect("OGG resolves audio quality")
                    .to_string();
                push_args(&mut args, &["-c:a", "libvorbis", "-q:a", &qscale]);
            }
            Self::Opus => {
                let bitrate = resolve_audio_quality(self, options.quality)
                    .expect("OPUS resolves audio quality");
                let bitrate_arg = format!("{bitrate}k");
                push_args(&mut args, &["-c:a", "libopus", "-b:a", &bitrate_arg]);
            }
        }

        args
    }
}

pub(crate) fn video_encoder_args(
    format: OutputFormat,
    quality: QualityPreset,
    include_audio: bool,
) -> Vec<String> {
    video_encoder_args_with_setting(format, QualitySetting::Preset(quality), include_audio)
}

fn video_encoder_args_with_setting(
    format: OutputFormat,
    quality: QualitySetting,
    include_audio: bool,
) -> Vec<String> {
    let Some((video_param, audio_kbps)) = resolve_video_params(format, quality) else {
        return Vec::new();
    };
    let video_param = video_param.to_string();
    let audio_bitrate = format!("{audio_kbps}k");

    let mut args = Vec::new();
    match format {
        OutputFormat::Mp4 | OutputFormat::Mov => {
            push_args(
                &mut args,
                &[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    &video_param,
                    "-pix_fmt",
                    "yuv420p",
                ],
            );
            if include_audio {
                push_args(&mut args, &["-c:a", "aac", "-b:a", &audio_bitrate]);
            } else {
                push_args(&mut args, &["-an"]);
            }
            push_args(&mut args, &["-movflags", "+faststart"]);
        }
        OutputFormat::Mkv => {
            push_args(
                &mut args,
                &[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    &video_param,
                ],
            );
            if include_audio {
                push_args(&mut args, &["-c:a", "aac", "-b:a", &audio_bitrate]);
            } else {
                push_args(&mut args, &["-an"]);
            }
        }
        OutputFormat::Webm => {
            push_args(
                &mut args,
                &["-c:v", "libvpx-vp9", "-crf", &video_param, "-b:v", "0"],
            );
            if include_audio {
                push_args(&mut args, &["-c:a", "libopus", "-b:a", &audio_bitrate]);
            } else {
                push_args(&mut args, &["-an"]);
            }
        }
        OutputFormat::Avi => {
            push_args(&mut args, &["-c:v", "mpeg4", "-q:v", &video_param]);
            if include_audio {
                push_args(&mut args, &["-c:a", "libmp3lame", "-b:a", &audio_bitrate]);
            } else {
                push_args(&mut args, &["-an"]);
            }
        }
        _ => {}
    }
    args
}

pub fn available_output_formats(input_kind: MediaKind) -> &'static [OutputFormat] {
    match input_kind {
        MediaKind::Image => IMAGE_FORMATS,
        MediaKind::Video => VIDEO_OUTPUT_FORMATS,
        MediaKind::Audio => AUDIO_FORMATS,
    }
}

pub fn detect_video_format(path: &Path) -> Option<OutputFormat> {
    if !path.is_file() {
        return None;
    }

    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "mp4" => Some(OutputFormat::Mp4),
        "mkv" => Some(OutputFormat::Mkv),
        "webm" => Some(OutputFormat::Webm),
        "mov" => Some(OutputFormat::Mov),
        "avi" => Some(OutputFormat::Avi),
        _ => None,
    }
}

pub fn detect_media_kind(path: &Path) -> Option<MediaKind> {
    if !path.is_file() {
        return None;
    }

    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "tif" | "tiff" | "gif" => Some(MediaKind::Image),
        "mp4" | "mkv" | "webm" | "mov" | "avi" => Some(MediaKind::Video),
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" => Some(MediaKind::Audio),
        _ => None,
    }
}

fn resolve_output_dir<'a>(input: &'a Path, output_dir: Option<&'a Path>) -> Result<&'a Path> {
    match output_dir {
        Some(directory) => Ok(directory),
        None => input.parent().context("input path has no parent directory"),
    }
}

pub fn output_path_with_suffix(
    input: &Path,
    format: OutputFormat,
    output_dir: Option<&Path>,
    suffix_tag: &str,
) -> Result<PathBuf> {
    let parent = resolve_output_dir(input, output_dir)?;
    let stem = input
        .file_stem()
        .context("input path has no file name stem")?;

    for suffix in 1_u64.. {
        let mut file_name = OsString::from(stem);
        if suffix == 1 {
            file_name.push(format!("_{suffix_tag}.{}", format.extension()));
        } else {
            file_name.push(format!("_{suffix_tag}_{suffix}.{}", format.extension()));
        }

        let candidate = parent.join(file_name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }

    bail!("exhausted output file name space")
}

#[allow(dead_code)]
pub fn output_path(
    input: &Path,
    format: OutputFormat,
    output_dir: Option<&Path>,
) -> Result<PathBuf> {
    output_path_with_suffix(input, format, output_dir, "converted")
}

pub fn temporary_output_path(
    input: &Path,
    format: OutputFormat,
    output_dir: Option<&Path>,
) -> Result<PathBuf> {
    let parent = resolve_output_dir(input, output_dir)?;
    let stem = input
        .file_stem()
        .context("input path has no file name stem")?;
    let process_id = std::process::id();

    loop {
        let counter = TEMPORARY_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut file_name = OsString::from(".");
        file_name.push(stem);
        file_name.push(format!(
            ".forma-part-{process_id}-{counter}.{}",
            format.extension()
        ));

        let candidate = parent.join(file_name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
}

pub(crate) fn publish_output_with_suffix(
    temporary_path: &Path,
    input: &Path,
    format: OutputFormat,
    output_dir: Option<&Path>,
    suffix_tag: &str,
) -> Result<PathBuf> {
    loop {
        let candidate = output_path_with_suffix(input, format, output_dir, suffix_tag)?;
        match rename_without_replacement(temporary_path, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(_error) if candidate.exists() => continue,
            Err(error) => {
                return Err(error).with_context(|| {
                    format!(
                        "failed to publish {suffix_tag} output from {} to {}",
                        temporary_path.display(),
                        candidate.display()
                    )
                });
            }
        }
    }
}

#[allow(dead_code)]
pub(crate) fn publish_output(
    temporary_path: &Path,
    input: &Path,
    format: OutputFormat,
    output_dir: Option<&Path>,
) -> Result<PathBuf> {
    publish_output_with_suffix(temporary_path, input, format, output_dir, "converted")
}

#[cfg(windows)]
fn rename_without_replacement(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            existing_file_name: *const u16,
            new_file_name: *const u16,
            flags: u32,
        ) -> i32;
    }

    let source = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();

    // No MOVEFILE_REPLACE_EXISTING flag: publishing fails atomically if another
    // process already claimed the candidate name.
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn rename_without_replacement(source: &Path, destination: &Path) -> io::Result<()> {
    std::fs::hard_link(source, destination)?;
    std::fs::remove_file(source)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
        thread,
    };

    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let counter = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "forma-formats-test-{}-{counter}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn create_file(directory: &Path, name: &str, contents: &[u8]) -> PathBuf {
        let path = directory.join(name);
        fs::write(&path, contents).expect("write test file");
        path
    }

    fn string_vec(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn detects_supported_extensions_case_insensitively() {
        let directory = TestDirectory::new();
        for extension in ["JPG", "jPeG", "PNG", "WEBP", "BMP", "TIF", "TIFF", "GIF"] {
            let path = create_file(directory.path(), &format!("image.{extension}"), b"image");
            assert_eq!(detect_media_kind(&path), Some(MediaKind::Image));
        }
        for extension in ["MP4", "mKv", "WEBM", "MOV", "AVI"] {
            let path = create_file(directory.path(), &format!("video.{extension}"), b"video");
            assert_eq!(detect_media_kind(&path), Some(MediaKind::Video));
        }
        for extension in ["MP3", "wAv", "FLAC", "M4A", "aAc", "OGG", "OPUS"] {
            let path = create_file(directory.path(), &format!("audio.{extension}"), b"audio");
            assert_eq!(detect_media_kind(&path), Some(MediaKind::Audio));
        }

        for extension in SUPPORTED_EXTENSIONS {
            let path = create_file(
                directory.path(),
                &format!("supported.{extension}"),
                b"payload",
            );
            assert!(
                detect_media_kind(&path).is_some(),
                "expected {extension} to be detected"
            );
        }
    }

    #[test]
    fn rejects_directories_missing_extensions_and_unsupported_extensions() {
        let directory = TestDirectory::new();
        let no_extension = create_file(directory.path(), "media", b"media");
        let unsupported = create_file(directory.path(), "media.txt", b"media");

        assert_eq!(detect_media_kind(directory.path()), None);
        assert_eq!(detect_media_kind(&no_extension), None);
        assert_eq!(detect_media_kind(&unsupported), None);
    }

    #[test]
    fn available_output_formats_match_expected_cross_kind_lists() {
        assert_eq!(available_output_formats(MediaKind::Image), IMAGE_FORMATS);
        assert_eq!(
            available_output_formats(MediaKind::Video),
            VIDEO_OUTPUT_FORMATS
        );
        assert_eq!(available_output_formats(MediaKind::Audio), AUDIO_FORMATS);

        assert_eq!(VIDEO_FORMATS.len(), 5);
        assert_eq!(AUDIO_FORMATS.len(), 6);
        assert_eq!(
            VIDEO_OUTPUT_FORMATS.len(),
            VIDEO_FORMATS.len() + 1 + AUDIO_FORMATS.len()
        );
        assert!(VIDEO_OUTPUT_FORMATS.contains(&OutputFormat::Gif));
        for format in VIDEO_FORMATS {
            assert!(VIDEO_OUTPUT_FORMATS.contains(format));
            assert_eq!(format.kind(), MediaKind::Video);
        }
        for format in AUDIO_FORMATS {
            assert!(VIDEO_OUTPUT_FORMATS.contains(format));
            assert_eq!(format.kind(), MediaKind::Audio);
        }
    }

    #[test]
    fn preset_defaults_match_contract() {
        assert_eq!(QualityPreset::default(), QualityPreset::Standard);
        assert_eq!(
            QualitySetting::default(),
            QualitySetting::Preset(QualityPreset::Standard)
        );
        assert_eq!(ImageScalePreset::default(), ImageScalePreset::Original);
        assert_eq!(
            VideoResolutionPreset::default(),
            VideoResolutionPreset::Original
        );
        assert_eq!(GifWidthPreset::default(), GifWidthPreset::Auto);
        assert_eq!(
            ConversionOptions::default(),
            ConversionOptions {
                quality: QualitySetting::Preset(QualityPreset::Standard),
                image_scale: ImageScalePreset::Original,
                video_resolution: VideoResolutionPreset::Original,
                gif_width: GifWidthPreset::Auto,
                output_dir: None,
            }
        );

        assert_eq!(
            QUALITY_PRESETS,
            &[
                QualityPreset::High,
                QualityPreset::Standard,
                QualityPreset::Compact
            ]
        );
        assert_eq!(
            IMAGE_SCALE_PRESETS,
            &[
                ImageScalePreset::Original,
                ImageScalePreset::P75,
                ImageScalePreset::P50,
                ImageScalePreset::P25,
            ]
        );
        assert_eq!(
            VIDEO_RESOLUTION_PRESETS,
            &[
                VideoResolutionPreset::Original,
                VideoResolutionPreset::P1080,
                VideoResolutionPreset::P720,
                VideoResolutionPreset::P480,
            ]
        );
        assert_eq!(
            GIF_WIDTH_PRESETS,
            &[
                GifWidthPreset::Auto,
                GifWidthPreset::W720,
                GifWidthPreset::W480,
                GifWidthPreset::W360,
            ]
        );
    }

    #[test]
    fn capability_helpers_reflect_format_and_input_kind() {
        assert!(OutputFormat::Gif.is_animated_gif(MediaKind::Video));
        assert!(!OutputFormat::Gif.is_animated_gif(MediaKind::Image));
        assert!(!OutputFormat::Gif.is_animated_gif(MediaKind::Audio));
        assert!(!OutputFormat::Mp4.is_animated_gif(MediaKind::Video));

        for format in [OutputFormat::Jpg, OutputFormat::Webp] {
            assert!(format.supports_quality(MediaKind::Image));
        }
        for format in [
            OutputFormat::Png,
            OutputFormat::Bmp,
            OutputFormat::Tiff,
            OutputFormat::Gif,
        ] {
            assert!(!format.supports_quality(MediaKind::Image));
        }
        assert!(OutputFormat::Gif.supports_quality(MediaKind::Video));
        for format in VIDEO_FORMATS {
            assert!(format.supports_quality(MediaKind::Video));
        }
        for format in [
            OutputFormat::Mp3,
            OutputFormat::M4a,
            OutputFormat::Ogg,
            OutputFormat::Opus,
        ] {
            assert!(format.supports_quality(MediaKind::Audio));
            assert!(format.supports_quality(MediaKind::Video));
        }
        for format in [OutputFormat::Wav, OutputFormat::Flac] {
            assert!(!format.supports_quality(MediaKind::Audio));
            assert!(!format.supports_quality(MediaKind::Video));
        }

        for format in IMAGE_FORMATS {
            assert!(!format.tracks_duration_progress(MediaKind::Image));
        }
        for format in VIDEO_OUTPUT_FORMATS {
            assert!(format.tracks_duration_progress(MediaKind::Video));
        }
        for format in AUDIO_FORMATS {
            assert!(format.tracks_duration_progress(MediaKind::Audio));
        }
    }

    #[test]
    fn creates_converted_output_name() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        assert_eq!(
            output_path(&input, OutputFormat::Png, None).expect("output path"),
            directory.path().join("photo_converted.png")
        );
    }

    #[test]
    fn preserves_dots_in_stem_when_generating_output_name() {
        let directory = TestDirectory::new();
        let input = directory.path().join("clip.v1.mp4");
        assert_eq!(
            output_path(&input, OutputFormat::Mp3, None).expect("output path"),
            directory.path().join("clip.v1_converted.mp3")
        );

        create_file(directory.path(), "clip.v1_converted.mp3", b"existing");
        assert_eq!(
            output_path(&input, OutputFormat::Mp3, None).expect("second output path"),
            directory.path().join("clip.v1_converted_2.mp3")
        );
    }

    #[test]
    fn increments_output_suffix_when_name_exists() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        create_file(directory.path(), "photo_converted.png", b"existing");

        assert_eq!(
            output_path(&input, OutputFormat::Png, None).expect("output path"),
            directory.path().join("photo_converted_2.png")
        );
    }

    #[test]
    fn custom_output_dir_places_temporary_and_final_outputs_in_target_dir() {
        let source_dir = TestDirectory::new();
        let output_dir = TestDirectory::new();
        let input = create_file(source_dir.path(), "song.wav", b"wav");

        // An existing file in the source directory should not affect naming in output_dir.
        create_file(source_dir.path(), "song_converted.mp3", b"source-existing");

        assert_eq!(
            output_path(&input, OutputFormat::Mp3, Some(output_dir.path()))
                .expect("custom output path"),
            output_dir.path().join("song_converted.mp3")
        );

        let temporary = temporary_output_path(&input, OutputFormat::Mp3, Some(output_dir.path()))
            .expect("custom temporary path");
        assert_eq!(temporary.parent(), Some(output_dir.path()));
        fs::write(&temporary, b"encoded-mp3").expect("write temp file");

        let published = publish_output(
            &temporary,
            &input,
            OutputFormat::Mp3,
            Some(output_dir.path()),
        )
        .expect("publish custom output");
        assert_eq!(published, output_dir.path().join("song_converted.mp3"));
        assert!(!temporary.exists());
        assert_eq!(
            fs::read(&published).expect("read published"),
            b"encoded-mp3"
        );

        assert_eq!(
            output_path(&input, OutputFormat::Mp3, Some(output_dir.path()))
                .expect("incremented custom output path"),
            output_dir.path().join("song_converted_2.mp3")
        );
    }

    #[test]
    fn concurrent_publishers_do_not_clobber_each_other() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        let first_temporary = create_file(directory.path(), ".first.part.png", b"first");
        let second_temporary = create_file(directory.path(), ".second.part.png", b"second");

        let first_input = input.clone();
        let first = thread::spawn(move || {
            publish_output(&first_temporary, &first_input, OutputFormat::Png, None)
                .expect("publish first output")
        });
        let second_input = input.clone();
        let second = thread::spawn(move || {
            publish_output(&second_temporary, &second_input, OutputFormat::Png, None)
                .expect("publish second output")
        });

        let first_output = first.join().expect("join first publisher");
        let second_output = second.join().expect("join second publisher");
        assert_ne!(first_output, second_output);
        assert!(
            !fs::read(&first_output)
                .expect("read first output")
                .is_empty()
        );
        assert!(
            !fs::read(&second_output)
                .expect("read second output")
                .is_empty()
        );
    }

    #[test]
    fn temporary_output_contains_process_counter_and_extension() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        let temporary =
            temporary_output_path(&input, OutputFormat::Webp, None).expect("temporary path");
        let name = temporary
            .file_name()
            .expect("temporary file name")
            .to_string_lossy();

        assert!(name.starts_with(".photo.forma-part-"));
        assert!(name.contains(&std::process::id().to_string()));
        assert_eq!(
            temporary.extension().and_then(|value| value.to_str()),
            Some("webp")
        );
    }

    #[test]
    fn output_formats_expose_standard_ffmpeg_arguments() {
        let defaults = ConversionOptions::default();
        let cases: &[(MediaKind, OutputFormat, &[&str])] = &[
            (
                MediaKind::Image,
                OutputFormat::Jpg,
                &[
                    "-map",
                    "0:v:0",
                    "-frames:v",
                    "1",
                    "-an",
                    "-c:v",
                    "mjpeg",
                    "-q:v",
                    "5",
                ],
            ),
            (
                MediaKind::Image,
                OutputFormat::Png,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "png"],
            ),
            (
                MediaKind::Image,
                OutputFormat::Webp,
                &[
                    "-map",
                    "0:v:0",
                    "-frames:v",
                    "1",
                    "-an",
                    "-c:v",
                    "libwebp",
                    "-quality",
                    "75",
                ],
            ),
            (
                MediaKind::Image,
                OutputFormat::Bmp,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "bmp"],
            ),
            (
                MediaKind::Image,
                OutputFormat::Tiff,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "tiff"],
            ),
            (
                MediaKind::Image,
                OutputFormat::Gif,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "gif"],
            ),
            (
                MediaKind::Video,
                OutputFormat::Mp4,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "23",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "128k",
                    "-movflags",
                    "+faststart",
                ],
            ),
            (
                MediaKind::Video,
                OutputFormat::Mkv,
                &[
                    "-map", "0:v:0", "-map", "0:a?", "-c:v", "libx264", "-preset", "veryfast",
                    "-crf", "23", "-c:a", "aac", "-b:a", "128k",
                ],
            ),
            (
                MediaKind::Video,
                OutputFormat::Webm,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "libvpx-vp9",
                    "-crf",
                    "32",
                    "-b:v",
                    "0",
                    "-c:a",
                    "libopus",
                    "-b:a",
                    "128k",
                ],
            ),
            (
                MediaKind::Video,
                OutputFormat::Mov,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "23",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "128k",
                    "-movflags",
                    "+faststart",
                ],
            ),
            (
                MediaKind::Video,
                OutputFormat::Avi,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "mpeg4",
                    "-q:v",
                    "5",
                    "-c:a",
                    "libmp3lame",
                    "-b:a",
                    "128k",
                ],
            ),
            (
                MediaKind::Video,
                OutputFormat::Gif,
                &[
                    "-map",
                    "0:v:0",
                    "-an",
                    "-vf",
                    "fps=12,scale='min(480,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=192[p];[s1][p]paletteuse",
                    "-c:v",
                    "gif",
                    "-loop",
                    "0",
                ],
            ),
            (
                MediaKind::Audio,
                OutputFormat::Mp3,
                &["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-b:a", "192k"],
            ),
            (
                MediaKind::Audio,
                OutputFormat::Wav,
                &["-vn", "-map", "0:a:0", "-c:a", "pcm_s16le"],
            ),
            (
                MediaKind::Audio,
                OutputFormat::Flac,
                &["-vn", "-map", "0:a:0", "-c:a", "flac"],
            ),
            (
                MediaKind::Audio,
                OutputFormat::M4a,
                &["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", "192k"],
            ),
            (
                MediaKind::Audio,
                OutputFormat::Ogg,
                &["-vn", "-map", "0:a:0", "-c:a", "libvorbis", "-q:a", "5"],
            ),
            (
                MediaKind::Audio,
                OutputFormat::Opus,
                &["-vn", "-map", "0:a:0", "-c:a", "libopus", "-b:a", "128k"],
            ),
        ];

        for (input_kind, format, expected) in cases {
            assert_eq!(
                format.ffmpeg_args(*input_kind, &defaults),
                string_vec(expected),
                "{input_kind:?} -> {} arguments",
                format.label()
            );
        }
    }

    #[test]
    fn ffmpeg_args_apply_quality_presets_and_couple_gif_dimensions() {
        let high = ConversionOptions {
            quality: QualitySetting::Preset(QualityPreset::High),
            ..ConversionOptions::default()
        };
        let standard = ConversionOptions {
            quality: QualitySetting::Preset(QualityPreset::Standard),
            ..ConversionOptions::default()
        };
        let compact = ConversionOptions {
            quality: QualitySetting::Preset(QualityPreset::Compact),
            ..ConversionOptions::default()
        };

        assert_eq!(
            OutputFormat::Jpg.ffmpeg_args(MediaKind::Image, &high),
            string_vec(&[
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-an",
                "-c:v",
                "mjpeg",
                "-q:v",
                "2",
            ])
        );
        assert_eq!(
            OutputFormat::Webp.ffmpeg_args(MediaKind::Image, &compact),
            string_vec(&[
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-an",
                "-c:v",
                "libwebp",
                "-quality",
                "55",
            ])
        );

        assert_eq!(
            OutputFormat::Gif.ffmpeg_args(MediaKind::Video, &high),
            string_vec(&[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=15,scale='min(720,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256[p];[s1][p]paletteuse",
                "-c:v",
                "gif",
                "-loop",
                "0",
            ])
        );
        assert_eq!(
            OutputFormat::Gif.ffmpeg_args(MediaKind::Video, &standard),
            string_vec(&[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=12,scale='min(480,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=192[p];[s1][p]paletteuse",
                "-c:v",
                "gif",
                "-loop",
                "0",
            ])
        );
        assert_eq!(
            OutputFormat::Gif.ffmpeg_args(MediaKind::Video, &compact),
            string_vec(&[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=8,scale='min(360,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse",
                "-c:v",
                "gif",
                "-loop",
                "0",
            ])
        );

        assert_eq!(
            OutputFormat::Mp4.ffmpeg_args(MediaKind::Video, &high),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "18",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-movflags",
                "+faststart",
            ])
        );
        assert_eq!(
            OutputFormat::Webm.ffmpeg_args(MediaKind::Video, &compact),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "38",
                "-b:v",
                "0",
                "-c:a",
                "libopus",
                "-b:a",
                "96k",
            ])
        );
        assert_eq!(
            OutputFormat::Avi.ffmpeg_args(MediaKind::Video, &high),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "mpeg4",
                "-q:v",
                "3",
                "-c:a",
                "libmp3lame",
                "-b:a",
                "192k",
            ])
        );
        assert_eq!(
            OutputFormat::Mkv.ffmpeg_args(MediaKind::Video, &compact),
            string_vec(&[
                "-map", "0:v:0", "-map", "0:a?", "-c:v", "libx264", "-preset", "veryfast", "-crf",
                "28", "-c:a", "aac", "-b:a", "96k",
            ])
        );

        for preset in QUALITY_PRESETS {
            let options = ConversionOptions {
                quality: QualitySetting::Preset(*preset),
                ..ConversionOptions::default()
            };
            for format in IMAGE_FORMATS {
                let args = format.ffmpeg_args(MediaKind::Image, &options);
                assert!(
                    !args.iter().any(|arg| arg == "-vf"),
                    "Image -> {} ({preset:?}) should omit -vf",
                    format.label()
                );
            }
            for format in VIDEO_FORMATS {
                let args = format.ffmpeg_args(MediaKind::Video, &options);
                assert!(
                    !args.iter().any(|arg| arg == "-vf"),
                    "Video -> {} ({preset:?}) should omit -vf",
                    format.label()
                );
            }
        }

        // Video -> Audio extraction uses audio quality presets without video filters.
        assert_eq!(
            OutputFormat::Mp3.ffmpeg_args(MediaKind::Video, &high),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-b:a", "320k"])
        );
        assert_eq!(
            OutputFormat::Mp3.ffmpeg_args(MediaKind::Audio, &compact),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-b:a", "128k"])
        );
        assert_eq!(
            OutputFormat::M4a.ffmpeg_args(MediaKind::Video, &high),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", "256k"])
        );
        assert_eq!(
            OutputFormat::M4a.ffmpeg_args(MediaKind::Audio, &compact),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", "128k"])
        );
        assert_eq!(
            OutputFormat::Ogg.ffmpeg_args(MediaKind::Audio, &high),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libvorbis", "-q:a", "7"])
        );
        assert_eq!(
            OutputFormat::Ogg.ffmpeg_args(MediaKind::Audio, &compact),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libvorbis", "-q:a", "3"])
        );
        assert_eq!(
            OutputFormat::Opus.ffmpeg_args(MediaKind::Audio, &high),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libopus", "-b:a", "192k"])
        );
        assert_eq!(
            OutputFormat::Opus.ffmpeg_args(MediaKind::Audio, &compact),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libopus", "-b:a", "96k"])
        );
        assert_eq!(
            OutputFormat::Flac.ffmpeg_args(MediaKind::Video, &compact),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "flac"])
        );
        assert_eq!(
            OutputFormat::Wav.ffmpeg_args(MediaKind::Video, &high),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "pcm_s16le"])
        );
    }

    #[test]
    fn detects_video_formats_case_insensitively_and_rejects_non_videos() {
        let directory = TestDirectory::new();
        let cases = [
            ("clip.MP4", Some(OutputFormat::Mp4)),
            ("clip.mKv", Some(OutputFormat::Mkv)),
            ("clip.WEBM", Some(OutputFormat::Webm)),
            ("clip.Mov", Some(OutputFormat::Mov)),
            ("clip.avi", Some(OutputFormat::Avi)),
            ("photo.jpg", None),
            ("song.mp3", None),
            ("notes.txt", None),
            ("noext", None),
        ];

        for (name, expected) in cases {
            let path = create_file(directory.path(), name, b"data");
            assert_eq!(detect_video_format(&path), expected, "file {name}");
        }

        assert_eq!(detect_video_format(directory.path()), None);
        assert_eq!(
            detect_video_format(&directory.path().join("missing.mp4")),
            None
        );

        for extension in VIDEO_EXTENSIONS {
            let path = create_file(directory.path(), &format!("ext.{extension}"), b"video");
            assert!(
                detect_video_format(&path).is_some(),
                "expected {extension} to detect as video format"
            );
        }
    }

    #[test]
    fn output_path_and_publish_support_edited_suffix() {
        let source_dir = TestDirectory::new();
        let output_dir = TestDirectory::new();
        let input = create_file(source_dir.path(), "clip.v1.mp4", b"video");

        assert_eq!(
            output_path_with_suffix(&input, OutputFormat::Mp4, None, "edited")
                .expect("edited output path"),
            source_dir.path().join("clip.v1_edited.mp4")
        );

        create_file(source_dir.path(), "clip.v1_edited.mp4", b"existing");
        assert_eq!(
            output_path_with_suffix(&input, OutputFormat::Mp4, None, "edited")
                .expect("second edited output path"),
            source_dir.path().join("clip.v1_edited_2.mp4")
        );

        let temporary = temporary_output_path(&input, OutputFormat::Mkv, Some(output_dir.path()))
            .expect("temp path");
        fs::write(&temporary, b"edited-mkv").expect("write temp");

        let published = publish_output_with_suffix(
            &temporary,
            &input,
            OutputFormat::Mkv,
            Some(output_dir.path()),
            "edited",
        )
        .expect("publish edited output");
        assert_eq!(published, output_dir.path().join("clip.v1_edited.mkv"));
        assert!(!temporary.exists());
        assert_eq!(fs::read(&published).expect("read published"), b"edited-mkv");

        assert_eq!(
            output_path_with_suffix(&input, OutputFormat::Mkv, Some(output_dir.path()), "edited")
                .expect("next edited output path"),
            output_dir.path().join("clip.v1_edited_2.mkv")
        );
    }

    #[test]
    fn video_encoder_args_toggle_audio_flags_cleanly() {
        assert_eq!(
            video_encoder_args(OutputFormat::Mp4, QualityPreset::Standard, true),
            string_vec(&[
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "23",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-movflags",
                "+faststart",
            ])
        );
        assert_eq!(
            video_encoder_args(OutputFormat::Mp4, QualityPreset::High, false),
            string_vec(&[
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "18",
                "-pix_fmt",
                "yuv420p",
                "-an",
                "-movflags",
                "+faststart",
            ])
        );
        assert_eq!(
            video_encoder_args(OutputFormat::Mov, QualityPreset::Compact, false),
            string_vec(&[
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "28",
                "-pix_fmt",
                "yuv420p",
                "-an",
                "-movflags",
                "+faststart",
            ])
        );
        assert_eq!(
            video_encoder_args(OutputFormat::Mkv, QualityPreset::Standard, false),
            string_vec(&[
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-an"
            ])
        );
        assert_eq!(
            video_encoder_args(OutputFormat::Webm, QualityPreset::High, false),
            string_vec(&["-c:v", "libvpx-vp9", "-crf", "26", "-b:v", "0", "-an"])
        );
        assert_eq!(
            video_encoder_args(OutputFormat::Avi, QualityPreset::Compact, false),
            string_vec(&["-c:v", "mpeg4", "-q:v", "8", "-an"])
        );

        for format in VIDEO_FORMATS {
            let muted = video_encoder_args(*format, QualityPreset::Standard, false);
            assert!(muted.iter().any(|arg| arg == "-an"), "{format:?}");
            assert!(!muted.iter().any(|arg| arg == "-c:a"), "{format:?}");
            assert!(!muted.iter().any(|arg| arg == "-b:a"), "{format:?}");
        }
    }

    #[test]
    fn quality_setting_clamps_custom_percent_and_exposes_accessors() {
        assert_eq!(MIN_CUSTOM_QUALITY, 10);
        assert_eq!(MAX_CUSTOM_QUALITY, 100);
        assert_eq!(DEFAULT_CUSTOM_QUALITY, 80);

        assert_eq!(QualitySetting::custom(0), QualitySetting::Custom(10));
        assert_eq!(QualitySetting::custom(9), QualitySetting::Custom(10));
        assert_eq!(QualitySetting::custom(10), QualitySetting::Custom(10));
        assert_eq!(QualitySetting::custom(80), QualitySetting::Custom(80));
        assert_eq!(QualitySetting::custom(100), QualitySetting::Custom(100));
        assert_eq!(QualitySetting::custom(255), QualitySetting::Custom(100));

        let preset = QualitySetting::Preset(QualityPreset::High);
        assert_eq!(preset.preset(), Some(QualityPreset::High));
        assert_eq!(preset.custom_percent(), None);

        let custom = QualitySetting::custom(75);
        assert_eq!(custom.preset(), None);
        assert_eq!(custom.custom_percent(), Some(75));
    }

    #[test]
    fn size_presets_and_visibility_matrix_match_contract() {
        assert_eq!(ImageScalePreset::Original.percent(), None);
        assert_eq!(ImageScalePreset::P75.percent(), Some(75));
        assert_eq!(ImageScalePreset::P50.percent(), Some(50));
        assert_eq!(ImageScalePreset::P25.percent(), Some(25));

        assert_eq!(VideoResolutionPreset::Original.max_short_edge(), None);
        assert_eq!(VideoResolutionPreset::P1080.max_short_edge(), Some(1080));
        assert_eq!(VideoResolutionPreset::P720.max_short_edge(), Some(720));
        assert_eq!(VideoResolutionPreset::P480.max_short_edge(), Some(480));

        assert_eq!(GifWidthPreset::Auto.max_width(), None);
        assert_eq!(GifWidthPreset::W720.max_width(), Some(720));
        assert_eq!(GifWidthPreset::W480.max_width(), Some(480));
        assert_eq!(GifWidthPreset::W360.max_width(), Some(360));

        for format in IMAGE_FORMATS {
            assert_eq!(
                format.size_control_kind(MediaKind::Image),
                Some(SizeControlKind::ImageScale),
                "Image -> {format:?}"
            );
        }
        for format in VIDEO_FORMATS {
            assert_eq!(
                format.size_control_kind(MediaKind::Video),
                Some(SizeControlKind::VideoResolution),
                "Video -> {format:?}"
            );
        }
        assert_eq!(
            OutputFormat::Gif.size_control_kind(MediaKind::Video),
            Some(SizeControlKind::GifWidth)
        );
        for format in AUDIO_FORMATS {
            assert_eq!(
                format.size_control_kind(MediaKind::Video),
                None,
                "Video -> {format:?}"
            );
            assert_eq!(
                format.size_control_kind(MediaKind::Audio),
                None,
                "Audio -> {format:?}"
            );
        }
    }

    #[test]
    fn parameter_resolvers_match_presets_and_monotonic_custom_curves() {
        assert_eq!(
            resolve_gif_params(
                QualitySetting::Preset(QualityPreset::High),
                GifWidthPreset::Auto
            ),
            ResolvedGifParams {
                max_width: 720,
                fps: 15,
                max_colors: 256,
            }
        );
        assert_eq!(
            resolve_gif_params(
                QualitySetting::Preset(QualityPreset::Standard),
                GifWidthPreset::Auto
            ),
            ResolvedGifParams {
                max_width: 480,
                fps: 12,
                max_colors: 192,
            }
        );
        assert_eq!(
            resolve_gif_params(
                QualitySetting::Preset(QualityPreset::Compact),
                GifWidthPreset::Auto
            ),
            ResolvedGifParams {
                max_width: 360,
                fps: 8,
                max_colors: 128,
            }
        );
        assert_eq!(
            resolve_gif_params(
                QualitySetting::Preset(QualityPreset::High),
                GifWidthPreset::W360
            ),
            ResolvedGifParams {
                max_width: 360,
                fps: 15,
                max_colors: 256,
            }
        );
        assert_eq!(
            resolve_gif_params(QualitySetting::Custom(10), GifWidthPreset::Auto),
            ResolvedGifParams {
                max_width: 320,
                fps: 6,
                max_colors: 64,
            }
        );
        assert_eq!(
            resolve_gif_params(QualitySetting::Custom(100), GifWidthPreset::Auto),
            ResolvedGifParams {
                max_width: 720,
                fps: 20,
                max_colors: 256,
            }
        );
        assert_eq!(
            resolve_gif_params(QualitySetting::Custom(80), GifWidthPreset::Auto),
            ResolvedGifParams {
                max_width: 624,
                fps: 17,
                max_colors: 213,
            }
        );
        assert_eq!(
            resolve_gif_params(QualitySetting::Custom(80), GifWidthPreset::W480),
            ResolvedGifParams {
                max_width: 480,
                fps: 17,
                max_colors: 213,
            }
        );

        assert_eq!(
            resolve_video_params(OutputFormat::Mp4, QualitySetting::Custom(10)),
            Some((34, 96))
        );
        assert_eq!(
            resolve_video_params(OutputFormat::Mp4, QualitySetting::Custom(100)),
            Some((14, 320))
        );
        assert_eq!(
            resolve_video_params(OutputFormat::Webm, QualitySetting::Custom(10)),
            Some((44, 64))
        );
        assert_eq!(
            resolve_video_params(OutputFormat::Webm, QualitySetting::Custom(100)),
            Some((20, 256))
        );
        assert_eq!(
            resolve_video_params(OutputFormat::Avi, QualitySetting::Custom(10)),
            Some((12, 96))
        );
        assert_eq!(
            resolve_video_params(OutputFormat::Avi, QualitySetting::Custom(100)),
            Some((2, 320))
        );
        assert_eq!(
            resolve_video_params(OutputFormat::Png, QualitySetting::Custom(80)),
            None
        );

        assert_eq!(
            resolve_image_quality(OutputFormat::Jpg, QualitySetting::Custom(10)),
            Some(18)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Jpg, QualitySetting::Custom(80)),
            Some(6)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Jpg, QualitySetting::Custom(100)),
            Some(2)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Webp, QualitySetting::Custom(10)),
            Some(10)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Webp, QualitySetting::Custom(82)),
            Some(82)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Webp, QualitySetting::Custom(100)),
            Some(100)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Webp, QualitySetting::Custom(3)),
            Some(10)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Webp, QualitySetting::Custom(250)),
            Some(100)
        );
        assert_eq!(
            resolve_image_quality(OutputFormat::Png, QualitySetting::Custom(80)),
            None
        );

        assert_eq!(
            resolve_audio_quality(OutputFormat::Mp3, QualitySetting::Custom(10)),
            Some(64)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::Mp3, QualitySetting::Custom(100)),
            Some(320)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::M4a, QualitySetting::Custom(10)),
            Some(64)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::M4a, QualitySetting::Custom(100)),
            Some(320)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::Ogg, QualitySetting::Custom(10)),
            Some(1)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::Ogg, QualitySetting::Custom(100)),
            Some(9)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::Opus, QualitySetting::Custom(10)),
            Some(48)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::Opus, QualitySetting::Custom(100)),
            Some(256)
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::Flac, QualitySetting::Custom(80)),
            None
        );
        assert_eq!(
            resolve_audio_quality(OutputFormat::Wav, QualitySetting::Custom(80)),
            None
        );

        // Out-of-range raw Custom values clamp identically to MIN/MAX bounds.
        assert_eq!(
            resolve_gif_params(QualitySetting::Custom(0), GifWidthPreset::Auto),
            resolve_gif_params(QualitySetting::Custom(10), GifWidthPreset::Auto)
        );
        assert_eq!(
            resolve_gif_params(QualitySetting::Custom(255), GifWidthPreset::Auto),
            resolve_gif_params(QualitySetting::Custom(100), GifWidthPreset::Auto)
        );

        // Monotonicity across 10..=100 for every resolver.
        let mut prev_gif = resolve_gif_params(QualitySetting::Custom(10), GifWidthPreset::Auto);
        let mut prev_mp4 = resolve_video_params(OutputFormat::Mp4, QualitySetting::Custom(10))
            .expect("mp4 params");
        let mut prev_webm = resolve_video_params(OutputFormat::Webm, QualitySetting::Custom(10))
            .expect("webm params");
        let mut prev_avi = resolve_video_params(OutputFormat::Avi, QualitySetting::Custom(10))
            .expect("avi params");
        let mut prev_jpg = resolve_image_quality(OutputFormat::Jpg, QualitySetting::Custom(10))
            .expect("jpg quality");
        let mut prev_webp = resolve_image_quality(OutputFormat::Webp, QualitySetting::Custom(10))
            .expect("webp quality");
        let mut prev_mp3 = resolve_audio_quality(OutputFormat::Mp3, QualitySetting::Custom(10))
            .expect("mp3 quality");
        let mut prev_m4a = resolve_audio_quality(OutputFormat::M4a, QualitySetting::Custom(10))
            .expect("m4a quality");
        let mut prev_ogg = resolve_audio_quality(OutputFormat::Ogg, QualitySetting::Custom(10))
            .expect("ogg quality");
        let mut prev_opus = resolve_audio_quality(OutputFormat::Opus, QualitySetting::Custom(10))
            .expect("opus quality");

        for percent in MIN_CUSTOM_QUALITY..=MAX_CUSTOM_QUALITY {
            let setting = QualitySetting::custom(percent);
            let gif = resolve_gif_params(setting, GifWidthPreset::Auto);
            assert!(gif.max_width >= prev_gif.max_width);
            assert!(gif.max_width.is_multiple_of(16));
            assert!(gif.fps >= prev_gif.fps);
            assert!(gif.max_colors >= prev_gif.max_colors);
            prev_gif = gif;

            let mp4 = resolve_video_params(OutputFormat::Mp4, setting).expect("mp4 params");
            assert!(mp4.0 <= prev_mp4.0);
            assert!(mp4.1 >= prev_mp4.1);
            prev_mp4 = mp4;

            let webm = resolve_video_params(OutputFormat::Webm, setting).expect("webm params");
            assert!(webm.0 <= prev_webm.0);
            assert!(webm.1 >= prev_webm.1);
            prev_webm = webm;

            let avi = resolve_video_params(OutputFormat::Avi, setting).expect("avi params");
            assert!(avi.0 <= prev_avi.0);
            assert!(avi.1 >= prev_avi.1);
            prev_avi = avi;

            let jpg = resolve_image_quality(OutputFormat::Jpg, setting).expect("jpg quality");
            assert!(jpg <= prev_jpg);
            prev_jpg = jpg;

            let webp = resolve_image_quality(OutputFormat::Webp, setting).expect("webp quality");
            assert!(webp >= prev_webp);
            prev_webp = webp;

            let mp3 = resolve_audio_quality(OutputFormat::Mp3, setting).expect("mp3 quality");
            assert!(mp3 >= prev_mp3);
            prev_mp3 = mp3;

            let m4a = resolve_audio_quality(OutputFormat::M4a, setting).expect("m4a quality");
            assert!(m4a >= prev_m4a);
            prev_m4a = m4a;

            let ogg = resolve_audio_quality(OutputFormat::Ogg, setting).expect("ogg quality");
            assert!(ogg >= prev_ogg);
            prev_ogg = ogg;

            let opus = resolve_audio_quality(OutputFormat::Opus, setting).expect("opus quality");
            assert!(opus >= prev_opus);
            prev_opus = opus;
        }
    }

    #[test]
    fn ffmpeg_args_apply_image_scale_and_video_short_edge_filters() {
        for (preset, factor) in [
            (ImageScalePreset::P75, "0.75"),
            (ImageScalePreset::P50, "0.5"),
            (ImageScalePreset::P25, "0.25"),
        ] {
            let options = ConversionOptions {
                image_scale: preset,
                video_resolution: VideoResolutionPreset::P480,
                gif_width: GifWidthPreset::W360,
                ..ConversionOptions::default()
            };
            let expected_vf = format!(
                "scale='max(1,round(iw*{factor}))':'max(1,round(ih*{factor}))':flags=lanczos"
            );
            for format in IMAGE_FORMATS {
                let args = format.ffmpeg_args(MediaKind::Image, &options);
                let vf_pos = args
                    .iter()
                    .position(|arg| arg == "-vf")
                    .expect("image scaling must add -vf");
                assert_eq!(args[vf_pos + 1], expected_vf, "Image -> {format:?}");
            }
        }

        for (preset, short_edge) in [
            (VideoResolutionPreset::P1080, 1080_u32),
            (VideoResolutionPreset::P720, 720_u32),
            (VideoResolutionPreset::P480, 480_u32),
        ] {
            let options = ConversionOptions {
                video_resolution: preset,
                image_scale: ImageScalePreset::P25,
                gif_width: GifWidthPreset::W360,
                ..ConversionOptions::default()
            };
            let expected_vf = format!(
                "scale=w='if(gte(iw,ih),max(2,trunc(iw*min(ih,{short_edge})/ih/2)*2),max(2,trunc(min(iw,{short_edge})/2)*2))':h='if(gte(iw,ih),max(2,trunc(min(ih,{short_edge})/2)*2),max(2,trunc(ih*min(iw,{short_edge})/iw/2)*2))':flags=lanczos"
            );
            for format in VIDEO_FORMATS {
                let args = format.ffmpeg_args(MediaKind::Video, &options);
                let vf_pos = args
                    .iter()
                    .position(|arg| arg == "-vf")
                    .expect("video resolution must add -vf");
                assert_eq!(args[vf_pos + 1], expected_vf, "Video -> {format:?}");
            }

            // Video -> Audio extraction ignores video_resolution and emits no -vf.
            for format in AUDIO_FORMATS {
                let args = format.ffmpeg_args(MediaKind::Video, &options);
                assert!(
                    !args.iter().any(|arg| arg == "-vf"),
                    "Video -> {format:?} should omit -vf"
                );
            }
        }
    }

    #[test]
    fn ffmpeg_args_apply_custom_quality_and_gif_width_override() {
        let custom_low = ConversionOptions {
            quality: QualitySetting::custom(10),
            ..ConversionOptions::default()
        };
        let custom_high = ConversionOptions {
            quality: QualitySetting::custom(100),
            gif_width: GifWidthPreset::W480,
            ..ConversionOptions::default()
        };

        assert_eq!(
            OutputFormat::Jpg.ffmpeg_args(MediaKind::Image, &custom_low),
            string_vec(&[
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-an",
                "-c:v",
                "mjpeg",
                "-q:v",
                "18",
            ])
        );
        assert_eq!(
            OutputFormat::Webp.ffmpeg_args(MediaKind::Image, &custom_high),
            string_vec(&[
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-an",
                "-c:v",
                "libwebp",
                "-quality",
                "100",
            ])
        );
        assert_eq!(
            OutputFormat::Mp4.ffmpeg_args(MediaKind::Video, &custom_low),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "34",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "96k",
                "-movflags",
                "+faststart",
            ])
        );
        assert_eq!(
            OutputFormat::Webm.ffmpeg_args(MediaKind::Video, &custom_high),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "20",
                "-b:v",
                "0",
                "-c:a",
                "libopus",
                "-b:a",
                "256k",
            ])
        );
        assert_eq!(
            OutputFormat::Avi.ffmpeg_args(MediaKind::Video, &custom_low),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "mpeg4",
                "-q:v",
                "12",
                "-c:a",
                "libmp3lame",
                "-b:a",
                "96k",
            ])
        );
        assert_eq!(
            OutputFormat::Gif.ffmpeg_args(MediaKind::Video, &custom_low),
            string_vec(&[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=6,scale='min(320,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=64[p];[s1][p]paletteuse",
                "-c:v",
                "gif",
                "-loop",
                "0",
            ])
        );
        assert_eq!(
            OutputFormat::Gif.ffmpeg_args(MediaKind::Video, &custom_high),
            string_vec(&[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=20,scale='min(480,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256[p];[s1][p]paletteuse",
                "-c:v",
                "gif",
                "-loop",
                "0",
            ])
        );
        assert_eq!(
            OutputFormat::Mp3.ffmpeg_args(MediaKind::Audio, &custom_low),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-b:a", "64k"])
        );
        assert_eq!(
            OutputFormat::M4a.ffmpeg_args(MediaKind::Audio, &custom_high),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", "320k"])
        );
        assert_eq!(
            OutputFormat::Ogg.ffmpeg_args(MediaKind::Audio, &custom_high),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libvorbis", "-q:a", "9"])
        );
        assert_eq!(
            OutputFormat::Opus.ffmpeg_args(MediaKind::Audio, &custom_low),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libopus", "-b:a", "48k"])
        );
    }
}
