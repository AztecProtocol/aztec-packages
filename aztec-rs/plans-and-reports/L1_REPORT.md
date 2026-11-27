# L1 checks the epoch program's output: report

Results of `L1_PLAN.md`, 2026-11-20. The conclusion comes first, then the table of output values,
the program's input and output, what was removed and what remains, the tests, gas and sizes, and
the risks.

## Status

| Milestone | State |
| --- | --- |
| 1. The tx base VKs in the program | done; the input has no VKs, the output no VK hashes; new digest pinned |
| 2. The exported files | done; `epoch_program.json` (6,598 bytes) and the node's vector file (45,171 bytes), each with a test that it is current |
| 3. The digest and the opening in Solidity | done; L1's encoding, digest and header hashes equal the program's on the first run |
| 4. `D` and `E` in the node's blob library | done; every value of the 5 vector cases equal to the Rust ones on the first run |
| 5. The switch | done; L1 suite 1444/0/9 on the regenerated fixtures; node unit, integration and 6 end-to-end suites pass |
| 6. `blobCommitmentsHash` leaves L1 | done; L1 and node (`grep -ri blobCommitmentsHash l1-contracts/src` finds nothing; the node reads the shorter checkpoint log) |
| 7. Guests, numbers, documentation | done; both guests commit the new digest |
| 8. Report | this file |

The AVM proving removal branch (`worktree-agent-a6b1519ac7f5e40b5`) was not merged; the user
chose to start from `HEAD` (`53f0e4516b`) without it. The user gave permission to regenerate the
six L1 checkpoint fixtures, and only those; no genesis constant moved.

All commits are local, on `fc/avm-sim-rs`, none pushed:

| Commit | |
| --- | --- |
| `981b9e3624` | feat(avm-sim-rs): the command that exports the blob opening's test vectors for the node's blob library, and the test that the file is current |
| `f5cca08152` | feat(labs-patches): the blob library computes D and E (patch 0006) |
| `86100713e9` | feat(avm-sim-rs): the two tx base VKs in the epoch program's crate, and the script that copies them from the epoch fixture |
| `327f57f0ef` | feat(avm-sim-rs): the epoch program verifies the tx base proofs against its compiled-in VKs; the input without the VKs and the output without their hashes |
| `48f51f1427` | style(labs-patches): sort the epoch blob opening test's imports (patch 0007) |
| `568a85b386` | feat(avm-sim-rs): the command that exports the epoch program's values for the L1 contracts' tests, with epoch_program.json and the test that it is current |
| `993e87cba6` | docs(avm-sim-rs): output.rs says where L1 takes each output field and what it checks |
| `6e0a9dd058` | feat(l1-contracts): the epoch program's output digest and the blobs' opening check, with their tests on epoch_program.json |
| `20a472e9aa` | feat(l1-contracts)!: proof submission checks the epoch program's digest (with the six regenerated fixtures) |
| `ef7935285d` | refactor(l1-contracts)!: remove blobCommitmentsHash |
| `aa037a5d38` | chore(l1-contracts): regenerate the gas reports |
| `9d310fc575` | feat(labs-patches): the prover node submits D and E (patch 0008) |
| `72b4fd40bc` | docs(l1-contracts): proof submission's NatSpec names the epoch program's digest and the blobs' opening |
| `2e9fe8d578` | refactor(labs-patches)!: the node's readers of the checkpoint log without blobCommitmentsHash (patch 0009) |

`20a472e9aa` and `9d310fc575` pass only together, and their messages say so. The node's tests
need `2e9fe8d578` on top of `ef7935285d`, because the node reads the checkpoint log's layout.
`ef7935285d`'s message says the node's readers follow.

## Conclusion

- **L1 now checks the epoch program's output.**
  - `submitEpochRootProof` rebuilds the program's output from its storage, its configuration and
    the call's arguments, hashes it with Keccak-256, and calls the verifier with the digest as the
    only public input.
  - It checks the blobs' opening `(D, 0, 0, E)` with the point evaluation precompile.
  - The root rollup's public inputs, the old batched blob check and `blobCommitmentsHash` are gone
    from L1.
  - The verifier is still the mock, so nothing yet checks that a proof commits this digest.
