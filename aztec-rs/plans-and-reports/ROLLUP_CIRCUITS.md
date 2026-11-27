# Rollup circuits from the checkpoint down, for the zkVM guest

Notes on what the rollup circuits compute from the checkpoint root down, written as groundwork for
implementing that logic in the AVM simulator's zkVM guest (`avm-simulator-rs`). The guest today
simulates the public part of a batch of transactions; the rollup logic below is what turns those
transactions into a checkpoint's output.

Read from the Noir sources at commit `bb4d6e6860` (2026-11-19), in
`noir-projects/fnd/noir-protocol-circuits/crates/`: `rollup-lib`, `blob`, and `types` (blob data,
Merkle trees, constants). The costs at the end are estimates, not measurements.

## How the circuits fit together

```
checkpoint root (2 children) | checkpoint root single block   + 1 inbox parity proof per checkpoint
  └─ block merge*           binary tree of the checkpoint's blocks (at most 72)
      └─ block root | block root single tx | block root no txs
          └─ tx merge*      binary tree of the block's txs
              └─ public tx base (AVM + private kernel output) | private tx base (private-only txs)
```

The checkpoint padding circuit only produces an empty output, for the root rollup when an epoch has
a single checkpoint, so the guest does not need it. The checkpoint merge and root rollup circuits
sit above the checkpoint and are out of scope here.

### What a single guest run drops

In one guest run, both merge levels and most of the cross-proof checks go away. They exist only
because the work is split across proofs:

- verifying child proofs and their verification keys (VK tree membership);
- checking that each child starts where the previous one ended: tree states, constants, sponges,
  archive, timestamps;
- checking the shape of the proof tree ("filled greedily": the left subtree is a power of two, the
  right no bigger than the left);
- the checkpoint root re-absorbing every blob field into a fresh sponge, which only checks that the
  hinted blob fields are the ones the earlier circuits absorbed.

### What a single guest run must reproduce

What those trees compute ends up in block and checkpoint headers, so it must match exactly. All
three trees have the same shape as the proof tree: the leaves split into power-of-two subtrees,
largest on the left, combined from right to left (the shape of `UnbalancedMerkleTree` in
`types/src/merkle_tree/unbalanced_merkle_tree.nr`).

| Value | Scope | Hash | Notes |
|---|---|---|---|
| tx effects tree root | block | Poseidon2, separator `DOM_SEP__TX_EFFECTS_TREE` | leaves are the txs' tx effects tree leaves; a single tx's leaf stays unhashed |
| out hash | block, then checkpoint | SHA-256 (`accumulate_sha256`) | empty (zero) subtrees are skipped, not hashed |
| block headers hash | checkpoint | Poseidon2, separator `DOM_SEP__BLOCK_HEADERS_HASH` | leaves are the block header hashes |

## Per transaction

### Public tx base

[public_tx_base_rollup.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/public_tx_base_rollup.nr).
Its two main inputs are the AVM's public inputs, which the guest produces, and the private kernel's
output for the tx (`PrivateToPublicKernelCircuitPublicInputs`, 2,785 fields), which today arrives
through the public Chonk verifier circuit.

1. **Match the private kernel's output against the AVM's public inputs**, field by field
   ([public_tx_base_inputs_validator.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/components/public_tx_base_inputs_validator.nr)):
   prover id, protocol contracts hash, start gas, gas settings, effective gas fees, fee payer,
   setup/app/teardown call requests, and both halves (non-revertible and revertible) of the note
   hashes, nullifiers and L2→L1 messages. The AVM's output arrays must also be zero past their
   lengths.
2. **Check the tx constants**
   ([private_tail_validator.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/components/private_tail_validator.nr)):
   - the anchor block header's hash is in the archive at its block number (a 30-level membership
     check against the block's last archive);
   - chain id, version, protocol contracts hash and VK tree root match the block's;
   - max fees per gas ≥ the block's gas fees, and the L2 gas limit ≤ `MAX_PROCESSABLE_L2_GAS`;
   - the tx's expiration timestamp ≥ the block timestamp, except when building block 1;
   - every private log is zero past its length (both halves, whatever the revert flag).
3. **Build the tx effect**
   ([public_tx_effect_builder.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/components/public_tx_effect_builder.nr)):
   - the tx hash is a Poseidon2 hash (separator `DOM_SEP__PUBLIC_TX_HASH`) of the whole private
     kernel output;
   - L2→L1 messages are siloed with SHA-256 (`compute_l2_to_l1_message_hash`, with version and
     chain id);
   - if the AVM reverted, the revertible private logs and contract class logs are dropped;
   - contract class log fields (a hint) are checked against their hashes: Poseidon2 over 3,000
     fields, zero past the length, and the length may not cover trailing zeros. Only txs that
     publish a contract class have one.
