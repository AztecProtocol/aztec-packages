Written for: the user, who owns this work.

# The e2e full prover test through the epoch builder and ZisK's emulator: report

## Summary

**What runs.** `aztec-rs/scripts/zisk_e2e.sh [--fake-proofs]` runs labs' `full.test.ts` through the real epoch proving pipeline, locally:
- the prover node feeds the epoch's checkpoints and transactions to the live epoch builder (Rust, over IPC, reading the node's world state and contract database);
- the builder re-executes the blocks, checks them against L1's headers, verifies every transaction's Chonk proof and writes the epoch program's input;
- a broker job runs the thin-LTO `chonk-epoch` guest on that input in ZisK's emulator (`ziskemu`), fails if the run fails, and returns a fake proof;
- before submitting, the session checks the program's digest against `rollup.getEpochOutputDigest`; L1's mock verifier then accepts the proof and the proven checkpoint advances.

Both modes deploy the mock verifier and prove client-side with real proofs; `--fake-proofs` only stops the node from verifying them. Both passed on the first run (4 tests each). It needs `ziskemu`, bb, anvil and the built labs tree.

**Measured** (epoch 1 of the test: 2 checkpoints of 1 block each, 2 transactions; one private, one public):

| | real proofs | fake proofs |
|---|---|---|
| whole test | 196.0 s | 149.9 s |
| client proof per tx | 5.8 s and 7.3 s | 3.3 s and 4.2 s |
| builder `AddBlock` / `EndCheckpoint` / `Finish` | 95 and 20 ms / 129 and 108 ms / 1.10 s | 84 and 17 ms / 132 and 67 ms / 1.05 s |
| input | 19,110,112 bytes | 19,110,112 bytes |
| emulator | 56.8 M steps, 7.6 s | 56.8 M steps, 7.2 s |
| job, input to result | 9.8 s | 9.8 s |

Timings on this host swing by up to 40% between runs. Details, and the log paths, are in section T7.

**Answers.**
- Empty checkpoints: not made by this network after setup (`minTxsPerBlock` is 1, so the sequencer waits for transactions). Only setup's epoch 0 has them, and the builder never proves it (mock prover, transactions without client proofs). An empty block is covered by the fixture generator's offline runs; an all-empty epoch end to end was not run.
- Multi-block checkpoints: not seen live. Each checkpoint had one block. A block with two transactions went through the builder and the guest. Two attempts to force two blocks into one checkpoint failed (`setConfig` does not change the block limit of a running sequencer).

**What is left.**
- The other prover tests through the builder (`multi_proof`, `proof_fails`, `single-node/proving/*`): they need real client proofs, proven ahead and in parallel, and partial sessions need `Finish` up to a checkpoint.
- CI: `ziskemu`, the guest ELF and the builder binary in the image or as artifacts.
- A live multi-block checkpoint test (set the block limit when the node is created) and an all-empty epoch.
- On hold (decision 8): `submitEpochRootProof` with the real verifier and a recorded proof.
- Later: a real ZisK prover instead of `ZiskExecuteProver`, `ZiskEpochVerifier` deployed with the keys of the exact ELF proven (the program key changes with fat or thin LTO and with DMA; `epoch_program_keys.json` is stale), and the builder's open items (request concurrency, batched pairing checks per block, proposed blocks from p2p).
- Gotchas: after a successful proof the builder epoch is released, so a second session over the same epoch ends `stopped` and nothing re-feeds it (fine for one full session per epoch); the prefetch of transactions does nothing for an epoch's first checkpoint; the standalone agent needs `PROVER_PROOF_STORE` (the inline store's 1 MB body limit over HTTP).



## T1: L1's real verifier accepts the pod's proof of the epoch program

Result: `ZiskEpochVerifier.verify(proofBytes, [digest])` with the real `PilfflonkVerifier` returns true for the epoch-32 proof. No deviation from the plan.

- **Fixture** `l1-contracts/test/fixtures/zisk_epoch_pilfflonk.json` (read permission added in `foundry.toml`): the proof exported with `cargo-zisk-dev export-solidity-calldata -p <proof> -o <json>` (ZisK 1.4.0-alpha). Keys `programVK`, `rootCVadcopFinal`, `publicValues`, `proofBytes` (6,752 bytes, 211 words), plus `digest` and `source`.
  - `programVK` = `0xb1a77f34...0a6be`; `rootCVadcopFinal` equals the vendor sample's.
  - `digest` = `0x242d29d994c4e66f42ddb3fb57d95dba0fe8324c9fed6f18c861d8c56aeb8dcf`, decoded from the public values with the adapter's layout (4 bytes at offset 8i for i in 0..7; the other bytes of the 512 are zero, asserted when decoding). It was not compared with an independently computed digest of the epoch-32 input: the test checks that the adapter's encoding of it reproduces the exported public values.
- **Tests** `l1-contracts/test/verifiers/ziskEpochProof.t.sol` (6 tests): accepts the proof; adapter's public values equal the exported ones; `rootCVadcopFinal` equals the sample's; rejects 5 single-byte changes of the proof, 3 other digests (last bit, first bit, zero) and a program key with one bit flipped.
- **Gas** of `verify` on the epoch proof: 279,184 execution gas (vendor sample through `verify`: 276,877). Calldata is the same size as the sample's (6,752-byte proof, `verify` call 6,916 bytes, 108,412 gas EIP-2028).
- **Checks:** `forge test --match-path 'test/verifiers/ziskEpoch*.t.sol'`: 21 passed (6 new, 15 in `ziskEpochVerifier.t.sol`).
- Note for later tasks: this proof's program key belongs to the fat-LTO `chonk-epoch-default.elf` at `f9586cc954`. Any thin-LTO or later ELF has another `programVK`.

