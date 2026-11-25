// On phones a long list shows only its newest rows, with a button to show the rest.
import { h } from '../shared/dom.js';

const NARROW = '(max-width: 640px)';

/**
 * @param {{ count: number, noun: string }} opts rows shown on a narrow screen, and what the rows are ("epochs").
 * @returns {{ button: HTMLButtonElement, apply: (els: HTMLElement[]) => void }} `apply` takes the row elements,
 *   newest first, and hides the ones beyond `count` while the screen is narrow and the list is not expanded.
 */
export function createLimit({ count, noun }) {
  const mq = matchMedia(NARROW);
  const button = h('button', { type: 'button', class: 'btn btn--secondary btn--sm live-more', attrs: { 'aria-expanded': 'false' } });
  button.hidden = true;
  let expanded = false;
  let els = [];

  function apply(next = els) {
    els = next;
    const limited = mq.matches && !expanded;
    els.forEach((el, i) => (el.hidden = limited && i >= count));
    const extra = els.length - count;
    button.hidden = !mq.matches || extra <= 0;
    button.textContent = expanded ? `Show only the latest ${count}` : `Show all ${els.length} ${noun}`;
    button.setAttribute('aria-expanded', String(expanded));
  }

  button.addEventListener('click', () => {
    expanded = !expanded;
    apply();
  });
  mq.addEventListener('change', () => apply());
  return { button, apply };
}
