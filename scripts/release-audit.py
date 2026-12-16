"""Reject silent parity gaps, changed release policy and stale package evidence."""
import hashlib
import importlib.util
import json
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("package_check", ROOT / "scripts/check-release.py")
package_check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(package_check)
PARITY_SPEC = importlib.util.spec_from_file_location("parity", ROOT / "scripts/parity.py")
parity = importlib.util.module_from_spec(PARITY_SPEC)
PARITY_SPEC.loader.exec_module(parity)
FEATURE_IDS_SHA256 = '6c95befc5b2b244fa9dc3495b583c0a3130245f91a648c743f078951290520d7'
DEFERRED = {"razor": 45, "markdown": 46, "liquid": 47, "mustache": 48, "spark": 49}
FEATURES = {"macros", "tls", "websockets", "tracing", "testing", "diagnostics"}


def validate(inventory, scope, manifest, proof, source_digest, archive_digest):
    errors = parity.validate(inventory, ROOT)
    rows = inventory["features"]
    ids = "\n".join(sorted(row["id"] for row in rows))
    if hashlib.sha256(ids.encode()).hexdigest() != FEATURE_IDS_SHA256:
        errors.append("release contract identities changed")
    if len(rows) != 77 or len(inventory["projects"]) != 37:
        errors.append("release requires all 77 contracts and 37 reference projects")
    gaps = {r["id"]: r["issue"] for r in rows if r["status"] != "implemented"}
    if gaps != DEFERRED:
        errors.append("unexpected or missing deferred parity contract")
    declared = {row["id"]: row["issue"] for row in scope["deferred_parity_features"]}
    if declared != DEFERRED or any(not row.get("decision") for row in scope["deferred_parity_features"]):
        errors.append("deferred contracts require explicit matching decisions")
    if {row["issue"] for row in scope["additional_followups"]} != {116, 117}:
        errors.append("SSVE grammar and Tera follow-ups must remain explicit")
    package = manifest["package"]
    if package["version"] != scope["version"] or package["rust-version"] != scope["rust_version"]:
        errors.append("version/MSRV does not match release scope")
    if package["license"] != "MIT" or package["publish"] is not False or scope["publication_enabled"] is not False:
        errors.append("MIT licensing and disabled publication policy changed")
    if set(manifest["features"]) - {"default"} != FEATURES or manifest["features"]["default"] or set(scope["supported_features"]) != FEATURES:
        errors.append("supported opt-in feature policy changed")
    if scope["nancy_reference"] != inventory["reference"]["sha"]:
        errors.append("release reference differs from parity reference")
    if scope["quality"] != {"crap_threshold": 30, "reference_projects": 37, "feature_contracts": 77}:
        errors.append("quality threshold/inventory policy changed")
    if proof.get("source_sha256") != source_digest or proof.get("package_sha256") != archive_digest:
        errors.append("stale source/package evidence; rerun just release-check")
    if proof.get("version") != package["version"] or proof.get("rust_version") != package["rust-version"]:
        errors.append("package evidence has wrong version/MSRV")
    if proof.get("consumers") != ["core", "full"] or proof.get("source_free") is not True:
        errors.append("missing source-free core/full consumer proof")
    if not proof.get("dependencies") or any(not row.get("license") for row in proof.get("dependencies", [])):
        errors.append("missing dependency license metadata")
    return errors


def inputs():
    inventory = json.loads((ROOT / "docs/reference/nancy-v2.json").read_text())
    scope = json.loads((ROOT / "docs/reference/release-scope.json").read_text())
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    proof = json.loads((ROOT / "target/release-audit.json").read_text())
    archive = ROOT / f"target/package/nancyrx-{manifest['package']['version']}.crate"
    return inventory, scope, manifest, proof, package_check.source_digest(), hashlib.sha256(archive.read_bytes()).hexdigest()


def main():
    try:
        errors = validate(*inputs())
    except (OSError, KeyError) as error:
        print(f"Missing release evidence: {error}; run just release-check")
        return 1
    if errors:
        print("\n".join(errors))
        return 1
    print("Audited 77 contracts / 37 projects, 5 explicit adapter deferrals, package metadata and fresh downstream evidence")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
