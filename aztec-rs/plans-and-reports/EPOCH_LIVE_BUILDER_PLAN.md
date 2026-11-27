# Live epoch input builder: plan

Today the chonk-epoch input builder is a batch tool. It reads a fixture directory that an e2e test
prepared with knowledge of the whole epoch, runs the epoch's transition once, and writes the input.
This plan turns it into a builder that follows the chain:

- It starts from the state before an epoch.
- It takes the epoch's blocks one at a time, plus each checkpoint's end, and re-executes them.
- It writes the input's frames as it goes, and finishes the input when its caller says the epoch
  is over.

It runs as a long-running service with an IPC schema. It reads the world state from the node's wsdb
and pre-epoch contracts from the node's cdb. A seeded mode, recorded from a real run, serves tests
and fixtures. The first version is driven by checkpoints from L1; proposed blocks from p2p come
later.

Everything in section 2 was settled with the user. Section 4 is the work, M0 to M7, with M8 (prover
node integration) only on the user's word. Write the report as `EPOCH_LIVE_BUILDER_REPORT.md`
(section 6).

## 1. Context

Paths are relative to the repository root. `aztec-rs/` is the Rust workspace; its guests are under
`aztec-rs/zisk` and `aztec-rs/sp1`.

### 1.1 Today's builder

`aztec-rs/input-builders/chonk-epoch-input-builder` calls `aztec_epoch_chonk::fixture::load_timed`,
which calls `aztec_epoch::fixture::load_with_report_timed` (`crates/aztec-epoch/src/fixture.rs`). It
does the following, in order:

1. It parses `fixture.json` (the whole epoch at once).
2. It builds each public transaction's `GuestInput` from `avm_inputs.bin`. That runs a first
   simulation (`record_in_batch`, `crates/avm-guest/src/db_answers.rs:53`) to record the contract
   DB's answers.
3. It runs the whole transition (`state::run`) with a `Recorder` env (`fixture.rs:435`). The
   recorder records the trees' witness. For a public transaction it simulates a second time, on
   `HintedTrees` (AVM merkle hints, with a fallback to the start state), and checks the per-tx end
   snapshots of the AVM inputs.
4. It reduces every Chonk proof and makes its TripleIPA advice (`aztec_ipa::prover::advice`).
5. It folds, expands the folded polynomial, proves, and records the SRS MSM's slopes
   (`crates/aztec-epoch-chonk/src/fixture.rs:88`).

What it relies on, all made up front by `aztec-rs/scripts/epoch_fixture.test.ts` and
`gen_epoch_fixture.sh`:

- `fixture.json`'s `start`: start-state paths that the test guesses from tx effects (nullifiers,
  public data writes), next-free leaves and anchor blocks (the test around line 427). Reads of
  public transactions are not in it; they come from the AVM hints.
- `avm_inputs.bin` per public transaction: the C++ AVM's hints from the node's public processor.
- `blobs.json`: a second pass over the transition (`aztec-rs epoch blobs`, `crates/aztec-kzg`).
- `public_inputs` per transaction: the kernel output.

Where it differs from the consumer (the guest):

- The builder never runs the chonk route's batched pairing check.
- It never runs the blob opening or the checkpoint headers. Only the optional `--expected-output`
  pre-flight does, a native run of the guest code that takes 2.1 s.
- Nobody checks the KZG opening `(D, E)`, not even the pre-flight. The guest outputs `D` and `E`,
  and only L1's point-evaluation precompile checks them, so a wrong `Q` gives a valid zkVM proof
  that L1 rejects.

### 1.2 The guest

`aztec_epoch::run` (`crates/aztec-epoch/src/lib.rs:187`) does this, in order:

1. It verifies every proof through `Route::verify`. For chonk (`crates/aztec-epoch-chonk/src/lib.rs`)
   that means `reduce_deferred` per proof, then one batched pairing check (`pairing_points`) over all
   proofs, then `check_triple_ipa` with the tail.
2. It checks every transaction against the constants and ties each public one to its kernel
   (`tie::check`).
