# Pod network runbook

A single-node Aztec network on two pods:
- **Pod A:** anvil as L1, the sequencer, and the prover node with its broker.
- **Pod B:** the prover agent. For each epoch it calls the zisk-runpod bundle's `epoch_prove.sh`, which proves the
  epoch program on pod B's GPUs (real proofs, the default) or runs it in ZisK's emulator (fake proofs).

Both pods run the node bundle. Pod B also runs the zisk-runpod bundle: ZisK, the epoch program's ELF, its
verification key and `epoch_prove.sh`. Paths are relative to the repository root.

## 1. Prepare (dev host)

The tree must be built: labs' yarn-project compiled in the use-local state, `bb` and `noir-execute` built, and
`anvil`, `forge` and `cast` installed. The script checks this and says what is missing.

```bash
aztec-rs/scripts/node_bundle_prepare.sh          # writes aztec-rs/target/node-bundle (about 2.2 GB)
```

- It also packs `vk/chonk-epoch-default.vk.json`, the epoch program's VK file that pod A deploys the real verifier
  with. It is derived as `zisk_runpod_prepare.sh` derives its `elf/chonk-epoch-default.vk.json` (same ELF, same
  cache), so it needs ZisK on the dev host; a new ELF adds about 4 minutes of build and setup.
- A rerun with nothing changed takes seconds.
- `-o <dir>` writes the bundle elsewhere.
- `--tar` also writes a tarball.

The zisk-runpod bundle needs a chonk-epoch job, so that the fat-LTO ELF and its VK file are in it. Build it from the
same commit as the node bundle:

```bash
cd aztec-rs && scripts/zisk_runpod_prepare.sh \
  --job epoch-32 --program chonk-epoch --run corpus/live-m2/epoch-32-sha256/run.bin \
    --seed corpus/live-m2/epoch-32-sha256/seed.bin
# writes aztec-rs/target/zisk-runpod.tar.gz (about 180 MB); 6.5 min with a stale ELF to rebuild
```

## 2. Deploy to the pods

```bash
rsync -az --delete aztec-rs/target/node-bundle/ <pod A>:<dir>/
rsync -az --delete aztec-rs/target/node-bundle/ <pod B>:<dir>/
scp aztec-rs/target/zisk-runpod.tar.gz <pod B>:
```

On pod A:
```bash
<dir>/scripts/pod_a.sh setup
```

On pod B:
```bash
tar xzf zisk-runpod.tar.gz                # in the home directory: ~/zisk-runpod
~/zisk-runpod/zisk_runpod.sh setup        # ZisK, its proving and SNARK keys (RUNPOD_DEPLOY.md, section 1.2)
<dir>/scripts/pod_b.sh setup
```

`setup` installs the few apt packages the bundle needs and checks the binaries. Both pod scripts take:
- `DATA_DIR`, default `$HOME/aztec-pod`;
- `PORT_BASE`, default 8000.
- `POD_B_BROKER_PORT`, default 18081: pod B's local end of the tunnel (pod A's reverse forward listens on it, pod B's
  `tunnel` binds it, and it is the agent's default `BROKER_URL`).

`pod_b.sh` also takes `EPOCH_PROVE_BIN_PATH`, default `~/zisk-runpod/epoch_prove.sh`.

Ports:

