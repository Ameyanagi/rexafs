//! Rebuild derived averages from committed source revisions. Rebuilding uses
//! one spectrum at a time; original records remain immutable recovery evidence.
use super::*;
use crate::params::{OperationInput, StreamingAverage};

#[derive(Clone)]
pub struct LiveAverage {
    pub channel: String,
    pub batch: usize,
    pub count: usize,
    pub group: Result<DerivedSpectrum, String>,
}

/// Diagnostic counters for incremental average maintenance and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AverageStats {
    pub contributor_reads: usize,
    pub group_rebuilds: usize,
}

/// Result of an incremental average pass.
#[derive(Clone, Default)]
pub struct AverageUpdate {
    /// Groups to publish (changed groups plus any currently errored groups so
    /// UI error summaries remain complete).
    pub outputs: Vec<LiveAverage>,
    /// Only the groups whose averaged output was newly built or revised in this pass.
    pub changed: Vec<LiveAverage>,
}

struct RunningMean {
    average: StreamingAverage,
    mode: rexafs::AbsorptionMode,
    revisions: Vec<PathBuf>,
    inputs: Vec<OperationInput>,
}

#[derive(Default)]
struct GroupAccumulator {
    frames: BTreeMap<usize, DerivedSpectrum>,
    running: Option<RunningMean>,
    output: Option<LiveAverage>,
    folded_max_ordinal: Option<usize>,
    pending_appends: Vec<usize>,
    needs_rebuild: bool,
    dirty_for_caller: bool,
}

impl GroupAccumulator {
    fn has_pending_work(&self) -> bool {
        self.needs_rebuild || !self.pending_appends.is_empty() || self.dirty_for_caller
    }

    fn invalidate(&mut self) {
        self.running = None;
        self.folded_max_ordinal = None;
        self.pending_appends.clear();
        self.needs_rebuild = true;
        self.dirty_for_caller = true;
    }

    fn flush(
        &mut self,
        store: &LiveStore,
        channel: &str,
        batch: usize,
        cancel: &AtomicBool,
        stats: &mut AverageStats,
    ) -> Result<(), String> {
        if !self.needs_rebuild && self.pending_appends.is_empty() {
            return Ok(());
        }
        if self.needs_rebuild {
            stats.group_rebuilds += 1;
            self.pending_appends = self.frames.keys().copied().collect();
            self.needs_rebuild = false;
        }
        // Pop in acquisition order. A pause leaves only unprocessed entries
        // queued, including during a rebuild after a contributor changed.
        self.pending_appends.sort_unstable_by(|a, b| b.cmp(a));
        self.pending_appends.dedup();
        let count = self.frames.len();
        let mut failure = None;
        while !self.pending_appends.is_empty() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Average cancelled".into());
            }
            let ordinal = self.pending_appends.pop().unwrap();
            let group = &self.frames[&ordinal];
            stats.contributor_reads += 1;
            let (energy, mu, path, input) = match read_contributor(store, group) {
                Ok(v) => v,
                Err(err) => {
                    failure = Some(err);
                    break;
                }
            };
            let mode = group.acquisition_mode();
            if let Some(mean) = &mut self.running {
                if mode != mean.mode {
                    failure = Some("Detector interpretation differs within one average".into());
                    break;
                }
                mean.average.add(&energy, &mu);
                mean.revisions.push(path);
                mean.inputs.push(input);
            } else {
                self.running = Some(RunningMean {
                    average: StreamingAverage::new(energy, mu),
                    mode,
                    revisions: vec![path],
                    inputs: vec![input],
                });
            }
            self.folded_max_ordinal = Some(ordinal);
        }
        let group = if let Some(err) = failure {
            self.running = None;
            self.pending_appends.clear();
            Err(err)
        } else if let Some(mean) = &self.running {
            mean.average.snapshot().and_then(|(energy, mu)| {
                build_average_spectrum(
                    store,
                    channel,
                    batch,
                    count,
                    mean.mode,
                    &energy,
                    &mu,
                    &mean.revisions,
                    mean.inputs.clone(),
                )
            })
        } else {
            Err("No scans to average".into())
        };
        self.dirty_for_caller = true;
        self.output = Some(LiveAverage {
            channel: channel.to_owned(),
            batch,
            count,
            group,
        });
        Ok(())
    }
}

