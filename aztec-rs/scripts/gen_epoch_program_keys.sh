#!/usr/bin/env bash
# Writes l1-contracts/test/fixtures/epoch_program_keys.json, which the L1 verifiers' tests read: the
# honk-epoch program's key in SP1 and in ZisK, the key of ZisK's final aggregation circuit, and the
# public values each guest commits on the committed epoch fixture (testdata/epoch), with the digest
# they are for. Nothing is proven: the keys come from each zkVM's setup of the guest's default
# build, and the public values from executing it (input_builder.sh, sp1.sh vkey and zisk.sh vkey).
# With --check, changes nothing and fails if the file is not current.
#
# It also checks that the verifier contracts L1 vendors are the installed zkVMs': that the SP1
# verifier's VERIFIER_HASH() is the SHA-256 of the PLONK verifying key of the sp1-verifier crate
# the SP1 host tool resolves, and that the ZisK pilfflonk verifier's key digest is the release's
# PILFFLONK_VKEY_DIGEST_BLAKE3, in the zisk-verifier crate the ZisK guest resolves.
#
# Needs SP1 and ZisK installed (sp1/README.md, zisk/README.md); builds the guests if they are
# stale. It is not a unit test. The builds, then the two zkVMs' setups and executions, and the
# checks of the vendored contracts, run at the same time.
#
# Usage: gen_epoch_program_keys.sh [--check]
set -euo pipefail

here=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
l1=$(realpath "$here/../l1-contracts")
out=$l1/test/fixtures/epoch_program_keys.json
check=0
case "${1:-}" in
  --check) check=1 ;;
  "") ;;
  *)
    echo "usage: $0 [--check]" >&2
    exit 1
    ;;
esac

if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi

tmp=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$tmp"' EXIT
failed=0

# Starts the command $2... in the background, with its output in $tmp/$1.log, so that the work
# that does not depend on each other (the builds, the zkVMs' setups, the contract checks) runs at
# the same time.
declare -A pids
function start {
  local name=$1
  shift
  "$@" >"$tmp/$name.log" 2>&1 &
  pids[$name]=$!
}

# Waits for the job $1 and, if it failed, prints its output and fails.
function await {
  if ! wait "${pids[$1]}"; then
    echo "$1 failed:" >&2
    cat "$tmp/$1.log" >&2
    return 1
  fi
}

# The directory of a package of a cargo workspace's resolved graph.
function package_dir {
  (cd "$1" && cargo metadata --format-version 1 --locked) |
    jq -r --arg name "$2" '.packages[] | select(.name == $name) | .manifest_path' |
    xargs dirname
}

# Fails unless the SP1 verifier contract L1 vendors is the SP1 the host tool uses.
function check_sp1_verifier {
  local sp1_vk sp1_hash sp1_contract contract_hash
  sp1_vk=$(package_dir "$here/sp1/script" sp1-verifier)/vk-artifacts/plonk_vk.bin
  sp1_hash=0x$(sha256sum "$sp1_vk" | cut -d' ' -f1)
  sp1_contract=$l1/src/vendor/sp1/v6.1.0/SP1VerifierPlonk.sol
  contract_hash=$(grep -A1 'function VERIFIER_HASH' "$sp1_contract" | grep -o '0x[0-9a-f]\{64\}')
  if [ "$sp1_hash" != "$contract_hash" ]; then
    echo "$sp1_contract has VERIFIER_HASH $contract_hash; the SP1 the host tool uses has"       "$sp1_hash ($sp1_vk)" >&2
    return 1
  fi
}

# Fails unless the ZisK pilfflonk verifier contract L1 vendors is the one of the ZisK release.
function check_zisk_verifier {
  local zisk_keys zisk_digest zisk_contract contract_digest
  zisk_keys=$(package_dir "$here/zisk/program" zisk-verifier)/src/keys.rs
  zisk_digest=$(grep -A1 'PILFFLONK_VKEY_DIGEST_BLAKE3' "$zisk_keys" | grep -o '0x[0-9a-f]\{64\}')
  zisk_contract=$l1/src/vendor/zisk/blake3/PilfflonkVerifier.sol
  contract_digest=$(grep -m1 -o 'vkey with digest 0x[0-9a-f]\{64\}' "$zisk_contract" | grep -o '0x.*')
  if [ "$zisk_digest" != "$contract_digest" ]; then
    echo "$zisk_contract verifies the pilfflonk key $contract_digest; the ZisK release the guest"       "uses has $zisk_digest ($zisk_keys)" >&2
    return 1
  fi
}

# The contract checks only read cargo metadata, so they run during everything else. The IPA SRS
# data is written first, once: both builds and the input builder need it.
"$here/scripts/gen_ipa_srs.sh"
start sp1-verifier check_sp1_verifier
start zisk-verifier check_zisk_verifier

# The guests, the host tools and the input builder build at the same time, and then each zkVM's
# setup and execution runs at the same time too. Each setup takes minutes: ZisK's ROM setup, and
# SP1's setup in two provers.
start sp1-build "$here/scripts/sp1.sh" build
start zisk-build "$here/scripts/zisk.sh" build --program honk-epoch
start input "$here/scripts/input_builder.sh" honk-epoch --honk-epoch "$here/testdata/epoch"   -o "$tmp/input.bin" --expected-output "$tmp/expected-output.bin"
await sp1-build
await zisk-build
await input

start sp1-vkey "$here/scripts/sp1.sh" vkey --program honk-epoch --input "$tmp/input.bin"   --expected-output "$tmp/expected-output.bin" -o "$tmp/sp1.json"
start zisk-vkey "$here/scripts/zisk.sh" vkey --program honk-epoch --input "$tmp/input.bin"   --expected-output "$tmp/expected-output.bin" -o "$tmp/zisk.json"
await sp1-vkey
await zisk-vkey
await sp1-verifier || failed=1
await zisk-verifier || failed=1
jq -n --slurpfile sp1 "$tmp/sp1.json" --slurpfile zisk "$tmp/zisk.json" '
  if $sp1[0].digest != $zisk[0].digest then error("SP1 and ZisK commit different digests")
  else {digest: $sp1[0].digest, sp1: ($sp1[0] | del(.digest)), zisk: ($zisk[0] | del(.digest))}
  end' >"$tmp/keys.json"

l1_digest=$(jq -r .digest "$l1/test/fixtures/epoch_program.json")
if [ "$(jq -r .digest "$tmp/keys.json")" != "$l1_digest" ]; then
  echo "the guests commit $(jq -r .digest "$tmp/keys.json") on testdata/epoch, and" \
    "l1-contracts/test/fixtures/epoch_program.json holds $l1_digest: it is stale" >&2
  failed=1
fi

if cmp -s "$tmp/keys.json" "$out"; then
  echo "epoch program keys: up to date"
elif [ "$check" = 1 ]; then
  echo "l1-contracts/test/fixtures/epoch_program_keys.json is not current:" \
    "run aztec-rs/scripts/gen_epoch_program_keys.sh" >&2
  diff "$out" "$tmp/keys.json" >&2 || true
  failed=1
else
  cp "$tmp/keys.json" "$out"
  echo "wrote l1-contracts/test/fixtures/epoch_program_keys.json"
fi
exit "$failed"
