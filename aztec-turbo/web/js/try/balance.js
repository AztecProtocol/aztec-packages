// The animated token balance. `set(value)` rolls the displayed number to the new value.
import { fmtInt, reducedMotion, tween } from '../shared/dom.js';

const ROLL_MS = 900;

/**
 * @param {HTMLElement} el element whose text shows the number.
 * @returns {{set(value: bigint|null): void, destroy(): void}}
 */
export function createBalanceView(el) {
  let shown = null;
  let cancel = () => {};

  function render(value) {
    const text = value == null ? '0' : fmtInt(value);
    el.textContent = text;
    el.parentElement?.style.setProperty('--digits', String(Math.max(4, text.length)));
  }

  render(null);

  return {
    set(value) {
      cancel();
      const from = shown;
      shown = value;
      if (value == null || from == null || from === value || reducedMotion()) {
        render(value);
        return;
      }
      cancel = tween({
        from: Number(from),
        to: Number(value),
        duration: ROLL_MS,
        onFrame: (n) => render(n === Number(value) ? value : BigInt(Math.round(n))),
      });
    },
    destroy() {
      cancel();
    },
  };
}
