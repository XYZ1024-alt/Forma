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
        ConversionItem, spawn_conversion,
    },
    formats::{
        ConversionOptions, MediaKind, OutputFormat, QUALITY_PRESETS, QualityPreset,
        RESOLUTION_PRESETS, ResolutionPreset, SUPPORTED_EXTENSIONS, available_output_formats,
        detect_media_kind,
    },
};

const FOCUS_LOSS_GRACE: Duration = Duration::from_secs(2);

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
    PickFile,
    AcceptDropped(Vec<PathBuf>),
    RemoveFile(usize),
    ClearFiles,
    PickOutputDir,
    ClearOutputDir,
    StartConversion,
    CancelConversion,
    OpenFolder,
    NewConversion,
    Hide,
    SetLanguage(Language),
    Back,
}

#[derive(Clone, Copy)]
struct Strings {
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
    ffmpeg_not_found: &'static str,
    quit: &'static str,
    media_files: &'static str,
    language_zh: &'static str,
    language_en: &'static str,
    language_separator: &'static str,
    close_window: &'static str,
}

const ZH_CN: Strings = Strings {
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
    ffmpeg_not_found: "Forma 旁或系统 PATH 中未找到 FFmpeg",
    quit: "退出 Forma",
    media_files: "媒体文件",
    language_zh: "中文",
    language_en: "EN",
    language_separator: "|",
    close_window: "×",
};

const EN: Strings = Strings {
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
    ffmpeg_not_found: "FFmpeg was not found next to Forma or on PATH",
    quit: "Quit Forma",
    media_files: "Media files",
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
    language: Language,
    selected_files: Vec<PathBuf>,
    media_kind: Option<MediaKind>,
    selected_format: Option<OutputFormat>,
    options: ConversionOptions,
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

        creation_context.egui_ctx.request_repaint();
        Ok(Self {
            language: Language::ZhCn,
            selected_files: Vec::new(),
            media_kind: None,
            selected_format: None,
            options: ConversionOptions::default(),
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

    fn execute_action(
        &mut self,
        action: AppAction,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
    ) {
        match action {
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
            AppAction::AcceptDropped(paths) => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.focused_since_show = false;
                self.focus_lost_at = None;
                if let Some(window) = frame.winit_window() {
                    window.focus_window();
                }
                self.select_inputs(paths);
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
                    self.options.output_dir = Some(dir);
                }
            }
            AppAction::ClearOutputDir => {
                if matches!(self.state, AppState::Running(_)) {
                    return;
                }
                self.options.output_dir = None;
            }
            AppAction::StartConversion => self.start_conversion(ctx),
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

    fn open_output_folder(&mut self) {
        let AppState::Completed {
            summary,
            action_error,
        } = &mut self.state
        else {
            return;
        };
        let target_dir = self.options.output_dir.as_deref().or_else(|| {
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
        self.clear_selection();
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
        let target_summary = self.selected_format.map(|format| {
            format!(
                "→ {}",
                format_display_label(format, self.media_kind, strings)
            )
        });
        let cancel_label = if running.cancelling {
            strings.cancelling
        } else {
            strings.cancel
        };

        let mut cancel_clicked = false;
        ui.vertical_centered(|ui| {
            ui.add_space(52.0);
            ui.heading(strings.converting);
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
                strings.cancelled.to_owned()
            };
            ui.vertical_centered(|ui| {
                ui.add_space(if has_failures { 16.0 } else { 64.0 });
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
            ui.vertical_centered(|ui| {
                ui.add_space(56.0);
                if summary.total <= 1 {
                    ui.heading(strings.completed);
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
            buttons.push((strings.new_conversion, AppAction::NewConversion));
            buttons.push((strings.close, AppAction::Hide));
            self.render_action_row(ui, buttons);
            return;
        }

        let heading = if has_succeeded {
            strings.partially_completed
        } else {
            strings.conversion_failed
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
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            match error {
                AppError::Selection(error) => {
                    ui.heading(match error {
                        SelectionError::NotAFile => strings.not_a_file,
                        SelectionError::UnsupportedFormat => strings.unsupported_format,
                        SelectionError::MixedMediaTypes => strings.mixed_media_types,
                    });
                }
                AppError::Conversion(failure) => {
                    ui.heading(strings.conversion_failed);
                    ui.add_space(12.0);
                    let message = failure_message(failure, strings);
                    egui::ScrollArea::vertical()
                        .id_salt("conversion-error-detail")
                        .max_height(180.0)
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
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                self.render_header(ui, strings);
                match state {
                    AppState::Idle => self.render_controls(ui, strings),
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
}
