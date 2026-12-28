//! Build the coordinate Jacobian of the active multiple-scattering spectrum.
//! Differentiate one exact path geometry at a time. Sum in physical atom
//! coordinates before projecting to the fit space, so the stored matrix has
//! one column per varying coordinate, independent of the number of paths.
use super::*;
use crate::xafs::rmc::prepared::{DerivativeGeometry, DerivativeGrid, ProbeAxes};
use ::refeff::core::execution::Control;
use nalgebra::Matrix3;
use std::ops::Range;

mod importance;

pub(super) struct DerivativeSite {
    pub key: String,
    pub dataset: usize,
    pub structure: usize,
    pub first_atom: usize,
    pub weight: f64,
    pub context: Arc<PreparedRefeffContext>,
    pub catalogue: Arc<PathCatalogue>,
}

pub(in crate::xafs::rmc) struct MultiplePlan {
    pub(super) mode: GradientPaths,
    pub(super) grids: Vec<Vec<f64>>,
    pub(super) sites: Vec<DerivativeSite>,
    pub(super) columns: Vec<Range<usize>>,
    pub(super) remaining_bytes: usize,
}

#[derive(Default)]
pub(in crate::xafs::rmc) struct PathJacobian {
    pub paths: usize,
    pub skipped: usize,
    rows: Vec<CoordinateResponse>,
}

struct CoordinateResponse {
    atom: usize,
    first: usize,
    axes: [Vec<f64>; 3],
}

impl PathJacobian {
    // Subtract J(x − x₀) from the target fed to the radial model. This gives
    // both parts of the derivative the same residual, including cross terms.
    pub fn shift(&self, x: &[[f64; 3]], origin: &[[f64; 3]], target: &mut [f64]) {
        for row in &self.rows {
            for (axis, values) in row.axes.iter().enumerate() {
                let delta = x[row.atom][axis] - origin[row.atom][axis];
                for (t, d) in target[row.first..].iter_mut().zip(values) {
                    *t -= delta * d;
                }
            }
        }
    }

    // For L = rᵀr, add 2 Jᵀr to the derivative from the two-leg terms.
    pub fn add_gradient(&self, residual: &[f64], gradient: &mut [[f64; 3]]) {
        for row in &self.rows {
            for (g, values) in gradient[row.atom].iter_mut().zip(&row.axes) {
                *g += 2.
                    * residual[row.first..]
                        .iter()
                        .zip(values)
                        .map(|(r, d)| r * d)
                        .sum::<f64>();
            }
        }
    }
}

struct Probe<'a> {
    context: &'a PreparedRefeffContext,
    geometry: Arc<DerivativeGeometry>,
    axes: ProbeAxes,
    // Each directed walk contributes once, even if its curve is shared.
    terms: Vec<(usize, Matrix3<f64>)>,
}

