# Messages between L1 and L2, and transaction validity: plan

A plan for an agent that has not seen the discussion behind it. Sections 1 to 4 give the context,
section 5 the design, section 7 the work. When you finish, write `MESSAGES_REPORT.md` at the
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
root describe each step: `EPOCH_PROGRAM_REPORT.md`, `WORLD_STATE_REPORT.md`, `BLOBS_REPORT.md`
and `CLASS_LOGS_REPORT.md`. Read the last three before you start.

The epoch program builds each checkpoint's header and outputs its hash. L1 compares that hash
with the one it stored when the checkpoint was proposed. This plan closes three gaps:

- **The out hash.** The header's `epoch_out_hash` is the root of the tree of the messages that
  L2 contracts sent to L1. L1 stores the root without seeing the messages, and later lets any
  message in that tree be consumed. The program copies the value from its input, unchecked.
- **The inbox rolling hash.** The header's `inbox_rolling_hash` is L1's hash chain over the
  messages sent from L1 to L2. L1 checks the value against its Inbox. The program copies it from
  its input, unchecked, and appends a hinted list of messages to the L1-to-L2 message tree.
  Nothing ties the list to the hash.
- **Three transaction validity rules** that the old tx base circuits enforce and the program
  does not: the expiration timestamp, the bound on the L2 gas limit, and zero fields after a
  private log's length.

The first two let a proposer whose header L1 accepted, with a colluding committee or through
the escape hatch, invent a message: a withdrawal on L1 that no contract sent, or a deposit on L2
that nobody made. The epoch proof still passes.

## 2. The objective

- The epoch program computes each checkpoint header's `epoch_out_hash` from the L2-to-L1
  messages of the transactions it processes.
- It computes each header's `inbox_rolling_hash` from the L1-to-L2 messages it appends to the
  tree.
- Both hints are deleted. The checkpoint header then holds nothing the program does not compute.
- It rejects a transaction that breaks one of the three validity rules.
- The tree of L2-to-L1 messages and the hash chain keep exactly the form the node and L1 use
  today, so nothing outside the epoch program changes.
- The fixtures hold messages in both directions, so that the computed values are compared with
  the node's on data that is not empty.
- The cost in the guests is measured.

## 3. Background

### L2-to-L1 messages: the message and its leaf

A contract sends a message with `context.message_portal(recipient, content)`, in a private or a
public function. The kernel output carries it as `ScopedL2ToL1Message`: recipient (an Ethereum
address), content and the emitting contract's address.

The transaction's effects hold the **message hash**, not the message:

```
message_hash = sha256_to_field( contract_address (32) || version (32) || recipient (20)
                                || chain_id (32) || content (32) )
```

`sha256_to_field` is SHA-256 with the last byte dropped, read as a field. The epoch program
already computes these hashes, because they go into the blob:
`blob_data.rs::l2_to_l1_message_hash`, called in `state.rs::private_effect` and
`state.rs::public_effect`. A transaction has at most `MAX_L2_TO_L1_MSGS_PER_TX` = 8 messages.

Which messages a transaction's effects hold:

- a private-only transaction: the kernel's messages, up to the first empty one;
- a public transaction: the simulator's `public_tx_effect.l2_to_l1_msgs`, with the revert rules
  already applied (the messages of a reverted phase are dropped).

### L2-to-L1 messages: the tree

Every node is `H(left, right) = sha256_to_field(left (32) || right (32))`, because L1 checks
membership paths with SHA-256. There are four levels:

| Level | Leaves | Shape | Reference |
| --- | --- | --- | --- |
| Transaction | its message hashes | unbalanced tree; 0 if there are none | `tx_base_public_inputs_composer.nr::compute_kernel_out_hash`, `computeTxOutHash` |
| Block | the transactions' out hashes | "wonky" tree: unbalanced, zero entries skipped | `merge_tx_rollups.nr::accumulate_out_hash`, `computeBlockOutHash` |
| Checkpoint | the blocks' out hashes | wonky tree | `merge_block_rollups.nr`, `computeCheckpointOutHash` |
| Epoch | the checkpoints' out hashes | balanced tree of height 5 (`OUT_HASH_TREE_HEIGHT`), checkpoint `i` of the epoch at leaf `i`, zero padded | `checkpoint_rollup_public_inputs_composer.nr::accumulate_checkpoint_out_hash`, `accumulateCheckpointOutHashes` |

