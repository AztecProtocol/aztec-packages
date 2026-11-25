// A transaction's journey through the chain, read from the live view's state by hash.
import { epochOfSlot, txStatus } from '../../lib/state.js';
import { h } from '../shared/dom.js';

const ORDER = ['pending', 'proposed', 'checkpointed', 'proven'];

/**
 * Where a transaction is on its way.
 * @param {object} state the source's state.
 * @param {{status?: string}} meta the source's meta.
 * @param {string} hash
 * @returns {{reached: number, labels: string[], note: string|null}} `reached` is the index into
 *   pending, in block, checkpointed, proven (-1 when unknown); `labels` the four stage labels.
 */
export function deriveJourney(state, meta, hash) {
  const labels = ['Pending', 'In a block', 'Checkpointed on L1', 'Proven on L1'];
  const status = meta?.status;
  if (status !== 'open') {
    const note =
      status === 'connecting'
        ? 'Connecting to the live view to follow this transaction.'
        : "Can't follow this transaction right now: the live view is not connected. The wallet itself still works.";
    return { reached: -1, labels, note };
  }
  const st = txStatus(state, hash);
  if (st == null) {
    return { reached: -1, labels, note: 'Waiting for the network to report this transaction.' };
  }
  const tx = state.tx[hash] ?? state.tx[String(hash).toLowerCase()];
  const block = tx.block != null ? state.block[tx.block] : null;
  if (tx.block != null) labels[1] = `In block ${tx.block}`;
  if (block?.checkpoint != null) labels[2] = `Checkpointed on L1 (${block.checkpoint})`;
  const timing = state.config?.timing;
  if (block?.slot != null && timing) labels[3] = `Proven in epoch ${epochOfSlot(timing, block.slot)}`;
  return { reached: ORDER.indexOf(st), labels, note: null };
}

/**
 * The journey as four segments with the reached stage named beneath, updated in place.
 * @param {string} hash
 * @returns {{el: HTMLElement, update(state: object, meta: object): void}}
 */
export function createJourneyView(hash) {
  const items = ORDER.map((status) => h('li', { class: 'try-journey__stage', 'data-stage': status }, h('span', { class: 'try-journey__dot' }), h('span', { class: 'try-journey__label' })));
  const now = h('p', { class: 'try-journey__now', 'aria-hidden': 'true' });
  const note = h('p', { class: 'try-journey__note small muted', hidden: true });
  const list = h('ol', { class: 'try-journey__stages', 'aria-label': 'Transaction journey' }, items);
  const el = h('div', { class: 'try-journey' }, list, now, note);

  function update(state, meta) {
    const { reached, labels, note: text } = deriveJourney(state, meta, hash);
    items.forEach((item, i) => {
      const done = i <= reached;
      item.classList.toggle('is-reached', done);
      item.classList.toggle('is-current', i === reached);
      if (done) item.setAttribute('data-status', ORDER[i]);
      else item.removeAttribute('data-status');
      const label = item.querySelector('.try-journey__label');
      if (label.textContent !== labels[i]) label.textContent = labels[i];
    });
    now.textContent = reached >= 0 ? labels[reached] : '';
    el.style.setProperty('--value', String(reached < 0 ? 0 : (reached + 1) / ORDER.length));
    note.hidden = !text;
    if (text && note.textContent !== text) note.textContent = text;
  }

  return { el, update };
}
