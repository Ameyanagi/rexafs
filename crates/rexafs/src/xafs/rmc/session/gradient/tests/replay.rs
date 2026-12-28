use super::*;

fn bending_population(
    paths: GradientPaths,
    radius: f64,
    legs: u8,
    local_steps: usize,
) -> Result<(EvolutionSession, PreparedRefeffCalculator), RmcError> {
    let input = triangle(61.);
    let mut calc = calculator(vec![input.clone()], radius, legs)?;
    let data = observation(&mut calc, &triangle(62.), "Cu bend", 2.)?;
    let problem = EnsembleProblem::single(input, data.into());
    let settings = SessionSettings {
        moves: RmcSettings {
            movable_atoms: vec![2],
            max_displacement: Some(0.1),
            ..Default::default()
        },
        ..Default::default()
    };
    let baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    // One short initial trial leaves the bend for the guided child.
    // Local RMC moves are enabled only for hybrid replay.
    let gradient = GradientSettings {
        paths,
        ..short_gradient()
    };
    let evolution = EvolutionSettings {
        population: 2,
        elite: 1,
        generations: 1,
        local_steps,
        mutation_probability: 0.,
        ..Default::default()
    };
    let run =
        EvolutionSession::new_with_gradient(&baseline, &evolution, &gradient, 1, None, &mut calc)?;
    Ok((run, calc))
}

#[test]
fn all_paths_gradient_replays_the_angular_update_after_cold_resume(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut run, mut calc) = bending_population(GradientPaths::All, 4., 3, 0)?;
    let initial = run.checkpoint();
    let report = initial.gradient_report().unwrap();
    assert_eq!(report.settings.paths, GradientPaths::All);
    assert_eq!(report.multiple_paths, 2);
    let reference = run.problem().structures[0].configuration.clone();
    let mut cold = calculator(vec![reference], 4., 3)?;
    let mut resumed = EvolutionSession::resume(
        serde_json::from_slice(&serde_json::to_vec(&initial)?)?,
        &mut cold,
    )?;
    let angle_error = |state: &EnsembleState| {
        let [x, y, _] = state.structures[0].configuration.atoms[2].position;
        (y.atan2(x).to_degrees() - 62.).abs()
    };
    let before = run.best().clone();
    let generation = run.step_with_gradient(&mut calc)?.unwrap();
    assert_eq!(resumed.step_with_gradient(&mut cold)?, Some(generation));
    let after = run.checkpoint();
    let [update] = after.gradient_updates() else {
        panic!("expected one guided child");
    };
    assert!(update.steps > 0);
    assert_eq!(update.score_before, before.evaluation.score);
    assert_eq!(update.trial_score, Some(run.best().evaluation.score));
    assert!(run.best().evaluation.score < update.score_before);
    // A radial update alone preserves the angle to numerical precision.
    assert!(angle_error(run.best()) < angle_error(&before) - 0.01);
    assert_eq!(
        serde_json::to_vec(&after)?,
        serde_json::to_vec(&resumed.checkpoint())?
    );
    Ok(())
}

#[test]
fn important_paths_gradient_replays_selection_without_cached_spectra(
) -> Result<(), Box<dyn std::error::Error>> {
    // The same three sites allow many longer walks when revisits are included.
    let (mut run, mut calc) = bending_population(GradientPaths::Important, 7.6, 6, 0)?;
    let initial = run.checkpoint();
    let report = initial.gradient_report().unwrap();
    assert_eq!(report.settings.paths, GradientPaths::Important);
    assert!(report.multiple_paths > 0 && report.skipped_multiple_paths > 0);
    let reference = run.problem().structures[0].configuration.clone();
    let mut cold = calculator(vec![reference], 7.6, 6)?;
    // Prevent both resume and the model rebuild from caching a new snapshot.
    cold.monitor().set_cache_bytes(0);
    let mut resumed = EvolutionSession::resume(
        serde_json::from_slice(&serde_json::to_vec(&initial)?)?,
        &mut cold,
    )?;
    assert!(calc.stats().cached_snapshots > 0);
    let generation = run.step_with_gradient(&mut calc)?.unwrap();
    assert_eq!(resumed.step_with_gradient(&mut cold)?, Some(generation));
    assert_eq!(cold.stats().cached_snapshots, 0);
    let after = run.checkpoint();
    let update = &after.gradient_updates()[0];
    assert!(update.steps > 0 && update.trial_score.is_some());
    assert_eq!(
        serde_json::to_vec(&after)?,
        serde_json::to_vec(&resumed.checkpoint())?
    );
    Ok(())
}

#[test]
fn all_paths_gradient_cancellation_during_probes_preserves_the_population(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut run, mut calc) = bending_population(GradientPaths::All, 4., 3, 0)?;
    let before = serde_json::to_vec(&run.checkpoint())?;
    // Interrupt the first nonempty batch before the derivative is projected.
    calc.cancel_after_gradient_probe = true;
    let monitor = calc.monitor();
    let error = run.step_with_gradient(&mut calc).unwrap_err();
    assert_eq!(monitor.snapshot_with_gradient().1, None);
    assert!(calc.cancellation_token().is_cancelled());
    assert!(matches!(error, RmcError::Calculator(message) if message.contains("cancelled")));
    assert_eq!(serde_json::to_vec(&run.checkpoint())?, before);
    Ok(())
}

#[test]
fn hybrid_gradient_replays_a_local_rmc_move_after_cold_resume_in_every_mode(
) -> Result<(), Box<dyn std::error::Error>> {
    for mode in [
        GradientPaths::Single,
        GradientPaths::SingleAndDouble,
        GradientPaths::Important,
        GradientPaths::All,
    ] {
        let (mut run, mut calc) = bending_population(mode, 5.2, 4, 1)?;
        let reference = run.problem().structures[0].configuration.clone();
        let mut cold = calculator(vec![reference], 5.2, 4)?;
        cold.monitor().set_cache_bytes(0);
        let saved = serde_json::to_vec(&run.checkpoint())?;
        let mut resumed = EvolutionSession::resume(serde_json::from_slice(&saved)?, &mut cold)?;
        let generation = run.step_with_gradient(&mut calc)?.unwrap();
        assert_eq!(generation.local_attempts, 1);
        assert_eq!(
            resumed.step_with_gradient(&mut cold)?,
            Some(generation),
            "{mode:?}"
        );
        assert_eq!(resumed.local_completed(), 1);
        let after = run.checkpoint();
        assert_eq!(after.gradient_report().unwrap().settings.paths, mode);
        assert_eq!(after.gradient_updates().len(), 1);
        assert_eq!(
            serde_json::to_vec(&after)?,
            serde_json::to_vec(&resumed.checkpoint())?,
            "{mode:?}"
        );
    }
    Ok(())
}