The TypeScript functions are in `labs/yarn-project/stdlib/src/messaging/out_hash.ts`; the trees
they call are in `labs/yarn-project/foundation/src/trees/` (`unbalanced_merkle_tree_root.ts`,
`unbalanced_merkle_tree_calculator.ts`, `unbalanced_tree_store.ts`). The Noir tree is
`types/src/merkle_tree/unbalanced_merkle_tree.nr`.

A checkpoint header's `epoch_out_hash` is the epoch tree's root **after that checkpoint's leaf is
appended**. So the header of the epoch's third checkpoint commits to the messages of the first
three. This is what lets L1 accept a proof of the first `k` checkpoints of an epoch.

An epoch without messages has the root of 32 zero leaves, `EMPTY_EPOCH_OUT_HASH` in
`constants.nr`. The root rollup circuit asserts that the epoch's tree starts empty.

### L2-to-L1 messages: what L1 does

- **At propose** (`ProposeLib.sol`): the header's `outHash` is stored. It is part of what the
  committee attests to.
- **At proof** (`EpochProofLib.sol`): the proof's `outHash` must equal the stored one of the last
  checkpoint proven (`verifyLastCheckpointAttestationsAndOutHash`). If it is not
  `EMPTY_EPOCH_OUT_HASH`, L1 calls `outbox.insert(epoch, numCheckpointsInEpoch, outHash)`. The
  proven range must start at its epoch's first checkpoint.
- **At consume** (`Outbox.sol::consume`): the caller gives the message, a leaf index and a
  sibling path. L1 hashes the message, checks the path against the stored root and marks the
  leaf's position as consumed (`leafId = 2^path.length + leafIndex`).

The node builds these paths for users in
`labs/yarn-project/stdlib/src/messaging/l2_to_l1_membership.ts`.

### L2-to-L1 messages: where the shape comes from

In the old architecture each level of the tree is computed by a rollup circuit: the tx base
hashes a transaction's messages, the tx merge and block merge circuits combine two children, the
checkpoint root appends one leaf with a hinted sibling path. The four-level shape, the skipping
of zero entries and the limit of 8 messages per transaction follow from that layout. The
circuits do not fix how transactions are merged; the proposer's header selects one root, and the
node computes it with the shape of `out_hash.ts`.

The epoch program has none of these constraints. The user wants the L2-to-L1 design and the
tree's shape reviewed later for that reason (section 9, item 1). This plan does not change them.

### L1-to-L2 messages: the Inbox and its chain

A message sent on L1 (`Inbox.sol::sendL2Message`: a deposit, a fee juice top-up) becomes a
**leaf**, a field. The Inbox keeps a hash chain over all leaves in the order they were sent:

```
h' = sha256_to_field( DOM_SEP__INBOX_ROLLING_HASH (4 bytes, big-endian) || h (32) || leaf (32) )
```

It starts at zero. The Inbox groups messages in buckets and stores the chain's value at the end
of each bucket. References: `Hash.sol::accumulateInboxRollingHash`,
`rollup-lib/src/inbox_rolling_hash.nr`, `stdlib/src/messaging/inbox_rolling_hash.ts`.

On L2, the same leaves are appended to the L1-to-L2 message tree, in the same order, at the
start of a block, before its transactions. A contract consumes a message by showing that its
leaf is in that tree: a private function against the root of the transaction's anchor block, a
public function against the current tree (an AVM opcode).

### L1-to-L2 messages: what L1 does

- **At propose** (`ProposeLib.sol::validateInboxConsumption`): the header's `inboxRollingHash`
  must be the chain's value at the end of a settled bucket. L1 also requires that consumption
  does not go backwards, that a checkpoint consumes at most
  `MAX_L1_TO_L2_MSGS_PER_CHECKPOINT` = 1,024 messages, and that old enough messages are not
  skipped.
- **At proof** (`EpochProofLib.sol`): `previousInboxRollingHash` must equal the value stored for
  the checkpoint before the proven range. The end value is bound through the last checkpoint
  header's hash.

L1 knows which chain value each checkpoint claims. It never sees which leaves went into the L2
tree.

### L1-to-L2 messages: what the old circuits do

One inbox parity proof per checkpoint (`rollup-lib/src/parity/inbox_parity.nr`) recomputes the
chain over the checkpoint's messages. Each block root appends its block's messages to the tree
(`block_rollup_public_inputs_composer.nr::with_message_bundle`). A Poseidon2 sponge over the
messages ties the two lists, and the checkpoint root compares the sponges. The cap of 256
messages per block (`MAX_L1_TO_L2_MSGS_PER_BLOCK`) is the size of a block's bundle.

