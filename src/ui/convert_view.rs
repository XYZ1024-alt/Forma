use std::path::Path;

use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, Hsla, Stateful, Window, div, prelude::*, px,
};

use crate::{
    conversion::{BatchSummary, ConversionFailure},
    formats::{
        AUDIO_FORMATS, IMAGE_FORMATS, MediaKind, OutputFormat, QUALITY_PRESETS, VIDEO_FORMATS,
    },
};

use super::{
    AppError, AppState, ConvertFormatGroup, FormaApp, JobKind, SelectionError,
    i18n::{
        Strings, format_batch_progress, format_completed_count, format_failed_count,
        format_file_count, format_file_size, quality_preset_label, quality_preset_tooltip,
        truncate_filename,
    },
    icons::{self, IconKind},
    theme::Theme,
    widgets::{self, PillSize},
};

pub(super) fn render_convert_tab(
    app: &mut FormaApp,
    theme: &Theme,
    strings: Strings,
    _window: &mut Window,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    let can_start = !app.selected_files.is_empty() && app.selected_format.is_some();

    let top_sections = div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(render_file_queue_card(app, theme, strings, cx))
        .child(render_format_card(app, theme, strings, cx))
        .child(render_params_and_output_card(app, theme, strings, cx));

    let cta_button = widgets::primary_button("start-convert", strings.convert, can_start, theme)
        .w_full()
        .justify_center()
        .when(can_start, |button| {
            button.on_click(cx.listener(|this, _, _, cx| {
                this.start_conversion(cx);
            }))
        });

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(top_sections)
        .child(cta_button)
        .into_any_element()
}

pub(super) fn render_running_view(
    app: &mut FormaApp,
    theme: &Theme,
    strings: Strings,
    _window: &mut Window,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    let AppState::Running(running) = &app.state else {
        return div().into_any_element();
    };

    let (icon_kind, heading) = match running.kind {
        JobKind::Convert => (IconKind::Sparkles, strings.converting),
        JobKind::VideoEdit => (IconKind::Scissors, strings.exporting_clip),
    };
    let batch_badge = (running.total > 1).then(|| {
        let current_1based = running
            .current_index
            .saturating_add(1)
            .min(running.total.max(1));
        format_batch_progress(app.language, current_1based, running.total)
    });
    let file_name = truncate_filename(&display_file_name(&running.current_input), 42);
    let progress = running.progress;
    let percent_text = progress_percent(progress).map(|pct| format!("{pct}%"));
    let cancel_enabled = !running.cancelling;
    let cancel_label = if running.cancelling {
        strings.cancelling
    } else {
        strings.cancel
    };

    let card = widgets::card(theme)
        .w_full()
        .max_w(px(456.0))
        .p(px(22.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(14.0))
        .child(status_icon_badge(
            icon_kind,
            theme.accent,
            theme.accent_soft,
            theme.border,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .w_full()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(heading),
                        )
                        .when_some(batch_badge, |row, text| {
                            row.child(status_pill(text, theme.accent, theme.accent_soft))
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_center()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(file_name),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(widgets::shimmer_progress_bar(
                    "job-progress",
                    progress,
                    theme,
                ))
                .when_some(percent_text, |col, pct| {
                    col.child(
                        div()
                            .w_full()
                            .flex()
                            .justify_end()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_muted)
                            .child(pct),
                    )
                }),
        )
        .child(
            widgets::danger_button("cancel-job", cancel_label, cancel_enabled, theme)
                .min_w(px(120.0))
                .justify_center()
                .when(cancel_enabled, |button| {
                    button.on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_active_job(cx);
                    }))
                }),
        );

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
        .into_any_element()
}

