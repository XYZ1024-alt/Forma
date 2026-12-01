use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use eframe::egui::{
    self, Align, FontData, FontDefinitions, FontFamily, FontId, Layout, ProgressBar, TextStyle,
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, Rect, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use winit::dpi::{PhysicalPosition, PhysicalSize};

#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

use crate::{
    conversion::{
        BatchConversionRequest, BatchSummary, ConversionEvent, ConversionFailure, ConversionHandle,
        ConversionItem, VideoEditRequest, spawn_conversion, spawn_video_edit,
    },
    formats::{
        ConversionOptions, MediaKind, OutputFormat, QUALITY_PRESETS, QualityPreset,
        RESOLUTION_PRESETS, ResolutionPreset, SUPPORTED_EXTENSIONS, VIDEO_EXTENSIONS,
        VIDEO_FORMATS, available_output_formats, detect_media_kind, detect_video_format,
    },
    video_edit::{
        CROP_RATIOS, CropRatio, MIN_CLIP_DURATION_SECS, ProbeEvent, ROTATIONS, Rotation,
        SPEED_PRESETS, SpeedPreset, THUMBNAIL_HEIGHT, THUMBNAIL_WIDTH, ThumbnailEvent,
        ThumbnailFrame, ThumbnailSlot, VideoEditSettings, VideoMetadata, format_timestamp,
        parse_timestamp, spawn_thumbnail_extract, spawn_video_probe,
    },
};

const FOCUS_LOSS_GRACE: Duration = Duration::from_secs(2);
const THUMBNAIL_DEBOUNCE: Duration = Duration::from_millis(150);
const THUMBNAIL_SIZE: egui::Vec2 = egui::vec2(THUMBNAIL_WIDTH as f32, THUMBNAIL_HEIGHT as f32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Convert,
    VideoEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    ZhCn,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionError {
    NotAFile,
    UnsupportedFormat,
    MixedMediaTypes,
    SingleVideoOnly,
    VideoOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AppError {
    Selection(SelectionError),
    Conversion(ConversionFailure),
}

#[derive(Debug, Clone, PartialEq)]
struct RunningState {
    current_index: usize,
    total: usize,
    current_input: PathBuf,
    progress: Option<f32>,
    cancelling: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum AppState {
    Idle,
    Running(RunningState),
    Completed {
        summary: BatchSummary,
        action_error: Option<String>,
    },
    Error(AppError),
}

#[derive(Debug)]
enum AppAction {
    SwitchTab(ActiveTab),
    PickFile,
    PickEditVideo,
    AcceptDropped(Vec<PathBuf>),
    RemoveFile(usize),
    ClearFiles,
    ClearEditVideo,
    PickOutputDir,
    ClearOutputDir,
    StartConversion,
    StartVideoEdit,
    CancelConversion,
    OpenFolder,
    NewConversion,
    Hide,
    SetLanguage(Language),
    Back,
}

#[derive(Clone, Copy)]
struct Strings {
    tab_convert: &'static str,
    tab_video_edit: &'static str,
    files: &'static str,
    select_file: &'static str,
    clear: &'static str,
    output_format: &'static str,
    select_format: &'static str,
    format_group_video: &'static str,
    format_group_audio: &'static str,
    animated_gif: &'static str,
    quality: &'static str,
    quality_high: &'static str,
    quality_standard: &'static str,
    quality_compact: &'static str,
    resolution: &'static str,
    resolution_original: &'static str,
    resolution_1080p: &'static str,
    resolution_720p: &'static str,
    resolution_480p: &'static str,
    not_applicable: &'static str,
    output_dir: &'static str,
    same_as_source: &'static str,
    reset: &'static str,
    convert: &'static str,
    converting: &'static str,
    cancel: &'static str,
    cancelling: &'static str,
    completed: &'static str,
    partially_completed: &'static str,
    cancelled: &'static str,
    open_folder: &'static str,
    new_conversion: &'static str,
    close: &'static str,
    back: &'static str,
    conversion_failed: &'static str,
    unsupported_format: &'static str,
    not_a_file: &'static str,
    mixed_media_types: &'static str,
    single_video_only: &'static str,
    video_only: &'static str,
    ffmpeg_not_found: &'static str,
    quit: &'static str,
    media_files: &'static str,
    video_files: &'static str,
    select_video: &'static str,
    video_edit_empty_hint: &'static str,
    probing_video: &'static str,
    has_audio: &'static str,
    no_audio: &'static str,
    preview_start: &'static str,
    preview_end: &'static str,
    preview_loading: &'static str,
    preview_unavailable: &'static str,
    trim_range: &'static str,
    volume: &'static str,
    mute: &'static str,
    speed: &'static str,
    rotation: &'static str,
    crop: &'static str,
    crop_original: &'static str,
    flip_horizontal: &'static str,
    flip_vertical: &'static str,
    format_short: &'static str,
    original_format_tag: &'static str,
    lossless: &'static str,
    fast_lossless_trim: &'static str,
    reencode_required: &'static str,
    export_clip: &'static str,
    exporting_clip: &'static str,
    cancel_edit: &'static str,
    edit_completed: &'static str,
    edit_cancelled: &'static str,
    new_edit: &'static str,
    edit_failed: &'static str,
    language_zh: &'static str,
    language_en: &'static str,
    language_separator: &'static str,
    close_window: &'static str,
}

const ZH_CN: Strings = Strings {
    tab_convert: "格式转换",
    tab_video_edit: "视频剪辑",
    files: "文件",
    select_file: "选择文件",
    clear: "清空",
    output_format: "输出格式",
    select_format: "选择格式",
    format_group_video: "视频",
    format_group_audio: "提取音频",
    animated_gif: "GIF (动图)",
    quality: "质量",
    quality_high: "高",
    quality_standard: "标准",
    quality_compact: "紧凑",
    resolution: "分辨率",
    resolution_original: "原尺寸",
    resolution_1080p: "1080p",
    resolution_720p: "720p",
    resolution_480p: "480p",
    not_applicable: "不适用",
    output_dir: "输出目录",
    same_as_source: "源文件同目录",
    reset: "重置",
    convert: "开始转换",
    converting: "正在转换",
    cancel: "取消转换",
    cancelling: "正在取消…",
    completed: "转换完成",
    partially_completed: "部分完成",
    cancelled: "已取消",
    open_folder: "打开文件夹",
    new_conversion: "继续转换",
    close: "关闭",
    back: "返回",
    conversion_failed: "转换失败",
    unsupported_format: "不支持的文件格式",
    not_a_file: "所选路径不是文件",
    mixed_media_types: "不能混合不同类型的文件",
    single_video_only: "视频剪辑一次只能选择一个视频",
    video_only: "仅支持视频文件（MP4 / MKV / WEBM / MOV / AVI）",
    ffmpeg_not_found: "Forma 旁或系统 PATH 中未找到 FFmpeg",
    quit: "退出 Forma",
    media_files: "媒体文件",
    video_files: "视频文件",
    select_video: "选择视频",
    video_edit_empty_hint: "拖放或选择视频，支持裁剪、音量、倍速、旋转与裁切",
    probing_video: "正在读取视频信息…",
    has_audio: "有音轨",
    no_audio: "无音轨",
    preview_start: "起点",
    preview_end: "终点",
    preview_loading: "读取中…",
    preview_unavailable: "无预览",
    trim_range: "裁剪",
    volume: "音量",
    mute: "静音",
    speed: "倍速",
    rotation: "旋转",
    crop: "裁切",
    crop_original: "原比例",
    flip_horizontal: "水平",
    flip_vertical: "垂直",
    format_short: "格式",
    original_format_tag: "(原格式)",
    lossless: "无损",
    fast_lossless_trim: "极速无损裁剪",
    reencode_required: "需重新编码",
    export_clip: "开始剪辑",
    exporting_clip: "正在导出",
    cancel_edit: "取消导出",
    edit_completed: "导出完成",
    edit_cancelled: "已取消",
    new_edit: "继续剪辑",
    edit_failed: "剪辑失败",
    language_zh: "中文",
    language_en: "EN",
    language_separator: "|",
    close_window: "×",
};

const EN: Strings = Strings {
    tab_convert: "Convert",
    tab_video_edit: "Video Edit",
    files: "Files",
    select_file: "Select files",
    clear: "Clear",
    output_format: "Output format",
    select_format: "Select format",
    format_group_video: "Video",
    format_group_audio: "Extract audio",
    animated_gif: "GIF (Animated)",
    quality: "Quality",
    quality_high: "High",
    quality_standard: "Standard",
    quality_compact: "Compact",
    resolution: "Resolution",
    resolution_original: "Original",
    resolution_1080p: "1080p",
    resolution_720p: "720p",
    resolution_480p: "480p",
    not_applicable: "N/A",
    output_dir: "Output folder",
    same_as_source: "Same as source",
    reset: "Reset",
    convert: "Convert",
    converting: "Converting",
    cancel: "Cancel",
    cancelling: "Cancelling…",
    completed: "Conversion complete",
    partially_completed: "Partially completed",
    cancelled: "Conversion cancelled",
    open_folder: "Open folder",
    new_conversion: "New conversion",
    close: "Close",
    back: "Back",
    conversion_failed: "Conversion failed",
    unsupported_format: "Unsupported file format",
    not_a_file: "Selected path is not a file",
    mixed_media_types: "Cannot mix different media types",
    single_video_only: "Select one video at a time",
    video_only: "Only video files are supported (MP4, MKV, WEBM, MOV, AVI)",
    ffmpeg_not_found: "FFmpeg was not found next to Forma or on PATH",
    quit: "Quit Forma",
    media_files: "Media files",
    video_files: "Video files",
    select_video: "Select video",
    video_edit_empty_hint: "Drop or select a video to trim, adjust volume, speed, rotate, or crop",
    probing_video: "Reading video info…",
    has_audio: "Audio",
    no_audio: "No audio",
    preview_start: "Start",
    preview_end: "End",
    preview_loading: "Loading…",
    preview_unavailable: "No preview",
    trim_range: "Trim",
    volume: "Volume",
    mute: "Mute",
    speed: "Speed",
    rotation: "Rotate",
    crop: "Crop",
    crop_original: "Original",
    flip_horizontal: "H-Flip",
    flip_vertical: "V-Flip",
    format_short: "Format",
    original_format_tag: "(Original)",
    lossless: "Lossless",
    fast_lossless_trim: "Fast lossless",
    reencode_required: "Re-encodes",
    export_clip: "Export clip",
    exporting_clip: "Exporting clip",
    cancel_edit: "Cancel",
    edit_completed: "Export complete",
    edit_cancelled: "Export cancelled",
    new_edit: "Edit another",
    edit_failed: "Video edit failed",
    language_zh: "中文",
    language_en: "EN",
    language_separator: "|",
    close_window: "×",
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MonitorBounds {
    pub position: PhysicalPosition<i32>,
    pub size: PhysicalSize<u32>,
}

pub struct FormaApp {
    active_tab: ActiveTab,
    language: Language,
    selected_files: Vec<PathBuf>,
    media_kind: Option<MediaKind>,
    selected_format: Option<OutputFormat>,
    options: ConversionOptions,
    edit_file: Option<PathBuf>,
    edit_metadata: Option<VideoMetadata>,
    edit_settings: Option<VideoEditSettings>,
    edit_probing: bool,
    edit_start_text: String,
    edit_end_text: String,
    edit_start_thumb: Option<egui::TextureHandle>,
    edit_end_thumb: Option<egui::TextureHandle>,
    edit_start_thumb_loading: bool,
    edit_end_thumb_loading: bool,
    probe_request_id: u64,
    start_thumb_request_id: u64,
    end_thumb_request_id: u64,
    pending_start_thumb: Option<(f64, Instant)>,
    pending_end_thumb: Option<(f64, Instant)>,
    probe_tx: mpsc::Sender<ProbeEvent>,
    probe_rx: mpsc::Receiver<ProbeEvent>,
    thumb_tx: mpsc::Sender<ThumbnailEvent>,
    thumb_rx: mpsc::Receiver<ThumbnailEvent>,
    state: AppState,
    pending_actions: Vec<AppAction>,
    conversion: Option<ConversionHandle>,
    tray_events: mpsc::Receiver<TrayIconEvent>,
    menu_events: mpsc::Receiver<MenuEvent>,
    _tray_icon: TrayIcon,
    quit_item: MenuItem,
    window_visible: bool,
    focused_since_show: bool,
    focus_lost_at: Option<Instant>,
    quit_requested: bool,
    ready_to_close: bool,
    startup_hide_passes: u8,
}

impl FormaApp {
    pub fn new(creation_context: &eframe::CreationContext<'_>, icon: Icon) -> Result<Self> {
        install_fonts(&creation_context.egui_ctx);
        install_style(&creation_context.egui_ctx);

        let quit_item = MenuItem::with_id("quit", ZH_CN.quit, true, None);
        let menu = Menu::new();
        menu.append(&quit_item)
            .context("failed to create the tray menu")?;
        let tray_icon = TrayIconBuilder::new()
            .with_tooltip("Forma")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .context("failed to create the system tray icon")?;

        let (tray_event_tx, tray_events) = mpsc::channel();
        let tray_repaint = creation_context.egui_ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if tray_event_tx.send(event).is_ok() {
                tray_repaint.request_repaint();
            }
        }));

        let (menu_event_tx, menu_events) = mpsc::channel();
        let menu_repaint = creation_context.egui_ctx.clone();
        MenuEvent::set_event_handler(Some(move |event| {
            if menu_event_tx.send(event).is_ok() {
                menu_repaint.request_repaint();
            }
        }));

        let (probe_tx, probe_rx) = mpsc::channel();
        let (thumb_tx, thumb_rx) = mpsc::channel();

        creation_context.egui_ctx.request_repaint();
        Ok(Self {
            active_tab: ActiveTab::Convert,
            language: Language::ZhCn,
            selected_files: Vec::new(),
            media_kind: None,
            selected_format: None,
            options: ConversionOptions::default(),
            edit_file: None,
            edit_metadata: None,
            edit_settings: None,
            edit_probing: false,
            edit_start_text: String::new(),
            edit_end_text: String::new(),
            edit_start_thumb: None,
            edit_end_thumb: None,
            edit_start_thumb_loading: false,
            edit_end_thumb_loading: false,
            probe_request_id: 0,
            start_thumb_request_id: 0,
            end_thumb_request_id: 0,
            pending_start_thumb: None,
            pending_end_thumb: None,
            probe_tx,
            probe_rx,
            thumb_tx,
            thumb_rx,
            state: AppState::Idle,
            pending_actions: Vec::new(),
            conversion: None,
            tray_events,
            menu_events,
            _tray_icon: tray_icon,
            quit_item,
            window_visible: false,
            focused_since_show: false,
            focus_lost_at: None,
            quit_requested: false,
            ready_to_close: false,
            startup_hide_passes: 2,
        })
    }

    fn select_inputs(&mut self, paths: Vec<PathBuf>) {
        match validate_input_paths(paths) {
            Ok((files, media_kind)) => {
                if self.media_kind != Some(media_kind) {
                    self.selected_format = None;
                }
                self.selected_files = files;
                self.media_kind = Some(media_kind);
                self.state = AppState::Idle;
            }
            Err(error) => {
                self.state = AppState::Error(AppError::Selection(error));
            }
        }
    }

    fn select_edit_video(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        match validate_edit_video_paths(paths) {
            Ok(path) => {
                self.clear_edit_video();
                self.edit_file = Some(path.clone());
                self.edit_probing = true;
                self.state = AppState::Idle;
                self.probe_request_id = self.probe_request_id.wrapping_add(1);
                spawn_video_probe(
                    self.probe_request_id,
                    path,
                    self.probe_tx.clone(),
                    ctx.clone(),
                );
            }
            Err(error) => {
                self.state = AppState::Error(AppError::Selection(error));
            }
        }
    }

    fn clear_edit_video(&mut self) {
        self.edit_file = None;
        self.edit_metadata = None;
        self.edit_settings = None;
        self.edit_probing = false;
        self.edit_start_text.clear();
        self.edit_end_text.clear();
        self.edit_start_thumb = None;
        self.edit_end_thumb = None;
        self.edit_start_thumb_loading = false;
        self.edit_end_thumb_loading = false;
        self.pending_start_thumb = None;
        self.pending_end_thumb = None;
        self.probe_request_id = self.probe_request_id.wrapping_add(1);
        self.start_thumb_request_id = self.start_thumb_request_id.wrapping_add(1);
        self.end_thumb_request_id = self.end_thumb_request_id.wrapping_add(1);
    }

    fn dispatch_thumbnail_extract(
        &mut self,
        slot: ThumbnailSlot,
        timestamp_secs: f64,
        duration_secs: f64,
        ctx: &egui::Context,
    ) {
        let Some(input) = self.edit_file.clone() else {
            return;
        };
        let request_id = match slot {
            ThumbnailSlot::Start => {
                self.start_thumb_request_id = self.start_thumb_request_id.wrapping_add(1);
                self.edit_start_thumb_loading = true;
                self.start_thumb_request_id
            }
            ThumbnailSlot::End => {
                self.end_thumb_request_id = self.end_thumb_request_id.wrapping_add(1);
                self.edit_end_thumb_loading = true;
                self.end_thumb_request_id
            }
        };
        spawn_thumbnail_extract(
            request_id,
            slot,
            input,
            timestamp_secs,
            duration_secs,
            self.thumb_tx.clone(),
            ctx.clone(),
        );
    }

    fn schedule_thumbnail_extract(
        &mut self,
        slot: ThumbnailSlot,
        timestamp_secs: f64,
        delay: Duration,
        ctx: &egui::Context,
    ) {
        let scheduled_at = Instant::now() + delay;
        match slot {
            ThumbnailSlot::Start => self.pending_start_thumb = Some((timestamp_secs, scheduled_at)),
            ThumbnailSlot::End => self.pending_end_thumb = Some((timestamp_secs, scheduled_at)),
        }
        if delay.is_zero() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(delay);
        }
    }

    fn handle_probe_events(&mut self, ctx: &egui::Context) {
        let events = self.probe_rx.try_iter().collect::<Vec<_>>();
        for event in events {
            match event {
                ProbeEvent::Finished { request_id, result } => {
                    if request_id != self.probe_request_id {
                        continue;
                    }
                    self.edit_probing = false;
                    match result {
                        Ok(meta) => {
                            let settings = VideoEditSettings::for_metadata(
                                &meta,
                                self.options.output_dir.clone(),
                            );
                            let start_secs = settings.start_secs;
                            let end_secs = settings.end_secs;
                            let duration_secs = meta.duration_secs;
                            self.edit_start_text = format_timestamp(start_secs);
                            self.edit_end_text = format_timestamp(end_secs);
                            self.edit_metadata = Some(meta);
                            self.edit_settings = Some(settings);
                            self.dispatch_thumbnail_extract(
                                ThumbnailSlot::Start,
                                start_secs,
                                duration_secs,
                                ctx,
                            );
                            self.dispatch_thumbnail_extract(
                                ThumbnailSlot::End,
                                end_secs,
                                duration_secs,
                                ctx,
                            );
                        }
                        Err(error) => {
                            self.clear_edit_video();
                            if self.active_tab == ActiveTab::VideoEdit
                                && !matches!(self.state, AppState::Running(_))
                            {
                                self.state = AppState::Error(AppError::Conversion(
                                    ConversionFailure::Other(error),
                                ));
                            }
                        }
                    }
                }
                ProbeEvent::FfmpegNotFound { request_id } => {
                    if request_id != self.probe_request_id {
                        continue;
                    }
                    self.clear_edit_video();
                    if self.active_tab == ActiveTab::VideoEdit
                        && !matches!(self.state, AppState::Running(_))
                    {
                        self.state = AppState::Error(AppError::Conversion(
                            ConversionFailure::FfmpegNotFound,
                        ));
                    }
                }
            }
        }
    }

    fn handle_thumbnail_events(&mut self, ctx: &egui::Context) {
        let events = self.thumb_rx.try_iter().collect::<Vec<_>>();
        for event in events {
            let expected_id = match event.slot {
                ThumbnailSlot::Start => self.start_thumb_request_id,
                ThumbnailSlot::End => self.end_thumb_request_id,
            };
            if event.request_id != expected_id {
                continue;
            }
            match event.slot {
                ThumbnailSlot::Start => {
                    self.edit_start_thumb_loading = false;
                    if let Ok(frame) = event.result {
                        self.edit_start_thumb =
                            texture_from_thumbnail(ctx, "video-edit-start-thumb", frame);
                    }
                }
                ThumbnailSlot::End => {
                    self.edit_end_thumb_loading = false;
                    if let Ok(frame) = event.result {
                        self.edit_end_thumb =
                            texture_from_thumbnail(ctx, "video-edit-end-thumb", frame);
                    }
                }
            }
        }
    }

    fn handle_pending_thumbnails(&mut self, ctx: &egui::Context) {
        let Some(duration_secs) = self.edit_metadata.as_ref().map(|meta| meta.duration_secs) else {
            self.pending_start_thumb = None;
            self.pending_end_thumb = None;
            return;
        };
        let now = Instant::now();
        for slot in [ThumbnailSlot::Start, ThumbnailSlot::End] {
            let pending = match slot {
                ThumbnailSlot::Start => &mut self.pending_start_thumb,
                ThumbnailSlot::End => &mut self.pending_end_thumb,
            };
            if let Some((timestamp_secs, scheduled_at)) = *pending {
                if now >= scheduled_at {
                    *pending = None;
                    self.dispatch_thumbnail_extract(slot, timestamp_secs, duration_secs, ctx);
                } else {
                    ctx.request_repaint_after(scheduled_at.saturating_duration_since(now));
                }
            }
        }
    }

    fn execute_action(
        &mut self,
        action: AppAction,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
    ) {
        match action {
            AppAction::SwitchTab(tab) => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                if self.active_tab != tab {
                    self.active_tab = tab;
                    if !matches!(self.state, AppState::Idle) {
                        self.state = AppState::Idle;
                    }
                }
            }
            AppAction::PickFile => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.focused_since_show = false;
                self.focus_lost_at = None;
                let selected = rfd::FileDialog::new()
                    .add_filter(strings_for(self.language).media_files, SUPPORTED_EXTENSIONS)
                    .pick_files();
                if let Some(window) = frame.winit_window() {
                    window.focus_window();
                }
                if let Some(paths) = selected
                    && !paths.is_empty()
                {
                    self.select_inputs(paths);
                }
            }
            AppAction::PickEditVideo => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.focused_since_show = false;
                self.focus_lost_at = None;
                let selected = rfd::FileDialog::new()
                    .add_filter(strings_for(self.language).video_files, VIDEO_EXTENSIONS)
                    .pick_file();
                if let Some(window) = frame.winit_window() {
                    window.focus_window();
                }
                if let Some(path) = selected {
                    self.select_edit_video(vec![path], ctx);
                }
            }
            AppAction::AcceptDropped(paths) => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.focused_since_show = false;
                self.focus_lost_at = None;
                if let Some(window) = frame.winit_window() {
                    window.focus_window();
                }
                match self.active_tab {
                    ActiveTab::Convert => self.select_inputs(paths),
                    ActiveTab::VideoEdit => self.select_edit_video(paths, ctx),
                }
            }
            AppAction::RemoveFile(index) => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                remove_selected_file(
                    &mut self.selected_files,
                    &mut self.media_kind,
                    &mut self.selected_format,
                    index,
                );
            }
            AppAction::ClearFiles => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.clear_selection();
            }
            AppAction::ClearEditVideo => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.clear_edit_video();
            }
            AppAction::PickOutputDir => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.focused_since_show = false;
                self.focus_lost_at = None;
                let mut dialog = rfd::FileDialog::new();
                if let Some(dir) = self.options.output_dir.as_deref().filter(|d| d.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                let selected = dialog.pick_folder();
                if let Some(window) = frame.winit_window() {
                    window.focus_window();
                }
                if let Some(dir) = selected {
                    self.options.output_dir = Some(dir.clone());
                    if let Some(settings) = &mut self.edit_settings {
                        settings.output_dir = Some(dir);
                    }
                }
            }
            AppAction::ClearOutputDir => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.options.output_dir = None;
                if let Some(settings) = &mut self.edit_settings {
                    settings.output_dir = None;
                }
            }
            AppAction::StartConversion => self.start_conversion(ctx),
            AppAction::StartVideoEdit => self.start_video_edit(ctx),
            AppAction::CancelConversion => {
                if let AppState::Running(running) = &mut self.state
                    && !running.cancelling
                {
                    running.cancelling = true;
                    if let Some(conversion) = &self.conversion {
                        let _ = conversion.cancel();
                    }
                }
            }
            AppAction::OpenFolder => self.open_output_folder(),
            AppAction::NewConversion => self.reset_to_idle(),
            AppAction::Hide => {
                if matches!(self.state, AppState::Completed { .. }) {
                    self.reset_to_idle();
                }
                self.hide_window(frame);
            }
            AppAction::SetLanguage(language) => {
                self.language = language;
                self.quit_item.set_text(strings_for(language).quit);
            }
            AppAction::Back => self.state = AppState::Idle,
        }
    }

    fn start_conversion(&mut self, ctx: &egui::Context) {
        if self.conversion.is_some() || !matches!(self.state, AppState::Idle) {
            return;
        }
        let (Some(media_kind), Some(format)) = (self.media_kind, self.selected_format) else {
            return;
        };
        if self.selected_files.is_empty() {
            return;
        }

        let items = self
            .selected_files
            .iter()
            .cloned()
            .map(|input| ConversionItem {
                input,
                input_kind: media_kind,
            })
            .collect::<Vec<_>>();
        let total = items.len();
        let current_input = items[0].input.clone();

        self.state = AppState::Running(RunningState {
            current_index: 0,
            total,
            current_input,
            progress: None,
            cancelling: false,
        });
        self.conversion = Some(spawn_conversion(
            BatchConversionRequest {
                items,
                format,
                options: self.options.clone(),
            },
            ctx.clone(),
        ));
    }

    fn start_video_edit(&mut self, ctx: &egui::Context) {
        if self.conversion.is_some() || !matches!(self.state, AppState::Idle) || self.edit_probing {
            return;
        }
        let (Some(input), Some(metadata), Some(mut settings)) = (
            self.edit_file.clone(),
            self.edit_metadata.clone(),
            self.edit_settings.clone(),
        ) else {
            return;
        };
        if !settings.is_valid_range(metadata.duration_secs) {
            return;
        }
        settings.output_dir = self.options.output_dir.clone();

        self.state = AppState::Running(RunningState {
            current_index: 0,
            total: 1,
            current_input: input.clone(),
            progress: None,
            cancelling: false,
        });
        self.conversion = Some(spawn_video_edit(
            VideoEditRequest {
                input,
                metadata,
                settings,
            },
            ctx.clone(),
        ));
    }

    fn open_output_folder(&mut self) {
        let AppState::Completed {
            summary,
            action_error,
        } = &mut self.state
        else {
            return;
        };
        let target_dir = match self.active_tab {
            ActiveTab::Convert => self.options.output_dir.as_deref(),
            ActiveTab::VideoEdit => self
                .edit_settings
                .as_ref()
                .and_then(|settings| settings.output_dir.as_deref())
                .or(self.options.output_dir.as_deref()),
        }
        .or_else(|| {
            summary
                .succeeded
                .first()
                .and_then(|(_, output)| output.parent())
        });
        let result = target_dir
            .context("converted output has no parent directory")
            .and_then(|directory| {
                open::that_detached(directory).context("failed to open the output directory")
            });
        *action_error = result.err().map(|error| format!("{error:#}"));
    }

    fn clear_selection(&mut self) {
        self.selected_files.clear();
        self.media_kind = None;
        self.selected_format = None;
    }

    fn reset_to_idle(&mut self) {
        match self.active_tab {
            ActiveTab::Convert => self.clear_selection(),
            ActiveTab::VideoEdit => self.clear_edit_video(),
        }
        self.state = AppState::Idle;
    }

    fn hide_window(&mut self, frame: &eframe::Frame) {
        self.window_visible = false;
        self.focused_since_show = false;
        self.focus_lost_at = None;
        if let Some(window) = frame.winit_window() {
            window.set_visible(false);
        }
    }

    fn show_window(&mut self, tray_rect: Rect, frame: &eframe::Frame) {
        if self.quit_requested {
            return;
        }
        let Some(window) = frame.winit_window() else {
            return;
        };

        let monitors = window
            .available_monitors()
            .map(|monitor| MonitorBounds {
                position: monitor.position(),
                size: monitor.size(),
            })
            .collect::<Vec<_>>();
        let window_size = window.inner_size();
        let position = popup_position(tray_rect, &monitors, window_size, 8).or_else(|| {
            window.primary_monitor().and_then(|monitor| {
                popup_position(
                    tray_rect,
                    &[MonitorBounds {
                        position: monitor.position(),
                        size: monitor.size(),
                    }],
                    window_size,
                    8,
                )
            })
        });
        if let Some(position) = position {
            window.set_outer_position(position);
        }
        window.set_visible(true);
        window.focus_window();
        self.window_visible = true;
        self.focused_since_show = false;
        self.focus_lost_at = None;
    }

    fn handle_tray_events(&mut self, frame: &eframe::Frame) {
        let events = self.tray_events.try_iter().collect::<Vec<_>>();
        for event in events {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                if self.window_visible {
                    self.hide_window(frame);
                } else {
                    self.show_window(rect, frame);
                }
            }
        }
    }

    fn handle_menu_events(&mut self, ctx: &egui::Context) {
        let quit_clicked = self
            .menu_events
            .try_iter()
            .any(|event| event.id.0 == "quit");
        if quit_clicked {
            self.request_quit(ctx);
        }
    }

    fn request_quit(&mut self, ctx: &egui::Context) {
        if self.quit_requested {
            return;
        }
        self.quit_requested = true;
        if let Some(conversion) = &self.conversion {
            if let AppState::Running(running) = &mut self.state {
                running.cancelling = true;
            }
            let _ = conversion.cancel();
        } else {
            self.finish_quit(ctx);
        }
    }

    fn finish_quit(&mut self, ctx: &egui::Context) {
        self.ready_to_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn handle_conversion_events(&mut self, ctx: &egui::Context) {
        let events = self
            .conversion
            .as_ref()
            .map(|conversion| conversion.events.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        let mut terminal = None;

        for event in events {
            match event {
                ConversionEvent::FileStarted {
                    index,
                    total,
                    input,
                } => {
                    if let AppState::Running(running) = &mut self.state {
                        running.current_index = index;
                        running.total = total;
                        running.current_input = input;
                        running.progress = None;
                    }
                }
                ConversionEvent::Progress {
                    index,
                    total,
                    progress,
                } => {
                    if let AppState::Running(running) = &mut self.state {
                        running.current_index = index;
                        running.total = total;
                        running.progress = progress;
                    }
                }
                ConversionEvent::Completed(summary) => terminal = Some(summary),
            }
        }

        let Some(summary) = terminal else {
            return;
        };
        let join_result = self
            .conversion
            .as_mut()
            .context("conversion handle disappeared before completion")
            .and_then(ConversionHandle::join);
        self.conversion = None;

        if self.quit_requested {
            self.finish_quit(ctx);
            return;
        }
        if let Err(error) = join_result {
            self.state = AppState::Error(AppError::Conversion(ConversionFailure::Other(format!(
                "{error:#}"
            ))));
            return;
        }

        self.state = resolve_completed_state(summary);
    }

    fn handle_close_request(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !ctx.input(|input| input.viewport().close_requested()) || self.ready_to_close {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if !self.quit_requested {
            self.hide_window(frame);
        }
    }

    fn handle_focus(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.window_visible {
            return;
        }

        let has_external_files = ctx.input(|input| {
            !input.raw.hovered_files.is_empty() || !input.raw.dropped_files.is_empty()
        });
        match ctx.input(|input| input.viewport().focused) {
            Some(true) => {
                self.focused_since_show = true;
                self.focus_lost_at = None;
            }
            Some(false) if self.focused_since_show => {
                let elapsed = self
                    .focus_lost_at
                    .get_or_insert_with(Instant::now)
                    .elapsed();
                let primary_button_down = primary_mouse_button_down();
                if should_defer_focus_hide(has_external_files, primary_button_down, elapsed) {
                    let repaint_after = if has_external_files || primary_button_down {
                        Duration::from_millis(50)
                    } else {
                        FOCUS_LOSS_GRACE.saturating_sub(elapsed)
                    };
                    ctx.request_repaint_after(repaint_after);
                } else {
                    self.hide_window(frame);
                }
            }
            _ => {}
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.heading("Forma");
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .weak()
                        .size(11.0),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(egui::RichText::new(strings.close_window).size(16.0))
                    .clicked()
                {
                    self.queue_action(ui.ctx(), AppAction::Hide);
                }
                if ui
                    .selectable_label(self.language == Language::En, strings.language_en)
                    .clicked()
                {
                    self.queue_action(ui.ctx(), AppAction::SetLanguage(Language::En));
                }
                ui.label(strings.language_separator);
                if ui
                    .selectable_label(self.language == Language::ZhCn, strings.language_zh)
                    .clicked()
                {
                    self.queue_action(ui.ctx(), AppAction::SetLanguage(Language::ZhCn));
                }
            });
        });
        ui.separator();
    }

    fn render_tabs(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let content_width = ui.available_width();
        let item_spacing_x = ui.spacing().item_spacing.x;
        let tab_width = ((content_width - item_spacing_x) / 2.0).floor();
        let enabled = !matches!(self.state, AppState::Running(_));

        let mut target_tab = None;
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::selectable(
                            self.active_tab == ActiveTab::Convert,
                            strings.tab_convert,
                        )
                        .min_size(egui::vec2(tab_width, 26.0)),
                    )
                    .clicked()
                    && self.active_tab != ActiveTab::Convert
                {
                    target_tab = Some(ActiveTab::Convert);
                }
                if ui
                    .add(
                        egui::Button::selectable(
                            self.active_tab == ActiveTab::VideoEdit,
                            strings.tab_video_edit,
                        )
                        .min_size(egui::vec2(tab_width, 26.0)),
                    )
                    .clicked()
                    && self.active_tab != ActiveTab::VideoEdit
                {
                    target_tab = Some(ActiveTab::VideoEdit);
                }
            });
        });
        if let Some(tab) = target_tab {
            self.queue_action(ui.ctx(), AppAction::SwitchTab(tab));
        }
        ui.separator();
    }

    fn render_controls(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let content_width = ui.available_width();
        let item_spacing_x = ui.spacing().item_spacing.x;

        ui.label(strings.files);
        match self.selected_files.len() {
            0 => {
                if ui
                    .add(
                        egui::Button::new(strings.select_file)
                            .min_size(egui::vec2(content_width, 30.0)),
                    )
                    .clicked()
                {
                    self.queue_action(ui.ctx(), AppAction::PickFile);
                }
            }
            1 => {
                let single_name = display_file_name(&self.selected_files[0]);
                let single_hover = self.selected_files[0].display().to_string();
                let label = truncate_middle(&single_name, 36);
                let clear_width = 30.0;
                let pick_width = (content_width - clear_width - item_spacing_x).max(120.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(label).min_size(egui::vec2(pick_width, 30.0)))
                        .on_hover_text(single_hover)
                        .clicked()
                    {
                        self.queue_action(ui.ctx(), AppAction::PickFile);
                    }
                    if ui
                        .add(
                            egui::Button::new(strings.close_window)
                                .min_size(egui::vec2(clear_width, 30.0)),
                        )
                        .on_hover_text(strings.clear)
                        .clicked()
                    {
                        self.queue_action(ui.ctx(), AppAction::ClearFiles);
                    }
                });
            }
            count => {
                let count_label = format_selected_count(self.language, count);
                let clear_width = 58.0;
                let pick_width = (content_width - clear_width - item_spacing_x).max(120.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(count_label).min_size(egui::vec2(pick_width, 30.0)))
                        .clicked()
                    {
                        self.queue_action(ui.ctx(), AppAction::PickFile);
                    }
                    if ui
                        .add(
                            egui::Button::new(strings.clear)
                                .min_size(egui::vec2(clear_width, 30.0)),
                        )
                        .clicked()
                    {
                        self.queue_action(ui.ctx(), AppAction::ClearFiles);
                    }
                });

                let mut remove_index = None;
                egui::Frame::group(ui.style())
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("selected-files-list")
                            .max_height(64.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (index, path) in self.selected_files.iter().enumerate() {
                                    let full_name = display_file_name(path);
                                    let short_name = truncate_middle(&full_name, 34);
                                    ui.horizontal(|ui| {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ui.small_button(strings.close_window).clicked() {
                                                    remove_index = Some(index);
                                                }
                                                ui.with_layout(
                                                    Layout::left_to_right(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            egui::RichText::new(short_name)
                                                                .size(12.0),
                                                        )
                                                        .on_hover_text(path.display().to_string());
                                                    },
                                                );
                                            },
                                        );
                                    });
                                }
                            });
                    });
                if let Some(index) = remove_index {
                    self.queue_action(ui.ctx(), AppAction::RemoveFile(index));
                }
            }
        }

        ui.add_space(4.0);
        ui.label(strings.output_format);
        let media_kind = self.media_kind;
        let selected_format_text = self
            .selected_format
            .map(|format| format_display_label(format, media_kind, strings))
            .unwrap_or(strings.select_format);
        ui.add_enabled_ui(media_kind.is_some(), |ui| {
            egui::ComboBox::from_id_salt("output-format")
                .selected_text(selected_format_text)
                .width((content_width - 12.0).max(120.0))
                .show_ui(ui, |ui| {
                    let Some(kind) = media_kind else {
                        return;
                    };
                    let formats = available_output_formats(kind);
                    if kind == MediaKind::Video {
                        ui.label(
                            egui::RichText::new(strings.format_group_video)
                                .weak()
                                .size(11.0),
                        );
                        for &format in formats.iter().filter(|format| {
                            format.kind() == MediaKind::Video || format.is_animated_gif(kind)
                        }) {
                            let label = format_display_label(format, Some(kind), strings);
                            ui.selectable_value(&mut self.selected_format, Some(format), label);
                        }
                        ui.separator();
                        ui.label(
                            egui::RichText::new(strings.format_group_audio)
                                .weak()
                                .size(11.0),
                        );
                        for &format in formats
                            .iter()
                            .filter(|format| format.kind() == MediaKind::Audio)
                        {
                            ui.selectable_value(
                                &mut self.selected_format,
                                Some(format),
                                format.label(),
                            );
                        }
                    } else {
                        for &format in formats {
                            ui.selectable_value(
                                &mut self.selected_format,
                                Some(format),
                                format.label(),
                            );
                        }
                    }
                });
        });

        let quality_applicable = match (self.media_kind, self.selected_format) {
            (Some(kind), Some(format)) => format.supports_quality(kind),
            _ => false,
        };
        let resolution_applicable = match (self.media_kind, self.selected_format) {
            (Some(kind), Some(format)) => format.supports_resolution(kind),
            _ => false,
        };
        let has_format = self.media_kind.is_some() && self.selected_format.is_some();
        let quality_text = if has_format && !quality_applicable {
            strings.not_applicable
        } else {
            quality_label(self.options.quality, strings)
        };
        let resolution_text = if (has_format && !resolution_applicable)
            || self.media_kind == Some(MediaKind::Audio)
        {
            strings.not_applicable
        } else {
            resolution_label(self.options.resolution, strings)
        };

        ui.add_space(4.0);
        let col_width = ((content_width - item_spacing_x) / 2.0).floor();
        let half_combo_width = (col_width - 12.0).max(100.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(col_width);
                ui.label(strings.quality);
                ui.add_enabled_ui(quality_applicable, |ui| {
                    egui::ComboBox::from_id_salt("quality-preset")
                        .selected_text(quality_text)
                        .width(half_combo_width)
                        .show_ui(ui, |ui| {
                            for &preset in QUALITY_PRESETS {
                                ui.selectable_value(
                                    &mut self.options.quality,
                                    preset,
                                    quality_label(preset, strings),
                                );
                            }
                        });
                });
            });
            ui.vertical(|ui| {
                ui.set_width(col_width);
                ui.label(strings.resolution);
                ui.add_enabled_ui(resolution_applicable, |ui| {
                    egui::ComboBox::from_id_salt("resolution-preset")
                        .selected_text(resolution_text)
                        .width(half_combo_width)
                        .show_ui(ui, |ui| {
                            for &preset in RESOLUTION_PRESETS {
                                ui.selectable_value(
                                    &mut self.options.resolution,
                                    preset,
                                    resolution_label(preset, strings),
                                );
                            }
                        });
                });
            });
        });

        ui.add_space(2.0);
        ui.label(strings.output_dir);
        let custom_dir = self.options.output_dir.clone();
        match custom_dir {
            None => {
                if ui
                    .add(
                        egui::Button::new(strings.same_as_source)
                            .min_size(egui::vec2(content_width, 28.0)),
                    )
                    .clicked()
                {
                    self.queue_action(ui.ctx(), AppAction::PickOutputDir);
                }
            }
            Some(dir) => {
                let dir_name = display_file_name(&dir);
                let label = truncate_middle(&dir_name, 34);
                let reset_width = 58.0;
                let pick_width = (content_width - reset_width - item_spacing_x).max(120.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(label).min_size(egui::vec2(pick_width, 28.0)))
                        .on_hover_text(dir.display().to_string())
                        .clicked()
                    {
                        self.queue_action(ui.ctx(), AppAction::PickOutputDir);
                    }
                    if ui
                        .add(
                            egui::Button::new(strings.reset)
                                .min_size(egui::vec2(reset_width, 28.0)),
                        )
                        .clicked()
                    {
                        self.queue_action(ui.ctx(), AppAction::ClearOutputDir);
                    }
                });
            }
        }

        ui.add_space(6.0);
        let can_start = !self.selected_files.is_empty()
            && self.selected_format.is_some()
            && self.conversion.is_none();
        if ui
            .add_enabled(
                can_start,
                egui::Button::new(strings.convert).min_size(egui::vec2(content_width, 32.0)),
            )
            .clicked()
        {
            self.queue_action(ui.ctx(), AppAction::StartConversion);
        }
    }

    fn render_video_edit(&mut self, ui: &mut egui::Ui, strings: &Strings) {
        let Some(edit_file) = self.edit_file.clone() else {
            ui.vertical_centered(|ui| {
                ui.add_space(132.0);
                if ui
                    .add(egui::Button::new(strings.select_video).min_size(egui::vec2(180.0, 34.0)))
                    .clicked()
                {
                    self.queue_action(ui.ctx(), AppAction::PickEditVideo);
                }
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(strings.video_edit_empty_hint)
                        .weak()
                        .size(12.0),
                );
            });
            return;
        };

        ui.spacing_mut().item_spacing.y = 5.0;
        ui.spacing_mut().interact_size.y = 24.0;
        ui.spacing_mut().button_padding.y = 3.0;

        let content_width = ui.available_width();
        let item_spacing_x = ui.spacing().item_spacing.x;
        let mut action = None;

        // Row 1: Video file button + compact clear button + metadata summary
        let file_name = display_file_name(&edit_file);
        let file_label = truncate_middle(&file_name, 38);
        let clear_width = 28.0;
        let pick_width = (content_width - clear_width - item_spacing_x).max(120.0);
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::new(file_label).min_size(egui::vec2(pick_width, 28.0)))
                .on_hover_text(edit_file.display().to_string())
                .clicked()
            {
                action = Some(AppAction::PickEditVideo);
            }
            if ui
                .add(
                    egui::Button::new(strings.close_window).min_size(egui::vec2(clear_width, 28.0)),
                )
                .on_hover_text(strings.clear)
                .clicked()
            {
                action = Some(AppAction::ClearEditVideo);
            }
        });

        let summary_text = if self.edit_probing {
            strings.probing_video.to_owned()
        } else if let Some(meta) = &self.edit_metadata {
            format_video_metadata(meta, strings)
        } else {
            String::new()
        };
        if !summary_text.is_empty() {
            ui.label(egui::RichText::new(summary_text).weak().size(11.5));
        }

        if self.edit_probing {
            ui.vertical_centered(|ui| {
                ui.add_space(120.0);
                ui.spinner();
            });
            if let Some(action) = action {
                self.queue_action(ui.ctx(), action);
            }
            return;
        }

        let (Some(meta), Some(settings)) = (&self.edit_metadata, &mut self.edit_settings) else {
            if let Some(action) = action {
                self.queue_action(ui.ctx(), action);
            }
            return;
        };

        let duration = meta.duration_secs;
        let mut schedule_start: Option<(f64, Duration)> = None;
        let mut schedule_end: Option<(f64, Duration)> = None;

        // Row 2: Side-by-side Start & End frame previews
        let start_caption = format!(
            "{} {}",
            strings.preview_start,
            format_timestamp(settings.start_secs)
        );
        let end_caption = format!(
            "{} {}",
            strings.preview_end,
            format_timestamp(settings.end_secs)
        );
        let preview_gap = 20.0;
        let preview_inset = ((content_width - THUMBNAIL_SIZE.x * 2.0 - preview_gap) / 2.0).max(0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if preview_inset > 0.0 {
                ui.add_space(preview_inset);
            }
            render_preview_card(
                ui,
                self.edit_start_thumb.as_ref(),
                self.edit_start_thumb_loading,
                &start_caption,
                strings,
            );
            ui.add_space(preview_gap);
            render_preview_card(
                ui,
                self.edit_end_thumb.as_ref(),
                self.edit_end_thumb_loading,
                &end_caption,
                strings,
            );
        });

        // Row 3: Trim header + Start & End sliders with timestamp inputs
        let (clamped_start, clamped_end) = settings.clamped_range(duration);
        let clip_secs = (clamped_end - clamped_start).max(0.0);
        let expected_secs = settings.expected_output_duration(meta);
        let duration_text = if settings.speed == SpeedPreset::X1 {
            format_timestamp(clip_secs)
        } else {
            format!(
                "{} → {}",
                format_timestamp(clip_secs),
                format_timestamp(expected_secs)
            )
        };
        ui.horizontal(|ui| {
            ui.label(strings.trim_range);
            ui.label(egui::RichText::new(duration_text).weak().size(12.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        settings.has_trim(duration),
                        egui::Button::new(egui::RichText::new(strings.reset).size(12.0))
                            .min_size(egui::vec2(46.0, 20.0)),
                    )
                    .clicked()
                {
                    settings.start_secs = 0.0;
                    settings.end_secs = duration;
                    self.edit_start_text = format_timestamp(0.0);
                    self.edit_end_text = format_timestamp(duration);
                    schedule_start = Some((0.0, Duration::ZERO));
                    schedule_end = Some((duration, Duration::ZERO));
                }
            });
        });

        let label_width = 36.0;
        let ts_width = 76.0;
        let trim_gap = 6.0;
        let trim_slider_width =
            (content_width - label_width - ts_width - trim_gap * 2.0 - 8.0).max(120.0);

        let max_start = (settings.end_secs - MIN_CLIP_DURATION_SECS).max(0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = trim_gap;
            ui.add_sized(
                egui::vec2(label_width, 22.0),
                egui::Label::new(egui::RichText::new(strings.preview_start).size(12.0)),
            );
            ui.spacing_mut().slider_width = trim_slider_width;
            let start_slider = ui.add(
                egui::Slider::new(&mut settings.start_secs, 0.0..=max_start).show_value(false),
            );
            let start_changed = start_slider.changed();
            if start_changed {
                settings.start_secs = settings.start_secs.clamp(0.0, max_start);
                self.edit_start_text = format_timestamp(settings.start_secs);
                schedule_start = Some((settings.start_secs, THUMBNAIL_DEBOUNCE));
            }
            if start_slider.drag_stopped() && (start_changed || self.pending_start_thumb.is_some())
            {
                schedule_start = Some((settings.start_secs, Duration::ZERO));
            }

            let start_edit = ui.add(
                egui::TextEdit::singleline(&mut self.edit_start_text)
                    .id_salt("video-edit-start-ts")
                    .desired_width(ts_width)
                    .horizontal_align(Align::Center),
            );
            let start_committed = !start_changed
                && (start_edit.lost_focus()
                    || (start_edit.has_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))));
            if start_committed {
                if let Some(parsed) = parse_timestamp(&self.edit_start_text) {
                    let clamped = parsed.clamp(0.0, max_start);
                    if (clamped - settings.start_secs).abs() > 0.001 {
                        settings.start_secs = clamped;
                        schedule_start = Some((settings.start_secs, Duration::ZERO));
                    }
                }
                self.edit_start_text = format_timestamp(settings.start_secs);
            }
        });

        let min_end = (settings.start_secs + MIN_CLIP_DURATION_SECS).min(duration);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = trim_gap;
            ui.add_sized(
                egui::vec2(label_width, 22.0),
                egui::Label::new(egui::RichText::new(strings.preview_end).size(12.0)),
            );
            ui.spacing_mut().slider_width = trim_slider_width;
            let end_slider = ui.add(
                egui::Slider::new(&mut settings.end_secs, min_end..=duration).show_value(false),
            );
            let end_changed = end_slider.changed();
            if end_changed {
                settings.end_secs = settings.end_secs.clamp(min_end, duration);
                self.edit_end_text = format_timestamp(settings.end_secs);
                schedule_end = Some((settings.end_secs, THUMBNAIL_DEBOUNCE));
            }
            if end_slider.drag_stopped() && (end_changed || self.pending_end_thumb.is_some()) {
                schedule_end = Some((settings.end_secs, Duration::ZERO));
            }

            let end_edit = ui.add(
                egui::TextEdit::singleline(&mut self.edit_end_text)
                    .id_salt("video-edit-end-ts")
                    .desired_width(ts_width)
                    .horizontal_align(Align::Center),
            );
            let end_committed = !end_changed
                && (end_edit.lost_focus()
                    || (end_edit.has_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))));
            if end_committed {
                if let Some(parsed) = parse_timestamp(&self.edit_end_text) {
                    let clamped = parsed.clamp(min_end, duration);
                    if (clamped - settings.end_secs).abs() > 0.001 {
                        settings.end_secs = clamped;
                        schedule_end = Some((settings.end_secs, Duration::ZERO));
                    }
                }
                self.edit_end_text = format_timestamp(settings.end_secs);
            }
        });

        // Row 4: Audio (volume + mute) & Speed
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let audio_available = meta.has_audio;
            ui.label(strings.volume);
            ui.add_enabled_ui(audio_available && !settings.muted, |ui| {
                ui.spacing_mut().slider_width = if audio_available { 88.0 } else { 72.0 };
                ui.add(egui::Slider::new(&mut settings.volume_percent, 0..=200).show_value(false));
            });
            if audio_available {
                let vol_text = if settings.muted {
                    "0%".to_owned()
                } else {
                    format!("{}%", settings.volume_percent)
                };
                ui.add_sized(
                    egui::vec2(36.0, 22.0),
                    egui::Label::new(egui::RichText::new(vol_text).weak().size(12.0)),
                );
            }
            ui.add_enabled_ui(audio_available, |ui| {
                ui.checkbox(&mut settings.muted, strings.mute);
            });
            if !audio_available {
                ui.label(egui::RichText::new(strings.no_audio).weak().size(11.5));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("video-edit-speed")
                    .selected_text(settings.speed.label())
                    .width(62.0)
                    .show_ui(ui, |ui| {
                        for &preset in SPEED_PRESETS {
                            ui.selectable_value(&mut settings.speed, preset, preset.label());
                        }
                    });
                ui.label(strings.speed);
            });
        });

        // Row 5: Transform (rotation + H/V flips) & Aspect Ratio Crop
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(strings.rotation);
            egui::ComboBox::from_id_salt("video-edit-rotation")
                .selected_text(rotation_label(settings.rotation))
                .width(56.0)
                .show_ui(ui, |ui| {
                    for &rot in ROTATIONS {
                        ui.selectable_value(&mut settings.rotation, rot, rotation_label(rot));
                    }
                });

            ui.add_space(2.0);
            ui.label(strings.crop);
            egui::ComboBox::from_id_salt("video-edit-crop")
                .selected_text(crop_ratio_label(settings.crop, strings))
                .width(78.0)
                .show_ui(ui, |ui| {
                    for &ratio in CROP_RATIOS {
                        ui.selectable_value(
                            &mut settings.crop,
                            ratio,
                            crop_ratio_label(ratio, strings),
                        );
                    }
                });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.checkbox(&mut settings.flip_vertical, strings.flip_vertical);
                ui.checkbox(&mut settings.flip_horizontal, strings.flip_horizontal);
            });
        });

        // Row 6: Export format, quality, fast lossless toggle, and output folder
        let format_selected =
            video_edit_format_label(settings.output_format, meta.source_format, strings);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(strings.format_short);
            egui::ComboBox::from_id_salt("video-edit-format")
                .selected_text(format_selected)
                .width(134.0)
                .show_ui(ui, |ui| {
                    for &format in VIDEO_FORMATS {
                        let label = video_edit_format_label(format, meta.source_format, strings);
                        ui.selectable_value(&mut settings.output_format, format, label);
                    }
                });

            let uses_copy = settings.uses_stream_copy(meta);
            let quality_text = if uses_copy {
                strings.lossless
            } else {
                quality_label(settings.quality, strings)
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!uses_copy, |ui| {
                    egui::ComboBox::from_id_salt("video-edit-quality")
                        .selected_text(quality_text)
                        .width(96.0)
                        .show_ui(ui, |ui| {
                            for &preset in QUALITY_PRESETS {
                                ui.selectable_value(
                                    &mut settings.quality,
                                    preset,
                                    quality_label(preset, strings),
                                );
                            }
                        });
                });
                ui.label(strings.quality);
            });
        });

        ui.horizontal(|ui| {
            let can_copy = settings.can_stream_copy(meta);
            let mut lossless_checked = can_copy && settings.fast_lossless_trim;
            let response = ui.add_enabled(
                can_copy,
                egui::Checkbox::new(&mut lossless_checked, strings.fast_lossless_trim),
            );
            if can_copy && response.changed() {
                settings.fast_lossless_trim = lossless_checked;
            }
            if !can_copy {
                ui.label(
                    egui::RichText::new(strings.reencode_required)
                        .weak()
                        .size(11.5),
                );
            }
        });

        let custom_dir = self.options.output_dir.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(strings.output_dir);
            let remaining = ui.available_width();
            match custom_dir {
                None => {
                    if ui
                        .add(
                            egui::Button::new(strings.same_as_source)
                                .min_size(egui::vec2(remaining.max(120.0), 26.0)),
                        )
                        .clicked()
                    {
                        action = Some(AppAction::PickOutputDir);
                    }
                }
                Some(dir) => {
                    let dir_name = display_file_name(&dir);
                    let label = truncate_middle(&dir_name, 26);
                    let reset_width = 52.0;
                    let pick_width = (remaining - reset_width - 6.0).max(100.0);
                    if ui
                        .add(egui::Button::new(label).min_size(egui::vec2(pick_width, 26.0)))
                        .on_hover_text(dir.display().to_string())
                        .clicked()
                    {
                        action = Some(AppAction::PickOutputDir);
                    }
                    if ui
                        .add(
                            egui::Button::new(strings.reset)
                                .min_size(egui::vec2(reset_width, 26.0)),
                        )
                        .clicked()
                    {
                        action = Some(AppAction::ClearOutputDir);
                    }
                }
            }
        });

        // Row 7: Primary Export button
        ui.add_space(4.0);
        let can_export =
            !self.edit_probing && settings.is_valid_range(duration) && self.conversion.is_none();
        if ui
            .add_enabled(
                can_export,
                egui::Button::new(strings.export_clip).min_size(egui::vec2(content_width, 32.0)),
            )
            .clicked()
        {
            action = Some(AppAction::StartVideoEdit);
        }

        if let Some((timestamp_secs, delay)) = schedule_start {
            self.schedule_thumbnail_extract(ThumbnailSlot::Start, timestamp_secs, delay, ui.ctx());
        }
        if let Some((timestamp_secs, delay)) = schedule_end {
            self.schedule_thumbnail_extract(ThumbnailSlot::End, timestamp_secs, delay, ui.ctx());
        }
        if let Some(action) = action {
            self.queue_action(ui.ctx(), action);
        }
    }

    fn render_running(&mut self, ui: &mut egui::Ui, strings: &Strings, running: &RunningState) {
        let content_width = ui.available_width();
        let file_name = display_file_name(&running.current_input);
        let progress_line = if running.total > 1 {
            let display_index = (running.current_index + 1).min(running.total);
            format!(
                "{display_index}/{} · {}",
                running.total,
                truncate_middle(&file_name, 30)
            )
        } else {
            truncate_middle(&file_name, 38)
        };
        let heading = match self.active_tab {
            ActiveTab::Convert => strings.converting,
            ActiveTab::VideoEdit => strings.exporting_clip,
        };
        let target_summary = match self.active_tab {
            ActiveTab::Convert => self.selected_format.map(|format| {
                format!(
                    "→ {}",
                    format_display_label(format, self.media_kind, strings)
                )
            }),
            ActiveTab::VideoEdit => self.edit_settings.as_ref().map(|settings| {
                let uses_copy = self
                    .edit_metadata
                    .as_ref()
                    .is_some_and(|meta| settings.uses_stream_copy(meta));
                if uses_copy {
                    format!(
                        "→ {} · {}",
                        settings.output_format.label(),
                        strings.lossless
                    )
                } else {
                    format!("→ {}", settings.output_format.label())
                }
            }),
        };
        let cancel_label = if running.cancelling {
            strings.cancelling
        } else {
            match self.active_tab {
                ActiveTab::Convert => strings.cancel,
                ActiveTab::VideoEdit => strings.cancel_edit,
            }
        };

        let mut cancel_clicked = false;
        ui.vertical_centered(|ui| {
            ui.add_space(76.0);
            ui.heading(heading);
            ui.add_space(12.0);
            ui.label(progress_line)
                .on_hover_text(running.current_input.display().to_string());
            if let Some(summary) = target_summary {
                ui.add_space(2.0);
                ui.label(egui::RichText::new(summary).weak().size(12.0));
            }
            ui.add_space(18.0);
            match running.progress {
                Some(progress) => {
                    ui.add(
                        ProgressBar::new(progress.clamp(0.0, 1.0))
                            .show_percentage()
                            .desired_width(content_width),
                    );
                }
                None => {
                    ui.add(
                        ProgressBar::new(0.0)
                            .animate(true)
                            .desired_width(content_width),
                    );
                }
            }
            ui.add_space(24.0);
            if ui
                .add_enabled(
                    !running.cancelling,
                    egui::Button::new(cancel_label).min_size(egui::vec2(140.0, 32.0)),
                )
                .clicked()
            {
                cancel_clicked = true;
            }
        });
        if cancel_clicked {
            self.queue_action(ui.ctx(), AppAction::CancelConversion);
        }
    }

    fn render_completed(
        &mut self,
        ui: &mut egui::Ui,
        strings: &Strings,
        summary: &BatchSummary,
        action_error: Option<&str>,
    ) {
        let has_failures = !summary.failed.is_empty();
        let has_succeeded = !summary.succeeded.is_empty();

        if summary.cancelled {
            let heading = if has_succeeded {
                format_cancelled_partial(self.language, summary.succeeded.len(), summary.total)
            } else {
                match self.active_tab {
                    ActiveTab::Convert => strings.cancelled,
                    ActiveTab::VideoEdit => strings.edit_cancelled,
                }
                .to_owned()
            };
            ui.vertical_centered(|ui| {
                ui.add_space(if has_failures { 16.0 } else { 88.0 });
                ui.heading(heading);
            });
            if has_failures {
                ui.add_space(10.0);
                render_failed_list(ui, &summary.failed, strings, 140.0);
            }
            if let Some(error) = action_error {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                });
            }
            ui.add_space(if has_failures { 14.0 } else { 28.0 });
            let mut buttons = Vec::with_capacity(3);
            if has_succeeded {
                buttons.push((strings.open_folder, AppAction::OpenFolder));
            }
            buttons.push((strings.back, AppAction::Back));
            buttons.push((strings.close, AppAction::Hide));
            self.render_action_row(ui, buttons);
            return;
        }

        if !has_failures {
            let completed_heading = match self.active_tab {
                ActiveTab::Convert => strings.completed,
                ActiveTab::VideoEdit => strings.edit_completed,
            };
            let next_action_label = match self.active_tab {
                ActiveTab::Convert => strings.new_conversion,
                ActiveTab::VideoEdit => strings.new_edit,
            };
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                if summary.total <= 1 {
                    ui.heading(completed_heading);
                    if let Some((_, output)) = summary.succeeded.first() {
                        ui.add_space(10.0);
                        let name = display_file_name(output);
                        ui.label(truncate_middle(&name, 40))
                            .on_hover_text(output.display().to_string());
                    }
                } else {
                    ui.heading(format_batch_completed(
                        self.language,
                        summary.succeeded.len(),
                    ));
                }
                if let Some(error) = action_error {
                    ui.add_space(8.0);
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
            ui.add_space(28.0);
            let mut buttons = Vec::with_capacity(3);
            if has_succeeded {
                buttons.push((strings.open_folder, AppAction::OpenFolder));
            }
            buttons.push((next_action_label, AppAction::NewConversion));
            buttons.push((strings.close, AppAction::Hide));
            self.render_action_row(ui, buttons);
            return;
        }

        let heading = if has_succeeded {
            strings.partially_completed
        } else {
            match self.active_tab {
                ActiveTab::Convert => strings.conversion_failed,
                ActiveTab::VideoEdit => strings.edit_failed,
            }
        };
        let count_line = if has_succeeded {
            format_partial_counts(self.language, summary.succeeded.len(), summary.failed.len())
        } else {
            format_all_failed_count(self.language, summary.failed.len())
        };

        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            ui.heading(heading);
            ui.add_space(4.0);
            ui.label(count_line);
        });
        ui.add_space(10.0);
        render_failed_list(ui, &summary.failed, strings, 150.0);
        if let Some(error) = action_error {
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                ui.colored_label(ui.visuals().error_fg_color, error);
            });
        }
        ui.add_space(14.0);
        let mut buttons = Vec::with_capacity(3);
        if has_succeeded {
            buttons.push((strings.open_folder, AppAction::OpenFolder));
        }
        buttons.push((strings.back, AppAction::Back));
        buttons.push((strings.close, AppAction::Hide));
        self.render_action_row(ui, buttons);
    }

    fn render_action_row(&mut self, ui: &mut egui::Ui, buttons: Vec<(&str, AppAction)>) {
        if buttons.is_empty() {
            return;
        }
        let count = buttons.len() as f32;
        let spacing = ui.spacing().item_spacing.x;
        let button_width = ((ui.available_width() - spacing * (count - 1.0)) / count).max(72.0);
        let mut triggered = None;
        ui.horizontal(|ui| {
            for (label, action) in buttons {
                if ui
                    .add(egui::Button::new(label).min_size(egui::vec2(button_width, 30.0)))
                    .clicked()
                {
                    triggered = Some(action);
                }
            }
        });
        if let Some(action) = triggered {
            self.queue_action(ui.ctx(), action);
        }
    }

    fn render_error(&mut self, ui: &mut egui::Ui, strings: &Strings, error: &AppError) {
        let mut back_clicked = false;
        let failed_heading = match self.active_tab {
            ActiveTab::Convert => strings.conversion_failed,
            ActiveTab::VideoEdit => strings.edit_failed,
        };
        ui.vertical_centered(|ui| {
            ui.add_space(64.0);
            match error {
                AppError::Selection(error) => {
                    ui.heading(match error {
                        SelectionError::NotAFile => strings.not_a_file,
                        SelectionError::UnsupportedFormat => strings.unsupported_format,
                        SelectionError::MixedMediaTypes => strings.mixed_media_types,
                        SelectionError::SingleVideoOnly => strings.single_video_only,
                        SelectionError::VideoOnly => strings.video_only,
                    });
                }
                AppError::Conversion(failure) => {
                    ui.heading(failed_heading);
                    ui.add_space(12.0);
                    let message = failure_message(failure, strings);
                    egui::ScrollArea::vertical()
                        .id_salt("conversion-error-detail")
                        .max_height(200.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.label(message);
                        });
                }
            }
            ui.add_space(24.0);
            if ui
                .add(egui::Button::new(strings.back).min_size(egui::vec2(140.0, 32.0)))
                .clicked()
            {
                back_clicked = true;
            }
        });
        if back_clicked {
            self.queue_action(ui.ctx(), AppAction::Back);
        }
    }

    fn queue_action(&mut self, ctx: &egui::Context, action: AppAction) {
        self.pending_actions.push(action);
        ctx.request_repaint();
    }
}

