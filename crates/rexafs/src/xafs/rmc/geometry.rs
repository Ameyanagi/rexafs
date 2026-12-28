use super::{require, RmcError};
use crate::structure::{Element, Lattice, Structure, Xyz};
use serde::{Deserialize, Serialize};

/// An explicit atom with fixed chemical identity; its vector position is its ID.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Atom {
    /// Atomic number, validated against the rexafs element table.
    pub atomic_number: u8,
    /// Cartesian coordinates in Å. Refinement preserves unwrapped positions.
    pub position: [f64; 3],
}

/// Finite atomic cluster or explicit periodic cell. The cell is fixed throughout
/// refinement; moving an atom moves all its periodic images together.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    /// Nonempty atoms in stable order, with no implicit occupancy or symmetry.
    pub atoms: Vec<Atom>,
    /// Optional Cartesian lattice row vectors a, b, c in Å. None means a finite
    /// cluster with no periodic images. General nonsingular triclinic cells work.
    pub cell: Option<[[f64; 3]; 3]>,
}

impl Configuration {
    /// Exchange the elements at two zero-based site indices in a new model.
    /// Positions, site order, composition and any periodic cell stay fixed.
    /// Returns an error for an invalid configuration, an unknown site or two
    /// sites of the same element.
    ///
    /// Use the result as a separate alloy hypothesis. Select absorbers again
    /// and prepare a new calculator and session for its chemical environment.
    /// Do not resume a checkpoint or reuse electronic inputs from the old model.
    pub fn swapped_species(&self, first: usize, second: usize) -> Result<Self, RmcError> {
        self.validate()?;
        require(
            first < self.atoms.len() && second < self.atoms.len(),
            "swap indices must refer to existing sites",
        )?;
        let a = self.atoms[first].atomic_number;
        let b = self.atoms[second].atomic_number;
        require(a != b, "select sites of different elements for a swap")?;
        let mut result = self.clone();
        result.atoms[first].atomic_number = b;
        result.atoms[second].atomic_number = a;
        Ok(result)
    }

    /// Copy a parsed XYZ cluster, retaining atom order and Cartesian coordinates.
    /// Validates atomic numbers, symbol consistency and finite coordinates.
    pub fn from_xyz(xyz: &Xyz) -> Result<Self, RmcError> {
        for atom in &xyz.atoms {
            require(
                Element::from_symbol(&atom.symbol).is_some_and(|e| e.z == atom.z),
                "XYZ symbol and atomic number disagree",
            )?;
        }
        let configuration = Self {
            cell: None,
            atoms: xyz
                .atoms
                .iter()
                .map(|a| Atom {
                    atomic_number: a.z,
                    position: a.cart,
                })
                .collect(),
        };
        configuration.validate()?;
        Ok(configuration)
    }

    /// Expand the already symmetry-expanded `structure.sites` into an explicit
    /// periodic supercell. Repetitions along a,b,c must be positive; at most 10,000
    /// atoms are allowed by this reference implementation. Order is a-image,
    /// b-image, c-image, then input site. Coordinates are wrapped into the input
    /// cell first. Mixed or partially occupied sites require a user-created
    /// explicit realization and are rejected instead of selecting a majority.
    pub fn from_structure(structure: &Structure, repeats: [usize; 3]) -> Result<Self, RmcError> {
        require(
            repeats.iter().all(|&n| n > 0),
            "supercell repetitions must be positive",
        )?;
        let count = repeats
            .iter()
            .try_fold(structure.sites.len(), |n, r| n.checked_mul(*r));
        require(
            count.is_some_and(|n| n > 0 && n <= 10_000),
            "supercell must contain 1..=10000 atoms",
        )?;
        let lattice = checked_lattice(structure.lattice.matrix)?;
        let mut species = Vec::new();
        for site in &structure.sites {
            require(
                site.species.len() == 1 && (site.species[0].occupancy - 1.0).abs() <= 1e-12,
                "RMC requires explicit fully occupied single-species sites",
            )?;
            require(
                site.frac.iter().all(|x| x.is_finite()),
                "site coordinates must be finite",
            )?;
            let element = site.species[0].element().ok_or_else(|| {
                RmcError::Invalid(format!("unknown element at site {}", site.label))
            })?;
            species.push(element.z);
        }
        let mut atoms = Vec::with_capacity(count.unwrap());
        for a in 0..repeats[0] {
            for b in 0..repeats[1] {
                for c in 0..repeats[2] {
                    for (site, &atomic_number) in structure.sites.iter().zip(&species) {
                        let frac = std::array::from_fn(|i| {
                            site.frac[i].rem_euclid(1.0) + [a, b, c][i] as f64
                        });
                        atoms.push(Atom {
                            atomic_number,
                            position: lattice.to_cart(frac),
                        });
                    }
                }
            }
        }
        let cell = std::array::from_fn(|i| lattice.matrix[i].map(|v| v * repeats[i] as f64));
        let configuration = Self {
            atoms,
            cell: Some(cell),
        };
        configuration.validate()?;
        Ok(configuration)
    }

