//! Conditional probabilities for a fixed library of normalized edge spectra.
//!
//! A model specifies which components are present. Its prior mass is divided
//! among positive allocations summing to one, so refining the fraction grid
//! does not give larger models more *prior* probability. This calculation
//! never treats the number of converged starts as a measure of support.
use super::{require, RmcError};
use nalgebra::{Cholesky, DMatrix, Dyn};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

mod confidence;
mod particles;
pub use confidence::{ExclusiveCandidateFit, PhaseConfidence, PhaseModelFit};
pub use particles::{ParticleComparison, ParticlePosterior, ParticleSizeContribution};

/// Two distinct summaries of one measurement and a fixed library of spectra.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseComparison {
    /// Model probabilities and marginal credible intervals on the chosen grid.
    pub posterior: PhasePosterior,
    /// Simultaneous measurement bounds independent of the grid and model priors.
    pub confidence: PhaseConfidence,
}

/// One prespecified alternative to the complete reference library in reXAFS 0.2.18.
/// Use [PhaseEvidence::compare_variants] to keep structural alternatives
/// separate from the physical phases that can coexist in a mixture.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhaseVariant {
    /// Dimensionless χ predictions in the same phase order, k grid, calibration
    /// and normalization as [PhaseEvidence::spectra]. Include S₀² once.
    pub spectra: Vec<Vec<f64>>,
    /// Positive prior weight relative to the baseline library's weight of one.
    /// Equal weights suit equally plausible alternatives. Duplicate libraries
    /// receive their combined weight, so split the prior deliberately.
    pub prior_weight: f64,
}

/// Support for one library after integrating over the common phase models.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseVariantProbability {
    /// Normalized prior probability of this library.
    pub prior: f64,
    /// Probability of this library given the measurement and all stated priors.
    pub posterior: f64,
    /// Smallest squared whitened residual on this library's grid.
    pub min_chi_square: f64,
    /// [Grid resolution](PhasePosterior::max_whitened_grid_step) for this library.
    pub max_whitened_grid_step: f64,
    /// Simultaneous bounds and residual diagnostics computed using this library alone.
    pub confidence: PhaseConfidence,
    /// Posterior mean of each edge fraction multiplied by the indicator for
    /// this library, in [PhaseEvidence::spectra] order (since 0.3.0). Entries
    /// sum to [Self::posterior]. Summing a component over libraries gives its
    /// pooled mean. With exclusively singleton models an entry is the joint
    /// probability of the library and that structure. Older results deserialize
    /// with an empty vector because the joint weights cannot be recovered from
    /// marginal probabilities alone.
    #[serde(default)]
    pub joint_edge_means: Vec<f64>,
    /// Conservative lack-of-fit check over all allowed models (since 0.3.0).
    /// Absent only for older results saved without this check.
    #[serde(default)]
    pub model_fit: Option<PhaseModelFit>,
}

/// Structural uncertainty across a prespecified set of libraries in reXAFS 0.2.18.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseVariantComparison {
    /// Model probabilities, marginal fractions and predicted χ averaged over
    /// libraries. Grid counts include every library. Diagnostics give the
    /// smallest misfit and the largest grid step across libraries.
    pub posterior: PhasePosterior,
    /// Baseline first, followed by the alternatives in input order.
    pub variants: Vec<PhaseVariantProbability>,
    /// Per phase, the sorted union of all nonempty confidence intervals.
    /// Disjoint closed ranges stay separate. An empty list means no library
    /// returned a physical interval for that phase. Consult each library's
    /// diagnostics before reporting. Ranges for different phases may come
    /// from different libraries and need not form a feasible mixture.
    pub confidence_union: Vec<Vec<[f64; 2]>>,
}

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

