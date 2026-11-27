# Contract class logs, bytecode commitments and contract instances: report

Results of `CLASS_LOGS_PLAN.md`, 2026-11-20. The conclusion and the numbers come first. After them
come each milestone, what Part B broke, the contract DB's answers, what changed from the plan and
the risks.

## Status

| Milestone | State |
| --- | --- |
| 1. The functions: payload digest, log hash, decoding, test vector | done |
| 2. Empty bytecode | done (Rust only; C++ differs, see Risks) |
| 3. The contract instance: address derivation and update check | done; every instance of the fixtures and the corpus derives |
| 4. The registry and the channel (Noir) | done; `publish` 138,322 → 5,135 gates |
| 5. The node (TS, C++) | done; unit tests of the changed packages pass |
| 6. The fixture | done; both fixtures regenerated with a class published, deployed and called |
| 7. The checks in the epoch program | done; the channel check and the class check, with the planned rejection tests |
| 8. The guests, measured | done in ZisK; SP1 totals only |
| 9. Report | this file |

All commits are local, on `fc/avm-sim-rs`, none pushed:

| Commit | |
| --- | --- |
| `eed2bd4470` | chore: `sha256_to_field` in the core's hashing; `CONTRACT_CLASS_LOG_HEADER_LENGTH` |
| `af4ca3277d` | feat: the payload digest, the log hash and the payload decoding, with the test vector |
| `ce68bf377a` | feat: the class check as a function |
| `4283a1f3bb` | feat: a call to empty bytecode returns at once |
| `a402f03e1f` | feat: a contract instance's address derivation |
| `844c873790` | feat: the update check, with the updates' preimage from the contract DB |
| `75f8dd1aba` | feat: both checks in `get_contract_instance`, once per address per batch |
| `863b18c9c5` | feat: the epoch program's channel check of every class log against its kernel's hash |
| `2ef94bd4ec` | feat(bb): the commitment is the SHA-256 digest of the canonical packing |
| `d6daa0cfd2` | feat(noir-projects): the class log commits to its payload through its digest; the registry no longer hashes the bytecode |
| `c966317cac` | feat(labs): patch 1, aztec-nr's `emit_contract_class_log` and the benchmarking contract |
| `171b116cb3` | feat(labs): patch 2, TypeScript: commitment, log hash, P2P validator, `fromLog`, archiver, simulator DB |
| `06a5b8c9ff` | chore: the genesis constants, regenerated with the script |
| `c21b988f44` | chore(labs): patch 3, the standard contracts' addresses |
| `ad99409e39` | test: the fixture test publishes, deploys and calls the Child contract |
| `554f9f9d43` | fix: the fixture test fixes the Child deployment's deployer before proving it |
| `f8da877a57` | test: the regenerated epoch fixture |
| `1a6e85a9e2` | feat: the simulator's class check |
| `b29c18c0c4` | test: the epoch program's rejection tests (channel and class) |
| `3c198ecdc2` | test(labs): patch 4, the class and instance publication fixtures |
| `aea2006183` | docs: the guests' READMEs |

**Fixtures.**

- **`testdata/epoch`** (committed): 6 transactions in 2 checkpoints of one block each, 3 private
  and 3 public. The first block holds the transaction that publishes the Child class and deploys
  an instance of it. The second holds a call to `pub_inc_value` on that instance.
- **`corpus/epoch-32`** (not committed): 34 transactions, 17 private and 17 public, the same two
  extra ones included. It was made with `gen_epoch_fixture.sh -s 16,16 -o corpus/epoch-32`.
- **The AVM corpus** (`corpus/*.bin`, not committed): regenerated with `gen_corpus.sh` (the
  default tests, plus `e2e:` `deploy_method.parallel` and `fees/failures`) and
  `gen_cpp_results.mjs`. It holds 54 inputs, against 65 before. The bb-prover tests now fail at
  AVM proving (see below), and two of them stop after their first transaction.
- **`corpus/epoch-72`** is stale. The class check rejects its first transaction, because its
  classes carry Poseidon2 commitments. Regenerate it before using it.

## Conclusion

- **Every contract DB answer the simulator uses is now checked** (table below):
  - a class against its id, through the SHA-256 digest of the payload that published it;
  - an instance against its address, through the address derivation;
  - an instance's current class against its updates, through the update check.
- **Every class log that reaches a blob is checked against its kernel's hash**, in the epoch
  program: the header plus the digest of the payload.
