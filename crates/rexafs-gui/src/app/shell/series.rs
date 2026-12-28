//! Series stage (operando / time-resolved): a sampled scan overview in
//! directory scans or named project series, using their recorded frame order.
//! Heatmap with a cursor row on the left, the cursor frame and a
//! trend on the right; the inspector carries the cursor readout, the trend
//! table and the batch / LCF-trend cards.

mod appearance;
pub(crate) mod fits;

use gpui::{
    ClickEvent, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
    relative,
};

use super::controls::{Tooltip, icon, icon_button};
use super::{MONO, button, chip, section_label, segment, segmented};
use crate::app::{
    FrameFirst, FrameJumpBack, FrameJumpFwd, FrameLast, FrameNext, FramePrev, SeriesSpace,
    StudioApp, TrendSource,
};
use crate::icons::Icon;

/// Validate a displayed frame number without silently rounding or clamping it.
fn frame_number(text: &str, frames: usize) -> Result<usize, String> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=frames).contains(n))
        .map(|n| n - 1)
        .ok_or_else(|| format!("Enter a whole frame number from 1 to {frames}."))
}

impl StudioApp {
    /// Display the source directory recorded by a portable project, rather than
    /// the private extraction-cache directory used to read its files.
    pub(crate) fn series_scan_label(&self, index: usize) -> String {
        let Some(scan) = self.catalog.scans.get(index) else {
            return "Select scan".into();
        };
        let file = self.catalog.path(scan.start);
        self.project_source_origins
            .get(&file)
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| scan.label.clone())
    }

    pub(crate) fn series_ready(&self) -> bool {
        self.operando.as_ref().is_some_and(|data| {
            data.scan_len > 0
                && match &data.source {
                    crate::app::OverviewSource::Scan { index, .. } => {
                        self.overview_series.is_none() && self.active_scan == Some(*index)
                    }
                    crate::app::OverviewSource::Series { id, .. } => {
                        self.overview_series.as_ref() == Some(id)
                    }
                }
        })
    }

    fn choose_series_scan(&mut self, scan: usize, cx: &mut Context<Self>) {
        let Some(source) = self.catalog.scans.get(scan) else {
            return;
        };
        if crate::app::active_scan_indices(&self.group_registry, source.start, source.len, 1)
            .is_empty()
        {
            return;
        }
        if self.overview_series.is_some() || self.active_scan != Some(scan) {
            self.operando = None;
            self.operando_plots = None;
            self.time_pos = 0;
            self.pending_time_pos = None;
        }
        self.overview_series = None;
        self.active_scan = Some(scan);
        self.ui.scan_picker = false;
        self.ensure_operando(cx);
        cx.notify();
    }

    fn series_scan_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let mut list = div()
            .id("series-scan-list")
            .w_full()
            .max_w(px(560.))
            .max_h(px(400.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();
        for (index, series) in self.measurements.archive.series.iter().enumerate() {
            list = list.child(
                button(
                    &t,
                    ("select-overview-series", index),
                    format!(
                        "{} · {}",
                        series.name,
                        crate::text::plural(series.frames.len(), "frame")
                    ),
                    false,
                )
                .w_full()
                .on_click(cx.listener(move |app, _, _, cx| app.choose_overview_series(index, cx))),
            );
        }
        for (index, scan) in self.catalog.scans.iter().enumerate() {
            let available =
                !crate::app::active_scan_indices(&self.group_registry, scan.start, scan.len, 1)
                    .is_empty();
            let label = self.series_scan_label(index);
            list = list.child(
                button(&t, ("select-series-scan", index), label, false)
                    .h(px(40.))
                    .w_full()
                    .gap_2()
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_color(t.text_muted)
                            .child(crate::text::plural(scan.len, "frame")),
                    )
                    .when(!available, |d| {
                        d.disabled(true)
                            .opacity(0.45)
                            .tab_stop(false)
                            .cursor_default()
                    })
                    .when(available, |d| {
                        d.on_click(
                            cx.listener(move |app, _, _, cx| app.choose_series_scan(index, cx)),
                        )
                    }),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p_4()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_size(px(16.)).child("Select series or scan"))
            .child(list)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button(&t, "series-from-marked", "Use marked groups", false).on_click(
                            cx.listener(|app, _, _, cx| app.create_series_from_selection(true, cx)),
                        ),
                    )
                    .child(
                        button(&t, "series-from-all", "Use all groups", false).on_click(
                            cx.listener(|app, _, _, cx| {
                                app.create_series_from_selection(false, cx)
                            }),
                        ),
                    ),
            )
            .child(
                button(&t, "series-import-scan", "Import…", false)
                    .on_click(cx.listener(|app, _, _, cx| app.open_folder(cx))),
            )
            .when(self.series_ready(), |d| {
                d.child(
                    button(&t, "series-cancel-picker", "Cancel", false).on_click(cx.listener(
                        |app, _, _, cx| {
                            app.ui.scan_picker = false;
                            cx.notify();
                        },
                    )),
                )
            })
    }

    /// "<scan> · N frames" · Refresh overview.
    pub(crate) fn series_inspector_header(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = self.theme;
        let label: SharedString = format!(
            "{} · {}",
            self.overview_label(),
            crate::text::plural(self.operando_scan_len().unwrap_or(0), "frame")
        )
        .into();
        div()
            .flex_none()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(11.5))
                    .text_color(t.text)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(label),
            )
            .child(
                icon_button(
                    &t,
                    "series-refresh",
                    Icon::Refresh,
                    "Refresh overview",
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| {
                    this.operando = None;
                    this.ensure_operando(cx);
                    cx.notify();
                })),
            )
    }

    pub(crate) fn series_overview_center(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = self.theme;
        if self.ui.scan_picker {
            return self.series_scan_picker(cx).into_any_element();
        }
        let bar = self.series_plot_bar(cx);
        if self.series_fits.view {
            let content = self.series_fit_center(cx);
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(bar)
                .child(content)
                .into_any_element();
        }
        let Some((heatmap, chik, trend)) = self
            .operando_plots
            .as_ref()
            .filter(|_| self.series_ready())
            .map(|p| (p.heatmap.clone(), p.chik.clone(), p.trend.clone()))
        else {
            let running = self.operando_running;
            let has_scan = self.active_scan.is_some() || self.overview_series.is_some();
            let can_select =
                !self.catalog.scans.is_empty() || !self.measurements.archive.series.is_empty();
            let has_groups = !self.catalog.is_empty() || !self.derived.is_empty();
            return div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .when(has_scan, |d| d.child(bar))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(
                            div()
                                .max_w(px(420.))
                                .text_center()
                                .text_size(px(12.))
                                .text_color(t.text_muted)
                                .child("A series is an ordered set of marked spectra, such as a temperature or time scan."),
                        )
                        .when(running, |d| d.child("Building overview…"))
                        .when(!running, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .justify_center()
                                    .gap_2()
                                    .child(
                                        button(
                                            &t,
                                            "series-select-scan",
                                            if can_select {
                                                "Select series or scan"
                                            } else if has_groups {
                                                "Use loaded groups"
                                            } else {
                                                "Import frames…"
                                            },
                                            true,
                                        )
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if can_select {
                                                app.ui.scan_picker = true;
                                                cx.notify();
                                            } else if has_groups {
                                                app.create_overview_from_groups(cx);
                                            } else {
                                                app.open_folder(cx);
                                            }
                                        })),
                                    )
                                    .child(
                                        button(&t, "series-live-empty", "Live acquisition…", false)
                                            .on_click(
                                                cx.listener(|app, _, _, cx| app.open_live(cx)),
                                            ),
                                    ),
                            )
                        })
                        .when(has_scan && !running, |d| {
                            d.child(
                                div()
                                    .max_w(px(540.))
                                    .text_size(px(11.))
                                    .text_color(t.warn)
                                    .child(self.status.clone()),
                            )
                        }),
                )
                .into_any_element();
        };
        let available = self.viewport_w
            - if self.data_panel_open {
                self.structure.settings.groups_panel_width()
            } else {
                0.
            }
            - if self.context_panel_open { 312. } else { 0. }
            - if self.assistant_host == super::assistant_shell::AssistantHost::Docked {
                self.structure.settings.assistant_panel_width
            } else {
                0.
            };
        let stacked = available < 700.;
        let navigation = self.series_frame_navigation(cx);
        let mut space_label: SharedString = match self.stage_view.series_space {
            SeriesSpace::Energy => "normalized μ(E)".into(),
            SeriesSpace::Flat => "flattened μ(E)".into(),
            SeriesSpace::K => crate::plotting::chik_label(self.series_display_kweight()).into(),
            SeriesSpace::R => "|χ(R)|".into(),
        };
        if self.series_display.difference {
            let reference = self
                .active_series_reference()
                .map(|r| r.frame)
                .or(self.series_display.pending_frame)
                .map_or("unavailable".into(), |i| (i + 1).to_string());
            space_label = format!("Δ {space_label} · ref {reference}").into();
        }
        let trend_name: SharedString = self.trend_snapshot_name().into();
        let heatmap_heading = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().flex_none().child("Heatmap"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(t.text_muted)
                    .child(space_label.clone()),
            )
            .child(self.series_appearance_buttons(cx))
            .child(self.plot_export_button(
                "series-map-export",
                super::plot_export::Target::SeriesMap,
                cx,
            ))
            .into_any_element();
        let card = |heading: gpui::AnyElement| {
            div()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(t.raised)
                .border_1()
                .border_color(t.border)
                .child(
                    div()
                        .flex_none()
                        .px_3()
                        .pt_2()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(heading),
                )
        };
        div()
            .id("operando-center")
            .key_context("Operando")
            .track_focus(&self.operando_focus)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    let handle = this.operando_focus.clone();
                    window.focus(&handle, cx);
                }),
            )
            .on_action(cx.listener(|this: &mut Self, _: &FramePrev, _w, cx| {
                this.step_time(-1, cx);
            }))
            .on_action(cx.listener(|this: &mut Self, _: &FrameNext, _w, cx| {
                this.step_time(1, cx);
            }))
            .on_action(cx.listener(|this: &mut Self, _: &FrameJumpBack, _w, cx| {
                this.step_time_percent(-1, cx);
            }))
            .on_action(cx.listener(|this: &mut Self, _: &FrameJumpFwd, _w, cx| {
                this.step_time_percent(1, cx);
            }))
            .on_action(cx.listener(|this: &mut Self, _: &FrameFirst, _w, cx| {
                this.set_time_pos(0, cx);
            }))
            .on_action(cx.listener(|this: &mut Self, _: &FrameLast, _w, cx| {
                let last = this
                    .operando_scan_len()
                    .map(|len| len.saturating_sub(1))
                    .unwrap_or(0);
                this.set_time_pos(last, cx);
            }))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .id("series-plots")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .when(stacked, |d| d.flex_col().overflow_y_scroll())
                    .gap_2()
                    .px_3()
                    .pt_2()
                    .pb_3()
                    .child(
                        card(heatmap_heading)
                            .flex_1()
                            .when(stacked, |d| {
                                d.flex_none().flex_basis(px(360.)).h(px(360.)).w_full()
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .min_w_0()
                                    .p_1()
                                    .relative()
                                    .child(heatmap)
                                    .child(self.measure_card(301, cx)),
                            )
                            .child(self.time_scrubber(cx))
                            .child(
                                div()
                                    .px_3()
                                    .pb_1()
                                    .font_family(MONO)
                                    .text_size(px(11.))
                                    .text_color(t.text_muted)
                                    .child(navigation),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when(stacked, |d| {
                                d.flex_none().flex_basis(px(560.)).h(px(560.)).w_full()
                            })
                            .child(
                                card(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(div().flex_1().child(format!(
                                            "Frame {} · {space_label}",
                                            self.time_pos + 1
                                        )))
                                        .child(self.plot_export_button(
                                            "series-frame-export",
                                            super::plot_export::Target::SeriesFrame,
                                            cx,
                                        ))
                                        .into_any_element(),
                                )
                                .flex_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .min_w_0()
                                        .p_1()
                                        .relative()
                                        .child(chik)
                                        .child(self.measure_card(302, cx)),
                                ),
                            )
                            .child(
                                card(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div().flex_1().child(format!("trend · {trend_name}")),
                                        )
                                        .child(self.plot_export_button(
                                            "series-trend-export",
                                            super::plot_export::Target::SeriesTrend,
                                            cx,
                                        ))
                                        .into_any_element(),
                                )
                                .flex_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .min_w_0()
                                        .p_1()
                                        .relative()
                                        .child(trend)
                                        .child(self.measure_card(303, cx)),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Mouse and keyboard entry use the same one-based numbering as the plots.
    fn series_frame_navigation(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::widgets::text_input::{InputEvent, TextInput};
        let t = self.theme;
        let frames = self.operando_scan_len().unwrap_or(0);
        if self.series_display.frame_field.is_none() {
            let field = cx.new(|cx| {
                let mut field = TextInput::new("Frame", (self.time_pos + 1).to_string(), t, cx);
                field.set_accessible_name("Go to frame");
                field
            });
            cx.subscribe(&field, |this, field, event, cx| {
                if let InputEvent::Committed(text) = event {
                    let frames = this.operando_scan_len().unwrap_or(0);
                    match frame_number(text, frames) {
                        Ok(position) => {
                            this.series_display.frame_error = None;
                            field.update(cx, |field, cx| field.set_error(false, cx));
                            this.set_time_pos(position, cx);
                        }
                        Err(error) => {
                            this.series_display.frame_error = Some(error);
                            field.update(cx, |field, cx| field.set_error(true, cx));
                            cx.notify();
                        }
                    }
                }
            })
            .detach();
            self.series_display.frame_field = Some(field);
            self.series_display.frame_field_position = self.time_pos;
        }
        let field = self.series_display.frame_field.clone().unwrap();
        if self.series_display.frame_field_position != self.time_pos {
            self.series_display.frame_field_position = self.time_pos;
            self.series_display.frame_error = None;
            field.update(cx, |field, cx| {
                field.set_text((self.time_pos + 1).to_string(), cx);
                field.set_error(false, cx);
            });
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        button(&t, "series-previous-frame", "Previous", false)
                            .disabled(self.time_pos == 0)
                            .when(self.time_pos == 0, |d| d.opacity(0.45))
                            .on_click(cx.listener(|this, _, _, cx| this.step_time(-1, cx))),
                    )
                    .child(div().text_size(px(11.)).child("Frame"))
                    .child(
                        div()
                            .id("series-frame-entry")
                            .w(px(58.))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(field),
                    )
                    .child(div().text_size(px(11.)).child(format!("/ {frames}")))
                    .child(
                        button(&t, "series-next-frame", "Next", false)
                            .disabled(self.time_pos + 1 >= frames)
                            .when(self.time_pos + 1 >= frames, |d| d.opacity(0.45))
                            .on_click(cx.listener(|this, _, _, cx| this.step_time(1, cx))),
                    ),
            )
            .when_some(self.series_display.frame_error.clone(), |d, error| {
                d.child(div().text_size(px(11.)).text_color(t.error).child(error))
            })
            .into_any_element()
    }

    fn series_plot_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let space = self.stage_view.series_space;
        let kw = self.series_display_kweight();
        let options: [(SeriesSpace, String); 4] = [
            (SeriesSpace::Energy, "norm μ(E)".into()),
            (SeriesSpace::Flat, "flat μ(E)".into()),
            (SeriesSpace::K, crate::plotting::chik_label(kw)),
            (SeriesSpace::R, "|χ(R)|".into()),
        ];
        let mut seg = segmented(&t);
        for (i, (sp, label)) in options.into_iter().enumerate() {
            seg = seg.child(
                segment(
                    &t,
                    SharedString::from(format!("series-space-{i}")),
                    label,
                    space == sp && !self.series_fits.view,
                    i == 0,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                    this.stage_view.series_space = sp;
                    this.series_fits.view = false;
                    this.rebuild_operando_plots(cx);
                    cx.notify();
                })),
            );
        }
        seg = seg.child(
            segment(&t, "series-space-fit", "Fit", self.series_fits.view, false).on_click(
                cx.listener(|app, _, _, cx| {
                    app.series_fits.view = true;
                    cx.notify();
                }),
            ),
        );
        div()
            .min_h(px(36.))
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .bg(t.surface)
            .border_b_1()
            .border_color(t.border)
            .flex_wrap()
            .child(
                button(&t, "series-change-scan", self.overview_label(), false)
                    .max_w(px(180.)).overflow_hidden().text_ellipsis()
                    .child(icon(&t, Icon::ChevronDown))
                    .on_click(cx.listener(|app, _, _, cx| { app.ui.scan_picker = true; cx.notify(); })),
            )
            .child(seg)
            .child(div().w(px(1.)).h(px(18.)).bg(t.border))
            .child(div().flex_1())
            .when(self.overview_series.is_none(), |d| d.child(
                chip(
                    &t,
                    "series-preview",
                    if self.batch_preview { "Sampled frames" } else { "All frames" },
                    self.batch_preview,
                )
                .on_click(
                    cx.listener(|this, _: &ClickEvent, _w, cx| this.toggle_batch_preview(cx)),
                ).tooltip(move |_, cx| cx.new(|_| Tooltip { theme: t, label: "Calculation scope. The overview is always sampled; All frames calculates every surviving frame.".into() }).into()),
            ))
            .child(button(&t, "series-add-trend", "Add trend…", true)
                .on_click(cx.listener(|app, _, window, cx| { app.begin_series_trend(cx); app.operando_focus.focus(window, cx); })))
            .child(button(&t, "series-results", "Results…", false)
                .on_click(cx.listener(|app, _, _, cx| app.series_results(cx))))
            .child(button(&t, "series-live", "Live…", false)
                .on_click(cx.listener(|app, _, _, cx| app.open_live(cx))))
            .child(icon_button(&t, "series-shortcuts", Icon::Help, "Click a heatmap row to jump. ←/→: frame; Shift+←/→: 1%; Home/End: first/last.", false))
    }

    fn time_scrubber(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const SEGMENTS: usize = 96;
        let t = self.theme;
        let frames = self.operando_scan_len().unwrap_or(0).max(1);
        let active_seg = if frames > 1 {
            self.time_pos * (SEGMENTS - 1) / (frames - 1)
        } else {
            0
        };
        let mut strip = div().flex().w_full().h(px(14.)).gap(px(1.)).px_3();
        for seg in 0..SEGMENTS {
            let frame = if SEGMENTS > 1 {
                seg * (frames - 1) / (SEGMENTS - 1)
            } else {
                0
            };
            strip = strip.child(
                div()
                    .id(("scrub", seg))
                    .flex_1()
                    .h_full()
                    .rounded_xs()
                    .bg(if seg == active_seg {
                        t.accent
                    } else {
                        t.border
                    })
                    .hover(|d| d.bg(t.text_muted))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        this.set_time_pos(frame, cx);
                    })),
            );
        }
        strip
    }

    fn trend_snapshot_name(&self) -> String {
        match &self.series_trend {
            TrendSource::Measurement(i) => self.measurement_trend_name(*i),
            TrendSource::E0 => "E₀ (eV)".into(),
            TrendSource::WhiteLine => "white line".into(),
            TrendSource::FitVar(name) => format!("fit · {name}"),
            TrendSource::Lcf(i) => self
                .series_lcf
                .as_ref()
                .and_then(|l| l.names.get(*i))
                .map(|n| format!("LCF · {n}"))
                .unwrap_or_else(|| "LCF".into()),
        }
    }

    // ---- inspector ----------------------------------------------------------

    pub(crate) fn series_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        if self.series_fits.view {
            return self.series_fit_inspector(cx);
        }
        let t = self.theme;
        div()
            .flex()
            .flex_col()
            .child(self.series_cursor_section(cx))
            .child(self.series_trends_section(cx))
            .when(self.overview_series.is_none(), |d| {
                d.child(self.series_lcf_section(cx))
                    .child(self.series_batch_section(cx))
            })
            .child(div().h(px(12.)).bg(t.surface))
            .into_any_element()
    }

    fn series_cursor_section(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let frames = self.operando_scan_len().unwrap_or(0);
        let pos = self.time_pos;
        let data = self.operando.as_ref();
        // A cursor readout must use the same exact frame as its spectrum.
        // Do not substitute a neighboring overview sample while it loads.
        let exact = data
            .and_then(|d| d.source.entry(pos))
            .and_then(|ix| self.cache.peek(&(ix, self.effective_fingerprint(ix))));
        let e0 = exact.and_then(|sp| sp.e0());
        let whiteline = exact.and_then(|sp| {
            let e0 = sp.e0()?;
            let energy = sp.energy.as_ref()?;
            let signal = sp.flat().or_else(|| sp.norm())?;
            let value = energy
                .iter()
                .zip(signal.iter())
                .filter(|(e, _)| **e >= e0 && **e <= e0 + 30.)
                .map(|(_, value)| *value)
                .fold(f64::NAN, f64::max);
            value.is_finite().then_some(value)
        });
        let fmt = |v: Option<f64>, d: usize, unit: &str| {
            v.filter(|v| v.is_finite())
                .map(|v| format!("{v:.d$}{unit}"))
                .unwrap_or("—".into())
        };
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        if frames > 0 {
            let frac = if frames > 1 {
                pos as f32 / (frames - 1) as f32
            } else {
                0.0
            };
            rows.push(
                div()
                    .mx_3()
                    .mt_1()
                    .h(px(4.))
                    .rounded_full()
                    .bg(t.border)
                    .child(div().h_full().w(relative(frac)).rounded_full().bg(t.accent))
                    .into_any_element(),
            );
        }
        rows.push(
            self.result_card(vec![
                ("Frame".into(), format!("{} / {frames}", pos + 1)),
                ("File".into(), self.current_group_label().to_string()),
                ("E₀".into(), fmt(e0, 1, " eV")),
                ("White line".into(), fmt(whiteline, 3, "")),
            ])
            .into_any_element(),
        );
        rows.push(
            div()
                .px_3()
                .pt_1()
                .flex()
                .gap_1()
                .child(
                    button(&t, "open-frame", "Open frame in Normalize", false).on_click(
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.open_frame_in_normalize(cx)
                        }),
                    ),
                )
                .into_any_element(),
        );
        self.section("Cursor", None, rows, cx)
    }

    fn series_trends_section(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let mut entries: Vec<(TrendSource, String, String, bool)> = vec![
            (
                TrendSource::E0,
                "Edge energy".into(),
                "overview".into(),
                true,
            ),
            (
                TrendSource::WhiteLine,
                "white line".into(),
                "overview".into(),
                true,
            ),
        ];
        for (i, run) in self
            .measurements
            .archive
            .runs
            .iter()
            .enumerate()
            .rev()
            .filter(|(i, _)| self.measurement_trend_matches(*i))
            .take(8)
        {
            let good = run.rows.iter().filter(|r| r.result.is_some()).count();
            entries.push((
                TrendSource::Measurement(i),
                format!("{} · #{}", run.definition.name, i + 1),
                format!("{good}/{}", run.rows.len()),
                true,
            ));
        }
        let batch_ok = self.active_batch_trend().is_some();
        if let Some(bf) = &self.batch_fit {
            for name in &bf.varying_names {
                entries.push((
                    TrendSource::FitVar(name.clone()),
                    name.clone(),
                    if batch_ok {
                        "batch fit".into()
                    } else {
                        "batch fit · stale".into()
                    },
                    batch_ok,
                ));
            }
        }
        let lcf_ok = self.active_series_lcf().is_some();
        if let Some(lcf) = &self.series_lcf {
            for (i, name) in lcf.names.iter().enumerate() {
                entries.push((
                    TrendSource::Lcf(i),
                    format!("LCF · {name}"),
                    if lcf_ok {
                        "LCF trend".into()
                    } else {
                        "LCF · stale".into()
                    },
                    lcf_ok,
                ));
            }
        }
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        for (i, (source, name, origin, ready)) in entries.into_iter().enumerate() {
            let on = self.series_trend == source;
            rows.push(
                crate::accessibility::Control::new(
                    div().id(("trend-row", i)),
                    name.clone(),
                    accesskit::Role::Button,
                )
                .tab_index(0)
                .key_context("Control")
                .disabled(!ready)
                .mx_2()
                .h(px(24.))
                .px_1p5()
                .flex()
                .items_center()
                .gap_2()
                .rounded_md()
                .cursor_pointer()
                .when(on, |d| {
                    d.bg(gpui::Rgba {
                        a: 0.14,
                        ..t.accent
                    })
                })
                .hover(|d| d.bg(t.raised))
                .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                    this.series_trend = source.clone();
                    this.rebuild_operando_trend(cx);
                    cx.notify();
                }))
                .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(if on {
                    t.accent
                } else {
                    t.border
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(if ready { t.text } else { t.text_muted })
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(if ready { t.text_muted } else { t.warn })
                        .child(origin),
                )
                .into_any_element(),
            );
        }
        let head = div()
            .px_3()
            .pt_3()
            .pb_1()
            .flex()
            .items_center()
            .gap_2()
            .child(section_label(&t, "Trends"))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(t.text_muted)
                    .child("Click to plot"),
            );
        div()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(t.border)
            .pb_2()
            .child(head)
            .children(rows)
    }

    fn series_lcf_section(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        let names: String = if self.selection.is_empty() {
            "mark the standards in the Groups panel".into()
        } else if self.selection.len() > 5 {
            format!("{} marked groups", self.selection.len())
        } else {
            self.selection
                .iter()
                .map(|&ix| self.entry_label(ix))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        rows.push(
            div()
                .px_3()
                .py_0p5()
                .text_size(px(11.))
                .text_color(t.text_muted)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(format!("standards: {names}"))
                .into_any_element(),
        );
        let label: SharedString = if self.lcf_running {
            let (done, total) = self.lcf_progress;
            format!("Cancel ({done}/{total})").into()
        } else {
            "Run LCF trend".into()
        };
        rows.push(
            div()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.))
                        .text_color(t.text_muted)
                        .child(format!(
                            "space {} · {}",
                            self.tools.lcf_space_label(),
                            if self.tools.lcf_sum_to_one {
                                "sum to one"
                            } else {
                                "free sum"
                            }
                        )),
                )
                .child(
                    button(
                        &t,
                        "lcf-run",
                        label,
                        !self.lcf_running && self.selection.len() >= 2,
                    )
                    .when(self.lcf_running, |d| {
                        d.border_color(t.error).text_color(t.error)
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| {
                        if this.lcf_running {
                            this.cancel_series_lcf(cx);
                        } else {
                            this.run_series_lcf(cx);
                        }
                    })),
                )
                .into_any_element(),
        );
        if self.lcf_running {
            let (done, total) = self.lcf_progress;
            let frac = if total > 0 {
                done as f32 / total as f32
            } else {
                0.0
            };
            rows.push(
                div()
                    .mx_3()
                    .h(px(4.))
                    .rounded_full()
                    .bg(t.border)
                    .child(div().h_full().w(relative(frac)).rounded_full().bg(t.accent))
                    .into_any_element(),
            );
        }
        if let Some(lcf) = &self.series_lcf {
            rows.push(
                div()
                    .px_3()
                    .py_0p5()
                    .text_size(px(11.))
                    .text_color(t.text_muted)
                    .child(format!(
                        "{} / {}{}",
                        lcf.rows.len(),
                        crate::text::plural(lcf.total, "frame"),
                        if lcf.cancelled { " · cancelled" } else { "" }
                    ))
                    .into_any_element(),
            );
        }
        self.section("LCF trend", None, rows, cx)
    }

    fn series_batch_section(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        rows.push(
            div()
                .px_3()
                .py_0p5()
                .text_size(px(11.))
                .text_color(t.text_muted)
                .child(self.batch_scope_line())
                .into_any_element(),
        );
        let can = self.fit_paths.iter().any(|p| p.spec.enabled);
        let label: SharedString = if self.batch_running {
            let (done, total) = self.batch_progress;
            format!("Cancel ({done}/{total})").into()
        } else {
            "Run batch fit".into()
        };
        rows.push(
            div()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.))
                        .text_color(t.text_muted)
                        .child(if can {
                            format!(
                                "{} paths · model from the Fit stage",
                                self.fit_paths.iter().filter(|p| p.spec.enabled).count()
                            )
                        } else {
                            "set up a model in the Fit stage first".into()
                        }),
                )
                .child(
                    button(&t, "series-batch", label, !self.batch_running && can)
                        .when(self.batch_running, |d| {
                            d.border_color(t.error).text_color(t.error)
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                            if this.batch_running {
                                this.cancel_batch_fit(cx);
                            } else if can {
                                this.run_batch_fit(cx);
                            }
                        })),
                )
                .into_any_element(),
        );
        if self.batch_running {
            let (done, total) = self.batch_progress;
            let frac = if total > 0 {
                done as f32 / total as f32
            } else {
                0.0
            };
            rows.push(
                div()
                    .mx_3()
                    .h(px(4.))
                    .rounded_full()
                    .bg(t.border)
                    .child(div().h_full().w(relative(frac)).rounded_full().bg(t.accent))
                    .into_any_element(),
            );
        }
        if let Some(bf) = &self.batch_fit {
            rows.push(
                div()
                    .px_3()
                    .py_0p5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(11.))
                    .text_color(t.text_muted)
                    .child(format!(
                        "{} / {} fitted · {} problems{}",
                        bf.rows.len(),
                        bf.total,
                        bf.problems.len(),
                        if bf.cancelled { " · cancelled" } else { "" }
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("series-show-fit")
                            .text_color(t.accent)
                            .cursor_pointer()
                            .hover(|d| d.text_color(t.text))
                            .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| {
                                this.stage_view.fit_show_batch = true;
                                this.set_stage(super::Stage::Fit, cx);
                            }))
                            .child("results table →"),
                    )
                    .into_any_element(),
            );
        }
        self.section("Batch fit", None, rows, cx)
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::frame_number;

    #[test]
    fn frame_entry_rejects_invalid_or_out_of_bounds_indices() {
        assert_eq!(frame_number("1", 5), Ok(0));
        assert_eq!(frame_number(" 5 ", 5), Ok(4));
        for text in [
            "",
            "auto",
            "0",
            "6",
            "-1",
            "2.5",
            "NaN",
            "184467440737095516160",
        ] {
            assert!(frame_number(text, 5).is_err(), "{text}");
        }
        assert!(frame_number("1", 0).is_err());
    }
}
