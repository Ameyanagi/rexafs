//! On-demand geometric measurements of saved structures. No scattering calculation runs.
use super::{SavedRun, create_csv, search::Checkpoint};
use rexafs::{
    rmc::{
        Configuration, DisplacementReport, DistanceDistribution, StructuralDistribution,
        angle_distribution, displacement_report, distance_distribution,
    },
    structure::{Element, Lattice},
};
use std::{io::Write, path::Path};

/// Unreleased. One saved structure measured against the input atom order.
#[derive(Clone, Debug)]
pub struct Row {
    pub label: &'static str,
    /// Coordination per absorber and pooled distance moments in Å and Å².
    pub distances: DistanceDistribution,
    /// Unordered pairs in 5° bins. The last bin includes 180°. An empty shell
    /// has zero counts. A missing distribution has an accompanying warning.
    pub angles: Option<StructuralDistribution>,
    /// All unwrapped atoms relative to Initial, with mean translation removed.
    pub displacement: DisplacementReport,
}

/// Unreleased. Owned measurements for one neighbor species around the fitted absorbers.
#[derive(Clone, Debug)]
pub struct Analysis {
    /// Atomic number of the fitted absorbers.
    pub center: u8,
    /// Atomic number selected for both neighbors in each angle.
    pub neighbor: u8,
    /// Exclusive upper distance in Å.
    pub cutoff: f64,
    /// Number of equally weighted absorbers used for coordination.
    pub centers: usize,
    /// Half the smallest cell-plane spacing in Å, absent for a finite cluster.
    pub independent_radius: Option<f64>,
    pub warnings: Vec<String>,
    pub rows: Vec<Row>,
    center_indices: Vec<usize>,
}

/// Unreleased. Measure a neighbor element (atomic number) from zero up to,
/// but excluding, the cutoff in Å. Use a worker thread for large structures.
/// Invalid saved data, selections or distance searches return an error.
/// Failed angle searches leave the other measurements available with a warning.
pub fn analyze(saved: &SavedRun, neighbor: u8, cutoff: f64) -> Result<Analysis, String> {
    saved.validate()?;
    let current = match saved.checkpoint.as_ref() {
        Checkpoint::Rmc(checkpoint) => {
            let [structure] = checkpoint.current().structures.as_slice() else {
                return Err("Expected one current RMC structure.".into());
            };
            Some(&structure.configuration)
        }
        Checkpoint::Evolution { .. } => None,
    };
    measure(
        &saved.progress.initial.structures[0].configuration,
        &saved.progress.best.structures[0].configuration,
        current,
        saved.request.absorbers(),
        neighbor,
        cutoff,
    )
}

fn measure(
    initial: &Configuration,
    best: &Configuration,
    current: Option<&Configuration>,
    centers: &[usize],
    neighbor: u8,
    cutoff: f64,
) -> Result<Analysis, String> {
    if !(cutoff > 0. && cutoff <= 50.) {
        return Err("Choose a shell cutoff greater than zero and at most 50 Å.".into());
    }
    if !initial.atoms.iter().any(|a| a.atomic_number == neighbor) {
        return Err("Select a neighbor element present in the structure.".into());
    }
    let center = centers
        .first()
        .and_then(|&i| initial.atoms.get(i))
        .ok_or("Select at least one absorber for shell analysis.")?
        .atomic_number;
    if centers.iter().any(|&i| {
        initial
            .atoms
            .get(i)
            .is_none_or(|a| a.atomic_number != center)
    }) {
        return Err("The selected absorbers must belong to one element.".into());
    }
    let independent_radius = initial
        .cell
        .map(Lattice::from_matrix)
        .transpose()
        .map_err(|error| error.to_string())?
        .map(|lattice| {
            (0..3)
                .map(|i| lattice.interplanar_spacing(i) / 2.)
                .fold(f64::INFINITY, f64::min)
        });
    let mut warnings = Vec::new();
    if let Some(radius) = independent_radius
        && cutoff > radius
    {
        warnings.push(format!("The cutoff exceeds half the smallest cell-plane spacing ({radius:.3} Å). Repeated periodic images can contribute correlated distances and angles."));
    }
    let atoms: Vec<_> = (0..initial.atoms.len()).collect();
    let edges: Vec<_> = (0..=36).map(|i| f64::from(i * 5)).collect();
    let states = [
        ("Initial", Some(initial)),
        ("Best", Some(best)),
        ("Current", current),
    ];
    let mut rows: Vec<Row> = Vec::new();
    for (i, (label, configuration)) in states.iter().copied().enumerate() {
        let Some(configuration) = configuration else {
            continue;
        };
        // A preview, a new best or a rejected move can leave identical structures.
        if let Some(index) = states[..i]
            .iter()
            .position(|(_, c)| *c == Some(configuration))
        {
            if rows[index].angles.is_none() {
                warnings.push(format!(
                    "{label} angles are also unavailable because the coordinates match {}.",
                    rows[index].label
                ));
            }
            rows.push(Row {
                label,
                ..rows[index].clone()
            });
            continue;
        }
        let displacement = displacement_report(initial, configuration, &atoms, true)
            .map_err(|error| error.to_string())?;
        let distances =
            distance_distribution(configuration, centers, Some(neighbor), &[0., cutoff])
                .map_err(|error| error.to_string())?;
        // Evenly distributed neighbors minimize the total pair count. Skip
        // building large image lists when this lower bound alone exceeds the
        // core's limit, which counts all species before filtering.
        let n = distances.coordination.floor();
        let angles = if n * (n - 1.) * 0.5 * centers.len() as f64 > 1_000_000. {
            warnings.push(format!(
                "{label} angles exceed one million neighbor pairs. Reduce the cutoff."
            ));
            None
        } else {
            match angle_distribution(configuration, centers, Some([neighbor; 2]), cutoff, &edges) {
                Ok(mut histogram) => {
                    // Core bins are half-open. A bond angle can reach exactly 180°.
                    *histogram.counts.last_mut().unwrap() += histogram.overflow;
                    histogram.overflow = 0;
                    Some(histogram)
                }
                Err(error) => {
                    warnings.push(format!("{label} angles unavailable. {error}. Check for coincident atoms or reduce the cutoff. The pair limit counts all elements."));
                    None
                }
            }
        };
        rows.push(Row {
            label,
            distances,
            angles,
            displacement,
        });
    }
    Ok(Analysis {
        center,
        neighbor,
        cutoff,
        centers: centers.len(),
        independent_radius,
        warnings,
        rows,
        center_indices: centers.to_vec(),
    })
}