/// Incremental per-channel/batch average state owned by [`LiveEngine`].
/// Appends fold only the newly committed contributor; source rewrites rebuild
/// only the affected group(s); recovery replays from the ledger once.
#[derive(Default)]
pub(super) struct AverageTracker {
    last_rowid: i64,
    ordinals: BTreeMap<(PathBuf, String), usize>,
    source_members: BTreeMap<PathBuf, Vec<(String, usize, usize)>>,
    groups: BTreeMap<(String, usize), GroupAccumulator>,
    pub(super) stats: AverageStats,
}

impl AverageTracker {
    pub(super) fn has_pending(&self) -> bool {
        self.groups.values().any(GroupAccumulator::has_pending_work)
    }

    fn ingest_record(&mut self, merge: LiveMerge, rowid: i64, record: LiveRecord) {
        if let Some(old_members) = self.source_members.remove(&record.source) {
            for (channel, batch, ordinal) in old_members {
                if let Some(group) = self.groups.get_mut(&(channel, batch)) {
                    group.frames.remove(&ordinal);
                    group.invalidate();
                }
            }
        }
        let mut new_members = Vec::with_capacity(record.frames.len());
        for frame in record.frames {
            let scan = scan_id(&frame.group);
            let next = self.ordinals.len();
            let ordinal = *self
                .ordinals
                .entry((record.source.clone(), scan.to_owned()))
                .or_insert(next);
            let batch = match merge {
                LiveMerge::Batches { scans } => ordinal / scans,
                _ => 0,
            };
            let channel = if frame.channel.is_empty() {
                "Signal".to_owned()
            } else {
                frame.channel
            };
            new_members.push((channel.clone(), batch, ordinal));
            let group = self.groups.entry((channel, batch)).or_default();
            group.frames.insert(ordinal, frame.group);
            if !group.needs_rebuild {
                if group.folded_max_ordinal.is_some_and(|max| ordinal <= max)
                    || (group.running.is_none() && group.output.is_some())
                {
                    group.invalidate();
                } else {
                    group.pending_appends.push(ordinal);
                }
            }
        }
        self.source_members.insert(record.source, new_members);
        self.groups.retain(|_, group| !group.frames.is_empty());
        self.last_rowid = rowid;
    }

    pub(super) fn recover(
        &mut self,
        store: &LiveStore,
        cancel: &AtomicBool,
    ) -> Result<Vec<LiveAverage>, String> {
        *self = Self::default();
        if store.config.merge == LiveMerge::Individual {
            return Ok(Vec::new());
        }
        for (rowid, record) in store.records_after(0)? {
            if cancel.load(Ordering::Relaxed) {
                return Err("Average cancelled".into());
            }
            self.ingest_record(store.config.merge, rowid, record);
        }
        for ((channel, batch), group) in &mut self.groups {
            group.flush(store, channel, *batch, cancel, &mut self.stats)?;
        }
        let mut outputs = Vec::with_capacity(self.groups.len());
        for group in self.groups.values_mut() {
            group.dirty_for_caller = false;
            if let Some(output) = &group.output {
                outputs.push(output.clone());
            }
        }
        Ok(outputs)
    }

