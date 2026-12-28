//! Evaluate the FEFF scattering-path model on a requested k grid.
//!
//! [`path2chi`] returns the imaginary part of the complex path expression;
//! [`ff2chi`] sums enabled paths. Amplitudes include the file's reduction
//! factor, and total phase is `real_phc + pha_feff`. The energy correction uses
//! signed `q = sign(k² - e0·ETOK) sqrt(abs(k² - e0·ETOK))`; `e0` is a relative
//! shift in eV, not the absolute absorption-edge energy.
//!
//! # Implemented path equation
//!
//! To calculate the signal contributed by one path, the implementation uses
//! the following expression away from its numerical guards:
//!
//! ```text
//! q = sign(k² - α ΔE₀) sqrt(|k² - α ΔE₀|)
//! p = sqrt((p_re(q) + i/λ(q))² + i α E_i)
//! X = N S₀² F(q) / [q (R₀ + ΔR)²]
//!     · exp(-2 R₀ Im(p) - 2 p²(σ² - p² C₄/3)
//!           + i[2 q R₀ + φ(q) + 2 p(ΔR - 2 σ²/R₀ - 2 p² C₃/3)])
//! χ(k) = Im(X)
//! ```
//!
//! Here `α` is [`ETOK`] in Å⁻²/eV; `k`, shifted wave number `q`, and complex
//! momentum `p` use Å⁻¹. `p_re` and mean free path `λ` (Å) come from the file.
//! `R₀` is the reference half-path length in Å, `N` the dimensionless
//! degeneracy, and `S₀²` the dimensionless amplitude correction. `ΔE₀` and
//! `E_i` are real and imaginary energy corrections in eV. `ΔR` uses Å;
//! the distance cumulants `σ²`, `C₃`, and `C₄` use Å², Å³, and Å⁴.
//! `F = mag_feff · red_fact` is the reduced amplitude in Å, while
//! `φ = real_phc + pha_feff` is the total phase in radians; `i² = -1` and
//! the complex square root uses its principal branch. Consequently the
//! exponent and χ are dimensionless. The first exponential term describes
//! propagation loss, the cumulants describe disorder, and the phase controls
//! the oscillations. Larger positive σ² generally suppresses high-k signal.
//! `N` and `S₀²` enter only through their product and cannot be inferred
//! independently from that product alone.
//!
//! This is a truncated cumulant/reference-path model: large distance changes
//! or strongly non-Gaussian disorder need additional physical justification.
//! Varying these parameters does not rerun the underlying scattering calculation.
//! The equation is traced directly to `calc_path_chi`; the published
//! multiple-scattering theory is described by Rehr and Albers, cited below.
//!
//! FEFF columns are interpolated with a not-a-knot cubic spline (linear for
//! at most three samples). Outside tabulated k, the end polynomial pieces are
//! extrapolated. Prefer grids inside the available FEFF range. During a fit,
//! rexafs prepares each enabled path's spline coefficients once. Each trial
//! evaluates the four columns at the wave numbers set by its current energy shift.
//! Small-denominator guards regularize near-zero q, mean free path, and distance.
//! The first returned χ sample is replaced by `2·sample[1] - sample[2]`
//! for every input grid. This is an implementation convention, not an extra
//! physical scattering term. See [`super::types::FeffPathModel`] for parameter
//! units and [Rehr and Albers (2000)](https://doi.org/10.1103/RevModPhys.72.621)
//! for the multiple-scattering basis of EXAFS modeling.

use std::collections::BTreeMap;
use std::path::Path;

use nalgebra::DVector;
use num_complex::Complex64;

use crate::xafs::spline;
use crate::xafs::xafsutils::constants::ETOK;

use super::errors::FittingError;
use super::feffdat::parse_feff_path_file;
use super::types::{FeffFlavor, FeffPathModel, FitVariables};
use super::variables::resolve_path_param;

