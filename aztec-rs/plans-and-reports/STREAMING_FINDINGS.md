# Streaming inputs into a zkVM epoch proof: findings

Date: 2026-11-20. Code read: ZisK 1.4.0-alpha (and proofman 1.4.0-alpha), SP1 6.10.0. Measurements:
`avm-simulator-rs` at `eed2bd4470`, on the shared dev host.

## 1. Summary

The goal is to start one epoch proof and feed it input frames as the transactions' tx base proofs
become available (one every ~6 s), so that most of the proving is done by the time the last
transaction arrives, without splitting the epoch into chunk proofs that are folded afterwards.

- **ZisK has an API for late input, but its prover cannot use it.** The guest and the SDK support
  input written after the run starts. As shipped it fails when the guest waits more than 10 s. Even
  patched, almost all proving happens after the last frame: one Fiat-Shamir challenge covers the
  whole execution, and the memory and lookup-table segments need the whole execution even without
  it.
- **SP1 has no API for late input, but its prover is built the right way.** Shards are proven while
  execution continues, no challenge spans the shards, and recursion is incremental. What is missing
  is an executor that waits for input instead of failing: a small patch in one place.
- **Either way the epoch program's input format must become incremental** (section 4).
- **On 32 CPUs neither VM keeps pace with one transaction every 6 s** (section 6.5). ZisK is about
  2 times faster than SP1 on the 32-tx epoch and an estimated 3 times faster on the 72-tx one.
  Streaming only pays off with a prover faster than the arrivals, which means GPUs (section 7,
  unmeasured).
- **Recommended next step:** test the SP1 patch on a toy guest before touching the epoch program
  (section 8).

## 2. ZisK 1.4.0-alpha

Paths are relative to ZisK's repository at tag `v1.4.0-alpha`.

### 2.1 What exists

- **Guest.** `ziskos::io::read_slice` already asks the host for input before it reads: it calls
  `fcall_input_ready(address)` before each frame's length and before its data
  (`ziskos/entrypoint/src/lib.rs`, `read_slice_zerocopy`). The epoch guest needs no change to read
  frames that arrive late.
- **Assembly emulator.** It blocks in `_wait_for_input_avail` until the host has written the bytes
  (`emulator-asm/src/c_provided.c`). The host appends to the input shared memory and posts a
  semaphore (`emulator-asm/asm-runner/src/inputs_shmem.rs`, `append_input`). The input region holds
  2 GiB.
- **Rust emulator.** It panics if the bytes are not already there (`core/src/zisk_ops.rs`,
  `FCALL_INPUT_READY_ID`). `scripts/zisk.sh` uses this emulator today.
- **SDK.** `ZiskStream` is an input written after the run starts, over a unix socket, QUIC or gRPC
  (`sdk/src/input_stream.rs`). Usage, from `examples/primes/host/src/streaming.rs`:

  ```rust
  let client = ProverClient::embedded().assembly().build()?;
  let stream = ZiskStream::unix();
  let job = client.prove(&PROGRAM, stream.clone()).run()?;
  stream.write_slice(&frame);   // one length-prefixed record, read by ziskos::io::read_slice
  stream.flush()?;
  let proof = job.await?;
  ```

  The embedded client rejects a stream with the Rust emulator.
- **CLI.** `cargo-zisk prove -i` takes a file or inline data only. `--hints` takes `unix://`, but
  that is the precompile hints stream, not the input.
- **Coordinator.** `PushJobInput` (gRPC) pushes input chunks to a job, and the coordinator relays
  them to the workers. The worker always aggregates.

Using it therefore needs the assembly executor (a per-ELF setup, x86-64 Linux) and either a host
built on `zisk-sdk`, which compiles ZisK's prover, or a coordinator plus worker with a gRPC client.

### 2.2 Why it fails as shipped

`SEM_CHUNK_DONE_WAIT_DURATION` is 10 s (`emulator-asm/asm-runner/src/lib.rs`):

- the minimal-trace and memory-operations readers fail the job if no chunk (2^18 steps) completes
  within 10 s (`wait_for_chunk`);
- the ROM-histogram reader waits once for the whole run, so it fails if the run takes over 10 s
  (`asm_rh_runner.rs`).

