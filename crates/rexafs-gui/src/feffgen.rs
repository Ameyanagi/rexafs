//! FEFF10 helper: create a feff.inp workspace and run the selected embedded
//! FEFFRS or pure-Rust ReFEFF backend to generate fitting path files.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rexafs::prelude::*;

/// Identity captured before starting a calculation. Both the revision and the
/// workspace must still match before its result can mutate the active model.
pub(crate) struct JobTicket {
    generation: u64,
    workspace: PathBuf,
}

impl JobTicket {
    pub(crate) fn new(generation: u64, workspace: PathBuf) -> Self {
        Self {
            generation,
            workspace,
        }
    }

    pub(crate) fn is_current(&self, generation: u64, workspace: Option<&Path>) -> bool {
        self.generation == generation && workspace == Some(self.workspace.as_path())
    }
}

/// Atoms-lite: build a feff.inp from a simple crystal description
/// (element(s), common structure type, lattice constants, edge, cluster
/// radius) — covers the common metal/oxide cases without full space-group
/// machinery; arbitrary structures can still be pasted into feff.inp.
#[derive(Clone, Debug, PartialEq)]
pub struct CrystalSpec {
    pub element: String,
    /// Second element for binary structures (rocksalt, zincblende, cscl).
    pub element2: Option<String>,
    /// fcc | bcc | hcp | diamond | rocksalt | zincblende | cscl
    pub structure: String,
    pub a: f64,
    /// c axis for hcp (defaults to ideal c/a).
    pub c: Option<f64>,
    /// K | L1 | L2 | L3
    pub edge: String,
    pub rmax: f64,
}

