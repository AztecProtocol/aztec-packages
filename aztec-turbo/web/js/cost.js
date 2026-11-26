// "Where the steps go": the epoch program's measured cost (cost-data.js), by scope (the whole epoch, one transaction,
// one block, the epoch's fixed work) and at two levels: what the program does and what the zkVM computes. Hovering,
// focusing or tapping a row shows its steps in the other list.

import { COST } from './cost-data.js';
import { esc, fmtInt } from './shared/dom.js';

const SCOPES = {
  all: { label: 'Whole epoch', count: 1, unit: 'in the epoch' },
  tx: { label: 'Per transaction', count: COST.txs, unit: 'per transaction' },
  block: { label: 'Per block', count: COST.blocks, unit: 'per block' },
  epoch: { label: 'Once per epoch', count: 1, unit: 'per epoch' },
};
const SCOPE_ORDER = ['tx', 'block', 'epoch'];

/** 268076044 -> "268M", 2595801 -> "2.60M", 772881 -> "773k", 1983 -> "2.0k". */
function fmt(n) {
  if (n >= 1e8) return `${Math.round(n / 1e6)}M`;
  if (n >= 1e7) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(2)}M`;
  if (n >= 1e4) return `${Math.round(n / 1e3)}k`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(Math.round(n));
}

function pct(share) {
  const p = share * 100;
  if (p >= 0.1) return `${p.toFixed(1)}%`;
  if (p >= 0.01) return `${p.toFixed(2)}%`;
  return '<0.01%';
}

const sum = (xs) => xs.reduce((a, b) => a + b, 0);
const scopeSteps = (scope) =>
  sum(COST.components.filter((c) => scope === 'all' || c.scope === scope).map((c) => c.steps));

const COPY = {
  eyebrow: 'Where the steps go',
  title: `One epoch, <em>${fmt(COST.total)} steps.</em>`,
  lede:
    `Measured in ZisK's emulator on a recorded epoch: ${COST.txs} transactions, ${COST.publicTxs} of them with public calls, ` +
    `in ${COST.blocks} blocks. Each transaction adds about ${fmt(scopeSteps('tx') / COST.txs)} steps. The fixed work, ` +
    `${fmt(scopeSteps('epoch'))}, is almost all one MSM: the final IPA check over 32,768 points.`,
  high: { title: 'What the program does', sub: 'High level' },
  low: { title: 'What the zkVM computes', sub: 'Low level' },
  hint: 'Hover or tap a row to see where its steps go in the other list.',
  note:
    "Steps are instructions in ZisK's emulator (ziskemu). A precompile call, such as a 256-bit modular multiplication, " +
    'a SHA-256 compression or a curve addition, is one step, though it costs more to prove. Per-transaction and ' +
    "per-block figures are the epoch's averages. The low-level split classifies every executed instruction by the " +
    "calls inlined into it. Poseidon2, the Grumpkin MSMs and the Fr arithmetic all compute in BN254's scalar field: " +
    `together ${pct(lowTotal(['Poseidon2', 'Grumpkin MSM', 'BN254 Fr arithmetic']) / COST.total)} of the epoch's steps.`,
};

function lowTotal(keys) {
  return sum(COST.components.flatMap((c) => keys.map((k) => c.mix[k] ?? 0)));
}

/** The rows of both lists for a scope, largest first, in steps per unit of the scope. */
function view(scope) {
  const div = SCOPES[scope].count;
  const comps = COST.components.filter((c) => scope === 'all' || c.scope === scope);
  const high = comps.map((c) => ({
    key: c.name,
    sub: c.sub,
    total: c.steps / div,
    parts: { [c.scope]: c.steps / div },
  }));
  const low = Object.entries(COST.primitives)
    .map(([key, sub]) => {
      const parts = {};
      for (const c of comps) if (c.mix[key]) parts[c.scope] = (parts[c.scope] ?? 0) + c.mix[key] / div;
      return { key, sub, total: sum(Object.values(parts)), parts };
    })
    .filter((r) => r.total > 0);
  for (const rows of [high, low]) rows.sort((a, b) => b.total - a.total);
  return {
    scope,
    div,
    comps,
    high,
    low,
    total: sum(high.map((r) => r.total)),
    max: Math.max(...high.map((r) => r.total), ...low.map((r) => r.total)),
  };
}

/** The steps of row `r` (on the other side) that belong to the active row `a`, and the component's scope. */
function crossPart(v, a, r) {
  const [compName, prim] = a.side === 'high' ? [a.key, r.key] : [r.key, a.key];
  const comp = v.comps.find((c) => c.name === compName);
  return { steps: (comp?.mix[prim] ?? 0) / v.div, scope: comp?.scope };
}

function barHtml(segs, max) {
  return segs
    .filter((s) => s.w > 0)
    .map((s, i) => {
      const width = (100 * s.w) / max;
      if (i > 0 && width < 0.4) return '';
      const scope = s.scope ? ` data-scope="${s.scope}"` : '';
      return `<span class="cost-seg${s.rest ? ' cost-seg--rest' : ''}"${scope} style="width:${width.toFixed(3)}%"></span>`;
    })
    .join('');
}

