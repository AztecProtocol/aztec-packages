# AVM Rust simulator in SP1: cycle reduction plan

This plan reduces the RISC-V cycles the AVM simulator's guest spends inside SP1 6.10.0. It follows the profile of four corpus inputs, which showed that most cycles go to the interpreter itself, to software cryptography and to the output. It covers four changes:

1. Decode each instruction once.
2. Store memory in flat pages.
3. Compute expensive values outside the proof and check them inside it (hints).
4. Back BN254 field multiplication with SP1's 256-bit modular multiplication precompile.

Items 1, 2 and 3 are carried out in that order. Item 4 is planned only. The results go in a separate report.

## Contents

1. [Starting point](#1-starting-point)
2. [Measurement](#2-measurement)
3. [The output is left out](#3-the-output-is-left-out)
4. [Decode each instruction once](#4-decode-each-instruction-once)
5. [Flat memory](#5-flat-memory)
6. [Hints](#6-hints)
7. [BN254 multiplication on SP1's precompile (planned only)](#7-bn254-multiplication-on-sp1s-precompile-planned-only)
8. [Validation](#8-validation)
9. [Order of work and commits](#9-order-of-work-and-commits)

## 1. Starting point

SP1's profiler (`TRACE_FILE`, sampled every 10 to 50 cycles), as shares of all cycles:

| | bulk (136 M cycles, 65,933 instr.) | `check_circuit_token.001` (31 M, 7,145) | `proven_gadgets.002` (44 M, 26,735) | `check_circuit1.002` (48 M, 1,199) |
|---|---|---|---|---|
| Interpreter: `Machine::step`, `Memory::get`/`set`, memset/memcpy | ~55% | ~25% | ~64% | ~2% |
| Grumpkin addition (of which field inversion) | 26% (21%) | – | – | – |
| Poseidon2 | 6% | 28% | 1% | 62% |
| Output: encode and SHA-256 commit | 9% | 39% | 28% | 25% |
| Input decode | 2.5% | ~6% | ~3% | ~7% |

The interpreter costs about 1,100 cycles per AVM instruction on all three inputs that execute many instructions:

- **Memory is a `BTreeMap<u32, TaggedValue>`.** It accounts for about 20% of bulk, roughly 150 to 200 cycles per access, with 2 to 3 accesses per instruction.
- **`Machine::step` decodes the instruction from bytes on every execution.** It parses the operands and, for a field `SET`, converts the value into Montgomery form.

How the corpus uses memory and bytecode, measured natively with temporary instrumentation:

- **Memory.** Every call uses two regions. A stack sits below address 200 and a heap starts at 32,768; the highest address touched is 40,574. A call holds at most 7,875 cells (bulk), and most hold under 1,500.
- **Bytecode.** Each executed program counter runs 10 to 34 times on average (bulk 11.8, token 9.7, gadgets 34.5). The exception is `contract_class_limits` at 1.7, which loads 21 bytecodes of 52 KB each and executes about 4,570 distinct program counters among them.

## 2. Measurement

- **Cycles, not proofs.** Measurements come from SP1's executor: `scripts/sp1.sh corpus` for the whole corpus (64 inputs) and `execute` with `TRACE_FILE` for profiles. Both run on at most 4 CPUs.
- **Reference inputs.** The four inputs of section 1 are profiled after each step. The corpus CSV records total cycles, cycles per stage and SP1's gas estimate.
- **Proving** happens only at the end of a step, on smaller corpus transactions, with `sp1.sh prove --cpus 32 --max-memory-gb 50`. The bulk input is proved only if its estimate is clearly under about 10 minutes. At the measured CPU rate of about 0.12 M cycles/s, that means about 70 M cycles.

## 3. The output is left out

The output costs a fixed 12 M cycles: postcard encoding plus SHA-256 over 157 KB, 83% of it padding. It would hide the effect of the other changes and has its own planned fix (a compact encoding, plan section 13 of `SP1_PLAN.md`). For now:

- **By default, the guest commits a summary** instead of the output. The summary is the revert code, the gas used and the number of each kind of side effect, a few dozen bytes. The host tool computes the same summary natively and compares it byte for byte, which keeps a cheap check that the SP1 run matches.
- **A guest feature, `full-output`, keeps today's behaviour**: the whole postcard output is committed and compared byte for byte. `sp1.sh --full-output` selects it. Hints change what runs inside SP1 but not natively, so the full comparison is run over the corpus once they are in.
- **The summary function lives in `avm-sim-guest`**, so the native and SP1 sides share it. The cycle trackers become `decode`, `simulate` and `commit`; `encode` exists only with `full-output`.

## 4. Decode each instruction once

The AVM can jump to any byte offset, and an undecodable instruction must fail only when it is executed. So bytecode is not decoded ahead of time. Each instruction is decoded the first time its program counter runs, and the result is kept.

- **Per bytecode**, alongside the bytes in `Bytecodes`, a `DecodedBytecode` holds:
  - `instructions: Vec<Instruction>`, the decoded instructions in order of first execution;
  - an index from program counter to position in `instructions`, built from lazily allocated pages of 256 `u32` slots (1 KB each), where 0 means not decoded yet.
- **The index stays small.** The top-level vector has one entry per 256 bytes of bytecode (204 entries for 52 KB), and pages exist only where code runs. A dense index would be 208 KB per 52 KB bytecode, 4.4 MB for `contract_class_limits`.
- **Errors are not cached.** A failing decode is redone if it is reached again, which only happens on paths that halt.
- **`step` takes the cached `Instruction`** (a copy, about 72 bytes) instead of calling `decode`. If profiling shows the per-step spec lookup (`exec_opcode().spec()`) matters, the spec is stored in the cache too.

Expected: decode moves out of `step`'s per-instruction cost. The share is measured before and after, since `decode` is inlined into `step` today.

## 5. Flat memory

`Memory` keeps its interface (`get`, `set`, unwritten cells read as `FF(0)`) and changes representation:

- **Dense region: addresses below 2^20.** A vector of optional pages of 256 cells, allocated on first write. A page of `TaggedValue` (48 bytes each) is 12 KB. The page vector grows to the highest written page (at most 4,096 entries; 159 for the heap seen in the corpus).
- **Sparse region: addresses from 2^20 up.** The current `BTreeMap`, which no corpus input reaches but the AVM allows (addresses go up to 2^32 − 1).
- **Reads of unwritten cells allocate nothing.** A read through a missing page returns `FF(0)`.

A memory access becomes a bounds check, two indexed loads and a 48-byte copy, instead of a tree search. Page size is a trade-off. Each new page is zero-filled, which costs cycles and touches memory that SP1 must initialise and finalise. 256 cells puts a typical stack in one page and the bulk input's heap in 32. A compact cell layout (a tag byte plus 32 bytes of value) would cut page size by a third; it is tried only if page filling shows up in the profile.

## 6. Hints

A hint is a value computed outside the proof and checked inside it, where checking is much cheaper than computing. The main candidate known now is BN254 field inversion: 21% of the bulk input, through Grumpkin point addition and `FDIV`. An inverse is checked with one multiplication. Other candidates are chosen from the profile after items 1 and 2. A candidate must have a check that is cheap and complete, so that only the right value passes.

**The macro** lives in `avm-sim-crypto` (the lowest crate, so both the cryptography and the core can use it) and reads as a computation with its check:

```rust
let inverse = hint! {
    compute: inverse_by_exponentiation(x),
    check: |inverse| inverse * x == Fr::ONE,
};
```

- **The value must decode from bytes**, through a `Hint` trait with a fixed size. For `Fr`, decoding rejects non-canonical values: a hinted field element must be below the modulus.
- **A value that fails the check, or does not decode, stops the program.** In a zkVM that means no valid proof exists for that execution. Natively the check runs too, so a wrong `compute` is caught by the normal tests.

**The backend is chosen by the program, not by the simulator crates**, which stay free of zkVM dependencies. `hint` holds one function pointer: given an output buffer and the computation, fill the buffer. The program sets it once at start, and the default runs the computation directly, as native builds, tests and the 32-bit check need.

| Backend | How it fills the buffer |
|---|---|
| Native (default) | Runs the computation. |
| SP1 | Enters SP1's unconstrained mode (`syscall_enter_unconstrained`), runs the computation and writes the result to the hint stream (`FD_HINT`), then leaves. Memory writes made in unconstrained mode are undone on exit. The proven code then reads the value with `read_vec`, which places it in memory never written before, as SP1's hint reads require. |
| Record, then replay (other zkVMs) | A native run records each result in order, and the zkVM run reads them back from its input. This works on any zkVM with an input stream, RISC Zero for example. It is not built now, but the interface allows it. |

SP1 also has host-side hooks for some computations (`FD_FP_INV` computes a modular inverse in the host), which would avoid running the computation in unconstrained mode at all. They are SP1-specific and are noted as a later refinement of the SP1 backend.

**As built**, three things differ from this design (see `SP1_OPT_REPORT.md`, section 4):

- **Naming.** The mechanism is called *advice* (`advice!`, `Advisor`, `Advice`), because "hints" already names the world-state answers the simulator reads.
- **No global hook.** The workspace forbids `unsafe`, which rules out a global function pointer that could be called safely. So the advisor is a trait object passed from the program through `simulate_with_advisor` to the interpreter.
- **Affine Grumpkin addition.** It replaces arkworks' projective addition, because arkworks' inversion cannot be reached from outside it.

## 7. BN254 multiplication on SP1's precompile (planned only)

Poseidon2 needs about 490 BN254 scalar-field multiplications per permutation, and Grumpkin arithmetic runs on the same field. On SP1 each is a software Montgomery multiplication over four 64-bit limbs. SP1's `UINT256_MUL` precompile (`syscall_uint256_mulmod`) computes `x * y mod m` for a 256-bit modulus in one call.

- **Representation.** The `Fr` facade hides arkworks, so its representation can change on SP1 without touching its users. With Montgomery form, a product through the precompile needs a second call to remove the extra factor R. A canonical representation needs one call per multiplication but changes every conversion. The choice is made by measuring both on Poseidon2.
- **Backend.** Selected like the hint backend (section 6), so the simulator crates stay zkVM-neutral and other zkVMs can plug in their own big-integer precompiles.
- **Cost model.** A precompile call costs few cycles but adds rows to its own chip, so the comparison uses SP1's gas estimate and a small proof, not cycles alone.
- **Expected effect.** Large on Poseidon2-heavy transactions: `check_circuit1.002` is 62% Poseidon2 and the token transfer 28%. Smaller on interpreter-bound ones.

## 8. Validation

- **After every change**, natively:
  - `cargo test --release` and the corpus parity tests (`AVM_SIM_CORPUS_DIR=$PWD/corpus cargo test --release -p avm-sim-tests`), which compare with the C++ simulator's results;
  - `./bootstrap.sh` checks (fmt, clippy, RISC-V builds, feature guard);
  - `scripts/test_wasm32.sh` with the corpus for the memory change, the only place with a 32-bit `usize`.
- **In SP1:**
  - `scripts/sp1.sh check`, then the corpus run, with every summary equal to the native one;
  - after hints, the corpus once with `--full-output`, with every output equal byte for byte.
- **Unit tests.** New code gets unit tests in its crate: memory page boundaries and the sparse region, decode-cache hits and misses, and hint checks rejecting wrong and non-canonical values.

## 9. Order of work and commits

1. Leave the output out (section 3). Commit, then take the baseline: corpus CSV and the four profiles.
2. Decode once (section 4). Validate, measure, commit.
3. Flat memory (section 5). Validate, measure, commit.
4. Profile again and pick the hint candidates. Add the hint mechanism with its native and SP1 backends, and apply it to the candidates (section 6). Validate, including the full-output corpus run, then measure and commit.
5. Prove two or three smaller corpus transactions before and after, at 32 CPUs and 50 GB.
6. Write the report: cycles before and after per step, per input and over the corpus, plus proving times and what is left.

Commits are local only, with conventional-commit messages, and never include `labs`.
