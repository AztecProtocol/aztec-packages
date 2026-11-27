# Aztec Turbo demo page: plan

## Context

This branch replaces the rollup circuits and AVM constraints with **aztec-rs**: the protocol written in Rust,
compiled to RISC-V and proven by ZisK on GPUs. One proof covers an epoch and one verifier call finalizes it on L1.
`POD_NETWORK_RUNBOOK.md` runs it as a small live network:

- **Pod A:** anvil as L1, the sequencer node (RPC on `PORT_BASE+80`, default 8080), and the prover node with its
  broker (`PORT_BASE+81`). Logs: `$DATA_DIR/logs/{sequencer,prover,anvil,deploy}.log`, appended to (`>>`) across
  restarts (`aztec-rs/scripts/pod/pod_lib.sh:140`).
- **Pod B:** the prover agent, which runs `epoch_prove.sh` per epoch (real ZisK GPU proofs, or `EPOCH_REAL_PROOFS=0`
  for fake proofs from the emulator).
- **Profile `fast`:** 12 s L1 and L2 slots, 1 s blocks, 6-slot (72 s) epochs, at most 1 tx per block and 5 per
  checkpoint (`aztec-rs/scripts/pod/profiles/fast.env`).

The goal is a polished page that shows this network off: what Turbo claims against v6, a wallet anyone can try,
and a live view of the chain and the prover. It is a company-internal demo for crypto people. It should look like
a design studio made it: alive, animated, Aztec-branded.

## Decisions (with the user, 2026-11-25)

- **A static site, deployable to Vercel.** Not a claude.ai artifact: an artifact's frame blocks every network
  connection to outside hosts. The page connects from the browser to two endpoints on pod A: the telemetry
  provider (new, SSE) and the sequencer's RPC (for the wallet). Nothing proxies anything.
- **Server-Sent Events** for the live stream: one snapshot on connect, then patches.
- **The telemetry provider reads only pod A's logs** (sequencer and prover node, not the agent). No new log lines
  are planned: everything below is already logged at info level.
- **Prover phases:** generating inputs → proving → proved → verified. "Proving" covers the broker queue, the GPU
  proof and pod B's own check. "Verified" is when the proof lands on L1. No prove/verify split, no labs patch.
- **The page is built against a mock first.** Work on the page must not wait for the log parser or for a network
  run (a run takes 10+ minutes). The mock implements the same protocol.
- **Balances belong to the wallet.** The stream knows nothing about wallets or balances. The wallet reads its
  balance through the sequencer RPC, like any wallet.
- **No restrictions on the endpoints** (no allowlists, no rate limits): internal demo.
- **Gas shown is the gas used.** The fake-proof run uses the mock verifier; the real demo must use the real
  verifier on L1 (milestone V). Never add estimated verifier gas to a measured number.
- **"Cost to finalize"** is the comparison: what it costs to get a checkpoint final. On v6 that is a whole 40 min
  epoch; on Turbo one proof. The demo's 72 s epochs stand in for checkpoint-level finality, which the user plans to
  build later, with 40 min epochs again.
- **Aztec branding** (see Visual direction), with the licensed brand fonts: this is an internal Aztec demo. The
  user reviews the look after seeing it.
- **Claims are bare numbers.** The page shows no working, tables or "how we got this". The working stays in this
  plan ("Where the numbers come from").
- **Pod A's endpoints come from the URL's query string**, because where pod A runs is not decided.
- **Connecting the real ZisK verifier to the L1 deploy is part of this plan** (milestone V).
- **New:** transactions are visible flowing through the chain, and the viewer's own (sent from the page's
  wallet) are highlighted.

## Headline claims

Keep every number in one module (`web/lib/claims.js`) with its source in a comment, so the user can change them.
The page shows the numbers and subtitles only.

1. **Checkpoint-level finality: 72 s, against about 40 min on v6** (32 slots × 72 s = 38.4 min).
   Subtitle: emulated as 72 s epochs in the live demo.
2. **Cheaper L1 gas to finalize: Turbo about 0.8M against about 2.6M gas on v6.** Turbo's number is an estimate
   (see "Turbo's gas to finalize"); the first real-proof run with the real verifier measures it.
3. **Cheaper proving at 1 TPS: 1× RTX 5090 at $1.39/h, against 25 32-CPU machines at $1.40/h each ($35/h).**
   Subtitle along the lines of "about 25× cheaper".
4. **The protocol is written in Rust.** Subtitle: no more rollup circuits, no more AVM constraints.
5. **Client-side speed unchanged.** Subtitle: or faster for some cases. The wallet section shows the measured
   client proving time of each of the viewer's transactions.

## Where the numbers come from (not on the page)

### v6's gas to finalize

