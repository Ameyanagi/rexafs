//! Conditional probabilities for a fixed library of normalized edge spectra.
//!
//! A model specifies which components are present. Its prior mass is divided
//! among positive allocations summing to one, so refining the fraction grid
//! does not give larger models more *prior* probability. This calculation
//! never treats the number of converged starts as a measure of support.
use super::{require, RmcError};
use nalgebra::DMatrix;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Uncertainty of the measured mean χ on its original k grid.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseNoise {
    /// One positive standard error per independent observation.
    StandardErrors(Vec<f64>),
    /// Symmetric positive-definite covariance of χ, in k order.
    Covariance(Vec<Vec<f64>>),
}

/// A discrete hypothesis about the set of contributing phases.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhaseModel {
    /// Strictly increasing zero-based indices into [`PhaseEvidence::spectra`].
    /// All omitted components have exactly zero contribution.
    pub phases: Vec<usize>,
    /// Positive relative probability, normalized over the supplied models.
    pub prior_weight: f64,
}

/// One independently calibrated observation and fixed candidate spectra.
///
/// Supply the raw dimensionless χ values on a common k grid, without any k
/// weighting, window or Fourier transform. Include S₀² in each candidate
/// spectrum exactly once. The [`PhaseNoise`] must describe the observation,
/// including its preprocessing. Relative fit weights are insufficient.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhaseEvidence {
    /// Shared wavenumbers in inverse Å.
    pub k: Vec<f64>,
    /// Measured χ on the shared grid.
    pub chi: Vec<f64>,
    /// Predicted χ for each pure component on that grid, in phase order.
    pub spectra: Vec<Vec<f64>>,
    /// Measurement errors or their full covariance.
    pub noise: PhaseNoise,
    /// Distinct nonempty sets of components to compare.
    pub models: Vec<PhaseModel>,
    /// Fractions are multiples of 1/denominator. Check sensitivity by increasing it.
    pub denominator: usize,
    /// Practical minimum contribution, in (0, 1].
    pub threshold: f64,
}

/// Contribution to one normalized absorption edge, averaged over all models.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseContribution {
    /// Probability of nonzero contribution before seeing the data.
    pub prior_present: f64,
    /// Posterior probability of nonzero contribution.
    pub p_present: f64,
    /// Posterior probability of at least the specified threshold.
    pub p_at_least_threshold: f64,
    /// Posterior mean fraction, including the mass at zero.
    pub mean: f64,
    /// Equal-tail 2.5%, 50% and 97.5% quantiles, including the mass at zero.
    pub quantiles: [f64; 3],
}

/// Posterior probability and fit diagnostic for one supplied hypothesis.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseModelProbability {
    /// Indices of the present components.
    pub phases: Vec<usize>,
    /// Prior probability of the hypothesis.
    pub prior: f64,
    /// Probability of the hypothesis given the data and the stated assumptions.
    pub posterior: f64,
    /// Number of positive allocations on this hypothesis's simplex.
    pub grid_count: usize,
    /// Smallest squared whitened residual on this grid.
    pub min_chi_square: f64,
}

/// Exact enumeration on the supplied finite grid, conditional on fixed spectra,
/// model priors, calibration and Gaussian measurement errors.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhasePosterior {
    /// Hypotheses in input order.
    pub models: Vec<PhaseModelProbability>,
    /// Marginal contributions in input spectrum order.
    pub components: Vec<PhaseContribution>,
    /// Total number of evaluated fraction vectors.
    pub grid_count: usize,
    /// Smallest squared whitened residual over all models.
    pub min_chi_square: f64,
    /// Predicted χ averaged over model and fraction uncertainty.
    pub mean_chi: Vec<f64>,
}

// A rounded-down cumulative probability at a quantile can move the reported
// endpoint by an entire grid step. Compensate both the bins and their prefix.
#[derive(Clone, Copy, Default)]
struct ProbabilitySum {
    sum: f64,
    correction: f64,
}

impl ProbabilitySum {
    fn add(&mut self, value: f64) {
        let adjusted = value - self.correction;
        let next = self.sum + adjusted;
        self.correction = (next - self.sum) - adjusted;
        self.sum = next;
    }
}

// Visit each strictly positive composition of a fixed total exactly once.
// The prefix to the left of the pivot stays fixed. After decreasing the
// pivot, put all remaining units except the required ones in its successor.
fn allocations(total: usize, parts: usize, mut visit: impl FnMut(&[usize])) {
    let mut counts = vec![1; parts];
    counts[0] = total - parts + 1;
    loop {
        visit(&counts);
        let Some(pivot) = counts[..parts - 1].iter().rposition(|&v| v > 1) else {
            return;
        };
        counts[pivot] -= 1;
        let last = counts[parts - 1];
        counts[parts - 1] = 1;
        counts[pivot + 1] = last + 1;
    }
}

