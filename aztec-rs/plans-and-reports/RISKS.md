# Aztec Turbo: risks

## What Turbo is

In v6, a fleet of CPU provers proves each epoch with a tree of Noir circuits: the rollup circuits and the
AVM circuit. Turbo replaces those circuits with one program written in Rust (**aztec-rs**), which checks
a batch of transactions: their client proofs (Chonk), their public execution (an AVM written in Rust),
the state trees, the blobs and the L1 messages. The ZisK zkVM proves that program on a GPU, and one small
proof (6.8 KB) is verified on L1.

The plan is to prove each **checkpoint** (the transactions of one 72-second slot) in under 72 seconds,
the IPA check included, and to submit each checkpoint's proof to L1, for finality at the checkpoint
level. The target is 1 TPS.

Terms used below:

- **Step:** one instruction of the proven program. Proving time and memory grow with the number of
  steps. One RTX 5090 proves about 5 million steps per second.
- **Prune:** when a proof misses its deadline, the chain drops the unproven checkpoints. Their
  transactions go back to the mempool, or are lost if what they were built on was dropped too.

## Bottom line

- **It works, and it is cheap.** At 1 TPS, one or two GPUs replace a fleet of about 25 machines, and a
  proof costs a third of v6's L1 gas.
- **It is a prototype.** About 64,000 lines of Rust were written in 11 days, much of it by coding agents,
  with security work postponed on purpose. Nothing in the proof path is audited: not our program, not
  the ZisK zkVM, not the L1 verifier. These are the largest risks (1 to 3).
- **The demo numbers are the best case.** They come from brand-new chains with tiny state trees and
  simple transactions. After a year at 1 TPS a transaction costs about 35-40% more to prove _(est.)_,
  and one RTX 5090 no longer keeps up at 1 TPS; two do (risk 4).
- **Deadlines of about 72 seconds leave little room for hiccups.** A missed deadline prunes the chain.
- **Dependency on one zkVM (zisk) that we don't control.** Redeploying on another
  one (SP1) would mean a port, 4-8 times the GPUs and a design that isn't currently built (risks 8, 9 and 12).

## What the demo showed, and what it didn't

**Shown:**

- A live network on one RTX 5090 (26 November): 189 epoch proofs in a row, each verified on L1 by the
  real ZisK zkVM verifier. Proofs took 7.4 s for an empty epoch and 18-21 s with 1 to 5 transactions, and
  used 0.80-0.82 M gas each.
- A recorded epoch of 79 transactions (about one 72-second checkpoint at 1 TPS) proved in 52-54 s on
  one RTX 5090, five times in a row ([RUNPOD_DEPLOY.md](RUNPOD_DEPLOY.md), runs Z54 to Z58).
- Client-side proving time unchanged by the protocol's hash changes
  ([CHONK_KECCAK_REPORT.md](CHONK_KECCAK_REPORT.md)).

**Not shown:**

- **Checkpoint-level proofs.** The demo stood in for them with 72-second epochs of six 12-second slots.
  The program and the L1 contract still prove epochs; a per-checkpoint output and L1 flow are not built.
- **A mature chain, heavy public transactions, and the production timing profile** (10 blocks per
  checkpoint). Neither live network recorded the GPU's or the machine's memory use.

## Capacity and cost

How the estimates are made:

- **Steps per checkpoint** ≈ 50 M fixed (mostly the IPA check) plus a cost per transaction:
  - 2.8 M on a fresh chain with the recorded epoch's mix (token transfers, half of them public);
  - 4.3 M with the live network's mix (mints and account creations);
  - 3.8-6.0 M after a year at 1 TPS _(est., risk 4)_.
- **Proof time** on one RTX 5090 ≈ 6.8 s + 0.176 s per million steps, fitted to measured proofs from
  3 M to 260 M steps.

