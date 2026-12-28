//! Typed ReFEFF GENFMT adapter. ReFEFF's public core/I/O APIs own the scattering
//! physics; this module avoids repeated file handoffs after electronic setup.
use super::*;
use ::refeff::{core, io, ArtifactSelection};
use ndarray::{Array1, Array2};
use num_complex::Complex64;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, Weak};

fn backend(e: impl std::fmt::Display) -> RmcError {
    RmcError::Calculator(e.to_string())
}

/// ReFEFF amplitude and phase for one explicit path, with degeneracy and S₀²
/// equal to one and no additional Debye–Waller factor. Added in 0.2.10. Amplitude already includes reference-path propagation losses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PathScattering {
    /// Source wave numbers, in Å⁻¹, strictly increasing.
    pub k: Vec<f64>,
    /// Dimensionless amplitude on the source grid.
    pub amplitude: Vec<f64>,
    /// Unwrapped phase in radians, excluding `2*k*half_length`.
    pub phase: Vec<f64>,
    /// Reference half-path length in Å.
    pub half_length: f64,
}
impl PathScattering {
    /// Evaluate the ReFEFF path on a requested increasing k grid in Å⁻¹. Uses
    /// ReFEFF's linear `terp1` amplitude/phase interpolation onto its 0.05 Å⁻¹
    /// output grid, then the RMC calculator's linear resampling. This matches
    /// ordinary EXAFS FF2X without S₀², energy corrections or extra damping.
    /// Typed values avoid the pipeline's text/PAD rounding; expect small rounding
    /// differences, not bitwise equality. Extrapolation is rejected.
    pub fn sample(&self, k: &[f64]) -> Result<Vec<f64>, RmcError> {
        self.sample_length(k, self.half_length)
    }
    pub(super) fn sample_length(&self, k: &[f64], length: f64) -> Result<Vec<f64>, RmcError> {
        self.table()?.sample(k, length)
    }
    fn validate(&self) -> Result<(), RmcError> {
        require(
            self.k.len() >= 2
                && self.k.len() == self.amplitude.len()
                && self.k.len() == self.phase.len()
                && self.k.windows(2).all(|v| v[1] > v[0])
                && self
                    .k
                    .iter()
                    .chain(&self.amplitude)
                    .chain(&self.phase)
                    .all(|v| v.is_finite())
                && self.half_length.is_finite()
                && self.half_length > 0.,
            "invalid path scattering table",
        )
    }
    pub(super) fn table(&self) -> Result<PathTable, RmcError> {
        self.validate()?;
        let grid = output_grid(&self.k)?;
        let amplitude = grid
            .iter()
            .map(|&q| core::terp1(&self.k, &self.amplitude, q).map_err(backend))
            .collect::<Result<Vec<_>, _>>()?;
        let phase = grid
            .iter()
            .map(|&q| core::terp1(&self.k, &self.phase, q).map_err(backend))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(PathTable {
            grid,
            amplitude,
            phase,
        })
    }
}

fn output_grid(k: &[f64]) -> Result<Vec<f64>, RmcError> {
    let start = (k[0] / 0.05).trunc() as i64 + i64::from(k[0] > 0.);
    let count = ((k[k.len() - 1] - start as f64 * 0.05) / 0.05 + 1e-3).floor() as usize + 1;
    require(count <= 10000, "path output grid exceeds 10000 points")?;
    Ok((0..count)
        .map(|i| (start + i as i64) as f64 * 0.05)
        .collect())
}

// The electronic state fixes both the GENFMT grid and the 0.05 Å⁻¹ FF2X
// grid. Share the interval search across paths, keeping the multiplication
// before the division exactly as in refeff::core::terp1.
struct OutputSampling {
    grid: Vec<f64>,
    intervals: Vec<(usize, f64, f64)>,
}

impl OutputSampling {
    fn new(k: &[f64]) -> Result<Self, RmcError> {
        let grid = output_grid(k)?;
        let intervals = grid
            .iter()
            .map(|&q| {
                let i = core::locate_below(q, k).saturating_sub(1).min(k.len() - 2);
                (i, q - k[i], k[i + 1] - k[i])
            })
            .collect();
        Ok(Self { grid, intervals })
    }

    fn sample(&self, path: &PathScattering, k: &[f64]) -> Result<Vec<f64>, RmcError> {
        path.validate()?;
        validate_sampling(k, path.half_length)?;
        let chi: Vec<_> = self
            .grid
            .iter()
            .zip(&self.intervals)
            .map(|(&q, &(i, dx, width))| {
                let lerp = |y: &[f64]| y[i] + dx * (y[i + 1] - y[i]) / width;
                lerp(&path.amplitude) * (2. * q * path.half_length + lerp(&path.phase)).sin()
            })
            .collect();
        super::refeff::interpolate(&self.grid, &chi, k)
    }
}

fn validate_sampling(k: &[f64], length: f64) -> Result<(), RmcError> {
    require(
        k.len() >= 2
            && k.iter().all(|v| v.is_finite())
            && k.windows(2).all(|v| v[1] > v[0])
            && length.is_finite()
            && length > 0.,
        "invalid path sampling grid or length",
    )
}

pub(super) struct PathTable {
    pub grid: Vec<f64>,
    pub amplitude: Vec<f64>,
    pub phase: Vec<f64>,
}
impl PathTable {
    pub fn sample_group(
        &self,
        k: &[f64],
        lengths: &[f64],
        settings: &MomentSettings,
    ) -> Result<Vec<f64>, RmcError> {
        let expansion = PathMomentExpansion::new(lengths, settings.clone())?;
        let chi = self
            .grid
            .iter()
            .zip(&self.amplitude)
            .zip(&self.phase)
            .map(|((&q, &a), &p)| {
                Ok(a * (expansion.evaluate(q)?.sum * Complex64::from_polar(1., p)).im)
            })
            .collect::<Result<Vec<_>, RmcError>>()?;
        super::refeff::interpolate(&self.grid, &chi, k)
    }
    pub fn sample(&self, k: &[f64], length: f64) -> Result<Vec<f64>, RmcError> {
        validate_sampling(k, length)?;
        let chi: Vec<_> = self
            .grid
            .iter()
            .zip(&self.amplitude)
            .zip(&self.phase)
            .map(|((&q, &a), &p)| a * (2. * q * length + p).sin())
            .collect();
        super::refeff::interpolate(&self.grid, &chi, k)
    }
}

