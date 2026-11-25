// One step of the guided sequence: marker, title, controls, progress, error and results.
import { fmtDur, h } from '../shared/dom.js';

const CHIPS = {
  waiting: ['pending', 'Waiting'],
  ready: ['proposed', 'Ready'],
  running: ['proving', 'Running'],
  done: ['proven', 'Done'],
  error: ['failed', 'Failed'],
};

const CHECK =
  '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M3 8.5l3.2 3L13 4.5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>';

/**
 * @param {{n: number, title: string, desc: string, button: string, stages: [string, string][],
 *   controls?: HTMLElement|null, onClick: () => void}} def
 */
export function createStep(def) {
  const chip = h('span', { class: 'chip try-step__chip' });
  const button = h('button', { type: 'button', class: 'btn btn--primary', onclick: def.onClick });
  const controls = h('div', { class: 'try-step__controls' }, def.controls, button);
  const segments = def.stages.map(([key, label]) => h('li', { class: 'try-progress__seg', 'data-key': key }, h('span', { class: 'try-progress__label', text: label })));
  const detail = h('span', { class: 'try-progress__detail small' });
  const elapsed = h('span', { class: 'try-progress__elapsed num-label' });
  const progress = h(
    'div',
    { class: 'try-progress', hidden: true },
    h('ol', { class: 'try-progress__segs', style: `--n:${segments.length}` }, segments),
    h('p', { class: 'try-progress__line' }, detail, elapsed),
  );
  const error = h('div', { class: 'try-error', role: 'alert', hidden: true });
  const results = h('div', { class: 'try-step__results' });
  const marker = h('span', { class: 'try-step__marker', text: String(def.n) });
  const el = h(
    'li',
    { class: 'try-step', 'data-state': 'waiting' },
    h('div', { class: 'try-step__rail' }, marker),
    h(
      'div',
      { class: 'try-step__main' },
      h('div', { class: 'try-step__head' }, h('h3', { class: 'try-step__title', text: def.title }), chip),
      h('p', { class: 'try-step__desc small muted', text: def.desc }),
      controls,
      progress,
      error,
      results,
    ),
  );

  let current = -1;
  let timer = null;
  let t0 = 0;

  function paintSegments(failed = false) {
    segments.forEach((seg, i) => {
      const state = failed && i === current ? 'failed' : i < current ? 'done' : i === current ? 'current' : 'waiting';
      seg.setAttribute('data-state', state);
    });
  }

  function stopTimer() {
    clearInterval(timer);
    timer = null;
  }

  return {
    el,
    button,
    /**
     * @param {'waiting'|'ready'|'running'|'done'|'error'} status
     * @param {{label?: string, chip?: string, hideControls?: boolean, disabled?: boolean}} [opts]
     */
    setStatus(status, { label = def.button, chip: chipText, hideControls = false, disabled } = {}) {
      el.setAttribute('data-state', status);
      if (status === 'ready' || status === 'running') el.setAttribute('aria-current', 'step');
      else el.removeAttribute('aria-current');
      const [kind, text] = CHIPS[status];
      chip.className = `chip chip--${kind} try-step__chip`;
      chip.textContent = chipText ?? text;
      marker.innerHTML = status === 'done' ? CHECK : String(def.n);
      button.textContent = label;
      const off = disabled ?? (status === 'waiting' || status === 'running');
      button.disabled = off;
      button.classList.toggle('is-busy', status === 'running');
      button.setAttribute('aria-busy', status === 'running' ? 'true' : 'false');
      controls.hidden = hideControls;
    },
    startRun() {
      current = 0;
      paintSegments();
      detail.textContent = '';
      elapsed.textContent = '0.0 s';
      progress.hidden = false;
      error.hidden = true;
      t0 = Date.now();
      stopTimer();
      timer = setInterval(() => (elapsed.textContent = fmtDur(Date.now() - t0, { precise: true })), 100);
    },
    /** @param {{step: string, detail?: string}} p */
    progress({ step, detail: text }) {
      const i = def.stages.findIndex(([key]) => key === step);
      if (i >= 0 && i >= current) current = i;
      paintSegments();
      if (text != null) detail.textContent = text;
    },
    endRun(ok) {
      stopTimer();
      if (ok) {
        progress.hidden = true;
      } else {
        paintSegments(true);
      }
      elapsed.textContent = fmtDur(Date.now() - t0, { precise: true });
    },
    hideProgress() {
      progress.hidden = true;
    },
    showError(message) {
      error.textContent = message;
      error.hidden = false;
    },
    clearError() {
      error.hidden = true;
    },
    /** Adds a result block, newest first. */
    addResult(node) {
      results.prepend(node);
    },
    /** Replaces all results. */
    setResults(nodes) {
      results.replaceChildren(...nodes);
    },
  };
}