|                                                      | 0.1 TPS                                                            | 1 TPS                                                              | 10 TPS                                                         | 100 TPS                        |
| ---------------------------------------------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------ | -------------------------------------------------------------- | ------------------------------ |
| Transactions per checkpoint                          | 7                                                                  | 72                                                                 | 720                                                            | 7,200                          |
| Steps per checkpoint, fresh chain                    | 70-80 M (measured: 71-75 M)                                        | 250-360 M (measured: 260 M)                                        |                                                                |                                |
| Steps per checkpoint, after a year at 1 TPS _(est.)_ | 80-100 M                                                           | 320-480 M                                                          | 2.8-4.4 G                                                      | 27-43 G                        |
| Proof on one RTX 5090                                | 21-24 s                                                            | 52-54 s fresh (measured); 64-92 s mature _(est.)_: **misses 72 s** |                                                                |                                |
| Proof on two RTX 5090s                               |                                                                    | 33 s fresh (measured); 40-58 s mature _(est.)_                     |                                                                |                                |
| One proof per checkpoint possible?                   | yes                                                                | yes                                                                | no                                                             | no                             |
| GPUs needed                                          | one 24 GB GPU (a 3090 is borderline when mature: 64-75 s _(est.)_) | two RTX 5090s                                                      | about 12-20 RTX 5090s with split-then-aggregate _(est.)_       | about 120-190 _(est.)_         |
| Turbo proving cost per hour                          | $0.5-1.4                                                           | $2.8                                                               | $17-28 _(est.)_                                                | $165-265 _(est.)_              |
| v6 proving cost per hour                             | about $4                                                           | $35                                                                | about $350                                                     | about $3,500                   |
| Fits 6 blobs per checkpoint?                         | yes                                                                | yes                                                                | no: 34 fields per transaction, a private transfer needs 61-114 | no: 3.4 fields per transaction |

- **v6's cost** is the plan's fleet model at 1 TPS (49 provers on 25 machines of 32 CPUs,
  [AZTEC_TURBO_PLAN.md](AZTEC_TURBO_PLAN.md)), scaled linearly.
- **Blob space**, not proving, is what rules out 10 TPS and more, for v6 and Turbo alike.

## The risks

### 1. Our epoch program (aztec-rs) is not audited

**TL;DR.** The Rust program that replaces the rollup circuits decides what a valid L2 block is. A bug in
it could let L1 accept a proof of something invalid: funds that were never deposited, a forged
withdrawal, a wrong state. It was written quickly, much of it by coding agents, with security work
postponed, and nobody has audited it.

**Details.**

- **Size:** about 49,000 lines of code that run inside the proof, plus 15,000 lines of host code that
  build its input. 350 commits, 17 to 27 November 2026.
- **What it checks** (`aztec-rs/crates/aztec-epoch/src/lib.rs`):
  - every transaction's Chonk proof;
  - the kernels' outputs against the epoch's constants;
  - public execution in the Rust AVM;
  - the four state trees;
  - the block and checkpoint headers, which no longer contain any value the program takes on trust;
  - the blobs and the messages between L1 and L2;
  - contract classes and instances.
