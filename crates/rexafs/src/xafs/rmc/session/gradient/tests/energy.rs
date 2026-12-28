use super::*;

// A backend without the optional grid optimization. Delegate every
// calculation, including the final verification, to the same exact engine.
struct DirectUnion(PreparedRefeffCalculator);

impl ExafsCalculator for DirectUnion {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn identity(&self) -> String {
        self.0.identity()
    }

    fn calculate(
        &mut self,
        configuration: &Configuration,
        absorber: usize,
        edge: Edge,
        k: &[f64],
    ) -> Result<Vec<f64>, RmcError> {
        self.0.calculate(configuration, absorber, edge, k)
    }

    fn calculate_batch(
        &mut self,
        requests: &[CalculationRequest<'_>],
    ) -> Result<Vec<CalculatedSpectrum>, RmcError> {
        self.0.calculate_batch(requests)
    }
}

#[test]
fn compact_calibration_matches_the_union_and_preserves_full_verification() -> Result<(), RmcError> {
    let input = triangle(61.);
    let mut exact = calculator(vec![input.clone()], 5.2, 4)?;
    let mut direct = DirectUnion(calculator(vec![input.clone()], 5.2, 4)?);
    exact.monitor().set_cache_bytes(0);
    direct.0.monitor().set_cache_bytes(0);
    let mut data = observation(&mut exact, &input, "Cu triangle", 2.3)?;
    data.absorbers = vec![0, 1, 2];
    let q = data.theoretical_k()?;
    data.chi.fill(0.);
    for &site in &data.absorbers {
        let chi = exact.calculate(&input, site, data.edge, &q)?;
        for (value, model) in data.chi.iter_mut().zip(chi) {
            *value += data.s02 * model / 3.;
        }
    }
    data.delta_e0 = 0.;
    let scan = CalibrationSettings {
        delta_e0: (-30..=40).map(|i| i as f64 / 10.).collect(),
        s02_bounds: [0.6, 1.1],
    };
    let mut union = Vec::new();
    for &shift in &scan.delta_e0 {
        union.extend(engine::grid_at_shift(&data.k, shift)?);
    }
    union.sort_by(f64::total_cmp);
    union.dedup();
    let knots = exact.calibration_grid(&union).unwrap();
    assert!(knots.len() < union.len() / 10);
    assert_eq!(knots.first(), union.first());
    assert_eq!(knots.last(), union.last());
    assert_eq!(exact.calibration_grid(&q), None);
    let problem = EnsembleProblem::single(input, data.into());
    let reference = calibrate_dataset(&problem, 0, &scan, &mut direct)?;
    let optimized = calibrate_dataset(&problem, 0, &scan, &mut exact)?;
    assert_eq!(optimized.best.delta_e0, 2.3);
    assert_eq!(optimized.best.delta_e0, reference.best.delta_e0);
    assert_eq!(optimized.candidates.len(), scan.delta_e0.len());
    let close = |x: f64, y: f64| assert!((x - y).abs() <= 1e-12 * (1. + x.abs()), "{x} vs {y}");
    for (a, b) in reference.candidates.iter().zip(&optimized.candidates) {
        assert_eq!(a.delta_e0, b.delta_e0);
        close(a.s02, b.s02);
        close(a.score, b.score);
    }
    for (&x, &y) in reference.chi.iter().zip(&optimized.chi) {
        close(x, y);
    }

    let settings = SessionSettings {
        retain_paths: true,
        ..Default::default()
    }
    .with_energy_refinement(-3.0..=4.);
    let original = RmcSession::new(&problem, &settings, &mut direct)?;
    let compact = RmcSession::new(&problem, &settings, &mut exact)?;
    assert_eq!(original.current(), compact.current());
    assert!(!compact.current().paths.is_empty());

    // Three absorbers share one local scan. Compare the combined sampling
    // against separate geometry, scan and verification batches with paths.
    let mut trial = compact.current().structures.clone();
    for atom in &mut trial[0].configuration.atoms {
        for x in &mut atom.position {
            *x *= 1.008;
        }
    }
    let check = |s: &RmcSession, calc: &mut PreparedRefeffCalculator| {
        s.check_gradient_trial(
            &problem,
            calc,
            None,
            (s.current(), s.current().evaluation.score),
            trial.clone(),
            false,
        )
    };
    let mut separate = check(&compact, &mut exact)?;
    assert_ne!(separate.state.delta_e0, compact.current().delta_e0);
    separate.state.paths.clear();
    let without_paths = SessionSettings {
        retain_paths: false,
        ..settings
    };
    let shared = RmcSession::new(&problem, &without_paths, &mut exact)?;
    let requests = exact.stats().requests;
    let combined = check(&shared, &mut exact)?;
    assert_eq!(exact.stats().requests - requests, 6);
    assert_eq!(separate.state, combined.state);
    assert_eq!(separate.energy_updates, combined.energy_updates);
    let unsupported = CalibrationSettings {
        delta_e0: (-330..=-300).map(f64::from).collect(),
        ..scan.clone()
    };
    assert!(
        matches!(calibrate_dataset(&problem, 0, &unsupported, &mut exact),
        Err(RmcError::Invalid(s)) if s.contains("k grid"))
    );
    exact.cancellation_token().cancel();
    assert!(matches!(
        calibrate_dataset(&problem, 0, &scan, &mut exact),
        Err(RmcError::Calculator(_))
    ));
    Ok(())
}

// The measured spectrum comes from a 2.524 Å bond with a +2 eV shift.
// Neither starting parameter matches the target.
#[test]
fn energy_follows_the_accepted_geometry_and_resumes_with_the_original_rng(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut problem, mut settings, mut calc) = dimer()?;
    problem.datasets[0].exafs.delta_e0 = 0.;
    settings.energy_refinement = Some(EnergyRefinement {
        bounds: [-5., 5.],
        interval: 2,
        ..Default::default()
    });
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let before = session.checkpoint();
    let (tx, rx) = std::sync::mpsc::channel();
    calc.set_gradient_observer(Some(Box::new(move |state| {
        tx.send(state.clone()).unwrap();
    })));
    let report = session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, None, 32)?;
    calc.set_gradient_observer(None);
    let checks: Vec<_> = rx.try_iter().collect();
    assert_eq!(checks.first(), Some(before.current()));
    assert_eq!(checks.len(), report.energy_updates.len());
    assert_eq!(session.initial(), before.initial());
    assert_eq!(session.problem(), &problem);
    assert_eq!(report.score_before, before.current().evaluation.score);
    assert_eq!(report.best_score(), session.best().evaluation.score);
    assert!(report.best_score() < report.score_before);
    assert_ne!(before.current().delta_e0, before.initial().delta_e0);
    assert_ne!(before.current().delta_e0, session.best().delta_e0);
    assert_eq!(session.completed(), 0);
    assert_eq!(session.checkpoint().rng, before.rng);
    assert_eq!(session.trajectory()[0].delta_e0, session.best().delta_e0);
    assert_eq!(session.trajectory()[0].score, report.best_score());
    assert_eq!(
        session.trajectory()[0].structures,
        session.best().structures
    );
    let mut cold = calculator(vec![problem.structures[0].configuration.clone()], 3., 2)?;
    let mut fixed = settings.clone();
    fixed.energy_refinement = None;
    for (check, update) in checks.iter().zip(&report.energy_updates) {
        assert_eq!(check.delta_e0, update.after);
        assert_eq!(check.evaluation.score, update.score_after);
        assert!(update.score_after <= update.score_before);
        let mut candidate = problem.clone();
        candidate.structures = check.structures.clone();
        candidate.datasets[0].exafs.delta_e0 = update.after[0];
        let verified = evaluate_ensemble(&candidate, &fixed, &mut cold)?;
        assert_eq!(verified.evaluation, check.evaluation);
        assert_eq!(verified.component_chi, check.component_chi);
        assert_eq!(verified.paths, check.paths);
    }
    // Distance and energy are correlated. The 0.1 eV local grid may
    // stall before recovering the exact generating parameters.
    assert!((session.best().delta_e0[0] - 2.).abs() < 0.5);
    assert!(
        (session.best().structures[0].configuration.atoms[1].position[0] - 2.524).abs() < 0.003
    );
    let cp = session.checkpoint();
    cp.validate_gradient_report()?;
    let mut bad = cp.clone();
    bad.gradient.as_mut().unwrap().energy_updates[1].before[0] += 0.05;
    assert!(bad.validate_gradient_report().is_err());
    let mut bad = cp.clone();
    bad.gradient.as_mut().unwrap().energy_updates.pop();
    assert!(bad.validate_gradient_report().is_err());
    let mut bad = cp.clone();
    bad.trajectory[0].delta_e0[0] += 0.05;
    assert!(bad.validate_gradient_report().is_err());
    let mut bad = cp.clone();
    bad.best.delta_e0[0] += 0.05;
    bad.current = bad.best.clone();
    assert!(bad.validate_gradient_report().is_err());

    let saved = serde_json::to_vec(&cp)?;
    cold.clear_cache();
    let mut resumed = RmcSession::resume(serde_json::from_slice(&saved)?, &mut cold)?;
    session.run(&mut calc)?;
    resumed.run(&mut cold)?;
    assert_eq!(
        session
            .history()
            .iter()
            .map(|h| h.energy.is_some())
            .collect::<Vec<_>>(),
        [false, true, false, true]
    );
    assert_eq!(
        serde_json::to_vec(&session.checkpoint())?,
        serde_json::to_vec(&resumed.checkpoint())?
    );
    RmcSession::resume(resumed.checkpoint(), &mut cold)?;
    Ok(())
}

