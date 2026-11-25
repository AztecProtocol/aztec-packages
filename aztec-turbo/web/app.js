// Page bootstrap: reads the query string, builds ctx and mounts the five sections.
import defaults from './config.js';
import { claims } from './lib/claims.js';

const SECTIONS = ['hero', 'try', 'live', 'how', 'changes'];

/**
 * Resolves the page's configuration from the query string and config.js defaults.
 * `node` and `telemetry` (full URLs) override `runpod`, which overrides `host`.
 * @param {string} search a location.search string.
 * @param {string} protocol the page's protocol, e.g. 'http:'.
 * `transport` (`poll`, the default, or `sse`) picks how live mode reads the telemetry provider.
 * @returns {{ mode: 'mock' | 'live', transport: 'poll' | 'sse', nodeUrl: string, telemetryUrl: string, scenario: string | null,
 *   proofs: 'real' | 'fake', txRate: number | undefined, seed: number | undefined }}
 */
export function resolveConfig(search, protocol = 'http:') {
  const q = new URLSearchParams(search);
  let nodeUrl = defaults.nodeUrl;
  let telemetryUrl = defaults.telemetryUrl;
  const scheme = protocol === 'https:' ? 'https:' : 'http:';
  const host = q.get('host');
  const runpod = q.get('runpod');
  if (host) {
    nodeUrl = `${scheme}//${host}:${defaults.nodePort}`;
    telemetryUrl = `${scheme}//${host}:${defaults.telemetryPort}`;
  }
  if (runpod) {
    nodeUrl = `https://${runpod}-${defaults.nodePort}.proxy.runpod.net`;
    telemetryUrl = `https://${runpod}-${defaults.telemetryPort}.proxy.runpod.net`;
  }
  if (q.get('node')) nodeUrl = q.get('node');
  if (q.get('telemetry')) telemetryUrl = q.get('telemetry');
  const num = (name) => (q.get(name) !== null && q.get(name) !== '' && Number.isFinite(Number(q.get(name))) ? Number(q.get(name)) : undefined);
  return {
    mode: q.get('source') === 'mock' ? 'mock' : 'live',
    transport: q.get('transport') === 'sse' ? 'sse' : 'poll',
    nodeUrl,
    telemetryUrl,
    scenario: q.get('scenario') || null,
    proofs: q.get('proofs') === 'fake' ? 'fake' : 'real',
    txRate: num('rate'),
    seed: num('seed'),
  };
}

/** Builds ctx for the sections: `{ config, source, createWallet, myTxs, claims }`. */
async function buildContext(config) {
  const { myTxs } = await import('./lib/mytxs.js');
  if (config.mode === 'mock') {
    const [{ createMockNetwork }, { createMockSource }, { createTurboWallet }] = await Promise.all([
      import('./lib/mock-network.js'),
      import('./lib/source-mock.js'),
      import('./lib/wallet-mock.js'),
    ]);
    const network = createMockNetwork({
      mode: config.proofs,
      txRate: config.txRate,
      scenario: config.scenario ?? undefined,
      seed: config.seed,
    });
    return {
      config,
      source: createMockSource({ network }),
      createWallet: (opts) => createTurboWallet({ ...opts, nodeUrl: config.nodeUrl, network }),
      myTxs,
      claims,
    };
  }
  const sse = config.transport === 'sse';
  const [sourceModule, { createTurboWallet }] = await Promise.all([
    sse ? import('./lib/source-live.js') : import('./lib/source-poll.js'),
    import('./lib/wallet-real.js'),
  ]);
  const createSource = sse ? sourceModule.createLiveSource : sourceModule.createPollSource;
  return {
    config,
    source: createSource({ url: config.telemetryUrl }),
    createWallet: (opts) => createTurboWallet({ nodeUrl: config.nodeUrl, ...opts }),
    myTxs,
    claims,
  };
}

function showError(el, message) {
  const box = document.createElement('div');
  box.className = 'container';
  const note = document.createElement('p');
  note.className = 'section-error';
  note.setAttribute('role', 'alert');
  note.textContent = message;
  box.append(note);
  el.replaceChildren(box);
}

async function mountSection(name, ctx) {
  const el = document.getElementById(name);
  if (!el) return;
  try {
    const mod = await import(`./js/${name}.js`);
    await mod.mount(el, ctx);
  } catch (err) {
    console.error(`section "${name}" failed to mount`, err);
    showError(el, `This section failed to load: ${err?.message ?? err}`);
  }
}

function markMode(config) {
  const tag = document.getElementById('topbar-tag');
  if (tag && config.mode === 'mock') {
    tag.innerHTML = '<span class="badge badge--warn">mock network</span>';
  }
}

async function main() {
  const config = resolveConfig(location.search, location.protocol);
  markMode(config);
  let ctx;
  try {
    ctx = await buildContext(config);
  } catch (err) {
    console.error('failed to build the page context', err);
    for (const name of SECTIONS) {
      const el = document.getElementById(name);
      if (el) showError(el, `The page could not start: ${err?.message ?? err}`);
    }
    return;
  }
  await Promise.all(SECTIONS.map((name) => mountSection(name, ctx)));
}

main();
