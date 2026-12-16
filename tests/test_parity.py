import copy
import importlib.util
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("parity", ROOT / "scripts/parity.py")
parity = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(parity)


class ParityInventoryTests(unittest.TestCase):
    def setUp(self):
        self.inventory = json.loads((ROOT / "docs/reference/nancy-v2.json").read_text())

    def test_complete_inventory_has_no_unowned_packages(self):
        self.assertEqual(parity.validate(self.inventory, ROOT), [])

    def test_a_missing_package_owner_is_reported(self):
        for row in self.inventory["features"]:
            row["packages"] = [p for p in row["packages"] if p != "Nancy.Authentication.Basic"]
        self.assertTrue(any("unowned package Nancy.Authentication.Basic" in e for e in parity.validate(self.inventory, ROOT)))

    def test_removing_a_reference_project_is_rejected(self):
        self.inventory["projects"].pop()
        self.assertTrue(any("reference project inventory" in e for e in parity.validate(self.inventory, ROOT)))

    def test_reference_changes_and_duplicate_rows_are_rejected(self):
        self.inventory["reference"]["sha"] = "master"
        self.inventory["features"].append(copy.deepcopy(self.inventory["features"][0]))
        errors = parity.validate(self.inventory, ROOT)
        self.assertTrue(any("pinned" in e for e in errors))
        self.assertTrue(any("duplicate feature" in e for e in errors))

    def test_completed_features_need_existing_behavior_tests(self):
        row = self.inventory["features"][0]
        row["status"] = "implemented"
        row["behavior_tests"] = ["tests/does-not-exist.rs"]
        self.assertTrue(any("missing behavior test" in e for e in parity.validate(self.inventory, ROOT)))

    def test_source_issue_and_target_are_required(self):
        row = self.inventory["features"][0]
        row["sources"] = []
        row["issue"] = None
        row["test_command"] = []
        errors = parity.validate(self.inventory, ROOT)
        self.assertGreaterEqual(len(errors), 3)

    def test_future_features_are_not_reported_as_implemented(self):
        row = next(r for r in self.inventory["features"] if r["id"] == "tracing")
        self.assertEqual(parity.feature_status(row), 2)
        self.assertEqual(parity.feature_status({"status": "implemented"}), 0)


if __name__ == "__main__":
    unittest.main()
