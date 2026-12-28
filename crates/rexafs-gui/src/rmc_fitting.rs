//! Desktop RMC input snapshots, incremental execution and durable recovery.
//! The numerical algorithm remains in rexafs::rmc.
pub mod diagnostics;
pub mod memory;
#[cfg(feature = "refeff-runner")]
mod monitor;
pub mod range_residual;
pub mod search;
pub mod shell;
pub mod structural;
use crate::{
    fitting::{FitRanges, FitSpaceSpec},
    group_identity::GroupId,
    params::PipelineParams,
};
use rexafs::{
    Spectrum,
    rmc::*,
    structure::{Edge, Element, Structure},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

#[cfg(feature = "refeff-runner")]
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitMode {
    #[default]
    Path,
    Rmc,
}
impl FitMode {
    pub const ALL: [Self; 2] = [Self::Path, Self::Rmc];
    pub fn label(self) -> &'static str {
        match self {
            Self::Path => "Path fitting",
            Self::Rmc => "RMC",
        }
    }
}

/// Desktop limits on extra passes from the best improved gradient start.
pub const GRADIENT_PASSES: [usize; 3] = [0, 4, 32];

fn no_passes(passes: &usize) -> bool {
    *passes == 0
}

fn legacy_gradient_paths() -> GradientPaths {
    GradientPaths::Single
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub repeats: [usize; 3],
    pub steps: usize,
    pub search: search::Mode,
    /// Since 0.3.0, new fits differentiate pairs and triangles. The full
    /// EXAFS calculation keeps the configured radius and leg limit, including
    /// four-leg paths by default. Earlier projects retain radial proposals.
    #[serde(default = "legacy_gradient_paths")]
    pub gradient_paths: GradientPaths,
    /// Number of independent seeded starts for the optional gradient fit.
    pub gradient_starts: usize,
    /// Upper limit on further passes from the best checked gradient start.
    /// Four by default for new fits. Zero keeps the quick fit. Only the
    /// separate RMC gradient fit uses this.
    #[serde(default, skip_serializing_if = "no_passes")]
    pub gradient_passes: usize,
    /// Use checked gradient fits to seed a new genetic or hybrid population.
    /// Available since 0.2.18 and off by default. Resuming uses the saved population.
    pub seed_evolution: bool,
    pub evolution: EvolutionSettings,
    pub step_size: f64,
    /// New drafts use bounded feedback and cooling; old projects stay fixed.
    #[serde(default)]
    pub auto_moves: bool,
    /// Total CPU budget; None uses available CPUs (at most 64). Historical
    /// projects retain one worker until the user selects automatic parallelism.
    #[serde(default = "legacy_workers")]
    pub workers: Option<usize>,
    /// Let spare workers evaluate independent paths in a smaller absorber batch.
    #[serde(default)]
    pub parallel_paths: bool,
    /// Since 0.2.12: None adapts the runtime cache budget to available memory.
    /// Some(mib) is a fixed payload limit; electronic tables are separate.
    pub cache_mib: Option<usize>,
    /// Since 0.2.12: None resolves a path-count guard from available RAM at new-run
    /// submission. An explicit count overrides it; existing runs keep their limit.
    pub max_total_paths: Option<usize>,
    /// Structural diagnostics use a fixed radial interval and bounded sample history.
    pub structural: structural::Settings,
    pub temperature: f64,
    pub max_displacement: f64,
    pub min_distance: f64,
    pub seed: u64,
    pub absorber: u8,
    pub edge: Edge,
    pub fixed_atoms: String,
    pub absorber_atoms: String,
    pub s02: f64,
    pub delta_e0: f64,
    /// Refine theory ΔE₀ with fixed S₀² for new RMC and gradient fits.
    /// Projects predating this setting keep their original fixed calibration.
    #[serde(default)]
    pub refine_energy: bool,
    #[serde(default)]
    pub energy_refinement: EnergyRefinement,
    #[serde(default = "legacy_scan_bounds")]
    pub calibration_range: [f64; 2],
    pub calibration_step: f64,
    pub calibration_amplitude: [f64; 2],
    pub options: RefeffOptions,
    #[serde(default = "legacy_rmc_ranges")]
    pub ranges: FitRanges,
    /// Copied Transform window and sampling settings. Older projects retain the
    /// historical fitting defaults until Use spectrum ranges is selected.
    pub transform_settings: Option<rexafs::xafs::fitting::FeffFitTransform>,
    pub constraints: Constraints,
}
fn legacy_scan_bounds() -> [f64; 2] {
    EnergyRefinement::default().bounds
}

fn legacy_rmc_ranges() -> FitRanges {
    FitRanges {
        follow_transform: false,
        follow_window: false,
        kweights: vec![2.],
        ..Default::default()
    }
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            repeats: [2; 3],
            steps: 10_000,
            search: search::Mode::Rmc,
            gradient_paths: GradientPaths::default(),
            gradient_starts: 1,
            gradient_passes: 4,
            seed_evolution: false,
            evolution: EvolutionSettings {
                local_steps: 1,
                ..Default::default()
            },
            step_size: 0.05,
            auto_moves: true,
            workers: None,
            parallel_paths: true,
            cache_mib: None,
            max_total_paths: None,
            structural: structural::Settings::default(),
            temperature: 0.001,
            max_displacement: 0.2,
            min_distance: 1.,
            seed: 20260918,
            absorber: 29,
            edge: Edge::K,
            fixed_atoms: "0".into(),
            absorber_atoms: String::new(),
            s02: 1.,
            delta_e0: 0.,
            refine_energy: true,
            // Until a spectrum supplies the actual window, k_min = 2,
            // dk = 1 and a 0.05 Å⁻¹ margin leave support from 1.45 Å⁻¹.
            // At 0.5 eV spacing the last supported positive shift is +8 eV.
            energy_refinement: EnergyRefinement {
                bounds: [-15., 8.],
                ..Default::default()
            },
            calibration_range: [-15., 8.],
            calibration_step: 0.5,
            calibration_amplitude: [0.5, 1.2],
            options: RefeffOptions {
                path_criteria: [0., 0.],
                ..Default::default()
            },
            ranges: FitRanges {
                dk: 1.,
                ..legacy_rmc_ranges()
            },
            transform_settings: None,
            constraints: Constraints::default(),
        }
    }
}
impl Draft {
    /// Population searches use a common fixed shift. Retain the user's
    /// preference when switching back to RMC or Gradient fit.
    pub fn refines_energy(&self) -> bool {
        self.search == search::Mode::Rmc && self.refine_energy
    }

    pub fn gradient_available(&self) -> bool {
        self.options.polarization.is_none()
    }

    pub fn enabled_gradient_starts(&self) -> Option<usize> {
        (self.gradient_available() && (self.search == search::Mode::Rmc || self.seed_evolution))
            .then_some(self.gradient_starts)
    }

    pub fn enabled_gradient_passes(&self) -> Option<usize> {
        (self.search == search::Mode::Rmc && self.gradient_available())
            .then_some(self.gradient_passes)
    }

    pub fn evolution_settings(&self) -> Result<Option<EvolutionSettings>, String> {
        if self.search == search::Mode::Rmc {
            return Ok(None);
        }
        let mut settings = self.evolution.clone();
        if self.search == search::Mode::Genetic {
            settings.local_steps = 0;
        } else if settings.local_steps == 0 {
            return Err("Hybrid search needs at least one local attempt per child.".into());
        }
        settings.validate().map_err(|e| e.to_string())?;
        if settings.generations == 0 || settings.generations > 1_000_000_000 {
            return Err("Choose 1–1,000,000,000 generations.".into());
        }
        Ok(Some(settings))
    }
    pub fn resolved_workers(&self) -> Result<usize, String> {
        let workers = self.workers.unwrap_or_else(available_workers);
        if !(1..=64).contains(&workers) {
            return Err("Choose 1–64 CPU workers, or Auto.".into());
        }
        Ok(workers)
    }
    fn transform(&self) -> rexafs::xafs::fitting::FeffFitTransform {
        let ranges = self.ranges.transform();
        let Some(mut transform) = self.transform_settings.clone() else {
            return ranges;
        };
        transform.kmin = ranges.kmin;
        transform.kmax = ranges.kmax;
        transform.rmin = ranges.rmin;
        transform.rmax = ranges.rmax;
        transform.kweight = ranges.kweight;
        transform.kweights = ranges.kweights;
        transform.fitspace = ranges.fitspace;
        transform
    }

    /// Fast form validation without preparing scattering or copying a spectrum.
    /// The native Spectrum adapter and session still validate the full problem
    /// at submission; this supplies actionable errors while editing the form.
    pub fn validate_form(
        &self,
        spectrum: &Spectrum,
        configuration: &Configuration,
    ) -> Result<(), String> {
        self.resolved_workers()?;
        memory::validate_manual(self.cache_mib)?;
        memory::validate_catalogue_limit(self.max_total_paths)?;
        self.structural.validate()?;
        self.evolution_settings()?;
        if !matches!(self.enabled_gradient_starts(), None | Some(1 | 8 | 32)) {
            return Err("Choose 1, 8 or 32 gradient starts.".into());
        }
        if self
            .enabled_gradient_passes()
            .is_some_and(|p| !GRADIENT_PASSES.contains(&p))
        {
            return Err("Choose Off, 4 or 32 structure passes.".into());
        }
        if spectrum.k().is_none() || spectrum.chi().is_none() {
            return Err("Prepare χ(k) in Process › Background before starting RMC.".into());
        }
        let rbkg = crate::fitting::spectrum_rbkg(spectrum)
            .ok_or("Prepare the spectrum with AUTOBK in Process › Background first.")?;
        self.ranges.validate_background(rbkg)?;
        if !self.s02.is_finite() || self.s02 <= 0. {
            return Err("S₀² must be positive. Use an independently calibrated amplitude.".into());
        }
        if !self.delta_e0.is_finite() {
            return Err("Set a finite fit ΔE₀ in eV.".into());
        }
        if self.refines_energy() {
            self.energy_refinement
                .validate()
                .map_err(|e| e.to_string())?;
            let [lo, hi] = self.energy_refinement.bounds;
            if self.delta_e0 < lo || self.delta_e0 > hi {
                return Err(format!(
                    "Starting ΔE₀ ({:+.2} eV) is outside {lo:+.2} to {hi:+.2} eV. Adjust the refinement bounds in Advanced settings or choose Fixed.",
                    self.delta_e0
                ));
            }
        }
        for (name, value) in [
            ("Move size", self.step_size),
            ("Maximum displacement", self.max_displacement),
            ("Minimum distance", self.min_distance),
        ] {
            if !value.is_finite() || value <= 0. {
                return Err(format!("{name} must be positive, in Å."));
            }
        }
        if !self.temperature.is_finite() || self.temperature < 0. {
            return Err("Metropolis tolerance must be zero or positive.".into());
        }
        if !(1..=1_000_000_000).contains(&self.steps) {
            return Err("Set an attempt budget between 1 and 1,000,000,000.".into());
        }
        let weights = self.transform().effective_kweights();
        if weights.len() != 1 || !(0. ..=3.).contains(&weights[0]) || weights[0].fract() != 0. {
            return Err("Choose one integer k weight from 0 through 3.".into());
        }
        self.options.validate().map_err(|e| e.to_string())?;
        self.k_support(spectrum)?;
        selected_absorbers(configuration, self)?;
        if atom_indices(&self.fixed_atoms, configuration.atoms.len())?.len()
            == configuration.atoms.len()
        {
            return Err(
                "At least one atom must remain movable; reduce the fixed atom selection.".into(),
            );
        }
        Ok(())
    }

    /// Measured endpoints and the low-k margin in Å⁻¹, before any energy
    /// shift. Include the half-taper and one sample for interpolation.
    fn measured_k_window(&self, spectrum: &Spectrum) -> Result<([f64; 2], f64), String> {
        let k = spectrum
            .k()
            .filter(|k| k.len() >= 2)
            .ok_or("Prepare χ(k) in Process › Background first.")?;
        let transform = self.transform();
        let step = transform.kstep.unwrap_or(k[1] - k[0]);
        let lo = (transform.kmin - transform.dk / 2. - step).max(k[0]);
        let hi = (transform.kmax + transform.dk2.unwrap_or(transform.dk) / 2. + step)
            .min(k[k.len() - 1]);
        // The processed k grid is increasing. Borrow its inclusive window so
        // that editing a field does not copy the selected spectrum on each frame.
        let selected = k
            .get(k.partition_point(|&x| x < lo)..k.partition_point(|&x| x <= hi))
            .unwrap_or_default();
        if selected.len() < 2
            || selected[0] > transform.kmin
            || selected[selected.len() - 1] < transform.kmax
        {
            return Err("The k fit range must lie inside the measured spectrum.".into());
        }
        Ok((
            [selected[0], selected[selected.len() - 1]],
            transform.dk / 2. + step,
        ))
    }

    /// Check the requested shifts against the entire sampled window.
    fn k_support(&self, spectrum: &Spectrum) -> Result<[f64; 2], String> {
        use rexafs::xafs::xafsutils::constants::ETOK;
        let ([first, last], margin) = self.measured_k_window(spectrum)?;
        let [shift_min, shift_max] = if self.refines_energy() {
            self.energy_refinement
                .validate()
                .map_err(|e| e.to_string())?;
            self.energy_refinement.bounds
        } else {
            [self.delta_e0; 2]
        };
        let shifted = first.powi(2) - ETOK * shift_max;
        if shifted < 0. {
            let minimum = (ETOK * shift_max).max(0.).sqrt() + margin;
            if self.refines_energy() {
                return Err(format!(
                    "The ΔE₀ maximum ({shift_max:+.2} eV) needs k min above {minimum:.2} Å⁻¹ to retain the Fourier taper. Increase k min or reduce the maximum in Advanced settings."
                ));
            }
            return Err(format!(
                "This ΔE₀ needs k min above {minimum:.2} Å⁻¹ to retain the Fourier taper. Increase k min or review the calibration."
            ));
        }
        let required = (last.powi(2) - ETOK * shift_min).sqrt();
        if !required.is_finite() || required > 30. {
            return Err("The fit window and ΔE₀ require ReFEFF support above 30 Å⁻¹. Reduce k max or review ΔE₀.".into());
        }
        Ok([first, last])
    }

    /// Copy the spectrum's Transform bounds, windows, widths and forward sampling.
    /// Clip k bounds only to measured support. Explicit Back FT R bounds are used;
    /// absent bounds start above AUTOBK Rbkg and at 4 Å. Leave calibration explicit.
    pub fn use_spectrum_ranges(
        &mut self,
        spectrum: &Spectrum,
        recipe: &PipelineParams,
    ) -> Result<(), String> {
        let k = spectrum
            .k()
            .ok_or("Prepare the spectrum in Process › Background first.")?;
        let rbkg = crate::fitting::spectrum_rbkg(spectrum)
            .ok_or("The processed spectrum needs a saved AUTOBK Rbkg.")?;
        if k.len() < 2 || !rbkg.is_finite() {
            return Err("Incomplete processed spectrum.".into());
        }
        let mut forward = crate::params::forward_settings(recipe)?;
        forward.fill_parameter(&nalgebra::DVector::from_column_slice(k));
        let kmin = forward.kmin.unwrap().max(k[0]);
        let kmax = forward.kmax.unwrap().min(k[k.len() - 1]);
        if !kmin.is_finite() || !kmax.is_finite() || kmax <= kmin {
            return Err(
                "The selected spectrum has insufficient k support for these starting ranges."
                    .into(),
            );
        }
        let weight = forward.kweight.unwrap();
        let back = rexafs::xafs::xrayfft::XrayFFTR::default();
        let transform = rexafs::xafs::fitting::FeffFitTransform {
            dk: forward.dk.unwrap(),
            dk2: forward.dk2,
            window: forward.window.unwrap(),
            nfft: forward.nfft.unwrap(),
            kstep: forward.kstep,
            dr: recipe.bft_dr.or(back.dr).unwrap(),
            dr2: recipe.bft_dr2,
            rwindow: recipe.bft_window.or(back.window).unwrap(),
            ..Default::default()
        };
        self.ranges = FitRanges {
            follow_transform: false,
            follow_window: false,
            kmin,
            kmax,
            rmin: recipe.bft_rmin.unwrap_or(rbkg + 0.15),
            rmax: recipe.bft_rmax.unwrap_or(4_f64.max(rbkg + 1.15)),
            kweight: weight,
            kweights: vec![weight],
            fitspace: FitSpaceSpec::R,
            noise: false,
            ..Default::default()
        };
        self.transform_settings = Some(transform);
        Ok(())
    }
}

fn legacy_workers() -> Option<usize> {
    Some(1)
}
fn one_worker() -> usize {
    1
}
/// Available logical CPUs, bounded by the prepared calculator's resource limit.
pub fn available_workers() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(64))
}

/// Geometry-only preview. No ReFEFF, potentials or path enumeration are run.
pub fn build_preview(structure: &Structure, repeats: [usize; 3]) -> Result<Configuration, String> {
    Configuration::from_structure(structure, repeats).map_err(|e| e.to_string())
}

/// Flag obvious missing path coverage without equating Fourier R with a bond
/// length. A shorter fit interval still needs scientific model validation.
pub fn path_coverage_warning(rmax: f64, path_radius: f64) -> Option<String> {
    (rmax.is_finite() && path_radius.is_finite() && rmax > path_radius).then(|| {
        format!("R fit ends at {rmax:.1} Å; paths stop at {path_radius:.1} Å. Review the path radius or fit range.")
    })
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub draft: Draft,
    pub structure: Option<Structure>,
    pub configuration: Option<Configuration>,
    pub label: String,
    pub spectrum_defaults_applied: bool,
    pub saved: Option<Box<SavedRun>>,
    pub calibration: Option<Box<diagnostics::CalibrationPreview>>,
    pub refinement: Option<Box<LocalRefinementResult>>,
}
impl Project {
    /// Validate loaded results before any frame is displayed or exported.
    /// A mismatched refinement leaves the original checkpoint available.
    pub fn restore_results(&mut self) -> Result<(), String> {
        let Some(saved) = &self.saved else {
            return if self.refinement.take().is_some() {
                Err("Ignored a local refinement with no saved RMC checkpoint.".into())
            } else {
                Ok(())
            };
        };
        if let Err(error) = saved.validate() {
            self.saved = None;
            self.refinement = None;
            return Err(error);
        }
        if let Some(result) = &self.refinement
            && let Err(error) = diagnostics::refinement_progress(saved, result)
        {
            self.refinement = None;
            return Err(format!("Ignored a local refinement. {error}"));
        }
        Ok(())
    }