3. It runs `state::run` (`crates/aztec-epoch/src/state.rs:116`) over the whole header with the
   `Replayed` env (`WitnessReplay`, and a `Replay` of each simulation's contract answers).
4. It opens each checkpoint's blobs (`Challenges`, `Accumulator`, `crates/aztec-epoch/src/blobs.rs`),
   builds the checkpoint headers, and returns the output's digest.

The input layout (`crates/aztec-epoch/src/input.rs`, `FORMAT_VERSION` 12) is:

1. a `Header` with every checkpoint, block, transaction kind and hint;
2. each transaction's frames;
3. the tail (advice, the folded IPA proof, the slopes);
4. one witness frame for the whole epoch.

The input file (`input-builders/common/src/lib.rs`, `write_input`) is a list of length-prefixed
frames padded to words, with no frame count. Appending frames to it is fine.

The guest binaries that call `run_frames` are `zisk/program/src/bin/chonk-epoch.rs`,
`zisk/program/src/bin/honk-epoch.rs` and `sp1/program/src/bin/honk-epoch.rs`. The `Route` trait is
shared with honk-epoch (`crates/aztec-epoch-honk`), whose `verify` batch-verifies tx base proofs
(`aztec_honk::batch::verify_with_vks`).

### 1.3 What the trees ask of the world state

The trees are partial (`aztec_core::trees::{PartialTree, WorldTrees}`): they hold only the nodes on
paths the epoch touched. On a first touch they ask a `WitnessSource`
(`crates/aztec-epoch/src/snapshot.rs:153`) exactly three things:

- `low_leaf_index(tree, key, loaded)`;
- `leaf(tree, index)`;
- `siblings(tree, index, out)`.

All three are answered at the epoch's start state, whenever in the epoch they are asked
(`snapshot.rs`'s module comment says why). So the answers stay valid for the whole epoch, across
reorgs inside it. Computing roots never reads the witness.

### 1.4 wsdb

`native-packages/wsdb` (`aztec-wsdb`) is the node's world-state DB, an IPC server. Its schema
belongs to wsdb-ref: `barretenberg/cpp/src/barretenberg/wsdb_ref/wsdb_schema.jsonc`. Every read
takes a `WorldStateRevision { forkId, blockNumber, includeUncommitted }`. The builder needs four
reads:

- `FindLowLeaf`;
- `GetNullifierLeafPreimage` and `GetPublicDataLeafPreimage`;
- `GetLeafValue`;
- `GetSiblingPath`.

Rust client: ipc-codegen generates one (`ipc-codegen/README.md`, "Rust client + FFI backend":
`--lang rust --client --uds`), over the `ipc-runtime/rust` crate's transport. No Rust wsdb client
exists in the tree yet. `ipc-codegen/src/generate.ts` needs no npm packages, only node 22.6 or
later with `--experimental-strip-types`. Generated code goes under a gitignored `generated/`
directory, by convention.

wsdb-ref is the in-memory reference: same schema, served as a binary, through napi, as wasm, or
through an FFI entry. A client sends `Init` with a genesis, then `SyncBlock`s.

In the node:

- The C++ AVM pool starts bb-avm-sim with `--wsdb <path> --cdb <path>`
  (`labs/yarn-project/simulator/src/public/avm_simulator_pool.ts:319`). That is precedent for a
  second client of the node's wsdb.
- History retention defaults to `rolling:64` finalized checkpoints
  (`labs/yarn-project/world-state/src/synchronizer/config.ts`), about two epochs.

### 1.5 cdb and the Rust AVM's contract DB

The cdb schema is `barretenberg/cpp/src/barretenberg/cdb/cdb_schema.json`. Its commands:

- `GetContractInstance(address, forkId)`;
- `GetContractClass(classId, forkId)`;
- `GetBytecodeCommitment`;
- `GetDebugFunctionName`;
- `AddContracts`;
- `Create`/`Commit`/`RevertCheckpoint`.

The server is TypeScript, inside the node process: `labs/yarn-project/simulator/src/public/cdb_ipc_server.ts`.

- It routes each request by `forkId` to a `PublicContractsDB` that TS registered with a timestamp
  (`registerFork(forkId, db, timestamp)`).
- `PublicContractsDB` (`public_db_sources.ts`) wraps the archiver's `ContractDataSource`. It keeps a
  checkpoint stack, and parses deployment data in TS (`addContractsFromLogs`).

The Rust AVM's `ContractDb` trait (`crates/avm-simulator/src/db.rs:17`) has
`get_contract_instance`, `get_contract_class`, `get_contract_update_preimage`, `add_contracts` and
the checkpoints. How the AVM uses it (`crates/avm-simulator/src/contracts.rs`):

- **Instance lookup (line 37).** A contract whose deployment nullifier is not in the trees is "not
  deployed", whatever the DB says. A DB that knows too much is harmless. But a nullifier that exists
  with no instance in the DB is a fatal assertion. A DB that knows too little breaks the epoch.
- **Current class (`check_current_class_id`, line 122).** It reads the class updates' hash from the
  trees and asks the DB for the preimage `(metadata, pre, post)`, which the instance registry stores
  beside the hash in public storage. The instance's current class id must be the one that preimage
  gives at the block's timestamp. Both answers depend on the block, and on earlier transactions in
  it.
- **Classes.** `check_contract_class` checks a class against its id, and `decode_bytecode_payload`
  and `canonical_bytecode_payload` convert between bytecode and the published payload.
- **No Rust parser exists** for class-published or instance-published events.

### 1.6 The prover node, the eventual caller

`labs/yarn-project/prover-node`:

- `CheckpointStore` keeps one `CheckpointProver` per L1 checkpoint, keyed by number, slot and
  archive root.
- Each `CheckpointProver` gathers its transactions through the tx provider and forks world state per
  block.
- An L1 reorg prunes them (`cancelAndRemoveAboveBlock`).
- `prover-node.ts` handles `chain-checkpointed` and ignores `chain-proposed`.
- `EpochProvingJobData` holds the checkpoints, the transactions, the L1-to-L2 messages per
  checkpoint, the previous block header, and the previous inbox rolling hash.

Proofs are never on L1, so transactions come from the tx provider whether the blocks come from L1 or
from p2p.

### 1.7 Numbers

The current builder on `aztec-rs/corpus/epoch-72-sha256` (79 transactions, 72 blocks), at
`taskset -c 0-15`, minimum of 3 runs (`EPOCH_BUILDER_REPORT.md` section 6.2):

| Phase | ms | Note |
|---|---|---|
| parse | 71 | |
| start state | 14 | |
| transition | 158 | about 2.0 ms per tx |
| openings | 73 | about 15 ms of CPU per tx |
| fold | 38 | |
| polynomial | 26 | |
| prove | 530 | |
| slopes | 341 | |
| **total** | **1,290** | |
| pre-flight | 2,098 | |

Guest and input, ZisK chonk-epoch, thin LTO:

- 268,110,159 steps;
- ELF 18,849,416 bytes;
- input 27,231,904 bytes. About 18.9 MB of it is the slopes (589,790 × 32 bytes, the same in
  every epoch). A Chonk proof is 80,096 bytes.

The load to plan for: epochs are 32 slots of 72 s (`l1-contracts/scripts/network-defaults.json`).
At 1 TPS that is about 2,300 transactions per epoch, and about 72 per checkpoint, which is our
fixture's size. Plan for a few thousand transactions per epoch.

## 2. Decisions (settled with the user)

1. **The builder runs the consumer's code.**
   - `aztec_epoch::run` becomes a block-by-block stepper, generic over where its inputs come from.
     The guest drives it from frames, with replaying readers. The builder drives it from blocks,
     with recording readers: a DB query plus a record of the answer, as the C++ AVM's hint
     collection does.
   - There is no separate recording path, and the pre-flight becomes optional.
   - The guest may cost at most **+1% steps** for this.
   - The one tested exception is M6 of the previous plan: the host's fold uses arkworks' MSM inside
     the same `fold_advised_reads`, with the same identity check. It stays, because the guest's MSM
     with in-place inverses would take seconds at thousands of transactions.
2. **Partial trees stay.** They are the guest's code. wsdb is a read-only oracle for the start
   state. The builder never writes to wsdb and never forks it.
3. **The builder owns the contract state, in Rust.**
   - **In-epoch deployments:** parsed in Rust from each transaction's logs, into an overlay with its
     own checkpoints.
   - **Pre-epoch data:** instances and classes, which never change once deployed, fetched from the
     node through the cdb and cached.
   - **Block-dependent answers** (the current class id and the update preimage): computed in Rust.
   - TS keeps no builder state, and its answers don't depend on a timestamp.
4. **Seeded mode copies the C++ pattern.** In C++, `HintingRawDB` and `HintingContractsDB`
   (`vm2/simulation/lib/hinting_dbs.hpp`) record, and `HintedRaw*DB` (`raw_data_dbs.hpp`) replays.
   Here, a hinting wrapper around the real sources writes a seed file, and a seeded source replays
   it. Seeds come from the builder's own queries, never from guesses.
5. **The fixture and the input format change freely, and fixtures get regenerated.** A new fixture
   comes from an e2e network that lands checkpoints on L1. A driver then reads the epoch from L1,
   plus its transactions, and runs the builder in record mode against the node's wsdb and cdb.
6. **A long-running service with its own ipc-codegen schema.**
   - The TS caller stays lean: it copies fields out of `Tx`, `L2Block` and `Checkpoint`.
   - Rust derives the kernel, the tx hash, the AVM `Tx`, the deployment data and the `GuestInput`.
   - It must not clash with what the node does with its wsdb (section 4, M5).
7. **Reorgs.** The builder snapshots its state at each checkpoint start and keeps a bounded number
   of snapshots.
   - A rollback restores the snapshot and replays forward.
   - A rollback older than the retained snapshots replays from the epoch start.
   - A reorg that reaches the epoch's start block aborts the epoch.
   - Memory, not time, sets the retention: a few thousand transactions per epoch must fit.
8. **Chonk-epoch only.** Honk-epoch must still build and pass its tests, and is not measured.
9. **The first version takes L1 checkpoints.** p2p comes later.

## 3. Rules

- **Where to work.** Use the default checkout, branch `fc/avm-sim-rs`, as the previous builder plan
  did. Other agents may work in this checkout: stage only your own files (`git add <files>`, never
  `-A`), and don't touch other untracked files.
- **Commits.** Commit after each milestone, with Conventional Commits. Put measurements in the
  message: steps, ELF size, input size, timings, memory. No Claude attribution.
- **Builds.** Release builds only: `cargo test --release`.
- **ZisK.** Thin LTO. For steps, use `aztec-rs/scripts/zisk.sh execute ... --steps-only` (or
  `ziskemu -m` on the prepared input), never the `-X` statistics run. Record the ELF size whenever
  you measure steps.
- **Timing.** Use `taskset -c 0-15` as the guide, minimum of 3 runs. The host is shared and noisy
  (14–60%), so compare only columns of one table. Use at most 32 CPUs, and run heavy jobs (e2e,
  bb) under the memory limit `gen_epoch_fixture.sh` already uses.
- **Checks.** Run only the checks this plan names. No Docker and no extra test rigs. Answer questions
  from code and reports.
- **Comments.** No comments that compare code with what it used to be. Write rustdoc for public
  items, and no other comments unless the reason is not obvious from the code.
- **The labs submodule** changes only through `labs-patches` (root `CLAUDE.md`), and only in M8.
  Before M8, TS code lives in `aztec-rs/scripts` and is copied into labs' end-to-end tree for a run,
  as `gen_epoch_fixture.sh` already does with the fixture test.
- **Failures.** If a check fails, assume your change caused it.
- **Stopping.** Stop and report after M7. M8 starts only when the user says so.

## 4. Work

### M0. Baseline and facts (no code)

Measure at HEAD, chonk-epoch only:

- the builder's `--timings` on `corpus/epoch-72-sha256` and `testdata/epoch`;
- ZisK steps and the ELF size;
- the input's size and SHA-256, and the `--expected-output` digest.

These are the reference for M1 and M2.

Then settle these facts from the code (TS in `labs/yarn-project`, C++ in `barretenberg/cpp`), and
write the answers into the report (section 6.0) before starting M1:

1. **L1-to-L2 messages.** Are they per block or per checkpoint? TS keeps them per checkpoint
   (`EpochProvingJobData`); our `Block` has them per block. Find how `fixture.json` splits them and
   what the protocol does, so the driver can fill blocks from what TS has.
2. **Class updates' storage.** Which public data slots hold the preimage `(metadata, pre, post)`
   beside the hash at `contract_update_hash_leaf_slot` (the `DelayedPublicMutable` layout of the
   instance registry; `stdlib/src/delayed_public_mutable`, `avm-simulator/src/contracts.rs`)? And
   how do the TS and C++ AVMs obtain the preimage in a real run (merkle DB reads or the contract
   DB)?
3. **cdb answers.** The wire shape of `GetContractInstance` and `GetContractClass` answers. Whether
   the instance answer depends on the registered timestamp beyond `currentContractClassId` (for
   example, whether instances deployed after the timestamp are filtered out). How a class answer
   converts to `PublishedContractClass` (the payload, via `canonical_bytecode_payload`).
4. **Deployment data in TS.** How `AllContractDeploymentData.fromTx`,
   `ContractClassPublishedEvent.extractContractClassEvents` and
   `ContractInstancePublishedEvent.extractContractInstanceEvents` choose and parse logs, per half
   (non-revertible, revertible).
5. **The Chonk proof in a `Tx`.** How it maps to the fixture's `chonk_proof` bytes (public inputs,
   then the proof; the e2e test writes them). How `publicFunctionCalldata` lines up with the call
   requests. How `contractClassLogFields` lines up with the kernel's class log hashes.
6. **wsdb semantics.**
   - `GetSiblingPath`'s order (leaf level first?) and length.
   - `FindLowLeaf`'s `alreadyPresent` against `WitnessSource::low_leaf_index`'s contract.
   - That a second client may read a historical revision while the node commits new blocks: LMDB
     readers, and the server's threading.
7. **The previous inbox rolling hash.** Where the prover node gets it.

### M1. The stepper and the new layout (guest code; the only step budget)

**The stepper.** In `aztec-epoch`, split `run` into a stepper. The names are a sketch:

```rust
let mut epoch = Epoch::start(&epoch_header, &route, &mut env, advisor)?;  // previous block, archive read
epoch.block(&block, txs, &mut env, advisor)?;          // one block: its txs, the header, the archive
epoch.end_checkpoint(&checkpoint_hints, advisor)?;     // blob opening, checkpoint header, out hash
let outcome = epoch.finish(tail, pairing, advisor)?;   // batched pairing, TripleIPA check, output
```

**The route splits into a pure per-transaction step and a final one.**

- *Per transaction* (`reduce`, no state; the builder runs it in parallel and ahead of the block,
  cached by tx hash):
  - chonk: `reduce_deferred`, giving the kernel output (`tx_base_output`), the TripleIPA opening and
    the pairing terms;
  - honk: the frame's public inputs as the kernel output, and the proof kept for the end.
- *Final step:*
  - chonk: `pairing_points(...).check` over every transaction's terms, then the TripleIPA check
    with the tail;
  - honk: `verify_with_vks` over the kept proofs, then `check_ipa_claims`.
- Checking a proof after its kernel output was used is sound: nothing is committed before `finish`.

**What stays and what moves.**

- `Env` keeps `witness()` and `simulate()`; those are the readers.
- The per-transaction checks and `tie::check` move into `block()`.
- The transition loop's body (`state.rs:145-226`) becomes `block()`.
- The checkpoint loop's body (`lib.rs:271-294`) becomes `end_checkpoint()`.
- The chonk tail's slopes become an advisor argument of the final step. The guest passes a
  `SlopeTape` over the input. The builder passes `BatchedSlopeRecorder` and arkworks' MSM for the
  fold (decision 2.1).

**The layout, `FORMAT_VERSION` 13: block-ordered and append-only.**

1. An epoch frame: the constants, hints and previous block header.
2. The witness segment of the epoch start.
3. For each block:
   - a block frame, tagged *block*: global variables, L1-to-L2 messages, transaction kinds;
   - for each transaction: its route frames (chonk: the proof, then its TripleIPA advice), its
     contract-class-log hint, and for a public one its `GuestInput`;
   - the block's witness segment.
4. After a checkpoint's last block, a frame tagged *checkpoint end*: its blob commitments and `Q`.
5. A frame tagged *epoch end*, then the route's tail (chonk: the folded IPA proof, the slopes).

Rules for the layout:

- The guest checks the limits as it counts (checkpoints, blocks per checkpoint, messages per block),
  and needs no lookahead.
- Each witness segment must be used up exactly by its step.
- Moving the advice into each transaction's frames means the builder's output for a transaction is
  complete when the transaction arrives.
- Adjust the details if something reads better, but keep three properties: block order, append-only,
  and self-describing.

**Update the guests and the old loader.**

- The three guest binaries and `aztec-cli` read the new layout through the stepper.
- `aztec_epoch::fixture`, the current loader, drives the stepper with its `Recorder` env and writes
  the new layout. It stays for honk-epoch, and for the M2 converter.

**Checks.**

- On the same epochs as M0 (`corpus/epoch-72-sha256`, `testdata/epoch`), the output digest equals
  M0's.
- ZisK steps on `epoch-72-sha256` are at most +1% over M0. Report the ELF size.
- The chonk-epoch tests (`crates/aztec-tests/tests/chonk_epoch.rs`, `aztec-epoch`, `aztec-ipa`)
  pass.
- Honk-epoch builds, and its input builder and tests (`tests/epoch.rs`) pass on the old loader.
- `tests/exports.rs` still passes, or say exactly why not. The previous report found the L1 fixture
  test already stale.

### M2. The builder library, in seeded mode

A host crate, `crates/aztec-epoch-builder` (behind the `host` features, never compiled by a guest).

**Inputs.** Rust types that the service (M5) also carries:

- `EpochStart`: the constants (chain id, version, VK tree root, protocol contracts hash, prover id),
  the protocol contracts' derived addresses, the previous block header, the previous archive root,
  the previous inbox rolling hash, and the start block number.
- `BlockInput`: the node's block header, the block's L1-to-L2 messages, and its transactions.
- `TxInput`: the Chonk proof bytes (public inputs, then the proof), the kind, the public calldata
  (matched to call requests by calldata hash), and the contract-class-log fields if any.
- `CheckpointInput`: the node's checkpoint header (its hash is what L1 stores).

**`EpochBuilder`.**

```rust
EpochBuilder::start(start: EpochStart, sources: Sources, options) -> Result<Self>
builder.add_tx(tx: &TxInput)                     // optional: reduce + advice ahead of the block, cached
builder.add_block(block: BlockInput) -> Result<BlockReport>
builder.end_checkpoint(c: CheckpointInput) -> Result<CheckpointReport>
builder.finish(&self, out: &Path) -> Result<FinishReport>   // does not consume; prefix = now
builder.rollback(to_block: u32) -> Result<()>                // M3
```

**What `add_block` does.**

1. It reduces the block's proofs in parallel: `Route::reduce` and `aztec_ipa::prover::advice`,
   cached by tx hash.
2. It derives each kernel output (`tx_base_output`) and, for each public transaction, its
   `GuestInput`:
   - the AVM `Tx`, built from the kernel and the calldata, field by field as `tie` checks them, with
     the effective gas fees from `tie::effective_gas_fees`;
   - the deployment data, built from the kernel's private logs and the class-log fields;
   - the block's global variables, the protocol contracts, and the configuration (prover id, no
     fee skip, no public inputs).
   - The simulation gets the full `Tx`. The `GuestInput` stores it without deployment data, as
     `from_proving_inputs_in_batch` does today.