| Pod | Port | Service | Exposure |
|---|---|---|---|
| A | 8080 | Sequencer RPC | Expose it, for wallets; for the demo page, through a Cloudflare quick tunnel (section 5) |
| A | 8090 | Telemetry provider (the demo page's live view) | Through a Cloudflare quick tunnel (section 5) |
| A | 8081 | Prover node and broker | Not public: the broker has no authentication. Pod B reaches it through an SSH tunnel, or directly on a private network. |
| B | 18081 | Local end of the tunnel (`POD_B_BROKER_PORT`) | Pod B's loopback only. Not 8081: RunPod's nginx listens on 0.0.0.0:8081 of a pod. |
| A | 8545 | anvil | Bound to 127.0.0.1 |
| B | 7000, 50051, 9090 | ZisK's coordinator (clients, workers, metrics) | Don't map them: no authentication |

## 3. Run the network

Start pod B first, then pod A. Before that, choose how pod B's agent reaches pod A's broker (pod A's 8081):

| Link | When | How | The agent's broker |
|---|---|---|---|
| Tunnel from pod A (`ssh -R`) | pod A can ssh into pod B. Always the case when pod A is the dev host, which exposes no port. | `pod_a.sh tunnel <pod B ssh target> [-p <ssh port>]` on pod A | the default, `http://127.0.0.1:18081` |
| Tunnel from pod B (`ssh -L`) | pod B can ssh into pod A | `pod_b.sh tunnel <pod A ssh target> [-p <ssh port>]` on pod B | the default, `http://127.0.0.1:18081` |
| Direct | pod A's 8081 is reachable on a private network | nothing | `BROKER_URL=http://<pod A>:8081` |

**1. Pod B.**
```bash
~/zisk-runpod/zisk_runpod.sh serve                    # real proofs only; returns once the workers are ready
<dir>/scripts/pod_b.sh tunnel <pod A ssh target>      # only for a tunnel from pod B
<dir>/scripts/pod_b.sh start                          # with BROKER_URL=http://<pod A>:8081 for a direct link
```
- **`serve`** is ZisK's prover service: a coordinator and a worker per GPU. It loads the proving key once (about
  30 s) and sets up the bundle's ELF. It stays up across agent restarts. `zisk_runpod.sh status` shows its workers,
  `zisk_runpod.sh stop` stops it, and its logs are in `~/work/serve`.
- **`start`** runs `epoch_prove.sh check` first and refuses if `serve` is not ready. It then warns that the broker
  does not answer: the agent retries it until pod A is up.
- **Fake proofs:** `EPOCH_REAL_PROOFS=0 <dir>/scripts/pod_b.sh start` runs each epoch in ZisK's emulator and sends
  L1 a fake proof. It needs neither `serve` nor a GPU, and pod A must run the mock verifier (`REAL_VERIFIER=0`). The agent reads
  the variable when it starts.

**2. Pod A.**
```bash
<dir>/scripts/pod_a.sh tunnel <pod B ssh target> [-p <ssh port>]   # only for a tunnel from pod A
PROFILE=fast <dir>/scripts/pod_a.sh start      # anvil, deploy, sequencer, prover node
```
- **The tunnel** needs no running node: it listens on pod B's loopback (18081, or `POD_B_BROKER_PORT` on both pods)
  at once and forwards to pod A's 8081 once the prover node is up. It reports "up" only when a broker request sent
  from pod B through the port gets the broker's reply, or the forward is ours and the broker is not up yet (it
  says so). Another server on the port, such as nginx on 8081, fails the command. `pod_b.sh tunnel` needs an ssh
  process listening on 18081. `pod_a.sh stop` and `start` leave it up; `pod_a.sh tunnel stop` stops it, and so does
  `reset`.
- **Profiles:**
  - `fast` is the tested one: 12 s L1 and L2 slots, 1 s blocks, 72 s epochs.
  - `real` (mainnet timing, the default) has not been run yet.