- **The program's values and L1's agree on the committed epoch fixture.** On the program's own
  output (`epoch_program.json`), L1 rebuilds the same 736-byte encoding, the same digest
  `0xf052864e…da22`, and the same three checkpoint header hashes, on the first run.
- **The node computes and submits `D` and `E`.**
  - A new `blob-lib` module computes the opening of a range of checkpoints from their blocks' blob
    fields.
  - It equals the Rust program value for value on 5 cases: the fixture, several blobs, several
    blocks, several checkpoints, and blobs filled to their last slot.
  - The prover node submits `D || E` and checks it with KZG before sending.
  - In end-to-end runs with the mock verifier, L1 accepts the node's epoch proofs, including epochs
    of several checkpoints and a checkpoint of five blocks.
- **The program pins the tx base circuits itself.**
  - The two tx base VKs are compiled into the program.
  - A proof of any other circuit fails to verify, so the input carries no VKs and the output no VK
    hashes.
  - The VKs cost 41 k SP1 cycles (0.07% of the epoch).
- **Gas:**
  - Propose is about 12 k gas cheaper, because it no longer computes and stores
    `blobCommitmentsHash`.
  - Proof submission is cheaper for short ranges and dearer for long ones: −13.9 k for one
    checkpoint, +12.3 k for a full epoch of 32. The fixed saving comes from one public input in
    place of the root rollup's array; the encoding costs about 840 gas per checkpoint.
- **What is not done, as the plan decided:**
  - no real verifier;
  - the node does not run the program, and still takes most submission values from the old
    orchestrator;
  - the old rollup circuits and the old blob accumulator remain.

## Every output value: where L1 takes it, and what L1 compares it with

The encoding is 32-byte big-endian words in this order, then `D` and `E`, 48 bytes each. On the
fixture it is 736 bytes, with n = 3.

| Value | Where L1 takes it | What L1 compares it with |
| --- | --- | --- |
| `chain_id` | `block.chainid` | nothing |
| `version` | `RollupConfig` | nothing |
| `vk_tree_root` | `RollupConfig` | nothing |
| `protocol_contracts_hash` | `RollupConfig` | nothing |
| `prover_id` | `_args.args.proverId`, left-padded | nothing; it is recorded as the range's prover and paid |
| `previous_archive_root` | `_args.args.previousArchive` | the archive stored for checkpoint `start - 1` |
| `new_archive_root` | `_args.args.endArchive` | the archive stored for checkpoint `end` |
| `n` | `end - start + 1` | `assertAcceptable`: one epoch, at most `MAX_CHECKPOINTS_PER_EPOCH` |
| `checkpoint_header_hashes` | storage, through `verifyHeaders` | the call's headers, rehashed, equal them (except the compact prefix) |
| `fees` (coinbase, amount) | the call's headers; for the prefix already proven and accounted for, `_args.provenCheckpointFees` | the headers through their hashes; the compact prefix only through the proof |
| `out_hash` | `_args.args.outHash` | the out hash stored for checkpoint `end` |
| `previous_inbox_rolling_hash` | `_args.args.previousInboxRollingHash` | the inbox rolling hash stored for checkpoint `start - 1` |
| `end_inbox_rolling_hash` | `_args.args.endInboxRollingHash` | nothing: bound by the proof, since the last header hash holds it |
| `D`, `E` | `_args.blobInputs`, exactly 96 bytes | `BlobLib.validateBlobOpening`: the precompile on `versioned_hash(D) ‖ 0 ‖ 0 ‖ D ‖ E` |

A value L1 compares with nothing is bound by the proof alone: the digest of any other value is not
the program's. Section 3's other checks are unchanged:
- `assertAcceptable`;
- `verifyHeaders`;
- the out hash and the last checkpoint's attestations;
- the state updates and the rewards.