- **The highest-risk area is the values supplied from outside the proof and checked inside it.** Each
  must be fully checked; a missing or weak check is a soundness bug.

  | Supplied from outside                                                                   | How the program checks it                                                                                                         |
  | --------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
  | Field inverses (the zkVM's "free calls")                                                | one multiplication each                                                                                                           |
  | About 17.8 MB of precomputed slopes for the IPA check's multiplication over 2^15 points | one multiply-add per point addition; equal-x cases are decided before any slope is read                                           |
  | State-tree answers recorded by a native run and replayed                                | each against the trees' roots at the start of the epoch                                                                           |
  | Contract classes and instances                                                          | the class id is re-derived from the published bytecode, the address from the instance, and the update check is applied            |
  | The ECCVM's Grumpkin commitments, given by the host                                     | checked against their terms in the IPA fold's random linear combination, whose seed (SHA-256) must cover everything the fold uses |
  | Blob commitments and their KZG proof                                                    | through L1's point-evaluation precompile, and the versioned hashes L1 holds                                                       |

- **Traps where the program meets the zkVM.** The ZisK zkVM's curve-addition precompile does not constrain its
  result when both points share an x-coordinate. The code guards every use found so far
  ([HONK_REVIEW_REPORT.md](HONK_REVIEW_REPORT.md)); every precompile needs the same review.
- **Two AVMs must agree exactly.** The node simulates public transactions with the C++ AVM; the proof
  uses the Rust one. They were compared on 54-64 recorded transactions only, that test is no longer in
  CI, and no recorded transaction runs out of gas mid-execution or inside a nested call. If they
  disagree, either the sequencer builds a block nobody can prove (a prune), or the proof follows
  different rules from the node.
- **The Chonk verifier** is ported from bb-ref, a Rust reimplementation of barretenberg that is not
  audited either, pinned to an older barretenberg commit.
- **The output.** The program commits a Keccak digest of its output. L1 rebuilds that output from its
  own storage and the submission's arguments, and checks the digest. The two encodings must match
  exactly, and everything L1 relies on must be inside the digest.

**To reduce it.**

- An external audit, scoped on the table above and on the output encoding.
- The C++/Rust AVM comparison back in CI, with fuzzing.
- Adversarial tests (tampered advice, malformed inputs), which the prototype mostly skipped.

### 2. The ZisK zkVM is not audited, and is alpha software

**TL;DR.** The proof system itself could have a bug that lets someone prove a false statement. We use
version 1.4.0-alpha, it has not been audited, and its last compression step (pilfflonk) is a new
construction. Any flaw in it is ours too.

**Details.**

- The proving key (11.2 GB) and the prover binaries come from the ZisK zkVM's release.
- Its final SNARK, pilfflonk, is the only one the ZisK zkVM offers for its default (blake3) keys.
- The trusted setup is the public Hermez powers of tau; we ran no ceremony of our own.
- Faults seen so far were caught by the zkVM's own checks: corrupted GPU-to-GPU copies made the proof fail,
  not pass ([MULTI_GPU_FIX.md](MULTI_GPU_FIX.md)). That is reassuring, but it is not an audit.

**To reduce it.** Audits of the ZisK zkVM (theirs, or ones we fund), and a channel to the ZisK zkVM team for security
advisories.

### 3. The L1 verifier is not audited

**TL;DR.** The L1 contract that accepts proofs is the ZisK zkVM's generated verifier plus an adapter we wrote.
Neither is audited. A bug could accept a bad proof, or reject good ones and stall finality.

**Details.**

- `PilfflonkVerifier.sol` is copied unedited from the ZisK zkVM v1.4.0-alpha. It is generated code of 22,039
  bytes, 2.5 KB under the 24 KB contract size limit.
- Our adapter, `ZiskEpochVerifier`, does three things:
  - pins the program's key and the zkVM's aggregation key;
  - builds the one public input, `sha256(programVK ‖ publicValues ‖ rootCVadcopFinal) mod r`;
  - lays the 32-byte digest into the zkVM's 64 output words.
- **Tested:**
  - it accepts real proofs of the current program;
  - it rejects a flipped digest byte and another epoch's digest;
  - 189 proofs were accepted on the live network.
- **Gas:** about 277k for verification and 108k for the proof's calldata; about 0.81 M per submission.

**To reduce it.** Audit it together with the output encoding of risk 1.

### 4. Proving cost grows as the chain matures

**TL;DR.** Every demo number comes from a brand-new chain with tiny state trees. As the trees fill,
each transaction needs more hashing to prove its state changes. After a year at 1 TPS a transaction
costs about 35-40% more to prove _(est.)_, enough to push one RTX 5090 past the 72-second target at
1 TPS. After that the growth is slow: each doubling of the chain adds about 2%.

**Details.**

- **Why it grows.** Each tree read and write is checked against the tree's root. Touching a leaf at a
  scattered position costs about log2(index range / leaves touched in the proof) hashes to check, and
  as many again when a block writes it. New leaves are appended next to each other and stay cheap.
- **The scattered touches:**
  - the "low leaf" each new nullifier updates;
  - public storage reads and writes;
  - each transaction's anchor block in the archive.
- **Why it grows faster than the transaction count suggests.** Each transaction's nullifiers and note
  hashes are padded to a 64-slot subtree, so those trees' index range grows by 64 slots per
  transaction. Mainnet's world-state snapshot fits this: it stores about 5 tree nodes per real
  nullifier, against about 2 per leaf in the public data tree, which is not padded.
- **The fixtures** had a nullifier tree of 1,216 slots (2^10). After a year at 1 TPS it would have
  2^31.

The model's assumptions:

- checkpoint proofs at 1 TPS, 10 blocks per checkpoint;
- per transaction: 2 new nullifiers, 1 storage write, 2 storage reads, 1 new storage slot.

The low end of each range scales the model to the 32-transaction fixture's measured hashing (the
unscaled model gave 1.8 times as much); the high end doesn't.