impl eframe::App for FormaApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.handle_close_request(ctx, frame);
        self.handle_tray_events(frame);
        self.handle_menu_events(ctx);
        self.handle_conversion_events(ctx);
        self.handle_probe_events(ctx);
        self.handle_thumbnail_events(ctx);
        self.handle_pending_thumbnails(ctx);
        self.handle_focus(ctx, frame);

        let actions = std::mem::take(&mut self.pending_actions);
        for action in actions {
            self.execute_action(action, ctx, frame);
        }

        if !self.window_visible
            && let Some(window) = frame.winit_window()
        {
            window.set_visible(false);
        }
        if self.startup_hide_passes > 0 {
            self.startup_hide_passes -= 1;
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.pending_actions.clear();
        let dropped_files = ui.input(|input| input.raw.dropped_files.clone());
        if !dropped_files.is_empty() && !matches!(self.state, AppState::Running(_)) {
            let paths = dropped_files
                .into_iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            self.queue_action(ui.ctx(), AppAction::AcceptDropped(paths));
        }

        let strings = strings_for(self.language);
        let state = self.state.clone();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(ui.style())
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                self.render_header(ui, strings);
                self.render_tabs(ui, strings);
                match state {
                    AppState::Idle => match self.active_tab {
                        ActiveTab::Convert => self.render_controls(ui, strings),
                        ActiveTab::VideoEdit => self.render_video_edit(ui, strings),
                    },
                    AppState::Running(running) => self.render_running(ui, strings, &running),
                    AppState::Completed {
                        summary,
                        action_error,
                    } => self.render_completed(ui, strings, &summary, action_error.as_deref()),
                    AppState::Error(error) => self.render_error(ui, strings, &error),
                }
            });
    }
}