3. It runs `epoch.block()` with a recording env:
   - the witness through `Recording { out, source: Hinting(start_state) }`;
   - each simulation through `TreesDb` on the trees (as `Replayed::simulate` does) and a recording
     `ContractDb` over `EpochContracts`. The answers become the `GuestInput`'s contract answers.
4. It appends the block's frames to the epoch's frame file.
5. It checks the computed header against the node's.

**What `end_checkpoint` does.**

1. It computes the commitments and `Q` with `aztec_kzg` (`commitments`, `open`) from the
   checkpoint's blob data.
2. It runs `epoch.end_checkpoint()`, then checks the checkpoint header's hash against the node's,
   and the commitments' `blobs_hash` against its header.
3. It appends the frame.

**What `finish` does.**

1. Fold (arkworks), polynomial, prove (`aztec_ipa::prover`).
2. Run `epoch.finish()` with `ArkworksPairing`, the recording slope advisor and arkworks' fold MSM.
3. Check the KZG opening on the host (`aztec_kzg::verify(D, E)`).
4. Write the input: the frame file's contents, the epoch end, the tail.
5. An option runs the old pre-flight (`run_frames` with `InPlace`) as an extra check, off by default.

**Sources (decision 2.4).**

- `StartState`, which is `WitnessSource`:
  - a seeded implementation that replays a seed (`SnapshotSource`/`StartTree` already have the
    shape: paths and low leaves);
  - `Hinting<S>`, which records every answer into a seed. With each sibling path it also records
    the leaf at that index, so a seed's paths are complete.
