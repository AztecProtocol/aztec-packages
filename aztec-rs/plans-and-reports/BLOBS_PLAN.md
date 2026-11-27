# Blobs in the epoch program: plan

A plan for an agent that takes over. It follows `EPOCH_PROGRAM_PLAN.md`, `EPOCH_PROGRAM_REPORT.md`
and `WORLD_STATE_PLAN.md`; read the two reports first (`EPOCH_PROGRAM_REPORT.md` and, once it
exists, `WORLD_STATE_REPORT.md`). This plan makes the epoch program build each checkpoint's blob
data from the transactions it ran, and prove that the blobs published on L1 hold exactly that
data.

## Contents

1. Where we are
2. The objective
3. Background: how blobs work today
4. What cannot change, and what does
5. The design
6. Decisions
7. What to do now (milestones 1 to 6)
8. Order of commits
9. What is done later
10. Risks
11. How to work in this repository

## 1. Where we are

- `avm-simulator-rs/` holds a Rust AVM simulator, a Honk verifier and the epoch program
  (`crates/avm-sim-epoch`), which runs natively and in ZisK and SP1. The epoch program verifies
  every tx's tx base proof and simulates the public txs.
- The world-state work (`WORLD_STATE_PLAN.md`) makes the program check and update the trees, build
  each block's header, append it to the archive and compute `new_archive_root`. **It is being
  executed by another agent while this plan is written.** See "Before you start" in section 7.
- **The program does nothing about blobs.** Its output carries a blob accumulator
  (`blob_commitments_hash`, `z`, `y`, `c`) and the checkpoint header hashes as unchecked hints
  (`crates/avm-sim-epoch/src/output.rs`). Nothing ties the tx effects to data published on L1.
- In the target architecture the tx base circuits only verify the Chonk proof. The block,
  checkpoint and root rollup circuits, which do the blob work today, are not used. The epoch
  program replaces them.

## 2. The objective

In the epoch program, for every checkpoint of the epoch:

- build the checkpoint's blob fields from the txs' effects, the blocks' end data and the end
  marker, equal to what the node publishes;
- hash them with Keccak, not with the Poseidon2 sponge;
- evaluate each blob over the BLS12-381 scalar field at a challenge derived from that hash and the
  blob commitments;
- fold the checkpoints into two BLS12-381 G1 points, D and E, such that one call of the L1
  point-evaluation precompile on them proves every blob of the epoch;
- bind the commitments to L1 through the checkpoint header hash, computed in the guest.

The output's blob part becomes computed. The measure of success: the fixture's D and E pass a KZG
verification against the real commitments, a changed blob field makes it fail, and the cost per
blob field in the guest is reported.

## 3. Background: how blobs work today

### The data

