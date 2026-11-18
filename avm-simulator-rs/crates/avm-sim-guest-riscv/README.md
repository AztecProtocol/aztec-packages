# avm-sim-guest-riscv

A bare-metal RISC-V binary wrapping `avm-sim-guest`. It exists to prove that the complete simulator,
with every dependency, compiles and links for `riscv64imac-unknown-none-elf` and
`riscv32im-unknown-none-elf` with no `std`. It is built, never executed, by
`scripts/check_embedded.sh`.

64-bit RISC-V (`rv64im`) is the simulator's primary target; the SP1 guest in `../../sp1/` is its
exact build. `riscv64imac-unknown-none-elf` is the nearest bare-metal target of the pinned stable
toolchain and stands in for it where the SP1 toolchain is not installed, as in CI.
`riscv32im-unknown-none-elf` is a secondary check that keeps a 32-bit zkVM possible.

**The guest is unconstrained**: it trusts the DB answers of its input, so a proof of its execution
only shows that the outputs follow from whatever those answers claim.

## Placeholder platform

- `_start` sets the stack pointer to `_stack_top` and calls `guest_main`, then halts with `ebreak`.
- The linker script (`link.x`) places code, data, the I/O sections, a heap and a stack in one RAM
  region. The heap is served by a bump allocator that never frees.
- Input: the host writes `[len: u32 LE][bytes]` at `_guest_input_start`, where `bytes` is an encoded
  `GuestInput` (`avm_sim_guest::codec`; `avm-sim guest-input` produces one).
- Output: the guest writes `[status: u32 LE][len: u32 LE][bytes]` at `_guest_output_start`. Status 0
  means `bytes` is an encoded `GuestOutput`; codes 1 to 4 are `GuestError::code()`; `0x100` means the
  output did not fit, `0x101` that the input length exceeds its section, `0x102` a panic.

A concrete zkVM guest replaces this crate with that VM's entry point and I/O.