pub(super) fn render_completed_view(
    app: &mut FormaApp,
    theme: &Theme,
    strings: Strings,
    _window: &mut Window,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    let AppState::Completed {
        kind,
        summary,
        action_error,
    } = &app.state
    else {
        return div().into_any_element();
    };

    let has_succeeded = !summary.succeeded.is_empty();
    let has_failed = !summary.failed.is_empty();
    let new_action_label = match kind {
        JobKind::Convert => strings.new_conversion,
        JobKind::VideoEdit => strings.new_edit,
    };

    let (badge_icon, badge_fg, badge_bg, heading) = if summary.cancelled {
        (
            IconKind::Alert,
            theme.warning,
            theme.warning_soft,
            strings.cancelled,
        )
    } else if !has_failed {
        (
            IconKind::Check,
            theme.success,
            theme.success_soft,
            strings.completed,
        )
    } else if has_succeeded {
        (
            IconKind::Alert,
            theme.warning,
            theme.warning_soft,
            strings.partially_completed,
        )
    } else {
        (
            IconKind::Alert,
            theme.danger,
            theme.danger_soft,
            strings.conversion_failed,
        )
    };

    let single_output_chip = (!summary.cancelled && !has_failed && summary.succeeded.len() == 1)
        .then(|| truncate_filename(&display_file_name(&summary.succeeded[0].1), 44));

    let completed_count_pill = if summary.cancelled {
        has_succeeded
            .then(|| format_completed_count(app.language, summary.succeeded.len(), summary.total))
    } else if !has_failed {
        (summary.succeeded.len() != 1)
            .then(|| format_completed_count(app.language, summary.succeeded.len(), summary.total))
    } else if has_succeeded {
        Some(format_completed_count(
            app.language,
            summary.succeeded.len(),
            summary.total,
        ))
    } else {
        None
    };

    let failed_count_pill =
        has_failed.then(|| format_failed_count(app.language, summary.failed.len()));

    let action_bar = div()
        .w_full()
        .pt(px(2.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .when(has_succeeded, |row| {
            row.child(
                widgets::primary_button("completed-open-folder", strings.open_folder, true, theme)
                    .flex_1()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_output_folder(cx);
                    })),
            )
        })
        .child(
            widgets::secondary_button("completed-reset", new_action_label, true, theme)
                .when(!has_succeeded, |button| button.flex_1())
                .justify_center()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_after_completed(cx);
                })),
        )
        .child(
            widgets::secondary_button("completed-close", strings.close, true, theme)
                .justify_center()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hide_window(cx);
                })),
        );

    let card = widgets::card(theme)
        .w_full()
        .max_w(px(476.0))
        .p(px(20.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.0))
        .child(status_icon_badge(
            badge_icon,
            badge_fg,
            badge_bg,
            theme.border,
        ))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .text_center()
                .child(heading),
        )
        .when_some(single_output_chip, |card, output_name| {
            card.child(
                div()
                    .max_w_full()
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(theme.surface_subtle)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(12.0))
                    .text_color(theme.text)
                    .truncate()
                    .child(output_name),
            )
        })
        .when(
            completed_count_pill.is_some() || failed_count_pill.is_some(),
            |card| {
                card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .when_some(completed_count_pill, |row, text| {
                            row.child(status_pill(text, theme.success, theme.success_soft))
                        })
                        .when_some(failed_count_pill, |row, text| {
                            row.child(status_pill(text, theme.danger, theme.danger_soft))
                        }),
                )
            },
        )
        .when(has_failed, |card| {
            card.child(render_failed_items_list(summary, strings, theme))
        })
        .when_some(action_error.as_deref(), |card, err| {
            card.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(theme.danger_soft)
                    .border_1()
                    .border_color(theme.danger)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .child(div().flex_shrink_0().child(icons::icon(
                        IconKind::Alert,
                        13.0,
                        theme.danger,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(11.0))
                            .text_color(theme.danger)
                            .whitespace_normal()
                            .child(err.to_owned()),
                    ),
            )
        })
        .child(action_bar);

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
        .into_any_element()
}

