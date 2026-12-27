//! Completed-file acquisition. Producers are read-only; durable records are
//! committed before the UI sees them. Spectra live in a private disk cache.
use crate::{
    group_identity::GroupId,
    live_intake::{CompletionEvidence, CompletionPolicy, CompletionTracker, Observation, Snapshot},
    params::{DerivedSpectrum, Operation, PipelineParams},
    series_measurements::{
        FrameInput, FrameStatus, MetricDefinition, MetricRow, SeriesFrame, calculate_row,
    },
};
use rexafs::xafs::io::reader::{Measurement, MeasurementScan, SpectrumMapping};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

mod averages;
pub(crate) mod exafs;
mod store;
#[cfg(test)]
use averages::{AverageStats, build_averages};
pub use averages::{AverageUpdate, LiveAverage};
pub use exafs::{ExafsRecipe, ExafsRow, read_exafs};
#[cfg(test)]
use exafs::{ExafsStats, build_exafs};
pub use store::{LiveStore, discover, root};

#[derive(Clone, Serialize, Deserialize)]
pub struct LiveConfig {
    pub schema: u32,
    pub id: GroupId,
    pub name: String,
    pub folder: PathBuf,
    /// A case-insensitive filename glob; no path traversal or producer writes.
    pub pattern: String,
    pub recursive: bool,
    pub policy: CompletionPolicy,
    pub settings: PipelineParams,
    /// Source of copied settings; the captured settings remain authoritative.
    #[serde(default)]
    pub processing_reference: Option<(GroupId, String)>,
    pub definition: MetricDefinition,
    pub layouts: Vec<ScanLayout>,
    #[serde(default)]
    pub recipe: Option<Arc<crate::series_measurements::AnalysisRecipe>>,
    /// Optional immutable peak-model revision, evaluated independently per frame.
    #[serde(default)]
    pub peak_model: Option<crate::peak_fits::PeakSavedModel>,
    /// Maintain one equal-weight raw-absorption average per selected signal.
    /// Original revisions remain retained; only the latest revision of each
    /// source contributes. This opt-in assumes repeated scans of the same state.
    #[serde(default)]
    pub merge: LiveMerge,
    /// Optional frozen EXAFS path model, fitted independently to the chosen outputs.
    #[serde(default)]
    pub exafs: Option<ExafsRecipe>,
    pub created: String,
}

/// Optional averaging of repeated scans, independently for each signal.
/// Batch membership follows first accepted scan order and survives revisions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveMerge {
    #[default]
    Individual,
    Running,
    Batches {
        scans: usize,
    },
}

/// Compare column identities, units, header-supported arithmetic and warnings.
/// A differing scan ID/name or point count does not change its interpretation.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanLayout {
    /// A reviewed output name. Empty names in older sessions mean one signal.
    #[serde(default)]
    pub channel: String,
    format: String,
    columns: Vec<(String, Option<String>)>,
    candidates: Vec<rexafs::xafs::io::reader::SignalCandidate>,
    warnings: Vec<String>,
    document_warnings: Vec<String>,
    modes: Option<String>,
    crystal_spacing: Option<String>,
    pub(crate) mapping: SpectrumMapping,
}
impl ScanLayout {
    pub fn capture(
        document: &Measurement,
        scan: &MeasurementScan,
        mapping: SpectrumMapping,
    ) -> Result<Self, String> {
        scan.arrays(Some(&mapping)).map_err(|e| e.to_string())?;
        if scan.columns.iter().any(|c| c.name.starts_with("column_")) {
            return Err(
                "Live mapping needs named columns; review and label the producer's layout first"
                    .into(),
            );
        }
        Ok(Self {
            channel: String::new(),
            format: document.format.clone(),
            columns: scan
                .columns
                .iter()
                .map(|c| (c.name.clone(), c.units.clone()))
                .collect(),
            candidates: scan.signals.clone(),
            warnings: scan.warnings.clone(),
            document_warnings: document.warnings.clone(),
            modes: scan.metadata.get("9809_modes").cloned(),
            crystal_spacing: crystal_spacing(scan),
            mapping,
        })
    }
    /// Capture one explicitly chosen signal without guessing other detectors.
    pub fn capture_channel(
        document: &Measurement,
        scan: &MeasurementScan,
        signal: &rexafs::xafs::io::reader::SignalCandidate,
    ) -> Result<Self, String> {
        let mut layout = Self::capture(document, scan, signal.mapping.clone())?;
        layout.channel = signal.name.clone();
        Ok(layout)
    }