- `ContractBase`, for pre-epoch contracts only: `instance(address)` (the preimage that never
  changes: salt, deployer, original class id, initialization hash, public keys) and
  `class(class_id)`. Seeded and hinting versions; record negative answers too.
- `EpochContracts`, which implements the AVM's `ContractDb`:
  - the in-epoch overlay, from `add_contracts`. Port the TS event parsing (M0, fact 4) to Rust,
    keep tx checkpoints, and keep it in the snapshot.
  - `ContractBase` for the rest.
  - The current class id and `get_contract_update_preimage` are computed in Rust from the registry's
    public storage (M0, fact 2), read **without recording**: a slot's leaf held in the trees if the
    epoch loaded it, otherwise the start state's value from `StartState`. That is the same rule as
    `SnapshotSource::low_leaf_index`.
  - That read must never touch the witness tape: the guest does not make it.
- A seed file (msgpack) holds the start-state answers and the contract base answers.

**The converter, and the new chonk-epoch input builder.**

- A converter from today's fixture format to the new one (section 4, M6, fixture v2). It runs the
  M1 loader once with a hinting wrapper on its witness source and its contract DB. The recorded
  witness items are start-state values that the guest checks against the start roots, so they make
  a correct seed. Block and transaction inputs come from `fixture.json` and the transaction
  directories (calldata from the AVM inputs' `Tx`).
- `chonk-epoch-input-builder` becomes a seeded-mode driver of the library on a v2 fixture, with
  `--timings` per block, per checkpoint, and at finish.

**Checks.**

- On `corpus/epoch-72-sha256` and `testdata/epoch`, converted, the new builder's output digest
  equals M0's.
- Report whether the input is byte-identical to M1's. It should be: same queries, same answers,
  same order. Explain any difference.
- Steps on the converted `epoch-72-sha256` stay within M1's.
- A test that a changed seed answer (a sibling, a leaf, a low leaf index) makes the guest reject the
  input.
- A test that a wrong `Q` fails `finish`'s KZG check.
- A test that a node block header or checkpoint header that differs is reported at its block or
  checkpoint.

### M3. Snapshots, rollback, prefixes, memory

- **Snapshot** at each checkpoint start: the stepper's state (the partial trees and archive, the
  `BatchCache`, inbox hash, out-hash tree, blob accumulator, checkpoint headers, the route's deferred
  openings and terms), the contract overlay, and the frame file's length.
  - Keep the last `K` snapshots (an option, default 4).
  - Caches keyed by tx hash, and start-state answers, are not part of a snapshot: they stay valid.
