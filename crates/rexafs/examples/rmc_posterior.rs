//! Compare an independent observation with one or more frozen phase libraries.
//! Usage: rmc_posterior [--structures NEW_DIR] LIBRARY.json OBSERVATION.json [DATASET_INDEX]
//! Writes separate Bayesian and confidence summaries to standard output.
//! With `--structures`, also write a report linking each model to the exact
//! XYZ and Extended XYZ coordinates stored with its predicted spectrum.
//! Set `"particle_numbers": true` in the observation only for finite particles
//! of one element with equal absorption per atom. All sites must contribute.
//! Singleton models give size and shape probabilities. Mixture models give
//! posterior number fractions under the supplied prior on edge fractions.
//! Check standard error for warnings about resolution and fit.
//! See `doc/rmc-gradient.md` for calibration, priors and file formats.
#[path = "rmc_input/digest.rs"]
mod digest;
#[path = "rmc_input/model_export.rs"]
mod model_export;
#[path = "rmc_input/structure.rs"]
mod structure;
use digest::sha256;
use rexafs::rmc::{PhaseEvidence, PhaseModel, PhaseNoise, PhaseVariant, PhaseVariantProbability};
use rexafs::structure::{Edge, Element};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, env, error::Error, fs, path::Path};
use structure::LibraryStructure;

