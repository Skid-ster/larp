"""Negative TMin is clamped to +0 (NaN kept) in the seven hand-written
ray-query shader replacements, at every listed tmin assignment site."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPLACE = ROOT / "shaders" / "replace"

# file -> [(clamp assignment fragment, expected count), ...]
# 15 sites: 02737 x1, 0873 x1, 51ad x1, a1b20 x2, afeea x2, b0f7 x4, e8c9 x4.
SITES = {
    "02737aba304c298a.compute.hlsl": [
        ("float _687c = (_687 > 0.0f || isnan(_687)) ? _687 : 0.0f;", 1),
    ],
    "0873f80dd84a3c5c.compute.hlsl": [
        ("float _1148 = (_1145 > 0.0f || isnan(_1145)) ? _1145 : 0.0f;", 1),
    ],
    "51ada146938b49a2.compute.hlsl": [
        ("float _1144 = (_1141 > 0.0f || isnan(_1141)) ? _1141 : 0.0f;", 1),
    ],
    "a1b20bc47e3c9597.compute.hlsl": [
        ("float rq_tmin = (_1101 > 0.0f || isnan(_1101)) ? _1101 : 0.0f;", 1),
        ("float rq_tmin = (_8294 > 0.0f || isnan(_8294)) ? _8294 : 0.0f;", 1),
    ],
    "afeea48bbb9913ad.compute.hlsl": [
        ("float _3962c = (_3962 > 0.0f || isnan(_3962)) ? _3962 : 0.0f;", 1),
        ("float _4045c = (_4045 > 0.0f || isnan(_4045)) ? _4045 : 0.0f;", 1),
    ],
    "b0f711280e298008.compute.hlsl": [
        ("float site1_tmin = (_2712 > 0.0f || isnan(_2712)) ? _2712 : 0.0f;", 1),
        ("float site2_tmin = (_2772 > 0.0f || isnan(_2772)) ? _2772 : 0.0f;", 1),
        ("float site3_tmin = (_2712 > 0.0f || isnan(_2712)) ? _2712 : 0.0f;", 1),
        ("float site4_tmin = (_9435 > 0.0f || isnan(_9435)) ? _9435 : 0.0f;", 1),
    ],
    "e8c962358d862e3f.compute.hlsl": [
        ("float rq2_tmin = (_3933 > 0.0f || isnan(_3933)) ? _3933 : 0.0f;", 1),
        ("float rq3_tmin = (_3972 > 0.0f || isnan(_3972)) ? _3972 : 0.0f;", 1),
        ("float rq4_tmin = (_11117 > 0.0f || isnan(_11117)) ? _11117 : 0.0f;", 1),
        ("float rq5_tmin = (_11149 > 0.0f || isnan(_11149)) ? _11149 : 0.0f;", 1),
    ],
}


class TMinClampTests(unittest.TestCase):
    def test_every_listed_tmin_site_carries_the_isnan_preserving_clamp(self):
        total = 0
        for filename, sites in SITES.items():
            text = (REPLACE / filename).read_text(encoding="utf-8")
            for fragment, expected in sites:
                total += expected
                with self.subTest(file=filename, fragment=fragment):
                    self.assertGreaterEqual(text.count(fragment), expected)
        self.assertEqual(total, 15)


if __name__ == "__main__":
    unittest.main()
