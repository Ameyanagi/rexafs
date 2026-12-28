use rexafs::prelude::{feffpath, run_feff, FeffExecutionMode, FeffFlavor, FeffRunRequest};
use std::{env, path::PathBuf, time::Instant};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let input = PathBuf::from(args.next().unwrap());
    let folder = PathBuf::from(args.next().unwrap());
    std::fs::create_dir(&folder)?;
    let req = FeffRunRequest {
        executable_path: PathBuf::new(),
        workspace_dir: folder,
        feffinp: Some(input),
        mode: FeffExecutionMode::RefeffPipeline,
        timeout_sec: None,
        use_sfconv: false,
        keep_all_outputs: false,
    };
    let t = Instant::now();
    let f = run_feff(&req)?;
    let sec = t.elapsed().as_secs_f64();
    for path in &f.path_files {
        feffpath(path.to_str().unwrap(), FeffFlavor::Feff85L)?;
    }
    println!("{} {}", sec, f.path_files.len());
    Ok(())
}