### Transaction validity: what the old tx bases check

`rollup-lib/src/tx_base/components/private_tail_validator.nr`, called for private-only and for
public transactions. The epoch program already has most of it: the anchor block, the chain id,
the version, the VK tree root, the protocol contracts hash, the maximum fees against the block's
gas fees (`tie::effective_gas_fees`), the fee payer's balance, and the ties between a kernel and
its simulation. Three rules are missing:

| Rule | What it protects |
| --- | --- |
| `expiration_timestamp >= the block's timestamp`, except in block 1 | Private execution reads delayed public state at the anchor block: contract class updates and delayed-mutable values. The kernel sets the expiration to the time such a value can next change. Without the rule, a transaction can be included after what it read stopped being true. |
| `gas_limits.l2_gas <= MAX_PROCESSABLE_L2_GAS` | In the old design, the AVM circuit's capacity. In the epoch program it bounds what one transaction can cost to prove. Kept so that the protocol's rule does not change. |
| The fields of a private log after its length are zero | The blob holds only `length` fields of a log. Without the rule, a transaction's public inputs can carry fields that are not published. No state depends on them. |

Block 1 is excepted from the first rule because a transaction anchored at the genesis block
would always be expired.

## 4. What changes, and what does not

| Component | Change |
| --- | --- |
| `avm-sim-epoch` | computes the out hash and the inbox rolling hash; the two hints and their input fields are removed; the three validity rules; the input's format version goes up |
| `avm-simulator-rs/scripts/epoch_fixture.test.ts` | the recorded epoch holds messages in both directions |
| `testdata/epoch`, `corpus/epoch-32` | regenerated, once |
| Test vectors | a file of roots and chain values made with the node's functions |
| The guests | rebuilt and measured |
| L1 contracts, the node, the Noir circuits and contracts, C++ | **no change** |

Nothing inside `labs/` changes. The fixture test's source stays in `avm-simulator-rs/scripts/`
and is copied in for the run, as today. The tx base circuits and their VKs do not change.

## 5. The design

### The out hash: the definitions

Write these as functions of a new module, `avm-sim-epoch/src/out_hash.rs`.

```
H(l, r)        = sha256_to_field( be32(l) || be32(r) )

split(n)       = the largest power of two below n          (n >= 2)

unbalanced(L)  = 0                                          if L is empty
               = L[0]                                       if L has one leaf
               = H( unbalanced(L[..p]), unbalanced(L[p..]) )   with p = split(len(L))

join(l, r)     = r          if l == 0
               = l          if r == 0
               = H(l, r)    otherwise

wonky(L)       = 0                                          if L is empty
               = L[0]                                       if L has one leaf
               = join( wonky(L[..p]), wonky(L[p..]) )       with p = split(len(L))

tx_out_hash         = unbalanced( the transaction's message hashes, in order )
block_out_hash      = wonky( the block's tx_out_hashes, in order )
checkpoint_out_hash = wonky( the checkpoint's block_out_hashes, in order )
epoch_out_hash(k)   = the root of the balanced tree of height 5 whose leaves 0..=k are the
                      checkpoint_out_hashes of the epoch's first k + 1 checkpoints, the rest 0,
                      every node H of its children
```

Three points to get right:

- **The shape depends on the number of all entries, zero ones included.** A zero entry is not
  removed from the list before the tree is shaped. It keeps its position, and `join` passes its
  sibling up. `wonky([a, 0, 0, d])` is `H(a, d)`; `wonky([0, b, c])` is `H(b, c)`;
  `wonky([a, 0, c])` is `H(a, c)`.
- **The transaction's tree does not skip zeros**, the block's and the checkpoint's do. A message
  hash is a SHA-256 output, so a zero one does not happen in practice, but follow the node
  exactly.
- **The epoch tree does not skip zeros either.** A checkpoint without messages has out hash 0,
  the same value as an unused leaf. Its nodes are plain `H`, also over zero subtrees.

I derived the recursive form above from the TypeScript code and checked it by hand on a few
cases. Treat the TypeScript functions as the definition and the test vectors (below) as the
check. If a vector disagrees with the recursion, the recursion is wrong.

### The out hash: where the values come from and go

