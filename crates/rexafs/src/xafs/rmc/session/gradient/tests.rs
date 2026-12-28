use super::*;
use crate::xafs::{fitting::FeffFitTransform, rmc::geometry::distance};

fn calculator(
    references: Vec<Configuration>,
    radius: f64,
    max_legs: u8,
) -> Result<PreparedRefeffCalculator, RmcError> {
    PreparedRefeffCalculator::new(
        RefeffOptions {
            cluster_radius: 4.,
            path_radius: radius,
            max_legs,
            path_criteria: [0.; 2],
            kmax: 12.,
            ..Default::default()
        },
        references,
        AccelerationSettings {
            catalogue: PathCatalogueSettings {
                radius,
                max_legs: max_legs.into(),
                displacement: 0.1,
                ..Default::default()
            },
            ..Default::default()
        },
    )
}

fn observation(
    calc: &mut PreparedRefeffCalculator,
    target: &Configuration,
    name: &str,
    delta_e0: f64,
) -> Result<ExafsDataset, RmcError> {
    let mut data = ExafsDataset {
        name: name.into(),
        absorbers: vec![0],
        edge: Edge::K,
        k: (0..=30).map(|i| 3. + 0.2 * i as f64).collect(),
        chi: Vec::new(),
        sigma: vec![0.5; 31],
        weight: 1.5,
        kweight: 2,
        s02: 0.78,
        delta_e0,
    };
    data.chi = calc.calculate(target, 0, data.edge, &data.theoretical_k()?)?;
    for value in &mut data.chi {
        *value *= data.s02;
    }
    Ok(data)
}

// Generate the target with the same pinned potentials, shifted grid and
// amplitude as the fit. Only the Cu–Cu distance changes, from 2.5 to 2.524 Å.
fn dimer() -> Result<(EnsembleProblem, SessionSettings, PreparedRefeffCalculator), RmcError> {
    let reference = Configuration {
        cell: None,
        atoms: [0., 2.5]
            .map(|x| Atom {
                atomic_number: 29,
                position: [x, 0., 0.],
            })
            .to_vec(),
    };
    let mut calc = calculator(vec![reference.clone()], 3., 2)?;
    let mut target = reference.clone();
    target.atoms[1].position[0] += 0.024;
    let data = observation(&mut calc, &target, "Cu dimer", 2.)?;
    let settings = SessionSettings {
        moves: RmcSettings {
            steps: 4,
            seed: 42,
            movable_atoms: vec![1],
            max_displacement: Some(0.04),
            step_size: 0.005,
            ..Default::default()
        },
        trajectory_stride: 1,
        retain_paths: true,
        ..Default::default()
    };
    Ok((
        EnsembleProblem::single(reference, data.into()),
        settings,
        calc,
    ))
}

#[test]
fn ensemble_commits_only_the_best_checked_start() -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let before = session.checkpoint();
    let shell = Some([2.1, 3.1]);
    let gradient = GradientSettings {
        jitter: 0.015,
        ..Default::default()
    };
    let mut search = session.prepare_gradient(&gradient, &mut calc)?;
    let starts = (42..50)
        .map(|seed| search.fit(seed))
        .collect::<Result<Vec<_>, _>>()?;
    let expected = gradient_statistics(&problem, &starts, shell)?;
    let (seed, best) = starts
        .iter()
        .filter_map(|s| Some((s.seed, s.state.as_ref()?)))
        .min_by(|a, b| a.1.evaluation.score.total_cmp(&b.1.evaluation.score))
        .unwrap();
    assert!(expected.accepted > 1);
    assert!(session
        .initialize_gradient_ensemble(&gradient, &mut calc, 0, shell)
        .is_err());
    assert!(session
        .initialize_gradient_ensemble(&gradient, &mut calc, 8, Some([4., 2.]))
        .is_err());
    assert_eq!(
        serde_json::to_vec(&session.checkpoint())?,
        serde_json::to_vec(&before)?
    );
    let report = session.initialize_gradient_ensemble(&gradient, &mut calc, 8, shell)?;
    let batch = report.ensemble.as_deref().unwrap();
    assert_eq!(batch.statistics, expected);
    assert_eq!(batch.selected_seed, Some(seed));
    assert_eq!(
        batch.total_steps,
        starts.iter().map(|s| s.report.steps).sum::<usize>()
    );
    assert_eq!(session.initial(), before.initial());
    assert_eq!(session.best(), best);
    assert_eq!(session.current(), best);
    assert_eq!(session.completed(), 0);
    assert_eq!(session.checkpoint().rng, before.rng);
    let saved = serde_json::to_vec(&session.checkpoint())?;
    let resumed = RmcSession::resume(serde_json::from_slice(&saved)?, &mut calc)?;
    assert_eq!(resumed.gradient_report(), Some(&report));
    for (path, field) in [
        ("/score/mean", serde_json::json!(123.0)),
        ("/rms_displacement/count", serde_json::json!(0)),
        ("/shell", serde_json::json!([3.1, 2.1])),
        ("/chi_std_dev/0", serde_json::json!(-0.1)),
        ("/fits/0/rms_displacement", serde_json::json!(-1.0)),
    ] {
        let mut data: serde_json::Value = serde_json::from_slice(&saved)?;
        let stats = &mut data["gradient"]["ensemble"]["statistics"];
        *stats.pointer_mut(path).unwrap() = field;
        let invalid: RmcCheckpoint = serde_json::from_value(data)?;
        assert!(invalid.validate_gradient_report().is_err(), "{path}");
    }
    let mut invalid = resumed.checkpoint();
    invalid
        .gradient
        .as_mut()
        .unwrap()
        .ensemble
        .as_mut()
        .unwrap()
        .selected_seed = Some(99);
    assert!(RmcSession::resume(invalid, &mut calc).is_err());
    Ok(())
}

