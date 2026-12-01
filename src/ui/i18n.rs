use crate::formats::{MediaKind, OutputFormat, QualityPreset};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    ZhCn,
    En,
}

impl Language {
    pub const fn toggle(self) -> Self {
        match self {
            Self::ZhCn => Self::En,
            Self::En => Self::ZhCn,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct Strings {
    // Chrome
    pub tab_convert: &'static str,
    pub tab_video_edit: &'static str,
    pub pin: &'static str,
    pub unpin: &'static str,
    pub theme_system: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub language_toggle: &'static str,
    pub quit: &'static str,
    pub drop_here: &'static str,

    // Convert
    pub files: &'static str,
    pub select_files: &'static str,
    pub add_files: &'static str,
    pub clear: &'static str,
    pub drop_files_hint: &'static str,
    pub output_format: &'static str,
    pub select_format: &'static str,
    pub format_group_video: &'static str,
    pub format_group_gif: &'static str,
    pub format_group_audio: &'static str,
    pub animated_gif: &'static str,
    pub quality: &'static str,
    pub quality_high_visual: &'static str,
    pub quality_high_audio: &'static str,
    pub quality_balanced: &'static str,
    pub quality_small: &'static str,
    pub lossless_copy: &'static str,
    pub output_dir: &'static str,
    pub same_as_source: &'static str,
    pub reset: &'static str,
    pub convert: &'static str,
    pub media_files: &'static str,

    // Edit
    pub select_video: &'static str,
    pub video_files: &'static str,
    pub drop_video_hint: &'static str,
    pub probing_video: &'static str,
    pub has_audio: &'static str,
    pub no_audio: &'static str,
    pub trim: &'static str,
    pub trim_start: &'static str,
    pub trim_end: &'static str,
    pub clip_duration: &'static str,
    pub preview_loading: &'static str,
    pub preview_unavailable: &'static str,
    pub audio_and_speed: &'static str,
    pub volume: &'static str,
    pub mute: &'static str,
    pub speed: &'static str,
    pub transform_and_crop: &'static str,
    pub rotation: &'static str,
    pub rotate_0: &'static str,
    pub rotate_90: &'static str,
    pub rotate_180: &'static str,
    pub rotate_270: &'static str,
    pub flip_h: &'static str,
    pub flip_v: &'static str,
    pub crop: &'static str,
    pub crop_original: &'static str,
    pub crop_16_9: &'static str,
    pub crop_9_16: &'static str,
    pub crop_1_1: &'static str,
    pub crop_4_3: &'static str,
    pub original_tag: &'static str,
    pub fast_lossless_trim: &'static str,
    pub reencode_required: &'static str,
    pub export_clip: &'static str,

    // Status & Errors
    pub converting: &'static str,
    pub exporting_clip: &'static str,
    pub cancel: &'static str,
    pub cancelling: &'static str,
    pub completed: &'static str,
    pub partially_completed: &'static str,
    pub cancelled: &'static str,
    pub open_folder: &'static str,
    pub new_conversion: &'static str,
    pub new_edit: &'static str,
    pub close: &'static str,
    pub back: &'static str,
    pub conversion_failed: &'static str,
    pub unsupported_format: &'static str,
    pub not_a_file: &'static str,
    pub mixed_media_types: &'static str,
    pub single_video_only: &'static str,
    pub video_only: &'static str,
    pub ffmpeg_not_found: &'static str,
}

const ZH_CN: Strings = Strings {
    tab_convert: "格式转换",
    tab_video_edit: "视频剪辑",
    pin: "置顶",
    unpin: "取消置顶",
    theme_system: "跟随系统",
    theme_light: "浅色",
    theme_dark: "深色",
    language_toggle: "EN",
    quit: "退出 Forma",
    drop_here: "松开以添加文件",

    files: "文件",
    select_files: "选择文件",
    add_files: "添加",
    clear: "清空",
    drop_files_hint: "拖放图片、视频或音频到此处",
    output_format: "输出格式",
    select_format: "选择格式",
    format_group_video: "视频",
    format_group_gif: "GIF",
    format_group_audio: "提取音频",
    animated_gif: "GIF 动图",
    quality: "质量",
    quality_high_visual: "高画质",
    quality_high_audio: "高音质",
    quality_balanced: "均衡",
    quality_small: "小体积",
    lossless_copy: "无损直出",
    output_dir: "输出目录",
    same_as_source: "源文件同目录",
    reset: "重置",
    convert: "开始转换",
    media_files: "媒体文件",

    select_video: "选择视频",
    video_files: "视频文件",
    drop_video_hint: "拖放视频（MP4 / MKV / WEBM / MOV / AVI）",
    probing_video: "正在读取视频信息…",
    has_audio: "有音轨",
    no_audio: "无音轨",
    trim: "裁剪",
    trim_start: "起点",
    trim_end: "终点",
    clip_duration: "片段时长",
    preview_loading: "加载中…",
    preview_unavailable: "无预览",
    audio_and_speed: "音频与倍速",
    volume: "音量",
    mute: "静音",
    speed: "倍速",
    transform_and_crop: "画面与裁切",
    rotation: "旋转",
    rotate_0: "0°",
    rotate_90: "90°",
    rotate_180: "180°",
    rotate_270: "270°",
    flip_h: "水平翻转",
    flip_v: "垂直翻转",
    crop: "裁切",
    crop_original: "原比例",
    crop_16_9: "16:9",
    crop_9_16: "9:16",
    crop_1_1: "1:1",
    crop_4_3: "4:3",
    original_tag: "原格式",
    fast_lossless_trim: "极速无损裁剪",
    reencode_required: "需重新编码",
    export_clip: "导出片段",

    converting: "正在转换",
    exporting_clip: "正在导出",
    cancel: "取消",
    cancelling: "正在取消…",
    completed: "已完成",
    partially_completed: "部分完成",
    cancelled: "已取消",
    open_folder: "打开文件夹",
    new_conversion: "继续转换",
    new_edit: "继续剪辑",
    close: "关闭",
    back: "返回",
    conversion_failed: "转换失败",
    unsupported_format: "不支持的文件格式",
    not_a_file: "所选路径不是文件",
    mixed_media_types: "不能混合不同类型的媒体文件",
    single_video_only: "视频剪辑一次仅支持一个视频",
    video_only: "仅支持视频文件（MP4 / MKV / WEBM / MOV / AVI）",
    ffmpeg_not_found: "Forma 旁或系统 PATH 中未找到 FFmpeg",
};

const EN: Strings = Strings {
    tab_convert: "Convert",
    tab_video_edit: "Video Edit",
    pin: "Pin",
    unpin: "Unpin",
    theme_system: "System",
    theme_light: "Light",
    theme_dark: "Dark",
    language_toggle: "中",
    quit: "Quit Forma",
    drop_here: "Drop files to add",

    files: "Files",
    select_files: "Select files",
    add_files: "Add",
    clear: "Clear",
    drop_files_hint: "Drop images, videos, or audio",
    output_format: "Output format",
    select_format: "Select format",
    format_group_video: "Video",
    format_group_gif: "GIF",
    format_group_audio: "Audio",
    animated_gif: "Animated GIF",
    quality: "Quality",
    quality_high_visual: "High quality",
    quality_high_audio: "High quality",
    quality_balanced: "Balanced",
    quality_small: "Small size",
    lossless_copy: "Lossless copy",
    output_dir: "Output folder",
    same_as_source: "Same as source",
    reset: "Reset",
    convert: "Convert",
    media_files: "Media files",

    select_video: "Select video",
    video_files: "Video files",
    drop_video_hint: "Drop a video (MP4, MKV, WEBM, MOV, AVI)",
    probing_video: "Reading video info…",
    has_audio: "Audio",
    no_audio: "No audio",
    trim: "Trim",
    trim_start: "Start",
    trim_end: "End",
    clip_duration: "Duration",
    preview_loading: "Loading…",
    preview_unavailable: "No preview",
    audio_and_speed: "Audio & Speed",
    volume: "Volume",
    mute: "Mute",
    speed: "Speed",
    transform_and_crop: "Transform & Crop",
    rotation: "Rotate",
    rotate_0: "0°",
    rotate_90: "90°",
    rotate_180: "180°",
    rotate_270: "270°",
    flip_h: "Flip H",
    flip_v: "Flip V",
    crop: "Crop",
    crop_original: "Original",
    crop_16_9: "16:9",
    crop_9_16: "9:16",
    crop_1_1: "1:1",
    crop_4_3: "4:3",
    original_tag: "Orig",
    fast_lossless_trim: "Fast lossless",
    reencode_required: "Re-encodes",
    export_clip: "Export clip",

    converting: "Converting",
    exporting_clip: "Exporting clip",
    cancel: "Cancel",
    cancelling: "Cancelling…",
    completed: "Completed",
    partially_completed: "Partially completed",
    cancelled: "Cancelled",
    open_folder: "Open folder",
    new_conversion: "New conversion",
    new_edit: "New edit",
    close: "Close",
    back: "Back",
    conversion_failed: "Conversion failed",
    unsupported_format: "Unsupported file format",
    not_a_file: "Selected path is not a file",
    mixed_media_types: "Cannot mix different media types",
    single_video_only: "Select one video at a time",
    video_only: "Only video files are supported (MP4, MKV, WEBM, MOV, AVI)",
    ffmpeg_not_found: "FFmpeg not found next to Forma or on PATH",
};

pub fn strings_for(language: Language) -> Strings {
    match language {
        Language::ZhCn => ZH_CN,
        Language::En => EN,
    }
}

pub fn quality_preset_label(
    strings: Strings,
    format: OutputFormat,
    preset: QualityPreset,
) -> &'static str {
    match preset {
        QualityPreset::High => {
            if format.kind() == MediaKind::Audio {
                strings.quality_high_audio
            } else {
                strings.quality_high_visual
            }
        }
        QualityPreset::Standard => strings.quality_balanced,
        QualityPreset::Compact => strings.quality_small,
    }
}

pub fn quality_preset_tooltip(
    language: Language,
    format: OutputFormat,
    input_kind: MediaKind,
    preset: QualityPreset,
) -> Option<&'static str> {
    match format {
        OutputFormat::Mp4 | OutputFormat::Mov | OutputFormat::Mkv => Some(match preset {
            QualityPreset::High => "H.264 CRF 18 · 192 kbps",
            QualityPreset::Standard => "H.264 CRF 23 · 128 kbps",
            QualityPreset::Compact => "H.264 CRF 28 · 96 kbps",
        }),
        OutputFormat::Webm => Some(match preset {
            QualityPreset::High => "VP9 CRF 26 · 160 kbps",
            QualityPreset::Standard => "VP9 CRF 32 · 128 kbps",
            QualityPreset::Compact => "VP9 CRF 38 · 96 kbps",
        }),
        OutputFormat::Avi => Some(match preset {
            QualityPreset::High => "MPEG-4 Q3 · 192 kbps",
            QualityPreset::Standard => "MPEG-4 Q5 · 128 kbps",
            QualityPreset::Compact => "MPEG-4 Q8 · 96 kbps",
        }),
        OutputFormat::Gif if input_kind == MediaKind::Video => Some(match (language, preset) {
            (Language::ZhCn, QualityPreset::High) => "≤720px · 15fps · 256 色",
            (Language::ZhCn, QualityPreset::Standard) => "≤480px · 12fps · 192 色",
            (Language::ZhCn, QualityPreset::Compact) => "≤360px · 8fps · 128 色",
            (Language::En, QualityPreset::High) => "≤720px · 15fps · 256 colors",
            (Language::En, QualityPreset::Standard) => "≤480px · 12fps · 192 colors",
            (Language::En, QualityPreset::Compact) => "≤360px · 8fps · 128 colors",
        }),
        OutputFormat::Jpg => Some(match preset {
            QualityPreset::High => "JPG Q2",
            QualityPreset::Standard => "JPG Q5",
            QualityPreset::Compact => "JPG Q10",
        }),
        OutputFormat::Webp => Some(match preset {
            QualityPreset::High => "WebP 90%",
            QualityPreset::Standard => "WebP 75%",
            QualityPreset::Compact => "WebP 55%",
        }),
        OutputFormat::Mp3 => Some(match preset {
            QualityPreset::High => "MP3 320 kbps",
            QualityPreset::Standard => "MP3 192 kbps",
            QualityPreset::Compact => "MP3 128 kbps",
        }),
        OutputFormat::M4a => Some(match preset {
            QualityPreset::High => "AAC 256 kbps",
            QualityPreset::Standard => "AAC 192 kbps",
            QualityPreset::Compact => "AAC 128 kbps",
        }),
        OutputFormat::Ogg => Some(match preset {
            QualityPreset::High => "Vorbis Q7",
            QualityPreset::Standard => "Vorbis Q5",
            QualityPreset::Compact => "Vorbis Q3",
        }),
        OutputFormat::Opus => Some(match preset {
            QualityPreset::High => "Opus 192 kbps",
            QualityPreset::Standard => "Opus 128 kbps",
            QualityPreset::Compact => "Opus 96 kbps",
        }),
        OutputFormat::Png
        | OutputFormat::Bmp
        | OutputFormat::Tiff
        | OutputFormat::Wav
        | OutputFormat::Flac
        | OutputFormat::Gif => None,
    }
}

pub fn format_file_count(language: Language, count: usize) -> String {
    match language {
        Language::ZhCn => format!("{count} 个文件"),
        Language::En => {
            if count == 1 {
                "1 file".to_owned()
            } else {
                format!("{count} files")
            }
        }
    }
}

pub fn format_batch_progress(language: Language, current_1based: usize, total: usize) -> String {
    match language {
        Language::ZhCn => format!("第 {current_1based} / {total} 个"),
        Language::En => format!("{current_1based} of {total}"),
    }
}

pub fn format_completed_count(language: Language, succeeded: usize, total: usize) -> String {
    match language {
        Language::ZhCn => {
            if succeeded == total {
                format!("共 {total} 个文件")
            } else {
                format!("已完成 {succeeded} / {total} 个文件")
            }
        }
        Language::En => {
            if succeeded == total {
                if total == 1 {
                    "1 file".to_owned()
                } else {
                    format!("{total} files")
                }
            } else {
                format!("{succeeded} of {total} completed")
            }
        }
    }
}

pub fn format_failed_count(language: Language, failed: usize) -> String {
    match language {
        Language::ZhCn => format!("{failed} 个失败"),
        Language::En => format!("{failed} failed"),
    }
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;

    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / KB)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / MB)
    } else {
        format!("{:.2} GB", bytes as f64 / GB)
    }
}

