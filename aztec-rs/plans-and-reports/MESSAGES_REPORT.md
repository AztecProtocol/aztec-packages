# Messages between L1 and L2, and transaction validity: report

Results of `MESSAGES_PLAN.md`, 2026-11-20. The conclusion and the numbers come first. After them
come each milestone, what changed from the plan, the risks, and what the later review of the
L2-to-L1 design should know.

## Status

| Milestone | State |
| --- | --- |
| 1. The out hash's functions, with the node's vectors | done; every vector passed on the first run |
| 2. The out hash in the program | done; its hint and input field removed |
| 3. The inbox rolling hash in the program | done; its hint and input field removed |
| 4. The validity rules | done; both fixtures still run |
| 5. The documentation | done |
| 6. The fixture | done; both fixtures regenerated with messages in both directions |
| 7. The tests on the new fixtures | done |
| 8. The guests, measured | done in ZisK and SP1, totals and split |
| 9. Report | this file |

**The pinned digest did not move in Part A.** Each computed value equalled the hint it replaced
on both fixtures.

All commits are local, on `fc/avm-sim-rs`, none pushed:

| Commit | |
| --- | --- |
| `92e7229ca5` | chore: `EMPTY_EPOCH_OUT_HASH` among the generated constants |
| `255c51f2ad` | feat: `out_hash.rs`, with `scripts/gen_message_vectors.mjs` and `testdata/messages/vectors.json` |
| `ff0af2fcc1` | feat: the out hash in the transition and the header; its hint removed; at most 32 checkpoints |
| `5ce3376bf8` | feat: the inbox rolling hash in the transition and the header; its hint removed |
| `e7d3237213` | feat: the three validity rules |
| `462dd7cda8` | docs: what the program does and assumes, the output's table and fields |
| `ecb8eb826d` | test: the fixture test sends and consumes messages in both directions |
| `175f9391be` | test: the regenerated fixture and its pinned digest |
| `d4b2b30b7f` | test: the tests on the new fixture |
| `90d731f360` | test: a changed L2-to-L1 message in a private-only kernel breaks its proof |

No guest documentation or lockfile changed, so the plan's tenth commit does not exist.

**Fixtures.**

- **`testdata/epoch`** (committed). 10 transactions (5 private, 5 public) in 3 checkpoints of one
  block each, made with the default schedule, now `2,2,0`. Its messages:

  | Checkpoint (block) | L1-to-L2 messages appended | L2-to-L1 messages sent |
  | --- | --- | --- |
  | 0 (32) | 2 | 3, in one private-only transaction |
  | 1 (33) | 0 | 2: one from a private-only transaction, one from a public function |
  | 2 (34), empty | 1 | 0 |

  - Block 33 also holds the public transaction that consumes the first message block 32
    appended (leaf 1).
  - The epoch starts from the inbox rolling hash of one message (leaf 0), which a block of the
    setup appended.
- **`corpus/epoch-32`** (not committed). 39 transactions (19 private, 20 public) in 4
  checkpoints, made with `gen_epoch_fixture.sh -s 16,15,0,1 -o corpus/epoch-32`: 32 transfers
  and the same seven extra transactions.
  - Blocks 32 to 35 append 2, 0, 1 and 0 L1-to-L2 messages.
  - Blocks 32, 33 and 35 send 3, 2 and 1 L2-to-L1 messages. Block 34, empty, sends none, so
    the late message comes after a checkpoint without messages.
- **The previous fixtures** have no messages:
  - the 34-tx one is kept as `corpus/epoch-32-classlogs`;
  - the 6-tx one is in git (`175f9391be^`).

  Both run on the new code, and the comparisons below use them.
- **Generation** took 3 min 26 s for the default fixture and 9 min 46 s for the 39-tx one. Both
  runs met the test's message conditions on the first try.

## Conclusion