`IRollup.getEpochOutputDigest(start, end, args, headers, blobInputs)` returns the digest for the
same arguments. It runs the same checks, except the proof, the attestations and the out hash.

`output.rs`'s module documentation holds the same table, and names
`EpochProofLib.computeEpochOutputDigest` and `BlobLib.validateBlobOpening`.

## What did not agree at first, and why

- **The program, L1 and the node agreed on every value at the first run.**
  - The encoding was rebuilt three ways: Rust; Python, with coinbase and fees taken from the
    headers as L1 does; and Solidity.
  - `ProposedHeaderLib.hash` of each exported header equals the program's header hash.
  - The node's module equals every intermediate value of the vector file (`h_b`, `F`, `z`,
    `y_l`, `gamma`, `C_l`, `Q`, `alpha`, `D`, `E`) in all 5 cases.
  - As a check that the tests can fail, the ALPHA tag was changed to 6; every case then failed.
- **The plan's example of a rejected opening is not rejected.** The plan asked that "the opening of
  another fixture's range" be rejected by the precompile. It is a valid pair, so the precompile
  accepts it.
  - `testInvalidBlobProof` pairs one fixture's `D` with another's `E` instead.
  - `testOpeningOfAnotherRangeChangesTheDigest` shows that another range's valid opening changes
    the digest, so only the verifier can reject it.
- **The six L1 fixtures had been stale since `cb5c227fc95`, unnoticed.** That commit changed the
  old tx bases' and block roots' ACIR, which moves `vkTreeRoot` and with it the rollup version. The
  version is in every Inbox leaf, so the regenerated fixtures' `inboxRollingHash` changed. No L1
  test compares the fixtures' version with anything, which is why it went unnoticed.
- **The ZisK AVM check total looked like a regression; it is not.** It reads 691,381 steps against
  the block header report's 636,876. That report's number came from a fat-LTO build: the old fat
  ELF gives exactly 636,876. The difference is thin against fat, not this work.

## The regenerated L1 checkpoint fixtures

The node's integration test regenerated them (`AZTEC_GENERATE_TEST_DATA=1`,
`-t 'bloated txs building on each other'`), against the switched contracts. They changed in 71
lines in all:

| Change | Why |
| --- | --- |
| `batchedBlobInputs` → `blobInputs` | intended: 96 bytes, `D ‖ E` for checkpoints 1 up to the file's own |
| `coinbase`, `feeRecipient` | drawn at random by the test on every run |
| `timestamp` | anvil starts at the wall-clock time |
| `feePerL2Gas` (4 of 6 files) | `getManaMinFeeAt(timestamp)` depends on L1's state at that moment |
| `inboxRollingHash` | the rollup version moved (above); `populate.l1ToL2Content` is unchanged |
| `body`, `blobCommitments`, `blobsHash`, `blockHeadersHash`, `archive`, `headerHash`, the `*_2` files' `lastArchiveRoot` | derived from the rows above |

- **Unchanged:** `outHash`, `slotNumber`, `totalManaUsed`, `accumulatedFees`, `checkpointNumber`,
  `numTxs`, `populate` and `messages`.
- **The genesis archive:** the `*_1` files' `lastArchiveRoot` is the same as before.
- **The openings, checked:**
  - all six are accepted by the precompile, and by c-kzg;
  - all six are pairwise distinct;
  - every cross pair `D_i ‖ E_j` with i ≠ j is rejected (30 pairs), and so is every swapped `E ‖ D`;
  - none is the point at infinity.
- **No L1 test needed a change on the new fixtures.**

## The program's input and output, and what the VKs cost

- **Input** (`FORMAT_VERSION` 9 → 10): the two VK frames are gone.
- **Output:** `tx_base_vk_hashes` is gone, from `EpochOutput`, its encoding and `FIELDS`. The
  encoding is the table above.
