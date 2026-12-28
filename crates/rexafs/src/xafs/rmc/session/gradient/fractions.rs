//! Fixed-geometry fraction fitting from previously evaluated component spectra.
use super::*;
use crate::xafs::analysis::lcf::bounded_lstsq;
use nalgebra::{DMatrix, DVector};

/// Shared absorption-edge contributions for a fixed set of phases.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PhaseFractionFit {
    /// Nonnegative dimensionless contributions in structure order, summing to one.
    /// Converting them to mass or volume fractions requires additional information.
    pub fractions: Vec<f64>,
    /// Combined fitted χ(k) and objective scores, including the unchanged
    /// structural penalty once in the total.
    pub evaluation: Evaluation,
}

/// Refit two or more phase contributions using the cached
/// absorber-averaged spectra of a fixed-calibration [`EnsembleState`].
/// Supply the original problem and its evaluated state. All datasets must
/// measure the same element and absorption edge and share the same fractions.
/// Keep the amplitude reduction factor S₀² and theoretical energy shift ΔE₀
/// fixed during evaluation. Inaccurate calibration, missing phases or similar
/// spectra can bias the fractions even when the residual is small.
///
/// The fit stacks the selected objectives with their original noise scales,
/// k weights and dataset weights. [`bounded_lstsq`] enforces nonnegative
/// contributions summing to one. The result describes contributions to the
/// measured edge. Interpreting these as absorber fractions assumes comparable
/// normalization and a linear mixture of the supplied phase spectra.
///
/// Returns owned results without modifying either input or repeating scattering.
/// Invalid inputs, incompatible cached spectra or numerically rank-deficient
/// phase differences return an error. The state alone cannot verify the
/// provenance of the scattering calculation.
pub fn fit_phase_fractions(
    problem: &EnsembleProblem,
    state: &EnsembleState,
) -> Result<PhaseFractionFit, RmcError> {
    let n = problem.structures.len();
    require(
        n >= 2
            && state.structures.len() == n
            && state.component_chi.len() == problem.datasets.len(),
        "phase fitting requires at least two components and a matching ensemble state",
    )?;
    require(
        state.delta_e0.is_empty() && state.penalty.is_finite(),
        "phase fitting requires a fixed energy calibration and finite structural penalty",
    )?;

    // As in evaluate_ensemble, normalize a copy and allow fully fixed structures.
    let mut problem = problem.clone();
    normalize(&mut problem.structures)?;
    let mut settings = SessionSettings::default();
    settings.moves.steps = 0;
    let prepared = prepare(&problem, &settings)?;
    let mut weights = Vec::with_capacity(n);
    for (reference, phase) in problem.structures.iter().zip(&state.structures) {
        let (a, b) = (&reference.configuration, &phase.configuration);
        b.validate()?;
        require(
            a.cell == b.cell
                && a.atoms
                    .iter()
                    .map(|x| x.atomic_number)
                    .eq(b.atoms.iter().map(|x| x.atomic_number))
                && phase.weight.is_finite()
                && phase.weight >= 0.,
            "phase topology or weight is inconsistent with the problem",
        )?;
        weights.push(phase.weight);
    }
    require(
        (weights.iter().sum::<f64>() - 1.).abs() < 1e-10,
        "state fractions must sum to one",
    )?;

    // prepare checks every absorber within each dataset, including overrides.
    let atom = |d: usize| {
        problem.structures[0].configuration.atoms[prepared.absorbers[d][0][0]].atomic_number
    };
    let mut columns = vec![Vec::new(); n - 1];
    let mut target = Vec::new();
    for (d, dataset) in problem.datasets.iter().enumerate() {
        let data = &dataset.exafs;
        require(
            data.edge == problem.datasets[0].exafs.edge && atom(d) == atom(0),
            "phase fractions require the same absorbing element and edge across datasets",
        )?;
        let components = &state.component_chi[d];
        require(
            components.len() == n && components.iter().all(|c| c.len() == data.k.len()),
            "component spectra do not match the phase count or dataset grid",
        )?;

        // Unit sum allows subtraction of the last phase from both sides.
        // This preserves the residual and avoids fitting a large common signal.
        let reference = &components[n - 1];
        let project = |chi: &[f64], scale: f64| {
            let difference: Vec<_> = chi
                .iter()
                .zip(reference)
                .map(|(x, b)| scale * x - data.s02 * b)
                .collect();
            prepared.objectives[d].gradient_projection(data, &difference)
        };
        target.extend(project(&data.chi, 1.)?);
        for (column, component) in columns.iter_mut().zip(components) {
            column.extend(project(component, data.s02)?);
        }
    }

    // Use the native summation and scoring order for both the cache check and
    // the returned spectra. Structural penalties are independent of fractions.
    let evaluate = |fractions: &[f64]| -> Result<Evaluation, RmcError> {
        let mut score = state.penalty;
        let mut datasets = Vec::with_capacity(problem.datasets.len());
        for (d, dataset) in problem.datasets.iter().enumerate() {
            let data = &dataset.exafs;
            let mut chi = vec![0.; data.k.len()];
            for (&weight, component) in fractions.iter().zip(&state.component_chi[d]) {
                for (sum, &value) in chi.iter_mut().zip(component) {
                    *sum += weight * value;
                }
            }
            for x in &mut chi {
                *x *= data.s02;
            }
            let residual = prepared.objectives[d].score(data, &chi)?;
            score += residual;
            datasets.push(DatasetFit {
                name: data.name.clone(),
                chi,
                score: residual,
            });
        }
        require(score.is_finite(), "phase objective overflow")?;
        Ok(Evaluation { score, datasets })
    };
    require(
        evaluate(&weights)? == state.evaluation,
        "cached phase spectra or objective differ from the supplied evaluation",
    )?;

    let mut y = DVector::from_vec(target);
    columns.push(vec![0.; y.len()]);
    let mut a = DMatrix::from_iterator(y.len(), n, columns.into_iter().flatten());
    let deficient =
        "rank-deficient phase spectra. Remove indistinguishable components or add independent data";
    let scale = a.amax();
    require(scale > 0. && y.len() >= n - 1, deficient)?;
    // Scale all columns and the target together so the largest diagonal of
    // AᵀA is one, regardless of the units or point count. Scale before squaring.
    a /= scale;
    y /= scale;
    let norm = a.column_iter().map(|c| c.norm()).fold(0., f64::max);
    a /= norm;
    y /= norm;
    require(y.iter().all(|x| x.is_finite()), "phase target overflow")?;
    // bounded_lstsq uses a 1e-14 * (1 + max |AᵀA|) cutoff on its normal system.
    let singular = a
        .columns(0, n - 1)
        .clone_owned()
        .svd(false, false)
        .singular_values;
    require(singular[n - 2].powi(2) > 2e-14, deficient)?;
    let solution = bounded_lstsq(&a, &y, &vec![0.; n], &vec![1.; n], Some(1.))
        .map_err(|e| RmcError::Invalid(format!("phase fit failed: {e}")))?;
    let fractions = solution.as_slice().to_vec();
    require(
        (fractions.iter().sum::<f64>() - 1.).abs() < 1e-10,
        "phase solver lost the unit sum",
    )?;
    let evaluation = evaluate(&fractions)?;
    Ok(PhaseFractionFit {
        fractions,
        evaluation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xafs::fitting::FeffFitTransform;

    // Distinct oscillation frequencies give a known linear mixture without
    // preparing scattering tables. The first atom is the Cu absorber.
    struct Waves;
    impl ExafsCalculator for Waves {
        fn name(&self) -> &str {
            "synthetic"
        }
        fn calculate(
            &mut self,
            c: &Configuration,
            _: usize,
            _: Edge,
            k: &[f64],
        ) -> Result<Vec<f64>, RmcError> {
            Ok(k.iter()
                .map(|q| 0.02 * (2. * c.atoms[1].position[0] * q).sin())
                .collect())
        }
    }

    fn mixture(radii: &[f64], fractions: &[f64]) -> EnsembleProblem {
        let structures = radii
            .iter()
            .map(|&r| WeightedStructure {
                configuration: Configuration {
                    cell: None,
                    atoms: vec![
                        Atom {
                            atomic_number: 29,
                            position: [0.; 3],
                        },
                        Atom {
                            atomic_number: 8,
                            position: [r, 0., 0.],
                        },
                    ],
                },
                weight: 1.,
                movable_atoms: Some(vec![]),
            })
            .collect();
        let k: Vec<_> = (0..=30).map(|i| 3. + i as f64 * 0.2).collect();
        let chi = k
            .iter()
            .map(|q| {
                0.76 * radii
                    .iter()
                    .zip(fractions)
                    .map(|(r, w)| w * 0.02 * (2. * r * q).sin())
                    .sum::<f64>()
            })
            .collect();
        let data = ExafsDataset {
            name: "Cu".into(),
            absorbers: vec![0],
            edge: Edge::K,
            k,
            chi,
            sigma: vec![0.1; 31],
            weight: 1.5,
            kweight: 2,
            s02: 0.76,
            delta_e0: 0.,
        };
        EnsembleProblem {
            structures,
            datasets: vec![data.into()],
        }
    }

    fn evaluate_fixed(problem: &EnsembleProblem) -> Result<EnsembleState, RmcError> {
        let mut settings = SessionSettings::default();
        settings.moves.steps = 0;
        settings.constraints.bonds.push(BondRestraint {
            structure: 0,
            atoms: [0, 1],
            bounds: None,
            target: 2.2,
            strength: 1.,
        });
        evaluate_ensemble(problem, &settings, &mut Waves)
    }

    #[test]
    fn recovers_three_phases_across_noise_scales() -> Result<(), RmcError> {
        let expected = [0.2, 0.3, 0.5];
        let mut problem = mixture(&[2., 2.6, 3.1], &expected);
        for sigma in [1e-11, 1., 1e11] {
            problem.datasets[0].exafs.sigma.fill(sigma);
            let state = evaluate_fixed(&problem)?;
            let fit = fit_phase_fractions(&problem, &state)?;
            for (actual, wanted) in fit.fractions.iter().zip(expected) {
                assert!((actual - wanted).abs() < 1e-9);
            }
            assert!(fit.evaluation.datasets[0].score < 1e-18 * state.evaluation.datasets[0].score);
            assert_eq!(
                fit.evaluation.score,
                state.penalty + fit.evaluation.datasets[0].score
            );
        }
        Ok(())
    }

    #[test]
    fn joint_fit_uses_the_relative_k_and_r_objectives() -> Result<(), RmcError> {
        // Each dataset favors a different pure endpoint. Its loss is the
        // squared distance in fraction from that endpoint times the loss
        // at the opposite endpoint.
        let mut problem = mixture(&[2., 2.6], &[1., 0.]);
        let mut r = mixture(&[2., 2.6], &[0., 1.]).datasets.remove(0);
        r.exafs.name = "Cu R".into();
        r.exafs.weight = 3.;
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
        problem.datasets.push(r);
        let state = evaluate_fixed(&problem)?;
        // The initial equal mixture gives one quarter of each endpoint loss.
        let a = state.evaluation.datasets[0].score;
        let b = state.evaluation.datasets[1].score;
        let fit = fit_phase_fractions(&problem, &state)?;
        let f = a / (a + b);
        assert!((fit.fractions[0] - f).abs() < 1e-10);
        let expected = state.penalty + 4. * (a * (1. - f).powi(2) + b * f.powi(2));
        assert!((fit.evaluation.score - expected).abs() < 1e-10 * expected);
        Ok(())
    }

    #[test]
    fn clips_to_pure_endpoints_and_rejects_dependent_phases() -> Result<(), RmcError> {
        for first in [-0.2, 1.2] {
            let problem = mixture(&[2., 2.6], &[first, 1. - first]);
            let fit = fit_phase_fractions(&problem, &evaluate_fixed(&problem)?)?;
            assert!((fit.fractions[0] - first.clamp(0., 1.)).abs() < 1e-10);
            assert!((fit.fractions.iter().sum::<f64>() - 1.).abs() < 1e-10);
        }
        let problem = mixture(&[2., 2., 3.], &[0.2, 0.3, 0.5]);
        let err = fit_phase_fractions(&problem, &evaluate_fixed(&problem)?).unwrap_err();
        assert!(err.to_string().contains("rank-deficient"));
        Ok(())
    }

    #[test]
    fn rejects_inconsistent_cache_and_mixed_edges_or_elements() -> Result<(), RmcError> {
        let mut problem = mixture(&[2., 2.6], &[0.8, 0.2]);
        let mut state = evaluate_fixed(&problem)?;
        state.component_chi[0][0][0] += 0.01;
        assert!(fit_phase_fractions(&problem, &state).is_err());
        state.component_chi[0][0].clear();
        assert!(fit_phase_fractions(&problem, &state).is_err());

        let mut other = problem.datasets[0].clone();
        other.exafs.name = "other".into();
        other.exafs.edge = Edge::L3;
        problem.datasets.push(other);
        assert!(fit_phase_fractions(&problem, &evaluate_fixed(&problem)?).is_err());
        problem.datasets[1].exafs.edge = Edge::K;
        problem.datasets[1].absorbers_by_structure = vec![vec![1]; 2];
        assert!(fit_phase_fractions(&problem, &evaluate_fixed(&problem)?).is_err());
        Ok(())
    }
}