- **The checkpoint header no longer holds a hint.**
  - The program computes each header's `epoch_out_hash` from the L2-to-L1 message hashes its
    transactions' effects hold. These are the list the blob takes.
  - It computes each header's `inbox_rolling_hash` from the L1-to-L2 messages it appends to the
    message tree. These are the list the tree takes.
  - Both equal the node's on both fixtures, checkpoint by checkpoint, and so do the block
    headers, the archive and the blob fields.
  - A proposer can no longer invent a withdrawal or a deposit behind an accepted header.
- **The node's tree shape is reproduced exactly.** It is defined by a short recursion: the
  unbalanced split, plus `join` for the wonky trees. That recursion matched all 102 of the node's
  out hash vectors on the first run, zero entries included.
- **The program rejects transactions that break the tx base's three rules.** These are the
  expiration (except in block 1), the L2 gas limit, and zeros after each private log's length.
  - Both fixtures' transactions pass. The rules were compared with `private_tail_validator.nr`
    line by line.
  - Only the expiration rule can be reached by changing a fixture's input, and it has a test on
    the fixture.
- **The message hashes cost almost nothing; the L1-to-L2 tree append does not.**

  | ZisK steps (thin, `--no-dma`) | per unit |
  | --- | --- |
  | out hash tree node | ~320–400 |
  | L2-to-L1 message hash | ~305 |
  | inbox rolling hash link | ~222 |
  | L1-to-L2 tree append (Poseidon2) | ~14.4 k |

  - The plan's estimate of 500 to 1,000 steps per node and per link was high.
  - On the fixtures, the out hash costs 5.5 k and 9.3 k steps (0.02% and 0.01%), and the
    rolling hash about 1 k.
  - 1,024 L1-to-L2 messages in one checkpoint would cost about 14.9 M steps: 20% of the 39-tx
    epoch, almost all of it the Poseidon2 tree. In SP1 it is 37 M cycles (28%).
  - 8 L2-to-L1 messages in every one of 39 transactions would cost about 0.2 M steps (0.27%),
    plus their blob fields.
- **The validity rules cost 18.8 k steps per transaction.** That is 0.6% and 1.0% of the
  fixtures.
  - About 99% of it is the private log check: ~12.3 k per kernel half (64 slots, 1,088 fields).
    So a public transaction costs twice what a private-only one does.
  - On the previous fixtures this is all the new code costs: +0.65% and +1.1% steps. It is not
    optimised.
- **The out hash does not commit to which transaction sent a message.**
  - A message moved to a transaction that sent none can leave the root unchanged.
  - Example: a transaction's tree of `[a, b, c]` is `H(H(a, b), c)`, and so is a block's tree of
    the transactions `[H(a, b), c]` once its zero entries are skipped.
  - The messages and their order are still committed, so this invents nothing. It is the
    plan's section 9 question about levels and domain separation, in a concrete form.
- **Both guests commit the native digest on both fixtures,** and `zisk.sh check` and
  `sp1.sh check` pass.

## Numbers

ZisK steps with `--no-dma`, as in the earlier reports. The default build (fat LTO) gives the
totals; thin-LTO builds give the split. SP1 numbers are executor cycles. Every run's committed
digest equals the native run's.

| Epoch | txs | checkpoints | ZisK steps (fat) | per tx | ZisK cost | SP1 cycles | per tx |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `testdata/epoch` | 10 | 3 | 29,984,235 | 2,998,423 | 3.79 G | 54,493,815 | 5,449,381 |
| `corpus/epoch-32` | 39 | 4 | 73,492,933 | 1,884,434 | 9.04 G | 131,215,095 | 3,364,489 |

**Against `CLASS_LOGS_REPORT.md`.** The new fixtures do not compare with its 18.04 M and
58.15 M steps:
- they hold four and five more transactions;
- they have one and two more checkpoints, about 115 k steps each for the blobs;
- two of the new public transactions call the Test contract, a third contract whose instance and
  class the epoch checks (about 0.26 M steps for its address derivation alone).

