//! Share radial tables and the starting geometry's derivatives across seeds.
use super::combined::LocalFit;
use super::*;
use crate::xafs::rmc::accelerated::{MultiplePlan, PathJacobian};
use ::refeff::{
    core::execution,
    exafs_gradient::{GradientOptions, SingleScatteringModel},
};
use std::time::Instant;

/// The geometry retained by the approximate search after an update. A
/// rejection increments the trial count while leaving the geometry unchanged.
/// Coordinates are valid only for this callback. No full check has run yet.
#[derive(Debug, Clone, Copy)]
pub struct GradientProgress<'a> {
    /// Attempted trials so far, including the optional symmetry trial.
    pub steps: usize,
    /// Strict decreases on the approximate loss so far.
    pub accepted_steps: usize,
    /// Unwrapped Cartesian coordinates in Å, in structure and then atom order.
    pub positions: &'a [[f64; 3]],
    /// Current approximate spectral loss, excluding structural penalties.
    pub proxy_loss: f64,
}

/// Prepared scattering model for independent coordinate fits. Borrowing the
/// session prevents changes to the reference, objective or RMC state. The
/// calculator can cache paths, but every fit starts at the original reference.
pub struct PreparedGradient<'a> {
    session: &'a RmcSession,
    calculator: &'a mut PreparedRefeffCalculator,
    template: GradientReport,
    pub(in crate::xafs::rmc) search: Option<RadialSearch>,
    jacobian: Option<PathJacobian>,
    skip: bool,
}

pub(in crate::xafs::rmc) struct RadialSearch {
    pub(super) delta_e0: Vec<f64>,
    model: SingleScatteringModel,
    multiple: MultiplePlan,
    step_size: f64,
    reference: Vec<[f64; 3]>,
    prediction: Vec<f64>,
    target: Vec<f64>,
    observation: Option<EnsembleProblem>,
    movable: Vec<bool>,
    bound: f64,
    baseline: f64,
}

#[derive(Default)]
pub(in crate::xafs::rmc) struct GradientCorrection {
    pub steps: usize,
    pub multiple_paths: usize,
    pub skipped_multiple_paths: usize,
    pub structures: Option<Vec<WeightedStructure>>,
}

pub(super) struct CheckedTrial {
    pub state: EnsembleState,
    pub rejected_scores: Vec<f64>,
    pub energy_updates: Vec<EnergyUpdate>,
}

// The union-grid search and verification are part of the same trial.
// A normal calculator batch would restart its timeout on each call.
struct EnergyCheck<'a> {
    calculator: &'a mut PreparedRefeffCalculator,
    deadline: Option<Instant>,
    // Only for one dataset, one structure and this trial. The energy
    // scan consumes these spectra before any changed shift is verified.
    scan: Option<(&'a [f64], Vec<CalculatedSpectrum>)>,
}

impl ExafsCalculator for EnergyCheck<'_> {
    fn name(&self) -> &str {
        self.calculator.name()
    }
    fn identity(&self) -> String {
        self.calculator.identity()
    }
    fn calibration_grid(&self, union: &[f64]) -> Option<Vec<f64>> {
        self.calculator.calibration_grid(union)
    }
    fn calculate(
        &mut self,
        configuration: &Configuration,
        absorber: usize,
        edge: Edge,
        k: &[f64],
    ) -> Result<Vec<f64>, RmcError> {
        Ok(self
            .calculate_batch(&[CalculationRequest {
                structure: 0,
                configuration,
                absorber,
                edge,
                k,
                options: None,
                paths: false,
            }])?
            .remove(0)
            .chi)
    }
    fn calculate_batch(
        &mut self,
        requests: &[CalculationRequest<'_>],
    ) -> Result<Vec<CalculatedSpectrum>, RmcError> {
        if let Some((knots, spectra)) = self.scan.take() {
            require(
                requests.len() == spectra.len()
                    && requests.iter().all(|r| !r.paths && r.k == knots),
                "the energy scan does not match the checked geometry's grid",
            )?;
            return Ok(spectra);
        }
        self.calculator
            .calculate_batch_until(requests, self.deadline)
    }
}

