# Aztec Turbo demo page

A static page that shows the Turbo network: what it claims against v6, a wallet anyone can try, and a live view of the chain and the prover. It is plain ES modules, CSS and SVG with no build step; only the wallet bundle needs a bundler.

```
web/          the static site (Vercel's root)
wallet/       builds the browser wallet into web/wallet/
telemetry/    the telemetry provider that runs on pod A
scripts/      serve.mjs (dev server), shoot.mjs (screenshots), click-through checks
notes/        how the headline numbers were worked out (not served)
PROTOCOL.md   the stream between the telemetry provider and the page
```

## Run locally

```sh
node scripts/serve.mjs --port 9100
```

Open `http://localhost:9100/?source=mock` for the page against the in-browser mock network and mock wallet. `http://localhost:9100/styleguide.html` shows every shared component (see `web/styles/README.md`). The live mode's wallet needs the wallet bundle built first (see "Wallet bundle").

The brand fonts and logo are in `web/fonts/` and `web/img/`. `web/fetch-fonts.sh` refreshes them from aztec.network; it is not part of running the page.

`scripts/serve.mjs [--root web] [--port 9100] [--host 0.0.0.0]` serves with the COOP/COEP headers (`same-origin` / `require-corp`) the multithreaded bb.wasm needs, and the right MIME types for `.wasm`, `.mjs` and `.woff2`.

Screenshots (chromium from labs' playwright):

```sh
node scripts/shoot.mjs "http://localhost:9100/?source=mock" shots/home.png --width 1440 --full-page --wait 3000
```

It prints the page's console errors and warns about horizontal overflow.

### Query parameters

| Parameter | Effect |
|---|---|
| `source=mock` | the in-browser mock network and mock wallet (no pod needed) |
| `scenario=` | mock scenario: `missed-deadline`, `prune`, `long-proof`, `burst` |
| `proofs=fake` | mock only: fake proofs and the mock verifier (default: real) |
| `rate=`, `seed=` | mock only: transactions per second, random seed |
| `host=<host>` | live: `<page scheme>://<host>:8080` for the node and `:8090` for the telemetry provider |
| `runpod=<pod id>` | live: `https://<pod id>-8080.proxy.runpod.net` and `https://<pod id>-8090.proxy.runpod.net` |
| `node=<url>`, `telemetry=<url>` | live: full URLs; they override `host` and `runpod` |

With none of these the defaults in `web/config.js` apply (node `http://localhost:8080`, telemetry `http://localhost:8090`). When the page is served over HTTPS, both endpoints must be HTTPS too.

## Deploy to Vercel

The site is static. Deploy the `web/` directory (Vercel project root `aztec-turbo/web`, no build command, no output directory). `web/vercel.json` sets the COOP/COEP headers on every path. Build the wallet bundle into `web/wallet/` first (see below); it is gitignored.

Everything the page loads (fonts, images, scripts, wasm) must be served from `web/` itself because of `require-corp`. The pod's endpoints send CORS headers, so `fetch` and `EventSource` work cross-origin.

## Telemetry provider

A Node process on pod A (`PORT_BASE+90`, default 8090) that follows `$DATA_DIR/logs/sequencer.log` and `prover.log` and serves the stream protocol:

```
node telemetry/server.mjs --data-dir <DATA_DIR> [--port 8090] [--proof-mode real|fake] [--hardware "1× RTX 5090"]
node telemetry/server.mjs --data-dir <DATA_DIR> --replay [--speed 20]   # plays recorded logs with their timing
node telemetry/server.mjs --mock                                       # serves web/lib/mock-network.js
node telemetry/test/check.mjs                                          # the checks
```

See `telemetry/README.md`.

## Wallet bundle

```sh
cd wallet && npm run build        # writes ../web/wallet/ in about 12 s
```

It links labs' built packages (no install), so the tree's labs must be built, and it must be the same labs build as the node bundle the pods run, or the node rejects the wallet's proofs. The page loads it only when a viewer presses "Initialize wallet" (or on reload, once they have used it). See `wallet/README.md`.
