# L1 checks the epoch program's output: plan

A plan for an agent that has not seen the discussion behind it. Sections 1 to 4 give the context,
section 5 the design, section 7 the work. When you finish, write `L1_REPORT.md` at the repository
root, in the form of `BLOBS_REPORT.md`.

## Contents

1. Where we are
2. The objective
3. Background
4. What changes, and what does not
5. The design
6. Decisions
7. What to do now
8. Order of commits
9. What is done later
10. Risks
11. How to work in this repository

## 1. Where we are

The rollup is being rebuilt around a zkVM guest, the **epoch program**
(`avm-simulator-rs/crates/avm-sim-epoch`). It verifies every transaction's tx base proof, runs
public transactions on a Rust AVM simulator, does all tree insertions, builds each checkpoint's
blob data and headers, and proves that L1's blobs hold the data. The reports at the repository
root describe each step: `EPOCH_PROGRAM_REPORT.md`, `WORLD_STATE_REPORT.md`, `BLOBS_REPORT.md`,
`CLASS_LOGS_REPORT.md`, `MESSAGES_REPORT.md` and `BLOCK_HEADER_REPORT.md`. Read at least the
"Conclusion" of each, and all of `BLOBS_REPORT.md`, before you start.

The program commits one value: the Keccak-256 of its output's encoding
(`avm-sim-epoch/src/output.rs`, whose module documentation is the specification of the encoding).
Nothing on L1 reads that value. L1 still checks an epoch proof the old way:
`EpochProofLib.submitEpochRootProof` fills an array of field elements for the root rollup circuit,
checks the old batched blob opening, and calls a Honk verifier.

So today nothing ties the program's output to what L1 stored when checkpoints were proposed.
This plan makes L1 check the program's output in place of the root rollup's. It also closes one
gap in the program that the tie would otherwise leave to L1: which tx base circuits the program
accepts.

## 2. The objective

1. The program has the two tx base VKs compiled in. They are no longer part of its input, and
   their hashes are no longer part of its output.
2. L1's proof submission rebuilds the program's output from its own storage, its configuration
   and the call's arguments, hashes it, and gives the hash to the epoch proof verifier as the
   only public input. It checks the blobs' opening `(D, E)` with the point evaluation
   precompile. The root rollup's public inputs, the old batched blob check and
   `blobCommitmentsHash` are gone from L1.
3. The node computes `D` and `E` for the epochs it proves and submits them.
4. A Foundry test shows that for the committed epoch fixture, the hash L1 computes equals the
   digest the program commits.

No real proof is verified in this plan. The verifier is the mock one that accepts everything.
The node does not run the epoch program. L1's configuration does not change.

## 3. Background

### What L1 does today at proof submission

`l1-contracts/src/core/libraries/rollup/EpochProofLib.sol`, `submitEpochRootProof`:

1. `assertAcceptable`: the range is inside one epoch, inside the proof deadline, starts at the
   epoch's first checkpoint, builds on the proven tip, and has at most
   `MAX_CHECKPOINTS_PER_EPOCH` checkpoints.
2. `verifyHeaders`: reads the stored header hashes of the range, and checks that the headers in
   calldata hash to them. Headers of a prefix that is already proven and accounted for may be
   replaced by compact fee data (`provenCheckpointFees`).
3. `verifyEpochRootProof`:
   - `BlobLib.validateBatchedBlob`: the point evaluation precompile on the old batched inputs;
   - `computeEpochProofPublicInputs`: compares `previousArchive`, `endArchive` and
     `previousInboxRollingHash` with storage, then fills the root rollup's public inputs,
     including `blobCommitmentsHash` from storage;
   - `epochProofVerifier.verify(proof, publicInputs)`.
4. `verifyLastCheckpointAttestationsAndOutHash`: the out hash in the arguments equals the one
   stored for the last checkpoint, and the last checkpoint's attestations are valid.
5. Advances the proven tip, records the prover, updates the Inbox, inserts the out hash into the
   Outbox, and pays rewards (`RewardLib.handleRewardsAndFees`).

At propose, `ProposeLib` computes `blobCommitmentsHash` from the checkpoint's blob commitments
and the previous checkpoint's value, and stores it. Only the root rollup's public inputs read it.

### What the program outputs today

From `output.rs`:

