// The prover part of the live view: one row per epoch with a phase bar on a time axis, newest on top.
import { currentEpoch, epochStartMs, epochEndMs, epochDeadlineMs } from '../../lib/state.js';
import { h, animate, fmtDur, fmtInt, fmtCompact } from '../shared/dom.js';

const MAX_ROWS = 20;
const VISIBLE_ROWS = 10;
const PHONE_VISIBLE_ROWS = 3;
const NARROW = '(max-width: 640px)';
const FINAL = new Set(['verified', 'failed', 'pruned']);
const CHIP_STATUS = { collecting: 'pending', inputs: 'proposed', proving: 'proving', proved: 'checkpointed', verified: 'verified', failed: 'failed', pruned: 'pruned' };
const CHIP_TEXT = { collecting: 'collecting', inputs: 'generating inputs', proving: 'proving', proved: 'proved', verified: 'verified', failed: 'failed', pruned: 'pruned' };
const PHASES = [
  { key: 'inputs', label: 'generating inputs' },
  { key: 'proving', label: 'proving' },
  { key: 'submitting', label: 'L1 inclusion' },
];

const pct = (x) => `${(x * 100).toFixed(3)}%`;

function createRow(number) {
  const chip = h('span', { class: 'chip', data: { status: 'pending' }, text: 'collecting' });
  const late = h('span', { class: 'badge badge--warn', text: 'late' });
  late.hidden = true;
  const segs = {};
  const track = h('div', { class: 'axis__track' });
  for (const k of ['collect', 'inputs', 'proving', 'submitting']) {
    segs[k] = h('span', { class: `seg seg--${k}` });
    track.append(segs[k]);
  }
  const epochEnd = h('span', { class: 'axis__tick axis__tick--epoch' });
  const deadline = h('span', { class: 'axis__tick axis__tick--deadline' }, h('span', { class: 'axis__flag', text: 'L1 deadline' }));
  const landed = h('span', { class: 'axis__landed' });
  landed.hidden = true;
  const axis = h('div', { class: 'axis' }, track, epochEnd, deadline, landed);

  const phaseEls = {};
  const phases = h('dl', { class: 'phases' });
  for (const p of PHASES) {
    phaseEls[p.key] = h('dd', { class: 'phases__v num-label', text: '–' });
    phases.append(h('div', { class: 'phases__i', data: { phase: p.key } }, h('dt', { class: 'phases__k' }, h('span', { class: 'phases__dot' }), p.label), phaseEls[p.key]));
  }
  phaseEls.verified = h('dd', { class: 'phases__v num-label', text: '–' });
  phases.append(h('div', { class: 'phases__i', data: { phase: 'verified' } }, h('dt', { class: 'phases__k' }, h('span', { class: 'phases__dot' }), 'verified'), phaseEls.verified));

  const note = h('p', { class: 'erow__note small' });
  note.hidden = true;
  const what = h('p', { class: 'erow__what small' });
  const steps = h('dd', { class: 'num-label', text: '–' });
  const gas = h('dd', { class: 'num-label', text: '–' });
  const sweep = h('span', { class: 'erow__sweep', attrs: { 'aria-hidden': 'true' } });

  const el = h('li', { class: 'erow', data: { epoch: number, status: 'pending' } },
    h('div', { class: 'erow__id' }, h('span', { class: 'erow__num', text: `Epoch ${number}` }), h('div', { class: 'erow__chips' }, chip, late), what),
    h('div', { class: 'erow__bar' }, axis, phases, note),
    h('dl', { class: 'erow__facts' }, h('div', {}, h('dt', { class: 'label', text: 'Steps' }), steps), h('div', {}, h('dt', { class: 'label', text: 'L1 gas' }), gas)),
    sweep);
  return { number, el, chip, late, segs, epochEnd, deadline, landed, phaseEls, phases, note, what, steps, gas, sweep, sig: '', status: null, live: false };
}

