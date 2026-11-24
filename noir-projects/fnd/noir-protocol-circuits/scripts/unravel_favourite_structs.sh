#!/usr/bin/env bash

# Usage:
# ./scripts/unravel_favourite_structs.sh

# This will help Mike manually audit the protocol circuits, eventually.

FILE="${1:-structs.txt}" # Defaults to structs.txt if not given

append_line_break() {
  local name="$1"
  local LINE_BREAK="##############################################################################################################"
  echo -e "\n\n\n$LINE_BREAK\n$name\n$LINE_BREAK\n\n\n" >> "$FILE"
}

echo "" > "$FILE"

append_line_break "PRIVATE KERNEL INIT"
node scripts/unravel_struct.js target/private_kernel_init.json --all >> "$FILE"

append_line_break "PRIVATE KERNEL INNER"
node scripts/unravel_struct.js target/private_kernel_inner.json --all >> "$FILE"

append_line_break "PRIVATE KERNEL RESET"
node scripts/unravel_struct.js target/private_kernel_reset_4_4_4_4_4_4_4_4_4.json --all >> "$FILE"

append_line_break "PRIVATE KERNEL RESET TAIL"
node scripts/unravel_struct.js target/private_kernel_reset_tail.json --all >> "$FILE"

append_line_break "PRIVATE KERNEL RESET TAIL TO PUBLIC"
node scripts/unravel_struct.js target/private_kernel_reset_tail_to_public.json --all >> "$FILE"

append_line_break "PRIVATE KERNEL HIDING TO ROLLUP"
node scripts/unravel_struct.js target/hiding_kernel_to_rollup.json --all >> "$FILE"

append_line_break "PRIVATE KERNEL HIDING TO PUBLIC"
node scripts/unravel_struct.js target/hiding_kernel_to_public.json --all >> "$FILE"
