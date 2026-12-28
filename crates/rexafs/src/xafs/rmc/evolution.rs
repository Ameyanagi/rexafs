use super::session::{
    evaluate_candidates, evaluate_prepared, normalize, prepare, validate_state, PreparedEnsemble,
};
use super::*;
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;

/// Evolutionary optimization settings. Individuals contain complete mixtures;
/// their populations are never averaged to produce an EXAFS spectrum. This is
/// optimization, not equilibrium sampling or an uncertainty estimator.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct EvolutionSettings {
    /// Individual count, 2..=1024; default 12.
    pub population: usize,
    /// Total generations; default 50.
    pub generations: usize,
    /// Lowest-scoring individuals copied unchanged each generation; default 2.
    pub elite: usize,
    /// Independent draws per tournament, sampled with replacement; default 3.
    pub tournament: usize,
    /// Probability of proposing a displacement for each movable atom, default
    /// 0.25. Since 0.2.18 an out-of-bounds mutation retains that atom's inherited
    /// position. Pair, bond and other hard constraints still apply to the child.
    pub mutation_probability: f64,
    /// Maximum constrained attempts to produce each child; default 16.
    /// Exhaustion retains its selected parent, so population size stays fixed.
    pub attempts_per_child: usize,
    /// Trigger larger mutation below this population RMS diversity in Å; default 0.02.
    pub minimum_diversity: f64,
    /// Trigger larger mutation after this many generations without improvement;
    /// zero disables the stagnation trigger, default 10.
    pub stagnation_generations: usize,
    /// Multiplier for coordinate and weight mutation when triggered; default 4.
    pub hypermutation_factor: f64,
    /// Convert a fraction difference into Å for the diversity metric; default 1.
    pub weight_distance_scale: f64,
    /// Since 0.2.10: Metropolis attempts after crossover/mutation for each nonelite
    /// child. Zero preserves the original EA; start with one, then benchmark.
    /// The best state visited during refinement survives, including its start.
    pub local_steps: usize,
}
impl Default for EvolutionSettings {
    fn default() -> Self {
        Self {
            population: 12,
            generations: 50,
            elite: 2,
            tournament: 3,
            mutation_probability: 0.25,
            attempts_per_child: 16,
            minimum_diversity: 0.02,
            stagnation_generations: 10,
            hypermutation_factor: 4.,
            weight_distance_scale: 1.,
            local_steps: 0,
        }
    }
}
impl EvolutionSettings {
    /// Since 0.2.12: validate population, mutation and local-work limits without
    /// evaluating scattering. The defaults in [`Self::default`] are recommended
    /// starting values; larger populations and local budgets multiply work.
    pub fn validate(&self) -> Result<(), RmcError> {
        validate(self)
    }
}
/// One completed generation's diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvolutionGeneration {
    /// One-based generation number.
    pub generation: usize,
    /// Best objective, with elitism preserving every improvement.
    pub best_score: f64,
    /// Mean population objective; None in historical records that did not retain it.
    #[serde(default)]
    pub mean_score: Option<f64>,
    /// Mean pairwise RMS over movable coordinates and scaled weights, in Å.
    /// Coordinates are unwrapped and are not rotationally or translationally aligned.
    pub diversity: f64,
    /// Whether larger mutation was used for this generation.
    pub hypermutation: bool,
    /// Children replaced by a parent after exhausting hard-constraint attempts.
    pub constraint_fallbacks: usize,
    /// Completed local Metropolis attempts this generation.
    #[serde(default)]
    pub local_attempts: usize,
    /// Accepted local moves this generation.
    #[serde(default)]
    pub local_accepted: usize,
    /// Local hard rejections before calculation, this generation.
    #[serde(default)]
    pub local_constraint_rejected: usize,
    /// Feedback scale after this generation, when hybrid refinement is enabled.
    #[serde(default = "default_scale")]
    pub step_scale: f64,
}
fn default_scale() -> f64 {
    1.
}

/// One attempt to improve the best member with updated scattering derivatives.
/// The elite survives unchanged. A strictly better full score admits the
/// candidate to a child slot before any local Metropolis moves.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EvolutionGradientUpdate {
    /// One-based generation number.
    pub generation: usize,
    /// Approximate coordinate trials, at most 64. Zero means there was no
    /// admissible starting displacement or no descent direction.
    pub steps: usize,
    /// Complete objective of the previous generation's best member.
    pub score_before: f64,
    /// Complete candidate objective. Absent when the approximate search
    /// failed to descend or its result violated a hard constraint.
    pub trial_score: Option<f64>,
}

