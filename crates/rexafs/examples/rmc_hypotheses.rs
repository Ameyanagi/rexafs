//! Generate competing structural hypotheses for a synthetic Cu K-edge fit.
//!
//! This example writes one JSON manifest to standard output. Run
//! `cargo run --release -p rexafs --features refeff-runner --example rmc_hypotheses -- alloy`
//! or replace `alloy` with `nanoparticle`. No external data files are needed.
//! An optional second argument selects the generating label. For an alloy,
//! use `Cu8Pd24-ordered` (default) or `Cu8Pd24-random`.
//! Use `swaps [LABEL]` to add `Cu8Pd24-swapped`, which exchanges a Cu
//! corner with one neighboring Pd face center while preserving composition.
//! Each decoration has its own absorber list and electronic potentials.
//! Use `sizes [LABEL]` for a nanoparticle manifest with two motifs per size.
//! The default generating label is `Cu13-cuboctahedron`. Alternatives are
//! `Cu13-icosahedron`, `Cu19-octahedron` and `Cu19-double-icosahedron`.
//! The label selects only the origin of the synthetic data. All four
//! hypotheses remain in the same order for every recovery trial.
//! Put `--four-legs` before the mode to score paths up to four legs at
//! 5.6 Å effective radius. The default uses three legs at 4.1 Å.
//!
//! These are ideal, unrelaxed coordinates. Counting neighbors within 3 Å,
//! surface atoms have five neighbors in the cuboctahedron, four or seven
//! in the octahedron, six in the icosahedron and six or eight in the double
//! icosahedron. Each interior atom has twelve neighbors. The construction
//! and coordination checks below describe these particular fixtures.
//! Pentagon diagonals are about 4.14 Å, close enough to the 4.1 Å path
//! cutoff for disorder to move single-scattering paths across the boundary.
//!
//! All alloy models have eight Cu absorbers in a periodic 32-site cell. The finite
//! particles have 13 and 19 absorbers. Each spectrum is the mean over all Cu
//! sites. Every candidate in a group fits the same dimensionless χ(k) using
//! the mean squared k²-weighted residual over 3–10 Å⁻¹ and unit noise scales.
//! Each hypothesis pins its electronic inputs to its own ideal reference.
//! The generating reference also supplies the potentials for the displaced
//! truth, so this is a model-recovery exercise with no experimental noise.
//! The illustrative lattice constants and uniform offsets imply no temperature
//! or claim about a measured sample. See `doc/rmc.md` for scoring conventions.
use rexafs::rmc::*;
use rexafs::structure::Edge;
use serde_json::json;
use std::{env, f64::consts::PI, io, ops::RangeInclusive};

const CU: u8 = 29;
const PD: u8 = 46;
const CU_LATTICE: f64 = 3.615;
const DECORATION_SEED: u64 = 104_729;
const TRUTH_SEED: u64 = 71_903;
const HALF_WIDTH: f64 = 0.035;
const BOUND: f64 = 0.12;
const USAGE: &str = "usage: rmc_hypotheses [--four-legs] {alloy|swaps|nanoparticle|sizes} [LABEL]";

