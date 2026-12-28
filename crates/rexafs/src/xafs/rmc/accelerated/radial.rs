//! Tabulate varying pairs and retain the requested multiple-scattering sites.
use super::*;
use ::refeff::exafs_gradient::{RadialTable, ScatteringPair, SingleScatteringModel};
use std::ops::Range;

struct Response {
    context: Arc<PreparedRefeffContext>,
    element: u8,
    dataset: usize,
    lower: f64,
    upper: f64,
}

impl PreparedRefeffCalculator {
    pub(in crate::xafs::rmc) fn radial_model(
        &mut self,
        session: &RmcSession,
        anchor: &EnsembleState,
        movable: &mut [bool],
        limits: &[f64],
        report: &mut GradientReport,
        deadline: Instant,
    ) -> Result<(SingleScatteringModel, Vec<f64>, MultiplePlan), RmcError> {
        let (problem, settings, prepared, _) = session.audit_context();
        require(
            self.settings.basis == ScatteringBasis::Exact
                && self.settings.moments.is_none()
                && self.settings.adaptive.is_none(),
            "gradient fitting requires exact prepared paths with no basis or moment approximation",
        )?;
        require(
            self.references
                .iter()
                .eq(problem.structures.iter().map(|s| &s.configuration)),
            "the gradient and prepared calculator need the same reference coordinates",
        )?;
        let cutoff = self.settings.catalogue.radius;
        // Pairs and triangles must use the same theoretical k. The measured
        // grid, Fourier projection and displacement reference never change.
        let grids = if anchor.delta_e0.is_empty() {
            prepared.grids.clone()
        } else {
            problem
                .datasets
                .iter()
                .zip(&anchor.delta_e0)
                .map(|(data, &shift)| engine::grid_at_shift(&data.exafs.k, shift))
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut residual = Vec::new();
        let mut columns: Vec<Range<usize>> = Vec::new();
        let mut responses: Vec<Response> = Vec::new();
        let minimum = settings
            .constraints
            .pairs
            .iter()
            .map(|p| p.minimum)
            .fold(settings.moves.min_distance, f64::min);
        let mut pairs = Vec::new();
        let mut sites = Vec::new();
        for (d, data) in problem.datasets.iter().enumerate() {
            let mut environments = HashMap::new();
            require(
                data.refeff
                    .as_ref()
                    .unwrap_or(&self.options)
                    .polarization
                    .is_none(),
                "radial gradient fitting requires unpolarized EXAFS",
            )?;
            // Stack whitened dataset residuals. The squared norm is the
            // spectral objective, including each dataset's normalization.
            let first = residual.len();
            residual.extend(
                prepared.objectives[d]
                    .gradient_residual(&data.exafs, &anchor.evaluation.datasets[d].chi)?,
            );
            columns.push(first..residual.len());
            let mut first_atom = 0;
            for (s, structure) in problem.structures.iter().enumerate() {
                let c = &structure.configuration;
                let absorbers = &prepared.absorbers[d][s];
                let weight = data.exafs.s02 * structure.weight / absorbers.len() as f64;
                for &absorber in absorbers {
                    check_control(Some((&self.cancellation, deadline)))?;
                    let request = CalculationRequest {
                        structure: s,
                        configuration: c,
                        absorber,
                        edge: data.exafs.edge,
                        k: &grids[d],
                        options: data.refeff.as_ref(),
                        paths: false,
                    };
                    let key = self.key(request)?;
                    self.ensure(&key, request)?;
                    let site = &self.contexts[&key];
                    if report.settings.paths != GradientPaths::Single
                        && self.settings.catalogue.max_legs > 2
                        && weight != 0.
                    {
                        sites.push(multiple::DerivativeSite {
                            key,
                            dataset: d,
                            structure: s,
                            first_atom,
                            weight,
                            context: Arc::clone(&site.context),
                            catalogue: Arc::clone(&site.catalogue),
                        });
                    }
                    let indices = environments
                        .entry(site.context.identity().to_owned())
                        .or_insert_with(HashMap::new);
                    let i = first_atom + absorber;
                    for path in site.catalogue.paths() {
                        let [vertex] = path.scatterers.as_slice() else {
                            continue;
                        };
                        let j = first_atom + vertex.atom;
                        // Rigid pairs, including self-images, cancel in the
                        // difference between the reference and trial signals.
                        if i == j || (!movable[i] && !movable[j]) || weight == 0. {
                            continue;
                        }
                        let r = distance(c.atoms[absorber].position, vertex.position(c)?);
                        let reach = limits[i] + limits[j];
                        if r > cutoff + reach || minimum > cutoff {
                            continue;
                        }
                        let offset = vertex.offset(c);
                        let element = c.atoms[vertex.atom].atomic_number;
                        // Equal atomic numbers alone do not imply equal
                        // potentials. The identity covers phase and GENFMT inputs.
                        let table = *indices.entry(element).or_insert_with(|| {
                            responses.push(Response {
                                context: Arc::clone(&site.context),
                                element,
                                dataset: d,
                                lower: cutoff,
                                upper: 0.,
                            });
                            responses.len() - 1
                        });
                        let response = &mut responses[table];
                        // Allow rounding at the ends of the reachable interval.
                        // The most permissive hard exclusion bounds every
                        // allowed pair from below, even for a very loose D.
                        response.lower = response
                            .lower
                            .min((r - reach - 1e-8).max(minimum * (1. - 1e-8)));
                        response.upper = response.upper.max((r + reach + 1e-8).min(cutoff));
                        pairs.push(ScatteringPair {
                            absorber: i,
                            scatterer: j,
                            offset,
                            table,
                            weight,
                        });
                    }
                }
                first_atom += c.atoms.len();
            }
        }
        require(
            !pairs.is_empty(),
            "no varying single-scattering pairs can reach the chosen radius",
        )?;
        report.pairs = pairs.len();
        report.tables = responses.len();
        // A symmetry trial must not displace sites that cannot affect the
        // projected spectrum, such as remote atoms and zero-weight components.
        let mut active = vec![false; movable.len()];
        for pair in &pairs {
            active[pair.absorber] = true;
            active[pair.scatterer] = true;
        }
        for (free, used) in movable.iter_mut().zip(active) {
            *free &= used;
        }
        let mut tables = Vec::with_capacity(responses.len());
        let mut remaining_bytes = report.settings.max_table_bytes;
        let numerical =
            |e: ::refeff::exafs_gradient::GradientError| RmcError::Calculator(e.to_string());
        let mut plans = Vec::with_capacity(responses.len());
        for response in responses {
            let row_bytes =
                size_of::<Vec<f64>>() + columns[response.dataset].len() * size_of::<f64>();
            let intervals = (((response.upper - response.lower) / report.settings.radial_step)
                .ceil() as usize)
                .max(3);
            require(
                intervals < remaining_bytes / row_bytes,
                "gradient tables exceed max_table_bytes. Choose fewer absorbing environments or a larger table budget",
            )?;
            report.radial_samples += intervals + 1;
            remaining_bytes -= (intervals + 1) * row_bytes;
            plans.push((response, intervals));
        }
        let work = self.monitor.gradient_work(GradientActivity::Radial {
            samples: 0,
            total: report.radial_samples,
        });
        for (response, intervals) in plans {
            let Response {
                context,
                element,
                dataset: d,
                lower,
                upper,
            } = response;
            let rows = self.pool.install(|| {
                (0..=intervals)
                    .into_par_iter()
                    .map(|i| {
                        check_control(Some((&self.cancellation, deadline)))?;
                        let radius = lower + (upper - lower) * (i as f64 / intervals as f64);
                        let chi = context.sample_radial(element, radius, &grids[d])?;
                        let row = prepared.objectives[d]
                            .gradient_projection(&problem.datasets[d].exafs, &chi)?;
                        work.advance(1);
                        Ok(row)
                    })
                    .collect::<Result<Vec<_>, RmcError>>()
            })?;
            check_control(Some((&self.cancellation, deadline)))?;
            tables.push(
                RadialTable::new(lower, upper, rows)
                    .and_then(|t| t.with_output_columns(columns[d].start, residual.len()))
                    .map_err(numerical)?,
            );
        }
        let model = SingleScatteringModel::new(movable.len(), tables, pairs).map_err(numerical)?;
        Ok((
            model,
            residual,
            MultiplePlan {
                mode: report.settings.paths,
                grids,
                sites,
                columns,
                remaining_bytes,
            },
        ))
    }
}
