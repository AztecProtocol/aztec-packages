
## B: wallet bundle

Files (all new): `aztec-turbo/wallet/{package.json, vite.config.js, README.md, scripts/link.mjs, src/{index,core,errors,storage}.js, test/{serve.mjs,smoke.html,smoke.mjs}}`. Output (generated, gitignored by `aztec-turbo/.gitignore`): `aztec-turbo/web/wallet/` with `turbo-wallet.js` (an 80-byte entry exporting `createTurboWallet`), `chunks/` (74 files) and `assets/` (bb.js wasm single + threaded, acvm, noirc, sqlite wasm, 3 workers).

How to build: `cd aztec-turbo/wallet && npm run build` (= `node scripts/link.mjs` then labs' own `vite build`). `link.mjs` symlinks `../../labs/yarn-project/<pkg>` (accounts, aztec.js, constants, foundation, noir-contracts.js, wallets) and labs' vite into `wallet/node_modules` (what `yarn install` of the `link:` deps would do), so nothing is installed and labs is untouched. Needs labs' `dest/` built (it is). Build takes ~12 s.

Design:
- `createTurboWallet` first POSTs `aztec_getNodeInfo` once (8 s timeout, no retry) so an offline node fails in milliseconds with `Cannot reach the node at <url>...`; then emits `download` and dynamically imports `chunks/core-*.js` (the PXE, bb.js, Token + SponsoredFPC artifacts), so the 30+ MB only loads for a live node.
- core: `EmbeddedWallet.create(nodeUrl, { pxeConfig: { proverEnabled: true } })` (browser entry, OPFS sqlite stores per chain+rollup). networkId = node info `l1ContractAddresses.rollupAddress`. The sponsored FPC is registered at init (instance from `SPONSORED_FPC_SALT`, checked against `node.getContract`, readable error if the node lacks it); all txs use `SponsoredFeePaymentMethod`.
- createAccount: Schnorr via `createAndStoreAccount`, deployed with `from: NO_FROM`, skipClassPublication and skipInstancePublication (as the playground and CLI default). deployToken: `TokenContract.deploy(wallet, account, 'Turbo', 'TRB', 18)`. mintPublic: `mint_to_public(account, amount * 10^18)`. balance: simulate `balance_of_public`, divided by 10^18 (bigint, or null without a token). blockNumber: `node.getBlockNumber()` as a number. `state()` returns hex strings or null. Tx calls are serialized.
- provingMs: aztec.js has no public "prove without sending" API on the wallet interface (`Wallet.sendTx` simulates, proves, sends, waits in one call; `pxe.proveTx` is protected). So the wallet subclasses `EmbeddedWallet`, wraps its PXE's `proveTx` (times the proof: private execution plus client proof) and its node's `sendTx` (steps `send` then `mine`); `simulate` is emitted at the start of `sendTx`. Steps: download, init, simulate, prove, send, mine. `mine` ends when the tx is in a proposed block (the embedded wallet's default wait status), not checkpointed.
- Persistence: `localStorage["aztec-turbo:wallet:<rollup>"]` = account secret/salt/signing key/address + token address (try/catch). On creation the account is re-registered through `createAndStoreAccount` and the token instance is fetched from the node and registered; stale entries are dropped with an `init` progress note.

Checks:
1. Build OK. `web/wallet/` = 94,324,818 bytes (90 MiB) in 83 files, 33.9 MB gzipped (gzip -6 per file). Five largest: `assets/barretenberg-threads-*.wasm` 19.24 MB (4.25 MB gz), `assets/barretenberg-*.wasm` 19.23 MB (4.25 MB gz), `chunks/core-*.js` 8.76 MB (3.84 MB gz), `assets/acvm_js_bg-*.wasm` 3.64 MB (0.90 MB gz), `chunks/private_kernel_reset_tail_to_public-*.js` 2.01 MB (1.28 MB gz). No file is above 20 MB. Vite's `build.lib` mode inlined all wasm as base64 (a 67 MB core chunk), so the config uses plain rollup `input` with `preserveEntrySignatures: 'strict'` instead.
2. Smoke (`node wallet/test/smoke.mjs`, port 9105, headless chromium, labs' playwright): `crossOriginIsolated` = true; the entry imports; `createTurboWallet({ nodeUrl: 'http://127.0.0.1:9' })` rejected after 19-34 ms with "Cannot reach the node at http://127.0.0.1:9. It may be offline, or it does not allow requests from this page (CORS)." (chromium blocks port 9 as unsafe, so this is the browser's refusal, not a refused connection; same code path). The heavy `core` chunk also evaluates without errors in the browser. CRS under COEP: a ranged `fetch` of `https://crs.aztec-cdn.foundation/g1.dat` (what bb.js does) returns 206 with `require-corp` active (the host sends `access-control-allow-origin: *` and allows the `range` preflight), so no `credentialless` and no local CRS copy is needed. Port 9105 is free again, no process left.

Not verified (needs a running network, for whoever tests it):
- Any real tx: SponsoredFPC registration against a real node, account deploy, token deploy, mint, balance, the `provingMs` measurement and the step order, restoring state after a reload, and that bb.js really runs threaded (only `crossOriginIsolated` was checked) and its proof time in a browser.
- `balance()` freshness right after `mine` (the wallet waits for a proposed block; the PXE syncs before each simulate, but whether the public state read sees that block is untested).
- Whether the node accepts the browser's proofs: the bundle must come from the same labs build as the pods; the sponsored FPC address is computed from this build's artifact.
- Deployment size: 94 MB across 83 files, largest 19 MB, so a per-file limit is fine; the total depends on the host's deployment limit (Vercel's static output counts uncompressed size).
- The wallet code runs `new Worker(...)`, OPFS and sqlite wasm, which need a secure context: `http://127.0.0.1` and `https` work, a bare-IP `http://` page does not (`localhost`/127.0.0.1 only).

## A2: page shell and design system

Files (all under `aztec-turbo/`): `web/index.html`, `web/app.js`, `web/config.js`, `web/vercel.json`, `web/fetch-fonts.sh`, `web/styleguide.html`, `web/styles/{tokens.css,README.md}`, empty `web/styles/{hero,try,live,how,changes}.css`, `web/lib/{claims.js,wallet-real.js}`, placeholder `web/js/{hero,try,live,how,changes}.js`, `scripts/{serve.mjs,shoot.mjs}`, `README.md`, `.gitignore` (only `web/wallet/`, `shots/`, `node_modules/`, per the lead's change: fonts and `web/img/` are not ignored). Downloaded by `fetch-fonts.sh`: the four woff2 files in `web/fonts/`, `web/img/icon.svg`, `web/img/logo.png`.

Checks (server on 9100, stopped afterwards): `fetch-fonts.sh` ran and downloaded all six files. Screenshots of `styleguide.html` and `index.html?source=mock` at 1440 and 390, full page: 0 console errors, 0 failed requests, no horizontal overflow at 390 (the first styleguide run overflowed by 18 px from its own nav; fixed). Two rounds of screenshot-and-fix. A1's libs were all present before the index check. Shots: `aztec-turbo/shots/styleguide-1440.png`, `styleguide-390.png`, `index-1440.png`, `index-390.png`.

Design decisions (all documented in `web/styles/README.md`):
- Big numerals: Arizona Serif Light with proportional lining figures (its tabular set is too wide at 100 px); `.stat--tabular` / `.num-serif` for digits that change in place. Labels, chips and anything that ticks: Oracle Triple Medium, which is near-monospaced (measured), so it needs no tabular trick. Body and UI: Oracle Medium (single weight; `font-synthesis: none`).
- Status colours are `--st-<status>`, `-soft`, `-ink`, set on any element with `data-status="..."` or `.chip--...`. Ladder: pending (dashed stone), proposed (sky), checkpointed (pale lime), proven/verified (solid lime), proving (amber, pulsing), failed (coral), pruned (hatched, struck through), yours (periwinkle). Amber and coral are not on aztec.network; they are additions.
- `.band--ink` / `.on-ink` re-scope role tokens (`--fg`, `--hair`, `--panel-bg`, `--st-*`), so components need no ink-specific classes.
- Reduced motion: durations become 1 ms, CSS animations stop, and `--motion-scale` is 0 for JS animations to read.

Contract notes for the section agents:
- `mount(el, ctx)` receives the `<section>` itself (already a `.band`; `#live` is `.band--ink`); each module renders its own `.container` inside.
- `ctx.config = { mode: 'mock'|'live', nodeUrl, telemetryUrl, scenario, proofs: 'real'|'fake', txRate, seed }`. `ctx.claims` is an array of `{ id, label, number, unit, comparison: { number, unit, label } | null, subtitle, placeholder }`; the gas claim has `placeholder: true`.
- app.js imports the mock/live modules dynamically and mounts the five sections independently; a throwing section shows a `.section-error` and logs.

Deviations and open issues:
- Extra query parameters beyond the plan: `proofs=fake`, `rate=`, `seed=` (mock only), passed to `createMockNetwork`.
- `wallet-real.js` error message points to "Wallet bundle" in `aztec-turbo/README.md`, which currently says "see `wallet/`"; the wallet agent should add the build command there (I did not know it).
- `README.md` has the two placeholder lines "Telemetry provider: see `telemetry/`." and "Wallet bundle: see `wallet/`." for other agents to fill.
- No hash-truncation JS helper (it would need a file outside my list); the markup (`.hash__head` + `.hash__tail`, last 6 characters in the tail) is in the styles README.
- Digit-rolling counters have no shared CSS or JS; each section implements its own.
- The tabular-figure check for Arizona and Oracle was done by measuring text widths in chromium (1111 vs 0000 equal with `tnum`).

## V: real ZisK verifier on L1

Status: done, not committed. The first real-proof pod run is the end-to-end check of the program key (see open issues).

Files:
- `l1-contracts/script/deploy/DeployRollupLib.sol`: `deployVerifier` (was the private `_deployVerifier`, now internal). With a real verifier it deploys `PilfflonkVerifier` and `ZiskEpochVerifier(pilfflonk, programVK, rootC)`; a zero key reverts. It never falls back to the mock. `REAL_VERIFIER=false` deploys `MockVerifier` as before.
- `l1-contracts/script/deploy/RollupConfiguration.sol`: new `getZiskProgramVK()` (env `ZISK_PROGRAM_VK`, reverts "RollupConfiguration: ZISK_PROGRAM_VK is unset" when missing or zero) and `getZiskRootCVadcopFinal()` (env `ZISK_ROOT_C_VADCOP_FINAL`, default the public constant `ZISK_RELEASE_ROOT_C_VADCOP_FINAL` = `0xedf3a1f8...63cb2d`). `useRealVerifier` and the two getters are `virtual`, so tests can inject values without the shared process environment. Both were added to `IRollupConfiguration`.
- `l1-contracts/test/script/DeployAztecL1Contracts.t.sol`: new tests, with harnesses (`FixedVerifierConfiguration`, `DeploymentConfigurationWithRollup`, `DeployAztecL1ContractsWithConfig`). They drive the full `DeployAztecL1Contracts._deploy` with an injected config.
- `l1-contracts/test/script/DeployRollupForUpgrade.t.sol`: `setUp` sets `REAL_VERIFIER=false` (one line).
- `aztec-rs/scripts/pod/pod_lib.sh`: `load_verifier`, `record_verifier`, `verifier_summary`. `aztec-rs/scripts/pod/pod_a.sh`: uses them in `l1 start` and `deploy`, passes `--real-verifier`, adds `recorded_verifier_summary` to `status`, header docs.
- `POD_NETWORK_RUNBOOK.md`: the "L1 still runs the mock verifier" line fixed; a "Real verifier" bullet in step 3 (pod A) and a note under fake proofs.

Env reaches forge, so there is no labs/TS change: `runProcess` in `labs/yarn-project/ethereum/src/deploy_aztec_l1_contracts.ts:111` spawns forge with `{ ...getEnv(), ...env }` and `getEnv()` is `process.env`. The TS sets only `REAL_VERIFIER` explicitly (from `--real-verifier`), so `ZISK_PROGRAM_VK` and `ZISK_ROOT_C_VADCOP_FINAL` exported by pod_a.sh pass through. The `l1-artifacts` copy includes `src/` and `script/` whole.

Use: `REAL_VERIFIER=1 ZISK_PROGRAM_VK_FILE=<bundle>/elf/chonk-epoch-default.vk.json pod_a.sh start` (the VK file must be copied to pod A). Default stays the mock. Both keys are taken from the VK file. The file already holds them in the contract's convention (`aztec-zisk vkey` writes them with `verkey_to_solidity`, the same function as `epoch_program_keys.json`: four 64-bit words, big-endian), so the script validates `^0x[0-9a-f]{64}$` and does no conversion. The bundle's `rootCVadcopFinal` equals the contract default and the `epoch_program_keys.json` value. Choice recorded in `$DATA_DIR/verifier` (`mock` or `real <programVK> <rootC>`), written at the first `l1 start` or `deploy`. A different mode or key is refused with a "run pod_a.sh reset" message (a DATA_DIR from before this change with `l1-contracts.json` counts as mock). `ZISK_PROGRAM_VK_FILE` without `REAL_VERIFIER=1` is refused. `pod_a.sh status` prints "L1 verifier: ..." and, for the real one on a deployed network with anvil up, checks the key the contract holds via `cast call PROGRAM_VK()`. The `status` on-chain probe is untested (no anvil started); `load_verifier` was exercised with 9 cases in a scratch DATA_DIR (default, no file, record, recorded without env, switch to mock refused, other key refused, malformed file, file with mock, legacy dir).

Checks:
- Red: before the change `forge test --match-path test/script/DeployAztecL1Contracts.t.sol` failed `test_SmokeTest` with "no real epoch verifier is available" (`REAL_VERIFIER` defaults to true, so this was already failing on the branch; `test_DeployThenUpgrade` likewise). Fixed by setting `REAL_VERIFIER=false` in both `setUp`s.
- Green: `forge build` ok. `test/script/Deploy*.t.sol`: 28 pass (DeployAztecL1Contracts 9, DeployRollupForUpgrade 1, DeployConfigValidation 18). New tests: real deploy gives a `ZiskEpochVerifier` with the given keys and a pilfflonk contract with code; mock deploy gives code with the `MockVerifier` codehash; zero program key and zero aggregation key revert with their messages; the env getters (missing reverts, set returns it, default root, override, zero reverts); the default root equals `epoch_program_keys.json`'s; the deployed verifier accepts the `zisk_epoch_pilfflonk.json` proof and rejects another digest. `test/verifiers/{ziskEpochVerifier,ziskEpochProof,epochProgramKeys}.t.sol`: 27 pass. `forge fmt --check` clean on the four Solidity files, `bash -n` ok on pod_a.sh and pod_lib.sh.
- The env test is the only one that sets `ZISK_*`, and everything else injects its config, so concurrent tests do not race on the process environment.

Open issues:
- **No real proof of the current ELF exists on this host.** The bundle's program key is `0xe4dc53fc...02ff0` (`target/zisk-runpod-t4`, epoch-32), but the only real proof, `l1-contracts/test/fixtures/zisk_epoch_pilfflonk.json`, is of an older ELF (program key `0xb1a77f34...a6be`). The accept test therefore uses the fixture's own keys: it checks that the deployed verifier works, not that the current ELF's key is right. No ROM root for the current ELF is printed anywhere else to compare against (the VK file is the only source, per `EPOCH_PROVE_REPORT.md:110`). The first real-proof pod run is the end-to-end check, and a mismatch shows as the proof rejected on L1.
- Any ELF rebuild changes the key: redeploy pod A (`reset`) with the new bundle's VK file.
- `PilfflonkVerifier` is 22,039 bytes of runtime code, under the 24,576 limit, and deploys in the forge test; gas on anvil (`--gas-limit 60000000`) is not a concern, but a real `deploy-l1-contracts` run was not made.

## A1: protocol, state, mocks

Files (all under `aztec-turbo/`): `PROTOCOL.md`; `web/lib/state.js`, `mock-network.js`, `source-live.js`, `source-mock.js`, `wallet-mock.js`, `mytxs.js`; `web/lib/test/check-state.mjs`.

Checks: `node aztec-turbo/web/lib/test/check-state.mjs` passes (about 8 s wall, exits cleanly). It covers: the reducer on a hand-written sequence (snapshot, add/drop ops, one epoch through every status, a tx pending to proven, idempotent patches, caps, stale seq, timing helpers); the mock network in real mode (4 epochs at timeScale 400) and fake mode, with every message mirrored through the reducer and compared to `network.getState()` at the end, consecutive seqs, tips ordering and monotonicity, epoch status order, a submitted tx reaching `proven`; the four scenarios (7 epochs each), each showing its effect (missed-deadline: failed epoch plus rollback and recovery; prune: pruned epoch; long-proof: a proof of at least 50 s that still beats the deadline; burst: pending peak 39 vs 4); `createMockSource`; `createLiveSource` against a fake EventSource and fake timers (connecting, open, reconnecting at 29 s, closed at 30 s, retry every 20 s, first-connection failure, no EventSource); the mock wallet end to end (account, token, two mints, restore from storage) and `myTxs` (memory, storage, storage that throws).

Interfaces, as in the plan, with these choices the page and the provider need to know:
- State shape: `{config, seq, serverTime, tips, tx, block, checkpoint, epoch, l1}`, maps keyed by string (tx by hash, block/checkpoint/epoch by number, l1 by txHash). `applyPatch` returns the same object for a stale patch (`patch.seq <= state.seq`), else a new top-level object in which untouched kinds keep their reference. The reducer trims to the caps itself; the mock network additionally emits explicit `null` drop ops (the provider should too).
- Timing helpers take the timing as the first argument: `slotStartMs(timing, slot)`, `currentSlot(timing, nowMs)`, `epochOfSlot(timing, slot)`, `epochDeadlineMs(timing, epoch)` (end of epoch `n + proofSubmissionEpochs`). `timing` may also be a config or a state. Extras: `slotEndMs`, `currentEpoch`, `epochFirstSlot`, `epochStartMs`, `epochEndMs`, `list(state, kind)` (oldest first), `recent(state, kind, n)` (newest first), `txStatus` (null for an unknown hash), `CAPS`, `KINDS`, `EPOCH_STATUSES`.
- `network.subscribe(cb)` calls `cb({event, data})` with `event` in `snapshot | patch | tick` and `data` the SSE payload; the snapshot is delivered synchronously inside `subscribe`, before it returns. Also `network.getState()`, `setTxRate(r)`, `setScenario(name|null)`, `now()` (simulated clock), `config`. Options beyond the plan: `timeScale`, `scenarioEvery` (default 3: the first epoch after creation, then every third), `historyEpochs` (10), `startEpoch` (140, so numbers look mature), `now`. A `scenario` applies only to the live part, never to the 10-epoch history. `txRate` is tx per second (default 0.15). Mock timings in fake mode follow the plan (1.5 s + 1.3 s per tx, so about 12 to 26 s at the default rate).
- Sources: `subscribe` calls the listener once immediately with the current state and meta, then after every snapshot, patch and status change (not on ticks). Both sources add `getState()` and `getMeta()`. `meta.endpoint` is the base URL (the stream is `<endpoint>/stream`), `'mock'` for the mock. `source-live.js` also exports `createFeed`, shared with `source-mock.js`.
- Wallet (mock): `createTurboWallet({nodeUrl, onProgress, network, timeScale})`; `balance()` and `blockNumber()` are async (return promises) so the page should `await` them, as with the real wallet. `networkId` is the mock rollup address (exported as `MOCK_ROLLUP` from `mock-network.js`). `createAccount` resolves after the tx is included in the mock chain (about 6 to 12 s). Errors are plain `Error`s (no account yet, token already deployed, amount not a positive bigint).
- `mytxs.js` exports the singleton `myTxs` plus `createMyTxs({storage})` and `getLocalStorage()`. `list` is newest first; `subscribe(cb)` calls `cb()` with no arguments. Storage is read only if running in a browser or if `globalThis.localStorage` was defined as an own value (Node 26's own accessor prints a warning on every read, so it is skipped).

Deviations and open issues:
- The prune model: a missed deadline marks the epoch `failed` and prunes the whole unproven chain (later epochs become `pruned`, the current epoch resets to `collecting` with no checkpoints, txs return to `pending`, checkpoint numbers are reused); the `prune` scenario does the same with the epoch marked `pruned`. This is my reading of the chain's behaviour; the provider's failure mapping (from the prover node's source) may need to adjust PROTOCOL.md's descriptions of `failed` and `pruned`.
- Epoch entities are created when their first slot starts (mock); the doc lets a log-reading provider create them at the first checkpoint. The page should use `config.timing` for the running epoch.
- PROTOCOL.md leaves `Last-Event-ID` replay buffer size and exact SSE framing details (`retry:` field) to the provider.
- Proving gas in the mock is 430K to 520K (real mode) or 150K to 210K (fake mode): invented numbers, never to be shown as measured.

## E1a: hero and changes

Files (all under `aztec-turbo/web/`): `js/hero.js`, `styles/hero.css`, `js/changes.js`, `styles/changes.css`. No shared files touched.

Hero:
- "Aztec *Turbo*" in the display serif with a lime bolt on an ink rounded tile (inline SVG, no emoji), a one-line lede, then the five claims from `ctx.claims` on a 12-column grid: finality as the xl numeral (cols 1-7), proving cost offset down on the right, then gas, Rust and 1x in a second row. Single column below 900 px. Each claim has a hairline on top instead of a card.
- The comparison is a pair of bars (Turbo against v6) scaled from the claim's own numbers (`toBase` parses `≈ 2.6M`, `$1.39`, `min`), so they follow edits to `claims.js`. Turbo's bar is not clamped (72 s against 40 min is 3%, $1.39 against $35 is 4%). Claims without a `comparison` get no bar.
- The placeholder gas claim shows "measured soon" in dimmed italic serif, a `pending` chip, and an empty dashed Turbo track against the v6 bar. No number is shown for Turbo.
- Load sequence: eyebrow, "Aztec", "Turbo" and the bolt, lede, then the claims in a 110 ms stagger with numbers counting up (72, $1.39; values at or below 1 and non-numeric ones do not count) and bars sweeping. It runs only if `--motion-scale` is not 0. JS adds `.hero--prep` after rendering, so nothing is hidden without JS or under reduced motion. The final number is also in an `.sr-only` span.

Changes: a plain `CHANGES` array at the top of `changes.js` (`{ title, text, placeholder }`, 6 entries of "To be written" plus one line). Each placeholder entry has a dashed top rule, a faint italic title and a `placeholder` chip. Remove `placeholder: true` to make an entry real. No numbering. Two columns from 760 px, indented to align with the section-head body from 880 px. The intro line is the `INTRO` constant.

Checks (served with `serve.mjs --port 9101`, stopped afterwards):
- Screenshots: `aztec-turbo/shots/e1a-1440.png`, `aztec-turbo/shots/e1a-390.png` (full page, `?source=mock`). Looked at both. The 1440 shot was retaken after the final alignment tweak to `changes.css` and I did not look at it again.
- 0 console errors in shoot.mjs and in a separate playwright run. `scrollWidth == innerWidth` at 390 and 1440 (no horizontal overflow).
- 2 screenshot rounds were used.

Open issues:
- The lede and the eyebrow ("A live network, proven on a GPU") are my own wording; the user may want to change them. The "Changes" title is "What had to change." with a draft-outline intro line.
- The changes section sits under a tint band that is `--tint-accent`; the dashed placeholder rules are faint on it.
- The `pkill -f` self-matched my shell once; no stray processes remain.

## V follow-up: real proofs of the current ELF

- Layout confirmed from `EpochZkvmProofResult.toBuffer` (`labs/yarn-project/stdlib/src/proofs/epoch_zkvm_job.ts`): 32-byte digest, steps as 8 bytes big-endian, then the proof. The two `.result.bin` files (6,792 bytes each) from session Q's prover broker decode to digests `0x7f25625a...36ed` (epoch 20, 3,167,685 steps) and `0x79ad1003...762f` (epoch 21, 3,170,172 steps), 6,752-byte proofs.
- Fixture: `l1-contracts/test/fixtures/zisk_epoch_proofs_current_elf.json` (27.8 KB: both proofs, digests, steps, the bundle's `programVK` `0xe4dc53fc...02ff0` and the release's `rootCVadcopFinal`). `foundry.toml` got one `fs_permissions` read line for it (outside my file list, needed).
- Tests: new `l1-contracts/test/verifiers/ziskEpochProofsCurrentElf.t.sol` (`ZiskEpochVerifier` with the bundle's key accepts both proofs, rejects a flipped first or last digest byte, rejects the other epoch's digest), and `test_DeployedVerifierAcceptsTheEpochProofsOfTheCurrentElf` in `test/script/DeployAztecL1Contracts.t.sol` (full deploy with the real verifier and that key; accepts both, rejects a flipped digest). Run: those two files, 13 tests pass.
- This closes the open issue of the first report: the bundle's program key `0xe4dc53fc...` is the right one for these proofs, so the `ZISK_PROGRAM_VK_FILE` path is checked against real proofs of the current ELF (still on the deploy contract, not through anvil).

## E1b: But how?

Files: `aztec-turbo/web/js/how.js`, `aztec-turbo/web/styles/how.css` (no extra modules, no shared-file changes needed).

- The copy (eyebrow, headline, lede, six stage captions, the four epoch-program parts, footnote) is the `COPY` object at the top of `how.js`.
- Inline SVG built by JS, two layouts from one generator: horizontal at >= 1100 px (wallet, sequencer, prover node, a dashed ZisK frame holding the epoch program with its four parts, "One small proof", L1), vertical below that. Switches on a `matchMedia` change.
- A lime tx mark loops through the stages (about 16.6 s per loop). The current stage turns lime, passed stages get a soft lime tint, the four parts light in turn inside the epoch program, arrows darken as they are passed. The six captions sit in an HTML list below the diagram (beside it at 760 to 1099 px, stacked on phones) and light with their stage.
- `prefers-reduced-motion` (read from `--motion-scale` and the media query): no tx mark, no loop, every stage and caption lit.
- The loop pauses when the section is off screen or the tab is hidden. All SVG shapes have explicit fills via token classes.

Checks:
- `shoot.mjs ... --width 1440` and `--width 390`, full page, `?source=mock`: 0 console errors, no horizontal overflow reported at either width.
- Screenshots: `aztec-turbo/shots/e1b-1440.png`, `aztec-turbo/shots/e1b-390.png` (full page). The diagram was also viewed through scratch element screenshots (session scratchpad, not in the repo) at 1440 mid-animation, 1440 reduced motion, 900 and 390: all rendered as intended.

Open issues:
- Copy is a draft, as briefed. Claims come from the brief only; the footnote line "Gone: the rollup circuits and the AVM constraints..." is mine, so check it.
- The wide diagram has empty space above and below the small nodes because the ZisK frame is tall.
- The 390 px page repeats each stage as a caption below the diagram (six stacked items); intended, but long.

## E3: try it yourself

Files: `aztec-turbo/web/js/try.js` (mount, step sequence, balance polling), `web/js/try/{dom,step,journey,balance}.js`, `web/styles/try.css`, `aztec-turbo/scripts/try-clickthrough.mjs`.

Behaviour: four steps (initialize, account, token, mint) as a rail of numbered markers with chips (Waiting, Ready, Running, Done, Failed); only the current step is a card. Running steps show per-stage segments (simulate, prove, send, mine; download, start prover for init), the wallet's detail text and an elapsed timer; they hide on success. A finished tx shows "Proved in X s on this device", the total, the truncated hash with a Copy button, and the journey (pending, in block N, checkpointed on L1 (checkpoint), proven in epoch E) read from `ctx.source` via `txStatus`, the block entity and `epochOfSlot(state.config.timing, block.slot)`. If the source is not `open` the journey says it cannot follow the tx right now and that the wallet still works. After initialize the steps restore from `wallet.state()`. Each hash goes to `ctx.myTxs.add(wallet.networkId, hash, 'account'|'token'|'mint')`. Balance panel: `blockNumber()` polled every 2 s (skipped while the tab is hidden), `balance()` read when the block changes and after a deploy or mint; the number rolls and a "+N" tag shows. Mint amount input defaults to 1000, repeatable, validated as a whole number above zero. The node (or "Mock network") is shown above the steps and the rollup in the init result. Errors show on the failed step with a "Try again" button. Reduced motion: `--motion-scale` is honoured for the roll and the delta tag; CSS animations stop via tokens.css.

Checks (server `node aztec-turbo/scripts/serve.mjs --port 9104`, then `node aztec-turbo/scripts/try-clickthrough.mjs`; the server is stopped):
- Mock click-through at 1440 and 390: all four steps done, balance 1,000, a bad amount rejected, a second mint to 1,250, hashes in myTxs, journeys reach block/checkpoint stages, no horizontal overflow, no console errors from the section. "all checks passed".
- Live failure (`?node=http://localhost:9&telemetry=http://localhost:9`): "Cannot reach the node at http://localhost:9. It may be offline, or it does not allow requests from this page (CORS)." with Try again. The only console errors there are Chromium's ERR_UNSAFE_PORT for port 9 (live source and wallet probe), not from the section and not counted as failures. Use a non-blocked closed port (e.g. 8099) for a clean console.
- Not tested: the real wallet sending a real tx (no node was started).

Screenshots in `aztec-turbo/shots/`: `e3-1440-0-start`, `e3-1440-1-init`, `e3-1440-1b-running`, `e3-1440-2-account`, `e3-1440-3-token`, `e3-1440-4-mint`, `e3-1440-5-second-mint`, `e3-390-0-start`, `e3-390-1-init`, `e3-390-2-account`, `e3-390-3-token`, `e3-390-4-mint`, `e3-live-error-1440`, `e3-live-error-390` (all `.png`). The sticky top bar overlaps the top of the element screenshots; that is an artifact of element capture.

Shared-file changes needed: none. The balance panel is sticky at `top: calc(24px + 72px)` to clear the top bar; adjust in try.css if the bar height changes.

Open issues: "proven" follows `tips.proven` (as `txStatus` does), not the epoch's `verified` status. In live mode the wallet's `onProgress` detail strings are shown as given (no byte-level download bar). The section lede says "land on the network below", which assumes `#live` follows.

## E2: live view

Files (all new or replaced, nothing shared touched):
- `aztec-turbo/web/js/live.js`: `mount(el, ctx)`. Subscribes to `ctx.source` and `ctx.myTxs`, coalesces updates into one rAF flush, runs a 100 ms tick loop for clocks and running phases, switches between the connecting, live and closed views, shows the "fake proofs · mock verifier" / "real proofs · <verifier> verifier" badge, the hardware and profile, and the reconnecting notice (data dimmed). Returns `{destroy}`. An optional `ctx.now()` replaces the clock (used by the harness for a sped-up mock).
- `aztec-turbo/web/js/live/{dom,chain,prover,l1}.js`: helpers (rolling numbers, WAAPI wrapper honouring `--motion-scale`, formatters); the chain (four rolling counters, slot clock, epoch bar, mempool pills, ribbon of checkpoint groups holding block cards); the prover (one keyed row per epoch, 20 kept, the running epoch synthesised from `config.timing` so the top row fills up); the L1 feed (14 newest).
- `aztec-turbo/web/js/live/harness.html`: dev page mounting only the live section on a mock network. Query: `timeScale`, `scenario`, `every`, `rate`, `seed`, `mine=0`, `status=reconnecting|closed|connecting`.
- `aztec-turbo/web/styles/live.css`.

Behaviour: all DOM is keyed (checkpoint groups, blocks, tx pills, epoch rows, L1 rows); each flush reconciles and only new or changed nodes animate. New blocks and groups grow in and drop; the checkpoint fill and proven colour are CSS transitions on the block; when blocks turn proven they flash in a staggered wave and the epoch row sweeps lime; a pending tx pill flies into the block that includes it. Animations are skipped on snapshots, in hidden tabs, after more than 5 batched patches, and under reduced motion. `meta.lastOps` tells snapshots (null) from patch batches. The viewer's txs (`ctx.myTxs.has`) get periwinkle plus a "you" tag in the mempool and in blocks and are re-checked when `myTxs` changes. Epoch rows: phase bar on a per-row time axis (collecting hatched, generating inputs, proving, proved, a lime diamond where it landed on L1, an amber L1 deadline marker, axis stretches past the deadline for late proofs), per-phase durations with live timers, steps, L1 gas, "late" badge and the error note for failed or pruned rows (hatched coral for failed, dimmed for pruned).

Checks (served on 9103, server stopped):
- `index.html?source=mock` at 1440 and 390 (wait 15 s): 0 console errors; at 390 `scrollWidth` equals the viewport (throwaway playwright script in the scratchpad that also looks for any element in `#live` past the right edge outside the ribbon: none), also on the harness with `scenario=prune`.
- Closed sign: `index.html?telemetry=http://localhost:9` shows the sign and "Tried http://localhost:9. Trying again every 20 seconds." The 2 console errors are Chromium's own `ERR_UNSAFE_PORT` for the request to port 9 (a blocked port), not from the section.
- Failed, pruned and late rows checked in the harness with `scenario=missed-deadline&every=2&timeScale=6`; reconnecting with `status=reconnecting`.
- Screenshots in `aztec-turbo/shots/`: `e2-mock-1440.png`, `e2-mock-390.png`, `e2-closed-1440.png`, `e2-harness-a.png` (first pass, before fixes), `e2-harness-scenario-1440.png`, `e2-harness-390.png`, `e2-harness-390-top.png`, `e2-harness-reconnecting-1440.png`. Three rounds of screenshot and fix used.

Shared-file changes needed: none. I define `.live [hidden]{display:none !important}` in live.css because `.badge` and `.chip` set `display` and override the `hidden` attribute; tokens.css could carry a global `[hidden]{display:none !important}` instead.

Open issues:
- At `timeScale` > 1 the mock piles up pending txs (the pool shows 6 pills and "+n more waiting"); at normal speed it stays short.
- On phones the 20 prover rows make the section long (about 230 px per row); not capped.
- Block cards list at most 3 txs ("+n more"); the ribbon shows the 30 newest blocks; the mempool shows 6 pills.
- The tx flight animation uses viewport coordinates, so scrolling during its 0.7 s misaligns the ghost slightly.
- Failed epochs carry no failure time, so the open phase is drawn to the L1 deadline.

## D: telemetry provider

Files (all under `aztec-turbo/telemetry/`): `server.mjs` (CLI and HTTP), `parse.mjs` (line to event), `engine.mjs` (events to state ops, prune, caps with explicit drops), `hub.mjs` (served state, ring of 5000 patches, SSE clients, 15 s tick), `logs.mjs` (history reader, follower with truncation, date inference), `meta.mjs` (config from genesis/rollup/chain id), `profile.mjs` (profile env, verifier, `l1-contracts.json`), `pipeline.mjs` (live follower, replay, instant replay for the checks), `README.md`, `test/check.mjs`, `test/fixtures/{missed-deadline,prune,failed,midnight}/data/` (hand-written logs). Also replaced the "Telemetry provider" paragraph in `aztec-turbo/README.md`.

How to run:
```
node aztec-turbo/telemetry/server.mjs --data-dir <DATA_DIR> [--port 8090] [--proof-mode real|fake] [--hardware "1× RTX 5090"]
node aztec-turbo/telemetry/server.mjs --data-dir <DATA_DIR> --replay [--speed 20]   # 0 = instant
node aztec-turbo/telemetry/server.mjs --mock [--proof-mode fake] [--scenario prune]
node aztec-turbo/telemetry/test/check.mjs
```
Default port is `PORT_BASE+90`. Defaults without flags: proof mode `real` when `$DATA_DIR/verifier` says real, else `fake`; hardware `1× RTX 5090` (real) or `emulator` (fake). Extras: `--profiles-dir`, `--poll-ms`, `--host`, `/health`.

Checks and results:
1. `node aztec-turbo/telemetry/test/check.mjs`: 47 checks pass. Parser on 22 lines (every event type, plus hand-written failure lines for `hit deadline`, `expired before publishing`, `exited with state timed-out|failed`, `Error in EpochSession`, both archiver `Removed N checkpoints after checkpoint P due to …` variants, `Chain pruned to block N`, `Pruned proposed blocks after block N abandoned by their proposer`); continuation lines and DEBUG lines are skipped.
2. Instant replay of all 7 recorded runs that have logs (171119Z, 174241Z, 180901Z, 182241Z, 182737Z, 184703Z, 185035Z; 170724Z has no sequencer log). Every patch applies with the reducer and gives the engine's state. 185035Z: proof gas 425806, 456705, 443189, steps 1,379,589, 53,664,855, 3,198,228, input bytes 2736, 18963416, 4592, proven tip checkpoint 14, genesis 18:51:11. 182737Z: steps and input bytes of epochs 0..7 as in the report table, genesis within 2 s of 18:28:13. All runs: verified epochs, gas, steps, input bytes, proven tip, proposed tip, tx and l1 counts equal facts re-read from the raw logs with separate regexes. The four fixtures (missed deadline: epoch failed + prune to checkpoint 2 with explicit drops; prune: epoch pruned, checkpoint numbers reused, tx back to pending then re-included; failed session: chain untouched; midnight: dates carry in both logs) pass.
3. Servers: `--replay --speed 20` on 9190 and `--mock` on 9191 with curl: snapshot, then patches with `id:`, a tick at 15 s, `/state` 200, `Access-Control-Allow-Origin: *`, OPTIONS 204, reconnect with `Last-Event-ID` gives only the missed patches (no snapshot), a stale id gives a snapshot. Also ran live mode once on a scratch copy of a fixture (port 9192): appended lines appear as a patch, a partial line waits for its newline, truncation rebuilds and clients wait for a new snapshot. All servers stopped.

Behaviour to know (none changes PROTOCOL.md's wire format):
- Patch ids start at the provider's start time in Unix seconds (not 0), so a `Last-Event-ID` from an earlier run never falls in the ring; the snapshot's `seq` is the same counter. The protocol says only "grows by 1 per patch"; the page needs nothing different.
- Before genesis is known (first "Preparing checkpoint proposal", about 35 s after pod start), `/state` answers 503 and `/stream` holds the connection with a comment line, then sends the snapshot. The page should show "connecting" for that time.
- `--replay --speed N` shrinks `config.timing.slotSec` and `l1SlotSec` by N (so 0.6 at 20) to keep the page's clocks in step with the sped-up events; the page must tolerate fractional seconds in replay.
- Epoch `proved` is set by `Submitting epoch proof to L1 rollup contract`; `verified` and the proven tip move in one patch on `Published epoch proof`; `Updated proven chain` moves the tip itself only when no proof in `proved` covers it.
- `l1Block` and `gasUsed` of a propose or proof come from the matching `L1 transaction … mined` receipt line (joined by tx hash); they are `null` if that line is missing. Proof `gasUsed` is the logged value.
- The log's slot length and epoch length win over the profile's when they differ (older recorded runs used other timing).
- A missed deadline gives epoch `failed` (deadline sentence) and the prune that follows rolls the chain back to the proven tip, so later epochs in flight become `pruned` and the collecting epoch resets; this follows A1's model.
- The tx map is capped at 500, so a tx evicted by the cap never reappears even if a later line mentions it (it is re-created as a new pending entity if the block line names it).

Protocol changes needed: none.

Open issues: failure lines are modelled on the node source, not on a recorded failure, so the first real failure run is the real test (the `Error in EpochSession` line's own message is not parsed, only the exit state, and the epoch's `error` text is generic). The page's `?source=replay` is not wired; use `?telemetry=http://localhost:9190` against `--replay`.

## P: polish

Files: `aztec-turbo/web/` (styles, `js/`, `lib/mock-network.js`), `aztec-turbo/scripts/shoot.mjs`. Nothing outside `web/` and `scripts/shoot.mjs` touched.

Changes:
- **Tokens and layout:** `--topbar-h` (56 px) in `tokens.css`; the top bar, `.band` `scroll-margin-top` and try's sticky balance (it hardcoded 72 + 24 px) use it. A global `[hidden]{display:none !important}` replaces the local overrides in `live.css` and `try.css` (removed). Margins between a section header and its body were stacked differently in each section (try 24, how 48, changes 48, live 24 + status row); all now rely on the header's own `margin-bottom`, so the rhythm is the same.
- **Shared helpers in `web/js/shared/dom.js`** (replaces `js/live/dom.js` and most of `js/try/dom.js`): `h` (superset of both old versions), `esc` (was in hero, changes, how), `reducedMotion` (was in try, live, how, hero), `animate`, `tween` (the eased count shared by the hero count-up and the try balance roll), `fmtInt` (handles bigint), `fmtCompact`, `fmtDur` (try passes `{ precise: true }` to keep one decimal under a minute, so "Proved in 9.8 s" is unchanged; minutes now read "2m 04s" in both), `fmtClock`, `fmtAgo`, `hashEl` (also used by the try copy button), and `sectionHead()` which builds the section header for try, live, how and changes. `live/roller.js` keeps the rolling number; `try/dom.js` keeps `shorten` and the copy button.
- **Phones (<= 640 px):** new `js/live/limit.js`: the prover list shows the latest 6 of 20 epochs and the L1 feed the latest 8 of 14, each with a "Show all N" / "Show only the latest N" button (`aria-expanded`). Desktop shows everything, no button. Tested with playwright at 390 and 1200 (6/8 collapsed, 11/14 expanded, button hidden wide, state kept across resizes).
- **Mock realism:** proof L1 gas is 420K to 460K when `config.prover.verifier` is `mock` and 700K to 800K otherwise (comment says the second is an estimate until a real-verifier run measures it). `check-state.mjs` passes. The live view's hint copy and the closed sign are unchanged.
- **Copy and terms:** counter "Epochs proven" is now "Epoch verified" (it shows the latest verified epoch number), legend "checkpoint on L1" is "checkpointed"; shorter lede for how, its footnote no longer repeats the lede, try lede split into two sentences, hero lede uses a colon. Claims text (`lib/claims.js`) untouched; the how `COPY` and changes `CHANGES`/`INTRO` stay as plain data at the top of their files.
- **Accessibility:** `--fg-faint` darkened from `#818167` to `#6f6f58` on paper (3.6:1 to 4.8:1 on the page background) and raised on the ink band from 33% to 54% paper (about 2.9:1 to 5.4:1); `--fg-soft` on ink from 50% to 66% (5.0:1 to 8.2:1). The block ribbon (focusable, scrollable) has `role="region"` and an inset focus ring so the mask does not clip it. Live regions exist only on the connection notice, the closed sign, the connecting message and try's balance (changes only). All controls were already `<button>`s; the global `:focus-visible` ring applies everywhere.
- `scripts/shoot.mjs`: new `--reduced-motion` flag (also made the positional-argument parsing robust to boolean flags).
- `web/styles/README.md`: notes on `--topbar-h`, the global `[hidden]` rule, `sectionHead()` and `hashEl()`.

Leak measurement (`js/live/harness.html?timeScale=20`, headless chromium, 1440 px, 3 min = about 60 simulated minutes and 50 epochs, forced GC before each sample, `performance.memory.usedJSHeapSize`):

| t | DOM nodes | JS heap MB |
|---|---|---|
| 0 s | 945 | 1.32 |
| 30 s | 1300 | 2.15 |
| 60 s | 1357 | 1.99 |
| 90 s | 1350 | 2.10 |
| 120 s | 1350 | 2.20 |
| 150 s | 1402 | 2.07 |
| 180 s | 1355 | 2.59 |

Both level off after the first minute (the ramp is the prover list filling to 20 rows). Rows stay at 20, blocks at 30, mempool pills at 6, L1 rows at 14, rolling-number spans at about 15, no page errors. Code review found one unbounded array: `live.js` accumulated patch ops between animation frames, which grows without limit in a hidden tab (no rAF); it now caps at 400 ops and falls back to a full re-render. `myTxs` is capped at 200 per network in `mytxs.js`; the mock network trims its own maps. Not measured: a hidden tab for hours, and the live (non-mock) source over a long connection.

Checks: `node aztec-turbo/web/lib/test/check-state.mjs` passes; `node aztec-turbo/scripts/try-clickthrough.mjs --base http://localhost:9106` all checks passed (it rewrote `shots/e3-*.png`); `shoot.mjs` of `index.html?source=mock` at 1440, 390 and 1440 with reduced motion: 0 console errors, no horizontal overflow; closed state at 1440 and 390: only Chromium's `ERR_UNSAFE_PORT` for port 9 (2 errors each). Server on 9106 stopped. Screenshot rounds: 2 (the shell/rhythm and the phone limit), section views also looked at through scratch crops.

Screenshots in `aztec-turbo/shots/`: `p-mock-1440.png`, `p-mock-390.png`, `p-mock-1440-reduced.png`, `p-closed-1440.png`, `p-closed-390.png`.

Open issues:
- At 390 px the "But how?" section shows each stage in the diagram and again as a caption (six stacked items); I left it.
- Disabled try steps use the faint text colour on purpose (they are inactive), so they stay below 4.5:1.
- `.band--ink` soft text was raised, so the live view reads slightly brighter than in the earlier shots.
- The hero has no section number (01) while the others are 02 to 05; kept, as the hero is the title block.

## M5: integration (fake proofs)

What ran (2026-11-25, dev host, every pod command under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`): `node_bundle_prepare.sh` (22 s, nothing to rebuild), pod B then pod A as in the runbook with `PROFILE=fast PORT_BASE=29000 EPOCH_REAL_PROOFS=0 BROKER_URL=http://127.0.0.1:29081`, the default mock verifier, own DATA_DIRs under `aztec-turbo/.m5/` (deleted). `zisk-runpod.tar.gz` (built from 9a842494cd) was reused: `git diff 9a842494cd..HEAD -- aztec-rs/` touches only `scripts/pod/{pod_a,pod_b,pod_lib}.sh` and `profiles/fast.env`, so the epoch program and its input builder are unchanged. Its `epoch_prove.sh` was extracted and used. Pod A `start`: anvil up at 1 s, L1 deploy 48 s, sequencer up 58 s, prover node and broker 69 s. Pod B agent up in 6 s (started first; its 21 ERROR lines are the broker-refused retries before pod A was up, 10:57:49 to 10:58:58, nothing else). Pod A prover and sequencer logs: 0 ERROR lines. Telemetry provider on pod A's DATA_DIR (`--proof-mode fake`): `/state` and `/stream` gave the snapshot (config: fast, 12 s slots, 6-slot epochs, mock verifier, fake proofs). Page at `http://localhost:9107/index.html?node=http://localhost:29080&telemetry=http://localhost:29090` in headless chromium (fresh context) driven by the new `aztec-turbo/scripts/m5-clickthrough.mjs`; one rehearsal run (which found the two wallet bugs below) and then the final run on the finished page: "all checks passed".

Numbers (final run, 1440x900, `crossOriginIsolated` = true, live connection open at load):

| Step | Wall | provingMs shown ("Proved in ... on this device") | totalMs shown |
|---|---|---|---|
| Initialize wallet | 4.3 s | | |
| Create account | 19.8 s | 10.8 s | 18.3 s |
| Deploy token | 22.7 s | 7.2 s | 22.2 s |
| Mint 1000 | 9.7 s | 5.3 s | 9.6 s |

Rehearsal run (page before the polish finished): account 16.7 / 28.9 s, token 10.7 / 23.1 s, mint 6.7 / 11.1 s (proving / total). Balance showed 1,000 after the mint. The browser proofs were accepted by the node, so the bundle and the network are the same build.
- Epochs: all three txs (account block 66, token block 68, mint block 69; slots 66 to 69) landed in epoch 11. The live view and `/state` showed it go collecting, generating inputs, proving, proved, verified. Epoch 11: inputs 2.0 s, proving 12.8 s (pod B's emulator run: `Proved the epoch` durationMs 8,507), proved to submitted 9.5 s, 24 s total from inputs to verified, checkpoints 63-68, 3 txs, 65,471,423 steps, input 19,246,992 bytes, L1 gas 456,837 (L1 block 77). Prover log lines for epoch 11: `Ran the epoch program for epoch 11 in 65471423 steps`, `Published epoch proof ... gasUsed 456837`, input `19246992 bytes`: identical to the page. Same check for the rehearsal's epochs 3 (53,416,806 steps, 456,717 gas) and 4 (61,322,912 steps, 456,861 gas). Empty epochs show 1.4M to 3.2M steps and 425,806 to 443,201 gas; an epoch with a client-proven tx costs 53M to 65M steps and about 13 k more gas.
- Reload (same browser context): the page does not auto-start the wallet; step 1 shows Ready, clicking Initialize took 11.2 s (7.5 s in the rehearsal), then account and token are restored ("Restored from this browser"), steps 1 to 3 done, balance 1,000, mint ready.
- Provider stop (SIGTERM): the live view went `reconnecting` after 0.3 s and `closed` (the "Sorry, we are closed!" sign) after 30.3 s. Restart: back to `open` 17.9 s after the restart (rehearsal: closed 30.1 s, recovered 18.2 s).
- Live view: three of my txs highlighted (the `YOU` tag and the "yours" colour) in the chain strip; the epoch row for epoch 11 reads "checkpoints 63-68 · 3 txs".

Screenshots in `aztec-turbo/shots/` (all `m5-*.png`): `0-try-start`, `1-init`, `2-account-running`, `2-account`, `3-token-running`, `3-token`, `4-mint` (the try section after each step), `5a-live-after-mint`, `5-live-67s-collecting`, `5-live-88s-collecting`, `5-live-109s-collecting`, `5-live-130s-proved`, `5b-live-verified` (full live view with real data: epoch 11 verified, steps 65.5M, gas 456,837), `5c-live-chain-yours` (chain strip with the YOU block), `5d-prover-rows`, `6a-after-reload`, `6b-restored`, `7a-reconnecting`, `7b-closed`, `7c-recovered`. Raw measurements were in `.m5/final.json` (deleted with the directory; the numbers above are copied from it).

Fixed (both in `aztec-turbo/wallet`, bundle rebuilt with `npm run build`; nothing in labs rebuilt):
1. `src/core.js`: `registerSponsoredFpc` threw "The sponsored FPC is not deployed" because it asked `node.getContract` for the FPC; the FPC is only funded in genesis and its instance is never published (`aztec_getContract` returns null), so initialize failed on every real node. The check is removed; the instance is registered locally, as the CLI does.
2. `src/core.js`: restoring the saved token used `AztecAddress.fromString`, which does not exist (`q.fromString is not a function`); the token was dropped on reload and the balance showed 0. Now `AztecAddress.fromStringUnsafe` (the address is the wallet's own saved value). Checked: after the fix the token is restored and the balance reads 1,000.
3. `vite.config.js`: the build did not emit `sqlite3-opfs-async-proxy.js`, so the wallet's sqlite stores failed to load their OPFS worker (404, console errors) and fell back to memory. A small rollup plugin now copies it from labs' `@sqlite.org/sqlite-wasm` into `web/wallet/assets/`; the stores now run as "SQLite-OPFS". Bundle size grows by that one file.
New file: `aztec-turbo/scripts/m5-clickthrough.mjs` (the whole run: four steps, following the txs to verified via `/state`, reload, provider stop and restart).

Page bugs for the lead (web/ not touched): (a) the chain strip shows about seven checkpoints and fades out at the right edge; at 12 s slots my account and token blocks (#66, #68) were already scrolled out of view when the mint's block was the only visible YOU tag, so with several txs the highlighting is partly invisible without scrolling. (b) The Try section does not start the wallet on reload (the user has to press Initialize again, 7 to 11 s, though the account and token then restore); acceptable, but a visit that already has a saved wallet could init by itself. (c) The first rehearsal showed the same section text after init for an unreachable FPC as a generic "Could not start the wallet against ..."; fixed at the source (wallet), nothing to do on the page. (d) The `5-live-*-collecting` shots show no epoch with the "yours" state until the checkpoint lands; fine.

Open issues: the tx entity in `/state` carries only `hash`, `receivedAt` and `block` (no status), so a pending/in-block distinction comes from `block` alone; harmless. `balance()` freshness right after mining worked (1,000 appeared right after the mint). Chromium blocks nothing else; the ERR_CONNECTION_REFUSED console lines during the provider stop are the page's EventSource reconnects. Not covered: real proofs and the real verifier (milestone V), a non-localhost origin (OPFS and workers need a secure context), the run on a phone width.

Teardown: provider and static server killed, `pod_b.sh stop`, `pod_a.sh stop`, `pod_a.sh reset --yes`, `aztec-turbo/.m5/` deleted; no process of mine (node, anvil, agent, ziskemu, chromium) and no listener on 29xxx or 9107 left.

## F: page fixes

Files: `web/js/live/chain.js`, `web/styles/live.css`, `web/js/try.js`, `web/js/try/step.js`, `scripts/try-clickthrough.mjs`.

- **Chain strip indicator:** the ribbon now sits in `.ribbon-wrap` with a fixed-height `.ribbon-hint` row under it (no layout shift). When some of the viewer's txs (`.btx--yours`) sit in checkpoint groups outside the visible part of the ribbon (right edge, inside the 56 px fade or beyond), a pill in the "yours" colour reads "N of your txs further back →"; if none are hidden on the right but some are scrolled off on the left it reads "N of your txs in newer blocks ←". Click scrolls the ribbon (smooth, instant under reduced motion) to the nearest hidden group. It is recomputed only on a chain update or `myTxs` change, on ribbon `scroll` and on `ResizeObserver`, all coalesced to one rAF, plus one settle pass 800 ms after an animated update (the grow-in animations move the groups); never per frame. Checked in `harness.html?timeScale=6` with playwright: pill shows ("6 of your txs further back"), click moves `scrollLeft` 0 to 968 and the pill switches to the newer side, scrolling back to 0 restores it. Shot: `shots/f-live-hint-1440.png`.
- **Wallet restore after reload:** after a successful initialize `turbo-has-wallet:<nodeUrl>` (`mock` in mock mode) is set in localStorage (try/catch, via `getLocalStorage()`). On mount, if set, `initWallet()` (the same function the button calls) runs by itself with the same progress and error handling; step 1 shows the chip "Restoring" and the button label "Restoring your wallet…" while it runs, and on failure the error plus "Try again" as for a click. `createStep.setStatus` gained a `chip` text option. `try-clickthrough.mjs`: after the second mint it reloads and expects steps 1 to 3 done without a click, balance 1,250 and the mint step ready (shot `e3-1440-6-reloaded.png`); in the live-failure case it sets the flag for the dead node, reloads and expects the error and "Try again" without a click. All checks pass (mock 1440 and 390, live failure 1440 and 390); `check-state.mjs` passes.

Not done: the real wallet path (bundle fetch from cache) is untested here, as there is no network; it goes through the same `createWallet` call. If the bundle is not cached (cleared browser data) the auto-restore downloads it. The flag is not cleared when a restore fails, so the retry stays on the restore label path only for the first attempt; a manual click behaves as a normal initialize.

## G3: hero redesign

- Lede: dropped "Here is what that changes against v6."; the rest of the sentence is unchanged.
- Title: "Aztec", italic "Turbo" and the bolt tile are on one nowrap line (`.hero__h1`, `font-size: clamp(2.5rem, 14vw, 9.5rem)`), with the lede directly below (`.hero__top` is a single column; the 900 px two-column layout is gone, lede max-width 40ch). At 390 px the title is about 320 px wide inside the 358 px container.
- Claims: the `rust` claim is removed from `web/lib/claims.js` (doc comment now says "four"), and the hero.js header comment says four. The `stat--xl` numeral and the 12-column offset layout are gone. All four claims use the default `--fs-stat` numeral (clamp(3rem, 6vw + 0.75rem, 5.5rem)). Count-up, `bars()`, labels, subtitles and the hairline top border are kept.
- Breakpoints: `.hero__claims` is 1 column below 720 px and a 2x2 grid from 720 px up. The load sequence and reduced-motion handling are unchanged.
- Checked at 1440, 1024 and 390 px: 0 console errors, no horizontal overflow reported.
- Screenshots (aztec-turbo/shots/): g3-hero-1440.png, g3-hero-1024.png, g3-hero-390.png, g3-hero-390-reduced.png.

## G1: live view tweaks

Files: `web/js/live.js`, `web/js/live/prover.js`, `web/js/live/chain.js`, `web/styles/live.css`. Nothing committed or staged. `check-state.mjs` passes; mock page at 1440 and 390 px: 0 console errors, no horizontal overflow.

1. Prover hint ("One proof covers all of an epoch...") removed, with its CSS.
2. Prover list keeps up to 20 epochs and shows 10 in its own scroll area (`.erows`, max-height set from the height of the first 10 rows, re-fitted on update, tick and resize). Newest is on top, so at scrollTop 0 the newest epoch stays in view as new ones arrive; a viewer scrolled down keeps their place (scroll anchoring), checked with a mock at timeScale 24 (page never scrolls horizontally or moves). Scrollbar follows the page: the chain strip's thin `--hair-strong` scrollbar is now shared by `.ribbon` and `.erows` (`scrollbar-width`/`scrollbar-color` plus `::-webkit-scrollbar` rules). `scrollbar-gutter: stable` on the list, and the column-label row gets the same right padding (measured in JS) so columns line up. Phone choice: the "Show all epochs" button is gone for the prover; the list shows 3 epochs (rows are ~240 px tall there) capped at 75svh and scrolls inside the panel.
3. Prover card text is now "CP 934-939 · 14 txs" (single "CP 934"), `white-space: nowrap`; verified single-line at 1440 and 390.
4. Chain panel height: the mempool column (up to 6 chips plus "+N more waiting") was taller than the strip and stretched the grid row, and the jump-button hint reserved 30 px under the strip. Mempool now shows 3 chips (`MAX_POOL` 6 to 3, "+N more waiting" covers the rest), and the "yours" jump button is an overlay in the strip's bottom-right instead of a reserved row.
5. Mempool column: `fit-content(220px)` instead of 210 px fixed; the count sits next to the "MEMPOOL" label (no space-between). Strip gets the rest.
6. L1: removed the doubled rule (header border plus first row's border-top, and the header margin). Prover panel had the same on phones (column labels hidden, so header rule plus first row border); fixed the same way at max-width 719 px. The chain panel has only the header rule.
7. L1 proof rows: the accent bar is now a `::before` 14 px left of the row, so there is ~20 px clear space to the pill; rows without a bar are unchanged.
8. Closed sign: a "See a recorded run" button under the status line, linking to the current URL with `source=mock` (other params and the hash kept).
9. Mock mode: a quiet line under the section lede, "This is a recorded run. See the live network.", linking to the current URL without `source`, `scenario`, `proofs`, `rate`, `seed` (host, runpod, node, telemetry, hash kept). Not shown in live mode.

Screenshots (all under `aztec-turbo/shots/`): `g1-base-*` (before), `g1-chain-busy.png`, `g1-chain-idle.png`, `g1-lower-1440.png`, `g1-prover-1440-top.png`, `g1-prover-1440-scrolled.png`, `g1-prover-390-top.png`, `g1-prover-390-scrolled.png`, `g1-live-prover-390.png`, `g1-live-prover-800.png`, `g1-live-l1-390.png`, `g1-live-chain-390.png`, `g1-live-1440.png`, `g1-live-390.png`, `g1-closed-section.png`, `g1-closed-390.png`, `g1-head-1440.png`, `g1-head-390.png`, `g1-final-1440.png`, `g1-final-390.png`.

## G2: try-it panel

**What changed.** The `#try` band is now a floating panel: `<aside id="try" class="try-dock">` after `</main>` in `web/index.html`; the topbar's "Try it" link points to `#live` (so it and "Live" both go there). `web/js/try.js` keeps `mount(el, ctx)` and all wallet/step/balance/poll/restore logic (flag `turbo-has-wallet:<nodeUrl>`, lazy wallet bundle, `ctx.myTxs`); only the layout moved. New `web/js/try/dock.js` owns the shell: header ("Try it yourself" plus a one-line hint), minimise button, collapsed pill, and an IntersectionObserver on `#live` (rootMargin -96px top/bottom) that toggles `data-visible` and `inert` (fade/slide, no transition under prefers-reduced-motion). Collapsed state is remembered in `turbo-try-collapsed` (try/catch); with nothing stored it starts open on desktop and collapsed on phones (<= 640 px). `web/styles/try.css` is rewritten (dark `on-ink` panel, tokens only, green accent): 372 px wide bottom-right; at <= 640 px a bottom sheet with 16 px gutters and safe-area insets, whose collapsed form is a 44 px bar.

**Decisions.**
- The pill shows a status dot and a summary: running step, "<step> failed", next action, or the balance (e.g. "1,250 TRB").
- Density: a step's description shows only while it is ready/running/error; waiting steps show just the title and chip; the controls are one row (amount, unit and button); only the newest result block per step shows; the body scrolls inside a viewport-capped card.
- The journey is four thin segments with the reached stage named beneath, instead of four labelled columns. `journey.js` gained a `now` line and `step.js` exposes `title`.
- Replaced the hard-coded `#e5533d55` and the dark-olive `--accent` (unreadable on ink) with `--st-failed`/`--st-failed-soft` and `--em`.
- `scripts/shoot.mjs` gained `--scroll <selector>` and repeatable `--click <selector>`.
- `live.js` uses index `03` and hero `01`, so the section numbers now go 01, 03, 04, 05. This is the other agent's file; left alone.
- The node dot in the panel is still the static "pending" dot, as before.

**Click-through** (`scripts/try-clickthrough.mjs`, mock mode, 1440 and 390): all checks pass. Covered: hidden and inert off the live section, starts open (1440) or collapsed (390); all four steps with proving time and hash; balance 1,000, then 1,250 after a second mint; the minted tx marked `yours` in the live view (by hash); a bad amount rejected; restore after reload without a click; minimise gives a pill showing "1,250 TRB", survives a reload while the wallet restores, and the panel hides again at `#how`; the live-mode failure and the failed restore show the error and a retry. No horizontal overflow at either width. `shoot.mjs` reports 0 console errors at both widths. `node web/lib/test/check-state.mjs` passes. `scripts/m5-clickthrough.mjs` is updated but not run: a `showDock` helper scrolls to `#live`, waits for the panel and expands it before the `#try` waits and shots.

**Screenshots** (`aztec-turbo/shots/`): `g2-open-1440.png`, `g2-collapsed-1440.png`, `g2-open-390.png`, and `g2-ct-390-5-collapsed-after-mint.png` (bar at 390). Mid-step: `g2-ct-1440-1b-running.png`. Yours in the live view: `g2-ct-1440-4b-yours-in-live.png`. All the others are `g2-ct-<width>-*.png`.

## G2b: panel trim

- **Opaque corner:** the cause was tokens.css, where `.on-ink` sets `background: var(--bg)`, so the `<aside>` wrapper painted a square behind the card's radius. `.try-dock` now sets `background: transparent`; the card and the pill carry their own background and radius. The click-through asserts the wrapper's computed background is transparent at 1440 and 390.
- **Open panel:** header (title, hint, minimise), the balance, and only the current step. Current is Initialize wallet, then Create account, then Deploy token, then Mint, which stays current because it repeats. Other steps get `hidden`. A "Step n of 4" label replaces the numbered rail and markers in `step.js` (`total` is a new step definition field). Mint's last result shows under it.
- **Kept:** the per-transaction journey bar (four segments plus the reached stage). It shows where the transaction is on the chain, which the step label does not replace. It is a two-line block in `try.css`/`journey.js` if you want it dropped.
- **Removed:** the ACCOUNT/TOKEN/BLOCK row, the node/network row, and the Node/Rollup facts and "Restored from this browser" notes, which could only appear under hidden completed steps. The wallet's restore logic and the step errors are unchanged, so an unreachable node still shows on step 1. Also moved the balance's "+N" chip inside the balance box so the body no longer clips it.
- **Hint:** `hint:` was missing from the `createDock` call in `try.js` when I came back to it (I had not removed it); I put it back.
- **Click-through** (`scripts/try-clickthrough.mjs`, port 9102, 1440 and 390): all checks pass. It now also asserts that exactly one step shows at each point, including after a reload where only Mint shows, that the mint result shows under Mint, that the node row and the account/token/block row are gone, and that nothing paints behind the corner. `check-state.mjs` passes. `m5-clickthrough.mjs` waits for finished steps with `state: "attached"` and reads their `textContent`; it was not run.
- **Screenshots:** `aztec-turbo/shots/g2b-1440-*.png` and `g2b-390-*.png`: `0-start` open, `1b-running` mid-step, `4-mint` after mint, plus `-collapsed` ones. The server is stopped and nothing is committed or staged.

## H: long-poll transport

Long-polling added next to SSE, on the server and the page; the protocol is unchanged, only the transport.

What changed (all under `aztec-turbo/`):
- `telemetry/hub.mjs`: the ring now keeps each patch object next to its SSE frame. New `hub.poll(since, waitSec, signal)` returns a Promise of the body (snapshot, the patches after `since`, or after `wait` seconds an empty patch list; `wait` clamped to 1..25, default 25), and `hub.pollers()`. Held requests are released on `publish`, on `reset` (they get a snapshot), on abort of the signal (timer and waiter removed) and on `hub.close()`. A snapshot is sent when `since` is missing/0/not a number, older than the oldest buffered patch (this also covers a burst larger than the 5000-patch ring), or greater than the current seq. Before the first checkpoint the request is held and answered with `patches: []`.
- `telemetry/http.mjs` (new): the request handler moved out of `server.mjs` (`createHandler({hub, mode})`) so the checks can run it on a free port; `/stream`, `/state`, `/health`, 404 and 405 behave as before. `GET /poll` has `Access-Control-Allow-Headers: Last-Event-ID, Content-Type, ngrok-skip-browser-warning`, `Cache-Control: no-store`; `OPTIONS /poll` answers 204 with `Access-Control-Max-Age: 7200` (other routes keep 86400). The route is released when the response closes. `server.mjs` only wires it, so `--mock` and `--replay` serve `/poll`.
- `web/lib/source-poll.js` (new): `createPollSource({url, fetch?, setTimeout?, clearTimeout?})`, same interface as `createLiveSource` and built on the shared `createFeed`. Loop of `fetch(`${url}/poll?since=${seq}`)` with `ngrok-skip-browser-warning: 1`, an AbortController, a 35 s client timeout, and `serverOffsetMs` from each response's `serverTime`. Statuses: connecting until the first snapshot; open; after a failure while open `reconnecting` (retry every 3 s, data kept), closed after 30 s of failures; closed retries every 20 s; the first failure while connecting goes to closed. Any successful poll after a snapshot reopens, so a resume with patches only reopens (the SSE source stays `reconnecting` in that case until its 30 s window; not changed). `close()` aborts the in-flight request.
- `web/app.js`: `transport=poll|sse` (default `poll`) in `resolveConfig`; `buildContext` loads and creates the matching source; `source=mock` unchanged.
- Docs: PROTOCOL.md ("Long-polling transport" section, transport table row), README.md (`transport=` row), telemetry/README.md (route, how it works, tests).

Tests:
- `node telemetry/test/check.mjs`: 49 checks passed (47 before). New: `/poll` against a real server on a free port (since=0 / missing / stale / future / junk gives a snapshot; since=seq holds and returns on a patch; timeout returns `patches: []` with `serverTime` after about `wait` s; wait=0 clamps to 1 s; patches applied with the reducer equal `hub.state()`; a burst returns every patch; reset releases held requests with a snapshot; OPTIONS and CORS headers incl. Max-Age 7200 and the ngrok header; other routes unchanged; a client that aborts mid-hold leaves `pollers()` at 0 and the process's active `Timeout` count back at its earlier value; `hub.close()` releases held requests) and a ring-overflow/aborted-signal check.
- `node web/lib/test/check-state.mjs`: all checks passed, including a new poll source block with a fake fetch and fake timers (headers, `since` resume from snapshot and patches, clock offset, 3 s / 30 s / 20 s timings, HTTP error and malformed body as failures, 35 s client timeout abort, `close()` aborting and stopping the loop, no fetch available).
- `node scripts/try-clickthrough.mjs --base http://localhost:9106`: all steps pass except `390: no horizontal overflow (8px)`. I checked that this is not from my change: it fails the same on a copy of `web/` with the HEAD versions of `web/js/how.js` and `web/styles/live.css` (those two files carry another agent's uncommitted edits) and with `transport` forced to `sse`. Not investigated further.

End to end (headless Chromium, `--mock --port 9196`, page on 9106, `?telemetry=http://localhost:9196&node=http://localhost:1`, poll by default and `&transport=sse`, both pages at once):
- Poll: 21 `/poll` requests and no `/stream` request in 36 s; SSE: one `/stream` and no `/poll`.
- Both show the live view updating: proposed/checkpointed/proven tips 1,088/1,086/1,072 at 5 s and 1,094/1,093/1,082 at 35 s (identical in both).
- Stopping the server: both go open > reconnecting > closed (closed sign) at 30 s. Restarting it: both back to open 19 s later (the 20 s closed retry).
- The only console errors are `ERR_CONNECTION_REFUSED` while the server was down (both transports).
- Screenshots: `shots/h-{poll,sse}-{live,closed,recovered}-1440.png` (the `-closed` and `-recovered` ones come from the first run, taken at the top of the page; `-live` shows the live section).

Not checked: a real tunnel (Cloudflare quick tunnel, ngrok, RunPod proxy); the page over HTTPS; `--replay` and a real pod's logs (the handler is shared, so `/poll` is served in all modes, but I only ran `--mock`); the 390 overflow above. No commit, nothing staged.
