"""Add a diagnostic-only binary in an isolated worker probe copy on macOS."""
from pathlib import Path
import sys

stage = Path(sys.argv[1]).resolve()
gui = stage / "crates/rexafs-gui"
if (stage / ".git").exists():
    raise ValueError("Use a disposable source copy.")
manifest = gui / "Cargo.toml"
old = gui / "src/worker_probe.rs"
new = gui / "src/heap_probe.rs"
assert not new.exists() and "rexafs-heap-probe" not in manifest.read_text()
text = old.read_text()
for a, b in [
    ("    let action = worker_action(starts);", """
    request.parallel_paths = std::env::var("REXAFS_PROBE_PATHS").as_deref() != Ok("off");
    let mut threshold = 0;
    unsafe extern "C" {
        fn sample_heap(attempts: u64, cached: usize, elapsed: f64);
    }
    let action = worker_action(starts);"""),
    ("            Event::Progress(_) => progress_events += 1,", """
            Event::Progress(p) => {
                progress_events += 1;
                if p.completed >= threshold {
                    unsafe { sample_heap(p.completed as u64, p.cache.bytes, start.elapsed().as_secs_f64()); }
                    threshold = p.completed / 500 * 500 + 500;
                }
            }"""),
    ('                let result = serde_json::json!({',"""
                unsafe { sample_heap(run.progress.completed as u64, run.progress.cache.bytes, elapsed); }
                let result = serde_json::json!({""")]:
    assert text.count(a) == 1
    text = text.replace(a, b)
with new.open("x") as f:
    f.write(text)
with manifest.open("a") as f:
    f.write('\n[[bin]]\nname = "rexafs-heap-probe"\npath = "src/heap_probe.rs"\n')