/// `feff.inp` text for a simple crystal, generated through the core
/// structure module (`builtin_structure` → `build_cluster` → `write_feff_inp`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn generate_inp(spec: &CrystalSpec) -> Result<String, String> {
    use rexafs::xafs::structure::{
        AbsorberSelection, ClusterOptions, Edge, FeffInputOptions, build_cluster, write_feff_inp,
    };
    let structure = crate::structure::builtin_structure(spec)?;
    let el1 = spec.element.trim();
    let edge = Edge::parse(&spec.edge)
        .ok_or_else(|| format!("unknown edge '{}' (K, L1, L2, L3)", spec.edge))?;
    let radius = spec.rmax.clamp(2.0, 12.0);
    let cluster = build_cluster(
        &structure,
        &AbsorberSelection::Element(el1.to_string()),
        &ClusterOptions {
            radius,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let opts = FeffInputOptions {
        edge,
        rmax: Some(radius),
        rpath: Some(radius),
        ..Default::default()
    };
    Ok(write_feff_inp(&cluster, &opts))
}

/// Create a workspace containing the given feff.inp text.
pub fn new_workspace_with(inp: &str) -> Result<PathBuf, String> {
    new_workspace_with_at(inp, &default_workspace_root()?)
}

fn new_workspace_with_at(inp: &str, root: &Path) -> Result<PathBuf, String> {
    let dir = workspace_dir(root)?;
    std::fs::write(dir.join("feff.inp"), inp).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Each job owns its output directory, including when an invalidated calculation
/// is still finishing on disk after its project has been closed.
pub(crate) fn snapshot_workspace(source: &Path) -> Result<PathBuf, String> {
    snapshot_workspace_at(source, &default_workspace_root()?)
}

fn snapshot_workspace_at(source: &Path, root: &Path) -> Result<PathBuf, String> {
    let input = std::fs::read_to_string(source.join("feff.inp")).map_err(|e| e.to_string())?;
    let crystal = match std::fs::read(source.join("crystal.json")) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let target = new_workspace_with_at(&input, root)?;
    if let Some(bytes) = crystal {
        if let Err(e) = std::fs::write(target.join("crystal.json"), bytes) {
            let _ = std::fs::remove_dir_all(&target);
            return Err(e.to_string());
        }
    }
    Ok(target)
}

fn default_workspace_root() -> Result<PathBuf, String> {
    Ok(crate::settings::home_dir()
        .ok_or("User home directory unavailable")?
        .join(".rexafs")
        .join("feff"))
}

fn workspace_dir(root: &Path) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = root.join(format!("ws-{stamp}"));
    std::fs::create_dir_all(dir.parent().expect("workspace parent")).map_err(|e| e.to_string())?;
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Cu fcc EXAFS template (a = 3.615 Å, K edge). Card set mirrors the
/// FEFF10-verified ZnSe fixture; users edit POTENTIALS/ATOMS for their system.
fn template() -> String {
    let a = 3.615_f64;
    let half = a / 2.0;
    let rmax = 5.2_f64;
    let mut atoms: Vec<(f64, f64, f64, f64)> = Vec::new();
    for i in -3i32..=3 {
        for j in -3i32..=3 {
            for k in -3i32..=3 {
                if (i + j + k).rem_euclid(2) != 0 {
                    continue;
                }
                let (x, y, z) = (i as f64 * half, j as f64 * half, k as f64 * half);
                let d = (x * x + y * y + z * z).sqrt();
                if d < 1e-6 || d > rmax {
                    continue;
                }
                atoms.push((x, y, z, d));
            }
        }
    }
    atoms.sort_by(|p, q| p.3.total_cmp(&q.3));

    let mut s = String::new();
    s.push_str(
        "TITLE Cu fcc template - replace POTENTIALS/ATOMS with your structure\n\
         HOLE 1   1.0   * Cu K edge, second number is S0^2\n\n\
         CONTROL   1      1     1     1     1     1\n\
         PRINT     1      0     0     0     0     3\n\
         RMAX      5.0\n\
         NLEG      4\n\
         EXAFS     20\n\n\
         POTENTIALS\n\
         \x20       0   29   Cu\n\
         \x20       1   29   Cu\n\n\
         ATOMS\n",
    );
    s.push_str("    0.00000    0.00000    0.00000  0 Cu0             0.00000\n");
    for (x, y, z, d) in atoms {
        s.push_str(&format!(
            "  {x:9.5}  {y:9.5}  {z:9.5}  1 Cu1          {d:9.5}\n"
        ));
    }
    s.push_str("END\n");
    s
}

/// Create `~/.rexafs/feff/ws-<stamp>/feff.inp` from the template.
pub fn new_workspace() -> Result<PathBuf, String> {
    new_workspace_with(&template())
}

/// Compatibility entry point used by the GUI background executor.
///
/// ReFEFF runs in-process; FEFFRS uses its embedded worker pipeline. Neither
/// route requires a separately installed command-line executable.
#[cfg(test)]
pub fn run_feff10_subprocess(workspace: &Path) -> Result<Vec<PathBuf>, String> {
    run_feff10(workspace)
}

/// Run the selected embedded FEFF10-compatible backend on
/// `workspace/feff.inp`; returns the generated feffNNNN.dat files. A build
/// containing both backends defaults to ReFEFF and accepts
/// `REXAFS_FEFF_BACKEND=feffrs` as a runtime override.
#[cfg(test)]
pub fn run_feff10(workspace: &Path) -> Result<Vec<PathBuf>, String> {
    let mode = selected_feff_mode()?;
    run_backend(workspace, mode)
}

/// Calculate paths from `feff.inp` and record their origin in `engine.txt`.
/// Projects keep this marker with the paths, even when reopened by another build.
pub fn run_backend(workspace: &Path, mode: FeffExecutionMode) -> Result<Vec<PathBuf>, String> {
    let request = FeffRunRequest {
        executable_path: PathBuf::new(),
        workspace_dir: workspace.to_path_buf(),
        feffinp: Some(workspace.join("feff.inp")),
        mode,
        timeout_sec: Some(600),
        use_sfconv: false,
        keep_all_outputs: false,
    };
    let result = run_feff(&request).map_err(|e| e.to_string())?;
    let engine = match mode {
        #[cfg(feature = "refeff-runner")]
        FeffExecutionMode::RefeffPipeline => format!("ReFEFF {}", rexafs::rmc::REFEFF_VERSION),
        _ => backend_name(mode).to_owned(),
    };
    std::fs::write(workspace.join("engine.txt"), engine)
        .map_err(|e| format!("Could not record the scattering engine in engine.txt. {e}"))?;
    Ok(result.path_files)
}

pub fn backend_name(mode: FeffExecutionMode) -> &'static str {
    match mode {
        FeffExecutionMode::RefeffPipeline => "ReFEFF",
        FeffExecutionMode::Feff10Pipeline => "FEFF-RS / FEFF10",
        _ => "No calculation engine available",
    }
}

pub fn compiled_features() -> &'static [&'static str] {
    &[
        #[cfg(feature = "refeff-runner")]
        "refeff-runner",
        #[cfg(feature = "feff10-runner")]
        "feff10-runner",
    ]
}

