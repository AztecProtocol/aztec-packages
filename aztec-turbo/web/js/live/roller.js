// A rolling number for the live counters.
import { h, animate, reducedMotion } from '../shared/dom.js';

/**
 * A number that rolls: the old value slides out upward and the new one in from below when `set` changes it.
 * @returns {{el: HTMLElement, set: (value: string|number, animateIt?: boolean) => void}}
 */
export function createRoller(className = '') {
  const el = h('span', { class: `roll ${className}`.trim() });
  let current = null;
  let node = null;
  return {
    el,
    set(value, animateIt = true) {
      const text = String(value);
      if (text === current) return;
      const next = h('span', { class: 'roll__v', text });
      const prev = node;
      current = text;
      node = next;
      if (!prev || !animateIt || reducedMotion()) {
        el.replaceChildren(next);
        return;
      }
      el.append(next);
      prev.classList.add('roll__v--out');
      const dur = 520;
      animate(next, [{ transform: 'translateY(70%)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: dur, easing: 'cubic-bezier(0.2, 0.7, 0.2, 1)' });
      const out = animate(prev, [{ transform: 'none', opacity: 1 }, { transform: 'translateY(-70%)', opacity: 0 }], { duration: dur, fill: 'forwards' });
      if (out) out.onfinish = () => prev.remove();
      else prev.remove();
    },
  };
}
