// Loads test/smoke.html in headless chromium: the wallet bundle must import under COOP/COEP and
// createTurboWallet must resolve without a node and its connect() must reject with a readable message when no node answers.
import { readdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { startServer } from './serve.mjs';

process.env.PLAYWRIGHT_BROWSERS_PATH ??= '/opt/ms-playwright';
const require = createRequire('/mnt/user-data/facundo/aztec-packages/labs/yarn-project/node_modules/');
const { chromium } = require('playwright');

const chunks = resolve(dirname(fileURLToPath(import.meta.url)), '../../web/wallet/chunks');
const coreChunk = readdirSync(chunks).find(name => /^core-.*\.js$/.test(name));
const server = await startServer(9105);
let browser;
let failed = false;
try {
  browser = await chromium.launch();
  const page = await browser.newPage();
  page.on('console', msg => console.log(`[page] ${msg.text()}`));
  page.on('pageerror', err => console.log(`[pageerror] ${err.message}`));
  await page.goto('http://127.0.0.1:9105/');
  await page.waitForFunction(() => window.__result?.done, undefined, { timeout: 35000 });
  const result = await page.evaluate(() => window.__result);
  console.log(JSON.stringify(result, null, 2));
  if (result.crossOriginIsolated !== true) throw new Error('crossOriginIsolated is not true');
  if (result.created !== true) throw new Error('createTurboWallet needed a node');
  if (result.connectedBefore !== false) throw new Error('the wallet claims to be connected without a node');
  if (result.outcome !== 'rejected') throw new Error('connect() did not reject');
  if (result.ms > 30000) throw new Error('rejected too late');
  if (!/node/i.test(result.message ?? '')) throw new Error('the message does not name the node');
  const core = await page.evaluate(async name => {
    try {
      const mod = await import(`/wallet/chunks/${name}`);
      return { ok: typeof mod.createCore === 'function' || Object.keys(mod).length > 0 };
    } catch (err) {
      return { ok: false, error: String(err?.stack ?? err) };
    }
  }, coreChunk);
  console.log(`core chunk ${coreChunk}: ${JSON.stringify(core)}`);
  if (!core.ok) throw new Error('the core chunk does not evaluate in the browser');
  console.log('SMOKE OK');
} catch (err) {
  failed = true;
  console.log(`SMOKE FAILED: ${err.message}`);
} finally {
  await browser?.close();
  server.close();
}
process.exit(failed ? 1 : 0);