A checkpoint's blob data is one array of BN254 field elements, at most `BLOBS_PER_CHECKPOINT *
FIELDS_PER_BLOB` = 6 × 4096. In order:

- per block, per tx: a tx start marker (prefix, counts, revert code, number of fields), the tx
  hash, the transaction fee, then note hashes, nullifiers, L2-to-L1 message hashes, public data
  writes (slot and value), private logs (length and fields each), the flat public log payload, and
  contract class logs (address and fields);
- per block: 7 block-end fields (a marker with timestamp, block number and tx count; a field with
  the four trees' next free indices and the mana used; the last archive root; the four roots);
- once: the checkpoint end marker, which holds the total field count.

The layouts are in `noir-projects/fnd/noir-protocol-circuits/crates/types/src/blob_data/`
(`sponge_blob.nr` has the tables; `tx_blob_data.nr`, `block_blob_data.nr`,
`checkpoint_blob_data.nr`, `tx_effect.nr`) and in TypeScript in
`labs/yarn-project/blob-lib/src/encoding/`. Field `i` of the array goes to blob `i / 4096`, slot
`i % 4096`, as 32 big-endian bytes; unused slots are zero (`blob-lib/src/blob.ts`,
`blob_utils.ts::getBlobsPerL1Block`).

### The circuits

1. **Tx base** builds the tx effect (`rollup-lib/src/tx_base/components/
   {private,public}_tx_effect_builder.nr`) and absorbs its fields into a Poseidon2 sponge,
   `SpongeBlob`, chained across the txs and blocks of a checkpoint. It also hashes the same fields
   into a leaf of the block's tx effects tree.
2. **Block root** absorbs the block-end fields and puts the squeezed hash in the block header as
   `sponge_blob_hash`. `tx_effects_tree_root` goes in the header too.
3. **Checkpoint root** receives all blob fields as a hint and absorbs them again to check them
   against the chained sponge. It evaluates each blob at a challenge `z` with the barycentric
   formula over BLS12-381 Fr and folds the result into an accumulator
   (`crates/blob/src/blob_batching.nr`, `abis/blob_accumulator.nr`).
4. **Challenges are epoch-wide.** `z` is a Poseidon2 chain over every blob's
   `H(fields hash, C_i)`, and `gamma` a chain over every evaluation. Both are hinted into every
   checkpoint root and checked at the root rollup.

### L1

- **At propose** (`l1-contracts/src/core/libraries/rollup/BlobLib.sol`, `ProposeLib.sol`): the
  proposer sends the commitments; L1 checks each against `blobhash(i)`, requires the header's
  `blobsHash` to be the sha256 of the versioned hashes, and extends a sha256 chain
  `blobCommitmentsHash` stored per checkpoint.
- **At the epoch proof** (`EpochProofLib.sol`): `blobCommitmentsHash`, `z`, `y` and the batched
  commitment are public inputs of the root proof, and L1 makes one call of the point-evaluation
  precompile (address `0x0a`) with them and a KZG proof.

### PR #25869: one challenge per checkpoint

`https://github.com/AztecProtocol/aztec-packages/pull/25869` (read it with `gh pr view 25869 --repo
AztecProtocol/aztec-packages`; its description is a full specification with a soundness argument).
It is a proof of concept for the circuits, not merged. Its scheme:

- each checkpoint `k` gets its own `z_k` and `gamma_k`, computed from its own blobs, so nothing is
  hinted and nothing depends on later checkpoints;
- the prover supplies one KZG proof `Q_k` per checkpoint as a hint;
- a combiner `alpha_k` is chained through the checkpoints, and two G1 points are accumulated:
  `D_k = D_{k-1} + alpha_k (C_k - y_k G + z_k Q_k)` and `E_k = E_{k-1} + alpha_k Q_k`;
- L1 calls the precompile with `(commitment, z, y, proof) = (D, 0, 0, E)`, which checks
  `e(D, [1]_2) = e(E, [s]_2)`, and rejects any other `z` or `y`.

This plan uses that scheme with Keccak in place of Poseidon2. The PR says its soundness argument
for the chained `alpha` is the author's own and needs independent review; see section 10.

## 4. What cannot change, and what does

### Cannot change

- **The precompile is the only link between a proof and a blob's contents.** L1 only ever sees
  `sha256` versioned hashes of KZG commitments. So the guest must evaluate each blob polynomial
  over BLS12-381 Fr, at a challenge that depends on the data and on the commitments. The blob
  layout (4096 evaluations at the roots of unity in bit-reversed order) is EIP-4844's.
- **Blobs are bound to a checkpoint at propose,** because blob hashes are only visible in the
  transaction that carries them.
- **The block header hash stays Poseidon2.** It is the archive leaf that private circuits open.
- **Hashes computed in client circuits stay Poseidon2.** A contract class log's hash is in the
  kernel's output and the blob needs the log's fields. Checking the fields against that hash in
  the guest means hashing `CONTRACT_CLASS_LOG_SIZE_IN_FIELDS` (about 3,000) fields: about 1,000
  permutations, an estimated 12.6 M ZisK steps per class publication. That is too expensive, so
  **this plan does not check them** (see below and section 9).
- **The content of the blob.** Nodes rebuild blocks from it, so it carries the tx effects and the
  block-end data. This plan keeps the encoding exactly as it is.

### Changes

| Today | Why it was so | In the guest |
| --- | --- | --- |
| Poseidon2 sponge over all blob fields, absorbed twice | chained across circuits, then re-checked | one Keccak chain per block; fields absorbed once |
| `z`, `gamma` and the hashes of `y` in Poseidon2 over BN254 | the circuits' native hash | Keccak, truncated to 31 bytes |
| Epoch-wide `z` and `gamma`, hinted and checked at the end | one opening for the epoch | one `z_k`, `gamma_k` per checkpoint, computed; D and E accumulated (PR #25869) |
| `y` as 3 limbs, a commitment as fields of 31 and 17 bytes | public input encoding | raw bytes in the output |
| `blob_commitments_hash` chain as a public input | binds the hinted commitments to L1 | dropped; the commitments are bound through `blobs_hash` in the checkpoint header hash |
| Checkpoint header hash | computed in the checkpoint root | computed in the guest (it is a hint today) |

Not changed by this plan, on purpose:

- **`sponge_blob_hash` in the block header stays a hint.** Later it becomes the Keccak chain value
  this plan computes (section 9). Hinted, it costs nothing in the guest. The costly variant, never
  to be built, is the Poseidon2 sponge in the guest: about 4,200 steps per field.
- **`tx_effects_tree_root` stays Poseidon2 and stays a hint.**
- **Contract class log fields are an unchecked hint.** They go into the blob as given. Until they
  are checked, the program is not sound for txs that publish a class.

### Why Keccak, and what it saves

A Poseidon2 permutation is about 12,600 ZisK steps and absorbs 3 fields: about 4,200 steps per
blob field, per absorption. Keccak absorption measured 70 steps per 32-byte word in the Honk
verifier, plus one Keccak-f precompile call per 136 bytes. No L1 contract recomputes the data
hashes (L1 never sees blob data), so the choice is free. Use Keccak-256 wherever this plan says
"hash", except where sha256 is imposed: the versioned hash, `blobs_hash` and the checkpoint header
hash, which L1 computes.

## 5. The design

### Notation

- `K(...)`: Keccak-256 of the concatenation. Every use starts with its own one-byte domain tag;
  define the tags as constants in one place.
- `K31(...)`: the first 31 bytes of `K(...)`, read as a big-endian integer below 2^248. It fits
  both scalar fields without reduction. This is the truncation `sha256_to_field` uses; check
  `Hash.sol::sha256ToField` and the Noir `sha256_to_field` for the exact rule and copy it.
- A field or scalar is hashed as 32 big-endian bytes; a G1 point as its 48-byte compressed form
  (the EIP-4844 encoding: three flag bits, then x).
- `F` is the BLS12-381 scalar field, `G` the G1 generator, `omega_i` the 4096th roots of unity in
  bit-reversed order.

### Per block: the data chain

For the blocks `b = 1..B` of a checkpoint, with `h_0` = 32 zero bytes:

```
h_b = K(TAG_BLOCK || h_{b-1} || bytes of block b's blob fields)
```

Block `b`'s fields are its txs' blob data and its 7 block-end fields. The hash is fed as the txs
are processed. `h_b` is what `sponge_blob_hash` will hold later; this plan computes it and reports
it, and does not put it in the header.

### Per checkpoint

With `n` blobs, `n = ceil(N / 4096)` for `N` blob fields (the end marker included), commitments
`C_0..C_{n-1}` and the hinted proof `Q`:

```
F_k     = K(TAG_CHECKPOINT || h_B || end marker)
z_k     = K31(TAG_Z || F_k || C_0 || ... || C_{n-1})
y_l     = p_l(z_k)                                  for each blob l (barycentric, below)
gamma_k = K31(TAG_GAMMA || z_k || y_0 || ... || y_{n-1})
C_k     = sum_l gamma_k^l C_l          y_k = sum_l gamma_k^l y_l
alpha_k = K31(TAG_ALPHA || alpha_{k-1} || gamma_k || Q)          alpha_0 = 0
D_k     = D_{k-1} + alpha_k (C_k - y_k G + z_k Q)
E_k     = E_{k-1} + alpha_k Q                       D_0 = E_0 = the point at infinity
```

- `z_k` is one hash over all the checkpoint's commitments. The PR hashes one value per blob and
  chains them, which it inherited from the per-blob circuits; one hash binds the same things.
- `gamma_k` binds `z_k` (so the data and every commitment) and every evaluation. `alpha_k` binds
  `gamma_k`, the proof, and everything before it through `alpha_{k-1}`.
- The D update is one multi-scalar multiplication over `C_0..C_{n-1}, G, Q` with scalars
  `alpha_k gamma_k^l`, `-alpha_k y_k`, `alpha_k z_k`. The E update is one scalar multiplication.
- `Q` is `sum_l gamma_k^l pi_l`, where `pi_l` is the ordinary KZG proof of blob `l` at `z_k`. The
  host computes it (section 5, "The host"). The guest cannot check that it is the right proof;
  the pairing on L1 does.
- Keep this accumulation in one function with a narrow interface, so that the fallback of
  section 10 only replaces it.

### Evaluation

```
y_l = (z^4096 - 1) / 4096 * sum_{i < used_l} f_{l,i} * omega_i / (z - omega_i)
```

- A blob field is a BN254 field element, smaller than BLS12-381's scalar modulus, so it is the
  same integer in `F`: no conversion.
- Only the used slots are summed; zero slots contribute nothing.
- `w_i = omega_i / (z - omega_i)` depends on `z_k` only: compute it once per checkpoint for
  `i < min(N, 4096)` and reuse it for every blob of the checkpoint.
- The inverses: start with Montgomery batch inversion (3 multiplications per element and one
  exponentiation). If the profile shows them, hint them through the existing advice mechanism
  (`avm-sim-crypto/src/advice.rs`) and check each with one multiplication.
- Reject `z^4096 = 1` (a root of unity; negligible for a hash output, but the formula divides by
  zero there).
- `omega_i`: a constant table, 4096 entries in bit-reversed order. The root is
  `7^((r - 1) / 4096)`. The Noir table `crates/blob/src/config.nr::ROOTS` is the same table and
  can check it.

### Points

- Hinted points (`C_l`, `Q`) come as affine `x, y`. The guest checks each is on the curve and
  derives the 48-byte compressed form itself (the sign flag is `y > -y`); the compressed form is
  what is hashed. No square root in the guest.
- No subgroup check on hinted points, as in the circuits today and in the PR (its "Checks on
  hinted points" gives the argument: the precompile only accepts D and E in G1, and each
  commitment is bound to a real blob through its versioned hash).
- D and E are output compressed.

### Binding the commitments to L1

Per checkpoint:

```
versioned_hash_l = 0x01 || sha256(C_l)[1..32]
blobs_hash       = sha256_to_field(versioned_hash_0 || ... || versioned_hash_{n-1})
header_hash      = sha256_to_field(the checkpoint header's bytes, with this blobs_hash)
```

The header's layout is `types/src/abis/checkpoint_header.nr::to_be_bytes` (and
`ProposedHeaderLib.sol::hash`). L1 stores this hash at propose, after checking `blobsHash` against
the real blob hashes, and the epoch proof's output carries it. So a commitment that is not a
published blob's gives a header hash L1 does not have. This is why `blob_commitments_hash` is no
longer needed. It is a change to review with the protocol team (section 10).

The other header fields: take from what the program already computes whatever it can
(`last_archive_root`, the block header hashes for `block_headers_hash`, the globals, mana and fees
if the world-state work computes them) and hint the rest (`inbox_rolling_hash`, `epoch_out_hash`
at least). Say which in the report.

### The tx effects

- **Private-only tx:** note hashes, nullifiers, private logs and contract class log hashes from
  the kernel's output; L2-to-L1 messages hashed with sha256 as `compute_l2_to_l1_message_hash`
  does; the fee and the fee payer's balance write, which the world-state work computes; revert
  code 0. `private_tx_effect_builder.nr` is the reference.
- **Public tx:** the simulation's `PublicTxEffect` (`avm-sim-core/src/types.rs`) for the fee, note
  hashes, nullifiers, messages, public logs and public data writes; the revert code as 0 or 1;
  private logs and class log hashes from the kernel, without the revertible ones if the tx
  reverted. `public_tx_effect_builder.nr` is the reference.
- **Tx hash:** from the tx base's public inputs (`kernel.rs::tx_hash`), as today.
- **Contract class log fields:** a hint per tx that has one, used as given. The length and the
  contract address come from the kernel's log hash entry; the first `length` fields of the hint
  go into the blob. **Do not check the fields against the kernel's hash** (the check
  `private_tail_validator.nr::validate_contract_class_logs` does today); it is left for later.
  Mark the hint as unchecked where it is read and in the output's table of how each value is
  obtained.

### The host

A host-side step, in Rust, in a crate the guests do not link (`avm-sim-cli` or `avm-sim-tests`):

1. Run the same code natively to get each checkpoint's blob fields, `z_k` and `gamma_k`.
2. With a KZG library (`rust-eth-kzg`, the library behind the node's `@crate-crypto/node-eth-kzg`,
   or `c-kzg`): commitments from the blob bytes, and `pi_l` = the proof of blob `l` at `z_k`.
3. `Q = sum_l gamma_k^l pi_l`, with `ark-bls12-381`.
4. Write the commitments and `Q` into the program's input.
5. After the run, check the output with the library's `verify_kzg_proof(D, 0, 0, E)`. This stands
   in for the L1 precompile.

This keeps the new hashing out of TypeScript for now. If the KZG crates cannot be fetched or
built, compute the proofs in the fixture test with `blob-lib` (`Blob.evaluate`), which then needs
`z_k` in TypeScript; say so in the report.

### Input and output

- Input, per checkpoint: the commitments, `Q`, the hinted header fields. Per tx: the contract
  class log fields, when there are any.
- Output: `checkpoint_header_hashes` become computed. The 5 blob words (`blob_commitments_hash`,
  `z`, `y`, `c`) are replaced by D and E, 48 bytes each. The digest stays one Keccak-256 that a
  Solidity contract can rebuild with `abi.encodePacked`; update the table in `output.rs`.

## 6. Decisions

| Question | Decision |
| --- | --- |
| Hash for the data and the challenges | Keccak-256, truncated to 31 bytes for challenges. sha256 only where L1 imposes it. |
| Batching | PR #25869's: one `z_k`, `gamma_k` per checkpoint, chained `alpha_k`, D and E, precompile with `z = y = 0`. |
| Whole epochs | The program always proves one whole epoch. The chained scheme does not need that; the fallback of section 10 does. |
| Blob encoding | Unchanged, field for field. |
| `blob_commitments_hash` | Dropped. Commitments are bound through `blobs_hash` in the computed checkpoint header hash. |
| Checkpoint header hash | Computed in the guest; fields the program does not compute yet are hinted. |
| `sponge_blob_hash` | Stays a hint. The Keccak chain value is computed and reported, not used in the header. |
| `tx_effects_tree_root` | Stays Poseidon2, stays a hint. |
| Contract class logs | Fields hinted and not checked: the Poseidon2 check costs an estimated 12.6 M steps per publication. Later (section 9). |
| Hinted points | On-curve and canonical encoding. No subgroup check. |
| KZG proofs and the pairing check | On the host, in Rust. Never in a guest. |
| L1 contracts | Not changed in this plan. Section 9 lists what they need. |

## 7. What to do now

### Before you start

The world-state work may still be in progress, with uncommitted changes in `avm-sim-core`,
`avm-sim-epoch`, the scripts and the fixture.

- If `WORLD_STATE_REPORT.md` exists and `git status` shows no changes of someone else's: do the
  milestones in order.
- If not: do milestones 1 and 2 only. They touch `avm-sim-crypto`, new files, and `Cargo.toml`s.
  Do not edit, stage or revert a file that has changes you did not make. Then stop and report.

Milestones 3 to 5 need what the world-state work produces: each block's roots, next free indices
and header, the fee payer's balance write for private-only txs, and the larger fixture.

### Milestone 1: BLS12-381 arithmetic and the evaluation

In `avm-sim-crypto`, modelled on what is there for BN254 (`fr.rs`, `fq.rs`, `g1.rs`, `affine.rs`,
`msm.rs`, `zisk.rs`, `sp1.rs`, `build.rs`):

1. **The scalar field `F`** (255 bits). Multiplication through the 256-bit modular precompiles the
   crate already calls (`syscall_arith256_mod` in ZisK, `syscall_uint256_mulmod` in SP1), software
   elsewhere.
2. **The base field** (381 bits) and **G1**: addition and doubling through
   `syscall_bls12_381_curve_add` / `_dbl` and `syscall_arith384_mod` in ZisK (ziskos 1.4.0-alpha,
   `src/syscalls/`), `syscall_bls12381_add` / `_double` / `_fp_mulmod` in SP1 (sp1-lib 6.10.0).
   Read the syscalls' preconditions (finite, distinct, not opposite points) and handle the other
   cases, as `g1.rs` does. Then: the on-curve check, compression, scalar multiplication, and a
   small multi-scalar multiplication with shared doublings (at most 8 points, 248-bit scalars).
3. **The roots table and the barycentric evaluation** of section 5.
4. Native code may use `ark-bls12-381` (0.5, the version of the workspace's other arkworks
   crates). Tests compare the precompile-free paths against it.

Tests:

- the evaluation of a blob against the KZG library's `compute_kzg_proof(blob, z).y`, for a full
  blob, a short one and the all-zero one;
- the roots table against the Noir `ROOTS`;
- compression against the library's commitments; a point off the curve is rejected;
- scalar multiplication and the MSM against `ark-bls12-381`, including the infinity cases.

**Cost check, before going on.** A small ZisK guest run (thin LTO): evaluate one full blob and one
of 100 fields, one 8-point MSM, one scalar multiplication. Report steps per used field and per
point operation. Expected, by estimate only: a few hundred steps per field, and an MSM far below
one tx's cost. If a field costs more than about 500 steps, look at the profile before building on
it.

### Milestone 2: the scheme, natively

A module of its own (in `avm-sim-epoch`, or a small crate if that keeps the guests' dependencies
cleaner), taking plain field arrays:

1. The data chain, `F_k`, `z_k`, the evaluations, `gamma_k`, `alpha_k`, and the D and E
   accumulation of section 5, with the domain tags.
2. The versioned hashes and `blobs_hash`.
3. The host step of section 5: commitments, `Q`, and the final `verify_kzg_proof(D, 0, 0, E)`.

Tests, on synthetic field arrays (no fixture needed):

- one checkpoint with one blob; one with three blobs; three checkpoints: the final check passes;
- **the data availability property:** change one field after the commitments and proofs are made
  for the original data: the final check fails;
- a wrong `Q`, a swapped pair of commitments, a checkpoint left out: the final check fails;
- `blobs_hash` against `blob-lib`'s `computeBlobsHash` for the same commitments (a constant taken
  from a TypeScript run is enough).

The PR's reference model, `crates/blob/scripts/kzg_batch_fixtures.py` on its branch, shows the
same accumulation with Poseidon2; it is useful to read, not to run.

### Milestone 3: the blob fields from the transactions

1. **The encoding**, ported from the Noir files of section 3: the tx start marker, a tx's
   sections, the block-end fields, the checkpoint end marker.
2. **The tx effect** of each tx, private-only and public, as section 5 says. Add to `kernel.rs`
   the accessors this needs (private logs, contract class log hashes, L2-to-L1 messages, for both
   kernels and both halves of the public one).
3. **Contract class logs:** the hinted fields, placed in the blob without a check.
4. **Fixture additions** (`scripts/epoch_fixture.test.ts`): per checkpoint, the node's
   `checkpoint.toBlobFields()`, as the expected value for tests only; per tx, the contract class
   log fields if any; the full checkpoint header (the propose arguments or
   `aztecNode.getCheckpoint`). If the test publishes blobs to L1, also dump the versioned hashes
   from the `CheckpointProposed` event.

Tests:

- each checkpoint's computed fields equal the node's, field for field. This is the end-to-end
  check of the tx effects; on a mismatch, report the first differing field and which section it
  is in;
- a reverted public tx (the corpus has some; a synthetic kernel is fine) drops the revertible
  private logs;
- a contract class log: a synthetic one in a unit test, to show its fields land in the blob in
  the right place with the right length. A real class-publishing tx in the fixture is not needed.

### Milestone 4: in the epoch program

1. Per block, feed the data chain as the txs run and at the block's end. Per checkpoint, run the
   scheme of milestone 2 on the fields of milestone 3.
2. Compute the checkpoint header hash with the computed `blobs_hash`.
3. The output: D and E computed, `checkpoint_header_hashes` computed; remove the blob hints.
4. The host step produces the commitments and `Q` for the fixture; `gen_epoch_fixture.sh` or the
   CLI runs it, and the fixture stores its result.
5. CLI: `avm-sim epoch run` prints, per checkpoint, the number of blob fields and blobs, and each
   block's `h_b`.

Tests:

- on the fixture: `verify_kzg_proof(D, 0, 0, E)` passes with the commitments made from the node's
  own blob fields;
- each computed checkpoint header hash equals the node's (`fixture.json` has `headerHash`);
- if the versioned hashes from L1 were dumped, they equal the computed ones;
- the data availability property on the real fixture: make the commitments and `Q` from blob
  fields that differ in one field from what the program computes, and require the final check to
  fail. (Changing a kernel output instead would fail the tx base proof first.)
- rejected: a commitment off the curve, a hinted header field that changes the header hash.

### Milestone 5: in the guests, measured

1. The ZisK and SP1 epoch programs on the new input. Digests equal the native run's.
2. Measure (ZisK default build, SP1 cycles), on the fixtures the world-state work left:
   - steps per tx for the blob work, private-only and public, and the number of blob fields each
     kind of tx has;
   - the split: building the fields, Keccak, evaluation, the MSMs, the header hash;
   - the fixed cost per checkpoint;
   - for comparison, the estimated cost of the Poseidon2 sponge over the same fields (fields / 3
     permutations), so the report shows what the Keccak change saves.
3. One profile (`zisk.sh profile --thin-lto`). Fix what is cheap and obvious, one commit each.

### Milestone 6: the report

`BLOBS_REPORT.md` at the repository root, untracked, in the form of `EPOCH_PROGRAM_REPORT.md`:
status and commits, conclusion and numbers first, then each milestone, what changed from this
plan, and what the numbers say about section 9.

## 8. Order of commits

One change per commit, conventional commits, in roughly this order:

1. `feat`: BLS12-381's scalar field; `feat`: its base field and G1, with the precompiles.
2. `feat`: the roots table and the blob evaluation.
3. `feat`: the batching scheme and `blobs_hash`; `feat`: the host step with the KZG library.
4. `feat`: the blob encoding; `feat`: the tx effects.
5. `feat`: the fixture test's additions; `test`: the regenerated fixture.
6. `feat`: blobs and the checkpoint header hash in the epoch program; the output's D and E.
7. `feat`: the guests; `perf`: each fix from the profile.

## 9. What is done later

1. **`sponge_blob_hash` becomes `h_b`** (truncated to a field). A node-side change: the sequencer,
   the validators and the archiver compute it (`archiver/src/l1/data_retrieval.ts`,
   `blob-lib/src/hash.ts`). No Noir code reads the field, by a search of aztec-nr and the protocol
   contracts; confirm before changing. In the guest it then costs nothing more than this plan.
2. **`tx_effects_tree_root`.** Computing it as it is costs another Poseidon2 pass over every blob
   field (about 4,200 steps per field). Decide with its users whether its leaves can use another
   hash; it was designed for membership proofs in circuits.
3. **L1.** `BlobLib.validateBatchedBlob` as in the PR (length 192, `z = y = 0`); propose without
   the commitments in calldata and without `blobCommitmentsHash`; the verifier of the zkVM proof
   and the digest.
4. **The node and the prover:** computing `z_k`, `Q_k` and the blob inputs `(D, 0, 0, E)` in
   `blob-lib` and the prover node.
5. **Checking contract class logs.** Their fields are an unchecked hint after this plan. Checking
   them as the tx base does today (Poseidon2 over the whole fixed-size array against the kernel's
   hash, zeros after the length, minimal length) costs an estimated 12.6 M steps per publication,
   which is too expensive. Options to look at: the tx base circuit does the check and outputs a
   cheaper commitment to the fields, or the registry emits one. It belongs with the compact tx
   base output.
6. **A denser blob encoding.** In a zkVM, byte packing or compression of the blob data is
   affordable; it was not in circuits.
7. **The remaining hinted checkpoint header fields** (inbox, out hash), from the world-state
   plan's list.
8. **Review** of the two protocol changes this plan assumes: the chained `alpha`, and dropping
   `blob_commitments_hash`.

## 10. Risks

- **The chained `alpha`'s soundness argument is not reviewed.** The PR says so. The fallback is
  the textbook batched opening (Plonk, ePrint 2019/953, section 3.1): keep each checkpoint's
  `P_k = C_k - y_k G + z_k Q_k` and `Q_k`, hash all of them once after the last checkpoint into one
  `r`, and compute `D = sum_k r^k P_k`, `E = sum_k r^k Q_k` in one MSM at the end. It needs no new
  argument, and it only works while one program proves the whole epoch, which is the case here.
  Do not build it now; keep the accumulation replaceable.
- **Dropping `blob_commitments_hash`** rests on L1 checking `blobsHash` at propose (`ProposeLib`,
  with the `ignoreDA` flag off) and on the header hash being part of the output. If a review finds
  a gap, the chain is a few sha256 calls to add back.
- **The computed fields differ from the node's.** Milestone 3's field-for-field test localizes it.
  Likely places: the flat public log payload, the revert handling of private logs, the order of
  public data writes, the fee payer's write in private-only txs.
- **The KZG crates do not build or cannot be fetched.** Fallback in section 5, "The host".
- **A precompile's preconditions** (equal or opposite points, infinity) are met by chance in tests
  and not in general. Test the exceptional cases natively against `ark-bls12-381` and in the
  guest once.
- **The fixture has one block per checkpoint and one blob per checkpoint.** Several blobs and
  several blocks are covered only by milestone 2's synthetic tests. Say so in the report.
- **Challenges of 248 bits.** The truncation costs about 6 bits against the PR's 254; the failure
  probabilities stay negligible. If a reviewer wants the full width, reduce a 256-bit hash modulo
  the scalar field instead.

If the final KZG check cannot be made to pass on the fixture, stop and report what matches (the
fields, the evaluations against the library, the commitments). Do not hint D and E to move on.

## 11. How to work in this repository

These are standing instructions from the user; follow them without asking again.

- **Resources:** heavy runs use at most 32 CPUs and 50 GB of memory:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`. Do not look into what else
  runs on the host.
- **zkVM guests:** rebuild only when it is worth it. Iterate with `zisk.sh --thin-lto` and confirm
  final numbers with the default build. Do not rebuild ZisK itself. No zkVM proving or aggregation
  unless asked.
- **Commits:** local only, conventional commits, one change per commit. Never push, never amend,
  no `Co-Authored-By` trailer. Stage named files or `git add -u`, then `git restore --staged labs`.
  Never `git add labs`.
- **Other agents' work:** a file with changes you did not make is someone else's. Do not revert,
  stage or overwrite it; ask the user if it blocks you.
- **Plan and report documents** stay untracked at the repository root.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants, `pin-standard-build`.
- **Third-party code** only in the scratchpad. A crate added as a dependency of a host-only crate
  is fine; nothing new is linked into the guests except through `avm-sim-crypto`.
- **No subagents or workflows** unless the user asks.
- **Priorities:** working code and step costs over hardening. Compare at `HEAD`; do not rebuild old
  commits.
- **Use the tree's own tools:** `noir/noir-repo/target/release/nargo` and
  `barretenberg/cpp/build/bin/bb`, never globally installed ones.
- **End-to-end tests** run as `scripts/gen_epoch_fixture.sh` runs them. They need anvil. Nothing
  is committed inside `labs/`; the test source lives in `avm-simulator-rs/scripts/` and is copied
  in for the run.
- **Code comments:** only for a non-obvious why. Never describe a change against an older version.
- **A failing test** is assumed to be caused by your change until shown otherwise. For a bug fix,
  show the failing test first, then the fix.
