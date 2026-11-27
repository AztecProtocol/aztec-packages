Written for: the user, who owns this work. Plan: `EPOCH_PROVE_PLAN.md`.

# Epoch proofs through one script: report

## Decisions for the user

(None yet.)

## T3: the pod scripts (commit 0d750fd856)

Done: `bash -n` passes on `pod_a.sh`, `pod_b.sh` and `node_bundle_prepare.sh`; nothing else was run.
- `node_bundle_prepare.sh`: no ELF (build job, `elf/` directory, copy, MANIFEST sha256, `ZISK_EPOCH_ELF` in the `aztec` wrapper, header mentions); the header says the agent spawns the zisk-runpod bundle's script.
- `pod_a.sh`: `PROVER_NODE_EPOCH_PROOF=zkvm`, `PROVER_BROKER_JOB_MAX_RETRIES=1` in `start_prover`, `setup` no longer checks an ELF, header.
- `pod_b.sh`: `EPOCH_PROVE_BIN_PATH` (default `$HOME/zisk-runpod/epoch_prove.sh`) replaces `ZISKEMU` and the ELF. `setup` checks the script is executable. `start` runs `$EPOCH_PROVE_BIN_PATH check` (after the already-running test, before the broker warning) and dies if it fails, then exports `EPOCH_PROVE_BIN_PATH`. `stop` stops the agent, runs `abort` (only if the script is executable; a failed abort is a warning), then stops the tunnel. `status` prints the mode (`EPOCH_REAL_PROOFS`, unset = real) and the script path. `EPOCH_REAL_PROOFS` is not exported by pod_b: the agent inherits it from the caller's environment, so set it on the `pod_b.sh start` command line for fake mode.
- `pod_lib.sh`: untouched.

Deviations: none. For T4: `start` on an already-running agent skips `check`; the `ZISKEMU` variable is gone from pod_b (the script reads its own); other docs (runbook) may still mention `ZISKEMU`/the bundle ELF, which I did not touch.

## T1: the agent and the node know only an epoch prover (labs)

**Done.** labs commit `24e75ba7` (patch `labs-patches/0026-refactor-the-agent-proves-epochs-through-EPOCH_PROVE.patch`), outer commit `a07423483a`. The `labs` gitlink was not staged.

- `prover-client/src/zkvm/`: `EpochProveConfig` / `epochProveConfigMappings` (`epochProveBinPath`, env `EPOCH_PROVE_BIN_PATH`), `EpochProveBinProver` (`epoch_prove_bin_prover.ts`), `UnconfiguredEpochProver`, `createZkvmProver(config)`. `zisk_execute_prover.ts` and its test were `git mv`ed. `FAKE_PROOF_BYTES` and `ZISK_PUBLIC_OUTPUT_BYTES` are gone.
- Prover behaviour: makes a temp dir with `input.bin` and an (already created) `out/` dir, spawns `<bin> prove <work>/input.bin <work>/out` with `detached: true`, takes `steps=<n>` from the combined stdout/stderr, reads `out/proof` and `out/digest` (32 bytes, checked against `inputs.expectedDigest`), and returns `EpochZkvmProofResult(proof, digest, steps)`. Non-zero exit gives `ProvingError` with the output tail (2000 chars); a missing binary gives `ProvingError("Cannot run ...")`; a missing `proof`/`digest` file or a missing `steps=` line also gives `ProvingError`. Abort: `process.kill(-pid, 'SIGINT')`, rejects with `AbortError` at once, SIGKILL to the group after 60 s if the script has not exited. The temp dir is removed after the script exits (after an abort the removal waits for the script, so it never loses its files under it).
- Renames: `PROVER_NODE_EPOCH_PROOF` `zisk-execute` to `zkvm` (`prover-node` config/factory/prover-node.ts), `EpochProofMode` in `epoch-zkvm-prover.ts` and its test, `env_var.ts` (`ZISK_EPOCH_ELF`, `ZISKEMU` out; `EPOCH_PROVE_BIN_PATH` in), `start_prover_agent.ts`, `prover-client` config types.
- e2e: `e2e_prover_test.ts` takes `PROVER_NODE_EPOCH_BUILDER_BIN` and `EPOCH_PROVE_BIN_PATH` (the latter must exist as a file); `full.test.ts` comments name `EPOCH_PROVE_BIN_PATH` and `EPOCH_REAL_PROOFS=0` and no longer name `zisk_e2e.sh`.
- `grep -rniE zisk` over all of `labs/yarn-project` (excluding node_modules/dest) finds nothing. No generated or vendored exceptions.