/** Lays out one epoch's segments and durations at time `now`. */
function layout(row, e, timing, now) {
  const start = epochStartMs(timing, e.number);
  const closes = epochEndMs(timing, e.number);
  const deadline = epochDeadlineMs(timing, e.number);
  const final = FINAL.has(e.status);
  const ph = e.phases;
  const halted = e.status === 'failed' || e.status === 'pruned';
  const clampOpen = (s) => (halted ? (e.status === 'failed' ? Math.min(now, Math.max(deadline, s)) : s) : now);

  const segs = [];
  const collectEnd = ph.inputs.start ?? (halted ? Math.min(now, closes) : now);
  segs.push({ k: 'collect', from: start, to: Math.max(start, collectEnd), open: ph.inputs.start == null && !halted });
  for (const p of PHASES) {
    const s = ph[p.key].start;
    if (s == null) continue;
    const end = ph[p.key].end;
    segs.push({ k: p.key, from: s, to: end ?? Math.max(s, clampOpen(s)), open: end == null && !halted, halted: end == null && halted });
  }
  let last = Math.max(deadline, ...segs.map((s) => s.to));
  if (e.l1) last = Math.max(last, e.l1.at);
  const span0 = deadline - start;
  const axisEnd = start + (last > deadline ? (last - start) * 1.06 : span0 * 1.1);
  const x = (t) => Math.min(1, Math.max(0, (t - start) / (axisEnd - start)));

  for (const k of Object.keys(row.segs)) row.segs[k].hidden = true;
  for (const s of segs) {
    const node = row.segs[s.k];
    node.hidden = false;
    const w = Math.max(x(s.to) - x(s.from), s.halted || s.open ? 0.006 : 0.003);
    node.style.left = pct(x(s.from));
    node.style.width = pct(w);
    node.classList.toggle('is-live', s.open);
    node.classList.toggle('is-halted', !!s.halted);
  }
  row.epochEnd.style.left = pct(x(closes));
  row.deadline.style.left = pct(x(deadline));
  if (e.l1) {
    row.landed.hidden = false;
    row.landed.style.left = pct(x(e.l1.at));
  } else row.landed.hidden = true;

  for (const p of PHASES) {
    const { start: s, end } = ph[p.key];
    const item = row.phaseEls[p.key].parentElement;
    const running = s != null && end == null && !final;
    item.classList.toggle('is-live', running);
    item.classList.toggle('is-done', end != null);
    row.phaseEls[p.key].textContent = s == null || (end == null && halted) ? '–' : fmtDur((end ?? now) - s);
  }
  const verifiedItem = row.phaseEls.verified.parentElement;
  verifiedItem.classList.toggle('is-done', e.status === 'verified');
  row.phaseEls.verified.textContent = e.status === 'verified' && ph.inputs.start != null ? `${fmtDur(e.l1.at - ph.inputs.start)} total` : '–';
  return { deadline };
}

function describeEpoch(e) {
  if (e.firstCheckpoint == null) return 'no checkpoints yet';
  const range = e.firstCheckpoint === e.lastCheckpoint ? `CP ${e.firstCheckpoint}` : `CP ${e.firstCheckpoint}–${e.lastCheckpoint}`;
  return `${range} · ${e.txCount} tx${e.txCount === 1 ? '' : 's'}`;
}

function syntheticEpoch(number) {
  const none = { start: null, end: null };
  return { number, firstCheckpoint: null, lastCheckpoint: null, txCount: 0, status: 'collecting', phases: { inputs: { ...none }, proving: { ...none }, submitting: { ...none } }, steps: null, inputBytes: null, l1: null, error: null };
}

