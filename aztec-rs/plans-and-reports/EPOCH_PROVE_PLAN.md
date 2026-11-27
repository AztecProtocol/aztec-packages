# Epoch proofs through one script: plan

Written for: the agents that implement it, and the user, who owns this work. Branch `fc/avm-sim-rs`.
Report: `EPOCH_PROVE_REPORT.md` at the repository root (section 7).

## 1. Context

The pod network (`POD_NETWORK_RUNBOOK.md`) runs on two pods:
- **Pod A:** anvil, the sequencer, and the prover node with its in-process broker.
- **Pod B:** the prover agent, which takes the epoch's `EPOCH_ZKVM_PROOF` job from pod A's broker.

The prover node builds each epoch's input with the epoch builder and puts one `EPOCH_ZKVM_PROOF` job on the broker. Today
the agent runs that job itself: `ZiskExecuteProver` (`labs/yarn-project/prover-client/src/zkvm/zisk_execute_prover.ts`)
spawns `ziskemu` on the ELF named by `ZISK_EPOCH_ELF`, checks the 256-byte public output against the digest L1 expects,
and returns a fake 6,752-byte proof that L1's mock verifier accepts.

This plan moves everything ZisK-specific out of the node and the agent and into **one script, `epoch_prove.sh`**,
which the agent spawns. The node and the agent then know only that there is an input builder and an epoch prover that
takes its input. The script has two modes, chosen by `EPOCH_REAL_PROOFS`:
- **`EPOCH_REAL_PROOFS=0`:** it runs the input in `ziskemu` and returns a fake proof, as the agent does today. The e2e
  tests use this mode.
- **`EPOCH_REAL_PROOFS=1` (the default):** it proves on ZisK's long-running prover on the same host
  (`zisk_runpod.sh serve`: a coordinator and one worker per GPU; `ZISK_PRODUCTION_SETUP.md`), verifies the proof
  locally and returns the bytes L1's verifier takes.

### What was found while designing it

- **`cargo-zisk remote prove` blocks until the proof is done, and Ctrl-C cancels the job.** In ZisK v1.4.0-alpha,
  `cli/src/commands/user/remote.rs` (`await_job`) waits on the job; on SIGINT it calls the coordinator's `CancelJob`
  RPC, which waits until the job has ended, then exits. SIGTERM or SIGKILL kill the client **without** cancelling, so
  the job keeps the GPU. The CLI has no other cancel command. So every abort sends **SIGINT**.
- **What L1 takes is not ZisK's proof file.** `remote prove --pilfflonk -o <file>` saves ZisK's proof file (about
  520 KB: the final STARK, the SNARK, metadata). `cargo-zisk-dev export-solidity-calldata -p <proof file> -o <json>`
  extracts what ZisK's verifier contract checks and writes it as JSON: `programVK`, `rootCVadcopFinal`,
  `publicValues` (512 bytes) and `proofBytes` (6,752 bytes). `l1-contracts/test/fixtures/zisk_epoch_pilfflonk.json`
  is such a file, from a real epoch-32 proof made on a pod (ZISK_E2E T1). The user accepts the command if it takes
  under 1 s (not measured yet: there is no proof file on the dev host).
- **Local verification is cheap.** `aztec-rs/crates/zisk-pilfflonk-verifier` has a host verifier,
  `verify_program(program_vk, public_values, proof, &ArkworksPairing::new(), &InPlace)` (feature `host`), tested in
  its `tests/vector.rs` against ZisK's sample proof. Its public input binds the program key, so checking against the
  ELF's own key rejects a proof of any other program. The user's budget is 2 s; it should take milliseconds.
- **The program key needs no proof.** `aztec-zisk vkey --elf <elf>` (`aztec-rs/zisk/script/src/keys.rs`) derives
  `programVK` from ZisK's ROM setup of the ELF and `rootCVadcopFinal` from the proving key.
