//! Runtime resource control and progress; never part of numerical identity.
use super::{PathSearchProgress, PreparedRefeffStats};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    Arc, Mutex,
};

/// Since 0.2.12: current prepared-scattering operation. A stage is not a percentage.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum PreparedStage {
    /// No calculation is currently in progress.
    #[default]
    Idle,
    /// Enumerating directed scattering paths within the displacement envelope.
    Paths,
    /// Preparing fixed electronic potentials and phase tables.
    Electronics,
    /// Evaluating or reusing explicit scattering paths.
    Scattering,
}

/// Since 0.2.12: inexpensive progress snapshot for another thread to display.
/// Counters can advance during an attempted move that is later rejected or fails.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PreparedProgress {
    /// Current operation, independent of optimizer attempts or generations.
    pub stage: PreparedStage,
    /// Zero-based absorber index during preparation; None for a calculation batch.
    pub absorber: Option<usize>,
    /// Geometric-search counters for the current absorber.
    pub search: PathSearchProgress,
    /// Catalogue entries visited in the current calculation batch, including hits.
    pub paths_processed: u64,
    /// Completed work and retained cache payload; excludes transient allocations.
    pub stats: PreparedRefeffStats,
}

/// Unreleased. Work in the current part of a coordinate fit. Counters restart
/// for each operation. They measure work done, not time remaining. Only a full
/// check can change the retained objective. See
/// [`PreparedRefeffMonitor::snapshot_with_gradient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GradientActivity {
    /// Completed radial samples across all single-scattering tables.
    Radial { samples: usize, total: usize },
    /// Absorbers ranked for importance screening in the current dataset.
    Screening { sites: usize, total: usize },
    /// Absorbers scanned in this dataset and geometry derivatives evaluated.
    /// Repeated paths can share one calculation. The final number of
    /// calculations is unknown, even when all sites have been scanned.
    Derivatives {
        scanned: usize,
        sites: usize,
        calculations: usize,
    },
    /// Local trials, including the initial perturbation when present.
    /// `improved` counts decreases in the approximate spectral loss.
    /// The search can stop before `limit`.
    Trials {
        tried: usize,
        limit: usize,
        improved: usize,
    },
    /// Local energy search at a fully checked geometry. The first `total`
    /// site spectra cover the candidate shifts together. This count starts
    /// at `total` if the full geometry batch already supplied the scan.
    /// A changed shift adds `total` verification spectra on its own grid.
    Energy { sites: usize, total: usize },
    /// Absorber spectra assembled for this trial across all datasets and
    /// structures. A shorter retry starts a new count. The first try is 0.
    FullCheck {
        sites: usize,
        total: usize,
        retry: usize,
    },
}

#[derive(Default)]
struct Reading {
    calculation: PreparedProgress,
    gradient: Option<GradientActivity>,
}

struct Inner {
    observed: AtomicBool,
    budget: AtomicUsize,
    paths: AtomicU64,
    progress: Mutex<Reading>,
}

/// Since 0.2.12: thread-safe progress and cache-budget handle. Read [`Self::snapshot`]
/// periodically; it never runs scattering. Set [`Self::set_cache_bytes`] to adjust
/// memory without changing spectra, random streams, or checkpoint identity.
#[derive(Clone)]
pub struct PreparedRefeffMonitor(Arc<Inner>);

impl PreparedRefeffMonitor {
    pub(super) fn new(bytes: usize) -> Self {
        Self(Arc::new(Inner {
            observed: AtomicBool::new(false),
            budget: AtomicUsize::new(bytes),
            paths: AtomicU64::new(0),
            progress: Mutex::new(Reading::default()),
        }))
    }

    pub(super) fn observe(&self) {
        self.0.observed.store(true, Ordering::Relaxed);
    }

    /// Current requested cache-payload limit in bytes. This is not a process
    /// memory limit: electronic tables, catalogues and active work are separate.
    pub fn cache_bytes(&self) -> usize {
        self.0.budget.load(Ordering::Relaxed)
    }

    /// Change the cache-payload limit at the next absorber-batch boundary.
    /// Decreasing it evicts the oldest snapshots; zero disables retention.
    /// Increasing it permits later results to be cached but allocates nothing
    /// immediately. Neither operation changes the calculator's stored identity.
    /// The caller is responsible for reserving memory for the rest of the process.
    pub fn set_cache_bytes(&self, bytes: usize) {
        self.0.budget.store(bytes, Ordering::Relaxed);
    }

