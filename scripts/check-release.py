"""Build actual packaged consumers without the checkout or template sources."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target/release-fixtures"

def run(arguments, cwd=ROOT, capture=False):
    result = subprocess.run(arguments, cwd=cwd, check=True, text=True,
        stdout=subprocess.PIPE if capture else None)
    return result.stdout if capture else None

def source_files():
    files = [ROOT / name for name in ["Cargo.toml", "Cargo.lock", "README.md", "LICENSE", "NOTICE"]]
    for directory in ["src", "docs", "examples"]:
        files.extend(path for path in (ROOT / directory).rglob("*") if path.is_file())
    return sorted(files)

def source_digest():
    digest = hashlib.sha256()
    for path in source_files():
        digest.update(path.relative_to(ROOT).as_posix().encode() + b"\0")
        digest.update(path.read_bytes() + b"\0")
    return digest.hexdigest()

def main():
    (ROOT / "target").mkdir(exist_ok=True)
    os.environ.setdefault("CARGO_BUILD_JOBS", os.environ.get("NANCY_CHECK_JOBS", "1"))
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    source_hash = source_digest()
    version = manifest["package"]["version"]
    dirty = bool(run(["git", "status", "--porcelain"], capture=True).strip())
    arguments = ["cargo", "package", "--locked", "--no-verify", "--target-dir", str(ROOT / "target")]
    if dirty:
        arguments.append("--allow-dirty")
    run(arguments)
    archive = ROOT / f"target/package/nancyrx-{version}.crate"
    allowed = {"src", "docs", "examples", "Cargo.toml", "Cargo.toml.orig", "Cargo.lock", "README.md", "LICENSE", "NOTICE", ".cargo_vcs_info.json"}
    with tempfile.TemporaryDirectory(prefix="release-smoke-", dir=ROOT / "target") as temporary:
        temporary = Path(temporary)
        with tarfile.open(archive) as package:
            names = package.getnames()
            for name in names:
                path = Path(name)
                assert len(path.parts) >= 2 and path.parts[0] == f"nancyrx-{version}" and path.parts[1] in allowed, name
                assert not any(part in {".aws", ".git", ".agents", ".codex", "target", "__pycache__"} for part in path.parts), name
            package.extractall(temporary / "package", filter="data")
        packaged = temporary / "package" / f"nancyrx-{version}"
        assert (packaged / "LICENSE").exists() and (packaged / "NOTICE").exists()
        assert (packaged / "Cargo.toml.orig").read_bytes() == (ROOT / "Cargo.toml").read_bytes()
        app = temporary / "consumer"
        shutil.copytree(ROOT / "tests/fixtures/release-consumer", app, ignore=shutil.ignore_patterns("target"))
        for file, old in [(app / "Cargo.toml", 'path = "../../.."'), (app / "extension/Cargo.toml", 'path = "../../../.."')]:
            file.write_text(file.read_text().replace(old, "path = " + json.dumps(str(packaged))))
        main_file = app / "src/main.rs"
        main_file.write_text(main_file.read_text().replace('"../../../../examples/support/nancyfx_guide.rs"', json.dumps(str(packaged / "examples/support/nancyfx_guide.rs"))))
        binaries = []
        for configuration, features in [("core", []), ("full", ["--features", "full"])]:
            run(["cargo", "build", "--locked", "--offline", "--manifest-path", str(app / "Cargo.toml"), "--target-dir", str(TARGET)] + features)
            binary = temporary / (configuration + (".exe" if os.name == "nt" else ""))
            shutil.copy2(TARGET / "debug" / ("release-consumer.exe" if os.name == "nt" else "release-consumer"), binary)
            binaries.append(binary)
        shutil.rmtree(app)
        shutil.rmtree(packaged)
        for binary in binaries:
            output = run([str(binary)], cwd=temporary, capture=True)
            assert "Packaged API, Forms UI, external extension, validation and native HTTP host passed" in output
        metadata = json.loads(run(["cargo", "metadata", "--format-version", "1", "--locked", "--all-features"], capture=True))
        dependencies = [{"name": package["name"], "version": package["version"], "license": package["license"], "source": package["source"]}
            for package in metadata["packages"] if package["source"] is not None]
        assert all(package["license"] for package in dependencies), "registry dependency is missing declared license metadata"
        assert source_digest() == source_hash, "sources changed during package verification; rerun"
        report = {"version": version, "rust_version": manifest["package"]["rust-version"],
            "compiler": run(["rustc", "--version"], capture=True).strip(), "dirty_checkout": dirty,
            "package_sha256": hashlib.sha256(archive.read_bytes()).hexdigest(), "source_sha256": source_hash,
            "files": names, "consumers": ["core", "full"], "source_free": True,
            "dependencies": sorted(dependencies, key=lambda package: (package["name"], package["version"]))}
        (ROOT / "target/release-audit.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Packaged core/full consumers, Forms UI/API, independent extension and native host passed without sources")

if __name__ == "__main__":
    main()
