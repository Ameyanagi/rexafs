//! Plot full scattering checks without creating a resumable Monte Carlo state.
use super::*;
use crate::theme::Theme;
use engine::{GradientTrace, range_residual};
use rexafs::rmc::{Objective, transform_spectrum_fourier};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Stage {
    Input,
    Derivatives,
    Moves,
    Check,
}

impl Stage {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Input => "Input spectrum",
            Self::Derivatives => "Derivatives",
            Self::Moves => "Trial moves",
            Self::Check => "Full check",
        }
    }

    pub(super) fn strip(self, t: &Theme) -> gpui::Div {
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_size(px(12.));
        for stage in [Self::Input, Self::Derivatives, Self::Moves, Self::Check] {
            if stage != Self::Input {
                row = row.child(div().text_color(t.text_muted).child("›"));
            }
            let active = self == stage;
            row = row.child(
                div()
                    .text_color(if active { t.accent } else { t.text_muted })
                    .when(active, |d| d.border_b_2().border_color(t.accent))
                    .child(stage.label()),
            );
        }
        row
    }
}

#[cfg(feature = "refeff-runner")]
pub(super) fn activity(
    work: rexafs::rmc::GradientActivity,
) -> Option<(Stage, String, Option<f32>)> {
    use rexafs::rmc::GradientActivity::*;
    let fraction = |done: usize, total: usize| (total > 0).then(|| done as f32 / total as f32);
    Some(match work {
        Radial { samples, total } => (
            Stage::Derivatives,
            format!(
                "Building distance tables · {} / {} samples",
                count(samples),
                count(total)
            ),
            fraction(samples, total),
        ),
        Screening { sites, total } => (
            Stage::Derivatives,
            format!(
                "Ranking paths by importance · {} / {} sites",
                count(sites),
                count(total)
            ),
            fraction(sites, total),
        ),
        Derivatives {
            scanned,
            sites,
            calculations,
        } => (
            Stage::Derivatives,
            format!(
                "{} path derivatives calculated · {} / {} sites scanned",
                count(calculations),
                count(scanned),
                count(sites)
            ),
            // Several paths can share one derivative. Even after the last
            // site is scanned, queued calculations may still be running.
            None,
        ),
        Trials {
            tried,
            limit,
            improved,
        } => (
            Stage::Moves,
            format!(
                "Testing positions · {tried} / {limit} trials · {improved} lowered the estimated loss"
            ),
            fraction(tried, limit),
        ),
        Energy { sites, total } => {
            let (label, done) = if sites <= total {
                ("Refining ΔE₀", sites)
            } else {
                ("Verifying ΔE₀", sites - total)
            };
            (
                Stage::Check,
                format!("{label} · {} / {} sites", count(done), count(total)),
                fraction(sites, 2 * total),
            )
        }
        FullCheck {
            sites,
            total,
            retry,
        } => {
            let attempt = if retry == 0 {
                "Checking the full spectrum".to_string()
            } else {
                format!("Checking a shorter move · retry {retry}")
            };
            (
                Stage::Check,
                format!(
                    "{attempt} · {} / {} sites calculated",
                    count(sites),
                    count(total)
                ),
                fraction(sites, total),
            )
        }
        _ => return None,
    })
}

pub(super) struct View {
    live: bool,
    trace: GradientTrace,
    spectrum: Entity<RuvizPlot>,
    history: Option<Entity<RuvizPlot>>,
    residual: Option<range_residual::Comparison>,
}

fn objective_plot(scores: &[f64], theme: Theme) -> Option<Plot> {
    if scores.len() < 2 {
        return None;
    }
    let mut best = scores[0];
    let mut retained = Vec::with_capacity(scores.len());
    let mut rejected = (Vec::new(), Vec::new());
    for (i, &score) in scores.iter().enumerate() {
        if i > 0 && score >= best {
            rejected.0.push(i as f64);
            rejected.1.push(score);
        }
        best = best.min(score);
        retained.push(best);
    }
    let steps: Vec<_> = (0..scores.len()).map(|i| i as f64).collect();
    let (ticks, (lo, hi)) = crate::plotting::integer_axis_max(0, scores.len() - 1, 7);
    let mut plot = Plot::new()
        .theme(theme.plot_theme())
        .xlim(lo, hi)
        .major_ticks_x(ticks)
        .minor_ticks_x(0)
        .xlabel("Full check (0 = start)")
        .ylabel("Objective");
    // Some structural energies can make the total objective negative.
    if best > 0. && scores.iter().any(|&score| score > 10. * best) {
        plot = plot.yscale(ruviz::axes::AxisScale::Log);
    }
    plot = plot
        .line(&steps, &retained)
        .marker(ruviz::render::MarkerStyle::Circle)
        .marker_size(4.)
        .label("Best so far")
        .color(crate::plotting::trace_color(&theme, 2))
        .into();
    if !rejected.0.is_empty() {
        plot = plot
            .scatter(&rejected.0, &rejected.1)
            .label("No improvement")
            .color(crate::plotting::trace_color(&theme, 1))
            .into();
    }
    Some(plot.legend_best())
}

