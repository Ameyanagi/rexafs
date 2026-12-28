use super::*;
use crate::xafs::fitting::{
    transform::{apply_kweight_transform, KweightTransform},
    FeffFitTransform,
};
use nalgebra::DVector;
use num_complex::Complex64;

/// Comparison of noise-scaled, k-weighted residuals. Fourier transforms use the
/// existing rexafs EXAFS conventions; these scores are numerical objectives,
/// not likelihoods with independent transformed observations. See `doc/rmc.md`.
///
/// R and Q interpolate onto a zero-origin grid in Å⁻¹. With `kstep=None`,
/// the unreleased implementation uses the mean interval of a uniform grid
/// to avoid cancellation at a nonzero origin. Irregular grids retain the
/// first measured interval unless the caller supplies an explicit spacing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub enum Objective {
    /// Mean squared residual on the measured k grid (default).
    #[default]
    K,
    /// Mean squared complex residual in the selected R interval, in Å.
    /// Transform kweight/kweights/fitspace are ignored: the dataset supplies kweight.
    R(FeffFitTransform),
    /// Mean squared real back-transformed residual in the selected q interval.
    /// Transform kweight/kweights/fitspace are ignored: the dataset supplies kweight.
    Q(FeffFitTransform),
    /// Mean squared complex, Gaussian-windowed Fourier residual on a k–R grid.
    Wavelet(WaveletSettings),
    /// Masked Morlet or Gaussian STFT map with direct/FFT evaluation. The dataset's
    /// noise scale and k weight apply once before this transform.
    LocalSpectrum(LocalSpectrumSettings),
}

pub(super) enum PreparedObjective {
    K,
    Fourier {
        settings: FeffFitTransform,
        grid: DVector<f64>,
        mapping: Vec<Option<(usize, f64)>>,
        q: bool,
    },
    Wavelet(Vec<Vec<Complex64>>),
    LocalSpectrum(LocalSpectrumTransform),
}

impl Objective {
    /// Score a finite model χ on this dataset's measured grid. Includes dataset
    /// weight, noise scaling and kweight exactly once. Does not calculate scattering.
    pub fn score(&self, dataset: &ExafsDataset, model: &[f64]) -> Result<f64, RmcError> {
        require(
            dataset.k.len() >= 2
                && dataset.k.len() == dataset.chi.len()
                && dataset.k.len() == dataset.sigma.len(),
            "invalid objective dataset arrays",
        )?;
        require(
            dataset.k.iter().all(|v| v.is_finite() && *v >= 0.)
                && dataset.k.windows(2).all(|w| w[1] > w[0])
                && dataset.chi.iter().all(|v| v.is_finite())
                && dataset.sigma.iter().all(|v| v.is_finite() && *v > 0.)
                && dataset.weight.is_finite()
                && dataset.weight > 0.
                && dataset.kweight <= 3,
            "invalid objective dataset values",
        )?;
        self.prepare(&dataset.k)?.score(dataset, model)
    }

