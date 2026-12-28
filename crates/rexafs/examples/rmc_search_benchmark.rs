//! Compare the best fully checked objective available by a wall-clock deadline.
//!
//! In 0.2.18, run one method per fresh release process. Supply a saved request,
//! method, seed and budget in seconds. Start with 20 seconds and compare several
//! seeds. Preparation counts against the budget. File I/O, plotting, checkpoint
//! serialization and the first *incomplete* unit of work do not earn credit.
//! A unit is one gradient start, one generation or one RMC attempt. A seeded
//! population enters as one unit after its starting fits have completed.
//! The corrected control starts once and admits only a new gradient proposal
//! beside the unchanged elite, with no crossover or local moves. It stops
//! at the first failed update. Its best score remains available thereafter.
//! The local controls use the guided mutation rules without gradient updates.
//! The last unit may finish after the deadline. Its result is excluded and its
//! work still appears in the process time and cache statistics.
//!
//! The input must describe one structure and one fixed-energy, unpolarized
//! dataset with exact prepared scattering. See `doc/rmc-gradient.md` for the
//! protocol. Use the full saved state for independent score and geometry checks.
//! Put `--all-paths` before the request to use higher-order derivatives
//! during gradient starts and guided population updates.
//! New fits differentiate pairs and triangles. Pass `--single` first for
//! the radial model used in 0.2.18, or `--important-paths` for screening.
//! The saved radius and leg limits still govern the full score.
mod rmc_input;

use rexafs::rmc::{
    EnsembleState, EvolutionSession, EvolutionSettings, GradientSettings, PreparedRefeffCalculator,
    RmcSession,
};
use rmc_input::Request;
use serde_json::{json, Value};
use std::{fs, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (paths, args) = rmc_input::gradient_args();
    let [path, method, seed, budget] = args.as_slice() else {
        return Err(
            "usage: rmc_search_benchmark [--single|--single-double|--important-paths|--all-paths] REQUEST.json METHOD SEED SECONDS".into(),
        );
    };
    let seed: u64 = seed.parse()?;
    let budget: f64 = budget.parse()?;
    let (population, starts, guided, local_steps) = match method.as_str() {
        "gradient" | "rmc" => (false, 0, false, 0),
        "genetic" => (true, 0, false, 0),
        "seeded" => (true, 8, false, 0),
        "local" => (true, 8, false, 0),
        "guided" => (true, 8, true, 0),
        "hybrid" => (true, 0, false, 1),
        "seeded-hybrid" => (true, 8, false, 1),
        "local-hybrid" => (true, 8, false, 1),
        "guided-hybrid" => (true, 8, true, 1),
        "corrected" => (true, 1, true, 0),
        _ => return Err("use gradient, rmc, genetic, hybrid, seeded, seeded-hybrid, local, local-hybrid, guided, guided-hybrid or corrected".into()),
    };
    if paths.is_some() && starts == 0 && method != "gradient" {
        return Err("the path selection requires a method that uses gradients".into());
    }
    let mut input: Value = serde_json::from_slice(&fs::read(path)?)?;
    let Request {
        problem,
        mut settings,
        calculator,
        mut acceleration,
    } = Request::parse(input["request"].take(), false)?;
    let ([structure], [dataset]) = (problem.structures.as_slice(), problem.datasets.as_slice())
    else {
        return Err("expected one structure and one dataset".into());
    };
    if !budget.is_finite() || budget <= 0. {
        return Err("supply a positive, finite time budget in seconds".into());
    }
    settings.moves.seed = seed;
    // The saved cooling and adaptation schedules have their own limits.
    settings.moves.steps = 1_000_000;
    settings.stopping = Default::default();
    let sites = dataset
        .absorbers_by_structure
        .first()
        .unwrap_or(&dataset.exafs.absorbers);
    acceleration.cache_bytes = 256 * 1024 * 1024;
    acceleration.max_contexts = acceleration.max_contexts.max(sites.len());
    let gradient = GradientSettings {
        paths: paths.unwrap_or_default(),
        jitter: 0.015,
        ..Default::default()
    };
    let evolution = EvolutionSettings {
        population: if starts == 1 { 2 } else { 8 },
        elite: if starts == 1 { 1 } else { 2 },
        generations: 1_000_000,
        local_steps,
        ..Default::default()
    };
    acceleration.snapshots_per_context = if population {
        evolution.population + 1
    } else {
        1
    };

    let clock = Instant::now();
    let mut calc = PreparedRefeffCalculator::new(
        calculator,
        vec![structure.configuration.clone()],
        acceleration,
    )?;
    let mut baseline = RmcSession::new(&problem, &settings, &mut calc)?;
    let setup_seconds = clock.elapsed().as_secs_f64();
    if setup_seconds > budget {
        return Err("preparation exceeded budget, increase the time for every method".into());
    }
    let mut best = baseline.initial().clone();
    let mut trace = vec![(setup_seconds, best.evaluation.score)];
    let mut record = |state: Option<&EnsembleState>| {
        let seconds = clock.elapsed().as_secs_f64();
        if seconds > budget {
            return false;
        }
        if let Some(s) = state.filter(|s| s.evaluation.score < best.evaluation.score) {
            best.clone_from(s);
        }
        trace.push((seconds, best.evaluation.score));
        true
    };
    let mut best_start = None;
    let mut stalled = false;
    let mut updates = 0;
    if population {
        let mut run = if starts > 0 {
            EvolutionSession::new_with_gradient(
                &baseline, &evolution, &gradient, starts, None, &mut calc,
            )?
        } else {
            EvolutionSession::new(&problem, &settings, &evolution, &mut calc)?
        };
        while record(Some(run.best())) {
            let before = run.best().evaluation.score;
            let step = if guided {
                run.step_with_gradient(&mut calc)?
            } else if matches!(method.as_str(), "local" | "local-hybrid") {
                run.step_with_elite_mutations(&mut calc)?
            } else {
                run.step(&mut calc)?
            };
            if step.is_none() {
                break;
            }
            if method == "corrected" && run.best().evaluation.score == before {
                stalled = record(Some(run.best()));
                break;
            }
        }
        if starts > 0 {
            let checkpoint = run.checkpoint();
            updates = checkpoint.gradient_updates().len();
            let report = checkpoint.gradient_report().expect("seeded population");
            best_start = Some(
                report
                    .trial_score
                    .unwrap_or(report.score_before)
                    .min(report.score_before),
            );
        }
    } else if method == "gradient" {
        let mut search = baseline.prepare_gradient(&gradient, &mut calc)?;
        for index in 0_u64.. {
            let result = search.fit(seed.checked_add(index).ok_or("seed range exhausted")?)?;
            if !record(result.state.as_ref()) {
                break;
            }
        }
    } else {
        while baseline.step(&mut calc)?.is_some() && record(Some(baseline.best())) {}
    }
    let elapsed = clock.elapsed().as_secs_f64();
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "version": env!("CARGO_PKG_VERSION"), "method":method, "seed":seed,
            "budget_s":budget, "elapsed_s":elapsed, "trace":trace, "best":best,
            "initial":baseline.initial(), "stats":calc.stats(),
            "best_start":best_start,
            "gradient":(starts > 0 || method == "gradient").then_some(gradient),
            "guided":guided,
            "stalled":stalled, "retained_updates":updates,
            "evolution":population.then_some(evolution),
        }),
    )?;
    Ok(())
}
