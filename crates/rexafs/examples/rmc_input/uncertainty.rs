//! Data sensitivity for a finite list of candidate structures. A pair
//! contains two independent estimates of the same unweighted χ(k). Only
//! the first enters the fit. Every candidate sees exactly the same pairs.
use super::*;
use rexafs::rmc::{distance_distribution, PreparedGradient};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::RangeInclusive};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spectra {
    train: Vec<f64>,
    validation: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    k: Vec<f64>,
    pairs: Vec<Spectra>,
}

pub(super) struct Pairs {
    sha256: String,
    rows: Vec<Spectra>,
}

pub(super) fn read(path: &str, k: &[f64]) -> Result<Pairs, Box<dyn Error>> {
    let bytes = fs::read(path)?;
    parse(&bytes, k)
}

fn parse(bytes: &[u8], k: &[f64]) -> Result<Pairs, Box<dyn Error>> {
    let input: Input = serde_json::from_slice(bytes)?;
    if input.k != k || input.pairs.len() < 2 {
        return Err("expected the same k grid and at least two pairs of spectra".into());
    }
    for (i, row) in input.pairs.iter().enumerate() {
        if row.train.len() != k.len() || row.validation.len() != k.len() {
            return Err(
                format!("pair {} must contain two spectra on the entire grid", i + 1).into(),
            );
        }
    }
    Ok(Pairs {
        sha256: sha256(bytes),
        rows: input.pairs,
    })
}

#[derive(Serialize)]
pub(super) struct Fit {
    seed: Option<u64>,
    accepted: usize,
    train: f64,
    validation: f64,
    coordination: f64,
    mean_distance: Option<f64>,
    distance_variance: Option<f64>,
}

// The spectra change, but the physical models, k grid, scoring weights and
// starting seeds are fixed. Retain the reference if no start improved it.
// Dropping those cases would favor hypotheses with poor initial fits.
pub(super) fn fit(
    session: &RmcSession,
    search: &mut PreparedGradient<'_>,
    seeds: RangeInclusive<u64>,
    shell: [f64; 2],
    pairs: &Pairs,
) -> Result<Vec<Fit>, Box<dyn Error>> {
    let mut fits = Vec::with_capacity(pairs.rows.len());
    let data = &session.problem().datasets[0];
    let mut test = data.exafs.clone();
    for pair in &pairs.rows {
        let mut retained = None;
        let mut seed = None;
        let mut accepted = 0;
        let mut train = search.set_observation(&pair.train)?;
        for trial in seeds.clone() {
            if let Some(state) = search.fit(trial)?.state {
                accepted += 1;
                if state.evaluation.score < train {
                    train = state.evaluation.score;
                    retained = Some(state);
                    seed = Some(trial);
                }
            }
        }
        let state = retained.as_ref().unwrap_or(session.initial());
        test.chi.clone_from(&pair.validation);
        let validation = data
            .objective
            .score(&test, &state.evaluation.datasets[0].chi)?;
        let absorbers = data
            .absorbers_by_structure
            .first()
            .unwrap_or(&test.absorbers);
        let neighbors =
            distance_distribution(&state.structures[0].configuration, absorbers, None, &shell)?;
        fits.push(Fit {
            seed,
            accepted,
            train,
            validation,
            coordination: neighbors.coordination,
            mean_distance: neighbors.mean,
            distance_variance: neighbors.variance,
        });
    }
    Ok(fits)
}

pub(super) struct ResultSet {
    pub label: String,
    pub atoms: usize,
    pub seconds: f64,
    pub rows: Vec<Fit>,
}

// Inverse empirical CDF. No interpolation between discrete observations.
fn interval(observations: impl Iterator<Item = f64>) -> Value {
    let mut values: Vec<_> = observations.collect();
    let n = values.len();
    if n == 0 {
        return Value::Null;
    }
    values.sort_unstable_by(f64::total_cmp);
    let quantile = |p: usize| values[(p * n).div_ceil(1000) - 1];
    json!({"count":n, "p025":quantile(25), "median":quantile(500), "p975":quantile(975)})
}