#[test]
fn unchanged_energy_keeps_the_full_geometry_check_without_repeating_it() -> Result<(), RmcError> {
    let (mut problem, settings, mut calc) = dimer()?;
    problem.datasets[0].exafs =
        observation(&mut calc, &problem.structures[0].configuration, "Cu", 2.)?;
    let mut settings = settings.with_energy_refinement(-3.0..=3.);
    settings.retain_paths = false;
    let session = RmcSession::new(&problem, &settings, &mut calc)?;
    let parent = session.current();
    let requests = calc.stats().requests;
    let checked = session.check_gradient_trial(
        &problem,
        &mut calc,
        None,
        (parent, parent.evaluation.score),
        parent.structures.clone(),
        false,
    )?;
    assert_eq!(&checked.state, parent);
    assert_eq!(checked.energy_updates.len(), 1);
    let update = &checked.energy_updates[0];
    assert_eq!(update.before, update.after);
    assert_eq!(update.score_before, update.score_after);
    // One absorber, one shared geometry check and no second evaluation.
    assert_eq!(calc.stats().requests - requests, 1);
    Ok(())
}

#[test]
fn only_calibration_needed_skips_all_derivatives() -> Result<(), RmcError> {
    let (mut problem, settings, mut calc) = dimer()?;
    problem.datasets[0].exafs =
        observation(&mut calc, &problem.structures[0].configuration, "Cu", 2.)?;
    problem.datasets[0].exafs.delta_e0 = 0.;
    let settings = settings.with_energy_refinement(-3.0..=3.);
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let requests = calc.stats().requests;
    let report =
        session.initialize_refined_gradient(&GradientSettings::default(), &mut calc, 3, None, 4)?;
    assert_eq!(report.outcome, GradientOutcome::AlreadyFit);
    assert_eq!(report.steps, 0);
    assert_eq!(report.score_before, 0.);
    assert_eq!(report.energy_updates.len(), 1);
    assert_eq!(session.best().delta_e0, [2.]);
    assert_eq!(calc.stats().requests, requests);
    RmcSession::resume(session.checkpoint(), &mut calc)?;
    Ok(())
}