impl MultiplePlan {
    pub fn linearize(
        &self,
        calculator: &PreparedRefeffCalculator,
        problem: &EnsembleProblem,
        prepared: &PreparedEnsemble,
        structures: &[WeightedStructure],
        movable: &[bool],
        control: &Control,
    ) -> Result<PathJacobian, RmcError> {
        let mut result = PathJacobian::default();
        if self.sites.is_empty() {
            return Ok(result);
        }
        let mut remaining = self.remaining_bytes;
        let check = || {
            control
                .check()
                .map_err(|e| RmcError::Calculator(e.to_string()))
        };
        for (d, data) in problem.datasets.iter().enumerate() {
            let k = &self.grids[d];
            let grid = DerivativeGrid::new(k);
            let columns = &self.columns[d];
            // Bound the temporary path derivatives even for a long input
            // grid. A smaller batch may recompute a curve, never omit one.
            let batch = ((8 * 1024 * 1024) / (3 * size_of_val(k.as_slice()))).clamp(1, 1024);
            let mut raw = BTreeMap::<usize, [Vec<f64>; 3]>::new();
            let mut jobs = Vec::<Probe<'_>>::new();
            let mut lookup = HashMap::new();
            let flush = |jobs: &mut Vec<Probe<'_>>,
                         raw: &mut BTreeMap<usize, [Vec<f64>; 3]>,
                         work: &prepared_monitor::GradientWork| {
                // Group repeated geometries across absorbers before probing.
                // Keep only one batch of spectra live at any time.
                for group in jobs.chunks(batch) {
                    let curves = calculator.pool.install(|| {
                        group
                            .par_iter()
                            .map(|job| {
                                check()?;
                                ::refeff::core::execution::with_control(control.clone(), || {
                                    job.context.path_derivative(&job.geometry, job.axes, &grid)
                                })
                            })
                            .collect::<Result<Vec<_>, RmcError>>()
                    })?;
                    work.advance(group.len());
                    #[cfg(test)]
                    if calculator.cancel_after_gradient_probe && !curves.is_empty() {
                        control.cancellation.cancel();
                    }
                    check()?;
                    // Indexed parallel collection and serial reduction keep the
                    // result reproducible when the CPU budget changes.
                    for (job, axes) in group.iter().zip(curves) {
                        for (atom, mapping) in &job.terms {
                            for (i, sum) in raw.get_mut(atom).unwrap().iter_mut().enumerate() {
                                for (j, axis) in axes.iter().enumerate() {
                                    let factor = mapping[(i, j)];
                                    if factor != 0. {
                                        for (v, slope) in sum.iter_mut().zip(axis) {
                                            *v += factor * slope;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                jobs.clear();
                Ok::<_, RmcError>(())
            };

            let sites: Vec<_> = self.sites.iter().filter(|s| s.dataset == d).collect();
            let selected = if self.mode == GradientPaths::Important {
                let work = calculator
                    .monitor
                    .gradient_work(GradientActivity::Screening {
                        sites: 0,
                        total: sites.len(),
                    });
                let weights: Vec<_> = data
                    .exafs
                    .k
                    .iter()
                    .zip(&data.exafs.sigma)
                    .zip(k)
                    .map(|((&measured, &sigma), &q)| {
                        measured.powi(i32::from(data.exafs.kweight)) * q / sigma
                    })
                    .collect();
                let index = CurveIndex::for_grid(k, None);
                Some(calculator.pool.install(|| {
                    sites
                        .par_iter()
                        .map(|site| {
                            check()?;
                            let selected =
                                ::refeff::core::execution::with_control(control.clone(), || {
                                    site.important_paths(
                                        calculator,
                                        &structures[site.structure].configuration,
                                        movable,
                                        &weights,
                                        &index,
                                    )
                                })?;
                            work.advance(1);
                            Ok(selected)
                        })
                        .collect::<Result<Vec<_>, RmcError>>()
                })?)
            } else {
                None
            };
            let work = calculator
                .monitor
                .gradient_work(GradientActivity::Derivatives {
                    scanned: 0,
                    sites: sites.len(),
                    calculations: 0,
                });
            let mut visits = 0;
            for (site_index, site) in sites.into_iter().enumerate() {
                check()?;
                let config = &structures[site.structure].configuration;
                for (path_index, path) in site.catalogue.paths().iter().enumerate() {
                    if path.scatterers.len() < 2 {
                        continue;
                    }
                    let length = path.half_length(config)?;
                    if length > site.catalogue.settings().radius {
                        continue;
                    }
                    let center = site.first_atom + path.absorber;
                    let moving_center = movable[center];
                    // Each row is relative to the central atom. A visit to
                    // any image of that atom remains fixed. All visits to
                    // another physical atom must move together.
                    let mut masks = [(0usize, 0u8); 5];
                    let mut count = 0;
                    for (i, vertex) in path.scatterers.iter().enumerate() {
                        let atom = site.first_atom + vertex.atom;
                        if atom == center || (!movable[atom] && !moving_center) {
                            continue;
                        }
                        // Fixed neighbors may share a probe when only the
                        // opposite derivative on the absorber is needed.
                        let group = if movable[atom] { atom } else { center };
                        let slot = masks[..count]
                            .iter()
                            .position(|&(a, _)| a == group)
                            .unwrap_or_else(|| {
                                masks[count].0 = group;
                                count += 1;
                                count - 1
                            });
                        masks[slot].1 |= 1 << i;
                    }
                    if count == 0 {
                        continue;
                    }
                    if (self.mode == GradientPaths::SingleAndDouble && path.scatterers.len() > 2)
                        || selected
                            .as_ref()
                            .is_some_and(|keep| !keep[site_index][path_index])
                    {
                        result.skipped += 1;
                        continue;
                    }
                    let (mut geometry, reversed) =
                        site.context.derivative_geometry(path, config, length)?;
                    if reversed {
                        for (_, mask) in &mut masks[..count] {
                            *mask = mask.reverse_bits() >> (8 - path.scatterers.len());
                        }
                    }
                    let mut frame = geometry.triangle_frame();
                    if frame.is_some_and(|(_, groups)| {
                        masks[..count].iter().any(|&(_, mask)| {
                            groups.iter().any(|&g| mask & g != 0 && mask & g != g)
                        })
                    }) {
                        // Coincident but independently moving sites cannot
                        // use a common displacement of all visits.
                        geometry = site.context.derivative_geometry(path, config, length)?.0;
                        frame = None;
                    }
                    let geometry = Arc::new(geometry);
                    let key = geometry.probe_key();
                    result.paths += 1;
                    for &(atom, mask) in &masks[..count] {
                        let (axes, mapping) = if let Some(([first, second], groups)) = frame {
                            let matrix = if mask == groups[0] {
                                first
                            } else if mask == groups[1] {
                                second
                            } else {
                                first + second
                            };
                            (ProbeAxes::Triangle(groups), matrix)
                        } else {
                            (ProbeAxes::Cartesian(mask), Matrix3::identity())
                        };
                        let index = *lookup.entry((Arc::clone(&key), axes)).or_insert_with(|| {
                            jobs.push(Probe {
                                context: &site.context,
                                geometry: Arc::clone(&geometry),
                                axes,
                                terms: Vec::new(),
                            });
                            jobs.len() - 1
                        });
                        let scatterer = (atom != center).then_some((atom, site.weight));
                        let absorber = moving_center.then_some((center, -site.weight));
                        for (target, factor) in scatterer.into_iter().chain(absorber) {
                            if let std::collections::btree_map::Entry::Vacant(entry) =
                                raw.entry(target)
                            {
                                let bytes = size_of::<CoordinateResponse>()
                                    + 3 * columns.len().max(k.len()) * size_of::<f64>();
                                require(bytes <= remaining,
                                    "multiple-scattering derivatives exceed max_table_bytes. Reduce the path radius or increase the gradient table budget")?;
                                remaining -= bytes;
                                entry.insert(std::array::from_fn(|_| vec![0.; k.len()]));
                            }
                            jobs[index].terms.push((target, mapping * factor));
                        }
                        visits += 1;
                        // Bound geometry keys and atom mappings separately
                        // from the response buffers above.
                        if jobs.len() >= 16_384 || visits >= 65_536 {
                            flush(&mut jobs, &mut raw, &work)?;
                            lookup.clear();
                            visits = 0;
                        }
                    }
                }
                work.site_scanned();
            }
            flush(&mut jobs, &mut raw, &work)?;
            for (atom, mut axes) in raw {
                check()?;
                for values in &mut axes {
                    *values = prepared.objectives[d].gradient_projection(&data.exafs, values)?;
                }
                result.rows.push(CoordinateResponse {
                    atom,
                    first: columns.start,
                    axes,
                });
            }
        }
        check()?;
        Ok(result)
    }
}