| Bytes | Field |
| --- | --- |
| 5 × 32 | `chain_id`, `version`, `vk_tree_root`, `protocol_contracts_hash`, `prover_id` |
| 2 × 32 | `tx_base_vk_hashes`: private, public. **Removed by this plan** |
| 2 × 32 | `previous_archive_root`, `new_archive_root` |
| 32 | the number of checkpoints, `n` |
| n × 32 | `checkpoint_header_hashes` |
| 2n × 32 | `fees`: coinbase and amount per checkpoint |
| 32 | `out_hash` |
| 2 × 32 | `previous_inbox_rolling_hash`, `end_inbox_rolling_hash` |
| 2 × 48 | `D`, `E`: compressed G1 points |

The digest is the Keccak-256 of these bytes. Read `output.rs` again when you start; if the
encoding there differs from this table, the code is right and the table is stale.

### The blobs' opening

The specification is the module documentation of `avm-sim-epoch/src/blobs.rs`. In short, for each
checkpoint, with Keccak-256 (`K`) and its first 31 bytes (`K31`):

```text
h_b   = K(BLOCK || h_{b-1} || block b's fields)       F = K(CHECKPOINT || h_B || end marker)
z     = K31(Z || F || C_0 .. C_{n-1})                 y_l = p_l(z)
gamma = K31(GAMMA || z || y_0 .. y_{n-1})
Q     = Σ_l gamma^l π_l                               π_l: blob l's KZG proof at z
alpha = K31(ALPHA || previous alpha || gamma || Q)
D    += alpha (Σ_l gamma^l C_l - (Σ_l gamma^l y_l) G + z Q)
E    += alpha Q
```

`alpha` starts at zero and `D`, `E` at the point at infinity, at the epoch's first checkpoint.
L1 calls the precompile on `(commitment = D, z = 0, y = 0, proof = E)`. The precompile's input is
192 bytes: `versioned_hash(D) || z || y || D || E`. `BlobLib.calculateBlobHash` computes a
versioned hash from a commitment.

Who computes what:

- The host makes each checkpoint's commitments `C_l` and combined proof `Q`
  (`avm-sim-kzg/src/lib.rs`, `open`), and the program takes them as hints.
- The program derives `F`, `z`, `y_l`, `gamma`, `alpha` from the data it builds, and folds `D`
  and `E` (`blobs.rs`, `Accumulator::fold`).

The program does not use `blobCommitmentsHash`. Each checkpoint's blob commitments reach the
output through the checkpoint header hash, whose `blobsHash` L1 checks against the real blobs at
propose.

PR #25869 of `AztecProtocol/aztec-packages` describes the same scheme with Poseidon2 challenges,
with changes to L1 and the node. It can serve as a reference for where the old scheme's code is;
the definitions that count are those of `blobs.rs`.

### How the node submits a proof today

`labs/yarn-project/prover-node/src/prover-node-publisher.ts`:

- It takes the root rollup's public inputs and a `BatchedBlob` from the prover client's
  orchestrator (`blob-lib/src/blob_batching.ts`, `batched_blob.ts`).
- `validateEpochProofSubmission` compares archives with L1, the batched blob with the public
  inputs, and the public inputs with L1's `getEpochProofPublicInputs`.
- It sends `submitEpochRootProof` with `blobInputs` made from the `BatchedBlob`.

The old rollup circuits take the old blob accumulator as part of their own inputs, so the
orchestrator keeps computing it as long as those circuits run.

`sequencer-client/src/publisher/l1_publisher.integration.test.ts`, with `write_json.ts`, writes
the six checkpoint fixtures of `l1-contracts/test/fixtures/` that Foundry's tests propose and
prove. Each holds `batchedBlobInputs` for the epoch up to its checkpoint
(`l1-contracts/test/base/DecoderBase.sol`).

### How the tx base circuits are pinned, today and in the program

In the old rollup, L1 holds one value for all circuits, `vkTreeRoot`:

- L1's verifier contract has the root rollup's VK compiled in.
- Each rollup circuit that verifies a child proof checks that the child's VK hash is a leaf of
  the VK tree at an index it allows. The block root allows the tx merge and the two tx bases
  (`rollup-lib/src/block_root/block_root_rollup.nr`, `types/src/proof/vk_data.nr`).
- The tree's root goes up to the root rollup's public inputs, and L1 compares it with its
  configuration.

The epoch program replaces the circuits that made that check, and does not make it. It takes the
two tx base VKs as input, verifies every tx base proof against the one of its kind, and writes
the Keccak-256 of each VK's bytes to the output (`lib.rs`, `avm-sim-honk/src/vk.rs`,
`HonkVk::from_bytes`). A prover can give it any two circuits' VKs, and the run succeeds with
those circuits' hashes in the output.

The program does check every kernel's `vk_tree_root` against the epoch's constant. That covers
the kernel circuits the tx base verified, not the tx base.

### The committed fixture