The leaves of a transaction's tree are **the message hashes that its effects write into the
blob**, the same list in the same order. `private_effect` and `public_effect` already build that
list. Use one list for both purposes, so that the blob and the out hash cannot differ.

In `state::run`:

- per transaction: `tx_out_hash`, collected per block;
- at the end of a block: `block_out_hash`, collected per checkpoint. A block without
  transactions has 0;
- at the end of a checkpoint: `checkpoint_out_hash`, into `Transition` (one per checkpoint).

In `lib.rs`, where the checkpoint headers are built: append each `checkpoint_out_hash` to the
epoch tree and pass the new root to `CheckpointHeader::new`. The output's `out_hash` stays the
last header's.

The epoch tree needs five hashes per checkpoint if the roots of the zero subtrees of each height
are constants. Check the constants in a test: the root of the empty tree must be
`EMPTY_EPOCH_OUT_HASH`. That constant is not among the Rust crate's generated constants; add it
to what the generator emits, do not edit `generated.rs` by hand.

### The inbox rolling hash

```
link(h, leaf)  = sha256_to_field( be4(DOM_SEP__INBOX_ROLLING_HASH) || be32(h) || be32(leaf) )

rolling(c)     = link folded over the L1-to-L2 messages of checkpoint c's blocks, in the order
                 of the blocks and of each block's list, starting from rolling(c - 1)
rolling(-1)    = hints.previous_inbox_rolling_hash
```

A checkpoint without messages has its predecessor's value.

- The messages are **the list the program appends to the L1-to-L2 message tree**
  (`block.l1_to_l2_messages`, in `state::run`). Use one list for both purposes.
- `state::run` returns each checkpoint's value in `Transition`; `lib.rs` passes it to
  `CheckpointHeader::new`.
- `hints.previous_inbox_rolling_hash` stays an input and goes to the output as it does today.
  L1 checks it against its storage, as it checks the previous archive root. The output's
  `end_inbox_rolling_hash` stays the last header's, which is now computed.
- The program enforces no cap. L1 enforces the cap per checkpoint at propose, and the chain ties
  the program's list to exactly the messages between two of L1's buckets. The cap per block is
  the size of an old circuit.
- The leaf is opaque to the program. L1 makes it, and a contract's consumption opens it.

Add `DOM_SEP__INBOX_ROLLING_HASH` to the generated constants if it is not there.

### The three validity rules

In `state::run`, for every transaction of both kinds, before its effects are applied:

1. `gv.block_number == 1 || kernel.expiration_timestamp() >= gv.timestamp`, with `gv` the
   block's global variables. The kernel needs an accessor for the expiration timestamp, the last
   field of its output; it must fit 64 bits.
2. `kernel.gas_settings().gas_limits.l2_gas <= MAX_PROCESSABLE_L2_GAS`. Take the constant from
   the generated ones, adding it to the generator if it is missing.
3. For every private log slot of the kernel, in the one list of a private-only transaction and
   in both halves of a public one: the log's length is at most `PRIVATE_LOG_SIZE_IN_FIELDS`, and
   the fields from its length on are zero. A slot of length zero is all zeros.

Follow `private_tail_validator.nr` for each. A transaction that breaks a rule makes the epoch
invalid, as a wrong proof does.

### What is removed from the input

- `input.rs::Checkpoint::epoch_out_hash` and `Checkpoint::inbox_rolling_hash` are removed, and
  `fixture.rs` no longer puts them in the input. `FORMAT_VERSION` goes up with each change.
- An epoch with more than `MAX_CHECKPOINTS_PER_EPOCH` (32) checkpoints is rejected as a
  malformed input.

### What the program assumes

- It computes the epoch tree of the out hash from empty, so the range it proves must start at
  the first checkpoint of an L1 epoch.
- It starts the inbox chain from an input, which L1 must compare with the value stored for the
  checkpoint before the range.

The program cannot check either. L1 does both for the proof it accepts today
(`EpochProofLib.sol`), and the new L1 verifier must keep both rules. Write this in `output.rs`,
beside the fields.

### Test vectors

Make a file of vectors with the node's own functions, with a small script in
`avm-simulator-rs/scripts/`, and commit the vectors under `testdata/`. The script runs against
the built labs TypeScript project; look at how `gen_cpp_results.mjs` and the fixture test are
run.