- **The prover node already gives up on time, and doesn't retry.**
  - The session's deadline is L1's proof submission deadline (`session-manager.ts`, `computeDeadline`). At the
    deadline the session cancels and aborts its broker job, and the node never opens a session for that epoch again.
    In the `fast` profile that is the end of the next epoch, about 72 s after the epoch ends.
  - A failed job is not retried: the agent's `ProvingError` has `retry = false`, and a failed session is kept as a
    "do not re-prove" marker.
  - The agent learns of an abort on its next heartbeat (1 s poll) and starts the next job.
  - The one resend: the broker re-queues a job whose agent stopped sending heartbeats for 30 s
    (`PROVER_BROKER_JOB_TIMEOUT_MS`), up to `PROVER_BROKER_JOB_MAX_RETRIES` (3) times. Pod A sets it to 1, which means
    no retries (`retries + 1 < maxRetries` in `proving_broker.ts`).
- **The worker's `/dev/shm` segments are the worker's.** In `serve` mode each worker keeps and reuses them for its
  whole life, and cleans up dead processes' files when it starts. The script must never delete them. A cancelled job
  leaves the worker idle, with its segments in place.

## 2. Decisions (the user's)

1. The agent spawns one script, configured by **`EPOCH_PROVE_BIN_PATH`**, which replaces `ZISK_EPOCH_ELF` and
   `ZISKEMU`. The script reads **`EPOCH_REAL_PROOFS`** (default 1) from its environment.
2. **No ZisK in the node or the agent.** Remove every mention of ZisK from `labs/yarn-project` (code, config,
   descriptions, comments). L1's `ZiskEpochVerifier` stays: it is L1's verifier of ZisK proofs.
3. `PROVER_NODE_EPOCH_PROOF=zisk-execute` becomes **`zkvm`**.
4. **Aborting:** the script runs in its own process group; an abort sends SIGINT to the group. Before proving, the
   script aborts any proof still running from an earlier call. This is not production: it is fine as long as nothing
   is left behind.
5. **`serve` is started by hand** (the user or an agent, with `zisk_runpod.sh serve`). `pod_b.sh start` only checks it.
6. **The node bundle carries no ELF**: nothing on the node side runs it. The script, the **fat-LTO** ELF and its VK
   live in the zisk-runpod bundle, and the script knows their paths there. `zisk_e2e.sh` keeps the thin-LTO ELF (its
   proofs are fake, and thin LTO saves recompiles).
7. **The runpod prepare makes the VK**; the verify command takes its path.
8. **No new timeout.** A proof that takes too long ends at L1's deadline, the network reorgs, and that is expected. The
   node moves on and never sends the job again. No timeout inside the script either.
9. **Lean testing.** Real confidence comes only from the pods. Run the few checks each task names, fast, and nothing
   more.

## 3. The script's contract

`aztec-rs/scripts/epoch_prove.sh`, copied by `zisk_runpod_prepare.sh` to the bundle's root (on a pod:
`/root/zisk-runpod/epoch_prove.sh`).

```
epoch_prove.sh prove <input file> <out dir>
epoch_prove.sh abort
epoch_prove.sh check
```

