//! Opt-in, checked starting coordinates for a prepared RMC session.
use super::*;
pub(in crate::xafs::rmc) const CORRECTION_TRIALS: usize = 64;
mod fractions;
pub use fractions::*;
#[cfg(feature = "refeff-runner")]
mod combined;
#[cfg(feature = "refeff-runner")]
mod starts;
#[cfg(feature = "refeff-runner")]
pub use starts::*;
mod statistics;
pub use statistics::*;

#[cfg(all(test, feature = "refeff-runner"))]
mod tests;

/// Scattering paths that contribute derivatives to a coordinate fit.
/// All options check proposed structures with the complete prepared model.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradientPaths {
    /// Use the fast radial derivative for two-leg paths in every shell.
    /// Higher orders stay fixed during each search. Projects saved before
    /// this setting was available retain this behavior.
    Single,
    /// The default for new fits. Differentiate single and double scattering. Each active
    /// triangle (absorber → A → B → absorber) contributes angular and radial
    /// information in both directions. Longer paths still enter the score
    /// when the catalogue allows them. Set the maximum to three legs to
    /// limit the entire calculation to these two orders.
    #[default]
    SingleAndDouble,
    /// Keep all pairs. Within each absorber's active longer paths, estimate
    /// sensitivity to distance from the squared noise-weighted path signal
    /// times the squared theory wave number. Differentiate the largest
    /// contributors through 95% of that sum, including ties. This estimate
    /// omits angle sensitivity and cannot bound the error of a gradient or
    /// fit. Use [Self::All] to check it.
    Important,
    /// Also differentiate the amplitude and phase of every active longer
    /// path with respect to atomic coordinates. Each pass uses a local
    /// linear approximation at its starting structure. This costs extra
    /// GENFMT evaluations and can resolve changes in bond angles.
    All,
}

/// Settings for a single gradient search before the first Monte Carlo move.
/// The search is off until explicitly requested. Starting with these defaults
/// is recommended for typical EXAFS grids. Check sensitivity to the radial
/// spacing, displacement limits and initial seed on your data.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct GradientSettings {
    /// Choose [`GradientPaths::SingleAndDouble`] for bond angles from triangles,
    /// [`GradientPaths::Important`] to prioritize strong longer paths or
    /// [`GradientPaths::All`] to differentiate all eligible paths.
    /// The catalogue radius (half the closed path length in Å) and maximum
    /// number of legs select the paths. New fits use triangles by default.
    /// A saved setting with no path selection retains the original single
    /// scattering behavior.
    #[serde(
        default = "legacy_gradient_paths",
        skip_serializing_if = "GradientPaths::is_single"
    )]
    pub paths: GradientPaths,
    /// Maximum number of cheap proposals, including symmetry breaking and
    /// rejected line-search steps. Defaults to 16. No RMC steps are included.
    pub max_steps: usize,
    /// Largest initial atomic step in Å. Defaults to 0.048. Curvature-informed
    /// steps can move up to twice this far. A rejection halves the trial step.
    /// Every position remains within its allowed displacement sphere.
    pub step_size: f64,
    /// Standard deviation in Å of a uniform displacement per Cartesian
    /// coordinate. Defaults to 0.003. The half-width is limited to one quarter
    /// of the displacement bound. Zero disables the seeded symmetry trial.
    pub jitter: f64,
    /// Maximum grid spacing in Å for each cubic radial table. Defaults to 0.002.
    pub radial_step: f64,
    /// Limit on projected radial tables and multiple-scattering derivatives
    /// in bytes. Defaults to 256 MiB.
    /// Independent of the calculator's cache, electronic inputs and work arrays.
    pub max_table_bytes: usize,
}

impl Default for GradientSettings {
    fn default() -> Self {
        Self {
            paths: GradientPaths::default(),
            max_steps: 16,
            step_size: 0.048,
            jitter: 0.003,
            radial_step: 0.002,
            max_table_bytes: 256 * 1024 * 1024,
        }
    }
}

fn legacy_gradient_paths() -> GradientPaths {
    GradientPaths::Single
}

impl GradientPaths {
    fn is_single(&self) -> bool {
        *self == Self::Single
    }