/// Exercise the embedded engines from a fresh package, without a checkout or GUI.
/// FEFF10 is explicitly run as workers, as it is in an initialized macOS GUI.
/// On Windows it runs through the bundled helper process discovered by the
/// core runner, which is the route the packaged desktop uses.
pub fn check_package_backends() -> Result<(), String> {
    let modes = [
        #[cfg(feature = "refeff-runner")]
        FeffExecutionMode::RefeffPipeline,
        #[cfg(feature = "feff10-runner")]
        FeffExecutionMode::Feff10Pipeline,
    ];
    if modes.is_empty() {
        return Err("No embedded FEFF engine was compiled".into());
    }
    let input = generate_inp(&CrystalSpec {
        element: "Cu".into(),
        element2: None,
        structure: "fcc".into(),
        a: 3.615,
        c: None,
        edge: "K".into(),
        rmax: 3.0,
    })?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "rexafs-package-feff-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir(&root).map_err(|e| e.to_string())?;
    let result = (|| {
        for (i, mode) in modes.into_iter().enumerate() {
            let workspace = root.join(i.to_string());
            std::fs::create_dir(&workspace).map_err(|e| e.to_string())?;
            std::fs::write(workspace.join("feff.inp"), &input).map_err(|e| e.to_string())?;
            #[cfg(all(feature = "feff10-runner", not(windows)))]
            if mode == FeffExecutionMode::Feff10Pipeline {
                let config = feff10::FeffConfigBuilder::new()
                    .work_dir(&workspace)
                    .input(feff10::FeffInput::parse(&input).map_err(|e| e.to_string())?)
                    .stage_isolation(feff10::config::StageIsolation::Worker)
                    .stage_timeout(std::time::Duration::from_secs(120))
                    .build()
                    .map_err(|e| e.to_string())?;
                feff10::FeffPipeline::new(config)
                    .run()
                    .map_err(|e| e.to_string())?;
            } else {
                run_backend(&workspace, mode)?;
            }
            #[cfg(not(all(feature = "feff10-runner", not(windows))))]
            run_backend(&workspace, mode)?;
            if mode == FeffExecutionMode::Feff10Pipeline {
                let headers = std::fs::read(workspace.join("gg.bin"))
                    .map_err(|error| format!("Cannot inspect FEFF10 gg.bin: {error}"))?;
                check_feff10_array_headers(&headers)?;
            }
            let file = workspace.join("feff0001.dat");
            let path = feffpath(&file.to_string_lossy(), FeffFlavor::Feff85L)
                .map_err(|e| e.to_string())?
                .feff;
            if path.nleg != 2
                || (path.reff - 3.615 / 2.0_f64.sqrt()).abs() > 1e-4
                || (path.degen - 12.0).abs() > 1e-6
                || path.k.is_empty()
                || path
                    .amp
                    .iter()
                    .chain(path.pha.iter())
                    .any(|v| !v.is_finite())
                || !path.amp.iter().any(|v| v.abs() > 1e-8)
            {
                return Err(format!(
                    "{} produced invalid Cu first-shell output",
                    backend_name(mode)
                ));
            }
            println!(
                "{}: Cu first-shell package check passed",
                backend_name(mode)
            );
        }
        Ok(())
    })();
    let cleanup = std::fs::remove_dir_all(root).map_err(|e| e.to_string());
    result.and(cleanup)
}

