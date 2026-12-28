"""Check the refined desktop result, project recovery and continued RMC export.

Supply the zero-attempt and 48-attempt project files, then the export folder
for each. An optional fifth path names the equivalent worker replay
of the measured copper request with four extra passes and no score target.
"""
import csv
from pathlib import Path
import sys

from desktop import fixture, seed
from project import read
from score import verify


def main(first, second, preview, continued, replay=None):
    reference = read(fixture)["request"]["problem"]
    original = None
    for path, folder, moves in ((first, preview, 0), (second, continued, 48)):
        saved = read(path)["rmc"]["saved"]
        assert saved == read(folder / "checkpoint.json")
        progress, cp = saved["progress"], saved["checkpoint"]
        assert cp["calculator"].startswith("rexafs-prepared-refeff-0.6.0-v1/")
        assert cp["settings"]["moves"]["seed"] == seed
        assert cp["settings"]["moves"]["steps"] == 48
        assert cp["problem"]["structures"] == reference["structures"]
        data, = cp["problem"]["datasets"]
        for key in ("exafs", "objective", "absorbers_by_structure"):
            assert data[key] == reference["datasets"][0][key]
        assert cp["initial"] == progress["initial"] and cp["best"] == progress["best"]
        assert cp["completed"] == progress["completed"] == len(cp["history"]) == moves
        assert progress["accepted"] == sum(m["accepted"] for m in cp["history"])
        with (folder / "search-history.csv").open() as f:
            assert len(list(csv.DictReader(f))) == moves
        assert not (folder / "gradient-updates.json").exists()
        report = read(folder / "gradient-fit.json")
        assert cp["gradient"] == report and "ensemble" not in report
        assert report["settings"]["jitter"] == 0.003 and report["steps"] == 16
        record = report["refinement"]
        assert record["pass_limit"] == len(record["passes"]) == 4
        score = report["trial_score"]
        assert report["outcome"] == "Accepted" and score < report["score_before"]
        assert report["score_before"] == cp["initial"]["evaluation"]["score"]
        for p in record["passes"]:
            assert p["score_before"] == score and 0 < p["steps"] <= 64
            assert p["trial_score"] < score
            score = p["trial_score"]
        assert f"retained gradient score {score:.7e}".replace("e-0", "e-") in (
            folder / "REPORT.md").read_text()
        if original is None:
            original = cp
            assert cp["best"] == cp["current"]
            assert score == cp["best"]["evaluation"]["score"]
            if replay:
                worker = read(replay)["checkpoint"]
                assert report == worker["gradient"] and cp["best"] == worker["best"]
        else:
            assert cp["gradient"] == original["gradient"]
            assert cp["initial"] == original["initial"]
            assert cp["best"]["evaluation"]["score"] <= score
        print(moves, "attempts,", progress["accepted"], "accepted, score",
              cp["best"]["evaluation"]["score"], verify(cp))


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