/// Unicode character-safe middle truncation that preserves the file extension when space permits.
pub fn truncate_filename(name: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }

    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars {
        return name.to_owned();
    }

    if max_chars == 1 {
        return "…".to_owned();
    }

    let available = max_chars - 1;

    // Look for a reasonable file extension (last '.', not leading dotfile, not trailing '.', <= 8 chars).
    let ext_start = chars
        .iter()
        .rposition(|&ch| ch == '.')
        .filter(|&idx| idx > 0 && idx + 1 < chars.len() && chars.len() - idx <= 8);

    if let Some(dot_idx) = ext_start {
        let ext = &chars[dot_idx..];
        let ext_len = ext.len();
        if ext_len < available {
            let stem = &chars[..dot_idx];
            let stem_budget = available - ext_len;
            let (prefix_len, stem_tail_len) = if stem_budget <= 4 {
                (stem_budget, 0)
            } else {
                let prefix = (stem_budget * 2).div_ceil(3);
                (prefix, stem_budget - prefix)
            };

            let mut out = String::with_capacity(name.len());
            out.extend(stem[..prefix_len].iter());
            out.push('…');
            if stem_tail_len > 0 {
                out.extend(stem[stem.len() - stem_tail_len..].iter());
            }
            out.extend(ext.iter());
            return out;
        }
    }

    let prefix_len = available.div_ceil(2);
    let suffix_len = available - prefix_len;
    let mut out = String::with_capacity(name.len());
    out.extend(chars[..prefix_len].iter());
    out.push('…');
    out.extend(chars[chars.len() - suffix_len..].iter());
    out
}

