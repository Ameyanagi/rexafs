"""Measure the desktop worker in fresh processes or verify a completed run offline.

Run with Python 3, NumPy and macOS time -l. Use a fresh output directory.
Run without -O to keep every numerical check active. The first feedback from
the worker is not a fit. Measure from spawn to Finished after the file write.
"""
import argparse
import csv
from datetime import datetime, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import time

from score import verify

if not __debug__:
    raise SystemExit("Do not disable assertions.")
here = Path(__file__).resolve().parent
fixture = here.parent / "2026-12-28-refeff" / "input.json"
assert hashlib.sha256(fixture.read_bytes()).hexdigest() == "8b6486c1735178c2a882185407c4c1540956fbf1f2a764850cf1e73498ecf191"
target = 0.0765648737567
reference = "117ba9fe8017fdf2a1a52dc895dc87b1aa193e06214b5226df65fd4779731c8f"
env = dict(os.environ, RAYON_NUM_THREADS="10", REFEFF_CACHE="audit")
seed = 20260918


def digest(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()).hexdigest()


def tasks(suite):
    # Each item specifies name, binary, starts, Monte Carlo limit, target, prior run.
    if suite == "smoke":
        yield "old", "050", 0, 48, None, None
        yield "new", "060", 0, 48, None, None
        yield "gradient", "060", 1, 48, None, None
        yield "continue", "060", 0, 48, None, "gradient"
        yield "target", "060", 1, 10000, target, None
        yield "eight", "060", 8, 48, None, None
    if suite == "target":
        for i in range(1, 5):
            for starts in ([0, 1] if i % 2 else [1, 0]):
                yield f"pair{i}-{'gradient' if starts else 'rmc'}", "060", starts, 10000, target, None
    if suite == "refine":
        methods = [(n, p) for n in (1, 8) for p in (0, 4, 32)]
        for i in range(len(methods)):
            for n, p in methods[i:] + methods[:i]:
                label = f"seed{seed + 1000 * i}-{n}starts-{p}passes"
                yield label, "060", n, 10000, None, None, p
    if suite == "transfer":
        # Round-number goals, including three seeds outside the original replay.
        for i in range(4):
            for j, goal in enumerate((0.2, 0.1)):
                for starts in ([0, 1] if (i + j) % 2 else [1, 0]):
                    name = f"seed{seed+i}-{goal}-{'gradient' if starts else 'rmc'}"
                    yield name, "060", starts, 10000, goal, None
    if suite == "budget":
        yield "old", "050", 0, 10000, None, None
        yield "gradient", "060", 1, 10000, None, None
        yield "new", "060", 0, 10000, None, None
        yield "continue", "060", 0, 10000, None, "gradient"
        yield "eight", "060", 8, 10000, None, None
        yield "thirtytwo", "060", 32, 10000, None, None
    if suite == "old-smoke":
        yield "old", "050", 0, 48, None, None
    if suite == "new-smoke":
        yield from list(tasks("smoke"))[1:]


def trial_seed(label):
    return int(label.split("-")[0][4:]) if label.startswith("seed") else seed


def collect(directory, item, binaries):
    label, version, starts, limit, goal, prior, *passes = item
    exe = binaries / ("worker-" + version)
    restart = directory / prior / "run.json" if prior else "-"
    location = directory / label
    location.mkdir()
    args = ["/usr/bin/time", "-l", str(exe), str(fixture), str(location / "run.json"),
            str(starts), str(limit), "-" if goal is None else str(goal), str(restart)]
    meta = dict(label=label, engine={"050":"0.5.0","060":"0.6.0"}[version],
                executable_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                starts=starts, limit=limit, goal=goal, prior=prior, passes=passes[0] if passes else 0,
                started=datetime.now(timezone.utc).isoformat(timespec="seconds"))
    print(meta["started"], label, flush=True)
    (location / "meta.json").write_text(json.dumps(meta, indent=2))
    with (location / "load.log").open("x") as load:
        load.writelines(capture_load())
    with (location / "out.json").open("xb") as out, (location / "time.log").open("xb") as log:
        t0 = time.perf_counter()
        worker_env = dict(env, REXAFS_REPLAY_SEED=str(trial_seed(label)),
                          REXAFS_REPLAY_PASSES=str(meta["passes"]))
        p = subprocess.run(args, env=worker_env, cwd=location, stdout=out, stderr=log, timeout=900)
        seconds = time.perf_counter() - t0
    with (location / "load.log").open("a") as load:
        load.writelines(capture_load())
    meta.update(returncode=p.returncode, process_seconds=seconds)
    (location / "meta.json").write_text(json.dumps(meta, indent=2))
    if p.returncode:
        raise RuntimeError((location / "time.log").read_text()[-800:])


