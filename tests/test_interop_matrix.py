"""Offline tests for the evidence matrix; no GPU or third-party packages."""

import copy
import json
from pathlib import Path
import tempfile
import unittest
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from interop_matrix import load_records, to_markdown, validate_record  # noqa: E402


BASE = {
    "schema_version": 1,
    "id": "sample-001",
    "date": "2026-11-17",
    "gpu": "GTX 750",
    "driver": "550.163.01",
    "session": "x11",
    "compositor": "unknown",
    "consumer": "GTK4",
    "transport": "opaque_fd_gl",
    "scope": "gtk-handoff",
    "outcome": "pass",
    "evidence": ["docs/terminal-at01-provenance.md"],
    "notes": "Vulkan-to-GTK texture handoff only",
}


class InteropMatrixTests(unittest.TestCase):
    def test_valid_observation(self):
        self.assertEqual(validate_record(copy.deepcopy(BASE), "test")["outcome"], "pass")

    def test_pass_requires_provenance(self):
        data = copy.deepcopy(BASE)
        data["evidence"] = []
        with self.assertRaisesRegex(ValueError, "requires at least one evidence"):
            validate_record(data, "test")

    def test_unknown_transport_allowed_only_as_explicit_value(self):
        data = copy.deepcopy(BASE)
        data["transport"] = "native-fd-magic"
        with self.assertRaisesRegex(ValueError, "transport must be"):
            validate_record(data, "test")
        data["transport"] = "unknown"
        data["outcome"] = "untested"
        self.assertEqual(validate_record(data, "test")["outcome"], "untested")

    def test_invalid_date_and_schema(self):
        data = copy.deepcopy(BASE)
        data["date"] = "2026-13-32"
        with self.assertRaisesRegex(ValueError, "invalid date"):
            validate_record(data, "test")
        data = copy.deepcopy(BASE)
        data["schema_version"] = True
        with self.assertRaisesRegex(ValueError, "schema_version"):
            validate_record(data, "test")

    def test_duplicate_id_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in ("a.json", "b.json"):
                (Path(tmp) / name).write_text(json.dumps(BASE), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "duplicate record id"):
                load_records([Path(tmp) / "b.json", Path(tmp) / "a.json"])

    def test_markdown_is_sorted_and_escaped(self):
        with tempfile.TemporaryDirectory() as tmp:
            a = copy.deepcopy(BASE)
            a["id"] = "later"
            a["date"] = "2026-11-18"
            a["gpu"] = "Card | X"
            b = copy.deepcopy(BASE)
            b["id"] = "earlier"
            paths = []
            for name, rec in (("b", a), ("a", b)):
                path = Path(tmp) / (name + ".json")
                path.write_text(json.dumps(rec), encoding="utf-8")
                paths.append(path)
            records = load_records(paths)
            self.assertEqual([x["id"] for x in records], ["earlier", "later"])
            result = to_markdown(records)
            self.assertIn("Card \\| X", result)
            self.assertLess(result.index("**earlier**"), result.index("**later**"))


if __name__ == "__main__":
    unittest.main()
