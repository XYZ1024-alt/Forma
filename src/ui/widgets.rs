use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use gpui::{
    Animation, AnimationExt as _, AnyElement, BorderStyle, Bounds, BoxShadow, Corners, Div, Edges,
    ElementId, FontWeight, Hsla, ObjectFit, PathBuilder, Pixels, RenderImage, SharedString,
    Stateful, black, canvas, div, ease_in_out, fill, img, linear_color_stop, linear_gradient,
    point, prelude::*, pulsating_between, px, quad, relative, rgb, rgba, size, transparent_black,
    white,
};

use crate::{
    formats::{MAX_CUSTOM_QUALITY, MIN_CUSTOM_QUALITY, MediaKind},
    video_edit::{CropRatio, Rotation, format_timestamp},
};

use super::{
    icons::{IconKind, icon},
    theme::Theme,
};

const TIMELINE_HEIGHT_PX: f32 = 40.0;
const TIMELINE_RULER_BOTTOM_PX: f32 = 10.0;
const TIMELINE_TRACK_TOP_PX: f32 = 11.0;
const TIMELINE_HANDLE_WIDTH_PX: f32 = 10.0;
const TIMELINE_TRACK_INSET_PX: f32 = TIMELINE_HANDLE_WIDTH_PX * 0.5;
const TIMELINE_HANDLE_HIT_HALF_PX: f32 = 8.0;

const VOLUME_SLIDER_HEIGHT_PX: f32 = 22.0;
const VOLUME_TRACK_HEIGHT_PX: f32 = 5.0;
const VOLUME_THUMB_RADIUS_PX: f32 = 5.5;

const QUALITY_SLIDER_HEIGHT_PX: f32 = 22.0;
const QUALITY_TRACK_HEIGHT_PX: f32 = 5.0;
const QUALITY_THUMB_RADIUS_PX: f32 = 5.5;
const QUALITY_LANDMARK_PERCENTS: [u8; 3] = [50, 75, 90];

const MONOSPACE_FONT_FAMILY: &str = "Consolas";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillSize {
    Sm,
    Md,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineHitZone {
    StartHandle,
    EndHandle,
    InsideRange,
    OutsideTrack,
}

pub struct VolumeSliderProps<'a> {
    pub volume_percent: u16,
    pub muted: bool,
    pub enabled: bool,
    pub bounds_cell: Rc<Cell<Bounds<Pixels>>>,
    pub theme: &'a Theme,
}

pub struct QualitySliderProps<'a> {
    pub percent: u8,
    pub bounds_cell: Rc<Cell<Bounds<Pixels>>>,
    pub theme: &'a Theme,
}

pub struct TimelineProps<'a> {
    pub duration_secs: f64,
    pub start_secs: f64,
    pub end_secs: f64,
    pub hover_ratio: Option<f64>,
    pub dragging_start: bool,
    pub dragging_end: bool,
    pub dragging_range: bool,
    pub bounds_cell: Rc<Cell<Bounds<Pixels>>>,
    pub theme: &'a Theme,
}

pub struct ThumbnailCardProps<'a> {
    pub label: SharedString,
    pub timestamp_text: SharedString,
    pub image: Option<Arc<RenderImage>>,
    pub loading: bool,
    pub placeholder: SharedString,
    pub source_dims: Option<(u32, u32)>,
    pub rotation: Rotation,
    pub flip_h: bool,
    pub flip_v: bool,
    pub crop: CropRatio,
    pub theme: &'a Theme,
}

pub fn card(theme: &Theme) -> Div {
    let shadow_color = if theme.is_dark {
        black().opacity(0.28)
    } else {
        Hsla::from(rgb(0x0f172a)).opacity(0.06)
    };

    div()
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .rounded(px(10.0))
        .px(px(12.0))
        .py(px(10.0))
        .shadow(vec![BoxShadow {
            color: shadow_color,
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(4.0),
            spread_radius: px(0.0),
        }])
}

pub fn section_label(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .text_size(px(11.0))
        .line_height(px(14.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .whitespace_nowrap()
        .child(text.into())
}

pub fn icon_button(
    id: impl Into<ElementId>,
    icon_kind: IconKind,
    active: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let icon_color = if active {
        theme.accent
    } else {
        theme.text.opacity(0.80)
    };
    let hover_bg = if active {
        theme
            .accent
            .opacity(if theme.is_dark { 0.24 } else { 0.18 })
    } else {
        theme.surface_elevated
    };
    let hover_border = if active {
        theme.accent
    } else {
        theme.border_strong.opacity(0.8)
    };
    let active_bg = if active {
        theme
            .accent
            .opacity(if theme.is_dark { 0.30 } else { 0.24 })
    } else {
        theme.surface_subtle
    };

    div()
        .id(id)
        .size(px(28.0))
        .flex_shrink_0()
        .rounded(px(7.0))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when_else(
            active,
            |el| {
                el.bg(theme.accent_soft)
                    .border_color(theme.accent.opacity(0.65))
            },
            |el| el.bg(transparent_black()).border_color(transparent_black()),
        )
        .hover(move |style| style.bg(hover_bg).border_color(hover_border))
        .active(move |style| style.bg(active_bg))
        .child(icon(icon_kind, 14.0, icon_color))
}

pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .h(px(34.0))
        .px(px(14.0))
        .rounded(px(8.0))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label.into());

    if !enabled {
        return base
            .bg(theme.surface_subtle)
            .border_color(theme.border)
            .text_color(theme.text_disabled)
            .cursor_default();
    }

    let top_stop = shift_lightness(theme.accent, if theme.is_dark { 0.045 } else { 0.035 });
    let press_bg = shift_lightness(theme.accent, -0.045);
    let accent_hover = theme.accent_hover;
    let border_idle = shift_lightness(theme.accent, if theme.is_dark { 0.08 } else { -0.02 });
    let glow_alpha = if theme.is_dark { 0.30 } else { 0.22 };

    base.bg(linear_gradient(
        180.0,
        linear_color_stop(top_stop, 0.0),
        linear_color_stop(theme.accent, 1.0),
    ))
    .border_color(border_idle.opacity(0.85))
    .text_color(theme.accent_fg)
    .shadow(vec![BoxShadow {
        color: theme.accent.opacity(glow_alpha),
        offset: point(px(0.0), px(2.0)),
        blur_radius: px(8.0),
        spread_radius: px(0.0),
    }])
    .cursor_pointer()
    .hover(move |style| style.bg(accent_hover).border_color(accent_hover))
    .active(move |style| style.bg(press_bg).border_color(press_bg))
}

pub fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .h(px(30.0))
        .px(px(12.0))
        .rounded(px(7.0))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(label.into());

    if !enabled {
        return base
            .bg(theme.surface_subtle)
            .border_color(theme.border.opacity(0.65))
            .text_color(theme.text_disabled)
            .cursor_default();
    }

    let hover_bg = shift_lightness(
        theme.surface_elevated,
        if theme.is_dark { 0.04 } else { -0.03 },
    );
    let active_bg = theme.surface_subtle;
    let border_strong = theme.border_strong;

    base.bg(theme.surface_elevated)
        .border_color(theme.border)
        .text_color(theme.text)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).border_color(border_strong))
        .active(move |style| style.bg(active_bg).border_color(border_strong))
}

pub fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .h(px(32.0))
        .px(px(14.0))
        .rounded(px(7.0))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(label.into());

    if !enabled {
        return base
            .bg(theme.surface_subtle)
            .border_color(theme.border.opacity(0.65))
            .text_color(theme.text_disabled)
            .cursor_default();
    }

    let danger = theme.danger;
    let hover_bg = danger.opacity(if theme.is_dark { 0.24 } else { 0.16 });
    let active_bg = danger.opacity(if theme.is_dark { 0.32 } else { 0.22 });

    base.bg(theme.danger_soft)
        .border_color(danger.opacity(0.55))
        .text_color(danger)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).border_color(danger))
        .active(move |style| style.bg(active_bg).border_color(danger))
}