fn spectrum_plot(
    request: &Request,
    trace: &GradientTrace,
    theme: Theme,
) -> Result<(Plot, Option<range_residual::Comparison>), String> {
    let data = &request.problem.datasets[0];
    let Objective::R(settings) = &data.objective else {
        return Err("The gradient display requires a fit in R space.".into());
    };
    let transform = |chi: &[f64]| {
        transform_spectrum_fourier(&data.exafs.k, chi, data.exafs.kweight, settings)
            .map(|result| result.r_space)
            .map_err(|e| e.to_string())
    };
    let measured = transform(&data.exafs.chi)?;
    let right = settings.rmax + 1.;
    let grid = measured.r.as_slice();
    let end = grid.partition_point(|&r| r <= right);
    let mut plot: Plot = Plot::new()
        .theme(theme.plot_theme())
        .xlabel("R (Å)")
        .ylabel("|χ(R)|")
        .xlim(0., right)
        .line(&grid[..end], &measured.chir_mag.as_slice()[..end])
        .label("Experimental")
        .color(crate::plotting::trace_color(&theme, 0))
        .into();
    let residual = if trace.scores.is_empty() {
        None
    } else {
        let best = transform(&trace.chi)?;
        let index = if trace.best == 0 { 1 } else { 2 };
        plot = plot
            .line(&grid[..end], &best.chir_mag.as_slice()[..end])
            .label(if index != 1 {
                "Best"
            } else if request.settings.energy_refinement.is_some() {
                "Calibrated"
            } else {
                "Initial"
            })
            .color(crate::plotting::trace_color(&theme, index))
            .into();
        Some(range_residual::compare(
            &measured,
            &best,
            settings.rmin,
            settings.rmax,
        ))
    };
    Ok((plot.legend_best(), residual))
}

