#!/usr/bin/env bash
# Runs labs' full prover end-to-end test (src/single-node/prover/server/full.test.ts) through the real epoch
# proving pipeline: the prover node feeds the epoch to the epoch builder service, and a broker job runs the
# chonk-epoch program in ZisK's emulator on the builder's input. The prover agent runs scripts/epoch_prove.sh
# (EPOCH_PROVE_BIN_PATH) with EPOCH_REAL_PROOFS=0 on the thin-LTO ELF (EPOCH_ELF): the job does not prove, it
# fails if the execution fails and returns a fake proof, which L1's mock verifier accepts once the program's
# digest equals the one the rollup rebuilds.
#
# Usage: zisk_e2e.sh [--fake-proofs] [-o <dir>]
#
# Client-side proofs are real in both modes. --fake-proofs (FAKE_PROOFS=1) only stops the node from verifying
# them.
#
# 1. Builds the epoch builder service (aztec-epoch-builder, release) and the chonk-epoch ELF (thin LTO), and
#    checks that ziskemu ($ZISKEMU, or ~/.zisk/bin/ziskemu) and bb ($BB, or barretenberg/cpp/build/bin/bb) exist.
# 2. Runs the test under systemd-run with at most 32 CPUs and 50 GB of memory, with its log in <dir>
#    (default aztec-rs/runs/zisk-e2e-<mode>-<time>/e2e.log).
#
# Requires what gen_epoch_fixture.sh needs: the labs TypeScript project built, anvil, bb-avm-sim.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
here="$root/aztec-rs"
bb=${BB:-$root/barretenberg/cpp/build/bin/bb}
ziskemu=${ZISKEMU:-$HOME/.zisk/bin/ziskemu}
fake=0
out=

while [ $# -gt 0 ]; do
  case $1 in
    --fake-proofs) fake=1; shift ;;
    -o) out=$2; shift 2 ;;
    *) echo "usage: $0 [--fake-proofs] [-o <dir>]" >&2; exit 1 ;;
  esac
done
mode=real-proofs
[ "$fake" = 1 ] && mode=fake-proofs
[ -n "$out" ] || out="$here/runs/zisk-e2e-$mode-$(date -u +%Y%m%dT%H%M%S)"
out=$(realpath -m "$out")

[ -x "$bb" ] || { echo "bb not found at $bb" >&2; exit 1; }
[ -x "$ziskemu" ] || { echo "ziskemu not found at $ziskemu" >&2; exit 1; }

limited() {
  systemd-run --user --scope --quiet -p CPUQuota=3200% -p MemoryMax=50G "$@"
}

(cd "$here" && cargo build --quiet --release --locked -p aztec-epoch-service)
builder="$here/target/release/aztec-epoch-builder"
"$here/scripts/zisk.sh" build --program chonk-epoch --thin-lto
elf=$("$here/scripts/zisk.sh" elf --program chonk-epoch --thin-lto)
[ -f "$elf" ] || { echo "the chonk-epoch ELF was not built at $elf" >&2; exit 1; }

mkdir -p "$out"
echo "Running the end-to-end test, $mode (log: $out/e2e.log)"
e2e="$root/labs/yarn-project/end-to-end"
(cd "$e2e" && limited env -u root -u ci3 PROVER_NODE_EPOCH_BUILDER_BIN="$builder" \
  EPOCH_PROVE_BIN_PATH="$here/scripts/epoch_prove.sh" EPOCH_REAL_PROOFS=0 EPOCH_ELF="$elf" \
  ZISKEMU="$ziskemu" BB_BINARY_PATH="$bb" FAKE_PROOFS="$fake" LOG_LEVEL=verbose \
  ./scripts/test_simple.sh src/single-node/prover/server/full.test.ts) > "$out/e2e.log" 2>&1 \
  || { echo "the end-to-end test failed, see $out/e2e.log" >&2; exit 1; }
echo "passed, log: $out/e2e.log"