#[test]
fn seeded_starts_share_the_calibration_and_rank_verified_shifts() -> Result<(), RmcError> {
    let (mut problem, settings, mut calc) = dimer()?;
    problem.datasets[0].exafs.delta_e0 = 0.;
    let settings = settings.with_energy_refinement(-5.0..=5.);
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    assert!(guided_search(&session, &mut calc).is_err());
    let gradient = GradientSettings::default();
    let mut prepared = session.prepare_gradient(&gradient, &mut calc)?;
    assert!(prepared
        .set_observation(&problem.datasets[0].exafs.chi)
        .is_err());
    let starts = (42..46)
        .map(|seed| prepared.fit(seed))
        .collect::<Result<Vec<_>, _>>()?;
    let expected = gradient_statistics(&problem, &starts, Some([2., 3.]))?;
    assert!(expected.accepted > 1);
    let best = starts
        .iter()
        .filter_map(|s| s.state.as_ref())
        .min_by(|a, b| a.evaluation.score.total_cmp(&b.evaluation.score))
        .unwrap();
    let report = session.initialize_gradient_ensemble(&gradient, &mut calc, 4, Some([2., 3.]))?;
    assert_eq!(session.best(), best);
    assert_eq!(report.ensemble.as_ref().unwrap().statistics, expected);
    for start in &starts {
        assert_eq!(start.report.energy_updates[0], report.energy_updates[0]);
        for shift in start.report.energy_updates.iter().skip(1) {
            assert_eq!(shift.before, report.energy_updates[0].after);
        }
    }
    RmcSession::resume(session.checkpoint(), &mut calc)?;
    Ok(())
}