    pub(super) fn prepare(&self, k: &[f64]) -> Result<PreparedObjective, RmcError> {
        match self {
            Self::K => Ok(PreparedObjective::K),
            Self::LocalSpectrum(settings) => Ok(PreparedObjective::LocalSpectrum(
                LocalSpectrumTransform::new(k, settings)?,
            )),
            Self::R(t) | Self::Q(t) => {
                crate::xafs::fitting::transform::validate_transform(t)
                    .map_err(|e| RmcError::Invalid(e.to_string()))?;
                // Measure roundoff in fractions of one sample. Subtracting
                // two nearby k values can move the end of a long grid just
                // below an integer index and shorten the Fourier taper.
                const GRID_TOLERANCE: f64 = 1e-9;
                let last = k[k.len() - 1];
                let step = t.kstep.unwrap_or_else(|| {
                    let mean = (last - k[0]) / (k.len() - 1) as f64;
                    if k.windows(2)
                        .all(|w| (w[1] - w[0] - mean).abs() <= GRID_TOLERANCE * mean)
                    {
                        mean
                    } else {
                        k[1] - k[0]
                    }
                });
                require(
                    [t.kmin, t.kmax, t.dk, t.rmin, t.rmax, t.dr, step]
                        .iter()
                        .all(|v| v.is_finite())
                        && t.dk2.is_none_or(|v| v.is_finite() && v >= 0.)
                        && t.dr2.is_none_or(|v| v.is_finite() && v >= 0.)
                        && t.dk >= 0.
                        && t.dr >= 0.
                        && step > 0.
                        && t.kmin >= k[0]
                        && t.kmax <= last
                        && t.rmin >= 0.
                        && t.rmax <= 10.
                        && t.rmax < std::f64::consts::PI / (2. * step)
                        && t.nfft <= 65536
                        && t.nfft.is_power_of_two(),
                    "invalid Fourier support, window, FFT size or sampling",
                )?;
                let extent = last / step;
                require(
                    extent.is_finite() && extent < (t.nfft / 2) as f64,
                    "Fourier grid exceeds nfft/2",
                )?;
                let count = (extent + GRID_TOLERANCE).floor() as usize + 1;
                require(
                    count >= 2 && count <= t.nfft / 2,
                    "Fourier k grid needs 2..=nfft/2 points; increase nfft or kstep",
                )?;
                let grid = DVector::from_iterator(count, (0..count).map(|i| i as f64 * step));
                let tolerance = GRID_TOLERANCE * step;
                let mapping = grid
                    .iter()
                    .map(|&x| {
                        if x < k[0] - tolerance || x > last + tolerance {
                            None
                        } else {
                            let x = x.clamp(k[0], last);
                            let h = k.partition_point(|&v| v < x).clamp(1, k.len() - 1);
                            Some((h - 1, (x - k[h - 1]) / (k[h] - k[h - 1])))
                        }
                    })
                    .collect();
                let mut settings = t.clone();
                settings.kstep = Some(step);
                // Validate that discrete masks really contain points before starting a run.
                apply_kweight_transform(&grid, &DVector::zeros(count), &settings, 0.)
                    .map_err(|e| RmcError::Invalid(e.to_string()))?;
                Ok(PreparedObjective::Fourier {
                    settings,
                    grid,
                    mapping,
                    q: matches!(self, Self::Q(_)),
                })
            }
            Self::Wavelet(w) => {
                require(
                    w.omega0.is_finite()
                        && w.omega0 > 0.
                        && !w.k_centers.is_empty()
                        && !w.r.is_empty()
                        && w.k_centers
                            .iter()
                            .all(|v| v.is_finite() && *v >= k[0] && *v <= k[k.len() - 1])
                        && w.k_centers.windows(2).all(|v| v[1] > v[0])
                        && w.r.iter().all(|v| v.is_finite() && *v > 0.)
                        && w.r.windows(2).all(|v| v[1] > v[0]),
                    "invalid wavelet grid or width",
                )?;
                require(
                    w.k_centers
                        .len()
                        .saturating_mul(w.r.len())
                        .saturating_mul(k.len())
                        <= 4_000_000,
                    "wavelet kernel exceeds four million coefficients",
                )?;
                let quadrature: Vec<_> = (0..k.len())
                    .map(|i| {
                        if i == 0 {
                            (k[1] - k[0]) / 2.
                        } else if i + 1 == k.len() {
                            (k[i] - k[i - 1]) / 2.
                        } else {
                            (k[i + 1] - k[i - 1]) / 2.
                        }
                    })
                    .collect();
                let mut kernels = Vec::new();
                for &center in &w.k_centers {
                    for &r in &w.r {
                        let width = w.omega0 / (2. * r);
                        let correction = (-0.5 * w.omega0 * w.omega0).exp();
                        let mut row: Vec<_> = k
                            .iter()
                            .zip(&quadrature)
                            .map(|(&x, &dk)| {
                                let t = x - center;
                                (Complex64::from_polar(1., 2. * r * t) - correction)
                                    * (-0.5 * (t / width).powi(2)).exp()
                                    * dk
                            })
                            .collect();
                        let norm = row.iter().map(|v| v.norm_sqr()).sum::<f64>().sqrt();
                        require(
                            norm.is_finite() && norm > 1e-100,
                            "degenerate wavelet kernel",
                        )?;
                        for v in &mut row {
                            *v /= norm;
                        }
                        kernels.push(row);
                    }
                }
                Ok(PreparedObjective::Wavelet(kernels))
            }
        }
    }
}

