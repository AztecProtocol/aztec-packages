# The block header's two hinted fields: report

Results of `BLOCK_HEADER_PLAN.md`, 2026-11-20. The conclusion and the numbers come first. After
them come each milestone, what the plan broke, the places that build or check the two fields, what
changed from the plan, and the risks.

## Status

| Milestone | State |
| --- | --- |
| 1. The tree in the epoch program, as defined today | done; the hint removed; **the pinned digest did not move** |
| 2. What today's definition costs | done (ZisK, thin LTO) |
| 3. Noir | done; only the old tx bases' and block roots' ACIR changed |
| 4. The node | done, as labs patch 5 |
| 5. The program's switch and the fixtures | done; both fixtures regenerated |
| 6. The guests, measured | done in ZisK (thin LTO only) and SP1, totals and split |
| 7. Report | this file |

**The block and checkpoint headers hold no hint any more.**

All commits are local, on `fc/avm-sim-rs`, none pushed:

| Commit | |
| --- | --- |
| `dd9657ce79` | feat: the epoch program computes each block's tx effects tree root, as defined today; its hint removed; one function for the unbalanced shape |
| `7b60510244` | test: each block's tree is of its blob fields, and its root depends on every category, the fee, the revert code and the order |
| `92c55fd906` | feat(labs): patch 5 (the SHA-256 category hash, a zero sponge blob hash); the test vector and its generator |
| `cb5c227fc9` | feat(noir-projects): the SHA-256 category hash, a hint in the old tx bases; the old block roots write a zero sponge blob hash |
| `d99128e15c` | chore(noir-projects): the block-root and higher sample inputs, regenerated |
| `58dcd1f1d8` | feat: the program's switch, with the regenerated `testdata/epoch` and its pinned digest |
| `f37b90ae3a` | test: the tree against the node's test vector |

`848de7c4d8`, which drops the wasm32 and bare-metal RISC-V build checks, landed in the same range
but is not part of this plan.

No guest documentation or lockfile changed, so the plan's sixth commit does not exist.

Milestones 3 and 4 were done by two agents in parallel, at your request: one for Noir and one for
the node. I reviewed both diffs, cross-checked their pinned values, and made the commits.

**Fixtures.** Both were regenerated with the messages work's schedules, and have the same shape as
before: the same transactions, blob fields, categories and blocks.

- **`testdata/epoch`** (committed): 10 transactions in 3 checkpoints, schedule `2,2,0`. It took
  4 min.
- **`corpus/epoch-32`** (not committed): 39 transactions in 4 checkpoints, made with
  `gen_epoch_fixture.sh -s 16,15,0,1 -R corpus/epoch-32-raw -o corpus/epoch-32`. It took 11.5 min.
- **The previous 39-tx fixture** (`corpus/epoch-32-messages`, the subject of milestone 2) stopped at
  "a transaction's anchor block" on the new code, and has been deleted.

## Conclusion

- **The program computes `tx_effects_tree_root`.**
  - `TxEffect::write` hashes each category from the slice of blob fields it has just written
    (`blob_data.rs`), so the blob and the tree cannot differ.
  - The class log's category is its address and the kernel's log hash. The channel check has
    already tied that hash to the log's fields.
- **`sponge_blob_hash` is zero** in every block header: in the program, the node, and the old
  block roots.
- **Node, Noir and Rust agree on the new definition, and every check passed on its first run.**
  - The test vector: blob fields, the seven category hashes, the categories hash and the leaf of
    5 transactions, and the roots of blocks of 1, 2, 3 and 5.
  - The three pinned values in `tx_effect.nr` and `tx_effect.test.ts`.
  - Both regenerated fixtures: every block header, archive root, checkpoint header and blob field
    is the node's.
- **The old circuits and the node agree too.** The 19 prover-client orchestrator tests run the
  old circuits on blocks with transactions and compare the header hashes. Before the circuits
  were recompiled, 17 of them failed on `txEffectsTreeRoot` alone; after, all pass.
