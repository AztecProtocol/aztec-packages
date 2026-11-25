// The floating shell of the "Try it yourself" panel: header, minimise control, collapsed pill, and the rule that
// the panel is only on screen (and focusable) while the watched section is.
import { getLocalStorage } from '../../lib/mytxs.js';
import { h } from '../shared/dom.js';

const COLLAPSED_KEY = 'turbo-try-collapsed';
const PHONE = '(max-width: 640px)';
const CHEVRON =
  '<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="M3.5 6l4.5 4.5L12.5 6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>';
const CHEVRON_UP =
  '<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="M3.5 10l4.5-4.5L12.5 10" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>';

function readCollapsed() {
  try {
    const stored = getLocalStorage()?.getItem(COLLAPSED_KEY);
    if (stored === '1') return true;
    if (stored === '0') return false;
  } catch {}
  return window.matchMedia?.(PHONE).matches ?? false;
}

function writeCollapsed(collapsed) {
  try {
    getLocalStorage()?.setItem(COLLAPSED_KEY, collapsed ? '1' : '0');
  } catch {}
}

/**
 * Builds the dock inside `el` and keeps it shown only while `watch` is on screen.
 * @param {HTMLElement} el the <aside id="try"> element.
 * @param {{title: string, hint?: string, body: HTMLElement[], watch: HTMLElement|null}} opts
 * @returns {{setSummary(text: string, status: string): void}} `status` is a data-status value for the pill's dot.
 */
export function createDock(el, { title, hint, body, watch }) {
  let collapsed = readCollapsed();

  const minimise = h('button', {
    type: 'button',
    class: 'try-dock__toggle',
    'aria-expanded': 'true',
    'aria-controls': 'try-dock-body',
    'aria-label': 'Minimise the panel',
    html: CHEVRON,
  });
  const bodyEl = h('div', { class: 'try-dock__body', id: 'try-dock-body' }, body);
  const card = h(
    'div',
    { class: 'try-dock__card' },
    h(
      'header',
      { class: 'try-dock__head' },
      h(
        'div',
        { class: 'try-dock__heading' },
        h('h2', { class: 'try-dock__title', text: title }),
        hint ? h('p', { class: 'try-dock__hint small', text: hint }) : null,
      ),
      minimise,
    ),
    bodyEl,
  );

  const pillDot = h('span', { class: 'dot', 'data-status': 'pending' });
  const pillSummary = h('span', { class: 'try-dock__summary num-label' });
  const pill = h(
    'button',
    {
      type: 'button',
      class: 'try-dock__pill',
      'aria-expanded': 'false',
      'aria-controls': 'try-dock-body',
    },
    pillDot,
    h('span', { class: 'try-dock__pill-title', text: title }),
    pillSummary,
    h('span', { class: 'try-dock__pill-chevron', html: CHEVRON_UP }),
  );

  function apply(focus) {
    card.hidden = collapsed;
    pill.hidden = !collapsed;
    el.dataset.collapsed = collapsed ? 'true' : 'false';
    if (focus) (collapsed ? pill : minimise).focus();
  }
  function toggle(next) {
    collapsed = next;
    writeCollapsed(collapsed);
    apply(true);
  }
  minimise.addEventListener('click', () => toggle(true));
  pill.addEventListener('click', () => toggle(false));

  function setVisible(visible) {
    el.dataset.visible = visible ? 'true' : 'false';
    el.inert = !visible;
  }

  el.classList.add('on-ink');
  el.replaceChildren(card, pill);
  apply(false);

  if (watch && 'IntersectionObserver' in window) {
    setVisible(false);
    new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting), {
      rootMargin: '-96px 0px -96px 0px',
    }).observe(watch);
  } else {
    setVisible(true);
  }

  return {
    setSummary(text, status) {
      pillSummary.textContent = text;
      pillDot.setAttribute('data-status', status);
    },
  };
}
