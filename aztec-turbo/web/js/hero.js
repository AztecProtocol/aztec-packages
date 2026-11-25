/**
 * Hero: the headline and the five claims from `ctx.claims`.
 * Claim numbers and comparisons come from lib/claims.js; this module only lays them out.
 */

import { esc, reducedMotion, tween } from './shared/dom.js';

const BOLT_PATH = 'M27.5 3 8 27.5h12L16.5 45 36 20.5H24Z';

const MULTIPLIERS = { M: 1e6, K: 1e3 };

/** Reads "≈ 2.6M", "$1.39", "72" into a plain number, and "min" into seconds, so two values can share a bar scale. */
function toBase(number, unit) {
  const digits = String(number).match(/[\d.]+/);
  if (!digits) return null;
  let n = parseFloat(digits[0]);
  const suffix = String(number).match(/\d([MK])\b/);
  if (suffix) n *= MULTIPLIERS[suffix[1]];
  if (unit === 'min') n *= 60;
  return Number.isFinite(n) ? n : null;
}

/** Splits "$1.39" into { prefix: '$', value: 1.39, decimals: 2, suffix: '' } for the count-up; null if not numeric. */
function splitNumber(text) {
  const m = String(text).match(/^([^\d]*)(\d+(?:\.(\d+))?)(.*)$/);
  if (!m) return null;
  return { prefix: m[1], value: parseFloat(m[2]), decimals: m[3] ? m[3].length : 0, suffix: m[4] };
}

function bars(claim) {
  const turbo = claim.placeholder ? null : toBase(claim.number, claim.unit);
  const v6 = toBase(claim.comparison.number, claim.comparison.unit);
  if (v6 === null || (!claim.placeholder && turbo === null)) return '';
  const w = turbo === null ? 0 : Math.max(turbo / v6, 0.004);
  return `
    <div class="cmp" aria-hidden="true">
      <div class="cmp__row">
        <span class="cmp__who">Turbo</span>
        <span class="cmp__track${turbo === null ? ' cmp__track--pending' : ''}"><span class="cmp__fill" style="--w:${w.toFixed(4)}"></span></span>
      </div>
      <div class="cmp__row cmp__row--v6">
        <span class="cmp__who">${esc(claim.comparison.label.replace(/^on\s+/, ''))}</span>
        <span class="cmp__track"><span class="cmp__fill" style="--w:1"></span></span>
      </div>
    </div>`;
}

function claimHtml(claim, i, big) {
  const split = claim.placeholder ? null : splitNumber(claim.number);
  const animated = split && split.value > 1;
  const finalText = esc(claim.number);
  const size = claim.placeholder ? 'stat--sm' : big ? 'stat--xl' : '';
  const value = claim.placeholder
    ? `<span class="claim__pending">measured soon</span><span class="sr-only">${esc(claim.label)} is not measured yet</span>`
    : `<span ${animated ? 'class="claim__count" aria-hidden="true"' : ''}>${finalText}</span>${
        animated ? `<span class="sr-only">${finalText}</span>` : ''
      }${claim.unit ? `<span class="stat__unit">${esc(claim.unit)}</span>` : ''}`;
  const vs = claim.comparison
    ? `<p class="stat__vs">against <b>${esc(claim.comparison.number)}${
        claim.comparison.unit ? ' ' + esc(claim.comparison.unit) : ''
      }</b> ${esc(claim.comparison.label)}</p>`
    : '';
  return `
    <article class="claim claim--${esc(claim.id)}" style="--i:${i}"${animated ? ` data-count='${JSON.stringify(split)}'` : ''}>
      <div class="stat ${size}${claim.placeholder ? ' stat--placeholder' : ''}">
        <span class="stat__label">${esc(claim.label)}${claim.placeholder ? ' <span class="chip chip--pending">pending</span>' : ''}</span>
        <div class="stat__value">${value}</div>
        ${vs}
        ${claim.comparison ? bars(claim) : ''}
        <p class="stat__sub">${esc(claim.subtitle)}</p>
      </div>
    </article>`;
}

function formatCount(split, t) {
  const n = split.value * t;
  return split.prefix + n.toFixed(split.decimals) + split.suffix;
}

function runCount(node, split, delay, duration) {
  tween({ from: 0, to: 1, delay, duration, onFrame: (t) => (node.textContent = formatCount(split, t)) });
}

/**
 * @param {HTMLElement} el the <section id="hero"> element.
 * @param {object} ctx { config, source, createWallet, myTxs, claims }
 */
export function mount(el, ctx) {
  const claims = ctx.claims || [];
  el.innerHTML = `
    <div class="container hero">
      <div class="hero__top">
        <div class="hero__title">
          <p class="eyebrow hero__rise" style="--i:0">A live network, proven on a GPU</p>
          <h1 class="display hero__h1">
            <span class="hero__word hero__rise" style="--i:1">Aztec</span>
            <span class="hero__word hero__rise" style="--i:2"><em>Turbo</em><svg class="hero__bolt" viewBox="0 0 44 48" role="img" aria-label="Lightning bolt"><rect x="0" y="0" width="44" height="48" rx="11" class="hero__bolt-tile"/><path d="${BOLT_PATH}" class="hero__bolt-path"/></svg></span>
          </h1>
        </div>
        <p class="lede hero__lede hero__rise" style="--i:3">The Aztec protocol written in Rust and proven on a GPU: one proof for a whole epoch. Here is what that changes against v6.</p>
      </div>
      <div class="hero__claims">${claims.map((c, i) => claimHtml(c, i, i === 0)).join('')}</div>
    </div>`;

  if (reducedMotion()) return;

  const root = el.querySelector('.hero');
  root.classList.add('hero--prep');
  const STEP = 110;
  const FIRST_CLAIM_MS = 600;
  const counts = [...root.querySelectorAll('.claim[data-count]')].map((node) => ({
    split: JSON.parse(node.dataset.count),
    target: node.querySelector('.claim__count'),
    delay: FIRST_CLAIM_MS + Number(node.style.getPropertyValue('--i')) * STEP,
  }));
  counts.forEach(({ split, target }) => (target.textContent = formatCount(split, 0)));

  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      root.classList.add('hero--go');
      counts.forEach(({ split, target, delay }) => runCount(target, split, delay, 900));
    }),
  );
}