#[test]
fn evolution_keeps_the_best_checked_starts_and_resumes_without_reseeding(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    let original = serde_json::to_vec(&baseline.checkpoint())?;
    let gradient = GradientSettings {
        jitter: 0.015,
        ..Default::default()
    };
    let evolution = EvolutionSettings {
        population: 2,
        elite: 1,
        generations: 3,
        local_steps: 2,
        ..Default::default()
    };
    let mut search = baseline.prepare_gradient(&gradient, &mut calc)?;
    let starts = (42..50)
        .map(|seed| search.fit(seed))
        .collect::<Result<Vec<_>, _>>()?;
    let mut checked: Vec<_> = starts.iter().filter_map(|s| s.state.clone()).collect();
    checked.sort_by(|a, b| a.evaluation.score.total_cmp(&b.evaluation.score));
    assert!(checked.len() > evolution.population);
    for (count, jitter) in [(0, 0.015), (2, 0.)] {
        assert!(EvolutionSession::new_with_gradient(
            &baseline,
            &evolution,
            &GradientSettings { jitter, ..gradient },
            count,
            None,
            &mut calc,
        )
        .is_err());
    }
    let mut run =
        EvolutionSession::new_with_gradient(&baseline, &evolution, &gradient, 8, None, &mut calc)?;
    assert_eq!(run.problem(), &problem);
    assert_eq!(run.population(), &checked[..2]);
    assert_eq!((run.completed(), run.local_completed()), (0, 0));
    assert_eq!(serde_json::to_vec(&baseline.checkpoint())?, original);
    let initial = run.checkpoint();
    let report = initial.gradient_report().unwrap();
    assert_eq!(
        report.ensemble.as_ref().unwrap().statistics,
        gradient_statistics(&problem, &starts, None)?
    );
    for (path, value) in [
        ("/version", serde_json::json!(1)),
        ("/gradient/ensemble/selected_seed", serde_json::json!(1234)),
        ("/gradient/trial_score", serde_json::json!(-1.0)),
    ] {
        let mut bad = serde_json::to_value(&initial)?;
        *bad.pointer_mut(path).unwrap() = value;
        assert!(
            EvolutionSession::resume(serde_json::from_value(bad)?, &mut calc).is_err(),
            "{path}"
        );
    }
    run.step(&mut calc)?;
    let saved = serde_json::to_vec(&run.checkpoint())?;
    let mut resumed = EvolutionSession::resume(serde_json::from_slice(&saved)?, &mut calc)?;
    run.run(&mut calc)?;
    resumed.run(&mut calc)?;
    assert_eq!(resumed.local_completed(), 6);
    assert_eq!(resumed.checkpoint().gradient_report(), Some(report));
    assert_eq!(
        serde_json::to_vec(&run.checkpoint())?,
        serde_json::to_vec(&resumed.checkpoint())?
    );
    Ok(())
}

// A small first step leaves a known distance error for the next pass.
fn short_gradient() -> GradientSettings {
    GradientSettings {
        max_steps: 1,
        step_size: 0.002,
        jitter: 0.,
        ..Default::default()
    }
}

fn guided_search(
    baseline: &RmcSession,
    calc: &mut PreparedRefeffCalculator,
) -> Result<EvolutionSession, RmcError> {
    let evolution = EvolutionSettings {
        population: 2,
        elite: 1,
        generations: 3,
        ..Default::default()
    };
    EvolutionSession::new_with_gradient(baseline, &evolution, &short_gradient(), 1, None, calc)
}

#[test]
fn refined_gradient_matches_guided_passes_and_resumes_cold(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let before = session.checkpoint();
    // One elite and one guided child leave no room for crossover or mutation.
    let mut control = guided_search(&session, &mut calc)?;
    let start = control.best().evaluation.score;
    control.step_with_gradient(&mut calc)?;
    let improved = control.best().evaluation.score;
    assert!(improved < start);
    control.step_with_gradient(&mut calc)?;
    assert_eq!(control.best().evaluation.score, improved);
    let expected = control.checkpoint();
    assert_eq!(expected.gradient_updates().len(), 2);

    let monitor = calc.monitor();
    let counts = monitor.snapshot().stats;
    let report = session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, None, 4)?;
    let progress = monitor.snapshot().stats;
    assert_eq!(progress.gradient_starts - counts.gradient_starts, 1);
    assert_eq!(progress.gradient_passes - counts.gradient_passes, 2);
    assert!(report.ensemble.is_none());
    assert_eq!(report.trial_score, Some(start));
    assert_eq!(report.best_score(), improved);
    let refinement = report.refinement.as_ref().unwrap();
    assert_eq!(refinement.pass_limit, 4);
    assert_eq!(refinement.passes.len(), 2);
    for (pass, update) in refinement.passes.iter().zip(expected.gradient_updates()) {
        assert_eq!(pass.score_before, update.score_before);
        assert_eq!(pass.steps, update.steps);
        assert_eq!(pass.trial_score, update.trial_score);
    }
    assert_eq!(session.problem(), &problem);
    assert_eq!(session.initial(), before.initial());
    assert_eq!(session.current(), control.best());
    assert_eq!(session.best(), control.best());
    assert_eq!(session.completed(), 0);
    assert!(session.history().is_empty());
    assert_eq!(session.diagnostics().attempts, 0);
    assert_eq!(session.diagnostics().improvement_anchor, improved);
    assert_eq!(session.adaptation(), &before.adaptation);
    assert_eq!(session.checkpoint().rng, before.rng);
    let [frame] = session.trajectory() else {
        panic!("expected just the refined starting frame");
    };
    assert_eq!((frame.step, frame.score), (0, improved));
    assert_eq!(frame.structures, session.best().structures);

    let saved = serde_json::to_vec(&session.checkpoint())?;
    let mut cold = calculator(vec![problem.structures[0].configuration.clone()], 3., 2)?;
    let mut resumed = RmcSession::resume(serde_json::from_slice(&saved)?, &mut cold)?;
    assert_eq!(resumed.gradient_report(), Some(&report));
    assert!(resumed
        .initialize_refined_gradient(&short_gradient(), &mut cold, 1, None, 1)
        .is_err());
    assert_eq!(serde_json::to_vec(&resumed.checkpoint())?, saved);
    session.run(&mut calc)?;
    resumed.run(&mut cold)?;
    assert_eq!(resumed.completed(), settings.moves.steps);
    assert_eq!(
        serde_json::to_vec(&session.checkpoint())?,
        serde_json::to_vec(&resumed.checkpoint())?
    );

    // Check the recorded links as well as the final score against step zero.
    let passes = &refinement.passes;
    for (path, value) in [
        ("/pass_limit", serde_json::json!(1)),
        ("/passes/0/steps", serde_json::json!(65)),
        (
            "/passes/0/score_before",
            serde_json::json!(report.score_before),
        ),
        ("/passes/1/score_before", serde_json::json!(start)),
        ("/passes/1/trial_score", serde_json::json!(improved - 1.)),
        // Removing or repeating the stall preserves the score but violates the stop rule.
        ("/passes", serde_json::json!(&passes[..1])),
        (
            "/passes",
            serde_json::json!([passes[0], passes[1], passes[1]]),
        ),
    ] {
        let mut data: serde_json::Value = serde_json::from_slice(&saved)?;
        *data["gradient"]["refinement"].pointer_mut(path).unwrap() = value;
        let bad: RmcCheckpoint = serde_json::from_value(data)?;
        assert!(bad.validate_gradient_report().is_err(), "{path}");
    }
    Ok(())
}

