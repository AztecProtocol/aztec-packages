# The block header's two hinted fields: plan

A plan for an agent that has not seen the discussion behind it. Sections 1 to 4 give the context,
section 5 the design, section 7 the work. When you finish, write `BLOCK_HEADER_REPORT.md` at the
repository root, in the form of `BLOBS_REPORT.md`.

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
public transactions on a Rust AVM simulator (`avm-sim-core`), does all tree insertions, builds
each checkpoint's blob data and proves that L1's blobs hold it. The reports at the repository
root describe each step: `WORLD_STATE_REPORT.md`, `BLOBS_REPORT.md`, `CLASS_LOGS_REPORT.md` and
`MESSAGES_REPORT.md`. Read them before you start.

The program builds every block's header, hashes it and appends the hash to the archive. After
the messages work, two fields of the block header are the last values the program takes from
its input and copies into a header without a check (`input.rs::Block`, `state.rs` where
`BlockHeader` is built):

- `sponge_blob_hash`, a Poseidon2 hash of the checkpoint's blob fields up to the block;
- `tx_effects_tree_root`, the root of a tree with one leaf per transaction of the block, each
  leaf a hash of the transaction's hash and effects.

A block header with a wrong `tx_effects_tree_root` would be in the proven archive. Anyone who
later proves "this transaction was in that block and had these effects" against it would prove
something false.

Both fields are Poseidon2 over all the blob fields, as the protocol defines them today. A
Poseidon2 permutation costs 12 to 13 k ZisK steps and takes three fields; SHA-256 costs 42 steps
per field (`CLASS_LOGS_REPORT.md`). Computing both as defined would add an estimated 16 M steps
to the 60 M of the 32-transaction epoch.

## 2. The objective

- `sponge_blob_hash` is zero in every block header. Nothing computes it any more.
- `tx_effects_tree_root` is computed by the epoch program. Its definition changes so that the
  hashing over the effects' fields is SHA-256, and only a small fixed part per transaction stays
  Poseidon2.
- Both hints are deleted. The program then builds every header from values it computes.
- The node builds the same headers.
- The cost is measured before and after the change of definition.

## 3. Background

### The sponge blob hash

In the old architecture the rollup circuits absorb each block's blob fields into a Poseidon2
sponge that runs through the checkpoint. It has two uses:

- the checkpoint root circuit compares the final sponge with the real blob fields. This ties the
  blocks' effects to the blobs;
- each block root squeezes a copy of the sponge and puts the result in the block's header
  (`block_rollup_public_inputs_composer.nr::create_block_header_and_end_sponge_blob`). This made
  the header commit to the block's effects, and to those of the checkpoint's earlier blocks.

Both are covered elsewhere now. The epoch program opens the blobs directly: it builds the blob
data from the transactions' effects and proves that L1's blobs hold it (`BLOBS_REPORT.md`). And
`tx_effects_tree_root` commits a header to its own block's effects.

No code reads the header's field. The circuits and the node produce it, and a syncing node
recomputes it when it rebuilds a header from a blob
(`labs/yarn-project/archiver/src/l1/data_retrieval.ts`).

### The tx effects tree

Added in `ae2aaced777` (`feat: tx effects tree including node`). The header's comment in
`types/src/abis/block_header.nr` says why: unlike the sponge, it commits to one block's effects
and lets one membership proof show that a transaction was included and what it produced.

```
leaf            = Poseidon2( DOM_SEP__TX_EFFECTS_TREE_LEAF, tx_hash, categories_hash )
categories_hash = Poseidon2( DOM_SEP__TX_EFFECT_CATEGORIES_HASH,
                             tx_start_marker, transaction_fee, c1, ..., c7 )
c_i             = 0                                                   if the category is empty
                = Poseidon2( DOM_SEP__TX_EFFECT_CATEGORY_HASH, the category's fields )
node            = Poseidon2( DOM_SEP__TX_EFFECTS_TREE, left, right )
```

