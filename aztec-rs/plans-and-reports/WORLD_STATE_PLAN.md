# World state in the epoch program: plan

A plan for an agent that takes over. It follows `EPOCH_PROGRAM_PLAN.md` and
`EPOCH_PROGRAM_REPORT.md`; read the report first, it is short. This plan makes the epoch program
check and update the world-state trees, compute each block's roots and header, and compute the
new archive root, so that the program's output depends on the transactions it ran.

## Contents

1. Where we are
2. The objective
3. Background the design rests on
4. The design
5. Decisions
6. What to do now (milestones 1 to 5)
7. Order of commits
8. What is done later
9. Risks
10. How to work in this repository

## 1. Where we are

- `avm-simulator-rs/` holds a Rust AVM simulator, a Honk verifier, and the epoch program
  (`crates/avm-sim-epoch`), which runs natively and in ZisK and SP1.
- The epoch program verifies every tx's tx base proof, checks each tx against the epoch's
  constants, ties each public tx's simulation input to its verified kernel output, and simulates
  the public txs. It costs 1.00 M ZisK steps per private-only tx and 1.64 M per public tx in an
  epoch of 16.
- **It checks nothing about the trees.** Every answer of the world-state DB is an unchecked hint,
  replayed in order (`crates/avm-sim-guest/src/db_answers.rs`). Private-only txs make no tree
  changes at all. The archive roots and the block and checkpoint header hashes in the output are
  hints, so the output digest does not depend on which txs ran.
- The report estimates the tree work, done the way the AVM does it, at about 3,240 Poseidon2
  permutations for the fixture's four txs: 41 M steps against 7.7 M for the whole program today.
  A permutation is about 12,600 ZisK steps. The trees will decide the program's cost.

## 2. The objective

In the epoch program:

- every read of the four world-state trees (note hashes, nullifiers, public data, L1-to-L2
  messages) is checked against the state the epoch starts from;
- every write of every tx, private-only or public, is applied;
- each block's four roots are computed, its header is built and hashed, and the hash is appended
  to the archive;
- each tx's anchor block is checked to be in the archive;
- the output's `new_archive_root` is computed, not hinted, and equals the node's.

And all of this with as few Poseidon2 permutations and as little bookkeeping as possible. The
measure of success is the step cost per tx with the trees included, on a fixture with enough txs
per block to show the sharing.

## 3. Background the design rests on

### Why block headers and per-block roots stay

The block rollup circuits disappear in this architecture, but the block header does not: it is the
interface between the rollup and every client-side proof.

- A private proof is made on the client before the tx is sequenced. It cannot check a note against
  the current tree without revealing which note it spends, so it proves membership against a past
  block's roots and puts that block's whole header in its public output (`anchor_block_header`).
- The rollup must then vouch that the header is a real block: its hash must be a leaf of the
  archive tree (`rollup-lib/src/tx_base/components/private_tail_validator.nr`, line 52). And the
  rollup must itself build every new header from roots it computed and append its hash to the
  archive (`rollup-lib/src/block_root/components/block_rollup_public_inputs_composer.nr`).
  If either is skipped, a prover can spend against an invented root.
- The header's fields and Poseidon2 hash, one archive leaf per block at index = block number, and
  the four roots in the header are fixed by the private kernels, aztec-nr and the PXE. They are
  not ours to change.
- So the guest needs the four roots at the end of every block. It does not need roots per tx or
  per operation; those existed only for the AVM's public inputs.
- L1 never sees a block header. It stores one archive root per checkpoint and checks the first and
  last at the epoch proof. The output's "state A to state B" is `previous_archive_root` to
  `new_archive_root`.

### What the guest has today

- `LowLevelMerkleDb` (`crates/avm-sim-core/src/db.rs`) is shaped after the AVM's hint kinds:
  sibling paths, low-leaf lookups, insertions that return witness data. The simulator never calls
  `get_sibling_path` or `get_leaf_preimage_nullifier_tree`, and discards what the two insertions
  return.