fn fourier_coefficients(
    settings: &FeffFitTransform,
    grid: &DVector<f64>,
    mapping: &[Option<(usize, f64)>],
    samples: &[f64],
) -> Result<KweightTransform, RmcError> {
    let values = DVector::from_iterator(
        mapping.len(),
        mapping
            .iter()
            .map(|m| m.map_or(0., |(i, t)| (1. - t) * samples[i] + t * samples[i + 1])),
    );
    apply_kweight_transform(grid, &values, settings, 0.)
        .map_err(|e| RmcError::Invalid(e.to_string()))
}

fn wavelet_coefficients<'a>(
    kernels: &'a [Vec<Complex64>],
    samples: &'a [f64],
) -> impl Iterator<Item = Complex64> + 'a {
    kernels.iter().map(move |row| {
        row.iter()
            .zip(samples)
            .map(|(v, r)| v * r)
            .sum::<Complex64>()
    })
}

impl PreparedObjective {
    #[cfg(feature = "refeff-runner")]
    pub(super) fn gradient_residual(
        &self,
        data: &ExafsDataset,
        full: &[f64],
    ) -> Result<Vec<f64>, RmcError> {
        let residual: Vec<_> = data.chi.iter().zip(full).map(|(y, m)| y - m).collect();
        self.gradient_projection(data, &residual)
    }

    /// Project unweighted χ(k) on the prepared dataset's measured grid into
    /// real coordinates for gradient calculations. The squared distance between
    /// projected spectra reproduces [`Self::score`] up to floating-point roundoff.
    /// Divide by the noise scale and apply the dataset's k weight before any
    /// interpolation. Each complex coefficient counts once in the mean, with
    /// separate real and imaginary coordinates. A local-spectrum mask weights
    /// both coordinates by the square root of the cell's share of total weight.
    pub(super) fn gradient_projection(
        &self,
        d: &ExafsDataset,
        chi: &[f64],
    ) -> Result<Vec<f64>, RmcError> {
        require(
            chi.len() == d.k.len() && chi.iter().all(|v| v.is_finite()),
            "invalid spectrum for gradient projection",
        )?;
        let weighted: Vec<_> = chi
            .iter()
            .zip(&d.sigma)
            .zip(&d.k)
            .map(|((&v, &s), &k)| v / s * k.powi(i32::from(d.kweight)))
            .collect();
        let (mut projection, total_weight) = match self {
            Self::K => (weighted, d.k.len() as f64),
            Self::Fourier {
                settings,
                grid,
                mapping,
                q,
            } => {
                let result = fourier_coefficients(settings, grid, mapping, &weighted)?;
                if *q {
                    require(!result.q_mask.is_empty(), "q fit range selects no points")?;
                    let values = result.q_mask.iter().map(|&i| result.chiq[i]).collect();
                    (values, result.q_mask.len() as f64)
                } else {
                    let r = result.r_space;
                    let values = r
                        .mask_indices
                        .iter()
                        .flat_map(|&i| [r.chir[i].re, r.chir[i].im])
                        .collect();
                    (values, r.mask_indices.len() as f64)
                }
            }
            Self::Wavelet(kernels) => {
                let values = wavelet_coefficients(kernels, &weighted)
                    .flat_map(|v| [v.re, v.im])
                    .collect();
                (values, kernels.len() as f64)
            }
            Self::LocalSpectrum(transform) => {
                let coefficients = transform.transform(&weighted)?;
                let mask = transform.mask();
                let total = if mask.is_empty() {
                    coefficients.len() as f64
                } else {
                    mask.iter().sum()
                };
                let values = coefficients
                    .into_iter()
                    .zip(mask.iter().copied().chain(std::iter::repeat(1.)))
                    .filter(|&(_, w)| w > 0.)
                    .map(|(v, w)| v * w.sqrt())
                    .flat_map(|v| [v.re, v.im])
                    .collect();
                (values, total)
            }
        };
        let scale = (d.weight / total_weight).sqrt();
        for value in &mut projection {
            *value *= scale;
        }
        require(
            projection.iter().all(|v| v.is_finite()),
            "gradient projection overflow. Check noise and weights",
        )?;
        Ok(projection)
    }