pub fn pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    enabled: bool,
    size_variant: PillSize,
    theme: &Theme,
) -> Stateful<Div> {
    let (height_px, pad_x_px, radius_px, font_px) = match size_variant {
        PillSize::Sm => (23.0, 7.5, 6.0, 11.0),
        PillSize::Md => (26.0, 10.0, 7.0, 11.5),
    };

    let base = div()
        .id(id)
        .h(px(height_px))
        .px(px(pad_x_px))
        .rounded(px(radius_px))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .text_size(px(font_px))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .whitespace_nowrap()
        .child(label.into());

    if !enabled {
        return if selected {
            base.bg(theme.accent_soft.opacity(0.5))
                .border_color(theme.accent.opacity(0.32))
                .text_color(theme.text_disabled)
                .cursor_default()
        } else {
            base.bg(theme.surface_subtle.opacity(0.65))
                .border_color(theme.border.opacity(0.55))
                .text_color(theme.text_disabled)
                .cursor_default()
        };
    }

    if selected {
        let accent = theme.accent;
        let hover_bg = accent.opacity(if theme.is_dark { 0.24 } else { 0.18 });
        let active_bg = accent.opacity(if theme.is_dark { 0.30 } else { 0.24 });

        base.bg(theme.accent_soft)
            .border_color(accent)
            .text_color(accent)
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(active_bg))
    } else {
        let hover_bg = theme.surface_elevated;
        let border_strong = theme.border_strong;
        let text = theme.text;
        let active_border = theme.accent.opacity(0.55);

        base.bg(theme.surface_subtle)
            .border_color(theme.border.opacity(0.85))
            .text_color(theme.text_muted)
            .cursor_pointer()
            .hover(move |style| {
                style
                    .bg(hover_bg)
                    .border_color(border_strong)
                    .text_color(text)
            })
            .active(move |style| style.bg(hover_bg).border_color(active_border))
    }
}

pub fn media_badge(kind: MediaKind, theme: &Theme) -> Div {
    let (label, fg, bg) = match kind {
        MediaKind::Image => ("IMG", theme.badge_image, theme.badge_image_soft),
        MediaKind::Video => ("VID", theme.badge_video, theme.badge_video_soft),
        MediaKind::Audio => ("AUD", theme.badge_audio, theme.badge_audio_soft),
    };

    div()
        .h(px(18.0))
        .px(px(5.5))
        .rounded(px(4.5))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .border_1()
        .border_color(fg.opacity(0.32))
        .text_size(px(9.5))
        .line_height(px(11.0))
        .font_weight(FontWeight::BOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .child(label)
}

pub fn switch_toggle(
    id: impl Into<ElementId>,
    checked: bool,
    enabled: bool,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let track_bg = if !enabled {
        theme.surface_subtle.opacity(0.6)
    } else if checked {
        theme.accent
    } else {
        theme.surface_subtle
    };
    let track_border = if !enabled {
        theme.border.opacity(0.6)
    } else if checked {
        theme.accent
    } else {
        theme.border_strong
    };
    let thumb_color = if !enabled {
        theme.text_disabled
    } else if checked {
        theme.accent_fg
    } else if theme.is_dark {
        theme.text.opacity(0.9)
    } else {
        theme.surface
    };
    let thumb_left = if checked { px(14.5) } else { px(1.5) };

    let thumb = div()
        .absolute()
        .top(px(1.5))
        .left(thumb_left)
        .size(px(12.0))
        .rounded_full()
        .bg(thumb_color)
        .when(enabled, |el| {
            el.shadow(vec![BoxShadow {
                color: black().opacity(if theme.is_dark { 0.35 } else { 0.18 }),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.5),
                spread_radius: px(0.0),
            }])
        });

    let track = div()
        .w(px(30.0))
        .h(px(17.0))
        .flex_shrink_0()
        .rounded_full()
        .relative()
        .border_1()
        .bg(track_bg)
        .border_color(track_border)
        .child(thumb);

    let text_color = if enabled {
        theme.text
    } else {
        theme.text_disabled
    };
    let hover_color = theme.accent;

    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(7.0))
        .py(px(2.0))
        .when_else(
            enabled,
            |el| {
                el.cursor_pointer()
                    .hover(move |style| style.text_color(hover_color))
            },
            |el| el.cursor_default(),
        )
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text_color)
        .whitespace_nowrap()
        .child(track)
        .child(label.into())
}

pub fn timecode_box(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    focused: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let element_id = id.into();
    let caret_id = ElementId::NamedChild(
        Box::new(element_id.clone()),
        SharedString::new_static("caret"),
    );
    let accent = theme.accent;
    let hover_bg = theme.surface_elevated;
    let border_strong = theme.border_strong;

    div()
        .id(element_id)
        .h(px(26.0))
        .px(px(7.5))
        .rounded(px(6.0))
        .border_1()
        .flex()
        .items_center()
        .gap(px(5.0))
        .cursor_text()
        .when_else(
            focused,
            |el| {
                el.bg(theme.surface_elevated)
                    .border_color(accent)
                    .shadow(vec![BoxShadow {
                        color: accent.opacity(0.30),
                        offset: point(px(0.0), px(0.0)),
                        blur_radius: px(0.0),
                        spread_radius: px(2.0),
                    }])
            },
            |el| {
                el.bg(theme.surface_subtle)
                    .border_color(theme.border)
                    .hover(move |style| style.bg(hover_bg).border_color(border_strong))
            },
        )
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if focused { accent } else { theme.text_muted })
                .whitespace_nowrap()
                .child(label.into()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .min_w(px(50.0))
                .font_family(MONOSPACE_FONT_FAMILY)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .whitespace_nowrap()
                .child(value.into())
                .when(focused, |el| {
                    el.child(
                        div()
                            .w(px(1.5))
                            .h(px(13.0))
                            .ml(px(1.5))
                            .rounded(px(1.0))
                            .bg(accent)
                            .with_animation(
                                caret_id,
                                Animation::new(Duration::from_millis(900))
                                    .repeat()
                                    .with_easing(pulsating_between(0.15, 0.98)),
                                |caret, alpha| caret.opacity(alpha),
                            ),
                    )
                }),
        )
}

pub fn shimmer_progress_bar(
    id: impl Into<ElementId>,
    progress: Option<f32>,
    theme: &Theme,
) -> AnyElement {
    let clamped_progress = progress.map(|p| {
        if p.is_finite() {
            p.clamp(0.0, 1.0)
        } else {
            0.0
        }
    });
    let theme = *theme;

    div()
        .w_full()
        .h(px(8.0))
        .rounded_full()
        .overflow_hidden()
        .relative()
        .bg(theme.surface_subtle)
        .border_1()
        .border_color(theme.border)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(1400))
                .repeat()
                .with_easing(ease_in_out),
            move |track, delta| match clamped_progress {
                Some(fraction) => {
                    if fraction <= 0.001 {
                        track
                    } else {
                        track.child(
                            div()
                                .h_full()
                                .w(relative(fraction))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(linear_gradient(
                                    90.0,
                                    linear_color_stop(theme.accent, 0.0),
                                    linear_color_stop(theme.accent_hover, 1.0),
                                ))
                                .child(
                                    canvas(
                                        |_bounds, _window, _cx| (),
                                        move |bounds, _state, window, _cx| {
                                            paint_shimmer_band(bounds, delta, theme, window);
                                        },
                                    )
                                    .size_full(),
                                ),
                        )
                    }
                }
                None => track.child(
                    canvas(
                        |_bounds, _window, _cx| (),
                        move |bounds, _state, window, _cx| {
                            paint_indeterminate_bar(bounds, delta, theme, window);
                        },
                    )
                    .size_full(),
                ),
            },
        )
        .into_any_element()
}

fn paint_shimmer_band(bounds: Bounds<Pixels>, delta: f32, theme: Theme, window: &mut gpui::Window) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 1.0 || height <= 0.0 {
        return;
    }

    let band_width = (width * 0.50).clamp(36.0, 96.0);
    let half_band = band_width * 0.5;
    let origin_x = f32::from(bounds.origin.x);
    let center_x = origin_x - half_band + delta * (width + band_width);

    let peak = theme
        .accent_fg
        .alpha(if theme.is_dark { 0.38 } else { 0.44 });
    let clear = theme.accent_fg.alpha(0.0);

    let left_bounds = Bounds::new(
        point(px(center_x - half_band), bounds.origin.y),
        size(px(half_band), bounds.size.height),
    );
    let right_bounds = Bounds::new(
        point(px(center_x), bounds.origin.y),
        size(px(half_band), bounds.size.height),
    );

    window.paint_quad(fill(
        left_bounds,
        linear_gradient(
            90.0,
            linear_color_stop(clear, 0.0),
            linear_color_stop(peak, 1.0),
        ),
    ));
    window.paint_quad(fill(
        right_bounds,
        linear_gradient(
            90.0,
            linear_color_stop(peak, 0.0),
            linear_color_stop(clear, 1.0),
        ),
    ));
}