    fn valid_counts(self, included: usize, omitted: usize) -> bool {
        match self {
            Self::Single => included == 0 && omitted == 0,
            Self::SingleAndDouble => true,
            Self::Important => omitted == 0 || included > 0,
            Self::All => omitted == 0,
        }
    }
}

impl GradientSettings {
    /// Validate the search budget, distances and table limit before a fit.
    pub fn validate(&self) -> Result<(), RmcError> {
        require(
            self.max_steps > 0
                && self.step_size.is_finite()
                && self.step_size > 0.
                && self.jitter.is_finite()
                && self.jitter >= 0.
                && self.radial_step.is_finite()
                && self.radial_step > 0.
                && self.max_table_bytes > 0,
            "gradient fitting needs a positive step count, step size, radial spacing and table budget, and nonnegative jitter",
        )
    }
}

/// Result of checking the gradient proposal. Only `Accepted` changes coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradientOutcome {
    /// The initial score already met the session target or was a perfect spectral fit.
    AlreadyFit,
    /// The approximate loss did not beat the unperturbed reference. Some
    /// steps may have improved upon the symmetry-breaking displacement.
    NoDescent,
    /// The candidate violated a hard structural rule and was discarded.
    ConstraintRejected,
    /// The complete calculation failed to improve upon the starting score.
    NoImprovement,
    /// The exact prepared score, including structural penalties, decreased.
    Accepted,
}

/// One independent fit against the same measured spectrum and reference.
/// Only an accepted, fully evaluated structure has a stored state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GradientStart {
    /// Seed of the symmetry-breaking displacement, separate from the RMC stream.
    pub seed: u64,
    /// Settings, counts, approximate loss and full check.
    pub report: GradientReport,
    /// Checked candidate if it improved the original total score.
    pub state: Option<EnsembleState>,
}

/// Reproducible record of gradient initialization. The session stores the
/// original structure, seed, objective, calculator identity and accepted state.
/// Gradient trials do not enter Metropolis histories or acceptance statistics.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GradientReport {
    /// Settings used to propose the coordinates.
    pub settings: GradientSettings,
    /// Outcome of the starting fit before optional refinement passes.
    pub outcome: GradientOutcome,
    /// Number of proposed geometries, including rejections and any jitter trial.
    pub steps: usize,
    /// Number of strict decreases on the approximate objective.
    pub accepted_steps: usize,
    /// Distinct projected radial tables.
    pub tables: usize,
    /// Two-leg GENFMT samples in the starting tables. Later passes may
    /// rebuild the tables after an energy update. Those samples are excluded.
    pub radial_samples: usize,
    /// Directed pairs whose signals can change during this search.
    pub pairs: usize,
    /// Directed paths of three or more legs differentiated at the starting
    /// geometry, summed over datasets, structures and absorbers. Rigid paths
    /// have zero derivative. An extra pass selects paths at its own geometry.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub multiple_paths: usize,
    /// Varying paths omitted from the initial derivative by the three-leg
    /// limit or importance screening. The full score still includes them.
    /// Single scattering alone does not enumerate longer paths.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skipped_multiple_paths: usize,
    /// Starting total score after any initial ΔE₀ calibration.
    pub score_before: f64,
    /// When energy refinement is enabled, the initial calibration followed
    /// by one local update per full check, in order. This includes rejected
    /// retries, the last trial of the recorded start, and further passes.
    /// Each update describes one geometry. A rejected geometry's shift is
    /// discarded with it. Fixed-energy reports omit this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub energy_updates: Vec<EnergyUpdate>,
    /// Approximate spectral loss at the end of the local search, before
    /// full-score checks or any shortening. Excludes structural penalties.
    /// None if no search was needed.
    pub proxy_loss: Option<f64>,
    /// Full scores rejected before halving the displacement from the
    /// initial structure. At most two halvings when varying longer paths
    /// were counted, including those omitted from the derivative.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected_scores: Vec<f64>,
    /// Full starting candidate score including all configured path orders and penalties.
    /// None if no candidate needed a full calculation.
    /// Use [Self::best_score] for the result after any refinement passes.
    pub trial_score: Option<f64>,
    /// Independent starts, if requested. The outer report describes the
    /// best accepted start, or the first trial if all were rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ensemble: Option<Box<GradientEnsemble>>,
    /// Optional further checks from the selected start. These do not count
    /// as independent starts or Metropolis attempts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refinement: Option<GradientRefinement>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