For the out hash (`computeTxOutHash`, `computeBlockOutHash`, `computeCheckpointOutHash`,
`accumulateCheckpointOutHashes`, `computeEpochOutHash`):

- a transaction with 0, 1, 2, 3, 5, 7 and 8 messages;
- a block with 1 to 9 transactions, with messages in all of them, in none, and in every pattern
  of a few small cases (for 3 and 4 transactions, every subset);
- a checkpoint with 1, 2, 3 and 5 blocks, some of them empty or without messages;
- an epoch with 1, 2, 5 and 32 checkpoints, with a checkpoint without messages first, in the
  middle and last; the vector holds the root after each checkpoint.

For the inbox rolling hash (`accumulateInboxRollingHash`): a zero and a non-zero start, with 0,
1, 3 and 256 leaves. The tests of `inbox_rolling_hash.nr` hold reference values for the same
cases; use them as a second source.

The fixtures have one block per checkpoint, so the vectors are the only check of a checkpoint
with several blocks.

## 6. Decisions

Made by the user:

| Decision | |
| --- | --- |
| The tree of L2-to-L1 messages keeps today's shape | no change to L1, the node or the circuits |
| The design of L2-to-L1 messages and the tree's shape are reviewed later | the rollup circuits no longer constrain them; not in this plan |
| The out hash, the inbox rolling hash and the validity rules are one plan | they share the header code and one regeneration of the fixtures |

Made in this plan; say in the report if you changed one:

| Decision | Why |
| --- | --- |
| The shape of the block's and the checkpoint's out hash trees is the node's, fixed | the old circuits leave it to the prover; the program must output the root the proposer's header holds |
| The hints are removed, not compared | L1 already compares the header's hash; a second comparison in the program adds nothing |
| One list feeds the blob and the out hash; one list feeds the tree and the rolling hash | they cannot differ |
| The epoch tree is appended with five hashes per checkpoint | the cost does not grow with the checkpoint's position |
| No cap on L1-to-L2 messages in the program | L1 enforces the checkpoint's cap; the block's cap is an old circuit's size |
| The three validity rules are in the epoch program, not in the tx base circuits | the expiration rule needs the block's timestamp; the other two would change the tx base VKs and cost gates in every transaction |
| The block 1 exception is kept | as the old circuit |
| The fixture's messages come from the test contract's functions | no new contract |

## 7. What to do now

### Before you start

1. **The class logs work must be finished.** `CLASS_LOGS_REPORT.md` exists, and `git status`
   shows nothing but ` M labs` and the untracked documents. If files have changes you did not
   make, another agent is still working: do not touch them, and ask the user.
2. **No special permissions are given for this plan.** It needs none: no genesis constants, no
   VK update, no `pin-standard-build`, no change inside `labs/`. If something seems to need one,
   stop and ask.
3. **Read** `avm-simulator-rs/scripts/gen_epoch_fixture.sh` and
   `avm-simulator-rs/scripts/epoch_fixture.test.ts`, and how `CLASS_LOGS_REPORT.md` says the
   fixtures were regenerated.
4. **Check** that both fixtures hold no message today: every checkpoint header has
   `EMPTY_EPOCH_OUT_HASH` and a zero inbox rolling hash, and every block's `l1ToL2Messages` is
   empty. This was so for `testdata/epoch` when the plan was written. It means the program's
   append to the L1-to-L2 message tree has never run on a real message.

### Part A: the epoch program, on today's fixtures

Part A changes only `avm-simulator-rs`. Today's fixtures have no messages and only valid
transactions, so they must still run after every milestone, and **the pinned digest of
`testdata/epoch` must not change in Part A**: each computed value equals the hint it replaces.
If the digest changes, the computation is wrong; compare the header's fields with the node's
first.

#### Milestone 1: the out hash's functions

1. `out_hash.rs` with the definitions of section 5: `H`, the unbalanced and the wonky root, the
   three out hashes, and the epoch tree with its append.
2. The test vectors' script and the vectors, for the out hash and the rolling hash.

**Tests:** every vector; the empty epoch tree's root is `EMPTY_EPOCH_OUT_HASH`; the three
examples of section 5; a transaction with one message has that message's hash as its out hash,
and a block whose only messages are in one transaction has that transaction's out hash.

#### Milestone 2: the out hash in the program

1. `state::run` collects the out hashes as section 5 says; `Transition` holds each checkpoint's.
2. `lib.rs` builds each header from the epoch tree's root. The hint and its input field are
   removed, the format version goes up, and more than 32 checkpoints are rejected.

