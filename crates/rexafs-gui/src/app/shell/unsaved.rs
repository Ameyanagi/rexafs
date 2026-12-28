//! Unsaved work: what changed since the last completed save, which jobs are
//! still running, and the decision required before an analysis is replaced.
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use gpui::{AppContext, AsyncApp, Context, PromptButton, PromptLevel, WeakEntity};

use super::path_routing::RoutedImport;
use crate::app::{StatusKind, StudioApp};
use crate::project::ProjectFile;

/// Quiet period before a change is compared with the saved project.
const CHECK_DELAY: Duration = Duration::from_millis(750);

/// Revision of the project on disk. An opened project can be large, so its
/// snapshot is hashed by the first background comparison that needs it.
#[derive(Clone)]
struct SavedRevision(Arc<LazyLock<u64, Box<dyn FnOnce() -> u64 + Send>>>);

impl SavedRevision {
    fn of(project: ProjectFile) -> Self {
        Self(Arc::new(LazyLock::new(Box::new(move || {
            project.revision()
        }))))
    }
    fn known(revision: u64) -> Self {
        Self(Arc::new(LazyLock::new(Box::new(move || revision))))
    }
    fn matches(&self, revision: u64) -> bool {
        **self.0 == revision
    }
}

#[derive(Default)]
pub(crate) struct SaveState {
    /// `None` for recovered work, which no project file of the user contains.
    saved: Option<SavedRevision>,
    /// Latest completed comparison, shown in the title.
    unsaved: bool,
    checking: bool,
    check_again: bool,
    check_cost: Duration,
    /// A close, quit or open request is being compared or awaits an answer.
    deciding: Option<Leave>,
    /// Continue here once the save in progress has succeeded.
    after_save: Option<Leave>,
}

impl SaveState {
    fn differs(saved: &Option<SavedRevision>, revision: u64) -> bool {
        saved.as_ref().is_none_or(|saved| !saved.matches(revision))
    }
}

/// An action that discards the analysis in memory.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Leave {
    Close,
    Quit,
    Open {
        path: PathBuf,
        data: Option<RoutedImport>,
    },
    /// Finder can deliver more documents while the save question is open.
    Desktop(Vec<PathBuf>),
    CopperExample,
    /// Replace the workspace with a measurement recovery copy.
    Recover(usize),
}

impl Leave {
    fn action(&self) -> &'static str {
        match self {
            Self::Close => "close the analysis window",
            Self::Quit => "quit rexafs",
            Self::Open { .. } | Self::Desktop(_) => "open another project",
            Self::CopperExample => "open the synthetic copper series",
            Self::Recover(_) => "open the recovery copy",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Save,
    Discard,
    Cancel,
}

/// The question to ask before leaving, or `None` when nothing would be lost.
struct Question {
    title: String,
    detail: String,
    answers: Vec<(Answer, PromptButton)>,
}

impl Question {
    fn new(leave: &Leave, unsaved: bool, stopping: &[&str]) -> Option<Self> {
        if !unsaved && stopping.is_empty() {
            return None;
        }
        let action = leave.action();
        let mut detail = Vec::new();
        if unsaved {
            detail.push(
                "Changes and results since the last save will be lost if you do not save them."
                    .to_string(),
            );
        }
        if !stopping.is_empty() {
            detail.push(format!(
                "Still running and will be stopped: {}. A save contains only the results completed so far.",
                stopping.join(", ")
            ));
        }
        let cancel = (Answer::Cancel, PromptButton::cancel("Cancel"));
        Some(if unsaved {
            Self {
                title: format!("Save your changes before you {action}?"),
                detail: detail.join("\n\n"),
                answers: vec![
                    (Answer::Save, PromptButton::ok("Save…")),
                    (Answer::Discard, PromptButton::new("Discard")),
                    cancel,
                ],
            }
        } else {
            Self {
                title: format!("Stop running work and {action}?"),
                detail: detail.join("\n\n"),
                answers: vec![
                    (Answer::Discard, PromptButton::ok("Stop and continue")),
                    cancel,
                ],
            }
        })
    }
}

/// One running calculation, import or acquisition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ActiveJob {
    pub name: &'static str,
    /// Blocks edits and Assistant actions that need settled processing.
    pub foreground: bool,
    /// Stopping it loses results; display refreshes can simply run again.
    pub produces_results: bool,
}