    /// Choose feasible starting shifts once, before the user edits a new fit.
    /// Copying Transform settings later must preserve explicit search bounds.
    pub fn use_spectrum_ranges(
        &mut self,
        spectrum: &Spectrum,
        recipe: &PipelineParams,
    ) -> Result<(), String> {
        use rexafs::xafs::xafsutils::constants::ETOK;
        self.draft.use_spectrum_ranges(spectrum, recipe)?;
        if !self.spectrum_defaults_applied && self.calibration.is_none() {
            let ([first, last], _) = self.draft.measured_k_window(spectrum)?;
            // Keep every shifted sample within the calculator's 0–30 Å⁻¹
            // support, including the taper and the interpolation margin.
            let defaults = Draft::default();
            let step = defaults.calibration_step;
            let lower = ((last * last - 30. * 30.) / ETOK / step).ceil() * step;
            let upper = (first * first / ETOK / step).floor() * step;
            let [min, max] = EnergyRefinement::default().bounds;
            let bounds = [min.max(lower), max.min(upper)];
            if bounds[0] < bounds[1]
                && self.draft.calibration_range == defaults.calibration_range
                && self.draft.calibration_step == step
            {
                self.draft.calibration_range = bounds;
            }
            if bounds[0] < bounds[1]
                && (bounds[0]..=bounds[1]).contains(&self.draft.delta_e0)
                && self.draft.energy_refinement == defaults.energy_refinement
            {
                self.draft.energy_refinement.bounds = bounds;
            }
        }
        self.spectrum_defaults_applied = true;
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Source {
    pub group_id: Option<GroupId>,
    pub label: String,
    pub path: PathBuf,
    pub fingerprint: u64,
    pub recipe: PipelineParams,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub problem: EnsembleProblem,
    pub settings: SessionSettings,
    pub calculator: RefeffOptions,
    /// Original k limit in Å⁻¹ when the fit expanded it automatically.
    /// A separate calibration scan derives its own support from this value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    configured_kmax: Option<f64>,
    pub catalogue: PathCatalogueSettings,
    /// New jobs share exactly matching canonical electronic inputs. Older saved
    /// requests retain historical ordering and calculator identity on resume.
    #[serde(default)]
    pub reuse_electronic_inputs: bool,
    /// Resolved thread budget captured at submission; resume never redetects CPUs.
    #[serde(default = "one_worker")]
    pub workers: usize,
    #[serde(default)]
    pub parallel_paths: bool,
    /// Runtime resource policy, excluded from scientific calculator identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_mib: Option<usize>,
    /// Resolved catalogue guard captured at submission. None preserves the
    /// historical one-million-path limit and calculator identity on old resumes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_paths: Option<usize>,
    /// None preserves historical runs without structural sampling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structural: Option<structural::Settings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evolution: Option<EvolutionSettings>,
    pub source: Source,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CacheStats {
    pub exact: u64,
    pub reused_active: u64,
    pub requests: u64,
    pub geometry_hits: u64,
    pub bytes: usize,
    pub setup_seconds: f64,
    pub evaluation_seconds: f64,
    #[serde(default)]
    pub electronic_preparations: usize,
    #[serde(default)]
    pub shared_electronic_contexts: usize,
    #[serde(default)]
    pub limit_bytes: usize,
    #[serde(default)]
    pub minimum_bytes: usize,
    #[serde(default)]
    pub snapshot_hits: u64,
    #[serde(default)]
    pub cold_misses: u64,
    #[serde(default)]
    pub repeat_misses: u64,
    #[serde(default)]
    pub evictions: u64,
    #[serde(default)]
    pub oversized: u64,
    #[serde(default)]
    pub snapshots: usize,
    #[serde(default)]
    pub contexts: usize,
}
impl CacheStats {
    /// Round up to a limit the user can enter in whole MiB.
    pub fn minimum_mib(&self) -> usize {
        self.minimum_bytes.div_ceil(memory::MIB)
    }

    /// Warn about current capacity, not normal cold preparation or low reuse
    /// caused by moving many atoms. Historical misses remain visible in details.
    pub fn warning(&self) -> Option<String> {
        (self.minimum_bytes > self.limit_bytes).then(|| format!(
            "The fit can continue with a {} MiB cache. Keeping one snapshot per absorber needs about {} MiB. Raise the limit only if memory is available.",
            self.limit_bytes / memory::MIB,
            self.minimum_mib(),
        ))
    }
    pub fn active_reuse(&self) -> Option<f64> {
        let total = self.exact + self.reused_active;
        (total > 0).then(|| self.reused_active as f64 / total as f64)
    }
}

#[derive(Clone)]
pub struct CalculationProgress {
    pub description: String,
    pub elapsed_seconds: f64,
    pub gradient_starts: usize,
    pub gradient_passes: usize,
    #[cfg(feature = "refeff-runner")]
    pub gradient: Option<GradientActivity>,
    pub cache: CacheStats,
    pub budget: memory::CacheBudget,
    /// Recent capacity misses; normal cold preparation never triggers this.
    pub cache_warning: Option<String>,
}
type Telemetry = Arc<Mutex<Option<CalculationProgress>>>;

/// One score per full evaluation and only the leading spectrum. The input
/// occupies index zero. None of this provisional data is a checkpoint.
#[derive(Clone, Default)]
pub struct GradientTrace {
    pub scores: Vec<f64>,
    pub best: usize,
    pub chi: Arc<[f64]>,
    /// ΔE₀ in eV for the same best spectrum, present only when refined.
    pub best_shift: Option<f64>,
}

impl GradientTrace {
    #[cfg(any(feature = "refeff-runner", test))]
    fn record(&mut self, score: f64, chi: &[f64], shift: Option<f64>) {
        if self.scores.is_empty() || score < self.scores[self.best] {
            self.best = self.scores.len();
            self.chi = Arc::from(chi);
            self.best_shift = shift;
        }
        self.scores.push(score);
    }

    /// The saved report keeps just the selected start for an ensemble.
    /// Use only before any subsequent Monte Carlo move can change the curve.
    pub fn saved(report: &GradientReport, best: &EnsembleState) -> Self {
        let mut scores = vec![report.score_before];
        scores.extend_from_slice(&report.rejected_scores);
        scores.extend(report.trial_score);
        if let Some(refinement) = &report.refinement {
            for pass in &refinement.passes {
                scores.extend_from_slice(&pass.rejected_scores);
                scores.extend(pass.trial_score);
            }
        }
        Self {
            best: scores
                .iter()
                .position(|&v| v == report.best_score())
                .unwrap_or(0),
            scores,
            chi: Arc::from(best.evaluation.datasets[0].chi.as_slice()),
            best_shift: best.delta_e0.first().copied(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Progress {
    pub initial: Arc<EnsembleState>,
    pub best: Arc<EnsembleState>,
    pub current_score: f64,
    pub completed: usize,
    pub limit: usize,
    pub accepted: usize,
    pub constraint_rejected: usize,
    pub history: Vec<SessionStep>,
    pub trend: ResidualTrendReport,
    pub cache: CacheStats,
    pub setup_seconds: f64,
    pub elapsed_seconds: f64,
    #[serde(default)]
    pub move_scale: Option<f64>,
    #[serde(default)]
    pub recent_acceptance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structural: Option<Arc<structural::History>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structural_error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evolution_history: Vec<EvolutionGeneration>,
    #[serde(default)]
    pub local_attempts: usize,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedRun {
    pub version: u32,
    pub request: Request,
    // Clones of a saved run share the immutable population or trajectory.
    pub checkpoint: Arc<search::Checkpoint>,
    pub progress: Progress,
    pub status: String,
}

// Checkpoints and calibration estimates both record the prepared calculator's
// identity. Only show a version in reports if the stored value parses as one.
fn prepared_refeff_version(identity: &str) -> Option<&str> {
    let (version, digest) = identity
        .strip_prefix("rexafs-prepared-refeff-")?
        .split_once("-v1/")?;
    semver::Version::parse(version).ok()?;
    (digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())).then_some(version)
}

impl SavedRun {
    /// Reuse the scientific inputs without mutating the saved run. Cache
    /// capacity is local to the machine that will prepare the calculator.
    pub fn request_with_cache(&self, cache_mib: Option<usize>) -> Request {
        let mut request = self.request.clone();
        request.cache_mib = cache_mib;
        request
    }

    /// Read the version used to score this run, even when exporting it from a
    /// newer desktop. The full identity and numerical checks still govern resume.
    pub fn refeff_version(&self) -> Option<&str> {
        let identity = match self.checkpoint.as_ref() {
            search::Checkpoint::Rmc(cp) => cp.calculator_identity(),
            search::Checkpoint::Evolution { evolution } => evolution.calculator_identity(),
        };
        prepared_refeff_version(identity)
    }

    pub fn gradient_report(&self) -> Option<&GradientReport> {
        match self.checkpoint.as_ref() {
            search::Checkpoint::Rmc(cp) => cp.gradient_report(),
            search::Checkpoint::Evolution { evolution } => evolution.gradient_report(),
        }
    }

    /// A saved coordinate fit with no subsequent Monte Carlo attempts.
    /// A seeded population has its own generation and diversity diagnostics.
    pub fn gradient_only(&self) -> bool {
        self.progress.completed == 0
            && self.request.evolution.is_none()
            && self.gradient_report().is_some()
    }

    pub fn gradient_updates(&self) -> &[EvolutionGradientUpdate] {
        match self.checkpoint.as_ref() {
            search::Checkpoint::Rmc(_) => &[],
            search::Checkpoint::Evolution { evolution } => evolution.gradient_updates(),
        }
    }

    pub fn incompatible_refeff(&self) -> Option<&str> {
        #[cfg(feature = "refeff-runner")]
        {
            self.refeff_version().filter(|&v| v != REFEFF_VERSION)
        }
        #[cfg(not(feature = "refeff-runner"))]
        None
    }

    /// Check result dimensions before displaying/exporting untrusted project files.
    /// Numerical checkpoint validation is also performed by RmcSession::resume.
    pub fn validate(&self) -> Result<(), String> {
        memory::validate_manual(self.request.cache_mib)?;
        memory::validate_catalogue_limit(self.request.max_total_paths)?;
        match (
            self.version,
            &self.request.evolution,
            self.checkpoint.as_ref(),
        ) {
            (2, Some(settings), search::Checkpoint::Evolution { evolution }) => {
                validate_progress(&self.progress, &self.request)?;
                evolution
                    .validate_gradient_report()
                    .map_err(|e| e.to_string())?;
                if evolution.gradient_report().is_some_and(|report| {
                    report.score_before != self.progress.initial.evaluation.score
                }) {
                    return Err(
                        "Saved gradient baseline differs from the initial objective.".into(),
                    );
                }
                settings.validate().map_err(|e| e.to_string())?;
                if self.request.settings.energy_refinement.is_some() {
                    return Err("Evolutionary checkpoints require fixed ΔE₀.".into());
                }
                // A continuation may change only the total generation limit.
                let mut settings = settings.clone();
                settings.generations = evolution.settings().generations;
                if evolution.settings() != &settings
                    || evolution.session_settings() != &self.request.settings
                    || !same_problem(evolution.problem(), &self.request.problem)?
                    || evolution.best() != Some(self.progress.best.as_ref())
                    || evolution.completed() != self.progress.completed
                    || evolution.settings().generations != self.progress.limit
                    || evolution.local_completed() != self.progress.local_attempts
                    || evolution.history() != self.progress.evolution_history.as_slice()
                    || self.progress.initial.structures != self.request.problem.structures
                {
                    return Err(
                        "Saved evolutionary results differ from their numerical checkpoint.".into(),
                    );
                }
            }
            (1, None, search::Checkpoint::Rmc(checkpoint)) => {
                validate_progress_states(
                    &self.progress,
                    &self.request,
                    Some(checkpoint.current()),
                )?;
                checkpoint
                    .validate_gradient_report()
                    .map_err(|e| e.to_string())?;
                for (key, matches) in [
                    (
                        "problem",
                        same_problem(checkpoint.problem(), &self.request.problem)?,
                    ),
                    (
                        "initial",
                        checkpoint.initial() == self.progress.initial.as_ref(),
                    ),
                    ("best", checkpoint.best() == self.progress.best.as_ref()),
                    (
                        "current score",
                        checkpoint.current().evaluation.score == self.progress.current_score,
                    ),
                    (
                        "history",
                        checkpoint.history() == self.progress.history.as_slice(),
                    ),
                    (
                        "completed",
                        checkpoint.completed() == self.progress.completed,
                    ),
                    (
                        "limit",
                        checkpoint.settings().moves.steps == self.progress.limit,
                    ),
                ] {
                    if !matches {
                        return Err(format!(
                            "Saved RMC {key} differs from its numerical checkpoint."
                        ));
                    }
                }
                // Avoid copying settings unless the request changed for a continuation.
                if checkpoint.settings() != &self.request.settings {
                    let mut settings = self.request.settings.clone();
                    settings.moves.steps = checkpoint.settings().moves.steps;
                    if checkpoint.settings() != &settings {
                        return Err(
                            "Saved RMC settings differ from their numerical checkpoint.".into()
                        );
                    }
                }
            }
            _ => return Err("Unsupported desktop RMC checkpoint version.".into()),
        }
        Ok(())
    }
}

// XrayFFTF equality intentionally omits its complex transform. Compare that
// cache separately because the source spectrum is part of the saved provenance.
// Only the serialized cache exposes easyfft's original input length.
fn same_problem(left: &EnsembleProblem, right: &EnsembleProblem) -> Result<bool, String> {
    if left != right {
        return Ok(false);
    }
    for (a, b) in left.datasets.iter().zip(&right.datasets) {
        let a = a.source.as_ref().and_then(|s| s.spectrum().chir());
        let b = b.source.as_ref().and_then(|s| s.spectrum().chir());
        match (a, b) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                if serde_json::to_vec(a).map_err(|e| e.to_string())?
                    != serde_json::to_vec(b).map_err(|e| e.to_string())?
                {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// In 0.3.0, count atoms limited by the original displacement sphere.
/// Positions are unwrapped Cartesian coordinates in Å. A tolerance of 10⁻¹² Å
/// includes positions projected just inside the boundary by the optimizer.
pub fn displacement_limit_summary(request: &Request, best: &Configuration) -> Option<String> {
    let limit = request.settings.moves.max_displacement?;
    let initial = &request.problem.structures[0].configuration;
    let count = initial
        .atoms
        .iter()
        .zip(&best.atoms)
        .filter(|(a, b)| {
            let distance = a
                .position
                .iter()
                .zip(&b.position)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f64>()
                .sqrt();
            distance + 1e-12 >= limit
        })
        .count();
    (count > 0).then(||format!(
        "{count} of {} atoms reached the {limit} Å displacement limit. Check sensitivity to this limit before interpreting disorder.",
        best.atoms.len()
    ))
}

pub fn validate_progress(p: &Progress, request: &Request) -> Result<(), String> {
    validate_progress_states(p, request, None)
}

fn validate_progress_states(
    p: &Progress,
    request: &Request,
    current: Option<&EnsembleState>,
) -> Result<(), String> {
    let problem = &request.problem;
    if let Some(settings) = &request.structural {
        settings.validate()?;
        if settings.generations != request.evolution.is_some()
            || (settings.generations && settings.stride != 1)
        {
            return Err("Structural sampling units differ from the search method.".into());
        }
    }
    if problem.datasets.len() != 1 || problem.structures.len() != 1 {
        return Err("The desktop RMC viewer requires one spectrum and one structure.".into());
    }
    let data = &problem.datasets[0];
    let centers = request.absorbers();
    let atoms = problem.structures[0].configuration.atoms.len();
    if data.absorbers_by_structure.len() > 1
        || centers.is_empty()
        || centers.iter().any(|&index| index >= atoms)
    {
        return Err("Saved RMC absorbing sites do not match the structure.".into());
    }
    let n = data.exafs.k.len();
    if n < 2
        || data.exafs.chi.len() != n
        || !matches!(data.objective, Objective::R(_))
        || !data
            .exafs
            .k
            .iter()
            .chain(&data.exafs.chi)
            .all(|x| x.is_finite())
        || !data.exafs.k.windows(2).all(|x| x[1] > x[0])
    {
        return Err("Invalid saved RMC spectrum or objective.".into());
    }
    for state in [p.initial.as_ref(), p.best.as_ref()]
        .into_iter()
        .chain(current)
    {
        let shifts = state.energy_shifts(problem).map_err(|e| e.to_string())?;
        if let Some(policy) = &request.settings.energy_refinement {
            policy.validate().map_err(|e| e.to_string())?;
            if state.delta_e0.len() != problem.datasets.len()
                || shifts
                    .iter()
                    .any(|v| *v < policy.bounds[0] || *v > policy.bounds[1])
            {
                return Err("Saved RMC ΔE₀ is missing or outside its bounds.".into());
            }
        } else if !state.delta_e0.is_empty() {
            return Err("Fixed-energy RMC result contains refined shifts.".into());
        }
        if state.structures.len() != 1
            || state.structures[0].configuration.atoms.len() != atoms
            || state.evaluation.datasets.len() != 1
            || state.evaluation.datasets[0].chi.len() != n
            || !state.evaluation.datasets[0]
                .chi
                .iter()
                .all(|x| x.is_finite())
            || !state.evaluation.score.is_finite()
            || !state.penalty.is_finite()
        {
            return Err("Invalid saved RMC result dimensions or values.".into());
        }
        let structure = &state.structures[0];
        let input = &problem.structures[0];
        structure
            .configuration
            .validate()
            .map_err(|e| e.to_string())?;
        if structure.configuration.cell != input.configuration.cell
            || structure
                .configuration
                .atoms
                .iter()
                .zip(&input.configuration.atoms)
                .any(|(a, b)| a.atomic_number != b.atomic_number)
            || structure.movable_atoms != input.movable_atoms
        {
            return Err(
                "Saved RMC cell, element order or movement rules differ from the input.".into(),
            );
        }
    }
    if let Some(history) = &p.structural {
        if request.structural.as_ref() != Some(&history.settings) || history.centers != centers {
            return Err(
                "Structural history differs from the saved sampling settings or centers.".into(),
            );
        }
        history.validate(&problem.structures[0].configuration, p.completed)?;
    }
    let attempts = if request.evolution.is_some() {
        p.local_attempts
    } else {
        p.completed
    };
    if p.evolution_history.iter().any(|g| {
        g.generation > p.completed
            || !g.best_score.is_finite()
            || g.mean_score.is_some_and(|v| !v.is_finite())
            || !g.diversity.is_finite()
    }) {
        return Err("Invalid saved evolutionary progress.".into());
    }
    if p.completed > p.limit
        || p.accepted > attempts
        || p.constraint_rejected > attempts
        || !p.current_score.is_finite()
        || !p.elapsed_seconds.is_finite()
        || p.elapsed_seconds < 0.
        || p.history
            .iter()
            .any(|h| h.step > p.completed || !h.score.is_finite() || !h.best_score.is_finite())
    {
        return Err("Invalid saved RMC progress.".into());
    }
    Ok(())
}

/// Most recent durable checkpoint, discoverable after an unexpected app close.
pub fn latest_recovery(root: &Path) -> Result<PathBuf, String> {
    const EMPTY: &str = "No saved RMC run yet. Preview a fit or open a checkpoint file.";
    std::fs::read_dir(root)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                EMPTY.to_string()
            } else {
                e.to_string()
            }
        })?
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("checkpoint.json"))
        .filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path)))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
        .ok_or_else(|| EMPTY.into())
}

pub enum Event {
    Progress(Box<Progress>),
    /// Cold reconstruction succeeded. Acknowledge after switching from Cancel
    /// resume to Stop and save. Dropping the sender keeps the original backup.
    Restored(Box<Progress>, mpsc::Sender<()>),
    /// The first save of a new optimization also publishes its live state.
    Saved(Box<SavedRun>),
    /// Publish a paused result and its recovery state together. The desktop
    /// can now switch from Cancel preview to Start optimization in one update.
    Paused(Box<SavedRun>),
    /// An explicit stop interrupted preparation before a new state was committed.
    Stopped,
    Finished(Box<SavedRun>),
    Error(String),
}
enum Command {
    Resume(usize),
    Pause,
    Stop,
}
type Interrupt = Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;
pub struct Control {
    tx: mpsc::Sender<Command>,
    interrupt: Interrupt,
    stopping: Arc<AtomicBool>,
    telemetry: Telemetry,
    gradient: Arc<Mutex<GradientTrace>>,
}
impl Control {
    pub fn gradient_trace(&self) -> GradientTrace {
        self.gradient
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn calculation_progress(&self) -> Option<CalculationProgress> {
        self.telemetry.lock().ok().and_then(|p| p.clone())
    }
    pub fn pause(&self) {
        let _ = self.tx.send(Command::Pause);
    }
    pub fn resume(&self, total: usize) {
        let _ = self.tx.send(Command::Resume(total));
    }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Command::Stop);
        if let Ok(guard) = self.interrupt.lock()
            && let Some(cancel) = guard.as_ref()
        {
            cancel();
        }
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn atom_indices(text: &str, count: usize) -> Result<Vec<usize>, String> {
    let mut out = Vec::new();
    for value in text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        let index = value.parse::<usize>().map_err(|_| {
            format!("Invalid atom index '{value}'; use zero-based numbers separated by spaces.")
        })?;
        if index >= count || out.contains(&index) {
            return Err(format!(
                "Atom index {index} is duplicated or outside 0…{}.",
                count.saturating_sub(1)
            ));
        }
        out.push(index);
    }
    Ok(out)
}
/// Resolve preview and calculation absorbers using the same checked atom indices.
pub fn selected_absorbers(
    configuration: &Configuration,
    draft: &Draft,
) -> Result<Vec<usize>, String> {
    let absorbers = if draft.absorber_atoms.trim().is_empty() {
        configuration
            .atoms
            .iter()
            .enumerate()
            .filter(|(_, a)| a.atomic_number == draft.absorber)
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    } else {
        atom_indices(&draft.absorber_atoms, configuration.atoms.len())?
    };
    if absorbers.is_empty()
        || absorbers
            .iter()
            .any(|&i| configuration.atoms[i].atomic_number != draft.absorber)
    {
        return Err("Select absorbing atoms of the chosen element.".into());
    }
    Ok(absorbers)
}
impl Request {
    pub fn new(
        spectrum: &Spectrum,
        configuration: Configuration,
        draft: &Draft,
        source: Source,
    ) -> Result<Self, String> {
        configuration.validate().map_err(|e| e.to_string())?;
        draft.validate_form(spectrum, &configuration)?;
        let ranges = draft.ranges.resolved(source.recipe.fft_kweight);
        if ranges.fitspace != FitSpaceSpec::R || ranges.noise {
            return Err("Desktop RMC currently requires R space with explicit unit χ noise scales; automatic noise estimation is not connected.".into());
        }
        if !draft.step_size.is_finite()
            || draft.step_size <= 0.
            || !draft.temperature.is_finite()
            || draft.temperature < 0.
            || !draft.max_displacement.is_finite()
            || draft.max_displacement <= 0.
            || !draft.min_distance.is_finite()
            || draft.min_distance <= 0.
            || draft.steps == 0
            || draft.steps > 1_000_000_000
        {
            return Err("Set positive move/displacement/distance bounds, nonnegative tolerance and 1…1,000,000,000 attempts.".into());
        }
        let fixed = atom_indices(&draft.fixed_atoms, configuration.atoms.len())?;
        let movable_atoms = (0..configuration.atoms.len())
            .filter(|i| !fixed.contains(i))
            .collect::<Vec<_>>();
        if movable_atoms.is_empty() {
            return Err("At least one atom must remain movable.".into());
        }
        let absorbers = selected_absorbers(&configuration, draft)?;
        draft.options.validate().map_err(|e| e.to_string())?;
        if draft.options.path_criteria != [0., 0.] {
            return Err("Exact cached RMC requires zero path amplitude criteria.".into());
        }
        let transform = Draft {
            ranges,
            ..draft.clone()
        }
        .transform();
        let mut input = RmcSpectrumOptions::new(absorbers, draft.edge, transform.clone());
        input.k_range = Some(draft.k_support(spectrum)?);
        input.s02 = draft.s02;
        input.delta_e0 = draft.delta_e0;
        let mut dataset = RmcDataset::from_spectrum(spectrum, input).map_err(|e| e.to_string())?;
        dataset.exafs.name = source.label.clone();
        let mut coverage = dataset.exafs.clone();
        if draft.refines_energy() {
            coverage.delta_e0 = draft.energy_refinement.bounds[0];
        }
        let theoretical_k = coverage.theoretical_k().map_err(|e| e.to_string())?;
        let mut calculator = draft.options.clone();
        // Include the measured taper and shifted theoretical grid. Round upward
        // to a whole Å⁻¹; never extrapolate returned scattering tables.
        calculator.kmax = calculator.kmax.max(theoretical_k.last().unwrap().ceil());
        calculator.validate().map_err(|e| e.to_string())?;
        let problem = EnsembleProblem::single(configuration, dataset);
        let settings = SessionSettings {
            moves: RmcSettings {
                steps: draft.steps,
                step_size: draft.step_size,
                temperature: draft.temperature,
                min_distance: draft.min_distance,
                max_displacement: Some(draft.max_displacement),
                seed: draft.seed,
                movable_atoms,
            },
            constraints: draft.constraints.clone(),
            energy_refinement: draft
                .refines_energy()
                .then(|| draft.energy_refinement.clone()),
            history_capacity: 10_000,
            ..Default::default()
        };
        let settings = if draft.auto_moves {
            settings.with_auto_moves()
        } else {
            settings
        };
        let catalogue = PathCatalogueSettings {
            radius: draft.options.path_radius,
            max_legs: draft.options.max_legs as usize,
            displacement: draft.max_displacement,
            ..Default::default()
        };
        Ok(Self {
            problem,
            settings,
            configured_kmax: (calculator.kmax > draft.options.kmax).then_some(draft.options.kmax),
            calculator,
            catalogue,
            reuse_electronic_inputs: true,
            workers: draft.resolved_workers()?,
            parallel_paths: draft.parallel_paths,
            cache_mib: draft.cache_mib,
            max_total_paths: Some(memory::catalogue_limit(
                draft.max_total_paths,
                memory::available_memory(),
            )),
            structural: Some(structural::Settings {
                stride: if draft.search == search::Mode::Rmc {
                    draft.structural.stride
                } else {
                    1
                },
                generations: draft.search != search::Mode::Rmc,
                ..draft.structural.clone()
            }),
            evolution: draft.evolution_settings()?,
            source,
        })
    }

    /// Effective absorbing sites for the desktop's single structure and dataset.
    pub fn absorbers(&self) -> &[usize] {
        let dataset = &self.problem.datasets[0];
        dataset
            .absorbers_by_structure
            .first()
            .unwrap_or(&dataset.exafs.absorbers)
    }

    pub fn limit(&self) -> usize {
        self.evolution
            .as_ref()
            .map_or(self.settings.moves.steps, |s| s.generations)
    }
    pub fn set_limit(&mut self, total: usize) {
        if let Some(settings) = &mut self.evolution {
            settings.generations = total;
        } else {
            self.settings.moves.steps = total;
        }
    }
    pub fn mode(&self) -> search::Mode {
        match &self.evolution {
            None => search::Mode::Rmc,
            Some(s) if s.local_steps == 0 => search::Mode::Genetic,
            Some(_) => search::Mode::Hybrid,
        }
    }
    pub fn unit(&self) -> &'static str {
        if self.evolution.is_some() {
            "generations"
        } else {
            "attempts"
        }
    }
    /// Allocate one context slot for each requested structure, absorber, edge
    /// and settings combination. This is a resource choice, not site sampling.
    /// Path-count and byte budgets remain independently enforced by the core.
    #[cfg(feature = "refeff-runner")]
    fn acceleration_settings(&self) -> Result<AccelerationSettings, String> {
        memory::validate_catalogue_limit(self.max_total_paths)?;
        let mut contexts = std::collections::BTreeSet::new();
        for dataset in &self.problem.datasets {
            let options =
                serde_json::to_string(dataset.refeff.as_ref().unwrap_or(&self.calculator))
                    .map_err(|e| e.to_string())?;
            for structure in 0..self.problem.structures.len() {
                let absorbers = if dataset.absorbers_by_structure.is_empty() {
                    &dataset.exafs.absorbers
                } else {
                    dataset
                        .absorbers_by_structure
                        .get(structure)
                        .ok_or("Missing absorber selection for an RMC structure.")?
                };
                for &absorber in absorbers {
                    contexts.insert((
                        structure,
                        absorber,
                        dataset.exafs.edge.hole_index(),
                        options.clone(),
                    ));
                }
            }
        }
        Ok(AccelerationSettings {
            workers: self.workers,
            parallel_paths: self.parallel_paths,
            catalogue: self.catalogue.clone(),
            max_contexts: contexts
                .len()
                .max(AccelerationSettings::default().max_contexts),
            reuse_electronic_inputs: self.reuse_electronic_inputs,
            max_total_paths: self
                .max_total_paths
                .unwrap_or(AccelerationSettings::default().max_total_paths),
            snapshots_per_context: self
                .evolution
                .as_ref()
                .map_or(1, |s| s.population.saturating_add(1).min(1024)),
            ..Default::default()
        })
    }
}

/// Resume the existing budget, or extend a completed run by an explicit number
/// of additional attempts. This changes no inputs, calibration or random state.
pub fn continuation_limit(
    completed: usize,
    limit: usize,
    additional: usize,
) -> Result<usize, String> {
    if completed < limit {
        return Ok(limit);
    }
    completed
        .checked_add(additional)
        .filter(|total| additional > 0 && *total <= 1_000_000_000)
        .ok_or_else(|| {
            "Enter a positive increase that keeps the total at or below 1,000,000,000.".into()
        })
}

const MAX_CHECKPOINT_BYTES: u64 = 512 * 1024 * 1024;
const CHECKPOINT_SIZE_ERROR: &str = "RMC checkpoint exceeds 512 MiB.";

struct CheckpointWriter<'a> {
    file: &'a std::fs::File,
    remaining: u64,
}

impl Write for CheckpointWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(std::io::Error::other(CHECKPOINT_SIZE_ERROR));
        }
        let written = self.file.write(bytes)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