- **The VKs in the program:**
  - The two VK files, 1,888 bytes each, are `crates/avm-sim-epoch/vks/{private,public}`, compiled
    in with `include_bytes!` as `TX_BASE_VKS`.
  - `run` and `run_frames` take the parsed VKs as an argument, separate from the input. The guests,
    the host tools and the CLI pass the compiled-in ones.
- **The script and the tests that keep the copies current:**
  - `scripts/gen_tx_base_vks.sh [--check]` copies the VKs, by default from `testdata/epoch/vks`.
  - The bootstrap runs `--check`, and `gen_epoch_fixture.sh` runs the script.
  - `the_compiled_in_tx_base_vks_are_the_fixtures` fails with a message that names the script.
- **The cost of parsing and hashing the two VKs at run time:**
  - SP1, measured with a cycle tracker: 41,362 cycles, 0.07% of 57.04 M.
  - ZisK, estimated at the program's ZisK/SP1 ratio: about 23 k steps.
  - The work is 28 Keccak-f permutations (of 5,958 in the epoch) and 56 BN254 points checked to be
    on the curve.
  - The hash is not precomputed: that would save at most the 28 permutations.
- **The other kind's VK is rejected:**
  - `a_proof_of_the_other_kind_is_rejected` marks a public transaction as private, and a private
    one as public; both fail with `EpochError::Proof`.
  - `every_proof_fails_against_the_exchanged_tx_base_vks` verifies each of the 10 fixture proofs
    against the wrong VK, and all fail, and against its own, and all pass.
  - These two replace `proofs_against_the_other_kinds_vk_are_rejected`, which swapped VK frames
    the input no longer has.
  - The two VKs expect different public input counts (1,298 and 2,801), so the rejection most
    likely happens at that count. Which check fires was not confirmed.
- **Corpora:** none is rejected.
  - `corpus/epoch-32/vks` equals `testdata/epoch/vks`.
  - `epoch-raw` and `epoch-32-raw` are raw directories, not program inputs.
  - The CLI option for a fixture's own VKs was not added.
- **Digest on the committed fixture:** `3a233c19…89c5` → `f052864e34da8e1c970675ae8e1ef0e3f2c568de6dee96565ac138fc2641da22`.

### The guests

One build each; ZisK with thin LTO. Both commit the new native digest and found the compiled-in
VK files.

| Run | Now | Block header report | Difference |
| --- | --- | --- | --- |
| ZisK epoch, thin, `--no-dma` | 31,903,491 steps | 31,905,619 | −2,128 |
| SP1 epoch | 57,037,513 cycles | 57,031,736 | +5,777, including two cycle-tracker prints |
| `zisk.sh check --thin-lto`, AVM guest | 691,381 steps | 636,876 (fat) | thin against fat; the fat ELF gives 636,876 |
| `sp1.sh check`, AVM guest | 1,497,456 cycles | 1,495,476 | +1,980 (+0.13%), unexplained |

The AVM guest did not change; finding the 1,980 cycles would need rebuilding old commits.

## The exported files

| File | Size | Command (from `avm-simulator-rs`) | Test that it is current |
| --- | --- | --- | --- |
| `l1-contracts/test/fixtures/epoch_program.json` | 6,598 bytes | `avm-sim epoch l1-fixture testdata/epoch -o …` | `tests/exports.rs` |
| `labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json` | 45,171 bytes | `avm-sim epoch blob-vectors testdata/epoch -o …` | `tests/exports.rs` |

- **Each test fails** when one byte of its file is changed.
- **Both are written by `gen_epoch_fixture.sh`** when its output is `testdata/epoch`, and are listed
  in `.rebuild_patterns`.
- **A further check:** the vector file's fixture case equals the program's own run, value for value.
- **The vector cases:**
  1. the committed fixture;
  2. one checkpoint of 3 blobs and 3 blocks (4,000, 4,000 and 300 fields; the first block ends in
     the second blob);
  3. one checkpoint of 5 blocks;
  4. an epoch of 4 checkpoints, the second of 3 blobs;
  5. two checkpoints whose data ends exactly at slot 4,095 of a blob, of 1 and 2 blobs.