    pub(super) fn score(&self, d: &ExafsDataset, model: &[f64]) -> Result<f64, RmcError> {
        require(
            model.len() == d.k.len() && model.iter().all(|v| v.is_finite()),
            "calculator returned invalid spectrum",
        )?;
        let residual: Vec<_> = model
            .iter()
            .zip(&d.chi)
            .zip(&d.sigma)
            .zip(&d.k)
            .map(|(((&m, &y), &s), &k)| (m - y) / s * k.powi(i32::from(d.kweight)))
            .collect();
        let raw = match self {
            Self::K => residual.iter().map(|v| v * v).sum::<f64>() / residual.len() as f64,
            Self::LocalSpectrum(transform) => transform.score(&residual)?,
            Self::Wavelet(kernels) => {
                wavelet_coefficients(kernels, &residual)
                    .map(|v| v.norm_sqr())
                    .sum::<f64>()
                    / kernels.len() as f64
            }
            Self::Fourier {
                settings,
                grid,
                mapping,
                q,
            } => {
                let result = fourier_coefficients(settings, grid, mapping, &residual)?;
                if *q {
                    require(!result.q_mask.is_empty(), "q fit range selects no points")?;
                    result
                        .q_mask
                        .iter()
                        .map(|&i| result.chiq[i].powi(2))
                        .sum::<f64>()
                        / result.q_mask.len() as f64
                } else {
                    result
                        .r_space
                        .mask_indices
                        .iter()
                        .map(|&i| result.r_space.chir[i].norm_sqr())
                        .sum::<f64>()
                        / result.r_space.mask_indices.len() as f64
                }
            }
        };
        let score = d.weight * raw;
        require(
            score.is_finite(),
            "objective overflow; check noise and weights",
        )?;
        Ok(score)
    }
}

/// Transform an individual path with the same Fourier support/interpolation as
/// RMC objectives (since 0.2.10). Input χ is dimensionless and already includes
/// degeneracy; apply S₀² and absorber/mixture weights explicitly when comparing
/// components to an experimental fit. The measured k grid is in Å⁻¹ and may
/// start above zero; unmeasured support is padded with zero. The returned owned
/// complex R and real filtered-q arrays use the existing rexafs conventions.
/// kweight is 0..=3 and applied exactly once, with no noise scaling. Complex
/// contributions add linearly; their magnitudes do not. No scattering runs here.
pub fn transform_path_fourier(
    path: &PathContribution,
    k: &[f64],
    kweight: u8,
    settings: &FeffFitTransform,
) -> Result<crate::fitting::transform::KweightTransform, RmcError> {
    transform_spectrum_fourier(k, &path.chi, kweight, settings)
}

