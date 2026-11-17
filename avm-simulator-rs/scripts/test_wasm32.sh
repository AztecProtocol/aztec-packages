#!/usr/bin/env bash
# Runs the tests of the no_std crates, the wire crate and the parity tests on wasm32-wasip1 under
# wasmtime: the one place where the simulator runs with a 32-bit usize. Results must match the
# x86_64 run. Set AVM_SIM_CORPUS_DIR to include the corpus parity and guest tests.
#
# The repository (fixtures) and the corpus are made visible to the guest at their host paths.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi
command -v wasmtime >/dev/null || { echo "wasmtime not found" >&2; exit 1; }

root=$(git rev-parse --show-toplevel)
runner=(wasmtime run --dir "$root::$root")
if [ -n "${AVM_SIM_CORPUS_DIR:-}" ]; then
  corpus=$(realpath "$AVM_SIM_CORPUS_DIR")
  runner+=(--dir "$corpus::$corpus" --env "AVM_SIM_CORPUS_DIR=$corpus")
fi
export CARGO_TARGET_WASM32_WASIP1_RUNNER="${runner[*]}"

# The CLI tests spawn processes, which WASI cannot.
cargo test --locked --release --target wasm32-wasip1 \
  -p avm-sim-crypto -p avm-sim-core -p avm-sim-guest -p avm-sim-wire -p avm-sim-tests "$@"