| Chain age         | Nullifier tree index range | Extra steps per transaction _(est.)_ | Tree hashing, share of a transaction's cost |
| ----------------- | -------------------------- | ------------------------------------ | ------------------------------------------- |
| Fresh (the demo)  | 2^10                       | 0                                    | about 20%                                   |
| 1 year at 0.1 TPS | 2^27.6                     | +0.8-1.4 M                           |                                             |
| 1 year at 1 TPS   | 2^31                       | +1.0-1.7 M                           | about 35-45%                                |
| 3 years at 1 TPS  | 2^32.5                     | +1.05-1.9 M                          |                                             |
| 10 years at 1 TPS | 2^34                       | +1.15-2.1 M                          |                                             |

- **Effect on a checkpoint at 1 TPS:** 250-360 M steps fresh, 320-480 M after a year _(est.)_.
  - One RTX 5090: 52-54 s becomes 64-92 s _(est.)_.
  - Two RTX 5090s: 40-58 s _(est.)_.
  - The upper half of the range also passes the RTX 5090's limit for building the memory witness on the
    GPU (risk 6).
- **At 0.1 TPS it barely matters:** the fixed IPA check dominates (80-100 M steps, 21-24 s on an RTX
  5090).
- **The growth is logarithmic.** Nearly all of it is the jump from a toy tree to any real size; each
  later doubling of the chain adds 0.05-0.1 M steps per transaction.

**To reduce it.**

- **Measure it:** build an epoch fixture against a world state pre-grown to a 2^31 index range, and
  prove it. Nothing in the proving setup changes.
- **Plan hardware** on the mature numbers, not the demo's.

### 5. A late proof prunes the chain

**TL;DR.** In v6, provers have 38 minutes or more to submit an epoch proof. Turbo's checkpoint proofs are
due about 72 seconds after the checkpoint. Any hiccup (a crash, a slow machine, a slow L1 block) can
miss the deadline, and a miss prunes the chain and can lose users' transactions. A grace period helps
with restarts, not with a failed machine.

**To reduce it.** Settle the deadline policy: the options are a grace period of about 2 checkpoints,
or keeping the prune deadline at the epoch level and using checkpoint proofs for faster finality only.
Then add a hot spare or a second prover, and alerting on proof latency.

### 6. Memory and GPU memory set hard limits

**TL;DR.** How much memory the prover needs grows with the size of what it proves, and nothing guards
against running out. Too little RAM kills the proof. Too little GPU memory sends part of the work to a
much slower path. Below about 300 M steps per proof, an RTX 5090 machine with 64-128 GB of RAM is safe;
at about 2 G steps a single proof cannot run at all.

**Details** ([ZISK_MEM_FINDINGS.md](ZISK_MEM_FINDINGS.md)).

- **Host RAM**, one GPU, with the ZisK zkVM's fast assembly emulator:
  - about 23 GB fixed + 45 bytes per step;
  - plus about 8 GB when the memory witness falls back to the CPU;
  - plus about 8 GB per extra GPU in one process;
  - one process per GPU costs n × (23 GB + 37 bytes per step), because each process re-runs the whole
    program.
  - Measured: 46.5-48.7 GB on one RTX 5090 at 260 M steps.
  - Nothing sizes host RAM ahead of time: running out ends in an out-of-memory kill.
- **`/dev/shm`** holds the emulator's trace streams, about 26 bytes per step (8.5 GB at 260 M). If it is
  full, the writer is killed (SIGBUS). Files from a killed run stay and count against the machine's
  memory until deleted (42.8 GB once).

The limits, by steps per proof:

| Limit                                                                                                               | What happens                                                                                                                                                            |
| ------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The GPU needs about 21 GB free                                                                                      | The prover fails at startup (a 20 GB card did)                                                                                                                          |
| The GPU's area for building the memory witness: about 240 M steps on 24 and 48 GB cards, about 360 M on an RTX 5090 | That work falls back to the CPU: +8 GB of RAM and about +8-12 s at 260 M steps on an A40 _(est.)_                                                                       |
| About 2.2-2.4 G steps                                                                                               | A trace stream reaches its 32 GB cap and the proof fails                                                                                                                |
| Far past the GPU area (an old 1.78 G-step program)                                                                  | The fast emulator ran out of memory at 92 GB. Only the slow emulator in the zkVM's low-memory mode finished: 889 s, with the GPU 6% busy for a 326 s stretch on the CPU |