fn paint_indeterminate_bar(
    bounds: Bounds<Pixels>,
    delta: f32,
    theme: Theme,
    window: &mut gpui::Window,
) {
    let track_w = f32::from(bounds.size.width);
    let track_h = f32::from(bounds.size.height);
    if track_w <= 1.0 || track_h <= 0.0 {
        return;
    }

    let bar_w = (track_w * 0.36).clamp(36.0, track_w);
    let origin_x = f32::from(bounds.origin.x);
    let bar_x = origin_x - bar_w + delta * (track_w + bar_w);
    let radius = px(track_h * 0.5);

    let bar_bounds = Bounds::new(
        point(px(bar_x), bounds.origin.y),
        size(px(bar_w), bounds.size.height),
    );
    window.paint_quad(quad(
        bar_bounds,
        Corners::all(radius),
        linear_gradient(
            90.0,
            linear_color_stop(theme.accent.opacity(0.82), 0.0),
            linear_color_stop(theme.accent_hover, 1.0),
        ),
        Edges::all(Pixels::ZERO),
        transparent_black(),
        BorderStyle::Solid,
    ));

    let sheen_half = bar_w * 0.36;
    let center_x = bar_x + bar_w * 0.55;
    let peak = theme
        .accent_fg
        .alpha(if theme.is_dark { 0.34 } else { 0.38 });
    let clear = theme.accent_fg.alpha(0.0);

    window.paint_quad(fill(
        Bounds::new(
            point(px(center_x - sheen_half), bounds.origin.y),
            size(px(sheen_half), bounds.size.height),
        ),
        linear_gradient(
            90.0,
            linear_color_stop(clear, 0.0),
            linear_color_stop(peak, 1.0),
        ),
    ));
    window.paint_quad(fill(
        Bounds::new(
            point(px(center_x), bounds.origin.y),
            size(px(sheen_half), bounds.size.height),
        ),
        linear_gradient(
            90.0,
            linear_color_stop(peak, 0.0),
            linear_color_stop(clear, 1.0),
        ),
    ));
}

pub fn dropzone_overlay(label: impl Into<SharedString>, theme: &Theme) -> AnyElement {
    let accent = theme.accent;
    let is_dark = theme.is_dark;

    let card_inner = div()
        .w(px(280.0))
        .px(px(24.0))
        .py(px(26.0))
        .rounded(px(14.0))
        .bg(theme.surface)
        .border_2()
        .border_dashed()
        .border_color(accent)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(
            div()
                .size(px(46.0))
                .rounded_full()
                .bg(theme.accent_soft)
                .border_1()
                .border_color(accent.opacity(0.45))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(IconKind::Upload, 20.0, accent)),
        )
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(label.into()),
        )
        .with_animation(
            "dropzone-overlay-pulse",
            Animation::new(Duration::from_millis(1300))
                .repeat()
                .with_easing(pulsating_between(0.05, 0.95)),
            move |card, pulse| {
                let border_alpha = 0.52 + pulse * 0.44;
                let glow_alpha = (if is_dark { 0.14 } else { 0.10 }) + pulse * 0.14;
                card.border_color(accent.alpha(border_alpha))
                    .shadow(vec![BoxShadow {
                        color: accent.alpha(glow_alpha),
                        offset: point(px(0.0), px(0.0)),
                        blur_radius: px(16.0 + pulse * 10.0),
                        spread_radius: px(1.0 + pulse * 2.0),
                    }])
            },
        );

    div()
        .absolute()
        .inset_0()
        .bg(theme.overlay_scrim)
        .flex()
        .items_center()
        .justify_center()
        .p(px(20.0))
        .child(card_inner)
        .into_any_element()
}

pub fn render_volume_slider(props: VolumeSliderProps<'_>) -> AnyElement {
    let volume_percent = props.volume_percent.min(200);
    let muted = props.muted;
    let enabled = props.enabled;
    let bounds_cell = props.bounds_cell;
    let theme = *props.theme;

    let slider = canvas(
        move |bounds, _window, _cx| {
            bounds_cell.set(bounds);
        },
        move |bounds, _state, window, _cx| {
            let (track_left, track_w) = timeline_track_span(bounds);
            let height = f32::from(bounds.size.height);
            if track_w <= 1.0 || height <= 1.0 {
                return;
            }

            let center_y = f32::from(bounds.origin.y) + height * 0.5;
            let track_y = center_y - VOLUME_TRACK_HEIGHT_PX * 0.5;
            let track_radius = px(VOLUME_TRACK_HEIGHT_PX * 0.5);
            let ratio = (f32::from(volume_percent) / 200.0).clamp(0.0, 1.0);
            let thumb_x = track_left + track_w * ratio;

            // Background track well
            window.paint_quad(quad(
                Bounds::new(
                    point(px(track_left), px(track_y)),
                    size(px(track_w), px(VOLUME_TRACK_HEIGHT_PX)),
                ),
                Corners::all(track_radius),
                theme.surface_subtle,
                Edges::all(px(1.0)),
                theme.border.opacity(if enabled { 0.9 } else { 0.55 }),
                BorderStyle::Solid,
            ));

            // 100% unity-gain midpoint notch (x = 50%)
            let mid_x = track_left + track_w * 0.5;
            let notch_color = if enabled && !muted && volume_percent == 100 {
                theme.accent.opacity(0.85)
            } else {
                theme
                    .border_strong
                    .opacity(if enabled { 0.9 } else { 0.45 })
            };
            window.paint_quad(quad(
                Bounds::new(
                    point(px(mid_x - 0.75), px(center_y - 5.5)),
                    size(px(1.5), px(11.0)),
                ),
                Corners::all(px(0.75)),
                notch_color,
                Edges::all(Pixels::ZERO),
                transparent_black(),
                BorderStyle::Solid,
            ));

            // Active filled bar (0..=200%, dimmed when muted or disabled)
            let fill_w = (thumb_x - track_left).max(0.0);
            if fill_w > 0.5 {
                let fill_bg = if enabled && !muted {
                    linear_gradient(
                        90.0,
                        linear_color_stop(theme.accent, 0.0),
                        linear_color_stop(theme.accent_hover, 1.0),
                    )
                } else {
                    theme.text_disabled.opacity(0.45).into()
                };
                window.paint_quad(quad(
                    Bounds::new(
                        point(px(track_left), px(track_y)),
                        size(px(fill_w), px(VOLUME_TRACK_HEIGHT_PX)),
                    ),
                    Corners::all(track_radius),
                    fill_bg,
                    Edges::all(Pixels::ZERO),
                    transparent_black(),
                    BorderStyle::Solid,
                ));
            }

            // Elevated circular thumb with crisp accent ring
            let thumb_diameter = VOLUME_THUMB_RADIUS_PX * 2.0;
            let thumb_bounds = Bounds::new(
                point(
                    px(thumb_x - VOLUME_THUMB_RADIUS_PX),
                    px(center_y - VOLUME_THUMB_RADIUS_PX),
                ),
                size(px(thumb_diameter), px(thumb_diameter)),
            );
            let thumb_radii = Corners::all(px(VOLUME_THUMB_RADIUS_PX));

            if enabled {
                window.paint_shadows(
                    thumb_bounds,
                    thumb_radii,
                    &[BoxShadow {
                        color: black().opacity(if theme.is_dark { 0.45 } else { 0.20 }),
                        offset: point(px(0.0), px(1.5)),
                        blur_radius: px(4.0),
                        spread_radius: px(0.0),
                    }],
                );
            }

            let (thumb_bg, thumb_ring) = if enabled && !muted {
                (theme.accent_fg, theme.accent)
            } else if theme.is_dark {
                (theme.surface_elevated, theme.text_disabled.opacity(0.75))
            } else {
                (theme.surface, theme.text_disabled.opacity(0.75))
            };

            window.paint_quad(quad(
                thumb_bounds,
                thumb_radii,
                thumb_bg,
                Edges::all(px(2.0)),
                thumb_ring,
                BorderStyle::Solid,
            ));
        },
    )
    .w_full()
    .h(px(VOLUME_SLIDER_HEIGHT_PX));

    if enabled {
        slider.cursor_pointer().into_any_element()
    } else {
        slider.cursor_default().into_any_element()
    }
}

