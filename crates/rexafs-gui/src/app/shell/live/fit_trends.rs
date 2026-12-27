//! Live fit expressions share Series covariance propagation and retained fits.
use super::*;
use crate::series_fits::{FitSummary, FitTrend};
use gpui::AnyElement;

/// Identifies the active Live session and EXAFS model that own cached trend
/// summaries. Switching sessions or models releases prior summaries so an older
/// model cannot validate expressions or leak into a new session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FitTrendScope {
    session_id: crate::group_identity::GroupId,
    model_digest: String,
}

impl FitTrendScope {
    pub(super) fn from_session(session: &LiveSession) -> Option<Self> {
        let model = session.config.exafs.as_ref()?;
        Some(Self::new(session.config.id.clone(), model))
    }

    pub(super) fn new(session_id: crate::group_identity::GroupId, model: &ExafsRecipe) -> Self {
        use sha2::{Digest, Sha256};
        let bytes = serde_json::to_vec(model).unwrap_or_default();
        let model_digest = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Self {
            session_id,
            model_digest,
        }
    }
}

/// Session- and model-scoped cache of retained EXAFS fit summaries.
#[derive(Default)]
pub(super) struct FitTrendCache {
    scope: Option<FitTrendScope>,
    entries: BTreeMap<String, Arc<Result<FitSummary, String>>>,
}

impl FitTrendCache {
    /// Session recipes are immutable after attachment. Reuse the identity
    /// computed at attachment instead of serializing frozen paths per frame.
    pub(super) fn scope(&self) -> Option<&FitTrendScope> {
        self.scope.as_ref()
    }

    pub(super) fn clear(&mut self) {
        self.scope = None;
        self.entries.clear();
    }