- `WorldState<M>` (`crates/avm-sim-core/src/world_state.rs`) is per tx: siloing, the side-effect
  lists, the written-slots set, and a journal for reverts. It is created inside
  `simulate_fast_in_batch` (`simulate.rs`), so nothing outlives a tx.
- `HintedMerkleDb` (`hinted_db.rs`) answers from the AVM hints, keyed by the tree's current root,
  and follows the roots the hints recorded after each change. It checks nothing. The guest's
  `Replay` hands back answers recorded from it.
- The Rust simulator is a port of the C++ fast mode (`vm2/simulation/standalone`), which trusts
  its DB. The checks exist only in the witness-generation gadgets (`vm2/simulation/gadgets`),
  which were not ported.

### What the C++ gadgets do, as reference

- Every operation is a full path, checked on the spot. `MerkleCheck::assert_membership` hashes
  the whole height; `MerkleCheck::write` hashes it twice (old root, new root). A read is one path,
  a note hash append two, a public data write two or four, a nullifier insertion four. No path is
  remembered between operations, and a reverted write is hashed anyway.
- The rules to port are in `indexed_tree_check.cpp` (`validate_low_leaf`),
  `public_data_tree_check.cpp` (`validate_low_leaf_jumps_over_slot`, the read and write rules),
  `note_hash_tree_check.cpp` and `l1_to_l2_message_tree_check.cpp`, and how they are called in
  `gadgets/concrete_dbs.cpp`.
- "Check once and remember" exists there only for facts that cannot change: address derivation,
  class id derivation, bytecode hashing.
- `barretenberg/cpp/src/barretenberg/world_state_reference/` is an in-memory world state that
  matches the node's roots, indices and witnesses (the 128-leaf prefill of the indexed trees,
  padding, batch insertion). It hashes eagerly, so it is a reference for results, not for the
  lazy design below.

### Where the node's own hints for private insertions come from

`insertSideEffectsAndBuildBaseRollupHints` and `insertSideEffects` in
`labs/yarn-project/prover-client/src/orchestrator/block-building-helpers.ts` are what feed the
private tx base today. They show exactly what a private-only tx touches and how the node inserts
it:

- note hashes: appended, padded with zeros to 64 per tx;
- nullifiers: `batchInsert` of 64 (zero-padded), with a low-leaf preimage and membership witness
  per nullifier;
- the fee payer's fee juice balance: one `sequentialInsert` in the public data tree, with the
  balance leaf's preimage and membership witness;
- the anchor block header hash: a membership witness in the archive.

The Noir side is `rollup-lib/src/tx_base/components/tree_snapshot_builder.nr` and `fees.nr`.

### Why the tree's bookkeeping must run in the guest, and what can be hinted