fn strings_for(language: Language) -> &'static Strings {
    match language {
        Language::ZhCn => &ZH_CN,
        Language::En => &EN,
    }
}

fn format_display_label(
    format: OutputFormat,
    media_kind: Option<MediaKind>,
    strings: &Strings,
) -> &'static str {
    if matches!(media_kind, Some(kind) if format.is_animated_gif(kind)) {
        strings.animated_gif
    } else {
        format.label()
    }
}

fn quality_label(preset: QualityPreset, strings: &Strings) -> &'static str {
    match preset {
        QualityPreset::High => strings.quality_high,
        QualityPreset::Standard => strings.quality_standard,
        QualityPreset::Compact => strings.quality_compact,
    }
}

fn resolution_label(preset: ResolutionPreset, strings: &Strings) -> &'static str {
    match preset {
        ResolutionPreset::Original => strings.resolution_original,
        ResolutionPreset::P1080 => strings.resolution_1080p,
        ResolutionPreset::P720 => strings.resolution_720p,
        ResolutionPreset::P480 => strings.resolution_480p,
    }
}

fn rotation_label(rotation: Rotation) -> &'static str {
    match rotation {
        Rotation::None => "0°",
        Rotation::Cw90 => "90°",
        Rotation::Cw180 => "180°",
        Rotation::Cw270 => "270°",
    }
}