- **Synthetic blocks** are written as `{"count": N, "seed": S}` to keep the file small.
- **A caveat:** `accumulatedFees` in `epoch_program.json` reach 31,709,910,180,000,000, which is
  above 2^53. That is fine for Foundry, but a JavaScript reader would lose precision.

## What was removed, and what of the old scheme remains

**From L1:**
- `EpochProofLib`: `getEpochProofPublicInputs`, `computeEpochProofPublicInputs` and
  `bytes32ToBigNum`.
- `BlobLib` and the mock `BlobLib`: `validateBatchedBlob` and `calculateBlobCommitmentsHash`.
- Propose: the computation and storage of `blobCommitmentsHash`, and the then-unused
  `isFirstCheckpointOfEpoch`.
- `STFLib`: the init value and the getter.
- `CheckpointLog`, `TempCheckpointLog` and `CompressedTempCheckpointLog`: the field. The checkpoint
  log is one storage slot shorter.
- `Rollup` and `IRollup`: `getBlobCommitmentsHash`, `getCurrentBlobCommitmentsHash` and
  `getEpochProofPublicInputs`.
- `test/rollup/libraries/bloblib/blobCommitmentsHash.t.sol`.
- `grep -ri blobCommitmentsHash l1-contracts/src` finds nothing.

**Added to L1:**
- `EpochOutput`, `computeEpochOutputDigest` and `encodeEpochOutput`;
- `BlobLib.validateBlobOpening`;
- `getEpochOutputDigest`;
- the error `Rollup__InvalidBlobInputsLength(expected, actual)`.

`ConstantsGen.sol` and the root rollup's generated Honk verifier are untouched.

**Left in L1:** `validateBlobs` still returns the commitments, because the external
`IRollup.validateBlobs` returns them; propose ignores them.

**From the node:**
- The publisher's comparison of the batched blob with the root rollup's public inputs, its
  comparison with `getEpochProofPublicInputs`, and `reportPublicInputsMismatch`.
- `RollupContract.getEpochProofPublicInputs`.
- `getEthBlobEvaluationInputs` and `BatchedBlob.toFinalBlobAccumulator`, which nothing used any
  more.
- From `ethereum/src/contracts/rollup.ts`: `blobCommitmentsHash` in `CheckpointLog` and
  `getCheckpoint`, and `getBlobCommitmentsHash` and `getCurrentBlobCommitmentsHash`.
- The `TempCheckpointLogField` offsets follow the new layout: `FeeHeader` is 5,
  `InboxRollingHash` 6, each one lower than before. It is the only place the node keeps the
  offsets.
- The integration test's `getCurrentBlobCommitmentsHash` check is gone.
- `blob_batching.test.ts` no longer writes test data into the deleted L1 test.

`blobCommitmentsHash` is now mentioned only in the old circuits' accumulator code: `blob-lib`'s
`BatchedBlob`, `blob_batching.ts`, its tests and `circuit_types`; `noir-protocol-circuits-types`;
and the orchestrator mock in `proof_fails`.

**What remains in the node, and why:** the old rollup circuits take the old blob accumulator as
input, and they still run. So these stay:
- `blob-lib`'s `BatchedBlob`, `BatchedBlobAccumulator` and `circuit_types`;
- the Poseidon2 sponge challenges;
- the orchestrator, which still computes and verifies the batched blob, which the prover node
  then discards;
- `TopTreeJob`'s `buildFinalBlobChallenges`.

`BatchedBlobAccumulator.toFinalBlobAccumulator` was already unused before this work and was left.

**What the node takes from the old orchestrator when it submits a proof:**
- `previousArchive`, `endArchive`, `outHash`, both inbox rolling hashes and `proverId`, from the
  root rollup's public inputs;
- the proof bytes, which the mock verifier ignores.

`D` and `E` are its own. The proving job computes them from the snapshot's checkpoints, in parallel
with the old blob challenges, and the publisher checks `(D, 0, 0, E)` with KZG before sending.

