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
| `transport=poll\|sse` | live: how the page reads the telemetry provider: long-polling on `/poll` (default; works through Cloudflare quick tunnels, ngrok's free plan and RunPod's proxy) or Server-Sent Events on `/stream` |

With none of these the defaults in `web/config.js` apply (node `http://localhost:8080`, telemetry `http://localhost:8090`). When the page is served over HTTPS, both endpoints must be HTTPS too.

## Deploy to Vercel

The site is static. Deploy the `web/` directory (Vercel project root `aztec-turbo/web`, no build command, no output directory). `web/vercel.json` sets the COOP/COEP headers on every path. Build the wallet bundle into `web/wallet/` first (see below); it is gitignored.

Everything the page loads (fonts, images, scripts, wasm) must be served from `web/` itself because of `require-corp`. The pod's endpoints send CORS headers, so `fetch` and `EventSource` work cross-origin.

### Install the Vercel CLI

Needs Node.js 20 or newer.

```sh
npm install -g vercel
vercel --version
```

Without a global install, prefix every `vercel` command below with `npx`, for example `npx vercel --prod`.

If `npm install -g` fails with `EACCES`, point npm's global prefix at a directory you own:

```sh
mkdir -p ~/.npm-global
npm config set prefix ~/.npm-global
export PATH="$HOME/.npm-global/bin:$PATH"   # add this line to ~/.zshrc or ~/.bashrc
npm install -g vercel
```

Log in once (opens a browser; on a headless machine use `vercel login` and follow the printed URL, or pass `--token <token>` to every command with a token from the Vercel dashboard under Settings, Tokens):

```sh
vercel login
vercel whoami
```

### Deploy

```sh
# 1. Build the wallet bundle into web/wallet/ (labs must be built first; see "Wallet bundle")
cd aztec-turbo/wallet && npm run build

# 2. Link the web/ directory to a Vercel project (first time only)
cd ../web
vercel link
```

`vercel link` asks for the scope (team), then whether to link to an existing project or create one, then the project name. Accept the defaults for any build settings: no framework, no build command, no output directory. It writes `web/.vercel/` (project and org ids; do not commit it).

Run the CLI from `web/`, and leave the project's "Root Directory" setting in the Vercel dashboard empty. The CLI uploads the current directory, so setting it to `aztec-turbo/web` as well would look for `web/aztec-turbo/web`. Running from `web/` also means `aztec-turbo/.gitignore` (which ignores `web/wallet/`) is not applied, so the wallet bundle is uploaded.

```sh
# Preview deployment (prints a unique URL)
vercel

# Production deployment (updates the project's production domain)
vercel --prod
```

Check the deployment (replace `<deployment>` with the printed URL):

```sh
curl -sI https://<deployment>/ | grep -i -E 'cross-origin-(opener|embedder)-policy'
curl -sI https://<deployment>/wallet/turbo-wallet.js | head -n 1
```

The first prints `same-origin` and `require-corp`; the second prints `HTTP/2 200`. Then open `https://<deployment>/?node=<node tunnel URL>&telemetry=<telemetry tunnel URL>` (see "Pod A over HTTPS").

To deploy from CI or a script without `vercel link`, set `VERCEL_ORG_ID` and `VERCEL_PROJECT_ID` (the values in `web/.vercel/project.json`) and run `vercel --prod --yes --token "$VERCEL_TOKEN"` from `web/`.

Useful follow-ups: `vercel ls` lists deployments, `vercel inspect <deployment>` shows details, `vercel rollback` reverts production to the previous deployment, and `vercel logs <deployment>` shows runtime logs.

## Pod A over HTTPS (Cloudflare quick tunnels)

The deployed page is HTTPS, so the node RPC and the telemetry provider must be HTTPS too: browsers block plain-HTTP endpoints from an HTTPS page (only `localhost` is exempt). Cloudflare quick tunnels give each one a public HTTPS URL with no Cloudflare account, no TLS on the pod and no inbound port: `cloudflared` runs on pod A and connects out to Cloudflare.

```sh
curl -fsSL -o ~/cloudflared https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64
chmod +x ~/cloudflared
~/cloudflared tunnel --no-autoupdate --url http://127.0.0.1:8080 2>&1 | tee ~/tunnel-node.log        # the node RPC
~/cloudflared tunnel --no-autoupdate --url http://127.0.0.1:8090 2>&1 | tee ~/tunnel-telemetry.log   # the telemetry provider
grep -o 'https://[a-z0-9-]*\.trycloudflare\.com' ~/tunnel-node.log ~/tunnel-telemetry.log | sort -u
```

Then open `https://<deployment>/?node=<node tunnel URL>&telemetry=<telemetry tunnel URL>`. A quick tunnel gets a new hostname every time `cloudflared` starts, so the link changes after each restart.

- Quick tunnels do not carry Server-Sent Events: with `transport=sse` the live view stays empty. Use the default, `transport=poll`.
- Each quick tunnel takes up to 200 requests in flight (more get `429`) and has no uptime guarantee.
- Checks: `curl -s "<telemetry URL>/poll?since=0" | head -c 100` prints a snapshot, and `curl -s -X POST -H 'content-type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"node_getNodeVersion","params":[]}' <node URL>` prints the node's version.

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
