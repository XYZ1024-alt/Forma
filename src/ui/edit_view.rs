use std::{path::Path, rc::Rc};

use gpui::{
    AnyElement, AnyView, App, ClickEvent, Context, Div, FontWeight, Hsla, MouseButton,
    MouseDownEvent, Render, SharedString, Window, div, prelude::*, px,
};

use crate::{
    formats::{MediaKind, OutputFormat, QUALITY_PRESETS, VIDEO_FORMATS},
    video_edit::{
        CROP_RATIOS, CropRatio, ROTATIONS, Rotation, SPEED_PRESETS, SpeedPreset, VideoEditSettings,
        VideoMetadata, format_timestamp,
    },
};

use super::{
    ActiveSliderDrag, FormaApp, MONOSPACE_FONT_FAMILY, TimeField, UI_FONT_FAMILY,
    i18n::{
        Strings, format_file_size, quality_preset_label, quality_preset_tooltip, truncate_filename,
    },
    icons::{self, IconKind},
    theme::Theme,
    widgets::{self, PillSize, ThumbnailCardProps, TimelineProps, VolumeSliderProps},
};

struct TextTooltip {
    text: SharedString,
    bg: Hsla,
    border: Hsla,
    fg: Hsla,
}

impl Render for TextTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(7.0))
            .py(px(3.0))
            .rounded(px(5.0))
            .bg(self.bg)
            .border_1()
            .border_color(self.border)
            .font_family(UI_FONT_FAMILY)
            .text_size(px(11.0))
            .text_color(self.fg)
            .whitespace_nowrap()
            .shadow_sm()
            .child(self.text.clone())
    }
}

pub(super) fn text_tooltip(text: impl Into<SharedString>, theme: Theme, cx: &mut App) -> AnyView {
    let text = text.into();
    AnyView::from(cx.new(|_| TextTooltip {
        text,
        bg: theme.surface_elevated,
        border: theme.border_strong,
        fg: theme.text,
    }))
}

pub(super) fn render_edit_tab(
    app: &mut FormaApp,
    theme: &Theme,
    strings: Strings,
    _window: &mut Window,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    let content = if app.edit_file.is_none() {
        render_empty_state(theme, strings, cx)
    } else if app.edit_probing {
        render_probing_state(app, theme, strings, cx)
    } else if let (Some(file), Some(meta), Some(settings)) = (
        app.edit_file.as_deref(),
        app.edit_metadata.as_ref(),
        app.edit_settings.as_ref(),
    ) {
        render_loaded_studio(app, file, meta, settings, theme, strings, cx)
    } else {
        render_empty_state(theme, strings, cx)
    };

    div()
        .id("edit-body-scroll")
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .child(content)
        .into_any_element()
}

fn render_empty_state(theme: &Theme, strings: Strings, cx: &mut Context<FormaApp>) -> AnyElement {
    let hover_border = theme.accent;
    let hover_bg = theme.surface_elevated;

    div()
        .id("edit-empty-dropzone")
        .flex_1()
        .w_full()
        .rounded(px(12.0))
        .border_1()
        .border_dashed()
        .border_color(theme.border_strong)
        .bg(theme.surface)
        .p(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |style| style.border_color(hover_border).bg(hover_bg))
        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
            this.pick_edit_video(cx);
        }))
        .child(
            div()
                .size(px(52.0))
                .rounded_full()
                .bg(theme.accent_soft)
                .border_1()
                .border_color(theme.accent)
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(IconKind::Scissors, 24.0, theme.accent)),
        )
        .child(
            widgets::primary_button("edit-select-video", strings.select_video, true, theme)
                .px(px(20.0)),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .text_center()
                .child(strings.drop_video_hint),
        )
        .into_any_element()
}