/// Serializable evolutionary population and RNG state. Restore through
/// [`EvolutionSession::resume`] to validate topology, constraints and spectra.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvolutionCheckpoint {
    version: u32,
    calculator: String,
    problem: EnsembleProblem,
    session: SessionSettings,
    settings: EvolutionSettings,
    population: Vec<EnsembleState>,
    rng: ChaCha8Rng,
    completed: usize,
    stagnation: usize,
    history: Vec<EvolutionGeneration>,
    #[serde(default)]
    local_completed: usize,
    #[serde(default)]
    adaptation: StepAdaptationState,
    #[serde(default)]
    revisions: Vec<CalculatorRevision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gradient: Option<GradientReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gradient_updates: Vec<EvolutionGradientUpdate>,
    // Keep this even if the caller has disabled history. Repeating a
    // deterministic update from the same elite gives the same result.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gradient_stalled: bool,
}

/// Since 0.2.18, these accessors inspect saved data without copying
/// the population or running calculations. Use [`EvolutionSession::resume`] to
/// validate the population and its scores before continuing a run.
impl EvolutionCheckpoint {
    /// Inspect the optional generation-zero gradient starts, including their
    /// full scores and which seed produced the best checked improvement.
    pub fn gradient_report(&self) -> Option<&GradientReport> {
        self.gradient.as_ref()
    }

    /// Recent full-score checks during gradient-guided generations, in order.
    /// The configured session history capacity limits the number retained.
    pub fn gradient_updates(&self) -> &[EvolutionGradientUpdate] {
        &self.gradient_updates
    }

