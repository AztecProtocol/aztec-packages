# AVM Rust simulator in SP1: cycle reduction report

This report covers two rounds of work on the AVM simulator's guest in SP1 6.10.0:

- **Round 1** (`SP1_OPT_PLAN.md`): the output left out of the measurements, then decoding each instruction once, flat memory, and checked advice for field inverses.
- **Round 2** (items 1 to 3 of round 1's "what is left"): field elements held as plain integers and multiplied with SP1's `UINT256_MUL` precompile, a fixed-width input encoding instead of postcard, and several iterations on the interpreter's `step`. Then the hints moved out of the proof: the guest replays DB answers recorded by a native run, from an input in 64-bit words (section 4.4).

All numbers are SP1 executor cycles (RISC-V instructions) and SP1's gas estimate, measured on the 64-input corpus. Proving numbers are in [section 7](#7-proving).

## Contents

1. [Summary](#1-summary)
2. [Measurement](#2-measurement)
3. [Round 1: decode once, flat memory, advice](#3-round-1-decode-once-flat-memory-advice)
4. [Round 2: field multiplication, input encoding, `step`](#4-round-2-field-multiplication-input-encoding-step)
5. [The advice mechanism](#5-the-advice-mechanism)
6. [Where the cycles go now](#6-where-the-cycles-go-now)
7. [Proving](#7-proving)
8. [What is left](#8-what-is-left)
9. [Commits](#9-commits)

## 1. Summary

| | Start | After round 1 | After round 2 | Now (with 4.4) | Start → now |
|---|---|---|---|---|---|
| Corpus, all cycles | 749.5 M | 588.6 M | 193.4 M | 166.8 M | −78% |
| Corpus, input decoding | 154.8 M | 154.8 M | 20.2 M | 0.8 M | −99% |
| Corpus, simulation | 587.3 M | 426.4 M | 170.8 M | 164.1 M | −72% |
| Corpus, SP1 gas | 675.4 M | 561.2 M | 217.3 M | 180.5 M | −73% |
| Bulk input (65,933 instructions) | 125.3 M | 52.9 M | 27.5 M | 26.8 M | −79% |
| `proven_gadgets.002` (26,735) | 32.3 M | 16.1 M | 9.5 M | 9.3 M | −71% |
| `check_circuit1.005` (28,435) | 39.3 M | 18.7 M | 10.7 M | 10.6 M | −73% |
| `check_circuit1.002` (Poseidon2-bound) | 36.1 M | 36.0 M | 8.6 M | 7.8 M | −79% |
| Token transfer, `check_circuit_token.001` | 18.9 M | 15.2 M | 5.2 M | 4.6 M | −76% |
| `msm_scalar_modulus.002` (Grumpkin) | 20.3 M | 5.6 M | 2.1 M | 2.0 M | −90% |
| `contract_class_limits.001` (21 bytecodes of 52 KB) | 30.2 M | 29.5 M | 8.3 M | 7.1 M | −76% |
| Simulation cycles per instruction (median of the 25 inputs with ≥ 1,000 instructions) | 2,344 | 1,819 | 674 | 655 | −72% |
| Largest small transaction (< 300 instructions) | 9.0 M | 9.0 M | 1.9 M | 1.1 M | −87% |

"Start" is the simulator with its output already replaced by an 88-byte summary (section 2). With the full output every input costs more (section 2). Every change kept the native simulator equal to the C++ simulator on the corpus, and every SP1 run committed the same summary as the native guest. After the advice step, after the `Fr` change, after the encoding change, at `aaa13feb16` and at the last commit (`ab8098816e`), the corpus was also run committing the full output, and all 64 outputs were equal to the native ones byte for byte.

What each round changed:

- **Round 1** halved the interpreter's per-instruction cost and removed field inversions from the proof. Poseidon2-bound transactions did not move.
- **Round 2, field multiplication** (−47% on the corpus) made Poseidon2-bound transactions 3 to 4 times cheaper and removed the Montgomery conversions.
- **Round 2, encoding** (−23%) cut input decoding from about 12 to about 2.7 cycles per input byte. That dominated small transactions and the bytecode-heavy `contract_class_limits` inputs.
- **Round 2, `step`** (−7.5% and −12.9%) brought interpreter-bound transactions down a further 30%. Most of it came from avoiding copies that LLVM's code generation introduced.
- **Hints outside the proof** (section 4.4, −14% together): the guest no longer decodes, indexes or searches the hints. Its DBs replay answers recorded by a native run, from an input in 64-bit words that the program uses where it is. Input decoding is down to 0.8 M cycles for the corpus, and `SSTORE` hashes its leaf slot once.

## 2. Measurement

- **The output is left out.** The guest used to commit its whole output (about 157 KB) at a fixed cost of 12 M cycles of encoding and SHA-256. It now commits an 88-byte summary by default (`avm_sim_guest::summarize_output`): the revert code, the gas used, the side-effect counts and a fingerprint of the end state and side effects. The host computes the same summary natively and compares it byte for byte. `sp1.sh --full-output` keeps the old behaviour. With the full output, the corpus is 1,361.9 M cycles after round 1, 876.2 M after round 2's encoding change, 814.0 M at `aaa13feb16` and 791.8 M at `ab8098816e`.
- **Cycles and gas.**
  - `scripts/sp1.sh corpus` runs the 64 inputs after every step, pinned to 4 CPUs.
  - "Gas" is SP1's own estimate of proving cost (trace area and complexity per chip). It matters for the precompile, whose calls add rows to their own chip.
- **Profiles.** SP1's profiler (`TRACE_FILE`, a sample every 2 to 50 cycles) on reference inputs. Function shares count inlined code in its caller.
- **Native timing.** An in-process timer: decode and simulate run 40 to 60 times per input and the minimum is kept. Timing through process launches varied by 30% on this shared host.

## 3. Round 1: decode once, flat memory, advice

| Step | Corpus cycles | Bulk | Token | Gadgets | `check_circuit1.002` | `msm_scalar_modulus.002` |
|---|---|---|---|---|---|---|
| Baseline (summary output) | 749.5 M | 125.3 M | 18.9 M | 32.3 M | 36.1 M | 20.3 M |
| 1. Decode once | 701.9 M (−6.4%) | 109.0 M | 17.3 M | 25.1 M | 36.2 M | 19.6 M |
| 2. Flat memory | 627.4 M (−10.6%) | 83.1 M | 15.0 M | 15.7 M | 35.9 M | 18.7 M |
| 3. Advice for inverses | 588.6 M (−6.2%) | 52.9 M | 15.2 M | 16.1 M | 36.0 M | 5.6 M |

**Decode each instruction once (`9d387bc4d6`).** `step` decoded the instruction from bytes on every execution: 12.5% of the bulk input.
- **Cache.** Each bytecode now keeps its decoded instructions, with the opcode spec and the addressing gas, decoded the first time a program counter runs. The AVM can jump to any byte offset, and an undecodable instruction must fail only when executed.
- **Index.** It maps program counters to cached instructions in pages of 256 slots, allocated when code in the page first runs.
- **Effect.** Corpus −6.4%: bulk −13%, gadgets −22%. Inputs that execute each instruction about once got up to 6% slower.

**Flat memory (`88b6dec6f7`).** Memory was a `BTreeMap<u32, TaggedValue>`, about 150 to 200 cycles per access.
- **Change.** Addresses below 2^20 now live in pages of 256 cells, allocated on the first write. Higher addresses, which no corpus input uses, stay in a map. Compiled contracts keep a stack below address 200 and a heap from 32,768.
- **Effect.** Corpus −10.6%: bulk −24%, gadgets −37%.

**Advice for field inverses (`a8280ba42c`).** A BN254 field inversion was 35% of the bulk input, through Grumpkin point addition (`ECADD`, arkworks' projective path) and `FDIV`.
- **Change.** An inverse is now computed outside the proof and checked inside it with one multiplication (section 5). Grumpkin addition uses affine formulas with one advised inverse.
- **Effect.** Corpus −6.2%: bulk −36%, `msm_scalar_modulus.002` −70%. Inputs that never invert got up to 2.7% slower, from LLVM's code generation for `step`. Round 2's `step` work more than recovered that.

## 4. Round 2: field multiplication, input encoding, `step`

| Step | Corpus cycles | Decode | Gas | Bulk | Token | Gadgets | `cc1.002` | MSM | `cc1.005` | `ccl.001` |
|---|---|---|---|---|---|---|---|---|---|---|
| After round 1 | 588.6 M | 154.8 M | 561.2 M | 52.86 | 15.17 | 16.12 | 35.98 | 5.59 | 18.72 | 29.47 |
| 4. `Fr` as an integer, `UINT256_MUL` | 312.7 M (−47%) | 92.6 M | 312.8 M | 41.42 | 6.91 | 14.36 | 10.16 | 3.80 | 16.27 | 23.50 |
| 5. Fixed-width encoding | 240.0 M (−23%) | 20.2 M | 255.3 M | 40.11 | 6.33 | 13.64 | 8.78 | 3.12 | 15.58 | 10.60 |
| 6. `step`: borrow, equality, loop | 222.1 M (−7.5%) | 20.2 M | 241.2 M | 34.28 | 5.82 | 11.66 | 8.71 | 2.50 | 13.51 | 10.14 |
| 7–8. `step`: memory cells, inlining | 193.4 M (−12.9%) | 20.2 M | 217.3 M | 27.48 | 5.18 | 9.45 | 8.57 | 2.13 | 10.74 | 8.34 |

Input columns are millions of cycles. `cc1` is `check_circuit1`, `ccl` is `contract_class_limits`.

Simulation cycles per AVM instruction:

| | After round 1 | 4 | 5 | 6 | 7–8 |
|---|---|---|---|---|---|
| Bulk | 749 | 601 | 601 | 512 | 409 |
| Gadgets | 549 | 503 | 503 | 429 | 346 |
| `check_circuit1.005` | 617 | 542 | 542 | 470 | 372 |
| Token | 1,818 | 835 | 835 | 763 | 673 |

### 4.1 `Fr` as a plain integer, multiplied with `UINT256_MUL` (`37d241c4cf`)

**Which precompiles fit.** Measured in SP1 with a temporary benchmark in the guest:

| Precompile | Usable for the BN254 scalar field? |
|---|---|
| `UINT256_MUL` (`x * y mod m`, any 256-bit modulus) | Yes: multiplication and squaring, so also the check of an advised inverse |
| `BN254_FP_*`, BN254 curve operations | No: they work modulo the base field (…208583), not the scalar field (…495617) |
| `POSEIDON2` | No: SP1's own Poseidon2 over its internal field |
| `UINT256_ADD_CARRY`, `UINT256_MUL_CARRY` | No: plain integer arithmetic; one call costs more than a software modular addition |

| Operation | Cycles | Gas |
|---|---|---|
| Software Montgomery multiplication / squaring | 269 / 239 | 252 / 231 |
| Addition / subtraction | 23 / 30 | 20 / 24 |
| Conversion into / out of Montgomery form | 312 / 113 | 283 / 116 |
| `UINT256_MUL` call, operand copies included | 38 | 38 |
| One Poseidon2 permutation (488 multiplications or squarings, 83% of its cycles) | 152,516 | 140,494 |

The precompile's constraints include an output range check, so a product is always below the modulus.

**Change.**
- **`Fr` holds its canonical integer**, four little-endian 64-bit limbs, instead of arkworks' Montgomery form. Converting to and from bytes, integers and map keys costs nothing. Addition and subtraction still run through arkworks, which gives the same integers in either form.
- **Two versions of multiplication.**
  - With the new `sp1` feature (on `avm-sim-crypto`, forwarded by core and guest) and `target_os = "zkvm"`, multiplication is one `UINT256_MUL` call.
  - Elsewhere it is two arkworks Montgomery multiplications: `a·b/R`, then `·R²/R`.
  - The SP1 program enables the feature.
- **The `unsafe` code.** The syscall needs `unsafe`, which the workspace forbids. `avm-sim-crypto` alone denies it instead, and its small `sp1` module allows it. The module declares the syscall itself, so the crate takes no SP1 dependency.
- **Poseidon2** computes in arkworks' Montgomery form in software builds, converting at either end of a permutation. With the precompile it computes on `Fr` directly. The two element types are chosen by a `cfg`.

**Why a plain integer also in the generic version.**
- **Natively,** decoding got 20 to 30% faster and simulation stayed within a few percent. Without Poseidon2's Montgomery form, `check_circuit1.002` was about 50% slower.
- **In SP1 without the feature** (the generic build, as on a zkVM without the precompile), the corpus is 523.4 M cycles, −11% against round 1, mostly from decoding. The exception is `msm_scalar_modulus.002`, +17%, where Grumpkin's multiplications cost two Montgomery multiplications each.

**Effect.**
- **Corpus:** −47% cycles and −44% gas, decoding −40%.
- **Poseidon2-bound inputs:** `check_circuit1.002` −72%, token transfer −54%.
- **Others:** bulk −22%.

### 4.2 A fixed-width input encoding (`2281b68d94`)

**Problem.** Decoding was 92.6 M of the corpus's 312.7 M cycles, about 12 cycles per input byte on every input.
- **Field elements.** Postcard read each one as 32 separate bytes: about 340 cycles per element.
- **Bytecode.** It was read one byte at a time; the two `contract_class_limits` inputs spent 14 M of their 23 M cycles decoding.

**Change.** `avm_sim_guest::codec`, a small serde format, replaces postcard:
- values in order, integers fixed-width little-endian;
- sequences and strings behind a `u32` length, an `Option` as a 0/1 byte, an enum variant as a `u32` index;
- a field element as its four limbs, so decoding one is a copy and a comparison with the modulus;
- contract bytecode as one byte string, copied in one piece.

The 56 serde-derived types are unchanged. `FORMAT_VERSION` became 2 and postcard is no longer a dependency.

**Effect.**
- **Decoding:** 92.6 M → 20.2 M cycles (−78%), about 2.7 cycles per byte. Corpus −23% cycles, −18% gas.
- **Size and native speed:** inputs grow by 1 to 2%. Natively, decoding is 2.5 to 6 times faster.
- **What remains** is mostly field elements, at about 110 cycles each. SP1's RISC-V has no unaligned word loads, so their 32 bytes are read one at a time. An 8-byte-aligned layout would save about 7 M cycles (3%), but needs an unsafe cast or a new dependency; it came later, with the word encoding of section 4.4.

### 4.3 `step` (`1de736215d`, `90868236d6`, `8ecc543dbb`)

Iterations, each measured on bulk, gadgets, `check_circuit1.005` and the token transfer:

| Iteration | Effect | Kept |
|---|---|---|
| A. The instruction cache returns a reference, and stores each instruction's size: no 104-byte copy and no `WireOpCode::size` per step | −10 to −13% | yes |
| B. `Fr` equality compares limbs; the derived array comparison called `memcmp` | bulk −3%, MSM −20% | yes |
| C. The current call runs in an inner loop until it calls or halts, instead of splitting the frame stack per instruction | −2% | yes |
| D. Memory pages hold the tags and the values (as field elements) in two arrays: 33 bytes a cell instead of 48 | −2 to −5% | yes |
| E. `TaggedValue` as a struct (tag + field element) instead of an enum | +1.5 to +2.5% | no |
| F. `Memory::get` and `set` inlined for a written page; sparse map and page allocation out of line | −3 to −4% | yes |
| G. `#[inline]` hints on the ALU functions | none | no |
| H. `TaggedValue::tag`, `to_fr` and `from_tag_truncating` always inlined | −13 to −15% | yes |
| I. E again, on top of H | bulk +17% against H | no |
| J. Split the `match`: rare opcodes in a separate function | −0.6 to −1.2% | no (under the 10% bar) |

**The copies (H).** `memcpy` was 11% of interpreter-bound transactions, and 14 of its call sites in `step` copied 46 bytes. These were moves of ALU results:
- `to_fr` was an out-of-line call, so the inlined `Memory::set` had to pass each result by reference.
- To do that, LLVM moved the result into a fresh `TaggedValue`, splitting it into single bytes and a 46-byte `memcpy`.

Inlining `to_fr` removed the moves: `memcpy` fell to 2%.

**Not done.** A fast path for direct addressing: 77% of executed instructions use relative or indirect operands.

**Effect.** Corpus 240.0 M → 193.4 M (−19%), gas −15%. Simulation cycles per instruction fell by about 30% on interpreter-bound inputs (bulk 601 → 409, gadgets 503 → 346). Natively, simulation is about as fast as before or faster.

### 4.4 Hints outside the proof (`aaa13feb16`, `0bad4ab0c6`, `ab8098816e`)

**The idea.** Everything in `ExecutionHints` is untrusted, and is to be bound by checks, not by how the guest reads it:
- tree data by Merkle path checks against the roots;
- bytecode by hashing it against the class's commitment in the public inputs;
- contract classes and instances by their derivations.

A wrong hint can only make one of those checks fail, and then no proof exists. So nothing the guest does to find an answer in the hints needs proving: not parsing them from the input, not building indexes over them, not looking queries up, not keeping the DBs' state. From the proven program's point of view, a DB query should just put its answer in memory, and asking for a contract's bytecode should write it to memory once.

**Why not SP1's unconstrained mode.** SP1 6.10 has no unconstrained module, only `unconstrained!` blocks, and a block cannot hold a DB:
- **Its memory writes are lost.** On entry, the executor puts a copy-on-write layer over memory, and on exit it throws the layer away. The writes are gone from the execution, not just from the proof: the program continues from the memory it had on entry. A DB built inside one block is gone by the next query. Only bytes written to the hint stream leave a block.
- **Its syscalls are limited.** Inside a block every syscall except `write` panics: it cannot read the input or use `UINT256_MUL`.
- **Host hooks are not proven.** Custom hooks can answer the guest from the host in `execute`, but the 6.10 prover's executor only knows its built-in hooks.

So the code that answers from the hints runs on the host, where state persists, before the proof.

**Replayed answers (`0bad4ab0c6`).**
- **Recording.** `GuestInput::from_proving_inputs` simulates the transaction natively against the hinted DBs, wrapped in recorders, and records every answer in the order the simulation asks (`avm_sim_guest::db_answers::record`). This takes milliseconds.
- **The guest input** is the transaction, the global variables, the protocol contracts and two answer lists, one per DB. The hints, their indexes and the hinted DBs are no longer in the guest. Each contract's bytecode is in the answers once. The transaction's contract deployment data is left out, since only the contract DB reads it.
- **Replaying.** The guest's DBs (`Replay`) return the next answer for each query. The simulation is deterministic, so the guest asks the same queries in the same order. The guest fails with `GuestError::DbAnswers` if an answer does not decode as the answer to its query, if the answers run out, or if some are left over.
- **The interpreter is unchanged.** `avm-sim-core` and the `avm-sim` CLI still simulate against the hinted DBs directly. Recording and replay live in `avm-sim-guest`.
- **`EncodedFields` is gone.** It was the first attempt at this point (`de08e8076c`: keep unread hint field lists encoded until read). Sibling paths and log fields are `Vec<Fr>` again.
- **`SSTORE` hashes once (`aaa13feb16`).** Profiling hint-heavy inputs showed `SSTORE` computing its public-data leaf slot, a Poseidon2 hash, twice: once to know whether the slot was written before, which alone was 24% of `check_circuit1.001`, and again to write it. New leaf-slot forms of the world-state calls hash it once.

**Answers in words (`ab8098816e`).**
- **Replaying alone did not lower the total.** Input decoding fell by 5.0 M cycles, but decoding the answers cost 5.8 M. An indexed-tree insertion answers with the low leaf and the new leaf, each with its sibling path: 89 field elements. With the byte-oriented encoding, each element cost about 110 cycles, because SP1's RISC-V has no unaligned loads and a 64-bit value at an arbitrary byte offset takes eight byte loads. `check_circuit2.004`, with 64 nullifier insertions, gained 0.69 M cycles.
- **The encoding is now in 64-bit words.**
  - Every integer, length, `Option` tag and variant index takes one word.
  - A field element takes its four limbs.
  - Byte strings are packed eight bytes to a word.
- **The words are used where they are.** SP1's `read_vec` puts the input at an address aligned for words, so the program views it as `&[u64]` (one checked cast in the SP1 program). The answer lists are borrowed, not copied, and each answer is decoded when its query asks for it. A field element now decodes in four loads and the modulus check, about 1.2 k cycles per insertion answer.

**Effect.**

| | Corpus cycles | Decode | Simulation | Gas | Input size |
|---|---|---|---|---|---|
| End of round 2 | 193.4 M | 20.2 M | 170.8 M | 217.3 M | 7.5 MB |
| `EncodedFields` (since replaced) | 183.8 M (−5.0%) | 10.6 M | 170.8 M | 207.8 M | 7.5 MB |
| One leaf-slot hash | 177.8 M (−3.3%) | 10.6 M | 164.8 M | 202.3 M | 7.5 MB |
| Replayed answers, byte encoding | 178.1 M (+0.2%) | 5.6 M | 170.6 M | 199.9 M | 6.1 MB |
| Replayed answers, word encoding (now) | 166.8 M (−6.3%) | 0.8 M | 164.1 M | 180.5 M | 6.1 MB |

- **Every input is cheaper** than at `aaa13feb16`:
  - small transactions by 10 to 31%;
  - `contract_class_limits.001` −13% (8.2 → 7.1 M);
  - the token transfer 4.73 → 4.59 M;
  - `e2e_fees_failures.002` 1.18 → 1.05 M.
- **Gas fell more than cycles** (−9.7% against −6.3% for the words). A byte load is a memory access just as a word load is, and SP1's gas counts memory accesses.
- **Verification.** The native parity tests pass, as do the replay-against-hinted-DB comparison on all 64 inputs, the wasm32 run, the RISC-V builds and clippy. The full-output SP1 corpus run gave 64 outputs equal to the native guest's byte for byte.

## 5. The advice mechanism

**The simulator side.** It lives in `avm-sim-crypto` (`advice.rs`), with no zkVM dependency:
- **`trait Advisor`.** `advise(&self, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8]))` produces the encoding of an advised value. The advisor may run `compute` anywhere, or get the bytes some other way.
- **`trait Advice`.** A value with a fixed-size encoding whose decoding rejects invalid bytes. `Fr` encodes as its canonical limbs and rejects integers not below the modulus.
- **`advise(advisor, compute, check)` and the `advice!` macro** return the value once the check accepts it. Otherwise they panic, so in a zkVM no valid proof of that execution exists.

```rust
pub fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Fr> {
    if self.is_zero() {
        return None;
    }
    let x = *self;
    Some(advice!(advisor, compute: x.inverse().unwrap_or(Fr::ZERO),
                 check: |inverse| *inverse * x == Fr::ONE))
}
```

**How the advisor reaches the interpreter.** It is passed down from the program as a trait object: `simulate_with_advisor` → `simulate_fast_with_hinted_dbs_and_advisor` → `Machine`. Natively it computes in place (`InPlace`). It is called advice because "hints" already names the world-state answers the simulator reads.

**The SP1 advisor** (`sp1/program/src/main.rs`, about 15 lines):
1. It enters SP1's unconstrained mode, which SP1 executes without proving and whose memory writes it undoes.
2. It runs the computation and writes the result to the hint stream.
3. The proven execution reads the result back with `read_vec`, into memory never written before, as SP1's hint reads require.

**Other zkVMs.** Without an unconstrained mode, a native run can record the advised values and the zkVM run replay them, as the DB answers already are (section 4.4); the check makes replayed values safe.

## 6. Where the cycles go now

`proven_gadgets.002` (interpreter-bound, 9.5 M cycles at the end of round 2), shares from SP1's profiler:

| Function | Share |
|---|---|
| `step`, with memory accesses inlined | 85% |
| The call loop (`execute_call`) | 5% |
| `memcpy` / `memset` | 2.0% / 1.4% |
| `TaggedValue::try_add` | 1.2% |
| Poseidon2 | 1.1% |
| Decoding field elements | 0.9% |

Corpus-wide now:
- **Simulation** is 164.1 M of 166.8 M cycles. It includes decoding the replayed DB answers, which costs most where indexed-tree insertions are many: about 1.2 k cycles each, for two sibling paths the simulation does not read yet.
- **Input decoding** is 0.8 M.
- **Poseidon2** is still most of `check_circuit1.002` (196 permutations in 8.6 M cycles). With the precompile, a permutation's remaining cost is mostly additions and data movement; the per-operation costs of section 4.1 put it at about 45 k cycles.

## 7. Proving

Core proofs on CPU with `scripts/sp1.sh prove --cpus 32 --max-memory-gb 50`: 32 CPUs, shards of at most 48 × 2^21 trace elements, SP1's 4 core workers. The three inputs are proven one after the other, each in its own process. Every proof verified, with public values equal to the native guest's summary.

**What the times include.** Each process runs these steps, which the host tool times separately:
1. **Prover creation**: creating SP1's CPU prover (`ProverClient::from_env`). Measured at 19.9 s (`201bf46038`). It is the same for every input and every round.
2. **Setup**: the proving and verifying keys, 1.4 to 2.4 s.
3. **Prove**: `client.prove(...).run()`, the proof itself. This is the column to compare across rounds.
4. **Verify**: under 1.1 s.

"Other" is the wall time minus setup, prove and verify. It is mostly prover creation, plus the native guest run, which also records the DB answers now, and the input encoding. Runs before `201bf46038` did not print prover creation, so it is only known as part of "Other" for them. "CPU time" is user plus system time of the whole process, so it includes about 20 s × 32 CPUs at most of prover creation.

| Input | Round | Cycles | Shards | Other | Setup | Prove | Verify | Wall | CPU time | Peak memory | Core proof |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `msm_scalar_modulus.002` | start | 20.3 M | 11 | 26.8 s | 1.8 s | 204.3 s | 0.70 s | 233.6 s | 4,965 s | 48.0 GB | 16.0 MB |
| | round 1 | 5.6 M | 4 | 21.9 s | 1.5 s | 59.8 s | 0.23 s | 83.4 s | 1,861 s | 31.4 GB | 5.8 MB |
| | round 2 | 2.1 M | 4 | 26.1 s | 1.9 s | 64.0 s | 0.23 s | 92.2 s | 1,635 s | 23.6 GB | 5.7 MB |
| | now | 2.0 M | 4 | 22.3 s | 1.4 s | 49.4 s | 0.22 s | 73.3 s | 1,535 s | 21.3 GB | 5.7 MB |
| Token transfer | start | 18.9 M | 10 | 27.9 s | 2.4 s | 225.6 s | 0.83 s | 256.7 s | 4,834 s | 44.2 GB | 14.6 MB |
| | round 1 | 15.2 M | 9 | 23.3 s | 1.5 s | 144.1 s | 0.55 s | 169.5 s | 4,000 s | 41.2 GB | 13.1 MB |
| | round 2 | 5.2 M | 8 | 25.7 s | 2.1 s | 137.4 s | 0.73 s | 166.0 s | 3,473 s | 31.1 GB | 11.5 MB |
| | now | 4.6 M | 7 | 22.1 s | 1.4 s | 95.9 s | 0.39 s | 119.8 s | 2,855 s | 34.2 GB | 10.0 MB |
| `proven_gadgets.002` | start | 32.3 M | 15 | 28.7 s | 1.7 s | 284.0 s | 1.09 s | 315.4 s | 6,907 s | 47.4 GB | 21.9 MB |
| | round 1 | 16.1 M | 9 | 23.6 s | 1.6 s | 167.4 s | 0.58 s | 193.2 s | 4,043 s | 43.4 GB | 13.1 MB |
| | round 2 | 9.5 M | 7 | 25.9 s | 1.5 s | 107.0 s | 0.40 s | 134.8 s | 2,943 s | 43.4 GB | 10.1 MB |
| | now | 9.3 M | 7 | 22.2 s | 1.4 s | 98.7 s | 0.41 s | 122.7 s | 2,753 s | 43.2 GB | 10.1 MB |

"Round 2" is `8ecc543dbb` and "now" is `ab8098816e`. A second MSM proof at `201bf46038`, with prover creation printed, gave 19.9 s creation, 1.4 s setup, 49.3 s proving and 0.22 s verification in 71.9 s.

**Load.** The host is shared. 1-minute load averages were 67 to 164 on 188 CPUs in rounds 0 and 1, 88 to 150 in round 2, and 58 to 64 for "now". Times are upper bounds, and part of the last step's gain in proving time may come from the lower load.

**Advice and DB answers survive proving.** SP1's prover replays the hint stream that the unconstrained executions wrote, so the MSM proofs cover 3,007 instructions with advised inverses. The DB answers are ordinary input.

**Why shards do not follow cycles.** SP1 does not cut shards by cycles:
- **The threshold.** It ends a shard when the shard's trace area, rows times columns summed over all tables, reaches `ELEMENT_THRESHOLD`, or when one table reaches `HEIGHT_THRESHOLD` rows. `sp1.sh prove` sets the area threshold to 48 × 2^21 elements, calibrated at the start, when a cycle cost about 48 elements.
- **What a cycle costs.** The area of a cycle varies, per SP1's table costs (`rv64im_costs.json` in `sp1-core-executor`):
  - **An instruction** adds a row to its own table: 30 to 80 elements, about 40 on average for this guest.
  - **A memory word** (8 bytes) costs 502 more elements the first time a shard touches it: a `MemoryLocal` row of 20 and two `Global` rows of 241, which carry memory between shards. A word that a precompile touched costs that again the next time ordinary code touches it.
  - **A `UINT256_MUL` call** costs about 620 elements for its own rows. On top of that, its 12 operand words are touched again on every call, about 6 k elements.

The rounds removed instructions, but not memory words in proportion. Estimates for the token transfer now: instruction rows come from SP1's opcode counts times the table costs, and memory is what is left of the 7 shards' capacity.
- **Instruction rows:** about 185 M elements (4.59 M cycles × 40).
- **Precompile rows:** about 15 M.
- **Memory:** the 7 shards hold 604 to 705 M, which leaves about 400 to 500 M, two thirds of the area:
  - about 150 M from touching the multiplication operands again (24 k calls × 12 words);
  - the rest from each shard's working set, about 60 to 100 k distinct words per shard of 0.66 M cycles.

At the start, memory was about a fifth of the token transfer's area (18.9 M cycles × 40 = 756 M of instruction rows in 10 shards). A single multiplication shows the shift: in software it was about 230 instructions and 9 k elements; with the precompile it is 38 cycles but still about 7 k elements. The same estimate gives memory about three quarters of the MSM's area and 40% of the gadgets'.

**The precompile, isolated.** The same commit (`e812e876ce`) proven with and without the `sp1` feature, that is with field multiplication in software or through `UINT256_MUL`:

| Input | Multiplication | Cycles | Shards | Prove | CPU time | Peak memory |
|---|---|---|---|---|---|---|
| Token transfer | software | 10.69 M | 7 | 111.5 s | 3,061 s | 42.1 GB |
| | `UINT256_MUL` | 4.59 M | 7 | 95.9 s | 2,855 s | 34.2 GB |
| `msm_scalar_modulus.002` | software | 4.77 M | 4 | 63.2 s | 1,820 s | 25.4 GB |
| | `UINT256_MUL` | 2.01 M | 4 | 49.4 s | 1,535 s | 21.3 GB |

- **Cycles and shards.** The precompile cuts cycles by 2.3 times but leaves the shard count unchanged.
- **Time and memory.** It saves 14 to 22% of proving time, 7 to 16% of CPU time, and 16 to 19% of peak memory.
- **Load.** The software runs saw 1-minute load averages of 69 to 84, against 58 to 64, so part of the time saved may be load.
- **Why so little.** Both builds fill the same number of shards, and so produce about the same trace area: the multiplications' area moved from CPU-table rows into the precompile's rows and the memory words around each call.

**Proving time follows the shard count.** The token transfer and `proven_gadgets.002` both have 7 shards and prove in 96 and 99 s, though the gadgets run twice the cycles and SP1's gas estimate for them is nearly twice the token's. SP1's gas weighs constraint complexity as well as area, and so underweights memory. For proving, the measure to reduce is trace area: shards cut at a fixed area cost about the same each, so changing the threshold changes how many shards there are, not the total work.

## 8. What is left

1. **The checks the hints still lack** (section 4.4). The guest proves the simulation from its replayed answers but checks none of them: no Merkle paths, no bytecode hashing, no derivations. Adding them means checking the answers in the guest, which already hold the sibling paths. A world-state DB whose storage stays outside the proof, checked against the trees at the end, can take the place of the replay of tree answers.
2. **Memory area.** Memory is now most of the trace area, and so of the proving time, for precompile-heavy transactions (section 7). The levers are fewer distinct words touched per shard and fewer words touched again around precompile calls. For example, keeping the modulus in a buffer that ordinary code never writes would save 4 of the 12 words a `UINT256_MUL` call touches again, about 2 k elements a call, roughly half a shard for the token transfer. SP1 does not report area per table, so measuring this needs either an instrumented executor or proofs.
3. **The output.** Its compact encoding is still to do (plan section 13 of `SP1_PLAN.md`).
4. **Small-transaction fixed costs.** Page allocations: smaller first pages, or one page shared by the stack and the start of the heap.
5. **The remaining `step` cost.** About 350 to 410 cycles per instruction of `step` with its memory accesses. Candidates are precomputed addressing masks and gas per cached instruction. Each is likely worth a few percent.

## 9. Commits

All on `fc/avm-sim-rs`, local, not pushed:

| Commit | Change |
|---|---|
| `bd31a3dbd0` | The SP1 guest commits a summary of its output by default (`--full-output` keeps the old behaviour); `sp1.sh prove` defaults to a 50 GB limit |
| `9d387bc4d6` | Decode each instruction once per bytecode |
| `88b6dec6f7` | Memory in pages of 256 cells instead of a map |
| `a8280ba42c` | Field inverses as checked advice; affine Grumpkin addition |
| `37d241c4cf` | `Fr` holds its canonical integer; SP1 multiplies with `UINT256_MUL` (`sp1` feature) |
| `2281b68d94` | Fixed-width guest encoding instead of postcard |
| `1de736215d` | `step` borrows its cached instruction; limb-wise `Fr` equality; inner call loop |
| `90868236d6` | Memory pages hold tags and field values in separate arrays |
| `8ecc543dbb` | Memory fast path and `TaggedValue` accessors inlined into the interpreter |
| `de08e8076c` | Unread hint field lists (paths, private deployment logs) kept encoded until read (replaced by `0bad4ab0c6`) |
| `aaa13feb16` | `SSTORE` hashes its leaf slot once |
| `0bad4ab0c6` | The guest replays DB answers recorded by a native run against the hinted DBs; `EncodedFields` removed |
| `ab8098816e` | The guest input in 64-bit words, used where SP1 reads it; DB answers borrowed and decoded when asked |
| `201bf46038` | `sp1.sh prove` prints how long creating SP1's prover takes |
| `e812e876ce` | Docs: SP1's shard size depends on the memory a transaction touches, not only on cycles |