## T2: The builder client in labs

Done. Outer commit `b91cbee29f`; labs patches `0017` (prover-node module) and `0018` (simulator export), labs commits `b85d8f99`, `b4771190`.

- **Module:** `labs/yarn-project/prover-node/src/epoch-builder/`, subpath `@aztec-labs/prover-node/epoch-builder` (`dest/epoch-builder/index.js`).
  - Exports: `EpochBuilderService` (`start(binary, socket, log?)`, `stop()`, `.api`), `AsyncApi`, `blockHeader`, `checkpointHeader`, `txMessage`, `field`, and the wire types as `type wire` (`wire.BlockHeader`, `wire.EpochBuilderFinishResponse`, ...).
  - Files: `messages.ts`, `service.ts`, `index.ts`, and `generated/` (committed; regenerate with `aztec-rs/scripts/gen_epoch_builder_client.sh`, whose default output is now that directory; named in `service.ts`'s jsdoc). `generated/` is in `labs/yarn-project/.prettierignore`.
- **Package changes:** `prover-node/package.json` gets `@aztec-foundation/ipc-runtime` (`0.1.0-dummy`) and `msgpackr`; `yarn.lock` edited to match (two lines).
- **Simulator:** `@aztec-labs/simulator/server` now exports `CdbIpcServer`.
- **aztec-rs:** `scripts/epoch_builder_driver.ts` keeps `buildEpoch` and its types and imports the rest from the prover node; `gen_epoch_fixture.sh` no longer builds or copies `generated/`; `epoch_fixture.test.ts` imports `EpochBuilderService` and `CdbIpcServer` from the packages. `aztec-rs/.gitignore` lost its `/scripts/generated` line.
- **Deviation:** `ipc-codegen/src/typescript_codegen.ts` now emits type-only imports (`type X`) of the schema's types in `async.ts`/`sync.ts`. Without it the client fails labs' `verbatimModuleSyntax` (TS1484). Other already-generated clients (bb.js-api, bb-avm-sim, echo_example) were not regenerated; they will pick the change up on their next regeneration.
- **Checks:** labs `yarn build` emits prover-node and simulator with no errors in them; the only errors are 6 existing ones in `noir-protocol-circuits-types/src/conversion/common.ts` and `ivc-integration/src/witgen.ts` (`VerificationKey` generic arity, stale generated circuit types; not in this diff). Format passes for both packages; lint passes for `simulator`, and for `prover-node` reports 3 existing unused-import errors in `src/job/checkpoint-prover.test.ts` (not touched here; T5's area or a leftover of patch 0016). `gen_epoch_fixture.sh -o <scratch>` with the default schedule passed in 223 s (3 blocks, 10 txs, 19,971,912-byte input, digest c1cc88ac95e9...); output deleted.

## T3: EpochInputFeeder

Done. Outer commit `94bf1a64da`; labs patch `0019`, labs commit `a73599b1`. Files in `labs/yarn-project/prover-node/src/epoch-builder/`: `feeder.ts`, `feeder.test.ts` (18 tests, pass), and `index.ts` now also `export *`s `feeder.js` (so everything below is importable from `@aztec-labs/prover-node/epoch-builder`). Format passes; lint passes for my files (only the 3 known `checkpoint-prover.test.ts` errors remain); labs `yarn build` shows only the 6 known errors. Not wired into the node.

**Constructor.** `new EpochInputFeeder(config, deps)`:
- `config`: `{ binary: string; cdbForkId?: number }` (fork key default `1 << 30`).
- `deps`: `{ worldState: Pick<WorldStateSynchronizer, 'getCommitted' | 'syncImmediate'>, contractDataSource: ContractDataSource, l1Constants: Pick<L1RollupConstants, 'epochDuration'>, log?: Logger, factories? }`. `factories` replaces the builder process and the cdb server (tests only).
- `start()` reads the wsdb path from `worldState.getCommitted().getIpcPath()`, makes a short scratch dir (`os.tmpdir()/eb-XXXXXX`, socket `b.sock`, also the epoch `workDir`), hosts `CdbIpcServer` + `PublicContractsDB(contractDataSource)` under the fork key, and spawns the binary. `stop()` aborts all open epochs, stops the process and cdb server, removes the scratch dir. `requestLogPath` and `recordSeedPath` are not set.

**Methods.**
- `addCheckpoint(input: EpochFeederCheckpoint, txs: Iterable<Tx>): Promise<void>`. `EpochFeederCheckpoint` = `Pick<CheckpointProverArgs, 'checkpoint' | 'epochNumber' | 'previousBlockHeader' | 'l1ToL2Messages' | 'previousInboxRollingHash'>`, so a `CheckpointProver`'s args fit. `txs` are matched to blocks by tx hash (any order); a hash in a block's `txEffects` that is not supplied rejects with a plain `Error` ("was not supplied") before anything is sent.
  - Resolves when `EndCheckpoint` succeeded (builder headers matched L1's). Resolves at once if the same checkpoint (number and archive root) is already fed. A different checkpoint with a fed or waiting number rejects with `CheckpointConflictError` (prune first).
  - A checkpoint is fed only after its predecessor: it waits (without blocking other work) until the last fed checkpoint has number-1 and an archive root equal to its `header.lastArchiveRoot`. The first checkpoint of an epoch is the one whose `previousBlockHeader` is block 0 or in an earlier epoch (by slot); it opens the epoch after `worldState.syncImmediate(startBlock)` (block number only, no hash).
  - Messages are sliced per block from the blocks' L1-to-L2 leaf counts (a local copy of `CheckpointProver.sliceMessagesPerBlock`, which is private; T4 can delete the original with the TS re-execution). A message count that does not match rejects before any request.
  - Rejections: the builder's `EpochBuilderError` for a header mismatch (the epoch is rolled back to its last good checkpoint, or aborted if it has none, so feeding it again works); `MissingContractError` and `StartBlockHistoryError` (epoch aborted); `EpochAbortedError` (epoch aborted while the checkpoint waited or was fed).
- `addTxs(epoch, txs: Iterable<Tx>): Promise<void>`: best-effort `AddTx` prefetch. Does nothing if the epoch is not open in the builder yet (the epoch opens with its first `addCheckpoint`), so prefetch only helps from the second checkpoint of an epoch on; a failing `AddTx` is logged and ignored.
- `finish(epoch, expected: {number, archive: {root}}[], outPath): Promise<EpochInput>`: `expected` can be `Checkpoint[]`. Runs on the epoch's queue, so after the checkpoints already fed or in flight. If the epoch is not open, was aborted, or holds anything but exactly `expected` (numbers and archive roots, in order), throws `StaleEpochSessionError` (has `retryable = true`). Otherwise sends `Finish` without `close` and returns `{ outPath, inputBytes: number, sha256: Buffer, digest: Buffer, txCount }`. The epoch stays open and can finish again.
- `abort(epoch)`: sends `AbortEpoch`; the epoch must be released this way after its proof is done (nothing else closes it). No-op if not open.
- `prune(lastKeptBlock: BlockNumber)`: for the node's `cancelAndRemoveAboveBlock` event. Waiting checkpoints starting above it reject with `EpochAbortedError`. For an open epoch: `Rollback` to the last block of the last checkpoint wholly at or below `lastKeptBlock`; `AbortEpoch` if no checkpoint is kept or `lastKeptBlock` is below the epoch's start block (the builder refuses a rollback below the first block, so "nothing kept" must abort).
- `expire(expiredEpoch)`: `AbortEpoch` for every epoch `<= expiredEpoch` (matches `CheckpointStore.reapExpired`).

**Errors** (all exported): `StaleEpochSessionError`, `EpochAbortedError`, `StartBlockHistoryError`, `MissingContractError`, `CheckpointConflictError`. `StartBlockHistoryError` and `MissingContractError` are recognized by the builder's error text (`cannot read the world state at the epoch's start block`, `world state database failed a read`, `contract database was asked for`); a wording change in `aztec-epoch-service/src/live.rs` breaks the mapping.

**Gotchas for T4/T6.**
- Registering an epoch's checkpoints again after any abort starts a fresh builder run (new `epochId`); callers whose `addCheckpoint` rejected with `EpochAbortedError` must re-register. Nothing retries inside the feeder.
- Starting a third epoch while two are held aborts the oldest held one (by epoch number), so a still-open older epoch's later `finish` throws `StaleEpochSessionError`. Release epochs with `abort` once done to avoid this.
- The caller must call `prune` on reorgs before registering the replacement checkpoint, as the store already does.
- `proverId` in the constants is the first checkpoint's `header.coinbase`, as in the driver; the protocol contracts hash is `ProtocolContractsList.hash()` (the driver preferred a tx's `constants.protocolContractsHash` when it had one).
- The cdb fork is registered with the current wall-clock timestamp (the builder ignores it).
- The fake builder in the tests enforces: epoch ids unique, at most two open, request order, poisoning until `Rollback`, rollback below the first block refused. It does not run the real service; the first real run is T6's.

## T5: the proving job and the emulator prover

Labs commit `1080c2c` (in the T5 worktree `.claude/worktrees/agent-a0c5c670f2fffb78a/labs`, on top of the use-local marker `b5fec45`; not exported). Touches `stdlib`, `prover-client`, `foundation` (env var names), `aztec` (standalone agent config) and `CHANGELOG-OPERATORS.md`. No prover-node change.

- **Job type:** `ProvingRequestType.EPOCH_ZKVM_PROOF` (`stdlib/src/proofs/proving_request_type.ts`).
  - Classes in `stdlib/src/proofs/epoch_zkvm_job.ts`: `EpochZkvmProofInputs { input: Buffer; expectedDigest: Buffer32 }` and `EpochZkvmProofResult { proof: Buffer; digest: Buffer32; steps: number }`, both with `toBuffer`/`fromBuffer`/`schema`. Registered in `stdlib/src/interfaces/proving-job.ts` (`ProvingJobInputs`, `ProvingJobResult`, the two maps, `getProvingJobInputClassFor`).
  - `ServerCircuitProver.proveEpochZkvm(inputs, signal?, epochNumber?)`. T3 calls it as `BrokerCircuitProverFacade.proveEpochZkvm(inputs, signal, epochNumber)` (`prover-client/src/proving_broker/broker_prover_facade.ts`); the job id hashes the input, so the same input and epoch is one job. The job controller (`proving_job_controller.ts`) dispatches to the agent's prover.
- **Emulator prover:** `prover-client/src/zkvm/zisk_execute_prover.ts`, class `ZiskExecuteProver(elfPath, ziskemuPath?)`, plus `UnconfiguredZkvmProver` (rejects with what to set) and `createZkvmProver(config)`. `buildServerCircuitProver` returns `createZkvmProver(config)`. Exported from `@aztec-labs/prover-client`.
  - Runs `ziskemu -e <elf> -i <tmp input> -o <tmp outputs.bin> -m`; steps come from the `steps=<n>` metrics output. Abort kills it (SIGKILL) and rejects with `AbortError`. Failures are `ProvingError` with retry false (no broker retries): non-zero exit (with the end of the output), outputs not 256 bytes, first 32 bytes not `expectedDigest`, non-zero trailing bytes, no step count.
  - Returns a fake proof of 6,752 zero bytes, the digest and the steps. Mock prover: `MockProver` in `prover-client/src/test/mock_prover.ts` now returns a fake result for the expected digest.
- **Config:** `ZISK_EPOCH_ELF` (`ziskEpochElf`) and `ZISKEMU` (`ziskemuPath`, default `ziskemu` on the PATH); `prover-client/src/zkvm/config.ts`, part of `ProverClientUserConfig` and `proverClientConfigMappings`, so the prover node and the local agents read them; `start_prover_agent.ts` reads them for a standalone agent. Env var names added to `foundation/src/config/env_var.ts`.
- **Tests (13 pass, 1 skipped):** `zkvm/zisk_execute_prover.test.ts` (stand-in `ziskemu` script: success, emulator failure, wrong digest, non-zero trailing output, wrong size, no steps, cannot start, abort kills the process, already aborted; plus the real run); `proving_broker/epoch_zkvm_job.test.ts` (enqueue and complete through broker, agent and facade; reject; abort then re-enqueue). The real-run test is skipped unless `ZISK_EPOCH_ELF`, `ZISK_EPOCH_INPUT` (`.../input.bin`, with `input.out` next to it) exist; `ZISKEMU` must point at `~/.zisk/bin/ziskemu` (not on the PATH here). Format and lint pass for the touched packages (the `aztec` package lint/tsc errors are the missing `noir-contracts.js` in this worktree, unrelated).
- **Real run** (thin-LTO `chonk-epoch` ELF `aztec-rs/zisk/program/target/chonk-epoch-default-thin-lto.elf`, `aztec-rs/corpus/epoch-32-sha256/input.bin`, `systemd-run` 32 CPUs / 50 GB): digest matched `input.out`; **145,327,096 steps, 19.1 s** wall (whole `proveEpochZkvm`, including writing the input and loading the ELF).
- **Inline proof store with the 23 MB input: it copes in process.** URI of 32.7 M characters (base64 inside JSON, then percent-encoded); 0.4 s to encode, 0.25 s to decode, 0.7 s and ~590 MB RSS through broker, agent and facade (random 23,059,872-byte input, in-process `TestBroker`). Caveats for T6/T7: (1) the facade only keeps the URI when a failed-proof store is configured; the broker keeps it for the job's life, in memory or in its database; (2) a broker that agents reach over HTTP RPC has a 1 MB default body limit (`foundation/src/json-rpc/server/safe_json_rpc_server.ts`), so a standalone agent needs `PROVER_PROOF_STORE`, not the inline default. The e2e test (local broker and agents in the node process) is not affected.
- **Deviation:** the abort-then-re-enqueue broker test asserts that the re-enqueued job completes, not that the agent reruns the handler: when the same job id is revived the agent keeps running the first execution and reports its result.

## TB: bb's Chonk transcript defaults to SHA-256

Commits: `a2cb3bbfa7` feat(bb)! (barretenberg + bb.js comment), `f66a01662b` refactor(aztec-rs)! (removals).

bb (`barretenberg/cpp/src/barretenberg`):
- `transcript/transcript.hpp`: `chonk_transcript_oracle()` returns SHA-256 when `BB_CHONK_TRANSCRIPT` is unset or `sha256`, Keccak-256 for `keccak`, and aborts on any other value. New `BaseTranscript::get_oracle()`.
- Poseidon2 is now an explicit choice in code: `Chonk::transcript_oracle` (member, defaults to `chonk_transcript_oracle()`) and `ChonkVerifier(vk_and_hash, oracle)` (native default `chonk_transcript_oracle()`; the in-circuit verifier ignores it). `ECCVMProver` takes the TripleIPA oracle from the shared transcript; `ECCVMVerifier::DeferredTripleIpaOpening` carries an `oracle` field (default Poseidon2, set from the transcript by the Chonk and Goblin verifiers).
- Tests that prove natively and verify in-circuit set `TranscriptOracle::HASH_FUNCTION`: `chonk_verifier.test.cpp`, `chonk_transcript_invariants.test.cpp` (the recursive test), `chonk_recursion_constraints.test.cpp`. No other test needed it.
- `ts/bb.js/src/backends/node/index.ts`: doc comment only; `keccak` still passes through.

aztec-rs: `testdata/chonk` (Poseidon2) and `testdata/chonk-keccak` removed; `chonk.rs` and `triple_ipa.rs` test only `testdata/chonk-sha256` (the negative check that the Poseidon2 oracle rejects them stays); Keccak oracle variant, its stats counter, `host::oracle_from_env` and the CLI `--transcript` options removed; the CLI uses `PROGRAM_ORACLE`; scripts and comments updated (`gen_epoch_fixture.sh` and `gen_chonk_vectors.sh` no longer set the variable). `Oracle::Poseidon2` stays because `aztec-ipa` and `aztec-ipa-prover` use it for the IPA's own transcript. The `oracle` parameters of the Chonk verifier API are kept (removing them would change the guest sources). The guests were not rebuilt (comment-only edits in `sp1/program/src/bin/chonk.rs`, `zisk/program/src/bin/chonk.rs`). `chonk-epoch.rs` mentions Keccak only for the output digest, left as is.

Checks (all pass): transcript_tests; chonk_tests (ChonkRecursionTests, ChonkTranscriptInvariantTests, batch verifier, prove/proof filters); dsl_tests ChonkRecursion and MockVerifierInputs (16); eccvm_tests prove/verify/IPA (8); goblin_tests (89); `BB_CHONK_TRANSCRIPT=foo` fails a verify test, `=keccak` passes the accumulation test. aztec-rs `cargo test --release`: aztec-tests chonk (9), triple_ipa (5), aztec-chonk lib with host,stats (23); `cargo check --workspace --all-targets` clean. Not run: bbapi_tests, api_tests, bb.js tests.

bb.js: no rebuild is needed for type-checking (no API or schema change). The runtime artifacts need a rebuild to pick up the new default: the native `bb` binary and the WASM module (labs uses the WASM backend in `txe/src/worker.ts`, `cli-wallet/src/bin/index.ts`, `end-to-end/src/test-wallet/wallet_worker_script.ts`; `BB_CHONK_TRANSCRIPT` is passed through to the WASM environ only when set).

Stored proofs: no stored Chonk proofs found in barretenberg or labs (the pinned flows are inputs; labs tests generate proofs at run time with the same default on both sides). Not stored, but would now fail: anything that feeds a bb-made Chonk proof to a circuit that verifies it in-circuit (the rollup tx-base circuits in labs: e2e prover full, `ivc-integration` rollup_ivc_integration), unless the prover is given Poseidon2. That is not selectable through the environment any more; only through `Chonk::transcript_oracle` in code.

## T4: The prover node uses the feeder

Done. Outer commit `c6f194a484`; labs patch `0020`, labs commit `276a8b28`. Not run: `src/job/epoch-session.test.ts` hangs at load, with or without my diff (checked with the diff stashed; no output in 90 s). Every other prover-node test file passes (`checkpoint-prover` 24 tests, `checkpoint-store`, `prover-node`, `session-manager`, `config`, `feeder`, and the rest). Format and lint pass for `prover-node` (the 3 unused imports are gone). Labs `yarn build` shows only the 6 known errors.

**Config** (in `prover-node/src/config.ts`, `SpecificProverNodeConfig`; both env vars added to `foundation/src/config/env_var.ts`):
- `proverNodeEpochProof?: 'mock' | 'zisk-execute'`, env `PROVER_NODE_EPOCH_PROOF`, default `'mock'`; any other value throws a `RangeError`. Exported: `ProverNodeEpochProofMode`, `proverNodeEpochProofModes`.
- `proverNodeEpochBuilderBin?: string`, env `PROVER_NODE_EPOCH_BUILDER_BIN`, default undefined. `createProverNode` throws if the mode is `'zisk-execute'` and this is unset.
- Both are in `createProverNode`'s `pick` list for the node's config.

**Where the feeder lives.**
- `createProverNode` (`factory.ts`) calls `createEpochInputFeeder` before `createProverClient`: in `'zisk-execute'` mode it builds `new EpochInputFeeder({ binary }, { worldState: worldStateSynchronizer, contractDataSource: archiver, l1Constants: await archiver.getL1Constants(), log })` and awaits `start()`. In `'mock'` mode it is `undefined`.
- It is the last (optional) argument of the `ProverNode` constructor. `ProverNode.getEpochInputFeeder()` returns it. `ProverNode.stop()` calls `feeder.stop()` after the session manager and publishing service stop and before `checkpointStore.stop()` (the order matters: `stop()` rejects the checkpoints still waiting for their predecessor, so the store's teardown does not hang).
- **For T6:** `EpochZkvmProver` is created inside `createProverClient(...)`, which runs right after the feeder is created in the factory, so T6 can pass the feeder to `createProverClient` from there. `prover-client` cannot import `prover-node`, so T6 needs a structural interface in `prover-client` (`finish(epoch, expected, outPath)`, `abort(epoch)`) that `EpochInputFeeder` satisfies. T6 must call `abort(epoch)` once an epoch's proof is done.

**CheckpointProver.**
- `deps.epochInputFeeder?: Pick<EpochInputFeeder, 'addTxs' | 'addCheckpoint'>`. It is set from the node's feeder through the store's `proverDeps`. Mode is "feeder present or not".
- `whenExecuted()` with a feeder: gather, validate the message span, `addTxs(epoch, txs)`, then `addCheckpoint(this, txs)`; resolves when `addCheckpoint` resolves (the builder accepted the checkpoint). Without a feeder: resolves once the txs are gathered and the message span is valid. A rejection from the feeder fails the prover (`isFailed()`, `onFailed`); `whenExecuted()` rejects with the usual "did not complete block processing" error and the cause is in the error log (as before).
- A cancel rejects `whenExecuted()` at once, but `whenDone()` waits until the feeder call settles (prune, expire or feeder stop).

**Prunes and expiry** (in `prover-node.ts`, not the store): `handlePruneEvent` calls `feeder.prune(prunedToBlock.number)` right after `cancelAndRemoveAboveBlock` (the provers are cancelled first, so they do not report a spurious failure). `expireEpoch` (now async, awaited by `checkEpochExpiry`) calls `feeder.expire(epoch)` after `reapExpired`. A feeder error in either is logged and swallowed, so the cursor and the expiry high-water mark still advance.

**Removed.** The public processor run and the world-state forks in `CheckpointProver`, with `publicProcessorFactory`, `dbProvider`, `proverId` and `deadline` from `CheckpointProverDeps`; `getTxsForBlock`, `processTxs`, `createFork`; the per-block `recordBlockProcessing` call (the method remains in `metrics.ts`). The AVM simulator is gone from `ProverNode`'s constructor and from `ProverNodeDeps` (so `aztec-node/src/factory.ts` no longer passes `avmSimulator` to `createProverNode`; the aztec-node's own use of it is unchanged). `rerun-epoch-proving-job.ts` no longer builds an archiver store, an AVM simulator pool or a public processor factory.

**Shared helper.** `prover-node/src/job/slice-messages.ts` holds the single `sliceMessagesPerBlock(checkpoint, previousBlockHeader, l1ToL2Messages)`, with the per-block cap check of the original. The feeder's copy is deleted and `feeder.ts` imports the helper (the only change to `feeder.ts`). The per-block slicing assertions of the old test moved away with the fork stubs; the remaining checkpoint-prover tests cover the three validation failures.

**Changelog.** One entry under `## Unreleased` in `labs/CHANGELOG-OPERATORS.md`, without a PR link.

**Gotchas.**
- The `addTxs` prefetch only does something from the second checkpoint of an epoch on (T3's rule), so for the first checkpoint it is a no-op; `addCheckpoint` sends the transactions itself.
- `ProverNode`'s constructor lost the `avmSimulator` argument, so positional callers shift by one (only `prover-node.test.ts` and the factory construct it).
- `epoch-session.test.ts` hangs at load here with or without this change; T6/T7 should not count on it.
- The new `prune`/`expire` tests use a recording fake feeder; the first run against the real builder is still T6's.

## T6: The epoch prover and the digest check

Done. Labs commit `7b078ff0`; patch `0022`. Unit tests: `prover-client/src/orchestrator/epoch-zkvm-prover.test.ts` (9, pass), `prover-node/src/job/epoch-session.test.ts` (37, pass, including 5 new), plus every other prover-node file (59 tests in `prover-node.test.ts`, which takes 160 s) and prover-client file. Format passes; lint shows only the pre-existing `require-await` error in `lightweight_checkpoint_builder.ts`; labs `yarn build` shows only the 6 known errors. Not run against the real builder or ziskemu (T7).

**Config T7 must set** (prover node config / env, in process):
- `proverNodeEpochProof: 'zisk-execute'` (env `PROVER_NODE_EPOCH_PROOF`) and `proverNodeEpochBuilderBin: <path of aztec-epoch-builder>` (`PROVER_NODE_EPOCH_BUILDER_BIN`).
- `ziskEpochElf: <thin-LTO chonk-epoch ELF>` (`ZISK_EPOCH_ELF`) and `ziskemuPath: ~/.zisk/bin/ziskemu` (`ZISKEMU`; not on the PATH here). The prover node's in-process agents are built from the same prover-client config (`ProverClient.createAndStartAgents` -> `createZkvmProver(config)`), so one config object holds all three paths. A standalone agent reads the two env vars itself.
- In `'mock'` mode (default) no builder, no job, zero proof (`Proof.empty()`), no digest check.

**Wiring.** `createProverNode` passes the feeder to `createProverClient(config, ws, broker, telemetry, epochInputSource?)`; its presence is the mode. `ProverClient.createEpochZkvmProver()` builds `new EpochZkvmProver({ proverId, facade: getFacade(), inputSource, log })`. `EpochInputSource` (prover-client) is the structural `finish` + `abort` interface the feeder satisfies.

**Proof flow.** `prove` computes `EpochProofPublicInputs` from the checkpoints (previous archive = first header's `lastArchiveRoot`, end archive = last checkpoint's archive root, out hash = last header's `epochOutHash`, inbox rolling hashes = first `previousInboxRollingHash` and last header's `inboxRollingHash`, prover id = the node's prover id), calls `feeder.finish` into a temp dir, reads the file, calls `facade.proveEpochZkvm(inputs, signal, epoch)` and returns `{ publicInputs, proof, digest }`. The proof is `new Proof(bytes, PAIRING_POINTS_SIZE)` so `withoutPublicInputs()` returns all 6,752 bytes (a zero-public-input `Proof` that is not the 42-byte empty one asserts). `CheckpointZkvmInputs` gained `checkpoint` and `previousInboxRollingHash`; `EpochZkvmProof` gained optional `digest`; `TopTreeProof` carries it.
- `cancel({abortJobs})`: marks cancelled, and with `abortJobs` aborts the signal given to the facade (the broker job is cancelled) and rejects `prove` with `TopTreeCancelledError`. The builder epoch is left open.
- After a successful job the builder epoch is released with `feeder.abort(epoch)`. A failed or cancelled prove leaves it open.

**Digest check** (`EpochSession.submitProof`, before `publishing-proof`, only when the proof has a digest): `rollupContract.getEpochOutputDigest(getEpochOutputDigestArgs(...))`. `getEpochOutputDigestArgs` (in `prover-node-publisher.ts`) shares `getEpochProofArgs` with the submission, passes every header of the range (the view takes no proven prefix) and `D || E`. `SessionManagerDeps.rollupContract` now also needs `getEpochOutputDigest`; `EpochSessionDeps.rollupContract` is optional (the rerun action has none and never gets a digest). **On a mismatch** the session throws, ends `failed` (`hasFailed()`), submits nothing, and logs at error from `EpochSession.start`: `Epoch output digest mismatch for epoch <n> (checkpoints a..b): the epoch program committed 0x..., L1 rebuilds 0x...`. If the view itself reverts (header, archive, inbox hash or blob opening disagree with L1), the revert is logged the same way and the session is `failed`.

**Stale session.** `StaleEpochSessionError` from `finish` propagates unchanged; `EpochSession.start` maps it to `stopped` (the reconciler deletes a non-completed, non-failed terminal session and opens a new one when the epoch is ready).

**Small change to the feeder (T3).** `EpochInputFeederConfig.proverId?: EthAddress`; the factory passes the node's prover id, so the digest's prover id equals the public inputs' and L1 rewards go to the configured prover. Unset, it falls back to the first checkpoint's coinbase as before.

**Epoch-session hang: resolved.** Not a load hang and not an import-time cost. The test file's stub `CheckpointProver.whenExecuted()` never resolved ("the prove override bypasses it"), but since patch 0016 `TopTreeJob.run` awaits every `whenExecuted()` before the prove override, so every test reaching the prove step waited forever; jest prints nothing until the file ends, hence "no output". Fix: the stub resolves by default. (First `computeEpochBlobOpening` call in a jest file takes ~4.5 s of warm-up, then ~0.2 s; the whole file takes ~13 s.)

**Gotchas.**
- Releasing the builder epoch after a successful proof means a later session over the same epoch (a replacement after its submission was withdrawn, or a partial session followed by a full one) finds the epoch closed: `finish` throws the stale error, the session ends `stopped`, and nothing re-feeds it because the checkpoint provers already finished. Fine for a single full session per epoch (the e2e case); a reorg path re-feeds through new provers.
- The facade hashes the whole input for the job id, and the broker's inline proof store holds the 23 MB input in memory (T5's numbers); in-process is fine.
- `StaleEpochSessionError` is imported by the session from `epoch-builder/feeder.js`, which pulls the feeder's imports into the session test (loads fine).
- Prettier import-order rewrites in four T5 files (`zisk_execute_prover.ts` and tests, `mock_prover.ts`, `epoch_zkvm_job.test.ts`) were left out of the commit; run `yarn format prover-client` before the next T5-area change.

## T7: The e2e test, the local script, the runs

Done. Labs commit `99d6a28a`, patch `0024` (outer `0c9d071a64`); script commit `3b04532d01` (`aztec-rs/scripts/zisk_e2e.sh`, with the numbers in its message). Both modes passed on the first run. Labs format, lint and `tsc` (prover-node, end-to-end) show nothing new; `feeder.test.ts` 18 pass.

**What was built.**
- `FullProverTest` (`labs/yarn-project/end-to-end/src/fixtures/e2e_prover_test.ts`):
  - `realVerifier: false` in both modes; the noir-execute and bb configs, `Barretenberg.initSingleton` and the proving PXE (`proverEnabled: true`) in both modes. The node's `realProofs` and `setConfig({ realProofs: true })` still follow the mode, so the modes differ only in whether the node verifies client proofs.
  - The prover node gets `proverNodeEpochProof: 'zisk-execute'`, `proverNodeEpochBuilderBin`, `ziskEpochElf` and `ziskemuPath`. They are read from `PROVER_NODE_EPOCH_BUILDER_BIN`, `ZISK_EPOCH_ELF` and `ZISKEMU` by `getEpochProgramPaths()`, which throws `<NAME> is not set` or `<NAME> does not exist: <path>` before the prover node starts.
- `full.test.ts`: the main test runs in both modes (the `it.skip` is gone); one 45-minute timeout for both modes. The two invalid-proof tests still run only in real mode, as before.
- `aztec-rs/scripts/zisk_e2e.sh [--fake-proofs] [-o <dir>]`: builds `aztec-epoch-builder` (release) and the thin-LTO `chonk-epoch` ELF (`zisk.sh build|elf --program chonk-epoch --thin-lto`), checks `ziskemu` (`$ZISKEMU`, default `~/.zisk/bin/ziskemu`) and bb (`$BB`), then runs `full.test.ts` through `./scripts/test_simple.sh` under `systemd-run` (32 CPUs, 50 GB) with `env -u root -u ci3`. The log is `<dir>/e2e.log` (default `aztec-rs/runs/zisk-e2e-<mode>-<time>/`). `BB_CHONK_TRANSCRIPT` is not set.
- `prover-node/src/epoch-builder/feeder.ts` (T3's file; small change): the feeder logs at verbose, per `AddBlock`, `EndCheckpoint` and `Finish`, the builder's response and the round trip's `durationMs`. Nothing logged these before, and the plan asks for the numbers.

**Runs** (logs in `aztec-rs/runs/`, untracked: `zisk-e2e-real-1`, `zisk-e2e-fake-1`, `zisk-e2e-fake-2`, and two experiments, below). The epoch proven by the builder is epoch 1: two checkpoints, one block each, two transactions (a private transfer in the first block, a public one in the second). `fake-1` ran before the feeder logging existed, so its builder numbers come from `fake-2`.

| | real proofs | fake proofs (`fake-2`; `fake-1`) |
|---|---|---|
| whole test (jest `Time:`) | 196.0 s | 149.9 s; 171.4 s |
| the transfers test | 73.3 s | 65.0 s; 76.0 s |
| client proof (ClientIVC) per tx, private / public | 5.84 s / 7.27 s | 3.34 s / 4.23 s; 5.90 s / 5.84 s |
| private kernel witness generation, private / public | 1.35 s / 1.72 s | n/a; 1.14 s / 1.66 s |
| `AddBlock` block 1 (1 tx, proof reduced there) / block 2 | 95 ms / 20 ms | 84 ms / 17 ms |
| `EndCheckpoint` 1 / 2 | 129 ms / 108 ms | 132 ms / 67 ms |
| `Finish` (round trip) | 1.10 s | 1.05 s |
| input | 19,110,112 bytes | 19,110,112 bytes |
| emulator | 56,800,171 steps, 7.6 s | 56,824,919 steps, 7.2 s |
| job (`proveEpochZkvm`, input to result) | 9.77 s | 9.83 s |

- Client proofs are sequential in the PXE (the two `proveInteraction`s share it): about 17 s of "Proving txs" in real mode, 7.5 to 15.8 s in fake mode. The host's timing swings are large (run 1 to run 2 differ by 40% on the same code).
- `Finish`'s phases (real run): folded IPA proof 0.56 s, check of the folded proof with the SRS MSM slopes 0.43 s, writing the input 46 ms, SHA-256 13 ms, KZG check 2.5 ms. `AddBlock`'s block 1 spends 68 ms reducing the Chonk proof; block 2 reduces none (the first checkpoint's `addTxs` prefetch does nothing, T3's rule).
- Each checkpoint has 1 blob; the digest L1 rebuilt equalled the program's in every run (the session submitted the proof and the proven checkpoint advanced).
- The emulator's steps are 57 M, against 145 M and 269 M for the corpus epochs: this epoch has two transactions.

**Empty checkpoints.** After setup, this network does not make them. The test sets `minTxsPerBlock` to 1; the sequencer then logs `Waiting for 1 age-eligible txs to build block N` and builds nothing until a transaction arrives (no checkpoint 7 exists in either run). Checkpoints with no transactions exist only during setup, which runs with `minTxsPerBlock: 0` (`PIPELINING_SETUP_OPTS`): epoch 0 holds three or four checkpoints, several of them empty, and in `fake-1` its checkpoint 2 holds two blocks. That epoch is proven by the setup's own prover node, in the default `mock` mode, never by the builder; its transactions (account and token deployments) are sent without client proofs, which the builder rejects. So an all-empty epoch is not proven through the builder here, and cannot be without proving the setup's transactions. The empty block itself is covered offline: `gen_epoch_fixture.sh`'s default schedule `2,2,0` ends with an empty block and the builder accepts it. Not checked in this task: an epoch of only empty checkpoints end to end.

**Multi-block checkpoints.** Not seen live. In every run each checkpoint of the proven epoch had one block, because the test sends the two transactions one after the other (the receipt poll is 10 s) and the sequencer closes a one-block checkpoint when no transaction is waiting for the second block. Two experiments, both reverted and not committed (`zisk-e2e-multiblock-experiment`, `-2`, fake proofs, both passed):
1. `setConfig({ maxTxsPerBlock: 1 })` and both transactions sent at once: the sequencer built one block with both transactions (`txs: 2`, `publicTxs: 1`), in one checkpoint; the builder and the guest accepted it (55,624,165 steps, 7.8 s). So a two-transaction block works, but `setConfig` does not split blocks (the limit is read when the sequencer starts).
2. The first send's receipt poll at 0.2 s instead of 10 s: still two checkpoints.
A live multi-block checkpoint needs the limit set when the node is created (`maxTxsPerBlock: 1` in the setup options, with both transactions sent at once), or a test that sends the second transaction in the same slot's block window. Left as a to-fix item.

**Deviations from the plan.**
- Logging added to T3's feeder (above).
- One timeout (45 min) for both modes, since both now prove client-side.
- The multi-block question is answered "not seen" after two attempts (the limit in the plan's rule).

**Notes.**
- `zisk_e2e.sh` writes nothing outside `<dir>` and the build outputs; the first run builds the guest if it is stale (thin LTO), later runs find it current.
- In real mode the third test (`should prevent large influxes...`) mines a valid transaction, which the feeder feeds to the builder as epoch 3's first block; the epoch is never proven (the test ends), and teardown stops the builder cleanly.
- `aztec-rs/runs/` is untracked. Delete it when the logs are no longer needed.