## Tests skipped, and what each waits for

| Test | What was done | Waits for |
| --- | --- | --- |
| `end-to-end/src/single-node/prover/server/full.test.ts`, "makes both public and private transfers" | skipped under real proofs only (`REAL_PROOFS ? it.skip : it`), with a one-line reason; it still runs with `FAKE_PROOFS=1` | an L1 epoch proof verifier that verifies a proof of the epoch program's digest |

These were reviewed and kept, because none needs a real epoch proof accepted on L1:
- `full.test.ts`'s other three tests;
- `prover/client/client.test.ts` and `bench/tx_stats_bench.test.ts`;
- `upload_failed_proof`, `snapshot_sync`, `inactivity_setup` and `wallet_service`;
- `spartan/n_tps`;
- `proof_fails.parallel`, whose proof is rejected by the deadline.

No L1 test deploys the real verifier and submits an epoch proof, so none was skipped.

## Tests

### L1 (`forge test`)

| State | Suites | Passed | Failed | Skipped |
| --- | --- | --- | --- | --- |
| Baseline (`53f0e4516b`) | 235 | 1433 | 0 | 9 |
| Milestone 3 | 236 | 1440 | 0 | 9 |
| Milestone 5, on the regenerated fixtures | 236 | 1444 | 0 | 9 |
| Milestone 6 | 235 | 1443 | 0 | 9 |

- **Milestone 3, seven tests on `epoch_program.json`:**
  - the header hashes;
  - the digest, after the encodings are compared;
  - a loop that changes each of the 13 + 3n values in turn, and each change changes the digest;
  - the precompile accepts the opening, and rejects it with `D` and `E` swapped, with `E` at
    infinity or equal to `D`, and at any other length.

  The digest test was seen to fail first.
- **Milestone 5, new tests:**
  - `testRevertBlobInputsOfAnotherLength` (fuzz);
  - `testRevertWhenVerifierRejectsTheProof`;
  - `testVerifierReceivesTheEpochOutputDigest`: one public input, equal to the getter's, and the
    proof passed unchanged;
  - `testOpeningOfAnotherRangeChangesTheDigest`.
- **Milestone 5, adapted tests:**
  - the five old getter tests became `getEpochOutputDigest` tests, against a digest assembled from
    the rollup's getters and storage;
  - every existing proof submission test was kept, including partial epochs, escape hatch and gas
    benchmarks.
- **Milestone 6:** one test fewer, the deleted `blobCommitmentsHash` test. `FeeHeaderOverflow`'s
  fee header offset moved from +6 to +5, with the shorter checkpoint log.
- **Lint and size checks:** `forge fmt --check`, solhint (0 errors) and
  `scripts/check_contract_sizes.sh` pass.

### The node

| Test | Baseline | After milestone 5 | After milestone 6 |
| --- | --- | --- | --- |
| `blob-lib` unit | 68/68 | 85/85 | 85/85 |
| `prover-node` unit | 258/258 | 261/261 | 261/261 |
| `l1_publisher.integration.test.ts` (no generate) | 15/15 | 15/15 | 15/15, committed fixtures unchanged |
| e2e `single-node/proving/cross_chain_public_message` | 1/1 | 1/1 | 1/1 |
| e2e `single-node/proving/default_node` (epochs of several checkpoints) | 3/3 | 3/3 | 3/3 |
| e2e `multi-node/block-production/proposed_chain`, multi-block case (a proved checkpoint of 5 blocks) | 1 pass | 1 pass | 1 pass |
| e2e `single-node/prover/server/full.test.ts`, `FAKE_PROOFS=1` | 4/4 | 4/4 | 4/4 |
| e2e `proof_fails.parallel` | not run | 2/2 | 2/2 |
| e2e `upload_failed_proof` | not run | 2/2 | 2/2 |

- **The new `blob-lib` tests:**
  - every value of the 5 vector cases;
  - the precompile accepts each opening and rejects mixed or swapped ones;
  - a prefix range gives the prefix's values;
  - empty or overfull checkpoints are rejected.