**Tests** (`avm-sim-tests/tests/epoch.rs`):

- both fixtures run. `the_checkpoint_headers_are_the_nodes` also compares each header's
  `epoch_out_hash` with the node's (`checkpoints[k].header.epochOutHash`); it already compares
  the header hashes and the output's `out_hash`;
- an input with 33 checkpoints is rejected;
- `a_hinted_checkpoint_header_field_changes_its_hash` changes each of the two hints. Its out
  hash half goes here.

#### Milestone 3: the inbox rolling hash in the program

1. The chain's link and fold, beside the out hash's functions or in their own module.
2. `state::run` folds each block's messages as it appends them; `Transition` holds each
   checkpoint's value; `lib.rs` builds each header from it. The hint and its input field are
   removed, and the format version goes up.

**Tests:** the vectors; both fixtures run, and `the_checkpoint_headers_are_the_nodes` also
compares each header's `inbox_rolling_hash` with the node's; a synthetic transition with
messages in several blocks of two checkpoints gives the chain over all of them in order, and a
checkpoint without messages its predecessor's value. The other half of
`a_hinted_checkpoint_header_field_changes_its_hash` goes here, and with it the test: the
checkpoint header has no hint left.

#### Milestone 4: the validity rules

1. The kernel's accessor for the expiration timestamp, and the private logs' check.
2. The three rules in `state::run`.

**Tests**, on synthetic kernels (`kernel.rs` has builders for them, `PrivateFields` and
`PublicFields`), for a private-only and for a public transaction:

- an expiration equal to the block's timestamp is accepted, one second less is rejected, and
  the same transaction is accepted in block 1;
- an L2 gas limit equal to `MAX_PROCESSABLE_L2_GAS` is accepted, one more is rejected;
- one non-zero field after a private log's length is rejected, in a private-only transaction
  and in each half of a public one; a log longer than `PRIVATE_LOG_SIZE_IN_FIELDS` is rejected.

Both fixtures must still run: a rule that rejects a transaction the node included is wrong. If
a change to a fixture's input can reach one of the rules before another check rejects it, add
that test too, and say in the report which rules have one.

#### Milestone 5: the documentation

`lib.rs`'s list of what the program does and its "what it does not do yet", `output.rs`'s table
and `FIELDS`, `input.rs`. After this plan the checkpoint header has no hinted field. The block
header still has two: `sponge_blob_hash` and `tx_effects_tree_root`.

### Part B: messages in the fixtures

#### Milestone 6: the fixture

One change to the fixture test, one regeneration.

**L2-to-L1 messages.**

1. In the setup, before the recorded epoch: deploy the test contract
   (`labs/noir-projects/noir-contracts/contracts/test/test_contract`). It has
   `create_l2_to_l1_message_arbitrary_recipient_private` and `..._public`.
   `end-to-end/src/single-node/cross-chain/l2_to_l1.test.ts` shows how they are called.
2. In the recorded epoch, beside the transfers:
   - in the first block with transactions: one private-only transaction that sends three
     messages (a batch of three calls), so that a transaction's tree has more than one leaf;
   - in the next block with transactions: one public transaction that sends one message from a
     public function, and one private-only transaction that sends one message. The block's tree
     then has two leaves that are not zero, among the transfers' zero ones.
   With the default schedule this puts messages in two checkpoints. In the 32-transaction
   schedule, also send one message in a later block, with at least one checkpoint without
   messages before it.
3. Record in `fixture.json` each transaction's message hashes as the node has them (the tx
   effect's `l2ToL1Msgs`), for the tests.

**L1-to-L2 messages.** `end-to-end/src/fixtures/l1_to_l2_messaging.ts` sends them
(`sendL1ToL2Message`, `sendL1ToL2MessagesInOneBlock`); the tests in
`end-to-end/src/single-node/cross-chain/` (`l1_to_l2.test.ts`, `streaming_inbox*.test.ts`) show
when a message becomes consumable. A checkpoint consumes a message only after L1's cutoff, so
the test has to send early enough and wait.

4. In the setup: send one message and wait until a checkpoint before the epoch has consumed it.
   The epoch's start rolling hash is then not zero.
5. For the recorded epoch: send messages so that
   - at least two checkpoints of the epoch consume messages;
   - one of them consumes two or more;
   - at least one checkpoint after the first consuming one consumes none.
