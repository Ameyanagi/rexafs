//! Run independent gradient fits from one reference per structural hypothesis.
//! Put `--all-paths` before the input for derivatives of multiple-scattering
//! paths. The initial path derivatives are shared and timed as setup.
//! Each seed perturbs movable coordinates with the requested standard deviation
//! in Å before the displacement cap. Shell bounds in Å include the lower bound
//! and exclude the upper bound. See `doc/rmc-gradient.md` for the score check.
//! The spread across accepted fits measures sensitivity to the starting point.
//! Optionally supply paired fit and validation spectra after the shell bounds
//! to measure sensitivity to the data, keeping the starting seeds fixed.
//! The single `phase_library` entry lists alternative predictions in manifest
//! order. It uses the best fully checked fit to the original data for each
//! hypothesis, or the reference with a null seed. χ(k) includes S₀² on the
//! original grid in Å⁻¹. Use independent observations with matching calibration
//! for subsequent comparisons. The alternatives need not coexist as phases.
//! Each library column includes the exact winning geometry and absorber indices
//! in `structures`. Use `rmc_posterior --structures DIR` to export the models.
//! New fits differentiate pairs and triangles. Pass `--single` first for
//! the radial model used in 0.2.18, or `--important-paths` for screening.
//! The saved radius and leg limits still govern the full score.
#[path = "rmc_input/digest.rs"]
mod digest;
mod rmc_input;
#[path = "rmc_input/structure.rs"]
mod structure;
#[path = "rmc_input/uncertainty.rs"]
mod uncertainty;
use digest::sha256;
use rexafs::rmc::{
    gradient_statistics, AccelerationSettings, EnsembleProblem, ExafsCalculator, GradientSettings,
    PreparedRefeffCalculator, RefeffOptions, RmcSession, SessionSettings, REFEFF_VERSION,
};
use rmc_input::Request;
use serde_json::{from_value, json, Value};
use std::{collections::HashSet, error::Error, fs, time::Instant};

const USAGE: &str =
    "usage: rmc_ensemble [--single|--single-double|--important-paths|--all-paths] INPUT.json START_COUNT FIRST_SEED JITTER_ANGSTROM [SHELL_MIN SHELL_MAX [PAIRS.json]]";

struct Hypothesis {
    label: String,
    problem: EnsembleProblem,
    settings: SessionSettings,
    calculator: RefeffOptions,
    acceleration: AccelerationSettings,
    absorbers: usize,
    absorber_z: u8,
}