    /// Clone the most recent completed counters and the live stage/path count.
    /// During a batch the retained-memory counters describe the previous boundary.
    pub fn snapshot(&self) -> PreparedProgress {
        self.snapshot_with_gradient().0
    }

    /// Unreleased. Read the usual calculation counters and the active gradient
    /// operation together. The second value is `None` outside these operations,
    /// including after cancellation. Polling never triggers a calculation.
    /// To receive each checked score use
    /// [`super::PreparedRefeffCalculator::set_gradient_observer`].
    pub fn snapshot_with_gradient(&self) -> (PreparedProgress, Option<GradientActivity>) {
        let reading = self.0.progress.lock().unwrap_or_else(|p| p.into_inner());
        let mut progress = reading.calculation.clone();
        progress.paths_processed = self.0.paths.load(Ordering::Relaxed);
        progress.stats.cache_limit_bytes = self.cache_bytes();
        (progress, reading.gradient)
    }

    pub(in crate::xafs::rmc) fn gradient_work(&self, activity: GradientActivity) -> GradientWork {
        let work = GradientWork(
            self.0
                .observed
                .load(Ordering::Relaxed)
                .then(|| self.clone()),
        );
        work.set(Some(activity));
        work
    }

    pub(in crate::xafs::rmc) fn gradient_trials(&self, limit: usize) -> impl Fn(usize, usize) {
        let activity = move |tried, improved| GradientActivity::Trials {
            tried,
            limit,
            improved,
        };
        let work = self.gradient_work(activity(0, 0));
        move |tried, improved| work.set(Some(activity(tried, improved)))
    }

    pub(super) fn stage(&self, stage: PreparedStage, absorber: Option<usize>) {
        if self.0.observed.load(Ordering::Relaxed) {
            self.0.paths.store(0, Ordering::Relaxed);
            let mut reading = self.0.progress.lock().unwrap_or_else(|p| p.into_inner());
            let p = &mut reading.calculation;
            p.stage = stage;
            p.absorber = absorber;
            p.search = PathSearchProgress::default();
        }
    }

    pub(super) fn search(&self, search: PathSearchProgress) {
        if self.0.observed.load(Ordering::Relaxed) {
            self.0
                .progress
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .calculation
                .search = search;
        }
    }

    pub(super) fn paths(&self, count: u64) {
        if self.0.observed.load(Ordering::Relaxed) {
            self.0.paths.fetch_add(count, Ordering::Relaxed);
        }
    }

    pub(super) fn publish(&self, stats: PreparedRefeffStats) {
        if self.0.observed.load(Ordering::Relaxed) {
            let mut reading = self.0.progress.lock().unwrap_or_else(|p| p.into_inner());
            let previous = reading.calculation.stats.requests;
            if let Some(
                GradientActivity::FullCheck { sites, .. } | GradientActivity::Energy { sites, .. },
            ) = &mut reading.gradient
            {
                *sites += (stats.requests - previous) as usize;
            }
            reading.calculation.stats = stats;
        }
    }
}

// Scope the live stage to its operation, including early returns on errors.
// No allocation or synchronization inside an unobserved gradient loop.
pub(in crate::xafs::rmc) struct GradientWork(Option<PreparedRefeffMonitor>);

impl GradientWork {
    fn set(&self, activity: Option<GradientActivity>) {
        if let Some(monitor) = &self.0 {
            monitor
                .0
                .progress
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .gradient = activity;
        }
    }

    pub(super) fn advance(&self, n: usize) {
        if let Some(monitor) = &self.0 {
            let mut reading = monitor.0.progress.lock().unwrap_or_else(|p| p.into_inner());
            match &mut reading.gradient {
                Some(GradientActivity::Radial { samples, .. }) => *samples += n,
                Some(GradientActivity::Screening { sites, .. }) => *sites += n,
                Some(GradientActivity::Derivatives { calculations, .. }) => *calculations += n,
                _ => unreachable!("only tables, screening and derivatives use incremental counts"),
            }
        }
    }

    pub(super) fn site_scanned(&self) {
        if let Some(monitor) = &self.0 {
            let mut reading = monitor.0.progress.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(GradientActivity::Derivatives { scanned, .. }) = &mut reading.gradient {
                *scanned += 1;
            }
        }
    }
}

impl Drop for GradientWork {
    fn drop(&mut self) {
        self.set(None);
    }
}
