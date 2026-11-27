# The e2e full prover test through the epoch builder and ZisK's emulator: plan

Written for: the agents that implement it, one task each, who have not seen the discussion behind it.

The goal is the end-to-end full prover test running through the real epoch proving pipeline:
- the prover node feeds each epoch to the live epoch input builder;
- the builder writes the ZisK epoch program's input;
- a broker job runs the program on that input in ZisK's emulator;
- the prover node submits the result to L1.

CPU proving with ZisK is far too slow for a test, so the job does not prove. It executes the program, fails if execution fails,
and returns a fake proof that L1's mock verifier accepts. A forge test also checks that L1's real ZisK verifier accepts a
real proof of the epoch program.

**How to use this plan.** Section 4 is a list of small tasks, T1 to T7, each one topic for one agent. Read sections 1, 2
and 3, then only your own task. Your task names the files to read: read only those, narrowly (section 3, rule 1). When you
finish, append your section to the report (section 6) and commit. The next agent starts from your commits and your
section of the report, so write it for them.

## 1. Context

### 1.1 Where things stand

Paths are relative to the repository root (`/mnt/user-data/facundo/aztec-packages`, branch `fc/avm-sim-rs`).

- **The live epoch input builder** (`aztec-rs/input-builders/aztec-epoch-*`; plan `EPOCH_LIVE_BUILDER_PLAN.md`, report
  `EPOCH_LIVE_BUILDER_REPORT.md`, both untracked at the root) is a long-running Rust service, `aztec-epoch-builder`, with
  an IPC schema (`aztec-rs/input-builders/aztec-epoch-builder/epoch_builder_schema.jsonc`):
  - Requests: `StartEpoch`, `AddTx`, `AddBlock`, `EndCheckpoint`, `Rollback`, `Finish`, `AbortEpoch` and `Status`.
  - It re-executes every block in Rust and checks each block and checkpoint header against the ones L1 has.
  - It reads the start state from the node's world-state database (wsdb) over a socket. It reads contracts deployed
    before the epoch from a contract database (cdb) that the node serves over another socket.
  - `Finish` writes the input file and returns its size, SHA-256 and the 32-byte digest the program commits.
  - It checks every transaction's Chonk proof when the transaction arrives, so transactions with fake (empty) client
    proofs cannot go through it.
- **A TS driver** (`aztec-rs/scripts/epoch_builder_driver.ts`) feeds the builder one epoch read from a node.
  `aztec-rs/scripts/gen_epoch_fixture.sh` copies it into labs' end-to-end tree to record fixtures, and
  `aztec-rs/scripts/epoch_fixture.test.ts` hosts the builder next to a node.
- **The prover node** (labs, `labs/yarn-project/prover-node`): labs patch 0016 removed the rollup circuits.
  - The node keeps its architecture: checkpoint store, sessions, broker, agents and proof stores.
  - `ProvingRequestType` is an empty enum.
  - The epoch proof comes from `EpochZkvmProver`
    (`labs/yarn-project/prover-client/src/orchestrator/epoch-zkvm-prover.ts`), a placeholder that always rejects.
  - `CheckpointProver` still re-executes each checkpoint's public calls in TS on throwaway world-state forks. Nothing
    uses the result.
- **The ZisK epoch program** is the guest `chonk-epoch` (`aztec-rs/zisk/program/src/bin/chonk-epoch.rs`).
  - `aztec-rs/scripts/zisk.sh` builds it, and `zisk.sh elf --program chonk-epoch --thin-lto` prints the ELF's path.
  - `zisk.sh execute` runs it in ZisK's emulator through the host tool `aztec-zisk` (`aztec-rs/zisk/script`). The host
    runs `ziskemu -e <elf> -i <input> -o <outputs.bin>`. The guest's public output is 256 bytes: the 32-byte digest,
    then zeros.
  - Emulating the corpus epochs takes 17.7 s (epoch-32, 145 M steps) and 37.4 s (epoch-72, 269 M steps).
  - ZisK 1.4.0-alpha is installed in `~/.zisk/bin` (`ziskemu`, `cargo-zisk`, `cargo-zisk-dev`).