/// Immutable electronic/scattering context prepared at one explicit reference
/// absorber. Potentials, phase tensors, radial factors and transition tables are
/// held in memory. Each subsequent path uses ReFEFF's public GENFMT kernels;
/// it does not rerun atomic/POT/XSPH/PATH or use temporary files. This is a
/// pinned-electronic-state approximation, separate from any shared-path basis.
/// Ordinary EXAFS and linear polarization are supported, with S₀²=1 and no
/// extra disorder damping. See `doc/rmc-acceleration.md` (since 0.2.10).
pub struct PreparedRefeffContext {
    reference: Configuration,
    absorber: usize,
    options: RefeffOptions,
    electronic: Arc<ElectronicContext>,
}
struct ElectronicContext {
    #[cfg(test)]
    genfmt: io::GenfmtInput,
    #[cfg(test)]
    phase: io::PhaseBinData,
    global: io::GlobalInput,
    spin: i32,
    active_spins: usize,
    available_spins: usize,
    initial_l: usize,
    main_energies: usize,
    output_k: Vec<f64>,
    sampling: OutputSampling,
    path_plan: io::GenfmtOrdinaryPathPlan,
    evaluator: core::GenfmtOrdinaryPathEvaluator,
    edge_start: usize,
    potentials: BTreeMap<u8, usize>,
    identity: String,
    stats: RefeffCacheStats,
}

impl ElectronicContext {
    // ReFEFF 0.6.0 pads both magnetic axes of the transition matrix to ±4.
    // Its driver sets ilinit to the core orbital angular momentum plus one.
    // The terminating matrix uses only the first group of angular channels
    // (the initial lambda prefix), whose magnetic indices m satisfy |m| ≤ ilinit.
    // The rotation offset also bounds |m| for every channel on this path.
    // For example, an unpolarized order-two M4 or M5 multiple-scattering path
    // has rotations through |m| = 2 while ilinit = 3. Requesting the unused
    // ±3 entries would index beyond the rotations. Limit only the output
    // magnetic axes, preserving all spin, transition and scattering channels.
    // https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-io/src/phase_bin/genfmt.rs#L562-L584
    // https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/lambda.rs#L42-L53
    // https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/path.rs#L98-L116
    // https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/trace.rs#L506-L514
    // https://github.com/Ameyanagi/refeff/blob/6b553e8fbd683fd088d6b6572708275c7a01dbef/crates/refeff-core/src/genfmt/matrices.rs#L883-L901
    fn transition_matrices(
        &self,
        setup: &core::GenfmtPathSetup,
    ) -> Result<core::GenfmtOrdinaryTransitionMatrices, RmcError> {
        let b = self.path_plan.transition_b_matrix();
        let rotations = setup
            .rotations
            .transition_rotations(setup.angles.eta_values.view(), self.global.control.ipol > 0)
            .map_err(backend)?;
        core::genfmt_ordinary_transition_matrices(core::GenfmtOrdinaryTransitionMatricesInput {
            spin_selector: self.global.control.ispin,
            active_spin_channel_count: self.active_spins,
            available_spin_channels: self.available_spins,
            transition_angular_momenta: ndarray::ArrayView1::from(&b.orbital_momenta[..]),
            transition_b_matrix: b.matrix.view(),
            transition_magnetic_offset: b.l_offset,
            initial_l: self.initial_l,
            magnetic_limit: self.initial_l.min(setup.rotations.rotation_magnetic_offset),
            rotation_magnetic_offset: setup.rotations.rotation_magnetic_offset,
            rotations,
        })
        .map_err(backend)
    }
}

fn prepare_evaluator(
    setup: &core::GenfmtDriverSetup,
    phase: &io::PhaseBinData,
    plan: &io::GenfmtOrdinaryPathPlan,
    tables: &io::PhaseBinGenfmtData,
) -> Result<core::GenfmtOrdinaryPathEvaluator, RmcError> {
    let radial = io::genfmt_ordinary_spin_radial_factors_from_phase(phase).map_err(backend)?;
    let legendre = io::genfmt_core_legendre_normalization_from_feff_dims().map_err(backend)?;
    core::GenfmtOrdinaryPathEvaluator::new(core::GenfmtOrdinaryPathEvaluatorInput {
        driver_setup: setup,
        angular_limits: tables.angular_limits.view(),
        spin_phase_shifts: tables.spin_phase_shifts.view(),
        signed_angular_offset: tables.signed_angular_offset,
        momentum_zero_epsilon: 1e-16,
        xnlm: legendre.view(),
        transition_angular_momenta: ndarray::ArrayView1::from(
            &plan.transition_b_matrix().orbital_momenta[..],
        ),
        spin_radial_factors: radial.view(),
    })
    .map_err(backend)
}

// All lookups use one sampling grid and the calculator keeps each electronic
// context alive. Weak entries never retain an evicted curve. Only workers
// evaluating the same key wait for one another's serial GENFMT calculation.
const MAX_SHARED_CURVES: usize = 16_384;
type CurveSlot = Arc<Mutex<Weak<Vec<f64>>>>;
pub(super) struct CurveIndex {
    pub k: Arc<[f64]>,
    entries: Mutex<HashMap<ExactPathKey, CurveSlot>>,
}

