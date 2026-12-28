//! Fit the input from a single-structure desktop RMC request, starting with
//! empty caches. Only the saved inputs are read. The first optional argument
//! limits gradient trials. Zero selects the original RMC session. The second
//! limits subsequent RMC attempts and defaults to zero for a gradient-only fit.
//! A seed, target total score and extra refinement pass limit are optional.
//! Use `16 0 42 - 4` for 16 initial trials, no RMC moves, seed
//! 42, no target override and up to four additional checked corrections.
//! Omitting the pass limit keeps the quick fit. See `doc/rmc-gradient.md`.
//! Since 0.3.0, new fits differentiate pairs and triangles. Before the input, use
//! `--single` for the radial model used in 0.2.18, `--important-paths`
//! for screening (95% estimated sensitivity), or `--all-paths` for all orders.
//! The saved radius and leg limits still govern the full score. With a saved
//! energy policy, the session refines ΔE₀ before the first proposal and
//! locally at each full gradient check. The checkpoint records both shifts
//! and scores in `gradient.energy_updates`.
mod rmc_input;
use rexafs::rmc::{GradientSettings, PreparedRefeffCalculator, RmcSession};
use rmc_input::Request;
use serde_json::{json, Value};
use std::{fs, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (paths, args) = rmc_input::gradient_args();
    let mut args = args.into_iter();
    let path = args.next().ok_or(
        "usage: rmc_gradient [--single|--single-double|--important-paths|--all-paths] REQUEST.json [GRADIENT_STEPS [RMC_ATTEMPTS [SEED [TARGET_OR_DASH [PASSES]]]]]",
    )?;
    let mut input: Value = serde_json::from_slice(&fs::read(path)?)?;
    let Request {
        problem,
        mut settings,
        calculator,
        mut acceleration,
    } = Request::parse(input["request"].take(), true)?;
    let mut gradient = GradientSettings {
        paths: paths.unwrap_or_default(),
        ..Default::default()
    };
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
    if let Some(target) = args.next().filter(|s| s != "-") {
        settings.stopping.target_score = Some(target.parse()?);
    }
    let passes: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(0);
    if passes > 0 && gradient.max_steps == 0 {
        return Err("refinement passes require a positive initial gradient trial limit".into());
    }
    if paths.is_some() && gradient.max_steps == 0 {
        return Err("the path selection requires a positive gradient trial limit".into());
    }
    if args.next().is_some() || problem.structures.len() != 1 || problem.datasets.len() != 1 {
        return Err(
            "expected one dataset and structure, and at most five optional arguments".into(),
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
    if passes > 0 {
        session.initialize_refined_gradient(&gradient, &mut calculator, 1, None, passes)?;
    } else if gradient.max_steps != 0 {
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
        session.gradient_report().map_or(0, |g| {
            g.steps
                + g.refinement
                    .as_ref()
                    .map_or(0, |r| r.passes.iter().map(|p| p.steps).sum::<usize>())
        }),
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
