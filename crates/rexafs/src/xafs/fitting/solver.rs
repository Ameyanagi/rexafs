use std::collections::BTreeSet;
#[cfg(feature = "trust-region")]
use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "trust-region")]
use apex_solver::core::problem::Problem as ApexProblem;
#[cfg(feature = "trust-region")]
use apex_solver::factors::Factor as ApexFactor;
#[cfg(feature = "trust-region")]
use apex_solver::linalg::{JacobianMode as ApexJacobianMode, LinearSolverType};
#[cfg(feature = "trust-region")]
use apex_solver::optimizer::dog_leg::{DogLeg, DogLegConfig};
#[cfg(feature = "trust-region")]
use apex_solver::optimizer::OptimizationStatus;
#[cfg(feature = "trust-region")]
use apex_solver::ManifoldType;
use levenberg_marquardt::{LeastSquaresProblem, LevenbergMarquardt};
use nalgebra::{DMatrix, DVector, Dyn, Owned};
#[cfg(feature = "trust-region")]
use nalgebra_apex::DVector as ApexDVector;
use rayon::prelude::*;

use super::errors::FittingError;
use super::path_model::PreparedPaths;
use super::transform::{
    apply_dataset_transform, apply_kweight_transform, compute_n_idp, epsilon_r_for_kweight,
    forward_fft, larch_chiq, r_window, residual_for_dataset, resolve_epsilon_ks, DatasetTransform,
};
#[cfg(feature = "trust-region")]
use super::types::FeffFitJacobianMode;
use super::types::{
    DatasetResult, FeffBatchExecutionStrategy, FeffBatchOptions, FeffFitDataset, FeffFitOptions,
    FeffFitResult, FeffFitSolverMethod, FitSolverReport, FitSpace, FitVariables, KweightResult,
    PathContribution, PathParamSpec,
};
use super::variables::try_extract_symbols;

fn feffit(
    dataset: &FeffFitDataset,
    variables: &FitVariables,
    options: &FeffFitOptions,
) -> Result<FeffFitResult, FittingError> {
    feffit_joint_with_options(std::slice::from_ref(dataset), variables, options)
}

fn matrix_to_nested(matrix: &DMatrix<f64>) -> Vec<Vec<f64>> {
    let nrows = matrix.nrows();
    let ncols = matrix.ncols();
    (0..nrows)
        .map(|r| (0..ncols).map(|c| matrix[(r, c)]).collect::<Vec<_>>())
        .collect::<Vec<_>>()
}

/// Fit prepared datasets jointly with shared named parameters and default solver options.
/// Inputs are borrowed and remain unchanged; see [`super::feffit_joint`] for the public workflow.
pub fn feffit_joint(
    datasets: &[FeffFitDataset],
    variables: &FitVariables,
) -> Result<FeffFitResult, FittingError> {
    feffit_joint_with_options(datasets, variables, &FeffFitOptions::default())
}

