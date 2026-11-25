// DOM, motion and formatting helpers shared by every section.

/**
 * Creates an element. `props`: `class`, `text`, `html`, `data` (dataset), `attrs` (attributes), `style` (an object
 * of custom properties or a style string), `on` (an object of listeners), `on<event>` listeners, and any other key as
 * an attribute (null, undefined and false skip it). Children may be nodes, strings or arrays of them.
 */
export function h(tag, props = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props ?? {})) {
    if (value == null || value === false) continue;
    if (key === 'class') el.className = value;
    else if (key === 'text') el.textContent = value;
    else if (key === 'html') el.innerHTML = value;
    else if (key === 'data') for (const [k, v] of Object.entries(value)) el.dataset[k] = v;
    else if (key === 'attrs') for (const [k, v] of Object.entries(value)) el.setAttribute(k, v);
    else if (key === 'on') for (const [k, v] of Object.entries(value)) el.addEventListener(k, v);
    else if (key === 'style' && typeof value === 'object') for (const [k, v] of Object.entries(value)) el.style.setProperty(k, v);
    else if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value === true ? '' : value);
  }
  for (const c of children.flat()) if (c != null && c !== false) el.append(c);
  return el;
}

/** Escapes text for an HTML template string. */
export function esc(s) {
  return String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
}

/** Whether the page asks for no motion (tokens.css sets `--motion-scale` to 0 under prefers-reduced-motion). */
export function reducedMotion() {
  return getComputedStyle(document.documentElement).getPropertyValue('--motion-scale').trim() === '0';
}

/**
 * Element.animate that does nothing under reduced motion or when the browser lacks WAAPI. Returns the animation or
 * null; callers set the end state themselves.
 */
export function animate(el, keyframes, options) {
  if (!el?.isConnected || reducedMotion() || typeof el.animate !== 'function') return null;
  try {
    return el.animate(keyframes, { fill: 'backwards', easing: 'cubic-bezier(0.2, 0.7, 0.2, 1)', ...options });
  } catch {
    return null;
  }
}

/**
 * Eases a value from `from` to `to` over `duration` ms (cubic ease-out), calling `onFrame(value)` each frame and
 * once with exactly `to`. `delay` waits first. Returns a function that cancels it.
 */
export function tween({ from, to, duration, delay = 0, onFrame }) {
  const start = performance.now() + delay;
  let raf = 0;
  const step = (now) => {
    const t = Math.min(Math.max((now - start) / duration, 0), 1);
    onFrame(t >= 1 ? to : from + (to - from) * (1 - Math.pow(1 - t, 3)));
    if (t < 1) raf = requestAnimationFrame(step);
  };
  onFrame(from);
  raf = requestAnimationFrame(step);
  return () => cancelAnimationFrame(raf);
}

const nf = new Intl.NumberFormat('en-US');

/** 481904 or 481904n -> "481,904"; null -> "–". */
export const fmtInt = (n) => (n == null ? '–' : nf.format(typeof n === 'bigint' ? n : Math.round(n)));

/** 164841908 -> "164.8M". */
export function fmtCompact(n) {
  if (n == null) return '–';
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(n);
}

/** Milliseconds as "0.7 s", "31 s" or "2m 04s"; `precise` keeps one decimal below a minute ("31.8 s"). */
export function fmtDur(ms, { precise = false } = {}) {
  if (ms == null || !Number.isFinite(ms)) return '–';
  const s = Math.max(0, ms) / 1000;
  if (s < (precise ? 60 : 10)) return `${s.toFixed(1)} s`;
  if (s < (precise ? 60 : 100)) return `${Math.round(s)} s`;
  return `${Math.floor(s / 60)}m ${String(Math.round(s % 60)).padStart(2, '0')}s`;
}

/** Milliseconds as "00:07.4" (a slot clock). */
export function fmtClock(ms) {
  const t = Math.max(0, Math.floor(ms / 100));
  const mm = Math.floor(t / 600);
  const ss = Math.floor((t % 600) / 10);
  return `${String(mm).padStart(2, '0')}:${String(ss).padStart(2, '0')}.${t % 10}`;
}

/** "12 s ago", "3 min ago". */
export function fmtAgo(ms) {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 90) return `${s} s ago`;
  return `${Math.round(s / 60)} min ago`;
}

/** A `.hash` element: all but the last 6 characters truncate, the tail always shows. */
export function hashEl(hash, extraClass = '') {
  const head = hash.slice(0, Math.max(2, hash.length - 6));
  return h('span', { class: `hash ${extraClass}`.trim(), title: hash }, h('span', { class: 'hash__head', text: head }), h('span', { class: 'hash__tail', text: hash.slice(-6) }));
}

/**
 * The header every section starts with (README: "Section header"). `title` is trusted HTML (it carries the `<em>`
 * accent); `eyebrow` and `lede` are text.
 * @returns {HTMLElement}
 */
export function sectionHead({ index, eyebrow, title, lede }) {
  const tpl = document.createElement('template');
  tpl.innerHTML = `<header class="section-head">
    <p class="eyebrow section-head__eyebrow"><span class="section-head__index">${esc(index)}</span>&nbsp; ${esc(eyebrow)}</p>
    <div class="section-head__body">
      <h2 class="section-title">${title}</h2>
      <p class="section-lede">${esc(lede)}</p>
    </div>
  </header>`;
  return tpl.content.firstElementChild;
}