4. **Produce the tx's outputs**
   ([tx_base_public_inputs_composer.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/components/tx_base_public_inputs_composer.nr)):
   - absorb the tx's blob encoding into the blob sponge
     (`types/src/blob_data/tx_blob_data.nr` for the encoding, `sponge_blob.nr` for the order): a
     tx start marker packing the counts, lengths and revert code, then tx hash, fee, note hashes,
     nullifiers, L2→L1 messages, public data writes, private logs, public logs, contract class logs;
   - compute the tx's out hash: SHA-256 unbalanced tree over its at most 8 siloed messages;
   - compute its leaf in the block's tx effects tree (`types/src/blob_data/tx_effect.nr`): a
     Poseidon2 hash of each of the 7 effect categories, a hash over the start marker, fee and those
     7, and the leaf hash over the tx hash and that;
   - record its fee and mana (L2 gas used).

The tree snapshots come straight from the AVM's public inputs: the public tx base does no tree
updates of its own.

### Private tx base

[private_tx_base_rollup.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/private_tx_base_rollup.nr),
for private-only txs (`PrivateToRollupKernelCircuitPublicInputs`, 1,282 fields). The same
validation and effect building, plus what the AVM would otherwise have done:

- compute the fee from the block's gas fees and the tx's gas settings and gas used
  ([fees.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/components/fees.nr));
- check the fee payer's FeeJuice balance leaf (its slot, and balance ≥ fee) and write the new
  balance, as the tx's only public data write (40-level membership check and new root);
- insert the note hashes as a 6-level subtree of the 42-level note hash tree;
- batch-insert the nullifiers into the indexed nullifier tree: sorted nullifiers, one low-leaf
  membership check per nullifier, then the subtree
  ([tree_snapshot_builder.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/components/tree_snapshot_builder.nr)).

## Per block

[block_rollup_public_inputs_composer.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/block_root/components/block_rollup_public_inputs_composer.nr):

- **L1→L2 messages:**
  - append the block's message bundle (at most 256) to the 36-level message tree, from a frontier
    hint checked against the previous snapshot (`append_leaves_to_snapshot` in
    `types/src/merkle_tree/append_only_tree.nr`);
  - absorb the same messages into the checkpoint's message sponge (Poseidon2);
  - the message tree snapshot in the txs' constants must be the one after this append, so a block's
    txs can read messages that block inserts.
- **Block number:** it must equal the archive's next available leaf index.
- **Header:**
  - absorb the block's end data into the blob sponge (`create_block_end_blob_data` in
    `types/src/blob_data/block_blob_data.nr`, packed from the global variables, last archive,
    state, number of txs and mana);
  - squeeze a copy of the sponge for the header's `sponge_blob_hash`, and keep absorbing into the
    original;
  - build the header (last archive, state, sponge hash, tx effects root, global variables, fees,
    mana) and hash it;
  - append the header hash to the 30-level archive.
- **Blocks with no txs** still do the messages, header and archive steps, and carry the blob sponge
  through unchanged.

## Per checkpoint

[checkpoint_root_rollup.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/checkpoint_root/checkpoint_root_rollup.nr),
[checkpoint_root_inputs_validator.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/checkpoint_root/components/checkpoint_root_inputs_validator.nr),
[checkpoint_rollup_public_inputs_composer.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/checkpoint_root/components/checkpoint_rollup_public_inputs_composer.nr):

- **Anchoring to the previous checkpoint:**
  - the previous block's header hash is the last leaf of the previous archive (30-level
    membership check);
  - the checkpoint's start state equals that header's state;
  - the checkpoint's timestamp is strictly greater than that header's (blocks within a checkpoint
    share one timestamp);
  - the blob sponge starts as `SpongeBlob::init()`, the message sponge empty;
  - there are at most 72 blocks.
- **Inbox** ([inbox_parity.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/parity/inbox_parity.nr),
  [inbox_rolling_hash.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/inbox_rolling_hash.nr)):
  - compute the rolling hash over the checkpoint's messages (two SHA-256 compressions per message,
    at most 1,024 messages per checkpoint);
  - absorb them into a message sponge, which must equal the sponge the blocks built.

  Today this is a separate inbox parity proof, of one of five sizes; in the guest it is plain
  computation.
- **Out hash and header:**
  - append the checkpoint's out hash to the epoch out-hash tree (SHA-256, 5 levels, one leaf per
    checkpoint);
  - build the checkpoint header (last archive root, block headers hash, blobs hash, inbox rolling
    hash, epoch out hash, slot, timestamp, coinbase, fee recipient, gas fees, mana, fees) and hash
    it;
  - assign the checkpoint's fees to the coinbase.