A guest waiting for the next tx base proof hits both. ZisK's own test of a truncated stream
(`integration-tests/tests/liveness.rs`, `run_invalid_execute`) expects exactly this failure. The
feature is meant for input that arrives within seconds of the start. Raising the constant means
building ZisK from source.

### 2.3 Why it would not help even patched

| Work | When it can run |
| --- | --- |
| Emulation | As frames arrive |
| Main-segment witnesses and their first commitment | As frames arrive (assembly executor only) |
| Planning the arithmetic, binary and precompile segments | After execution ends, as the executor is written |
| Witnesses of the memory segments and of the lookup tables | After execution ends, as their AIRs require |
| The global challenge, from every segment's commitment | After that |
| The proof of every segment, main ones included | After the challenge |
| Recursion and aggregation | Last |

Sources: `executor/src/executor.rs` (`execute_inner`: main segments are planned per chunk during
emulation, the secondary ones in "Phase 1.3" after `execution.run` returns), and proofman's
`proofman.rs` (the contributions phase, then `calculate_global_challenge`, then the proofs).

In the measured 32-tx run (section 6.3), the first commitments of all segments took 118 s of
1,632 s, and the main segments' share of that was 30 s. So streaming would move about 2% of the
proving ahead of the last frame.

**What the global challenge covers.** From the stage layout in the installed proving key's
`starkinfo.json` files, and proofman's `pil2-stark/src/starkpil/gen_proof.hpp`:

- Directly, only the bus. In every AIR of the 32-tx plan the only stage-2 challenges are
  `std_alpha` and `std_gamma`, the LogUp challenges of the lookups, permutations and range checks
  that connect Main to the memory, arithmetic, binary, ROM and table segments. Their columns are
  37% of that plan's committed witness: 12% of Sha256f's width, 36% of Main's, 64% of
  VirtualTableZisk0's.
- Indirectly, the rest of each segment's proof. `genProof` starts the segment's transcript from the
  global challenge, so the constraint-mixing challenge, the evaluation point and the FRI challenges
  derive from it.