**Deviation:** I also updated `labs/CHANGELOG-OPERATORS.md` (outside yarn-project, in the same labs commit): it documented `zisk-execute`, `ZISK_EPOCH_ELF` and `ZISKEMU`, which no longer exist.

**Tests (each once):** `epoch_prove_bin_prover.test.ts` (5: success, failing script tail, digest mismatch, missing binary, abort with a child that traps SIGINT and writes a marker) and `epoch-zkvm-prover.test.ts` (9): 14 passed. `prover-node/src/config.test.ts`: 8 passed. Type-check: `yarn build` from `labs/yarn-project` (all packages, incremental tsgo, 60 s) succeeded. No e2e run. The recorded-epoch test was dropped.

**For T4 / the other tasks:**
- The agent passes absolute paths in a fresh temp dir under `os.tmpdir()`; the script receives `<out dir>` already created and must write `proof` (6,752 bytes) and `digest` (exactly 32 bytes) in it, and print `steps=<n>` on stdout (the first `steps=<digits>` match in the output wins, so the real-mode script should print it once, and not in log lines that would come earlier, such as ziskemu's own metrics).
- Env of the agent process is inherited by the script, so `EPOCH_REAL_PROOFS`, `EPOCH_ELF`, `ZISK_COORDINATOR_URL` etc. are set on the agent's environment (pod B), not through node config.
- Node/agent run with `PROVER_NODE_EPOCH_PROOF=zkvm` and `EPOCH_PROVE_BIN_PATH=<script>`; any pod script or doc still using `zisk-execute`, `ZISK_EPOCH_ELF` or `ZISKEMU` for the node/agent must change (T3's files).
- For the e2e, `zisk_e2e.sh` must export `EPOCH_PROVE_BIN_PATH` (the script) and `EPOCH_REAL_PROOFS=0` instead of `ZISK_EPOCH_ELF`/`ZISKEMU`.

## T2: the script, the verify command, and the runpod bundle

Commits: `bb43cfa0f4` (aztec-zisk `verify`, `vkey -o` alone) and `e3c2d5bccc` (`epoch_prove.sh`, `worker_states` moved to
`runpod_lib.sh`, prepare, e2e).

What was done:
- `aztec-zisk verify --vk <vk.json> --calldata <json> --out-dir <dir>` (`zisk/script/src/verify.rs`): compares the
  calldata's `programVK` with the VK file's, both `rootCVadcopFinal`s with `ROOT_C_VADCOP_FINAL`, runs `verify_program`,
  decodes the digest from `publicValues` (every public value must fit 32 bits, every output byte after the digest must be
  zero), writes `proof` (6,752 bytes) and `digest` (32 bytes), prints `verified in <s>s, digest: 0x...`.
- `aztec-zisk vkey -o <file>` without `--input` writes `{"programVK", "rootCVadcopFinal"}` (checked on
  honk-default-thin-lto.elf: 20 s, mostly the ROM setup). With `--input` it is unchanged.
- `scripts/epoch_prove.sh prove|abort|check` as in section 3. `prove` re-execs itself under `setsid` unless it already
  leads its process group, and registers its pid (= pgid) in `EPOCH_PROVE_STATE_DIR`. Real mode calls `abort` for every
  other registered call first. Intermediates are in `<out dir>/work.XXXX` (removed on success, kept with the logs on
  failure). stdout is only `steps=<n>`.
- `zisk_runpod_prepare.sh`: copies `epoch_prove.sh` to the bundle root; `elf/<guest>.vk.json` per distinct ELF, derived in
  the background in parallel with the asm setups (runs even with `--no-asm-check`), cached in
  `target/zisk-work/vk-cache-by-elf/<key>.vk.json` (key = ELF + `cargo-zisk-dev --version`, as `asm_key`); VK files are in
  BUILD_INFO's sha256 list; header documents them.
- `zisk_e2e.sh` exports `EPOCH_PROVE_BIN_PATH`, `EPOCH_REAL_PROOFS=0`, `EPOCH_ELF` (thin LTO).

Deviations:
- `zisk_e2e.sh` still passes `ZISKEMU` (the script reads it; it is how a custom `$ZISKEMU` reaches the script). It no
  longer passes `ZISK_EPOCH_ELF`.
- Extra variable `AZTEC_ZISK` (default `bin/aztec-zisk` next to the script, else `aztec-zisk` on the PATH).
- `check` in real mode requires every worker in state 1 (ready), not 6 (connected, no program set up): a worker without
  the program cannot prove the ELF. It also checks the coordinator's TCP port from `ZISK_COORDINATOR_URL`.
- Fake-mode test on the fat ELF and `target/zisk-work/runpod-epoch-32-sha256/input.bin` was not possible: the fat ELF
  (Nov 24 02:10) is older than the guest sources, and that input (Nov 22) and the newest job-cache inputs fail on both the
  fat and the thin ELF with `the epoch frame does not decode`. The script reports this clearly (exit 1, ziskemu's panic
  and "ziskemu failed on <input>"). I did not rebuild the fat ELF (4 min) since the input is stale either way; T4 needs a
  fresh input (e.g. from the live builder) and a fat build. The fake success path was tested with a stub ziskemu.

Measurements:
- `cargo test --release -p aztec-zisk`: 11 pass. Verify on `l1-contracts/test/fixtures/zisk_epoch_pilfflonk.json`: 9 ms
  (test and CLI), digest equals the fixture's `digest`. Changed proof byte: "does not verify"; other `programVK`: "another
  program".
- `bash -n` on all changed scripts. Fake `prove` with a stub ziskemu: exit 0, `steps=1234`, proof 6,752 bytes, digest 32
  bytes. `abort` of a running fake call (SIGINT to the group): the call exits 130 in 1 s, registry cleared, no stray
  processes. `abort` with nothing running: exit 0. `check` fake: exit 0; real without coordinator: exit 1,
  "the coordinator does not answer at http://127.0.0.1:7000 (is zisk_runpod.sh serve running?)".
- Not measured: `export-solidity-calldata` duration (no proof file here; the user's budget is 1 s), the real `prove`
  path, `zisk_runpod_prepare.sh`.

For T4:
- Build the bundle with a chonk-epoch job and fat LTO, so `elf/chonk-epoch-default.elf` and
  `elf/chonk-epoch-default.vk.json` exist; the script's defaults point there.
- `prove` needs `cargo-zisk`, `cargo-zisk-dev`, `aztec-zisk` (bundle `bin/`) and `~/.zisk/provingKey` is not used by it
  (the VK file carries both keys). `check` is the first thing to run on the pod once `serve` is up.
- Prove aborts: only SIGINT to the group (`epoch_prove.sh abort`); a caller that kills the script with SIGTERM also gets
  an INT forwarded to the group by the script's trap. Never kill it with SIGKILL.
- A script started as a background job of a non-interactive shell (`cmd &`) inherits an ignored SIGINT and cannot be
  aborted; the agent's `spawn` is not affected, but tmux/`&` test launches are.

## T4: one pass on the dev host

No fixes were needed; no commit. Every step passed. Run dirs: `aztec-rs/runs/epoch-prove-t4-e2e/` (e2e log), `aztec-rs/runs/t4-prepare.log`,
`aztec-rs/runs/t4-rehearsal/` (`env.sh`, `a-start.log`, `pod-b/logs/agent.log`; pod A's data dir was removed by `reset --yes`).

| Step | Result |
|---|---|
| 1 `zisk_e2e.sh --fake-proofs` | passed: 4 tests, 144 s test time (whole script, with the thin-LTO guest build check and the epoch-builder build, about 3.5 min). The prover agent ran `epoch_prove.sh` (`prover-client:epoch-prove-bin Proved the epoch`, epoch 1: 56,910,251 steps, 6,752 proof bytes, 7.7 s). It ran concurrently with step 2's prepare |
| 2a `zisk_runpod_prepare.sh -o target/zisk-runpod-t4 --keep-dir --job epoch-32 --program chonk-epoch --run corpus/live-m2/epoch-32-sha256/run.bin --seed .../seed.bin` | passed, **388 s** (includes the fat-LTO ELF rebuild, which was stale, and the e2e running beside it). Job: 139,912,144 steps, public output equal to the expected one (digest `b773bedc...2736fd`). Bundle dir 497 MB (`target/zisk-runpod-t4`), tarball 176 MB. Contents: `epoch_prove.sh`, `bin/aztec-zisk` (2.1 MB), `elf/chonk-epoch-default.elf` (18.4 MB), `elf/chonk-epoch-default.vk.json`, `inputs/epoch-32.input.bin` (23.1 MB), `asm-cache/`; BUILD_INFO lists the VK file's sha256 and `dirty no` |
| 2b `node_bundle_prepare.sh -o target/node-bundle-t4` | passed, **108 s** on a new directory (rsync of 1.76 GB; a rerun takes seconds). 2243 MB, no `elf/` directory, no ZisK in MANIFEST or `bin/aztec`; `aztec --version` and `aztec-wallet --version` run |
| 3 fake-mode rehearsal (`PROFILE=fast PORT_BASE=28000`, `BROKER_URL=http://127.0.0.1:28081`, `EPOCH_REAL_PROOFS=0`, `EPOCH_PROVE_BIN_PATH=target/zisk-runpod-t4/epoch_prove.sh`, both pods from `node-bundle-t4`, own `DATA_DIR`s, every command under systemd-run 3200% / 50G) | passed. Pod A `start` 81 s (deploy 47 s); pod B `check` passed in `start`, agent up in 7 s, `~/.bb-crs` unchanged. The agent took job 0 (epoch 0, 1,369,951 steps, script 1.6 s) at 19:55:37 and job 1 (epoch 1, 3,175,727 steps, 1.7 s) at 19:56:50; `pod_a.sh status` then showed `proven block 8 (checkpoint 8)`, `pod_b.sh status` showed the mode (fake) and script path and the job lines. 0 `ERROR` lines in the agent log. `pod_b.sh stop` (its abort step ran with nothing running: a fake proof lasts 2 s of every 72 s epoch, so a stop during a proof was not caught), `pod_a.sh stop`, `reset --yes`: clean; no anvil, node, ziskemu or epoch_prove process, no listener on :28xxx |
| 4 `epoch_prove.sh check` real mode, no `serve` | exit 1 in 0.04 s: `epoch_prove: the coordinator does not answer at http://127.0.0.1:7000 (is zisk_runpod.sh serve running?)`. Fake mode `check`: exit 0 |

Extra (one run, 26 s): `EPOCH_REAL_PROOFS=0 epoch_prove.sh prove inputs/epoch-32.input.bin <dir>` on the new bundle: exit 0, `steps=139912144`, `proof` 6,752 bytes, `digest` 32 bytes equal to the prepare's expected output. So the fresh fat ELF and the fresh input decode (the T2 "frame does not decode" was the stale ELF and input).

VK file (`elf/chonk-epoch-default.vk.json`, 180 bytes):
`{"programVK": "0xe4dc53fc2274eca8fb87a9dbe701fdf654594632072884a94226c89baeb02ff0", "rootCVadcopFinal": "0xedf3a1f810d95764e99c0db7affc52918f3bbc7444f222891d1675897a63cb2d"}`.

For the pod run:
- The dev-host fake rehearsal cannot show the real path: `remote prove`, `export-solidity-calldata` (the 1 s budget is still unmeasured) and `aztec-zisk verify` on a proof of this ELF have not run. The VK's `programVK` must be what the proof's calldata carries, or `verify` says "another program".
- Run `epoch_prove.sh check` first on pod B after `zisk_runpod.sh serve`; `pod_b.sh start` runs it and refuses to start the agent if it fails.
- The pod's `serve` must set up this fat-LTO ELF (the bundle's `elf/chonk-epoch-default.elf`): a prove of another ELF fails by design.
- Not exercised here: a stop of pod B during a real proof (abort by SIGINT through `cargo-zisk remote prove` and the coordinator's CancelJob); a `pod_b.sh stop` while a fake proof ran.
- Pod A in this rehearsal: epoch 0 was proven 1.6 s after the job started, 2 min 40 s after pod A's start (earlier rehearsal: 3.3 min).

Correction to the T4 section: `b773bedc...2736fd` is the sha256 of the job's 256-byte public output file (BUILD_INFO `outputs` line), not the digest. The
digest `epoch_prove.sh` wrote for the epoch-32 input is `0x242d29d994c4e66f42ddb3fb57d95dba0fe8324c9fed6f18c861d8c56aeb8dcf`; the prepare's check that the
guest's public output equals the expected one passed ("equal to the expected output"), and the extra `prove` run did not compare the digest separately.

## After T4

- `pod_a.sh tunnel <pod B ssh target> [-p <port>]` (`a8a69ce145`): the broker forward opened from pod A's side
  (`ssh -R`), for a pod A that pod B cannot reach, such as the dev host. Pod B's 127.0.0.1:8081 (the agent's default
  `BROKER_URL`) then reaches pod A's broker. Checked with `bash -n` and the argument errors only; the forward itself
  runs first on a pod.
- `POD_NETWORK_RUNBOOK.md` and `RUNPOD_DEPLOY.md` (section 1.2) describe the zisk-runpod bundle on pod B, `serve`,
  `epoch_prove.sh`, fake proofs, the reverse tunnel, and what to measure on the first pod run.
