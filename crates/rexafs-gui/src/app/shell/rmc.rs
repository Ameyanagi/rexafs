//! RMC mode in the existing Fitting workspace.
#[path = "rmc/gradient_view.rs"]
mod gradient_view;
#[path = "rmc/shell_view.rs"]
mod shell_view;
#[path = "rmc/structural_view.rs"]
mod structural_view;
use super::{
    button, chip,
    controls::{Menu, Tooltip, disclosure},
    fit_workspace::FitStep,
    molecule_view::{MoleculeScene, SceneAtom},
    section_label, segment, segmented,
};
use crate::plot_ranges::plot_builder;
use crate::{
    accessibility::{Control, readout},
    app::StudioApp,
    rmc_fitting::{self as engine, Action as RunAction, Event, FitMode, Progress, Request, Source},
    text::{noun_for, plural},
    widgets::{
        numeric_field::{FieldEvent, FieldKind, FieldPreview, NumericField},
        text_input::{InputEvent, TextInput},
    },
};
use gpui::{Context, Entity, IntoElement, ParentElement, Styled, div, prelude::*, px};
use rexafs::{
    rmc::{Configuration, GradientPaths, ResidualTrendStatus},
    structure::{Edge, Element},
};
use ruviz::prelude::Plot;
use ruviz_gpui::RuvizPlot;
use std::{path::PathBuf, sync::Arc, time::Duration};

const CACHE_MEMORY_FIELD: usize = 28;
const CACHE_MEMORY_TIP: &str = "Leave blank for Auto, or enter a limit in MiB for the scattering cache. Auto adapts to available memory. The app also needs memory for other data. Changes apply when starting a run or resuming a saved run. A paused worker keeps its current setting.";

#[derive(Debug, Default, PartialEq, Eq)]
enum RunPhase {
    #[default]
    Idle,
    Previewing,
    Gradient {
        starts: usize,
        passes: usize,
    },
    Seeding {
        starts: usize,
    },
    Preparing,
    Restoring,
    Running,
    Pausing,
    Paused,
    Stopping,
    Saved,
    Ended(String),
}
impl RunPhase {
    fn label(&self) -> &str {
        match self {
            Self::Idle => "Ready",
            Self::Previewing => "Preparing initial fit",
            Self::Gradient { .. } => "Running gradient fit",
            Self::Seeding { .. } => "Seeding the population with gradient fits",
            Self::Preparing => "Preparing exact ReFEFF",
            Self::Restoring => "Rebuilding saved fit",
            Self::Running => "Running",
            Self::Pausing => "Pausing after this step",
            Self::Paused => "Paused",
            Self::Stopping => "Stopping",
            Self::Saved => "Saved run",
            Self::Ended(phase) => phase,
        }
    }

    fn preparation_progress(
        &self,
        sites: usize,
        calc: &engine::CalculationProgress,
        refine_energy: bool,
    ) -> (String, String, Option<f32>, Option<gradient_view::Stage>) {
        let mut title = self.label().to_owned();
        let elapsed =
            |activity: &str| format!("{activity} · {:.0} s elapsed", calc.elapsed_seconds);
        let mut fraction = None;
        let mut stage = None;
        let calibrating = refine_energy
            && matches!(
                self,
                Self::Gradient { .. } | Self::Previewing | Self::Preparing
            );
        let batches = if calibrating { 4 } else { 1 };
        if sites > 0 && calc.cache.requests < sites as u64 {
            if matches!(self, Self::Gradient { .. } | Self::Seeding { .. }) {
                stage = Some(gradient_view::Stage::Input);
            }
            fraction = Some(calc.cache.requests as f32 / (sites * batches) as f32);
            title.push_str(&format!(
                " · {} / {} sites calculated",
                count(calc.cache.requests as usize),
                count(sites)
            ));
        } else if calibrating && sites > 0 && calc.cache.requests < (batches * sites) as u64 {
            // The one-dataset desktop session first calculates the input.
            // Each energy grid then shares one batch, followed by verification.
            let done = calc.cache.requests as usize;
            let action = match done / sites {
                1 => "Scanning the ΔE₀ range",
                2 => "Refining the initial ΔE₀",
                _ => "Verifying the initial ΔE₀",
            };
            let progress = done % sites;
            return (
                title,
                elapsed(&format!(
                    "{action} · {} / {} sites",
                    count(progress),
                    count(sites)
                )),
                Some(done as f32 / (sites * batches) as f32),
                matches!(self, Self::Gradient { .. }).then_some(gradient_view::Stage::Input),
            );
        } else {
            // The worker owns one calculator. Its counters include checked
            // starts and passes that left the structure unchanged.
            let checked = calc.gradient_starts;
            match *self {
                Self::Seeding { starts } if checked == starts => {
                    // Population filling has no fixed number of calculations.
                    // Keep the live calculator detail and hide the starts bar.
                    title = "Filling the initial population".into();
                }
                Self::Gradient { starts, .. } | Self::Seeding { starts }
                    if starts > 1 && checked < starts =>
                {
                    title.push_str(&format!(" · Start {} of {starts}", checked + 1));
                }
                _ => {}
            }
            #[cfg(feature = "refeff-runner")]
            if matches!(self, Self::Gradient { .. } | Self::Seeding { .. })
                && let Some((step, detail, progress)) =
                    calc.gradient.and_then(gradient_view::activity)
            {
                // An early stop can leave unused passes while the result is saved.
                if let Self::Gradient { starts, passes } = *self
                    && checked == starts
                    && calc.gradient_passes < passes
                {
                    title.push_str(&format!(
                        " · Structure pass {} of {passes}",
                        calc.gradient_passes + 1
                    ));
                }
                return (title, elapsed(&detail), progress, Some(step));
            }
        }
        (title, elapsed(&calc.description), fraction, stage)
    }
}

struct ResumeLimits {
    total: usize,
    cache_mib: Option<usize>,
}

enum RunStart {
    New(RunAction),
    PreviewSavedInputs,
    Resume(ResumeLimits),
}

enum ResumeIssue {
    // The number field already explains malformed input and offers to restore it.
    InvalidNumber,
    Limit(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ResultFrame {
    #[default]
    Best,
    Initial,
    Current,
    Refined,
}

impl ResultFrame {
    fn name(self) -> &'static str {
        match self {
            Self::Best => "best",
            Self::Initial => "initial",
            Self::Current => "current",
            Self::Refined => "refined",
        }
    }
}

// A setup supercell has no result frame. Its atom-only geometry is
// independent of the cluster selected in the Structure workspace.
struct ConfigurationScene {
    key: (Option<ResultFrame>, usize, u64),
    image: Arc<MoleculeScene>,
}

#[derive(Default)]
pub(crate) struct RmcState {
    pub project: engine::Project,
    pub control: Option<engine::Control>,
    diagnostic: Option<engine::diagnostics::DiagnosticControl>,
    diagnostic_generation: u64,
    calibration_focus: Option<gpui::FocusHandle>,
    results_focus: Option<gpui::FocusHandle>,
    refining: bool,
    refinement_plots: Vec<Entity<RuvizPlot>>,
    pub live: Option<Progress>,
    pub request: Option<Request>,
    phase: RunPhase,
    loading: bool,
    search_start: Option<(usize, f64)>,
    pub error: Option<String>,
    pub generation: u64,
    pub recovery: Option<PathBuf>,
    builder_generation: u64,
    builder_busy: bool,
    builder_error: Option<String>,
    fields: Vec<Entity<NumericField>>,
    texts: Vec<Entity<TextInput>>,
    plots: Vec<Entity<RuvizPlot>>,
    gradient_view: Option<gradient_view::View>,
    plotted_best: Option<(u64, bool)>,
    range_residual: Option<engine::range_residual::Comparison>,
    movement_warning: Option<String>,
    structural_plots: Vec<Entity<RuvizPlot>>,
    structural_key: Option<(usize, usize)>,
    structural_source: Option<Arc<engine::structural::History>>,
    structural_pair: usize,
    structural_view: usize,
    structural_settings: bool,
    plot_tab: usize,
    details_scroll: gpui::ScrollHandle,
    fit_plot_view: usize,
    hide_initial_curve: bool,
    full_history: bool,
    advanced: bool,
    // Keep the requested extension until a checkpoint replaces this one.
    // A cancelled resume restores the same controls.
    continuation: Option<Entity<NumericField>>,
    frame: ResultFrame,
    scene: Option<ConfigurationScene>,
    shell: Option<shell_view::ShellView>,
    page: Option<FitStep>,
    path_page: Option<FitStep>,
}
impl RmcState {
    // Validate the visible controls for both the button state and submission.
    // Keep errors attached to these values so a correction clears them immediately.
    fn cache_limit(&self, cx: &gpui::App) -> Result<Option<usize>, ResumeIssue> {
        let cache_mib = self.fields[CACHE_MEMORY_FIELD]
            .read(cx)
            .pending_value(cx)
            .map_err(|_| ResumeIssue::InvalidNumber)?
            .map(|v| v as usize);
        engine::memory::validate_manual(cache_mib).map_err(ResumeIssue::Limit)?;
        Ok(cache_mib)
    }

    fn resume_limits(&self, p: &Progress, cx: &gpui::App) -> Result<ResumeLimits, ResumeIssue> {
        let cache_mib = self.cache_limit(cx)?;
        let additional = match &self.continuation {
            Some(field) if p.completed >= p.limit => field
                .read(cx)
                .pending_value(cx)
                .map_err(|_| ResumeIssue::InvalidNumber)?
                .unwrap_or(0.) as usize,
            _ => 0,
        };
        let total = engine::continuation_limit(p.completed, p.limit, additional)
            .map_err(ResumeIssue::Limit)?;
        Ok(ResumeLimits { total, cache_mib })
    }

    /// True while a worker can still change or hold this state.
    pub(crate) fn is_active(&self) -> bool {
        self.loading || self.control.is_some() || self.diagnostic.is_some() || self.builder_busy
    }
    pub(crate) fn from_project(mut project: engine::Project) -> Self {
        let error = project.restore_results().err();
        let builder_error = if let Some(structure) = &project.structure {
            match engine::build_preview(structure, project.draft.repeats) {
                Ok(configuration) => {
                    project.configuration = Some(configuration);
                    None
                }
                Err(e) => {
                    project.configuration = None;
                    Some(e)
                }
            }
        } else {
            None
        };
        let mut state = Self {
            project,
            error,
            builder_error,
            ..Default::default()
        };
        state.restore_saved();
        state
    }

    fn can_export(&self) -> bool {
        !self.loading
            && self.project.saved.is_some()
            && (self.control.is_none() || self.phase == RunPhase::Paused)
    }

    fn result_frame(&self, frame: ResultFrame) -> Option<&rexafs::rmc::EnsembleState> {
        match frame {
            ResultFrame::Best => Some(&self.live.as_ref()?.best),
            ResultFrame::Initial => Some(&self.live.as_ref()?.initial),
            ResultFrame::Current if self.can_export() => {
                match self.project.saved.as_ref()?.checkpoint.as_ref() {
                    engine::search::Checkpoint::Rmc(c) => Some(c.current()),
                    engine::search::Checkpoint::Evolution { .. } => None,
                }
            }
            ResultFrame::Refined if self.can_export() => {
                Some(&self.project.refinement.as_ref()?.best)
            }
            _ => None,
        }
    }

    fn reset_results(&mut self) {
        self.search_start = None;
        self.plot_tab = 0;
        self.details_scroll = gpui::ScrollHandle::new();
        self.fit_plot_view = 0;
        self.frame = ResultFrame::Best;
        self.shell = None;
        self.hide_initial_curve = false;
        self.full_history = false;
        self.scene = None;
        self.plots.clear();
        self.gradient_view = None;
        self.plotted_best = None;
        self.range_residual = None;
        self.movement_warning = None;
        self.structural_source = None;
        self.structural_key = None;
        self.structural_plots.clear();
        self.structural_pair = 0;
        self.structural_view = 0;
        self.refinement_plots.clear();
    }

    // Only a confirmed write or a validated file load replaces project.saved.
    // A cancelled preview or a failed save must never offer to resume unsaved
    // live progress or pair the previous checkpoint with the new inputs.
    fn restore_saved(&mut self) {
        self.control = None;
        self.reset_results();
        if let Some(saved) = &self.project.saved {
            self.request = Some(saved.request.clone());
            self.live = Some(saved.progress.clone());
            self.phase = RunPhase::Saved;
        } else {
            self.request = None;
            self.live = None;
            self.phase = RunPhase::Idle;
        }
    }

    /// A new run can save a checkpoint before the first UI poll. While the
    /// button still says Cancel, keep the previous result and recovery entry.
    fn display_events(
        &self,
        action: RunAction,
        restoring: bool,
        disconnected: bool,
        messages: Vec<Event>,
        recovery: &std::path::Path,
    ) -> Option<Vec<Event>> {
        if self.phase != RunPhase::Stopping || self.live.is_some() {
            return Some(messages);
        }
        if restoring {
            // Drop the acknowledgement without accepting the continuation.
            // The worker keeps the prior checkpoint and reports Stopped.
            return Some(
                messages
                    .into_iter()
                    .filter(|event| matches!(event, Event::Stopped | Event::Error(_)))
                    .collect(),
            );
        }
        if !disconnected {
            return None;
        }
        // Keep the file for inspection but exclude it from Recover latest.
        let cancelled = match action {
            RunAction::Gradient { .. } => "cancelled-gradient.json",
            RunAction::SeedEvolution { .. } => "cancelled-seeding.json",
            RunAction::Preview => "cancelled-preview.json",
            RunAction::Optimize => "cancelled-preparation.json",
        };
        if let Err(error) = std::fs::rename(recovery, recovery.with_file_name(cancelled))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Some(vec![Event::Error(format!(
                "Recover latest run may still open the cancelled calculation. Could not set it aside: {error}"
            ))]);
        }
        Some(vec![Event::Stopped])
    }

    /// Publish a running checkpoint and its controls in the same UI update.
    fn show_progress(&mut self, progress: Progress) -> bool {
        self.search_start
            .get_or_insert((progress.completed, progress.elapsed_seconds));
        self.live = Some(progress);
        if matches!(
            self.phase,
            RunPhase::Preparing | RunPhase::Seeding { .. } | RunPhase::Restoring
        ) {
            self.phase = RunPhase::Running;
            true
        } else {
            false
        }
    }

    fn setup_step(&self) -> (FitStep, &'static str) {
        if self.project.structure.is_none() && self.project.configuration.is_none() {
            (FitStep::Structure, "Choose structure →")
        } else if self.project.configuration.is_none()
            || self.builder_error.is_some()
            || self.builder_busy
        {
            (FitStep::Calculate, "Review supercell →")
        } else {
            (FitStep::Model, "Review fit settings →")
        }
    }

