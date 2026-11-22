#!/usr/bin/env bash
# Makes the epoch programs' fixture: a few real transactions with their Chonk proofs, tx base proofs
# and AVM inputs, and the blocks and checkpoints that hold them. The honk-epoch programs verify the
# tx base proofs, the chonk-epoch program the Chonk proofs.
#
# Usage: gen_epoch_fixture.sh [-o <dir>] [-R <raw dir> | -r <raw dir>] [-s <schedule>] [-x] [-c]
#
# 1. Runs the end-to-end test scripts/epoch_fixture.test.ts (copied into labs' end-to-end/src/automine
#    for the run, and removed afterwards) with DUMP_AVM_INPUTS_TO_DIR set. It proves private and
#    public transfers for real with the PXE, in the blocks of <schedule>: a comma-separated list of
#    transaction counts, one per block (default 2,2,0), the transfers private and public alternating
#    in each block. The blocks are the slots of one complete epoch, each block its own checkpoint, so
#    there are at most as many as the epoch has slots (32); a 0 is an empty block. There must be
#    three blocks or more, two with transactions: the test also sends and consumes L1-to-L2 and
#    L2-to-L1 messages, as its header comment says. The test writes
#    the transactions' kernel public inputs, Chonk proofs, the hiding kernels' VKs and VK tree
#    paths, the blocks' and checkpoints' data, and witnesses of the world state the epoch starts
#    from to <raw dir> (default corpus/epoch-raw). -R <raw dir> sets <raw dir> and, like the default,
#    runs the test and replaces what is in it. With -r <raw dir>, an existing <raw dir> is reused
#    and the test is not run. With -x the script stops after writing <raw dir>. The PXE proves with
#    the bb below (BB_BINARY_PATH), and passes the caller's environment on to it.
# 2. Proves each transaction's tx base circuit (noir/crates/tx_base_{private,public}) with bb as a
#    Keccak rollup circuit (--scheme ultra_honk --oracle_hash keccak --ipa_accumulation), as
#    gen_honk_vectors.sh proves the Chonk wrappers. With -c no tx base circuit is proven, for Chonk
#    proofs that a tx base cannot verify (BB_CHONK_TRANSCRIPT=keccak): each transaction's
#    public_inputs are what its tx base would output (`avm-sim epoch tx-base-output`), and it has
#    no proof, so only the chonk-epoch program takes the fixture. The Chonk proofs are checked with
#    the transcript BB_CHONK_TRANSCRIPT selects.
# 3. Writes the fixture to <dir> (default testdata/epoch): fixture.json (from the test, with each
#    transaction's directory), vks/{private,public} (the tx base VKs), and for each transaction
#    txs/<n>/{chonk_proof,proof,public_inputs} and, for a public one, avm_inputs.bin with the C++
#    simulator's result next to it (gen_cpp_results.mjs). manifest.tsv records each tx base
#    circuit's gate count, log_n, proving time and peak memory, the commit and the date. When <dir>
#    is testdata/epoch, copies the tx base VKs into the honk-epoch programs, which have them
#    compiled in (gen_tx_base_vks.sh, which prints each it changes), and rebuilds avm-sim; for
#    another <dir>, says so if its VKs differ from the programs', which then reject its proofs.
# 4. Makes each checkpoint's blob commitments and KZG proof (`avm-sim epoch blobs`), from the node's
#    blob fields and the epoch programs' challenges, into <dir>/blobs.json.
# 5. When <dir> is testdata/epoch, writes the files that other components' tests read from it, and
#    that crates/avm-sim-tests/tests/exports.rs checks are current: the epoch programs' values for
#    the L1 contracts' tests (`avm-sim epoch l1-fixture`), and the blob opening's test vectors for
#    the node's blob library (`avm-sim epoch blob-vectors`).
#
# Requires what gen_corpus.sh's end-to-end tests need (the labs TypeScript project built, anvil), bb
# (barretenberg/cpp/build/bin/bb, or $BB), bb-avm-sim (see gen_cpp_results.mjs) and nargo
# (noir/noir-repo/target/release/nargo, or $NARGO).
# The test and bb run under systemd-run with at most 32 CPUs and 50 GB of memory.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
here="$root/avm-simulator-rs"
bb=${BB:-$root/barretenberg/cpp/build/bin/bb}
nargo=${NARGO:-$root/noir/noir-repo/target/release/nargo}
out="$here/testdata/epoch"
raw="$here/corpus/epoch-raw"
reuse_raw=0
raw_only=0
chonk=0
schedule=2,2,0

while getopts "o:r:R:s:xc" opt; do
  case $opt in
    o) out=$OPTARG ;;
    r) raw=$OPTARG; reuse_raw=1 ;;
    R) raw=$OPTARG; reuse_raw=0 ;;
    s) schedule=$OPTARG ;;
    x) raw_only=1 ;;
    c) chonk=1 ;;
    *) echo "usage: $0 [-o <dir>] [-R <raw dir> | -r <raw dir>] [-s <schedule>] [-x] [-c]" >&2; exit 1 ;;
  esac
