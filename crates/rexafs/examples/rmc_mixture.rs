//! Fit a mixture of phases that contribute to one measured absorption edge.
//! Use `--demo` for a synthetic Cu, Cu₂O and CuO mixture with three legs
//! at 4.1 Å effective radius, `--demo-four-legs` for four legs at 5.6 Å,
//! or supply a saved request with two or more structures. The default
//! coordinate fit uses single and double scattering. Initial fits
//! share the same derivatives. Optional additional cycles alternate coordinate
//! and fraction fits. See `doc/rmc-gradient.md` for assumptions and units.
//! The `phase_library` contains one set of dimensionless, absorber-averaged
//! χ(k) spectra per dataset on its original grid in Å⁻¹. Each spectrum includes
//! the fitted model's fixed ΔE₀ and S₀². Compare with an independent observation
//! using the same edge, normalization and calibration. External phase labels
//! follow input structure order, starting at `phase-1`.
//! The `structures` rows keep each prediction paired with its absorber
//! indices and the coordinates retained after the fraction fit.
//! New fits differentiate pairs and triangles. Pass `--single` first for
//! the radial model used in 0.2.18, or `--important-paths` for screening.
//! The saved radius and leg limits still govern the full score.
mod rmc_input;
#[path = "rmc_input/structure.rs"]
mod structure;
use rexafs::rmc::*;
use rexafs::structure::{BuiltinLibrary, Edge};
use rmc_input::Request;
use serde_json::{json, Value};
use std::{error::Error, fs, time::Instant};

const DEMO_PHASES: [&str; 3] = ["cu", "cu2o_cuprite", "cuo_tenorite"];

// Use all Cu sites in each 2 × 2 × 2 cell, with each phase's own potentials.
// The synthetic signal uses displaced atoms. Fitting starts from ideal cells.
fn demo(four: bool) -> Result<(Request, Value), Box<dyn Error>> {
    let library = BuiltinLibrary::get()?;
    let names = DEMO_PHASES;
    let mut structures = Vec::new();
    let mut sites = Vec::new();
    for name in names {
        let configuration = Configuration::from_structure(&library.structure(name)?, [2; 3])?;
        sites.push(
            configuration
                .atoms
                .iter()
                .enumerate()
                .filter_map(|(i, a)| (a.atomic_number == 29).then_some(i))
                .collect(),
        );
        structures.push(WeightedStructure {
            configuration,
            weight: 1. / 3.,
            movable_atoms: None,
        });
    }
    let mut dataset = RmcDataset::from(ExafsDataset {
        name: "Synthetic Cu K".into(),
        edge: Edge::K,
        absorbers: vec![],
        k: (30..=120).map(|i| f64::from(i) / 10.).collect(),
        chi: vec![0.; 91],
        sigma: vec![1.; 91],
        weight: 1.,
        kweight: 2,
        s02: 0.85,
        delta_e0: 0.,
    });
    dataset.absorbers_by_structure = sites;
    let mut problem = EnsembleProblem {
        structures,
        datasets: vec![dataset],
    };
    let settings = SessionSettings {
        moves: RmcSettings {
            min_distance: 1.4,
            max_displacement: Some(0.12),
            ..Default::default()
        },
        ..Default::default()
    };
    let calculator = RefeffOptions {
        cluster_radius: if four { 6. } else { 5. },
        path_radius: if four { 5.6 } else { 4.1 },
        max_legs: if four { 4 } else { 3 },
        path_criteria: [0.; 2],
        kmax: 14.,
        ..Default::default()
    };
    let acceleration = AccelerationSettings {
        catalogue: PathCatalogueSettings {
            radius: calculator.path_radius,
            max_legs: calculator.max_legs.into(),
            displacement: 0.12,
            ..Default::default()
        },
        workers: 4,
        parallel_paths: true,
        reuse_electronic_inputs: true,
        ..Default::default()
    };
    let references = problem
        .structures
        .iter()
        .map(|s| s.configuration.clone())
        .collect();
    let mut forward =
        PreparedRefeffCalculator::new(calculator.clone(), references, acceleration.clone())?;
    let mut truth = problem.clone();
    let fractions = [0.50, 0.30, 0.20];
    for (i, structure) in truth.structures.iter_mut().enumerate() {
        let atoms: Vec<_> = (0..structure.configuration.atoms.len()).collect();
        structure.configuration =
            seeded_disorder(&structure.configuration, &atoms, 0.025, 77001 + i as u64)?;
        structure.weight = fractions[i];
    }
    let target = evaluate_ensemble(&truth, &settings, &mut forward)?;
    problem.datasets[0]
        .exafs
        .chi
        .clone_from(&target.evaluation.datasets[0].chi);
    // Isolate the fraction solver from structural bias. Start from equal
    // weights, using the generating geometry only in this separate control.
    truth.datasets.clone_from(&problem.datasets);
    for structure in &mut truth.structures {
        structure.weight = 1. / 3.;
    }
    let control = evaluate_ensemble(&truth, &settings, &mut forward)?;
    let recovery = fit_phase_fractions(&truth, &control)?;
    Ok((
        Request {
            problem,
            settings,
            calculator,
            acceleration,
        },
        json!({
            "synthetic":true, "phases":names, "fractions":fractions,
            "recovery_at_generating_geometry":recovery.fractions,
            "phase_library":phase_library(&truth.datasets, 29, control.component_chi, &names.map(String::from), None, &control.structures),
            "generated_chi":target.evaluation.datasets[0].chi,
            "uniform_half_width_angstrom":0.025, "first_seed":77001, "added_noise":false,
        }),
    ))
}

