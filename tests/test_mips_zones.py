"""Traced mip-store waits are distinguishable from the trimming before copies."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MIPS = ROOT / "crates" / "larp-gpu" / "src" / "mips.rs"

ZONES = [
    "mips: take queued operations",
    "mips: check card memory budget",
    "mips: check texture heap usage",
    "mips: acquire store for submission",
    "mips: trim retained textures for submission",
]


class MipsZoneTests(unittest.TestCase):
    def setUp(self):
        self.text = MIPS.read_text(encoding="utf-8")

    def test_take_queued_operations_zone_exists(self):
        self.assertTrue('zone_fine!("mips: take queued operations")' in self.text)

    def test_figures_zone_exists(self):
        self.assertTrue('zone_fine!("mips: check card memory budget")' in self.text)

    def test_texheap_zone_exists(self):
        self.assertTrue('zone_fine!("mips: check texture heap usage")' in self.text)

    def test_trim_store_zones_exist(self):
        self.assertTrue('zone_fine!("mips: acquire store for submission")' in self.text)
        self.assertTrue('zone_fine!("mips: trim retained textures for submission")' in self.text)

    def test_all_zone_names_present(self):
        for zone in ZONES:
            with self.subTest(zone=zone):
                self.assertTrue(f'zone_fine!("{zone}")' in self.text, zone)


if __name__ == "__main__":
    unittest.main()
