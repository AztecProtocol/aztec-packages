#!/usr/bin/env bash
# Generates the epoch builder service's TypeScript client (ipc-codegen, `--lang ts --client`) from
# input-builders/aztec-epoch-builder/epoch_builder_schema.jsonc into the prover node's
# yarn-project/prover-node/src/epoch-builder/generated/ (committed in labs): api_types.ts (the messages),
# async.ts (`AsyncApi` over an `IpcClientAsync`) and sync.ts. Run it after the schema changes. The
# generator is TypeScript run by node 22 or newer.
#
# Usage: gen_epoch_builder_client.sh [<out dir>]
set -euo pipefail

root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/../..")
out=${1:-$root/labs/yarn-project/prover-node/src/epoch-builder/generated}

if ! command -v node >/dev/null; then
  echo "gen_epoch_builder_client.sh needs node (22 or newer) on the PATH" >&2
  exit 1
fi

mkdir -p "$out"
node --experimental-strip-types --no-warnings "$root/ipc-codegen/src/generate.ts" \
  --schema "$root/aztec-rs/input-builders/aztec-epoch-builder/epoch_builder_schema.jsonc" \
  --lang ts --client --out "$out" >/dev/null
echo "epoch builder client: $out"