pub(super) fn render_error_view(
    app: &mut FormaApp,
    theme: &Theme,
    strings: Strings,
    _window: &mut Window,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    let AppState::Error(error) = &app.state else {
        return div().into_any_element();
    };

    let (heading, detail) = match error {
        AppError::Selection(selection_error) => {
            (selection_error_message(*selection_error, strings), None)
        }
        AppError::Conversion(failure) => (
            strings.conversion_failed,
            Some(failure_message(failure, &strings).to_owned()),
        ),
    };

    let card = widgets::card(theme)
        .w_full()
        .max_w(px(456.0))
        .p(px(22.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(14.0))
        .child(status_icon_badge(
            IconKind::Alert,
            theme.danger,
            theme.danger_soft,
            theme.border,
        ))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .text_center()
                .child(heading),
        )
        .when_some(detail, |card, text| {
            card.child(
                div()
                    .id("error-detail-scroll")
                    .w_full()
                    .max_h(px(140.0))
                    .overflow_y_scroll()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_subtle)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .whitespace_normal()
                    .child(text),
            )
        })
        .child(
            widgets::secondary_button("error-back", strings.back, true, theme)
                .min_w(px(120.0))
                .justify_center()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dismiss_error(cx);
                })),
        );

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
        .into_any_element()
}

fn render_file_queue_card(
    app: &FormaApp,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> AnyElement {
    if app.selected_files.is_empty() {
        return render_empty_dropzone(theme, strings, cx).into_any_element();
    }

    let count_text = format_file_count(app.language, app.selected_files.len());
    let media_kind = app.media_kind;

    let header = div()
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
                .gap(px(7.0))
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(count_text),
                )
                .when_some(media_kind, |row, kind| {
                    row.child(widgets::media_badge(kind, theme))
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .flex_shrink_0()
                .child(
                    compact_action_button("convert-add-files", strings.add_files, false, theme)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pick_convert_files(cx);
                        })),
                )
                .child(
                    compact_action_button("convert-clear-files", strings.clear, true, theme)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_convert_files(cx);
                        })),
                ),
        );

    let rows = app.selected_files.iter().enumerate().map(|(index, path)| {
        let size_bytes = app.file_sizes.get(index).copied().flatten();
        let display_name = truncate_filename(&display_file_name(path), 36);

        div()
            .id(("convert-file-row", index))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .bg(theme.surface_subtle)
            .border_1()
            .border_color(theme.border)
            .hover(|style| {
                style
                    .bg(theme.surface_elevated)
                    .border_color(theme.border_strong)
            })
            .when_some(media_kind, |row, kind| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .child(widgets::media_badge(kind, theme)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(theme.text)
                    .child(display_name),
            )
            .when_some(size_bytes, |row, bytes| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded(px(5.0))
                        .bg(theme.surface)
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .whitespace_nowrap()
                        .child(format_file_size(bytes)),
                )
            })
            .child(
                div()
                    .id(("convert-file-remove", index))
                    .flex_shrink_0()
                    .size(px(20.0))
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.danger_soft))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.remove_convert_file(index, cx);
                    }))
                    .child(icons::icon(IconKind::Close, 11.0, theme.text_muted)),
            )
    });

    let list_max_h =
        file_queue_max_height(active_lossy_format(app.media_kind, app.selected_format).is_some());

    widgets::card(theme)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(header)
        .child(
            div()
                .id("convert-file-list")
                .w_full()
                .max_h(px(list_max_h))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(rows),
        )
        .into_any_element()
}

fn render_empty_dropzone(
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Stateful<Div> {
    div()
        .id("convert-dropzone")
        .flex_1()
        .min_h(px(148.0))
        .w_full()
        .rounded(px(10.0))
        .bg(theme.surface)
        .border_1()
        .border_dashed()
        .border_color(theme.border_strong)
        .px(px(20.0))
        .py(px(16.0))
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .hover(|style| style.border_color(theme.accent).bg(theme.accent_soft))
        .on_click(cx.listener(|this, _, _, cx| {
            this.pick_convert_files(cx);
        }))
        .child(status_icon_badge(
            IconKind::Upload,
            theme.accent,
            theme.accent_soft,
            theme.border,
        ))
        .child(widgets::secondary_button(
            "convert-select-files-cta",
            strings.select_files,
            true,
            theme,
        ))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .text_center()
                .child(strings.drop_files_hint),
        )
}

