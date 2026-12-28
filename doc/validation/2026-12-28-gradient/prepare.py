"""Prepare a new, isolated desktop replay binary without editing application code.

Pass a *copy* of the 0.5.0 or gradient source tree. Build the resulting
rexafs-worker-probe binary using the normal release profile and features.
"""
from pathlib import Path
import sys

gui = Path(sys.argv[1]).resolve() / "crates/rexafs-gui"
manifest = gui / "Cargo.toml"
source = gui / "src"
if (gui.parents[1] / ".git").exists():
    raise SystemExit("Use a disposable copy of the source tree.")
worker = (source / "rmc_fitting.rs").read_text()
if "Gradient {" in worker and "starts: usize" in worker:
    action = """
fn worker_action(starts: usize) -> rmc_fitting::Action {
    use rmc_fitting::Action;
    match starts {
        0 => Action::Optimize,
        1 | 8 | 32 => Action::Gradient { starts },
        _ => panic!("Use 0 for RMC or 1, 8, 32 for Gradient fit"),
    }
}
"""
    if "pub gradient_passes: usize" in worker:
        action = action.replace("Action::Gradient { starts }", """
        Action::Gradient {
            starts,
            passes: std::env::var("REXAFS_REPLAY_PASSES")
                .map_or(0, |n| n.parse().expect("numeric pass limit")),
        }""")
    if "pub gradient_paths: GradientPaths" in worker:
        action = action.replace("Action::Gradient {\n", "Action::Gradient {\n            paths: rexafs::rmc::GradientPaths::Single,\n")
elif "prepare_only: bool," in worker:
    action = """
fn worker_action(starts: usize) -> bool {
    assert_eq!(starts, 0, "The baseline supports RMC only");
    false
}
"""
else:
    raise SystemExit("Unrecognized desktop worker interface")
app = (source / "main.rs").read_text()
assert app.count("fn main() {") == 1
app = app.replace("fn main() {", "#[allow(dead_code)]\nfn desktop_entry() {")
with (source / "worker_probe.rs").open("x") as out:
    out.write(app)
    out.write(action)
    probe = Path(__file__).with_name("probe.rs").read_text()
    if "Restored(Box<Progress>" not in worker:
        probe = probe.replace("            Event::Restored(_, accept) => accept.send(())?,\n", "")
    out.write(probe)
with manifest.open("a") as out:
    out.write('\n[[bin]]\nname = "rexafs-worker-probe"\npath = "src/worker_probe.rs"\n')