    /// Records that the worker has ended with `phase` (for example "Stopped"
    /// or "Attempt limit reached") and returns the window-footer status line.
    ///
    /// Messages raised against the active run, such as "Stop and save the
    /// current RMC run before starting another.", no longer apply once it has
    /// ended, so they are cleared instead of sitting beside the Resume button.
    /// The returned line replaces whatever the footer showed before the run,
    /// which is often an unrelated path-fit R-factor. A worker error is set
    /// after this call, so it is not lost.
    fn end_run(&mut self, phase: String, gradient_only: bool) -> String {
        self.control = None;
        self.error = None;
        let unit = self.request.as_ref().map_or("attempts", |r| r.unit());
        let status = if gradient_only {
            "Gradient fit complete · checkpoint saved".into()
        } else {
            run_end_status(&phase, self.live.as_ref().map(|p| p.completed), unit)
        };
        self.phase = RunPhase::Ended(phase);
        status
    }
}
/// Footer line for an RMC run that ended with `phase` after `completed`
/// attempts or generations (`None` when it ended during preparation).
fn run_end_status(phase: &str, completed: Option<usize>, unit: &str) -> String {
    let phase = phase.to_lowercase();
    match completed {
        Some(n) => format!(
            "RMC {phase} · {} completed {unit} · checkpoint saved",
            count(n)
        ),
        None => format!("RMC {phase} before preparation finished"),
    }
}
impl StudioApp {
    pub(super) fn fit_mode_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        button(
            &self.theme,
            "fit-mode-picker",
            format!("Method: {} ▾", self.fit_mode.label()),
            false,
        )
        .on_click(cx.listener(|app, event, window, cx| {
            app.open_chrome_menu(Menu::FitMode, event, window, cx)
        }))
    }
    pub(super) fn fit_mode_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut out = div().flex().flex_col().gap_2().p_2();
        for (i, mode) in FitMode::ALL.into_iter().enumerate() {
            out = out.child(
                chip(
                    &self.theme,
                    ("fit-mode", i),
                    mode.label(),
                    self.fit_mode == mode,
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.set_fit_mode(mode, cx);
                    app.close_chrome_menu(window, cx);
                })),
            );
        }
        out
    }
    pub(crate) fn set_fit_mode(&mut self, mode: FitMode, cx: &mut Context<Self>) {
        if mode == self.fit_mode {
            return;
        }
        self.rmc.scene = None;
        if mode == FitMode::Rmc {
            self.initialize_rmc_ranges(cx);
            self.rmc.path_page = Some(self.stage_view.fit_step);
            self.stage_view.fit_step = self.rmc.page.unwrap_or(FitStep::Structure);
        } else {
            self.rmc.page = Some(self.stage_view.fit_step);
            self.stage_view.fit_step = self.rmc.path_page.unwrap_or(FitStep::Model);
            self.refresh_structure(cx);
            self.rebuild_structure_plot(cx);
        }
        self.fit_mode = mode;
        cx.notify();
    }
    pub(super) fn rmc_job_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let (Some(control), Some(request)) = (&self.rmc.control, &self.rmc.request) else {
            return div();
        };
        let t = self.theme;
        let phase = &self.rmc.phase;
        let paused = *phase == RunPhase::Paused;
        let stopping = *phase == RunPhase::Stopping;
        let preparing = matches!(
            phase,
            RunPhase::Preparing
                | RunPhase::Previewing
                | RunPhase::Gradient { .. }
                | RunPhase::Seeding { .. }
                | RunPhase::Restoring
        ) || self.rmc.live.is_none();
        let preview = paused && self.rmc.live.as_ref().is_some_and(|p| p.completed == 0);
        let calculation = control.calculation_progress();
        let mut title = if preview {
            "Initial fit ready"
        } else {
            phase.label()
        }
        .to_owned();
        let mut detail = String::new();
        let mut fraction = None;
        let mut stage = None;
        if let Some(p) = self.rmc.live.as_ref().filter(|_| !preparing) {
            let progress = (p.completed as f64 / p.limit.max(1) as f64).clamp(0., 1.);
            fraction = Some(progress as f32);
            if preview {
                detail = format!(
                    "Review the curves before starting {} {}. The initial fit is saved.",
                    count(p.limit),
                    request.unit()
                );
            } else {
                let percent = if progress > 0. && progress < 0.001 {
                    "<0.1%".into()
                } else if progress > 0.999 && progress < 1. {
                    ">99.9%".into()
                } else {
                    format!("{:.1}%", 100. * progress)
                };
                title.push_str(&format!(
                    " · {} / {} {}  ({percent})",
                    count(p.completed),
                    count(p.limit),
                    request.unit()
                ));
                if paused {
                    detail = "Checkpoint saved · Resume keeps the prepared calculator".into();
                } else if let Some((start, elapsed)) = self.rmc.search_start
                    && p.completed > start
                    && p.elapsed_seconds > elapsed
                {
                    let rate = (p.completed - start) as f64 / (p.elapsed_seconds - elapsed);
                    detail = format!(
                        "{rate:.2} {}/s · {:.1} s active",
                        request.unit(),
                        p.elapsed_seconds
                    );
                } else {
                    detail = "Waiting for the first completed step".into();
                }
            }
        } else if let Some(calc) = &calculation {
            (title, detail, fraction, stage) = phase.preparation_progress(
                request.absorbers().len(),
                calc,
                request.settings.energy_refinement.is_some(),
            );
        } else if matches!(phase, RunPhase::Gradient { .. }) {
            stage = Some(gradient_view::Stage::Input);
            detail = "Preparing the initial spectrum · 0 s elapsed".into();
            fraction = Some(0.);
        }
        let title = format!("{} · {title}", request.mode().label());
        if let Some(calc) = &calculation
            && !preparing
            && !preview
        {
            detail.push_str(&format!(
                " · Cache {:.0} / {:.0} MiB ({})",
                calc.cache.bytes as f64 / engine::memory::MIB as f64,
                calc.budget.bytes as f64 / engine::memory::MIB as f64,
                if calc.budget.automatic {
                    "Auto"
                } else {
                    "Fixed"
                }
            ));
        }
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(t.raised)
            .child(
                Control::new(
                    div().id("rmc-progress"),
                    if let Some(stage) = stage {
                        format!("{title} · {} · {detail}", stage.label())
                    } else if detail.is_empty() {
                        title.clone()
                    } else {
                        format!("{title} · {detail}")
                    },
                    accesskit::Role::Label,
                )
                .flex_1()
                .min_w(px(200.))
                .flex()
                .flex_col()
                .gap_1()
                .child(title)
                .when_some(stage, |d, current| d.child(current.strip(&t)))
                .when(!detail.is_empty(), |d| d.child(hint(&t, detail))),
            );
        if paused {
            let busy = self.rmc.diagnostic.is_some();
            bar = bar.child(
                button(
                    &t,
                    "rmc-resume-live",
                    if preview {
                        "Start optimization"
                    } else {
                        "Resume"
                    },
                    true,
                )
                .disabled(busy)
                .when(busy, |d| d.opacity(0.45).cursor_default())
                .on_click(cx.listener(|app, _, window, cx| app.resume_rmc(window, cx))),
            );
        } else if !preparing && !stopping {
            let pausing = *phase == RunPhase::Pausing;
            bar = bar.child(
                button(
                    &t,
                    "rmc-pause",
                    if pausing { "Pausing…" } else { "Pause" },
                    false,
                )
                .disabled(pausing)
                .when(pausing, |d| d.opacity(0.45).cursor_default())
                .on_click(cx.listener(|app, _, window, cx| {
                    if let Some(c) = &app.rmc.control {
                        c.pause();
                        app.focus_after_rmc_action(window, cx);
                        app.rmc.phase = RunPhase::Pausing;
                        app.status = "Pausing RMC after this step…".into();
                    }
                    cx.notify();
                })),
            );
        }
        let stop_label = match phase {
            RunPhase::Stopping => "Stopping…",
            RunPhase::Previewing => "Cancel preview",
            RunPhase::Gradient { .. } => "Cancel gradient fit",
            RunPhase::Seeding { .. } => "Cancel seeding",
            RunPhase::Restoring => "Cancel resume",
            RunPhase::Preparing => "Cancel preparation",
            _ => "Stop and save",
        };
        bar = bar.child(
            button(&t, "rmc-stop", stop_label, false)
                .disabled(stopping)
                .when(stopping, |d| d.opacity(0.45).cursor_default())
                .on_click(cx.listener(move |app, _, window, cx| {
                    if let Some(c) = &app.rmc.control {
                        c.stop();
                        app.focus_after_rmc_action(window, cx);
                        app.rmc.phase = RunPhase::Stopping;
                        app.status = if preparing {
                            "Cancelling RMC preparation…"
                        } else {
                            "Stopping RMC and saving the checkpoint…"
                        }
                        .into();
                    }
                    cx.notify();
                })),
        );
        if let Some(calc) = calculation {
            if calc.budget.automatic && calc.budget.memory.is_none() {
                bar = bar.child(
                    readout(
                        "rmc-memory-fallback",
                        "Available memory could not be read. Auto is using the 256 MiB fallback.",
                    )
                    .w_full()
                    .text_size(px(11.5))
                    .text_color(t.warn),
                );
            }
            if let Some(warning) = calc.cache_warning {
                bar = bar.child(
                    readout("rmc-live-cache-warning", warning)
                        .w_full()
                        .text_size(px(11.5))
                        .text_color(t.warn),
                );
            }
        }
        div().flex_none().flex().flex_col().child(bar).when_some(
            fraction.filter(|v| *v > 0.).map(|v| v.min(1.)),
            |d, width| {
                d.child(
                    div()
                        .h(px(3.))
                        .bg(t.border)
                        .child(div().h_full().w(gpui::relative(width)).bg(t.accent)),
                )
            },
        )
    }
    fn rmc_source(&self) -> Source {
        Source {
            group_id: self.current_group_index().and_then(|ix| self.group_id(ix)),
            label: self.spectrum_label.to_string(),
            path: self.spectrum_path.clone(),
            fingerprint: self.spectrum_fingerprint,
            recipe: self.ui_params().clone(),
        }
    }
    fn rmc_source_stale(&self) -> bool {
        self.rmc.request.as_ref().is_some_and(|r| {
            r.source.group_id != self.current_group_index().and_then(|ix| self.group_id(ix))
                || r.source.fingerprint != self.spectrum_fingerprint
                || r.source.path != self.spectrum_path
        })
    }
    fn new_rmc_request(&self) -> Result<Request, String> {
        if self.fit_running || self.feff_running || self.batch_running {
            return Err("Wait for the active fit or scattering calculation to finish.".into());
        }
        if self.load_running || self.stale_plots.is_some() {
            return Err("Wait for successful spectrum processing.".into());
        }
        if !cfg!(feature = "refeff-runner") {
            return Err("RMC requires a desktop build with ReFEFF.".into());
        }
        let spectrum = self
            .spectrum
            .as_ref()
            .ok_or("Select a processed spectrum.")?;
        let config = self
            .rmc
            .project
            .configuration
            .clone()
            .ok_or("Pick a structure and build its supercell first.")?;
        Request::new(spectrum, config, &self.rmc.project.draft, self.rmc_source())
    }
    // The activated button disappears on the next render. Move focus now so
    // shortcuts still reach the workspace, without stealing focus on completion.
    fn focus_after_rmc_action(&self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.rmc
            .results_focus
            .as_ref()
            .filter(|_| {
                self.fit_mode == FitMode::Rmc && self.stage_view.fit_step == FitStep::Results
            })
            .unwrap_or(&self.root_focus)
            .focus(window, cx);
    }

    fn begin_rmc(&mut self, start: RunStart, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.rmc.loading {
            return;
        }
        if self.rmc.diagnostic.is_some() {
            self.rmc.error = Some("Finish or cancel the calibration preview first.".into());
            cx.notify();
            return;
        }
        if self.fit_running || self.feff_running || self.batch_running {
            self.rmc.error =
                Some("Wait for the active fit or scattering calculation to finish.".into());
            cx.notify();
            return;
        }
        if self.rmc.control.is_some() {
            self.rmc.error =
                Some("Stop and save the current RMC run before starting another.".into());
            return;
        }
        if matches!(start, RunStart::New(_)) {
            if self.rmc.builder_busy || self.rmc.builder_error.is_some() {
                self.rmc.error = Some(
                    "Wait for a valid supercell preview before preparing or running RMC.".into(),
                );
                cx.notify();
                return;
            }
            if let Err(e) = self.commit_rmc_fields(cx) {
                self.rmc.error = Some(e);
                cx.notify();
                return;
            }
        }
        let (request, resume, action) = match start {
            RunStart::Resume(_) | RunStart::PreviewSavedInputs => {
                let Some(saved) = &self.rmc.project.saved else {
                    self.rmc.error = Some("Load a saved RMC checkpoint first.".into());
                    cx.notify();
                    return;
                };
                if let RunStart::Resume(limits) = start {
                    let mut request = saved.request_with_cache(limits.cache_mib);
                    request.set_limit(limits.total);
                    (request, Some(saved.clone()), RunAction::Optimize)
                } else {
                    // Start at the original configuration. Scores, history and
                    // the random stream belong to the previous calculator.
                    let Ok(cache_mib) = self.rmc.cache_limit(cx) else {
                        cx.notify();
                        return;
                    };
                    (
                        saved.request_with_cache(cache_mib),
                        None,
                        RunAction::Preview,
                    )
                }
            }
            RunStart::New(action) => match self.new_rmc_request() {
                Ok(request) => (request, None, action),
                Err(e) => {
                    self.rmc.error = Some(e);
                    cx.notify();
                    return;
                }
            },
        };
        let Some(root) = crate::settings::app_dir() else {
            self.rmc.error = Some("Cannot create the RMC recovery directory.".into());
            return;
        };
        let dir = match tempfile::Builder::new().prefix("run-").tempdir_in({
            let path = root.join("rmc");
            if let Err(e) = std::fs::create_dir_all(&path) {
                self.rmc.error = Some(e.to_string());
                return;
            }
            path
        }) {
            Ok(dir) => dir.keep(),
            Err(e) => {
                self.rmc.error = Some(e.to_string());
                return;
            }
        };
        let recovery = dir.join("checkpoint.json");
        let restoring = resume.is_some();
        let phase = match action {
            RunAction::Preview => RunPhase::Previewing,
            RunAction::Gradient { starts, passes, .. } => RunPhase::Gradient { starts, passes },
            RunAction::SeedEvolution { starts, .. } => RunPhase::Seeding { starts },
            RunAction::Optimize if restoring => RunPhase::Restoring,
            RunAction::Optimize => RunPhase::Preparing,
        };
        let (control, rx) = engine::spawn(request.clone(), resume, recovery.clone(), action);
        self.rmc.generation += 1;
        let generation = self.rmc.generation;
        let project = self.project_generation;
        self.rmc.control = Some(control);
        self.rmc.request = Some(request);
        self.rmc.error = None;
        self.rmc.live = None;
        self.rmc.reset_results();
        self.status = format!("RMC · {}", phase.label()).into();
        self.rmc.phase = phase;
        self.stage_view.fit_step = FitStep::Results;
        self.focus_after_rmc_action(window, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let mut disconnected = false;
                let mut messages = Vec::new();
                loop {
                    match rx.try_recv() {
                        Ok(m) => messages.push(m),
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                        Err(_) => break,
                    }
                }
                let keep = this
                    .update(cx, |app, cx| {
                        if app.rmc.generation != generation || app.project_generation != project {
                            return false;
                        }
                        let Some(messages) = app.rmc.display_events(
                            action,
                            restoring,
                            disconnected,
                            messages,
                            &recovery,
                        ) else {
                            return true;
                        };
                        let mut refresh = false;
                        let mut failure = None;
                        for message in messages {
                            let finished = matches!(&message, Event::Finished(_));
                            let paused = matches!(&message, Event::Paused(_));
                            match message {
                                Event::Restored(p, accept) => {
                                    if app.rmc.show_progress(*p) {
                                        app.status = "RMC optimization running".into();
                                    }
                                    let _ = accept.send(());
                                    refresh = true;
                                }
                                Event::Progress(p) => {
                                    app.rmc.show_progress(*p);
                                    refresh = true;
                                }
                                Event::Saved(saved)
                                | Event::Paused(saved)
                                | Event::Finished(saved) => {
                                    if (!restoring && app.rmc.recovery.as_ref() != Some(&recovery))
                                        || app.rmc.project.saved.as_ref().is_none_or(|s| {
                                            s.progress.completed != saved.progress.completed
                                                || s.progress.limit != saved.progress.limit
                                        })
                                    {
                                        app.rmc.project.refinement = None;
                                        app.rmc.refinement_plots.clear();
                                    }
                                    app.rmc.recovery = Some(recovery.clone());
                                    if finished || paused {
                                        app.rmc.live = Some(saved.progress.clone());
                                    } else if app.rmc.show_progress(saved.progress.clone()) {
                                        app.status = "RMC optimization running".into();
                                    }
                                    if finished {
                                        app.status = app
                                            .rmc
                                            .end_run(saved.status.clone(), saved.gradient_only())
                                            .into();
                                        if app.fit_mode == FitMode::Rmc {
                                            app.stage_view.fit_step = FitStep::Results;
                                        }
                                    }
                                    if paused && app.rmc.phase != RunPhase::Stopping {
                                        app.rmc.search_start.get_or_insert((
                                            saved.progress.completed,
                                            saved.progress.elapsed_seconds,
                                        ));
                                        app.rmc.phase = RunPhase::Paused;
                                        app.status = if saved.progress.completed == 0 {
                                            "RMC initial fit ready · checkpoint saved".into()
                                        } else {
                                            "RMC paused · checkpoint saved".into()
                                        };
                                    }
                                    app.rmc.continuation = None;
                                    app.rmc.shell = None;
                                    app.rmc.scene = None;
                                    app.rmc.project.saved = Some(saved);
                                    refresh = true;
                                }
                                Event::Stopped => {
                                    app.rmc.restore_saved();
                                    app.status = if app.rmc.live.is_some() {
                                        "RMC preparation cancelled · previous checkpoint restored"
                                            .into()
                                    } else {
                                        "RMC preparation cancelled".into()
                                    };
                                    refresh = true;
                                }
                                Event::Error(error) => failure = Some(error),
                            }
                        }
                        if disconnected && app.rmc.control.is_some() && failure.is_none() {
                            failure = Some("The RMC worker ended unexpectedly.".into());
                        }
                        if let Some(error) = failure {
                            app.rmc.restore_saved();
                            let message = if app.rmc.live.is_some() {
                                "RMC stopped · showing the last saved checkpoint"
                            } else {
                                "RMC stopped · see the RMC panel"
                            };
                            app.set_status(crate::app::StatusKind::Error, message);
                            app.rmc.error = Some(error);
                            refresh = true;
                        }
                        if refresh {
                            app.rebuild_rmc_plots(cx);
                        }
                        cx.notify();
                        !disconnected
                    })
                    .unwrap_or(false);
                if !keep {
                    // A cancelled preparation may have left an empty directory.
                    // remove_dir never deletes a checkpoint, even after a late save.
                    if disconnected {
                        let _ = std::fs::remove_dir(&dir);
                    }
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn resume_rmc(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.rmc.loading || self.rmc.diagnostic.is_some() {
            return;
        }
        let Some(p) = self.rmc.live.as_ref() else {
            return;
        };
        self.rmc.error = None;
        if let Some(c) = &self.rmc.control {
            self.rmc.project.refinement = None;
            self.rmc.refinement_plots.clear();
            self.rmc.search_start = Some((p.completed, p.elapsed_seconds));
            c.resume(p.limit);
            self.focus_after_rmc_action(window, cx);
            self.rmc.phase = RunPhase::Running;
            self.status = "RMC optimization running".into();
            cx.notify();
            return;
        }
        let Ok(limits) = self.rmc.resume_limits(p, cx) else {
            cx.notify();
            return;
        };
        self.begin_rmc(RunStart::Resume(limits), window, cx);
    }
    fn rmc_checkpoint_dialog(&mut self, cx: &mut Context<Self>) {
        let project = self.project_generation;
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open checkpoint".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await
                && let Some(path) = paths.first()
            {
                this.update(cx, |app, cx| {
                    if app.project_generation == project {
                        app.load_rmc_checkpoint(Some(path.clone()), cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }
    fn load_rmc_checkpoint(&mut self, selected: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.rmc.is_active() {
            self.rmc.error =
                Some("Finish the current RMC work before opening a checkpoint.".into());
            cx.notify();
            return;
        }
        self.rmc.generation += 1;
        self.rmc.loading = true;
        self.rmc.error = None;
        self.status = "Opening RMC checkpoint…".into();
        let project = self.project_generation;
        let generation = self.rmc.generation;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let path = match selected {
                        Some(path) => path,
                        None => {
                            let root = crate::settings::app_dir()
                                .ok_or("Cannot locate RMC recovery files.")?;
                            engine::latest_recovery(&root.join("rmc"))?
                        }
                    };
                    engine::load_run(&path).map(|run| (path, run))
                })
                .await;
            this.update(cx, |app, cx| {
                if app.project_generation != project || app.rmc.generation != generation {
                    return;
                }
                app.rmc.loading = false;
                match result {
                    Ok((path, saved)) => {
                        app.rmc.project.refinement = None;
                        app.rmc.continuation = None;
                        app.rmc.project.saved = Some(Box::new(saved));
                        app.rmc.recovery = Some(path);
                        app.rmc.restore_saved();
                        app.rebuild_rmc_plots(cx);
                        app.stage_view.fit_step = FitStep::Results;
                        app.status = "RMC checkpoint opened".into();
                    }
                    Err(e) => {
                        app.set_status(
                            crate::app::StatusKind::Error,
                            "Could not open the RMC checkpoint",
                        );
                        app.rmc.error = Some(e);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(crate) fn initialize_rmc_ranges(&mut self, cx: &mut Context<Self>) {
        if self.rmc.project.spectrum_defaults_applied
            || self.rmc.project.saved.is_some()
            || self.rmc.is_active()
            || self
                .spectrum
                .as_ref()
                .is_none_or(|s| s.k().is_none() || s.chi().is_none())
        {
            return;
        }
        // Users can edit the form before processing finishes. Keep pending
        // edits and ranges loaded from older projects.
        let Ok(draft) = self.pending_rmc_draft(cx) else {
            return;
        };
        if draft.transform_settings.is_some() || draft.ranges != engine::Draft::default().ranges {
            return;
        }
        self.rmc.project.draft = draft;
        self.use_rmc_spectrum_ranges(cx);
    }
    fn use_rmc_spectrum_ranges(&mut self, cx: &mut Context<Self>) {
        let recipe = self.ui_params().clone();
        let result = self
            .spectrum
            .as_ref()
            .ok_or_else(|| "Prepare a spectrum in Process › Background first.".to_string())
            .and_then(|spectrum| self.rmc.project.use_spectrum_ranges(spectrum, &recipe));
        match result {
            Ok(()) => {
                self.rmc.fields.clear();
                self.rmc.texts.clear();
                self.rmc.error = None;
            }
            Err(e) => self.rmc.error = Some(e),
        }
        cx.notify();
    }
    fn suggest_rmc_supercell(&mut self, cx: &mut Context<Self>) {
        let Some(structure) = &self.rmc.project.structure else {
            return;
        };
        let read = |index: usize, fallback: f64| -> Result<f64, String> {
            self.rmc.fields.get(index).map_or(Ok(fallback), |f| {
                f.read(cx)
                    .pending_value(cx)
                    .map_err(|_| "Enter a valid cluster radius and displacement.".to_string())?
                    .ok_or_else(|| "Enter an explicit cluster radius and displacement.".to_string())
            })
        };
        let values = read(3, self.rmc.project.draft.options.cluster_radius).and_then(|radius| {
            read(6, self.rmc.project.draft.max_displacement)
                .map(|displacement| (radius, displacement))
        });
        let (radius, displacement) = match values {
            Ok((radius, displacement)) if radius > 0.5 && radius < 50. && displacement > 0. => {
                (radius, displacement)
            }
            _ => {
                self.rmc.builder_error = Some(
                    "Set a cluster radius between 0.5 and 50 Å and a positive displacement.".into(),
                );
                cx.notify();
                return;
            }
        };
        self.rmc.project.draft.options.cluster_radius = radius;
        self.rmc.project.draft.max_displacement = displacement;
        let draft = &self.rmc.project.draft;
        match rexafs::rmc::suggested_supercell_repeats(
            structure,
            2. * (draft.options.cluster_radius + draft.max_displacement),
        ) {
            Ok(repeats) => {
                self.rmc.project.draft.repeats = repeats;
                for (i, value) in repeats.into_iter().enumerate() {
                    if let Some(field) = self.rmc.fields.get(i) {
                        field.update(cx, |f, cx| f.set_value(Some(value as f64), cx));
                    }
                }
                self.build_rmc_supercell(cx);
            }
            Err(e) => {
                self.rmc.builder_error = Some(e.to_string());
                cx.notify();
            }
        }
    }
    /// Debounce only the geometry preview. It never prepares scattering, and a
    /// generation token prevents an older build replacing a newer draft/project.
    fn build_rmc_supercell(&mut self, cx: &mut Context<Self>) {
        self.rmc.builder_generation += 1;
        let generation = self.rmc.builder_generation;
        let project = self.project_generation;
        let result = (|| -> Result<_, String> {
            let structure = self
                .rmc
                .project
                .structure
                .clone()
                .ok_or("Choose a structure first.")?;
            let mut repeats = self.rmc.project.draft.repeats;
            for (i, field) in self.rmc.fields.iter().take(3).enumerate() {
                let value = field
                    .read(cx)
                    .pending_value(cx)
                    .map_err(|_| "Enter positive integer repeat counts.")?
                    .ok_or("Enter all three repeat counts.")?;
                if !(1. ..=10_000.).contains(&value) {
                    return Err("Repeat counts must be between 1 and 10,000.".into());
                }
                repeats[i] = value as usize;
            }
            Ok((structure, repeats))
        })();
        let (structure, repeats) = match result {
            Ok(value) => value,
            Err(e) => {
                self.rmc.builder_busy = false;
                self.rmc.builder_error = Some(e);
                cx.notify();
                return;
            }
        };
        self.rmc.builder_busy = true;
        self.rmc.builder_error = None;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            if !this
                .update(cx, |app, _| {
                    app.project_generation == project && app.rmc.builder_generation == generation
                })
                .unwrap_or(false)
            {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move { engine::build_preview(&structure, repeats) })
                .await;
            this.update(cx, |app, cx| {
                if app.project_generation != project || app.rmc.builder_generation != generation {
                    return;
                }
                app.rmc.builder_busy = false;
                match result {
                    Ok(configuration) => {
                        app.rmc.project.configuration = Some(configuration);
                        app.rmc.project.draft.repeats = repeats;
                        app.rmc.scene = None;
                    }
                    Err(e) => app.rmc.builder_error = Some(e),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
    fn use_rmc_structure(&mut self, cx: &mut Context<Self>) {
        let Some(summary) = self.structure.summary.clone() else {
            return;
        };
        self.initialize_rmc_ranges(cx);
        self.rmc.fields.clear();
        self.rmc.texts.clear();
        self.rmc.project.configuration = None;
        self.rmc.project.structure = Some((*summary.structure).clone());
        self.rmc.project.label = summary.structure.formula();
        if let Some(z) = self
            .structure
            .absorber
            .as_ref()
            .and_then(|s| Element::from_symbol(s))
            .map(|e| e.z)
        {
            self.rmc.project.draft.absorber = z;
        }
        self.suggest_rmc_supercell(cx);
        self.stage_view.fit_step = FitStep::Calculate;
    }
    pub(super) fn rmc_workspace(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        let step = self.stage_view.fit_step;
        if matches!(step, FitStep::Calculate | FitStep::Model) {
            self.ensure_rmc_fields(cx);
        }
        let mut nav = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2();
        let results_focus = self
            .rmc
            .results_focus
            .get_or_insert_with(|| cx.focus_handle());
        for (i, (dest, label)) in [
            (FitStep::Structure, "1 · Structure"),
            (FitStep::Calculate, "2 · Supercell"),
            (FitStep::Model, "3 · Fit settings"),
            (FitStep::Results, "4 · Results"),
        ]
        .into_iter()
        .enumerate()
        {
            nav = nav.child(
                chip(&t, ("rmc-page", i), label, step == dest)
                    .when(dest == FitStep::Results, |tab| {
                        tab.track_focus(results_focus)
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if dest == FitStep::Model {
                            app.initialize_rmc_ranges(cx);
                        }
                        app.stage_view.fit_step = dest;
                        app.rmc.scene = None;
                        cx.notify();
                    })),
            );
        }
        nav = nav.child(div().flex_1());
        if self.rmc.loading {
            nav = nav.child(hint(&t, "Opening checkpoint…"));
        } else if self.rmc.control.is_none() {
            let busy = self.rmc.is_active();
            nav = nav
                .child(
                    button(&t, "rmc-open-run", "Open checkpoint…", false)
                        .disabled(busy)
                        .when(busy, |d| d.opacity(0.45).cursor_default())
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.focus_after_rmc_action(window, cx);
                            app.rmc_checkpoint_dialog(cx);
                        })),
                )
                .child(
                    button(&t, "rmc-recover-latest", "Recover latest run", false)
                        .disabled(busy)
                        .when(busy, |d| d.opacity(0.45).cursor_default())
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.focus_after_rmc_action(window, cx);
                            app.load_rmc_checkpoint(None, cx);
                        })),
                );
        }
        nav = nav.child(self.fit_mode_picker(cx));
        let (setup, label) = self.rmc.setup_step();
        let needs_structure =
            matches!(step, FitStep::Calculate | FitStep::Model) && setup == FitStep::Structure;
        let mut out = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(nav)
            .when(step != FitStep::Results && !needs_structure, |d| {
                d.child(self.rmc_workflow_header(cx))
            })
            .child(self.rmc_job_bar(cx));
        if let Some(error) = &self.rmc.error {
            out = out.child(
                div()
                    .px_3()
                    .py_2()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .bg(t.raised)
                    .child(readout("rmc-error", error.replace("explicitly increase AccelerationSettings.max_total_paths", "increase Catalogue path limit in Fit settings and start a new run. Cache memory is a separate limit"))
                        .flex_1().min_w_0().whitespace_normal().text_color(t.warn))
                    .when(error.contains("max_total_paths"), |bar| bar.child(
                        button(&t, "rmc-path-settings", "Path limit…", false).flex_shrink_0()
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.initialize_rmc_ranges(cx);
                                app.stage_view.fit_step = FitStep::Model;
                                app.rmc.scene = None;
                                cx.notify();
                            }))))
                    .child(button(&t, "rmc-dismiss-error", "Dismiss", false).flex_shrink_0().on_click(
                        cx.listener(|app, _, window, cx| {
                            app.rmc.error = None;
                            app.focus_after_rmc_action(window, cx);
                            cx.notify();
                        }),
                    )),
            );
        }
        if needs_structure
            || (step == FitStep::Results && self.rmc.live.is_none() && self.rmc.control.is_none())
        {
            let (heading, body) = match setup {
                FitStep::Structure => (
                    "Choose a starting structure",
                    "Pick a crystal from the library or open a CIF. You can also open an existing checkpoint above.",
                ),
                FitStep::Calculate => (
                    "Check the supercell",
                    "Review the cell repeats and atom count before setting up a fit.",
                ),
                _ => (
                    "Ready to calculate the initial fit",
                    "Preview the calculated curves against the experiment before starting optimization.",
                ),
            };
            return out.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_4()
                    .child(div().text_size(px(18.)).child(heading))
                    .child(hint(&t, body))
                    .child(
                        button(&t, "rmc-back-setup", label, true).on_click(cx.listener(
                            move |app, _, window, cx| {
                                if setup == FitStep::Model {
                                    app.initialize_rmc_ranges(cx);
                                }
                                app.stage_view.fit_step = setup;
                                app.rmc.scene = None;
                                app.focus_after_rmc_action(window, cx);
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        if step != FitStep::Results && self.rmc.control.is_some() {
            out = out.child(readout(
                "rmc-draft-notice",
                "Changes here apply to the next run. Return to Results to review the active fit.",
            ).px_3().py_2().text_color(t.warn));
        }
        if self.rmc.request.is_some() && !self.load_running {
            if self.spectrum.is_none() {
                out = out.child(
                    readout(
                        "rmc-saved-input",
                        "Using the spectrum saved in this checkpoint. No import is needed.",
                    )
                    .px_3()
                    .py_2()
                    .text_size(px(11.5))
                    .text_color(t.text_muted),
                );
            } else if self.rmc_source_stale() {
                out = out.child(readout(
                    "rmc-saved-input",
                    "The active spectrum or processing differs. This run keeps its saved inputs.",
                ).px_3().py_2().text_color(t.warn));
            }
        }
        if step == FitStep::Structure {
            let library = self.structure_library_panel(cx).into_any_element();
            let viewer = self.structure_center(cx).into_any_element();
            return out.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .child(
                        div()
                            .id("rmc-library")
                            .w(px(350.))
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .overflow_y_scroll()
                            .child(library),
                    )
                    .child(viewer),
            );
        }
        if matches!(step, FitStep::Calculate | FitStep::Model) {
            let is_cell = step == FitStep::Calculate;
            let search = self.rmc.project.draft.search;
            let evolutionary = search != engine::search::Mode::Rmc;
            let refine_energy = self.rmc.project.draft.refines_energy();
            let mut panel = div()
                .id("rmc-settings")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_3()
                .flex()
                .flex_col()
                .gap_3();
            // Label on the left, control starting at the value column of the
            // NumericField rows (98 px input + 14 px stepper + 22 px unit + gaps).
            let row = |label: &'static str, control: gpui::Div| {
                div()
                    .flex()
                    .items_center()
                    .px_3()
                    .gap_1p5()
                    .child(div().flex_1().min_w_0().child(label))
                    .child(div().w(px(140.)).flex_none().flex().child(control))
            };
            // Natural-width action instead of a stretched full-width bar.
            let action = |control: Control| div().flex().px_3().child(control);
            if is_cell {
                panel = panel.child(section_label(&t, "Periodic supercell")).child(with_tip(
                    &t,
                    "rmc-repeats",
                    "Edit the repeats to update the 3D preview. Scattering starts only when you prepare or run.",
                    div().flex().flex_col().gap_3().children(self.rmc.fields[..3].iter().cloned()),
                ));
                panel = panel.child(action(
                    button(&t, "rmc-supercell", "Use suggested size", false)
                        .on_click(cx.listener(|app, _, _, cx| app.suggest_rmc_supercell(cx))),
                ));
                if self.rmc.builder_busy {
                    panel = panel.child(hint(&t, "Updating preview…"));
                }
                if let Some(e) = &self.rmc.builder_error {
                    panel = panel.child(
                        div()
                            .text_color(t.warn)
                            .child(format!("{e} Showing the last valid preview.")),
                    );
                }
                if let Some(c) = &self.rmc.project.configuration {
                    let absorbers =
                        engine::selected_absorbers(c, &self.rmc.project.draft).map(|v| v.len());
                    if let Err(e) = &absorbers {
                        panel = panel.child(div().text_color(t.warn).child(e.clone()));
                    }
                    let sites = absorbers.unwrap_or(0);
                    panel = panel.child(div().rounded_md().p_2().bg(t.raised).child(format!(
                        "{} {} · {} absorbing {}",
                        count(c.atoms.len()),
                        noun_for(c.atoms.len(), "atom"),
                        count(sites),
                        noun_for(sites, "site")
                    )));
                    let elements: std::collections::BTreeSet<_> =
                        c.atoms.iter().map(|a| a.atomic_number).collect();
                    const ABSORBER_TIP: &str = "All sites of the selected element contribute to the average. Larger cells and more sites cost more.";
                    let mut choices = segmented(&t);
                    for (i, z) in elements.into_iter().enumerate() {
                        let label = Element::from_z(z).map_or("?", |e| e.symbol);
                        choices = choices.child(
                            describe(
                                &t,
                                segment(
                                    &t,
                                    ("rmc-element", z as usize),
                                    label,
                                    z == self.rmc.project.draft.absorber,
                                    i == 0,
                                ),
                                ABSORBER_TIP,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    app.rmc.project.draft.absorber = z;
                                    app.rmc.scene = None;
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    panel = panel.child(row("Absorber", choices));
                }
                let mut edges = segmented(&t);
                for (i, edge) in [Edge::K, Edge::L1, Edge::L2, Edge::L3]
                    .into_iter()
                    .enumerate()
                {
                    edges = edges.child(
                        segment(
                            &t,
                            ("rmc-edge", i),
                            edge.label(),
                            edge == self.rmc.project.draft.edge,
                            i == 0,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.rmc.project.draft.edge = edge;
                            cx.notify();
                        })),
                    );
                }
                panel = panel.child(row("Edge", edges));
            } else {
                let auto_moves = self.rmc.project.draft.auto_moves;
                let mut search_modes = div().flex().flex_wrap().gap_1();
                for (i, mode) in engine::search::Mode::ALL.into_iter().enumerate() {
                    search_modes = search_modes.child(
                        chip(&t, ("rmc-search", i), mode.label(), search == mode).on_click(
                            cx.listener(move |app, _, _, cx| {
                                app.rmc.project.draft.search = mode;
                                cx.notify();
                            }),
                        ),
                    );
                }
                panel = panel
                    .child(section_label(&t, "Search method"))
                    .child(search_modes);
                if evolutionary {
                    let seeded = self.rmc.project.draft.enabled_gradient_starts().is_some();
                    let available = self.rmc.project.draft.gradient_available();
                    let mut toggle = segmented(&t);
                    for (id, label, enabled) in
                        [("rmc-seed-off", "Off", false), ("rmc-seed-on", "On", true)]
                    {
                        let disabled = enabled && !available;
                        toggle = toggle.child(
                            segment(&t, id, label, seeded == enabled, !enabled)
                                .description(format!("Use gradients {label}"))
                                .disabled(disabled)
                                .when(disabled, |d| d.opacity(0.45).cursor_default())
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.rmc.project.draft.seed_evolution = enabled;
                                    cx.notify();
                                })),
                        );
                    }
                    panel = panel.child(row("Use gradients", toggle)).child(hint(
                        &t,
                        if !available {
                            "Gradients require unpolarized scattering."
                        } else if seeded {
                            "Checked fits seed the population. Gradients refine each new best structure."
                        } else {
                            "Turn on gradients to fit the starting structures and refine each new best member."
                        },
                    ));
                }
                if let Some(selected) = self.rmc.project.draft.enabled_gradient_starts() {
                    let mut paths = segmented(&t);
                    for (id, label, mode) in [
                        ("rmc-gradient-single", "Single", GradientPaths::Single),
                        (
                            "rmc-gradient-single-double",
                            "Single + double",
                            GradientPaths::SingleAndDouble,
                        ),
                        (
                            "rmc-gradient-important",
                            "Top 95%",
                            GradientPaths::Important,
                        ),
                        ("rmc-gradient-all", "All", GradientPaths::All),
                    ] {
                        paths = paths.child(
                            segment(
                                &t,
                                id,
                                label,
                                self.rmc.project.draft.gradient_paths == mode,
                                mode == GradientPaths::Single,
                            )
                            .description(format!("Gradient paths {label}"))
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    app.rmc.project.draft.gradient_paths = mode;
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    panel = panel.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap_1p5()
                            .px_3()
                            .child("Gradient paths")
                            .child(paths.flex_none()),
                    );
                    let mode = self.rmc.project.draft.gradient_paths;
                    if mode != GradientPaths::Single {
                        let message = if mode == GradientPaths::SingleAndDouble {
                            "Pairs and triangles guide the fit. Triangles add bond angles. The full EXAFS score also includes longer paths within these limits."
                        } else if mode == GradientPaths::Important {
                            "Keep all pairs and longer paths covering 95% of estimated distance sensitivity. The full score uses every path within these limits."
                        } else {
                            "Fit all single and multiple scattering within the limits below. Larger radii and more legs can make each pass much slower."
                        };
                        panel = panel
                            .child(hint(&t, message))
                            .child(self.rmc.fields[4].clone())
                            .child(self.rmc.fields[5].clone());
                        if let Ok(draft) = self.pending_rmc_draft(cx) {
                            panel = panel.child(if draft.options.max_legs == 2 {
                                div().text_color(t.warn).child("Two legs allow only single scattering. Choose at least 3 for multiple scattering.")
                            } else {
                                hint(&t, "R_eff is half the total path length. Three legs allow double scattering. Four also allow triple scattering.")
                            });
                        }
                    } else {
                        panel = panel.child(hint(&t, "Single uses distances in every shell. Choose Single + double for bond angles. Each option checks the full EXAFS score."));
                    }
                    let mut choices = segmented(&t);
                    for starts in [1, 8, 32] {
                        let option = segment(
                            &t,
                            ("rmc-gradient-starts", starts),
                            "",
                            selected == starts,
                            starts == 1,
                        )
                        .name_if_empty(plural(starts, "gradient start"))
                        .w(px(42.))
                        .justify_center()
                        .child(starts.to_string());
                        choices = choices.child(
                            describe(
                                &t,
                                option,
                                "Each start perturbs the same structure independently. The initial displacement scale per coordinate is 0.003 Å for one start and 0.015 Å for several. The spread measures sensitivity to starting positions.",
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.rmc.project.draft.gradient_starts = starts;
                                cx.notify();
                            })),
                        );
                    }
                    panel = panel.child(row("Gradient starts", choices));
                }
                if let Some(selected) = self.rmc.project.draft.enabled_gradient_passes() {
                    let mut choices = segmented(&t);
                    for passes in engine::GRADIENT_PASSES {
                        let off = passes == 0;
                        let option = segment(
                            &t,
                            ("rmc-gradient-passes", passes),
                            "",
                            selected == passes,
                            off,
                        )
                        .name_if_empty(if off {
                            "Structure passes off".to_owned()
                        } else {
                            format!("Up to {passes} structure passes")
                        })
                        .w(px(42.))
                        .justify_center()
                        .child(if off {
                            "Off".to_owned()
                        } else {
                            passes.to_string()
                        });
                        choices = choices.child(
                            describe(
                                &t,
                                option,
                                "Off keeps the initial fit. Each extra pass tries up to 64 proposals from the best fit. Only a lower full score is kept.",
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.rmc.project.draft.gradient_passes = passes;
                                cx.notify();
                            })),
                        );
                    }
                    panel = panel.child(row("Structure passes", choices));
                    panel = panel.child(hint(
                        &t,
                        if selected == 0 {
                            "One quick fit. For higher R, try 4 structure passes and check the final 1 Å in Results → High R."
                        } else {
                            "Gradient fit refines the best start until it meets the target or stops improving. Start RMC separately in Results."
                        },
                    ));
                } else if !evolutionary {
                    panel = panel.child(hint(
                        &t,
                        "To use Gradient fit, choose unpolarized scattering.",
                    ));
                }
                panel = panel
                    .when(evolutionary, |panel| panel.child(hint(&t,
                        "EA combines and mutates structures. Hybrid adds local RMC moves to each child. Both use fixed ΔE₀.")))
                    .child(section_label(&t, "Run budget"))
                    .child(self.rmc.fields[if evolutionary { 35 } else { 8 }].clone())
                    .when(evolutionary, |panel| panel.child(self.rmc.fields[34].clone()).child(self.rmc.fields[36].clone()))
                    .when(search == engine::search::Mode::Hybrid, |panel| panel.child(self.rmc.fields[37].clone()))
                    .child(with_tip(
                        &t,
                        "rmc-workers",
                        format!("{} available · absorbers are distributed first", plural(engine::available_workers(), "CPU")),
                        self.rmc.fields[27].clone(),
                    ))
                    .child(with_tip(&t, "rmc-cache-memory", CACHE_MEMORY_TIP,
                        self.rmc.fields[CACHE_MEMORY_FIELD].clone()))
                    .child(with_tip(&t, "rmc-catalogue-limit",
                        "Auto resolves a total path-count guard from available memory when starting a new run. This is separate from the scattering cache. An explicit count overrides Auto; saved runs retain their captured limit. Increasing capacity does not omit or sample any paths.",
                        self.rmc.fields[38].clone()))
                    .child(hint(&t, format!("New run capacity: {} paths", count(engine::memory::catalogue_limit(
                        self.rmc.project.draft.max_total_paths, engine::memory::available_memory())))))
                    .child(disclosure(&t, "rmc-structural-settings", "Structural tracking", self.rmc.structural_settings, false)
                        .on_click(cx.listener(|app, _, _, cx| { app.rmc.structural_settings = !app.rmc.structural_settings; cx.notify(); })))
                    .when(self.rmc.structural_settings, |panel| panel.child(div().flex().flex_col().gap_2()
                        .child(hint(&t, "Moments cover this distance interval. Choose a shell interval for shell-specific coordination; settings apply to new runs."))
                        .children(self.rmc.fields[29..32].iter().cloned())
                        .when(!evolutionary, |panel| panel.child(self.rmc.fields[32].clone()))
                        .when(evolutionary, |panel| panel.child(hint(&t, "Samples each completed generation; current means the best individual.")))
                        .child(self.rmc.fields[33].clone())))
                    .when(search != engine::search::Mode::Genetic, |panel| panel.child(row("Moves", segmented(&t)
                        .child(describe(&t, segment(&t, "rmc-auto-moves", "Auto", auto_moves, true),
                            "Adjusts the starting move size during the run and cools toward improvements only.")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.rmc.project.draft.auto_moves = true;
                                cx.notify();
                            })))
                        .child(describe(&t, segment(&t, "rmc-fixed-moves", "Fixed", !auto_moves, false),
                            "Keeps the move size and Metropolis tolerance fixed throughout the run.")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.rmc.project.draft.auto_moves = false;
                                cx.notify();
                            }))))))
                    .child(with_tip(
                        &t,
                        "rmc-step-size",
                        if search == engine::search::Mode::Genetic {
                            "Base displacement for genetic mutation. Diversity and stagnation triggers can multiply this size."
                        } else if auto_moves {
                            "Move size at the start of the run. Auto moves adjust it as the run proceeds."
                        } else {
                            "Move size for the whole run."
                        },
                        self.rmc.fields[9].clone(),
                    ))
                    .child(section_label(&t, "R-space objective"));
                for i in 14..19 {
                    panel = panel.child(self.rmc.fields[i].clone());
                }
                if let Ok(draft) = self.pending_rmc_draft(cx)
                    && let Some(warning) =
                        engine::path_coverage_warning(draft.ranges.rmax, draft.options.path_radius)
                {
                    panel = panel.child(div().text_color(t.warn).child(warning));
                }
                panel = panel.child(action(describe(&t, button(&t, "rmc-spectrum-ranges", "Use spectrum ranges", false),
                    "Copies Transform windows and sampling. ReFEFF k coverage expands automatically.")
                    .on_click(cx.listener(|app, _, _, cx| app.use_rmc_spectrum_ranges(cx)))))
                    .child(section_label(&t, "Amplitude and energy"))
                    .child(self.rmc.fields[12].clone())
                    .child(row("ΔE₀", segmented(&t)
                        .child(describe(&t, segment(&t, "rmc-energy-fixed", "Fixed", !refine_energy, true),
                            "S₀² and ΔE₀ stay fixed throughout the search.")
                            .disabled(evolutionary)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.rmc.project.draft.refine_energy = false; cx.notify();
                            })))
                        .child(describe(&t, segment(&t, "rmc-energy-refine", "Refine", refine_energy, false),
                            if evolutionary {
                                "Select RMC to refine ΔE₀. Genetic and hybrid searches require Fixed."
                            } else {
                                "Refine the theoretical shift with S₀² fixed. Adjust the bounds in Advanced settings."
                            })
                            .disabled(evolutionary)
                            .when(evolutionary, |d| d.opacity(0.45).cursor_default())
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.rmc.project.draft.refine_energy = true; cx.notify();
                            })))))
                    .child(self.rmc.fields[13].clone())
                    .when(!refine_energy && !evolutionary, |panel| panel.child(hint(&t,
                        "ΔE₀ stays fixed through every structure pass. Select Refine to update it at each full check."
                    )))
                    .when(refine_energy, |panel| panel.child(hint(&t, format!(
                        "Gradient fit refines ΔE₀ at the start and at each full check. RMC updates it every {} attempts. S₀² stays fixed.",
                        count(self.rmc.project.draft.energy_refinement.interval)
                    ))));
                // Keep keyboard focus across the swap. Distinct action IDs prevent
                // a delayed accessibility click on Cancel from starting a new estimate.
                let calibration_focus = self
                    .rmc
                    .calibration_focus
                    .get_or_insert_with(|| cx.focus_handle());
                if !cfg!(feature = "refeff-runner") {
                    panel = panel.child(readout(
                        "rmc-calibration-disabled",
                        "Estimating or applying calibration requires a desktop build with ReFEFF.",
                    ).text_size(px(12.)));
                } else if self.rmc.diagnostic.is_some() {
                    panel = panel
                        .child(action(
                            button(&t, "rmc-cancel-calibration", "Cancel preview", false)
                                .track_focus(calibration_focus)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.rmc.diagnostic_generation += 1;
                                    app.rmc.diagnostic = None;
                                    app.rmc.refining = false;
                                    cx.notify();
                                })),
                        ))
                        .child(hint(&t, "Estimating from the starting structure…"));
                } else {
                    let [lo, hi] = self.rmc.project.draft.calibration_range;
                    let enabled = !self.rmc.loading && self.rmc.control.is_none();
                    panel = panel
                        .child(action(
                            button(&t, "rmc-calibrate", "Estimate calibration…", false)
                                .disabled(!enabled)
                                .when(enabled, |button| button.track_focus(calibration_focus))
                                .on_click(
                                    cx.listener(|app, _, _, cx| app.estimate_rmc_calibration(cx)),
                                ),
                        ))
                        .child(
                            readout(
                                "rmc-scan-bounds",
                                format!("ΔE₀ scan {lo:+} to {hi:+} eV · Edit in Advanced settings"),
                            )
                            .text_size(px(11.5))
                            .text_color(t.text_muted),
                        );
                }
                if let Some(preview) = &self.rmc.project.calibration {
                    let best = &preview.result.best;
                    let version = preview.refeff_version().unwrap_or("version unrecorded");
                    panel = panel.child(readout("rmc-saved-estimate", format!(
                        "Estimate · ReFEFF {version}\nS₀² {:.3} · ΔE₀ {:+.2} eV · residual {:.5}",
                        best.s02, best.delta_e0, best.score
                    )).text_size(px(12.)));
                    if let Some(warning) = engine::diagnostics::bound_warning(preview) {
                        panel = panel.child(
                            readout("rmc-estimate-limit", warning)
                                .text_size(px(11.5))
                                .text_color(t.warn),
                        );
                    }
                    if preview.needs_refresh() {
                        if cfg!(feature = "refeff-runner") {
                            panel = panel.child(readout(
                                "rmc-estimate-refresh",
                                "Read only. Estimate again with this version of ReFEFF to use a new calibration.",
                            ).text_size(px(11.5)).text_color(t.text_muted));
                        }
                    } else {
                        let apply = describe(
                            &t,
                            button(&t, "rmc-use-calibration", "Use calibration", false),
                            "Fixed-structure estimate. Validate with a suitable reference before using it.",
                        );
                        panel = panel.child(
                            apply
                                .disabled(
                                    self.rmc.loading
                                        || self.rmc.control.is_some()
                                        || self.rmc.diagnostic.is_some(),
                                )
                                .on_click(
                                    cx.listener(|app, _, _, cx| app.apply_rmc_calibration(cx)),
                                ),
                        );
                    }
                }
            }
            panel = panel.child(
                disclosure(
                    &t,
                    "rmc-advanced",
                    "Advanced settings",
                    self.rmc.advanced,
                    false,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    app.rmc.advanced = !app.rmc.advanced;
                    cx.notify();
                })),
            );
            if self.rmc.advanced {
                if is_cell {
                    panel = panel
                        .child(section_label(&t, "Exact scattering"))
                        .child(with_tip(
                            &t,
                            "rmc-scattering",
                            "Path radius limits R_eff, half the closed path length. Two legs allow only single scattering. These limits apply to every full calculation and bound all gradient modes.",
                            div().flex().flex_col().gap_3().children(self.rmc.fields[3..6].iter().cloned()),
                        ))
                        .child(section_label(&t, "Physical bounds"))
                        .child(with_tip(
                            &t,
                            "rmc-bounds",
                            "Displacement is measured from the starting positions. Minimum distance rejects atomic overlaps.",
                            div().flex().flex_col().gap_3().children(self.rmc.fields[6..8].iter().cloned()),
                        ))
                        .child(with_tip(
                            &t,
                            "rmc-atom-indices",
                            "Indices start at 0. Atom 0 is fixed by default to anchor the structure.",
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child("Absorbing atom indices (blank = all)")
                                .child(self.rmc.texts[0].clone())
                                .child("Fixed atom indices")
                                .child(self.rmc.texts[1].clone()),
                        ));
                } else {
                    panel = panel
                        .child(with_tip(
                            &t,
                            "rmc-tolerance",
                            "Tolerance controls acceptance of worse moves; zero accepts improvements only. It is numerical, not a physical temperature.",
                            self.rmc.fields[10].clone(),
                        ))
                        .child(self.rmc.fields[11].clone())
                        .child(with_tip(
                            &t,
                            "rmc-pair-distances",
                            "Optional: Cu-O=1.5, Cu-Cu=2.0. Choose physically justified bounds for your material.",
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child("Pair minimum distances (Å)")
                                .child(self.rmc.texts[2].clone()),
                        ))
                        .child(section_label(&t, "Parallel calculation"))
                        .child(
                            describe(
                                &t,
                                chip(
                                    &t,
                                    "rmc-parallel-paths",
                                    "Parallel paths",
                                    self.rmc.project.draft.parallel_paths,
                                )
                                .role(accesskit::Role::CheckBox),
                                "Use spare CPU workers for paths within an absorber.",
                            )
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.rmc.project.draft.parallel_paths =
                                    !app.rmc.project.draft.parallel_paths;
                                cx.notify();
                            })),
                        );
                    if refine_energy {
                        panel = panel.child(section_label(&t, "Energy refinement"));
                        for i in 24..27 {
                            panel = panel.child(self.rmc.fields[i].clone());
                        }
                    }
                    panel = panel.child(section_label(&t, "Calibration search"));
                    for i in 19..24 {
                        panel = panel.child(self.rmc.fields[i].clone());
                    }
                }
            }
            let scene = self.rmc_structure_panel(false, cx);
            return out.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .child(
                        div()
                            .w(px(340.))
                            .flex_none()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .border_r_1()
                            .border_color(t.border)
                            .child(panel),
                    )
                    .child(scene),
            );
        }
        out.child(self.rmc_results(cx))
    }
}

