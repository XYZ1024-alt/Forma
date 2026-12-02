use std::{
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    thread,
};

use crate::{
    formats::{
        OutputFormat, QualityPreset, QualitySetting, apply_video_encoder_spec, detect_video_format,
    },
    media_ffi::{self, ProbeInfo, RemuxSpec, TranscodeSpec},
    notify::UiNotifier,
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

#[derive(Debug, Clone, PartialEq)]
pub enum VideoEditJobSpec {
    Remux(RemuxSpec),
    Transcode(Box<TranscodeSpec>),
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
}

#[derive(Debug)]
pub struct ThumbnailEvent {
    pub request_id: u64,
    pub slot: ThumbnailSlot,
    pub result: Result<ThumbnailFrame, String>,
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

    pub fn build_job_spec(&self, metadata: &VideoMetadata) -> VideoEditJobSpec {
        let (start, end) = self.clamped_range(metadata.duration_secs);
        let has_trim = self.has_trim(metadata.duration_secs);

        let start_secs = (start > 0.01).then_some(start);
        let duration_secs = has_trim.then(|| (end - start).max(MIN_CLIP_DURATION_SECS));
        let expected_duration_secs = Some(self.expected_output_duration(metadata));

        if self.uses_stream_copy(metadata) {
            return VideoEditJobSpec::Remux(RemuxSpec {
                output_format_name: None,
                start_secs,
                duration_secs,
                include_audio: true,
                faststart: matches!(self.output_format, OutputFormat::Mp4 | OutputFormat::Mov),
                muxer_opts: Vec::new(),
                expected_duration_secs,
            });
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
        let audio_filtergraph = if include_audio {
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
            (!audio_filters.is_empty()).then(|| audio_filters.join(","))
        } else {
            None
        };

        let mut spec = TranscodeSpec {
            start_secs,
            duration_secs,
            video_filtergraph: (!video_filters.is_empty()).then(|| video_filters.join(",")),
            audio_filtergraph,
            audio_optional: false,
            expected_duration_secs,
            track_progress: true,
            ..TranscodeSpec::default()
        };

        apply_video_encoder_spec(
            &mut spec,
            self.output_format,
            QualitySetting::Preset(self.quality),
            include_audio,
        );

        VideoEditJobSpec::Transcode(Box::new(spec))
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

pub fn spawn_video_probe(
    request_id: u64,
    input: PathBuf,
    tx: Sender<ProbeEvent>,
    notifier: UiNotifier,
) {
    thread::spawn(move || {
        let event = probe_video_sync(request_id, &input);
        if tx.send(event).is_ok() {
            notifier.notify();
        }
    });
}

fn probe_video_sync(request_id: u64, input: &Path) -> ProbeEvent {
    let source_format = detect_video_format(input).unwrap_or(OutputFormat::Mp4);
    let result = media_ffi::probe(input)
        .map_err(|error| error.to_string())
        .and_then(|info| metadata_from_probe_info(info, source_format));
    ProbeEvent::Finished { request_id, result }
}

fn metadata_from_probe_info(
    info: ProbeInfo,
    source_format: OutputFormat,
) -> Result<VideoMetadata, String> {
    if !info.has_video {
        return Err("no video stream found in file".to_owned());
    }
    let Some(duration_secs) = info.duration_secs else {
        return Err("could not determine video duration".to_owned());
    };
    Ok(VideoMetadata {
        duration_secs,
        width: info.width,
        height: info.height,
        has_audio: info.has_audio,
        source_format,
    })
}

pub fn spawn_thumbnail_extract(
    request_id: u64,
    slot: ThumbnailSlot,
    input: PathBuf,
    timestamp_secs: f64,
    duration_secs: f64,
    tx: Sender<ThumbnailEvent>,
    notifier: UiNotifier,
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
            notifier.notify();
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

fn extract_thumbnail_sync(
    input: &Path,
    timestamp_secs: f64,
    duration_secs: f64,
) -> Result<ThumbnailFrame, String> {
    let seek_secs = clamp_thumbnail_seek(timestamp_secs, duration_secs);
    let rgba = media_ffi::thumbnail(
        input,
        seek_secs,
        THUMBNAIL_WIDTH as u32,
        THUMBNAIL_HEIGHT as u32,
    )
    .map_err(|error| error.to_string())?;
    if rgba.len() != THUMBNAIL_RGBA_BYTES {
        return Err("failed to extract preview frame".to_owned());
    }
    Ok(ThumbnailFrame {
        width: THUMBNAIL_WIDTH,
        height: THUMBNAIL_HEIGHT,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use crate::media_ffi::KvOption;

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
    fn converts_probe_info_and_rejects_missing_video_or_duration() {
        let valid = ProbeInfo {
            duration_secs: Some(83.45),
            width: Some(1920),
            height: Some(1080),
            rotation_degrees: 0,
            has_video: true,
            has_audio: true,
            audio_sample_rate: Some(48_000),
            audio_channels: Some(2),
            video_fps: Some(30.0),
            format_name: "mov,mp4,m4a,3gp,3g2,mj2".to_owned(),
            video_codec: Some("h264".to_owned()),
            audio_codec: Some("aac".to_owned()),
            video_pix_fmt: Some("yuv420p".to_owned()),
        };
        let metadata = metadata_from_probe_info(valid.clone(), OutputFormat::Mp4)
            .expect("valid probe metadata");
        assert_approx(metadata.duration_secs, 83.45);
        assert_eq!(metadata.width, Some(1920));
        assert_eq!(metadata.height, Some(1080));
        assert!(metadata.has_audio);
        assert_eq!(metadata.source_format, OutputFormat::Mp4);

        let audio_only = ProbeInfo {
            has_video: false,
            width: None,
            height: None,
            ..valid.clone()
        };
        assert!(metadata_from_probe_info(audio_only, OutputFormat::Mp4).is_err());

        let unknown_duration = ProbeInfo {
            duration_secs: None,
            ..valid
        };
        assert!(metadata_from_probe_info(unknown_duration, OutputFormat::Webm).is_err());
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
    fn builds_lossless_stream_copy_spec_for_trimmed_mp4_and_mkv() {
        let mp4_meta = sample_metadata(OutputFormat::Mp4, true);
        let mut settings = VideoEditSettings::for_metadata(&mp4_meta, None);
        settings.start_secs = 5.5;
        settings.end_secs = 20.0;

        let VideoEditJobSpec::Remux(remux) = settings.build_job_spec(&mp4_meta) else {
            panic!("expected RemuxSpec for trimmed mp4");
        };
        assert_eq!(remux.output_format_name, None);
        assert_approx(remux.start_secs.expect("start_secs"), 5.5);
        assert_approx(remux.duration_secs.expect("duration_secs"), 14.5);
        assert!(remux.include_audio);
        assert!(remux.faststart);
        assert_approx(
            remux.expected_duration_secs.expect("expected_duration"),
            14.5,
        );

        let mkv_meta = sample_metadata(OutputFormat::Mkv, true);
        let mut mkv_settings = VideoEditSettings::for_metadata(&mkv_meta, None);
        mkv_settings.end_secs = 12.0;

        let VideoEditJobSpec::Remux(mkv_remux) = mkv_settings.build_job_spec(&mkv_meta) else {
            panic!("expected RemuxSpec for trimmed mkv");
        };
        assert_eq!(mkv_remux.start_secs, None);
        assert_approx(mkv_remux.duration_secs.expect("duration_secs"), 12.0);
        assert!(mkv_remux.include_audio);
        assert!(!mkv_remux.faststart);
    }

    #[test]
    fn builds_reencode_spec_for_trim_speed_and_volume() {
        let meta = sample_metadata(OutputFormat::Mp4, true);
        let mut settings = VideoEditSettings::for_metadata(&meta, None);
        settings.start_secs = 2.0;
        settings.end_secs = 12.0;
        settings.volume_percent = 150;
        settings.speed = SpeedPreset::X2;
        settings.quality = QualityPreset::High;

        let VideoEditJobSpec::Transcode(spec) = settings.build_job_spec(&meta) else {
            panic!("expected TranscodeSpec for re-encoded edit");
        };
        assert_approx(spec.start_secs.expect("start"), 2.0);
        assert_approx(spec.duration_secs.expect("duration"), 10.0);
        assert_approx(spec.expected_duration_secs.expect("expected"), 5.0);
        assert_eq!(spec.video_filtergraph.as_deref(), Some("setpts=PTS/2"));
        assert_eq!(
            spec.audio_filtergraph.as_deref(),
            Some("volume=1.50,atempo=2")
        );
        assert_eq!(spec.video_codec.as_deref(), Some("libx264"));
        assert_eq!(spec.video_pix_fmt.as_deref(), Some("yuv420p"));
        assert_eq!(
            spec.video_opts,
            vec![
                KvOption::new("preset", "veryfast"),
                KvOption::new("crf", "18"),
            ]
        );
        assert_eq!(spec.audio_codec.as_deref(), Some("aac"));
        assert_eq!(spec.audio_bitrate, Some(192_000));
        assert!(!spec.audio_optional);
        assert_eq!(
            spec.muxer_opts,
            vec![KvOption::new("movflags", "+faststart")]
        );
        assert!(spec.track_progress);
    }

    #[test]
    fn builds_muted_zero_volume_and_no_audio_specs_without_audio_filters() {
        let meta_with_audio = sample_metadata(OutputFormat::Mp4, true);
        let mut muted = VideoEditSettings::for_metadata(&meta_with_audio, None);
        muted.muted = true;
        muted.speed = SpeedPreset::X05;

        let VideoEditJobSpec::Transcode(muted_spec) = muted.build_job_spec(&meta_with_audio) else {
            panic!("expected TranscodeSpec for muted edit");
        };
        assert_eq!(muted_spec.start_secs, None);
        assert_eq!(muted_spec.duration_secs, None);
        assert_eq!(
            muted_spec.video_filtergraph.as_deref(),
            Some("setpts=PTS/0.5")
        );
        assert_eq!(muted_spec.audio_codec, None);
        assert_eq!(muted_spec.audio_filtergraph, None);
        assert_eq!(muted_spec.audio_bitrate, None);
        assert_eq!(
            muted_spec.muxer_opts,
            vec![KvOption::new("movflags", "+faststart")]
        );

        let mut zero_vol = VideoEditSettings::for_metadata(&meta_with_audio, None);
        zero_vol.volume_percent = 0;
        let VideoEditJobSpec::Transcode(zero_vol_spec) = zero_vol.build_job_spec(&meta_with_audio)
        else {
            panic!("expected TranscodeSpec for zero-volume edit");
        };
        assert_eq!(zero_vol_spec.audio_codec, None);
        assert_eq!(zero_vol_spec.audio_filtergraph, None);

        let silent_meta = sample_metadata(OutputFormat::Webm, false);
        let mut silent_edit = VideoEditSettings::for_metadata(&silent_meta, None);
        silent_edit.speed = SpeedPreset::X15;
        let VideoEditJobSpec::Transcode(silent_spec) = silent_edit.build_job_spec(&silent_meta)
        else {
            panic!("expected TranscodeSpec for silent webm edit");
        };
        assert_eq!(
            silent_spec.video_filtergraph.as_deref(),
            Some("setpts=PTS/1.5")
        );
        assert_eq!(silent_spec.video_codec.as_deref(), Some("libvpx-vp9"));
        assert_eq!(silent_spec.video_bitrate, Some(0));
        assert_eq!(silent_spec.video_opts, vec![KvOption::new("crf", "32")]);
        assert_eq!(silent_spec.audio_codec, None);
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

        let VideoEditJobSpec::Transcode(spec) = settings.build_job_spec(&meta) else {
            panic!("expected TranscodeSpec");
        };
        assert_eq!(
            spec.video_filtergraph.as_deref(),
            Some(
                "transpose=1,hflip,vflip,crop='if(gt(iw/ih,9/16),ih*9/16,iw)':'if(gt(iw/ih,9/16),ih,iw*16/9)':'(iw-ow)/2':'(ih-oh)/2',scale='trunc(iw/2)*2':'trunc(ih/2)*2',setpts=PTS/1.25"
            )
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
            let VideoEditJobSpec::Transcode(case_spec) = case_settings.build_job_spec(&meta) else {
                panic!("expected TranscodeSpec");
            };
            assert_eq!(case_spec.video_filtergraph.as_deref(), Some(expected_vf));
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

        let VideoEditJobSpec::Transcode(spec) = settings.build_job_spec(&odd_meta) else {
            panic!("expected TranscodeSpec");
        };
        assert_eq!(
            spec.video_filtergraph.as_deref(),
            Some("scale='trunc(iw/2)*2':'trunc(ih/2)*2'")
        );
        assert_eq!(spec.audio_codec, None);
    }

    #[test]
    fn thumbnail_seek_clamping_handles_boundaries() {
        assert_approx(clamp_thumbnail_seek(0.0, 10.0), 0.0);
        assert_approx(clamp_thumbnail_seek(10.0, 10.0), 9.9);
        assert_approx(clamp_thumbnail_seek(-2.0, 10.0), 0.0);
        assert_approx(clamp_thumbnail_seek(0.05, 0.05), 0.0);
        assert_approx(clamp_thumbnail_seek(f64::NAN, 10.0), 0.0);
        assert_approx(clamp_thumbnail_seek(5.0, f64::NAN), 0.0);
    }
}