fn hypotheses(input: &mut Value) -> Result<Vec<Hypothesis>, Box<dyn Error>> {
    let rows = if input.get("request").is_some() {
        if input.get("mode").is_some() || input.get("hypotheses").is_some() {
            return Err("provide either a single request or a comparison manifest".into());
        }
        input["mode"] = json!("single");
        vec![json!({"label":"single", "request":input["request"].take()})]
    } else {
        let rows: Vec<Value> = from_value(
            input
                .get_mut("hypotheses")
                .ok_or("expected a request or hypotheses")?
                .take(),
        )?;
        if !matches!(input["mode"].as_str(), Some("alloy" | "nanoparticle")) || rows.len() < 2 {
            return Err("expected alloy or nanoparticle mode and at least two hypotheses".into());
        }
        rows
    };

    let mut labels = HashSet::new();
    let mut reference: Option<(_, [usize; 256], usize)> = None;
    let mut jobs = Vec::new();
    for mut row in rows {
        let label = row["label"].as_str().unwrap_or("").trim().to_owned();
        if label.is_empty() || !labels.insert(label.clone()) {
            return Err(format!("blank or duplicate hypothesis label {label:?}").into());
        }
        let Request {
            problem,
            settings,
            calculator,
            mut acceleration,
        } = Request::parse(row["request"].take(), false).map_err(|e| format!("{label}: {e}"))?;
        let ([structure], [data]) = (problem.structures.as_slice(), problem.datasets.as_slice())
        else {
            return Err(format!("{label}: expected one structure and one spectrum").into());
        };
        let config = &structure.configuration;
        config.validate().map_err(|e| format!("{label}: {e}"))?;
        if input["mode"] == "nanoparticle" && config.cell.is_some() {
            return Err(format!("{label}: a nanoparticle must have no periodic cell").into());
        }
        let sites = match data.absorbers_by_structure.as_slice() {
            [] => &data.exafs.absorbers,
            [sites] => sites,
            _ => return Err(format!("{label}: expected one absorber list").into()),
        };
        let element = |i: &usize| config.atoms.get(*i).map(|a| a.atomic_number);
        let z = sites
            .first()
            .and_then(element)
            .ok_or_else(|| format!("{label}: expected at least one valid absorber site"))?;
        let mut seen = HashSet::new();
        if sites
            .iter()
            .any(|i| element(i) != Some(z) || !seen.insert(i))
        {
            return Err(format!("{label}: expected distinct absorber sites of one element").into());
        }
        let absorbers = sites.len();
        if input["mode"] != "single" {
            let n = config.atoms.len();
            let mut counts = [0usize; 256];
            for atom in &config.atoms {
                counts[atom.atomic_number as usize] += 1;
            }
            if absorbers != counts[z as usize] {
                return Err(format!(
                    "{label}: select every absorber of atomic number {z} for comparison"
                )
                .into());
            }
            // The same index can identify a different site in each hypothesis.
            let rules = &settings.constraints;
            if !rules.bonds.is_empty()
                || !rules.coordination.is_empty()
                || !rules.msd.is_empty()
                || !rules.path_distributions.is_empty()
            {
                return Err(
                    format!("{label}: comparisons cannot use site-indexed restraints").into(),
                );
            }
            let all_sites = |indices: &mut [usize]| {
                indices.sort_unstable();
                indices.iter().copied().eq(0..n)
            };
            // Compare policies on a copy. Every hypothesis receives the same CLI seeds.
            let mut policy = settings.clone();
            policy.moves.seed = 0;
            // An empty session list moves all sites. An empty structure override fixes them.
            let movable = &mut policy.moves.movable_atoms;
            if let Some(indices) = &structure.movable_atoms {
                movable.clone_from(indices);
            }
            if (structure.movable_atoms.is_some() || !movable.is_empty()) && !all_sites(movable) {
                return Err(format!("{label}: all sites must be movable for comparison").into());
            }
            movable.clear();
            for group in &mut policy.proposals.collective {
                if group.structure != 0 || !all_sites(&mut group.atoms) {
                    return Err(format!(
                        "{label}: collective proposals must cover all sites for comparison"
                    )
                    .into());
                }
                group.atoms.clear();
            }
            // Compare the experiment and its processing with site selections
            // removed. This retains k, edge, S₀² and ΔE₀ for the shared library.
            let mut observation = serde_json::to_value(data)?;
            observation["exafs"]["absorbers"].take();
            observation["absorbers_by_structure"].take();
            if data.source.is_some() {
                observation["source"]["options"]["absorbers"].take();
            }
            let comparison = (
                observation,
                policy,
                calculator.clone(),
                acceleration.clone(),
                z,
            );
            if let Some((first, first_counts, first_n)) = &reference {
                if &comparison != first {
                    return Err(format!("{label}: the observation, absorber element, settings or calculator differ from the first hypothesis").into());
                }
                if input["mode"] == "alloy"
                    && counts.map(|c| c * first_n) != first_counts.map(|c| c * n)
                {
                    return Err(format!(
                        "{label}: alloy composition differs from the first hypothesis"
                    )
                    .into());
                }
            } else {
                reference = Some((comparison, counts, n));
            }
        }
        acceleration.max_contexts = acceleration.max_contexts.max(absorbers);
        jobs.push(Hypothesis {
            label,
            problem,
            settings,
            calculator,
            acceleration,
            absorbers,
            absorber_z: z,
        });
    }
    Ok(jobs)
}

