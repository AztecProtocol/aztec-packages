# Blobs in the epoch program: report

Results of `BLOBS_PLAN.md`, 2026-11-20. The conclusion and the numbers come first. After them come
each milestone, what changed from the plan, and what the numbers say about the plan's section 9.

## Status

| Milestone | State |
| --- | --- |
| 1. BLS12-381 arithmetic and the evaluation, with a cost check | done |
| 2. The scheme natively, with the host step | done |
| 3. The blob fields from the transactions | done; equal to the node's, field for field, on both fixtures |
| 4. In the epoch program | done; L1's check passes on the fixture with the published commitments |
| 5. In the guests, measured, profiled | done; three fixes from the measurements halve the blob work on 32 txs |
| 6. Report | this file |

All commits are local, on `fc/avm-sim-rs`, none pushed:

| Commit | |
| --- | --- |
| `eaff43de09` | feat: BLS12-381's scalar field |
| `15152a8881` | feat: BLS12-381's base field and G1, with the zkVMs' precompiles |
| `876328fe41` | feat: the roots of unity and the barycentric evaluation of blobs |
| `081b7c361a` | chore: the blob constants among the generated protocol constants |
| `4da031f815` | feat: the blob opening scheme: Keccak data chain, per-checkpoint challenges, D and E, and `blobs_hash` |
| `da118e665d` | feat: the host's KZG commitments and proofs with c-kzg, and L1's check of D and E |
| `1ef997530b` | feat: the blob encoding of transactions and blocks |
| `9067d0e934` | feat: each checkpoint's blob data from its transactions' effects and its blocks' end data |
| `8a7880615e` | feat: the epoch fixture records each checkpoint's header, blob fields and versioned blob hashes, and each tx's contract class log |
| `aaf566c2be` | style: rustfmt the transaction effects |
| `208597dba3` | test: the epoch fixture regenerated with checkpoint headers, blob fields and versioned blob hashes |
| `40771e8b78` | feat: the epoch program opens the checkpoints' blobs and computes their header hashes; the output's D and E |
| `893c04e722` | perf: the checkpoint header reuses the block header hashes the archive took |
| `0373ab537b` | perf: BLS12-381 points added and doubled in place, which the MSM uses |
| `5eab86019d` | perf: the blob data chain hashes each block's fields in one Keccak update |
| `9652eaad05` | feat: the ZisK and SP1 epoch programs open the blobs with the BLS12-381 precompiles |
| `e0e93d7f54` | test: checkpoint headers of several blocks, and the empty one, against TypeScript's |

**Fixtures.** Both fixtures were regenerated. The end-to-end test is not deterministic, so they
hold new transactions of the same shape as before:

- **`testdata/epoch`** (committed): 4 txs, 2 checkpoints of one block each.
- **`corpus/epoch-32`** (not committed): 32 txs. It was regenerated with
  `gen_epoch_fixture.sh -b 2 -t 16 -o corpus/epoch-32`. I ran the end-to-end step by hand to keep
  it apart from my edits, then the rest with `-r corpus/epoch-32-raw`.
- **The previous 32-tx fixture**, uncommitted, is in the scratchpad:
  `/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/2b0ccc47-7b54-47f8-a736-0d51c102f4a4/scratchpad/epoch-32-old`.

## Conclusion

- **The epoch program now builds every checkpoint's blob data and proves that L1's blobs hold
  it.**
  - It builds the blob fields from its own transactions' effects and blocks. They equal the
    node's `toBlobFields()`, field for field, on both fixtures (158 and 1,523 fields).
  - It hashes the fields with Keccak, evaluates each blob at a per-checkpoint challenge, and folds
    the checkpoints into D and E.
  - It computes each checkpoint header hash. They equal the node's, and the versioned hashes
    computed from the commitments equal those in L1's `CheckpointProposed` event.
  - On the fixture, c-kzg's `verify_kzg_proof(D, 0, 0, E)` passes with the commitments to the
    node's own blob fields.
  - Commitments and proofs made for blob fields that differ in one field from the program's data
    fail that check. This holds on synthetic data and on the real fixture.
  - ZisK and SP1 commit the native digest.
- **The blob work is about 1% of the epoch.**
  - ZisK, thin LTO, `--no-dma`: 0.84 M steps of 60.7 M for 32 txs (1.4%), 0.29 M of 15.5 M for 4
    txs (1.9%).
  - SP1: 0.93 M cycles of 109.7 M (0.8%), and 0.30 M of 30.5 M (1.0%).
  - This includes the encoding, Keccak, the evaluation, the MSMs and the header hash.