    pub fn channel_name(&self) -> &str {
        if self.channel.is_empty() {
            "Signal"
        } else {
            &self.channel
        }
    }
    fn matches(&self, document: &Measurement, scan: &MeasurementScan) -> bool {
        self.format == document.format
            && self.document_warnings == document.warnings
            && self.warnings == scan.warnings
            && self.candidates == scan.signals
            && self.modes.as_ref() == scan.metadata.get("9809_modes")
            && self.crystal_spacing == crystal_spacing(scan)
            && self.columns
                == scan
                    .columns
                    .iter()
                    .map(|c| (c.name.clone(), c.units.clone()))
                    .collect::<Vec<_>>()
    }
}

fn crystal_spacing(scan: &MeasurementScan) -> Option<String> {
    scan.header
        .lines()
        .find(|l| l.contains("Mono"))?
        .split_once("D=")?
        .1
        .split_whitespace()
        .next()
        .map(str::to_owned)
}

/// Use the selected, previously reviewed import only when its column identities,
/// units and header-supported choices match the preview. Otherwise require one
/// unambiguous detected signal; column order alone never chooses a detector.
pub fn preview_mapping(
    scan: &MeasurementScan,
    reviewed: Option<&serde_json::Value>,
) -> Result<SpectrumMapping, String> {
    if let Some(parameters) = reviewed {
        let source: Option<MeasurementScan> = parameters
            .get("source_record")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        let mapping: Option<SpectrumMapping> = parameters
            .get("mapping")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        if let (Some(source), Some(mapping)) = (source, mapping)
            && source
                .columns
                .iter()
                .map(|c| (&c.name, &c.units))
                .eq(scan.columns.iter().map(|c| (&c.name, &c.units)))
            && source.signals == scan.signals
            && source.warnings == scan.warnings
            && source.metadata.get("9809_modes") == scan.metadata.get("9809_modes")
            && crystal_spacing(&source) == crystal_spacing(scan)
        {
            scan.arrays(Some(&mapping)).map_err(|e| e.to_string())?;
            return Ok(mapping);
        }
    }
    match scan.signals.as_slice() {
        [signal] => Ok(signal.mapping.clone()),
        _ => Err("Select a previously reviewed spectrum with this layout, or import this sample and choose its signal first".into()),
    }
}

/// Resolve explicit signal names from the representative file. An empty choice
/// retains the existing single/reviewed-signal workflow; it never means all.
pub fn preview_channels(
    scan: &MeasurementScan,
    selected: &BTreeSet<String>,
    reviewed: Option<&serde_json::Value>,
) -> Result<Vec<rexafs::io::SignalCandidate>, String> {
    if selected.is_empty() {
        let mapping = preview_mapping(scan, reviewed).map_err(|error| {
            if scan.signals.len() > 1 {
                "Choose signals above, then Preview again".to_owned()
            } else {
                error
            }
        })?;
        let name = scan
            .signals
            .iter()
            .find(|s| s.mapping == mapping)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Reviewed signal".into());
        return Ok(vec![rexafs::io::SignalCandidate { name, mapping }]);
    }
    if selected.len() > 8 {
        return Err("Choose at most eight signals per acquisition".into());
    }
    let mut output = Vec::new();
    for name in selected {
        let matches: Vec<_> = scan.signals.iter().filter(|s| &s.name == name).collect();
        if matches.len() != 1 {
            return Err(format!(
                "Signal '{name}' is missing or ambiguous; review this scan's mapping"
            ));
        }
        scan.arrays(Some(&matches[0].mapping))
            .map_err(|e| e.to_string())?;
        output.push(matches[0].clone());
    }
    Ok(output)
}

/// Prepare a reviewed sample through the same array and energy-offset path as
/// committed Live spectra. The mapping supplies eV arrays; the frozen offset
/// is applied once, and only prerequisites through `stage` are calculated.
pub fn prepare_preview(
    scan: &MeasurementScan,
    mapping: &SpectrumMapping,
    settings: &PipelineParams,
    stage: crate::params::RequiredStage,
) -> Result<rexafs::Spectrum, String> {
    let (energy, mu) = scan.arrays(Some(mapping)).map_err(|e| e.to_string())?;
    DerivedSpectrum {
        energy,
        mu,
        absorption_mode: if matches!(
            mapping.signal,
            rexafs::io::SignalConversion::Transmission { .. }
        ) {
            rexafs::AbsorptionMode::Transmission
        } else {
            Default::default()
        },
        ..Default::default()
    }
    .prepare(settings, stage)
}

