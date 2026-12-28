//! Explicit, cancellable calibration previews. Existing RMC checkpoints are unchanged.
use super::*;
use sha2::{Digest, Sha256};

#[derive(Clone, Serialize, Deserialize)]
pub struct CalibrationPreview {
    pub input: String,
    /// Applying a preview changes the calibration and can extend the theory grid.
    /// Keep both identities so an export can distinguish unrelated saved runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_input: Option<String>,
    pub settings: CalibrationSettings,
    pub result: CalibrationResult,
}

impl CalibrationPreview {
    pub fn refeff_version(&self) -> Option<&str> {
        prepared_refeff_version(&self.result.calculator)
    }

    pub fn needs_refresh(&self) -> bool {
        #[cfg(feature = "refeff-runner")]
        {
            self.refeff_version() != Some(REFEFF_VERSION)
        }
        #[cfg(not(feature = "refeff-runner"))]
        true
    }
    /// Older projects recorded the request before extending the scan grid.
    /// Match that identity only when the original request is unchanged.
    pub fn matches_request(
        &self,
        request: &Request,
        include_applied: bool,
    ) -> Result<bool, String> {
        let matches = |key: &str| {
            self.input == key || (include_applied && self.applied_input.as_deref() == Some(key))
        };
        if matches(&input_key(request, None)?) {
            return Ok(true);
        }
        // A different spectrum may not cover the previous calibration scan.
        let Ok(options) = calibration_options(request, &self.settings) else {
            return Ok(false);
        };
        Ok(matches(&input_key(request, Some(options))?))
    }
}

/// The calibration uses a fixed structure. Only the actual electronic
/// support used for the scan matters, regardless of later energy updates.
pub fn input_key(request: &Request, options: Option<RefeffOptions>) -> Result<String, String> {
    let mut scientific = request.clone();
    if let Some(options) = options {
        scientific.calculator = options;
        scientific.configured_kmax = None;
        scientific.settings.energy_refinement = None;
    }
    scientific.cache_mib = None;
    scientific.max_total_paths = None;
    scientific.structural = None;
    scientific.evolution = None;
    serde_json::to_vec(&scientific)
        .map(|bytes| {
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        })
        .map_err(|e| e.to_string())
}

pub fn calibration_settings(draft: &Draft) -> Result<CalibrationSettings, String> {
    let [lo, hi] = draft.calibration_range;
    let step = draft.calibration_step;
    let [amin, amax] = draft.calibration_amplitude;
    if !lo.is_finite()
        || !hi.is_finite()
        || lo >= hi
        || !step.is_finite()
        || step <= 0.
        || !amin.is_finite()
        || !amax.is_finite()
        || amin <= 0.
        || amax < amin
    {
        return Err(
            "Set an increasing ΔE₀ interval, positive grid step and positive S₀² bounds.".into(),
        );
    }
    let intervals = ((hi - lo) / step).ceil();
    if !intervals.is_finite() || intervals > 999. {
        return Err(
            "Calibration needs at most 1,000 energy candidates; increase the grid step.".into(),
        );
    }
    let mut grid: Vec<_> = (0..intervals as usize)
        .map(|i| lo + i as f64 * step)
        .collect();
    grid.push(hi);
    if grid.windows(2).any(|w| w[0] >= w[1]) {
        return Err("Calibration grid step is too small for this energy interval.".into());
    }
    Ok(CalibrationSettings {
        delta_e0: grid,
        s02_bounds: [amin, amax],
    })
}

pub fn bound_warning(preview: &CalibrationPreview) -> Option<&'static str> {
    let best = &preview.result.best;
    let at_energy_bound = preview.settings.delta_e0.first() == Some(&best.delta_e0)
        || preview.settings.delta_e0.last() == Some(&best.delta_e0);
    if preview.result.report.amplitude_at_bound == Some(true) || at_energy_bound {
        Some(
            "Estimate reached a search bound. Review the structure, normalization and search interval.",
        )
    } else {
        None
    }
}

pub struct DiagnosticControl {
    interrupt: Interrupt,
    stopping: Arc<AtomicBool>,
}

