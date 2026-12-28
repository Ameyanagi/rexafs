use super::*;

fn asymmetric_input() -> Configuration {
    // Three mutually perpendicular bonds of lengths 2.07, 2.34 and 2.61 Å
    // make a nonplanar cluster with no bond parallel to a Cartesian axis.
    Configuration {
        cell: None,
        atoms: [
            (29, [0.; 3]),
            (29, [1.61, -0.92, -0.92]),
            (28, [-1.04, 0.26, -2.08]),
            (29, [-1.16, -2.32, 0.29]),
        ]
        .map(|(atomic_number, position)| Atom {
            atomic_number,
            position,
        })
        .to_vec(),
    }
}

fn asymmetric_fit() -> Result<(EnsembleProblem, PreparedRefeffCalculator), RmcError> {
    let input = asymmetric_input();
    let mut calc = calculator(vec![input.clone()], 7.075, 6)?;
    let mut truth = input.clone();
    truth.atoms[1].position = [1.619, -0.926, -0.916];
    let data = observation(&mut calc, &truth, "Cu and Ni", 1.)?;
    Ok((EnsembleProblem::single(input, data.into()), calc))
}

#[test]
fn each_four_five_and_six_leg_gradient_matches_its_own_score_difference() -> Result<(), RmcError> {
    let input = asymmetric_input();
    let settings = SessionSettings {
        moves: RmcSettings {
            movable_atoms: vec![0],
            max_displacement: Some(0.015),
            ..Default::default()
        },
        ..Default::default()
    };
    let options = GradientSettings {
        paths: GradientPaths::All,
        radial_step: 0.0005,
        ..Default::default()
    };
    let mut previous = None;
    for (legs, expected) in [(3, 6), (4, 27), (5, 67), (6, 84)] {
        let mut calc = calculator(vec![input.clone()], 7.075, legs)?;
        let mut data = observation(&mut calc, &input, "Cu and Ni", 1.)?;
        // Fix the input residual across all four cutoffs. In the difference
        // of two successive score gradients, every shorter path then cancels.
        for value in &mut data.chi {
            *value += 0.001;
        }
        let problem = EnsembleProblem::single(input.clone(), data.into());
        let session = RmcSession::new(&problem, &settings, &mut calc)?;
        let search = session
            .prepare_gradient(&options, &mut calc)?
            .search
            .unwrap();
        let (paths, gradient) = search.derivative_at_input(&session, &calc)?;
        assert_eq!(paths, expected);
        let mut slopes = [0.; 3];
        for (axis, slope) in slopes.iter_mut().enumerate() {
            let mut score = |delta: f64| -> Result<f64, RmcError> {
                let mut shifted = problem.clone();
                shifted.structures[0].configuration.atoms[0].position[axis] += delta;
                Ok(evaluate_ensemble(&shifted, &settings, &mut calc)?
                    .evaluation
                    .score)
            };
            let h = 2e-5;
            *slope = (score(h)? - score(-h)?) / (2. * h);
        }
        if let Some((prev_grad, prev_slopes)) = previous.replace((gradient[0], slopes)) {
            let mut peak = 0_f64;
            for axis in 0..3 {
                let derivative = gradient[0][axis] - prev_grad[axis];
                let reference = slopes[axis] - prev_slopes[axis];
                peak = peak.max(reference.abs());
                assert!(
                    (reference - derivative).abs() < 2e-6 + 1e-4 * reference.abs(),
                    "{legs} legs, axis {axis}, full {reference}, gradient {derivative}"
                );
            }
            assert!(peak > 2e-6, "unresolved {legs}-leg slope {peak}");
        }
    }
    Ok(())
}