/// Marginal fraction averaged over all supplied models and libraries.
///
/// [PhasePosterior] reports fractions of the normalized absorption edge.
/// [ParticlePosterior] reports fractions of the number of particles.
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
    /// Number of positive allocations for this hypothesis across all libraries.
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
    /// Total number of evaluated fraction vectors, counting each library separately.
    pub grid_count: usize,
    /// Largest change in predicted χ, in noise standard deviations, when
    /// transferring one grid unit between phases allowed in the same model.
    /// Zero for singleton models alone. Above one, the grid can skip a narrow
    /// likelihood peak. Increase the denominator and check convergence before
    /// interpreting a discrete result as a continuous concentration.
    pub max_whitened_grid_step: f64,
    /// Smallest squared whitened residual over all models.
    pub min_chi_square: f64,
    /// Predicted χ averaged over model, fraction and any library uncertainty.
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

// Factor the shared measurement covariance once, irrespective of library count.
enum Whitening<'a> {
    Independent(&'a [f64]),
    Correlated(Cholesky<f64, Dyn>),
}

impl PhaseEvidence {
    fn whitening(&self) -> Result<Whitening<'_>, RmcError> {
        let points = self.k.len();
        let on_grid = |v: &[f64]| v.len() == points && v.iter().all(|x| x.is_finite());
        require(
            points > 0
                && on_grid(&self.k)
                && self.k.windows(2).all(|w| w[0] < w[1])
                && on_grid(&self.chi)
                && !self.spectra.is_empty(),
            "expected finite observations and phase spectra on a common increasing k grid",
        )?;
        match &self.noise {
            PhaseNoise::StandardErrors(errors) => {
                require(
                    on_grid(errors) && errors.iter().all(|&e| e > 0.),
                    "provide one finite positive standard error per independent k point",
                )?;
                Ok(Whitening::Independent(errors))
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
                Ok(Whitening::Correlated(factor))
            }
        }
    }

    /// Compare fixed spectra with an independent measurement in reXAFS 0.2.18.
    ///
    /// Use this when reporting both Bayesian probabilities and error bars.
    /// The confidence bounds allow all continuous mixtures of the library,
    /// even if a phase is absent from the prior. Both summaries assume calibrated
    /// Gaussian measurement errors and fixed spectra. Neither accounts for
    /// unknown systematic error. Check alternative structures on held-out scans.
    /// Inspect both [residual fit](PhaseConfidence::residual_p_value) and
    /// [grid resolution](PhasePosterior::max_whitened_grid_step) before reporting.
    ///
    /// Borrows all inputs and returns owned summaries. Invalid grids, noise,
    /// model sets or nonfinite calculations return an error. See
    /// [the phase comparison guide](https://github.com/Ameyanagi/rexafs/blob/dev/doc/rmc-gradient.md#estimate-phase-probabilities-and-intervals).
    pub fn compare(&self) -> Result<PhaseComparison, RmcError> {
        let mut grid = self.grid_posterior(&[], true)?;
        Ok(PhaseComparison {
            posterior: grid.posterior,
            confidence: grid.variants.pop().unwrap().confidence,
        })
    }

    /// Compare prespecified reference libraries with one measurement in reXAFS 0.2.18.
    ///
    /// The baseline [Self::spectra] has weight one. Alternatives must preserve
    /// its phase identities and order. All libraries use the same [Self::noise],
    /// calibration, phase-model priors and uniform positive allocations.
    /// [Bayesian model averaging](https://sites.stat.washington.edu/www/research/online/hoeting1999.pdf)
    /// weights each library by its prior times the likelihood averaged over
    /// models and allocations. Quantiles include absence and pool all libraries.
    /// Inspect [PhaseVariantProbability::model_fit] as well. The most probable
    /// structure or mixture can still predict the measurement poorly.
    ///
    /// The confidence union includes every library regardless of probability
    /// or residual fit. It contains the correct library's simultaneous bounds,
    /// so it retains at least 95% repeated-measurement coverage if at least one
    /// fixed library predicts the true mean at the true fractions under the
    /// stated Gaussian noise. Unknown errors shared by all libraries can still
    /// bias every result. Choose alternatives independently of this observation.
    ///
    /// Borrows the inputs and returns owned results. An empty slice gives the
    /// baseline alone. In addition to [Self::compare] errors, incompatible
    /// dimensions, nonpositive or nonfinite weights and grids exceeding two
    /// million allocations across all libraries return an error.
    pub fn compare_variants(
        &self,
        alternatives: &[PhaseVariant],
    ) -> Result<PhaseVariantComparison, RmcError> {
        Ok(self.grid_posterior(alternatives, true)?.comparison())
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
    /// Check [grid resolution](PhasePosterior::max_whitened_grid_step) and
    /// repeat on finer grids before varying the priors. Use [Self::compare]
    /// to check the residual fit and obtain simultaneous confidence bounds.
    pub fn posterior(&self) -> Result<PhasePosterior, RmcError> {
        Ok(self.grid_posterior(&[], false)?.posterior)
    }

    fn grid_posterior(
        &self,
        alternatives: &[PhaseVariant],
        with_confidence: bool,
    ) -> Result<Grid, RmcError> {
        const MAX_GRID: usize = 2_000_000;
        let libraries = std::iter::once((&self.spectra, 1.))
            .chain(alternatives.iter().map(|v| (&v.spectra, v.prior_weight)));
        let library_count = alternatives.len() + 1;
        let mut library_prior_sum = 0.;
        for (spectra, weight) in libraries.clone() {
            require(
                spectra.len() == self.spectra.len()
                    && spectra.iter().all(|s| s.len() == self.k.len() && s.iter().all(|x| x.is_finite()))
                    && weight.is_finite() && weight > 0.,
                "each phase library needs matching finite spectra and a positive finite prior weight",
            )?;
            library_prior_sum += weight;
        }
        require(
            library_prior_sum.is_finite(),
            "phase library prior sum overflow",
        )?;
        let whitening = self.whitening()?;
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
                count <= MAX_GRID / library_count - grid_count,
                "phase grid exceeds two million allocations across all libraries",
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
        for model in &mut models {
            model.prior /= prior_sum;
        }

        let n = self.spectra.len();
        let fraction = |v: usize| v as f64 / self.denominator as f64;
        let mut variants = Vec::new();
        let mut scores = Vec::with_capacity(grid_count * library_count);
        let mut joint = Vec::with_capacity(models.len() * library_count);
        let exclusive = models.iter().all(|m| m.phases.len() == 1);
        let mut min_chi_square = f64::INFINITY;
        let mut max_whitened_grid_step = 0_f64;
        for (spectra, weight) in libraries.clone() {
            // Subtract this library's first spectrum before whitening. Unit-sum
            // mixtures are unchanged and contrasts do not use the observation.
            let mut system = DMatrix::from_fn(self.k.len(), n + 1, |i, j| {
                spectra.get(j).unwrap_or(&self.chi)[i] - spectra[0][i]
            });
            match &whitening {
                Whitening::Independent(errors) => {
                    for (mut row, &error) in system.row_iter_mut().zip(*errors) {
                        row /= error;
                    }
                }
                Whitening::Correlated(factor) => require(
                    factor.l_dirty().solve_lower_triangular_mut(&mut system),
                    "could not whiten phase spectra with the supplied covariance",
                )?,
            }
            require(
                system.iter().all(|v| v.is_finite()),
                "nonfinite whitened phase residual",
            )?;
            // QR on the full residual columns retains discrepancies orthogonal
            // to the phase contrasts. These matter when comparing libraries.
            let mut residuals = system.columns(0, n).into_owned();
            for mut column in residuals.column_iter_mut() {
                column -= system.column(n);
            }
            let r = residuals.qr().r();
            let mut residual = vec![0.; r.nrows()];
            let mut library_min = f64::INFINITY;
            let mut step = 0_f64;
            let mut test_chi_square = f64::INFINITY;
            let mut candidates = Vec::new();
            let df = self.k.len();
            for model in &mut models {
                // Moving 1/D of the edge between two phases changes the
                // prediction by their whitened contrast divided by D.
                let mut model_step = 0_f64;
                for (index, &i) in model.phases.iter().enumerate() {
                    for &j in &model.phases[..index] {
                        let distance = (system.column(i) - system.column(j)).norm();
                        model_step = model_step.max(distance / self.denominator as f64);
                    }
                }
                step = step.max(model_step);
                let mut best = f64::INFINITY;
                allocations(self.denominator, model.phases.len(), |units| {
                    residual.fill(0.);
                    for (&index, &amount) in model.phases.iter().zip(units) {
                        let w = fraction(amount);
                        for (v, x) in residual.iter_mut().zip(r.column(index)) {
                            *v += w * x;
                        }
                    }
                    let score = residual.iter().map(|v| v * v).sum::<f64>();
                    best = best.min(score);
                    scores.push(score);
                });
                joint.push(best);
                model.min_chi_square = model.min_chi_square.min(best);
                library_min = library_min.min(best);
                if with_confidence {
                    // A continuous mixture may lie between positive grid
                    // allocations. Bound its rounding error separately for
                    // each allowed model. See PhaseModelFit.
                    let adjusted = if model.phases.len() == 1 {
                        if exclusive {
                            candidates.push(ExclusiveCandidateFit {
                                phase: model.phases[0],
                                chi_square: best,
                                p_value: confidence::chi_square_tail(best, df).unwrap(),
                            });
                        }
                        best
                    } else {
                        let allowance = (model.phases.len() - 1) as f64 * model_step;
                        (best.sqrt() - allowance).max(0.).powi(2)
                    };
                    test_chi_square = test_chi_square.min(adjusted);
                }
            }
            require(step.is_finite(), "nonfinite phase grid step")?;
            max_whitened_grid_step = max_whitened_grid_step.max(step);
            min_chi_square = min_chi_square.min(library_min);
            if with_confidence {
                variants.push(PhaseVariantProbability {
                    prior: weight / library_prior_sum,
                    posterior: 0.,
                    min_chi_square: library_min,
                    max_whitened_grid_step: step,
                    confidence: confidence::bounds(&system)?,
                    joint_edge_means: Vec::new(),
                    model_fit: Some(PhaseModelFit {
                        df,
                        test_chi_square,
                        best_p_value: confidence::chi_square_tail(test_chi_square, df).unwrap(),
                        candidates,
                    }),
                });
            }
        }
        require(
            scores.iter().all(|v| v.is_finite()),
            "nonfinite phase chi-square",
        )?;

        // Each model-library pair has a uniform prior over its allocations.
        // Center each block at its own minimum so even a poorly fitting
        // block has at least one unit weight before normalization. Replace
        // that minimum with its log mass relative to the global best fit.
        let mut rest = scores.as_mut_slice();
        let mut peak = f64::NEG_INFINITY;
        for ((_, weight), block) in libraries.clone().zip(joint.chunks_mut(models.len())) {
            for (model, value) in models.iter().zip(block) {
                let (local, tail) = rest.split_at_mut(model.grid_count);
                rest = tail;
                let mut normalizer = ProbabilitySum::default();
                for score in local.iter_mut() {
                    *score = (-0.5 * (*score - *value)).exp();
                    normalizer.add(*score);
                }
                for score in local {
                    *score /= normalizer.sum;
                }
                *value = weight.ln()
                    + model.prior.ln()
                    + (normalizer.sum / model.grid_count as f64).ln()
                    - 0.5 * (*value - min_chi_square);
                peak = peak.max(*value);
            }
        }
        let mut mass = ProbabilitySum::default();
        for value in &mut joint {
            *value = (*value - peak).exp();
            mass.add(*value);
        }
        require(
            mass.sum.is_finite() && mass.sum > 0.,
            "phase posterior normalization failed",
        )?;

        // Pool allocation probabilities before taking quantiles. For the
        // predicted spectrum retain the dependence of fractions on library.
        let mut conditional = scores.iter_mut();
        let mut marginals = vec![BTreeMap::<usize, ProbabilitySum>::new(); n];
        let mut model_mass = vec![ProbabilitySum::default(); models.len()];
        let mut prediction = vec![ProbabilitySum::default(); self.k.len()];
        for (index, ((spectra, _), block)) in libraries.zip(joint.chunks(models.len())).enumerate()
        {
            let mut library_mass = ProbabilitySum::default();
            let mut means = vec![ProbabilitySum::default(); n];
            for ((model, total), value) in models.iter().zip(&mut model_mass).zip(block) {
                let probability = value / mass.sum;
                total.add(probability);
                library_mass.add(probability);
                allocations(self.denominator, model.phases.len(), |units| {
                    let score = conditional.next().unwrap();
                    let w = probability * *score;
                    // Reuse the score buffer for joint allocation probabilities.
                    *score = w;
                    for (&i, &amount) in model.phases.iter().zip(units) {
                        marginals[i].entry(amount).or_default().add(w);
                        means[i].add(w * fraction(amount));
                    }
                });
            }
            if with_confidence {
                variants[index].posterior = library_mass.sum.min(1.);
                variants[index].joint_edge_means = means.iter().map(|mean| mean.sum).collect();
            }
            for (spectrum, mean) in spectra.iter().zip(means) {
                for (y, x) in prediction.iter_mut().zip(spectrum) {
                    y.add(x * mean.sum);
                }
            }
        }
        for (model, total) in models.iter_mut().zip(model_mass) {
            model.posterior = total.sum.min(1.);
            model.grid_count *= library_count;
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
            components.push(contribution(
                histogram
                    .iter()
                    .map(|(&amount, bin)| (fraction(amount), bin.sum)),
                prior_present.sum,
                p_present.sum,
                self.threshold,
            ));
        }
        let posterior = PhasePosterior {
            models,
            components,
            grid_count: grid_count * library_count,
            max_whitened_grid_step,
            min_chi_square,
            mean_chi: prediction.into_iter().map(|y| y.sum).collect(),
        };
        Ok(Grid {
            posterior,
            variants,
            weights: scores,
        })
    }
}