- A hinted "node X has hash h" is worth something only if it is tied to a root the guest trusts.
  Either the guest hashes it back to the root every time (the AVM's way), or it keeps the value
  in its own memory after the first check. The zkVM's memory is already an authenticated store at
  about one step per access; building our own memory check over hinted values needs at least a
  hash per access and costs more.
- **Where things are can be hinted**, when a cheap check exists: the index of the low leaf for a
  value (checked by the ordering of an authenticated leaf), for example.
- **"It is not loaded yet" cannot be hinted.** If the guest wrote leaf L (the root not yet
  rehashed) and the host then claims L was never loaded, L's old value with its old path still
  checks out against the last computed root, and the guest would hold two copies of L and read
  the stale one. Each leaf must have exactly one entry, enforced by the guest.
- A generic ordered map keyed by (level, index) would enforce that but costs, by my estimate,
  5 to 15% on top of the hashing. A tree of nodes with child pointers enforces it by its shape and
  costs about 1%. These are estimates; milestone 1 measures.

## 4. The design

### One partial tree per tree, alive for the whole epoch

Five trees: note hashes (height 42), nullifiers (42), public data (40), L1-to-L2 messages (36),
archive (30). Each is a **partial tree**: an arena (`Vec`) of nodes, where a node is one of

- a **stub**: only the hash of a subtree the guest has not looked into;
- an **inner node**: two child indices, the hash it had at the last root computation, and a
  pending flag;
- a **leaf**: its current content, the hash it had at the last root computation, and a pending
  flag.

A tree starts as one stub: its root at the start of the epoch. There is no map from positions to
nodes; a position is reached by walking down from the root along the bits of the leaf index.

**First touch of a leaf.** Walk down from the root. The walk ends at a stub. That stub is where
the leaf's path meets what the guest already knows; the tree's shape finds it, the host claims
nothing. Take the leaf's content and the siblings below the stub from the witness stream, hash
upward to the stub's level, compare with the stub's hash, and replace the stub with the expanded
path (the siblings become new stubs). Cost: one permutation per level below the stub, plus the
leaf's own hash for indexed trees.

**Later touches.** The walk ends at the leaf. No hashing.

**Writes.** Walk to the leaf (a first touch if needed), record the old content in a journal,
change the content, and mark the leaf and its ancestors pending. No hashing.

**Root.** One pass over the pending nodes, children first, recomputing each hash from its
children. A leaf whose content is back to what it was at the last root computation needs no
rehash; do not rehash on the flag alone if comparing is cheaper.

**No invalidation.** The guest is the only writer. A write changes a leaf the guest already
holds, and the old hashes above it stay in the nodes until the next root computation. A first
touch elsewhere compares against a stub, and a stub's subtree has never been touched, so its hash
is the same now as at the start of the epoch. Nothing is ever re-asserted.

**Empty subtrees.** A stub whose hash is the hash of an all-zero subtree of its height expands
without a witness: its children are the zero-subtree stubs one level down. Keep the zero-subtree
hashes per level and per hash flavour as constants, pinned by a test that computes them.

**Checkpoints.** The journal supports create, commit and revert, nested, as `WorldState` does
today for side effects. A revert restores leaf contents and the trees' next free indices. It may
leave pending flags set.

### The hash flavours

The Merkle node hash is Poseidon2 over a domain separator and the two children; the separator
differs per tree. See `types/src/merkle_tree/merkle_tree.nr`: `DOM_SEP__MERKLE_HASH` for the note
hash, L1-to-L2 and archive trees, `DOM_SEP__NULLIFIER_MERKLE`, `DOM_SEP__PUBLIC_DATA_MERKLE`. The
leaf of an indexed tree is the Poseidon2 hash of its preimage (`get_hash_inputs` in
`barretenberg/cpp/src/barretenberg/crypto/merkle_tree/indexed_leaf.hpp`); an empty leaf is zero.

### Operations, in terms of the partial tree

| Operation | What the guest does |
| --- | --- |
| Note hash or message exists at index i | Touch leaf i, compare. An index at or past the tree's size is empty. |
| Note hash append | Write the leaf at the next free index. |
| Nullifier exists | Take the low leaf's index from the witness stream, touch it, apply `validate_low_leaf`. Whether it exists is the guest's comparison of keys, never a hinted bit. |
| Nullifier insert | The same check, which must say "absent"; then write the low leaf's next pointers and write the new leaf at the next free index. |
| Public data read | Low leaf's index from the stream, touch it, apply the read rule: the slot's value if the keys are equal, zero if the low leaf jumps over the slot. |
| Public data write | The same lookup; then update the value in place, or update the low leaf's pointers and write a new leaf at the next free index. |
| Pad | Advance the next free index of the note hash and nullifier trees to 64 leaves per tx. No hashing. |
| Archive: anchor check | Touch the leaf at index = the anchor's block number, compare with the anchor header's hash. The index must be below the current block's number. |
| Archive: append | Write the new header's hash at the next free index. |

Leaf indices must match the node's exactly, because contracts can read a note hash by index and
the roots must match. The node gives each tx 64 leaf slots in the note hash and nullifier trees
and does not pad the public data tree. The node inserts a private-only tx's nullifiers as a
batch and a public tx's one by one; the resulting tree is the same, so the guest uses one
insertion routine, in the tx's order.

### The witness stream

The guest never searches hints. As today, the host runs the same code natively and records, in
order, exactly what the guest will consume; the guest replays it. What changes is that the
recorded items are untrusted and checked on use. Two kinds of item:

- **a low leaf's index**, for each lookup by value in an indexed tree;
- **a first-touch witness**: the leaf's content and the siblings below the stub.

On the host the same tree code runs behind a recorder that asks a `WitnessSource` for these. Two
sources in this plan:

- **Public txs: the tx's AVM hints.** Run a `HintedMerkleDb` beside the real trees, fed the same
  operations. It knows the low leaf's index, the leaf preimage and a full sibling path for every
  operation, at the state of that operation. The siblings below the stub are in subtrees nothing
  has touched, so their values at that moment are the values the stub's hash was built from.
- **Private-only txs and everything at block and epoch level: the node's state at the block
  before the epoch.** The fixture test reads them from the world-state snapshot of that block
  (milestone 3). Start-of-epoch values are right at any later point for the same reason: an
  untouched subtree has not changed. The host picks the low leaf natively: the predecessor among
  the keys it already knows if that leaf's range covers the value, otherwise the start-of-epoch
  low leaf from the fixture.

When this is integrated with the real prover stack, one source backed by the world state at the
epoch's start can serve everything; the two sources are a convenience of the fixture.

### Layers

- **`avm-sim-core`**: the partial tree and the world-state trees over it (they need only
  Poseidon2 and are `no_std` + `alloc`); the simulator's tree interface, narrowed (below);
  `WorldState` keeps the per-tx part and borrows the trees.
- **Tx level, outside the AVM**: a private-only tx is the AVM's tx flow with no calls: insert the
  nullifiers and note hashes, compute the fee, check and write the fee payer's balance, pad. Share
  the code with `tx_execution.rs` where it is the same code; do not copy it.
- **`avm-sim-epoch`**: owns the trees for the epoch; block and epoch level steps (section 6,
  milestone 3).

**The simulator's tree interface.** It must not expose sibling paths or insertion witnesses: the
new trees cannot produce them cheaply and nothing reads them. Narrow `LowLevelMerkleDb` (drop
`get_sibling_path` and `get_leaf_preimage_nullifier_tree` from the trait, make the two insertions
return nothing), or replace it with a trait in the simulator's own terms. `HintedMerkleDb` must
keep working behind it: the corpus tests and the AVM-only guest program use it. `get_tree_roots`
forces a root computation; the epoch program calls it only at block ends. `get_checkpoint_id`
needs only to be consistent (see its two uses in `execution.rs`).

## 5. Decisions

| Question | Decision |
| --- | --- |
| Tree structure | Pointer tree in an arena, with stubs. No map keyed by position. |
| When paths are checked | Lazily, at first touch, from a recorded witness stream. Not one load up front. |
| When roots are computed | At each block's end only. |
| What the reference state is | The epoch's start. Trees live for the whole epoch. |
| Where the witness comes from | AVM hints for public txs; the node's snapshot at the block before the epoch for the rest. |
| Low-leaf lookup | Index hinted, ordering checked on the authenticated leaf, as the AVM does. No sorted map in the guest. |
| Insertion routine | One, sequential, for private-only and public txs. |
| Per-tx limits (64, 64, 63 + 1, 8) | Kept: they are the protocol's. |
| `MAX_PUBLIC_CALLS_TO_UNIQUE_CONTRACT_CLASS_IDS` (21, derived from the AVM trace size) | Kept for now. Removing it changes which txs succeed, so the node's simulators must change with it. |
| Headers | Built and hashed in the guest. The four roots and `last_archive` are computed; the other fields are computed where it is easy and hinted otherwise, and say which in the report. |
| `new_archive_root` | Computed. `previous_archive_root` stays an input, bound to the start state (milestone 3). |
| Checkpoint header hashes, out hash, inbox hashes, blobs | Still hints. |
| Contract DB checks (class update, address and class id derivation) | Not in this plan. |
| `--repeat` | Removed or rejected for the epoch program: a repeated checkpoint inserts the same nullifiers twice. Larger inputs come from a larger fixture. |

## 6. What to do now

### Milestone 1: the partial tree, natively, with a cost check

In `avm-sim-core` (a new module, or a small crate if that keeps dependencies cleaner):

1. The partial tree of section 4: stubs, first touch, later touches, writes, pending flags, root,
   empty-subtree expansion, the journal with nested checkpoints. Generic over height and hash
   flavour.
2. The append-only tree and the indexed tree over it, with the operations of the table in
   section 4 and the rules ported from the C++ gadgets. Reject, as errors: a first-touch witness
   that does not hash to the stub, a low leaf whose range does not cover the value, an index out
   of range, a full tree.
3. A recorder and a replay for the witness stream, and the `WitnessSource` trait.
4. Count Poseidon2 permutations, split into first-touch and rehash, so that every later
   measurement can report them.

Tests, against a plain eager tree written for the tests (the existing `SparseMemoryTree` in
`world_state_reference/sparse_memory_tree.hpp` is the model, about 60 lines):

- random sequences of reads, writes, insertions, checkpoints and reverts give the eager tree's
  root at every forced root computation;
- a replay consumes exactly the recorded stream and reaches the same roots;
- each rejection above;
- the stale-read attack of section 3 has no way in: a second first-touch of a loaded leaf cannot
  be expressed.

**Cost check, before going on.** Write a small guest run (ZisK, thin LTO) that does one realistic
tx's tree work on this structure: 6 reads, 3 public data writes, 1 nullifier insertion, one root.
Report steps per permutation and the bookkeeping's share. If the bookkeeping is more than about
5% of the hashing, look at the profile and fix the structure before building on it. Record
Poseidon2's cost per permutation in the default build too; it is the multiplier of everything
that follows.

### Milestone 2: the simulator on the new trees, checked on the corpus

1. Narrow the simulator's tree interface as section 4 says. Keep `HintedMerkleDb`, the AVM-only
   guest program and its `Replay` working (the recorded answers' format changes with the trait;
   bump `FORMAT_VERSION`).
2. Split `WorldState`: the per-tx part (side effects, written slots, first nullifier, the
   checkpoints over them) and the trees it borrows.
3. The public-tx `WitnessSource` over `HintedMerkleDb`, run beside the real trees.
4. **The oracle.** The AVM hints record the tree snapshots after every change, and the corpus's
   expected public inputs hold each tx's end snapshots. For each of the 64 corpus inputs
   (`corpus/`, see `scripts/gen_corpus.sh`): start the trees as stubs at the hints' starting
   roots, simulate on the new trees, force the roots at the end, and require the expected end
   snapshots. In a debug mode of the test, force and compare after every operation; that
   localizes a wrong rule at once. The simulation's result must equal the one the hinted DB
   gives.
5. Report, per corpus tx: permutations as the AVM does it (the report's per-operation counts)
   against first-touch plus rehash here. The corpus has txs with reverts and with up to 64 writes
   of each kind; they are the stress test.

A corpus tx is alone in its "block", so this shows the saving from laziness (reverted and
repeated writes, reads of written leaves, one rehash) but not the sharing between txs.

### Milestone 3: the fixture, private-only txs, blocks, the archive

**Fixture additions** (`scripts/epoch_fixture.test.ts`, `scripts/gen_epoch_fixture.sh`). The test
runs the node in process, so it can reach the world-state synchronizer
(`labs/yarn-project/stdlib/src/interfaces/world_state.ts`: `getSnapshot(blockNumber)` gives
`MerkleTreeReadOperations` with `getSiblingPath`, `getPreviousValueIndex`, `getLeafPreimage`,
`getLeafValue`, `getTreeInfo`, `getStateReference`; `fork(blockNumber)` gives a writable copy).
Check how other end-to-end tests reach it. Dump:

- **each block's full header**, and the full header of the block before the epoch;
- **from the snapshot at the block before the epoch**:
  - for every private-only tx: per nullifier, the low leaf's index, preimage and sibling path;
    the same for the fee payer's balance slot (the leaf slot is
    `compute_fee_payer_fee_juice_balance_leaf_slot` in `fees.nr`);
  - per tree, the sibling path of the next free index (what the first append needs);
  - for every tx, the archive sibling path of its anchor block, when the anchor is before the
    epoch; and the archive sibling path of the last block before the epoch;
- **each block's L1-to-L2 messages** (probably none in this test; dump them anyway);
- **an oracle per tx, optional but cheap**: fork at the block before each block, replay the
  block's tx effects as `insertSideEffects` does in `block-building-helpers.ts`, and record the
  state reference after each tx. It tells which tx a wrong block root comes from.
- **Parameters** for the number of blocks and of txs per block, and **a larger fixture**: 32 txs
  in 2 blocks, half private-only and half public, kept in `corpus/` (not committed if large).
  Vary senders and recipients so that the txs do not all touch the same slots. Client proving is
  3 to 5 s per tx and the tx base proof about 8 s, so this is a few minutes.

If reading a past block's snapshot does not work in automine, take each private-only tx's
witnesses from a fork at the block before its own block; the host then has to resolve
start-of-epoch values itself. Say so in the report.

**Kernel decoding** (`crates/avm-sim-epoch/src/kernel.rs`): add what the steps below read, for
both kernels: the anchor header's block number, and for the private-only kernel its note hashes,
nullifiers, gas used and gas settings if not there already.

**The epoch program**, in order:

1. **Bind the start state.** The input carries the full header of the block before the epoch.
   Hash it, check that the hash is the last leaf of the archive whose root is
   `previous_archive_root` (a first touch in the archive tree), and start the four trees as stubs
   at that header's state reference. This is what
   `checkpoint_root_inputs_validator.nr::validate_previous_block_header_in_archive` does today.
2. **Per block:** append its L1-to-L2 messages (hinted leaves; checking them against the inbox is
   later).
3. **Per tx, both kinds:** the anchor check in the archive.
4. **Per private-only tx:** insert the nullifiers (a nullifier that exists is an error: the block
   is invalid) and the note hashes; compute the fee as `compute_transaction_fee` does from the
   block's gas fees, the tx's gas settings and gas used; read the fee payer's balance, require it
   to cover the fee, write the difference; pad.
5. **Per public tx:** as today, on the new trees.
6. **Per block end:** compute the four roots; build the header (`types/src/abis/block_header.nr`:
   `last_archive`, the state reference, `sponge_blob_hash`, `tx_effects_tree_root`, the global
   variables, `total_fees`, `total_mana_used`); hash it; append to the archive.
   `sponge_blob_hash` and `tx_effects_tree_root` are hints. Compute `total_fees` and
   `total_mana_used` from the txs if they come out equal to the node's without more work;
   otherwise hint them.
7. **Output:** `new_archive_root` is the archive's root after the last block. Remove it from the
   hinted fields.

**Tests:**

- the fixture's computed `new_archive_root` equals the node's (`fixture.json` has it), and each
  block's computed state reference and header hash equal the dumped header's. This is the
  end-to-end check of the whole plan;
- the per-tx oracle, if dumped;
- the pinned digest changes, and it now depends on the txs: a variant of the fixture with one tx
  removed runs to a different `new_archive_root` and a different digest (it does not fail,
  because the checkpoint header hashes are still hints);
- rejected: a wrong first-touch sibling, a wrong low-leaf index, a private-only tx with a
  nullifier that exists, a fee payer balance below the fee, an anchor that is not in the archive
  or is not before the block, a previous header that is not the archive's last leaf, a tampered
  header hint.

**CLI:** `avm-sim epoch run` prints, per tree, the first-touch and rehash permutations, and the
number of nodes held.

### Milestone 4: in the guests, measured

1. The ZisK and SP1 epoch programs on the new input. Digests must equal the native run's.
2. Measure, on the 4-tx fixture and the 32-tx one (ZisK default build, SP1 cycles):
   - steps per tx, private-only and public;
   - the split: proof verification, simulation, tree first-touch, tree rehash, bookkeeping,
     headers;
   - permutations per tx against the report's estimate done the AVM's way (3,236 for the 4-tx
     fixture);
   - the guest's peak memory and the node count per tree.
3. One profile (`zisk.sh profile --thin-lto`) of the 32-tx epoch. Fix what is cheap and obvious,
   one commit each. Poseidon2 itself is in scope here if the profile shows something cheap; a
   redesign of it is not.
4. If the 32-tx fixture is practical to grow, measure one with more txs per block (64 or 128) to
   show how the sharing grows. Otherwise say what the numbers predict.

### Milestone 5: the report

`WORLD_STATE_REPORT.md` at the repository root, untracked, in the form of
`EPOCH_PROGRAM_REPORT.md`: status and commits, conclusion and numbers first, then each milestone,
what changed from this plan, and what the numbers say about the next steps (section 8).

## 7. Order of commits

One change per commit, conventional commits, in roughly this order:

1. `feat`: the partial tree, with its tests.
2. `feat`: the append-only and indexed trees over it; the witness recorder and replay.
3. `refactor`: narrow the simulator's tree interface.
4. `refactor`: `WorldState` borrows its trees.
5. `feat`: the public-tx witness source; `test`: the corpus oracle.
6. `feat`: the fixture test's additions and `gen_epoch_fixture.sh` parameters; `test`: the
   regenerated fixture.
7. `feat`: private-only txs' tree changes.
8. `feat`: start state binding, per-block roots, headers, the archive, the anchor check; the
   output's computed `new_archive_root`.
9. `feat`: the guests; `perf`: each fix from the profile.

## 8. What is done later

1. **Memory.** The trees grow with every leaf the epoch touches, about 80 nodes per first touch
   before sharing. If the guests' memory becomes the limit, collapse clean subtrees back to stubs
   at block or checkpoint ends; touching them again costs their path again.
2. **Poseidon2 in the guest.** Neither zkVM has a BN254 Poseidon2 precompile. After this plan it
   is likely the largest single cost.
3. **The contract DB's checks**: the class update check (one public data read, a no-op in fast
   mode and in Rust today), address and class id derivation, the bytecode commitment. They use
   the same trees.