    /// Release cached summaries whenever the active session or EXAFS model changes.
    pub(super) fn sync_scope(&mut self, scope: Option<FitTrendScope>) {
        if self.scope != scope {
            self.entries.clear();
            self.scope = scope;
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn get(&self, digest: &str) -> Option<&Arc<Result<FitSummary, String>>> {
        self.entries.get(digest)
    }

    /// Merge newly loaded summaries only if the cache still belongs to `scope`.
    pub(super) fn merge(
        &mut self,
        scope: &FitTrendScope,
        new_entries: Vec<(String, Arc<Result<FitSummary, String>>)>,
    ) {
        if self.scope.as_ref() != Some(scope) {
            return;
        }
        for (key, summary) in new_entries {
            self.entries.entry(key).or_insert(summary);
        }
    }

    /// Validate a user expression strictly against summaries from the active
    /// session and EXAFS model.
    pub(super) fn validate_trend(&self, scope: Option<&FitTrendScope>, trend: &FitTrend) -> bool {
        let Some(scope) = scope else {
            return false;
        };
        if self.scope.as_ref() != Some(scope) {
            return false;
        }
        self.entries
            .values()
            .filter_map(|s| s.as_ref().as_ref().ok())
            .any(|s| s.estimate(trend).is_some())
    }
}

pub(super) enum TrendRowInput {
    Cached(Arc<Result<FitSummary, String>>),
    Uncached(ExafsRow),
}

/// Collect only the displayed channel rows up to `current.key`, reusing
/// `Arc`-shared summaries for cached rows and cloning only uncached rows.
pub(super) fn prepare_inputs(
    history: &[ExafsRow],
    current: &ExafsRow,
    cache: &FitTrendCache,
) -> (Vec<TrendRowInput>, bool) {
    let mut inputs = Vec::new();
    let mut needs_load = false;
    for row in history.iter().filter(|r| r.channel == current.channel) {
        if let Some(summary) = cache.get(&row.artifact_digest) {
            inputs.push(TrendRowInput::Cached(Arc::clone(summary)));
        } else {
            needs_load = true;
            inputs.push(TrendRowInput::Uncached(row.clone()));
        }
        if row.key == current.key {
            break;
        }
    }
    (inputs, needs_load)
}

/// Evaluate trend estimates from prepared inputs, loading only uncached rows
/// and returning newly computed summaries to merge into [`FitTrendCache`].
pub(super) fn evaluate_inputs(
    inputs: Vec<TrendRowInput>,
    model: Option<&ExafsRecipe>,
    directory: Option<&std::path::Path>,
    trend: &FitTrend,
) -> (
    Vec<(Option<f64>, Option<crate::fit_details::Estimate>)>,
    Vec<(String, Arc<Result<FitSummary, String>>)>,
) {
    let mut paths: Option<Result<Vec<crate::fitting::FitPathSpec>, String>> = None;
    let mut loaded: BTreeMap<String, Arc<Result<FitSummary, String>>> = BTreeMap::new();
    let mut new_entries = Vec::new();
    let mut values = Vec::with_capacity(inputs.len());
    for input in inputs {
        let summary = match input {
            TrendRowInput::Cached(summary) => summary,
            TrendRowInput::Uncached(row) => {
                if let Some(existing) = loaded.get(&row.artifact_digest) {
                    Arc::clone(existing)
                } else {
                    let paths = paths.get_or_insert_with(|| match (model, directory) {
                        (Some(model), Some(dir)) => model.materialize_paths(dir),
                        _ => Err("EXAFS model unavailable".into()),
                    });
                    let summary = Arc::new((|| {
                        let r = read_exafs(&row)?.result?;
                        let paths = paths.as_ref().map_err(Clone::clone)?;
                        Ok(FitSummary {
                            variables: r.variables.clone(),
                            varying_names: r.varying_names.clone(),
                            covariance: r.covariance.clone(),
                            paths: crate::fit_details::snapshot(paths, &r),
                            r_factor: r.r_factor,
                            converged: row.converged,
                            notices: row.notices.clone(),
                        })
                    })());
                    loaded.insert(row.artifact_digest.clone(), Arc::clone(&summary));
                    new_entries.push((row.artifact_digest, Arc::clone(&summary)));
                    summary
                }
            }
        };
        let estimate = summary
            .as_ref()
            .as_ref()
            .ok()
            .filter(|s| s.converged)
            .and_then(|s| s.estimate(trend));
        values.push((Some((values.len() + 1) as f64), estimate));
    }
    (values, new_entries)
}

#[cfg(test)]
pub(super) fn estimates(
    history: &[ExafsRow],
    current: &ExafsRow,
    model: &ExafsRecipe,
    directory: &std::path::Path,
    trend: &FitTrend,
    scope: &FitTrendScope,
    cache: &mut FitTrendCache,
) -> Vec<(Option<f64>, Option<crate::fit_details::Estimate>)> {
    cache.sync_scope(Some(scope.clone()));
    let (inputs, needs_load) = prepare_inputs(history, current, cache);
    let (values, new_entries) = evaluate_inputs(
        inputs,
        needs_load.then_some(model),
        needs_load.then_some(directory),
        trend,
    );
    cache.merge(scope, new_entries);
    values
}

impl StudioApp {
    pub(super) fn live_fit_trend_choices(&self) -> Vec<FitTrend> {
        let Some(session) = self
            .live
            .session
            .and_then(|i| self.measurements.archive.live_sessions.get(i))
        else {
            return Vec::new();
        };
        session
            .config
            .exafs
            .as_ref()
            .map(crate::series_fits::default_trends)
            .unwrap_or_default()
            .into_iter()
            .chain(session.exafs_trends.clone())
            .collect()
    }
    pub(super) fn live_fit_trend_controls(
        &mut self,
        floating: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !matches!(self.live.display, LiveDisplay::ExafsK | LiveDisplay::ExafsR) {
            return div().into_any_element();
        }
        let t = self.theme;
        let choices = self.live_fit_trend_choices();
        let label = choices
            .get(self.live.fit_trend)
            .map(FitTrend::label)
            .unwrap_or_else(|| "Fit parameter".into());
        let mut view = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    self.live_selector(
                        "live-fit-trend",
                        "Parameter",
                        label,
                        LiveMenu::FitTrend,
                        floating,
                        cx,
                    )
                    .flex_1(),
                )
                .child(
                    ui::check(
                        &t,
                        "live-fit-errors",
                        "Error bars",
                        self.live.fit_trend_errors,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.live.fit_trend_errors = !app.live.fit_trend_errors;
                        app.live.plot_key.clear();
                        app.refresh_live_spectrum(cx);
                        cx.notify();
                    })),
                )
                .child(
                    button(&t, "live-fit-expression", "Expression…", false).on_click(cx.listener(
                        |app, _, _, cx| {
                            app.live.fit_trend_edit = !app.live.fit_trend_edit;
                            cx.notify();
                        },
                    )),
                ),
        );
        if let Some(estimate) = &self.live.fit_trend_estimate {
            view = view.child(
                div()
                    .font_family(crate::theme::MONO)
                    .text_size(px(12.))
                    .child(estimate.clone()),
            );
        }
        if self.live.fit_trend_edit {
            if self.live.fit_trend_fields.is_empty() {
                let selected = choices.get(self.live.fit_trend).or_else(|| choices.first());
                self.live.fit_trend_path = selected.and_then(|trend| trend.path).unwrap_or(0);
                for (name, value) in [
                    ("Live trend name", String::new()),
                    (
                        "Live expression",
                        selected.map(|t| t.expression.clone()).unwrap_or_default(),
                    ),
                    (
                        "Live trend unit",
                        selected.map(|t| t.unit.clone()).unwrap_or_default(),
                    ),
                ] {
                    self.live.fit_trend_fields.push(cx.new(|cx| {
                        let mut field = TextInput::new(name, value, t, cx);
                        field.set_accessible_name(name);
                        field
                    }));
                }
            }
            let path = self
                .live
                .session
                .and_then(|i| self.measurements.archive.live_sessions.get(i))
                .and_then(|s| s.config.exafs.as_ref())
                .and_then(|m| m.paths.get(self.live.fit_trend_path))
                .map(|(p, _)| p.label.clone())
                .unwrap_or_else(|| "Choose path".into());
            let field = |label, input: Entity<TextInput>| {
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.text_muted)
                            .child(label),
                    )
                    .child(input)
            };
            view = view.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .mt_1()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(field("Name", self.live.fit_trend_fields[0].clone()).flex_1())
                            .child(field("Unit", self.live.fit_trend_fields[2].clone()).w(px(64.))),
                    )
                    .child(field("Expression", self.live.fit_trend_fields[1].clone()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                self.live_selector(
                                    "live-fit-trend-path",
                                    "Path geometry",
                                    path,
                                    LiveMenu::FitTrendPath,
                                    floating,
                                    cx,
                                )
                                .min_w_0()
                                .flex_1(),
                            )
                            .child(button(&t, "live-cancel-fit-trend", "Cancel", false).on_click(
                                cx.listener(|app, _, _, cx| {
                                    app.live.fit_trend_edit = false;
                                    app.live.fit_trend_error.clear();
                                    cx.notify();
                                }),
                            ))
                            .child(button(&t, "live-add-fit-trend", "Add", true).on_click(
                                cx.listener(|app, _, _, cx| app.add_live_fit_trend(cx)),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.text_muted)
                            .child("Use model variables; reff and degen use this path. Unit labels do not convert values."),
                    )
                    .when(!self.live.fit_trend_error.is_empty(), |d| {
                        d.child(div().text_color(t.warn).child(self.live.fit_trend_error.clone()))
                    }),
            );
        }
        view.into_any_element()
    }
    fn add_live_fit_trend(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.live.session else {
            return;
        };
        let trend = FitTrend {
            name: self.live.fit_trend_fields[0].read(cx).text().trim().into(),
            expression: self.live.fit_trend_fields[1].read(cx).text().trim().into(),
            unit: self.live.fit_trend_fields[2].read(cx).text().trim().into(),
            path: Some(self.live.fit_trend_path),
        };
        let scope = FitTrendScope::from_session(&self.measurements.archive.live_sessions[index]);
        self.live.fit_trend_cache.sync_scope(scope.clone());
        if trend.name.is_empty()
            || trend.expression.is_empty()
            || !self
                .live
                .fit_trend_cache
                .validate_trend(scope.as_ref(), &trend)
        {
            self.live.fit_trend_error =
                "Enter a name and a valid expression for the selected path.".into();
            cx.notify();
            return;
        }
        self.live.fit_trend = self.live_fit_trend_choices().len();
        self.measurements.archive.live_sessions[index]
            .exafs_trends
            .push(trend);
        self.live.fit_trend_edit = false;
        self.live.fit_trend_error.clear();
        self.live.plot_key.clear();
        self.refresh_live_spectrum(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fitting::FitRanges, group_identity::GroupId};
    use rexafs::prelude::{FeffFitResult, FitVariable};
    #[test]
    fn live_trends_hold_the_cursor_keep_gaps_and_reuse_verified_summaries() {
        let tmp = tempfile::tempdir().unwrap();
        let model = ExafsRecipe {
            name: "test".into(),
            paths: vec![],
            variables: vec![],
            ranges: FitRanges::default(),
        };
        let trend = FitTrend {
            name: "twice a".into(),
            expression: "2*a".into(),
            unit: String::new(),
            path: None,
        };
        let rows: Vec<_> = (0..4)
            .map(|i| {
                let mut result = FeffFitResult::default();
                result.variables.insert(
                    "a",
                    FitVariable {
                        value: i as f64,
                        vary: true,
                        ..Default::default()
                    },
                );
                result.varying_names = vec!["a".into()];
                result.covariance = Some(vec![vec![0.04]]);
                let group = GroupId::new_result();
                let key = format!("{i}");
                let record = crate::live::exafs::ExafsRecord {
                    key: key.clone(),
                    group: group.clone(),
                    label: key.clone(),
                    result: Ok(result),
                };
                let (artifact, artifact_digest) =
                    crate::analysis_store::retain(tmp.path(), &record).unwrap();
                ExafsRow {
                    key,
                    group,
                    source: Default::default(),
                    channel: "mu".into(),
                    label: i.to_string(),
                    artifact,
                    artifact_digest,
                    r_factor: Some(0.),
                    converged: i != 1,
                    notices: vec![],
                    error: None,
                }
            })
            .collect();
        let scope = FitTrendScope::new(GroupId::new_result(), &model);
        let mut cache = FitTrendCache::default();
        let values = estimates(
            &rows,
            &rows[2],
            &model,
            tmp.path(),
            &trend,
            &scope,
            &mut cache,
        );
        assert_eq!(values.len(), 3);
        assert!(values[1].1.is_none());
        assert!((values[2].1.as_ref().unwrap().stderr.unwrap() - 0.4).abs() < 1e-9);
        std::fs::remove_file(&rows[0].artifact).unwrap();
        let held = estimates(
            &rows,
            &rows[0],
            &model,
            tmp.path(),
            &trend,
            &scope,
            &mut cache,
        );
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].1.as_ref().unwrap().value, 0.);
    }

    #[test]
    fn switching_sessions_releases_old_summaries_and_isolates_expression_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let make_row = |var_name: &str, value: f64| {
            let mut result = FeffFitResult::default();
            result.variables.insert(
                var_name,
                FitVariable {
                    value,
                    vary: true,
                    ..Default::default()
                },
            );
            result.varying_names = vec![var_name.into()];
            result.covariance = Some(vec![vec![0.01]]);
            let group = GroupId::new_result();
            let key = format!("{var_name}-{value}");
            let record = crate::live::exafs::ExafsRecord {
                key: key.clone(),
                group: group.clone(),
                label: key.clone(),
                result: Ok(result),
            };
            let (artifact, artifact_digest) =
                crate::analysis_store::retain(tmp.path(), &record).unwrap();
            ExafsRow {
                key,
                group,
                source: Default::default(),
                channel: "mu".into(),
                label: var_name.into(),
                artifact,
                artifact_digest,
                r_factor: Some(0.),
                converged: true,
                notices: vec![],
                error: None,
            }
        };
        let model_a = ExafsRecipe {
            name: "session A".into(),
            paths: vec![],
            variables: vec![crate::fitting::FitVarSpec {
                name: "alpha".into(),
                value: 1.0,
                vary: true,
                min: None,
                max: None,
                expr: None,
            }],
            ranges: FitRanges::default(),
        };
        let model_b = ExafsRecipe {
            name: "session B".into(),
            paths: vec![],
            variables: vec![crate::fitting::FitVarSpec {
                name: "beta".into(),
                value: 2.0,
                vary: true,
                min: None,
                max: None,
                expr: None,
            }],
            ranges: FitRanges::default(),
        };
        let scope_a = FitTrendScope::new(GroupId::new_result(), &model_a);
        let scope_b = FitTrendScope::new(GroupId::new_result(), &model_b);
        let row_a = make_row("alpha", 1.5);
        let row_b = make_row("beta", 3.5);
        let trend_a = FitTrend {
            name: "twice alpha".into(),
            expression: "2*alpha".into(),
            unit: String::new(),
            path: None,
        };
        let trend_b = FitTrend {
            name: "twice beta".into(),
            expression: "2*beta".into(),
            unit: String::new(),
            path: None,
        };

        let mut cache = FitTrendCache::default();
        let vals_a = estimates(
            std::slice::from_ref(&row_a),
            &row_a,
            &model_a,
            tmp.path(),
            &trend_a,
            &scope_a,
            &mut cache,
        );
        assert_eq!(vals_a.len(), 1);
        assert_eq!(cache.len(), 1);
        assert!(cache.validate_trend(Some(&scope_a), &trend_a));
        assert!(!cache.validate_trend(Some(&scope_a), &trend_b));

        // Switching to session B must release session A's summaries immediately
        // and prevent session A's variables from validating in session B.
        let stale_entry = cache.get(&row_a.artifact_digest).cloned().unwrap();
        cache.sync_scope(Some(scope_b.clone()));
        assert_eq!(cache.len(), 0);
        assert!(!cache.validate_trend(Some(&scope_b), &trend_a));
        assert!(!cache.validate_trend(Some(&scope_a), &trend_a));

        // A late background merge from session A must be ignored under session B.
        cache.merge(&scope_a, vec![(row_a.artifact_digest.clone(), stale_entry)]);
        assert_eq!(cache.len(), 0);

        let vals_b = estimates(
            std::slice::from_ref(&row_b),
            &row_b,
            &model_b,
            tmp.path(),
            &trend_b,
            &scope_b,
            &mut cache,
        );
        assert_eq!(vals_b.len(), 1);
        assert_eq!(vals_b[0].1.as_ref().unwrap().value, 7.0);
        assert_eq!(cache.len(), 1);
        assert!(cache.validate_trend(Some(&scope_b), &trend_b));
        assert!(!cache.validate_trend(Some(&scope_b), &trend_a));
    }
}
