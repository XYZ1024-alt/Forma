mod convert_view;
mod edit_view;
mod i18n;
mod icons;
mod theme;
mod widgets;

use std::{
    cell::Cell,
    collections::HashSet,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use crate::{
    conversion::{
        BatchConversionRequest, BatchSummary, ConversionEvent, ConversionFailure, ConversionHandle,
        ConversionItem, VideoEditRequest, spawn_conversion, spawn_video_edit,
    },
    formats::{
        ConversionOptions, DEFAULT_CUSTOM_QUALITY, GifWidthPreset, ImageScalePreset, MediaKind,
        OutputFormat, QualityPreset, QualitySetting, SUPPORTED_EXTENSIONS, VIDEO_EXTENSIONS,
        VIDEO_FORMATS, VideoResolutionPreset, available_output_formats, detect_media_kind,
        detect_video_format,
    },
    notify::UiNotifier,
    platform::{
        self, FOCUS_LOSS_GRACE, NativeAppearance, NativeWindowHandle, TrayRect,
        decode_png_render_image, decode_png_rgba, extract_window_handle, primary_mouse_button_down,
        rgba_to_render_image, should_defer_focus_hide,
    },
    tray::{TrayCommand, TrayController},
    video_edit::{
        CropRatio, MIN_CLIP_DURATION_SECS, ProbeEvent, Rotation, SpeedPreset, ThumbnailEvent,
        ThumbnailSlot, VideoEditSettings, VideoMetadata, format_timestamp, parse_timestamp,
        spawn_thumbnail_extract, spawn_video_probe,
    },
};
use anyhow::{Context as _, Result};
use gpui::{
    Animation, AnimationExt as _, App, Application, Bounds, Context, ExternalPaths, FocusHandle,
    Focusable, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Render, RenderImage, Subscription, Task, Window, WindowBackgroundAppearance,
    WindowControlArea, div, ease_out_quint, img, prelude::*, px,
};

use self::{
    i18n::{Language, strings_for},
    icons::{IconKind, icon},
    theme::{Theme, ThemeMode},
    widgets::{
        TimelineHitZone, dropzone_overlay, icon_button, quality_percent_for_x, timeline_hit_zone,
        timeline_ratio_for_x,
    },
};

pub const UI_FONT_FAMILY: &str = ".SystemUIFont";
#[cfg(windows)]
pub const MONOSPACE_FONT_FAMILY: &str = "Consolas";
#[cfg(target_os = "macos")]
pub const MONOSPACE_FONT_FAMILY: &str = "Menlo";
#[cfg(not(any(windows, target_os = "macos")))]
pub const MONOSPACE_FONT_FAMILY: &str = "monospace";
pub const POPUP_WIDTH: f32 = 580.0;
pub const POPUP_HEIGHT: f32 = 552.0;

const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/forma.png");
const THUMBNAIL_DEBOUNCE: Duration = Duration::from_millis(150);
const MAX_TIMECODE_INPUT_CHARS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveTab {
    Convert,
    VideoEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectionError {
    NotAFile,
    UnsupportedFormat,
    MixedMediaTypes,
    SingleVideoOnly,
    VideoOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AppError {
    Selection(SelectionError),
    Conversion(ConversionFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JobKind {
    Convert,
    VideoEdit,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct RunningState {
    pub kind: JobKind,
    pub current_index: usize,
    pub total: usize,
    pub current_input: PathBuf,
    pub progress: Option<f32>,
    pub cancelling: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum AppState {
    Idle,
    Running(RunningState),
    Completed {
        kind: JobKind,
        summary: BatchSummary,
        size_totals: Option<(u64, u64)>,
        action_error: Option<String>,
    },
    Error(AppError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimeField {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ActiveSliderDrag {
    TrimStart,
    TrimEnd,
    TrimRange {
        anchor_ratio: f64,
        initial_start: f64,
        initial_end: f64,
    },
    Volume,
    ConvertQuality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConvertFormatGroup {
    Video,
    AnimatedGif,
    Audio,
}

struct TrayHandles {
    tray: Option<TrayController>,
    tray_commands: mpsc::Receiver<TrayCommand>,
    wake_rx: async_channel::Receiver<()>,
    notifier: UiNotifier,
}

pub(super) struct FormaApp {
    pub(super) active_tab: ActiveTab,
    pub(super) language: Language,
    pub(super) theme_mode: ThemeMode,
    pub(super) pinned: bool,
    pub(super) state: AppState,
    pub(super) selected_files: Vec<PathBuf>,
    pub(super) file_sizes: Vec<Option<u64>>,
    pub(super) media_kind: Option<MediaKind>,
    pub(super) selected_format: Option<OutputFormat>,
    pub(super) convert_video_group: ConvertFormatGroup,
    pub(super) options: ConversionOptions,
    pub(super) custom_quality_percent: u8,
    pub(super) quality_slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) edit_file: Option<PathBuf>,
    pub(super) edit_file_size: Option<u64>,
    pub(super) edit_metadata: Option<VideoMetadata>,
    pub(super) edit_settings: Option<VideoEditSettings>,
    pub(super) edit_probing: bool,
    pub(super) edit_start_text: String,
    pub(super) edit_end_text: String,
    pub(super) edit_start_thumb: Option<Arc<RenderImage>>,
    pub(super) edit_end_thumb: Option<Arc<RenderImage>>,
    pub(super) edit_start_thumb_loading: bool,
    pub(super) edit_end_thumb_loading: bool,
    pub(super) focused_time_field: Option<TimeField>,
    pub(super) active_drag: Option<ActiveSliderDrag>,
    pub(super) timeline_hover_ratio: Option<f64>,
    pub(super) timeline_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) volume_bounds: Rc<Cell<Bounds<Pixels>>>,

    native_handle: Option<NativeWindowHandle>,
    app_icon: Arc<RenderImage>,
    focus_handle: FocusHandle,
    notifier: UiNotifier,
    conversion: Option<ConversionHandle>,
    probe_request_id: u64,
    start_thumb_request_id: u64,
    end_thumb_request_id: u64,
    probe_tx: mpsc::Sender<ProbeEvent>,
    probe_rx: mpsc::Receiver<ProbeEvent>,
    thumb_tx: mpsc::Sender<ThumbnailEvent>,
    thumb_rx: mpsc::Receiver<ThumbnailEvent>,
    tray: Option<TrayController>,
    tray_commands: mpsc::Receiver<TrayCommand>,
    window_visible: bool,
    focused_since_show: bool,
    focus_lost_at: Option<Instant>,
    dialog_open: bool,
    quit_requested: bool,
    tab_switch_generation: u64,
    _subscriptions: Vec<Subscription>,
    _event_task: Task<()>,
    _focus_hide_task: Option<Task<()>>,
    _start_thumb_debounce_task: Option<Task<()>>,
    _end_thumb_debounce_task: Option<Task<()>>,
    _dialog_task: Option<Task<()>>,
}

fn native_appearance(mode: ThemeMode, resolved_is_dark: bool) -> NativeAppearance {
    match mode {
        ThemeMode::System => NativeAppearance::System { resolved_is_dark },
        ThemeMode::Light => NativeAppearance::Light,
        ThemeMode::Dark => NativeAppearance::Dark,
    }
}

/// Launch the GPUI application with the native system tray icon and studio window.
pub fn run() -> Result<()> {
    let (icon_rgba, icon_w, icon_h) =
        decode_png_rgba(APP_ICON_PNG).context("failed to decode the Forma tray icon")?;
    let app_icon =
        decode_png_render_image(APP_ICON_PNG).context("failed to build the GPUI app icon")?;

    let mut icon_slot = Some((icon_rgba, icon_w, icon_h));

    Application::new().run(move |cx: &mut App| {
        platform::configure_app_for_tray();

        let (wake_tx, wake_rx) = async_channel::bounded::<()>(1);
        let notifier = UiNotifier::new(move || {
            let _ = wake_tx.try_send(());
        });

        let (icon_rgba, icon_w, icon_h) = icon_slot
            .take()
            .expect("Application::run callback only runs once");
        let default_strings = strings_for(Language::default());
        let (tray_tx, tray_commands) = mpsc::channel();
        let tray = match TrayController::new(
            icon_rgba,
            icon_w,
            icon_h,
            default_strings.toggle_window,
            default_strings.quit,
            tray_tx,
            notifier.clone(),
        ) {
            Ok(tray) => tray,
            Err(error) => {
                eprintln!("failed to initialize Forma system tray: {error:#}");
                cx.quit();
                return;
            }
        };

        let tray_handles = TrayHandles {
            tray,
            tray_commands,
            wake_rx,
            notifier,
        };

        let window_options = platform::popup_window_options(
            POPUP_WIDTH,
            POPUP_HEIGHT,
            WindowBackgroundAppearance::Blurred,
            cx,
        );

        let app_icon = Arc::clone(&app_icon);

        if let Err(error) = cx.open_window(window_options, move |window, cx| {
            let native_handle = extract_window_handle(window);
            if let Some(handle) = native_handle {
                platform::configure_popup_window(handle);
                let initial_theme = Theme::resolve(ThemeMode::default(), window.appearance());
                platform::set_window_appearance(
                    handle,
                    native_appearance(ThemeMode::default(), initial_theme.is_dark),
                );
            }
            cx.new(|cx| FormaApp::new(window, cx, native_handle, app_icon, tray_handles))
        }) {
            eprintln!("failed to open Forma window: {error:#}");
            cx.quit();
        }
    });

    Ok(())
}

impl FormaApp {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        native_handle: Option<NativeWindowHandle>,
        app_icon: Arc<RenderImage>,
        tray: TrayHandles,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let (probe_tx, probe_rx) = mpsc::channel();
        let (thumb_tx, thumb_rx) = mpsc::channel();
        let starts_visible = platform::starts_visible();
        if starts_visible {
            window.focus(&focus_handle);
        }

        let weak_for_close = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak_for_close
                .update(cx, |this, cx| {
                    if this.quit_requested {
                        return true;
                    }
                    this.close_or_hide_window(window, cx);
                    false
                })
                .unwrap_or(true)
        });

        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            this.handle_activation_change(window, cx);
        });
        let appearance_sub = cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_native_theme(window);
            window.refresh();
            cx.notify();
        });

        let wake_rx = tray.wake_rx;
        let event_task = cx.spawn_in(window, async move |this, cx| {
            while wake_rx.recv().await.is_ok() {
                let Ok(()) = this.update_in(cx, |this, window, cx| {
                    this.drain_all_events(window, cx);
                }) else {
                    break;
                };
            }
        });

        Self {
            active_tab: ActiveTab::Convert,
            language: Language::default(),
            theme_mode: ThemeMode::default(),
            pinned: false,
            state: AppState::Idle,
            selected_files: Vec::new(),
            file_sizes: Vec::new(),
            media_kind: None,
            selected_format: None,
            convert_video_group: ConvertFormatGroup::Video,
            options: ConversionOptions::default(),
            custom_quality_percent: DEFAULT_CUSTOM_QUALITY,
            quality_slider_bounds: Rc::new(Cell::new(Bounds::default())),
            edit_file: None,
            edit_file_size: None,
            edit_metadata: None,
            edit_settings: None,
            edit_probing: false,
            edit_start_text: String::new(),
            edit_end_text: String::new(),
            edit_start_thumb: None,
            edit_end_thumb: None,
            edit_start_thumb_loading: false,
            edit_end_thumb_loading: false,
            focused_time_field: None,
            active_drag: None,
            timeline_hover_ratio: None,
            timeline_bounds: Rc::new(Cell::new(Bounds::default())),
            volume_bounds: Rc::new(Cell::new(Bounds::default())),
            native_handle,
            app_icon,
            focus_handle,
            notifier: tray.notifier,
            conversion: None,
            probe_request_id: 0,
            start_thumb_request_id: 0,
            end_thumb_request_id: 0,
            probe_tx,
            probe_rx,
            thumb_tx,
            thumb_rx,
            tray: tray.tray,
            tray_commands: tray.tray_commands,
            window_visible: starts_visible,
            focused_since_show: starts_visible,
            focus_lost_at: None,
            dialog_open: false,
            quit_requested: false,
            tab_switch_generation: 0,
            _subscriptions: vec![activation_sub, appearance_sub],
            _event_task: event_task,
            _focus_hide_task: None,
            _start_thumb_debounce_task: None,
            _end_thumb_debounce_task: None,
            _dialog_task: None,
        }
    }

    fn resolve_native_handle(&mut self, window: &Window) -> Option<NativeWindowHandle> {
        if self.native_handle.is_none() {
            self.native_handle = extract_window_handle(window);
        }
        self.native_handle
    }

    fn can_hide_to_tray(&self) -> bool {
        self.tray.as_ref().is_some_and(TrayController::is_active)
    }

    fn sync_native_theme(&mut self, window: &Window) {
        if let Some(handle) = self.resolve_native_handle(window) {
            let resolved = Theme::resolve(self.theme_mode, window.appearance());
            platform::set_window_appearance(
                handle,
                native_appearance(self.theme_mode, resolved.is_dark),
            );
        }
    }

    fn drain_all_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drain_tray_commands(window, cx);
        if self.quit_requested && self.conversion.is_none() {
            return;
        }
        self.drain_conversion_events(cx);
        self.drain_probe_events(cx);
        self.drain_thumbnail_events(cx);
        cx.notify();
    }

    fn drain_tray_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands: Vec<_> = self.tray_commands.try_iter().collect();
        for command in commands {
            match command {
                TrayCommand::Quit => {
                    self.request_quit(cx);
                    return;
                }
                TrayCommand::ToggleAt(rect) => {
                    if self.window_visible {
                        self.hide_window(window, cx);
                    } else {
                        self.show_popup(Some(rect), window);
                    }
                }
                TrayCommand::Toggle => {
                    if self.window_visible {
                        self.hide_window(window, cx);
                    } else {
                        self.show_popup(None, window);
                    }
                }
            }
        }
    }

    fn drain_conversion_events(&mut self, cx: &mut Context<Self>) {
        let events = self
            .conversion
            .as_ref()
            .map(|handle| handle.events.try_iter().collect::<Vec<_>>())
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

        let job_kind = match &self.state {
            AppState::Running(running) => running.kind,
            _ => match self.active_tab {
                ActiveTab::Convert => JobKind::Convert,
                ActiveTab::VideoEdit => JobKind::VideoEdit,
            },
        };

        let join_result = self
            .conversion
            .as_mut()
            .context("conversion handle disappeared before completion")
            .and_then(ConversionHandle::join);
        self.conversion = None;

        if self.quit_requested {
            cx.quit();
            return;
        }
        if let Err(error) = join_result {
            self.state = AppState::Error(AppError::Conversion(ConversionFailure::Other(format!(
                "{error:#}"
            ))));
            return;
        }

        self.state = resolve_completed_state(job_kind, summary);
    }

    fn drain_probe_events(&mut self, _cx: &mut Context<Self>) {
        let events: Vec<_> = self.probe_rx.try_iter().collect();
        for event in events {
            let ProbeEvent::Finished { request_id, result } = event;
            if request_id != self.probe_request_id {
                continue;
            }
            self.edit_probing = false;
            match result {
                Ok(meta) => {
                    let settings =
                        VideoEditSettings::for_metadata(&meta, self.options.output_dir.clone());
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
                    );
                    self.dispatch_thumbnail_extract(ThumbnailSlot::End, end_secs, duration_secs);
                }
                Err(error) => {
                    self.clear_edit_video_state();
                    if self.active_tab == ActiveTab::VideoEdit
                        && !matches!(self.state, AppState::Running(_))
                    {
                        self.state =
                            AppState::Error(AppError::Conversion(ConversionFailure::Other(error)));
                    }
                }
            }
        }
    }

    fn drain_thumbnail_events(&mut self, _cx: &mut Context<Self>) {
        let events: Vec<_> = self.thumb_rx.try_iter().collect();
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
                        self.edit_start_thumb = rgba_to_render_image(
                            frame.width as u32,
                            frame.height as u32,
                            frame.rgba,
                        );
                    }
                }
                ThumbnailSlot::End => {
                    self.edit_end_thumb_loading = false;
                    if let Ok(frame) = event.result {
                        self.edit_end_thumb = rgba_to_render_image(
                            frame.width as u32,
                            frame.height as u32,
                            frame.rgba,
                        );
                    }
                }
            }
        }
    }

    fn show_popup(&mut self, tray_rect: Option<TrayRect>, window: &mut Window) {
        if self.quit_requested {
            return;
        }
        self.sync_native_theme(window);
        let anchor_rect = tray_rect.or_else(|| self.tray.as_ref().and_then(TrayController::rect));
        let focused_now = if let Some(handle) = self.resolve_native_handle(window) {
            let shown = if let Some(rect) = anchor_rect {
                platform::show_popup_near_tray(handle, rect, POPUP_WIDTH, POPUP_HEIGHT)
            } else {
                platform::show_popup_window(handle, None, None)
            };
            if !shown {
                window.activate_window();
            }
            platform::is_window_foreground(handle) || window.is_window_active()
        } else {
            window.activate_window();
            window.is_window_active()
        };
        window.focus(&self.focus_handle);
        self.window_visible = true;
        self.focused_since_show = focused_now;
        self.focus_lost_at = None;
        self._focus_hide_task = None;
    }

    fn request_quit(&mut self, cx: &mut Context<Self>) {
        if self.quit_requested {
            return;
        }
        self.quit_requested = true;
        if let Some(conversion) = &self.conversion {
            if let AppState::Running(running) = &mut self.state {
                running.cancelling = true;
            }
            let _ = conversion.cancel();
            cx.notify();
        } else {
            cx.quit();
        }
    }

    fn handle_activation_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.window_visible {
            return;
        }
        if window.is_window_active() {
            self.focused_since_show = true;
            self.focus_lost_at = None;
            self._focus_hide_task = None;
            return;
        }
        if !platform::auto_hides_on_focus_loss()
            || self.pinned
            || self.dialog_open
            || !self.focused_since_show
        {
            return;
        }
        self.focus_lost_at.get_or_insert_with(Instant::now);
        self.schedule_focus_hide_check(window, cx);
    }

    fn schedule_focus_hide_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !platform::auto_hides_on_focus_loss() || self.pinned || self.dialog_open {
            self.focus_lost_at = None;
            self._focus_hide_task = None;
            return;
        }
        let Some(lost_at) = self.focus_lost_at else {
            return;
        };
        let elapsed = lost_at.elapsed();
        let has_external_drag = cx.has_active_drag();
        let primary_down = primary_mouse_button_down();
        if !should_defer_focus_hide(has_external_drag, primary_down, elapsed) {
            self.hide_window(window, cx);
            return;
        }

        let delay = if has_external_drag || primary_down {
            Duration::from_millis(50)
        } else {
            FOCUS_LOSS_GRACE.saturating_sub(elapsed)
        };
        self._focus_hide_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.window_visible
                    && !this.pinned
                    && !this.dialog_open
                    && !window.is_window_active()
                {
                    this.schedule_focus_hide_check(window, cx);
                }
            });
        }));
    }

    fn switch_tab(&mut self, tab: ActiveTab, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if self.active_tab != tab {
            self.commit_focused_time_field(cx);
            self.active_drag = None;
            self.timeline_hover_ratio = None;
            self.active_tab = tab;
            self.tab_switch_generation = self.tab_switch_generation.wrapping_add(1);
            if !matches!(self.state, AppState::Idle) {
                self.state = AppState::Idle;
            }
            cx.notify();
        }
    }

    fn toggle_pin(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.pinned = !self.pinned;
        if let Some(handle) = self.resolve_native_handle(window) {
            platform::set_window_topmost(handle, self.pinned);
        }
        if self.pinned {
            self.focus_lost_at = None;
            self._focus_hide_task = None;
        }
        cx.notify();
    }

    fn cycle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_mode = self.theme_mode.next();
        self.sync_native_theme(window);
        window.refresh();
        cx.notify();
    }

    fn toggle_language(&mut self, cx: &mut Context<Self>) {
        self.language = self.language.toggle();
        if let Some(tray) = &self.tray {
            let strings = strings_for(self.language);
            tray.set_labels(strings.toggle_window, strings.quit);
        }
        cx.notify();
    }

    fn select_convert_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        match validate_convert_paths(paths) {
            Ok((files, media_kind)) => {
                if self.media_kind != Some(media_kind) {
                    self.selected_format = None;
                    self.convert_video_group = ConvertFormatGroup::Video;
                } else if let Some(format) = self.selected_format
                    && !available_output_formats(media_kind).contains(&format)
                {
                    self.selected_format = None;
                }
                self.file_sizes = files
                    .iter()
                    .map(|path| std::fs::metadata(path).ok().map(|meta| meta.len()))
                    .collect();
                self.selected_files = files;
                self.media_kind = Some(media_kind);
                self.state = AppState::Idle;
            }
            Err(error) => {
                self.state = AppState::Error(AppError::Selection(error));
            }
        }
        cx.notify();
    }

    fn select_edit_video(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        match validate_edit_video_paths(paths) {
            Ok(path) => {
                self.clear_edit_video_state();
                self.edit_file_size = std::fs::metadata(&path).ok().map(|meta| meta.len());
                self.edit_file = Some(path.clone());
                self.edit_probing = true;
                self.state = AppState::Idle;
                self.probe_request_id = self.probe_request_id.wrapping_add(1);
                spawn_video_probe(
                    self.probe_request_id,
                    path,
                    self.probe_tx.clone(),
                    self.notifier.clone(),
                );
            }
            Err(error) => {
                self.state = AppState::Error(AppError::Selection(error));
            }
        }
        cx.notify();
    }

    fn clear_convert_selection_state(&mut self) {
        self.selected_files.clear();
        self.file_sizes.clear();
        self.media_kind = None;
        self.selected_format = None;
        self.convert_video_group = ConvertFormatGroup::Video;
    }

    fn clear_edit_video_state(&mut self) {
        self.edit_file = None;
        self.edit_file_size = None;
        self.edit_metadata = None;
        self.edit_settings = None;
        self.edit_probing = false;
        self.edit_start_text.clear();
        self.edit_end_text.clear();
        self.edit_start_thumb = None;
        self.edit_end_thumb = None;
        self.edit_start_thumb_loading = false;
        self.edit_end_thumb_loading = false;
        self.focused_time_field = None;
        self.active_drag = None;
        self.timeline_hover_ratio = None;
        self._start_thumb_debounce_task = None;
        self._end_thumb_debounce_task = None;
        self.probe_request_id = self.probe_request_id.wrapping_add(1);
        self.start_thumb_request_id = self.start_thumb_request_id.wrapping_add(1);
        self.end_thumb_request_id = self.end_thumb_request_id.wrapping_add(1);
    }

    fn dispatch_thumbnail_extract(
        &mut self,
        slot: ThumbnailSlot,
        timestamp_secs: f64,
        duration_secs: f64,
    ) {
        let Some(input) = self.edit_file.clone() else {
            return;
        };
        let request_id = match slot {
            ThumbnailSlot::Start => {
                self._start_thumb_debounce_task = None;
                self.start_thumb_request_id = self.start_thumb_request_id.wrapping_add(1);
                self.edit_start_thumb_loading = true;
                self.start_thumb_request_id
            }
            ThumbnailSlot::End => {
                self._end_thumb_debounce_task = None;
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
            self.notifier.clone(),
        );
    }

    fn schedule_debounced_thumbnail(
        &mut self,
        slot: ThumbnailSlot,
        timestamp_secs: f64,
        duration_secs: f64,
        cx: &mut Context<Self>,
    ) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(THUMBNAIL_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                this.dispatch_thumbnail_extract(slot, timestamp_secs, duration_secs);
                cx.notify();
            });
        });
        match slot {
            ThumbnailSlot::Start => self._start_thumb_debounce_task = Some(task),
            ThumbnailSlot::End => self._end_thumb_debounce_task = Some(task),
        }
    }

    fn handle_dropped_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.focus_lost_at = None;
        self._focus_hide_task = None;
        self.focused_since_show = if let Some(handle) = self.native_handle {
            platform::focus_window(handle);
            platform::is_window_foreground(handle)
        } else {
            false
        };
        match self.active_tab {
            ActiveTab::Convert => self.select_convert_files(paths, cx),
            ActiveTab::VideoEdit => self.select_edit_video(paths, cx),
        }
    }

    fn handle_root_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some(drag) = self.active_drag {
            if !event.dragging() {
                self.finish_active_drag(cx);
                return;
            }
            self.apply_active_drag_move(drag, event.position, cx);
            return;
        }

        if self.active_tab == ActiveTab::VideoEdit
            && matches!(self.state, AppState::Idle)
            && self.edit_metadata.is_some()
        {
            let bounds = self.timeline_bounds.get();
            let next_hover = if bounds.size.width > px(0.0) && bounds.contains(&event.position) {
                Some(timeline_ratio_for_x(bounds, event.position.x))
            } else {
                None
            };
            if next_hover != self.timeline_hover_ratio {
                self.timeline_hover_ratio = next_hover;
                cx.notify();
            }
        } else if self.timeline_hover_ratio.is_some() {
            self.timeline_hover_ratio = None;
            cx.notify();
        }
    }

    fn apply_active_drag_move(
        &mut self,
        drag: ActiveSliderDrag,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        match drag {
            ActiveSliderDrag::TrimStart => {
                let bounds = self.timeline_bounds.get();
                if bounds.size.width <= px(0.0) {
                    return;
                }
                let ratio = timeline_ratio_for_x(bounds, position.x);
                let Some(duration) = self.edit_metadata.as_ref().map(|m| m.duration_secs) else {
                    return;
                };
                if duration <= 0.0 {
                    return;
                }
                let updated = {
                    let Some(settings) = self.edit_settings.as_mut() else {
                        return;
                    };
                    let max_start = (settings.end_secs - MIN_CLIP_DURATION_SECS).max(0.0);
                    let next_start = (ratio * duration).clamp(0.0, max_start);
                    if (next_start - settings.start_secs).abs() > 1e-4 {
                        settings.start_secs = next_start;
                        self.edit_start_text = format_timestamp(next_start);
                        Some(next_start)
                    } else {
                        None
                    }
                };
                self.timeline_hover_ratio = Some(ratio);
                if let Some(start_secs) = updated {
                    self.schedule_debounced_thumbnail(
                        ThumbnailSlot::Start,
                        start_secs,
                        duration,
                        cx,
                    );
                }
                cx.notify();
            }
            ActiveSliderDrag::TrimEnd => {
                let bounds = self.timeline_bounds.get();
                if bounds.size.width <= px(0.0) {
                    return;
                }
                let ratio = timeline_ratio_for_x(bounds, position.x);
                let Some(duration) = self.edit_metadata.as_ref().map(|m| m.duration_secs) else {
                    return;
                };
                if duration <= 0.0 {
                    return;
                }
                let updated = {
                    let Some(settings) = self.edit_settings.as_mut() else {
                        return;
                    };
                    let min_end = (settings.start_secs + MIN_CLIP_DURATION_SECS).min(duration);
                    let next_end = (ratio * duration).clamp(min_end, duration);
                    if (next_end - settings.end_secs).abs() > 1e-4 {
                        settings.end_secs = next_end;
                        self.edit_end_text = format_timestamp(next_end);
                        Some(next_end)
                    } else {
                        None
                    }
                };
                self.timeline_hover_ratio = Some(ratio);
                if let Some(end_secs) = updated {
                    self.schedule_debounced_thumbnail(ThumbnailSlot::End, end_secs, duration, cx);
                }
                cx.notify();
            }
            ActiveSliderDrag::TrimRange {
                anchor_ratio,
                initial_start,
                initial_end,
            } => {
                let bounds = self.timeline_bounds.get();
                if bounds.size.width <= px(0.0) {
                    return;
                }
                let ratio = timeline_ratio_for_x(bounds, position.x);
                let Some(duration) = self.edit_metadata.as_ref().map(|m| m.duration_secs) else {
                    return;
                };
                if duration <= 0.0 {
                    return;
                }
                let span = (initial_end - initial_start)
                    .max(MIN_CLIP_DURATION_SECS)
                    .min(duration);
                let delta_secs = (ratio - anchor_ratio) * duration;
                let max_start = (duration - span).max(0.0);
                let next_start = (initial_start + delta_secs).clamp(0.0, max_start);
                let next_end = (next_start + span).min(duration);
                let updated = {
                    let Some(settings) = self.edit_settings.as_mut() else {
                        return;
                    };
                    let changed = (next_start - settings.start_secs).abs() > 1e-4
                        || (next_end - settings.end_secs).abs() > 1e-4;
                    if changed {
                        settings.start_secs = next_start;
                        settings.end_secs = next_end;
                        self.edit_start_text = format_timestamp(next_start);
                        self.edit_end_text = format_timestamp(next_end);
                        Some((next_start, next_end))
                    } else {
                        None
                    }
                };
                self.timeline_hover_ratio = Some(ratio);
                if let Some((start_secs, end_secs)) = updated {
                    self.schedule_debounced_thumbnail(
                        ThumbnailSlot::Start,
                        start_secs,
                        duration,
                        cx,
                    );
                    self.schedule_debounced_thumbnail(ThumbnailSlot::End, end_secs, duration, cx);
                }
                cx.notify();
            }
            ActiveSliderDrag::Volume => {
                self.apply_volume_from_x(position.x, cx);
            }
            ActiveSliderDrag::ConvertQuality => {
                self.apply_quality_from_x(position.x, cx);
            }
        }
    }

    fn apply_quality_from_x(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        let bounds = self.quality_slider_bounds.get();
        if bounds.size.width <= px(0.0) {
            return;
        }
        let percent = quality_percent_for_x(bounds, x);
        let next_quality = QualitySetting::custom(percent);
        if self.custom_quality_percent != percent || self.options.quality != next_quality {
            self.custom_quality_percent = percent;
            self.options.quality = next_quality;
            cx.notify();
        }
    }

    fn apply_volume_from_x(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if !self
            .edit_metadata
            .as_ref()
            .is_some_and(|meta| meta.has_audio)
        {
            return;
        }
        let bounds = self.volume_bounds.get();
        if bounds.size.width <= px(0.0) {
            return;
        }
        let ratio = timeline_ratio_for_x(bounds, x);
        let volume = (ratio * 200.0).round().clamp(0.0, 200.0) as u16;
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.volume_percent = volume;
            if volume > 0 && settings.muted {
                settings.muted = false;
            }
            cx.notify();
        }
    }

    fn finish_active_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.active_drag.take() else {
            return;
        };
        if let (Some(duration), Some(settings)) = (
            self.edit_metadata.as_ref().map(|meta| meta.duration_secs),
            self.edit_settings.as_ref(),
        ) {
            let start_secs = settings.start_secs;
            let end_secs = settings.end_secs;
            match drag {
                ActiveSliderDrag::TrimStart => {
                    self.dispatch_thumbnail_extract(ThumbnailSlot::Start, start_secs, duration);
                }
                ActiveSliderDrag::TrimEnd => {
                    self.dispatch_thumbnail_extract(ThumbnailSlot::End, end_secs, duration);
                }
                ActiveSliderDrag::TrimRange { .. } => {
                    self.dispatch_thumbnail_extract(ThumbnailSlot::Start, start_secs, duration);
                    self.dispatch_thumbnail_extract(ThumbnailSlot::End, end_secs, duration);
                }
                ActiveSliderDrag::Volume | ActiveSliderDrag::ConvertQuality => {}
            }
        }
        cx.notify();
    }

    fn cancel_focused_time_field(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.focused_time_field.take() else {
            return;
        };
        if let Some(settings) = self.edit_settings.as_ref() {
            match field {
                TimeField::Start => self.edit_start_text = format_timestamp(settings.start_secs),
                TimeField::End => self.edit_end_text = format_timestamp(settings.end_secs),
            }
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;

        if let Some(field) = self.focused_time_field {
            match key {
                "enter" => self.commit_focused_time_field(cx),
                "escape" => self.cancel_focused_time_field(cx),
                "tab" => {
                    self.commit_focused_time_field(cx);
                    let next = match field {
                        TimeField::Start => TimeField::End,
                        TimeField::End => TimeField::Start,
                    };
                    self.focus_time_field(next, window, cx);
                }
                "backspace" => {
                    let buffer = match field {
                        TimeField::Start => &mut self.edit_start_text,
                        TimeField::End => &mut self.edit_end_text,
                    };
                    buffer.pop();
                    cx.notify();
                }
                _ if !mods.control && !mods.alt && !mods.platform => {
                    let candidate = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .or((key.len() == 1).then_some(key));
                    if let Some(text) = candidate {
                        let buffer = match field {
                            TimeField::Start => &mut self.edit_start_text,
                            TimeField::End => &mut self.edit_end_text,
                        };
                        let mut changed = false;
                        for ch in text.chars() {
                            if (ch.is_ascii_digit() || ch == ':' || ch == '.')
                                && buffer.len() < MAX_TIMECODE_INPUT_CHARS
                            {
                                buffer.push(ch);
                                changed = true;
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        let primary_mod = if cfg!(target_os = "macos") {
            mods.platform && !mods.control
        } else {
            mods.control && !mods.platform
        };
        if primary_mod && !mods.alt && !mods.shift {
            match key {
                "1" => {
                    self.switch_tab(ActiveTab::Convert, cx);
                    return;
                }
                "2" => {
                    self.switch_tab(ActiveTab::VideoEdit, cx);
                    return;
                }
                "w" if cfg!(target_os = "macos") => {
                    self.close_or_hide_window(window, cx);
                    return;
                }
                "q" => {
                    self.request_quit(cx);
                    return;
                }
                _ => {}
            }
        }

        if mods.modified() {
            return;
        }

        match key {
            "escape" => self.close_or_hide_window(window, cx),
            "enter" if matches!(self.state, AppState::Idle) => match self.active_tab {
                ActiveTab::Convert => self.start_conversion(cx),
                ActiveTab::VideoEdit => self.start_video_edit(cx),
            },
            "space"
                if self.active_tab == ActiveTab::VideoEdit
                    && matches!(self.state, AppState::Idle)
                    && self
                        .edit_metadata
                        .as_ref()
                        .is_some_and(|meta| meta.has_audio) =>
            {
                self.toggle_edit_mute(cx);
            }
            _ => {}
        }
    }

    fn begin_file_dialog(&mut self) {
        self.dialog_open = true;
        self.focused_since_show = false;
        self.focus_lost_at = None;
        self._focus_hide_task = None;
        if let Some(handle) = self.native_handle {
            platform::set_window_topmost(handle, false);
        }
    }

    fn finish_file_dialog(&mut self) {
        self.dialog_open = false;
        self.focus_lost_at = None;
        self.focused_since_show = if self.window_visible {
            if let Some(handle) = self.native_handle {
                platform::set_window_topmost(
                    handle,
                    self.pinned || platform::auto_hides_on_focus_loss(),
                );
                platform::focus_window(handle);
                platform::is_window_foreground(handle)
            } else {
                false
            }
        } else {
            false
        };
    }

    pub(super) fn pick_convert_files(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) || self.dialog_open {
            return;
        }
        self.begin_file_dialog();
        let filter_label = strings_for(self.language).media_files;

        self._dialog_task = Some(cx.spawn(async move |this, cx| {
            let selected = run_on_sta_thread(move || {
                rfd::FileDialog::new()
                    .add_filter(filter_label, SUPPORTED_EXTENSIONS)
                    .pick_files()
            })
            .recv()
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |this, cx| {
                this.finish_file_dialog();
                if let Some(paths) = selected
                    && !paths.is_empty()
                {
                    this.select_convert_files(paths, cx);
                } else {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn remove_convert_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if index < self.selected_files.len() {
            self.selected_files.remove(index);
            if index < self.file_sizes.len() {
                self.file_sizes.remove(index);
            }
            if self.selected_files.is_empty() {
                self.media_kind = None;
                self.selected_format = None;
                self.convert_video_group = ConvertFormatGroup::Video;
            }
            cx.notify();
        }
    }

    pub(super) fn clear_convert_files(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.clear_convert_selection_state();
        cx.notify();
    }

    pub(super) fn set_convert_format(&mut self, format: OutputFormat, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.selected_format = Some(format);
        if self.media_kind == Some(MediaKind::Video) {
            self.convert_video_group = if format == OutputFormat::Gif {
                ConvertFormatGroup::AnimatedGif
            } else if VIDEO_FORMATS.contains(&format) {
                ConvertFormatGroup::Video
            } else {
                ConvertFormatGroup::Audio
            };
        }
        cx.notify();
    }

    pub(super) fn set_convert_quality_preset(
        &mut self,
        preset: QualityPreset,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.options.quality = QualitySetting::Preset(preset);
        cx.notify();
    }

    pub(super) fn select_convert_quality_custom(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.options.quality = QualitySetting::custom(self.custom_quality_percent);
        cx.notify();
    }

    pub(super) fn begin_quality_slider_mouse_down(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.active_drag = Some(ActiveSliderDrag::ConvertQuality);
        self.apply_quality_from_x(position.x, cx);
    }

    pub(super) fn set_convert_image_scale(
        &mut self,
        scale: ImageScalePreset,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.options.image_scale = scale;
        cx.notify();
    }

    pub(super) fn set_convert_video_resolution(
        &mut self,
        resolution: VideoResolutionPreset,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.options.video_resolution = resolution;
        cx.notify();
    }

    pub(super) fn set_convert_gif_width(&mut self, width: GifWidthPreset, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.options.gif_width = width;
        cx.notify();
    }

    pub(super) fn pick_output_dir(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) || self.dialog_open {
            return;
        }
        self.begin_file_dialog();
        let initial_dir = self
            .options
            .output_dir
            .as_deref()
            .filter(|dir| dir.is_dir())
            .map(PathBuf::from);

        self._dialog_task = Some(cx.spawn(async move |this, cx| {
            let selected = run_on_sta_thread(move || {
                let mut dialog = rfd::FileDialog::new();
                if let Some(dir) = initial_dir {
                    dialog = dialog.set_directory(dir);
                }
                dialog.pick_folder()
            })
            .recv()
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |this, cx| {
                this.finish_file_dialog();
                if let Some(dir) = selected {
                    this.options.output_dir = Some(dir.clone());
                    if let Some(settings) = &mut this.edit_settings {
                        settings.output_dir = Some(dir);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn clear_output_dir(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.options.output_dir = None;
        if let Some(settings) = &mut self.edit_settings {
            settings.output_dir = None;
        }
        cx.notify();
    }

    pub(super) fn start_conversion(&mut self, cx: &mut Context<Self>) {
        if self.conversion.is_some() || !matches!(self.state, AppState::Idle) {
            return;
        }
        let (Some(media_kind), Some(format)) = (self.media_kind, self.selected_format) else {
            return;
        };
        if self.selected_files.is_empty() {
            return;
        }
        self.active_drag = None;

        let items: Vec<_> = self
            .selected_files
            .iter()
            .cloned()
            .map(|input| ConversionItem {
                input,
                input_kind: media_kind,
            })
            .collect();
        let total = items.len();
        let current_input = items[0].input.clone();

        self.state = AppState::Running(RunningState {
            kind: JobKind::Convert,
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
            self.notifier.clone(),
        ));
        cx.notify();
    }

    pub(super) fn cancel_active_job(&mut self, cx: &mut Context<Self>) {
        if let AppState::Running(running) = &mut self.state
            && !running.cancelling
        {
            running.cancelling = true;
            if let Some(conversion) = &self.conversion {
                let _ = conversion.cancel();
            }
            cx.notify();
        }
    }

    pub(super) fn open_output_folder(&mut self, cx: &mut Context<Self>) {
        let AppState::Completed {
            kind,
            summary,
            action_error,
            ..
        } = &mut self.state
        else {
            return;
        };
        let target_dir = match kind {
            JobKind::Convert => self.options.output_dir.as_deref(),
            JobKind::VideoEdit => self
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
        cx.notify();
    }

    pub(super) fn reset_after_completed(&mut self, cx: &mut Context<Self>) {
        let kind = match &self.state {
            AppState::Completed { kind, .. } => *kind,
            _ => match self.active_tab {
                ActiveTab::Convert => JobKind::Convert,
                ActiveTab::VideoEdit => JobKind::VideoEdit,
            },
        };
        match kind {
            JobKind::Convert => self.clear_convert_selection_state(),
            JobKind::VideoEdit => self.clear_edit_video_state(),
        }
        self.state = AppState::Idle;
        cx.notify();
    }

    pub(super) fn dismiss_error(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Error(_)) {
            self.state = AppState::Idle;
            cx.notify();
        }
    }

    pub(super) fn hide_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Completed { .. }) {
            self.reset_after_completed(cx);
        }
        self.focused_time_field = None;
        self.active_drag = None;
        self.timeline_hover_ratio = None;
        self.window_visible = false;
        self.focused_since_show = false;
        self.focus_lost_at = None;
        self._focus_hide_task = None;
        let hidden = self
            .resolve_native_handle(window)
            .is_some_and(platform::hide_popup_window);
        if !hidden {
            window.minimize_window();
        }
        cx.notify();
    }

    pub(super) fn close_or_hide_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_hide_to_tray() {
            self.hide_window(window, cx);
        } else {
            self.request_quit(cx);
        }
    }

    fn start_titlebar_drag(&mut self, window: &mut Window) {
        #[cfg(target_os = "macos")]
        {
            if let Some(handle) = self.resolve_native_handle(window) {
                platform::start_window_drag(handle);
            }
        }
        #[cfg(target_os = "linux")]
        {
            window.start_window_move();
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = window;
        }
    }

    pub(super) fn pick_edit_video(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) || self.dialog_open {
            return;
        }
        self.begin_file_dialog();
        let filter_label = strings_for(self.language).video_files;

        self._dialog_task = Some(cx.spawn(async move |this, cx| {
            let selected = run_on_sta_thread(move || {
                rfd::FileDialog::new()
                    .add_filter(filter_label, VIDEO_EXTENSIONS)
                    .pick_file()
            })
            .recv()
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |this, cx| {
                this.finish_file_dialog();
                if let Some(path) = selected {
                    this.select_edit_video(vec![path], cx);
                } else {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn clear_edit_video(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.clear_edit_video_state();
        cx.notify();
    }

    pub(super) fn focus_time_field(
        &mut self,
        field: TimeField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, AppState::Running(_)) || self.edit_settings.is_none() {
            return;
        }
        if self.focused_time_field.is_some() && self.focused_time_field != Some(field) {
            self.commit_focused_time_field(cx);
        }
        self.focused_time_field = Some(field);
        window.focus(&self.focus_handle);
        cx.notify();
    }

    pub(super) fn commit_focused_time_field(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.focused_time_field.take() else {
            return;
        };
        let Some(duration) = self.edit_metadata.as_ref().map(|meta| meta.duration_secs) else {
            cx.notify();
            return;
        };
        let dispatch = {
            let Some(settings) = self.edit_settings.as_mut() else {
                cx.notify();
                return;
            };
            match field {
                TimeField::Start => {
                    let parsed = parse_timestamp(&self.edit_start_text);
                    if let Some(value) = parsed {
                        let max_start = (settings.end_secs - MIN_CLIP_DURATION_SECS).max(0.0);
                        let clamped = value.clamp(0.0, max_start);
                        let changed = (clamped - settings.start_secs).abs() > 1e-4;
                        settings.start_secs = clamped;
                        self.edit_start_text = format_timestamp(clamped);
                        changed.then_some((ThumbnailSlot::Start, clamped))
                    } else {
                        self.edit_start_text = format_timestamp(settings.start_secs);
                        None
                    }
                }
                TimeField::End => {
                    let parsed = parse_timestamp(&self.edit_end_text);
                    if let Some(value) = parsed {
                        let min_end = (settings.start_secs + MIN_CLIP_DURATION_SECS).min(duration);
                        let clamped = value.clamp(min_end, duration);
                        let changed = (clamped - settings.end_secs).abs() > 1e-4;
                        settings.end_secs = clamped;
                        self.edit_end_text = format_timestamp(clamped);
                        changed.then_some((ThumbnailSlot::End, clamped))
                    } else {
                        self.edit_end_text = format_timestamp(settings.end_secs);
                        None
                    }
                }
            }
        };
        if let Some((slot, timestamp_secs)) = dispatch {
            self.dispatch_thumbnail_extract(slot, timestamp_secs, duration);
        }
        cx.notify();
    }

    pub(super) fn begin_timeline_mouse_down(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.commit_focused_time_field(cx);
        let bounds = self.timeline_bounds.get();
        if bounds.size.width <= px(0.0) {
            return;
        }
        let Some(duration) = self.edit_metadata.as_ref().map(|meta| meta.duration_secs) else {
            return;
        };
        if duration <= 0.0 {
            return;
        }
        let Some((start_secs, end_secs)) = self
            .edit_settings
            .as_ref()
            .map(|settings| (settings.start_secs, settings.end_secs))
        else {
            return;
        };
        let start_ratio = (start_secs / duration).clamp(0.0, 1.0);
        let end_ratio = (end_secs / duration).clamp(0.0, 1.0);
        let ratio = timeline_ratio_for_x(bounds, position.x);

        let drag = match timeline_hit_zone(bounds, position.x, start_ratio, end_ratio) {
            TimelineHitZone::StartHandle => ActiveSliderDrag::TrimStart,
            TimelineHitZone::EndHandle => ActiveSliderDrag::TrimEnd,
            TimelineHitZone::InsideRange => ActiveSliderDrag::TrimRange {
                anchor_ratio: ratio,
                initial_start: start_secs,
                initial_end: end_secs,
            },
            TimelineHitZone::OutsideTrack => {
                let dist_start = (ratio - start_ratio).abs();
                let dist_end = (ratio - end_ratio).abs();
                if ratio < start_ratio || dist_start <= dist_end {
                    ActiveSliderDrag::TrimStart
                } else {
                    ActiveSliderDrag::TrimEnd
                }
            }
        };
        self.active_drag = Some(drag);
        self.apply_active_drag_move(drag, position, cx);
    }

    pub(super) fn begin_volume_mouse_down(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if !self
            .edit_metadata
            .as_ref()
            .is_some_and(|meta| meta.has_audio)
        {
            return;
        }
        self.commit_focused_time_field(cx);
        self.active_drag = Some(ActiveSliderDrag::Volume);
        self.apply_volume_from_x(position.x, cx);
    }

    pub(super) fn reset_trim(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        self.focused_time_field = None;
        let Some(duration) = self.edit_metadata.as_ref().map(|meta| meta.duration_secs) else {
            return;
        };
        let changed = if let Some(settings) = self.edit_settings.as_mut() {
            let changed = settings.has_trim(duration);
            settings.start_secs = 0.0;
            settings.end_secs = duration;
            self.edit_start_text = format_timestamp(0.0);
            self.edit_end_text = format_timestamp(duration);
            changed
        } else {
            false
        };
        if changed {
            self.dispatch_thumbnail_extract(ThumbnailSlot::Start, 0.0, duration);
            self.dispatch_thumbnail_extract(ThumbnailSlot::End, duration, duration);
        }
        cx.notify();
    }

    pub(super) fn toggle_edit_mute(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if !self
            .edit_metadata
            .as_ref()
            .is_some_and(|meta| meta.has_audio)
        {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.muted = !settings.muted;
            cx.notify();
        }
    }

    pub(super) fn set_edit_speed(&mut self, speed: SpeedPreset, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.speed = speed;
            cx.notify();
        }
    }

    pub(super) fn set_edit_rotation(&mut self, rotation: Rotation, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.rotation = rotation;
            cx.notify();
        }
    }

    pub(super) fn toggle_edit_flip_h(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.flip_horizontal = !settings.flip_horizontal;
            cx.notify();
        }
    }

    pub(super) fn toggle_edit_flip_v(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.flip_vertical = !settings.flip_vertical;
            cx.notify();
        }
    }

    pub(super) fn set_edit_crop(&mut self, crop: CropRatio, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.crop = crop;
            cx.notify();
        }
    }

    pub(super) fn set_edit_format(&mut self, format: OutputFormat, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.output_format = format;
            cx.notify();
        }
    }

    pub(super) fn set_edit_quality(&mut self, quality: QualityPreset, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.quality = quality;
            cx.notify();
        }
    }

    pub(super) fn toggle_edit_fast_lossless(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AppState::Running(_)) {
            return;
        }
        let can_copy = self
            .edit_metadata
            .as_ref()
            .zip(self.edit_settings.as_ref())
            .is_some_and(|(meta, settings)| settings.can_stream_copy(meta));
        if !can_copy {
            return;
        }
        if let Some(settings) = self.edit_settings.as_mut() {
            settings.fast_lossless_trim = !settings.fast_lossless_trim;
            cx.notify();
        }
    }

    pub(super) fn start_video_edit(&mut self, cx: &mut Context<Self>) {
        if self.conversion.is_some() || !matches!(self.state, AppState::Idle) || self.edit_probing {
            return;
        }
        self.commit_focused_time_field(cx);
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
            kind: JobKind::VideoEdit,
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
            self.notifier.clone(),
        ));
        cx.notify();
    }

    fn render_titlebar(
        &self,
        theme: &Theme,
        strings: i18n::Strings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_running = matches!(self.state, AppState::Running(_));
        let (theme_icon, theme_tooltip) = match self.theme_mode {
            ThemeMode::System => (IconKind::Monitor, strings.theme_system),
            ThemeMode::Dark => (IconKind::Moon, strings.theme_dark),
            ThemeMode::Light => (IconKind::Sun, strings.theme_light),
        };
        let (pin_icon, pin_tooltip) = if self.pinned {
            (IconKind::PinFilled, strings.unpin)
        } else {
            (IconKind::Pin, strings.pin)
        };
        let close_tooltip = strings.close;
        let tooltip_bg = theme.surface_elevated;
        let tooltip_border = theme.border_strong;
        let tooltip_fg = theme.text;

        let tab_item = |id: &'static str,
                        tab: ActiveTab,
                        icon_kind: IconKind,
                        label: &'static str,
                        cx: &mut Context<Self>| {
            let selected = self.active_tab == tab;
            let text_color = if selected {
                theme.text
            } else if is_running {
                theme.text_disabled
            } else {
                theme.text_muted
            };
            let icon_color = if selected {
                theme.accent
            } else if is_running {
                theme.text_disabled
            } else {
                theme.text_muted
            };

            let base = div()
                .id(id)
                .h(px(26.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_size(px(12.0))
                .text_color(text_color)
                .border_1()
                .border_color(if selected {
                    theme.border_strong
                } else {
                    gpui::transparent_black()
                })
                .when(selected, |this| this.bg(theme.surface_elevated))
                .when(!selected && !is_running, |this| {
                    this.cursor_pointer()
                        .hover(|style| style.bg(theme.surface_elevated).text_color(theme.text))
                })
                .when(!is_running, |this| {
                    this.on_click(cx.listener(move |this, _, _window, cx| {
                        this.switch_tab(tab, cx);
                    }))
                })
                .child(icon(icon_kind, 13.0, icon_color))
                .child(label);

            if selected {
                base.with_animation(
                    ("titlebar-active-tab", self.tab_switch_generation),
                    Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
                    |el, delta| el.opacity(0.65 + 0.35 * delta),
                )
                .into_any_element()
            } else {
                base.into_any_element()
            }
        };

        div()
            .h(px(44.0))
            .w_full()
            .px(px(12.0))
            .bg(theme.titlebar_bg)
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .pr(px(6.0))
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                            if this.focused_time_field.is_some() {
                                this.commit_focused_time_field(cx);
                            }
                            this.start_titlebar_drag(window);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        img(Arc::clone(&self.app_icon))
                            .size(px(20.0))
                            .rounded(px(5.0)),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child("Forma"),
                    )
                    .child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(theme.surface_subtle)
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(10.0))
                            .text_color(theme.text_muted)
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_subtle)
                    .border_1()
                    .border_color(theme.border)
                    .child(tab_item(
                        "tab-convert",
                        ActiveTab::Convert,
                        IconKind::Sliders,
                        strings.tab_convert,
                        cx,
                    ))
                    .child(tab_item(
                        "tab-video-edit",
                        ActiveTab::VideoEdit,
                        IconKind::Scissors,
                        strings.tab_video_edit,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                            if this.focused_time_field.is_some() {
                                this.commit_focused_time_field(cx);
                            }
                            this.start_titlebar_drag(window);
                            cx.stop_propagation();
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        icon_button("titlebar-pin", pin_icon, self.pinned, theme)
                            .tooltip(move |_window, cx| {
                                cx.new(move |_| TitlebarTooltip {
                                    text: pin_tooltip,
                                    bg: tooltip_bg,
                                    border: tooltip_border,
                                    fg: tooltip_fg,
                                })
                                .into()
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_pin(window, cx);
                            })),
                    )
                    .child(
                        icon_button(
                            "titlebar-theme",
                            theme_icon,
                            self.theme_mode != ThemeMode::System,
                            theme,
                        )
                        .tooltip(move |_window, cx| {
                            cx.new(move |_| TitlebarTooltip {
                                text: theme_tooltip,
                                bg: tooltip_bg,
                                border: tooltip_border,
                                fg: tooltip_fg,
                            })
                            .into()
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cycle_theme(window, cx);
                        })),
                    )
                    .child(
                        div()
                            .id("titlebar-language")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text_muted)
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.surface_elevated).text_color(theme.text))
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.toggle_language(cx);
                            }))
                            .child(strings.language_toggle),
                    )
                    .child(
                        icon_button("titlebar-close", IconKind::Close, false, theme)
                            .tooltip(move |_window, cx| {
                                cx.new(move |_| TitlebarTooltip {
                                    text: close_tooltip,
                                    bg: tooltip_bg,
                                    border: tooltip_border,
                                    fg: tooltip_fg,
                                })
                                .into()
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_or_hide_window(window, cx);
                            })),
                    ),
            )
    }
}