#[test]
fn refined_gradient_keeps_ensemble_statistics_before_refinement() -> Result<(), RmcError> {
    let (problem, settings, mut calc) = dimer()?;
    let mut quick = RmcSession::new(&problem, &settings, &mut calc)?;
    let mut refined = RmcSession::new(&problem, &settings, &mut calc)?;
    let gradient = GradientSettings {
        jitter: 0.015,
        ..Default::default()
    };
    let shell = Some([2.1, 3.1]);
    let original = quick.initialize_gradient_ensemble(&gradient, &mut calc, 8, shell)?;
    assert!(original.ensemble.as_ref().unwrap().statistics.accepted > 1);
    assert!(original.refinement.is_none());
    let mut report = refined.initialize_refined_gradient(&gradient, &mut calc, 8, shell, 2)?;
    assert_eq!(report.best_score(), refined.best().evaluation.score);
    let passes = report.refinement.take().unwrap().passes;
    assert_eq!(passes[0].score_before, quick.best().evaluation.score);
    assert_eq!(report, original);
    refined.checkpoint().validate_gradient_report()?;
    Ok(())
}

#[test]
fn refined_gradient_validates_and_retains_an_explicit_single_start_shell() -> Result<(), RmcError> {
    let (problem, settings, mut calc) = dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    assert!(matches!(
        session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, Some([3., 2.]), 1),
        Err(RmcError::Invalid(_))
    ));
    assert_eq!(calc.stats().gradient_starts, 0);
    let shell = Some([2., 3.]);
    let report = session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, shell, 1)?;
    let measurements = &report.ensemble.as_ref().unwrap().statistics;
    assert_eq!(measurements.shell, shell);
    assert_eq!(measurements.attempted, 1);
    assert_eq!(measurements.fits.len(), 1);
    assert_eq!(Some(measurements.fits[0].score), report.trial_score);
    session.checkpoint().validate_gradient_report()
}

#[test]
fn refined_gradient_accepts_negative_scores_and_stops_at_one_pass() -> Result<(), RmcError> {
    let (problem, settings, mut calc) = attractive_dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let report = session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, None, 1)?;
    let refinement = report.refinement.as_ref().unwrap();
    assert_eq!(refinement.passes.len(), 1);
    let pass = &refinement.passes[0];
    assert!(pass.score_before < 0.);
    assert!(pass.trial_score.unwrap() < pass.score_before);
    assert_eq!(pass.trial_score, Some(report.best_score()));
    let resumed = RmcSession::resume(session.checkpoint(), &mut calc)?;
    assert_eq!(resumed.best().evaluation.score, report.best_score());
    Ok(())
}

#[test]
fn refined_gradient_honors_the_target_before_and_after_the_start() -> Result<(), RmcError> {
    let (problem, mut settings, mut calc) = dimer()?;
    let gradient = short_gradient();
    let mut quick = RmcSession::new(&problem, &settings, &mut calc)?;
    let start = quick.initialize_gradient(&gradient, &mut calc)?;
    let trial = start.trial_score.unwrap();
    for (target, outcome, passes) in [
        (start.score_before, GradientOutcome::AlreadyFit, 0),
        (trial, GradientOutcome::Accepted, 0),
        (trial / 2., GradientOutcome::Accepted, 1),
    ] {
        settings.stopping.target_score = Some(target);
        let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
        let report = session.initialize_refined_gradient(&gradient, &mut calc, 1, None, 4)?;
        assert_eq!(report.outcome, outcome);
        assert_eq!(report.refinement.as_ref().unwrap().passes.len(), passes);
        assert!(report.best_score() <= target);
        assert_eq!(session.stop_reason(), Some(StopReason::TargetScore));
        session.checkpoint().validate_gradient_report()?;
    }
    Ok(())
}

#[test]
fn refined_gradient_never_commits_a_constraint_violation() -> Result<(), RmcError> {
    let (problem, mut settings, mut calc) = dimer()?;
    // The short initial trial can move by at most 0.004 Å. A subsequent
    // unconstrained pass would approach the synthetic target of 2.524 Å.
    for (maximum, accepted) in [(2.5, false), (2.51, true)] {
        settings.constraints.bonds = vec![BondRestraint {
            structure: 0,
            atoms: [0, 1],
            bounds: Some([2.49, maximum]),
            target: 2.5,
            strength: 0.,
        }];
        let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
        let requests = calc.stats().requests;
        let report =
            session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, None, 4)?;
        let passes = &report.refinement.as_ref().unwrap().passes;
        if accepted {
            assert_eq!(report.outcome, GradientOutcome::Accepted);
            assert_eq!(passes.len(), 1);
            assert_eq!(passes[0].trial_score, None);
            assert_eq!(report.trial_score, Some(report.best_score()));
        } else {
            assert_eq!(report.outcome, GradientOutcome::ConstraintRejected);
            assert!(passes.is_empty());
            assert_eq!(session.current(), session.initial());
        }
        assert_eq!(calc.stats().requests - requests, u64::from(accepted));
        assert_eq!(session.best().evaluation.score, report.best_score());
        session.checkpoint().validate_gradient_report()?;
    }
    Ok(())
}

#[test]
fn refined_gradient_rejects_a_better_spectrum_with_a_worse_full_score() -> Result<(), RmcError> {
    let (problem, mut settings, mut calc) = dimer()?;
    let gradient = short_gradient();
    let mut quick = RmcSession::new(&problem, &settings, &mut calc)?;
    quick.initialize_gradient(&gradient, &mut calc)?;
    // Restrain the distance reached by the first checked start. The radial
    // search still aims for 2.524 Å, but the full objective penalizes it.
    let atoms = &quick.best().structures[0].configuration.atoms;
    settings.constraints.bonds.push(BondRestraint {
        structure: 0,
        atoms: [0, 1],
        bounds: None,
        target: distance(atoms[0].position, atoms[1].position),
        strength: 1e6,
    });
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let report = session.initialize_refined_gradient(&gradient, &mut calc, 1, None, 4)?;
    let passes = &report.refinement.as_ref().unwrap().passes;
    assert_eq!(passes.len(), 1);
    assert!(passes[0].trial_score.unwrap() > passes[0].score_before);
    assert_eq!(report.trial_score, Some(report.best_score()));
    assert_eq!(session.current().structures, quick.best().structures);
    assert_eq!(session.best().evaluation.score, report.best_score());
    session.checkpoint().validate_gradient_report()?;
    Ok(())
}

