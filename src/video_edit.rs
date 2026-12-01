use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::Sender,
    thread,
};

use eframe::egui;

use crate::{
    embedded,
    formats::{OutputFormat, QualityPreset, detect_video_format, video_encoder_args},
};

pub const THUMBNAIL_WIDTH: usize = 152;
pub const THUMBNAIL_HEIGHT: usize = 86;
pub const MIN_CLIP_DURATION_SECS: f64 = 0.1;

const THUMBNAIL_RGBA_BYTES: usize = THUMBNAIL_WIDTH * THUMBNAIL_HEIGHT * 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SpeedPreset {
    X05,
    X075,
    #[default]
    X1,
    X125,
    X15,
    X2,
}

pub const SPEED_PRESETS: &[SpeedPreset] = &[
    SpeedPreset::X05,
    SpeedPreset::X075,
    SpeedPreset::X1,
    SpeedPreset::X125,
    SpeedPreset::X15,
    SpeedPreset::X2,
];

impl SpeedPreset {
    pub const fn factor(self) -> f64 {
        match self {
            Self::X05 => 0.5,
            Self::X075 => 0.75,
            Self::X1 => 1.0,
            Self::X125 => 1.25,
            Self::X15 => 1.5,
            Self::X2 => 2.0,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::X05 => "0.5x",
            Self::X075 => "0.75x",
            Self::X1 => "1x",
            Self::X125 => "1.25x",
            Self::X15 => "1.5x",
            Self::X2 => "2x",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Rotation {
    #[default]
    None,
    Cw90,
    Cw180,
    Cw270,
}

pub const ROTATIONS: &[Rotation] = &[
    Rotation::None,
    Rotation::Cw90,
    Rotation::Cw180,
    Rotation::Cw270,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CropRatio {
    #[default]
    Original,
    Ratio16x9,
    Ratio9x16,
    Ratio1x1,
    Ratio4x3,
}

pub const CROP_RATIOS: &[CropRatio] = &[
    CropRatio::Original,
    CropRatio::Ratio16x9,
    CropRatio::Ratio9x16,
    CropRatio::Ratio1x1,
    CropRatio::Ratio4x3,
];

#[derive(Debug, Clone, PartialEq)]
pub struct VideoMetadata {
    pub duration_secs: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub has_audio: bool,
    pub source_format: OutputFormat,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoEditSettings {
    pub start_secs: f64,
    pub end_secs: f64,
    pub volume_percent: u16,
    pub muted: bool,
    pub speed: SpeedPreset,
    pub rotation: Rotation,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub crop: CropRatio,
    pub output_format: OutputFormat,
    pub quality: QualityPreset,
    pub fast_lossless_trim: bool,
    pub output_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltFfmpegArgs {
    pub pre_input: Vec<String>,
    pub post_input: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbnailSlot {
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub enum ProbeEvent {
    Finished {
        request_id: u64,
        result: Result<VideoMetadata, String>,
    },
    FfmpegNotFound {
        request_id: u64,
    },
}

#[derive(Debug)]
pub struct ThumbnailEvent {
    pub request_id: u64,
    pub slot: ThumbnailSlot,
    pub result: Result<ThumbnailFrame, String>,
}

fn push_args(args: &mut Vec<String>, items: &[&str]) {
    args.extend(items.iter().map(|item| (*item).to_owned()));
}

impl VideoEditSettings {
    pub fn for_metadata(metadata: &VideoMetadata, output_dir: Option<PathBuf>) -> Self {
        let duration_secs = if metadata.duration_secs.is_finite() && metadata.duration_secs > 0.0 {
            metadata.duration_secs
        } else {
            0.0
        };

        Self {
            start_secs: 0.0,
            end_secs: duration_secs,
            volume_percent: 100,
            muted: false,
            speed: SpeedPreset::X1,
            rotation: Rotation::None,
            flip_horizontal: false,
            flip_vertical: false,
            crop: CropRatio::Original,
            output_format: metadata.source_format,
            quality: QualityPreset::Standard,
            fast_lossless_trim: true,
            output_dir,
        }
    }

    pub fn clamped_range(&self, duration_secs: f64) -> (f64, f64) {
        if !duration_secs.is_finite() || duration_secs <= 0.0 {
            return (0.0, 0.0);
        }
        if duration_secs <= MIN_CLIP_DURATION_SECS {
            return (0.0, duration_secs);
        }

        let max_start = (duration_secs - MIN_CLIP_DURATION_SECS).max(0.0);
        let raw_start = if self.start_secs.is_finite() {
            self.start_secs
        } else {
            0.0
        };
        let raw_end = if self.end_secs.is_finite() {
            self.end_secs
        } else {
            duration_secs
        };

        let start = raw_start.clamp(0.0, max_start);
        let min_end = (start + MIN_CLIP_DURATION_SECS).min(duration_secs);
        let end = raw_end.clamp(min_end, duration_secs);
        (start, end)
    }

    pub fn is_valid_range(&self, duration_secs: f64) -> bool {
        duration_secs.is_finite()
            && duration_secs >= MIN_CLIP_DURATION_SECS
            && self.start_secs.is_finite()
            && self.end_secs.is_finite()
            && self.start_secs >= 0.0
            && self.end_secs <= duration_secs + 0.001
            && (self.end_secs - self.start_secs) >= MIN_CLIP_DURATION_SECS - 0.0001
    }

    pub fn has_trim(&self, duration_secs: f64) -> bool {
        if !duration_secs.is_finite() || duration_secs <= 0.0 {
            return false;
        }
        let (start, end) = self.clamped_range(duration_secs);
        start > 0.01 || end + 0.01 < duration_secs
    }

    pub fn can_stream_copy(&self, metadata: &VideoMetadata) -> bool {
        self.output_format == metadata.source_format
            && !self.muted
            && self.volume_percent == 100
            && self.speed == SpeedPreset::X1
            && self.rotation == Rotation::None
            && !self.flip_horizontal
            && !self.flip_vertical
            && self.crop == CropRatio::Original
    }

    pub fn uses_stream_copy(&self, metadata: &VideoMetadata) -> bool {
        self.fast_lossless_trim && self.can_stream_copy(metadata)
    }

    pub fn expected_output_duration(&self, metadata: &VideoMetadata) -> f64 {
        let (start, end) = self.clamped_range(metadata.duration_secs);
        (end - start).max(MIN_CLIP_DURATION_SECS) / self.speed.factor()
    }

    pub fn build_ffmpeg_args(&self, metadata: &VideoMetadata) -> BuiltFfmpegArgs {
        let (start, end) = self.clamped_range(metadata.duration_secs);
        let has_trim = self.has_trim(metadata.duration_secs);

        // Place -ss and -t before -i so FFmpeg slices the input stream directly.
        // That ensures speed filters operate on the exact trimmed input span.
        let mut pre_input = Vec::new();
        if start > 0.01 {
            pre_input.push("-ss".to_owned());
            pre_input.push(format!("{start:.3}"));
        }
        if has_trim {
            let clip_secs = (end - start).max(MIN_CLIP_DURATION_SECS);
            pre_input.push("-t".to_owned());
            pre_input.push(format!("{clip_secs:.3}"));
        }

        let mut post_input = Vec::new();
        if self.uses_stream_copy(metadata) {
            push_args(
                &mut post_input,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c",
                    "copy",
                    "-avoid_negative_ts",
                    "make_zero",
                ],
            );
            if matches!(self.output_format, OutputFormat::Mp4 | OutputFormat::Mov) {
                push_args(&mut post_input, &["-movflags", "+faststart"]);
            }
            return BuiltFfmpegArgs {
                pre_input,
                post_input,
            };
        }

        let mut video_filters = Vec::new();
        match self.rotation {
            Rotation::None => {}
            Rotation::Cw90 => video_filters.push("transpose=1".to_owned()),
            Rotation::Cw180 => video_filters.push("hflip,vflip".to_owned()),
            Rotation::Cw270 => video_filters.push("transpose=2".to_owned()),
        }
        if self.flip_horizontal {
            video_filters.push("hflip".to_owned());
        }
        if self.flip_vertical {
            video_filters.push("vflip".to_owned());
        }
        match self.crop {
            CropRatio::Original => {}
            CropRatio::Ratio16x9 => video_filters.push(
                "crop='if(gt(iw/ih,16/9),ih*16/9,iw)':'if(gt(iw/ih,16/9),ih,iw*9/16)':'(iw-ow)/2':'(ih-oh)/2'"
                    .to_owned(),
            ),
            CropRatio::Ratio9x16 => video_filters.push(
                "crop='if(gt(iw/ih,9/16),ih*9/16,iw)':'if(gt(iw/ih,9/16),ih,iw*16/9)':'(iw-ow)/2':'(ih-oh)/2'"
                    .to_owned(),
            ),
            CropRatio::Ratio1x1 => video_filters
                .push("crop='min(iw,ih)':'min(iw,ih)':'(iw-ow)/2':'(ih-oh)/2'".to_owned()),
            CropRatio::Ratio4x3 => video_filters.push(
                "crop='if(gt(iw/ih,4/3),ih*4/3,iw)':'if(gt(iw/ih,4/3),ih,iw*3/4)':'(iw-ow)/2':'(ih-oh)/2'"
                    .to_owned(),
            ),
        }
        let has_odd_source_dims = metadata.width.is_some_and(|w| !w.is_multiple_of(2))
            || metadata.height.is_some_and(|h| !h.is_multiple_of(2));
        if self.crop != CropRatio::Original
            || self.rotation != Rotation::None
            || self.flip_horizontal
            || self.flip_vertical
            || has_odd_source_dims
        {
            video_filters.push("scale='trunc(iw/2)*2':'trunc(ih/2)*2'".to_owned());
        }
        if self.speed != SpeedPreset::X1 {
            video_filters.push(format!("setpts=PTS/{}", self.speed.factor()));
        }

        let include_audio = metadata.has_audio && !self.muted && self.volume_percent > 0;
        if include_audio {
            push_args(&mut post_input, &["-map", "0:v:0", "-map", "0:a:0"]);
        } else {
            push_args(&mut post_input, &["-map", "0:v:0"]);
        }

        if !video_filters.is_empty() {
            post_input.push("-vf".to_owned());
            post_input.push(video_filters.join(","));
        }

        if include_audio {
            let mut audio_filters = Vec::new();
            if self.volume_percent != 100 {
                audio_filters.push(format!(
                    "volume={:.2}",
                    f64::from(self.volume_percent) / 100.0
                ));
            }
            if self.speed != SpeedPreset::X1 {
                audio_filters.push(format!("atempo={}", self.speed.factor()));
            }
            if !audio_filters.is_empty() {
                post_input.push("-af".to_owned());
                post_input.push(audio_filters.join(","));
            }
        }

        post_input.extend(video_encoder_args(
            self.output_format,
            self.quality,
            include_audio,
        ));
        if !include_audio && !post_input.iter().any(|arg| arg == "-an") {
            post_input.push("-an".to_owned());
        }

        BuiltFfmpegArgs {
            pre_input,
            post_input,
        }
    }
}

pub fn format_timestamp(seconds: f64) -> String {
    let clamped = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    let total_tenths = (clamped * 10.0).round() as u64;
    let tenths = total_tenths % 10;
    let total_secs = total_tenths / 10;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;

    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}.{tenths}")
    } else {
        format!("{mins:02}:{secs:02}.{tenths}")
    }
}

pub fn parse_timestamp(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    let parts: Vec<&str> = trimmed.split(':').collect();
    match parts.as_slice() {
        [seconds_str] => parse_non_negative_seconds(seconds_str),
        [minutes_str, seconds_str] => {
            let minutes = parse_u64_digits(minutes_str)?;
            let seconds = parse_non_negative_seconds(seconds_str)?;
            if seconds >= 60.0 {
                return None;
            }
            let total = (minutes as f64) * 60.0 + seconds;
            total.is_finite().then_some(total)
        }
        [hours_str, minutes_str, seconds_str] => {
            let hours = parse_u64_digits(hours_str)?;
            let minutes = parse_u64_digits(minutes_str)?;
            let seconds = parse_non_negative_seconds(seconds_str)?;
            if minutes >= 60 || seconds >= 60.0 {
                return None;
            }
            let total = (hours as f64) * 3600.0 + (minutes as f64) * 60.0 + seconds;
            total.is_finite().then_some(total)
        }
        _ => None,
    }
}

fn parse_u64_digits(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    part.parse::<u64>().ok()
}

fn parse_non_negative_seconds(part: &str) -> Option<f64> {
    if part.is_empty() {
        return None;
    }
    if let Some((whole, fraction)) = part.split_once('.') {
        if whole.is_empty()
            || fraction.is_empty()
            || !whole.bytes().all(|byte| byte.is_ascii_digit())
            || !fraction.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
    } else if !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    let value = part.parse::<f64>().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn ffmpeg_command(ffmpeg_path: &Path) -> Command {
    let mut command = Command::new(ffmpeg_path);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn spawn_video_probe(
    request_id: u64,
    input: PathBuf,
    tx: Sender<ProbeEvent>,
    repaint: egui::Context,
) {
    thread::spawn(move || {
        let event = probe_video_sync(request_id, &input);
        if tx.send(event).is_ok() {
            repaint.request_repaint();
        }
    });
}

fn probe_video_sync(request_id: u64, input: &Path) -> ProbeEvent {
    let ffmpeg_path = match embedded::ffmpeg_path() {
        Ok(path) => path,
        Err(error) => {
            return ProbeEvent::Finished {
                request_id,
                result: Err(format!("{error:#}")),
            };
        }
    };

    let output = match ffmpeg_command(&ffmpeg_path)
        .arg("-hide_banner")
        .arg("-i")
        .arg(input.as_os_str())
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return ProbeEvent::FfmpegNotFound { request_id };
        }
        Err(error) => {
            return ProbeEvent::Finished {
                request_id,
                result: Err(format!("failed to start FFmpeg: {error}")),
            };
        }
    };

    let stderr = String::from_utf8_lossy(&output.stderr);
    let source_format = detect_video_format(input).unwrap_or(OutputFormat::Mp4);
    let result = parse_probe_stderr(&stderr, source_format);
    ProbeEvent::Finished { request_id, result }
}

fn parse_probe_stderr(stderr: &str, source_format: OutputFormat) -> Result<VideoMetadata, String> {
    let mut duration_secs: Option<f64> = None;
    let mut has_video = false;
    let mut has_audio = false;
    let mut dimensions: Option<(u32, u32)> = None;
    let mut in_primary_video_stream = false;
    let mut swap_dimensions = false;

    for raw_line in stderr.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("Output #") {
            break;
        }

        if duration_secs.is_none()
            && let Some(after_duration) = trimmed.strip_prefix("Duration:")
        {
            let duration_token = after_duration.split(',').next().unwrap_or("").trim();
            if let Some(parsed) = parse_timestamp(duration_token)
                && parsed > 0.0
            {
                duration_secs = Some(parsed);
            }
            continue;
        }

        if trimmed.starts_with("Stream #") {
            if let Some((_, video_details)) = trimmed.split_once(": Video:") {
                if !trimmed.contains("(attached pic)") && !has_video {
                    has_video = true;
                    in_primary_video_stream = true;
                    dimensions = parse_video_dimensions(video_details);
                } else {
                    in_primary_video_stream = false;
                }
            } else if trimmed.contains(": Audio:") {
                has_audio = true;
                in_primary_video_stream = false;
            } else {
                in_primary_video_stream = false;
            }
            continue;
        }

        if in_primary_video_stream && let Some(degrees) = parse_rotation_degrees(trimmed) {
            swap_dimensions = is_quarter_turn(degrees);
        }
    }

    if !has_video {
        return Err(extract_probe_error(stderr, "no video stream found in file"));
    }

    let Some(duration_secs) = duration_secs else {
        return Err(extract_probe_error(
            stderr,
            "could not determine video duration",
        ));
    };

    let (width, height) = match dimensions {
        Some((width, height)) if swap_dimensions => (Some(height), Some(width)),
        Some((width, height)) => (Some(width), Some(height)),
        None => (None, None),
    };

    Ok(VideoMetadata {
        duration_secs,
        width,
        height,
        has_audio,
        source_format,
    })
}

fn parse_video_dimensions(video_details: &str) -> Option<(u32, u32)> {
    let mut top_level = String::with_capacity(video_details.len());
    let mut paren_depth: u32 = 0;
    let mut bracket_depth: u32 = 0;

    for ch in video_details.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ if paren_depth == 0 && bracket_depth == 0 => top_level.push(ch),
            _ => {}
        }
    }

    for token in top_level.split(|ch: char| ch == ',' || ch.is_ascii_whitespace()) {
        if let Some(dims) = parse_dimension_token(token) {
            return Some(dims);
        }
    }

    None
}

fn parse_dimension_token(token: &str) -> Option<(u32, u32)> {
    let (width_str, height_str) = token.split_once('x')?;
    if width_str.is_empty()
        || height_str.is_empty()
        || width_str.starts_with('0')
        || height_str.starts_with('0')
        || !width_str.bytes().all(|byte| byte.is_ascii_digit())
        || !height_str.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }

    let width = width_str.parse::<u32>().ok()?;
    let height = height_str.parse::<u32>().ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

fn parse_rotation_degrees(trimmed_line: &str) -> Option<f64> {
    if let Some((_, after_displaymatrix)) = trimmed_line.split_once("displaymatrix:")
        && let Some((_, after_rotation)) = after_displaymatrix.split_once("rotation of")
    {
        let token = after_rotation.split_whitespace().next()?;
        let degrees = token.parse::<f64>().ok()?;
        return degrees.is_finite().then_some(degrees);
    }

    if let Some(after_rotate) = trimmed_line.strip_prefix("rotate")
        && let Some((padding, value)) = after_rotate.split_once(':')
        && padding.trim().is_empty()
    {
        let degrees = value.trim().parse::<f64>().ok()?;
        return degrees.is_finite().then_some(degrees);
    }

    None
}

fn is_quarter_turn(degrees: f64) -> bool {
    if !degrees.is_finite() {
        return false;
    }
    let normalized = (degrees.round() as i64).rem_euclid(360);
    normalized == 90 || normalized == 270
}

fn extract_probe_error(stderr: &str, fallback: &str) -> String {
    for raw_line in stderr.lines().rev() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed == "At least one output file must be specified"
            || raw_line.starts_with("  ")
            || trimmed.starts_with("Input #")
            || trimmed.starts_with("Output #")
            || trimmed.starts_with("Metadata:")
            || trimmed.starts_with("Duration:")
            || trimmed.starts_with("Stream #")
        {
            continue;
        }
        return trimmed.to_owned();
    }
    fallback.to_owned()
}

pub fn spawn_thumbnail_extract(
    request_id: u64,
    slot: ThumbnailSlot,
    input: PathBuf,
    timestamp_secs: f64,
    duration_secs: f64,
    tx: Sender<ThumbnailEvent>,
    repaint: egui::Context,
) {
    thread::spawn(move || {
        let result = extract_thumbnail_sync(&input, timestamp_secs, duration_secs);
        if tx
            .send(ThumbnailEvent {
                request_id,
                slot,
                result,
            })
            .is_ok()
        {
            repaint.request_repaint();
        }
    });
}

fn clamp_thumbnail_seek(timestamp_secs: f64, duration_secs: f64) -> f64 {
    let safe_duration = if duration_secs.is_finite() && duration_secs > 0.0 {
        duration_secs
    } else {
        0.0
    };
    let max_seek = (safe_duration - 0.1).max(0.0);
    let safe_timestamp = if timestamp_secs.is_finite() {
        timestamp_secs
    } else {
        0.0
    };
    safe_timestamp.clamp(0.0, max_seek)
}

fn thumbnail_retry_seek_args(timestamp_secs: f64, duration_secs: f64) -> [&'static str; 2] {
    let safe_duration = if duration_secs.is_finite() && duration_secs > 0.0 {
        duration_secs
    } else {
        0.0
    };
    let safe_timestamp = if timestamp_secs.is_finite() {
        timestamp_secs
    } else {
        0.0
    };

    if safe_duration > 0.0
        && safe_timestamp > 0.0
        && safe_timestamp >= (safe_duration - 0.5).max(0.0)
    {
        ["-sseof", "-0.15"]
    } else {
        ["-ss", "0.0"]
    }
}

fn extract_thumbnail_sync(
    input: &Path,
    timestamp_secs: f64,
    duration_secs: f64,
) -> Result<ThumbnailFrame, String> {
    let ffmpeg_path = embedded::ffmpeg_path().map_err(|error| format!("{error:#}"))?;
    let seek_secs = clamp_thumbnail_seek(timestamp_secs, duration_secs);
    let seek_arg = format!("{seek_secs:.3}");

    match run_thumbnail_attempt(&ffmpeg_path, input, &["-ss", &seek_arg])? {
        ThumbnailAttempt::Frame(frame) => Ok(frame),
        ThumbnailAttempt::Incomplete(first_diagnostic) => {
            let retry_args = thumbnail_retry_seek_args(timestamp_secs, duration_secs);
            match run_thumbnail_attempt(&ffmpeg_path, input, &retry_args)? {
                ThumbnailAttempt::Frame(frame) => Ok(frame),
                ThumbnailAttempt::Incomplete(retry_diagnostic) => Err(retry_diagnostic
                    .or(first_diagnostic)
                    .unwrap_or_else(|| "failed to extract preview frame".to_owned())),
            }
        }
    }
}

enum ThumbnailAttempt {
    Frame(ThumbnailFrame),
    Incomplete(Option<String>),
}

fn run_thumbnail_attempt(
    ffmpeg_path: &Path,
    input: &Path,
    seek_args: &[&str],
) -> Result<ThumbnailAttempt, String> {
    let filter = format!(
        "scale={THUMBNAIL_WIDTH}:{THUMBNAIL_HEIGHT}:force_original_aspect_ratio=decrease,pad={THUMBNAIL_WIDTH}:{THUMBNAIL_HEIGHT}:(ow-iw)/2:(oh-ih)/2:color=0x1E1E1E"
    );

    let output = ffmpeg_command(ffmpeg_path)
        .args(["-hide_banner", "-loglevel", "error"])
        .args(seek_args)
        .arg("-i")
        .arg(input.as_os_str())
        .args([
            "-frames:v",
            "1",
            "-vf",
            &filter,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .output()
        .map_err(|error| format!("failed to start FFmpeg: {error}"))?;

    if output.stdout.len() >= THUMBNAIL_RGBA_BYTES {
        let mut rgba = output.stdout;
        rgba.truncate(THUMBNAIL_RGBA_BYTES);
        return Ok(ThumbnailAttempt::Frame(ThumbnailFrame {
            width: THUMBNAIL_WIDTH,
            height: THUMBNAIL_HEIGHT,
            rgba,
        }));
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let diagnostic = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned);
    Ok(ThumbnailAttempt::Incomplete(diagnostic))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_metadata(source_format: OutputFormat, has_audio: bool) -> VideoMetadata {
        VideoMetadata {
            duration_secs: 60.0,
            width: Some(1920),
            height: Some(1080),
            has_audio,
            source_format,
        }
    }

    fn string_vec(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn assert_approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn speed_preset_factors_and_labels_match_contract() {
        assert_eq!(SpeedPreset::default(), SpeedPreset::X1);
        assert_eq!(
            SPEED_PRESETS,
            &[
                SpeedPreset::X05,
                SpeedPreset::X075,
                SpeedPreset::X1,
                SpeedPreset::X125,
                SpeedPreset::X15,
                SpeedPreset::X2,
            ]
        );
        let expected = [
            (SpeedPreset::X05, 0.5, "0.5x"),
            (SpeedPreset::X075, 0.75, "0.75x"),
            (SpeedPreset::X1, 1.0, "1x"),
            (SpeedPreset::X125, 1.25, "1.25x"),
            (SpeedPreset::X15, 1.5, "1.5x"),
            (SpeedPreset::X2, 2.0, "2x"),
        ];
        for (preset, factor, label) in expected {
            assert_approx(preset.factor(), factor);
            assert_eq!(preset.label(), label);
        }

        assert_eq!(Rotation::default(), Rotation::None);
        assert_eq!(
            ROTATIONS,
            &[
                Rotation::None,
                Rotation::Cw90,
                Rotation::Cw180,
                Rotation::Cw270
            ]
        );
        assert_eq!(CropRatio::default(), CropRatio::Original);
        assert_eq!(
            CROP_RATIOS,
            &[
                CropRatio::Original,
                CropRatio::Ratio16x9,
                CropRatio::Ratio9x16,
                CropRatio::Ratio1x1,
                CropRatio::Ratio4x3,
            ]
        );
    }

    #[test]
    fn formats_timestamps_with_clean_rounding_and_clamping() {
        assert_eq!(format_timestamp(-10.0), "00:00.0");
        assert_eq!(format_timestamp(f64::NAN), "00:00.0");
        assert_eq!(format_timestamp(f64::INFINITY), "00:00.0");
        assert_eq!(format_timestamp(0.0), "00:00.0");
        assert_eq!(format_timestamp(5.24), "00:05.2");
        assert_eq!(format_timestamp(59.94), "00:59.9");
        assert_eq!(format_timestamp(59.96), "01:00.0");
        assert_eq!(format_timestamp(83.4), "01:23.4");
        assert_eq!(format_timestamp(3599.94), "59:59.9");
        assert_eq!(format_timestamp(3599.96), "01:00:00.0");
        assert_eq!(format_timestamp(3600.0), "01:00:00.0");
        assert_eq!(format_timestamp(3661.5), "01:01:01.5");
    }

    #[test]
    fn parses_valid_timestamps_and_rejects_invalid_inputs() {
        let valid_cases = [
            ("0", 0.0),
            ("45", 45.0),
            ("45.5", 45.5),
            ("90.25", 90.25),
            ("01:23", 83.0),
            (" 01:23.4 ", 83.4),
            ("01:02:03", 3723.0),
            ("01:02:03.5", 3723.5),
            ("00:00.0", 0.0),
        ];
        for (input, expected) in valid_cases {
            let parsed =
                parse_timestamp(input).unwrap_or_else(|| panic!("expected Some for {input:?}"));
            assert_approx(parsed, expected);
        }

        for invalid in [
            "",
            "   ",
            "-1",
            "-00:05",
            "00:-5",
            "NaN",
            "inf",
            "infinity",
            "1e2",
            "01:60",
            "01:60.0",
            "01:60:00",
            "01:00:60",
            "01:02:03:04",
            ":30",
            "01:",
            "12.3.4",
            "12.",
            ".5",
            "abc",
        ] {
            assert_eq!(
                parse_timestamp(invalid),
                None,
                "expected None for {invalid:?}"
            );
        }
    }

    #[test]
    fn parses_standard_probe_stderr_with_audio() {
        let stderr = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'demo.mp4':
  Metadata:
    major_brand     : isom
  Duration: 00:01:23.45, start: 0.000000, bitrate: 2450 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1920x1080 [SAR 1:1 DAR 16:9], 2310 kb/s, 30 fps, 30 tbr, 15360 tbn (default)
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 128 kb/s (default)
At least one output file must be specified
";
        let metadata = parse_probe_stderr(stderr, OutputFormat::Mp4).expect("parsed metadata");
        assert!((metadata.duration_secs - 83.45).abs() < 1e-6);
        assert_eq!(metadata.width, Some(1920));
        assert_eq!(metadata.height, Some(1080));
        assert!(metadata.has_audio);
        assert_eq!(metadata.source_format, OutputFormat::Mp4);
    }

    #[test]
    fn parses_probe_stderr_with_displaymatrix_rotation_and_ignores_hex_tokens() {
        let stderr = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'phone.mov':
  Duration: 00:00:12.50, start: 0.000000, bitrate: 15000 kb/s
  Stream #0:0[0x1](und): Video: hevc (Main) (hvc1 / 0x31637668), yuv420p(tv, bt709), 0x0, 1920x1080, 14800 kb/s, 60 fps
    Metadata:
      rotate          : 90
    Side data:
      displaymatrix: rotation of -90.00 degrees
  Stream #0:1[0x2](und): Video: mjpeg (attached pic), yuvj420p, 300x300
At least one output file must be specified
";
        let metadata = parse_probe_stderr(stderr, OutputFormat::Mov).expect("parsed metadata");
        assert!((metadata.duration_secs - 12.5).abs() < 1e-6);
        assert_eq!(metadata.width, Some(1080));
        assert_eq!(metadata.height, Some(1920));
        assert!(!metadata.has_audio);
        assert_eq!(metadata.source_format, OutputFormat::Mov);
    }

    #[test]
    fn probe_stderr_rejects_missing_duration_or_video_stream() {
        let corrupt = "clip.mp4: Invalid data found when processing input\n";
        assert_eq!(
            parse_probe_stderr(corrupt, OutputFormat::Mp4),
            Err("clip.mp4: Invalid data found when processing input".to_owned())
        );

        let audio_only = "\
Input #0, mp3, from 'only_audio.mp4':
  Duration: 00:00:10.00, start: 0.000000, bitrate: 128 kb/s
  Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 128 kb/s
At least one output file must be specified
";
        assert!(parse_probe_stderr(audio_only, OutputFormat::Mp4).is_err());

        let unknown_duration = "\
Input #0, matroska,webm, from 'live.webm':
  Duration: N/A, start: 0.000000, bitrate: N/A
  Stream #0:0: Video: vp9, yuv420p, 1280x720, 30 fps
At least one output file must be specified
";
        assert!(parse_probe_stderr(unknown_duration, OutputFormat::Webm).is_err());
    }

    #[test]
    fn settings_range_stream_copy_and_expected_duration_rules() {
        let meta = sample_metadata(OutputFormat::Mp4, true);
        let mut settings = VideoEditSettings::for_metadata(&meta, None);

        assert!(settings.is_valid_range(meta.duration_secs));
        assert!(!settings.has_trim(meta.duration_secs));
        assert!(settings.can_stream_copy(&meta));
        assert!(settings.uses_stream_copy(&meta));
        assert!((settings.expected_output_duration(&meta) - 60.0).abs() < 1e-6);

        // Trim still supports stream copy.
        settings.start_secs = 10.0;
        settings.end_secs = 25.0;
        assert!(settings.has_trim(meta.duration_secs));
        assert!(settings.can_stream_copy(&meta));
        assert!(settings.uses_stream_copy(&meta));
        assert!((settings.expected_output_duration(&meta) - 15.0).abs() < 1e-6);

        // Disabling fast lossless trim switches to re-encode even though stream copy is possible.
        settings.fast_lossless_trim = false;
        assert!(settings.can_stream_copy(&meta));
        assert!(!settings.uses_stream_copy(&meta));
        settings.fast_lossless_trim = true;

        // Changing format, audio, speed, transform, or crop disables stream copy.
        settings.output_format = OutputFormat::Mkv;
        assert!(!settings.can_stream_copy(&meta));
        settings.output_format = OutputFormat::Mp4;

        settings.muted = true;
        assert!(!settings.can_stream_copy(&meta));
        settings.muted = false;

        settings.volume_percent = 120;
        assert!(!settings.can_stream_copy(&meta));
        settings.volume_percent = 100;

        settings.speed = SpeedPreset::X2;
        assert!(!settings.can_stream_copy(&meta));
        assert!((settings.expected_output_duration(&meta) - 7.5).abs() < 1e-6);
        settings.speed = SpeedPreset::X05;
        assert!((settings.expected_output_duration(&meta) - 30.0).abs() < 1e-6);
        settings.speed = SpeedPreset::X1;

        settings.rotation = Rotation::Cw90;
        assert!(!settings.can_stream_copy(&meta));
        settings.rotation = Rotation::None;

        settings.flip_horizontal = true;
        assert!(!settings.can_stream_copy(&meta));
        settings.flip_horizontal = false;

        settings.flip_vertical = true;
        assert!(!settings.can_stream_copy(&meta));
        settings.flip_vertical = false;

        settings.crop = CropRatio::Ratio1x1;
        assert!(!settings.can_stream_copy(&meta));
        settings.crop = CropRatio::Original;
        assert!(settings.can_stream_copy(&meta));

        // Invalid range checks and clamping.
        settings.start_secs = 20.0;
        settings.end_secs = 20.0;
        assert!(!settings.is_valid_range(meta.duration_secs));
        let (clamped_start, clamped_end) = settings.clamped_range(meta.duration_secs);
        assert_approx(clamped_start, 20.0);
        assert_approx(clamped_end, 20.1);

        settings.start_secs = -5.0;
        settings.end_secs = 99.0;
        assert!(!settings.is_valid_range(meta.duration_secs));
        let (clamped_start, clamped_end) = settings.clamped_range(meta.duration_secs);
        assert_approx(clamped_start, 0.0);
        assert_approx(clamped_end, 60.0);
    }

    #[test]
    fn builds_lossless_stream_copy_args_for_trimmed_mp4_and_mkv() {
        let mp4_meta = sample_metadata(OutputFormat::Mp4, true);
        let mut settings = VideoEditSettings::for_metadata(&mp4_meta, None);
        settings.start_secs = 5.5;
        settings.end_secs = 20.0;

        let args = settings.build_ffmpeg_args(&mp4_meta);
        assert_eq!(
            args.pre_input,
            string_vec(&["-ss", "5.500", "-t", "14.500"])
        );
        assert_eq!(
            args.post_input,
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c",
                "copy",
                "-avoid_negative_ts",
                "make_zero",
                "-movflags",
                "+faststart",
            ])
        );

        let mkv_meta = sample_metadata(OutputFormat::Mkv, true);
        let mut mkv_settings = VideoEditSettings::for_metadata(&mkv_meta, None);
        mkv_settings.end_secs = 12.0;

        let mkv_args = mkv_settings.build_ffmpeg_args(&mkv_meta);
        assert_eq!(mkv_args.pre_input, string_vec(&["-t", "12.000"]));
        assert_eq!(
            mkv_args.post_input,
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c",
                "copy",
                "-avoid_negative_ts",
                "make_zero",
            ])
        );
    }