- **The new `prover-node` tests:**
  - the session submits its checkpoints' opening, which the precompile accepts;
  - the publisher sends `D` then `E` as 96 bytes;
  - it refuses an opening the precompile rejects.
- **In the end-to-end runs:** proof submission calldata is 96 bytes smaller (2,212 → 2,116), with no
  reverts.
- **Several blobs per checkpoint:** no end-to-end test proves such a checkpoint
  (`block-building/multiple_blobs` has no prover node). The vector cases cover it.

### `gen_epoch_fixture.sh`

Run once at `HEAD`, with its output in the scratchpad; the committed fixture is not replaced. It ran
on `ANVIL_PORT=8546` at the user's request, in parallel with the node's end-to-end tests.

- **It completes.** The end-to-end test passes: 10 transactions (5 private, 5 public) in 3
  checkpoints of one block each, with 216, 112 and 8 blob fields.
- **bb proves every tx base:**

  | Tx base | Gates | log_n | Proving time | Peak memory |
  | --- | --- | --- | --- | --- |
  | private | 1,550,900 | 21 | 6.7 s | 1.87 GB |
  | public | 1,639,555 | 21 | 9.3 s | 1.99 GB |

- **The VKs:** the script reports the tx base VKs "up to date". The new fixture's
  `vks/{private,public}` equal the compiled-in copies byte for byte.
- **`avm-sim epoch run` on the new fixture:** it succeeds with the compiled-in VKs, and L1's check
  of `(D, 0, 0, E)` passes. Its digest is `0xf168ce94…942c`.
- **No side effects:** it wrote no exported file, since its output was not `testdata/epoch`, and
  left no tracked file changed. Its temporary end-to-end test copy was removed.

At the end, at `HEAD`:
- `cargo test -p avm-sim-tests --test exports --test epoch` passes 3 and 31 tests;
- `labs-patches/bootstrap.sh check` passes.

- **After milestone 6, more node tests:**
  - `ethereum`'s `rollup.test.ts` and `chain_state_override.test.ts`: 70/70.
  - `fee_predictor.test.ts`: 12/12.
  - The archiver: 824/824.
- **Red/green on the layout:** with the new contracts and the old offsets, three `rollup.test.ts`
  tests failed. Each writes a temp checkpoint log field and reads it back through L1's getters.
  With the fixed offsets they pass.
- **One crash, not reproduced:** the first full archiver run crashed a jest worker with a V8 fatal
  error (`array_buffer_allocator`). The two suites that had not reported pass alone, and the next
  full run passed.

### `avm-simulator-rs`

- The workspace: 304 tests pass before, 311 after, 0 fail. clippy with `-D warnings` and
  `cargo fmt --check` are clean.
- `gen_tx_base_vks.sh --check` passes, and fails after one byte of a VK copy is changed.

## Gas and sizes

Gas is with the mock verifier, from the existing benchmarks (bootstrap's `gas_report`,
partial-epoch-proof and `gas_benchmarks.py` commands). The committed gas reports were regenerated
(`aa037a5d38`); before, they were already about 100 gas off what `HEAD` produced.

| Operation | Before | After | Change |
| --- | --- | --- | --- |
| propose, no validators (average) | 198,687 | 186,714 | −11,973 |
| propose, with validators | 327,110 | 315,111 | −11,999 |
| `submitEpochRootProof`, 1 checkpoint | 656,946 | 643,025 | −13,921 |
| `submitEpochRootProof`, 8 checkpoints | 955,252 | 947,204 | −8,048 |
| `submitEpochRootProof`, 16 checkpoints | 1,240,308 | 1,238,799 | −1,509 |
| `submitEpochRootProof`, 32 checkpoints | 1,718,290 | 1,730,545 | +12,255 |
| gas benchmark average, no validators | 909,164 | 921,230 | +12,066 |
| gas benchmark average, with validators | 1,491,230 | 1,504,154 | +12,924 |