fn render_format_card(
    app: &FormaApp,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let header = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(widgets::section_label(strings.output_format, theme))
        .when(app.media_kind == Some(MediaKind::Video), |row| {
            row.child(render_video_format_group_switch(
                app.convert_video_group,
                theme,
                strings,
                cx,
            ))
        });

    let body: AnyElement = match app.media_kind {
        None => div()
            .w_full()
            .h(px(30.0))
            .px(px(10.0))
            .rounded(px(7.0))
            .bg(theme.surface_subtle)
            .border_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .text_size(px(12.0))
            .text_color(theme.text_muted)
            .child(strings.select_format)
            .into_any_element(),
        Some(MediaKind::Image) => render_format_pill_row(
            "convert-img-fmt",
            IMAGE_FORMATS,
            app.selected_format,
            theme,
            cx,
        )
        .into_any_element(),
        Some(MediaKind::Audio) => render_format_pill_row(
            "convert-aud-fmt",
            AUDIO_FORMATS,
            app.selected_format,
            theme,
            cx,
        )
        .into_any_element(),
        Some(MediaKind::Video) => match app.convert_video_group {
            ConvertFormatGroup::Video => render_format_pill_row(
                "convert-vid-fmt",
                VIDEO_FORMATS,
                app.selected_format,
                theme,
                cx,
            )
            .into_any_element(),
            ConvertFormatGroup::AnimatedGif => {
                let selected = app.selected_format == Some(OutputFormat::Gif);
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(
                        widgets::pill_button(
                            "convert-vid-gif-fmt",
                            strings.animated_gif,
                            selected,
                            true,
                            PillSize::Md,
                            theme,
                        )
                        .justify_center()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_convert_format(OutputFormat::Gif, cx);
                        })),
                    )
                    .into_any_element()
            }
            ConvertFormatGroup::Audio => render_format_pill_row(
                "convert-vid-aud-fmt",
                AUDIO_FORMATS,
                app.selected_format,
                theme,
                cx,
            )
            .into_any_element(),
        },
    };

    widgets::card(theme)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(header)
        .child(body)
}

fn render_video_format_group_switch(
    active_group: ConvertFormatGroup,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let groups = [
        (
            "convert-group-video",
            ConvertFormatGroup::Video,
            strings.format_group_video,
        ),
        (
            "convert-group-gif",
            ConvertFormatGroup::AnimatedGif,
            strings.format_group_gif,
        ),
        (
            "convert-group-audio",
            ConvertFormatGroup::Audio,
            strings.format_group_audio,
        ),
    ];

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(7.0))
        .bg(theme.surface_subtle)
        .border_1()
        .border_color(theme.border)
        .children(groups.into_iter().map(|(id, group, label)| {
            let selected = active_group == group;
            div()
                .id(id)
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .cursor_pointer()
                .text_size(px(11.0))
                .whitespace_nowrap()
                .when(selected, |pill| {
                    pill.bg(theme.accent_soft)
                        .text_color(theme.accent)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!selected, |pill| {
                    pill.text_color(theme.text_muted)
                        .hover(|style| style.bg(theme.surface_elevated).text_color(theme.text))
                })
                .on_click(cx.listener(move |this, _, _, cx| match group {
                    ConvertFormatGroup::Video => {
                        this.convert_video_group = ConvertFormatGroup::Video;
                        if !this
                            .selected_format
                            .is_some_and(|fmt| VIDEO_FORMATS.contains(&fmt))
                        {
                            this.set_convert_format(VIDEO_FORMATS[0], cx);
                        } else {
                            cx.notify();
                        }
                    }
                    ConvertFormatGroup::AnimatedGif => {
                        this.convert_video_group = ConvertFormatGroup::AnimatedGif;
                        this.set_convert_format(OutputFormat::Gif, cx);
                    }
                    ConvertFormatGroup::Audio => {
                        this.convert_video_group = ConvertFormatGroup::Audio;
                        if !this
                            .selected_format
                            .is_some_and(|fmt| AUDIO_FORMATS.contains(&fmt))
                        {
                            this.set_convert_format(AUDIO_FORMATS[0], cx);
                        } else {
                            cx.notify();
                        }
                    }
                }))
                .child(label)
        }))
}

fn render_format_pill_row(
    id_prefix: &'static str,
    formats: &[OutputFormat],
    selected_format: Option<OutputFormat>,
    theme: &Theme,
    cx: &mut Context<FormaApp>,
) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .children(formats.iter().enumerate().map(|(index, &format)| {
            let selected = selected_format == Some(format);
            widgets::pill_button(
                (id_prefix, index),
                format.label(),
                selected,
                true,
                PillSize::Md,
                theme,
            )
            .flex_1()
            .justify_center()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_convert_format(format, cx);
            }))
        }))
}