/// Minimize concatenated residuals using explicit solver settings.
/// Missing noise values use 1.0; no preprocessing or noise estimation runs here.
/// Invalid datasets, transforms, expressions, or unavailable solvers return errors.
/// Inspect the returned solver report even after an Ok result.
pub fn feffit_joint_with_options(
    datasets: &[FeffFitDataset],
    variables: &FitVariables,
    options: &FeffFitOptions,
) -> Result<FeffFitResult, FittingError> {
    if datasets.is_empty() {
        return Err(FittingError::InvalidDataset {
            reason: "fit requires at least one dataset".to_string(),
        });
    }
    for dataset in datasets {
        validate_dataset(dataset)?;
    }

    let varying_names = variables.varying_names();
    if varying_names.is_empty() {
        return Err(FittingError::NoVaryingVariables);
    }

    let mut initial = variables.clone();
    if options.solver_method == FeffFitSolverMethod::TrustRegionDogLeg {
        // Apex 1.7 rejects registered bounds. Keep physical limits in rexafs
        // for the initial cost, every factor evaluation and the returned fit.
        for name in &varying_names {
            let variable = initial
                .vars
                .get_mut(name)
                .expect("varying name from variables");
            let lower = variable.min.unwrap_or(f64::NEG_INFINITY);
            let upper = variable.max.unwrap_or(f64::INFINITY);
            if lower.is_nan()
                || upper.is_nan()
                || lower > upper
                || lower == f64::INFINITY
                || upper == f64::NEG_INFINITY
            {
                return Err(FittingError::InvalidDataset {
                    reason: format!("invalid bounds for variable '{name}': [{lower}, {upper}] must contain a finite value"),
                });
            }
            variable.value = variable.clamp(variable.value);
        }
    }
    let problem = FeffFitMultiProblem::new(datasets.to_vec(), initial, varying_names)?;
    let (solved, solver_report) = solve_fit_problem(problem, options)?;

    let mut solved_variables = solved.variables.clone();
    let values = solved_variables.resolve_values()?;
    for (name, variable) in &mut solved_variables.vars {
        if variable.expr.is_some() {
            variable.value = values[name];
            // Covariance covers independent variables only. A previous fit's
            // uncertainty would be misleading on a newly constrained value.
            variable.stderr = None;
        }
    }
    let raw_chi_square = 2.0 * solver_report.final_cost;
    let n_data = solved.residual_len;
    let n_vary = solved.variable_names.len();
    let global_n_idp = solved
        .datasets
        .iter()
        .map(|prepared| compute_n_idp(&prepared.dataset.transform))
        .sum::<f64>();
    let n_idp_dof = (global_n_idp - n_vary as f64).max(1.0e-12);
    let chi_square = raw_chi_square * global_n_idp / n_data.max(1) as f64;
    let reduced_chi_square = chi_square / n_idp_dof;

    let mut covariance: Option<Vec<Vec<f64>>> = None;
    let mut correlation: Option<Vec<Vec<f64>>> = None;
    if let Some(covar) = solved.approx_covariance() {
        // Keep covariance scaling on the raw LM residual convention to match Larch stderr
        // behavior. Reported chi-square statistics apply additional presentation scaling.
        let error_scale = raw_chi_square / n_idp_dof;
        let scaled_covar = covar * error_scale;
        for (idx, name) in solved.variable_names.iter().enumerate() {
            if let Some(var) = solved_variables.get_mut(name) {
                let variance = scaled_covar[(idx, idx)].max(0.0);
                var.stderr = Some(variance.sqrt());
            }
        }

        let mut corr = DMatrix::<f64>::zeros(scaled_covar.nrows(), scaled_covar.ncols());
        for i in 0..scaled_covar.nrows() {
            for j in 0..scaled_covar.ncols() {
                let denom = (scaled_covar[(i, i)].max(0.0) * scaled_covar[(j, j)].max(0.0)).sqrt();
                corr[(i, j)] = if denom > 0.0 {
                    scaled_covar[(i, j)] / denom
                } else if i == j {
                    1.0
                } else {
                    0.0
                };
            }
        }
        covariance = Some(matrix_to_nested(&scaled_covar));
        correlation = Some(matrix_to_nested(&corr));
    }

    let mut datasets_out = Vec::with_capacity(solved.datasets.len());

    let mut global_data_norm = 0.0;
    let mut global_model_diff_norm = 0.0;

    for prepared in &solved.datasets {
        let dataset = &prepared.dataset;
        let data_transform = &prepared.data_transform;
        let model = prepared
            .paths
            .evaluate(&dataset.paths, &solved.variables, &dataset.k, true)?;
        let model_transform = apply_dataset_transform(&dataset.k, &model.chi, &dataset.transform)?;
        let ds_residual = dataset_residual(dataset, data_transform, Some(&model_transform))?;
        let ds_data_residual = dataset_residual(dataset, data_transform, None)?;
        let ds_raw_chi_square = ds_residual.dot(&ds_residual);
        let ds_n_data = ds_residual.len();
        let ds_n_vary = dataset_vary_count(dataset, &solved.variables, &solved.variable_names)?;
        let ds_n_idp = compute_n_idp(&dataset.transform);
        let ds_n_idp_dof = (ds_n_idp - ds_n_vary as f64).max(1.0e-12);
        let ds_chi_square = ds_raw_chi_square * ds_n_idp / ds_n_data.max(1) as f64;
        let ds_reduced_chi_square = ds_chi_square / ds_n_idp_dof;

        let data_norm = ds_data_residual.dot(&ds_data_residual);
        let model_diff_norm = ds_raw_chi_square;
        global_data_norm += data_norm;
        global_model_diff_norm += model_diff_norm;
        let ds_r_factor = if data_norm.abs() < f64::EPSILON {
            0.0
        } else {
            model_diff_norm / data_norm
        };

        let transform = &dataset.transform;
        let q = DVector::from_vec(data_transform.primary().q_grid(transform.kmax));
        let path_contributions = model
            .path_chi
            .iter()
            .filter_map(|(label, chi)| {
                let transformed = apply_kweight_transform(
                    &dataset.k,
                    chi,
                    transform,
                    transform.primary_kweight(),
                )
                .ok()?;
                Some(PathContribution {
                    label: label.clone(),
                    chi: chi.clone(),
                    chir_re: transformed.r_space.chir_re,
                    chir_im: transformed.r_space.chir_im,
                    chir_mag: transformed.r_space.chir_mag,
                    chiq: truncate(&transformed.chiq, q.len()),
                })
            })
            .collect::<Vec<_>>();

        let epsilon_ks = resolve_epsilon_ks(dataset);
        let kweight_results = data_transform
            .blocks
            .iter()
            .zip(model_transform.blocks.iter())
            .enumerate()
            .map(|(index, (data_block, model_block))| {
                let epsilon_k = epsilon_ks.get(index).copied().unwrap_or(1.0);
                KweightResult {
                    kweight: data_block.kweight,
                    epsilon_k,
                    epsilon_r: epsilon_r_for_kweight(transform, data_block.kweight, epsilon_k),
                    n_data: data_block.residual_len(transform.fitspace),
                    kwin: data_block.r_space.kwin.clone(),
                    data_chik: data_block.chik.clone(),
                    model_chik: model_block.chik.clone(),
                    data_chir_re: data_block.r_space.chir_re.clone(),
                    data_chir_im: data_block.r_space.chir_im.clone(),
                    data_chir_mag: data_block.r_space.chir_mag.clone(),
                    model_chir_re: model_block.r_space.chir_re.clone(),
                    model_chir_im: model_block.r_space.chir_im.clone(),
                    model_chir_mag: model_block.r_space.chir_mag.clone(),
                    q: q.clone(),
                    data_chiq: truncate(&data_block.chiq, q.len()),
                    model_chiq: truncate(&model_block.chiq, q.len()),
                }
            })
            .collect::<Vec<_>>();

        let data_primary = data_transform.primary();
        let model_primary = model_transform.primary();
        datasets_out.push(DatasetResult {
            n_data: ds_n_data,
            chi_square: ds_chi_square,
            reduced_chi_square: ds_reduced_chi_square,
            r_factor: ds_r_factor,
            n_idp: ds_n_idp,
            k: dataset.k.clone(),
            data_chi: dataset.chi.clone(),
            model_chi: model.chi,
            kweight: transform.primary_kweight(),
            kmin: Some(transform.kmin),
            kmax: Some(transform.kmax),
            kwin: data_primary.r_space.kwin.clone(),
            r: model_primary.r_space.r.clone(),
            rmin: Some(transform.rmin),
            rmax: Some(transform.rmax),
            data_chir_re: data_primary.r_space.chir_re.clone(),
            data_chir_im: data_primary.r_space.chir_im.clone(),
            model_chir_re: model_primary.r_space.chir_re.clone(),
            model_chir_im: model_primary.r_space.chir_im.clone(),
            model_chir_mag: model_primary.r_space.chir_mag.clone(),
            path_contributions,
            fitspace: transform.fitspace,
            kweights: transform.effective_kweights(),
            q: q.clone(),
            data_chiq: truncate(&data_primary.chiq, q.len()),
            model_chiq: truncate(&model_primary.chiq, q.len()),
            kweight_results,
        });
    }

    let r_factor = if global_data_norm.abs() < f64::EPSILON {
        0.0
    } else {
        global_model_diff_norm / global_data_norm
    };

    let mut out = FeffFitResult {
        solver_report: Some(solver_report),
        variables: solved_variables,
        varying_names: solved.variable_names.clone(),
        n_vary,
        n_data,
        chi_square,
        reduced_chi_square,
        r_factor,
        covariance,
        correlation,
        datasets: datasets_out,
        n_idp: global_n_idp,
        ..FeffFitResult::default()
    };
    out.sync_primary_dataset_fields();
    Ok(out)
}

fn solve_fit_problem(
    problem: FeffFitMultiProblem,
    options: &FeffFitOptions,
) -> Result<(FeffFitMultiProblem, FitSolverReport), FittingError> {
    let initial_cost = problem
        .residual_for_variables(&problem.variables)?
        .norm_squared()
        * 0.5;
    if !initial_cost.is_finite() {
        return Err(FittingError::SolverFailed {
            reason: "initial fit objective contains non-finite values".to_string(),
        });
    }
    let (solved, mut report) = match options.solver_method {
        FeffFitSolverMethod::LevenbergMarquardt => {
            let (solved, report) = LevenbergMarquardt::new().minimize(problem);
            let diagnostics = FitSolverReport {
                method: options.solver_method,
                converged: report.termination.was_successful(),
                termination: format!("{:?}", report.termination),
                iterations: None,
                evaluations: Some(report.number_of_evaluations),
                initial_cost,
                final_cost: 0.0,
            };
            (solved, diagnostics)
        }
        FeffFitSolverMethod::TrustRegionDogLeg => solve_fit_problem_apex(problem, options)?,
    };
    // Evaluate the returned physical parameters so the report matches the model
    // shown to the caller, including bounds and expression constraints.
    report.initial_cost = initial_cost;
    report.final_cost = solved
        .residual_for_variables(&solved.variables)?
        .norm_squared()
        * 0.5;
    if !report.final_cost.is_finite() {
        return Err(FittingError::SolverFailed {
            reason: "fit objective contains non-finite values".to_string(),
        });
    }
    Ok((solved, report))
}

/// Residual of one dataset in its fit space; `model = None` gives the transformed data alone.
fn dataset_residual(
    dataset: &FeffFitDataset,
    data_transform: &DatasetTransform,
    model_transform: Option<&DatasetTransform>,
) -> Result<DVector<f64>, FittingError> {
    residual_for_dataset(
        data_transform,
        model_transform,
        &dataset.transform,
        &resolve_epsilon_ks(dataset),
    )
}

fn truncate(values: &DVector<f64>, len: usize) -> DVector<f64> {
    let len = len.min(values.len());
    DVector::from_iterator(len, values.iter().take(len).copied())
}

fn dataset_vary_count(
    dataset: &FeffFitDataset,
    variables: &FitVariables,
    varying_names: &[String],
) -> Result<usize, FittingError> {
    Ok(dataset_varying_names(dataset, variables, varying_names)?.len())
}

