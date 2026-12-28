use super::*;

fn example() -> PhaseEvidence {
    PhaseEvidence {
        k: vec![2., 3.],
        chi: vec![1., 0.],
        spectra: vec![vec![0., 0.], vec![0., 1.]],
        noise: PhaseNoise::Covariance(vec![vec![2., 1.], vec![1., 2.]]),
        models: [vec![0], vec![1], vec![0, 1]]
            .map(|phases| PhaseModel {
                phases,
                prior_weight: 1.,
            })
            .into(),
        denominator: 2,
        threshold: 0.5,
    }
}

#[test]
fn correlated_measurement_matches_direct_gaussian_likelihood() -> Result<(), RmcError> {
    let result = example().posterior()?;
    // The precision matrix is [[2,-1],[-1,2]] / 3.
    assert!((result.max_whitened_grid_step - (2_f64 / 3.).sqrt() / 2.).abs() < 1e-13);
    let expected = [2. / 3., 2., 7. / 6.];
    let likelihood = expected.map(|x: f64| (-0.5 * x).exp());
    let total: f64 = likelihood.iter().sum();
    for (i, model) in result.models.iter().enumerate() {
        assert!((model.min_chi_square - expected[i]).abs() < 1e-13);
        assert!((model.posterior - likelihood[i] / total).abs() < 1e-13);
    }
    assert!((result.mean_chi[1] - (likelihood[1] + 0.5 * likelihood[2]) / total).abs() < 1e-13);
    Ok(())
}

#[test]
fn coarse_grid_can_miss_a_resolved_small_contribution() -> Result<(), RmcError> {
    let mut case = example();
    case.chi = vec![0., 0.00124];
    case.noise = PhaseNoise::StandardErrors(vec![0.0001; 2]);
    case.denominator = 400;
    let coarse = case.compare()?;
    assert_eq!(coarse.posterior.max_whitened_grid_step, 25.);
    assert!(coarse.posterior.components[1].p_present < 0.001);
    assert!(coarse.confidence.intervals[1].unwrap()[0] > 0.);

    case.denominator = 10_000;
    let fine = case.compare()?;
    assert_eq!(fine.posterior.max_whitened_grid_step, 1.);
    assert!(fine.posterior.components[1].p_present > 0.999);
    assert_eq!(fine.confidence.intervals, coarse.confidence.intervals);
    Ok(())
}

#[test]
fn grid_step_considers_only_phases_that_can_coexist() -> Result<(), RmcError> {
    let mut case = example();
    case.noise = PhaseNoise::StandardErrors(vec![1.; 2]);
    case.spectra.push(vec![0., 100.]);
    case.models.push(PhaseModel {
        phases: vec![2],
        prior_weight: 1.,
    });
    assert_eq!(case.posterior()?.max_whitened_grid_step, 0.5);
    case.models.remove(2);
    assert_eq!(case.posterior()?.max_whitened_grid_step, 0.);
    Ok(())
}

#[test]
fn orthogonal_misfit_can_leave_feasible_intervals() -> Result<(), RmcError> {
    let mut case = example();
    case.chi = vec![0.1, 0.25];
    case.noise = PhaseNoise::StandardErrors(vec![0.01; 2]);
    let bounds = case.compare()?.confidence;
    assert!(bounds.admits_unit_sum);
    assert_eq!(bounds.residual_df, 1);
    assert!((bounds.residual_chi_square - 100.).abs() < 1e-12);
    assert!((bounds.residual_p_value.unwrap() / 1.523970604832105e-23 - 1.).abs() < 1e-12);

    case.spectra.push(vec![1., 0.]);
    let saturated = case.compare()?.confidence;
    assert_eq!(saturated.residual_df, 0);
    assert_eq!(saturated.residual_p_value, None);
    Ok(())
}

#[test]
fn chi_square_tails_handle_both_parities_and_extremes() {
    use confidence::chi_square_tail;
    assert_eq!(chi_square_tail(0., 1), Some(1.));
    assert_eq!(chi_square_tail(10_000., 2), Some(0.));
    // Regularized upper incomplete gamma Q(df/2, statistic/2). At 2,000
    // degrees of freedom exp(−1,000) underflows despite a central statistic.
    for (df, statistic, expected) in [
        (4, 4., 3. * (-2_f64).exp()),
        (5, 1., 0.9625657732472964),
        (2000, 2000., 0.4957947558197845),
    ] {
        assert!((chi_square_tail(statistic, df).unwrap() - expected).abs() < 1e-11);
    }
}

