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
    for d in [21_usize, 41, 281, 1001] {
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