- **L1:**
  - `l1-contracts/src/core/verifiers/ZiskEpochVerifier.sol` adapts ZisK's vendored blake3 `PilfflonkVerifier`
    (`l1-contracts/src/vendor/zisk/blake3/`) to `IVerifier`. Its only public input is the digest.
  - Tests so far use only ZisK's own sample proof of another program (`l1-contracts/test/verifiers/ziskEpochVerifier.t.sol`).
  - The deploy script deploys the mock verifier; its real-verifier branch reverts.
  - The rollup rebuilds the digest from the submission. Its view `getEpochOutputDigest` returns that digest without
    submitting (`labs/yarn-project/ethereum/src/contracts/rollup.ts:990`).
- **A real pilfflonk proof of the epoch program exists:**
  `aztec-rs/runpod-logs/2026-11-23-2x5090-vast-fflonk/proofs/epoch-32/proof` (520,782 bytes).
  - It was made on a GPU pod on 2026-11-23 by `cargo-zisk-dev prove --pilfflonk`.
  - It proves `chonk-epoch-default.elf` (fat LTO) of commit `f9586cc954` on that day's epoch-32 input, 138,805,830 steps.
  - It has never been checked by the L1 verifier.

### 1.2 How the pieces will fit

```
L1 checkpoints ─► ProverNode ─► CheckpointStore ─► CheckpointProver (gathers txs)
                                                      │ AddTx, AddBlock, EndCheckpoint (in chain order)
                                                      ▼
                         EpochInputFeeder ─────► aztec-epoch-builder (Rust service; wsdb + cdb sockets)
                                ▲  Finish
EpochSession ─► TopTreeJob ─► EpochZkvmProver ─► broker job EPOCH_ZKVM_PROOF ─► agent ─► ZiskExecuteProver (ziskemu)
      │                                                                                     │ digest + fake proof
      └─ digest == rollup.getEpochOutputDigest(...)? ─► submitEpochRootProof (mock verifier) ◄┘
```

With the mock verifier, nothing would check that the guest's output is what L1 rebuilds. The digest check before
submitting makes the e2e test a real check of the guest against L1's current code.

## 2. Decisions (settled with the user)

1. **Real and fake proof modes behave the same for the epoch proof.**
   - The builder runs in both modes, both deploy L1's mock verifier, and both call the fake ZisK prover.
   - The fake prover executes the program in the emulator, fails if execution fails, and returns a fake proof.
