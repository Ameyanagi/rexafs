//! Reuse a reviewed single-spectrum EXAFS model on Live outputs. FEFF files are
//! frozen with the recipe; each fit starts from the same recorded variables.
use super::*;
use crate::{
    fitting::{FitHistoryEntry, FitPathSpec, FitRanges, FitVarSpec},
    params::RequiredStage,
};
use rexafs::prelude::FeffFitResult;

#[derive(Clone, Serialize, Deserialize)]
pub struct ExafsRecipe {
    pub name: String,
    pub paths: Vec<(FitPathSpec, crate::project::FrozenPath)>,
    pub variables: Vec<FitVarSpec>,
    pub ranges: FitRanges,
}
impl ExafsRecipe {
    pub fn capture(fit: &FitHistoryEntry) -> Result<Self, String> {
        if fit.joint.is_some() {
            return Err("Choose a saved single-spectrum EXAFS fit".into());
        }
        let paths: Vec<_> = fit
            .paths
            .iter()
            .filter(|p| p.enabled)
            .map(|p| (p.clone(), Default::default()))
            .collect();
        if paths.is_empty() {
            return Err("The saved fit has no enabled scattering paths".into());
        }
        Ok(Self {
            name: format!("{} · fit #{}", fit.group, fit.id),
            paths,
            variables: fit.vars.clone(),
            ranges: fit.ranges.clone(),
        })
    }
    /// Freeze path bytes on the preview worker before the session can start.
    pub fn freeze_paths(&mut self) -> Result<(), String> {
        let mut total = 0usize;
        for (spec, bytes) in &mut self.paths {
            let data =
                std::fs::read(&spec.file).map_err(|e| format!("{}: {e}", spec.file.display()))?;
            total = total.saturating_add(data.len());
            *bytes = data.into();
            if total > 64 * 1024 * 1024 {
                return Err("Live EXAFS paths exceed 64 MiB".into());
            }
        }
        Ok(())
    }
    /// Preview and acquisition both use the session's processing weight and k window
    /// when following is enabled. A missing exponent defaults to 2. Explicit
    /// fit weights are preserved in the result, including simultaneous weights.
    pub fn evaluate(
        &self,
        spectrum: &rexafs::prelude::XASSpectrum,
        settings: &crate::params::PipelineParams,
        directory: &Path,
    ) -> Result<FeffFitResult, String> {
        let paths = self.materialize_paths(directory)?;
        let ranges = self.ranges.resolved_with_params(settings);
        crate::fitting::run_spectrum_fit(spectrum, &paths, &self.variables, &ranges)
    }