The tree over a block's leaves is unbalanced, with no entry skipped: its shape depends only on
the number of transactions. One transaction's root is its leaf. A block without transactions has
root 0.

The **tx start marker** is the first blob field of a transaction: one field packing the revert
code, the count of each kind of effect, the logs' lengths and the number of blob fields.

The seven categories, in order. Each preimage is the category's slice of the transaction's blob
fields, except the last:

| # | Category | Preimage | Largest size |
| --- | --- | --- | --- |
| 1 | Note hashes | the note hashes | 64 fields |
| 2 | Nullifiers | the nullifiers | 64 fields |
| 3 | L2-to-L1 messages | the message hashes | 8 fields |
| 4 | Public data writes | slot and value of each write | about 128 fields |
| 5 | Private logs | each log's length, then its fields | about 1,088 fields |
| 6 | Public logs | each log's length and contract address, then its fields | 4,096 fields |
| 7 | Contract class log | the emitter's address and the log's hash as the kernel outputs it | 2 fields |

References: `types/src/blob_data/tx_effect.nr` (the functions and their comments),
`labs/yarn-project/stdlib/src/tx/tx_effect.ts` (`computeTxEffectCategoriesHash`,
`getTxEffectCategoryHashPreimages`, `computeTxEffectCategoryHash`),
`stdlib/src/tx/tx_effect_membership.ts`, `stdlib/src/block/body.ts::computeTxEffectsTreeRoot`.

### Who uses the tree

- A syncing node recomputes the root when it rebuilds a header from a blob.
- The node serves a membership witness (`getTxEffectMembershipWitness`): the leaf's position,
  the sibling path and the categories hash.
- `verifyTxEffectMembershipWitness` has no caller outside tests, and no Noir code verifies a
  path. The intended users are a wallet that checks what an untrusted node tells it, and a
  private function that proves a fact about an earlier transaction against a block header it
  gets from `context.get_anchor_block_header()` or `context.get_block_header_at(n)`.

What a circuit would open, and what it costs. A circuit is static, so a category costs its
largest size:

| Claim | What is opened | Today (Poseidon2) | With SHA-256 categories |
| --- | --- | --- | --- |
| Transaction X is in the block | the leaf and the path | about 8 hashes, 1 k gates | the same |
| X did not revert; X paid fee F | the categories hash | 4 more hashes | the same |
| X created this note hash | category 1 | 22 hashes | 32 SHA-256 blocks |
| X emitted this private log | category 5 | about 360 hashes | about 540 blocks |
| X emitted this public log | category 6 | about 1,370 hashes, 140 k gates | about 2,050 blocks |

A Poseidon2 hash is about 100 gates (aztec-nr's "about 3 k constraints" for a 30-level archive
path). A SHA-256 block is a few thousand gates, from memory and not measured.

### How the old circuits compute the tree

The old tx base circuits compute the leaf, constrained
(`tx_base_public_inputs_composer.nr`, `compute_tx_effects_tree_leaf_from_blob_data_sections`).
The tx merges combine the roots (`merge_tx_rollups.nr::accumulate_tx_effects_tree_root`), and
the block root puts the result in the header.

## 4. What changes, and what does not

| Component | Change |
| --- | --- |
| `avm-sim-epoch` | computes `tx_effects_tree_root`; writes zero for `sponge_blob_hash`; both hints and their input fields are removed |
| Noir `types` | the category hash is SHA-256 |
| The old rollup circuits | the tx bases take the category hashes unconstrained; the block roots write zero for the sponge blob hash (section 6) |
| The node (`labs/`, as patches) | the category hash; zero for the sponge blob hash where a header is built or rebuilt |
| `testdata/epoch`, `corpus/epoch-32` | regenerated |
| The guests | rebuilt and measured |
| The block header's layout, the kernels and their VKs, the tx hash, the new tx base circuits, the genesis constants, L1, C++ | **no change** (check each; see the risks) |

## 5. The design

### The sponge blob hash

Zero, in every block header, everywhere a header is built:

- the epoch program (`state.rs`);
- the node, when it builds a block (`prover-client/src/orchestrator/block-building-helpers.ts`,
  two places) and when it rebuilds one from a blob (`archiver/src/l1/data_retrieval.ts`). The
  TXE already writes zero (`txe/src/utils/block_creation.ts`);
- the old block root circuits (`block_rollup_public_inputs_composer.nr`), so that they still
  agree with the node.

The field stays in `BlockHeader`. Say in its comment, in Noir and in TypeScript, that it is
unused and zero. The sponge itself stays where the old checkpoint root needs it.

### The tx effects tree: the new category hash

Only the category hash changes:

```
c_i = 0                                                                    if the category is empty
    = sha256_to_field( be4(DOM_SEP__TX_EFFECT_CATEGORY_HASH) || be32(f_0) || ... || be32(f_{n-1}) )
```

`sha256_to_field` is SHA-256 with the last byte dropped, read as a field, as everywhere else.
The separator is 4 bytes big-endian, as in the inbox rolling hash
(`accumulate_sha256_with_separator`). The preimages are unchanged, and so is the rule for an
empty category. All seven categories use it, the contract class log's too.

The categories hash, the leaf and the tree's nodes stay Poseidon2, unchanged. Per transaction
that is about 6 permutations: 4 for the categories hash, 1 for the leaf and about 1 for a node.

### The tx effects tree in the epoch program

- The preimages of categories 1 to 6 are **the slices the program writes into the blob**
  (`blob_data.rs::TxEffect::write`), and the marker and the fee are the fields it writes first.
  Compute the leaf from the same values, in the same place, so that the blob and the tree
  cannot differ.
- Category 7 needs the contract address and the log's hash from the kernel, not the log's
  fields.
- A block's root is the unbalanced tree of its leaves. `checkpoint.rs::block_headers_hash` has
  the same shape with another separator, and the messages work added an unbalanced root with
  SHA-256. Use one function for the shape, with the node hash as a parameter.
- The root goes into the block's header in `state::run`.

### What is removed from the input

`input.rs::Block::sponge_blob_hash` and `Block::tx_effects_tree_root`, and their reading in
`fixture.rs`. `FORMAT_VERSION` goes up.

### A test vector for the three languages

One transaction's effects with every category filled, one with only a nullifier, and a block of
1, 2, 3 and 5 such transactions: each category hash, the categories hash, the leaf and the
root. Make it with the node's functions after they change, commit it under `testdata/`, and
check it in Rust and in Noir. `tx_effect.nr`'s tests already hold values of this kind
(`test_data_tx_effect_leaf`); find how they are made and keep one source.

## 6. Decisions

Made by the user:

| Decision | |
| --- | --- |
| `sponge_blob_hash` is fixed to zero now | no change to the header's layout or to the kernels' VKs |
| The field is to be removed from the block header completely, later | section 9, item 1 |
| The tree is a hybrid: SHA-256 for the category hashes, Poseidon2 for the categories hash, the leaf and the nodes | inclusion, the revert code and the fee stay cheap to prove in a circuit; the guest pays about 6 permutations per transaction |
| The structure of the categories is reviewed later | section 9, item 2 |
| The old rollup circuits may be changed where this plan breaks them. The old tx bases need not constrain the categories | the epoch program checks them; the old tx bases' and block roots' VKs and the VK tree root may change |
| The node stack may change, through the patch series | the definition cannot change without it |

Made in this plan; say in the report if you changed one:

| Decision | Why |
| --- | --- |
| The old tx bases take the seven category hashes from an unconstrained computation, and still compute the categories hash and the leaf constrained | SHA-256 over up to 5,450 fields is too large for a circuit; the epoch program checks the categories now. The class logs work did the same with the class log's fields |
| The old block roots write zero for the sponge blob hash | they then still agree with the node on every header |
| The category hash keeps its separator, as a 4-byte prefix | as the inbox rolling hash |
| The program first computes the tree as it is defined today, on today's fixtures | it checks the slices, the marker, the leaf and the shape against the node before anything else changes, and it measures what the change saves |