const MAX_BACKTRACKS: usize = 2;

// An omitted path can also cause a poor full-score prediction. Old
// single-scattering checkpoints have zero counts and no rejected scores.
fn can_backtrack(included: usize, skipped: usize) -> bool {
    included > 0 || skipped > 0
}

fn valid_backtracks(allowed: bool, before: f64, scores: &[f64], checked: bool) -> bool {
    scores.is_empty()
        || (checked
            && allowed
            && scores.len() <= MAX_BACKTRACKS
            && scores.iter().all(|&s| s.is_finite() && s >= before))
}

/// Further gradient passes after a successful single-structure initialization.
/// Each pass estimates the higher-order scattering anew at the current best
/// coordinates. The full score, including structural energies, decides acceptance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GradientRefinement {
    /// Maximum requested number of extra passes. Four is a short first check.
    pub pass_limit: usize,
    /// Attempts in order, including the final unsuccessful pass, if any.
    /// Empty when no start improved the input or the target was already met.
    pub passes: Vec<GradientPass>,
}

/// One deterministic correction, using the original displacement limits.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GradientPass {
    /// Number of approximate trial geometries, at most 64.
    pub steps: usize,
    /// Full score retained before the pass.
    pub score_before: f64,
    /// Active directed multiple-scattering paths differentiated this pass.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub multiple_paths: usize,
    /// Varying paths omitted from this derivative by the three-leg limit
    /// or importance screening.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skipped_multiple_paths: usize,
    /// Full scores rejected before halving the displacement from the
    /// previous best. The last checked score is in [Self::trial_score].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected_scores: Vec<f64>,
    /// Full score of the candidate. Absent if the approximation failed to
    /// improve or its proposal violated a hard constraint.
    pub trial_score: Option<f64>,
}

/// Initialization record for several coordinate fits of one spectrum.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GradientEnsemble {
    /// The RMC seed. Subsequent starts increment it by one.
    pub first_seed: u64,
    /// Seed of the lowest checked improvement, with ties going to the first.
    pub selected_seed: Option<u64>,
    /// Attempted gradient updates over all starts, including rejected updates.
    pub total_steps: usize,
    /// Descriptive spreads across accepted starts. A gradient-only fit retains
    /// just the selected geometry. A seeded population can retain several.
    pub statistics: GradientStatistics,
}

impl GradientReport {
    /// Best full score at the end of gradient initialization in 0.2.18.
    /// Includes the input and optional refinement passes. Later RMC or
    /// evolutionary work is recorded separately in the session.
    pub fn best_score(&self) -> f64 {
        let (before, trial) = match self.refinement.as_ref().and_then(|r| r.passes.last()) {
            Some(pass) => (pass.score_before, pass.trial_score),
            None => (self.score_before, self.trial_score),
        };
        before.min(trial.unwrap_or(before))
    }

    fn validate_fields(&self) -> Result<(), RmcError> {
        self.settings.validate()?;
        let checked = matches!(
            self.outcome,
            GradientOutcome::Accepted | GradientOutcome::NoImprovement
        );
        let accepted = self.outcome == GradientOutcome::Accepted;
        let skipped = self.outcome == GradientOutcome::AlreadyFit;
        // The total includes signed structural energies. Only the squared
        // spectral loss is necessarily nonnegative.
        require(
            self.steps <= self.settings.max_steps
                && self.accepted_steps <= self.steps
                && (!skipped || (self.multiple_paths == 0 && self.skipped_multiple_paths == 0))
                && self
                    .settings
                    .paths
                    .valid_counts(self.multiple_paths, self.skipped_multiple_paths)
                && self.score_before.is_finite()
                && self.trial_score.is_some() == checked
                && valid_backtracks(
                    can_backtrack(self.multiple_paths, self.skipped_multiple_paths),
                    self.score_before,
                    &self.rejected_scores,
                    checked,
                )
                && self.trial_score.is_none_or(f64::is_finite)
                && self.trial_score.is_some_and(|s| s < self.score_before) == accepted
                && self.proxy_loss.is_some() != skipped
                && self
                    .proxy_loss
                    .is_none_or(|loss| loss.is_finite() && loss >= 0.)
                && (if skipped {
                    self.steps == 0
                        && self.tables == 0
                        && self.pairs == 0
                        && self.radial_samples == 0
                } else {
                    self.tables > 0 && self.pairs > 0 && self.radial_samples / self.tables >= 4
                }),
            "invalid gradient initialization record",
        )
    }