fn dataset_varying_names(
    dataset: &FeffFitDataset,
    variables: &FitVariables,
    varying_names: &[String],
) -> Result<Vec<String>, FittingError> {
    let varying = varying_names
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut referenced = BTreeSet::<String>::new();

    for path in dataset.paths.iter().filter(|path| path.use_path) {
        for spec in [
            &path.degen,
            &path.s02,
            &path.e0,
            &path.ei,
            &path.deltar,
            &path.sigma2,
            &path.third,
            &path.fourth,
        ] {
            if let PathParamSpec::Expression(expr) = spec {
                for symbol in try_extract_symbols(expr)? {
                    referenced.insert(symbol);
                }
            }
        }
    }

    let mut active = BTreeSet::<String>::new();
    let mut visiting = BTreeSet::<String>::new();

    fn walk_symbol(
        symbol: &str,
        varying: &BTreeSet<&str>,
        variables: &FitVariables,
        active: &mut BTreeSet<String>,
        visiting: &mut BTreeSet<String>,
    ) -> Result<(), FittingError> {
        if varying.contains(symbol) {
            active.insert(symbol.to_string());
            return Ok(());
        }
        if !visiting.insert(symbol.to_string()) {
            return Ok(());
        }

        if let Some(expr) = variables
            .vars
            .get(symbol)
            .and_then(|variable| variable.expr.as_ref())
        {
            for dependency in try_extract_symbols(expr)? {
                walk_symbol(&dependency, varying, variables, active, visiting)?;
            }
        }

        visiting.remove(symbol);
        Ok(())
    }

    for symbol in referenced {
        walk_symbol(&symbol, &varying, variables, &mut active, &mut visiting)?;
    }

    Ok(varying_names
        .iter()
        .filter(|name| active.contains(*name))
        .cloned()
        .collect())
}

/// Fit each dataset from an independent copy of the supplied initial variables.
/// Returns one result per input dataset in the same order; failures do not omit
/// entries. Batch options select scheduling and solver settings, not shared fit
/// parameters. See [`super::feffit_independent`] for the public workflow.
pub fn feffit_independent(
    datasets: &[FeffFitDataset],
    variables: &FitVariables,
    options: &FeffBatchOptions,
) -> Vec<Result<FeffFitResult, FittingError>> {
    if datasets.is_empty() {
        return Vec::new();
    }

    let chunk_size = options.chunk_size.get();
    let solver_options = options.solver_options.clone();
    let run_parallel = || {
        (0..datasets.len())
            .into_par_iter()
            .with_max_len(chunk_size)
            .map(|idx| feffit(&datasets[idx], variables, &solver_options))
            .collect::<Vec<_>>()
    };

    match options.strategy {
        FeffBatchExecutionStrategy::Sequential => datasets
            .iter()
            .map(|dataset| feffit(dataset, variables, &options.solver_options))
            .collect::<Vec<_>>(),
        FeffBatchExecutionStrategy::GlobalPool => run_parallel(),
        FeffBatchExecutionStrategy::DedicatedPool { threads } => {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads.get())
                .build()
                .map_err(|err| FittingError::SolverFailed {
                    reason: format!("failed to build rayon thread pool: {err}"),
                });

            match pool {
                Ok(pool) => pool.install(run_parallel),
                Err(err) => vec![Err(err); datasets.len()],
            }
        }
    }
}

fn validate_dataset(dataset: &FeffFitDataset) -> Result<(), FittingError> {
    if dataset.k.len() != dataset.chi.len() {
        return Err(FittingError::InvalidDataset {
            reason: format!(
                "k/chi length mismatch: k={}, chi={}",
                dataset.k.len(),
                dataset.chi.len()
            ),
        });
    }
    if dataset.k.len() < 3 {
        return Err(FittingError::InvalidDataset {
            reason: "fit dataset requires at least 3 points".to_string(),
        });
    }
    if let Some(index) = dataset.chi.iter().position(|v| !v.is_finite()) {
        return Err(FittingError::InvalidDataset {
            reason: format!("non-finite chi detected at index {index}"),
        });
    }
    if dataset.paths.is_empty() {
        return Err(FittingError::EmptyPaths);
    }
    Ok(())
}

/// Data arrays and spline coefficients shared by the optimizer and the
/// finite-difference covariance calculation. Every trial uses the same masks
/// and divisors as the full transforms returned for plotting.
struct PreparedDataset {
    dataset: FeffFitDataset,
    data_transform: DatasetTransform,
    paths: PreparedPaths,
    weights: Vec<(DVector<f64>, f64)>,
    rwin: DVector<f64>,
    residual_len: usize,
}

impl PreparedDataset {
    fn new(mut dataset: FeffFitDataset) -> Result<Self, FittingError> {
        let data_transform = apply_dataset_transform(&dataset.k, &dataset.chi, &dataset.transform)?;
        let kstep = data_transform.primary().r_space.kstep;
        dataset.transform.kstep = Some(kstep);
        let transform = &dataset.transform;
        let residual_len = data_transform
            .blocks
            .iter()
            .map(|block| block.residual_len(transform.fitspace))
            .sum();
        if residual_len == 0 {
            return Err(FittingError::InvalidTransform {
                reason: format!(
                    "{:?}-space residual is empty after masking",
                    transform.fitspace
                ),
            });
        }
        let weights = data_transform
            .blocks
            .iter()
            .zip(resolve_epsilon_ks(&dataset))
            .map(|(block, epsilon_k)| {
                let divisor = match transform.fitspace {
                    FitSpace::K => epsilon_k,
                    FitSpace::R | FitSpace::Q => {
                        epsilon_r_for_kweight(transform, block.kweight, epsilon_k)
                    }
                };
                (dataset.k.map(|k| k.powf(block.kweight)), divisor)
            })
            .collect();
        let rwin = match transform.fitspace {
            FitSpace::K => DVector::zeros(0),
            FitSpace::R | FitSpace::Q => r_window(transform, kstep)?.1,
        };
        let paths = PreparedPaths::new(&dataset.paths)?;
        Ok(Self {
            dataset,
            data_transform,
            paths,
            weights,
            rwin,
            residual_len,
        })
    }