fn crop_ratio_label(crop: CropRatio, strings: &Strings) -> &'static str {
    match crop {
        CropRatio::Original => strings.crop_original,
        CropRatio::Ratio16x9 => "16:9",
        CropRatio::Ratio9x16 => "9:16",
        CropRatio::Ratio1x1 => "1:1",
        CropRatio::Ratio4x3 => "4:3",
    }
}

fn video_edit_format_label(
    format: OutputFormat,
    source_format: OutputFormat,
    strings: &Strings,
) -> String {
    if format == source_format {
        format!("{} {}", format.label(), strings.original_format_tag)
    } else {
        format.label().to_owned()
    }
}

fn format_video_metadata(meta: &VideoMetadata, strings: &Strings) -> String {
    let mut parts = Vec::with_capacity(3);
    parts.push(format_timestamp(meta.duration_secs));
    if let (Some(width), Some(height)) = (meta.width, meta.height) {
        parts.push(format!("{width}×{height}"));
    }
    parts.push(
        if meta.has_audio {
            strings.has_audio
        } else {
            strings.no_audio
        }
        .to_owned(),
    );
    parts.join(" · ")
}

fn texture_from_thumbnail(
    ctx: &egui::Context,
    name: &str,
    frame: ThumbnailFrame,
) -> Option<egui::TextureHandle> {
    let expected_len = frame.width.checked_mul(frame.height)?.checked_mul(4)?;
    if frame.width == 0 || frame.height == 0 || frame.rgba.len() != expected_len {
        return None;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
    Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
}

fn render_preview_card(
    ui: &mut egui::Ui,
    texture: Option<&egui::TextureHandle>,
    loading: bool,
    caption: &str,
    strings: &Strings,
) {
    let corner_radius = egui::CornerRadius::same(5);
    ui.vertical(|ui| {
        ui.set_width(THUMBNAIL_SIZE.x);
        ui.spacing_mut().item_spacing.y = 3.0;
        let (rect, _response) = ui.allocate_exact_size(THUMBNAIL_SIZE, egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, corner_radius, egui::Color32::from_rgb(30, 30, 30));

        if let Some(tex) = texture {
            egui::Image::from_texture((tex.id(), THUMBNAIL_SIZE))
                .corner_radius(corner_radius)
                .paint_at(ui, rect);
        } else {
            let placeholder = if loading {
                strings.preview_loading
            } else {
                strings.preview_unavailable
            };
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                placeholder,
                FontId::new(11.5, FontFamily::Proportional),
                egui::Color32::from_rgb(176, 176, 176),
            );
        }

        painter.rect_stroke(
            rect,
            corner_radius,
            ui.visuals().widgets.noninteractive.bg_stroke,
            egui::StrokeKind::Inside,
        );

        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.label(egui::RichText::new(caption).weak().size(11.5));
        });
    });
}

