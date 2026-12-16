import copy
import importlib.util
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("release_audit", ROOT / "scripts/release-audit.py")
audit = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(audit)


class ReleasePolicyTests(unittest.TestCase):
    def setUp(self):
        self.data = list(copy.deepcopy(audit.inputs()))

    def errors(self):
        return audit.validate(*self.data)

    def test_current_candidate_has_explicit_scope_and_fresh_evidence(self):
        self.assertEqual(self.errors(), [])

    def test_silent_gap_and_omitted_contract_are_rejected(self):
        self.data[0]["features"][0]["status"] = "partial"
        self.assertIn("unexpected or missing deferred parity contract", self.errors())
        self.data[0]["features"].pop()
        self.assertTrue(any("77 contracts" in error for error in self.errors()))

    def test_changed_project_and_contract_identities_are_rejected(self):
        self.data[0]["projects"][0]["path"] = "unknown"
        self.data[0]["features"][0]["id"] = "invented"
        self.assertTrue(any("identities" in error for error in self.errors()))
        self.assertTrue(any("project inventory" in error for error in self.errors()))

    def test_unacknowledged_adapter_and_wrong_reference_are_rejected(self):
        self.data[1]["deferred_parity_features"].pop()
        self.data[1]["nancy_reference"] = "master"
        self.assertTrue(any("decisions" in error for error in self.errors()))
        self.assertTrue(any("reference differs" in error for error in self.errors()))

    def test_changed_feature_license_or_publication_policy_is_rejected(self):
        self.data[2]["features"]["default"] = ["diagnostics"]
        self.data[2]["package"]["publish"] = True
        self.assertTrue(any("feature policy" in error for error in self.errors()))
        self.assertTrue(any("publication policy" in error for error in self.errors()))

    def test_stale_source_archive_and_incomplete_consumers_are_rejected(self):
        self.data[3]["source_sha256"] = "stale"
        self.data[3]["package_sha256"] = "changed"
        self.data[3]["consumers"] = ["core"]
        self.data[3]["dependencies"][0]["license"] = None
        self.assertTrue(any("stale" in error for error in self.errors()))
        self.assertTrue(any("consumer proof" in error for error in self.errors()))
        self.assertTrue(any("license metadata" in error for error in self.errors()))


if __name__ == "__main__":
    unittest.main()