- **A blob field costs about 400 ZisK steps.**
  - The parts: about 208 for the evaluation, 107 for Keccak and 84 for building the field.
  - Each checkpoint adds about 115 k steps, mostly the two MSMs (about 86 k).
  - A private-only transfer has 61 or 114 fields (about 34 k steps); a public transfer has 10
    (about 4 k).
  - The plan's estimate was "a few hundred steps per field".
- **Keccak instead of the Poseidon2 sponge saves almost all the hashing.**
  - Absorbing the 32-tx epoch's 1,523 fields once with Poseidon2 would take 508 permutations,
    about 5.3 M steps. The Keccak chain takes 0.16 M, 33 times less.
  - All the blob work together costs 16% of that sponge alone.
  - The circuits absorb the fields twice.
- **Three fixes from the measurements halved the blob work** (32 txs: 1.73 M → 0.84 M steps, thin):
  - the checkpoint header no longer rehashes the block headers: 8 Poseidon2 permutations per
    block, 87 k steps;
  - BLS12-381 points are added and doubled in place. A 96-byte point is copied with `memcpy`, and
    without DMA each copy costs tens of steps. This saved about 270 k steps per checkpoint;
  - each block's fields go to Keccak in one update, which saved 120 steps per field.
- **What is not done, as the plan decided:**
  - contract class log fields are an unchecked hint;
  - `sponge_blob_hash` and `tx_effects_tree_root` stay hints;
  - L1 is not changed;
  - the chained `alpha` is not reviewed.
- **Covered only by synthetic tests:** each fixture checkpoint has one block and one blob, so
  several blobs (3), several checkpoints (3), and checkpoint headers of several blocks (2–7) are
  not on the fixture.

## Numbers

ZisK steps with `--no-dma`, as in the earlier reports. The default build (fat LTO) gives the
totals; thin-LTO builds give the split. SP1 numbers are executor cycles. Every run's committed
digest equals the native run's.

| Epoch | txs | blob fields | ZisK steps (fat) | per tx | ZisK cost | SP1 cycles | per tx |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `testdata/epoch` | 4 | 158 | 15,158,678 | 3,789,669 | 2.13 G | 30,452,274 | 7,613,068 |
| `corpus/epoch-32` | 32 | 1,523 | 59,203,137 | 1,850,098 | 7.45 G | 109,700,717 | 3,428,147 |

These are new transactions, so the numbers do not compare one to one with
`WORLD_STATE_REPORT.md`. Those were 14.9 M and 58.2 M steps, and 30.3 M and 108.2 M cycles.

**The blob work.** To isolate it, I built four temporary variants (thin LTO) and reverted each
after measuring:

- without any blob work;
- without the Keccak chain;
- without the opening and the header hashes;
- without only the D and E fold.

| ZisK steps (thin, `--no-dma`) | 4 txs | 32 txs | per field | per checkpoint |
| --- | --- | --- | --- | --- |
| building the fields (tx effects, block end data) | 33,300 | 148,235 | 84 | ~10 k |
| Keccak data chain | 15,817 | 161,659 | 107 | – |
| challenges, evaluation, header hash, versioned hashes, point checks | 74,075 | 357,803 | 208 | ~21 k |
| D and E: one MSM over C, G, Q and one scalar multiplication | 169,179 | 175,449 | – | ~86 k |
| **all** | **292,371** (1.9% of 15.5 M) | **843,146** (1.4% of 60.7 M) | **~400** | **~115 k** |
| SP1 cycles, all | 302,878 (1.0%) | 925,087 (0.84%) | ~456 | ~115 k |

- **Where the per-checkpoint cost goes.** The 32-tx profile attributes about 340 k of the 358 k in
  the third row to the evaluation: `BlobPoint::new` computes the weights and `evaluate` sums them.
  The rest is the challenge hashes, the header's SHA-256, the commitments' on-curve checks and
  compression, and `blobs_hash`.
- **How large D and E are.** The fold makes about 710 point operations per checkpoint (1,009
  doublings and 404 additions for two). That is 255-bit scalars with shared doublings, plus the
  table of each point.
- **Before the three fixes,** the same work took 1,037,253 and 1,725,759 steps, and the first fat
  run 15,704,417 and 60,000,970.

**Per tx kind**, by attribution (the fixtures mix the kinds):