/// Match a refinement to an already validated checkpoint before displaying it.
pub fn refinement_progress(
    saved: &SavedRun,
    result: &LocalRefinementResult,
) -> Result<Progress, String> {
    result.validate().map_err(|e| e.to_string())?;
    let (calculator, settings) = match saved.checkpoint.as_ref() {
        search::Checkpoint::Rmc(cp) => (cp.calculator_identity(), cp.settings()),
        search::Checkpoint::Evolution { evolution } => (
            evolution.calculator_identity(),
            evolution.session_settings(),
        ),
    };
    if !same_problem(&result.problem, &saved.request.problem)?
        || calculator != result.calculator.as_str()
        || settings != &result.session_settings
        || result.source_attempt != saved.progress.completed
        || result.initial.structures != saved.progress.best.structures
        || result.initial.delta_e0 != saved.progress.best.delta_e0
        || !result.best.evaluation.score.is_finite()
        || result.best.evaluation.score > result.initial.evaluation.score
    {
        return Err("Local refinement does not match this RMC checkpoint.".into());
    }
    let mut display = saved.progress.clone();
    display.initial = Arc::new(result.initial.clone());
    display.best = Arc::new(result.best.clone());
    validate_progress(&display, &saved.request)?;
    Ok(display)
}

pub fn export_refinement(
    directory: &Path,
    saved: &SavedRun,
    result: &LocalRefinementResult,
) -> Result<(), String> {
    use std::io::Write;
    refinement_progress(saved, result)?;
    std::fs::write(
        directory.join("local-refinement.json"),
        serde_json::to_vec_pretty(result).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let configuration = &result.best.structures[0].configuration;
    std::fs::write(
        directory.join("refined.xyz"),
        configuration.to_xyz().map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        directory.join("refined.extxyz"),
        configuration.to_extxyz().map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let data = &result.problem.datasets[0].exafs;
    let mut csv = super::create_csv(directory, "refined-fit-k.csv")?;
    writeln!(csv, "k,experimental,rmc_best,refined").map_err(|e| e.to_string())?;
    for i in 0..data.k.len() {
        writeln!(
            csv,
            "{:.17e},{:.17e},{:.17e},{:.17e}",
            data.k[i],
            data.chi[i],
            result.initial.evaluation.datasets[0].chi[i],
            result.best.evaluation.datasets[0].chi[i]
        )
        .map_err(|e| e.to_string())?;
    }
    csv.flush().map_err(|e| e.to_string())
}
impl DiagnosticControl {
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        if let Ok(guard) = self.interrupt.lock()
            && let Some(cancel) = guard.as_ref()
        {
            cancel();
        }
    }
}
impl Drop for DiagnosticControl {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn spawn_calibration(
    request: Request,
    settings: CalibrationSettings,
) -> (
    DiagnosticControl,
    mpsc::Receiver<Result<CalibrationPreview, String>>,
) {
    let (tx, rx) = mpsc::channel();
    let interrupt: Interrupt = Default::default();
    let stopping = Arc::new(AtomicBool::new(false));
    let control = DiagnosticControl {
        interrupt: interrupt.clone(),
        stopping: stopping.clone(),
    };
    std::thread::spawn(move || {
        let result = calculate_calibration(request, settings, interrupt, stopping);
        let _ = tx.send(result);
    });
    (control, rx)
}

#[cfg(feature = "refeff-runner")]
fn calculate_calibration(
    request: Request,
    settings: CalibrationSettings,
    interrupt: Interrupt,
    stopping: Arc<AtomicBool>,
) -> Result<CalibrationPreview, String> {
    if request.problem.datasets.len() != 1 || request.problem.structures.len() != 1 {
        return Err("Desktop calibration requires one dataset and one structure.".into());
    }
    let options = calibration_options(&request, &settings)?;
    let input = input_key(&request, Some(options.clone()))?;
    let mut calculator = PreparedRefeffCalculator::new(
        options,
        request
            .problem
            .structures
            .iter()
            .map(|s| s.configuration.clone())
            .collect(),
        request.acceleration_settings()?,
    )
    .map_err(|e| e.to_string())?;
    let _monitor = super::monitor::MonitorGuard::start(&request, &calculator, Default::default());
    let token = calculator.cancellation_token();
    *interrupt
        .lock()
        .map_err(|_| "Calibration cancellation state failed")? =
        Some(Box::new(move || token.cancel()));
    if stopping.load(Ordering::Relaxed) {
        return Err("Calibration cancelled.".into());
    }
    let result = calibrate_dataset(&request.problem, 0, &settings, &mut calculator)
        .map_err(|e| e.to_string())?;
    if stopping.load(Ordering::Relaxed) {
        return Err("Calibration cancelled.".into());
    }
    Ok(CalibrationPreview {
        input,
        applied_input: None,
        settings,
        result,
    })
}

pub fn calibration_options(
    request: &Request,
    settings: &CalibrationSettings,
) -> Result<RefeffOptions, String> {
    let mut options = request.calculator.clone();
    // Keep a wider energy search on the subsequent fit from changing the
    // electronic inputs of this independent calibration.
    if let Some(kmax) = request.configured_kmax {
        options.kmax = kmax;
    }
    // Cover every energy candidate before electronic preparation. Never clip
    // a candidate or extrapolate scattering tables beyond their supported k.
    let mut data = request.problem.datasets[0].exafs.clone();
    for (index, &shift) in settings.delta_e0.iter().enumerate() {
        data.delta_e0 = shift;
        let grid = data.theoretical_k().map_err(|error| {
            if shift > 0. && index > 0 {
                let last = settings.delta_e0[index - 1];
                format!(
                    "The ΔE₀ scan exceeds the k window at {shift:+.2} eV. In Advanced settings, set the upper limit to {last:+.2} eV or less, or increase k min."
                )
            } else {
                format!("Check the ΔE₀ scan in Advanced settings. At {shift:+} eV, {error}.")
            }
        })?;
        options.kmax = options.kmax.max(grid.last().unwrap().ceil());
    }
    options.validate().map_err(|e| e.to_string())?;
    Ok(options)
}

pub fn spawn_refinement(
    saved: Box<SavedRun>,
    settings: LocalRefinementSettings,
) -> (
    DiagnosticControl,
    mpsc::Receiver<Result<LocalRefinementResult, String>>,
) {
    let (tx, rx) = mpsc::channel();
    let interrupt: Interrupt = Default::default();
    let stopping = Arc::new(AtomicBool::new(false));
    let control = DiagnosticControl {
        interrupt: interrupt.clone(),
        stopping: stopping.clone(),
    };
    std::thread::spawn(move || {
        let result = calculate_refinement(saved, settings, interrupt, stopping);
        let _ = tx.send(result);
    });
    (control, rx)
}

#[cfg(feature = "refeff-runner")]
fn calculate_refinement(
    saved: Box<SavedRun>,
    settings: LocalRefinementSettings,
    interrupt: Interrupt,
    stopping: Arc<AtomicBool>,
) -> Result<LocalRefinementResult, String> {
    saved.validate()?;
    let request = &saved.request;
    let mut calculator = PreparedRefeffCalculator::new(
        request.calculator.clone(),
        request
            .problem
            .structures
            .iter()
            .map(|s| s.configuration.clone())
            .collect(),
        request.acceleration_settings()?,
    )
    .map_err(|e| e.to_string())?;
    let _monitor = super::monitor::MonitorGuard::start(&request, &calculator, Default::default());
    let token = calculator.cancellation_token();
    *interrupt
        .lock()
        .map_err(|_| "Refinement cancellation state failed")? =
        Some(Box::new(move || token.cancel()));
    if stopping.load(Ordering::Relaxed) {
        return Err("Refinement cancelled.".into());
    }
    let session = search::Session::resume(*saved, &mut calculator).map_err(|e| e.to_string())?;
    session
        .refine_best_with_progress(&settings, &mut calculator, |_| {
            if stopping.load(Ordering::Relaxed) {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        })
        .map_err(|e| e.to_string())
}

#[cfg(not(feature = "refeff-runner"))]
fn calculate_refinement(
    _: Box<SavedRun>,
    _: LocalRefinementSettings,
    _: Interrupt,
    _: Arc<AtomicBool>,
) -> Result<LocalRefinementResult, String> {
    Err("This build has no ReFEFF backend.".into())
}

#[cfg(not(feature = "refeff-runner"))]
fn calculate_calibration(
    _: Request,
    _: CalibrationSettings,
    _: Interrupt,
    _: Arc<AtomicBool>,
) -> Result<CalibrationPreview, String> {
    Err("This build has no ReFEFF backend.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calibration_grid_is_bounded_and_retains_endpoints() {
        let mut draft = Draft::default();
        let settings = calibration_settings(&draft).unwrap();
        assert_eq!(settings.delta_e0.len(), 47);
        assert_eq!(settings.delta_e0[0], -15.);
        assert_eq!(*settings.delta_e0.last().unwrap(), 8.);
        draft.calibration_range = [0., 1.];
        draft.calibration_step = 0.3;
        assert_eq!(calibration_settings(&draft).unwrap().delta_e0.len(), 5);
        draft.calibration_step = 1e-10;
        assert!(calibration_settings(&draft).is_err());
        draft.calibration_step = f64::NAN;
        assert!(calibration_settings(&draft).is_err());
        draft.calibration_step = 0.5;
        draft.calibration_amplitude = [0., 1.];
        assert!(calibration_settings(&draft).is_err());
    }
    #[test]
    fn calibration_identity_tracks_scan_support_independently_of_the_optimizer() {
        let spectrum = super::super::tests::spectrum();
        let template = super::super::tests::request();
        let config = &template.problem.structures[0].configuration;
        let mut draft = Draft::default();
        draft.ranges.rmin = 1.2;
        draft.ranges.kmax = 11.35;
        draft.options.kmax = 12.;
        // The scan fits under 12 Å⁻¹, while the wider energy refinement
        // extends electronic support to 13 Å⁻¹ for the fit alone.
        draft.calibration_range = [-5., 5.];
        let scan = calibration_settings(&draft).unwrap();
        let build = |draft: &Draft| {
            Request::new(&spectrum, config.clone(), draft, template.source.clone()).unwrap()
        };
        let key = |r: &Request| input_key(r, Some(calibration_options(r, &scan).unwrap())).unwrap();
        let refining = build(&draft);
        assert!(refining.settings.energy_refinement.is_some());
        assert_eq!(refining.calculator.kmax, 13.);
        assert_eq!(calibration_options(&refining, &scan).unwrap().kmax, 12.);
        let original = key(&refining);
        let restored: Request =
            serde_json::from_slice(&serde_json::to_vec(&refining).unwrap()).unwrap();
        assert_eq!(key(&restored), original);
        draft.refine_energy = false;
        let fixed = build(&draft);
        assert!(fixed.calculator.kmax < refining.calculator.kmax);
        assert_eq!(original, key(&fixed));
        draft.refine_energy = true;
        for mode in [search::Mode::Genetic, search::Mode::Hybrid] {
            draft.search = mode;
            let population = build(&draft);
            assert_eq!(population.settings.energy_refinement, None);
            assert_eq!(original, key(&population));
        }
        draft.options.kmax = 18.;
        assert_ne!(original, key(&build(&draft)));
    }

    #[test]
    fn old_projects_retain_fixed_moves_and_new_requests_use_auto_moves() {
        let new = Draft::default();
        assert!(new.auto_moves);
        let mut old = serde_json::to_value(&new).unwrap();
        old.as_object_mut().unwrap().remove("auto_moves");
        old["step_size"] = serde_json::json!(0.03);
        let old: Draft = serde_json::from_value(old).unwrap();
        assert!(!old.auto_moves);
        assert_eq!(old.step_size, 0.03);
        let source = Source {
            group_id: None,
            label: "test".into(),
            path: "test.xmu".into(),
            fingerprint: 1,
            recipe: Default::default(),
        };
        let mut draft = new;
        draft.ranges.kmin = 3.;
        draft.ranges.kmax = 10.;
        let spectrum = super::super::tests::spectrum();
        let config = Configuration {
            atoms: vec![
                Atom {
                    atomic_number: 29,
                    position: [0.; 3],
                },
                Atom {
                    atomic_number: 29,
                    position: [2.5, 0., 0.],
                },
            ],
            cell: None,
        };
        let request = Request::new(&spectrum, config.clone(), &draft, source.clone()).unwrap();
        assert!(request.settings.adaptation.is_some());
        let key = input_key(&request, None).unwrap();
        let reloaded: Request =
            serde_json::from_value(serde_json::to_value(&request).unwrap()).unwrap();
        assert_eq!(key, input_key(&reloaded, None).unwrap());
        draft.delta_e0 = 1.;
        assert_ne!(
            key,
            input_key(
                &Request::new(&spectrum, config, &draft, source).unwrap(),
                None
            )
            .unwrap()
        );
    }
}
