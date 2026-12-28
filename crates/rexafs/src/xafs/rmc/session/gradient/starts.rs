//! Reuse an immutable single-scattering model across independent starts.
use super::*;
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

/// Prepared radial tables for independent coordinate fits. Borrowing the
/// session prevents changes to the reference, objective or RMC state. The
/// calculator can cache paths, but every fit starts at the original reference.
pub struct PreparedGradient<'a> {
    session: &'a RmcSession,
    calculator: &'a mut PreparedRefeffCalculator,
    template: GradientReport,
    pub(in crate::xafs::rmc) search: Option<RadialSearch>,
    skip: bool,
}

pub(in crate::xafs::rmc) struct RadialSearch {
    model: SingleScatteringModel,
    reference: Vec<[f64; 3]>,
    prediction: Vec<f64>,
    target: Vec<f64>,
    observation: Option<EnsembleProblem>,
    movable: Vec<bool>,
    bound: f64,
    baseline: f64,
}

impl RmcSession {
    /// Prepare once for several random starts on a fresh session. Use a
    /// positive [`GradientSettings::jitter`] and distinct seeds for variation.
    /// Each [`PreparedGradient::fit`] returns a separate checked result.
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
        self.prepare_gradient_until(settings, calculator, deadline)
    }

    pub(super) fn prepare_gradient_until<'a>(
        &'a self,
        settings: &GradientSettings,
        calculator: &'a mut PreparedRefeffCalculator,
        deadline: Instant,
    ) -> Result<PreparedGradient<'a>, RmcError> {
        settings.validate()?;
        let cp = &self.checkpoint;
        require(
            cp.completed == 0 && cp.gradient.is_none() && cp.revisions.is_empty()
                && cp.settings.energy_refinement.is_none() && cp.current == cp.initial
                && cp.calculator == calculator.identity(),
            "gradient initialization needs a fresh, fixed-ΔE₀ session and its original prepared calculator",
        )?;
        let control = execution::Control {
            cancellation: calculator.cancellation_token(),
            deadline: Some(deadline),
        };
        let interrupted = |e: ::refeff::Interrupted| RmcError::Calculator(e.to_string());
        control.check().map_err(interrupted)?;
        let mut report = GradientReport {
            settings: *settings,
            outcome: GradientOutcome::AlreadyFit,
            steps: 0,
            accepted_steps: 0,
            tables: 0,
            radial_samples: 0,
            pairs: 0,
            score_before: cp.initial.evaluation.score,
            proxy_loss: None,
            trial_score: None,
            ensemble: None,
        };
        let goal = cp.settings.stopping.target_score;
        let skip = goal.is_some_and(|t| report.score_before <= t)
            || cp.initial.evaluation.datasets.iter().all(|d| d.score == 0.);
        let search = if skip {
            None
        } else {
            Some(self.prepare_search(calculator, &mut report, deadline)?)
        };
        control.check().map_err(interrupted)?;
        Ok(PreparedGradient {
            session: self,
            calculator,
            template: report,
            search,
            skip,
        })
    }

    fn prepare_search(
        &self,
        calculator: &mut PreparedRefeffCalculator,
        report: &mut GradientReport,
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
        let (model, residual) =
            calculator.radial_model(cp, &self.prepared, &mut movable, &limits, report, deadline)?;
        // A fixed phase or an isolated site must not limit other atoms.
        let bound = limits
            .into_iter()
            .zip(&movable)
            .filter_map(|(limit, &free)| free.then_some(limit))
            .fold(catalogue_limit, f64::min);
        let numerical =
            |e: ::refeff::exafs_gradient::GradientError| RmcError::Calculator(e.to_string());
        // The target starts as P(observed − full(reference)). Shift it by
        // P(single(reference)), freezing the omitted paths during the search.
        let prediction = model.predict(&reference).map_err(numerical)?;
        let (baseline, target) = shifted_target(residual, &prediction);
        Ok(RadialSearch {
            model,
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
    /// dataset on the same measured grid. Calibration, weights, constraints,
    /// electronic inputs, the reference geometry and the session stay fixed.
    /// For resampling, prepare once and call this before each group of seeds.
    /// A failed change leaves the last successful observation in effect.
    pub fn set_observation(&mut self, chi: &[f64]) -> Result<f64, RmcError> {
        let session = self.session;
        let cp = &session.checkpoint;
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
                    let search = session.prepare_search(self.calculator, &mut report, deadline)?;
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
            let trial = execution::with_control(control.clone(), || {
                search.run(
                    self.session,
                    self.calculator,
                    &mut result.report,
                    seed,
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
        Ok(result)
    }
}

impl RadialSearch {
    // Recalculate the omitted-path offset at the current elite. Returning
    // coordinates here lets the ordinary generation batch check the full score.
    pub(in crate::xafs::rmc) fn elite_child(
        &self,
        cp: &EvolutionCheckpoint,
        prepared: &PreparedEnsemble,
        calculator: &PreparedRefeffCalculator,
        settings: &GradientSettings,
    ) -> Result<(usize, Option<Vec<WeightedStructure>>), RmcError> {
        use ::refeff::exafs_gradient::GradientError;
        let problem = cp.problem();
        let control = execution::Control {
            cancellation: calculator.cancellation_token(),
            deadline: Some(calculator.gradient_deadline(problem)),
        };
        let interrupted = |e: ::refeff::Interrupted| RmcError::Calculator(e.to_string());
        control.check().map_err(interrupted)?;
        let elite = cp.best().expect("validated population");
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
            }
        }
        let residual = prepared.objectives[0].gradient_residual(
            &problem.datasets[0].exafs,
            &elite.evaluation.datasets[0].chi,
        )?;
        let result = execution::with_control(control.clone(), || {
            let prediction = self.model.predict(&start)?;
            let (loss, target) = shifted_target(residual, &prediction);
            let fit = self.model.refine(
                &reference,
                &start,
                &self.movable,
                self.bound,
                &target,
                &GradientOptions {
                    max_steps: settings.max_steps,
                    step_size: settings.step_size,
                    target_loss: None,
                },
            )?;
            Ok((fit, loss))
        });
        control.check().map_err(interrupted)?;
        let (fit, loss) = match result {
            Ok(v) => v,
            // A legal RMC move may exceed the most restrictive active radius.
            Err(GradientError::StartOutsideBound { .. }) => return Ok((0, None)),
            Err(e) => return Err(RmcError::Calculator(e.to_string())),
        };
        if fit.loss >= loss {
            return Ok((fit.steps, None));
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
        let session = cp.session_settings();
        let valid =
            session
                .constraints
                .allowed(&structures, &problem.structures, &session.moves, None)?;
        Ok((fit.steps, valid.then_some(structures)))
    }

    fn run(
        &self,
        session: &RmcSession,
        calculator: &mut PreparedRefeffCalculator,
        report: &mut GradientReport,
        seed: u64,
        deadline: Instant,
        mut progress: impl FnMut(GradientProgress<'_>),
    ) -> Result<Option<EnsembleState>, RmcError> {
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
        let mut start = reference.clone();
        if settings.jitter > 0. {
            // A dedicated ChaCha stream preserves every subsequent RMC draw.
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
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
            match model.predict(&start) {
                Ok(y)
                    if y.iter()
                        .zip(target)
                        .map(|(v, t)| (v - t).powi(2))
                        .sum::<f64>()
                        < *baseline =>
                {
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
        let fit = model
            .refine_with_progress(
                reference,
                &start,
                movable,
                *bound,
                target,
                &options,
                |fit| {
                    progress(GradientProgress {
                        steps: report.steps + fit.steps,
                        accepted_steps: report.accepted_steps + fit.accepted_steps,
                        positions: &fit.positions,
                        proxy_loss: fit.loss,
                    });
                },
            )
            .map_err(numerical)?;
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
        evaluate_prepared_with(
            observation.as_ref().unwrap_or(&cp.problem),
            &cp.settings,
            &session.prepared,
            structures,
            &[],
            None,
            &mut |requests| calculator.calculate_batch_until(requests, Some(deadline)),
        )
        .map(Some)
    }
}