    pub(in crate::xafs::rmc) fn validate_inputs(
        &self,
        problem: &EnsembleProblem,
        settings: &SessionSettings,
    ) -> Result<(), RmcError> {
        self.validate_fields()?;
        if let Some(policy) = &settings.energy_refinement {
            let Some((initial, checks)) = self.energy_updates.split_first() else {
                return Err(RmcError::Invalid(
                    "missing initial gradient ΔE₀ calibration".into(),
                ));
            };
            initial.validate(policy, problem.datasets.len())?;
            require(
                initial.score_after == self.score_before,
                "gradient score differs from the initial ΔE₀ calibration",
            )?;
            let mut retained = initial;
            let mut scores = self.rejected_scores.iter().chain(&self.trial_score).chain(
                self.refinement
                    .iter()
                    .flat_map(|r| &r.passes)
                    .flat_map(|p| p.rejected_scores.iter().chain(&p.trial_score)),
            );
            for update in checks {
                update.validate(policy, problem.datasets.len())?;
                require(
                    update.calculator == initial.calculator
                        && update.before == retained.after
                        && scores.next() == Some(&update.score_after),
                    "gradient ΔE₀ history differs from the full checks",
                )?;
                if update.score_after < retained.score_after {
                    retained = update;
                }
            }
            require(scores.next().is_none(), "missing gradient ΔE₀ update")?;
        } else {
            require(
                self.energy_updates.is_empty(),
                "fixed gradient fit contains ΔE₀ updates",
            )?;
        }
        if let Some(refinement) = &self.refinement {
            require(
                problem.structures.len() == 1
                    && problem.datasets.len() == 1
                    && refinement.pass_limit > 0
                    && refinement.passes.len() <= refinement.pass_limit,
                "invalid gradient refinement budget or problem",
            )?;
            let mut score = self.trial_score.unwrap_or(self.score_before);
            let target = settings.stopping.target_score;
            let mut improving = self.outcome == GradientOutcome::Accepted;
            for pass in &refinement.passes {
                require(
                    improving
                        && target.is_none_or(|t| score > t)
                        && pass.steps <= CORRECTION_TRIALS
                        && pass.score_before == score
                        && self
                            .settings
                            .paths
                            .valid_counts(pass.multiple_paths, pass.skipped_multiple_paths)
                        && valid_backtracks(
                            can_backtrack(pass.multiple_paths, pass.skipped_multiple_paths),
                            score,
                            &pass.rejected_scores,
                            pass.trial_score.is_some(),
                        )
                        && pass
                            .trial_score
                            .is_none_or(|s| pass.steps > 0 && s.is_finite()),
                    "invalid gradient refinement history",
                )?;
                if let Some(trial) = pass.trial_score.filter(|&s| s < score) {
                    score = trial;
                } else {
                    improving = false;
                }
            }
            require(
                !improving
                    || target.is_some_and(|t| score <= t)
                    || refinement.passes.len() == refinement.pass_limit,
                "incomplete gradient refinement history",
            )?;
        }
        if let Some(batch) = &self.ensemble {
            let s = &batch.statistics;
            let [dataset] = problem.datasets.as_slice() else {
                return Err(RmcError::Invalid(
                    "gradient ensemble requires one dataset".into(),
                ));
            };
            let best = s.fits.iter().min_by(|a, b| a.score.total_cmp(&b.score));
            let accepted = self.outcome == GradientOutcome::Accepted;
            let points = if accepted { dataset.exafs.k.len() } else { 0 };
            require(
                problem.structures.len() == 1
                    && batch.first_seed == settings.moves.seed
                    && s.attempted > 0
                    && (s.attempted == 1 || self.settings.jitter > 0.)
                    && batch
                        .first_seed
                        .checked_add((s.attempted - 1) as u64)
                        .is_some()
                    && s.accepted == s.fits.len()
                    && s.skipped
                        == if self.outcome == GradientOutcome::AlreadyFit {
                            s.attempted
                        } else {
                            0
                        }
                    && s.accepted <= s.attempted - s.skipped
                    && s.fits.iter().all(|fit| {
                        fit.seed >= batch.first_seed
                            && fit.seed - batch.first_seed < s.attempted as u64
                            && fit.score.is_finite()
                            && fit.score < self.score_before
                            && match (&settings.energy_refinement, fit.delta_e0) {
                                (Some(policy), Some(v)) => {
                                    (policy.bounds[0]..=policy.bounds[1]).contains(&v)
                                }
                                (None, None) => true,
                                _ => false,
                            }
                    })
                    && s.fits.windows(2).all(|w| w[0].seed < w[1].seed)
                    && best.is_some() == accepted
                    && best.map(|f| f.seed) == batch.selected_seed
                    && best.is_none_or(|f| {
                        Some(f.score) == self.trial_score
                            && f.delta_e0
                                == self
                                    .energy_updates
                                    .get(1 + self.rejected_scores.len())
                                    .map(|u| u.after[0])
                    })
                    && (s.skipped == 0 || batch.total_steps == 0)
                    && batch.total_steps >= self.steps
                    && batch.total_steps <= self.settings.max_steps.saturating_mul(s.attempted),
                "gradient ensemble differs from the selected fit",
            )?;
            s.validate_measurements(points)?;
        }
        Ok(())
    }