/// Require the corrected native archive even when an older archive happens to
/// finish the calculation. FEFF10 0.2.3 wrote uninitialized format-label bytes,
/// which only failed intermittently when they contained a newline.
fn check_feff10_array_headers(bytes: &[u8]) -> Result<(), String> {
    let invalid = || {
        "FEFF10 generated invalid gg.bin format metadata; use the corrected native library"
            .to_string()
    };
    let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    let mut count = 0;
    for line in text.lines().filter(|line| line.starts_with("#DF#")) {
        if line != "#DF# This section written in TXT ." {
            return Err(invalid());
        }
        count += 1;
    }
    if count == 0 {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn selected_feff_mode() -> Result<FeffExecutionMode, String> {
    #[cfg(all(feature = "refeff-runner", feature = "feff10-runner"))]
    {
        return match crate::settings::env_var("FEFF_BACKEND")
            .unwrap_or_else(|_| "refeff".to_string())
            .to_ascii_lowercase()
            .as_str()
        {
            "refeff" => Ok(FeffExecutionMode::RefeffPipeline),
            "feffrs" | "feff10" => Ok(FeffExecutionMode::Feff10Pipeline),
            value => Err(format!(
                "unknown REXAFS_FEFF_BACKEND '{value}' (expected 'refeff' or 'feffrs')"
            )),
        };
    }
    #[cfg(all(feature = "refeff-runner", not(feature = "feff10-runner")))]
    {
        Ok(FeffExecutionMode::RefeffPipeline)
    }
    #[cfg(all(feature = "feff10-runner", not(feature = "refeff-runner")))]
    {
        return Ok(FeffExecutionMode::Feff10Pipeline);
    }
    #[cfg(not(any(feature = "refeff-runner", feature = "feff10-runner")))]
    {
        Err("GUI was built without a FEFF backend feature".to_string())
    }
}

/// Serialize expensive FEFF calculations in tests. The GUI itself runs one
/// calculation at a time.
#[cfg(test)]
pub(crate) static FEFF_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn feff_test_lock() -> std::sync::MutexGuard<'static, ()> {
    FEFF_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_feff_rejects_undefined_format_labels() {
        for bytes in [
            b"#DF# This section written in  \xe0\x0as.\n".as_slice(),
            b"#DF# This section written in  `Ds.\n",
            b"#DF# This section written in  \n s.\n",
            b"#H# no array sections\n",
        ] {
            assert!(check_feff10_array_headers(bytes).is_err());
        }
    }

    #[test]
    fn packaged_feff_accepts_text_sections_with_both_line_endings() {
        for ending in ["\n", "\r\n"] {
            let section = format!(
                "#SN#   Section: 1{ending}#DF# This section written in TXT .{ending}0.0 0.0{ending}"
            );
            check_feff10_array_headers(section.repeat(2).as_bytes()).unwrap();
        }
    }

    fn test_root() -> PathBuf {
        std::env::temp_dir().join(format!("rexafs-feff-tests-{}", std::process::id()))
    }
    fn new_workspace_with(inp: &str) -> Result<PathBuf, String> {
        new_workspace_with_at(inp, &test_root())
    }
    fn new_workspace() -> Result<PathBuf, String> {
        new_workspace_with(&template())
    }
    fn new_workspace_from_spec(spec: &CrystalSpec) -> Result<PathBuf, String> {
        new_workspace_with(&generate_inp(spec)?)
    }
    fn snapshot_workspace(source: &Path) -> Result<PathBuf, String> {
        snapshot_workspace_at(source, &test_root())
    }

    #[test]
    fn concurrent_workspace_snapshots_do_not_share_outputs() {
        let source = new_workspace_with("test input").unwrap();
        assert!(source.starts_with(test_root()));
        std::fs::write(source.join("crystal.json"), b"test crystal context").unwrap();
        std::fs::write(source.join("feff0001.dat"), b"old result").unwrap();
        let a = snapshot_workspace(&source).unwrap();
        let b = snapshot_workspace(&source).unwrap();
        assert_ne!(a, b);
        for dir in [&a, &b] {
            assert_eq!(
                std::fs::read_to_string(dir.join("feff.inp")).unwrap(),
                "test input"
            );
            assert_eq!(
                std::fs::read(dir.join("crystal.json")).unwrap(),
                b"test crystal context"
            );
            assert!(!dir.join("feff0001.dat").exists());
        }
        std::fs::write(b.join("feff0001.dat"), b"current result").unwrap();
        std::fs::write(a.join("feff0001.dat"), b"late stale result").unwrap();
        assert_eq!(
            std::fs::read(b.join("feff0001.dat")).unwrap(),
            b"current result"
        );
        assert_eq!(
            std::fs::read(source.join("feff0001.dat")).unwrap(),
            b"old result"
        );
        for dir in [source, a, b] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn stale_workspace_results_cannot_replace_the_active_model() {
        let a = Path::new("workspace-a");
        let b = Path::new("workspace-b");
        let old_job = JobTicket::new(7, a.to_path_buf());
        assert!(old_job.is_current(7, Some(a)));
        assert!(
            !old_job.is_current(7, Some(b)),
            "workspace identity is checked independently"
        );
        assert!(!old_job.is_current(8, Some(b)));
        assert!(
            !old_job.is_current(9, Some(a)),
            "switching back cannot revive an old job"
        );
        assert!(
            !old_job.is_current(8, None),
            "a newly opened project invalidates the job"
        );
        let new_job = JobTicket::new(10, b.to_path_buf());
        let mut imported = Vec::new();
        // Force the old job to finish last; it must not overwrite the new paths.
        for (ticket, paths) in [(new_job, "new paths"), (old_job, "stale paths")] {
            if ticket.is_current(10, Some(b)) {
                imported = vec![paths];
            }
        }
        assert_eq!(imported, ["new paths"]);
    }

    use super::feff_test_lock as feff_lock;

    /// Generated hcp Ru input must run through FEFF10 (matches the user's
    /// Ru K-edge test data).
    #[test]
    fn generated_ru_hcp_runs_feff10() {
        let _guard = feff_lock();
        let spec = CrystalSpec {
            element: "Ru".into(),
            element2: None,
            structure: "hcp".into(),
            a: 2.706,
            c: Some(4.282),
            edge: "K".into(),
            rmax: 5.0,
        };
        let ws = new_workspace_from_spec(&spec).expect("workspace");
        let paths = run_feff10(&ws).expect("feff10 run");
        assert!(!paths.is_empty());
        println!("Ru hcp: {} path files", paths.len());
    }

    /// Binary structure (NiO rocksalt) generates a parseable input.
    #[test]
    fn generated_nio_parses() {
        let spec = CrystalSpec {
            element: "Ni".into(),
            element2: Some("O".into()),
            structure: "rocksalt".into(),
            a: 4.177,
            c: None,
            edge: "K".into(),
            rmax: 4.5,
        };
        let inp = generate_inp(&spec).expect("inp");
        assert!(inp.contains("POTENTIALS"));
        assert!(inp.contains("  8   O"), "{inp}");
        assert!(inp.contains("ATOMS"));
    }

    /// The legacy-named background route must produce path files through
    /// embedded refeff.
    #[test]
    fn subprocess_route_runs() {
        let _guard = feff_lock();
        let ws = new_workspace().expect("workspace");
        let paths = run_feff10_subprocess(&ws).expect("subprocess run");
        assert!(!paths.is_empty());
        println!("embedded refeff route: {} path files", paths.len());
    }

    /// Template must parse and produce path files via the FEFF10 pipeline.
    #[test]
    fn template_runs_feff10() {
        let _guard = feff_lock();
        let ws = new_workspace().expect("workspace");
        let paths = run_feff10(&ws).expect("feff10 run");
        assert!(!paths.is_empty());
        let engine = std::fs::read_to_string(ws.join("engine.txt")).unwrap();
        match selected_feff_mode().unwrap() {
            #[cfg(feature = "refeff-runner")]
            FeffExecutionMode::RefeffPipeline => {
                assert_eq!(engine, format!("ReFEFF {}", rexafs::rmc::REFEFF_VERSION));
            }
            mode => assert_eq!(engine, backend_name(mode)),
        }
        println!("generated {} path files in {}", paths.len(), ws.display());
    }
}