impl StudioApp {
    pub(super) fn rmc_gradient_view(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        let mut out = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3();
        let Some(request) = self.rmc.request.as_ref() else {
            return out;
        };
        let active = self.rmc.control.as_ref();
        let live = active.is_some();
        let mut saved_note = None;
        let update = if let Some(control) = active {
            let next = control.gradient_trace();
            self.rmc
                .gradient_view
                .as_ref()
                .is_none_or(|v| !v.live || v.trace.scores.len() != next.scores.len())
                .then_some(next)
        } else {
            let Some(saved) = self.rmc.project.saved.as_ref() else {
                return out;
            };
            let Some(report) = saved.gradient_report() else {
                return out;
            };
            saved_note = report.ensemble.as_ref().map(|batch| {
                if batch.selected_seed.is_none() {
                    if report.energy_updates.is_empty() {
                        "No start improved the input. The saved history shows the first start."
                    } else {
                        "No start improved the calibrated input. The saved history shows the first start."
                    }
                } else if report
                    .refinement
                    .as_ref()
                    .is_some_and(|r| !r.passes.is_empty())
                {
                    "The saved history shows the selected start and its structure passes."
                } else {
                    "The saved history shows the selected start."
                }
            });
            self.rmc
                .gradient_view
                .as_ref()
                .is_none_or(|v| v.live)
                .then(|| GradientTrace::saved(report, &saved.progress.best))
        };
        if let Some(trace) = update {
            let (spectrum, residual) = match spectrum_plot(request, &trace, t) {
                Ok(curve) => curve,
                Err(error) => {
                    return out.child(readout("rmc-gradient-plot-error", error).text_color(t.warn));
                }
            };
            self.rmc.gradient_view = Some(View {
                live,
                history: objective_plot(&trace.scores, t)
                    .map(|plot| plot_builder(plot).interactive().build(cx)),
                spectrum: plot_builder(spectrum).interactive().build(cx),
                trace,
                residual,
            });
        }
        let view = self.rmc.gradient_view.as_ref().unwrap();
        let scores = &view.trace.scores;
        let label = if live {
            "Live gradient fit"
        } else {
            "Gradient progress"
        };
        let refining = request.settings.energy_refinement.is_some();
        let note = if scores.is_empty() && refining {
            "Calibrating ΔE₀ on the input structure. The first score uses the verified shift."
        } else if scores.is_empty() {
            "Calculating the input spectrum. The first full score will appear here."
        } else if live && refining {
            "Each full check refines ΔE₀. Only a better score replaces the structure and shift together. Cancelling discards this preview."
        } else if live {
            "Structure passes move atoms with ΔE₀ fixed. The spectrum updates when the full score improves. Cancelling discards this preview."
        } else {
            saved_note.unwrap_or(
                "Each point is a full calculation. Smaller scores indicate a closer fit under the chosen settings.",
            )
        };
        out = out
            .child(
                readout(
                    "rmc-gradient-title",
                    format!("{label} · {}", request.source.label),
                )
                .text_size(px(15.)),
            )
            .child(
                readout("rmc-gradient-note", note)
                    .text_size(px(11.5))
                    .text_color(t.text_muted),
            );
        if let Some(&last) = scores.last() {
            let best = scores[view.trace.best];
            let improvement = objective_reduction(scores[0], best)
                .filter(|v| *v > 0.)
                .map_or_else(
                    || format!("Start {:.6}", scores[0]),
                    |v| format!("{v:.2}% below start"),
                );
            let check = scores.len() - 1;
            let status = if check == 0 && refining {
                "Calibrated"
            } else if check == 0 {
                "Input"
            } else if check == view.trace.best {
                "New best"
            } else {
                "Previous best kept"
            };
            let mut row = div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    metric(&t, "Best objective ↓", format!("{best:.6}"), improvement)
                        .min_w(px(166.)),
                )
                .child(
                    metric(
                        &t,
                        "Latest objective",
                        format!("{last:.6}"),
                        format!("Check {check} · {status}"),
                    )
                    .min_w(px(166.)),
                );
            if let (Some(shift), Some(policy)) =
                (view.trace.best_shift, &request.settings.energy_refinement)
            {
                let detail = if policy.bounds.contains(&shift) {
                    "At the search limit".to_owned()
                } else {
                    format!(
                        "Input {:+.2} eV",
                        request.problem.datasets[0].exafs.delta_e0
                    )
                };
                row = row.child(
                    metric(&t, "Refined ΔE₀", format!("{shift:+.2} eV"), detail).min_w(px(142.)),
                );
            } else if !refining {
                row = row.child(
                    metric(
                        &t,
                        "Fixed ΔE₀",
                        format!("{:+.2} eV", request.problem.datasets[0].exafs.delta_e0),
                        "Held throughout".to_owned(),
                    )
                    .min_w(px(142.)),
                );
            }
            if let Some(r) = view.residual {
                let residual = |label, start: f64, power: Option<f64>| {
                    describe(&t, metric(
                        &t,
                        label,
                        power.map_or_else(|| "Unavailable".into(), |f| format!("{:.2}%", 100. * f)),
                        format!("{start:.2}–{:.2} Å", r.rmax),
                    ), "Squared complex error divided by measured power over the labeled range, before the R taper. Smaller is better.").min_w(px(145.))
                };
                row = row.child(residual("Fit range residual", r.rmin, r.full));
                if r.has_outer() {
                    row = row.child(residual("Outer 1 Å residual", r.rmax - 1., r.outer));
                }
            }
            out = out.child(row);
            if let Some(share) = view.residual.and_then(|r| r.outer_phase_share) {
                out = out.child(
                    readout("rmc-gradient-phase", format!(
                        "Phase differences account for {:.1}% of the outer error. The graph shows magnitude. Both residuals include phase.",
                        100. * share
                    )).text_size(px(11.5)).text_color(t.text_muted).whitespace_normal()
                );
            }
        }
        let pane =
            |chart: &Entity<RuvizPlot>| div().flex_1().min_w_0().min_h_0().child(chart.clone());
        out.child(
            div()
                .flex()
                .flex_1()
                .gap_2()
                .min_w_0()
                .min_h_0()
                .when_some(view.history.as_ref(), |d, chart| d.child(pane(chart)))
                .child(pane(&view.spectrum)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_curve_precedes_the_first_full_check() {
        let request = engine::tests::request();
        let t = Theme::light();
        let mut trace = GradientTrace::default();
        assert!(spectrum_plot(&request, &trace, t).unwrap().1.is_none());
        trace.scores.push(3.);
        trace.chi = Arc::from(request.problem.datasets[0].exafs.chi.as_slice());
        let residual = spectrum_plot(&request, &trace, t).unwrap().1.unwrap();
        assert_eq!(residual.full, Some(0.));
        assert!(objective_plot(&trace.scores, t).is_none());
        assert!(objective_plot(&[3., 0.1, 0.8], t).is_some());
        assert!(objective_plot(&[3., 0., -1., 0.], t).is_some());
    }
}