#[derive(Deserialize)]
struct Source {
    phase_library: Vec<Library>,
    #[serde(default)]
    phase_variants: Vec<Alternative>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Alternative {
    prior_weight: f64,
    phase_library: Vec<Library>,
}

#[derive(Deserialize)]
struct Library {
    labels: Vec<String>,
    seeds: Vec<Option<u64>>,
    name: String,
    edge: Edge,
    absorber_z: u8,
    k: Vec<f64>,
    spectra: Vec<Vec<f64>>,
    #[serde(default)]
    structures: Vec<LibraryStructure>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    labels: Vec<String>,
    edge: Edge,
    absorber_z: u8,
    k: Vec<f64>,
    chi: Vec<f64>,
    noise: PhaseNoise,
    models: Vec<PhaseModel>,
    denominator: usize,
    threshold: f64,
    #[serde(default)]
    particle_numbers: bool,
}

fn compare(
    source: &[u8],
    measurement: &[u8],
    index: Option<usize>,
    directory: Option<&Path>,
) -> Result<Value, Box<dyn Error>> {
    let input: Source = serde_json::from_slice(source)?;
    if index.is_none() && input.phase_library.len() != 1 {
        return Err("select a zero-based dataset index for a multi-dataset library".into());
    }
    let index = index.unwrap_or(0);
    let obs: Observation = serde_json::from_slice(measurement)?;
    let mut labels = HashSet::new();
    if !obs
        .labels
        .iter()
        .all(|s| !s.trim().is_empty() && labels.insert(s))
        || Element::from_z(obs.absorber_z).is_none()
    {
        return Err("expected distinct phase labels and a known absorber".into());
    }
    let select = |datasets: Vec<Library>| -> Result<Library, Box<dyn Error>> {
        let library = datasets
            .into_iter()
            .nth(index)
            .ok_or("unknown phase library index")?;
        if obs.labels != library.labels
            || library.labels.len() != library.spectra.len()
            || library.labels.len() != library.seeds.len()
            || library.k != obs.k
            || library.edge != obs.edge
            || library.absorber_z != obs.absorber_z
        {
            return Err(
                "expected matching phase labels, spectrum order, k grid, element and edge".into(),
            );
        }
        if obs.particle_numbers || directory.is_some() {
            if library.structures.len() != library.labels.len() {
                return Err("expected one structure for each prediction. Regenerate the library with rmc_ensemble or rmc_mixture".into());
            }
            for (i, model) in library.structures.iter().enumerate() {
                let config = &model.configuration;
                config.validate()?;
                let mut sites = HashSet::new();
                if model.label != library.labels[i]
                    || model.seed != library.seeds[i]
                    || model.absorbers.is_empty()
                    || !model.absorbers.iter().all(|&site| {
                        sites.insert(site)
                            && config
                                .atoms
                                .get(site)
                                .is_some_and(|a| a.atomic_number == obs.absorber_z)
                    })
                {
                    return Err(format!(
                        "structure {i} has a mismatched label, seed or absorber list"
                    )
                    .into());
                }
                if obs.particle_numbers
                    && (config.cell.is_some() || sites.len() != config.atoms.len())
                {
                    return Err("particle numbers require finite particles of one element averaged over all sites".into());
                }
            }
        }
        Ok(library)
    };
    let library = select(input.phase_library)?;
    let mut geometries = vec![library.structures];
    let mut provenance = vec![(library.name.clone(), library.seeds.clone())];
    let mut alternatives = Vec::with_capacity(input.phase_variants.len());
    for source in input.phase_variants {
        let extra = select(source.phase_library)?;
        if obs.particle_numbers
            && extra
                .structures
                .iter()
                .zip(&geometries[0])
                .any(|(a, b)| a.configuration.atoms.len() != b.configuration.atoms.len())
        {
            return Err(
                "each particle label must have the same atom count in every library".into(),
            );
        }
        geometries.push(extra.structures);
        provenance.push((extra.name, extra.seeds));
        alternatives.push(PhaseVariant {
            prior_weight: source.prior_weight,
            spectra: extra.spectra,
        });
    }
    let evidence = PhaseEvidence {
        k: obs.k,
        chi: obs.chi,
        spectra: library.spectra,
        noise: obs.noise,
        models: obs.models,
        denominator: obs.denominator,
        threshold: obs.threshold,
    };
    let mut output = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "library_sha256": sha256(source),
        "observation_sha256": sha256(measurement),
        "dataset": index, "name":library.name, "absorber_z": library.absorber_z,
        "edge":library.edge, "labels":library.labels, "seeds":library.seeds, "k":evidence.k,
        "denominator": evidence.denominator, "threshold": evidence.threshold,
    });
    let (result, particles) = if obs.particle_numbers {
        let counts: Vec<_> = geometries[0]
            .iter()
            .map(|s| s.configuration.atoms.len())
            .collect();
        let result = evidence.compare_particles(&alternatives, &counts)?;
        output["particles"] = json!(result.particles);
        output["particles"]["interpretation"] =
            json!(if evidence.models.iter().all(|m| m.phases.len() == 1) {
                "exclusive_model_probabilities"
            } else {
                "particle_number_fractions"
            });
        output["particles"]["atoms_per_structure"] = json!(counts);
        (result.comparison, Some(result.particles))
    } else {
        (evidence.compare_variants(&alternatives)?, None)
    };
    let mut warnings = Vec::new();
    for (i, variant) in result.variants.iter().enumerate() {
        check_confidence(i, variant, &mut warnings);
    }
    if alternatives.is_empty() {
        let variant = &result.variants[0];
        output["confidence"] = json!(variant.confidence);
        output["model_fit"] = json!(variant.model_fit);
        output["joint_edge_means"] = json!(variant.joint_edge_means);
    } else {
        let mut variants = Vec::with_capacity(result.variants.len());
        for (variant, (name, seeds)) in result.variants.iter().zip(provenance) {
            let mut details = serde_json::to_value(variant)?;
            details["name"] = json!(name);
            details["seeds"] = json!(seeds);
            variants.push(details);
        }
        output["variants"] = Value::Array(variants);
        output["confidence_union"] = serde_json::to_value(&result.confidence_union)?;
    }
    if let Some(p) = particles
        .as_ref()
        .filter(|p| p.max_number_grid_step > evidence.threshold.min(0.05))
    {
        warnings.push(format!(
            "One grid step can span up to {:.2} percentage points by particle number. Increase denominator and check the number fractions for convergence.",
            100. * p.max_number_grid_step
        ));
    }
    let posterior = &result.posterior;
    let step = posterior.max_whitened_grid_step;
    if step > 1. {
        warnings.push(format!(
            "One grid step spans up to {step} noise standard deviations. \
             Increase denominator and check convergence before interpreting phase probabilities."
        ));
    }
    for message in &warnings {
        eprintln!("WARNING: {message}");
    }
    output["warnings"] = json!(warnings);
    output["posterior"] = serde_json::to_value(posterior)?;
    if let Some(dir) = directory {
        model_export::write(
            dir,
            &geometries,
            &result,
            particles.as_ref(),
            &warnings,
            &mut output,
        )?;
    }
    Ok(output)
}