    /// Transform only the model components used by this residual. Preserve the
    /// multiplication and subtraction order of the full transform, since the
    /// Jacobian uses differences of nearby models.
    fn append_residual(&self, vars: &FitVariables, out: &mut Vec<f64>) -> Result<(), FittingError> {
        let dataset = &self.dataset;
        let chi = self
            .paths
            .evaluate(&dataset.paths, vars, &dataset.k, false)?
            .chi;
        let transform = &dataset.transform;
        for (block, (powers, divisor)) in self.data_transform.blocks.iter().zip(&self.weights) {
            if transform.fitspace == FitSpace::K {
                for &i in &block.k_mask {
                    out.push((block.chik[i] - chi[i] * powers[i]) / divisor);
                }
                continue;
            }
            let kstep = block.r_space.kstep;
            let weighted = DVector::from_iterator(
                chi.len(),
                (0..chi.len()).map(|i| chi[i] * powers[i] * block.r_space.kwin[i]),
            );
            let chir = forward_fft(&weighted, transform.nfft, kstep, dataset.k[0]);
            if transform.fitspace == FitSpace::R {
                for &i in &block.r_space.mask_indices {
                    let difference = block.r_space.chir[i] - chir[i] * self.rwin[i];
                    out.push(difference.re / divisor);
                    out.push(difference.im / divisor);
                }
            } else {
                let chiq = larch_chiq(&chir, &self.rwin, transform.nfft, kstep);
                for &i in &block.q_mask {
                    out.push((block.chiq[i] - chiq[i]) / divisor);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
struct FeffFitMultiProblem {
    datasets: Vec<Arc<PreparedDataset>>,
    variables: FitVariables,
    variable_names: Vec<String>,
    residual_len: usize,
}

impl FeffFitMultiProblem {
    fn new(
        datasets: Vec<FeffFitDataset>,
        variables: FitVariables,
        variable_names: Vec<String>,
    ) -> Result<Self, FittingError> {
        let datasets = datasets
            .into_iter()
            .map(|ds| PreparedDataset::new(ds).map(Arc::new))
            .collect::<Result<Vec<_>, _>>()?;
        let residual_len = datasets.iter().map(|ds| ds.residual_len).sum();
        Ok(Self {
            datasets,
            variables,
            variable_names,
            residual_len,
        })
    }

    fn residual_for_variables(&self, vars: &FitVariables) -> Result<DVector<f64>, FittingError> {
        let mut residual = Vec::with_capacity(self.residual_len);
        for prepared in &self.datasets {
            prepared.append_residual(vars, &mut residual)?;
        }
        Ok(DVector::from_vec(residual))
    }

    fn residual_for_parameter_vector(&self, params: &DVector<f64>) -> DVector<f64> {
        let mut vars = self.variables.clone();
        vars.apply_parameter_vector(&self.variable_names, params)
            .and_then(|()| self.residual_for_variables(&vars))
            .unwrap_or_else(|_| DVector::from_element(self.residual_len.max(2), 1.0e12))
    }

    fn approx_covariance(&self) -> Option<DMatrix<f64>> {
        let params = self.params();
        if params.is_empty() {
            return None;
        }
        let jac = self.jacobian()?;
        let jtj = jac.transpose() * jac;
        jtj.try_inverse()
    }
}

fn bounded_difference_step(
    variable: Option<&super::types::FitVariable>,
    value: f64,
    step: f64,
) -> Option<f64> {
    let lower = variable
        .and_then(|var| var.min)
        .unwrap_or(f64::NEG_INFINITY);
    let upper = variable.and_then(|var| var.max).unwrap_or(f64::INFINITY);
    if lower > upper {
        return None;
    }

    let forward_room = upper - value;
    if forward_room >= step {
        return Some(step);
    }

    let backward_room = value - lower;
    if backward_room >= step {
        return Some(-step);
    }

    if forward_room > 0.0 {
        return Some(forward_room);
    }
    if backward_room > 0.0 {
        return Some(-backward_room);
    }

    None
}

#[cfg(feature = "trust-region")]
struct Linearization {
    values: Vec<f64>,
    residual: DVector<f64>,
    columns: Vec<f64>,
}

#[cfg(feature = "trust-region")]
struct FeffSpectrumFactor {
    last: std::sync::Mutex<Option<Linearization>>,
    prepared: Arc<PreparedDataset>,
    variables: FitVariables,
    variable_names: Vec<String>,
    residual_len: usize,
}

#[cfg(feature = "trust-region")]
impl FeffSpectrumFactor {
    fn residual_for_values(&self, values: &[f64]) -> DVector<f64> {
        let mut vars = self.variables.clone();
        for (name, value) in self.variable_names.iter().zip(values.iter().copied()) {
            if let Some(var) = vars.vars.get_mut(name) {
                var.value = var.clamp(value);
            }
        }

        let mut residual = Vec::with_capacity(self.residual_len);
        match self.prepared.append_residual(&vars, &mut residual) {
            Ok(()) => DVector::from_vec(residual),
            Err(_) => DVector::from_element(self.residual_len, 1.0e12),
        }
    }

    fn clamped_values(&self, values: &[f64]) -> Vec<f64> {
        self.variable_names
            .iter()
            .zip(values.iter().copied())
            .map(|(name, value)| {
                self.variables
                    .vars
                    .get(name)
                    .map(|var| var.clamp(value))
                    .unwrap_or(value)
            })
            .collect()
    }
}

#[cfg(feature = "trust-region")]
impl ApexFactor for FeffSpectrumFactor {
    fn linearize(
        &self,
        params: &[&[f64]],
        residual: &mut [f64],
        jacobian: Option<faer::MatMut<'_, f64>>,
    ) {
        let values = params
            .iter()
            .map(|param| param.first().copied().unwrap_or(0.0))
            .collect::<Vec<_>>();
        let values = self.clamped_values(&values);
        // A rejected dogleg step changes the trust radius but leaves the
        // linearization point unchanged. Trial costs must not evict it.
        // Limit the retained numeric data to 64 KiB per spectrum.
        let cache = self.residual_len * (values.len() + 1) + values.len() <= 8192;
        if cache {
            let last = self.last.lock().unwrap();
            if let Some(saved) = last.as_ref().filter(|saved| saved.values == values) {
                residual.copy_from_slice(saved.residual.as_slice());
                if let Some(mut jacobian) = jacobian {
                    for (column, entries) in
                        saved.columns.chunks_exact(self.residual_len).enumerate()
                    {
                        for (row, &entry) in entries.iter().enumerate() {
                            jacobian[(row, column)] = entry;
                        }
                    }
                }
                return;
            }
        }
        let base = self.residual_for_values(&values);
        residual.copy_from_slice(base.as_slice());
        let Some(mut jacobian) = jacobian else {
            return;
        };
        for column in 0..values.len() {
            for row in 0..base.len() {
                jacobian[(row, column)] = 0.0;
            }
        }
        let epsilon = f64::EPSILON.sqrt();

        for column in 0..values.len() {
            let step = (epsilon * values[column].abs().max(1.0)).max(epsilon);
            if !step.is_finite() {
                return;
            }
            let Some(step) = bounded_difference_step(
                self.variables.get(&self.variable_names[column]),
                values[column],
                step,
            ) else {
                continue;
            };

            let mut shifted = values.clone();
            shifted[column] = values[column] + step;
            let fx1 = self.residual_for_values(&shifted);
            let diff = (fx1 - &base) / step;
            for row in 0..diff.len() {
                jacobian[(row, column)] = diff[row];
            }
        }
        if cache {
            let mut columns = Vec::with_capacity(values.len() * base.len());
            for column in 0..values.len() {
                columns.extend((0..base.len()).map(|row| jacobian[(row, column)]));
            }
            *self.last.lock().unwrap() = Some(Linearization {
                values,
                residual: base,
                columns,
            });
        }
    }

    fn residual_dim(&self) -> usize {
        self.residual_len
    }
    fn jacobian_shape(&self) -> (usize, usize) {
        (self.residual_len, self.variable_names.len())
    }
}

#[cfg(feature = "trust-region")]
fn apex_jacobian_mode(options: &FeffFitOptions, dataset_count: usize) -> ApexJacobianMode {
    match options.jacobian_mode {
        FeffFitJacobianMode::Dense => ApexJacobianMode::Dense,
        FeffFitJacobianMode::Sparse => ApexJacobianMode::Sparse,
        FeffFitJacobianMode::Auto => {
            if dataset_count > 1 {
                ApexJacobianMode::Sparse
            } else {
                ApexJacobianMode::Dense
            }
        }
    }
}

#[cfg(feature = "trust-region")]
fn solve_fit_problem_apex(
    mut problem: FeffFitMultiProblem,
    options: &FeffFitOptions,
) -> Result<(FeffFitMultiProblem, FitSolverReport), FittingError> {
    let jacobian_mode = apex_jacobian_mode(options, problem.datasets.len());
    let mut apex_problem = ApexProblem::new(jacobian_mode);
    let mut variable_keys = HashMap::new();

    for name in &problem.variable_names {
        let variable =
            problem
                .variables
                .vars
                .get(name)
                .ok_or_else(|| FittingError::UndefinedSymbol {
                    symbol: name.clone(),
                })?;
        let key = apex_problem.add_variable(
            ManifoldType::RN,
            ApexDVector::from_vec(vec![variable.value]),
        );
        variable_keys.insert(name.clone(), key);
    }

    for prepared in &problem.datasets {
        let factor_names = dataset_varying_names(
            &prepared.dataset,
            &problem.variables,
            &problem.variable_names,
        )?;
        let factor = FeffSpectrumFactor {
            last: Default::default(),
            prepared: Arc::clone(prepared),
            variables: problem.variables.clone(),
            variable_names: factor_names.clone(),
            residual_len: prepared.residual_len,
        };
        let factor_name_refs = factor_names
            .iter()
            .map(|name| variable_keys[name])
            .collect::<Vec<_>>();
        apex_problem
            .add_residual_block(&factor_name_refs, Box::new(factor), None)
            .map_err(|err| FittingError::SolverFailed {
                reason: format!("cannot register the fit residual: {err}"),
            })?;
    }

    let linear_solver_type = match jacobian_mode {
        ApexJacobianMode::Dense => LinearSolverType::DenseQR,
        ApexJacobianMode::Sparse => LinearSolverType::SparseQR,
    };
    let config = DogLegConfig::new()
        .with_linear_solver_type(linear_solver_type)
        .with_max_iterations(100)
        .with_cost_tolerance(1.0e-10)
        // The forward-difference Jacobian uses sqrt(epsilon) parameter steps.
        // A tighter step tolerance can stall a converged noisy fit on rejected
        // steps whose cost changes are below floating-point resolution.
        .with_parameter_tolerance(f64::EPSILON.sqrt())
        .with_gradient_tolerance(1.0e-10);
    let mut optimizer = DogLeg::with_config(config);
    let result =
        optimizer
            .optimize(&mut apex_problem)
            .map_err(|err| FittingError::SolverFailed {
                reason: format!("trust-region DogLeg solver failed: {err}"),
            })?;

    let mut solved_params = DVector::zeros(problem.variable_names.len());
    for (idx, name) in problem.variable_names.iter().enumerate() {
        let value = result
            .parameters
            .get(variable_keys[name])
            .and_then(|variable| variable.as_param_slice().first().copied())
            .ok_or_else(|| FittingError::SolverFailed {
                reason: format!("trust-region result missing variable '{name}'"),
            })?;
        solved_params[idx] = value;
    }
    problem
        .variables
        .apply_parameter_vector(&problem.variable_names, &solved_params)?;
    let report = FitSolverReport {
        method: options.solver_method,
        converged: matches!(
            result.status,
            OptimizationStatus::Converged
                | OptimizationStatus::CostToleranceReached
                | OptimizationStatus::ParameterToleranceReached
                | OptimizationStatus::GradientToleranceReached
                | OptimizationStatus::MinCostThresholdReached
        ),
        termination: result.status.to_string(),
        iterations: Some(result.iterations),
        evaluations: None,
        initial_cost: result.initial_cost,
        final_cost: result.final_cost,
    };
    Ok((problem, report))
}

#[cfg(not(feature = "trust-region"))]
fn solve_fit_problem_apex(
    _problem: FeffFitMultiProblem,
    _options: &FeffFitOptions,
) -> Result<(FeffFitMultiProblem, FitSolverReport), FittingError> {
    Err(FittingError::SolverFailed {
        reason: "trust-region DogLeg solver requires the trust-region feature".to_string(),
    })
}

impl LeastSquaresProblem<f64, Dyn, Dyn> for FeffFitMultiProblem {
    type ParameterStorage = Owned<f64, Dyn>;
    type ResidualStorage = Owned<f64, Dyn>;
    type JacobianStorage = Owned<f64, Dyn, Dyn>;

    fn set_params(&mut self, params: &DVector<f64>) {
        let _ = self
            .variables
            .apply_parameter_vector(&self.variable_names, params);
    }

    fn params(&self) -> DVector<f64> {
        self.variables.parameter_vector(&self.variable_names)
    }

    fn residuals(&self) -> Option<DVector<f64>> {
        Some(
            self.residual_for_variables(&self.variables)
                .unwrap_or_else(|_| DVector::from_element(self.residual_len.max(2), 1.0e12)),
        )
    }

    fn jacobian(&self) -> Option<DMatrix<f64>> {
        let x = self.params();
        if x.is_empty() {
            return Some(DMatrix::zeros(self.residual_len, 0));
        }

        let epsilon = f64::EPSILON.sqrt();
        let base = self.residual_for_parameter_vector(&x);
        let mut jac = DMatrix::zeros(base.len(), x.len());

        for i in 0..x.len() {
            let step = (epsilon * x[i].abs().max(1.0)).max(epsilon);
            if !step.is_finite() {
                return None;
            }
            let Some(step) =
                bounded_difference_step(self.variables.get(&self.variable_names[i]), x[i], step)
            else {
                continue;
            };
            let mut xt = x.clone();
            xt[i] += step;
            let fx1 = self.residual_for_parameter_vector(&xt);
            jac.set_column(i, &((fx1 - &base) / step));
        }

        Some(jac)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroUsize;

    use crate::xafs::fitting::path_model::{feffpath, ff2chi};
    use crate::xafs::fitting::types::{
        FeffBatchExecutionStrategy, FeffBatchOptions, FeffFitJacobianMode, FeffFitOptions,
        FeffFlavor, FitVariable, PathParamSpec,
    };
    use crate::xafs::tests::TOP_DIR;

    #[test]
    fn fit_returns_and_serializes_nested_expression_values() {
        let path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap();
        let k = DVector::from_iterator(281, (0..281).map(|i| 0.05 * i as f64));
        let truth = ff2chi(&[path.clone().set_s02(0.9)], &FitVariables::new(), &k).unwrap();
        let fit = crate::xafs::fitting::FeffFit::new()
            .data(&k, &truth.chi)
            .krange(2.0, 11.0)
            .add_path(path.set_s02("amp"))
            .set_init("amp", 0.8)
            .var_expr("twice", "2*amp")
            .var_expr("combined", "twice + amp")
            .fit_options(FeffFitOptions::levenberg_marquardt())
            .fit()
            .unwrap();

        let saved = serde_json::to_vec(&fit).unwrap();
        let restored: FeffFitResult = serde_json::from_slice(&saved).unwrap();
        for result in [&fit, &restored] {
            assert_eq!(result.varying_names, ["amp"]);
            assert_eq!(result.covariance.as_ref().unwrap().len(), 1);
            let resolved = result.variables.resolve_values().unwrap();
            for (name, expr, expected) in
                [("twice", "2*amp", 1.8), ("combined", "twice + amp", 2.7)]
            {
                let variable = result.variables.get(name).unwrap();
                assert_eq!(variable.expr.as_deref(), Some(expr));
                assert_eq!(variable.value, resolved[name]);
                assert!((variable.value - expected).abs() < 1.0e-8);
                assert_eq!(variable.init_value, 0.0);
                assert_eq!(variable.stderr, None);
            }
        }
    }

    #[test]
    fn prepared_residual_matches_full_transforms_as_energy_shift_changes() {
        let path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap()
        .set_e0("shift");
        let k = DVector::from_iterator(521, (0..521).map(|i| 1.0 + 0.025 * i as f64));
        let dataset = FeffFitDataset::new()
            .data(&k, &k.map(|k| (2.0 * k).sin()))
            .add_path(path.clone().set_use_path(false))
            .add_path(path)
            .krange(3.0, 11.0)
            .rrange(8.0, 12.0)
            .kweights(&[1.0, 2.5])
            .epsilon_ks(&[0.002, 0.003]);
        for space in [FitSpace::K, FitSpace::R, FitSpace::Q] {
            let prepared = PreparedDataset::new(dataset.clone().fitspace(space)).unwrap();
            let ds = &prepared.dataset;
            for shift in [0.0, 1.2, -0.5] {
                let mut vars = FitVariables::new();
                vars.insert("shift", FitVariable::new(shift, true));
                let mut residual = Vec::new();
                prepared.append_residual(&vars, &mut residual).unwrap();
                let model = ff2chi(&ds.paths, &vars, &ds.k).unwrap();
                let full = apply_dataset_transform(&ds.k, &model.chi, &ds.transform).unwrap();
                let expected = dataset_residual(ds, &prepared.data_transform, Some(&full)).unwrap();
                assert_eq!(prepared.residual_len, expected.len());
                assert_eq!(residual, expected.as_slice(), "{space:?} at shift {shift}");
            }
        }
    }

    #[cfg(feature = "trust-region")]
    #[test]
    fn rejected_trials_reuse_only_the_matching_residual_and_jacobian() {
        let path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap()
        .set_s02("amp")
        .set_e0("shift");
        let k = DVector::from_iterator(281, (0..281).map(|i| 0.05 * i as f64));
        let dataset = FeffFitDataset::new()
            .data(&k, &k.map(|v| v.sin()))
            .add_path(path)
            .krange(2., 11.)
            .fitspace(FitSpace::Q)
            .epsilon_k(0.002);
        let prepared = Arc::new(PreparedDataset::new(dataset).unwrap());
        let mut variables = FitVariables::new();
        variables.insert("amp", FitVariable::new(0.9, true));
        variables.insert("shift", FitVariable::new(1.2, true));
        let n = prepared.residual_len;
        let factor = FeffSpectrumFactor {
            last: Default::default(),
            prepared,
            variables,
            variable_names: vec!["amp".into(), "shift".into()],
            residual_len: n,
        };
        let evaluate = |shift| {
            let mut residual = vec![f64::NAN; n];
            let mut jac = faer::Mat::from_fn(n, 2, |_, _| f64::NAN);
            factor.linearize(&[&[0.9], &[shift]], &mut residual, Some(jac.as_mut()));
            (residual, jac)
        };
        let first = evaluate(1.2);
        let mut trial = vec![0.; n];
        factor.linearize(&[&[0.9], &[0.5]], &mut trial, None);
        assert_ne!(trial, first.0);
        assert_eq!(
            factor.last.lock().unwrap().as_ref().unwrap().values,
            [0.9, 1.2]
        );
        assert_eq!(evaluate(1.2), first);
        let next = evaluate(0.5);
        assert_eq!(next.0, trial);
        assert_ne!(next.1, first.1);
        assert_eq!(evaluate(1.2), first);
    }

    #[test]
    fn fit_reports_measured_spacing_and_all_high_r_bins() {
        let path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap();
        let k = DVector::from_iterator(481, (0..481).map(|i| i as f64 * 0.025));
        let truth = ff2chi(&[path.clone().set_s02(0.9)], &FitVariables::new(), &k).unwrap();
        let dataset = FeffFitDataset::new()
            .data(&k, &truth.chi)
            .add_path(path.set_s02("amp"))
            .krange(2.0, 12.0)
            .rrange(11.0, 13.0)
            .epsilon_k(0.002);
        assert_eq!(dataset.transform.kstep, None);
        let mut variables = FitVariables::new();
        variables.insert("amp", FitVariable::new(0.8, true));
        let fit = feffit(&dataset, &variables, &FeffFitOptions::levenberg_marquardt()).unwrap();
        let step = std::f64::consts::PI / (2048.0 * 0.025);
        let bins = (13.0 / step).floor() as usize + 1 - (11.0 / step).ceil() as usize;
        assert_eq!(fit.r[1], step);
        assert_eq!(fit.q[1], 0.025);
        assert_eq!(fit.n_data, 2 * bins);
        assert_eq!(fit.n_idp, 1.0 + 40.0 / std::f64::consts::PI);
        let expected = 0.001
            * (0.025 * (12.0_f64.powi(5) - 2.0_f64.powi(5)) / (5.0 * std::f64::consts::PI)).sqrt();
        assert!((fit.kweight_results[0].epsilon_r - expected).abs() < 1e-12);
    }

    #[test]
    fn covariance_jacobian_remains_valid_at_upper_bound() {
        let mut path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap();
        path.s02 = PathParamSpec::Expression("amp".into());
        let k = DVector::from_iterator(280, (0..280).map(|i| 0.05 * (i as f64 + 1.0)));
        let mut variables = FitVariables::new();
        variables.insert(
            "amp",
            FitVariable::new(1.0, true).with_bounds(Some(0.0), Some(1.0)),
        );
        let dataset = FeffFitDataset {
            chi: ff2chi(&[path.clone()], &variables, &k).unwrap().chi,
            k,
            paths: vec![path],
            ..Default::default()
        };
        let problem =
            FeffFitMultiProblem::new(vec![dataset], variables, vec!["amp".into()]).unwrap();
        let bounded_jacobian = problem.jacobian().unwrap();
        let mut unbounded = problem.clone();
        unbounded.variables.vars.get_mut("amp").unwrap().max = None;
        let reference = unbounded.jacobian().unwrap();
        assert!(reference.norm() > 0.0);
        assert!((&bounded_jacobian - &reference).norm() / reference.norm() < 1e-5);
        assert!(problem.approx_covariance().is_some());
    }

    #[cfg(feature = "trust-region")]
    #[test]
    fn trust_region_reports_invalid_bounds_with_the_parameter_name() {
        let path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap()
        .set_s02("amp");
        let k = DVector::from_iterator(281, (0..281).map(|i| i as f64 * 0.05));
        let dataset = FeffFitDataset::new()
            .data(&k, &DVector::zeros(k.len()))
            .krange(2.0, 11.0)
            .add_path(path);
        for lower in [1.5, f64::NAN] {
            let mut variables = FitVariables::new();
            variables.insert(
                "amp",
                FitVariable::new(0.9, true).with_bounds(Some(lower), Some(1.0)),
            );
            let error = feffit(&dataset, &variables, &FeffFitOptions::trust_region()).unwrap_err();
            assert!(
                matches!(error, FittingError::InvalidDataset { reason } if reason.contains("amp"))
            );
        }
    }

    #[cfg(feature = "trust-region")]
    #[test]
    fn trust_region_evaluates_and_reports_the_active_amplitude_bound() {
        let path = feffpath(
            format!("{TOP_DIR}/tests/testfiles/feffcu01.dat"),
            FeffFlavor::Feff85L,
        )
        .unwrap();
        let k = DVector::from_iterator(281, (0..281).map(|i| i as f64 * 0.05));
        let unit = ff2chi(std::slice::from_ref(&path), &FitVariables::new(), &k)
            .unwrap()
            .chi;
        let dataset = FeffFitDataset::new()
            .data(&k, &(&unit * 1.2))
            .krange(2.0, 11.0)
            .fitspace(FitSpace::K)
            .kweight(0.0)
            .add_path(path.set_s02("amp"));
        let mut variables = FitVariables::new();
        variables.insert(
            "amp",
            FitVariable::new(0.5, true).with_bounds(Some(0.7), Some(1.0)),
        );
        let result = feffit(&dataset, &variables, &FeffFitOptions::trust_region()).unwrap();
        let amplitude = result.variables.get("amp").unwrap();
        assert_eq!(amplitude.value, 1.0);
        assert_eq!(amplitude.init_value, 0.5);
        assert_eq!(result.model_chi, unit);
        // With unit noise and zero k-weight, the objective is half the sum
        // of squared differences over the half-open interval [2, 11) Å⁻¹.
        let energy = unit.rows(40, 180).norm_squared() * 0.5;
        let report = result.solver_report.unwrap();
        assert!((report.initial_cost / energy - 0.5_f64.powi(2)).abs() < 1e-12);
        assert!((report.final_cost / energy - 0.2_f64.powi(2)).abs() < 1e-12);
    }

    #[cfg(feature = "trust-region")]
    #[test]
    fn test_single_dataset_fit_recovers_synthetic_parameters() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let mut path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        path.s02 = PathParamSpec::Expression("amp".to_string());
        path.e0 = PathParamSpec::Expression("de0".to_string());
        path.sigma2 = PathParamSpec::Expression("sig2".to_string());
        path.deltar = PathParamSpec::Expression("dr".to_string());

        let k = DVector::from_iterator(280, (0..280).map(|i| 0.05 * (i as f64 + 1.0)));

        let mut truth = FitVariables::new();
        truth.insert("amp", FitVariable::new(0.88, false));
        truth.insert("de0", FitVariable::new(1.2, false));
        truth.insert("sig2", FitVariable::new(0.0032, false));
        truth.insert("dr", FitVariable::new(0.012, false));

        let synthetic = ff2chi(&[path.clone()], &truth, &k).unwrap();

        let dataset = FeffFitDataset {
            k: k.clone(),
            chi: synthetic.chi,
            epsilon_k: Some(1.0),
            transform: Default::default(),
            paths: vec![path],
            ..FeffFitDataset::default()
        };

        let mut initial = FitVariables::new();
        initial.insert("amp", FitVariable::new(0.95, true));
        initial.insert("de0", FitVariable::new(0.0, true));
        initial.insert(
            "sig2",
            FitVariable::new(0.0020, true).with_bounds(Some(0.0), Some(0.02)),
        );
        initial.insert("dr", FitVariable::new(0.0, true));

        let result = feffit(&dataset, &initial, &FeffFitOptions::trust_region()).unwrap();

        let amp = result.variables.get("amp").unwrap().value;
        let de0 = result.variables.get("de0").unwrap().value;
        let sig2 = result.variables.get("sig2").unwrap().value;
        let dr = result.variables.get("dr").unwrap().value;

        assert!((amp - 0.88).abs() < 0.15);
        assert!((de0 - 1.2).abs() < 1.2);
        assert!((sig2 - 0.0032).abs() < 0.003);
        assert!((dr - 0.012).abs() < 0.02);
        assert!(result.chi_square.is_finite());
        assert_eq!(result.datasets.len(), 1);
        assert!(!result.path_contributions.is_empty());
    }

    #[test]
    fn test_joint_dataset_fit_runs() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let mut path1 = feffpath(pathfile.clone(), FeffFlavor::Feff85L).unwrap();
        path1.s02 = PathParamSpec::Expression("amp".to_string());
        path1.e0 = PathParamSpec::Expression("de0".to_string());
        path1.sigma2 = PathParamSpec::Expression("sig2".to_string());
        path1.deltar = PathParamSpec::Expression("dr".to_string());
        let path2 = path1.clone().set_sigma2("sig2_2");

        let k1 = DVector::from_iterator(220, (0..220).map(|i| 0.05 * (i as f64 + 1.0)));
        let k2 = DVector::from_iterator(250, (0..250).map(|i| 0.05 * (i as f64 + 1.0)));

        let mut truth = FitVariables::new();
        truth.insert("amp", FitVariable::new(0.9, false));
        truth.insert("de0", FitVariable::new(1.2, false));
        truth.insert("sig2", FitVariable::new(0.003, false));
        truth.insert("sig2_2", FitVariable::new(0.004, false));
        truth.insert("dr", FitVariable::new(0.01, false));

        let chi1 = ff2chi(std::slice::from_ref(&path1), &truth, &k1)
            .unwrap()
            .chi;
        let chi2 = ff2chi(std::slice::from_ref(&path2), &truth, &k2)
            .unwrap()
            .chi;

        let ds1 = FeffFitDataset {
            k: k1,
            chi: chi1,
            epsilon_k: Some(1.0),
            transform: Default::default(),
            paths: vec![path1],
            ..FeffFitDataset::default()
        };
        let ds2 = FeffFitDataset {
            k: k2,
            chi: chi2,
            epsilon_k: Some(1.0),
            transform: Default::default(),
            paths: vec![path2],
            ..FeffFitDataset::default()
        };

        let mut initial = FitVariables::new();
        initial.insert("amp", FitVariable::new(0.95, true));
        initial.insert("de0", FitVariable::new(0.0, true));
        initial.insert("sig2", FitVariable::new(0.0020, true));
        initial.insert("sig2_2", FitVariable::new(0.0020, true));
        initial.insert("dr", FitVariable::new(0.0, true));

        let result = feffit_joint(&[ds1, ds2], &initial).unwrap();
        assert!(result.chi_square.is_finite());
        assert_eq!(result.datasets.len(), 2);

        // Per-dataset reduced chi-square follows Larch scaling with n_idp.
        let expected0 = result.datasets[0].chi_square / (result.datasets[0].n_idp - 4.0);
        let expected1 = result.datasets[1].chi_square / (result.datasets[1].n_idp - 4.0);
        assert!((result.datasets[0].reduced_chi_square - expected0).abs() < 1.0e-10);
        assert!((result.datasets[1].reduced_chi_square - expected1).abs() < 1.0e-10);
    }

    #[cfg(feature = "trust-region")]
    #[test]
    fn test_trust_region_matches_legacy_lm_for_single_dataset() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let mut path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        path.s02 = PathParamSpec::Expression("amp".to_string());

        let k = DVector::from_iterator(180, (0..180).map(|i| 0.05 * (i as f64 + 1.0)));
        let mut truth = FitVariables::new();
        truth.insert("amp", FitVariable::new(0.82, false));
        let synthetic = ff2chi(&[path.clone()], &truth, &k).unwrap();

        let dataset = FeffFitDataset::new()
            .data(&k, &synthetic.chi)
            .epsilon_k(1.0)
            .add_path(path);
        let mut initial = FitVariables::new();
        initial.insert("amp", FitVariable::new(0.95, true));

        let trust_region = feffit_joint_with_options(
            std::slice::from_ref(&dataset),
            &initial,
            &FeffFitOptions::trust_region(),
        )
        .unwrap();
        let lm =
            feffit_joint_with_options(&[dataset], &initial, &FeffFitOptions::levenberg_marquardt())
                .unwrap();

        let tr_amp = trust_region.variables.get("amp").unwrap().value;
        let lm_amp = lm.variables.get("amp").unwrap().value;
        assert!((tr_amp - lm_amp).abs() < 1.0e-8);
        assert!((trust_region.chi_square - lm.chi_square).abs() < 1.0e-12);
    }

    #[cfg(feature = "trust-region")]
    #[test]
    fn test_sparse_trust_region_matches_legacy_lm_for_joint_dataset() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let base_path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        let k = DVector::from_iterator(160, (0..160).map(|i| 0.05 * (i as f64 + 1.0)));

        let mut datasets = [("amp_a", 0.78), ("amp_b", 0.91)]
            .into_iter()
            .map(|(name, value)| {
                let mut path = base_path.clone();
                path.s02 = PathParamSpec::Expression(name.to_string());
                let mut truth = FitVariables::new();
                truth.insert(name, FitVariable::new(value, false));
                let synthetic = ff2chi(&[path.clone()], &truth, &k).unwrap();
                FeffFitDataset::new()
                    .data(&k, &synthetic.chi)
                    .epsilon_k(1.0)
                    .add_path(path)
            })
            .collect::<Vec<_>>();
        let fixed_synthetic = ff2chi(std::slice::from_ref(&base_path), &FitVariables::new(), &k)
            .unwrap()
            .chi;
        datasets.push(
            FeffFitDataset::new()
                .data(&k, &fixed_synthetic)
                .epsilon_k(1.0)
                .add_path(base_path),
        );

        let mut initial = FitVariables::new();
        initial.insert("amp_a", FitVariable::new(0.95, true));
        initial.insert("amp_b", FitVariable::new(0.95, true));

        let trust_region = feffit_joint_with_options(
            &datasets,
            &initial,
            &FeffFitOptions::trust_region().with_jacobian_mode(FeffFitJacobianMode::Sparse),
        )
        .unwrap();
        let lm =
            feffit_joint_with_options(&datasets, &initial, &FeffFitOptions::levenberg_marquardt())
                .unwrap();

        for name in ["amp_a", "amp_b"] {
            let tr_value = trust_region.variables.get(name).unwrap().value;
            let lm_value = lm.variables.get(name).unwrap().value;
            assert!((tr_value - lm_value).abs() < 1.0e-8);
        }
        assert!((trust_region.chi_square - lm.chi_square).abs() < 1.0e-12);
    }

    #[test]
    fn test_dataset_vary_count_tracks_expression_dependencies() {
        let path1 = crate::xafs::fitting::types::FeffPathModel::default()
            .set_s02("amp")
            .set_sigma2("sig2_eff");
        let path2 = crate::xafs::fitting::types::FeffPathModel::default().set_s02("amp2");

        let ds1 = FeffFitDataset::new().add_path(path1);
        let ds2 = FeffFitDataset::new().add_path(path2);

        let mut vars = FitVariables::new();
        vars.insert("amp", FitVariable::new(1.0, true));
        vars.insert("amp2", FitVariable::new(1.0, true));
        vars.insert("sig2", FitVariable::new(0.003, true));
        vars.insert(
            "sig2_eff",
            FitVariable::new(0.0, false).with_expr("sig2 * 2.0"),
        );
        let varying = vec!["amp".to_string(), "amp2".to_string(), "sig2".to_string()];

        assert_eq!(dataset_vary_count(&ds1, &vars, &varying).unwrap(), 2);
        assert_eq!(dataset_vary_count(&ds2, &vars, &varying).unwrap(), 1);
    }

    #[test]
    fn test_batch_parallel_preserves_order() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let mut path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        path.s02 = PathParamSpec::Expression("amp".to_string());

        let k = DVector::from_iterator(180, (0..180).map(|i| 0.05 * (i as f64 + 1.0)));

        let mut initial = FitVariables::new();
        initial.insert("amp", FitVariable::new(0.95, true));

        let datasets = [0.70, 0.80, 0.90, 1.00]
            .iter()
            .map(|amp| {
                let mut truth = FitVariables::new();
                truth.insert("amp", FitVariable::new(*amp, false));
                let synthetic = ff2chi(&[path.clone()], &truth, &k).unwrap();

                FeffFitDataset::new()
                    .data(&k, &synthetic.chi)
                    .epsilon_k(1.0)
                    .add_path(path.clone())
            })
            .collect::<Vec<_>>();

        let serial = feffit_independent(
            &datasets,
            &initial,
            &FeffBatchOptions {
                strategy: FeffBatchExecutionStrategy::Sequential,
                chunk_size: NonZeroUsize::new(2).expect("nonzero constant"),
                solver_options: FeffFitOptions::default(),
            },
        );
        let parallel = feffit_independent(
            &datasets,
            &initial,
            &FeffBatchOptions::dedicated(NonZeroUsize::new(2).expect("nonzero constant"))
                .with_chunk_size(NonZeroUsize::new(2).expect("nonzero constant")),
        );

        assert_eq!(serial.len(), datasets.len());
        assert_eq!(parallel.len(), datasets.len());

        for idx in 0..datasets.len() {
            let serial_result = serial[idx].as_ref().unwrap();
            let parallel_result = parallel[idx].as_ref().unwrap();
            assert!((parallel_result.data_chi[5] - datasets[idx].chi[5]).abs() < 1.0e-12);
            let amp_serial = serial_result.variables.get("amp").unwrap().value;
            let amp_parallel = parallel_result.variables.get("amp").unwrap().value;
            assert!((amp_serial - amp_parallel).abs() < 1.0e-8);
        }
    }

    #[test]
    fn test_independent_batch_collects_per_item_failures() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let mut path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        path.s02 = PathParamSpec::Expression("amp".to_string());

        let k = DVector::from_iterator(140, (0..140).map(|i| 0.05 * (i as f64 + 1.0)));
        let mut truth = FitVariables::new();
        truth.insert("amp", FitVariable::new(0.9, false));
        let synthetic = ff2chi(&[path.clone()], &truth, &k).unwrap();

        let valid = FeffFitDataset::new()
            .data(&k, &synthetic.chi)
            .epsilon_k(1.0)
            .add_path(path);
        let invalid = FeffFitDataset::new()
            .data(&k, &DVector::zeros(k.len() - 1))
            .epsilon_k(1.0);
        let datasets = vec![valid.clone(), invalid, valid];

        let mut initial = FitVariables::new();
        initial.insert("amp", FitVariable::new(0.95, true));

        let out = feffit_independent(&datasets, &initial, &FeffBatchOptions::parallel());
        assert_eq!(out.len(), datasets.len());
        assert!(out[0].is_ok());
        assert!(out[1].is_err());
        assert!(out[2].is_ok());
    }

