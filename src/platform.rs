use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
#[cfg(windows)]
use gpui::TitlebarOptions;
#[cfg(target_os = "linux")]
use gpui::WindowDecorations;
#[cfg(any(windows, target_os = "macos"))]
use gpui::point;
use gpui::{
    App, Bounds, RenderImage, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    px, size,
};
use image::{Frame, RgbaImage};
#[cfg(any(windows, target_os = "macos"))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use smallvec::SmallVec;

pub const FOCUS_LOSS_GRACE: Duration = Duration::from_secs(2);
#[allow(dead_code)]
pub const POPUP_EDGE_GAP: i32 = 8;

/// Screen coordinates in pixels (physical on Windows, logical points on macOS).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelPoint {
    pub x: i32,
    pub y: i32,
}

#[allow(dead_code)]
impl PixelPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Dimensions in pixels (physical on Windows, logical points on macOS).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

#[allow(dead_code)]
impl PixelSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

/// Monitor bounding box in virtual desktop coordinates.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorBounds {
    pub position: PixelPoint,
    pub size: PixelSize,
}

/// Platform-agnostic bounding rectangle for a system tray icon.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrayRect {
    pub x: f64,
    pub y: f64,
    pub width: u32,
    pub height: u32,
}

impl TrayRect {
    #[allow(dead_code)]
    pub const fn new(x: f64, y: f64, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl From<tray_icon::Rect> for TrayRect {
    fn from(rect: tray_icon::Rect) -> Self {
        Self {
            x: rect.position.x,
            y: rect.position.y,
            width: rect.size.width,
            height: rect.size.height,
        }
    }
}

/// Native window chrome appearance synchronized with Forma's theme mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeAppearance {
    /// Follow the operating system appearance (`resolved_is_dark` is used by Windows DWM).
    System {
        resolved_is_dark: bool,
    },
    Light,
    Dark,
}

/// Opaque native window handle extracted from a GPUI `Window`.
///
/// - Windows: Win32 `HWND`
/// - macOS: AppKit `NSView *`
/// - Linux (X11): X11 `Window` ID (`None` on Wayland)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeWindowHandle(pub isize);

/// Configure application-level tray behavior after GPUI initializes the native runtime.
///
/// On macOS, GPUI sets `NSApplicationActivationPolicyRegular` in `did_finish_launching`.
/// Switching back to `Accessory` keeps Forma as a menu-bar utility without a Dock icon.
pub fn configure_app_for_tray() {
    imp::configure_app_for_tray();
}

/// Whether Forma's studio window should appear immediately on launch.
///
/// Windows and macOS launch hidden in the system tray / menu bar; Linux launches visible
/// so users on desktops without a StatusNotifier tray host are never stranded.
pub const fn starts_visible() -> bool {
    cfg!(target_os = "linux")
}

/// Whether losing focus should automatically hide the popup window when unpinned.
pub const fn auto_hides_on_focus_loss() -> bool {
    !cfg!(target_os = "linux")
}

/// Build platform-appropriate `WindowOptions` for Forma's frameless studio window.
///
/// - **Windows**: `WindowKind::PopUp` with `appears_transparent: false` paired with
///   [`configure_popup_window`] (`WS_POPUP`, `WS_EX_TOOLWINDOW`, `HWND_TOPMOST`,
///   Win11 `DWMWCP_ROUND`), avoiding GPUI's `WM_NCCALCSIZE` non-client inset while keeping
///   `WindowControlArea::Drag` (`HTCAPTION`) intact.
/// - **macOS**: `WindowKind::PopUp` with `titlebar: None` (no duplicate native titlebar),
///   initially hidden until the menu-bar icon is clicked.
/// - **Linux**: Centered `WindowKind::Normal` with client-side decorations (`titlebar: None`),
///   `app_id: "forma"`, initially visible.
pub fn popup_window_options(
    logical_width: f32,
    logical_height: f32,
    window_background: WindowBackgroundAppearance,
    _cx: &App,
) -> WindowOptions {
    #[cfg(windows)]
    {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.0), px(0.0)),
                size: size(px(logical_width), px(logical_height)),
            })),
            titlebar: Some(TitlebarOptions {
                title: Some("Forma".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: true,
            is_resizable: false,
            is_minimizable: false,
            window_background,
            ..Default::default()
        }
    }

    #[cfg(target_os = "macos")]
    {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.0), px(0.0)),
                size: size(px(logical_width), px(logical_height)),
            })),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: true,
            is_resizable: false,
            is_minimizable: false,
            window_background,
            ..Default::default()
        }
    }

    #[cfg(target_os = "linux")]
    {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(logical_width), px(logical_height)),
                _cx,
            ))),
            titlebar: None,
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_movable: true,
            is_resizable: false,
            is_minimizable: true,
            window_background,
            app_id: Some("forma".to_owned()),
            window_decorations: Some(WindowDecorations::Client),
            ..Default::default()
        }
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(logical_width), px(logical_height)),
                _cx,
            ))),
            titlebar: None,
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_movable: true,
            is_resizable: false,
            is_minimizable: true,
            window_background,
            ..Default::default()
        }
    }
}