Mainnet's canonical rollup (`0xE37A2663Cc9c119BA41572C40fAb0bbb23a5402f`, from the registry
`0x35b22e09Ee0390539439E24f06Da43D83f90e298` in `AztecProtocol/networks`' `network_config.json`; 32-slot epochs of
72 s, proof window 1 epoch). `L2ProofVerified` events in L1 blocks 26,489,593 to 26,491,507 (2026-11-25): several
provers submit each epoch. The first submission of each full 32-checkpoint epoch, the one that finalizes it, used
**2,327,249 to 2,765,598 gas, median about 2.6M**, over 10 epochs. Later submissions of an already proven epoch
use about 1.45M to 1.58M (one 10.3M outlier). A 3-checkpoint partial epoch used 1,617,460.

### Turbo's gas to finalize

An estimate, **about 814K**, from three measurements:

- 456,837 gas: an epoch proof submission on the pod network with fake proofs and the mock verifier (M5, epoch 11,
  one client-proven tx; the rehearsal's epochs 3 and 4 used 456,717 and 456,861; empty epochs 425,806 to 443,201).
- +276,860 gas: the execution of `ZiskEpochVerifier.verify` on a real proof (`L1_VERIFIERS_REPORT.md`, "Gas, on the
  sample"; `PilfflonkVerifier.verifyProof` alone is 266,942). The mock verifier's own call, a few hundred gas, is
  not subtracted.
- +80,592 gas of calldata: a fake proof is 6,752 zero bytes (`aztec-rs/scripts/epoch_prove.sh`, 27,008 gas at
  4 gas per byte), the real one is 6,752 mostly non-zero bytes (107,600 gas on the sample).

456,837 + 276,860 + 80,592 = 814,289 (783,258 for an empty epoch). EIP-7623's calldata floor does not bind: the
execution gas is far above it. About 3.2× less than v6's 2.6M.

### Turbo's proving cost

One RTX 5090 proved a 72-tx epoch in 52 to 54 s with ZisK's `serve` (`RUNPOD_DEPLOY.md`, section 1.2, session P),
inside the 72 s cadence. $1.39/h is RunPod's list price on 2026-11-22. One 72 s proof costs about $0.03.

### v6 proving at 1 TPS

Inputs: the user's per-circuit proving times on one 16-core machine (second screenshot set, 2026-11-25); every tx
is public; a 32-checkpoint epoch of 72 s slots (2304 s); 72 txs per checkpoint; 12 blocks of 6 txs per checkpoint;
2 provers per 32-CPU machine at $1.40/h. TX_MERGE_ROLLUP had no time in the screenshot: assumed equal to
BLOCK_MERGE_ROLLUP (7.35 s). The blocks-per-checkpoint choice barely matters: 1 block per checkpoint gives
3516.6 s instead of 3514.9 s.

Binary trees whose root takes two inputs: n leaves need n − 2 merges.

| Per checkpoint            | Count             | Seconds each | Prover-seconds |
| ------------------------- | ----------------- | ------------ | -------------- |
| PUBLIC_VM                 | 72                | 7.34         | 528.5          |
| PUBLIC_CHONK_VERIFIER     | 72                | 7.94         | 571.7          |
| PUBLIC_TX_BASE_ROLLUP     | 72                | 25.7         | 1850.4         |
| TX_MERGE_ROLLUP (assumed) | 12 × (6 − 2) = 48 | 7.35         | 352.8          |
| BLOCK_ROOT_ROLLUP         | 12                | 7.47         | 89.6           |
| BLOCK_MERGE_ROLLUP        | 12 − 2 = 10       | 7.35         | 73.5           |
| CHECKPOINT_ROOT_ROLLUP    | 1                 | 47.8         | 47.8           |
| INBOX_PARITY              | 1                 | 0.62         | 0.6            |
| **Checkpoint total**      |                   |              | **3514.9**     |

Per epoch: 32 × 3514.9 + 30 CHECKPOINT_MERGE_ROLLUP × 9.14 + 1 ROOT_ROLLUP × 46.9 = **112,799 prover-seconds**,
84% of it the per-tx proofs (VM, chonk verifier, base).

Idle provers: as the tree narrows, provers wait. `aztec-turbo/notes/v6_fleet.py` simulates the whole tree with its
dependencies on a fixed fleet (greedy scheduling, oldest epoch and deepest level first) and finds the smallest fleet
that meets every epoch's deadline (the end of the next epoch, less 60 s to submit) with a backlog that does not grow:

- **Checkpoints proven as they arrive**, as v6's prover node does ("starts proving them optimistically as they
  arrive", `yarn-project/prover-node/src/prover-node.ts` at `v6.0.0-rc.4`), each reaching the prover 24 s after its
  slot: **49 provers, 25 machines, $35/h, about $22 per epoch.** The narrow top of one checkpoint's tree overlaps
  the next checkpoint's base proofs, so almost no prover waits.
- Proving started only at the epoch's end: 55 provers (28 machines, 89% busy).

Not modelled, and each would add machines: per-job overheads (inputs, witness generation), re-execution, retries,
two provers sharing one machine's memory bandwidth.

Why not "1 machine per 2 txs": that is about 1,150 machines for 2,304 txs, so each 16-core prover would spend
about 38 minutes per tx. With these circuit times a tx costs about 49 prover-seconds, merges included.

## Architecture

```
Vercel (static)                      Pod A
  index.html + JS + CSS  --SSE-->    telemetry provider (Node, new; PORT_BASE+90 = 8090)
  wallet bundle (lazy)               tails sequencer.log and prover.log
         |
         +---JSON-RPC--------------> sequencer node RPC (8080; wildcard CORS by default)
```

- Both pod A endpoints must be HTTPS when the page is on Vercel: browsers block `http://` requests from an
  `https://` page, so a bare IP works only for a page served over plain HTTP (local runs). The provider sends
  `Access-Control-Allow-Origin: *`.
- The page reads pod A's endpoints from the query string, so a new pod needs no redeploy:
  - `?host=<host>`: `<page scheme>://<host>:8080` for the node and `:8090` for the provider;
  - `?runpod=<pod id>`: `https://<pod id>-8080.proxy.runpod.net` and `https://<pod id>-8090.proxy.runpod.net`;
  - `?node=<url>&telemetry=<url>`: full URLs, overriding the two above;
  - `?source=mock`: the in-browser mock network and mock wallet.

  With none of these, the defaults in `web/config.js` apply. The live view says which endpoint it tried when it
  shows the closed sign.

- `web/vercel.json` sets `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy:
require-corp`, so bb.wasm runs multithreaded (as `labs/playground/vite.config.ts:180` does). Under COEP,
  serve every font, image and script from `web/` itself; cross-origin `fetch` and `EventSource` work because both
  endpoints send CORS headers. If the CRS download breaks under `require-corp`, try `credentialless`, or serve the
  CRS files from `web/`.

## Layout

```
aztec-turbo/
  README.md         run locally, deploy to Vercel, run the provider on pod A
  PROTOCOL.md       the stream protocol (the contract between provider and page)
  web/              the static site, served as is (no build step); Vercel's root
    index.html, styles.css, app.js, config.js, vercel.json, fonts/, img/
    lib/state.js          the reducer: (state, patch) -> state; pure ESM, also used by the provider
    lib/claims.js         headline numbers and their sources
    lib/source-live.js    EventSource client: snapshot, patches, closed/retry logic
    lib/mock-network.js   simulated network emitting protocol messages; pure ESM, also used by the provider
    lib/wallet-mock.js    mock wallet; its txs go into the mock network's mempool
    lib/wallet-real.js    adapter: dynamic import of wallet/turbo-wallet.js, only on "Initialize wallet"
    wallet/               build output of aztec-turbo/wallet (generated)
  wallet/           vite library build against this tree, emitting web/wallet/
  telemetry/
    server.mjs      tail + parse + state + SSE; no npm dependencies
    parse.mjs       pure: log line -> event(s)
    test/           fixtures and a check script
  notes/            our working, not served: v6_fleet.py (the v6 fleet simulation)
```

The UI is vanilla ES modules with the Web Animations API, CSS and canvas or SVG; no framework, no build step.
Only the wallet needs a bundler.

## Module interfaces (for parallel work)

Several agents build the page at once, each in its own files. These contracts hold between them.

Files of the page, beyond `lib/` above:

- `web/index.html`: the shell, with `<section id="hero">`, `#try`, `#live`, `#how`, `#changes` in that order; links
  `styles/tokens.css` and one stylesheet per section (`styles/hero.css`, `try.css`, `live.css`, `how.css`,
  `changes.css`); loads `app.js` as a module.
- `web/styles/tokens.css`: brand tokens, `@font-face` (fonts in `web/fonts/`), the type scale and the shared components every section uses
  (buttons, chips, badges, cards, numerals, the dark band). `web/styles/README.md` lists the classes.
- `web/js/<section>.js` (`hero`, `try`, `live`, `how`, `changes`; a section may add files under `web/js/<section>/`):
  each exports `mount(el, ctx)`. `ctx = { config, source, createWallet, myTxs, claims }`.
- `web/app.js`: reads the query string (`source=mock`, `scenario=`, `host=`, `runpod=`, `node=`, `telemetry=`),
  builds `ctx` and mounts the sections. `web/config.js`: default endpoints.
- `scripts/serve.mjs`: serves `web/` with the COOP/COEP headers and the right MIME types (wasm), `--port`.
  `scripts/shoot.mjs <url> <out.png> [--width N] [--wait ms]`: a screenshot with labs' playwright
  (`labs/yarn-project/node_modules/playwright`, browsers in `/opt/ms-playwright`).

Source (`lib/source-live.js`: `createLiveSource({ url })`; `lib/source-mock.js`: `createMockSource({ network })`):

- `source.subscribe(listener)` returns an unsubscribe function. `listener(state, meta)` runs after every snapshot
  and patch and on every status change. `state` is the reducer's state, with `state.config`. `meta = { status:
'connecting' | 'open' | 'reconnecting' | 'closed', endpoint, serverOffsetMs, lastOps }`, where `lastOps` is the
  last patch's ops (or `null`), so a section can animate what changed.
- `source.close()`.

State (`lib/state.js`, pure ESM, also imported by the provider): `emptyState()`, `applySnapshot(state, snapshot)`,
`applyPatch(state, patch)`, and helpers from `config.timing`: `slotStartMs`, `currentSlot`, `epochOfSlot`,
`epochDeadlineMs`, plus `txStatus(state, hash)` (`pending`, `proposed`, `checkpointed`, `proven`).

Mock network (`lib/mock-network.js`, pure ESM, no DOM, also used by the provider's `--mock`):
`createMockNetwork({ mode: 'real' | 'fake', txRate, scenario, seed })`; `network.subscribe(cb)` delivers the same
messages as the stream (`snapshot`, `patch`, `tick`); `network.submitTx(hash)` puts a tx in its mempool;
`network.stop()`. Scenarios: `missed-deadline`, `prune`, `long-proof`, `burst`.

Wallet (`lib/wallet-mock.js` and the built `web/wallet/turbo-wallet.js` export the same factory;
`lib/wallet-real.js` loads the built one with a dynamic `import()`):

- `createTurboWallet({ nodeUrl, onProgress, network })` resolves to a wallet (`network` is the mock network, for
  the mock only). `onProgress({ step, detail })`, `step` one of `download`, `init`, `simulate`, `prove`, `send`,
  `mine`.
- `wallet.networkId`: the rollup address, which keys everything the page stores.
- `wallet.state()`: `{ account, token }`, addresses or `null`, restored from storage on creation.
- `wallet.createAccount()`, `wallet.deployToken()`, `wallet.mintPublic(amount)` each resolve to `{ txHash,
provingMs, totalMs }`. `amount` is a bigint of whole tokens. The token is "Turbo" (`TRB`, 18 decimals); the
  wallet scales amounts.
- `wallet.balance()`: the account's public balance in whole tokens (bigint), or `null` without a token.
  `wallet.blockNumber()`: the node's block number. The page polls it every 2 s and reads the balance when it
  changes.
- Errors are thrown as `Error`s with a message a person can act on.

My txs (`lib/mytxs.js`): `myTxs.add(networkId, hash, label)`, `myTxs.list(networkId)`, `myTxs.has(hash)`,
`myTxs.subscribe(cb)`; kept in `localStorage` (try/catch). The try section adds; the live view highlights.

Ports for local work, so agents don't collide: the page on 9100 to 9109, providers on 9190 to 9199.

## Stream protocol

Write it down as `PROTOCOL.md` first; the provider and the page both follow it.

- `GET /stream`, `text/event-stream`:
  - `event: snapshot`, data `{v: 1, seq, serverTime, config, state}`: the first event on every connection.
  - `event: patch`, data `{seq, serverTime, ops: [{kind, key, value}]}`, with `id: <seq>`. `value` is the whole
    entity, or `null` to drop it. Applying a patch twice changes nothing.
  - `event: tick`, data `{serverTime}`, every 15 s: keeps proxies from closing the connection and lets the page
    correct its clock offset.
  - A reconnect with `Last-Event-ID` gets the patches it missed, if the provider still holds them; otherwise a new
    snapshot.
- `GET /state`: the snapshot as JSON, for debugging.
- `config`: `network {profile, l1ChainId, rollup}`, `timing {genesisMs, slotSec, epochSlots, l1SlotSec,
proofSubmissionEpochs}`, `prover {mode: "real" | "fake", hardware: "1× RTX 5090", verifier: "zisk" | "mock"}`.
  The page derives the current slot, epoch and proof deadlines from `timing`, and animates the slot and epoch clocks
  between events.
- `state` holds these kinds, each keyed and capped (the provider drops the oldest):
  - `tips`: `{proposed, checkpointed, proven}`, each `{block, checkpoint, slot}`.
  - `tx` (500): `{hash, receivedAt, block | null}`. The page derives its status from the tips: pending, in a
    block, checkpointed, proven.
  - `block` (300): `{number, checkpoint, slot, txHashes, builtAt}`.
  - `checkpoint` (120): `{number, slot, firstBlock, lastBlock, txCount, l1: {txHash, l1Block, gasUsed, at} |
null}`.
  - `epoch` (20): `{number, firstCheckpoint, lastCheckpoint, txCount, status, phases: {inputs, proving,
submitting}: {start, end}, steps, inputBytes, l1: {txHash, l1Block, gasUsed, at} | null, error}`. `status` is
    one of `collecting`, `inputs`, `proving`, `proved`, `verified`, `failed`, `pruned`.
  - `l1` (60): `{kind: "propose" | "proof", txHash, l1Block, gasUsed, at, checkpoint | epoch}`.

## Telemetry provider

`node telemetry/server.mjs --data-dir <DATA_DIR> --port 8090 [--proof-mode real|fake] [--hardware "1× RTX 5090"]`,
plus two development modes:

- `--replay --speed N`: reads the logs with their original timing, to check the parser against recorded runs.
- `--mock`: serves `mock-network.js` over SSE, to check the live path (snapshot, reconnect, CORS) with no logs.

On start it reads both logs from the beginning to rebuild the state, then follows them (handle truncation by
`pod_a.sh reset`). Log lines look like `[18:52:11.004] INFO: <module> <message> {json}`: a local time with no date,
so stamp followed lines with the arrival time and infer dates for the history (watch midnight). Skip lines that do
not start with `[` (multi-line warnings).

Events and their lines (from `aztec-rs/runs/pod-rehearsal-20261124T185035Z/data/logs`):

| Event              | Log       | Line                                                                                                                                        |
| ------------------ | --------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| tx received        | sequencer | `node Received tx <hash> in <ms>ms {txHash}`                                                                                                |
| block proposed     | sequencer | `Built block N at checkpoint C for slot S with T txs {txHashes, ...}`                                                                       |
| genesis time       | sequencer | `Preparing checkpoint proposal … {slot, slotTs}`: genesis = slotTs − slot × slotSec                                                         |
| checkpoint on L1   | sequencer | `L1 transaction <hash> … mined {receipt}` then `Published checkpoint C at slot S {transactionHash, txCount, blockCount}`, joined by tx hash |
| proven tip         | prover    | `archiver:l1-sync Updated proven chain to checkpoint N`                                                                                     |
| epoch closed       | prover    | `Created EpochSession … {epochNumber, fromSlot, toSlot, checkpointCount}`                                                                   |
| generating inputs  | prover    | `Starting top-tree prove for epoch E` → `Built the input of epoch E: N bytes {durationMs}`                                                  |
| proving            | prover    | `New proving job id=…EPOCH_ZKVM_PROOF… epochNumber=E` → `Ran the epoch program for epoch E in N steps {steps, durationMs}`                  |
| proved, submitting | prover    | `Submitting epoch proof to L1 rollup contract`                                                                                              |
| verified           | prover    | `Published epoch proof to L1 rollup contract {gasUsed, transactionHash, epochNumber, …}`                                                    |
| session end        | prover    | `Session <uuid> exited with state <state>`                                                                                                  |

Failure cases (missed deadline, abort, prune, a failed session) appear in no recorded run. Take their exact
messages from the prover node's source (`labs/yarn-project/prover-node/src`: the session manager, the epoch
session, `handlePruneEvent`, `expireEpoch`) and write fixture lines for them by hand.

Map slots to epochs with `epochSlots` from the profile (`$DATA_DIR/profile` names it; the values are in
`aztec-rs/scripts/pod/profiles/<profile>.env`).

## Mock network and mock wallet

`mock-network.js` simulates the fast profile on the real clock and emits the same snapshot and patches:

- Txs arrive at random (rate adjustable), wait in the mempool, and fill blocks (1 per block, 5 per checkpoint).
- A checkpoint lands on L1 one L1 slot later, using 180K to 460K gas.
- When an epoch ends: inputs take 0.05 to 1.5 s; then proving. Real mode: about 25 s + 0.4 s per tx, up to 55 s.
  Fake mode: about 1.5 s + 1.3 s per tx. Steps: about 3.2M + 12.5M per tx (rehearsal: 3.2M empty, 78M for 6 txs).
  The proof lands one L1 slot after it is proved.
- Switches for the cases to design for: a missed deadline, a prune, a long proof, a burst of txs.

`wallet-mock.js` has the real wallet's interface. It waits plausible times (initialize 3 s; client proof about
4 s; a tx about 12 s end to end), returns fake hashes and puts them into the mock mempool, so the highlighting of
your own transactions can be built and seen without a network.

## Wallet

`aztec-turbo/wallet`: a vite library build of `@aztec-labs/aztec.js`, `@aztec-labs/wallets/embedded`
(`EmbeddedWallet`) and bb.js from this tree, emitting `web/wallet/turbo-wallet.js` and its assets. Use
`labs/playground` as the reference for dependencies, vite config and wallet setup (`src/components/navbar/components/WalletHub.tsx`,
`src/wallet/components/CreateAccountDialog.tsx`, `vite.config.ts`).

- Interface: `init(nodeUrl, onProgress)`, `createAccount()`, `deployToken()`, `mintPublic(amount)`,
  `balance()`, `blockNumber()`. Each tx call returns `{txHash, provingMs, totalMs}`.
- The steps follow the runbook's section 4: register the sponsored FPC, which pays every fee, then create a
  Schnorr account, deploy `Token` with the account as admin, and `mint_to_public` to the account.
- The balance: when the node's block number changes (polled through the RPC every 2 s), simulate
  `balance_of_public` again.
- The bundle must be built from the same commit as the node bundle on the pods, or the node rejects its proofs.
  Ship the contract artifacts it needs inside the bundle.
- Persistence: the PXE keeps its own IndexedDB store. Keep the account and token addresses and the hashes of
  "my" txs in `localStorage`, keyed by the rollup address from the node, so a network reset starts fresh. Wrap
  storage access in try/catch.
- Load it only on "Initialize wallet" (dynamic `import()`); the browser cache serves later visits. Check bb.wasm's
  size against Vercel's static file limits.

## Page

1. **Header: "Aztec Turbo ⚡"** and the five claims: big numbers and their subtitles, nothing more.
2. **Try it yourself:** four buttons in order: initialize wallet, create account, deploy token, mint publicly.
   Each shows progress, client proving time and its tx's journey (pending → block N → checkpointed on L1 →
   proven in epoch E), found by hash in the live state. The token balance updates by itself.
3. **Live view:**
   - The chain: blocks drop in as proposed, fill in when their checkpoint lands on L1, and light up together when
     their epoch is verified. Counters for proposed, checkpointed and proven (block and epoch) roll when they
     change. A slot clock and an epoch progress bar tick between events.
   - Txs flowing: pending txs drift in and join the block that includes them. Your txs get their own colour and a
     "you" label everywhere they appear.
   - The prover, in the spirit of ethproofs: one row per epoch, last 20 kept. Each row shows its checkpoints and
     txs, a phase bar on a time axis (generating inputs, proving, proved, verified) with the L1 deadline marked,
     each phase's duration, the steps, and the proof's L1 gas. A failed, late or pruned epoch stays in the list
     with its outcome.
   - L1: a feed of proposals and proofs as they land, with L1 block and gas used. Show a "fake proofs · mock
     verifier" badge when `config.prover` says so.
   - **Closed:** if the provider can't be reached, show "Sorry, we are closed! You are either too early or too
     late for the live demo." Retry every 20 s by recreating the `EventSource` (don't rely on its own retry). If an
     open connection drops, dim the data and show that it is reconnecting before switching to the closed sign.
4. **But how?** An animated SVG diagram: the wallet proves on the client (Chonk); the sequencer runs txs (AVM in
   Rust); the prover node builds the epoch's input; the epoch program is aztec-rs compiled to RISC-V (Chonk
   verifier, AVM, blobs, state trees) and runs on ZisK on a GPU; one proof goes to the L1 verifier. A tx travels
   through it. The text is a draft for the user to correct.
5. **What had to change?** A placeholder list; the user supplies the content.

## Visual direction

Aztec's current brand, read from aztec.network's CSS on 2026-11-25 (`labs/playground`'s black and chartreuse is an
older identity; don't use it). Tokens as the site names them:

| Token                       | Value                                                            | Use on the site                                                                   |
| --------------------------- | ---------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `--paper-2`                 | `#f8f1e7`                                                        | page background                                                                   |
| `--paper`                   | `#fff9f2`                                                        | lighter paper; text on dark bands                                                 |
| `--surface`                 | `#fffcf8`                                                        | cards                                                                             |
| `--ink`                     | `#141900`                                                        | text (an olive near-black)                                                        |
| `--ink-soft`                | `#4d4d3e`                                                        | secondary text                                                                    |
| `--black`                   | `#121410`                                                        | dark bands (`.lp-dark`, `.is-ink`), with paper text and `#fff9f280` for soft text |
| `--green`                   | `#c8fa00`                                                        | brand lime: fills, highlights                                                     |
| `--green-light`             | `#e3ff9b`                                                        | gradients, soft fills                                                             |
| `--accent`                  | `#506400`                                                        | lime that reads as text on paper; hover `#283200`                                 |
| `--periwinkle`              | `#a5a7fe`                                                        | second colour                                                                     |
| `--sky`                     | `#5babff`                                                        | third colour                                                                      |
| `--stone`, `--stone-strong` | `#c2c4b6`, `#818167`                                             | rules, muted UI                                                                   |
| `--line`, `--line-strong`   | `#14190017`, `#14190033`                                         | hairlines                                                                         |
| surfaces                    | coral `#ffefe9`, plum `#f1f1ff`, sky `#edf4ff`, accent `#f3f6e4` | tinted panels                                                                     |

- Gradients: `linear-gradient(150deg, green 0%, green-light 26%, paper 54%, sky 100%)`; variants end in
  periwinkle or paper.
- Radii 7 px and 14 px; hairline borders.
- Fonts: **ABC Arizona Serif Light** for headlines (its italic is the headline accent), **ABC Oracle Medium** for
  everything else (body, labels, buttons), **ABC Oracle Triple Medium** as a display label face; system monospace
  for code. Fetch them from
  `https://aztec.network/fonts/` (`ArizonaSerif-Light.woff2`, `ArizonaSerif-LightItalic.woff2`,
  `Oracle-Medium.woff2`, `OracleTriple-Medium.woff2`) into `web/fonts/` with a small script (`web/fetch-fonts.sh`).
  Keep the site's fallbacks in each stack (Georgia for the serif, the system sans).
- Logo: `aztec.network/logo_new.png` and the site's `icon.svg`.

Structure: the page is light paper like the site. The live view, and maybe the wallet, sit in a dark `--black` band
(the site uses such bands too), which suits a live dashboard. Lime marks progress and proofs. Periwinkle marks
"your" txs.

Motion is the point: tips roll, blocks drop and fill, proofs sweep, a phase bar grows in real time. Respect
`prefers-reduced-motion`. Use tabular numerals. The page must work at phone width.

## Milestones (now)

1. **Protocol, state, mocks.** `PROTOCOL.md`, `lib/state.js`, `lib/mock-network.js`, `lib/wallet-mock.js`. A
   small node script checks the reducer against a short sequence of patches.
2. **The page, against the mock** (`?source=mock`), every section. Serve `web/` locally with the COOP/COEP
   headers and send the user screenshots at desktop and phone width for review. This is where the design
   iterates.
3. **Telemetry provider.** `parse.mjs`, `server.mjs`, `--replay` and `--mock`. Check: replay the rehearsal logs
   in `aztec-rs/runs/pod-rehearsal-*/data/logs` and compare the resulting state with the facts in
   `POD_NETWORK_REPORT.md` (epoch steps, gas, proven tips); parse the hand-written failure fixtures; point the
   page at `--mock` and at `--replay` and see it render, reconnect and show the closed sign when the provider stops.
4. **Wallet bundle.** Build it; check that the page loads it on "Initialize wallet" and reports an unreachable
   node clearly. The real transactions are checked in milestone 5.
5. **Integration, once, on the dev host.** Fake proofs and the mock verifier, following the runbook with its own
   `PORT_BASE` and `DATA_DIR`, every pod command under `systemd-run --user --scope -p CPUQuota=3200% -p
MemoryMax=50G`. Run the provider on that `DATA_DIR`; open the page locally with `?telemetry=` and `?node=`
   pointing at localhost; click through the four buttons; watch your txs go to verified. Stop and reset
   everything after. Write `AZTEC_TURBO_REPORT.md`: what worked, timings, gas, screenshots, problems.

**V. The real ZisK verifier on L1** (independent of milestones 1 to 5; needed for the real-proof demo).

Today the pod network deploys the mock verifier (`aztec-rs/scripts/pod/pod_a.sh:40`), and the deploy cannot
deploy a real one: `DeployRollupLib._deployVerifier` (`l1-contracts/script/deploy/DeployRollupLib.sol:77`) reverts
with "no real epoch verifier is available" when `REAL_VERIFIER` is true (the default of
`RollupConfiguration.useRealVerifier`). The pieces exist but nothing deploys them (`L1_VERIFIERS_REPORT.md`):

- `l1-contracts/src/vendor/zisk/blake3/PilfflonkVerifier.sol`, ZisK's verifier for its release;
- `l1-contracts/src/core/verifiers/ZiskEpochVerifier.sol`: `constructor(pilfflonkVerifier, programVK,
rootCVadcopFinal)`; it takes the 6,752-byte proof (211 words, what `epoch_prove.sh` returns) and the epoch output's
  digest as the one public input, which is what proof submission passes (`L1_REPORT.md`);
- `programVK` is the ROM Merkle root of the epoch program's ELF and changes with every ELF change; it is in the
  zisk-runpod bundle's `elf/chonk-epoch-default.vk.json`. `rootCVadcopFinal` is fixed by ZisK's release
  (`0xedf3a1f8…63cb2d`, `l1-contracts/test/fixtures/epoch_program_keys.json`).

To do:

1. `_deployVerifier`: with `REAL_VERIFIER` true, deploy `PilfflonkVerifier` and `ZiskEpochVerifier` with the two
   keys, read from the environment (for example `ZISK_PROGRAM_VK`, and `ZISK_ROOT_C_VADCOP_FINAL` defaulting to the
   release's value). Refuse to deploy when the program key is missing; never fall back to the mock. Keep
   `REAL_VERIFIER=false` deploying the mock.
2. The node's `aztec deploy-l1-contracts` path: pass the variables through, if it does not already (check how it
   calls the forge deploy).
3. `pod_a.sh`: deploy the real verifier when the run uses real proofs, taking the program key from the zisk-runpod
   bundle's VK file (an option or variable naming the file; pod A needs only the file, not ZisK). Fake-proof runs
   keep the mock: a fake proof is all zeros. Record the choice like the profile, so a restart cannot switch it, and
   show it in `pod_a.sh status`. Update `POD_NETWORK_RUNBOOK.md` (it says L1 runs the mock verifier).
4. Tests: a forge test of the deploy with `REAL_VERIFIER` true (the rollup's verifier is a `ZiskEpochVerifier` with
   the given keys) and with the key missing (reverts). If a real epoch proof of the current ELF and its digest are
   at hand, a test that the deployed verifier accepts it; otherwise say so, and the first real-proof pod run is the
   end-to-end check.

Rules: run only the checks listed here. Start no pod network before milestone 5. Ask before committing.

## The live demo run (vast.ai, 2026-11-26)

The page at `https://aztec-turbo.vercel.app/` ran against the real-proof network, pods A and B on one vast.ai
instance: 1× RTX 5090, a 30.7-CPU quota, 1 TB memory limit, image as in `RUNPOD_DEPLOY.md` section 1.1. Everything
followed `POD_NETWORK_RUNBOOK.md`; the bundles were the node bundle at `549c5542c4` and the older zisk-runpod bundle
(`9a842494`), which holds the same ELF (sha256 `4f78fca7…`, program VK `0xe4dc53fc…`), so L1 accepted its proofs.
Logs and proofs are in `aztec-rs/runpod-logs/2026-11-26-5090-vast-pod-network/`.

What worked:

- `setup` of ZisK took about 4 min; `serve` was ready in 103 s. `PROFILE=fast`, real verifier.
- 189 epoch proofs (epochs 0 to 188) were verified by the real verifier on L1. Proof time was 7.4 to 7.6 s for the
  empty epochs and 18.5 to 20.5 s for epochs with 53 to 71 M steps, under a third of the 72 s epoch.
- The container's CPU was not a limit: the average over a 100 s window was 2.5 CPUs, the peak 25.1 of 30.7, with 4
  throttled periods in 100 s, all at the start of the proof burst.
- Two Cloudflare quick tunnels (node RPC on 8080, telemetry on 8090) served the page. Through the node tunnel,
  `node_getNodeVersion` returned and the CORS preflight for the Vercel origin answered `*`; the telemetry `/poll`
  answered. The node RPC through a tunnel, untested before, works.

Differences from the runbook on a single pod:

- No tunnel between the pods: the agent reads the broker directly, `BROKER_URL=http://127.0.0.1:8081`. Without it
  the agent defaults to 18081 and finds no broker. Nothing listens on 8081 on vast (RunPod's nginx does).
- vast ships `cloudflared` (`/opt/instance-tools/bin/cloudflared`) and runs its own portal tunnels for 1111, 6006
  and 8384; the demo's two tunnels are separate. 8080, 8090 and 8081 were free.
- The epoch proofs are not kept on the pod: `epoch_prove.sh` deletes its work dir and the agent passes the bytes to
  the broker. They can be read from L1: each is the 6,752-byte `bytes proof` argument of a `submitEpochRootProof`
  transaction (find the length word `0x1a60` in the calldata; the transaction hashes are in `prover.log`).

The run stalled at 14:58:55, 3 h 46 min after it started (block 1142, checkpoint 1124, proven to the same tip), and the
page's live view went quiet. The tunnels, telemetry, prover node, agent and `serve` were all up. Cause: anvil's
`--block-time 12` does not hold the 12 s slot grid.

- The sequencer can start a checkpoint only after the L1 block of the current slot is in (`getSyncedL2SlotNumber`),
  and no later than the build start deadline, 6.5 s before the target slot starts (`prepareCheckpointProposal`).
- Block timestamps drift late against the grid: 12.000 s apart over blocks 200 to 600, 12.0075 s over 600 to 1000,
  12.015 s over 1000 to 1200 (the interval grows with the chain). The sequencer started each proposal later in the
  slot: 11.75 s before the target slot's start at the first, 10.9 s for the first hours, 8.9 s at 14:07, 6.76 s at the
  last, 14:58:31. The next was under 6.5 s, so every slot since is abandoned at the deadline.
- The node logs this only at `debug` ("Past start deadline for slot N, abandoning block building", "Cannot propose
  block at next L2 slot N due to pending sync from L1"); the pod's `info` logs show nothing after the last
  checkpoint. `LOG_LEVEL='verbose;debug:sequencer'` shows it.
- Restarting pod A (done three times, `--keep-l1`) does not help: anvil's block phase is what drifted.

Open (the demo ended here; not fixed):

1. `pod_a.sh l1 start`: mine on the slot grid instead of `--block-time`. Start anvil with `--no-mining` and run a loop
   that sleeps to each slot boundary plus a small offset (computed from the wall clock, so it cannot drift) and calls
   `evm_mine`. Transactions then wait for the next slot's block, as on L1. `settle_l1_clock` and `sync_l1_clock` need
   a check against it.
2. Restarting anvil re-phases it at random (about a 46% chance of a usable phase, then another stall within about
   2 h); a reset resets the clock and stalls again after about 3.5 h. Neither is a fix.
3. `pod_b.sh status` and `pod_a.sh status` could say when the L2 tip has not moved for several slots while L1 has.
4. A run's length before the stall is about (the first lead, 10.9 s, minus 6.5 s) over the drift, so a longer demo
   needs item 1.

## Later (not now)

- Deploy to Vercel and expose pod A's endpoints over HTTPS (where pod A runs is not decided). On RunPod, exposing
  HTTP ports 8080 and 8090 gives `https://<pod id>-<port>.proxy.runpod.net`; SSE through that proxy is untested,
  and the 15 s tick is there for its idle timeout.
- The real-proof demo with the real verifier; Turbo's measured gas to finalize goes into `claims.js`.
- The "What had to change?" content.