| Load (mature chain)      | Minimum RAM | Recommended RAM | GPU                                      |
| ------------------------ | ----------- | --------------- | ---------------------------------------- |
| 0.1 TPS (80-100 M steps) | 48 GB       | 64 GB           | 24 GB or more                            |
| 1 TPS (320-480 M steps)  | 64 GB       | 128 GB          | 32 GB (RTX 5090 class), two for headroom |

**To reduce it.** Have the sequencer enforce a step budget per checkpoint (about 300 M on an RTX 5090),
publish the table above as the prover spec, and alert on steps per proof.

### 7. A prover becomes a reserved, always-on GPU machine

**TL;DR.** Today a prover at low TPS can run on one ordinary 16-32-core server. Turbo needs a machine
with a recent NVIDIA GPU (an RTX 5090 or better for 1 TPS) reserved for Aztec around the clock, even
when there is nothing to prove. The cost is similar or lower, but the hardware is rarer and more
specific.

**Details.**

- **The reservation is real.** A ZisK zkVM worker sizes its GPU buffer to the card's free memory at startup
  and keeps it, and its 23 GB of fixed RAM, for as long as it runs.
- **Empty checkpoints still need proofs:** 7.4 s on an RTX 5090, 20 s on a 3090.
- **Requirements:**
  - NVIDIA only (Ampere, Ada or Blackwell) with 24 GB or more;
  - CUDA 12.8 or newer with a matching driver;
  - Ubuntu 24.04 (glibc 2.39);
  - 100 GB of disk;
  - 11.2 GB of keys to download on each new machine.
- **Availability:** on 22 November RunPod listed the RTX 5090, 3090, A5000 and A6000 and the H100 as out
  of capacity. A 20 GB card cannot run the prover at all.

**To reduce it.** Publish a hardware spec with the table of risk 6; test more GPU models and cloud
providers; ship the keys in machine images so a new prover does not download them.

### 8. We don't own the zkVM stack

**TL;DR.** When the zkVM misbehaves, we can only diagnose it from the outside and work around it. We
have never rebuilt or patched it ourselves, and fixes depend on the ZisK zkVM team's schedule.

**Details.**

- **We have never built the ZisK zkVM from source.** The GPU build needs the CUDA 12.9 toolkit, and its build
  time is unknown. We run its release binaries.
- **The multi-GPU bug was found by reading the zkVM's prover internals.** Some hosts corrupt direct
  GPU-to-GPU copies, and the proof then fails. We worked around it with a library preloaded into the
  prover that hides direct GPU access; we did not patch the zkVM, and the bug is not yet reported upstream.
  The zkVM's own nightly tests run on GPU pairs that probably never take that path.
- **Other limits found in the ZisK zkVM:**
  - feeding input into a proof that has already started fails after a hard-coded 10 s timeout;
  - its coordinator has no authentication or TLS, and its worker port listens on every interface
    whatever the configuration says.

**To reduce it.**

- Build the ZisK zkVM from source in our CI, so we can patch it when we must.
- Report the issues we found.
- Agree a support channel with the ZisK zkVM team.
- Keep one engineer who knows its prover (proofman) well.

### 9. Redeploying on another zkVM would be slower and larger

**TL;DR.** There is no live fallback. If we ever had to redeploy on another zkVM (because the ZisK zkVM becomes
unavailable, insecure or slower), the one we measured, SP1, is 4-7 times slower on the same GPU, and it
would need a port and a multi-GPU design to keep 1 TPS. Even a twofold slowdown in the ZisK zkVM would use up
the headroom of two RTX 5090s on a mature chain.

**Details** (the SP1 zkVM 6.10.0 against the ZisK zkVM 1.4.0-alpha).

- **Program size:** the same epoch takes 2.1-3.3 times as many SP1 cycles as ZisK zkVM steps.
- **Speed on the same RTX 3090:**
  - SP1 took 610 s for a compressed proof (673 M cycles);
  - the ZisK zkVM took 148.5 s with its slow emulator, and would take about 90 s with its fast one _(est.)_;
  - so SP1 is 4-7 times slower.
- **SP1's final PLONK wrap runs on the CPU:** 553 s, 7 times the 72-second window.
- **What doesn't exist:**
  - an SP1 version of the current epoch program (an earlier version of it ran in SP1);
  - SP1 measurements on an RTX 5090.