#[test]
fn unresolved_phases_keep_model_priors_and_include_zero_in_intervals() -> Result<(), RmcError> {
    let mut case = example();
    case.spectra[1].fill(0.);
    case.chi.fill(0.);
    case.models[1].prior_weight = 2.;
    case.models[2].prior_weight = 5.;
    for denominator in [4, 40, 400] {
        case.denominator = denominator;
        let result = case.posterior()?;
        assert_eq!(result.grid_count, denominator + 1);
        for (model, prior) in result.models.iter().zip([0.125, 0.25, 0.625]) {
            assert!((model.posterior - prior).abs() < 1e-13);
        }
        let first = &result.components[0];
        assert!((first.p_present - 0.75).abs() < 1e-13);
        assert!((first.mean - 7. / 16.).abs() < 1e-13);
        // P(f=0) = 1/4 with 5/8 spread over the D−1 interior points.
        let median = (2 * (denominator - 1)).div_ceil(5) as f64 / denominator as f64;
        assert_eq!(first.quantiles, [0., median, 1.]);
        assert!(first.p_present > first.p_at_least_threshold);
    }
    case.models.remove(1);
    case.models[1].prior_weight = 1.;
    case.denominator = 65;
    let second = &case.posterior()?.components[1];
    assert_eq!(second.p_present, 0.5);
    assert_eq!(second.quantiles[1], 0.);
    Ok(())
}

#[test]
fn exact_quantile_ties_choose_the_first_crossing() -> Result<(), RmcError> {
    let mut case = example();
    case.spectra[1].fill(0.);
    case.chi.fill(0.);
    case.models.drain(..2);
    // Identical spectra make all D−1 strictly positive allocations equiprobable.
    for d in [13_usize, 21, 41, 281, 1001] {
        case.denominator = d;
        let expected = [1, 20, 39].map(|q| ((d - 1) * q).div_ceil(40) as f64 / d as f64);
        for component in case.posterior()?.components {
            assert_eq!(component.quantiles, expected);
        }
    }
    Ok(())
}

#[test]
fn two_phase_fit_and_a_fixed_structure_control() -> Result<(), RmcError> {
    let mut case = example();
    case.k = vec![2., 3., 4., 5.];
    case.chi = vec![0.023, -0.0185, 0.0162, 0.0107];
    case.spectra = vec![
        vec![0.04, -0.03, 0.01, 0.02],
        vec![-0.02, 0.01, 0.03, -0.01],
    ];
    case.noise = PhaseNoise::StandardErrors(vec![0.002, 0.001, 0.002, 0.0015]);
    case.denominator = 20;
    case.threshold = 0.7;
    let result = case.posterior()?;
    assert!((result.min_chi_square - 0.55).abs() < 1e-11);
    assert_eq!(result.components[0].quantiles, [0.7, 0.7, 0.75]);
    assert!(result.components[0].p_at_least_threshold > 0.975);
    case.models.truncate(2);
    let single = case.posterior()?;
    assert_eq!(single.grid_count, 2);
    assert!(single.min_chi_square > 100.);
    Ok(())
}

#[test]
fn correlated_bounds_follow_the_continuous_gls_solution() -> Result<(), RmcError> {
    let mut case = example();
    case.chi = vec![0.01, 0.28];
    case.noise = PhaseNoise::Covariance(vec![vec![0.0002, 0.0001], vec![0.0001, 0.0002]]);
    // Generalized least squares gives f₁ = y₁ - y₀/2, with variance
    // (2 - 1/2) × 10⁻⁴. The first point contributes 0.01² / 0.0002.
    let result = case.compare()?.confidence;
    let radius = 2.241402727604947 * 0.00015_f64.sqrt();
    assert_eq!((result.rank, result.residual_df), (1, 1));
    assert!(result.admits_unit_sum);
    assert!((result.residual_chi_square - 0.5).abs() < 1e-12);
    for (bounds, mean) in result.intervals.iter().zip([0.725, 0.275]) {
        let [lo, hi] = bounds.unwrap();
        assert!((lo - (mean - radius)).abs() < 1e-12);
        assert!((hi - (mean + radius)).abs() < 1e-12);
    }
    // Deliberately exclude the inferred mixture from the Bayesian prior.
    case.models.truncate(1);
    case.denominator = 100;
    let single = case.compare()?;
    assert_eq!(single.posterior.components[1].p_present, 0.);
    assert_eq!(single.confidence.intervals, result.intervals);
    Ok(())
}

