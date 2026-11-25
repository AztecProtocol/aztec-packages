// The "Live network" section: the chain, the prover, and L1, driven by ctx.source.
import { h, sectionHead } from './shared/dom.js';
import { createChain } from './live/chain.js';
import { createProver } from './live/prover.js';
import { createL1 } from './live/l1.js';

const TICK_MS = 100;
const BATCH_LIMIT = 5;
const MAX_OPS = 400;
const MOCK_ONLY_PARAMS = ['source', 'scenario', 'proofs', 'rate', 'seed'];

function pageUrl(change) {
  const url = new URL(location.href);
  change(url.searchParams);
  return url.toString();
}
const recordedRunUrl = () => pageUrl((q) => q.set('source', 'mock'));
const liveNetworkUrl = () => pageUrl((q) => MOCK_ONLY_PARAMS.forEach((k) => q.delete(k)));

/**
 * Mounts the live view.
 * @param {HTMLElement} el the <section id="live"> element.
 * @param {object} ctx { config, source, createWallet, myTxs, claims }; an optional `now()` replaces the clock
 *   (for a mock network that runs faster than real time).
 * @returns {{destroy: () => void}}
 */
export function mount(el, ctx) {
  const statusBadges = h('div', { class: 'live-badges' });
  const notice = h('p', { class: 'live-notice small', attrs: { role: 'status' } });
  notice.hidden = true;
  const liveView = h('div', { class: 'live-view stack', style: { '--stack': 'var(--s-4)' } });
  const sign = h('div', { class: 'live-sign', attrs: { role: 'status' } });
  const loading = h('div', { class: 'live-loading small muted', attrs: { role: 'status' } }, h('span', { class: 'spinner' }), ' Connecting to the network');
  const body = h('div', { class: 'live-body', data: { view: 'connecting' } }, loading, sign, liveView);

  const head = sectionHead({
        index: '02',
        eyebrow: 'Live network',
        title: 'The network, <em>live.</em>',
        lede: 'Blocks, transactions and proofs on a running Aztec Turbo network, as they happen. A transaction lands in a block, its checkpoint reaches L1, and it is final when its epoch’s proof is verified.',
  });
  if (ctx.config?.mode === 'mock') {
    head.querySelector('.section-head__body').append(
      h('p', { class: 'live-recorded small muted' }, 'This is a recorded run. ', h('a', { class: 'link', href: liveNetworkUrl(), text: 'See the live network' }), '.'));
  }

  el.replaceChildren(
    h('div', { class: 'container live' },
      head,
      h('div', { class: 'live-status' }, statusBadges, notice),
      body));

  let parts = null;
  let state = null;
  let meta = { status: 'connecting', endpoint: '', serverOffsetMs: 0, lastOps: null };
  let lastState = null;
  let dirty = false;
  let forceMine = false;
  let ops = [];
  let batches = 0;
  let reset = false;
  let rendered = false;
  let signKey = '';
  let badgeKey = '';
  let lastTick = 0;
  let raf = 0;
  let stopped = false;

  const now = () => (typeof ctx.now === 'function' ? ctx.now() : Date.now() + (meta.serverOffsetMs || 0));
  const mine = (hash) => !!ctx.myTxs?.has(hash);

  function onSource(nextState, nextMeta) {
    if (nextState !== lastState) {
      if (nextMeta.lastOps === null) reset = true;
      else if (ops.length > MAX_OPS) reset = true;
      else ops.push(...nextMeta.lastOps);
      batches++;
      lastState = nextState;
    }
    state = nextState;
    meta = nextMeta;
    dirty = true;
  }

  function renderBadges(config) {
    const key = JSON.stringify([config.prover, config.network.profile]);
    if (key === badgeKey) return;
    badgeKey = key;
    const p = config.prover;
    const fake = [p.mode === 'fake' ? 'fake proofs' : null, p.verifier === 'mock' ? 'mock verifier' : null].filter(Boolean);
    const t = config.timing;
    statusBadges.replaceChildren(
      fake.length
        ? h('span', { class: 'badge badge--warn', text: fake.join(' · ') })
        : h('span', { class: 'badge badge--lime', text: `real proofs · ${p.verifier === 'zisk' ? 'ZisK zkVM' : p.verifier} verifier` }),
      p.hardware ? h('span', { class: 'badge', text: `prover ${p.hardware}` }) : null,
      h('span', { class: 'badge', text: `${config.network.profile} profile · ${t.slotSec} s slots · ${t.epochSlots}-slot epochs` }));
  }

  function renderSign() {
    const key = `${meta.endpoint}`;
    if (key === signKey) return;
    signKey = key;
    sign.replaceChildren(
      h('div', { class: 'live-sign__board' },
        h('span', { class: 'live-sign__hole', attrs: { 'aria-hidden': 'true' } }),
        h('h3', { class: 'live-sign__title' }, 'Sorry, we are ', h('em', { text: 'closed!' })),
        h('p', { class: 'live-sign__text', text: 'You are either too early or too late for the live demo.' })),
      h('p', { class: 'live-sign__small small' }, h('span', { class: 'spinner' }), ` Tried ${meta.endpoint || 'the telemetry endpoint'}. Trying again every 20 seconds.`),
      h('p', { class: 'live-sign__recorded' }, h('a', { class: 'btn btn--secondary btn--sm', href: recordedRunUrl(), text: 'See a recorded run' })));
  }

  function flush() {
    dirty = false;
    const status = meta.status;
    const hasData = !!state?.config;
    const view = status === 'closed' ? 'closed' : hasData ? 'live' : 'connecting';
    body.dataset.view = view;
    body.dataset.conn = status;
    notice.hidden = status !== 'reconnecting';
    if (status === 'reconnecting') notice.textContent = 'Connection lost. Reconnecting, showing the last data received.';
    if (view === 'closed') {
      statusBadges.hidden = true;
      renderSign();
      return;
    }
    statusBadges.hidden = !hasData;
    if (!hasData) return;
    renderBadges(state.config);
    if (!parts) {
      parts = [createChain(), createProver(), createL1()];
      const [chain, prover, l1] = parts;
      liveView.append(chain.el, h('div', { class: 'live-lower' }, prover.el, l1.el));
    }
    const animateIt = rendered && !reset && !forceMine && document.visibilityState === 'visible' && batches <= BATCH_LIMIT;
    const f = { state, meta, ops, animate: animateIt, now, mine, mineChanged: forceMine };
    for (const part of parts) part.update(f);
    for (const part of parts) part.tick(f);
    ops = [];
    batches = 0;
    reset = false;
    forceMine = false;
    rendered = true;
  }

  function frame(ts) {
    if (stopped) return;
    raf = requestAnimationFrame(frame);
    if (dirty) flush();
    if (parts && body.dataset.view === 'live' && ts - lastTick >= TICK_MS) {
      lastTick = ts;
      const f = { state, meta, now };
      for (const part of parts) part.tick(f);
    }
  }

  const unsubscribe = ctx.source.subscribe(onSource);
  const unsubscribeMine = ctx.myTxs?.subscribe?.(() => {
    forceMine = true;
    dirty = true;
  });
  raf = requestAnimationFrame(frame);

  return {
    destroy() {
      stopped = true;
      cancelAnimationFrame(raf);
      unsubscribe?.();
      unsubscribeMine?.();
    },
  };
}