fn render_probing_state(
    app: &FormaApp,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    let tooltip_theme = *theme;
    let file_name = app
        .edit_file
        .as_deref()
        .map(display_file_name)
        .unwrap_or_default();
    let display_name = truncate_filename(&file_name, 32);

    let header = widgets::card(theme)
        .w_full()
        .px(px(10.0))
        .py(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(widgets::media_badge(MediaKind::Video, theme))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .truncate()
                        .child(display_name),
                )
                .when_some(app.edit_file_size, |row, bytes| {
                    row.child(meta_chip(format_file_size(bytes), true, theme))
                }),
        )
        .child(
            widgets::icon_button("edit-probing-clear", IconKind::Close, false, theme)
                .w(px(24.0))
                .h(px(24.0))
                .tooltip(move |_window, cx| text_tooltip(strings.clear, tooltip_theme, cx))
                .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.clear_edit_video(cx);
                })),
        );

    let probing_card = widgets::card(theme)
        .flex_1()
        .w_full()
        .p(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.0))
        .child(
            div()
                .size(px(44.0))
                .rounded_full()
                .bg(theme.accent_soft)
                .border_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(IconKind::Film, 20.0, theme.accent)),
        )
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .text_center()
                .child(strings.probing_video),
        )
        .child(div().w(px(240.0)).child(widgets::shimmer_progress_bar(
            "probe-progress",
            None,
            theme,
        )));

    div()
        .flex_1()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(header)
        .child(probing_card)
        .into_any_element()
}

fn render_loaded_studio(
    app: &FormaApp,
    file: &Path,
    meta: &VideoMetadata,
    settings: &VideoEditSettings,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(render_video_header_bar(file, meta, theme, strings, cx))
        .child(render_preview_and_timeline_card(
            app, meta, settings, theme, strings, cx,
        ))
        .child(render_control_deck(app, meta, settings, theme, strings, cx))
        .child(render_export_card(app, meta, settings, theme, strings, cx))
        .into_any_element()
}

fn render_video_header_bar(
    file: &Path,
    meta: &VideoMetadata,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let tooltip_theme = *theme;
    let display_name = truncate_filename(&display_file_name(file), 26);
    let dims_label = meta
        .width
        .zip(meta.height)
        .map(|(width, height)| format!("{width}×{height}"));

    let audio_chip = if meta.has_audio {
        meta_chip(strings.has_audio, false, theme)
    } else {
        div()
            .flex_shrink_0()
            .px(px(5.0))
            .py(px(1.5))
            .rounded(px(4.0))
            .bg(theme.warning_soft)
            .border_1()
            .border_color(theme.border)
            .text_size(px(10.5))
            .text_color(theme.warning)
            .whitespace_nowrap()
            .child(strings.no_audio)
    };

    widgets::card(theme)
        .w_full()
        .px(px(10.0))
        .py(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(widgets::media_badge(MediaKind::Video, theme))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .truncate()
                        .child(display_name),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .child(meta_chip(format_timestamp(meta.duration_secs), true, theme))
                        .when_some(dims_label, |row, dims| {
                            row.child(meta_chip(dims, true, theme))
                        })
                        .child(audio_chip),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                .child(
                    widgets::icon_button("edit-pick-video", IconKind::Folder, false, theme)
                        .w(px(24.0))
                        .h(px(24.0))
                        .tooltip(move |_window, cx| {
                            text_tooltip(strings.select_video, tooltip_theme, cx)
                        })
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            this.pick_edit_video(cx);
                        })),
                )
                .child(
                    widgets::icon_button("edit-clear-video", IconKind::Trash, false, theme)
                        .w(px(24.0))
                        .h(px(24.0))
                        .tooltip(move |_window, cx| text_tooltip(strings.clear, tooltip_theme, cx))
                        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            this.clear_edit_video(cx);
                        })),
                ),
        )
}