pub(super) fn summary(pairs: Pairs, sets: Vec<ResultSet>, particles: bool) -> Value {
    let mut wins = vec![0usize; sets.len()];
    let mut sizes = BTreeMap::new();
    for set in &sets {
        sizes.insert(set.atoms, 0usize);
    }
    let mut tied = 0;
    let mut tied_sizes = 0;
    for index in 0..pairs.rows.len() {
        let best = sets
            .iter()
            .map(|s| s.rows[index].validation)
            .fold(f64::INFINITY, f64::min);
        let winners: Vec<_> = sets
            .iter()
            .enumerate()
            .filter(|(_, s)| s.rows[index].validation == best)
            .collect();
        let (first, chosen) = winners[0];
        if winners.len() == 1 {
            wins[first] += 1;
        } else {
            tied += 1;
        }
        if winners.iter().all(|(_, s)| s.atoms == chosen.atoms) {
            *sizes.get_mut(&chosen.atoms).unwrap() += 1;
        } else {
            tied_sizes += 1;
        }
    }
    let results: Vec<_> = sets
        .iter()
        .zip(wins)
        .map(|(s, wins)| {
            let rows = &s.rows;
            json!({
                "label": s.label, "atoms": s.atoms, "wins": wins,
                "reference_retained": rows.iter().filter(|r| r.seed.is_none()).count(),
                "seconds": s.seconds, "pairs": rows,
                "train": interval(rows.iter().map(|r| r.train)),
                "validation": interval(rows.iter().map(|r| r.validation)),
                "validation_minus_first": interval(rows.iter().zip(&sets[0].rows)
                    .map(|(row, first)| row.validation - first.validation)),
                "coordination": interval(rows.iter().map(|r| r.coordination)),
                "mean_distance": interval(rows.iter().filter_map(|r| r.mean_distance)),
                "distance_variance": interval(rows.iter().filter_map(|r| r.distance_variance)),
            })
        })
        .collect();
    json!({
        "input_sha256": pairs.sha256, "pair_count": pairs.rows.len(),
        "hypotheses": results, "ties": tied,
        "size_wins": particles.then_some(sizes), "size_ties": particles.then_some(tied_sizes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_grid_pair_count_and_lengths() {
        let row = json!({"train":[0.,1.],"validation":[0.2,0.8]});
        let mut input = json!({"k":[3.,4.],"pairs":[row.clone(),row]});
        let parse_for = |v: &Value, k: &[f64]| parse(&serde_json::to_vec(v).unwrap(), k);
        let k = [3., 4.];
        assert!(parse_for(&input, &k).is_ok());
        assert!(parse_for(&input, &[3., 5.]).is_err());
        input["pairs"][0]["train"] = json!([1.]);
        assert!(parse_for(&input, &k).is_err());
        input["pairs"].as_array_mut().unwrap().remove(0);
        assert!(parse_for(&input, &k).is_err());
    }

    #[test]
    fn counts_sizes_without_interpolating_or_breaking_ties_by_order() {
        let set = |label: &str, atoms: usize, scores: [f64; 3]| ResultSet {
            label: label.into(),
            atoms,
            seconds: 0.,
            rows: scores
                .into_iter()
                .map(|validation| Fit {
                    seed: None,
                    accepted: 0,
                    train: 1.,
                    validation,
                    coordination: 0.,
                    mean_distance: None,
                    distance_variance: None,
                })
                .collect(),
        };
        let pairs = Pairs {
            sha256: String::new(),
            rows: (0..3)
                .map(|_| Spectra {
                    train: vec![],
                    validation: vec![],
                })
                .collect(),
        };
        let s = summary(
            pairs,
            vec![
                set("A", 13, [1., 2., 4.]),
                set("B", 13, [1., 3., 3.]),
                set("C", 19, [2., 2., 1.]),
            ],
            true,
        );
        assert_eq!(s["size_wins"], json!({"13":1,"19":1}));
        assert_eq!(s["size_ties"], 1);
        assert_eq!(s["ties"], 2);
        assert_eq!(s["hypotheses"][2]["wins"], 1);
        assert_eq!(s["hypotheses"][2]["validation_minus_first"]["median"], 0.);
        assert!(s["hypotheses"][1]["mean_distance"].is_null());
        assert_eq!(interval([13., 19.].into_iter())["median"], 13.);
        assert_eq!(interval((1..=100).map(f64::from))["p975"], 98.);
    }
}