#[test]
fn refined_gradient_rolls_back_invalid_requests_and_cancellation(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let original = serde_json::to_vec(&session.checkpoint())?;
    for (count, limit) in [(1, 0), (0, 1), (2, 1)] {
        // Multiple starts require positive jitter.
        assert!(matches!(
            session.initialize_refined_gradient(&short_gradient(), &mut calc, count, None, limit),
            Err(RmcError::Invalid(_))
        ));
        assert_eq!(serde_json::to_vec(&session.checkpoint())?, original);
    }
    calc.cancellation_token().cancel();
    assert!(matches!(
        session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, None, 2),
        Err(RmcError::Calculator(_))
    ));
    assert_eq!(serde_json::to_vec(&session.checkpoint())?, original);
    Ok(())
}

#[test]
fn refined_gradient_cancels_after_an_improving_pass_without_committing(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let before = serde_json::to_vec(&session.checkpoint())?;
    // The first correction on this dimer improves the score. Interrupt at
    // the boundary before the next one, independent of thread scheduling.
    calc.cancel_after_gradient_pass = true;
    assert!(matches!(
        session.initialize_refined_gradient(&short_gradient(), &mut calc, 1, None, 4),
        Err(RmcError::Calculator(_))
    ));
    assert_eq!(calc.stats().gradient_starts, 1);
    assert_eq!(calc.stats().gradient_passes, 1);
    assert_eq!(serde_json::to_vec(&session.checkpoint())?, before);
    Ok(())
}

#[test]
fn guided_search_rechecks_each_elite_and_rebuilds_the_same_model_on_resume(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, mut settings, mut calc) = dimer()?;
    settings.history_capacity = 2;
    let baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    let origin = &problem.structures[0].configuration.atoms;
    let mut run = guided_search(&baseline, &mut calc)?;
    let start = run.best().clone();
    assert!(start.evaluation.score < baseline.initial().evaluation.score);
    run.step_with_gradient(&mut calc)?;
    let improved = run.best().evaluation.score;
    assert!(improved < start.evaluation.score);
    assert_eq!(run.population()[1], start);
    assert_eq!(run.local_completed(), 0);
    let cp = run.checkpoint();
    let first = &cp.gradient_updates()[0];
    assert_eq!(first.generation, 1);
    assert!((1..=64).contains(&first.steps));
    assert_eq!(first.score_before, start.evaluation.score);
    assert_eq!(first.trial_score, Some(improved));
    let mut invalid = serde_json::to_value(&cp)?;
    invalid["gradient_updates"][0]["generation"] = 2.into();
    assert!(EvolutionSession::resume(serde_json::from_value(invalid)?, &mut calc).is_err());
    let mut cold = calculator(vec![problem.structures[0].configuration.clone()], 3., 2)?;
    let mut resumed = EvolutionSession::resume(
        serde_json::from_slice(&serde_json::to_vec(&cp)?)?,
        &mut cold,
    )?;
    for _ in 1..3 {
        run.step_with_gradient(&mut calc)?;
        resumed.step_with_gradient(&mut cold)?;
        assert_eq!(
            serde_json::to_vec(&run.checkpoint())?,
            serde_json::to_vec(&resumed.checkpoint())?
        );
        let atoms = &run.best().structures[0].configuration.atoms;
        assert_eq!(atoms[0], origin[0]);
        let d = std::array::from_fn::<_, 3, _>(|i| atoms[1].position[i] - origin[1].position[i]);
        assert!(d.iter().map(|x| x * x).sum::<f64>().sqrt() <= 0.04);
    }
    assert!(run.step_with_gradient(&mut calc)?.is_none());
    // The second update stalled. The third generation used crossover.
    let cp = run.checkpoint();
    assert_eq!(cp.gradient_updates().len(), 2);
    assert_eq!(cp.gradient_updates()[1].generation, 2);
    cp.validate_gradient_report()?;
    let mut invalid = serde_json::to_value(&cp)?;
    invalid["session"]["history_capacity"] = 1.into();
    let oversized: EvolutionCheckpoint = serde_json::from_value(invalid)?;
    assert!(oversized.validate_gradient_report().is_err());
    Ok(())
}

#[test]
fn guided_rejection_keeps_distinct_elites_and_does_not_retry_after_resume(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, mut settings, mut calc) = dimer()?;
    settings.constraints.bonds.push(BondRestraint {
        structure: 0,
        atoms: [0, 1],
        bounds: None,
        target: 2.5,
        strength: 1e6,
    });
    let evolution = EvolutionSettings {
        population: 4,
        elite: 2,
        mutation_probability: 1.,
        generations: 2,
        ..Default::default()
    };
    for capacity in [0, 1] {
        settings.history_capacity = capacity;
        let initial = RmcSession::new(&problem, &settings, &mut calc)?;
        let mut run = EvolutionSession::new_with_gradient(
            &initial,
            &evolution,
            &GradientSettings::default(),
            1,
            None,
            &mut calc,
        )?;
        run.step_with_gradient(&mut calc)?;
        let cp = run.checkpoint();
        assert_eq!(run.best(), initial.initial());
        assert_ne!(
            run.population()[0].structures,
            run.population()[1].structures
        );
        if capacity > 0 {
            let update = &cp.gradient_updates()[0];
            assert!(update.trial_score.unwrap() > update.score_before);
        }
        let mut cold = calculator(vec![problem.structures[0].configuration.clone()], 3., 2)?;
        let mut resumed = EvolutionSession::resume(
            serde_json::from_slice(&serde_json::to_vec(&cp)?)?,
            &mut cold,
        )?;
        run.step_with_elite_mutations(&mut calc)?;
        resumed.step_with_gradient(&mut cold)?;
        assert_eq!(
            resumed.checkpoint().gradient_updates(),
            cp.gradient_updates()
        );
        assert_eq!(
            serde_json::to_vec(&resumed.checkpoint())?,
            serde_json::to_vec(&run.checkpoint())?
        );
    }
    Ok(())
}

#[test]
fn guided_hybrid_preserves_elites_and_local_counts_on_cancellation(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    let evolution = EvolutionSettings {
        population: 8,
        elite: 2,
        local_steps: 1,
        generations: 2,
        ..Default::default()
    };
    let mut run = EvolutionSession::new_with_gradient(
        &baseline,
        &evolution,
        &GradientSettings::default(),
        8,
        None,
        &mut calc,
    )?;
    let first = run.best().clone();
    run.step_with_gradient(&mut calc)?;
    assert!(run.population().contains(&first));
    assert_eq!(run.local_completed(), 6);
    let saved = serde_json::to_vec(&run.checkpoint())?;
    calc.cancellation_token().cancel();
    assert!(run.step_with_gradient(&mut calc).is_err());
    assert_eq!(serde_json::to_vec(&run.checkpoint())?, saved);
    Ok(())
}

