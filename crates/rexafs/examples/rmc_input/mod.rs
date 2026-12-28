//! Read the scientific inputs of a saved RMC request without resuming the job.
use rexafs::rmc::{
    AccelerationSettings, EnsembleProblem, RefeffOptions, ScatteringBasis, SessionSettings,
};
use serde_json::{from_value, Value};
use std::error::Error;

pub struct Request {
    pub problem: EnsembleProblem,
    pub settings: SessionSettings,
    pub calculator: RefeffOptions,
    pub acceleration: AccelerationSettings,
}

impl Request {
    pub fn parse(mut value: Value) -> Result<Self, Box<dyn Error>> {
        let fields = value.as_object_mut().ok_or("missing request")?;
        let mut take = |key: &str| fields.remove(key).unwrap_or_default();
        let problem: EnsembleProblem = from_value(take("problem"))?;
        let settings: SessionSettings = from_value(take("settings"))?;
        let calculator: RefeffOptions = from_value(take("calculator"))?;
        if settings.energy_refinement.is_some()
            || !take("evolution").is_null()
            || problem.datasets.iter().any(|d| {
                d.refeff
                    .as_ref()
                    .unwrap_or(&calculator)
                    .polarization
                    .is_some()
            })
        {
            return Err("expected fixed-energy, unpolarized RMC".into());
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