impl Analysis {
    /// Unreleased. Write the two CSV tables and their method notes into the
    /// caller's staging directory. On error discard the incomplete directory.
    pub fn export(&self, directory: &Path) -> Result<(), String> {
        let mut summary = create_csv(directory, "shell-summary.csv")?;
        let mut angles = create_csv(directory, "shell-angles.csv")?;
        let optional = |value: Option<f64>| value.map(|v| v.to_string()).unwrap_or_default();
        writeln!(summary, "state,center_z,neighbor_z,centers,cutoff_angstrom,coordination,mean_distance_angstrom,distance_variance_angstrom2,angle_count,mean_angle_deg,angle_variance_deg2,atoms,rms_displacement_angstrom,max_displacement_angstrom")
            .map_err(|e| e.to_string())?;
        writeln!(angles, "state,lower_deg,upper_deg,count").map_err(|e| e.to_string())?;
        for row in &self.rows {
            let histogram = row.angles.as_ref();
            writeln!(
                summary,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                row.label,
                self.center,
                self.neighbor,
                self.centers,
                self.cutoff,
                row.distances.coordination,
                optional(row.distances.mean),
                optional(row.distances.variance),
                histogram.map(|h| h.count.to_string()).unwrap_or_default(),
                optional(histogram.and_then(|h| h.mean)),
                optional(histogram.and_then(|h| h.variance)),
                row.displacement.atoms,
                row.displacement.rms,
                row.displacement.maximum,
            )
            .map_err(|e| e.to_string())?;
            if let Some(histogram) = histogram {
                for (edges, count) in histogram.edges.windows(2).zip(&histogram.counts) {
                    writeln!(angles, "{},{},{},{}", row.label, edges[0], edges[1], count)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        summary.flush().map_err(|e| e.to_string())?;
        angles.flush().map_err(|e| e.to_string())?;
        let method = serde_json::json!({
            "center": Element::from_z(self.center).unwrap().symbol,
            "neighbor": Element::from_z(self.neighbor).unwrap().symbol,
            "center_indices_zero_based": self.center_indices,
            "cutoff_angstrom": self.cutoff,
            "independent_radius_angstrom": self.independent_radius,
            "distances": "Count selected neighbors at 0 ≤ r < cutoff per absorber, excluding the center itself. Include periodic images. Means and population variances pool all observations.",
            "angles": "Count each unordered neighbor–center–neighbor pair once, with the selected element on both legs. Bins include their lower limit and exclude their upper limit except at 180°.",
            "displacements": "All atoms relative to Initial, using unwrapped positions with mean translation removed and no rotation.",
            "missing": "Empty samples have zero counts and blank moments. A blank angle count and absent histogram indicate an unavailable calculation.",
            "warnings": self.warnings,
        });
        std::fs::write(
            directory.join("shell-method.json"),
            serde_json::to_vec_pretty(&method).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rexafs::rmc::Atom;

    #[test]
    fn shell_selects_both_legs_but_measures_motion_of_every_atom() {
        let initial = Configuration {
            cell: None,
            atoms: [
                (29, [0.; 3]),
                (8, [-1., 0., 0.]),
                (8, [1., 0., 0.]),
                (29, [0., 1., 0.]),
                (8, [2., 0., 0.]),
            ]
            .map(|(atomic_number, position)| Atom {
                atomic_number,
                position,
            })
            .to_vec(),
        };
        let mut best = initial.clone();
        for atom in &mut best.atoms {
            atom.position[0] += 2.;
        }
        let mut current = best.clone();
        current.atoms[3].position[1] += 1.;
        let analysis = measure(&initial, &best, Some(&current), &[0], 8, 2.).unwrap();
        assert_eq!(analysis.center, 29);
        assert!(analysis.warnings.is_empty());
        assert_eq!(analysis.independent_radius, None);
        assert_eq!(
            analysis.rows.iter().map(|r| r.label).collect::<Vec<_>>(),
            ["Initial", "Best", "Current"]
        );
        for row in &analysis.rows {
            assert_eq!(row.distances.coordination, 2.);
            assert_eq!(row.distances.mean, Some(1.));
            let angles = row.angles.as_ref().unwrap();
            assert_eq!(angles.count, 1);
            assert_eq!(angles.counts.len(), 36);
            assert_eq!(angles.counts[35], 1);
            assert_eq!(angles.mean, Some(180.));
            assert_eq!(angles.overflow, 0);
        }
        assert_eq!(analysis.rows[1].displacement.rms, 0.);
        assert!((analysis.rows[2].displacement.rms - 0.4).abs() < 1e-12);
        assert!((analysis.rows[2].displacement.maximum - 0.8).abs() < 1e-12);
        let empty = measure(&initial, &best, None, &[0], 8, 1.).unwrap();
        assert_eq!(empty.rows.len(), 2);
        assert_eq!(empty.rows[0].distances.mean, None);
        assert_eq!(empty.rows[0].angles.as_ref().unwrap().count, 0);
        for cutoff in [0., -1., f64::NAN, f64::INFINITY, 51.] {
            assert!(measure(&initial, &best, None, &[0], 8, cutoff).is_err());
        }
        assert!(measure(&initial, &best, None, &[0, 1], 8, 2.).is_err());
        assert!(measure(&initial, &best, None, &[0], 0, 2.).is_err());
    }

    #[test]
    fn periodic_shell_includes_opposite_images_and_exports_its_limit() {
        let cell = Configuration {
            cell: Some([[2., 0., 0.], [0., 4., 0.], [0., 0., 4.]]),
            atoms: vec![Atom {
                atomic_number: 29,
                position: [0.; 3],
            }],
        };
        let analysis = measure(&cell, &cell, None, &[0], 29, 2.1).unwrap();
        assert_eq!(analysis.independent_radius, Some(1.));
        assert_eq!(analysis.warnings.len(), 1);
        assert_eq!(analysis.rows[0].distances.coordination, 2.);
        let directory = tempfile::tempdir().unwrap();
        analysis.export(directory.path()).unwrap();
        let angles = std::fs::read_to_string(directory.path().join("shell-angles.csv")).unwrap();
        assert_eq!(angles.lines().count(), 1 + 2 * 36);
        assert!(angles.contains("Best,175,180,1"));
        let notes: serde_json::Value = serde_json::from_slice(
            &std::fs::read(directory.path().join("shell-method.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(notes["center"], "Cu");
        assert_eq!(notes["independent_radius_angstrom"], 1.);
        assert_eq!(notes["warnings"][0], analysis.warnings[0]);
    }

    #[test]
    fn excessive_pair_count_keeps_distances_and_exports_missing_angles() {
        let dense = Configuration {
            cell: None,
            atoms: (0..=1415)
                .map(|i| Atom {
                    atomic_number: 8,
                    position: [f64::from(i) / 1000., 0., 0.],
                })
                .collect(),
        };
        let analysis = measure(&dense, &dense, None, &[0], 8, 2.).unwrap();
        assert!(analysis.warnings[0].contains("one million"));
        assert_eq!(analysis.rows[0].distances.coordination, 1415.);
        assert!(analysis.rows[0].angles.is_none());
        let directory = tempfile::tempdir().unwrap();
        analysis.export(directory.path()).unwrap();
        let summary = std::fs::read_to_string(directory.path().join("shell-summary.csv")).unwrap();
        let row: Vec<_> = summary.lines().nth(1).unwrap().split(',').collect();
        assert_eq!(row[5], "1415");
        assert_eq!(row[8..11], ["", "", ""]);
        let angles = std::fs::read_to_string(directory.path().join("shell-angles.csv")).unwrap();
        assert_eq!(angles.lines().count(), 1);
    }
}