pub fn render_quality_slider(props: QualitySliderProps<'_>) -> AnyElement {
    let clamped_percent = props.percent.clamp(MIN_CUSTOM_QUALITY, MAX_CUSTOM_QUALITY);
    let bounds_cell = props.bounds_cell;
    let theme = *props.theme;

    canvas(
        move |bounds, _window, _cx| {
            bounds_cell.set(bounds);
        },
        move |bounds, _state, window, _cx| {
            let (track_left, track_w) = quality_track_span(bounds);
            let height = f32::from(bounds.size.height);
            if track_w <= 1.0 || height <= 1.0 {
                return;
            }

            let center_y = f32::from(bounds.origin.y) + height * 0.5;
            let track_y = center_y - QUALITY_TRACK_HEIGHT_PX * 0.5;
            let track_radius = px(QUALITY_TRACK_HEIGHT_PX * 0.5);
            let ratio = quality_ratio(clamped_percent);
            let thumb_x = track_left + track_w * ratio;

            // Background track well
            window.paint_quad(quad(
                Bounds::new(
                    point(px(track_left), px(track_y)),
                    size(px(track_w), px(QUALITY_TRACK_HEIGHT_PX)),
                ),
                Corners::all(track_radius),
                theme.surface_subtle,
                Edges::all(px(1.0)),
                theme.border.opacity(0.9),
                BorderStyle::Solid,
            ));

            // Subtle landmark notches at 50% (Compact), 75% (Balanced), and 90% (High)
            for landmark in QUALITY_LANDMARK_PERCENTS {
                let notch_x = track_left + track_w * quality_ratio(landmark);
                let notch_color = if clamped_percent == landmark {
                    theme.accent.opacity(0.90)
                } else if clamped_percent > landmark {
                    theme.accent.opacity(0.45)
                } else {
                    theme
                        .border_strong
                        .opacity(if theme.is_dark { 0.85 } else { 0.90 })
                };
                window.paint_quad(quad(
                    Bounds::new(
                        point(px(notch_x - 0.75), px(center_y - 5.0)),
                        size(px(1.5), px(10.0)),
                    ),
                    Corners::all(px(0.75)),
                    notch_color,
                    Edges::all(Pixels::ZERO),
                    transparent_black(),
                    BorderStyle::Solid,
                ));
            }

            // Glowing accent filled track from MIN_CUSTOM_QUALITY (10%) to percent
            let fill_w = (thumb_x - track_left).max(0.0);
            if fill_w > 0.5 {
                let fill_bounds = Bounds::new(
                    point(px(track_left), px(track_y)),
                    size(px(fill_w), px(QUALITY_TRACK_HEIGHT_PX)),
                );
                let fill_radii = Corners::all(track_radius);
                window.paint_shadows(
                    fill_bounds,
                    fill_radii,
                    &[BoxShadow {
                        color: theme
                            .accent
                            .opacity(if theme.is_dark { 0.36 } else { 0.22 }),
                        offset: point(px(0.0), px(0.0)),
                        blur_radius: px(6.0),
                        spread_radius: px(0.5),
                    }],
                );
                window.paint_quad(quad(
                    fill_bounds,
                    fill_radii,
                    linear_gradient(
                        90.0,
                        linear_color_stop(theme.accent, 0.0),
                        linear_color_stop(theme.accent_hover, 1.0),
                    ),
                    Edges::all(Pixels::ZERO),
                    transparent_black(),
                    BorderStyle::Solid,
                ));
            }

            // Elevated circular thumb with crisp accent ring
            let thumb_diameter = QUALITY_THUMB_RADIUS_PX * 2.0;
            let thumb_bounds = Bounds::new(
                point(
                    px(thumb_x - QUALITY_THUMB_RADIUS_PX),
                    px(center_y - QUALITY_THUMB_RADIUS_PX),
                ),
                size(px(thumb_diameter), px(thumb_diameter)),
            );
            let thumb_radii = Corners::all(px(QUALITY_THUMB_RADIUS_PX));

            window.paint_shadows(
                thumb_bounds,
                thumb_radii,
                &[BoxShadow {
                    color: black().opacity(if theme.is_dark { 0.45 } else { 0.20 }),
                    offset: point(px(0.0), px(1.5)),
                    blur_radius: px(4.0),
                    spread_radius: px(0.0),
                }],
            );

            window.paint_quad(quad(
                thumb_bounds,
                thumb_radii,
                theme.accent_fg,
                Edges::all(px(2.0)),
                theme.accent,
                BorderStyle::Solid,
            ));
        },
    )
    .w_full()
    .h(px(QUALITY_SLIDER_HEIGHT_PX))
    .cursor_pointer()
    .into_any_element()
}

pub fn quality_percent_for_x(bounds: Bounds<Pixels>, x: Pixels) -> u8 {
    let (track_left, track_width) = quality_track_span(bounds);
    if !track_width.is_finite() || track_width <= 0.0 {
        return MIN_CUSTOM_QUALITY;
    }
    let x_val = f32::from(x);
    if !x_val.is_finite() {
        return MIN_CUSTOM_QUALITY;
    }
    let ratio =
        ((f64::from(x_val) - f64::from(track_left)) / f64::from(track_width)).clamp(0.0, 1.0);
    let span = f64::from(MAX_CUSTOM_QUALITY - MIN_CUSTOM_QUALITY);
    (f64::from(MIN_CUSTOM_QUALITY) + ratio * span)
        .round()
        .clamp(f64::from(MIN_CUSTOM_QUALITY), f64::from(MAX_CUSTOM_QUALITY)) as u8
}

pub fn timeline_ratio_for_x(bounds: Bounds<Pixels>, x: Pixels) -> f64 {
    let (track_left, track_width) = timeline_track_span(bounds);
    if !track_width.is_finite() || track_width <= 0.0 {
        return 0.0;
    }
    let x_val = f32::from(x);
    if !x_val.is_finite() {
        return 0.0;
    }
    ((f64::from(x_val) - f64::from(track_left)) / f64::from(track_width)).clamp(0.0, 1.0)
}