fn failure_message<'a>(failure: &'a ConversionFailure, strings: &'a Strings) -> &'a str {
    match failure {
        ConversionFailure::FfmpegNotFound => strings.ffmpeg_not_found,
        ConversionFailure::Other(error) => error,
    }
}

fn format_selected_count(language: Language, count: usize) -> String {
    match language {
        Language::ZhCn => format!("已选 {count} 个文件"),
        Language::En => format!("{count} files selected"),
    }
}

fn format_batch_completed(language: Language, count: usize) -> String {
    match language {
        Language::ZhCn => format!("转换完成（共 {count} 个文件）"),
        Language::En => format!("Conversion complete ({count} files)"),
    }
}

fn format_cancelled_partial(language: Language, done: usize, total: usize) -> String {
    match language {
        Language::ZhCn => format!("已取消（已完成 {done}/{total}）"),
        Language::En => format!("Cancelled ({done}/{total} completed)"),
    }
}

fn format_partial_counts(language: Language, succeeded: usize, failed: usize) -> String {
    match language {
        Language::ZhCn => format!("成功 {succeeded} 个，失败 {failed} 个"),
        Language::En => format!("{succeeded} succeeded, {failed} failed"),
    }
}

fn format_all_failed_count(language: Language, failed: usize) -> String {
    match language {
        Language::ZhCn => format!("{failed} 个文件转换失败"),
        Language::En => format!("{failed} files failed"),
    }
}

