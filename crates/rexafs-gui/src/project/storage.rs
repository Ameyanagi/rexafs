//! Portable paths, source metadata, and lossless embedded input files.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::Component,
};

pub(super) const MAX_PROJECT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_RAW_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataStorage {
    /// Link spectra and retain the original bytes of available FEFF files.
    /// The linked spectra may change after saving. This is the historical archive
    /// default when the storage field is absent; the desktop save dialog chooses
    /// its default explicitly.
    #[default]
    Paths,
    /// Save losslessly compressed input bytes and verify them during extraction.
    /// Required inputs must be readable, with at most 1 GiB expanded in total.
    Embedded,
}

/// Provenance and portable source references written at the start of a project.
///
/// Source hashes describe bytes read at save time. They are enforced for
/// embedded payloads, but are not a live integrity check for linked files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectHeader {
    pub format: String,
    pub format_version: u32,
    pub software: String,
    pub software_version: String,
    pub created_utc: String,
    pub saved_utc: String,
    pub storage: DataStorage,
    pub path_base: String,
    pub files: Vec<SourceFile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceFile {
    pub path: PathBuf,
    pub kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_unix_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_header: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub header_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_path: Option<PathBuf>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Spectrum,
    Feff,
    /// Retained calculation inputs; never automatically added as catalog groups.
    AnalysisArtifact,
}

impl SourceKind {
    fn archive_root(self) -> &'static str {
        match self {
            Self::Spectrum => "raw",
            Self::Feff => "feff",
            Self::AnalysisArtifact => "analysis",
        }
    }
}

