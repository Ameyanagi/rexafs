//! Descriptive statistics for checked fits from several starting geometries.
use super::*;

/// Summary of one scalar across the accepted fits where it is defined.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GradientSummary {
    /// Number of fits contributing to this quantity.
    pub count: usize,
    /// Smallest value.
    pub min: f64,
    /// Middle value, averaging the two central values for an even count.
    pub median: f64,
    /// Arithmetic mean with equal weight per fit.
    pub mean: f64,
    /// Largest value.
    pub max: f64,
    /// Population standard deviation in the same units, zero for one fit.
    pub std_dev: f64,
}

/// Exact score and structural measurements for one accepted gradient fit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientFitMetrics {
    /// Seed used for the starting geometry.
    pub seed: u64,
    /// Full objective including structural penalties.
    pub score: f64,
    /// Retained theoretical energy shift in eV for this start when refined.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_e0: Option<f64>,
    /// Root-mean-square displacement of all atoms from the input in Å.
    pub rms_displacement: f64,
    /// Neighbors per absorber, including zero. Absent if no shell was requested.
    pub coordination: Option<f64>,
    /// Mean distance in Å over all included pairs. Absent without pairs.
    pub mean_distance: Option<f64>,
    /// Population variance of the included distances in Å². Absent without pairs.
    pub distance_variance: Option<f64>,
}

/// Variation among accepted gradient fits for one structure and
/// one spectrum. These descriptive spreads measure sensitivity to initialization.
/// They do not estimate experimental uncertainty or statistical confidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStatistics {
    /// Number of supplied starts, including skipped and rejected trials.
    pub attempted: usize,
    /// Starts skipped because the initial score already met the target.
    pub skipped: usize,
    /// Number of starts that improved the full objective.
    pub accepted: usize,
    /// Requested distance interval in Å, including the lower endpoint only.
    pub shell: Option<[f64; 2]>,
    /// Accepted fits in input order.
    pub fits: Vec<GradientFitMetrics>,
    /// Full objective across accepted fits, absent if none were accepted.
    pub score: Option<GradientSummary>,
    /// All-site root-mean-square displacement in Å across accepted fits.
    pub rms_displacement: Option<GradientSummary>,
    /// Neighbors per absorber across accepted fits with a requested shell.
    pub coordination: Option<GradientSummary>,
    /// Shell mean distances in Å across fits with at least one included pair.
    pub mean_distance: Option<GradientSummary>,
    /// Within-fit distance variances in Å² across fits with included pairs.
    pub distance_variance: Option<GradientSummary>,
    /// Mean fitted dimensionless χ(k) on the input grid, empty without fits.
    pub chi_mean: Vec<f64>,
    /// Pointwise population standard deviation of χ(k), empty without fits.
    pub chi_std_dev: Vec<f64>,
}

// Stable streaming moments keep the memory use independent of the number
// of retained paths. Only scalar measurements grow with the start count.
#[derive(Clone, Copy, Default)]
struct Moment {
    mean: f64,
    m2: f64,
}

impl Moment {
    fn add(&mut self, value: f64, count: usize) {
        let delta = value - self.mean;
        self.mean += delta / count as f64;
        self.m2 += delta * (value - self.mean);
    }
    fn std_dev(self, count: usize) -> f64 {
        (self.m2 / count as f64).sqrt()
    }
}