/// Extract the native window handle from a GPUI `Window`.
///
/// Note: GPUI 0.2.2's X11 backend leaves `HasWindowHandle::window_handle` unimplemented
/// (panics), so Linux resolves the X11 window ID safely via `_NET_WM_PID` instead.
pub fn extract_window_handle(window: &gpui::Window) -> Option<NativeWindowHandle> {
    #[cfg(windows)]
    {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(NativeWindowHandle(win32.hwnd.get())),
            _ => None,
        }
    }

    #[cfg(target_os = "macos")]
    {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::AppKit(appkit) => {
                Some(NativeWindowHandle(appkit.ns_view.as_ptr() as isize))
            }
            _ => None,
        }
    }

    #[cfg(target_os = "linux")]
    {
        let _ = window;
        imp::find_x11_window()
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = window;
        None
    }
}

/// Decode a PNG image (such as `assets/forma.png`) into raw RGBA8 bytes plus `(width, height)`.
pub fn decode_png_rgba(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("failed to decode PNG bytes")?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Ok((image.into_raw(), width, height))
}

/// Convert raw RGBA8 pixels into a GPUI `RenderImage`.
///
/// GPUI `RenderImage` stores pixels in **BGRA** order inside `image::Frame` (`RgbaImage`).
/// This helper swaps the R and B channels in-place so colors render accurately without red/blue inversion.
pub fn rgba_to_render_image(
    width: u32,
    height: u32,
    mut rgba: Vec<u8>,
) -> Option<Arc<RenderImage>> {
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buffer = RgbaImage::from_raw(width, height, rgba)?;
    let frames = SmallVec::from_elem(Frame::new(buffer), 1);
    Some(Arc::new(RenderImage::new(frames)))
}

/// Decode PNG bytes directly into a BGRA `Arc<RenderImage>` ready for `gpui::img(...)`.
pub fn decode_png_render_image(bytes: &[u8]) -> Result<Arc<RenderImage>> {
    let (rgba, width, height) = decode_png_rgba(bytes)?;
    rgba_to_render_image(width, height, rgba)
        .context("decoded PNG buffer dimensions did not match raw RGBA byte length")
}

/// Compute the screen position for the tray popup window near `tray`,
/// keeping the entire popup clamped inside the monitor that owns the tray icon.
#[allow(dead_code)]
pub fn popup_position(
    tray: TrayRect,
    monitors: &[MonitorBounds],
    window_size: PixelSize,
    gap: i32,
) -> Option<PixelPoint> {
    let tray_left = tray.x.round() as i64;
    let tray_top = tray.y.round() as i64;
    let tray_right = tray_left + i64::from(tray.width);
    let tray_bottom = tray_top + i64::from(tray.height);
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

    Some(PixelPoint::new(
        x.clamp(monitor_left, max_x) as i32,
        y.clamp(monitor_top, max_y) as i32,
    ))
}

/// Whether hiding the tray popup on focus loss should be deferred (e.g. during
/// an external file drag-and-drop or while the left mouse button is still held).
pub fn should_defer_focus_hide(
    has_external_files: bool,
    primary_button_down: bool,
    focus_loss_elapsed: Duration,
) -> bool {
    has_external_files || primary_button_down || focus_loss_elapsed < FOCUS_LOSS_GRACE
}