fn render_preview_and_timeline_card(
    app: &FormaApp,
    meta: &VideoMetadata,
    settings: &VideoEditSettings,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let tooltip_theme = *theme;
    let (start_secs, end_secs) = settings.clamped_range(meta.duration_secs);
    let source_dims = meta.width.zip(meta.height);
    let start_placeholder = if app.edit_start_thumb_loading {
        strings.preview_loading
    } else {
        strings.preview_unavailable
    };
    let end_placeholder = if app.edit_end_thumb_loading {
        strings.preview_loading
    } else {
        strings.preview_unavailable
    };

    let dragging_start = matches!(app.active_drag, Some(ActiveSliderDrag::TrimStart));
    let dragging_end = matches!(app.active_drag, Some(ActiveSliderDrag::TrimEnd));
    let dragging_range = matches!(app.active_drag, Some(ActiveSliderDrag::TrimRange { .. }));

    let speed_changed = settings.speed != SpeedPreset::X1;
    let duration_label = format_clip_duration_label(start_secs, end_secs, settings, meta);
    let has_trim = settings.has_trim(meta.duration_secs);

    let previews_row = div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(10.0))
        .child(widgets::render_thumbnail_card(ThumbnailCardProps {
            label: SharedString::from(strings.trim_start),
            timestamp_text: SharedString::from(format_timestamp(start_secs)),
            image: app.edit_start_thumb.clone(),
            loading: app.edit_start_thumb_loading,
            placeholder: SharedString::from(start_placeholder),
            source_dims,
            rotation: settings.rotation,
            flip_h: settings.flip_horizontal,
            flip_v: settings.flip_vertical,
            crop: settings.crop,
            theme,
        }))
        .child(widgets::render_thumbnail_card(ThumbnailCardProps {
            label: SharedString::from(strings.trim_end),
            timestamp_text: SharedString::from(format_timestamp(end_secs)),
            image: app.edit_end_thumb.clone(),
            loading: app.edit_end_thumb_loading,
            placeholder: SharedString::from(end_placeholder),
            source_dims,
            rotation: settings.rotation,
            flip_h: settings.flip_horizontal,
            flip_v: settings.flip_vertical,
            crop: settings.crop,
            theme,
        }));

    let timeline_row = div()
        .id("edit-trim-timeline")
        .w_full()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.begin_timeline_mouse_down(event.position, cx);
            }),
        )
        .child(widgets::render_trim_timeline(TimelineProps {
            duration_secs: meta.duration_secs,
            start_secs,
            end_secs,
            hover_ratio: app.timeline_hover_ratio,
            dragging_start,
            dragging_end,
            dragging_range,
            bounds_cell: Rc::clone(&app.timeline_bounds),
            theme,
        }));

    let timecode_bar = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    widgets::timecode_box(
                        "trim-start-input",
                        strings.trim_start,
                        app.edit_start_text.clone(),
                        matches!(app.focused_time_field, Some(TimeField::Start)),
                        theme,
                    )
                    .on_click(cx.listener(
                        |this, _event: &ClickEvent, window, cx| {
                            this.focus_time_field(TimeField::Start, window, cx);
                        },
                    )),
                )
                .child(
                    widgets::timecode_box(
                        "trim-end-input",
                        strings.trim_end,
                        app.edit_end_text.clone(),
                        matches!(app.focused_time_field, Some(TimeField::End)),
                        theme,
                    )
                    .on_click(cx.listener(
                        |this, _event: &ClickEvent, window, cx| {
                            this.focus_time_field(TimeField::End, window, cx);
                        },
                    )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .flex_shrink_0()
                .child(
                    div()
                        .px(px(7.0))
                        .py(px(2.5))
                        .rounded(px(6.0))
                        .bg(if speed_changed {
                            theme.accent_soft
                        } else {
                            theme.surface_subtle
                        })
                        .border_1()
                        .border_color(if speed_changed {
                            theme.accent
                        } else {
                            theme.border
                        })
                        .font_family(MONOSPACE_FONT_FAMILY)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if speed_changed {
                            theme.accent
                        } else {
                            theme.text_muted
                        })
                        .whitespace_nowrap()
                        .child(duration_label),
                )
                .child(
                    widgets::icon_button("edit-reset-trim", IconKind::Refresh, false, theme)
                        .w(px(24.0))
                        .h(px(24.0))
                        .tooltip(move |_window, cx| text_tooltip(strings.reset, tooltip_theme, cx))
                        .when(!has_trim, |button| button.opacity(0.4).cursor_default())
                        .when(has_trim, |button| {
                            button.on_click(cx.listener(
                                |this, _event: &ClickEvent, _window, cx| {
                                    this.reset_trim(cx);
                                },
                            ))
                        }),
                ),
        );

    widgets::card(theme)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(previews_row)
        .child(timeline_row)
        .child(timecode_bar)
}

fn render_control_deck(
    app: &FormaApp,
    meta: &VideoMetadata,
    settings: &VideoEditSettings,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(8.0))
        .child(render_audio_speed_card(
            app, meta, settings, theme, strings, cx,
        ))
        .child(render_transform_crop_card(settings, theme, strings, cx))
}