#[test]
fn all_paths_gradient_matches_full_score_through_six_legs() -> Result<(), RmcError> {
    let (problem, mut calc) = asymmetric_fit()?;
    let options = GradientSettings {
        paths: GradientPaths::All,
        radial_step: 0.0005,
        ..Default::default()
    };
    // The walk 0–1–0–2–0–3–0 and its reverse have half-length 7.02 Å.
    // Moving 0 and 1 tests grouped fixed neighbors and opposite end masks.
    // Moving just 2 excludes walks that only visit fixed sites.
    for (movable, expected) in [(&[0, 1][..], 84), (&[2][..], 64)] {
        let settings = SessionSettings {
            moves: RmcSettings {
                movable_atoms: movable.to_vec(),
                max_displacement: Some(0.015),
                ..Default::default()
            },
            retain_paths: true,
            ..Default::default()
        };
        let session = RmcSession::new(&problem, &settings, &mut calc)?;
        let mut counts = [0; 7];
        for path in &session.initial().paths[0].paths {
            counts[path.legs] += 1;
        }
        assert_eq!(counts[2..], [3, 6, 21, 40, 17]);
        let search = session
            .prepare_gradient(&options, &mut calc)?
            .search
            .unwrap();
        let (paths, gradient) = search.derivative_at_input(&session, &calc)?;
        assert_eq!(paths, expected);
        for &atom in movable {
            for (axis, &derivative) in gradient[atom].iter().enumerate() {
                let mut score = |step: f64| -> Result<f64, RmcError> {
                    let mut shifted = problem.clone();
                    shifted.structures[0].configuration.atoms[atom].position[axis] += step;
                    Ok(evaluate_ensemble(&shifted, &settings, &mut calc)?
                        .evaluation
                        .score)
                };
                // The closest cutoff crossing is over 0.02 Å away. Use a
                // fifth of the path probe step for this independent check.
                let h = 2e-5;
                let reference = (score(h)? - score(-h)?) / (2. * h);
                assert!(
                    (reference - derivative).abs() < 1e-6 + 1e-4 * reference.abs(),
                    "movable {movable:?}, atom {atom}, axis {axis}, full {reference}, gradient {derivative}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn triangle_derivatives_still_check_the_full_six_leg_calculation() -> Result<(), RmcError> {
    let (mut problem, mut calc) = asymmetric_fit()?;
    let settings = SessionSettings {
        moves: RmcSettings {
            movable_atoms: vec![0, 1],
            max_displacement: Some(0.015),
            ..Default::default()
        },
        retain_paths: true,
        ..Default::default()
    };
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let options = GradientSettings {
        paths: GradientPaths::SingleAndDouble,
        ..short_gradient()
    };
    let report = session.initialize_refined_gradient(&options, &mut calc, 1, None, 1)?;
    assert_eq!(report.pairs, 3);
    assert_eq!(
        (report.multiple_paths, report.skipped_multiple_paths),
        (6, 78)
    );
    let pass = &report.refinement.as_ref().unwrap().passes[0];
    assert_eq!((pass.multiple_paths, pass.skipped_multiple_paths), (6, 78));
    problem.structures.clone_from(&session.best().structures);
    let full = evaluate_ensemble(&problem, &settings, &mut calc.exact_reference()?)?;
    assert!(full.paths[0].paths.iter().any(|p| p.legs == 6));
    assert_eq!(&full, session.best());
    Ok(())
}

#[test]
fn important_paths_gradient_screens_derivatives_but_scores_all_paths() -> Result<(), RmcError> {
    let (mut problem, mut calc) = asymmetric_fit()?;
    let settings = SessionSettings {
        moves: RmcSettings {
            movable_atoms: vec![0, 1],
            max_displacement: Some(0.015),
            ..Default::default()
        },
        retain_paths: true,
        ..Default::default()
    };
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let options = GradientSettings {
        paths: GradientPaths::Important,
        ..short_gradient()
    };
    let report = session.initialize_refined_gradient(&options, &mut calc, 1, None, 1)?;
    assert_eq!(report.outcome, GradientOutcome::Accepted);
    assert_eq!(report.pairs, 3);
    assert!(report.multiple_paths > 0 && report.skipped_multiple_paths > 0);
    assert_eq!(report.multiple_paths + report.skipped_multiple_paths, 84);
    let pass = &report.refinement.as_ref().unwrap().passes[0];
    assert!(pass.multiple_paths > 0 && pass.skipped_multiple_paths > 0);
    assert_eq!(pass.multiple_paths + pass.skipped_multiple_paths, 84);

    // Reconstruct the ranking from the full path decomposition. All paths
    // can vary because the absorber moves. The measured grid uses k².
    let data = &problem.datasets[0].exafs;
    let q = data.theoretical_k()?;
    let mut scores: Vec<f64> = session.initial().paths[0]
        .paths
        .iter()
        .filter(|p| p.legs > 2)
        .map(|path| {
            path.chi
                .iter()
                .enumerate()
                .map(|(i, chi)| (chi * data.k[i].powi(2) * q[i] / data.sigma[i]).powi(2))
                .sum()
        })
        .collect();
    scores.sort_by(|a, b| b.total_cmp(a));
    let target = 0.95 * scores.iter().sum::<f64>();
    let (kept, skipped) = scores.split_at(report.multiple_paths);
    let cutoff = kept.last().unwrap();
    assert!(kept.iter().sum::<f64>() >= target);
    assert!(skipped[0] < cutoff * (1. - 1e-8));
    assert!(
        kept.iter()
            .filter(|&&s| s > cutoff * (1. + 1e-8))
            .sum::<f64>()
            < target
    );

    problem.structures.clone_from(&session.best().structures);
    let checked = evaluate_ensemble(&problem, &settings, &mut calc.exact_reference()?)?;
    assert_eq!(checked, *session.best());
    assert_eq!(checked.evaluation.score, report.best_score());
    Ok(())
}

#[test]
fn important_paths_gradient_keeps_all_triangles_tied_at_the_cutoff() -> Result<(), RmcError> {
    // Six equivalent Cu neighbors each form a right triangle with four
    // others. Opposite pairs lie outside 4 Å. The first 23 of 24 equal
    // contributions exceed 95%, but the last must stay in the derivative.
    let mut input = Configuration {
        cell: None,
        atoms: vec![Atom {
            atomic_number: 29,
            position: [0.; 3],
        }],
    };
    for axis in 0..3 {
        for r in [-2.3, 2.3] {
            let mut position = [0.; 3];
            position[axis] = r;
            input.atoms.push(Atom {
                atomic_number: 29,
                position,
            });
        }
    }
    let mut calc = calculator(vec![input.clone()], 4., 3)?;
    let mut truth = input.clone();
    truth.atoms[1].position[0] -= 0.01;
    let data = observation(&mut calc, &truth, "Cu octahedron", 1.)?;
    let problem = EnsembleProblem::single(input, data.into());
    let mut session = RmcSession::new(&problem, &SessionSettings::default(), &mut calc)?;
    let options = GradientSettings {
        paths: GradientPaths::Important,
        ..short_gradient()
    };
    let report = session.initialize_gradient(&options, &mut calc)?;
    assert_eq!(
        (report.multiple_paths, report.skipped_multiple_paths),
        (24, 0)
    );
    Ok(())
}

#[test]
fn important_paths_gradient_matches_single_scattering_for_two_legs() -> Result<(), RmcError> {
    let (problem, settings, mut calc) = dimer()?;
    let session = RmcSession::new(&problem, &settings, &mut calc)?;
    let mut fit = |paths| {
        let options = GradientSettings {
            paths,
            ..Default::default()
        };
        session
            .prepare_gradient(&options, &mut calc)?
            .fit(settings.moves.seed)
    };
    let single = fit(GradientPaths::Single)?;
    let mut important = fit(GradientPaths::Important)?;
    assert_eq!(important.report.settings.paths, GradientPaths::Important);
    important.report.settings.paths = GradientPaths::Single;
    assert_eq!(important, single);
    Ok(())
}