`avm-simulator-rs/testdata/epoch` is one epoch recorded from a node run (`fixture.json`,
`blobs.json`, `vks/private`, `vks/public`, `txs/`). For each checkpoint, `fixture.json` holds the
full checkpoint header as the node proposed it (`checkpoints[].header`), its hash, its blocks'
blob fields, and the versioned blob hashes from L1's event. `avm-sim epoch run` runs the program
on it and prints the output and the digest (`avm-sim-cli/src/main.rs`). A test pins the digest.

## 4. What changes, and what does not

Changes:

- `avm-simulator-rs`: the two tx base VKs compiled into the program, the input without them, the
  output without `tx_base_vk_hashes`, the pinned digests, commands that export values for L1's
  and the node's tests, and tests that the exported files are current.
- `l1-contracts`: proof submission checks the digest and `(D, E)`; the root rollup's public
  inputs, the old batched blob check and `blobCommitmentsHash` are removed; tests and fixtures
  follow.
- The node (`labs/`, through the patch series): the blob library computes `D` and `E`, the prover
  node's publisher sends them, and the writer of L1's checkpoint fixtures writes them.

Does not change:

- L1's configuration and constructor.
- The old rollup circuits and the prover client's orchestrator. They keep running and keep
  computing the old blob accumulator for their own inputs. L1 no longer reads their result.
- What L1 checks besides the proof: `assertAcceptable`, `verifyHeaders`, the out hash, the
  attestations, the state updates, the rewards.
- The epoch fixtures on disk. The digest changes because the encoding does, and the program's
  input loses the VKs, but no epoch fixture is regenerated: `vks/` stays in each as the record
  of the circuits it was made with.

Stops working, by decision:

- A deployment with the real Honk verifier can no longer accept an epoch proof: the verifier is
  called with one public input, which is not the root rollup's. Tests that deploy the real
  verifier and submit an epoch proof cannot pass (section 7, milestone 5).

## 5. The design

### The tx base VKs in the program

- The two VK files, as bb writes them (1,888 bytes each), are committed inside the
  `avm-sim-epoch` crate and compiled in with `include_bytes!`, private and public. A script
  copies them from two VK files and has a `--check` mode, in the form of
  `scripts/gen_constants.sh`. Its default source is `testdata/epoch/vks/{private,public}`, which
  `gen_epoch_fixture.sh` copies from the circuits' build.
- The VKs leave the program's input: `EpochInput` and its encoding in `input.rs` lose the two
  frames, and the fixture loader no longer puts them there.
- `tx_base_vk_hashes` leaves `EpochOutput`, its encoding and `FIELDS`. No comparison of hashes
  is needed: a proof of any other circuit fails to verify against the compiled-in VK. The module
  documentation of `output.rs`, `input.rs` and `lib.rs` says how the tx bases are pinned.
- The VK's hash is still needed by the proof verifier's transcript. Whether `HonkVk::from_bytes`
  keeps computing it from the bytes at run time, or the script writes it beside the VK, is a
  choice for the step counts: measure the parse and the hash of the two VKs once, and precompute
  only if it is worth it.
- Keep the compiled-in VKs out of the function that does the work: it takes the two VKs as an
  argument, separate from the input, and the guests and the CLI pass the compiled-in ones. A
  fixture made with other tx base VKs can then still be run natively for a measurement, with an
  explicit CLI option that passes that fixture's `vks/`, without a second code path in the
  program. Add that option only if a corpus you need to run is rejected.
- A test compares the compiled-in VKs with `testdata/epoch/vks/`, so that a stale copy fails
  with a message that names the script, not with a proof that does not verify.
- `gen_epoch_fixture.sh` runs the script after it copies the VKs, and says so in its output when
  a file changed.

### Proof submission on L1

`submitEpochRootProof(SubmitEpochRootProofArgs calldata _args)` keeps its name and its argument
struct, so that the node's change stays small:

- `blobInputs` is exactly 96 bytes: `D` (48) then `E` (48). Any other length reverts.
- `proof` is passed to the verifier as it is.
- Every other field means what it means today.

Step 3 of section 3 becomes:

1. The same three comparisons with storage: `previousArchive`, `endArchive`,
   `previousInboxRollingHash`.
2. The blobs' opening: staticcall the precompile with
   `calculateBlobHash(D) || 0 || 0 || D || E`, and revert with `Rollup__InvalidBlobProof` if it
   fails.
3. The digest (below).
4. `epochProofVerifier.verify(_args.proof, [digest])`, reverting with `Rollup__InvalidProof` on
   `false`.

Steps 1, 2, 4 and 5 of section 3 do not change.

