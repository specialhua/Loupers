#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
out="$PWD/target/m0"
mkdir -p "$out"
cargo test --locked --workspace
cargo build --locked --release -p loupers-media --examples
for backend in wgpu glow; do
  cargo build --locked --release -p loupers-ui --no-default-features --features "backend-$backend"
  cp target/release/loupers "$out/$backend"
  if [[ $(uname) = Darwin ]]; then
    otool -L "$out/$backend" > "$out/$backend.libs"
    if tail -n +2 "$out/$backend.libs" | grep -vE '^[[:space:]]+/(System/|usr/lib/)'; then
      echo 'Non-system dylib detected. Include it in the size measurement.' >&2; exit 1
    fi
  fi
done
target/release/examples/corpus bench_corpus
target/release/examples/throughput bench_corpus/batch | tee "$out/media.csv"
python3 scripts/measure.py "$out" "${1:-bench_corpus/a}" "${2:-bench_corpus/b}"