- **`rollback(to_block)`:**
  - truncate the frame file;
  - restore the newest retained snapshot at or before `to_block`'s checkpoint;
  - replay the kept blocks after it, which the builder holds as inputs;
  - if no retained snapshot is old enough, replay from the epoch start;
  - if `to_block` is at or before the start block, return an error that says the epoch must
    restart.
- **`finish` at a checkpoint boundary** writes the input of the epoch so far (a partial epoch) and
  leaves the builder able to continue.
- **Memory.** Account for every structure the builder holds per transaction and per checkpoint (the
  proof, the reduced opening and pairing terms, the advice, the overlay, tree nodes, caches) and for
  a snapshot's size and clone time. Measure on the converted epoch-72, and project the peak at
  3,000 transactions with `K` = 4 and with `K` = all. Frames are on disk, so they are not in
  memory.

**Checks.**

- Feeding blocks, rolling back into an earlier checkpoint, then feeding the same or other blocks
  gives the input of a builder fed only the final blocks: byte-identical.
- A rollback deeper than the retained snapshots works through the full replay.
- A prefix `finish` at checkpoint `k` equals the input of a builder fed only `k` checkpoints.
- Report the projections. The user decides whether they are acceptable; if the projection with
  `K` = 4 exceeds 4 GB, say so first.