    pub(super) fn update(
        &mut self,
        store: &LiveStore,
        force: bool,
        cancel: &AtomicBool,
    ) -> Result<Option<AverageUpdate>, String> {
        if store.config.merge == LiveMerge::Individual {
            return Ok(None);
        }
        for (rowid, record) in store.records_after(self.last_rowid)? {
            if cancel.load(Ordering::Relaxed) {
                return Err("Average cancelled".into());
            }
            self.ingest_record(store.config.merge, rowid, record);
        }
        for ((channel, batch), group) in &mut self.groups {
            group.flush(store, channel, *batch, cancel, &mut self.stats)?;
        }
        let any_dirty = self.groups.values().any(|g| g.dirty_for_caller);
        if !any_dirty && !force {
            return Ok(None);
        }
        let mut changed = Vec::new();
        let mut outputs = Vec::new();
        for group in self.groups.values_mut() {
            let was_dirty = group.dirty_for_caller;
            group.dirty_for_caller = false;
            if let Some(output) = &group.output {
                if was_dirty {
                    changed.push(output.clone());
                    outputs.push(output.clone());
                } else if force || output.group.is_err() {
                    outputs.push(output.clone());
                }
            }
        }
        if outputs.is_empty() && !force {
            return Ok(None);
        }
        Ok(Some(AverageUpdate { outputs, changed }))
    }
}

fn scan_id(group: &DerivedSpectrum) -> &str {
    group
        .operation
        .as_ref()
        .and_then(|o| o.parameters["scan_id"].as_str())
        .unwrap_or("scan")
}

fn read_contributor(
    store: &LiveStore,
    group: &DerivedSpectrum,
) -> Result<(Vec<f64>, Vec<f64>, PathBuf, OperationInput), String> {
    let mut raw = group.params.clone().unwrap_or_default();
    // Apply frozen offsets once when processing the averaged raw signal.
    raw.energy_offset_ev = 0.;
    let (energy, mu) = group.raw(&raw)?;
    if energy.len() < 2
        || energy.len() != mu.len()
        || energy.iter().chain(&mu).any(|v| !v.is_finite())
        || energy.windows(2).any(|e| e[0] >= e[1])
    {
        return Err("Average needs finite signals on strictly increasing energy grids".into());
    }
    let path = group
        .source
        .clone()
        .ok_or("A retained scan is missing its source")?;
    let input = OperationInput {
        group_id: group.group_id.clone(),
        label: group.label.clone(),
        path: path.clone(),
        derived_id: None,
        fingerprint: group.fingerprint(group.params.as_ref().unwrap_or(&store.config.settings)),
        size: None,
    };
    Ok((energy, mu, path, input))
}

#[allow(clippy::too_many_arguments)]
fn build_average_spectrum(
    store: &LiveStore,
    channel: &str,
    batch: usize,
    count: usize,
    mode: rexafs::AbsorptionMode,
    energy: &[f64],
    mu: &[f64],
    revisions: &[PathBuf],
    inputs: Vec<OperationInput>,
) -> Result<DerivedSpectrum, String> {
    let key = digest(&serde_json::to_vec(&(channel, batch, revisions)).map_err(|e| e.to_string())?);
    let source = store.spectrum(
        &format!("average-{key}"),
        energy,
        mu,
        "Equal-weight raw absorption mean; original source revisions are retained in the acquisition ledger.",
    )?;
    let identity = digest(&serde_json::to_vec(&(channel, batch)).map_err(|e| e.to_string())?);
    let mut settings = store.config.settings.clone();
    settings.import = cache_import();
    let suffix = match store.config.merge {
        LiveMerge::Batches { scans } => {
            format!(" · batch {} · {count}/{scans} scans", batch + 1)
        }
        _ => format!(" · {count} {}", if count == 1 { "scan" } else { "scans" }),
    };
    Ok(DerivedSpectrum {
        group_id: Some(GroupId::source(
            &store.directory.join(format!("average-output-{identity}")),
            crate::params::DetectionMode::MuColumn,
        )),
        label: format!("{channel} average{suffix}"),
        source: Some(source),
        params: Some(settings),
        absorption_mode: mode,
        operation: Some(Operation {
            tool: "Live average".into(),
            applied_energy_shift_ev: 0.,
            inputs,
            parameters: serde_json::json!({"session_id":store.config.id,"channel":channel,"batch":batch,
                "count":count,"merge":store.config.merge,"revision":key,
                "policy":"Equal weight; latest source revision; first accepted grid; common overlap"}),
        }),
        ..Default::default()
    })
}