// An energy-only change affects the sampling of pairs and of both
// directions of the triangle. Compare against the fixed-shift spectrum.
#[test]
fn calibrated_triangle_gradient_matches_full_score_differences() -> Result<(), RmcError> {
    let input = triangle(61.);
    let mut calc = calculator(vec![input.clone()], 4., 3)?;
    let mut data = observation(&mut calc, &triangle(62.), "Cu triangle", 3.5)?;
    data.delta_e0 = 0.;
    let mut problem = EnsembleProblem::single(input, data.into());
    let settings = SessionSettings::default().with_energy_refinement(-6.0..=6.);
    let session = RmcSession::new(&problem, &settings, &mut calc)?;
    let shift = session.current().delta_e0[0];
    assert_ne!(shift, 0.);
    let options = GradientSettings {
        radial_step: 0.0005,
        ..Default::default()
    };
    let plan = session
        .prepare_gradient(&options, &mut calc)?
        .search
        .unwrap();
    let (paths, gradient) = plan.derivative_at_input(&session, &calc)?;
    assert_eq!(paths, 2);
    problem.datasets[0].exafs.delta_e0 = shift;
    for (i, g) in gradient.iter().enumerate() {
        for (axis, &slope) in g[..2].iter().enumerate() {
            let mut score = |step: f64| -> Result<f64, RmcError> {
                let mut trial = problem.clone();
                trial.structures[0].configuration.atoms[i].position[axis] += step;
                Ok(
                    evaluate_ensemble(&trial, &SessionSettings::default(), &mut calc)?
                        .evaluation
                        .score,
                )
            };
            let h = 2e-5;
            let reference = (score(h)? - score(-h)?) / (2. * h);
            assert!(
                (reference - slope).abs() < 1e-6 + 1e-4 * reference.abs(),
                "atom {i}, axis {axis}, full {reference}, gradient {slope}"
            );
        }
    }
    Ok(())
}

#[test]
fn energy_retries_use_the_parent_shift_and_resume_the_winning_pair(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer_at(5.2, 4)?;
    // Keep the energy range narrow so the initial calibration cannot
    // absorb most of the 0.024 Å distance error before the first move.
    let mut settings = settings.with_energy_refinement(1.8..=2.2);
    // The restraint rejects both the 0.008 Å and 0.004 Å moves. Only
    // the last of the three checked geometries lowers the total score.
    settings.constraints.bonds.push(BondRestraint {
        structure: 0,
        atoms: [0, 1],
        bounds: None,
        target: 2.5015,
        strength: 1e10,
    });
    let gradient = GradientSettings {
        step_size: 0.008,
        ..short_gradient()
    };
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let parent = session.current().delta_e0.clone();
    let report = session.initialize_refined_gradient(&gradient, &mut calc, 1, Some([2., 3.]), 1)?;
    assert_eq!(report.rejected_scores.len(), 2);
    assert_eq!(report.outcome, GradientOutcome::Accepted);
    for (i, u) in report.energy_updates[1..=3].iter().enumerate() {
        assert_eq!(u.before, parent);
        assert_eq!(
            u.score_after,
            report
                .rejected_scores
                .get(i)
                .copied()
                .unwrap_or(report.trial_score.unwrap())
        );
    }
    let selected = &report.energy_updates[3];
    assert_eq!(
        report.ensemble.as_ref().unwrap().statistics.fits[0].delta_e0,
        Some(selected.after[0])
    );
    assert_eq!(session.best().delta_e0, selected.after);
    assert!(report.energy_updates.len() > 4);
    assert!(report.energy_updates[4..]
        .iter()
        .all(|u| u.before == selected.after));
    let saved = serde_json::to_vec(&session.checkpoint())?;
    let resumed = RmcSession::resume(serde_json::from_slice(&saved)?, &mut calc)?;
    assert_eq!(resumed.best(), session.best());
    assert_eq!(resumed.gradient_report(), Some(&report));
    Ok(())
}
