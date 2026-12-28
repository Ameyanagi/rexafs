//! Rescore saved best coordinates with the original four-leg request.
//! Run `rescore REQUEST.json [RESULT.json ...]` to emit a JSON array of
//! freshly evaluated ensemble states in argument order. Each result may have
//! used a different path selection. Only its best coordinates enter the score.
#[allow(dead_code)]
mod rmc_input;

use rexafs::rmc::{evaluate_ensemble, PreparedRefeffCalculator, RmcCheckpoint};
use rmc_input::Request;
use serde::Deserialize;
use std::{env, error::Error, fs, io};

#[derive(Deserialize)]
struct Output {
    checkpoint: RmcCheckpoint,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let request = args
        .next()
        .ok_or("usage: rescore REQUEST.json [RESULT.json ...]")?;
    let mut input: serde_json::Value = serde_json::from_slice(&fs::read(request)?)?;
    let Request {
        mut problem,
        settings,
        calculator,
        mut acceleration,
    } = Request::parse(input["request"].take())?;
    let ([structure], [data]) = (problem.structures.as_slice(), problem.datasets.as_slice()) else {
        return Err("expected one structure and one dataset".into());
    };
    if acceleration.catalogue.max_legs != 4
        || data.refeff.as_ref().unwrap_or(&calculator).max_legs != 4
    {
        return Err("expected a four-leg reference request".into());
    }
    let reference = structure.configuration.clone();
    let sites = data
        .absorbers_by_structure
        .first()
        .unwrap_or(&data.exafs.absorbers);
    acceleration.max_contexts = acceleration.max_contexts.max(sites.len());
    let mut exact =
        PreparedRefeffCalculator::new(calculator, vec![reference.clone()], acceleration)?;
    let mut states = Vec::new();
    for path in args {
        let Output { checkpoint } = serde_json::from_slice(&fs::read(&path)?)?;
        let saved = checkpoint.problem();
        let ([initial], [observed], [best]) = (
            saved.structures.as_slice(),
            saved.datasets.as_slice(),
            checkpoint.best().structures.as_slice(),
        ) else {
            return Err(format!("unexpected number of datasets or structures in {path:?}").into());
        };
        if initial.configuration != reference
            || observed.exafs != data.exafs
            || observed.objective != data.objective
            || observed.absorbers_by_structure != data.absorbers_by_structure
        {
            return Err(format!("different reference or measurement in {path:?}").into());
        }
        // Keep the electronic reference pinned. Drop every path snapshot
        // before the next evaluation, including for duplicate input files.
        exact.clear_cache();
        problem.structures[0]
            .configuration
            .clone_from(&best.configuration);
        states.push(evaluate_ensemble(&problem, &settings, &mut exact)?);
    }
    serde_json::to_writer(io::stdout().lock(), &states)?;
    Ok(())
}