fn display_file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn char_display_width(c: char) -> usize {
    if c.is_ascii() { 1 } else { 2 }
}

fn truncate_middle(text: &str, max_cols: usize) -> String {
    let total_cols: usize = text.chars().map(char_display_width).sum();
    if total_cols <= max_cols {
        return text.to_owned();
    }

    let budget = max_cols.saturating_sub(2);
    let suffix_budget = (budget * 2) / 5;
    let prefix_budget = budget - suffix_budget;

    let mut prefix = String::new();
    let mut prefix_cols = 0;
    for ch in text.chars() {
        let width = char_display_width(ch);
        if prefix_cols + width > prefix_budget {
            break;
        }
        prefix.push(ch);
        prefix_cols += width;
    }

    let mut suffix_chars = Vec::new();
    let mut suffix_cols = 0;
    for ch in text.chars().rev() {
        let width = char_display_width(ch);
        if suffix_cols + width > suffix_budget {
            break;
        }
        suffix_chars.push(ch);
        suffix_cols += width;
    }
    suffix_chars.reverse();
    let suffix: String = suffix_chars.into_iter().collect();

    format!("{prefix}…{suffix}")
}

fn render_failed_list(
    ui: &mut egui::Ui,
    failed: &[(PathBuf, ConversionFailure)],
    strings: &Strings,
    max_height: f32,
) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("failed-files-list")
                .max_height(max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (index, (input, failure)) in failed.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(4.0);
                        }
                        let full_name = display_file_name(input);
                        ui.label(
                            egui::RichText::new(truncate_middle(&full_name, 38))
                                .strong()
                                .size(12.0),
                        )
                        .on_hover_text(input.display().to_string());
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            egui::RichText::new(failure_message(failure, strings)).size(12.0),
                        );
                    }
                });
        });
}