fn summarize(values: impl Iterator<Item = f64>) -> Option<GradientSummary> {
    let mut values: Vec<_> = values.collect();
    let count = values.len();
    if count == 0 {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    let mut moment = Moment::default();
    for (i, &value) in values.iter().enumerate() {
        moment.add(value, i + 1);
    }
    Some(GradientSummary {
        count,
        min: values[0],
        median: values[(count - 1) / 2].midpoint(values[count / 2]),
        mean: moment.mean,
        max: values[count - 1],
        std_dev: moment.std_dev(count),
    })
}

fn validate_shell(shell: Option<[f64; 2]>) -> Result<(), RmcError> {
    require(
        shell.is_none_or(|[lo, hi]| 0. <= lo && lo < hi && hi.is_finite()),
        "gradient shell bounds must be finite, nonnegative and increasing",
    )
}

impl GradientStatistics {
    // Recompute the scalar summaries from the retained measurements. Only
    // moments survive for χ, so their individual spectra cannot be replayed.
    pub(super) fn validate_measurements(&self, points: usize) -> Result<(), RmcError> {
        validate_shell(self.shell)?;
        let fits = &self.fits;
        require(
            self.chi_mean.len() == points
                && self.chi_std_dev.len() == points
                && self.chi_mean.iter().all(|v| v.is_finite())
                && self
                    .chi_std_dev
                    .iter()
                    .all(|&v| v.is_finite() && v >= 0. && (fits.len() > 1 || v == 0.))
                && fits.iter().all(|f| {
                    let has_pairs = f.coordination.is_some_and(|n| n > 0.);
                    f.rms_displacement.is_finite()
                        && f.rms_displacement >= 0.
                        && f.coordination.is_some() == self.shell.is_some()
                        && f.coordination.is_none_or(|n| n.is_finite() && n >= 0.)
                        && f.mean_distance.is_some() == has_pairs
                        && f.distance_variance.is_some() == has_pairs
                        && f.mean_distance
                            .is_none_or(|r| self.shell.is_some_and(|[lo, hi]| lo <= r && r < hi))
                        && f.distance_variance.is_none_or(|v| v.is_finite() && v >= 0.)
                })
                && self.score == summarize(fits.iter().map(|f| f.score))
                && self.rms_displacement == summarize(fits.iter().map(|f| f.rms_displacement))
                && self.coordination == summarize(fits.iter().filter_map(|f| f.coordination))
                && self.mean_distance == summarize(fits.iter().filter_map(|f| f.mean_distance))
                && self.distance_variance
                    == summarize(fits.iter().filter_map(|f| f.distance_variance)),
            "invalid gradient ensemble measurements or summary",
        )
    }
}

/// Summarize gradient starts from the same single-structure,
/// single-spectrum problem. Each accepted fit has equal weight. Rejections
/// contribute only to the attempted count. This reads saved states without
/// repeating the scattering calculation or modifying the inputs.
///
/// Use `None` to skip shell analysis. For `Some([lower, upper])`, supply finite
/// bounds in Å with `0 ≤ lower < upper`. [`distance_distribution`] counts all
/// species and periodic images around the dataset's selected absorbers in
/// `[lower, upper)`. Empty shells contribute zero coordination and no distance
/// moments. [`displacement_report`] uses all unwrapped sites, including fixed
/// sites, with no translation removed.
///
/// Returns owned summaries. A quantity with no observations has no summary.
/// A single observation has zero spread. Population standard deviations divide
/// the sum of squared deviations by the number of contributing fits before
/// taking the square root. Invalid bounds, unsupported problem dimensions or
/// inconsistent accepted states return an error.
pub fn gradient_statistics(
    problem: &EnsembleProblem,
    starts: &[GradientStart],
    shell: Option<[f64; 2]>,
) -> Result<GradientStatistics, RmcError> {
    let mut settings = SessionSettings::default();
    settings.moves.steps = 0;
    let mut problem = std::borrow::Cow::Borrowed(problem);
    if matches!(problem.structures.as_slice(), [s] if s.weight != 1.) {
        normalize(&mut problem.to_mut().structures)?;
    }
    let prepared = prepare(&problem, &settings)?;
    let mut measurements = Measurements::new(&problem, &prepared, shell)?;
    for start in starts {
        start.report.validate_fields()?;
        require(
            start.report.refinement.is_none()
                && start.report.ensemble.is_none()
                && start.report.score_before == starts[0].report.score_before
                && start.report.settings == starts[0].report.settings
                && start.report.energy_updates.first() == starts[0].report.energy_updates.first(),
            "expected individual starts with the same reference score and gradient settings",
        )?;
        require(
            start.state.is_some() == (start.report.outcome == GradientOutcome::Accepted),
            "gradient outcome and accepted state disagree",
        )?;
        measurements.record(start)?;
    }
    Ok(measurements.finish())
}

pub(super) struct Measurements<'a> {
    reference: &'a Configuration,
    data: &'a RmcDataset,
    objective: &'a PreparedObjective,
    atoms: Vec<usize>,
    absorbers: &'a [usize],
    shell: Option<[f64; 2]>,
    fits: Vec<GradientFitMetrics>,
    chi: Vec<Moment>,
    attempted: usize,
    skipped: usize,
}

impl<'a> Measurements<'a> {
    pub(super) fn new(
        problem: &'a EnsembleProblem,
        prepared: &'a PreparedEnsemble,
        shell: Option<[f64; 2]>,
    ) -> Result<Self, RmcError> {
        let ([reference], [data]) = (problem.structures.as_slice(), problem.datasets.as_slice())
        else {
            return Err(RmcError::Invalid(
                "gradient statistics require one structure and one spectrum".into(),
            ));
        };
        require(
            data.absorbers_by_structure.len() <= 1,
            "expected one absorber list for the structure",
        )?;
        validate_shell(shell)?;
        Ok(Self {
            reference: &reference.configuration,
            data,
            objective: &prepared.objectives[0],
            atoms: (0..reference.configuration.atoms.len()).collect(),
            absorbers: &prepared.absorbers[0][0],
            shell,
            fits: Vec::new(),
            chi: Vec::new(),
            attempted: 0,
            skipped: 0,
        })
    }