impl CurveIndex {
    pub fn for_grid(k: &[f64], previous: Option<Self>) -> Self {
        if let Some(mut index) = previous {
            // Start fresh once the index fills so long runs can keep sharing
            // new paths without any unbounded growth or per-move scans.
            let count = index
                .entries
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .len();
            if count < MAX_SHARED_CURVES
                && k.len() == index.k.len()
                && k.iter()
                    .zip(index.k.iter())
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            {
                return index;
            }
        }
        Self {
            k: Arc::from(k),
            entries: Mutex::default(),
        }
    }
}

#[derive(Eq, PartialEq, Hash)]
struct ExactPathKey {
    electronics: usize,
    potentials: Vec<usize>,
    geometry: Vec<u64>,
}

impl PreparedRefeffContext {
    // Use every geometry input to ReFEFF's ordinary GENFMT kernel after
    // canonicalization. Its effective length comes from these Bohr leg lengths.
    // The ordered potentials fix the number of legs. The electronic context
    // fixes the polarization, including the extra rotation and both end angles.
    fn exact_key(&self, path: &io::PathsDatGenfmtPath) -> Result<ExactPathKey, RmcError> {
        let angles = core::path_rotation_angles(core::PathRotationInput {
            positions: path.positions_bohr.view(),
            polarized: self.electronic.global.control.ipol > 0,
        })
        .map_err(backend)?;
        Ok(ExactPathKey {
            electronics: Arc::as_ptr(&self.electronic).addr(),
            potentials: path.potential_indices.to_vec(),
            geometry: angles
                .leg_lengths
                .iter()
                .chain(&angles.beta_angles)
                .chain(&angles.eta_values)
                .map(|x| x.to_bits())
                .collect(),
        })
    }

