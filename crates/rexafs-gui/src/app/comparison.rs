//! Processing overlays are display-only. Hold their spectra independently of
//! the browsing cache and prepare at most one small batch of inputs at a time.

use super::*;

pub(super) const FULL_LIMIT: usize = 2048;
pub(super) const PLOT_MIB: usize = 128;
const CHUNK: usize = 8;
pub(super) const PREVIEW: usize = 12;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Auto,
    Preview,
    Full,
}

impl Mode {
    pub(super) fn preview(self, total: usize) -> bool {
        total > FULL_LIMIT
            || match self {
                Self::Auto => total > 64,
                Self::Preview => total > PREVIEW,
                Self::Full => false,
            }
    }
}

type Key = (usize, u64);

#[derive(Default, PartialEq, Eq)]
struct Plan {
    current: Option<usize>,
    total: usize,
    // The active spectrum has its own loader and lifetime.
    others: Vec<Key>,
}

impl Plan {
    fn new(
        visible: bool,
        current: Option<usize>,
        marks: &BTreeSet<usize>,
        mode: Mode,
        fingerprint: impl Fn(usize) -> u64,
    ) -> Self {
        if !visible {
            return Self::default();
        }
        let total = marks.len() + usize::from(current.is_some_and(|ix| !marks.contains(&ix)));
        let count = total - usize::from(current.is_some());
        let requested = if mode.preview(total) {
            PREVIEW - usize::from(current.is_some())
        } else {
            count
        };
        // Walk the marks once without copying a potentially very large selection.
        let mut others = Vec::with_capacity(requested);
        for (i, &ix) in marks.iter().filter(|&&ix| Some(ix) != current).enumerate() {
            if requested == count || i == others.len() * (count - 1) / (requested - 1) {
                others.push((ix, fingerprint(ix)));
            }
        }
        Self {
            current,
            total,
            others,
        }
    }
}

#[derive(Default)]
pub(super) struct Comparison {
    generation: u64,
    pub(super) running: bool,
    plan: Plan,
    spectra: BTreeMap<Key, Arc<XASSpectrum>>,
    pending: VecDeque<usize>,
    bytes: usize,
    failed: usize,
    pub(super) budget_hit: bool,
}

impl Comparison {
    pub(super) fn reset(&mut self) {
        *self = Self {
            generation: self.generation + 1,
            ..Default::default()
        };
    }

    /// Return true only when a new batch must start. Even a replacement
    /// served entirely from cache cancels the old job at its next boundary.
    fn replace(&mut self, plan: Plan, cache: &LruCache<Key, Arc<XASSpectrum>>) -> bool {
        if self.plan == plan {
            return false;
        }
        let mut previous = std::mem::take(&mut self.spectra);
        self.reset();
        for &key in &plan.others {
            if let Some(sp) = previous.remove(&key).or_else(|| cache.peek(&key).cloned()) {
                self.retain(key, sp);
                if self.budget_hit {
                    break;
                }
            } else {
                self.pending.push_back(key.0);
            }
        }
        self.plan = plan;
        self.running = !self.pending.is_empty();
        self.running
    }

    // Reserve two energy plots and one plot each for k, R and q. Each point
    // has two f64 coordinates. This budget excludes the current spectrum,
    // processing caches, diagnostic curves and renderer allocations.
    fn retain(&mut self, key: Key, spectrum: Arc<XASSpectrum>) {
        let points = 2 * spectrum.energy.as_ref().map_or(0, |e| e.len())
            + spectrum.k().map_or(0, |k| k.len())
            + spectrum
                .xftf
                .as_ref()
                .and_then(|ft| ft.r.as_ref())
                .map_or(0, |r| r.len())
            + spectrum
                .xftr
                .as_ref()
                .and_then(|ft| ft.q.as_ref())
                .map_or(0, |q| q.len());
        let bytes = points * size_of::<[f64; 2]>();
        if self.bytes + bytes > PLOT_MIB * 1024 * 1024 {
            self.budget_hit = true;
            self.pending.clear();
            return;
        }
        self.bytes += bytes;
        self.spectra.insert(key, spectrum);
    }

    pub(super) fn progress(&self) -> (usize, usize) {
        (self.spectra.len() + self.failed, self.plan.others.len())
    }

    pub(super) fn counts(&self) -> (usize, usize, usize) {
        (
            self.plan.total,
            self.plan.others.len() + usize::from(self.plan.current.is_some()),
            self.failed,
        )
    }