def capture_load():
    # Keep process names only. Command-line arguments may contain private paths.
    snapshot = subprocess.check_output(["ps", "-Acro", "pcpu,comm"], text=True)
    return [datetime.now(timezone.utc).isoformat(timespec="seconds")+"\n",
            *snapshot.splitlines(keepends=True)[:11]]


def check(directory, item):
    label, version, starts, limit, goal, prior, *passes = item
    location = directory / label
    read = lambda name: json.loads((location / name).read_bytes())
    meta, summary, run = read("meta.json"), read("out.json"), read("run.json")
    assert meta["returncode"] == 0 and meta["label"] == label
    assert meta.get("passes", 0) == (passes[0] if passes else 0)
    assert (meta["starts"], meta["limit"], meta["goal"], meta["prior"]) == (starts, limit, goal, prior)
    engine = {"050":"0.5.0","060":"0.6.0"}[version]
    assert meta["engine"] == engine
    cp, progress = run["checkpoint"], run["progress"]
    assert cp["calculator"].startswith("rexafs-prepared-refeff-" + engine + "-v1/")
    assert progress["initial"] == cp["initial"] and progress["best"] == cp["best"]
    assert summary["initial"] == cp["initial"]["evaluation"]["score"] == 3.332945866443658
    assert summary["status"] == run["status"]
    assert run["request"]["workers"] == 10 and run["request"]["parallel_paths"]
    assert progress["cache"]["contexts"] == 256
    assert progress["cache"]["bytes"] <= progress["cache"]["limit_bytes"] == 256 * 2**20
    assert progress["structural"] and not progress.get("structural_error")
    assert progress["structural"]["settings"]["stride"] == 100
    assert cp["settings"]["moves"]["steps"] == limit
    assert cp["settings"]["moves"]["seed"] == trial_seed(label)
    assert cp["settings"]["stopping"]["target_score"] == goal
    assert cp["settings"].get("energy_refinement") is None
    assert cp["completed"] == len(cp["history"]) == summary["attempts"] == progress["completed"]
    assert summary["accepted"] == sum(x["accepted"] for x in cp["history"])
    best = cp["best"]["evaluation"]["score"]
    assert best == summary["best"] and math.isfinite(best)
    report = cp.get("gradient")
    if starts:
        assert report and cp["completed"] == 0 and cp["best"] == cp["current"]
        assert report["settings"]["max_steps"] == 16 and report["steps"] <= 16
        assert report["settings"]["jitter"] == (0.003 if starts == 1 else 0.015)
        checked = summary["initial"]
        if report["outcome"] == "Accepted":
            checked = report["trial_score"]
            assert checked < summary["initial"]
        if starts > 1:
            ensemble = report["ensemble"]
            stats = ensemble["statistics"]
            assert stats["attempted"] == starts
            assert stats["accepted"] == len(stats["fits"])
            if stats["fits"]:
                assert checked == min(f["score"] for f in stats["fits"])
                assert any(f["seed"] == ensemble["selected_seed"] and f["score"] == checked for f in stats["fits"])
        if passes and passes[0]:
            record = report["refinement"]
            assert record["pass_limit"] == passes[0] and len(record["passes"]) <= passes[0]
            improving = report["outcome"] == "Accepted"
            for update in record["passes"]:
                assert improving and checked == update["score_before"] and 0 <= update["steps"] <= 64
                assert goal is None or checked > goal
                candidate = update["trial_score"]
                improving = candidate is not None and candidate < checked
                if improving:
                    checked = candidate
            assert len(record["passes"]) == passes[0] or not improving or (goal is not None and checked <= goal)
        else:
            assert "refinement" not in report
        assert checked == best
    elif prior:
        saved = json.loads((directory / prior / "run.json").read_bytes())["checkpoint"]
        assert report == saved["gradient"] and cp["initial"] == saved["initial"]
        assert cp["completed"] == limit and best <= saved["best"]["evaluation"]["score"]
    else:
        assert not report
        if goal is None:
            assert cp["completed"] == limit
        elif best <= goal:
            assert next(h["step"] for h in cp["history"] if h["best_score"] <= goal) == cp["completed"]
        else:
            assert cp["completed"] == limit
    num = digest({k:v for k,v in cp.items() if k != "calculator"})
    if goal is None and not starts and not prior and limit == 10000:
        assert summary["accepted"] == 4036 and best == target and num == reference, (best, num)
    log = (location / "time.log").read_text()
    rss = int(re.search(r"(\d+)\s+maximum resident set size", log)[1])
    footprint = int(re.search(r"(\d+)\s+peak memory footprint", log)[1])
    trials = ((report.get("ensemble") or {}).get("total_steps", report["steps"]) if starts else 0)
    extra = {}
    if passes:
        updates = report.get("refinement", {}).get("passes", [])
        extra = dict(pass_limit=passes[0], completed_passes=len(updates),
                     extra_trials=sum(p["steps"] for p in updates))
    return dict(label=label, engine=engine, seed=trial_seed(label), started=meta["started"], target=goal,
                hit=(best <= goal if goal is not None else None), starts=starts, trials=trials,
                proxy_loss=report["proxy_loss"] if report and starts else None,
                candidate=report["trial_score"] if report and starts else None,
                attempts=cp["completed"], accepted=summary["accepted"], best=best,
                worker_s=summary["worker_seconds"], process_s=meta["process_seconds"],
                peak_rss_bytes=rss, peak_footprint_bytes=footprint,
                exact_paths=progress["cache"]["exact"], structural_skips=progress["structural"]["skipped_samples"],
                numerical_sha256=num, **verify(cp), **extra)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=["smoke","target","budget","transfer","refine","old-smoke","new-smoke"])
    parser.add_argument("directory", type=Path)
    parser.add_argument("--binaries", type=Path, help="Run using these binaries. Omit to verify saved results.")
    args = parser.parse_args()
    out = args.directory.resolve()
    if args.binaries:
        out.mkdir()
    rows = []
    for item in tasks(args.suite):
        if args.binaries:
            collect(out, item, args.binaries.resolve())
        row = check(out, item)
        rows.append(row)
        print(row["label"], row["attempts"], row["trials"], row["best"],
              f'{row["worker_s"]:.6f} s', f'{row["peak_rss_bytes"]/2**20:.1f} MiB', flush=True)
    if args.suite in ("smoke","budget"):
        by_label = {x["label"]:x for x in rows}
        assert by_label["old"]["numerical_sha256"] == by_label["new"]["numerical_sha256"]
    if args.suite == "target":
        for starts in (0,1):
            assert len({x["numerical_sha256"] for x in rows if x["starts"] == starts}) == 1
    if args.suite == "refine":
        for selected in {r["seed"] for r in rows}:
            for starts in (1, 8):
                group = sorted([r for r in rows if r["starts"] == starts and r["seed"] == selected],
                               key=lambda r: r["pass_limit"])
                assert [r["pass_limit"] for r in group] == [0, 4, 32]
                assert len({r["candidate"] for r in group}) == 1
                assert group[0]["best"] >= group[1]["best"] >= group[2]["best"]
                batches = [json.loads((out / r["label"] / "run.json").read_bytes())["checkpoint"]["gradient"]
                           for r in group]
                short, long = [b.pop("refinement")["passes"] for b in batches[1:]]
                assert short == long[:len(short)] and batches[0] == batches[1] == batches[2]
    if args.binaries:
        with (out / "timings.csv").open("x") as f:
            writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    else:
        with (out / "timings.csv").open() as f:
            assert list(csv.DictReader(f)) == [
                {k:("" if v is None else str(v)) for k,v in row.items()} for row in rows
            ]


if __name__ == "__main__":
    main()
