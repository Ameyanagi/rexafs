//! Compare an independent observation with one or more frozen phase libraries.
//! Usage: rmc_posterior LIBRARY.json OBSERVATION.json [DATASET_INDEX]
//! Writes separate Bayesian and confidence summaries to standard output.
//! Check standard error for warnings about resolution and fit.
//! See `doc/rmc-gradient.md` for calibration, priors and file formats.
#[path = "rmc_input/digest.rs"]
mod digest;
use digest::sha256;
use rexafs::rmc::{PhaseConfidence, PhaseEvidence, PhaseModel, PhaseNoise, PhaseVariant};
use rexafs::structure::{Edge, Element};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, env, error::Error, fs};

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
}

fn compare(
    source: &[u8],
    measurement: &[u8],
    index: Option<usize>,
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
        Ok(library)
    };
    let library = select(input.phase_library)?;
    let mut provenance = vec![(library.name.clone(), library.seeds.clone())];
    let mut alternatives = Vec::with_capacity(input.phase_variants.len());
    for source in input.phase_variants {
        let extra = select(source.phase_library)?;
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
    let posterior = if alternatives.is_empty() {
        let result = evidence.compare()?;
        check_confidence(0, &result.confidence);
        output["confidence"] = serde_json::to_value(result.confidence)?;
        result.posterior
    } else {
        let result = evidence.compare_variants(&alternatives)?;
        let mut variants = Vec::with_capacity(result.variants.len());
        for (i, (variant, (name, seeds))) in result.variants.into_iter().zip(provenance).enumerate()
        {
            check_confidence(i, &variant.confidence);
            let mut details = serde_json::to_value(variant)?;
            details["name"] = json!(name);
            details["seeds"] = json!(seeds);
            variants.push(details);
        }
        output["variants"] = Value::Array(variants);
        output["confidence_union"] = serde_json::to_value(result.confidence_union)?;
        result.posterior
    };
    let step = posterior.max_whitened_grid_step;
    if step > 1. {
        eprintln!(
            "WARNING: One grid step spans up to {step} noise standard deviations. \
             Increase denominator and check convergence before interpreting phase probabilities."
        );
    }
    output["posterior"] = serde_json::to_value(posterior)?;
    Ok(output)
}

fn check_confidence(index: usize, confidence: &PhaseConfidence) {
    if !confidence.admits_unit_sum {
        eprintln!(
            "WARNING: Library {index} confidence bounds admit no physical mixture. \
             Check the library, calibration and noise before reporting concentrations."
        );
    }
    if let Some(p) = confidence.residual_p_value.filter(|&p| p < 0.001) {
        eprintln!(
            "WARNING: Library {index} residual outside the span of phase differences is large (p = {p:.3e}). \
             Resolve the lack of fit before reporting concentrations."
        );
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    if !matches!(args.len(), 2 | 3) {
        return Err("usage: rmc_posterior LIBRARY.json OBSERVATION.json [DATASET_INDEX]".into());
    }
    let index = args.get(2).map(|value| value.parse()).transpose()?;
    let report = compare(&fs::read(&args[0])?, &fs::read(&args[1])?, index)?;
    serde_json::to_writer(std::io::stdout().lock(), &report)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let result = compare(&serde_json::to_vec(&input).unwrap(), &bytes, None).unwrap();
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
        assert!(compare(&serde_json::to_vec(&input).unwrap(), &bytes, None).is_err());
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
        assert!(compare(&source, &measurement, None).is_err());
        assert!(compare(&source, &measurement, Some(2)).is_err());
        let result = compare(&source, &measurement, Some(1)).unwrap();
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
            assert!(compare(&source, &serde_json::to_vec(&bad).unwrap(), Some(0)).is_err());
        }
    }
}
