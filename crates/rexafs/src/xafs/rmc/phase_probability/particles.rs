//! Particle number fractions conditional on the same discrete edge mixture.
use super::{
    allocations, contribution, require, Grid, PhaseContribution, PhaseEvidence, PhaseVariant,
    PhaseVariantComparison, ProbabilitySum, RmcError,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Edge and particle summaries of one measurement in reXAFS (unreleased).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParticleComparison {
    /// The unchanged [PhaseEvidence::compare_variants] result. Its confidence
    /// bounds and component fractions refer to the normalized absorption edge.
    pub comparison: PhaseVariantComparison,
    /// Particle number fractions inferred from the same posterior allocations.
    pub particles: ParticlePosterior,
}

/// Distribution of particles among prespecified structures and sizes.
///
/// Fractions include the probability of absence. The threshold applies to
/// particle number fractions. Only mutually exclusive single-structure models
/// make the mean fraction equal to the probability of selecting that structure.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParticlePosterior {
    /// One summary per structure, in [PhaseEvidence::spectra] order.
    pub structures: Vec<PhaseContribution>,
    /// One summary per distinct atom count, in increasing order. Presence means
    /// at least one structure of this size occurs in the mixture.
    pub sizes: Vec<ParticleSizeContribution>,
    /// Prior mean number fractions in [Self::structures] order, including
    /// absence. These average over the specified model priors and uniform
    /// positive edge allocations before using the observed χ.
    pub prior_structure_means: Vec<f64>,
    /// Prior mean number fractions in [Self::sizes] order.
    pub prior_size_means: Vec<f64>,
    /// Upper bound on the change in any structure or size number fraction
    /// when transferring one edge grid unit between components of a permitted
    /// mixture, including steps to or from zero. Zero for singleton models alone.
    ///
    /// With denominator D and ratio R of largest to smallest atom count in
    /// a model, reXAFS uses R / (R + D − 1), maximized over mixture models.
    /// The bound includes boundary allocations even if absent from the prior.
    /// Very different sizes can yield large steps even for similar spectra.
    /// Increase D and check convergence of the reported particle fractions.
    pub max_number_grid_step: f64,
    /// Row v, column i gives the posterior mean of structure i's number fraction
    /// multiplied by the indicator for library v. Rows follow
    /// [PhaseVariantComparison::variants], baseline first. Each row sums to
    /// that library's probability. Each column sums to the structure's mean.
    /// For exclusively singleton models each entry is the joint posterior
    /// probability of the corresponding library and structure.
    pub variant_structure_means: Vec<Vec<f64>>,
}

/// Number fraction of particles of a given size, pooling all supplied shapes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParticleSizeContribution {
    /// Total atoms per particle, all absorbing at the measured edge.
    pub atoms: usize,
    /// Summary of the sum of same-size fractions within each allocation.
    #[serde(flatten)]
    pub contribution: PhaseContribution,
}

impl PhaseEvidence {
    /// Infer particle number fractions for finite, single-element particles
    /// alongside [Self::compare_variants] in reXAFS (unreleased).
    ///
    /// Supply the positive atom count Nᵢ of each structure in [Self::spectra]
    /// order. Use an empty alternatives slice for the baseline alone. Each
    /// library must preserve these sizes and identities. The caller must ensure
    /// that every atom contributes equally to the edge step, each prediction
    /// averages over all sites and the normalized edge signals mix linearly.
    /// A periodic cell size or a subset of absorber sites cannot supply Nᵢ.
    ///
    /// For edge fractions fᵢ, the number of particles of type i is proportional
    /// to fᵢ/Nᵢ. The [number fraction](https://doi.org/10.1351/goldbook.A00296)
    /// is therefore (fᵢ/Nᵢ) / Σⱼ(fⱼ/Nⱼ). reXAFS transforms every allocation
    /// before averaging or taking quantiles, retaining the original prior on
    /// edge fractions. This generally induces a nonuniform prior on particle
    /// fractions. [Self::threshold] is applied separately on each scale.
    ///
    /// Results are conditional on the specified models, fixed spectra, noise
    /// and exact counts. Choose structures independently of the measurement.
    /// Check grid convergence and the edge residuals before interpreting sizes.
    /// Borrows all inputs and returns owned summaries. In addition to
    /// [Self::compare_variants] errors, zero counts and a count list of the
    /// wrong length return an error.
    pub fn compare_particles(
        &self,
        alternatives: &[PhaseVariant],
        absorber_counts: &[usize],
    ) -> Result<ParticleComparison, RmcError> {
        require(
            absorber_counts.len() == self.spectra.len() && !absorber_counts.contains(&0),
            "provide one positive atom count per particle structure",
        )?;
        let mut grid = self.grid_posterior(alternatives, true)?;
        let particles = grid.particles(absorber_counts, self.denominator, self.threshold);
        Ok(ParticleComparison {
            comparison: grid.comparison(),
            particles,
        })
    }
}

