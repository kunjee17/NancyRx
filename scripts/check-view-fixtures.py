"""Verify real build-time templates and source-free execution, serially."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target" / "view-fixtures"


def run(arguments, success=True, cwd=ROOT):
    result = subprocess.run(arguments, cwd=cwd, capture_output=True, text=True)
    if (result.returncode == 0) != success:
        raise RuntimeError(" ".join(map(str, arguments)) + "\n" + result.stdout + result.stderr)
    return result


def main():
    fixtures = ROOT / "tests" / "fixtures"
    for fixture in ["compiled-views", "invalid-compiled-view"]:
        run(["cargo", "fmt", "--manifest-path", str(fixtures / fixture / "Cargo.toml"), "--", "--check"])
    with tempfile.TemporaryDirectory(prefix="nancyrx-view-fixtures-") as temporary:
        temporary = Path(temporary)
        example = temporary / "compiled-views"
        shutil.copytree(fixtures / "compiled-views", example)
        manifest = example / "Cargo.toml"
        manifest.write_text(manifest.read_text().replace('path = "../../.."', "path = " + json.dumps(str(ROOT))))
        run(["cargo", "build", "--locked", "--manifest-path", str(manifest), "--target-dir", str(TARGET)])
        shutil.rmtree(example / "templates")
        binary = TARGET / "debug" / ("nancyrx-compiled-views.exe" if os.name == "nt" else "nancyrx-compiled-views")
        result = run([str(binary)], cwd=temporary)
        assert "outputs match" in result.stdout
        print("Build-time views run without template sources; runtime and compiled outputs match")
    invalid = run(["cargo", "check", "--locked", "--manifest-path", str(fixtures / "invalid-compiled-view" / "Cargo.toml"), "--target-dir", str(TARGET)], success=False)
    assert "template" in invalid.stderr.lower() and "src/main.rs" in invalid.stderr
    print("Invalid template rejected at compile time with a source location")


if __name__ == "__main__":
    main()
