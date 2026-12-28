"""Check saved copper projects before and after continuation and the final export.

Pass the three-generation project, the five-generation project and its
export folder, in that order. Write the five checked records to stdout.
The two extra generations are separate continuation requests.
"""
import csv
import json
from pathlib import Path
import sys

from desktop import fixture, seed
from score import verify


def read(path):
    return json.loads(path.read_bytes())


def main(first, second, export):
    earlier, later = [read(p)["rmc"]["saved"] for p in [first, second]]
    reference = read(fixture)["request"]["problem"]
    assert later == read(export / "checkpoint.json")
    for run, n in [(earlier, 3), (later, 5)]:
        cp = run["checkpoint"]["evolution"]
        progress = run["progress"]
        assert cp["completed"] == progress["completed"] == n
        assert cp["settings"]["generations"] == n
        assert cp["local_completed"] == progress["local_attempts"] == 6 * n
        assert cp["settings"]["local_steps"] == 1 and cp["settings"]["elite"] == 2
        assert cp["settings"]["population"] == len(cp["population"]) == 8
        assert len(cp["gradient_updates"]) == len(cp["history"]) == n
        assert cp["problem"] == run["request"]["problem"]
        assert cp["session"] == run["request"]["settings"]
        assert cp["session"]["moves"]["steps"] == cp["session"]["cooling"]["Linear"]["attempts"] == 48
        assert cp["session"]["adaptation"]["freeze_after"] == 38
        assert cp["problem"]["structures"] == reference["structures"]
        data, = cp["problem"]["datasets"]
        for key in ("exafs", "objective", "absorbers_by_structure"):
            assert data[key] == reference["datasets"][0][key]
        assert cp["population"][0] == progress["best"]
        assert sum(g["local_accepted"] for g in cp["history"]) == progress["accepted"]
        for state in cp["population"]:
            verify(dict(problem=cp["problem"], settings=cp["session"],
                        initial=progress["initial"], current=state, best=state))
    previous = earlier["checkpoint"]["evolution"]
    final = later["checkpoint"]["evolution"]
    assert earlier["progress"]["initial"] == later["progress"]["initial"]
    assert previous["history"] == final["history"][:3]
    assert previous["gradient_updates"] == final["gradient_updates"][:3]
    assert previous["gradient"] == final["gradient"] == read(export / "gradient-fit.json")
    assert final["gradient_updates"] == read(export / "gradient-updates.json")
    assert final["history"] == read(export / "evolution-generations.json")
    batch = final["gradient"]["ensemble"]
    assert batch["first_seed"] == seed and batch["total_steps"] == 128
    assert batch["statistics"]["accepted"] == batch["statistics"]["attempted"] == 8
    score = min(f["score"] for f in batch["statistics"]["fits"])
    assert score == final["gradient"]["trial_score"]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["generation", "gradient_trials", "score_before", "trial_score", "best_score",
                     "population_mean", "local_attempts", "local_accepted", "constraint_rejections"])
    for i, (check, record) in enumerate(zip(final["gradient_updates"], final["history"]), 1):
        assert check["generation"] == record["generation"] == i
        assert check["score_before"] == score
        assert record["local_attempts"] == 6
        assert record["best_score"] <= check["trial_score"] < score
        score = record["best_score"]
        if i in (3, 5):
            assert score == (earlier if i == 3 else later)["progress"]["best"]["evaluation"]["score"]
        writer.writerow([i, check["steps"], check["score_before"], check["trial_score"], score,
                         record["mean_score"], 6, record["local_accepted"],
                         record["local_constraint_rejected"]])


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