fn render_audio_speed_card(
    app: &FormaApp,
    meta: &VideoMetadata,
    settings: &VideoEditSettings,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let has_audio = meta.has_audio;
    let volume_icon = if !has_audio || settings.muted || settings.volume_percent == 0 {
        IconKind::VolumeMute
    } else {
        IconKind::Volume
    };
    let volume_icon_color = if !has_audio {
        theme.text_disabled
    } else if settings.muted {
        theme.warning
    } else {
        theme.text_muted
    };

    let volume_readout = if has_audio {
        div()
            .min_w(px(32.0))
            .text_right()
            .font_family(MONOSPACE_FONT_FAMILY)
            .text_size(px(11.0))
            .text_color(if settings.muted {
                theme.text_disabled
            } else {
                theme.text
            })
            .whitespace_nowrap()
            .child(format_volume_label(
                settings.volume_percent,
                settings.muted,
                true,
                strings.no_audio,
            ))
    } else {
        div()
            .text_size(px(10.5))
            .text_color(theme.text_disabled)
            .whitespace_nowrap()
            .child(strings.no_audio)
    };

    let volume_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(icons::icon(volume_icon, 14.0, volume_icon_color))
        .child(
            div()
                .id("edit-volume-slider")
                .flex_1()
                .min_w(px(0.0))
                .when(has_audio, |slider| {
                    slider.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            this.begin_volume_mouse_down(event.position, cx);
                        }),
                    )
                })
                .when(!has_audio, |slider| slider.opacity(0.45))
                .child(widgets::render_volume_slider(VolumeSliderProps {
                    volume_percent: settings.volume_percent,
                    muted: settings.muted,
                    enabled: has_audio,
                    bounds_cell: Rc::clone(&app.volume_bounds),
                    theme,
                })),
        )
        .child(volume_readout)
        .child(
            widgets::pill_button(
                "edit-mute-toggle",
                strings.mute,
                has_audio && settings.muted,
                has_audio,
                PillSize::Sm,
                theme,
            )
            .px(px(6.0))
            .when(has_audio, |button| {
                button.on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.toggle_edit_mute(cx);
                }))
            }),
        );

    let speed_pills = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .children(SPEED_PRESETS.iter().enumerate().map(|(idx, &speed)| {
            widgets::pill_button(
                ("edit-speed", idx),
                speed.label(),
                settings.speed == speed,
                true,
                PillSize::Sm,
                theme,
            )
            .flex_1()
            .justify_center()
            .px(px(2.0))
            .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                this.set_edit_speed(speed, cx);
            }))
        }));

    let speed_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(px(10.5))
                .line_height(px(13.0))
                .text_color(theme.text_muted)
                .child(strings.speed),
        )
        .child(speed_pills);

    widgets::card(theme)
        .flex_1()
        .min_w(px(0.0))
        .px(px(9.0))
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(widgets::section_label(strings.audio_and_speed, theme))
        .child(volume_row)
        .child(speed_section)
}

fn render_transform_crop_card(
    settings: &VideoEditSettings,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let rotation_pills = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .children(ROTATIONS.iter().enumerate().map(|(idx, &rotation)| {
            widgets::pill_button(
                ("edit-rotate", idx),
                rotation_label(rotation, strings),
                settings.rotation == rotation,
                true,
                PillSize::Sm,
                theme,
            )
            .flex_1()
            .justify_center()
            .px(px(2.0))
            .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                this.set_edit_rotation(rotation, cx);
            }))
        }));

    let flip_h_button = render_flip_toggle_pill(
        "edit-flip-h",
        IconKind::FlipH,
        strings.flip_h,
        settings.flip_horizontal,
        theme,
    )
    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
        this.toggle_edit_flip_h(cx);
    }));

    let flip_v_button = render_flip_toggle_pill(
        "edit-flip-v",
        IconKind::FlipV,
        strings.flip_v,
        settings.flip_vertical,
        theme,
    )
    .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
        this.toggle_edit_flip_v(cx);
    }));

    let transform_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(rotation_pills)
        .child(
            div()
                .w(px(1.0))
                .h(px(14.0))
                .bg(theme.border)
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .flex_shrink_0()
                .child(flip_h_button)
                .child(flip_v_button),
        );

    let crop_pills = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .children(CROP_RATIOS.iter().enumerate().map(|(idx, &crop)| {
            widgets::pill_button(
                ("edit-crop", idx),
                crop_label(crop, strings),
                settings.crop == crop,
                true,
                PillSize::Sm,
                theme,
            )
            .px(px(5.0))
            .when(crop != CropRatio::Original, |button| {
                button.flex_1().justify_center().px(px(2.0))
            })
            .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                this.set_edit_crop(crop, cx);
            }))
        }));

    let crop_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(px(10.5))
                .line_height(px(13.0))
                .text_color(theme.text_muted)
                .child(strings.crop),
        )
        .child(crop_pills);

    widgets::card(theme)
        .flex_1()
        .min_w(px(0.0))
        .px(px(9.0))
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(widgets::section_label(strings.transform_and_crop, theme))
        .child(transform_row)
        .child(crop_section)
}