done
[ -x "$bb" ] || { echo "bb not found at $bb" >&2; exit 1; }
[ $chonk = 1 ] || [ -x "$nargo" ] || { echo "nargo not found at $nargo" >&2; exit 1; }
raw=$(realpath -m "$raw")
out=$(realpath -m "$out")
if [ $chonk = 1 ] && [ "$out" = "$(realpath -m "$here/testdata/epoch")" ]; then
  echo "-c does not write testdata/epoch, whose tests take tx base proofs" >&2
  exit 1
fi

limited() {
  systemd-run --user --scope --quiet -p CPUQuota=3200% -p MemoryMax=50G "$@"
}

if [ $reuse_raw = 0 ]; then
  e2e="$root/labs/yarn-project/end-to-end"
  test_copy="$e2e/src/automine/avm_sim_epoch_fixture.test.ts"
  trap 'rm -f "$test_copy"' EXIT
  rm -rf "$raw"
  mkdir -p "$raw/avm"
  cp "$here/scripts/epoch_fixture.test.ts" "$test_copy"
  echo "Running the end-to-end test (log: $raw/e2e.log)"
  (cd "$e2e" && limited env -u root -u ci3 DUMP_AVM_INPUTS_TO_DIR="$raw/avm" EPOCH_FIXTURE_OUT="$raw" BB_BINARY_PATH="$bb" \
    EPOCH_FIXTURE_SCHEDULE="$schedule" \
    LOG_LEVEL=info ./scripts/test_simple.sh src/automine/avm_sim_epoch_fixture.test.ts) > "$raw/e2e.log" 2>&1 \
    || { echo "the end-to-end test failed, see $raw/e2e.log" >&2; exit 1; }
  rm -f "$test_copy"
  trap - EXIT
fi
[ -f "$raw/fixture.json" ] || { echo "$raw/fixture.json not found" >&2; exit 1; }
if [ $raw_only = 1 ]; then
  echo "wrote $raw"
  exit 0
fi

(cd "$here" && cargo build --quiet --release -p avm-sim-cli)
avm_sim="$here/target/release/avm-sim"

flags=(--scheme ultra_honk --oracle_hash keccak --ipa_accumulation)