### The digest

An internal pure function that takes values, not storage, so that a test harness can call it:

```
digest = keccak256(
  chain id, version, vkTreeRoot, protocolContractsHash, proverId,
  previousArchive, endArchive,
  n,
  headerHash[0..n],
  (coinbase[i], accumulatedFees[i]) for i in 0..n,
  outHash, previousInboxRollingHash, endInboxRollingHash,
  D, E)
```

Each value before `D` is a 32-byte big-endian word; addresses are left-padded, as
`addressToField` does. `D` and `E` are 48 bytes each.

Where proof submission takes each value:

| Value | Source |
| --- | --- |
| chain id | `block.chainid` |
| version, `vkTreeRoot`, `protocolContractsHash` | `RollupConfig` |
| `proverId`, `endInboxRollingHash` | `_args.args` |
| `previousArchive`, `endArchive`, `previousInboxRollingHash`, `outHash` | `_args.args`, each compared with storage as today |
| `n` | `_args.end - _args.start + 1` |
| header hashes | storage, as `verifyHeaders` returns them |
| coinbase and fees | `_args.provenCheckpointFees` for the prefix, `_args.headers` for the rest, as today |
| `D`, `E` | `_args.blobInputs` |

`getEpochProofPublicInputs` is replaced by a view function that returns the digest for the same
kind of arguments.

### What is removed from L1

- In `EpochProofLib`: the root rollup's public input assembly, `bytes32ToBigNum`, and what only
  they use.
- In `BlobLib` (and `src/mock/libraries/BlobLib.sol`): `validateBatchedBlob` and
  `calculateBlobCommitmentsHash`.
- At propose: the computation and storage of `blobCommitmentsHash`
  (`ProposeLib`, `STFLib`, `compressed-data/CheckpointLog.sol`, the getters in `Rollup` and
  `IRollup`). The checkpoint log struct that the node reads loses the field.
- Tests that test only removed code (`test/rollup/libraries/bloblib/blobCommitmentsHash.t.sol`).

`ConstantsGen.sol` is generated; leave constants that become unused. The generated Honk verifier
of the root rollup stays in the tree, unused by proof submission.

### The verifier

Nothing new. `epochProofVerifier` is `MockVerifier` in every test and every local deployment, and
it returns `true`. The user defers the choice of the real proof system. Do not write an adapter
for SP1 or ZisK.

### `D` and `E` in the node

- **In the blob library** (`labs/yarn-project/blob-lib`), a new module that computes the opening
  of a range of checkpoints from what the node has: each checkpoint's blocks' blob fields and
  its blobs. It follows `blobs.rs` and `avm-sim-kzg` exactly:
  - the Keccak chain over the blocks' fields, `F`, `z`;
  - each blob's KZG proof and evaluation at `z`, with the KZG library the node already uses;
  - `gamma`, `Q`, `alpha`, and the fold into `D` and `E`, with the BLS12-381 types the old
    accumulator uses.

  It returns `D` and `E`, and the per-checkpoint values for tests. Search the library for
  helpers before writing new ones (compression of points, field to bytes, blob construction).
- **In the prover node,** the publisher receives the opening in place of the `BatchedBlob`, and
  sends `blobInputs = D || E`. Compute it where the `BatchedBlob` handed to the publisher is
  obtained today (`prover-node/src/job/`), from the same checkpoints.
- **The publisher's checks before sending.** The archive comparisons stay. The comparisons that
  involve the root rollup's public inputs and `getEpochProofPublicInputs` go. Add a local check
  that the KZG library accepts `(D, 0, 0, E)`, so that a wrong opening fails before a
  transaction is sent.
- **The old accumulator stays** where the old rollup circuits need it as input. Remove only what
  nothing uses after the publisher's change.
- **The writer of L1's checkpoint fixtures** (`write_json.ts`) writes the new `blobInputs` for
  the epoch up to each checkpoint, in place of `batchedBlobInputs`.
- **`ethereum/src/contracts/rollup.ts`** and other readers of L1 follow the changed ABI: the
  digest getter, and the checkpoint log without `blobCommitmentsHash`
  (`grep -rl blobCommitmentsHash labs/yarn-project` lists the readers; those under
  `blob-lib/src/circuit_types` and `noir-protocol-circuits-types` belong to the old circuits and
  stay).

### The exported files

Two new `avm-sim` commands, each with a Rust test that the committed file equals what the
command writes, so that a regenerated epoch fixture cannot leave them stale. Add both to whatever
script or document describes regenerating the epoch fixture.