The comparable numbers are the previous fixtures on the new code:

| Previous fixture, new code | ZisK steps (fat) | against the report | SP1 cycles | against the report |
| --- | --- | --- | --- | --- |
| 6 txs | 18,161,236 | +117,809 (+0.65%) | 35,172,053 | +131,266 (+0.37%) |
| 34 txs | 58,792,092 | +639,611 (+1.10%) | 105,579,957 | +660,215 (+0.63%) |

That is 19.6 k and 18.8 k steps per transaction, which is the validity rules' cost below. These
fixtures have no messages, so their out hash is a tree of zeros and their rolling hash makes no
link.

`zisk.sh check` and `sp1.sh check` (the AVM guest on the fixture's first public transaction, now
a public transfer) take 634,358 steps and 1,495,476 cycles. Both public values equal the native
guest's summary, and neither found dependency drift.

**The split.** I built temporary variants (thin LTO, `--no-dma`), measured each, and reverted it
with `git checkout`.
- Each variant also ran on the host, through the host tool that links the same crate, so the
  witness it records matches the variant.
- Variants that remove work replace the computed value with zero.
- Synthetic variants add work at the end of the transition and keep its result with
  `core::hint::black_box`.

The thin baselines are 31,037,191 and 74,641,862 steps.

| ZisK steps (thin), less or more than the baseline | 10 txs | 39 txs | unit cost |
| --- | --- | --- | --- |
| out hash, all of it (18 and 23 tree nodes) | 5,504 | 9,294 | ~306–404 per node |
| inbox rolling hash (3 links each) | 905 | 1,435 | at the noise level |
| validity rules | 187,706 | 731,133 | ~18.8 k per transaction |
| … of which the private log check (15 and 59 kernel halves) | 186,290 | 725,731 | ~12.3 k per half |
| synthetic: 1,024 L1-to-L2 appends, then the root | 14,712,305 | 14,760,886 | ~14.4 k per message |
| synthetic: 1,024 links of the rolling hash | 227,181 | 226,770 | ~222 per link |
| synthetic: 8 message hashes per tx, their trees (93 and 329 nodes) | 32,670 | 104,768 | ~320–350 per node |
| synthetic: 8 message hashes per tx, the hashes (80 and 312) | 24,467 | 95,199 | ~305 per hash |

| SP1 cycles, less or more than the baseline | 10 txs | 39 txs | unit cost |
| --- | --- | --- | --- |
| out hash | 27,199 | 39,631 | ~1.5–1.7 k per node |
| inbox rolling hash (3 links) | 3,784 | 3,740 | ~1.25 k per link |
| validity rules | 187,020 | 728,425 | ~18.7 k per transaction |
| synthetic: 1,024 L1-to-L2 appends, then the root | 35,901,560 | 35,897,649 | ~35.1 k per message |
| synthetic: 1,024 links | 1,199,207 | 1,198,888 | ~1,171 per link |
| synthetic: trees of 8 messages per tx | 146,482 | 517,589 | ~1,575 per node |
| synthetic: 8 message hashes per tx | 139,805 | 544,910 | ~1,748 per hash |

- **The tree nodes.**
  - The out hash's SHA-256 nodes cost the same in the fixture as in the synthetic trees, about
    350 steps.
  - A node hashes 64 bytes: two compressions with ZisK's `SHA256F` precompile, plus four field
    conversions.
  - The epoch tree takes five nodes per checkpoint, about 1.7 k steps.
- **The L1-to-L2 tree is the cost of L1-to-L2 messages.**
  - The tree hashes lazily, so 1,024 appends cost about one Poseidon2 node per message plus the
    path to the root.
  - That is roughly 1,060 permutations of ~10.5 k steps (about 11 M), with the trees' bookkeeping
    on top. The rolling hash beside it is 1.5%.
  - The old design paid for the same tree in the block root circuits.