## 7. What to do now

### Before you start

1. **The messages work must be finished.** `MESSAGES_REPORT.md` exists, and `git status` shows
   nothing but ` M labs` and the untracked documents. If files have changes you did not make,
   another agent is still working: do not touch them, and ask the user.
2. **Permissions.** Given by the user: changing the node stack through the patch series, and
   changing the old rollup circuits where this plan breaks them (section 6). Not given:
   regenerating the genesis constants, `chonk_inputs.sh update`, `pin-standard-build`. This plan
   should need none of them. If something does, stop and ask.
3. **Read** how `CLASS_LOGS_REPORT.md` says the Noir, node and fixture changes were built, ordered
   and regenerated. This plan follows the same path on a smaller scale.
4. **Find out, and write down for the report:**
   - every place that builds or checks a block header's two fields: in the node (the sequencer,
     the validators' re-execution, the prover's orchestrator, the archiver) and in Noir. C++
     has two places, and both only hash the genesis header, with zero in both fields:
     `barretenberg/cpp/src/barretenberg/world_state_reference/reference_world_state.cpp` and
     `native-packages/wsdb/cpp/src/world_state/world_state.cpp`. They need no change;
   - that nothing else builds a genesis header with a non-zero value in either field
     (`BlockHeader.empty()` has zero in both). If something does, the genesis constants would
     move, and you must stop and ask;
   - how the old circuits' sample `Prover.toml` files and Noir test data are regenerated
     (`barretenberg/.claude/skills/update-prover-toml`).

### Part A: the tree as it is defined today

Part A changes only `avm-simulator-rs`. The fixtures do not change, and **the pinned digest of
`testdata/epoch` must not change**: the computed root equals the hint it replaces.

#### Milestone 1: the tree in the epoch program

1. The category hash, the categories hash, the leaf and the block's root, with the category
   hash as today's Poseidon2. Keep the category hash a small function of its own: Part B
   replaces it.
2. `state::run` computes each block's root and puts it in the header. The
   `tx_effects_tree_root` hint and its input field are removed, and the format version goes up.

**Tests:**

- both fixtures run; `the_computed_blocks_are_the_nodes` compares the headers, and the digest is
  the pinned one;
- unit tests: a block without transactions has root 0, and one transaction's root is its leaf;
- one test in `epoch.rs` changes the `tx_effects_tree_root` hint and expects another archive
  (search for the field). That half goes; its `sponge_blob_hash` half goes in milestone 5.

#### Milestone 2: what today's definition costs

Measure in ZisK (thin LTO is enough here) on both fixtures: the tree's steps in total, per
transaction and per blob field, and the number of permutations. This is the number the change
of definition is judged against. My estimate is about 10 M steps on the 32-transaction fixture.

Do not compute the sponge blob hash in the program to measure it. Its cost follows from the
permutation count: the checkpoint's blob fields divided by three.

### Part B: the new definition

The order in which these land is constrained: the node, Noir and the program must agree before
the fixture is regenerated, and the program's switch and the regenerated fixture fail without
each other. Section 8 gives an order; say what you did.

#### Milestone 3: Noir

1. `types/src/blob_data/tx_effect.nr`: the category hash of section 5. It hashes a variable
   number of fields with SHA-256; follow `compute_contract_class_log_payload_digest`.
2. The old tx bases: the seven category hashes come from an unconstrained call; the categories
   hash and the leaf stay constrained.
3. The old block roots: zero for the sponge blob hash.
4. The tests, the test data and the sample inputs that these change.

Check that the ACIR of the private kernels, of the new tx base circuits
(`avm-simulator-rs/noir/crates/`) and of the Chonk wrappers is unchanged, as the class logs work
did. If one changed, find out why before going on.

#### Milestone 4: the node

As patches in `labs/` (`labs-patches/bootstrap.sh export`):