1. **For Foundry:** `l1-contracts/test/fixtures/epoch_program.json`, from `testdata/epoch`:
   - every value of the output, by name, as hex;
   - the output's encoding and the digest, as hex;
   - each checkpoint's full header, with the fields of Solidity's `ProposedHeader`
     (`l1-contracts/src/core/libraries/rollup/ProposedHeaderLib.sol`), and its header hash.

   Look at how the existing tests read `test/fixtures/*.json` (`DecoderBase.sol`) before
   choosing the file's shape. Foundry decodes a JSON object into a struct by the alphabetical
   order of its keys.
2. **For the node's blob library:** a vector file inside `labs/yarn-project/blob-lib` (the node's
   repository cannot read `avm-simulator-rs/`). For each case: every checkpoint's blocks' blob
   fields, and the expected `F`, `z`, `y_l`, `gamma`, `C_l`, `Q`, `alpha`, and the range's `D`
   and `E`. Cases:
   - the committed epoch fixture;
   - synthetic ones, as the Rust tests of `blobs.rs` and `avm-sim-kzg` have: a checkpoint of
     several blobs, a checkpoint of several blocks, an epoch of several checkpoints, a blob
     filled to its last slot.

   Keep the file small enough to commit; say its size in the report.

## 6. Decisions

Made by the user:

| Decision | Note |
| --- | --- |
| Which proof system L1 verifies is deferred | the verification call goes to a mock verifier that always returns `true` |
| L1's old proof check is replaced, not kept beside the new one | the old proving path is ending; with the mock verifier the node needs only `D` and `E` to submit |
| The node computes and sends `D` and `E` | it does not run the epoch program in this plan |
| The two tx base VKs are compiled into the program | L1 holds nothing new; the input loses the VKs and the output loses their hashes. The other two options are recorded for later (section 9, item 4) |

Made in this plan:

| Decision | Note |
| --- | --- |
| `submitEpochRootProof` keeps its name and argument struct | the node's change stays small; a rename can come with the real verifier |
| `blobCommitmentsHash` is removed at propose | nothing reads it after the switch; it is its own milestone and commit |
| The old rollup circuits and the orchestrator are not touched | their removal is separate work |
| Tests that need the real verifier to accept an epoch proof are skipped, not deleted | they come back with the real verifier |

## 7. What to do now

### Before you start

1. **The block header work must be finished.** `BLOCK_HEADER_REPORT.md` exists and the tree holds
   no uncommitted work of it. That work regenerates the epoch fixture and changes the digest. If
   it is not finished, stop and ask.
2. **Ask the user whether the branch that removes the AVM's proving code has been merged.** It
   changes `barretenberg/` and the old public tx base, and may change which of the node's tests
   pass before you start. The baseline below records the state you start from either way.
3. **Permissions.**
   - Given by the user: changing the epoch program, `l1-contracts`, and the node through the
     patch series, as this plan describes.
   - **Needed and not yet given: regenerating the six L1 checkpoint fixtures** (milestone 5).
     Ask the user before you run it. Regenerate only the fixtures, with the command that
     `noir-projects/fnd/scripts/regenerate_genesis_constants.sh --fixtures` runs for them, not
     the genesis constants.
   - Not given: regenerating the genesis constants, `chonk_inputs.sh update`,
     `pin-standard-build`. This plan should need none of them. If something does, stop and ask.
4. **Baseline.**
   - `avm-simulator-rs`: the epoch tests; record the pinned digests.
   - `l1-contracts`: `forge build`, the whole test suite with its counts, and
     `forge build --sizes` for `Rollup` and its external libraries.
   - The node: the unit tests of `blob-lib` and `prover-node`, the integration test that writes
     the L1 fixtures, and the end-to-end tests you will use in milestone 5. Record which pass.
5. **Read:** `output.rs`, `lib.rs`, `blobs.rs`, `blob_data.rs`, `avm-sim-kzg/src/lib.rs` and
   `avm-sim-honk/src/vk.rs`; `scripts/gen_constants.sh` and `scripts/gen_epoch_fixture.sh`;
   `EpochProofLib.sol`, `BlobLib.sol`, `ProposeLib.sol`, `ProposedHeaderLib.sol`, `IRollup.sol`,
   `test/base/RollupBase.sol`, `test/base/DecoderBase.sol`, `test/Rollup.t.sol`;
   `prover-node-publisher.ts`, `blob-lib/src/blob_batching.ts`, `write_json.ts`; and
   `labs-patches/README.md`.

### Milestone 1: the tx base VKs in the program

Section 5. Tests:

- the committed fixture runs with the compiled-in VKs and an input without VKs, and the new
  digest is pinned;