fn write_checkpoint(
    path: &Path,
    run: &SavedRun,
    limit: u64,
    cancel_preparation: Option<&AtomicBool>,
) -> std::io::Result<bool> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let file = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut writer = BufWriter::new(CheckpointWriter {
            file: file.as_file(),
            remaining: limit,
        });
        serde_json::to_writer(&mut writer, run)?;
        writer.flush()?;
    }
    file.as_file().sync_all()?;
    // A large population can take seconds to serialize. Honor cancellation
    // while the UI still offers Cancel preview or Cancel resume.
    if cancel_preparation.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Ok(false);
    }
    file.persist(path)?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(true)
}

/// Atomically replace the checkpoint only after the complete JSON fits the
/// same 512 MiB limit used when opening a saved run. Only the first evaluation
/// can be canceled. Stop and save always commits its last completed step.
fn save_run(
    path: &Path,
    run: &SavedRun,
    cancel_preparation: Option<&AtomicBool>,
) -> Result<bool, String> {
    write_checkpoint(path, run, MAX_CHECKPOINT_BYTES, cancel_preparation)
        .map_err(|e| format!("Could not save RMC checkpoint: {e}"))
}

pub fn load_run(path: &Path) -> Result<SavedRun, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX_CHECKPOINT_BYTES {
        return Err(CHECKPOINT_SIZE_ERROR.into());
    }
    let run: SavedRun = serde_json::from_reader(BufReader::new(file))
        .map_err(|e| format!("RMC checkpoint: {e}"))?;
    run.validate()?;
    Ok(run)
}

/// One worker invocation. Only the resulting checkpoint records a gradient fit,
/// so previewing or resuming saved inputs cannot repeat the search.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Preview,
    Gradient {
        paths: GradientPaths,
        starts: usize,
        passes: usize,
    },
    /// Seed a fresh population and continue directly into the generation budget.
    SeedEvolution {
        paths: GradientPaths,
        starts: usize,
    },
    Optimize,
}

#[cfg(feature = "refeff-runner")]
pub fn spawn(
    request: Request,
    resume: Option<Box<SavedRun>>,
    path: PathBuf,
    action: Action,
) -> (Control, mpsc::Receiver<Event>) {
    let (tx, commands) = mpsc::channel();
    let (events, rx) = mpsc::sync_channel(2);
    let interrupt: Interrupt = Default::default();
    let stopping = Arc::new(AtomicBool::new(false));
    let worker_interrupt = interrupt.clone();
    let worker_stopping = stopping.clone();
    let telemetry: Telemetry = Default::default();
    let worker_telemetry = telemetry.clone();
    let gradient = Arc::new(Mutex::new(GradientTrace::default()));
    let worker_gradient = gradient.clone();
    std::thread::spawn(move || {
        let result = (|| -> Result<(), String> {
            if resume.is_some()
                && matches!(
                    action,
                    Action::Gradient { .. } | Action::SeedEvolution { .. }
                )
            {
                return Err("Gradient initialization requires a new session.".into());
            }
            if let Some(saved) = &resume {
                saved.validate()?;
                // Preserve the last durable result before cold reconstruction,
                // including when preparation is cancelled or its backend fails.
                save_run(&path, saved, None)?;
            }
            let settings = request.acceleration_settings()?;
            let mut calculator = PreparedRefeffCalculator::new(
                request.calculator.clone(),
                request
                    .problem
                    .structures
                    .iter()
                    .map(|s| s.configuration.clone())
                    .collect(),
                settings,
            )
            .map_err(|e| e.to_string())?;
            let token = calculator.cancellation_token();
            *worker_interrupt
                .lock()
                .map_err(|_| "RMC cancellation state failed")? =
                Some(Box::new(move || token.cancel()));
            if worker_stopping.load(Ordering::Relaxed) {
                let _ = events.send(Event::Stopped);
                return Ok(());
            }
            memory::validate_manual(request.cache_mib)?;
            let _monitor = monitor::MonitorGuard::start(&request, &calculator, worker_telemetry);
            if matches!(action, Action::Gradient { .. }) {
                calculator.set_gradient_observer(Some(Box::new(move |state| {
                    let fit = &state.evaluation;
                    worker_gradient
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .record(
                            fit.score,
                            &fit.datasets[0].chi,
                            state.delta_e0.first().copied(),
                        );
                })));
            }
            drive(
                request,
                resume,
                &mut calculator,
                commands,
                events.clone(),
                &path,
                action,
                &worker_stopping,
            )
        })();
        if let Err(e) = result {
            let _ = events.send(Event::Error(e));
        }
    });
    (
        Control {
            tx,
            interrupt,
            stopping,
            telemetry,
            gradient,
        },
        rx,
    )
}
#[cfg(not(feature = "refeff-runner"))]
pub fn spawn(
    _request: Request,
    _resume: Option<Box<SavedRun>>,
    _path: PathBuf,
    _action: Action,
) -> (Control, mpsc::Receiver<Event>) {
    let (tx, _) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    let _ = events.send(Event::Error("This build has no ReFEFF backend.".into()));
    (
        Control {
            tx,
            interrupt: Default::default(),
            stopping: Default::default(),
            telemetry: Default::default(),
            gradient: Default::default(),
        },
        rx,
    )
}

#[cfg(feature = "refeff-runner")]
fn cache(calculator: &PreparedRefeffCalculator) -> CacheStats {
    cache_stats(&calculator.stats())
}
#[cfg(feature = "refeff-runner")]
fn cache_stats(s: &PreparedRefeffStats) -> CacheStats {
    CacheStats {
        exact: s.exact_paths,
        reused_active: s.reused_active_paths,
        requests: s.requests,
        geometry_hits: s.identical_geometry_hits,
        bytes: s.cached_bytes,
        setup_seconds: s.setup_seconds,
        evaluation_seconds: s.evaluation_seconds,
        electronic_preparations: s.electronic_preparations,
        shared_electronic_contexts: s.shared_electronic_contexts,
        limit_bytes: s.cache_limit_bytes,
        minimum_bytes: s.minimum_cache_bytes,
        snapshot_hits: s.snapshot_hits,
        cold_misses: s.cold_misses,
        repeat_misses: s.repeat_misses,
        evictions: s.budget_evictions,
        oversized: s.oversized_snapshots,
        snapshots: s.cached_snapshots,
        contexts: s.contexts,
    }
}
#[cfg(feature = "refeff-runner")]
#[allow(clippy::too_many_arguments)]
fn drive(
    mut request: Request,
    resume: Option<Box<SavedRun>>,
    calculator: &mut PreparedRefeffCalculator,
    commands: mpsc::Receiver<Command>,
    events: mpsc::SyncSender<Event>,
    path: &Path,
    action: Action,
    stopping: &AtomicBool,
) -> Result<(), String> {
    let started = Instant::now();
    let restoring = resume.is_some();
    let prior_structural = resume.as_ref().and_then(|s| s.progress.structural.clone());
    let (session, prior_elapsed, mut accepted, mut rejected) = if let Some(saved) = resume {
        // A saved request supplies the original reference and calculator settings.
        if !same_problem(&request.problem, &saved.request.problem)? {
            return Err("Resume inputs differ from the saved problem.".into());
        }
        let elapsed = saved.progress.elapsed_seconds;
        let accepted = saved.progress.accepted;
        let rejected = saved.progress.constraint_rejected;
        (
            search::Session::resume(*saved, calculator),
            elapsed,
            accepted,
            rejected,
        )
    } else {
        (search::Session::new(&request, calculator, action), 0., 0, 0)
    };
    // ReFEFF can report a user stop as an interrupted pipeline, a cancelled
    // path search or a completed, non-interruptible kernel. Handle the control
    // signal here, independently of backend wording and checkpoint I/O errors.
    let mut session = match session {
        Ok(_) | Err(RmcError::Calculator(_)) if stopping.load(Ordering::Relaxed) => {
            let _ = events.send(Event::Stopped);
            return Ok(());
        }
        Err(e) => return Err(e.to_string()),
        Ok(session) => session,
    };
    session
        .set_step_limit(request.limit())
        .map_err(|e| e.to_string())?;
    let structural = request
        .structural
        .as_ref()
        .map(|settings| {
            structural::Worker::new(
                settings.clone(),
                request.absorbers().to_vec(),
                session.initial().structures[0].configuration.clone(),
                prior_structural,
            )
        })
        .transpose()?;
    let sample_structure = |session: &search::Session, flush| {
        if let Some(worker) = &structural {
            // A diagnostic error is shown separately; scattering and checkpoints remain usable.
            let _ = worker.submit(
                session.completed(),
                &session.current().structures[0].configuration,
                &session.best().structures[0].configuration,
                flush,
            );
        }
    };
    sample_structure(&session, true);
    let setup_seconds = started.elapsed().as_secs_f64();
    let mut paused = action == Action::Preview;
    let mut last_update = Instant::now();
    let mut last_save = Instant::now();
    let mut working_seconds = setup_seconds;
    let mut active_started = Instant::now();
    let auto_moves = request.settings.adaptation.is_some();
    let initial_state = Arc::new(session.initial().clone());
    let make_progress = |session: &search::Session,
                         calculator: &PreparedRefeffCalculator,
                         accepted,
                         rejected,
                         elapsed,
                         limit|
     -> Result<Progress, String> {
        Ok(Progress {
            initial: Arc::clone(&initial_state),
            best: Arc::new(session.best().clone()),
            current_score: session.current().evaluation.score,
            completed: session.completed(),
            limit,
            accepted,
            constraint_rejected: rejected,
            history: session.history().to_vec(),
            trend: residual_trend(session.history(), &ResidualTrendSettings::default())
                .map_err(|e| e.to_string())?,
            cache: cache(calculator),
            setup_seconds,
            elapsed_seconds: prior_elapsed + elapsed,
            move_scale: auto_moves.then_some(session.adaptation().scale),
            recent_acceptance: session.adaptation().last_acceptance,
            evolution_history: session.evolution_history().to_vec(),
            local_attempts: session.local_attempts(),
            structural: structural
                .as_ref()
                .and_then(|worker| worker.snapshot().ok().flatten()),
            structural_error: structural
                .as_ref()
                .and_then(|worker| worker.snapshot().err()),
        })
    };
    let initial = make_progress(
        &session,
        calculator,
        accepted,
        rejected,
        working_seconds,
        request.limit(),
    )?;
    if stopping.load(Ordering::Relaxed) {
        let _ = events.send(Event::Stopped);
        return Ok(());
    }
    let saved = SavedRun {
        version: session.version(),
        request: request.clone(),
        checkpoint: Arc::new(session.checkpoint()),
        progress: initial,
        status: match action {
            Action::Preview => "Prepared",
            Action::Gradient { .. } => "Gradient fit finished",
            Action::Optimize | Action::SeedEvolution { .. } => "Running",
        }
        .into(),
    };
    if restoring {
        // A restored calculator can finish before the desktop's next poll.
        // Keep the old file intact until the desktop accepts the continuation.
        let (accept, accepted) = mpsc::channel();
        let _ = events.send(Event::Restored(Box::new(saved.progress.clone()), accept));
        if accepted.recv().is_err() {
            let _ = events.send(Event::Stopped);
            return Ok(());
        }
        active_started = Instant::now();
    }
    if !save_run(path, &saved, (!restoring).then_some(stopping))? {
        let _ = events.send(Event::Stopped);
        return Ok(());
    }
    if matches!(action, Action::Gradient { .. }) {
        let _ = events.send(Event::Finished(Box::new(saved)));
        return Ok(());
    }
    if paused {
        let _ = events.send(Event::Paused(Box::new(saved)));
    } else {
        let _ = events.send(Event::Saved(Box::new(saved)));
    }
    loop {
        let command = if paused {
            commands.recv().ok()
        } else {
            commands.try_recv().ok()
        };
        if let Some(command) = command {
            match command {
                Command::Stop => {
                    stopping.store(true, Ordering::Relaxed);
                }
                Command::Pause => {
                    if !paused {
                        working_seconds += active_started.elapsed().as_secs_f64();
                        paused = true;
                    }
                }
                Command::Resume(total) => {
                    session.set_step_limit(total).map_err(|e| e.to_string())?;
                    request.set_limit(total);
                    if paused {
                        active_started = Instant::now();
                        paused = false;
                    }
                }
            }
            if paused && !stopping.load(Ordering::Relaxed) {
                sample_structure(&session, true);
                let mut p = make_progress(
                    &session,
                    calculator,
                    accepted,
                    rejected,
                    working_seconds,
                    request.limit(),
                )?;
                p.limit = request.limit();
                let saved = SavedRun {
                    version: session.version(),
                    request: request.clone(),
                    checkpoint: Arc::new(session.checkpoint()),
                    progress: p,
                    status: "Paused".into(),
                };
                save_run(path, &saved, None)?;
                let _ = events.send(Event::Paused(Box::new(saved)));
                continue;
            }
        } else if paused {
            return Err(
                "RMC control channel closed while paused; recovery checkpoint retained.".into(),
            );
        }
        let mut failure = None;
        let mut done = stopping.load(Ordering::Relaxed);
        if !done {
            match session.step(calculator) {
                Ok(Some(step)) => {
                    accepted += step.0;
                    rejected += step.1;
                    if request
                        .structural
                        .as_ref()
                        .is_some_and(|s| session.completed() % s.stride == 0)
                    {
                        sample_structure(&session, false);
                    }
                }
                Ok(None) => done = true,
                Err(e) => {
                    done = true;
                    if !stopping.load(Ordering::Relaxed) {
                        failure = Some(e.to_string());
                    }
                }
            }
        }
        let elapsed = working_seconds
            + if paused {
                0.
            } else {
                active_started.elapsed().as_secs_f64()
            };
        if done
            || last_update.elapsed() >= Duration::from_millis(500)
            || last_save.elapsed() >= Duration::from_secs(30)
        {
            if done || last_save.elapsed() >= Duration::from_secs(30) {
                sample_structure(&session, true);
            }
            let mut progress = make_progress(
                &session,
                calculator,
                accepted,
                rejected,
                elapsed,
                request.limit(),
            )?;
            progress.limit = request.limit();
            if done || last_save.elapsed() >= Duration::from_secs(30) {
                let status = if failure.is_some() {
                    "Failed"
                } else if stopping.load(Ordering::Relaxed) {
                    "Stopped"
                } else if done {
                    match session.stop_reason() {
                        Some(StopReason::StepLimit) => "Attempt limit reached",
                        Some(StopReason::TargetScore) => "Target score reached",
                        Some(StopReason::Stagnation) => "Stagnation stopping rule",
                        Some(StopReason::LowAcceptance) => "Low-acceptance stopping rule",
                        None if request.evolution.is_some() => "Generation limit reached",
                        None => "Finished",
                    }
                } else {
                    "Running"
                };
                let saved = SavedRun {
                    version: session.version(),
                    request: request.clone(),
                    checkpoint: Arc::new(session.checkpoint()),
                    progress: progress.clone(),
                    status: status.into(),
                };
                save_run(path, &saved, None)?;
                if let Some(error) = failure {
                    let _ = events.send(Event::Saved(Box::new(saved)));
                    return Err(error);
                }
                if done {
                    let _ = events.send(Event::Finished(Box::new(saved)));
                    return Ok(());
                }
                let _ = events.send(Event::Saved(Box::new(saved)));
                last_save = Instant::now();
            }
            if let Err(mpsc::TrySendError::Disconnected(_)) =
                events.try_send(Event::Progress(Box::new(progress)))
            {
                return Err("RMC window closed; use the recovery checkpoint.".into());
            }
            last_update = Instant::now();
        }
    }
}