const SMALL_ENERGY: f64 = 1.0e-6;

#[derive(Debug, Clone)]
/// Owned total and individual path spectra, without k-weighting or windows.
pub struct FF2ChiOutput {
    /// Sum of enabled paths, dimensionless on the supplied k grid.
    pub chi: DVector<f64>,
    /// Path labels and dimensionless contributions, in enabled input order.
    pub path_chi: Vec<(String, DVector<f64>)>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PathParams {
    degen: f64,
    s02: f64,
    e0: f64,
    ei: f64,
    deltar: f64,
    sigma2: f64,
    third: f64,
    fourth: f64,
}

/// Read a path and initialize corrections to their documented defaults.
/// See [`super::feffpath`] for supported file flavors and failure conditions.
pub fn feffpath<P: AsRef<Path>>(
    path: P,
    flavor: FeffFlavor,
) -> Result<FeffPathModel, FittingError> {
    let parsed = parse_feff_path_file(path.as_ref(), flavor)?;
    let label = path
        .as_ref()
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "path".to_string());
    Ok(FeffPathModel::from_feffdat(label, parsed))
}

/// Evaluate one path on a finite k grid in Å⁻¹, returning owned dimensionless χ.
/// Requires at least three samples; see the module documentation for conventions.
pub fn path2chi(
    path: &FeffPathModel,
    vars: &FitVariables,
    k: &DVector<f64>,
) -> Result<DVector<f64>, FittingError> {
    let globals = vars.resolve_values()?;
    let params = resolve_params(path, &globals)?;
    validate_grid(k)?;
    PathSplines::new(path)?.calc_path_chi(&params, k)
}

/// Sum enabled paths on the supplied k grid and retain each contribution.
/// Returns an error if no path is enabled or an expression/path cannot be evaluated.
pub fn ff2chi(
    paths: &[FeffPathModel],
    vars: &FitVariables,
    k: &DVector<f64>,
) -> Result<FF2ChiOutput, FittingError> {
    validate_grid(k)?;
    PreparedPaths::new(paths)?.evaluate(paths, vars, k, true)
}

fn validate_grid(k: &DVector<f64>) -> Result<(), FittingError> {
    if k.len() < 3 {
        return Err(FittingError::InvalidDataset {
            reason: "k grid must contain at least 3 points".to_string(),
        });
    }
    if let Some(index) = k.iter().position(|kv| !kv.is_finite()) {
        return Err(FittingError::InvalidDataset {
            reason: format!("k grid contains non-finite value at index {index}"),
        });
    }

    Ok(())
}

/// Spline tables in enabled path order, scoped to one immutable input model.
pub(super) struct PreparedPaths(Vec<PathSplines>);

impl PreparedPaths {
    pub(super) fn new(paths: &[FeffPathModel]) -> Result<Self, FittingError> {
        let tables = paths
            .iter()
            .filter(|p| p.use_path)
            .map(PathSplines::new)
            .collect::<Result<Vec<_>, _>>()?;
        if tables.is_empty() {
            return Err(FittingError::EmptyPaths);
        }
        Ok(Self(tables))
    }

    /// The solver only retains labeled contributions for the reported solution.
    pub(super) fn evaluate(
        &self,
        paths: &[FeffPathModel],
        vars: &FitVariables,
        k: &DVector<f64>,
        retain_paths: bool,
    ) -> Result<FF2ChiOutput, FittingError> {
        let globals = vars.resolve_values()?;
        let mut total = DVector::zeros(k.len());
        let mut path_chi = Vec::new();
        for (path, table) in paths.iter().filter(|p| p.use_path).zip(&self.0) {
            let params = resolve_params(path, &globals)?;
            let chi = table.calc_path_chi(&params, k)?;
            total += &chi;
            if retain_paths {
                path_chi.push((path.label.clone(), chi));
            }
        }
        Ok(FF2ChiOutput {
            chi: total,
            path_chi,
        })
    }
}