4. **Tx validity**: expiration against the block's timestamp, gas limits, the rest of what the tx
   bases validate today.
5. **Tx effects, blobs, `sponge_blob_hash`, `tx_effects_tree_root`**, and with them the last
   hinted header fields.
6. **L1-to-L2 messages against the inbox, the out hash, checkpoint headers.**
7. **Reads priced for the guest.** A tx can make about 11,900 `NOTEHASHEXISTS` in 6 M gas. Each
   first touch of a distinct leaf is still most of a path. Gas was priced for the AVM circuit.
8. **One witness source** backed by the world state at the epoch's start, when integrating with
   the prover node.
9. **Removing the class id limit** and other limits that exist for the AVM's trace, together
   with the node.
10. From the epoch plan, unchanged: the compact tx base output, IPA claims, one tx base circuit.

## 9. Risks

- **Leaf indices or padding differ from the node's.** The roots will not match. The corpus oracle
  (per operation) and the per-tx oracle of the fixture localize it.
- **The witness sources disagree with the lazy order.** A source that gives a sibling's value at
  a moment when its subtree was already touched breaks the first-touch check. The AVM hints are
  in the guest's order; the snapshot values are from before any touch. A source built from the
  node's batch insertion witnesses would not be safe: within a batch they are taken in sorted
  order, not the tx's order.
- **A past block's snapshot is not readable in the test.** Fallback in milestone 3.
- **Bookkeeping costs more than estimated.** Milestone 1's cost check is there to find out before
  the rest is built.
- **`HintedMerkleDb` lacks a path for some first touch** (an operation whose path the C++
  simulator did not ask for when the hints were recorded). Then take that witness from the
  snapshot source, and report which operation.
- **Guest memory** on the 32-tx fixture. Measure early in milestone 4.
- **The fixture has one block per checkpoint** (automine). Fine for this plan; several blocks per
  checkpoint need the production sequencer.

If the computed archive root cannot be made to equal the node's, stop and report what matches
(which trees, up to which tx). Do not hint the roots to move on.

## 10. How to work in this repository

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
- **Plan and report documents** stay untracked at the repository root.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants, `pin-standard-build`.
- **Third-party code** only in the scratchpad.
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
