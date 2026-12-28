//! Geometry attached to one column of a frozen EXAFS library.
use rexafs::rmc::Configuration;
use serde::{Deserialize, Serialize};

/// Preserve the exact structure used to predict the column. Repeat its label
/// and seed so a comparison can detect accidental reordering. A null seed means
/// the unmodified reference won. Absorber indices are zero-based.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryStructure {
    pub label: String,
    pub seed: Option<u64>,
    pub configuration: Configuration,
    pub absorbers: Vec<usize>,
}