- The challenge hashes the public values with a sum of per-segment contributions on a curve
  (proofman's `proofman/src/challenge_accumulation.rs`). The sum accumulates in any order, but it
  needs every segment's first commitment.
- `genProof`'s `selfContained` mode seeds the transcript from the segment's own root instead. Only
  recursion proofs and a one-AIR debug command use it: a segment proved that way draws its own bus
  challenges, and the bus sums across segments no longer cancel.

**What needs the whole execution, challenge or not.**

- Memory is sorted by address, then by step, over every access of the run
  (`state-machines/mem/pil/mem.pil`). A Mem segment is a slice of that list, so a late access to a
  low address belongs to the first segment. InputData is the same template, and RomData groups all
  accesses to one address together (`rom_data.pil`).
- Rom holds one multiplicity per program line, counted over the run
  (`state-machines/rom/pil/rom.pil`), and the two virtual tables hold the multiplicities of the
  shared fixed tables (range checks, frequent operations).
- In the 32-tx run these segments took 165 s of the 668 s of commitments and segment proofs (25%).
  In the 72-tx plan they are 14 of 66 segments. The other 499 s (75%) are Main, the arithmetic,
  binary and precompile segments, and MemAlign, whose AIR proves each access on its own.

**The ceiling.** With the challenge as it is, the most that could run before the last frame is the
first commitments of the segments that do not need the whole run: about 75 s of 1,632 s (5%).
Streaming in ZisK needs two protocol changes: a bus across segments without a global challenge (SP1
sums cross-shard messages on a curve, which needs none), and memory and tables built per segment,
as in SP1. With the first alone, about 75% of the commitments and segment proofs could run before
the last frame.

### 2.4 The alternative that was ruled out

ZisK has aggregation programs: a Circom template constrains two proofs' public values and merges
them (`cargo-zisk setup --aggregation`, `cargo-zisk aggregate`, `AggregationProgramBuilder`,
`examples/recurser/l2`). The epoch could be proven as chunk proofs, each committing a digest of the
state it starts from and ends in, folded pairwise as they complete. Public values are 64 words of
32 bits. This was ruled out because it rebuilds the rollup tree the epoch program is meant to
replace.

### 2.5 Combining the epoch proof with the IPA proof

Not a streaming question, but the same machinery: ZisK's recurser can fold the epoch proof with a
proof of the IPA program and still give one pilfflonk proof that the L1 adapter takes. Read from the
recurser's code and its L2 example (`examples/recurser/l2`); nothing here was run.

**The pipeline.**

1. Two proofs, which can run in parallel. The epoch program, changed to commit a digest of the IPA
   claims it now drops (`avm-simulator-rs/crates/avm-sim-epoch/src/lib.rs`), and the IPA program
   (`avm-simulator-rs/zisk/program/src/bin/ipa.rs`), which already commits `avm_sim_ipa::digest`
   of the claims it verifies. Both must be uncompressed `VadcopFinal` proofs: compression strips
   the public-value slot that marks a program's proof, which the recurser reads.
2. One fold: `client.aggregate_proofs(&AGG, &epoch_proof, &ipa_proof)`. The recurser's circuit
   (`recurser/templates/aggregator.circom.tera`) verifies both proofs, checks each against an
   allow-list of program keys, and runs two Circom templates of ours over their public values.
3. One wrap: `client.wrap_proof(&folded, ProofKind::Snark)`, with the client built with
   `.snark(SnarkProtocol::Pilfflonk)`. It is the same pilfflonk circuit as for a plain proof: the
   verifying key is an input to it (`prover-backend/src/prover/backend.rs`, where a fold's key is
   read from its public values).

**The epoch program.** A second `commit_slice` with the claims' digest. Commits append, so the
output digest stays in public-value slots 0–7 and the claims' digest goes in slots 8–15. It must be
`avm_sim_ipa::digest` over the same claims, in the same order, as the host gives the IPA program.

**The recurser's configuration.**

```toml
programs = ["epoch", "ipa"]          # allow-list, index 0 and 1
normalize-publics = "circuits/normalize.circom"
aggregate-publics = "circuits/aggregate.circom"
n-publics-agg = 8
```

With two programs the normalize template must take `programIndex`, the leaf's position in the
allow-list (`recurser/src/templates.rs` refuses the setup otherwise). It puts both programs' outputs
in one layout and tags each proof with its program in slot 63:

```circom
template NormalizePublics() {
    signal input publics[ZISK_PUBLICS()];
    signal input programIndex;                  // 0 = epoch, 1 = ipa
    signal output recurser_publics[ZISK_PUBLICS()];
    for (var i = 0; i < 8; i++) {
        recurser_publics[i]     <== (1 - programIndex) * publics[i];                            // epoch output digest
        recurser_publics[8 + i] <== publics[8 + i] + programIndex * (publics[i] - publics[8 + i]); // claims digest
    }
    for (var i = 16; i < 63; i++) { recurser_publics[i] <== 0; }
    recurser_publics[63] <== 1 + programIndex;  // 1 = epoch proof, 2 = ipa proof
}

template AggregatePublics(nPublicsAgg) {
    signal input a_publics[ZISK_PUBLICS()];
    signal input b_publics[ZISK_PUBLICS()];
    signal output aggregated_publics[nPublicsAgg];
    a_publics[63] === 1;                        // A is the epoch proof
    b_publics[63] === 2;                        // B is the IPA proof
    for (var i = 0; i < 8; i++) {
        a_publics[8 + i] === b_publics[8 + i];  // the same IPA claims
        aggregated_publics[i] <== a_publics[i]; // the epoch digest, where a plain epoch proof has it
    }
}
```

The tags in slot 63 are what make the fold sound. The allow-list only says that each side is one
of the two programs, so without them an IPA proof could stand where the epoch proof belongs. A
fold's own output keeps 8 slots and zeroes the rest, so its slot 63 is 0 and it cannot be fed back
in as either side.

**The L1 adapter.** `l1-contracts/src/core/verifiers/ZiskEpochVerifier.sol` stays, deployed with
both `_programVK` and `_rootCVadcopFinal` set to the recurser's verifying key: for a fold, both
values hashed into the SNARK's public input are that key (`prover-backend/src/prover/backend.rs`,
`cli/src/commands/dev/export_solidity_calldata.rs`). The fold puts the epoch digest in slots 0–7
with zeros after, the layout `_encodePublicValues` already builds, so the 211-word proof, the
512 bytes of public values and the pilfflonk verifier contract are unchanged.