#[test]
fn local_energy_check_uses_the_remaining_trial_deadline() -> Result<(), RmcError> {
    let (problem, settings, mut calc) = super::tests::dimer()?;
    let settings = settings.with_energy_refinement(-3.0..=3.);
    let session = RmcSession::new(&problem, &settings, &mut calc)?;
    let requests = calc.stats().requests;
    let result = energy_refinement::refine_energy(
        &problem,
        &settings,
        &session.prepared,
        session.current(),
        energy_refinement::Search::Gradient,
        &mut EnergyCheck {
            calculator: &mut calc,
            deadline: Some(Instant::now()),
            scan: None,
        },
    );
    assert!(matches!(result, Err(RmcError::Calculator(s)) if s.contains("timed out")));
    assert_eq!(calc.stats().requests, requests);
    Ok(())
}

impl RmcSession {
    /// Prepare once for several random starts on a fresh session. Use a
    /// positive [`GradientSettings::jitter`] and distinct seeds for variation.
    /// The initial path derivatives are computed once during preparation
    /// unless the target is already met. Each [`PreparedGradient::fit`]
    /// returns a separate checked result.
    /// Neither this method nor the individual fits mutate the RMC session.
    /// Use [`Self::initialize_gradient`] to start a continuing RMC trajectory.
    ///
    /// Use a new session and calculator for each distinct structural or
    /// chemical hypothesis. Reusing these tables across different topologies,
    /// absorber selections or electronic inputs would change the model.
    pub fn prepare_gradient<'a>(
        &'a self,
        settings: &GradientSettings,
        calculator: &'a mut PreparedRefeffCalculator,
    ) -> Result<PreparedGradient<'a>, RmcError> {
        let deadline = calculator.gradient_deadline(self.problem());
        let mut prepared = self.prepare_gradient_until(settings, calculator, deadline)?;
        let control = execution::Control {
            cancellation: prepared.calculator.cancellation_token(),
            deadline: Some(deadline),
        };
        prepared.prepare_derivatives(&control)?;
        Ok(prepared)
    }

    pub(in crate::xafs::rmc) fn prepare_gradient_until<'a>(
        &'a self,
        settings: &GradientSettings,
        calculator: &'a mut PreparedRefeffCalculator,
        deadline: Instant,
    ) -> Result<PreparedGradient<'a>, RmcError> {
        settings.validate()?;
        let cp = &self.checkpoint;
        require(
            cp.completed == 0
                && cp.gradient.is_none()
                && cp.revisions.is_empty()
                && cp.current == cp.best
                && cp.current.structures == cp.initial.structures
                && cp.initial_energy.as_ref().map_or_else(
                    || cp.current == cp.initial,
                    |u| {
                        cp.current.delta_e0 == u.after
                            && cp.current.evaluation.score == u.score_after
                    },
                )
                && cp.calculator == calculator.identity(),
            "gradient initialization needs a fresh session and its original prepared calculator",
        )?;
        let control = execution::Control {
            cancellation: calculator.cancellation_token(),
            deadline: Some(deadline),
        };
        let interrupted = |e: ::refeff::Interrupted| RmcError::Calculator(e.to_string());
        control.check().map_err(interrupted)?;
        if let Some(observe) = &mut calculator.gradient_observer {
            observe(&cp.current);
        }
        let mut report = GradientReport {
            settings: *settings,
            outcome: GradientOutcome::AlreadyFit,
            steps: 0,
            accepted_steps: 0,
            tables: 0,
            radial_samples: 0,
            pairs: 0,
            multiple_paths: 0,
            skipped_multiple_paths: 0,
            rejected_scores: Vec::new(),
            score_before: cp.current.evaluation.score,
            energy_updates: cp.initial_energy.iter().cloned().collect(),
            proxy_loss: None,
            trial_score: None,
            ensemble: None,
            refinement: None,
        };
        let goal = cp.settings.stopping.target_score;
        let skip = goal.is_some_and(|t| report.score_before <= t)
            || cp.current.evaluation.datasets.iter().all(|d| d.score == 0.);
        let search = if skip {
            None
        } else {
            Some(self.prepare_search(calculator, &mut report, &cp.current, deadline)?)
        };
        control.check().map_err(interrupted)?;
        Ok(PreparedGradient {
            session: self,
            calculator,
            template: report,
            search,
            jacobian: None,
            skip,
        })
    }

    // The linear response can overstate the benefit of a large move. Only
    // spend extra full evaluations when it actually fails, and keep the
    // original deadline and physical constraints for every shorter trial.
    pub(super) fn check_gradient_trial(
        &self,
        problem: &EnsembleProblem,
        calculator: &mut PreparedRefeffCalculator,
        deadline: Option<Instant>,
        (anchor, score): (&EnsembleState, f64),
        mut structures: Vec<WeightedStructure>,
        backtrack: bool,
    ) -> Result<CheckedTrial, RmcError> {
        let settings = &self.checkpoint.settings;
        let mut rejected = Vec::new();
        let mut energy_updates = Vec::new();
        let total = self.prepared.absorbers.iter().flatten().map(Vec::len).sum();
        // For one spectrum with no path output, share the geometry batch
        // with the local energy scan. Include the scan knots while
        // retaining the exact parent-shift samples for the full objective.
        // Every retry has the same parent shift but a different geometry.
        let knots = match (&settings.energy_refinement, problem.datasets.as_slice()) {
            (Some(policy), [data]) if structures.len() == 1 && !settings.retain_paths => {
                let shifts = policy.grid(anchor.delta_e0[0], false);
                let (_, grid) = calibration::shifted_grids(&data.exafs.k, &shifts)?;
                Some(calculator.calibration_grid(&grid).unwrap_or(grid))
            }
            _ => None,
        };
        loop {
            let _check = calculator
                .monitor
                .gradient_work(GradientActivity::FullCheck {
                    sites: 0,
                    total,
                    retry: rejected.len(),
                });
            let mut scan = None;
            let mut trial = evaluate_prepared_with(
                problem,
                settings,
                &self.prepared,
                structures,
                &anchor.delta_e0,
                None,
                &mut |requests| {
                    let Some(knots) = knots.as_deref() else {
                        return calculator.calculate_batch_until(requests, deadline);
                    };
                    let parent = requests[0].k;
                    let mut grid = [parent, knots].concat();
                    grid.sort_by(f64::total_cmp);
                    grid.dedup();
                    let indices = |points: &[f64]| {
                        points
                            .iter()
                            .map(|v| {
                                grid.binary_search_by(|q| q.total_cmp(v))
                                    .expect("combined grid contains each sample")
                            })
                            .collect::<Vec<_>>()
                    };
                    let original = indices(parent);
                    let extra = indices(knots);
                    let batch: Vec<_> = requests
                        .iter()
                        .map(|r| CalculationRequest { k: &grid, ..*r })
                        .collect();
                    let mut full = calculator.calculate_batch_until(&batch, deadline)?;
                    let mut sampled = Vec::with_capacity(full.len());
                    for spectrum in &mut full {
                        sampled.push(CalculatedSpectrum {
                            chi: extra.iter().map(|&i| spectrum.chi[i]).collect(),
                            paths: Vec::new(),
                        });
                        spectrum.chi = original.iter().map(|&i| spectrum.chi[i]).collect();
                    }
                    scan = Some((knots, sampled));
                    Ok(full)
                },
            )?;
            if settings.energy_refinement.is_some() {
                // Every retry uses the retained parent shift. A failed proposal
                // cannot influence the next geometry's local search interval.
                let _energy = calculator.monitor.gradient_work(GradientActivity::Energy {
                    sites: if scan.is_some() { total } else { 0 },
                    total,
                });
                let (verified, update) = energy_refinement::refine_energy(
                    problem,
                    settings,
                    &self.prepared,
                    &trial,
                    energy_refinement::Search::Gradient,
                    &mut EnergyCheck {
                        calculator,
                        deadline,
                        scan,
                    },
                )?;
                energy_updates.push(update);
                trial = verified;
            }
            if let Some(observe) = &mut calculator.gradient_observer {
                observe(&trial);
            }
            if !backtrack || trial.evaluation.score < score || rejected.len() == MAX_BACKTRACKS {
                return Ok(CheckedTrial {
                    state: trial,
                    rejected_scores: rejected,
                    energy_updates,
                });
            }
            structures = trial.structures.clone();
            for (part, original) in structures.iter_mut().zip(&anchor.structures) {
                for (atom, base) in part
                    .configuration
                    .atoms
                    .iter_mut()
                    .zip(&original.configuration.atoms)
                {
                    atom.position =
                        std::array::from_fn(|a| f64::midpoint(atom.position[a], base.position[a]));
                }
            }
            // A minimum-distance exclusion need not hold at the midpoint.
            if !settings.constraints.allowed(
                &structures,
                &problem.structures,
                &settings.moves,
                None,
            )? {
                return Ok(CheckedTrial {
                    state: trial,
                    rejected_scores: rejected,
                    energy_updates,
                });
            }
            rejected.push(trial.evaluation.score);
        }
    }

    pub(super) fn prepare_search(
        &self,
        calculator: &mut PreparedRefeffCalculator,
        report: &mut GradientReport,
        anchor: &EnsembleState,
        deadline: Instant,
    ) -> Result<RadialSearch, RmcError> {
        let cp = &self.checkpoint;
        let mut reference = Vec::new();
        let mut offsets = Vec::new();
        for structure in &cp.problem.structures {
            offsets.push(reference.len());
            reference.extend(structure.configuration.atoms.iter().map(|a| a.position));
        }
        let mut movable = vec![false; reference.len()];
        let catalogue_limit = calculator.gradient_displacement();
        let mut limits = vec![0.; reference.len()];
        for &(s, i) in &self.prepared.movable {
            let element = cp.problem.structures[s].configuration.atoms[i].atomic_number;
            let limit = cp
                .settings
                .constraints
                .displacements
                .iter()
                .find(|d| d.element == element)
                .map(|d| d.maximum)
                .or(cp.settings.moves.max_displacement)
                .unwrap_or(catalogue_limit)
                .min(catalogue_limit);
            limits[offsets[s] + i] = limit;
            movable[offsets[s] + i] = limit > 0.;
        }
        require(movable.contains(&true), "gradient fitting requires at least one movable site and a positive catalogue displacement")?;
        let (model, residual, multiple) =
            calculator.radial_model(self, anchor, &mut movable, &limits, report, deadline)?;
        // A fixed phase or an isolated site must not limit other atoms.
        let bound = limits
            .into_iter()
            .zip(&movable)
            .filter_map(|(limit, &free)| free.then_some(limit))
            .fold(catalogue_limit, f64::min);
        let numerical =
            |e: ::refeff::exafs_gradient::GradientError| RmcError::Calculator(e.to_string());
        // The target starts as P(observed − full(reference)). Shift it by
        // P(single(reference)). A higher-order derivative contributes only
        // through displacements relative to this same reference.
        let prediction = model.predict(&reference).map_err(numerical)?;
        let (baseline, target) = shifted_target(residual, &prediction);
        Ok(RadialSearch {
            delta_e0: anchor.delta_e0.clone(),
            model,
            multiple,
            step_size: report.settings.step_size,
            reference,
            prediction,
            target,
            movable,
            bound,
            baseline,
            observation: None,
        })
    }
}