1. `computeTxEffectCategoryHash` in `stdlib/src/tx/tx_effect.ts`.
2. Zero for the sponge blob hash in every place you found in "Before you start", item 4.
3. The comments that describe both fields (`stdlib/src/tx/block_header.ts`,
   `blob-lib/src/hash.ts`).
4. The tests and snapshots these change. Regenerate them with the tests' own means.
5. The test vector.

Build only what the work needs, as `CLASS_LOGS_REPORT.md` describes.

#### Milestone 5: the program's switch and the fixtures

1. The program's category hash becomes SHA-256, and the header's `sponge_blob_hash` zero. The
   `sponge_blob_hash` hint and its input field are removed, and the format version goes up.
2. Regenerate `testdata/epoch` and `corpus/epoch-32` as `gen_epoch_fixture.sh` does, with the
   schedules the messages work used.
3. `the_blob_fields_hash_to_the_nodes_sponge_blob_hashes` goes: the node's headers hold zero.
   `the_blob_fields_are_the_nodes` still compares the blob fields.

**Tests** (`avm-sim-tests/tests/epoch.rs`):

- both fixtures run; every block header is the node's, field for field, and so are the archive
  roots and the checkpoint header hashes;
- every block header of the fixtures has a zero sponge blob hash, and a block with transactions
  a non-zero root;
- the test vector, in Rust and in Noir;
- the root depends on the effects: from a fixture's blob fields, one changed field in each
  category, a changed fee, a changed revert code and two transactions swapped each give another
  root. Use the functions on the fixture's data; a change to the program's input breaks a proof
  or a tie first.

#### Milestone 6: the guests, measured

1. `zisk.sh check` and `sp1.sh check`; both guests commit the native digest on both fixtures.
2. Measure in ZisK (the default build for totals, `--no-dma` as the earlier reports) and in SP1:
   - the tree's steps in total, per transaction and per blob field, against milestone 2's;
   - the Poseidon2 part and the SHA-256 part apart;
   - the epoch totals against `MESSAGES_REPORT.md`'s.

Estimates to compare with, not measured: about 75 k steps per transaction for the six
permutations, and 42 steps per blob field for the SHA-256.

#### Milestone 7: the report

`BLOCK_HEADER_REPORT.md`, in the form of `BLOBS_REPORT.md`: status, commits, conclusion,
numbers, each milestone, what changed from the plan, risks as they stand. Include:

- a table of everything the program still takes as a hint or an unchecked input, in the block
  headers, the checkpoint headers and the output. The block and checkpoint headers should have
  none;
- what this plan broke and did not fix: tests, the old rollup path, sample inputs;
- which VKs changed, and that the kernels', the new tx bases' and the Chonk wrappers' did not;
- the places you found that build or check the two fields.

## 8. Order of commits

One change per commit, each with passing tests for what it touches:

1. The tree in the epoch program, as defined today; its hint removed.
2. Noir: the category hash, the old tx bases, the old block roots, their tests and data.
3. The node: the category hash and the zero, as patches, with the test vector.
4. The program's switch to the new category hash and to the zero, **with** the regenerated
   fixture and its pinned digest. Neither passes without the other; this is the one commit that
   holds two changes.
5. The tests on the new fixture.
6. The guests' documentation and lockfiles, if they change.

Commits 2 and 3 may have to be ordered or split differently for the tree to build at each one.

## 9. What is done later

1. **Removing `sponge_blob_hash` from the block header.** The user wants the field gone, not
   only zero. The user asked whether to do it in this plan and it was left out, because it
   changes the header's length, and the header is part of every private function's public
   inputs and of every kernel's:
   - every contract is recompiled with a new layout, so every class id changes. The protocol
     contracts' ids move the genesis constants. The pinned standard contracts were compiled
     with the old layout, so they need `pin-standard-build`, which moves their addresses;
   - every kernel's VK changes, so `chonk_inputs.sh update`, the new tx bases and the VK hashes
     the epoch program pins, and the Chonk proof test vectors;
   - the tx hash, the genesis block header hash and the genesis archive root change;
   - the header's serialization changes in aztec-nr, the wallet's oracles, the node, its
     stores, and the two C++ world states.

   Do it together with any other change that already needs those three permissions or changes
   the header's layout. Until then the field costs one zero in the header's hash. The Poseidon2
   sponge over the blob fields can go with the old checkpoint root.