**Setup.** `cargo-zisk setup --recursive` for the recursive proving key the recurser needs,
`cargo-zisk setup --aggregation <toml>` to compile the templates and make the recurser's key, and
the pilfflonk key that the pods already install.

**Costs and risks.**

- Latency: the IPA proof stops adding to the epoch's time if it runs alongside. One claim is
  40.7 M steps (`IPA_REPORT.md`), against 157 M for the 72-tx epoch (section 6.2). What is added
  is one fold, not measured: a recursion merge took 15.3 s on 32 CPUs (section 6.3), and the wrap
  3.3 s on an RTX 4090 (`RUNPOD_DEPLOY.md`).
- Key churn: ZisK publishes no recurser key; we make it. It changes when either program's key
  changes, when either template changes, and with ZisK's version. Every guest change then means
  running the aggregation setup again and redeploying the adapter with the new key; today only the
  program key moves.
- Soundness rests on the two templates. A missing tag check or limb comparison makes the fold
  accept proofs it should not, and nothing else catches it.
- Untested: ZisK's L2 example (with `ZISK_L2_PILFFLONK=1`) is the only end-to-end fold and
  pilfflonk wrap found. Nothing like this has run here or on a pod.
- It extends: the claims could be split across several IPA proofs chained by digests, as the L2
  example chains block ranges, at the cost of more folds and a contiguity check.

## 3. SP1 6.10.0

Paths are relative to each crate's `src`. 6.10.0 is the latest tag.

### 3.1 What exists

- **Input is fixed up front.** `prove` takes one `SP1Stdin`. The controller writes every buffer to
  the executor before it starts (`sp1-prover`, `worker/controller/core.rs`), and the executor runs
  in a child process that receives its whole input over stdin
  (`sp1-core-executor-runner`, `native.rs`: `with_input` asserts that the process has not started).
- **Reading past the end fails.** `hint_len` returns `u64::MAX` on an empty buffer and `hint_read`
  panics with "hint input stream exhausted" (`sp1-core-executor`, `minimal/hint.rs`).

### 3.2 Why the prover fits

- **Shards are proven while execution continues.** The executor emits trace chunks, each is split
  into shards, and each shard is submitted to the prover at once (`controller/core.rs`,
  `create_core_proving_task`).
- **No challenge spans the shards.** A shard's public values carry the previous and current
  committed-value digests, so its proof needs nothing from later execution.
- **Precompile shards are emitted as they fill** (`controller/precompiles.rs`), with a last partial
  one at the end.
- **Recursion is incremental.** The compress tree merges adjacent proofs as they arrive
  (`controller/compress.rs`).
- **Re-execution does not read stdin.** Splicing replays hint lengths and memory reads from the
  trace (`sp1-core-executor`, `splicing.rs`), so only the first executor touches the input.
- **No stall timeout in the executor loop.** The parent polls every 100 ms and only checks that the
  child is alive (`native.rs`, `try_execute_chunk`). The rest of the task system was not audited
  for timeouts.

What remains after the last frame: the shards of the last partial chunk, the memory
initialise/finalise shards (they grow with touched memory), the last partial precompile shards, and
the top of the compress tree.

The measured run (section 6.4) shows the pipeline at work: the executor ran the whole 101 M cycles
in the first 10 s, as five trace chunks, and the prover then worked through them for the rest of the
run, with shard proofs, normalizations and merges interleaved throughout. With streamed input the
executor would instead spend most of its time waiting for frames.

### 3.3 The patch

- **Where:** `hint_len` in `sp1-core-executor` (`minimal/hint.rs`), which runs inside the child
  process (`sp1-core-executor-runner-binary`).
- **What:** when the input buffer is empty, block and read the next frame from a pipe or unix
  socket, instead of returning `u64::MAX`.
- **How frames get in:** the simplest route is a socket path passed by environment variable, which
  the host tool writes to. That leaves `sp1-prover` and `sp1-sdk` untouched; the frames known up
  front go in `SP1Stdin` as now.
- **The guest's advice mechanism still works.** The unconstrained block pushes its hint to the
  front of the buffer (`minimal/write.rs`) and reads it straight back, so it never reaches the
  blocking path.
- **Cost:** a fork of one or two SP1 crates, carried through `[patch.crates-io]`.

### 3.4 Caveats

