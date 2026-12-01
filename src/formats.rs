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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ResolutionPreset {
    #[default]
    Original,
    P1080,
    P720,
    P480,
}

pub const RESOLUTION_PRESETS: &[ResolutionPreset] = &[
    ResolutionPreset::Original,
    ResolutionPreset::P1080,
    ResolutionPreset::P720,
    ResolutionPreset::P480,
];

impl ResolutionPreset {
    pub const fn max_width(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P1080 => Some(1920),
            Self::P720 => Some(1280),
            Self::P480 => Some(854),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConversionOptions {
    pub quality: QualityPreset,
    pub resolution: ResolutionPreset,
    pub output_dir: Option<PathBuf>,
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

    pub const fn supports_resolution(self, _input_kind: MediaKind) -> bool {
        !matches!(self.kind(), MediaKind::Audio)
    }

    pub const fn tracks_duration_progress(self, input_kind: MediaKind) -> bool {
        !matches!(input_kind, MediaKind::Image)
    }

    pub fn ffmpeg_args(self, input_kind: MediaKind, options: &ConversionOptions) -> Vec<String> {
        let mut args = Vec::new();

        if self.is_animated_gif(input_kind) {
            let (fps, max_colors) = match options.quality {
                QualityPreset::High => (15, 256),
                QualityPreset::Standard => (12, 192),
                QualityPreset::Compact => (8, 128),
            };
            let filtergraph = match options.resolution.max_width() {
                Some(max_width) => format!(
                    "fps={fps},scale='min({max_width},iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors={max_colors}[p];[s1][p]paletteuse"
                ),
                None => format!(
                    "fps={fps},split[s0][s1];[s0]palettegen=max_colors={max_colors}[p];[s1][p]paletteuse"
                ),
            };

            push_args(&mut args, &["-map", "0:v:0", "-an", "-vf"]);
            args.push(filtergraph);
            push_args(&mut args, &["-c:v", "gif", "-loop", "0"]);
            return args;
        }

        match self.kind() {
            MediaKind::Image => {
                push_args(&mut args, &["-map", "0:v:0", "-frames:v", "1", "-an"]);
                if let Some(max_width) = options.resolution.max_width() {
                    args.push("-vf".to_owned());
                    args.push(format!("scale='min({max_width},iw)':-1:flags=lanczos"));
                }
            }
            MediaKind::Video => {
                push_args(&mut args, &["-map", "0:v:0", "-map", "0:a?"]);
                if let Some(max_width) = options.resolution.max_width() {
                    args.push("-vf".to_owned());
                    args.push(format!(
                        "scale='trunc(min({max_width},iw)/2)*2':-2:flags=lanczos"
                    ));
                }
            }
            MediaKind::Audio => {
                push_args(&mut args, &["-vn", "-map", "0:a:0"]);
            }
        }

        match self {
            Self::Jpg => {
                let qscale = match options.quality {
                    QualityPreset::High => "2",
                    QualityPreset::Standard => "5",
                    QualityPreset::Compact => "10",
                };
                push_args(&mut args, &["-c:v", "mjpeg", "-q:v", qscale]);
            }
            Self::Png => push_args(&mut args, &["-c:v", "png"]),
            Self::Webp => {
                let quality = match options.quality {
                    QualityPreset::High => "90",
                    QualityPreset::Standard => "75",
                    QualityPreset::Compact => "55",
                };
                push_args(&mut args, &["-c:v", "libwebp", "-quality", quality]);
            }
            Self::Bmp => push_args(&mut args, &["-c:v", "bmp"]),
            Self::Tiff => push_args(&mut args, &["-c:v", "tiff"]),
            Self::Gif => push_args(&mut args, &["-c:v", "gif"]),
            Self::Mp4 | Self::Mov | Self::Mkv | Self::Webm | Self::Avi => {
                args.extend(video_encoder_args(self, options.quality, true));
            }
            Self::Mp3 => {
                let bitrate = match options.quality {
                    QualityPreset::High => "320k",
                    QualityPreset::Standard => "192k",
                    QualityPreset::Compact => "128k",
                };
                push_args(&mut args, &["-c:a", "libmp3lame", "-b:a", bitrate]);
            }
            Self::Wav => push_args(&mut args, &["-c:a", "pcm_s16le"]),
            Self::Flac => push_args(&mut args, &["-c:a", "flac"]),
            Self::M4a => {
                let bitrate = match options.quality {
                    QualityPreset::High => "256k",
                    QualityPreset::Standard => "192k",
                    QualityPreset::Compact => "128k",
                };
                push_args(&mut args, &["-c:a", "aac", "-b:a", bitrate]);
            }
            Self::Ogg => {
                let qscale = match options.quality {
                    QualityPreset::High => "7",
                    QualityPreset::Standard => "5",
                    QualityPreset::Compact => "3",
                };
                push_args(&mut args, &["-c:a", "libvorbis", "-q:a", qscale]);
            }
            Self::Opus => {
                let bitrate = match options.quality {
                    QualityPreset::High => "192k",
                    QualityPreset::Standard => "128k",
                    QualityPreset::Compact => "96k",
                };
                push_args(&mut args, &["-c:a", "libopus", "-b:a", bitrate]);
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
    let mut args = Vec::new();
    match format {
        OutputFormat::Mp4 | OutputFormat::Mov => {
            let (crf, audio_bitrate) = match quality {
                QualityPreset::High => ("18", "192k"),
                QualityPreset::Standard => ("23", "128k"),
                QualityPreset::Compact => ("28", "96k"),
            };
            push_args(
                &mut args,
                &[
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", crf, "-pix_fmt", "yuv420p",
                ],
            );
            if include_audio {
                push_args(&mut args, &["-c:a", "aac", "-b:a", audio_bitrate]);
            } else {
                push_args(&mut args, &["-an"]);
            }
            push_args(&mut args, &["-movflags", "+faststart"]);
        }
        OutputFormat::Mkv => {
            let (crf, audio_bitrate) = match quality {
                QualityPreset::High => ("18", "192k"),
                QualityPreset::Standard => ("23", "128k"),
                QualityPreset::Compact => ("28", "96k"),
            };
            push_args(
                &mut args,
                &["-c:v", "libx264", "-preset", "veryfast", "-crf", crf],
            );
            if include_audio {
                push_args(&mut args, &["-c:a", "aac", "-b:a", audio_bitrate]);
            } else {
                push_args(&mut args, &["-an"]);
            }
        }
        OutputFormat::Webm => {
            let (crf, audio_bitrate) = match quality {
                QualityPreset::High => ("26", "160k"),
                QualityPreset::Standard => ("32", "128k"),
                QualityPreset::Compact => ("38", "96k"),
            };
            push_args(&mut args, &["-c:v", "libvpx-vp9", "-crf", crf, "-b:v", "0"]);
            if include_audio {
                push_args(&mut args, &["-c:a", "libopus", "-b:a", audio_bitrate]);
            } else {
                push_args(&mut args, &["-an"]);
            }
        }
        OutputFormat::Avi => {
            let (qscale, audio_bitrate) = match quality {
                QualityPreset::High => ("3", "192k"),
                QualityPreset::Standard => ("5", "128k"),
                QualityPreset::Compact => ("8", "96k"),
            };
            push_args(&mut args, &["-c:v", "mpeg4", "-q:v", qscale]);
            if include_audio {
                push_args(&mut args, &["-c:a", "libmp3lame", "-b:a", audio_bitrate]);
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
    fn preset_defaults_and_resolution_widths_match_contract() {
        assert_eq!(QualityPreset::default(), QualityPreset::Standard);
        assert_eq!(ResolutionPreset::default(), ResolutionPreset::Original);
        assert_eq!(
            ConversionOptions::default(),
            ConversionOptions {
                quality: QualityPreset::Standard,
                resolution: ResolutionPreset::Original,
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
            RESOLUTION_PRESETS,
            &[
                ResolutionPreset::Original,
                ResolutionPreset::P1080,
                ResolutionPreset::P720,
                ResolutionPreset::P480,
            ]
        );

        assert_eq!(ResolutionPreset::Original.max_width(), None);
        assert_eq!(ResolutionPreset::P1080.max_width(), Some(1920));
        assert_eq!(ResolutionPreset::P720.max_width(), Some(1280));
        assert_eq!(ResolutionPreset::P480.max_width(), Some(854));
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
            assert!(format.supports_resolution(MediaKind::Image));
        }
        for format in VIDEO_FORMATS {
            assert!(format.supports_resolution(MediaKind::Video));
        }
        assert!(OutputFormat::Gif.supports_resolution(MediaKind::Video));
        for format in AUDIO_FORMATS {
            assert!(!format.supports_resolution(MediaKind::Audio));
            assert!(!format.supports_resolution(MediaKind::Video));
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
                    "fps=12,split[s0][s1];[s0]palettegen=max_colors=192[p];[s1][p]paletteuse",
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
    fn ffmpeg_args_apply_quality_presets_and_resolution_scaling() {
        let high_1080 = ConversionOptions {
            quality: QualityPreset::High,
            resolution: ResolutionPreset::P1080,
            output_dir: None,
        };
        let compact_480 = ConversionOptions {
            quality: QualityPreset::Compact,
            resolution: ResolutionPreset::P480,
            output_dir: None,
        };

        assert_eq!(
            OutputFormat::Jpg.ffmpeg_args(MediaKind::Image, &high_1080),
            string_vec(&[
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-an",
                "-vf",
                "scale='min(1920,iw)':-1:flags=lanczos",
                "-c:v",
                "mjpeg",
                "-q:v",
                "2",
            ])
        );
        assert_eq!(
            OutputFormat::Webp.ffmpeg_args(MediaKind::Image, &compact_480),
            string_vec(&[
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-an",
                "-vf",
                "scale='min(854,iw)':-1:flags=lanczos",
                "-c:v",
                "libwebp",
                "-quality",
                "55",
            ])
        );

        assert_eq!(
            OutputFormat::Gif.ffmpeg_args(MediaKind::Video, &high_1080),
            string_vec(&[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=15,scale='min(1920,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256[p];[s1][p]paletteuse",
                "-c:v",
                "gif",
                "-loop",
                "0",
            ])
        );
        assert_eq!(
            OutputFormat::Gif.ffmpeg_args(MediaKind::Video, &compact_480),
            string_vec(&[
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=8,scale='min(854,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse",
                "-c:v",
                "gif",
                "-loop",
                "0",
            ])
        );

        assert_eq!(
            OutputFormat::Mp4.ffmpeg_args(MediaKind::Video, &high_1080),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-vf",
                "scale='trunc(min(1920,iw)/2)*2':-2:flags=lanczos",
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
            OutputFormat::Webm.ffmpeg_args(MediaKind::Video, &compact_480),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-vf",
                "scale='trunc(min(854,iw)/2)*2':-2:flags=lanczos",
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
            OutputFormat::Avi.ffmpeg_args(MediaKind::Video, &high_1080),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-vf",
                "scale='trunc(min(1920,iw)/2)*2':-2:flags=lanczos",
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
            OutputFormat::Mkv.ffmpeg_args(MediaKind::Video, &compact_480),
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-vf",
                "scale='trunc(min(854,iw)/2)*2':-2:flags=lanczos",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "28",
                "-c:a",
                "aac",
                "-b:a",
                "96k",
            ])
        );

        // Video -> Audio extraction ignores resolution and uses audio quality presets.
        assert_eq!(
            OutputFormat::Mp3.ffmpeg_args(MediaKind::Video, &high_1080),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-b:a", "320k"])
        );
        assert_eq!(
            OutputFormat::Mp3.ffmpeg_args(MediaKind::Audio, &compact_480),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-b:a", "128k"])
        );
        assert_eq!(
            OutputFormat::M4a.ffmpeg_args(MediaKind::Video, &high_1080),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", "256k"])
        );
        assert_eq!(
            OutputFormat::M4a.ffmpeg_args(MediaKind::Audio, &compact_480),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", "128k"])
        );
        assert_eq!(
            OutputFormat::Ogg.ffmpeg_args(MediaKind::Audio, &high_1080),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libvorbis", "-q:a", "7"])
        );
        assert_eq!(
            OutputFormat::Ogg.ffmpeg_args(MediaKind::Audio, &compact_480),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libvorbis", "-q:a", "3"])
        );
        assert_eq!(
            OutputFormat::Opus.ffmpeg_args(MediaKind::Audio, &high_1080),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libopus", "-b:a", "192k"])
        );
        assert_eq!(
            OutputFormat::Opus.ffmpeg_args(MediaKind::Audio, &compact_480),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "libopus", "-b:a", "96k"])
        );
        assert_eq!(
            OutputFormat::Flac.ffmpeg_args(MediaKind::Video, &compact_480),
            string_vec(&["-vn", "-map", "0:a:0", "-c:a", "flac"])
        );
        assert_eq!(
            OutputFormat::Wav.ffmpeg_args(MediaKind::Video, &high_1080),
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
}