impl LiveConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.schema, 1 | 2 | 3)
            || !self.folder.is_absolute()
            || self.name.trim().is_empty()
        {
            return Err(
                "Live needs a supported configuration, a name and an absolute folder".into(),
            );
        }
        if self.pattern.is_empty() || self.pattern.len() > 200 || self.pattern.contains(['/', '\\'])
        {
            return Err("Use a filename filter such as *.qd or *.xdi".into());
        }
        self.policy.validate()?;
        if matches!(self.merge, LiveMerge::Batches { scans } if !(2..=100_000).contains(&scans)) {
            return Err("Use 2 to 100000 scans per average batch".into());
        }
        if let Some(peak) = &self.peak_model {
            peak.model.validate().map_err(|e| e.to_string())?;
        }
        if self.layouts.is_empty() {
            return Err("Preview a representative completed file before Start".into());
        }
        if self.settings.align_to_ref {
            return Err("Live reference-channel alignment is not configured; turn it off before previewing this recipe".into());
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LiveFrame {
    #[serde(default)]
    pub channel: String,
    pub group: DerivedSpectrum,
    pub row: MetricRow,
    #[serde(default)]
    pub peak: Option<crate::peak_fits::PeakRow>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct LiveRecord {
    pub key: String,
    pub source: PathBuf,
    pub revision: String,
    pub completion: CompletionEvidence,
    pub completed_at: String,
    pub frames: Vec<LiveFrame>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LiveSession {
    pub config: LiveConfig,
    pub directory: PathBuf,
    pub series: GroupId,
    pub run: GroupId,
    /// Idempotent publication keys; session reopening always starts paused.
    pub published: BTreeSet<String>,
    pub stopped: bool,
    /// Current locators of retained original bytes; embedded projects relocate these.
    #[serde(default)]
    pub snapshots: BTreeSet<PathBuf>,
    /// Retained EXAFS results, including earlier revisions of running averages.
    #[serde(default)]
    pub exafs: Vec<ExafsRow>,
    /// Display expressions applied to retained fits, without refitting.
    #[serde(default)]
    pub exafs_trends: Vec<crate::series_fits::FitTrend>,
}
impl LiveSession {
    pub fn peak_run_id(&self) -> GroupId {
        GroupId::source(
            &self.directory.join("peak-run"),
            crate::params::DetectionMode::Auto,
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SourceState {
    Waiting,
    Queued,
    Completed,
    Review(String),
    Missing(String),
    Excluded,
}
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LiveProgress {
    pub discovered: usize,
    pub waiting: usize,
    pub queued: usize,
    pub completed: usize,
    pub review: Vec<(PathBuf, String)>,
    pub failed: Vec<(PathBuf, String)>,
}

/// One worker owns a session. Reconciliation finds missed arrivals after pause
/// or restart. At most one source payload is processed at once; backlog is paths.
pub struct LiveEngine {
    pub store: LiveStore,
    tracker: CompletionTracker,
    states: BTreeMap<PathBuf, SourceState>,
    observed: BTreeMap<PathBuf, crate::live_intake::Fingerprint>,
    cursor: Option<PathBuf>,
    baseline: BTreeMap<PathBuf, String>,
    averages: averages::AverageTracker,
    exafs: exafs::ExafsTracker,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn matching_files(
    folder: &Path,
    pattern: &str,
    recursive: bool,
) -> Result<Vec<PathBuf>, String> {
    if !folder.is_dir() {
        return Err(format!("Live folder is unavailable: {}", folder.display()));
    }
    matching_files_until(folder, pattern, recursive, &AtomicBool::new(false))
}

fn matching_files_until(
    folder: &Path,
    pattern: &str,
    recursive: bool,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for entry in walkdir::WalkDir::new(folder)
        .follow_links(false)
        .max_depth(if recursive { usize::MAX } else { 1 })
    {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().is_file()
            && filename_matches(&entry.file_name().to_string_lossy(), pattern)
        {
            paths.push(entry.path().to_path_buf());
        }
    }
    paths.sort();
    Ok(paths)
}

fn filename_matches(name: &str, pattern: &str) -> bool {
    let name = name.to_lowercase();
    let pattern = pattern.to_lowercase();
    let n: Vec<_> = name.chars().collect();
    let p: Vec<_> = pattern.chars().collect();
    let (mut i, mut j, mut star, mut resume) = (0, 0, None, 0);
    while i < n.len() {
        if j < p.len() && (p[j] == '?' || p[j] == n[i]) {
            i += 1;
            j += 1;
        } else if j < p.len() && p[j] == '*' {
            star = Some(j);
            resume = i;
            j += 1;
        } else if let Some(s) = star {
            resume += 1;
            i = resume;
            j = s + 1;
        } else {
            return false;
        }
    }
    while j < p.len() && p[j] == '*' {
        j += 1;
    }
    j == p.len()
}

impl LiveEngine {
    pub fn open(store: LiveStore) -> Result<Self, String> {
        let mut tracker = CompletionTracker::new(store.config.policy.clone())?;
        let mut states = BTreeMap::new();
        for (source, revision) in store.latest()? {
            states.insert(source.clone(), SourceState::Completed);
            tracker.restore_accepted(source, revision)?;
        }
        let baseline = store.baseline()?;
        Ok(Self {
            store,
            tracker,
            states,
            observed: BTreeMap::new(),
            cursor: None,
            baseline,
            averages: Default::default(),
            exafs: Default::default(),
        })
    }
    pub fn retry(&mut self) {
        self.states
            .retain(|_, state| !matches!(state, SourceState::Review(_) | SourceState::Missing(_)));
    }
    /// Replay committed ledger records into the incremental average accumulators
    /// and return all recovered averages.
    pub fn recover_averages(&mut self, cancel: &AtomicBool) -> Result<Vec<LiveAverage>, String> {
        self.averages.recover(&self.store, cancel)
    }
    /// Incrementally fold newly committed records into per-channel/batch
    /// accumulators, rebuilding only groups affected by source replacements.
    /// Returns `Ok(None)` when nothing changed and `force` is false.
    pub fn update_averages(
        &mut self,
        force: bool,
        cancel: &AtomicBool,
    ) -> Result<Option<AverageUpdate>, String> {
        self.averages.update(&self.store, force, cancel)
    }
    /// Load retained EXAFS fit indexes once after reopening and queue any
    /// unfitted outputs without starting calculations.
    pub fn recover_exafs(
        &mut self,
        averages: &[LiveAverage],
        cancel: &AtomicBool,
    ) -> Result<Vec<ExafsRow>, String> {
        self.exafs.recover(&self.store, averages, cancel)
    }
    /// Reconcile only newly committed records, newly updated averages, and
    /// unresolved EXAFS identities. Idle passes perform no historical ledger
    /// decodes or index reads.
    pub fn update_exafs(
        &mut self,
        changed_averages: &[LiveAverage],
        compute: bool,
        cancel: &AtomicBool,
    ) -> Result<Vec<ExafsRow>, String> {
        self.exafs
            .update(&self.store, changed_averages, compute, cancel)
    }
    pub fn has_pending_averages(&self) -> bool {
        self.averages.has_pending()
    }
    pub fn has_pending_exafs(&self) -> bool {
        self.exafs.has_pending()
    }
    #[cfg(test)]
    pub fn average_stats(&self) -> AverageStats {
        self.averages.stats
    }
    #[cfg(test)]
    pub fn exafs_stats(&self) -> ExafsStats {
        self.exafs.stats
    }
    pub fn progress(&self) -> LiveProgress {
        let mut out = LiveProgress {
            discovered: self.states.len(),
            ..Default::default()
        };
        for (path, state) in &self.states {
            match state {
                SourceState::Waiting => out.waiting += 1,
                SourceState::Queued => out.queued += 1,
                SourceState::Completed => out.completed += 1,
                SourceState::Review(reason) => out.review.push((path.clone(), reason.clone())),
                SourceState::Missing(reason) => out.failed.push((path.clone(), reason.clone())),
                SourceState::Excluded => {}
            }
        }
        out
    }
    /// Reconcile all locators, then observe a bounded fair slice. No scientific
    /// frame is dropped when the per-poll budget is reached.
    pub fn poll(
        &mut self,
        now: Instant,
        budget: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<LiveRecord>, String> {
        let config = &self.store.config;
        if cancel.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        if !config.folder.is_dir() {
            return Err("Live folder is unavailable".into());
        }
        let paths =
            matching_files_until(&config.folder, &config.pattern, config.recursive, cancel)?;
        if cancel.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        let found: BTreeSet<_> = paths.iter().cloned().collect();
        for (path, state) in &mut self.states {
            if !found.contains(path)
                && !matches!(state, SourceState::Completed | SourceState::Excluded)
            {
                *state =
                    SourceState::Missing("Source is unavailable; retry after it returns".into());
            }
        }
        for path in &paths {
            if let Ok(value) = crate::live_intake::Fingerprint::at(path) {
                if self.observed.get(path) != Some(&value) {
                    self.states.insert(path.clone(), SourceState::Queued);
                }
                self.observed.insert(path.clone(), value);
            }
            self.states
                .entry(path.clone())
                .or_insert(SourceState::Queued);
        }
        let paths: Vec<_> = paths
            .into_iter()
            .filter(|path| {
                matches!(
                    self.states.get(path),
                    Some(SourceState::Waiting | SourceState::Queued | SourceState::Missing(_))
                )
            })
            .collect();
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let start = self
            .cursor
            .as_ref()
            .map_or(0, |cursor| paths.partition_point(|p| p <= cursor))
            % paths.len();
        let mut records = Vec::new();
        for path in paths
            .iter()
            .cycle()
            .skip(start)
            .take(budget.max(1).min(paths.len()))
        {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            self.cursor = Some(path.clone());
            // Unchanged completed sources do not consume the pending-work budget.
            match self.tracker.observe(path, now) {
                Observation::Waiting { .. } => {
                    self.states.insert(path.clone(), SourceState::Waiting);
                }
                Observation::Unavailable(e) => {
                    self.states.insert(path.clone(), SourceState::Missing(e));
                }
                Observation::NeedsReview(e) => {
                    self.states.insert(path.clone(), SourceState::Review(e));
                }
                Observation::AlreadyAccepted { .. } => {
                    self.states.insert(path.clone(), SourceState::Completed);
                }
                Observation::Ready(snapshot) => {
                    if self.baseline.get(path) == Some(&snapshot.revision) {
                        self.states.insert(path.clone(), SourceState::Excluded);
                        continue;
                    }
                    let key = digest(
                        &serde_json::to_vec(&(path, &snapshot.revision, &self.store.config.id))
                            .map_err(|e| e.to_string())?,
                    );
                    if self.store.contains(&key)? {
                        self.tracker.acknowledge(&snapshot)?;
                        self.states.insert(path.clone(), SourceState::Completed);
                        continue;
                    }
                    match self.process(&snapshot, key, cancel) {
                        Ok(Some(record)) => {
                            self.store.commit(&record)?;
                            self.tracker.acknowledge(&snapshot)?;
                            self.states.insert(path.clone(), SourceState::Completed);
                            records.push(record);
                        }
                        Ok(None) => break,
                        Err(error) => {
                            self.states.insert(path.clone(), SourceState::Review(error));
                        }
                    }
                }
            }
        }
        Ok(records)
    }

    fn process(
        &self,
        snapshot: &Snapshot,
        key: String,
        cancel: &AtomicBool,
    ) -> Result<Option<LiveRecord>, String> {
        if snapshot.measurement.scans.is_empty() {
            return Err("No convertible scans; review the source datasets".into());
        }
        let config = &self.store.config;
        validate_recipe(config.recipe.as_deref(), &snapshot.bytes, &snapshot.source)?;
        let mut frames = Vec::new();
        let mut ids = BTreeSet::new();
        self.store.snapshot(&snapshot.revision, &snapshot.bytes)?;
        for scan in &snapshot.measurement.scans {
            if cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            if !ids.insert(&scan.id) {
                return Err("Repeated scan identity in one source; review the source".into());
            }
            let layouts: Vec<_> = config
                .layouts
                .iter()
                .filter(|l| l.matches(&snapshot.measurement, scan))
                .collect();
            if layouts.is_empty() {
                return Err("Layout, units or signal choices changed; review the input and start a revised recipe".into());
            }
            let mut channels = BTreeMap::new();
            for layout in layouts {
                if let Some(previous) = channels.insert(layout.channel_name(), &layout.mapping)
                    && previous != &layout.mapping
                {
                    return Err(
                        "One output name has conflicting detector mappings; review the recipe"
                            .into(),
                    );
                }
            }
            for (channel, mapping) in channels {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                let (energy, mu) = scan.arrays(Some(mapping)).map_err(|e| e.to_string())?;
                let scan_key = digest(
                    &serde_json::to_vec(&(&key, &scan.id, channel, &mapping))
                        .map_err(|e| e.to_string())?,
                );
                let source = self.store.spectrum(&scan_key, &energy, &mu, &scan.header)?;
                let group_id = GroupId::source(&source, crate::params::DetectionMode::MuColumn);
                let label = format!(
                    "{} · {} · {} · {}",
                    snapshot
                        .source
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                    scan.label,
                    channel,
                    &snapshot.revision[..8]
                );
                let mut settings = config.settings.clone();
                settings.import = cache_import();
                let group = DerivedSpectrum {
                    absorption_mode: if matches!(
                        mapping.signal,
                        rexafs::io::SignalConversion::Transmission { .. }
                    ) {
                        rexafs::AbsorptionMode::Transmission
                    } else {
                        Default::default()
                    },
                    group_id: Some(group_id.clone()),
                    label: label.clone(),
                    source: Some(source.clone()),
                    params: Some(settings.clone()),
                    operation: Some(Operation {
                        tool: "Live acquisition".into(),
                        applied_energy_shift_ev: 0.,
                        inputs: Vec::new(),
                        parameters: serde_json::json!({"source_path":snapshot.source,"source_sha256":snapshot.revision,
                        "scan_id":scan.id,"channel":channel,"mapping":mapping,"completion":snapshot.completion,"recipe":config.id,
                        "original_snapshot":self.store.directory.join(format!("{}.raw", snapshot.revision))}),
                    }),
                    ..Default::default()
                };
                let input = FrameInput {
                    group: group_id.clone(),
                    label: label.clone(),
                    path: source,
                    derived: Some(Arc::new(group.clone())),
                    settings: settings.clone(),
                    recipe: None,
                };
                let (source_digest, revision) = input.revision()?;
                let row = MetricRow {
                    frame: SeriesFrame {
                        id: group_id.clone(),
                        group: group_id,
                        label,
                        sequence: 0,
                        coordinate: None,
                        acquired_at: None,
                    },
                    source_digest: Some(source_digest),
                    input_revision: Some(revision),
                    settings: Arc::new(settings),
                    status: FrameStatus::Pending,
                    result: None,
                    reason: None,
                    preparation: serde_json::Value::Null,
                };
                let row = calculate_row(&input, &row, &config.definition);
                let peak = config.peak_model.as_ref().map(|saved| {
                    let inputs = std::slice::from_ref(&input);
                    let mut run = crate::peak_fits::PeakRun::new(
                        saved.name.clone(),
                        saved.model.clone(),
                        inputs,
                    );
                    run.freeze(inputs, || cancel.load(Ordering::Relaxed));
                    crate::peak_fits::calculate(
                        &saved.model,
                        &run.rows[0],
                        &input,
                        &self.store.directory.join("peaks"),
                        || cancel.load(Ordering::Relaxed),
                    )
                });
                if cancel.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                frames.push(LiveFrame {
                    channel: channel.into(),
                    group,
                    row,
                    peak,
                });
            }
        }
        Ok(Some(LiveRecord {
            key,
            source: snapshot.source.clone(),
            revision: snapshot.revision.clone(),
            completion: snapshot.completion.clone(),
            completed_at: chrono::Utc::now().to_rfc3339(),
            frames,
        }))
    }
}

#[cfg(test)]
mod tests;

/// Explicit interpretation of the two-column, eV cache, independent of inference.
fn cache_import() -> crate::params::ImportConfig {
    crate::params::ImportConfig {
        mode: crate::params::DetectionMode::MuColumn,
        axis: crate::import_mapping::AxisConversion::EnergyEv,
        energy_col: Some(0),
        mu_col: Some(1),
        ..Default::default()
    }
}

pub fn validate_recipe(
    recipe: Option<&crate::series_measurements::AnalysisRecipe>,
    bytes: &[u8],
    path: &Path,
) -> Result<(), String> {
    use crate::series_measurements::InputContract;
    let Some(recipe) = recipe else {
        return Ok(());
    };
    recipe.validate()?;
    match &recipe.input {
        InputContract::Materialized(crate::params::Quantity::RawMu) => Ok(()),
        InputContract::Materialized(_) => Err("This recipe expects a processed result, not raw Live μ(E); save a recipe from a raw spectrum".into()),
        InputContract::Table(expected) => {
            let detection = crate::params::detect_import_reader(bytes, path, &recipe.settings.import)?
                .ok_or("Recipe layout could not be checked; review the representative input")?;
            if let Some(error) = detection.mapping_error.as_ref() { return Err(error.clone()); }
            if &crate::import_mapping::LayoutKey::from_detection(&detection) != expected {
                return Err("Saved recipe input is incompatible; review the layout and save a new recipe".into());
            }
            Ok(())
        }
    }
}