pub fn timeline_hit_zone(
    bounds: Bounds<Pixels>,
    x: Pixels,
    start_ratio: f64,
    end_ratio: f64,
) -> TimelineHitZone {
    let (track_left, track_width) = timeline_track_span(bounds);
    if !track_width.is_finite() || track_width <= 0.0 {
        return TimelineHitZone::OutsideTrack;
    }
    let x_val = f32::from(x);
    if !x_val.is_finite() {
        return TimelineHitZone::OutsideTrack;
    }

    let start = if start_ratio.is_finite() {
        start_ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let end = if end_ratio.is_finite() {
        end_ratio.clamp(start, 1.0)
    } else {
        1.0
    };

    let start_x = track_left + (start as f32) * track_width;
    let end_x = track_left + (end as f32) * track_width;
    let dist_start = (x_val - start_x).abs();
    let dist_end = (x_val - end_x).abs();
    let in_start = dist_start <= TIMELINE_HANDLE_HIT_HALF_PX;
    let in_end = dist_end <= TIMELINE_HANDLE_HIT_HALF_PX;

    match (in_start, in_end) {
        (true, true) => {
            if dist_start < dist_end {
                TimelineHitZone::StartHandle
            } else if dist_end < dist_start {
                TimelineHitZone::EndHandle
            } else if x_val < start_x || start >= 0.99 {
                TimelineHitZone::StartHandle
            } else {
                TimelineHitZone::EndHandle
            }
        }
        (true, false) => TimelineHitZone::StartHandle,
        (false, true) => TimelineHitZone::EndHandle,
        (false, false) => {
            if x_val > start_x && x_val < end_x {
                TimelineHitZone::InsideRange
            } else {
                TimelineHitZone::OutsideTrack
            }
        }
    }
}

pub fn render_trim_timeline(props: TimelineProps<'_>) -> AnyElement {
    let duration_secs = props.duration_secs;
    let (start_ratio, end_ratio) =
        normalized_trim_ratios(duration_secs, props.start_secs, props.end_secs);
    let hover_ratio = props
        .hover_ratio
        .filter(|r| r.is_finite())
        .map(|r| r.clamp(0.0, 1.0));
    let dragging_start = props.dragging_start;
    let dragging_end = props.dragging_end;
    let dragging_range = props.dragging_range;
    let theme = *props.theme;
    let cached_bounds = props.bounds_cell.get();
    let bounds_cell = props.bounds_cell;

    let hover_zone_for_cursor = hover_ratio.and_then(|ratio| {
        let (track_left, track_width) = timeline_track_span(cached_bounds);
        if track_width <= 1.0 {
            return None;
        }
        let hover_x = px(track_left + (ratio as f32) * track_width);
        Some(timeline_hit_zone(
            cached_bounds,
            hover_x,
            start_ratio,
            end_ratio,
        ))
    });

    let timeline = canvas(
        move |bounds, _window, _cx| {
            bounds_cell.set(bounds);
        },
        move |bounds, _state, window, _cx| {
            let total_w = f32::from(bounds.size.width);
            let total_h = f32::from(bounds.size.height);
            if total_w <= 2.0 || total_h <= 2.0 {
                return;
            }

            let origin_x = f32::from(bounds.origin.x);
            let origin_y = f32::from(bounds.origin.y);
            let (track_left, track_w) = timeline_track_span(bounds);
            let start_x = track_left + (start_ratio as f32) * track_w;
            let end_x = track_left + (end_ratio as f32) * track_w;

            let hover_x = hover_ratio.map(|r| track_left + (r as f32) * track_w);
            let hover_zone =
                hover_x.map(|hx| timeline_hit_zone(bounds, px(hx), start_ratio, end_ratio));

            let start_active = dragging_start
                || (!dragging_end
                    && !dragging_range
                    && hover_zone == Some(TimelineHitZone::StartHandle));
            let end_active = dragging_end
                || (!dragging_start
                    && !dragging_range
                    && hover_zone == Some(TimelineHitZone::EndHandle));
            let range_active = dragging_range
                || (!dragging_start
                    && !dragging_end
                    && hover_zone == Some(TimelineHitZone::InsideRange));

            // 1. Subtle major & minor ruler ticks along the top strip
            let tick_intervals = 40_usize;
            for idx in 0..=tick_intervals {
                let frac = idx as f32 / tick_intervals as f32;
                let tx = track_left + frac * track_w;
                let is_major = idx.is_multiple_of(5);
                let tick_h = if is_major { 7.0 } else { 4.0 };
                let inside_selection = tx >= start_x - 0.5 && tx <= end_x + 0.5;
                let tick_color = if is_major && inside_selection {
                    theme.accent.opacity(0.68)
                } else if is_major {
                    theme.text_muted.opacity(0.42)
                } else if inside_selection {
                    theme.accent.opacity(0.30)
                } else {
                    theme.text_muted.opacity(0.20)
                };
                window.paint_quad(fill(
                    Bounds::new(
                        point(
                            px(tx - 0.5),
                            px(origin_y + TIMELINE_RULER_BOTTOM_PX - tick_h),
                        ),
                        size(px(1.0), px(tick_h)),
                    ),
                    tick_color,
                ));
            }

            // 2. Full timeline track well
            let track_y = origin_y + TIMELINE_TRACK_TOP_PX;
            let track_h = (total_h - TIMELINE_TRACK_TOP_PX - 1.0).max(16.0);
            let track_radius = px(6.0);
            window.paint_quad(quad(
                Bounds::new(
                    point(px(origin_x), px(track_y)),
                    size(px(total_w), px(track_h)),
                ),
                Corners::all(track_radius),
                theme.surface_subtle,
                Edges::all(px(1.0)),
                theme.border,
                BorderStyle::Solid,
            ));

            // Subtle inner filmstrip cadence marks inside the track
            let inner_stripes = 24_usize;
            let stripe_color = theme
                .border
                .opacity(if theme.is_dark { 0.32 } else { 0.45 });
            for idx in 1..inner_stripes {
                let frac = idx as f32 / inner_stripes as f32;
                let sx = origin_x + frac * total_w;
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(sx), px(track_y + 6.0)),
                        size(px(1.0), px((track_h - 12.0).max(4.0))),
                    ),
                    stripe_color,
                ));
            }

            // 3. Dimmed excluded regions [0, start) and (end, 1]
            let excluded_color = if theme.is_dark {
                black().opacity(0.42)
            } else {
                Hsla::from(rgb(0x0f172a)).opacity(0.10)
            };
            let left_excluded_w = (start_x - origin_x).max(0.0);
            if left_excluded_w > 0.5 {
                window.paint_quad(quad(
                    Bounds::new(
                        point(px(origin_x), px(track_y)),
                        size(px(left_excluded_w), px(track_h)),
                    ),
                    Corners {
                        top_left: track_radius,
                        bottom_left: track_radius,
                        top_right: Pixels::ZERO,
                        bottom_right: Pixels::ZERO,
                    },
                    excluded_color,
                    Edges::all(Pixels::ZERO),
                    transparent_black(),
                    BorderStyle::Solid,
                ));
            }
            let right_excluded_w = (origin_x + total_w - end_x).max(0.0);
            if right_excluded_w > 0.5 {
                window.paint_quad(quad(
                    Bounds::new(
                        point(px(end_x), px(track_y)),
                        size(px(right_excluded_w), px(track_h)),
                    ),
                    Corners {
                        top_left: Pixels::ZERO,
                        bottom_left: Pixels::ZERO,
                        top_right: track_radius,
                        bottom_right: track_radius,
                    },
                    excluded_color,
                    Edges::all(Pixels::ZERO),
                    transparent_black(),
                    BorderStyle::Solid,
                ));
            }

            // 4. Active selection span [start, end] + crisp 2px top/bottom accent rails
            let selection_w = (end_x - start_x).max(0.0);
            if selection_w > 0.5 {
                let selection_fill = if dragging_range {
                    theme
                        .accent
                        .opacity(if theme.is_dark { 0.30 } else { 0.22 })
                } else if range_active {
                    theme
                        .accent
                        .opacity(if theme.is_dark { 0.22 } else { 0.16 })
                } else {
                    theme.accent_soft
                };
                let rail_color = if dragging_range || dragging_start || dragging_end {
                    theme.accent_hover
                } else {
                    theme.accent
                };

                window.paint_quad(fill(
                    Bounds::new(
                        point(px(start_x), px(track_y)),
                        size(px(selection_w), px(track_h)),
                    ),
                    selection_fill,
                ));

                // Top 2px rail
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(start_x), px(track_y)),
                        size(px(selection_w), px(2.0)),
                    ),
                    rail_color,
                ));
                // Bottom 2px rail
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(start_x), px(track_y + track_h - 2.0)),
                        size(px(selection_w), px(2.0)),
                    ),
                    rail_color,
                ));
            }

            // 5. Crisp 1px vertical playhead guide line + ruler cap indicator
            let playhead_x = if let Some(hx) = hover_x {
                Some(hx)
            } else if dragging_start {
                Some(start_x)
            } else if dragging_end {
                Some(end_x)
            } else {
                None
            };
            if let Some(px_x) = playhead_x {
                let playhead_color = if theme.is_dark {
                    white().opacity(0.78)
                } else {
                    theme.text.opacity(0.62)
                };
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(px_x - 0.5), px(origin_y + 2.0)),
                        size(px(1.0), px(track_y + track_h - origin_y - 2.0)),
                    ),
                    playhead_color,
                ));

                let mut marker = PathBuilder::fill();
                marker.move_to(point(px(px_x - 3.5), px(origin_y + 1.0)));
                marker.line_to(point(px(px_x + 3.5), px(origin_y + 1.0)));
                marker.line_to(point(px(px_x), px(origin_y + 5.5)));
                marker.close();
                if let Ok(path) = marker.build() {
                    window.paint_path(path, playhead_color);
                }
            }

            // 6. Tactile rounded Start & End drag handles with grip lines
            paint_timeline_handle(
                Bounds::new(
                    point(px(start_x - TIMELINE_HANDLE_WIDTH_PX * 0.5), px(track_y)),
                    size(px(TIMELINE_HANDLE_WIDTH_PX), px(track_h)),
                ),
                start_active,
                dragging_start,
                theme,
                window,
            );
            paint_timeline_handle(
                Bounds::new(
                    point(px(end_x - TIMELINE_HANDLE_WIDTH_PX * 0.5), px(track_y)),
                    size(px(TIMELINE_HANDLE_WIDTH_PX), px(track_h)),
                ),
                end_active,
                dragging_end,
                theme,
                window,
            );
        },
    )
    .size_full();

    let hover_timestamp_pill = hover_ratio.and_then(|ratio| {
        if !duration_secs.is_finite() || duration_secs <= 0.0 {
            return None;
        }
        let total_w = f32::from(cached_bounds.size.width);
        let (track_left, track_width) = timeline_track_span(cached_bounds);
        if total_w <= 2.0 || track_width <= 1.0 {
            return None;
        }
        let local_track_left = track_left - f32::from(cached_bounds.origin.x);
        let local_playhead_x = local_track_left + (ratio as f32) * track_width;
        let timestamp_text = format_timestamp(ratio * duration_secs);
        let pill_bg = if theme.is_dark {
            theme.surface_elevated
        } else {
            theme.surface
        };

        let pill = div()
            .absolute()
            .top(px(0.0))
            .when_else(
                ratio > 0.78,
                |el| el.right(px((total_w - local_playhead_x + 6.0).max(0.0))),
                |el| el.left(px((local_playhead_x + 6.0).max(0.0))),
            )
            .px(px(5.0))
            .py(px(1.5))
            .rounded(px(4.5))
            .bg(pill_bg)
            .border_1()
            .border_color(theme.accent.opacity(0.65))
            .shadow(vec![BoxShadow {
                color: black().opacity(if theme.is_dark { 0.42 } else { 0.14 }),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
            }])
            .font_family(MONOSPACE_FONT_FAMILY)
            .text_size(px(9.5))
            .line_height(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.text)
            .whitespace_nowrap()
            .child(timestamp_text);

        Some(pill)
    });

    let wrapper = div()
        .relative()
        .w_full()
        .h(px(TIMELINE_HEIGHT_PX))
        .child(timeline)
        .when_some(hover_timestamp_pill, |el, pill| el.child(pill));

    if dragging_start || dragging_end {
        wrapper.cursor_ew_resize().into_any_element()
    } else if dragging_range {
        wrapper.cursor_grabbing().into_any_element()
    } else {
        match hover_zone_for_cursor {
            Some(TimelineHitZone::StartHandle | TimelineHitZone::EndHandle) => {
                wrapper.cursor_ew_resize().into_any_element()
            }
            Some(TimelineHitZone::InsideRange) => wrapper.cursor_grab().into_any_element(),
            _ => wrapper.cursor_pointer().into_any_element(),
        }
    }
}

