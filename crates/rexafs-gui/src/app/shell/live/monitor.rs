//! Live owns its display cursor; incoming scans never select the analyst's group.
use super::super::controls::{Tooltip, icon_button};
use super::ui::{channel_label, check};
use super::*;
use crate::icons::Icon;
use crate::{group_identity::GroupId, params::DerivedSpectrum};
use gpui::{AnyElement, Render, WeakEntity, Window};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LiveDisplay {
    Latest,
    Recent,
    Average,
    PeakFit,
    ExafsK,
    ExafsR,
}

struct LiveMonitorWindow {
    studio: WeakEntity<StudioApp>,
    session: GroupId,
}
impl Render for LiveMonitorWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.clone();
        let content = self
            .studio
            .update(cx, |app, cx| {
                if app
                    .live
                    .session
                    .and_then(|i| app.measurements.archive.live_sessions.get(i))
                    .is_some_and(|s| s.config.id == session)
                {
                    div()
                        .relative()
                        .size_full()
                        .child(app.live_monitor_content(true, cx))
                        .children(app.live_menu_overlay(true, cx))
                        .into_any_element()
                } else {
                    div()
                        .p_3()
                        .child("This Live session is closed.")
                        .into_any_element()
                }
            })
            .unwrap_or_else(|_| {
                div()
                    .p_3()
                    .child("Analysis window closed.")
                    .into_any_element()
            });
        crate::accessibility::root(content, "rexafs Live monitor")
    }
}

/// Count all issues, formatting only the details visible in the disclosure.
#[derive(Default)]
pub(super) struct LiveIssues {
    pub(super) count: usize,
    pub(super) messages: Vec<String>,
}

impl LiveIssues {
    pub(super) const LIMIT: usize = 20;
    fn record(&mut self, expanded: bool, message: impl FnOnce() -> String) {
        self.count += 1;
        if expanded && self.messages.len() < Self::LIMIT {
            self.messages.push(message());
        }
    }
}

/// Position among spectra on the chosen channel. File counts can differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LivePosition {
    pub(super) index: usize,
    pub(super) total: usize,
    pub(super) revised: bool,
}

impl LivePosition {
    pub(super) fn label(self, follow: bool) -> String {
        if follow {
            return format!("Latest · {}", self.total);
        }
        let mut label = format!("Held {}/{}", self.index + 1, self.total);
        let newer = self.total - self.index - 1;
        if newer > 0 {
            label.push_str(&format!(" · {newer} newer"));
        } else if self.revised {
            label.push_str(" · Average updated");
        }
        label
    }
}

/// Keep only the displayed scans while counting later arrivals. A running
/// average can receive a new revision without advancing to a new position.
fn cursor_window<'a>(
    groups: impl Iterator<Item = &'a DerivedSpectrum>,
    held: Option<&GroupId>,
    held_average: Option<&'a DerivedSpectrum>,
    recent: bool,
) -> Option<(
    LivePosition,
    std::collections::VecDeque<&'a DerivedSpectrum>,
)> {
    let limit = if recent { 5 } else { 1 };
    let mut window = std::collections::VecDeque::with_capacity(limit);
    let mut revised = false;
    let mut index = 0;
    let mut groups = groups.enumerate();
    for (i, group) in groups.by_ref() {
        index = i;
        if window.len() == limit {
            window.pop_front();
        }
        window.push_back(group);
        if held.is_some() && group.group_id.as_ref() == held {
            if let Some(snapshot) = held_average.filter(|g| g.group_id == group.group_id) {
                revised = snapshot.source != group.source;
                window.pop_back();
                window.push_back(snapshot);
            }
            break;
        }
    }
    if window.is_empty() {
        return None;
    }
    let total = index + 1 + groups.count();
    Some((
        LivePosition {
            index,
            total,
            revised,
        },
        window,
    ))
}

/// Build the curve revision key from borrowed displayed identities only.
/// Status counts and newly arrived background scans never invalidate a held curve.
fn curve_revision_key(
    session_id: &GroupId,
    display: LiveDisplay,
    channel: Option<&str>,
    displayed: &[&DerivedSpectrum],
    detail: &str,
) -> String {
    let mut key = format!("{session_id:?}|{display:?}|{channel:?}|{detail}");
    for group in displayed {
        use std::fmt::Write;
        let _ = write!(key, "|{:?}:{:?}", group.group_id, group.source);
    }
    key
}

impl LiveDisplay {
    // A trend has the same units in both comparison views. Only the curve
    // changes its axes when switching between k and R.
    fn axis_key(self, session: Option<&GroupId>, channel: Option<&str>, quantity: &str) -> String {
        let display = (quantity == "curve").then_some(self);
        format!("live:{session:?}:{display:?}:{channel:?}:{quantity}")
    }
}

impl StudioApp {
    fn live_axis_key(&self, quantity: &str) -> String {
        let session = self
            .live
            .session
            .and_then(|i| self.measurements.archive.live_sessions.get(i))
            .map(|s| &s.config.id);
        self.live
            .display
            .axis_key(session, self.live.channel.as_deref(), quantity)
    }