fn validate_input_paths(paths: Vec<PathBuf>) -> Result<(Vec<PathBuf>, MediaKind), SelectionError> {
    if paths.is_empty() {
        return Err(SelectionError::NotAFile);
    }

    let mut unique_paths = Vec::with_capacity(paths.len());
    let mut seen = HashSet::with_capacity(paths.len());
    let mut detected_kind = None;

    for path in paths {
        if !path.is_file() {
            return Err(SelectionError::NotAFile);
        }
        let Some(kind) = detect_media_kind(&path) else {
            return Err(SelectionError::UnsupportedFormat);
        };
        match detected_kind {
            Some(existing) if existing != kind => {
                return Err(SelectionError::MixedMediaTypes);
            }
            None => detected_kind = Some(kind),
            Some(_) => {}
        }
        if seen.insert(path.clone()) {
            unique_paths.push(path);
        }
    }

    Ok((
        unique_paths,
        detected_kind.expect("non-empty validated paths always yield a media kind"),
    ))
}

fn validate_edit_video_paths(paths: Vec<PathBuf>) -> Result<PathBuf, SelectionError> {
    if paths.len() > 1 {
        return Err(SelectionError::SingleVideoOnly);
    }
    let Some(path) = paths.into_iter().next() else {
        return Err(SelectionError::NotAFile);
    };
    if !path.is_file() {
        return Err(SelectionError::NotAFile);
    }
    if detect_video_format(&path).is_none() {
        return Err(SelectionError::VideoOnly);
    }
    Ok(path)
}

fn remove_selected_file(
    selected_files: &mut Vec<PathBuf>,
    media_kind: &mut Option<MediaKind>,
    selected_format: &mut Option<OutputFormat>,
    index: usize,
) {
    if index < selected_files.len() {
        selected_files.remove(index);
        if selected_files.is_empty() {
            *media_kind = None;
            *selected_format = None;
        }
    }
}

fn resolve_completed_state(mut summary: BatchSummary) -> AppState {
    if !summary.cancelled && summary.succeeded.is_empty() && summary.failed.len() == 1 {
        let (_, failure) = summary.failed.remove(0);
        AppState::Error(AppError::Conversion(failure))
    } else {
        AppState::Completed {
            summary,
            action_error: None,
        }
    }
}

pub(crate) fn popup_position(
    tray: Rect,
    monitors: &[MonitorBounds],
    window_size: PhysicalSize<u32>,
    gap: i32,
) -> Option<PhysicalPosition<i32>> {
    let tray_left = tray.position.x.round() as i64;
    let tray_top = tray.position.y.round() as i64;
    let tray_right = tray_left + i64::from(tray.size.width);
    let tray_bottom = tray_top + i64::from(tray.size.height);
    let tray_center_x = (tray_left + tray_right) / 2;
    let tray_center_y = (tray_top + tray_bottom) / 2;

    let monitor = monitors
        .iter()
        .find(|monitor| {
            let left = i64::from(monitor.position.x);
            let top = i64::from(monitor.position.y);
            let right = left + i64::from(monitor.size.width);
            let bottom = top + i64::from(monitor.size.height);
            tray_center_x >= left
                && tray_center_x < right
                && tray_center_y >= top
                && tray_center_y < bottom
        })
        .or_else(|| (monitors.len() == 1).then(|| &monitors[0]))?;

    let monitor_left = i64::from(monitor.position.x);
    let monitor_top = i64::from(monitor.position.y);
    let monitor_right = monitor_left + i64::from(monitor.size.width);
    let monitor_bottom = monitor_top + i64::from(monitor.size.height);
    let width = i64::from(window_size.width);
    let height = i64::from(window_size.height);
    let gap = i64::from(gap);

    let distances = [
        tray_center_y - monitor_top,
        monitor_bottom - tray_center_y,
        tray_center_x - monitor_left,
        monitor_right - tray_center_x,
    ];
    let side = distances
        .iter()
        .enumerate()
        .min_by_key(|(_, distance)| **distance)
        .map(|(index, _)| index)?;

    let (x, y) = match side {
        0 => (tray_center_x - width / 2, tray_bottom + gap),
        1 => (tray_center_x - width / 2, tray_top - gap - height),
        2 => (tray_right + gap, tray_center_y - height / 2),
        3 => (tray_left - gap - width, tray_center_y - height / 2),
        _ => unreachable!("side index is constrained to four edges"),
    };
    let max_x = (monitor_right - width).max(monitor_left);
    let max_y = (monitor_bottom - height).max(monitor_top);

    Some(PhysicalPosition::new(
        x.clamp(monitor_left, max_x) as i32,
        y.clamp(monitor_top, max_y) as i32,
    ))
}

fn install_fonts(ctx: &egui::Context) {
    const FONT_NAME: &str = "Noto Sans CJK SC";
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert(
        FONT_NAME.to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/NotoSansCJKsc-Regular.otf"
        ))),
    );
    fonts
        .families
        .insert(FontFamily::Proportional, vec![FONT_NAME.to_owned()]);
    fonts
        .families
        .insert(FontFamily::Monospace, vec![FONT_NAME.to_owned()]);
    ctx.set_fonts(fonts);
}

fn install_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::System);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size = egui::vec2(40.0, 28.0);
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(18.0, FontFamily::Proportional),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        );
        style.visuals.window_corner_radius = egui::CornerRadius::same(6);
        for widget in [
            &mut style.visuals.widgets.noninteractive,
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(5);
        }
    });
}

fn should_defer_focus_hide(
    has_external_files: bool,
    primary_button_down: bool,
    focus_loss_elapsed: Duration,
) -> bool {
    has_external_files || primary_button_down || focus_loss_elapsed < FOCUS_LOSS_GRACE
}

#[cfg(windows)]
fn primary_mouse_button_down() -> bool {
    (unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) }) < 0
}

