//! Measure the coordinates of one checkpoint without rerunning scattering.
use super::*;
use crate::theme::Theme;
use engine::{SavedRun, shell::Analysis};
use std::sync::Weak;

pub(super) struct ShellView {
    source: Weak<engine::search::Checkpoint>,
    neighbor: u8,
    cutoff: Entity<NumericField>,
    suggestion: Option<f64>,
    busy: bool,
    error: Option<String>,
    result: Option<Arc<Analysis>>,
    plot: Option<Entity<RuvizPlot>>,
}

impl ShellView {
    fn matches(&self, saved: &SavedRun) -> bool {
        self.source.ptr_eq(&Arc::downgrade(&saved.checkpoint))
    }

    // Pending edits invalidate the visible output and the export together.
    pub(super) fn current(&self, saved: &SavedRun, cx: &gpui::App) -> Option<Arc<Analysis>> {
        let result = self.result.as_ref()?;
        let cutoff = self.cutoff.read(cx).pending_value(cx).ok()??;
        (self.matches(saved) && cutoff == result.cutoff).then(|| result.clone())
    }

    pub(super) fn restyle(&mut self, theme: Theme, cx: &mut Context<StudioApp>) {
        self.cutoff.update(cx, |f, cx| f.set_theme(theme, cx));
        self.plot = None;
    }
}

// A gap in the histogram is a suggestion only. Require two empty bins
// spanning at least 0.15 Å, bounded by observations on both sides.
fn suggested_cutoff(edges: &[f64], counts: &[f64]) -> Option<f64> {
    if edges[0] > 0. {
        return None;
    }
    let mut last: Option<usize> = None;
    for (i, count) in counts.iter().enumerate() {
        if *count > 0. {
            if let Some(start) = last
                && i >= start + 2
                && edges[i] - edges[start] >= 0.15 - 1e-12
            {
                return Some(((edges[i] + edges[start]) * 500.).round() / 1000.);
            }
            last = Some(i + 1);
        }
    }
    None
}