struct TitlebarTooltip {
    text: &'static str,
    bg: Hsla,
    border: Hsla,
    fg: Hsla,
}

impl Render for TitlebarTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(7.0))
            .py(px(3.0))
            .rounded(px(6.0))
            .bg(self.bg)
            .border_1()
            .border_color(self.border)
            .text_size(px(11.0))
            .text_color(self.fg)
            .font_family(UI_FONT_FAMILY)
            .shadow_sm()
            .child(self.text)
    }
}

impl Focusable for FormaApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FormaApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::resolve(self.theme_mode, window.appearance());
        let strings = strings_for(self.language);
        let show_drop_overlay = cx.has_active_drag() && !matches!(self.state, AppState::Running(_));

        let body = match &self.state {
            AppState::Idle => match self.active_tab {
                ActiveTab::Convert => {
                    convert_view::render_convert_tab(self, &theme, strings, window, cx)
                }
                ActiveTab::VideoEdit => {
                    edit_view::render_edit_tab(self, &theme, strings, window, cx)
                }
            },
            AppState::Running(_) => {
                convert_view::render_running_view(self, &theme, strings, window, cx)
            }
            AppState::Completed { .. } => {
                convert_view::render_completed_view(self, &theme, strings, window, cx)
            }
            AppState::Error(_) => {
                convert_view::render_error_view(self, &theme, strings, window, cx)
            }
        };

        div()
            .id("forma-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.window_bg)
            .text_color(theme.text)
            .font_family(UI_FONT_FAMILY)
            .rounded(px(8.0))
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key_down(event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, _window, cx| {
                    if this.focused_time_field.is_some() {
                        this.commit_focused_time_field(cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.handle_root_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.finish_active_drag(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.finish_active_drag(cx);
                }),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                this.handle_dropped_paths(paths.paths().to_vec(), cx);
            }))
            .child(self.render_titlebar(&theme, strings, cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .child(body),
            )
            .when(show_drop_overlay, |this| {
                this.child(dropzone_overlay(strings.drop_here, &theme))
            })
    }
}