6. One public transaction that consumes a message appended inside the epoch, in a later block
   than the one that appends it: the test contract's
   `consume_message_from_arbitrary_sender_public`. The simulator then reads the L1-to-L2 message
   tree for it. If you can only consume a message that was appended before the epoch, the
   start state's witness needs that leaf's path; the fixture records only the next free leaf of
   that tree today.
7. The fixture test **asserts** what items 4 to 6 ask for, on what it recorded, so that a run
   whose timing went differently fails and does not write a weaker fixture. If one of the
   conditions cannot be met with the automine sequencer, drop it, say so in the report, and
   cover it with a synthetic test.

The fixture already records each block's `l1ToL2Messages` from the world state, and the
headers' hashes. Nothing new is needed for the input.

8. Regenerate `testdata/epoch` and `corpus/epoch-32` as `gen_epoch_fixture.sh` does.

If a second transaction from one account in one block is a problem, use another account; the
test's header comment says why the transfers use one account each.

#### Milestone 7: the tests on the new fixtures

In `avm-sim-tests/tests/epoch.rs`:

- both fixtures run; each header's `epoch_out_hash` and `inbox_rolling_hash` are the node's,
  the block headers are still the node's (their state holds the L1-to-L2 message tree's root),
  and the blob fields are still the node's, field for field;
- the committed fixture's out hash is not `EMPTY_EPOCH_OUT_HASH`, the roots after its first and
  its second checkpoint differ, its start rolling hash is not zero and its end one differs from
  the start. These fail if a later regeneration loses the messages;
- the out hash computed with `out_hash.rs` from the fixture's recorded message hashes is the
  program's. The blob fields' comparison already shows that the program's message hashes are
  the node's;
- the out hash depends on every message and on their order: from the recorded message hashes,
  one changed hash, two swapped hashes and one message moved to the next transaction each give
  another root;
- rejected or changed, for the L1-to-L2 messages of the input: one changed leaf, two swapped
  leaves, one leaf dropped, one leaf moved to the next checkpoint. Each gives another header
  hash for its checkpoint, or fails earlier on the trees; say which;
- the public transaction that consumes a message runs, and its result equals the node's.

An L2-to-L1 message cannot be changed in the program's input without breaking a proof or a tie
that other tests already cover (`a_tampered_proof_is_rejected`,
`a_simulation_that_differs_from_its_kernel_is_rejected`). Say in the report which tests cover a
changed message on each path: private-only, public from private functions, public from public
functions.

#### Milestone 8: the guests, measured

1. `zisk.sh check` and `sp1.sh check`; both guests commit the native digest on both fixtures.
2. Measure in ZisK (thin LTO for the split, the default build for totals, `--no-dma` as the
   earlier reports) and in SP1:
   - the out hash's cost for each fixture, and per tree node;
   - the rolling hash's cost per message, and the tree append's per message, which no earlier
     report could measure;
   - the validity rules' cost per transaction;
   - synthetic worst cases on the native run or a guest test: 8 L2-to-L1 messages in every
     transaction of the 32-transaction fixture's size, and 1,024 L1-to-L2 messages in one
     checkpoint;
   - the epoch totals against `CLASS_LOGS_REPORT.md`'s. The fixtures hold new transactions, so
     say what is comparable.

Estimates to compare with, not measured: 500 to 1,000 ZisK steps per out hash tree node and per
link of the rolling hash; one node per L2-to-L1 message plus five per checkpoint.

#### Milestone 9: the report

`MESSAGES_REPORT.md`, in the form of `BLOBS_REPORT.md`: status, commits, conclusion, numbers,
each milestone, what changed from the plan, risks as they stand. Include:

- what the program still takes as a hint or an unchecked input, in a table;
- which tests cover a changed message on each path (milestone 7), and which validity rules have
  a test on a fixture (milestone 4);
- what the fixture's messages turned out to be: which checkpoints consume how many L1-to-L2
  messages, and which transactions send L2-to-L1 messages;
- anything you noticed that the later review of the L2-to-L1 design should know (section 9,
  item 1): what in the shape made the code or the tests harder, and what each level costs.

## 8. Order of commits

One change per commit, each with passing tests for what it touches:

1. The constants the generator must emit: `EMPTY_EPOCH_OUT_HASH`, and
   `DOM_SEP__INBOX_ROLLING_HASH` and `MAX_PROCESSABLE_L2_GAS` if they are missing.