2. **Client-side proving is on in both modes**: real Chonk proofs with SHA-256 transcripts (bb's default; see report section TB),
   because the builder and the guest verify them.
   - A proof takes about 7 s, but `full.test.ts` proves its transactions before sending them, so no slot is missed.
   - The two modes now differ only in whether the node verifies client proofs; the user accepted that.
3. **Only `full.test.ts` goes through the builder for now.** The orchestration and reorg tests (`multi_proof`,
   `proof_fails`, `single-node/proving/*`) send many fake-proof transactions. They run on a mock epoch prover without the
   builder. Moving them over is a to-fix item (section 5).
4. **Local only.** No CI wiring. A script builds the prerequisites and runs the test.
5. **The prover node stops re-executing checkpoints in TS.** World state is updated by the world-state synchronizer, which
   applies each block's effects (`handleL2BlockAndMessages`); the re-execution only ran on forks it closed. The builder
   feed must instead:
   - wait until world state has synced the epoch's start block;
   - rely on world-state history keeping that block while the epoch is open (default `rolling:64` checkpoints);
   - abort and restart the epoch on an unwind past its start block, or when the archiver lacks a contract.
6. **A digest mismatch fails the session without submitting.**
7. **The forge test of the real verifier on the pod's existing epoch-32 proof is in this plan** (T1).
8. **`submitEpochRootProof` with the real verifier and a recorded proof is on hold** until everything else is done
   (section 5).

## 3. Rules

1. **Read narrowly.** Use grep to find things, then read line ranges (`sed -n 'a,bp'`, or the Read tool with an offset and
   a limit). Never read a whole file unless your task says to. Pipe long command output through `tail` or `grep`, and send
   long logs to a file and grep it. Your context is the cost.
2. **Stay in your task.** Run the checks your task names and no others; propose any extra check in the report instead. If
   something blocks you (a design that doesn't fit, a failing check you can't explain from your diff), stop, write what
   you found in the report, and end. Don't redesign other tasks' parts.
3. **Labs changes go through the patch series** (`labs-patches/README.md`; the root `CLAUDE.md`'s `<labs_submodule_patches>`):
   - Commit inside `labs/` on top of the applied series.
   - Run `labs-patches/bootstrap.sh export` and commit the new `.patch` files in the outer repository.
   - Never `git add labs`. Check `labs-patches/bootstrap.sh status` before and after.
4. **Builds.** Build only what your task needs. Never run `make fast` or `make labs-yarn-project`.
   - Labs TS: `scripts/labs_env.sh bash -c 'cd yarn-project && yarn build'`.
   - One package's tests: `scripts/labs_env.sh bash -c 'cd yarn-project && yarn workspace @aztec-labs/<pkg> test <file>'`.
   - Before committing: `yarn format <pkg>` and `yarn lint <pkg>`, through `scripts/labs_env.sh`.
   - aztec-rs: `cargo build --release` and `cargo test --release`, never debug builds.
   - forge: `forge test --match-path <file>` in `l1-contracts`, never `-vvvv` traces of large suites.
5. **ZisK guest builds use thin LTO** (`zisk.sh build|elf|execute --program chonk-epoch --thin-lto`), never the default fat build.
6. **Heavy runs** (the e2e test, the emulator on corpus inputs) stay at or below 32 CPUs under a 50 GB memory limit, as
   `aztec-rs/scripts/gen_epoch_fixture.sh` does with `systemd-run`. Builds run uncapped.
7. **Code style** follows each component's `CLAUDE.md` (labs: `labs/yarn-project/CLAUDE.md` and its `.claude/rules/`).
   - Tests check behavior, not mock call counts. A fake that enforces the builder's own request rules is fine.
   - Write no comments that explain a change against the old code, and none that cite this plan or its tasks.
8. **Commits:** Conventional Commits, attributed to the git author; no Claude trailers. Put measured numbers (steps,
   times, sizes, gas) in the commit message when you have them. A labs change that adds an environment variable operators
   would set also adds an entry under `## Unreleased` in `labs/CHANGELOG-OPERATORS.md`.

## 4. Tasks

Order: T1 is independent. T2 → T3 → T4. T5 is independent of T2 to T4. T6 needs T4 and T5, and T7 needs T6. Each task
ends with its commits and its report section.

### T1. L1: the real verifier accepts the pod's proof of the epoch program

Topic: `l1-contracts` only.

**Read:**
- `l1-contracts/src/core/verifiers/ZiskEpochVerifier.sol` (whole, about 130 lines).
- `l1-contracts/test/verifiers/ziskEpochVerifier.t.sol` (`setUp` and the first tests, lines 1 to 60).
- `l1-contracts/test/verifiers/ZiskEpochVerifierHarness.sol`.
- `l1-contracts/test/vendor/zisk/README.md`, which says how the vendor sample was exported.
- `L1_VERIFIERS_REPORT.md` lines 132 to 203 (the ZisK section).
- `l1-contracts/foundry.toml` lines 55 to 70 (fixture read permissions).

**Do:**
1. Export the proof `aztec-rs/runpod-logs/2026-11-23-2x5090-vast-fflonk/proofs/epoch-32/proof` with
   `~/.zisk/bin/cargo-zisk-dev export-solidity-calldata` (see its `--help`).
   - Write `l1-contracts/test/fixtures/zisk_epoch_pilfflonk.json` with the vendor sample's keys (`programVK`,
     `rootCVadcopFinal`, `publicValues`, `proofBytes`), plus `digest` and a `source` string.
   - `digest` is the 32 bytes the guest committed, decoded from the public values with the layout `ZiskEpochVerifier`
     documents.
   - `source` names the proof's origin (section 1.1: commit `f9586cc954`, fat-LTO `chonk-epoch-default.elf`, epoch-32,
     138,805,830 steps, `--pilfflonk`, 2026-11-23).
   - Add the read permission in `foundry.toml`.