pub(crate) fn job_names(jobs: &[ActiveJob]) -> String {
    jobs.iter()
        .map(|job| job.name)
        .collect::<Vec<_>>()
        .join(", ")
}

impl StudioApp {
    /// Everything that can still change the analysis. Restart requires this to
    /// be empty; closing asks about the entries that produce results.
    pub(crate) fn active_jobs(&self) -> Vec<ActiveJob> {
        let foreground = [
            ("Import", self.catalog.scanning, true),
            ("Folder check", self.verify_running, false),
            ("Spectrum processing", self.load_running, false),
            ("Comparison", self.comparison.running, false),
            ("Publication samples", self.composer_running, false),
            ("Series overview", self.operando_running, false),
            ("Merge", self.merge_running, true),
            ("Fit", self.fit_running, true),
            ("FEFF calculation", self.feff_running, true),
            ("Batch fit", self.batch_running, true),
            ("Linear combination fit", self.lcf_running, true),
        ];
        let background = [
            ("Live acquisition", self.live.is_active(), true),
            ("Series measurement", self.measurements.is_active(), true),
            ("Series fit", self.series_fits.is_active(), true),
            ("Peak fit", self.peaks.busy, true),
            ("Normalization", self.normalization.is_active(), true),
            (
                "Fluorescence correction",
                self.fluorescence.is_active(),
                true,
            ),
            ("Wavelet transform", self.wavelet.is_active(), true),
            ("RMC", self.rmc.is_active(), true),
            ("MCR", self.analysis.mcr_cancel.is_some(), true),
            (
                "Collection analysis",
                self.analysis.collection_loading,
                true,
            ),
            ("Report export", self.publish.running, true),
            ("Structure search", self.structure.search_running, false),
            ("Structure download", self.structure.fetch_running, false),
        ];
        foreground
            .into_iter()
            .map(|job| (job, true))
            .chain(background.into_iter().map(|job| (job, false)))
            .filter(|((_, running, _), _)| *running)
            .map(|((name, _, produces_results), foreground)| ActiveJob {
                name,
                foreground,
                produces_results,
            })
            .collect()
    }

    pub(crate) fn has_unsaved_work(&self) -> bool {
        self.saving.unsaved
            || self.assistant_history_revision != self.assistant_history_saved_revision
    }

    /// Treat the current state as the content of the opened or new project.
    pub(crate) fn mark_saved(&mut self) {
        self.saving.saved = Some(SavedRevision::of(self.project_file()));
        self.saving.unsaved = false;
    }

    /// Recovered work belongs to no saved project yet.
    pub(crate) fn mark_unsaved(&mut self) {
        self.saving.saved = None;
        self.saving.unsaved = true;
    }

    /// Follow every notified change. Once work is known to be unsaved, the
    /// answer stays valid until a save, an undo or an exact check before leaving.
    pub(crate) fn note_change(&mut self, cx: &mut Context<Self>) {
        if !self.saving.unsaved {
            self.check_unsaved(cx);
        }
    }

    /// Compare with the saved revision after a quiet period, off the UI thread.
    pub(crate) fn check_unsaved(&mut self, cx: &mut Context<Self>) {
        if self.saving.checking {
            self.saving.check_again = true;
            return;
        }
        self.saving.checking = true;
        cx.spawn(async move |this, cx| {
            loop {
                // A large project is compared less often, never continuously.
                let Ok(delay) =
                    this.read_with(cx, |app, _| CHECK_DELAY.max(app.saving.check_cost * 5))
                else {
                    return;
                };
                cx.background_executor().timer(delay).await;
                let started = Instant::now();
                let Ok((project, saved, generation)) = this.update(cx, |app, _| {
                    app.saving.check_again = false;
                    (
                        app.project_file(),
                        app.saving.saved.clone(),
                        app.project_generation,
                    )
                }) else {
                    return;
                };
                let baseline = saved.clone();
                let unsaved = cx
                    .background_spawn(
                        async move { SaveState::differs(&baseline, project.revision()) },
                    )
                    .await;
                let again = this
                    .update(cx, |app, cx| {
                        app.saving.check_cost = started.elapsed();
                        let same_baseline = match (&app.saving.saved, &saved) {
                            (Some(now), Some(then)) => Arc::ptr_eq(&now.0, &then.0),
                            (None, None) => true,
                            _ => false,
                        };
                        if !same_baseline || app.project_generation != generation {
                            return true; // Saved or replaced meanwhile.
                        }
                        if app.saving.unsaved != unsaved {
                            app.saving.unsaved = unsaved;
                            cx.notify();
                        }
                        app.saving.checking = app.saving.check_again && !unsaved;
                        app.saving.checking
                    })
                    .unwrap_or(false);
                if !again {
                    return;
                }
            }
        })
        .detach();
    }