fn render_flip_toggle_pill(
    id: &'static str,
    icon_kind: IconKind,
    tooltip_label: &'static str,
    active: bool,
    theme: &Theme,
) -> gpui::Stateful<Div> {
    let tooltip_theme = *theme;
    let icon_color = if active {
        theme.accent
    } else {
        theme.text_muted
    };
    let hover_bg = if active {
        theme.accent_soft
    } else {
        theme.surface_elevated
    };
    let hover_border = if active {
        theme.accent
    } else {
        theme.border_strong
    };

    div()
        .id(id)
        .w(px(28.0))
        .h(px(23.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(if active { theme.accent } else { theme.border })
        .bg(if active {
            theme.accent_soft
        } else {
            theme.surface_subtle
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).border_color(hover_border))
        .tooltip(move |_window, cx| text_tooltip(tooltip_label, tooltip_theme, cx))
        .child(icons::icon(icon_kind, 13.0, icon_color))
}

fn render_export_card(
    app: &FormaApp,
    meta: &VideoMetadata,
    settings: &VideoEditSettings,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let tooltip_theme = *theme;
    let can_copy = settings.can_stream_copy(meta);
    let uses_copy = settings.uses_stream_copy(meta);
    let can_export = settings.is_valid_range(meta.duration_secs) && !app.edit_probing;

    let format_column = div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(px(10.5))
                .line_height(px(13.0))
                .text_color(theme.text_muted)
                .whitespace_nowrap()
                .child(strings.output_format),
        )
        .child(
            div()
                .h(px(24.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .children(VIDEO_FORMATS.iter().enumerate().map(|(idx, &format)| {
                    let is_source = format == meta.source_format;
                    let label = source_tagged_format_label(format, meta.source_format);
                    widgets::pill_button(
                        ("edit-format", idx),
                        label,
                        settings.output_format == format,
                        true,
                        PillSize::Sm,
                        theme,
                    )
                    .h(px(24.0))
                    .px(px(6.5))
                    .when(is_source, |pill| {
                        pill.tooltip(move |_window, cx| {
                            text_tooltip(strings.original_tag, tooltip_theme, cx)
                        })
                    })
                    .on_click(cx.listener(
                        move |this, _event: &ClickEvent, _window, cx| {
                            this.set_edit_format(format, cx);
                        },
                    ))
                })),
        );

    let quality_control: AnyElement = if uses_copy {
        div()
            .h(px(24.0))
            .px(px(9.0))
            .rounded(px(6.0))
            .bg(theme.success_soft)
            .border_1()
            .border_color(theme.success.opacity(0.45))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.success)
            .whitespace_nowrap()
            .child(icons::icon(IconKind::Check, 11.5, theme.success))
            .child(strings.lossless_copy)
            .into_any_element()
    } else {
        div()
            .h(px(24.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .children(QUALITY_PRESETS.iter().enumerate().map(|(idx, &quality)| {
                let tooltip = quality_preset_tooltip(
                    app.language,
                    settings.output_format,
                    MediaKind::Video,
                    quality,
                );
                widgets::pill_button(
                    ("edit-quality", idx),
                    quality_preset_label(strings, settings.output_format, quality),
                    settings.quality == quality,
                    true,
                    PillSize::Sm,
                    theme,
                )
                .h(px(24.0))
                .px(px(7.0))
                .when_some(tooltip, |pill, tip| {
                    pill.tooltip(move |_window, cx| text_tooltip(tip, tooltip_theme, cx))
                })
                .on_click(cx.listener(
                    move |this, _event: &ClickEvent, _window, cx| {
                        this.set_edit_quality(quality, cx);
                    },
                ))
            }))
            .into_any_element()
    };

    let quality_column = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(3.0))
        .child(
            div()
                .text_size(px(10.5))
                .line_height(px(13.0))
                .text_color(theme.text_muted)
                .whitespace_nowrap()
                .child(strings.quality),
        )
        .child(quality_control);

    let top_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(format_column)
        .child(
            div()
                .w(px(1.0))
                .h(px(36.0))
                .bg(theme.border)
                .flex_shrink_0(),
        )
        .child(quality_column);

    let custom_output_dir = settings
        .output_dir
        .as_deref()
        .or(app.options.output_dir.as_deref());
    let output_dir_label = custom_output_dir
        .map(|dir| truncate_filename(&display_dir_name(dir), 20))
        .unwrap_or_else(|| strings.same_as_source.to_owned());
    let has_custom_dir = custom_output_dir.is_some();
    let folder_hover_bg = theme.surface_elevated;
    let folder_hover_border = theme.border_strong;

    let output_dir_chip = div()
        .id("edit-output-dir-chip")
        .max_w(px(180.0))
        .h(px(22.0))
        .px(px(7.0))
        .rounded(px(6.0))
        .bg(theme.surface_subtle)
        .border_1()
        .border_color(if has_custom_dir {
            theme.border_strong
        } else {
            theme.border
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .cursor_pointer()
        .hover(move |style| style.bg(folder_hover_bg).border_color(folder_hover_border))
        .on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
            this.pick_output_dir(cx);
        }))
        .child(icons::icon(
            IconKind::Folder,
            12.0,
            if has_custom_dir {
                theme.accent
            } else {
                theme.text_muted
            },
        ))
        .child(
            div()
                .flex_shrink()
                .min_w(px(0.0))
                .text_size(px(11.0))
                .text_color(if has_custom_dir {
                    theme.text
                } else {
                    theme.text_muted
                })
                .truncate()
                .child(output_dir_label),
        );

    let middle_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .flex_shrink_0()
                .child(
                    widgets::switch_toggle(
                        "fast-lossless",
                        uses_copy,
                        can_copy,
                        strings.fast_lossless_trim,
                        theme,
                    )
                    .when(can_copy, |toggle| {
                        toggle.on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            this.toggle_edit_fast_lossless(cx);
                        }))
                    }),
                )
                .when(!can_copy, |row| {
                    row.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(theme.surface_subtle)
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(10.0))
                            .text_color(theme.text_disabled)
                            .whitespace_nowrap()
                            .child(strings.reencode_required),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .min_w(px(0.0))
                .child(output_dir_chip)
                .when(has_custom_dir, |row| {
                    row.child(
                        widgets::icon_button(
                            "edit-reset-output-dir",
                            IconKind::Close,
                            false,
                            theme,
                        )
                        .w(px(22.0))
                        .h(px(22.0))
                        .tooltip(move |_window, cx| text_tooltip(strings.reset, tooltip_theme, cx))
                        .on_click(cx.listener(
                            |this, _event: &ClickEvent, _window, cx| {
                                this.clear_output_dir(cx);
                            },
                        )),
                    )
                }),
        );

    let export_button =
        widgets::primary_button("start-video-edit", strings.export_clip, can_export, theme)
            .w_full()
            .h(px(32.0))
            .justify_center()
            .when(can_export, |button| {
                button.on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.start_video_edit(cx);
                }))
            });

    widgets::card(theme)
        .w_full()
        .px(px(10.0))
        .py(px(7.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(top_row)
        .child(middle_row)
        .child(export_button)
}

fn meta_chip(text: impl Into<SharedString>, monospace: bool, theme: &Theme) -> Div {
    div()
        .flex_shrink_0()
        .px(px(5.0))
        .py(px(1.5))
        .rounded(px(4.0))
        .bg(theme.surface_subtle)
        .border_1()
        .border_color(theme.border)
        .when(monospace, |chip| chip.font_family(MONOSPACE_FONT_FAMILY))
        .text_size(px(10.5))
        .text_color(theme.text_muted)
        .whitespace_nowrap()
        .child(text.into())
}

fn rotation_label(rotation: Rotation, strings: Strings) -> &'static str {
    match rotation {
        Rotation::None => strings.rotate_0,
        Rotation::Cw90 => strings.rotate_90,
        Rotation::Cw180 => strings.rotate_180,
        Rotation::Cw270 => strings.rotate_270,
    }
}

