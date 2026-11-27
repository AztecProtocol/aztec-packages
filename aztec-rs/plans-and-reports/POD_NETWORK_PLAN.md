# A single-node network on two pods: plan

Written for: the agents that implement it, one task each, who have not seen the discussion behind it.

The goal is a long-running, production-like Aztec network made of one node, on two machines ("pods") reached over SSH:

- **Pod A (CPU):** anvil as L1, one sequencer node, and one prover node with an in-process proving broker.
- **Pod B (GPU):** one prover agent that takes the epoch proof job from pod A's broker.

L1 and L2 run at mainnet timing: 12 s L1 slots, 72 s L2 slots and 32-slot epochs. The sequencer publishes every
checkpoint to L1. The prover node proves every epoch through the epoch builder, and the agent runs the epoch program.
The prover node then submits the proof to L1. L2 has the sponsored FPC in its genesis.

This plan delivers:
- the bundle script, `aztec-rs/scripts/node_bundle_prepare.sh`, which collects everything both pods run from a built
  tree;
- the startup scripts, `pod_a.sh` and `pod_b.sh`;
- a rehearsal of both pods on the dev host.

Pod B's agent still runs the epoch program in ZisK's emulator, and L1 keeps its mock verifier. ZisK's GPU proving on
pod B and L1's real verifier come after this plan (section 5).

**How to use this plan.** Section 4 lists small tasks, T1 to T5, each one topic for one agent. Read sections 1, 2
and 3, then only your own task. Your task names the files to read: read only those, narrowly (section 3, rule 1). When
you finish, append your section to the report, `POD_NETWORK_REPORT.md` at the repository root (section 6), and commit.
The next agent starts from your commits and your section of the report, so write it for them.

## 1. Context

Paths are relative to the repository root (`/mnt/user-data/facundo/aztec-packages`, branch `fc/avm-sim-rs`).

### 1.1 How the e2e tests set up L1 and L2

The closest existing setup is labs' full prover test (`labs/yarn-project/end-to-end/src/single-node/prover/server/full.test.ts`,
run by `aztec-rs/scripts/zisk_e2e.sh`), through `end-to-end/src/fixtures/setup.ts` and `fixtures/e2e_prover_test.ts`:

- **Anvil:** `startAnvil` (`labs/yarn-project/ethereum/src/test/start_anvil.ts`) runs `--block-time <L1 slot>`,
  `--hardfork osaka` and `--slots-in-an-epoch 1`. The deployment is mined with automine, then anvil switches to
  interval mining.
- **L1 contracts:** deployed by `deployAztecL1Contracts`, which runs `l1-contracts`' forge deployer from the files
  bundled in `@aztec-foundation/l1-artifacts`. It uses `realVerifier: false` (the mock verifier, which accepts any
  proof) and a genesis that funds the test accounts and the sponsored FPC.
- **Committee size 0 by default.** With a target committee size of 0, the rollup skips both the proposer check and the
  attestation check, so any address can propose
  (`l1-contracts/src/core/libraries/rollup/ValidatorSelectionLib.sol:264-269`).
  - Spartan's devnet preset instead runs a committee of 1 with a single staked validator
    (`labs/spartan/environments/network-defaults.yml:229-237`). The node signs its own attestation, and one signature
    meets 2/3+1.
  - The committee for an epoch is sampled from the validator set `lagInEpochsForValidatorSet` epochs earlier. So with
    a committee of 1, L1 cannot pick a proposer until about `lag + 1` epochs after deployment. The e2e harness skips
    that wait with cheat codes. A wall-clock node cannot.
- **The sequencer is the production one** (`PIPELINING_SETUP_OPTS`). It publishes each checkpoint with `propose`,
  blobs included. `aztec start --local-network` is not a model for this plan: it runs the AutomineSequencer and
  settles epochs synthetically.
- **Blobs:** anvil has no beacon API, so the harness points `BLOB_FILE_STORE_UPLOAD_URL` and `BLOB_FILE_STORE_URLS` at
  a shared local directory (`setup.ts:116-121`).