/// Calculate equal-weight means of raw absorption on the first contributor's
/// energy grid, restricted to common coverage. Each source/scan contributes
/// only its latest committed revision. Fixed batches use first-accepted scan
/// order; file rewrites retain their batch and replace their earlier weight.
/// Cached means are immutable, while each displayed output has a stable ID.
/// No alignment, noise estimate or automatic quality threshold is inferred.
#[cfg(test)]
pub fn build_averages(store: &LiveStore, cancel: &AtomicBool) -> Result<Vec<LiveAverage>, String> {
    if store.config.merge == LiveMerge::Individual {
        return Ok(Vec::new());
    }
    let records = store.records()?;
    let mut latest = BTreeMap::new();
    let mut ordinals: BTreeMap<(PathBuf, String), usize> = BTreeMap::new();
    for (i, record) in records.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Average cancelled".into());
        }
        latest.insert(record.source.clone(), i);
        for frame in &record.frames {
            let scan = scan_id(&frame.group);
            let next = ordinals.len();
            ordinals
                .entry((record.source.clone(), scan.into()))
                .or_insert(next);
        }
    }
    let mut inputs: BTreeMap<(String, usize), Vec<(usize, &LiveFrame)>> = BTreeMap::new();
    for i in latest.values() {
        let record = &records[*i];
        for frame in &record.frames {
            let scan = scan_id(&frame.group);
            let ordinal = ordinals[&(record.source.clone(), scan.into())];
            let batch = match store.config.merge {
                LiveMerge::Batches { scans } => ordinal / scans,
                _ => 0,
            };
            let channel = if frame.channel.is_empty() {
                "Signal"
            } else {
                &frame.channel
            };
            inputs
                .entry((channel.into(), batch))
                .or_default()
                .push((ordinal, frame));
        }
    }
    let mut outputs = Vec::new();
    for ((channel, batch), mut frames) in inputs {
        if cancel.load(Ordering::Relaxed) {
            return Err("Average cancelled".into());
        }
        frames.sort_by_key(|(ordinal, _)| *ordinal);
        let count = frames.len();
        let group = average(store, &channel, batch, &frames, cancel);
        outputs.push(LiveAverage {
            channel,
            batch,
            count,
            group,
        });
    }
    Ok(outputs)
}

#[cfg(test)]
fn average(
    store: &LiveStore,
    channel: &str,
    batch: usize,
    frames: &[(usize, &LiveFrame)],
    cancel: &AtomicBool,
) -> Result<DerivedSpectrum, String> {
    let mut accumulator = None;
    let mut single = None;
    let mut inputs = Vec::new();
    let mut revisions = Vec::new();
    let mut mode = None;
    for (_, frame) in frames {
        if cancel.load(Ordering::Relaxed) {
            return Err("Average cancelled".into());
        }
        let group = &frame.group;
        let (energy, mu, path, input) = read_contributor(store, group)?;
        if mode.is_some_and(|m| m != group.acquisition_mode()) {
            return Err("Detector interpretation differs within one average".into());
        }
        mode = Some(group.acquisition_mode());
        if frames.len() == 1 {
            single = Some((energy, mu));
        } else if let Some(acc) = &mut accumulator {
            StreamingAverage::add(acc, &energy, &mu);
        } else {
            accumulator = Some(StreamingAverage::new(energy, mu));
        }
        revisions.push(path);
        inputs.push(input);
    }
    let (energy, mu) = match single {
        Some(arrays) => arrays,
        None => accumulator.ok_or("No scans to average")?.finish()?,
    };
    build_average_spectrum(
        store,
        channel,
        batch,
        frames.len(),
        mode.unwrap_or_default(),
        &energy,
        &mu,
        &revisions,
        inputs,
    )
}
