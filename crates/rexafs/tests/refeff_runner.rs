#![cfg(feature = "refeff-runner")]

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rexafs::prelude::{feffpath, run_feff, FeffExecutionMode, FeffFlavor, FeffRunRequest};
use rexafs::xafs::fitting::FittingError;
use rexafs::xafs::XAFSError;

struct TestWorkspace(PathBuf);

impl TestWorkspace {
    fn new() -> Self {
        // Concurrent tests can see the same clock tick on Windows. Claim an
        // empty directory atomically before either output mode writes files.
        let root = std::env::temp_dir();
        let mut slot = 0;
        loop {
            let path = root.join(format!("rexafs-refeff-{}-{slot}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => slot += 1,
                Err(e) => panic!("create test workspace {}: {e}", path.display()),
            }
        }
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn concurrent_workspaces_cannot_share_or_remove_each_others_files() {
    let first = TestWorkspace::new();
    let second = TestWorkspace::new();
    assert_ne!(first.0, second.0);
    fs::write(second.0.join("chi.dat"), "kept").unwrap();
    drop(first);
    assert!(second.0.join("chi.dat").is_file());
}

#[test]
fn refeff_in_memory_generates_only_loadable_path_files_by_default() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let input = crate_dir.join("tests/testfiles/xraylarch_d867/feffit/Feff_ZnSe/feff.inp");
    let workspace = TestWorkspace::new();
    let request = FeffRunRequest {
        executable_path: PathBuf::new(),
        workspace_dir: workspace.0.clone(),
        feffinp: Some(input),
        mode: FeffExecutionMode::RefeffPipeline,
        timeout_sec: None,
        use_sfconv: false,
        keep_all_outputs: false,
    };

    let result = run_feff(&request).expect("ReFEFF calculation");

    assert_eq!(result.mode, FeffExecutionMode::RefeffPipeline);
    assert!(!result.path_files.is_empty());
    assert!(result.logs.is_empty());
    assert!(result
        .resolved
        .modules
        .iter()
        .all(|module| { module.executable.to_string_lossy().starts_with("refeff::") }));
    assert!(result.path_files.iter().all(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("feff") && name.ends_with(".dat"))
    }));

    let workspace_files: Vec<_> = fs::read_dir(&workspace.0)
        .expect("read output workspace")
        .map(|entry| entry.expect("workspace entry").path())
        .collect();
    assert_eq!(workspace_files.len(), result.path_files.len());

    feffpath(
        result.path_files[0].to_string_lossy().as_ref(),
        FeffFlavor::Feff85L,
    )
    .expect("ReFEFF path output must load in the existing fitting parser");
}

#[test]
fn refeff_expired_deadline_leaves_no_partial_path_outputs() {
    let workspace = TestWorkspace::new();
    let request = FeffRunRequest {
        executable_path: PathBuf::new(),
        workspace_dir: workspace.0.clone(),
        feffinp: Some(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/testfiles/xraylarch_d867/feffit/Feff_ZnSe/feff.inp"),
        ),
        mode: FeffExecutionMode::RefeffPipeline,
        timeout_sec: Some(0),
        use_sfconv: false,
        keep_all_outputs: true,
    };
    assert!(matches!(
        run_feff(&request),
        Err(XAFSError::Fitting(FittingError::ProcessTimedOut {
            timeout_sec: 0,
            ..
        }))
    ));
    assert_eq!(fs::read_dir(&workspace.0).unwrap().count(), 0);
}

#[test]
fn refeff_verbose_output_mode_materializes_full_feff_artifacts() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let input = crate_dir.join("tests/testfiles/xraylarch_d867/feffit/Feff_ZnSe/feff.inp");
    let workspace = TestWorkspace::new();
    let request = FeffRunRequest {
        executable_path: PathBuf::new(),
        workspace_dir: workspace.0.clone(),
        feffinp: Some(input),
        mode: FeffExecutionMode::RefeffPipeline,
        timeout_sec: None,
        use_sfconv: false,
        keep_all_outputs: true,
    };

    let result = run_feff(&request).expect("verbose ReFEFF calculation");

    assert!(!result.path_files.is_empty());
    assert!(workspace.0.join("pot.bin").is_file());
    assert!(workspace.0.join("phase.bin").is_file());
    assert!(workspace.0.join("chi.dat").is_file());
    assert!(!workspace.0.join("feff.inp").exists());
    assert!(
        fs::read_dir(&workspace.0)
            .expect("read verbose output workspace")
            .count()
            > result.path_files.len()
    );
}
