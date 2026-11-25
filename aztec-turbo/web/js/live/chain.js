// The chain part of the live view: counters, the slot clock, the mempool and the ribbon of blocks.
import { currentSlot, currentEpoch, epochOfSlot, epochStartMs, epochEndMs, epochDeadlineMs, slotEndMs, list, recent } from '../../lib/state.js';
import { h, animate, fmtClock, fmtDur, fmtInt, reducedMotion } from '../shared/dom.js';
import { createRoller } from './roller.js';

const MAX_BLOCKS = 30;
const MAX_POOL = 6;
const MAX_TXS_PER_BLOCK = 3;
const FLIGHT_MS = 720;
const DROP_EASE = 'cubic-bezier(0.34, 1.35, 0.64, 1)';

const FADE_PX = 56;

const STATUS_RANK = { proposed: 0, checkpointed: 1, proven: 2 };

const blockStatus = (state, number) =>
  number <= state.tips.proven.block ? 'proven' : number <= state.tips.checkpointed.block ? 'checkpointed' : 'proposed';

const shortTx = (hash) => `${hash.slice(2, 6)}…${hash.slice(-4)}`;

function counter(label, status) {
  const value = createRoller();
  const sub = h('p', { class: 'stat__sub', text: ' ' });
  const el = h('div', { class: 'stat stat--sm live-counter', data: { status } },
    h('span', { class: 'stat__label' }, h('span', { class: 'dot' }), ` ${label}`),
    h('div', { class: 'stat__value' }, value.el),
    sub);
  return { el, value, sub };
}

/** Grows an element in place from nothing so its siblings slide aside; the element drops in as it grows. */
function growIn(el, drop = true) {
  const w = el.getBoundingClientRect().width;
  const frames = drop
    ? [{ maxWidth: '0px', opacity: 0, transform: 'translateY(-34px) scale(0.92)' }, { maxWidth: `${w}px`, opacity: 1, transform: 'none' }]
    : [{ maxWidth: '0px', opacity: 0 }, { maxWidth: `${w}px`, opacity: 1 }];
  animate(el, frames, { duration: 620, easing: DROP_EASE });
}