pub fn pair_distances(text: &str) -> Result<Vec<PairDistance>, String> {
    let mut pairs = Vec::new();
    for entry in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (elements, minimum) = entry
            .split_once('=')
            .ok_or("Use element pairs such as Cu-O=1.5, Cu-Cu=2.0 (Å).")?;
        let (a, b) = elements
            .trim()
            .split_once('-')
            .ok_or("A pair needs two element symbols separated by '-'.")?;
        let element = |s: &str| {
            rexafs::structure::Element::from_symbol(s.trim())
                .map(|e| e.z)
                .ok_or_else(|| format!("Unknown element '{s}'."))
        };
        let minimum = minimum
            .trim()
            .parse::<f64>()
            .map_err(|_| "Invalid minimum pair distance.")?;
        if !minimum.is_finite() || minimum <= 0. {
            return Err("Pair distances must be finite and positive.".into());
        }
        let mut elements = [element(a)?, element(b)?];
        elements.sort();
        if pairs.iter().any(|p: &PairDistance| p.elements == elements) {
            return Err("Each element pair should be specified once.".into());
        }
        pairs.push(PairDistance { elements, minimum });
    }
    Ok(pairs)
}
fn create_csv(directory: &Path, name: &str) -> Result<BufWriter<std::fs::File>, String> {
    std::fs::File::create(directory.join(name))
        .map(BufWriter::new)
        .map_err(|e| format!("Could not create {name}. {e}"))
}

/// In 0.3.0, describe the saved gradient model, including the initial count
/// of varying directed multiple-scattering paths when the fit used them.
pub fn gradient_path_summary(report: &GradientReport, request: &Request) -> String {
    let paths = report.settings.paths;
    let mode = match paths {
        _ if request.catalogue.max_legs == 2 => "single scattering (two-leg limit)",
        GradientPaths::Single => "single-scattering proposals",
        GradientPaths::SingleAndDouble => "single + double scattering",
        GradientPaths::Important => "Top 95% (important paths)",
        GradientPaths::All => "all paths",
    };
    let mut label = format!(
        "{mode} · full score R_eff ≤ {} Å · up to {} legs",
        request.catalogue.radius, request.catalogue.max_legs,
    );
    if request.catalogue.max_legs > 2
        && paths != GradientPaths::Single
        && report.outcome != GradientOutcome::AlreadyFit
    {
        let total = report.multiple_paths + report.skipped_multiple_paths;
        let count = crate::text::plural(total, "varying multiple-scattering path");
        if (paths == GradientPaths::Important || report.skipped_multiple_paths > 0) && total > 0 {
            label.push_str(&format!(
                " · {} of {count} at the start",
                report.multiple_paths
            ));
        } else {
            label.push_str(&format!(" · {count} at the start"));
        }
    }
    label
}

/// Describe the one-time gradient search separately from later moves or generations.
pub fn gradient_summary(report: &GradientReport, request: &Request) -> String {
    let paths = gradient_path_summary(report, request);
    let baseline = if report.energy_updates.is_empty() {
        "input"
    } else {
        "calibrated input"
    };
    let outcome = match report.outcome {
        GradientOutcome::Accepted => "accepted",
        GradientOutcome::AlreadyFit => "skipped, initial fit met the target",
        GradientOutcome::NoDescent => "unchanged, no approximate improvement",
        GradientOutcome::ConstraintRejected => "rejected by a structural constraint",
        GradientOutcome::NoImprovement => "rejected, no exact improvement",
    };
    if let Some(refinement) = &report.refinement {
        let starts = match &report.ensemble {
            Some(batch) => format!(
                " · {} of {} starts improved",
                batch.statistics.accepted, batch.statistics.attempted
            ),
            None => String::new(),
        };
        let checked = match (report.outcome, report.trial_score) {
            (GradientOutcome::Accepted, Some(score)) => format!("checked start {score:.7e}"),
            (GradientOutcome::NoImprovement, Some(score)) if report.ensemble.is_none() => {
                format!("rejected start {score:.7e}")
            }
            (GradientOutcome::AlreadyFit, _) => "initial target met".into(),
            _ if report.ensemble.is_none() => outcome.into(),
            _ => "no improved start".into(),
        };
        return format!(
            "Gradient fit · {paths}{starts} · {baseline} {:.7e} · {checked} · {} of {} structure passes · retained gradient score {:.7e}",
            report.score_before,
            refinement.passes.len(),
            refinement.pass_limit,
            report.best_score(),
        );
    }
    if let Some(batch) = &report.ensemble {
        let stats = &batch.statistics;
        let result = match (batch.selected_seed, report.trial_score) {
            (Some(seed), Some(score)) => format!(
                "best seed {seed} · {baseline} {:.7e} → exact score {score:.7e}",
                report.score_before
            ),
            _ if stats.skipped == stats.attempted => "initial fit met the target".into(),
            _ if request.evolution.is_some() => "standard population used".into(),
            _ => "initial structure retained".into(),
        };
        let label = match &request.evolution {
            Some(settings) => format!(
                "{} · gradient fits seeded {} of {} members",
                request.mode().label(),
                stats.accepted.min(settings.population),
                settings.population
            ),
            None => "Gradient fit".to_owned(),
        };
        return format!(
            "{label} · {paths} · {} of {} starts improved · {} · {result}",
            stats.accepted,
            stats.attempted,
            crate::text::plural(batch.total_steps, "proposal")
        );
    }
    let candidate = match report.trial_score {
        Some(score) => format!("exact candidate {score:.7e}"),
        None => "no exact candidate evaluation".into(),
    };
    format!(
        "Gradient fit {outcome} · {paths} · {} · exact {baseline} {:.7e} · {candidate}",
        crate::text::plural(report.steps, "proposal"),
        report.score_before,
    )
}

pub fn gradient_spread(report: &GradientReport) -> Option<String> {
    let stats = &report.ensemble.as_ref()?.statistics;
    if stats.attempted == 1 || stats.skipped == stats.attempted {
        return None;
    }
    if stats.accepted < 2 {
        return Some("At least two improved starts are needed to show a spread.".into());
    }
    let score = stats.score?;
    let rms = stats.rms_displacement?;
    let mut line = format!(
        "Across improved starts, mean ± SD · score {:.4e} ± {:.2e} · RMS displacement {:.4} ± {:.4} Å",
        score.mean, score.std_dev, rms.mean, rms.std_dev
    );
    if let (Some([lo, hi]), Some(d)) = (stats.shell, stats.mean_distance)
        && d.count >= 2
    {
        line.push_str(&format!(
            " · mean distance in [{lo}, {hi}) Å {:.4} ± {:.4} Å ({} fits)",
            d.mean, d.std_dev, d.count
        ));
    }
    line.push_str(". This spread measures sensitivity to starting positions.");
    Some(line)
}