    pub(super) fn spectra(&self) -> impl Iterator<Item = (usize, Arc<XASSpectrum>)> + '_ {
        self.spectra.iter().map(|(&(ix, _), sp)| (ix, sp.clone()))
    }

    fn next_chunk(&mut self) -> Vec<usize> {
        self.pending
            .drain(..self.pending.len().min(CHUNK))
            .collect()
    }
}

impl StudioApp {
    pub(super) fn marks_changed(&mut self, cx: &mut Context<Self>) {
        if self.stage_view.scope == shell::PlotScope::Marked {
            self.invalidate_explore_plots(cx);
        }
    }

    pub(super) fn sync_comparison(&mut self, cx: &mut Context<Self>) {
        let plan = Plan::new(
            self.stage.is_processing() && self.stage_view.scope == shell::PlotScope::Marked,
            self.current_group_index(),
            &self.selection,
            self.compare_mode,
            |ix| self.effective_fingerprint(ix),
        );
        if self.comparison.replace(plan, &self.cache) {
            self.load_compare_chunk(cx);
        }
    }

    fn load_compare_chunk(&mut self, cx: &mut Context<Self>) {
        let indices = self.comparison.next_chunk();
        let mut missing = missing_compare_loads(
            &self.catalog,
            &self.derived,
            &self.params,
            &self.overrides,
            &indices,
            &self.cache,
        );
        if indices.contains(&NO_ENTRY)
            && let Some(path) = self.standalone_path()
        {
            let fingerprint = self.params.fingerprint();
            if !self.cache.contains(&(NO_ENTRY, fingerprint)) {
                missing.push(CompareLoad {
                    ix: NO_ENTRY,
                    fingerprint,
                    source: Ok(path.to_path_buf()),
                    params: self.params.clone(),
                });
            }
        }
        // Another operation can populate the cache between chunks.
        for ix in indices {
            let key = (ix, self.effective_fingerprint(ix));
            if let Some(sp) = self.cache.peek(&key) {
                self.comparison.retain(key, sp.clone());
                if self.comparison.budget_hit {
                    break;
                }
            }
        }
        let generation = self.comparison.generation;
        let mut diagnostics: BTreeMap<_, _> = missing
            .iter()
            .filter_map(|load| {
                self.group_id(load.ix)
                    .map(|id| (load.ix, self.group_diagnostics.begin(id, load.fingerprint)))
            })
            .collect();
        let origins: BTreeMap<_, _> = missing
            .iter()
            .filter_map(|load| {
                let path = load.source.as_ref().ok()?;
                Some((load.ix, (path.clone(), self.intake_origin(load.ix, path))))
            })
            .collect();
        let job = cx.background_executor().spawn(async move {
            missing
                .par_iter()
                .map(CompareLoad::process)
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let results = job.await;
            this.update(cx, |app, cx| {
                if app.comparison.generation != generation {
                    return;
                }
                for (ix, fingerprint, result) in results {
                    if let Some(ticket) = diagnostics.remove(&ix) {
                        let problems = match &result {
                            Ok((_, Some(raw))) => raw
                                .diagnostics
                                .warnings()
                                .into_iter()
                                .map(|message| JobError {
                                    batch: None,
                                    severity: ProblemSeverity::Warning,
                                    label: app.entry_label(ix),
                                    message,
                                })
                                .collect(),
                            Ok((_, None)) => Vec::new(),
                            Err(error) => vec![JobError {
                                batch: None,
                                severity: ProblemSeverity::Error,
                                label: app.entry_label(ix),
                                message: error.to_string(),
                            }],
                        };
                        app.group_diagnostics.finish(&ticket, problems);
                    }
                    match result {
                        Ok((sp, raw)) => {
                            if let Some(raw) = raw {
                                if let Some((path, origin)) = origins.get(&ix) {
                                    app.record_source_warnings(
                                        ix,
                                        origin.as_ref(),
                                        path,
                                        &raw.diagnostics,
                                        raw.declared_edge.clone(),
                                        raw.channel,
                                    );
                                }
                                app.raw_cache
                                    .put((ix, app.effective_params(ix).raw_fingerprint()), raw);
                            }
                            let sp = Arc::new(sp);
                            app.cache.put((ix, fingerprint), sp.clone());
                            if !app.comparison.budget_hit {
                                app.comparison.retain((ix, fingerprint), sp);
                            }
                        }
                        Err(error) => {
                            app.comparison.failed += 1;
                            app.record_source_error(
                                origins.get(&ix).and_then(|(_, origin)| origin.as_ref()),
                                app.entry_label(ix),
                                error.to_string(),
                            );
                        }
                    }
                }
                if app.comparison.pending.is_empty() {
                    app.comparison.running = false;
                    app.invalidate_explore_plots(cx);
                } else {
                    app.load_compare_chunk(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_current_scope_never_prepares_marks_and_preview_keeps_current() {
        let marks = (0..1152).collect();
        let hidden = Plan::new(false, Some(17), &marks, Mode::Auto, |_| {
            panic!("hidden input")
        });
        assert!(hidden.others.is_empty());
        let preview = Plan::new(true, Some(17), &marks, Mode::Auto, |_| 0);
        assert_eq!(preview.total, 1152);
        assert_eq!(preview.others.len(), 11);
        assert_eq!(preview.others.first(), Some(&(0, 0)));
        assert_eq!(preview.others.last(), Some(&(1151, 0)));
        assert!(!preview.others.contains(&(17, 0)));
        let standalone = Plan::new(true, Some(NO_ENTRY), &marks, Mode::Preview, |_| 0);
        assert_eq!(standalone.total, 1153);
        assert_eq!(standalone.others.len(), 11);
        assert!(Mode::Full.preview(FULL_LIMIT + 1));
        assert!(!Mode::Full.preview(FULL_LIMIT));
    }

    #[test]
    fn compare_full_plot_retains_1152_spectra_after_cache_eviction() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/projects/data/cu_150k.xmu");
        let spectrum = Arc::new(process_file(&path, &PipelineParams::default()).unwrap());
        let marks = (0..1152).collect();
        let plan = Plan::new(true, None, &marks, Mode::Full, |_| 0);
        let mut comparison = Comparison::default();
        let mut cache = LruCache::new(NonZeroUsize::new(PROCESSED_CACHE_CAPACITY).unwrap());
        assert!(comparison.replace(plan, &cache));
        while !comparison.pending.is_empty() {
            let chunk = comparison.next_chunk();
            assert!(chunk.len() <= CHUNK);
            for ix in chunk {
                cache.put((ix, 0), spectrum.clone());
                comparison.retain((ix, 0), spectrum.clone());
            }
        }
        assert!(!cache.contains(&(0, 0)));
        assert_eq!(comparison.counts(), (1152, 1152, 0));
        let traces: Vec<_> = comparison
            .spectra()
            .map(|(ix, sp)| QuadTrace {
                color_index: ix % 8,
                color: None,
                label: ix.to_string(),
                sp,
                active: false,
            })
            .collect();
        let specs = crate::plotting::build_quadrant_specs(
            &traces,
            &ViewOptions::default(),
            &Theme::dark(),
            false,
        );
        assert_eq!(
            specs[0].coverage(1152, 1152, traces.len(), 0).disclosure(),
            None
        );
        assert_eq!(
            specs[0]
                .series
                .iter()
                .filter(|s| matches!(s.key, crate::plotting::SeriesKey::Trace(_)))
                .count(),
            1152
        );
    }

    #[test]
    fn compare_cancelled_by_current_scope_or_cached_replacement() {
        let mut cache = LruCache::new(NonZeroUsize::new(8).unwrap());
        cache.put((99, 0), Arc::new(XASSpectrum::default()));
        for visible in [true, false] {
            let mut comparison = Comparison::default();
            let first = Plan::new(true, Some(0), &(0..50).collect(), Mode::Full, |_| 0);
            assert!(comparison.replace(first, &cache));
            let in_flight = comparison.generation;
            assert_eq!(comparison.next_chunk().len(), CHUNK);
            let replacement = Plan::new(visible, Some(0), &BTreeSet::from([99]), Mode::Auto, |_| 0);
            assert!(!comparison.replace(replacement, &cache));
            assert_ne!(comparison.generation, in_flight);
            assert!(!comparison.running);
            assert!(comparison.next_chunk().is_empty());
            assert_eq!(comparison.spectra.len(), usize::from(visible));
        }
    }

    #[test]
    fn compare_budget_stops_work_before_the_next_chunk() {
        let mut comparison = Comparison {
            bytes: PLOT_MIB * 1024 * 1024,
            pending: (1..100).collect(),
            ..Default::default()
        };
        let mut spectrum = XASSpectrum::default();
        spectrum.energy = Some(nalgebra::DVector::from_vec(vec![1.]));
        comparison.retain((0, 0), Arc::new(spectrum));
        assert!(comparison.budget_hit);
        assert!(comparison.next_chunk().is_empty());
        assert!(comparison.spectra.is_empty());
    }
}
