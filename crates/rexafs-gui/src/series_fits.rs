//! Retained, independent EXAFS fits for every frame of a frozen named series.
//! Curves live in checksum-verified artifacts; small covariance summaries allow
//! expression trends without fitting again. See doc/series-fitting.md.
use crate::{
    fit_details::{Estimate, PathFitDetails},
    fitting::{FitPathSpec, FitRanges, PreparedFit},
    group_identity::GroupId,
    live::ExafsRecipe,
    params::PipelineParams,
    series_measurements::{
        FrameInput, FrameStatus, SeriesDefinition, SeriesFrame, resolved_preparation,
    },
};
use rayon::prelude::*;
use rexafs::prelude::{FeffFitResult, FitVariables};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct FitTrend {
    pub name: String,
    pub expression: String,
    /// Display unit, supplied by the analyst; expressions do not infer units.
    pub unit: String,
    /// Enabled-path index supplying `reff` (Å) and `degen` (dimensionless).
    pub path: Option<usize>,
}
impl FitTrend {
    pub fn label(&self) -> String {
        if self.unit.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.unit)
        }
    }
}

/// Plot choices include all model variables and each path's half-path length.
/// Arbitrary variable names do not imply physical units.
pub fn default_trends(model: &ExafsRecipe) -> Vec<FitTrend> {
    model
        .paths
        .iter()
        .enumerate()
        .map(|(i, (p, _))| FitTrend {
            name: format!("{} · R", p.label),
            expression: format!(
                "reff + ({})",
                if p.deltar.trim().is_empty() {
                    "0"
                } else {
                    &p.deltar
                }
            ),
            unit: "Å".into(),
            path: Some(i),
        })
        .chain(model.variables.iter().map(|v| FitTrend {
            name: v.name.clone(),
            expression: v.name.clone(),
            unit: String::new(),
            path: None,
        }))
        .collect()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SeriesFitRun {
    pub id: GroupId,
    pub created: String,
    pub software: String,
    pub series: SeriesDefinition,
    pub model: ExafsRecipe,
    #[serde(with = "crate::project::fit_rows")]
    pub rows: Vec<SeriesFitRow>,
    pub trends: Vec<FitTrend>,
    pub complete: bool,
    pub cancelled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_error: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SeriesFitRow {
    pub frame: SeriesFrame,
    pub settings: Arc<PipelineParams>,
    pub source_digest: Option<String>,
    pub input_revision: Option<String>,
    pub status: FrameStatus,
    pub reason: Option<String>,
    pub summary: Option<FitSummary>,
    pub artifact: Option<PathBuf>,
    pub artifact_digest: Option<String>,
    /// Shared by plot workers and the inspector for this immutable fit revision.
    #[serde(skip)]
    pub(crate) estimates: Arc<Mutex<Vec<CachedEstimate>>>,
}

pub(crate) struct CachedEstimate {
    path: Option<usize>,
    expression: String,
    value: Option<Estimate>,
}

impl SeriesFitRow {
    pub fn estimate(&self, trend: &FitTrend) -> Option<Estimate> {
        let summary = self.summary.as_ref()?;
        let mut estimates = self.estimates.lock().unwrap();
        if let Some(entry) = estimates
            .iter()
            .find(|e| e.path == trend.path && e.expression == trend.expression)
        {
            return entry.value.clone();
        }
        let value = summary.estimate(trend);
        estimates.push(CachedEstimate {
            path: trend.path,
            expression: trend.expression.clone(),
            value: value.clone(),
        });
        value
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct FitSummary {
    pub variables: FitVariables,
    pub varying_names: Vec<String>,
    pub covariance: Option<Vec<Vec<f64>>>,
    pub paths: Vec<PathFitDetails>,
    pub r_factor: f64,
    pub converged: bool,
    pub notices: Vec<String>,
}
impl FitSummary {
    /// First-order J C Jᵀ propagation using all parameter correlations. FEFF
    /// geometry is held exact; absent covariance never becomes a zero error bar.
    pub fn estimate(&self, trend: &FitTrend) -> Option<Estimate> {
        let path = trend.path.and_then(|i| self.paths.get(i));
        let result = FeffFitResult {
            variables: self.variables.clone(),
            varying_names: self.varying_names.clone(),
            covariance: self.covariance.clone(),
            ..Default::default()
        };
        crate::fit_details::estimate(
            &trend.expression,
            path.and_then(|p| p.reff),
            path.and_then(|p| p.degeneracy),
            &result,
        )
    }
}

#[derive(Serialize, Deserialize)]
pub struct SeriesFitRecord {
    pub schema: u32,
    pub group: GroupId,
    pub input_revision: String,
    pub source_digest: String,
    pub settings: Arc<PipelineParams>,
    pub preparation: serde_json::Value,
    pub result: FeffFitResult,
}

pub fn root() -> Result<PathBuf, String> {
    let parent = crate::settings::env_var_os("SETTINGS")
        .and_then(|p| PathBuf::from(p).parent().map(Path::to_path_buf))
        .or_else(crate::settings::app_dir)
        .ok_or("Application storage unavailable")?;
    Ok(parent.join("series-fits"))
}
pub fn read(row: &SeriesFitRow) -> Result<SeriesFitRecord, String> {
    let record: SeriesFitRecord = crate::analysis_store::read(
        row.artifact.as_ref().ok_or("No fit for this frame")?,
        row.artifact_digest
            .as_deref()
            .ok_or("Missing fit checksum")?,
    )?;
    if record.schema != 1
        || record.group != row.frame.group
        || Some(&record.input_revision) != row.input_revision.as_ref()
        || Some(&record.source_digest) != row.source_digest.as_ref()
    {
        return Err("Retained series fit identity mismatch".into());
    }
    Ok(record)
}
impl SeriesFitRun {
    pub fn new(series: SeriesDefinition, model: ExafsRecipe, inputs: &[FrameInput]) -> Self {
        let trends = default_trends(&model);
        let mut settings = crate::series_measurements::storage::SettingsPool::default();
        let fallback = Arc::<PipelineParams>::default();
        let rows = series
            .frames
            .iter()
            .enumerate()
            .map(|(i, frame)| SeriesFitRow {
                frame: frame.clone(),
                settings: inputs
                    .get(i)
                    .map(|s| settings.intern(&s.settings))
                    .unwrap_or_else(|| fallback.clone()),
                estimates: Default::default(),
                source_digest: None,
                input_revision: None,
                status: FrameStatus::Pending,
                reason: None,
                summary: None,
                artifact: None,
                artifact_digest: None,
            })
            .collect();
        Self {
            id: GroupId::new_result(),
            created: chrono::Utc::now().to_rfc3339(),
            software: env!("CARGO_PKG_VERSION").into(),
            series,
            model,
            rows,
            trends,
            complete: false,
            cancelled: false,
            setup_error: None,
        }
    }
    /// Snapshot all identities before the first fit. Changed sources become
    /// failed frames rather than silently mixing input revisions within a run.
    pub fn freeze(
        &mut self,
        inputs: &[FrameInput],
        cancelled: impl Fn() -> bool,
    ) -> Result<(), String> {
        if inputs.len() != self.rows.len() {
            return Err("Series input count changed".into());
        }
        self.model.freeze_paths()?;
        for (row, input) in self.rows.iter_mut().zip(inputs) {
            if cancelled() {
                break;
            }
            if input.group != row.frame.group {
                return Err("Series input order changed".into());
            }
            match input.revision() {
                Ok((source, revision)) => {
                    row.source_digest = Some(source);
                    row.input_revision = Some(revision);
                }
                Err(error) => {
                    row.status = FrameStatus::Unavailable;
                    row.reason = Some(error);
                }
            }
        }
        Ok(())
    }
    pub fn fail_setup(&mut self, error: String) {
        self.mark_pending(
            FrameStatus::Failed,
            "Fit setup failed. Review the run details.",
        );
        self.setup_error = Some(error);
    }

    /// Loading unfinished work does not imply that a user requested Stop.
    pub fn interrupt(&mut self) {
        self.mark_pending(
            FrameStatus::Failed,
            "Run interrupted before this frame was fitted",
        );
    }

    fn mark_pending(&mut self, status: FrameStatus, reason: &str) {
        for row in &mut self.rows {
            if row.status == FrameStatus::Pending {
                row.status = status;
                row.reason = Some(reason.into());
            }
        }
    }

    pub fn finish(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
        self.complete = !cancelled;
        if cancelled {
            self.mark_pending(
                FrameStatus::Cancelled,
                "Stopped before this frame was fitted",
            );
        }
    }

    /// Frames worth inspecting after a run. A deliberate stop leaves the
    /// remaining frames unattempted, so they are excluded from review.
    pub fn issue_frames(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let issue = match row.status {
                    FrameStatus::Failed | FrameStatus::Unavailable => true,
                    FrameStatus::Succeeded => row.summary.as_ref().is_none_or(|s| !s.converged),
                    FrameStatus::Pending | FrameStatus::Cancelled => false,
                };
                issue.then_some(i)
            })
            .collect()
    }

    pub fn status(&self) -> String {
        if let Some(error) = &self.setup_error {
            return format!("Fit setup failed. {error}");
        }
        let converged = self
            .rows
            .iter()
            .filter(|r| r.summary.as_ref().is_some_and(|s| s.converged))
            .count();
        let suffix = if self.cancelled {
            " · stopped"
        } else if !self.complete {
            " · interrupted"
        } else {
            ""
        };
        format!("{converged} / {} converged{suffix}", self.rows.len())
    }
}

/// A frozen recipe supplies one FEFF model, including the geometry used by
/// the uncertainty calculation. Storage errors must surface before any fit.
pub struct PreparedSeriesFit {
    fit: PreparedFit,
    paths: Vec<FitPathSpec>,
    ranges: FitRanges,
    directory: PathBuf,
}

impl PreparedSeriesFit {
    pub fn new(model: &ExafsRecipe, directory: &Path) -> Result<Self, String> {
        if directory.is_symlink() {
            return Err(format!(
                "Analysis storage at {} cannot be a symlink",
                directory.display()
            ));
        }
        let paths = model
            .materialize_paths(directory)
            .and_then(|paths| {
                tempfile::tempfile_in(directory).map_err(|e| e.to_string())?;
                Ok(paths)
            })
            .map_err(|e| format!("Check fit storage at {}. {e}", directory.display()))?;
        let fit = PreparedFit::new(&paths, &model.variables)?;
        Ok(Self {
            fit,
            paths,
            ranges: model.ranges.clone(),
            directory: directory.into(),
        })
    }

    /// Rayon preserves the input order when collecting this indexed iterator.
    /// The caller limits each batch to two frames and checks Stop between batches.
    pub fn batch(&self, frames: &[(FrameInput, SeriesFitRow)]) -> Vec<SeriesFitRow> {
        frames
            .par_iter()
            .map(|(input, row)| self.calculate(input, row))
            .collect()
    }

    fn calculate(&self, input: &FrameInput, row: &SeriesFitRow) -> SeriesFitRow {
        let mut row = row.clone();
        if row.status != FrameStatus::Pending {
            return row;
        }
        let result = (|| {
            if input.group != row.frame.group {
                return Err("Series input identity changed".into());
            }
            let (spectrum, source, revision) = input.prepare_for_fit(
                row.input_revision
                    .as_deref()
                    .ok_or("Input revision unavailable")?,
            )?;
            let ranges = self.ranges.resolved_with_params(&input.settings);
            let result = self.fit.run(&spectrum, &ranges)?;
            let summary = FitSummary {
                variables: result.variables.clone(),
                varying_names: result.varying_names.clone(),
                covariance: result.covariance.clone(),
                paths: crate::fit_details::snapshot_with_geometry(
                    self.paths
                        .iter()
                        .filter(|p| p.enabled)
                        .zip(self.fit.geometry.iter().cloned().map(Some)),
                    &result,
                ),
                r_factor: result.r_factor,
                converged: result.solver_report.as_ref().is_some_and(|r| r.converged),
                notices: result.warnings.iter().map(|w| format!("{w:?}")).collect(),
            };
            let record = SeriesFitRecord {
                schema: 1,
                group: input.group.clone(),
                input_revision: revision,
                source_digest: source,
                settings: row.settings.clone(),
                preparation: resolved_preparation(&spectrum),
                result,
            };
            let (artifact, digest) = crate::analysis_store::retain(&self.directory, &record)?;
            Ok::<_, String>((summary, artifact, digest))
        })();
        match result {
            Ok((summary, artifact, digest)) => {
                row.estimates = Default::default();
                row.summary = Some(summary);
                row.artifact = Some(artifact);
                row.artifact_digest = Some(digest);
                row.status = FrameStatus::Succeeded;
            }
            Err(error) => {
                row.reason = Some(error);
                row.status = FrameStatus::Failed;
            }
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fitting::{FitPathSpec, FitRanges, FitVarSpec},
        project::{self, DataStorage, ProjectFile},
    };

    fn cu_fixture() -> (
        tempfile::TempDir,
        Vec<FrameInput>,
        SeriesDefinition,
        ExafsRecipe,
    ) {
        let tmp = tempfile::tempdir().unwrap();
        let core = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rexafs/tests");
        let source = tmp.path().join("cu.xdi");
        std::fs::copy(
            core.join("fixtures/analysis/cu-mixtures/standards/cufoil_abs.xdi"),
            &source,
        )
        .unwrap();
        let path = tmp.path().join("feff.dat");
        std::fs::copy(core.join("testfiles/feffcu01.dat"), &path).unwrap();
        let mut spec = FitPathSpec::standard(path.clone(), 1);
        spec.e0 = "e0".into();
        spec.sigma2 = "ss".into();
        spec.deltar = "dr".into();
        spec.label = "Cu–Cu".into();
        let model = ExafsRecipe {
            name: "Cu first shell".into(),
            paths: vec![(spec, Default::default())],
            ranges: FitRanges::default(),
            variables: [
                ("amp", 0.9, Some(0.5), Some(1.5)),
                ("e0", 0., None, None),
                ("dr", 0., Some(-0.3), Some(0.3)),
                ("ss", 0.003, Some(0.), None),
            ]
            .into_iter()
            .map(|(name, value, min, max)| FitVarSpec {
                name: name.into(),
                value,
                min,
                max,
                vary: true,
                expr: None,
            })
            .collect(),
        };
        let inputs: Vec<_> = (0..3)
            .map(|i| FrameInput {
                group: GroupId::new_result(),
                label: format!("Cu {i}"),
                path: if i == 1 {
                    tmp.path().join("missing.xdi")
                } else {
                    source.clone()
                },
                derived: None,
                settings: Default::default(),
                recipe: None,
            })
            .collect();
        let series = SeriesDefinition {
            id: GroupId::new_result(),
            revision: 1,
            name: "Cu replay".into(),
            ordering: "explicit".into(),
            coordinate: Default::default(),
            frames: inputs
                .iter()
                .enumerate()
                .map(|(i, s)| SeriesFrame {
                    id: GroupId::new_result(),
                    group: s.group.clone(),
                    label: s.label.clone(),
                    sequence: i + 1,
                    coordinate: Some(i as f64 * 10.),
                    acquired_at: None,
                })
                .collect(),
        };
        (tmp, inputs, series, model)
    }

    #[test]
    fn cu_series_retains_curves_geometry_errors_and_portable_history() {
        let (tmp, inputs, series, model) = cu_fixture();
        let mut run = SeriesFitRun::new(series, model, &inputs);
        run.freeze(&inputs, || false).unwrap();
        std::fs::remove_file(&run.model.paths[0].0.file).unwrap();
        let artifacts = tmp.path().join("fits");
        let prepared = PreparedSeriesFit::new(&run.model, &artifacts).unwrap();
        std::fs::remove_file(&prepared.paths[0].file).unwrap();
        for (row, input) in run.rows.iter_mut().zip(&inputs) {
            *row = prepared.calculate(input, row);
        }
        run.finish(false);
        assert_eq!(run.rows[1].status, FrameStatus::Unavailable);
        assert_eq!(run.issue_frames(), [1]);
        let mut review = run.clone();
        review.rows[0].summary.as_mut().unwrap().converged = false;
        review.rows[2].status = FrameStatus::Failed;
        assert_eq!(review.issue_frames(), [0, 1, 2]);
        let first = run.rows[0].summary.as_ref().expect("Cu should fit");
        assert!(first.converged);
        assert!(first.paths[0].scatterers.is_some());
        assert!(first.r_factor < 0.02);
        let distance = run.rows[0].estimate(&run.trends[0]).unwrap();
        let mut renamed = run.trends[0].clone();
        renamed.name = "Same distance".into();
        assert_eq!(
            run.rows[0].clone().estimate(&renamed).unwrap().value,
            distance.value
        );
        assert_eq!(run.rows[0].estimates.lock().unwrap().len(), 1);
        renamed.path = None;
        assert!(run.rows[0].estimate(&renamed).is_none());
        assert_eq!(run.rows[0].estimates.lock().unwrap().len(), 2);
        let dr = first
            .estimate(&FitTrend {
                name: "dr".into(),
                expression: "dr".into(),
                unit: "Å".into(),
                path: None,
            })
            .unwrap();
        assert!((distance.value - first.paths[0].reff.unwrap() - dr.value).abs() < 1e-10);
        assert!((distance.stderr.unwrap() - dr.stderr.unwrap()).abs() < 1e-8);
        assert!(distance.stderr.unwrap() > 0.);
        assert_eq!(
            first.r_factor,
            run.rows[2].summary.as_ref().unwrap().r_factor
        );
        let record = read(&run.rows[0]).unwrap();
        assert!(!record.result.k.is_empty());
        assert!(!record.preparation.is_null());
        let mut changed = inputs[2].clone();
        changed.settings.e0 = Some(8990.);
        let mut pending = run.rows[2].clone();
        pending.status = FrameStatus::Pending;
        let rejected = prepared.calculate(&changed, &pending);
        assert!(rejected.reason.unwrap().contains("Inputs changed"));
        let mut forged = run.rows[0].clone();
        forged.frame.group = GroupId::new_result();
        assert!(read(&forged).err().unwrap().contains("identity"));
        let mut project = ProjectFile::default();
        project.series_measurements.series.push(run.series.clone());
        project.series_measurements.fit_runs.push(Arc::new(run));
        let portable = tmp.path().join("series.rxs");
        project::save_with_storage(&portable, &project, DataStorage::Embedded).unwrap();
        std::fs::remove_dir_all(&artifacts).unwrap();
        std::fs::remove_file(&inputs[0].path).unwrap();
        let restored =
            project::load_with_cache_root(&portable, || Ok(tmp.path().join("restore"))).unwrap();
        let run = &restored.series_measurements.fit_runs[0];
        assert_eq!(run.rows.len(), 3);
        assert!(run.rows[0].estimates.lock().unwrap().is_empty());
        assert!(Arc::ptr_eq(&run.rows[0].settings, &run.rows[2].settings));
        assert_eq!(run.rows[2].frame.sequence, 3);
        assert!(read(&run.rows[0]).is_ok());
        assert!(read(&run.rows[2]).is_ok());
        assert!(
            run.rows[0]
                .summary
                .as_ref()
                .unwrap()
                .estimate(&run.trends[0])
                .unwrap()
                .stderr
                .is_some()
        );
    }

    #[test]
    fn series_and_live_resolve_processing_weights_and_keep_explicit_weights() {
        let (tmp, mut inputs, mut series, mut model) = cu_fixture();
        inputs.remove(1);
        series.frames.remove(1);
        let directory = tmp.path().join("fits");
        // History contains the single weight resolved on the original spectrum.
        model.ranges = model.ranges.resolved(Some(2.));
        inputs[0].settings.fft_kweight = Some(1.);
        inputs[1].settings.fft_kweight = Some(3.);
        inputs[1].settings.fft_window = Some(rexafs::prelude::FTWindow::Hanning);
        inputs[1].settings.fft_dk = Some(2.);
        inputs[1].settings.fft_dk2 = Some(1.);
        for (copied, follow) in [(false, true), (true, true), (true, false)] {
            if copied {
                inputs[0].settings = inputs[1].settings.clone();
            }
            if !follow {
                model.ranges.follow_window = false;
                model.ranges.follow_transform = false;
                model.ranges.kweights = vec![2., 1., 3.];
            }
            let mut run = SeriesFitRun::new(series.clone(), model.clone(), &inputs);
            run.freeze(&inputs, || false).unwrap();
            let prepared = PreparedSeriesFit::new(&run.model, &directory).unwrap();
            let frames: Vec<_> = inputs.iter().cloned().zip(run.rows).collect();
            let rows = prepared.batch(&frames);
            for (i, row) in rows.iter().enumerate() {
                let expected = if follow {
                    vec![inputs[i].settings.fft_kweight.unwrap()]
                } else {
                    vec![2., 1., 3.]
                };
                assert_eq!(row.frame.group, inputs[i].group);
                let record = read(row).unwrap();
                assert_eq!(record.result.kweight, expected[0]);
                assert_eq!(record.result.kweights, expected);
                // The model follows the frame's taper independently of k-weight.
                let transform = model
                    .ranges
                    .resolved_with_params(&inputs[i].settings)
                    .transform();
                let reference = rexafs::xafs::fitting::transform::apply_kweight_transform(
                    &record.result.k,
                    &record.result.data_chi,
                    &transform,
                    expected[0],
                )
                .unwrap();
                assert_eq!(record.result.kwin, reference.r_space.kwin);
                if !copied || !follow {
                    let (spectrum, _, _) =
                        inputs[i].prepare_for_fit(&record.input_revision).unwrap();
                    let live = run
                        .model
                        .evaluate(&spectrum, &inputs[i].settings, &directory)
                        .unwrap();
                    assert_eq!(live.kweights, expected);
                    assert_eq!(live.kwin, record.result.kwin);
                    assert_eq!(record.result.r_factor, live.r_factor);
                }
            }
        }
    }

    #[test]
    fn setup_failures_survive_reopen_and_only_stop_marks_cancelled() {
        let (tmp, inputs, series, model) = cu_fixture();
        let mut stopped = SeriesFitRun::new(series, model, &inputs);
        let mut missing = stopped.clone();
        missing.model.paths[0].0.file = tmp.path().join("moved-feff.dat");
        let error = missing.freeze(&inputs, || false).unwrap_err();
        missing.fail_setup(error);
        let mut restored: SeriesFitRun =
            serde_json::from_slice(&serde_json::to_vec(&missing).unwrap()).unwrap();
        restored.interrupt();
        assert!(restored.status().contains("moved-feff.dat"));
        assert!(!restored.status().contains("stopped"));
        assert!(!restored.cancelled);
        assert!(
            restored
                .rows
                .iter()
                .all(|r| r.status == FrameStatus::Failed)
        );

        let mut storage = stopped.clone();
        storage.freeze(&inputs, || false).unwrap();
        let blocked = tmp.path().join("not-a-directory");
        std::fs::write(&blocked, b"file").unwrap();
        let error = PreparedSeriesFit::new(&storage.model, &blocked)
            .err()
            .unwrap();
        storage.fail_setup(error);
        assert!(storage.status().contains("not-a-directory"));
        assert!(!storage.cancelled);
        assert_eq!(storage.rows[0].status, FrameStatus::Failed);
        assert_eq!(storage.rows[1].status, FrameStatus::Unavailable);

        let mut interrupted = stopped.clone();
        interrupted.interrupt();
        assert!(interrupted.status().contains("interrupted"));
        assert!(!interrupted.cancelled);
        stopped.freeze(&inputs, || true).unwrap();
        stopped.finish(true);
        assert!(stopped.status().contains("stopped"));
        assert!(stopped.issue_frames().is_empty());
        assert!(
            stopped
                .rows
                .iter()
                .all(|r| r.status == FrameStatus::Cancelled)
        );
    }

    #[test]
    #[ignore = "timing probe for two concurrent Series fits against sequential execution"]
    fn benchmark_prepared_cu_series() {
        let (tmp, inputs, series, model) = cu_fixture();
        let mut run = SeriesFitRun::new(series, model, &inputs);
        run.freeze(&inputs, || false).unwrap();
        let frames: Vec<_> = (0..8)
            .map(|i| {
                let mut row = run.rows[0].clone();
                let mut input = inputs[0].clone();
                input.group = GroupId::new_result();
                row.frame.group = input.group.clone();
                row.frame.sequence = i + 1;
                (input, row)
            })
            .collect();
        let mut reference = Vec::new();
        for width in [1, 2] {
            let directory = tmp.path().join(format!("fits-{width}"));
            let prepared = PreparedSeriesFit::new(&run.model, &directory).unwrap();
            let start = std::time::Instant::now();
            let rows: Vec<_> = frames
                .chunks(width)
                .flat_map(|chunk| prepared.batch(chunk))
                .collect();
            eprintln!(
                "Cu, {} frames, batch width {width}: {:?}",
                rows.len(),
                start.elapsed()
            );
            let results: Vec<_> = rows
                .iter()
                .map(|row| (row.frame.sequence, read(row).unwrap().result.r_factor))
                .collect();
            if width == 1 {
                reference = results;
            } else {
                assert_eq!(results, reference);
            }
        }
    }

    #[test]
    fn expressions_include_covariance_constraints_and_missing_errors() {
        use rexafs::prelude::FitVariable;
        let mut variables = FitVariables::default();
        for (name, value) in [("a", 1.), ("b", 2.)] {
            variables.insert(
                name,
                FitVariable {
                    value,
                    vary: true,
                    ..Default::default()
                },
            );
        }
        variables.insert(
            "sum",
            FitVariable {
                expr: Some("a+2*b".into()),
                ..Default::default()
            },
        );
        let mut summary = FitSummary {
            variables,
            varying_names: vec!["a".into(), "b".into()],
            covariance: Some(vec![vec![0.04, -0.01], vec![-0.01, 0.09]]),
            paths: vec![],
            r_factor: 0.,
            converged: true,
            notices: vec![],
        };
        let trend = FitTrend {
            name: "Derived".into(),
            expression: "sum".into(),
            unit: String::new(),
            path: None,
        };
        let estimate = summary.estimate(&trend).unwrap();
        assert_eq!(estimate.value, 5.);
        assert!((estimate.stderr.unwrap() - 0.6).abs() < 1e-9);
        summary.covariance = None;
        assert!(summary.estimate(&trend).unwrap().stderr.is_none());
        assert!(
            summary
                .estimate(&FitTrend {
                    expression: "reff+a".into(),
                    ..trend
                })
                .is_none()
        );
    }
}