#[test]
fn confidence_allows_absence_and_distinguishes_only_resolved_phases() -> Result<(), RmcError> {
    let mut case = example();
    case.chi = vec![0., 0.25];
    case.noise = PhaseNoise::StandardErrors(vec![0.01; 2]);
    case.spectra.push(case.spectra[0].clone());
    let bounds = case.compare()?.confidence;
    assert_eq!(bounds.rank, 1);
    assert!(bounds.admits_unit_sum);
    let [lo, hi] = bounds.intervals[1].unwrap();
    assert!((lo - (0.25 - 0.0239397979981851)).abs() < 1e-12);
    assert!((hi - (0.25 + 0.0239397979981851)).abs() < 1e-12);
    for index in [0, 2] {
        let [lo, hi] = bounds.intervals[index].unwrap();
        assert_eq!(lo, 0.);
        assert!(hi >= 0.75);
    }
    case.spectra[1].fill(0.);
    let unresolved = case.compare()?.confidence;
    assert_eq!((unresolved.rank, unresolved.residual_df), (0, 2));
    assert_eq!(unresolved.intervals, vec![Some([0., 1.]); 3]);
    assert_eq!(unresolved.residual_chi_square, 625.);
    case.spectra.truncate(1);
    case.models.truncate(1);
    assert_eq!(case.compare()?.confidence.intervals, vec![Some([1., 1.])]);
    Ok(())
}

#[test]
fn weak_contrast_keeps_wide_intervals_and_near_prior_support() -> Result<(), RmcError> {
    let mut case = example();
    case.chi.fill(0.);
    case.spectra[1][1] = 1e-5;
    case.noise = PhaseNoise::StandardErrors(vec![0.01; 2]);
    case.denominator = 200;
    let comparison = case.compare()?;
    assert_eq!(comparison.confidence.intervals, vec![Some([0., 1.]); 2]);
    for c in comparison.posterior.components {
        assert!((c.p_present - c.prior_present).abs() < 1e-6);
        assert_eq!((c.quantiles[0], c.quantiles[2]), (0., 1.));
    }
    Ok(())
}

#[test]
fn prior_predictive_probabilities_match_integrated_frequencies() -> Result<(), RmcError> {
    // Integrate a one-dimensional experiment over the entire prior rather
    // than demanding calibration conditional on one particular concentration.
    // The singleton priors are 1/4 each. The mixture divides the remaining
    // 1/2 equally among its 19 positive allocations.
    let mut case = example();
    case.k = vec![3.];
    case.spectra = vec![vec![0.], vec![12.]];
    case.noise = PhaseNoise::StandardErrors(vec![1.]);
    case.denominator = 20;
    case.models[2].prior_weight = 2.;
    case.threshold = 0.2;
    let mut observed = [[0.; 10]; 2];
    let mut expected = observed;
    let mut total = 0.;
    let mut covered = 0.;
    // Truncate eight standard deviations beyond either endpoint.
    for step in -160..=400 {
        let y = f64::from(step) / 20.;
        case.chi = vec![y];
        let c = &case.posterior()?.components[1];
        let predictions = [c.p_present, c.p_at_least_threshold];
        for units in 0..=20 {
            let f = f64::from(units) / 20.;
            let prior = if units == 0 || units == 20 {
                0.25
            } else {
                0.5 / 19.
            };
            let mass = prior * (-0.5 * (y - 12. * f).powi(2)).exp();
            total += mass;
            if c.quantiles[0] <= f && f <= c.quantiles[2] {
                covered += mass;
            }
            for (i, event) in [units > 0, units >= 4].into_iter().enumerate() {
                let bin = ((predictions[i] * 10.) as usize).min(9);
                expected[i][bin] += mass * predictions[i];
                if event {
                    observed[i][bin] += mass;
                }
            }
        }
    }
    for (actual, predicted) in observed
        .into_iter()
        .flatten()
        .zip(expected.into_iter().flatten())
    {
        assert!((actual - predicted).abs() / total < 1e-12);
    }
    assert!(covered / total >= 0.95);
    Ok(())
}