export function createChain() {
  let cfgTiming = null;

  const cProposed = counter('Proposed', 'proposed');
  const cChecked = counter('Checkpointed', 'checkpointed');
  const cProven = counter('Proven', 'proven');
  const cEpoch = counter('Epoch verified', 'verified');

  const clockSlot = createRoller();
  const clockTime = h('span', { class: 'live-clock__time num-label', text: '00:00.0' });
  const clockSub = h('p', { class: 'live-clock__sub small muted', text: ' ' });
  const clockBar = h('div', { class: 'bar live-clock__bar' }, h('div', { class: 'bar__fill' }));
  const clockDue = h('p', { class: 'live-clock__due small muted', text: ' ' });
  const clock = h('div', { class: 'live-clock' },
    h('div', { class: 'live-clock__top' },
      h('div', { class: 'stat stat--sm stat--tabular' }, h('span', { class: 'stat__label', text: 'Slot' }), h('div', { class: 'stat__value' }, clockSlot.el)),
      clockTime),
    clockBar, clockSub, clockDue);

  const ticker = h('div', { class: 'live-ticker panel' },
    h('div', { class: 'live-ticker__counters' }, cProposed.el, cChecked.el, cProven.el, cEpoch.el), clock);

  const poolCount = createRoller();
  const poolList = h('div', { class: 'pool__list' });
  const poolMore = h('span', { class: 'pool__more small faint' });
  poolMore.hidden = true;
  const pool = h('div', { class: 'pool' },
    h('div', { class: 'pool__head' }, h('span', { class: 'label', text: 'Mempool' }), poolCount.el),
    poolList, poolMore);
  const ribbon = h('div', { class: 'ribbon', attrs: { tabindex: '0', role: 'region', 'aria-label': 'Blocks, newest first' } });
  const ribbonJump = h('button', { class: 'ribbon-jump', attrs: { type: 'button' } });
  ribbonJump.hidden = true;
  const ribbonHint = h('div', { class: 'ribbon-hint' }, ribbonJump);
  const ribbonWrap = h('div', { class: 'ribbon-wrap' }, ribbon, ribbonHint);
  const chainPanel = h('div', { class: 'live-chain panel' },
    h('div', { class: 'panel__head' },
      h('h3', { class: 'panel__title' }, 'The chain, ', h('em', { text: 'block by block' })),
      h('p', { class: 'live-legend small' },
        h('span', { data: { status: 'proposed' } }, h('span', { class: 'dot' }), ' proposed'),
        h('span', { data: { status: 'checkpointed' } }, h('span', { class: 'dot' }), ' checkpointed'),
        h('span', { data: { status: 'proven' } }, h('span', { class: 'dot' }), ' proven'),
        h('span', { data: { status: 'yours' } }, h('span', { class: 'dot' }), ' yours'))),
    h('div', { class: 'live-chain__body' }, pool, ribbonWrap));

  const el = h('div', { class: 'live-part live-part--chain stack', style: { '--stack': 'var(--s-4)' } }, ticker, chainPanel);

  const pills = new Map();
  const groups = new Map();
  const blocks = new Map();

  function txNode(hash, mine) {
    const n = h('span', { class: 'btx' + (mine ? ' btx--yours' : ''), data: { hash } }, h('span', { class: 'btx__h', text: shortTx(hash) }));
    if (mine) n.append(h('span', { class: 'you-tag', text: 'you' }));
    return n;
  }

  function syncBlockTxs(node, block, f) {
    const wanted = block.txHashes.slice(0, MAX_TXS_PER_BLOCK);
    const box = node.querySelector('.blk__txs');
    const have = new Map([...box.querySelectorAll('.btx')].map((n) => [n.dataset.hash, n]));
    for (const [hash, n] of have) {
      if (!wanted.includes(hash)) n.remove();
      else if (n.classList.contains('btx--yours') !== f.mine(hash)) {
        const fresh = txNode(hash, f.mine(hash));
        n.replaceWith(fresh);
        have.set(hash, fresh);
      }
    }
    const fresh = [];
    for (const hash of wanted) {
      if (!have.has(hash)) {
        const n = txNode(hash, f.mine(hash));
        box.append(n);
        fresh.push(n);
      }
    }
    const extra = block.txHashes.length - wanted.length;
    let more = box.querySelector('.btx--more');
    if (extra > 0) {
      if (!more) more = box.appendChild(h('span', { class: 'btx--more small faint' }));
      more.textContent = `+${extra} more`;
    } else more?.remove();
    return fresh;
  }

  function makeBlock(block, f) {
    const node = h('div', { class: 'blk', data: { number: block.number, status: blockStatus(f.state, block.number) } },
      h('span', { class: 'blk__n num-label', text: `#${block.number}` }), h('div', { class: 'blk__txs' }));
    return node;
  }

  function reconcileBlocks(f) {
    const { state } = f;
    const visible = recent(state, 'block', MAX_BLOCKS);
    const byCp = new Map();
    for (const b of visible) {
      if (!byCp.has(b.checkpoint)) byCp.set(b.checkpoint, []);
      byCp.get(b.checkpoint).push(b);
    }
    const cps = [...byCp.keys()].sort((a, b) => b - a);
    const fresh = [];
    const lit = [];
    const seenBlocks = new Set();

    cps.forEach((cp, gi) => {
      let g = groups.get(cp);
      const isNewGroup = !g;
      if (!g) {
        g = {
          cp,
          el: h('div', { class: 'cpg', data: { cp } }),
          head: h('div', { class: 'cpg__head' }),
          label: h('span', { class: 'cpg__label label', text: `CP ${cp}` }),
          meta: h('span', { class: 'cpg__meta small' }),
          body: h('div', { class: 'cpg__blocks' }),
        };
        g.head.append(g.label, g.meta);
        g.el.append(g.head, g.body);
        groups.set(cp, g);
      }
      const bs = byCp.get(cp);
      let min = 'proven';
      for (const [i, b] of bs.entries()) {
        seenBlocks.add(b.number);
        let node = blocks.get(b.number);
        const status = blockStatus(state, b.number);
        if (STATUS_RANK[status] < STATUS_RANK[min]) min = status;
        let isNew = false;
        if (!node) {
          node = makeBlock(b, f);
          blocks.set(b.number, node);
          isNew = true;
        }
        const prevStatus = node.dataset.status;
        if (prevStatus !== status) {
          node.dataset.status = status;
          if (!isNew && status === 'proven' && f.animate) lit.push(node);
        }
        syncBlockTxs(node, b, f);
        if (node.parentNode !== g.body || g.body.children[i] !== node) g.body.insertBefore(node, g.body.children[i] ?? null);
        if (isNew) fresh.push({ node, group: g });
      }
      for (const n of [...g.body.children]) if (!seenBlocks.has(Number(n.dataset.number))) n.remove();
      const cpEntity = state.checkpoint[cp];
      g.el.dataset.status = min;
      const epoch = epochOfSlot(cfgTiming, bs[0].slot);
      g.meta.textContent = cpEntity?.l1 ? `E${epoch} · L1 #${fmtInt(cpEntity.l1.l1Block)}` : `E${epoch}`;
      if (ribbon.children[gi] !== g.el) ribbon.insertBefore(g.el, ribbon.children[gi] ?? null);
      g.isNew = isNewGroup;
    });

    for (const [cp, g] of groups) {
      if (!byCp.has(cp)) {
        g.el.remove();
        groups.delete(cp);
      }
    }
    for (const [num, node] of blocks) if (!seenBlocks.has(num)) blocks.delete(num);

    if (f.animate) {
      for (const g of groups.values()) {
        if (g.isNew) growIn(g.el, true);
      }
      for (const { node, group } of fresh) if (!group.isNew) growIn(node, true);
      lit.sort((a, b) => Number(b.dataset.number) - Number(a.dataset.number));
      lit.forEach((node, i) => {
        animate(node, [{ filter: 'drop-shadow(0 0 0 rgba(200,250,0,0))', transform: 'none' }, { filter: 'drop-shadow(0 0 14px rgba(200,250,0,0.95))', transform: 'translateY(-5px) scale(1.07)', offset: 0.35 }, { filter: 'drop-shadow(0 0 0 rgba(200,250,0,0))', transform: 'none' }], { duration: 1100, delay: Math.min(i, 24) * 55, fill: 'none' });
      });
    }
    return fresh;
  }

  function reconcilePool(f) {
    const pending = list(f.state, 'tx').filter((t) => t.block == null);
    const shown = pending.slice(0, MAX_POOL);
    const keep = new Set(shown.map((t) => t.hash));
    const flights = [];

    for (const [hash, node] of pills) {
      if (keep.has(hash)) continue;
      const tx = f.state.tx[hash];
      const target = tx?.block != null ? blocks.get(tx.block) : null;
      const btx = target ? [...target.querySelectorAll('.btx')].find((n) => n.dataset.hash === hash) : null;
      if (f.animate && btx && node.isConnected) flights.push({ node, btx });
      else if (f.animate && node.isConnected) {
        const a = animate(node, [{ opacity: 1 }, { opacity: 0, transform: 'translateX(14px)' }], { duration: 260, fill: 'forwards' });
        if (a) a.onfinish = () => node.remove();
        else node.remove();
        pills.delete(hash);
        continue;
      } else node.remove();
      pills.delete(hash);
    }
    for (const [i, t] of shown.entries()) {
      let node = pills.get(t.hash);
      const mine = f.mine(t.hash);
      if (!node) {
        node = h('span', { class: 'ptx', data: { status: mine ? 'yours' : 'pending', hash: t.hash }, style: { '--float-delay': `${-(Math.random() * 4).toFixed(2)}s` } },
          h('span', { class: 'ptx__h', text: shortTx(t.hash) }));
        pills.set(t.hash, node);
        if (mine) node.append(h('span', { class: 'you-tag', text: 'you' }));
        poolList.append(node);
        if (f.animate) animate(node, [{ opacity: 0, transform: 'translateX(-42px)' }, { opacity: 1, transform: 'none' }], { duration: 900 });
      } else if ((node.dataset.status === 'yours') !== mine) {
        node.dataset.status = mine ? 'yours' : 'pending';
        node.querySelector('.you-tag')?.remove();
        if (mine) node.append(h('span', { class: 'you-tag', text: 'you' }));
      }
      if (poolList.children[i] !== node) poolList.insertBefore(node, poolList.children[i] ?? null);
    }
    poolCount.set(pending.length, f.animate);
    const hidden = pending.length - shown.length;
    poolMore.hidden = hidden <= 0;
    poolMore.textContent = `+${hidden} more waiting`;
    poolList.classList.toggle('is-empty', pending.length === 0);
    return flights;
  }

  function fly(flights) {
    for (const { node, btx } of flights) {
      const from = node.getBoundingClientRect();
      const to = btx.getBoundingClientRect();
      if (!from.width || !to.width) continue;
      const ghost = node.cloneNode(true);
      ghost.classList.add('ptx--ghost');
      Object.assign(ghost.style, { left: `${from.left}px`, top: `${from.top}px`, width: `${from.width}px`, height: `${from.height}px` });
      node.replaceWith();
      el.closest('section')?.append(ghost) ?? document.body.append(ghost);
      btx.style.opacity = '0';
      const dx = to.left + to.width / 2 - (from.left + from.width / 2);
      const dy = to.top + to.height / 2 - (from.top + from.height / 2);
      const a = ghost.animate?.([{ transform: 'none', opacity: 1 }, { transform: `translate(${dx * 0.6}px, ${dy - 26}px) scale(0.92)`, opacity: 1, offset: 0.55 }, { transform: `translate(${dx}px, ${dy}px) scale(0.7)`, opacity: 0.2 }], { duration: FLIGHT_MS, easing: 'cubic-bezier(0.5, 0, 0.3, 1)', fill: 'forwards' });
      const land = () => {
        ghost.remove();
        btx.style.opacity = '';
        animate(btx, [{ transform: 'scale(1.25)', opacity: 0.4 }, { transform: 'none', opacity: 1 }], { duration: 320 });
      };
      if (a) a.onfinish = land;
      else land();
    }
  }

  function updateCounters(f) {
    const { state } = f;
    const { tips } = state;
    cProposed.value.set(fmtInt(tips.proposed.block), f.animate);
    cProposed.sub.textContent = `checkpoint ${fmtInt(tips.proposed.checkpoint)}`;
    cChecked.value.set(fmtInt(tips.checkpointed.block), f.animate);
    cChecked.sub.textContent = `checkpoint ${fmtInt(tips.checkpointed.checkpoint)}`;
    cProven.value.set(fmtInt(tips.proven.block), f.animate);
    cProven.sub.textContent = `checkpoint ${fmtInt(tips.proven.checkpoint)}`;
    let best = null;
    for (const e of Object.values(state.epoch)) if (e.status === 'verified' && (best == null || e.number > best)) best = e.number;
    cEpoch.value.set(best == null ? '–' : fmtInt(best), f.animate);
    cEpoch.sub.textContent = best == null ? 'none yet' : 'latest epoch on L1';
  }

  let jumpTarget = null;
  let hintFrame = 0;
  let hintTimer = 0;

  /** Shows how many of the viewer's txs sit in groups outside the visible part of the ribbon. */
  function updateHint() {
    hintFrame = 0;
    const box = ribbon.getBoundingClientRect();
    const hidden = { back: [], newer: [] };
    for (const g of groups.values()) {
      const yours = g.el.querySelectorAll('.btx--yours').length;
      if (!yours) continue;
      const r = g.el.getBoundingClientRect();
      if (r.left >= box.right - FADE_PX) hidden.back.push({ g, yours, r });
      else if (r.right <= box.left) hidden.newer.push({ g, yours, r });
    }
    const side = hidden.back.length ? 'back' : hidden.newer.length ? 'newer' : null;
    if (!side) {
      jumpTarget = null;
      ribbonJump.hidden = true;
      return;
    }
    const list = hidden[side];
    const n = list.reduce((sum, x) => sum + x.yours, 0);
    list.sort((a, b) => (side === 'back' ? a.r.left - b.r.left : b.r.left - a.r.left));
    jumpTarget = { g: list[0].g, side };
    ribbonJump.dataset.side = side;
    ribbonJump.textContent = side === 'back'
      ? `${n} of your ${n === 1 ? 'tx' : 'txs'} further back`
      : `${n} of your ${n === 1 ? 'tx' : 'txs'} in newer blocks`;
    ribbonJump.hidden = false;
  }

  function scheduleHint(settleMs = 0) {
    if (!hintFrame) hintFrame = requestAnimationFrame(updateHint);
    if (settleMs) {
      clearTimeout(hintTimer);
      hintTimer = setTimeout(updateHint, settleMs);
    }
  }

  ribbon.addEventListener('scroll', () => scheduleHint(), { passive: true });
  if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => scheduleHint()).observe(ribbon);
  ribbonJump.addEventListener('click', () => {
    if (!jumpTarget) return;
    const delta = jumpTarget.g.el.getBoundingClientRect().left - ribbon.getBoundingClientRect().left;
    ribbon.scrollTo({ left: ribbon.scrollLeft + delta - 4, behavior: reducedMotion() ? 'auto' : 'smooth' });
  });

  return {
    el,
    update(f) {
      cfgTiming = f.state.config.timing;
      updateCounters(f);
      reconcileBlocks(f);
      const flights = reconcilePool(f);
      if (f.animate && flights.length) fly(flights);
      else for (const { node } of flights) node.remove();
      if (f.mineChanged) {
        for (const n of ribbon.querySelectorAll('.btx')) {
          const mine = f.mine(n.dataset.hash);
          if (n.classList.contains('btx--yours') !== mine) {
            const block = f.state.block[n.closest('.blk')?.dataset.number];
            if (block) syncBlockTxs(n.closest('.blk'), block, f);
          }
        }
      }
      scheduleHint(f.animate ? 800 : 0);
    },
    tick(f) {
      const t = f.state.config.timing;
      const now = f.now();
      const slot = currentSlot(t, now);
      const epoch = currentEpoch(t, now);
      clockSlot.set(fmtInt(slot), true);
      clockTime.textContent = fmtClock(slotEndMs(t, slot) - now);
      const into = (now - epochStartMs(t, epoch)) / (epochEndMs(t, epoch) - epochStartMs(t, epoch));
      clockBar.firstElementChild.style.setProperty('--value', Math.min(1, Math.max(0, into)).toFixed(4));
      clockBar.style.setProperty('--slots', t.epochSlots);
      const slotInEpoch = slot - epoch * t.epochSlots + 1;
      clockSub.textContent = `Epoch ${epoch} · slot ${slotInEpoch} of ${t.epochSlots}`;
      let due = null;
      for (const e of Object.values(f.state.epoch)) {
        if (['verified', 'failed', 'pruned'].includes(e.status) || e.status === 'collecting') continue;
        const d = epochDeadlineMs(t, e.number);
        if (d > now && (due == null || d < due.at)) due = { at: d, epoch: e.number };
      }
      clockDue.textContent = due ? `Epoch ${due.epoch}'s proof is due on L1 in ${fmtDur(due.at - now)}` : ' ';
    },
  };
}
