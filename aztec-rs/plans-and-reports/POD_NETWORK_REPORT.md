# A single-node network on two pods: report

Written for: the user, who owns this work.

## Decisions for the user

Collected by the leader from the task sections below (T1, T2, T4 and T5 left none).

All five tasks pass. With `fast`, the empty epoch 0, a 6-tx epoch and an empty epoch after an agent restart were all
proven and accepted on L1, 12 to 25 s after each epoch's last checkpoint. Commits: `1d2e27c34c`, `21b8b3e524`,
`5aae347085`, `9d0f5ba432`, `8cd5f00aca`.

0. **Done (T9): the L1 priority fee no longer climbs.** Pod A sets `L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI=1` and
   `L1_GAS_PRICE_MAX=1`. In this labs version the first variable is only a floor, so the cap does the work.
   - A checkpoint now costs 0.00028 ETH and a proof 0.00044 ETH. The accounts last about 4,900 days (sequencer) and
     18,800 days (prover).
   - Caveat: a replacement tx would also be capped at 1 gwei, so anvil would refuse it. That never happened in the
     run, because anvil mines every tx in the next block.

   The original finding (T7):
   - The publishers raise their priority fee by 20% over the last one, and on anvil the only earlier txs are their own,
     so the fee compounds to the 2000 gwei cap. It reached 17.8 gwei after 15 txs in T6, and 2000 gwei in T7.
   - At the cap a checkpoint costs about 0.5 ETH, so the sequencer's 10,000 ETH lasts about 2.5 days with 12 s slots.
   - Proposed fix: `L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI` on both nodes.

   Also, the `real` profile has never been run.

   **Done since:** item 1 (T6, labs patch 0025), the RPC clock reset in item 2 (T6), the 72 s-epoch `fast` profile
   (T7), and the guest's exact slope tape (T8).

1. **The broker inside the prover node (needs a labs patch).** Pod A runs the broker as its own process, because the
   CLI refuses `--prover-node --prover-broker`. `aztec_start_action.ts:52` turns `--prover-node` into `--node`, and
   `start_prover_broker.ts:27` then refuses `--node`.
   - With a separate broker, the epoch input crosses an HTTP request and hits the broker client's fixed 50 MiB request
     limit (`proving_broker/rpc.ts:30`). After base64 and URI encoding, that is about 37 MB of raw input.
   - With the broker inside the prover node, the input travels only in the agent's response, which has no such limit.
   - The fix is a one- or two-line patch in the labs series.
2. **The anvil clock.** On anvil's chain id, the upstream deploy fixes anvil's block interval at 12 s and jumps L1 to L2
   slot 1 (`deploy_aztec_l1_contracts.ts:608-616`, `:675-695`). That leaves L1 up to one L2 slot ahead of the wall
   clock, and the sequencer's preflight then always fails. `deploy` now restarts anvil to clear both, but a restarted
   anvil loses its history.
   - Proposed instead, in the scripts only: wait until the wall clock passes the head, then call
     `anvil_removeBlockTimestampInterval` and `anvil_setTime`.
   - Then put `--slots-in-an-epoch` back to 32, for mainnet-like L1 finality. T3 set it to 1 because the finalized
     reads failed for about 13 minutes after the deploy's anvil restart.
3. **The `real` profile has not been run,** on the user's instruction. Its 72 s slots, 10 blocks per checkpoint and
   `_prodlike` limits have not been exercised at runtime.
4. **A labs bug, not fixed:** after a restart, the sequencer logged `kzg.blobToKzgCommitment is not a function` while
   re-checking a blob transaction it had reloaded. It cleared on its own here.
5. **The broker port listens on every interface.** On the pods, block `PORT_BASE`+81 at the network level, or reach the
   broker only through `pod_b.sh tunnel`.
6. **Leader's correction to T5's input-size note.** T5 says the 37 MB limit fits "about 11 txs". It got that by
   dividing the 6-tx epoch's 19.5 MB by 6, with no per-tx measurement.
   - The empty epoch's input is 5 KB, and the ZisK e2e epoch (2 txs, with public calls) was 23 MB. So the size depends
     on the tx mix and has a large fixed part once an epoch has any tx; it is not about 3 MB per tx.
   - Item 1 removes the limit, so this only matters while the broker is a separate process.


## T1. node_bundle_prepare.sh

Commit `1d2e27c34c`: `aztec-rs/scripts/node_bundle_prepare.sh [-o <dir>] [--tar]`. Default `<dir>` is
`aztec-rs/target/node-bundle` (gitignored through `aztec-rs/.gitignore`'s `/target`). Scratch logs and lists go to
`<dir>.work/` (outside the bundle).

### Layout

```
<dir>/tree/       the repository's runtime paths, symlinks kept:
                    labs/yarn-project   dockerignore files + node_modules (+ workspace-local node_modules)
                    barretenberg/ts/{bb.js,bb.js-api,bb-avm-sim,cdb}, native-packages/{wsdb,kvdb}/ts,
                    ipc-runtime/ts, l1-contracts/l1-artifacts, protocol/constants-codegen,
                    noir-projects/fnd/*/dist, noir/packages/{acvm_js,noirc_abi,types,noir_codegen}
                    barretenberg/ts/node_modules, l1-contracts/node_modules, native-packages/*/node_modules, ...
<dir>/bin/        node anvil forge cast bb noir-execute aztec-epoch-builder (real files), aztec (wrapper)
<dir>/elf/chonk-epoch.elf
<dir>/scripts/    copy of aztec-rs/scripts/pod/
<dir>/MANIFEST
```

### Measurements (busy shared host, warm page cache)

| Run | Time | rsync transferred |
|---|---|---|
| first, from an empty directory (builder and ELF already built) | 22 s | 1,842,531,953 bytes |
| second, nothing changed | 9 s | 0 bytes |
| third, `--tar` (pigz, includes the checks) | 38 s | 0 bytes |

- Tarball `target/node-bundle.tar.gz`: 695 MB (663 MiB).
- Bundle: 2340 MB. yarn-project files 340 MB, yarn-project `node_modules` 766 MB, portal targets 380 MB,
  ancestor `node_modules` 356 MB, `bin` 478 MB (the ELF and pod scripts are the rest).
- The 9 s of an unchanged rerun is the rsync scans, the sha256 of the binaries and the checks.
- A cold first run also builds: `cargo build` and `zisk.sh build` run as parallel jobs with the staging, and are
  incremental (nothing to rebuild here, so I did not time a rebuild).

### Step-7 checks

All pass: no broken symlink (after the dropped ones below), no absolute symlink, each portal link resolves to a real
path under `<dir>/tree`, each portal target finds every `dependencies` entry by walking up `node_modules` inside the
bundle (0 missing; 4 entries of the noir packages are unresolved in the dev tree too, so they are unused), and
`bin/aztec --version` prints `dev`.

### Deviations from the plan, and why

- **Portal targets are also read from the workspaces' own `node_modules`** (`labs/yarn-project/*/node_modules`,
  depth 2), not only `labs/yarn-project/node_modules`. `ivc-integration` and `noir-protocol-circuits-types` link
  `noir/packages/noir_codegen` there. This added a 13th target.
- **Nested targets are staged once** (the `packages/*` platform packages sit inside their parent target).
- **`labs-aztec-toolchain/bin/{bb,noir-execute}` from the dockerignore are not staged.** They are symlinks into the dev
  tree. `bin/bb` and `bin/noir-execute` replace them, and the wrapper sets `BB_BINARY_PATH` and
  `NOIR_EXECUTE_BINARY_PATH` to those. Everything else in the dockerignore translated cleanly: each `!/path` line
  becomes an rsync include with includes of its ancestors, `- *` last, `--prune-empty-dirs --delete-excluded`. The
  `*` in `!/yarn-project/*/dest/` works as an rsync wildcard. `/.version-manifest.json` comes along (that is where
  `aztec --version` gets `dev`).
- **8 dev-only symlinks are dropped from the staged copy**, because `find -xtype l` must be empty: the `.bin/aztec` and
  `.bin/noir-codegen`-style links to files the image does not ship (`aztec/scripts/aztec.sh`), and the links in
  `barretenberg/ts/node_modules` to sibling workspaces that are not portal targets (`wsdb-ref*`). They are recreated
  by rsync and dropped again on every run (they are 0 bytes). Any other broken link fails the script.
- **`fnd-hashes` is `missing` in MANIFEST.** `labs/labs-aztec-toolchain/fnd-hashes` does not exist in this tree
  (the file is written by `scripts/labs_fnd_hashes.sh`, which hashes nine components; I did not run it, it is not in
  T1). The MANIFEST line reads `fnd-hashes: missing` and fills in when the file exists.
- The root commit is marked dirty only for tracked changes outside `labs` (the patch series always leaves ` M labs`).
- `node` is whatever is first on the PATH (`/usr/bin/node`, v26.12.0), not the release image's pinned Node version.

