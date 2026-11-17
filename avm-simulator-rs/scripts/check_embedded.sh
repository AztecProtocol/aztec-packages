#!/usr/bin/env bash
# Build-only checks for the bare-metal guest, plus a guard on the features of the guest library's
# dependencies (the core, the crypto crate, postcard) in the host build graph.
#
# 64-bit RISC-V (rv64im, as SP1 and ZisK run it) is the simulator's primary target. Its exact build
# is the SP1 guest (sp1/, built with SP1's own toolchain); riscv64imac-unknown-none-elf is the nearest
# target the pinned stable toolchain has, and stands in for it here. riscv32im-unknown-none-elf is a
# secondary build-only check that keeps a 32-bit zkVM possible.
#
# The guard exists because cargo unifies features across a workspace build: a std crate elsewhere
# in the workspace could enable `std`, `asm` or `parallel` on an arkworks crate and silently make
# the x86_64 tests run different code than the RISC-V build.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

for target in riscv64imac-unknown-none-elf riscv32im-unknown-none-elf; do
  cargo build --locked --profile guest -p avm-sim-guest-riscv --target "$target"
  elf=target/$target/guest/avm-sim-guest-riscv
  text=$(size -A "$elf" | awk '$1 == ".text" { print $2 }')
  echo "avm-sim-guest-riscv $target: .text = $text bytes"
done

forbidden='^(std|asm|parallel)$'
guest_deps=$(cargo tree --locked -p avm-sim-guest -e normal --prefix none --format '{p}' \
  | grep -v 'proc-macro' | sed 's/ (\*)$//' | sort -u)
# Without -p, cargo tree resolves features for the default members together, as `cargo build` does.
host_graph=$(cargo tree --locked -e normal --prefix none --format '{p}|{f}' \
  | grep -v 'proc-macro' | sed 's/ (\*)$//' | sort -u)

failed=0
while IFS='|' read -r pkg features; do
  if ! grep -qxF "$pkg" <<<"$guest_deps"; then
    continue
  fi
  for feature in ${features//,/ }; do
    if [[ "$feature" =~ $forbidden ]]; then
      echo "feature guard: $pkg has feature '$feature' enabled in the host build graph" >&2
      failed=1
    fi
  done
done <<<"$host_graph"

if [ "$failed" -ne 0 ]; then
  exit 1
fi
echo "feature guard: ok"
