"""Read-only bidirectional scroll test. Reports stay under target/m1."""
from pathlib import Path
import os
import subprocess
import sys
import time
import json
import hashlib

out = Path("target/m1")
binary = out / "wgpu"
a, b = map(Path, sys.argv[1:])
for label, first, second in (("forward", a, b), ("reverse", b, a)):
    assert first.is_dir() and second.is_dir()
    dest = out / (label + ".json")
    cmd = [binary, "--folder", first, "--folder-b", second,
           "--read-only", "--bench-scroll", "--bench-out", dest]
    env = os.environ.copy()
    env["M0_LAUNCH"] = str(time.time())
    subprocess.run(cmd, check=True, env=env, timeout=240)
    data = json.loads(dest.read_text())
    data["coverage"] = data["before"]["completed"] / data["photos"]
    data["cpu_frames"] = len(data["cpu_render_ms"])
    data["binary_bytes"] = binary.stat().st_size
    data["sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
    data["dropped_pct"] = 100 * data["dropped"] / len(data["frames_ms"])
    data["appledouble"] = sum(p.name.startswith("._") for p in first.iterdir())
    data["gates"] = {
        "paired": data["photos"] == data["paired"] == sum(
            p.suffix.lower() == ".raf" and not p.name.startswith(".") for p in first.iterdir()),
        "all_decoded": data["coverage"] == 1 and data["errors_a"] == data["errors_b"] == 0,
        "no_scroll_churn": data["before"]["submitted"] == data["photos"]
            and data["before"]["cancelled_before_decode"] == data["before"]["discarded_stale"] == 0,
        "memory": 0 < data["peak_rss"] <= 250_000_000,
        "idle": data["idle_seconds"] >= 10 and data["idle_cpu_pct"] < 0.5,
        "dropped": data["dropped_pct"] <= 1,
        "size": data["binary_bytes"] <= 12_000_000,
        "released": data["after"]["gpu"] == data["after"]["ram"] == 0,
    }
    dest.write_text(json.dumps(data, indent=2) + "\n")
    data.pop("cpu_render_ms", None)
    print(label, len(data.pop("frames_ms")), len(data.pop("updates_ms")), data, flush=True)