function rowHtml(side, r) {
  return `<li class="cost-row" tabindex="0" data-side="${side}" data-key="${esc(r.key)}">
    <div class="cost-row__head">
      <span class="cost-row__name">${esc(r.key)}</span>
      <span class="cost-row__fig"><span class="cost-row__value"></span><span class="cost-row__pct"></span></span>
    </div>
    <div class="cost-row__bar" aria-hidden="true"></div>
    <p class="cost-row__sub">${esc(r.sub)}</p>
  </li>`;
}

function tableHtml() {
  const scopeCount = { tx: COST.txs, block: COST.blocks, epoch: 1 };
  const unit = { tx: 'transaction', block: 'block', epoch: 'epoch' };
  const comps = COST.components
    .map(
      (c) => `<tr><th scope="row">${esc(c.name)}</th><td class="is-text">${unit[c.scope]}</td><td>${fmtInt(c.steps)}</td>
        <td>${fmtInt(c.steps / scopeCount[c.scope])}</td><td>${pct(c.steps / COST.total)}</td></tr>`,
    )
    .join('');
  const prims = Object.keys(COST.primitives)
    .map((k) => {
      const by = Object.fromEntries(
        SCOPE_ORDER.map((s) => [s, sum(COST.components.filter((c) => c.scope === s).map((c) => c.mix[k] ?? 0))]),
      );
      const total = sum(Object.values(by));
      return { k, by, total };
    })
    .sort((a, b) => b.total - a.total)
    .map(
      ({
        k,
        by,
        total,
      }) => `<tr><th scope="row">${esc(k)}</th><td>${fmtInt(total)}</td><td>${pct(total / COST.total)}</td>
        ${SCOPE_ORDER.map((s) => `<td>${fmtInt(by[s])}</td>`).join('')}</tr>`,
    )
    .join('');
  return `<table>
      <caption>What the program does</caption>
      <thead><tr><th scope="col">Component</th><th scope="col">Once per</th><th scope="col">Steps</th><th scope="col">Each</th><th scope="col">Share</th></tr></thead>
      <tbody>${comps}</tbody>
    </table>
    <table>
      <caption>What the zkVM computes</caption>
      <thead><tr><th scope="col">Primitive</th><th scope="col">Steps</th><th scope="col">Share</th><th scope="col">In transactions</th><th scope="col">In blocks</th><th scope="col">Fixed</th></tr></thead>
      <tbody>${prims}</tbody>
    </table>`;
}

function scopeButtonHtml(key) {
  const s = SCOPES[key];
  const steps = scopeSteps(key);
  const swatch = key === 'all' ? '' : `<span class="cost-swatch" data-scope="${key}"></span>`;
  let sub;
  if (key === 'all') sub = `${COST.txs} transactions in ${COST.blocks} blocks`;
  else if (key === 'epoch') sub = `fixed · ${pct(steps / COST.total)} of the epoch`;
  else sub = `× ${s.count} = ${fmt(steps)} · ${pct(steps / COST.total)}`;
  return `<button type="button" class="cost-scope" data-scope-key="${key}" aria-pressed="${key === 'all'}">
    <span class="cost-scope__label">${swatch}${esc(s.label)}</span>
    <span class="cost-scope__value">${fmt(steps / s.count)}</span>
    <span class="cost-scope__sub">${esc(sub)}</span>
  </button>`;
}