- **Part A checked the tree as defined today on today's fixtures first.** Every computed root
  equalled the node's hint, and the pinned digest did not move.
- **The cost.** On the 39-tx fixture:
  - computing the tree as defined today would have cost **8.56 M** ZisK steps;
  - the sponge would have cost about another **6.1 M** (557 permutations);
  - the new definition costs **2.63 M**, 69% less than the old tree alone.

  Almost all of what is left is the Poseidon2 part: about 5.9 permutations per transaction,
  64.7 k steps. The SHA-256 categories cost 0.10 M in all.
- **The epoch total** is 76.97 M thin steps on 39 txs (about 75.8 M fat, estimated), against
  74.64 M thin for the messages work: **+3.1%** for a header with no hint.

## Numbers

ZisK steps with `--no-dma`, **thin LTO only** (see "What changed from the plan"). SP1 numbers are
executor cycles. Every run's committed digest equals the native run's.

**Totals, on the regenerated fixtures:**

| Epoch | txs | ZisK steps (thin) | per tx | fat, estimated | SP1 cycles | per tx |
| --- | --- | --- | --- | --- | --- | --- |
| `testdata/epoch` | 10 | 31,905,619 | 3,190,561 | ~30.8 M | 57,031,736 | 5,703,173 |
| `corpus/epoch-32` | 39 | 76,965,579 | 1,973,476 | ~75.8 M | 138,459,217 | 3,550,236 |

- **The fat estimate** divides by the thin/fat ratio `MESSAGES_REPORT.md` measured on the same
  shapes: 1.0351 for 10 txs, 1.0156 for 39.
- **Against `MESSAGES_REPORT.md`:**

  | | 10 txs | 39 txs |
  | --- | --- | --- |
  | thin ZisK steps | 31.04 M → 31.91 M (+2.8%) | 74.64 M → 76.97 M (+3.1%) |
  | SP1 cycles | 54.49 M → 57.03 M (+4.7%) | 131.2 M → 138.5 M (+5.5%) |

  The differences are the tree, give or take about 0.3 M from the regenerated fixtures' contents.
- **Part A,** the tree as defined today, measured 32.53 M and 83.21 M thin.

**The tree, before and after.** Measured by computing the part a second time under
`core::hint::black_box`. The tree cannot be removed: later blocks are anchored to the epoch's own
headers. The baseline is the build at the same commit.

| ZisK steps (thin) | 10 txs | 39 txs | unit cost |
| --- | --- | --- | --- |
| **Before**: Poseidon2 categories (79 and 554 permutations) | 864,999 | 6,029,531 | ~10.9 k per permutation |
| **Before**: categories hash, leaf, nodes (58 and 231 permutations) | 634,184 | 2,526,003 | ~10.9 k per permutation |
| **Before**: tree | 1,499,183 | 8,555,534 | 150 k and 219 k per tx |
| **After**: SHA-256 categories (113 and 797 compressions) | 21,112 | 102,818 | 73–117 per field, 129–187 per compression |
| **After**: categories hash, leaf, nodes (58 and 231 permutations) | 633,809 | 2,524,755 | ~10.9 k per permutation; 63–65 k per tx |
| **After**: tree | 654,921 | 2,627,573 | 65 k and 67 k per tx |
| **Saved** | 844,262 (56%) | 5,927,961 (69%) | the categories 41× and 59× cheaper |
| *The sponge, if computed (not run)* | ~1.23 M (113 permutations) | ~6.07 M (557 permutations) | the checkpoints' blob fields ÷ 3 |

- The two parts measured apart add up to the total measured directly. In Part A:
  - the parts summed to 1,499,183 and 8,555,534;
  - the change against the messages work's thin baseline was 1,495,729 and 8,564,916.