type Hypothesis = (&'static str, Configuration);

// In half-lattice units, the face-centered cubic sites have even coordinate sum.
fn fcc(
    axis: RangeInclusive<i32>,
    lattice: f64,
    element: impl Fn([i32; 3]) -> Option<u8>,
) -> Vec<Atom> {
    let mut atoms = Vec::new();
    for x in axis.clone() {
        for y in axis.clone() {
            for z in axis.clone() {
                let site = [x, y, z];
                if (x + y + z) % 2 == 0 {
                    if let Some(atomic_number) = element(site) {
                        atoms.push(Atom {
                            atomic_number,
                            position: site.map(|i| f64::from(i) * lattice / 2.),
                        });
                    }
                }
            }
        }
    }
    atoms
}

fn references(mode: &str) -> Result<[Hypothesis; 2], Box<dyn std::error::Error>> {
    match mode {
        "alloy" => {
            // Cu on the corners and Pd on the faces of 2 × 2 × 2 conventional cells.
            let a = 3.76;
            let side = 2. * a;
            let ordered = Configuration {
                atoms: fcc(0..=3, a, |p| {
                    Some(if p.iter().all(|i| i % 2 == 0) { CU } else { PD })
                }),
                cell: Some([[side, 0., 0.], [0., side, 0.], [0., 0., side]]),
            };
            let mut host = ordered.clone();
            for atom in &mut host.atoms {
                atom.atomic_number = PD;
            }
            let random = seeded_substitution(&host, PD, CU, 8, DECORATION_SEED)?.configuration;
            Ok([("Cu8Pd24-ordered", ordered), ("Cu8Pd24-random", random)])
        }
        "nanoparticle" => {
            // Truncating the six axial vertices gives the smaller cuboctahedron.
            let particle = |limit| Configuration {
                atoms: fcc(-2..=2, CU_LATTICE, |p| {
                    (p.iter().map(|i| i * i).sum::<i32>() <= limit).then_some(CU)
                }),
                cell: None,
            };
            Ok([
                ("Cu13-cuboctahedron", particle(2)),
                ("Cu19-octahedron", particle(4)),
            ])
        }
        _ => Err(USAGE.into()),
    }
}

// Match the regular icosahedron's edge to the fcc nearest-neighbor distance.
// Its two pentagons lie at ±R/√5 and have radius 2R/√5 for circumradius R.
// For Cu19, place two centers R apart and merge their facing pentagons
// midway. The five shared sites plus both centers form a pentagonal
// bipyramid. This geometric compromise gives Cu–Cu contacts of 2.43–2.67 Å.
fn icosahedron(double: bool) -> Configuration {
    let edge = CU_LATTICE / 2_f64.sqrt();
    let radius = edge * (10. + 2. * 5_f64.sqrt()).sqrt() / 4.;
    let height = radius / 5_f64.sqrt();
    let center = if double { radius / 2. } else { 0. };
    let copper = |position| Atom {
        atomic_number: CU,
        position,
    };
    let ring = |z, phase| {
        (0..5).map(move |n| {
            let angle: f64 = phase + 2. * PI * f64::from(n) / 5.;
            copper([2. * height * angle.cos(), 2. * height * angle.sin(), z])
        })
    };
    let mut atoms = Vec::new();
    if double {
        atoms.extend(ring(0., 0.));
    } else {
        atoms.push(copper([0.; 3]));
    }
    for sign in [-1., 1.] {
        if double {
            atoms.push(copper([0., 0., sign * center]));
        }
        atoms.push(copper([0., 0., sign * (center + radius)]));
        // Stagger adjacent pentagons by half a vertex interval.
        let phase = if double || sign > 0. { PI / 5. } else { 0. };
        atoms.extend(ring(sign * (center + height), phase));
    }
    Configuration { atoms, cell: None }
}

fn select_cases(
    mode: &str,
    generator: Option<&str>,
) -> Result<(Vec<Hypothesis>, usize), Box<dyn std::error::Error>> {
    let cases = if mode == "sizes" {
        let [small, large] = references("nanoparticle")?;
        vec![
            small,
            ("Cu13-icosahedron", icosahedron(false)),
            large,
            ("Cu19-double-icosahedron", icosahedron(true)),
        ]
    } else if mode == "swaps" {
        let [ordered, random] = references("alloy")?;
        // Sites 0 and 2 in fcc() are (0,0,0) and (0,1,1) in half cells.
        let swapped = ordered.1.swapped_species(0, 2)?;
        vec![ordered, ("Cu8Pd24-swapped", swapped), random]
    } else {
        references(mode)?.into()
    };
    let label = generator.unwrap_or(cases[0].0);
    let index = cases
        .iter()
        .position(|(name, _)| *name == label)
        .ok_or_else(|| format!("unknown {mode} hypothesis {label:?}"))?;
    Ok((cases, index))
}

fn problem(configuration: Configuration, chi: Vec<f64>) -> EnsembleProblem {
    let absorbers = configuration
        .atoms
        .iter()
        .enumerate()
        .filter_map(|(i, a)| (a.atomic_number == CU).then_some(i))
        .collect();
    let data = ExafsDataset {
        name: "Synthetic Cu K".into(),
        absorbers,
        edge: Edge::K,
        k: (30..=100).map(|i| f64::from(i) / 10.).collect(),
        sigma: vec![1.; chi.len()],
        chi,
        weight: 1.,
        kweight: 2,
        s02: 1.,
        delta_e0: 0.,
    };
    EnsembleProblem::single(configuration, data.into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1).peekable();
    // Keep the historical three-leg examples reproducible. A wider catalogue
    // is essential here, since a 4.1 Å cutoff excludes Cu four-leg paths.
    let four = args.next_if(|s| s == "--four-legs").is_some();
    let invocation = args.next().ok_or(USAGE)?;
    let (cases, generating_index) = select_cases(&invocation, args.next().as_deref())?;
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    let mode = match invocation.as_str() {
        "sizes" => "nanoparticle",
        "swaps" => "alloy",
        other => other,
    };
    let options = RefeffOptions {
        cluster_radius: if four { 6. } else { 4.5 },
        path_radius: if four { 5.6 } else { 4.1 },
        max_legs: if four { 4 } else { 3 },
        path_criteria: [0.; 2],
        kmax: 12.,
        ..Default::default()
    };
    let acceleration = AccelerationSettings {
        catalogue: PathCatalogueSettings {
            radius: options.path_radius,
            max_legs: usize::from(options.max_legs),
            displacement: BOUND,
            ..Default::default()
        },
        reuse_electronic_inputs: true,
        workers: 4,
        parallel_paths: true,
        max_total_paths: 100_000,
        ..Default::default()
    };
    let settings = SessionSettings {
        moves: RmcSettings {
            steps: 10_000,
            seed: 20_260_918,
            step_size: 0.02,
            temperature: 0.0001,
            min_distance: 2.,
            max_displacement: Some(BOUND),
            movable_atoms: vec![],
        },
        ..Default::default()
    }
    .with_auto_moves();

    let (label, reference) = &cases[generating_index];
    let indices: Vec<_> = (0..reference.atoms.len()).collect();
    let truth = seeded_disorder(reference, &indices, HALF_WIDTH, TRUTH_SEED)?;
    let mut calc = PreparedRefeffCalculator::new(
        options.clone(),
        vec![reference.clone()],
        acceleration.clone(),
    )?;
    // A zero placeholder supplies only the measurement grid for the forward pass.
    let forward = evaluate_ensemble(&problem(truth.clone(), vec![0.; 71]), &settings, &mut calc)?;
    let target = &forward.evaluation.datasets[0].chi;
    let mut hypotheses = Vec::new();
    for (name, configuration) in &cases {
        let model = problem(configuration.clone(), target.clone());
        hypotheses.push(json!({
            "label": name,
            "absorber_count": model.datasets[0].exafs.absorbers.len(),
            "request": {
                "problem": model, "settings": settings, "calculator": options,
                "catalogue": acceleration.catalogue,
                "reuse_electronic_inputs": acceleration.reuse_electronic_inputs,
                "workers": acceleration.workers, "parallel_paths": acceleration.parallel_paths,
                "max_total_paths": acceleration.max_total_paths,
            }
        }));
    }
    serde_json::to_writer(
        io::stdout().lock(),
        &json!({
            "mode": mode,
            "truth": {
                "label": label, "configuration": truth,
                "model": format!("Exact prepared Cu K through {} legs, fixed electronic inputs from the ideal generating hypothesis", options.max_legs),
                "max_legs": options.max_legs, "path_radius": options.path_radius,
                "disorder_seed": TRUTH_SEED, "uniform_half_width_angstrom_per_axis": HALF_WIDTH,
                "random_alloy_seed": (mode == "alloy").then_some(DECORATION_SEED),
            },
            "hypotheses": hypotheses
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_alloy_preserves_cell_composition_and_sites() {
        let cases = references("alloy").unwrap();
        assert_eq!(cases, references("alloy").unwrap());
        for (i, (label, _)) in cases.iter().enumerate() {
            let (again, index) = select_cases("alloy", Some(label)).unwrap();
            assert_eq!(again.as_slice(), cases.as_slice());
            assert_eq!(index, i);
        }
        assert!(select_cases("alloy", Some("Cu13-cuboctahedron")).is_err());
        let [(_, ordered), (_, random)] = cases;
        assert_ne!(ordered.atoms, random.atoms);
        assert!(ordered.cell.is_some());
        assert_eq!(ordered.cell, random.cell);
        for (a, b) in ordered.atoms.iter().zip(&random.atoms) {
            assert_eq!(a.position, b.position);
        }
        for crystal in [ordered, random] {
            assert_eq!(crystal.atoms.len(), 32);
            assert_eq!(
                crystal
                    .atoms
                    .iter()
                    .filter(|a| a.atomic_number == PD)
                    .count(),
                24
            );
            assert_eq!(
                problem(crystal, vec![0.; 71]).datasets[0]
                    .exafs
                    .absorbers
                    .len(),
                8
            );
        }
    }

    #[test]
    fn neighboring_swap_reselects_the_absorbers_and_is_reversible() {
        let (cases, index) = select_cases("swaps", Some("Cu8Pd24-swapped")).unwrap();
        assert_eq!(index, 1);
        let ordered = &cases[0].1;
        let swapped = &cases[1].1;
        assert_eq!(swapped.atoms[0].atomic_number, PD);
        assert_eq!(swapped.atoms[2].atomic_number, CU);
        assert_eq!(swapped.atoms[2].position, [0., 1.88, 1.88]);
        assert_eq!(swapped.swapped_species(2, 0).unwrap(), *ordered);
        assert!(ordered.swapped_species(0, 0).is_err());
        assert!(ordered.swapped_species(0, ordered.atoms.len()).is_err());
        let sites = &problem(swapped.clone(), vec![0.; 71]).datasets[0]
            .exafs
            .absorbers;
        assert!(!sites.contains(&0) && sites.contains(&2) && sites.len() == 8);
    }

    #[test]
    fn finite_particles_have_distinct_shells_and_reproducible_disorder() {
        for ((_, c), n) in select_cases("sizes", None)
            .unwrap()
            .0
            .into_iter()
            .zip([13, 13, 19, 19])
        {
            assert!(c.cell.is_none());
            assert_eq!(c.atoms.len(), n);
            let all: Vec<_> = (0..n).collect();
            assert_eq!(
                problem(c.clone(), vec![0.; 71]).datasets[0].exafs.absorbers,
                all
            );
            let truth = seeded_disorder(&c, &all, HALF_WIDTH, TRUTH_SEED).unwrap();
            assert_ne!(truth, c);
            assert_eq!(
                truth,
                seeded_disorder(&c, &all, HALF_WIDTH, TRUTH_SEED).unwrap()
            );
        }
    }

    #[test]
    fn choosing_the_generator_preserves_all_four_hypotheses() {
        let (cases, default) = select_cases("sizes", None).unwrap();
        assert_eq!(default, 0);
        let [small, large] = references("nanoparticle").unwrap();
        assert_eq!(cases[0], small);
        assert_eq!(cases[2], large);
        let labels = [
            "Cu13-cuboctahedron",
            "Cu13-icosahedron",
            "Cu19-octahedron",
            "Cu19-double-icosahedron",
        ];
        assert_eq!(cases.len(), labels.len());
        for (i, label) in labels.into_iter().enumerate() {
            assert_eq!(cases[i].0, label);
            let (again, index) = select_cases("sizes", Some(label)).unwrap();
            assert_eq!(again, cases);
            assert_eq!(index, i);
        }
        assert!(select_cases("sizes", Some("Cu55")).is_err());
        assert!(select_cases("nanoparticle", Some(labels[1])).is_err());
    }

    #[test]
    fn first_shells_are_connected_with_expected_coordination() {
        use std::collections::BTreeMap;
        let (cases, _) = select_cases("sizes", None).unwrap();
        // Map the coordination number to the number of sites with that degree.
        let profiles = [
            BTreeMap::from([(5, 12), (12, 1)]),
            BTreeMap::from([(6, 12), (12, 1)]),
            BTreeMap::from([(4, 6), (7, 12), (12, 1)]),
            BTreeMap::from([(6, 12), (8, 5), (12, 2)]),
        ];
        for ((label, c), expected) in cases.into_iter().zip(profiles) {
            c.validate().unwrap();
            let mut neighbors = vec![Vec::new(); c.atoms.len()];
            for (i, a) in c.atoms.iter().enumerate() {
                for (j, b) in c.atoms[..i].iter().enumerate() {
                    let distance = (0..3)
                        .map(|k| (a.position[k] - b.position[k]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    if distance < 3. {
                        assert!(
                            (2.4..=2.7).contains(&distance),
                            "{label} {i}–{j}: {distance} Å"
                        );
                        neighbors[i].push(j);
                        neighbors[j].push(i);
                    }
                }
            }
            let mut pending = vec![0usize];
            let mut visited = vec![false; c.atoms.len()];
            let mut profile = BTreeMap::new();
            while let Some(i) = pending.pop() {
                if !visited[i] {
                    visited[i] = true;
                    pending.extend(neighbors[i].iter().copied());
                    *profile.entry(neighbors[i].len()).or_insert(0) += 1;
                }
            }
            assert!(visited.into_iter().all(|v| v), "{label}");
            assert_eq!(profile, expected, "{label}");
        }
    }
}