    /// Materialize the frozen FEFF bytes for fitting and geometry readout.
    pub fn materialize_paths(&self, directory: &Path) -> Result<Vec<FitPathSpec>, String> {
        std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
        let mut paths = Vec::new();
        for (spec, bytes) in &self.paths {
            let bytes = bytes.as_bytes()?;
            let mut spec = spec.clone();
            spec.file = directory.join(format!("exafs-path-{}.dat", digest(bytes)));
            super::store::publish(&spec.file, bytes)?;
            paths.push(spec);
        }
        Ok(paths)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ExafsRow {
    pub key: String,
    pub group: GroupId,
    pub source: PathBuf,
    pub channel: String,
    pub label: String,
    pub artifact: PathBuf,
    pub artifact_digest: String,
    pub r_factor: Option<f64>,
    pub converged: bool,
    pub notices: Vec<String>,
    pub error: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct ExafsRecord {
    pub key: String,
    pub group: GroupId,
    pub label: String,
    pub result: Result<FeffFitResult, String>,
}
pub fn read_exafs(row: &ExafsRow) -> Result<ExafsRecord, String> {
    let record: ExafsRecord = crate::analysis_store::read(&row.artifact, &row.artifact_digest)?;
    if record.key != row.key || record.group != row.group {
        return Err("Retained EXAFS fit identity mismatch".into());
    }
    Ok(record)
}

/// Diagnostic counters for incremental EXAFS reconciliation and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExafsStats {
    pub record_reads: usize,
    pub index_reads: usize,
    pub fits_computed: usize,
}

fn group_exafs_identity(
    store: &LiveStore,
    group: &DerivedSpectrum,
) -> Result<(String, GroupId, PathBuf), String> {
    let source = group
        .source
        .clone()
        .ok_or("Live output has no retained arrays")?;
    let id = group
        .group_id
        .clone()
        .ok_or("Live output has no identity")?;
    let key =
        digest(&serde_json::to_vec(&(&store.config.id, &id, &source)).map_err(|e| e.to_string())?);
    Ok((key, id, source))
}

fn read_existing_index(
    store: &LiveStore,
    key: &str,
    id: &GroupId,
    stats: &mut ExafsStats,
) -> Result<Option<ExafsRow>, String> {
    let index = store.directory.join(format!("exafs-{key}.json"));
    if !index.exists() {
        return Ok(None);
    }
    stats.index_reads += 1;
    let row: ExafsRow = serde_json::from_slice(&std::fs::read(&index).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if row.key != key || &row.group != id {
        return Err("Retained EXAFS index identity mismatch".into());
    }
    Ok(Some(row))
}

#[allow(clippy::too_many_arguments)]
fn compute_and_publish_exafs(
    store: &LiveStore,
    recipe: &ExafsRecipe,
    group: &DerivedSpectrum,
    key: String,
    id: GroupId,
    source: PathBuf,
    cancel: &AtomicBool,
    stats: &mut ExafsStats,
) -> Result<Option<ExafsRow>, String> {
    let mut settings = store.config.settings.clone();
    if let Some(p) = &group.params {
        settings.import = p.import.clone();
    }
    let result = group
        .prepare(&settings, RequiredStage::Background)
        .and_then(|s| recipe.evaluate(&s, &settings, &store.directory));
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let record = ExafsRecord {
        key: key.clone(),
        group: id.clone(),
        label: group.label.clone(),
        result,
    };
    let (artifact, artifact_digest) = crate::analysis_store::retain(&store.directory, &record)?;
    let row = ExafsRow {
        key: key.clone(),
        group: id,
        source,
        label: group.label.clone(),
        channel: group
            .operation
            .as_ref()
            .and_then(|o| o.parameters["channel"].as_str())
            .unwrap_or("Signal")
            .into(),
        artifact,
        artifact_digest,
        r_factor: record.result.as_ref().ok().map(|r| r.r_factor),
        converged: record
            .result
            .as_ref()
            .is_ok_and(|r| r.solver_report.as_ref().is_some_and(|r| r.converged)),
        notices: record
            .result
            .as_ref()
            .map(crate::fitting::fit_result_notices)
            .unwrap_or_default(),
        error: record.result.as_ref().err().cloned(),
    };
    let index = store.directory.join(format!("exafs-{key}.json"));
    super::store::publish(
        &index,
        &serde_json::to_vec(&row).map_err(|e| e.to_string())?,
    )?;
    stats.fits_computed += 1;
    Ok(Some(row))
}

/// Incremental EXAFS reconciliation state owned by [`LiveEngine`].
/// Tracks resolved fit keys and unresolved identities so idle polls perform no
/// historical ledger decodes or fit index reads after recovery.
#[derive(Default)]
pub(super) struct ExafsTracker {
    last_rowid: i64,
    known: BTreeSet<String>,
    pending: Vec<(String, DerivedSpectrum)>,
    pub(super) stats: ExafsStats,
}

impl ExafsTracker {
    pub(super) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn recover(
        &mut self,
        store: &LiveStore,
        averages: &[LiveAverage],
        cancel: &AtomicBool,
    ) -> Result<Vec<ExafsRow>, String> {
        *self = Self::default();
        self.update(store, averages, false, cancel)
    }

    pub(super) fn update(
        &mut self,
        store: &LiveStore,
        changed_averages: &[LiveAverage],
        compute: bool,
        cancel: &AtomicBool,
    ) -> Result<Vec<ExafsRow>, String> {
        let Some(recipe) = &store.config.exafs else {
            return Ok(Vec::new());
        };
        if store.config.merge == LiveMerge::Individual {
            let records = store.records_after(self.last_rowid)?;
            self.stats.record_reads += records.len();
            for (rowid, record) in records {
                for frame in record.frames {
                    let (key, _, _) = group_exafs_identity(store, &frame.group)?;
                    if self.known.insert(key.clone()) {
                        self.pending.push((key, frame.group));
                    }
                }
                self.last_rowid = rowid;
            }
        } else {
            for average in changed_averages {
                if let Ok(group) = &average.group {
                    let (key, _, _) = group_exafs_identity(store, group)?;
                    if self.known.insert(key.clone()) {
                        self.pending.push((key, group.clone()));
                    }
                }
            }
        }
        // Commit the queue only after all index reads and writes succeed.
        // On error, retry from the retained indexes so earlier completed fits
        // still reach the UI without running the solver again.
        let mut rows = Vec::new();
        for (key, group) in &self.pending {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let (_, id, source) = group_exafs_identity(store, group)?;
            if let Some(row) = read_existing_index(store, key, &id, &mut self.stats)? {
                rows.push(row);
            } else if compute {
                let Some(row) = compute_and_publish_exafs(
                    store,
                    recipe,
                    group,
                    key.clone(),
                    id,
                    source,
                    cancel,
                    &mut self.stats,
                )?
                else {
                    break;
                };
                rows.push(row);
            }
        }
        if !rows.is_empty() {
            if compute {
                self.pending.drain(..rows.len());
            } else {
                // Recovery can find missing indexes between completed fits.
                let ready: BTreeSet<_> = rows.iter().map(|r| &r.key).collect();
                self.pending.retain(|(key, _)| !ready.contains(key));
            }
        }
        Ok(rows)
    }
}

/// Run a single pass with no previous session state for the fixture tests.
#[cfg(test)]
pub fn build_exafs(
    store: &LiveStore,
    averages: &[LiveAverage],
    compute: bool,
    cancel: &AtomicBool,
) -> Result<Vec<ExafsRow>, String> {
    ExafsTracker::default().update(store, averages, compute, cancel)
}