| Tx kind | blob fields | ZisK steps (~400 per field) |
| --- | --- | --- |
| private-only token transfer | 61, or 114 with more logs (84 on average in the 32-tx epoch) | ~34 k on average |
| public token transfer | 10 | ~4 k |

A private-only transfer has 2 note hashes, 3 nullifiers, the fee payer's balance write, and three
private logs of 16 fields each. A public transfer has 1 nullifier and 3 public data writes.

**Against the Poseidon2 sponge.** The sponge's cost here is the number of fields divided by 3,
times the 10,529 steps of a bare permutation:

| | 4 txs | 32 txs |
| --- | --- | --- |
| permutations to absorb the fields once | 54 | 508 |
| ZisK steps | 0.57 M | 5.35 M |
| the Keccak chain (Keccak-f calls) | 15.8 k (40) | 161.7 k (361) |
| all the blob work | 0.29 M | 0.84 M |

The circuits absorb the fields twice (tx base and checkpoint root). In SP1 a permutation costs
about 33 k cycles, so the sponge would be about 16.8 M cycles for 32 txs, against 0.93 M for all
the blob work.

**Precompiles** (32 txs):

| Precompile | Calls | Cost |
| --- | --- | --- |
| BLS12-381 additions and doublings | 404 + 1,009 | 2.7 M of ZisK's 7.45 G (1,920 each) |
| `arith256_mod` (the evaluation) | about 13.8 k | |
| `arith384_mod` (on-curve checks of the 4 hinted points) | 12 | |
| SHA-256 compressions (versioned hashes, `blobs_hash`, header hashes) | 16 | |

SP1 makes the same calls, as `BLS12381_ADD`, `BLS12381_DOUBLE`, `BLS12381_FP_MUL` and
`UINT256_MUL`.

**Milestone 1's cost check** used a temporary ZisK bench, thin LTO, with DMA:

| Operation | ZisK steps |
| --- | --- |
| full blob (4,096 fields) | 136 per field: 121 for the weights, 15 for the sum |
| 100-field blob | 220 per field |
| 8-point MSM, 248-bit scalars | 89 k (622 point operations, 143 each) |
| one scalar multiplication | 26 k |

**DMA.**

- Without DMA the epoch takes 33% more steps than with it: 16.03 M against 12.02 M, 4 txs, thin,
  before the in-place fix.
- With DMA, the fold cost 76 k steps per checkpoint before the fix, against 364 k without.
- After the fix, `--no-dma` costs about what DMA did.

