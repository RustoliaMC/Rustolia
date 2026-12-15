"""Run a local, optional comparison using an independent Pumpkin checkout."""
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
PIN = "417e282b3db96b26c26622503dfca7a7f21986ae"


def main():
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 parity/perf/compare-nbt.py /path/to/Pumpkin")
    other = Path(sys.argv[1]).resolve(strict=True)
    revision = subprocess.check_output(
        ["git", "-C", other, "rev-parse", "HEAD"], text=True
    ).strip()
    if revision != PIN:
        raise SystemExit(f"Expected the Java 26.3 comparison revision {PIN}")
    dest = ROOT / "target/comparison/nbt"
    dest.mkdir(parents=True, exist_ok=True)
    # The optional dependency stays in a separate, ignored package.
    manifest = f'''[workspace]
[package]
name = "rustolia-nbt-comparison"
version = "0.0.0"
edition = "2024"
publish = false

[[bin]]
name = "compare-nbt"
path = {json.dumps(str(ROOT / "parity/perf/nbt.rs"))}

[dependencies]
rustolia = {{ path = {json.dumps(str(ROOT))} }}
pumpkin-nbt = {{ path = {json.dumps(str(other / "crates/pumpkin-nbt"))} }}
'''
    (dest / "Cargo.toml").write_text(manifest)
    subprocess.run(["cargo", "run", "--release", "--jobs", "2"], cwd=dest, check=True)


if __name__ == "__main__":
    main()
