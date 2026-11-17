# avm-sim-guest-riscv

A bare-metal RISC-V binary wrapping `avm-sim-guest`. It exists to prove that the complete simulator,
with every dependency, compiles and links for `riscv32im-unknown-none-elf` and
`riscv64imac-unknown-none-elf` with no `std`. It is built, never executed, by
`scripts/check_embedded.sh`.

**The guest is unconstrained**: it trusts its hints, so a proof of its execution only shows that the
outputs follow from whatever the hints claim.

## Placeholder platform

- `_start` sets the stack pointer to `_stack_top` and calls `guest_main`, then halts with `ebreak`.
- The linker script (`link.x`) places code, data, the I/O sections, a heap and a stack in one RAM
  region. The heap is served by a bump allocator that never frees.
- Input: the host writes `[len: u32 LE][bytes]` at `_guest_input_start`, where `bytes` is a postcard
  `GuestInput` (`avm-sim guest-input` produces one).
- Output: the guest writes `[status: u32 LE][len: u32 LE][bytes]` at `_guest_output_start`. Status 0
  means `bytes` is a postcard `GuestOutput`; codes 1 to 4 are `GuestError::code()`; `0x100` means the
  output did not fit, `0x101` that the input length exceeds its section, `0x102` a panic.

A concrete zkVM guest replaces this crate with that VM's entry point and I/O.