**The host step.** `avm-sim epoch blobs corpus/epoch-32` (c-kzg 2.1.8, Ethereum's trusted setup)
takes 2.3 s, most of it running the fixture's transition natively.

## One MSM for D and E for the whole epoch

`9dd44b6b6c`.
- **Before:** each checkpoint's fold ran its own MSM over C, G and Q, and a scalar multiplication
  of Q. Each of the two had its own 255 doublings.
- **Change:** `alpha` does not depend on D, so the checkpoints' terms can wait for the end.
  - The fold now keeps each checkpoint's terms, with G's scalars summed into one.
  - `Accumulator::finish` sums D with one MSM over the whole epoch, and E with another, so the
    checkpoints share the doublings.
  - D, E and the digests are unchanged.
- **Where it matters:** on a complete epoch. `corpus/epoch-72` is one, made with
  `gen_epoch_fixture.sh -s`:
  - 32 checkpoints, each of one block, 8 of the blocks empty;
  - 72 txs.

ZisK `--no-dma` steps (thin LTO) and SP1 cycles. "Before" is `63d34b17fd`. Every run's digest
equals the native run's.

| Epoch | checkpoints | ZisK before | ZisK after | SP1 before | SP1 after |
| --- | --- | --- | --- | --- | --- |
| `corpus/epoch-32` | 2 | 57,922,874 | 57,878,869 (−44 k) | 107,684,541 | 107,640,367 (−44 k) |
| `corpus/epoch-72` | 32 | 164,439,425 | 163,072,027 (−1.37 M, −0.8%) | 344,096,131 | 342,700,369 (−1.40 M, −0.4%) |

- **Per checkpoint:** the saving is about 44 k steps. The D and E row of the table in "Numbers"
  goes from ~86 k per checkpoint to ~42 k.
- **What a checkpoint still costs:** about 73 k beyond its fields' ~400 steps each:
  - ~42 k, its share of the two MSMs;
  - ~21 k, its challenges, evaluation setup, header hash and point checks;
  - ~10 k, its block end data.

## Milestone 1: BLS12-381 and the evaluation

All of it is in `avm-sim-crypto/src/bls12_381/`.

- **The fields.** `Scalar` holds four limbs. It multiplies with `arith256_mod` in ZisK, SP1's
  `uint256_mulmod`, or arkworks' Montgomery multiplication. `mul_add` is one ZisK call. `Fp`
  holds six limbs. It multiplies with ZisK's `arith384_mod` or SP1's
  `syscall_bls12381_fp_mulmod`.
- **G1.**
  - Addition and doubling run on ZisK's `bls12_381_curve_add`/`_dbl` or SP1's
    `bls12381_add`/`_double`. The precompiles' exceptional cases are handled first: infinity,
    equal points and opposite points.
  - Without precompiles, the affine formulas of `affine.rs` run, as for BN254.
  - Other parts: the on-curve check, the zcash/EIP-4844 compression, and `MsmPoint`, so that
    `msm.rs`'s Straus MSM serves BLS12-381 too.
- **The roots.** `ROOTS` holds the 4096th roots of unity in bit-reversed order, computed at
  compile time by a `const fn` Montgomery multiplication.
- **The evaluation.** `BlobPoint` holds `z`, the factor `(z^4096 − 1)/4096` and the weights
  `ω_i/(z − ω_i)` for the used slots, shared by every blob of the checkpoint.
  - The weights come from the descent of Noir's `__compute_fracs`, pruned to the used slots: one
    inversion (advised, so a free call in ZisK) and about 2.5 multiplications per slot.
  - A `z` with `z^4096 = 1` is rejected.

**Tests:**

- the roots against three entries of Noir's `ROOTS`, and as the 4096th roots of unity in
  bit-reversed order;
- the weights against `ω_i/(z − ω_i)` computed directly, for counts of slots from 0 to 5,000;
- the evaluation against the interpolated polynomial, and against c-kzg's
  `compute_kzg_proof(blob, z).y` for a full blob, a 100-field one and the all-zero one;
- the fields, G1, the MSM and scalar multiplication against `ark-bls12-381`, the infinity cases
  included;
- compression against arkworks' and against blob-lib's commitments;
- points off the curve, or with non-canonical coordinates, are rejected.

**The precompiles' exceptional cases in the guest.** A temporary ZisK binary checked them:

- `P + P`, `P + (−P)`, `O + P`, `P + O` and `2·O`;
- MSMs whose terms cancel, and an MSM with the point at infinity;
- an off-curve point.

All passed, and its `2P` equals the native one. SP1 was not run on them.

## Milestone 2: the scheme

- **`avm-sim-epoch/src/blobs.rs`** holds the scheme of the plan's section 5:
  - `DataChain`: `h_b`, then `F` with the end marker;
  - `Challenges`: `z`, the `y_l` and `gamma`;
  - `Accumulator::fold`: `alpha`, D and E, in one function with a narrow interface, so that the
    fallback of the plan's section 10 can replace it alone;
  - `versioned_hash`, `blobs_hash`, `sha256_to_field`.
- **`K31`** is the first 31 bytes, as `sha256ToField` takes them.
- **The tags** are bytes 1 to 5 (block, checkpoint, z, gamma, alpha).

**The host step** is a new crate, `avm-sim-kzg`, which no guest links:

- `commitments` and `proof` call c-kzg 2.1.8 and decompress with arkworks;
- `open(published, data)` makes the commitments to the published blobs, and
  `Q = Σ gamma^l π_l` at the program's `z`, with the program's `gamma`;
- `verify(D, E)` is `verify_kzg_proof(D, 0, 0, E)`;
- `fixture_openings` and `write_fixture_openings` make a fixture's `blobs.json`.

**Tests** (`avm-sim-kzg/tests/opening.rs`, all pass):

- one checkpoint with one blob, one with three blobs, and three checkpoints: the final check
  passes;
- blobs that differ from the data in one field fail. The field is checked at slots 0 and 4,095,
  the first slot of the second blob, and the last field, alone and after another checkpoint;
- a wrong Q, Q at infinity, and two commitments swapped all fail;
- D and E of different sets of checkpoints fail;
- commitments and `blobs_hash` equal blob-lib's (`getBlobsPerL1Block`, `computeBlobsHash`) for
  one blob and for two, from a TypeScript run.

**A checkpoint left out passes the pairing**, against what the plan expected. Each honest
checkpoint adds a zero term to `D − sE`, so leaving one out entirely still gives a valid pair. What
binds the set of checkpoints is the output's checkpoint header hashes, which L1 must have. The
test checks this, and checks that D and E of different sets fail.

## Milestone 3: the blob fields

- **`avm-sim-epoch/src/blob_data.rs`** holds the encoding:
  - the tx start marker;
  - a tx's sections (`TxEffect::write`);
  - the block end marker and state field (`block_end_fields`);
  - the L2-to-L1 message hash;
  - `locate`, host only, which names the section of a field for mismatch reports.
- **`state.rs`** builds each tx's effect as it runs and feeds a `DataChain` per checkpoint:
  - **a private-only tx** takes its effects from the kernel. Its fee and its fee payer's balance
    write come from the world-state transition;
  - **a public tx** takes its effects from the simulation. Its private logs and contract class log
    come from the kernel: the non-revertible half, plus the revertible half if the tx did not
    revert.
- **New kernel accessors:** private logs, contract class log hashes, and L2-to-L1 messages for
  both halves.
- **Contract class log fields** are a hint per tx: `Block::contract_class_logs`, holding the index
  of the tx in the block and the fields.
  - The first `length` fields go into the blob, `length` being the kernel's.
  - The hint is unchecked, and marked so in `input.rs`.
  - A log without a hint, or a hint without a log, is rejected.
- **The fixture test** now records, per checkpoint, the full header, the node's blob fields
  (through the archiver's `Checkpoint`), and the versioned hashes from L1's `CheckpointProposed`
  event. The automine test publishes its blobs to anvil. Per tx it records the class log's fields
  when there is one; the fixtures have none.

**Tests:**

- **Field for field.** Each checkpoint's computed fields equal the node's on both fixtures
  (`the_blob_fields_are_the_nodes`). The loader reports a mismatch with the section of the first
  differing field.
- **The blob sponge,** an extra check: the Poseidon2 blob sponge over the computed fields equals
  each node block header's `sponge_blob_hash`. It needs no node blob fields, so it also checked
  the encoding on the previous fixtures before regeneration, both of them.
- **Unit tests:**
  - the tx start marker and the block end fields, bit by bit;
  - the message hash's byte layout;
  - a synthetic private-only tx whose private log and class log land in place with their lengths,
    and is rejected when the class log has no hint;
  - a reverted public tx, which drops its revertible private logs.

## Milestone 4: in the epoch program

- **`lib.rs`** opens each checkpoint after the transition:
  - it checks the hinted points: canonical coordinates on the curve, no subgroup check, as the
    plan says;
  - it derives the challenges, folds the checkpoint into D and E, and builds the checkpoint
    header (`checkpoint.rs`).
- **The checkpoint header:**
  - The last archive root comes from the first block.
  - `block_headers_hash` is Noir's unbalanced Poseidon2 tree of the block header hashes.
  - `blobs_hash` is computed from the commitments.
  - The slot, timestamp, coinbase, fee recipient and gas fees come from the blocks, which must
    share them, as the block merges require. The coinbase must fit 160 bits.
  - The total mana used and the fees are summed over the blocks.
  - `inbox_rolling_hash` and `epoch_out_hash` are hints.
- **The output:**
  - `checkpoint_header_hashes` and `fees` are computed.
  - `out_hash` and `end_inbox_rolling_hash` are the last checkpoint header's two hints, bound to
    L1 by its hash.
  - The blob accumulator (`blob_commitments_hash`, `z`, `y`, `c`) is replaced by D and E, 48
    bytes each, appended to the encoding. `output.rs`'s table says how each field is obtained.
- **The input** is at `FORMAT_VERSION` 4:
  - per checkpoint: the commitments, the proof, and the two header hints;
  - the hints left at the epoch level: the previous archive root and the previous inbox rolling
    hash.
- **CLI and generator.** `avm-sim epoch blobs <dir>` writes `blobs.json`, and
  `gen_epoch_fixture.sh` calls it last. `avm-sim epoch run` prints each checkpoint's blob fields,
  blobs, `z` and `h_b`, D and E, and L1's verdict.

**Tests on the fixture** (`avm-sim-tests/tests/epoch.rs`, 19 tests, all pass):

- the checkpoint header hashes, `blobs_hash`, `block_headers_hash`, the fees, the out hash and the
  end inbox hash equal the node's;
- the versioned hashes equal L1's;
- L1's check passes;
- commitments and Q made for blob fields that differ in one field from the program's data fail
  L1's check, in either checkpoint;
- a commitment or a proof off the curve, and one commitment too many, are rejected;
- a changed inbox or out hash hint changes that checkpoint's header hash, which L1 would not have.

## Milestone 5: the guests

- **Guest code.** The ZisK and SP1 epoch programs needed no code change, only their lockfiles
  (`ark-bls12-381`) and their documentation.
- **Checks.**
  - `zisk.sh check` and `sp1.sh check` pass.
  - So do `cargo test --release` (32 test binaries) and `check_embedded.sh`'s RISC-V builds.
  - `check_embedded.sh`'s feature guard fails on `serde_core`'s `std`, which `serde_json` enables
    in the host crates. It already failed before this plan's first commit.
- **The fixes.**
  - The ZisK profile (thin LTO, line tables) showed no blob function among the large ones.
  - The variants showed the opening cost about 0.5 M steps per checkpoint, which led to the fixes
    above.
  - One more idea was tried and dropped: the weights' sums left unreduced for the multiplication,
    as `Fr::mul_sum` does. It changed nothing (+3.7 k steps), so the reduction is not the
    evaluation's cost.

## What changed from the plan

- **Library versions.** `ark-bls12-381` 0.6, not 0.5: the workspace's arkworks is 0.6.
- **Where the host step lives.** It is in a new crate, `avm-sim-kzg`, not in `avm-sim-cli` or
  `avm-sim-tests`, because both need it. c-kzg built without trouble, so the TypeScript fallback
  was not needed.
- **The weights.** Noir's root-of-unity descent, pruned, computes the weights in place of
  Montgomery batch inversion: about 2.5 multiplications per slot instead of 4.
- **Fewer hints.**
  - `out_hash` and `end_inbox_rolling_hash` come from the last checkpoint header, two hints fewer.
  - The fees and coinbase are computed.
  - The checkpoint's hinted `header_hash`, `coinbase` and `fees` are gone.
- **Checks the plan did not list:** the blocks of a checkpoint must share their checkpoint-wide
  values, and the computed fields are also checked against the node's blob sponge hashes.
- **A checkpoint left out passes the pairing.** The test was changed accordingly (milestone 2).
- **The fixture records L1's versioned hashes,** since the automine test publishes blobs to
  anvil.
- **The input format** went from 2 to 3 (class log hints) to 4 (blob and header hints).
- **Measurement.**
  - The split comes from variant builds as well as the profile; the profile alone could not
    attribute the copies and Keccak calls.
  - The numbers use `--no-dma`, as `WORLD_STATE_REPORT.md` did.
- **Order of commits.** The regenerated fixture is committed before the program change, and its
  `blobs.json` with it, so that each commit's tests pass.

## Risks, as they stand

- **The chained `alpha`** is unreviewed. `Accumulator::fold` is the only function the plan's
  fallback (one `r` after the last checkpoint) would replace.
- **Dropping `blob_commitments_hash`** depends on the checkpoint header hashes in the output and on
  L1 checking `blobsHash` at propose. On the fixture, the computed header hashes equal those L1
  stored.
- **The computed fields differ from the node's:** they do not, on either fixture.
- **The precompiles' exceptional cases:** handled, tested natively, and run once in ZisK, not in
  SP1.
- **One block and one blob per fixture checkpoint:** several blocks and blobs are tested only on
  synthetic data. That covers three blobs, three checkpoints, a two-block chain, and checkpoint
  headers of 2 to 7 blocks against TypeScript.

## What the numbers say about section 9

1. **`sponge_blob_hash` → `h_b`.** It costs nothing more: the program computes `h_b` already, and
   `avm-sim epoch run` prints it.
2. **`tx_effects_tree_root`.** Computing it as it is would take another Poseidon2 pass over every
   blob field, at ~3.5 k steps per field: about 5.3 M steps for the 32-tx epoch (9% of it).
   Keccak takes 107 steps per field. If its users can accept another leaf hash, it costs little.
3. **L1 and the node.**
   - L1: `validateBatchedBlob` with `(D, 0, 0, E)`, propose without `blobCommitmentsHash`, and the
     verifier of the digest.
   - The prover node and `blob-lib`: `z_k`, `Q_k` and the Keccak chain. `avm-sim-kzg::open` is the
     reference.
4. **Contract class logs.** Checking them is still the costly item: about 1,008 permutations
   (10.6–12.6 M steps) per publication, against about 400 steps per field for everything else in
   the blob.
5. **A denser encoding** would lower the guest's cost only in proportion to the fields: about 400
   steps per field, plus about 115 k per checkpoint that does not change. Its reason would be the
   data cost on L1, not the guest.
