#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p target/m21

FULL_DEMOSAIC=0
FOLDER="/Volumes/tfcard2/DCIM/102_FUJI"
OUT=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --full-demosaic)
      FULL_DEMOSAIC=1
      shift
      ;;
    --out)
      OUT="$2"
      shift 2
      ;;
    -h|--help)
      echo "Usage: $0 [--full-demosaic] [--out FILE] [FOLDER]"
      exit 0
      ;;
    *)
      FOLDER="$1"
      shift
      ;;
  esac
done

if [[ -z "$OUT" ]]; then
  if [[ "$FULL_DEMOSAIC" == "1" ]]; then
    OUT="$PWD/target/m21/zoom-full-demosaic.json"
  else
    OUT="$PWD/target/m21/zoom.json"
  fi
fi

cargo build --locked --release -p loupers-ui
python3 - "$FOLDER" "$OUT" "$FULL_DEMOSAIC" <<'PY'
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time

folder = Path(sys.argv[1])
out = Path(sys.argv[2])
full_demosaic = sys.argv[3] == "1"
out.parent.mkdir(parents=True, exist_ok=True)
binary = Path("target/release/loupers")
cmd = [str(binary), "--read-only", "--folder", str(folder), "--bench-zoom", "--bench-out", str(out)]
if full_demosaic:
    cmd.append("--full-demosaic")

started = time.time_ns()
subprocess.run(cmd, timeout=300, check=True)
if not out.is_file() or out.stat().st_mtime_ns < started:
    sys.exit("Missing zoom report")

r = json.loads(out.read_text())
r["sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
out.write_text(json.dumps(r, indent=2) + "\n")
print(out.read_text(), flush=True)

guardrails = (
    r.get("guardrails_passed") is True
    and r.get("read_only") is True
    and len(r.get("photos", [])) == 5
    and r.get("full_peak") == 1
    and r.get("full_started") == 5
    and r.get("preview_peak", 99) <= 2
    and r.get("errors") == 0
)
if full_demosaic:
    guardrails = (
        guardrails
        and r.get("full_demosaic") is True
        and r.get("libraw_full_demosaic") == 5
        and r.get("embedded_full") == 0
        and r.get("libraw_half_full") == 0
    )

if not guardrails:
    sys.exit("Zoom guardrail check failed")
if not (r.get("passed") is True and 0 < r.get("peak_rss", 0) <= 400_000_000):
    sys.exit(
        f"Zoom 400 MB RSS gate exceeded: peak_rss={r.get('peak_rss')} bytes "
        f"(mode={r.get('decode_mode')}, guardrails_passed={r.get('guardrails_passed')})"
    )
PY
