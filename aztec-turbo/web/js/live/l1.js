// The L1 feed: proposals and proofs as they land.
import { recent } from '../../lib/state.js';
import { h, animate, fmtInt, fmtAgo } from '../shared/dom.js';
import { createLimit } from './limit.js';

const MAX_ROWS = 14;
const PHONE_ROWS = 8;

function createRow(tx) {
  const proof = tx.kind === 'proof';
  const ago = h('span', { class: 'l1row__ago small faint' });
  const el = h('li', { class: `l1row l1row--${tx.kind}`, data: { tx: tx.txHash, status: proof ? 'verified' : 'checkpointed' } },
    h('span', { class: 'l1row__main' },
      h('span', { class: proof ? 'chip chip--verified' : 'chip' }, proof ? 'proof' : 'proposal'),
      h('span', { class: 'l1row__what', text: proof ? `epoch ${tx.epoch}` : `checkpoint ${tx.checkpoint}` })),
    h('span', { class: 'l1row__gas num-label' }, h('span', { text: fmtInt(tx.gasUsed) }), h('span', { class: 'faint', text: ' gas' })),
    h('span', { class: 'l1row__block num-label', text: `L1 #${fmtInt(tx.l1Block)}` }),
    ago);
  return { el, ago, at: tx.at };
}

export function createL1() {
  const listEl = h('ol', { class: 'l1rows' });
  const limit = createLimit({ count: PHONE_ROWS, noun: 'L1 transactions' });
  const empty = h('p', { class: 'small muted live-l1__empty', text: 'Nothing has landed on L1 yet.' });
  const sub = h('p', { class: 'small muted' });
  const el = h('div', { class: 'live-l1 panel' },
    h('div', { class: 'panel__head' }, h('h3', { class: 'panel__title' }, 'L1, ', h('em', { text: 'as it lands' })), sub),
    listEl, limit.button, empty);
  const rows = new Map();

  return {
    el,
    update(f) {
      const net = f.state.config.network;
      sub.textContent = `chain ${net.l1ChainId} · rollup ${net.rollup.slice(0, 6)}…${net.rollup.slice(-4)}`;
      const txs = recent(f.state, 'l1', MAX_ROWS);
      const wanted = new Set(txs.map((t) => t.txHash));
      for (const [k, row] of rows) {
        if (wanted.has(k)) continue;
        rows.delete(k);
        row.el.remove();
      }
      txs.forEach((tx, i) => {
        let row = rows.get(tx.txHash);
        const isNew = !row;
        if (isNew) {
          row = createRow(tx);
          rows.set(tx.txHash, row);
        }
        if (listEl.children[i] !== row.el) listEl.insertBefore(row.el, listEl.children[i] ?? null);
        row.at = tx.at;
        if (isNew && f.animate) {
          const hgt = row.el.getBoundingClientRect().height;
          row.el.style.overflow = 'hidden';
          const a = animate(row.el, [{ height: '0px', opacity: 0, transform: 'translateY(-12px)' }, { height: `${hgt}px`, opacity: 1, transform: 'none' }], { duration: 560 });
          if (a) a.onfinish = () => (row.el.style.overflow = '');
          else row.el.style.overflow = '';
          animate(row.el, [{ backgroundColor: 'color-mix(in srgb, var(--st) 34%, transparent)' }, { backgroundColor: 'transparent' }], { duration: 1800, fill: 'none' });
        }
      });
      limit.apply(txs.map((t) => rows.get(t.txHash).el));
      empty.hidden = txs.length > 0;
    },
    tick(f) {
      const now = f.now();
      for (const row of rows.values()) {
        const text = fmtAgo(now - row.at);
        if (row.ago.textContent !== text) row.ago.textContent = text;
      }
    },
  };
}