- a transaction's proof of the other kind (a private tx base proof given as a public one, or
  the reverse) is rejected. Name the existing test if there is one;
- given the two VKs exchanged through the function's argument, every proof fails to verify;
- the compiled-in VKs equal `testdata/epoch/vks/`;
- the script's `--check` passes, and fails after one byte of a VK file is changed.

Gate: these pass, and every other epoch test passes with the new pinned digests.

### Milestone 2: the exported files

The two commands, the two committed files, and the Rust tests that they are current (section 5).

Gate: each Rust test passes, and fails when one byte of its file is changed.

### Milestone 3: the digest and the blobs' opening in Solidity

The digest function and the function that checks `(D, E)`, added beside the existing code, with
a test harness contract that exposes them. Nothing calls them yet. Tests on
`epoch_program.json`:

1. `ProposedHeaderLib.hash` of each checkpoint's header equals the fixture's header hash. This
   shows L1 stored the hashes the program computed.
2. The digest of the fixture's values equals the program's digest. Take coinbase and fees from
   the headers, as proof submission will. Compare the encodings first if the digests differ; the
   fixture holds the program's encoding for that.
3. A change in any one value changes the digest. One loop over the values is enough.
4. The precompile accepts the fixture's `(D, E)`, and rejects it with `D` and `E` exchanged and
   with the `E` of another valid point.

Write test 2 first and see it fail before the function exists.

Gate: the four tests pass, and the rest of the L1 suite is as at the baseline.

### Milestone 4: `D` and `E` in the node's blob library

The new module of `blob-lib` and its unit tests on the vector file (section 5): every
intermediate value and the final `D` and `E`, for every case. Nothing calls it yet.

Gate: the tests pass. If a value differs from the Rust one, the Rust one is right: it is what
the program proves.

### Milestone 5: the switch

L1 and the node change together; neither works with the other's old side.

1. **L1:** proof submission as in section 5, the digest getter in place of
   `getEpochProofPublicInputs`, and the removal of the root rollup's public input assembly and
   `validateBatchedBlob`. Leave `blobCommitmentsHash` at propose for milestone 6.
2. **The node:** the publisher, the place that computes the opening, the fixture writer, and the
   readers of the changed ABI (section 5).
3. **The six L1 checkpoint fixtures:** regenerate them, after the user's permission (see "Before
   you start"). Explain every difference in the regenerated files that is not the blob inputs.
