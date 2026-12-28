//! Time a new exact coordinate-only run using a desktop RMC checkpoint as input.
//! Use a single spectrum and structure, with no energy search. The core replay
//! excludes desktop diagnostics, structural sampling and checkpoint writes.
//! Only the stored inputs are reused. Each invocation starts with empty caches.
//! The JSON output contains the input data as well as the numerical checkpoint.
use rexafs::rmc::{
    AccelerationSettings, EnsembleProblem, PreparedRefeffCalculator, RmcSession, SessionSettings,
};
use serde_json::{from_value, json, Value};
use std::{env, fs, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let input: Value = serde_json::from_slice(&fs::read(args.next().ok_or("checkpoint path")?)?)?;
    let count: usize = args.next().ok_or("attempt count")?.parse()?;
    let req = &input["request"];
    let problem: EnsembleProblem = from_value(req["problem"].clone())?;
    let settings: SessionSettings = from_value(req["settings"].clone())?;
    assert_eq!(problem.structures.len(), 1);
    assert_eq!(problem.datasets.len(), 1);
    assert!(req["evolution"].is_null() && settings.energy_refinement.is_none());
    let options = from_value(req["calculator"].clone())?;
    let sites = problem.datasets[0].exafs.absorbers.len();
    let acceleration = AccelerationSettings {
        catalogue: from_value(req["catalogue"].clone())?,
        reuse_electronic_inputs: from_value(req["reuse_electronic_inputs"].clone())?,
        workers: from_value(req["workers"].clone())?,
        parallel_paths: from_value(req["parallel_paths"].clone())?,
        max_total_paths: from_value(req["max_total_paths"].clone())?,
        max_contexts: sites.max(AccelerationSettings::default().max_contexts),
        ..Default::default()
    };
    let mut calc = PreparedRefeffCalculator::new(
        options,
        vec![problem.structures[0].configuration.clone()],
        acceleration,
    )?;
    let monitor = calc.monitor();
    if let Some(mib) = args.next() {
        monitor.set_cache_bytes(mib.parse::<usize>()? * 1024 * 1024);
    }
    let start = Instant::now();
    let mut session = RmcSession::new(&problem, &settings, &mut calc)?;
    let setup = start.elapsed().as_secs_f64();
    let prepared = calc.stats();
    let start = Instant::now();
    for _ in 0..count {
        session
            .step(&mut calc)?
            .ok_or("search ended before requested attempt count")?;
    }
    let elapsed = start.elapsed().as_secs_f64();
    let stats = calc.stats();
    eprintln!("{sites} sites, setup {setup:.3} s, {count} attempts {elapsed:.3} s, best {:.12}, cache {} bytes, {} hits, {} misses", session.best().evaluation.score, stats.cached_bytes, stats.snapshot_hits, stats.repeat_misses);
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "setup_seconds": setup, "search_seconds": elapsed,
            "prepared": prepared, "stats": stats, "checkpoint": session.checkpoint()
        }),
    )?;
    Ok(())
}