2. Write tests, in a new file next to `ziskEpochVerifier.t.sol` or in it. Use the real `PilfflonkVerifier` and a
   `ZiskEpochVerifier` built with the fixture's `programVK` and `rootCVadcopFinal`.
   - `verify(proofBytes, [digest])` returns true; log its gas.
   - The public values the adapter builds from `digest` equal the exported `publicValues`.
   - `rootCVadcopFinal` equals the vendor sample's (the same release).
   - `verify` returns false with one byte of the proof changed, with another digest, and under another program key.
3. If the verifier rejects the proof, don't debug further. Record in the report the public input computed by the adapter
   and by ZisK's export, and stop.

**Checks:** the new tests and `ziskEpochVerifier.t.sol` pass (`forge test --match-path`).

**Commit:** `test(l1-contracts): ZisK's pilfflonk verifier accepts a real proof of the epoch program`, with the gas.

### T2. The builder client in labs

Topic: moving the builder's TS client and the driver's reusable code into the prover node. No behavior change.

**Read:**
- `aztec-rs/scripts/epoch_builder_driver.ts`: read it whole, since it is the code you move (316 lines). It exports
  `blockHeader`, `checkpointHeader`, `txMessage`, `EpochBuilderService` (spawns the binary, connects the client, stops),
  `buildEpoch` and their types.
- `aztec-rs/scripts/gen_epoch_builder_client.sh` and `aztec-rs/scripts/gen_epoch_fixture.sh` (lines 50 to 104).
- `aztec-rs/scripts/epoch_fixture.test.ts` (lines 50 to 70 for the imports, 430 to 470 for the hosting).
- `labs/yarn-project/simulator/package.json` (`exports`) and `labs/yarn-project/simulator/src/server.ts`.
- `labs-patches/README.md`.

**Do:**
1. Generate the client into `labs/yarn-project/prover-node/src/epoch-builder/generated/` with
   `gen_epoch_builder_client.sh <that dir>` and commit it in labs. Say how to regenerate it in the module's jsdoc.
2. Move `blockHeader`, `checkpointHeader`, `txMessage` and `EpochBuilderService` into
   `labs/yarn-project/prover-node/src/epoch-builder/`, exported from the package (a subpath export
   `@aztec-labs/prover-node/epoch-builder` if the package uses subpaths). `end-to-end` already depends on `prover-node`.
   - The aztec-rs driver keeps `buildEpoch` and its types (reading an epoch from a node) and imports the rest from
     the prover node.
   - `gen_epoch_fixture.sh` stops copying `generated/`.
3. Export `CdbIpcServer` from the simulator's server entrypoint. The fixture test imports it from there instead of
   `simulator/dest/public/cdb_ipc_server.js`.

**Checks:**
- The labs TS build passes, and so do format and lint for `prover-node` and `simulator`.
- One run of `aztec-rs/scripts/gen_epoch_fixture.sh -o <scratch dir>` with the default schedule passes (about 7
  minutes, background; progress in `<dir>/e2e.log`). It exercises the moved code end to end. Delete the output after.

**Commit:** the labs commits, exported as patches, and an aztec-rs commit for the scripts.

### T3. The feeder: one component that feeds epochs to the builder

Topic: a new prover-node class and its unit tests. It is not wired into the node yet (T4 does that).

**Read:**
- The schema's header comment (`epoch_builder_schema.jsonc` lines 1 to 80). It gives the request order, the rules
  after a `Rollback`, the caller's duties, the wsdb history requirement and the cdb caveats.
- The schema's `StartEpoch`, `AddTx`, `AddBlock`, `EndCheckpoint`, `Rollback`, `Finish`, `AbortEpoch` and `Status`
  entries. Grep for them, then read each entry.