### What T2 to T5 need to know

- **Layout and lookup:** `<dir>/{tree,bin,elf,scripts,MANIFEST}`, exactly. A script finds the bundle as the parent of
  its own `scripts/` directory (resolve symlinks first).
- **Refresh the pod scripts** after editing `aztec-rs/scripts/pod/` without rerunning the whole script:
  `rsync -a --delete aztec-rs/scripts/pod/ <dir>/scripts/`. Rerunning `node_bundle_prepare.sh` also does it (9 s).
- **Copy to a pod:** `rsync -az --delete <dir>/ <pod>:<dir on the pod>/` (compressed; the staging inside the script
  stays uncompressed). The script prints this line at the end. Or the tarball from `--tar`.
- **`bin/aztec` runs** `bin/node --no-warnings tree/labs/yarn-project/aztec/dest/bin/index.js "$@"` after setting:
  - `PATH=<bundle>/bin:$PATH` (so `anvil`, `forge`, `cast`, `bb` are found by the node's child processes)
  - `FOUNDRY_DISABLE_NIGHTLY_WARNING=1`
  - `UV_THREADPOOL_SIZE` (default 8)
  - `BB_BINARY_PATH` (default `<bundle>/bin/bb`) and `NOIR_EXECUTE_BINARY_PATH` (default `<bundle>/bin/noir-execute`)
  - `BB_WORKING_DIRECTORY` and `NOIR_EXECUTE_WORKING_DIRECTORY` (default `$AZTEC_BUNDLE_WORK` or
    `${TMPDIR:-/tmp}/aztec-bundle-<uid>`, then `/bb` and `/noir-execute`; created)
  - `PROVER_NODE_EPOCH_BUILDER_BIN` (default `<bundle>/bin/aztec-epoch-builder`) and `ZISK_EPOCH_ELF` (default
    `<bundle>/elf/chonk-epoch.elf`)
  - `LD_PRELOAD=libtcmalloc_minimal.so.4`, only when `ldconfig -p` lists it and `LD_PRELOAD` is unset
  - Every one except `PATH`, `FOUNDRY_DISABLE_NIGHTLY_WARNING` and `LD_PRELOAD` keeps a value already in the
    environment. `ZISKEMU` (pod B's agent) is not set: pod B installs ZisK itself.
- **Pod prerequisites:** Ubuntu 24.04, `libatomic1` (node), `libudev1` and `libcap2` (forge); `libtcmalloc-minimal4`
  is optional.
- **Time of the unchanged rerun is dominated by hashing, not rsync**, so scripts that call it in a loop should call
  the one-line `rsync` above instead.

**For the user:**
- `fnd-hashes` is absent in this tree, so MANIFEST records `missing`; say if the bundle should run
  `scripts/labs_fnd_hashes.sh` itself when it is.
- `node` comes from the dev host's PATH (v26.12.0); the release image pins a different Node version. Say if the bundle
  should use a pinned download instead.

## T2. Pod A, L1

Commit `21b8b3e524`: `aztec-rs/scripts/pod/{pod_lib.sh, pod_a.sh, profiles/real.env, profiles/fast.env}`.
`pod_a.sh` has `setup [--no-apt]`, `l1 start|stop|status`, `deploy` and `reset [--yes]`; the usage header lists them.

### Check (dev host, from `aztec-rs/target/node-bundle/scripts/pod_a.sh`, `PROFILE=fast`, `PORT_BASE=28000`, under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`, data in `aztec-rs/runs/pod-rehearsal-20261124T170724Z`)

| Step | Result |
|---|---|
| `setup --no-apt` | passes (glibc 2.39, node v26.12.0, anvil/forge/cast 1.8.5, `aztec dev`); warns that `libtcmalloc_minimal.so.4` is not installed on the dev host |
| `l1 start` | anvil up in under 1 s, block time 12 s |
| `deploy` | **37 s**; registry `0xa51c1fc2f0d1a1b8494ed1fe312d7c3a78ed91c0`, rollup `0xa85233c63b9ee964add6f2cffe00fd84eb32338f` |
| `deploy` again | no-op, 0.2 s ("already deployed") |
| `PROFILE=real deploy` | refused, exit 1 ("set up with PROFILE=fast, not real; run pod_a.sh reset") |
| `l1 stop`, `l1 start`, `deploy` | state dump 3.0 MB; the registry still has code (deploy reports "already deployed") |
| `l1 stop` | `ss -ltn \| grep 28545` empty |

`reset` was not exercised (not in T2's check list). `bash -n` is clean; shellcheck is not installed.

### Deviations

- **`l1 start` records `$DATA_DIR/profile`** (when absent), not only `deploy`. Anvil's block time comes from the profile, so
  otherwise `PROFILE=real deploy` against a fast anvil would be accepted. `deploy` records it again after a success.
  A failed first deploy therefore also needs `reset` to change profile.
- **`l1 status`** added (process and block number).
- `deploy` passes `--private-key <key 0>` explicitly instead of the mnemonic, so a `PRIVATE_KEY` in the environment cannot
  win.
- anvil also gets `--accounts 20` and `--gas-limit 60000000` (as labs' `startAnvil`), `--state-interval 60`.
- Profiles also carry the sequencer and validator limits (`SEQ_*`, `MAX_BLOCKS_PER_CHECKPOINT`,
  `CHECKPOINT_PROPOSAL_SYNC_GRACE_SECONDS`, `VALIDATOR_MAX_TX_PER_CHECKPOINT`) for T3. In `fast`, the devnet's slashing
  execution delay 1 and quorums 17 and 151 are kept. Each value's comment gives its `network-defaults.yml` line.
- Not done: anvil's memory (T5).

### What T3 and T4 need to know

- **Sourcing:** `source "$here/pod_lib.sh"` after `set -euo pipefail`, with `here` the script's directory. It sets
  `BUNDLE_DIR` (parent of `scripts/`, or the env), `PORT_BASE` (8000), `DATA_DIR` (`$HOME/aztec-pod`, made absolute),
  `POD_MNEMONIC` (anvil's), `run_dir`, `log_dir`, and puts `$BUNDLE_DIR/bin` first on `PATH`, so `aztec`, `anvil`, `cast`
  run by name. Its header lists the functions.
- **API:** `say`, `die`, `as_root`, `require_bundle`, `port <anvil|seq|seq_admin|prover|prover_admin>`, `rpc_url`,
  `load_profile` (exports the profile's variables and `PROFILE`; refuses a `PROFILE` that differs from the recorded one),
  `record_profile`, `key_of <i>`, `address_of <i>`, `has_code <addr>`, `proc_start <name> <cmd...>`, `proc_running`,
  `proc_pid`, `proc_stop <name> [timeout s, 30]`, `proc_status`, `proc_names`, `proc_logs <name> [tail options]`,
  `wait_ready <name> <timeout s> <cmd...>`.
- **Processes:** `proc_start` runs the command with `setsid` (pgid = pid), the current environment plus `POD_PROC=<name>@<DATA_DIR>`,
  appends stdout and stderr to `$DATA_DIR/logs/<name>.log`, writes `$DATA_DIR/run/<name>.pid`, and is a no-op when the name
  runs. `proc_running` checks the tag in `/proc/<pid>/environ`, so a reused pid does not count. `proc_stop` signals the
  whole group (children such as `aztec-epoch-builder` included). `wait_ready` fails with the log tail if the process dies.
  `reset` stops every `run/*.pid` process, so T3's processes are covered if they use `proc_start`.
- **Ports** (offsets from `PORT_BASE`): anvil +545 (127.0.0.1), sequencer +80/+880, prover +81/+881. Pod default 8000, dev host 28000.
- **Keys** (`POD_MNEMONIC`): index 0 deployer (`DEPLOYER_INDEX`), 1 validator, sequencer publisher and coinbase
  (`VALIDATOR_INDEX`), 2 prover publisher (`PROVER_INDEX`).
- **DATA_DIR layout:** `profile` (name), `l1-contracts.json` (deploy's JSON: `registryAddress`, `rollupAddress`, `inboxAddress`,
  ... as `aztec deploy-l1-contracts --json` prints them), `anvil/state.json`, `logs/{anvil,deploy,...}.log`,
  `run/*.pid`. T3 should add `blobs/`, `sequencer/` and `prover/` beside them.
- **Profile use:** call `load_profile` in every command; the `ETHEREUM_SLOT_DURATION` etc. it exports are the values deploy used
  unless the environment overrides them later (only the profile name is recorded, not the resolved values).
- `bin/aztec` (T1's wrapper) already sets the bb, noir-execute, epoch-builder and ELF paths, so T3 only passes the node's own
  environment (L1 RPC, registry from `l1-contracts.json`, keys, ports, blob dirs).
- anvil restarts from its dump; a SIGKILL loses up to 60 s of L1 (`--state-interval`). Do not warp anvil.
- Deploy of the L1 contracts took 37 s with 12 s blocks, so no automine switch is needed.
- Running from the repo instead of a bundle needs `BUNDLE_DIR` (there is no `bin/` next to `aztec-rs/scripts/pod/`).

**For the user:**
- none

## T3. Pod A, nodes

Commit `5aae347085`: `aztec-rs/scripts/pod/{pod_a.sh, pod_lib.sh}`. `pod_a.sh` gains `start`, `stop [--keep-l1]`, `status` and
`logs <name> [tail options]`; the usage header lists them.

### Check (dev host, from `aztec-rs/target/node-bundle/scripts/pod_a.sh`, `PROFILE=fast`, `PORT_BASE=28000`, under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`, data in `aztec-rs/runs/pod-rehearsal-20261124T171119Z`)

| Step | Result |
|---|---|
| `start` from an empty data dir | **100 s** to the prover node up: anvil <1 s, deploy 36 s, anvil restart wait 36 s (see deviation 2), sequencer up after 10 s, broker 5 s, prover node 11 s |
| checkpoints on L1 | checkpoint 1 at slot 2 (17:27:49), 2 at slot 3 (17:28:25), 3 at slot 4 (17:29:01): **35.8 to 36.2 s apart**, one per 36 s slot. Slot 1 starts 1 s before the sequencer is up (the deploy's time jump lands on it), so slot 2 is the first that can carry one |
| `stop`, `start` | stop 2 s; start on existing data **28 s**. The sequencer resumed from its data; checkpoints 4 to 10 followed (slot 7 onward; slots 5 and 6 fell in the restart), also 36 s apart. Final status: L1 block 40, proposed block 11, checkpointed 10, proven 0 |
| `stop` at the end | all four processes stopped; `ss -ltn \| grep -E ':28[0-9]{3}'` empty; no `run/*.pid` left |
| `PROFILE=real` (`reset --yes`, start, 3 checkpoints at 72 s) | **not run, on the user's instruction** (via the leader). The `real` profile's sequencer settings are therefore untested |

`bash -n` clean; shellcheck is not installed.

### Processes, ports, logs

- Four processes, started with `proc_start`: `anvil`, `sequencer`, `broker`, `prover`. Logs in `$DATA_DIR/logs/{anvil,deploy,sequencer,broker,prover}.log`;
  `pod_a.sh logs <name> [-f|-n N]`. Data in `$DATA_DIR/{blobs,sequencer,broker,prover}`.
- Ports (offsets from `PORT_BASE`; pod default 8000): anvil +545 (127.0.0.1), sequencer RPC +80 and admin +880, **broker RPC +81**,
  prover node RPC +82 and admin +882. The broker has no admin server (a broker-only process only serves RPC). `pod_lib.sh`'s
  `port` names: `anvil seq seq_admin broker broker_admin prover prover_admin`. Note that `port prover` is now the prover
  node (+82), not the broker.
- **Broker URL for pod B: `http://<pod A>:<PORT_BASE+81>`**, i.e. `:8081` on a pod. Only the JSON-RPC namespace `proverBroker` is served;
  `GET /status` answers `OK`. The nodes listen on all interfaces (`*`), so the broker port is reachable from outside the pod unless
  the pod's network blocks it: use the SSH tunnel.
- The broker runs with `RPC_MAX_BODY_SIZE=50mb`. The agent's client sends at most 50 MiB per call
  (`PROVER_BROKER_MAX_REQUEST_BODY_SIZE`), and job inputs travel inline as base64 `data:` URIs, so an epoch input above about 37 MB
  would not fit. The corpus epochs are 23 to 27 MB. An empty epoch here is 3.6 KB.

### What `status` prints

```
anvil            running  pid 3060546  up 02:28      rss 145 MB      (same for sequencer, broker, prover; "stopped" otherwise)
L1 block: 27
L2 tips: proposed block 6, checkpointed block 6 (checkpoint 6), proven block 0 (checkpoint 0)
last checkpoint and epoch proof lines:
  sequencer: [17:31:59.709] INFO: sequencer:publisher Published checkpoint 6 at slot 9 to rollup contract {...
  prover: [...]   (the last "new checkpoint" line, and the last line mentioning an epoch with proof/prove/proving)
```
The tips come from the sequencer's `node_getChainTips` (JSON-RPC on `PORT_BASE+80`, params `[]`). Log lines are matched only when
they start with a `[timestamp]`, so stack traces do not count.

### Deviations from the plan, and why

1. **The broker is its own process, not `--prover-node --prover-broker`.** `aztec start --prover-node --prover-broker` exits with
   "Starting a prover broker with --node, --sequencer, ... is not supported": `aztec_start_action.ts` sets `options.node = true` for
   `--prover-node`, and `startProverBroker` (called from `start_node.ts` for `--prover-broker`) rejects `options.node`. So pod A runs
   `aztec start --prover-broker` (+81) and `aztec start --prover-node` with `PROVER_BROKER_HOST=http://127.0.0.1:<+81>` (the env name
   of `proverBrokerUrl`), as spartan does. No labs change needed; the in-process combination is a labs bug worth an upstream fix.
2. **L1 clock handling (new, needed).** `deploy-l1-contracts` on chain 31337 sets `anvil_setBlockTimestampInterval 12`, then jumps L1 to the
   start of L2 slot 1 with `evm_setNextBlockTimestamp` + mine. L1's head is then up to 36 s ahead of the wall clock, and the interval
   mining keeps it ahead. The sequencer's pre-publication preflight (`eth_simulateV1` with the block time override set to the slot start)
   then failed in every slot ("block timestamps must be in order: X <= X", logged as `publication_preflight_failed` /
   `propose_action_not_successful`; no checkpoint ever landed). Fix, in the scripts only: after a successful deploy, `deploy` stops anvil,
   waits until the system clock has passed the head block's timestamp (up to 36 s), and starts it again (the interval setting is gone, the
   clock follows the wall clock). `l1 start` also moves anvil's clock forward with `anvil_setTime` when the head is older than now (a
   restarted anvil otherwise continues from the head's timestamp and would lag by its downtime). This happens before any node runs; time
   is never moved backwards. It costs about 36 s in a first `deploy`.
3. **anvil runs with `--slots-in-an-epoch 1`** (as labs' `startAnvil`), instead of the default 32 that T2 used. With 32, the
   archiver's `getProvenCheckpointNumber` call at the `finalized` tag failed with "L1 RPC request failed" on every sync for the first
   ~13 minutes of L1 (warnings only, "Failed to update finalized checkpoint"). With 1 it happens twice at startup.
4. `start` waits for each node (`NODE_READY_TIMEOUT`, default 600 s): the sequencer and prover node through `node_getNodeVersion`, the broker through
   `/status`. `stop` stops prover, broker, sequencer, then anvil; `--keep-l1` leaves anvil running.
5. `P2P_ENABLED=true` is supported (sequencer `P2P_PORT=+400`, prover `+401`, `SEQ_MIN_PEERS_TO_PROPOSE=0`, prover `BOOTSTRAP_NODES` from
   `PROVER_BOOTSTRAP_NODES`), for risk 1's fallback. It was not run.

### Known risks

1. **Tx collection with P2P off: not decidable in T3.** There are no txs. The prover node did execute every checkpoint it saw
   ("Finished executing checkpoint N", 0 txs) with `TX_COLLECTION_NODE_RPC_URLS` set and no errors. T5 will show it; the fallback is
   `P2P_ENABLED=true` (deviation 5). The prover node's bootstrap node would need the sequencer's ENR, which is not wired up beyond
   the `PROVER_BOOTSTRAP_NODES` pass-through.
2. **Inbox catch-up floor: cleared in `fast`** (9 blocks per 36 s slot): the sequencer started and proposed. `real` (10 blocks per 72 s
   slot) was not run, on the user's instruction, so it is unchecked at runtime.

### What the prover node logged about the unproven epoch (no agent running)

For each epoch, at the epoch's last checkpoint (slot 7, 17:30:48 after the restart): `prover-node:epoch-session` "Created EpochSession ... kind full,
epochNumber 0, fromSlot 0, toSlot 7", "Created TopTreeJob for epoch 0 covering checkpoints 1..4", "Starting top-tree prove for epoch 0", then
`prover-client:tx-prover` "Built the input of epoch 0: 3664 bytes" (with the digest), and the **broker** logs "New proving job
id=0:EPOCH_ZKVM_PROOF:<hash> epochNumber=0". The job then stayed pending: in the ~4 minutes after it (to 17:34), neither the prover node nor the broker
logged any error, warning or timeout (0 ERROR lines in prover.log and broker.log). The earlier run (before stop) behaved the same for epoch 0
(input 4592 bytes). The proof was never submitted, `proven` stayed 0. What happens at the proof-submission deadline (`AZTEC_PROOF_SUBMISSION_EPOCHS`
1 = by the end of epoch 1) was not observed.

### Other observations

- **After a restart, the sequencer logged 12 `ERROR ... kzg.blobToKzgCommitment is not a function` lines in 11 s (17:29:47 to 17:29:58)**, from
  `node:l1-tx-utils` "Error monitoring rehydrated tx with nonce 3" for a blob `propose` tx that was pending when the node was stopped. It stopped by itself, and
  checkpoints continued. Probably a labs bug in the rehydrated-blob-tx path (the KZG module is not loaded there); not investigated (rule 2).
  Other sequencer errors: one "Fork not found" on deleteFork and the SequencerInterruptedError at stop.
- Resource use at idle with empty slots: sequencer about 550 MB RSS, broker 300 MB, prover node 530 MB.
- `WARN: Suspicious high fee in history` repeats on every publish (anvil's fee history); harmless.
- A prover node publisher funded by anvil has 10000 ETH ("sendsAffordable 19818").

### What T4 and T5 need to know

- **Start pod A:** `PROFILE=fast|real PORT_BASE=<n> DATA_DIR=<dir> <bundle>/scripts/pod_a.sh start` (the profile applies on the first
  start and is recorded). It is safe to run again: it starts only what is not running. A first start takes about 100 s (`fast`).
- **Stop:** `pod_a.sh stop` (`--keep-l1` keeps anvil). `reset --yes` stops everything and deletes `DATA_DIR`.
- **Wall-clock rule:** do not call `anvil_setTime`, `evm_*` or `anvil_mine` with nodes running. Only `l1 start` and `deploy` touch
  anvil's clock, before the nodes start.
- **Pod B** connects to `PROVER_BROKER_HOST=http://<pod A>:<PORT_BASE+81>` (or the tunnel's local end). The agent needs
  `PROVER_REAL_PROOFS=false` (section 1.3).
- **Epoch timing in `fast`:** with the sequencer starting right after the deploy, epoch 0 (slots 0 to 7) ends at the checkpoint of slot 7,
  about 4.3 minutes after `start` (the job was enqueued 3 min 35 s after the sequencer was up), then one epoch job every 8 slots (4.8 min).
  In `real`, one every 32 slots (38.4 min) at the checkpoint of the epoch's last slot.
- Prover node and sequencer are started from a subshell with their own environment (`node_env`), so the caller's environment (for
  example a stray `NETWORK`, which is unset) does not leak in.
- The scripts in the bundle are copied by `node_bundle_prepare.sh` (or `rsync -a --delete aztec-rs/scripts/pod/ <bundle>/scripts/`).

**For the user:**
- `PROFILE=real` was not started, on your instruction; its settings (10 blocks per 72 s slot, the `_prodlike` limits) have not been exercised.
- Two apparent labs bugs found, not fixed (rule 2): `--prover-node --prover-broker` cannot start together (worked around with a separate broker process), and
  `kzg.blobToKzgCommitment is not a function` when the sequencer re-monitors a rehydrated blob tx after a restart (transient here).
- The first `deploy` now takes about 36 s longer (the anvil clock settle). Say if you would rather have a different L1 clock approach.

## T4. Pod B

Commit `9d0f5ba432`: `aztec-rs/scripts/pod/pod_b.sh` with `setup [--no-apt]`, `tunnel <ssh target> [-p <port>]`, `start`, `stop`, `status` and
`logs [tunnel] [tail options]`; the usage header lists them (`tunnel --help` prints it, exit 0). It sources `pod_lib.sh` unchanged; the only
helpers it defines itself are `broker_url`, `agent_port`, `agent_admin_port`, `crs_listing` and `broker_answers` (could move to `pod_lib.sh`).

### Check (dev host, `PORT_BASE=28000`, under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`)

| Step | Result |
|---|---|
| `setup --no-apt` (from `aztec-rs/target/node-bundle-b`) | passes: glibc 2.39, node v26.12.0, `aztec dev`, ziskemu 1.4.0-alpha; warns that libtcmalloc is not installed (as on pod A) |
| `tunnel --help` | usage, exit 0 |
| `tunnel` with no target, `-p abc`, an unresolvable host, a refused port (`127.0.0.1 -p 1`) | each fails with one clear line (`cannot ssh to <target> (port N): <ssh's message>`, or the usage line) and exit 1; no process is left running |
| pod A started from `node-bundle` (`PROFILE=fast`, data `aztec-rs/runs/pod-b-rehearsal-A`) | up in 106 s (deploy 73 s including the anvil clock settle) |
| `start` of the agent from `node-bundle-b` with `BROKER_URL=http://127.0.0.1:28081`, no tunnel | agent up in **9 s**, 388 MB RSS; `agent_getStatus` returns `running`; `ss` shows its established connection to the broker (:28081); the broker's `/status` is healthy |
| `~/.bb-crs` before and after start | unchanged: 7 files, same names, sizes and mtimes (listing `crs-before.txt` and `crs-after.txt` in pod B's `DATA_DIR`), so no CRS download |
| `stop` of pod B, then of pod A | both clean; `ss -ltn \| grep -E ':28[0-9]{3}'` empty, no `run/*.pid` left |

Connection: **the agent logs no line when it connects** (the client is silent unless it fails). Its log has 0 lines with `error`, `warn` or
`version`, and so has the broker's. The log line that records the start is
`[17:38:14.862] INFO: cli Aztec Server listening on port 28083 {"l2CircuitsVkTreeRoot":"0x1d8fac...","l2ProtocolContractsHash":"0x1e82e9..."}`
(printed after the preload and the broker client's creation). The evidence of the connection is the established TCP connection and the absence
of a version error in 20 s of polling; I did not wait for epoch 0's job (about 4.3 minutes after pod A's start), so no job line was recorded.
`start` waits for the agent's own RPC (`GET /status` on its port), not for a broker reply.

### Pod B's ports and data

- Agent RPC `PORT_BASE+83` and admin `PORT_BASE+883` (the leader's instruction: pod A uses +80, +81, +82, +545, +880, +882, +400, +401). The tunnel's
  local end is `PORT_BASE+81` (so on a shared host pod A's broker owns it, and `BROKER_URL` is set instead of a tunnel).
- Pod B's `DATA_DIR` (default `$HOME/aztec-pod`): `logs/{agent,tunnel}.log`, `run/{agent,tunnel}.pid`, `agent/` (passed as `DATA_DIRECTORY`),
  `crs-before.txt`, `crs-after.txt`. The CRS directory checked is `CRS_PATH` (default `~/.bb-crs`).
- The agent's environment: `PROVER_BROKER_HOST`, `PROVER_AGENT_COUNT=1`, `PROVER_AGENT_PROOF_TYPES=EPOCH_ZKVM_PROOF`, `PROVER_REAL_PROOFS=false`,
  `ZISK_EPOCH_ELF=<bundle>/elf/chonk-epoch.elf`, `ZISKEMU` (default `~/.zisk/bin/ziskemu`), `AZTEC_PORT`, `AZTEC_ADMIN_PORT`, `DATA_DIRECTORY`.

### Deviations

- `setup` also installs `openssh-client` (the tunnel needs it), and checks only `node` and `aztec` of the binaries (not `forge`, which needs `libudev1`
  and `libcap2` that pod B does not install).
- `tunnel` tries the target once, synchronously, with `BatchMode=yes` (keys or an ssh agent, no password prompt; `StrictHostKeyChecking=accept-new`), so a bad
  target fails in the foreground instead of looping in the background. The loop restarts ssh 5 s after it exits (`ServerAliveInterval 15`,
  `ServerAliveCountMax 3`, `ExitOnForwardFailure`). The broker's port on pod A is `POD_A_BROKER_PORT` (default 8081); not exercised beyond argument handling, as planned.
- `start` warns, and does not fail, when the broker does not answer yet (the agent retries indefinitely).

### What T5 needs to know

- Run the agent with `BROKER_URL=http://127.0.0.1:<PORT_BASE+81>` from a second bundle copy, `ziskemu` at `~/.zisk/bin/ziskemu`. `status` shows the agent, the tunnel,
  the broker's `/status` and the agent's log lines that mention jobs, epochs, ZisK, errors or versions. Whether the agent logs a line when it takes a job and runs
  `ziskemu` is not known yet (T5 will see it at the first epoch job); `pod_b.sh logs -f` follows it.
- Stop pod B before pod A. `pod_b.sh stop` stops the agent and the tunnel.
- Pod A's `fast` timing gives the first epoch job about 4.3 minutes after its start.

**For the user:**
- none

## T5. Rehearsal

Commit `8cd5f00aca`: `aztec-rs/scripts/node_bundle_prepare.sh` writes `bin/aztec-wallet` (the `bin/aztec` wrapper with its last line running
`tree/labs/yarn-project/cli-wallet/dest/bin/index.js`, generated from it with `sed`, so both share the environment) and the bundle check runs `bin/aztec-wallet --version`.
No other script changed. The rehearsal needed no fix in `pod_a.sh`, `pod_b.sh` or `pod_lib.sh`.

### Setup

`PROFILE=fast`, `PORT_BASE=28000`, every process under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`. `node_bundle_prepare.sh` (11 s, nothing to rebuild),
then `rsync -a --delete` to `aztec-rs/target/node-bundle-a` (pod A and the wallet) and `-b` (pod B). Run dir `aztec-rs/runs/pod-rehearsal-20261124T174241Z/`
(`pod-a/`, `pod-b/`, `wallet/`, 72 MB, logs kept, `final-status-{a,b}.txt`). Pod B's agent used `BROKER_URL=http://127.0.0.1:28081` (no tunnel).
Ports used: anvil 28545, sequencer 28080/28880, broker 28081, prover node 28082/28882, agent 28083/28883. P2P was off throughout.

### Results per step

| Step | Result |
|---|---|
| 1 Build and start | pass. Pod A `start` 17:42:45 to 17:44:29 = **104 s** (deploy 73 s including the 36 s anvil clock settle; sequencer up at 84 s, broker 90 s, prover node 104 s). Pod B agent up in 11 s (17:44:44), `~/.bb-crs` unchanged |
| 2 Empty epoch 0 | **pass.** 6 checkpoints (1..6, slots 2..7; slots 0 and 1 are before the sequencer is up). Last checkpoint seen by the prover node 17:47:35.5, proof submitted 17:47:47.8 (**12.3 s** after the epoch's last checkpoint), `proven` tip 6 (checkpoint 6) afterwards. Builder `Finish` (`Built the input of epoch 0`, `durationMs`) **32 ms**, input 4592 bytes. `ziskemu` **3,198,798 steps, 1.96 s** (agent's `Executed the epoch program`; the prover node's own "Ran the epoch program" says 2.7 s, which includes the broker round trip). Top-tree prove 2.7 s. 3.3 min after pod A was up |
| 3 One transaction | **pass.** `create-account` with real client proofs and `fpc-sponsored`: ClientIVC proof 3.8 s (proof 2503 bytes), local processing 6.6 s, node inclusion 3.0 s, about 13 s wall. Included in checkpoint 8 (slot 9). Epoch 1 (slots 8..15, checkpoints 7..14) holds it and was proven: submitted **17:52:48.1, 24.7 s** after its last checkpoint (17:52:23.4). Builder `Finish` **1320 ms**, input **19,552,128 bytes**, `ziskemu` **77,684,776 steps, 9.0 s** (the prover node's "Ran the epoch program": 16.8 s, which includes moving the 19.5 MB input through the broker and back), top-tree prove 16.8 s, total 18.5 s. `proven` tip 16 afterwards |
| 4 Tokens | **pass**, all paid with `fpc-sponsored`; all balances correct. Wall times below. All the transactions of steps 3 and 4 (6 in all: account 1, Token deploy, `mint_to_private`, `mint_to_public`, account 2, `transfer`) landed in epoch 1: checkpoints 8, 9, 10, 11 hold 1, 1, 2, 2 txs. Epoch 1 is the epoch that held them, and it was proven |
| 5 Agent restart | **pass.** Agent stopped 17:53:23, started 17:53:27 (up 17:53:38) between epochs 1 and 2. Epoch 2 (checkpoints 15..22, empty) was proven: submitted 17:57:23.3, **11.9 s** after its last checkpoint (17:57:11.5), `Finish` 42 ms, input 5520 bytes, `ziskemu` **4,101,368 steps, 1.52 s**. `proven` tip 24 |
| 6 Clean up | `stop` of pod B then pod A clean; `ss -ltn \| grep -E ':28[0-9]{3}'` empty; no `run/*.pid` left |

Wallet command wall times (native prover, from a cold process each time, ~2 s of it startup): `register-contract` of the FPC 3.7 s; `create-account` (acc1) about 13 s, (acc2) 18 s;
`deploy` Token 13 s; `send mint_to_private` 12 s; `send mint_to_public` 11 s; `send transfer` 14 s; each `simulate balance_of_*` 2 to 4 s.
Final balances: acc1 private 700, public 500; acc2 private 300, public 0 (minted 1000 private and 500 public to acc1, transferred 300 privately).

**Known risk 1 (tx collection with P2P off): not a problem here.** Epoch 1 had 6 txs and the prover node built its 19.5 MB input and proved it with `P2P_ENABLED=false`
(`TX_COLLECTION_NODE_RPC_URLS` pointing at the sequencer). The prover node's "Finished executing checkpoint 10 ... blockCount 2" lines show it executed the blocks with txs. So P2P off proved the tx epoch.
Whether a pod network with larger blocks and slower RPC keeps working that way is not tested.

**Resources** (RSS at the end after 3 epochs, peak in brackets): anvil 152 MB (152), sequencer 554 MB (554), broker 422 MB (608), prover node 508 MB (726), agent 295 MB (328; `ziskemu`
is its child and gone after each job, not measured). Wallet data dir 22 MB.

**Errors in the logs:** 0 `ERROR` lines in anvil, deploy, broker, prover and agent logs; 2 in the sequencer log, both `SequencerInterruptedError` at `stop`. The `kzg.blobToKzgCommitment`
error did not appear (no sequencer restart). `WARN ... No committee found for epoch N ... Accepting checkpoint without validation` is printed for every checkpoint (committee size 0; expected).

### Runbook and wallet use

Moved to `POD_NETWORK_RUNBOOK.md`.

### Deviations from the plan

- The tx epoch was epoch 1 and held all six transactions of steps 3 and 4, so the plan's "same numbers for the epoch with the transaction" and "number of txs per epoch" collapse into one epoch (the wallet commands took about 2.5 min in all, less than an epoch).
- Epoch 0 had 6 checkpoints, not 8: the sequencer comes up in slot 2.
- Pod A's `start` took 104 s, not 100 s (anvil settle varies).
- Amended `8cd5f00aca` once (my own unpushed commit) to put the measurements in its message.

### What the next task needs to know

- The empty-epoch input is 3.6 to 5.5 KB and the program runs at 3.2 to 4.1 M steps; a 6-tx epoch is 19.5 MB and 77.7 M steps. The plan's 37 MB inline-input limit corresponds to about 11 txs of this kind (about 3 MB per tx: mostly the client proofs and protocol-circuit witness data per tx; not measured per tx). Rehearsal throughput was far below that.
- `ziskemu` time grows with steps (9 s for 77.7 M steps here), so a full epoch of txs on `real` remains far from the proof window.
- A restart of the agent between epochs needs no action: it reconnects to the broker by itself.

**For the user:**
- none

## T6. In-process broker and anvil clock reset

Commits: labs patch `0025-fix-aztec-prover-node-prover-broker-starts-the-broke.patch` (root commit `e3c919a07d`, labs commit "fix(aztec): --prover-node --prover-broker starts the broker in process"); scripts `2b9742a05b` (`pod_a.sh`, `pod_b.sh`, `pod_lib.sh`). `labs-patches/bootstrap.sh status` shows no unexported commits.

### The labs fix, and why it is safe

`labs/yarn-project/aztec/src/cli/cmds/start_prover_broker.ts`: the guard was `options.node || options.sequencer || options.p2pBootstrap || options.txe`. It is now `(options.node && !options.proverNode) || options.sequencer || options.p2pBootstrap || options.txe`, and the message names `--node (without --prover-node)`. `--prover-node` sets `options.node = true` in `aztec_start_action.ts`, and `start_node.ts` calls `startProverBroker` only inside its `options.proverNode` branch, so `options.node` was always true there. Still refused: a broker next to `--sequencer`, `--p2p-bootstrap`, `--txe`, or `--node` without `--prover-node`. Nothing else in the function depends on `options.node`; the standalone `--prover-broker` path (no `--node`) is unchanged. `labs/CHANGELOG-OPERATORS.md` has an entry under `## Unreleased`. No unit test was added (the function exits the process and needs L1); the evidence is the run below. `compile_all` took 70 s (format check, tsgo and bundles clean); `node_bundle_prepare.sh` 13 s.

### Red / green

- Red (old bundle, `bin/aztec start --prover-node --prover-broker`, exits at once): `Starting a prover broker with --node, --sequencer, --p2p-bootstrap, or --txe is not supported.`
- Green, quick check (rebuilt bundle, no config): it gets past the guard and stops at `L1 registry address is required to start Aztec Node`. Green, real: pod A below runs it and proves two epochs.

### Pod A scripts

- One prover process, `aztec start --prover-node --prover-broker`, on `PORT_BASE+81` (admin `+881`); no broker process. `pod_lib.sh`'s `port` names are now `anvil seq seq_admin prover prover_admin` (`broker`, `broker_admin` and the `+82`/`+882` ports are gone). Pod B's agent ports stay `+83/+883`. Data dirs `$DATA_DIR/{blobs,sequencer,prover}`; logs `{anvil,deploy,sequencer,prover}.log`.
- `RPC_MAX_BODY_SIZE` is removed: nothing needs it. The prover node enqueues by function call, and the agent's requests to the broker are small (it receives the 19 MB input in the broker's reply, and returns a 6.7 KB proof).
- `deploy`: after the deploy it waits until the system clock has passed the head block's timestamp, then `anvil_removeBlockTimestampInterval` and `anvil_setTime(<now>)`. The anvil restart is gone (history kept). `l1 start` still moves the clock forward when the head is older than now.
- `pod_b.sh tunnel` now runs `ssh -N -C -L ...` (compression: the epoch input crosses the tunnel base64-encoded in the broker's reply). Not exercised in the rehearsal (no tunnel).

### Check (dev host, `PROFILE=fast`, `PORT_BASE=28000`, under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`, data in `aztec-rs/runs/pod-rehearsal-20261124T180901Z`, bundles `node-bundle-a` and `-b`)

| Step | Result |
|---|---|
| Pod A `start` | deploy 72 s, of which 35 s is the wait for the clock ("anvil was 35 s ahead of the system clock"); sequencer up at 85 s, prover node and broker up at **101 s** (T5: 104 s). The wait is inherent to the approach: it is now a sleep, not a restart |
| First checkpoint | deploy's end (the clock reset) 18:10:20, checkpoint 1 at slot 2 published **18:10:56.1: 36 s** later |
| Processes | `ps`: anvil, one sequencer node, one prover node (`--prover-node --prover-broker`); no separate broker. Ports listening: 28080, 28081, 28880, 28881, 28545 (127.0.0.1) |
| Block timestamps vs wall clock | after the reset the head trails the wall clock by 0 to 12 s (one block interval), never ahead: (wall, head) = (…867, …855), (…874, …867), (…882, …879). 0 `publication_preflight_failed`/`timestamps must be in order` lines |
| Pod B | started from `-b` with `BROKER_URL=http://127.0.0.1:28081`, up in 6 s, CRS dir unchanged |
| Epoch 0 | proven: last checkpoint 18:13:56.8, proof submitted 18:14:08.2 (**11.4 s**); input 4592 bytes, 3,200,136 steps |
| Account | `register-contract` of the FPC 0.2 s, `create-account -a acc1` with `fpc-sponsored`: ClientIVC proof 4.1 s, local processing 6.3 s, node inclusion 11.1 s, about 21 s wall; included in checkpoint 10 (slot 11) |
| Epoch 1 (1 tx) | proven: last checkpoint 18:18:43.9, submitted 18:19:08.3 (**24.4 s**); input **18,964,352 bytes**, 54,570,340 steps, `ziskemu` 9.4 s; tips at the end: proposed 15, checkpointed 15, proven 14 |
| Warnings | 0 "historical state" and 0 "Failed to update finalized checkpoint" lines in every log, from the start (not just after the first minute); 0 ERROR lines in sequencer, prover and agent logs |
| Resources | anvil 154 MB, sequencer 539 MB, prover node (with broker) 760 MB RSS after 2 epochs (T5: broker 422 + prover node 508) |
| Stop | pod B then pod A stopped; `ss -ltn \| grep -E ':28[0-9]{3}'` empty; no `run/*.pid` left |

### Runbook lines

Moved to `POD_NETWORK_RUNBOOK.md`.

**For the user:**
- Labs patch 0025 changes upstream CLI behaviour (the combination now works); it should go to aztec-node (`labs-patches/bootstrap.sh upstream 25`).
- The 35 s clock wait in the first `deploy` remains (the deploy sets L1 up to one L2 slot ahead of the wall clock; with `real`'s 72 s slots it would be up to 72 s). Say if you want a different profile or timing.
- `pod_b.sh tunnel -C` was not run (no SSH tunnel in the rehearsal).
- `PROFILE=real` is still untested.

## T8. The epoch program requires the slope tape

Commit e04e7692b6 on branch worktree-agent-a82022d361f674ea8 (worktree of fc/avm-sim-rs).

Change:
- `check_triple_ipa` (`aztec-rs/crates/aztec-epoch-chonk/src/lib.rs`) no longer falls back to the plain advisor. With openings, empty slopes is `EpochError::Input("an IPA proof without its SRS MSM's slopes")`, checked before the IPA proof is decoded. After the verification, leftover slopes are `EpochError::Input("slopes beyond the SRS MSM's")`. A slope list that runs out still panics, as before. The function is now `pub` so the aztec-tests crate can test it. The module doc no longer says empty slopes mean inverses.
- `SlopeTape::is_exhausted` (`aztec-rs/crates/aztec-crypto/src/advice.rs`) is the only new API.
- Every check stays in the guest. The epoch builder (`BatchedSlopeRecorder`) already writes the slopes, and no test, fixture, generator or corpus path used the fallback (grepped `TripleIpaTail`, `slopes`, `Frame::Words`, chonk-epoch-input-builder), so no fixture was regenerated.

Tests (`cargo test --release --locked`):
- `aztec-crypto` 72 passed, `aztec-epoch` 47 passed, `aztec-epoch-chonk` 0 tests (none exist there).
- `aztec-tests` all test binaries pass: chonk 9, corpus 1, hashing 1, instances 2, messages 5, trees 2, triple_ipa 6, tx_effects 3.
- New test `the_epoch_checks_the_folds_slopes_exactly` in `aztec-rs/tools/aztec-tests/tests/triple_ipa.rs`. It folds two real advised openings; the check passes with the MSM's slopes, fails with none, and fails with one slope more.
- `aztec-epoch-builder` tests compile (`--no-run`); I did not run them, since the builder's route does not call `check_triple_ipa`.
- Red run not done separately. The old code returned Ok for empty slopes, so the no-slopes assertion cannot pass against it.

ELF and steps (`zisk.sh build --program chonk-epoch --thin-lto`, `ziskemu -m`). The "before" ELF is the main checkout's `target/node-bundle/elf/chonk-epoch.elf`. All outputs match each fixture's `input.out` and are identical before and after.

| Input | Steps before | Steps after |
|---|---|---|
| corpus/epoch-32-sha256 | 145,224,630 | 145,224,451 (-179) |
| corpus/epoch-72-sha256 | 268,512,562 | 268,512,721 (+159) |
| corpus/live-m6a/epoch-32-sha256 | 144,463,344 | 144,463,165 (-179) |

ELF size: 18,851,008 bytes, before 18,887,128. New ELF: `aztec-rs/zisk/program/target/chonk-epoch-default-thin-lto.elf` in the worktree.

The worktree's `aztec-rs/zisk/program/target` and `aztec-rs/target` are its own build dirs.

## T7. The 72 s-epoch fast profile

Commit `66ce694ef2` (`aztec-rs/scripts/pod/profiles/fast.env`, plus two comment lines in `pod_a.sh`). The `real` profile is unchanged and was not run. Run directory of the check: `aztec-rs/runs/pod-rehearsal-20261124T182737Z` (bundles `node-bundle-a` and `-b`, `PORT_BASE=28000`, everything under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`). The first attempt, with the same profile but no `SEQ_MIN_BLOCK_DURATION`, is in `runs/pod-rehearsal-20261124T182241Z`.

### The profile

| Setting | Value | Reason |
|---|---|---|
| `ETHEREUM_SLOT_DURATION` | 12 | at least 8 s, so the sequencer keeps the production timing budgets (init 1, P 2, prep 1) |
| `AZTEC_SLOT_DURATION` | 12 | L2 slot = L1 slot |
| `AZTEC_EPOCH_DURATION` | 6 | 72 s epochs |
| `SEQ_BLOCK_DURATION_MS` | 1000 | |
| `MAX_BLOCKS_PER_CHECKPOINT` | 5 | `floor((12 - 1 - 1 - 2*2 - 1) / 1)`, the value `validateNetworkConsensusConfig` derives (it returns `[]` for it and an error for 6); above the inbox catch-up floor of 4, so the startup check in `sequencer.ts` passes without `allowUnsafeInboxCatchupCapacity`. The sequencer logs `Sequencer timetable initialized with 5 blocks per slot` |
| `SEQ_MAX_TX_PER_BLOCK` / `SEQ_MAX_TX_PER_CHECKPOINT` | 1 / 5 | the user's cap, one tx per block |
| `VALIDATOR_MAX_TX_PER_CHECKPOINT` | 10 | must be at least `SEQ_MAX_TX_PER_CHECKPOINT` (`checkConsensusEnvOverrides` rejects a proposer limit above it) and is the validators' per-block limit when `VALIDATOR_MAX_TX_PER_BLOCK` is unset (`libp2p_service.ts:305`); twice the checkpoint cap, as the devnet |
| `CHECKPOINT_PROPOSAL_SYNC_GRACE_SECONDS` | 2 | 2 x the block duration, the code default (`getDefaultCheckpointProposalSyncGrace`); the devnet's 6 is 2 x its 3 s blocks. The synced deadline is `next build frame start + grace` |
| `AZTEC_LAG_IN_EPOCHS_FOR_VALIDATOR_SET` / `_RANDAO` | 1 / 1 | irrelevant with committee 0; the minimum, as the devnet |
| `AZTEC_PROOF_SUBMISSION_EPOCHS` | 1 | |
| anvil `--slots-in-an-epoch` | 1 | already so in `pod_a.sh`: L1 finality 2 L1 blocks (24 s), a third of an epoch |
| **`SEQ_MIN_BLOCK_DURATION`** | **0.5** | **new, needed (below)** |

### Which variant worked: 12/12, with `SEQ_MIN_BLOCK_DURATION=0.5`. The 4 s fallback was not needed.

**First attempt, 12/12 with the table above and no `SEQ_MIN_BLOCK_DURATION`: 3 slots lost out of the first 16 (slots 5, 9 and 11; checkpoints at 4, 6, 7, 8, 10 and 12 to 19).** The sequencer logged `No blocks were built for slot N` (`reason: no_blocks_built`). The cause is not L1 landing:
- The proposer's `selectNextSubslot` starts a sub-slot only if `deadline - now >= minBlockDuration`, and the timetable caps `minBlockDuration` at the block duration. With 1 s blocks the default of 2 s becomes 1 s. After waiting for a sub-slot boundary the loop wakes a few milliseconds late, so the next sub-slot has `1 - ε` left and is skipped. The last sub-slot is where the empty checkpoint is built (`forceCreate`), so a skip loses the slot. The warning came 2 to 3 ms after the sub-slot boundary in the lost slots (`:58.002`, `:46.003`, `:10.003`) and the successes were built 12 to 17 ms after it. Whether a slot is lost depends on the timer firing a hair early or late.
- With `D = 1` and `minBlockDuration = 1` the same happens in the 4 s fallback (its fast-profile cap is 1 s), so the fallback would not have fixed it. `SEQ_MIN_BLOCK_DURATION` is a node setting, not a consensus value (the timetable uses it only for the start cutoff; `maxBlocksPerCheckpoint` does not depend on it).

**Second run, 12/12 with `SEQ_MIN_BLOCK_DURATION=0.5` (set by environment, then written into the profile):**
- Checkpoints 1 to 51 published in slots 4 to 50 (47 checkpoints in 47 consecutive slots) at the time of the count: **no missed slot, no `No blocks were built`**, 0 `publication_preflight_failed`, 0 `timestamps must be in order`, 0 "historical state", 0 ERROR lines in any log.
- Each checkpoint lands in the L1 block with timestamp at the start of its slot. Anvil's L1 blocks are exactly on the slot grid (block timestamps `genesis + 12 k`), one per slot. The proposals for slot N+1 are built during slot N on top of the proposed (not yet landed) checkpoint N (`hasProposedCheckpoint: true`); it worked every time.
- `No valid publishers found. Trying again including invalid states.` was logged 14 times in 10 minutes (the publisher is still busy with the previous checkpoint's transaction); it retries at once and cost no slot.
- Archiver warnings `No committee found for epoch N ... Accepting checkpoint` are expected with committee 0.

### Measurements (dev host, busy and shared)

Startup (`pod_a.sh start`): deploy 49 s (anvil 11 s ahead of the system clock after the deploy), sequencer up at 59 s, prover node and broker up at 71 s. Pod B agent up in 4 s. The deploy ended 18:28:26; the first checkpoint was published at 18:29:01.9 (slot 4), 36 s later (slots 1 to 3 pass while the nodes sync and prepare). Slot 0 starts at L1 genesis, 18:28:13.

Epochs (L1 genesis 18:28:13, epoch `e` ends at `genesis + 72 (e+1)`):

| Epoch | Last checkpoint on L1 | Input | Steps | `ziskemu` | Proof submitted / seen proven on L1 | After last checkpoint | After epoch end |
|---|---|---|---|---|---|---|---|
| 0 | 18:29:13.5 | 2,736 B | 1,378,839 | 1.4 s | 18:29:26.2 / 18:29:25.8 | 12.3 s | 0.8 s |
| 1 | 18:30:25.5 | 4,592 B | 3,199,664 | 1.9 s | 18:30:38.2 / 18:30:37.8 | 12.3 s | 0.8 s |
| 2 | 18:31:38.3 | 4,592 B | 3,198,410 | 1.6 s | 18:31:50.2 / 18:31:49.8 | 11.5 s | 0.8 s |
| **3 (burst 1, 8 txs)** | 18:32:49.5 | **19,528,088 B** | **79,589,117** | **11.8 s** | 18:33:14.2 / 18:33:13.9 | **24.4 s** | 12.9 s |
| 4 | 18:34:02.3 | 4,592 B | 3,199,332 | 1.7 s | 18:34:14.2 / 18:34:13.7 | 11.4 s | 0.7 s |
| 5 | 18:35:14.3 | 4,592 B | 3,196,039 | 1.8 s | 18:35:26.3 / 18:35:25.7 | 11.4 s | 0.7 s |
| 6 | 18:36:25.5 | 4,592 B | 3,196,227 | 2.0 s | 18:36:38.4 / 18:36:37.9 | 12.4 s | 0.9 s |
| **7 (burst 2, 8 txs)** | 18:37:37.4 | **19,532,160 B** | **81,503,477** | **12.8 s** | 18:38:01.4 / 18:38:01.8 | **24.4 s** | 12.8 s |

Every epoch was proven in the first L1 block after its end plus, for a burst epoch, one more block (the proof needs the last checkpoint's txs: the prover node had the input 3 s after the last checkpoint, and `ziskemu` ran 12 to 13 s). `submitEpochRootProof` only accepts an epoch after it has ended, so an empty epoch's proof lands about 12 s after its last checkpoint and that is the floor. All eight proofs were well inside the submission window (the next epoch's end, 72 s later). Tips at the end: proposed block 61, checkpointed 59 (checkpoint 47), proven 56 (checkpoint 44); the last two checkpoints were not yet in a proven epoch, as expected.

**Burst** (account creations with `fpc-sponsored`, native client proofs, 8 wallets `w1`..`w8`, each its own data dir, the FPC registered in each beforehand; all 8 `create-account` started at the same second in the second after the epoch started). Send time was 18:32:07.6 to 08.4 (burst 1): local processing (incl. the ClientIVC proof) 13.1 to 13.7 s with 8 in parallel, then:

| Burst 1 | send to inclusion | block | checkpoint (slot) |
|---|---|---|---|
| w7 | 6.1 s | 19 | 19 (22) |
| w3 | 8.2 s | 20 | 19 |
| w1 | 9.1 s | 21 | 19 |
| w8 | 9.1 s | 22 | 19 |
| w6 | 11.3 s | 23 | 19 |
| w5 | 19.5 s | 25 | 20 (23) |
| w2 | 19.8 s | 24 | 20 |
| w4 | 20.6 s | 26 | 20 |

Burst 2 (sent 18:36:55.5 to 56.3, local processing 13.4 to 14.1 s): w6 7.1 s, w3 7.3 s, w4 8.1 s, w5 10.1 s and w1 10.2 s in blocks 49 to 53 of checkpoint 43 (slot 46); w7 18.2 s, w2 20.2 s and w8 20.4 s in blocks 54 to 56 of checkpoint 44 (slot 47). Whole commands took 24 to 38 s each (process start, proving, inclusion).
- All 16 txs were included (every wallet exited 0 and printed its tx hash). Over the whole log, 16 blocks have 1 tx and 48 have 0; none has 2. Checkpoints with txs: 19 (5 txs, 5 blocks), 20 (3 txs), 43 (5), 44 (3): **at most 1 tx per block and 5 per checkpoint**, and the sixth to eighth txs waited for the next slot's checkpoint (about 12 s later). No tx was dropped.
- The two burst epochs (3 and 7) were proven as in the table. No slot was missed during or after a burst.

Memory at the end (RSS): anvil 163 MB, sequencer 600 MB, prover node (with broker) 797 MB, agent 423 MB.

### The live epoch input

`aztec-rs/runs/pod-rehearsal-20261124T182737Z/epoch-input.bin`: 19,532,160 bytes, epoch 7 (burst 2, 81,503,477 steps), the largest of the run (epoch 3's was 19,528,088 bytes, 79,589,117 steps, and was not kept). **No code change was needed.** The prover node's `epoch-zkvm-prover.ts:130-162` writes it to `$TMPDIR` (or `/tmp`)`/epoch-input-XXXXXX/input.bin` and deletes the directory after reading it; the agent's `zisk_execute_prover.ts:47-64` writes it to `/tmp/zisk-epoch-XXXXXX/input.bin` for the `ziskemu` run (about 12 s for a burst epoch) and deletes it after. A bounded poller (0.1 s, `cp` once the size is stable, only files newer than the start marker) copied the agent's copy while `ziskemu` ran, and the prover node's copy was byte-identical (`cmp`). The poller is not part of the scripts; to repeat it, poll `/tmp/zisk-epoch-*/input.bin`. (`/tmp/epoch-input-*` directories from 15:35 to 17:30 are leftovers of earlier tasks, 23 to 4,592 bytes.)

### Deviations

- `SEQ_MIN_BLOCK_DURATION=0.5` is an addition to the user's table, needed because of the sub-slot start cutoff (evidence above).
- Only account creations were sent (the plan allowed that); no token transfer.
- The run lasted about 10 min (8 epochs), not the shortest 6 min; two bursts were sent so that the input could be captured.

**For the user:**
- **L1 priority fee runaway.** The sequencer's publisher takes its priority fee from the p75 of recent L1 blocks and bumps it 20%, and on a chain where it sends all the transactions that reads back its own tips. In this run the tip went 60, 72, 88, ... 1,600 gwei and sat at the 2,000 gwei cap (`L1_GAS_PRICE_MAX`) after about 30 checkpoints; the validator account spent about 14 ETH in 10 minutes (9,986 of 10,000 ETH left) at 12 s slots. At the cap a checkpoint costs about 0.5 ETH, so the account would last about 2.5 days. If the network should run longer, set `L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI` (or lower `L1_GAS_PRICE_MAX`) for the nodes. Not changed here; it also happened in the 36 s profile (T6's logs show the same climb).
- A 12 s L2 slot with 1 s blocks leaves every slot's checkpoint exactly one L1 block (at the start of the slot) and made no slot miss with `SEQ_MIN_BLOCK_DURATION=0.5`. Without it, any chain with `ETHEREUM_SLOT_DURATION >= 8` and `SEQ_BLOCK_DURATION_MS` at or below its default minimum (2 s) can lose slots at random; that is a labs sequencer property, not part of this plan.
- `PROFILE=real` is still untested.

## T9. Fixed L1 priority fee

Commit `34761133a0` (`aztec-rs/scripts/pod/pod_a.sh`, `node_env`). Run directory of the check: `aztec-rs/runs/pod-rehearsal-20261124T185035Z` (`PROFILE=fast`, `PORT_BASE=28000`, bundles `node-bundle-a` and `-b`, all under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`). The failed first attempt is `runs/pod-rehearsal-20261124T184703Z-floor-only-fail` (its logs are also copied to `logs-run1-floor-only` there). The bundle was rebuilt with `node_bundle_prepare.sh` (the guest ELF from commits `ae2f7a29a6` and `00e340e9e0` included).

### `L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI` does not fix it alone

In the publisher (`labs/yarn-project/ethereum/src/l1_tx_utils/config.ts:102-117`, `readonly_l1_tx_utils.ts:147-160`) the variable is a deprecated fallback of `L1_MINIMUM_PRIORITY_FEE_PER_GAS_GWEI`: a floor applied to the strategy's estimate, before the 20% bump. The estimate (`fee-strategies/p75_competitive.ts`) is the max of the RPC estimate, the p75 of pending txs and the median of the fee history's p75 tips, all of which read back the node's own tips. So with the floor set to 1 the fee still compounded in the run (first attempt, sequencer): **60.07, 72.09, 86.51, 103.81, 124.57, 149.49 gwei** (the prover's first tx 103.81). It starts at 60 and not 1.2 because the deploy's own txs carry tips of 50 and 99 gwei (`eth_feeHistory` p75 of blocks 2 and 3: 99.12, 50.06 gwei), which seed the history. I stopped that run after 6 txs.

What bounds the bid is `L1_GAS_PRICE_MAX` (`readonly_l1_tx_utils.ts:219-241`): `maxFeePerGas` is clamped to it and then `maxPriorityFeePerGas = min(priorityFee, maxFeePerGas)`. pod A now exports both, each overridable: `L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI=1` (floor) and `L1_GAS_PRICE_MAX=1`, so every bid is `maxFeePerGas = maxPriorityFeePerGas = 1 gwei`. Anvil's base fee is 0.3 gwei and falling (blocks are 0.5% full), so the whole bid is paid at an effective 1 gwei.

Replacement or speed-up: a retry (`attempt > 0`, a tx stuck for `stallTimeMs`) still bumps the previous fees by `L1_PRIORITY_FEE_RETRY_BUMP_PERCENTAGE` (50%), but the result is clamped to `L1_GAS_PRICE_MAX` again, so a replacement at the cap would be an equal-price replacement that anvil rejects as underpriced. Not hit in the run (no stalls, one tx per block, each landing in the next L1 block), and a stuck tx on a one-miner anvil is not expected; raise `L1_GAS_PRICE_MAX` if it ever happens.

### Check (second run, with both variables)

| | Result |
|---|---|
| Start | `pod_a.sh start` 18:50:35 to prover node up 18:51:47 (72 s); pod B up in 8 s. Balances right after the deploy: index 1 (sequencer) 10,000 ETH, index 2 (prover) 10,000 ETH |
| `maxPriorityFeePerGas` logged | **1 gwei, 18 of 18 sequencer txs and 3 of 3 prover txs; no other value** |
| Checkpoints | 17, checkpoint n at slot n+3 (slots 4 to 20), no slot missed, 0 `No blocks were built`, 0 ERROR lines in sequencer, prover and agent logs |
| Account | `create-account` with `fpc-sponsored`, sent at 18:52:14 (epoch 0), local processing about 6 s, included in checkpoint 3 to 8's epoch (epoch 1); tx fee 0.3599 ETH on L2 (fee juice, not L1) |
| Epoch 0 (checkpoints 1..2) | proof submitted 18:52:24; 1,379,589 steps, `ziskemu` 1.4 s |
| **Epoch 1 (checkpoints 3..8, the tx)** | proof submitted 18:53:48, inside its window; **53,664,855 steps** (new ELF), `ziskemu` 7.1 s |
| Epoch 2 (checkpoints 9..14) | proof submitted 18:54:48; 3,198,228 steps, `ziskemu` 1.5 s |
| Stop | pod B then pod A stopped; `ss -ltn \| grep -E ':28[0-9]{3}'` empty |

L2 tips at the end: proposed 18, checkpointed 17, proven 14 (checkpoint 14, epoch 2).

### Cost

| | Start | End | Spent | Per unit | ETH/day at 12 s slots, 72 s epochs | Runway |
|---|---|---|---|---|---|---|
| Sequencer (index 1) | 10,000 ETH | 9,999.995219577 ETH | 0.004780423 ETH over 17 checkpoints | **0.000281 ETH per checkpoint** | 7,200 checkpoints = 2.02 ETH | about 4,900 days (13 years) |
| Prover (index 2) | 10,000 ETH | 9,999.998674300 ETH | 0.001325700 ETH over 3 proofs | **0.000442 ETH per proof** | 1,200 proofs = 0.53 ETH | about 18,800 days |

Before (T7): about 0.5 ETH per checkpoint at the 2,000 gwei cap, 2.5 days. Cross-check, checkpoint 14's tx (`0x1ad305e0…`, block 21, type 3): `gasUsed` 181,790 x `effectiveGasPrice` 1,000,000,000 = 0.000181790 ETH, plus `blobGasUsed` 131,072 x `blobGasPrice` 1 = 131,072 wei (negligible): 0.00018179 ETH. The run's average (0.000281 ETH) is higher because the early checkpoints and the one with the account's tx use more gas (up to about 400k to 490k gas limits in the logs). The runway scales with checkpoints that carry txs.

### Deviations

- The brief's fix (the one variable) did not hold, so `L1_GAS_PRICE_MAX` was added, as the brief allowed once the fee compounded in the run.
- The run was shortened on the leader's instruction to 3 epochs (about 4 min), with the account sent in epoch 0; the 5-minute and 4-epoch minimum was dropped. The first attempt used the floor alone.

**For the user:**
- With `L1_GAS_PRICE_MAX=1` the publishers cannot outbid anyone on a chain with a base fee above about 0.3 gwei or with real competition. That is fine for anvil; do not copy this to a public L1.
- The fixed-fee variable name is a deprecated alias for a floor in this labs version. If a true fixed bid is wanted (independent of history), that is a labs change to `fee-strategies/p75_competitive.ts` or the strategy selection, not done here.
