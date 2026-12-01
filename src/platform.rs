use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use gpui::{
    Bounds, RenderImage, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, point, px, size,
};
use image::{Frame, RgbaImage};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use smallvec::SmallVec;
use tray_icon::Rect;

pub const FOCUS_LOSS_GRACE: Duration = Duration::from_secs(2);
pub const POPUP_EDGE_GAP: i32 = 8;

/// Physical screen coordinates in device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelPoint {
    pub x: i32,
    pub y: i32,
}

impl PixelPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Physical pixel dimensions in device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

impl PixelSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

/// Physical monitor bounding box in virtual desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorBounds {
    pub position: PixelPoint,
    pub size: PixelSize,
}

/// Opaque native window handle extracted from a GPUI `Window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeWindowHandle(pub isize);

/// Build the verified Windows frameless tray-popup `WindowOptions`.
///
/// Uses `WindowKind::PopUp` with `appears_transparent: false` paired with
/// [`configure_popup_window`] (which sets `WS_POPUP`, `WS_EX_TOOLWINDOW`,
/// `HWND_TOPMOST`, and Win11 `DWMWCP_ROUND`). This avoids GPUI's `WM_NCCALCSIZE`
/// `(16, 9)` non-client frame inset and top-edge `HTTOP` resize cursor while keeping
/// native `WindowControlArea::Drag` (`HTCAPTION`) titlebar dragging intact.
pub fn popup_window_options(
    logical_width: f32,
    logical_height: f32,
    window_background: WindowBackgroundAppearance,
) -> WindowOptions {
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

/// Extract the Win32 `HWND` (as a `NativeWindowHandle`) from a GPUI `Window`.
pub fn extract_window_handle(window: &gpui::Window) -> Option<NativeWindowHandle> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(NativeWindowHandle(win32.hwnd.get())),
        _ => None,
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

/// Compute the physical screen position for the tray popup window near `tray`,
/// keeping the entire popup clamped inside the monitor that owns the tray icon.
pub fn popup_position(
    tray: Rect,
    monitors: &[MonitorBounds],
    window_size: PixelSize,
    gap: i32,
) -> Option<PixelPoint> {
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

    use super::{MonitorBounds, NativeWindowHandle, PixelPoint, PixelSize};

    #[inline]
    fn as_hwnd(handle: NativeWindowHandle) -> HWND {
        handle.0 as HWND
    }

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

    pub fn window_scale_factor(handle: NativeWindowHandle) -> f32 {
        let dpi = unsafe { GetDpiForWindow(as_hwnd(handle)) };
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / USER_DEFAULT_SCREEN_DPI as f32
        }
    }

    pub fn scale_factor_for_point(point: PixelPoint) -> Option<f32> {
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

    pub fn window_border_offset(handle: NativeWindowHandle) -> (i32, i32) {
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
    ) {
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
    }

    pub fn hide_popup_window(handle: NativeWindowHandle) {
        unsafe {
            ShowWindow(as_hwnd(handle), SW_HIDE);
        }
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

    pub fn set_window_dark_mode(handle: NativeWindowHandle, is_dark: bool) {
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

    pub fn enumerate_monitors() -> Vec<MonitorBounds> {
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

    pub fn primary_monitor() -> Option<MonitorBounds> {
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

#[cfg(not(windows))]
mod imp {
    use super::{MonitorBounds, NativeWindowHandle, PixelPoint, PixelSize};

    pub fn configure_popup_window(_handle: NativeWindowHandle) {}

    pub fn window_scale_factor(_handle: NativeWindowHandle) -> f32 {
        1.0
    }

    pub fn scale_factor_for_point(_point: PixelPoint) -> Option<f32> {
        None
    }

    pub fn window_border_offset(_handle: NativeWindowHandle) -> (i32, i32) {
        (0, 0)
    }

    pub fn show_popup_window(
        _handle: NativeWindowHandle,
        _position: Option<PixelPoint>,
        _physical_outer_size: Option<PixelSize>,
    ) {
    }

    pub fn hide_popup_window(_handle: NativeWindowHandle) {}

    pub fn set_window_topmost(_handle: NativeWindowHandle, _topmost: bool) {}

    pub fn set_window_dark_mode(_handle: NativeWindowHandle, _is_dark: bool) {}

    pub fn focus_window(_handle: NativeWindowHandle) {}

    pub fn is_window_foreground(_handle: NativeWindowHandle) -> bool {
        false
    }

    pub fn enumerate_monitors() -> Vec<MonitorBounds> {
        Vec::new()
    }

    pub fn primary_monitor() -> Option<MonitorBounds> {
        None
    }

    pub fn primary_mouse_button_down() -> bool {
        false
    }
}

/// Apply Win32 popup styles (`WS_EX_TOOLWINDOW`, `HWND_TOPMOST`, Win11 rounded corners).
pub fn configure_popup_window(handle: NativeWindowHandle) {
    imp::configure_popup_window(handle);
}

/// Query the window's current DPI scale factor (`1.0` at 96 DPI).
pub fn window_scale_factor(handle: NativeWindowHandle) -> f32 {
    imp::window_scale_factor(handle)
}

/// Query all connected monitors in physical desktop coordinates.
pub fn enumerate_monitors() -> Vec<MonitorBounds> {
    imp::enumerate_monitors()
}

/// Query the primary monitor in physical desktop coordinates.
pub fn primary_monitor() -> Option<MonitorBounds> {
    imp::primary_monitor()
}

/// Show, reposition (if provided), size (if provided), raise topmost, and focus the popup window.
pub fn show_popup_window(
    handle: NativeWindowHandle,
    position: Option<PixelPoint>,
    physical_outer_size: Option<PixelSize>,
) {
    imp::show_popup_window(handle, position, physical_outer_size);
}

/// Position and show the popup window anchored near a tray icon rect, automatically
/// accounting for the target monitor's DPI scale factor and any non-client border offset.
pub fn show_popup_near_tray(
    handle: NativeWindowHandle,
    tray: Rect,
    logical_width: f32,
    logical_height: f32,
) {
    let tray_center = PixelPoint::new(
        tray.position.x.round() as i32 + (tray.size.width / 2) as i32,
        tray.position.y.round() as i32 + (tray.size.height / 2) as i32,
    );
    let scale =
        imp::scale_factor_for_point(tray_center).unwrap_or_else(|| window_scale_factor(handle));
    let (border_w, border_h) = imp::window_border_offset(handle);
    let outer_size = PixelSize::new(
        ((logical_width * scale).round().max(1.0) as i32 + border_w).max(1) as u32,
        ((logical_height * scale).round().max(1.0) as i32 + border_h).max(1) as u32,
    );

    let monitors = enumerate_monitors();
    let position = popup_position(tray, &monitors, outer_size, POPUP_EDGE_GAP).or_else(|| {
        primary_monitor()
            .and_then(|monitor| popup_position(tray, &[monitor], outer_size, POPUP_EDGE_GAP))
    });
    show_popup_window(handle, position, Some(outer_size));
}

/// Hide the popup window without destroying it.
pub fn hide_popup_window(handle: NativeWindowHandle) {
    imp::hide_popup_window(handle);
}

/// Toggle whether the popup window stays pinned above all non-topmost windows.
pub fn set_window_topmost(handle: NativeWindowHandle, topmost: bool) {
    imp::set_window_topmost(handle, topmost);
}

/// Sync Windows 11 DWM immersive dark mode so rounded window shadows and frames
/// match the active Light or Dark theme.
pub fn set_window_dark_mode(handle: NativeWindowHandle, is_dark: bool) {
    imp::set_window_dark_mode(handle, is_dark);
}

/// Re-focus the popup window (e.g. after returning from a native `rfd` file dialog).
pub fn focus_window(handle: NativeWindowHandle) {
    imp::focus_window(handle);
}

/// Returns true if the given popup window is currently the active OS foreground window.
pub fn is_window_foreground(handle: NativeWindowHandle) -> bool {
    imp::is_window_foreground(handle)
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
