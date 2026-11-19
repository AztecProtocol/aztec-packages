#!/usr/bin/env bash
# Proves the Chonk wrapper circuits (noir/) as rollup circuits with a Keccak transcript, to test the
# UltraHonk verifier on.
#
# Usage: gen_honk_vectors.sh [-o <dir>] [chonk vector dir ...]
#
# Each wrapper circuit verifies one Chonk proof and exposes the kernel's public inputs and the
# VK hash. For each Chonk vector (a directory with bb's `proof` and the hiding kernel's `vk`; those
# of testdata/chonk by default) the script picks the wrapper for its kernel kind, writes its
# Prover.toml, executes it with the repository's nargo, and runs `bb write_vk`, `bb prove` and
# `bb verify` with `--scheme ultra_honk --oracle_hash keccak --ipa_accumulation`. It writes
# <dir>/<kind>/{proof,public_inputs,vk,vk_hash} (32 big-endian bytes per field) and records in
# <dir>/manifest.tsv the kind, the Chonk vector, the circuit's gate count and log_n, the proving
# time and peak memory, the SHA-256 of the three files, the repository's commit and the date. The
# default <dir> is corpus/honk, which git ignores.
#
# Requires bb (barretenberg/cpp/build/bin/bb, or $BB) and nargo (noir/noir-repo/target/release/nargo,
# or $NARGO). bb runs under systemd-run with at most 32 CPUs and 50 GB of memory.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
here="$root/avm-simulator-rs"
bb=${BB:-$root/barretenberg/cpp/build/bin/bb}
nargo=${NARGO:-$root/noir/noir-repo/target/release/nargo}
out="$here/corpus/honk"

while getopts "o:" opt; do
  case $opt in
    o) out=$OPTARG ;;
    *) echo "usage: $0 [-o <dir>] [chonk vector dir ...]" >&2; exit 1 ;;
  esac
done
shift $((OPTIND - 1))

if [ $# -gt 0 ]; then
  vectors=("$@")
else
  vectors=("$here"/testdata/chonk/*/)
fi
[ -x "$bb" ] || { echo "bb not found at $bb" >&2; exit 1; }
[ -x "$nargo" ] || { echo "nargo not found at $nargo" >&2; exit 1; }

(cd "$here" && cargo build --quiet --release -p avm-sim-cli)
avm_sim="$here/target/release/avm-sim"

limited() {
  systemd-run --user --scope --quiet -p CPUQuota=3200% -p MemoryMax=50G "$@"
}

flags=(--scheme ultra_honk --oracle_hash keccak --ipa_accumulation)

# A Chonk proof file is the kernel's public inputs followed by these fields: the hiding kernel's
# Oink commitments, merge, ECCVM, TripleIPA and joint segments, and the 28 fields of HidingKernelIO.
chonk_proof_length=$((48 + 28 + 41 + 556 + 70 + 478))

# `fields <file> <first> <count>`: a TOML array of the file's fields first..first+count-1 (from 1).
fields() {
  xxd -p -c 32 "$1" | tail -n +"$2" | head -n "$3" | sed 's/^/"0x/; s/$/"/' | paste -sd, | sed 's/^/[/; s/$/]/'
}

noir="$here/noir"
(cd "$noir" && "$nargo" compile --workspace --silence-warnings)

logs=$(mktemp -d)
mkdir -p "$out"
manifest="$out/manifest.tsv"
commit=$(git -C "$root" rev-parse --short=10 HEAD)
date=$(date -u +%Y-%m-%d)
printf 'kind\tchonk_vector\tgates\tlog_n\tprove_s\tprove_peak_mb\tproof_sha256\tpublic_inputs_sha256\tvk_sha256\tcommit\tdate\n' > "$manifest"

for vector in "${vectors[@]}"; do
  vector=${vector%/}
  num_fields=$(($(stat -c %s "$vector/proof") / 32))
  num_public_inputs=$((num_fields - chonk_proof_length))
  case $num_public_inputs in
    1282) kind=private-only; circuit=chonk_wrapper_private ;;
    2785) kind=public; circuit=chonk_wrapper_public ;;
    *) echo "$vector: unexpected number of kernel public inputs: $num_public_inputs" >&2; exit 1 ;;
  esac
  dir="$out/$kind"
  mkdir -p "$dir"
  echo "== $kind ($(basename "$vector"))"

  key_hash=$("$avm_sim" chonk verify -p "$vector/proof" -k "$vector/vk" | sed -n 's/^vk hash: //p')
  [ -n "$key_hash" ] || { echo "the Chonk verifier rejected $vector" >&2; exit 1; }
  {
    echo "vk = $(fields "$vector/vk" 1 1000)"
    echo "proof = $(fields "$vector/proof" $((num_public_inputs + 1)) "$chonk_proof_length")"
    echo "public_inputs = $(fields "$vector/proof" 1 "$num_public_inputs")"
    echo "key_hash = \"$key_hash\""
  } > "$noir/crates/$circuit/Prover.toml"
  (cd "$noir" && "$nargo" execute --package "$circuit" --silence-warnings > /dev/null)

  bytecode="$noir/target/$circuit.json"
  witness="$noir/target/$circuit.gz"
  # Without a witness the circuit's in-circuit checks fail and bb logs it; the counts are unaffected.
  gates=$("$bb" gates "${flags[@]}" -b "$bytecode" 2> "$logs/$kind.gates.log" \
    | sed -n 's/.*"circuit_size": \([0-9]*\).*/\1/p')
  limited "$bb" write_vk "${flags[@]}" -b "$bytecode" -o "$dir" > "$logs/$kind.write_vk.log" 2>&1 \
    || { echo "bb write_vk failed, see $logs/$kind.write_vk.log" >&2; exit 1; }
  log_n=$((16#$(xxd -p -c 32 -l 32 "$dir/vk")))
  limited /usr/bin/time -f '%e %M' -o "$logs/$kind.prove.time" \
    "$bb" prove "${flags[@]}" -b "$bytecode" -w "$witness" -k "$dir/vk" -o "$dir" > "$logs/$kind.prove.log" 2>&1 \
    || { echo "bb prove failed, see $logs/$kind.prove.log" >&2; exit 1; }
  "$bb" verify "${flags[@]}" -p "$dir/proof" -i "$dir/public_inputs" -k "$dir/vk" > "$logs/$kind.verify.log" 2>&1 \
    || { echo "bb verify rejected $kind, see $logs/$kind.verify.log" >&2; exit 1; }
  read -r prove_s prove_kb < "$logs/$kind.prove.time"
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$kind" "$(basename "$vector")" "$gates" "$log_n" \
    "$prove_s" "$((prove_kb / 1024))" \
    "$(sha256sum "$dir/proof" | cut -d' ' -f1)" "$(sha256sum "$dir/public_inputs" | cut -d' ' -f1)" \
    "$(sha256sum "$dir/vk" | cut -d' ' -f1)" "$commit" "$date" >> "$manifest"
done
rm -r "$logs"
column -t -s $'\t' "$manifest"