impl PhaseEvidence {
    fn whitened_residuals(&self) -> Result<DMatrix<f64>, RmcError> {
        let points = self.k.len();
        let on_grid = |v: &[f64]| v.len() == points && v.iter().all(|x| x.is_finite());
        require(
            points > 0
                && on_grid(&self.k)
                && self.k.windows(2).all(|w| w[0] < w[1])
                && on_grid(&self.chi)
                && !self.spectra.is_empty()
                && self.spectra.iter().all(|s| on_grid(s)),
            "expected finite observations and phase spectra on a common increasing k grid",
        )?;
        // Unit-sum fractions let us subtract the observation from every
        // column first. QR preserves the norm and avoids normal equations.
        let mut residuals = DMatrix::from_fn(points, self.spectra.len(), |i, j| {
            self.spectra[j][i] - self.chi[i]
        });
        match &self.noise {
            PhaseNoise::StandardErrors(errors) => {
                require(
                    on_grid(errors) && errors.iter().all(|&e| e > 0.),
                    "provide one finite positive standard error per independent k point",
                )?;
                for (mut row, &error) in residuals.row_iter_mut().zip(errors) {
                    row /= error;
                }
            }
            PhaseNoise::Covariance(rows) => {
                require(
                    rows.len() == points
                        && rows.iter().all(|row| on_grid(row))
                        && (0..points).all(|i| (0..i).all(|j| rows[i][j] == rows[j][i])),
                    "expected a finite symmetric covariance matrix on the k grid",
                )?;
                let covariance = DMatrix::from_fn(points, points, |i, j| rows[i][j]);
                let factor = covariance.cholesky().ok_or_else(|| {
                    RmcError::Invalid("the measurement covariance must be positive definite".into())
                })?;
                require(
                    factor.l_dirty().solve_lower_triangular_mut(&mut residuals),
                    "could not whiten phase spectra with the supplied covariance",
                )?;
            }
        }
        require(
            residuals.iter().all(|v| v.is_finite()),
            "nonfinite whitened phase residual",
        )?;
        Ok(residuals.qr().r())
    }

