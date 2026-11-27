# AVM-R, a load/store ISA for public execution: prototype plan

This plan prototypes a new instruction set for public execution, called AVM-R here, and measures it against today's AVM in the zkVM guest (SP1 6.10 and ZisK).

AVM-R keeps what Noir's compiled code needs and drops what the AVM added for its circuit:
- runtime type tags
- per-operand addressing modes
- opcode variants by operand width

The prototype:
- converts the corpus's existing AVM bytecode to AVM-R
- runs it on a new interpreter in `avm-sim-core`
- checks that every corpus input produces the same output
- measures cycles, proving cost and bytecode size

Results go in `ISA_REPORT.md`.

## Contents

1. [Context](#1-context)
2. [Decisions](#2-decisions)
3. [The instruction set](#3-the-instruction-set)
4. [The prototype](#4-the-prototype)
5. [Milestones](#5-milestones)
6. [Validation and measurement](#6-validation-and-measurement)
7. [Later, not in this plan](#7-later-not-in-this-plan)
8. [For the user to decide](#8-for-the-user-to-decide)
9. [What the report should contain](#9-what-the-report-should-contain)

## 1. Context

### 1.1 Where the idea comes from

The starting question was whether the guest could jump into contract code instead of interpreting it, if the AVM were RISC-V. The answer:

- **SP1 and ZisK normally can't do it.** Both build the program into the verifying key: SP1 as a fixed program table, ZisK as a ROM made from the ELF at setup. Fetching an instruction means looking it up in that table, not reading memory. So bytes read from the input can't be executed.
- **SP1 6.10 has an "untrusted programs" mode.** It is the `untrusted_programs` feature of `sp1-zkvm`, implemented in `sp1-core-executor` 6.10.0. It provides:
  - instruction fetch and decode from heap pages marked read and execute
  - an `MPROTECT` syscall, limited to the heap
  - a handler at `trap_context` for page-permission violations

  It lacks what an interpreter gives for free:
  - **No privilege boundary.** One set of page permissions applies to all code, and contract code can call any syscall, including `COMMIT` and `HALT`.
  - **Only page faults trap.** An undecodable instruction, a misaligned pc or access, or an unknown syscall ends execution with no proof. Every AVM failure, by contrast, must be a provable revert.
  - **No gas metering.**

  Fixing these means software fault isolation, checked when a class is registered.
- **The gain is mostly not in dispatch.** `step` costs about 350–410 cycles per AVM instruction (`SP1_OPT_REPORT.md`, section 4.3). Decoding is already cached. Most of the remaining cost is the data model: every memory cell is a tag plus a 256-bit field element. Memory is also about two thirds of the token transfer's trace area (same report, section 7).
- **Real RISC-V would make Brillig code much larger.** RISC-V has 31 registers, and the corpus's frames use up to 92 slots. That needs either register allocation, or a load, load, operate, store sequence for each Brillig instruction: about 16 bytes per instruction instead of about 5.

So the useful step is a simpler ISA and data model. It should look like RISC-V: load/store, no addressing modes, few formats. But it should keep a large register window, as Lua's and Dalvik's VMs do. Native execution can come later, from that ISA.

### 1.2 What the corpus does

These numbers come from a throwaway tool run over `avm-simulator-rs/corpus/avm`. The corpus has:
- 54 inputs
- 30 distinct classes
- 1,195,523 bytes of bytecode
- 234,661 instructions in the bytecode
- 214,772 executed instructions

The tool was a copy of the simulator with counters in `step`. It is at `/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/f95e7330-1e73-4096-97af-29a3440bbf4b/scratchpad/isa-stats/`, which may have been cleared since.

Executed instructions:

| Opcode | Share |
|---|---|
| Add | 24.9% |
| Mov | 23.8% |
| JumpI | 13.5% |
| Set | 10.6% |
| Jump | 6.7% |
| Lt | 5.8% |
| Eq | 3.4% |
| Cast | 2.8% |
| Lte, InternalCall, InternalReturn, Mul | 1.2–1.7% each |
| Everything else (world state, hashes, curves, external calls, …) | 2.6% |

- **Types.** Among instructions that read a typed value:
  - 63% are u32: addresses, indices, loop counters
  - 17% are u1, mostly branch conditions
  - 13% are Field, mostly moves and constants
  - 4% are u8

  Actual field arithmetic is under 3% of executed instructions.
- **Moves.** 48% copy between frame slots or fixed cells, 30% store through a pointer, and 21% load through a pointer.
- **Common pairs.**
  - Add→Mov: 26.6k (compute an address, then load or store)
  - Lt/Eq/Lte→JumpI: 22k
  - Set→InternalCall: 3.0k of the 3.3k calls
- **Calls.** Brillig spends 4 instructions around each internal call: set the frame size, save the stack pointer, bump it, and restore it afterwards. That is 10.6% of instructions in the bytecode and 6.2% of executed ones.

Operands and constants, counted in the bytecode:

- **Largest offsets.** The largest frame offset is 91, and the largest direct address is 119.
- **Direct operands:**
  - 43% are address 2, where Brillig keeps the constant 1
  - 33% are addresses 64–127; Noir globals start at 67 and hold hoisted constants
  - 15% are address 1, the free-memory pointer
  - 7% are scratch space (3–63)
  - 3% are address 0, the stack pointer
- **Indirect operands** appear only in:
  - moves
  - IndirectConst (`Set` with an indirect destination)
  - operands of world-state and gadget opcodes
  - the transpiler's hand-written MSM procedure (`avm-transpiler/src/procedures/msm.rs`), whose `EQ`, `LT` and `JUMPI` take an indirect operand
- **Constants.** 85% are below 2^12, 76% are u32, and 1,305 are full field elements.
- **Jumps.** 88.5% go less than 128 bytes and 99.7% less than 32 KB.
- **Bytes.** An instruction takes 5.09 bytes on average. About 18% of all bytes are the per-instruction addressing-mode byte.
- **Size estimate.** Each instruction was re-encoded in the wire format of section 3.4 at the same instruction count. That gives 915,212 bytes, 23% less than today.

### 1.3 Brillig is already a load/store machine

Brillig's instructions (`noir/noir-repo/acvm-repo/brillig/src/opcodes.rs`) take memory operands, but only of two kinds:
- **Arithmetic operands** are either `Direct` (a fixed cell) or `Relative` (a frame slot).
- **The heap** is reached only through `Load`, `Store` and `IndirectConst`.
- **Typed operations carry their type.** `BinaryIntOp` and `Not` carry a bit size. `BinaryFieldOp` works on Field. `Const` and `Cast` carry their result type.
- **Untyped operations only copy.** These are `Mov`, `Load`, `Store` and `ConditionalMov`.
- **Calls** are `Call` and `Return`. Ordinary instructions manage the stack pointer (`compiler/noirc_evaluator/src/brillig/brillig_ir/codegen_calls.rs`).

The AVM adds, on top of Brillig:
- per-operand indirect and relative bits
- 8/16/32-bit opcode variants
- tags checked at runtime
- gas charged for addressing

As far as I can tell, these exist so the vm2 circuit can rely on value ranges and fixed operand widths. In the guest they only cost cycles.

The transpiler also drops Brillig's bit sizes. An AVM `ADD_8` has no type; it takes its type from its operands' tags at runtime. This matters for the converter (section 4.2).

## 2. Decisions

Made by the user:

1. **A whole new ISA is on the table, as long as it is equivalent.** This plan reads "equivalent" as: every program the Noir compiler emits produces the same results. Programs Noir never emits, such as one that relies on a tag error, may behave differently.
2. **Convert existing bytecode.** The prototype converts the corpus's existing AVM bytecode to the new ISA, so no contract is recompiled. A new interpreter runs it behind a feature flag. The prototype compares cycles, shards and bytecode size with today's interpreter. (Proposed in the discussion and accepted.)
3. **Standing rules for this line of work:**
   - working code and measured costs over hardening
   - compare at HEAD
   - build ZisK guests with thin LTO only
   - prove with SP1 using `--cpus 32 --max-memory-gb 50`, and never prove the bulk input unless it will clearly finish in about 10 minutes
   - build only what the task needs

Made in this plan, for the prototype only:

4. **Gas stays the AVM's.** Each AVM-R instruction is charged the gas of the AVM instructions it came from (section 3.6). So outputs must match byte for byte, fees included. A new gas schedule is later work.
5. **Memory stays unified.** Frames, fixed cells and the heap are one memory of 2^32 cells, as in the AVM, and the frame base is the value of cell 0. This is what lets the converter work from AVM bytecode alone.
6. **No write the AVM program makes is dropped.** A merged instruction performs all the writes of the instructions it replaces, even writes that look dead. Equivalence then holds by construction. Removing dead writes needs liveness analysis and is later work.

Section 8 lists what is left to the user: where AVM-R code comes from in the long run, frames and globals beyond the register window, the gas schedule, and what happens to vm2.

## 3. The instruction set

### 3.1 Values and widths

- **Cells.** A cell holds an untyped value v, an integer with 0 ≤ v < p, where p is the BN254 scalar field modulus. Unwritten cells hold 0.
- **Widths.** A width is one of u1, u8, u16, u32, u64, u128 or F.
- **Integer instructions.** An instruction of integer width w reads each input as v mod 2^w and writes a result below 2^w. For well-typed inputs, which are already below 2^w, this is exactly the AVM's operation on that tag. `avm-sim-core/src/alu.rs` and `tagged_value.rs` define the semantics to match, including shifts by w or more and division by zero.
- **Field instructions.** An instruction of width F reads its inputs as field elements and writes a field element. `lt` and `lte` on F compare the integers, as the AVM does.
- **Comparisons.** `eq`, `lt` and `lte` write 0 or 1.
- **Casts.** `trunc.w` writes v mod 2^w, and `trunc.F` copies the value (a cast to Field). This matches Brillig's cast (`acvm-repo/brillig_vm/src/cast.rs`):
  - Field to uN truncates.
  - uM to uN truncates or zero-extends.
  - uN to Field keeps the value.

  So a cast needs no source type.
- **Errors.** There are no tag errors. All other AVM errors stay:
  - division by zero
  - an out-of-range address
  - an invalid jump target
  - a pointer or frame base of 2^32 or more
  - the world-state and call errors

### 3.2 Registers

An operand is a register number. In the wire format it is one byte:

| Byte | Register |
|---|---|
| 0x00–0x7F | frame cell fp + n |
| 0x80–0xF7 | fixed cell n − 0x80 (cells 0–119) |
| 0xF8–0xFB | temporaries t0–t3 |
| 0xFC + u32 | frame cell fp + offset (long form) |
| 0xFD + u32 | fixed cell (long form) |

- **fp** is the value of cell 0, the AVM's base address. The program changes it with ordinary instructions (Brillig's call sequence), so the interpreter must see every write to cell 0. It may cache fp and refresh it after any write that can reach cell 0, or read it on each instruction as today.
- **Temporaries** are cells outside the 32-bit address space, so no program pointer can reach them. Only the converter uses them, within the expansion of a single AVM instruction.
- **Long forms** never occur in the corpus, but they must work.

### 3.3 Instructions

| Group | Instruction | Meaning |
|---|---|---|
| Arithmetic | `op.w rd, ra, rb` | op is add, sub, mul, div, eq, lt, lte, and, or, xor, shl or shr; `fdiv` for F only |
| | `op.w rd, ra, imm` | the same with a constant second input; used by merged instructions and later compilers |
| | `not.w rd, ra` | bitwise not within w |
| | `trunc.w rd, ra` | cast |
| Constants | `li.w rd, imm` | imm < 2^64, truncated to w |
| | `lc.w rd, k` | entry k of the bytecode's constant pool, for wider values |
| Data | `mov rd, rs` | copy a cell |
| | `ld rd, [ra + imm]` | rd = mem[value(ra) + imm] |
| | `st rs, [ra + imm]` | mem[value(ra) + imm] = rs |
| | `sel rd, rc, ra, rb` | rd = ra if rc ≠ 0, else rb |
| | `lea rd, rs` | rd = the address of register rs |
| Control | `jmp off` | jump, relative to the instruction's start |
| | `br rc, off` | jump if rc ≠ 0 |
| | `call off`, `ret` | internal call and return; as in the AVM, the program manages the frame base |
| Everything else | `sys id, imm…, r…` | one opcode for: environment, calldata and returndata, storage, note hashes, nullifiers, logs, messages, external calls, return and revert, Poseidon2, SHA-256, Keccak, ECADD, to-radix and debug log |

Each `sys` operand has a fixed role per id, taken from the AVM opcode:
- **Value register:** the input is the register's value.
- **Pointer register:** the register holds the start address of a memory region.
- **Result register:** the output is written to the register.

The AVM's immediates stay immediates: the environment variable, the contract-instance member and the debug-log message size.

### 3.4 Wire format

This is a starting point; section 1.2 estimated it at 23% smaller than the AVM on the corpus. The implementer may change it if measurements say so.

- **Header:** a format version byte, then the constant pool: an unsigned LEB128 count followed by canonical 32-byte big-endian values.
- **Opcode:** one byte per instruction, packing the operation and the width. `sys` adds an id byte.
- **Registers:** one byte each (section 3.2).
- **Numbers:** immediates, pool indices and jump offsets are LEB128. Jump offsets are signed.
- **Decoding:** any instruction start can be decoded on its own. So decoding can stay lazy and cached per pc, as today.

### 3.5 Lowering AVM instructions

| AVM | AVM-R |
|---|---|
| D or R operand | the register for that cell |
| I or RI input of an instruction other than MOV | `ld t, [r]`, then use t |
| I or RI output of an instruction other than MOV | write t, then `st t, [r]` |
| ADD…SHR, NOT | `op.w`, with w taken from the recording (section 4.2) |
| CAST to tag t | `trunc.t` |
| SET with tag t | `li.t`, or `lc.t` for values of 2^64 or more |
| MOV with neither operand, the source or the destination indirect | `mov`, `ld` or `st`; with both indirect, `ld t` then `st` |
| JUMP, JUMPI, INTERNALCALL, INTERNALRETURN | `jmp`, `br`, `call`, `ret` |
| The transpiler's ConditionalMov lowering: `JUMPI c, T; MOV b→d; JUMP E; T: MOV a→d; E:` | `sel d, c, a, b`, if nothing else jumps to T or into the sequence |
| Every other opcode | `sys`, with `ld`, `st`, `lea` or `li` into temporaries when the AVM operand's mode differs from the operand's role, for example `lea t, r` when a region operand was addressed directly |

- **Jump targets.** The converter does not expect a jump target that isn't the start of an AVM instruction, since Brillig only jumps to labels. It reports one as unsupported.
- **Undecodable bytes** become an instruction that halts with the AVM's decode error.

### 3.6 Gas

- **Per instruction.** Each AVM-R instruction carries the static gas of the AVM instruction it came from: opcode gas plus addressing gas. In an expansion, only the first instruction carries it. `sys` computes dynamic gas exactly as today.
- **Merged instructions.** An instruction formed from several AVM instructions carries their sum. `sel` carries two sums, one per branch, because the AVM's lowering executes different instructions on each branch.
- **Why this is exact:**
  - Charges keep their order.
  - Nothing that reads the remaining gas is ever merged. Only `GETENVVAR` 10 and 11 and `CALL`/`STATICCALL` read it, the calls through `gas::limit_for_call`.
  - An exceptional halt consumes the call's whole allocation (`execution.rs`: `frame.gas_used = frame.gas_limit`). So where inside a run of instructions an out-of-gas halt falls doesn't change the outcome.

## 4. The prototype

### 4.1 Where the code goes

- **A module in `avm-sim-core`** (`no_std`), for example `src/avmr/`, containing:
  - the instruction types
  - the wire format: encoder, decoder, and a text disassembler for debugging
  - the converter
  - the interpreter
- **No second implementation of world state, side effects, calls or gas.** Move what `Machine::step` does for those opcodes into functions that take resolved addresses, and have both interpreters call them.
- **A guest feature, `avm-r`,** in `avm-sim-guest`, forwarded by the SP1 and ZisK programs, selects AVM-R. Guest builds without it are unchanged. Only the per-transaction guest is in scope, not the epoch program.
- **An `avm-sim` CLI subcommand** prints static and executed counts and sizes for both ISAs over a corpus directory: opcode mix, bytes per class and executed instructions. The report's numbers must be reproducible with it.

### 4.2 Widths

AVM ALU opcodes carry no type, so the converter can't read the width from AVM bytecode. For the prototype:

- **Record.** A native run of today's interpreter records, for each executed ALU and NOT instruction, the tag of its input, keyed by class id and pc. Brillig-generated code uses one type per instruction, so each instruction should see a single tag. The recorder reports any instruction that sees more than one.
- **Convert.** The converter takes widths from that record. An instruction the record doesn't cover, because the corpus never executes it, gets a reserved "unknown" width that halts if executed.
- **Keep it out of the guest.** The recording runs natively only, behind a feature or in the CLI crate, so guest builds don't pay for it.

This is a measurement shortcut. Real AVM-R code would come from Brillig, whose instructions carry their bit sizes (section 7).

### 4.3 How the guest gets AVM-R code

Today the guest reads bytecode from the replayed contract DB answers. It checks the published payload against the class id, then decodes it (`avm-sim-core/src/contracts.rs`, `avm-sim-guest/src/db_answers.rs`). The class id commits to the AVM bytecode, so AVM-R code can't take its place there. For the prototype:

- **Host.** The recorder converts each class's bytecode and adds the AVM-R code to that class's contract DB answer.
- **Guest.** The guest checks the AVM payload as today, then runs the AVM-R code from the answer **without checking that it matches the AVM bytecode**. In a deployment, the AVM-R code would be the published bytecode, and the class id would commit to it.
- **Decoding.** The guest decodes AVM-R code lazily per pc, like today's `InstructionCache`.
- **Conversion cost.** Conversion runs on the host, so it is not in the cycle counts. The report must say so.

### 4.4 The interpreter

- **Decoding.** Each pc is decoded once into a small struct holding:
  - a handler code combining operation and width
  - resolved operands: which base (frame, fixed or temporary) plus an offset
  - an immediate
  - the static gas
- **Dispatch** is on the handler code. There is no addressing loop and no tag check.
- **Memory in M1** is today's `Memory`. Tags are still written but AVM-R instructions never check them:
  - A result gets the tag of its width, or u1 for comparisons.
  - `li`, `lc` and `trunc` write the tag of their width, F for `trunc.F`.
  - `mov`, `ld`, `st` and `sel` copy the cell together with its tag.

  The world-state and gadget code then runs unchanged and checks its tags as before. M4 removes the tags.
- **Calls and returns** use the existing call stack and its limits.

## 5. Milestones

Each milestone ends with commits on `fc/avm-sim-rs` (local, not pushed) and a section of `ISA_REPORT.md`. Stage only your own files: the tree has unrelated uncommitted changes in `l1-contracts/` and `labs`.

### M1: AVM-R, native

1. Width recording (section 4.2).
2. Instruction types, wire format and disassembler, with round-trip tests.
3. The converter (section 3.5). The only merged instruction at this stage is `sel`.
4. The interpreter (section 4.4) and the guest feature (sections 4.1 and 4.3).
5. Tests:
   - Each operation and width against `alu.rs`: random inputs below 2^w, plus the edge cases (zero, the maximum value, shifts by w or more, division by zero).
   - The whole corpus through the native guest, with and without `avm-r`: the full outputs must be equal byte for byte. Investigate every difference; the only acceptable cause is a tag error that the AVM run hit.
6. Counts and sizes from the CLI subcommand, for both ISAs:
   - bytes per class and in total
   - instructions in the bytecode
   - executed instructions

### M2: cost in the zkVMs

- **SP1 corpus.** Run `scripts/sp1.sh corpus` with and without `avm-r` at HEAD. Report:
  - cycles and gas per input
  - simulation cycles per executed AVM instruction and per executed AVM-R instruction: the median over inputs with at least 1,000 instructions, as in `SP1_OPT_REPORT.md`
- **SP1 profiles.** Profile two interpreter-bound inputs, `proven_gadgets.002` and `check_circuit1.005`, with `TRACE_FILE`.
- **ZisK.** Corpus steps, thin LTO.
- **SP1 proofs.** Prove `msm_scalar_modulus.002`, the token transfer (`check_circuit_token.001`) and `proven_gadgets.002`. Report shards, proving time and peak memory. Re-prove the baseline only if its cycles at HEAD differ from section 7 of `SP1_OPT_REPORT.md`.

### M3: merged instructions in the decoder

When decoding, merge common sequences into one decoded entry, without changing the wire format.
- **Jump targets.** The entry at the first pc runs the whole sequence. A jump into the middle uses that pc's own unmerged entry, so jump targets need no analysis.
- **Writes and gas.** Each merged entry performs all the writes of its parts and carries their gas.

Candidates, from section 1.2:

1. **Brillig's call sequence:** `li` the frame size, save the frame base, bump it, `call`. All four writes are kept.
2. **Compare and branch:** `lt`, `eq` or `lte`, then `br` on its result. The comparison's result is still written.
3. **Address and memory access:** `add`, then `ld` or `st` through the sum. The sum is still written.
4. **A constant and its use:** `li`, then an operation that reads it.

Add them one at a time. For each, measure executed entries natively and SP1 corpus cycles. Report each one's gain; the user decides which to keep, since each adds interpreter cases.

### M4: the data model

1. **Untyped cells.** Remove tags from AVM-R memory. The shared world-state and gadget code reads each cell as the type the AVM opcode expects (`ExecSpec::inputs`) and writes plain values. Measure.
2. **Narrow cells.** Over 80% of typed instructions work on u32, u1 or u8 values. So store each cell as one 64-bit word plus a "wide" bit, with the three upper limbs in a side array only for values of 2^64 or more. Integer instructions then touch one word per value. Measure cycles and, on the three proven inputs, shards. Memory is most of SP1's trace area, so this is where proving time should change.

### M5: gas per basic block

1. **At decode time,** sum the static gas of each basic block. Blocks end at jumps, branches, calls, returns, `sys` instructions and jump targets.
2. **On entering a block,** check whether the call's remaining gas covers the sum in both dimensions:
   - If it does, charge the sum once and run the block without per-instruction gas.
   - Otherwise, run the block charging per instruction, which finds the exact instruction that runs out of gas.
3. **Exactness.** This is exact for the reasons in section 3.6: every gas reader is a `sys` instruction, and `sys` ends a block.

Measure.

## 6. Validation and measurement

- **Native, after every change:**
  - the M1 corpus equality test on full outputs
  - the existing parity tests (`cargo test --release`)
  - the CLI counts
- **zkVM:** SP1 corpus cycles and gas with the default summary output, since the native test covers full outputs. ZisK thin builds only.
- **Proving:**
  - use `--cpus 32 --max-memory-gb 50`
  - check the host's load and free memory first
  - never the bulk input unless it will clearly finish in about 10 minutes
- **Baselines** are taken at HEAD, not at older commits.

## 7. Later, not in this plan

- **AVM-R code from Brillig.** A second emitter in `avm-transpiler` would take widths from Brillig's bit sizes, so the width recording goes away. A corpus for it needs the contracts' Brillig, which the current corpus doesn't carry.
- **Or AVM-R code from Noir's SSA.** A new backend in noir-lang/noir would give:
  - explicit types and calls
  - real register allocation
  - constants as immediates
  - no Brillig call sequence
- **Liveness-aware lowering.** It would:
  - drop the dead writes that merged instructions keep (decision 6)
  - use immediates for constant globals
  - use a real windowed `call` (the callee's r0 is the caller's rk) instead of the program managing cell 0
- **Separating frames from the heap.** This needs Brillig never to form a pointer into the stack region; spills already go to the heap, but that needs checking. Separated frames could live in machine registers when compiling ahead of time.
- **A gas schedule** of AVM-R's own.
- **Class ids committing to AVM-R bytecode,** and the publication limit: 3,000 fields, about 93 KB. The corpus's largest class is 52 KB.
- **Native execution** of contract code in the zkVM (section 1.1).

## 8. For the user to decide

1. **Where AVM-R code comes from:**
   - transpiled from Brillig: no Noir change, but Brillig's call sequences have to be recognised by pattern, which breaks if Noir changes its code generation
   - a new backend from SSA: a compiler project in noir-lang/noir
2. **Frames over 128 slots and fixed cells from 120 up.** The corpus has none. Long register forms cost bytes. Brillig's maximum frame size is configurable, and it can spill to the heap.
3. **Gas.** AVM-R needs its own schedule eventually; the prototype keeps the AVM's.
4. **vm2.** AVM-R is for the zkVM path only.

## 9. What the report should contain

- **A summary table** for the AVM and for AVM-R after each milestone:
  - SP1 corpus cycles and gas
  - ZisK steps
  - cycles per executed instruction
  - bytecode size
  - instructions in the bytecode and executed
- **Equivalence:** the inputs compared, and any differences with their causes.
- **Width recording:** how many instructions it covered, and any instruction seen with two tags.
- **Proving:** shards, time and peak memory for the three inputs, with the host load.
- **Results** of the merged instructions (M3, gain per instruction), the data model (M4) and gas per basic block (M5).
- **What surprised you,** and what you would do next.
