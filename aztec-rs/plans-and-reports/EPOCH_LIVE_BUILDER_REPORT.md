# Live epoch input builder: report for the user, who owns this work

Written for: the user, who owns the live epoch input builder (plan: `EPOCH_LIVE_BUILDER_PLAN.md`). Branch `fc/avm-sim-rs`.
Chonk-epoch only (the honk-epoch program, builder and tests were removed by the cleanup, by the user's decision). Timings
are the minimum of 3 runs, under `taskset -c 0-15` on the shared dev host unless noted; the host is noisy (the same code
varies 14-60% between runs), so compare numbers only inside one table.

## Decisions for the user

Settled with the user on 2026-11-24. Each item gives the finding, corrected where the first version of this section was
wrong, and what will be done. **W1-W3** (end of the section) are done (commits `b0e18c5c84`, `a72472a5f3`, `a74e238486`,
`dd3473891a`, `e03ddfed3d`); their measurements are in the section "W1-W3: after the decisions", after M7.

1. **The pairing-points cost: option A.** The finish's pairing-points phase (`aztec_chonk::pairing_points`: the guest's
   bucket MSM with in-place inverses, run natively, single-threaded) costs 11.5 ms per proof: 1.0-1.3 s at 79 txs,
   **26.4 s at 2,300 and 34.4 s at 3,000** (16 cores; M7.9), 93% of the route's 37 s finish at 3,000. M8's feeder will ask
   for a prefix input after every checkpoint, and each prefix reruns the phase over all the epoch's proofs so far: at
   1 TPS about 440 core-seconds per epoch, the last prefix alone 26 s.
   *Correction*: the first version said A leaves the CPU unchanged. It does not. One proof alone is an MSM of about 113
   terms (83 of its own, the 29 VK commitments, the generator), which the guest's MSM does with 5-bit windows: about 8,200
   curve operations with P1's three terms. In the batch of 3,000 a proof costs about 1,900 (12-bit windows, the doublings
   and the VK terms shared). So A costs about 4x the CPU: estimated at 45-50 ms per transaction, **measured at 40.4 ms**
   (the check alone, one core; the whole `prepare` 47.2 ms), in parallel and off the critical path: about 5% of one core
   at 1 TPS.
   **Do (W1)**: the host route checks each proof's pairing terms alone, with the guest's function on one proof
   (`pairing_points(&[(vk, terms)], ..).check(pairing)`, the call `aztec_chonk::verify` makes), when the builder reduces
   the proof (`add_tx`, or `add_block` for a proof that was not prefetched). The proof cache then holds only checked
   proofs, and a bad proof is rejected naming its transaction instead of failing the batch at `Finish`.
   `HostChonkEpoch::finish` drops the batched pairing points and check. No guest code changes: `ChonkEpoch::finish` keeps
   its batched check, so the pre-flight and the proof still check the batch (the pre-flight stays off at scale, M7.10 D).
   Measure the per-proof check (one core) and the `Finish` phases (M7.4's method, M7.9's test at 79-3,000) and update M7.
   **Done** (`b0e18c5c84`): the route's finish at 3,000 txs is 1.95 s, down from 37.1 s.