4. **Foundry's tests** of proof submission, on the regenerated fixtures:
   - every existing test of `submitEpochRootProof` is kept and adapted, including proofs of a
     prefix of an epoch, the escape hatch tests and the gas benchmarks;
   - new reverts: `blobInputs` of another length, an opening the precompile rejects (the
     opening of another fixture's range), a verifier that returns `false`;
   - the verifier is called with one public input, equal to what the digest getter returns for
     the same arguments.
5. **The node's tests:**
   - the unit tests of the publisher and of the code that calls it;
   - end to end: the smallest test in which a prover node proves an epoch and L1 accepts it,
     and one in which an epoch has several checkpoints. If a test exists whose checkpoints hold
     several blocks or several blobs, run it too. These run with the mock verifier;
   - `scripts/gen_epoch_fixture.sh` with its output in the scratchpad, to confirm the fixture
     generation still completes. Do not replace the committed fixture.
6. **Tests that need the real verifier** to accept an epoch proof: find them
   (`grep -rl realProofs labs/yarn-project/end-to-end`, and
   `end-to-end/src/single-node/proving/`). Skip each with a one-line reason in the code that
   says what it waits for, do not delete it, and list them in the report. A test that only needs
   an epoch proof to be *rejected* may need another way to make it rejected; adapt it if that is
   small, otherwise skip it the same way.

Gate: the L1 suite passes; the node's tests of item 5 pass; the baseline's other node tests
are as at the baseline.

### Milestone 6: `blobCommitmentsHash` leaves L1

Section 5, "What is removed from L1", third item, with the node's readers of the checkpoint log.
The six fixtures should not change; if a test's expected storage or gas does, update it and say
so.

Gate: as milestone 5, and `grep -ri blobCommitmentsHash l1-contracts/src` finds nothing.

If this turns out to reach far beyond the files section 5 names, stop after milestone 5 and
report what it would take.

### Milestone 7: the guests, numbers and documentation

- Both guests commit the new native digest on the committed fixture: `zisk.sh check` and
  `sp1.sh check`, one build each. Report the totals those runs print against the block header
  report's, and the cost of parsing and hashing the two VKs (section 5).
- Gas of proof submission and of propose, before and after, with the mock verifier, from the
  existing gas benchmarks.
- `forge build --sizes` for `Rollup` and its external libraries, against the baseline.
- `output.rs`: its module documentation names the L1 function that rebuilds the encoding and the
  checks L1 makes. NatSpec on the new and changed Solidity functions; the library's header
  comment in `EpochProofLib.sol` and `BlobLib.sol` describes what they do now. Keep each a
  description of what is, not of what changed.

### Milestone 8: the report

`L1_REPORT.md`, with:

- a table of every output value: where L1 takes it, and what L1 compares it with;
- anything in which L1's, the node's and the program's values did not agree at first, and why;
- the program's input and output as they are after milestone 1, and what the VKs cost in it;
- what was removed from L1 and from the node, and what of the old scheme remains in the node
  and why;
- the tests that were skipped, and what each waits for;
- gas and sizes;
- what the node still takes from the old orchestrator when it submits a proof;
- what is not done, and the risks as they stand.

## 8. Order of commits

1. `feat(avm-sim-rs)`: the two tx base VKs in the crate and their script.
2. `feat(avm-sim-rs)`: the program uses the compiled-in VKs; the input without the VKs, the
   output without the hashes, the pinned digests, the tests.
3. `feat(avm-sim-rs)`: the commands that export the files for L1 and for the node, with the L1
   file and the tests. The node's vector file is committed inside `labs/` with commit 5.
4. `feat(l1-contracts)`: the digest and the blobs' opening, with their tests.
5. `feat(labs-patches)`: the blob library computes `D` and `E`.
6. `feat(l1-contracts)!`: proof submission checks the epoch program's digest; with the
   regenerated checkpoint fixtures and the adapted tests.
7. `feat(labs-patches)`: the prover node submits `D` and `E`; the fixture writer; the skipped
   tests.
8. `refactor(l1-contracts)!`: `blobCommitmentsHash` removed, with the node's readers in the same
   or the next commit.
9. `docs`: `output.rs` and anything else documented.

Every commit's tests pass, except that commits 6 and 7 pass only together; say so in both
messages. Changes inside `labs/` are committed there, exported with
`labs-patches/bootstrap.sh export`, and the regenerated patch files are what the outer commits
hold.

## 9. What is done later

1. **The real verifier.** A contract behind `epochProofVerifier` that holds the program's
   identity and verifies a zkVM proof against the digest. The user has deferred the choice
   between SP1, ZisK, or both. Note for that work: the digest is 256 bits, larger than the BN254
   scalar field. The tests skipped in milestone 5 come back with it.
2. **The node runs the epoch program.** The prover node builds the program's input from its own
   data, which today only the fixture test does, and takes the submission's values from the
   program's output, not from the old orchestrator. The program then gives `D` and `E` itself;
   the node's library keeps the part that makes each checkpoint's commitments and `Q`.
3. **Removing the old rollup circuits and the orchestrator,** with the old blob accumulator in
   `blob-lib`, the root rollup's generated Honk verifier in `l1-contracts`, and the constants
   only they use.
4. **Other places to pin the tx base circuits.** The compiled-in VKs make the program's build
   depend on the circuits' build: a change in a tx base circuit changes the program, and so its
   identity on L1. Two options remove that dependency. In both, the VKs return to the program's
   input:
   - **The VK tree, as the old rollup does.** The program takes a membership path for each tx
     base VK and checks it against `vk_tree_root`, which L1 already compares with its
     configuration. L1 needs nothing new. The tree has leaves for the tx bases (indices 7 and 8,
     `PRIVATE_TX_BASE_ROLLUP_VK_INDEX` and `PUBLIC_TX_BASE_ROLLUP_VK_INDEX`). The obstacle: a
     leaf is the VK hash that bb computes for circuits, and the program computes Keccak-256 over
     the VK's bytes. So the program would compute that second hash for each VK, or the tree
     would hold leaves of another kind for the tx bases. The cost is in the program, once per
     epoch: two paths of 7 Poseidon2 hashes (about 0.2 M ZisK steps at about 13 k per
     permutation, estimated), plus the second hash, not measured. Its time is when the tree is
     rebuilt without the old rollup circuits.
   - **L1's configuration.** The program outputs the Keccak-256 of each VK's bytes, as it did
     before this plan, and L1 compares them with two new values in `GenesisState`, kept as
     immutables beside `VK_TREE_ROOT`. The cost is on L1: about 17 Solidity files
     build a `GenesisState`, the deploy scripts need two more environment variables, and the
     node must set them at deployment.
5. **Proposing the epoch fixture's own checkpoints on a Foundry rollup,** then proving them, so
   that one Foundry test goes from propose to proof on the program's data. It needs the
   fixture's Inbox messages and fee state reproduced on L1.
6. **Review** of the chained `alpha` and of dropping `blobCommitmentsHash` (`BLOBS_REPORT.md`,
   "Risks"). After this plan L1 depends on both.
7. **The tx base proofs' IPA claims,** which the program does not check.

## 10. Risks

- **The node's `D` and `E` differ from the program's.** Nothing on L1 would show it while the
  verifier is a mock: the precompile accepts any valid opening, and the digest is not checked.
  The vector file of milestone 2 is the only guard, so its cases must cover several blobs,
  several blocks and several checkpoints.
- **The split of a checkpoint's fields by block.** The Keccak chain hashes each block's fields
  separately, then the end marker. The node must split exactly as the program does
  (`blob_data.rs`). The old scheme did not need the split.
- **The mock verifier hides mistakes.** A wrong digest in proof submission shows nowhere at run
  time. That is why milestone 3 tests the digest function on the program's values and milestone
  5 checks what the verifier receives.
- **A fixture made with other tx base VKs is rejected.** The corpora kept for comparisons
  (`corpus/`, see `MESSAGES_REPORT.md`) run only if their `vks/` equal the committed ones. Check
  before milestone 1 which of them you need; section 5 says how to run one that is rejected.
- **The compiled-in VKs go stale.** A change in a tx base circuit, or in how bb writes a VK,
  changes the VK files at the next fixture generation. The program then rejects the new
  fixture's proofs until the copies in the crate are refreshed; `gen_epoch_fixture.sh` does it,
  and the script's `--check` and the test of milestone 1 show it.
- **The guests' build.** The VK files must be inside what each guest's build packages
  (`zisk.sh`, `sp1.sh`). Check both builds find them.
- **The regenerated L1 fixtures carry other changes.** They are written by a node test at
  `HEAD`. Compare each regenerated file with the committed one and explain every difference.
- **The storage layout changes** when `blobCommitmentsHash` leaves the checkpoint log. Tests
  that read storage slots directly, and the node's code that does (`fake_l1_state.ts`,
  cheat codes), may depend on the layout.