- The categories hold 180 and 1,414 fields (the transactions' blob fields are 312 and 1,633).
- Per category field, the old categories cost 4.3 to 4.8 k steps; the new ones cost 73 to 117.

| SP1 cycles | 10 txs | 39 txs | unit cost |
| --- | --- | --- | --- |
| **After**: SHA-256 categories | 96,176 | 612,224 | 433–534 per field |
| **After**: categories hash, leaf, nodes | 1,842,642 | 7,342,376 | ~31.8 k per permutation; 184–188 k per tx |
| **After**: tree | 1,938,818 | 7,954,600 | 194 k and 204 k per tx |
| *Before, estimated from the permutations* | ~4.4 M | ~25 M | 137 and 785 permutations at 31.8 k |

**Against the plan's estimates:**

| | Estimated | Measured |
| --- | --- | --- |
| Poseidon2 per transaction | 75 k steps for 6 permutations | 64.7 k for about 5.9 |
| SHA-256 per blob field | 42 steps | 73–117 |
| Today's tree on 32 transfers | about 10 M | 8.56 M on 39 txs |
| Tree and sponge as defined | about 16 M | 14.6 M on 39 txs |

The SHA-256 is cheaper per compression than the estimate assumed. Per field it costs more because
each field is converted from Montgomery form to 32 bytes. That part is small in absolute terms.

**The guests' checks.**

| Check | Result |
| --- | --- |
| `zisk.sh check` (the AVM guest on the fixture's first public transaction) | 636,876 steps |
| `sp1.sh check` | 1,495,476 cycles |

Both commit the native guest's summary.

**The old rollup circuits' gate counts** (`bb gates`, from the Noir agent):

| Circuit | Before | After |
| --- | --- | --- |
| `rollup_tx_base_private` | 2,623,487 | 2,588,781 (−34,706) |
| `rollup_tx_base_public` | 4,377,517 | 4,224,369 (−153,148) |
| `rollup_block_root`, `_single_tx`, `_no_txs` | 1,552,608 / 771,829 / 66,927 | −112 each |

## Milestone 1: the tree in the epoch program

- **`tx_effects.rs`** holds the category hash, the categories hash, the leaf, the node and the
  root. The category hash is its own function, which Part B replaced.
- **`TxEffect::write` returns the leaf.**
  - It records where each category's slice ends while it writes, then hashes the slices.
  - `ClassLog` carries the kernel's log hash next to the log's fields; `state::class_log` gives
    it after the channel check.
- **One function gives the unbalanced shape (`unbalanced.rs`), with the node as a parameter.** It
  serves:
  - the out hash;
  - the wonky trees (a node whose child is zero is the other child);
  - the checkpoint's block headers hash;
  - the tx effects tree.

  The block headers hash's TypeScript vectors and the out hash's vectors still pass.
- **The input.** `Block::tx_effects_tree_root` and its reading in `fixture.rs` are gone, and the
  format version went to 8.
- **Tests.**
  - Unit tests: an empty block's root is 0; one transaction's root is its leaf; a zero leaf is
    not skipped; the shape on 0, 1, 4 and 7 leaves.
  - The Noir and TypeScript pinned leaves: the effect with every category filled, and the empty
    effect. Both passed on the first run.
  - The hint test in `epoch.rs` kept its anchor half by changing the sponge hint instead, until
    milestone 5 removed the whole test.
  - `the_tx_effects_roots_are_of_the_blob_fields...` decodes each transaction's blob fields back
    into effects, checks that `write` gives the same fields back, and compares the root with the
    header's.
  - `the_tx_effects_root_depends_on_every_category_the_fee_the_revert_code_and_the_order` changes,
    in turn: one field in each of the seven categories, the fee and the revert code. It also
    swaps two transactions. Each change gives another root.

  These last two hold under either definition, so they landed in Part A.

## Milestone 2: what today's definition costs

See "Numbers": 1.50 M and 8.56 M steps, about 10.9 k per permutation. 8.56 M is 10.3% of the
39-tx epoch's 83.2 M thin. Most of it is the private logs' category: 1,138 of the 1,414 category
fields, and 395 of the 554 category permutations.

## Milestone 3: Noir

- **`tx_effect.nr`.**
  - `compute_tx_effect_category_hash` is unconstrained SHA-256 (`sha256_var`, as
    `compute_contract_class_log_payload_digest`), and asserts `length <= N`.
  - The seven hashes come from `compute_tx_effect_category_hashes`, which
    `compute_tx_effect_categories_hash_inputs` calls in an `unsafe` block.
  - The tx start marker, the categories hash and the leaf stay constrained. No signature changed,
    so the old tx bases needed no edit.
- **The old block roots.** `create_block_header_and_end_sponge_blob` writes `sponge_blob_hash: 0`
  and no longer squeezes a copy of the sponge. The sponge still goes to the checkpoint root.
- **`block_header.nr`:** `sponge_blob_hash` is "Unused. Always zero."
- **Tests.**
  - New: the category hash equals a hand-built `sha256_to_field` of the separator's and the
    fields' bytes; an empty category is 0; a length above the array is rejected.
  - The test helpers compute the hash independently.
  - `types`: 440 tests pass. `rollup_lib`: 392 pass.
- **ACIR, compared on 85 artifacts:**

  | Artifacts | ACIR |
  | --- | --- |
  | The 54 private kernel artifacts, the hiding kernels, `chonk_verifier_public`, the parity circuits | identical |
  | The 4 new circuits in `avm-simulator-rs/noir` (the tx bases and the Chonk wrappers) | identical |
  | 9 old rollup circuits | identical |
  | The old tx bases and block roots, 9 artifacts with their `_simulated` variants | changed, as expected |
- **The protocol contracts' bytecode is unchanged**, so the class ids and the genesis constants do
  not move.
- **Sample inputs.**
  - The 9 block-root and higher `Prover.toml`s were regenerated with
    `regenerate_rollup_sample_inputs`, and each executes with the tree's `nargo`.
  - The old tx bases' tomls were not regenerated (see "What the plan broke").

## Milestone 4: the node

Labs patch 5, `labs-patches/0005-…`:

- **`tx_effect.ts`.** The category hash is
  `sha256ToField([be4(DOM_SEP__TX_EFFECT_CATEGORY_HASH), ...fields])`. The new public
  `computeTxEffectCategoryHashes()` gives the seven hashes.
- **A zero `spongeBlobHash`** is written in:
  - `block-building-helpers.ts`, twice;
  - `block-proving-state.ts::buildBlockHeader`, a third place the plan did not name;
  - `archiver/src/l1/data_retrieval.ts`.
- **The light checkpoint builder** (the sequencer and the validators' re-execution) no longer
  keeps a blob sponge, which only fed the header. It keeps the one check the sponge enforced: a
  block whose blob fields overflow the checkpoint's blobs is rejected.
- **The comments** in `block_header.ts` and `blob-lib/src/hash.ts`.
- **Tests pass:**

  | Suite | Tests |
  | --- | --- |
  | stdlib | 1,375 |
  | blob-lib | 68 |
  | archiver | 824 |
  | validator-client `checkpoint_builder` | 47 |
  | the light builder and `block-proving-state` | 23 |
  | sequencer-client `l1_publisher.integration` (anvil) | 15 |
  | the prover-client orchestrator suites, after the circuits were recompiled | 19 |

  The three pinned values in `tx_effect.test.ts` moved to the values Noir computes.
- **The test vector.**
  - `scripts/gen_tx_effects_vectors.mjs` writes `testdata/tx_effects/vectors.json`.
  - It holds 5 transactions, 3 of them with every category filled (2 reverted) and 2 with only a
    nullifier, and blocks of 1, 2, 3 and 5.
  - The script also checks each category hash against an independent `node:crypto` SHA-256.
  - Rust checks it in `tests/tx_effects.rs`.
  - Noir pins the same definition through `tx_effect.nr`'s three values, which TypeScript pins
    too, so one source feeds all three languages.

## Milestone 5: the switch and the fixtures

- **The program.** `category_hash` is `sha256_to_field` of the separator's 4 big-endian bytes and
  the fields' 32 each. `sponge_blob_hash` is `Fr::ZERO`. `Block::sponge_blob_hash` is gone, and the
  format version went to 9.
- **Both fixtures regenerated.** The new digest is `3a233c19…89c5`.
- **Tests.**
  - All 29 epoch tests pass on both fixtures, and so do the 3 vector tests and the whole
    workspace.
  - `the_blob_fields_hash_to_the_nodes_sponge_blob_hashes` and the header hint test are gone.
  - The tree test also checks that every header's sponge blob hash is zero.
  - On both fixtures, every block with transactions has a non-zero root, and the empty block a
    zero one.

## What the program still takes as a hint or an unchecked input

| Input | How the program obtains or checks it |
| --- | --- |
| `previous_archive_root` | input, into the output; the previous block's header must be its last leaf; L1 compares it |
| `previous_inbox_rolling_hash` | input, into the output; **L1 must compare it** with the value stored for the checkpoint before the range |
| the range's start | assumed to be the first checkpoint of an L1 epoch; **L1 must check it** |
| the epoch's constants | checked against every block and kernel; into the output |
| each block's global variables | checked, and bound to L1 through the header hashes |
| each block's `tx_effects_tree_root` | **computed** from the blob fields it writes |
| each block's `sponge_blob_hash` | **zero** |
| each block's L1-to-L2 messages | computed into the message tree and the rolling hash |
| contract class log fields | checked against the kernel's log hash |
| blob commitments and KZG proof | checked through `blobs_hash` and L1's point evaluation |
| the trees' witness | checked against the trees' roots |
| public simulations' contract DB answers | checked |
| the tx base proofs' IPA claims | **unchecked** |

The block headers and the checkpoint headers hold no hint.

## What the plan broke, and did not fix

- **The old tx bases' `Prover.toml`s are stale.**
  - Regenerating them needs the e2e prover full test, which barretenberg's CLAUDE.md says to run
    only when asked.
  - They still execute: the Noir agent ran all 16 `circuits_to_execute` with `nargo execute`.
  - Their leaves are of the old definition.
- **The old tx bases constrain neither the category hashes nor the class log's fields.** The
  epoch program checks both. This was a decision of the plan.
- **VKs.**
  - The old tx bases', the old block roots' and the VK tree root changed.
  - The kernels', the new tx bases' and the Chonk wrappers' did not: their ACIR is
    byte-identical.
  - `network_compatibility.test.ts` already failed on the VK tree root; it was not run, and its
    pins were not touched.
- **A node with data synced under the old definition** holds old headers and leaves. A resync
  recomputes the headers, so their hashes differ from L1's. This is the expected hard fork of a
  definition change.
- **Older corpora were deleted after this report was first written.** Their node headers held
  the old roots: `corpus/epoch-32-messages` stopped at "a transaction's anchor block".
  - Deleted: `epoch-32-messages`, `epoch-32-classlogs` and its raw directory, `epoch-72` and its
    raw directory, `epoch-msgs-raw`.
  - Kept, because they are current and pass: `epoch-32` and `epoch-32-raw`, `epoch-raw`, the AVM
    corpus (54 inputs match the C++ simulator), and `chonk` (every flow verifies).
  - The decode and wire tests run on the epoch fixture's public transactions instead of
    `minimal_tx` (`c4b3779ec2`).
- **To know:**
  - The two Noir blob accumulator tests took about 21 min each under the agent's 16-CPU cap; CI
    gives them 20 min. They are unrelated to this change, and I did not check whether they were as
    slow before.
  - The light builder's new capacity check has no test of its own: it needs a block over the blob
    limit.

## Where the two fields are built or checked

**TypeScript** (`labs/yarn-project/`):

| Place | Field | What it does |
| --- | --- | --- |
| `prover-client/src/orchestrator/block-building-helpers.ts`, `buildHeaderFromCircuitOutputs` and `buildHeaderAndBodyFromTxs` | both | builds them: sponge zero, root computed |
| `prover-client/src/orchestrator/block-proving-state.ts`, `buildBlockHeader` | both | builds them: sponge zero; the root from the old circuits' outputs |
| `archiver/src/l1/data_retrieval.ts` | both | rebuilds them from a blob: sponge zero, root recomputed |
| `txe/src/utils/block_creation.ts` | both | builds them: sponge already zero |
| `world-state/.../native_world_state.ts::buildInitialHeader` | both | genesis, `BlockHeader.empty()`: zero in both |
| `validator-client/src/proposal_handler.ts` | the whole header | checks it equals the proposal's |
| `prover-client/.../checkpoint-sub-tree-orchestrator.ts` | the header hash | checks the circuits' header hash against the built one |
| `archiver/src/modules/tx_effects_tree_resolver.ts` | the root | checks the rebuilt root against the header's |
| `archiver/src/modules/checkpoint_ingestor.ts` | the whole header | checks the proposed header equals the calldata's |

The sequencer and the validators' re-execution build headers through the light checkpoint
builder, which calls `buildHeaderAndBodyFromTxs`.

**Noir:**

- `block_rollup_public_inputs_composer.nr` is the only place that builds a header. Its root is
  accumulated through the tx bases (`tx_base_public_inputs_composer.nr`) and the tx merges
  (`merge_tx_rollups.nr`).
- `block_header.nr` serializes and hashes the header.
- Nothing in Noir reads either field outside the header's hash. Neither aztec-nr nor the
  contracts mention them.

**C++:** `reference_world_state.cpp:970` and `wsdb/.../world_state.cpp:1048` hash only the
genesis header, with zero in both fields. No change.

**Nothing builds a genesis header with a non-zero value in either field.**

## What changed from the plan

- **Thin LTO only.** You stopped the fat build for the totals, so every ZisK number is thin. Fat
  is estimated from the thin/fat ratio the messages work measured on the same fixture shapes.
- **Subagents.** Milestones 3 and 4 were done by two agents, at your request.
- **Commit order.**
  - The node's patch (`92c55fd906`) landed before Noir (`cb5c227fc9`).
  - The block-root sample inputs have their own commit.
  - The tree's dependence test landed in Part A, since it holds under either definition.
  - The vector test is its own commit after the switch.
- **Measurement by duplication.** Removing the tree would break the anchor checks of transactions
  anchored to the epoch's own blocks. So each part was computed twice, and the second computation
  measured.
- **The node's light checkpoint builder** lost its blob sponge, beyond writing zero, and kept its
  capacity check.
- **A third header builder** in the orchestrator, `block-proving-state.ts`.
- **SP1 milestone 2** was not measured. The table gives an estimate from the permutation count.

## Risks, as they stand

- **The tx-base sample inputs are stale** until someone runs the e2e prover full test with
  `AZTEC_GENERATE_TEST_DATA=1 FAKE_PROOFS=1`.
- **Proofs of single effects in circuits cost more.** A circuit proving one note hash pays for its
  whole category at its largest size, in SHA-256 blocks. This is the price of the decision; see
  the plan's section 9, item 2.
- **A checkpoint with several blocks** is still covered only by the vectors (blocks of 1 to 5
  transactions) and synthetic tests. The fixtures have one block per checkpoint.
- **A reverted public transaction** is on no fixture. Its revert code is in the marker, and the
  vector covers reverted effects, but no fixture runs one end to end.
- **`sponge_blob_hash` stays in the header** until the field is removed (section 9, item 1). It
  costs one zero in the header's hash.