#[test]
fn one_checked_start_leaves_room_for_the_reference_and_mutations(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    let gradient = GradientSettings::default();
    let expected = baseline
        .prepare_gradient(&gradient, &mut calc)?
        .fit(42)?
        .state
        .unwrap();
    let evolution = EvolutionSettings {
        population: 4,
        elite: 1,
        generations: 1,
        mutation_probability: 1.,
        ..Default::default()
    };
    let mut run =
        EvolutionSession::new_with_gradient(&baseline, &evolution, &gradient, 1, None, &mut calc)?;
    assert_eq!(run.population().len(), 4);
    assert!(run.population().contains(&expected));
    assert!(run.population().contains(baseline.initial()));
    assert_eq!(
        run.population()
            .iter()
            .filter(|s| **s != expected && *s != baseline.initial())
            .count(),
        2
    );
    let initial = serde_json::to_vec(&run.checkpoint())?;
    let mut resumed = EvolutionSession::resume(serde_json::from_slice(&initial)?, &mut calc)?;
    assert_eq!(resumed.completed(), 0);
    assert_eq!(resumed.population(), run.population());
    run.run(&mut calc)?;
    resumed.run(&mut calc)?;
    assert_eq!(
        serde_json::to_vec(&run.checkpoint())?,
        serde_json::to_vec(&resumed.checkpoint())?
    );
    Ok(())
}

fn attractive_dimer(
) -> Result<(EnsembleProblem, SessionSettings, PreparedRefeffCalculator), RmcError> {
    let (problem, mut settings, calc) = dimer()?;
    settings.constraints.lennard_jones.push(LennardJones {
        elements: [29, 29],
        sigma: 2.25,
        epsilon: 10.,
        cutoff: 3.5,
    });
    Ok((problem, settings, calc))
}

#[test]
fn guided_search_resumes_with_negative_elite_and_trial_scores(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = attractive_dimer()?;
    let baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    let mut run = guided_search(&baseline, &mut calc)?;
    run.step_with_gradient(&mut calc)?;
    let cp = run.checkpoint();
    let update = &cp.gradient_updates()[0];
    assert!(update.score_before < 0.);
    assert!(update.trial_score.unwrap() < update.score_before);
    cp.validate_gradient_report()?;
    let bytes = serde_json::to_vec(&cp)?;
    let mut cold = calculator(vec![problem.structures[0].configuration.clone()], 3., 2)?;
    let mut resumed = EvolutionSession::resume(serde_json::from_slice(&bytes)?, &mut cold)?;
    assert_eq!(serde_json::to_vec(&resumed.checkpoint())?, bytes);
    run.step_with_gradient(&mut calc)?;
    resumed.step_with_gradient(&mut cold)?;
    assert_eq!(
        serde_json::to_vec(&run.checkpoint())?,
        serde_json::to_vec(&resumed.checkpoint())?
    );
    Ok(())
}

#[test]
fn signed_pair_energies_survive_statistics_and_continuation(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = attractive_dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let gradient = GradientSettings::default();
    let mut search = session.prepare_gradient(&gradient, &mut calc)?;
    let starts = [search.fit(42)?, search.fit(43)?];
    let expected = gradient_statistics(&problem, &starts, None)?;
    let report = session.initialize_gradient_ensemble(&gradient, &mut calc, 2, None)?;
    assert!(report.score_before < 0.);
    assert!(report.trial_score.unwrap() < report.score_before);
    assert_eq!(report.ensemble.unwrap().statistics, expected);
    let checkpoint = session.checkpoint();
    checkpoint.validate_gradient_report()?;
    let bytes = serde_json::to_vec(&checkpoint)?;
    let mut resumed = RmcSession::resume(serde_json::from_slice(&bytes)?, &mut calc)?;
    assert!(resumed.step(&mut calc)?.is_some());
    Ok(())
}

#[test]
fn ensemble_at_target_retains_reference_and_reports_all_skips() -> Result<(), RmcError> {
    let (problem, mut settings, mut calc) = dimer()?;
    settings.stopping.target_score = Some(1e8);
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let report =
        session.initialize_gradient_ensemble(&GradientSettings::default(), &mut calc, 8, None)?;
    let batch = report.ensemble.as_deref().unwrap();
    assert_eq!(batch.selected_seed, None);
    assert_eq!(batch.statistics.attempted, 8);
    assert_eq!(batch.statistics.skipped, 8);
    assert_eq!(batch.total_steps, 0);
    assert_eq!(session.best(), session.initial());
    RmcSession::resume(session.checkpoint(), &mut calc)?;
    Ok(())
}

#[test]
fn changing_observations_matches_independent_sessions() -> Result<(), Box<dyn std::error::Error>> {
    let (mut problem, settings, mut calc) = dimer()?;
    let gradient = GradientSettings::default();
    let original = problem.datasets[0].exafs.chi.clone();
    let first = RmcSession::new(&problem, &settings, &mut calc)?;
    let solved = first.initial().evaluation.datasets[0].chi.clone();
    let mut noisy = original.clone();
    noisy[3] += 0.0001;
    let observations = [&solved, &original, &noisy, &solved, &original];
    let mut expected = Vec::new();
    for chi in observations {
        problem.datasets[0].exafs.chi.clone_from(chi);
        let fresh = RmcSession::new(&problem, &settings, &mut calc)?;
        let mut trial = fresh.prepare_gradient(&gradient, &mut calc)?;
        expected.push((
            fresh.initial().evaluation.score,
            trial.fit(17)?,
            trial.fit(23)?,
        ));
    }
    assert_eq!(expected[0].1.report.outcome, GradientOutcome::AlreadyFit);
    assert_eq!(expected[1].1.report.outcome, GradientOutcome::Accepted);
    // Exercise both immediate preparation and a reference with no residual.
    problem.datasets[0].exafs.chi.clone_from(&solved);
    let perfect = RmcSession::new(&problem, &settings, &mut calc)?;
    for session in [&first, &perfect] {
        let checkpoint = serde_json::to_vec(&session.checkpoint())?;
        let mut search = session.prepare_gradient(&gradient, &mut calc)?;
        for (chi, (score, a, b)) in observations.into_iter().zip(&expected) {
            assert_eq!(search.set_observation(chi)?, *score);
            assert_eq!(search.fit(17)?, *a);
            assert!(search.set_observation(&chi[1..]).is_err());
            assert!(search.set_observation(&vec![f64::NAN; chi.len()]).is_err());
            assert_eq!(search.fit(23)?, *b);
        }
        assert_eq!(serde_json::to_vec(&session.checkpoint())?, checkpoint);
    }
    Ok(())
}