impl StudioApp {
    fn measure_rmc_shell(&mut self, cx: &mut Context<Self>) {
        if !self.rmc.can_export() {
            return;
        }
        let (Some(saved), Some(view)) = (&self.rmc.project.saved, &mut self.rmc.shell) else {
            return;
        };
        if view.busy || !view.matches(saved) {
            return;
        }
        let Ok(Some(cutoff)) = view.cutoff.read(cx).pending_value(cx) else {
            return;
        };
        let saved = saved.clone();
        let neighbor = view.neighbor;
        let field = view.cutoff.entity_id();
        view.busy = true;
        view.result = None;
        view.plot = None;
        view.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { engine::shell::analyze(&saved, neighbor, cutoff) })
                .await;
            this.update(cx, |app, cx| {
                if let Some(view) = &mut app.rmc.shell
                    && view.cutoff.entity_id() == field
                {
                    view.busy = false;
                    if view.cutoff.read(cx).pending_value(cx) == Ok(Some(cutoff)) {
                        match result {
                            Ok(analysis) => view.result = Some(Arc::new(analysis)),
                            Err(error) => view.error = Some(error),
                        }
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn rmc_shell_view(&mut self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let t = self.theme;
        let mut out = div()
            .id("rmc-shell-view")
            .overflow_y_scroll()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3();
        let Some(saved) = self
            .rmc
            .project
            .saved
            .as_deref()
            .filter(|_| self.rmc.can_export())
        else {
            return out.child(hint(
                &t,
                "Pause or finish the fit to measure neighbors in a saved structure.",
            ));
        };
        let atoms = &saved.progress.initial.structures[0].configuration.atoms;
        let center = atoms[saved.request.absorbers()[0]].atomic_number;
        let species: std::collections::BTreeSet<_> =
            atoms.iter().map(|a| a.atomic_number).collect();
        let symbol = |z| Element::from_z(z).map_or("?", |e| e.symbol);
        let history = saved.progress.structural.as_deref();
        let selected_neighbor = species
            .iter()
            .nth(self.rmc.structural_pair)
            .copied()
            .unwrap_or(center);
        if self
            .rmc
            .shell
            .as_ref()
            .is_none_or(|s| !s.matches(saved) || s.neighbor != selected_neighbor)
        {
            let suggestion = history
                .and_then(|h| {
                    h.best
                        .pairs
                        .iter()
                        .find(|p| p.neighbor == selected_neighbor)
                })
                .and_then(|p| {
                    let n = &p.radial.neighbors;
                    suggested_cutoff(&n.edges, &n.counts_per_absorber)
                });
            let field = cx.new(|cx| {
                NumericField::new(
                    "Neighbor cutoff (Å)",
                    "required",
                    suggestion,
                    FieldKind::Float,
                    t,
                    cx,
                )
                .with_step(0.05)
            });
            cx.subscribe(&field, |app, _, _: &FieldPreview, cx| {
                if let Some(view) = &mut app.rmc.shell {
                    view.error = None;
                }
                cx.notify();
            })
            .detach();
            cx.subscribe(&field, |_, _, _: &FieldEvent, cx| cx.notify())
                .detach();
            self.rmc.shell = Some(ShellView {
                source: Arc::downgrade(&saved.checkpoint),
                neighbor: selected_neighbor,
                cutoff: field,
                suggestion,
                busy: false,
                result: None,
                plot: None,
                error: None,
            });
        }
        let view = self.rmc.shell.as_mut().unwrap();
        let mut bar = div().flex().flex_wrap().items_center().gap_2().flex_none();
        for (i, z) in species.into_iter().enumerate() {
            let label = format!("{}–{}–{}", symbol(z), symbol(center), symbol(z));
            bar = bar.child(
                chip(&t, ("rmc-shell-species", i), label, z == selected_neighbor)
                    .disabled(view.busy)
                    .when(view.busy, |chip| chip.opacity(0.45).cursor_default())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.rmc.structural_pair == i {
                            return;
                        }
                        app.rmc.structural_pair = i;
                        app.rmc.shell = None;
                        cx.notify();
                    })),
            );
        }
        let cutoff = view.cutoff.read(cx).pending_value(cx);
        let valid = matches!(cutoff, Ok(Some(r)) if r > 0. && r <= 50.);
        let analysis = view.current(saved, cx);
        let disabled = !valid || view.busy || analysis.is_some();
        bar = bar
            .child(div().w(px(295.)).flex_none().child(view.cutoff.clone()))
            .child(
                button(
                    &t,
                    "measure-rmc-shell",
                    if view.busy {
                        "Measuring…"
                    } else if analysis.is_some() {
                        "Measured"
                    } else {
                        "Measure shell"
                    },
                    !disabled,
                )
                .disabled(disabled)
                .when(disabled, |b| b.opacity(0.65).cursor_default())
                .on_click(cx.listener(move |app, _, _, cx| {
                    if !disabled {
                        app.measure_rmc_shell(cx);
                    }
                })),
            );
        out = out.child(bar);
        if !valid {
            out = out.child(hint(&t, "Enter a cutoff above 0 and at most 50 Å. For a first shell, use the first minimum after the first distance peak.").text_color(t.warn));
        } else if let Some(value) = view.suggestion
            && cutoff == Ok(Some(value))
        {
            out = out.child(hint(&t, "Suggested from a gap in the best distance histogram. Check that it separates the neighbors you want."));
        }
        if let Some(error) = &view.error {
            out = out.child(hint(&t, error.clone()).text_color(t.warn));
        }
        let Some(analysis) = analysis else {
            return out.child(hint(&t, "Measure coordination, distance spread and bond angles below this distance. Changing it does not change the fit or the scattering path limit.").whitespace_normal());
        };
        out = out.child(hint(&t, format!("{} · distances below {} Å · both neighbors must be {} · included in Export result",
            plural(analysis.centers, "absorber"), analysis.cutoff, symbol(analysis.neighbor))).whitespace_normal());
        for warning in &analysis.warnings {
            out = out.child(
                hint(&t, warning.clone())
                    .text_color(t.warn)
                    .whitespace_normal(),
            );
        }
        let mut cards = div().flex().flex_wrap().gap_2().flex_none();
        for row in &analysis.rows {
            let d = &row.distances;
            let mut card = div()
                .flex_1()
                .min_w(px(180.))
                .flex()
                .flex_col()
                .gap_1()
                .border_1()
                .border_color(t.border)
                .rounded_md()
                .bg(t.raised)
                .p_2()
                .text_size(px(12.))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(row.label),
                )
                .child(format!("{:.3} neighbors per absorber", d.coordination));
            if let (Some(mean), Some(variance)) = (d.mean, d.variance) {
                card = card
                    .child(format!("Mean distance {mean:.4} Å"))
                    .child(format!("Variance {variance:.6} Å²"));
            } else {
                card = card.child("No neighbors in range");
            }
            if let Some(angles) = &row.angles {
                card = card.child(angles.mean.map_or_else(
                    || "No neighbor pairs".into(),
                    |a| format!("Mean angle {a:.2}°"),
                ));
            }
            cards =
                cards.child(card.child(format!("RMS displacement {:.4} Å", row.displacement.rms)));
        }
        out = out.child(cards);
        if analysis
            .rows
            .iter()
            .any(|r| r.angles.as_ref().is_some_and(|a| a.count > 0))
        {
            let plot = view.plot.get_or_insert_with(|| {
                let mut chart = Plot::new()
                    .theme(t.plot_theme())
                    .xlabel("Bond angle (degrees)")
                    .ylabel("Share of angles per 5° bin (%)");
                for row in &analysis.rows {
                    if let Some(a) = row.angles.as_ref().filter(|a| a.count > 0) {
                        let x: Vec<_> = a.edges.windows(2).map(|w| (w[0] + w[1]) / 2.).collect();
                        let y: Vec<_> = a
                            .counts
                            .iter()
                            .map(|&n| 100. * n as f64 / a.count as f64)
                            .collect();
                        chart = chart.line(&x, &y).label(row.label).into();
                    }
                }
                plot_builder(chart.legend_best()).interactive().build(cx)
            });
            out = out.child(div().min_h(px(220.)).min_w_0().flex_1().child(plot.clone()));
        }
        out.child(hint(&t, "Each neighbor pair counts once. Distance variance combines all sources of disorder. Root mean square (RMS) displacement uses all atoms relative to Initial after removing mean translation.").whitespace_normal().flex_none())
    }
}

#[cfg(test)]
mod tests {
    use super::suggested_cutoff;
    #[test]
    fn suggestion_needs_a_resolved_gap_between_two_observed_groups() {
        let edges = [0., 0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        assert_eq!(
            suggested_cutoff(&edges, &[0., 2., 0., 0., 1., 0.]),
            Some(0.3)
        );
        assert_eq!(suggested_cutoff(&edges, &[0., 2., 0., 1., 0., 0.]), None);
        assert_eq!(suggested_cutoff(&edges, &[0., 2., 0., 0., 0., 0.]), None);
        assert_eq!(suggested_cutoff(&edges[1..], &[2., 0., 0., 1., 0.]), None);
    }
}
