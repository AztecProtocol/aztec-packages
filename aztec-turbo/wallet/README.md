# Turbo wallet bundle

`createTurboWallet({ nodeUrl, onProgress })` for the demo page: a Schnorr account, a `Token` ("Turbo", `TRB`, 18
decimals) and public mints, every tx paid by the sponsored FPC and proven in the browser by the embedded wallet
(`@aztec-labs/wallets/embedded`, as in `labs/playground`).

## Build

```bash
node scripts/link.mjs            # links ../../labs/yarn-project/<pkg> and vite into ./node_modules (no install)
node ../../labs/yarn-project/node_modules/vite/bin/vite.js build
```

`npm run build` does both. The output is `../web/wallet/` (gitignored): `turbo-wallet.js` (a 100-byte entry), `chunks/`
(the wallet code, 8.7 MB, and the circuit/contract artifacts, loaded lazily) and `assets/` (bb.js wasm single and
threaded at 19 MB each, acvm, noirc, sqlite, workers). It is about 94 MB, 34 MB gzipped. Build it against the same
labs build the pods run, or the node rejects its proofs. It needs the labs packages already built (`dest/` present).

The entry imports nothing heavy: `createTurboWallet` reports `download` and loads `chunks/core-*.js`, and needs no node.
The node is contacted by `connect()` (called by every tx call): it checks that the node answers (`aztec_getNodeInfo`,
one request, 8 s timeout), starts the PXE and restores the saved account, so an offline node fails in seconds at that
point, before the PXE starts.

## Interface

Resolves to `{ connected, networkId, connect(), state(), createAccount(), deployToken(), mintPublic(amount), balance(), blockNumber() }`.
- Before `connect()` resolves, `connected` is false, `networkId` is null, `state()` is `{ account: null, token: null }` and `balance()` is null.
- `onProgress({ step, detail })`, `step` in `download`, `init`, `simulate`, `prove`, `send`, `mine`.
- `state()` returns `{ account, token }`, hex address strings or `null`.
- Tx calls resolve to `{ txHash, provingMs, totalMs }` (`provingMs` is the PXE's private execution and client proof
  for that tx, `totalMs` the whole call; `mine` ends when the tx is in a proposed block).
- Errors are `Error`s of the form `"<what failed>: <reason>"`.
- Persistence: `localStorage["aztec-turbo:wallet:<rollup address>"]` holds the account's secret, salt, signing key and
  address and the token address. On `connect()` the account is re-registered with the PXE and the token instance is
  fetched from the node. The PXE and wallet databases live in OPFS (sqlite), also per rollup.
- Pruning: `connect()` checks that the saved account's init nullifier and the token's contract instance are still on
  the node. One that is missing was pruned (an epoch not proven in time): the wallet drops it from storage (the account
  takes the token with it) and `state().pruned` is `'account'` or `'token'`. `verify()` repeats the check and resolves
  to the state, with `pruned` set to what that call dropped; the panel calls it when a balance read, token deploy or mint
  fails. A failed check never drops anything.

## COOP/COEP and the CRS

The page must be cross-origin isolated (`Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy:
require-corp`) for bb.js to run its multithreaded wasm. bb.js fetches the CRS with a ranged `fetch` from
`https://crs.aztec-cdn.foundation` (fallback `crs.aztec-labs.com`). That host answers CORS (`access-control-allow-origin:
*`, preflight allows `range`), and a CORS-mode `fetch` is allowed under `require-corp`, so no change is needed:
`test/smoke.mjs` checks it in chromium (status 206). Same-origin resources need no `Cross-Origin-Resource-Policy`
header for COEP, but the static host must serve the wallet's wasm, js and workers from the page's own origin.

## Smoke test

`node test/smoke.mjs` serves the bundle and `test/smoke.html` on port 9105 with COOP/COEP, loads it in headless
chromium (labs' playwright), prints `crossOriginIsolated`, checks the CRS fetch, calls `createTurboWallet` against a
port nothing listens on (it must reject with a readable message) and checks the heavy chunk evaluates.