### M4. The real sources: wsdb and cdb clients

**Clients.**

- Generate Rust clients from `wsdb_schema.jsonc` and `cdb_schema.json` with ipc-codegen
  (`--lang rust --client --uds`), in a host-only crate.
- Invoke the generator from the crate's `build.rs`, into a gitignored `generated/` directory, and
  fail with a clear message if node is missing. If that conflicts with how aztec-rs builds, generate
  from `aztec-rs/bootstrap.sh` instead and say why.

**`WsdbStartState`** implements `StartState`:

- reads at `WorldStateRevision { forkId: 0, blockNumber: start_block, includeUncommitted: false }`;
- `FindLowLeaf`, the leaf preimage calls, `GetLeafValue`, `GetSiblingPath`, with the semantics M0
  settled;
- a cache of every answer for the epoch.

**`CdbContractBase`** implements `ContractBase`:

- `GetContractInstance` and `GetContractClass` under a fork key that TS registers for the builder,
  with a plain archiver-backed `PublicContractsDB`;
- never `AddContracts`, never checkpoints;
- the instance answer's `currentContractClassId` is ignored (the builder computes it);
- cached for the life of the process: these answers never change.

**cdb caveats.** Keep them in the code's rustdoc and the report:

1. **Latency.** It runs on the node's JS event loop, so every miss is a round trip into TS whose
   latency depends on the node's load. The cache matters.