- **Proving:**
  - The prover node is a separate node with its validator disabled. It gets txs from the sequencer node over RPC, and
    `PROVER_NODE_EPOCH_PROOF=zisk-execute` makes it feed every checkpoint to the epoch builder (`aztec-epoch-builder`).
  - At the end of an epoch, it enqueues one `EPOCH_ZKVM_PROOF` job with the builder's input (23 to 27 MB for the
    corpus epochs).
  - An agent runs `ziskemu` on it (`labs/yarn-project/prover-client/src/zkvm/zisk_execute_prover.ts`) and returns
    6,752 zero bytes as the proof, plus the digest the program committed.
  - The node checks the digest against L1's `getEpochOutputDigest`, then calls `submitEpochRootProof`. The mock
    verifier accepts the proof.
- **Time:** the harness's clock follows anvil, and the test moves time forward with cheat codes. `aztec start` nodes
  use the system clock instead, so **anvil must never be warped** once nodes run.

### 1.2 Why a bundle, not the release image

- **The release image would carry npm's foundation packages, not this tree's.** In this tree, labs links the foundation
  packages to this checkout with `portal:` links (`labs/labs-aztec-toolchain/pins.mjs:55-106`). In
  `labs/yarn-project/node_modules` they are 19 relative symlinks to `../../../../<tree path>`:
  - bb.js, bb.js-api, bb-avm-sim and cdb;
  - wsdb and kvdb;
  - ipc-runtime, l1-artifacts and constants-codegen;
  - the protocol-circuit and protocol-contract artifacts;
  - the noir packages.

  `labs/release-image/Dockerfile.base` installs from the committed manifests, which pin
  `7.0.0-nightly.20261110` from npm. That build would miss this branch's L1 artifacts and VK tree. The root
  `Makefile:532` skips `release-image` in foundation mode for this reason.
- **The release image lacks pieces this network needs.** It has no `aztec-epoch-builder`, no ZisK and no ELF.
- **The pods may not be able to load a docker image.** A docker image needs a daemon on the pod, and on RunPod or
  vast.ai the pod is itself a container.

So the bundle mirrors the tree's runtime paths and keeps the relative symlinks. It is the same bundle for both pods,
which also keeps the agent's and the broker's versions equal: the agent checks them when it connects. Each portal
target has its own `node_modules` beside it or in an ancestor, and that is how its dependencies resolve. These are the
ancestor `node_modules` directories that exist today:
- `barretenberg/ts/node_modules`, 217 MB
- `l1-contracts/node_modules`, 118 MB
- `native-packages/{wsdb,kvdb}/node_modules`, 37 MB and 38 MB
- `ipc-runtime/ts/node_modules`, 26 MB
- `protocol/constants-codegen/node_modules`, 26 MB

None of the portal targets holds a symlink that leaves it, apart from `node_modules/.bin`. Sizes:
- `labs/yarn-project/node_modules`: 993 MB, dev dependencies included;
- the portal targets with their ancestor `node_modules`: about 0.8 GB;
- binaries: `node` 144 MB (needs `libatomic1`), `forge` 101 MB (needs `libudev1` and `libcap2`), `anvil` 51 MB,
  `bb` 52 MB, `aztec-epoch-builder` 25 MB, `noir-execute` 13 MB.

Everything is built against glibc 2.39, so the pods run Ubuntu 24.04.

### 1.3 CRS and SRS: none in the bundle

- **The node downloads its own CRS.** With `PROVER_REAL_PROOFS=true` it fetches what client-proof verification needs:
  2^16 Grumpkin points (4 MiB) plus a few BN254 points, by HTTP range requests
  (`labs/yarn-project/aztec/src/cli/util.ts:254-262`).
- **The agent must run with `PROVER_REAL_PROOFS=false`.** `start_prover_agent` preloads the server-side CRS: 2^25
  BN254 points (1 GiB) and 2^18 Grumpkin points (16 MiB). It also requires `bb` and `noir-execute` when
  `realProofs` is on, which is the default. The only job type left is `EPOCH_ZKVM_PROOF`, and its prover ignores
  `realProofs` (`prover-client/src/prover-client/prover-client.ts:203-208`).
- **The epoch builder and the ELF need nothing at runtime.** They have their 2^15 Grumpkin points compiled in
  (`aztec-rs/scripts/gen_ipa_srs.sh`).

### 1.4 The layout

