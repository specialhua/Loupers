#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p target/m21
cargo build --locked --release -p loupers-ui
out="$PWD/target/m21/zoom.json"
python3 - "${1:-/Volumes/tfcard2/DCIM/102_FUJI}" "$out" <<'PY'
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time

folder, out = map(Path, sys.argv[1:])
binary = Path("target/release/loupers")
started = time.time_ns()
subprocess.run([binary, "--read-only", "--folder", folder, "--bench-zoom",
                "--bench-out", out], timeout=150, check=True)
if not out.is_file() or out.stat().st_mtime_ns < started:
    sys.exit("Missing zoom report")
r = json.loads(out.read_text())
r["sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
out.write_text(json.dumps(r, indent=2) + "\n")
print(out.read_text(), flush=True)
if not (r["passed"] and r["read_only"] and len(r["photos"]) == 5
        and r["full_peak"] == 1 and r["full_started"] == 5
        and not r["errors"] and 0 < r["peak_rss"] <= 400_000_000):
    sys.exit("Zoom gate failed")
PY
