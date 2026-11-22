#!/usr/bin/env bash
# Copies the tx base VKs that the honk-epoch programs have compiled in
# (crates/avm-sim-epoch-honk/vks/private and public) from two VK files as bb writes them: by default
# the epoch fixture's, testdata/epoch/vks/{private,public}, which gen_epoch_fixture.sh copies from
# the circuits' build.
# Prints each copy it changes. With --check, changes nothing and fails if a copy differs from its
# file (run by the bootstrap).
#
# Usage: gen_tx_base_vks.sh [--check] [<private VK> <public VK>]
set -euo pipefail

here=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
check=0
if [ "${1:-}" = "--check" ]; then
  check=1
  shift
fi
case $# in
  0) sources=("$here/testdata/epoch/vks/private" "$here/testdata/epoch/vks/public") ;;
  2) sources=("$1" "$2") ;;
  *)
    echo "usage: $0 [--check] [<private VK> <public VK>]" >&2
    exit 1
    ;;
esac

dir=$here/crates/avm-sim-epoch-honk/vks
[ "$check" = 1 ] || mkdir -p "$dir"
failed=0
for i in 0 1; do
  kind=$([ "$i" = 0 ] && echo private || echo public)
  src=${sources[$i]}
  [ -f "$src" ] || { echo "$src not found" >&2; exit 1; }
  if cmp -s "$src" "$dir/$kind"; then
    continue
  fi
  if [ "$check" = 1 ]; then
    echo "crates/avm-sim-epoch-honk/vks/$kind differs from $src:" \
      "run avm-simulator-rs/scripts/gen_tx_base_vks.sh" >&2
    failed=1
  else
    cp "$src" "$dir/$kind"
    echo "updated crates/avm-sim-epoch-honk/vks/$kind from $src"
  fi
done
if [ "$check" = 1 ] && [ "$failed" = 0 ]; then
  echo "tx base VKs: up to date"
fi
exit "$failed"