    /// Compare discrete structures or mixtures with a common Gaussian likelihood.
    ///
    /// Singleton models represent mutually exclusive alternatives. For a
    /// mixture include each plausible set of present phases as a model. A
    /// model with m phases uses all C(denominator − 1, m − 1) positive
    /// allocations with equal conditional prior. The combined grid is limited
    /// to two million allocations. Use a smaller candidate list for larger
    /// problems. No inverse Hessian or asymptotic significance test is used.
    ///
    /// Use independent data when fitting the candidate structures to another
    /// spectrum. Noise, spectra and model priors are treated as known.
    /// The returned probabilities are relative to the supplied hypotheses.
    /// Always inspect absolute residuals and sensitivity to prior and grid.
    pub fn posterior(&self) -> Result<PhasePosterior, RmcError> {
        const MAX_GRID: usize = 2_000_000;
        require(
            self.denominator > 0
                && self.threshold > 0.
                && self.threshold <= 1.
                && !self.models.is_empty(),
            "expected a positive fraction denominator, a threshold in (0,1] and at least one model",
        )?;
        let mut seen = HashSet::new();
        let mut grid_count = 0;
        let mut models = Vec::with_capacity(self.models.len());
        let mut prior_sum = 0.;
        for model in &self.models {
            let phases = &model.phases;
            require(
                !phases.is_empty() && phases.len() <= self.denominator
                    && phases.iter().all(|&i| i < self.spectra.len())
                    && phases.windows(2).all(|w| w[0] < w[1])
                    && seen.insert(phases)
                    && model.prior_weight.is_finite() && model.prior_weight > 0.,
                "each phase model needs a distinct sorted set of valid indices, a positive prior and enough grid units",
            )?;
            let n = self.denominator - 1;
            let k = phases.len() - 1;
            let mut count = 1usize;
            for i in 1..=k.min(n - k) {
                count = count.checked_mul(n + 1 - i).map_or(MAX_GRID + 1, |v| v / i);
                if count > MAX_GRID {
                    break;
                }
            }
            require(
                count <= MAX_GRID - grid_count,
                "phase grid exceeds two million allocations",
            )?;
            grid_count += count;
            prior_sum += model.prior_weight;
            models.push(PhaseModelProbability {
                phases: phases.clone(),
                prior: model.prior_weight,
                posterior: 0.,
                grid_count: count,
                min_chi_square: f64::INFINITY,
            });
        }
        require(prior_sum.is_finite(), "phase prior sum overflow")?;
        let r = self.whitened_residuals()?;
        let fraction = |v: usize| v as f64 / self.denominator as f64;
        let mut residual = vec![0.; r.nrows()];
        let mut scores = Vec::with_capacity(grid_count);
        let mut min_chi_square = f64::INFINITY;
        for model in &mut models {
            model.prior /= prior_sum;
            allocations(self.denominator, model.phases.len(), |units| {
                residual.fill(0.);
                for (&index, &amount) in model.phases.iter().zip(units) {
                    let w = fraction(amount);
                    for (v, x) in residual.iter_mut().zip(r.column(index)) {
                        *v += w * x;
                    }
                }
                let score = residual.iter().map(|v| v * v).sum::<f64>();
                model.min_chi_square = model.min_chi_square.min(score);
                scores.push(score);
            });
            min_chi_square = min_chi_square.min(model.min_chi_square);
        }
        require(
            scores.iter().all(|v| v.is_finite()),
            "nonfinite phase chi-square",
        )?;

        // Average likelihoods within each model before comparing models.
        // Subtracting the best misfit keeps even poor absolute fits in range.
        let mut rest = scores.as_mut_slice();
        let mut peak = f64::NEG_INFINITY;
        for model in &mut models {
            let (local, tail) = rest.split_at_mut(model.grid_count);
            rest = tail;
            let mut normalizer = ProbabilitySum::default();
            for value in local.iter_mut() {
                *value = (-0.5 * (*value - model.min_chi_square)).exp();
                normalizer.add(*value);
            }
            let normalizer = normalizer.sum;
            for value in local {
                *value /= normalizer;
            }
            let log_mass = model.prior.ln() + (normalizer / model.grid_count as f64).ln()
                - 0.5 * (model.min_chi_square - min_chi_square);
            peak = peak.max(log_mass);
            model.posterior = log_mass;
        }
        let mut mass = ProbabilitySum::default();
        for model in &mut models {
            model.posterior = (model.posterior - peak).exp();
            mass.add(model.posterior);
        }
        let mass = mass.sum;
        require(
            mass.is_finite() && mass > 0.,
            "phase posterior normalization failed",
        )?;
        let mut scores = scores.into_iter();
        let mut marginals = vec![BTreeMap::<usize, ProbabilitySum>::new(); self.spectra.len()];
        for model in &mut models {
            model.posterior /= mass;
            allocations(self.denominator, model.phases.len(), |units| {
                let w = model.posterior * scores.next().unwrap();
                for (&i, &amount) in model.phases.iter().zip(units) {
                    marginals[i].entry(amount).or_default().add(w);
                }
            });
        }
        let mut components = Vec::with_capacity(marginals.len());
        for (i, mut histogram) in marginals.into_iter().enumerate() {
            let mut prior_present = ProbabilitySum::default();
            let mut p_present = ProbabilitySum::default();
            let mut absent = ProbabilitySum::default();
            for model in &models {
                if model.phases.binary_search(&i).is_ok() {
                    prior_present.add(model.prior);
                    p_present.add(model.posterior);
                } else {
                    absent.add(model.posterior);
                }
            }
            histogram.insert(0, absent);
            let mut quantiles = [0.; 3];
            let mut next = 0;
            let mut total = ProbabilitySum::default();
            for bin in histogram.values() {
                total.add(bin.sum);
            }
            // Use the first crossing, allowing one ulp for rounding the tie.
            let cutoffs = [0.025, 0.5, 0.975].map(|p| (p * total.sum).next_down());
            let mut cumulative = ProbabilitySum::default();
            let mut mean = ProbabilitySum::default();
            let mut p_at_least_threshold = ProbabilitySum::default();
            for (amount, bin) in histogram {
                let prob = bin.sum;
                let x = fraction(amount);
                mean.add(x * prob);
                if x >= self.threshold {
                    p_at_least_threshold.add(prob);
                }
                cumulative.add(prob);
                while next < 3 && cumulative.sum >= cutoffs[next] {
                    quantiles[next] = x;
                    next += 1;
                }
            }
            components.push(PhaseContribution {
                prior_present: prior_present.sum.min(1.),
                p_present: p_present.sum.min(1.),
                p_at_least_threshold: p_at_least_threshold.sum.min(p_present.sum).min(1.),
                mean: mean.sum,
                quantiles,
            });
        }
        let mean_chi = (0..self.k.len())
            .map(|j| {
                self.spectra
                    .iter()
                    .zip(&components)
                    .map(|(s, c)| s[j] * c.mean)
                    .sum()
            })
            .collect();
        Ok(PhasePosterior {
            models,
            components,
            grid_count,
            min_chi_square,
            mean_chi,
        })
    }
}

#[cfg(test)]
mod tests;
