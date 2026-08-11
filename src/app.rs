use std::{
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
        ConversionEvent, ConversionFailure, ConversionHandle, ConversionRequest, spawn_conversion,
    },
    formats::{
        IMAGE_FORMATS, MediaKind, OutputFormat, SUPPORTED_EXTENSIONS, VIDEO_FORMATS,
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
    MultipleFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AppError {
    Selection(SelectionError),
    Conversion(ConversionFailure),
}

#[derive(Debug, Clone, PartialEq)]
enum AppState {
    Idle,
    Running {
        progress: Option<f32>,
    },
    Completed {
        output: PathBuf,
        action_error: Option<String>,
    },
    Error(AppError),
}

#[derive(Debug)]
enum AppAction {
    PickFile,
    AcceptDropped(Vec<PathBuf>),
    StartConversion,
    OpenFolder,
    Hide,
    SetLanguage(Language),
    Back,
}

#[derive(Clone, Copy)]
struct Strings {
    select_file: &'static str,
    output_format: &'static str,
    convert: &'static str,
    converting: &'static str,
    completed: &'static str,
    open_folder: &'static str,
    close: &'static str,
    back: &'static str,
    conversion_failed: &'static str,
    unsupported_format: &'static str,
    not_a_file: &'static str,
    single_file_only: &'static str,
    ffmpeg_not_found: &'static str,
    quit: &'static str,
    media_files: &'static str,
    language_zh: &'static str,
    language_en: &'static str,
    language_separator: &'static str,
    close_window: &'static str,
}

const ZH_CN: Strings = Strings {
    select_file: "选择文件",
    output_format: "输出格式",
    convert: "开始转换",
    converting: "正在转换",
    completed: "转换完成",
    open_folder: "打开文件夹",
    close: "关闭",
    back: "返回",
    conversion_failed: "转换失败",
    unsupported_format: "不支持的文件格式",
    not_a_file: "所选路径不是文件",
    single_file_only: "一次只能转换一个文件",
    ffmpeg_not_found: "Forma 旁或系统 PATH 中未找到 FFmpeg",
    quit: "退出 Forma",
    media_files: "媒体文件",
    language_zh: "中文",
    language_en: "EN",
    language_separator: "|",
    close_window: "×",
};

const EN: Strings = Strings {
    select_file: "Select file",
    output_format: "Output format",
    convert: "Convert",
    converting: "Converting",
    completed: "Conversion complete",
    open_folder: "Open folder",
    close: "Close",
    back: "Back",
    conversion_failed: "Conversion failed",
    unsupported_format: "Unsupported file format",
    not_a_file: "Selected path is not a file",
    single_file_only: "Only one file can be converted at a time",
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
    selected_file: Option<PathBuf>,
    media_kind: Option<MediaKind>,
    selected_format: Option<OutputFormat>,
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
            selected_file: None,
            media_kind: None,
            selected_format: None,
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

    fn strings(&self) -> &'static Strings {
        match self.language {
            Language::ZhCn => &ZH_CN,
            Language::En => &EN,
        }
    }

    fn select_input(&mut self, path: PathBuf) {
        if !path.is_file() {
            self.state = AppState::Error(AppError::Selection(SelectionError::NotAFile));
            return;
        }
        let Some(media_kind) = detect_media_kind(&path) else {
            self.state = AppState::Error(AppError::Selection(SelectionError::UnsupportedFormat));
            return;
        };

        if self.media_kind != Some(media_kind) {
            self.selected_format = None;
        }
        self.selected_file = Some(path);
        self.media_kind = Some(media_kind);
        self.state = AppState::Idle;
    }

    fn execute_action(
        &mut self,
        action: AppAction,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
    ) {
        match action {
            AppAction::PickFile => {
                self.focused_since_show = false;
                self.focus_lost_at = None;
                let selected = rfd::FileDialog::new()
                    .add_filter(self.strings().media_files, SUPPORTED_EXTENSIONS)
                    .pick_file();
                if let Some(window) = frame.winit_window() {
                    window.focus_window();
                }
                if let Some(path) = selected {
                    self.select_input(path);
                }
            }
            AppAction::AcceptDropped(paths) => {
                self.focused_since_show = false;
                self.focus_lost_at = None;
                if let Some(window) = frame.winit_window() {
                    window.focus_window();
                }

                match paths.as_slice() {
                    [_first, _second, ..] => {
                        self.state =
                            AppState::Error(AppError::Selection(SelectionError::MultipleFiles));
                    }
                    [path] => self.select_input(path.clone()),
                    [] => {
                        self.state = AppState::Error(AppError::Selection(SelectionError::NotAFile));
                    }
                }
            }
            AppAction::StartConversion => self.start_conversion(ctx),
            AppAction::OpenFolder => self.open_output_folder(),
            AppAction::Hide => {
                if matches!(self.state, AppState::Completed { .. }) {
                    self.reset_to_idle();
                }
                self.hide_window(frame);
            }
            AppAction::SetLanguage(language) => {
                self.language = language;
                self.quit_item.set_text(self.strings().quit);
            }
            AppAction::Back => self.state = AppState::Idle,
        }
    }

    fn start_conversion(&mut self, ctx: &egui::Context) {
        if self.conversion.is_some() || !matches!(self.state, AppState::Idle) {
            return;
        }
        let (Some(input), Some(format)) = (self.selected_file.clone(), self.selected_format) else {
            return;
        };

        self.state = AppState::Running { progress: None };
        self.conversion = Some(spawn_conversion(
            ConversionRequest { input, format },
            ctx.clone(),
        ));
    }

    fn open_output_folder(&mut self) {
        let AppState::Completed {
            output,
            action_error,
        } = &mut self.state
        else {
            return;
        };
        let result = output
            .parent()
            .context("converted output has no parent directory")
            .and_then(|directory| {
                open::that_detached(directory).context("failed to open the output directory")
            });
        *action_error = result.err().map(|error| format!("{error:#}"));
    }

    fn reset_to_idle(&mut self) {
        self.selected_file = None;
        self.media_kind = None;
        self.selected_format = None;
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
                ConversionEvent::Progress(progress) => {
                    if let AppState::Running {
                        progress: current_progress,
                    } = &mut self.state
                    {
                        *current_progress = progress;
                    }
                }
                ConversionEvent::Finished(_)
                | ConversionEvent::Failed(_)
                | ConversionEvent::Cancelled => terminal = Some(event),
            }
        }

        let Some(terminal) = terminal else {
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

        self.state = match terminal {
            ConversionEvent::Finished(output) => AppState::Completed {
                output,
                action_error: None,
            },
            ConversionEvent::Failed(failure) => AppState::Error(AppError::Conversion(failure)),
            ConversionEvent::Cancelled => AppState::Idle,
            ConversionEvent::Progress(_) => unreachable!("progress is not terminal"),
        };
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

    fn render_header(&mut self, ui: &mut egui::Ui, strings: Strings) {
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

    fn render_controls(&mut self, ui: &mut egui::Ui, strings: Strings, enabled: bool) {
        ui.label(format!("1 {}", strings.select_file));
        let file_label = self
            .selected_file
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| strings.select_file.to_owned());
        if ui
            .add_enabled(
                enabled,
                egui::Button::new(file_label).min_size(egui::vec2(328.0, 30.0)),
            )
            .clicked()
        {
            self.queue_action(ui.ctx(), AppAction::PickFile);
        }

        ui.add_space(4.0);
        ui.label(format!("2 {}", strings.output_format));
        ui.add_enabled_ui(enabled && self.media_kind.is_some(), |ui| {
            egui::ComboBox::from_id_salt("output-format")
                .selected_text(
                    self.selected_format
                        .map(OutputFormat::label)
                        .unwrap_or(strings.output_format),
                )
                .width(316.0)
                .show_ui(ui, |ui| {
                    let formats = match self.media_kind {
                        Some(MediaKind::Image) => IMAGE_FORMATS,
                        Some(MediaKind::Video) => VIDEO_FORMATS,
                        None => &[],
                    };
                    for format in formats {
                        ui.selectable_value(
                            &mut self.selected_format,
                            Some(*format),
                            format.label(),
                        );
                    }
                });
        });

        ui.add_space(4.0);
        ui.label(format!("3 {}", strings.convert));
        let can_start = enabled
            && self.selected_file.is_some()
            && self.selected_format.is_some()
            && self.conversion.is_none();
        if ui
            .add_enabled(
                can_start,
                egui::Button::new(strings.convert).min_size(egui::vec2(328.0, 30.0)),
            )
            .clicked()
        {
            self.queue_action(ui.ctx(), AppAction::StartConversion);
        }
    }

    fn render_running(&mut self, ui: &mut egui::Ui, strings: Strings, progress: Option<f32>) {
        self.render_controls(ui, strings, false);
        ui.add_space(6.0);
        ui.label(strings.converting);
        match progress {
            Some(progress) => {
                ui.add(
                    ProgressBar::new(progress)
                        .show_percentage()
                        .desired_width(328.0),
                );
            }
            None => {
                ui.add(ProgressBar::new(0.0).animate(true).desired_width(328.0));
            }
        }
    }

    fn render_completed(
        &mut self,
        ui: &mut egui::Ui,
        strings: Strings,
        output: &Path,
        action_error: Option<&str>,
    ) {
        ui.vertical_centered(|ui| {
            ui.add_space(26.0);
            ui.heading(strings.completed);
            ui.add_space(8.0);
            ui.label(output.file_name().map_or_else(
                || output.display().to_string(),
                |name| name.to_string_lossy().into(),
            ));
            if let Some(error) = action_error {
                ui.add_space(6.0);
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.add_space(18.0);
            if ui.button(strings.open_folder).clicked() {
                self.queue_action(ui.ctx(), AppAction::OpenFolder);
            }
            if ui.button(strings.close).clicked() {
                self.queue_action(ui.ctx(), AppAction::Hide);
            }
        });
    }

    fn render_error(&mut self, ui: &mut egui::Ui, strings: Strings, error: &AppError) {
        ui.vertical_centered(|ui| {
            ui.add_space(24.0);
            match error {
                AppError::Selection(error) => {
                    ui.heading(match error {
                        SelectionError::NotAFile => strings.not_a_file,
                        SelectionError::UnsupportedFormat => strings.unsupported_format,
                        SelectionError::MultipleFiles => strings.single_file_only,
                    });
                }
                AppError::Conversion(failure) => {
                    ui.heading(strings.conversion_failed);
                    ui.add_space(8.0);
                    ui.label(match failure {
                        ConversionFailure::FfmpegNotFound => strings.ffmpeg_not_found,
                        ConversionFailure::Other(error) => error,
                    });
                }
            }
            ui.add_space(18.0);
            if ui.button(strings.back).clicked() {
                self.queue_action(ui.ctx(), AppAction::Back);
            }
        });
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
        if !dropped_files.is_empty() {
            let paths = dropped_files
                .into_iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            self.queue_action(ui.ctx(), AppAction::AcceptDropped(paths));
        }

        let strings = *self.strings();
        let state = self.state.clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(egui::Margin::same(18)))
            .show(ui, |ui| {
                self.render_header(ui, strings);
                match state {
                    AppState::Idle => self.render_controls(ui, strings, true),
                    AppState::Running { progress } => {
                        self.render_running(ui, strings, progress);
                    }
                    AppState::Completed {
                        output,
                        action_error,
                    } => self.render_completed(ui, strings, &output, action_error.as_deref()),
                    AppState::Error(error) => self.render_error(ui, strings, &error),
                }
            });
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
    fn defers_focus_hide_for_external_drag() {
        assert!(should_defer_focus_hide(true, false, FOCUS_LOSS_GRACE));
        assert!(should_defer_focus_hide(false, true, FOCUS_LOSS_GRACE));
        assert!(should_defer_focus_hide(false, false, Duration::ZERO));
        assert!(!should_defer_focus_hide(false, false, FOCUS_LOSS_GRACE));
    }
}