    pub(crate) fn restyle_live(&mut self, cx: &mut Context<Self>) {
        self.live.plot_key.clear();
        self.live.trend_key.clear();
        self.refresh_live_spectrum(cx);
    }
    fn live_channel(group: &DerivedSpectrum) -> &str {
        group
            .operation
            .as_ref()
            .and_then(|o| o.parameters["channel"].as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Signal")
    }
    fn live_uses_averages(&self) -> bool {
        self.live.display == LiveDisplay::Average
            || matches!(self.live.display, LiveDisplay::ExafsK | LiveDisplay::ExafsR)
                && self.live.session.is_some_and(|i| {
                    self.measurements.archive.live_sessions[i].config.merge != LiveMerge::Individual
                })
    }
    fn live_cursor_groups(&self) -> impl Iterator<Item = &DerivedSpectrum> {
        let session = self
            .live
            .session
            .and_then(|i| self.measurements.archive.live_sessions.get(i));
        let averages = self.live_uses_averages();
        let selected = move |g: &&DerivedSpectrum| {
            g.group_id.is_some()
                && self
                    .live
                    .channel
                    .as_deref()
                    .is_none_or(|c| Self::live_channel(g) == c)
        };
        // Batches can be replaced or restored out of order. Individual scans
        // are already in sequence and stream directly from the series.
        let mut batches = Vec::new();
        if let Some(session) = session.filter(|_| averages) {
            let id = serde_json::json!(session.config.id);
            for group in self.derived.iter().filter(selected) {
                if let Some(op) = &group.operation
                    && op.tool == "Live average"
                    && op.parameters["session_id"] == id
                {
                    batches.push((op.parameters["batch"].as_u64().unwrap_or(0), group));
                }
            }
            batches.sort_by_key(|(batch, _)| *batch);
        }
        let scans = session
            .filter(|_| !averages)
            .and_then(|s| {
                self.measurements
                    .archive
                    .series
                    .iter()
                    .find(|series| series.id == s.series)
            })
            .into_iter()
            .flat_map(|series| &series.frames)
            .filter_map(move |frame| self.group_registry.index(&frame.group))
            .filter_map(move |i| self.derived.get(i.checked_sub(crate::app::DERIVED_BASE)?))
            .filter(selected);
        batches.into_iter().map(|(_, group)| group).chain(scans)
    }
    pub(super) fn hold_live_latest(&mut self) {
        let latest = self.live_cursor_groups().last();
        let id = latest.and_then(|g| g.group_id.clone());
        let average = self.live_uses_averages().then(|| latest.cloned()).flatten();
        self.live.held_frame = id;
        self.live.held_average = average;
    }
    pub(super) fn toggle_live_follow(&mut self, cx: &mut Context<Self>) {
        if self.live.follow {
            self.hold_live_latest();
        } else {
            self.live.held_frame = None;
            self.live.held_average = None;
        }
        self.live.follow = !self.live.follow;
        self.refresh_live_spectrum(cx);
    }
    pub(super) fn live_step(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(next) = self
            .live
            .cursor
            .and_then(|p| p.index.checked_add_signed(step))
        else {
            return;
        };
        let Some(group) = self.live_cursor_groups().nth(next) else {
            return;
        };
        let id = group.group_id.clone();
        self.live.held_average = self.live_uses_averages().then(|| group.clone());
        self.live.held_frame = id;
        self.live.follow = false;
        self.refresh_live_spectrum(cx);
        cx.notify();
    }
    fn live_measurement_trend_count(&self, run_id: &GroupId, channel: Option<&str>) -> usize {
        self.measurements
            .archive
            .runs
            .iter()
            .find(|r| &r.id == run_id)
            .map(|r| {
                r.rows
                    .iter()
                    .filter(|row| {
                        self.group_registry
                            .index(&row.frame.group)
                            .and_then(|i| i.checked_sub(crate::app::DERIVED_BASE))
                            .and_then(|i| self.derived.get(i))
                            .is_some_and(|g| channel.is_none_or(|c| Self::live_channel(g) == c))
                    })
                    .count()
            })
            .unwrap_or(0)
    }
    fn refresh_live_measurement_trend(&mut self, trend_key: String, cx: &mut Context<Self>) {
        if trend_key == self.live.trend_key {
            return;
        }
        let Some(session) = self
            .live
            .session
            .and_then(|i| self.measurements.archive.live_sessions.get(i))
        else {
            return;
        };
        let run_id = &session.run;
        let definition_name = session.config.definition.name.clone();
        let channel = self.live.channel.as_deref();
        let trend_values: Vec<(f64, f64)> = self
            .measurements
            .archive
            .runs
            .iter()
            .find(|r| &r.id == run_id)
            .map(|r| {
                r.rows
                    .iter()
                    .filter(|row| {
                        self.group_registry
                            .index(&row.frame.group)
                            .and_then(|i| i.checked_sub(crate::app::DERIVED_BASE))
                            .and_then(|i| self.derived.get(i))
                            .is_some_and(|g| channel.is_none_or(|c| Self::live_channel(g) == c))
                    })
                    .enumerate()
                    .map(|(i, r)| {
                        (
                            (i + 1) as f64,
                            r.result.as_ref().map_or(f64::NAN, |v| v.value),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.live.trend_key = trend_key;
        if trend_values.is_empty() {
            self.live.trend = None;
            return;
        }
        let x: Vec<_> = trend_values.iter().map(|v| v.0).collect();
        let y: Vec<_> = trend_values.iter().map(|v| v.1).collect();
        let plot: ruviz::prelude::Plot = ruviz::prelude::Plot::new()
            .size(11., 2.5)
            .theme(self.theme.plot_theme())
            .line(&x, &y)
            .xlabel("Accepted channel frame")
            .ylabel(definition_name)
            .into();
        self.live.trend = Some(
            plot_builder(plot)
                .range_key(self.live_axis_key("measurement"))
                .interactive()
                .build(cx),
        );
    }
    pub(super) fn refresh_live_spectrum(&mut self, cx: &mut Context<Self>) {
        if !(self.live.open && self.stage == Stage::Series
            || self.live.monitor_docked
            || self.live.monitor_window.is_some())
        {
            return;
        }
        let Some(session_index) = self.live.session else {
            return;
        };
        if self
            .measurements
            .archive
            .live_sessions
            .get(session_index)
            .is_none()
        {
            return;
        }
        if self.live.channel.is_none() {
            self.live.channel = self.measurements.archive.live_sessions[session_index]
                .config
                .layouts
                .first()
                .map(|l| l.channel_name().to_owned());
        }
        enum RefreshAction {
            Unchanged {
                trend_key: Option<String>,
            },
            Exafs {
                key: String,
                row: Option<ExafsRow>,
            },
            PeakFit {
                key: String,
                row: Option<crate::peak_fits::PeakRow>,
            },
            Curves {
                key: String,
                trend_key: String,
                groups: Vec<DerivedSpectrum>,
                settings: crate::params::PipelineParams,
                definition: MetricDefinition,
            },
        }
        let position;
        let replace_hold;
        let action = {
            let session = &self.measurements.archive.live_sessions[session_index];
            let Some((cursor, mut window)) = cursor_window(
                self.live_cursor_groups(),
                self.live.held_frame.as_ref(),
                self.live.held_average.as_ref(),
                self.live.display == LiveDisplay::Recent,
            ) else {
                if self.live.cursor.is_some() {
                    // Never label a previous channel's plot as a new selection.
                    self.live.clear_display();
                }
                return;
            };
            position = cursor;
            let displayed = window.make_contiguous();
            replace_hold = !self.live.follow
                && displayed
                    .last()
                    .is_some_and(|g| g.group_id != self.live.held_frame);
            if matches!(self.live.display, LiveDisplay::ExafsK | LiveDisplay::ExafsR) {
                let row = session.exafs.iter().rev().find(|r| {
                    displayed.last().is_some_and(|g| {
                        Some(&r.group) == g.group_id.as_ref()
                            && Some(&r.source) == g.source.as_ref()
                    })
                });
                let trend_choice = self
                    .live_fit_trend_choices()
                    .get(self.live.fit_trend)
                    .map(|t| format!("{}:{}:{}:{:?}", t.name, t.expression, t.unit, t.path))
                    .unwrap_or_default();
                let detail = format!(
                    "exafs:{:?}:{}:{}:{trend_choice}",
                    row.map(|r| (&r.key, &r.artifact_digest)),
                    self.live.fit_trend,
                    self.live.fit_trend_errors
                );
                let key = curve_revision_key(
                    &session.config.id,
                    self.live.display,
                    self.live.channel.as_deref(),
                    displayed,
                    &detail,
                );
                if key == self.live.plot_key {
                    RefreshAction::Unchanged { trend_key: None }
                } else {
                    RefreshAction::Exafs {
                        key,
                        row: row.cloned(),
                    }
                }
            } else if self.live.display == LiveDisplay::PeakFit {
                let peak_run_id = session.peak_run_id();
                let row = self
                    .peaks
                    .archive
                    .runs
                    .iter()
                    .find(|r| r.id == peak_run_id)
                    .and_then(|r| {
                        r.rows.iter().find(|r| {
                            Some(&r.group) == displayed.last().and_then(|g| g.group_id.as_ref())
                        })
                    });
                let detail = format!(
                    "peak:{:?}",
                    row.map(|r| (&r.group, r.status, &r.artifact_digest))
                );
                let key = curve_revision_key(
                    &session.config.id,
                    self.live.display,
                    self.live.channel.as_deref(),
                    displayed,
                    &detail,
                );
                if key == self.live.plot_key {
                    RefreshAction::Unchanged { trend_key: None }
                } else {
                    RefreshAction::PeakFit {
                        key,
                        row: row.cloned(),
                    }
                }
            } else {
                let key = curve_revision_key(
                    &session.config.id,
                    self.live.display,
                    self.live.channel.as_deref(),
                    displayed,
                    "curve",
                );
                let trend_count =
                    self.live_measurement_trend_count(&session.run, self.live.channel.as_deref());
                let trend_key = format!(
                    "{:?}|{:?}|{}",
                    session.config.id, self.live.channel, trend_count
                );
                if key == self.live.plot_key {
                    RefreshAction::Unchanged {
                        trend_key: Some(trend_key),
                    }
                } else {
                    RefreshAction::Curves {
                        key,
                        trend_key,
                        groups: displayed.iter().map(|g| (*g).clone()).collect(),
                        settings: session.config.settings.clone(),
                        definition: session.config.definition.clone(),
                    }
                }
            }
        };
        // An arrival changes navigation even when the plotted revision is held.
        self.live.cursor = Some(position);
        if replace_hold {
            // If a held group was removed, pin the replacement rather than
            // silently following new arrivals with the checkbox still off.
            self.hold_live_latest();
        }
        let (key, trend_key, groups, settings, definition) = match action {
            RefreshAction::Unchanged { trend_key } => {
                if let Some(trend_key) = trend_key {
                    self.refresh_live_measurement_trend(trend_key, cx);
                }
                return;
            }
            RefreshAction::Exafs { key, row } => {
                self.live.plot_key = key;
                self.live.trend_key.clear();
                self.live.plot_generation += 1;
                let request = self.live.plot_generation;
                let generation = self.project_generation;
                self.refresh_live_exafs(row, request, generation, cx);
                return;
            }
            RefreshAction::PeakFit { key, row } => {
                self.live.plot_key = key;
                self.live.trend_key.clear();
                self.live.plot_generation += 1;
                let request = self.live.plot_generation;
                let generation = self.project_generation;
                self.refresh_live_fit(row, request, generation, cx);
                return;
            }
            RefreshAction::Curves {
                key,
                trend_key,
                groups,
                settings,
                definition,
            } => (key, trend_key, groups, settings, definition),
        };
        self.live.plot_key = key;
        self.live.plot_generation += 1;
        let request = self.live.plot_generation;
        let generation = self.project_generation;
        self.live.plotted_fit_status = None;
        self.live.fit_parameters.clear();
        self.refresh_live_measurement_trend(trend_key, cx);
        self.live.plot_error = None;
        self.live.plot_updating = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut curves = Vec::new();
                    for group in groups {
                        let mut params = settings.clone();
                        if let Some(cached) = &group.params {
                            params.import = cached.import.clone();
                        }
                        let spectrum = group.prepare(
                            &params,
                            crate::series_measurements::required_stage(&definition),
                        )?;
                        let arrays = definition
                            .measurement
                            .arrays(&spectrum)
                            .map_err(|e| e.to_string())?;
                        let value = if definition.edge_energy {
                            spectrum.e0()
                        } else {
                            spectrum
                                .measure(&definition.measurement)
                                .ok()
                                .map(|m| m.value)
                        };
                        curves.push((arrays.axis, arrays.signal, group.label, value));
                    }
                    Ok::<_, String>((curves, definition))
                })
                .await;
            this.update(cx, |app, cx| {
                if app.project_generation != generation || app.live.plot_generation != request {
                    return;
                }
                app.live.plot_updating = false;
                match result {
                    Ok((curves, definition)) => {
                        if let Some((_, _, label, value)) = curves.last() {
                            app.live.plotted_label = label.clone();
                            app.live.plot_value = *value;
                        }
                        let (axis, signal) = live_axes(&definition.measurement);
                        let build = |width, height| {
                            let mut plot = ruviz::prelude::Plot::new()
                                .size(width, height)
                                .theme(app.theme.plot_theme());
                            for (i, (x, y, _, _)) in curves.iter().enumerate() {
                                plot = plot
                                    .line(x, y)
                                    .color(crate::plotting::trace_color(&app.theme, i))
                                    .line_width(if i + 1 == curves.len() { 2.0 } else { 0.8 })
                                    .into();
                            }
                            plot.xlabel(axis).ylabel(&signal)
                        };
                        app.live.plot = Some(
                            plot_builder(build(11., 3.3))
                                .range_key(app.live_axis_key("curve"))
                                .interactive()
                                .build(cx),
                        );
                        app.live.monitor_plot = Some(
                            plot_builder(build(5., 3.4))
                                .range_key(app.live_axis_key("curve"))
                                .interactive()
                                .build(cx),
                        );
                    }
                    Err(error) => app.live.plot_error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    fn refresh_live_exafs(
        &mut self,
        row: Option<ExafsRow>,
        request: u64,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.live.plot_updating = true;
        let space = self.live.display;
        let trend = self
            .live_fit_trend_choices()
            .get(self.live.fit_trend)
            .cloned();
        let errors = self.live.fit_trend_errors;
        let scope = self.live.fit_trend_cache.scope().cloned();
        let (trend_inputs, model, directory) = match (
            &row,
            &trend,
            self.live
                .session
                .and_then(|i| self.measurements.archive.live_sessions.get(i)),
        ) {
            (Some(current), Some(_), Some(session)) => {
                let (inputs, needs_load) = super::fit_trends::prepare_inputs(
                    &session.exafs,
                    current,
                    &self.live.fit_trend_cache,
                );
                let model = needs_load.then(|| session.config.exafs.clone()).flatten();
                let directory = needs_load.then(|| session.directory.clone());
                (inputs, model, directory)
            }
            _ => (Vec::new(), None, None),
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let row = row.ok_or("Waiting for an EXAFS fit…")?;
                    let record = read_exafs(&row)?;
                    let result = record.result?;
                    let (values, new_entries) = if let Some(trend) = &trend {
                        super::fit_trends::evaluate_inputs(
                            trend_inputs,
                            model.as_ref(),
                            directory.as_deref(),
                            trend,
                        )
                    } else {
                        (Vec::new(), Vec::new())
                    };
                    Ok::<_, String>((row, result, values, new_entries, scope, trend))
                })
                .await;
            this.update(cx, |app, cx| {
                if app.project_generation != generation || app.live.plot_generation != request {
                    return;
                }
                app.live.plot_updating = false;
                app.live.plot_value = None;
                app.live.trend = None;
                app.live.monitor_trend = None;
                app.live.fit_trend_estimate = None;
                match result {
                    Ok((row, r, values, new_entries, scope, trend)) => {
                        if let Some(scope) = &scope {
                            app.live.fit_trend_cache.merge(scope, new_entries);
                        }
                        if let Some(trend) = trend {
                            // Live history ends at the held or latest update.
                            app.live.fit_trend_estimate = Some(
                                values
                                    .last()
                                    .and_then(|(_, e)| e.as_ref())
                                    .map(|e| e.label(5))
                                    .unwrap_or_else(|| "Estimate unavailable".into()),
                            );
                            if let Some(plot) = crate::plotting::parameter_trend(
                                &values,
                                values.len().saturating_sub(1),
                                &trend.label(),
                                "Fit update",
                                errors,
                                &app.theme,
                            ) {
                                let key = app.live_axis_key(&format!(
                                    "trend:{}:{}:{:?}",
                                    trend.expression, trend.unit, trend.path
                                ));
                                app.live.trend = Some(
                                    plot_builder(plot.clone().size(11., 2.5))
                                        .range_key(key.clone())
                                        .interactive()
                                        .build(cx),
                                );
                                app.live.monitor_trend = Some(
                                    plot_builder(plot.size(5., 2.5))
                                        .range_key(key)
                                        .interactive()
                                        .build(cx),
                                );
                            }
                        }
                        app.live.fit_parameters = r
                            .varying_names
                            .iter()
                            .filter_map(|name| {
                                r.variables
                                    .get(name)
                                    .map(|v| (name.clone(), v.value, v.stderr))
                            })
                            .collect();
                        let (plot, caption) = crate::plotting::fit_comparison(
                            &r,
                            space == LiveDisplay::ExafsR,
                            &app.theme,
                        );
                        app.live.plot = Some(
                            plot_builder(plot.clone().size(11., 3.3))
                                .range_key(app.live_axis_key("curve"))
                                .interactive()
                                .build(cx),
                        );
                        app.live.monitor_plot = Some(
                            plot_builder(plot.size(5., 3.4))
                                .range_key(app.live_axis_key("curve"))
                                .interactive()
                                .build(cx),
                        );
                        app.live.plotted_label = row.label;
                        app.live.plotted_fit_status = Some(format!(
                            "{caption} · {} · R-factor {:.5}{}",
                            if row.converged {
                                "converged"
                            } else if r.solver_report.is_none() {
                                "convergence unreported"
                            } else {
                                "unconverged"
                            },
                            r.r_factor,
                            if row.notices.is_empty() {
                                String::new()
                            } else {
                                format!(" · {} notices", row.notices.len())
                            }
                        ));
                        app.live.plot_error = None;
                    }
                    Err(error) => {
                        app.live.plot = None;
                        app.live.monitor_plot = None;
                        app.live.plotted_label.clear();
                        app.live.plotted_fit_status = None;
                        app.live.fit_parameters.clear();
                        app.live.plot_error = Some(error);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    fn refresh_live_fit(
        &mut self,
        row: Option<crate::peak_fits::PeakRow>,
        request: u64,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.live.plot_updating = true;
        self.live.fit_parameters.clear();
        let label = row.as_ref().map(|r| r.label.clone()).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let row = row.ok_or("No peak fit for this scan")?;
                    crate::peak_fits::read(&row).map_err(|e| row.reason.unwrap_or(e))
                })
                .await;
            this.update(cx, |app, cx| {
                if app.project_generation != generation || app.live.plot_generation != request {
                    return;
                }
                app.live.plot_updating = false;
                app.live.plotted_label = label;
                app.live.plot_value = None;
                app.live.trend = None;
                match result {
                    Ok(record) => {
                        let r = &record.result;
                        let status = match r.termination {
                            rexafs::prelude::PeakTermination::Converged => "Fit converged",
                            rexafs::prelude::PeakTermination::FixedModel => "Fixed model",
                            rexafs::prelude::PeakTermination::NotConverged => {
                                "Fit did not converge"
                            }
                            rexafs::prelude::PeakTermination::Cancelled => "Fit cancelled",
                        };
                        app.live.plotted_fit_status = Some(if r.warnings.is_empty() {
                            status.to_owned()
                        } else {
                            format!("{status} · {} warnings", r.warnings.len())
                        });
                        app.live.plot_error = None;
                        let build = |width, height| {
                            let base = ruviz::prelude::Plot::new()
                                .size(width, height)
                                .theme(app.theme.plot_theme());
                            let data = super::super::peaks::peak_curve(
                                base,
                                &r.energy,
                                &r.data,
                                &r.source_indices,
                                "Data",
                                crate::plotting::trace_color(&app.theme, 0),
                            );
                            super::super::peaks::peak_curve(
                                data,
                                &r.energy,
                                &r.model,
                                &r.source_indices,
                                "Fit",
                                crate::plotting::trace_color(&app.theme, 1),
                            )
                            .xlabel("Energy (eV)")
                            .ylabel(match r.definition.space {
                                rexafs::prelude::MeasurementSpace::Norm => "Normalized μ(E)",
                                rexafs::prelude::MeasurementSpace::Flat => "Flattened μ(E)",
                                _ => "μ(E)",
                            })
                            .legend_position(ruviz::prelude::LegendPosition::UpperRight)
                        };
                        app.live.plot = Some(
                            plot_builder(build(11., 3.3))
                                .range_key(app.live_axis_key("curve"))
                                .interactive()
                                .build(cx),
                        );
                        app.live.monitor_plot = Some(
                            plot_builder(build(5., 3.4))
                                .range_key(app.live_axis_key("curve"))
                                .interactive()
                                .build(cx),
                        );
                    }
                    Err(error) => {
                        app.live.plot = None;
                        app.live.monitor_plot = None;
                        app.live.plotted_fit_status = None;
                        app.live.fit_parameters.clear();
                        app.live.plot_error = Some(error);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(super) fn live_display_choices(&self) -> Vec<LiveDisplay> {
        let mut choices = vec![LiveDisplay::Latest, LiveDisplay::Recent];
        if let Some(i) = self.live.session {
            let config = &self.measurements.archive.live_sessions[i].config;
            if config.merge != LiveMerge::Individual {
                choices.push(LiveDisplay::Average);
            }
            if config.exafs.is_some() {
                choices.extend([LiveDisplay::ExafsK, LiveDisplay::ExafsR]);
            }
            if config.peak_model.is_some() {
                choices.push(LiveDisplay::PeakFit);
            }
        }
        choices
    }
    pub(super) fn live_issue_summary(&self, expanded: bool) -> LiveIssues {
        let mut issues = LiveIssues::default();
        for (path, error) in self
            .live
            .progress
            .review
            .iter()
            .chain(&self.live.progress.failed)
        {
            issues.record(expanded, || {
                format!(
                    "{}: {error}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )
            });
        }
        for error in &self.live.average_errors {
            issues.record(expanded, || error.clone());
        }
        let session = self
            .live
            .session
            .and_then(|i| self.measurements.archive.live_sessions.get(i));
        if let Some(session) = session {
            if let Some(run) = self
                .measurements
                .archive
                .runs
                .iter()
                .find(|r| r.id == session.run)
            {
                for row in run.rows.iter().filter(|r| r.result.is_none()) {
                    issues.record(expanded, || {
                        format!(
                            "{}: {}",
                            row.frame.label,
                            row.reason.as_deref().unwrap_or("Processing unavailable")
                        )
                    });
                }
            }
            let peak_run = session.peak_run_id();
            if let Some(run) = self.peaks.archive.runs.iter().find(|r| r.id == peak_run) {
                for row in run
                    .rows
                    .iter()
                    .filter(|r| r.status != crate::series_measurements::FrameStatus::Succeeded)
                {
                    issues.record(expanded, || {
                        format!(
                            "{}: {}",
                            row.label,
                            row.reason.as_deref().unwrap_or("Peak fit unavailable")
                        )
                    });
                }
            }
        }
        if let Some(error) = &self.live.exafs_error {
            issues.record(expanded, || error.clone());
        }
        if let Some(session) = session
            && session
                .exafs
                .iter()
                .any(|r| r.error.is_some() || !r.notices.is_empty())
        {
            let mut seen = std::collections::BTreeSet::new();
            for row in session.exafs.iter().rev().filter(|r| seen.insert(&r.group)) {
                if let Some(error) = &row.error {
                    issues.record(expanded, || format!("{} · EXAFS: {error}", row.label));
                }
                for notice in &row.notices {
                    issues.record(expanded, || format!("{} · {notice}", row.label));
                }
            }
        }
        issues
    }
    pub(super) fn live_status_text(&self, issues: usize) -> String {
        let status = if self.live.running {
            "Watching"
        } else if self.live.busy {
            "Pausing…"
        } else if self
            .live
            .session
            .is_some_and(|i| self.measurements.archive.live_sessions[i].stopped)
        {
            "Finished"
        } else {
            "Paused"
        };
        format!(
            "{status} · {} {}{}",
            self.live.accepted_sources.len(),
            if self.live.accepted_sources.len() == 1 {
                "file"
            } else {
                "files"
            },
            if issues == 0 {
                String::new()
            } else {
                format!(" · {issues} need attention")
            }
        )
    }
    pub(crate) fn live_status_indicator(&self, cx: &Context<Self>) -> Option<AnyElement> {
        self.live.session?;
        let t = self.theme;
        let issues = self.live_issue_summary(false).count;
        let status = self.live_status_text(issues);
        let tip = Tooltip {
            label: format!("Live · {status} · Open monitor").into(),
            theme: t,
        };
        Some(
            crate::accessibility::Control::new(
                div().id("live-status"),
                tip.label.clone(),
                accesskit::Role::Button,
            )
            .tab_index(0)
            .key_context("Control")
            .h(px(28.))
            .px_2()
            .mr_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded_sm()
            .border_1()
            .border_color(gpui::transparent_black())
            .text_size(px(12.))
            .cursor_pointer()
            .hover(|d| d.bg(t.raised))
            .focus(|d| d.border_color(t.accent))
            .tooltip(move |_, cx| cx.new(|_| tip.clone()).into())
            .child(div().size(px(6.)).rounded_full().bg(if issues > 0 {
                t.warn
            } else if self.live.running {
                t.success
            } else {
                t.text_muted
            }))
            .child(format!(
                "Live · {}",
                if self.live.running {
                    self.live.accepted_sources.len().to_string()
                } else {
                    status.split(" · ").next().unwrap_or("Paused").to_owned()
                }
            ))
            .on_click(cx.listener(|app, _, _, cx| {
                if let Some(handle) = app.live.monitor_window {
                    cx.defer(move |cx| {
                        handle
                            .update(cx, |_, window, _| window.activate_window())
                            .ok();
                    });
                } else {
                    app.set_live_host(false, true, cx);
                }
            }))
            .into_any_element(),
        )
    }
    pub(super) fn toggle_live_pause(&mut self, cx: &mut Context<Self>) {
        if self.live.running {
            self.live.stop();
            self.live.message = "Paused".into();
        } else {
            self.resume_live(cx);
        }
        cx.notify();
    }
    pub(crate) fn live_monitor_panel(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.live.monitor_docked
            || self.live.session.is_none()
            || self.live.open && self.stage == Stage::Series
        {
            return None;
        }
        Some(
            div()
                .w(px(340.))
                .flex_none()
                .min_h_0()
                .border_l_1()
                .border_color(self.theme.border)
                .child(self.live_monitor_content(false, cx))
                .into_any_element(),
        )
    }
    fn live_monitor_content(&mut self, floating: bool, cx: &mut Context<Self>) -> AnyElement {
        self.refresh_live_spectrum(cx);
        let t = self.theme;
        let issues = self.live_issue_summary(self.live.show_issues);
        let mut view = div()
            .id("live-monitor")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .bg(t.surface)
            .text_color(t.text)
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child("Live"),
                    )
                    .child(self.live_pause_control(cx))
                    .child(self.live_actions(floating, cx))
                    .child(
                        icon_button(
                            &t,
                            "live-monitor-hide",
                            Icon::Close,
                            "Hide monitor; acquisition continues",
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.set_live_host(false, false, cx))),
                    ),
            )
            .child(
                div()
                    .text_color(t.text_muted)
                    .child(self.live_status_text(issues.count)),
            )
            .child(self.live_view_controls(floating, cx));
        if let Some(error) = &self.live.plot_error {
            view = view.child(div().text_color(t.warn).child(error.clone()));
        }
        let fit_view = matches!(self.live.display, LiveDisplay::ExafsK | LiveDisplay::ExafsR);
        if fit_view {
            view = view.child(
                super::super::controls::disclosure(
                    &t,
                    "live-fit-comparison",
                    "Fit comparison",
                    self.live.monitor_fit_curve,
                    false,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    app.live.monitor_fit_curve = !app.live.monitor_fit_curve;
                    cx.notify();
                })),
            );
        }
        if let Some(plot) = &self.live.monitor_plot
            && (!fit_view || self.live.monitor_fit_curve)
        {
            view = view.child(div().h(px(240.)).flex_none().child(plot.clone()));
        } else if self.live.monitor_plot.is_none() {
            view = view.child(
                div()
                    .h(px(240.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.text_muted)
                    .child("Waiting for a completed scan…"),
            );
        }
        if !self.live.plotted_label.is_empty() {
            view = view.child(
                div()
                    .text_size(px(11.))
                    .text_color(t.text_muted)
                    .child(self.live.plotted_label.clone()),
            );
        }
        if let Some(value) = self.live.plot_value
            && let Some(session) = self
                .live
                .session
                .and_then(|i| self.measurements.archive.live_sessions.get(i))
        {
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(11.))
                            .text_color(t.text_muted)
                            .child(session.config.definition.name.clone()),
                    )
                    .child(
                        div()
                            .font_family(crate::theme::MONO)
                            .child(format!("{value:.5}")),
                    ),
            );
        }
        if let Some(status) = &self.live.plotted_fit_status {
            view = view.child(div().text_color(t.text_muted).child(status.clone()));
        }
        view = view
            .child(
                div()
                    .border_t_1()
                    .border_color(t.border)
                    .pt_1()
                    .child(self.live_follow_control(cx)),
            )
            .child(self.live_fit_trend_controls(floating, cx))
            .when(
                matches!(self.live.display, LiveDisplay::ExafsK | LiveDisplay::ExafsR),
                |d| {
                    d.when_some(self.live.monitor_trend.clone(), |d, p| {
                        d.child(div().h(px(180.)).flex_none().child(p))
                    })
                },
            )
            .child(self.live_fit_parameters(cx))
            .child(self.live_issues(issues, cx));
        view.into_any_element()
    }
    pub(super) fn live_view_controls(&self, floating: bool, cx: &mut Context<Self>) -> AnyElement {
        let channel = self
            .live
            .channel
            .as_deref()
            .map(channel_label)
            .unwrap_or_else(|| "Signal".into());
        let mode = match self.live.display {
            LiveDisplay::Latest => "Latest scan",
            LiveDisplay::Recent => "Last 5 scans",
            LiveDisplay::Average => "Average",
            LiveDisplay::PeakFit => "XANES peaks",
            LiveDisplay::ExafsK => "EXAFS · k",
            LiveDisplay::ExafsR => "EXAFS · R",
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                self.live_selector(
                    "live-channel",
                    "Signal",
                    channel,
                    LiveMenu::Channel,
                    floating,
                    cx,
                )
                .flex_1(),
            )
            .child(
                self.live_selector("live-view", "View", mode, LiveMenu::View, floating, cx)
                    .flex_1(),
            )
            .into_any_element()
    }
    pub(super) fn set_live_host(&mut self, dock: bool, pop: bool, cx: &mut Context<Self>) {
        let studio = cx.weak_entity();
        cx.defer(move |cx| {
            let Some(app) = studio.upgrade() else {
                return;
            };
            let old = app.update(cx, |app, cx| {
                app.live.menu = None;
                app.live.monitor_docked = dock;
                cx.notify();
                app.live.monitor_window.take()
            });
            if let Some(handle) = old {
                handle
                    .update(cx, |_, window, _| window.remove_window())
                    .ok();
            }
            if !pop {
                return;
            }
            let Some(session) = app.read(cx).live.session.map(|i| {
                app.read(cx).measurements.archive.live_sessions[i]
                    .config
                    .id
                    .clone()
            }) else {
                return;
            };
            let close_studio = studio.clone();
            let bounds = gpui::Bounds::centered(None, gpui::size(px(370.), px(580.)), cx);
            let opened = cx.open_window(
                gpui::WindowOptions {
                    show: false,
                    focus: false,
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("rexafs Live monitor".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |window, cx| {
                    crate::accessibility::install(window, cx);
                    window.on_window_should_close(cx, move |_, cx| {
                        close_studio
                            .update(cx, |app, cx| {
                                app.live.monitor_window = None;
                                cx.notify();
                            })
                            .ok();
                        true
                    });
                    cx.new(|cx| {
                        if let Some(app) = studio.upgrade() {
                            cx.observe(&app, |_, _, cx| cx.notify()).detach();
                            cx.observe_release(&app, |_, _, cx| cx.notify()).detach();
                        }
                        LiveMonitorWindow { studio, session }
                    })
                },
            );
            app.update(cx, |app, cx| {
                match opened {
                    Ok(handle) => {
                        handle
                            .update(cx, |_, window, _| crate::accessibility::show(window))
                            .ok();
                        app.live.monitor_window = Some(handle.into());
                    }
                    Err(error) => {
                        app.live.monitor_docked = true;
                        app.live.message = format!("Monitor docked: {error}");
                    }
                }
                cx.notify();
            });
        });
    }
    /// Hide retained contributors in averaged sessions, while keeping explicitly
    /// marked/current scans visible. This changes presentation, never provenance.
    pub(crate) fn live_average_update_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let index = self.selected?;
        let group = index
            .checked_sub(crate::app::DERIVED_BASE)
            .and_then(|i| self.derived.get(i))?;
        if !group
            .operation
            .as_ref()
            .is_some_and(|o| o.tool == "Live average")
        {
            return None;
        }
        let path = group.source.as_ref()?;
        if self.spectrum_path == *path {
            return None;
        }
        let path = path.clone();
        let label = group.label.clone();
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(self.theme.raised)
                .child("Live average updated · analysis view held")
                .child(
                    button(&self.theme, "live-refresh-analysis", "Refresh", false).on_click(
                        cx.listener(move |app, _, _, cx| {
                            app.current_path = path.clone();
                            app.load_spectrum(index, path.clone(), label.clone().into(), cx);
                        }),
                    ),
                )
                .into_any_element(),
        )
    }
    pub(crate) fn live_sources_toggle(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self
            .measurements
            .archive
            .live_sessions
            .iter()
            .any(|s| s.config.merge != LiveMerge::Individual)
        {
            return None;
        }
        Some(
            div()
                .px_2()
                .pb_1()
                .child(
                    check(
                        &self.theme,
                        "groups-live-sources",
                        "Show source scans",
                        self.live.show_sources,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.live.show_sources = !app.live.show_sources;
                        cx.notify();
                    })),
                )
                .into_any_element(),
        )
    }
    pub(crate) fn live_hidden_sources(&self) -> std::collections::BTreeSet<usize> {
        // Embedded projects also catalog the cached arrays. The named Live
        // result already represents each array, so do not show its storage file.
        let mut hidden: std::collections::BTreeSet<_> = self
            .derived
            .iter()
            .filter(|g| {
                g.operation
                    .as_ref()
                    .is_some_and(|o| matches!(o.tool.as_str(), "Live acquisition" | "Live average"))
            })
            .filter_map(|g| g.source.as_ref())
            .filter_map(|p| self.catalog.find_by_canonical_path(p))
            .collect();
        // A resumed average replaces its portable copy. The embedded catalog
        // may still contain older internal arrays; keep those storage entries
        // hidden after replacement, while retaining the files and provenance.
        hidden.extend(
            self.project_source_origins
                .iter()
                .filter_map(|(cached, original)| {
                    let name = original.file_name()?.to_str()?;
                    let key = name.strip_prefix("average-")?.strip_suffix(".dat")?;
                    (key.len() == 64
                        && key.bytes().all(|c| c.is_ascii_hexdigit())
                        && self
                            .measurements
                            .archive
                            .live_sessions
                            .iter()
                            .any(|s| original.parent() == Some(s.directory.as_path())))
                    .then(|| self.catalog.find_by_canonical_path(cached))
                    .flatten()
                }),
        );
        if self.live.show_sources {
            return hidden;
        }
        let sessions: Vec<_> = self
            .measurements
            .archive
            .live_sessions
            .iter()
            .filter(|s| s.config.merge != LiveMerge::Individual)
            .map(|s| serde_json::json!(s.config.id))
            .collect();
        hidden.extend(
            self.derived
                .iter()
                .enumerate()
                .filter(|(i, g)| {
                    let index = crate::app::DERIVED_BASE + *i;
                    self.selected != Some(index)
                        && !self.selection.contains(&index)
                        && g.operation.as_ref().is_some_and(|o| {
                            o.tool == "Live acquisition"
                                && sessions.contains(&o.parameters["recipe"])
                        })
                })
                .map(|(i, _)| crate::app::DERIVED_BASE + i),
        );
        hidden
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_parameter_limits_follow_the_quantity_across_comparison_spaces() {
        let session = GroupId::new_result();
        let key = |view: LiveDisplay, quantity| view.axis_key(Some(&session), Some("mu"), quantity);
        let (k, r) = (LiveDisplay::ExafsK, LiveDisplay::ExafsR);
        assert_eq!(key(k, "trend:a"), key(r, "trend:a"));
        assert_ne!(key(k, "trend:a"), key(r, "trend:b"));
        assert_ne!(key(k, "curve"), key(r, "curve"));
    }

    #[test]
    fn attention_count_includes_hidden_issues_without_formatting_them() {
        let mut collapsed = LiveIssues::default();
        collapsed.record(false, || panic!("hidden detail"));
        assert_eq!(collapsed.count, 1);
        assert!(collapsed.messages.is_empty());
        let mut expanded = LiveIssues::default();
        for i in 0..100 {
            expanded.record(true, || {
                assert!(i < LiveIssues::LIMIT);
                i.to_string()
            });
        }
        assert_eq!(expanded.count, 100);
        assert_eq!(expanded.messages.len(), LiveIssues::LIMIT);
    }

    fn scan(name: &str) -> DerivedSpectrum {
        DerivedSpectrum {
            group_id: Some(GroupId::new_result()),
            source: Some(PathBuf::from(name)),
            ..Default::default()
        }
    }

    #[test]
    fn empty_channel_clears_the_held_selection_and_invalidates_pending_plots() {
        let mut live = LiveState::default();
        live.cursor = Some(LivePosition {
            index: 0,
            total: 1,
            revised: true,
        });
        live.follow = false;
        live.held_frame = Some(GroupId::new_result());
        live.held_average = Some(scan("held"));
        live.plotted_label = "Previous channel".into();
        live.plot_updating = true;
        let generation = live.plot_generation;
        live.clear_display();
        assert!(live.cursor.is_none());
        assert!(live.held_frame.is_none() && live.held_average.is_none());
        assert!(live.follow && !live.plot_updating);
        assert!(live.plotted_label.is_empty());
        assert!(live.plot_generation > generation);
    }

    #[test]
    fn following_catches_background_arrivals_and_hold_survives_them() {
        assert!(cursor_window(std::iter::empty(), None, None, false).is_none());
        let groups: Vec<_> = (1..=12).map(|i| scan(&i.to_string())).collect();
        let held = groups[5].group_id.as_ref();
        let (position, window) = cursor_window(groups.iter(), held, None, true).unwrap();
        assert_eq!(position.label(false), "Held 6/12 · 6 newer");
        assert_eq!(window.len(), 5);
        assert_eq!(window[0].group_id, groups[1].group_id);
        assert_eq!(window[4].group_id, groups[5].group_id);
        let (latest, window) = cursor_window(groups.iter(), None, None, true).unwrap();
        assert_eq!(latest.label(true), "Latest · 12");
        assert_eq!(latest.index, 11);
        assert_eq!(window[4].group_id, groups[11].group_id);
    }

    #[test]
    fn held_curve_revision_ignores_new_arrivals_while_following_updates() {
        let session = GroupId::new_result();
        let groups: Vec<_> = (1..=11).map(|i| scan(&i.to_string())).collect();
        let held = groups[0].group_id.as_ref();
        let key = |groups: &[&DerivedSpectrum]| {
            curve_revision_key(&session, LiveDisplay::Latest, Some("mu"), groups, "curve")
        };
        let original = key(&[&groups[0]]);
        for n in 1..=groups.len() {
            let (position, mut window) =
                cursor_window(groups[..n].iter(), held, None, false).unwrap();
            assert_eq!((position.index, position.total), (0, n));
            assert_eq!(key(window.make_contiguous()), original);
        }
        let (_, mut latest) = cursor_window(groups.iter(), None, None, false).unwrap();
        assert_ne!(key(latest.make_contiguous()), original);
    }

    #[test]
    fn holding_a_running_average_surfaces_new_revisions_at_the_same_position() {
        let held = scan("earlier");
        let mut current = held.clone();
        current.source = Some(PathBuf::from("updated"));
        let (position, window) = cursor_window(
            std::iter::once(&current),
            held.group_id.as_ref(),
            Some(&held),
            false,
        )
        .unwrap();
        assert_eq!(position.label(false), "Held 1/1 · Average updated");
        assert_eq!(window[0].source, held.source);
        let (latest, window) = cursor_window(std::iter::once(&current), None, None, false).unwrap();
        assert!(!latest.revised);
        assert_eq!(window[0].source, current.source);
    }
}