fn main() -> Result<(), Box<dyn Error>> {
    let (paths, args) = rmc_input::gradient_args();
    if !matches!(args.len(), 4 | 6 | 7) {
        return Err(USAGE.into());
    }
    let count: usize = args[1].parse()?;
    let first_seed: u64 = args[2].parse()?;
    if count == 0 || first_seed.checked_add((count - 1) as u64).is_none() {
        return Err("expected at least one start and seeds in the u64 range".into());
    }
    let gradient = GradientSettings {
        paths: paths.unwrap_or_default(),
        jitter: args[3].parse()?,
        ..Default::default()
    };
    gradient.validate()?;
    let shell = if args.len() >= 6 {
        let (lo, hi): (f64, f64) = (args[4].parse()?, args[5].parse()?);
        if !(0. <= lo && lo < hi && hi.is_finite()) {
            return Err("expected finite shell bounds with 0 <= min < max in Å".into());
        }
        Some([lo, hi])
    } else {
        None
    };
    let bytes = fs::read(&args[0])?;
    let mut input: Value = serde_json::from_slice(&bytes)?;
    let jobs = hypotheses(&mut input)?;
    let data = &jobs[0].problem.datasets[0].exafs;
    let pairs = args
        .get(6)
        .map(|path| uncertainty::read(path, &data.k))
        .transpose()?;
    let mut library = json!({
        "k":data.k, "edge":data.edge, "name":data.name, "absorber_z":jobs[0].absorber_z,
    });
    let mut spectra = Vec::new();
    let mut structures = Vec::new();
    let mut labels = Vec::new();
    let mut winning_seeds = Vec::new();
    let mut results = Vec::new();
    let mut uncertainty = Vec::new();
    let seeds = first_seed..=first_seed + (count - 1) as u64;
    for job in jobs {
        let label = &job.label;
        let config = &job.problem.structures[0].configuration;
        eprintln!("{label} preparing {} absorbers", job.absorbers);
        let timer = Instant::now();
        let mut calculator =
            PreparedRefeffCalculator::new(job.calculator, vec![config.clone()], job.acceleration)?;
        let session = RmcSession::new(&job.problem, &job.settings, &mut calculator)?;
        let mut prepared = session.prepare_gradient(&gradient, &mut calculator)?;
        let setup_seconds = timer.elapsed().as_secs_f64();
        eprintln!("{label} setup {setup_seconds:.3}s");
        let mut starts = Vec::new();
        let mut start_seconds = Vec::new();
        for (i, seed) in seeds.clone().enumerate() {
            let timer = Instant::now();
            let fit = prepared.fit(seed)?;
            let seconds = timer.elapsed().as_secs_f64();
            eprintln!(
                "{label} {}/{count} seed {seed} {:?} {seconds:.3}s",
                i + 1,
                fit.report.outcome
            );
            start_seconds.push(seconds);
            starts.push(fit);
        }
        let fit_seconds: f64 = start_seconds.iter().sum();
        let statistics = gradient_statistics(session.problem(), &starts, shell)?;
        // Only accepted starts carry states. Preserve the first minimum and
        // export the fully scaled prediction before any paired-data refits.
        let mut best = session.initial();
        let mut winner = None;
        for start in &starts {
            if let Some(state) = &start.state {
                if state.evaluation.score < best.evaluation.score {
                    best = state;
                    winner = Some(start.seed);
                }
            }
        }
        spectra.push(json!(best.evaluation.datasets[0].chi));
        let dataset = &job.problem.datasets[0];
        structures.push(structure::LibraryStructure {
            label: label.clone(),
            seed: winner,
            configuration: best.structures[0].configuration.clone(),
            absorbers: dataset
                .absorbers_by_structure
                .first()
                .unwrap_or(&dataset.exafs.absorbers)
                .clone(),
        });
        winning_seeds.push(winner);
        let mut paired_seconds = 0.;
        if let (Some(pairs), Some(shell)) = (&pairs, shell) {
            let timer = Instant::now();
            let rows = uncertainty::fit(&session, &mut prepared, seeds.clone(), shell, pairs)?;
            paired_seconds = timer.elapsed().as_secs_f64();
            eprintln!(
                "{label} {} paired spectra in {paired_seconds:.3}s",
                rows.len()
            );
            uncertainty.push(uncertainty::ResultSet {
                label: label.clone(),
                atoms: config.atoms.len(),
                seconds: paired_seconds,
                rows,
            });
        }
        results.push(json!({
            "label": label, "atoms": config.atoms.len(), "absorbers": job.absorbers,
            "calculator_identity": calculator.identity(),
            "initial_score": session.initial().evaluation.score,
            "setup_seconds": setup_seconds, "start_seconds": start_seconds,
            "fit_seconds": fit_seconds, "paired_seconds": paired_seconds,
            "total_seconds": setup_seconds + fit_seconds + paired_seconds,
            "stats": calculator.stats(), "starts": starts, "statistics": statistics,
        }));
        labels.push(job.label);
    }
    library["labels"] = json!(labels);
    library["seeds"] = json!(winning_seeds);
    library["spectra"] = Value::Array(spectra);
    library["structures"] = json!(structures);
    let summary =
        pairs.map(|p| uncertainty::summary(p, uncertainty, input["mode"] == "nanoparticle"));
    let mut output = json!({
        "version": env!("CARGO_PKG_VERSION"), "refeff_version": REFEFF_VERSION,
        "input": args[0], "input_sha256": sha256(&bytes),
        "mode": input["mode"], "truth": input["truth"],
        "start_count": count, "first_seed": first_seed,
        "gradient_paths": gradient.paths, "jitter_angstrom": gradient.jitter, "max_steps": gradient.max_steps,
        "shell_angstrom": shell, "uncertainty": summary,
    });
    output["hypotheses"] = Value::Array(results);
    output["phase_library"] = Value::Array(vec![library]);
    serde_json::to_writer(std::io::stdout().lock(), &output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Value {
        let row = |label: &str, elements: &[u8], sites: &[usize]| {
            let atoms: Vec<_> = elements
                .iter()
                .enumerate()
                .map(|(i, z)| json!({"atomic_number":z, "position":[2*i,0,0]}))
                .collect();
            json!({"label":label, "request":{
                "problem":{
                    "structures":[{"configuration":{"atoms":atoms,"cell":null},"weight":1}],
                    "datasets":[{"exafs":{"name":"Cu","edge":"K","absorbers":sites,
                        "k":[2,3],"chi":[0,0],"sigma":[1,1],"weight":1,"kweight":0,
                        "s02":1,"delta_e0":0},"objective":"K","absorbers_by_structure":[]}]
                },
                "settings":{}, "calculator":{}, "catalogue":{}
            }})
        };
        json!({"mode":"alloy","hypotheses":[row("A", &[29,28], &[0]),
                                              row("B", &[28,29,28,29], &[1,3])]})
    }

    #[test]
    fn allows_equal_composition_with_different_atom_and_absorber_counts() {
        let mut input = manifest();
        let data = &mut input["hypotheses"][1]["request"]["problem"]["datasets"][0];
        data["exafs"]["absorbers"] = json!([0]);
        data["absorbers_by_structure"] = json!([[1, 3]]);
        let jobs = hypotheses(&mut input).unwrap();
        assert_eq!(jobs[1].absorbers, 2);
        assert_eq!(jobs[1].absorber_z, 29);
    }

    #[test]
    fn comparisons_require_all_absorbers_but_single_requests_allow_subsets() {
        for mode in ["alloy", "nanoparticle"] {
            let mut input = manifest();
            input["mode"] = json!(mode);
            let request = &mut input["hypotheses"][1]["request"];
            let data = &mut request["problem"]["datasets"][0];
            if mode == "alloy" {
                data["exafs"]["absorbers"] = json!([1]);
            } else {
                data["absorbers_by_structure"] = json!([[3]]);
            }
            let mut single = json!({"request":request});
            single["request"]["settings"]["moves"] = json!({"movable_atoms":[0]});
            assert_eq!(hypotheses(&mut single).unwrap()[0].absorbers, 1);
            let error = hypotheses(&mut input).err().unwrap();
            assert!(
                error.to_string().contains("B: select every absorber"),
                "{error}"
            );
        }
    }

    #[test]
    fn compares_all_site_selections_without_changing_the_requests() {
        let mut input = manifest();
        for (i, indices) in [json!([1, 0]), json!([3, 2, 1, 0])].into_iter().enumerate() {
            let request = &mut input["hypotheses"][i]["request"];
            request["settings"]["constraints"] =
                json!({"displacements":[{"element":29,"maximum":0.1}]});
            request["settings"]["proposals"] = json!({"collective":[{
                "structure":0, "atoms":indices, "step_size":0.01, "weight":1, "independent":true
            }]});
            if i == 1 {
                request["settings"]["moves"] = json!({"movable_atoms":[0]});
                request["problem"]["structures"][0]["movable_atoms"] = indices;
            }
        }
        let jobs = hypotheses(&mut input).unwrap();
        assert_eq!(jobs[1].settings.proposals.collective[0].atoms, [3, 2, 1, 0]);
        assert_eq!(jobs[1].settings.moves.movable_atoms, [0]);
    }

    #[test]
    fn identical_site_indices_do_not_establish_comparability() {
        for (settings, reason) in [
            (
                json!({"moves":{"movable_atoms":[0]}}),
                "all sites must be movable",
            ),
            (
                json!({"constraints":{"bonds":[{"structure":0,"atoms":[0,1],"target":2,"strength":1}]}}),
                "site-indexed restraints",
            ),
            (
                json!({"proposals":{"collective":[{"structure":0,"atoms":[0],"step_size":0.01,
                "weight":1,"independent":true}]}}),
                "collective proposals",
            ),
        ] {
            let mut input = manifest();
            for row in input["hypotheses"].as_array_mut().unwrap() {
                row["request"]["settings"] = settings.clone();
            }
            let error = hypotheses(&mut input).err().unwrap();
            assert!(error.to_string().contains(reason), "{error}");
        }
        for indices in [json!([]), json!([0]), json!([0, 0]), json!([0, 2])] {
            let mut input = manifest();
            input["hypotheses"][0]["request"]["problem"]["structures"][0]["movable_atoms"] =
                indices;
            let error = hypotheses(&mut input).err().unwrap();
            assert!(
                error.to_string().contains("all sites must be movable"),
                "{error}"
            );
        }
    }

    #[test]
    fn rejects_incomparable_hypotheses_before_preparation() {
        for (field, value) in [
            ("/problem/datasets/0/exafs/k/0", json!(1.9)),
            ("/problem/datasets/0/exafs/edge", json!("L3")),
            ("/problem/datasets/0/exafs/s02", json!(0.85)),
            ("/problem/datasets/0/exafs/delta_e0", json!(0.2)),
            ("/problem/datasets/0/exafs/chi/0", json!(0.1)),
            ("/problem/datasets/0/exafs/sigma/1", json!(2)),
            ("/problem/datasets/0/exafs/absorbers", json!([0, 2])),
            (
                "/problem/structures/0/configuration/atoms/0/atomic_number",
                json!(30),
            ),
            ("/settings", json!({"moves":{"max_displacement":0.1}})),
            ("/calculator", json!({"kmax":12})),
            ("/catalogue", json!({"max_paths":123})),
        ] {
            let mut input = manifest();
            *input["hypotheses"][1]["request"]
                .pointer_mut(field)
                .unwrap() = value;
            let error = hypotheses(&mut input).err().unwrap();
            assert!(error.to_string().contains("B:"), "{field}: {error}");
        }
    }

    #[test]
    fn nanoparticles_must_be_finite() {
        let mut input = manifest();
        input["mode"] = json!("nanoparticle");
        assert_eq!(hypotheses(&mut input.clone()).unwrap().len(), 2);
        input["hypotheses"][1]["request"]["problem"]["structures"][0]["configuration"]["cell"] =
            json!([[10, 0, 0], [0, 10, 0], [0, 0, 10]]);
        assert!(hypotheses(&mut input)
            .err()
            .unwrap()
            .to_string()
            .contains("periodic"));
    }
}
