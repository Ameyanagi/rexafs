//! Compare an independent observation with a frozen phase library.
//! Usage: rmc_posterior LIBRARY.json OBSERVATION.json [DATASET_INDEX]
//! See `doc/rmc-gradient.md` for calibration, priors and file formats.
#[path = "rmc_input/digest.rs"]
mod digest;
use digest::sha256;
use rexafs::rmc::{PhaseEvidence, PhaseModel, PhaseNoise};
use rexafs::structure::{Edge, Element};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, env, error::Error, fs};

#[derive(Deserialize)]
struct Source {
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
    let library = input
        .phase_library
        .into_iter()
        .nth(index)
        .ok_or("unknown phase library index")?;
    let obs: Observation = serde_json::from_slice(measurement)?;
    let mut labels = HashSet::new();
    if obs.labels != library.labels
        || library.labels.len() != library.spectra.len()
        || library.labels.len() != library.seeds.len()
        || !library
            .labels
            .iter()
            .all(|s| !s.trim().is_empty() && labels.insert(s))
        || library.k != obs.k
        || library.edge != obs.edge
        || library.absorber_z != obs.absorber_z
        || Element::from_z(obs.absorber_z).is_none()
    {
        return Err(
            "expected matching phase labels, spectrum order, k grid, element and edge".into(),
        );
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
    let result = evidence.posterior()?;
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "library_sha256": sha256(source),
        "observation_sha256": sha256(measurement),
        "dataset": index, "name":library.name, "absorber_z": library.absorber_z,
        "edge":library.edge, "labels":library.labels, "seeds":library.seeds, "k":evidence.k,
        "denominator": evidence.denominator, "threshold": evidence.threshold,
        "posterior": result,
    }))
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