2. **A review of the categories' structure.** With SHA-256 categories, a circuit that proves one
   log pays for the whole category at its largest size, which is not practical for logs
   (section 3). Today's flat Poseidon2 categories were not cheap for logs either. If proofs of
   single effects in circuits matter, each category should commit to its items one by one, so
   that one item opens with a short path. The epoch program does not limit the structure. This
   belongs with the review of the L2-to-L1 messages' tree (`MESSAGES_PLAN.md`, section 9).
3. **The old rollup circuits** as a whole. After this plan the old tx bases constrain neither
   the class log's fields nor the categories.
4. **A verifier of the membership witness** in aztec-nr and in the wallet. None exists; the
   definition is easier to change before one does.

## 10. Risks

- **A place that builds a header is missed.** The sequencer, the validators and the archiver
  would then disagree on a block's hash. The end-to-end run that regenerates the fixture shows
  it: blocks are proposed, attested and synced there. Look at every place first.
- **The old circuits and the node disagree.** If the old tx bases' leaf or the old block roots'
  header differs from the node's, any test that runs the old rollup circuits on a block with
  transactions fails. Check one such test after milestones 3 and 4.
- **Something derived moves that should not.** The header's layout does not change, so the
  kernels' VKs, the tx hash and the genesis constants should not. The old tx bases' and block
  roots' VKs and the VK tree root do change, as in the class logs work, and the
  deployed-network pins fail on the VK tree root as they already do. If something needs
  `chonk_inputs.sh update` or the genesis constants to pass, leave it failing and report it.
- **The old circuits' sample inputs go stale.** If regenerating them needs more than the tests'
  own means, leave them and report it.
- **The category slices in the program differ from the node's preimages.** The public logs'
  and private logs' encodings are the likeliest places. Part A exists to find this on today's
  fixtures, before the definition changes.
- **The digest moves in Part A.** It should not. If it does, compare the header's fields with
  the node's.
- **Three regenerations of the fixtures in a short time.** Start from the messages work's
  committed state, and do not regenerate until milestones 3 and 4 pass their own tests.
- **Proofs of single effects in circuits get more expensive.** This is the price of the
  decision; see section 9, item 2.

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
- **Changes inside `labs/`** only through the patch series (`labs-patches/README.md`): commit
  inside `labs/`, run `labs-patches/bootstrap.sh export`, commit the regenerated patches. The
  fixture test's source stays in `avm-simulator-rs/scripts/` and is copied in for the run.
- **Other agents' work:** a file with changes you did not make is someone else's. Do not revert,
  stage or overwrite it; ask the user if it blocks you.
- **Plan and report documents** stay untracked at the repository root.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants, `pin-standard-build`.
- **Generated files** are regenerated, never edited by hand.
- **Third-party code** only in the scratchpad. Nothing new is linked into the guests except
  through `avm-sim-crypto`.
- **No subagents or workflows** unless the user asks.
- **Priorities:** working code and step costs over hardening. Compare at `HEAD`; do not rebuild
  old commits.
- **Build only what the work needs.** No catch-all `make labs-yarn-project`.
- **Use the tree's own tools:** `noir/noir-repo/target/release/nargo` and
  `barretenberg/cpp/build/bin/bb`, never globally installed ones.
- **End-to-end tests** run as `scripts/gen_epoch_fixture.sh` runs them. They need anvil.
- **Code comments:** only for a non-obvious why. Never describe a change against an older version.
- **A failing test** is assumed to be caused by your change until shown otherwise. For a bug fix,
  show the failing test first, then the fix.