// EnsembleState::component_chi already averages absorbers and incorporates
// ΔE₀. Apply the dataset amplitude once, leaving even zero-fraction phases
// available as pure spectra for a separate concentration analysis.
fn phase_library(
    datasets: &[RmcDataset],
    absorber_z: u8,
    components: Vec<Vec<Vec<f64>>>,
    labels: &[String],
    seed: Option<u64>,
    geometries: &[WeightedStructure],
) -> Vec<Value> {
    let seeds = vec![seed; labels.len()];
    datasets
        .iter()
        .zip(components)
        .map(|(dataset, mut spectra)| {
            let data = &dataset.exafs;
            for value in spectra.iter_mut().flatten() {
                *value *= data.s02;
            }
            let structures: Vec<_> = geometries
                .iter()
                .enumerate()
                .map(|(i, geom)| structure::LibraryStructure {
                    label: labels[i].clone(),
                    seed,
                    configuration: geom.configuration.clone(),
                    absorbers: dataset
                        .absorbers_by_structure
                        .get(i)
                        .unwrap_or(&data.absorbers)
                        .clone(),
                })
                .collect();
            json!({
                "k":data.k, "spectra":spectra, "labels":labels, "seeds":seeds,
                "absorber_z":absorber_z, "edge":data.edge, "name":data.name,
                "structures":structures,
            })
        })
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let (paths, args) = rmc_input::gradient_args();
    if !matches!(args.len(), 4 | 5) {
        return Err(
            "usage: rmc_mixture [--single|--single-double|--important-paths|--all-paths] --demo|--demo-four-legs|INPUT.json START_COUNT FIRST_SEED JITTER_ANGSTROM [CYCLES]"
                .into(),
        );
    }
    let cycles = args
        .get(4)
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(1);
    if cycles == 0 {
        return Err(
            "use at least one cycle or set the start count to zero for fixed geometry".into(),
        );
    }
    let count: u64 = args[1].parse()?;
    if paths.is_some() && count == 0 {
        return Err("the path selection requires a positive start count".into());
    }
    let first: u64 = args[2].parse()?;
    if count != 0 && first.checked_add(count - 1).is_none() {
        return Err("the requested seed range exceeds u64".into());
    }
    let gradient = GradientSettings {
        paths: paths.unwrap_or_default(),
        jitter: args[3].parse()?,
        ..Default::default()
    };
    gradient.validate()?;
    let builtin = matches!(args[0].as_str(), "--demo" | "--demo-four-legs");
    let (request, truth) = if builtin {
        demo(args[0] == "--demo-four-legs")?
    } else {
        let mut input: Value = serde_json::from_slice(&fs::read(&args[0])?)?;
        (Request::parse(input["request"].take(), false)?, Value::Null)
    };
    let Request {
        mut problem,
        settings,
        calculator,
        mut acceleration,
    } = request;
    let components = problem.structures.len();
    if components < 2 || problem.datasets.is_empty() {
        return Err("expected at least two phases and one dataset".into());
    }
    let sites: usize = problem
        .datasets
        .iter()
        .map(|d| {
            if d.absorbers_by_structure.is_empty() {
                components * d.exafs.absorbers.len()
            } else {
                d.absorbers_by_structure.iter().map(Vec::len).sum()
            }
        })
        .sum();
    acceleration.max_contexts = acceleration.max_contexts.max(sites);
    let timer = Instant::now();
    let references = problem
        .structures
        .iter()
        .map(|s| s.configuration.clone())
        .collect();
    let mut calc = PreparedRefeffCalculator::new(calculator, references, acceleration)?;
    let initial = evaluate_ensemble(&problem, &settings, &mut calc)?;
    let fixed = fit_phase_fractions(&problem, &initial)?;
    let fixed_seconds = timer.elapsed().as_secs_f64();
    // The fraction solver validates a common element and edge across all
    // phases and datasets. A structure-specific list takes precedence.
    let first_data = &problem.datasets[0];
    let site = first_data
        .absorbers_by_structure
        .first()
        .unwrap_or(&first_data.exafs.absorbers)[0];
    let absorber_z = problem.structures[0].configuration.atoms[site].atomic_number;
    let mut library_score = fixed.evaluation.score;
    let mut library_seed = None;
    let mut library_components = initial.component_chi;
    let mut library_structures = initial.structures;
    let mut starts = Vec::new();
    let mut accepted = Vec::new();
    // A zero fraction makes the corresponding structure invisible to the
    // gradient. Give all phases a chance to move in this case, and compare
    // the refitted score to the original constrained optimum.
    let coordinate_weights = if fixed.fractions.contains(&0.) {
        vec![1. / components as f64; components]
    } else {
        fixed.fractions.clone()
    };
    if count > 0 {
        for (s, &weight) in problem.structures.iter_mut().zip(&coordinate_weights) {
            s.weight = weight;
        }
        let first_round = {
            let session = RmcSession::new(&problem, &settings, &mut calc)?;
            let mut search = session.prepare_gradient(&gradient, &mut calc)?;
            (0..count)
                .map(|i| search.fit(first + i))
                .collect::<Result<Vec<_>, _>>()?
        };
        for (i, initial) in first_round.into_iter().enumerate() {
            let seed = initial.seed;
            let mut next = problem.clone();
            let mut start = initial;
            let mut best = None;
            let mut best_score = fixed.evaluation.score;
            let mut history = Vec::new();
            for round in 1..=cycles {
                let refit = start
                    .state
                    .as_ref()
                    .map(|state| fit_phase_fractions(&next, state))
                    .transpose()?;
                let score = refit.as_ref().map(|f| f.evaluation.score);
                let retained = score.is_some_and(|s| s < best_score);
                history.push(json!({"report":start.report, "score":score,
                    "fractions":refit.as_ref().map(|f| &f.fractions), "retained":retained}));
                let Some(fit) = refit.filter(|_| retained) else {
                    break;
                };
                best_score = fit.evaluation.score;
                // Keep the electronic reference, displacement origin and seed
                // fixed. Only the phase fractions change between proposals.
                for (s, &weight) in next.structures.iter_mut().zip(&fit.fractions) {
                    s.weight = weight;
                }
                best = Some((start, fit));
                if round == cycles
                    || settings
                        .stopping
                        .target_score
                        .is_some_and(|t| best_score <= t)
                {
                    break;
                }
                let session = RmcSession::new(&next, &settings, &mut calc)?;
                start = session.prepare_gradient(&gradient, &mut calc)?.fit(seed)?;
            }
            let improved = best.is_some();
            let (coordinates, refit) = best.unzip();
            if let Some(fit) = &refit {
                accepted.push(fit.fractions.clone());
            }
            eprintln!(
                "Start {}/{} · {} cycles · mixture improved {improved}",
                i + 1,
                count,
                history.len()
            );
            starts.push(
                json!({"seed":seed,"coordinates":coordinates, "refit":refit, "improved":improved,
                "cycles":history}),
            );
            // Each start retained only strict decreases in the exact refitted
            // score. Ties across starts keep the earlier geometry.
            if best_score < library_score {
                let state = coordinates
                    .and_then(|start| start.state)
                    .ok_or("retained phase fit has no checked state")?;
                library_score = best_score;
                library_seed = Some(seed);
                library_components = state.component_chi;
                library_structures = state.structures;
            }
        }
    }
    let total_seconds = timer.elapsed().as_secs_f64();
    let summaries: Vec<_> = (0..problem.structures.len())
        .map(|i| {
            if accepted.is_empty() {
                return Value::Null;
            }
            let n = accepted.len() as f64;
            let mean = accepted.iter().map(|w| w[i]).sum::<f64>() / n;
            let variance = accepted.iter().map(|w| (w[i] - mean).powi(2)).sum::<f64>() / n;
            json!({"mean":mean,"std_dev":variance.sqrt()})
        })
        .collect();
    let labels: Vec<_> = if builtin {
        DEMO_PHASES.iter().map(|s| (*s).to_owned()).collect()
    } else {
        (1..=components).map(|i| format!("phase-{i}")).collect()
    };
    let mut output = json!({
        "version":env!("CARGO_PKG_VERSION"),"refeff_version":REFEFF_VERSION,
        "input":args[0],"truth":truth,"initial_score":initial.evaluation.score,
        "fixed_geometry":fixed,"coordinate_weights":coordinate_weights,
        "max_cycles":cycles, "gradient_paths": (count > 0).then_some(gradient.paths),
        "fixed_seconds":fixed_seconds,"total_seconds":total_seconds,
        "accepted":accepted.len(),"fraction_statistics":summaries,
    });
    output["starts"] = Value::Array(starts);
    output["phase_library"] = Value::Array(phase_library(
        &problem.datasets,
        absorber_z,
        library_components,
        &labels,
        library_seed,
        &library_structures,
    ));
    serde_json::to_writer(std::io::stdout().lock(), &output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_applies_each_dataset_amplitude_once_and_preserves_phase_order() {
        let dataset = |s02| {
            RmcDataset::from(ExafsDataset {
                name: "Cu".into(),
                edge: Edge::K,
                absorbers: vec![0],
                k: vec![3., 4.],
                chi: vec![0.; 2],
                sigma: vec![1.; 2],
                weight: 2.,
                kweight: 2,
                s02,
                delta_e0: 0.,
            })
        };
        let mut datasets = [dataset(0.5), dataset(0.75)];
        datasets[1].absorbers_by_structure = vec![vec![1], vec![1, 0]];
        let geometries = [1., 2.].map(|x| WeightedStructure {
            configuration: Configuration {
                atoms: vec![
                    Atom {
                        atomic_number: 29,
                        position: [0.; 3],
                    },
                    Atom {
                        atomic_number: 29,
                        position: [x, 0., 0.],
                    },
                ],
                cell: None,
            },
            weight: 0.5,
            movable_atoms: None,
        });
        let components = vec![vec![vec![0.25, -0.5], vec![0., 0.125]]; 2];
        let labels = ["metal".to_string(), "oxide".to_string()];
        let mut fixed = phase_library(
            &datasets,
            29,
            components.clone(),
            &labels,
            None,
            &geometries,
        );
        let structures = fixed[0]
            .as_object_mut()
            .unwrap()
            .remove("structures")
            .unwrap();
        assert_eq!(
            structures[1]["configuration"],
            json!(geometries[1].configuration)
        );
        assert_eq!(structures[1]["absorbers"], json!([0]));
        assert_eq!(fixed[1]["structures"][1]["absorbers"], json!([1, 0]));
        assert_eq!(
            fixed[0],
            json!({"k":[3.,4.], "spectra":[[0.125,-0.25],[0.,0.0625]],
            "labels":labels, "seeds":[null,null], "absorber_z":29, "edge":"K", "name":"Cu"})
        );
        assert_eq!(
            fixed[1]["spectra"],
            json!([[0.1875, -0.375], [0., 0.09375]])
        );
        let fitted = phase_library(&datasets, 29, components, &labels, Some(7), &geometries);
        assert!(fitted.iter().all(|d| d["seeds"] == json!([7, 7])));
        assert_eq!(fitted[0]["structures"][0]["seed"], 7);
    }
}