- **Profile changes:** the first start records the profile; changing it later needs a `reset`.
- **Verifier:** by default L1 runs ZisK's verifier with the epoch program's key from the node bundle's
  `vk/chonk-epoch-default.vk.json`. `ZISK_PROGRAM_VK_FILE=<file>` picks another VK file, for example the zisk-runpod
  bundle's `elf/chonk-epoch-default.vk.json`. For fake proofs, run the mock verifier instead, which accepts any proof
  (a fake proof is all zeros, and ZisK's verifier rejects it):
  ```bash
  REAL_VERIFIER=0 PROFILE=fast <dir>/scripts/pod_a.sh start
  ```
  - The key is the ROM root of one ELF and changes with every rebuild of it, so the node bundle and the zisk-runpod
    bundle pod B proves with must come from the same commit. `MANIFEST`'s `epoch program` line and `BUILD_INFO` show
    the ELF each was built from. A proof of another ELF fails the check on L1 and the epoch is lost.
  - The first `l1 start` or `deploy` records the choice in `$DATA_DIR/verifier`; a different verifier or key later
    needs a `reset`, and the variables can then be left out of a restart. `pod_a.sh status` shows the verifier (and,
    once deployed, the program key the L1 contract holds).
  - A VK file together with `REAL_VERIFIER=0` is refused.
- **On a shared dev host,** run `pod_a.sh` under a CPU and memory limit, for example
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`.

Other orders work too. The agent retries the broker until it answers, and each epoch's job waits in the broker until
an agent takes it. An epoch is lost only if its proof misses L1's deadline (in `fast`, the end of the next epoch).
Starting pod B first means nothing waits on it.

Watch it:
```bash
<dir>/scripts/pod_a.sh status       # processes, L1 block, L2 tips (proposed, checkpointed, proven)
<dir>/scripts/pod_a.sh logs <anvil|deploy|sequencer|prover|tunnel> [-f]
<dir>/scripts/pod_b.sh status       # agent, tunnel, broker reachability (at the agent's BROKER_URL), proof mode, recent jobs
<dir>/scripts/pod_b.sh logs [-f]    # also each proof's steps and durations, from epoch_prove.sh
~/zisk-runpod/zisk_runpod.sh status # ZisK's workers
```

The proven tip should trail the checkpointed tip by at most about one epoch.

What a proof does:
- **Real:** `cargo-zisk remote prove` on `serve`, then `cargo-zisk-dev export-solidity-calldata` (the bytes L1's
  verifier takes), then `aztec-zisk verify` against the ELF's VK, on pod B, before the proof goes back. L1 checks it
  again with the real verifier, pod A's default (step 3, "Verifier"); with the mock verifier, pod B's
  check is the only one.
- **Late:** a proof not done by L1's deadline for its epoch (in `fast`, about 72 s after the epoch ends) is
  abandoned. The prover node aborts the job and never sends it again, the agent cancels the proof on the GPU, and
  the unproven checkpoints are pruned and built again. Expect this when an epoch takes one GPU longer than that.
- **Lost link:** the agent reconnects to the broker by itself. A proof running while the link is down for 30 s or
  more is lost, and its job is not sent again.

| Command | What it does |
|---|---|
| `pod_a.sh stop [--keep-l1]` | Stops pod A's nodes and anvil; the tunnel stays (`pod_a.sh tunnel stop`) |
| `pod_b.sh stop` | Stops the agent and the tunnel, and cancels a running proof (`epoch_prove.sh abort`) |
| `start` | Resumes from the data |
| `pod_a.sh reset` | Wipes `DATA_DIR` for a fresh network (it asks first; `--yes` skips that) |

Never stop a proof with SIGTERM or SIGKILL: `cargo-zisk` cancels its job at the coordinator only on SIGINT. Without
that cancel, the job keeps the GPU busy. Use `epoch_prove.sh abort`.

## 4. Use the wallet (dev host)

Use the wallet of the bundle that went to the pods. It must be the same build as the network, or the node rejects its
proofs. `aztec-rs/target/node-bundle` is that copy until you rerun the prepare script.

Reach the sequencer through a tunnel, or use pod A's 8080 directly if it is open:
```bash
ssh -N -L 8080:127.0.0.1:8080 <pod A>
```

```bash
BUNDLE=aztec-rs/target/node-bundle
WALLET_DIR=~/aztec-wallets/<network>        # one per network: after a reset, start a new one
W="$BUNDLE/bin/aztec-wallet -d $WALLET_DIR -n http://127.0.0.1:8080"
ART=$BUNDLE/tree/labs/yarn-project/noir-contracts.js/artifacts
TOKEN=$ART/token_contract-Token.json
```

The wallet proves on the dev host with native `bb`, using the CRS in `~/.bb-crs`.

**Register the sponsored FPC.** Do this once per wallet, before its first transaction; it is not itself a transaction.
- The FPC is funded in genesis and pays every transaction's fee.
- Its address is the same on every network deployed from this build. Every wallet command prints it at startup, on
  the line after `Data stored in database with alias contracts:SponsoredFPC`.
- The alias doesn't work as `register-contract`'s argument, so pass the address.

```bash
FPC=0x2aab28b9816b3bb988115f0734a7532258f4044a744a1fc4f59f9c3f11f484c8
$W register-contract $FPC $ART/sponsored_fpc_contract-SponsoredFPC.json
PAY=(--payment method=fpc-sponsored,fpc=$FPC)
```

**Create accounts.** Each one is a transaction; the address is the first line of the output.
```bash
$W create-account -a acc1 "${PAY[@]}"
$W create-account -a acc2 "${PAY[@]}"
ACC1=<acc1's address>
ACC2=<acc2's address>
```

**Deploy a token, with acc1 as admin.** The constructor takes `admin, name, symbol, decimals`, and the command
prints `Contract deployed at <address>`.
```bash
$W deploy $TOKEN --args $ACC1 TestToken TST 18 -f acc1 -a token "${PAY[@]}"
TOK=<the deployed address>
```

**Mint tokens out of thin air.** The admin can mint any amount, privately or publicly:
```bash
$W send mint_to_private --args $ACC1 1000 -c $TOKEN -ca $TOK -f acc1 "${PAY[@]}"
$W send mint_to_public  --args $ACC1 500  -c $TOKEN -ca $TOK -f acc1 "${PAY[@]}"
```

**Send tokens privately:**
```bash
$W send transfer --args $ACC2 300 -c $TOKEN -ca $TOK -f acc1 "${PAY[@]}"
```

**Read balances.** Read a private balance from its owner's account (`-f`), after the transfer's block is checkpointed:
```bash
$W simulate balance_of_private --args $ACC1 -c $TOKEN -ca $TOK -f acc1     # 700n
$W simulate balance_of_private --args $ACC2 -c $TOKEN -ca $TOK -f acc2     # 300n
$W simulate balance_of_public  --args $ACC1 -c $TOKEN -ca $TOK -f acc1     # 500n
```

Each transaction takes 11 to 18 s on the dev host, most of it client proving. A balance read takes 2 to 4 s.

## 5. The demo page (aztec-turbo)

The page (`aztec-turbo/`, deployed as a static HTTPS site) reads the live view from the telemetry provider on pod A
and sends the viewer's transactions to the sequencer RPC. Both must be reachable over HTTPS: Cloudflare quick tunnels
provide that with no account, no TLS on the pod and no inbound port.

**Telemetry provider.** It follows `$DATA_DIR/logs/sequencer.log` and `prover.log`. The node bundle carries it
(`turbo/`), and `pod_a.sh start` starts it last, on port 8090 (`PORT_BASE+90`); `pod_a.sh logs telemetry` shows its
log and `pod_a.sh stop` stops it. `TELEMETRY_HARDWARE="1× RTX 5090"` sets the prover hardware the page names. The
proof mode follows the verifier: `real` when the real verifier is deployed, else `fake`.

**Tunnels.** On pod A, one per service, each in its own tmux window:
```bash
curl -fsSL -o ~/cloudflared https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64
chmod +x ~/cloudflared
~/cloudflared tunnel --no-autoupdate --url http://127.0.0.1:8080 2>&1 | tee ~/tunnel-node.log
~/cloudflared tunnel --no-autoupdate --url http://127.0.0.1:8090 2>&1 | tee ~/tunnel-telemetry.log
grep -o 'https://[a-z0-9-]*\.trycloudflare\.com' ~/tunnel-node.log ~/tunnel-telemetry.log | sort -u
```

**The link.** `https://<deployment>/?node=<node tunnel URL>&telemetry=<telemetry tunnel URL>`. The hostnames change
every time `cloudflared` restarts; share the new link.

Checks:
```bash
curl -s "<telemetry URL>/poll?since=0" | head -c 100      # {"seq":…,"serverTime":…,"snapshot":…
curl -s -X POST -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"node_getNodeVersion","params":[]}' <node URL>
```

- Quick tunnels do not carry Server-Sent Events, so the page must use its default `transport=poll`; with
  `transport=sse` the live view stays empty.
- Each quick tunnel takes up to 200 requests in flight (more get `429`) and has no uptime guarantee.
- Tested from the dev host on 2026-11-25 with `server.mjs --mock` (no node): through the tunnels the page loaded
  cross-origin isolated and the live view updated; a held `/poll` returned as soon as a patch arrived. The node RPC
  through a tunnel is not tested yet.
