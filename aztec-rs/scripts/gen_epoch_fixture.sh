#!/usr/bin/env bash
# Makes the chonk-epoch program's fixture: one complete epoch of real transactions with their Chonk
# proofs (BB_CHONK_TRANSCRIPT=sha256), built into the program's input by the epoch builder service
# from the network that produced the epoch.
#
# Usage: gen_epoch_fixture.sh [-o <dir>] [-s <schedule>]
#
# 1. Builds the epoch builder service (aztec-epoch-builder, release) and generates its TypeScript
#    client (gen_epoch_builder_client.sh).
# 2. Runs the end-to-end test scripts/epoch_fixture.test.ts (copied, with scripts/epoch_builder_driver.ts
#    and the client, into labs' end-to-end/src/automine for the run, and removed afterwards). It proves
#    private and public transfers for real with the PXE, in the blocks of <schedule>: a comma-separated
#    list of transaction counts, one per block (default 2,2,0), the transfers private and public
#    alternating in each block. The blocks are the slots of one complete epoch, each block its own
#    checkpoint, so there are at most as many as the epoch has slots (32); a 0 is an empty block. There
#    must be three blocks or more, two with transactions: the test also sends and consumes L1-to-L2 and
#    L2-to-L1 messages, as its header comment says. When the epoch's checkpoints are on L1, the test
#    starts the service in record mode over the node's world state database and a contract database
#    over its archiver, and its driver sends the epoch.
# 3. Replays the epoch's request log with the seed, with no node (the chonk-epoch input builder), and
#    checks that the input and its expected output equal the recorded run's, byte for byte.
# 4. Adds the commit, the date and the file sizes to manifest.json.
#
# The fixture is the directory <dir> (default corpus/epoch-fixture): run.bin (the request log), seed.bin,
# input.bin and input.out (the program's input and the 32-byte digest it commits), vks/ (the hiding
# kernels' VKs), manifest.json (schedule, transaction count, sizes, hashes, the builder's timings and its
# wsdb and cdb query counts and times) and e2e.log. The test and the replay read nothing else.
#
# Requires what gen_corpus.sh's end-to-end tests need (the labs TypeScript project built, anvil), bb
# (barretenberg/cpp/build/bin/bb, or $BB) and bb-avm-sim for the node's public simulations.
# The test and the service run under systemd-run with at most 32 CPUs and 50 GB of memory.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
here="$root/aztec-rs"
bb=${BB:-$root/barretenberg/cpp/build/bin/bb}
out="$here/corpus/epoch-fixture"
schedule=2,2,0

while getopts "o:s:" opt; do
  case $opt in
    o) out=$OPTARG ;;
    s) schedule=$OPTARG ;;
    *) echo "usage: $0 [-o <dir>] [-s <schedule>]" >&2; exit 1 ;;
  esac
done
[ -x "$bb" ] || { echo "bb not found at $bb" >&2; exit 1; }
out=$(realpath -m "$out")

limited() {
  systemd-run --user --scope --quiet -p CPUQuota=3200% -p MemoryMax=50G "$@"
}

(cd "$here" && cargo build --quiet --release --locked -p aztec-epoch-service)
builder="$here/target/release/aztec-epoch-builder"
"$here/scripts/gen_epoch_builder_client.sh" > /dev/null

e2e="$root/labs/yarn-project/end-to-end"
staged=(
  "$e2e/src/automine/aztec_epoch_fixture.test.ts"
  "$e2e/src/automine/epoch_builder_driver.ts"
  "$e2e/src/automine/generated"
)
trap 'rm -rf "${staged[@]}"' EXIT
rm -rf "$out"
mkdir -p "$out" "$e2e/src/automine/generated"
cp "$here/scripts/epoch_fixture.test.ts" "${staged[0]}"
cp "$here/scripts/epoch_builder_driver.ts" "${staged[1]}"
cp -r "$here/scripts/generated/epoch-builder" "${staged[2]}/"
echo "Running the end-to-end test (log: $out/e2e.log)"
(cd "$e2e" && limited env -u root -u ci3 EPOCH_FIXTURE_OUT="$out" EPOCH_BUILDER_BIN="$builder" \
  BB_BINARY_PATH="$bb" BB_CHONK_TRANSCRIPT=sha256 EPOCH_FIXTURE_SCHEDULE="$schedule" \
  LOG_LEVEL=info ./scripts/test_simple.sh src/automine/aztec_epoch_fixture.test.ts) > "$out/e2e.log" 2>&1 \
  || { echo "the end-to-end test failed, see $out/e2e.log" >&2; exit 1; }
rm -rf "${staged[@]}"
trap - EXIT
for f in run.bin seed.bin input.bin input.out manifest.json vks; do
  [ -e "$out/$f" ] || { echo "$out/$f not written, see $out/e2e.log" >&2; exit 1; }
done

echo "Replaying the request log with the seed"
"$here/scripts/input_builder.sh" chonk-epoch --run "$out/run.bin" --seed "$out/seed.bin" \
  -o "$out/replay.bin" --expected-output "$out/replay.out" > "$out/replay.log" 2>&1 \
  || { echo "the seeded replay failed, see $out/replay.log" >&2; exit 1; }
cmp "$out/input.bin" "$out/replay.bin" || { echo "the replay's input differs from the recorded run's" >&2; exit 1; }
cmp "$out/input.out" "$out/replay.out" || { echo "the replay's output differs from the recorded run's" >&2; exit 1; }
rm -f "$out/replay.bin" "$out/replay.out"

python3 -I - "$out" "$(git -C "$root" rev-parse --short=10 HEAD)" "$(date -u +%Y-%m-%d)" <<'EOF'
import json, os, sys
out, commit, date = sys.argv[1:]
path = os.path.join(out, "manifest.json")
manifest = json.load(open(path))
manifest["commit"] = commit
manifest["date"] = date
manifest["files"] = {
    name: os.path.getsize(os.path.join(out, name))
    for name in ("run.bin", "seed.bin", "input.bin", "input.out")
}
manifest["replayEqualsRecordedRun"] = True
json.dump(manifest, open(path, "w"), indent=2)
open(path, "a").write("\n")
EOF
echo "wrote $out"
