//! Write separate, inspectable molecules without averaging atom coordinates.
use super::LibraryStructure;
use rexafs::rmc::{ParticlePosterior, PhaseVariantComparison};
use serde_json::{json, Value};
use std::{error::Error, fmt::Write as _, fs, path::Path};

pub fn write(
    directory: &Path,
    geometries: &[Vec<LibraryStructure>],
    result: &PhaseVariantComparison,
    particles: Option<&ParticlePosterior>,
    warnings: &[String],
    report: &mut Value,
) -> Result<(), Box<dyn Error>> {
    // Never overwrite an earlier analysis. File names use numeric indices,
    // independent of the free-form experiment and structure labels.
    fs::create_dir(directory)?;
    let posterior = &result.posterior;
    let exclusive = posterior.models.iter().all(|m| m.phases.len() == 1);
    let mut text = String::from("# Structural models\n\n");
    if !warnings.is_empty() {
        text.push_str("## Check the fit before using these results\n\nA high posterior probability can still pick the least inaccurate of several poor models.\n\n");
        for warning in warnings {
            writeln!(text, "- {warning}")?;
        }
        text.push('\n');
    }
    if exclusive {
        text.push_str("The candidates are mutually exclusive. Each probability is conditional on the listed candidates, priors, calibrated noise and frozen spectra. It does not measure the abundance of particles in a mixture.\n\n");
    } else {
        text.push_str("The models allow mixtures. Means include absence. The probability of a nonzero contribution and the amount contributed are different quantities.\n\n");
    }
    if let Some(p) = particles {
        text.push_str("## Size by atom count\n\nEach finite particle contains only the absorbing element. All sites contribute equally to the edge step. Size groups pool the supplied shapes.\n\n");
        if exclusive {
            text.push_str(
                "| Atoms | Prior probability | Posterior probability |\n|---:|---:|---:|\n",
            );
            for s in &p.sizes {
                writeln!(
                    text,
                    "| {} | {:.4}% | {:.4}% |",
                    s.atoms,
                    100. * s.contribution.prior_present,
                    100. * s.contribution.p_present
                )?;
            }
        } else {
            text.push_str("| Atoms | Prior probability present | Posterior probability present | Prior mean by number | Mean by number | 95% credible interval by number |\n|---:|---:|---:|---:|---:|---:|\n");
            for (s, prior) in p.sizes.iter().zip(&p.prior_size_means) {
                let c = &s.contribution;
                writeln!(
                    text,
                    "| {} | {:.4}% | {:.4}% | {:.4}% | {:.4}% | {:.4}–{:.4}% |",
                    s.atoms,
                    100. * c.prior_present,
                    100. * c.p_present,
                    100. * prior,
                    100. * c.mean,
                    100. * c.quantiles[0],
                    100. * c.quantiles[2]
                )?;
            }
        }
        if !exclusive {
            writeln!(text, "\nThe edge-fraction prior is converted to particle number for every allocation. A grid step changes a number fraction by at most {:.3} percentage points. This bound is independent of the spectral separation.", 100. * p.max_number_grid_step)?;
        }
        text.push('\n');
    }
    text.push_str("## Models and coordinates\n\nValues in the table pool all libraries for the same label. Each file contains a single prediction's geometry. Open Extended XYZ to keep any periodic cell. Coordinates are Cartesian in Å. Library and structure indices start at zero.\n\n");
    if exclusive {
        text.push_str("| Structure | Label | Prior probability | Posterior probability |\n|---:|---|---:|---:|\n");
    } else if particles.is_some() {
        text.push_str("| Structure | Label | Prior probability present | Posterior probability present | Mean edge fraction | Prior mean by number | Mean by number | 95% credible interval by number |\n|---:|---|---:|---:|---:|---:|---:|---:|\n");
    } else {
        text.push_str("| Structure | Label | Prior probability present | Posterior probability present | Mean edge fraction |\n|---:|---|---:|---:|---:|\n");
    }
    let mut labels = Vec::new();
    for (i, (model, edge)) in geometries[0].iter().zip(&posterior.components).enumerate() {
        let mut label = String::new();
        for c in model.label.chars() {
            if c.is_ascii_punctuation() {
                label.push('\\');
            }
            label.push(if c.is_control() { ' ' } else { c });
        }
        write!(text, "| {i} | {label} |")?;
        labels.push(label);
        if exclusive {
            writeln!(
                text,
                " {:.4}% | {:.4}% |",
                100. * edge.prior_present,
                100. * edge.p_present
            )?;
        } else {
            write!(
                text,
                " {:.4}% | {:.4}% | {:.4}% |",
                100. * edge.prior_present,
                100. * edge.p_present,
                100. * edge.mean
            )?;
            if let Some(p) = particles {
                let s = &p.structures[i];
                write!(
                    text,
                    " {:.4}% | {:.4}% | {:.4}–{:.4}% |",
                    100. * p.prior_structure_means[i],
                    100. * s.mean,
                    100. * s.quantiles[0],
                    100. * s.quantiles[2]
                )?;
            }
            text.push('\n');
        }
    }
    text.push_str("\n## Fitted structures by library\n\n");
    if exclusive {
        text.push_str("Joint probability assigns support to this exact library and label. The probabilities across all files sum to one.\n");
    } else {
        text.push_str("Each contribution includes the library probability. Add the contributions for the same label across libraries to recover its pooled mean.\n");
    }
    let mut files = Vec::new();
    let mut libraries: Vec<_> = result.variants.iter().enumerate().collect();
    libraries.sort_by(|a, b| b.1.posterior.total_cmp(&a.1.posterior));
    for (v, variant) in libraries {
        writeln!(
            text,
            "\n### Library {v} · posterior {:.4}% · prior {:.4}%\n",
            100. * variant.posterior,
            100. * variant.prior
        )?;
        let rank = |i: usize| {
            particles.map_or(variant.joint_edge_means[i], |p| {
                p.variant_structure_means[v][i]
            })
        };
        let mut indices: Vec<_> = (0..geometries[v].len()).collect();
        indices.sort_by(|&a, &b| rank(b).total_cmp(&rank(a)));
        for i in indices {
            let model = &geometries[v][i];
            let stem = format!("library-{v}-structure-{i}");
            let xyz = format!("{stem}.xyz");
            let extxyz = format!("{stem}.extxyz");
            let config = &model.configuration;
            fs::write(directory.join(&xyz), config.to_xyz()?)?;
            fs::write(directory.join(&extxyz), config.to_extxyz()?)?;
            let edge = variant.joint_edge_means[i];
            let mut file = json!({
                "library":v, "structure":i, "label":model.label, "seed":model.seed,
                "atoms":config.atoms.len(), "absorbers":model.absorbers,
                "xyz":xyz, "extxyz":extxyz, "library_posterior":variant.posterior,
                "joint_edge_mean":edge,
            });
            let source = model
                .seed
                .map_or_else(|| "reference".into(), |s| format!("seed {s}"));
            write!(
                text, "- {} · structure {i} · {} atoms · {source} · [Extended XYZ]({extxyz}) · [XYZ]({xyz})",
                labels[i], config.atoms.len()
            )?;
            if exclusive {
                write!(text, " · joint probability {:.4}%", 100. * edge)?;
                file["joint_probability"] = json!(edge);
            } else {
                write!(text, " · edge contribution {:.4}%", 100. * edge)?;
            }
            if let Some(p) = particles {
                let joint = p.variant_structure_means[v][i];
                if !exclusive {
                    write!(text, " · contribution by number {:.4}%", 100. * joint)?;
                }
                file["joint_particle_mean"] = json!(joint);
            }
            if let Some(fit) = variant
                .model_fit
                .as_ref()
                .and_then(|f| f.candidates.iter().find(|c| c.phase == i))
            {
                write!(text, " · fit p = {:.3e}", fit.p_value)?;
            }
            text.push('\n');
            files.push(file);
        }
    }
    // Machine-readable records follow library and spectrum column order.
    files.sort_by_key(|row| (row["library"].as_u64(), row["structure"].as_u64()));
    text.push_str("\nCheck the residuals, uncertainty assumptions and fraction grid in the [full numerical report](report.json). Confidence bounds there apply to edge fractions. All displayed percentages are rounded.\n");
    report["structure_files"] = Value::Array(files);
    fs::write(
        directory.join("report.json"),
        serde_json::to_vec_pretty(report)?,
    )?;
    fs::write(directory.join("REPORT.md"), text)?;
    Ok(())
}