2. **The service handles one request at a time** (ipc-runtime's `run` calls the handler synchronously): a `Finish` blocks
   every other request, including the next epoch's blocks and `AddTx`. With M8's prefix input after every checkpoint, that
   happens once per checkpoint. *Correction*: `Finish` at 3,000 txs was about 41 s, not 46 s (decision 10). With W1 and
   W2 measured it is about 5 s (the route's finish 1.95 s, writing 0.4 s, hashing 0.2 s, the stepper's rest up to 2.3 s
   taken linear), and the last prefix at 1 TPS (2,304 txs) about 4 s, against 72 s slots.
   **Do**: nothing now; revisit in M8 if the feeder needs it. The generated `Responder` supports deferred answers;
   `ipc-runtime`'s Rust `run` closure does not yet.

3. **The files kept by moving them: remove them, with the tests that read them.** They are `aztec-rs/testdata/avm/txs/
   {1,4,6,7,9}/avm_inputs{,.cpp_result}.bin` (five public transactions' AVM inputs with the C++ results, 1.1 MB) and
   `testdata/ipa/txs/{0..9}/proof` (ten Honk tx base proofs, 120 KB).
   **Do (W3)**: delete both directories, and:
   - `aztec-tests/tests/`: `simulate.rs`, `decode.rs`, `wire.rs` and `ipa.rs` whole; in `hashing.rs`,
     `bytecode_commitments_match_the_fixtures`; in `instances.rs`, `the_fixtures_instances_derive_their_addresses`,
     `every_field_of_an_instance_changes_its_address`, `an_incoming_viewing_key_off_the_curve_has_no_address`,
     `a_call_to_an_instance_with_another_current_class_is_rejected` and their helpers `fixture_instance` and
     `simulate_with_changed_instances`. The corpus tests (`$AVM_SIM_CORPUS_DIR`) stay.
   - `aztec-cli/tests/cli.rs`: the two `avm_simulate` tests (`missing_input_fails` stays).
   - `aztec-tests/src/lib.rs`: `public_tx_fixtures` and `epoch_fixture_public_txs`; `aztec-rs/README.md`'s sentence on
     `testdata/avm` (line 92).

   What it costs: `ipa.rs` tests plain IPA on the deleted Honk route's proofs, and `triple_ipa.rs` covers the Chonk route,
   slope replay included, so nothing is lost there. But CI (`scripts/run_tests.sh`) runs `cargo test` without
   `$AVM_SIM_CORPUS_DIR`, so `simulate.rs` is CI's only check of the Rust AVM simulator against C++ results; after the
   removal CI checks the simulator with its unit tests only. The user decided to delete it for now.

4. **The v1 fixtures: delete them.** **Done**: `aztec-rs/corpus/epoch-{32,72}-sha256-v1` and `-raw-v1` (77 MB,
   gitignored, local only).

5. **The dead `$AZTEC_EPOCH_FIXTURE` hooks: delete them.** **Do (W3)**: they are in the tests item 3 deletes
   (`hashing.rs`'s and `instances.rs`'s fixture tests, `ipa.rs`), so they go with them; check that no reader of the
   variable remains.

6. **10 TPS is not a target; 1 TPS (2,304 txs per epoch) is.** The 10 TPS numbers stay in M7.8 as a note: one checkpoint
   of 720 txs must fit 6 blobs = 24,576 fields, 34 fields per transaction (a protocol limit, not the builder's), and an
   epoch of 23,040 txs projects to about 12-13 GB of builder memory with K = 4 and an input of about 2.5 GB (linear, not
   measured). **Do**: nothing.

7. **The stale exported files: leave them stale.** *Correction*: the first version said the test of `epoch_program.json`
   was deleted. The cleanup deleted the exporters (`aztec_epoch::l1_fixture`, `aztec_kzg::vectors`,
   `scripts/gen_epoch_program_keys.sh`, `aztec-tests/tests/exports.rs`) and their source fixture `testdata/epoch`. The L1
   tests that read the files are still there and still run: `l1-contracts/test/rollup/libraries/epochprooflib/
   epochProgram.t.sol` with `EpochProgramFixtureBase.sol`, and `l1-contracts/test/verifiers/epochProgramKeys.t.sol`, with
   their read permissions at `l1-contracts/foundry.toml:63-64`. Both files are Honk's: `epoch_program.json` is a
   honk-epoch run of the old fixture from before the blobs moved to SHA-256 (`d4f4977e69`), so its D, E and digest are the
   old Keccak opening's; `epoch_program_keys.json` holds the Honk guest's SP1 and ZisK keys. Labs'
   `yarn-project/blob-lib/fixtures/epoch_blob_opening.json` came from the same fixture (it was current at the cleanup, and
   blob openings do not depend on the route).
   **Do**: nothing. The files and the L1 tests stay as they are; a generator for the Chonk program comes later.

8. **Coverage gaps.**
   - A rollback into the middle of a checkpoint (`to_block`) cannot happen live in this version: the builder takes L1
     checkpoints only (plan decision 9), and an L1 reorg removes whole checkpoints. It becomes reachable with proposed
     blocks from p2p. Unit tests cover the replay. **Do**: nothing.
   - Multi-block checkpoints live: the builder and the driver need nothing (the driver handles `blockCount > 1`), but the
     automine sequencer cannot make them. **Do**: in M8, whose prover-node e2e runs a real sequencer; labs has setups that
     make several blocks per checkpoint (`end-to-end/src/multi-node/block-production/simple.test.ts`: 24 s slots, 4 s
     blocks).
   - `previousInboxRollingHash` for checkpoint 1 live: the driver sends the constant zero; a live check needs an epoch
     recorded from genesis. **Do**: nothing (low value).

9. **The `CdbIpcServer` export.** The e2e imports it from the simulator's `dest/public/cdb_ipc_server.js` because labs does
   not export it. **Do**: in M8's labs patch.

10. **Small host costs: a host SHA-256.** *Correction*: M7.9 took the input as 345 KB per transaction (27.2 MB / 79),
    forgetting that 18.9 MB of it is the fixed slopes tape (2.36M words). It is about 106 KB per transaction (M7.7), so
    **337 MB at 3,000 txs, not 1 GB**, and the file's SHA-256 with the guest-grade `aztec_crypto::sha256` (about 200 MB/s)
    costs about 1.6 s at 3,000, not 5 s; a host SHA-256 at 1-2 GB/s, about 0.2-0.3 s. With a prefix input after every
    checkpoint at 1 TPS, an epoch writes and hashes about 4.6 GB: about 23 s of hashing today, 2-5 s with a host SHA-256.
    The cache key hashes each proof once per block that holds it (0.74 ms per transaction on one core).
    No guest change is needed. The file's hash is the service's fingerprint of the input it wrote (`sha256_file` in
    `aztec-epoch-service/src/service.rs`, returned as `EpochBuilderFinishResponse.sha256`, logged by the driver, recorded
    in the fixture's `manifest.json`); the guest never computes it (its output is the Keccak digest). The cache key
    (`aztec-epoch-builder/src/builder.rs:274`) is host-only too.
    **Do (W2)**: add the `sha2` crate (new to aztec-rs's `Cargo.lock`) to `aztec-epoch-service` and
    `aztec-epoch-builder` only, for the file's hash and the cache key, and hash a block's proofs for the cache key in
    parallel. `aztec_crypto::sha256` stays the guest's. The hashes are the same, so no recorded value changes (check one
    against a fixture's `manifest.json`). **Done** (`a74e238486`): one core, 230 MB/s became 1,649 MB/s for the file and
    0.409 ms became 0.059 ms per proof for the cache key.

**The work** (done 2026-11-24 by agents, integrated by cherry-pick on `fc/avm-sim-rs`):
- **W1**, decision 1: the per-proof pairing check in the host route, the batched one dropped from the host's finish
  (`b0e18c5c84`; `dd3473891a` drops the unused `pairing_msm_len`); measurements (`e03ddfed3d` adds the per-proof timing).
- **W2**, decision 10: `sha2` for the file's hash and the cache key; the cache key in parallel (`a74e238486`).
- **W3**, decisions 3, 4 and 5: the deletions (`a72472a5f3`: 1.16 MB of testdata and 20 tests).
- **M8**: decisions 2 (concurrency, if needed), 8 (multi-block checkpoints) and 9 (the export).
- **Nothing**: decisions 6 and 7.

## Milestones and commits

| Milestone | Commit | One line |
|---|---|---|
| M0 | `db2d59a639` (HEAD measured; no code) | baseline and facts |
| M1 | `a021c6fd44` | the stepper and layout v13; +0.063% steps |
| M2a | `b311e76a89` | builder inputs, sources, seed, contracts, converter |
| Cleanup | `06c3476726` | removed honk-epoch, the standalone AVM program, `testdata/epoch`, exports; `GuestInput` renamed |
| M2b | `7357552ce6` | `EpochBuilder`, host fold route, seeded driver |
| M3 | `8820573c38` | snapshots, rollback, prefix finish, memory |
| M4 | `b293832187` | wsdb and cdb clients (`aztec-epoch-sources`) |
| M5 | `c36a3eae87` | the service: schema, server, generated Rust and TS clients |
| M6a | `ef29d8b498` | TS driver, e2e rewrite, fixture script, first record run |
| M6b | `683f3e89cb` | v2 fixtures, ports, deletions |
| M7 | `124580fe29` | measurements, the final report |

**Terms.** *Output*: the 32-byte public output the program commits (the Keccak output; the `.out` and `input.out` files).
*Output SHA-256*: the SHA-256 of that file. M0's reference outputs on the old epochs
(`aztec-rs/corpus/live-baseline/*.out`): epoch-72 `d21521d320baa064b1ef55a060a5977f4c9b1f2634e18dab90c445348aa0fa47`
(output SHA-256 `72bb0693...`), epoch-32 `242d29d994c4e66f42ddb3fb57d95dba0fe8324c9fed6f18c861d8c56aeb8dcf` (output SHA-256
`02e1a29d...`). Older text of this report called the SHA-256 the output; it now says output SHA-256 for it and output for
the 32 bytes. *Old epochs*: the v1 `corpus/epoch-{32,72}-sha256-v1` networks M0-M5 ran on. *v2 epochs*: the regenerated
`corpus/epoch-{32,72}-sha256` of M6b.

## 6.0 M0: baseline and facts

### Baseline at HEAD `db2d59a639` (chonk-epoch only)

The plan's `testdata/epoch` is honk-epoch's fixture (tx base proofs, Poseidon2 transcripts), which the chonk-epoch
program only rejects, so the chonk baseline is on `corpus/epoch-32-sha256` (4 checkpoints of one block, txs per block
18, 19, 0, 2, 39 txs) and `corpus/epoch-72-sha256` (32 checkpoints of one block, 79 txs; the plan's "72 blocks" is 32).
Files kept in `aztec-rs/corpus/live-baseline/` (gitignored): each epoch's input `.bin` and `.out`.

Builder `--timings` (ms; the three totals are the run totals):

| Phase | epoch-72, 3 runs, min | epoch-32, 3 runs, min |
|---|---|---|
| parse fixture, blobs, header, AVM inputs | 78 | 34 |
| start state's witness paths | 11 | 9 |
| transition, recording | 164 | 66 |
| (public simulations / end state checks, nested) | 10 / 93 | 8 / 43 |
| openings (reduce + advice) | 75 | 45 |
| fold the openings | 35 | 24 |
| folded polynomial | 22 | 16 |
| folded IPA proof | 536 | 535 |
| slopes of the SRS MSM | 335 | 365 |
| **total** | **1,271** (1,564 / 1,271 / 2,546) | **1,145** (1,530 / 1,165 / 1,145) |
| native run (`--expected-output`) | 2,032 | 1,231 |

The host is noisy: the third epoch-72 run was twice the second. The plan's table (1,290 ms) is the previous
report's.

ZisK chonk-epoch, thin LTO, `zisk.sh execute --steps-only`, public output equal to the expected output:

| | steps | ELF bytes | input bytes | input SHA-256 | expected output SHA-256 |
|---|---|---|---|---|---|
| epoch-72-sha256 | 268,110,159 | 18,849,416 | 27,231,904 | `babd82b905e25b203fd08a4c40a8ba4b0a270f7da608b30c89e6db7b6e11081b` | `72bb06934d4232979ec0a96be65840093a0b24865149228c5a80b181e2fa3fae` |
| epoch-32-sha256 | 143,998,310 | 18,849,416 | 23,057,512 | `01a06e4ac301e9c78bd3e77f343030a145f3998a9b862dc2d7f47adb5eb7f676` | `02e1a29d660c80d9015a88be4c8ca6a16107ce1fe19e61bca0bf660925d5922e` |

epoch-72's input and output SHA-256 equal the previous plan's report's (its section 6.3), so the tree is unchanged since. Emulation took
33.4 s (epoch-72) and 15.0 s (epoch-32).

Schedules (inputs to `EPOCH_FIXTURE_SCHEDULE`, derived from fixture.json: a block's txs are its transfers plus 2 extras
in the first block with txs, 4 in the next, and 1 in the last block when it has txs and comes two blocks or more after
the Child call): epoch-32 is `16,15,0,1`; epoch-72 is
`4,3,0,2,1,5,0,3,5,2,0,2,3,3,0,3,2,6,0,1,5,2,0,2,3,4,0,2,3,2,0,4`.

### Facts

**1. L1-to-L2 messages: per block in the protocol, per checkpoint in TS.** The tree takes each block's own slice
(`CheckpointSubTreeOrchestrator.startNewBlock` calls `appendL1ToL2MessagesToTree(db, l1ToL2Messages)`; the checkpoint
proving state threads a message sponge across the blocks, and `Block.l1_to_l2_messages` is that slice). The prover node
fetches one list per checkpoint (`prover-node.ts` `collectRegisterData`: `getL1ToL2MessageRange(start leaf count of the
previous block header, end leaf count of the checkpoint's last block)`, checked against the checkpoint's
`inboxRollingHash`) and `CheckpointProver.sliceMessagesPerBlock` cuts it by the blocks' cumulative
`header.state.l1ToL2MessageTree.nextAvailableLeafIndex` (a block's slice is
`[its parent's leaf count, its own)`, at most `MAX_L1_TO_L2_MSGS_PER_BLOCK` = 256). `fixture.json` does the same: a
block's `l1ToL2Messages` are the leaves between the previous block's count and its own. The driver does the same slicing
from what TS has.

**2. Class updates' storage.** The registry's storage is `updated_class_ids: Map<AztecAddress, DelayedPublicMutable<..>>`
at slot `UPDATED_CLASS_IDS_SLOT`. `DelayedPublicMutable` stores `WithHash<DelayedPublicMutableValues<ContractClassId>>`:
the value packs to `M = 2 * 1 + 1 = 3` fields, `[metadata, pre, post]` (metadata: `sdc.pre_inner | sdc.pre_is_some |
sdc.post_inner | sdc.post_is_some | sdc.timestamp_of_change | svc.timestamp_of_change`, 32/8/32/8/32/32 bits from the
top, so its low 32 bits are the timestamp of change), contiguous from the storage slot, and the poseidon2 hash of those
three at `slot + 3`. With `s = contract_update_slot(address)` (`poseidon2(DOM_SEP__PUBLIC_STORAGE_MAP_SLOT,
UPDATED_CLASS_IDS_SLOT, address)`, `aztec_core::hashing`), the public data leaf slots are
`compute_leaf_slot(CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, s + i)`, `i = 0..2` for the preimage and `i = 3` for the
hash (`contract_update_hash_leaf_slot`). A slot never written reads as zero. The C++ AVM reads the preimage from the
merkle DB (`update_check.cpp`: `unconstrained_read(unconstrained_merkle_db, leaf_slot)` for `i = 0..2`, then hashes
them against the hash it read), and its hinting DB records those as public-data leaf hints. The Rust
`HintedContractDb::get_contract_update_preimage` reads the same three values out of the hints' public-data leaves; the
TS contract DB has no such call. So the builder computes the preimage from the trees' public data (or the start state),
not from any contract DB.

**3. cdb answers.** The wire shape (`cdb_ipc_server.ts`): a response `{instance: bytes?}` or `{contractClass: bytes?}`,
the bytes a msgpack map (msgpackr with `useRecords: false`) with string keys and `bin32` fields. Instance:
`salt, deployer, currentContractClassId, originalContractClassId, initializationHash, immutablesHash,
publicKeys{npkMHash, ivpkM{x, y}, ovpkMHash, tpkMHash, mspkMHash, fbpkMHash}`. Class: `id, artifactHash,
privateFunctionsRoot, packedBytecode` (the bytecode decoded from the log). The registered timestamp matters only for
`currentContractClassId`: the archiver's `getContractInstance(address, timestamp)` finds the instance by address,
whatever block deployed it (no filter by timestamp; instances deployed after the timestamp are returned), and sets
`currentContractClassId` from its stored updates at `timestamp`. The builder ignores that field. A class answer
converts to `PublishedContractClass` as `HintedContractDb::get_contract_class` does:
`payload = canonical_bytecode_payload(packedBytecode)`; the AVM's `check_contract_class` then checks it against the
class id, so a class published with a non-canonical payload fails there (the in-epoch overlay holds the payload as
published, from the log). `GetBytecodeCommitment`, `GetDebugFunctionName`, `AddContracts` and the checkpoint calls are
not needed by the builder.

**4. Deployment data in TS.** `AllContractDeploymentData.fromTx(tx)`:
- class logs: `tx.getContractClassLogs()` pairs the kernel's non-empty class log hashes (non-revertible first, then
  revertible) with `tx.contractClassLogFields[i]`, `emittedLength = logHash.length`; for a transaction with public
  calls, `getSplitContractClassLogs(revertible)` cuts the list at the number of non-empty hashes in
  `nonRevertibleAccumulatedData.contractClassLogsHashes`; a private-only transaction's are all non-revertible;
- instance logs: the non-empty private logs of `forPublic.nonRevertibleAccumulatedData` and
  `revertibleAccumulatedData` (public), or `forRollup.end.privateLogs` (private-only, all non-revertible).

`PublicContractsDB.addContractsFromLogs(data)` then parses, in each half, in this order (classes, then instances):
- `ContractClassPublishedEvent.extractContractClassEvents(classLogs)`: logs from address `ContractClassRegistry` whose
  field 0 equals `CONTRACT_CLASS_PUBLISHED_MAGIC_VALUE`; `fromLog`: `[magic, class id, version, artifact hash, private
  functions root]` header (`CONTRACT_CLASS_LOG_HEADER_LENGTH` = 5 fields), payload = fields `5..emittedLength`, bytecode =
  `bufferFromFields(payload)`; the class keeps its `publicBytecodeCommitment` = the payload digest;
- `ContractInstancePublishedEvent.extractContractInstanceEvents(privateLogs)`: logs whose field 0 equals
  `CONTRACT_INSTANCE_PUBLISHED_EVENT_TAG` (`0x1a7e1bad...21a8`); `fromLog` reads, after the tag, `address, version,
  salt, contractClassId, initializationHash, immutablesHash, npkMHash, ivpkM.x, ivpkM.y, ovpkMHash, tpkMHash, mspkMHash,
  fbpkMHash, deployer` (the registry's `serialize_non_standard`); `toContractInstance` requires `version == 2` (else
  it throws) and sets current = original = the event's class id.

Both halves go into the current DB checkpoint, in the Rust AVM's `add_contracts` calls (`tx_execution.rs`: the
non-revertible half right after the non-revertible side effects insert, before the setup calls; the revertible half
inside the checkpoint opened after the setup calls, after the revertible side effects insert and before the app-logic
calls; a revert of that checkpoint drops it).

**5. The Chonk proof in a `Tx`.** The fixture's `chonk_proof` file is `[tx.data.publicInputs().toFields(),
...tx.chonkProof.fields]` as 32-byte big-endian fields, public inputs first; `kernel_public_inputs` is the first
part. `tx.publicFunctionCalldata` is a list of `{hash, values}` (`getCalldataMap()` keys by `hash`); the call requests
in the kernel's public inputs carry the calldata hash, which is how to match them. `tx.contractClassLogFields[i]`
belongs to the i-th non-empty contract class log hash of the kernel, non-revertible half first; `MAX_CONTRACT_CLASS_LOGS_PER_TX`
is 1, so at most one per transaction, matching `Block.contract_class_logs`.

**6. wsdb semantics.** `native-packages/wsdb` (`aztec-wsdb`) and wsdb-ref share `wsdb_schema.jsonc`.
- `GetSiblingPath(treeId, revision, leafIndex)` returns `depth` siblings, **leaf level first**
  (`PersistentMerkleTree::subtree_sibling_path`: `path[0]` is the leaf's sibling), the order the fixture's
  `siblingPath` and `StartTree::add_path` use; works for an empty position (the next free leaf, as the fixture dumps).
  Depths: note hash 42, nullifier 42, public data 40, L1-to-L2 36, archive 30.
- `FindLowLeaf(treeId, revision, key)` (nullifier and public data trees only) returns `{alreadyPresent, index}`:
  `alreadyPresent` means the leaf at `index` has key `key`, else `index` is the predecessor leaf (the largest key below).
  `WitnessSource::low_leaf_index` wants the leaf with the largest key not above `key`, so the index is the same in both
  cases and `alreadyPresent` is not needed. The predecessor always exists: leaf 0 of both trees holds key 0.
- `GetNullifierLeafPreimage` / `GetPublicDataLeafPreimage(revision, leafIndex)` return the indexed leaf
  (`leaf`, `nextIndex`, `nextKey`) and fail for an index past the tree's size (the reference says so); `GetLeafValue`
  (note hash, L1-to-L2, archive) returns null past the size. The empty next-free leaf is therefore not asked from wsdb:
  `WsdbStartState` knows the size from the start block's state reference.
- Concurrency: the server's scheduler (`wsdb_scheduler.hpp`) runs committed reads (`includeUncommitted: false`, as
  independent snapshots) concurrently with everything, writes are exclusive per fork, and the node's own
  `IpcWorldState` and the AVM pool's bb-avm-sim both reach it as clients over the same socket
  (`multi_connection_read.bench.test.ts` models N connections). A second client reading a historical block while the
  node commits is the AVM pool's situation. The node's wsdb is always the IPC build (`IpcWorldState.spawn`), and
  `NativeWorldStateService.getIpcPath()` gives the socket (the node factory passes it to the AVM pool), so the
  e2e setup has the socket; the UDS transport has no client cap (the shared-memory transport has 8 rings, 7 for the
  pool). History retention defaults to `rolling:64` finalized checkpoints; reads at the start block fail once it is
  pruned.

**7. The previous inbox rolling hash.** `ProverNode.gatherPreviousInboxRollingHash(checkpointNumber)`: zero for
checkpoint 1 (or lower), else `l2BlockSource.getCheckpoint({number: n - 1}).checkpoint.header.inboxRollingHash`. The
fixture writes the same (`previousCheckpoint.header.inboxRollingHash`). The previous block header comes from
`l2BlockSource.getBlockData({number: firstBlock - 1}).header`.


## M1: the stepper and layout v13

Commit: `a021c6fd44`. Checks run in the default checkout, release builds, `taskset -c 0-15` for the builder.

### The layout as built (`FORMAT_VERSION` 13, `aztec-rs/crates/aztec-epoch/src/input.rs`)

Frames, in order (words frames are `avm_guest::codec` encodings; bytes frames are bb files):

1. `EpochFrame` (words): `format_version`, `constants`, `hints` (previous archive root, previous inbox rolling hash), `previous_block` (header).
2. The start's witness segment (words): the archive read that binds `previous_block` to the archive.
3. Then `Step` frames (words, `enum Step { Block(BlockFrame), CheckpointEnd(CheckpointEnd), EpochEnd }`):
   - `Step::Block(BlockFrame { global_variables, l1_to_l2_messages, txs: Vec<TxKind> })`, then for each transaction, in order: its route frames (`Route::TX_FRAMES`; chonk: the Chonk proof, then its TripleIPA advice, 256 bytes, both bytes; honk: public inputs, proof, both bytes), its contract class log hint (words, a `Vec<Fr>`, empty = no log), and for a public one its `PublicSimulationInput` (words); then the block's witness segment (words).
   - `Step::CheckpointEnd(CheckpointEnd { blob_commitments, blob_proof })`.
   - `Step::EpochEnd`, then the route's tail: chonk `[folded IPA proof (bytes), slopes (words)]`, honk the same.
4. The tail is whatever follows `EpochEnd`.

The guest streams it (`aztec_epoch::run_frames`, `run_frames_outcome`, in `lib.rs`): it reads a step, for a block it reads and reduces each transaction (`Route::reduce`, per tx, pure) then the witness segment, runs `Epoch::block` with `Replayed` (one segment per block, must be used up exactly), `Epoch::end_checkpoint`, and at `EpochEnd` reads the tail and `Epoch::finish`. Limits are checked as it counts: checkpoints (at the first block of a 33rd), blocks per checkpoint, messages per block. `Input` (`input.rs`) is the host's in-memory structure of the same frames (`Input::to_frames`, `Input::from_frames(frames, R::TX_FRAMES)`); tests edit inputs through it.


### The stepper's API

- `aztec_epoch::Epoch<'r, R: Route>`: `Epoch::start(&route, &EpochFrame, &mut env)`, `epoch.block(&BlockFrame, Vec<TxStep<R>>, &mut env, &advisor)`, `epoch.end_checkpoint(&CheckpointEnd, &advisor)`, `epoch.finish(&tail, &pairing, &advisor) -> Outcome`, `epoch.transition()`. It does the constants checks and `tie::check` in `block()`, the blob opening and the checkpoint header in `end_checkpoint()`, `Route::finish` (chonk: the batched pairing check, then `check_triple_ipa` with the tail) in `finish()`. It holds `Vec<R::Reduced>` and the `state::State`. It is not `Clone` yet (M3).
- `aztec_epoch::TxStep<R> { kernel: Vec<Fr>, reduced: R::Reduced, class_log: Option<Vec<Fr>>, simulation: Option<PublicSimulationInput> }`: what a block takes per transaction. The guest builds it from frames; the builder builds it from what it derived, with `R::Reduced` cached by tx hash (it is `Clone`).
- `Route` (`lib.rs`): `TX_FRAMES`, `read_tx`, `read_tail`, `reduce(&self, tx, kind, advisor) -> (kernel output, Reduced)`, `finish(&self, Vec<Reduced>, &tail, pairing, advisor)`. Chonk: `ChonkTx { proof, advice }`, `ChonkReduced { kind, terms: PairingTerms, opening: AdvisedOpening }`, `TripleIpaTail { proof, slopes }`. Honk: `HonkReduced` (removed by the cleanup with the honk-epoch route).
- `state::State` (`state.rs`): `start`, `block`, `end_checkpoint`, `finish`; `state::Env { witness(), simulate(index, input, trees, batch, advisor) }` is unchanged; `Replayed::begin(segment)` switches segments. `TxIn` gained `class_log`.

### Checks

Output outputs (the 32-byte `--expected-output` file, `cmp` against M0's) and inputs, builder at `taskset -c 0-15`:

| | M0 output | M1 output | input bytes M0 / M1 | M1 input SHA-256 |
|---|---|---|---|---|
| epoch-72-sha256 | `72bb06934d4232979ec0a96be65840093a0b24865149228c5a80b181e2fa3fae` | equal (`cmp`) | 27,231,904 / 27,234,552 | `8bb0d62820564be838eba32ca9db94307fe4ebd9071e8bdef0d720df7d8c60c1` |
| epoch-32-sha256 | `02e1a29d660c80d9015a88be4c8ca6a16107ce1fe19e61bca0bf660925d5922e` | equal (`cmp`) | 23,057,512 / 23,058,528 | `4bc6c6b3a2eccb47afe01334f2f0b3bbded7a308cedcdb503bf2ea41d9248ad3` |

The inputs differ from M0's by design (the layout changed: 377 frames instead of 123 on epoch-72; the extra bytes are frame headers and the per-block step frames). Honk-epoch: `testdata/epoch` through the old loader and the honk builder gives output `9e4ee2dc8f65820206829055fc9b74eadfa46ecee003110cbdea688ca61be824`, the test's pinned one.

ZisK chonk-epoch, thin LTO, `zisk.sh execute --steps-only`, epoch-72-sha256, public output equal to the expected output:

| | steps | ELF bytes |
|---|---|---|
| M0 | 268,110,159 | 18,849,416 |
| M1 | 268,279,421 | 18,887,792 |
| change | +169,262 (**+0.063%**, budget 1%) | +38,376 |

The extra steps are the per-frame costs (the per-tx class log hint frame, the step frames, the per-block witness segments) and the per-tx advice decode. Not measured: epoch-32 steps (PENDING, not named by the plan's checks).

Builder timings after M1 (not the target of M1; min of 3 not repeated): total 1,474 / 1,243 ms for epoch-72 / epoch-32 on single runs, native pre-flight 2,393 / 1,081 ms; compare M0's column only under the host's noise.

Tests (all release):
- `aztec-epoch --features host`: 49 passed (45 before; the state tests drive `State` through a test helper; four new tests in `lib.rs` for the limits, which replace the three `tests/epoch.rs` read-limit tests, since the limits are now checked as blocks arrive: 32 checkpoints OK and the 33rd's first block rejected, 72 blocks per checkpoint and the 73rd rejected, 256 messages OK and 257 rejected, an epoch without checkpoints).
- `aztec-ipa --features host`: 10 passed.
- `aztec-tests --test chonk_epoch`: 14 passed, meaning unchanged: the route's proof checks that used to run first (`verify`) are run apart from the epoch, since the epoch is rejected at its first public transaction's tx hash before `Route::finish`: the test helper reduces every transaction and calls `finish` (`verify` in the test file); `an_avm_input_with_another_tx_hash_is_rejected`, the oracle test run the epoch itself. The advice test now takes one advice per transaction frame, and truncating or doubling one transaction's advice is rejected as `Input`.
- `aztec-tests --test epoch` (honk-epoch): 31 passed, on the new layout, through `Input` edits.
- `aztec-tests --test exports`: 2 passed, 1 failed: `the_l1_contracts_epoch_program_values_are_current` (`l1-contracts/test/fixtures/epoch_program.json` is stale). It failed the same way before M1 (the previous report, section 4); the honk output it reflects is unchanged.
- Builds: the whole workspace (`cargo build --release`, `cargo test --release --no-run --workspace`), the ZisK honk-epoch and chonk-epoch guests, and the SP1 guests (`scripts/sp1.sh build`) build. Clippy on the touched crates: no new warnings in the lines I wrote after the fixes (some warnings in `fixture.rs`'s old tests and `zisk-stark-verifier` are old).

### Deviations from the plan

- `Route::verify` is replaced by `reduce` (per tx) and `finish`, as the plan says; the epoch's checks that used to run on the whole transition up front (constants, ties) run per block. Errors can therefore surface in another order for an input with two faults.
- The chonk route's TripleIPA advice moved into each transaction's frames (plan: yes); `Route::TX_FRAMES` is new, for `Input::from_frames`.
- The three read-limit tests of `tests/epoch.rs` moved into `aztec-epoch`'s own tests (see above).
- `aztec-kzg` and `l1_fixture` needed no change (they read `Loaded.transition` and `Outcome`).


## M2a: inputs, sources, seed, contracts, converter

Commit: `b311e76a89`. New crate
`aztec-rs/crates/aztec-epoch-builder` (host only; `aztec-epoch` with `host`), workspace member.

### Settled: why the guest's fold MSMs don't consume slopes from the tape

Only the SRS-table MSM asks for slopes: `aztec_ipa::srs_msm` (`crates/aztec-ipa/src/lib.rs:381`) picks `SlopeAdder` when
`advisor.gives_slopes()`. The fold's two MSMs (`triple_ipa::fold_advised_reads` -> `aztec_crypto::msm::msm_buckets` ->
`buckets`, `crates/aztec-crypto/src/msm.rs:101,126`) build `Buckets::new(.., advisor)`, which uses the point's default
adder (`<Point as BucketPoint>::Adder` = `GrumpkinAdder`, inverses through `Advisor::inverse_mod`) and never looks at
`gives_slopes`. So in `check_triple_ipa` (`aztec-epoch-chonk/src/lib.rs`) the `SlopeTape` is consumed only by the
`aztec_ipa::verify` of the folded claim, and the tape holds exactly the slopes of that verify
(`prover::folded_claim_slopes`). Consequence for M2b: a `BatchedSlopeRecorder` passed as the advisor to `epoch.finish`
records exactly the same list (the fold's MSMs, arkworks' or the guest's, add nothing to it), so slopes can be recorded
through `finish` with an empty-slopes tail (`check_triple_ipa` then verifies with the advisor itself).

### What was built

- `inputs.rs`: serde types `EpochStart` (constants, protocol contracts, previous block header, hints; no separate start
  block number: `first_block()` is previous + 1), `CalldataEntry`, `TxInput` (kind, Chonk proof bytes, calldata, class
  log), `BlockInput` (node header, messages, txs), `CheckpointInput` (node's `CheckpointHeader`), `Record`
  (`Start`/`Block`/`EndCheckpoint`, boxed). Encoding is `avm_guest::codec` words (no new dependency; no maps in the
  types); `encode`, `decode_all`, `write_records`, `read_records`. A request log is a file of concatenated records.
  `CheckpointHeader` and `LeafPreimage` gained serde derives.
- `seed.rs`: `StartState: WitnessSource` (+ `public_data_value`, the tape-less start-state read), `SeededStart`,
  `Hinting<S>`, `ContractBase` (`instance`, `class`), `SeededContracts`, `HintingContracts<B>`, `Seed {start: StartSeed,
  contracts: ContractSeed}` with file read/write, `public_data_value(trees, start, slot)` (held leaf covering the slot
  in the trees, else the start state; never the witness).
- `contracts.rs`: `EpochContracts` (layered overlay with contract-DB checkpoints; `add_contracts` parses class logs from
  the class registry with the magic value, then instance logs with the tag, version 2 required), `ContractView`
  (the simulation's `ContractDb`: overlay, then base; current class id and update preimage computed from storage at the
  block's timestamp through a `peek`), `update_leaf_slots`.
- `env.rs`: `RecordingEnv` implements `aztec_epoch::state::Env`: witness through `Recording { out, source: start }`,
  `simulate` with `TreesDb` on the trees (as `Replayed::simulate`) and a `Recorder<ContractView>` (made `pub` in
  `avm-guest`); `stream` and `answers` are for the caller to take after each step.
- `convert.rs` + `src/bin/epoch-run-convert.rs`: `convert(dir) -> Converted {records, seed, report}`, `write`
  (`run.bin`, `seed.bin`), `replay(loaded, start, base, report)`.
- Small changes elsewhere: `aztec_epoch::snapshot::covers`, `fixture::{read_json, array, integer, fields, field,
  block_header, header_diff, be_fields, hex_bytes}` made `pub`, `avm_simulator::contracts::protocol_contract_index`
  `pub`, `avm_guest::db_answers::Recorder` `pub`.

### Deviations from the plan

- The seed stores each query's answer (low leaf by key, leaf by index, the longest sibling path asked for each leaf,
  public data values read outside the witness), not "paths with their leaves". The trees ask `leaf` before `siblings`
  at a first touch but not at an empty position, so completing a path with its leaf would need an extra source call that
  the converter's stream source cannot answer, and replay is of the same queries anyway. A seed therefore answers only
  queries the recorded run made.
- `Hinting` skips recording a low leaf that the epoch's own trees answer (a held leaf covers the key, same rule as
  `SnapshotSource`); `SeededStart` applies the same rule first.
- The converter's seed comes from re-running the old loader's `State` transition with `RecordingEnv` over the old
  witness stream (`StreamSource`, which knows no start-state values beyond the stream, so its `public_data_value` is
  zero: no class updates in these fixtures; an update would fail the AVM's preimage check, loudly) and a contract base
  made from the union of all AVM inputs' hints, both under the recorders. It uses `State`, not `Epoch` (no reduce
  needed); M2b's builder drives `Epoch`.
- No steps check at M2a (nothing guest-compiled changed but derives and visibility). ELF check: the thin-LTO chonk-epoch guest built after the changes is 18,887,784 bytes against M1's 18,887,792 (-8 bytes, unexplained; code layout shifts, content otherwise as M1). Steps were not re-run.

### Checks (M2a)

- Conversion of `corpus/epoch-72-sha256` (32 checkpoints, 79 txs) and `corpus/epoch-32-sha256` (4 checkpoints, 39 txs)
  and of `testdata/epoch`: the run over the stream source reproduces, for every block, the old input's witness words
  and, for every public transaction, its contract DB answers word for word (no differences reported), and consumes the
  whole stream. This validates `RecordingEnv`, `ContractView` (in-epoch deployment through the overlay: epoch-72 has a
  class log) and the current-class computation against the old hinted answers. Output in
  `aztec-rs/corpus/live-m2/<name>/{run.bin,seed.bin}` (gitignored): epoch-72 8,247,720 / 45,504 bytes, epoch-32
  4,098,992 / 48,872 bytes. Seed sizes: epoch-72 42 low leaves, 43 leaves, 46 paths, 2 public data values, 3 instances, 3
  classes (the peeks all read zero); epoch-32 51 / 52 / 55 / 2 / 3 / 3. Conversion takes 0.5 s / 0.2 s.
- Unit tests, `aztec-epoch-builder`: 15 passed (record log roundtrip and truncation, event parsing for both events,
  non-event logs ignored, bad instance version, deployment checkpoints, current class at the block's timestamp and
  update preimage, seeds reproduce recorded answers and refuse others, the loaded-leaf rule, conflicting answers
  rejected, negative contract answers kept, converter on `testdata/epoch`: no differences, seeded replay without the
  sources gives the same witness and answers and survives a file, a changed sibling / low leaf index / leaf / missing
  class answer fails the replay).
- `aztec-epoch --features host` 49 passed, `avm-guest` 12 passed, `aztec-tests` compiles.


### Notes (not obvious from the code)

- `ContractView::get_contract_instance` replaces the base's `current_contract_class_id` with the one computed at the
  block's timestamp and peeks the registry's hash slot for every non-protocol instance it returns (also in-epoch ones);
  the peek never goes through the witness tape (`seed::public_data_value`), and with `Hinting` it is recorded in the
  seed's `public_data_values`.
- The old fixture format has no checkpoint-header check on the guest side; `convert` verifies each node checkpoint
  header hashes to the fixture's `headerHash`.
- Wrong contract queries surface as `DbError::MissingHint(query)` with the cause in `RecordingEnv::error`.
- `Hinting` and `SeededStart` must see the same `loaded` rule; `Hinting` does not record a low leaf answered from the
  trees.

## Cleanup (before M2b)

Not a plan milestone: code the user no longer wants maintained was removed, with one rename. Plan and earlier sections
that mention honk-epoch, the standalone AVM program, `testdata/epoch`, the exports or `GuestInput` describe what existed
then; the names and pointers above were updated where M2b needs them.

### Removed

- **Standalone AVM program**: `zisk/program/src/bin/avm.rs`, `sp1/program/src/bin/avm.rs`,
  `input-builders/avm-input-builder`, the `aztec-rs guest-input` and `guest-run` commands and the cli test that ran them,
  `crates/aztec-tests/tests/guest.rs` (generic-guest equivalence on `public_tx_fixtures` and the corpus) with
  `aztec_tests::check_guest_equivalence`. In `avm-guest`: `GuestOutput`, `encode_output`/`decode_output`,
  `summarize_output`/`summarize_batch`/`SUMMARY_BYTES`, `run`, `simulate`, `simulate_with_advisor`,
  `simulate_transaction`/`simulate_transaction_in_batch`/`replay_in_batch`, `GuestError::code`, the `advice` re-export,
  and three tests that exercised them (summary, empty transaction through `run`, left-over answers); the garbage/unknown-version test now goes through `decode_input`. Kept: `PublicSimulationInput` with
  `from_proving_inputs(_in_batch)`, `encode_input`/`decode_input`, `GuestError`, `FORMAT_VERSION`, `codec`, `db_answers`
  (`Recorder`, `record_in_batch`, `Replay`); one new avm-guest test (the encoding round-trips). `GuestError` keeps its name (the epoch's `EpochError::Simulation` wraps it).
  The SP1 program lost its direct `avm-guest`, `aztec-epoch` and `aztec-epoch-honk` dependencies; the ZisK program lost
  `avm-guest` and `aztec-epoch-honk` (both lockfiles shrank; `aztec-rs/Cargo.lock` too).
- **honk-epoch**: both `honk-epoch.rs` guests, `input-builders/honk-epoch-input-builder`, `crates/aztec-epoch-honk` (with its
  `vks/` and fixture loader), `crates/aztec-tests/tests/epoch.rs` (31 tests), `scripts/gen_tx_base_vks.sh` and its
  `--check` line in `aztec-rs/bootstrap.sh`, `scripts/gen_epoch_program_keys.sh` (honk-epoch-only: it wrote the honk-epoch
  program's SP1/ZisK keys on `testdata/epoch` into `l1-contracts/test/fixtures/epoch_program_keys.json`, which is left as is),
  and the honk-epoch branch of `aztec-rs epoch run` (now chonk-epoch only; the `--program` option is gone). Kept:
  `aztec-honk` with its tests, the `honk` guests and `honk-input-builder`, `TxKind`, the `Route` trait (one implementation
  left, `ChonkEpoch`). The old loader (`aztec_epoch::fixture`) had nothing honk-specific (tx base proofs and VKs lived in
  `aztec-epoch-honk`); only its docs were trimmed.
- **Exports**: `aztec-rs epoch l1-fixture` and `blob-vectors`, `crates/aztec-tests/tests/exports.rs`,
  `aztec_epoch::l1_fixture`, `aztec_kzg::vectors`, and the two exported-file lines of `aztec-rs/.rebuild_patterns`. The
  exported files in `l1-contracts/` and `labs/` are untouched (the `l1-contracts` epoch_program.json test fixture stays
  stale, as before).
- **testdata/epoch**: `crates/aztec-tests/tests/chonk_epoch.rs` (14 tests: negative epoch, proof rejection, advice, host
  fold parity), the old loader's two tests (`paths_that_stop_early_...`, `paths_that_disagree_...`) with the now-unused
  `StartTree::add_path_in_full` and `same_contents` test helpers in `snapshot.rs`, and the cli test on the guest. The
  directory is deleted. Files it held that remaining tests still need were moved, not kept under that name:
  - `testdata/avm/txs/{1,4,6,7,9}/avm_inputs{,.cpp_result}.bin` (the five public transactions' AVM inputs with the C++ results,
    1.1 MB): read through `aztec_tests::public_tx_fixtures()` by the simulator tests that stay (`simulate`, `decode`, `wire`,
    `hashing`, `instances`) and by the `avm_simulate` cli tests. Without them these would have no committed input; they test
    the simulator the epoch runs for its public transactions. (Judgement call: move them back out if you do not want them.)
  - `testdata/ipa/txs/{0..9}/proof` (the ten tx base proofs, 120 KB): `tests/ipa.rs` (the IPA verifier, whose program stays)
    batches and folds claims of at least 3 proofs; `testdata/honk` has two.
  - The `chonk_proof`, `public_inputs`, `fixture.json`, `blobs.json`, `manifest.tsv` and `vks/` of the fixture are gone.
  - `crates/aztec-epoch-builder/src/convert.rs` tests now read `corpus/epoch-32-sha256` (4 blocks, 20 public txs) and print a
    note and return when it is absent.
- READMEs updated: `aztec-rs/README.md`, `sp1/README.md`, `zisk/README.md` (AVM guest sections removed; the Proving
  numbers there are marked as measured on the removed AVM guest), comments in `input_builder.sh`, `zisk_runpod_prepare.sh`,
  `sp1_runpod_prepare.sh`, the `aztec-epoch` and `aztec-epoch-chonk` crate docs.

### The rename

`avm_guest::GuestInput` is `PublicSimulationInput` everywhere (crates, docs, READMEs, this report). Wire encoding and
`FORMAT_VERSION` (6) unchanged; `encode_input`, `decode_input` and `GuestError` keep their names. M2's builder type stays
`TxInput`.

### Checks (release)

- `cargo build --release`, `cargo test --release --no-run --workspace`: build; no new warnings (the `zisk-stark-verifier`
  ones are old).
- `aztec-epoch --features host` 47 passed (49 before, minus the two loader tests); `aztec-ipa --features host` 10;
  `aztec-honk` 9; `aztec-epoch-builder` 15 (the converter tests ran on `corpus/epoch-32-sha256`, not skipped); `avm-guest` 10
  (12 before, 3 removed, 1 added); `aztec-kzg` 8; `aztec-cli` 1 + 3. `aztec-tests`, all files: chonk 9, corpus 1 (skips
  without `AVM_SIM_CORPUS_DIR`), decode 1, hashing 2, honk 6, instances 6, ipa 7, messages 5, simulate 1, trees 2,
  triple_ipa 5, tx_effects 3, wire 4: all pass.
- ZisK chonk-epoch, thin LTO, `zisk.sh execute --steps-only` on `corpus/live-m1/epoch-72-sha256.bin`: **268,284,353 steps**,
  public output equal to the expected output. M1 measured 268,279,421: **+4,932 (+0.0018%)**, under the 0.01% bar. ELF
  **18,887,664 bytes** (M1 18,887,792, M2a 18,887,784). The guest's code did not change; the difference is most likely M2a's
  (steps were not measured then: derives, visibility) plus thin-LTO partition layout from the changed dependency graph. Not
  chased (no rebuilds of old commits).
- `scripts/sp1.sh build` (SP1 programs: chonk, honk, ipa): builds. The stale `avm-default.elf` and `honk-epoch-default.elf` in
  `sp1/program/target/` are ignored build outputs.


## M2b: the builder, host checks, driver

Commit: `7357552ce6`. Release builds; timings `taskset -c 0-15`,
min of 3 unless noted.

### What was built

- `aztec-epoch` (guest crate, host-only additions): `Epoch` is `Clone` (hand-written, no `R: Clone` bound; `lib.rs:229`),
  with `Epoch::checkpoint_headers()` (`lib.rs:281`) and `Epoch::open_checkpoint_data()` (`lib.rs:287`, over
  `State::open_checkpoint_data`, `state.rs:295`: the open checkpoint's `CheckpointData` from a clone of its `DataChain`,
  leaving it open). `State`, `DataChain`, `Counts` derive `Clone`; so do `avm_simulator::BatchCache`/`BatchBytecodes`/
  `DerivedInstances`, `aztec_core::hashing::HashMemo` and `aztec_crypto::sha256::Sha256` (with the SP1/ZisK states
  behind it; the SP1 guests were not rebuilt after the derive).
- `aztec-epoch-chonk/src/host.rs` (feature `host`, never compiled by a guest): `ChonkEpoch::prepare(kind, proof) ->
  PreparedTx { kernel, reduced: ChonkReduced, advice }` (one `reduce_deferred`, advice by arkworks, kernel as
  `tx_base_output`); `HostChonkEpoch { route: ChonkEpoch }`, a `Route` delegating to `ChonkEpoch` except `finish`, whose
  tail is a `FoldSink` it fills: pairing check as `ChonkEpoch::finish` does (a copy of its 5 lines), then
  `aztec_ipa::prover::fold_advised` (arkworks MSMs inside the same `fold_advised_reads`, same identity check),
  `folded_polynomial`, `prove`, and `aztec_ipa::verify(&folded.claim, &proof, advisor)` with the advisor `finish` is given,
  so a `BatchedSlopeRecorder` passed as that advisor records exactly the tape's slopes (the M2a finding). `Fold { proof,
  timings }`. `ChonkEpoch`/`check_triple_ipa` are untouched, so the guest does not compile any of it.
- `aztec-epoch-builder/src/builder.rs`: `EpochBuilder<'r>` (borrows the `HostChonkEpoch`; `Epoch` borrows its route, so
  the builder cannot own it): `start(route, EpochStart, Sources { start: Box<dyn StartState>, base: Box<dyn
  ContractBase> }, Options)`, `add_tx`, `add_txs` (parallel), `add_block(BlockInput) -> BlockReport`,
  `end_checkpoint(CheckpointInput) -> CheckpointReport`, `finish(&self, out) -> FinishReport`, `apply(Record)`,
  `checkpoint_headers()`, `blocks()`, `cached_proofs()`. `Options { frames, preflight, blob_opener }`. `BuildError`
  names its block (`Block`, `BlockHeader`), checkpoint (`Checkpoint`, `CheckpointHeader`), or the finish; a failed
  request sets `failed` and later requests return `BuildError::Failed(first)` (M3's rollback is where that is cleared).
  - `add_block`: proofs not in the cache are prepared in parallel (`aztec_ipa::prover::parallel_map`), cache key = SHA-256
    of the proof bytes plus the kind's VK index (a proof with the same public inputs but other bytes is never served
    another's reduction); each kernel gets its `TxStep`; a public transaction's `Tx` comes from `derive::public_tx`
    (below); the simulation input is `PublicSimulationInput { config { prover_id, no fee skip, no public inputs }, the
    block's global variables, the epoch's protocol contracts, full `Tx`, no answers }`; `epoch.block(..)` runs with a
    `RecordingEnv`; then the computed header is compared with the node's (`header_diff` names the fields), each
    simulation's frame copy (deployment data cleared) is encoded with the env's recorded contract answers, and only then
    are the block's frames appended: `Step::Block`, per tx (proof, advice, class log words, simulation words if public),
    the block's witness words. A header that differs appends nothing and fails the builder.
  - `end_checkpoint`: `epoch.open_checkpoint_data()`, then `aztec_kzg::open(&data.fields, &data)` (or `options.blob_opener`)
    for commitments and `Q`, `epoch.end_checkpoint`, then the computed `blobs_hash` against the node's header's, then
    the whole header (`checkpoint_header_diff`), then appends `Step::CheckpointEnd`.
  - `finish(&self)`: clones the epoch; `epoch.finish(&FoldSink, &ArkworksPairing, &BatchedSlopeRecorder)`; the
    recorder's slopes and `Fold.proof` are the tail; `aztec_kzg::verify(D, E)`; `fs::copy` of the frame file to `out`, then
    the `Step::EpochEnd` frame and the tail appended; with `options.preflight` the written file is read back
    (`file::FileFrames`) and run through `aztec_epoch::run_frames` with the guest's own `ChonkEpoch`, comparing outputs.
  - The frame file is the ZisK input layout (`frame_bytes`: length u64 LE, bytes, zero padding to 8), appended with one
    write per frame, so the file is the input of the epoch up to the last step; `finish` never touches it.
- `derive.rs`: `public_tx(&Kernel, &GasFees, &TxInput) -> Tx` (tx hash as `0x` + 64 hex digits; gas settings, effective gas
  fees by `tie::effective_gas_fees`, fee payer, gas used by private, per half the leading non-zero note hashes and
  nullifiers and the kernel's L2-to-L1 messages, the enqueued calls up to the first default request with calldata
  matched by hash, the teardown, per half the private logs as `PrivateLog { fields up to the length, emitted_length }`,
  and the contract class log (address and length from the kernel, fields from `TxInput.contract_class_log`) in the half
  the kernel has it in, non-revertible first, as the effect takes it).
- `file.rs`: `FileFrames` reads an input file back as typed frames on demand (`reader()` implements `Frames`), with
  `set_word` for tests.
- `chonk-epoch-input-builder` (`input-builders/`): `--run run.bin --seed seed.bin -o out [--timings] [--preflight]
  [--prefetch] [--expected-output f]`. `--expected-output` writes the output and implies the pre-flight (the output is
  then the program's own run on the written file). `--prefetch` reduces every proof ahead in parallel (`add_txs`). The old
  `--chonk-epoch <fixture dir>` path is gone from the binary (the CLI's `epoch run` and `aztec_epoch_chonk::fixture` keep
  the old loader); `scripts/input_builder.sh` and `zisk_runpod_prepare.sh` comments now name `--run/--seed`.

### Checks

Both converted fixtures (`corpus/live-m2/<name>/{run.bin,seed.bin}`) through the builder (outputs in
`aztec-rs/corpus/live-m2b/`, gitignored):

| | output (output file SHA-256 = M0's) | input bytes | input SHA-256 | = M1's input |
|---|---|---|---|---|
| epoch-72-sha256 | `72bb06934d4232979ec0a96be65840093a0b24865149228c5a80b181e2fa3fae` (output bytes `d21521d3...fa47`) | 27,234,552 | `8bb0d62820564be838eba32ca9db94307fe4ebd9071e8bdef0d720df7d8c60c1` | byte-identical (`cmp`) |
| epoch-32-sha256 | `02e1a29d660c80d9015a88be4c8ca6a16107ce1fe19e61bca0bf660925d5922e` (output bytes `242d29d9...8dcf`) | 23,058,528 | `4bc6c6b3a2eccb47afe01334f2f0b3bbded7a308cedcdb503bf2ea41d9248ad3` | byte-identical (`cmp`) |

The pre-flight (`run_frames` on the written file, with `InPlace` and arkworks' pairing) accepted both and had the builder's
output. Byte identity holds although the builder derives every kernel and AVM `Tx` itself, so `derive::public_tx` matches
the fixture's `Tx` fields exactly as encoded (note hashes, nullifiers, messages, calls, gas). `tests/builder.rs` re-checks it
against the old loader's frames on each run.

ZisK, chonk-epoch, thin LTO, `zisk.sh execute --steps-only`, builder's epoch-72 input, public output equal to the expected
output: **268,284,353 steps** (the cleanup's number; the input is byte-identical to M1's, so equal as expected), emulation
34.0 s. ELF **18,887,672 bytes** against the cleanup's 18,887,664: `readelf -S` shows every section the same size but
`.strtab` (+8 bytes of symbol names); `.text` and data are unchanged and the steps are equal, so the code is the same.
(`cmp` differs in 45,829 bytes across the file: symbol hashes in names.)

Tests (release): `aztec-epoch-builder` unit 15 and `tests/builder.rs` 9 (all pass, ~14-20 s, they skip with a note when
`corpus/epoch-{32,72}-sha256` is absent):
- `epoch_32_...`/`epoch_72_is_the_previous_loaders_input`: builder with pre-flight, output pinned, written file equal to
  the old loader's frames laid out as a ZisK input; epoch-72 contains the class deployment.
- finishing does not consume (prefix finish after checkpoint 0 passes the pre-flight, a second finish gives the same
  bytes, requests go on and the full epoch gives the pinned output, which differs from the prefix's); `add_tx` ahead gives
  `reduced == 0`; the frame file grows with every request.
- changed seed answers (a sibling, a low leaf index, a leaf) are rejected at block 32 by the stepper
  (`Tree(WitnessMismatch(NullifierTree))`, `Tree(WitnessMissing(NullifierTree))`, `Tree(WitnessMismatch(..))`), i.e. by
  the same code the guest runs; and a changed word of the written input's start witness is rejected by `run_frames`.
  (The seed holds the answers the witness records, so a wrong answer cannot reach a finished input: the builder's own run
  of the guest's checks fails first.)
- a wrong `Q` (`Q := commitment[0]` through `blob_opener`) ends its checkpoint (the header's `blobs_hash` is right) and
  `finish` fails: "the blobs' KZG opening does not verify".
- a differing node block header (second block, `total_fees`) is reported at block 33 naming `total fees`; a differing
  checkpoint header (checkpoint 1) is reported naming `coinbase`, and for `blobs_hash` naming that the commitments hash
  to another value, each at its checkpoint index; a failed `add_block` (a corrupted proof) makes later requests return
  `Failed`.
- `aztec-epoch --features host` 47, `aztec-crypto` 72, `avm-simulator` 60, `aztec-core` 14, `aztec-ipa` 7, `avm-guest` 10,
  `aztec-cli` 4, all `aztec-tests` files pass; `cargo test --release --no-run --workspace` builds; clippy on the three
  touched host crates has no warnings.

### Timings

`chonk-epoch-input-builder --timings` (ms, min of 3 per row, `taskset -c 0-15`; the host was noisy, min and max differ by up to
30% in the proving rows). M0's rows are the old builder's (they did not include what the pre-flight did: the pairing
check and the blob hints came from the fixture):

| Phase | M0 epoch-72 | M2b epoch-72 | M2b `--prefetch` | M0 epoch-32 | M2b epoch-32 |
|---|---|---|---|---|---|
| read requests + seed / parse fixture, blobs, header, AVM inputs | 78 | 26 | 22 | 34 | 12 |
| start's witness / witness paths | 11 | 1 | 1 | 9 | 1 |
| derive kernels' views and simulation inputs | (in parse) | 50 | 50 | | 27 |
| transition, recording (blocks: stepper + header checks + frames) | 164 | 154 | 152 | 66 | 46 |
| reduce + advice (blocks, per block / prefetch, all proofs in parallel) | 75 | 382 | 160 + 59 | 45 | 98 / 97 + 24 |
| blob commitments and `Q` (checkpoints) | not in M0 | 5,802 | 5,509 | not in M0 | 3,092 |
| pairing points of the proofs (finish) | not in M0 builder | 1,390 | 1,289 | | 724 |
| fold the openings | 35 | 46 | 43 | 24 | 26 |
| folded polynomial | 22 | 31 | 28 | 16 | 19 |
| folded IPA proof | 536 | 622 | 634 | 535 | 665 |
| slopes (check of the folded proof under the recorder) | 335 | 396 | 397 | 365 | 387 |
| rest of the stepper's finish, copy, KZG check, writing the input | | 80 + 1 + 2 + 41 | | | 15 + 0 + 2 + 43 |
| **total** | **1,271** | **9,290** | **8,791** | **1,145** | **5,366** (prefetch 5,175) |
| pre-flight (the program's native run, `--preflight`) | 2,032 | ~2,500 | | 1,231 | ~1,200 |

What the rows say:
- The proving rows (fold, polynomial, proof, slopes) are M0's within the host's noise. The transition is M0's.
- Two costs are new because the builder now does what the fixture and the pre-flight did: the checkpoints' blob
  openings (`aztec_kzg::open`: commitments of the checkpoint's blob data and the proof at the program's `z`, c-kzg without
  precompute: ~75 ms per checkpoint, 31 x 75 = 2.3 s, plus the first call's one-off 2.9 s load of the trusted setup) and the
  route's pairing check in `finish` (`aztec_chonk::pairing_points`, the guest's bucket MSM with in-place inverses,
  1.3-1.4 s for 79 proofs; the check itself 2.6 ms). M0's pre-flight paid the second, and the fixture came with the first.
- Per-block reduce is 382 ms against 75 ms for all proofs at once: the blocks have 0-6 transactions, so a block does not
  fill 16 cores. With `add_txs` ahead (what a service does as transactions arrive) the block's reduce is the 59 ms of
  hashing the proofs for the cache key; the 160 ms prefetch is off the critical path.
- Peak RSS of the epoch-72 run: 137 MB (171 MB with `--preflight`); the cache holds one `PreparedTx` per distinct proof.

Open items (followed up in M7.10 and "What is left"): (a) a host MSM for `pairing_points` (arkworks, like the fold's) would take ~1.3 s to ~0.1 s,
but it needs a closure parameter in `aztec_chonk::pairing_points`, which is guest code (the ELF must be re-checked);
(b) the blob opening: the checkpoint's commitments are known to the node, so only `Q` (one `compute_kzg_proof` per blob)
needs computing, and a service can overlap it with the next checkpoint's blocks and load the setup at startup;
(c) the cache key hashes each proof once per block that holds it; keying by the node's tx hash would skip that, but is
not safe against a proof with other bytes.

### Deviations from the plan

- `EpochBuilder::start` takes the `HostChonkEpoch` route as an argument and the builder borrows it (`Epoch<'r, R>` borrows
  its route), so the builder is `EpochBuilder<'r>`.
- `finish` writes the input file itself (`finish(&self, out)`) from the appended frame file, as the plan says; it copies
  the file (27 MB, 40 ms) because the frame file keeps growing; `Options.frames` names the frame file, which the driver
  deletes.
- The route wrapper puts the fold's proof in a `FoldSink` (the route's tail on the host), not in `finish`'s return value,
  because `Route::finish` returns nothing.
- Cache key is SHA-256 of the proof bytes (+ kind), not the kernel's tx hash, as the M2a pointer says.
- The "changed seed" negative test is a rejection by the stepper while building (the guest's own checks, which the builder
  runs), plus a `run_frames` rejection of a tampered witness word in the finished file; a changed seed answer cannot reach a
  finished input.
- `--expected-output` implies the pre-flight in the driver, so the file is written only if the program accepted the input.


## M3: snapshots, rollback, prefixes, memory

Commit: `8820573c38`. Release builds. No guest
code changed (`aztec-epoch` is untouched in M3), so the ELF and the steps are M2b's.

### What was built (`aztec-rs/crates/aztec-epoch-builder/src/builder.rs`)

- A request log: `Logged::{Block(Arc<BlockInput>), EndCheckpoint(Arc<CheckpointInput>, Arc<CheckpointEnd>)}`, pushed after each
  successful `add_block`/`end_checkpoint`. A replay runs the same `block_request`/`end_checkpoint_request` as the first run;
  the checkpoint's blob hints (`CheckpointEnd`, commitments and `Q`) are logged with the end and not made again on a replay
  (the 75 ms `aztec_kzg::open` per checkpoint was 90% of a replay; `finish` still checks `(D, E)`).
- `Snapshot { log_len, blocks, frame_len, epoch: Epoch (Clone), contracts: EpochContracts }`. One is taken after each
  successful `end_checkpoint` (the start of the next checkpoint); the newest `Options.snapshots` are kept
  (`DEFAULT_SNAPSHOTS` = 4; `usize::MAX` keeps all; 0 keeps none). The epoch's start is a separate `origin` snapshot, always
  kept and not counted in K. Not in a snapshot (stay valid): `sources`, the `prepared` cache, `protocol_contracts`, `prover_id`.
  `CheckpointReport.snapshot` is the time to take it.
- `FrameFile.len` (a byte counter) and `FrameFile::truncate` (`set_len` + seek).
- `EpochBuilder::rollback(to_block) -> Result<RollbackReport, BuildError>`:
  - `to_block` below the epoch's first block (`EpochStart::first_block()`, i.e. the block the start state is the post-state of
    would go) is `BuildError::MustRestart`; a block the builder does not hold is `BuildError::Rollback`; nothing changes in
    either case. Rolling back to the last block of a healthy builder is a no-op.
  - Keeps the log up to `to_block`'s `Block` record, plus the `EndCheckpoint` right after it if there is one: a checkpoint that
    `to_block` is the last block of stays ended (the L1 reorg case: roll back to checkpoint k's last block, feed k+1 again).
    To keep a checkpoint open instead, roll back to the block before.
  - Drops later snapshots, restores the newest one with `log_len <= kept`, else the origin; truncates the frame file to its
    `frame_len`, clears `failed`, replays `log[snapshot.log_len..kept]` (taking snapshots again as it passes checkpoint ends).
    A replay error fails the builder (`BuildError` returned, poisoned again).
  - `RollbackReport { kept_blocks, restored_blocks, from_start, replayed_blocks, replayed_checkpoints, restore, replay }`.
- `EpochBuilder::snapshot_blocks()` (blocks at each retained snapshot, for tests).
- `finish` is unchanged: it already writes the prefix input at a checkpoint boundary without consuming the builder.
- `chonk-epoch-input-builder`: `--snapshots N` (default 4), and the checkpoint line prints the snapshot time.
- `aztec-epoch-builder/Cargo.toml`: `[lints.rust] unsafe_code = "deny"` instead of the workspace's `forbid` (as `aztec-ipa` does), so
  that `tests/memory.rs` alone can install a counting global allocator. Nothing else in the crate uses unsafe.

### Checks (release)

`tests/builder.rs` (all need the local corpus; they skip with a note when it is absent), added to M2b's:
- `a_prefix_finish_equals_the_input_of_a_builder_fed_only_those_checkpoints`: epoch-32; a continuous builder finished after
  checkpoint 1, 2, 3 (1..=3 checkpoints) is byte-equal to a fresh builder fed only those checkpoints, for each.
- `rolling_back_and_feeding_again_gives_the_input_of_a_builder_fed_only_what_is_kept`: epoch-32, K=2. A straight builder's
  prefix inputs after each of the 4 checkpoints are the references (the last also equals the previous loader's input). The K=2
  builder's input equals the straight one. Rollback to checkpoint 1 is deeper than the retained snapshots (blocks 3 and 4):
  `from_start`, 2 blocks and 2 ends replayed, snapshots 1 and 2 re-made, input equals the straight 2-checkpoint prefix; feeding
  checkpoints 2, 3 again gives the whole input byte-identically. Rollback to checkpoint 2 restores the snapshot (3 blocks, no
  replay), input equals the 3-checkpoint prefix, re-feeding checkpoint 3 gives the whole input again. A rollback to the last
  block is a no-op; to a block not held and before the epoch are errors (`Rollback`, `MustRestart`) leaving the input intact;
  rollback to checkpoint 0 is from the start and equals the 1-checkpoint prefix.
- `a_rollback_clears_a_failure_and_replays_the_open_checkpoint`: epoch-32; block 3 ok, its end with a wrong coinbase fails
  (`CheckpointHeader`), `add_tx` and `finish` return `Failed`; `rollback(block 3)` restores the snapshot after checkpoint 2 (3
  blocks) and replays 1 block with the checkpoint still open; the right end then gives the previous loader's input.
- `a_rollback_across_a_class_deployment_restores_the_contract_overlay`: epoch-72, K=4, all 32 checkpoints fed (input equals the
  previous loader's). Rollback to a checkpoint after the class deployment, older than the retained snapshots: from the start,
  `target + 1` checkpoints replayed; its input equals a fresh builder's prefix. Rollback two checkpoints back from there
  restores the retained snapshot (the overlay in it), no replay; feeding the rest gives the whole input byte-identically.
- Mutation check (red): with the frame file's truncate removed, `a_rollback_clears_a_failure...` fails at the final input
  comparison; the code was restored (byte-equal to the file before the mutation).

Whole crate: unit 15, `tests/builder.rs` 13, all pass (63 s wall for the crate under `cargo test --release`, the tests run in parallel
on a shared host; ~15-30 s each alone). The ignored measurements: `tests/memory.rs` (below). `clippy --all-targets` has no warnings.
The driver on `corpus/live-m2/epoch-72-sha256` with `--snapshots 0`, `4`, `1000000` writes `8bb0d628...` (M1's input, `cmp`-equal to
`corpus/live-m2b/epoch-72-sha256.bin`) in each case. The seeded fixtures have no alternative blocks, so after a rollback the only
possible continuations are re-feeding the same blocks or stopping and finishing a prefix; both are what the tests do (no synthetic
forks were built). There is no multi-block checkpoint in the fixtures (every checkpoint has one block), so a rollback to the middle of
a checkpoint (open checkpoint after a snapshot restore, end dropped) is exercised only through the poisoned-builder test (snapshot
restore + replay of one block into an open checkpoint), not through `to_block` itself.

### Memory (`tests/memory.rs`, `--ignored --nocapture`; a counting global allocator)

epoch-72 converted: 79 txs, 32 checkpoints, 1 block each. Per structure:

| Structure | per tx | epoch-72 total | note |
|---|---|---|---|
| request log (`BlockInput`s, proofs) | 104.5 KB | 8.3 MB | kept per request for replays |
| proof cache (`PreparedTx` in the builder) | 139.4 KB | 11.0 MB | kernel Vec<Fr> 64.8 KB (live length), reduced (terms + opening) 29.4 KB, advice 0.3 KB; the rest is Vec slack |
| epoch (`Epoch`: trees, `reduced` Vec, headers, ...) | ~37.5 KB | 3.0 MB at the end | linear fit on the snapshot sizes (0.3 MB at 6 txs, 1.0 at 21, 2.0 at 50, 3.0 at 79); `reduced` is 29.4 KB of it |
| contract overlay | | small (not separable from the epoch row; one class deployment in epoch-72) | |
| a snapshot | the epoch's | 0.3 MB (cp 0) ... 3.0 MB (cp 31) | clone 0.1-0.3 ms early, 1.5-2.6 ms at 79 txs (0.7 ms/MB) |
| frame file | 0 | on disk (27.2 MB) | |
| seeded sources | | 0.1 MB | in live mode these are wsdb/cdb caches (M4) |

Check of the accounting: K=0 growth over the run 22.5 MB = log 8.3 + cache 11.0 + the rest 3.3 (epoch + overlay, matching the last
snapshot's 3.0 MB). K=all adds 56 MB at the end (the sum of the 32 snapshots), K=4 adds ~9 MB.

Peaks, epoch-72 (peak RSS of the driver, 3 runs, `taskset -c 0-15`, `/usr/bin/time`): K=0 148-152 MB, K=4 158-163 MB, K=all 199-211 MB
(heap peaks by the allocator: the steady state plus the finish's transient; RSS and heap agree to a few %).

`finish`'s transient (allocator peak over what the builder holds, after a warm-up that loads the statics):
57 MB at 13-31 txs, 74 MB at 39, 69 at 50, 86 at 58, 93 at 67, 96 at 74, 103 at 79. It is the epoch clone (3 MB) plus the route's finish. The
route's finish alone, on copies of epoch-72's reduced proofs (`the_route_finish_peak_at_thousands_of_transactions`): +107-111 MB at 79,
206 at 316, 207 at 790, 253 at 1,580, **274 MB at 3,000** (the slopes tape is 2.36M words at every size; the fold's MSMs are the
fixed-size part). Its time is linear in proofs: 3.2 s at 79 (this includes the host's pairing MSM), 6.3 s at 316, 13.6 s at 790,
22.5 s at 1,580, **44.8 s at 3,000** (the `pairing_points` MSM is the term: M7.9).

### Projection at 3,000 transactions

Assumptions: linear per-tx coefficients above; 32 checkpoints with equal txs (94 each); the peak is the finish at the end of the epoch
(steady state plus the finish's transient: the epoch clone and the route's 274 MB); sources not included (M4); allocator
slack not included (RSS tracked the heap within a few % here).

| | log | cache | epoch | snapshots | finish transient | **total** |
|---|---|---|---|---|---|---|
| K=4 | 314 MB | 418 MB | 113 MB | 429 MB (4 x 0.95-1.0 of an epoch) | 386 MB | **~1.66 GB** |
| K=all (32) | 314 | 418 | 113 | 1,856 MB (16.5 epochs) | 386 | **~3.09 GB** |

K=4 is far below 4 GB (about 1.7-1.8 GB with 10% allocator slack); K=all is 3.1-3.4 GB. The levers if a smaller number is needed:
the snapshots' `reduced` Vec (29.4 KB/tx of the 37.5 KB) could be shared between snapshots and the epoch (an `Arc`'d append-only
list in `aztec-epoch`, a guest-crate change), and the cache's entries are not needed after their block unless a replay wants them
(reducing them again costs 75 ms for all 79 proofs at 16 cores, M0's number). Neither is done.

Rollback times (epoch-72, K=4, all 32 checkpoints fed): to a retained snapshot 2-6 ms (the clone back, no replay); from the start
after 24 kept blocks (24 blocks + 24 ends replayed, hints reused) 253 ms, after 8 kept 92 ms; a replay costs the stepper's transition
(~5 ms per block here), not the blob openings or the proofs' reduction.

### Deviations

- `rollback` returns `RollbackReport` instead of `()`, for the tests and the service.
- `to_block` equal to the epoch's first block is allowed (it keeps that block); only a number below it is `MustRestart` ("at or before the
  start block" read as the block the start state belongs to, the previous block).
- The epoch's start snapshot is separate from the K retained snapshots.
- `CheckpointEnd` is logged with the end and reused by replays (not in the plan; replay time 2.7 s -> 0.25 s for 24 blocks).
- The two memory measurements are `#[ignore]`d tests (51 s and ~100 s), not run by default.
- `aztec-epoch-builder`'s lint table (unsafe denied, not forbidden), for the allocator in the memory test.


## M4: the real sources (wsdb and cdb clients)

New host-only crate `aztec-rs/crates/aztec-epoch-sources` (workspace member and default member; depends on
`aztec-epoch-builder`, `ipc-runtime` and the generated clients; no guest depends on it). `Cargo.lock` gained
`ipc-runtime`, `rmp`, `rmp-serde`, `rmpv` (dev), `thiserror` 1.x; all were in the local registry cache.

### What was built

- `build.rs` runs `node --experimental-strip-types --no-warnings ipc-codegen/src/generate.ts --lang rust --client --uds`
  on `wsdb_schema.jsonc` and `cdb_schema.json` into `crates/aztec-epoch-sources/generated/{wsdb,cdb}/` (gitignored via
  `aztec-rs/.gitignore`), plus a `mod.rs` per directory it writes itself. A missing node is a panic that says so; a
  generator failure names the schema. It is not in `bootstrap.sh` because build.rs works with `cargo build/test/clippy` as
  they are (no extra step to forget, and the bootstrap's `--locked` build covers it). `.rebuild_patterns` gained the two
  schemas, `ipc-codegen/{src,templates}` and `ipc-runtime/{cpp,rust}` so the cache key follows them.
- `lib.rs`: the generated modules are `#[path]`-included with `#[rustfmt::skip]` and `#[allow(warnings, clippy::all)]`
  (the generated code is edition-2021 style; `cargo fmt --check` and `-Dwarnings` pass). `wsdb_wire` and `cdb_wire`
  re-export each client (`WsdbApi`, `CdbApi`), its wire types, `Backend`, `IpcError`. The root re-exports
  `WsdbStartState`, `WsdbError`, `CdbContractBase`.
- `wsdb.rs`, `WsdbStartState<B: Backend>`: `StartState` over wsdb at `WorldStateRevision {forkId 0, blockNumber
  start_block, includeUncommitted false}`. `connect(socket path, start_block)` (IPC) or `new(backend, start_block)`.
  `new` asks `GetTreeInfo` for the five trees (root, size, depth), so `root(tree)`, `size(tree)` give the start block's
  state reference (callers should compare with the previous header). `FindLowLeaf` index (the same index whether or not
  the key is present), leaves through the per-tree call (`GetNullifierLeafPreimage`, `GetPublicDataLeafPreimage`,
  `GetLeafValue`), a position at or past the tree's size answered with the empty leaf without asking, `GetSiblingPath`
  full path cached and any prefix served. Every answer cached for the source's life in `BTreeMap`s (low leaves by key,
  leaves, paths). A loaded leaf that covers the key answers a low-leaf query first, as `SeededStart` does. A failed
  call gives the trees `TreeError::WitnessMissing(tree)` and keeps the reason for `take_error()` (`TreeError` has no
  message). `calls()` counts calls to the database (replays must not raise it). `public_data_value` is the trait's
  default (low leaf, then leaf), so it is cached by the same maps.
- `cdb.rs`, `CdbContractBase<B: Backend>`: `ContractBase` over `GetContractInstance` / `GetContractClass` under a
  `fork_id` given at construction (`connect(path, fork_id)` or `new(backend, fork_id)`). It never sends `AddContracts` or a
  checkpoint call. Both answers cached for life, absences included. `decode_instance` (msgpack map, string keys, any
  byte-string encoding, 32-byte canonical fields; the answer's `currentContractClassId` is ignored and the instance's
  current class id is set to the original one) and `decode_class` (checks the answer's id, payload =
  `canonical_bytecode_payload(packedBytecode)`) are public. `missing_instances()` / `missing_classes()` list what was asked
  and not found, for the "name the address" error of caveat 4. A failed call is an error naming the query and is not
  cached. The five caveats are in the type's rustdoc.

The cdb caveats (as in the rustdoc): (1) latency: every miss is a round trip into the node's JS event loop; (2) the fork key
must not collide with wsdb fork ids registered by the node's own AVM simulations, TS owns registration and
unregistration; (3) the registered timestamp shapes only `currentContractClassId`, which is ignored, and the archiver
finds an instance by address whatever block deployed it; (4) the archiver lags: in-epoch deployments come from the
overlay, a too-new answer is harmless, a missing instance of a contract whose nullifier exists is fatal to the simulation
(the AVM asserts "deployed contract instance not found" without the address; `missing_instances()` has it); (5) bytecode
crosses JS as msgpack: cache by class id, and the AVM's `check_contract_class` checks every class.

The cdb server is TypeScript inside the node and cannot run here: its client is checked only by the unit tests below
(encoding of the request, decoding against the answer shape of M0 fact 3, caches, seed round trip) and, for real, in M6's e2e.

### Checks (release)

- `cargo test --release --locked -p aztec-epoch-sources`: 7 cdb tests (`tests/cdb.rs`: instance and class decoding, malformed
  answers, the request's command/address/fork on the wire, caching of answers and absences, a failed call not cached,
  `HintingContracts` over the client giving a seed that `SeededContracts` replays) and 2 wsdb tests (`tests/wsdb.rs`),
  all passing; `cargo clippy --all-targets` with `-Dwarnings` clean; `rustfmt --check` on the changed files; the workspace
  builds with `cargo build --release --locked`.
- wsdb test (the plan's M4 test), same scenario for both servers, ~0.1 s each. The test spawns the server on a socket in a
  temp dir, kills it and removes the dir on drop (no leaked process: checked with `pgrep` after the run), and skips with a
  note when a binary is not built.
  1. wsdb-ref gets `Init` (protocol tree heights, nullifier and public data prefilled to 128 leaves).
     aztec-wsdb takes its genesis on the command line (it refuses `Init`): `--tree-heights {0:42,1:42,2:40,3:36,4:30}
     --tree-prefill {0:128,2:128} --initial-header-generator-point <DOM_SEP__BLOCK_HEADER_HASH>` (the JSON takes unquoted keys).
  2. Blocks 1..=6 of synthetic operations (3+b note hashes, 0 or 2 L1-to-L2 messages, 4 scattered nullifiers, 3 public data
     writes of which two update slots written by earlier blocks) are synced with `SyncBlock`. Each block's expected state
     reference is computed by `WorldTrees` over a `WsdbStartState` at the previous block, so the database itself checks it
     (it rejects a block whose roots or sizes differ from what it computes).
  3. The epoch of blocks 3..=5 then starts from block 2's end (history under three later blocks): a fresh `WsdbStartState`,
     blocks 3, 4, 5 applied to `WorldTrees` through `Recording` and `Hinting`; after each block the four trees' roots and
     next-leaf indexes equal `GetTreeInfo` at that block's revision. This passes on wsdb-ref and on aztec-wsdb.
  4. A replay from the same start state raises `calls()` by zero and gives the same roots; the `Hinting` seed replays the
     three blocks through `SeededStart` to the same roots.
  5. Reads: a note hash leaf and the archive leaf (the header hash synced as block 2) hash up their `GetSiblingPath` (leaf level
     first) to the tree's root; so does the empty next-free position (empty leaf, then the path); a three-sibling request is
     the prefix of the full path; `FindLowLeaf` of a present public data slot gives its own leaf, an absent nullifier its
     predecessor, `public_data_value` gives the value (and zero for an unwritten slot); a revision past the tip fails to open.
  Sensitivity check: reversing the sibling order in `siblings` makes both tests fail.
- aztec-wsdb binaries: the test uses `native-packages/wsdb/cpp/build/bin/aztec-wsdb` (built from HEAD). The one the lead named,
  `barretenberg/cpp/build/bin/aztec-wsdb` (dated Aug 13), is stale: it dies on the first `GetTreeInfo`; not investigated.
- Not measured: query latency over the IPC socket (the whole scenario with ~hundreds of calls takes 0.1 s). First build of the
  crate compiles ipc-runtime's C++ (about 40 s).

### Deviations from the plan

- The crate is a new `aztec-epoch-sources` rather than a module of `aztec-epoch-builder`, so the builder crate and everything
  that depends on it stay free of `ipc-runtime` (a C++ build) and of node.
- The test is generic over wsdb-ref and aztec-wsdb (the plan asked for wsdb-ref, and aztec-wsdb if cheap: it was cheap).
- The expected block roots for `SyncBlock` come from the Rust trees (the database verifies them), and the final comparison
  against `GetTreeInfo` is on the historical revisions of an epoch started two blocks back; the plan's "after it syncs the same
  block" holds in that every block's roots are checked by the database's own sync.
- Negative cdb answers are cached as the plan's "every answer" says. Consequence: if the archiver lags and answers "not found" for
  an old contract, the source keeps saying so for the rest of its life; M5 should drop and re-create the source (or add an evict
  call; there is none) when it retries after a missing-instance error.

- Rollback replays through the same sources are free once cached; the wsdb cache holds one path per touched leaf (42 or 40 fields, about 1.3 KB each), which the seeded sources of M3's memory figures do not count.

## M5: the service

New host-only crate `aztec-rs/crates/aztec-epoch-service` (workspace member and default member; `Cargo.lock` gained only the
crate itself) with the binary `aztec-epoch-builder`. The schema is
`aztec-rs/crates/aztec-epoch-builder/epoch_builder_schema.jsonc` (`.rebuild_patterns` names it). The builder and sources crates
are unchanged in dependencies (still free of ipc-runtime and node).

### What was built

- **Schema** (`epoch_builder_schema.jsonc`, `service: "EpochBuilder"`). Its header comment states the whole contract (caller conventions, epoch
  lifecycle, errors and poisoning, wsdb/cdb coexistence, the request log), and every field has a `TS: <expression>` comment naming where the TS
  caller copies it from. Commands, each with `epochId: u64` except `Status` (optional):
  - `StartEpoch { epochId, constants, protocolContracts: Fr[], previousBlock: BlockHeader, previousArchiveRoot, previousInboxRollingHash,
    sources { wsdbSocket?, cdbSocket?, cdbForkId?, seedPath? }, snapshots?: u32, workDir, requestLogPath?, recordSeedPath? }`
    -> `{ epochId, firstBlock, openEpochs }`. Exactly one of the live triple (wsdb socket, cdb socket, fork id) or a seed path;
    `snapshots` 0xFFFFFFFF keeps all.
  - `AddTx { epochId, tx }` -> `{ cachedProofs, micros }` (reduce ahead; optional, idempotent).
  - `AddBlock { epochId, header, l1ToL2Messages: Fr[], txs: Tx[] }` -> the library's `BlockReport` (number, txs, publicTxs, reduced,
    witnessWords, five phase timings in microseconds).
  - `EndCheckpoint { epochId, header }` -> `CheckpointReport` (index, blobs, opening/end/append/snapshot microseconds).
  - `Rollback { epochId, toBlock }` -> `RollbackReport` fields.
  - `Finish { epochId, outPath, preflight?, close? }` -> `{ inputBytes, sha256 (bytes), digest (bytes, the keccak the program commits),
    txs, slopes, phases: [{name, micros}] }`. `Finish` does not end the epoch (prefix semantics); `close` releases it and its frame file.
  - `AbortEpoch { epochId }` -> `{ openEpochs }`; `Status { epochId? }` -> `epochs: [{ epochId, firstBlock, blocks, checkpoints,
    snapshots, cachedProofs, frameBytes, failure?, wsdbCalls?, cdbCalls? }]` (M6a added `wsdbMicros`/`cdbMicros`).
  - The message types mirror the TS objects (`TreeSnapshot`, `PartialState`, `State`, `GasFees`, `GlobalVariables`, `BlockHeader`,
    `CheckpointHeader`, `Constants`, `Calldata`, `Tx { isPublic, publicInputs: Fr[], proof: Fr[], calldata, contractClassLogFields: Fr[][] }`);
    the prover id is `checkpoints[0].header.coinbase.toField()`, as `epoch_fixture.test.ts` wrote it.
- **Crate**:
  - `build.rs` generates the Rust server+client (`--client --server --uds`) into the gitignored `generated/api/`, as the sources
    crate does for wsdb/cdb.
  - `convert.rs`: wire -> library inputs (`epoch_start`, `block`, `checkpoint`, `tx`, `block_header`, `checkpoint_header`). It
    checks field elements canonical, widens slot numbers and gas fees, joins `publicInputs` and `proof` into the Chonk file layout
    and checks `publicInputs.len() == TxKind::kernel_length()`, accepts at most one class log. Errors name the field
    (`block 33: txs[2]: proof[3]: not a canonical field element`).
  - `live.rs`: `Shared<T>` (an `Arc<Mutex>` handle the builder owns one end of and the service the other), `LiveStart<B>` /
    `LiveBase<C>` (plain or recording sources over `WsdbStartState` / `CdbContractBase`), `Handles` (calls, diagnostics, seed),
    `live(state, base, record)`, `open(sources, previous header, hints, record)`. `open` connects wsdb at the previous block's number,
    **checks wsdb's roots and sizes of the four state trees against `previousBlock.state` and its archive root against
    `previousArchiveRoot`** (errors name the tree), then connects cdb. `Handles::diagnostics()` is what the builder's own error loses:
    `WsdbStartState::take_error()` ("the world state database failed a read of the start block N: <wsdb's message>. If it says the
    block's history is unavailable, wsdb has pruned ..., the epoch must restart") and `CdbContractBase::missing_instances()` /
    `missing_classes()` (the addresses, and that retrying means abort + `StartEpoch`). It is appended to every failed request's
    message.
  - `service.rs`: `Service` (the route `HostChonkEpoch::compiled_in()` leaked once, so all epochs are `EpochBuilder<'static>`; KZG
    `aztec_kzg::preload()` at construction; at most two `Open` epochs in a `BTreeMap`), the `Handler` impl, `RequestLog`, the
    failure bookkeeping (below).
  - `bin/aztec-epoch-builder.rs`: `--socket <path>.sock` (path must be under 108 bytes; ipc-runtime fails `listen()` without a
    message past that), loads the KZG setup and kernels' keys (2.4-2.8 s, printed), listens, serves until SIGTERM/SIGINT.
- **Request log**: the service encodes each request as `RecordRef` (new in `inputs.rs`: a borrowed `Record`, same encoding) before
  moving it into the builder and appends it after the builder accepted it, so the file holds only accepted requests, starting with
  the `Start` record. It cuts the file to the builder's `requests()` after every `Rollback` (even a failed one). A log write failure
  makes the epoch abort-only (`log_error`). The log is the library's `Record` file: `read_records` reads it, and the seeded
  driver/library replays it (`epoch-run` style) with no wire dependency.
- **Failure bookkeeping**: the first poisoning error of AddBlock/EndCheckpoint (and a replay failure in Rollback) is kept with
  the live diagnostics as the epoch's `failure` (in `Status`); every later request but Rollback answers "the epoch failed earlier and
  a rollback is needed: <first>". A successful Rollback clears it. `MustRestart` / "not a block the builder holds" do not poison
  or clear. Conversion errors and `AddTx` failures never poison. `Finish` errors do not poison (the library's `finish` is `&self`).
- **Library additions** (small, for the service): `EpochBuilder::{requests, tx_count, frame_bytes, set_preflight}`,
  `Hinting::inner_mut`, `HintingContracts::inner_mut`, `inputs::RecordRef` (+ a test that it encodes as `Record`),
  `aztec_kzg::preload`.
- **TS client**: `aztec-rs/scripts/gen_epoch_builder_client.sh [out dir]` generates it with ipc-codegen into
  `aztec-rs/scripts/generated/epoch-builder/` (gitignored): `api_types.ts` (messages), `async.ts` (`AsyncApi` over
  `IpcClientAsync { call, destroy }`), `sync.ts`. Typechecks with labs' `tsc` and `msgpackr` (strict). Transport: `UdsIpcClient.connect(path)`
  from `@aztec-foundation/ipc-runtime` implements `IpcClientAsync`. Fields are camelCase; `Fr` is `Uint8Array`; `u64` is
  `number | bigint` on the way in and a safe-integer `number` on the way out.

### Settled / deviations

- The server is a **separate crate** `aztec-epoch-service` (the builder crate stays free of ipc-runtime/node, as for the sources); the
  schema stays next to the builder as the plan says.
- **One request at a time.** ipc-runtime's `run` calls the handler synchronously on its event loop, so a `Finish` (a few seconds)
  delays every other request, including the next epoch's `StartEpoch`. Two epochs are open at once, but they are not processed
  concurrently. Concurrency would need the handler to hand work to threads (the generated `Responder` supports deferred answers, but
  ipc-runtime's Rust `run` closure returns the response bytes); not done.
- `Finish` takes `close` and returns the epoch's digest and SHA-256 as `bytes` (32 bytes, not `Fr`: a hash need not be canonical).
- The seed of a recording live epoch is written at each `Finish` (after the file), not at abort.
- The previous archive root is checked against wsdb's archive root at the start block (that is "the archive after the previous
  block, its header hash the last leaf"); verified on wsdb-ref with a synthetic block 1 whose header hash was synced as the archive
  leaf: `Epoch::start` accepts it.

### Checks (release; `taskset -c 0-15`, `--test-threads=3`)

`cargo test --release --locked -p aztec-epoch-service`: 12 tests, all passing (52 s wall: service.rs 28 s, wsdb_start.rs 8 s). Every test spawns the `aztec-epoch-builder` binary on a socket in a temp dir (`$TMPDIR/aztec-epoch-service-<name>-<pid>`)
and kills it and removes the dir on drop; no process left after the run (`ps` check). The client is the generated Rust client.
`tests/service.rs` (needs the local corpus; skips with a note when absent):
- `epoch_72_through_the_service...` and `epoch_32_...`: converted fixture's requests converted to messages (test code), a seed file
  from the converter, `StartEpoch` (seeded, request log), every block/checkpoint, `Finish` (preflight on, close). Digest equals
  `d21521d3...fa47` (epoch-72) / `242d29d9...8dcf` (epoch-32); the input is **byte-identical to M1's
  `corpus/live-m1/<name>.bin`** (epoch-72 27,234,552 bytes); the response's SHA-256 equals the file's, `txs` equals 79 / 39. The
  request log read back with `read_records` equals the converted records; replaying that log through a second epoch gives the
  same input bytes and output. The frame file is removed on close, and `Status` is empty.
- `a_prefix_finish_equals_a_second_epoch_fed_only_those_checkpoints...` (epoch-32): two epochs open at once (a third is refused),
  `AddTx` ahead makes the block's `reduced` 0, a `Finish` after checkpoint 1 and after checkpoint 2 equals the other epoch fed only
  those checkpoints (bytes), the first epoch goes on after the finishes and ends at M1's input.
- `rollbacks_through_the_service...` (epoch-32), K = 4 / 1 / 0: three checkpoints, `Rollback` to checkpoint 1's last block (`kept_blocks`
  right; `from_start` true for K = 0), log cut to the start + kept requests (checked), feed again, final input = M1's bytes and
  the final log = the converted records; below the first block -> "must restart" with the state unchanged; a block not held ->
  "not one the builder holds".
- `a_failure_poisons_the_epoch_until_a_rollback`: a block with a changed `totalFees` -> error names block 33 and "total fees";
  `Status.failure` is set; AddBlock / EndCheckpoint / AddTx answer "failed earlier ... total fees"; Rollback clears it; the epoch
  finishes to the right output. A changed checkpoint header -> "checkpoint 0 ... epoch_out_hash".
- `epochs_are_limited_named_and_released`: duplicate id, unknown id ("epoch 12 is not open (open epochs: [10, 11])"), `Status` for all
  and one, `AbortEpoch` frees the place and the frame file.
- `sources_and_requests_are_checked_with_errors_that_name_the_field`: both/neither source kinds, an unreachable wsdb (names the
  socket), a missing seed file, `recordSeedPath` with a seed; non-canonical constants / proof field, wrong protocolContracts length,
  wrong `publicInputs` length, two class logs: the errors name `constants.vkTreeRoot`, `proof[3]`, `publicInputs`, "at most one"; none poison.
- `the_messages_convert_back_to_the_same_library_inputs`: for every record of both converted fixtures, record -> message ->
  `convert` equals the library input (lossless).
`tests/live.rs`: fake in-memory backends: a wsdb that fails after its tree infos with "history was pruned": the diagnostics name the
start block and the message; a cdb that knows nothing: the missing instance and class are listed; a recording epoch's seed replays
what it was asked and refuses the rest.
`tests/wsdb_start.rs` (skips without `barretenberg/cpp/build/bin/wsdb-ref`): against wsdb-ref with a genesis and a synthetic empty block
1: a wrong nullifier root -> "nullifierTree ... not the previous block's"; a wrong archive root -> "previousArchiveRoot"; a start block 9
the database lacks -> "start block 9 ... history"; an absent cdb socket -> "cdb ... missing-cdb.sock"; the right header starts the epoch
over the database (`wsdbCalls >= 5`, `cdbCalls` 0, `firstBlock` 2).
Sensitivity: removing the log cut after a rollback makes the rollback test fail. Other crates: `aztec-epoch-builder` 16 lib + 13
integration tests pass, clippy `-Dwarnings` and `cargo fmt --check` clean on the three changed crates.

Timings (epoch-72 through the service, finish with the pre-flight; the host is shared): pairing points of the proofs 1,204 ms, fold 52, polynomial
30, IPA proof 604, check of it 387, rest of finish 90, KZG 2, write 37, program run (pre-flight) 2,399, SHA-256 of the 27 MB file
152 ms (the guest-grade `aztec_crypto::sha256`, ~180 MB/s). Service start 2.4-2.8 s (KZG setup + keys).

### Not checked at M5 (settled by M6a and M6b)

- The live path with transactions: cdb has no server outside the node and wsdb-ref cannot serve a real block's reads without it, so blocks with
  transactions over live sources, `take_error` / `missing_instances` with real servers, and the recording of a live seed and its replay were left
  to M6's e2e run, which then did them (M6a, M6b).
- The TS client against the running service: only generated and typechecked at M5; M6a's driver used it in the e2e.

## M6a: the TS driver, the e2e rewrite, the fixture script, a first record run

### What was built

- **Driver** `aztec-rs/scripts/epoch_builder_driver.ts` (copied with `scripts/generated/epoch-builder/` next to the e2e test as
  `epoch_builder_driver.ts` and `generated/epoch-builder/`). Exports: `blockHeader`, `checkpointHeader`, `txMessage` (field copiers,
  one per schema message; gas fees and other non-u64 bigints as `new Fr(x).toBuffer()`), `EpochBuilderService.start(binary, socket, log)`
  (spawns `aztec-epoch-builder --socket`, `UdsIpcClient.connect` with a 120 s retry budget, `.api` is the generated `AsyncApi`, `.stop()`
  SIGTERMs) and `buildEpoch(api, source, run)`. `source = { node, messages, knownTxs? }`: `node` is the `AztecNode` (`getCheckpointsData({epoch})`,
  `getCheckpoint`, `getBlock`, `getBlockData`, `getTxsByHash`), `messages` an `L1ToL2MessageSource`
  (`getL1ToL2MessagesBetweenLeafCounts(parent leaf count, own leaf count)` per block, which is M0 fact 1's slice without cutting a checkpoint's
  list), `knownTxs` the fallback (a mined tx leaves the pool, so in the e2e every tx comes from the test's own `Tx` objects). `buildEpoch`:
  checkpoints of the epoch from L1 via the node (contiguity checked), `StartEpoch` (constants: first block's chain id and version,
  `getVKTreeRoot()`, protocol contracts hash from a known tx else `ProtocolContractsList.hash()`, prover id = first checkpoint's coinbase;
  `ProtocolContractsList.derivedAddresses`; previous header from `getBlockData(first - 1)`, its `archive.root` as the previous archive root;
  previous inbox rolling hash zero for checkpoint 1 else the previous checkpoint's), then per checkpoint `AddBlock`* and `EndCheckpoint`, then
  `Status` and `Finish` with `close` and `preflight`. Returns the per-request reports, the finish response, the status and the wall time.
- **E2E test** `aztec-rs/scripts/epoch_fixture.test.ts`: the network and the schedule mechanism are as before (`EPOCH_FIXTURE_SCHEDULE`; **one
  block per checkpoint**: the automine sequencer makes each block its own checkpoint, multi-block checkpoints are not cheap there; the driver
  handles `blockCount > 1` but it was not exercised). The test no longer dumps AVM inputs or witnesses and writes no `txs/`. After the loop it
  waits for `getCheckpointsData({epoch})` to hold the schedule's checkpoints (slots and start blocks asserted), writes `vks/`, keeps the message
  assertions (`checkMessages`, now over data read from the node), then: wsdb socket =
  `aztecNodeService['worldStateSynchronizer'].getCommitted().getIpcPath()`, cdb = `new CdbIpcServer()` (imported from
  `../../../simulator/dest/public/cdb_ipc_server.js`: the class is not exported by `@aztec-labs/simulator/server`, labs is not edited) with a
  `PublicContractsDB(aztecNodeService['contractDataSource'])` registered under fork key `1 << 30`, the service under `$EPOCH_BUILDER_BIN` on
  `/tmp/epoch-builder-XXXX/b.sock`, `buildEpoch`, `stat` of the input, `input.out` = the finish output, `manifest.json`.
- **Script** `aztec-rs/scripts/gen_epoch_fixture.sh [-o dir] [-s schedule]` (default `corpus/epoch-fixture`, schedule `2,2,0`): builds
  the service (release), generates the TS client, stages test + driver + client into labs' `end-to-end/src/automine` (removed by a trap and
  after the run), runs the test under `limited()` (32 CPUs, 50 GB) with `BB_CHONK_TRANSCRIPT=sha256`, then replays `run.bin` + `seed.bin` with
  `input_builder.sh chonk-epoch --run --seed -o replay.bin --expected-output replay.out` and `cmp`s input and output with the recorded run's
  (fails otherwise), and adds commit, date, file sizes and `replayEqualsRecordedRun` to `manifest.json`. Fixture v2 directory: `run.bin`
  (request log), `seed.bin`, `input.bin`, `input.out` (32-byte output), `vks/<circuit>.{vk,json}`, `manifest.json`, `e2e.log`, `replay.log`.
- **Rust changes needed by the run** (small, tests below):
  - `aztec-epoch-builder/src/builder.rs`: `emitted_class_log`. A real `Tx`'s `contractClassLogFields[i].fields` is the full
    `CONTRACT_CLASS_LOG_SIZE_IN_FIELDS` (3023) fields, zero-padded; the guest's blob data and frames need exactly the kernel's emitted length. The
    builder now cuts a log carried in full to the length of its kernel's class log hash (error when the log is shorter than that, or the kernel
    emits none). The AVM-side parse already stopped at `emitted_length`. No TS derivation.
  - Query times: `aztec-epoch-sources` wraps each wsdb/cdb backend in a `Timed` backend (`CallClock`); `WsdbStartState::micros()`,
    `CdbContractBase::micros()`; `Status` gains optional `wsdbMicros`/`cdbMicros` (schema + service); the TS client was regenerated.

### Checks (release)

- Tests: `aztec-epoch-builder` 16 lib + 14 integration (new: `a_class_log_carried_in_full_gives_the_input_of_the_log_cut_at_its_emitted_length`,
  epoch-32 with every class log padded to 3023 fields gives the unpadded input byte for byte; it fails with the cut disabled), `aztec-epoch-service`
  12 tests (the wsdb start test now asserts `wsdb_micros > 0`, `cdb_micros == 0`), `aztec-epoch-sources` 9; all pass. Clippy `-Dwarnings`,
  `cargo fmt --check` clean on the three crates. TS: the test and driver typecheck with labs' `tsc` (a temporary tsconfig with the project's
  options; the generated client only trips `verbatimModuleSyntax` on type imports, which swc strips), formatted with labs' prettier. A throwaway
  jest file confirmed the relative `CdbIpcServer` import resolves under the e2e jest setup.
- **Record run** `gen_epoch_fixture.sh -o corpus/live-m6a/epoch-32-sha256 -s 16,15,0,1` (log `corpus/live-m6a/gen-1.log`), first attempt, no
  failures: e2e 339 s of jest time. Epoch 1, slots and checkpoints 32..35, blocks 32..35, 39 txs (20 public). Per-checkpoint log lines
  "header matches L1" for all 4 (the builder compares each `EndCheckpoint` header with its own: `checkpointHeadersMatchedL1` = 4, and the
  blocks' headers are compared per `AddBlock`).
  - Input 23,058,896 bytes, SHA-256 `f8348abc592916740a05f3137411c7e0c02910b8ac471f86c4b4ef44ca97b433`; output (`input.out`)
    `a8ea969e5eaeb3cb3b356f282710a0b0218d21efc184440da01e0f2c88eb4d82`. `run.bin` 4,192,432 bytes, `seed.bin` 49,408.
  - Seeded replay (`chonk-epoch-input-builder --run --seed`, no node): input byte-identical (`cmp`), expected output equal (same output).
  - ZisK chonk-epoch, **thin LTO**, `zisk.sh execute --thin-lto --steps-only`: **144,565,810 steps**, ELF 18,887,672 bytes, input 23,058,896
    bytes, public output equal to `input.out`; emulation 13.6 s. (A first run without `--thin-lto` built the fat ELF, 18,483,744 bytes, 140,201,177
    steps; not a reported number.) The v1 epoch-32's 143,998,310 steps (ELF 18,849,416) are a different network run, not comparable exactly.
  - Builder through the service (wall of the driver run, with the pre-flight, 5.07 s): block phases reduce 88.0 ms, derive 32.1, transition 91.9,
    checks 0.1, append 3.0 (totals over 4 blocks); finish phases: pairing points of the proofs 791 ms, fold 90, polynomial 26, IPA proof 589,
    check + slopes 353, write 32, program's own run 1,309, SHA-256 157. Service start 2.3 s.
  - **wsdb: 168 calls, 33.7 ms total; cdb: 6 calls, 6.2 ms total** (`Status`, from the record run; each call is one request/response over a Unix socket).

### Deviations

- `L1ToL2` slices are fetched per block with `getL1ToL2MessagesBetweenLeafCounts` (not one per checkpoint cut by leaf counts): the same
  messages, one call per block.
- `Fr`/`u64` fields are `number` in the generated types; the driver converts slot numbers and timestamps with `Number()` (safe integers).
- The fixture directory has `replay.log` (the replay's output) besides the files the plan lists.


## M6b: v2 fixtures, ports, deletions

### Fixtures (v2, regenerated; `corpus/` is gitignored)

The v1 directories are kept aside: `corpus/epoch-{32,72}-sha256-v1` and `corpus/epoch-{32,72}-sha256-raw-v1`. Regenerated with
`scripts/gen_epoch_fixture.sh -o corpus/epoch-<n>-sha256 -s <schedule>`, one after the other (logs `corpus/live-m6b/gen-{32,72}.log`), first attempt
each. Each directory holds `run.bin`, `seed.bin`, `vks/`, `manifest.json`, `input.bin`, `input.out`, plus `e2e.log` and `replay.log`.
(The manifests' `commit` is `ef29d8b498`, HEAD when the runs started; the library cleanup of this milestone was edited while epoch-72's run was in
progress, and the replay's build compiled with it.)

| | epoch-32-sha256 | epoch-72-sha256 |
|---|---|---|
| schedule | 16,15,0,1 | 4,3,0,2,1,5,0,3,5,2,0,2,3,3,0,3,2,6,0,1,5,2,0,2,3,4,0,2,3,2,0,4 |
| checkpoints / blocks | 4 (slots 32..35) / 4 | 32 (slots 32..63) / 32, one block each |
| txs (public) | 39 (20) | 79 (39) |
| e2e jest time | 384 s | 558 s |
| `input.bin` bytes | 23,059,872 | 27,234,680 |
| `input.bin` SHA-256 | `b41ba50fc789bde7787fcd4da8861063b6aea6bf9930e89a5af7d9e2cdeaea16` | `48712eede10e0edd03e3bf9d635cc20c3b49de021aa41c8a69993eaf10b8060d` |
| `run.bin` / `seed.bin` bytes | 4,192,432 / 50,536 | 8,341,160 / 45,408 |
| output (`input.out`, 32 bytes) | `b2ffd93df367abba7a65588d1928aa3ceee357cad51f2a6a791db0b9c7038fdb` | `ee5ad00bac1e647e9420d151a7e05f8c582442c5803c6e342a689df33033d7ab` |
| checkpoint headers equal to L1's (`checkpointHeadersMatchedL1`) | 4 of 4 | 32 of 32 |
| seeded replay equals the recorded run (input and output, `cmp`) | yes | yes |
| ZisK chonk-epoch, thin LTO, steps | 145,327,096 | 268,720,168 |
| ELF | 18,887,672 bytes | 18,887,672 bytes |
| emulation (`zisk.sh execute --steps-only`, shared host) | 17.7 s | 37.4 s |
| public output equal to `input.out` | yes | yes |
| wsdb queries | 175 calls, 45.5 ms | 136 calls, 32.3 ms |
| cdb queries | 6 calls, 8.6 ms | 6 calls, 7.0 ms |
| builder wall (the driver's run, with the pre-flight) | 6.4 s | 9.7 s |

`run.bin` SHA-256: epoch-32 `0a752384f934b2000fa20f71b3a87b1a779c90b50348c07c6687c84c581a8cea`, epoch-72
`eef26bb17a0e0c5906d375dc064e325003d23c8bd80713181454a452e2ed6f34`; `seed.bin`: epoch-32 `e36cd89eea3610f73ba51f036791c334ef7ceeb988161ea80f4afd2695c6e70b`,
epoch-72 `4cfaca036e5e5b792bc6263414dcb995c4ae501c8f2dcd3e404767496a66fed7`. The output column is the 32-byte committed output; its SHA-256 (what
older sections of this report called the output) is `1d2d305c...` for epoch-32 and `16fcfac2...` for epoch-72.

### Ported to v2

- `aztec-epoch-builder/tests/builder.rs`: `fixture()` looks for `run.bin`; `load(dir)` reads `run.bin`, `seed.bin` and `input.bin`. The two
  "is the previous loader's input" tests are now `epoch_{32,72}_replays_to_its_recorded_input`: the replay's input equals `input.bin`, its output
  equals the pinned `EPOCH_32_DIGEST`/`EPOCH_72_DIGEST` (the values in the table above) and `input.out`. Every other scenario is kept (prefix
  finish, rollback and re-feed, clearing a failure, changed seed answers, changed witness, wrong blob proof, wrong block and checkpoint headers,
  poisoning, class-log padding, the rollback across a class deployment); the assertions that compared with the previous loader compare with
  `input.bin`. **The new epoch-72 still has an in-epoch class deployment** (the test finds its checkpoint with `expect("a class deployment")` and
  passes), as does epoch-32 (the Child deployment's class publication; the padding test asserts at least one class log).
- `aztec-epoch-builder/tests/memory.rs` (ignored measurements): read `run.bin` and `seed.bin` of epoch-72. Run once on the v2 fixture: seeded
  sources, K=0 growth 22.6 MB (inputs 8.3 MB + proof cache 11.0 MB + rest 3.2 MB), allocator peak before finish K=0 33.7 MB, K=4 100.6 MB, K=all
  89.1 MB; the route's finish alone: 79 proofs +40 MB peak (2.6 s), 790 +82 MB, 3,000 +253 MB (37 s).
- `aztec-epoch-service/tests/service.rs`: `fixture()` looks for `run.bin`, the requests come from `run.bin`, the seed is the fixture's `seed.bin`
  (no longer rewritten), the pinned outputs are the v2 ones, and the byte comparison that was with M1's input is with `input.bin`. The tests
  `epoch_{72,32}_through_the_service_is_the_recorded_input_and_its_log_replays` keep their checks (output, size, SHA-256, request log equals the
  requests fed, replay equals the input). Still skip with a note when the corpus is absent.
- `aztec-cli`: `aztec-rs epoch run <input.bin> [--transcript sha256]` now runs the program natively on an input file (`aztec_epoch_builder::file::FileFrames`,
  `run_frames_outcome` on `ChonkEpoch::with_oracle`) and prints what it printed before except the per-kind first-touch averages and the witness/fallback
  counts, which came from the loader's `Loaded`. The new dependency on `aztec-epoch-builder` is in `aztec-cli/Cargo.toml`.

### Deleted

- `aztec_epoch::fixture` (the v1 loader, its `Recorder`, `Loaded`, `Timings`, the JSON helpers); `header_diff` moved, private, into
  `aztec-epoch-builder/src/builder.rs` (its only user).
- `aztec_epoch_chonk::fixture` (frames of a `Loaded`, the host's advice/IPA/slopes assembly for a fixture; the builder has its own route).
- `aztec-epoch-builder/src/convert.rs` and the `epoch-run-convert` binary.
- `aztec_epoch::snapshot`'s `StartTree`, `SnapshotSource` and `leaf_from_fields` (only the loader used them); `covers` stays (builder, sources).
- `aztec_kzg::fixture_openings`, `write_fixture_openings` (and `blobs.json`); `aztec-cli`'s `epoch blobs` (the builder makes each checkpoint's
  commitments and proof itself with `aztec_kzg::open`).
- Cargo: `aztec-epoch` no longer has the optional `aztec-wire` and `serde_json` (its `host` feature stays, empty); `aztec-kzg` and
  `aztec-epoch-builder` lose their `serde_json` (and the builder `anyhow`, `clap`, `aztec-wire`) dependencies, which only the converter used.
  `Cargo.lock` follows. `zisk/program/Cargo.lock` needed no change (`cargo metadata --locked` there is fine).
- Not changed: `aztec-tests`' `$AZTEC_EPOCH_FIXTURE` hooks (`hashing.rs`, `instances.rs`, `ipa.rs`) read a fixture directory's v1 `txs/<n>/avm_inputs.bin`
  or `proof` when the variable is set; v2 fixtures have no `txs/`, so the hooks do nothing unless pointed at a v1 directory (`corpus/*-v1`). They use
  none of the removed code. `aztec-rs epoch tx-base-output` stays (it takes a kernel-public-inputs file; its help no longer names `txs/`).

### Checks (release)

- `cargo test --release` (taskset 0-15, `--test-threads=3`) of `aztec-epoch-builder` (13 lib + 14 integration, nothing skipped), `aztec-epoch-service`
  (8 + 3 + 1 + 3 unit/integration, nothing skipped), `aztec-kzg` (3 + 1), `aztec-epoch-chonk`, `aztec-cli` (8): all pass, with both v2 fixtures present;
  the memory tests (ignored) pass. `cargo build --release` and `cargo test --release --no-run --workspace` build (the warnings are other crates', in
  `zisk-stark-verifier`). Clippy `-Dwarnings` over `--all-targets` of the five changed crates other than `aztec-epoch` is clean; `aztec-epoch`'s lib
  clippy is clean, but its test target has two pre-existing clippy errors in `src/state.rs` tests (`needless_update` at line 821, redundant
  rebinding at 962), not touched here. `rustfmt --edition 2024 --check` clean on the files changed.
- ZisK chonk-epoch builds after the deletions (thin LTO, ELF 18,887,672 bytes) and accepts both inputs (steps in the table).


## M7: measurements

Commit: `124580fe29`. Code changed: `ChonkReduced::pairing_msm_len` (host module of `aztec-epoch-chonk`, never compiled by a
guest) and the ignored measurement `the_route_finish_phases_at_thousands_of_transactions` in
`aztec-epoch-builder/tests/memory.rs`. Nothing the guest compiles changed, so steps and ELF are M6b's. `rustfmt` and
`clippy -Dwarnings --all-targets` on the two crates are clean.

Method. The driver `chonk-epoch-input-builder --run run.bin --seed seed.bin --timings --preflight [--prefetch]` on the v2
`corpus/epoch-72-sha256` (32 checkpoints of one block, 79 txs, 39 public), seeded, 3 runs per configuration at
`taskset -c 0-15`, `0-31` and `0` (one core, for CPU per transaction: with one core the wall time of a phase is its CPU
time), each row the minimum of the 3 (the totals are the minimum of the 3 sums, so rows need not add up to them). Every
run's output file equals the fixture's `input.out` and its input `input.bin` (checked once, `cmp`). `--prefetch` is
`add_txs` ahead: all proofs reduced in parallel before the first block, as a service does as transactions arrive. The
epoch-32 v2 fixture was run for blocks of 18-19 txs (M7.8).

### M7.1 `AddBlock` (ms; totals over the 32 blocks and 79 txs)

| | 16 cores | 16, prefetched | 32 cores | 32, prefetched | 1 core | 1 core, prefetched |
|---|---|---|---|---|---|---|
| reduce + advice (cache key hashing when prefetched) | 222.6 | 59.0 | 329.3 | 55.3 | 758.1 | 58.3 |
| derive (kernel views, AVM `Tx`, simulation inputs) | 34.7 | 44.4 | 47.2 | 42.3 | 49.3 | 42.4 |
| transition (stepper, header checks included) | 108.9 | 139.0 | 144.3 | 122.5 | 152.9 | 133.2 |
| append (frames encoded and written) | 4.2 | 5.3 | 6.7 | 5.9 | 8.0 | 6.8 |
| **AddBlock total** | **370.4** | **248.2** | **527.5** | **226.0** | **969.7** | **246.1** |
| per transaction | 4.7 | 3.1 | 6.7 | 2.9 | 12.3 | 3.1 |
| mean non-empty block (ms) | 15.0 | 9.9 | 21.6 | 8.9 | 39.8 | 9.7 |
| largest block, 5-7 txs (ms) | 24.4 | 18.6 | 37.4 | 18.4 | 76.8 | 18.2 |
| empty block (ms) | 0.7 | 0.9 | 0.9 | 0.8 | 0.8 | 0.9 |
| `add_txs` ahead, all 79 proofs (not on the `AddBlock` path) | | 139.5 | | 104.9 | | 508.7 |

Reading: blocks of at most 7 transactions do not fill 16 cores, so 32 cores is no faster than 16 (the 32-core column is
slower only through host noise). Once the proofs are prefetched, `AddBlock` is single-threaded work (derive, stepper,
append): 1 core, 16 and 32 give the same 246, 248 and 226 ms. A block with 5-7 transactions takes 18-37 ms, an empty one
under 1 ms. Epoch-32's blocks of 18 and 19 transactions (16 cores, same method): 52.9 and 71.6 ms, or 32.9 and 34.0 ms
prefetched; at 32 cores 67.7 / 54.4 and 33.3 / 38.0 ms; the 2-tx block 16.7 ms, or 4.5 ms prefetched.

### M7.2 CPU per transaction (one core, ms, prefetched run; 79 txs)

| | total | per tx |
|---|---|---|
| reduce + advice (`add_txs`: the Chonk proof's reduction, advice by arkworks, kernel) | 508.7 | 6.44 |
| cache key (SHA-256 of the proof bytes, once per block holding it) | 58.3 | 0.74 |
| derive (39 public txs: 1.09 per public tx) | 42.4 | 0.54 |
| transition (stepper, public simulations included) | 133.2 | 1.69 |
| encoding (frames) | 6.8 | 0.09 |
| **per transaction, `AddTx` + `AddBlock`** | 749.4 | **9.5** |

Without prefetch on one core `AddBlock` is 969.7 ms (12.3 ms per tx; its reduce row is 758 ms, 9.6 ms per tx, against
7.2 ms per tx for hashing plus the prefetch: the single runs differ by 5-10% with the host). With 16 cores the reduction
of all proofs at once costs 105-140 ms wall (1.3-1.8 ms per tx; M0 measured 75 ms for the old builder's all-at-once
openings), and 2.8 ms per tx wall when done block by block. The finish's CPU per transaction is in M7.9.

### M7.3 `EndCheckpoint` (ms; opening = the blob commitments and `Q`, `aztec_kzg::open`; the fixture's checkpoints have 1 blob)

| | 16 cores | 16, prefetched | 32 cores | 32, prefetched | 1 core | 1 core, prefetched |
|---|---|---|---|---|---|---|
| steady state, median of checkpoints 1-31 (opening + end + append + snapshot) | 66.3 | 83.1 | 91.0 | 71.3 | 90.0 | 78.7 |
| steady state, minimum / maximum | 64.3 / 69.1 | 65.5 / 129.4 | 65.6 / 110.8 | 64.8 / 104.7 | 64.8 / 110.8 | 64.7 / 125.4 |
| first checkpoint (includes the one-off load of the KZG trusted setup) | 2,042 | 2,889 | 2,441 | 2,171 | 2,194 | 2,218 |

The steady state is 65-90 ms, of which the opening is nearly all (`end` 0.0-0.1 ms, `append` 0.0-0.1 ms, snapshot 0.2-1.4
ms); one core is no slower than 16 and 32, so the opening is single-threaded (c-kzg) and costs about 65-90 ms per blob.
The setup's one-off 2.0-2.9 s is paid at the service's start, which preloads it (`aztec_kzg::preload`, 2.4-2.8 s start).
Epoch-32 (16 cores): checkpoints 1-3 68-86 ms. The pre-flight and the checkpoint's blob count scale as in M7.8.

### M7.4 `Finish`, by phase (ms; 16, 32 and 1 core, the runs without prefetch; the prefetched runs agree within the noise)

| Phase | 16 cores | 32 cores | 1 core |
|---|---|---|---|
| copy the epoch | 0.5 | 0.8 | 0.5 |
| pairing points of the proofs (single-threaded) | 1,004.7 | 1,174.9 | 1,000.0 |
| pairing check of the proofs | 1.7 | 3.2 | 1.4 |
| fold the openings | 31.8 | 43.1 | 112.8 |
| folded polynomial | 18.0 | 30.1 | 133.7 |
| folded IPA proof | 439.4 | 511.7 | 4,746.9 |
| check of the folded proof, slopes of its SRS MSM | 267.0 | 327.9 | 381.2 |
| the rest of the stepper's finish | 59.2 | 62.7 | 84.0 |
| the blobs' KZG check | 1.4 | 1.7 | 2.3 |
| write the input (27 MB) | 29.8 | 32.5 | 37.8 |
| **Finish without the pre-flight (minimum of the 3 sums)** | **1,859** | **2,332** | **6,680** |
| the optional pre-flight (the program's own native run on the file) | 1,786 | 2,100 | 2,228 |

The 16-core `Finish` sums of the 3 runs are 1,859 / 2,033 / 2,574 ms: that is the host's noise. The pairing points are
single-threaded (1.0-1.2 s whatever the core count), the IPA proof is the part that uses cores (4.1-4.7 s on one core, 0.44-0.67
s on 16). Whole runs, with the pre-flight: 8.2-11.8 s wall at 16 cores, user + sys 12.9-18.6 s over all configurations, peak RSS 169-208 MB. The
service adds the SHA-256 of the file (133-161 ms for 27 MB). The pre-flight is optional (`preflight` on `Finish`, off by default in
the library).

### M7.5 The record runs (M6b's manifests; the e2e's node running beside the builder, live wsdb and cdb)

| | epoch-32 (4 blocks, 39 txs) | epoch-72 (32 blocks, 79 txs) |
|---|---|---|
| `AddBlock` totals over the epoch, reduce / derive / transition / checks / append (ms) | 98.2 / 24.3 / 108.3 / 0.2 / 5.0 = 236 | 276.3 / 42.2 / 172.6 / 0.3 / 6.7 = 498 |
| per transaction (ms), no prefetch | 5.9 | 6.2 |
| largest block (from the e2e log) | 18 txs, 119.6 ms | 6 txs, 55.3 ms |
| `EndCheckpoint`, opening + end (ms) | 105.0 first, median 112.1 (109.2-120.4) | 96.5 first, median 77.2 (65.9-99.6) |
| `Finish` phases (ms): copy / pairing points / pairing check | 1.4 / 849.3 / 2.3 | 0.7 / 1,313.2 / 1.9 |
| fold / polynomial / IPA proof / check + slopes | 112.4 / 20.4 / 854.0 / 529.3 | 168.1 / 22.7 / 636.1 / 382.0 |
| rest of the stepper's finish / KZG check / write the input | 34.5 / 3.0 / 46.4 | 72.8 / 2.1 / 39.7 |
| the program's own run (pre-flight) / SHA-256 of the file | 1,690.2 / 161.2 | 2,089.8 / 132.7 |
| **wsdb queries** | **175 calls, 45.5 ms (0.26 ms per call)** | **136 calls, 32.3 ms (0.24 ms per call)** |
| **cdb queries** | **6 calls, 8.6 ms (1.44 ms per call)** | **6 calls, 7.0 ms (1.16 ms per call)** |
| builder wall of the driver's run, with the pre-flight | 6.4 s | 9.7 s |

The record runs agree with the seeded ones (498 ms against 370-527 ms of `AddBlock` over the epoch); the first checkpoint
there is not slow because the service has loaded the setup. wsdb is asked once per distinct leaf and path (the source caches
for the epoch's life), 136-175 calls for the whole epoch, 19% of the epoch-72 transition time; cdb is asked 6 times, 4%. Queries are first-touch only, so a replay (rollback) does not
raise the counts. The e2e logs have one line per block and checkpoint with the phase times.

### M7.6 Memory, measured again on v2 epoch-72 (seeded sources)

M3's per-structure coefficients hold on v2: `tests/memory.rs` (M6b's run, v2): K = 0 growth 22.6 MB (request log 8.3 + proof
cache 11.0 + the rest 3.2; M3: 22.5 = 8.3 + 11.0 + 3.3), allocator peak before finish K = 0 33.7 MB, K = 4 100.6 MB, K = all
89.1 MB; the route's finish alone: 79 proofs +40 MB (2.6 s), 790 +82 MB, 3,000 **+253 MB** (37 s).

Peak RSS of the driver, v2 epoch-72, no pre-flight, 3 runs each, `taskset -c 0-15` (MiB; M3's on the old epoch in
parentheses): K = 0 **140-149** (148-152), K = 4 **157-161** (158-163), K = all **191-207** (199-211). Equal to M3's within
the noise.

Projection at 3,000 transactions (M3's method, coefficients unchanged; the finish transient is 113 MB for the epoch clone plus
the route's 253 MB measured on v2, 386 MB with M3's 274):

| | log | cache | epoch | snapshots | finish transient | **total** |
|---|---|---|---|---|---|---|
| K = 4 | 314 MB | 418 MB | 113 MB | 429 MB | 366 MB | **~1.64 GB** (M3: ~1.66) |
| K = all (32) | 314 | 418 | 113 | 1,856 MB | 366 | **~3.07 GB** (M3: ~3.09) |

The sources add about 1.3 KB per distinct touched leaf (wsdb's cached paths; 136-175 leaves in these epochs). At 23,040 txs
(10 TPS, 32 checkpoints) the same coefficients give about 6.5 GB (log, cache, epoch) + 3.4 GB (4 snapshots) + 2.7 GB (the finish's
clone and route, 77 KB per tx beyond the fixed part) = **12-13 GB**, linear, not measured.

### M7.7 Steps, ELF and input size (ZisK chonk-epoch, thin LTO, `zisk.sh execute --steps-only`, public output equal to the expected output)

| | steps | ELF bytes | input bytes |
|---|---|---|---|
| old epoch-72, M0 (HEAD `db2d59a639`) | 268,110,159 | 18,849,416 | 27,231,904 |
| old epoch-72, M1 (layout 13) | 268,279,421 (+169,262, **+0.063%**, budget 1%) | 18,887,792 | 27,234,552 |
| old epoch-72, after the cleanup / M2b | 268,284,353 (+4,932 over M1, +0.0018%) | 18,887,664 / 18,887,672 | 27,234,552 |
| old epoch-32, M0 | 143,998,310 | 18,849,416 | 23,057,512 |
| old epoch-32, M1 (input only) | not measured | | 23,058,528 |
| **v2 epoch-72** (new network run, report only) | **268,720,168** | **18,887,672** | **27,234,680** |
| **v2 epoch-32** (new network run, report only) | **145,327,096** | **18,887,672** | **23,059,872** |
| M6a's first record run of epoch-32 | 144,565,810 | 18,887,672 | 23,058,896 |

M1 and M2 are the only guest-affecting changes (M1 +0.063%, the cleanup +0.0018%, ELF +38,376 bytes then -128); the v2 epochs are
different network runs with different proofs and transactions, so their steps are not comparable to the old epochs' (epoch-32
v2: +0.92% over M0 on a different run; epoch-72 v2 +0.23% over M0). Emulation 17.7 s (epoch-32) and 37.4 s (epoch-72) on the shared
host. v2 epoch-72's input at 3,000 transactions, linearly: about 0.34 GB (about 106 KB per transaction; the 18.9 MB of slopes is fixed).

### M7.8 Does the builder keep up with 1 TPS and 10 TPS?

Inputs: CPU per transaction while the epoch is open is 9.5 ms (M7.2, one core), plus the checkpoint's blob opening (65-90 ms per blob
and checkpoint, single-threaded). At the epoch's end the marginal cost per transaction is the pairing points 11.5 ms, the fold 0.38 ms
and the polynomial 0.21 ms (M7.9) and the file (about 106 KB per transaction): SHA-256 0.5 ms and write 0.1 ms, about 12.7 ms; together
about 22 ms CPU per transaction over the epoch, plus a fixed finish of about 5 core-seconds (the IPA proof 4.1-4.7 s and the slopes 0.3-0.4 s on one
core).

| | 1 TPS | 10 TPS |
|---|---|---|
| transactions per checkpoint (72 s slots) / per epoch (32 checkpoints, 38.4 min) | 72 / 2,304 | 720 / 23,040 |
| CPU while the epoch is open (9.5 ms x rate + the blob opening) | 0.0095 core + 0.001 = about 1% of one core | 0.095 core + 0.001 (blobs: see below) |
| the epoch's finish, CPU / critical path with today's route | about 34 core-s / about 32 s | about 300 core-s / the pairing points alone 265 s |
| `AddBlock` of one full checkpoint arriving as one block, proofs prefetched | 0.13-0.22 s | 1.3-2.2 s |
| the same, not prefetched (16 cores) | 0.2-0.3 s | 2.1-2.7 s |
| `EndCheckpoint` (65-90 ms per blob, at most 6) | 0.07-0.5 s | the same, but 720 txs must fit 6 blobs: 34 fields per transaction |

How the `AddBlock` rows were made: linear extrapolation of the measured per-transaction cost of the largest blocks: epoch-32's 18-19-tx
blocks cost 1.8 ms per tx prefetched (33-34 ms) and 2.9-3.8 ms not prefetched (53-72 ms) at 16 cores, and epoch-72's mix 3.1 ms per tx
prefetched; the reduction of 720 proofs fills the cores. The stepper's cost at 720 transactions in one block was not measured.

Answer. **Both rates keep up on CPU by a wide margin**: at 1 TPS the open epoch uses about 1% of one core, at 10 TPS about 10%, and
one full checkpoint arriving as one block is processed in under 0.3 s (1 TPS) or under 3 s (10 TPS), against a 72 s slot. A single core
would suffice while the epoch is open once proofs are prefetched. What does not scale is the epoch's end: the pairing points (11.5 ms per
proof, single-threaded) make `Finish` 32 s at 1 TPS (2,304 txs) and 265 s of pairing points alone at 10 TPS, and the 10 TPS epoch's
memory (12-13 GB) and input (about 2.5 GB) are large; see decisions 1 and 6.

### M7.9 `Finish` projected at 2,300 and 3,000 transactions

Measured: the route's finish alone on copies of epoch-72's reduced proofs (`the_route_finish_phases_at_thousands_of_transactions`,
`taskset -c 0-15`, min of 3 runs, 4 at 79 with the warm-up; copies get fresh random batching coefficients, as M3's test did), ms:

| Phase | 79 txs | 790 | 2,300 | 3,000 | grows with |
|---|---|---|---|---|---|
| pairing points of the proofs | 1,261 | 9,442 | **26,374** | **34,429** | transactions (11.5 ms per proof) |
| pairing check | 1 | 1 | 1 | 1 | fixed |
| fold the openings | 57 | 280 | 708 | 1,140 | transactions (0.38 ms) |
| folded polynomial | 32 | 169 | 384 | 637 | transactions (0.21 ms) |
| folded IPA proof | 745 | 660 | 525 | 614 | fixed (2^15 SRS) |
| check of the folded proof, slopes | 359 | 389 | 287 | 312 | fixed |
| **route's finish** | **2,455** | **10,941** | **28,279** | **37,133** | |

The proofs' first pairing MSM has 83.0 points of its own per proof (6,557 points for the 79 proofs, plus 3 points per proof for
the second MSM and the VK's commitments), 258k points at 3,000. M3's 44.8 s for the same 3,000 copies was a noisier run (M6b measured
37 s). The IPA proof and the slopes are the fixed 0.8-0.9 s; the fold and polynomial add 1.8 s at 3,000.

Projection of the whole `Finish` as the service runs it (16 cores): the route's finish above, plus what scales with the input's size
(27.2 MB at 79 txs: the fixed 18.9 MB slopes tape and about 106 KB per transaction, so 263 MB at 2,300 and 337 MB at 3,000; an earlier
version of this section took 345 KB per transaction and 1 GB at 3,000): writing the input (33 ms at 27 MB) 0.3 / 0.4 s,
the file's SHA-256 (133 ms at 27 MB, the service's) 1.3 / 1.6 s, and the rest of the stepper's finish (60-72 ms at 79; unknown scaling, taken
linear as an upper bound) up to 1.7 / 2.3 s; the epoch clone and the blob check are under 0.1 s.

| `Finish`, projected (s) | 2,300 txs | 3,000 txs |
|---|---|---|
| today: route 28.3 / 37.1 + write 0.3 / 0.4 + SHA-256 1.3 / 1.6 + stepper's rest up to 1.7 / 2.3 | **about 32** | **about 41** |
| with the pairing points cut (A: the check moved to `add_tx`; B: arkworks, +0.2 / 0.3 s) | about 5.2 | about 7.0 |
| and a host SHA-256 (about 0.2 s) | about 4.0 | about 5.5 |
| the optional pre-flight on top (native, single-threaded: the same 26-34 s of pairing points plus the program's other 0.8-1.0 s per 79 txs, linear) | about 50 | about 70 |

The pre-flight rows are estimates from the 79-tx runs (not measured at scale); the other rows add measured parts and the linear
extrapolations stated.

### M7.10 Options to cut the pairing-points cost (not implemented)

The phase is `aztec_chonk::pairing_points`: one MSM for `P0` (83 own points per proof, full 254-bit scalars, plus the shared VK
commitments and the generator) and one for `P1` (3 points per proof), run by the guest's bucket MSM with in-place inverses (one field
inversion per bucket addition), single-threaded. 11.5 ms per proof. The batching coefficients depend on every proof's binding
challenge, so the MSM cannot be accumulated as proofs arrive.

| Option | Estimated `Finish` pairing phase at 3,000 txs | Cost and risk |
|---|---|---|
| A. Check each proof's terms alone when it arrives (`add_tx`, parallel over proofs), with the guest's function on a single proof (the same call `verify` makes), and drop the batched check from the host's finish. | 0 s on the critical path; the check moves to `add_tx`, in parallel, at about 4x the CPU: about 45-50 ms per transaction alone against 11.5 ms in the batch (an estimate, decision 1) | No arkworks and no guest edit. The host's finish no longer runs the guest's batched check (each proof is checked, which implies the batch); the guest still checks the batch in the pre-flight and the proof. A proof arrives unchecked into the epoch only if `add_tx` was skipped, so `add_block` would check what it prepares. |
| B. An arkworks BN254 MSM for the batch, on the host (decision 2.1's fold exception again). | about 0.3 s (measured: arkworks' MSM alone on 258k random points and scalars, 302 / 314 / 300 ms on 16 cores, 1.75-1.9 s on one core; 20-28 ms for the 79 proofs' 6.8k points, 60 ms on one core), plus the conversion and the assembly of terms, not measured, likely under 0.1 s | The term assembly in `pairing_points` has to be reachable from the host: split it out in the guest crate (the guest's ELF and steps must be re-checked unchanged) or copy about 30 lines into the host module (a copy that can diverge; a test comparing `P0` and `P1` with the guest's function would pin it). The pairing check afterwards is the same. |
| C. Split the guest's own MSM over threads on the host and add the partial sums. | about 2-3 s at 16 threads (estimate: the cost is the per-addition inversion, which scales across threads; not measured) | Same arithmetic as the guest, no arkworks; the same split of `pairing_points` as in B. |
| D. The pre-flight at scale. | it runs the same single-threaded pairing points natively, so it stays at about 50 / 70 s at 2,300 / 3,000 txs whatever A and B do (C's split would have to be used there too) | it is optional (`preflight` on `Finish`); leave it off at scale |

My recommendation is A: nothing on the critical path and the guest's code decides what is accepted. If the CPU matters at 10 TPS (23,040
txs: 265 core-s of pairing points), B reduces it 100-fold.


## W1-W3: after the decisions

Commits on `fc/avm-sim-rs`, by agents, integrated by cherry-pick: `b0e18c5c84` (W1: each proof's pairing checked alone in
`ChonkEpoch::prepare`, the host's finish without the batched check; a rejected proof's error names its transaction),
`a72472a5f3` (W3: `testdata/avm`, `testdata/ipa` and 20 tests removed), `a74e238486` (W2: `sha2` for the input file's hash
and the cache keys, the keys in parallel), `dd3473891a` (the unused `pairing_msm_len` dropped), `e03ddfed3d` (the per-proof
timing test). The guest's code is unchanged (both host modules are behind `feature = "host"`), so steps and ELF are M7.7's.
Tests: the five crates' release tests pass, the fixture replays included; clippy clean. Method as M7: v2 epoch-72, minimum
of 3 interleaved runs, the expected-output check passed.

**Per proof, one core** (`time_the_per_proof_pairing_check`, the 79 proofs, mean): the reduction 1.57 ms, **the pairing check
alone 40.4 ms**, the whole `prepare` 47.2 ms. W2 on one core: the file 230 -> 1,649 MB/s, the cache key 0.409 -> 0.059 ms per
proof.

**The driver on epoch-72** (ms; `Finish` here includes the pre-flight):

| | 16 cores | 16, prefetched | 1 core | 1 core, prefetched |
|---|---|---|---|---|
| `add_txs` ahead (prefetch) | | 297.5 | | 3,619.9 |
| `AddBlock` reduce / derive / transition / append | 1,336.7 / 2.2 / 135.0 / 8.5 | 33.4 / 2.2 / 111.8 / 5.4 | 4,274.9 / 2.2 / 141.8 / 6.3 | 41.9 / 4.7 / 124.6 / 6.0 |
| `EndCheckpoint`: first / steady (median of 1-31) | 2,160 / 73.5 | 2,054 / 68.0 | 2,588 / 83.7 | 2,189 / 68.7 |
| `Finish`: fold / polynomial / IPA proof / check + slopes | 53.7 / 39.7 / 645.3 / 302.3 | 37.8 / 33.8 / 541.7 / 296.4 | 114.4 / 134.4 / 3,696 / 313.1 | 119.4 / 140.1 / 4,361 / 386.8 |
| `Finish`: stepper's rest / KZG check / write | 67.9 / 1.6 / 33.5 | 60.2 / 1.5 / 34.8 | 64.2 / 1.8 / 39.4 | 61.5 / 1.5 / 39.2 |
| the pre-flight | 1,945 | 1,840 | 2,158 | 2,000 |
| **`Finish` total, with the pre-flight** | **3,101** | **2,963** | **6,774** | **7,195** |
| wall (s) / peak RSS (MB) | 9.66 / 185 | 7.83 / 186 | 17.1 / 173 | 16.3 / 173 |

The batched pairing points (1.0-1.3 s in M7.4) are gone from `Finish`; their cost is now in the reduction: 47 ms per proof
on one core (M7.2's 6.4 ms plus the 40 ms check), so the CPU per transaction while the epoch is open is about 50 ms (5% of
one core at 1 TPS, 50% at 10 TPS). Unprefetched blocks pay it on the critical path, in parallel over the block's proofs
(16 cores: 1.34 s for the epoch's 79 proofs in blocks of at most 7, against 0.22 s in M7.1); a service should `AddTx` as
transactions arrive.

**The route's finish at scale** (`the_route_finish_phases_at_thousands_of_transactions`, 16 cores, ms):

| Phase | 79 | 790 | 2,300 | 3,000 |
|---|---|---|---|---|
| fold the openings | 30 | 211 | 605 | 743 |
| folded polynomial | 21 | 115 | 330 | 428 |
| folded IPA proof | 471 | 457 | 455 | 484 |
| check of the folded proof, slopes | 302 | 293 | 297 | 296 |
| **route's finish** | **824** | **1,076** | **1,687** | **1,951** (M7.9: 37,133) |

`Finish` as the service runs it, projected (16 cores): the route's finish plus writing (0.3 / 0.4 s), the file's SHA-256 with
`sha2` (0.16 / 0.2 s) and the stepper's rest (up to 1.7 / 2.3 s, taken linear) gives **about 4 s at 2,300 and 5 s at 3,000
transactions** (M7.9 corrected: 32 and 41 s). The pre-flight, when asked for, still runs the guest's batched pairing check
natively (about 50 / 70 s, M7.10 D).


**Per epoch, M7 against now** (16 cores, no pre-flight; each transaction's proof checked when the transaction arrives, so that
work is spread over the epoch; only `Finish` is on the critical path at the epoch's end). 79 transactions measured; at
790-3,000 the fold, polynomial, IPA proof and check are measured, the writing and hashing scaled from the input size (106 KB
per transaction plus 18.9 MB fixed), the stepper's rest linear from 79 (an upper bound), the per-transaction CPU from the
79-transaction one-core runs, the fold and polynomial CPU linear from 79 on one core (estimates).

| `Finish` wall (s) | 79 | 790 | 2,300 | 3,000 |
|---|---|---|---|---|
| M7 (of which the batched pairing) | 2.0 (1.0) | 12.2 (9.4) | 31.6 (26.4) | 41.5 (34.4) |
| now | 1.2 | 1.9 | 3.9 | 4.9 |

| CPU (core-s): during the epoch + checkpoint ends + `Finish` = total, per tx | 79 | 790 | 2,300 | 3,000 |
|---|---|---|---|---|
| M7 | 0.75 + 2.4 + 6.8 = 10 (126 ms) | 7.5 + 2.4 + 17.9 = 28 (35 ms) | 22 + 2.4 + 42 = 66 (29 ms) | 29 + 2.4 + 53 = 84 (28 ms) |
| now | 3.8 + 2.4 + 4.4 = 11 (134 ms) | 38 + 2.4 + 8.1 = 48 (61 ms) | 110 + 2.4 + 14 = 127 (55 ms) | 144 + 2.4 + 17 = 164 (55 ms) |

During the epoch: 9.5 ms per transaction at M7, 48 ms now (the pairing check 40.4, reduction and advice about 6, simulation
and transition about 1.7). Checkpoint ends: one blob opening, about 75 ms, for each of 32 checkpoints. `Finish`: the IPA proof
and check about 5 core-s fixed, the fold and polynomial about 3 ms per transaction, writing, hashing and the stepper's rest
about 1 ms per transaction (M7 adds the pairing's 11.5 ms). The end of the epoch is about 8x faster at scale; the total CPU
about doubles (a proof checked alone costs 40 ms, 11.5 ms in a batch of 3,000), about 6% of one core at 1 TPS. Checking each
block's proofs as one batch, or arkworks' MSM for each proof's check, would cut most of it if it ever matters.

**The whole input preparation, run back to back** (16 cores, no pre-flight, the KZG setup preloaded; every proof checked and
reduced in parallel over 16 cores, then the blocks, the checkpoint ends and `Finish`). 79 measured; at 790-3,000: the proofs
at their one-core CPU (M7 6.4 ms, now 47.2 ms) over 16 cores at the 79-run's 78% efficiency, the blocks linear per
transaction (single-threaded: M7 3.1 ms, now 2.0 ms; blocks larger than 19 transactions not measured), 32 checkpoint ends of
1-2 blobs at about 75 ms each, `Finish` as in the table above. Seconds:

| | 79 | 790 | 2,300 | 3,000 |
|---|---|---|---|---|
| M7: proofs + blocks + checkpoint ends + `Finish` | 0.14 + 0.25 + 2.6 + 2.0 = **5.0** | 0.4 + 2.5 + 2.4-4.8 + 12.2 = **17.5-20** | 1.2 + 7.1 + 2.4-4.8 + 31.6 = **42-45** | 1.6 + 9.3 + 2.4-4.8 + 41.5 = **55-57** |
| now | 0.30 + 0.16 + 2.2 + 1.1 = **3.8** | 3.0 + 1.6 + 2.4-4.8 + 1.9 = **9-11** | 8.7 + 4.5 + 2.4-4.8 + 3.9 = **20-22** | 11.4 + 5.9 + 2.4-4.8 + 4.9 = **25-27** |

At 3,000 transactions the whole preparation is about 2.2x faster; the largest part is now the proofs' checks (11.4 s, of
which the pairing checks about 9.7 s: 40 ms per proof alone against about 12 ms in a batch), then the single-threaded blocks
(5.9 s), `Finish` (4.9 s) and the blob openings. Checking the proofs that arrive together as batches (one batch per thread)
would bring the proofs' 11.4 s to about 3 s; a proof that arrives alone is still checked alone.

## The cdb caveats, as they turned out

The five caveats of M4 (`CdbContractBase`'s rustdoc), and what the two record runs of M6b (live cdb behind the node's archiver, 6
calls each, 7.0-8.6 ms in total, 1.2-1.4 ms per call) showed:

1. **Latency**: every miss is a round trip into the node's JS event loop, 1.2-1.4 ms per call. With the cache (answers and absences for the
   source's life) the whole epoch asks 6 times; not a cost at these sizes.
2. **Fork key**: the e2e registers `1 << 30` with the node's own `PublicContractsDB`; the AVM pool's wsdb fork ids are small. No clash was
   seen in two runs. TS owns registration and unregistration; nothing enforces the separation.
3. **The registered timestamp** shapes only `currentContractClassId`, which the builder ignores (it computes the current class id and the
   update preimage in Rust from the trees at the block's timestamp). Both record runs' in-epoch class deployment (the Child's) went through
   the overlay and the class-update computation and the builder's headers matched L1's (4 of 4 and 32 of 32 checkpoint headers; every block
   header compared per `AddBlock`).
4. **The archiver lags**: not triggered in either run (no missing instance). The behaviour if it does: a missing instance of a contract
   whose nullifier exists is fatal to the simulation (the AVM asserts without the address); the service appends `missing_instances()` (the
   addresses) to the error. Absences are cached, so the source keeps saying "not found" for its life: the caller must abort the epoch and
   `StartEpoch` again (a retry without a new source cannot succeed). Not exercised live.
5. **Bytecode crosses JS as msgpack**: the class answers decoded (`packedBytecode` to the canonical payload) and passed the AVM's
   `check_contract_class` in both runs; the answer is cached by class id.

Wire facts that held against the real server (M0 fact 3): response `{instance}` / `{contractClass}` as a msgpack map with string keys and
`bin32` fields. The cdb server is TypeScript inside the node and cannot run outside it, so M4's unit tests checked the client only
against that shape; the e2e is the first real check, and it passed first attempt twice.


## What is left

Not started, and not part of this plan until you say so:
- **M8, prover-node integration**, through a labs patch (`labs-patches`): a lean feeder behind a config flag that starts the service with the
  node's wsdb path and a cdb fork key it registers, feeds `StartEpoch`, `AddTx`, `AddBlock`, `EndCheckpoint`, `Rollback`, `AbortEpoch` and
  `Finish` from `CheckpointStore`/`CheckpointProver`; needs the `CdbIpcServer` export (decision 9).
- **Later** (plan section 5): proposed blocks from p2p; a fold with a running transcript (a guest change: the fold and polynomial accumulate
  per block, leaving about 0.9 s fixed at `Finish` whatever the transaction count); streaming into the prover (`STREAMING_FINDINGS.md`
  section 4); wsdb batch reads and pinning the start block with a fork; host IPA work (generator fold and the two slope passes in
  parallel); honk-epoch on the new builder (its code is deleted).

Performance, in the order of value (measured numbers in M7):
1. ~~The pairing-points phase (decision 1)~~: done by W1; the route's finish at 3,000 txs is 1.95 s.
2. ~~Host SHA-256 for the file and a parallel cache key~~: done by W2.
- **TODO: batch the pairing checks of the proofs prepared together.** The unit of work will be a block, which can hold many
   proofs: check the pairing terms of the proofs `EpochBuilder::prepare` reduces in one call as batches (one batch per
   thread, the guest's batched `pairing_points`), instead of each alone. A proof costs 40 ms alone and about 12 ms in a batch,
   so a back-to-back preparation of 3,000 transactions would spend about 3 s instead of 11.4 s on its proofs; a proof that
   arrives alone (`add_tx`) is still checked alone. A batch that fails is checked proof by proof to name the bad one.
3. The blob opening: the checkpoint's commitments are known to the node, so only `Q` (one `compute_kzg_proof` per blob) needs computing; a
   service can overlap it with the next checkpoint's blocks. Worth little at 65-90 ms per blob.
4. Memory levers if 3,000+ transactions at K = 4 is too much (about 1.64 GB): share the snapshots' `reduced` Vec with the epoch (an `Arc`'d
   append-only list in `aztec-epoch`, a guest-crate change; 29.4 KB of the epoch's 37.5 KB per transaction), and drop the proof cache's
   entries after their block unless a replay wants them (reducing 79 proofs again costs 75 ms at 16 cores, M0's number).
5. Request concurrency in the service (decision 2).

Robustness and coverage:
- Multi-block checkpoints and mid-checkpoint rollback live; `previousInboxRollingHash` for checkpoint 1 live (decision 8).
- A cdb miss caused by an archiver that lags: the source caches absences, so the caller must abort and restart the epoch (cdb caveat 4).
- The caller's duties are in the schema's header comment: keep the start block's history in wsdb while the epoch is open (default
  `rolling:64` finalized checkpoints); send the previous block's header and its archive root; abort and restart on an unwind past the start
  block; send `Rollback` on a reorg inside the epoch; slice L1-to-L2 messages per block (M0 fact 1); order requests as `AddBlock`* then
  `EndCheckpoint` per checkpoint. `Finish` may be called after each checkpoint (a prefix input) and the epoch goes on; `close: true`
  releases it.

Operating the e2e record flow (`aztec-rs/scripts/gen_epoch_fixture.sh -o <dir> -s <schedule>`, about 7 and 10 minutes with the build for
the two schedules; needs anvil, bb at `barretenberg/cpp/build/bin/bb`, the built labs yarn-project, node 22+; run it in the background,
progress is in `<dir>/e2e.log`):
- The node's wsdb must still hold the start block (`rolling:64`); fine for a 32-slot epoch.
- Unix socket paths stay under 108 bytes (the service's `/tmp/epoch-builder-XXXXXX/b.sock`; the node's cdb socket is
  `os.tmpdir()/cdb-ts-<pid>-...sock`, so keep `TMPDIR` short).
- A killed run can leave `aztec_epoch_fixture.test.ts`, `epoch_builder_driver.ts` and `generated/` in labs' `end-to-end/src/automine`
  (untracked in labs); the script's trap removes them on a normal exit.
- `zisk.sh execute` without `--thin-lto` builds the fat ELF (4 minutes) and gives other steps (the fat ELF: 18,483,744 bytes and 140,201,177 steps on M6a's epoch-32 run; not a reported number).
- Schedules: epoch-32 is `16,15,0,1`; epoch-72 is `4,3,0,2,1,5,0,3,5,2,0,2,3,3,0,3,2,6,0,1,5,2,0,2,3,4,0,2,3,2,0,4`.

Tidy-ups owned by nobody: `aztec-epoch`'s test target has two old clippy errors in `src/state.rs` tests (`needless_update` at line 821,
redundant rebinding at 962); `zisk-stark-verifier` has old warnings; the SP1 guests were not rebuilt after M2b's derives on `Sha256`
state types (the cleanup's SP1 build passed before them).
