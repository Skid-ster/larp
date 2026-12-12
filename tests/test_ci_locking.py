"""CI must use locked cargo, bounded jobs, and no persisted checkout creds."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CI = ROOT / ".github" / "workflows" / "ci.yml"


def job_block(text: str, job: str) -> str:
    m = re.search(rf"^  {re.escape(job)}:\n(.*?)(?=^  [A-Za-z0-9_-]+:\n|\Z)", text, re.M | re.S)
    assert m, f"job {job} not found"
    return m.group(1)


class CiLockingTests(unittest.TestCase):
    def setUp(self):
        self.text = CI.read_text(encoding="utf-8")

    def test_every_cargo_run_line_is_locked(self):
        lines = [l for l in self.text.splitlines() if re.search(r"run:.*\bcargo\b", l)]
        self.assertTrue(lines, "no cargo run lines found")
        for line in lines:
            self.assertIn("--locked", line, line)

    def test_hygiene_job_timeout_and_no_persisted_creds(self):
        block = job_block(self.text, "hygiene")
        self.assertIn("timeout-minutes: 10", block)
        self.assertIn("persist-credentials: false", block)

    def test_windows_job_timeout_and_no_persisted_creds(self):
        block = job_block(self.text, "windows-build-test")
        self.assertIn("timeout-minutes: 45", block)
        self.assertIn("persist-credentials: false", block)


if __name__ == "__main__":
    unittest.main()