    #[cfg(feature = "trust-region")]
    #[test]
    fn test_fit_result_exposes_covariance_and_correlation() {
        let pathfile = format!("{TOP_DIR}/tests/testfiles/feffcu01.dat");
        let mut path = feffpath(pathfile, FeffFlavor::Feff85L).unwrap();
        path.s02 = PathParamSpec::Expression("amp".to_string());
        path.e0 = PathParamSpec::Expression("de0".to_string());
        path.sigma2 = PathParamSpec::Expression("sig2".to_string());
        path.deltar = PathParamSpec::Expression("dr".to_string());

        let k = DVector::from_iterator(240, (0..240).map(|i| 0.05 * (i as f64 + 1.0)));
        let mut truth = FitVariables::new();
        truth.insert("amp", FitVariable::new(0.92, false));
        truth.insert("de0", FitVariable::new(5.3, false));
        truth.insert("sig2", FitVariable::new(0.0052, false));
        truth.insert("dr", FitVariable::new(0.0018, false));
        let synthetic = ff2chi(&[path.clone()], &truth, &k).unwrap();

        let dataset = FeffFitDataset::new()
            .data(&k, &synthetic.chi)
            .epsilon_k(0.0015)
            .krange(3.0, 16.0)
            .rrange(1.4, 3.0)
            .kweight(2.0)
            .dk(5.0)
            .add_path(path);

        let mut initial = FitVariables::new();
        initial.insert("amp", FitVariable::new(1.0, true));
        initial.insert("de0", FitVariable::new(0.0, true));
        initial.insert(
            "sig2",
            FitVariable::new(0.003, true).with_bounds(Some(0.0), Some(0.02)),
        );
        initial.insert("dr", FitVariable::new(0.0, true));

        let result = feffit(&dataset, &initial, &FeffFitOptions::trust_region()).unwrap();
        assert_eq!(result.varying_names.len(), result.n_vary);
        let cov = result.covariance.as_ref().expect("missing covariance");
        let corr = result.correlation.as_ref().expect("missing correlation");
        assert_eq!(cov.len(), result.n_vary);
        assert_eq!(corr.len(), result.n_vary);
        for i in 0..result.n_vary {
            assert_eq!(cov[i].len(), result.n_vary);
            assert_eq!(corr[i].len(), result.n_vary);
            assert!((corr[i][i] - 1.0).abs() < 1.0e-8);
        }
    }
}