fn crop_label(crop: CropRatio, strings: Strings) -> &'static str {
    match crop {
        CropRatio::Original => strings.crop_original,
        CropRatio::Ratio16x9 => strings.crop_16_9,
        CropRatio::Ratio9x16 => strings.crop_9_16,
        CropRatio::Ratio1x1 => strings.crop_1_1,
        CropRatio::Ratio4x3 => strings.crop_4_3,
    }
}

fn source_tagged_format_label(format: OutputFormat, source_format: OutputFormat) -> String {
    if format == source_format {
        format!("{}·", format.label())
    } else {
        format.label().to_owned()
    }
}

fn format_clip_duration_label(
    start_secs: f64,
    end_secs: f64,
    settings: &VideoEditSettings,
    meta: &VideoMetadata,
) -> String {
    let clip_secs = (end_secs - start_secs).max(0.0);
    if settings.speed == SpeedPreset::X1 {
        format_timestamp(clip_secs)
    } else {
        format!(
            "{} → {}",
            format_timestamp(clip_secs),
            format_timestamp(settings.expected_output_duration(meta))
        )
    }
}

fn format_volume_label(
    volume_percent: u16,
    muted: bool,
    has_audio: bool,
    no_audio_label: &str,
) -> String {
    if !has_audio {
        no_audio_label.to_owned()
    } else if muted {
        "0%".to_owned()
    } else {
        format!("{volume_percent}%")
    }
}