- **Blobs** ([blob_batching.nr](noir-projects/fnd/noir-protocol-circuits/crates/blob/src/blob_batching.nr),
  [blob.nr](noir-projects/fnd/noir-protocol-circuits/crates/blob/src/blob.nr),
  [blob_accumulator.nr](noir-projects/fnd/noir-protocol-circuits/crates/blob/src/abis/blob_accumulator.nr)):
  - absorb the checkpoint end marker and squeeze the blob sponge;
  - evaluate each used blob (at most 6 blobs of 4,096 fields) at the epoch's shared challenge z, in
    BLS12-381's scalar field, by barycentric evaluation. The 4,096 fractions w^i / (z − w^i) and
    the factor (z^4096 − 1) / 4096 are computed once per checkpoint;
  - derive each blob's own challenge z_i (Poseidon2 of the sponge hash and the compressed
    commitment);
  - accumulate across blobs:
    - the evaluations y, in BLS12-381's scalar field, weighted by powers of the shared gamma;
    - the commitments: one BLS12-381 G1 scalar multiplication per blob, after checking each hinted
      commitment is on the curve and compressing it;
    - Poseidon2 hash chains for z and gamma, and a SHA-256 chain over the compressed commitments.

The output is `CheckpointRollupPublicInputs`
([checkpoint_rollup_public_inputs.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/abis/checkpoint_rollup_public_inputs.nr)),
which the checkpoint merge and the root rollup consume.

## Sizes

From `types/src/constants.nr`:

| Constant | Value |
|---|---|
| `MAX_BLOCKS_PER_CHECKPOINT` | 72 |
| `MAX_CHECKPOINTS_PER_EPOCH` | 32 |
| `MAX_L1_TO_L2_MSGS_PER_BLOCK` / `_PER_CHECKPOINT` | 256 / 1,024 |
| `FIELDS_PER_BLOB` × `BLOBS_PER_CHECKPOINT` | 4,096 × 6 |
| Tree heights: note hash, nullifier, public data, L1→L2, archive, out hash | 42, 42, 40, 36, 30, 5 |
| Note hash and nullifier subtree height (64 per tx) | 6 |
| `MAX_L2_TO_L1_MSGS_PER_TX` | 8 |
| `MAX_PRIVATE_LOGS_PER_TX` × `PRIVATE_LOG_SIZE_IN_FIELDS` | 64 × 16 |
| `CONTRACT_CLASS_LOG_SIZE_IN_FIELDS` (one per tx) | 3,000 |
| `FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH` | 4,096 |

## What is new for the Rust code

- **Already there** (`avm-sim-crypto`): the BN254 field, Poseidon2 hash and sponge, and SHA-256,
  all using the zkVMs' precompiles.
- **Merkle code:** membership checks; appends of one leaf, of many leaves from a frontier, and of a
  subtree; the nullifier tree's batch insert; and the three tree roots above. Each needs Poseidon2
  and SHA-256 variants.
- **The blob encoding and the two sponges** (blob and message).
- **BLS12-381:**
  - the scalar field is 255 bits, so ZisK's `ARITH256_MOD` and SP1's `UINT256_MUL` handle it as
    they are;
  - the curve points have 381-bit coordinates. Both zkVMs have BLS12-381 precompiles, not yet
    checked.

## Rough costs

Estimates, not measurements, at about 10.6k ZisK steps per Poseidon2 permutation (the guest's cost
in November 2026), with Poseidon2's sponge absorbing 3 fields per permutation:

| Per | Work | Poseidon2 permutations | ZisK steps |
|---|---|---|---|
| public tx | tx hash over 2,785 fields | ~930 | ~9.9M |
| public tx | anchor block in archive, and the header's hash | ~40 | ~0.4M |
| public tx | blob sponge and tx effects leaf (a transfer) | ~20 | ~0.2M |
| tx that publishes a contract class | class log hash over 3,000 fields | ~1,000 | ~10.6M |
| block | header and archive append | ~40 | ~0.4M |
| checkpoint | blob evaluation, 6 blobs | – | ~40k multiplication-precompile calls |

For comparison, simulating a `transfer_in_public` in the guest takes 0.31M steps in a batch.
Recomputing the tx hash alone would be about 30 times that, so the cost of Poseidon2 is the main
lever again.

## Decisions before coding

1. **Client proofs.** Each tx's private kernel output arrives with a client (Chonk) proof. In this
   design the guest itself replaces the AVM proof, but verifying Chonk proofs in RISC-V is likely far
   too expensive. If they are verified elsewhere, the guest needs something that ties its input to
   them, probably the tx hash, which is the ~930-permutation hash above.
2. **The guest is unconstrained.** For public txs the rollup takes the tree roots from the AVM, and
   the guest today trusts the database answers behind them. For the checkpoint's output to mean
   anything, the world state's reads and writes need Merkle checks in the guest. That is the same
   Merkle code the private tx base needs.
3. **Inputs.** Like the circuits, the guest would take hints: sibling paths, frontiers and low
   leaves; the previous block header; the blob commitments and the epoch's shared blob challenges
   (z, gamma). The batch input also needs block boundaries, which it does not have today.