/// Transform experimental or calculated χ(k) on the RMC objective's grid
/// (since 0.2.10). Use this for result plots and exports so a measured k grid
/// starting above zero receives exactly the objective's interpolation and zero
/// padding before the shared native fitting transform.
///
/// Inputs are borrowed unchanged: k is increasing in Å⁻¹, χ is dimensionless,
/// kweight is an integer in 0..=3, and settings supply the same k/R windows,
/// FFT size and sampling as the objective. No preprocessing, scattering, noise
/// scaling, dataset weighting or normalization runs here. The weight is applied
/// once, before interpolation as in the objective. Returns owned weighted-k,
/// complex R and filtered-q arrays; R is Fourier
/// distance in Å, not a phase-corrected bond length. Invalid lengths, nonfinite
/// arrays, unsupported weights or invalid transform support return RmcError.
pub fn transform_spectrum_fourier(
    k: &[f64],
    chi: &[f64],
    kweight: u8,
    settings: &FeffFitTransform,
) -> Result<crate::fitting::transform::KweightTransform, RmcError> {
    require(
        k.len() >= 2
            && k.len() == chi.len()
            && kweight <= 3
            && k.iter().all(|v| v.is_finite() && *v >= 0.)
            && k.windows(2).all(|w| w[1] > w[0])
            && chi.iter().all(|v| v.is_finite()),
        "invalid Fourier arrays or kweight",
    )?;
    let PreparedObjective::Fourier {
        settings,
        grid,
        mapping,
        ..
    } = Objective::R(settings.clone()).prepare(k)?
    else {
        unreachable!()
    };
    let values = DVector::from_iterator(
        grid.len(),
        mapping.iter().map(|entry| {
            entry.map_or(0., |(i, t)| {
                chi[i] * k[i].powi(i32::from(kweight)) * (1. - t)
                    + chi[i + 1] * k[i + 1].powi(i32::from(kweight)) * t
            })
        }),
    );
    let mut output = apply_kweight_transform(&grid, &values, &settings, 0.)
        .map_err(|e| RmcError::Invalid(e.to_string()))?;
    output.kweight = f64::from(kweight);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dataset() -> ExafsDataset {
        // Offset, irregular samples require weighting before interpolation.
        let k: Vec<_> = (0..140)
            .map(|i| 0.73 + 0.08 * i as f64 + 0.013 * (i % 3) as f64)
            .collect();
        ExafsDataset {
            name: "projection".into(),
            absorbers: vec![0],
            edge: Edge::K,
            chi: k.iter().map(|x| 0.02 * (4.3 * x).sin()).collect(),
            sigma: k.iter().map(|x| 0.1 + 0.03 * x).collect(),
            k,
            weight: 2.7,
            kweight: 3,
            s02: 0.86,
            delta_e0: 0.,
        }
    }

    #[test]
    fn projected_distance_matches_weighted_objectives() -> Result<(), RmcError> {
        let d = dataset();
        let model: Vec<_> = d.k.iter().map(|x| 0.017 * (5.2 * x).cos()).collect();
        let window = FeffFitTransform {
            kmin: 2.,
            kmax: 11.,
            kstep: Some(0.05),
            dk: 1.,
            rmin: 1.5,
            rmax: 3.5,
            dr: 0.5,
            ..Default::default()
        };
        let wavelet = WaveletSettings {
            k_centers: vec![3., 6., 8.],
            r: vec![2., 2.5, 3.],
            omega0: 6.,
        };
        let masked = LocalSpectrumSettings {
            k_centers: vec![3., 6.],
            r: vec![1.5, 2.5, 3.],
            window: LocalSpectrumWindow::GaussianStft { width: 0.4 },
            mask: vec![0., 0.25, 2., 1., 0., 0.5],
            algorithm: LocalSpectrumAlgorithm::Direct,
        };
        for objective in [
            Objective::K,
            Objective::R(window.clone()),
            Objective::Q(window),
            Objective::LocalSpectrum(LocalSpectrumSettings::morlet(wavelet.clone())),
            Objective::LocalSpectrum(masked),
            Objective::Wavelet(wavelet),
        ] {
            let prepared = objective.prepare(&d.k)?;
            let observed = prepared.gradient_projection(&d, &d.chi)?;
            let predicted = prepared.gradient_projection(&d, &model)?;
            assert_eq!(observed.len(), predicted.len());
            let distance = predicted
                .iter()
                .zip(&observed)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>();
            let score = prepared.score(&d, &model)?;
            assert!(
                (distance - score).abs() < 1e-12 * score,
                "{objective:?} gave {distance} instead of {score}"
            );
            // Contributions from separate paths must add without an offset.
            let zero = prepared.gradient_projection(&d, &vec![0.; d.k.len()])?;
            assert!(zero.iter().all(|&v| v == 0.));
        }
        Ok(())
    }

    #[test]
    fn projection_rejects_invalid_spectra() -> Result<(), RmcError> {
        let d = dataset();
        let k = Objective::K.prepare(&d.k)?;
        assert!(k.gradient_projection(&d, &d.chi[1..]).is_err());
        let mut bad = d.chi.clone();
        bad[1] = f64::NAN;
        assert!(k.gradient_projection(&d, &bad).is_err());
        bad[1] = f64::MAX;
        assert!(k.gradient_projection(&d, &bad).is_err());
        Ok(())
    }
}
