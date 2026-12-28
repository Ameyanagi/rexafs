//! Compare the complex R curves in the plots and fit-r.csv before the fit's R taper.
use rexafs::fitting::transform::TransformOutput;

/// The 0.3.0 residual is the squared complex error divided by measured power, as a fraction.
/// Bounds are Fourier distances in Å. Each interval excludes its upper end.
#[derive(Clone, Copy, Debug)]
pub struct Comparison {
    pub rmin: f64,
    pub rmax: f64,
    /// Whole selected interval. Empty or negligible measured signals give None.
    pub full: Option<f64>,
    /// Last 1 Å, omitted if the whole span is at most 1 Å.
    pub outer: Option<f64>,
    /// Fraction of the outer squared error due to phase differences.
    /// Undefined for a perfect match or an interval with negligible signal.
    pub outer_phase_share: Option<f64>,
}

// Decimal bounds such as 1.14 and 2.14 can span one representable
// floating-point step more than 1 Å after addition.
fn has_outer_interval(rmin: f64, rmax: f64) -> bool {
    rmax > (rmin + 1.).next_up()
}

/// In 0.3.0, borrow the experimental and model plotting arrays produced by
/// the same transform settings. No additional transform or window is applied.
/// The common grid spacing cancels in the ratio of the two integrals.
pub fn compare(
    measured: &TransformOutput,
    fitted: &TransformOutput,
    rmin: f64,
    rmax: f64,
) -> Comparison {
    let grid = measured.r.as_slice();
    let end = grid.partition_point(|&r| r < rmax);
    let ratio = |lower| {
        let start = grid[..end].partition_point(|&r| r < lower);
        let mut power = 0.;
        let mut error = 0.;
        let mut magnitude_error = 0.;
        for i in start..end {
            let re = measured.chir_re[i];
            let im = measured.chir_im[i];
            power += re * re + im * im;
            let (x, y) = (fitted.chir_re[i], fitted.chir_im[i]);
            error += (x - re).powi(2) + (y - im).powi(2);
            magnitude_error += (x.hypot(y) - re.hypot(im)).powi(2);
        }
        // Numerical display floor on mean power in the plotted units. This
        // is independent of FFT sampling density and is not a noise estimate.
        if !power.is_finite() || power <= f64::EPSILON * (end - start) as f64 {
            return None;
        }
        let fraction = error / power;
        if !(100. * fraction).is_finite() {
            return None;
        }
        // |a-b|² = (|a|-|b|)² + 2|a||b|(1-cos(Δφ)). The second term
        // also vanishes when either magnitude is zero. No phase unwrapping
        // is needed. Avoid assigning a phase fraction to roundoff alone.
        let phase = (fraction > f64::EPSILON).then(|| (1. - magnitude_error / error).clamp(0., 1.));
        Some((fraction, phase))
    };
    let outer = has_outer_interval(rmin, rmax)
        .then(|| ratio(rmax - 1.))
        .flatten();
    Comparison {
        rmin,
        rmax,
        full: ratio(rmin).map(|(fraction, _)| fraction),
        outer: outer.map(|(fraction, _)| fraction),
        outer_phase_share: outer.and_then(|(_, phase)| phase),
    }
}

impl Comparison {
    /// Indicate when the outer 1 Å is distinct from the selected fit range.
    pub fn has_outer(&self) -> bool {
        has_outer_interval(self.rmin, self.rmax)
    }

    /// Format the same interval percentages for the plot and Markdown report.
    pub fn summary(&self) -> String {
        let interval = |lower: f64, fraction: Option<f64>| {
            let value =
                fraction.map_or_else(|| "unavailable".into(), |v| format!("{:.4}%", 100. * v));
            format!("{lower:.2}–{:.2} Å {value}", self.rmax)
        };
        let mut text = format!("Complex R residual · {}", interval(self.rmin, self.full));
        if self.has_outer() {
            text.push_str(" · ");
            text.push_str(&interval(self.rmax - 1., self.outer));
            if let Some(share) = self.outer_phase_share {
                text.push_str(&format!(
                    " · Phase accounts for {:.1}% of the outer error",
                    100. * share
                ));
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::DVector;

    #[test]
    fn complex_error_uses_the_plot_arrays_and_half_open_intervals() {
        let measured = TransformOutput {
            kstep: 0.05,
            r: DVector::from_vec(vec![0., 1., 2., 3., 4., 5.]),
            kwin: DVector::zeros(0),
            chir: vec![Default::default(); 6],
            chir_re: DVector::from_vec(vec![0., 0., 3., 0., 1., 0.]),
            chir_im: DVector::from_vec(vec![0., 0., 4., 0., 0., 0.]),
            chir_mag: DVector::from_vec(vec![0., 0., 5., 0., 1., 0.]),
            mask_indices: vec![],
        };
        let mut fitted = measured.clone();
        fitted.chir_re[1] = 100.;
        fitted.chir_im[2] = 3.;
        // Same magnitude but a different phase at 4 Å.
        fitted.chir_re[4] = 0.;
        fitted.chir_im[4] = 1.;
        fitted.chir_im[5] = 100.;
        let comparison = compare(&measured, &fitted, 1.15, 5.);
        assert_eq!(comparison.full, Some(3. / 26.));
        assert_eq!(comparison.outer, Some(2.));
        assert_eq!(comparison.outer_phase_share, Some(1.));
        assert!(comparison.summary().contains("100.0% of the outer error"));
        let mut scaled = measured.clone();
        scaled.chir_re[4] *= 2.;
        let amplitude = compare(&measured, &scaled, 1.15, 5.);
        assert_eq!(amplitude.outer, Some(1.));
        assert_eq!(amplitude.outer_phase_share, Some(0.));
        assert_eq!(
            compare(&measured, &measured, 1.15, 5.).outer_phase_share,
            None
        );
        assert!(comparison.summary().contains("4.00–5.00 Å 200.0000%"));
        let narrow = compare(&measured, &fitted, 4., 5.);
        assert_eq!(narrow.full, comparison.outer);
        assert_eq!(narrow.outer, None);
        assert_eq!(narrow.summary().matches('%').count(), 1);
        assert_eq!(compare(&measured, &fitted, 1.2, 2.2).outer, None);
        let decimal = compare(&measured, &fitted, 1.14, 2.14);
        assert_eq!(decimal.outer, None);
        assert_eq!(decimal.summary().matches("1.14–2.14").count(), 1);
        assert_eq!(compare(&measured, &fitted, 1.2, 1.8).full, None);
        let mut weak = measured;
        weak.chir_re[4] = 1e-12;
        let comparison = compare(&weak, &fitted, 1.15, 5.);
        assert!(comparison.full.is_some());
        assert_eq!(comparison.outer, None);
        assert!(comparison.summary().contains("unavailable"));
    }
}
