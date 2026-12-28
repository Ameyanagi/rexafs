"""Build a release timing probe in a private copy of the Rust workspace.

Only for a single gradient start on Cu with four additional passes. Measure
wall time around each exact candidate, derivative build and local proposal,
without changing the input, electronic potentials or acceptance criterion.
The first three local solves can request an earlier full calculation. All
subsequent passes retain the ordinary limit so the fit can settle.
"""

import argparse
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from controls import copy_source, replace_once


def instrument(root):
    core = copy_source(root)
    replace_once(
        core / "Cargo.toml", "[features]\n", "[features]\nrefresh-probe = []\n"
    )
    example = core / "examples/rmc_gradient.rs"
    replace_once(
        example,
        '"setup_seconds": prepared.',
        """"probe": std::env::var("PROBE_MODE")?,
            "setup_seconds": prepared.""",
    )
    # Preserve the 10,000-attempt cooling schedule in conventional controls.
    # Sample only the best state and the elapsed clock, never draw random numbers.
    replace_once(
        example,
        "        }\n    }\n    let end = Instant::now();",
        """
        }
        let n = session.completed();
        eprintln!("move {} {} {} {}", n, start.elapsed().as_secs_f64(),
                  session.best().evaluation.score, session.current().evaluation.score);
        if n == 1 || n % 100 == 0 {
            eprintln!("spectrum {} {}", n,
                serde_json::to_string(&session.best().evaluation.datasets[0].chi)?);
        }
    }
    let end = Instant::now();""",
    )
    rmc = core / "src/xafs/rmc"
    f = rmc / "accelerated/multiple.rs"
    replace_once(
        f,
        "        let mut result = PathJacobian::default();",
        """        let probe = std::time::Instant::now();
        let mut result = PathJacobian::default();""",
    )
    replace_once(
        f,
        "\n        Ok(result)\n",
        """
        eprintln!("jacobian {}", probe.elapsed().as_secs_f64());
        Ok(result)
""",
    )
    f = rmc / "session/gradient/starts.rs"
    replace_once(
        f,
        "            let mut trial = evaluate_prepared_with(",
        """            let probe = Instant::now();
            let mut trial = evaluate_prepared_with(""",
    )
    replace_once(
        f,
        "            if !backtrack ||",
        """            eprintln!("exact {} {}", probe.elapsed().as_secs_f64(), trial.evaluation.score);
            if !backtrack ||""",
    )
    f = rmc / "session/gradient/combined.rs"
    replace_once(
        f,
        "        let mut memory = Vec::<Secant>",
        """
        // One process, one seed, one ordered sequence of local searches.
        static PASS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let pass = PASS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mode = std::env::var("PROBE_MODE").unwrap();
        let mut rows = Vec::new();
        let mut memory = Vec::<Secant>""",
    )
    replace_once(
        f,
        "            let mut direction = gradient.clone();",
        """            let probe = std::time::Instant::now();
            let mut direction = gradient.clone();""",
    )
    replace_once(
        f,
        "            progress(&fit);\n        }\n        Ok(fit)",
        """
            let seconds = probe.elapsed().as_secs_f64();
            let mut peak = 0_f64;
            let mut squared = 0_f64;
            let mut count = 0;
            for ((x, a), active) in fit.positions.iter().zip(self.anchor).zip(movable) {
                if *active {
                    let d = distance(*x, *a);
                    peak = peak.max(d);
                    squared += d*d;
                    count += 1;
                }
            }
            let rms = (squared / count as f64).sqrt();
            rows.push((seconds, peak, rms, fit.loss, fit.accepted_steps));
            progress(&fit);
            if pass < 3 && fit.accepted_steps > 0 && match mode.as_str() {
                "reference" => false,
                "every" => true,
                "short" => fit.accepted_steps >= [3, 6, 12][pass],
                "peak" => peak >= 0.08,
                "rms" => rms >= 0.04,
                _ => panic!("unknown mode"),
            } {
                break;
            }
        }
        for (s, peak, rms, loss, accepted) in rows {
            eprintln!("fast {pass} {s} {peak} {rms} {loss} {accepted}");
        }
        Ok(fit)""",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    out = parser.parse_args().out.resolve()
    out.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="rexafs-probe-") as temp:
        root = Path(temp)
        instrument(root)
        env = os.environ.copy()
        target = env.get("CARGO_TARGET_DIR", str(Path.cwd() / "target"))
        env.setdefault("CARGO_BUILD_BUILD_DIR", str(Path(target).resolve()))
        env["CARGO_TARGET_DIR"] = str(root / "target")
        subprocess.run(
            [
                "cargo",
                "build",
                "--release",
                "--locked",
                "--offline",
                "-p",
                "rexafs",
                "--features",
                "refeff-runner,refresh-probe",
                "--example",
                "rmc_gradient",
            ],
            check=True,
            env=env,
            cwd=root,
        )
        shutil.copy2(root / "target/release/examples/rmc_gradient", out / "rmc_probe")


if __name__ == "__main__":
    main()