```
pod A                                                      pod B (GPU)
  anvil :8545 (127.0.0.1 only)
  sequencer node   aztec start --node --sequencer   :8080 (public RPC, wallets)
  prover node      aztec start --prover-node --prover-broker   :8081 (broker; reached only by pod B)
                     └─ aztec-epoch-builder (child process)
  shared: blob file store dir, data dirs                     prover agent  aztec start --prover-agent
                                                               PROVER_BROKER_HOST=<pod A :8081>
                                                               ziskemu + chonk-epoch ELF (ZisK installed as usual)
```

The CLI also accepts all four roles in one process (`aztec/src/cli/cmds/start_node.ts:55-170`). But the e2e tests and
spartan always run the prover as its own node, so this plan runs two processes on pod A.

## 2. Decisions

Made with the user:
- **Committee size 0.** L1 skips proposer selection and attestations, so the sequencer proposes from the first slot after
  the deploy. No `--validators` at deploy time.
- **Two profiles, `profiles/real.env` and `profiles/fast.env`,** chosen with `PROFILE=real|fast` (default `real`).
  - **`real`, mainnet timing.** The values come from `network-defaults.yml`'s `l1-contracts` and `_prodlike` blocks:
    - 12 s L1 slots, 72 s L2 slots, 32-slot epochs (38.4 min);
    - lag 2/1, proof submission within 1 epoch;
    - 6 s blocks, 10 blocks per checkpoint, the `_prodlike` sequencer limits.
  - **`fast`, spartan's devnet timing** (`network-defaults.yml:229-245`):
    - 12 s L1 slots, 36 s L2 slots, 8-slot epochs (4.8 min);
    - lag 1/1, proof submission within 1 epoch;
    - 3 s blocks, 9 blocks per checkpoint, and the devnet's checkpoint-sync grace.
    - The rest is as in `real`. It is the profile for the rehearsal and for quick iterations.
  - **In both:** `AZTEC_TARGET_COMMITTEE_SIZE=0` and `AZTEC_SLASHER_ENABLED=false`.

  Every value is written `${VAR:-value}`, so the environment can override it. The L1 timing is fixed when the contracts
  are deployed, so `deploy` records the profile in `$DATA_DIR/profile`. Every later command uses the recorded profile
  and refuses a different `PROFILE`; changing profile takes a `reset`. Mainnet's staking, entry-queue and slashing
  values are not copied: with a committee, mainnet's `AZTEC_ENTRY_QUEUE_BOOTSTRAP_VALIDATOR_SET_SIZE: 500` would keep a
  single validator from ever activating.
- Both pods get the same bundle. Pod B gets ZisK the usual way: the `zisk-runpod` bundle and `zisk_runpod.sh setup`.
- No CRS or SRS in the bundle (section 1.3).
- The bundle script stages a directory that is updated with `rsync -a`, and writes a tarball only when asked.
- **Copies to a pod are compressed:** `rsync -az --delete <bundle>/ <pod>:<dir>/`. With rsync 3.2 or later on both
  ends, `-z` picks zstd. Most of the bundle is JavaScript, which compresses well. Local copies leave out `-z`: the
  bundle script's staging and the rehearsal's two copies on the dev host. rsync doesn't compress a local copy anyway.
- L1 is anvil, with the mock verifier. The agent runs `ziskemu`. Real GPU proving and L1's real verifier come later.
- L2 genesis has the sponsored FPC.

Defaults the scripts make configurable. The user can change them; the report states what was used:
- **No test accounts in genesis** (`TEST_ACCOUNTS=false`). Accounts pay with the sponsored FPC.
- **Broker transport: an SSH tunnel from pod B to pod A** (`pod_b.sh tunnel`), so the unauthenticated broker port is
  never public. A direct `BROKER_URL` is supported for pods on a private network.
- **Keys:** anvil's default test mnemonic. Index 0 deploys, index 1 is the validator, sequencer publisher and coinbase,
  and index 2 is the prover publisher. All are funded by anvil.

## 3. Rules

1. **Read narrowly:** grep first, then `sed -n` ranges. Never `cat` a whole large file, and pipe long output through
   `tail` or `grep`. Your task's Read list is the starting point, not a ceiling. Don't read whole directories.