- **Contract size.** `Rollup` and its external libraries each have the 24,576-byte limit. This
  plan removes more code than it adds, so it should not be reached; the sizes are recorded to
  show it.
- **More of the node reads the old submission than this plan names.** The lists in section 5 come
  from searches, not from a full reading. Search again for `getEpochProofPublicInputs`,
  `batchedBlobInputs`, `BatchedBlob` and `blobCommitmentsHash` before milestone 5.

## 11. How to work in this repository

These are standing instructions from the user; follow them without asking again.

- **Resources:** heavy runs use at most 32 CPUs and 50 GB of memory:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`. Do not look into what else
  runs on the host.
- **zkVM guests:** rebuild only for milestone 7, once each. Do not rebuild ZisK itself. No zkVM
  proving or aggregation.
- **Commits:** local only, conventional commits, one change per commit. Never push, never amend,
  no `Co-Authored-By` trailer. Stage named files or `git add -u`, then `git restore --staged labs`.
  Never `git add labs`.
- **Changes inside `labs/`** only through the patch series (`labs-patches/README.md`): commit
  inside `labs/`, run `labs-patches/bootstrap.sh export`, commit the regenerated patches. A fix
  belongs on the side that owns the code: nothing inside `labs/` may read a directory of this
  repository that the node's own repository does not have.
- **Other agents' work:** a file with changes you did not make is someone else's. Do not revert,
  stage or overwrite it; ask the user if it blocks you.
- **Plan and report documents** stay untracked at the repository root.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants or the L1 checkpoint fixtures, `pin-standard-build`.
- **Generated files** are regenerated, never edited by hand. `ConstantsGen.sol` is generated.
- **Third-party code** only in the scratchpad. Nothing new is linked into the guests except
  through `avm-sim-crypto`.
- **No subagents or workflows** unless the user asks.
- **Priorities:** working code and measured costs over hardening. Compare at `HEAD`; do not
  rebuild old commits.
- **Build only what the work needs.** No catch-all `make labs-yarn-project`.
- **Use the tree's own tools,** never globally installed ones, and the formatters and linters
  that `l1-contracts/bootstrap.sh` and the node's packages run.
- **End-to-end tests** run as `scripts/gen_epoch_fixture.sh` runs them. They need anvil.
- **Code comments:** only for a non-obvious why. Never describe a change against an older version.
- **A failing test** is assumed to be caused by your change until shown otherwise.