    /// Validate finite coordinates, elements, atom count and cell geometry.
    /// Pair-distance constraints are checked by `refine`, not by this operation.
    pub fn validate(&self) -> Result<(), RmcError> {
        require(
            !self.atoms.is_empty() && self.atoms.len() <= 10_000,
            "configuration needs 1..=10000 atoms",
        )?;
        for atom in &self.atoms {
            require(
                Element::from_z(atom.atomic_number).is_some(),
                "unknown atomic number",
            )?;
            require(
                atom.position
                    .iter()
                    .all(|x| x.is_finite() && x.abs() <= 1e8),
                "Cartesian coordinates must be finite and within ±1e8 Å",
            )?;
        }
        self.lattice()?;
        Ok(())
    }

    pub(crate) fn lattice(&self) -> Result<Option<Lattice>, RmcError> {
        self.cell.map(checked_lattice).transpose()
    }

    /// Export one frame in plain XYZ, retaining unwrapped coordinates and order.
    /// Use [`Self::to_extxyz`] or JSON to retain the periodic cell.
    pub fn to_xyz(&self) -> Result<String, RmcError> {
        self.validate()?;
        let mut out = format!(
            "{}\nrexafs RMC, Cartesian Å, plain XYZ omits the periodic cell\n",
            self.atoms.len()
        );
        for atom in &self.atoms {
            let [x, y, z] = atom.position;
            out.push_str(&format!(
                "{} {x:.12} {y:.12} {z:.12}\n",
                Element::from_z(atom.atomic_number).unwrap().symbol
            ));
        }
        Ok(out)
    }

    /// Return one [Extended XYZ](https://docs.ase-lib.org/ase/io/formatoptions.html#extxyz)
    /// frame with element symbols and unwrapped Cartesian positions in Å.
    /// This export is available since 0.3.0.
    /// Atom order and floating-point precision are preserved. Periodic frames
    /// list the Cartesian components of a, b and c in Å, in that order. Finite
    /// clusters omit the lattice and mark all three axes as nonperiodic.
    ///
    /// Returns an error if the atoms or cell fail [`Self::validate`].
    pub fn to_extxyz(&self) -> Result<String, RmcError> {
        use std::fmt::Write as _;

        self.validate()?;
        let mut out = format!("{}\n", self.atoms.len());
        let pbc = if let Some([[ax, ay, az], [bx, by, bz], [cx, cy, cz]]) = self.cell {
            write!(
                out,
                "Lattice=\"{ax:?} {ay:?} {az:?} {bx:?} {by:?} {bz:?} {cx:?} {cy:?} {cz:?}\" "
            )
            .unwrap();
            "T T T"
        } else {
            "F F F"
        };
        writeln!(out, "Properties=species:S:1:pos:R:3 pbc=\"{pbc}\"").unwrap();
        for atom in &self.atoms {
            let symbol = Element::from_z(atom.atomic_number).unwrap().symbol;
            let [x, y, z] = atom.position;
            writeln!(out, "{symbol} {x:?} {y:?} {z:?}").unwrap();
        }
        Ok(out)
    }
}

