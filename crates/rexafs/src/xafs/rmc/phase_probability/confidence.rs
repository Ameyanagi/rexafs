//! Prior-independent checks for a fixed spectral library.
//!
//! The response of any fixed linear estimator to a mixture is a convex
//! combination of its responses to the pure spectra. Bounding the bias by
//! those extreme responses also works for linearly dependent spectra.
use super::{require, ProbabilitySum, RmcError};
use errorfunctions::RealErrorFunctions;
use nalgebra::{DMatrix, SVD};
use serde::{Deserialize, Serialize};

/// Simultaneous 95% confidence bounds for *edge contributions* in reXAFS 0.2.18.
///
/// These bounds use all supplied spectra, including those excluded by the
/// Bayesian models. They allow continuous fractions and ignore the prior and
/// grid. Coverage requires the true mean to be a mixture of these fixed spectra
/// and the stated Gaussian measurement covariance to be correct. They do not
/// cover unknown structural, normalization or calibration errors.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseConfidence {
    /// Lower and upper fractions in spectrum order. An empty intersection with
    /// [0, 1] is `None`. Do not report a concentration from an incompatible fit.
    pub intervals: Vec<Option<[f64; 2]>>,
    /// Whether the intervals admit any nonnegative fractions summing to one.
    /// Passing this necessary check does not validate the structural library.
    pub admits_unit_sum: bool,
    /// Two-sided normal cutoff adjusted for the number of spectra.
    pub critical_z: f64,
    /// Number of independent spectral differences retained by the calculation.
    pub rank: usize,
    /// Squared whitened residual orthogonal to those differences. Inspect
    /// this alongside `residual_df`. Bias parallel to the differences is invisible.
    pub residual_chi_square: f64,
    /// Number of observations minus the fitted rank. Zero leaves no residual check.
    pub residual_df: usize,
    /// Probability under the fixed Gaussian model of an orthogonal residual
    /// at least this large. A very small value warns of lack of fit even when
    /// `admits_unit_sum` is true. `None` means there are no residual degrees of
    /// freedom. Extremely small probabilities can round to zero.
    pub residual_p_value: Option<f64>,
}

// The upper tail is Q(df/2, x) with x = chi_square/2. For odd df start with
// Q(1/2, x) = erfc(√x). For even df start the sum with Q(1, x) = exp(−x).
// Each successive term x^a exp(−x) / Γ(a+1) is the previous one times x/a.
// Work in logs because the initial terms can underflow even near the mean.
// https://dlmf.nist.gov/8.4.E6 and https://dlmf.nist.gov/8.8.E6
pub(super) fn chi_square_tail(chi_square: f64, df: usize) -> Option<f64> {
    if df == 0 {
        return None;
    }
    let x = chi_square / 2.;
    if x == 0. {
        return Some(1.);
    }
    let mut tail = ProbabilitySum::default();
    let mut log_term = ProbabilitySum::default();
    log_term.add(-x);
    let offset = (df % 2) as f64 / 2.;
    if offset > 0. {
        tail.add(RealErrorFunctions::erfc(x.sqrt()));
        log_term.add((std::f64::consts::FRAC_2_SQRT_PI * x.sqrt()).ln());
    }
    for i in 0..df / 2 {
        if i > 0 {
            let a = i as f64 + offset;
            log_term.add(x.ln() - a.ln());
        }
        tail.add(log_term.sum.exp());
    }
    Some(tail.sum.min(1.))
}

// Columns are whitened spectra followed by the observation, all relative to
// the first spectrum. No part of the estimator is learned from the observation.
pub(super) fn bounds(system: &DMatrix<f64>) -> Result<PhaseConfidence, RmcError> {
    let phases = system.ncols() - 1;
    let mut design = system.columns(0, phases).into_owned();
    let center = design.column_mean();
    for mut column in design.column_iter_mut() {
        column -= &center;
    }
    let observation = system.column(phases) - &center;
    let svd = SVD::new(design.clone(), true, true);
    let tolerance = f64::EPSILON * design.nrows().max(phases) as f64 * svd.singular_values.max();
    let rank = svd.rank(tolerance);
    let inverse = svd
        .pseudo_inverse(tolerance)
        .map_err(|e| RmcError::Invalid(e.into()))?;
    let estimate = &inverse * &observation;
    let residual_chi_square = (observation - &design * &estimate).norm_squared();
    require(residual_chi_square.is_finite(), "nonfinite phase residual")?;

    // Bonferroni's inequality needs no independence between the estimates.
    // Invert P(|Z| > z) = erfc(z/√2) for a standard normal Z.
    let mut low = 0.;
    let mut critical_z = 12.;
    for _ in 0..54 {
        let z = (low + critical_z) / 2.;
        if RealErrorFunctions::erfc(z / std::f64::consts::SQRT_2) > 0.05 / phases as f64 {
            low = z;
        } else {
            critical_z = z;
        }
    }

    let mut intervals = Vec::with_capacity(phases);
    let mut lower = 0.;
    let mut upper = 0.;
    for (i, row) in inverse.row_iter().enumerate() {
        // For y = S f + error, f - A y = (I - A S) f - A error.
        // The unknown first term lies between the row extrema because
        // f is nonnegative and sums to one. The second has SD ||A_i||.
        let mut bias = -(row * &design);
        bias[i] += 1.;
        let radius = critical_z * row.norm();
        let lo = estimate[i] + bias.min() - radius;
        let hi = estimate[i] + bias.max() + radius;
        require(
            lo.is_finite() && hi.is_finite(),
            "nonfinite phase confidence bounds",
        )?;
        let bounds = [lo.max(0.), hi.min(1.)];
        lower += bounds[0];
        upper += bounds[1];
        intervals.push((bounds[0] <= bounds[1]).then_some(bounds));
    }
    let residual_df = design.nrows() - rank;
    Ok(PhaseConfidence {
        admits_unit_sum: intervals.iter().all(Option::is_some) && lower <= 1. && upper >= 1.,
        intervals,
        critical_z,
        rank,
        residual_chi_square,
        residual_df,
        residual_p_value: chi_square_tail(residual_chi_square, residual_df),
    })
}