    /// Check the recorded starts against the input, the seed range and the
    /// retained elite. Use [`EvolutionSession::resume`] to verify every saved
    /// spectrum against its calculator before resuming.
    pub fn validate_gradient_report(&self) -> Result<(), RmcError> {
        require(
            self.gradient_updates.len() <= self.session.history_capacity
                && ((!self.gradient_stalled && self.gradient_updates.is_empty())
                    || (self.completed > 0
                        && self.revisions.is_empty()
                        && self
                            .gradient
                            .as_ref()
                            .is_some_and(|report| report.outcome != GradientOutcome::AlreadyFit))),
            "unexpected evolutionary gradient history",
        )?;
        let mut previous = 0;
        let mut upper_bound = f64::INFINITY;
        for update in &self.gradient_updates {
            require(
                previous < update.generation
                    && update.generation <= self.completed
                    && update.steps <= CORRECTION_TRIALS
                    && update.score_before.is_finite()
                    && update.score_before <= upper_bound
                    && update
                        .trial_score
                        .is_none_or(|score| update.steps > 0 && score.is_finite()),
                "invalid evolutionary gradient update",
            )?;
            upper_bound = update
                .score_before
                .min(update.trial_score.unwrap_or(update.score_before));
            previous = update.generation;
        }
        if let Some(report) = &self.gradient {
            report.validate_inputs(&self.problem, &self.session)?;
            let batch = report
                .ensemble
                .as_deref()
                .ok_or_else(|| RmcError::Invalid("missing evolutionary gradient starts".into()))?;
            require(
                self.version == 2 && !self.population.is_empty() && report.refinement.is_none(),
                "invalid evolutionary gradient checkpoint",
            )?;
            if self.revisions.is_empty() {
                if self.completed == 0 {
                    // Match every retained score, including ties. Random
                    // mutations may have scored better than the gradient fits.
                    let mut scores: Vec<_> =
                        batch.statistics.fits.iter().map(|f| f.score).collect();
                    scores.sort_by(f64::total_cmp);
                    if scores.len() < self.settings.population {
                        scores.push(report.score_before);
                    }
                    let mut members = self.population.iter();
                    require(
                        scores
                            .iter()
                            .take(self.settings.population)
                            .all(|&score| members.any(|member| member.evaluation.score == score)),
                        "gradient scores differ from the starting population",
                    )?;
                } else {
                    let best_start = report.best_score();
                    require(
                        self.population[0].evaluation.score <= best_start.min(upper_bound),
                        "the retained elite is worse than a checked gradient fit",
                    )?;
                    require(
                        self.session.history_capacity == 0
                            || self.gradient_stalled
                                == self.gradient_updates.last().is_some_and(|update| {
                                    update.score_before == self.population[0].evaluation.score
                                }),
                        "inconsistent evolutionary gradient status",
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Borrow the identity of the calculator that scored the saved population.
    pub fn calculator_identity(&self) -> &str {
        &self.calculator
    }

    /// Borrow the original structures, measured spectra and fitting objectives.
    pub fn problem(&self) -> &EnsembleProblem {
        &self.problem
    }

    /// Borrow the constraints and move settings shared by all individuals.
    pub fn session_settings(&self) -> &SessionSettings {
        &self.session
    }

    /// Borrow the population search settings, including the generation limit.
    pub fn settings(&self) -> &EvolutionSettings {
        &self.settings
    }

    /// Borrow the first individual, which has the lowest score in a valid
    /// checkpoint. An invalid checkpoint with an empty population returns `None`.
    pub fn best(&self) -> Option<&EnsembleState> {
        self.population.first()
    }

    /// Return the number of completed generations.
    pub fn completed(&self) -> usize {
        self.completed
    }

    /// Return the number of local Metropolis attempts across all children.
    pub fn local_completed(&self) -> usize {
        self.local_completed
    }

    /// Borrow the retained generation diagnostics in chronological order.
    /// The session history capacity limits the number of retained generations.
    pub fn history(&self) -> &[EvolutionGeneration] {
        &self.history
    }
}

/// Tournament selection, atom-wise uniform crossover, elitism and bounded
/// mutation. A complete generation commits atomically; calculator errors leave
/// the previous population and RNG available for checkpointing and retry.
/// Since 0.2.10: independent children are sent through calculator batches, bounded
/// to 32 candidates and approximately one million χ samples per batch. Reduction
/// and random draws keep a fixed order regardless of calculator worker count.
/// Optional local refinement reuses the RMC kernel, collective/species proposals,
/// cooling and acceptance feedback. Its bounds stay anchored to the original
/// problem. Session stopping rules apply only to RmcSession; hybrid work is bounded
/// by generations and local_steps. This is a REXAFS policy, not EVAX reproduction.
pub struct EvolutionSession {
    checkpoint: EvolutionCheckpoint,
    prepared: PreparedEnsemble,
    // Transient tables come from the original reference. A cold resume
    // rebuilds them on demand without repeating the gradient starts.
    #[cfg(feature = "refeff-runner")]
    radial: Option<Box<RadialSearch>>,
}

struct GuidedChild {
    steps: usize,
    structures: Option<Vec<WeightedStructure>>,
}
fn validate(settings: &EvolutionSettings) -> Result<(), RmcError> {
    require(
        (2..=1024).contains(&settings.population)
            && settings.elite > 0
            && settings.elite < settings.population
            && settings.tournament > 0
            && settings.tournament <= 1024
            && settings.attempts_per_child > 0
            && settings.attempts_per_child <= 10000
            && settings.mutation_probability.is_finite()
            && (0. ..=1.).contains(&settings.mutation_probability)
            && settings.minimum_diversity.is_finite()
            && settings.minimum_diversity >= 0.
            && settings.hypermutation_factor.is_finite()
            && settings.hypermutation_factor >= 1.
            && settings.hypermutation_factor <= 1e6
            && settings.weight_distance_scale.is_finite()
            && settings.weight_distance_scale > 0.
            && settings.local_steps <= 1_000_000
            && settings
                .generations
                .checked_mul(settings.population - settings.elite)
                .and_then(|v| v.checked_mul(settings.local_steps))
                .is_some(),
        "invalid evolutionary settings",
    )
}
fn diversity(population: &[EnsembleState], movable: &[(usize, usize)], scale: f64) -> f64 {
    let mut sum = 0.;
    let mut count = 0.;
    for (i, a) in population.iter().enumerate() {
        for b in &population[..i] {
            let mut squares = 0.;
            for &(s, atom) in movable {
                for axis in 0..3 {
                    squares += (a.structures[s].configuration.atoms[atom].position[axis]
                        - b.structures[s].configuration.atoms[atom].position[axis])
                        .powi(2);
                }
            }
            for (x, y) in a.structures.iter().zip(&b.structures) {
                squares += ((x.weight - y.weight) * scale).powi(2);
            }
            sum += (squares / (movable.len() + a.structures.len()) as f64).sqrt();
            count += 1.;
        }
    }
    sum / count
}
fn tournament(population: &[EnsembleState], count: usize, rng: &mut ChaCha8Rng) -> usize {
    let mut best = rng.random_range(0..population.len());
    for _ in 1..count {
        let i = rng.random_range(0..population.len());
        if population[i].evaluation.score < population[best].evaluation.score {
            best = i;
        }
    }
    best
}
impl EvolutionSession {
    /// Borrow the validated input and its captured spectrum processing state
    /// (since 0.2.10). This does not clone the population or run any processing.
    pub fn problem(&self) -> &EnsembleProblem {
        &self.checkpoint.problem
    }
    /// Evaluate the input mixture and initialize the population with constrained
    /// independent mutations around it. Uses the session seed; no GUI or files.
    pub fn new<C: ExafsCalculator + ?Sized>(
        problem: &EnsembleProblem,
        session: &SessionSettings,
        settings: &EvolutionSettings,
        calculator: &mut C,
    ) -> Result<Self, RmcError> {
        require(
            session.energy_refinement.is_none(),
            "ΔE₀ refinement currently requires RmcSession",
        )?;
        validate(settings)?;
        let mut problem = problem.clone();
        normalize(&mut problem.structures)?;
        let prepared = prepare(&problem, session)?;
        require(
            session.constraints.allowed(
                &problem.structures,
                &problem.structures,
                &session.moves,
                None,
            )?,
            "initial evolution structures violate constraints",
        )?;
        let initial = evaluate_prepared(
            &problem,
            session,
            &prepared,
            problem.structures.clone(),
            None,
            calculator,
        )?;
        Self::populate(
            problem,
            session,
            settings,
            prepared,
            vec![initial],
            calculator,
        )
    }

    /// Seed a genetic or hybrid search with checked gradient fits in reXAFS 0.2.18.
    ///
    /// Use a fresh [`RmcSession`] and its original prepared calculator with a
    /// single unpolarized dataset, one structure and fixed ΔE₀. Begin with
    /// eight starts and a positive [`GradientSettings::jitter`] (0.015 Å per
    /// coordinate on the desktop). Set `shell` to `None` to omit optional
    /// distance statistics or pass the two shell limits in Å.
    ///
    /// Consecutive seeds begin at the session seed. All starts share radial
    /// tables and use the original displacement reference. Only improvements
    /// checked with every configured path and penalty enter the population.
    /// Keep the best up to its capacity, then fill any space with the input
    /// and ordinary mutations of it. Gradient trials consume no generations
    /// or local RMC moves. The returned session owns its data. Invalid inputs,
    /// cancellation or calculator errors leave the baseline unchanged.
    /// Use [Self::step_with_gradient] for continued gradient guidance.
    /// [Self::step] and [Self::run] only use gradients during initialization.
    /// See [the guide](https://github.com/Ameyanagi/rexafs/blob/dev/doc/rmc-gradient.md).
    #[cfg(feature = "refeff-runner")]
    pub fn new_with_gradient(
        baseline: &RmcSession,
        settings: &EvolutionSettings,
        gradient: &GradientSettings,
        count: usize,
        shell: Option<[f64; 2]>,
        calculator: &mut PreparedRefeffCalculator,
    ) -> Result<Self, RmcError> {
        validate(settings)?;
        let (problem, session, _, _) = baseline.audit_context();
        require(
            session.energy_refinement.is_none(),
            "gradient-seeded evolution requires a fixed energy shift",
        )?;
        let mut seeds =
            baseline.gradient_starts(gradient, calculator, count, shell, settings.population)?;
        if seeds.states.len() < settings.population {
            seeds.states.push(baseline.initial().clone());
        }
        let mut result = Self::populate(
            problem.clone(),
            session,
            settings,
            prepare(problem, session)?,
            seeds.states,
            calculator,
        )?;
        result.checkpoint.gradient = Some(seeds.report);
        result.radial = seeds.search;
        Ok(result)
    }

    fn populate<C: ExafsCalculator + ?Sized>(
        problem: EnsembleProblem,
        session: &SessionSettings,
        settings: &EvolutionSettings,
        prepared: PreparedEnsemble,
        mut population: Vec<EnsembleState>,
        calculator: &mut C,
    ) -> Result<Self, RmcError> {
        let mut result = Self {
            checkpoint: EvolutionCheckpoint {
                version: 2,
                calculator: calculator.identity(),
                problem,
                session: session.clone(),
                settings: settings.clone(),
                population: Vec::new(),
                rng: ChaCha8Rng::seed_from_u64(session.moves.seed),
                completed: 0,
                stagnation: 0,
                history: Vec::new(),
                local_completed: 0,
                adaptation: StepAdaptationState::default(),
                revisions: Vec::new(),
                gradient: None,
                gradient_updates: Vec::new(),
                gradient_stalled: false,
            },
            prepared,
            #[cfg(feature = "refeff-runner")]
            radial: None,
        };
        let mut rng = result.checkpoint.rng.clone();
        // When any slots are unfilled, the last member is the input.
        let initial = population.last().expect("at least one initial member");
        let proposals = (population.len()..settings.population)
            .map(|_| {
                result
                    .propose_child(
                        initial,
                        initial,
                        settings.hypermutation_factor,
                        false,
                        &mut rng,
                    )
                    .map(|(structures, _)| structures)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut evaluated = result
            .evaluate_children(&proposals, calculator)?
            .into_iter();
        let input = population.len() - 1;
        for proposal in proposals {
            population.push(if proposal.is_some() {
                evaluated.next().expect("evaluated proposal")
            } else {
                population[input].clone()
            });
        }
        population.sort_by(|a, b| a.evaluation.score.total_cmp(&b.evaluation.score));
        result.checkpoint.population = population;
        result.checkpoint.rng = rng;
        Ok(result)
    }
    fn propose_child(
        &self,
        a: &EnsembleState,
        b: &EnsembleState,
        scale: f64,
        single_site: bool,
        rng: &mut ChaCha8Rng,
    ) -> Result<(Option<Vec<WeightedStructure>>, bool), RmcError> {
        let cp = &self.checkpoint;
        for _ in 0..cp.settings.attempts_per_child {
            let mut structures = a.structures.clone();
            let mut rejected_position = false;
            let mut positions = self.prepared.movable.as_slice();
            let mut probability = cp.settings.mutation_probability;
            if single_site && !positions.is_empty() {
                // Keep the chance of *any* mutation but change at most one
                // uniformly selected site in this copy of an elite.
                probability = 1. - (1. - probability).powf(positions.len() as f64);
                let i = rng.random_range(0..positions.len());
                positions = &positions[i..=i];
            }
            for &(s, atom) in positions {
                let child = &mut structures[s].configuration.atoms[atom];
                if !single_site && rng.random::<bool>() {
                    child.position = b.structures[s].configuration.atoms[atom].position;
                }
                if rng.random::<f64>() < probability {
                    let inherited = child.position;
                    let step = cp
                        .session
                        .proposals
                        .elements
                        .iter()
                        .find(|p| p.element == child.atomic_number)
                        .map_or(cp.session.moves.step_size, |p| p.step_size);
                    for x in &mut child.position {
                        *x += step * scale * (2. * rng.random::<f64>() - 1.);
                    }
                    // Rejecting the entire crossover for a single out-of-range
                    // atom makes large populations of identical parents likely.
                    // Version 1 checkpoints keep the original proposal stream.
                    if cp.version >= 2
                        && !cp.session.constraints.allowed_position(
                            child,
                            &cp.problem.structures[s].configuration.atoms[atom],
                            &cp.session.moves,
                        )
                    {
                        child.position = inherited;
                        rejected_position = true;
                    }
                }
            }
            if cp.session.weight_move_probability > 0. {
                let t = rng.random::<f64>();
                for (s, other) in structures.iter_mut().zip(&b.structures) {
                    s.weight = (1. - t) * s.weight + t * other.weight;
                }
                if rng.random::<f64>() < cp.session.weight_move_probability {
                    let i = rng.random_range(0..structures.len());
                    let mut j = rng.random_range(0..structures.len() - 1);
                    if j >= i {
                        j += 1;
                    }
                    let d = cp.session.weight_step * scale * (2. * rng.random::<f64>() - 1.);
                    structures[i].weight += d;
                    structures[j].weight -= d;
                }
            }
            if structures.iter().any(|s| s.weight < 0.)
                || !cp.session.constraints.allowed(
                    &structures,
                    &cp.problem.structures,
                    &cp.session.moves,
                    None,
                )?
            {
                continue;
            }
            if structures == a.structures {
                if rejected_position {
                    continue;
                }
                return Ok((None, false));
            }
            return Ok((Some(structures), false));
        }
        Ok((None, true))
    }
    fn evaluate_children<C: ExafsCalculator + ?Sized>(
        &self,
        proposals: &[Option<Vec<WeightedStructure>>],
        calculator: &mut C,
    ) -> Result<Vec<EnsembleState>, RmcError> {
        evaluate_candidates(
            &self.checkpoint.problem,
            &self.checkpoint.session,
            &self.prepared,
            proposals.iter().filter_map(Clone::clone).collect(),
            calculator,
        )
    }
    /// Complete one ordinary generation, or return None after the configured limit.
    /// A gradient-seeded population uses the same crossover and mutation rules
    /// as any other population here. Choose `step_with_gradient` for further
    /// gradient trials with a prepared ReFEFF calculator.
    /// Population, best state and RNG remain unchanged on any calculator error.
    pub fn step<C: ExafsCalculator + ?Sized>(
        &mut self,
        calculator: &mut C,
    ) -> Result<Option<EvolutionGeneration>, RmcError> {
        self.advance(calculator, false, None)
    }

    /// In 0.2.18, try small mutations near the best members without another
    /// gradient search. One child uses ordinary tournament crossover. The
    /// others perturb at most one site per child at a quarter of the usual
    /// scale, cycling through the elites. This can preserve a good fit when
    /// recombining many atoms at once is disruptive. The cost is less
    /// exploration. The local RMC budget per child is unchanged.
    pub fn step_with_elite_mutations<C: ExafsCalculator + ?Sized>(
        &mut self,
        calculator: &mut C,
    ) -> Result<Option<EvolutionGeneration>, RmcError> {
        self.advance(calculator, true, None)
    }

    /// Continue a gradient-seeded genetic or hybrid fit in reXAFS 0.2.18.
    ///
    /// Reserve one child for up to 64 gradient trials from each new best
    /// member. Refresh higher-order scattering and the selected derivatives
    /// there. Keep the original displacement bounds.
    /// Score the guided child once, in the same batch as its siblings. Unlike
    /// standalone refinement, a generation has no extra half-step checks.
    /// Only a strictly lower full score admits the child.
    /// Otherwise keep a nonelite in that slot and use
    /// [Self::step_with_elite_mutations] until a better member appears.
    /// If space permits, one child uses ordinary
    /// tournament crossover. The rest perturb one site of successive elites
    /// at one quarter of the usual scale. All children receive their configured
    /// local Metropolis attempts. See the [algorithm and measured limits](https://github.com/Ameyanagi/rexafs/blob/dev/doc/rmc-gradient.md#start-a-genetic-search-with-gradient-fits).
    ///
    /// Call this once per generation, including after [Self::resume]. Radial
    /// tables are rebuilt once on a cold resume. Unseeded populations, skipped
    /// starts and populations switched to another calculator use [Self::step].
    /// Failure leaves the population and random stream unchanged.
    #[cfg(feature = "refeff-runner")]
    pub fn step_with_gradient(
        &mut self,
        calculator: &mut PreparedRefeffCalculator,
    ) -> Result<Option<EvolutionGeneration>, RmcError> {
        let cp = &self.checkpoint;
        let Some(report) = &cp.gradient else {
            return self.step(calculator);
        };
        if !cp.revisions.is_empty() || report.outcome == GradientOutcome::AlreadyFit {
            return self.step(calculator);
        }
        if cp.gradient_stalled {
            return self.step_with_elite_mutations(calculator);
        }
        require(
            cp.calculator == calculator.identity(),
            "evolution calculator identity mismatch",
        )?;
        if cp.completed >= cp.settings.generations {
            return Ok(None);
        }
        if self.radial.is_none() {
            let baseline = RmcSession::new(&cp.problem, &cp.session, calculator)?;
            // Only the derivatives at the current best member will be used.
            let deadline = calculator.gradient_deadline(&cp.problem);
            self.radial = baseline
                .prepare_gradient_until(&report.settings, calculator, deadline)?
                .search
                .map(Box::new);
        }
        let search = self.radial.as_ref().ok_or_else(|| {
            RmcError::Invalid("gradient reference no longer matches the saved search".into())
        })?;
        let correction = search.correction(
            &cp.problem,
            &cp.session,
            &self.prepared,
            &cp.population[0],
            calculator,
            &calculator.gradient_control(&cp.problem),
        )?;
        self.advance(
            calculator,
            true,
            Some(GuidedChild {
                steps: correction.steps,
                structures: correction.structures,
            }),
        )
    }

    fn advance<C: ExafsCalculator + ?Sized>(
        &mut self,
        calculator: &mut C,
        elite_mutations: bool,
        guided: Option<GuidedChild>,
    ) -> Result<Option<EvolutionGeneration>, RmcError> {
        let cp = &self.checkpoint;
        require(
            cp.calculator == calculator.identity(),
            "evolution calculator identity mismatch",
        )?;
        if cp.completed >= cp.settings.generations {
            return Ok(None);
        }
        let hypermutation = diversity(
            &cp.population,
            &self.prepared.movable,
            cp.settings.weight_distance_scale,
        ) < cp.settings.minimum_diversity
            || (cp.settings.stagnation_generations > 0
                && cp.stagnation >= cp.settings.stagnation_generations);
        let scale = if hypermutation {
            cp.settings.hypermutation_factor
        } else {
            1.
        };
        let mut rng = cp.rng.clone();
        let mut population = cp.population[..cp.settings.elite].to_vec();
        let mut fallbacks = 0;
        let mut proposals = Vec::new();
        let mut parents = Vec::new();
        let mut update = guided.map(|child| {
            parents.push(cp.settings.elite);
            proposals.push(child.structures);
            EvolutionGradientUpdate {
                generation: cp.completed + 1,
                steps: child.steps,
                score_before: cp.population[0].evaluation.score,
                trial_score: None,
            }
        });
        let children = cp.settings.population - cp.settings.elite;
        let first_slot = proposals.len();
        for slot in first_slot..children {
            let single_site = elite_mutations && slot + 1 < children;
            let (a, b, size) = if single_site {
                let elite = (slot - first_slot) % cp.settings.elite;
                (elite, elite, 0.25 * scale)
            } else {
                let a = tournament(&cp.population, cp.settings.tournament, &mut rng);
                let b = tournament(&cp.population, cp.settings.tournament, &mut rng);
                (a, b, scale)
            };
            let (proposal, fallback) = self.propose_child(
                &cp.population[a],
                &cp.population[b],
                size,
                single_site,
                &mut rng,
            )?;
            fallbacks += usize::from(fallback);
            if elite_mutations {
                // A rejected move or a crossover that just copies an elite
                // must not crowd out the next distinct member on sorting.
                parents.push(cp.settings.elite + slot);
                proposals
                    .push(proposal.filter(|child| {
                        !population.iter().any(|elite| elite.structures == *child)
                    }));
            } else {
                parents.push(a);
                proposals.push(proposal);
            }
        }
        let mut evaluated = self.evaluate_children(&proposals, calculator)?.into_iter();
        for (i, (proposal, parent)) in proposals.into_iter().zip(parents).enumerate() {
            let mut child = proposal.map(|_| evaluated.next().expect("evaluated proposal"));
            if let (0, Some(check), Some(candidate)) = (i, &mut update, &child) {
                let score = candidate.evaluation.score;
                check.trial_score = Some(score);
                if score >= check.score_before {
                    child = None;
                }
            }
            population.push(child.unwrap_or_else(|| cp.population[parent].clone()));
        }
        let mut local_completed = cp.local_completed;
        let mut adaptation = cp.adaptation.clone();
        let mut local_accepted = 0;
        let mut local_constraint_rejected = 0;
        for child in population.iter_mut().skip(cp.settings.elite) {
            let mut current = child.clone();
            for _ in 0..cp.settings.local_steps {
                let (record, accepted) = super::session::attempt_move(
                    &cp.problem,
                    &cp.session,
                    &self.prepared,
                    &current,
                    child.evaluation.score,
                    local_completed,
                    adaptation.scale,
                    &mut rng,
                    calculator,
                )?;
                adaptation.observe(cp.session.adaptation.as_ref(), &record);
                local_completed += 1;
                local_accepted += usize::from(record.accepted);
                local_constraint_rejected += usize::from(record.constraint_rejected);
                if let Some(state) = accepted {
                    current = state;
                    if current.evaluation.score < child.evaluation.score {
                        *child = current.clone();
                    }
                }
            }
        }
        population.sort_by(|a, b| a.evaluation.score.total_cmp(&b.evaluation.score));
        let record = EvolutionGeneration {
            generation: cp.completed + 1,
            best_score: population[0].evaluation.score,
            mean_score: Some(
                population
                    .iter()
                    .map(|s| s.evaluation.score / population.len() as f64)
                    .sum::<f64>()
                    .max(population[0].evaluation.score),
            ),
            diversity: diversity(
                &population,
                &self.prepared.movable,
                cp.settings.weight_distance_scale,
            ),
            hypermutation,
            constraint_fallbacks: fallbacks,
            local_attempts: local_completed - cp.local_completed,
            local_accepted,
            local_constraint_rejected,
            step_scale: adaptation.scale,
        };
        let cp = &mut self.checkpoint;
        cp.gradient_stalled = (update.is_some() || cp.gradient_stalled)
            && record.best_score == cp.population[0].evaluation.score;
        cp.stagnation = if record.best_score < cp.population[0].evaluation.score {
            0
        } else {
            cp.stagnation + 1
        };
        cp.local_completed = local_completed;
        cp.adaptation = adaptation;
        cp.population = population;
        cp.rng = rng;
        cp.completed += 1;
        if let Some(update) = update {
            super::session::push_bounded(
                &mut cp.gradient_updates,
                update,
                cp.session.history_capacity,
            );
        }
        super::session::push_bounded(&mut cp.history, record.clone(), cp.session.history_capacity);
        Ok(Some(record))
    }
    /// Run all remaining generations; retain this object to recover after an error.
    pub fn run<C: ExafsCalculator + ?Sized>(&mut self, calculator: &mut C) -> Result<(), RmcError> {
        while self.step(calculator)?.is_some() {}
        Ok(())
    }
    /// Best individual, preserved by elitism and sorted first.
    pub fn best(&self) -> &EnsembleState {
        &self.checkpoint.population[0]
    }
    /// All individuals, sorted by increasing objective.
    pub fn population(&self) -> &[EnsembleState] {
        &self.checkpoint.population
    }
    /// Recent generation records, bounded by the session history capacity.
    pub fn history(&self) -> &[EvolutionGeneration] {
        &self.checkpoint.history
    }
    /// Total local Metropolis attempts, used as the cooling-schedule index.
    pub fn local_completed(&self) -> usize {
        self.checkpoint.local_completed
    }
    /// Shared acceptance feedback over the population's local coordinate moves.
    pub fn adaptation(&self) -> &StepAdaptationState {
        &self.checkpoint.adaptation
    }
    /// Completed generation count.
    pub fn completed(&self) -> usize {
        self.checkpoint.completed
    }
    /// Since 0.2.12: extend or reduce the total generation limit without changing
    /// the population, RNG or scientific settings. The limit cannot precede
    /// completed generations; checked local-work arithmetic must remain valid.
    pub fn set_generation_limit(&mut self, total: usize) -> Result<(), RmcError> {
        require(
            total >= self.completed(),
            "generation limit cannot precede completed generations",
        )?;
        let mut settings = self.checkpoint.settings.clone();
        settings.generations = total;
        validate(&settings)?;
        self.checkpoint.settings = settings;
        Ok(())
    }

    /// Since 0.2.12: locally refine the best individual while preserving this
    /// population and its RNG. Uses the bounded coordinate-descent algorithm and
    /// Å/evaluation defaults documented by [`RmcSession::refine_best`]. The audit's
    /// `source_attempt` denotes a generation here. The callback can cancel at an
    /// evaluation boundary; the returned audit retains the best verified state.
    pub fn refine_best_with_progress<C, F>(
        &self,
        settings: &LocalRefinementSettings,
        calculator: &mut C,
        progress: F,
    ) -> Result<LocalRefinementResult, RmcError>
    where
        C: ExafsCalculator + ?Sized,
        F: FnMut(&LocalRefinementProgress) -> std::ops::ControlFlow<()>,
    {
        require(
            self.checkpoint.calculator == calculator.identity(),
            "local refinement calculator differs from the saved evolutionary model",
        )?;
        super::local_refinement::refine_local(
            &self.checkpoint.problem,
            &self.checkpoint.session,
            self.best(),
            self.completed(),
            settings,
            calculator,
            progress,
        )
    }
    /// Since 0.2.10: explicitly rescore every individual with a new calculator
    /// identity, then sort by the new objective. RNG, original displacement bounds,
    /// generation/local-attempt counts and feedback state remain unchanged. Clears
    /// the old score history and stagnation counter, records a revision boundary,
    /// and commits only after all calculations succeed. Retain the old checkpoint
    /// externally if its score trace is needed. This is an optimization stage change.
    pub fn rebase<C: ExafsCalculator + ?Sized>(
        &mut self,
        calculator: &mut C,
    ) -> Result<(), RmcError> {
        let cp = &self.checkpoint;
        let identity = calculator.identity();
        require(
            identity != cp.calculator,
            "rebasing requires a changed calculator identity",
        )?;
        let mut population = evaluate_candidates(
            &cp.problem,
            &cp.session,
            &self.prepared,
            cp.population.iter().map(|s| s.structures.clone()).collect(),
            calculator,
        )?;
        require(
            identity == calculator.identity(),
            "calculator identity changed while rebasing",
        )?;
        population.sort_by(|a, b| a.evaluation.score.total_cmp(&b.evaluation.score));
        let cp = &mut self.checkpoint;
        cp.revisions.push(CalculatorRevision {
            completed: cp.completed,
            previous: cp.calculator.clone(),
            next: identity.clone(),
        });
        cp.calculator = identity;
        cp.population = population;
        cp.history.clear();
        cp.gradient_updates.clear();
        cp.gradient_stalled = false;
        #[cfg(feature = "refeff-runner")]
        {
            self.radial = None;
        }
        cp.stagnation = 0;
        Ok(())
    }
    #[cfg(feature = "refeff-runner")]
    pub(super) fn audit_context(
        &self,
    ) -> (&EnsembleProblem, &SessionSettings, &PreparedEnsemble, &str) {
        (
            &self.checkpoint.problem,
            &self.checkpoint.session,
            &self.prepared,
            &self.checkpoint.calculator,
        )
    }
    /// Explicit calculator-stage boundaries retained in the checkpoint.
    pub fn revisions(&self) -> &[CalculatorRevision] {
        &self.checkpoint.revisions
    }
    /// Owned checkpoint with the complete population and random stream.
    pub fn checkpoint(&self) -> EvolutionCheckpoint {
        self.checkpoint.clone()
    }
    /// Atomically save the evolutionary checkpoint to JSON, replacing the target.
    pub fn save_checkpoint(&self, path: impl AsRef<std::path::Path>) -> Result<(), RmcError> {
        super::session::save_json_atomic(path.as_ref(), &self.checkpoint)
    }
    /// Resume after validating every individual's topology, constraints and exact
    /// calculated state. Backend identity, dependency build and settings must match.
    pub fn resume<C: ExafsCalculator + ?Sized>(
        checkpoint: EvolutionCheckpoint,
        calculator: &mut C,
    ) -> Result<Self, RmcError> {
        require(
            checkpoint.session.energy_refinement.is_none(),
            "ΔE₀ refinement currently requires RmcSession",
        )?;
        require(
            matches!(checkpoint.version, 1 | 2) && checkpoint.calculator == calculator.identity(),
            "evolution checkpoint version or calculator differs",
        )?;
        validate(&checkpoint.settings)?;
        checkpoint.validate_gradient_report()?;
        super::session::validate_revisions(
            &checkpoint.revisions,
            checkpoint.completed,
            &checkpoint.calculator,
        )?;
        checkpoint
            .adaptation
            .validate(checkpoint.session.adaptation.as_ref())?;
        require(
            Some(checkpoint.local_completed)
                == checkpoint
                    .completed
                    .checked_mul(checkpoint.settings.population - checkpoint.settings.elite)
                    .and_then(|v| v.checked_mul(checkpoint.settings.local_steps))
                && checkpoint.adaptation.attempts <= checkpoint.local_completed,
            "invalid hybrid checkpoint counters",
        )?;
        let prepared = prepare(&checkpoint.problem, &checkpoint.session)?;
        require(
            checkpoint.population.len() == checkpoint.settings.population
                && checkpoint.completed <= checkpoint.settings.generations
                && checkpoint.history.len() <= checkpoint.session.history_capacity,
            "invalid evolutionary checkpoint counters",
        )?;
        for state in &checkpoint.population {
            validate_state(state, &checkpoint.problem, &checkpoint.session)?;
            let computed = evaluate_prepared(
                &checkpoint.problem,
                &checkpoint.session,
                &prepared,
                state.structures.clone(),
                None,
                calculator,
            )?;
            require(
                state == &computed,
                "evolution checkpoint calculation differs from backend",
            )?;
        }
        require(
            checkpoint
                .population
                .windows(2)
                .all(|v| v[0].evaluation.score <= v[1].evaluation.score),
            "checkpoint population must be sorted",
        )?;
        Ok(Self {
            checkpoint,
            prepared,
            #[cfg(feature = "refeff-runner")]
            radial: None,
        })
    }
}