fn render_params_and_output_card(
    app: &FormaApp,
    theme: &Theme,
    strings: Strings,
    cx: &mut Context<FormaApp>,
) -> Div {
    let active_lossy = active_lossy_format(app.media_kind, app.selected_format);
    let tooltip_theme = *theme;

    let quality_row = active_lossy.map(|(kind, format)| {
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .child(widgets::section_label(strings.quality, theme))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .children(QUALITY_PRESETS.iter().enumerate().map(|(index, &preset)| {
                        let selected = app.options.quality == preset;
                        let tooltip = quality_preset_tooltip(app.language, format, kind, preset);
                        widgets::pill_button(
                            ("convert-quality", index),
                            quality_preset_label(strings, format, preset),
                            selected,
                            true,
                            PillSize::Md,
                            theme,
                        )
                        .flex_1()
                        .justify_center()
                        .when_some(tooltip, |button, tip| {
                            button.tooltip(move |_window, cx| {
                                super::edit_view::text_tooltip(tip, tooltip_theme, cx)
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_convert_quality(preset, cx);
                        }))
                    })),
            )
    });

    let (dir_label, has_custom_dir) = match app.options.output_dir.as_deref() {
        Some(dir) => (truncate_filename(&display_dir_name(dir), 36), true),
        None => (strings.same_as_source.to_owned(), false),
    };

    let output_dir_row = div()
        .w_full()
        .when(active_lossy.is_some(), |row| {
            row.pt(px(9.0)).border_t_1().border_color(theme.border)
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(icons::icon(IconKind::Folder, 14.0, theme.text_muted))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .whitespace_nowrap()
                        .child(strings.output_dir),
                ),
        )
        .child(
            div()
                .id("convert-output-dir")
                .flex_1()
                .min_w(px(0.0))
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(7.0))
                .bg(theme.surface_subtle)
                .border_1()
                .border_color(theme.border)
                .cursor_pointer()
                .hover(|style| {
                    style
                        .bg(theme.surface_elevated)
                        .border_color(theme.border_strong)
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pick_output_dir(cx);
                }))
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(if has_custom_dir {
                            theme.text
                        } else {
                            theme.text_muted
                        })
                        .child(dir_label),
                ),
        )
        .when(has_custom_dir, |row| {
            row.child(
                compact_action_button("convert-reset-output-dir", strings.reset, false, theme)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.clear_output_dir(cx);
                    })),
            )
        });

    widgets::card(theme)
        .w_full()
        .flex()
        .flex_col()
        .when(active_lossy.is_some(), |card| card.gap(px(9.0)))
        .when_some(quality_row, |card, row| card.child(row))
        .child(output_dir_row)
}

fn render_failed_items_list(
    summary: &BatchSummary,
    strings: Strings,
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id("completed-failed-list")
        .w_full()
        .max_h(px(140.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(
            summary
                .failed
                .iter()
                .enumerate()
                .map(|(index, (path, failure))| {
                    let name = truncate_filename(&display_file_name(path), 40);
                    let detail = failure_message(failure, &strings).to_owned();

                    div()
                        .id(("completed-failed-item", index))
                        .w_full()
                        .flex_shrink_0()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(theme.surface_subtle)
                        .border_1()
                        .border_color(theme.border)
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text)
                                .child(name),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.0))
                                .text_size(px(11.0))
                                .text_color(theme.danger)
                                .whitespace_normal()
                                .child(detail),
                        )
                }),
        )
}

fn status_icon_badge(kind: IconKind, fg: Hsla, bg: Hsla, border: Hsla) -> Div {
    div()
        .size(px(44.0))
        .rounded(px(22.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .child(icons::icon(kind, 20.0, fg))
}

fn status_pill(text: impl Into<gpui::SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .whitespace_nowrap()
        .child(text.into())
}

fn compact_action_button(
    id: impl Into<ElementId>,
    label: &'static str,
    destructive: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let hover_bg = if destructive {
        theme.danger_soft
    } else {
        theme.surface_elevated
    };
    let hover_fg = if destructive {
        theme.danger
    } else {
        theme.text
    };
    let hover_border = if destructive {
        theme.danger
    } else {
        theme.border_strong
    };

    div()
        .id(id)
        .flex_shrink_0()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .bg(theme.surface_subtle)
        .border_1()
        .border_color(theme.border)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_muted)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(hover_bg)
                .border_color(hover_border)
                .text_color(hover_fg)
        })
        .child(label)
}

