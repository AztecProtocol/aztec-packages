#!/usr/bin/env bash
# Precomputes simulator inputs from the bb-prover AVM tests.
#
# Usage: gen_corpus.sh <corpus dir> [test ...]
#
# Runs each test (a name under labs/yarn-project/bb-prover/src/avm_proving_tests/, without
# .test.ts) with BB_DEBUG_OUTPUT_DIR set, so that every hand-off to bb-avm first writes its msgpack
# AvmProvingInputs, and copies each one to <corpus dir>/<test>.NNN.bin in the order they are
# written. The C++ results for the corpus are then produced with gen_cpp_results.mjs. Requires the
# labs TypeScript project and bb-avm to be built, and inotifywait (inotify-tools).
#
# Every bb.js instance numbers its debug directories from 001, so successive transactions of a
# test overwrite the same file; inotifywait copies each version as soon as it is written.
#
# A test that fails after writing inputs still contributes them; its log is kept in
# <corpus dir>/logs/.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
default_tests=(
  avm_bulk
  avm_check_circuit_token
  avm_check_circuit_amm
  avm_check_circuit1
  avm_check_circuit2
  avm_check_circuit3
  avm_contract_class_limits
  avm_contract_updates
  avm_public_fee_payment
  avm_proven_gadgets
  avm_msm_scalar_modulus
  avm_msm_zero_scalar_invalid_point
)

if [ $# -lt 1 ]; then
  echo "usage: $0 <corpus dir> [test ...]" >&2
  exit 1
fi
if ! command -v inotifywait >/dev/null; then
  echo "inotifywait not found: install inotify-tools" >&2
  exit 1
fi
corpus=$(realpath -m "$1")
shift
tests=("$@")
[ ${#tests[@]} -gt 0 ] || tests=("${default_tests[@]}")

# Copies every avm_inputs.bin written under $1 to $2.NNN.bin, skipping identical consecutive writes.
function collect {
  local dump=$1 prefix=$2 n=0 last=""
  while read -r path; do
    [ "$(basename "$path")" = avm_inputs.bin ] || continue
    local sum
    sum=$(sha256sum "$path" | cut -d' ' -f1)
    [ "$sum" != "$last" ] || continue
    last=$sum
    n=$((n + 1))
    cp "$path" "$prefix.$(printf '%03d' $n).bin"
  done < <(inotifywait -q -m -r -e close_write --format '%w%f' "$dump")
}

mkdir -p "$corpus/logs"
failed=()
for test in "${tests[@]}"; do
  dump="$corpus/.dumps/$test"
  rm -rf "$dump"
  # The directories the dumps are written to exist before the watch starts, so no write is missed.
  mkdir -p "$dump/avm-prove-001" "$dump/avm-check-circuit-001"
  rm -f "$corpus/$test".*.bin
  log="$corpus/logs/$test.log"
  echo "Running $test (log: $log)"

  collect "$dump" "$corpus/$test" &
  collector=$!
  sleep 1
  if ! (cd "$root/labs/yarn-project/bb-prover" &&
    env -u root -u ci3 BB_DEBUG_OUTPUT_DIR="$dump" NODE_NO_WARNINGS=1 \
      node --experimental-vm-modules ../node_modules/.bin/jest --runInBand \
      "src/avm_proving_tests/$test.test.ts") >"$log" 2>&1; then
    failed+=("$test")
  fi
  sleep 1
  pkill -P "$collector" inotifywait || true
  wait "$collector" 2>/dev/null || true

  echo "  $(find "$corpus" -maxdepth 1 -name "$test.*.bin" ! -name '*.cpp_result.bin' | wc -l) input file(s)"
  rm -rf "$dump"
done
rmdir "$corpus/.dumps" 2>/dev/null || true

if [ ${#failed[@]} -gt 0 ]; then
  echo "Tests that failed (their inputs, if any, were still collected): ${failed[*]}" >&2
fi