    // The catalogue has already validated the absorber, topology, leg count
    // and displacement envelope. Return whether a sampled curve was reused.
    pub(super) fn sample_catalogue_path(
        &self,
        path: &ScatteringPath,
        c: &Configuration,
        length: f64,
        k: &[f64],
        curves: Option<&CurveIndex>,
    ) -> Result<(Arc<Vec<f64>>, bool), RmcError> {
        let data = self.path_data(path, c, length)?;
        let slot = if let Some(index) = curves {
            let key = self.exact_key(&data)?;
            let mut entries = index.entries.lock().unwrap_or_else(|e| e.into_inner());
            if entries.len() < MAX_SHARED_CURVES {
                Some(Arc::clone(entries.entry(key).or_default()))
            } else {
                entries.get(&key).cloned()
            }
        } else {
            None
        };
        // The map lock is released before the serial ReFEFF calculation.
        let entry = slot
            .as_ref()
            .map(|s| s.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(chi) = entry.as_ref().and_then(|weak| weak.upgrade()) {
            return Ok((chi, true));
        }
        let chi = Arc::new(
            self.electronic
                .sampling
                .sample(&self.scattering_data(data)?, k)?,
        );
        if let Some(mut weak) = entry {
            *weak = Arc::downgrade(&chi);
        }
        Ok((chi, false))
    }

    /// Run electronic setup once. Copies the reference and settings; failed
    /// setup returns an error. FEFF's path amplitude criteria are deliberately
    /// disabled for explicit-path evaluation, so weak paths are not lost through
    /// trial-dependent screening. The caller owns catalogue truncation limits.
    pub fn prepare(
        reference: Configuration,
        absorber: usize,
        edge: Edge,
        options: RefeffOptions,
    ) -> Result<Self, RmcError> {
        Self::prepare_controlled(
            reference,
            absorber,
            edge,
            options,
            ::refeff::CancellationToken::default(),
        )
    }
    pub(super) fn prepare_controlled(
        reference: Configuration,
        absorber: usize,
        edge: Edge,
        options: RefeffOptions,
        cancellation: ::refeff::CancellationToken,
    ) -> Result<Self, RmcError> {
        let input = RefeffCalculator::new(options.clone())?
            .input_for(&reference, absorber, edge)?
            .replace("CONTROL 1 1 1 1 1 1", "CONTROL 1 1 1 0 0 0");
        Self::prepare_input(reference, absorber, options, input, cancellation)
    }

    /// Canonicalize only the scatterer row order, at the existing 12-decimal
    /// input precision. Keep the absorbing atom first and all other cards exact.
    /// No rotations, distance bins or approximate environment matching are used.
    /// ReFEFF subsequently sorts by distance. This changes its tie ordering and
    /// can change the representative atom for a potential with tied nearest sites;
    /// callers therefore record this mode in the scientific calculator identity.
    pub(super) fn canonical_input(
        reference: &Configuration,
        absorber: usize,
        edge: Edge,
        options: &RefeffOptions,
    ) -> Result<String, RmcError> {
        let input = RefeffCalculator::new(options.clone())?
            .input_for(reference, absorber, edge)?
            .replace("CONTROL 1 1 1 1 1 1", "CONTROL 1 1 1 0 0 0");
        let (cards, atoms) = input
            .split_once("ATOMS\n")
            .ok_or_else(|| backend("missing ATOMS"))?;
        let mut rows = atoms.lines();
        let central = rows.next().ok_or_else(|| backend("missing absorber"))?;
        let mut scatterers: Vec<_> = rows.take_while(|row| *row != "END").collect();
        scatterers.sort_unstable();
        Ok(format!(
            "{cards}ATOMS\n{central}\n{}\nEND\n",
            scatterers.join("\n")
        ))
    }

    /// The caller must have matched the complete canonical input and options.
    /// Keep this site's topology for path validation; share only immutable data.
    pub(super) fn with_equivalent_input(
        &self,
        reference: Configuration,
        absorber: usize,
        options: RefeffOptions,
    ) -> Self {
        Self {
            reference,
            absorber,
            options,
            electronic: Arc::clone(&self.electronic),
        }
    }

    pub(super) fn prepare_input(
        reference: Configuration,
        absorber: usize,
        options: RefeffOptions,
        input: String,
        cancellation: ::refeff::CancellationToken,
    ) -> Result<Self, RmcError> {
        let mut calculator = RefeffCalculator::new(options.clone())?;
        calculator.set_cancellation(cancellation);
        let selected = ["phase.bin", "global.inp", "genfmt.inp", "ff2x.inp"];
        let result = calculator.run_pipeline(
            input,
            &options,
            ArtifactSelection::Paths(selected.iter().map(std::path::PathBuf::from).collect()),
            None,
        )?;
        let text = |name: &str| -> Result<&str, RmcError> {
            std::str::from_utf8(
                result
                    .artifacts
                    .get(name)
                    .ok_or_else(|| backend(format!("prepared context missing {name}")))?,
            )
            .map_err(backend)
        };
        let phase = io::phase_bin::parse_phase_bin(text("phase.bin")?).map_err(backend)?;
        let global =
            io::GlobalInput::parse_str("global.inp", text("global.inp")?).map_err(backend)?;
        let mut genfmt =
            io::GenfmtInput::parse_str("genfmt.inp", text("genfmt.inp")?).map_err(backend)?;
        let ff2x = io::Ff2xInput::parse_str("ff2x.inp", text("ff2x.inp")?).map_err(backend)?;
        require(
            global.control.do_nrixs == 0
                && ff2x.control.mbconv == 0
                && ff2x.corrections.vrcorr == 0.
                && ff2x.corrections.vicorr == 0.
                && ff2x.corrections.s02 == 1.
                && ff2x.debye.sig2g == 0.
                && ff2x.debye.tk <= 1e-3,
            "prepared context supports ordinary EXAFS without extra corrections/damping",
        )?;
        genfmt.control.critcw = 0.;
        let tables = phase.to_genfmt_data().map_err(backend)?;
        let mut setup =
            io::genfmt_driver_setup_from_handoffs("refeff-rust", &genfmt, &global, &phase)
                .map_err(backend)?;
        // Keep the complete contour for electronic preparation. GENFMT evaluates
        // energies independently and unwraps phases forwards. The returned EXAFS
        // curve ends at the first non-increasing k, and path importance still
        // needs every main energy. Later contour points affect neither result.
        let grid = &setup.header.wave_numbers;
        let n = grid
            .windows(2)
            .into_iter()
            .position(|w| w[1] <= w[0])
            .map_or(grid.len(), |i| i + 1);
        require(n >= 2, "prepared phase has no increasing EXAFS grid")?;
        let output_k: Vec<_> = grid
            .iter()
            .take(n)
            .map(|v| v / core::FEFF_BOHR_ANGSTROM)
            .collect();
        let end = n.max(phase.main_energy_count);
        let spin = &mut setup.spin_momentum_grid;
        if end < spin.complex_momenta.nrows() {
            let prefix = ndarray::Slice::from(..end);
            spin.complex_momenta
                .slice_axis_inplace(ndarray::Axis(0), prefix);
            spin.complex_momentum_magnitudes
                .slice_axis_inplace(ndarray::Axis(0), prefix);
            spin.wave_numbers
                .slice_axis_inplace(ndarray::Axis(0), prefix);
        }
        // Angular limits and transition parameters depend on the pinned
        // electronic inputs. Only the path geometry changes in a trial.
        let path_plan =
            io::GenfmtOrdinaryPathPlan::new(&genfmt, &global, &phase).map_err(backend)?;
        let evaluator = prepare_evaluator(&setup, &phase, &path_plan, &tables)?;
        let spin = if phase.spin_count > 1 {
            global.control.ispin.abs()
        } else {
            global.control.ispin
        };
        let edge_start = io::genfmt_edge_start_index_from_phase(&phase).map_err(backend)?;
        let potentials = tables
            .atomic_numbers
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, &z)| (z as u8, i))
            .collect();
        let mut digest = Sha256::new();
        digest.update(text("phase.bin")?);
        digest.update(text("global.inp")?);
        digest.update(text("genfmt.inp")?);
        let hash: String = digest
            .finalize()
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect();
        let identity = format!("refeff-{REFEFF_VERSION}/typed-path-v1/{hash}");
        let mut stats = calculator.stats();
        stats.full_calculations = 1;
        Ok(Self {
            reference,
            absorber,
            options,
            electronic: Arc::new(ElectronicContext {
                #[cfg(test)]
                genfmt,
                global,
                spin,
                active_spins: setup.spin_channel_count,
                available_spins: phase.spin_count,
                initial_l: usize::try_from(setup.header.initial_angular_momentum)
                    .map_err(backend)?,
                main_energies: phase.main_energy_count,
                #[cfg(test)]
                phase,
                sampling: OutputSampling::new(&output_k)?,
                output_k,
                path_plan,
                evaluator,
                edge_start,
                potentials,
                identity,
                stats,
            }),
        })
    }
    /// Fixed phase/polarization identity for safe sharing of numerical path tables.
    pub fn identity(&self) -> &str {
        &self.electronic.identity
    }
    /// Work and stage timings for the single electronic setup.
    pub fn setup_stats(&self) -> &RefeffCacheStats {
        &self.electronic.stats
    }
    /// Borrow the fixed electronic reference geometry.
    pub fn reference(&self) -> &Configuration {
        &self.reference
    }
    /// Borrow the options used for electronic setup.
    pub fn options(&self) -> &RefeffOptions {
        &self.options
    }
    // For an orientational average the direction of a two-leg path is immaterial.
    // Construct it on the x axis without modifying an atom or its periodic images.
    pub(super) fn sample_radial(
        &self,
        element: u8,
        distance: f64,
        k: &[f64],
    ) -> Result<Vec<f64>, RmcError> {
        let potential = *self
            .electronic
            .potentials
            .get(&element)
            .ok_or_else(|| backend(format!(
                "no reference potential for scatterer Z={element} in the gradient displacement envelope. Increase cluster_radius to cover path_radius plus twice the displacement limit"
            )))?;
        let r = distance / core::FEFF_BOHR_ANGSTROM;
        let path = self.scattering_data(io::PathsDatGenfmtPath {
            index: 1,
            degeneracy: 1.,
            effective_half_path_length_bohr: r,
            potential_indices: Array1::from_vec(vec![potential, 0]),
            positions_bohr: ndarray::arr2(&[[r, 0., 0.], [0., 0., 0.]]),
        })?;
        self.electronic.sampling.sample(&path, k)
    }
    /// Evaluate an explicit path's scattering table using current geometry and
    /// the prepared phase shifts. This operation is thread-safe and independent
    /// of call order. Species/order/cell and central absorber must match setup.
    /// No path-radius or displacement screening is applied here; catalogues enforce it.
    pub fn scattering(
        &self,
        path: &ScatteringPath,
        c: &Configuration,
    ) -> Result<PathScattering, RmcError> {
        require(
            path.absorber == self.absorber
                && c.cell == self.reference.cell
                && c.atoms.len() == self.reference.atoms.len()
                && c.atoms
                    .iter()
                    .zip(&self.reference.atoms)
                    .all(|(a, b)| a.atomic_number == b.atomic_number),
            "prepared path changed electronic reference topology/absorber",
        )?;
        require(
            (1..=5).contains(&path.scatterers.len()),
            "prepared path requires 2..=6 legs",
        )?;
        self.scattering_data(self.path_data(path, c, path.half_length(c)?)?)
    }
    fn path_data(
        &self,
        path: &ScatteringPath,
        c: &Configuration,
        length: f64,
    ) -> Result<io::PathsDatGenfmtPath, RmcError> {
        let positions = path.positions(c)?;
        let origin = positions[0];
        let mut potentials = Vec::with_capacity(path.scatterers.len() + 1);
        for vertex in &path.scatterers {
            potentials.push(if vertex.atom == self.absorber && vertex.image == [0; 3] {
                0
            } else {
                *self
                    .electronic
                    .potentials
                    .get(&c.atoms[vertex.atom].atomic_number)
                    .ok_or_else(|| backend("path species absent from prepared potentials"))?
            });
        }
        potentials.push(0);
        let positions_bohr = Array2::from_shape_vec(
            (potentials.len(), 3),
            positions
                .iter()
                .skip(1)
                .flat_map(|p| (0..3).map(move |i| (p[i] - origin[i]) / core::FEFF_BOHR_ANGSTROM))
                .collect(),
        )
        .map_err(backend)?;
        require(
            positions_bohr.iter().all(|v| v.is_finite()),
            "nonfinite explicit path coordinates",
        )?;
        let mut path_data = io::PathsDatGenfmtPath {
            index: 1,
            degeneracy: 1.,
            effective_half_path_length_bohr: length / core::FEFF_BOHR_ANGSTROM,
            potential_indices: Array1::from_vec(potentials),
            positions_bohr,
        };
        self.canonicalize(&mut path_data)?;
        Ok(path_data)
    }
    // ReFEFF's path search chooses one canonical time direction before GENFMT.
    // The two raw directions differ numerically in the backend; evaluating both
    // would disagree with its canonical-direction/degeneracy convention.
    fn canonicalize(&self, path: &mut io::PathsDatGenfmtPath) -> Result<(), RmcError> {
        let count = path.potential_indices.len();
        let mut positions = Array2::<f64>::zeros((count, 3));
        let mut potentials = vec![0usize];
        for i in 0..count - 1 {
            for axis in 0..3 {
                positions[(i + 1, axis)] =
                    path.positions_bohr[(i, axis)] * core::FEFF_BOHR_ANGSTROM;
            }
            potentials.push(path.potential_indices[i]);
        }
        let indices: Vec<_> = (0..count - 1)
            .map(|i| {
                if path.potential_indices[i] == 0 {
                    0
                } else {
                    i + 1
                }
            })
            .collect();
        let canonical =
            core::path_canonical_representation(core::PathCanonicalRepresentationInput {
                atom_positions: positions.view(),
                path_indices: &indices,
                atom_potentials: &potentials,
                polarization: self.electronic.global.control.ipol,
                spin: self.electronic.spin,
                electric_vector: self.electronic.global.evec,
                incident_vector: self.electronic.global.xivec,
                symmetry_case_override: None,
                force_no_symmetry: false,
            })
            .map_err(backend)?;
        if canonical.reversed {
            for i in 0..(count - 1) / 2 {
                let j = count - 2 - i;
                path.potential_indices.swap(i, j);
                for axis in 0..3 {
                    path.positions_bohr.swap((i, axis), (j, axis));
                }
            }
        }
        Ok(())
    }
    fn scattering_data(
        &self,
        path_data: io::PathsDatGenfmtPath,
    ) -> Result<PathScattering, RmcError> {
        let plan = &self.electronic.path_plan;
        let setup = plan
            .path_setup(path_data.positions_bohr.view())
            .map_err(backend)?;
        let transitions = self.electronic.transition_matrices(&setup)?;
        self.evaluate_transition(&path_data, &setup, &transitions)
    }

    fn evaluate_transition(
        &self,
        path_data: &io::PathsDatGenfmtPath,
        setup: &core::GenfmtPathSetup,
        transitions: &core::GenfmtOrdinaryTransitionMatrices,
    ) -> Result<PathScattering, RmcError> {
        let output = self
            .electronic
            .evaluator
            .evaluate(core::GenfmtOrdinaryPathInput {
                path_setup: setup,
                path_potential_indices: path_data.potential_indices.view(),
                transition_matrices: transitions.matrices.view(),
                transition_magnetic_offset: (transitions.matrices.shape()[1] - 1) / 2,
                path_index: 1,
                print_level: 0,
                curved_wave_criterion_percent: 0.,
                edge_start_index: self.electronic.edge_start,
                active_energy_count: self.electronic.main_energies,
                degeneracy: 1.,
                current_normalization: -1.,
                positions: path_data.positions_bohr.view(),
                phase_epsilon: 1e-16,
            })
            .map_err(backend)?;
        let retained = output
            .finalization
            .output_decision
            .retained_output
            .ok_or_else(|| backend("unscreened ReFEFF path was not retained"))?;
        let n = self.electronic.output_k.len();
        let mut phase: Vec<_> = retained.phases.iter().take(n).copied().collect();
        for i in 1..phase.len() {
            phase[i] = core::remove_phase_jump(phase[i], phase[i - 1]).map_err(backend)?;
        }
        Ok(PathScattering {
            k: self.electronic.output_k.clone(),
            amplitude: retained.amplitudes.iter().take(n).copied().collect(),
            phase,
            half_length: retained.effective_half_path_length_bohr * core::FEFF_BOHR_ANGSTROM,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_sampling_preserves_terp1_rounding_and_support() {
        let path = PathScattering {
            k: vec![-0.16, 0., 0.13, 0.25, 0.6, 0.85],
            amplitude: vec![0., 0.33, 0.531, 0.59, -0.121, 0.098],
            phase: vec![0.1, -0.4, -2.12, 1.3, 1.95, -0.2],
            half_length: 2.542,
        };
        let prepared = OutputSampling::new(&path.k).unwrap();
        let k = [
            0.,
            0.018,
            0.25_f64.next_down(),
            0.25,
            0.25_f64.next_up(),
            0.544,
            0.85,
        ];
        for grid in [&k[..], &prepared.grid] {
            let actual = prepared.sample(&path, grid).unwrap();
            let direct = path.sample(grid).unwrap();
            assert!(actual
                .iter()
                .zip(&direct)
                .all(|(a, b)| a.to_bits() == b.to_bits()));
        }
        for bad in [[0., 1.], [0., f64::NAN], [0.2, 0.2]] {
            assert!(prepared.sample(&path, &bad).is_err());
        }
    }

    fn copper_cluster() -> Configuration {
        Configuration {
            cell: None,
            atoms: [[0.; 3], [2.5, 0., 0.], [0., 2.5, 0.], [0., 0., 2.5]]
                .map(|position| Atom {
                    atomic_number: 29,
                    position,
                })
                .to_vec(),
        }
    }

    #[test]
    fn compact_transition_matrices_match_refeff_centered_slice() {
        for (edge, polarization, limit) in [
            (Edge::K, None, 1),
            (Edge::K, Some([1., 0., 0.]), 1),
            (Edge::L3, None, 2),
            (Edge::L3, Some([0.36, 0.48, 0.8]), 2),
            (Edge::M4, None, 3),
            (Edge::M4, Some([0.36, 0.48, 0.8]), 3),
            (Edge::M5, None, 3),
            (Edge::M5, Some([0.36, 0.48, 0.8]), 3),
        ] {
            let mut cluster = copper_cluster();
            if limit == 3 {
                // Probe a filled 3d core shell with a gold absorber.
                for atom in &mut cluster.atoms {
                    atom.atomic_number = 79;
                }
            }
            let context = PreparedRefeffContext::prepare(
                cluster,
                0,
                edge,
                RefeffOptions {
                    polarization,
                    path_criteria: [0.; 2],
                    ..Default::default()
                },
            )
            .unwrap();
            let e = &context.electronic;
            assert_eq!(e.global.control.ipol > 0, polarization.is_some());
            assert_eq!(e.initial_l, limit);
            // Positions in Bohr, ending at the absorber. Exercise both a
            // straight return path and a noncoplanar multiple-scattering path.
            for positions in [
                ndarray::arr2(&[[4.5, 0., 0.], [0.; 3]]),
                ndarray::arr2(&[[4., 1., 0.], [1., 4., 0.5], [0., 1., 4.], [0.; 3]]),
            ] {
                let mut setup = e.path_plan.path_setup(positions.view()).unwrap();
                let compact = e.transition_matrices(&setup).unwrap();
                let mut output_limit = limit;
                if limit == 3 && polarization.is_none() && positions.nrows() > 2 {
                    // Reproduce the unmodified ReFEFF 0.6.0 failure, then ask
                    // its rotation kernel for the wider table needed by its
                    // full transition matrix. Keep the original path angles
                    // and lambda indices for the independent spectral check.
                    assert_eq!(setup.rotations.rotation_magnetic_offset, 2);
                    let error = e.path_plan.transition_matrices(&setup).unwrap_err();
                    assert!(error
                        .to_string()
                        .contains("rotation axis m1 length 5 is smaller than required 6"));
                    output_limit = 2;
                    assert!(setup.lambda.m_indices.iter().all(|m| m.unsigned_abs() <= 2));
                    setup.rotations =
                        core::genfmt_path_rotation_tables(core::GenfmtPathRotationTablesInput {
                            beta_angles: setup.angles.beta_angles.view(),
                            leg_count: setup.rotations.real_leg_count,
                            lmaxp1: setup.rotations.rotations.shape()[1],
                            mmaxp1: limit + 1,
                            polarized_extra: None,
                        })
                        .unwrap();
                }
                let full = e.path_plan.transition_matrices(&setup).unwrap();
                assert_eq!(compact.b_matrix_spin_indices, full.b_matrix_spin_indices);
                let (spins, m1, k1, m2, k2) = full.matrices.dim();
                assert_eq!((m1, m2), (9, 9));
                let width = 2 * output_limit + 1;
                assert_eq!(compact.matrices.dim(), (spins, width, k1, width, k2));
                let start = (m1 - width) / 2;
                let kept = start..start + width;
                for ((s, i, a, j, b), expected) in full.matrices.indexed_iter() {
                    if kept.contains(&i) && kept.contains(&j) {
                        let actual = compact.matrices[(s, i - start, a, j - start, b)];
                        assert_eq!(actual.re.to_bits(), expected.re.to_bits());
                        assert_eq!(actual.im.to_bits(), expected.im.to_bits());
                    } else if i.abs_diff(m1 / 2) > limit || j.abs_diff(m2 / 2) > limit {
                        assert_eq!(*expected, Complex64::new(0., 0.));
                    }
                }
                let mut potentials = Array1::ones(positions.nrows());
                potentials[positions.nrows() - 1] = 0;
                let path = io::PathsDatGenfmtPath {
                    index: 1,
                    degeneracy: 1.,
                    effective_half_path_length_bohr: 0.,
                    potential_indices: potentials,
                    positions_bohr: positions,
                };
                let oracle = context.evaluate_transition(&path, &setup, &full).unwrap();
                let actual = context.scattering_data(path).unwrap();
                assert_eq!(oracle, actual);
                for (expected, value) in oracle
                    .amplitude
                    .iter()
                    .chain(&oracle.phase)
                    .zip(actual.amplitude.iter().chain(&actual.phase))
                {
                    assert_eq!(expected.to_bits(), value.to_bits());
                }
            }
        }
    }

    #[test]
    fn shared_curves_match_full_energy_grid_for_directed_paths() {
        // Compare every sampled value with an independent calculation on the
        // original driver grid, including its descending complex-energy tail.
        let c = copper_cluster();
        let mut trial = c.clone();
        trial.atoms[1].position[2] += 0.025;
        let k = [2.01, 3.7, 7.2, 10., 11.98];
        let paths: Vec<_> = [
            &[1][..],
            &[2],
            &[3],
            &[1, 2],
            &[2, 1],
            &[1, 0, 2],
            &[1, 2, 3, 1, 2],
        ]
        .into_iter()
        .map(|atoms| ScatteringPath {
            absorber: 0,
            scatterers: atoms
                .iter()
                .map(|&atom| AtomImage {
                    atom,
                    image: [0; 3],
                })
                .collect(),
        })
        .collect();
        for polarization in [None, Some([1., 0., 0.])] {
            let mut context = PreparedRefeffContext::prepare(
                c.clone(),
                0,
                Edge::K,
                RefeffOptions {
                    polarization,
                    path_criteria: [0.; 2],
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(context
                .identity()
                .starts_with(&format!("refeff-{REFEFF_VERSION}/typed-path-v1/")));
            let curves = CurveIndex::for_grid(&k, None);
            let mut sampled = Vec::new();
            for (moved, geometry) in [(false, &c), (true, &trial)] {
                for (i, path) in paths.iter().enumerate() {
                    let length = path.half_length(geometry).unwrap();
                    let (chi, reused) = context
                        .sample_catalogue_path(path, geometry, length, &k, Some(&curves))
                        .unwrap();
                    if moved {
                        // Only the first single-scattering path moves. The
                        // next two still have their original geometry.
                        match i {
                            0 => assert!(!reused),
                            1 | 2 => assert!(reused),
                            _ => {}
                        }
                    }
                    sampled.push((geometry, path, chi));
                }
            }
            let electronic = Arc::get_mut(&mut context.electronic).unwrap();
            let full = io::genfmt_driver_setup_from_handoffs(
                "refeff-rust",
                &electronic.genfmt,
                &electronic.global,
                &electronic.phase,
            )
            .unwrap();
            assert!(
                full.spin_momentum_grid.complex_momenta.nrows()
                    > electronic.output_k.len().max(electronic.main_energies)
            );
            electronic.evaluator = prepare_evaluator(
                &full,
                &electronic.phase,
                &electronic.path_plan,
                &electronic.phase.to_genfmt_data().unwrap(),
            )
            .unwrap();
            for (geometry, path, chi) in sampled {
                let expected = context
                    .scattering(path, geometry)
                    .unwrap()
                    .sample(&k)
                    .unwrap();
                assert_eq!(chi.len(), expected.len());
                for (value, reference) in chi.iter().zip(expected) {
                    assert_eq!(
                        value.to_bits(),
                        reference.to_bits(),
                        "{path:?}, {polarization:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn canonical_electronic_inputs_keep_chemistry_and_orientation() {
        use std::collections::BTreeSet;
        let library = crate::structure::BuiltinLibrary::get().unwrap();
        for name in ["cu", "cu2o_cuprite", "cuo_tenorite"] {
            let c =
                Configuration::from_structure(&library.structure(name).unwrap(), [2; 3]).unwrap();
            let options = RefeffOptions {
                path_criteria: [0., 0.],
                ..Default::default()
            };
            let inputs: BTreeSet<_> = c
                .atoms
                .iter()
                .enumerate()
                .filter(|(_, a)| a.atomic_number == 29)
                .map(|(i, _)| {
                    PreparedRefeffContext::canonical_input(&c, i, Edge::K, &options).unwrap()
                })
                .collect();
            assert!(
                inputs.len() < c.atoms.iter().filter(|a| a.atomic_number == 29).count(),
                "{name}: no translational reuse"
            );
            let first = c.atoms.iter().position(|a| a.atomic_number == 29).unwrap();
            let original =
                PreparedRefeffContext::canonical_input(&c, first, Edge::K, &options).unwrap();
            assert!(!inputs.contains(
                &PreparedRefeffContext::canonical_input(&c, first, Edge::L3, &options).unwrap()
            ));
            let polarized = RefeffOptions {
                polarization: Some([1., 0., 0.]),
                ..options.clone()
            };
            assert_ne!(
                original,
                PreparedRefeffContext::canonical_input(&c, first, Edge::K, &polarized).unwrap()
            );
        }
    }

    #[test]
    fn typed_cuprite_path_records_match_pipeline_without_file_roundtrips() {
        let library = crate::structure::BuiltinLibrary::get().unwrap();
        let c =
            Configuration::from_structure(&library.structure("cu2o_cuprite").unwrap(), [2, 2, 2])
                .unwrap();
        let absorber = c.atoms.iter().position(|a| a.atomic_number == 29).unwrap();
        let options = RefeffOptions {
            path_radius: 4.5,
            path_criteria: [0., 0.],
            ..Default::default()
        };
        let context =
            PreparedRefeffContext::prepare(c.clone(), absorber, Edge::K, options.clone()).unwrap();
        let mut calc = RefeffCalculator::new(options.clone()).unwrap();
        let input = calc.input_for(&c, absorber, Edge::K).unwrap();
        let output = calc
            .run_pipeline(input, &options, ArtifactSelection::All, None)
            .unwrap();
        let native = output.spectra.chi.as_ref().unwrap();
        let k: Vec<_> = (0..191).map(|i| 2.5 + i as f64 * 0.05).collect();
        let reference = super::super::refeff::interpolate(
            &native.wave_number.to_vec(),
            &native.chi.to_vec(),
            &k,
        )
        .unwrap();
        let records = output.paths.as_ref().unwrap();
        let mut chi = vec![0.; k.len()];
        for p in &records.paths {
            let table = context
                .scattering_data(
                    p.to_genfmt_path(context.electronic.phase.potential_count() - 1)
                        .unwrap(),
                )
                .unwrap();
            for (v, x) in chi.iter_mut().zip(table.sample(&k).unwrap()) {
                *v += x * p.degeneracy;
            }
        }
        let relative = (chi
            .iter()
            .zip(&reference)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            / reference.iter().map(|x| x * x).sum::<f64>())
        .sqrt();
        println!(
            "Cuprite record count {}, degeneracy {}, typed record error {relative}",
            records.paths.len(),
            records.paths.iter().map(|p| p.degeneracy).sum::<f64>()
        );
        assert!(
            relative < 5e-5,
            "typed GENFMT/FF2X assembly error {relative}"
        );
        fn key(p: &io::PathsDatGenfmtPath) -> Vec<i64> {
            let mut potentials = p.potential_indices.to_vec();
            potentials.pop();
            let positions: Vec<[f64; 3]> = std::iter::once([0.; 3])
                .chain(
                    p.positions_bohr
                        .rows()
                        .into_iter()
                        .take(potentials.len())
                        .map(|r| [r[0], r[1], r[2]]),
                )
                .collect();
            let forward = |reverse: bool| {
                let mut ids: Vec<_> = (1..positions.len()).collect();
                if reverse {
                    ids.reverse();
                }
                ids.insert(0, 0);
                let mut key = vec![potentials.len() as i64];
                key.extend(ids.iter().skip(1).map(|&i| potentials[i - 1] as i64));
                for i in 0..ids.len() {
                    for j in i + 1..ids.len() {
                        key.push(
                            (super::super::geometry::distance(positions[ids[i]], positions[ids[j]])
                                * 1e4)
                                .round() as i64,
                        );
                    }
                }
                key
            };
            forward(false).min(forward(true))
        }
        let mut expected = std::collections::BTreeMap::new();
        for p in &records.paths {
            let data = p
                .to_genfmt_path(context.electronic.phase.potential_count() - 1)
                .unwrap();
            let values = context
                .scattering_data(data.clone())
                .unwrap()
                .sample(&k)
                .unwrap();
            expected.insert(
                key(&data),
                (p.index, p.degeneracy, values, 0usize, vec![0.; k.len()]),
            );
        }
        let cat = PathCatalogue::new(
            c.clone(),
            absorber,
            PathCatalogueSettings {
                radius: 4.5,
                max_legs: 4,
                displacement: 0.,
                ..Default::default()
            },
        )
        .unwrap();
        let mut concrete_sum = vec![0.; k.len()];
        for p in cat.paths() {
            let coords = p.positions(&c).unwrap();
            let data = io::PathsDatGenfmtPath {
                index: 1,
                degeneracy: 1.,
                effective_half_path_length_bohr: p.half_length(&c).unwrap()
                    / core::FEFF_BOHR_ANGSTROM,
                potential_indices: Array1::from_iter(
                    p.scatterers
                        .iter()
                        .map(|v| {
                            if v.atom == absorber && v.image == [0; 3] {
                                0
                            } else {
                                context.electronic.potentials[&c.atoms[v.atom].atomic_number]
                            }
                        })
                        .chain(std::iter::once(0)),
                ),
                positions_bohr: Array2::from_shape_vec(
                    (p.scatterers.len() + 1, 3),
                    coords
                        .iter()
                        .skip(1)
                        .flat_map(|r| {
                            (0..3).map(|i| (r[i] - coords[0][i]) / core::FEFF_BOHR_ANGSTROM)
                        })
                        .collect(),
                )
                .unwrap(),
            };
            let group = expected
                .get_mut(&key(&data))
                .expect("catalogue path family absent from ReFEFF records");
            group.3 += 1;
            for (v, x) in group
                .4
                .iter_mut()
                .zip(context.scattering(p, &c).unwrap().sample(&k).unwrap())
            {
                *v += x;
            }
        }
        for (_, (index, deg, representative, count, sum)) in expected {
            assert_eq!(deg, count as f64, "path family {index}");
            let error = (sum
                .iter()
                .zip(&representative)
                .map(|(a, b)| (a - b * deg).powi(2))
                .sum::<f64>()
                / representative
                    .iter()
                    .map(|v| (v * deg).powi(2))
                    .sum::<f64>())
            .sqrt();
            assert!(error < 5e-4, "path family {index} mismatch {error}");
            for (v, x) in concrete_sum.iter_mut().zip(sum) {
                *v += x;
            }
        }
        let concrete_error = (concrete_sum
            .iter()
            .zip(&reference)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            / reference.iter().map(|v| v * v).sum::<f64>())
        .sqrt();
        assert!(
            concrete_error < 2e-4,
            "concrete catalogue sum mismatch {concrete_error}"
        );
    }
}