2. **No labs or foundation code changes.** This plan writes only:
   - `aztec-rs/scripts/node_bundle_prepare.sh`
   - `aztec-rs/scripts/pod/` (`pod_a.sh`, `pod_b.sh`, `pod_lib.sh`, `profiles/{real,fast}.env`)
   - the report

   If a step seems to need a labs change (a config not settable from the environment, a bug), stop and say so in
   the report and your final message.
3. **Dev-host runs stay small and isolated.**
   - Run every process of a rehearsal under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`, like
     `zisk_e2e.sh`'s `limited`.
   - Use ports from 28000 up (`PORT_BASE=28000`): other agents' e2e tests use 8545 and 8080.
   - Keep data under `aztec-rs/runs/pod-rehearsal-<UTC time>/`, and stop every process you start before you finish.
   - Run only the checks your task names.
4. **Build only what is needed** (`zisk_e2e.sh` shows how):
   - the builder: `cargo build --release --locked -p aztec-epoch-service` in `aztec-rs`;
   - the ELF: `aztec-rs/scripts/zisk.sh build --program chonk-epoch --thin-lto`, then `zisk.sh elf …` for its path.

   Don't run `make fast`, `make labs-yarn-project` or other aggregate targets. The labs TS build is a precondition the
   bundle script checks, not something it runs.
5. **Script style:**
   - Follow `aztec-rs/scripts/zisk_runpod_prepare.sh` and `zisk_runpod.sh`: a usage header listing every
     subcommand and option, `set -euo pipefail`, and subcommands.
   - Prepare steps run in parallel where they are independent, and are incremental (a rerun with nothing changed costs
     seconds).
   - Every subcommand can be run again safely.
6. **Commits:**
   - Conventional, staging files by name (never `git add -u` or `-A`; `labs` must stay unstaged).
   - Measurements go in the commit message: sizes, times.
   - Append the report with a single `cat >> POD_NETWORK_REPORT.md`, and never rewrite it.

## 4. Tasks

### T1. `node_bundle_prepare.sh`

**Read:**
- `labs/release-image/Dockerfile.dockerignore` (whole): the list of yarn-project runtime files.
- `labs/release-image/Dockerfile` (whole) and `Dockerfile.base:40-75`: the runtime environment the image sets
  (`BB_*`, `NOIR_EXECUTE_*`, `UV_THREADPOOL_SIZE`, tcmalloc `LD_PRELOAD`).
- `labs/labs-aztec-toolchain/pins.mjs:55-106`.
- `aztec-rs/scripts/zisk_e2e.sh:20-55`.
- `aztec-rs/scripts/zisk_runpod_prepare.sh`: its header, and grep it for how it runs jobs in parallel and caches.

**Do.** Write `aztec-rs/scripts/node_bundle_prepare.sh [-o <dir>] [--tar]`. The default `<dir>` is
`aztec-rs/target/node-bundle`. It does the following:

1. **Check the preconditions** and fail with a message saying what to build:
   - `labs/yarn-project/node_modules/@aztec-foundation/bb.js` is a symlink (the use-local state);
   - every workspace's `dest/` exists;
   - `barretenberg/cpp/build/bin/bb` and `noir/noir-repo/target/release/noir-execute` exist;
   - `anvil`, `forge` and `cast` are on the PATH.
2. **Build what it owns, in parallel:** the epoch builder and the thin-LTO chonk-epoch ELF (rule 4). Both are
   incremental.
3. **Stage, with `rsync -a --delete` into `<dir>/tree/`, keeping symlinks:**
   - The yarn-project runtime files: the dockerignore's `!/yarn-project/...` lines, translated to rsync filters and read
     from that file, not copied into the script, plus `node_modules`.
   - The portal targets: computed from the out-of-tree symlinks in `labs/yarn-project/node_modules` (depth 2), not a
     fixed list.
   - Every `node_modules` directory in an ancestor of a portal target, up to the repository root.
4. **Copy into `<dir>/bin/`, as real files:** `node`, `anvil`, `forge`, `cast`, `bb`, `noir-execute` and
   `aztec-epoch-builder`. Also write a `bin/aztec` wrapper that runs `bin/node tree/labs/yarn-project/aztec/dest/bin/index.js`.
5. **Copy the ELF** to `<dir>/elf/chonk-epoch.elf`, and copy `aztec-rs/scripts/pod/` to `<dir>/scripts/`.
6. **Write `<dir>/MANIFEST`:**
   - the root and labs commits, with dirty flags;
   - `labs/labs-aztec-toolchain/fnd-hashes`;
   - the SHA-256 of every binary and of the ELF;
   - the `node` and `anvil` versions;
   - the bundle's size.
7. **Check the result:**
   - `find <dir> -xtype l` is empty.
   - `bin/aztec --version` runs.
   - Each external package resolves from inside `<dir>` to a real path under `<dir>`. This catches a link back into
     the dev tree.
8. **With `--tar`:** write `<dir>.tar.gz` with `pigz` if it is installed, or `gzip` otherwise.

**Check:**
- Run it twice. Record the first run's time and size, and the second run's time and rsync's transferred bytes; the
  second should take seconds.
- Run it with `--tar` once and record the tarball's size.

**Report:**
- the bundle layout;
- the sizes per part (yarn-project files, `node_modules`, portal targets, ancestor `node_modules`, `bin`);
- the times;
- anything in the dockerignore list that didn't translate cleanly.

### T2. Pod A, L1: `pod_lib.sh`, the profiles, `pod_a.sh setup|l1|deploy`

**Read:**
- `labs/spartan/environments/network-defaults.yml:1-121` and `:163-260`.
- `labs/yarn-project/cli/src/cmds/l1/index.ts:29-66` (the `deploy-l1-contracts` flags).
- `labs/yarn-project/cli/src/cmds/l1/deploy_l1_contracts_cmd.ts:18-110`.
- `labs/yarn-project/ethereum/src/test/start_anvil.ts:95-135`.
- `anvil --help`, grepped for `state`, `block-time`, `prune` and `slots-in-an-epoch`.

**Do:**
- **`pod_lib.sh`.** Process helpers shared by both pods:
  - start a named process in the background with a pid file and a log under `$DATA_DIR/logs/`;
  - `stop` (SIGTERM, then SIGKILL after a timeout), `status` and `logs <name>` (tail);
  - bundle paths, loading the profile (`PROFILE`, or the one `deploy` recorded), `PORT_BASE` and `DATA_DIR`;
  - key derivation with `bin/cast wallet private-key --mnemonic … --mnemonic-index <i>`.
- **`profiles/real.env` and `profiles/fast.env`.** The values from section 2, each with a comment naming its source
  line in `network-defaults.yml`.
- **`pod_a.sh setup [--no-apt]`.** Installs `libatomic1 libudev1 libcap2 libtcmalloc-minimal4t64 curl jq rsync` and
  checks glibc ≥ 2.39 and that `bin/*` run. `--no-apt` is for the dev host.
- **`pod_a.sh l1 start|stop`.** Runs anvil on 127.0.0.1 with:
  - `--block-time $ETHEREUM_SLOT_DURATION`, `--chain-id 31337`, `--hardfork osaka`;
  - anvil's default `--slots-in-an-epoch` (32, mainnet-like finality);
  - its state persisted under `$DATA_DIR/anvil/` (`--state` and, if available, a periodic dump), so that a restart
    keeps L1.

  T5 records anvil's memory at the end of its run.
- **`pod_a.sh deploy`.** Runs `bin/aztec deploy-l1-contracts --json --sponsored-fpc` with:
  - `[--test-accounts]` when `TEST_ACCOUNTS=true`;
  - `--validators <index 1 address>` only when `AZTEC_TARGET_COMMITTEE_SIZE` is overridden to a non-zero value;
  - the profile's env.

  It saves the JSON to `$DATA_DIR/l1-contracts.json` and the profile to `$DATA_DIR/profile`. It is a no-op when that
  file exists and the registry address has code on anvil. `pod_a.sh reset` stops everything and wipes `$DATA_DIR`
  after a confirmation prompt (`--yes` skips it).
- anvil's `--block-time` comes from the profile, so `l1 start` before the first `deploy` needs `PROFILE` (default
  `real`), and after it uses the recorded one.

**Check (dev host, `PROFILE=fast`, `PORT_BASE=28000`, rule 3):**
- `setup --no-apt` passes.
- `l1 start`, then `deploy`. Record the deploy time and the registry address.
- Run `deploy` again; it is a no-op. `PROFILE=real deploy` is refused.
- `l1 stop` and `l1 start`; the registry still has code.
- `l1 stop`.

### T3. Pod A, nodes: `pod_a.sh start|stop|status|logs`

**Read:**
- `labs/yarn-project/aztec/src/cli/cmds/start_node.ts:55-170`.
- `labs/yarn-project/aztec/src/cli/aztec_start_options.ts:140-300` (ports, roles).
- `labs/yarn-project/prover-node/src/config.ts:40-160`.
- `labs/yarn-project/end-to-end/src/fixtures/e2e_prover_test.ts:262-305` (the prover node config the test uses).
- `labs/yarn-project/end-to-end/src/fixtures/setup.ts:116-121` and `:383-400`.
- `labs/spartan/aztec-prover-stack/values.yaml:1-100` (how spartan configures the prover node and broker).

**Do.** `pod_a.sh start` starts, in order, whichever of these is not running: anvil (T2), `deploy` (T2), the sequencer
node, and the prover node. `stop`, `status` and `logs <name>` use `pod_lib.sh`.

- **Common env:**
  - `ETHEREUM_HOSTS`, `L1_CHAIN_ID=31337`, and `REGISTRY_CONTRACT_ADDRESS` from the deploy JSON;
  - `SPONSORED_FPC=true`, and `TEST_ACCOUNTS` exactly as deployed, so the genesis roots match;
  - `P2P_ENABLED=false`;
  - `PROVER_REAL_PROOFS=true`, with `BB_BINARY_PATH`, `NOIR_EXECUTE_BINARY_PATH` and their working directories as the
    release image sets them;
  - `BLOB_FILE_STORE_UPLOAD_URL` and `BLOB_FILE_STORE_URLS` both set to `file://$DATA_DIR/blobs`;
  - the profile's sequencer values.
- **Sequencer:**
  - `bin/aztec start --node --sequencer`;
  - `AZTEC_PORT=$PORT_BASE+80`, `AZTEC_ADMIN_PORT=$PORT_BASE+880` (on a pod, with `PORT_BASE` 8000: 8080 and 8880);
  - `DATA_DIRECTORY=$DATA_DIR/sequencer`;
  - `VALIDATOR_PRIVATE_KEYS` and `SEQ_PUBLISHER_PRIVATE_KEY` from index 1, `COINBASE` its address.
- **Prover:**
  - `bin/aztec start --prover-node --prover-broker`;
  - `AZTEC_PORT=$PORT_BASE+81`, `AZTEC_ADMIN_PORT=$PORT_BASE+881`;
  - `DATA_DIRECTORY=$DATA_DIR/prover`;
  - `TX_COLLECTION_NODE_RPC_URLS` set to the sequencer's RPC;
  - `PROVER_PUBLISHER_PRIVATE_KEY` from index 2;
  - `PROVER_AGENT_COUNT=0`;
  - `PROVER_NODE_EPOCH_PROOF=zisk-execute` and `PROVER_NODE_EPOCH_BUILDER_BIN=bin/aztec-epoch-builder`.
- **`status` prints:**
  - each process's state;
  - the L1 block number (`bin/cast block-number`);
  - the sequencer's L2 tips (proposed, checkpointed, proven) through its public JSON-RPC (find the method in
    `stdlib/src/interfaces/aztec-node.ts`);
  - the last line of each log that mentions a checkpoint or an epoch proof.

**Known risks to check, not to fix (rule 2):**
1. **Tx collection with P2P off.** If the prover node can't collect txs over `TX_COLLECTION_NODE_RPC_URLS`, retry with
   `P2P_ENABLED=true` and `SEQ_MIN_PEERS_TO_PROPOSE=0` on both nodes (distinct `P2P_PORT`s, the prover bootstrapping
   to the sequencer), and report which worked. T3 has no txs, so this shows up in T5.
2. **The inbox catch-up floor.** The sequencer refuses to start below it, and the bypass is not settable from the
   environment (`sequencer-client/src/config.ts:298`). Both profiles should clear it: 10 blocks per 72 s slot, and the
   devnet's 9 per 36 s slot. If one doesn't, report the numbers.

**Check (dev host, `PORT_BASE=28000`, rule 3):**
- `PROFILE=fast`: `start`. At least 3 consecutive checkpoints land on L1, one per 36 s slot from the first slot after
  the deploy, as shown by `status`.
- `stop`, then `start`; the nodes resume from their data and checkpoints continue.
- No agent runs in this task, so epoch proofs are expected to fail or time out. Record what the prover node logs.
- Then `stop`. No agent runs the `real` profile, which is too slow for testing; `fast` covers the checks (the user's
  decision).

### T4. Pod B: `pod_b.sh setup|tunnel|start|stop|status|logs`

**Read:**
- `labs/yarn-project/aztec/src/cli/cmds/start_prover_agent.ts:20-60`.
- `labs/yarn-project/prover-client/src/zkvm/config.ts` (20 lines).
- `labs/yarn-project/prover-client/src/proving_broker/config.ts:90-180`.
- `aztec-rs/scripts/zisk_runpod.sh:1-60`.

**Do:**
- **`setup [--no-apt]`.** The same apt packages as pod A without `libudev1` and `libcap2`. It checks that ZisK is
  installed: `ziskemu` at `$ZISKEMU`, or `~/.zisk/bin/ziskemu`. It doesn't install ZisK: that is the `zisk-runpod`
  bundle's `zisk_runpod.sh setup`, and the message says so.
- **`tunnel <ssh target> [-p <port>]`.** Keeps `ssh -N -L 127.0.0.1:<local>:127.0.0.1:<pod A broker port>` running in a
  restart loop, as a named process with `ServerAliveInterval`. The local port is `$PORT_BASE+81` by default.
- **`start`:**
  - `bin/aztec start --prover-agent` with:
    - `PROVER_BROKER_HOST` (`BROKER_URL`, default the tunnel's local end);
    - `PROVER_AGENT_COUNT=1`;
    - `PROVER_AGENT_PROOF_TYPES=EPOCH_ZKVM_PROOF`;
    - `PROVER_REAL_PROOFS=false` (section 1.3);
    - `ZISK_EPOCH_ELF=elf/chonk-epoch.elf` and `ZISKEMU`.
  - Check that `$HOME/.bb-crs` gained nothing after start, which confirms no CRS download.
- **`status`.** The agent's state, the broker's reachability, and the last job lines of its log.

**Check (dev host, `PORT_BASE=28000`, rule 3):**
- `setup --no-apt`.
- With T3's pod A running from the same bundle, start the agent directly against `http://127.0.0.1:28081`, without a
  tunnel.
- It connects with no version error. Record the log line.
- `tunnel` is checked only for argument handling (`--help`, a bad target fails clearly). There is no second host here.

### T5. Rehearsal on the dev host, end to end

**Read:**
- The report sections of T1 to T4.
- `labs/yarn-project/cli-wallet/src/utils/options/fees.ts:40-70`, `:128-133` and `:191-196` (`fpc-sponsored` takes
  `fpc=<address>`; `cli-wallet/src/utils/well_known_contracts.ts` knows the SponsoredFPC), and the cli-wallet commands
  needed to create an account, deploy, send and simulate (grep `cli-wallet/src/cmds/index.ts`).
- The Token's functions, by grep in `labs/noir-projects/noir-contracts/contracts/app/token_contract/src/main.nr`:
  `constructor`, `mint_to_private`, `mint_to_public`, `transfer`, `balance_of_private`, `balance_of_public`.

**Do and check, `PROFILE=fast`, `PORT_BASE=28000`, rule 3.** This takes about three 4.8-min epochs. Watch it with
`status` once a minute or less often, not a tight poll, and record anvil's and each node's memory at the end.
1. **Build and start.**
   - First add a `bin/aztec-wallet` wrapper to `node_bundle_prepare.sh`. It sets the same environment as `bin/aztec`
     (`BB_BINARY_PATH` especially, for client proofs) and runs `tree/labs/yarn-project/cli-wallet/dest/bin/index.js`.
     The bundle already holds the wallet's `dest` and `noir-contracts.js/artifacts`.
   - Prepare the bundle, then rsync it to two separate directories, which stand in for pod A and pod B.
   - Start pod A and pod B (direct URL).
2. **Empty epoch.** Epoch 0 begins at the deploy and has no txs. It is proven: the proven tip reaches its last
   block, and L1 accepted `submitEpochRootProof`. Record, from the logs:
   - the time from the epoch's end to submission;
   - the builder's `Finish` time;
   - `ziskemu`'s steps and time.

   An epoch without txs has not gone through the builder and the program before. If it fails, record the error and
   stop at this step.
3. **One transaction.**
   - With pod A's copy's `bin/aztec-wallet`, which is the same build the network runs, against pod A's RPC
     (`http://127.0.0.1:28080`), with real client proofs, create an
     account and send one transaction (the account deployment itself is enough), paying with `fpc-sponsored`.
   - The epoch holding it is proven. Record the same numbers as for the empty epoch.
4. **Tokens.** With the same wallet, each step paid with `fpc-sponsored`:
   - deploy a `Token` (`noir-contracts.js`'s `token_contract-Token`; constructor `admin, name, symbol, decimals`),
     with the account from step 3 as admin, so it can mint any amount;
   - mint to itself, once private (`mint_to_private`) and once public (`mint_to_public`);
   - create a second account and send it tokens privately (`transfer`);
   - read both balances (`simulate balance_of_private` / `balance_of_public`).

   Record each command's wall time. The epochs holding these transactions are proven like the others; note how many
   transactions each epoch held.
5. **Agent restart.** Stop and start pod B's agent between two epochs. The next epoch is still proven.
6. **Clean up.** `stop` both, and leave the run directory with the logs.

**Report:** a runbook the user can paste on real pods, in this order:
1. `rsync -az --delete` the bundle to both pods (section 2).
2. Pod B: `zisk_runpod.sh setup`, then `pod_b.sh setup`.
3. Pod A: `pod_a.sh setup`, then `pod_a.sh start`.
4. Pod B: `pod_b.sh tunnel <pod A>`, then `pod_b.sh start`.
5. `status` on both.

The runbook also gives:
- the expected timeline per profile:
  - the first checkpoint lands in the first slot after the deploy;
  - then one checkpoint per slot: 72 s with `real`, 36 s with `fast`;
  - each epoch's proof lands on L1 shortly after the epoch ends: every 38.4 min with `real`, every 4.8 min with `fast`;
  - the proof's delay after the epoch ends, as measured here;
- which ports pod A must expose: the sequencer RPC for wallets, and SSH for the tunnel.

It ends with **"Using the network from the dev host"**: the exact commands that steps 3 and 4 ran, as run, for the
user to reuse:
- the wallet invocation (a bundle's `bin/aztec-wallet`: on the dev host, the copy that was rsynced to the pods) and
  its node URL: the rehearsal's, and the pods' through
  `ssh -N -L 8080:127.0.0.1:8080 <pod A>`;
- where the sponsored FPC's address comes from, and the `--payment` value;
- creating an account;
- deploying a token, minting to yourself (private and public), sending to another account, and reading balances;
- the wallet's data directory: one per network, since a `reset` makes a new network and the old wallet state no longer
  matches it.

## 5. Later, not in this plan

- **ZisK's production setup on pod B.** A GPU prover mode in the agent next to `zisk-execute`. It proves with
  `cargo-zisk` (or ZisK's long-lived `serve` coordinator, which saves 15 to 26 s a proof) and returns the 6,752-byte
  pilfflonk proof and the digest from the public values. The node side needs no change.
- **L1's real verifier.** A branch in `l1-contracts/script/deploy/DeployRollupLib.sol:_deployVerifier` (which reverts
  today) that deploys `PilfflonkVerifier` and `ZiskEpochVerifier(programVK, rootCVadcopFinal)`. `programVK` belongs to
  the exact ELF the agent runs: thin and fat LTO differ. Then a `--real-verifier` deploy on pod A.
- **A proof store for large epochs.** The input grows by about 0.1 MB per tx over a ~19 MB base, so a full mainnet-rate
  epoch is hundreds of MB passed inline through the broker. `PROVER_PROOF_STORE` with a bucket would avoid that.
- **A production-only `node_modules`,** to shrink the bundle.
- **Process supervision with restarts, a tx load (the bot), and metrics.**

## 6. Report

`POD_NETWORK_REPORT.md` at the repository root. It opens with `Written for: the user, who owns this work.` and a
section "Decisions for the user", which lists anything a task could not settle. Then come one section per task: what
was done, the commits, the deviations from this plan and why, the measurements, and what the next task needs to know.
