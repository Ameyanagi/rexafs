"""Exercise the paired-scan CLI at its JSON boundary."""
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


class ReplicateTests(unittest.TestCase):
    def run_helper(self, validation):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            request = root / "request.json"
            scans = root / "scans.json"
            exafs = {"k": [2, 3], "chi": [1, 1]}
            request.write_text(json.dumps({"request": {"problem": {"datasets": [{"exafs": exafs}]}}}))
            scans.write_text(json.dumps({
                "k": exafs["k"], "train": [[1, -1], [3, -3]], "validation": validation,
            }))
            return subprocess.run(
                [sys.executable, str(Path(__file__).with_name("rmc-replicates.py")),
                 str(request), "--scans", str(scans), "--pairs", "20", "--seed", "5"],
                capture_output=True, text=True,
            )

    def test_rejects_one_shared_scan(self):
        result = self.run_helper([[2, -2], [1.0, -1.0]])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("identical source scan", result.stderr)

    def test_resamples_whole_scans_within_groups(self):
        result = self.run_helper([[0, 0], [4, -4]])
        self.assertEqual(result.returncode, 0, result.stderr)
        pairs = json.loads(result.stdout)["pairs"]
        self.assertEqual(len(pairs), 20)
        for pair in pairs:
            self.assertIn(pair["train"], [[1, -1], [2, -2], [3, -3]])
            self.assertIn(pair["validation"], [[0, 0], [2, -2], [4, -4]])
        # Independent groups can legitimately give identical resampled means.
        self.assertTrue(any(pair["train"] == pair["validation"] for pair in pairs))


if __name__ == "__main__":
    unittest.main()
