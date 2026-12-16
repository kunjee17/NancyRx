"""Run the checked-in boundary seeds with ASan and bounded libFuzzer work."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]

def main():
    (ROOT / "target").mkdir(exist_ok=True)
    artifacts = ROOT / "target/fuzz-artifacts"
    artifacts.mkdir(exist_ok=True)
    env = os.environ.copy()
    env.setdefault("CARGO_BUILD_JOBS", os.environ.get("NANCY_CHECK_JOBS", "1"))
    with tempfile.TemporaryDirectory(prefix="fuzz-smoke-", dir=ROOT / "target") as directory:
        for seed in (ROOT / "fuzz/seeds/boundaries").iterdir():
            shutil.copy2(seed, Path(directory) / seed.name)
        subprocess.run(["cargo", "+nightly", "fuzz", "run", "boundaries", directory,
            "--fuzz-dir", "fuzz", "--dev", "--sanitizer", "address", "--jobs", "1",
            "--target-dir", str(ROOT / "target/fuzz-build"), "--", "-runs=256", "-seed=202610",
            "-max_len=4096", "-max_total_time=20", "-timeout=5", "-rss_limit_mb=2048",
            "-artifact_prefix=" + str(artifacts) + "/"], cwd=ROOT, env=env, check=True)
    print("ASan boundary fuzz smoke passed; regression artifacts live under target/fuzz-artifacts")

if __name__ == "__main__":
    main()