#[cfg(not(windows))]
fn primary_mouse_button_down() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(position: (i32, i32), size: (u32, u32)) -> MonitorBounds {
        MonitorBounds {
            position: PhysicalPosition::new(position.0, position.1),
            size: PhysicalSize::new(size.0, size.1),
        }
    }

    fn tray(position: (f64, f64), size: (u32, u32)) -> Rect {
        Rect {
            position: tray_icon::dpi::PhysicalPosition::new(position.0, position.1),
            size: tray_icon::dpi::PhysicalSize::new(size.0, size.1),
        }
    }

    #[test]
    fn positions_popup_inside_top_taskbar() {
        assert_eq!(
            popup_position(
                tray((900.0, 0.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(380, 286),
                8,
            ),
            Some(PhysicalPosition::new(726, 40))
        );
    }

    #[test]
    fn positions_popup_inside_bottom_taskbar_and_clamps_right_edge() {
        assert_eq!(
            popup_position(
                tray((1800.0, 1040.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(380, 286),
                8,
            ),
            Some(PhysicalPosition::new(1540, 746))
        );
    }

    #[test]
    fn positions_popup_inside_left_taskbar() {
        assert_eq!(
            popup_position(
                tray((0.0, 500.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(380, 286),
                8,
            ),
            Some(PhysicalPosition::new(40, 373))
        );
    }

    #[test]
    fn positions_popup_inside_right_taskbar() {
        assert_eq!(
            popup_position(
                tray((1888.0, 500.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(380, 286),
                8,
            ),
            Some(PhysicalPosition::new(1500, 373))
        );
    }

    #[test]
    fn supports_negative_coordinate_monitors() {
        assert_eq!(
            popup_position(
                tray((-32.0, 500.0), (32, 32)),
                &[
                    monitor((0, 0), (1920, 1080)),
                    monitor((-1920, 0), (1920, 1080)),
                ],
                PhysicalSize::new(380, 286),
                8,
            ),
            Some(PhysicalPosition::new(-420, 373))
        );
    }

    #[test]
    fn positions_resized_popup_and_clamps_monitor_edges() {
        assert_eq!(
            popup_position(
                tray((1800.0, 1040.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(420, 472),
                8,
            ),
            Some(PhysicalPosition::new(1500, 560))
        );
        assert_eq!(
            popup_position(
                tray((10.0, 0.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(420, 472),
                8,
            ),
            Some(PhysicalPosition::new(0, 40))
        );
    }

    #[test]
    fn defers_focus_hide_for_external_drag() {
        assert!(should_defer_focus_hide(true, false, FOCUS_LOSS_GRACE));
        assert!(should_defer_focus_hide(false, true, FOCUS_LOSS_GRACE));
        assert!(should_defer_focus_hide(false, false, Duration::ZERO));
        assert!(!should_defer_focus_hide(false, false, FOCUS_LOSS_GRACE));
    }

    struct TempTestDir {
        root: PathBuf,
    }

    impl TempTestDir {
        fn new(label: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "forma-app-test-{label}-{}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&root).expect("failed to create temp test directory");
            Self { root }
        }

        fn create_file(&self, name: &str) -> PathBuf {
            let path = self.root.join(name);
            std::fs::write(&path, b"test").expect("failed to create temp test file");
            path
        }

        fn create_dir(&self, name: &str) -> PathBuf {
            let path = self.root.join(name);
            std::fs::create_dir_all(&path).expect("failed to create temp test subdir");
            path
        }
    }

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn validates_and_deduplicates_same_kind_files_in_order() {
        let dir = TempTestDir::new("dedup");
        let a = dir.create_file("a.jpg");
        let b = dir.create_file("b.png");
        let c = dir.create_file("c.webp");
        assert_eq!(
            validate_input_paths(vec![a.clone(), b.clone(), a.clone(), c.clone()]),
            Ok((vec![a, b, c], MediaKind::Image))
        );

        let t1 = dir.create_file("track1.mp3");
        let t2 = dir.create_file("track2.aac");
        let t3 = dir.create_file("track3.flac");
        assert_eq!(
            validate_input_paths(vec![t1.clone(), t2.clone(), t1.clone(), t3.clone()]),
            Ok((vec![t1, t2, t3], MediaKind::Audio))
        );
    }

    #[test]
    fn rejects_mixed_media_types() {
        let dir = TempTestDir::new("mixed");
        let photo_png = dir.create_file("photo.png");
        let photo_jpg = dir.create_file("photo.jpg");
        let clip_mp4 = dir.create_file("clip.mp4");
        let song_mp3 = dir.create_file("song.mp3");
        let song_wav = dir.create_file("song.wav");

        assert_eq!(
            validate_input_paths(vec![photo_png, clip_mp4.clone()]),
            Err(SelectionError::MixedMediaTypes)
        );
        assert_eq!(
            validate_input_paths(vec![clip_mp4, song_mp3]),
            Err(SelectionError::MixedMediaTypes)
        );
        assert_eq!(
            validate_input_paths(vec![photo_jpg, song_wav]),
            Err(SelectionError::MixedMediaTypes)
        );
    }

    #[test]
    fn rejects_non_file_and_unsupported_paths() {
        let dir = TempTestDir::new("invalid");
        let subfolder = dir.create_dir("folder");
        let notes = dir.create_file("notes.txt");

        assert_eq!(
            validate_input_paths(Vec::new()),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_input_paths(vec![subfolder]),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_input_paths(vec![dir.root.join("missing.png")]),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_input_paths(vec![notes]),
            Err(SelectionError::UnsupportedFormat)
        );
    }

    #[test]
    fn removes_selected_files_and_resets_when_empty() {
        let mut files = vec![PathBuf::from("a.mp4"), PathBuf::from("b.mov")];
        let mut kind = Some(MediaKind::Video);
        let mut format = Some(OutputFormat::Mp4);

        remove_selected_file(&mut files, &mut kind, &mut format, 5);
        assert_eq!(files.len(), 2);
        assert_eq!(kind, Some(MediaKind::Video));
        assert_eq!(format, Some(OutputFormat::Mp4));

        remove_selected_file(&mut files, &mut kind, &mut format, 0);
        assert_eq!(files, vec![PathBuf::from("b.mov")]);
        assert_eq!(kind, Some(MediaKind::Video));
        assert_eq!(format, Some(OutputFormat::Mp4));

        remove_selected_file(&mut files, &mut kind, &mut format, 0);
        assert!(files.is_empty());
        assert_eq!(kind, None);
        assert_eq!(format, None);
    }

    #[test]
    fn resolves_completed_and_error_states_from_batch_summary() {
        let single_failure = BatchSummary {
            total: 1,
            succeeded: Vec::new(),
            failed: vec![(
                PathBuf::from("a.mp4"),
                ConversionFailure::Other("boom".to_owned()),
            )],
            cancelled: false,
        };
        assert_eq!(
            resolve_completed_state(single_failure),
            AppState::Error(AppError::Conversion(ConversionFailure::Other(
                "boom".to_owned()
            )))
        );

        let ffmpeg_missing = BatchSummary {
            total: 3,
            succeeded: Vec::new(),
            failed: vec![(PathBuf::from("a.mp4"), ConversionFailure::FfmpegNotFound)],
            cancelled: false,
        };
        assert_eq!(
            resolve_completed_state(ffmpeg_missing),
            AppState::Error(AppError::Conversion(ConversionFailure::FfmpegNotFound))
        );

        let partial = BatchSummary {
            total: 2,
            succeeded: vec![(PathBuf::from("a.mp4"), PathBuf::from("a.mp3"))],
            failed: vec![(
                PathBuf::from("b.mp4"),
                ConversionFailure::Other("failed".to_owned()),
            )],
            cancelled: false,
        };
        assert!(matches!(
            resolve_completed_state(partial),
            AppState::Completed { .. }
        ));

        let cancelled = BatchSummary {
            total: 2,
            succeeded: Vec::new(),
            failed: Vec::new(),
            cancelled: true,
        };
        assert!(matches!(
            resolve_completed_state(cancelled),
            AppState::Completed { .. }
        ));
    }

    #[test]
    fn truncates_long_names_preserving_extension() {
        assert_eq!(truncate_middle("photo.png", 34), "photo.png");

        let long_ascii = "very_long_vacation_video_2026_12_01_camera_roll.mp4";
        let truncated_ascii = truncate_middle(long_ascii, 34);
        assert!(truncated_ascii.ends_with(".mp4"));
        assert!(truncated_ascii.contains('…'));
        assert!(
            truncated_ascii
                .chars()
                .map(char_display_width)
                .sum::<usize>()
                <= 34
        );

        let long_cjk = "这是一段非常非常长的测试视频文件名称用来验证截断效果.mp4";
        let truncated_cjk = truncate_middle(long_cjk, 34);
        assert!(truncated_cjk.ends_with(".mp4"));
        assert!(truncated_cjk.contains('…'));
        assert!(truncated_cjk.chars().map(char_display_width).sum::<usize>() <= 34);
    }

    #[test]
    fn positions_video_edit_popup_and_clamps_monitor_edges() {
        assert_eq!(
            popup_position(
                tray((1800.0, 1040.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(440, 568),
                8,
            ),
            Some(PhysicalPosition::new(1480, 464))
        );
        assert_eq!(
            popup_position(
                tray((10.0, 0.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PhysicalSize::new(440, 568),
                8,
            ),
            Some(PhysicalPosition::new(0, 40))
        );
        assert_eq!(
            popup_position(
                tray((1320.0, 736.0), (32, 32)),
                &[monitor((0, 0), (1366, 768))],
                PhysicalSize::new(440, 568),
                8,
            ),
            Some(PhysicalPosition::new(926, 160))
        );
    }

    #[test]
    fn validates_single_edit_video_paths() {
        let dir = TempTestDir::new("edit-video");
        let clip_mp4 = dir.create_file("clip.mp4");
        let clip_mkv = dir.create_file("clip.MKV");
        let clip_webm = dir.create_file("clip.webm");
        let clip_mov = dir.create_file("clip.mov");
        let clip_avi = dir.create_file("clip.avi");
        let photo_png = dir.create_file("photo.png");
        let song_mp3 = dir.create_file("song.mp3");
        let notes_txt = dir.create_file("notes.txt");
        let subfolder = dir.create_dir("folder");

        assert_eq!(
            validate_edit_video_paths(Vec::new()),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_edit_video_paths(vec![clip_mp4.clone(), clip_mkv.clone()]),
            Err(SelectionError::SingleVideoOnly)
        );
        assert_eq!(
            validate_edit_video_paths(vec![photo_png.clone(), clip_mp4.clone()]),
            Err(SelectionError::SingleVideoOnly)
        );
        assert_eq!(
            validate_edit_video_paths(vec![subfolder]),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_edit_video_paths(vec![dir.root.join("missing.mp4")]),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_edit_video_paths(vec![photo_png]),
            Err(SelectionError::VideoOnly)
        );
        assert_eq!(
            validate_edit_video_paths(vec![song_mp3]),
            Err(SelectionError::VideoOnly)
        );
        assert_eq!(
            validate_edit_video_paths(vec![notes_txt]),
            Err(SelectionError::VideoOnly)
        );

        for video in [clip_mp4, clip_mkv, clip_webm, clip_mov, clip_avi] {
            assert_eq!(validate_edit_video_paths(vec![video.clone()]), Ok(video));
        }
    }

    #[test]
    fn formats_video_metadata_and_original_format_labels() {
        let meta_with_audio = VideoMetadata {
            duration_secs: 83.4,
            width: Some(1920),
            height: Some(1080),
            has_audio: true,
            source_format: OutputFormat::Mp4,
        };
        assert_eq!(
            format_video_metadata(&meta_with_audio, &ZH_CN),
            "01:23.4 · 1920×1080 · 有音轨"
        );
        assert_eq!(
            format_video_metadata(&meta_with_audio, &EN),
            "01:23.4 · 1920×1080 · Audio"
        );

        let meta_silent = VideoMetadata {
            duration_secs: 5.0,
            width: None,
            height: None,
            has_audio: false,
            source_format: OutputFormat::Mkv,
        };
        assert_eq!(
            format_video_metadata(&meta_silent, &ZH_CN),
            "00:05.0 · 无音轨"
        );
        assert_eq!(
            format_video_metadata(&meta_silent, &EN),
            "00:05.0 · No audio"
        );

        assert_eq!(
            video_edit_format_label(OutputFormat::Mp4, OutputFormat::Mp4, &ZH_CN),
            "MP4 (原格式)"
        );
        assert_eq!(
            video_edit_format_label(OutputFormat::Mkv, OutputFormat::Mp4, &ZH_CN),
            "MKV"
        );
        assert_eq!(
            video_edit_format_label(OutputFormat::Webm, OutputFormat::Webm, &EN),
            "WEBM (Original)"
        );
    }
}
