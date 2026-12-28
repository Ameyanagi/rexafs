// This is an isolated release probe, appended to a copy of the desktop crate
// root. The source of the worker, the session and the calculator is unchanged.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rmc_fitting::{Event, Request};
    use std::time::{Duration, Instant};
    let args: Vec<_> = std::env::args().collect();
    let [_, input, output, starts, limit, target, resume] = args.as_slice() else {
        return Err("Expected INPUT OUTPUT STARTS ATTEMPTS TARGET_OR_DASH RESUME_OR_DASH".into());
    };
    let output = PathBuf::from(output);
    if output.exists() {
        return Err("Choose an unused checkpoint path".into());
    }
    let starts: usize = starts.parse()?;
    let limit = limit.parse()?;
    let target = if target == "-" { None } else { Some(target.parse::<f64>()?) };
    let saved = if resume != "-" {
        Some(Box::new(rmc_fitting::load_run(std::path::Path::new(resume))?))
    } else {
        None
    };
    let mut request: Request = if let Some(prior) = &saved {
        assert_eq!(starts, 0);
        assert_eq!(prior.request.settings.stopping.target_score, target);
        prior.request_with_cache(Some(256))
    } else {
        let mut value: serde_json::Value = serde_json::from_slice(&std::fs::read(input)?)?;
        let req = &mut value["request"];
        // Public replay strips UI-only metadata. Restore default structural
        // tracking, pin the runtime cache, and label the source as a replay.
        req["source"] = serde_json::to_value(rmc_fitting::Source {
            group_id: None,
            label: "Cu foil replay".into(),
            path: PathBuf::new(),
            fingerprint: 0,
            recipe: params::PipelineParams::default(),
        })?;
        req["cache_mib"] = 256.into();
        req["structural"] = serde_json::to_value(rmc_fitting::structural::Settings::default())?;
        serde_json::from_value(req.take())?
    };
    request.set_limit(limit);
    if let Ok(seed) = std::env::var("REXAFS_REPLAY_SEED") {
        request.settings.moves.seed = seed.parse()?;
    }
    request.settings.stopping.target_score = target;
    let action = worker_action(starts);
    let start = Instant::now();
    let (_control, events) = rmc_fitting::spawn(request, saved, output, action);
    let mut saved_events = 0;
    let mut progress_events = 0;
    loop {
        match events.recv_timeout(Duration::from_secs(360))? {
            Event::Restored(_, accept) => accept.send(())?,
            Event::Progress(_) => progress_events += 1,
            Event::Saved(_) => saved_events += 1,
            Event::Error(error) => return Err(error.into()),
            Event::Paused(_) | Event::Stopped => return Err("Unexpected interruption".into()),
            Event::Finished(run) => {
                let elapsed = start.elapsed().as_secs_f64();
                let result = serde_json::json!({
                    "worker_seconds": elapsed,
                    "status": run.status,
                    "progress_events": progress_events,
                    "saved_events": saved_events,
                    "attempts": run.progress.completed,
                    "best": run.progress.best.evaluation.score,
                    "accepted": run.progress.accepted,
                    "initial": run.progress.initial.evaluation.score
                });
                println!("{result}");
                return Ok(());
            }
        }
    }
}