#[test]
fn impossible_continuous_fit_has_empty_intervals() -> Result<(), RmcError> {
    let mut case = example();
    case.chi = vec![0., 1.3];
    case.noise = PhaseNoise::StandardErrors(vec![0.01; 2]);
    let result = case.compare()?;
    assert!(!result.confidence.admits_unit_sum);
    assert_eq!(result.confidence.intervals, vec![None, None]);
    assert!(result.confidence.residual_chi_square < 1e-20);
    assert!(result.posterior.min_chi_square > 890.);
    Ok(())
}

#[test]
fn every_nonempty_three_phase_model_covers_the_simplex_once() {
    let mut points = HashSet::new();
    let d = 20;
    for mask in 1..8 {
        let phases: Vec<_> = (0..3).filter(|i| mask & (1 << i) != 0).collect();
        allocations(d, phases.len(), |counts| {
            let mut point = [0; 3];
            for (&i, &n) in phases.iter().zip(counts) {
                assert!(n > 0);
                point[i] = n;
            }
            assert_eq!(point.iter().sum::<usize>(), d);
            assert!(points.insert(point));
        });
    }
    assert_eq!(points.len(), (d + 1) * (d + 2) / 2);
}

#[test]
fn malformed_noise_and_duplicate_models_are_rejected() {
    for noise in [
        PhaseNoise::StandardErrors(vec![1., 0.]),
        PhaseNoise::StandardErrors(vec![1.]),
        PhaseNoise::Covariance(vec![vec![1., 0.], vec![1., 1.]]),
        PhaseNoise::Covariance(vec![vec![1.; 2]; 2]),
    ] {
        assert!(PhaseEvidence { noise, ..example() }.posterior().is_err());
    }
    let mut case = example();
    case.models.push(case.models[0].clone());
    assert!(case.posterior().is_err());
    case.models.pop();
    case.denominator = 2_000_000;
    assert!(case.posterior().is_err());
    case.denominator = 1;
    assert!(case.posterior().is_err());
    case.denominator = 10;
    case.models[0].phases[0] = 2;
    assert!(case.posterior().is_err());
}

#[test]
fn library_evidence_matches_direct_correlated_gaussian_sum() -> Result<(), RmcError> {
    let mut case = example();
    case.denominator = 4;
    case.models[0].prior_weight = 2.;
    case.models[2].prior_weight = 3.;
    let alternative = PhaseVariant {
        spectra: vec![vec![1., 0.], vec![1., -2.]],
        prior_weight: 3.,
    };
    let result = case.compare_variants(&[alternative])?;
    let pooled = &result.posterior;
    assert_eq!(pooled.grid_count, 10);
    assert_eq!(pooled.models[2].grid_count, 6);
    assert_eq!(
        pooled.max_whitened_grid_step,
        result.variants[1].max_whitened_grid_step
    );
    assert_eq!(result.variants[1].prior, 0.75);

    // Independent direct calculation for the two sets of five predictions.
    // The mixture's weight of three splits evenly across its interior points.
    // For residual (a,b) the Gaussian exponent is −(a² − ab + b²)/3.
    let mut mass = 0.;
    let mut alt = 0.;
    let mut histogram = [0.; 5];
    let mut mean_y = 0.;
    for (x, slope, prior) in [(0., 1., 1.), (1., -2., 3.)] {
        for (units, bin) in histogram.iter_mut().enumerate() {
            let a: f64 = x - 1.;
            let b = slope * units as f64 / 4.;
            let weight =
                prior * if units == 0 { 2. } else { 1. } * (-(a * a - a * b + b * b) / 3.).exp();
            *bin += weight;
            mass += weight;
            alt += weight * x;
            mean_y += weight * b;
        }
    }
    let c = &pooled.components[1];
    assert!((result.variants[1].posterior - alt / mass).abs() < 1e-13);
    assert!((pooled.mean_chi[0] - alt / mass).abs() < 1e-13);
    assert!((pooled.mean_chi[1] - mean_y / mass).abs() < 1e-13);
    assert!(
        (pooled.models[2].posterior - histogram[1..4].iter().sum::<f64>() / mass).abs() < 1e-13
    );
    assert!((c.p_present - histogram[1..].iter().sum::<f64>() / mass).abs() < 1e-13);
    assert!((c.p_at_least_threshold - histogram[2..].iter().sum::<f64>() / mass).abs() < 1e-13);
    Ok(())
}