/// Keep the new directory only when all selected parts of the export succeed.
/// Pass the local shell analysis for this saved run, or omit it to export
/// without the shell tables. Export never repeats the neighbor search.
pub fn export(
    parent: &Path,
    saved: &SavedRun,
    refinement: Option<&LocalRefinementResult>,
    calibration: Option<&diagnostics::CalibrationPreview>,
    shell: Option<&shell::Analysis>,
) -> Result<PathBuf, String> {
    saved.validate()?;
    let staging = tempfile::Builder::new()
        .prefix("rexafs-rmc-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let directory = staging.path();
    save_run(&directory.join("checkpoint.json"), saved, None)?;
    let write_extxyz = |name: &str, configuration: &Configuration| {
        std::fs::write(
            directory.join(format!("{name}.extxyz")),
            configuration.to_extxyz().map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    };
    for (name, state) in [
        ("initial", &saved.progress.initial),
        ("best", &saved.progress.best),
    ] {
        let configuration = &state
            .structures
            .first()
            .ok_or("Missing saved structure")?
            .configuration;
        write_extxyz(name, configuration)?;
        std::fs::write(
            directory.join(format!("{name}.xyz")),
            configuration.to_xyz().map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        std::fs::write(
            directory.join(format!("{name}-configuration.json")),
            serde_json::to_vec_pretty(configuration).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    let initial_shift = saved
        .progress
        .initial
        .energy_shifts(&saved.request.problem)
        .map_err(|e| e.to_string())?;
    let best_shift = saved
        .progress
        .best
        .energy_shifts(&saved.request.problem)
        .map_err(|e| e.to_string())?;
    let parameters = serde_json::json!({
        "delta_e0_units": "eV",
        "convention": "theoretical q = sqrt(k^2 - ETOK * delta_e0); experimental energies unchanged",
        "datasets": saved.request.problem.datasets.iter().map(|d| &d.exafs.name).collect::<Vec<_>>(),
        "s02_fixed": saved.request.problem.datasets.iter().map(|d| d.exafs.s02).collect::<Vec<_>>(),
        "initial_delta_e0": initial_shift,
        "best_delta_e0": best_shift,
        "energy_refinement": saved.request.settings.energy_refinement,
    });
    std::fs::write(
        directory.join("fit-parameters.json"),
        serde_json::to_vec_pretty(&parameters).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let data = saved
        .request
        .problem
        .datasets
        .first()
        .ok_or("Missing saved spectrum")?;
    let mut csv = create_csv(directory, "fit-k.csv")?;
    writeln!(csv, "k,experimental,initial,best").map_err(|e| e.to_string())?;
    for i in 0..data.exafs.k.len() {
        writeln!(
            csv,
            "{:.17},{:.17},{:.17},{:.17}",
            data.exafs.k[i],
            data.exafs.chi[i],
            saved.progress.initial.evaluation.datasets[0].chi[i],
            saved.progress.best.evaluation.datasets[0].chi[i]
        )
        .map_err(|e| e.to_string())?;
    }
    csv.flush().map_err(|e| e.to_string())?;
    let residual = if let Objective::R(transform) = &data.objective {
        let transformed = [
            &data.exafs.chi,
            &saved.progress.initial.evaluation.datasets[0].chi,
            &saved.progress.best.evaluation.datasets[0].chi,
        ]
        .into_iter()
        .map(|chi| {
            transform_spectrum_fourier(&data.exafs.k, chi, data.exafs.kweight, transform)
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
        let mut csv = create_csv(directory, "fit-r.csv")?;
        writeln!(csv, "r,experimental_real,experimental_imag,experimental_magnitude,initial_real,initial_imag,initial_magnitude,best_real,best_imag,best_magnitude").map_err(|e| e.to_string())?;
        for i in 0..transformed[0].r_space.r.len() {
            write!(csv, "{:.17}", transformed[0].r_space.r[i]).map_err(|e| e.to_string())?;
            for curve in &transformed {
                write!(
                    csv,
                    ",{:.17},{:.17},{:.17}",
                    curve.r_space.chir_re[i], curve.r_space.chir_im[i], curve.r_space.chir_mag[i]
                )
                .map_err(|e| e.to_string())?;
            }
            writeln!(csv).map_err(|e| e.to_string())?;
        }
        csv.flush().map_err(|e| e.to_string())?;
        Some(range_residual::compare(
            &transformed[0].r_space,
            &transformed[2].r_space,
            transform.rmin,
            transform.rmax,
        ))
    } else {
        None
    };
    std::fs::write(
        directory.join("convergence.json"),
        serde_json::to_vec_pretty(&saved.progress.trend).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let p = &saved.progress;
    let unit = saved.request.unit();
    let gradient_only = saved.gradient_only();
    let (method, progress) = if gradient_only {
        ("Gradient fit", "RMC has not started".to_owned())
    } else {
        (
            saved.request.mode().label(),
            format!("{} of {} {unit} completed", p.completed, p.limit),
        )
    };
    let seeded = saved.request.evolution.is_some() && saved.gradient_report().is_some();
    let initialization = if seeded { " with gradient seeds" } else { "" };
    let mut trace = create_csv(directory, "search-history.csv")?;
    let retained = if saved.request.evolution.is_some() {
        writeln!(trace, "generation,best_score,mean_score,diversity_angstrom,local_attempts,local_accepted,local_constraint_rejected")
            .map_err(|e| e.to_string())?;
        for g in &p.evolution_history {
            writeln!(
                trace,
                "{},{},{},{},{},{},{}",
                g.generation,
                g.best_score,
                g.mean_score.map(|v| v.to_string()).unwrap_or_default(),
                g.diversity,
                g.local_attempts,
                g.local_accepted,
                g.local_constraint_rejected
            )
            .map_err(|e| e.to_string())?;
        }
        p.evolution_history.len()
    } else {
        writeln!(
            trace,
            "attempt,current_score,best_score,trial_score,accepted,constraint_rejected"
        )
        .map_err(|e| e.to_string())?;
        for step in &p.history {
            writeln!(
                trace,
                "{},{},{},{},{},{}",
                step.step,
                step.score,
                step.best_score,
                step.trial_score.map(|v| v.to_string()).unwrap_or_default(),
                step.accepted,
                step.constraint_rejected
            )
            .map_err(|e| e.to_string())?;
        }
        p.history.len()
    };
    trace.flush().map_err(|e| e.to_string())?;
    let trend = if gradient_only {
        "The gradient fit is complete. Monte Carlo sampling is optional. The RMC plateau test applies only after sampling starts.".into()
    } else if saved.request.evolution.is_some() {
        "Inspect the population scores and diversity across generations. The single-chain RMC plateau test does not apply.".into()
    } else {
        match p.trend.status {
            ResidualTrendStatus::InsufficientHistory => format!(
                "Too little history to assess the trend. The current test requires at least {} attempts and enough retained comparison windows.",
                p.trend.settings.minimum_attempts),
            ResidualTrendStatus::StillChanging => "The residual is still changing. Inspect the recent score history before extending the run.".into(),
            ResidualTrendStatus::ResidualPlateau => "The residual reached a numerical plateau over the retained comparison windows.".into(),
        }
    };
    let move_counts = if gradient_only {
        String::new()
    } else {
        format!(
            "| Accepted Monte Carlo moves | {} |\n| Moves rejected by hard constraints | {} |\n",
            p.accepted, p.constraint_rejected
        )
    };
    let mut report = format!(
        "# {method} result{initialization}\n\n{} · {} · {progress}\n\n\
        | Quantity | Value |\n| --- | ---: |\n\
        | Initial objective | {:.10} |\n| Best objective | {:.10} |\n\
        | Structural penalty at the best fit | {:.10} |\n\
        {move_counts}| Active time, including setup | {:.3} s |\n| Setup in this session | {:.3} s |\n\n\
        ## Interpreting this run\n\n{trend} A completed budget alone cannot establish convergence or a unique structure.\n\n\
        The objective combines the normalized squared residual of the real and imaginary parts in R space with the structural penalty. Lower scores indicate a closer fit under these settings. Exact ReFEFF path updates use fixed reference electronic potentials.\n",
        saved.request.source.label,
        saved.status,
        p.initial.evaluation.score,
        p.best.evaluation.score,
        p.best.penalty,
        p.elapsed_seconds,
        p.setup_seconds
    );
    if let Some(gradient) = saved.gradient_report() {
        std::fs::write(
            directory.join("gradient-fit.json"),
            serde_json::to_vec_pretty(gradient).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let model = match gradient.settings.paths {
            _ if saved.request.catalogue.max_legs == 2 => {
                "uses the same two-leg path limit for the derivatives and the full score"
            }
            GradientPaths::Single => {
                "uses single-scattering changes and holds multiple scattering fixed during each search"
            }
            GradientPaths::SingleAndDouble => {
                "combines single scattering with a local linear estimate of double scattering. Each allowed three-leg path contributes distance and angle derivatives. The fit recalculates the full EXAFS signal at the candidate coordinates, including longer paths within the scoring limits"
            }
            GradientPaths::Important => {
                "uses every single-scattering path and a local linear estimate of selected multiple scattering. At each starting structure and pass, it keeps longer paths covering at least 95% of the estimated distance sensitivity for each absorber, including ties. This estimate can miss angular effects. Screening affects only the derivatives. Every path within the limits contributes to the full score"
            }
            GradientPaths::All => {
                "combines single-scattering changes with a local linear estimate of all active multiple scattering"
            }
        };
        report.push_str(&format!(
            "\n{}. The [gradient search](gradient-fit.json) {model}. The full calculation includes paths with a half-length of at most {} Å and up to {} legs. Candidates must improve the full starting score after any energy calibration, including structural penalties. Gradient proposals count as zero Monte Carlo attempts.\n",
            gradient_summary(gradient, &saved.request),
            saved.request.catalogue.radius,
            saved.request.catalogue.max_legs,
        ));
        if gradient.settings.paths != GradientPaths::Single && saved.request.catalogue.max_legs > 2
        {
            report.push_str("\nThe fit estimates derivatives of selected longer paths by displacing coordinates in both directions. Path counts include each direction separately. If the full score rejects a starting fit or a structure pass with multiple scattering, the search can halve the displacement twice. The JSON records any earlier rejected scores.\n");
        }
        if let Some(calibration) = gradient.energy_updates.first() {
            report.push_str(&format!(
                "\nThe starting structure was calibrated at ΔE₀ = {:+.6} eV, giving a full score of {:.7e}. Each full check refines ΔE₀ locally with S₀² fixed. A rejected geometry also discards its shift. The `energy_updates` in [gradient-fit.json](gradient-fit.json) list the initial calibration and the checks for the recorded start and passes, including shorter retries. The before and after scores in each update refer to the same geometry. The RMC interval applies only to subsequent Monte Carlo attempts.\n",
                calibration.after[0], calibration.score_after,
            ));
        }
        if gradient.refinement.is_some() {
            report.push_str("\nThe start scores and any spread describe the fits before the extra structure passes. Each pass starts from the best checked improvement, tries up to 64 proposals using the selected gradient paths and checks the candidate against the full objective. A missing trial score means no candidate reached that check. The structure passes stop at the limit, at the target, or on the first pass without a full-score improvement. The retained gradient score precedes any RMC moves. Resuming does not repeat the fit.\n");
        }
        if seeded {
            report.push_str("\nThe lowest-scoring qualifying structures seeded the population before generation one. Standard initialization filled any remaining slots. The initial objective and curves describe the original input. The best result includes any later improvements. Resuming uses the saved population without repeating the initial fits.\n");
            if gradient.settings.paths != GradientPaths::Single {
                report.push_str("\nA guided generation checks its gradient candidate once with the other children. Only the initial fits can retry a shorter step.\n");
            }
            let updates = saved.gradient_updates();
            if !updates.is_empty() {
                std::fs::write(
                    directory.join("gradient-updates.json"),
                    serde_json::to_vec_pretty(updates).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let wins = updates
                    .iter()
                    .filter(|g| g.trial_score.is_some_and(|s| s < g.score_before))
                    .count();
                report.push_str(&format!(
                    "\nOf the {} retained [gradient updates](gradient-updates.json), {} improved the full objective before local moves. Each uses up to 64 trials from the previous best member with the selected gradient paths. A missing trial score means no admissible candidate went to the full calculation.\n",
                    updates.len(), wins,
                ));
            }
        }
        if let Some(spread) = gradient_spread(gradient) {
            report.push_str(&format!("\n{spread}\n"));
        }
    }
    if let Some(version) = saved.refeff_version() {
        report.push_str(&format!("\nThis run used ReFEFF {version}.\n"));
    }
    if let Objective::R(transform) = &data.objective {
        report.push_str(&format!(
            "\nThe fit covers k = {:.3}–{:.3} Å⁻¹ with k weight {} and R = {:.3}–{:.3} Å. The curve files may cover a wider interval.\n",
            transform.kmin, transform.kmax, data.exafs.kweight, transform.rmin, transform.rmax
        ));
    }
    if let Some(message) =
        displacement_limit_summary(&saved.request, &p.best.structures[0].configuration)
    {
        report.push_str(&format!("\n**Best structure** · {message}\n"));
    }
    if let Some(comparison) = residual {
        report.push_str(&format!(
            "\n**Best fit** · {}\n\n\
            Each percentage divides the summed squared differences in real and imaginary χ(R) by the measured power in the same interval. Use the experimental and best columns of [the R curves](fit-r.csv), including the lower endpoint and excluding the upper one. To separate phase and magnitude in the last 1 Å, subtract the squared differences in magnitudes from the squared complex differences, sum over the interval and divide by the summed squared complex differences. This phase share describes the error, not the signal. The comparison keeps the fit’s k weight and k window and omits the R taper, noise scaling and structural penalties. The objective used for optimization can therefore differ. Empty intervals or negligible measured power give no percentage.\n",
            comparison.summary(),
        ));
    }
    report.push_str(&format!(
        "\nThe amplitude factor S₀² was fixed at {:.6}. The theoretical energy shift ΔE₀ was {:+.6} eV initially and {:+.6} eV at the best fit. Experimental energy alignment is unchanged. See [fit parameters](fit-parameters.json) for full precision.\n\n\
        ## Files\n\n\
        - [Search history](search-history.csv) contains {retained} retained {unit}. The first column keeps the original step numbers.\n\
        - [Curves in k](fit-k.csv) and [curves in R](fit-r.csv) compare the experiment with the initial and best fits.\n\
        - Open the [initial structure](initial.extxyz) or the [lowest-scoring structure](best.extxyz) in an Extended XYZ viewer. Both preserve unwrapped Cartesian coordinates in Å and any periodic cell.\n\
        - The [initial JSON](initial-configuration.json) and [best JSON](best-configuration.json) also preserve the cell. The [initial XYZ](initial.xyz) and [best XYZ](best.xyz) contain only elements and coordinates.\n\
        - To resume with the saved inputs, settings, random stream and structures, open [checkpoint.json](checkpoint.json) in the RMC workspace of the original app build.\n",
        data.exafs.s02, initial_shift[0], best_shift[0]
    ));
    if let search::Checkpoint::Rmc(checkpoint) = saved.checkpoint.as_ref() {
        let current = checkpoint
            .current()
            .structures
            .first()
            .ok_or("Missing current structure")?;
        write_extxyz("current", &current.configuration)?;
        report.push_str("- The [current structure](current.extxyz) is where sampling resumes. The last accepted move can leave it with a higher score than the best structure.\n");
    }
    if let Some(settings) = &saved.request.evolution {
        std::fs::write(
            directory.join("evolution-generations.json"),
            serde_json::to_vec_pretty(&p.evolution_history).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        report.push_str(&format!("\nThe population has {} individuals and {} elite survivors. Each nonelite child has a budget of {} local RMC attempts. The run completed {} local attempts. Structural diagnostics describe the best individual. A blank population mean indicates a historical record without that statistic.\n", settings.population, settings.elite, settings.local_steps, p.local_attempts));
    } else if !gradient_only {
        report.push_str("\nIn the history, a blank trial score means no proposal score was recorded. Acceptance describes the move itself. Current and best scores include any subsequent energy update. See [convergence details](convergence.json) for window settings.\n");
    }
    if let Some(history) = &p.structural {
        history.export(directory)?;
        report.push_str("\n[Structural curves](structural-curves.csv) and [structural history](structural-history.csv) describe the sampled configurations and radial intervals. Periodic g(r) uses species density and spherical shell volumes. Finite clusters report neighbor counts. Step numbers refer to optimizer iterations, with sampling settings and gaps in [structural evolution](structural-evolution.json).\n");
    }
    if let Some(result) = refinement {
        diagnostics::export_refinement(directory, saved, result)?;
        report.push_str("\nThe [local refinement](local-refinement.json) starts from the best structure and leaves the resumable checkpoint unchanged. Compare the [refined structure](refined.extxyz) and [refined curves](refined-fit-k.csv) separately.\n");
    }
    if let Some(preview) = calibration
        && let Some(version) = saved.refeff_version()
        && preview.refeff_version() == Some(version)
        && preview.matches_request(&saved.request, true)?
    {
        std::fs::write(
            directory.join("calibration-preview.json"),
            serde_json::to_vec_pretty(preview).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        report.push_str("\nThe [calibration preview](calibration-preview.json) is a separate estimate. The applied fit parameters are recorded in [fit parameters](fit-parameters.json).\n");
    }
    if let Some(shell) = shell {
        shell.export(directory)?;
        let center = Element::from_z(shell.center).unwrap().symbol;
        let neighbor = Element::from_z(shell.neighbor).unwrap().symbol;
        report.push_str(&format!(
            "\n## Local shell around {center}\n\n\
            The [shell summary](shell-summary.csv) counts {neighbor} neighbors per {center} absorber at distances 0 ≤ r < {} Å. The central atom is excluded. Periodic images count separately. Distance means and population variances pool the included neighbors.\n\n\
            The [angle histogram](shell-angles.csv) counts each unordered {neighbor}–{center}–{neighbor} pair once in 5° bins, including 180° in the last bin. A blank angle count means the calculation was unavailable.\n\n\
            Displacements compare all unwrapped atoms with the initial structure after subtracting the mean translation, without rotational alignment. See the [method and absorber indices](shell-method.json).\n",
            shell.cutoff,
        ));
        for warning in &shell.warnings {
            report.push_str(&format!("\n**Warning** {warning}\n"));
        }
    }
    std::fs::write(directory.join("REPORT.md"), report).map_err(|e| e.to_string())?;
    Ok(staging.keep())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn cache_advice_rounds_up_and_clears_when_the_limit_is_sufficient() {
        let mut cache = CacheStats {
            minimum_bytes: 38 * memory::MIB + 1,
            limit_bytes: 38 * memory::MIB,
            ..Default::default()
        };
        let advice = cache.warning().unwrap();
        assert!(advice.contains("39 MiB"));
        cache.repeat_misses = 5;
        assert_eq!(cache.warning().unwrap(), advice);
        cache.limit_bytes = 39 * memory::MIB;
        assert!(cache.warning().is_none());
    }

    pub(crate) fn spectrum() -> Spectrum {
        let energy: Vec<_> = (0..=650).map(|i| 8800. + 2. * i as f64).collect();
        let mu: Vec<_> = energy
            .iter()
            .map(|e| {
                let above = (e - 8980.).max(0.);
                let k = (above / 3.81).sqrt();
                1. / (1. + (-(e - 8980.) / 2.).exp())
                    + 0.06 * (4. * k).sin() * (-above / 800.).exp() * (above / 20.).min(1.)
            })
            .collect();
        let mut s =
            Spectrum::from_prepared(&energy, &mu, rexafs::analysis::AnalysisSpace::Norm, 8980.)
                .unwrap();
        s.set_name("desktop synthetic Cu")
            .calc_background()
            .unwrap();
        s
    }
    pub(crate) fn request() -> Request {
        let spectrum = spectrum();
        // Fixed calibration fixture for historical checkpoints and populations.
        let defaults = Draft::default();
        let draft = Draft {
            refine_energy: false,
            ranges: FitRanges {
                kmin: 3.,
                kmax: 10.,
                rmin: 1.2,
                rmax: 3.,
                ..legacy_rmc_ranges()
            },
            options: RefeffOptions {
                max_legs: 2,
                path_radius: 3.,
                ..defaults.options
            },
            steps: 8,
            ..defaults
        };
        let config = Configuration {
            atoms: vec![
                Atom {
                    atomic_number: 29,
                    position: [0.; 3],
                },
                Atom {
                    atomic_number: 8,
                    position: [1.9, 0., 0.],
                },
            ],
            cell: None,
        };
        Request::new(
            &spectrum,
            config,
            &draft,
            Source {
                group_id: None,
                label: "desktop synthetic Cu".into(),
                path: PathBuf::new(),
                fingerprint: 7,
                recipe: PipelineParams::default(),
            },
        )
        .unwrap()
    }
    #[cfg(feature = "refeff-runner")]
    fn run_to_completion(
        request: Request,
        previous: Option<Box<SavedRun>>,
        path: PathBuf,
    ) -> Box<SavedRun> {
        let (control, events) = spawn(request, previous, path, Action::Optimize);
        loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Restored(_, accept) => accept.send(()).unwrap(),
                Event::Finished(saved) => {
                    drop(control);
                    saved.validate().unwrap();
                    return saved;
                }
                Event::Error(error) => panic!("{error}"),
                _ => {}
            }
        }
    }

    #[test]
    fn gradient_trace_keeps_the_first_best_curve_across_ties_and_rejections() {
        let mut trace = GradientTrace::default();
        trace.record(3., &[1., 2.], Some(0.));
        trace.record(0.25, &[2., 4.], Some(1.2));
        let earlier = trace.clone();
        trace.record(0.25, &[8., 9.], Some(3.));
        trace.record(2., &[4., 3.], Some(-3.));
        assert_eq!(trace.best_shift, Some(1.2));
        assert_eq!(trace.scores, [3., 0.25, 0.25, 2.]);
        assert_eq!(trace.best, 1);
        assert!(Arc::ptr_eq(&trace.chi, &earlier.chi));
        assert_eq!(&*trace.chi, &[2., 4.]);
        assert_eq!(earlier.scores.len(), 2);
        trace.record(-0.5, &[7., 5.], Some(-1.));
        assert_eq!(trace.best_shift, Some(-1.));
        assert_eq!(trace.best, 4);
        assert_eq!(&*trace.chi, &[7., 5.]);
    }

    #[cfg(feature = "refeff-runner")]
    fn gradient_request(paths: GradientPaths) -> Request {
        let mut request = request();
        if paths != GradientPaths::Single {
            // Both directions of this Cu–O–O triangle have R_eff < 3 Å.
            request.problem.structures[0]
                .configuration
                .atoms
                .push(Atom {
                    atomic_number: 8,
                    position: [0.95, 1.65, 0.],
                });
            request.calculator.max_legs = 3;
            request.catalogue.max_legs = 3;
        }
        request
    }

    #[cfg(feature = "refeff-runner")]
    fn run_gradient(
        request: Request,
        path: &Path,
        paths: GradientPaths,
        starts: usize,
        passes: usize,
    ) -> Box<SavedRun> {
        let (control, events) = spawn(
            request,
            None,
            path.to_owned(),
            Action::Gradient {
                paths,
                starts,
                passes,
            },
        );
        match events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Finished(saved) => {
                let trace = control.gradient_trace();
                let report = saved.gradient_report().unwrap();
                assert_eq!(trace.scores[0], report.score_before);
                assert_eq!(trace.scores[trace.best], report.best_score());
                assert_eq!(
                    trace.best_shift,
                    saved.progress.best.delta_e0.first().copied()
                );
                assert_eq!(
                    trace.chi.as_ref(),
                    saved.progress.best.evaluation.datasets[0].chi
                );
                if starts == 1 {
                    let restored = GradientTrace::saved(report, &saved.progress.best);
                    assert_eq!(restored.scores, trace.scores);
                    assert_eq!(restored.best, trace.best);
                    assert_eq!(restored.best_shift, trace.best_shift);
                }
                saved
            }
            Event::Error(e) => panic!("{e}"),
            _ => panic!("Gradient fit must finish without entering RMC"),
        }
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn gradient_ensemble_saves_checked_statistics_and_exports_spread() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ensemble.json");
        let request = request();
        let seed = request.settings.moves.seed;
        let saved = run_gradient(request, &path, Default::default(), 8, 0);
        let loaded = load_run(&path).unwrap();
        let report = saved.gradient_report().unwrap();
        assert!(report.refinement.is_none());
        assert_eq!(report.settings.jitter, 0.015);
        assert_eq!(loaded.gradient_report(), Some(report));
        assert_eq!(loaded.progress.completed, 0);
        let batch = report.ensemble.as_ref().unwrap();
        assert_eq!(batch.first_seed, seed);
        assert_eq!(batch.statistics.attempted, 8);
        assert_eq!(
            loaded.progress.best.evaluation.score,
            batch
                .statistics
                .score
                .map_or(report.score_before, |s| s.min)
        );
        let exported = export(directory.path(), &loaded, None, None, None).unwrap();
        let note = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
        assert!(note.contains(&gradient_summary(report, &saved.request)));
        assert!(note.contains(&gradient_spread(report).unwrap()));
        let json = std::fs::read(exported.join("gradient-fit.json")).unwrap();
        assert_eq!(
            &serde_json::from_slice::<GradientReport>(&json).unwrap(),
            report
        );

        // Opening, displaying and exporting a checkpoint all use the same
        // record checks, even when no calculator is available for resume.
        let mut file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for (key, value) in [
            (
                "/checkpoint/gradient/ensemble/selected_seed",
                serde_json::json!(seed + 8),
            ),
            ("/checkpoint/gradient/trial_score", serde_json::json!(-1.0)),
        ] {
            let previous = file.pointer_mut(key).unwrap().take();
            *file.pointer_mut(key).unwrap() = value;
            let raw = serde_json::to_vec(&file).unwrap();
            std::fs::write(&path, &raw).unwrap();
            let invalid: SavedRun = serde_json::from_slice(&raw).unwrap();
            assert!(load_run(&path).err().unwrap().contains("gradient"));
            assert!(
                export(directory.path(), &invalid, None, None, None)
                    .unwrap_err()
                    .contains("gradient")
            );
            *file.pointer_mut(key).unwrap() = previous;
        }
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn gradient_fit_saves_and_exports_before_explicit_rmc_continuation() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gradient.json");
        let mut request = request();
        request.set_limit(2);
        let saved = run_gradient(request, &path, Default::default(), 1, 0);
        let loaded = load_run(&path).unwrap();
        let report = saved.gradient_report().unwrap();
        assert!(report.refinement.is_none());
        assert_eq!(report.settings.paths, GradientPaths::SingleAndDouble);
        assert_eq!(report.settings.jitter, 0.003);
        assert_eq!(loaded.gradient_report(), Some(report));
        assert!(report.steps > 0 && report.steps <= GradientSettings::default().max_steps);
        assert_eq!(loaded.progress.completed, 0);
        assert!(loaded.progress.history.is_empty());
        assert_eq!(
            report.score_before,
            loaded.progress.initial.evaluation.score
        );
        let best = report
            .trial_score
            .map_or(report.score_before, |s| s.min(report.score_before));
        assert_eq!(loaded.progress.best.evaluation.score, best);
        assert_eq!(loaded.progress.current_score, best);

        let exported = export(directory.path(), &loaded, None, None, None).unwrap();
        let json = std::fs::read(exported.join("gradient-fit.json")).unwrap();
        assert_eq!(
            &serde_json::from_slice::<GradientReport>(&json).unwrap(),
            report
        );
        let markdown = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
        assert!(markdown.contains(&gradient_summary(report, &saved.request)));
        assert!(markdown.contains("single scattering (two-leg limit)"));
        assert!(loaded.gradient_only());
        assert!(markdown.starts_with("# Gradient fit result"));
        assert!(markdown.contains("RMC has not started"));
        assert!(!markdown.contains("attempts completed"));
        assert!(!markdown.contains("Too little history"));

        let resumed = run_to_completion(
            loaded.request.clone(),
            Some(Box::new(loaded)),
            directory.path().join("continued.json"),
        );
        assert_eq!(resumed.progress.completed, 2);
        assert_eq!(resumed.gradient_report(), Some(report));
        assert!(!resumed.gradient_only());
        let continued = export(directory.path(), &resumed, None, None, None).unwrap();
        let markdown = std::fs::read_to_string(continued.join("REPORT.md")).unwrap();
        assert!(markdown.contains("2 of 2 attempts completed"));
        assert!(markdown.contains("Too little history"));
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn refined_gradient_survives_project_export_and_cold_rmc_continuation() {
        for (paths, starts, passes, jitter) in [
            (GradientPaths::All, 1, 4, 0.003),
            (GradientPaths::SingleAndDouble, 1, 4, 0.003),
            (GradientPaths::Important, 1, 4, 0.003),
            (GradientPaths::Single, 8, 32, 0.015),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("gradient.json");
            let mut request = gradient_request(paths);
            request.set_limit(2);
            let saved = run_gradient(request, &path, paths, starts, passes);
            let report = saved.gradient_report().unwrap();
            assert_eq!(report.settings.paths, paths);
            assert_eq!(report.settings.jitter, jitter);
            assert_eq!(report.ensemble.is_some(), starts > 1);
            assert_eq!(
                report
                    .ensemble
                    .as_ref()
                    .map_or(1, |s| s.statistics.attempted),
                starts
            );
            let refinement = report.refinement.as_ref().unwrap();
            assert_eq!(refinement.pass_limit, passes);
            assert!(refinement.passes.len() <= passes);
            assert!(refinement.passes.iter().all(|p| p.steps <= 64));
            if let Some(first) = refinement.passes.first() {
                assert_eq!(Some(first.score_before), report.trial_score);
            }
            assert_eq!(saved.progress.completed, 0);
            assert!(saved.progress.history.is_empty());
            assert_eq!(saved.progress.current_score, report.best_score());
            assert_eq!(saved.progress.best.evaluation.score, report.best_score());
            let project = Project {
                draft: Draft {
                    gradient_paths: paths,
                    gradient_starts: starts,
                    gradient_passes: passes,
                    ..Default::default()
                },
                saved: Some(Box::new(load_run(&path).unwrap())),
                ..Default::default()
            };
            let bytes = serde_json::to_vec(&project).unwrap();
            let reopened: Project = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(reopened.draft.gradient_paths, paths);
            assert_eq!(reopened.draft.enabled_gradient_passes(), Some(passes));
            let loaded = reopened.saved.unwrap();
            assert_eq!(loaded.gradient_report(), Some(report));
            let exported = export(directory.path(), &loaded, None, None, None).unwrap();
            let json = std::fs::read(exported.join("gradient-fit.json")).unwrap();
            assert_eq!(
                &serde_json::from_slice::<GradientReport>(&json).unwrap(),
                report
            );
            let markdown = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
            assert!(markdown.contains(&gradient_summary(report, &saved.request)));
            if paths != GradientPaths::Single {
                assert_eq!(report.multiple_paths, 2);
                if paths == GradientPaths::Important {
                    assert!(markdown.contains("Top 95% (important paths)"));
                    assert!(markdown.contains("2 of 2 varying multiple-scattering paths"));
                    assert!(markdown.contains("at least 95%"));
                }
                assert!(markdown.contains("2 varying multiple-scattering paths at the start"));
                assert!(markdown.contains("R_eff ≤ 3 Å · up to 3 legs"));
                assert!(markdown.contains("local linear estimate"));
                assert!(markdown.contains("half-length of at most 3 Å and up to 3 legs"));
                assert!(!markdown.contains("holds multiple scattering fixed"));
            }
            assert!(markdown.contains(&format!("of {passes} structure passes")));
            assert!(markdown.contains(&format!(
                "retained gradient score {:.7e}",
                report.best_score()
            )));
            let resumed = run_to_completion(
                loaded.request.clone(),
                Some(loaded),
                directory.path().join("continued.json"),
            );
            assert_eq!(resumed.progress.completed, 2);
            assert_eq!(resumed.gradient_report(), Some(report));
            assert_eq!(
                gradient_summary(resumed.gradient_report().unwrap(), &resumed.request),
                gradient_summary(report, &saved.request)
            );
        }
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn refined_gradient_summary_explains_why_the_start_was_not_used() {
        let directory = tempfile::tempdir().unwrap();
        let saved = run_gradient(
            request(),
            &directory.path().join("one.json"),
            Default::default(),
            1,
            4,
        );
        let mut report = saved.gradient_report().unwrap().clone();
        report.refinement.as_mut().unwrap().passes.clear();
        for (outcome, score, reason) in [
            (
                GradientOutcome::ConstraintRejected,
                None,
                "structural constraint",
            ),
            (
                GradientOutcome::NoDescent,
                None,
                "no approximate improvement",
            ),
            (GradientOutcome::AlreadyFit, None, "initial target met"),
            (
                GradientOutcome::NoImprovement,
                Some(report.score_before),
                "rejected start",
            ),
            (
                GradientOutcome::Accepted,
                Some(report.score_before - 1.),
                "checked start",
            ),
        ] {
            report.outcome = outcome;
            report.trial_score = score;
            let summary = gradient_summary(&report, &saved.request);
            assert!(summary.contains(reason), "{summary}");
            assert!(summary.contains("0 of 4 structure passes"));
        }
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn seeded_population_runs_generations_and_resumes_from_generation_zero() {
        let directory = tempfile::tempdir().unwrap();
        for (local_steps, starts, paths) in [
            (0, 1, GradientPaths::All),
            (1, 1, GradientPaths::SingleAndDouble),
            (1, 1, GradientPaths::Important),
            (1, 8, GradientPaths::All),
            (0, 32, GradientPaths::Single),
        ] {
            let mut request = gradient_request(paths);
            request.evolution = Some(EvolutionSettings {
                population: 3,
                elite: 1,
                generations: 2,
                local_steps,
                ..Default::default()
            });
            let tracking = request.structural.as_mut().unwrap();
            tracking.stride = 1;
            tracking.generations = true;
            let path = directory.path().join("seeded.json");
            let action = Action::SeedEvolution { paths, starts };
            let (_control, events) = spawn(request.clone(), None, path.clone(), action);
            let initial = match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Saved(saved) => saved,
                Event::Error(e) => panic!("{e}"),
                _ => panic!("The first checkpoint must contain the seeded population"),
            };
            initial.validate().unwrap();
            assert_eq!(initial.progress.completed, 0);
            assert_eq!(initial.progress.local_attempts, 0);
            assert_eq!(
                initial.progress.initial.structures,
                request.problem.structures
            );
            let report = initial.gradient_report().unwrap();
            assert_eq!(report.settings.paths, paths);
            assert_eq!(
                report.multiple_paths,
                if paths == GradientPaths::Single { 0 } else { 2 }
            );
            let stats = &report.ensemble.as_ref().unwrap().statistics;
            assert_eq!(stats.attempted, starts);
            assert_eq!(
                stats.shell,
                Some(request.structural.as_ref().unwrap().range)
            );
            assert_eq!(
                report.settings.jitter,
                if starts == 1 { 0.003 } else { 0.015 }
            );
            assert_eq!(
                report.score_before,
                initial.progress.initial.evaluation.score
            );
            if let Some(score) = stats.score {
                assert!(initial.progress.best.evaluation.score <= score.min);
            }
            loop {
                match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                    Event::Finished(_) => break,
                    Event::Error(e) => panic!("{e}"),
                    Event::Progress(_) => {}
                    _ => panic!("Generations should start automatically after seeding"),
                }
            }
            let finished = load_run(&path).unwrap();
            assert_eq!(finished.progress.completed, 2);
            assert_eq!(finished.progress.local_attempts, 4 * local_steps);
            assert_eq!(finished.gradient_report(), Some(report));
            let updates = finished.gradient_updates();
            assert_eq!(updates[0].generation, 1);
            assert_eq!(
                updates[0].score_before,
                initial.progress.best.evaluation.score
            );
            if let [first, second] = updates {
                assert_eq!(second.generation, 2);
                assert!(second.score_before < first.score_before);
            } else {
                assert_eq!(updates.len(), 1);
                assert!(
                    updates[0]
                        .trial_score
                        .is_none_or(|s| s >= updates[0].score_before)
                );
            }
            let mut checkpoint = serde_json::to_value(&initial).unwrap();
            if paths == GradientPaths::Single {
                // Older gradient-seeded populations always used single scattering.
                let gradient = &mut checkpoint["checkpoint"]["evolution"]["gradient"];
                gradient["settings"]
                    .as_object_mut()
                    .unwrap()
                    .remove("paths");
                gradient.as_object_mut().unwrap().remove("multiple_paths");
            }
            let restored: SavedRun = serde_json::from_value(checkpoint).unwrap();
            let resumed = run_to_completion(
                request.clone(),
                Some(Box::new(restored)),
                directory.path().join("resumed.json"),
            );
            assert_eq!(
                serde_json::to_value(&finished.checkpoint).unwrap(),
                serde_json::to_value(&resumed.checkpoint).unwrap()
            );
            let exported = export(directory.path(), &resumed, None, None, None).unwrap();
            let markdown = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
            assert!(markdown.contains(&gradient_summary(report, &request)));
            assert!(markdown.contains("with gradient seeds"));
            assert!(markdown.contains("gradient-updates.json"));
            if paths != GradientPaths::Single {
                assert!(markdown.contains("R_eff ≤ 3 Å · up to 3 legs"));
                assert!(markdown.contains("2 varying multiple-scattering paths at the start"));
                assert!(markdown.contains("Only the initial fits can retry a shorter step"));
            }
            let updates = std::fs::read(exported.join("gradient-updates.json")).unwrap();
            assert_eq!(
                serde_json::from_slice::<Vec<EvolutionGradientUpdate>>(&updates).unwrap(),
                resumed.gradient_updates()
            );
            let json = std::fs::read(exported.join("gradient-fit.json")).unwrap();
            assert_eq!(
                &serde_json::from_slice::<GradientReport>(&json).unwrap(),
                report
            );

            let mut inconsistent = finished.clone();
            Arc::make_mut(&mut inconsistent.progress.initial)
                .evaluation
                .score += 1.;
            assert!(
                inconsistent
                    .validate()
                    .unwrap_err()
                    .contains("gradient baseline")
            );
            let (_control, events) = spawn(request, Some(initial), path.clone(), action);
            assert!(matches!(
                events.recv_timeout(Duration::from_secs(60)).unwrap(),
                Event::Error(message) if message.contains("new session")
            ));
            assert_eq!(load_run(&path).unwrap().progress.completed, 2);
        }
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn evolutionary_and_hybrid_workers_resume_the_exact_population_and_rng() {
        let directory = tempfile::tempdir().unwrap();
        for local_steps in [0, 1] {
            let mut request = request();
            request.evolution = Some(EvolutionSettings {
                population: 3,
                elite: 1,
                generations: 4,
                local_steps,
                ..Default::default()
            });
            request.structural.as_mut().unwrap().stride = 1;
            request.structural.as_mut().unwrap().generations = true;
            let all = run_to_completion(request.clone(), None, directory.path().join("all.json"));
            assert!(all.gradient_report().is_none());
            let mut partial = request.clone();
            partial.set_limit(2);
            let first = run_to_completion(partial, None, directory.path().join("first.json"));
            assert_eq!(first.progress.completed, 2);
            assert_eq!(first.progress.local_attempts, 2 * 2 * local_steps);
            let restored = load_run(&directory.path().join("first.json")).unwrap();
            assert_eq!(restored.refeff_version(), Some(REFEFF_VERSION));
            assert!(restored.incompatible_refeff().is_none());
            let legacy = as_previous_refeff(&restored);
            assert_eq!(legacy.incompatible_refeff(), Some("0.4.0"));
            legacy.validate().unwrap();
            let mut continuation = restored.request.clone();
            continuation.set_limit(4);
            continuation.cache_mib = Some(128);
            let resumed = run_to_completion(
                continuation,
                Some(Box::new(restored)),
                directory.path().join("resumed.json"),
            );
            let project_roundtrip: SavedRun =
                serde_json::from_value(serde_json::to_value(&resumed).unwrap()).unwrap();
            project_roundtrip.validate().unwrap();
            let mut extension = project_roundtrip.clone();
            assert!(Arc::ptr_eq(
                &extension.checkpoint,
                &project_roundtrip.checkpoint
            ));
            extension.request.set_limit(5);
            extension.validate().unwrap();
            let mut inconsistent = extension.clone();
            inconsistent.progress.limit = 5;
            assert!(inconsistent.validate().is_err());
            extension.request.settings.moves.seed += 1;
            assert!(extension.validate().is_err());
            let mut empty = serde_json::to_value(&resumed).unwrap();
            assert!(empty["checkpoint"]["evolution"]["population"].is_array());
            empty["checkpoint"]["evolution"]["population"] = serde_json::json!([]);
            let empty: SavedRun = serde_json::from_value(empty).unwrap();
            assert!(empty.validate().is_err());
            assert_eq!(resumed.progress.completed, 4);
            assert_eq!(resumed.progress.local_attempts, 4 * 2 * local_steps);
            assert_eq!(
                serde_json::to_value(&all.checkpoint).unwrap(),
                serde_json::to_value(&resumed.checkpoint).unwrap()
            );
            assert_eq!(all.progress.best.as_ref(), resumed.progress.best.as_ref());
            assert_eq!(
                resumed.progress.structural.as_ref().unwrap().current.step,
                4
            );
            let exported = export(directory.path(), &resumed, None, None, None).unwrap();
            let trace = std::fs::read_to_string(exported.join("search-history.csv")).unwrap();
            assert!(trace.starts_with("generation,best_score,mean_score"));
            assert_eq!(
                trace.lines().count(),
                resumed.progress.evolution_history.len() + 1
            );
            let report = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
            assert!(report.contains("population scores"));
            assert!(report.contains("(best.extxyz)"));
            assert!(!report.contains("current.extxyz"));
            assert!(!exported.join("current.extxyz").exists());
            let shell = shell::analyze(&resumed, 8, 2.5).unwrap();
            assert_eq!(shell.rows.len(), 2);
            assert_eq!(shell.rows[1].label, "Best");
            assert!(!report.contains("InsufficientHistory"));
            assert!(exported.join("structural-history.csv").exists());
            if let Some(capture) = std::env::var_os("REXAFS_TEST_CAPTURE_DIR") {
                save_run(
                    &PathBuf::from(capture)
                        .join(format!("synthetic-evolution-local-{local_steps}.json")),
                    &resumed,
                    None,
                )
                .unwrap();
            }
            let mut corrupted = (*resumed).clone();
            corrupted.progress.local_attempts += 1;
            assert!(corrupted.validate().is_err());
            let mut corrupted = (*resumed).clone();
            corrupted.progress.evolution_history[0].best_score += 1.;
            assert!(corrupted.validate().is_err());
            let mut corrupted = (*resumed).clone();
            corrupted.request.structural.as_mut().unwrap().generations = false;
            assert!(corrupted.validate().is_err());
            let mut corrupted = (*resumed).clone();
            let history = Arc::make_mut(corrupted.progress.structural.as_mut().unwrap());
            history.centers = vec![1];
            assert!(corrupted.validate().is_err());
        }
        let mut draft = Draft::default();
        assert!(draft.refines_energy());
        draft.search = search::Mode::Hybrid;
        assert!(draft.evolution_settings().unwrap().is_some());
        assert!(!draft.refines_energy());
        draft.search = search::Mode::Rmc;
        assert!(draft.refines_energy());
    }

    #[test]
    fn energy_refinement_is_optional_and_checks_full_shifted_coverage() {
        let spectrum = spectrum();
        let reference = request();
        let configuration = reference.problem.structures[0].configuration.clone();
        let mut draft = Draft::default();
        draft.ranges.rmin = 1.2;
        draft.ranges.kmin = 3.;
        draft.ranges.kmax = 10.;
        draft.refine_energy = true;
        draft.s02 = 0.8;
        draft.energy_refinement.bounds = [-600., 15.];
        draft.energy_refinement.initial_step = 1.;
        draft.transform_settings = Some(rexafs::fitting::FeffFitTransform {
            dk: 1.,
            ..Default::default()
        });
        let built = Request::new(
            &spectrum,
            configuration.clone(),
            &draft,
            reference.source.clone(),
        )
        .unwrap();
        assert!(built.settings.energy_refinement.is_some());
        assert_eq!(built.problem.datasets[0].exafs.s02, 0.8);
        assert!(built.calculator.kmax > draft.options.kmax);
        draft.energy_refinement.bounds[1] = 50.;
        assert!(
            Request::new(
                &spectrum,
                configuration.clone(),
                &draft,
                reference.source.clone()
            )
            .is_err()
        );
        draft.refine_energy = false;
        assert!(
            Request::new(&spectrum, configuration, &draft, reference.source)
                .unwrap()
                .settings
                .energy_refinement
                .is_none()
        );
        let old: Draft = serde_json::from_str("{}").unwrap();
        assert!(!draft.seed_evolution && !old.seed_evolution);
        assert!(!old.refine_energy);
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn gradient_worker_refines_energy_saves_and_continues_with_the_same_calibration() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gradient-energy.json");
        let mut request = gradient_request(GradientPaths::SingleAndDouble);
        request.settings.energy_refinement = Some(EnergyRefinement {
            bounds: [-2., 2.],
            interval: 2,
            ..Default::default()
        });
        request.set_limit(2);
        let original = serde_json::to_value(&request.problem).unwrap();
        let saved = run_gradient(request, &path, GradientPaths::SingleAndDouble, 1, 4);
        let report = saved.gradient_report().unwrap();
        assert_eq!(saved.progress.completed, 0);
        assert_eq!(
            report.energy_updates[0].score_before,
            saved.progress.initial.evaluation.score
        );
        assert_eq!(report.energy_updates[0].score_after, report.score_before);
        assert_eq!(saved.progress.best.evaluation.score, report.best_score());
        assert_eq!(
            serde_json::to_value(&saved.request.problem).unwrap(),
            original
        );
        let loaded = load_run(&path).unwrap();
        assert_eq!(saved.progress.best, loaded.progress.best);
        let exported = export(directory.path(), &loaded, None, None, None).unwrap();
        let json = std::fs::read(exported.join("gradient-fit.json")).unwrap();
        assert_eq!(
            &serde_json::from_slice::<GradientReport>(&json).unwrap(),
            report
        );
        let parameters: serde_json::Value =
            serde_json::from_slice(&std::fs::read(exported.join("fit-parameters.json")).unwrap())
                .unwrap();
        assert_eq!(
            parameters["best_delta_e0"],
            serde_json::to_value(&saved.progress.best.delta_e0).unwrap()
        );
        let note = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
        assert!(note.contains("Each full check refines ΔE₀"));
        let resumed = run_to_completion(
            loaded.request.clone(),
            Some(Box::new(loaded)),
            directory.path().join("resumed.json"),
        );
        assert_eq!(resumed.gradient_report(), Some(report));
        assert_eq!(resumed.progress.completed, 2);
        assert!(resumed.progress.history[0].energy.is_none());
        assert!(resumed.progress.history[1].energy.is_some());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn energy_worker_exports_shifts_matching_saved_spectra_and_preserves_fixed_amplitude() {
        let mut request = request();
        request.settings.energy_refinement = Some(EnergyRefinement {
            bounds: [-2., 2.],
            interval: 2,
            ..Default::default()
        });
        request.settings.moves.steps = 4;
        request.problem.datasets[0].exafs.s02 = 0.8;
        let original = serde_json::to_value(&request.problem).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let (control, events) = spawn(
            request,
            None,
            directory.path().join("energy-run.json"),
            Action::Optimize,
        );
        let saved = loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Finished(saved) => break saved,
                Event::Error(e) => panic!("{e}"),
                _ => {}
            }
        };
        drop(control);
        saved.validate().unwrap();
        assert_eq!(
            serde_json::to_value(&saved.request.problem).unwrap(),
            original
        );
        assert_eq!(
            saved
                .progress
                .history
                .iter()
                .filter(|r| r.energy.is_some())
                .map(|r| r.step)
                .collect::<Vec<_>>(),
            [2, 4]
        );
        let loaded = load_run(&directory.path().join("energy-run.json")).unwrap();
        assert_eq!(loaded.progress.best.delta_e0, saved.progress.best.delta_e0);
        let exported = export(directory.path(), &loaded, None, None, None).unwrap();
        let parameters: serde_json::Value =
            serde_json::from_slice(&std::fs::read(exported.join("fit-parameters.json")).unwrap())
                .unwrap();
        assert_eq!(parameters["s02_fixed"], serde_json::json!([0.8]));
        assert_eq!(
            parameters["best_delta_e0"],
            serde_json::to_value(&loaded.progress.best.delta_e0).unwrap()
        );
        let mut calc = PreparedRefeffCalculator::new(
            loaded.request.calculator.clone(),
            loaded
                .request
                .problem
                .structures
                .iter()
                .map(|s| s.configuration.clone())
                .collect(),
            loaded.request.acceleration_settings().unwrap(),
        )
        .unwrap();
        let best = loaded.progress.best.clone();
        let resumed = search::Session::resume(loaded, &mut calc).unwrap();
        assert_eq!(resumed.best(), best.as_ref());
    }

    #[test]
    fn checkpoint_problem_includes_the_full_complex_fourier_cache() {
        let mut problem = request().problem;
        let source = problem.datasets[0].source.as_ref().unwrap();
        let mut spectrum = source.spectrum().clone();
        spectrum.fft().unwrap();
        problem.datasets[0] =
            RmcDataset::from_spectrum(&spectrum, source.options().clone()).unwrap();
        assert!(same_problem(&problem, &problem.clone()).unwrap());
        let mut changed = serde_json::to_value(&problem).unwrap();
        let cache = &mut changed["datasets"][0]["source"]["spectrum"]["xftf"]["chir"];
        assert!(cache["original_length"].is_number());
        cache["original_length"] = serde_json::json!(1);
        let changed: EnsembleProblem = serde_json::from_value(changed).unwrap();
        // Ordinary spectrum equality intentionally skips the cached transform.
        assert_eq!(problem, changed);
        assert!(!same_problem(&problem, &changed).unwrap());
    }

    #[test]
    fn path_coverage_message_uses_the_requested_fit_range() {
        let warning = path_coverage_warning(6., 4.).unwrap();
        assert!(warning.contains("6.0 Å"));
        assert!(warning.contains("4.0 Å"));
        assert!(path_coverage_warning(4., 4.).is_none());
        assert!(path_coverage_warning(3., 5.).is_none());
        assert!(path_coverage_warning(f64::NAN, 4.).is_none());
    }

    #[test]
    fn gradient_passes_are_optional_in_old_projects_and_omitted_when_off() {
        let mut project: Project =
            serde_json::from_str(r#"{"draft":{"gradient_starts":8}}"#).unwrap();
        assert_eq!(project.draft.gradient_paths, GradientPaths::Single);
        assert!(!project.draft.refines_energy());
        assert_eq!(project.draft.enabled_gradient_passes(), Some(0));
        assert_eq!(project.draft.enabled_gradient_starts(), Some(8));
        assert!(
            serde_json::to_value(&project).unwrap()["draft"]
                .get("gradient_passes")
                .is_none()
        );
        project.draft.gradient_passes = 4;
        let bytes = serde_json::to_vec(&project).unwrap();
        let reopened: Project = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(reopened.draft.enabled_gradient_passes(), Some(4));
    }

    #[test]
    fn form_validation_and_continuation_preserve_the_saved_budget() {
        let spectrum = spectrum();
        let request = request();
        let configuration = &request.problem.structures[0].configuration;
        let mut draft = Draft::default();
        draft.ranges.rmin = 1.2;
        assert!(draft.validate_form(&spectrum, configuration).is_ok());
        draft.gradient_starts = 4;
        assert!(
            draft
                .validate_form(&spectrum, configuration)
                .unwrap_err()
                .contains("gradient starts")
        );
        draft.search = search::Mode::Genetic;
        assert!(draft.validate_form(&spectrum, configuration).is_ok());
        draft.search = search::Mode::Rmc;
        draft.gradient_starts = 1;
        draft.gradient_passes = 8;
        assert!(
            draft
                .validate_form(&spectrum, configuration)
                .unwrap_err()
                .contains("structure passes")
        );
        draft.search = search::Mode::Hybrid;
        assert!(draft.validate_form(&spectrum, configuration).is_ok());
        draft.search = search::Mode::Rmc;
        draft.gradient_passes = 4;
        draft.ranges.rmin = 0.1;
        assert!(
            draft
                .validate_form(&spectrum, configuration)
                .unwrap_err()
                .contains("Rbkg")
        );
        draft.ranges.rmin = 1.2;
        draft.step_size = 0.;
        assert!(
            draft
                .validate_form(&spectrum, configuration)
                .unwrap_err()
                .contains("Move size")
        );
        draft.step_size = 0.03;
        draft.fixed_atoms = "0,1".into();
        assert!(
            draft
                .validate_form(&spectrum, configuration)
                .unwrap_err()
                .contains("movable")
        );
        draft.fixed_atoms = "0".into();
        draft.s02 = 0.;
        assert!(
            draft
                .validate_form(&spectrum, configuration)
                .unwrap_err()
                .contains("S₀²")
        );
        assert_eq!(continuation_limit(80, 100, 0).unwrap(), 100);
        assert_eq!(continuation_limit(100, 100, 25).unwrap(), 125);
        assert!(continuation_limit(100, 100, 0).is_err());
        assert!(continuation_limit(1_000_000_000, 1_000_000_000, 1).is_err());
        assert!(continuation_limit(usize::MAX, usize::MAX, 1).is_err());
    }

    #[test]
    fn input_snapshot_retains_processing_and_rejects_unsupported_modes() {
        let spectrum = spectrum();
        let before = serde_json::to_value(&spectrum).unwrap();
        let request = request();
        let configuration = request.problem.structures[0].configuration.clone();
        let mut draft = Draft::default();
        draft.ranges.rmin = 1.2;
        let good = Request::new(
            &spectrum,
            configuration.clone(),
            &draft,
            request.source.clone(),
        )
        .unwrap();
        assert_eq!(serde_json::to_value(&spectrum).unwrap(), before);
        assert_eq!(
            serde_json::to_value(good.problem.datasets[0].source.as_ref().unwrap().spectrum())
                .unwrap(),
            before
        );
        draft.ranges.rmin = 0.1;
        assert!(
            Request::new(
                &spectrum,
                configuration.clone(),
                &draft,
                request.source.clone()
            )
            .is_err()
        );
        draft.ranges.rmin = 1.2;
        draft.ranges.fitspace = FitSpaceSpec::K;
        assert!(
            Request::new(
                &spectrum,
                configuration.clone(),
                &draft,
                request.source.clone()
            )
            .is_err()
        );
        draft.ranges.fitspace = FitSpaceSpec::R;
        draft.ranges.kweights = vec![1., 2.];
        assert!(Request::new(&spectrum, configuration, &draft, request.source).is_err());
    }
    #[test]
    fn positive_calibration_retains_native_window_without_unresolved_low_k() {
        let spectrum = spectrum();
        let reference = request();
        let mut draft = Draft {
            delta_e0: 8.76,
            refine_energy: false,
            ranges: legacy_rmc_ranges(),
            ..Default::default()
        };
        draft.ranges.kmin = 4.;
        draft.ranges.kmax = 10.;
        draft.ranges.rmin = 1.2;
        let request = Request::new(
            &spectrum,
            reference.problem.structures[0].configuration.clone(),
            &draft,
            reference.source.clone(),
        )
        .unwrap();
        let data = &request.problem.datasets[0].exafs;
        assert!(data.k[0] > 1.5 && data.k[0] <= 2.);
        assert!(data.k.last().unwrap() >= &12.);
        assert!(data.theoretical_k().unwrap().iter().all(|k| k.is_finite()));
        draft.delta_e0 = 40.;
        assert!(
            draft
                .validate_form(&spectrum, &reference.problem.structures[0].configuration)
                .unwrap_err()
                .contains("k min above")
        );
    }
    #[test]
    fn new_energy_scans_fit_the_taper_and_preserve_user_ranges() {
        let spectrum = spectrum();
        let mut project = Project::default();
        let mut recipe = PipelineParams {
            fft_kmin: Some(2.),
            fft_kmax: Some(15.),
            fft_dk: Some(1.),
            fft_kstep: Some(0.05),
            ..Default::default()
        };
        project.use_spectrum_ranges(&spectrum, &recipe).unwrap();
        assert_eq!(project.draft.calibration_range, [-15., 8.]);
        assert_eq!(project.draft.energy_refinement.bounds, [-15., 8.]);
        let scan = diagnostics::calibration_settings(&project.draft).unwrap();
        let template = request();
        let built = Request::new(
            &spectrum,
            template.problem.structures[0].configuration.clone(),
            &project.draft,
            template.source,
        )
        .unwrap();
        assert_eq!(
            built.settings.energy_refinement.as_ref(),
            Some(&project.draft.energy_refinement)
        );
        let mut data = built.problem.datasets[0].exafs.clone();
        for &shift in &scan.delta_e0 {
            data.delta_e0 = shift;
            assert!(data.theoretical_k().is_ok());
        }
        data.delta_e0 = 8.5;
        assert!(data.theoretical_k().is_err());
        // Fit settings can be edited before importing the first spectrum.
        let mut refining = Project::default();
        refining.draft.refine_energy = true;
        refining.use_spectrum_ranges(&spectrum, &recipe).unwrap();
        assert_eq!(refining.draft.calibration_range, [-15., 8.]);
        assert_eq!(refining.draft.energy_refinement.bounds, [-15., 8.]);
        assert!(refining.draft.k_support(&spectrum).is_ok());

        project.draft.calibration_range = [-6., 7.];
        project.draft.energy_refinement.bounds = [-5., 5.];
        recipe.fft_kmin = Some(3.);
        project.use_spectrum_ranges(&spectrum, &recipe).unwrap();
        assert_eq!(project.draft.calibration_range, [-6., 7.]);
        assert_eq!(project.draft.energy_refinement.bounds, [-5., 5.]);
        let mut wide = Project::default();
        wide.use_spectrum_ranges(&spectrum, &recipe).unwrap();
        assert_eq!(wide.draft.calibration_range, [-15., 15.]);
        assert_eq!(wide.draft.energy_refinement.bounds, [-15., 15.]);
    }

    #[test]
    fn spectrum_defaults_and_live_builder_preserve_data_and_bound_resources() {
        let spectrum = spectrum();
        let before = serde_json::to_value(&spectrum).unwrap();
        let mut draft = Draft {
            s02: 0.85,
            ..Default::default()
        };
        let recipe = PipelineParams {
            fft_kmin: Some(3.),
            fft_kmax: Some(30.),
            fft_kweight: Some(2.),
            ..Default::default()
        };
        draft.use_spectrum_ranges(&spectrum, &recipe).unwrap();
        assert_eq!(draft.s02, 0.85);
        assert_eq!(draft.ranges.kmin, 3.);
        assert_eq!(
            draft.ranges.kmax,
            *spectrum.k().unwrap().iter().last().unwrap()
        );
        assert_eq!(draft.transform().dk, 1.); // Processing default, not fit default 4.
        assert!(
            (draft.ranges.rmin - crate::fitting::spectrum_rbkg(&spectrum).unwrap() - 0.15).abs()
                < 1e-12
        );
        assert_eq!(draft.options.path_criteria, [0., 0.]);
        assert_eq!(serde_json::to_value(&spectrum).unwrap(), before);
        let structure = rexafs::structure::BuiltinLibrary::get()
            .unwrap()
            .structure("cu2o_cuprite")
            .unwrap();
        let small = build_preview(&structure, [2; 3]).unwrap();
        let large = build_preview(&structure, [3; 3]).unwrap();
        assert_eq!(small.atoms.len(), 48);
        assert_eq!(large.atoms.len(), 162);
        assert!(large.cell.unwrap()[0][0] > small.cell.unwrap()[0][0]);
        assert!(build_preview(&structure, [0, 2, 2]).is_err());
        assert!(build_preview(&structure, [10_000; 3]).is_err());
        assert_eq!(small.atoms.len(), 48); // Last valid preview remains owned.
        let request = Request::new(&spectrum, small, &draft, request().source).unwrap();
        assert_eq!(request.settings.moves.steps, 10_000);
        assert_eq!(request.settings.moves.step_size, 0.05);
    }

    #[test]
    fn copied_transform_and_extended_calculation_support_are_retained() {
        use rexafs::xafs::xafsutils::FTWindow;
        let spectrum = spectrum();
        let recipe = PipelineParams {
            fft_kmin: Some(3.5),
            fft_kmax: Some(16.),
            fft_dk: Some(1.4),
            fft_dk2: Some(0.8),
            fft_window: Some(FTWindow::Hanning),
            fft_kweight: Some(3.),
            fft_kstep: Some(0.05),
            fft_nfft: Some(4096),
            bft_rmin: Some(1.4),
            bft_rmax: Some(4.5),
            bft_dr: Some(0.3),
            bft_dr2: Some(0.7),
            bft_window: Some(FTWindow::Parzen),
            ..Default::default()
        };
        let mut draft = Draft {
            delta_e0: -10.,
            ..Default::default()
        };
        draft.use_spectrum_ranges(&spectrum, &recipe).unwrap();
        let expected = draft.transform();
        assert_eq!(
            (expected.kmin, expected.kmax, expected.rmin, expected.rmax),
            (3.5, 16., 1.4, 4.5)
        );
        assert_eq!(
            (expected.dk, expected.dk2, expected.window),
            (1.4, Some(0.8), FTWindow::Hanning)
        );
        assert_eq!(
            (expected.dr, expected.dr2, expected.rwindow),
            (0.3, Some(0.7), FTWindow::Parzen)
        );
        assert_eq!(
            (expected.kstep, expected.nfft, expected.primary_kweight()),
            (Some(0.05), 4096, 3.)
        );
        let reference = request();
        let mut source = reference.source;
        source.recipe = recipe;
        let request = Request::new(
            &spectrum,
            reference.problem.structures[0].configuration.clone(),
            &draft,
            source,
        )
        .unwrap();
        assert_eq!(
            request.problem.datasets[0].objective,
            Objective::R(expected)
        );
        assert!(request.calculator.kmax > 16.);
        assert!(
            request.problem.datasets[0]
                .exafs
                .theoretical_k()
                .unwrap()
                .iter()
                .all(|k| *k <= request.calculator.kmax)
        );
        let restored: Request =
            serde_json::from_value(serde_json::to_value(&request).unwrap()).unwrap();
        assert_eq!(restored.problem, request.problem);
        // A manual range edit keeps the copied taper; old projects keep their original default.
        draft.ranges.kmax = 14.;
        assert_eq!(draft.transform().kmax, 14.);
        assert_eq!(draft.transform().dk, 1.4);
        let legacy: Draft = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.transform().dk, 4.);
        assert_eq!(legacy.energy_refinement, EnergyRefinement::default());
        assert_eq!(legacy.calibration_range, [-15., 15.]);
        assert_eq!(Draft::default().transform().dk, 1.);
        assert!(Draft::default().k_support(&spectrum).is_ok());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn older_requests_keep_legacy_electronic_order_and_resource_identity() {
        let request = request();
        assert!(request.reuse_electronic_inputs);
        let mut value = serde_json::to_value(request).unwrap();
        for key in ["reuse_electronic_inputs", "workers", "parallel_paths"] {
            value.as_object_mut().unwrap().remove(key);
        }
        let restored: Request = serde_json::from_value(value).unwrap();
        let settings = restored.acceleration_settings().unwrap();
        assert!(!settings.reuse_electronic_inputs);
        assert_eq!(settings.workers, 1);
        assert!(!settings.parallel_paths);
        assert_eq!(
            settings.max_contexts,
            AccelerationSettings::default().max_contexts
        );
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn worker_budget_is_automatic_for_new_jobs_and_frozen_on_submission() {
        let mut draft = Draft::default();
        assert_eq!(draft.workers, None);
        assert!(draft.parallel_paths);
        assert_eq!(draft.resolved_workers().unwrap(), available_workers());
        let old: Draft = serde_json::from_str("{}").unwrap();
        assert_eq!(old.workers, Some(1));
        assert!(!old.parallel_paths);
        let reference = request();
        // Use the same checked form and measured spectrum as the native worker.
        draft.ranges.rmin = 1.2;
        draft.ranges.kmin = 3.;
        draft.ranges.kmax = 10.;
        draft.workers = Some(4);
        let built = Request::new(
            &spectrum(),
            reference.problem.structures[0].configuration.clone(),
            &draft,
            reference.source,
        )
        .unwrap();
        assert_eq!(built.workers, 4);
        assert_eq!(built.acceleration_settings().unwrap().workers, 4);
        assert!(built.acceleration_settings().unwrap().parallel_paths);
        let restored: Request =
            serde_json::from_value(serde_json::to_value(&built).unwrap()).unwrap();
        assert_eq!(restored.workers, 4);
        draft.workers = Some(0);
        assert!(draft.resolved_workers().is_err());
        draft.workers = Some(65);
        assert!(draft.resolved_workers().is_err());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn all_256_absorbers_receive_contexts_without_repeating_shared_datasets() {
        let mut request = request();
        let structure = rexafs::structure::BuiltinLibrary::get()
            .unwrap()
            .structure("cu")
            .unwrap();
        let configuration = build_preview(&structure, [4; 3]).unwrap();
        assert_eq!(configuration.atoms.len(), 256);
        request.problem.structures[0].configuration = configuration;
        request.problem.datasets[0].exafs.absorbers = (0..256).collect();
        request
            .problem
            .datasets
            .push(request.problem.datasets[0].clone());
        let settings = request.acceleration_settings().unwrap();
        assert_eq!(settings.max_contexts, 256);
        assert_eq!(settings.max_total_paths, request.max_total_paths.unwrap());
        request.problem.datasets[1].exafs.edge = Edge::L3;
        assert_eq!(request.acceleration_settings().unwrap().max_contexts, 512);
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn catalogue_limits_roundtrip_and_legacy_requests_keep_their_identity() {
        let mut request = request();
        request.max_total_paths = Some(3_000_000);
        let encoded = serde_json::to_value(&request).unwrap();
        let restored: Request = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(
            restored.acceleration_settings().unwrap().max_total_paths,
            3_000_000
        );
        let key = diagnostics::input_key(&request, None).unwrap();
        request.max_total_paths = Some(4_000_000);
        assert_eq!(diagnostics::input_key(&request, None).unwrap(), key);
        let mut old = encoded;
        old.as_object_mut().unwrap().remove("max_total_paths");
        let legacy: Request = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(
            legacy.acceleration_settings().unwrap().max_total_paths,
            1_000_000
        );
        assert_eq!(serde_json::to_value(legacy).unwrap(), old);
        request.max_total_paths = Some(0);
        assert!(request.acceleration_settings().is_err());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    #[ignore = "manual native qualification: 256 Cu absorbers, 8 Å cluster, 6 Å paths, four legs"]
    fn native_256_site_large_catalogue_uses_auto_capacity() {
        let structure = rexafs::structure::BuiltinLibrary::get()
            .unwrap()
            .structure("cu")
            .unwrap();
        let configuration = build_preview(&structure, [4; 3]).unwrap();
        let mut request = request();
        request.problem.structures[0].configuration = configuration.clone();
        request.problem.datasets[0].exafs.absorbers = (0..256).collect();
        request.calculator.cluster_radius = 8.;
        request.calculator.path_radius = 6.;
        request.calculator.max_legs = 4;
        request.calculator.kmax = 20.;
        request.catalogue.radius = 6.;
        request.catalogue.max_legs = 4;
        request.max_total_paths = Some(memory::catalogue_limit(
            None,
            Some(memory::MemorySnapshot {
                total: 32 * 1024 * memory::MIB,
                available: 9 * 1024 * memory::MIB,
            }),
        ));
        let mut calculator = PreparedRefeffCalculator::new(
            request.calculator.clone(),
            vec![configuration.clone()],
            request.acceleration_settings().unwrap(),
        )
        .unwrap();
        let requests: Vec<_> = (0..256)
            .map(|absorber| CalculationRequest {
                structure: 0,
                configuration: &configuration,
                absorber,
                edge: Edge::K,
                k: &[3., 10., 16., 18.],
                options: None,
                paths: false,
            })
            .collect();
        let results = calculator.calculate_batch(&requests).unwrap();
        assert_eq!(results.len(), 256);
        assert!(
            results
                .iter()
                .all(|r| r.chi.len() == 4 && r.chi.iter().all(|v| v.is_finite()))
        );
        assert_eq!(calculator.stats().contexts, 256);
        assert!(calculator.stats().catalogue_paths > 1_000_000);
        assert!(calculator.stats().catalogue_paths <= request.max_total_paths.unwrap());
        eprintln!(
            "Prepared {} paths for {} absorbers; limit {}.",
            calculator.stats().catalogue_paths,
            calculator.stats().contexts,
            request.max_total_paths.unwrap()
        );
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    #[ignore = "manual native qualification: prepares electronic contexts for all 256 Cu sites"]
    fn native_256_site_cell_prepares_every_selected_absorber() {
        let structure = rexafs::structure::BuiltinLibrary::get()
            .unwrap()
            .structure("cu")
            .unwrap();
        let configuration = build_preview(&structure, [4; 3]).unwrap();
        let mut request = request();
        request.problem.structures[0].configuration = configuration.clone();
        request.problem.datasets[0].exafs.absorbers = (0..256).collect();
        // Qualify allocation and real electronic preparation with a short,
        // single-scattering calculation; this is not an experimental fit.
        request.calculator.cluster_radius = 4.;
        request.calculator.path_radius = 3.;
        request.calculator.max_legs = 2;
        request.calculator.kmax = 20.;
        let settings = request.acceleration_settings().unwrap();
        let mut calculator = PreparedRefeffCalculator::new(
            request.calculator.clone(),
            vec![configuration.clone()],
            settings,
        )
        .unwrap();
        for absorber in 0..256 {
            let result = calculator
                .calculate_request(CalculationRequest {
                    structure: 0,
                    configuration: &configuration,
                    absorber,
                    edge: Edge::K,
                    k: &[3., 10., 16., 18.],
                    options: None,
                    paths: false,
                })
                .unwrap();
            assert_eq!(result.chi.len(), 4);
            assert!(result.chi.iter().all(|v| v.is_finite()));
            assert!(result.chi.iter().any(|v| v.abs() > 1e-8));
            if absorber % 16 == 15 {
                eprintln!("prepared {} of 256 Cu sites", absorber + 1);
            }
        }
        assert_eq!(calculator.stats().contexts, 256);
    }
    #[test]
    fn atom_and_pair_rules_are_explicit_and_checked() {
        assert_eq!(atom_indices("0, 2 4", 5).unwrap(), vec![0, 2, 4]);
        for value in ["-1", "0 0", "5", "1.2"] {
            assert!(atom_indices(value, 5).is_err());
        }
        let pairs = pair_distances("Cu-O=1.5, Cu-Cu=2.0").unwrap();
        assert_eq!(pairs[0].elements, [8, 29]);
        assert_eq!(pairs[1].minimum, 2.);
        for value in ["Cu-O=NaN", "Cu-O=-1", "Un-O=2", "Cu-O=1,O-Cu=2"] {
            assert!(pair_distances(value).is_err());
        }
        let legacy: crate::project::ProjectFile = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.fit_mode, FitMode::Path);
    }
    #[test]
    fn empty_and_missing_recovery_directories_offer_the_same_next_action() {
        let dir = tempfile::tempdir().unwrap();
        let message = latest_recovery(dir.path()).unwrap_err();
        assert!(message.contains("open a checkpoint"));
        assert_eq!(
            latest_recovery(&dir.path().join("rmc")).unwrap_err(),
            message
        );
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn an_interrupted_initial_calculation_is_a_stop_without_a_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("checkpoint.json");
        let request = request();
        let mut calculator = PreparedRefeffCalculator::new(
            request.calculator.clone(),
            vec![request.problem.structures[0].configuration.clone()],
            request.acceleration_settings().unwrap(),
        )
        .unwrap();
        calculator.cancellation_token().cancel();
        let (_, commands) = mpsc::channel();
        let (events, rx) = mpsc::sync_channel(2);
        drive(
            request,
            None,
            &mut calculator,
            commands,
            events,
            &path,
            Action::Preview,
            &AtomicBool::new(true),
        )
        .unwrap();
        assert!(matches!(rx.recv().unwrap(), Event::Stopped));
        assert!(rx.try_recv().is_err());
        assert!(!path.exists());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn failed_initial_checkpoint_never_reports_a_saved_run() {
        let directory = tempfile::tempdir().unwrap();
        // A directory cannot be replaced by the staged checkpoint file.
        let path = directory.path().join("checkpoint.json");
        std::fs::create_dir(&path).unwrap();
        let (_control, events) = spawn(request(), None, path.clone(), Action::Preview);
        match events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Error(e) => assert!(e.contains("Could not save RMC checkpoint"), "{e}"),
            _ => panic!("The worker announced a result before the checkpoint was saved"),
        }
        assert!(path.is_dir());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn oversized_replacement_preserves_recovery_and_failed_stop_reports_error() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("checkpoint.json");
        let (control, events) = spawn(request(), None, path.clone(), Action::Preview);
        loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Paused(_) => break,
                Event::Error(e) => panic!("{e}"),
                _ => {}
            }
        }
        let mut replacement = load_run(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        replacement.status = "Replacement".into();
        let bytes = serde_json::to_vec(&replacement).unwrap().len() as u64;
        let error = write_checkpoint(&path, &replacement, bytes - 1, None).unwrap_err();
        assert!(error.to_string().contains(CHECKPOINT_SIZE_ERROR), "{error}");
        let cancel = AtomicBool::new(true);
        assert!(!save_run(&path, &replacement, Some(&cancel)).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
        assert_eq!(load_run(&path).unwrap().status, "Prepared");

        // Force the final rename to fail after preparation succeeded.
        let backup = directory.path().join("previous.json");
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();
        control.stop();
        match events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Error(e) => assert!(e.contains("Could not save RMC checkpoint"), "{e}"),
            _ => panic!("The worker announced a result after the final save failed"),
        }
        assert_eq!(load_run(&backup).unwrap().status, "Prepared");
    }

    #[cfg(feature = "refeff-runner")]
    fn prepared_run() -> Box<SavedRun> {
        let directory = tempfile::tempdir().unwrap();
        let mut request = request();
        request.structural = None;
        let (control, events) = spawn(
            request,
            None,
            directory.path().join("prepared.json"),
            Action::Preview,
        );
        let saved = match events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Paused(saved) => saved,
            Event::Error(e) => panic!("{e}"),
            _ => panic!("Expected an initial checkpoint"),
        };
        control.stop();
        for event in events {
            if let Event::Error(e) = event {
                panic!("{e}");
            }
        }
        saved
    }

    #[cfg(feature = "refeff-runner")]
    fn as_previous_refeff(saved: &SavedRun) -> SavedRun {
        // Isolate the version check by keeping the request, digest, numerical
        // states and random stream identical to a current checkpoint.
        let json = serde_json::to_string(saved).unwrap().replace(
            &format!("rexafs-prepared-refeff-{REFEFF_VERSION}-v1/"),
            "rexafs-prepared-refeff-0.4.0-v1/",
        );
        serde_json::from_str(&json).unwrap()
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn earlier_refeff_runs_can_be_exported_and_previewed_without_relabeling_history() {
        let directory = tempfile::tempdir().unwrap();
        let current = run_to_completion(request(), None, directory.path().join("run.json"));
        assert!(current.progress.completed > 0);
        assert!(!current.progress.history.is_empty());
        assert_eq!(current.refeff_version(), Some(REFEFF_VERSION));
        assert!(current.incompatible_refeff().is_none());
        let old = as_previous_refeff(&current);
        let folder = export(directory.path(), &old, None, None, None).unwrap();
        let path = folder.join("checkpoint.json");
        let original = std::fs::read(&path).unwrap();
        let loaded = load_run(&path).unwrap();
        assert_eq!(loaded.incompatible_refeff(), Some("0.4.0"));
        let mut project = Project {
            saved: Some(Box::new(loaded.clone())),
            ..Default::default()
        };
        project
            .use_spectrum_ranges(
                &spectrum(),
                &PipelineParams {
                    fft_kmin: Some(2.),
                    fft_dk: Some(1.),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(project.draft.calibration_range, [-15., 8.]);
        assert_eq!(project.draft.energy_refinement.bounds, [-15., 8.]);
        assert_eq!(
            project.saved.unwrap().request.problem,
            loaded.request.problem
        );
        let report = std::fs::read_to_string(folder.join("REPORT.md")).unwrap();
        assert!(report.contains("ReFEFF 0.4.0"));
        assert!(report.contains("original app build"));
        let (_refinement, updates) = diagnostics::spawn_refinement(
            Box::new(loaded.clone()),
            LocalRefinementSettings::default(),
        );
        let Err(error) = updates.recv_timeout(Duration::from_secs(60)).unwrap() else {
            panic!("An old run must not be refined using different potentials");
        };
        assert!(error.contains("ReFEFF 0.4.0"));
        let original_cache = loaded.request.cache_mib;
        let request = loaded.request_with_cache(Some(128));
        assert_eq!(loaded.request.cache_mib, original_cache);
        assert_eq!(loaded.request_with_cache(None).cache_mib, None);
        let mut calculator = PreparedRefeffCalculator::new(
            request.calculator.clone(),
            vec![request.problem.structures[0].configuration.clone()],
            request.acceleration_settings().unwrap(),
        )
        .unwrap();
        let Err(error) = search::Session::resume(loaded, &mut calculator) else {
            panic!("An older calculator identity must not resume");
        };
        assert!(error.to_string().contains("ReFEFF 0.4.0"));
        let new_path = directory.path().join("new.json");
        let (control, events) = spawn(request, None, new_path.clone(), Action::Preview);
        loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Paused(_) => break,
                Event::Error(e) => panic!("{e}"),
                _ => {}
            }
        }
        let preview = load_run(&new_path).unwrap();
        assert_eq!(preview.refeff_version(), Some(REFEFF_VERSION));
        assert_eq!(preview.request.cache_mib, Some(128));
        assert_eq!(preview.progress.completed, 0);
        assert!(preview.progress.history.is_empty());
        assert_eq!(preview.request.problem, old.request.problem);
        assert_eq!(preview.request.settings, old.request.settings);
        control.stop();
        for event in events {
            if let Event::Error(e) = event {
                panic!("{e}");
            }
        }
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn saved_site_indices_must_fit_both_structures_without_structural_sampling() {
        let saved = prepared_run();
        let mut data = serde_json::to_value(&saved).unwrap();
        for object in ["request", "checkpoint"] {
            data[object]["problem"]["datasets"][0]["exafs"]["absorbers"] = serde_json::json!([99]);
        }
        let malformed: SavedRun = serde_json::from_value(data).unwrap();
        assert!(
            malformed
                .validate()
                .unwrap_err()
                .contains("absorbing sites")
        );
        let mut request = saved.request.clone();
        request.problem.datasets[0].absorbers_by_structure = vec![vec![1]];
        assert_eq!(request.absorbers(), &[1]);
        validate_progress(&saved.progress, &request).unwrap();
        let mut progress = saved.progress.clone();
        Arc::make_mut(&mut progress.best).structures[0]
            .configuration
            .atoms
            .pop();
        assert!(validate_progress(&progress, &request).is_err());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn malformed_current_state_is_rejected_on_load() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("current.json");
        let saved = prepared_run();
        let mut original = serde_json::to_value(&saved).unwrap();
        // Fixed-energy runs omit the empty shift list when serialized.
        original["checkpoint"]["current"]["delta_e0"] = serde_json::json!([]);
        let wrong_score = if saved.progress.current_score == 0. {
            1.
        } else {
            0.
        };
        for (field, value, reason) in [
            (
                "/evaluation/score",
                serde_json::json!(wrong_score),
                "current score",
            ),
            ("/structures", serde_json::json!([]), "dimensions"),
            (
                "/structures/0/configuration/atoms",
                serde_json::json!([]),
                "dimensions",
            ),
            (
                "/structures/0/configuration/atoms/0/position/0",
                serde_json::json!(1.0e9),
                "Cartesian",
            ),
            (
                "/structures/0/configuration/atoms/1/atomic_number",
                serde_json::json!(29),
                "element order",
            ),
            (
                "/structures/0/movable_atoms",
                serde_json::json!([]),
                "movement rules",
            ),
            (
                "/evaluation/datasets/0/chi",
                serde_json::json!([]),
                "dimensions",
            ),
            ("/delta_e0", serde_json::json!([1.]), "Fixed-energy"),
        ] {
            let mut malformed = original.clone();
            *malformed["checkpoint"]["current"]
                .pointer_mut(field)
                .unwrap() = value;
            std::fs::write(&path, serde_json::to_vec(&malformed).unwrap()).unwrap();
            let Err(error) = load_run(&path) else {
                panic!("Loaded invalid current state at {field}");
            };
            assert!(error.contains(reason), "{field} gave {error}");
        }
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn range_residual_report_matches_the_exported_real_and_imaginary_curves() {
        let directory = tempfile::tempdir().unwrap();
        let saved = run_to_completion(request(), None, directory.path().join("run.json"));
        let exported = export(directory.path(), &saved, None, None, None).unwrap();
        let report = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
        let rows = csv::Reader::from_path(exported.join("fit-r.csv"))
            .unwrap()
            .deserialize::<[f64; 10]>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        // The synthetic request fits 1.2–3 Å. Read the two intervals directly
        // from the CSV columns, independently of the fitting transform.
        for lower in [1.2, 2.] {
            let mut error = 0.;
            let mut power = 0.;
            for row in rows.iter().filter(|row| (lower..3.).contains(&row[0])) {
                error += (row[7] - row[1]).powi(2) + (row[8] - row[2]).powi(2);
                power += row[1].powi(2) + row[2].powi(2);
            }
            assert!(report.contains(&format!("{lower:.2}–3.00 Å {:.4}%", 100. * error / power)));
        }
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn shell_export_is_optional_and_independent_of_structural_sampling() {
        let mut request = request();
        request.set_limit(1);
        request.structural = None;
        request.problem.structures[0].configuration.cell =
            Some([[14., 0., 0.], [0., 14., 0.], [0., 0., 14.]]);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("run.json");
        run_to_completion(request, None, path.clone());
        let saved = load_run(&path).unwrap();
        let shell = shell::analyze(&saved, 8, 7.1).unwrap();
        assert_eq!(shell.rows.len(), 3);
        assert_eq!(shell.rows[2].label, "Current");
        assert_eq!(shell.warnings.len(), 1);
        let plain = export(directory.path(), &saved, None, None, None).unwrap();
        let attached = export(directory.path(), &saved, None, None, Some(&shell)).unwrap();
        let report = std::fs::read_to_string(attached.join("REPORT.md")).unwrap();
        assert!(report.contains("0 ≤ r < 7.1 Å"));
        assert!(report.contains("O–Cu–O"));
        assert!(report.contains(&shell.warnings[0]));
        let plain_report = std::fs::read_to_string(plain.join("REPORT.md")).unwrap();
        for file in ["shell-summary.csv", "shell-angles.csv", "shell-method.json"] {
            assert!(attached.join(file).is_file());
            assert!(report.contains(&format!("({file})")));
            assert!(!plain.join(file).exists());
            assert!(!plain_report.contains(file));
        }
        let csv = std::fs::read_to_string(attached.join("shell-summary.csv")).unwrap();
        assert!(csv.contains("Current,29,8,1,7.1,1,"));
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn export_only_includes_calibration_for_the_saved_inputs() {
        let saved = prepared_run();
        let directory = tempfile::tempdir().unwrap();
        let (_control, estimates) = diagnostics::spawn_calibration(
            saved.request.clone(),
            CalibrationSettings {
                delta_e0: vec![-1., 0., 1.],
                s02_bounds: [0.5, 1.2],
            },
        );
        let mut preview = estimates
            .recv_timeout(Duration::from_secs(60))
            .unwrap()
            .unwrap();
        let path = export(directory.path(), &saved, None, Some(&preview), None).unwrap();
        assert!(path.join("calibration-preview.json").is_file());
        let mut refining = saved.request.clone();
        refining.settings.energy_refinement = Some(EnergyRefinement {
            bounds: [-1., 1.],
            ..Default::default()
        });
        assert!(preview.matches_request(&refining, false).unwrap());
        let mut other = saved.request.clone();
        other.source.fingerprint += 1;
        preview.input = diagnostics::input_key(&other, None).unwrap();
        let path = export(directory.path(), &saved, None, Some(&preview), None).unwrap();
        assert!(!path.join("calibration-preview.json").exists());
        let report = std::fs::read_to_string(path.join("REPORT.md")).unwrap();
        assert!(!report.contains("calibration-preview.json"));
        preview.applied_input = Some(diagnostics::input_key(&saved.request, None).unwrap());
        let path = export(directory.path(), &saved, None, Some(&preview), None).unwrap();
        assert!(path.join("calibration-preview.json").is_file());
        assert!(!preview.needs_refresh());
        preview.result.calculator = preview.result.calculator.replace(REFEFF_VERSION, "0.4.0");
        assert!(preview.needs_refresh());
        let path = export(directory.path(), &saved, None, Some(&preview), None).unwrap();
        assert!(!path.join("calibration-preview.json").exists());
        let old = as_previous_refeff(&saved);
        let path = export(directory.path(), &old, None, Some(&preview), None).unwrap();
        assert!(path.join("calibration-preview.json").is_file());
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn desktop_worker_prepares_pauses_resumes_and_cold_continues_exactly() {
        let request = request();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("recovery.json");
        let (control, events) = spawn(request.clone(), None, path.clone(), Action::Preview);
        let initial = match events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Paused(saved) => saved,
            Event::Error(e) => panic!("{e}"),
            _ => panic!("Preview must report the initial checkpoint and pause together"),
        };
        let prepared = load_run(&path).unwrap();
        assert_eq!(prepared.progress.completed, 0);
        assert!(prepared.gradient_report().is_none());
        assert_eq!(initial.progress.best, prepared.progress.best);
        control.resume(4);
        let saved = loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Finished(s) => break s,
                Event::Error(e) => panic!("{e}"),
                _ => {}
            }
        };
        assert_eq!(saved.progress.completed, 4);
        assert!(saved.progress.cache.reused_active + saved.progress.cache.exact > 0);
        drop(control);
        let mut continuation = saved.clone();
        assert!(Arc::ptr_eq(&saved.checkpoint, &continuation.checkpoint));
        let shape = serde_json::to_value(&saved.checkpoint).unwrap();
        assert!(shape["initial"].is_object());
        assert!(shape.get("evolution").is_none());
        continuation.request.settings.moves.steps = 8;
        continuation.validate().unwrap();
        let mut inconsistent = continuation.clone();
        inconsistent.progress.limit = 8;
        assert!(inconsistent.validate().unwrap_err().contains("limit"));
        let (control, events) = spawn(
            continuation.request,
            Some(saved),
            directory.path().join("continued.json"),
            Action::Optimize,
        );
        let continued = loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Restored(_, accept) => accept.send(()).unwrap(),
                Event::Finished(s) => break s,
                Event::Error(e) => panic!("{e}"),
                _ => {}
            }
        };
        drop(control);
        let mut calculator = PreparedRefeffCalculator::new(
            request.calculator.clone(),
            vec![request.problem.structures[0].configuration.clone()],
            request.acceleration_settings().unwrap(),
        )
        .unwrap();
        let mut uninterrupted =
            RmcSession::new(&request.problem, &request.settings, &mut calculator).unwrap();
        uninterrupted.run(&mut calculator).unwrap();
        assert_eq!(continued.progress.completed, 8);
        assert_eq!(continued.progress.best.as_ref(), uninterrupted.best());
        assert_eq!(continued.progress.history, uninterrupted.history());
        let loaded = load_run(&directory.path().join("continued.json")).unwrap();
        assert_eq!(loaded.progress.history, continued.progress.history);
        let mut project = crate::project::ProjectFile {
            fit_mode: FitMode::Rmc,
            ..Default::default()
        };
        project.rmc.saved = Some(continued);
        let restored: crate::project::ProjectFile =
            serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
        assert_eq!(restored.fit_mode, FitMode::Rmc);
        assert_eq!(
            restored.rmc.saved.as_ref().unwrap().progress.best.as_ref(),
            uninterrupted.best()
        );
        let exported = export(
            directory.path(),
            restored.rmc.saved.as_ref().unwrap(),
            None,
            None,
            None,
        )
        .unwrap();
        let trace = std::fs::read_to_string(exported.join("search-history.csv")).unwrap();
        assert!(trace.starts_with("attempt,current_score,best_score"));
        assert_eq!(trace.lines().count(), loaded.progress.history.len() + 1);
        for (row, step) in trace.lines().skip(1).zip(&loaded.progress.history) {
            let fields: Vec<_> = row.split(',').collect();
            assert_eq!(fields.len(), 6);
            assert_eq!(fields[0].parse::<usize>().unwrap(), step.step);
            assert_eq!(fields[1].parse::<f64>().unwrap(), step.score);
            assert_eq!(fields[2].parse::<f64>().unwrap(), step.best_score);
            assert_eq!(fields[3].parse::<f64>().ok(), step.trial_score);
        }
        let report = std::fs::read_to_string(exported.join("REPORT.md")).unwrap();
        assert!(report.contains("Too little history"));
        assert!(!report.contains("InsufficientHistory"));
        for (name, state) in [
            ("initial", uninterrupted.initial()),
            ("best", uninterrupted.best()),
            ("current", uninterrupted.current()),
        ] {
            let configuration = &state.structures[0].configuration;
            assert!(report.contains(&format!("({name}.extxyz)")));
            assert_eq!(
                std::fs::read_to_string(exported.join(format!("{name}.extxyz"))).unwrap(),
                configuration.to_extxyz().unwrap()
            );
            if name != "current" {
                assert_eq!(
                    std::fs::read_to_string(exported.join(format!("{name}.xyz"))).unwrap(),
                    configuration.to_xyz().unwrap()
                );
            }
        }
        assert!(!report.contains("refined.extxyz"));
        assert!(!exported.join("refined.extxyz").exists());
        let mut inconsistent = loaded.clone();
        inconsistent.progress.history[0].score += 1.;
        assert!(inconsistent.validate().unwrap_err().contains("history"));
        assert!(exported.join("best-configuration.json").is_file());
        assert!(exported.join("REPORT.md").is_file());
        assert!(exported.join("fit-r.csv").is_file());
        // Shape and provenance errors are rejected before display or resume.
        let good = restored.rmc.saved.as_ref().unwrap();
        let stopped_path = directory.path().join("cancelled-cold-resume.json");
        let mut pending = good.request.clone();
        pending.set_limit(good.progress.completed + 18);
        let (control, events) = spawn(
            pending,
            Some(good.clone()),
            stopped_path.clone(),
            Action::Preview,
        );
        control.stop();
        loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Stopped => break,
                Event::Restored(_, _) => {}
                Event::Error(error) => {
                    panic!("An explicit stop must not be a backend error: {error}")
                }
                _ => panic!("A cancelled restore must not publish a continuation"),
            }
        }
        assert_eq!(
            serde_json::to_value(load_run(&stopped_path).unwrap()).unwrap(),
            serde_json::to_value(good).unwrap(),
        );
        drop(control);
        let original = serde_json::to_value(uninterrupted.checkpoint()).unwrap();
        let local = uninterrupted
            .refine_best(
                &LocalRefinementSettings {
                    evaluations: 10,
                    ..Default::default()
                },
                &mut calculator,
            )
            .unwrap();
        assert_eq!(
            original,
            serde_json::to_value(uninterrupted.checkpoint()).unwrap()
        );
        let refined = export(directory.path(), good, Some(&local), None, None).unwrap();
        let report = std::fs::read_to_string(refined.join("REPORT.md")).unwrap();
        assert!(report.contains("(refined.extxyz)"));
        assert_eq!(
            std::fs::read_to_string(refined.join("refined.extxyz")).unwrap(),
            local.best.structures[0].configuration.to_extxyz().unwrap()
        );
        let csv = std::fs::read_to_string(refined.join("refined-fit-k.csv")).unwrap();
        let values: Vec<f64> = csv
            .lines()
            .skip(1)
            .map(|row| row.split(',').nth(3).unwrap().parse().unwrap())
            .collect();
        assert_eq!(values, local.best.evaluation.datasets[0].chi);
        let mut invalid_local = local.clone();
        invalid_local.calculator.push_str("-different");
        assert!(diagnostics::refinement_progress(good, &invalid_local).is_err());
        let mut project = Project {
            saved: Some(good.clone()),
            refinement: Some(Box::new(local.clone())),
            ..Default::default()
        };
        project.restore_results().unwrap();
        assert!(project.refinement.is_some());
        project.refinement = Some(Box::new(invalid_local.clone()));
        assert!(project.restore_results().is_err());
        assert!(project.refinement.is_none() && project.saved.is_some());
        project.saved = None;
        project.refinement = Some(Box::new(local.clone()));
        assert!(project.restore_results().is_err() && project.refinement.is_none());
        let target = tempfile::tempdir().unwrap();
        assert!(export(target.path(), good, Some(&invalid_local), None, None).is_err());
        assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
        let mut invalid_local = local;
        invalid_local.session_settings.moves.seed += 1;
        assert!(diagnostics::refinement_progress(good, &invalid_local).is_err());
        let mut invalid = (**good).clone();
        Arc::make_mut(&mut invalid.progress.best)
            .evaluation
            .datasets
            .clear();
        assert!(invalid.validate().is_err());
        let mut invalid = (**good).clone();
        invalid.request.problem.datasets[0].exafs.chi[0] += 1.;
        assert!(invalid.validate().is_err());
        let mut invalid = (**good).clone();
        invalid.request.settings.moves.step_size *= 2.;
        assert!(invalid.validate().is_err());
    }
    #[cfg(feature = "refeff-runner")]
    #[test]
    fn running_worker_emits_live_progress_and_saves_pause_and_stop() {
        let mut request = request();
        request.settings.moves.steps = 100_000;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("run-live/checkpoint.json");
        let (control, events) = spawn(request, None, path.clone(), Action::Optimize);
        let live_completed = loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Progress(p) if p.completed > 0 => break p.completed,
                Event::Error(e) => panic!("{e}"),
                Event::Finished(_) => panic!("Budget exhausted before live update"),
                _ => {}
            }
        };
        control.pause();
        loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Paused(_) => break,
                Event::Error(e) => panic!("{e}"),
                _ => {}
            }
        }
        let paused = load_run(&path).unwrap();
        assert!(paused.progress.completed >= live_completed);
        assert_eq!(paused.status, "Paused");
        assert_eq!(latest_recovery(directory.path()).unwrap(), path);
        control.stop();
        let stopped = loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Finished(s) => break s,
                Event::Error(e) => panic!("{e}"),
                _ => {}
            }
        };
        assert_eq!(stopped.status, "Stopped");
        assert_eq!(stopped.progress.history, paused.progress.history);
        assert_eq!(
            load_run(&path).unwrap().progress.completed,
            paused.progress.completed
        );
    }
}