export function mountCost(el) {
  if (!el) return;
  const state = { scope: 'all', hover: null, pin: null, v: null };
  el.innerHTML = `
    <header class="cost-head">
      <p class="eyebrow">${esc(COPY.eyebrow)}</p>
      <h3 class="cost-title">${COPY.title}</h3>
      <p class="cost-lede">${esc(COPY.lede)}</p>
    </header>
    <div class="cost-scopes" role="group" aria-label="Scope">${['all', ...SCOPE_ORDER].map(scopeButtonHtml).join('')}</div>
    <div class="cost-strip" aria-hidden="true" style="--n:${COST.txs}">
      ${SCOPE_ORDER.map((s) => `<span data-scope="${s}" style="flex:${scopeSteps(s)} 1 0"></span>`).join('')}
    </div>
    <p class="cost-focus" aria-live="polite"></p>
    <div class="cost-lists">
      ${['high', 'low']
        .map(
          (side) => `<section class="cost-list panel" aria-label="${esc(COPY[side].title)}">
            <div class="cost-list__head"><h4 class="cost-list__title">${esc(COPY[side].title)}</h4><span class="cost-list__sub">${esc(COPY[side].sub)}</span></div>
            <ol class="cost-rows" data-side="${side}"></ol>
          </section>`,
        )
        .join('')}
    </div>
    <p class="cost-note">${esc(COPY.note)}</p>
    <details class="cost-data">
      <summary>All the numbers</summary>
      <div class="cost-data__scroll">${tableHtml()}</div>
    </details>`;

  const lists = el.querySelector('.cost-lists');
  const focusEl = el.querySelector('.cost-focus');
  const buttons = [...el.querySelectorAll('.cost-scope')];
  const stripSegs = [...el.querySelectorAll('.cost-strip > span')];

  function render() {
    state.v = view(state.scope);
    for (const side of ['high', 'low']) {
      el.querySelector(`.cost-rows[data-side="${side}"]`).innerHTML = state.v[side]
        .map((r) => rowHtml(side, r))
        .join('');
    }
    for (const b of buttons) b.setAttribute('aria-pressed', String(b.dataset.scopeKey === state.scope));
    for (const s of stripSegs) s.classList.toggle('is-faint', state.scope !== 'all' && s.dataset.scope !== state.scope);
    update();
  }

  function describe(a) {
    const v = state.v;
    if (!a) return esc(COPY.hint);
    const unit = SCOPES[v.scope].unit;
    const name = `<span class="cost-focus__name">${esc(a.key)}</span>`;
    if (a.side === 'high') {
      const comp = v.comps.find((c) => c.name === a.key);
      const top = Object.entries(comp.mix)
        .sort((x, y) => y[1] - x[1])
        .slice(0, 3)
        .map(([k, n]) => `${esc(k)} ${pct(n / comp.steps)}`);
      return `${name}: ${fmt(comp.steps / v.div)} steps ${unit}. Mostly ${top.join(', ')}.`;
    }
    const row = v.low.find((r) => r.key === a.key);
    const from = v.comps
      .map((c) => [c.name, c.mix[a.key] ?? 0])
      .filter(([, n]) => n > 0)
      .sort((x, y) => y[1] - x[1])
      .slice(0, 3)
      .map(([k, n]) => `${esc(k)} ${pct(n / v.div / row.total)}`);
    return `${name}: ${fmt(row.total)} steps ${unit}. From ${from.join(', ')}.`;
  }

  function update() {
    const v = state.v;
    const a = state.hover ?? state.pin;
    for (const li of el.querySelectorAll('.cost-row')) {
      const side = li.dataset.side;
      const r = v[side].find((x) => x.key === li.dataset.key);
      let segs;
      let value = fmt(r.total);
      let share = pct(r.total / v.total);
      let mark = '';
      if (a && a.side !== side) {
        const part = crossPart(v, a, r);
        segs = [
          { w: part.steps, scope: part.scope },
          { w: r.total - part.steps, rest: true },
        ];
        value = part.steps > 0 ? fmt(part.steps) : '0';
        share = `of ${fmt(r.total)}`;
        if (part.steps / v.max < 0.002) mark = 'faint';
      } else {
        segs = SCOPE_ORDER.filter((s) => r.parts[s]).map((s) => ({ w: r.parts[s], scope: s }));
        if (a) mark = a.key === r.key ? 'focus' : 'dim';
      }
      li.querySelector('.cost-row__value').textContent = value;
      li.querySelector('.cost-row__pct').textContent = share;
      li.querySelector('.cost-row__bar').innerHTML = barHtml(segs, v.max);
      li.classList.toggle('is-focus', mark === 'focus');
      li.classList.toggle('is-dim', mark === 'dim');
      li.classList.toggle('is-faint', mark === 'faint');
      li.classList.toggle('is-pinned', !!state.pin && state.pin.side === side && state.pin.key === r.key);
    }
    focusEl.innerHTML = describe(a);
  }

  const rowOf = (e) => {
    const li = e.target.closest?.('.cost-row');
    return li ? { side: li.dataset.side, key: li.dataset.key } : null;
  };
  const same = (x, y) => !!x && !!y && x.side === y.side && x.key === y.key;
  function setHover(next) {
    if (same(next, state.hover) || (!next && !state.hover)) return;
    state.hover = next;
    update();
  }

  lists.addEventListener('pointerover', (e) => {
    if (e.pointerType === 'mouse') setHover(rowOf(e));
  });
  lists.addEventListener('pointerleave', (e) => {
    if (e.pointerType === 'mouse') setHover(null);
  });
  lists.addEventListener('click', (e) => {
    const row = rowOf(e);
    if (!row) return;
    state.pin = same(row, state.pin) ? null : row;
    state.hover = null;
    update();
  });
  lists.addEventListener('focusin', (e) => setHover(rowOf(e)));
  lists.addEventListener('focusout', (e) => {
    if (!lists.contains(e.relatedTarget)) setHover(null);
  });
  lists.addEventListener('keydown', (e) => {
    const row = rowOf(e);
    if (row && (e.key === 'Enter' || e.key === ' ')) {
      e.preventDefault();
      state.pin = same(row, state.pin) ? null : row;
      update();
    } else if (e.key === 'Escape' && state.pin) {
      state.pin = null;
      update();
    }
  });
  for (const b of buttons) {
    b.addEventListener('click', () => {
      if (state.scope === b.dataset.scopeKey) return;
      state.scope = b.dataset.scopeKey;
      state.hover = null;
      state.pin = null;
      render();
    });
  }

  render();
}