- `EPOCH_LIVE_BUILDER_REPORT.md` lines 1497 to 1570 (the cdb caveats and "What is left": the caller's duties).
- T2's module `labs/yarn-project/prover-node/src/epoch-builder/`.
- From `labs/yarn-project/prover-node/src/job/checkpoint-prover.ts`: `CheckpointProverArgs` (grep it) and
  `sliceMessagesPerBlock`.

**Do:** write `EpochInputFeeder` in `prover-node/src/epoch-builder/feeder.ts`.
- **Lifecycle:** `start()` spawns the service (binary path given) on a short socket path (Unix socket paths must stay
  under 108 bytes). It hosts a `CdbIpcServer` with a `PublicContractsDB` over the node's contract data source,
  registered under one fork key (the fixture test uses `1 << 30`). It takes the wsdb socket from
  `worldStateSynchronizer.getCommitted().getIpcPath()`. `stop()` closes everything.
- **One builder epoch per epoch number**, with at most two open at a time, as the schema allows.
  - It starts with the epoch's first checkpoint: the one whose predecessor is in an earlier epoch. It needs the
    previous block header and the previous inbox rolling hash, which `CheckpointProverArgs` carries.
  - Before `StartEpoch` it waits until world state has synced the start block (the block before the epoch's first).
- **Feeding:** `addTxs` (prefetch, as transactions are gathered) and `addCheckpoint` (`AddBlock` per block with that
  block's L1-to-L2 messages, then `EndCheckpoint`).
  - Requests are serialized per epoch (foundation's `SerialQueue`), and a checkpoint is fed only after its
    predecessor's `EndCheckpoint`.
  - `addCheckpoint` resolves when `EndCheckpoint` succeeds, which means the builder's headers matched L1's.
- **Reorgs:** a prune inside the epoch sends `Rollback` to the last checkpoint kept. A prune that reaches the epoch's
  start block, or an epoch expiry, sends `AbortEpoch`.
- **Contract misses:** a contract cdb does not have also aborts the epoch, so that registering the checkpoints again
  restarts it (cdb caveat 4).
- **Finishing:** `finish(epoch, expectedCheckpoints, outPath)` checks that the fed checkpoints are exactly the expected
  ones (numbers and archive roots).
  - If they are not, it throws a distinct, retryable error, because the session is stale.
  - Otherwise it calls `Finish` (not `close`) and returns the path, size, SHA-256, digest and transaction count.
- **Errors:** a wsdb read that fails because history no longer holds the start block raises an error that says so.
- **Restarts:** nothing is persisted. After a restart, the node registers the checkpoints again and the feeder starts
  the epoch over from its first checkpoint.

**Checks:** unit tests against a fake builder API that enforces the builder's own rules (request order, the state
after a `Rollback`, two open epochs at most). The tests assert outcomes: the checkpoints an input was finished with,
the errors raised, a restarted epoch. They cover ordering when checkpoints arrive out of order, a rollback, an abort,
a stale finish, and two overlapping epochs. Format and lint pass.

**Commit:** labs commit, exported.

### T4. The prover node uses the feeder

Topic: wiring T3 into `CheckpointProver`, the checkpoint store, prunes and the node's config, and removing the TS
re-execution.

**Read:**
- `labs/yarn-project/prover-node/src/job/checkpoint-prover.ts`: grep `gatherAndExecute`, `executeCheckpoint`,
  `createFork`, `processTxs`, then read those ranges.
- `labs/yarn-project/prover-node/src/checkpoint-store.ts`: `addOrUpdate`, `cancelAndRemoveAboveBlock`, `reapExpired`.
- `labs/yarn-project/prover-node/src/prover-node.ts`: `registerCheckpoint` (about lines 313 to 345) and
  `handlePruneEvent` (about lines 408 to 460).
- `labs/yarn-project/prover-node/src/factory.ts` (lines 40 to 183) and `labs/yarn-project/prover-node/src/config.ts`.

**Do:**
1. Config: `proverNodeEpochProof`, `'mock' | 'zisk-execute'` (environment `PROVER_NODE_EPOCH_PROOF`, default `'mock'`),
   and the builder binary path (`PROVER_NODE_EPOCH_BUILDER_BIN`). In `'zisk-execute'` mode the factory creates and
   starts the feeder, and the node stops it.
2. `CheckpointProver` no longer re-executes. Remove the public processor run and the world-state forks, and the
   `PublicProcessorFactory` and fork dependencies if nothing else uses them. Keep tx gathering and the message-span
   validation.
   - In `'zisk-execute'` mode it hands the gathered transactions to the feeder (`addTxs`), then awaits `addCheckpoint`.
     `whenExecuted()` resolves when the builder accepted the checkpoint.
   - In `'mock'` mode `whenExecuted()` resolves once the transactions are gathered.
3. Prunes and expiry reach the feeder: `cancelAndRemoveAboveBlock` leads to a rollback or abort, and `reapExpired` to
   an abort.

**Checks:** the prover node's unit tests pass (`checkpoint-prover`, `checkpoint-store`, `prover-node`,
`session-manager`, `epoch-session`); adapt those that tested re-execution. The labs build, format and lint pass.

**Commit:** labs commit, exported; operator changelog entry for the two variables.

### T5. The proving job and the emulator prover

Topic: `stdlib` and `prover-client`: a broker job type and the agent's ZisK executor. It does not touch the prover node.

**Read:**
- `labs/yarn-project/stdlib/src/proofs/proving_request_type.ts`, `labs/yarn-project/stdlib/src/interfaces/proving-job.ts`
  and `labs/yarn-project/stdlib/src/interfaces/server_circuit_prover.ts` (all short).
- `labs/yarn-project/prover-client/src/proving_broker/proving_job_controller.ts` (`generateProof`, lines 95 to 137).
- `labs/yarn-project/prover-client/src/prover-client/prover-client.ts` (`buildServerCircuitProver`, end of file).
- `labs/yarn-project/prover-client/src/proving_broker/proof_store/inline_proof_store.ts`.
- `labs/yarn-project/prover-client/src/config.ts` (where agent config lives).
- `aztec-rs/zisk/script/src/main.rs` lines 160 to 300: how our host runs `ziskemu`, checks the outputs and reads its
  steps.
- `git -C labs show --stat HEAD~0` for patch 0016's message: the broker tests it removed "return with the zkVM job type".

**Do:**
1. `ProvingRequestType.EPOCH_ZKVM_PROOF`. Its inputs are `{ input: Buffer, expectedDigest: Buffer32 }`, its result
   `{ proof: Buffer, digest: Buffer32, steps: number }`. Both get `toBuffer`/`fromBuffer` and schemas, registered in
   `proving-job.ts`'s maps and `getProvingJobInputClassFor`.
2. `ServerCircuitProver.proveEpochZkvm(inputs, signal?, epochNumber?)`, and its case in the job controller.
3. `ZiskExecuteProver` in `prover-client/src/zkvm/`:
   - It writes the input to a temporary file and runs `ziskemu -e <elf> -i <input> -o <outputs.bin> -m`, with the
     flags our host uses.
   - It kills the process on abort, and fails on a non-zero exit, including the end of `ziskemu`'s output in the error.
   - It reads `outputs.bin`, which must be 256 bytes: the first 32 must equal `expectedDigest`, the rest zero.
   - It returns a fake proof of 6,752 zero bytes (pilfflonk's size, so calldata gas is realistic), the digest and the
     step count.
   - Config: the ELF path (`ZISK_EPOCH_ELF`) and `ziskemu`'s path (`ZISKEMU`, default `ziskemu` on the `PATH`).
4. `buildServerCircuitProver` returns it when the ELF is configured. Otherwise it returns a prover whose
   `proveEpochZkvm` rejects, saying what to configure.
5. Restore a few broker tests with the new job type: enqueue and complete, reject, abort and re-enqueue. Keep them few.

**Checks:**
- Unit tests of `ZiskExecuteProver` with a stand-in executable (a small script that writes a chosen `outputs.bin`
  and exit code): success, emulator failure, wrong digest, non-zero trailing output, abort.
- One real run, written as a test that is skipped when the files are missing:
  - build the thin ELF with `aztec-rs/scripts/zisk.sh build --program chonk-epoch --thin-lto`;
  - run it on `aztec-rs/corpus/epoch-32-sha256/input.bin`, whose `input.out` is the expected digest, under rule 6;
  - record its steps and time.
- Find out whether the inline proof store copes with a 23 MB input (the e2e test uses it) and say so in the report.
- Format and lint pass.

**Commit:** labs commit, exported (the steps and time in the message); operator changelog entry for the variables.

### T6. The epoch prover and the digest check

Topic: `EpochZkvmProver` on top of T4 and T5, the public inputs, and the check before submission.

**Read:**
- `labs/yarn-project/prover-client/src/orchestrator/epoch-zkvm-prover.ts` (whole, 61 lines).
- `labs/yarn-project/prover-node/src/job/top-tree-job.ts` (`run`, about lines 160 to 225).
- `labs/yarn-project/prover-node/src/job/epoch-session.ts` (`submitProof`, grep it).
- `labs/yarn-project/prover-client/src/prover-client/prover-client.ts` (`EpochProverFactory`, `getFacade`).
- `labs/yarn-project/prover-client/src/proving_broker/broker_prover_facade.ts` (`getOrCreateProvingJob` and
  `enqueueJob`, lines 55 to 160).
- `labs/yarn-project/stdlib/src/rollup/epoch_proof_public_inputs.ts`.
- `labs/yarn-project/ethereum/src/contracts/rollup.ts` lines 985 to 995 (`getEpochOutputDigest`).
- In `labs/yarn-project/prover-node/src/prover-node-publisher.ts`: grep where the `submitEpochRootProof` arguments are
  built, so the digest view gets the same ones.

**Do:**
1. `EpochZkvmProver` in `'zisk-execute'` mode:
   - `prove` calls `feeder.finish` with the session's checkpoints and reads the input.
   - It enqueues `EPOCH_ZKVM_PROOF` through the shared facade, with a job id from the input's SHA-256, and waits for
     the result.
   - It returns the public inputs, the proof and the digest.
   - `cancel` aborts the job; the builder epoch stays open.
   - A stale-session error from the feeder ends the session as `stopped`, which the reconciler retries, not `failed`.
2. In `'mock'` mode it returns the public inputs and a zero proof, with no builder and no job (decision 3).
3. Compute `EpochProofPublicInputs` in TS from the checkpoints: previous archive, end archive, out hash, the two inbox
   rolling hashes and the prover id. Use what the publisher sends today.
4. Before submitting, in `'zisk-execute'` mode, call `getEpochOutputDigest` with exactly the arguments the submission
   will send, and compare the result with the job's digest. On a mismatch the session ends `failed`, with both digests
   in the error, and nothing is submitted (decision 6).

**Checks:** unit tests: a mismatch leads to no submission; a match leads to a submission; a stale feeder error leads to
`stopped`; a cancel aborts the job. The prover node's and prover client's tests pass, and so do format and lint.

**Commit:** labs commit, exported.

### T7. The e2e test, the local script, the runs

Topic: `full.test.ts` in both modes, and the script that runs it.

**Read:**
- `labs/yarn-project/end-to-end/src/single-node/prover/server/full.test.ts` (lines 1 to 200).
- `labs/yarn-project/end-to-end/src/fixtures/e2e_prover_test.ts` (lines 120 to 290).
- `aztec-rs/scripts/gen_epoch_fixture.sh` (whole, 104 lines; the pattern for the script).
- T4's and T5's config names, from their report sections.

**Do:**
1. `FullProverTest`:
   - Client-side proving in both modes: `proverEnabled: true`, and the bb and noir-execute config in both.
   - The mock verifier in both modes: `realVerifier: false`, since a real-verifier deployment reverts.
   - The prover node runs with `proverNodeEpochProof: 'zisk-execute'` and the builder binary, ELF and `ziskemu` paths
     from the environment. The node's `realProofs` still follows the mode; it now only decides whether the node verifies
     client proofs.
   - The main test runs in both modes; today it is skipped with real proofs.
   - The test fails at once, with a clear message, if a path is missing.
2. `aztec-rs/scripts/zisk_e2e.sh [--fake-proofs]`:
   - Builds `aztec-epoch-builder` (release) and the thin chonk-epoch ELF, and checks that `ziskemu` and bb are present.
   - Runs `full.test.ts` as `gen_epoch_fixture.sh` runs its test (`./scripts/test_simple.sh`, `env -u root -u ci3`,
     `systemd-run` with 32 CPUs and 50 GB).
   - Passes the paths, `BB_BINARY_PATH` and `FAKE_PROOFS`.
   - Writes the log to an output directory.
3. Run both modes.
4. Find out whether this network makes checkpoints whose blocks are all empty (`minTxsPerBlock` is 1). If it does,
   check that such an epoch is proven too; if it cannot, say so.

**Checks:**
- Both modes pass.
- Record:
  - the client proof time per transaction;
  - the builder's `AddBlock`, `EndCheckpoint` and `Finish` times, and the input's size;
  - the emulator's steps and time, and the job's time;
  - the whole test's time;
  - the proven epoch's checkpoints and blocks, including whether any checkpoint had several blocks (the builder has
    never seen that live).

**Commit:** labs commit, exported, and an aztec-rs commit for the script, with the numbers. Then write the report's
summary at its top (section 6).

## 5. Later (not in this plan)

**To fix:**
- **The other prover tests through the builder** (decision 3): `multi_proof`, `proof_fails` and the
  `single-node/proving/*` tests.
  - They need real client proofs. Where many transactions must land in particular blocks, prove the independent ones
    ahead and in parallel, then send. A proof's anchor can be any past block, and a transaction stays valid for
    `MAX_TX_LIFETIME`, one day. Transactions that depend on each other's effects stay one after another.
  - Partial sessions need `Finish` up to a given checkpoint, or the stale-session retry of T6.
- **CI:** `ziskemu`, the guest ELF (ZisK's toolchain) and the builder binary in the CI image or as artifacts.

**On hold (decision 8): `submitEpochRootProof` with the real verifier and a recorded proof.** The approach recommended
to the user:
- **Record.** The e2e test, in a record mode, saves:
  - the anvil state just before the submission (`anvil_dumpState`, gunzipped);
  - the submission's arguments and the epoch's input.
- **Prove.** A GPU pod proves the input with `--pilfflonk`.
- **Test.** The forge test:
  - loads the state with `vm.loadAllocs`;
  - deploys the real verifier and copies its code over the mock's address with `vm.etch` (the rollup holds the verifier
    as an immutable, `RollupCore.sol:201`);
  - submits the real proof and checks that the proven tip moved, and that a changed byte reverts with
    `Rollup__InvalidProof`.
- **Shrink.** To keep the fixture small, a refresh mode forks anvil (restarted with `--load-state`), replays the
  submission and keeps only the touched state with `vm.dumpState`, as `l1-contracts/test/fork/MainnetReductionCalculator.t.sol` does.
- **Limitation.** It runs the rollup code as recorded; the e2e digest check (T6) covers L1's current code.
- **Alternative.** Deploy the current code and write the rollup's storage directly. That is more work and is tied to
  the storage layout.

**Later:**
- Real proving: replace `ZiskExecuteProver` with a ZisK prover (`cargo-zisk prove --pilfflonk`, or the long-running
  worker of `ZISK_PRODUCTION_SETUP.md`).
- Deploy `ZiskEpochVerifier` with the keys of the exact ELF that is proven. The program key changes with fat or thin
  LTO and with DMA, and `epoch_program_keys.json` is stale (the removed Honk guest's).
- The builder's open items: request concurrency, batched pairing checks per block, proposed blocks from p2p.

## 6. Report

Write `ZISK_E2E_REPORT.md` at the repository root (untracked). Start it with one line naming its reader: the user, who
owns this work. Each task appends a section `## Tn: <title>` with:
- what was built, with paths;
- the commits (outer and labs);
- the checks run and their results;
- any deviation from this plan, with its reason;
- notes the next task needs: names, config keys, gotchas.

T7 adds a summary at the top: what runs, the measured numbers, and what is left. If a task meets a decision only the
user can make, it records it under a heading `## Decisions for the user`, below the line naming the reader.