    pub(super) fn record(&mut self, start: &GradientStart) -> Result<(), RmcError> {
        self.attempted += 1;
        if start.report.outcome == GradientOutcome::AlreadyFit {
            self.skipped += 1;
        }
        let Some(state) = &start.state else {
            return Ok(());
        };
        let ([structure], [fit]) = (
            state.structures.as_slice(),
            state.evaluation.datasets.as_slice(),
        ) else {
            return Err(RmcError::Invalid(
                "gradient state must have one structure and one spectrum".into(),
            ));
        };
        let score = state.evaluation.score;
        require(
            match start.report.energy_updates.last() {
                Some(check) => {
                    state.delta_e0.len() == 1
                        && state.delta_e0 == check.after
                        && check.score_after == score
                }
                None => state.delta_e0.is_empty(),
            } && score.is_finite()
                && start.report.trial_score == Some(score)
                && score < start.report.score_before
                && fit.name == self.data.exafs.name
                && fit.score == self.objective.score(&self.data.exafs, &fit.chi)?
                && score == state.penalty + fit.score,
            "gradient score or fitted spectrum differs from the accepted run",
        )?;
        let current = &structure.configuration;
        let displacement = displacement_report(self.reference, current, &self.atoms, false)?;
        let neighbors = self
            .shell
            .map(|edges| distance_distribution(current, self.absorbers, None, &edges))
            .transpose()?;
        self.fits.push(GradientFitMetrics {
            seed: start.seed,
            delta_e0: state.delta_e0.first().copied(),
            score,
            rms_displacement: displacement.rms,
            coordination: neighbors.as_ref().map(|s| s.coordination),
            mean_distance: neighbors.as_ref().and_then(|s| s.mean),
            distance_variance: neighbors.and_then(|s| s.variance),
        });
        if self.chi.is_empty() {
            self.chi.resize(fit.chi.len(), Moment::default());
        }
        for (moment, &value) in self.chi.iter_mut().zip(&fit.chi) {
            moment.add(value, self.fits.len());
        }
        Ok(())
    }