fn checked_lattice(matrix: [[f64; 3]; 3]) -> Result<Lattice, RmcError> {
    require(
        matrix
            .iter()
            .flatten()
            .all(|x| x.is_finite() && x.abs() <= 1e8),
        "invalid cell vectors",
    )?;
    let lattice = Lattice::from_matrix(matrix).map_err(|e| RmcError::Invalid(e.to_string()))?;
    require(
        (0..3).all(|i| {
            let h = lattice.interplanar_spacing(i);
            h.is_finite() && h > 1e-6
        }),
        "cell plane spacings must be finite and greater than 1e-6 Å",
    )?;
    Ok(lattice)
}

pub(crate) fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

// Enumerating images avoids the incorrect fractional-rounding minimum-image
// shortcut for skew cells. If |r|<R then each fractional component is <R/h_i,
// where h_i is the corresponding interplanar spacing.
pub(crate) fn image_bounds(lattice: &Lattice, radius: f64) -> Result<[i32; 3], RmcError> {
    let bounds: [f64; 3] =
        std::array::from_fn(|i| (radius / lattice.interplanar_spacing(i) + 1.0).ceil());
    require(
        bounds.iter().all(|n| n.is_finite() && *n <= 100.0)
            && bounds.iter().map(|n| 2.0 * n + 1.0).product::<f64>() <= 100_000.0,
        "cell needs too many periodic images; use a larger or better-conditioned cell",
    )?;
    Ok(bounds.map(|n| n as i32))
}

// After recentering, a nonzero translation along axis i leaves at least
// half a fractional unit along that axis. Its projection on the corresponding
// plane normal is therefore at least half the plane spacing in Å, even in a
// skew cell. Keep the full range near that boundary. The extra clearance
// allows for floating-point arithmetic on unwrapped coordinates up to 1e8 Å
// and grows as the lattice vectors approach linear dependence.
pub(super) fn centered_image_bounds(lattice: &Lattice, radius: f64, bounds: [i32; 3]) -> [i32; 3] {
    let skew = lattice.a * lattice.b * lattice.c / lattice.volume();
    // Reserve several rounding steps per image offset (at most 100 per
    // axis). This conservative guard affects only how much work is skipped.
    let clearance = 1024. * f64::EPSILON * 1e8 * skew;
    std::array::from_fn(|i| {
        if radius + clearance < 0.5 * lattice.interplanar_spacing(i) {
            0
        } else {
            bounds[i]
        }
    })
}