#[test]
fn gradient_start_preserves_reference_and_rng() -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let before = session.checkpoint();
    let requests = calc.stats().requests;
    let report = session.initialize_gradient(&GradientSettings::default(), &mut calc)?;
    assert_eq!(report.outcome, GradientOutcome::Accepted);
    assert_eq!(calc.stats().requests, requests + 1);
    assert_eq!((report.pairs, report.tables), (1, 1));
    assert!(report.accepted_steps > 0 && report.steps <= report.settings.max_steps);
    let score = session.best().evaluation.score;
    assert_eq!(report.trial_score, Some(score));
    assert!(score < report.score_before);
    assert_eq!(session.initial(), before.initial());
    assert_eq!(session.problem(), &problem);
    assert_eq!(session.current(), session.best());
    let atoms = &session.current().structures[0].configuration.atoms;
    let original = &problem.structures[0].configuration.atoms;
    assert_eq!(atoms[0], original[0]);
    assert!(distance(atoms[1].position, original[1].position) <= 0.04);
    assert!((distance(atoms[0].position, atoms[1].position) - 2.524).abs() < 0.001);
    assert_eq!(session.completed(), 0);
    assert!(session.history().is_empty());
    assert_eq!(session.adaptation(), &before.adaptation);
    assert_eq!(session.diagnostics().attempts, 0);
    assert_eq!(session.diagnostics().improvement_anchor, score);
    assert_eq!(session.checkpoint().rng, before.rng);
    assert_eq!(session.trajectory().len(), 1);
    let frame = &session.trajectory()[0];
    assert_eq!((frame.step, frame.score), (0, score));
    assert_eq!(frame.structures, session.current().structures);

    // Resume recomputes the full states, including retained paths, before any draw.
    let saved = serde_json::to_vec(&session.checkpoint())?;
    let mut resumed = RmcSession::resume(serde_json::from_slice(&saved)?, &mut calc)?;
    assert_eq!(resumed.gradient_report(), Some(&report));
    assert!(resumed
        .initialize_gradient(&report.settings, &mut calc)
        .is_err());
    assert_eq!(serde_json::to_vec(&resumed.checkpoint())?, saved);
    session.run(&mut calc)?;
    resumed.run(&mut calc)?;
    assert_eq!(session.completed(), settings.moves.steps);
    assert_eq!(
        serde_json::to_value(session.checkpoint())?,
        serde_json::to_value(resumed.checkpoint())?
    );
    Ok(())
}

#[test]
fn independent_starts_share_tables_and_replay_the_single_fit(
) -> Result<(), Box<dyn std::error::Error>> {
    let (problem, settings, mut calc) = dimer()?;
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let before = session.checkpoint();
    let seed = settings.moves.seed;
    let options = GradientSettings::default();
    let mut search = session.prepare_gradient(&options, &mut calc)?;
    let mut trace = Vec::new();
    let first = search.fit_with_progress(seed, |p| {
        trace.push((
            p.steps,
            p.accepted_steps,
            p.proxy_loss,
            p.positions.to_vec(),
        ));
    })?;
    assert!(first.state.is_some());
    assert_eq!(trace.len(), first.report.steps);
    assert_eq!(trace.last().unwrap().1, first.report.accepted_steps);
    assert_eq!(Some(trace.last().unwrap().2), first.report.proxy_loss);
    for pair in trace.windows(2) {
        assert_eq!(pair[1].0, pair[0].0 + 1);
        assert!(pair[1].2 <= pair[0].2);
    }
    let second = search.fit_with_progress(seed + 1, |p| {
        if p.steps == 1 {
            assert_ne!(p.positions, trace[0].3);
        }
    })?;
    assert_eq!(second.seed, seed + 1);
    assert_eq!(first, search.fit(seed)?);
    assert_eq!(
        serde_json::to_vec(&session.checkpoint())?,
        serde_json::to_vec(&before)?
    );
    assert_eq!(
        session.initialize_gradient(&options, &mut calc)?,
        first.report
    );
    assert_eq!(session.best(), first.state.as_ref().unwrap());
    Ok(())
}

#[test]
fn deadline_and_cancellation_apply_to_cached_spectra_and_reused_searches() -> Result<(), RmcError> {
    let (problem, settings, mut calc) = dimer()?;
    let session = RmcSession::new(&problem, &settings, &mut calc)?;
    let initial = session.initial().clone();
    let data = &problem.datasets[0];
    let request = CalculationRequest {
        configuration: &problem.structures[0].configuration,
        structure: 0,
        absorber: 0,
        edge: data.exafs.edge,
        k: &session.prepared.grids[0],
        options: None,
        paths: true,
    };
    let now = std::time::Instant::now();
    assert!(matches!(
        calc.calculate_batch_until(&[request], Some(now)),
        Err(RmcError::Calculator(s)) if s.contains("timed out")
    ));
    assert_eq!(calc.calculate_batch(&[request])?.len(), 1);
    let token = calc.cancellation_token();
    let mut prepared = session.prepare_gradient(&GradientSettings::default(), &mut calc)?;
    assert!(matches!(
        prepared.fit_until(42, now, |_| panic!("past deadline")),
        Err(RmcError::Calculator(_))
    ));
    assert!(matches!(
        prepared.fit_with_progress(42, |_| token.cancel()),
        Err(RmcError::Calculator(_))
    ));
    assert!(token.is_cancelled());
    assert!(prepared.fit(43).is_err());
    assert_eq!(session.best(), &initial);
    assert_eq!(session.completed(), 0);
    assert!(session.gradient_report().is_none());
    Ok(())
}

#[test]
fn phase_specific_sites_and_fixed_coordinates_survive_joint_refinement() -> Result<(), RmcError> {
    let (mut problem, settings, _) = dimer()?;
    let mut second = problem.structures[0].clone();
    second.configuration.atoms[1].position[0] = 2.68;
    second.movable_atoms = Some(vec![]);
    second.weight = 0.35;
    problem.structures[0].weight = 0.65;
    problem.structures.push(second.clone());
    problem.datasets[0].absorbers_by_structure = vec![vec![0], vec![1]];
    problem.datasets[0].exafs.absorbers.clear();
    let references = problem
        .structures
        .iter()
        .map(|s| s.configuration.clone())
        .collect();
    let mut calc = calculator(references, 3., 2)?;
    let mut truth = problem.clone();
    truth.structures[0].configuration.atoms[1].position[0] += 0.024;
    let target = evaluate_ensemble(&truth, &settings, &mut calc)?;
    problem.datasets[0]
        .exafs
        .chi
        .clone_from(&target.evaluation.datasets[0].chi);
    let session = RmcSession::new(&problem, &settings, &mut calc)?;
    let mut search = session.prepare_gradient(&GradientSettings::default(), &mut calc)?;
    let first = search.fit(17)?;
    assert_eq!(first, search.fit(17)?);
    assert_eq!(first.report.pairs, 1);
    let candidate = first.state.unwrap();
    assert_eq!(candidate.structures[1], second);
    assert!(candidate.evaluation.score < session.initial().evaluation.score * 1e-4);
    let refit = fit_phase_fractions(&problem, &candidate)?;
    assert!((refit.fractions[0] - 0.65).abs() < 0.001);
    assert!(refit.evaluation.score <= candidate.evaluation.score + 1e-15);
    Ok(())
}