struct PathSplines {
    reff: f64,
    degree: usize,
    knots: Vec<f64>,
    coefficients: [Vec<f64>; 4],
}

impl PathSplines {
    fn new(path: &FeffPathModel) -> Result<Self, FittingError> {
        let feff = &path.feff;
        if feff.reff < 0.05 {
            return Err(FittingError::InvalidFeffData {
                reason: format!("path '{}' has invalid reff {}", path.label, feff.reff),
            });
        }
        let degree = if feff.k.len() > 3 { 3 } else { 1 };
        let interpolate = |name: &str, column: &DVector<f64>| {
            spline::interpolate(feff.k.as_slice(), column.as_slice(), degree).map_err(|reason| {
                FittingError::InvalidFeffData {
                    reason: format!("path '{}' column {name}: {reason}", path.label),
                }
            })
        };
        let (knots, pha) = interpolate("pha", &feff.pha)?;
        Ok(Self {
            reff: feff.reff,
            degree,
            knots,
            coefficients: [
                pha,
                interpolate("amp", &feff.amp)?.1,
                interpolate("rep", &feff.rep)?.1,
                interpolate("lam", &feff.lam)?.1,
            ],
        })
    }

    fn calc_path_chi(
        &self,
        params: &PathParams,
        k: &DVector<f64>,
    ) -> Result<DVector<f64>, FittingError> {
        let reff = self.reff;
        let mut chi = DVector::zeros(k.len());
        for (i, &kv) in k.iter().enumerate() {
            let mut energy = kv * kv - params.e0 * ETOK;
            // Preserve sign when clamping near zero so q continuity matches FEFF/Larch behavior.
            let sign = if energy < 0.0 { -1.0 } else { 1.0 };
            if energy.abs() < 1.5 * SMALL_ENERGY {
                energy = sign * SMALL_ENERGY;
            }
            let q = energy.signum() * energy.abs().sqrt();
            if !q.is_finite() {
                return Err(FittingError::InvalidDataset {
                    reason: format!(
                        "interpolation target grid contains non-finite value at index {i}"
                    ),
                });
            }
            // The four FEFF columns share a k grid, so the same basis weights
            // interpolate all four at the current shifted wave number.
            let (start, weights) = spline::basis(&self.knots, self.degree, q, false);
            let [pha, amp, rep, lam] = self.coefficients.each_ref().map(|column| {
                weights[..=self.degree]
                    .iter()
                    .zip(&column[start..])
                    .map(|(w, c)| w * c)
                    .sum::<f64>()
            });
            // Avoid blow-ups when spline interpolation makes lambda very small.
            let denom_lam = if lam.abs() < SMALL_ENERGY {
                SMALL_ENERGY.copysign(lam)
            } else {
                lam
            };
            let pp = Complex64::new(rep, 1.0 / denom_lam).powi(2)
                + Complex64::new(0.0, params.ei * ETOK);
            let p = pp.sqrt();

            let sigma_term = params.sigma2 - pp * (params.fourth / 3.0);
            let delta_term =
                params.deltar - 2.0 * params.sigma2 / reff - 2.0 * pp * params.third / 3.0;
            let phase_inner = Complex64::new(2.0 * q * reff + pha, 0.0) + 2.0 * p * delta_term;

            let exponent = Complex64::new(-2.0 * reff * p.im, 0.0) - 2.0 * pp * sigma_term
                + Complex64::new(0.0, 1.0) * phase_inner;

            let denom_q = if q.abs() < SMALL_ENERGY {
                SMALL_ENERGY.copysign(q)
            } else {
                q
            };
            let denom_r = (reff + params.deltar).powi(2).max(SMALL_ENERGY);

            let scale = params.degen * params.s02 * amp / (denom_q * denom_r);
            chi[i] = scale * exponent.exp().im;
        }

        chi[0] = 2.0 * chi[1] - chi[2];
        Ok(chi)
    }
}