fn paint_timeline_handle(
    handle_bounds: Bounds<Pixels>,
    highlighted: bool,
    dragging: bool,
    theme: Theme,
    window: &mut gpui::Window,
) {
    let center_x = f32::from(handle_bounds.origin.x) + f32::from(handle_bounds.size.width) * 0.5;
    let track_y = f32::from(handle_bounds.origin.y);
    let track_h = f32::from(handle_bounds.size.height);
    let radii = Corners::all(px(4.5));

    if dragging || highlighted {
        window.paint_shadows(
            handle_bounds,
            radii,
            &[BoxShadow {
                color: theme.accent.opacity(if dragging { 0.55 } else { 0.36 }),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(if dragging { 9.0 } else { 6.0 }),
                spread_radius: px(if dragging { 1.5 } else { 0.5 }),
            }],
        );
    } else {
        window.paint_shadows(
            handle_bounds,
            radii,
            &[BoxShadow {
                color: black().opacity(if theme.is_dark { 0.38 } else { 0.16 }),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
            }],
        );
    }

    let base_color = if dragging || highlighted {
        theme.accent_hover
    } else {
        theme.accent
    };
    let top_color = shift_lightness(base_color, 0.05);
    let border_color = theme.accent_fg.opacity(if dragging { 0.65 } else { 0.25 });

    window.paint_quad(quad(
        handle_bounds,
        radii,
        linear_gradient(
            180.0,
            linear_color_stop(top_color, 0.0),
            linear_color_stop(base_color, 1.0),
        ),
        Edges::all(px(1.0)),
        border_color,
        BorderStyle::Solid,
    ));

    // Twin vertical grip bars inside the 10px handle
    let grip_h = (track_h * 0.42).clamp(8.0, 13.0);
    let grip_y = track_y + (track_h - grip_h) * 0.5;
    let grip_color = theme.accent_fg.opacity(if dragging { 0.98 } else { 0.86 });
    for offset_x in [-1.75_f32, 0.75_f32] {
        window.paint_quad(quad(
            Bounds::new(
                point(px(center_x + offset_x), px(grip_y)),
                size(px(1.0), px(grip_h)),
            ),
            Corners::all(px(0.5)),
            grip_color,
            Edges::all(Pixels::ZERO),
            transparent_black(),
            BorderStyle::Solid,
        ));
    }
}