#[test]
fn sparse_table_budget_is_checked_before_sampling() -> Result<(), Box<dyn std::error::Error>> {
    let (mut problem, settings, mut calc) = dimer()?;
    let mut short = problem.datasets[0].clone();
    short.exafs.name = "short k range".into();
    short.exafs.k.truncate(13);
    short.exafs.chi.truncate(13);
    short.exafs.sigma.truncate(13);
    problem.datasets.push(short);
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let before = serde_json::to_vec(&session.checkpoint())?;

    // The 0.08 Å span needs three intervals, hence four samples per table.
    // Each row holds just its own k range and one Vec header.
    let enough = GradientSettings {
        radial_step: 0.03,
        max_table_bytes: 4 * (2 * size_of::<Vec<f64>>() + (31 + 13) * size_of::<f64>()),
        ..Default::default()
    };
    let insufficient = GradientSettings {
        max_table_bytes: enough.max_table_bytes - 1,
        ..enough
    };
    let error = session
        .initialize_gradient(&insufficient, &mut calc)
        .unwrap_err();
    assert!(matches!(error, RmcError::Invalid(ref message) if message.contains("max_table_bytes")));
    assert_eq!(serde_json::to_vec(&session.checkpoint())?, before);

    // A shortened theory grid makes the first sampled row fail projection.
    // The second table's budget must be checked before reaching that row.
    let last = session.prepared.grids[0].pop().unwrap();
    let early = session
        .initialize_gradient(&insufficient, &mut calc)
        .unwrap_err();
    assert_eq!(early.to_string(), error.to_string());
    let sampled = session.initialize_gradient(&enough, &mut calc).unwrap_err();
    assert!(
        matches!(sampled, RmcError::Invalid(message) if message.contains("gradient projection"))
    );
    session.prepared.grids[0].push(last);
    assert_eq!(serde_json::to_vec(&session.checkpoint())?, before);

    let report = session.initialize_gradient(&enough, &mut calc)?;
    assert_eq!((report.tables, report.radial_samples), (2, 8));
    assert_eq!(report.outcome, GradientOutcome::Accepted);
    Ok(())
}

#[test]
fn rejected_or_skipped_starts_preserve_state() -> Result<(), Box<dyn std::error::Error>> {
    let (mut problem, mut settings, mut calc) = dimer()?;
    let gradient = GradientSettings::default();
    // The same descent is blocked first by a hard bond range, then by the
    // harmonic penalty in the full objective. Only the latter needs scattering.
    for (bounds, expected) in [
        (Some([2.499, 2.501]), GradientOutcome::ConstraintRejected),
        (None, GradientOutcome::NoImprovement),
    ] {
        settings.constraints.bonds = vec![BondRestraint {
            structure: 0,
            atoms: [0, 1],
            bounds,
            target: 2.5,
            strength: 1e6,
        }];
        let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
        let before = session.checkpoint();
        let requests = calc.stats().requests;
        let report = session.initialize_gradient(&gradient, &mut calc)?;
        assert_eq!(report.outcome, expected);
        assert_eq!(report.trial_score.is_some(), bounds.is_none());
        assert_eq!(
            calc.stats().requests - requests,
            u64::from(bounds.is_none())
        );
        assert_eq!(session.current(), before.initial());
        assert_eq!(session.best(), before.initial());
        assert_eq!(session.trajectory(), before.trajectory);
        assert_eq!(session.diagnostics(), &before.diagnostics);
    }

    settings.constraints.bonds.clear();
    let mut cancelled = RmcSession::new(&problem, &settings, &mut calc)?;
    problem.datasets[0]
        .exafs
        .chi
        .clone_from(&cancelled.initial().evaluation.datasets[0].chi);
    let mut fitted = RmcSession::new(&problem, &settings, &mut calc)?;
    let requests = calc.stats().requests;
    let report = fitted.initialize_gradient(&gradient, &mut calc)?;
    assert_eq!(report.outcome, GradientOutcome::AlreadyFit);
    assert_eq!((report.steps, report.radial_samples), (0, 0));
    assert_eq!(calc.stats().requests, requests);

    let before = serde_json::to_value(cancelled.checkpoint())?;
    calc.cancellation_token().cancel();
    assert!(matches!(
        cancelled.initialize_gradient(&gradient, &mut calc),
        Err(RmcError::Calculator(_))
    ));
    assert_eq!(serde_json::to_value(cancelled.checkpoint())?, before);
    Ok(())
}

fn skew_cell() -> (Configuration, SessionSettings) {
    // The first lattice vector gives the absorber two self-images and two
    // equidistant images of site 1 in the next layer. Site 2 can move in RMC
    // but cannot enter any path within the displacement envelope.
    let reference = Configuration {
        cell: Some([[2.4, 0.5, 0.], [0., 8., 0.], [0., 0., 14.]]),
        atoms: [[0.; 3], [1.2, 0.25, 2.1], [0., 0., 7.]]
            .map(|position| Atom {
                atomic_number: 29,
                position,
            })
            .to_vec(),
    };
    let settings = SessionSettings {
        moves: RmcSettings {
            movable_atoms: vec![0, 2],
            max_displacement: Some(0.04),
            seed: 42,
            ..Default::default()
        },
        retain_paths: true,
        ..Default::default()
    };
    (reference, settings)
}

#[test]
fn refined_gradient_refreshes_the_full_residual_at_the_displaced_structure() -> Result<(), RmcError>
{
    let (reference, settings) = skew_cell();
    let mut calc = calculator(vec![reference.clone()], 3.8, 3)?;
    let mut target = reference.clone();
    target.atoms[0].position[2] += 0.024;
    let data = observation(&mut calc, &target, "Cu K", 2.)?;
    let mut problem = EnsembleProblem::single(reference, data.into());
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let gradient = short_gradient();
    let search = session
        .prepare_gradient(&gradient, &mut calc)?
        .search
        .unwrap();
    let report = session.initialize_refined_gradient(&gradient, &mut calc, 1, None, 4)?;
    assert_eq!(report.outcome, GradientOutcome::Accepted);
    let first = &report.refinement.as_ref().unwrap().passes[0];
    assert!(first
        .trial_score
        .is_some_and(|score| score < first.score_before));
    problem.structures.clone_from(&session.best().structures);
    let checked = evaluate_ensemble(&problem, &settings, &mut calc.exact_reference()?)?;
    assert_eq!(session.best(), &checked);
    assert!(checked.paths[0].paths.iter().any(|p| p.legs == 3));

    // Supply the exact spectrum of a different, intermediate geometry as
    // the measurement. The residual there vanishes, even though the tables
    // were prepared for the original target and three-leg paths have moved.
    let mut displaced = session.problem().clone();
    displaced.structures[0].configuration.atoms[0].position[2] += 0.008;
    let elite = evaluate_ensemble(&displaced, &settings, &mut calc.exact_reference()?)?;
    let control = calc.gradient_control(session.problem());
    let propose = |input| {
        search.correction(
            input,
            &settings,
            &session.prepared,
            &elite,
            gradient.step_size,
            &control,
        )
    };
    assert!(propose(session.problem())?.1.is_some());
    let mut matched = session.problem().clone();
    matched.datasets[0]
        .exafs
        .chi
        .clone_from(&elite.evaluation.datasets[0].chi);
    assert!(propose(&matched)?.1.is_none());
    Ok(())
}