/// Run a blocking native file dialog on a fresh OS thread with no prior COM apartment.
///
/// On Windows, GPUI's `background_executor` dispatches onto WinRT's `ThreadPool`, whose
/// workers are initialized as MTA (`COINIT_MULTITHREADED`). Calling `rfd::FileDialog` on
/// an MTA thread causes `CoInitializeEx(COINIT_APARTMENTTHREADED)` to fail with
/// `RPC_E_CHANGED_MODE`, returning `None` immediately without opening a dialog. Spawning
/// a fresh `std::thread` guarantees an uninitialized thread so STA initialization succeeds.
fn run_on_sta_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> async_channel::Receiver<T> {
    let (tx, rx) = async_channel::bounded(1);
    if let Err(error) = std::thread::Builder::new()
        .name("forma-file-dialog".to_owned())
        .spawn(move || {
            let _ = tx.send_blocking(work());
        })
    {
        eprintln!("failed to spawn file dialog thread: {error}");
    }
    rx
}

pub(super) fn validate_convert_paths(
    paths: Vec<PathBuf>,
) -> Result<(Vec<PathBuf>, MediaKind), SelectionError> {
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

pub(super) fn validate_edit_video_paths(paths: Vec<PathBuf>) -> Result<PathBuf, SelectionError> {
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

fn compute_size_totals(succeeded: &[(PathBuf, PathBuf)]) -> Option<(u64, u64)> {
    if succeeded.is_empty() {
        return None;
    }
    let mut total_before = 0_u64;
    let mut total_after = 0_u64;
    for (input, output) in succeeded {
        let before = std::fs::metadata(input).ok()?.len();
        let after = std::fs::metadata(output).ok()?.len();
        total_before = total_before.saturating_add(before);
        total_after = total_after.saturating_add(after);
    }
    (total_before > 0).then_some((total_before, total_after))
}

pub(super) fn resolve_completed_state(kind: JobKind, mut summary: BatchSummary) -> AppState {
    if !summary.cancelled && summary.succeeded.is_empty() && summary.failed.len() == 1 {
        let (_, failure) = summary.failed.remove(0);
        AppState::Error(AppError::Conversion(failure))
    } else {
        let size_totals = compute_size_totals(&summary.succeeded);
        AppState::Completed {
            kind,
            summary,
            size_totals,
            action_error: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    struct TempTestDir {
        root: PathBuf,
    }

    impl TempTestDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(1);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("forma-ui-test-{label}-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&root).expect("failed to create temp test directory");
            Self { root }
        }

        fn create_file(&self, name: &str) -> PathBuf {
            self.create_file_with_bytes(name, b"test")
        }

        fn create_file_with_bytes(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.root.join(name);
            std::fs::write(&path, bytes).expect("failed to create temp test file");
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
    fn validates_and_deduplicates_convert_paths_in_order() {
        let dir = TempTestDir::new("dedup");
        let a = dir.create_file("a.jpg");
        let b = dir.create_file("b.png");
        let c = dir.create_file("c.webp");
        assert_eq!(
            validate_convert_paths(vec![a.clone(), b.clone(), a.clone(), c.clone()]),
            Ok((vec![a, b, c], MediaKind::Image))
        );

        let t1 = dir.create_file("track1.mp3");
        let t2 = dir.create_file("track2.aac");
        let t3 = dir.create_file("track3.flac");
        assert_eq!(
            validate_convert_paths(vec![t1.clone(), t2.clone(), t1.clone(), t3.clone()]),
            Ok((vec![t1, t2, t3], MediaKind::Audio))
        );
    }

    #[test]
    fn rejects_mixed_media_types_non_files_and_unsupported_formats() {
        let dir = TempTestDir::new("invalid");
        let photo_png = dir.create_file("photo.png");
        let clip_mp4 = dir.create_file("clip.mp4");
        let song_mp3 = dir.create_file("song.mp3");
        let notes = dir.create_file("notes.txt");
        let subfolder = dir.create_dir("folder");

        assert_eq!(
            validate_convert_paths(vec![photo_png.clone(), clip_mp4.clone()]),
            Err(SelectionError::MixedMediaTypes)
        );
        assert_eq!(
            validate_convert_paths(vec![clip_mp4, song_mp3.clone()]),
            Err(SelectionError::MixedMediaTypes)
        );
        assert_eq!(
            validate_convert_paths(vec![photo_png, song_mp3]),
            Err(SelectionError::MixedMediaTypes)
        );
        assert_eq!(
            validate_convert_paths(Vec::new()),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_convert_paths(vec![subfolder]),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_convert_paths(vec![dir.root.join("missing.png")]),
            Err(SelectionError::NotAFile)
        );
        assert_eq!(
            validate_convert_paths(vec![notes]),
            Err(SelectionError::UnsupportedFormat)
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
            resolve_completed_state(JobKind::Convert, single_failure),
            AppState::Error(AppError::Conversion(ConversionFailure::Other(
                "boom".to_owned()
            )))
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
            resolve_completed_state(JobKind::Convert, partial),
            AppState::Completed {
                kind: JobKind::Convert,
                size_totals: None,
                action_error: None,
                ..
            }
        ));

        let cancelled = BatchSummary {
            total: 2,
            succeeded: Vec::new(),
            failed: Vec::new(),
            cancelled: true,
        };
        assert!(matches!(
            resolve_completed_state(JobKind::VideoEdit, cancelled),
            AppState::Completed {
                kind: JobKind::VideoEdit,
                size_totals: None,
                action_error: None,
                ..
            }
        ));
    }

    #[test]
    fn computes_size_totals_and_attaches_to_completed_state() {
        let dir = TempTestDir::new("size-totals");
        let input_a = dir.create_file_with_bytes("a.png", &[1_u8; 1_200]);
        let output_a = dir.create_file_with_bytes("a_converted.jpg", &[2_u8; 400]);
        let input_b = dir.create_file_with_bytes("b.png", &[3_u8; 800]);
        let output_b = dir.create_file_with_bytes("b_converted.jpg", &[4_u8; 350]);
        let empty_in = dir.create_file_with_bytes("empty.png", &[]);
        let empty_out = dir.create_file_with_bytes("empty_converted.jpg", &[]);
        let missing = dir.root.join("missing.jpg");

        assert_eq!(compute_size_totals(&[]), None);
        assert_eq!(
            compute_size_totals(&[(input_a.clone(), output_a.clone())]),
            Some((1_200, 400))
        );
        assert_eq!(
            compute_size_totals(&[
                (input_a.clone(), output_a.clone()),
                (input_b.clone(), output_b.clone()),
            ]),
            Some((2_000, 750))
        );
        assert_eq!(
            compute_size_totals(&[(input_a.clone(), missing.clone())]),
            None
        );
        assert_eq!(compute_size_totals(&[(missing, output_a.clone())]), None);
        assert_eq!(compute_size_totals(&[(empty_in, output_a.clone())]), None);
        assert_eq!(
            compute_size_totals(&[(input_a.clone(), empty_out)]),
            Some((1_200, 0))
        );

        let batch = BatchSummary {
            total: 2,
            succeeded: vec![(input_a.clone(), output_a.clone()), (input_b, output_b)],
            failed: Vec::new(),
            cancelled: false,
        };
        assert!(matches!(
            resolve_completed_state(JobKind::Convert, batch),
            AppState::Completed {
                kind: JobKind::Convert,
                size_totals: Some((2_000, 750)),
                action_error: None,
                ..
            }
        ));

        let edited = BatchSummary {
            total: 1,
            succeeded: vec![(input_a, output_a)],
            failed: Vec::new(),
            cancelled: false,
        };
        assert!(matches!(
            resolve_completed_state(JobKind::VideoEdit, edited),
            AppState::Completed {
                kind: JobKind::VideoEdit,
                size_totals: Some((1_200, 400)),
                action_error: None,
                ..
            }
        ));
    }

    #[test]
    fn run_on_sta_thread_executes_on_fresh_named_thread() {
        let caller_id = std::thread::current().id();
        let (worker_id, worker_name, value) = run_on_sta_thread(|| {
            let current = std::thread::current();
            (
                current.id(),
                current.name().map(str::to_owned),
                Some(PathBuf::from("clip.mp4")),
            )
        })
        .recv_blocking()
        .expect("STA helper channel should deliver worker result");

        assert_ne!(worker_id, caller_id);
        assert_eq!(worker_name.as_deref(), Some("forma-file-dialog"));
        assert_eq!(value, Some(PathBuf::from("clip.mp4")));

        let cancelled: Option<PathBuf> = run_on_sta_thread(|| None).recv_blocking().ok().flatten();
        assert_eq!(cancelled, None);
    }

    #[cfg(windows)]
    #[test]
    fn run_on_sta_thread_allows_com_sta_init_from_mta_caller() {
        const S_OK: i32 = 0;
        const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;
        const COINIT_MULTITHREADED: u32 = 0x0;
        const COINIT_APARTMENTTHREADED: u32 = 0x2;
        const COINIT_DISABLE_OLE1DDE: u32 = 0x4;

        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoInitializeEx(reserved: *mut core::ffi::c_void, coinit: u32) -> i32;
            fn CoUninitialize();
        }

        // Reproduce GPUI's WinRT ThreadPool MTA environment on an isolated thread so we do
        // not alter the cargo test runner thread's COM apartment.
        let (mta_sta_hr, sta_worker_hr, mta_id, sta_id) = std::thread::spawn(|| {
            let mta_id = std::thread::current().id();
            let init_mta_hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED) };
            assert!(
                init_mta_hr >= 0,
                "expected MTA CoInitializeEx to succeed, got 0x{:08X}",
                init_mta_hr as u32
            );

            let mta_sta_hr = unsafe {
                CoInitializeEx(
                    std::ptr::null_mut(),
                    COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
                )
            };

            let (sta_id, sta_worker_hr) = run_on_sta_thread(|| {
                let sta_id = std::thread::current().id();
                let hr = unsafe {
                    CoInitializeEx(
                        std::ptr::null_mut(),
                        COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
                    )
                };
                if hr >= 0 {
                    unsafe { CoUninitialize() };
                }
                (sta_id, hr)
            })
            .recv_blocking()
            .expect("STA worker should deliver COM initialization result");

            unsafe { CoUninitialize() };
            (mta_sta_hr, sta_worker_hr, mta_id, sta_id)
        })
        .join()
        .expect("MTA reproduction thread panicked");

        assert_eq!(mta_sta_hr, RPC_E_CHANGED_MODE);
        assert_ne!(sta_id, mta_id);
        assert_eq!(sta_worker_hr, S_OK);
    }

    #[test]
    fn ui_and_monospace_font_constants_match_platform() {
        assert_eq!(UI_FONT_FAMILY, ".SystemUIFont");
        #[cfg(windows)]
        assert_eq!(MONOSPACE_FONT_FAMILY, "Consolas");
        #[cfg(target_os = "macos")]
        assert_eq!(MONOSPACE_FONT_FAMILY, "Menlo");
        #[cfg(not(any(windows, target_os = "macos")))]
        assert_eq!(MONOSPACE_FONT_FAMILY, "monospace");
    }
}