2. `out_hash.rs` with the vectors' script and the vectors.
3. The out hash in the transition and the header; its hint removed.
4. The inbox rolling hash in the transition and the header; its hint removed.
5. The validity rules.
6. The documentation.
7. The fixture test with the messages.
8. The regenerated fixture and its pinned digest.
9. The tests on the new fixture.
10. The guests' documentation and lockfiles, if they change.

## 9. What is done later

1. **A review of the L2-to-L1 design and the tree's shape.** The user asked for this. The shape
   was set by the old rollup circuits (section 3, "where the shape comes from"), and the epoch
   program does not need it. Questions for that review:
   - one tree per epoch over all messages, in place of four levels with two kinds of tree;
   - whether zero entries need to be skipped at all;
   - the limit of 8 messages per transaction, which `constants.nr` explains by the SHA-256
     hashing in the tx base;
   - a domain separator between leaves and nodes. `merge_tx_rollups.nr` has a TODO for it;
     today a leaf is the hash of 148 bytes and a node the hash of 64;
   - how a proof of part of an epoch commits to its messages, which is what the per-checkpoint
     leaf is for today;
   - what L1's `Outbox` and the node's membership paths need in each case. They change with
     any change of shape.
2. **The block header's two hints**, `sponge_blob_hash` and `tx_effects_tree_root`.
3. **A reverted public transaction with messages** on a fixture. The program takes a public
   transaction's messages from the simulator, which applies the revert rules, and no fixture
   exercises that with messages.
4. **A checkpoint with several blocks** on a fixture. The automine sequencer makes one block per
   checkpoint, so the out hash's checkpoint level and the split of L1-to-L2 messages over blocks
   are tested on vectors and synthetic data only.
5. **A private consumption of an L1-to-L2 message** on a fixture. The kernel checks it against
   the anchor block, so the program has nothing to do for it; a fixture would show the whole
   path.
6. **The L1 verifier** for the epoch program's output must keep two rules: a proven range starts
   at its epoch's first checkpoint, and its start rolling hash is the one stored for the
   checkpoint before it.

## 10. Risks

- **The recursion in section 5 is wrong for a case I did not try.** The vectors are the check.
  Make them before the functions, and include the patterns with zero entries.
- **The L1-to-L2 message tree runs on real messages for the first time.** The append has only
  been tested on synthetic data. If a block header's state differs from the node's after the
  regeneration, look at the append before the rolling hash.
- **The timing of L1-to-L2 messages in the fixture test.** Which checkpoint consumes a message
  depends on L1's cutoff and on the test's clock. The conditions of milestone 6 may take a few
  tries. The fixture test must assert them.
- **The public consumption's read.** The simulator reads a leaf of the L1-to-L2 message tree.
  The trees hold a leaf appended inside the epoch; one appended before it needs a witness that
  the fixture does not record today.
- **A validity rule that is stricter than the node's** rejects a fixture's transaction. The
  fixtures must run after milestone 4. A rule that is looser shows nowhere: compare each with
  `private_tail_validator.nr` line by line.
- **A checkpoint with several blocks is tested on vectors only**, and so is an epoch with more
  than a few checkpoints that have messages.
- **The fixture's new transactions.** The test contract's deployment happens in the setup, and
  the 32-transaction schedule gets longer to prove. If the batch of three calls does not fit in
  one transaction's limits, send two messages in one transaction; the tree needs at least two.
- **The digest moves in Part A.** It should not; see Part A's introduction.
- **Two regenerations close together.** The class logs work regenerated the fixtures shortly
  before this plan. Start from its committed state, and do not regenerate until Part A passes
  on the fixtures as they are.
- **The program's assumptions about its range** (section 5) are L1's to enforce. Nothing in the
  program can check them.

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
- **Changes inside `labs/`** only through the patch series (`labs-patches/README.md`). This plan
  needs none. The fixture test's source stays in `avm-simulator-rs/scripts/` and is copied in for
  the run.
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
- **Use the tree's own tools:** `noir/noir-repo/target/release/nargo` and
  `barretenberg/cpp/build/bin/bb`, never globally installed ones.
- **End-to-end tests** run as `scripts/gen_epoch_fixture.sh` runs them. They need anvil.
- **Code comments:** only for a non-obvious why. Never describe a change against an older version.
- **A failing test** is assumed to be caused by your change until shown otherwise. For a bug fix,
  show the failing test first, then the fix.