#[test]
fn guided_search_keeps_a_displaced_isolated_site_at_the_elite_position(
) -> Result<(), Box<dyn std::error::Error>> {
    let (reference, settings) = skew_cell();
    let mut calc = calculator(vec![reference.clone()], 3.8, 3)?;
    let mut target = reference.clone();
    target.atoms[0].position[2] += 0.024;
    let data = observation(&mut calc, &target, "Cu K", 2.)?;
    let problem = EnsembleProblem::single(reference, data.into());
    let baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    let mut control = guided_search(&baseline, &mut calc)?;
    // Simulate a legal 0.02 Å mutation outside the path catalogue. Resume
    // independently verifies that the elite's complete spectrum is unchanged.
    let mut elite = control.best().clone();
    elite.structures[0].configuration.atoms[2].position[0] = 0.02;
    let mut saved = serde_json::to_value(control.checkpoint())?;
    saved["population"][0] = serde_json::to_value(elite)?;
    let mut shifted = EvolutionSession::resume(serde_json::from_value(saved)?, &mut calc)?;
    control.step_with_gradient(&mut calc)?;
    shifted.step_with_gradient(&mut calc)?;
    let expected = control.checkpoint();
    assert!(expected.gradient_updates()[0].trial_score.is_some());
    assert_eq!(
        shifted.checkpoint().gradient_updates(),
        expected.gradient_updates()
    );
    let atoms = &shifted.best().structures[0].configuration.atoms;
    assert_eq!(
        atoms[0],
        control.best().structures[0].configuration.atoms[0]
    );
    assert_eq!(atoms[2].position, [0.02, 0., 7.]);
    Ok(())
}

#[test]
fn skew_cell_gradient_checks_all_paths_and_leaves_isolated_sites_still() -> Result<(), RmcError> {
    let (reference, settings) = skew_cell();
    let mut calc = calculator(vec![reference.clone()], 3.8, 3)?;
    // Opposite targets let the same seeded jitter help in one direction.
    // Check the jitter independently of any subsequent line search.
    let jitter_only = GradientSettings {
        max_steps: 1,
        jitter: 0.003,
        ..Default::default()
    };
    let mut kept_jitter = false;
    for shift in [-0.024, 0.024] {
        let mut target = reference.clone();
        target.atoms[0].position[2] += shift;
        let k = observation(&mut calc, &target, "Cu K", 2.)?;
        let mut r = RmcDataset::from(observation(&mut calc, &target, "Cu R", -1.)?);
        r.objective = Objective::R(FeffFitTransform {
            kmin: 3.5,
            kmax: 8.5,
            dk: 1.,
            kstep: Some(0.05),
            rmin: 1.,
            rmax: 3.5,
            nfft: 1024,
            ..Default::default()
        });
        let mut problem = EnsembleProblem::single(reference.clone(), k.into());
        problem.datasets.push(r);
        if !kept_jitter {
            let mut probe = RmcSession::new(&problem, &settings, &mut calc)?;
            let jitter = probe.initialize_gradient(&jitter_only, &mut calc)?;
            if jitter.outcome == GradientOutcome::Accepted {
                assert_eq!(
                    probe.best().structures[0].configuration.atoms[2],
                    reference.atoms[2]
                );
                kept_jitter = true;
            }
        }

        let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
        let report = session.initialize_gradient(&GradientSettings::default(), &mut calc)?;
        assert_eq!(report.outcome, GradientOutcome::Accepted);
        assert_eq!((report.pairs, report.tables), (4, 2));
        let best = session.best();
        let atoms = &best.structures[0].configuration.atoms;
        assert!(atoms[0].position[2] * shift > 0.);
        assert_eq!(atoms[1..], reference.atoms[1..]);
        assert_eq!(best.paths.len(), 2);
        for site in &best.paths {
            assert_eq!(site.paths.iter().filter(|p| p.legs == 2).count(), 4);
            assert!(site.paths.iter().any(|p| p.legs == 3));
        }
        // A fresh exact calculator shares only pinned inputs and catalogues.
        // Recompute both spectra, including the moving three-leg triangles.
        problem.structures.clone_from(&best.structures);
        let checked = evaluate_ensemble(&problem, &settings, &mut calc.exact_reference()?)?;
        assert_eq!(report.trial_score, Some(checked.evaluation.score));
        assert_eq!(best, &checked);
        assert!(checked.evaluation.score < report.score_before);
    }
    assert!(kept_jitter);
    Ok(())
}

#[test]
fn gradient_honors_nonzero_target_and_rejects_energy_refinement() -> Result<(), RmcError> {
    let (problem, mut settings, mut calc) = dimer()?;
    let score = evaluate_ensemble(&problem, &settings, &mut calc)?
        .evaluation
        .score;
    assert!(score > 0.);
    settings.stopping.target_score = Some(score);
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let gradient = GradientSettings::default();
    let requests = calc.stats().requests;
    let report = session.initialize_gradient(&gradient, &mut calc)?;
    assert_eq!(report.outcome, GradientOutcome::AlreadyFit);
    assert_eq!(session.stop_reason(), Some(StopReason::TargetScore));
    assert_eq!(
        (report.steps, report.tables, report.trial_score),
        (0, 0, None)
    );
    assert_eq!(calc.stats().requests, requests);

    settings.stopping.target_score = None;
    let refining = settings.with_energy_refinement(1.9..=2.1);
    let mut session = RmcSession::new(&problem, &refining, &mut calc)?;
    let requests = calc.stats().requests;
    assert!(matches!(
        session.initialize_gradient(&gradient, &mut calc),
        Err(RmcError::Invalid(_))
    ));
    assert!(session.gradient_report().is_none());
    assert_eq!(calc.stats().requests, requests);
    Ok(())
}