fn shifted_target(mut residual: Vec<f64>, prediction: &[f64]) -> (f64, Vec<f64>) {
    let baseline = residual.iter().map(|v| v * v).sum::<f64>();
    for (value, predicted) in residual.iter_mut().zip(prediction) {
        *value += predicted;
    }
    (baseline, residual)
}

impl PreparedGradient<'_> {
    /// Change only the unweighted χ(k) for subsequent independent fits, and
    /// return the new full score of the original reference. Requires a single
    /// fixed-energy dataset on the same measured grid. Calibration, weights, constraints,
    /// electronic inputs, the reference geometry and the session stay fixed.
    /// For resampling, prepare once and call this before each group of seeds.
    /// A failed change leaves the last successful observation in effect.
    pub fn set_observation(&mut self, chi: &[f64]) -> Result<f64, RmcError> {
        let session = self.session;
        let cp = &session.checkpoint;
        require(cp.settings.energy_refinement.is_none(),
            "changing χ with prepared tables requires fixed ΔE₀. Create a new session to recalibrate a new observation")?;
        let [dataset] = cp.problem.datasets.as_slice() else {
            return Err(RmcError::Invalid(
                "changing χ requires exactly one dataset".into(),
            ));
        };
        require(
            chi.len() == dataset.exafs.k.len() && chi.iter().all(|x| x.is_finite()),
            "expected finite χ on the full measured grid",
        )?;
        let deadline = self.calculator.gradient_deadline(&cp.problem);
        let control = execution::Control {
            cancellation: self.calculator.cancellation_token(),
            deadline: Some(deadline),
        };
        let interrupted = |e: ::refeff::Interrupted| RmcError::Calculator(e.to_string());
        control.check().map_err(interrupted)?;
        let mut observation = cp.problem.clone();
        // Processing provenance belongs to the original measured χ only.
        let data = &mut observation.datasets[0];
        data.source = None;
        data.exafs.chi.copy_from_slice(chi);
        let objective = &session.prepared.objectives[0];
        let full = &cp.initial.evaluation.datasets[0].chi;
        let spectral = objective.score(&data.exafs, full)?;
        let score = cp.initial.penalty + spectral;
        require(score.is_finite(), "non-finite reference score")?;
        let skip = spectral == 0.
            || cp
                .settings
                .stopping
                .target_score
                .is_some_and(|t| score <= t);
        if !skip {
            let residual = objective.gradient_residual(&data.exafs, full)?;
            // The first observation may already have satisfied the target.
            // Build tables at most once, on the first actual search.
            let search = match &mut self.search {
                Some(search) => search,
                None => {
                    let mut report = self.template.clone();
                    let search = session.prepare_search(
                        self.calculator,
                        &mut report,
                        &cp.current,
                        deadline,
                    )?;
                    control.check().map_err(interrupted)?;
                    self.template = report;
                    self.search.insert(search)
                }
            };
            (search.baseline, search.target) = shifted_target(residual, &search.prediction);
            search.observation = Some(observation);
        }
        self.template.score_before = score;
        self.skip = skip;
        Ok(score)
    }

    // An initially matched observation can be replaced before the first
    // actual start. The Jacobian depends on the grid, not the observed χ.
    fn prepare_derivatives(&mut self, control: &execution::Control) -> Result<(), RmcError> {
        if let (None, Some(search)) = (&self.jacobian, &self.search) {
            self.jacobian = Some(search.multiple.linearize(
                self.calculator,
                self.session.problem(),
                &self.session.prepared,
                &self.session.problem().structures,
                &search.movable,
                control,
            )?);
        }
        Ok(())
    }

    /// Fit one seed. The shortest dataset timeout applies independently to
    /// preparation and each start. Identical seeds repeat the same search.
    pub fn fit(&mut self, seed: u64) -> Result<GradientStart, RmcError> {
        self.fit_with_progress(seed, |_| {})
    }

    /// Like [`Self::fit`], with a callback after the starting evaluation and
    /// every attempted update. The first callback includes the symmetry trial
    /// if enabled. No callback is made when the initial score met the target.
    /// Inspect the returned report for the final, fully checked outcome.
    pub fn fit_with_progress(
        &mut self,
        seed: u64,
        progress: impl FnMut(GradientProgress<'_>),
    ) -> Result<GradientStart, RmcError> {
        let deadline = self.calculator.gradient_deadline(self.session.problem());
        self.fit_until(seed, deadline, progress)
    }

    pub(super) fn fit_until(
        &mut self,
        seed: u64,
        deadline: Instant,
        progress: impl FnMut(GradientProgress<'_>),
    ) -> Result<GradientStart, RmcError> {
        let control = execution::Control {
            cancellation: self.calculator.cancellation_token(),
            deadline: Some(deadline),
        };
        let interrupted = |e: ::refeff::Interrupted| RmcError::Calculator(e.to_string());
        control.check().map_err(interrupted)?;
        self.prepare_derivatives(&control)?;
        let mut result = GradientStart {
            seed,
            report: self.template.clone(),
            state: None,
        };
        if self.skip {
            result.report.pairs = 0;
            result.report.tables = 0;
            result.report.radial_samples = 0;
        } else if let Some(search) = &self.search {
            let jacobian = self
                .jacobian
                .as_ref()
                .expect("a prepared search has derivatives");
            result.report.multiple_paths = jacobian.paths;
            result.report.skipped_multiple_paths = jacobian.skipped;
            let trial = execution::with_control(control.clone(), || {
                search.run(
                    self.session,
                    self.calculator,
                    &mut result,
                    jacobian,
                    deadline,
                    progress,
                )
            })?;
            control.check().map_err(interrupted)?;
            if let Some(state) = trial {
                let report = &mut result.report;
                report.trial_score = Some(state.evaluation.score);
                if state.evaluation.score < report.score_before {
                    report.outcome = GradientOutcome::Accepted;
                    result.state = Some(state);
                } else {
                    report.outcome = GradientOutcome::NoImprovement;
                }
            }
        }
        self.calculator.finished_gradient_start();
        Ok(result)
    }
}

impl RadialSearch {
    // Refresh the higher-order offset and the derivatives of the selected
    // active paths at the best structure.
    // Returning coordinates lets evolution batch the full score with its
    // other children. Standalone gradient refinement scores one at a time.
    pub(in crate::xafs::rmc) fn correction(
        &self,
        problem: &EnsembleProblem,
        session: &SessionSettings,
        prepared: &PreparedEnsemble,
        elite: &EnsembleState,
        calculator: &PreparedRefeffCalculator,
        control: &execution::Control,
    ) -> Result<GradientCorrection, RmcError> {
        let interrupted = |e: ::refeff::Interrupted| RmcError::Calculator(e.to_string());
        control.check().map_err(interrupted)?;
        let start: Vec<_> = elite.structures[0]
            .configuration
            .atoms
            .iter()
            .map(|a| a.position)
            .collect();
        // Evolution can move sites outside every radial pair. Freeze them at
        // the elite while keeping active sites bounded around the input.
        let mut reference = self.reference.clone();
        for (i, &active) in self.movable.iter().enumerate() {
            if !active {
                reference[i] = start[i];
            } else if crate::xafs::rmc::geometry::distance(start[i], reference[i]) > self.bound {
                // A legal RMC move may exceed the tightest shared radius.
                // Reject the elite before computing its path derivatives.
                return Ok(GradientCorrection::default());
            }
        }
        let residual = prepared.objectives[0].gradient_residual(
            &problem.datasets[0].exafs,
            &elite.evaluation.datasets[0].chi,
        )?;
        let jacobian = self.multiple.linearize(
            calculator,
            problem,
            prepared,
            &elite.structures,
            &self.movable,
            control,
        )?;
        let result = execution::with_control(control.clone(), || {
            let prediction = self.model.predict(&start)?;
            let (loss, target) = shifted_target(residual, &prediction);
            let local = LocalFit {
                radial: &self.model,
                multiple: &jacobian,
                anchor: &start,
                target: &target,
            };
            let trials = calculator.monitor.gradient_trials(CORRECTION_TRIALS);
            let fit = local.refine(
                &reference,
                &start,
                &self.movable,
                self.bound,
                &GradientOptions {
                    max_steps: CORRECTION_TRIALS,
                    step_size: self.step_size,
                    target_loss: None,
                },
                |fit| trials(fit.steps, fit.accepted_steps),
            )?;
            Ok::<_, ::refeff::exafs_gradient::GradientError>((fit, loss))
        });
        control.check().map_err(interrupted)?;
        let (fit, loss) = result.map_err(|e| RmcError::Calculator(e.to_string()))?;
        let mut correction = GradientCorrection {
            steps: fit.steps,
            multiple_paths: jacobian.paths,
            skipped_multiple_paths: jacobian.skipped,
            structures: None,
        };
        if fit.accepted_steps == 0 || fit.loss >= loss {
            return Ok(correction);
        }
        let mut structures = elite.structures.clone();
        for (atom, position) in structures[0]
            .configuration
            .atoms
            .iter_mut()
            .zip(fit.positions)
        {
            atom.position = position;
        }
        let valid =
            session
                .constraints
                .allowed(&structures, &problem.structures, &session.moves, None)?;
        correction.structures = valid.then_some(structures);
        Ok(correction)
    }

    fn run(
        &self,
        session: &RmcSession,
        calculator: &mut PreparedRefeffCalculator,
        result: &mut GradientStart,
        jacobian: &PathJacobian,
        deadline: Instant,
        mut progress: impl FnMut(GradientProgress<'_>),
    ) -> Result<Option<EnsembleState>, RmcError> {
        let report = &mut result.report;
        let settings = report.settings;
        let cp = &session.checkpoint;
        let numerical =
            |e: ::refeff::exafs_gradient::GradientError| RmcError::Calculator(e.to_string());
        let RadialSearch {
            reference,
            target,
            model,
            movable,
            bound,
            baseline,
            observation,
            ..
        } = self;
        let local = LocalFit {
            radial: model,
            multiple: jacobian,
            anchor: reference,
            target,
        };
        let mut start = reference.clone();
        if settings.jitter > 0. {
            // A dedicated ChaCha stream preserves every subsequent RMC draw.
            let mut rng = ChaCha8Rng::seed_from_u64(result.seed);
            rng.set_stream(1);
            let width = (3f64.sqrt() * settings.jitter).min(bound / 4.);
            for (point, &free) in start.iter_mut().zip(movable) {
                if free {
                    for v in point {
                        *v += width * (2. * rng.random::<f64>() - 1.);
                    }
                }
            }
            report.steps = 1;
            match local.loss(&start) {
                Ok(loss) if loss < *baseline => {
                    report.accepted_steps = 1;
                }
                // Even an uphill perturbation can escape a symmetric saddle.
                // The endpoint must still beat the unperturbed reference.
                Ok(_) => {}
                Err(::refeff::exafs_gradient::GradientError::BelowMinimum { .. }) => {
                    start.clone_from(reference)
                }
                Err(e) => return Err(numerical(e)),
            }
        }
        let options = GradientOptions {
            max_steps: settings.max_steps - report.steps,
            step_size: settings.step_size,
            target_loss: cp
                .settings
                .stopping
                .target_score
                .map(|v| (v - cp.initial.penalty).max(0.)),
        };
        let fit = {
            let trials = calculator.monitor.gradient_trials(settings.max_steps);
            local
                .refine(reference, &start, movable, *bound, &options, |fit| {
                    let update = GradientProgress {
                        steps: report.steps + fit.steps,
                        accepted_steps: report.accepted_steps + fit.accepted_steps,
                        positions: &fit.positions,
                        proxy_loss: fit.loss,
                    };
                    trials(update.steps, update.accepted_steps);
                    progress(update);
                })
                .map_err(numerical)?
        };
        report.steps += fit.steps;
        report.accepted_steps += fit.accepted_steps;
        report.proxy_loss = Some(fit.loss);
        if report.accepted_steps == 0 || fit.loss >= *baseline {
            report.outcome = GradientOutcome::NoDescent;
            return Ok(None);
        }

        let mut structures = cp.problem.structures.clone();
        for (atom, position) in structures
            .iter_mut()
            .flat_map(|s| &mut s.configuration.atoms)
            .zip(fit.positions)
        {
            atom.position = position;
        }
        if !cp.settings.constraints.allowed(
            &structures,
            &cp.problem.structures,
            &cp.settings.moves,
            None,
        )? {
            report.outcome = GradientOutcome::ConstraintRejected;
            return Ok(None);
        }
        let checked = session.check_gradient_trial(
            observation.as_ref().unwrap_or(&cp.problem),
            calculator,
            Some(deadline),
            (&cp.current, report.score_before),
            structures,
            can_backtrack(jacobian.paths, jacobian.skipped),
        )?;
        report.rejected_scores = checked.rejected_scores;
        report.energy_updates.extend(checked.energy_updates);
        Ok(Some(checked.state))
    }
}

#[cfg(test)]
impl RadialSearch {
    pub(super) fn derivative_at_input(
        &self,
        session: &RmcSession,
        calculator: &PreparedRefeffCalculator,
    ) -> Result<(usize, Vec<[f64; 3]>), RmcError> {
        let problem = session.problem();
        let jacobian = self.multiple.linearize(
            calculator,
            problem,
            &session.prepared,
            &problem.structures,
            &self.movable,
            &calculator.gradient_control(problem),
        )?;
        let fit = LocalFit {
            radial: &self.model,
            multiple: &jacobian,
            anchor: &self.reference,
            target: &self.target,
        };
        let (_, gradient) = fit
            .loss_gradient(&self.reference)
            .map_err(|e| RmcError::Calculator(e.to_string()))?;
        Ok((jacobian.paths, gradient))
    }
}