pub(crate) fn resolve_params(
    path: &FeffPathModel,
    globals: &BTreeMap<String, f64>,
) -> Result<PathParams, FittingError> {
    let mut locals = BTreeMap::new();
    locals.insert("reff".to_string(), path.feff.reff);
    locals.insert("degen".to_string(), path.feff.degen);

    Ok(PathParams {
        degen: resolve_path_param(&path.degen, path.feff.degen, globals, &locals)?,
        s02: resolve_path_param(&path.s02, 1.0, globals, &locals)?,
        e0: resolve_path_param(&path.e0, 0.0, globals, &locals)?,
        ei: resolve_path_param(&path.ei, 0.0, globals, &locals)?,
        deltar: resolve_path_param(&path.deltar, 0.0, globals, &locals)?,
        sigma2: resolve_path_param(&path.sigma2, 0.0, globals, &locals)?,
        third: resolve_path_param(&path.third, 0.0, globals, &locals)?,
        fourth: resolve_path_param(&path.fourth, 0.0, globals, &locals)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xafs::fitting::types::{FeffFlavor, PathParamSpec};
    use crate::xafs::tests::{PARAM_LOADTXT, TOP_DIR};
    use approx::assert_abs_diff_eq;
    use data_reader::reader::load_txt_f64;

    #[test]
    fn test_path2chi_returns_finite_values() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let mut path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        path.s02 = PathParamSpec::Expression("amp".to_string());
        path.e0 = PathParamSpec::Expression("de0".to_string());
        path.sigma2 = PathParamSpec::Expression("sig2".to_string());

        let mut vars = FitVariables::new();
        vars.insert("amp", super::super::types::FitVariable::new(0.95, true));
        vars.insert("de0", super::super::types::FitVariable::new(1.5, true));
        vars.insert("sig2", super::super::types::FitVariable::new(0.003, true));

        let k = DVector::from_iterator(240, (0..240).map(|i| 0.05 * (i as f64 + 1.0)));
        let chi = path2chi(&path, &vars, &k).unwrap();

        assert_eq!(chi.len(), k.len());
        assert!(chi.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn degen_defaults_to_feff_and_is_a_path_local_in_expressions() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        let feff_degen = path.feff.degen;
        assert!(feff_degen > 0.0);
        let globals = BTreeMap::new();
        let params = resolve_params(&path, &globals).unwrap();
        assert_abs_diff_eq!(params.degen, feff_degen, epsilon = 1e-12);

        let halved = path
            .clone()
            .set_degen(PathParamSpec::Expression("degen / 2".into()));
        let params = resolve_params(&halved, &globals).unwrap();
        assert_abs_diff_eq!(params.degen, feff_degen / 2.0, epsilon = 1e-12);

        let fixed = path.set_degen(PathParamSpec::Value(1.0));
        let params = resolve_params(&fixed, &globals).unwrap();
        assert_abs_diff_eq!(params.degen, 1.0, epsilon = 1e-12);
    }

    #[test]
    fn test_path2chi_rejects_non_finite_k_grid() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        let vars = FitVariables::new();

        let mut k = DVector::from_iterator(240, (0..240).map(|i| 0.05 * (i as f64 + 1.0)));
        k[10] = f64::NAN;

        let err = path2chi(&path, &vars, &k).unwrap_err();
        assert!(matches!(err, FittingError::InvalidDataset { .. }));
    }

    #[test]
    fn test_ff2chi_combines_multiple_paths() {
        let pathfile1 = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let pathfile2 = format!("{TOP_DIR}/tests/testfiles/feff0002.dat");

        let path1 = feffpath(pathfile1, FeffFlavor::Feff85L).unwrap();
        let path2 = feffpath(pathfile2, FeffFlavor::Feff85L).unwrap();

        let vars = FitVariables::new();
        let k = DVector::from_iterator(200, (0..200).map(|i| 0.05 * (i as f64 + 1.0)));

        let out = ff2chi(&[path1, path2], &vars, &k).unwrap();
        assert_eq!(out.chi.len(), k.len());
        assert_eq!(out.path_chi.len(), 2);
    }

    #[test]
    fn test_path2chi_matches_larch_reference_within_tolerance() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let reference_path = format!("{TOP_DIR}/tests/testfiles/feff_path_chi_larch_ref.txt");

        let mut path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        path.s02 = PathParamSpec::Expression("amp".to_string());
        path.e0 = PathParamSpec::Expression("de0".to_string());
        path.sigma2 = PathParamSpec::Expression("sig2".to_string());
        path.deltar = PathParamSpec::Expression("dr".to_string());

        let mut vars = FitVariables::new();
        vars.insert("amp", super::super::types::FitVariable::new(0.92, false));
        vars.insert("de0", super::super::types::FitVariable::new(1.4, false));
        vars.insert("sig2", super::super::types::FitVariable::new(0.0031, false));
        vars.insert("dr", super::super::types::FitVariable::new(0.011, false));

        let reference = load_txt_f64(&reference_path, &PARAM_LOADTXT).unwrap();
        let k = DVector::from_vec(reference.get_col(0));
        let chi_expected = reference.get_col(1);
        let chi = path2chi(&path, &vars, &k).unwrap();

        for ((kv, actual), expected) in k.iter().zip(chi.iter()).zip(chi_expected.iter()) {
            if *kv < 2.0 {
                continue;
            }
            assert_abs_diff_eq!(actual, expected, epsilon = 3.0e-3);
        }
    }

    #[test]
    fn test_ff2chi_matches_larch_reference_within_tolerance() {
        let pathfile1 = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let pathfile2 = format!("{TOP_DIR}/tests/testfiles/feff0002.dat");
        let reference_path = format!("{TOP_DIR}/tests/testfiles/feff_ff2chi_larch_ref.txt");

        let mut path1 = feffpath(pathfile1, FeffFlavor::Feff85L).unwrap();
        path1.s02 = PathParamSpec::Expression("amp".to_string());
        path1.e0 = PathParamSpec::Expression("de0".to_string());
        path1.sigma2 = PathParamSpec::Expression("sig2".to_string());
        path1.deltar = PathParamSpec::Expression("dr".to_string());

        let mut path2 = feffpath(pathfile2, FeffFlavor::Feff85L).unwrap();
        path2.s02 = PathParamSpec::Expression("amp2".to_string());
        path2.e0 = PathParamSpec::Expression("de0".to_string());
        path2.sigma2 = PathParamSpec::Expression("sig2".to_string());
        path2.deltar = PathParamSpec::Expression("dr2".to_string());

        let mut vars = FitVariables::new();
        vars.insert("amp", super::super::types::FitVariable::new(0.92, false));
        vars.insert("de0", super::super::types::FitVariable::new(1.4, false));
        vars.insert("sig2", super::super::types::FitVariable::new(0.0031, false));
        vars.insert("dr", super::super::types::FitVariable::new(0.011, false));
        vars.insert("amp2", super::super::types::FitVariable::new(0.35, false));
        vars.insert("dr2", super::super::types::FitVariable::new(0.0025, false));

        let reference = load_txt_f64(&reference_path, &PARAM_LOADTXT).unwrap();
        let k = DVector::from_vec(reference.get_col(0));
        let chi_expected = reference.get_col(1);

        let out = ff2chi(&[path1, path2], &vars, &k).unwrap();
        for ((kv, actual), expected) in k.iter().zip(out.chi.iter()).zip(chi_expected.iter()) {
            if *kv < 2.0 {
                continue;
            }
            assert_abs_diff_eq!(actual, expected, epsilon = 4.0e-3);
        }
    }

    #[test]
    fn path_interpolation_rejects_non_finite_shifted_wave_numbers() {
        let path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap();
        let k = DVector::from_vec(vec![0.0, 1.0, f64::MAX]);
        let err = path2chi(&path, &FitVariables::new(), &k).unwrap_err();
        assert!(matches!(err, FittingError::InvalidDataset { .. }));
    }

    #[test]
    fn path_interpolation_rejects_non_finite_source_grid() {
        let mut path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap();
        path.feff.k[1] = f64::INFINITY;
        assert!(matches!(
            PathSplines::new(&path),
            Err(FittingError::InvalidFeffData { .. })
        ));
    }

    /// Larch `_calc_chi` evaluated directly (no spline) from pre-interpolated FEFF arrays.
    #[allow(clippy::too_many_arguments)]
    fn larch_cchi(
        reff: f64,
        degen: f64,
        s02: f64,
        e0: f64,
        ei: f64,
        deltar: f64,
        sigma2: f64,
        third: f64,
        fourth: f64,
        k: f64,
        pha: f64,
        amp: f64,
        rep: f64,
        lam: f64,
    ) -> Complex64 {
        let en = k * k - e0 * ETOK;
        let q = en.signum() * en.abs().sqrt();
        let pp = Complex64::new(rep, 1.0 / lam).powi(2) + Complex64::new(0.0, ei * ETOK);
        let p = pp.sqrt();
        let exponent = Complex64::new(-2.0 * reff * p.im, 0.0)
            - 2.0 * pp * (sigma2 - pp * fourth / 3.0)
            + Complex64::new(0.0, 1.0)
                * (Complex64::new(2.0 * q * reff + pha, 0.0)
                    + 2.0 * p * (deltar - 2.0 * sigma2 / reff - 2.0 * pp * third / 3.0));
        degen * s02 * amp * exponent.exp() / (q * (reff + deltar).powi(2))
    }

    #[test]
    fn test_cumulants_and_ei_follow_larch_formula() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        // Evaluate on the FEFF k grid so the spline interpolation is the identity and the
        // Larch formula can be evaluated point-wise from the tabulated arrays.
        let k = path.feff.k.clone();
        let base = PathParams {
            degen: 12.0,
            s02: 0.9,
            e0: 0.0,
            ei: 0.0,
            deltar: 0.01,
            sigma2: 0.004,
            third: 0.0,
            fourth: 0.0,
        };
        let splines = PathSplines::new(&path).unwrap();
        let chi_base = splines.calc_path_chi(&base, &k).unwrap();

        for (label, params) in [
            (
                "third",
                PathParams {
                    third: 2.0e-4,
                    ..base
                },
            ),
            (
                "fourth",
                PathParams {
                    fourth: 5.0e-5,
                    ..base
                },
            ),
            ("ei", PathParams { ei: 1.5, ..base }),
        ] {
            let chi = splines.calc_path_chi(&params, &k).unwrap();
            let mut max_change = 0.0_f64;
            let mut max_err = 0.0_f64;
            for i in 1..k.len() {
                if k[i] < 3.0 {
                    continue;
                }
                let expected = larch_cchi(
                    path.feff.reff,
                    params.degen,
                    params.s02,
                    params.e0,
                    params.ei,
                    params.deltar,
                    params.sigma2,
                    params.third,
                    params.fourth,
                    k[i],
                    path.feff.pha[i],
                    path.feff.amp[i],
                    path.feff.rep[i],
                    path.feff.lam[i],
                )
                .im;
                max_err = max_err.max((chi[i] - expected).abs());
                max_change = max_change.max((chi[i] - chi_base[i]).abs());
            }
            assert!(
                max_err < 1.0e-6,
                "{label}: max deviation from Larch formula {max_err}"
            );
            assert!(
                max_change > 1.0e-3,
                "{label}: parameter had no effect on chi(k)"
            );
        }
    }
}