    /// Route native file requests in the existing analysis window. Accumulate
    /// additional Finder events until the active save decision finishes.
    pub(crate) fn open_paths_from_desktop(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if let Some(Leave::Desktop(queued)) = self
            .saving
            .deciding
            .as_mut()
            .or(self.saving.after_save.as_mut())
        {
            queued.extend(paths);
            *queued = crate::desktop_open::unique_paths(std::mem::take(queued));
            return;
        }
        if !self.updates.is_installing()
            && let [path] = paths.as_slice()
            && crate::project::is_project(path)
            && !path.is_dir()
        {
            self.request_leave(Leave::Desktop(paths), cx);
        } else {
            self.route_paths(paths, true, cx);
        }
    }

    pub(crate) fn request_quit(&mut self, cx: &mut Context<Self>) {
        self.request_leave(Leave::Quit, cx);
    }

    /// Compare the exact current state with the saved project, then continue or
    /// offer Save, Discard and Cancel. Nothing is replaced before the answer.
    pub(crate) fn request_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        self.decide_leave(leave, false, cx);
    }

    fn decide_leave(&mut self, leave: Leave, stopping_accepted: bool, cx: &mut Context<Self>) {
        if self.saving.deciding.is_some() {
            return;
        }
        if self.project_saving {
            self.status = format!("Will {} after the save finishes.", leave.action()).into();
            self.saving.after_save = Some(leave);
            cx.notify();
            return;
        }
        self.saving.deciding = Some(leave);
        let project = self.project_file();
        let saved = self.saving.saved.clone();
        let main = self.main_window;
        cx.spawn(async move |this, cx| {
            let (revision, changed) = cx
                .background_spawn(async move {
                    let revision = project.revision();
                    (revision, SaveState::differs(&saved, revision))
                })
                .await;
            let Ok(question) = this.update(cx, |app, cx| {
                if app.saving.unsaved != changed {
                    app.saving.unsaved = changed;
                    cx.notify();
                }
                let stopping: Vec<_> = app
                    .active_jobs()
                    .into_iter()
                    .filter(|job| job.produces_results && !stopping_accepted)
                    .map(|job| job.name)
                    .collect();
                let leave = app.saving.deciding.as_ref()?;
                let question = Question::new(leave, app.has_unsaved_work(), &stopping);
                if question.is_none() {
                    let leave = app.saving.deciding.take()?;
                    app.perform_leave(leave, Some(revision), cx);
                }
                question
            }) else {
                return;
            };
            let Some(Question {
                title,
                detail,
                answers,
            }) = question
            else {
                return;
            };
            let buttons: Vec<_> = answers.iter().map(|(_, button)| button.clone()).collect();
            let choice = main.update(cx, |_, window, cx| {
                window.activate_window();
                window.prompt(PromptLevel::Warning, &title, Some(&detail), &buttons, cx)
            });
            let answer = match choice {
                Ok(choice) => choice
                    .await
                    .ok()
                    .and_then(|index| answers.get(index).map(|(answer, _)| *answer))
                    .unwrap_or(Answer::Cancel),
                Err(_) => Answer::Cancel,
            };
            this.update(cx, |app, cx| {
                let Some(leave) = app.saving.deciding.take() else {
                    return;
                };
                match answer {
                    Answer::Save => app.save_project_then(Some(leave), cx),
                    Answer::Discard => app.perform_leave(leave, None, cx),
                    Answer::Cancel => {
                        app.status = "Cancelled. The current analysis is unchanged.".into()
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `approved` is the saved revision being left behind, or `None` when the
    /// user chose to discard whatever is present.
    fn perform_leave(&mut self, leave: Leave, approved: Option<u64>, cx: &mut Context<Self>) {
        match leave {
            Leave::Quit => {
                self.close_assistant_session(cx);
                cx.quit();
            }
            Leave::Close => {
                self.close_assistant_session(cx);
                let main = self.main_window;
                cx.defer(move |cx| {
                    let _ = main.update(cx, |_, window, _| window.remove_window());
                });
            }
            Leave::CopperExample => self.load_copper_series(approved, cx),
            Leave::Desktop(mut paths) => {
                if paths.len() == 1 {
                    self.load_approved_project(paths.remove(0), None, approved, cx);
                } else {
                    self.route_paths(paths, true, cx);
                }
            }
            Leave::Open { path, data } => self.load_approved_project(path, data, approved, cx),
            Leave::Recover(index) => self.use_measurement_recovery(index, false, approved, cx),
        }
    }

    /// Reserve saving before the location dialog opens, so an update, another
    /// save or a close request cannot start in between. The project is captured
    /// only after a location is chosen and contains everything completed by then.
    pub(crate) fn save_project_then(&mut self, leave: Option<Leave>, cx: &mut Context<Self>) {
        if self.project_saving {
            return;
        }
        if let Some(reason) = self.save_blocked() {
            self.set_status(StatusKind::Error, reason);
            cx.notify();
            return;
        }
        self.project_saving = true;
        self.saving.after_save = leave;
        let generation = self.project_generation;
        let folder = self
            .project_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.source_dir.clone())
            .or_else(|| self.spectrum_file_folder())
            .or_else(crate::settings::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let name = self
            .project_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or("project.rxs".into());
        let choice = cx.prompt_for_new_path(&folder, Some(&name));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let chosen = match choice.await {
                Ok(Ok(path)) => Ok(path),
                Ok(Err(error)) => Err(format!("Cannot choose a save location: {error}")),
                Err(_) => Ok(None),
            };
            let Ok(Some((path, project))) =
                this.update(cx, |app, cx| app.capture_for_save(chosen, generation, cx))
            else {
                return;
            };
            let history_revision = this
                .read_with(cx, |app, _| app.assistant_history_revision)
                .unwrap_or(0);
            let saved_measurements: std::collections::BTreeSet<_> = project
                .series_measurements
                .runs
                .iter()
                .filter(|r| r.complete && !r.cancelled)
                .map(|r| r.id.clone())
                .collect();
            let target = path.clone();
            let result = cx
                .background_spawn(async move {
                    let header =
                        crate::project::save_with_storage(&target, &project, project.data_storage)?;
                    crate::series_measurements::recovery::acknowledge_saved(&project);
                    Ok::<_, String>((header, project.revision()))
                })
                .await;
            // Work may have finished while the file was written. Compare again
            // before claiming that everything on screen is saved.
            let later = match (&result, this.update(cx, |app, _| app.project_file())) {
                (Ok((_, revision)), Ok(current)) => {
                    let revision = *revision;
                    cx.background_spawn(async move { current.revision() != revision })
                        .await
                }
                _ => false,
            };
            this.update(cx, |app, cx| {
                app.project_saving = false;
                let leave = app.saving.after_save.take();
                let same_project = app.project_generation == generation;
                match result {
                    Ok((header, revision)) => {
                        if same_project {
                            app.measurements.acknowledge_saved(&saved_measurements);
                            app.project_path = Some(path.clone());
                            app.project_header = Some(header);
                            app.saving.saved = Some(SavedRevision::known(revision));
                            app.saving.unsaved = later;
                            app.assistant_history_saved_revision = history_revision;
                            if app.assistant_history_revision == history_revision {
                                app.assistant_history.limit =
                                    Some(app.structure.settings.assistant_history_limit);
                                app.assistant_history.prune_for_save();
                            }
                        }
                        let newer = if same_project && app.has_unsaved_work() {
                            " · newer changes are not saved yet"
                        } else {
                            ""
                        };
                        app.set_status(
                            StatusKind::Success,
                            format!("Saved {}{newer}", path.display()),
                        );
                        app.remember_project(path);
                        if let Some(leave) = leave.filter(|_| same_project) {
                            app.decide_leave(leave, true, cx);
                        }
                    }
                    Err(error) => {
                        app.set_status(StatusKind::Error, format!("Save failed: {error}"));
                        app.record_job_error("save project", error);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_blocked(&self) -> Option<&'static str> {
        (self.project_storage == crate::project::DataStorage::Embedded && self.catalog.scanning)
            .then_some("Wait for the folder scan to finish before embedding all imported data.")
    }

    /// Snapshot the chosen project, or release the reservation without writing.
    fn capture_for_save(
        &mut self,
        chosen: Result<Option<PathBuf>, String>,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Option<(PathBuf, ProjectFile)> {
        let refused = match &chosen {
            Err(error) => Some((StatusKind::Error, error.clone())),
            Ok(None) => Some((
                StatusKind::Info,
                "Save cancelled. Nothing was written.".into(),
            )),
            Ok(Some(_)) if self.project_generation != generation => Some((
                StatusKind::Error,
                "Another project was opened before a location was chosen. Nothing was written."
                    .into(),
            )),
            Ok(Some(_)) => self
                .save_blocked()
                .map(|reason| (StatusKind::Error, reason.into())),
        };
        cx.notify();
        if let Some((kind, message)) = refused {
            self.project_saving = false;
            self.saving.after_save = None;
            self.set_status(kind, message);
            return None;
        }
        let mut path = chosen.ok().flatten()?;
        if path.extension().is_none() {
            path.set_extension(crate::project::PROJECT_EXTENSION);
        }
        self.status = "Saving project…".into();
        Some((path, self.project_file()))
    }
}

/// Whether edits or results arrived after leaving `approved` was accepted.
/// `None` means the user chose to discard everything, including later changes.
pub(crate) async fn changed_since(
    this: &WeakEntity<StudioApp>,
    approved: Option<u64>,
    cx: &mut AsyncApp,
) -> bool {
    let Some(approved) = approved else {
        return false;
    };
    let Ok(project) = this.update(cx, |app, _| app.project_file()) else {
        return false;
    };
    cx.background_spawn(async move { project.revision() != approved })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(question: Option<Question>) -> Vec<Answer> {
        question
            .map(|q| q.answers.iter().map(|(answer, _)| *answer).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_clean_idle_project_leaves_without_a_question() {
        for leave in [Leave::Close, Leave::Quit, Leave::Recover(0)] {
            assert!(Question::new(&leave, false, &[]).is_none());
        }
    }

    #[test]
    fn unsaved_work_offers_save_discard_and_cancel_on_every_path() {
        let open = Leave::Open {
            path: "/data/next.rxs".into(),
            data: None,
        };
        for leave in [
            Leave::Close,
            Leave::Quit,
            open,
            Leave::Recover(0),
            Leave::CopperExample,
            Leave::Desktop(vec!["saved.rxs".into()]),
        ] {
            assert_eq!(
                answers(Question::new(&leave, true, &["Live acquisition"])),
                [Answer::Save, Answer::Discard, Answer::Cancel]
            );
        }
        let question = Question::new(&Leave::Quit, true, &["Live acquisition", "Fit"]).unwrap();
        assert!(question.detail.contains("Live acquisition, Fit"));
    }

    #[test]
    fn running_work_is_named_even_when_everything_is_saved() {
        let question = Question::new(&Leave::Close, false, &["Series fit"]);
        assert!(question.as_ref().unwrap().detail.contains("Series fit"));
        assert_eq!(answers(question), [Answer::Discard, Answer::Cancel]);
    }

    #[test]
    fn results_after_the_saved_snapshot_stay_unsaved() {
        let mut project = ProjectFile::default();
        let opened = Some(SavedRevision::of(project.clone()));
        assert!(!SaveState::differs(&opened, project.revision()));
        project.params.rbkg = Some(1.4);
        assert!(SaveState::differs(&opened, project.revision()));
        // Saving records the captured snapshot, not the state on screen.
        let saved = Some(SavedRevision::known(project.revision()));
        assert!(!SaveState::differs(&saved, project.revision()));
        project.derived.push(Default::default());
        assert!(SaveState::differs(&saved, project.revision()));
        // Recovered work has no saved project at all.
        assert!(SaveState::differs(&None, project.revision()));
    }
}
