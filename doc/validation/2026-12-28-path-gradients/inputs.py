"""Prepare the wider Cu fit, or check the requests used for a saved run."""

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "2026-12-28-gradient"))
from desktop import fixture
from score import score


def request(radius, cache):
    raw = json.loads(fixture.read_bytes())
    q = raw["request"]
    (d,) = q["problem"]["datasets"]
    d["source"]["options"]["transform"]["rmax"] = d["objective"]["R"]["rmax"] = 5.0
    # Normalize to the power of the measured signal in the new fit window.
    ex = d["exafs"]
    ex["weight"] = 1.0
    ex["weight"] = 1.0 / sum(score(d, [0.0] * len(ex["k"])))
    q["calculator"]["path_radius"] = q["catalogue"]["radius"] = radius
    q["calculator"]["cluster_radius"] = max(6.0, radius + 0.4)
    if cache is not None:
        q["cache_mib"] = cache
    return raw


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("directory", type=Path)
    p.add_argument("--write", action="store_true", help="Create fresh input files.")
    a = p.parse_args()
    if a.write:
        a.directory.mkdir()
    for name, radius, cache in [
        ("input-5.2", 5.2, None),
        ("input-5.6", 5.6, None),
        ("input-6.0", 6.0, None),
        ("matched", 5.2, 512),
    ]:
        path = a.directory / f"{name}.json"
        data = request(radius, cache)
        if a.write:
            with path.open("x") as f:
                json.dump(data, f, allow_nan=False)
        assert json.loads(path.read_bytes()) == data, name


if __name__ == "__main__":
    main()
