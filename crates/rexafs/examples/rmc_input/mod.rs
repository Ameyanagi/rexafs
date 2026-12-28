//! Read the scientific inputs of a saved RMC request without resuming the job.
use rexafs::rmc::{
    AccelerationSettings, EnsembleProblem, GradientPaths, RefeffOptions, ScatteringBasis,
    SessionSettings,
};
use serde_json::{from_value, Value};
use std::error::Error;

/// Keep the saved radius and maximum leg count for scoring. Select
/// derivatives with `--single` (pairs), `--single-double` (default),
/// `--important-paths` (rank longer paths) or `--all-paths`.
pub fn gradient_args() -> (Option<GradientPaths>, Vec<String>) {
    let mut args = std::env::args().skip(1).peekable();
    let paths = [
        ("--single", GradientPaths::Single),
        ("--single-double", GradientPaths::SingleAndDouble),
        ("--important-paths", GradientPaths::Important),
        ("--all-paths", GradientPaths::All),
    ]
    .into_iter()
    .find_map(|(flag, mode)| args.next_if(|s| s == flag).map(|_| mode));
    (paths, args.collect())
}

pub struct Request {
    pub problem: EnsembleProblem,
    pub settings: SessionSettings,
    pub calculator: RefeffOptions,
    pub acceleration: AccelerationSettings,
}

impl Request {
    pub fn parse(mut value: Value, allow_energy_refinement: bool) -> Result<Self, Box<dyn Error>> {
        let fields = value.as_object_mut().ok_or("missing request")?;
        let mut take = |key: &str| fields.remove(key).unwrap_or_default();
        let problem: EnsembleProblem = from_value(take("problem"))?;
        let settings: SessionSettings = from_value(take("settings"))?;
        let calculator: RefeffOptions = from_value(take("calculator"))?;
        if settings.energy_refinement.is_some() && !allow_energy_refinement {
            return Err("this example requires a fixed ΔE₀. Choose Fixed in the desktop or use rmc_gradient for energy refinement".into());
        }
        if !take("evolution").is_null()
            || problem.datasets.iter().any(|d| {
                d.refeff
                    .as_ref()
                    .unwrap_or(&calculator)
                    .polarization
                    .is_some()
            })
        {
            return Err("expected unpolarized RMC without a population search".into());
        }
        // Desktop provenance and structural sampling do not enter a gradient fit.
        take("source");
        take("structural");
        let cache_mib: Option<usize> = from_value(take("cache_mib"))?;
        let mut acceleration: AccelerationSettings = from_value(value)?;
        if acceleration.basis != ScatteringBasis::Exact
            || acceleration.moments.is_some()
            || acceleration.adaptive.is_some()
        {
            return Err("expected exact prepared scattering".into());
        }
        if let Some(mib) = cache_mib {
            acceleration.cache_bytes = mib.checked_mul(1024 * 1024).ok_or("invalid cache size")?;
        }
        Ok(Self {
            problem,
            settings,
            calculator,
            acceleration,
        })
    }
}