#[test]
fn pooled_fraction_includes_absence_and_preserves_disjoint_confidence_ranges(
) -> Result<(), RmcError> {
    let mut case = example();
    case.chi.fill(0.);
    case.noise = PhaseNoise::StandardErrors(vec![0.001; 2]);
    case.denominator = 4;
    let mut alternative = PhaseVariant {
        spectra: vec![vec![0., -0.75], vec![0., 0.25]],
        prior_weight: 2.,
    };
    let result = case.compare_variants(std::slice::from_ref(&alternative))?;
    // Both libraries can fit exactly. Only f=0 on the baseline and f=3/4
    // on the alternative have appreciable likelihood. Their prior masses
    // have ratio 1:(2/3) because the mixture has three allocations.
    let phase = &result.posterior.components[1];
    assert!((phase.p_present - 0.4).abs() < 1e-13);
    assert!((phase.mean - 0.3).abs() < 1e-13);
    assert_eq!(phase.quantiles, [0., 0., 0.75]);
    let ranges = &result.confidence_union[1];
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0][0], 0.);
    assert!(ranges[0][1] < 0.01 && ranges[1][0] > 0.74 && ranges[1][1] < 0.76);

    // Shift the alternative orthogonally to the spectral difference.
    // Its posterior odds fall by exp(−2), while the confidence set stays put.
    for spectrum in &mut alternative.spectra {
        spectrum[0] = 0.002;
    }
    let shifted = case.compare_variants(std::slice::from_ref(&alternative))?;
    let odds = shifted.variants[1].posterior / shifted.variants[0].posterior;
    assert!((odds - 2. / 3. * (-2_f64).exp()).abs() < 1e-13);
    for spectrum in &mut alternative.spectra {
        spectrum[0] = 0.1;
    }
    let poor = case.compare_variants(&[alternative])?;
    assert_eq!(poor.variants[1].posterior, 0.);
    assert!(poor.variants[1].confidence.residual_p_value.unwrap() < 0.001);
    assert_eq!(poor.confidence_union[1].len(), 2);
    Ok(())
}

#[test]
fn duplicate_and_unresolved_libraries_keep_their_relative_prior() -> Result<(), RmcError> {
    let mut case = example();
    case.spectra[1].fill(0.);
    case.chi.fill(0.);
    let baseline = case.compare()?;
    let single = case.compare_variants(&[])?;
    assert_eq!(single.variants.len(), 1);
    assert_eq!(
        single.variants[0].confidence.intervals,
        baseline.confidence.intervals
    );
    assert_eq!(single.posterior.mean_chi, baseline.posterior.mean_chi);
    let duplicate = PhaseVariant {
        spectra: case.spectra.clone(),
        prior_weight: 2.,
    };
    let mut weak = duplicate.clone();
    weak.prior_weight = 1.;
    weak.spectra[1][1] = 1e-8;
    let result = case.compare_variants(&[duplicate, weak])?;
    assert_eq!(result.variants[0].confidence.rank, 0);
    assert_eq!(result.variants[2].confidence.rank, 1);
    for (variant, prior) in result.variants.iter().zip([0.25, 0.5, 0.25]) {
        assert_eq!(variant.prior, prior);
        assert!((variant.posterior - prior).abs() < 1e-13);
    }
    assert_eq!(result.confidence_union, vec![vec![[0., 1.]]; 2]);
    Ok(())
}

#[test]
fn invalid_library_inputs_and_oversized_joint_grids_are_rejected() {
    let mut case = example();
    let mut alternative = PhaseVariant {
        spectra: case.spectra.clone(),
        prior_weight: 1.,
    };
    for weight in [0., -1., f64::INFINITY, f64::NAN] {
        alternative.prior_weight = weight;
        assert!(case
            .compare_variants(std::slice::from_ref(&alternative))
            .is_err());
    }
    alternative.prior_weight = 1.;
    for spectra in [
        vec![vec![0.; 2]],
        vec![vec![0.]; 2],
        vec![vec![f64::NAN; 2]; 2],
    ] {
        alternative.spectra = spectra;
        assert!(case
            .compare_variants(std::slice::from_ref(&alternative))
            .is_err());
    }
    alternative.spectra.clone_from(&case.spectra);
    case.denominator = 1_000_000;
    assert!(case.compare_variants(&[alternative]).is_err());
}