2. **The fork key.** It must not collide with the wsdb fork ids that the node's own AVM simulations
   register. TS owns registration and unregistration.
3. **The registered timestamp** still shapes TS's answer. The builder must not depend on it (M0,
   fact 3). If instances are filtered by timestamp, register at the epoch's last timestamp seen, or
   add a timestamp-free lookup when M8 changes labs.
4. **The archiver lags the blocks the builder processes.** That's why in-epoch deployments come from
   the overlay. A base answer that is "too new" is harmless (contracts.rs:62). A missing one, for a
   contract whose nullifier exists, is fatal. Report it as a builder error naming the address.
5. **Bytecode** crosses JS as msgpack: cache by class id, and check every class with
   `check_contract_class`. The AVM does that anyway.

**Test.** Run the trees on `WsdbStartState` against a wsdb-ref:

1. `Init` a genesis.
2. `SyncBlock` a few blocks of synthetic note hashes, nullifiers and public data writes.
3. Take the start revision of one block.
4. Apply the next block's operations to `WorldTrees` over `Recording { source: WsdbStartState }`.
5. The roots must equal wsdb-ref's after it `SyncBlock`s the same operations.

This pins the low-leaf, leaf and sibling semantics. The cdb client is tested in M6's e2e run.

### M5. The service

**The schema.** Write `aztec-rs/crates/aztec-epoch-builder/epoch_builder_schema.jsonc` (format:
`ipc-codegen/SCHEMA_SPEC.md`), with a Rust server (`--lang rust --server`) in a binary
`aztec-epoch-builder` and a TS client (`--lang ts --client`) for the driver. Commands, with an epoch
id on each, and at most two epochs open, so the next can start while the last finishes:

- `StartEpoch`: an `EpochStart`; the sources (wsdb socket path, cdb socket path and fork key) or a
  seed path; an optional seed path to record to; `K`; a work directory.
- `AddTx`, `AddBlock`, `EndCheckpoint`, `Rollback`: the library's calls.
- `Finish { outPath, preflight }`: writes the input and returns its size, SHA-256, transaction count
  and timings.
- `AbortEpoch` and `Status`.

**Coexisting with the node's wsdb.**

- The service only reads, at the start block's revision. It never creates forks, writes, commits or
  unwinds.
- The caller must keep the start block's history for the open epoch. The default `rolling:64`
  finalized checkpoints covers it. If history is too short, the reads fail: return that as an error
  that says so.
- The caller must abort the epoch on an unwind past the start block.
- Document all of this in the schema's description and the report.

**Checks.**

- The M2 and M3 tests pass through the service (FFI or socket), not only through the library.
- Recording the converted epoch-72's requests and replaying them through the service in seeded mode
  gives the same input.

### M6. Fixture v2 and the e2e record flow

**The driver.** A TS driver module in `aztec-rs/scripts` (copied into labs' end-to-end tree for a
run, like the fixture test). Given a node, it:

- builds `EpochStart` from the node (M0, fact 7, for the inbox hash);
- for each L1 checkpoint of the epoch, in order: gets the checkpoint and its blocks from the node,
  the L1-to-L2 messages (M0, fact 1), and the transactions by hash from the node, falling back to
  the test's own `Tx` objects. It copies their fields into `TxInput`, `BlockInput` and
  `CheckpointInput`, sends them, and ends each checkpoint;
- calls `Finish`.