- **`prove`** writes, on success (exit 0):
  - `<out dir>/proof`: the bytes L1's verifier takes (6,752 bytes);
  - `<out dir>/digest`: the 32-byte digest the program committed;
  - a line `steps=<n>` on stdout (the program's step count).

  On failure it exits non-zero with the reason at the end of its output. The agent reads only these three things, and
  checks the digest against L1's. Everything else (ZisK's output layouts, the fake proof's size) stays in the script.
  - **Fake (`EPOCH_REAL_PROOFS=0`):** `ziskemu -e <elf> -i <input> -o <outputs> -m`, steps from its `steps=<n>`
    line; the output must be 256 bytes with zeros after the 32-byte digest; `proof` is 6,752 zero bytes. Fake calls
    may run concurrently (labs' e2e runs two agents) and do not abort each other.
  - **Real (`EPOCH_REAL_PROOFS=1`):** first abort every earlier call still running. Then
    `cargo-zisk remote prove -e <elf> -i <input> --pilfflonk -o <proof file>` (steps from
    `Proof generated in <s>s, steps: <n>`, as `runpod_lib.sh` parses it), then
    `cargo-zisk-dev export-solidity-calldata`, then `aztec-zisk verify` (section 5, T2), which writes `proof` and
    `digest`. Log each step's duration to stderr.
  - Never `remote setup`: `serve` set the ELF up. A prove of an ELF the workers don't have fails, which is the check.
- **`abort`** sends SIGINT to the process group of every call still running (a pid registry in a state directory),
  waits for them to exit (SIGKILL after 60 s), clears the registry, and exits 0. It never touches `/dev/shm`.
- **`check`** checks that the script can prove in the current mode: the ELF (and in real mode the VK, `aztec-zisk`,
  `cargo-zisk`, `cargo-zisk-dev`); in real mode also that the coordinator answers and every worker is ready (the
  coordinator's metrics, as `zisk_runpod.sh`'s `worker_states` reads them; move that function into `runpod_lib.sh` if
  both need it). Exit non-zero with the reason.

Environment:
- `EPOCH_REAL_PROOFS` (default 1).
- `EPOCH_ELF`, `EPOCH_VK`: default to the bundle's `elf/chonk-epoch-default.elf` and `elf/chonk-epoch-default.vk.json`
  next to the script. Set only for in-tree runs (`zisk_e2e.sh` sets `EPOCH_ELF` to the thin-LTO ELF).
- `ZISKEMU` (default `~/.zisk/bin/ziskemu`), `ZISK_COORDINATOR_URL` (cargo-zisk's own variable; default
  `http://127.0.0.1:7000`, since `localhost` can resolve to `::1`), `PATH` gets `~/.zisk/bin`,
  `HWLOC_COMPONENTS=-gl` (as `zisk_runpod.sh` sets them).
- `EPOCH_PROVE_STATE_DIR` for the pid registry (default `${TMPDIR:-/tmp}/epoch-prove-$(id -u)`).

## 4. Rules for every task

- Read narrowly: `grep -n`, then `sed -n` ranges; never `cat` a whole large file. Each task lists what to read.
- Repository rules are in `CLAUDE.md`. In particular: stage files by name (never `git add -A`, `-u` or `.`), never
  stage the `labs` gitlink, Conventional Commits, no Co-Authored-By. Labs changes are made by committing inside `labs/`
  on top of the applied series, then `labs-patches/bootstrap.sh export`, then committing the new `.patch` file in the
  outer repository (`labs-patches/README.md`).
- Tasks T1, T2 and T3 run at the same time in the same checkout, on disjoint files. If `git commit` fails on
  `index.lock`, wait a few seconds and retry.
- aztec-rs: release builds only (`cargo test --release`). Build only what the task needs (no `make` catch-alls).
- **Lean testing:** the checks the task names, once each. No extra rigs, no pods.
- Commit when done, with the measurements in the message. Append your section to `EPOCH_PROVE_REPORT.md` in one
  `cat >>` (never rewrite it): what was done, the commits, deviations and why, measurements, what the next task needs.
  Your final message: at most 10 lines.

## 5. Tasks

### T1: the agent and the node know only an epoch prover (labs)

Replace `ZiskExecuteProver` with a prover that spawns `$EPOCH_PROVE_BIN_PATH prove <input> <out dir>` (section 3),
and remove ZisK from labs' yarn-project.

- **The prover.** `prover-client/src/zkvm/`: `EpochProveConfig` (`epochProveBinPath`, env `EPOCH_PROVE_BIN_PATH`;
  description says the script's contract in one sentence), `EpochProveBinProver` (file `epoch_prove_bin_prover.ts`),
  `UnconfiguredEpochProver` ("set EPOCH_PROVE_BIN_PATH"), `createZkvmProver(config)`. It writes the input to a temp
  dir, spawns the script with `detached: true` (its own process group), reads `proof`, `digest` and `steps=`, checks
  the digest against `inputs.expectedDigest`, and returns `EpochZkvmProofResult(proof, digest, steps)`. Errors are
  `ProvingError` with the tail of the output (retry false, as today). On abort: `process.kill(-pid, 'SIGINT')`,
  reject with `AbortError` at once, and SIGKILL the group if it is still alive 60 s later. `FAKE_PROOF_BYTES` and
  `ZISK_PUBLIC_OUTPUT_BYTES` go (the script owns them).
- **Renames:** `PROVER_NODE_EPOCH_PROOF`'s `zisk-execute` → `zkvm` (`prover-node/src/config.ts`, `factory.ts`), the
  orchestrator's `EpochProofMode` (`epoch-zkvm-prover.ts` and its test), every description and comment that says ZisK
  or ziskemu. `foundation/src/config/env_var.ts`: drop `ZISK_EPOCH_ELF` and `ZISKEMU`, add `EPOCH_PROVE_BIN_PATH`.
  `aztec/src/cli/cmds/start_prover_agent.ts` uses the new mappings.
- **e2e:** `end-to-end/src/fixtures/e2e_prover_test.ts` takes `EPOCH_PROVE_BIN_PATH` (with
  `PROVER_NODE_EPOCH_BUILDER_BIN`) instead of the ELF and ziskemu; `full.test.ts`'s comments name
  `EPOCH_PROVE_BIN_PATH` and `EPOCH_REAL_PROOFS=0`.
- **Done when:** `grep -rni zisk` over `labs/yarn-project/*/src` finds nothing (except generated or vendored files, if
  any: list them in the report).
- **Tests (lean):** rewrite `zisk_execute_prover.test.ts` as `epoch_prove_bin_prover.test.ts` with a stub script, five
  cases at most: success (proof, digest, steps; the script got the input), a failing script (the tail is in the
  error), a digest mismatch, a missing binary, and abort (a stub that starts a child trapping SIGINT and writing a
  marker: the marker appears, so the group got SIGINT). Drop the recorded-epoch test (T4 runs the real thing). Run that
  file, `epoch-zkvm-prover.test.ts` and `prover-node/src/config.test.ts`, and type-check the changed packages. Nothing
  else.
- **Commit:** one labs commit (`refactor: the agent proves epochs through EPOCH_PROVE_BIN_PATH, with no ZisK in the
  node or the agent`), exported as patch 0026, and the outer commit of the patch file.
- **Read:**
  - `labs/yarn-project/prover-client/src/zkvm/config.ts`, `zisk_execute_prover.ts`, `index.ts` (small, whole);
    `zisk_execute_prover.test.ts` lines 1-60 and 100-130.
  - `prover-client/src/proving_broker/proving_job_controller.ts` around line 134 (how the prover is called).
  - `prover-client/src/config.ts` 10-30, 80-90; `prover-client/src/prover-client/prover-client.ts` 20-25, 200-210.
  - `prover-client/src/orchestrator/epoch-zkvm-prover.ts` 40-60, 95-120; its test: `grep -n -i zisk`.
  - `prover-node/src/config.ts` 40-50, 130-150; `factory.ts` 198-210; `prover-node.ts` 178-182.
  - `aztec/src/cli/cmds/start_prover_agent.ts` 1-40; `foundation/src/config/env_var.ts` 420-427.
  - `end-to-end/src/fixtures/e2e_prover_test.ts` 48-70, 283-295; `end-to-end/src/single-node/prover/server/full.test.ts`
    30-50.
  - `labs-patches/README.md` (commit and export); `labs/CLAUDE.md` and `labs/yarn-project/CLAUDE.md` for the test and
    type-check commands (run labs commands through `scripts/labs_env.sh`).

### T2: the script, the verify command, and the runpod bundle (aztec-rs)

- **`aztec-zisk verify`** (`aztec-rs/zisk/script`): `aztec-zisk verify --vk <vk.json> --calldata <json> --out-dir <dir>`.
  It checks that the calldata's `programVK` equals the VK file's and that both `rootCVadcopFinal`s equal
  `zisk_pilfflonk_verifier::ROOT_C_VADCOP_FINAL`, runs `verify_program`, decodes the digest from `publicValues` (the
  inverse of `keys.rs`'s `solidity_public_values`; every byte after the digest must be zero), and writes `proof`
  (`proofBytes`) and `digest` to the out dir. It prints its duration. Dependencies: `zisk-pilfflonk-verifier` with
  `host`, `aztec-crypto` (`advice::InPlace`), `serde_json`, `hex`.
- **`aztec-zisk vkey -o <file>` without `--input`** writes `{"programVK", "rootCVadcopFinal"}` as JSON (today `-o`
  needs `--input`). With `--input` it stays as it is.
- **`epoch_prove.sh`** (section 3).
- **`zisk_runpod_prepare.sh`:** copy `epoch_prove.sh` to the bundle's root; for each distinct ELF write
  `elf/<guest>.vk.json` with `aztec-zisk vkey -o`, in parallel with the other slow steps and cached by the ELF's
  content and ZisK's version, as the asm-cache is (`prepare-scripts`: parallel and incremental); add the VK files to
  `BUILD_INFO`'s sha256 list; document them in the header. A bundle for the network needs a chonk-epoch job (for
  example `--job epoch-32 --program chonk-epoch --run corpus/live-m2/epoch-32-sha256/run.bin`) so that the fat ELF is
  in it.
- **`zisk_e2e.sh`:** export `EPOCH_PROVE_BIN_PATH=$here/scripts/epoch_prove.sh`, `EPOCH_REAL_PROOFS=0` and
  `EPOCH_ELF=<the thin-LTO ELF>` instead of `ZISK_EPOCH_ELF` and `ZISKEMU`; update its header.
- **Tests (lean):**
  - `cargo test --release -p <aztec-zisk's package>`: one test verifies
    `l1-contracts/test/fixtures/zisk_epoch_pilfflonk.json` with a VK file made from its keys and checks the digest
    equals the fixture's `digest`; one with a changed proof byte fails; one with another `programVK` fails. Record the
    verify time on that fixture (budget 2 s).
  - `bash -n` on the script; `epoch_prove.sh prove` in fake mode once on
    `aztec-rs/target/zisk-work/runpod-epoch-32-sha256/input.bin` with `EPOCH_ELF` set to the fat ELF
    (`zisk.sh elf --program chonk-epoch`; build it with `zisk.sh build --program chonk-epoch` if it is older than its
    sources). If that input is stale for the current guest, say so and leave it to T4. Then `check` in real mode with
    no coordinator (fails with a clear reason) and `abort` with nothing running (exit 0).
  - Do not run `zisk_runpod_prepare.sh` (T4 does).
- **Commit:** one or two aztec-rs commits (`feat(aztec-rs): ...`), with the verify time.
- **Read:**
  - `aztec-rs/zisk/script/src/main.rs` 25-60 and 495-515; `keys.rs` 1-60 and 110-170; `zisk/script/Cargo.toml`.
  - `aztec-rs/crates/zisk-pilfflonk-verifier/tests/vector.rs` 1-45; `src/lib.rs` 15-45.
  - `labs/yarn-project/prover-client/src/zkvm/zisk_execute_prover.ts` 40-65 and 120-156 (what fake mode does today;
    T1 removes it, so read it early or with `git show HEAD:<path>`).
  - `aztec-rs/scripts/zisk_runpod.sh` 100-150 (environment) and 395-410 (`worker_states`), 619-650 (`remote_prove`);
    `runpod_lib.sh` 270-285 (the steps line).
  - `aztec-rs/scripts/zisk_runpod_prepare.sh` 1-80, 128-140, 196-266; `zisk_e2e.sh` (60 lines).
  - `ZISK_PRODUCTION_SETUP.md` sections 4 and 6.

### T3: the pod scripts (aztec-rs/scripts/pod, node_bundle_prepare.sh)

- **`node_bundle_prepare.sh`:** no ELF. Drop its build job, the `elf/` directory, the copy, its sha256 in `MANIFEST`,
  `ZISK_EPOCH_ELF` in the `aztec` wrapper, and the header's mentions.
- **`pod_a.sh`:** `PROVER_NODE_EPOCH_PROOF=zkvm`; `PROVER_BROKER_JOB_MAX_RETRIES=1` in `start_prover` (no resend of a
  job whose agent died); `setup` no longer checks an ELF; header.
- **`pod_b.sh`:**
  - `EPOCH_PROVE_BIN_PATH`, default `$HOME/zisk-runpod/epoch_prove.sh`; `EPOCH_REAL_PROOFS` passes through (unset
    means the script's default, real). Drop `ZISKEMU` and the ELF.
  - `setup` checks the script exists and is executable (ZisK itself comes from the zisk-runpod bundle, as now).
  - `start` runs `$EPOCH_PROVE_BIN_PATH check` first and refuses to start the agent if it fails (in real mode, that is
    `serve` not running or its workers not ready), then starts the agent with `EPOCH_PROVE_BIN_PATH` exported.
  - `stop` stops the agent, then runs `$EPOCH_PROVE_BIN_PATH abort` (the script runs in its own process group, so it
    outlives the agent).
  - `status` prints the mode (real or fake) and the script's path.
  - Headers.
- **Tests (lean):** `bash -n` on the three scripts. Nothing else (T4 runs them).
- **Commit:** one aztec-rs commit.
- **Read:**
  - `aztec-rs/scripts/pod/pod_b.sh` 1-60, 75-135, 190-260.
  - `aztec-rs/scripts/pod/pod_a.sh` 1-30, `grep -n "ELF\|elf"`, 286-300.
  - `aztec-rs/scripts/pod/pod_lib.sh` 115-175 (`proc_start`, `proc_stop`).
  - `aztec-rs/scripts/node_bundle_prepare.sh` 1-60, 114-124, 210-252, 270-292.

### T4: one pass on the dev host (after T1-T3)

Only what shows the pieces fit; the pods are the real test.
1. `aztec-rs/scripts/zisk_e2e.sh --fake-proofs` once: the full prover test through `EPOCH_PROVE_BIN_PATH`.
2. `aztec-rs/scripts/zisk_runpod_prepare.sh` with one chonk-epoch job (fat LTO), and `node_bundle_prepare.sh`. Record
   their times, the VK file, and the bundles' sizes.
3. A short dev-host rehearsal in fake mode: `PROFILE=fast pod_a.sh start` and `pod_b.sh start` from the node bundle,
   with `EPOCH_REAL_PROOFS=0` and `EPOCH_PROVE_BIN_PATH` set to the runpod bundle's script (the default path does not
   exist on the dev host; use its own `DATA_DIR`). Wait until one epoch is proven (the proven tip moves in
   `pod_a.sh status`), check `pod_b.sh status`, then `pod_b.sh stop` while a proof runs if one does (no `ziskemu` left
   behind), `pod_a.sh stop`, `pod_a.sh reset --yes`.
4. `epoch_prove.sh check` in real mode on the dev host: it fails clearly (no `serve`).

Fix what breaks, in the task's files, with a commit each. Report the timings.

## 6. Later: on the pods (not in this plan's tasks)

The runbook gets these steps; the user or an agent runs them:
- `zisk_runpod.sh serve` on pod B, then `pod_b.sh start` (real mode).
- An epoch proven for real: the times of `remote prove`, `export-solidity-calldata` (budget 1 s) and `aztec-zisk
  verify` (budget 2 s), from the script's stderr in the agent's log.
- An abort: `pod_b.sh stop` during a proof. The worker returns to idle (`zisk_runpod.sh status`), the coordinator's log
  shows the job cancelled, and `/dev/shm` does not grow over several aborts.
- A proof slower than the window (load the network, or a slower GPU): the session ends at the deadline, the job is not
  sent again, the network reorgs and recovers.
- L1's real verifier (`ZiskEpochVerifier` with the VK file's keys) is a later step.

## 7. Report

`EPOCH_PROVE_REPORT.md` exists already, with its header and a section "Decisions for the user". Each task appends its
own section (section 4); an item a task could not settle goes in its section under "For the user".