impl Grid {
    fn particles(
        &mut self,
        counts: &[usize],
        denominator: usize,
        threshold: f64,
    ) -> ParticlePosterior {
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for (i, &atoms) in counts.iter().enumerate() {
            groups.entry(atoms).or_default().push(i);
        }
        // Any common multiplier cancels. For small libraries use integer
        // multiples of 1/N to preserve ties at the requested threshold.
        let scale = groups
            .keys()
            .try_fold(1u64, |a, &n| a.checked_mul(n as u64))
            .unwrap_or(1);
        let factors: Vec<_> = counts.iter().map(|&n| scale as f64 / n as f64).collect();

        let libraries = self.variants.len();
        let stride = self.weights.len() / libraries;
        let mut means = vec![vec![ProbabilitySum::default(); counts.len()]; libraries];
        let mut prior = vec![ProbabilitySum::default(); counts.len()];
        let mut max_number_grid_step = 0_f64;
        let mut totals = Vec::with_capacity(stride);
        // All libraries share the allocation order. Retain the correlation
        // with the library for each geometry's mean, then reuse the first
        // library's storage for the pooled mass at each allocation.
        for model in &self.posterior.models {
            let prior_mass = model.prior / (model.grid_count / libraries) as f64;
            if model.phases.len() > 1 {
                // The D−1 unchanged edge units have a common particle mixture.
                // Each endpoint mixes it with one unit of relative weight at
                // most R against each unchanged unit. Thus either unit's share
                // is at most R/(D−1+R). The largest change occurs when that
                // share enters a group previously absent, or vice versa.
                let sizes = model.phases.iter().map(|&i| counts[i]);
                let ratio = sizes.clone().max().unwrap() as f64 / sizes.min().unwrap() as f64;
                max_number_grid_step =
                    max_number_grid_step.max(ratio / (ratio + (denominator - 1) as f64));
            }
            allocations(denominator, model.phases.len(), |units| {
                let index = totals.len();
                let mut total = ProbabilitySum::default();
                for (&i, &u) in model.phases.iter().zip(units) {
                    total.add(u as f64 * factors[i]);
                }
                totals.push(total.sum);
                for (&i, &u) in model.phases.iter().zip(units) {
                    prior[i].add(prior_mass * (u as f64 * factors[i] / total.sum));
                }
                let mut mass = ProbabilitySum::default();
                for (weights, row) in self.weights.chunks_exact(stride).zip(&mut means) {
                    let w = weights[index];
                    mass.add(w);
                    for (&i, &u) in model.phases.iter().zip(units) {
                        row[i].add(w * (u as f64 * factors[i] / total.sum));
                    }
                }
                self.weights[index] = mass.sum;
            });
        }

        // Sort only one marginal at a time. The two scratch vectors are
        // bounded by the number of allocations in a single library.
        let mut bins = Vec::with_capacity(stride);
        let mut marginal = |members: &[usize]| {
            bins.clear();
            let mut prior = ProbabilitySum::default();
            let mut present = ProbabilitySum::default();
            let mut absent = ProbabilitySum::default();
            let mut index = 0;
            for model in &self.posterior.models {
                let slots: Vec<_> = members
                    .iter()
                    .filter_map(|i| model.phases.binary_search(i).ok())
                    .collect();
                if slots.is_empty() {
                    absent.add(model.posterior);
                    index += model.grid_count / libraries;
                    continue;
                }
                prior.add(model.prior);
                present.add(model.posterior);
                // If this group covers the entire model its fraction is
                // exactly one, even when reciprocal counts round in f64.
                if slots.len() == model.phases.len() {
                    bins.push((1., model.posterior));
                    index += model.grid_count / libraries;
                    continue;
                }
                allocations(denominator, model.phases.len(), |units| {
                    let amount: usize = slots.iter().map(|&slot| units[slot]).sum();
                    let x = amount as f64 * factors[members[0]] / totals[index];
                    bins.push((x, self.weights[index]));
                    index += 1;
                });
            }
            bins.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            contribution(
                std::iter::once((0., absent.sum)).chain(bins.iter().copied()),
                prior.sum,
                present.sum,
                threshold,
            )
        };
        let structures: Vec<_> = (0..counts.len()).map(|i| marginal(&[i])).collect();
        let mut prior_size_means = Vec::with_capacity(groups.len());
        let sizes = groups
            .into_iter()
            .map(|(atoms, members)| {
                let mut mean = ProbabilitySum::default();
                for &i in &members {
                    mean.add(prior[i].sum);
                }
                prior_size_means.push(mean.sum);
                let contribution = if members.len() == 1 {
                    structures[members[0]].clone()
                } else {
                    marginal(&members)
                };
                ParticleSizeContribution {
                    atoms,
                    contribution,
                }
            })
            .collect();
        ParticlePosterior {
            structures,
            sizes,
            prior_structure_means: prior.into_iter().map(|x| x.sum).collect(),
            prior_size_means,
            max_number_grid_step,
            variant_structure_means: means
                .into_iter()
                .map(|row| row.into_iter().map(|x| x.sum).collect())
                .collect(),
        }
    }
}