fn check_confidence(index: usize, variant: &PhaseVariantProbability, warnings: &mut Vec<String>) {
    let name = format!(
        "Library {index} (posterior {:.4}%)",
        100. * variant.posterior
    );
    if let Some(fit) = variant
        .model_fit
        .as_ref()
        .filter(|fit| fit.best_p_value < 0.001)
    {
        let kind = if fit.candidates.is_empty() {
            "allowed model or mixture"
        } else {
            "exclusive candidate"
        };
        warnings.push(format!(
            "{name} has no adequate {kind} (conservative p = {:.3e}, {} degrees of freedom). Its probabilities are relative among poor fits.",
            fit.best_p_value, fit.df
        ));
    }
    let confidence = &variant.confidence;
    if !confidence.admits_unit_sum {
        warnings.push(format!(
            "{name} confidence bounds admit no physical mixture. \
             Check the library, calibration and noise before interpreting the results."
        ));
    }
    if let Some(p) = confidence.residual_p_value.filter(|&p| p < 0.001) {
        warnings.push(format!(
            "{name} residual outside the span of phase differences is large (p = {p:.3e}). \
             Investigate the lack of fit before interpreting the results."
        ));
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (directory, args) = match args.as_slice() {
        [flag, path, rest @ ..] if flag == "--structures" => (Some(Path::new(path)), rest),
        args => (None, args),
    };
    if !matches!(args.len(), 2 | 3) || args[0].starts_with("--") {
        return Err("usage: rmc_posterior [--structures NEW_DIR] LIBRARY.json OBSERVATION.json [DATASET_INDEX]".into());
    }
    let index = args.get(2).map(|value| value.parse()).transpose()?;
    let report = compare(&fs::read(&args[0])?, &fs::read(&args[1])?, index, directory)?;
    serde_json::to_writer(std::io::stdout().lock(), &report)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_export_matches_columns_and_rejects_inconsistent_or_periodic_models() {
        let candidate = |label: &str, n: usize| {
            json!({
                "label":label, "seed":null, "absorbers":(0..n).collect::<Vec<_>>(),
                "configuration":{"cell":null,"atoms":(0..n).map(|i|
                    json!({"atomic_number":29,"position":[i as f64 * 2.5, 0.,0.]})
                ).collect::<Vec<_>>()}
            })
        };
        let library = json!({"name":"Cu","absorber_z":29,"edge":"K","labels":["Cu2","Cu3"],
            "k":[2.,3.],"spectra":[[0.,0.],[0.,1.]],"seeds":[null,null],
            "structures":[candidate("Cu2",2), candidate("Cu3",3)]});
        let obs = serde_json::to_vec(&json!({"absorber_z":29,"edge":"K","labels":["Cu2","Cu3"],
            "k":[2.,3.],"chi":[0.,0.5],"noise":{"standard_errors":[1.,1.]},
            "particle_numbers":true,"denominator":2,"threshold":0.5,
            "models":[{"phases":[0,1],"prior_weight":1}]}))
        .unwrap();
        let input = json!({"phase_library":[library]});
        let bytes = serde_json::to_vec(&input).unwrap();
        let dir = env::temp_dir().join(format!(
            "rexafs-posterior-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let out = compare(&bytes, &obs, None, Some(&dir)).unwrap();
        assert_eq!(out["posterior"]["components"][0]["mean"], 0.5);
        assert_eq!(out["particles"]["sizes"][0]["mean"], 0.6);
        assert_eq!(out["particles"]["prior_size_means"][0], 0.6);
        let text = fs::read_to_string(dir.join("REPORT.md")).unwrap();
        assert_eq!(text.matches("Prior probability present").count(), 2);
        let mut fine: Value = serde_json::from_slice(&obs).unwrap();
        fine["denominator"] = json!(50);
        fine["threshold"] = json!(0.01);
        let checked = compare(&bytes, &serde_json::to_vec(&fine).unwrap(), None, None).unwrap();
        assert!(
            checked["particles"]["max_number_grid_step"]
                .as_f64()
                .unwrap()
                < 0.05
        );
        assert!(checked["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().contains("by particle number")));
        assert!(out["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().contains("by particle number")));
        assert_eq!(out["structure_files"][1]["label"], "Cu3");
        assert_eq!(out["structure_files"][1]["joint_particle_mean"], 0.4);
        assert_eq!(
            out["particles"]["interpretation"],
            "particle_number_fractions"
        );
        let xyz = fs::read_to_string(dir.join("library-0-structure-1.extxyz")).unwrap();
        assert!(xyz.starts_with("3\nProperties=species:S:1:pos:R:3 pbc=\"F F F\"\n"));
        assert_eq!(xyz.lines().last().unwrap(), "Cu 5.0 0.0 0.0");
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(dir.join("report.json")).unwrap()).unwrap(),
            out
        );
        assert!(compare(&bytes, &obs, None, Some(&dir)).is_err());
        // Even a posterior near one cannot rescue a library that fails the
        // independent residual test. Make the diagnostic visible in both files.
        let mut poor: Value = serde_json::from_slice(&obs).unwrap();
        poor["chi"] = json!([50., 0.5]);
        poor["models"] = json!([{"phases":[0],"prior_weight":1},{"phases":[1],"prior_weight":1}]);
        let sub = dir.join("poor");
        let poor = compare(
            &bytes,
            &serde_json::to_vec(&poor).unwrap(),
            None,
            Some(&sub),
        )
        .unwrap();
        assert_eq!(
            poor["particles"]["interpretation"],
            "exclusive_model_probabilities"
        );
        assert!(poor["warnings"][0].as_str().unwrap().contains("Library 0"));
        let md = fs::read_to_string(sub.join("REPORT.md")).unwrap();
        assert!(md.contains("Check the fit") && md.contains("residual outside"));
        fs::remove_dir_all(dir).unwrap();
        for (key, value) in [
            ("label", json!("Cu3")),
            ("seed", json!(1)),
            ("absorbers", json!([1, 1])),
            ("absorbers", json!([1])),
            ("absorbers", json!([0, 2])),
        ] {
            let mut bad = input.clone();
            bad["phase_library"][0]["structures"][0][key] = value;
            assert!(compare(&serde_json::to_vec(&bad).unwrap(), &obs, None, None).is_err());
        }
        for periodic in [false, true] {
            let mut bad = input.clone();
            let config = &mut bad["phase_library"][0]["structures"][0]["configuration"];
            if periodic {
                config["cell"] = json!([[5., 0., 0.], [0., 5., 0.], [0., 0., 5.]]);
            } else {
                config["atoms"][1]["atomic_number"] = json!(46);
            }
            assert!(compare(&serde_json::to_vec(&bad).unwrap(), &obs, None, None).is_err());
        }
        let mut variants = input;
        let mut other = library;
        other["structures"][1] = candidate("Cu3", 4);
        variants["phase_variants"] = json!([{"prior_weight":1.,"phase_library":[other]}]);
        assert!(compare(&serde_json::to_vec(&variants).unwrap(), &obs, None, None).is_err());
    }

    #[test]
    fn exclusive_alloy_reports_flag_bad_candidates_and_rank_the_matching_files() {
        let site = |name: &str, cu: usize| {
            json!({
                "label": name, "seed": null, "absorbers": [cu],
                "configuration": {"cell": [[7.,0.,0.],[0.,7.,0.],[0.,0.,7.]],
                   "atoms":(0..2).map(|i| json!({
                       "atomic_number": if i == cu {29} else {46},
                       "position":[i as f64 * 2.5, 0.,0.]
                   })).collect::<Vec<_>>() }
            })
        };
        // The measurement lies on the line between the two columns. The
        // orthogonal residual is zero, yet no allowed pure candidate fits.
        let library = json!({"name":"first", "absorber_z":29, "edge":"K",
            "labels":["order","swap"],"k":[2.,3.], "spectra":[[-10.,0.],[10.,0.]],
            "seeds":[null,null],"structures":[site("order",0),site("swap",1)]});
        let mut other = library.clone();
        other["name"] = json!("second");
        other["spectra"] = json!([[-11., 0.], [9., 0.]]);
        let input = json!({"phase_library":[library],
            "phase_variants":[{"prior_weight":1., "phase_library":[other]}]});
        let obs = json!({"absorber_z":29,"edge":"K","labels":["order","swap"],
            "k":[2.,3.],"chi":[0.1,0.],"noise":{"standard_errors":[1.,1.]},
            "denominator":1,"threshold":0.05,
            "models":[{"phases":[0],"prior_weight":1},{"phases":[1],"prior_weight":1}]});
        let dir = env::temp_dir().join(format!("rexafs-alloy-{}", std::process::id()));
        let out = compare(
            &serde_json::to_vec(&input).unwrap(),
            &serde_json::to_vec(&obs).unwrap(),
            None,
            Some(&dir),
        )
        .unwrap();
        let winning = &out["structure_files"][3];
        assert_eq!(winning["label"], "swap");
        assert_eq!(
            winning["library_posterior"],
            out["variants"][1]["posterior"]
        );
        assert_eq!(
            winning["joint_probability"],
            out["variants"][1]["joint_edge_means"][1]
        );
        assert!(winning["joint_probability"].as_f64().unwrap() > 0.999);
        assert!(winning.get("joint_particle_mean").is_none());
        let file = fs::read_to_string(dir.join(winning["extxyz"].as_str().unwrap())).unwrap();
        assert!(file.contains("Lattice=") && file.lines().last().unwrap().starts_with("Cu "));
        let markdown = fs::read_to_string(dir.join("REPORT.md")).unwrap();
        assert!(markdown.contains("relative among poor fits"));
        assert!(
            markdown.find("Library 1 · posterior").unwrap()
                < markdown.find("Library 0 · posterior").unwrap()
        );
        assert!(
            markdown.find("swap · structure 1").unwrap()
                < markdown.find("order · structure 0").unwrap()
        );
        assert!(markdown.contains("joint probability") && markdown.contains("fit p ="));
        assert_eq!(out["variants"][0]["confidence"]["residual_p_value"], 1.);
        assert!(
            out["variants"][0]["model_fit"]["best_p_value"]
                .as_f64()
                .unwrap()
                < 0.001
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn structural_alternatives_use_full_evidence_and_preserve_their_sources() {
        let library = json!({"name":"first","absorber_z":29,"edge":"K","labels":["Cu","CuO"],
            "k":[2,3],"spectra":[[0.,0.],[0.,1.]],"seeds":[null,42]});
        let mut other = library.clone();
        other["name"] = json!("second");
        other["seeds"] = json!([17, 21]);
        // Offset both pure spectra by two standard errors in a direction
        // orthogonal to the mixture. Every allocation has the same penalty.
        other["spectra"] = json!([[0.02, 0.], [0.02, 1.]]);
        let mut input = json!({"phase_library":[library],
            "phase_variants":[{"prior_weight":2., "phase_library":[other]}]});
        let obs = json!({"absorber_z":29, "edge":"K", "labels":["Cu","CuO"],
            "k":[2,3], "chi":[0.,0.25],"noise":{"standard_errors":[0.01,0.01]},
            "denominator":200, "threshold":0.05, "models":[
                {"phases":[0,1],"prior_weight":1}]});
        let bytes = serde_json::to_vec(&obs).unwrap();
        let result = compare(&serde_json::to_vec(&input).unwrap(), &bytes, None, None).unwrap();
        let variants = &result["variants"];
        assert_eq!(variants[0]["name"], "first");
        assert_eq!(variants[1]["seeds"], json!([17, 21]));
        let odds = 2. * (-2_f64).exp();
        let weight = variants[1]["posterior"].as_f64().unwrap();
        assert!((weight - odds / (1. + odds)).abs() < 1e-12);
        assert_eq!(result["posterior"]["grid_count"], 398);
        assert_eq!(result["confidence_union"][1].as_array().unwrap().len(), 1);
        assert!(result.get("confidence").is_none());
        input["phase_variants"][0]["phase_library"][0]["labels"] = json!(["CuO", "Cu"]);
        assert!(compare(&serde_json::to_vec(&input).unwrap(), &bytes, None, None).is_err());
    }

    #[test]
    fn reject_misaligned_library_and_observation() {
        let library = json!({"name":"example","absorber_z":29,"edge":"K","labels":["Cu","CuO"],
            "k":[2,3],"spectra":[[0.02,0.01],[0.03,0.02]],"seeds":[null,42]});
        let source = serde_json::to_vec(&json!({"phase_library":[library,library]})).unwrap();
        let data = json!({"absorber_z":29, "edge":"K", "labels":["Cu","CuO"],
            "k":[2,3], "chi":[0.02,0.01],"noise":{"standard_errors":[0.001,0.001]},
            "denominator":100, "threshold":0.05, "models":[
                {"phases":[0],"prior_weight":1}, {"phases":[1],"prior_weight":1}]});
        let measurement = serde_json::to_vec(&data).unwrap();
        assert!(compare(&source, &measurement, None, None).is_err());
        assert!(compare(&source, &measurement, Some(2), None).is_err());
        let result = compare(&source, &measurement, Some(1), None).unwrap();
        assert_eq!(result["posterior"]["max_whitened_grid_step"], 0.);
        assert_eq!(result["confidence"]["rank"], 1);
        assert_eq!(result["confidence"]["admits_unit_sum"], true);
        assert!(result["confidence"]["residual_p_value"].as_f64().unwrap() > 0.999);
        assert_eq!(result["confidence"]["intervals"][1][0], 0.);
        assert_eq!(
            result["posterior"]["components"][0]["quantiles"],
            json!([1., 1., 1.])
        );
        for (key, value) in [
            ("absorber_z", json!(28)),
            ("edge", json!("L3")),
            ("labels", json!(["CuO", "Cu"])),
            ("k", json!([2, 4])),
        ] {
            let mut bad = data.clone();
            bad[key] = value;
            assert!(compare(&source, &serde_json::to_vec(&bad).unwrap(), Some(0), None).is_err());
        }
    }
}
