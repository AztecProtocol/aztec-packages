// Helpers specific to the try section.
import { h, hashEl } from '../shared/dom.js';

/** Shortens an address or hash for prose: "0x7ab3c9...c91e04". */
export function shorten(value, head = 8, tail = 6) {
  const s = String(value);
  return s.length <= head + tail + 1 ? s : `${s.slice(0, head)}...${s.slice(-tail)}`;
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = h('textarea', { 'aria-hidden': 'true', style: 'position:fixed;opacity:0;top:0;left:0' });
    area.value = text;
    document.body.append(area);
    area.select();
    let ok = false;
    try {
      ok = document.execCommand('copy');
    } catch {}
    area.remove();
    return ok;
  }
}

/**
 * A truncated hash with a copy button.
 * @param {string} hash
 * @returns {HTMLElement}
 */
export function hashWithCopy(hash) {
  const label = h('span', { class: 'try-copy__label', text: 'Copy' });
  const button = h(
    'button',
    { type: 'button', class: 'try-copy', 'aria-label': 'Copy the transaction hash' },
    label,
  );
  let timer = null;
  button.addEventListener('click', async () => {
    const ok = await copyText(hash);
    label.textContent = ok ? 'Copied' : 'Press Ctrl+C';
    clearTimeout(timer);
    timer = setTimeout(() => (label.textContent = 'Copy'), 1600);
  });
  return h(
    'span',
    { class: 'try-hash' },
    hashEl(hash, 'try-hash__text'),
    button,
  );
}
