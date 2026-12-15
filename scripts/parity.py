"""Validate the pinned feature inventory; planned features never report a pass."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

SHA = "dbdbe9428caea06c17d34a507c9216fe35abadc4"
PROJECTS_SHA256 = "7c730d775f4cb8b25cb18804fa95eb7a0d6a989c9c7a9b8a01fdb5d94305e566"


def feature_status(row):
    return 0 if row.get("status") == "implemented" else 2


def validate(inventory, root):
    errors = []
    if inventory.get("reference", {}).get("sha") != SHA:
        errors.append("reference must be pinned to Nancy v2.0.0")
    projects = "\n".join(sorted(p["kind"] + ":" + p["path"] for p in inventory["projects"]))
    if hashlib.sha256(projects.encode()).hexdigest() != PROJECTS_SHA256:
        errors.append("reference project inventory does not match the pinned release")
    packages = {p["name"] for p in inventory["projects"] if p["kind"] == "package"}
    owned = set()
    seen = set()
    for row in inventory["features"]:
        key = row["id"]
        if key in seen:
            errors.append(f"duplicate feature {key}")
        seen.add(key)
        if not row.get("sources") or not any(SHA in s for s in row["sources"]):
            errors.append(f"{key}: missing pinned source")
        if not isinstance(row.get("issue"), int):
            errors.append(f"{key}: missing implementing issue")
        if row.get("test_command") != ["python3", "scripts/parity.py", "--feature", key]:
            errors.append(f"{key}: missing executable test target")
        if row.get("status") not in {"planned", "partial", "implemented"}:
            errors.append(f"{key}: invalid status")
        owned.update(row.get("packages", []))
        if row.get("status") == "implemented":
            if not row.get("behavior_tests") or not row.get("behavior_commands"):
                errors.append(f"{key}: completed feature needs behavior tests")
            for test in row.get("behavior_tests", []):
                if not (root / test).is_file():
                    errors.append(f"{key}: missing behavior test {test}")
    errors.extend(f"unowned package {p}" for p in sorted(packages - owned))
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--feature", help="Run a completed feature's behavior tests; exit 2 for planned/partial work")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    inventory = json.loads((root / "docs/reference/nancy-v2.json").read_text())
    errors = validate(inventory, root)
    if errors:
        print("\n".join(errors))
        return 1
    if args.feature:
        row = next((r for r in inventory["features"] if r["id"] == args.feature), None)
        if row is None:
            print(f"Unknown feature: {args.feature}")
            return 1
        if feature_status(row):
            print(f"{row['id']}: {row['status']} (issue #{row['issue']}); behavior contract not complete")
            return 2
        for command in row["behavior_commands"]:
            result = subprocess.run(command, cwd=root)
            if result.returncode:
                return result.returncode
    print(f"Validated {len(inventory['features'])} feature contracts and {len(inventory['projects'])} reference projects")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