    #[test]
    fn builds_reencode_args_for_trim_speed_and_volume() {
        let meta = sample_metadata(OutputFormat::Mp4, true);
        let mut settings = VideoEditSettings::for_metadata(&meta, None);
        settings.start_secs = 2.0;
        settings.end_secs = 12.0;
        settings.volume_percent = 150;
        settings.speed = SpeedPreset::X2;
        settings.quality = QualityPreset::High;

        let args = settings.build_ffmpeg_args(&meta);
        assert_eq!(
            args.pre_input,
            string_vec(&["-ss", "2.000", "-t", "10.000"])
        );
        assert_eq!(
            args.post_input,
            string_vec(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a:0",
                "-vf",
                "setpts=PTS/2",
                "-af",
                "volume=1.50,atempo=2",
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
    }

    #[test]
    fn builds_muted_zero_volume_and_no_audio_args_without_audio_filters() {
        let meta_with_audio = sample_metadata(OutputFormat::Mp4, true);
        let mut muted = VideoEditSettings::for_metadata(&meta_with_audio, None);
        muted.muted = true;
        muted.speed = SpeedPreset::X05;

        let muted_args = muted.build_ffmpeg_args(&meta_with_audio);
        assert!(muted_args.pre_input.is_empty());
        assert_eq!(
            muted_args.post_input,
            string_vec(&[
                "-map",
                "0:v:0",
                "-vf",
                "setpts=PTS/0.5",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "23",
                "-pix_fmt",
                "yuv420p",
                "-an",
                "-movflags",
                "+faststart",
            ])
        );

        let mut zero_vol = VideoEditSettings::for_metadata(&meta_with_audio, None);
        zero_vol.volume_percent = 0;
        let zero_vol_args = zero_vol.build_ffmpeg_args(&meta_with_audio);
        assert!(zero_vol_args.post_input.iter().any(|arg| arg == "-an"));
        assert!(!zero_vol_args.post_input.iter().any(|arg| arg == "-af"));
        assert!(!zero_vol_args.post_input.iter().any(|arg| arg == "-c:a"));

        let silent_meta = sample_metadata(OutputFormat::Webm, false);
        let mut silent_edit = VideoEditSettings::for_metadata(&silent_meta, None);
        silent_edit.speed = SpeedPreset::X15;
        let silent_args = silent_edit.build_ffmpeg_args(&silent_meta);
        assert_eq!(
            silent_args.post_input,
            string_vec(&[
                "-map",
                "0:v:0",
                "-vf",
                "setpts=PTS/1.5",
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "32",
                "-b:v",
                "0",
                "-an",
            ])
        );
    }

    #[test]
    fn builds_rotation_flip_and_crop_filters_with_even_dimensions_guard() {
        let meta = sample_metadata(OutputFormat::Mp4, true);
        let mut settings = VideoEditSettings::for_metadata(&meta, None);
        settings.rotation = Rotation::Cw90;
        settings.flip_horizontal = true;
        settings.flip_vertical = true;
        settings.crop = CropRatio::Ratio9x16;
        settings.speed = SpeedPreset::X125;

        let args = settings.build_ffmpeg_args(&meta);
        let vf_index = args
            .post_input
            .iter()
            .position(|arg| arg == "-vf")
            .expect("-vf present");
        assert_eq!(
            args.post_input[vf_index + 1],
            "transpose=1,hflip,vflip,crop='if(gt(iw/ih,9/16),ih*9/16,iw)':'if(gt(iw/ih,9/16),ih,iw*16/9)':'(iw-ow)/2':'(ih-oh)/2',scale='trunc(iw/2)*2':'trunc(ih/2)*2',setpts=PTS/1.25"
        );

        let crop_cases = [
            (
                Rotation::Cw180,
                CropRatio::Ratio16x9,
                "hflip,vflip,crop='if(gt(iw/ih,16/9),ih*16/9,iw)':'if(gt(iw/ih,16/9),ih,iw*9/16)':'(iw-ow)/2':'(ih-oh)/2',scale='trunc(iw/2)*2':'trunc(ih/2)*2'",
            ),
            (
                Rotation::Cw270,
                CropRatio::Ratio1x1,
                "transpose=2,crop='min(iw,ih)':'min(iw,ih)':'(iw-ow)/2':'(ih-oh)/2',scale='trunc(iw/2)*2':'trunc(ih/2)*2'",
            ),
            (
                Rotation::None,
                CropRatio::Ratio4x3,
                "crop='if(gt(iw/ih,4/3),ih*4/3,iw)':'if(gt(iw/ih,4/3),ih,iw*3/4)':'(iw-ow)/2':'(ih-oh)/2',scale='trunc(iw/2)*2':'trunc(ih/2)*2'",
            ),
        ];

        for (rotation, crop, expected_vf) in crop_cases {
            let mut case_settings = VideoEditSettings::for_metadata(&meta, None);
            case_settings.rotation = rotation;
            case_settings.crop = crop;
            let case_args = case_settings.build_ffmpeg_args(&meta);
            let idx = case_args
                .post_input
                .iter()
                .position(|arg| arg == "-vf")
                .expect("-vf present");
            assert_eq!(case_args.post_input[idx + 1], expected_vf);
        }
    }

    #[test]
    fn guards_odd_source_dimensions_even_without_crop_or_rotation() {
        let odd_meta = VideoMetadata {
            duration_secs: 10.0,
            width: Some(641),
            height: Some(361),
            has_audio: false,
            source_format: OutputFormat::Mp4,
        };
        let mut settings = VideoEditSettings::for_metadata(&odd_meta, None);
        settings.muted = true;

        let args = settings.build_ffmpeg_args(&odd_meta);
        let vf_index = args
            .post_input
            .iter()
            .position(|arg| arg == "-vf")
            .expect("-vf present for odd source dimensions");
        assert_eq!(
            args.post_input[vf_index + 1],
            "scale='trunc(iw/2)*2':'trunc(ih/2)*2'"
        );
        assert!(args.post_input.iter().any(|arg| arg == "-an"));
    }

    #[test]
    fn thumbnail_seek_clamping_and_retry_strategy_handle_boundaries() {
        assert_approx(clamp_thumbnail_seek(0.0, 10.0), 0.0);
        assert_approx(clamp_thumbnail_seek(10.0, 10.0), 9.9);
        assert_approx(clamp_thumbnail_seek(-2.0, 10.0), 0.0);
        assert_approx(clamp_thumbnail_seek(0.05, 0.05), 0.0);

        assert_eq!(thumbnail_retry_seek_args(10.0, 10.0), ["-sseof", "-0.15"]);
        assert_eq!(thumbnail_retry_seek_args(9.6, 10.0), ["-sseof", "-0.15"]);
        assert_eq!(thumbnail_retry_seek_args(5.0, 10.0), ["-ss", "0.0"]);
        assert_eq!(thumbnail_retry_seek_args(0.0, 0.3), ["-ss", "0.0"]);
    }
}
