import { diffTreeSection } from './changes/diff-tree.js';
import { animate, esc, reducedMotion, sectionHead, tween } from './shared/dom.js';

const LEDE =
  'The changes were not just vibe-coded. Human-assisted decisions were made. The idea was to keep the changes minimal, but this architecture opens up the doors for bigger redesigns. In short: keccak, sha, and batching things become cheap; poseidon is expensive. Some of the most impactful changes made were:';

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
const STAMP_HOLD_MS = 700;
const UNVEIL_MS = 640;
const ENTRY_MS = 640;
const ENTRY_STAGGER_MS = 70;

/** How many entries show, blurred, before the signature. */
const TEASER = 3;

// Ordered by impact.
const CHANGES = [
  [
    'One epoch program instead of the rollup circuits.',
    'The tx base, block root, checkpoint root, root rollup and parity circuits are gone. A single Rust program, proven in the ZisK zkVM, checks the whole epoch, and L1 verifies one proof of it.',
  ],
  [
    'Chonk proofs are verified directly, with no tx base proofs.',
    'Each transaction used to need a tx base proof, a circuit of about 1.5M gates that verified its Chonk proof and took about 8 s on a 32-CPU machine. The epoch program verifies the Chonk proof itself, which at 1 TPS removes the work of about eight such machines.',
  ],
  [
    'No AVM circuit: public functions are re-executed in Rust.',
    'The AVM circuit, its trace generation and its proofs are removed. The epoch program runs each public transaction through a Rust AVM simulator, and a token transfer costs about a fifth of what verifying its client proof does.',
  ],
  [
    'The Chonk transcript uses SHA-256 instead of Poseidon2.',
    'No circuit verifies the final Chonk proof any more, so its Fiat–Shamir hash can be one the zkVM accelerates. Verifying a proof became 4 to 7 times cheaper and the epoch about half as expensive. Client proving time, proof size and verification keys did not change.',
  ],
  [
    'World state as partial trees, each path checked once.',
    "The AVM proved every tree read and write with its own 40-level path, and the rollup circuits did the same for each transaction's insertions. The epoch program loads only the nodes the epoch touches, checks each path once against the epoch's start roots, updates the trees in memory and recomputes each root once per block. That needs a fifth of the hashing or less.",
  ],
  [
    'The tx hash is SHA-256.',
    "It used to be Poseidon2 over the kernel's 1,300 to 2,800 public inputs, which was more than two thirds of the epoch's cost. Hashing them with SHA-256 cut the epoch's cost by 68%, and the node and the client compute the same hash.",
  ],
  [
    "An epoch's IPA claims are folded into one.",
    "Each Chonk proof ends in an IPA claim whose check needs an MSM over 32,768 points. The epoch program folds all the claims into one, which the prover node proves natively, so that MSM runs once per epoch and each claim costs about a sixth of what batch verification would. The ECCVM's Grumpkin MSMs join the same fold, which took another 23% off the epoch.",
  ],
  [
    'One pairing check per epoch.',
    'Every Chonk proof ends in a pairing check. The epoch program combines them into a single pairing for the whole epoch. Without this, each transaction would pay for its own pairing, which costs more than the rest of its proof verification.',
  ],
  [
    'The prover node computes, the zkVM checks (hint generation; in rust).',
    "The prover node computes field inverses, MSM slopes, the folded IPA proof, KZG proofs and tree witnesses natively; the zkVM only checks them. An inverse takes tens of thousands of steps to compute and one multiplication to check. The node builds the epoch's input as checkpoints land on L1, so proving can start seconds after the last one.",
  ],
  [
    'L1 checks one digest and one blob opening.',
    "L1 rebuilds the epoch program's output from its own state and hashes it with Keccak. That hash is the only public input to the ZisK zkVM verifier, which costs about 280k gas. Finalizing an epoch drops from about 2.6M gas to 0.8M.",
  ],
  [
    'Blobs: a SHA-256 data chain and one KZG opening per epoch.',
    "Based on Mike's new design. The Poseidon2 sponge over the blob fields, which the circuits absorbed twice, is replaced by a hash chain that is about 30 times cheaper. The blobs are evaluated with the zkVM's BLS12-381 precompiles, and the whole epoch folds into one KZG opening that L1 checks with a single point-evaluation call.",
  ],
  [
    'Bytecode commitments are SHA-256.',
    "A class's public bytecode commitment is the SHA-256 of its bytecode, and its class log commits to the payload by that digest. The class registry no longer hashes bytecode in its circuit, which drops from 138k to 5k gates on the client. The epoch program checks every class, contract address and class update it uses, once per epoch, and hashing even the largest bytecode costs about 80 times less than with Poseidon2.",
  ],
  [
    'Headers with no hints.',
    "The epoch program computes every header field itself: the tx effects tree (now with SHA-256 per-category hashes, 69% cheaper), the out hash and the inbox rolling hash. It also enforces the tx base's validity rules and the rollup circuits' limits, so no header field is taken on trust.",
  ],
  ['And more...', ''],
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

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Inks the signature at the pen's pace; resolves when it is written. */
function writeSignature(ink) {
  return new Promise((resolve) => {
    const start = performance.now();
    const frame = (now) => {
      const t = Math.min((now - start) / SIGN_MS, 1);
      ink.style.setProperty('--ink', `${(penReveal(t) * 110).toFixed(2)}%`);
      if (t < 1) requestAnimationFrame(frame);
      else resolve();
    };
    requestAnimationFrame(frame);
  });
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
        <ol class="changes__list is-veiled" aria-hidden="true">
          ${CHANGES.map(
            ([lead, text], i) =>
              `<li${i >= TEASER ? ' hidden' : ''}><p><strong>${esc(lead)}</strong> ${esc(text)}</p></li>`,
          ).join('')}
        </ol>
        <div class="resolution">
          <p class="resolution__ask">Want to see the protocol changes and source? <em>Sign here!</em></p>
          <div class="resolution__doc">
            <p class="resolution__lead">By the powers granted to me by the board of directors, I authorize Facundo to:</p>
            <ol class="resolution__terms">
              <li>take 5 extra vacation days;</li>
              <li>expense the ~$30 GPU experimentation costs;</li>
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
    sectionHead({ index: '04', eyebrow: 'What changed', title: 'What <em>changed.</em>', lede: LEDE }),
  );

  document.fonts?.load(SIGNATURE_FONT, SIGNATURE).catch(() => {});

  const button = el.querySelector('[data-sign]');
  const ink = el.querySelector('[data-signature]');
  const action = el.querySelector('.resolution__action');
  const resolution = el.querySelector('.resolution');
  const list = el.querySelector('.changes__list');
  el.querySelector('.changes').append(diffTreeSection());

  /** Puts the "Thank you!" stamp where the button was; resolves when it has landed. */
  const stamp = async () => {
    const mark = Object.assign(document.createElement('p'), {
      className: 'resolution__stamp',
      textContent: 'Thank you!',
    });
    action.replaceChildren(mark);
    if (!reducedMotion() && typeof mark.animate === 'function') {
      await mark
        .animate(
          [
            { opacity: 0, transform: 'rotate(-7deg) scale(1.7)' },
            { opacity: 1, transform: 'rotate(-7deg) scale(0.94)', offset: 0.7 },
            { opacity: 1, transform: 'rotate(-7deg) scale(1)' },
          ],
          { duration: 320, easing: 'cubic-bezier(0.3, 0, 0.2, 1)' },
        )
        .finished.catch(() => {});
    }
  };

  const unveil = () => {
    list.classList.remove('is-veiled');
    list.style.removeProperty('--veil');
    list.removeAttribute('aria-hidden');
    list.tabIndex = -1;
  };

  /** Fades the card away while the teaser comes into focus, then brings in the rest of the list. */
  const reveal = async () => {
    const hadFocus = resolution.contains(document.activeElement) || document.activeElement === document.body;
    const rest = [...list.children].slice(TEASER);
    if (reducedMotion() || typeof resolution.animate !== 'function') {
      resolution.hidden = true;
      unveil();
      for (const li of rest) li.hidden = false;
    } else {
      const fade = resolution.animate([{ opacity: 1 }, { opacity: 0, transform: 'translateY(12px) scale(0.985)' }], {
        duration: UNVEIL_MS,
        easing: 'cubic-bezier(0.65, 0, 0.35, 1)',
        fill: 'forwards',
      });
      const lift = new Promise((resolve) =>
        tween({
          from: 1,
          to: 0,
          duration: UNVEIL_MS,
          onFrame: (veil) => {
            list.style.setProperty('--veil', veil.toFixed(3));
            if (veil === 0) resolve();
          },
        }),
      );
      await Promise.all([fade.finished.catch(() => {}), lift]);
      resolution.hidden = true;
      unveil();
      rest.forEach((li, i) => {
        li.hidden = false;
        animate(
          li,
          [
            { opacity: 0, transform: 'translateY(10px)' },
            { opacity: 1, transform: 'none' },
          ],
          {
            duration: ENTRY_MS,
            delay: i * ENTRY_STAGGER_MS,
          },
        );
      });
    }
    if (hadFocus) list.focus({ preventScroll: true });
  };

  button.addEventListener('click', async () => {
    button.disabled = true;
    await document.fonts?.load(SIGNATURE_FONT, SIGNATURE).catch(() => {});
    ink.textContent = SIGNATURE;
    ink.setAttribute('role', 'img');
    ink.setAttribute('aria-label', `Signed: ${SIGNATURE}`);
    if (reducedMotion()) {
      ink.style.setProperty('--ink', '110%');
    } else {
      await writeSignature(ink);
      await sleep(250);
    }
    await stamp();
    await sleep(STAMP_HOLD_MS);
    await reveal();
  });
}