pub(crate) fn distances_allowed(
    configuration: &Configuration,
    lattice: Option<&Lattice>,
    minimum: f64,
    moved: Option<usize>,
) -> Result<bool, RmcError> {
    let bounds = lattice
        .map(|l| image_bounds(l, minimum).map(|b| centered_image_bounds(l, minimum, b)))
        .transpose()?;
    let centers: Vec<_> =
        moved.map_or_else(|| (0..configuration.atoms.len()).collect(), |i| vec![i]);
    for i in centers {
        let first = if moved.is_some() { 0 } else { i };
        for j in first..configuration.atoms.len() {
            let a = configuration.atoms[i].position;
            let b = configuration.atoms[j].position;
            if let (Some(lattice), Some(bounds)) = (lattice, bounds) {
                let delta = std::array::from_fn(|axis| a[axis] - b[axis]);
                let frac = lattice.to_frac(delta).map(|v| v - v.round());
                for x in -bounds[0]..=bounds[0] {
                    for y in -bounds[1]..=bounds[1] {
                        for z in -bounds[2]..=bounds[2] {
                            if i == j && [x, y, z] == [0, 0, 0] {
                                continue;
                            }
                            let image =
                                [frac[0] + x as f64, frac[1] + y as f64, frac[2] + z as f64];
                            if distance(lattice.to_cart(image), [0.0; 3]) < minimum {
                                return Ok(false);
                            }
                        }
                    }
                }
            } else if i != j && distance(a, b) < minimum {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::{analysis::visit_neighbors, paths::neighbor_images, AtomImage};
    use super::*;

    #[test]
    fn extxyz_keeps_skew_vectors_and_unwrapped_cartesian_precision() {
        let configuration = Configuration {
            cell: Some([[4., 0.25, -0.5], [0.75, 5., 0.125], [-0.375, 0.625, 6.]]),
            atoms: vec![
                Atom {
                    atomic_number: 29,
                    position: [6.123456789012345, -1.234567890123456e-13, -0.0],
                },
                Atom {
                    atomic_number: 8,
                    position: [0.5, -1.25, 2.],
                },
            ],
        };
        let text = configuration.to_extxyz().unwrap();
        let frame = crate::structure::parse_xyz(&text).unwrap();
        assert_eq!(
            frame.comment,
            "Lattice=\"4.0 0.25 -0.5 0.75 5.0 0.125 -0.375 0.625 6.0\" Properties=species:S:1:pos:R:3 pbc=\"T T T\""
        );
        assert!(text.starts_with("2\n"));
        assert!(text.lines().nth(2).unwrap().starts_with("Cu "));
        assert!(text.lines().nth(3).unwrap().starts_with("O "));
        for (parsed, original) in frame.atoms.iter().zip(&configuration.atoms) {
            assert_eq!(
                parsed.cart.map(f64::to_bits),
                original.position.map(f64::to_bits)
            );
        }
    }

    #[test]
    fn extxyz_omits_the_lattice_for_a_finite_cluster_and_checks_elements() {
        let mut configuration = Configuration {
            cell: None,
            atoms: vec![Atom {
                atomic_number: 8,
                position: [0.; 3],
            }],
        };
        assert_eq!(
            configuration.to_extxyz().unwrap(),
            "1\nProperties=species:S:1:pos:R:3 pbc=\"F F F\"\nO 0.0 0.0 0.0\n"
        );
        configuration.atoms[0].atomic_number = 0;
        assert!(configuration.to_extxyz().is_err());
    }

    #[test]
    fn centered_searches_match_wide_image_enumeration() {
        // Binary fractions keep the two coordinate conversions exact. The
        // unwrapped half-cell sites exercise ties and noncentral skew images.
        for shear in [0., 3.] {
            let cell = [[4., 0., 0.], [shear, 4., 0.], [0., 0., 8.]];
            let lattice = Lattice::from_matrix(cell).unwrap();
            let c = Configuration {
                cell: Some(cell),
                atoms: [[0.; 3], [2.5, -1., 0.], [-1.5, 1.5, 0.], [3.125, 0., 0.]]
                    .map(|frac| Atom {
                        atomic_number: 29,
                        position: lattice.to_cart(frac),
                    })
                    .to_vec(),
            };
            let half = lattice.interplanar_spacing(0) / 2.;
            for cutoff in [0.5, 1., half - 5e-11, half, half + 5e-11, 2.1, 4.2] {
                let mut neighbors = Vec::new();
                let mut images = Vec::new();
                for atom in 0..c.atoms.len() {
                    for x in -5..=5 {
                        for y in -5..=5 {
                            for z in -5..=5 {
                                let image = [x, y, z];
                                if atom == 0 && image == [0; 3] {
                                    continue;
                                }
                                let vertex = AtomImage { atom, image };
                                let r = distance(vertex.position(&c).unwrap(), [0.; 3]);
                                if r < cutoff {
                                    neighbors.push((atom, r));
                                }
                                if r <= cutoff + 1e-10 {
                                    images.push(vertex);
                                }
                            }
                        }
                    }
                }
                let mut found = Vec::new();
                visit_neighbors(&c, 0, cutoff, |atom, r| {
                    found.push((atom, r));
                    true
                })
                .unwrap();
                assert_eq!(found, neighbors, "shear {shear}, cutoff {cutoff}");
                assert_eq!(neighbor_images(&c, 0, cutoff).unwrap(), images);
                assert_eq!(
                    distances_allowed(&c, Some(&lattice), cutoff, Some(0)).unwrap(),
                    neighbors.is_empty()
                );
            }
        }
    }
}
