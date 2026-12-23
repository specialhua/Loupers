#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p target/m1
cargo build -p loupers-ui --release --locked
cp target/release/loupers target/m1/wgpu
otool -L target/m1/wgpu >target/m1/wgpu.libs
if tail -n +2 target/m1/wgpu.libs | grep -vE '^[[:space:]]+/(System/|usr/lib/)'; then echo 'unexpected dynamic library' >&2; exit 1; fi
python3 scripts/measure_m1.py "${1:-/Volumes/tfcard2/DCIM/103_FUJI}" "${2:-/Volumes/tfcard2/DCIM/102_FUJI}"