# `fields <file> [<first> <count>]`: a TOML array of the file's fields first..first+count-1 (from 1).
fields() {
  if [ $# -eq 1 ]; then
    xxd -p -c 32 "$1"
  else
    xxd -p -c 32 "$1" | tail -n +"$2" | head -n "$3"
  fi | sed 's/^/"0x/; s/$/"/' | paste -sd, | sed 's/^/[/; s/$/]/'
}

# `vk_data <hiding kernel circuit>`: the TOML of the hiding kernel's VkData.
vk_data() {
  python3 -I - "$raw/vks/$1.json" <<'EOF'
import json, sys
d = json.load(open(sys.argv[1]))
q = lambda xs: "[" + ",".join(f'"{x}"' for x in xs) + "]"
print("[vk_data]")
print(f"leaf_index = {d['leafIndex']}")
print(f"sibling_path = {q(d['siblingPath'])}")
print("[vk_data.vk]")
print(f"key = {q(d['key'])}")
print(f"hash = \"{d['hash']}\"")
EOF
}

noir="$here/noir"
[ $chonk = 1 ] || (cd "$noir" && "$nargo" compile --workspace --silence-warnings)

logs=$(mktemp -d)
rm -rf "$out"
mkdir -p "$out/vks" "$out/txs"
manifest="$out/manifest.tsv"
commit=$(git -C "$root" rev-parse --short=10 HEAD)
date=$(date -u +%Y-%m-%d)
printf 'kind\tgates\tlog_n\tprove_s\tprove_peak_mb\tcommit\tdate\n' > "$manifest"

# The transactions in order, as "<kind> <hash>" lines.
mapfile -t txs < <(python3 -I -c '
import json, sys
for c in json.load(open(sys.argv[1]))["checkpoints"]:
    for b in c["blocks"]:
        for t in b["txs"]:
            print(t["kind"], t["hash"])' "$raw/fixture.json")

n=0
declare -A have_vk
for line in "${txs[@]}"; do
  read -r kind hash <<< "$line"
  case $kind in
    private) circuit=tx_base_private; hiding=HidingKernelToRollup ;;
    public) circuit=tx_base_public; hiding=HidingKernelToPublic ;;
  esac
  src="$raw/txs/$hash"
  dir="$out/txs/$n"
  mkdir -p "$dir"
  echo "== tx $n: $kind $hash"

  "$avm_sim" chonk verify -p "$src/chonk_proof" -k "$raw/vks/$hiding.vk" > "$logs/$n.chonk.log" \
    || { echo "the Chonk verifier rejected $hash, see $logs/$n.chonk.log" >&2; exit 1; }
  cp "$src/chonk_proof" "$dir/chonk_proof"
  if [ $chonk = 1 ]; then
    "$avm_sim" epoch tx-base-output --kind "$kind" --kernel "$src/kernel_public_inputs" \
      -o "$dir/public_inputs"
    if [ "$kind" = public ]; then
      cp "$raw/avm/avm-circuit-inputs-tx-$hash.bin" "$dir/avm_inputs.bin"
      node "$here/scripts/gen_cpp_results.mjs" "$dir/avm_inputs.bin" > /dev/null
    fi
    n=$((n + 1))
    continue
  fi
  num_public_inputs=$(($(stat -c %s "$src/kernel_public_inputs") / 32))
  {
    echo "kernel_public_inputs = $(fields "$src/kernel_public_inputs")"
    echo "proof = $(fields "$src/chonk_proof" $((num_public_inputs + 1)) 100000)"
    vk_data "$hiding"
  } > "$noir/crates/$circuit/Prover.toml"
  (cd "$noir" && "$nargo" execute --package "$circuit" --silence-warnings > /dev/null)

  bytecode="$noir/target/$circuit.json"
  witness="$noir/target/$circuit.gz"
  vk="$out/vks/$kind"
  if [ -z "${have_vk[$kind]:-}" ]; then
    # Without a witness the circuit's in-circuit checks fail and bb logs it; the counts are unaffected.
    gates=$("$bb" gates "${flags[@]}" -b "$bytecode" 2> "$logs/$kind.gates.log" \
      | sed -n 's/.*"circuit_size": \([0-9]*\).*/\1/p')
    limited "$bb" write_vk "${flags[@]}" -b "$bytecode" -o "$logs/$kind" > "$logs/$kind.write_vk.log" 2>&1 \
      || { echo "bb write_vk failed, see $logs/$kind.write_vk.log" >&2; exit 1; }
    cp "$logs/$kind/vk" "$vk"
    log_n=$((16#$(xxd -p -c 32 -l 32 "$vk")))
  fi
  limited /usr/bin/time -f '%e %M' -o "$logs/$n.prove.time" \
    "$bb" prove "${flags[@]}" -b "$bytecode" -w "$witness" -k "$vk" -o "$dir" > "$logs/$n.prove.log" 2>&1 \
    || { echo "bb prove failed, see $logs/$n.prove.log" >&2; exit 1; }
  "$bb" verify "${flags[@]}" -p "$dir/proof" -i "$dir/public_inputs" -k "$vk" > "$logs/$n.verify.log" 2>&1 \
    || { echo "bb verify rejected tx $n, see $logs/$n.verify.log" >&2; exit 1; }
  if [ -z "${have_vk[$kind]:-}" ]; then
    read -r prove_s prove_kb < "$logs/$n.prove.time"
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$kind" "$gates" "$log_n" "$prove_s" "$((prove_kb / 1024))" \
      "$commit" "$date" >> "$manifest"
    have_vk[$kind]=1
  fi
  if [ "$kind" = public ]; then
    cp "$raw/avm/avm-circuit-inputs-tx-$hash.bin" "$dir/avm_inputs.bin"
    node "$here/scripts/gen_cpp_results.mjs" "$dir/avm_inputs.bin" > /dev/null
  fi
  n=$((n + 1))
done

python3 -I - "$raw/fixture.json" "$out/fixture.json" <<'EOF'
import json, sys
d = json.load(open(sys.argv[1]))
n = 0
for c in d["checkpoints"]:
    for b in c["blocks"]:
        for t in b["txs"]:
            t["dir"] = f"txs/{n}"
            n += 1
json.dump(d, open(sys.argv[2], "w"), indent=2)
open(sys.argv[2], "a").write("\n")
EOF
rm -f "$noir"/crates/tx_base_*/Prover.toml
rm -r "$logs"
committed=$(realpath -m "$here/testdata/epoch")
if [ "$out" = "$committed" ]; then
  "$here/scripts/gen_tx_base_vks.sh"
  (cd "$here" && cargo build --quiet --release -p avm-sim-cli)
elif [ $chonk = 0 ] && ! "$here/scripts/gen_tx_base_vks.sh" --check "$out/vks/private" "$out/vks/public" 2>/dev/null; then
  echo "note: the tx base VKs in $out/vks differ from those the honk-epoch programs have compiled" \
    "in, so they reject this fixture's proofs" >&2
fi
"$avm_sim" epoch blobs "$out"
if [ "$out" = "$committed" ]; then
  "$avm_sim" epoch l1-fixture "$out" -o "$root/l1-contracts/test/fixtures/epoch_program.json"
  "$avm_sim" epoch blob-vectors "$out" -o "$root/labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json"
fi
[ $chonk = 1 ] || column -t -s $'\t' "$manifest"
