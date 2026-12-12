"""Every docs/agents/*.md named in AGENTS.md exists; the new docs are named."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

NEW_DOCS = [
    "concurrency.md",
    "errors.md",
    "git.md",
    "hot-paths.md",
    "shaders.md",
    "unsafe.md",
    "verifying.md",
]


class AgentDocsTests(unittest.TestCase):
    def setUp(self):
        self.agents = (ROOT / "AGENTS.md").read_text(encoding="utf-8")

    def test_every_named_agent_doc_exists(self):
        named = sorted(set(re.findall(r"docs/agents/([A-Za-z0-9_-]+\.md)", self.agents)))
        self.assertTrue(named, "AGENTS.md names no docs/agents/*.md")
        for name in named:
            with self.subTest(named=name):
                self.assertTrue((ROOT / "docs" / "agents" / name).is_file(), name)

    def test_every_new_doc_is_named_in_agents(self):
        for name in NEW_DOCS:
            with self.subTest(new=name):
                self.assertIn(f"docs/agents/{name}", self.agents)
                self.assertTrue((ROOT / "docs" / "agents" / name).is_file(), name)


if __name__ == "__main__":
    unittest.main()
