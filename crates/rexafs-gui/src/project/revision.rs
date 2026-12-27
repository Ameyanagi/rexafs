//! In-memory identity of the analysis a project file would record.
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;

use serde::Serialize;

use super::ProjectFile;

struct RevisionHasher(DefaultHasher);

impl std::io::Write for RevisionHasher {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl RevisionHasher {
    fn add(&mut self, value: &impl Serialize) {
        // A section that cannot be serialized cannot be saved either; the save
        // reports that error. Here it only contributes the part written so far.
        let _ = serde_json::to_writer(&mut *self, value);
        self.0.write_u8(0);
    }
}

impl ProjectFile {
    /// Hash the settings, inputs and results that a save would preserve.
    ///
    /// Two snapshots from one session with equal revisions hold the same
    /// analysis. The value is not stored in projects and must not be compared
    /// between application versions. Serializing every retained array is
    /// expensive, so call this on a background thread for a loaded project.
    ///
    /// Navigation (current group, marks) and records that opening a project
    /// recreates (parser evidence, import receipts, automatic colors, source
    /// identities) are excluded. Otherwise viewing data would look like work.
    /// Assistant conversations have their own saved revision.
    pub(crate) fn revision(&self) -> u64 {
        // Destructure so that a new persisted field needs an explicit decision.
        let Self {
            normalizations,
            wavelets,
            peak_fits,
            series_measurements,
            lcf_series_analysis,
            pca_analysis,
            lcf_analysis,
            mcr_analysis,
            parser_evidence: _,
            imports,
            import_history,
            source_groups,
            group_state,
            header: _,
            version: _,
            source_dir,
            spectrum_file,
            params,
            overrides,
            fit_paths,
            fit_vars,
            fit_ranges,
            fit_mode,
            rmc,
            feff_workspace,
            derived,
            active_derived: _,
            fit_history,
            fit_results,
            current_fit: _,
            current_fit_needs_update: _,
            joint,
            publication,
            assistant: _,
            extensions,
            embedded: _,
            raw_files,
            catalog,
            origin: _,
            source_origins: _,
            data_storage: _,
        } = self;
        let mut hash = RevisionHasher(DefaultHasher::new());
        hash.add(&(normalizations, wavelets, peak_fits, series_measurements));
        hash.add(&(
            lcf_series_analysis,
            pca_analysis,
            lcf_analysis,
            mcr_analysis,
        ));
        hash.add(imports);
        hash.add(&(params, fit_paths, fit_vars, fit_ranges, fit_mode));
        hash.add(&(rmc, feff_workspace, derived, fit_history, fit_results));
        hash.add(&(joint, publication, extensions));
        // Overrides can move from "waiting for the folder scan" to "resolved"
        // without changing. Compare them by path, independent of that state.
        let overrides: BTreeMap<_, _> = overrides.iter().map(|o| (&o.path, &o.params)).collect();
        hash.add(&overrides.into_iter().collect::<Vec<_>>());
        let colors: Vec<_> = group_state
            .colors
            .iter()
            .filter(|(id, color)| usize::from(**color) != crate::app::group_rows::color_index(id))
            .collect();
        hash.add(&(
            &group_state.excluded,
            &group_state.labels,
            colors,
            &group_state.plot_colors.iter().collect::<Vec<_>>(),
            &group_state.frozen,
        ));
        // Importing a removed file again gives it a second identity.
        let excluded: BTreeSet<_> = source_groups
            .iter()
            .filter(|s| group_state.excluded.contains(&s.id))
            .map(|s| &s.path)
            .collect();
        let reimported: BTreeSet<_> = source_groups
            .iter()
            .filter(|s| excluded.contains(&s.path) && !group_state.excluded.contains(&s.id))
            .map(|s| &s.id)
            .collect();
        hash.add(&reimported);
        // An open folder is walked again on open, so new files in it are not
        // unsaved work. Without a folder, the explicit file list is the source.
        hash.add(source_dir);
        if source_dir.is_none() {
            let mut files: BTreeSet<_> = raw_files.iter().cloned().collect();
            if let Some(index) = catalog {
                files.extend(
                    index
                        .metas
                        .iter()
                        .zip(index.names.iter())
                        .map(|(meta, name)| {
                            Path::new(index.dirs[meta.dir as usize].as_ref()).join(name)
                        }),
                );
            }
            // A standalone source may be the only file in a Finder request.
            // Selecting a derived group, however, just displays its own source.
            if let Some(path) = spectrum_file
                && !files.contains(path)
                && !derived
                    .iter()
                    .any(|group| group.source.as_ref() == Some(path))
            {
                files.insert(path.clone());
            }
            hash.add(&files);
        }
        let awaiting_review: BTreeSet<_> = import_history
            .iter()
            .flat_map(|batch| &batch.sources)
            .filter(|(_, outcome)| outcome.pending.is_some())
            .map(|(path, _)| path)
            .collect();
        hash.add(&awaiting_review);
        hash.0.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group_identity::{GroupId, SourceGroup};
    use crate::params::{DerivedSpectrum, PipelineParams};
    use crate::project::{DataStorage, ParamOverride};

    fn fixture() -> ProjectFile {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/projects/data/cu_150k.xmu");
        ProjectFile {
            raw_files: vec![path.canonicalize().unwrap()],
            derived: vec![DerivedSpectrum {
                id: 1,
                group_id: Some(GroupId::new_result()),
                energy: vec![1., 2., 3.],
                mu: vec![0.1, 0.2, 0.3],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn settings_inputs_and_results_change_the_revision() {
        let project = fixture();
        let clean = project.revision();
        assert_eq!(clean, project.clone().revision());
        type Edit = fn(&mut ProjectFile);
        let edits: [(&str, Edit); 9] = [
            ("processing", |p| p.params.rbkg = Some(1.3)),
            ("fit range", |p| p.fit_ranges.kmax += 1.),
            ("new result", |p| p.derived.push(Default::default())),
            ("standalone file", |p| {
                p.spectrum_file = Some("/data/standalone.dat".into())
            }),
            ("fit curves", |p| {
                p.fit_results.insert(1, Default::default());
            }),
            ("result data", |p| p.derived[0].mu[1] = 0.25),
            ("imported file", |p| {
                p.raw_files.push("/data/new.dat".into())
            }),
            ("removed group", |p| {
                p.group_state.excluded.insert(GroupId::new_result());
            }),
            ("override", |p| {
                p.overrides.push(ParamOverride {
                    path: p.raw_files[0].clone(),
                    params: PipelineParams::default(),
                })
            }),
        ];
        for (name, edit) in edits {
            let mut changed = project.clone();
            edit(&mut changed);
            assert_ne!(changed.revision(), clean, "{name}");
        }
    }

    #[test]
    fn navigation_and_reopening_side_effects_are_not_unsaved_work() {
        let mut project = fixture();
        let file = project.raw_files[0].clone();
        let entry = |path: &Path| ParamOverride {
            path: path.into(),
            params: PipelineParams::default(),
        };
        project.overrides = vec![entry(Path::new("/data/b.dat")), entry(&file)];
        let clean = project.revision();
        let id = project.derived[0].group_id.clone().unwrap();
        project.spectrum_file = Some(file.clone());
        project.active_derived = Some(1);
        project.group_state.current = Some(id.clone());
        project.group_state.marked.insert(id.clone());
        let color = crate::app::group_rows::color_index(&id) as u8;
        project.group_state.colors.insert(id.clone(), color);
        // The folder scan resolves waiting overrides in a different order.
        project.overrides.reverse();
        // The scanned catalog then lists the file recorded in the project.
        let mut catalog = crate::catalog::Catalog::default();
        catalog.extend(vec![crate::catalog::FileMeta {
            dir: file.parent().unwrap().to_string_lossy().as_ref().into(),
            name: file.file_name().unwrap().to_string_lossy().as_ref().into(),
            size: 0,
        }]);
        project.catalog = Some(std::sync::Arc::new(catalog.index_parts()));
        assert_eq!(project.revision(), clean);
        // A color chosen by the user is work.
        project.group_state.colors.insert(id, (color + 1) % 8);
        assert_ne!(project.revision(), clean);
    }

    #[test]
    fn importing_a_removed_file_again_is_unsaved_work() {
        let mut project = fixture();
        let source = |channel| SourceGroup {
            id: GroupId::source(Path::new("/data/a.dat"), channel),
            path: "/data/a.dat".into(),
            channel,
        };
        let removed = source(crate::params::DetectionMode::Auto);
        project.group_state.excluded.insert(removed.id.clone());
        project.source_groups = vec![removed];
        let clean = project.revision();
        project
            .source_groups
            .push(source(crate::params::DetectionMode::Reference));
        assert_ne!(project.revision(), clean);
    }

    #[test]
    fn revision_survives_save_and_reopen_in_one_session() {
        let project = fixture();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("saved.rxs");
        crate::project::save_with_storage(&path, &project, DataStorage::Paths).unwrap();
        let reopened = crate::project::load(&path).unwrap();
        assert_eq!(reopened.derived[0].mu, project.derived[0].mu);
        assert_eq!(reopened.revision(), project.revision());
    }
}