fn display_file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn display_dir_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::{
        formats::OutputFormat,
        video_edit::{SpeedPreset, VideoEditSettings, VideoMetadata},
    };

    use super::{
        display_dir_name, display_file_name, format_clip_duration_label, format_volume_label,
        source_tagged_format_label,
    };

    fn sample_metadata() -> VideoMetadata {
        VideoMetadata {
            duration_secs: 20.0,
            width: Some(1920),
            height: Some(1080),
            has_audio: true,
            source_format: OutputFormat::Mp4,
        }
    }

    #[test]
    fn clip_duration_label_shows_output_length_only_when_speed_changes() {
        let meta = sample_metadata();
        let mut settings = VideoEditSettings::for_metadata(&meta, None);
        settings.start_secs = 2.0;
        settings.end_secs = 12.0;

        assert_eq!(
            format_clip_duration_label(2.0, 12.0, &settings, &meta),
            "00:10.0"
        );

        settings.speed = SpeedPreset::X2;
        assert_eq!(
            format_clip_duration_label(2.0, 12.0, &settings, &meta),
            "00:10.0 → 00:05.0"
        );

        settings.speed = SpeedPreset::X05;
        assert_eq!(
            format_clip_duration_label(2.0, 12.0, &settings, &meta),
            "00:10.0 → 00:20.0"
        );
    }

    #[test]
    fn volume_label_handles_normal_muted_and_silent_tracks() {
        assert_eq!(format_volume_label(135, false, true, "No audio"), "135%");
        assert_eq!(format_volume_label(135, true, true, "No audio"), "0%");
        assert_eq!(format_volume_label(100, false, false, "无音轨"), "无音轨");
    }

    #[test]
    fn source_format_pill_tags_only_matching_format() {
        assert_eq!(
            source_tagged_format_label(OutputFormat::Mp4, OutputFormat::Mp4),
            "MP4·"
        );
        assert_eq!(
            source_tagged_format_label(OutputFormat::Mkv, OutputFormat::Mp4),
            "MKV"
        );
    }

    #[test]
    fn display_names_handle_nested_and_root_paths() {
        #[cfg(windows)]
        {
            assert_eq!(
                display_file_name(Path::new(r"C:\Videos\clip_demo.mp4")),
                "clip_demo.mp4"
            );
            assert_eq!(display_dir_name(Path::new(r"C:\Videos\Exports")), "Exports");
            assert_eq!(display_dir_name(Path::new(r"D:\")), r"D:\");
        }
        #[cfg(not(windows))]
        {
            assert_eq!(
                display_file_name(Path::new("/videos/clip_demo.mp4")),
                "clip_demo.mp4"
            );
            assert_eq!(display_dir_name(Path::new("/videos/Exports")), "Exports");
            assert_eq!(display_dir_name(Path::new("/")), "/");
        }
    }
}