    pub(super) fn validate(&self, cp: &RmcCheckpoint) -> Result<(), RmcError> {
        self.validate_inputs(&cp.problem, &cp.settings)?;
        require(
            self.energy_updates.first() == cp.initial_energy.as_ref(),
            "gradient calibration differs from the checkpoint",
        )?;
        if cp.revisions.is_empty() {
            let start = self.best_score();
            let baseline = cp
                .initial_energy
                .as_ref()
                .map_or(cp.initial.evaluation.score, |u| u.score_after);
            if let Some(initial) = &cp.initial_energy {
                require(
                    initial.calculator == cp.calculator
                        && initial.before == cp.initial.delta_e0
                        && initial.score_before == cp.initial.evaluation.score,
                    "gradient energy input differs from the checkpoint",
                )?;
                let shifts = &self
                    .energy_updates
                    .iter()
                    .min_by(|a, b| a.score_after.total_cmp(&b.score_after))
                    .expect("validated initial calibration")
                    .after;
                require(
                    (cp.completed > 0 || &cp.best.delta_e0 == shifts)
                        && cp.trajectory.first().is_none_or(|frame| {
                            frame.step != 0 || (&frame.delta_e0 == shifts && frame.score == start)
                        }),
                    "retained gradient ΔE₀ differs from the checkpoint",
                )?;
            }
            require(
                self.score_before == baseline
                    && cp.best.evaluation.score <= start
                    && (cp.completed > 0
                        || (cp.current == cp.best && cp.best.evaluation.score == start)),
                "gradient scores differ from the checkpoint",
            )?;
        }
        Ok(())
    }
}

#[cfg(feature = "refeff-runner")]
impl RmcSession {
    /// Try a fast gradient fit before the first RMC attempt. Call once on a
    /// fresh session with an unpolarized, exact prepared calculator.
    /// With [EnergyRefinement], each start uses the same calibrated input.
    /// ΔE₀ stays fixed during the approximate search and is refined locally
    /// at every full check, including shorter retries. Coordinates and shifts
    /// are retained together only if the total score decreases. Call `step`
    /// separately to continue RMC.
    ///
    /// By default the gradient uses pairs and three-leg triangles within
    /// the path radius. The full EXAFS calculation at the candidate structure
    /// uses every configured order, up to four legs by default. Choose
    /// [`GradientPaths::All`] to include every varying path in the derivative.
    /// If the full score rejects a proposal using multiple scattering, try up to two successive
    /// halvings toward the reference. A small seeded trial can break crystal
    /// symmetry. The most restrictive active-site displacement applies to
    /// the entire proposal. The session target can stop the search early, but
    /// only the full score determines acceptance and the session's stop reason.
    /// This is an optimizer, not sampling or an uncertainty estimate.
    ///
    /// Hard constraints are checked before a fresh evaluation of the entire
    /// candidate with every configured path order and structural penalty.
    /// Only a strict improvement replaces the current and best structures.
    /// The displacement reference, initial spectrum, RMC random stream,
    /// attempts, history and adaptation remain unchanged. The shortest dataset
    /// timeout covers the entire initialization. Cancellation or a calculation
    /// failure leaves the numerical session untouched.
    pub fn initialize_gradient(
        &mut self,
        settings: &GradientSettings,
        calculator: &mut PreparedRefeffCalculator,
    ) -> Result<GradientReport, RmcError> {
        let deadline = calculator.gradient_deadline(&self.checkpoint.problem);
        let seed = self.checkpoint.settings.moves.seed;
        let start = self
            .prepare_gradient_until(settings, calculator, deadline)?
            .fit_until(seed, deadline, |_| {})?;
        Ok(self.commit_gradient(start.report, start.state))
    }