    pub(super) fn finish(self) -> GradientStatistics {
        let Self {
            fits,
            chi,
            shell,
            attempted,
            skipped,
            ..
        } = self;
        let (chi_mean, chi_std_dev) = chi
            .into_iter()
            .map(|moment| (moment.mean, moment.std_dev(fits.len())))
            .unzip();
        GradientStatistics {
            attempted,
            skipped,
            accepted: fits.len(),
            shell,
            score: summarize(fits.iter().map(|f| f.score)),
            rms_displacement: summarize(fits.iter().map(|f| f.rms_displacement)),
            coordination: summarize(fits.iter().filter_map(|f| f.coordination)),
            mean_distance: summarize(fits.iter().filter_map(|f| f.mean_distance)),
            distance_variance: summarize(fits.iter().filter_map(|f| f.distance_variance)),
            fits,
            chi_mean,
            chi_std_dev,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (EnsembleProblem, [GradientStart; 3]) {
        let reference = Configuration {
            atoms: [0., 2., 5.]
                .map(|x| Atom {
                    atomic_number: 29,
                    position: [x, 0., 0.],
                })
                .to_vec(),
            cell: None,
        };
        let mut data = RmcDataset::from(ExafsDataset {
            name: "Cu".into(),
            absorbers: vec![0],
            edge: Edge::K,
            k: vec![2., 3.],
            chi: vec![0.; 2],
            sigma: vec![1.; 2],
            weight: 1.,
            kweight: 0,
            s02: 1.,
            delta_e0: 0.,
        });
        data.absorbers_by_structure = vec![vec![1]];
        let problem = EnsembleProblem::single(reference, data);
        let start = |seed, center, chi: Vec<f64>| {
            let score = chi.iter().map(|x| x * x).sum::<f64>() / 2.;
            let accepted = score < 10.;
            let mut structures = problem.structures.clone();
            structures[0].configuration.atoms[1].position[0] = center;
            for atom in &mut structures[0].configuration.atoms {
                atom.position[1] = 0.5;
            }
            GradientStart {
                seed,
                report: GradientReport {
                    ensemble: None,
                    refinement: None,
                    settings: GradientSettings::default(),
                    outcome: if accepted {
                        GradientOutcome::Accepted
                    } else {
                        GradientOutcome::NoImprovement
                    },
                    steps: 1,
                    accepted_steps: 1,
                    tables: 1,
                    radial_samples: 4,
                    pairs: 2,
                    multiple_paths: 0,
                    skipped_multiple_paths: 0,
                    rejected_scores: Vec::new(),
                    score_before: 10.,
                    energy_updates: Vec::new(),
                    proxy_loss: Some(1.),
                    trial_score: Some(score),
                },
                state: accepted.then(|| EnsembleState {
                    structures,
                    delta_e0: vec![],
                    penalty: 0.,
                    paths: vec![],
                    component_chi: vec![vec![chi.clone()]],
                    evaluation: Evaluation {
                        score,
                        datasets: vec![DatasetFit {
                            name: "Cu".into(),
                            chi,
                            score,
                        }],
                    },
                }),
            }
        };
        let starts = [
            start(42, 2., vec![1., -1.]),
            start(43, 2., vec![9., 9.]),
            start(44, 1., vec![3., 1.]),
        ];
        (problem, starts)
    }

    #[test]
    fn statistics_use_the_same_weight_normalization_as_a_session() -> Result<(), RmcError> {
        let (mut problem, starts) = fixture();
        let shell = Some([2., 3.5]);
        let expected = gradient_statistics(&problem, &starts, shell)?;
        problem.structures[0].weight = 2.5;
        assert_eq!(gradient_statistics(&problem, &starts, shell)?, expected);
        assert_eq!(problem.structures[0].weight, 2.5);
        problem.structures[0].weight = 0.;
        assert!(gradient_statistics(&problem, &starts, shell).is_err());
        Ok(())
    }

    #[test]
    fn empty_shells_contribute_zero_coordination_only() -> Result<(), RmcError> {
        let (problem, starts) = fixture();
        let stats = gradient_statistics(&problem, &starts, Some([2., 3.5]))?;
        assert_eq!((stats.attempted, stats.accepted), (3, 2));
        assert_eq!((stats.fits[0].seed, stats.fits[1].seed), (42, 44));
        assert_eq!(
            stats.score,
            Some(GradientSummary {
                count: 2,
                min: 1.,
                median: 3.,
                mean: 3.,
                max: 5.,
                std_dev: 2.,
            })
        );
        assert_eq!(stats.chi_mean, [2., 0.]);
        assert_eq!(stats.chi_std_dev, [1., 1.]);
        // A uniform translation contributes its full magnitude.
        assert_eq!(stats.fits[0].rms_displacement, 0.5);
        // The override selects the middle atom, with neighbors at 2 and 3 Å.
        assert_eq!(stats.fits[0].coordination, Some(2.));
        assert_eq!(stats.fits[1].coordination, Some(0.));
        assert_eq!(stats.coordination.unwrap().mean, 1.);
        assert_eq!(stats.mean_distance.unwrap().count, 1);
        assert_eq!(stats.mean_distance.unwrap().mean, 2.5);
        assert_eq!(stats.distance_variance.unwrap().mean, 0.25);
        assert_eq!(stats.fits[1].distance_variance, None);
        Ok(())
    }

    #[test]
    fn no_accepted_fit_and_one_fit_have_distinct_spreads() -> Result<(), RmcError> {
        let (problem, starts) = fixture();
        let empty = gradient_statistics(&problem, &starts[1..2], None)?;
        assert_eq!((empty.attempted, empty.accepted), (1, 0));
        assert!(empty.score.is_none() && empty.fits.is_empty());
        assert!(empty.chi_mean.is_empty() && empty.chi_std_dev.is_empty());
        let one = gradient_statistics(&problem, &starts[..1], None)?;
        assert_eq!(one.score.unwrap().std_dev, 0.);
        assert_eq!(one.chi_mean, [1., -1.]);
        assert_eq!(one.chi_std_dev, [0., 0.]);
        assert!(one.coordination.is_none());
        Ok(())
    }

    #[test]
    fn invalid_inputs_cannot_silently_mix_unrelated_spectra() {
        let (mut problem, mut starts) = fixture();
        assert!(gradient_statistics(&problem, &[], Some([3., 2.])).is_err());
        starts[1].report.score_before = 9.;
        assert!(gradient_statistics(&problem, &starts, None).is_err());
        starts[1].report.score_before = 10.;
        problem.datasets[0].exafs.kweight = 2;
        assert!(gradient_statistics(&problem, &starts, None).is_err());
        problem.datasets[0].exafs.kweight = 0;
        starts[0].state.as_mut().unwrap().evaluation.datasets[0]
            .chi
            .pop();
        assert!(gradient_statistics(&problem, &starts, None).is_err());
        problem.datasets.push(problem.datasets[0].clone());
        assert!(gradient_statistics(&problem, &[], None).is_err());
    }
}