#[cfg(windows)]
mod imp {
    use std::mem::{size_of, zeroed};

    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, POINT, RECT, TRUE},
            Graphics::{
                Dwm::{
                    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
                    DwmSetWindowAttribute,
                },
                Gdi::{
                    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
                    MONITORINFO, MonitorFromPoint,
                },
            },
            UI::{
                HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
                Input::KeyboardAndMouse::{GetAsyncKeyState, SetFocus, VK_LBUTTON},
                WindowsAndMessaging::{
                    BringWindowToTop, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetForegroundWindow,
                    GetWindowLongPtrW, GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST,
                    MONITORINFOF_PRIMARY, SW_HIDE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE,
                    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowLongPtrW,
                    SetWindowPos, ShowWindow, USER_DEFAULT_SCREEN_DPI, WS_BORDER, WS_CAPTION,
                    WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_POPUP, WS_THICKFRAME,
                },
            },
        },
        core::BOOL,
    };

    use super::{
        MonitorBounds, NativeAppearance, NativeWindowHandle, POPUP_EDGE_GAP, PixelPoint, PixelSize,
        TrayRect, popup_position,
    };

    #[inline]
    fn as_hwnd(handle: NativeWindowHandle) -> HWND {
        handle.0 as HWND
    }

    pub fn configure_app_for_tray() {}

    pub fn configure_popup_window(handle: NativeWindowHandle) {
        let hwnd = as_hwnd(handle);
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let next_style = (style
                & !((WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME) as isize))
                | (WS_POPUP as i32 as isize);
            if next_style != style {
                SetWindowLongPtrW(hwnd, GWL_STYLE, next_style);
            }
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next_ex_style =
                (ex_style | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize);
            if next_ex_style != ex_style {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex_style);
            }
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let preference = DWMWCP_ROUND as u32;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const preference).cast(),
                size_of::<u32>() as u32,
            );
        }
    }

    fn window_scale_factor(handle: NativeWindowHandle) -> f32 {
        let dpi = unsafe { GetDpiForWindow(as_hwnd(handle)) };
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / USER_DEFAULT_SCREEN_DPI as f32
        }
    }

    fn scale_factor_for_point(point: PixelPoint) -> Option<f32> {
        let pt = POINT {
            x: point.x,
            y: point.y,
        };
        let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        if monitor.is_null() {
            return None;
        }
        let mut dpi_x: u32 = 0;
        let mut dpi_y: u32 = 0;
        let hr = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
        if hr == 0 && dpi_x > 0 {
            Some(dpi_x as f32 / USER_DEFAULT_SCREEN_DPI as f32)
        } else {
            None
        }
    }

    fn window_border_offset(handle: NativeWindowHandle) -> (i32, i32) {
        let hwnd = as_hwnd(handle);
        unsafe {
            let mut window_rect: RECT = zeroed();
            let mut client_rect: RECT = zeroed();
            if GetWindowRect(hwnd, &mut window_rect) == 0
                || GetClientRect(hwnd, &mut client_rect) == 0
            {
                return (0, 0);
            }
            let outer_w = window_rect.right - window_rect.left;
            let outer_h = window_rect.bottom - window_rect.top;
            let client_w = client_rect.right - client_rect.left;
            let client_h = client_rect.bottom - client_rect.top;
            ((outer_w - client_w).max(0), (outer_h - client_h).max(0))
        }
    }

    pub fn show_popup_window(
        handle: NativeWindowHandle,
        position: Option<PixelPoint>,
        physical_outer_size: Option<PixelSize>,
    ) -> bool {
        let hwnd = as_hwnd(handle);
        let mut flags = SWP_SHOWWINDOW;
        let (x, y) = match position {
            Some(pos) => (pos.x, pos.y),
            None => {
                flags |= SWP_NOMOVE;
                (0, 0)
            }
        };
        let (cx, cy) = match physical_outer_size {
            Some(size) => (size.width as i32, size.height as i32),
            None => {
                flags |= SWP_NOSIZE;
                (0, 0)
            }
        };
        unsafe {
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, cx, cy, flags);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
        true
    }

    pub fn show_popup_near_tray(
        handle: NativeWindowHandle,
        tray: TrayRect,
        logical_width: f32,
        logical_height: f32,
    ) -> bool {
        let tray_center = PixelPoint::new(
            tray.x.round() as i32 + (tray.width / 2) as i32,
            tray.y.round() as i32 + (tray.height / 2) as i32,
        );
        let scale =
            scale_factor_for_point(tray_center).unwrap_or_else(|| window_scale_factor(handle));
        let (border_w, border_h) = window_border_offset(handle);
        let outer_size = PixelSize::new(
            ((logical_width * scale).round().max(1.0) as i32 + border_w).max(1) as u32,
            ((logical_height * scale).round().max(1.0) as i32 + border_h).max(1) as u32,
        );

        let monitors = enumerate_monitors();
        let position = popup_position(tray, &monitors, outer_size, POPUP_EDGE_GAP).or_else(|| {
            primary_monitor()
                .and_then(|monitor| popup_position(tray, &[monitor], outer_size, POPUP_EDGE_GAP))
        });
        show_popup_window(handle, position, Some(outer_size))
    }

    pub fn hide_popup_window(handle: NativeWindowHandle) -> bool {
        unsafe {
            ShowWindow(as_hwnd(handle), SW_HIDE);
        }
        true
    }

    pub fn set_window_topmost(handle: NativeWindowHandle, topmost: bool) {
        let hwnd = as_hwnd(handle);
        let insert_after = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn set_window_appearance(handle: NativeWindowHandle, appearance: NativeAppearance) {
        let is_dark = match appearance {
            NativeAppearance::System { resolved_is_dark } => resolved_is_dark,
            NativeAppearance::Light => false,
            NativeAppearance::Dark => true,
        };
        let hwnd = as_hwnd(handle);
        let dark_value: BOOL = if is_dark { TRUE } else { 0 };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const dark_value).cast(),
                size_of::<BOOL>() as u32,
            );
        }
    }

    pub fn focus_window(handle: NativeWindowHandle) {
        let hwnd = as_hwnd(handle);
        unsafe {
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
    }

    pub fn is_window_foreground(handle: NativeWindowHandle) -> bool {
        unsafe { GetForegroundWindow() == as_hwnd(handle) }
    }

    fn enumerate_monitors() -> Vec<MonitorBounds> {
        let mut monitors = Vec::new();
        let data = (&raw mut monitors) as LPARAM;
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(collect_monitor),
                data,
            );
        }
        monitors
    }

    fn primary_monitor() -> Option<MonitorBounds> {
        let mut primary: Option<MonitorBounds> = None;
        let data = (&raw mut primary) as LPARAM;
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(collect_primary_monitor),
                data,
            );
        }
        primary
    }

    unsafe extern "system" fn collect_monitor(
        monitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let monitors = unsafe { &mut *(data as *mut Vec<MonitorBounds>) };
        if let Some((bounds, _)) = query_monitor_info(monitor) {
            monitors.push(bounds);
        }
        TRUE
    }

    unsafe extern "system" fn collect_primary_monitor(
        monitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let primary = unsafe { &mut *(data as *mut Option<MonitorBounds>) };
        if let Some((bounds, is_primary)) = query_monitor_info(monitor)
            && is_primary
        {
            *primary = Some(bounds);
            return 0;
        }
        TRUE
    }

    fn query_monitor_info(monitor: HMONITOR) -> Option<(MonitorBounds, bool)> {
        let mut info: MONITORINFO = unsafe { zeroed() };
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return None;
        }
        let width = (info.rcMonitor.right - info.rcMonitor.left).max(0) as u32;
        let height = (info.rcMonitor.bottom - info.rcMonitor.top).max(0) as u32;
        let bounds = MonitorBounds {
            position: PixelPoint::new(info.rcMonitor.left, info.rcMonitor.top),
            size: PixelSize::new(width, height),
        };
        let is_primary = (info.dwFlags & MONITORINFOF_PRIMARY) != 0;
        Some((bounds, is_primary))
    }

    pub fn primary_mouse_button_down() -> bool {
        (unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) }) < 0
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameAqua,
        NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy, NSEvent,
        NSFloatingWindowLevel, NSNormalWindowLevel, NSScreen, NSView, NSWindow, NSWindowButton,
        NSWindowCollectionBehavior,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    use super::{
        MonitorBounds, NativeAppearance, NativeWindowHandle, POPUP_EDGE_GAP, PixelPoint, PixelSize,
        TrayRect, popup_position,
    };

    fn ns_window_from_handle(handle: NativeWindowHandle) -> Option<Retained<NSWindow>> {
        let _mtm = MainThreadMarker::new()?;
        let ptr = handle.0 as *const NSView;
        if ptr.is_null() {
            return None;
        }
        // SAFETY: `handle` comes from GPUI's `AppKitWindowHandle::ns_view` on the main thread
        // and stays valid for the lifetime of the GPUI window.
        let view = unsafe { &*ptr };
        view.window()
    }

    fn point_in_rect(point: NSPoint, rect: NSRect) -> bool {
        point.x >= rect.origin.x
            && point.x < rect.origin.x + rect.size.width
            && point.y >= rect.origin.y
            && point.y < rect.origin.y + rect.size.height
    }

    pub fn configure_app_for_tray() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }

    pub fn configure_popup_window(handle: NativeWindowHandle) {
        let Some(window) = ns_window_from_handle(handle) else {
            return;
        };
        // GPUI creates `WindowKind::PopUp` as an `NSPanel`, which hides on deactivation by
        // default. Disable that so pinning and native file dialogs behave reliably.
        window.setHidesOnDeactivate(false);
        window.setHasShadow(true);
        window.setMovableByWindowBackground(false);
        window.setLevel(NSFloatingWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        for button_kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = window.standardWindowButton(button_kind) {
                button.setHidden(true);
            }
        }
    }

    pub fn show_popup_window(
        handle: NativeWindowHandle,
        position: Option<PixelPoint>,
        logical_size: Option<PixelSize>,
    ) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(window) = ns_window_from_handle(handle) else {
            return false;
        };
        if let Some(pos) = position {
            let screens = NSScreen::screens(mtm).to_vec();
            if let Some(primary) = screens.first() {
                let primary_height = primary.frame().size.height;
                let current_size = window.frame().size;
                let width = logical_size
                    .map(|size| f64::from(size.width))
                    .unwrap_or(current_size.width);
                let height = logical_size
                    .map(|size| f64::from(size.height))
                    .unwrap_or(current_size.height);
                let ns_y = primary_height - (f64::from(pos.y) + height);
                let frame = NSRect::new(
                    NSPoint::new(f64::from(pos.x), ns_y),
                    NSSize::new(width, height),
                );
                window.setFrame_display(frame, true);
            }
        }
        window.setLevel(NSFloatingWindowLevel);
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
        true
    }

    pub fn show_popup_near_tray(
        handle: NativeWindowHandle,
        tray: TrayRect,
        logical_width: f32,
        logical_height: f32,
    ) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let screens = NSScreen::screens(mtm).to_vec();
        let Some(primary) = screens.first() else {
            return show_popup_window(handle, None, None);
        };
        let primary_height = primary.frame().size.height;

        // `tray-icon` multiplies the status-item window's logical top-left rect by that
        // screen's `backingScaleFactor()`. Recover the AppKit logical rect using the screen
        // currently under the cursor (where the menu-bar icon was clicked).
        let mouse = NSEvent::mouseLocation();
        let active_screen = screens
            .iter()
            .find(|screen| point_in_rect(mouse, screen.frame()))
            .or_else(|| {
                ns_window_from_handle(handle)
                    .map(|window| window.backingScaleFactor())
                    .and_then(|window_scale| {
                        screens.iter().find(|screen| {
                            (screen.backingScaleFactor() - window_scale).abs() < 0.01
                        })
                    })
            })
            .unwrap_or(primary);
        let scale = active_screen.backingScaleFactor().max(1.0);

        let logical_tray = TrayRect::new(
            tray.x / scale,
            tray.y / scale,
            (f64::from(tray.width) / scale).round().max(1.0) as u32,
            (f64::from(tray.height) / scale).round().max(1.0) as u32,
        );

        let monitors: Vec<MonitorBounds> = screens
            .iter()
            .map(|screen| {
                let frame = screen.frame();
                let top_left_y = primary_height - (frame.origin.y + frame.size.height);
                MonitorBounds {
                    position: PixelPoint::new(
                        frame.origin.x.round() as i32,
                        top_left_y.round() as i32,
                    ),
                    size: PixelSize::new(
                        frame.size.width.round().max(1.0) as u32,
                        frame.size.height.round().max(1.0) as u32,
                    ),
                }
            })
            .collect();

        let window_size = PixelSize::new(
            logical_width.round().max(1.0) as u32,
            logical_height.round().max(1.0) as u32,
        );
        let position = popup_position(logical_tray, &monitors, window_size, POPUP_EDGE_GAP)
            .or_else(|| {
                monitors.first().and_then(|monitor| {
                    popup_position(logical_tray, &[*monitor], window_size, POPUP_EDGE_GAP)
                })
            });

        show_popup_window(handle, position, Some(window_size))
    }

    pub fn hide_popup_window(handle: NativeWindowHandle) -> bool {
        let Some(window) = ns_window_from_handle(handle) else {
            return false;
        };
        window.orderOut(None);
        true
    }

    pub fn set_window_topmost(handle: NativeWindowHandle, topmost: bool) {
        let Some(window) = ns_window_from_handle(handle) else {
            return;
        };
        window.setLevel(if topmost {
            NSFloatingWindowLevel
        } else {
            NSNormalWindowLevel
        });
    }

    pub fn set_window_appearance(handle: NativeWindowHandle, appearance: NativeAppearance) {
        let Some(window) = ns_window_from_handle(handle) else {
            return;
        };
        let target = match appearance {
            NativeAppearance::System { .. } => None,
            NativeAppearance::Light => {
                // SAFETY: AppKit static string constant.
                NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua })
            }
            NativeAppearance::Dark => {
                // SAFETY: AppKit static string constant.
                NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua })
            }
        };
        window.setAppearance(target.as_deref());
    }

    pub fn focus_window(handle: NativeWindowHandle) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(window) = ns_window_from_handle(handle) else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
    }

    pub fn is_window_foreground(handle: NativeWindowHandle) -> bool {
        ns_window_from_handle(handle).is_some_and(|window| window.isKeyWindow())
    }

    pub fn start_window_drag(handle: NativeWindowHandle) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(window) = ns_window_from_handle(handle) else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        if let Some(event) = app.currentEvent() {
            window.performWindowDragWithEvent(&event);
        }
    }

    pub fn primary_mouse_button_down() -> bool {
        (NSEvent::pressedMouseButtons() & 1) != 0
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{
            Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, Window as XWindow,
        },
        rust_connection::RustConnection,
    };

    use super::{NativeAppearance, NativeWindowHandle, PixelPoint, PixelSize, TrayRect};

    fn is_x11_session() -> bool {
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let has_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        !has_wayland && has_display
    }

    fn connect_x11() -> Option<(RustConnection, XWindow)> {
        if !is_x11_session() {
            return None;
        }
        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen_num)?.root;
        Some((conn, root))
    }

    fn intern_atom(conn: &RustConnection, name: &[u8]) -> Option<Atom> {
        conn.intern_atom(false, name)
            .ok()?
            .reply()
            .ok()
            .map(|r| r.atom)
    }

    fn window_matches_pid(conn: &RustConnection, win: XWindow, pid_atom: Atom, pid: u32) -> bool {
        let Ok(cookie) = conn.get_property(false, win, pid_atom, AtomEnum::CARDINAL, 0, 1) else {
            return false;
        };
        let Ok(reply) = cookie.reply() else {
            return false;
        };
        reply.value32().and_then(|mut iter| iter.next()) == Some(pid)
    }

    fn window_has_forma_class(conn: &RustConnection, win: XWindow) -> bool {
        let Ok(cookie) = conn.get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)
        else {
            return false;
        };
        let Ok(reply) = cookie.reply() else {
            return false;
        };
        let bytes: Vec<u8> = reply.value8().map(Iterator::collect).unwrap_or_default();
        let lower = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
        lower.contains("forma")
    }

    pub fn find_x11_window() -> Option<NativeWindowHandle> {
        let (conn, root) = connect_x11()?;
        let pid_atom = intern_atom(&conn, b"_NET_WM_PID")?;
        let pid = std::process::id();

        let mut candidates = Vec::new();
        if let Some(client_list_atom) = intern_atom(&conn, b"_NET_CLIENT_LIST")
            && let Ok(cookie) =
                conn.get_property(false, root, client_list_atom, AtomEnum::WINDOW, 0, 1024)
            && let Ok(reply) = cookie.reply()
            && let Some(iter) = reply.value32()
        {
            candidates.extend(iter);
        }
        if let Ok(cookie) = conn.query_tree(root)
            && let Ok(reply) = cookie.reply()
        {
            candidates.extend(reply.children);
        }

        let mut first_pid_match = None;
        for win in candidates {
            if window_matches_pid(&conn, win, pid_atom, pid) {
                if window_has_forma_class(&conn, win) {
                    return Some(NativeWindowHandle(win as isize));
                }
                first_pid_match.get_or_insert(win);
            }
        }
        first_pid_match.map(|win| NativeWindowHandle(win as isize))
    }

    fn send_net_active_window(conn: &RustConnection, root: XWindow, xwin: XWindow) -> bool {
        let Some(active_atom) = intern_atom(conn, b"_NET_ACTIVE_WINDOW") else {
            return false;
        };
        let event = ClientMessageEvent::new(32, xwin, active_atom, [1, 0, 0, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, mask, event).is_ok()
    }

    pub fn configure_app_for_tray() {}

    pub fn configure_popup_window(_handle: NativeWindowHandle) {}

    pub fn show_popup_window(
        handle: NativeWindowHandle,
        _position: Option<PixelPoint>,
        _physical_outer_size: Option<PixelSize>,
    ) -> bool {
        let Some((conn, root)) = connect_x11() else {
            return false;
        };
        let xwin = handle.0 as XWindow;
        if conn.map_window(xwin).is_err() {
            return false;
        }
        let _ = send_net_active_window(&conn, root, xwin);
        let _ = conn.flush();
        true
    }

    pub fn show_popup_near_tray(
        handle: NativeWindowHandle,
        _tray: TrayRect,
        _logical_width: f32,
        _logical_height: f32,
    ) -> bool {
        show_popup_window(handle, None, None)
    }

    pub fn hide_popup_window(handle: NativeWindowHandle) -> bool {
        let Some((conn, _root)) = connect_x11() else {
            return false;
        };
        let xwin = handle.0 as XWindow;
        if conn.unmap_window(xwin).is_err() {
            return false;
        }
        let _ = conn.flush();
        true
    }

    pub fn set_window_topmost(handle: NativeWindowHandle, topmost: bool) {
        let Some((conn, root)) = connect_x11() else {
            return;
        };
        let Some(state_atom) = intern_atom(&conn, b"_NET_WM_STATE") else {
            return;
        };
        let Some(above_atom) = intern_atom(&conn, b"_NET_WM_STATE_ABOVE") else {
            return;
        };
        let xwin = handle.0 as XWindow;
        let action = if topmost { 1_u32 } else { 0_u32 };
        let event = ClientMessageEvent::new(32, xwin, state_atom, [action, above_atom, 0, 1, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        let _ = conn.send_event(false, root, mask, event);
        let _ = conn.flush();
    }

    pub fn set_window_appearance(_handle: NativeWindowHandle, _appearance: NativeAppearance) {}

    pub fn focus_window(handle: NativeWindowHandle) {
        let Some((conn, root)) = connect_x11() else {
            return;
        };
        let xwin = handle.0 as XWindow;
        let _ = send_net_active_window(&conn, root, xwin);
        let _ = conn.flush();
    }

    pub fn is_window_foreground(handle: NativeWindowHandle) -> bool {
        let Some((conn, root)) = connect_x11() else {
            return false;
        };
        let Some(active_atom) = intern_atom(&conn, b"_NET_ACTIVE_WINDOW") else {
            return false;
        };
        let Ok(cookie) = conn.get_property(false, root, active_atom, AtomEnum::WINDOW, 0, 1) else {
            return false;
        };
        let Ok(reply) = cookie.reply() else {
            return false;
        };
        reply.value32().and_then(|mut iter| iter.next()) == Some(handle.0 as XWindow)
    }

    pub fn primary_mouse_button_down() -> bool {
        false
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod imp {
    use super::{NativeAppearance, NativeWindowHandle, PixelPoint, PixelSize, TrayRect};

    pub fn configure_app_for_tray() {}

    pub fn configure_popup_window(_handle: NativeWindowHandle) {}

    pub fn show_popup_window(
        _handle: NativeWindowHandle,
        _position: Option<PixelPoint>,
        _physical_outer_size: Option<PixelSize>,
    ) -> bool {
        false
    }

    pub fn show_popup_near_tray(
        _handle: NativeWindowHandle,
        _tray: TrayRect,
        _logical_width: f32,
        _logical_height: f32,
    ) -> bool {
        false
    }

    pub fn hide_popup_window(_handle: NativeWindowHandle) -> bool {
        false
    }

    pub fn set_window_topmost(_handle: NativeWindowHandle, _topmost: bool) {}

    pub fn set_window_appearance(_handle: NativeWindowHandle, _appearance: NativeAppearance) {}

    pub fn focus_window(_handle: NativeWindowHandle) {}

    pub fn is_window_foreground(_handle: NativeWindowHandle) -> bool {
        false
    }

    pub fn primary_mouse_button_down() -> bool {
        false
    }
}

/// Apply native popup window styles (Win32 `WS_EX_TOOLWINDOW`/`DWMWCP_ROUND`, macOS `NSPanel`).
pub fn configure_popup_window(handle: NativeWindowHandle) {
    imp::configure_popup_window(handle);
}

/// Show, raise, and focus the popup window. Returns `false` if the caller should fall back
/// to GPUI's `window.activate_window()` (e.g. Linux Wayland).
pub fn show_popup_window(
    handle: NativeWindowHandle,
    position: Option<PixelPoint>,
    physical_outer_size: Option<PixelSize>,
) -> bool {
    imp::show_popup_window(handle, position, physical_outer_size)
}

/// Position and show the popup window anchored near a tray icon rect, automatically
/// accounting for monitor DPI and coordinate spaces.
pub fn show_popup_near_tray(
    handle: NativeWindowHandle,
    tray: TrayRect,
    logical_width: f32,
    logical_height: f32,
) -> bool {
    imp::show_popup_near_tray(handle, tray, logical_width, logical_height)
}

/// Hide the popup window without destroying it. Returns `false` if the caller should fall
/// back to GPUI's `window.minimize_window()` (e.g. Linux Wayland).
pub fn hide_popup_window(handle: NativeWindowHandle) -> bool {
    imp::hide_popup_window(handle)
}

/// Toggle whether the popup window stays pinned above all non-topmost windows.
pub fn set_window_topmost(handle: NativeWindowHandle, topmost: bool) {
    imp::set_window_topmost(handle, topmost);
}

/// Sync native window chrome appearance (Win11 DWM immersive dark mode, macOS `NSAppearance`).
pub fn set_window_appearance(handle: NativeWindowHandle, appearance: NativeAppearance) {
    imp::set_window_appearance(handle, appearance);
}

/// Re-focus the popup window (e.g. after returning from a native `rfd` file dialog).
pub fn focus_window(handle: NativeWindowHandle) {
    imp::focus_window(handle);
}

/// Returns true if the given popup window is currently the active OS foreground window.
pub fn is_window_foreground(handle: NativeWindowHandle) -> bool {
    imp::is_window_foreground(handle)
}

/// Initiate a native OS window drag on macOS (`performWindowDragWithEvent:`), where
/// GPUI's `WindowControlArea::Drag` is not handled natively.
#[cfg(target_os = "macos")]
pub fn start_window_drag(handle: NativeWindowHandle) {
    imp::start_window_drag(handle);
}

/// Returns true while the primary (left) mouse button is currently pressed.
pub fn primary_mouse_button_down() -> bool {
    imp::primary_mouse_button_down()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(position: (i32, i32), size: (u32, u32)) -> MonitorBounds {
        MonitorBounds {
            position: PixelPoint::new(position.0, position.1),
            size: PixelSize::new(size.0, size.1),
        }
    }

    fn tray(position: (f64, f64), size: (u32, u32)) -> TrayRect {
        TrayRect::new(position.0, position.1, size.0, size.1)
    }

    #[test]
    fn positions_popup_inside_top_taskbar() {
        assert_eq!(
            popup_position(
                tray((900.0, 0.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(380, 286),
                8,
            ),
            Some(PixelPoint::new(726, 40))
        );
    }

    #[test]
    fn positions_popup_inside_bottom_taskbar_and_clamps_right_edge() {
        assert_eq!(
            popup_position(
                tray((1800.0, 1040.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(380, 286),
                8,
            ),
            Some(PixelPoint::new(1540, 746))
        );
    }

    #[test]
    fn positions_popup_inside_left_taskbar() {
        assert_eq!(
            popup_position(
                tray((0.0, 500.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(380, 286),
                8,
            ),
            Some(PixelPoint::new(40, 373))
        );
    }

    #[test]
    fn positions_popup_inside_right_taskbar() {
        assert_eq!(
            popup_position(
                tray((1888.0, 500.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(380, 286),
                8,
            ),
            Some(PixelPoint::new(1500, 373))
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
                PixelSize::new(380, 286),
                8,
            ),
            Some(PixelPoint::new(-420, 373))
        );
    }

    #[test]
    fn positions_resized_popup_and_clamps_monitor_edges() {
        assert_eq!(
            popup_position(
                tray((1800.0, 1040.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(420, 472),
                8,
            ),
            Some(PixelPoint::new(1500, 560))
        );
        assert_eq!(
            popup_position(
                tray((10.0, 0.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(420, 472),
                8,
            ),
            Some(PixelPoint::new(0, 40))
        );
    }

    #[test]
    fn positions_video_edit_popup_and_clamps_monitor_edges() {
        assert_eq!(
            popup_position(
                tray((1800.0, 1040.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(440, 568),
                8,
            ),
            Some(PixelPoint::new(1480, 464))
        );
        assert_eq!(
            popup_position(
                tray((10.0, 0.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(440, 568),
                8,
            ),
            Some(PixelPoint::new(0, 40))
        );
        assert_eq!(
            popup_position(
                tray((1320.0, 736.0), (32, 32)),
                &[monitor((0, 0), (1366, 768))],
                PixelSize::new(440, 568),
                8,
            ),
            Some(PixelPoint::new(926, 160))
        );
    }

    #[test]
    fn positions_gpui_studio_popup_and_clamps_monitor_edges() {
        assert_eq!(
            popup_position(
                tray((1800.0, 1040.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(580, 552),
                8,
            ),
            Some(PixelPoint::new(1340, 480))
        );
        assert_eq!(
            popup_position(
                tray((10.0, 0.0), (32, 32)),
                &[monitor((0, 0), (1920, 1080))],
                PixelSize::new(580, 552),
                8,
            ),
            Some(PixelPoint::new(0, 40))
        );
        assert_eq!(
            popup_position(
                tray((1320.0, 736.0), (32, 32)),
                &[monitor((0, 0), (1366, 768))],
                PixelSize::new(580, 552),
                8,
            ),
            Some(PixelPoint::new(786, 176))
        );
    }

    #[test]
    fn defers_focus_hide_for_external_drag() {
        assert!(should_defer_focus_hide(true, false, FOCUS_LOSS_GRACE));
        assert!(should_defer_focus_hide(false, true, FOCUS_LOSS_GRACE));
        assert!(should_defer_focus_hide(false, false, Duration::ZERO));
        assert!(!should_defer_focus_hide(false, false, FOCUS_LOSS_GRACE));
    }

    #[test]
    fn decodes_embedded_png_and_swaps_rgba_to_bgra() {
        let (rgba, width, height) =
            decode_png_rgba(include_bytes!("../assets/forma.png")).expect("decode forma.png");
        assert!(width > 0 && height > 0);
        assert_eq!(rgba.len(), (width * height * 4) as usize);

        let image = rgba_to_render_image(2, 1, vec![10, 20, 30, 255, 100, 150, 200, 128])
            .expect("build BGRA RenderImage");
        assert_eq!(image.frame_count(), 1);
        assert_eq!(
            image.as_bytes(0),
            Some(&[30, 20, 10, 255, 200, 150, 100, 128][..])
        );
    }
}