- **What does exist:** an SP1 adapter for L1, about 310k gas.
- **Estimate:** 1 TPS on a mature chain would need about 4-8 RTX 5090s per checkpoint, split-then-
  aggregate (risk 12) and a GPU wrap _(est.)_.

**To reduce it.**

- Keep the shared code building for SP1 in CI.
- Port the epoch program to SP1 once and measure it on a GPU, to know the real cost.
- Design split-then-aggregate early, so GPUs can be added when needed.

### 10. Provers will need support

**TL;DR.** Getting proofs out reliably on rented GPU machines took many fixes for problems that had
nothing to do with our code. External provers will hit the same ones, and will need tooling,
documentation and someone to ask.

**Details.** Each of these has a workaround in our scripts (`aztec-rs/scripts/zisk_runpod.sh`):

| Problem                                                   | Effect                                | Workaround                                                                          |
| --------------------------------------------------------- | ------------------------------------- | ----------------------------------------------------------------------------------- |
| Corrupted direct GPU-to-GPU copies (2× A40 hosts)         | every multi-GPU proof fails           | preloaded library that hides direct GPU access; `cuda_peer_check.py` to test a host |
| Open MPI probing for an X11 display (vast.ai)             | 241 s stall at every prover start     | `HWLOC_COMPONENTS=-gl`                                                              |
| Transparent huge pages on a fragmented host               | 61-110 s to allocate memory per proof | disable them for the prover                                                         |
| 8 MB locked-memory limit on the pods                      | the fast emulator cannot start        | `--unlock-mapped-memory`                                                            |
| Files left in `/dev/shm` after a killed run               | up to 42.8 GB of memory held          | delete them after a kill                                                            |
| The console's RAM figure isn't the container's real limit | unexpected out-of-memory kills        | read the real limit before proving                                                  |
| The zkVM's coordinator forgets set-up programs on restart | proofs fail until setup runs again    | run setup again (not automated yet)                                                 |

Not explained yet: 6 GB of shared memory used before any proof, and whether memory grows over many
proofs (+1.7 GB over four, too few to tell).

**To reduce it.** Ship our tooling as the reference prover setup, with a runbook, a host check
(GPU copies, memory limits, `/dev/shm` size) and a support channel.

### 11. A proof per checkpoint costs about 10 times more L1 gas per hour

**TL;DR.** Each Turbo proof costs about a third of a v6 epoch proof's L1 gas. But sending one every
72 seconds, instead of one per epoch of about 38 minutes, means about 10 times more L1 gas per hour.

**Details.**

- Turbo: 0.81 M gas × 50 proofs per hour ≈ 40 M gas per hour.
- v6: 2.6 M gas per 38.4-minute epoch ≈ 4 M gas per hour.
- At a gas price of 1 gwei, that is 0.04 ETH per hour against 0.004.

**To reduce it.** If the hourly L1 cost ever matters more than checkpoint finality on L1, submit one
proof for several checkpoints; finality then comes every few checkpoints instead.

### 12. Going past about 1 TPS needs a design that isn't built

**TL;DR.** At 1 TPS or less, one proof per checkpoint on one or two GPUs works. Well beyond that, a single
proof hits hard limits, and the work must be split across many GPUs and recombined. That is also what
a redeploy on a slower zkVM would need.

**Details.**

- **The limits of a single proof:**
  - the GPU's memory-witness area (about 300-360 M steps);
  - the 32 GB trace-stream cap (about 2.2 G steps);
  - host RAM;
  - the emulation itself, which runs sequentially at 40-120 million steps per second (25-80 s for
    3 G steps).
  - the zkVM's own distributed mode does not help: every worker re-runs the whole program.
- **What exists:**
  - a program that verifies a pilfflonk proof costs 0.3 M steps
    ([ZISK_RECURSION_REPORT.md](ZISK_RECURSION_REPORT.md));
  - the IPA check (about 45 M steps) can move into the aggregator, so the parts don't pay it;
  - the input builder already makes an input per checkpoint.
- **What is missing:**
  - splitting a checkpoint into parts that pass state between them;
  - the aggregator program;
  - a scheduler.

**To reduce it.** Not needed for launch at 1 TPS or less. Keep the design open, so the program's state
can be split at block boundaries later. A design more similar to a rollup architecture might help.