- **The registry's `publish` no longer hashes the bytecode.** It drops from 138,322 to 5,135
  gates (44,798 → 898 ACIR opcodes; Poseidon2 rows 50,400 → 150). The circuit binds the class id
  to a digest it takes as given. Publication must carry a payload with that digest, or the
  transaction is invalid.
- **Publishing a class costs about as much to prove on the client as a private transfer.**
  - The Child deployment, class publication included, took 3.3 s (32-tx run) and 4.9 s (6-tx run).
  - A private transfer took 3.5 to 4.6 s; a public one 2.8 to 3.5 s.
  - There is no "before" number: the fixture only runs on the new code.
- **The checks cost 0.7 M ZisK steps per epoch here, three quarters of it address derivation.**
  - That is 3.9% of the 6-tx epoch and 1.3% of the 34-tx one.
  - Address derivation is 261 k per contract, 2 contracts per epoch. A fixed-base table for G
    would roughly halve it (milestone 3's profile).
  - Decoding a class's bytecode costs twice its class check: 5.5 steps per byte against about
    0.4, plus 21 k per class for the class id. As the plan asked, it is not optimised.
  - The channel check is 25 k per log, 21 k of it the two Poseidon2 permutations of the log hash.
- **The plan's estimate for the SHA-256 of the largest payload was 3 to 4 times too high.** ZisK's
  `SHA256F` precompile makes it about 42 steps per field, conversion included. So the largest log
  (3,018 payload fields) is about 0.15 M steps, against the estimated 0.3 to 0.5 M plus 21 k.
- **Both guests commit the native digest on both fixtures.**
- **What Part B broke, and this plan leaves broken:**
  - AVM proving of real transactions: the AVM circuit still constrains the Poseidon2 bytecode
    hash;
  - the deployed-network pins in `network_compatibility.test.ts`;
  - the pinned Chonk flows that register a class (not re-pinned).

  Details under "What Part B broke".

## Numbers

ZisK steps with `--no-dma`, as in the earlier reports. The default build (fat LTO) gives the
totals; thin-LTO builds give the split. SP1 numbers are executor cycles. Every run's committed
digest equals the native run's.

| Epoch | txs | ZisK steps (fat) | per tx | SP1 cycles | per tx |
| --- | --- | --- | --- | --- | --- |
| `testdata/epoch` | 6 | 18,043,427 | 3,007,238 | 35,040,787 | 5,840,131 |
| `corpus/epoch-32` | 34 | 58,152,481 | 1,710,367 | 104,919,742 | 3,085,875 |

These do not compare one to one with `BLOBS_REPORT.md`, which measured 15.16 M and 59.20 M steps
for 4 and 32 transactions. The transactions are new, two more in each fixture, and the branch has
moved since.

`zisk.sh check` and `sp1.sh check` (the AVM guest on the fixture's first public transaction):
634,766 steps and 1,495,493 cycles. Both public values equal the native guest's summary, and
neither found dependency drift. The first public transaction is not the one the earlier reports
measured.

**The split.** To isolate each check I built temporary variants (thin LTO, `--no-dma`) that skip
one check, or decode twice. I reverted each after measuring. Each variant ran on the host too, so
the witness and the answers it records match it. Thin baselines: 18,155,995 and 58,356,812 steps.

| ZisK steps (thin) | in each epoch | 6 txs | 34 txs | unit cost |
| --- | --- | --- | --- | --- |
| channel check | 1 log, 98 payload fields | 25,142 | 25,262 | 21.1 k for the log hash, ~42 per payload field |
| class check | 2 classes, 18,752 payload bytes | 49,215 | 49,215 | 21.1 k per class id, ~0.38 per payload byte |
| decoding | 18,092 bytecode bytes | 100,383 | 100,386 | ~5.5 per byte |
| address derivation | 2 contracts | 522,732 | 521,786 | ~261 k per contract |
| update check | 3 or 17 retrievals | 13,619 | not measurable | ~4.5 k per retrieval |
| **all** | | **~711 k (3.9%)** | **~762 k (1.3%)** | |

- **Where the numbers come from.**
  - The 21.1 k is two bare Poseidon2 permutations: 10,529 steps each, as `BLOBS_REPORT.md`
    measured. The log hash takes 6 fields and the class id 4, which is two permutations each.
  - The per-field and per-byte costs are what remains.
  - The channel check converts each field to 32 bytes before hashing, which is why it costs more
    per byte than the class check, which hashes the payload bytes directly.
- **The update check on 34 txs** measured −16 k: the variant took more steps than the baseline.
  Removing the call changed code layout elsewhere in the thin build. The "all" row uses
  milestone 3's measurement on the earlier 32-tx fixture instead: 3,846 per retrieval, never
  updated.
- **Each epoch retrieves two classes**, once each through the batch cache: the token (15,092
  bytes, 488-field payload) and Child (3,000 bytes, 98 fields). Per class:

| Class | class check | decoding |
| --- | --- | --- |
| Token, 15,092 bytes | ~27 k | ~84 k |
| Child, 3,000 bytes | ~22 k | ~17 k |
| largest, 3,000-field payload (92,969 bytes) | ~57 k | ~0.52 M |

- **The synthetic largest log** was not run. Its channel check is extrapolated from the measured
  per-field cost: 21.1 k + 3,018 × 42 ≈ 0.15 M steps. In the fixture, a log of another length
  than the kernel's is rejected at once, so it cannot be timed there. A dedicated bench would be
  needed, and SHA-256 cost is linear in the blocks.
- **SP1** has totals only. Each SP1 variant rebuilds all its programs; I did not spend that.
- **Precompile calls** (6-tx profile): 361 `sha256` compressions in the whole epoch. The two
  classes' payloads take 295 and the class log 50; the checkpoint header hashes and versioned
  hashes take the rest.

**The registry and the client.**

| | before | after |
| --- | --- | --- |
| `publish`, circuit size (`bb gates --scheme chonk`) | 138,322 | 5,135 |
| `publish`, ACIR opcodes | 44,798 | 898 |
| benchmarking `emit_contract_class_log`, circuit size | 33,219 | 5,050 |

The digest is computed unconstrained on the client, in `acvm_js` (Node 26, median of 6):

| payload fields | time |
| --- | --- |
| 0 | 21.9 ms (the fixed cost of a 96 KB array) |
| 1,000 | 69.6 ms |
| 3,000 | 164.7 ms |

## Milestone 1: the functions

- `contract_class_log_payload_digest`, `contract_class_log_hash` and `compute_contract_class_id`
  are in `avm-sim-core/src/hashing.rs`; `canonical_bytecode_payload` and
  `decode_bytecode_payload` are in `contracts.rs`.
- The test vector is a 300-byte bytecode, `(7i + 3) mod 256`. It gives the same 11 packed fields,
  digest, log hash and class id in Rust, Noir, TypeScript and C++.
- The decoding follows the plan's rule:
  - the length is `min(declared, 31·(n−1))`;
  - each field after the first gives its low 31 bytes;
  - the top byte, and the bytes after the length, are ignored;
  - an empty payload is empty bytecode.

  Tests cover a length cut short, a declared length as large as a field, and trailing zero fields.

## Milestone 2: empty bytecode

A call to a class with empty bytecode succeeds at once and executes no instruction. It returns
nothing and keeps the gas the call used so far. This is a Rust-side choice; the C++ simulator does
something else (see Risks). Red/green: the test failed without the new branch.

## Milestone 3: the contract instance

- **Address derivation.** The address is the x-coordinate of `h·G + ivpk` on Grumpkin, as C++'s
  `compute_contract_address` computes it, with ivpk checked on the curve. Every instance of the
  fixtures and the corpus derives: 18 and 132 at the time, 2 of them protocol contracts.
- **Update check.**
  - The registry stores the updates' hash at slot `poseidon2(DOM_SEP__PUBLIC_STORAGE_MAP_SLOT,
    UPDATED_CLASS_IDS_SLOT, address) + 3`.
  - A zero hash means no update, so the current class must be the original one.
  - Otherwise the contract DB gives the preimage `(metadata, pre, post)`, which must hash to it.
    The current class is `pre` before the timestamp in the metadata's low 32 bits and `post` from
    it on; a zero stands for the original class.
  - The corpus's one updated contract (`avm_contract_updates`) passes, through the preimage.
- **Both in `get_contract_instance`, once per address per batch.** For the epoch, a batch is the
  epoch.
- The update check's read was already in the hints, so this did not wait for the fixture.

## Milestone 4: the registry and the channel

- **`types/src/hash.nr`:**
  - `compute_contract_class_log_payload_digest` (unconstrained, `sha256_var` over 32 bytes per
    field);
  - `compute_contract_class_log_hash(header, digest)`, the Poseidon2 of the 6 fields;
  - `compute_contract_class_log_hash_from_fields` for tests.

  The digest lives in `types` rather than `aztec_sublib`, because `aztec_sublib` can import only
  `protocol_types`, not `sha256`.
- **`aztec_sublib`'s `emit_contract_class_log(header, payload, payload_length, payload_digest)`**
  constrains only the log hash and `length = 5 + payload_length ≤ CONTRACT_CLASS_LOG_SIZE_IN_FIELDS`.
  The oracle call is unchanged, so the PXE needs no change.
- **The registry's `publish`:**
  - it loads the bytecode capsule, computes the payload length and the digest unconstrained, and
    asserts the digest equals its `public_bytecode_commitment` argument. That assertion proves
    nothing; it makes a wrong commitment fail in the wallet's simulation;
  - it derives the class id from the argument, pushes it as a nullifier, and emits the log;
  - `validate_bytecode.nr` and its 8 tests are gone;
  - `publish` is `pub(crate)` so the new constrained tests can call it with mocked oracles. They
    check that a wrong commitment fails, and that the log, the nullifier and the class id are tied
    together.
- **Bytecode:**
  - the private kernels, the new tx base circuits and the Chonk wrappers have the same ACIR as
    before (61 artifacts compared);
  - among the old rollup circuits, only `rollup_tx_base_{private,public}` and their `_simulated`
    variants changed; the other 19 are byte-identical.
- aztec-nr and the benchmarking contract follow the same interface (labs patch 1).

## Milestone 5: the node

- **TypeScript** (labs patch 2):
  - `computePublicBytecodeCommitment` is now synchronous: the digest of `bufferAsFields(bytecode)`
    with no padding;
  - `ContractClassLog.hash(emittedLength)` hashes the header and the digest of the payload;
  - the P2P validator checks each class log's fields against the kernel's hash and length, and
    that the fields after the length are zero;
  - `ContractClassPublishedEvent.fromLog` parses every log, cutting a declared length above the
    published bytes. It keeps the digest of the payload as published, and the archiver stores
    that as the class's commitment;
  - the simulator's contract DB takes it from there.
- **TS tests the plan asked for:**
  - the test vector;
  - the validator accepts a correct log and rejects a changed payload field, a changed header
    field, a wrong length, a length shorter than the header or longer than the log, and non-zero
    fields after the length;
  - `fromLog` on a declared length above the published bytes, and on a non-canonical payload;
  - `tx_effect.test.ts` now builds a 7-field class log and pins the same leaves and root as Noir's
    `tx_effect.nr`.
- **C++** (`2ef94bd4ec`):
  - `aztec::compute_public_bytecode_commitment` is the SHA-256 digest of the canonical packing,
    with a new `aztec_tests` binary;
  - vm2 keeps its own Poseidon2 bytecode hash (`compute_avm_bytecode_commitment`) for the AVM
    circuit, its tests and the fuzzer;
  - hint collection no longer asserts Poseidon2(bytecode) against the class's commitment;
  - all 1,801 `vm2_tests` pass.
- **The genesis constants**, regenerated with the script (`--fixtures`): the roots in
  `constants.nr`, both C++ seed vectors and the six L1 checkpoint fixtures.
- **The standard contracts.** Their class ids moved with the commitment, so their addresses
  moved. The generator rewrote `standard_contract_data.ts` and aztec-nr's
  `standard_addresses.nr` (labs patch 3). I recompiled the labs contracts against them, with the
  pinned standard-contract artifacts unchanged. I did not run `pin-standard-build`. This moves the
  standard contracts' canonical addresses: it is a redeploy, a human decision.
- **Unit tests that pass:**

| Suite | Result |
| --- | --- |
| stdlib | 1,374 passed |
| protocol-contracts | 10 passed |
| noir-protocol-circuits-types | 16 passed |
| p2p tx validators | 191 passed |
| simulator (contract DB, public processor) | 26 passed |
| archiver (each of 25 files on its own) | 824 passed |
| world-state `testing.test.ts` | 7 passed |
| aztec `deploy.test.ts` | 3 passed |
| e2e `contract_class_registration.test.ts` | 51 passed |

## Milestone 6: the fixture

- The fixture test (`scripts/epoch_fixture.test.ts`) proves `ChildContract.deploy` in the first
  block with transactions. That one transaction publishes the class and deploys the instance.
  The test proves `pub_inc_value(1)` in the next block, and records each class log's fields up to
  its emitted length.
- It needed the deployer fixed at construction (`deployer: accounts[0]`). Without it, aztec.js
  cannot compute the address before the first send (`554f9f9d43`).
- The host converts the hinted bytecode to its canonical payload (`HintedContractDb`), so the
  classes the guest gets carry the payload, not the bytecode.

## Milestone 7: the checks in the epoch program

- **The channel check** (`state.rs::class_log`):
  - a log of length 5 to `CONTRACT_CLASS_LOG_SIZE_IN_FIELDS`;
  - a hint of exactly that many fields;
  - the Poseidon2 of the header and the payload's digest equals the kernel's log hash.

  It landed before the fixture, with synthetic tests.
- **The class check** (`1a6e85a9e2`). `ContractDb::get_contract_class` returns a
  `PublishedContractClass` (artifact hash, private functions root, payload). The simulator checks
  it and decodes the bytecode, once per class per batch. `get_bytecode_commitment` and the
  Poseidon2 commitment are gone from the simulator. The guest and epoch format versions went up.
- **Tests (`avm-sim-tests/tests/epoch.rs`):**
  - both fixtures run;
  - the blocks, the blob fields and the checkpoint headers equal the node's (34 txs with
    `AVM_SIM_EPOCH_FIXTURE`);
  - rejected: one changed payload field, one changed header field (both not the kernel's), a hint
    one field short or long (another length), and a log without its hint;
  - rejected: a payload changed in one byte, for the class the fixture publishes and for the
    token's. The test records every public transaction's answers again, in order, with the change
    in the transaction that first retrieves the class. A control run with no change gives the
    fixture's own outcome;
  - the call to the class published in the epoch is in a later block than the publication. Its
    simulation equals the C++ result and the node's public inputs, and does not revert.
- `hashing.rs` checks every bytecode commitment hint of the fixtures and the corpus against the
  digest of the canonical payload.

## Milestone 8: the guests, measured

See Numbers. `zisk.sh check`, `sp1.sh check` and the epoch program in both guests on both fixtures
all commit the native results. The guest READMEs now say the guests check the contracts they run,
not the world state (`aea2006183`).

## What Part B broke

- **AVM proving of real transactions.**
  - `bc_hashing.pil` constrains Poseidon2(bytecode) to equal the bytecode id. The id is now the
    class's SHA-256 commitment, so `avm_prove` and `avm_check_circuit` fail on node inputs.
  - In the corpus run, all 12 bb-prover AVM tests failed. bb aborts with SIGABRT, or segfaults
    (exit 139) in `avm_bulk`. I did not look into the segfault.
  - Any e2e run with real AVM proofs fails the same way. The C++ agent asked whether these tests
    should be disabled or deleted; that is for you to decide.
- **The old rollup path.**
  - `validate_contract_class_logs` is deleted from the private and public tx base circuits, with
    its 8 tests. They no longer check class log fields; the epoch program does.
  - Their VKs and the VK tree root changed.
  - `tx_effect.nr`'s field-based hashing functions are unconstrained now (test-only).
- **`aztec/src/network_compatibility.test.ts`:** 4 failures, left as they are, as the plan says:
  - the VK tree root;
  - the protocol contracts hash;
  - the testnet and mainnet genesis archive roots.
- **The pinned Chonk flows** `*deploy_tokenContract_with_registration*` hold the old registry's
  `publish` circuit. They are self-contained, so they should still check, but I did not run
  `chonk_inputs.sh check`. A re-capture would change them, and needs `chonk_inputs.sh update`,
  which I did not run.
- **The standard contracts' addresses**, above.
- **The archiver's full suite in one jest process** stops silently after 4 files, with no
  summary. Every one of its 25 files passes on its own. The TS agent saw the same crash with
  parallel workers (`free(): invalid pointer`). I did not establish whether it predates these
  changes.
- **`minimal_tx.testdata.bin`** predates `DOM_SEP__CONTRACT_ADDRESS_V3`, so its instance cannot
  derive. Simulation tests moved to the epoch fixture's public transactions with committed C++
  results; `minimal_tx` is only decoded now.

## The contract DB's answers

| Answer | What it gives | What checks it |
| --- | --- | --- |
| `get_contract_instance(address)` | the instance, or none | The instance must derive the address (for a protocol contract, its derived address), once per address per batch. Whether it exists follows the deployment nullifier, a nullifier-tree read; an instance missing while the nullifier exists stops the simulation. Its current class must be the one its updates give at the block's timestamp. |
| `get_contract_update_preimage(address)` | `(metadata, pre, post)`, asked only when the update hash is not zero | Must hash to the update hash read from the public data tree. |
| `get_contract_class(class_id)` | artifact hash, private functions root, payload as published | The id must derive from the artifact hash, the private functions root and the payload's SHA-256 digest. The payload must be whole fields and fit a class log. The bytecode is decoded from it. Once per class per batch. |
| `add_contracts`, `create_checkpoint`, `commit_checkpoint`, `revert_checkpoint` | nothing | Nothing to check: what they add is checked when it is retrieved. |
| `get_bytecode_commitment` | removed | The commitment is computed from the payload. |

- **Nothing the contract DB gives is left unchecked.**
- **World-state reads** (the deployment nullifier, the update hash) are checked against the
  trees' roots in the epoch program; the single-transaction guest trusts them, as before.
- **The class's publication** (its nullifier) is not read: the simulator relies on the class id
  the instance carries.

## What changed from the plan

- **Commit order.**
  - C++ (`2ef94bd4ec`) landed before Noir; the labs patches, the genesis constants and the
    standard contracts followed.
  - The channel check came before the fixture, with synthetic tests.
  - The regenerated fixture came before the class check: code without the class check runs it
    unchanged, and its commitment test moved to SHA-256 in the same commit. The class check and
    the rejection tests that need it followed.
- **`DOM_SEP__PUBLIC_BYTECODE` stays.** `bc_hashing.pil` and vm2's Poseidon2 hash use it.
  `constants_tests.nr` still says it is bit-packed "in `compute_public_bytecode_commitment`",
  which no longer exists in Noir.
- **The class log hash has no domain separator.** None of the existing log separators fits; the
  Noir agent left it open.
- **M8:** the largest log is extrapolated, not run; SP1 has totals only; the update check on
  34 txs could not be isolated.
- **Building.**
  - I built only what the work needed: fnd's `stage_packages`, labs' `noir-contracts` and the
    yarn-project `compile_all`. `make labs-yarn-project` would have rebuilt bb's wasm through
    `bb-ts`.
  - The wasm build dirs had a stale `-DBB_NO_EXCEPTIONS` in their CMake cache, from before the
    wasm preset dropped it. I cleared it locally; nothing tracked changed.
- **The genesis script's `--fixtures` step** failed at first. `remake-constants` rewrites labs'
  `constants.gen.ts`, but the L1 publisher test imports the compiled `dest`, which still had the
  old genesis archive root. So the rollup was deployed with the old root and rejected every
  proposal. Recompiling the constants package fixed it. The script could compile that package
  itself.

## Risks, as they stand

- **A non-canonical payload.**
  - The node takes a class's commitment from the payload as published. The host gives the guest
    the canonical packing of the hinted bytecode.
  - A class published with a non-canonical payload (bytes after the declared length, a top byte
    set, a declared length cut short) is valid for the node. The guest rejects it, so the epoch
    cannot be proven.
  - That is a liveness problem, not a soundness one. The fix is for the hints to carry the payload
    as published.
  - **Open, deferred to a later look.** Nothing in this plan changes it. Where it sits:
    - the node: `ContractClassPublishedEvent.fromLog` keeps the digest of the payload as published,
      and the archiver stores it as the class's commitment
      (`labs/yarn-project/archiver/src/modules/data_store_updater.ts`). The protocol-contracts test
      "gives a class published with a non-canonical payload the digest of the payload as published"
      pins that behaviour;
    - the hints: the AVM hints carry each class's decoded `packed_bytecode`, not its payload, both
      from C++ hint collection and in `AvmContractClassHint`;
    - the host: `HintedContractDb::get_contract_class`
      (`avm-simulator-rs/crates/avm-sim-core/src/hinted_db.rs`) repacks that bytecode with
      `canonical_bytecode_payload`, and the class check then derives another class id;
    - no fixture or corpus input has a non-canonical payload, so no test exercises the mismatch
      end to end.
- **Empty bytecode differs between Rust and C++.** Rust returns success at once. A class with
  empty bytecode can be published (its payload is the single field `[0]`), so the two simulators
  can disagree on such a call.
- **The AVM circuit still uses Poseidon2 for the bytecode.** Until it is changed or removed, real
  transactions cannot be AVM-proven.
- **The client trusts its own digest.** The registry's assertion only catches a wallet's
  mistakes. A transaction with a wrong digest is invalid, and is rejected by the P2P validator and
  by the epoch program's channel check.
- **Address derivation dominates the new cost.** At 261 k steps per contract, an epoch calling
  many distinct contracts pays it once for each. A fixed-base table for G is the obvious next
  step.
