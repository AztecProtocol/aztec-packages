#!/usr/bin/env bash
# Precomputes simulator inputs from the bb-prover AVM tests.
#
# Usage: gen_corpus.sh <corpus dir> [test ...]
#
# Runs each test (a name under labs/yarn-project/bb-prover/src/avm_proving_tests/, without
# .test.ts) with DUMP_AVM_INPUTS_TO_DIR set, so that the test writes the msgpack AvmProvingInputs
# of every transaction it simulates, and copies each one to <corpus dir>/<test>.NNN.bin in the
# order they are written. A test given as e2e:<path> (relative to labs/yarn-project/end-to-end, for
# example e2e:src/single-node/fees/failures.test.ts) runs as an end-to-end test with
# DUMP_AVM_INPUTS_TO_DIR set, which dumps the inputs of every public transaction the node simulates,
# to <corpus dir>/e2e_<dir>_<name>.NNN.bin. The C++ results for the corpus are then produced with
# gen_cpp_results.mjs. Requires the labs TypeScript project to be built; end-to-end tests also need
# anvil.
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
corpus=$(realpath -m "$1")
shift
tests=("$@")
[ ${#tests[@]} -gt 0 ] || tests=("${default_tests[@]}")

# Runs test $1, named $2 in the corpus, with its dump directory, and copies what it dumped to
# <corpus>/$2.NNN.bin in the order it was written.
function run {
  local test=$1 name=$2
  local dump="$corpus/.dumps/$name" log="$corpus/logs/$name.log"
  rm -rf "$dump"
  mkdir -p "$dump"
  rm -f "$corpus/$name".*.bin
  echo "Running $test (log: $log)"
  local ok=1
  if [[ "$test" == e2e:* ]]; then
    (cd "$root/labs/yarn-project/end-to-end" &&
      env -u root -u ci3 DUMP_AVM_INPUTS_TO_DIR="$dump" LOG_LEVEL=info ./scripts/test_simple.sh "${test#e2e:}") \
      >"$log" 2>&1 || ok=0
  else
    (cd "$root/labs/yarn-project/bb-prover" &&
      env -u root -u ci3 DUMP_AVM_INPUTS_TO_DIR="$dump" NODE_NO_WARNINGS=1 \
        node --experimental-vm-modules ../node_modules/.bin/jest --runInBand \
        "src/avm_proving_tests/$test.test.ts") >"$log" 2>&1 || ok=0
  fi
  [ $ok = 1 ] || failed+=("$test")
  local n=0
  while read -r inputs; do
    n=$((n + 1))
    cp "$inputs" "$corpus/$name.$(printf '%03d' $n).bin"
  done < <(ls -tr "$dump"/*.bin 2>/dev/null)
  echo "  $n input file(s)"
  rm -rf "$dump"
}

mkdir -p "$corpus/logs"
failed=()
for test in "${tests[@]}"; do
  if [[ "$test" == e2e:* ]]; then
    path=${test#e2e:}
    run "$test" "$(echo "e2e_$(basename "$(dirname "$path")")_$(basename "$path" .test.ts)" | tr -c 'a-zA-Z0-9_\n' '_')"
  else
    run "$test" "$test"
  fi
done
rmdir "$corpus/.dumps" 2>/dev/null || true

if [ ${#failed[@]} -gt 0 ]; then
  echo "Tests that failed (their inputs, if any, were still collected): ${failed[*]}" >&2
fi