- **The worst cases** the plan asked for:

  | Case | ZisK steps | share | SP1 cycles | share |
  | --- | --- | --- | --- | --- |
  | 1,024 L1-to-L2 messages in one checkpoint | ~14.9 M | ~20% of 74.6 M | ~37.1 M | ~28% of 131 M |
  | 8 L2-to-L1 messages in each of 39 transactions | ~0.20 M | ~0.27% | ~1.06 M | ~0.8% |

  - The second case leaves out the 312 more blob fields, about 0.125 M steps at the ~400 per
    field of `BLOBS_REPORT.md`.
  - Its message hashes are part of the blob work anyway.
- **The private log check** checks 64 slots of 17 fields per half:
  - one Montgomery conversion of the length per slot;
  - a zero test per field after it.

  Most slots are empty, so most of the 1,088 fields are tested. Testing the public inputs'
  bytes before they become field elements, or the trimmed-array property the kernel already
  enforces, would cut it. Neither was tried.

**Client proving** (the fixture test's PXE, real proofs):

| Transaction | time |
| --- | --- |
| three L2-to-L1 messages (a batch of three private calls) | 4.1 s |
| one L2-to-L1 message from private | 3.0 and 3.4 s |
| one L2-to-L1 message from public | 2.9 s |
| consumption of an L1-to-L2 message in public | 2.8 and 2.9 s |
| private transfer, for comparison | 3.0–7.4 s (4.3 s average over the 32-tx run's 15) |

## Milestone 1: the out hash's functions

- **`out_hash.rs`.**
  - It holds `node` (`H`), `unbalanced_root`, `wonky_root`, the three out hashes, and
    `EpochTree`.
  - `EpochTree` appends a checkpoint with one hash per level, five in all. It keeps a frontier of
    complete left subtrees and four constant zero roots.
  - A test checks the zero roots, and that the empty tree's root is `EMPTY_EPOCH_OUT_HASH`.
  - The plan's recursion was right. All of the node's out hash vectors passed on the first run:
    10 transaction, 71 block, 11 checkpoint and 10 epoch vectors (102 in all), and the 9 inbox
    rolling hash vectors.
- **The vectors.** `scripts/gen_message_vectors.mjs` imports the built `out_hash.ts` and
  `inbox_rolling_hash.ts` by path, as `gen_cpp_results.mjs` imports bb's TypeScript, and writes
  `testdata/messages/vectors.json`. They cover:
  - transactions of 0, 1, 2, 3, 5, 7 and 8 messages, and three with zero message hashes;
  - blocks of 1 to 9 transactions, with messages in all and in none, and every pattern for 1 to 5
    transactions, plus an empty block;
  - checkpoints of 1, 2, 3 and 5 blocks, with empty blocks and blocks without messages;
  - epochs of 1, 2, 5 and 32 checkpoints, with a checkpoint without messages first, in the
    middle, last, and in all but one position. Each vector holds the root after every checkpoint;
  - the inbox rolling hash from zero and from `0x2a`, with 0, 1, 3 and 256 leaves, and Noir's
    `[7, 8]` case.
- **The second source.** The inbox vectors equal the reference values in
  `inbox_rolling_hash.nr`'s tests: `0x00066dfa…`, `0x0077423b…`, `0x0030493f…` and
  `0x00a64d14…`.
- **Tests:**
  - every vector (`avm-sim-tests/tests/messages.rs`);
  - the zero roots and the empty tree;
  - the plan's three wonky examples;
  - one message is its transaction's out hash, and one transaction its block's;
  - the epoch tree is the balanced tree of its leaves, zero-padded, after each of 32 appends.
    A 33rd append fails.

## Milestone 2: the out hash in the program

- **In the transition.**
  - `private_effect` and `public_effect` return the transaction's out hash, computed from the
    same `messages` list they write into the blob.
  - `state::run` collects each block's out hash, and each checkpoint's into
    `Transition::checkpoint_out_hashes`.
  - `lib.rs` appends each checkpoint's out hash to an `EpochTree` and passes the root to
    `CheckpointHeader::new`.
- **The input.**
  - `Checkpoint::epoch_out_hash` is removed, and `FORMAT_VERSION` went from 5 to 6.
  - `EpochInput::read` rejects more than `MAX_CHECKPOINTS_PER_EPOCH` checkpoints. A full tree
    gives the same error.
- **Tests:**
  - `the_checkpoint_headers_are_the_nodes` compares each header's `epoch_out_hash`;
  - `an_input_of_more_than_32_checkpoints_is_rejected`: 32 read, 33 are rejected;
  - the out hash half of `a_hinted_checkpoint_header_field_changes_its_hash` went.

  The digest stayed `8fe707ee…`.

## Milestone 3: the inbox rolling hash in the program

- **The code.**
  - `inbox.rs` holds `link`, with the separator's 4 big-endian bytes, and `accumulate`.
  - `state::run` links each L1-to-L2 message in the loop that appends it to the tree, from
    `hints.previous_inbox_rolling_hash`.
  - `Transition::inbox_rolling_hashes` holds each checkpoint's value. A checkpoint without
    messages keeps its predecessor's.
- **The input.** `Checkpoint::inbox_rolling_hash` is removed, and `FORMAT_VERSION` went to 7.
- **Tests:**
  - the inbox vectors;
  - Noir's single-leaf reference as a unit test;
  - a synthetic transition of three checkpoints and six blocks: the chain over all messages in
    order, a checkpoint without messages keeping its predecessor's value, and the tree holding
    the same leaves. A swap and a move change the values;
  - the header comparison on both fixtures;
  - `a_hinted_checkpoint_header_field_changes_its_hash` is gone with the last hint.

  The digest stayed the same.

## Milestone 4: the validity rules

- **The code.**
  - `Kernel::expiration_timestamp` reads the kernel's last field, which must fit 64 bits.
  - `Kernel::check_private_logs` checks every slot of a half: its length is at most
    `PRIVATE_LOG_SIZE_IN_FIELDS`, and its fields from the length on are zero.
  - `state::check_validity` applies the three rules to every transaction, after its anchor check
    and before its effects. It checks both halves of a public kernel, whether or not the
    transaction reverts, as `validate_private_logs` requires.
  - Each failure is an `EpochError::Mismatch`.
- **Synthetic tests**, for both kinds:
  - an expiration equal to the block's timestamp passes, one second less fails, and the same
    transaction passes in block 1;
  - an L2 gas limit equal to `MAX_PROCESSABLE_L2_GAS` passes, one more fails;
  - a non-zero field after a log's length fails, in a log's slot and in an empty one, in a
    private-only kernel and in each half of a public one;
  - a log of 16 fields passes, and a length of 17 fails;
  - the transition rejects a private-only and a public transaction that break a rule.
- **Which rules have a test on a fixture.** Only the expiration:
  `a_block_after_a_private_only_transactions_expiration_is_rejected`.
  - A block's timestamp is an input. In a block of private-only transactions it reaches the rule;
    in a block with a public transaction, the simulation's global variables tie rejects it first.
  - The test removes the last block's public transactions. At the earliest expiration of its
    transactions the epoch runs, and one second later it is rejected.
  - The gas limit and the private logs live only in the kernel, which the proof binds, so they
    have no fixture test.

## Milestone 5: the documentation

- **`lib.rs`.** Its list of what the program does now includes the L1-to-L2 messages and the
  rolling hash, the validity checks, and the out hash. "What it does not do yet" is down to the
  block headers' two hints and the IPA claims. A new paragraph states what the program assumes.
- **`output.rs`.** Its table and `FIELDS` say the out hash and the end rolling hash are computed
  and the start rolling hash is an input. A section says what L1 must check: the range starts its
  epoch, and the start rolling hash is the one L1 stored for the checkpoint before it.
- **`input.rs`.** `Hints` says L1 checks both of its values. `Block::l1_to_l2_messages` is no
  longer called a hint.
- **`state.rs`.** Its module documentation covers the rolling hash, the validity checks and the
  out hash.

## Milestone 6: the fixture

- **The setup.** It deploys the Test contract. It sends one L1-to-L2 message to it and mines
  until a block has appended it, so the epoch's start rolling hash is not zero.
- **L1-to-L2 messages in the epoch.** Two are sent before the epoch's first block and one before
  its third. The test waits until the node's archiver holds them, so the next automine block
  consumes them.
  - The automine sequencer consumes everything its archiver has synced, up to a live L1 bucket
    end. That makes the timing deterministic: no condition needed a second try.
  - The plan's conditions need three checkpoints: two that consume, one of them two messages,
    and one after the first that consumes none. So the default schedule became `2,2,0`.
- **L2-to-L1 messages and the consumption,** all from account 0:
  - the first block with transactions: a private-only batch of three
    `create_l2_to_l1_message_arbitrary_recipient_private` calls;
  - the next block with transactions:
    - one message from `create_l2_to_l1_message_arbitrary_recipient_public`;
    - one from the private function;
    - `consume_message_from_arbitrary_sender_public` of the epoch's first L1-to-L2 message;
  - in a schedule whose last block has transactions and comes at least two blocks later: one
    more private message. The 32-tx schedule `16,15,0,1` has one.

  The batch of three fit one transaction.
- **What the fixture records.** `fixture.json` holds each transaction's message hashes as its
  effect has them (`l2ToL1Msgs`), and the consumer's message leaf and index
  (`consumesL1ToL2Message`).
- **What the test asserts** before it writes the fixture:
  - the start state has a message;
  - two checkpoints consume, one of them two or more, and a later one none;
  - the consumed leaf was appended in the epoch, before the consumer's block;
  - each transaction sends exactly the messages it was built for;
  - no transaction reverted;
  - the previous checkpoint's rolling hash is not zero.
- **No change was needed inside `labs/`.** The test is copied in for the run, as before.

## Milestone 7: the tests on the new fixtures

- **Both fixtures run.** The headers, out hashes, rolling hashes, blocks and blob fields equal
  the node's (`AVM_SIM_EPOCH_FIXTURE=$PWD/corpus/epoch-32` for the 39-tx one).
- **`the_fixture_holds_messages_in_both_directions`** checks:
  - the out hash is not `EMPTY_EPOCH_OUT_HASH`;
  - the roots after the first and the second checkpoint differ;
  - the start rolling hash is not zero, and the end one differs from it;
  - the checkpoints consume `[2, 0, 1]` messages.
- **`the_out_hash_is_the_tree_of_the_nodes_message_hashes`**: the out hashes computed with
  `out_hash.rs` from the recorded message hashes equal the program's.
- **`the_out_hash_depends_on_every_message_and_its_order`.** Each of these gives another root:
  - any one of the five message hashes changed;
  - two hashes swapped within the transaction of three;
  - two hashes swapped between the two single-message transactions;
  - the first of the three messages moved to the next transaction.

  The plan expected any message moved to the next transaction to change the root, and not every
  move does (see the conclusion). `out_hash.rs` has a unit test showing two such moves.
- **`changed_l1_to_l2_messages_are_rejected_or_change_their_checkpoints_header`.**
  - In the first block, one leaf changed, two swapped, one dropped, or one moved to the next
    checkpoint is rejected at the anchor check, "a transaction's anchor block". The second
    block's transactions are anchored to the first block, whose header holds the message tree's
    root.
  - In the last block, a leaf changed or dropped runs to another header hash for that
    checkpoint, which L1 does not have. The other checkpoints' hashes stay, and the end rolling
    hash changes.
  - Moved to the checkpoint before, the leaf leaves the end rolling hash where it was, but both
    checkpoints' header hashes change. L1 stores every checkpoint's header hash, so the move is
    caught.
- **`the_public_consumption_of_an_epoch_message_runs_as_the_node_ran_it`.** The consumed leaf is
  the epoch's first appended one, in an earlier block. The transaction's simulation matches the
  node's (`check_parity`) and does not revert. The program, which reads the leaf from its own
  trees, runs to the node's blocks.
- **Which tests cover a changed L2-to-L1 message on each path:**

  | Path | Where the message is bound | Tests |
  | --- | --- | --- |
  | private-only | the kernel's public inputs, bound by the tx base proof | `a_changed_l2_to_l1_message_in_a_kernel_breaks_its_proof` (new: one content changed), `a_tampered_proof_is_rejected` |
  | public, from private functions | the kernel, bound by the proof; the simulation's copy tied to it | the "L2 to L1 messages (non-revertible)" case of `a_simulation_that_differs_from_its_kernel_is_rejected` |
  | public, from public functions | emitted by the simulation from the bytecode, the calldata and the instance | `a_class_whose_payload_differs_in_one_byte_is_rejected`, the calldata hash case of `a_simulation_that_differs_from_its_kernel_is_rejected`, the instance tests; on the fixture, the message's hash is the node's (`the_blob_fields_are_the_nodes`, `the_out_hash_is_the_tree_of_the_nodes_message_hashes`) |

- **Tests that changed with the fixture.**
  - The two tests that changed the last block now change the last block with transactions.
  - `a_wrong_witness_is_rejected` skips the L1-to-L2 tree's first append (36 siblings), which now
    comes before the first nullifier's low leaf.

## Milestone 8: the guests

See "Numbers". Both guests commit the native digest on both fixtures, in the fat build and in
every variant, and on the previous fixtures. SP1 variants build in about a minute, so SP1 has the
full split this time.

## What the program still takes as a hint or an unchecked input

| Input | How the program obtains or checks it |
| --- | --- |
| `previous_archive_root` | input, into the output; the previous block's header must be its last leaf; L1 compares it |
| `previous_inbox_rolling_hash` | input, into the output, where the chain starts; **L1 must compare it** with the value stored for the checkpoint before the range |
| the range's start | assumed to be the first checkpoint of an L1 epoch, since the out hash tree starts empty; **L1 must check it** |
| the epoch's constants | checked against every block and kernel; into the output |
| each block's global variables | checked: chain id and version, block number against the archive, public simulations' global variables, the checkpoint-wide fields shared by a checkpoint's blocks; bound to L1 through the header hashes |
| each block's `sponge_blob_hash`, `tx_effects_tree_root` | **hints**, bound to L1 only through the block header hashes in the checkpoint header |
| each block's L1-to-L2 messages | computed into the message tree (block header) and the rolling hash (checkpoint header) |
| contract class log fields | checked against the kernel's log hash |
| blob commitments and KZG proof | checked through `blobs_hash` and L1's point evaluation of `D` and `E` |
| the trees' witness | checked against the trees' roots |
| public simulations' contract DB answers | checked: class ids, instance addresses, updates; the simulation tied to the kernel |
| the tx base proofs' IPA claims | **unchecked** |

## What changed from the plan

- **The default schedule** is `2,2,0`, since the L1-to-L2 conditions need three checkpoints.
  The 32-tx fixture uses `16,15,0,1`: 32 transfers, four checkpoints, and room for the late
  message after a checkpoint without messages.
- **Only `EMPTY_EPOCH_OUT_HASH` was missing** from the generated constants.
  `DOM_SEP__INBOX_ROLLING_HASH` and `MAX_PROCESSABLE_L2_GAS` were already there.
- **The 33-checkpoint check** is in `EpochInput::read`, so the input is rejected before any work.
  The tree's full error is the same.
- **The moved message.** Not every move to the next transaction changes the out hash. The
  fixture test moves the first of the three messages, and a unit test documents the moves that
  don't.
- **The L1-to-L2 changes** in the first block all fail at the anchor check, not on the trees or
  the header. The last block's show the header change. A move to the checkpoint before was added,
  since the last checkpoint has no next one.
- **One more test,** `a_changed_l2_to_l1_message_in_a_kernel_breaks_its_proof`. The plan only
  asked to name the existing ones, and none of them changed a kernel's message.
- **The private log check's cost** was measured on its own: it is almost all of the validity
  rules.
- **No tenth commit:** no guest documentation or lockfile changed.

## Risks, as they stand

- **A checkpoint with several blocks** is still covered by the vectors and synthetic data only.
  So is the split of L1-to-L2 messages over the blocks of one checkpoint.
- **A reverted public transaction with messages** is on no fixture (section 9, item 3). The
  program takes a public transaction's messages from the simulator, which drops a reverted
  phase's.
- **Consuming an L1-to-L2 message appended before the epoch** is not on the fixture. The
  fixture's consumption reads a leaf the epoch appended. An older leaf needs a witness of its
  path from the start state, which the fixture's `start` does not record. The loader may take it
  from the AVM inputs' hints, as it does for other reads, but this is untested.
- **The L1-to-L2 tree's cost.** 1,024 messages in one checkpoint would add about 15 M ZisK steps
  (37 M SP1 cycles). L1's cap allows it, and a backlog can make a checkpoint consume it.
- **The validity rules against the node's** were compared line by line with
  `private_tail_validator.nr`, and match:
  - the block 1 exception, and `>=`;
  - `<=` for the gas limit;
  - every slot, `length <= 16`, zeros from the length on.

  A rule looser than the node's would still show nowhere.
- **The program's assumptions about its range** are L1's to enforce (section 9, item 6). They
  are written in `output.rs` and `lib.rs`.
- **The fixture timing** proved deterministic under automine, because the test waits for the
  archiver before each consuming block. A sequencer that consumed less greedily would trip the
  test's assertions, by design.

## For the review of the L2-to-L1 design (section 9, item 1)

- **The shape made one test harder.**
  - Two kinds of tree and no domain separation between levels mean the root does not say which
    transaction sent a message.
  - A wonky tree skips zero entries, and the unbalanced split means a transaction's tree of
    `[a, b, c]` and a block's tree of `[H(a, b), c]` have the same root.
  - Moving the last of three messages, or a lone message, into a neighbouring transaction that
    sent none gives the same out hash.
  - Nothing is invented by this, since the messages and their order are committed. But "moved
    message gives another root" is not a property of the protocol.
- **The code was easy to get right.** The node's wonky tree is a store-based algorithm that
  shifts nodes up, but it equals a ten-line recursion with `join`. The vectors were the only way
  to be sure of that.
- **What each level costs** in the guest is negligible either way:

  | Level | ZisK steps |
  | --- | --- |
  | message hash (148 bytes, part of the blob work) | ~305 |
  | tree node (64 bytes) | ~350 |
  | epoch tree, per checkpoint | 5 nodes, ~1.7 k |
  | a transaction of 8 messages | 7 nodes |
  | a block of n transactions with messages | n − 1 nodes |

  All of a 39-tx epoch's out hash is 9 k steps, or 0.2 M with 8 messages in every transaction.
  The choice of shape can follow what L1's Outbox and the node's membership paths need.
- **The per-checkpoint leaf is cheap to keep.** It is what lets L1 accept a proof of the first
  `k` checkpoints, and the guest's append is five hashes per checkpoint.
- **L1-to-L2 messages** are where the cost is: ~14.4 k steps per message for the Poseidon2
  message tree, against ~222 for the SHA-256 chain. A review of messaging should weigh the tree's
  hash. Contracts consume against it, so changing it is a protocol change.