impl StudioApp {
    /// Keep the next action above the workspace, like ordinary path fitting.
    /// Validation still reads pending controls before preparation or submission.
    fn rmc_workflow_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        let step = self.stage_view.fit_step;
        let paths = self.rmc.project.draft.gradient_paths;
        let gradient_starts = self.rmc.project.draft.enabled_gradient_starts();
        let gradient_fit = gradient_starts.zip(self.rmc.project.draft.enabled_gradient_passes());
        let run = match (self.rmc.project.draft.search, gradient_starts) {
            (engine::search::Mode::Rmc, _) | (_, None) => RunAction::Optimize,
            (_, Some(starts)) => RunAction::SeedEvolution { paths, starts },
        };
        let seeded = matches!(run, RunAction::SeedEvolution { .. });
        let (action, blocker) = match step {
            FitStep::Structure => (
                "Use structure →",
                if self.structure.fetch_running {
                    Some("Loading structure…".into())
                } else if self.structure.summary.is_none() {
                    Some("Choose a structure".into())
                } else {
                    None
                },
            ),
            FitStep::Calculate => (
                "Next: fit settings →",
                if self.rmc.builder_busy {
                    Some("Updating supercell preview…".into())
                } else if let Some(error) = &self.rmc.builder_error {
                    Some(error.clone())
                } else if self.rmc.project.configuration.is_none() {
                    Some("Choose a structure and build its supercell".into())
                } else {
                    None
                },
            ),
            FitStep::Model if self.rmc.setup_step().0 == FitStep::Calculate => {
                ("Review supercell →", None)
            }
            FitStep::Model => (
                match self.rmc.project.draft.search {
                    engine::search::Mode::Rmc => "Run RMC →",
                    engine::search::Mode::Genetic if seeded => "Run EA with gradients →",
                    engine::search::Mode::Hybrid if seeded => "Run hybrid with gradients →",
                    engine::search::Mode::Genetic => "Run genetic search →",
                    engine::search::Mode::Hybrid => "Run hybrid search →",
                },
                self.rmc_form_blocker(cx),
            ),
            _ => ("Edit settings →", None),
        };
        let enabled = blocker.is_none();
        let check_cell = step == FitStep::Model && self.rmc.setup_step().0 == FitStep::Calculate;
        let show_preview = step == FitStep::Model && !check_cell && !seeded;
        div()
            .flex_none()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w(px(140.))
                    .text_size(px(11.5))
                    .text_color(t.warn)
                    .when_some(blocker, |d, reason| d.child(reason)),
            )
            .when(show_preview, |d| {
                d.child(
                    button(&t, "rmc-prepare", "Preview initial fit", false)
                        .disabled(!enabled)
                        .when(!enabled, |d| d.opacity(0.45).cursor_default())
                        .on_click(
                            cx.listener(|app, _, window, cx| app.begin_rmc(RunStart::New(RunAction::Preview), window, cx)),
                        ),
                )
            })
            .when_some(gradient_fit.filter(|_| show_preview), |d, (starts, passes)| {
                let mut label = if starts == 1 {
                    "Gradient fit".to_owned()
                } else {
                    format!("Gradient fit · {starts} starts")
                };
                if passes > 0 {
                    label.push_str(&format!(" · up to {passes} passes"));
                }
                d.child(
                    describe(
                        &t,
                        button(&t, "rmc-gradient", label, false),
                        "Try bounded coordinate changes from each start using the selected gradient paths. Keep the best structure only if its full ReFEFF score improves on the original. Start RMC separately in Results.",
                    )
                    .disabled(!enabled)
                    .when(!enabled, |d| d.opacity(0.45).cursor_default())
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.begin_rmc(RunStart::New(RunAction::Gradient { paths, starts, passes }), window, cx)
                    })),
                )
            })
            .child(
                button(&t, "rmc-workflow-action", action, enabled)
                    .min_w(px(154.))
                    .justify_center()
                    .disabled(!enabled)
                    .when(!enabled, |d| d.opacity(0.45).cursor_default())
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if !enabled {
                            return;
                        }
                        match step {
                            FitStep::Structure => app.use_rmc_structure(cx),
                            FitStep::Model if check_cell => {
                                app.stage_view.fit_step = FitStep::Calculate;
                                app.rmc.scene = None;
                                cx.notify();
                            }
                            FitStep::Model => app.begin_rmc(RunStart::New(run), window, cx),
                            _ => {
                                app.initialize_rmc_ranges(cx);
                                app.stage_view.fit_step = FitStep::Model;
                                app.rmc.scene = None;
                                app.rmc.advanced = false;
                                cx.notify();
                            }
                        }
                    })),
            )
    }

    /// Read uncommitted controls for both inline feedback and submission.
    fn pending_rmc_draft(&self, cx: &Context<Self>) -> Result<engine::Draft, String> {
        let mut draft = self.rmc.project.draft.clone();
        for (index, field) in self.rmc.fields.iter().enumerate() {
            let value = field
                .read(cx)
                .pending_value(cx)
                .map_err(|_| format!("{}: enter a valid number.", FIELD_LABELS[index]))?;
            if index == 27 {
                draft.workers = value.map(|v| v as usize);
                continue;
            }
            if index == CACHE_MEMORY_FIELD {
                draft.cache_mib = value.map(|v| v as usize);
                continue;
            }
            if index == 38 {
                draft.max_total_paths = value.map(|v| v as usize);
                continue;
            }
            let value = value
                .ok_or_else(|| format!("{} requires an explicit value.", FIELD_LABELS[index]))?;
            set_draft_field(&mut draft, index, value);
        }
        if self.rmc.texts.len() == 3 {
            draft.absorber_atoms = self.rmc.texts[0].read(cx).text().into();
            draft.fixed_atoms = self.rmc.texts[1].read(cx).text().into();
            draft.constraints.pairs = engine::pair_distances(self.rmc.texts[2].read(cx).text())?;
        }
        Ok(draft)
    }
    fn rmc_form_blocker(&self, cx: &Context<Self>) -> Option<String> {
        (|| -> Result<(), String> {
            if self.rmc.loading {
                return Err("Opening checkpoint…".into());
            }
            if self.rmc.diagnostic.is_some() {
                return Err("Finish or cancel the calibration preview first.".into());
            }
            if self.rmc.control.is_some() {
                return Err("Stop and save the active run before starting a new one.".into());
            }
            if self.fit_running || self.feff_running || self.batch_running {
                return Err("Wait for the active calculation to finish.".into());
            }
            if self.load_running || self.stale_plots.is_some() {
                return Err("Finish spectrum processing in Process › Background first.".into());
            }
            if !cfg!(feature = "refeff-runner") {
                return Err("This desktop build needs the ReFEFF backend.".into());
            }
            if self.rmc.builder_busy {
                return Err("Updating the supercell preview…".into());
            }
            if let Some(e) = &self.rmc.builder_error {
                return Err(e.clone());
            }
            let spectrum = self
                .spectrum
                .as_ref()
                .ok_or("Select a spectrum in the Groups panel.")?;
            let configuration = self
                .rmc
                .project
                .configuration
                .as_ref()
                .ok_or("Choose a structure and build its supercell first.")?;
            let draft = self.pending_rmc_draft(cx)?;
            draft.validate_form(spectrum, configuration)
        })()
        .err()
    }
    fn commit_rmc_fields(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let draft = self.pending_rmc_draft(cx)?;
        if draft.repeats != self.rmc.project.draft.repeats {
            return Err("Wait for the supercell preview to finish updating.".into());
        }
        self.rmc.project.draft = draft;
        Ok(())
    }
    fn ensure_rmc_fields(&mut self, cx: &mut Context<Self>) {
        if !self.rmc.fields.is_empty() {
            return;
        }
        let d = &self.rmc.project.draft;
        let specs = [
            ("Repeat a", d.repeats[0] as f64),
            ("Repeat b", d.repeats[1] as f64),
            ("Repeat c", d.repeats[2] as f64),
            ("Cluster radius (Å)", d.options.cluster_radius),
            ("Path radius R_eff (Å)", d.options.path_radius),
            ("Maximum path legs", d.options.max_legs as f64),
            ("Maximum displacement (Å)", d.max_displacement),
            ("Minimum distance (Å)", d.min_distance),
            ("Attempt budget", d.steps as f64),
            ("Starting move size (Å)", d.step_size),
            ("Metropolis tolerance", d.temperature),
            ("Random seed", d.seed as f64),
            ("S₀²", d.s02),
            ("Fit ΔE₀ (eV)", d.delta_e0),
            ("k min (Å⁻¹)", d.ranges.kmin),
            ("k max (Å⁻¹)", d.ranges.kmax),
            ("R min (Å)", d.ranges.rmin),
            ("R max (Å)", d.ranges.rmax),
            ("k weight", d.ranges.kweight),
            ("ΔE₀ from (eV)", d.calibration_range[0]),
            ("ΔE₀ to (eV)", d.calibration_range[1]),
            ("ΔE₀ grid step (eV)", d.calibration_step),
            ("S₀² minimum", d.calibration_amplitude[0]),
            ("S₀² maximum", d.calibration_amplitude[1]),
            ("ΔE₀ minimum (eV)", d.energy_refinement.bounds[0]),
            ("ΔE₀ maximum (eV)", d.energy_refinement.bounds[1]),
            (
                "RMC interval (attempts)",
                d.energy_refinement.interval as f64,
            ),
            (
                "CPU workers",
                d.workers.unwrap_or_else(engine::available_workers) as f64,
            ),
            ("Cache memory (MiB)", d.cache_mib.unwrap_or(256) as f64),
            ("Distance min (Å)", d.structural.range[0]),
            ("Distance max (Å)", d.structural.range[1]),
            ("Distance bins", d.structural.bins as f64),
            ("Sample every N attempts", d.structural.stride as f64),
            ("Retain samples", d.structural.capacity as f64),
            ("Population", d.evolution.population as f64),
            ("Generation budget", d.evolution.generations as f64),
            ("Elite survivors", d.evolution.elite as f64),
            ("Moves per child", d.evolution.local_steps as f64),
            (
                "Catalogue path limit",
                d.max_total_paths.unwrap_or(1_000_000) as f64,
            ),
        ];
        for (index, (label, value)) in specs.into_iter().enumerate() {
            let kind = if matches!(index, 27 | CACHE_MEMORY_FIELD | 31..=38) {
                FieldKind::Integer { min: Some(1) }
            } else if matches!(index, 0..=2 | 5 | 8 | 11 | 18 | 26) {
                FieldKind::Integer { min: Some(0) }
            } else {
                FieldKind::Float
            };
            let step = match index {
                8 => 1_000.,
                9 => 0.01,
                10 => 0.0001,
                12 => 0.01,
                19..=21 | 24..=25 => 0.5,
                26 => 50.,
                CACHE_MEMORY_FIELD => 64.,
                38 => 1_000_000.,
                22..=23 => 0.05,
                3 | 4 | 6 | 7 | 13..=17 => 0.1,
                _ => 1.,
            };
            let field = cx.new(|cx| {
                let placeholder = if index == 27 {
                    format!("auto ({})", engine::available_workers())
                } else if matches!(index, CACHE_MEMORY_FIELD | 38) {
                    "auto (available memory)".into()
                } else {
                    "required".into()
                };
                let value = if index == 27 {
                    d.workers.map(|v| v as f64)
                } else if index == CACHE_MEMORY_FIELD {
                    d.cache_mib.map(|v| v as f64)
                } else if index == 38 {
                    d.max_total_paths.map(|v| v as f64)
                } else {
                    Some(value)
                };
                NumericField::new(label, placeholder, value, kind, self.theme, cx).with_step(step)
            });
            cx.subscribe(&field, |_, _, _: &FieldPreview, cx| cx.notify())
                .detach();
            if index <= 2 {
                cx.subscribe(&field, |app, _, _: &FieldPreview, cx| {
                    app.build_rmc_supercell(cx)
                })
                .detach();
            }
            cx.subscribe(&field, move |app, _, event, cx| {
                if let FieldEvent::Changed(value) = event {
                    if index == 27 {
                        app.rmc.project.draft.workers = value.map(|v| v as usize);
                        cx.notify();
                        return;
                    }
                    if index == CACHE_MEMORY_FIELD {
                        app.rmc.project.draft.cache_mib = value.map(|v| v as usize);
                        cx.notify();
                        return;
                    }
                    if index == 38 {
                        app.rmc.project.draft.max_total_paths = value.map(|v| v as usize);
                        cx.notify();
                        return;
                    }
                    let Some(v) = value else {
                        if index <= 2 {
                            app.build_rmc_supercell(cx);
                        }
                        app.rmc.error = Some("RMC settings require explicit values.".into());
                        cx.notify();
                        return;
                    };
                    set_draft_field(&mut app.rmc.project.draft, index, *v);
                    if index <= 2 {
                        app.build_rmc_supercell(cx);
                    }
                    // Committing fields emits deferred change events. Do not let
                    // those erase a calibration/run error raised by the action
                    // that committed them.
                    if app.rmc.error.as_deref() == Some("RMC settings require explicit values.") {
                        app.rmc.error = None;
                    }
                    app.rmc.scene = None;
                    cx.notify();
                } else if index <= 2 && matches!(event, FieldEvent::Invalid(_)) {
                    // The rejected text stays visible. Invalidate any pending
                    // preview until the repeat count is corrected or restored.
                    app.build_rmc_supercell(cx);
                }
            })
            .detach();
            self.rmc.fields.push(field);
        }
        let d = &self.rmc.project.draft;
        let pairs = d
            .constraints
            .pairs
            .iter()
            .map(|p| {
                format!(
                    "{}-{}={}",
                    Element::from_z(p.elements[0]).map_or("?", |e| e.symbol),
                    Element::from_z(p.elements[1]).map_or("?", |e| e.symbol),
                    p.minimum
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        for (index, (placeholder, value)) in [
            ("all atoms of selected element", d.absorber_atoms.clone()),
            ("0", d.fixed_atoms.clone()),
            ("Cu-O=1.5, Cu-Cu=2.0", pairs),
        ]
        .into_iter()
        .enumerate()
        {
            let field = cx.new(|cx| TextInput::new(placeholder, value, self.theme, cx));
            cx.subscribe(&field, move |app, _, event, cx| {
                if matches!(event, InputEvent::Edited(_)) {
                    cx.notify();
                }
                if let InputEvent::Edited(value) = event
                    && index == 0
                {
                    app.rmc.project.draft.absorber_atoms = value.to_string();
                    app.rmc.scene = None;
                    cx.notify();
                }
                if let InputEvent::Committed(value) = event {
                    match index {
                        0 => app.rmc.project.draft.absorber_atoms = value.to_string(),
                        1 => app.rmc.project.draft.fixed_atoms = value.to_string(),
                        _ => match engine::pair_distances(value) {
                            Ok(pairs) => app.rmc.project.draft.constraints.pairs = pairs,
                            Err(e) => {
                                app.rmc.error = Some(e);
                                cx.notify();
                                return;
                            }
                        },
                    }
                    app.rmc.scene = None;
                    app.rmc.error = None;
                    cx.notify();
                }
            })
            .detach();
            self.rmc.texts.push(field);
        }
    }
    pub(crate) fn restore_rmc_plots(&mut self, cx: &mut Context<Self>) {
        self.rmc.gradient_view = None;
        self.rmc.structural_key = None;
        self.rmc.structural_source = None;
        self.rmc.plotted_best = None;
        self.rmc.refinement_plots.clear();
        self.rebuild_rmc_plots(cx);
    }
    pub(crate) fn restyle_rmc(&mut self, cx: &mut Context<Self>) {
        for field in self.rmc.fields.iter().chain(self.rmc.continuation.iter()) {
            field.update(cx, |f, cx| f.set_theme(self.theme, cx));
        }
        if let Some(shell) = self.rmc.shell.as_mut() {
            shell.restyle(self.theme, cx);
        }
        for field in &self.rmc.texts {
            field.update(cx, |f, cx| f.set_theme(self.theme, cx));
        }
        self.restore_rmc_plots(cx);
    }
    fn rebuild_rmc_plots(&mut self, cx: &mut Context<Self>) {
        let (Some(progress), Some(request)) = (&self.rmc.live, &self.rmc.request) else {
            return;
        };
        let key = (
            progress.best.evaluation.score.to_bits(),
            only_initial_fit(progress),
        );
        let refresh_curves = self.rmc.plots.len() != 5 || self.rmc.plotted_best != Some(key);
        match result_plots(
            progress,
            request,
            self.theme,
            refresh_curves,
            !self.rmc.hide_initial_curve,
            self.rmc.full_history,
            self.rmc.fit_plot_view == HIGH_R,
        ) {
            Ok(plots) => {
                if refresh_curves {
                    self.rmc.range_residual = plots.residual;
                    self.rmc.movement_warning = engine::displacement_limit_summary(
                        request,
                        &progress.best.structures[0].configuration,
                    );
                }
                for (i, plot) in plots.items {
                    if let Some(entity) = self.rmc.plots.get(i) {
                        entity.update(cx, |view, cx| view.set_plot_keep_view(plot, cx));
                    } else {
                        self.rmc
                            .plots
                            .push(plot_builder(plot).interactive().build(cx));
                    }
                }
                self.rmc.plotted_best = Some(key);
            }
            Err(e) => {
                self.rmc.range_residual = None;
                self.rmc.movement_warning = None;
                self.rmc.error = Some(e);
            }
        }
        if refresh_curves {
            self.rmc.scene = None;
        }
    }
    fn rmc_results(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        if matches!(self.rmc.phase, RunPhase::Gradient { .. }) {
            return self.rmc_gradient_view(cx);
        }
        let saved = self
            .rmc
            .project
            .saved
            .as_deref()
            .filter(|_| self.rmc.control.is_none());
        let other_version = saved
            .and_then(engine::SavedRun::incompatible_refeff)
            .map(str::to_owned);
        let showing_saved = saved.is_some();
        let gradient_only = saved.is_some_and(engine::SavedRun::gradient_only);
        let can_calculate = cfg!(feature = "refeff-runner");
        let can_resume = showing_saved && can_calculate && other_version.is_none();
        if showing_saved && can_calculate {
            // A checkpoint can open directly in Results without a structure or Fit settings.
            self.ensure_rmc_fields(cx);
        }
        let mut out = div().flex_1().min_h_0().min_w_0().flex().flex_col();
        let Some(p) = &self.rmc.live else {
            let (heading, text) = match self.rmc.phase {
                RunPhase::Restoring => (
                    "Checking the saved fit",
                    "Rebuilding the calculator from the original inputs. The saved checkpoint remains available.",
                ),
                RunPhase::Stopping => (
                    "Cancelling preparation…",
                    "Waiting for the active calculation to stop.",
                ),
                RunPhase::Seeding { .. } => (
                    "Preparing the initial population",
                    "Checking gradient fits with the full ReFEFF score, then filling any remaining places. Generations start automatically once the population is saved.",
                ),
                RunPhase::Previewing => (
                    "Calculating the initial fit",
                    "The curves will appear here. Optimization waits for you to start it.",
                ),
                _ => (
                    "Calculating the initial fit",
                    "Optimization starts automatically once the initial fit is saved.",
                ),
            };
            return out
                .justify_center()
                .items_center()
                .gap_3()
                .p_4()
                .child(readout("rmc-preparation-title", heading).text_size(px(18.)))
                .child(
                    readout("rmc-preparation-help", text)
                        .text_size(px(11.5))
                        .text_color(t.text_muted),
                )
                .when_some(self.rmc.request.as_ref(), |d, request| {
                    d.child(hint(
                        &t,
                        format!(
                            "{} · {} atoms · {}",
                            request.source.label,
                            count(request.problem.structures[0].configuration.atoms.len()),
                            plural(request.workers, "worker")
                        ),
                    ))
                });
        };
        // The worker saves the new checkpoint before its first live update.
        // Until then the previous fit belongs only to recovery. A paused or
        // running continuation still carries its initialization record.
        let gradient = self.rmc.project.saved.as_deref().and_then(|run| {
            let report = run.gradient_report()?;
            let summary = match (&run.request.evolution, &report.ensemble) {
                (Some(settings), Some(batch)) if self.rmc.plot_tab != 3 => {
                    let starts = batch.statistics.accepted.min(settings.population);
                    let mut line = format!(
                        "{} · {} · {} of {} members from gradient fits",
                        run.request.mode().label(),
                        engine::gradient_path_summary(report, &run.request),
                        starts,
                        settings.population,
                    );
                    if let Some(start) = batch.statistics.score.as_ref().map(|s| s.min) {
                        line.push_str(&format!(" · best gradient start {start:.7}"));
                        if p.completed > 0
                            && p.best.evaluation.score < start
                            && let Some(drop) = objective_reduction(start, p.best.evaluation.score)
                        {
                            line.push_str(&format!(" · best objective {drop:.2}% lower"));
                        }
                    }
                    line
                }
                _ => engine::gradient_summary(report, &run.request),
            };
            Some((summary, engine::gradient_spread(report)))
        });
        let initial_only = only_initial_fit(p);
        let export_disabled = !self.rmc.can_export();
        let refine_disabled = !self.rmc.refining
            && (!can_calculate
                || export_disabled
                || other_version.is_some()
                || self.rmc.diagnostic.is_some());
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2();
        for (i, label) in [
            (0, "Fit plots"),
            (7, "Gradient progress"),
            (1, "Structure"),
            (6, "Shell and angles"),
            (5, "Structural evolution"),
            (2, "Convergence"),
            (3, "Run details"),
            (4, "Refinement"),
        ] {
            if i != self.rmc.plot_tab
                && ((i == 2 && p.completed == 0)
                    || (i == 7 && !gradient_only)
                    || (i == 4 && !self.rmc.refining && self.rmc.project.refinement.is_none())
                    || (i == 5 && p.structural.is_none() && p.structural_error.is_none()))
            {
                continue;
            }
            actions = actions.child(
                chip(&t, ("rmc-result-tab", i), label, self.rmc.plot_tab == i).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.rmc.plot_tab = i;
                        cx.notify();
                    }),
                ),
            );
        }
        actions = actions
            .child(div().flex_1())
            .child(
                button(
                    &t,
                    "rmc-refine-best",
                    if self.rmc.refining {
                        "Cancel refinement"
                    } else {
                        "Refine best…"
                    },
                    false,
                )
                .disabled(refine_disabled)
                .when(refine_disabled, |d| d.opacity(0.45).cursor_default())
                .on_click(cx.listener(move |app, _, _, cx| {
                    if refine_disabled {
                        return;
                    }
                    if app.rmc.refining {
                        app.rmc.diagnostic_generation += 1;
                        app.rmc.diagnostic = None;
                        app.rmc.refining = false;
                    } else {
                        app.refine_rmc_best(cx);
                    }
                    cx.notify();
                })),
            )
            .child(
                button(&t, "rmc-export", "Export result…", false)
                    .disabled(export_disabled)
                    .when(export_disabled, |d| d.opacity(0.45).cursor_default())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !export_disabled {
                            app.export_rmc(cx)
                        }
                    })),
            );
        out = out.child(actions);
        if showing_saved && !can_calculate {
            out = out.child(readout(
                "rmc-no-backend",
                "You can inspect and export this fit. To resume or refine it, open it in the original desktop build with ReFEFF enabled.",
            ).px_3().py_2().text_size(px(12.)));
        } else if let Some(version) = other_version {
            let cache = self.rmc.cache_limit(cx);
            let disabled = self.rmc.loading || self.rmc.diagnostic.is_some() || cache.is_err();
            let release = if version == "0.4.0" {
                " The signed rexafs 0.2.17 release used this engine."
            } else {
                ""
            };
            out = out.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .bg(t.raised)
                    .child(
                        readout(
                            "rmc-previous-engine",
                            format!("This fit used ReFEFF {version}. Resume or refine in the original app.{release} A new preview replaces this result using the saved inputs. Export first to keep a copy."),
                        )
                        .text_size(px(12.))
                        .flex_1()
                        .min_w(px(240.)),
                    )
                    .child(div().w(px(300.)).flex_none().child(with_tip(
                        &t,
                        "rmc-preview-cache",
                        CACHE_MEMORY_TIP,
                        self.rmc.fields[CACHE_MEMORY_FIELD].clone(),
                    )))
                    .child(
                        button(&t, "rmc-preview-saved", "Preview new fit", false)
                            .disabled(disabled)
                            .when(disabled, |d| d.opacity(0.45).cursor_default())
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if !disabled {
                                    app.begin_rmc(RunStart::PreviewSavedInputs, window, cx);
                                }
                            })),
                    ),
            );
            if let Err(ResumeIssue::Limit(message)) = cache {
                out = out.child(
                    readout("rmc-preview-limit", message)
                        .px_3()
                        .text_color(t.warn),
                );
            }
        }
        if self.rmc.plot_tab == 7 {
            return out.child(self.rmc_gradient_view(cx));
        }
        if self.rmc.plot_tab == 6 {
            return out.child(self.rmc_shell_view(cx));
        }
        if self.rmc.plot_tab == 5 {
            return out.child(self.rmc_structural_view(cx));
        }
        if self.rmc.plot_tab == 4 {
            return out.child(self.rmc_refinement_view(cx));
        }
        if let Some(request) = &self.rmc.request {
            if let Ok(shifts) = p.best.energy_shifts(&request.problem) {
                let shift = shifts[0];
                let bounded = request
                    .settings
                    .energy_refinement
                    .as_ref()
                    .is_some_and(|policy| policy.bounds.contains(&shift));
                let calibration = format!(
                    "{} ΔE₀ {shift:+.2} eV · S₀² {:.3} fixed{}",
                    if initial_only { "Initial" } else { "Best" },
                    request.problem.datasets[0].exafs.s02,
                    if bounded {
                        " · energy bound reached"
                    } else {
                        ""
                    }
                );
                out = out.child(
                    readout("rmc-calibration-result", calibration)
                        .px_3()
                        .py_1()
                        .text_size(px(12.))
                        .text_color(if bounded { t.warn } else { t.text_muted }),
                );
            }
        }
        let evolutionary = self
            .rmc
            .request
            .as_ref()
            .is_some_and(|r| r.evolution.is_some());
        let unit = if evolutionary {
            "generations"
        } else {
            "attempts"
        };
        let initial = p.initial.evaluation.score;
        let best = p.best.evaluation.score;
        let improvement = objective_reduction(initial, best)
            .map_or_else(|| "—".into(), |drop| format!("{drop:.2}%"));
        if can_resume {
            let complete = p.completed >= p.limit;
            let mut resume = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .bg(t.raised)
                .child(
                    readout(
                        "rmc-saved-state",
                        if gradient_only {
                            "Gradient fit complete · RMC is optional".to_owned()
                        } else {
                            format!(
                                "{} · {} completed {unit}",
                                self.rmc.phase.label(),
                                count(p.completed)
                            )
                        },
                    )
                    .flex_1()
                    .min_w(px(155.)),
                );
            if complete {
                let field = self.rmc.continuation.get_or_insert_with(|| {
                    let field = cx.new(|cx| {
                        NumericField::new(
                            if evolutionary {
                                "Additional generations"
                            } else {
                                "Additional attempts"
                            },
                            "required",
                            Some(if evolutionary { 50. } else { 10_000. }),
                            FieldKind::Integer { min: Some(0) },
                            t,
                            cx,
                        )
                        .with_step(if evolutionary { 1. } else { 1_000. })
                    });
                    cx.subscribe(&field, |_, _, _: &FieldPreview, cx| cx.notify())
                        .detach();
                    cx.subscribe(&field, |_, _, _: &FieldEvent, cx| cx.notify())
                        .detach();
                    field
                });
                resume = resume.child(div().w(px(320.)).flex_none().child(field.clone()));
            }
            resume = resume.child(div().w(px(300.)).flex_none().child(with_tip(
                &t,
                "rmc-resume-cache",
                CACHE_MEMORY_TIP,
                self.rmc.fields[CACHE_MEMORY_FIELD].clone(),
            )));
            let limits = self.rmc.resume_limits(p, cx);
            let disabled = self.rmc.loading || self.rmc.diagnostic.is_some() || limits.is_err();
            resume = resume.child(
                button(
                    &t,
                    "rmc-resume-saved",
                    if complete {
                        "Continue optimization →"
                    } else if gradient_only {
                        "Start RMC →"
                    } else if p.completed == 0 {
                        "Start optimization →"
                    } else {
                        "Resume saved run →"
                    },
                    true,
                )
                .disabled(disabled)
                .when(disabled, |d| d.opacity(0.45).cursor_default())
                .on_click(cx.listener(|app, _, window, cx| app.resume_rmc(window, cx))),
            );
            if let Err(ResumeIssue::Limit(message)) = limits {
                resume = resume.child(
                    readout("rmc-resume-limit", message)
                        .w_full()
                        .text_color(t.warn),
                );
            }
            out = out.child(resume);
        }
        if let Some((summary, spread)) = gradient {
            out = out.child(
                readout("rmc-gradient-result", summary)
                    .px_3()
                    .py_1()
                    .whitespace_normal()
                    .text_size(px(12.)),
            );
            if let Some(spread) = spread {
                out = out.child(
                    readout("rmc-gradient-spread", spread)
                        .px_3()
                        .whitespace_normal()
                        .text_size(px(11.5))
                        .text_color(t.text_muted),
                );
            }
        }
        let trend = if evolutionary {
            "Inspect population trend"
        } else {
            trend_label(&p.trend.status)
        };
        let cards = div().flex().gap_2().px_3().py_2();
        if initial_only && let Some(request) = &self.rmc.request {
            let sites = request.absorbers();
            out = out.child(
                cards
                    .child(metric(
                        &t,
                        "Initial objective",
                        format!("{initial:.7}"),
                        "Lower scores indicate a closer fit".into(),
                    ))
                    .child(metric(
                        &t,
                        "Absorbing sites",
                        count(sites.len()),
                        format!(
                            "{} atoms in the model",
                            count(request.problem.structures[0].configuration.atoms.len())
                        ),
                    ))
                    .child(metric(
                        &t,
                        "Preparation time",
                        format!("{:.1} s", p.setup_seconds),
                        plural(request.workers, "CPU worker"),
                    )),
            );
        } else {
            out = out.child(
                cards
                    .child(metric(
                        &t,
                        "Best objective ↓",
                        format!("{best:.7}"),
                        format!("Initial {initial:.7}"),
                    ))
                    .child(metric(
                        &t,
                        "Reduction from initial",
                        improvement,
                        "Not a goodness-of-fit percentage".into(),
                    ))
                    .child(if gradient_only {
                        if let Some(r) = self.rmc.range_residual {
                            residual_metric(&t, "Fit range residual", r.rmin, r.rmax, r.full)
                        } else {
                            metric(
                                &t,
                                "Gradient fit",
                                "Complete".into(),
                                "See Gradient progress".into(),
                            )
                        }
                    } else {
                        metric(
                            &t,
                            "Convergence",
                            trend.into(),
                            if evolutionary {
                                "Generations do not use the RMC plateau diagnostic".into()
                            } else {
                                match p.trend.status {
                                    ResidualTrendStatus::InsufficientHistory => format!(
                                        "Need at least {} attempts",
                                        count(p.trend.settings.minimum_attempts)
                                    ),
                                    ResidualTrendStatus::StillChanging => {
                                        "Continue and monitor the trend".into()
                                    }
                                    ResidualTrendStatus::ResidualPlateau => {
                                        "Numerical plateau; inspect the fit".into()
                                    }
                                }
                            },
                        )
                    }),
            );
        }
        if let Some(request) = &self.rmc.request {
            let data = &request.problem.datasets[0];
            if let rexafs::rmc::Objective::R(transform) = &data.objective {
                let ranges = format!(
                    "{} · R {:.2}–{:.2} Å · k {:.2}–{:.2} Å⁻¹ · k weight {} · fitting real + imaginary",
                    request.source.label,
                    transform.rmin,
                    transform.rmax,
                    transform.kmin,
                    transform.kmax,
                    data.exafs.kweight
                );
                out = out.child(
                    readout("rmc-fit-ranges", ranges)
                        .px_3()
                        .pb_2()
                        .text_size(px(11.5))
                        .text_color(t.text_muted),
                );
                if let Some(warning) =
                    engine::path_coverage_warning(transform.rmax, request.calculator.path_radius)
                {
                    out = out.child(
                        readout("rmc-path-coverage-warning", warning)
                            .px_3()
                            .pb_2()
                            .text_size(px(11.5))
                            .text_color(t.warn),
                    );
                }
            }
        }
        if self.rmc.plot_tab == 1 {
            return out.child(self.rmc_structure_panel(true, cx));
        }
        if self.rmc.plot_tab == 2 && evolutionary {
            let mut diagnostic = div().p_3().flex().flex_col().gap_2()
                .child(hint(&t, "Current curve: mean population objective. Best curve: elite individual. Neither a flat objective nor low diversity establishes a unique structure."));
            if let Some(generation) = p.evolution_history.last() {
                diagnostic = diagnostic.child(format!("Generation {} · diversity {:.5} Å · {} children retained their parent · {} local attempts ({} accepted)",
                    generation.generation, generation.diversity, generation.constraint_fallbacks,
                    generation.local_attempts, generation.local_accepted));
            }
            out = out.child(diagnostic);
            if let Some(plot) = self.rmc.plots.get(4) {
                out = out.child(div().flex_1().min_h_0().p_3().child(plot.clone()));
            }
            return out;
        }
        if self.rmc.plot_tab == 2 {
            let settings = &p.trend.settings;
            let mut diagnostic = div().px_3().py_2().flex().flex_col().gap_1().bg(t.surface)
                .child(match p.trend.status {
                    ResidualTrendStatus::InsufficientHistory => "Too early to assess convergence. Reaching the attempt budget alone does not establish a plateau.",
                    ResidualTrendStatus::StillChanging => "The recent residual is still changing. Continue the same run to assess whether it settles.",
                    ResidualTrendStatus::ResidualPlateau => "The recent residual has plateaued. This does not establish a unique or physically complete structure.",
                })
                .child(hint(&t, format!("Criterion: {} consecutive comparisons of {}-attempt windows, after {} attempts. This diagnostic does not stop the run.",
                    settings.stable_windows, count(settings.window), count(settings.minimum_attempts))));
            if let Some(w) = p.trend.windows.last() {
                diagnostic = diagnostic.child(format!(
                    "Recent attempts {}–{} · best improvement {} · mean change {}",
                    count(w.first_step),
                    count(w.last_step),
                    w.best_improvement
                        .map_or_else(|| "—".into(), |v| format!("{v:.3e}")),
                    w.mean_change
                        .map_or_else(|| "—".into(), |v| format!("{v:.3e}"))
                ));
            }
            diagnostic = diagnostic.child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div()
                            .text_color(crate::plotting::trace_rgba(&t, 0))
                            .child("━ Current objective"),
                    )
                    .child(
                        div()
                            .text_color(crate::plotting::trace_rgba(&t, 2))
                            .child("━ Best objective"),
                    ),
            );
            let mut scope = div().flex().gap_2().items_center();
            for (i, label) in ["Recent trend", "All retained attempts"]
                .into_iter()
                .enumerate()
            {
                scope = scope.child(
                    chip(
                        &t,
                        ("rmc-trend-scope", i),
                        label,
                        self.rmc.full_history == (i == 1),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.rmc.full_history = i == 1;
                        if app.rmc.plots.len() == 5 {
                            app.rmc.plots.pop();
                        }
                        app.rebuild_rmc_plots(cx);
                        cx.notify();
                    })),
                );
            }
            diagnostic = diagnostic.child(scope).child(hint(&t, "Recent view shows the latest four diagnostic windows. Changing this view does not change the convergence criterion."));
            out = out.child(diagnostic);
            if let Some(plot) = self.rmc.plots.get(4) {
                out = out.child(div().flex_1().min_h_0().p_3().child(plot.clone()));
            }
            return out;
        }
        if self.rmc.plot_tab == 3 {
            let attempts = if evolutionary {
                p.local_attempts
            } else {
                p.completed
            };
            let acceptance = if attempts > 0 {
                100. * p.accepted as f64 / attempts as f64
            } else {
                0.
            };
            let reuse = p
                .cache
                .active_reuse()
                .map(|v| format!("{:.1}%", 100. * v))
                .unwrap_or_else(|| "—".into());
            let sec = if p.completed > 0 {
                format!("{:.3} s inclusive", p.elapsed_seconds / p.completed as f64)
            } else {
                "Awaiting moves".into()
            };
            let about_open = self.ui.sections.contains("About these numbers");
            let section = |label: &'static str| {
                Control::new(div().id(label), label, accesskit::Role::Heading)
                    .mt_2()
                    .child(section_label(&t, label))
            };
            let scroll = crate::accessibility::scroll(
                div().id("rmc-run-details"),
                "RMC run details",
                &self.rmc.details_scroll,
            );
            let mut details = scroll
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_3()
                .flex()
                .flex_col()
                .gap_1()
                .child(section("Optimization").mt(px(0.)))
                .when(gradient_only, |d| {
                    d.child(detail_row(&t, "RMC", "Not started"))
                })
                .when(!gradient_only, |d| {
                    d.child(detail_row(
                        &t,
                        if evolutionary {
                            "Generations"
                        } else {
                            "Attempts"
                        },
                        format!("{} / {}", count(p.completed), count(p.limit)),
                    ))
                    .child(detail_row(
                        &t,
                        if evolutionary {
                            "Local moves accepted"
                        } else {
                            "Accepted"
                        },
                        format!("{acceptance:.1}% of {} attempts", count(attempts)),
                    ))
                    .child(detail_row(
                        &t,
                        "Constraint rejected",
                        count(p.constraint_rejected),
                    ))
                })
                .child(detail_row(
                    &t,
                    "Total active time",
                    format!("{:.1} s", p.elapsed_seconds),
                ))
                .child(detail_row(
                    &t,
                    if showing_saved {
                        "Last setup time"
                    } else {
                        "Setup this session"
                    },
                    format!("{:.1} s", p.setup_seconds),
                ))
                .when(!gradient_only, |d| {
                    d.child(detail_row(
                        &t,
                        if evolutionary {
                            "Time per generation"
                        } else {
                            "Time per attempt"
                        },
                        sec,
                    ))
                })
                .child(section(if showing_saved {
                    "Exact scattering cache · last session"
                } else {
                    "Exact scattering cache"
                }))
                .when_some(p.cache.warning(), |details, warning| {
                    details.child(readout("rmc-cache-advice", warning).text_color(t.warn))
                })
                .child(detail_row(
                    &t,
                    "Cache used",
                    format!(
                        "{:.1} MiB of {} MiB",
                        p.cache.bytes as f64 / engine::memory::MIB as f64,
                        count(p.cache.limit_bytes / engine::memory::MIB),
                    ),
                ))
                .child(detail_row(
                    &t,
                    "One snapshot per absorber",
                    format!("{} MiB estimated", count(p.cache.minimum_mib())),
                ))
                .child(detail_row(&t, "Active path reuse", reuse))
                .child(detail_row(
                    &t,
                    "Reused active paths",
                    count(p.cache.reused_active as usize),
                ))
                .child(detail_row(
                    &t,
                    "Exact path calculations",
                    count(p.cache.exact as usize),
                ))
                .child(detail_row(
                    &t,
                    "Retained snapshots",
                    format!(
                        "{} · {} prepared contexts",
                        p.cache.snapshots, p.cache.contexts
                    ),
                ))
                .child(detail_row(
                    &t,
                    "Site lookups",
                    format!(
                        "{} hits · {} cold misses · {} repeat misses",
                        count(p.cache.snapshot_hits as usize),
                        count(p.cache.cold_misses as usize),
                        count(p.cache.repeat_misses as usize)
                    ),
                ))
                .child(detail_row(
                    &t,
                    "Cache pressure",
                    format!(
                        "{} evictions · {} oversized results",
                        count(p.cache.evictions as usize),
                        count(p.cache.oversized as usize)
                    ),
                ))
                .child(detail_row(
                    &t,
                    "Electronic setups",
                    format!(
                        "{} calculated · {} shared",
                        count(p.cache.electronic_preparations),
                        count(p.cache.shared_electronic_contexts)
                    ),
                ))
                .when_some(self.rmc.request.as_ref(), |details, request| {
                    details
                        .child(section("Calculator settings"))
                        .child(detail_row(&t, "CPU workers", request.workers.to_string()))
                        .child(detail_row(
                            &t,
                            "Catalogue path limit",
                            count(request.max_total_paths.unwrap_or(1_000_000)),
                        ))
                        .child(detail_row(
                            &t,
                            "Parallel paths",
                            if request.parallel_paths { "On" } else { "Off" },
                        ))
                        .child(detail_row(
                            &t,
                            "Backend preparation threads",
                            request.calculator.threads.to_string(),
                        ))
                })
                .child(section("Objective"));
            for fit in &p.best.evaluation.datasets {
                details = details
                    .child(detail_row(
                        &t,
                        "Spectral residual",
                        format!("{:.7}", fit.score),
                    ))
                    .child(detail_row(
                        &t,
                        "Structural penalty",
                        format!("{:.7}", p.best.penalty),
                    ));
            }
            details = details.child(section("Recovery and provenance"));
            if let Some(scale) = p.move_scale {
                let step = self
                    .rmc
                    .request
                    .as_ref()
                    .map_or(0., |r| r.settings.moves.step_size)
                    * scale;
                details = details.child(detail_row(
                    &t,
                    "Auto move size",
                    format!("{step:.4} Å per coordinate"),
                ));
                if let Some(acceptance) = p.recent_acceptance {
                    details = details.child(detail_row(
                        &t,
                        "Last feedback window",
                        format!("{:.1}% accepted", acceptance * 100.),
                    ));
                }
            }
            if let Some(saved) = &self.rmc.project.saved {
                if let Some(version) = saved.refeff_version() {
                    details = details.child(detail_row(
                        &t,
                        "Checkpoint ReFEFF version",
                        version.to_owned(),
                    ));
                }
                details = details.child(detail_row(
                    &t,
                    "Checkpoint state",
                    format!(
                        "{} completed {}",
                        count(saved.progress.completed),
                        saved.request.unit()
                    ),
                ));
            }
            if let Some(path) = &self.rmc.recovery {
                details =
                    details.child(detail_row(&t, "Recovery file", path.display().to_string()));
            }
            details = details
                .child(div().mt_2().child(
                    disclosure(&t, "rmc-about-numbers", "About these numbers", about_open, false).on_click(
                        cx.listener(|app, _, _, cx| {
                            if !app.ui.sections.remove("About these numbers") {
                                app.ui.sections.insert("About these numbers");
                            }
                            cx.notify();
                        }),
                    ),
                ))
                .when(about_open, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .pl_2()
                            .text_size(px(11.5))
                            .text_color(t.text_muted)
                            .child(readout("rmc-about-time", "Time includes preparation and calculation across all sessions and excludes pauses. Time per attempt includes setup."))
                            .child(readout("rmc-about-cache", "Active path reuse is the share of active paths served without a new calculation. Even a site miss can reuse matching paths. Cache counters restart when the calculator is rebuilt."))
                            .child(readout("rmc-about-score", "The objective is the normalized R-space real + imaginary residual plus a structural penalty. R magnitude and k-space curves are diagnostic views."))
                            .child(readout("rmc-about-saves", "Checkpoints are saved after preparation, about every 30 seconds at move boundaries, and on pause, stop or completion. A saved run keeps the original spectrum, preprocessing, structure, calibration and random sequence. The cache setting applies when rebuilding the calculator."))
                            .child(readout("rmc-about-export", "Pause before exporting the latest completed state. Export includes the checkpoint, initial and best structures, k/R curves and convergence report. Extended XYZ preserves cells. Current RMC and separately refined structures and measured shells are included when available.")),
                    )
                });
            return out.child(details);
        }
        let mut views = div().flex().flex_wrap().items_center().gap_2().px_3();
        for (i, label) in [
            "k + R magnitude",
            "R real + imaginary",
            "All four plots",
            "High R",
        ]
        .into_iter()
        .enumerate()
        {
            views = views.child(
                chip(
                    &t,
                    ("rmc-curve-view", i),
                    label,
                    self.rmc.fit_plot_view == i,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    let zoom_changed = (app.rmc.fit_plot_view == HIGH_R) != (i == HIGH_R);
                    app.rmc.fit_plot_view = i;
                    if zoom_changed {
                        app.rmc.plots.clear();
                        app.rebuild_rmc_plots(cx);
                    }
                    cx.notify();
                })),
            );
        }
        if !initial_only {
            views = views.child(
                button(
                    &t,
                    "rmc-toggle-initial",
                    if self.rmc.hide_initial_curve {
                        "Show initial"
                    } else {
                        "Hide initial"
                    },
                    false,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    app.rmc.hide_initial_curve = !app.rmc.hide_initial_curve;
                    app.rmc.plotted_best = None;
                    // Recompute automatic limits when toggling traces, while ordinary
                    // live updates keep the user's zoom/pan unchanged.
                    app.rmc.plots.clear();
                    app.rebuild_rmc_plots(cx);
                    cx.notify();
                })),
            );
        }
        let mut legend = div().flex().flex_wrap().items_center().gap_3();
        for (i, label) in ["Experimental", "Initial", "Best"].into_iter().enumerate() {
            if (i == 1 && self.rmc.hide_initial_curve && !initial_only) || (i == 2 && initial_only)
            {
                continue;
            }
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(px(16.))
                            .h(px(3.))
                            .bg(crate::plotting::trace_rgba(&t, i)),
                    )
                    .child(hint(&t, label)),
            );
        }
        out = out.child(views.child(div().flex_1()).child(legend));
        if let Some(range) = self.rmc.range_residual {
            let frame = if initial_only { "Initial" } else { "Best" };
            out = out.child(div().px_3().pt_1().child(with_tip(
                &t, "rmc-range-info",
                "Squared error of the real and imaginary curves divided by experimental power in each interval. This uses the plotted k window without the objective’s extra R taper. Smaller is better.",
                readout("rmc-range-residual", format!("{frame} · {}", range.summary()))
                    .text_size(px(12.)).whitespace_normal(),
            )));
        }
        if let Some(message) = &self.rmc.movement_warning {
            out = out.child(
                readout("rmc-displacement-limit", message.clone())
                    .px_3()
                    .pt_1()
                    .text_size(px(11.5))
                    .text_color(t.warn)
                    .whitespace_normal(),
            );
        }
        let indices: &[usize] = match self.rmc.fit_plot_view {
            HIGH_R => &[1, 0],
            1 => &[2, 3],
            2 => &[0, 1, 2, 3],
            _ => &[0, 1],
        };
        let mut grid = div().flex_1().min_h_0().flex().flex_col().gap_2().p_3();
        for pair in indices.chunks(2) {
            let mut row = div().flex_1().min_h_0().min_w_0().flex().gap_2();
            for &index in pair {
                if let Some(plot) = self.rmc.plots.get(index) {
                    row = row.child(div().flex_1().min_w_0().min_h_0().child(plot.clone()));
                }
            }
            grid = grid.child(row);
        }
        out.child(grid).child(div().px_3().pb_2().child(hint(&t, if self.rmc.fit_plot_view == HIGH_R {
            "The plot shows the upper end of the fit window with nearby context. The residual uses both real and imaginary parts, so phase errors remain visible."
        } else if initial_only {
            "Compare the initial calculation with the experiment inside the fit ranges shown above."
        } else {
            "Curves can extend outside the fit ranges. The best fit and best structure refer to the same state."
        })))
    }
    fn rmc_structure_panel(&mut self, result: bool, cx: &mut Context<Self>) -> gpui::Div {
        if result && self.rmc.result_frame(self.rmc.frame).is_none() {
            self.rmc.frame = ResultFrame::Best;
        }
        let frame = result.then_some(self.rmc.frame);
        let selected = frame.and_then(|f| self.rmc.result_frame(f));
        let configuration = if result {
            selected
                .and_then(|s| s.structures.first())
                .map(|s| &s.configuration)
        } else {
            self.rmc.project.configuration.as_ref()
        };
        let Some(configuration) = configuration else {
            return div()
                .flex_1()
                .p_3()
                .child("Choose a structure and build its supercell.");
        };
        let source = if result {
            self.rmc
                .request
                .as_ref()
                .map(|r| r.absorbers().to_vec())
                .unwrap_or_default()
        } else {
            engine::selected_absorbers(configuration, &self.rmc.project.draft).unwrap_or_default()
        };
        let score = selected.map_or(0, |s| s.evaluation.score.to_bits());
        let key = (frame, configuration.atoms.len(), score);
        let mut out = div().flex_1().min_w_0().min_h_0().flex().flex_col();
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .child(format!(
                "{} atoms · {}",
                configuration.atoms.len(),
                if configuration.cell.is_some() {
                    "Periodic supercell"
                } else {
                    "Finite cluster"
                }
            ));
        if result {
            for (i, (choice, label)) in [
                (ResultFrame::Best, "Best"),
                (ResultFrame::Initial, "Initial"),
                (ResultFrame::Current, "Current"),
                (ResultFrame::Refined, "Refined"),
            ]
            .into_iter()
            .enumerate()
            {
                if self.rmc.result_frame(choice).is_some() {
                    bar = bar.child(
                        chip(
                            &self.theme,
                            ("rmc-structure-state", i),
                            label,
                            self.rmc.frame == choice,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.rmc.frame = choice;
                            cx.notify();
                        })),
                    );
                }
            }
            if let Some(state) = selected {
                bar = bar.child(format!("Objective {:.6}", state.evaluation.score));
            }
        }
        if let Some(cell) = configuration.cell {
            bar = bar.child(format!(
                "a {:.3} Å · b {:.3} Å · c {:.3} Å",
                length(cell[0]),
                length(cell[1]),
                length(cell[2])
            ));
        }
        bar = bar.child(div().flex_1());
        if let Some(frame) = frame {
            let can_save = self.rmc.can_export();
            bar = bar.child(describe(
                &self.theme,
                button(&self.theme, "rmc-save-xyz", "Save structure…", false)
                    .disabled(!can_save)
                    .when(!can_save, |b| b.opacity(0.45).cursor_default()),
                if can_save {
                    "Save this structure as Extended XYZ with full precision and any periodic cell. Choose .xyz for coordinates only."
                } else {
                    "Pause the run to save a structure from its checkpoint."
                },
            ).on_click(cx.listener(move |app, _, _, cx| {
                if !app.rmc.can_export() || app.rmc.scene.as_ref().is_none_or(|s| s.key != key) { return; }
                let Some(state) = app.rmc.result_frame(frame) else { return };
                let configuration = state.structures[0].configuration.clone();
                let name = frame.name();
                let home = crate::settings::home_dir().unwrap_or_else(std::env::temp_dir);
                let request = cx.prompt_for_new_path(&home, Some(&format!("{name}.extxyz")));
                let project = app.project_generation;
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(path))) = request.await else { return };
                    let result = cx.background_spawn(async move {
                        save_rmc_xyz(path, &configuration)
                    }).await;
                    this.update(cx, |app, cx| {
                        if app.project_generation != project { return }
                        match result {
                            Ok(path) => app.status = format!("Saved {name} structure to {}", path.display()).into(),
                            Err(error) => app.record_job_error("Save RMC structure", error),
                        }
                        cx.notify();
                    }).ok();
                }).detach();
            })));
        }
        bar = bar.child(
            button(&self.theme, "rmc-reset-view", "Reset view", false).on_click(cx.listener(
                |app, _, _, cx| {
                    app.structure.camera = Default::default();
                    cx.notify();
                },
            )),
        );
        let elements: std::collections::BTreeSet<_> = configuration
            .atoms
            .iter()
            .map(|a| a.atomic_number)
            .collect();
        let legend = elements
            .into_iter()
            .map(|z| {
                let name = Element::from_z(z).map_or("?", |e| e.symbol);
                if source
                    .iter()
                    .any(|i| configuration.atoms[*i].atomic_number == z)
                {
                    format!("{name}: absorbing sites")
                } else {
                    name.into()
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        let image = if let Some(cached) = self.rmc.scene.as_ref().filter(|s| s.key == key) {
            cached.image.clone()
        } else {
            let image = Arc::new(configuration_scene(configuration, &source));
            self.rmc.scene = Some(ConfigurationScene {
                key,
                image: image.clone(),
            });
            image
        };
        let canvas = self.rmc_molecule_canvas(image, cx);
        out = out
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .relative()
                    .overflow_hidden()
                    .child(canvas),
            )
            .child(div().px_3().py_2().child(hint(
                &self.theme,
                format!("{legend} · Drag to rotate · scroll to zoom"),
            )));
        out
    }
    fn refine_rmc_best(&mut self, cx: &mut Context<Self>) {
        if self.rmc.loading
            || self.rmc.diagnostic.is_some()
            || (self.rmc.control.is_some() && self.rmc.phase != RunPhase::Paused)
        {
            return;
        }
        let Some(saved) = self.rmc.project.saved.clone() else {
            return;
        };
        let (control, rx) = engine::diagnostics::spawn_refinement(saved, Default::default());
        self.rmc.diagnostic = Some(control);
        self.rmc.refining = true;
        self.rmc.error = None;
        self.rmc.plot_tab = 4;
        self.rmc.diagnostic_generation += 1;
        let generation = self.rmc.diagnostic_generation;
        let project = self.project_generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let result = match rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(_) => Some(Err("Local refinement worker ended unexpectedly.".into())),
                };
                let keep = this
                    .update(cx, |app, cx| {
                        if app.project_generation != project
                            || app.rmc.diagnostic_generation != generation
                        {
                            return false;
                        }
                        if let Some(result) = result {
                            app.rmc.diagnostic = None;
                            app.rmc.refining = false;
                            match result {
                                Ok(result) => {
                                    app.rmc.scene = None;
                                    app.rmc.project.refinement = Some(Box::new(result));
                                    app.rmc.refinement_plots.clear();
                                }
                                Err(error) => app.rmc.error = Some(error),
                            }
                            cx.notify();
                            false
                        } else {
                            true
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn rmc_refinement_view(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        let mut out = div().flex_1().min_h_0().flex().flex_col().gap_2().p_3();
        if self.rmc.refining {
            return out.child("Refining the best structure…")
                .child(hint(&t, "Numerical coordinate gradients · original constraints · full scattering verification"));
        }
        let (Some(result), Some(saved)) = (&self.rmc.project.refinement, &self.rmc.project.saved)
        else {
            return out.child("Pause RMC, then choose Refine best.")
                .child(hint(&t, "Three local passes, limited to 5,000 geometry evaluations. The RMC checkpoint stays unchanged."));
        };
        let display = match engine::diagnostics::refinement_progress(saved, result) {
            Ok(p) => p,
            Err(error) => return out.child(div().text_color(t.warn).child(error)),
        };
        let stop = match result.stop {
            rexafs::rmc::LocalRefinementStop::SweepLimit => "Pass limit reached",
            rexafs::rmc::LocalRefinementStop::EvaluationLimit => "Evaluation limit reached",
            rexafs::rmc::LocalRefinementStop::NoDescent => "No further descent found",
            rexafs::rmc::LocalRefinementStop::Cancelled => "Cancelled",
        };
        out = out
            .child(format!(
                "Objective {:.6} → {:.6} · {} accepted moves · {} evaluations · {}",
                result.initial.evaluation.score,
                result.best.evaluation.score,
                result.history.len(),
                result.evaluations,
                stop
            ))
            .child(hint(
                &t,
                "Export result includes the RMC checkpoint and the separate refinement audit.",
            ));
        let mut legend = div().flex().flex_wrap().items_center().gap_3();
        for (i, label) in ["Experimental", "Before refinement", "After refinement"]
            .into_iter()
            .enumerate()
        {
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(px(16.))
                            .h(px(3.))
                            .bg(crate::plotting::trace_rgba(&t, i)),
                    )
                    .child(hint(&t, label)),
            );
        }
        out = out.child(legend);
        if self.rmc.refinement_plots.is_empty() {
            match result_plots(&display, &saved.request, t, true, true, false, false) {
                Ok(plots) => {
                    self.rmc.refinement_plots = plots
                        .items
                        .into_iter()
                        .take(2)
                        .map(|(_, plot)| plot_builder(plot).interactive().build(cx))
                        .collect()
                }
                Err(error) => return out.child(div().text_color(t.warn).child(error)),
            }
        }
        let mut row = div().flex_1().min_h_0().flex().gap_2();
        for plot in &self.rmc.refinement_plots {
            row = row.child(div().flex_1().min_w_0().min_h_0().child(plot.clone()));
        }
        out.child(row)
    }

    fn estimate_rmc_calibration(&mut self, cx: &mut Context<Self>) {
        if self.rmc.diagnostic.is_some() || self.rmc.control.is_some() {
            return;
        }
        let input = (|| {
            if let Some(error) = self.rmc_form_blocker(cx) {
                return Err(error);
            }
            self.commit_rmc_fields(cx)?;
            Ok((
                self.new_rmc_request()?,
                engine::diagnostics::calibration_settings(&self.rmc.project.draft)?,
            ))
        })();
        let (request, settings) = match input {
            Ok(input) => input,
            Err(error) => {
                self.rmc.error = Some(error);
                cx.notify();
                return;
            }
        };
        let (control, rx) = engine::diagnostics::spawn_calibration(request, settings);
        self.rmc.diagnostic = Some(control);
        self.rmc.error = None;
        self.rmc.diagnostic_generation += 1;
        let generation = self.rmc.diagnostic_generation;
        let project = self.project_generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let result = match rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(_) => Some(Err("Calibration worker ended unexpectedly.".into())),
                };
                let keep = this
                    .update(cx, |app, cx| {
                        if app.project_generation != project
                            || app.rmc.diagnostic_generation != generation
                        {
                            return false;
                        }
                        if let Some(result) = result {
                            app.rmc.diagnostic = None;
                            match result {
                                Ok(preview) => {
                                    app.rmc.project.calibration = Some(Box::new(preview))
                                }
                                Err(error) => app.rmc.error = Some(error),
                            }
                            cx.notify();
                            false
                        } else {
                            true
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn apply_rmc_calibration(&mut self, cx: &mut Context<Self>) {
        if self.rmc.control.is_some() || self.rmc.diagnostic.is_some() {
            return;
        }
        let apply = (|| {
            self.commit_rmc_fields(cx)?;
            let request = self.new_rmc_request()?;
            let preview = self
                .rmc
                .project
                .calibration
                .as_mut()
                .ok_or("Estimate calibration first.")?;
            if preview.needs_refresh() {
                return Err("Estimate calibration again with this version of ReFEFF.".into());
            }
            if !preview.matches_request(&request, false)? {
                return Err(
                    "Inputs changed. Estimate calibration again before applying it.".into(),
                );
            }
            let best = &preview.result.best;
            if !best.s02.is_finite() || best.s02 <= 0. || !best.delta_e0.is_finite() {
                return Err("Invalid saved calibration estimate.".into());
            }
            let mut draft = self.rmc.project.draft.clone();
            draft.s02 = best.s02;
            draft.delta_e0 = best.delta_e0;
            let spectrum = self
                .spectrum
                .as_ref()
                .ok_or("Select a processed spectrum.")?;
            let applied = Request::new(
                spectrum,
                request.problem.structures[0].configuration.clone(),
                &draft,
                request.source,
            )?;
            let options = engine::diagnostics::calibration_options(&applied, &preview.settings)?;
            preview.applied_input = Some(engine::diagnostics::input_key(&applied, Some(options))?);
            self.rmc.project.draft = draft;
            self.rmc.fields.clear();
            self.rmc.texts.clear();
            Ok(())
        })();
        self.rmc.error = apply.err();
        cx.notify();
    }
    fn export_rmc(&mut self, cx: &mut Context<Self>) {
        if self.rmc.control.is_some() && self.rmc.phase != RunPhase::Paused {
            self.rmc.error =
                Some("Pause the run before exporting its latest completed state.".into());
            cx.notify();
            return;
        }
        let Some(saved) = self.rmc.project.saved.clone() else {
            return;
        };
        let refinement = self.rmc.project.refinement.clone();
        let calibration = self.rmc.project.calibration.clone();
        let shell = self.rmc.shell.as_ref().and_then(|s| s.current(&saved, cx));
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export here".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await
                && let Some(parent) = paths.first()
            {
                let parent = parent.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        engine::export(
                            &parent,
                            &saved,
                            refinement.as_deref(),
                            calibration.as_deref(),
                            shell.as_deref(),
                        )
                    })
                    .await;
                this.update(cx, |app, cx| {
                    match result {
                        Ok(path) => {
                            app.status =
                                format!("RMC results exported to {}", path.display()).into()
                        }
                        Err(e) => app.rmc.error = Some(e),
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}
const FIELD_LABELS: [&str; 39] = [
    "Repeat a",
    "Repeat b",
    "Repeat c",
    "Cluster radius",
    "Path radius",
    "Maximum path legs",
    "Maximum displacement",
    "Minimum distance",
    "Attempt budget",
    "Starting move size",
    "Metropolis tolerance",
    "Random seed",
    "S₀²",
    "Fit ΔE₀",
    "k min",
    "k max",
    "R min",
    "R max",
    "k weight",
    "ΔE₀ from",
    "ΔE₀ to",
    "ΔE₀ grid step",
    "S₀² minimum",
    "S₀² maximum",
    "ΔE₀ minimum",
    "ΔE₀ maximum",
    "RMC interval",
    "CPU workers",
    "Cache memory",
    "Distance min",
    "Distance max",
    "Distance bins",
    "Sample every N attempts",
    "Retain samples",
    "Population",
    "Generation budget",
    "Elite survivors",
    "Moves per child",
    "Catalogue path limit",
];
fn save_rmc_xyz(mut path: PathBuf, frame: &Configuration) -> Result<PathBuf, String> {
    use std::io::Write;
    let inferred = path.extension().is_none();
    if inferred {
        path.set_extension("extxyz");
    }
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let data = if extension.eq_ignore_ascii_case("extxyz") {
        frame.to_extxyz()
    } else if extension.eq_ignore_ascii_case("xyz") {
        frame.to_xyz()
    } else {
        return Err("Use .extxyz to keep the cell or .xyz for coordinates only.".into());
    }
    .map_err(|e| e.to_string())?;
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Choose an export folder.")?)
            .map_err(|e| e.to_string())?;
    file.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    // The native picker only confirms overwriting the exact path it returned.
    if inferred {
        file.persist_noclobber(&path)
    } else {
        file.persist(&path)
    }
    .map_err(|e| e.to_string())?;
    Ok(path)
}

fn hint(t: &crate::theme::Theme, text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_size(px(11.5))
        .text_color(t.text_muted)
        .child(text.into())
}
/// Wrap a control that has no tooltip of its own (a numeric field or a group
/// of them) so its explanation appears on hover instead of as body text.
fn with_tip(
    t: &crate::theme::Theme,
    id: impl Into<gpui::ElementId>,
    text: impl Into<gpui::SharedString>,
    child: impl IntoElement,
) -> gpui::Stateful<gpui::Div> {
    let theme = *t;
    let label = text.into();
    div()
        .id(id)
        .tooltip(move |_, cx| {
            cx.new(|_| Tooltip {
                label: label.clone(),
                theme,
            })
            .into()
        })
        .child(child)
}
/// Attach one explanatory sentence to a control as both its accessible
/// description and its hover tooltip.
fn describe(t: &crate::theme::Theme, control: Control, text: &'static str) -> Control {
    let theme = *t;
    control.description(text).tooltip(move |_, cx| {
        cx.new(|_| Tooltip {
            label: text.into(),
            theme,
        })
        .into()
    })
}
/// Keep each value with its label when reading the Run details table.
fn detail_row(
    t: &crate::theme::Theme,
    label: &'static str,
    value: impl Into<gpui::SharedString>,
) -> Control {
    let value = value.into();
    Control::new(
        div().id(label),
        format!("{label} · {value}"),
        accesskit::Role::Label,
    )
    .flex()
    .items_start()
    .gap_3()
    .text_size(px(11.5))
    .child(
        div()
            .w(px(170.))
            .flex_none()
            .text_color(t.text_muted)
            .child(label),
    )
    .child(div().flex_1().min_w_0().child(value))
}
// Signed structural energies can make the full objective negative. Show
// the scores themselves when a relative decrease would be misleading.
fn objective_reduction(initial: f64, best: f64) -> Option<f64> {
    (initial > 0. && best >= 0.).then(|| 100. * ((initial - best) / initial))
}

fn residual_metric(
    t: &crate::theme::Theme,
    label: &'static str,
    start: f64,
    end: f64,
    power: Option<f64>,
) -> Control {
    let reading = power.map_or_else(|| "Unavailable".into(), |v| format!("{:.2}%", 100. * v));
    describe(
        t,
        metric(t, label, reading, format!("{start:.2}–{end:.2} Å")),
        "Squared complex error divided by measured power over the labeled range, before the R taper. Smaller is better.",
    )
}

fn metric(t: &crate::theme::Theme, label: &'static str, value: String, detail: String) -> Control {
    Control::new(
        div().id(label),
        format!("{label} · {value} · {detail}"),
        accesskit::Role::Label,
    )
    .flex_1()
    .min_w_0()
    .p_2()
    .rounded_md()
    .border_1()
    .border_color(t.border)
    .bg(t.surface)
    .child(hint(t, label.to_string()))
    .child(div().text_size(px(17.)).child(value))
    .child(hint(t, detail))
}
fn count(n: usize) -> String {
    let digits = n.to_string();
    digits
        .chars()
        .enumerate()
        .fold(String::new(), |mut out, (i, c)| {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
            out
        })
}
fn trend_label(status: &ResidualTrendStatus) -> &'static str {
    match status {
        ResidualTrendStatus::InsufficientHistory => "Not assessed yet",
        ResidualTrendStatus::StillChanging => "Still changing",
        ResidualTrendStatus::ResidualPlateau => "Residual plateau",
    }
}
fn set_draft_field(d: &mut engine::Draft, index: usize, v: f64) {
    match index {
        0..=2 => d.repeats[index] = v as usize,
        3 => d.options.cluster_radius = v,
        4 => d.options.path_radius = v,
        5 => d.options.max_legs = v.min(255.) as u8,
        6 => d.max_displacement = v,
        7 => d.min_distance = v,
        8 => d.steps = v as usize,
        9 => d.step_size = v,
        10 => d.temperature = v,
        11 => d.seed = v as u64,
        12 => d.s02 = v,
        13 => d.delta_e0 = v,
        14 => d.ranges.kmin = v,
        15 => d.ranges.kmax = v,
        16 => d.ranges.rmin = v,
        17 => d.ranges.rmax = v,
        18 => {
            d.ranges.kweight = v;
            d.ranges.kweights = vec![v];
            d.ranges.follow_transform = false;
        }
        19..=20 => d.calibration_range[index - 19] = v,
        21 => d.calibration_step = v,
        22..=23 => d.calibration_amplitude[index - 22] = v,
        24..=25 => d.energy_refinement.bounds[index - 24] = v,
        26 => d.energy_refinement.interval = v as usize,
        27 => d.workers = Some(v as usize),
        CACHE_MEMORY_FIELD => d.cache_mib = Some(v as usize),
        29..=30 => d.structural.range[index - 29] = v,
        31 => d.structural.bins = v as usize,
        32 => d.structural.stride = v as usize,
        33 => d.structural.capacity = v as usize,
        34 => d.evolution.population = v as usize,
        35 => d.evolution.generations = v as usize,
        36 => d.evolution.elite = v as usize,
        37 => d.evolution.local_steps = v as usize,
        38 => d.max_total_paths = Some(v as usize),
        _ => unreachable!("unknown RMC field"),
    }
}
fn length(v: [f64; 3]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}
fn configuration_scene(c: &Configuration, absorbers: &[usize]) -> MoleculeScene {
    let center = c
        .cell
        .map(|cell| std::array::from_fn(|axis| cell.iter().map(|v| v[axis]).sum::<f64>() / 2.))
        .unwrap_or_else(|| {
            std::array::from_fn(|axis| {
                let lo = c
                    .atoms
                    .iter()
                    .map(|a| a.position[axis])
                    .fold(f64::INFINITY, f64::min);
                let hi = c
                    .atoms
                    .iter()
                    .map(|a| a.position[axis])
                    .fold(f64::NEG_INFINITY, f64::max);
                (lo + hi) / 2.
            })
        });
    let mut extent = c
        .atoms
        .iter()
        .map(|a| length(std::array::from_fn(|i| a.position[i] - center[i])))
        .fold(1.5, f64::max);
    if let Some(cell) = c.cell {
        for n in 0..8 {
            let corner = std::array::from_fn(|axis| {
                (0..3)
                    .filter(|i| n & (1 << i) != 0)
                    .map(|i| cell[i][axis])
                    .sum::<f64>()
                    - center[axis]
            });
            extent = extent.max(length(corner));
        }
    }
    let mut scene = MoleculeScene {
        center,
        extent,
        // A periodic configuration has no single absorber-centred radius guide.
        radius: 0.,
        atoms: c
            .atoms
            .iter()
            .enumerate()
            .map(|(i, a)| SceneAtom {
                pos: a.position,
                z: a.atomic_number as u32,
                index: Some(i),
                shell: 0,
                absorber: absorbers.contains(&i),
                faded: false,
                label: format!(
                    "{} {i}",
                    Element::from_z(a.atomic_number).map_or("?", |e| e.symbol)
                ),
            })
            .collect(),
        ..Default::default()
    };
    if let Some(cell) = c.cell {
        let corner = |n: usize| {
            std::array::from_fn(|j| {
                (0..3)
                    .filter(|i| n & (1 << i) != 0)
                    .map(|i| cell[i][j])
                    .sum()
            })
        };
        for n in 0..8 {
            for axis in 0..3 {
                if n & (1 << axis) == 0 {
                    scene.edges.push([corner(n), corner(n | (1 << axis))]);
                }
            }
        }
    }
    scene
}
// An energy search or a new population can already improve the starting
// structure at step zero. Keep both curves whenever the states differ.
fn only_initial_fit(p: &Progress) -> bool {
    p.completed == 0 && p.initial == p.best
}

const HIGH_R: usize = 3;
struct ResultPlots {
    items: Vec<(usize, Plot)>,
    residual: Option<engine::range_residual::Comparison>,
}

fn result_plots(
    p: &Progress,
    request: &Request,
    theme: crate::theme::Theme,
    refresh_curves: bool,
    show_initial: bool,
    full_history: bool,
    high_r: bool,
) -> Result<ResultPlots, String> {
    use rexafs::rmc::{Objective, transform_spectrum_fourier};
    engine::validate_progress(p, request)?;
    let mut out = Vec::new();
    let mut residual = None;
    if refresh_curves {
        let dataset = request
            .problem
            .datasets
            .first()
            .ok_or("Missing saved dataset")?;
        let Objective::R(transform) = &dataset.objective else {
            return Err("The desktop result viewer currently requires R space.".into());
        };
        let weight = dataset.exafs.kweight as f64;
        let curves = [
            ("Experimental", &dataset.exafs.chi),
            ("Initial", &p.initial.evaluation.datasets[0].chi),
            ("Best", &p.best.evaluation.datasets[0].chi),
        ];
        let (left, right) = if high_r {
            ((transform.rmax - 1.15).max(0.), transform.rmax + 0.15)
        } else {
            (0., transform.rmax + 1.)
        };
        let mut kp = if high_r {
            Plot::new()
                .theme(theme.plot_theme())
                .xlabel("R (Å)")
                .ylabel("|Δχ(R)|")
                .xlim(left, right)
        } else {
            Plot::new()
                .theme(theme.plot_theme())
                .xlabel("k (Å⁻¹)")
                .ylabel(crate::plotting::chik_label(weight))
        };
        let mut measured: Option<rexafs::fitting::transform::TransformOutput> = None;
        let mut rs: Vec<_> = ["|χ(R)|", "Re χ(R)", "Im χ(R)"]
            .iter()
            .map(|name| {
                Plot::new()
                    .theme(theme.plot_theme())
                    .xlabel("R (Å)")
                    .ylabel(*name)
                    .xlim(left, right)
            })
            .collect();
        let initial_only = only_initial_fit(p);
        for (i, (label, chi)) in curves.into_iter().enumerate() {
            if (i == 1 && !show_initial && !initial_only) || (i == 2 && initial_only) {
                continue;
            }
            let a =
                transform_spectrum_fourier(&dataset.exafs.k, chi, dataset.exafs.kweight, transform)
                    .map_err(|e| e.to_string())?;
            let grid = a.r_space.r.as_slice();
            let points = if high_r {
                grid.partition_point(|&r| r < left)..grid.partition_point(|&r| r <= right)
            } else {
                0..grid.len()
            };
            if let Some(observed) = &measured {
                if i == 2 || initial_only {
                    residual = Some(engine::range_residual::compare(
                        observed,
                        &a.r_space,
                        transform.rmin,
                        transform.rmax,
                    ));
                }
                if high_r {
                    let error: Vec<_> = points
                        .clone()
                        .map(|j| {
                            (a.r_space.chir_re[j] - observed.chir_re[j])
                                .hypot(a.r_space.chir_im[j] - observed.chir_im[j])
                        })
                        .collect();
                    kp = kp
                        .line(&grid[points.clone()], &error)
                        .label(label)
                        .color(crate::plotting::trace_color(&theme, i))
                        .into();
                }
            }
            if !high_r {
                let weighted: Vec<_> = dataset
                    .exafs
                    .k
                    .iter()
                    .zip(chi)
                    .map(|(k, x)| x * k.powf(weight))
                    .collect();
                kp = kp
                    .line(&dataset.exafs.k, &weighted)
                    .label(label)
                    .color(crate::plotting::trace_color(&theme, i))
                    .into();
            }
            for (plot, y) in
                rs.iter_mut()
                    .zip([&a.r_space.chir_mag, &a.r_space.chir_re, &a.r_space.chir_im])
            {
                *plot = plot
                    .clone()
                    .line(&grid[points.clone()], &y.as_slice()[points.clone()])
                    .label(label)
                    .color(crate::plotting::trace_color(&theme, i))
                    .into();
            }
            if i == 0 {
                measured = Some(a.r_space);
            }
        }

        let mut curves = vec![kp];
        curves.extend(rs);
        out.extend(curves.into_iter().enumerate());
    }
    let recent = p
        .trend
        .settings
        .window
        .saturating_mul(p.trend.settings.stable_windows.saturating_add(1));
    let history = if full_history {
        &p.history[..]
    } else {
        &p.history[p.history.len().saturating_sub(recent)..]
    };
    let mut x: Vec<_> = history.iter().map(|s| s.step as f64).collect();
    let mut current: Vec<_> = history.iter().map(|s| s.score).collect();
    let mut best: Vec<_> = history.iter().map(|s| s.best_score).collect();
    if request.evolution.is_some() {
        x = p
            .evolution_history
            .iter()
            .map(|g| g.generation as f64)
            .collect();
        current = p
            .evolution_history
            .iter()
            .map(|g| g.mean_score.unwrap_or(g.best_score))
            .collect();
        best = p.evolution_history.iter().map(|g| g.best_score).collect();
    }
    if x.is_empty() {
        x.push(p.completed as f64);
        current.push(p.current_score);
        best.push(p.best.evaluation.score);
    }
    let trend = Plot::new()
        .theme(theme.plot_theme())
        .xlabel(if request.evolution.is_some() {
            "Completed generations"
        } else {
            "Completed attempts"
        })
        .ylabel("Objective")
        .line(&x, &current)
        .label("Current")
        .color(crate::plotting::trace_color(&theme, 0))
        .line(&x, &best)
        .label("Best")
        .color(crate::plotting::trace_color(&theme, 2))
        .into();
    out.push((4, trend));
    Ok(ResultPlots {
        items: out,
        residual,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displacement_warning_counts_only_atoms_at_the_limit() {
        let request = engine::tests::request();
        let mut frame = request.problem.structures[0].configuration.clone();
        assert!(engine::displacement_limit_summary(&request, &frame).is_none());
        frame.atoms[0].position[2] += request.settings.moves.max_displacement.unwrap() - 1e-14;
        frame.atoms[1].position[2] += 0.03;
        let text = engine::displacement_limit_summary(&request, &frame).unwrap();
        assert!(text.starts_with("1 of 2 atoms reached"));
    }

    #[test]
    fn save_displayed_structure_respects_format_and_only_replaces_confirmed_path() {
        let dir = tempfile::tempdir().unwrap();
        let frame = Configuration {
            atoms: vec![rexafs::rmc::Atom {
                atomic_number: 29,
                position: [-0.17, 0., 1.],
            }],
            cell: Some([[4., 0., 0.], [0., 4., 0.], [0., 0., 4.]]),
        };
        let base = dir.path().join("best");
        let cell = save_rmc_xyz(base.clone(), &frame).unwrap();
        assert_eq!(cell, base.with_extension("extxyz"));
        assert!(save_rmc_xyz(base.clone(), &frame).is_err());
        assert_eq!(
            std::fs::read_to_string(cell).unwrap(),
            frame.to_extxyz().unwrap()
        );
        let xyz = save_rmc_xyz(base.with_extension("XYZ"), &frame).unwrap();
        assert_eq!(
            std::fs::read_to_string(xyz).unwrap(),
            frame.to_xyz().unwrap()
        );
        assert!(save_rmc_xyz(base.with_extension("rxs"), &frame).is_err());
        assert!(!base.with_extension("rxs").exists());
    }

    #[test]
    fn gradient_preparation_distinguishes_sites_starts_passes_and_population_fill() {
        let mut calc = engine::CalculationProgress {
            description: "Preparing results".into(),
            elapsed_seconds: 7.,
            gradient_starts: 0,
            gradient_passes: 0,
            #[cfg(feature = "refeff-runner")]
            gradient: None,
            cache: engine::CacheStats {
                requests: 1,
                ..Default::default()
            },
            budget: engine::memory::budget(None, None, 0),
            cache_warning: None,
        };
        let single = RunPhase::Gradient {
            starts: 1,
            passes: 4,
        };
        let (_, _, fraction, stage) = single.preparation_progress(2, &calc, false);
        assert_eq!(fraction, Some(0.5));
        assert_eq!(stage, Some(gradient_view::Stage::Input));
        for (done, activity) in [(3, "Scanning"), (5, "Refining"), (7, "Verifying")] {
            calc.cache.requests = done;
            let (_, detail, fraction, stage) = single.preparation_progress(2, &calc, true);
            assert!(detail.contains(activity) && detail.contains("ΔE₀"));
            assert_eq!(fraction, Some(done as f32 / 8.));
            assert_eq!(stage, Some(gradient_view::Stage::Input));
        }
        // Even a one-absorber model should show progress between scans.
        for phase in [RunPhase::Previewing, RunPhase::Preparing] {
            for done in 1..=3 {
                calc.cache.requests = done;
                let (_, detail, fraction, stage) = phase.preparation_progress(1, &calc, true);
                assert!(detail.contains("ΔE₀"));
                assert_eq!(fraction, Some(done as f32 / 4.));
                assert_eq!(stage, None);
            }
        }
        calc.cache.requests = 2;
        let (_, detail, fraction, _) = single.preparation_progress(2, &calc, false);
        assert!(detail.contains("Preparing results"));
        assert_eq!(fraction, None);
        calc.gradient_starts = 1;
        calc.gradient_passes = 3;
        let (title, _, fraction, _) = single.preparation_progress(2, &calc, false);
        assert!(!title.contains("Structure pass"));
        assert_eq!(fraction, None);

        #[cfg(feature = "refeff-runner")]
        {
            use gradient_view::Stage;
            use rexafs::rmc::GradientActivity;
            calc.gradient = Some(GradientActivity::Derivatives {
                scanned: 2,
                sites: 2,
                calculations: 1024,
            });
            let (title, detail, fraction, stage) = single.preparation_progress(2, &calc, false);
            assert!(title.contains("Structure pass 4 of 4"));
            assert_eq!(stage, Some(Stage::Derivatives));
            assert!(detail.contains("1,024 path derivatives"));
            assert!(detail.contains("2 / 2 sites scanned"));
            assert_eq!(fraction, None);
            calc.gradient = Some(GradientActivity::Trials {
                tried: 32,
                limit: 64,
                improved: 7,
            });
            let (_, detail, fraction, stage) = single.preparation_progress(2, &calc, false);
            assert_eq!(stage, Some(Stage::Moves));
            assert!(detail.contains("32 / 64 trials"));
            assert_eq!(fraction, Some(0.5));
            calc.gradient = Some(GradientActivity::FullCheck {
                sites: 1,
                total: 2,
                retry: 1,
            });
            let (_, detail, fraction, stage) = single.preparation_progress(2, &calc, false);
            assert_eq!(stage, Some(Stage::Check));
            assert!(detail.contains("retry 1"));
            assert!(detail.contains("1 / 2 sites calculated"));
            assert_eq!(fraction, Some(0.5));
            for (sites, action) in [(1, "Refining"), (2, "Refining"), (3, "Verifying")] {
                calc.cache.requests = 24;
                calc.gradient = Some(GradientActivity::Energy { sites, total: 2 });
                let (_, detail, fraction, stage) = single.preparation_progress(2, &calc, true);
                assert_eq!(stage, Some(Stage::Check));
                assert!(detail.contains(action) && detail.contains("ΔE₀"));
                assert_eq!(fraction, Some(sites as f32 / 4.));
            }
            calc.gradient = None;
        }
        let seeding = RunPhase::Seeding { starts: 8 };
        calc.gradient_passes = 0;
        calc.gradient_starts = 6;
        let (title, _, _, _) = seeding.preparation_progress(2, &calc, false);
        assert!(title.contains("Start 7 of 8"));
        calc.gradient_starts = 8;
        calc.description = "Calculating scattering".into();
        let (title, detail, fraction, _) = seeding.preparation_progress(2, &calc, false);
        assert_eq!(title, "Filling the initial population");
        assert_eq!(detail, "Calculating scattering · 7 s elapsed");
        assert_eq!(fraction, None);
    }

    #[test]
    fn objective_reduction_omits_percentages_for_signed_scores_and_zero_baselines() {
        assert_eq!(objective_reduction(4., 1.), Some(75.));
        assert_eq!(objective_reduction(4., 0.), Some(100.));
        assert_eq!(objective_reduction(4., -1.), None);
        assert_eq!(objective_reduction(-1., -2.), None);
        assert_eq!(objective_reduction(0., 0.), None);
    }

    #[test]
    fn gradient_defaults_refine_energy_and_preserve_the_choice_across_search_modes() {
        let mut draft = engine::Draft::default();
        assert_eq!(draft.gradient_paths, GradientPaths::SingleAndDouble);
        assert_eq!(draft.options.max_legs, 4);
        assert_eq!(draft.enabled_gradient_starts(), Some(1));
        assert!(draft.refines_energy());
        assert_eq!(draft.enabled_gradient_passes(), Some(4));
        draft.gradient_paths = GradientPaths::All;
        draft.gradient_starts = 8;
        draft.gradient_passes = 32;
        for mode in [engine::search::Mode::Genetic, engine::search::Mode::Hybrid] {
            draft.search = mode;
            assert_eq!(draft.enabled_gradient_starts(), None);
            assert_eq!(draft.enabled_gradient_passes(), None);
            draft.seed_evolution = true;
            assert_eq!(draft.enabled_gradient_starts(), Some(8));
            assert_eq!(draft.enabled_gradient_passes(), None);
            assert!(!draft.refines_energy());
            assert_eq!(draft.enabled_gradient_starts(), Some(8));
            draft.options.polarization = Some([1., 0., 0.]);
            assert_eq!(draft.enabled_gradient_starts(), None);
            draft.options.polarization = None;
            draft.seed_evolution = false;
        }
        draft.search = engine::search::Mode::Rmc;
        assert!(draft.refines_energy());
        assert_eq!(draft.enabled_gradient_starts(), Some(8));
        assert_eq!(draft.enabled_gradient_passes(), Some(32));
        draft.refine_energy = false;
        draft.options.polarization = Some([1., 0., 0.]);
        assert_eq!(draft.enabled_gradient_starts(), None);
        assert_eq!(draft.enabled_gradient_passes(), None);
        draft.options.polarization = None;
        assert_eq!(draft.enabled_gradient_starts(), Some(8));
        assert_eq!(draft.enabled_gradient_passes(), Some(32));
    }

    #[test]
    fn ending_a_run_clears_messages_about_the_active_run() {
        let mut state = RmcState {
            phase: RunPhase::Stopping,
            error: Some("Stop and save the current RMC run before starting another.".into()),
            ..Default::default()
        };
        assert_eq!(
            state.end_run("Stopped".into(), false),
            "RMC stopped before preparation finished"
        );
        assert_eq!(state.phase, RunPhase::Ended("Stopped".into()));
        assert!(state.error.is_none() && state.control.is_none());
        assert_eq!(
            run_end_status("Stopped", Some(1_499), "attempts"),
            "RMC stopped · 1,499 completed attempts · checkpoint saved"
        );
        assert_eq!(
            state.end_run("Gradient fit finished".into(), true),
            "Gradient fit complete · checkpoint saved"
        );
    }
    #[test]
    fn setup_guides_an_empty_workspace_to_the_first_unfinished_step() {
        let mut state = RmcState::default();
        assert_eq!(state.setup_step().0, FitStep::Structure);
        state.project.configuration = Some(
            engine::tests::request().problem.structures[0]
                .configuration
                .clone(),
        );
        assert_eq!(state.setup_step().0, FitStep::Model);
        state.builder_error = Some("Invalid repeat".into());
        assert_eq!(state.setup_step().0, FitStep::Calculate);
        state.request = Some(engine::tests::request());
        state.phase = RunPhase::Preparing;
        state.restore_saved();
        assert!(state.request.is_none() && state.live.is_none());
        assert_eq!(state.phase, RunPhase::Idle);
    }

    #[cfg(feature = "refeff-runner")]
    #[test]
    fn returning_to_the_saved_run_discards_the_new_inputs_and_unsaved_progress() {
        let directory = tempfile::tempdir().unwrap();
        let original_dir = directory.path().join("run-original");
        std::fs::create_dir(&original_dir).unwrap();
        let path = original_dir.join("checkpoint.json");
        let (control, events) = engine::spawn(
            engine::tests::request(),
            None,
            path.clone(),
            RunAction::Preview,
        );
        let saved = match events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Paused(saved) => saved,
            Event::Error(message) => panic!("{message}"),
            _ => panic!("The initial checkpoint should arrive first"),
        };
        control.stop();
        for event in events {
            if let Event::Error(error) = event {
                panic!("{error}");
            }
        }
        let mut state = RmcState::default();
        // A single initial checkpoint is enough to leave the Cancel phase.
        // A later progress update must not be needed to expose Stop and save.
        for phase in [
            RunPhase::Preparing,
            RunPhase::Seeding { starts: 8 },
            RunPhase::Restoring,
        ] {
            state.phase = phase;
            assert!(state.show_progress(saved.progress.clone()));
            assert_eq!(state.phase, RunPhase::Running);
            assert_eq!(
                state.live.as_ref().unwrap().completed,
                saved.progress.completed
            );
            assert_eq!(
                state.search_start,
                Some((saved.progress.completed, saved.progress.elapsed_seconds))
            );
            state.live = None;
            state.reset_results();
        }
        // The Stop button can be pressed while the paused event is still
        // queued. Nothing should replace the original recovery entry.
        let next = directory.path().join("run-next");
        std::fs::create_dir(&next).unwrap();
        let preview = next.join("checkpoint.json");
        state.phase = RunPhase::Stopping;
        assert!(
            state
                .display_events(RunAction::Preview, false, false, vec![], &preview)
                .is_none()
        );
        std::fs::copy(&path, &preview).unwrap();
        let paused = || vec![Event::Paused(saved.clone())];
        assert!(
            state
                .display_events(RunAction::Preview, false, false, paused(), &preview)
                .is_none()
        );
        assert!(preview.exists());
        let queued = state
            .display_events(RunAction::Preview, false, true, paused(), &preview)
            .unwrap();
        assert!(matches!(queued.as_slice(), [Event::Stopped]));
        assert!(!preview.exists());
        assert!(next.join("cancelled-preview.json").is_file());
        assert_eq!(engine::latest_recovery(directory.path()).unwrap(), path);
        std::fs::copy(&path, &preview).unwrap();
        let queued = state
            .display_events(
                RunAction::Gradient {
                    paths: Default::default(),
                    starts: 32,
                    passes: 4,
                },
                false,
                true,
                vec![Event::Finished(saved.clone())],
                &preview,
            )
            .unwrap();
        assert!(matches!(queued.as_slice(), [Event::Stopped]));
        assert!(next.join("cancelled-gradient.json").is_file());
        assert_eq!(engine::latest_recovery(directory.path()).unwrap(), path);
        std::fs::copy(&path, &preview).unwrap();
        let prepared = || {
            vec![
                Event::Saved(saved.clone()),
                Event::Progress(Box::new(saved.progress.clone())),
            ]
        };
        assert!(
            state
                .display_events(RunAction::Optimize, false, false, prepared(), &preview)
                .is_none()
        );
        assert!(preview.is_file());
        let cancelled = state
            .display_events(RunAction::Optimize, false, true, prepared(), &preview)
            .unwrap();
        assert!(matches!(cancelled.as_slice(), [Event::Stopped]));
        assert!(next.join("cancelled-preparation.json").is_file());
        assert_eq!(engine::latest_recovery(directory.path()).unwrap(), path);
        std::fs::copy(&path, &preview).unwrap();
        let cancelled = state
            .display_events(
                RunAction::SeedEvolution {
                    paths: Default::default(),
                    starts: 8,
                },
                false,
                true,
                prepared(),
                &preview,
            )
            .unwrap();
        assert!(matches!(cancelled.as_slice(), [Event::Stopped]));
        assert!(next.join("cancelled-seeding.json").is_file());
        assert_eq!(engine::latest_recovery(directory.path()).unwrap(), path);
        // A cold restore can finish while Cancel resume is still visible.
        // Hold the ready event until cancellation to exercise this ordering
        // deterministically, without sleeping or racing the worker.
        state.project.saved = Some(saved.clone());
        state.recovery = Some(path.clone());
        let mut continuation = saved.request.clone();
        continuation.set_limit(saved.progress.limit + 4);
        let (resume, updates) = engine::spawn(
            continuation,
            Some(saved.clone()),
            preview.clone(),
            RunAction::Optimize,
        );
        let ready = updates.recv_timeout(Duration::from_secs(60)).unwrap();
        assert!(matches!(&ready, Event::Restored(p, _) if p.limit == saved.progress.limit + 4));
        resume.stop();
        let visible = state
            .display_events(RunAction::Optimize, true, false, vec![ready], &preview)
            .unwrap();
        assert!(visible.is_empty());
        let stopped = updates.recv_timeout(Duration::from_secs(60)).unwrap();
        let visible = state
            .display_events(RunAction::Optimize, true, true, vec![stopped], &preview)
            .unwrap();
        assert!(matches!(visible.as_slice(), [Event::Stopped]));
        state.restore_saved();
        assert_eq!(state.live.as_ref().unwrap().limit, saved.progress.limit);
        assert_eq!(state.recovery.as_ref(), Some(&path));
        assert_eq!(
            serde_json::to_value(engine::load_run(&preview).unwrap()).unwrap(),
            serde_json::to_value(&saved).unwrap()
        );
        // Once the preview has been seen, stopping saves progress normally.
        state.phase = RunPhase::Stopping;
        state.live = Some(saved.progress.clone());
        std::fs::copy(&path, &preview).unwrap();
        let visible = state
            .display_events(
                RunAction::Preview,
                false,
                true,
                vec![Event::Finished(saved.clone())],
                &preview,
            )
            .unwrap();
        assert!(matches!(visible.as_slice(), [Event::Finished(_)]));
        let visible = state
            .display_events(RunAction::Optimize, false, true, prepared(), &preview)
            .unwrap();
        assert!(matches!(
            visible.as_slice(),
            [Event::Saved(_), Event::Progress(_)]
        ));
        assert!(preview.is_file());
        let mut pending = saved.request.clone();
        pending.source.label = "Different spectrum".into();
        let mut live = saved.progress.clone();
        assert!(only_initial_fit(&live));
        Arc::make_mut(&mut live.best).evaluation.score += 1.;
        assert!(!only_initial_fit(&live));
        live.completed += 1;
        let original = saved.request.source.label.clone();
        state.project.saved = Some(saved);
        state.recovery = Some(path.clone());
        state.request = Some(pending);
        state.live = Some(live);
        state.plot_tab = 3;
        state.frame = ResultFrame::Initial;
        state.restore_saved();
        assert_eq!(state.plot_tab, 0);
        assert_eq!(state.frame, ResultFrame::Best);
        assert_eq!(state.phase, RunPhase::Saved);
        assert!(state.scene.is_none());
        assert!(state.can_export());
        assert!(state.result_frame(ResultFrame::Refined).is_none());
        assert_eq!(
            state.result_frame(ResultFrame::Current),
            state.result_frame(ResultFrame::Initial)
        );
        let preview = state.live.as_ref().unwrap();
        for high_r in [false, true] {
            // An old "hide initial" choice must not hide the only calculation.
            let display = result_plots(
                preview,
                state.request.as_ref().unwrap(),
                crate::theme::Theme::light(),
                true,
                false,
                false,
                high_r,
            )
            .unwrap();
            assert!(display.residual.unwrap().full.is_some());
            assert_eq!(display.items.len(), 5);
        }
        assert_eq!(state.request.unwrap().source.label, original);
        assert_eq!(state.live.unwrap().completed, 0);
        assert_eq!(state.recovery, Some(path));
    }

    #[test]
    fn periodic_preview_frames_cell_and_preserves_coordinates() {
        let configuration = Configuration {
            atoms: vec![
                rexafs::rmc::Atom {
                    atomic_number: 29,
                    position: [0.; 3],
                },
                rexafs::rmc::Atom {
                    atomic_number: 8,
                    position: [2., 2., 2.],
                },
            ],
            cell: Some([[8., 0., 0.], [2., 7., 0.], [0., 1., 6.]]),
        };
        let scene = configuration_scene(&configuration, &[0]);
        assert_eq!(scene.center, [5., 4., 3.]);
        assert_eq!(scene.atoms[1].pos, configuration.atoms[1].position);
        assert_eq!(scene.radius, 0.); // No absorber-centred guides on a periodic cell.
        for edge in scene.edges {
            for point in edge {
                assert!(
                    length(std::array::from_fn(|i| point[i] - scene.center[i])) <= scene.extent
                );
            }
        }
    }
}
