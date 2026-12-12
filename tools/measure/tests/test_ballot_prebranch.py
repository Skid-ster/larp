"""Denoise ballots must reuse the ballot taken before the first-lane branch.

dxc -O3 copies a WaveActiveBallot written after that branch into both arms,
so lanes after the first count one lane too few and a denoise record is lost.
"""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]

# (file, lhs, pre-branch var, duplicate ballot arg)
SITES = [
    ("002e93a6cc2aa355", "_17706", "_17685", "_17684"),
    ("002e93a6cc2aa355", "_17769", "_17750", "_17749"),
    ("0e64f14fae060d04", "_19400", "_19379", "_19378"),
    ("0e64f14fae060d04", "_19466", "_19447", "_19446"),
    ("96ccb14ef981fd85", "_22470", "_22449", "_22448"),
    ("96ccb14ef981fd85", "_22536", "_22517", "_22516"),
    ("dbdbf36298727135", "_33460", "_33431", "_33430"),
    ("dbdbf36298727135", "_33546", "_33515", "_33514"),
]


class BallotPrebranchTests(unittest.TestCase):
    def test_all_eight_assignments_use_pre_branch_vars(self):
        for stem, lhs, pre, arg in SITES:
            with self.subTest(site=lhs):
                text = (ROOT / "shaders" / "replace" / f"{stem}.compute.hlsl").read_text(
                    encoding="utf-8", errors="ignore"
                )
                self.assertIn(f"uint4 {lhs} = {pre};", text)
                self.assertNotIn(f"uint4 {lhs} = WaveActiveBallot({arg});", text)
                # The pre-branch var really is that ballot, taken before reuse.
                self.assertIn(f"uint4 {pre} = WaveActiveBallot({arg});", text)


if __name__ == "__main__":
    unittest.main()