- **Chunk lag.** A trace chunk reaches the prover only when it holds 16,777,216 memory values
  (`MINIMAL_TRACE_CHUNK_THRESHOLD`, also an environment variable) or the program halts. Work in a
  half-filled chunk waits while the guest blocks. In the measured run a full chunk covered about
  25 M cycles: about 24 shards, or five to eight transactions of the epoch program. Lowering the
  threshold shortens the wait.
- **End of input.** The guest must learn from a frame that the epoch has ended; the executor cannot
  tell a late frame from no frame.

## 4. Changes to the epoch program, for either VM

Today's input (`avm-simulator-rs/crates/avm-sim-epoch/src/input.rs`) cannot be consumed as it
arrives:

- the first frame is a `Header` that lists every checkpoint, block and transaction kind of the
  epoch, with their hints;
- the last frame is the trees' witness for the whole epoch;
- `run` (`src/lib.rs`) verifies all tx base proofs in one batch before anything else, with batch
  coefficients drawn from every proof's binding challenge, and sums the blob opening with one MSM
  per epoch.

An incremental format needs the epoch constants first, then per checkpoint and per block their
frames, then per transaction its proof, simulation input and its share of the trees' witness, and an
end marker. The batch coefficients need a running transcript, or a pairing check per block.

## 5. Open questions

- Whether SP1's task system has a timeout that a long wait would trip.
- Whether a blocked SP1 executor holds memory or slots that the prover needs.
- How SP1's chunk lag behaves at the real arrival rate.
- Whether ZisK would accept a configurable stall timeout upstream. It would not change section 2.3.

## 6. Proving numbers

### 6.1 Conditions

- Host: AMD EPYC 7R13 (AVX2, no AVX-512, no GPU), shared. Every proof on the same 32 CPUs
  (`0-15,96-111`) under a 50 GB memory limit.
- The host was busy with other builds: load average 110 to 150 during the ZisK proof, 135 to 195
  during the SP1 proof. Times are upper bounds; the ratio between the VMs is more reliable than
  either number.