fn active_lossy_format(
    media_kind: Option<MediaKind>,
    format: Option<OutputFormat>,
) -> Option<(MediaKind, OutputFormat)> {
    media_kind
        .zip(format)
        .filter(|(kind, fmt)| fmt.supports_quality(*kind))
}

const fn file_queue_max_height(has_quality_row: bool) -> f32 {
    if has_quality_row { 152.0 } else { 180.0 }
}

fn display_file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn display_dir_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn selection_error_message(error: SelectionError, strings: Strings) -> &'static str {
    match error {
        SelectionError::NotAFile => strings.not_a_file,
        SelectionError::UnsupportedFormat => strings.unsupported_format,
        SelectionError::MixedMediaTypes => strings.mixed_media_types,
        SelectionError::SingleVideoOnly => strings.single_video_only,
        SelectionError::VideoOnly => strings.video_only,
    }
}

fn failure_message<'a>(failure: &'a ConversionFailure, strings: &'a Strings) -> &'a str {
    match failure {
        ConversionFailure::FfmpegNotFound => strings.ffmpeg_not_found,
        ConversionFailure::Other(message) => message.as_str(),
    }
}

fn progress_percent(progress: Option<f32>) -> Option<u32> {
    progress.map(|ratio| (ratio.clamp(0.0, 1.0) * 100.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::formats::{MediaKind, OutputFormat};

    use super::{
        active_lossy_format, display_dir_name, display_file_name, file_queue_max_height,
        progress_percent,
    };

    #[test]
    fn formats_progress_percentage_clamped() {
        assert_eq!(progress_percent(None), None);
        assert_eq!(progress_percent(Some(-0.2)), Some(0));
        assert_eq!(progress_percent(Some(0.424)), Some(42));
        assert_eq!(progress_percent(Some(1.5)), Some(100));
    }

    #[test]
    fn detects_active_lossy_formats_for_quality_row_visibility() {
        assert_eq!(active_lossy_format(None, None), None);
        assert_eq!(active_lossy_format(Some(MediaKind::Image), None), None);
        assert_eq!(
            active_lossy_format(Some(MediaKind::Image), Some(OutputFormat::Jpg)),
            Some((MediaKind::Image, OutputFormat::Jpg))
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Image), Some(OutputFormat::Webp)),
            Some((MediaKind::Image, OutputFormat::Webp))
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Image), Some(OutputFormat::Png)),
            None
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Image), Some(OutputFormat::Bmp)),
            None
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Image), Some(OutputFormat::Tiff)),
            None
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Image), Some(OutputFormat::Gif)),
            None
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Video), Some(OutputFormat::Mp4)),
            Some((MediaKind::Video, OutputFormat::Mp4))
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Video), Some(OutputFormat::Gif)),
            Some((MediaKind::Video, OutputFormat::Gif))
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Video), Some(OutputFormat::Wav)),
            None
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Audio), Some(OutputFormat::Mp3)),
            Some((MediaKind::Audio, OutputFormat::Mp3))
        );
        assert_eq!(
            active_lossy_format(Some(MediaKind::Audio), Some(OutputFormat::Flac)),
            None
        );
    }

    #[test]
    fn file_queue_gets_more_height_when_quality_row_is_hidden() {
        assert!(file_queue_max_height(false) > file_queue_max_height(true));
        assert_eq!(file_queue_max_height(false), 180.0);
        assert_eq!(file_queue_max_height(true), 152.0);
    }

    #[test]
    fn extracts_file_and_dir_display_names() {
        assert_eq!(
            display_file_name(Path::new("C:/media/clip_final.mp4")),
            "clip_final.mp4"
        );
        assert_eq!(display_dir_name(Path::new("C:/media/exports")), "exports");
    }
}