struct Grid {
    posterior: PhasePosterior,
    variants: Vec<PhaseVariantProbability>,
    // Ordered by library, then model, then the order of allocations().
    weights: Vec<f64>,
}

impl Grid {
    fn comparison(self) -> PhaseVariantComparison {
        let Self {
            posterior,
            variants,
            ..
        } = self;
        let mut confidence_union = vec![Vec::<[f64; 2]>::new(); posterior.components.len()];
        for (i, ranges) in confidence_union.iter_mut().enumerate() {
            let mut intervals: Vec<_> = variants
                .iter()
                .filter_map(|v| v.confidence.intervals[i])
                .collect();
            intervals.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
            for [lo, hi] in intervals {
                match ranges.last_mut() {
                    Some([_, end]) if lo <= *end => *end = hi.max(*end),
                    _ => ranges.push([lo, hi]),
                }
            }
        }
        PhaseVariantComparison {
            posterior,
            variants,
            confidence_union,
        }
    }
}

// Consume sorted (fraction, posterior probability) pairs, including zero.
fn contribution(
    bins: impl Iterator<Item = (f64, f64)> + Clone,
    prior_present: f64,
    p_present: f64,
    threshold: f64,
) -> PhaseContribution {
    let mut quantiles = [0.; 3];
    let mut next = 0;
    let mut total = ProbabilitySum::default();
    for (_, prob) in bins.clone() {
        total.add(prob);
    }
    // Use the first crossing, allowing one ulp for rounding the tie.
    let cutoffs = [0.025, 0.5, 0.975].map(|p| (p * total.sum).next_down());
    let mut cumulative = ProbabilitySum::default();
    let mut mean = ProbabilitySum::default();
    let mut p_at_least_threshold = ProbabilitySum::default();
    for (x, prob) in bins {
        mean.add(x * prob);
        if x >= threshold {
            p_at_least_threshold.add(prob);
        }
        cumulative.add(prob);
        while next < 3 && cumulative.sum >= cutoffs[next] {
            quantiles[next] = x;
            next += 1;
        }
    }
    PhaseContribution {
        prior_present: prior_present.min(1.),
        p_present: p_present.min(1.),
        p_at_least_threshold: p_at_least_threshold.sum.min(p_present).min(1.),
        mean: mean.sum.min(1.),
        quantiles,
    }
}

#[cfg(test)]
mod tests;