pub fn render_thumbnail_card(props: ThumbnailCardProps<'_>) -> AnyElement {
    let theme = *props.theme;
    let stage_bg = if theme.is_dark {
        Hsla::from(rgb(0x0d0f15))
    } else {
        Hsla::from(rgb(0x161922))
    };
    let badge_bg = Hsla::from(rgba(0x0a0c_12d2));
    let badge_border = Hsla::from(rgba(0xffff_ff22));
    let badge_fg = Hsla::from(rgb(0xf4f6fb));

    let source_dims = props.source_dims;
    let rotation = props.rotation;
    let flip_h = props.flip_h;
    let flip_v = props.flip_v;
    let crop = props.crop;
    let has_transform = rotation != Rotation::None || flip_h || flip_v;
    let rotation_label = match rotation {
        Rotation::None => None,
        Rotation::Cw90 => Some("90°"),
        Rotation::Cw180 => Some("180°"),
        Rotation::Cw270 => Some("270°"),
    };
    let crop_label = match crop {
        CropRatio::Original => None,
        CropRatio::Ratio16x9 => Some("16:9"),
        CropRatio::Ratio9x16 => Some("9:16"),
        CropRatio::Ratio1x1 => Some("1:1"),
        CropRatio::Ratio4x3 => Some("4:3"),
    };

    let loading_anim_id =
        ElementId::Name(SharedString::from(format!("thumb-loading-{}", props.label)));

    let stage_content = if let Some(render_image) = props.image {
        img(render_image)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else if props.loading {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .child(icon(IconKind::Film, 18.0, theme.accent.opacity(0.85)))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(Hsla::from(rgba(0xdbe2_f0b8)))
                    .child(props.placeholder),
            )
            .with_animation(
                loading_anim_id,
                Animation::new(Duration::from_millis(1200))
                    .repeat()
                    .with_easing(pulsating_between(0.45, 0.95)),
                |el, alpha| el.opacity(alpha),
            )
            .into_any_element()
    } else {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .child(icon(IconKind::Film, 18.0, Hsla::from(rgba(0x9aa4_b880))))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(Hsla::from(rgba(0xb4bd_d0a8)))
                    .child(props.placeholder),
            )
            .into_any_element()
    };

    let overlay = canvas(
        |_bounds, _window, _cx| (),
        move |bounds, _state, window, _cx| {
            paint_thumbnail_overlay(bounds, source_dims, rotation, crop, theme, window);
        },
    )
    .absolute()
    .inset_0()
    .size_full();

    div()
        .flex_1()
        .min_w_0()
        .h(px(110.0))
        .rounded(px(8.0))
        .overflow_hidden()
        .relative()
        .bg(stage_bg)
        .border_1()
        .border_color(theme.border)
        .child(stage_content)
        .child(overlay)
        .child(
            // Top-left label badge (Start / End)
            div()
                .absolute()
                .top(px(6.0))
                .left(px(6.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .bg(badge_bg)
                .border_1()
                .border_color(badge_border)
                .text_size(px(10.0))
                .line_height(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(badge_fg)
                .whitespace_nowrap()
                .child(props.label),
        )
        .when(has_transform, |el| {
            // Top-right transform indicator badge (rotation degrees + flip icons)
            el.child(
                div()
                    .absolute()
                    .top(px(6.0))
                    .right(px(6.0))
                    .px(px(5.5))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(badge_bg)
                    .border_1()
                    .border_color(theme.accent.opacity(0.75))
                    .flex()
                    .items_center()
                    .gap(px(3.5))
                    .text_size(px(10.0))
                    .line_height(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(badge_fg)
                    .whitespace_nowrap()
                    .when_some(rotation_label, |pill, deg| pill.child(deg))
                    .when(flip_h, |pill| {
                        pill.child(icon(IconKind::FlipH, 10.5, theme.accent))
                    })
                    .when(flip_v, |pill| {
                        pill.child(icon(IconKind::FlipV, 10.5, theme.accent))
                    }),
            )
        })
        .when_some(crop_label, |el, ratio_text| {
            // Bottom-left crop ratio badge when crop is active
            el.child(
                div()
                    .absolute()
                    .bottom(px(6.0))
                    .left(px(6.0))
                    .px(px(5.5))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(badge_bg)
                    .border_1()
                    .border_color(theme.accent.opacity(0.75))
                    .font_family(MONOSPACE_FONT_FAMILY)
                    .text_size(px(9.5))
                    .line_height(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.accent_hover)
                    .whitespace_nowrap()
                    .child(ratio_text),
            )
        })
        .child(
            // Bottom-right monospace timestamp pill
            div()
                .absolute()
                .bottom(px(6.0))
                .right(px(6.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .bg(badge_bg)
                .border_1()
                .border_color(badge_border)
                .font_family(MONOSPACE_FONT_FAMILY)
                .text_size(px(10.5))
                .line_height(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(badge_fg)
                .whitespace_nowrap()
                .child(props.timestamp_text),
        )
        .into_any_element()
}

fn paint_thumbnail_overlay(
    stage_bounds: Bounds<Pixels>,
    source_dims: Option<(u32, u32)>,
    rotation: Rotation,
    crop: CropRatio,
    theme: Theme,
    window: &mut gpui::Window,
) {
    let stage_w = f32::from(stage_bounds.size.width);
    let stage_h = f32::from(stage_bounds.size.height);
    if stage_w <= 2.0 || stage_h <= 2.0 {
        return;
    }

    let (video_rect, crop_rect) =
        compute_crop_preview_rects(stage_bounds, source_dims, rotation, crop);

    let Some(crop_rect) = crop_rect else {
        // When rotated by 90/270 degrees without an active crop, show a subtle
        // dashed frame indicating the rotated output aspect ratio.
        if matches!(rotation, Rotation::Cw90 | Rotation::Cw270) {
            window.paint_quad(quad(
                video_rect,
                Corners::all(px(2.0)),
                transparent_black(),
                Edges::all(px(1.0)),
                theme.accent.opacity(0.55),
                BorderStyle::Dashed,
            ));
        }
        return;
    };

    let stage_left = f32::from(stage_bounds.origin.x);
    let stage_top = f32::from(stage_bounds.origin.y);
    let stage_right = stage_left + stage_w;
    let stage_bottom = stage_top + stage_h;

    let crop_left = f32::from(crop_rect.origin.x);
    let crop_top = f32::from(crop_rect.origin.y);
    let crop_w = f32::from(crop_rect.size.width);
    let crop_h = f32::from(crop_rect.size.height);
    let crop_right = crop_left + crop_w;
    let crop_bottom = crop_top + crop_h;

    let mask_color = black().opacity(0.62);

    // 4 dark translucent mask quads outside the centered target crop rect
    let top_h = (crop_top - stage_top).max(0.0);
    if top_h > 0.25 {
        window.paint_quad(fill(
            Bounds::new(
                point(px(stage_left), px(stage_top)),
                size(px(stage_w), px(top_h)),
            ),
            mask_color,
        ));
    }

    let bottom_h = (stage_bottom - crop_bottom).max(0.0);
    if bottom_h > 0.25 {
        window.paint_quad(fill(
            Bounds::new(
                point(px(stage_left), px(crop_bottom)),
                size(px(stage_w), px(bottom_h)),
            ),
            mask_color,
        ));
    }

    let left_w = (crop_left - stage_left).max(0.0);
    if left_w > 0.25 && crop_h > 0.25 {
        window.paint_quad(fill(
            Bounds::new(
                point(px(stage_left), px(crop_top)),
                size(px(left_w), px(crop_h)),
            ),
            mask_color,
        ));
    }

    let right_w = (stage_right - crop_right).max(0.0);
    if right_w > 0.25 && crop_h > 0.25 {
        window.paint_quad(fill(
            Bounds::new(
                point(px(crop_right), px(crop_top)),
                size(px(right_w), px(crop_h)),
            ),
            mask_color,
        ));
    }

    // Faint rule-of-thirds interior guides
    if crop_w > 12.0 && crop_h > 12.0 {
        let guide_color = white().opacity(0.24);
        for step in [1.0_f32 / 3.0, 2.0_f32 / 3.0] {
            let vx = crop_left + crop_w * step;
            window.paint_quad(fill(
                Bounds::new(point(px(vx - 0.5), px(crop_top)), size(px(1.0), px(crop_h))),
                guide_color,
            ));
            let hy = crop_top + crop_h * step;
            window.paint_quad(fill(
                Bounds::new(
                    point(px(crop_left), px(hy - 0.5)),
                    size(px(crop_w), px(1.0)),
                ),
                guide_color,
            ));
        }
    }

    // Bright 1.5px accent crop frame
    window.paint_quad(quad(
        crop_rect,
        Corners::all(px(1.5)),
        transparent_black(),
        Edges::all(px(1.5)),
        theme.accent_hover,
        BorderStyle::Solid,
    ));

    // Crisp viewfinder corner ticks
    let tick = crop_w.min(crop_h).min(18.0) * 0.35;
    if tick >= 3.0 {
        let tick_thickness = 2.0;
        let corner_color = theme.accent_fg.opacity(0.92);
        let corners = [
            (crop_left, crop_top, 1.0_f32, 1.0_f32),
            (crop_right, crop_top, -1.0_f32, 1.0_f32),
            (crop_left, crop_bottom, 1.0_f32, -1.0_f32),
            (crop_right, crop_bottom, -1.0_f32, -1.0_f32),
        ];
        for (cx, cy, dx, dy) in corners {
            let hx = if dx > 0.0 { cx } else { cx - tick };
            let hy = if dy > 0.0 { cy } else { cy - tick_thickness };
            window.paint_quad(fill(
                Bounds::new(point(px(hx), px(hy)), size(px(tick), px(tick_thickness))),
                corner_color,
            ));

            let vx = if dx > 0.0 { cx } else { cx - tick_thickness };
            let vy = if dy > 0.0 { cy } else { cy - tick };
            window.paint_quad(fill(
                Bounds::new(point(px(vx), px(vy)), size(px(tick_thickness), px(tick))),
                corner_color,
            ));
        }
    }
}

fn timeline_track_span(bounds: Bounds<Pixels>) -> (f32, f32) {
    let origin_x = f32::from(bounds.origin.x);
    let width = f32::from(bounds.size.width);
    if !origin_x.is_finite() || !width.is_finite() || width <= 0.0 {
        return (origin_x, 0.0);
    }
    if width <= TIMELINE_TRACK_INSET_PX * 2.0 + 1.0 {
        (origin_x, width)
    } else {
        (
            origin_x + TIMELINE_TRACK_INSET_PX,
            width - TIMELINE_TRACK_INSET_PX * 2.0,
        )
    }
}

fn quality_track_span(bounds: Bounds<Pixels>) -> (f32, f32) {
    let origin_x = f32::from(bounds.origin.x);
    let width = f32::from(bounds.size.width);
    if !origin_x.is_finite() || !width.is_finite() || width <= 0.0 {
        return (origin_x, 0.0);
    }
    if width <= QUALITY_THUMB_RADIUS_PX * 2.0 + 1.0 {
        (origin_x, width)
    } else {
        (
            origin_x + QUALITY_THUMB_RADIUS_PX,
            width - QUALITY_THUMB_RADIUS_PX * 2.0,
        )
    }
}

fn quality_ratio(percent: u8) -> f32 {
    let clamped = percent.clamp(MIN_CUSTOM_QUALITY, MAX_CUSTOM_QUALITY);
    let span = f32::from(MAX_CUSTOM_QUALITY - MIN_CUSTOM_QUALITY);
    (f32::from(clamped - MIN_CUSTOM_QUALITY) / span).clamp(0.0, 1.0)
}

fn normalized_trim_ratios(duration_secs: f64, start_secs: f64, end_secs: f64) -> (f64, f64) {
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return (0.0, 1.0);
    }
    let start = if start_secs.is_finite() {
        (start_secs / duration_secs).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let end = if end_secs.is_finite() {
        (end_secs / duration_secs).clamp(start, 1.0)
    } else {
        1.0
    };
    (start, end)
}

fn effective_source_aspect(source_dims: Option<(u32, u32)>, rotation: Rotation) -> f32 {
    let (w, h) = match source_dims {
        Some((w, h)) if w > 0 && h > 0 => (w as f32, h as f32),
        _ => (16.0, 9.0),
    };
    match rotation {
        Rotation::None | Rotation::Cw180 => w / h,
        Rotation::Cw90 | Rotation::Cw270 => h / w,
    }
}

fn crop_target_aspect(crop: CropRatio) -> Option<f32> {
    match crop {
        CropRatio::Original => None,
        CropRatio::Ratio16x9 => Some(16.0 / 9.0),
        CropRatio::Ratio9x16 => Some(9.0 / 16.0),
        CropRatio::Ratio1x1 => Some(1.0),
        CropRatio::Ratio4x3 => Some(4.0 / 3.0),
    }
}

fn fit_aspect_rect(container: Bounds<Pixels>, aspect: f32) -> Bounds<Pixels> {
    let origin_x = f32::from(container.origin.x);
    let origin_y = f32::from(container.origin.y);
    let cw = f32::from(container.size.width).max(0.0);
    let ch = f32::from(container.size.height).max(0.0);
    if cw <= 0.0 || ch <= 0.0 || !aspect.is_finite() || aspect <= 0.0 {
        return container;
    }

    let container_aspect = cw / ch;
    let (w, h) = if container_aspect > aspect {
        (ch * aspect, ch)
    } else {
        (cw, cw / aspect)
    };
    let x = origin_x + (cw - w) * 0.5;
    let y = origin_y + (ch - h) * 0.5;
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

fn compute_crop_preview_rects(
    stage_bounds: Bounds<Pixels>,
    source_dims: Option<(u32, u32)>,
    rotation: Rotation,
    crop: CropRatio,
) -> (Bounds<Pixels>, Option<Bounds<Pixels>>) {
    let video_aspect = effective_source_aspect(source_dims, rotation);
    let video_rect = fit_aspect_rect(stage_bounds, video_aspect);
    let crop_rect = crop_target_aspect(crop).map(|target| fit_aspect_rect(video_rect, target));
    (video_rect, crop_rect)
}

fn shift_lightness(color: Hsla, delta: f32) -> Hsla {
    Hsla {
        l: (color.l + delta).clamp(0.0, 1.0),
        ..color
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, point, px, size};

    use crate::{
        formats::{MAX_CUSTOM_QUALITY, MIN_CUSTOM_QUALITY},
        video_edit::{CropRatio, Rotation},
    };

    use super::{
        QUALITY_THUMB_RADIUS_PX, TIMELINE_TRACK_INSET_PX, TimelineHitZone,
        compute_crop_preview_rects, normalized_trim_ratios, quality_percent_for_x,
        timeline_hit_zone, timeline_ratio_for_x,
    };

    fn assert_close_f32(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-3,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_close_f64(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn timeline_ratio_for_x_maps_and_clamps_cleanly() {
        let bounds = Bounds::new(
            point(px(20.0), px(10.0)),
            size(px(200.0 + TIMELINE_TRACK_INSET_PX * 2.0), px(40.0)),
        );
        let track_left = 20.0 + TIMELINE_TRACK_INSET_PX;

        assert_close_f64(timeline_ratio_for_x(bounds, px(0.0)), 0.0);
        assert_close_f64(timeline_ratio_for_x(bounds, px(track_left)), 0.0);
        assert_close_f64(timeline_ratio_for_x(bounds, px(track_left + 50.0)), 0.25);
        assert_close_f64(timeline_ratio_for_x(bounds, px(track_left + 100.0)), 0.5);
        assert_close_f64(timeline_ratio_for_x(bounds, px(track_left + 200.0)), 1.0);
        assert_close_f64(timeline_ratio_for_x(bounds, px(track_left + 320.0)), 1.0);

        let zero_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(40.0)));
        assert_close_f64(timeline_ratio_for_x(zero_bounds, px(50.0)), 0.0);
        assert_close_f64(timeline_ratio_for_x(bounds, px(f32::NAN)), 0.0);
    }

    #[test]
    fn timeline_hit_zone_classifies_handles_range_and_outside() {
        let bounds = Bounds::new(
            point(px(10.0), px(0.0)),
            size(px(200.0 + TIMELINE_TRACK_INSET_PX * 2.0), px(40.0)),
        );
        let track_left = 10.0 + TIMELINE_TRACK_INSET_PX;

        // Range [0.2, 0.8] => start_x = track_left + 40, end_x = track_left + 160
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 10.0), 0.2, 0.8),
            TimelineHitZone::OutsideTrack
        );
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 36.0), 0.2, 0.8),
            TimelineHitZone::StartHandle
        );
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 40.0), 0.2, 0.8),
            TimelineHitZone::StartHandle
        );
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 100.0), 0.2, 0.8),
            TimelineHitZone::InsideRange
        );
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 160.0), 0.2, 0.8),
            TimelineHitZone::EndHandle
        );
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 165.0), 0.2, 0.8),
            TimelineHitZone::EndHandle
        );
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 190.0), 0.2, 0.8),
            TimelineHitZone::OutsideTrack
        );

        // Nearly touching handles pick whichever side is closer
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 98.0), 0.5, 0.51),
            TimelineHitZone::StartHandle
        );
        assert_eq!(
            timeline_hit_zone(bounds, px(track_left + 104.0), 0.5, 0.51),
            TimelineHitZone::EndHandle
        );

        let zero_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(40.0)));
        assert_eq!(
            timeline_hit_zone(zero_bounds, px(10.0), 0.0, 1.0),
            TimelineHitZone::OutsideTrack
        );
    }

    #[test]
    fn crop_preview_rects_match_source_aspect_rotation_and_crop() {
        let stage = Bounds::new(point(px(10.0), px(20.0)), size(px(240.0), px(110.0)));

        // Original landscape 16:9 has no crop rectangle
        let (video_rect, crop_none) = compute_crop_preview_rects(
            stage,
            Some((1920, 1080)),
            Rotation::None,
            CropRatio::Original,
        );
        assert!(crop_none.is_none());
        let expected_w = 110.0 * (16.0 / 9.0);
        assert_close_f32(f32::from(video_rect.size.width), expected_w);
        assert_close_f32(f32::from(video_rect.size.height), 110.0);
        assert_close_f32(
            f32::from(video_rect.origin.x),
            10.0 + (240.0 - expected_w) * 0.5,
        );
        assert_close_f32(f32::from(video_rect.origin.y), 20.0);

        // 1:1 square crop on 16:9 landscape fits full height and centers horizontally
        let (_, crop_sq) = compute_crop_preview_rects(
            stage,
            Some((1920, 1080)),
            Rotation::None,
            CropRatio::Ratio1x1,
        );
        let crop_sq = crop_sq.expect("1:1 crop rect");
        assert_close_f32(f32::from(crop_sq.size.width), 110.0);
        assert_close_f32(f32::from(crop_sq.size.height), 110.0);
        assert_close_f32(f32::from(crop_sq.origin.x), 10.0 + (240.0 - 110.0) * 0.5);
        assert_close_f32(f32::from(crop_sq.origin.y), 20.0);

        // 9:16 vertical crop on 16:9 landscape
        let (_, crop_vert) = compute_crop_preview_rects(
            stage,
            Some((1920, 1080)),
            Rotation::Cw180,
            CropRatio::Ratio9x16,
        );
        let crop_vert = crop_vert.expect("9:16 crop rect");
        let expected_vert_w = 110.0 * (9.0 / 16.0);
        assert_close_f32(f32::from(crop_vert.size.width), expected_vert_w);
        assert_close_f32(f32::from(crop_vert.size.height), 110.0);

        // 90° rotation swaps 1920x1080 into vertical 9:16, so a 16:9 crop fits width & letterboxes height
        let (rot_video, rot_crop_16x9) = compute_crop_preview_rects(
            stage,
            Some((1920, 1080)),
            Rotation::Cw90,
            CropRatio::Ratio16x9,
        );
        let rot_w = 110.0 * (9.0 / 16.0);
        assert_close_f32(f32::from(rot_video.size.width), rot_w);
        assert_close_f32(f32::from(rot_video.size.height), 110.0);
        let rot_crop_16x9 = rot_crop_16x9.expect("rotated 16:9 crop rect");
        let expected_crop_h = rot_w * (9.0 / 16.0);
        assert_close_f32(f32::from(rot_crop_16x9.size.width), rot_w);
        assert_close_f32(f32::from(rot_crop_16x9.size.height), expected_crop_h);
        assert_close_f32(
            f32::from(rot_crop_16x9.origin.y),
            20.0 + (110.0 - expected_crop_h) * 0.5,
        );

        // 4:3 crop with fallback dimensions (None => 16:9)
        let (_, crop_4x3) =
            compute_crop_preview_rects(stage, None, Rotation::None, CropRatio::Ratio4x3);
        let crop_4x3 = crop_4x3.expect("4:3 crop rect");
        assert_close_f32(f32::from(crop_4x3.size.width), 110.0 * (4.0 / 3.0));
        assert_close_f32(f32::from(crop_4x3.size.height), 110.0);
    }

    #[test]
    fn normalized_trim_ratios_handles_edge_and_non_finite_values() {
        let (s, e) = normalized_trim_ratios(10.0, 2.5, 7.5);
        assert_close_f64(s, 0.25);
        assert_close_f64(e, 0.75);

        // Zero or non-finite duration falls back safely to full [0, 1] span
        assert_eq!(normalized_trim_ratios(0.0, 1.0, 2.0), (0.0, 1.0));
        assert_eq!(normalized_trim_ratios(f64::NAN, 1.0, 2.0), (0.0, 1.0));

        // Inverted start/end clamps end >= start
        let (s, e) = normalized_trim_ratios(10.0, 8.0, 3.0);
        assert_close_f64(s, 0.8);
        assert_close_f64(e, 0.8);
    }

    #[test]
    fn quality_percent_for_x_maps_landmarks_and_clamps_cleanly() {
        let bounds = Bounds::new(
            point(px(20.0), px(4.0)),
            size(px(180.0 + QUALITY_THUMB_RADIUS_PX * 2.0), px(22.0)),
        );
        let track_left = 20.0 + QUALITY_THUMB_RADIUS_PX;

        // Left of track and left edge clamp to MIN_CUSTOM_QUALITY (10%)
        assert_eq!(quality_percent_for_x(bounds, px(0.0)), MIN_CUSTOM_QUALITY);
        assert_eq!(quality_percent_for_x(bounds, px(20.0)), MIN_CUSTOM_QUALITY);
        assert_eq!(
            quality_percent_for_x(bounds, px(track_left)),
            MIN_CUSTOM_QUALITY
        );

        // Exact landmarks and midpoint across the 90-point span (180px => 2px per 1%)
        assert_eq!(quality_percent_for_x(bounds, px(track_left + 80.0)), 50);
        assert_eq!(quality_percent_for_x(bounds, px(track_left + 90.0)), 55);
        assert_eq!(quality_percent_for_x(bounds, px(track_left + 130.0)), 75);
        assert_eq!(quality_percent_for_x(bounds, px(track_left + 160.0)), 90);

        // Right edge and beyond clamp to MAX_CUSTOM_QUALITY (100%)
        assert_eq!(
            quality_percent_for_x(bounds, px(track_left + 180.0)),
            MAX_CUSTOM_QUALITY
        );
        assert_eq!(
            quality_percent_for_x(bounds, px(track_left + 300.0)),
            MAX_CUSTOM_QUALITY
        );

        // Degenerate or non-finite inputs fall back safely to MIN_CUSTOM_QUALITY
        let zero_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(22.0)));
        assert_eq!(
            quality_percent_for_x(zero_bounds, px(50.0)),
            MIN_CUSTOM_QUALITY
        );
        assert_eq!(
            quality_percent_for_x(bounds, px(f32::NAN)),
            MIN_CUSTOM_QUALITY
        );

        // Very narrow bounds use full width without negative span
        let narrow = Bounds::new(point(px(10.0), px(0.0)), size(px(10.0), px(22.0)));
        assert_eq!(quality_percent_for_x(narrow, px(10.0)), MIN_CUSTOM_QUALITY);
        assert_eq!(quality_percent_for_x(narrow, px(15.0)), 55);
        assert_eq!(quality_percent_for_x(narrow, px(20.0)), MAX_CUSTOM_QUALITY);
    }
}
