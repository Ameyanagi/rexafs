//! Fit the input from a single-structure desktop RMC request, starting with
//! empty caches. Only the saved inputs are read. The first optional argument
//! limits gradient trials. Zero selects the original RMC session. The second
//! limits subsequent RMC attempts and defaults to zero for a gradient-only fit.
//! A seed and a target total score are optional. See `doc/rmc-gradient.md`.
mod rmc_input;
use rexafs::rmc::{GradientSettings, PreparedRefeffCalculator, RmcSession};
use rmc_input::Request;
use serde_json::{json, Value};
use std::{env, fs, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let path = args.next().ok_or(
        "usage: rmc_gradient REQUEST.json [GRADIENT_STEPS [RMC_ATTEMPTS [SEED [TARGET]]]]",
    )?;
    let mut input: Value = serde_json::from_slice(&fs::read(path)?)?;
    let Request {
        problem,
        mut settings,
        calculator,
        mut acceleration,
    } = Request::parse(input["request"].take())?;
    let mut gradient = GradientSettings::default();
    if let Some(steps) = args.next() {
        gradient.max_steps = steps.parse()?;
    }
    let attempts = args
        .next()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(0);
    if let Some(seed) = args.next() {
        settings.moves.seed = seed.parse()?;
    }
    if let Some(target) = args.next() {
        settings.stopping.target_score = Some(target.parse()?);
    }
    if args.next().is_some() || problem.structures.len() != 1 || problem.datasets.len() != 1 {
        return Err(
            "expected one dataset and structure, and at most four numeric arguments".into(),
        );
    }
    let data = &problem.datasets[0];
    let sites = data
        .absorbers_by_structure
        .first()
        .unwrap_or(&data.exafs.absorbers);
    acceleration.max_contexts = acceleration.max_contexts.max(sites.len());
    let start = Instant::now();
    let mut calculator = PreparedRefeffCalculator::new(
        calculator,
        vec![problem.structures[0].configuration.clone()],
        acceleration,
    )?;
    let mut session = RmcSession::new(&problem, &settings, &mut calculator)?;
    let prepared = Instant::now();
    if gradient.max_steps != 0 {
        session.initialize_gradient(&gradient, &mut calculator)?;
    }
    let checked = Instant::now();
    for _ in 0..attempts {
        if session.step(&mut calculator)?.is_none() {
            break;
        }
    }
    let end = Instant::now();
    let best = session.best().evaluation.score;
    eprintln!(
        "{} gradient trials, {} RMC attempts, checked score {:.9} → {:.9} in {:.3} s",
        session.gradient_report().map_or(0, |g| g.steps),
        session.completed(),
        session.initial().evaluation.score,
        best,
        end.duration_since(start).as_secs_f64(),
    );
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "setup_seconds": prepared.duration_since(start).as_secs_f64(),
            "gradient_seconds": checked.duration_since(prepared).as_secs_f64(),
            "rmc_seconds": end.duration_since(checked).as_secs_f64(),
            "total_seconds": end.duration_since(start).as_secs_f64(),
            "stats": calculator.stats(),
            "checkpoint": session.checkpoint(),
        }),
    )?;
    Ok(())
}