    /// Fit one structure against one spectrum from independently seeded
    /// positions. Share the checked reference, tables and electronic inputs.
    /// Each start gets the same displacement limits and a separate timeout.
    /// Retain only the lowest full-score improvement, summaries and per-start
    /// measurements. An error or cancellation leaves the session untouched.
    /// See [`gradient_statistics`] for the optional shell bounds in Å.
    pub fn initialize_gradient_ensemble(
        &mut self,
        settings: &GradientSettings,
        calculator: &mut PreparedRefeffCalculator,
        count: usize,
        shell: Option<[f64; 2]>,
    ) -> Result<GradientReport, RmcError> {
        let mut seeds = self.gradient_starts(settings, calculator, count, shell, 1)?;
        Ok(self.commit_gradient(seeds.report, seeds.states.pop()))
    }

    /// In 0.2.18, fit one structure and spectrum, then improve the best
    /// accepted start before the first Monte Carlo move. Use a fresh
    /// session with an unpolarized, exact prepared calculator. With
    /// [EnergyRefinement], every full check also searches for a local ΔE₀
    /// improvement. The next pass uses the accepted shift for all path orders.
    ///
    /// Begin with `count = 1`, `shell = None` and `pass_limit = 4`.
    /// For multiple starts use positive jitter in Å. The optional shell
    /// limits in Å apply only to the independent starting fits. Providing
    /// a shell retains the starting measurements even for one start.
    /// Each extra pass uses up to 64 trials without a new random displacement.
    /// It updates the full spectrum and the selected derivatives at the last
    /// checked structure, retaining the original displacement bounds.
    /// Stop at the session target, the first pass without a strict full-score
    /// improvement, or the requested pass limit. Each pass has its own
    /// calculation timeout. Errors or cancellation leave the session unchanged.
    ///
    /// See [the fitting guide](https://github.com/Ameyanagi/rexafs/blob/dev/doc/rmc-gradient.md).
    /// Use [Self::initialize_gradient] for a quick fit without extra passes.
    pub fn initialize_refined_gradient(
        &mut self,
        settings: &GradientSettings,
        calculator: &mut PreparedRefeffCalculator,
        count: usize,
        shell: Option<[f64; 2]>,
        pass_limit: usize,
    ) -> Result<GradientReport, RmcError> {
        require(
            pass_limit > 0,
            "choose at least one gradient refinement pass",
        )?;
        let mut seeds = self.gradient_starts(settings, calculator, count, shell, 1)?;
        if count == 1 && shell.is_none() {
            seeds.report.ensemble = None;
        }
        let cp = &self.checkpoint;
        let mut best = seeds.states.pop();
        let mut passes = Vec::new();
        if let (Some(mut search), Some(current)) = (seeds.search, &mut best) {
            for _ in 0..pass_limit {
                let score_before = current.evaluation.score;
                if cp
                    .settings
                    .stopping
                    .target_score
                    .is_some_and(|t| score_before <= t)
                {
                    break;
                }
                let control = calculator.gradient_control(&cp.problem);
                if search.delta_e0 != current.delta_e0 {
                    // Release the old tables before allocating their replacements.
                    drop(search);
                    let mut work = seeds.report.clone();
                    work.radial_samples = 0;
                    search = Box::new(self.prepare_search(
                        calculator,
                        &mut work,
                        current,
                        control.deadline.expect("gradient passes have a deadline"),
                    )?);
                }
                let GradientCorrection {
                    steps,
                    multiple_paths,
                    skipped_multiple_paths,
                    structures,
                } = search.correction(
                    &cp.problem,
                    &cp.settings,
                    &self.prepared,
                    current,
                    calculator,
                    &control,
                )?;
                let (candidate, rejected_scores) = if let Some(structures) = structures {
                    let checked = self.check_gradient_trial(
                        &cp.problem,
                        calculator,
                        control.deadline,
                        (current, score_before),
                        structures,
                        can_backtrack(multiple_paths, skipped_multiple_paths),
                    )?;
                    seeds.report.energy_updates.extend(checked.energy_updates);
                    (Some(checked.state), checked.rejected_scores)
                } else {
                    (None, Vec::new())
                };
                control
                    .check()
                    .map_err(|e| RmcError::Calculator(e.to_string()))?;
                passes.push(GradientPass {
                    steps,
                    score_before,
                    multiple_paths,
                    skipped_multiple_paths,
                    rejected_scores,
                    trial_score: candidate.as_ref().map(|state| state.evaluation.score),
                });
                calculator.finished_gradient_pass();
                let Some(improved) =
                    candidate.filter(|state| state.evaluation.score < score_before)
                else {
                    break;
                };
                *current = improved;
            }
        }
        seeds.report.refinement = Some(GradientRefinement { pass_limit, passes });
        Ok(self.commit_gradient(seeds.report, best))
    }

