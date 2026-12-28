//! Select derivatives at the current anchor. The full spectrum and the
//! exact score always contain the whole active catalogue.
use super::*;

impl DerivativeSite {
    pub(super) fn important_paths(
        &self,
        calculator: &PreparedRefeffCalculator,
        config: &Configuration,
        movable: &[bool],
        weights: &[f64],
        grid: &CurveIndex,
    ) -> Result<Vec<bool>, RmcError> {
        // A nearby snapshot is insufficient. Warm runs and cold resumes must
        // rank the same paths even if the cache evicted a previous geometry.
        let snapshot = calculator.snapshots.get(&self.key).and_then(|entries| {
            entries
                .iter()
                .find(|s| s.k == grid.k && s.configuration.as_ref() == config)
        });
        let mut scores = Vec::new();
        for (i, path) in self.catalogue.paths().iter().enumerate() {
            if i.is_multiple_of(128) {
                ::refeff::core::execution::checkpoint()
                    .map_err(|e| RmcError::Calculator(e.to_string()))?;
            }
            let center = self.first_atom + path.absorber;
            if path.scatterers.len() < 2
                || !path.scatterers.iter().any(|v| {
                    v.atom != path.absorber
                        && (movable[center] || movable[self.first_atom + v.atom])
                })
            {
                continue;
            }
            let curve;
            let chi = if let Some(hit) = snapshot {
                let Some(active) = &hit.scattering.paths[i] else {
                    continue;
                };
                active
                    .chi
                    .as_deref()
                    .expect("exact paths have individual spectra")
            } else {
                let length = path.half_length(config)?;
                if length > self.catalogue.settings().radius {
                    continue;
                }
                curve = self
                    .context
                    .sample_catalogue_path(path, config, length, &grid.k, Some(grid))?
                    .0;
                &curve
            };
            // The phase 2qR_eff changes faster at higher theory wave number
            // q. Weight the observed-grid path signal by q as a proxy for
            // distance sensitivity. This does not measure angular sensitivity.
            let score = chi
                .iter()
                .zip(weights)
                .map(|(&v, &w)| (v * w).powi(2))
                .sum::<f64>();
            scores.push((i, score));
        }
        let mut keep = vec![true; self.catalogue.paths().len()];
        let total = scores.iter().map(|(_, s)| s).sum::<f64>();
        if total > 0. && total.is_finite() {
            scores.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            let mut sum = 0.;
            let mut threshold = 0.;
            for (i, score) in scores {
                if sum < 0.95 * total {
                    sum += score;
                    // Keep equivalent paths together despite roundoff.
                    threshold = score * (1. - 1e-8);
                } else if score < threshold {
                    keep[i] = false;
                }
            }
        }
        Ok(keep)
    }
}