The driver is a field copier. Everything derived happens in Rust.

**The e2e test.** Rewrite `epoch_fixture.test.ts`:

- It runs the network normally: the C++ AVM in fast simulation, no AVM input dumps, real client
  proofs with `BB_CHONK_TRANSCRIPT=sha256`. It sends and consumes messages as the header comment
  describes.
- It waits until the epoch's checkpoints are on L1.
- It starts the builder service in record mode:
  - wsdb: the node's socket (the world-state instance's IPC path, reached as the current test
    reaches `worldStateSynchronizer`);
  - cdb: a `CdbIpcServer` the test hosts, with a `PublicContractsDB` over the node's archiver,
    registered under the builder's fork key.
- It runs the driver.
- Support checkpoints of several blocks in the schedule, if the e2e setup can make them (several
  blocks per slot). Otherwise keep one block per checkpoint and say so.

**Fixture v2** is a directory:

- the request log the driver sent, in the service's wire encoding: `StartEpoch`, then `AddBlock` and
  `EndCheckpoint` in order;
- the seed file;
- the input and its expected output;
- the hiding kernels' VKs, as now;
- a manifest.

It drops `fixture.json`'s `start`, `avm_inputs.bin`, `blobs.json` and `public_inputs`. The
checkpoint headers in the requests are the ones L1 stored, so a seeded replay checks the builder's
checkpoint headers against L1's.

**Regenerate and port.**

- Update `gen_epoch_fixture.sh`.
- Regenerate `testdata/epoch`, `corpus/epoch-32-sha256` and `corpus/epoch-72-sha256` with their
  current schedules.
- Port what reads `testdata/epoch`: `tests/chonk_epoch.rs`, `aztec-rs epoch l1-fixture` and
  `blob-vectors`, `tests/exports.rs`. Keep honk-epoch's fixture and loader as they are.

**Checks.**

- The e2e run finishes. The record-mode input's output digest equals the seeded replay's, and the
  inputs are byte-identical.
- The guest accepts the input with the expected output (ZisK).
- Every checkpoint header matches L1's.
- Report the number of wsdb and cdb queries, and their time, from the record run.

### M7. Measurements and report

On the v2 `corpus/epoch-72-sha256`, seeded, at `taskset -c 0-15` and `0-31`:

- `AddBlock` latency (a minimum, and per transaction);
- CPU per transaction (reduce plus advice, the transition, encoding);
- `EndCheckpoint` latency, KZG included;
- `Finish` latency, by phase;
- the optional pre-flight.

From M6's record run: the same, plus wsdb and cdb query counts and times.

Also:

- the M3 memory projections, measured again on v2;
- steps, ELF and input size on the regenerated fixtures (new epochs, so there is no budget: report
  only), plus M1's and M2's comparisons on the old epochs;
- a statement of whether the builder keeps up with 1 TPS and with 10 TPS: CPU per transaction ×
  rate against cores, and the latency of one full checkpoint arriving in one block;
- the `Finish` latency projected at 2,300 and 3,000 transactions. The fold and polynomial grow with
  the transaction count; the proof and the slopes are fixed by the 2^15 SRS.

### M8. Prover node integration (only when the user says so)

Through a labs patch (`labs-patches`):

- A lean feeder in `prover-node`, behind a config flag. It starts the builder service with the
  node's wsdb path and a cdb fork key it registers.
- From `CheckpointStore`/`CheckpointProver`: one `StartEpoch` per epoch, `AddTx` as transactions are
  gathered, `AddBlock` and `EndCheckpoint` per checkpoint, `Rollback` on `cancelAndRemoveAboveBlock`,
  `AbortEpoch` on a prune of the epoch, and `Finish` when the session says the epoch is done.
- L1 checkpoints only.

## 5. Later (not in this plan)

- **Proposed blocks from p2p.** `chain-proposed` and block and checkpoint proposals, so the builder
  runs ahead of L1. Reorgs then become routine at checkpoint granularity, which M3 already handles.
- **A fold with a running transcript** (a guest change). The fold and polynomial would accumulate per
  block, leaving about 0.9 s fixed at `Finish` whatever the transaction count.
- **Streaming into the prover.** `STREAMING_FINDINGS.md` section 4; the v13 layout is already block
  ordered and append-only.
- **wsdb batch reads** (`FindSiblingPaths` and the others), and pinning the start block with a fork
  if history retention proves fragile.
- **Host IPA work.** The generator fold and the two slope passes in parallel
  (`EPOCH_BUILDER_PLAN.md` section 4).
- **Honk-epoch** on the new builder.

## 6. Report

Write `EPOCH_LIVE_BUILDER_REPORT.md`:

- **6.0** M0's facts and baseline.
- **Per milestone:** what was built, its commit, the checks run and their results, and any deviation
  from this plan with its reason.
- **The tables M7 lists.**
- **The cdb caveats as they turned out.**
- **What is left.**

Start it with one line naming its reader (the user).