#[cfg(test)]
mod tests {
    use crate::formats::{
        AUDIO_FORMATS, IMAGE_FORMATS, MediaKind, OutputFormat, QUALITY_PRESETS, QualityPreset,
        VIDEO_OUTPUT_FORMATS,
    };

    use super::{
        Language, format_batch_progress, format_completed_count, format_failed_count,
        format_file_count, format_file_size, quality_preset_label, quality_preset_tooltip,
        strings_for, truncate_filename,
    };

    #[test]
    fn language_toggles_between_zh_and_en() {
        assert_eq!(Language::default(), Language::ZhCn);
        assert_eq!(Language::ZhCn.toggle(), Language::En);
        assert_eq!(Language::En.toggle(), Language::ZhCn);
        assert_eq!(strings_for(Language::ZhCn).tab_convert, "格式转换");
        assert_eq!(strings_for(Language::En).tab_convert, "Convert");
    }

    #[test]
    fn format_file_size_covers_all_units() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1023), "1023 B");
        assert_eq!(format_file_size(1024), "1.0 KB");
        assert_eq!(format_file_size(1536), "1.5 KB");
        assert_eq!(format_file_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_file_size(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
        assert_eq!(format_file_size(1024 * 1024 * 1024), "1.00 GB");
        assert_eq!(
            format_file_size(2 * 1024 * 1024 * 1024 + 512 * 1024 * 1024),
            "2.50 GB"
        );
    }

    #[test]
    fn truncate_filename_preserves_extension_and_handles_unicode() {
        assert_eq!(truncate_filename("short.mp4", 20), "short.mp4");
        assert_eq!(truncate_filename("exact10.mp4", 11), "exact10.mp4");

        let ascii = truncate_filename("my_very_long_vacation_video_2026.mp4", 20);
        assert_eq!(ascii.chars().count(), 20);
        assert!(ascii.ends_with(".mp4"));
        assert!(ascii.contains('…'));
        assert!(ascii.starts_with("my_very"));

        let cjk = truncate_filename("测试视频文件_最终剪辑导出版本_2026.mp4", 16);
        assert_eq!(cjk.chars().count(), 16);
        assert!(cjk.ends_with(".mp4"));
        assert!(cjk.contains('…'));
        assert!(cjk.starts_with("测试视频"));

        let emoji = truncate_filename("🎬旅行记录_东京夜景合集_最终版.webm", 14);
        assert_eq!(emoji.chars().count(), 14);
        assert!(emoji.ends_with(".webm"));
        assert!(emoji.contains('…'));
    }

    #[test]
    fn truncate_filename_handles_edge_cases() {
        assert_eq!(truncate_filename("anything.mp4", 0), "");
        assert_eq!(truncate_filename("anything.mp4", 1), "…");
        assert_eq!(truncate_filename("abcdefghij.mp4", 4), "ab…4");

        let no_ext = truncate_filename("file_without_extension_name", 12);
        assert_eq!(no_ext.chars().count(), 12);
        assert!(no_ext.contains('…'));

        let dotfile = truncate_filename(".very_long_hidden_configuration", 12);
        assert_eq!(dotfile.chars().count(), 12);
        assert!(dotfile.starts_with('.'));
        assert!(dotfile.contains('…'));
    }

    #[test]
    fn bilingual_count_formatters_produce_concise_copy() {
        assert_eq!(format_file_count(Language::ZhCn, 3), "3 个文件");
        assert_eq!(format_file_count(Language::En, 1), "1 file");
        assert_eq!(format_file_count(Language::En, 3), "3 files");
        assert_eq!(format_batch_progress(Language::ZhCn, 2, 5), "第 2 / 5 个");
        assert_eq!(format_batch_progress(Language::En, 2, 5), "2 of 5");
        assert_eq!(format_completed_count(Language::ZhCn, 4, 4), "共 4 个文件");
        assert_eq!(
            format_completed_count(Language::ZhCn, 3, 4),
            "已完成 3 / 4 个文件"
        );
        assert_eq!(format_completed_count(Language::En, 1, 1), "1 file");
        assert_eq!(
            format_completed_count(Language::En, 2, 4),
            "2 of 4 completed"
        );
        assert_eq!(format_failed_count(Language::ZhCn, 2), "2 个失败");
        assert_eq!(format_failed_count(Language::En, 2), "2 failed");
    }

    #[test]
    fn quality_preset_labels_distinguish_visual_and_audio_formats() {
        let zh = strings_for(Language::ZhCn);
        let en = strings_for(Language::En);

        assert_eq!(zh.lossless_copy, "无损直出");
        assert_eq!(en.lossless_copy, "Lossless copy");

        for visual in [OutputFormat::Jpg, OutputFormat::Mp4, OutputFormat::Gif] {
            assert_eq!(
                quality_preset_label(zh, visual, QualityPreset::High),
                "高画质"
            );
            assert_eq!(
                quality_preset_label(zh, visual, QualityPreset::Standard),
                "均衡"
            );
            assert_eq!(
                quality_preset_label(zh, visual, QualityPreset::Compact),
                "小体积"
            );

            assert_eq!(
                quality_preset_label(en, visual, QualityPreset::High),
                "High quality"
            );
            assert_eq!(
                quality_preset_label(en, visual, QualityPreset::Standard),
                "Balanced"
            );
            assert_eq!(
                quality_preset_label(en, visual, QualityPreset::Compact),
                "Small size"
            );
        }

        for audio in [
            OutputFormat::Mp3,
            OutputFormat::M4a,
            OutputFormat::Ogg,
            OutputFormat::Opus,
        ] {
            assert_eq!(
                quality_preset_label(zh, audio, QualityPreset::High),
                "高音质"
            );
            assert_eq!(
                quality_preset_label(zh, audio, QualityPreset::Standard),
                "均衡"
            );
            assert_eq!(
                quality_preset_label(zh, audio, QualityPreset::Compact),
                "小体积"
            );

            assert_eq!(
                quality_preset_label(en, audio, QualityPreset::High),
                "High quality"
            );
            assert_eq!(
                quality_preset_label(en, audio, QualityPreset::Standard),
                "Balanced"
            );
            assert_eq!(
                quality_preset_label(en, audio, QualityPreset::Compact),
                "Small size"
            );
        }
    }

    #[test]
    fn quality_preset_tooltips_match_encoding_specs_and_lossless_absence() {
        for format in [OutputFormat::Mp4, OutputFormat::Mov, OutputFormat::Mkv] {
            assert_eq!(
                quality_preset_tooltip(
                    Language::ZhCn,
                    format,
                    MediaKind::Video,
                    QualityPreset::High
                ),
                Some("H.264 CRF 18 · 192 kbps")
            );
            assert_eq!(
                quality_preset_tooltip(
                    Language::En,
                    format,
                    MediaKind::Video,
                    QualityPreset::Standard
                ),
                Some("H.264 CRF 23 · 128 kbps")
            );
            assert_eq!(
                quality_preset_tooltip(
                    Language::ZhCn,
                    format,
                    MediaKind::Video,
                    QualityPreset::Compact
                ),
                Some("H.264 CRF 28 · 96 kbps")
            );
        }

        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Webm,
                MediaKind::Video,
                QualityPreset::High
            ),
            Some("VP9 CRF 26 · 160 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Webm,
                MediaKind::Video,
                QualityPreset::Standard
            ),
            Some("VP9 CRF 32 · 128 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Webm,
                MediaKind::Video,
                QualityPreset::Compact
            ),
            Some("VP9 CRF 38 · 96 kbps")
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::ZhCn,
                OutputFormat::Avi,
                MediaKind::Video,
                QualityPreset::High
            ),
            Some("MPEG-4 Q3 · 192 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::ZhCn,
                OutputFormat::Avi,
                MediaKind::Video,
                QualityPreset::Standard
            ),
            Some("MPEG-4 Q5 · 128 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::ZhCn,
                OutputFormat::Avi,
                MediaKind::Video,
                QualityPreset::Compact
            ),
            Some("MPEG-4 Q8 · 96 kbps")
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::ZhCn,
                OutputFormat::Gif,
                MediaKind::Video,
                QualityPreset::High
            ),
            Some("≤720px · 15fps · 256 色")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::ZhCn,
                OutputFormat::Gif,
                MediaKind::Video,
                QualityPreset::Standard
            ),
            Some("≤480px · 12fps · 192 色")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::ZhCn,
                OutputFormat::Gif,
                MediaKind::Video,
                QualityPreset::Compact
            ),
            Some("≤360px · 8fps · 128 色")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Gif,
                MediaKind::Video,
                QualityPreset::High
            ),
            Some("≤720px · 15fps · 256 colors")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Gif,
                MediaKind::Video,
                QualityPreset::Standard
            ),
            Some("≤480px · 12fps · 192 colors")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Gif,
                MediaKind::Video,
                QualityPreset::Compact
            ),
            Some("≤360px · 8fps · 128 colors")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::ZhCn,
                OutputFormat::Gif,
                MediaKind::Image,
                QualityPreset::Standard
            ),
            None
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Jpg,
                MediaKind::Image,
                QualityPreset::High
            ),
            Some("JPG Q2")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Jpg,
                MediaKind::Image,
                QualityPreset::Standard
            ),
            Some("JPG Q5")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Jpg,
                MediaKind::Image,
                QualityPreset::Compact
            ),
            Some("JPG Q10")
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Webp,
                MediaKind::Image,
                QualityPreset::High
            ),
            Some("WebP 90%")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Webp,
                MediaKind::Image,
                QualityPreset::Standard
            ),
            Some("WebP 75%")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Webp,
                MediaKind::Image,
                QualityPreset::Compact
            ),
            Some("WebP 55%")
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Mp3,
                MediaKind::Audio,
                QualityPreset::High
            ),
            Some("MP3 320 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Mp3,
                MediaKind::Video,
                QualityPreset::Standard
            ),
            Some("MP3 192 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Mp3,
                MediaKind::Audio,
                QualityPreset::Compact
            ),
            Some("MP3 128 kbps")
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::M4a,
                MediaKind::Audio,
                QualityPreset::High
            ),
            Some("AAC 256 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::M4a,
                MediaKind::Audio,
                QualityPreset::Standard
            ),
            Some("AAC 192 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::M4a,
                MediaKind::Audio,
                QualityPreset::Compact
            ),
            Some("AAC 128 kbps")
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Ogg,
                MediaKind::Audio,
                QualityPreset::High
            ),
            Some("Vorbis Q7")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Ogg,
                MediaKind::Audio,
                QualityPreset::Standard
            ),
            Some("Vorbis Q5")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Ogg,
                MediaKind::Audio,
                QualityPreset::Compact
            ),
            Some("Vorbis Q3")
        );

        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Opus,
                MediaKind::Audio,
                QualityPreset::High
            ),
            Some("Opus 192 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Opus,
                MediaKind::Audio,
                QualityPreset::Standard
            ),
            Some("Opus 128 kbps")
        );
        assert_eq!(
            quality_preset_tooltip(
                Language::En,
                OutputFormat::Opus,
                MediaKind::Audio,
                QualityPreset::Compact
            ),
            Some("Opus 96 kbps")
        );

        for language in [Language::ZhCn, Language::En] {
            for preset in QUALITY_PRESETS {
                for (input_kind, formats) in [
                    (MediaKind::Image, IMAGE_FORMATS),
                    (MediaKind::Video, VIDEO_OUTPUT_FORMATS),
                    (MediaKind::Audio, AUDIO_FORMATS),
                ] {
                    for format in formats {
                        assert_eq!(
                            quality_preset_tooltip(language, *format, input_kind, *preset)
                                .is_some(),
                            format.supports_quality(input_kind),
                            "{language:?} {input_kind:?} -> {} ({preset:?})",
                            format.label()
                        );
                    }
                }
            }
        }
    }
}