export function createProver() {
  const head = h('div', { class: 'erow erow--head', attrs: { 'aria-hidden': 'true' } },
    h('span', { class: 'label', text: 'Epoch' }),
    h('span', { class: 'label', text: 'Phases on a time axis, from the epoch start' }),
    h('span', { class: 'label', text: 'Zk proof' }));
  const listEl = h('ol', { class: 'erows' });
  const narrow = matchMedia(NARROW);
  const el = h('div', { class: 'live-prover panel' },
    h('div', { class: 'panel__head' },
      h('h3', { class: 'panel__title' }, 'The prover, ', h('em', { text: 'epoch by epoch' }))),
    head, listEl);
  const rows = new Map();
  let liveRows = [];
  let timing = null;

  /** Sizes the list to its first rows (10, or 3 on a phone, where rows are tall) so the rest scrolls inside the panel. */
  function fit() {
    const visible = narrow.matches ? PHONE_VISIBLE_ROWS : VISIBLE_ROWS;
    const kids = listEl.children;
    const height = kids.length > visible ? `${kids[visible].offsetTop - kids[0].offsetTop}px` : '';
    listEl.style.maxHeight = height && narrow.matches ? `min(${height}, 75svh)` : height;
    el.style.setProperty('--erows-gutter', `${listEl.offsetWidth - listEl.clientWidth}px`);
  }
  narrow.addEventListener('change', fit);
  window.addEventListener('resize', fit);

  function sweep(row) {
    animate(row.sweep, [{ transform: 'translateX(-105%)', opacity: 0.9 }, { transform: 'translateX(105%)', opacity: 0 }], { duration: 1500, easing: 'cubic-bezier(0.5, 0, 0.2, 1)', fill: 'none' });
    animate(row.el, [{ backgroundColor: 'color-mix(in srgb, var(--green) 26%, transparent)' }, { backgroundColor: 'transparent' }], { duration: 1800, fill: 'none' });
  }

  function paint(row, e, f) {
    const sig = JSON.stringify(e);
    const first = row.status == null;
    if (sig !== row.sig) {
      row.sig = sig;
      const status = e.status;
      row.el.dataset.status = CHIP_STATUS[status];
      row.el.dataset.outcome = status;
      if (row.status !== status) {
        row.chip.dataset.status = CHIP_STATUS[status];
        row.chip.textContent = CHIP_TEXT[status];
        if (!first && f.animate) {
          animate(row.chip, [{ transform: 'scale(1.35)', filter: 'brightness(1.4)' }, { transform: 'none', filter: 'none' }], { duration: 520, easing: 'cubic-bezier(0.34, 1.35, 0.64, 1)' });
          if (status === 'verified') sweep(row);
        }
      }
      row.status = status;
      row.what.textContent = describeEpoch(e);
      row.steps.textContent = e.steps == null ? '–' : `${fmtCompact(e.steps)}`;
      row.gas.textContent = e.l1 ? fmtInt(e.l1.gasUsed) : '–';
      row.gas.classList.toggle('is-lime', !!e.l1);
      const lateBy = e.l1 ? e.l1.at - epochDeadlineMs(timing, e.number) : 0;
      row.late.hidden = !(e.status === 'verified' && lateBy > 0);
      const note = e.error || (e.status === 'verified' && lateBy > 0 ? 'The proof landed after the L1 deadline.' : '');
      row.note.hidden = !note;
      row.note.textContent = note;
    }
    layout(row, e, timing, f.now());
    row.live = !FINAL.has(e.status);
    row.entity = e;
  }

  return {
    el,
    update(f) {
      timing = f.state.config.timing;
      const now = f.now();
      const cur = currentEpoch(timing, now);
      const byNum = new Map();
      for (const e of Object.values(f.state.epoch)) byNum.set(e.number, e);
      if (!byNum.has(cur)) byNum.set(cur, rows.get(cur)?.synthetic ?? syntheticEpoch(cur));
      const nums = [...byNum.keys()].sort((a, b) => b - a).slice(0, MAX_ROWS);
      const wanted = new Set(nums);

      for (const [n, row] of rows) {
        if (wanted.has(n)) continue;
        rows.delete(n);
        const a = f.animate ? animate(row.el, [{ opacity: 1 }, { opacity: 0 }], { duration: 300, fill: 'forwards' }) : null;
        if (a) a.onfinish = () => row.el.remove();
        else row.el.remove();
      }
      nums.forEach((n, i) => {
        let row = rows.get(n);
        const isNew = !row;
        if (isNew) {
          row = createRow(n);
          rows.set(n, row);
        }
        const e = byNum.get(n);
        row.synthetic = f.state.epoch[n] ? null : e;
        if (listEl.children[i] !== row.el) listEl.insertBefore(row.el, listEl.children[i] ?? null);
        paint(row, e, f);
        if (isNew && f.animate) {
          const hgt = row.el.getBoundingClientRect().height;
          row.el.style.overflow = 'hidden';
          const a = animate(row.el, [{ height: '0px', opacity: 0, transform: 'translateY(-18px)' }, { height: `${hgt}px`, opacity: 1, transform: 'none' }], { duration: 700 });
          if (a) a.onfinish = () => (row.el.style.overflow = '');
          else row.el.style.overflow = '';
        }
      });
      fit();
      liveRows = [...rows.values()].filter((r) => r.live);
    },
    tick(f) {
      if (!timing) return;
      const now = f.now();
      for (const row of liveRows) if (row.entity) layout(row, row.entity, timing, now);
      fit();
    },
  };
}