    // The RMC and evolutionary initializers share the same scores and
    // per-start statistics. Keep at most the requested number of full states.
    pub(in crate::xafs::rmc) fn gradient_starts(
        &self,
        settings: &GradientSettings,
        calculator: &mut PreparedRefeffCalculator,
        count: usize,
        shell: Option<[f64; 2]>,
        retain: usize,
    ) -> Result<GradientSeeds, RmcError> {
        let first_seed = self.checkpoint.settings.moves.seed;
        require(
            count > 0 && (count == 1 || settings.jitter > 0.),
            "choose at least one start and use positive jitter for multiple starts",
        )?;
        let last_seed = first_seed
            .checked_add((count - 1) as u64)
            .ok_or_else(|| RmcError::Invalid("gradient seed range exceeds u64".into()))?;
        let mut measurements =
            statistics::Measurements::new(self.problem(), &self.prepared, shell)?;
        let mut search = self.prepare_gradient(settings, calculator)?;
        let mut states = Vec::<EnsembleState>::with_capacity(count.min(retain));
        let mut selected_seed = None;
        let mut report = None;
        let mut total_steps = 0;
        for seed in first_seed..=last_seed {
            let start = search.fit(seed)?;
            total_steps += start.report.steps;
            measurements.record(&start)?;
            if let Some(state) = start.state {
                // Stable ties keep the first seed, just like the report.
                let index = states.partition_point(|s| {
                    !s.evaluation
                        .score
                        .total_cmp(&state.evaluation.score)
                        .is_gt()
                });
                if index == 0 {
                    selected_seed = Some(seed);
                    report = Some(start.report);
                }
                if index < retain {
                    if states.len() == retain {
                        states.pop();
                    }
                    states.insert(index, state);
                }
            } else if report.is_none() {
                report = Some(start.report);
            }
        }
        let mut report = report.expect("at least one start was requested");
        report.ensemble = Some(Box::new(GradientEnsemble {
            first_seed,
            selected_seed,
            total_steps,
            statistics: measurements.finish(),
        }));
        Ok(GradientSeeds {
            report,
            states,
            search: search.search.map(Box::new),
        })
    }

    fn commit_gradient(
        &mut self,
        report: GradientReport,
        state: Option<EnsembleState>,
    ) -> GradientReport {
        let cp = &mut self.checkpoint;
        if let Some(state) = state {
            if let Some(frame) = cp.trajectory.first_mut() {
                frame.structures.clone_from(&state.structures);
                frame.score = state.evaluation.score;
                frame.delta_e0.clone_from(&state.delta_e0);
            }
            cp.diagnostics.improvement_anchor = state.evaluation.score;
            cp.current = state.clone();
            cp.best = state;
        }
        cp.gradient = Some(report.clone());
        report
    }
}

#[cfg(feature = "refeff-runner")]
pub(in crate::xafs::rmc) struct GradientSeeds {
    pub report: GradientReport,
    pub states: Vec<EnsembleState>,
    pub search: Option<Box<RadialSearch>>,
}
