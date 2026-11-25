import { reducedMotion, sectionHead } from './shared/dom.js';

const LEDE = 'The changes were not just vibe-coded. Human-assisted decisions were made. For example:';

const SIGNATURE = 'Joe Andrews';
const SIGNATURE_FONT = "60px 'Mrs Saint Delafield'";
const SIGN_MS = 1900;
// The pen's pace as [time, reveal] fractions: "Joe", a lift of the pen, then "Andrews".
const PEN = [
  [0, 0],
  [0.3, 0.31],
  [0.42, 0.34],
  [1, 1],
];

const PAYWALLED = [
  [
    'Lorem ipsum dolor sit amet.',
    'Consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat, duis aute irure dolor in reprehenderit in voluptate velit esse.',
  ],
  [
    'Excepteur sint occaecat cupidatat.',
    'Non proident, sunt in culpa qui officia deserunt mollit anim id est laborum. Sed ut perspiciatis unde omnis iste natus error sit voluptatem accusantium doloremque laudantium, totam rem aperiam, eaque ipsa quae ab illo inventore veritatis et quasi architecto beatae vitae.',
  ],
  [
    'Nemo enim ipsam voluptatem.',
    'Quia voluptas sit aspernatur aut odit aut fugit, sed quia consequuntur magni dolores eos qui ratione voluptatem sequi nesciunt. Neque porro quisquam est, qui dolorem ipsum quia dolor sit amet, consectetur, adipisci velit, sed quia non numquam eius modi tempora incidunt.',
  ],
];

/** Maps elapsed time (0..1) to how much of the signature is inked (0..1), following PEN with a soft ease per stroke. */
function penReveal(t) {
  for (let i = 1; i < PEN.length; i++) {
    const [t1, r1] = PEN[i];
    const [t0, r0] = PEN[i - 1];
    if (t <= t1) {
      const u = (t - t0) / (t1 - t0);
      return r0 + (r1 - r0) * (u * u * (3 - 2 * u));
    }
  }
  return 1;
}

/**
 * @param {HTMLElement} el the <section id="changes"> element.
 * @param {object} ctx { config, source, createWallet, myTxs, claims }
 */
export function mount(el, ctx) {
  el.innerHTML = `
    <div class="container changes">
      <div class="changes__head"></div>
      <div class="changes__body">
        <ul class="changes__paywalled" aria-hidden="true">
          ${PAYWALLED.map(([lead, text]) => `<li><strong>${lead}</strong> ${text}</li>`).join('')}
        </ul>
        <div class="resolution">
          <p class="resolution__ask">Want to see the protocol changes and source? <em>Sign here!</em></p>
          <div class="resolution__doc">
            <p class="resolution__lead">By the powers granted to me by the board of directors, I authorize Facundo to:</p>
            <ol class="resolution__terms">
              <li>take 5 extra vacation days;</li>
              <li>expense the ~$20 GPU experimentation costs;</li>
              <li>work the following months to productionize this idea.</li>
            </ol>
            <div class="resolution__sign">
              <div class="signature"><span class="signature__ink" data-signature></span></div>
              <div class="resolution__action" aria-live="polite">
                <button type="button" class="btn btn--primary" data-sign>Sign</button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>`;
  el.querySelector('.changes__head').replaceWith(
    sectionHead({ index: '04', eyebrow: 'What had to change?', title: 'What had to <em>change.</em>', lede: LEDE }),
  );

  document.fonts?.load(SIGNATURE_FONT, SIGNATURE).catch(() => {});

  const button = el.querySelector('[data-sign]');
  const ink = el.querySelector('[data-signature]');
  const action = el.querySelector('.resolution__action');

  const stamp = () => {
    const mark = Object.assign(document.createElement('p'), {
      className: 'resolution__stamp',
      textContent: 'Thank you!',
    });
    action.replaceChildren(mark);
    if (!reducedMotion() && typeof mark.animate === 'function') {
      mark.animate(
        [
          { opacity: 0, transform: 'rotate(-7deg) scale(1.7)' },
          { opacity: 1, transform: 'rotate(-7deg) scale(0.94)', offset: 0.7 },
          { opacity: 1, transform: 'rotate(-7deg) scale(1)' },
        ],
        { duration: 320, easing: 'cubic-bezier(0.3, 0, 0.2, 1)' },
      );
    }
  };

  button.addEventListener('click', async () => {
    button.disabled = true;
    await document.fonts?.load(SIGNATURE_FONT, SIGNATURE).catch(() => {});
    ink.textContent = SIGNATURE;
    ink.setAttribute('role', 'img');
    ink.setAttribute('aria-label', `Signed: ${SIGNATURE}`);
    if (reducedMotion()) {
      ink.style.setProperty('--ink', '110%');
      stamp();
      return;
    }
    const start = performance.now();
    const frame = (now) => {
      const t = Math.min((now - start) / SIGN_MS, 1);
      ink.style.setProperty('--ink', `${(penReveal(t) * 110).toFixed(2)}%`);
      if (t < 1) requestAnimationFrame(frame);
      else setTimeout(stamp, 250);
    };
    requestAnimationFrame(frame);
  });
}