- **Propose** saves the `blobCommitmentsHash` computation and its storage.
- **Proof submission** saves a fixed amount: the verifier gets one public input in place of the
  root rollup's array of about 160 words. The output's encoding then costs about 840 gas per
  checkpoint.
- **Not pursued:** assigning the fee structs field by field saved only about 900 gas at 32
  checkpoints, and was dropped. A single-buffer encoder written with `mstore` could recover more,
  at some cost in readability.

Runtime sizes, in bytes, default / production profile. The limit is 24,576.

| Contract | Before | After | Change |
| --- | --- | --- | --- |
| `Rollup` | 24,222 / 24,222 | 23,970 / 23,970 | −252 |
| `EpochProofExtLib` | 16,417 / 16,406 | 16,925 / 16,915 | +508 / +509 |
| `RollupOperationsExtLib` | 20,289 / 19,990 | 19,903 / 19,616 | −386 / −374 |
| `ValidatorOperationsExtLib` | 24,138 | 24,138 | none (438 under the limit) |
| `RollupCore`, `RewardExtLib`, `AttesterExitExtLib`, `HonkVerifier` | | | unchanged |

## What is not done

- **The real verifier** (section 9, item 1). With the mock, a wrong digest shows nowhere at run time.
  The tests guard against it instead:
  - `testVerifierReceivesTheEpochOutputDigest` checks what the verifier receives;
  - milestone 3's tests check the digest on the program's own values.

  The skipped end-to-end test comes back with the real verifier. The digest is 256 bits, larger
  than the BN254 scalar field.
- **The node runs the epoch program** (section 9, item 2). It still takes the archives, the out
  hash, the inbox rolling hashes and the prover id from the old orchestrator's root rollup public
  inputs.
- **Removing the old rollup circuits, the orchestrator and the old accumulator** (section 9,
  item 3).
- **Other ways to pin the tx base circuits** (section 9, item 4). The program's build depends on the
  circuits' build.
- **A cheaper output encoder in Solidity**, for the +12 k gas at 32 checkpoints.
- **An operator changelog entry** for the prover node's new submission was not added. The plan
  does not ask for one.
- **The SP1 AVM check's +1,980 cycles** are unexplained.

## Risks, as they stand

- **The node's `D` and `E` differ from the program's.** They do not, on any of the 5 vector cases
  or on the fixture. The vector file is the only guard while the verifier is a mock; a test fails
  if it goes stale against the program.
- **The split of a checkpoint's fields by block.** The node splits by block, as `blob_data.rs`
  does. The vector cases of several blocks, including a block that crosses into the next blob,
  agree.
- **The mock verifier hides mistakes.** `testVerifierReceivesTheEpochOutputDigest` and milestone 3's
  tests on the program's values are the guards.
- **The compiled-in VKs go stale.** A change in a tx base circuit changes the VK files at the next
  fixture generation. `gen_epoch_fixture.sh` refreshes the copies, and the script's `--check` and
  `the_compiled_in_tx_base_vks_are_the_fixtures` show a stale copy.
- **The storage layout changed.** The checkpoint log is one slot shorter. The node keeps the offsets in one place, `TempCheckpointLogField`, which follows
  it. The cheat codes and the propose simulation's overrides use it, and the tests that write
  fields and read them back through L1 fail with the old offsets and pass with the new.
- **Contract size:** `Rollup` is 606 bytes under the limit, 252 more than before.
  `ValidatorOperationsExtLib` (438 under) is unchanged.
- **The compact fee prefix.** The fees of a prefix already proven and accounted for come from
  calldata, and only the proof binds them. With the mock verifier nothing checks them; they are
  not used for rewards, since `verifyHeaders` requires full headers for anything rewards consume.
- **A rejected opening consumes all the gas forwarded to the precompile**, as the old batched check
  did.
- **Review of the chained `alpha`** (section 9, item 6): L1 now depends on it and on dropping
  `blobCommitmentsHash`. Neither has been reviewed.
