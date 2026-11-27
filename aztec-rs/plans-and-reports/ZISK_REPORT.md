# AVM Rust simulator in ZisK, compared with SP1

This report covers the ZisK prototype of the AVM simulator's guest (`avm-simulator-rs/zisk`, ZisK 1.4.0-alpha) and compares it with the SP1 prototype (`avm-simulator-rs/sp1`, SP1 6.10.0): execution on the 64-input corpus, and CPU proving of four inputs.

The two prototypes run the same guest code. Each VM gets the same help, through its own mechanism:
- **The same precompile**, 256-bit modular multiplication.
- **The same advice**, field inverses computed outside the proof and checked inside it.
- **The same DB answers**, recorded on the host and read from the input.

Everything was measured on the shared dev host: an AMD EPYC 7R13 with AVX2, no AVX-512 and no GPU. Every proof ran on the same 32 CPUs (`0-15,96-111`) under a 50 GB memory limit, one proof at a time.

## Contents

1. [Summary](#1-summary)
2. [What is shared and what is not](#2-what-is-shared-and-what-is-not)
3. [Execution](#3-execution)
4. [Proving](#4-proving)
5. [Where ZisK's proving time goes](#5-where-zisks-proving-time-goes)
6. [Lowering ZisK's fixed cost](#6-lowering-zisks-fixed-cost)
7. [Resource limits](#7-resource-limits)
8. [What is left](#8-what-is-left)
9. [Commits](#9-commits)

## 1. Summary

| | SP1 6.10.0 | ZisK 1.4.0-alpha |
|---|---|---|
| Corpus execution, 64 inputs | 166.8 M cycles, 13.3 s | 130.7 M steps (171.6 M without DMA), 3.5 s (4.5 s) |
| Start-up of a proving process | 21 s | 15 to 26 s |
| Proving, minimal fixture (4 instructions) | 29.7 s | 118.9 s (best options), 184.0 s (default) |
| Proving, MSM, 2 M cycles | 49.8 s | 120.3 s (best), 155.1 s (default) |
| Proving, token transfer, 4.6 M cycles | 95.3 s | 119.5 s (best) |
| Proving, gadgets, 9.3 M cycles | 112.2 s | 137.6 s (best) |
| Proving, bulk, 26.8 M cycles | 321.0 s | 212.7 s (best) |
| Peak memory | 14 to 43 GB, growing with size | 39 GB for every input |

All with 32 CPUs and a 50 GB limit, no recursion. ZisK's best options are `--no-dma --number-threads-witness 32 --minimal-memory` (section 6).

- **Execution.** ZisK's emulator is 2 to 4 times faster than SP1's executor on large inputs. Its fewer steps come from DMA, a precompile its compiler uses for memory copies. Without DMA, ZisK's steps are within 5% of SP1's cycles (section 3).
- **ZisK's proving cost is a fixed floor up to 16.8 M steps.** ZisK proves segments whose sizes its proving key fixes, 1 to 8 M rows each, padded to full size. A transaction needs one segment of each kind it uses, so every corpus input but bulk costs about the same: about 120 s of proving with the best options, plus about 16 s of start-up. Its own rows are a few percent of that: MSM fills 9% of its main segment. SP1 sizes its tables to what the program uses, so its cost grows with the program (section 5).
- **How much is setup and how much is proving.** For the minimal fixture with the best options:

  | Part | ZisK | SP1 |
  |---|---|---|
  | Start-up: process, proving key, buffers | 15.7 s | 21.7 s |
  | Commitments and proofs of padded segments, whatever the program | 115.5 s | |
  | Proving | | 29.7 s, all of it work on the program's rows, padded to a power of two per shard |
  | Verification | 2.4 s | 0.2 s |
  | Wall | 138.9 s | 52.5 s |

  Beyond that, a program adds little to ZisK until it needs another or a larger segment, and about 14 s per shard to SP1.
- **So the faster VM depends on the transaction's size.** For small transactions SP1 is 2 to 2.6 times faster. Between 5 and 10 M cycles they come within 20%. On the bulk input ZisK is 1.45 times faster in wall time and uses 31% less CPU time.
- **What lowered ZisK's floor.**
  - Proving without aggregation: the first proof of the minimal fixture took 700 s with ZisK's default recursion, and 212 s without it.
  - Building the guest without DMA: 4 fewer segments.
  - Giving every witness computation all the CPUs.
  - `--minimal-memory`.

  The last three took 22% off MSM's proving in interleaved runs (155 → 120 s).
- **What cannot be lowered at run time.** The segment sizes are compiled into ZisK's binaries and proving key. A resident prover would save only the start-up, and ZisK has none without aggregation or compiling its SDK (section 6).
- **Proofs.** Every proof of either VM verified, and its public values equalled the native guest's summary.

## 2. What is shared and what is not

**Shared.** Both programs are about 60 lines around the same crate, `avm-sim-guest`:
- **Input.** Both decode the input with `decode_input`, from the 64-bit words of the input, where the VM maps it, without a copy.
- **Simulation.** Both call `simulate_with_advisor`, with the VM's own advisor.
- **Output.** Both commit the 88-byte `summarize_output`. ZisK's public output is 64 words of 32 bits, so it cannot hold the whole output; SP1's `full-output` mode has no ZisK counterpart.
- **DB answers.** The host records them by simulating natively, and both guests' DBs replay them from the input. Reading them costs neither VM a copy.

**The precompile.** In both VMs, `Fr` multiplication is one call to the VM's 256-bit modular multiplication:
- **SP1:** `UINT256_MUL`.
- **ZisK:** `ARITH256_MOD`, computing `a·b + c mod m` with `c = 0`.

`avm-sim-crypto/build.rs` picks the one of the target. Both VMs make the same number of calls on every corpus input. All other cryptography is plain Rust in both.

**Advice.** The simulator's only advice is the BN254 field inverse:
- in `FDIV`;
- in Grumpkin point addition and doubling (`ECADD`).

Each advised value now carries a `Request` that says what it is. Each VM's advisor gets the inverse while the guest runs, outside the proof:
- **SP1:** computes it in its unconstrained mode and reads it back from the hint stream.
- **ZisK:** cannot run arbitrary code outside the proof. Its emulator answers a fixed set of "free calls" natively, one of which is a 256-bit modular inverse (`fcall_uint256_inv_mod`).

Both check each inverse with one multiplication. Inverses were not recorded upfront.

**Allocator.** Both use a heap that frees: SP1's default and ZisK's dlmalloc. ZisK's own default is a bump allocator, available as `--bump`.

**What differs, and is part of the VM:**
- **ISA.** ZisK's target adds the bit-manipulation extensions (`zba`, `zbb`, `zbkb`, `zbs`) and unaligned scalar accesses; SP1's is plain `rv64im`.
- **DMA.** ZisK's compiler (`+zisk-dma`, on by default) turns memory copies, fills and comparisons into DMA precompile operations. SP1 executes them as instructions. Section 6 measures ZisK with DMA off (`--no-dma`).

## 3. Execution

`scripts/sp1.sh corpus --no-profiling` and `scripts/zisk.sh corpus`, all 64 inputs, each checked against the native guest's summary (64/64 in both).

| | SP1 | ZisK, default (DMA) | ZisK, `--no-dma` |
|---|---|---|---|
| Corpus, cycles or steps | 166.8 M | 130.7 M | 171.6 M |
| Ratio to SP1 cycles, whole corpus | 1 | 0.78 | 1.03 |
| Ratio to SP1, median per input (range) | 1 | 0.70 (0.57 to 0.88) | 1.07 (0.95 to 1.15) |
| Field multiplication calls | 733,275 precompile calls | the same, on every input | the same |
| Execution time, whole corpus | 13.3 s | 3.5 s in the emulator (21.7 s with process start) | 4.5 s |

- **ZisK's steps are SP1's cycles, near enough, once both copy memory with instructions.** ZisK's 22% fewer steps come almost entirely from DMA: its compiler turns a copy, fill or comparison into one precompile step. Without DMA, its steps are within 5% of SP1's cycles on the whole corpus. The bit-manipulation extensions and unaligned accesses roughly balance the few places where ZisK's code is longer. ZisK's steps are not a measure of proving cost anyway (section 5).
- **ZisK's emulator is 2 to 4 times faster than SP1's executor on large inputs** (23 to 42 M steps per second against 9 to 24 M cycles per second). SP1's time includes its gas estimate, which the host tool asks for; ZisK's is the emulator's own loop. A ZisK emulator process also spends about 0.25 s converting the ELF to ZisK's ROM, which dominates small inputs: a median small transaction (under 300 instructions) takes 109 ms in SP1, 12 ms in ZisK's loop and 300 ms in the whole ZisK process.

| Input | AVM instructions | SP1 cycles | ZisK steps | ZisK steps, `--no-dma` | SP1 execution | ZisK emulation |
|---|---|---|---|---|---|---|
| `avm_bulk.001` | 65,933 | 26.76 M | 22.74 M | 26.11 M | 1,134 ms | 593 ms |
| `avm_check_circuit1.005` | 28,435 | 10.57 M | 9.11 M | 10.02 M | 469 ms | 222 ms |
| `avm_proven_gadgets.002` | 26,735 | 9.26 M | 8.14 M | 8.81 M | 577 ms | 192 ms |
| `avm_contract_class_limits.001` | 7,932 | 7.10 M | 5.03 M | 7.87 M | 444 ms | 159 ms |
| Token transfer, `check_circuit_token.001` | 7,145 | 4.59 M | 3.78 M | 4.64 M | 312 ms | 103 ms |
| `avm_msm_scalar_modulus.002` | 3,007 | 2.01 M | 1.51 M | 1.93 M | 237 ms | 60 ms |
| `minimal_tx` (fixture) | 4 | | 0.15 M | | | 5 ms |

SP1's cycles at this commit equal those of `ab8098816e` on 62 inputs. On the two that take many inverses they are 0.01 to 0.05% higher (`msm_scalar_modulus.002` 2,008,714 → 2,009,800), from the `Request` passed with each inverse.

## 4. Proving

**Modes.** Both VMs prove each part of the execution separately and verify every part, with no recursion:
- **SP1:** core mode (`scripts/sp1.sh prove`): one STARK per shard, shards of at most 48 × 2^21 trace elements.
- **ZisK:** `--no-aggregation` (`scripts/zisk.sh prove`, through `cargo-zisk-dev prove`): one STARK per segment.

Each VM's aggregated mode (SP1's compressed, ZisK's default) was left out (section 6).

**Columns.**
- **"Proving"** is each VM's own figure: SP1's `prove` call, and ZisK's "Proof Time", which also includes its verification, 2 to 5 s.
- **"Wall"** is the whole process, including start-up (SP1: 20 s of prover creation and 1.4 s of setup; ZisK: 15 to 26 s before execution starts) and each host tool's native run and input encoding (about 1 s).
- **"CPU"** is user plus system time.

ZisK "best" is `--no-dma --number-threads-witness 32 --minimal-memory` (section 6). Its runs alternated with SP1's at load averages of 89 to 147, so each "best" and SP1 pair ran under similar load.

| Input | SP1 cycles / ZisK steps (best) | ZisK, default: proving, wall | ZisK, best: proving, wall | SP1: proving, wall | ZisK best / SP1, wall | CPU: ZisK best, SP1 | Peak memory: ZisK, SP1 | Segments, shards |
|---|---|---|---|---|---|---|---|---|
| `minimal_tx` (4 instructions) | 0.28 M / 0.31 M | 184.0 s, 212.0 s | 118.9 s, 138.9 s | 29.7 s, 52.5 s | 2.6 | 3,539 s, 958 s | 39.0 GB, 13.5 GB | 12, 3 |
| `msm_scalar_modulus.002` | 2.01 M / 1.93 M | 155.1 s, 176.4 s ¹ | 120.3 s, 141.6 s ¹ | 49.8 s, 72.4 s ¹ | 2.0 | 3,424 s, 1,523 s | 39.1 GB, 22.6 GB | 12, 4 |
| Token transfer | 4.59 M / 4.64 M | 177.2 s, 206.7 s ² | 119.5 s, 139.9 s | 95.3 s, 118.6 s | 1.18 | 3,550 s, 2,833 s | 39.2 GB, 31.7 GB | 12, 7 |
| `proven_gadgets.002` | 9.26 M / 8.81 M | 168.0 s, 200.1 s ² | 137.6 s, 159.6 s | 112.2 s, 137.1 s | 1.16 | 3,947 s, 2,880 s | 39.2 GB, 34.2 GB | 12, 7 |
| `avm_bulk.001` (65,933 instructions) | 26.76 M / 26.11 M | | 212.7 s, 239.5 s | 321.0 s, 347.6 s | **0.69** | 6,084 s, 8,791 s | 39.5 GB, 43.4 GB | 13, 21 |

¹ Mean of two interleaved rounds (section 6). ² At load averages of 162 to 164, against 89 to 101 for the "best" runs, so this column overstates the options' gain on these two inputs; section 6 has the controlled comparison.

Every proof verified, and every public value equalled the native guest's summary.

**Reading the table.**
- **ZisK's cost is a floor up to a full set of segments.** The best configuration took 119 to 120 s for the minimal fixture, MSM and the token transfer, from 0.3 M to 4.6 M steps. Gadgets took 18 s more, because its unaligned accesses needed the large memory-alignment segment (2^23 rows).
- **SP1's cost grows with the program:** from 30 s of proving for the minimal fixture (3 shards) to 321 s for bulk (21 shards), about 14 s per shard.
- **So which is faster depends on size.** For small transactions SP1 is 2 to 2.6 times faster in wall time. Around 5 to 10 M cycles they come within 20%. On the bulk input ZisK is 1.45 times faster: its second main segment, 56% full, added about 55 s, while SP1 needed 14 more shards.
- **Memory.** ZisK's peak is 39 GB for every input, since its buffers are sized for its largest segment. SP1's grows with the shards in flight, from 14 to 43 GB.
- **CPU time** follows the same pattern as wall time: ZisK at 3.5 to 6.1 thousand CPU-seconds, SP1 at 1.0 to 8.8.

## 5. Where ZisK's proving time goes

**ZisK proves fixed-size segments.** Its proving key fixes how many rows each kind of segment has, and the sizes are compiled into ZisK's binaries (`pil/zisk.pil`, `pil/src/pil_helpers/traces.rs`). For example, a main segment holds 16.8 M steps (2^22 rows of 4) in 245 columns. A program uses one segment of each kind it needs, padded to its full size whatever it fills. SP1 instead sizes each shard's tables to the rows used, rounded up to a power of two.

So ZisK's proving time follows the number of segments, not the steps:
- Every input from the minimal fixture (0.15 M steps) to `proven_gadgets.002` (8.1 M) used 16 segments, one of each kind it needs. Gadgets needed the large memory-alignment segment (2^23 rows) in place of the normal one.
- Their proving times were the same within the noise of the host's load (section 4).

The breakdown below is MSM with 32 witness threads and the default (DMA) build, from ZisK's debug log (`-v`). "Commit" is the first-stage commitment, "proof" the rest of the segment's STARK. Fill is the share of rows the program used, where ZisK logs it.

| Segment | Rows | Columns | Fill | Commit | Proof |
|---|---|---|---|---|---|
| Main | 2^22 (× 4 steps) | 245 | 9.0% | 7.0 s | 43.8 s |
| Mem | 2^22 | 87 | | 3.2 s | 9.9 s |
| Binary | 2^22 | 60 | 8.7% | 2.5 s | 7.5 s |
| BinaryExtension | 2^22 | 58 | 0.9% | 2.2 s | 6.5 s |
| DmaPrePost | 2^21 | 104 | 0.15% | 1.8 s | 5.8 s |
| Rom | 2^22 | 16 | fixed | 1.6 s | 5.2 s |
| VirtualTableZisk1 | 2^21 | 65 | fixed | 0.6 s | 5.1 s |
| Arith | 2^21 | 97 | 0.15% | 2.1 s | 4.8 s |
| VirtualTableZisk0 | 2^21 | 39 | fixed | 0.4 s | 4.0 s |
| Dma64AlignedMem | 2^21 | 50 | 1.9% | 0.6 s | 3.7 s |
| InputData | 2^22 | 29 | | 1.0 s | 3.6 s |
| MemAlign | 2^21 | 50 | 6.6% | 0.9 s | 3.4 s |
| DmaUnaligned | 2^21 | 42 | 0.45% | 0.8 s | 3.4 s |
| Dma | 2^21 | 63 | 0.15% | 0.9 s | 3.4 s |
| Arith256X (the precompile) | 2^20 | 54 | 9.3% | 0.5 s | 3.1 s |
| RomData | 2^22 | 22 | | 0.6 s | 2.9 s |
| **Total** | | | | **26.7 s** | **116.2 s** |

- **The program's own share is small.** Every segment whose fill ZisK logs is at most 9.3% full. Weighting each segment's time by its fill gives about 6 s of the 143 s for the rows MSM actually uses. The memory segments (Mem, InputData, RomData) are not counted there, for lack of a fill figure.
- **The rest is padding and fixed tables.** The ROM and the two virtual tables (lookup tables) are the same for every program.
- **The four DMA segments** cost 20.4 s (14%) while 0.15 to 2% full. They exist only because ZisK's compiler turns memory copies into DMA operations; section 6 removes them.

**ZisK's floor, with the best options.** This is the minimal fixture (4 AVM instructions) with `--no-dma --number-threads-witness 32 --minimal-memory`, from its debug log. It is the cost of a proof whose program fills almost nothing. Its proving time, 118.9 s, equals MSM's with the same options (121.6 and 118.9 s).

| Part | Time |
|---|---|
| Start-up, until execution starts (proving key, buffers, the ROM's Merkle root) | 15.7 s |
| Execution | 0.05 s |
| Commitments, 12 segments | 23.1 s |
| Segment proofs, 12 segments | 92.4 s: Main 43.5 s (1.8% full), Mem 8.4 s, Binary 5.8 s (3.3% full), BinaryExtension 5.7 s, Rom 4.8 s, Arith 4.4 s, VirtualTableZisk1 4.1 s, InputData 3.7 s, Arith256X 3.2 s (3.4% full), VirtualTableZisk0 3.2 s, RomData 2.9 s, MemAlign 2.7 s |
| Verification | 2.4 s |
| **Wall, whole process** | **138.9 s** |

**What one proof costs, by part.** The same MSM proof, in ZisK's default configuration:

| Part | ZisK | SP1 |
|---|---|---|
| Start-up: process, proving key, buffers | 17 to 26 s (11.5 s of it after ZisK allocates its 29 GB of buffers; 1.8 s for the ROM's Merkle root, which depends only on the ELF) | 20 s to create the prover, 1.4 s of setup |
| Execution inside the prover | 0.05 s | included in proving |
| Proving, fixed: segments or shards whatever the program | about 165 s: 16 segments, under 10% full | about 30 s: SP1's smallest proof (minimal fixture, 3 shards) |
| Proving, the program's own work | at most a few seconds within one set of segments | the rest, about 20 s for MSM (4 shards) and 70 s for the token transfer (7 shards) |
| Verification | 3 to 5 s, inside ZisK's "Proof Time" | under 0.5 s |

## 6. Lowering ZisK's fixed cost

The fixed cost cannot be removed at run time: the segment sizes are compiled into ZisK, and changing them means rebuilding ZisK and its proving key, which was ruled out. What can change at run time:
- **Aggregation off.** Aggregation folds the segment proofs into one final proof by recursion; without it, each segment is proven and verified on its own (`cargo-zisk-dev prove --no-aggregation`), as in SP1's core mode.
- **Which segments the guest needs.**
- **Three prover options.**
- **A process that stays alive.**

**Aggregation off.** The first proof, of the minimal fixture with ZisK's default `cargo-zisk prove`, took 700 s:

| Step | Time |
|---|---|
| Constant trees for the aggregation (one-time, cached afterwards) | 54 s |
| Prover start-up | 27 s |
| Commitments | 27 s |
| Segment proofs with their recursion | 560 s |
| Final proof | 23 s |

Peak memory was 45 GB, of which 23 GB were recursion buffers. Without aggregation, the same proof took 212 s and 39 GB: 3 s of start-up, 22 s of buffers and setup, 33 s of commitments, 146 s of segment proofs and 5 s of verification. So 415 of the 560 s were recursion, and every comparison here is without aggregation.

**Options, measured on MSM.** Two interleaved rounds (default, the three options, the combination, SP1, then the same in reverse), each proof with 32 CPUs and 50 GB. Load averages were 99 to 139 in round 1 and 60 to 78 in round 2.

| ZisK option | Proving, round 1 | Proving, round 2 | Mean | Wall, mean | CPU time, mean |
|---|---|---|---|---|---|
| Default | 163.1 s | 147.1 s | 155.1 s | 176.4 s | 4,427 s |
| `--number-threads-witness 32` (ZisK's default is 8) | 153.2 s | 141.2 s | 147.2 s | 167.6 s | 4,295 s |
| `--minimal-memory` | 140.6 s | 143.0 s | 141.8 s | 162.6 s | 4,126 s |
| `--no-dma` with both | 121.6 s | 118.9 s | **120.3 s** | **141.6 s** | **3,424 s** |
| *SP1, for reference* | *49.5 s* | *50.1 s* | *49.8 s* | *72.4 s* | *1,523 s* |

- **`--no-dma` does most of the work.** It builds the guest with `-C target-feature=-zisk-dma`, and with the program's `no-dma` feature, which points `memcpy`, `memmove`, `memset` and `memcmp` at plain loops. The proof then needs 12 segments instead of 16. The guest runs 28% more steps (MSM: 1.51 M → 1.93 M), still a small part of one main segment.
- **`--number-threads-witness 32` and `--minimal-memory`** each save 5 to 9%. `--minimal-memory` did not use less memory here (39 GB either way) and was not slower, despite its description. CPU time drops with the wall time, so the gains are not only better use of idle CPUs.
- **Neither changes the result.** Every proof verified, with public values equal to the native guest's summary.

`scripts/zisk.sh prove --no-dma --number-threads-witness 32 --minimal-memory` is the best configuration found. Section 4 uses it alongside the default.

**What does not help:**
- **A process that stays alive.** It would save the start-up, 17 to 26 s per proof, much as keeping SP1's prover alive would save its 21 s. ZisK has two ways to keep one, and neither fits:
  - **Its worker** (`zisk-worker` with `zisk-coordinator`, prebuilt) always aggregates: `.aggregation(true)` is in its code, and the remote client cannot turn it off.
  - **Its SDK** (`EmbeddedClient`, which can prove repeatedly in one process) is a Rust library, so using it means compiling ZisK's prover into the host tool.
- **Packed witnesses and more proving streams.** They apply only to GPUs: on CPU the prover proves one segment at a time with all its threads (`n_proof_threads = 1` in proofman).
- **Two processes under MPI.** Each preallocates its own 29 GB of buffers, so two would not fit in 50 GB.
- **The assembly emulator (`--asm`).** It speeds up execution, which takes 0.05 s of these proofs. It also needs more shared memory than this host's 2 GB `/dev/shm`.

## 7. Resource limits

Every proof here ran with 32 CPUs and at most 50 GB, one at a time.

- **ZisK** (`scripts/zisk.sh prove`):
  - **Memory.** Runs in a systemd user scope with `MemoryMax` = 50 × 10^9 bytes and no swap. The kernel enforces the limit on every process of the prover, page cache included, and kills the scope when reclaiming the cache is not enough. The script prints the scope's peak anonymous memory (sampled every second) and the kernel's peak with the page cache.
  - **CPUs.** `taskset` pins it to `0-15,96-111` (16 cores with both threads), and `RAYON_NUM_THREADS` and `OMP_NUM_THREADS` are set to 32. Builds also run on those CPUs, with `CARGO_BUILD_JOBS=32`.
- **SP1** (`scripts/sp1.sh prove`): the same `taskset`, and a watcher that kills the prover when its resident memory passes 50 GB.
- **Peaks.** No proof reached the limit:
  - ZisK: 39 to 40 GB anonymous, almost all of it buffers sized for the largest segment: a 21.5 GB prover buffer and 7.3 GB of trace buffers.
  - SP1: 14 to 43 GB.
- **Setup.** ZisK's one-time steps, unpacking the 19 GB proving key and building its constant trees (59 s, 5.3 GB), ran under the same limits.
- **Load.** The host is shared. One-minute load averages before the runs were 48 to 175 on 188 CPUs, and that moves a run by up to 20%. Sections 4 and 6 therefore compare options in interleaved, repeated runs.

## 8. What is left

1. **A ZisK prover that stays alive.** It would save 15 to 26 s per proof, and SP1 would save its 21 s the same way. Two routes:
   - Prove through ZisK's SDK from the host tool, which compiles ZisK's prover into it (ruled out for now).
   - Ask ZisK for a worker mode without aggregation.
2. **Smaller ZisK segments.** This is the only way to lower ZisK's floor for small transactions. It needs a proving key, and binaries, generated from ZisK's PIL with smaller segment sizes (ruled out for now: it means rebuilding ZisK). With half-size main segments, a small transaction would prove about half as many padding rows, and a large one would need more segments.
3. **GPUs.** ZisK is built for GPU proving (packed witnesses, several proving streams, its distributed workers), and SP1 has a GPU prover too. These CPU numbers say nothing about either VM on GPUs.
4. **Aggregated proofs.** SP1's compressed mode against ZisK's aggregation was not compared. ZisK's aggregation took the minimal fixture from 212 to 700 s.
5. **Streaming the DB answers.** Both guests read DB answers recorded before the proof starts. Each VM has a way to stream values from the host instead:
   - **SP1:** its unconstrained mode, which already computes the inverses.
   - **ZisK:** an input region the guest waits on as it reads (`fcall_input_ready`), and a hints stream over a Unix socket, which needs its assembly emulator.
6. **ZisK's 39 GB.** Its memory does not depend on the input: `--minimal-memory` and `--max-witness-stored` did not lower it on CPU. SP1 needs less below about 10 M cycles and more above.
7. **Untested ZisK guest options:**
   - Building without unaligned scalar accesses (`-C target-feature=-unaligned-scalar-mem`) might keep gadgets in the normal memory-alignment segment (18 s), or move the cost to the byte-alignment segments.
   - DMA on large transactions, where its fewer steps might pay for its segments: bulk was only proven without it.
   - Tuning the guest's segment count, for example dropping the Arith256X segment that exists only for about 4.4k extra mul-mod calls, or the Sha256f segment that is 3% used in the 72-transfer batch. Deferred (2026-11-19) until more protocol logic is in the guest, because segment boundaries shift as it grows; then start from a fresh `zisk.sh profile` and ZisK's "Air instances found" plan. It matters because aggregated proving costs about 28 s of recursion per segment.
8. **Shared host code.** The two host tools repeat about 60 lines (input loading, corpus listing, the native comparison). They could move to a shared crate.
9. **ZisK cannot commit the whole output.** It has 64 output words, so there is no counterpart of SP1's `full-output` mode. A hash of the output would do, at the cost of hashing it in the guest.

## 9. Commits

| Commit | Change |
|---|---|
| `d376758c2d` | refactor: each advised value carries a `Request` that says what it is (the inverse of a value modulo a modulus), so that an advisor without an unconstrained mode can compute it its own way |
| `4e4ba1b1f3` | feat: `Fr` multiplies with ZisK's `ARITH256_MOD` in ZisK guests (`zisk` feature); a build script picks the precompile for Fr and Poseidon2, which checked for SP1 only |
| `58ff1d965a` | feat: the ZisK prototype: `zisk/program`, the `avm-sim-zisk` host tool, `scripts/zisk.sh` with kernel-enforced memory limits and pinned builds |
| `658826ab78` | feat: `zisk.sh --no-dma`, the guest without ZisK's DMA operations |
| `ad3ec08dc2` | docs: `zisk/README.md` on proving: the fixed segments and the options that lower their cost |

Nothing was pushed. Installed on the host:
- ZisK 1.4.0-alpha in `~/.zisk`, with its `zisk` toolchain and its 19 GB proving key.
- OpenMPI's runtime (`apt-get install libopenmpi-dev`), which ZisK's tools link.
