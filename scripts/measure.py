"""Run one fresh window per renderer. Preserve the intervals for independent analysis."""
import csv
import hashlib
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import time

out = Path(sys.argv[1])
with (out / "media.csv").open() as f:
    rows = list(csv.reader(f))
rates = {n: median(float(row[2]) for row in rows if row[0] == n)
         for n in ("1", "4")}
print("median decodes/s", rates, "speedup", round(rates["4"] / rates["1"], 3), flush=True)
for backend in ("wgpu", "glow"):
    binary = out / backend
    report = out / (backend + ".json")
    pending = out / f"{backend}.{os.getpid()}.json"
    cmd = [binary, "--folder", sys.argv[2], "--folder-b", sys.argv[3],
           "--bench-scroll", "--bench-out", pending]
    env = os.environ.copy()
    env["M0_LAUNCH"] = str(time.time())
    subprocess.run(cmd, env=env, check=True, timeout=240)
    data = json.loads(pending.read_text())
    assert data["backend"] == backend
    data["binary_bytes"] = binary.stat().st_size
    data["sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
    data["gates"] = {
        "corpus": data["photos"] == 1300 and data["photos_b"] > 0,
        "decode": data["errors_a"] == data["errors_b"] == 0,
        "size": data["binary_bytes"] <= 15_000_000,
        "startup_proxy": data["first_frame_ms"] < 300,
        "idle": data["idle_seconds"] >= 10 and data["idle_cpu_pct"] is not None
                and data["idle_cpu_pct"] < 0.5,
        "scroll": bool(data["frames_ms"]) and data["p95"] <= 16.6,
        "rss": 0 < data["peak_rss"] <= 220_000_000,
        "textures": 0 < data["texture_peak"] <= data["texture_cap"],
        "switch": data["after"]["ram"] == data["after"]["gpu"] == 0
                  and data["after"]["cancelled_before_decode"] >
                      data["before"]["cancelled_before_decode"],
        "scaling": rates["4"] > rates["1"],
    }
    pending.write_text(json.dumps(data, indent=2) + "\n")
    pending.replace(report)
    print(backend, len(data.pop("frames_ms")), data, flush=True)

