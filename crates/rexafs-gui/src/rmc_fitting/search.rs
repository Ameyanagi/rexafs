//! Desktop search modes keep numerical sessions and checkpoints typed.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Rmc,
    Genetic,
    Hybrid,
}
impl Mode {
    pub const ALL: [Self; 3] = [Self::Rmc, Self::Genetic, Self::Hybrid];
    pub fn label(self) -> &'static str {
        match self {
            Self::Rmc => "RMC",
            Self::Genetic => "Genetic / EA",
            Self::Hybrid => "Hybrid EA–RMC",
        }
    }
}
/// The untagged RMC variant preserves the exact historical desktop JSON shape.
/// New evolutionary checkpoints carry an explicit wrapper and a full population.
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum Checkpoint {
    Rmc(RmcCheckpoint),
    Evolution { evolution: EvolutionCheckpoint },
}
// Serde's untagged Content buffer cannot deserialize ChaCha's u128 word
// position. Dispatch raw JSON, then let the typed checkpoint decode directly;
// floating-point spectra and the complete integer random-stream position survive.
impl<'de> Deserialize<'de> for Checkpoint {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let raw = Box::<serde_json::value::RawValue>::deserialize(deserializer)?;
        #[derive(Deserialize)]
        struct Tag {
            // Detect the wrapper without allocating another copy of the population.
            evolution: Option<serde::de::IgnoredAny>,
        }
        let tag: Tag = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        if tag.evolution.is_some() {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Wrapper {
                evolution: EvolutionCheckpoint,
            }
            let wrapper: Wrapper = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
            Ok(Self::Evolution {
                evolution: wrapper.evolution,
            })
        } else {
            serde_json::from_str(raw.get())
                .map(Self::Rmc)
                .map_err(D::Error::custom)
        }
    }
}
#[cfg(feature = "refeff-runner")]
pub(super) enum Session {
    Rmc(RmcSession),
    Evolution {
        session: EvolutionSession,
        initial: Arc<EnsembleState>,
    },
}
#[cfg(feature = "refeff-runner")]
impl Session {
    pub fn new(
        request: &Request,
        calculator: &mut PreparedRefeffCalculator,
        action: Action,
    ) -> Result<Self, RmcError> {
        if request.evolution.is_some() && request.settings.energy_refinement.is_some() {
            return Err(RmcError::Invalid(
                "Genetic and hybrid searches require fixed ΔE₀.".into(),
            ));
        }
        let gradient = match action {
            Action::Gradient { paths, starts, .. } | Action::SeedEvolution { paths, starts } => {
                if request.evolution.is_some() != matches!(action, Action::SeedEvolution { .. }) {
                    return Err(RmcError::Invalid(
                        "Choose Gradient fit for RMC or gradient seeding for a population.".into(),
                    ));
                }
                if let Action::Gradient { passes, .. } = action
                    && !GRADIENT_PASSES.contains(&passes)
                {
                    return Err(RmcError::Invalid(
                        "Choose Off, 4 or 32 structure passes.".into(),
                    ));
                }
                if request.problem.structures.len() != 1
                    || request.problem.datasets.len() != 1
                    || request.problem.datasets[0]
                        .refeff
                        .as_ref()
                        .unwrap_or(&request.calculator)
                        .polarization
                        .is_some()
                {
                    return Err(RmcError::Invalid(
                        "Gradient fitting requires one structure and one unpolarized spectrum."
                            .into(),
                    ));
                }
                let mut settings = GradientSettings {
                    paths,
                    ..Default::default()
                };
                match starts {
                    1 => {}
                    8 | 32 => settings.jitter = 0.015,
                    _ => {
                        return Err(RmcError::Invalid(
                            "Choose 1, 8 or 32 gradient starts.".into(),
                        ));
                    }
                }
                Some((
                    settings,
                    starts,
                    request.structural.as_ref().map(|s| s.range),
                ))
            }
            Action::Preview | Action::Optimize => None,
        };
        let mut baseline = RmcSession::new(&request.problem, &request.settings, calculator)?;
        Ok(if let Some(settings) = &request.evolution {
            let initial = Arc::new(baseline.initial().clone());
            let session = if let Some((options, starts, shell)) = gradient {
                EvolutionSession::new_with_gradient(
                    &baseline, settings, &options, starts, shell, calculator,
                )?
            } else {
                EvolutionSession::new(&request.problem, &request.settings, settings, calculator)?
            };
            Self::Evolution { session, initial }
        } else {
            if let (Some((options, starts, shell)), Action::Gradient { passes, .. }) =
                (gradient, action)
            {
                if passes > 0 {
                    // The desktop shows shell statistics across independent starts.
                    let shell = if starts == 1 { None } else { shell };
                    baseline
                        .initialize_refined_gradient(&options, calculator, starts, shell, passes)?;
                } else if starts == 1 {
                    baseline.initialize_gradient(&options, calculator)?;
                } else {
                    baseline.initialize_gradient_ensemble(&options, calculator, starts, shell)?;
                }
            }
            Self::Rmc(baseline)
        })
    }
    pub fn resume(
        saved: SavedRun,
        calculator: &mut PreparedRefeffCalculator,
    ) -> Result<Self, RmcError> {
        if let Some(version) = saved.incompatible_refeff() {
            return Err(RmcError::Invalid(format!(
                "This run used ReFEFF {version}. Use the original app version to resume or refine it."
            )));
        }
        // A live session needs mutable state. Move a uniquely owned snapshot
        // and copy only when another owner retains the recovery checkpoint.
        Ok(match Arc::unwrap_or_clone(saved.checkpoint) {
            Checkpoint::Rmc(cp) => Self::Rmc(RmcSession::resume(cp, calculator)?),
            Checkpoint::Evolution { evolution } => {
                let baseline =
                    RmcSession::new(&saved.request.problem, &saved.request.settings, calculator)?;
                if baseline.initial() != saved.progress.initial.as_ref() {
                    return Err(RmcError::Invalid(
                        "Saved initial evolutionary spectrum differs from its backend.".into(),
                    ));
                }
                Self::Evolution {
                    session: EvolutionSession::resume(evolution, calculator)?,
                    initial: saved.progress.initial,
                }
            }
        })
    }
    pub fn initial(&self) -> &EnsembleState {
        match self {
            Self::Rmc(s) => s.initial(),
            Self::Evolution { initial, .. } => initial,
        }
    }
    pub fn current(&self) -> &EnsembleState {
        match self {
            Self::Rmc(s) => s.current(),
            Self::Evolution { session, .. } => session.best(),
        }
    }
    pub fn best(&self) -> &EnsembleState {
        match self {
            Self::Rmc(s) => s.best(),
            Self::Evolution { session, .. } => session.best(),
        }
    }
    pub fn completed(&self) -> usize {
        match self {
            Self::Rmc(s) => s.completed(),
            Self::Evolution { session, .. } => session.completed(),
        }
    }
    pub fn history(&self) -> &[SessionStep] {
        match self {
            Self::Rmc(s) => s.history(),
            _ => &[],
        }
    }
    pub fn evolution_history(&self) -> &[EvolutionGeneration] {
        match self {
            Self::Evolution { session, .. } => session.history(),
            _ => &[],
        }
    }
    pub fn local_attempts(&self) -> usize {
        match self {
            Self::Evolution { session, .. } => session.local_completed(),
            _ => 0,
        }
    }
    pub fn adaptation(&self) -> &StepAdaptationState {
        match self {
            Self::Rmc(s) => s.adaptation(),
            Self::Evolution { session, .. } => session.adaptation(),
        }
    }
    pub fn stop_reason(&self) -> Option<StopReason> {
        match self {
            Self::Rmc(s) => s.stop_reason(),
            _ => None,
        }
    }
    pub fn version(&self) -> u32 {
        match self {
            Self::Rmc(_) => 1,
            _ => 2,
        }
    }
    pub fn checkpoint(&self) -> Checkpoint {
        match self {
            Self::Rmc(s) => Checkpoint::Rmc(s.checkpoint()),
            Self::Evolution { session, .. } => Checkpoint::Evolution {
                evolution: session.checkpoint(),
            },
        }
    }
    pub fn set_step_limit(&mut self, total: usize) -> Result<(), RmcError> {
        match self {
            Self::Rmc(s) => s.set_step_limit(total),
            Self::Evolution { session, .. } => session.set_generation_limit(total),
        }
    }
    /// Returns accepted/rejected local counts; a generation is never an MC attempt.
    pub fn step(
        &mut self,
        calculator: &mut PreparedRefeffCalculator,
    ) -> Result<Option<(usize, usize)>, RmcError> {
        match self {
            Self::Rmc(s) => Ok(s
                .step(calculator)?
                .map(|s| (usize::from(s.accepted), usize::from(s.constraint_rejected)))),
            Self::Evolution { session, .. } => Ok(session
                .step_with_gradient(calculator)?
                .map(|s| (s.local_accepted, s.local_constraint_rejected))),
        }
    }
    pub fn refine_best_with_progress<F>(
        &self,
        settings: &LocalRefinementSettings,
        calculator: &mut PreparedRefeffCalculator,
        progress: F,
    ) -> Result<LocalRefinementResult, RmcError>
    where
        F: FnMut(&LocalRefinementProgress) -> std::ops::ControlFlow<()>,
    {
        match self {
            Self::Rmc(s) => s.refine_best_with_progress(settings, calculator, progress),
            Self::Evolution { session, .. } => {
                session.refine_best_with_progress(settings, calculator, progress)
            }
        }
    }
}