pub(super) fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
/// Reserve the exact base64 length before allocating the encoded payload.
pub(super) fn encode_payload(bytes: &[u8], remaining: &mut u64) -> Result<String, String> {
    *remaining = remaining
        .checked_sub((bytes.len() as u64).div_ceil(3) * 4)
        .ok_or(SIZE_ERROR)?;
    Ok(STANDARD.encode(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn absolute(path: &Path) -> Result<PathBuf, String> {
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => (),
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    Ok(out)
}
fn base(path: &Path) -> Result<PathBuf, String> {
    Ok(absolute(path)?
        .parent()
        .ok_or("Project has no parent directory")?
        .to_owned())
}
fn relative(path: &Path, base: &Path) -> Result<PathBuf, String> {
    let absolute = absolute(path)?;
    // Native dialogs can return a resolved directory while imported files use
    // an alias (for example /private/tmp versus /tmp on macOS). Compare both
    // locations consistently so saving beside the data still stores data/file.
    let source_location = resolved_location(&absolute);
    let base_location = resolved_location(base);
    let a: Vec<_> = source_location.components().collect();
    let b: Vec<_> = base_location.components().collect();
    if a.first() != b.first() {
        return Ok(absolute);
    } // Different Windows volumes.
    let shared = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in shared..b.len() {
        out.push("..");
    }
    for c in &a[shared..] {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    Ok(out)
}

pub(super) fn resolved_location(path: &Path) -> PathBuf {
    let mut parent = path;
    let mut tail = Vec::new();
    loop {
        if let Ok(mut resolved) = std::fs::canonicalize(parent) {
            for name in tail.into_iter().rev() {
                resolved.push(name);
            }
            return resolved;
        }
        // Missing linked inputs still need portable references. Resolve their
        // nearest existing ancestor while retaining the missing tail.
        match (parent.file_name(), parent.parent()) {
            (Some(name), Some(next)) => {
                tail.push(name);
                parent = next;
            }
            _ => return path.to_owned(),
        }
    }
}
fn portable(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        return PathBuf::from(path.to_string_lossy().replace('\\', "/"));
    }
    #[cfg(not(windows))]
    {
        path
    }
}

/// Every schema-owned path is transformed; scientific expressions and extension
/// metadata are opaque strings and must never be rewritten as paths.
pub(super) fn map_paths(
    project: &mut ProjectFile,
    f: &mut impl FnMut(&Path) -> Result<PathBuf, String>,
) -> Result<(), String> {
    fn option(
        p: &mut Option<PathBuf>,
        f: &mut impl FnMut(&Path) -> Result<PathBuf, String>,
    ) -> Result<(), String> {
        if let Some(v) = p {
            *v = f(v)?;
        }
        Ok(())
    }
    fn paths(
        p: &mut [FitPathSpec],
        f: &mut impl FnMut(&Path) -> Result<PathBuf, String>,
    ) -> Result<(), String> {
        for v in p {
            v.file = f(&v.file)?;
        }
        Ok(())
    }
    fn joint(
        j: &mut crate::joint_fitting::JointConfig,
        f: &mut impl FnMut(&Path) -> Result<PathBuf, String>,
    ) -> Result<(), String> {
        for d in &mut j.datasets {
            // Materialized/imported spectra are identified by group_id and may
            // have no file. Resolving an empty locator against the working or
            // project directory would invent a source and make saving fail.
            if !d.file.as_os_str().is_empty() {
                d.file = f(&d.file)?;
            }
            for p in &mut d.paths {
                *p = f(p)?;
            }
            d.expressions = std::mem::take(&mut d.expressions)
                .into_iter()
                .map(|(key, mut value)| {
                    value.file = f(&value.file)?;
                    Ok((f(&key)?, value))
                })
                .collect::<Result<_, String>>()?;
        }
        Ok(())
    }
    project.relocate_corrections(f)?;
    project.normalizations.relocate(f)?;
    project.wavelets.relocate(f)?;
    project.peak_fits.relocate(f)?;
    for run in &mut project.series_measurements.fit_runs {
        for row in &mut std::sync::Arc::make_mut(run).rows {
            if let Some(path) = &mut row.artifact {
                *path = f(path)?;
            }
        }
    }
    for session in &mut project.series_measurements.live_sessions {
        for row in &mut session.exafs {
            row.artifact = f(&row.artifact)?;
            row.source = f(&row.source)?;
        }
        session.snapshots = std::mem::take(&mut session.snapshots)
            .into_iter()
            .map(|path| f(&path))
            .collect::<Result<_, _>>()?;
    }
    for record in project.parser_evidence.values_mut() {
        record.path = f(&record.path)?;
    }
    for recipe in &mut project.imports.recipes.versions {
        if let crate::import_recipes::RecipeScope::FolderTree(root) = &mut recipe.scope {
            *root = f(root)?;
        }
    }
    for application in &mut project.imports.applications {
        for member in &mut application.members {
            member.path = f(&member.path)?;
        }
    }
    for batch in &mut project.import_history {
        for path in &mut batch.paths {
            *path = f(path)?;
        }
        batch.sources = std::mem::take(&mut batch.sources)
            .into_iter()
            .map(|(path, source)| Ok((f(&path)?, source)))
            .collect::<Result<_, String>>()?;
    }
    option(&mut project.source_dir, f)?;
    option(&mut project.spectrum_file, f)?;
    option(&mut project.feff_workspace, f)?;
    for group in &mut project.source_groups {
        group.path = f(&group.path)?;
    }
    for p in &mut project.overrides {
        p.path = f(&p.path)?;
    }
    for group in &mut project.derived {
        option(&mut group.source, f)?;
        if let Some(operation) = &mut group.operation {
            for input in &mut operation.inputs {
                if !input.path.as_os_str().is_empty() {
                    input.path = f(&input.path)?;
                }
            }
        }
    }
    for p in &mut project.raw_files {
        *p = f(p)?;
    }
    paths(&mut project.fit_paths, f)?;
    joint(&mut project.joint, f)?;
    for h in &mut project.fit_history {
        paths(&mut h.paths, f)?;
        for p in &mut h.path_details {
            p.file = f(&p.file)?;
        }
        if let Some(j) = &mut h.joint {
            joint(j, f)?;
        }
    }
    Ok(())
}

/// Recovery inputs retain bytes without becoming newly imported spectra.
fn analysis_artifacts(project: &ProjectFile) -> BTreeSet<PathBuf> {
    project
        .series_measurements
        .live_sessions
        .iter()
        .flat_map(|s| {
            s.snapshots
                .iter()
                .cloned()
                .chain(s.exafs.iter().map(|r| r.artifact.clone()))
        })
        .chain(project.peak_fits.artifacts().cloned())
        .chain(
            project
                .series_measurements
                .fit_runs
                .iter()
                .flat_map(|r| r.rows.iter().filter_map(|r| r.artifact.clone())),
        )
        .chain(project.wavelets.entries.iter().map(|r| r.path.clone()))
        .chain(
            project
                .correction_receipts()
                .into_iter()
                .map(|r| r.path.clone()),
        )
        .chain(
            project
                .normalizations
                .entries
                .iter()
                .map(|r| r.path.clone()),
        )
        .chain(
            project
                .derived
                .iter()
                .filter(|g| {
                    g.operation
                        .as_ref()
                        .is_some_and(|op| op.tool == "Live acquisition")
                })
                .filter_map(|g| g.source.clone()),
        )
        .collect()
}

fn inputs(
    project: &ProjectFile,
    mode: DataStorage,
    include_workspace_metadata: bool,
) -> Result<BTreeMap<PathBuf, SourceKind>, String> {
    let mut files = BTreeMap::new();
    let mut raw = |p: &Path| {
        if !p.as_os_str().is_empty() {
            files.insert(p.to_owned(), SourceKind::Spectrum);
        }
    };
    for session in &project.series_measurements.live_sessions {
        for row in &session.exafs {
            raw(&row.artifact);
            raw(&row.source);
        }
        for snapshot in &session.snapshots {
            raw(snapshot);
        }
    }
    for group in &project.derived {
        if let Some(path) = &group.source {
            raw(path);
        }
    }
    if mode == DataStorage::Embedded || project.source_dir.is_none() {
        for p in &project.raw_files {
            raw(p);
        }
        if let Some(index) = &project.catalog {
            for (meta, name) in index.metas.iter().zip(index.names.iter()) {
                let dir = Path::new(index.dirs[meta.dir as usize].as_ref());
                raw(&absolute(&dir.join(name))?);
            }
        }
    }
    if mode == DataStorage::Embedded {
        if let Some(dir) = &project.source_dir {
            for entry in walkdir::WalkDir::new(dir).follow_links(false) {
                let entry =
                    entry.map_err(|e| format!("Cannot include the complete source folder: {e}"))?;
                if entry.file_type().is_file() && crate::catalog::is_spectrum_path(entry.path()) {
                    raw(entry.path());
                }
            }
        }
    }
    if let Some(p) = &project.spectrum_file {
        raw(p);
    }
    for p in &project.overrides {
        raw(&p.path);
    }
    for d in &project.joint.datasets {
        raw(&d.file);
    }
    for h in &project.fit_history {
        if let Some(j) = &h.joint {
            for d in &j.datasets {
                raw(&d.file);
            }
        }
    }
    let mut feff = |p: &Path| {
        files.insert(p.to_owned(), SourceKind::Feff);
    };
    for p in &project.fit_paths {
        feff(&p.file);
    }
    for d in &project.joint.datasets {
        for p in &d.paths {
            feff(p);
        }
        for (p, v) in &d.expressions {
            feff(p);
            feff(&v.file);
        }
    }
    for h in &project.fit_history {
        for p in &h.paths {
            feff(&p.file);
        }
        for p in &h.path_details {
            feff(&p.file);
        }
        if let Some(j) = &h.joint {
            for d in &j.datasets {
                for p in &d.paths {
                    feff(p);
                }
                for (p, v) in &d.expressions {
                    feff(p);
                    feff(&v.file);
                }
            }
        }
    }
    let mut workspaces: BTreeSet<_> = files
        .iter()
        .filter(|(_, k)| **k == SourceKind::Feff)
        .filter_map(|(p, _)| p.parent().map(Path::to_owned))
        .collect();
    workspaces.extend(project.feff_workspace.clone());
    for workspace in workspaces
        .into_iter()
        .filter(|_| include_workspace_metadata)
    {
        for name in ["feff.inp", "crystal.json", "engine.txt"] {
            let p = workspace.join(name);
            if p.is_file() {
                files.insert(p, SourceKind::Feff);
            }
        }
    }
    for artifact in analysis_artifacts(project) {
        files.insert(artifact, SourceKind::AnalysisArtifact);
    }
    Ok(files)
}

fn archive_path(
    path: &Path,
    kind: SourceKind,
    source_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    if kind == SourceKind::Spectrum {
        if let Some(root) = source_dir
            && let Ok(tail) = path.strip_prefix(root)
            && safe_tail(tail)
        {
            return Ok(portable(Path::new("raw").join(tail)));
        }
    }
    let parent = path.parent().ok_or("Source has no directory")?;
    let group = &digest(parent.to_string_lossy().as_bytes())[..16];
    let name = path.file_name().ok_or("Source has no filename")?;
    Ok(portable(
        Path::new(if kind == SourceKind::Spectrum {
            "raw/external"
        } else {
            kind.archive_root()
        })
        .join(group)
        .join(name),
    ))
}
fn safe_tail(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
        && !path.to_string_lossy().contains(['\\', ':'])
}

pub(super) fn prepare(
    project: &ProjectFile,
    path: &Path,
    mode: DataStorage,
) -> Result<ProjectFile, String> {
    let folder = base(path)?;
    let mut out = project.clone();
    map_paths(&mut out, &mut absolute)?;
    out.version = PROJECT_VERSION;
    out.embedded.clear();
    let mut records = BTreeMap::<PathBuf, SourceFile>::new();
    let mut remaining = MAX_PROJECT_BYTES;
    let mut total = 0u64;
    let inputs = inputs(&out, mode, true)?;
    for (input, kind) in inputs.clone() {
        // FEFF calculations are generated into rexafs's private workspace, so
        // linked projects embed them too; only spectra stay linked.
        let embed = mode == DataStorage::Embedded || kind == SourceKind::Feff;
        let reference = if embed {
            out.source_origins.get(&input).unwrap_or(&input)
        } else {
            &input
        };
        let mut record = SourceFile {
            path: portable(relative(reference, &folder)?),
            kind,
            bytes: None,
            sha256: None,
            modified_unix_seconds: None,
            source_header: vec![],
            header_truncated: false,
            archive_path: None,
        };
        match std::fs::File::open(&input) {
            Ok(mut file) => {
                let meta = file.metadata().map_err(|e| e.to_string())?;
                if !meta.is_file() {
                    return Err(format!("{} is not a regular input file", input.display()));
                }
                if embed {
                    total = total.checked_add(meta.len()).ok_or("Input size overflow")?;
                    if total > MAX_RAW_BYTES {
                        return Err(
                            "Embedded inputs exceed the 1 GiB limit; use paths or a smaller selection."
                                .into(),
                        );
                    }
                }
                let mut hash = Sha256::new();
                let mut prefix = Vec::new();
                let mut count = 0u64;
                let mut compressed = embed.then(|| {
                    GzEncoder::new(
                        LimitedWriter {
                            inner: Vec::new(),
                            remaining: MAX_PROJECT_BYTES / 4 * 3,
                        },
                        Compression::best(),
                    )
                });
                let mut buffer = [0u8; 65536];
                loop {
                    let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    count += n as u64;
                    hash.update(&buffer[..n]);
                    if prefix.len() < 32768 {
                        let take = n.min(32768 - prefix.len());
                        prefix.extend_from_slice(&buffer[..take]);
                    }
                    if let Some(writer) = &mut compressed {
                        writer.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
                    }
                    if embed && count > MAX_RAW_BYTES {
                        return Err("Input grew beyond the embedded size limit.".into());
                    }
                }
                if count != meta.len()
                    || file.metadata().map_err(|e| e.to_string())?.modified().ok()
                        != meta.modified().ok()
                {
                    return Err(format!(
                        "{} changed while saving; retry the save.",
                        input.display()
                    ));
                }
                let sha = hex(&hash.finalize());
                record.bytes = Some(count);
                record.sha256 = Some(sha.clone());
                record.modified_unix_seconds = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs());
                // Extracting a portable project must not replace original
                // acquisition provenance with the cache file's timestamp.
                if input != *reference
                    && let (Some(header), Some(origin)) = (&project.header, &project.origin)
                    && let Some(previous) = header.files.iter().find(|f| {
                        absolute(&origin.parent().unwrap().join(&f.path))
                            .ok()
                            .as_ref()
                            == Some(reference)
                            && f.sha256.as_ref() == Some(&sha)
                    })
                {
                    record.modified_unix_seconds = previous.modified_unix_seconds;
                }
                if let Ok(text) = std::str::from_utf8(&prefix) {
                    record.source_header = text
                        .lines()
                        .take_while(|l| {
                            l.trim().is_empty() || l.trim_start().starts_with(['#', ';', '%', '!'])
                        })
                        .filter(|l| !l.trim().is_empty())
                        .map(str::to_owned)
                        .collect();
                    record.header_truncated = count > prefix.len() as u64
                        && text.lines().all(|l| {
                            l.trim().is_empty() || l.trim_start().starts_with(['#', ';', '%', '!'])
                        });
                }
                if let Some(writer) = compressed {
                    record.archive_path =
                        Some(archive_path(&input, kind, out.source_dir.as_deref())?);
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        out.embedded.entry(sha)
                    {
                        let bytes = writer.finish().map_err(|e| e.to_string())?.inner;
                        entry.insert(encode_payload(&bytes, &mut remaining)?);
                    }
                }
            }
            Err(e) if mode == DataStorage::Paths && e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(format!("Cannot include {}: {e}", input.display())),
        }
        // A resumed Live result can refer both to its extracted portable copy
        // and to the original cache file. They share a provenance locator.
        // Write that locator once when the bytes agree; never silently choose
        // between different revisions under the same source identity.
        if let Some(previous) = records.get(&record.path) {
            if previous.sha256 != record.sha256
                || previous.bytes != record.bytes
                || previous.kind != record.kind
            {
                return Err(format!(
                    "Conflicting input revisions for {}. Save the revisions as separate sources.",
                    record.path.display()
                ));
            }
        } else {
            records.insert(record.path.clone(), record);
        }
    }
    let origins = out.source_origins.clone();
    // FEFF files and their calculation folders (the FEFF workspace) are saved
    // at their original locations, since they are restored from the project.
    let feff: BTreeSet<&Path> = inputs
        .iter()
        .filter(|(_, kind)| **kind == SourceKind::Feff)
        .flat_map(|(p, _)| [p.as_path()].into_iter().chain(p.parent()))
        .collect();
    map_paths(&mut out, &mut |p| {
        relative(
            if mode == DataStorage::Embedded || feff.contains(p) {
                origins.get(p).map(PathBuf::as_path).unwrap_or(p)
            } else {
                p
            },
            &folder,
        )
        .map(portable)
    })?;
    let now = time::UtcDateTime::now()
        .format(time::macros::format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
        ))
        .map_err(|error| error.to_string())?;
    out.header = Some(ProjectHeader {
        format: "rxs".into(),
        format_version: PROJECT_VERSION,
        software: "rexafs".into(),
        software_version: env!("CARGO_PKG_VERSION").into(),
        created_utc: project
            .header
            .as_ref()
            .map(|h| h.created_utc.clone())
            .unwrap_or_else(|| now.clone()),
        saved_utc: now,
        storage: mode,
        path_base: "project_directory".into(),
        files: records.into_values().collect(),
    });
    out.origin = None;
    Ok(out)
}

pub(super) fn restore(
    mut project: ProjectFile,
    path: &Path,
    json: &[u8],
    cache_root: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<ProjectFile, String> {
    let header = project
        .header
        .as_ref()
        .ok_or("Missing .rxs metadata header")?
        .clone();
    if header.format != "rxs"
        || header.format_version != project.version
        || header.path_base != "project_directory"
    {
        return Err("Unsupported .rxs header or path base.".into());
    }
    let folder = base(path)?;
    map_paths(&mut project, &mut |p| absolute(&folder.join(p)))?;
    project.raw_files = header
        .files
        .iter()
        .filter(|f| f.kind == SourceKind::Spectrum)
        .map(|f| absolute(&folder.join(&f.path)))
        .collect::<Result<_, _>>()?;
    let artifacts = analysis_artifacts(&project);
    project.raw_files.retain(|path| !artifacts.contains(path));
    if project
        .spectrum_file
        .as_ref()
        .is_some_and(|path| artifacts.contains(path))
    {
        project.spectrum_file = None;
    }
    if header.storage == DataStorage::Embedded {
        let root = cache_root()?.join("project-data").join(digest(json));
        restore_embedded(&mut project, &header, &folder, &root, false)?;
    } else if header.files.iter().any(|f| f.archive_path.is_some()) {
        // Linked projects from 0.2.17 carry their FEFF calculation.
        if header
            .files
            .iter()
            .any(|f| f.archive_path.is_some() && f.kind != SourceKind::Feff)
        {
            return Err("A paths-only project embeds a file other than a FEFF calculation.".into());
        }
        let root = cache_root()?.join("project-data").join(digest(json));
        restore_embedded(&mut project, &header, &folder, &root, true)?;
    } else if !project.embedded.is_empty() {
        return Err("A paths-only project contains unexpected embedded payloads.".into());
    }
    project.data_storage = header.storage;
    project.origin = Some(absolute(path)?);
    Ok(project)
}

fn restore_embedded(
    project: &mut ProjectFile,
    header: &ProjectHeader,
    folder: &Path,
    root: &Path,
    feff_only: bool,
) -> Result<(), String> {
    let mut mapping = BTreeMap::new();
    // A linked project keeps using FEFF files that are still where it left
    // them; a calculation folder with any file missing or changed is restored
    // as a whole from the embedded copy.
    let original = |f: &SourceFile| absolute(&folder.join(&f.path));
    // The size check comes first so that a locator naming a device, a pipe or
    // a large file is never read.
    let restore_dirs: BTreeSet<PathBuf> = header
        .files
        .iter()
        .filter(|f| feff_only && f.archive_path.is_some())
        .filter_map(|f| {
            let path = original(f).ok()?;
            let unchanged = std::fs::metadata(&path)
                .is_ok_and(|m| m.is_file() && Some(m.len()) == f.bytes)
                && std::fs::read(&path)
                    .is_ok_and(|bytes| f.sha256.as_deref() == Some(digest(&bytes).as_str()));
            (!unchanged).then(|| path.parent().map(Path::to_owned))?
        })
        .collect();
    let entries: Vec<_> = header
        .files
        .iter()
        .filter(|f| {
            !feff_only
                || f.archive_path.is_some()
                    && original(f)
                        .ok()
                        .and_then(|p| p.parent().map(Path::to_owned))
                        .is_some_and(|dir| restore_dirs.contains(&dir))
        })
        .collect();
    let mut destinations = BTreeSet::new();
    let mut sources = BTreeSet::new();
    let mut total = 0u64;
    // Check every destination before creating anything. Archive paths are never
    // interpreted as arbitrary filesystem locations.
    for entry in &entries {
        let stored = entry
            .archive_path
            .as_ref()
            .ok_or("Embedded file has no archive path")?;
        if !safe_tail(stored)
            || !matches!(stored.components().next(),Some(Component::Normal(x)) if x == entry.kind.archive_root())
            || !destinations.insert(stored.clone())
            || !sources.insert(absolute(&folder.join(&entry.path))?)
        {
            return Err("Unsafe or duplicate embedded file path.".into());
        }
        total = total
            .checked_add(entry.bytes.ok_or("Embedded file has no byte count")?)
            .ok_or("Embedded size overflow")?;
        if total > MAX_RAW_BYTES {
            return Err("Embedded data exceed the 1 GiB limit.".into());
        }
    }
    // A purportedly self-contained project cannot silently fall back to an
    // unrelated file on the receiving computer for a referenced input.
    for required in inputs(project, DataStorage::Paths, false)?
        .keys()
        .filter(|_| !feff_only)
    {
        if !sources.contains(required) {
            return Err(format!("Embedded input is missing: {}", required.display()));
        }
    }
    std::fs::create_dir_all(root.join("raw")).map_err(|e| e.to_string())?;
    for entry in entries {
        let sha = entry
            .sha256
            .as_ref()
            .ok_or("Embedded file has no checksum")?;
        let encoded = project
            .embedded
            .get(sha)
            .ok_or("Embedded payload is missing")?;
        let bytes = STANDARD.decode(encoded).map_err(|e| e.to_string())?;
        let expected = entry.bytes.unwrap();
        let mut decoded = Vec::new();
        GzDecoder::new(bytes.as_slice())
            .take(expected + 1)
            .read_to_end(&mut decoded)
            .map_err(|e| e.to_string())?;
        if decoded.len() as u64 != expected || digest(&decoded) != *sha {
            return Err("Embedded file integrity check failed.".into());
        }
        let dest = root.join(entry.archive_path.as_ref().unwrap());
        std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        // Replace only files inside our private cache, never the original inputs.
        atomic_write(&dest, &decoded)?;
        let source = absolute(&folder.join(&entry.path))?;
        if entry.kind == SourceKind::Feff {
            if let (Some(a), Some(b)) = (source.parent(), dest.parent()) {
                mapping.insert(a.to_owned(), b.to_owned());
            }
        }
        mapping.insert(source, dest);
    }
    if let Some(dir) = project.source_dir.as_ref().filter(|_| !feff_only) {
        mapping.insert(dir.clone(), root.join("raw"));
    }
    project.source_origins = mapping
        .iter()
        .map(|(from, to)| (to.clone(), from.clone()))
        .collect();
    map_paths(project, &mut |p| {
        Ok(mapping.get(p).cloned().unwrap_or_else(|| p.to_owned()))
    })?;
    Ok(())
}
