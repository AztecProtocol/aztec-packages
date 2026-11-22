#!/usr/bin/env bash
# Proves barretenberg's pinned Chonk client flows with the local bb, to test the Chonk verifier on.
#
# Usage: gen_chonk_vectors.sh [-o <dir>] [flow ...]
#
# For each flow (a directory name under barretenberg/cpp/chonk-pinned-flows; all of them by
# default) it writes <dir>/<flow>/proof (bb's proof, 32 big-endian bytes per field) and
# <dir>/<flow>/vk (the hiding kernel's verification key, from the flow's ivc-inputs.msgpack),
# checks that `bb verify` accepts them, and records them in <dir>/manifest.tsv: the flow, its
# kernel kind (private-only or public, from the number of public inputs), the number of proof
# fields, the SHA-256 of both files, the repository's commit and the date. The default <dir> is
# corpus/chonk, which git ignores. The tests verify every flow of a directory named by
# AVM_SIM_CHONK_VECTORS_DIR.
#
# With BB_CHONK_TRANSCRIPT=sha256 in the environment, bb proves and verifies with the SHA-256
# transcript, which the zkVM programs verify (testdata/chonk-sha256 holds two flows made so), and
# with BB_CHONK_TRANSCRIPT=keccak with the Keccak one (testdata/chonk-keccak); the tests take the
# transcript from the same variable. Without it, the transcript is Poseidon2, which the Chonk
# wrapper and tx base circuits verify in-circuit (testdata/chonk).
#
# Requires bb (barretenberg/cpp/build/bin/bb, or $BB) and the pinned flows
# (barretenberg/cpp/scripts/chonk_inputs.sh download). bb runs under systemd-run with at most 32
# CPUs and 8 GB of memory.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
here="$root/avm-simulator-rs"
flows_dir="$root/barretenberg/cpp/chonk-pinned-flows"
bb=${BB:-$root/barretenberg/cpp/build/bin/bb}
out="$here/corpus/chonk"

while getopts "o:" opt; do
  case $opt in
    o) out=$OPTARG ;;
    *) echo "usage: $0 [-o <dir>] [flow ...]" >&2; exit 1 ;;
  esac
done
shift $((OPTIND - 1))

if [ $# -gt 0 ]; then
  flows=("$@")
else
  flows=()
  for d in "$flows_dir"/*/; do
    [ -f "$d/ivc-inputs.msgpack" ] && flows+=("$(basename "$d")")
  done
fi
[ ${#flows[@]} -gt 0 ] || { echo "no flows in $flows_dir" >&2; exit 1; }
[ -x "$bb" ] || { echo "bb not found at $bb" >&2; exit 1; }

(cd "$here" && cargo build --quiet --release -p avm-sim-cli)
avm_sim="$here/target/release/avm-sim"

limited() {
  systemd-run --user --scope --quiet -p CPUQuota=3200% -p MemoryMax=8G "$@"
}

# The fields of a Chonk proof other than the public inputs: the hiding kernel's Oink commitments,
# merge, ECCVM, TripleIPA and joint segments, and the 28 fields of HidingKernelIO.
fixed_fields=$((48 + 41 + 556 + 70 + 478 + 28))

mkdir -p "$out"
manifest="$out/manifest.tsv"
commit=$(git -C "$root" rev-parse --short=10 HEAD)
date=$(date -u +%Y-%m-%d)
printf 'flow\tkind\tfields\tproof_sha256\tvk_sha256\tcommit\tdate\n' > "$manifest"

for flow in "${flows[@]}"; do
  dir="$out/$flow"
  mkdir -p "$dir"
  echo "== $flow"
  limited "$bb" prove --scheme chonk --ivc_inputs_path "$flows_dir/$flow/ivc-inputs.msgpack" \
    -o "$dir" > "$dir/prove.log" 2>&1 || { echo "bb prove failed, see $dir/prove.log" >&2; exit 1; }
  "$avm_sim" chonk extract-vk --ivc-inputs "$flows_dir/$flow/ivc-inputs.msgpack" -o "$dir/vk"
  "$bb" verify --scheme chonk -p "$dir/proof" -k "$dir/vk" > "$dir/verify.log" 2>&1 \
    || { echo "bb verify rejected $flow, see $dir/verify.log" >&2; exit 1; }
  fields=$(($(stat -c %s "$dir/proof") / 32))
  case $((fields - fixed_fields)) in
    1282) kind=private-only ;;
    2785) kind=public ;;
    *) echo "$flow: unexpected number of public inputs in $fields fields" >&2; exit 1 ;;
  esac
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$flow" "$kind" "$fields" \
    "$(sha256sum "$dir/proof" | cut -d' ' -f1)" "$(sha256sum "$dir/vk" | cut -d' ' -f1)" \
    "$commit" "$date" >> "$manifest"
done
column -t -s $'\t' "$manifest"