- ZisK guest: default build (fat LTO) with `--no-dma`. SP1: shards cut at 48 × 2^21 trace elements
  (`sp1.sh`'s default), 4 core workers.
- Inputs: `corpus/epoch-32` and `corpus/epoch-72`.

### 6.2 Steps and cycles

| Epoch | ZisK steps | per tx | SP1 cycles | per tx |
| --- | --- | --- | --- | --- |
| 32 txs | 55,499,793 | 1.73 M | 101,170,034 | 3.16 M |
| 72 txs | 157,280,559 | 2.18 M | 326,622,453 | 4.54 M |

The 72-tx SP1 count is `EPOCH_PROGRAM_REPORT.md`'s; the others were run again and match it (the
32-tx SP1 count is 173 cycles above the report's).

Most of the gap between steps and cycles is Poseidon2: about 12.6 k steps per permutation in ZisK,
whose precompile computes `a·b + c mod p` and so also does the additions, against about 33 k cycles
in SP1. A ZisK step is not a unit of proving cost: each precompile call is one step and also a row
of an arithmetic segment.

### 6.3 ZisK, 32-tx epoch, aggregated: measured

`cargo-zisk prove`, proof verified, public values equal to the native run's.

| | |
| --- | --- |
| Proving time, as ZisK reports it | 1,632 s (27.2 min) |
| Wall time of the run | 1,712 s (28.5 min) |
| Start-up (proving key, buffers) | 23.5 s |
| Execution | 3.6 s |
| First commitments of all 28 segments | 118 s |
| Segment proofs, 28 | 550 s |
| Recursion: 28 segment proofs again, at 18.0 s each | 503 s |
| Recursion: 27 pairwise merges, at 15.3 s each | 412 s |
| Compressor and final proof | 46 s |
| Peak memory | 47.6 GB (50.0 GB with the page cache) |

The work that a proof without aggregation does (commitments and segment proofs) is 668 s
(11.1 min). Recursion is 59% of the total.

Per segment kind:

| Kind | Count | Commitment, each | Proof, each | Total |
| --- | --- | --- | --- | --- |
| Main | 4 | 7.5 s | 45.0 s | 210 s |
| Keccakf | 1 | 15.9 s | 60.1 s | 76 s |
| Arith256XLarge | 8 | 0.8 s | 7.1 s | 63 s |
| MemAlignLarge | 1 | 3.8 s | 55.5 s | 59 s |
| Mem | 2 | 5.8 s | 19.6 s | 51 s |
| BinaryHuge | 1 | 10.6 s | 19.6 s | 30 s |
| RomData | 2 | 4.8 s | 10.1 s | 30 s |
| VirtualTableZisk1 | 1 | 3.5 s | 25.2 s | 29 s |
| Rom | 1 | 8.8 s | 16.2 s | 25 s |
| ArithEqLarge | 1 | 1.5 s | 21.6 s | 23 s |
| VirtualTableZisk0 | 1 | 2.6 s | 18.7 s | 21 s |
| ArithEq384 | 1 | 1.0 s | 12.0 s | 13 s |
| Arith | 1 | 2.1 s | 8.0 s | 10 s |
| BinaryExtension | 1 | 2.3 s | 7.7 s | 10 s |
| InputData | 1 | 5.0 s | 4.4 s | 9 s |
| Sha256f | 1 | 0.7 s | 4.8 s | 5 s |

The names of ArithEqLarge, ArithEq384 and Keccakf are matched to the log's segment ids by their
order and size, not read from the log. Several small segments (MemAlignLarge, the virtual tables,
Rom) took three to four times longer than in earlier logs of the AVM corpus, which is put down to
host load.

### 6.4 SP1, 32-tx epoch, compressed: partly measured

The prover died 41 minutes in, with no error in its log, most likely killed at the memory limit:
memory had peaked at 50.5 GB at the 35-minute mark against a limit of 53.7 GB (the limit was set as
`50G`, which systemd reads as 50 GiB). No final proof exists.

What it measured before that:

| | |
| --- | --- |
| Prover creation, setup | 23.2 s, 1.7 s |
| Execution shards traced | 75, covering 78% of the execution |
| Shard proofs done (execution and precompile) | 87, each also normalized |
| Core proof of a shard | 69.4 s on average, four in flight |
| Normalization of a shard (first recursion step) | 40.0 s on average |
| Merge of about four proofs | 36.4 s on average, 23 done |
| Throughput, all three sharing the 32 CPUs | 27.9 s per shard, steady over the run |

Projections from those rates:

- **Compressed, whole run: about 55 min.** About 113 shards in all (96 execution shards of about
  1 M cycles, plus precompile and memory shards) at 27.9 s each, plus start-up and the last merges.
- **Core only: about 31 min.** Derived, not measured: core proving is 59% of the per-shard work
  (69.4 of 69.4 + 40.0 + 36.4/4 s), so 59% of the pipeline's time.

To complete this run within 50 GB, use three core workers (`SP1_WORKER_NUM_CORE_WORKERS=3`), at
roughly 70 minutes.

### 6.5 Comparison and the 72-tx epoch

32-tx epoch, same CPUs:

| | ZisK | SP1 |
| --- | --- | --- |
| Core | 11.1 min (measured) | about 31 min (derived) |
| Aggregated / compressed | 27.2 min (measured) | about 55 min (projected) |
| Per tx, aggregated / compressed | 51 s | about 103 s |

72-tx epoch, estimated:

| | ZisK | SP1 |
| --- | --- | --- |
| Core | about 24 min | about 1 h 40 min |
| Aggregated / compressed | about 61 to 64 min | about 3 h |
| Per tx, aggregated / compressed | about 52 s | about 150 s |

- **ZisK's plan for the 72-tx epoch** (`cargo-zisk execute`): 65 segments, 66 with the second
  virtual table that proving adds.

  | Kind | Count |
  | --- | --- |
  | Arith256XLarge | 30 |
  | Main | 10 |
  | Mem, RomData | 5 each |
  | BinaryHuge | 3 |
  | Keccakf | 2 |
  | Arith, ArithBn254Large, ArithEq384, ArithEqLarge, BinaryExtension, InputData, MemAlignLarge, Rom, Sha256f, VirtualTableZisk0 | 1 each |

- **ZisK's estimate** prices that plan with section 6.3's per-kind times: 1,430 s of commitments
  and segment proofs, and 2,228 s of recursion (66 × 18.0 s + 65 × 15.3 s + 46 s). ArithBn254Large
  was never proven; it is scaled from ArithEqLarge by trace area (20 s). Scaling the whole 32-tx run
  by segment count instead gives 64 min.
- **SP1's estimate** scales the 32-tx figures by cycle count (3.23).
- **The gap widens with the epoch's size** because the larger epoch does more tree hashing per
  transaction, which costs SP1 more cycles than it costs ZisK segments.

Against the arrival rate: a tx base proof every 6 s means the prover must spend at most 6 s per
transaction to keep pace. On these 32 CPUs ZisK spends about 20 s (core) to 52 s (aggregated) and
SP1 about 58 to 83 s (core) and 103 to 150 s (compressed). So a streamed proof on this host would
start early but fall further behind with every transaction.

## 7. GPUs: no measurements

Nothing here was run on a GPU. Reasoning only:

- Both provers are built for GPUs, and the CPU paths measured above are the secondary ones. A
  10 to 20 times speedup on one RTX 4090 or 5090 is plausible for the proving work.
- Execution and witness or trace generation stay on the CPU in both, and start-up (20 to 30 s) does
  not shrink, so the wall-clock gain is lower than the GPU's.
- ZisK on a 24 GB card is a risk: a main segment needs about 20 GB of prover memory, and ZisK
  reports 21.5 GB for the Keccakf segment. SP1 sizes its default shards for 24 GB cards.
- `RUNPOD_DEPLOY.md` plans the ZisK measurement on one RTX 4090. SP1 needs the same with its CUDA
  prover.

At 10 to 20 times, the 72-tx epoch would take about 3 to 6 minutes aggregated in ZisK and 9 to
18 minutes compressed in SP1, if the estimates above hold.

## 8. Next steps

1. **Test the SP1 patch on a toy guest**, before changing the epoch program: a blocking `hint_len`,
   a guest that reads frames in a loop until an end frame, and a host that feeds them with delays.
   Check that shard proofs complete before the last frame is sent, that long waits trip no timeout,
   and what the chunk lag is.
2. **If that works, make the epoch program's input incremental** (section 4).
3. **Measure both provers on a GPU**, since section 6.5 says streaming needs one to keep pace.

## 9. Reproducing the measurements

The runs used a copy of `avm-simulator-rs` at `eed2bd4470` with its own build directories, because
the working tree was being changed. The fixtures in `corpus/` match that commit's input format.

**ZisK plan** (seconds): write the input with the host tool, then ask ZisK for the plan.

```bash
avm-sim-zisk execute --epoch corpus/epoch-72 --elf <epoch-no-dma.elf> --work-dir <dir>
cargo-zisk execute -e <epoch-no-dma.elf> -i <dir>/input.bin     # prints "Plan [ ... ]"
```

**ZisK aggregated proof:** the host tool's `prove --epoch corpus/epoch-32 --aggregate -v` on the
`--no-dma` ELF, under the limits `scripts/zisk.sh prove` sets (what `zisk.sh prove --program epoch
--epoch corpus/epoch-32 --no-dma --aggregate -v` runs). The per-phase times come from the `<<<` lines of the log (`GET_CONTRIBUTION_AIR`,
`GEN_PROOF`, `GEN_RECURSIVE_PROOF`).

**SP1 compressed proof:** `sp1.sh prove` only proves the AVM program, so the run used an
`epoch-prove` command added to the copy of `sp1/script`, which is not in the tree. It mirrors
`execute_epoch` in `src/proofs.rs`: load the fixture's frames, write each to `SP1Stdin` with
`write_vec`, then

```rust
let client = ProverClient::from_env();
let pk = client.setup(Elf::Static(include_bytes!(env!("AVM_SIM_SP1_EPOCH_ELF"))))?;
let proof = client.prove(&pk, stdin).mode(SP1ProofMode::Compressed).run()?;
client.verify(&proof, pk.verifying_key(), None)?;
```

It ran with `ELEMENT_THRESHOLD=$((48<<21)) HEIGHT_THRESHOLD=$((1<<21)) SHARD_SIZE=$((1<<21))`,
`taskset -c 0-15,96-111`, and `RUST_LOG=info,sp1_prover=debug`. With that log level the spans
`ProveShard:core setup and prove`, `ProveShard:normalize prove shard` and `RecursionReduce` print
their durations when they close, which is where section 6.4's averages come from.
