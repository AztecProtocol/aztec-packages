#!/usr/bin/env bash
# Regenerates crates/avm-sim-core/src/constants/generated.rs from the protocol's Noir constants with
# protocol/constants-codegen. With --check, fails if the committed file is out of date.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

repo_root=$(git rev-parse --show-toplevel)
output=crates/avm-sim-core/src/constants/generated.rs
selection=scripts/constants-codegen/rust.json

tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT

# The generator logs every Noir line it does not parse, so its output is only shown on failure.
if ! "$repo_root/protocol/constants-codegen/scripts/generate.sh" --rust "$tmp_dir/generated.rs" \
  --selection "$selection" >"$tmp_dir/log" 2>&1; then
  cat "$tmp_dir/log" >&2
  exit 1
fi
rustfmt --edition 2024 --config-path .rustfmt.toml "$tmp_dir/generated.rs"

if [ "${1:-}" = "--check" ]; then
  if ! diff -u "$output" "$tmp_dir/generated.rs"; then
    echo "$output is out of date: run avm-simulator-rs/scripts/gen_constants.sh" >&2
    exit 1
  fi
  echo "constants: up to date"
else
  mv "$tmp_dir/generated.rs" "$output"
fi
