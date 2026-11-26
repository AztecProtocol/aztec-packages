// "But how?": one animated diagram of how Turbo proves an epoch. A transaction travels through
// the stages and lights each one. The copy below is a draft; edit it here.

const COPY = {
  index: '03',
  eyebrow: 'But how?',
  title: 'One program, <em>one proof.</em>',
  lede:
    'Turbo drops the rollup circuits and the AVM circuit. The protocol, written in Rust, is ' +
    'compiled to RISC-V and proven as an ordinary program. Everything is constrained. Follow a transaction through it.',
  stages: [
    {
      name: 'Wallet',
      sub: 'Chonk proof',
      caption: "Proves the transaction on the user's device with a Chonk client proof. Unchanged from today.",
    },
    {
      name: 'Sequencer',
      sub: 'AVM in Rust',
      caption: 'Orders and runs the transactions. Public calls execute on the AVM, now written in Rust.',
    },
    {
      name: 'Prover node',
      sub: 'epoch input',
      caption: "Builds the epoch's input: the transactions, their client proofs, the state they touch and the blobs.",
    },
    {
      name: 'Epoch program',
      sub: 'aztec-rs, Rust compiled to RISC-V',
      caption:
        'The protocol as one Rust program. It verifies every client proof, re-runs public execution, ' +
        'checks the blobs and updates the state trees.',
    },
    {
      name: 'ZisK zkVM',
      sub: 'proves it on a GPU',
      caption:
        'Proves the whole program on a GPU, then wraps that proof in a pilfflonk SNARK: 6.8 kB, the one proof L1 verifies.',
    },
    {
      name: 'L1',
      sub: 'verifier call',
      caption: 'One proof and one verifier call finalize the epoch. No rollup circuits, no AVM constraints.',
    },
  ],
  parts: [
    { name: 'Chonk verifier', sub: 'every client proof' },
    { name: 'AVM', sub: 're-runs public calls' },
    { name: 'Blobs', sub: 'checks the L1 data' },
    { name: 'State trees', sub: 'applies the changes' },
    { name: 'IPA claim', sub: 'fixed work, ~50M steps' },
  ],
  pill: 'One small proof',
  pillSub: 'wrap to pilfflonk (6.8 kB)',
  footnote: 'What remains is the Rust program, one proof and one verifier call.',
};

import { mountCost } from './cost.js';
import { esc, reducedMotion, sectionHead } from './shared/dom.js';

const NS = 'http://www.w3.org/2000/svg';
const DWELL = [1400, 1400, 1600, 4200, 1800, 2400];
const TRAVEL = [800, 800, 950, 700, 1300];
const PART_START = 0.1;
const PART_SLICE = 0.16;

const pad2 = (n) => String(n).padStart(2, '0');

/** Geometry for the horizontal (wide) or vertical (tall) diagram. Both share the frame's internals. */
function layout(kind) {
  const wide = kind === 'wide';
  const frame = wide ? { x: 585, y: 23, w: 430 } : { x: 2, y: 306, w: 356 };
  frame.h = 430;
  const box = { x: frame.x + 20, y: frame.y + 50, w: frame.w - 40, h: 286 };
  const gap = 14;
  const pw = (box.w - 40) / 2;
  const ph = 62;
  const gx = box.x + 13;
  const gy = box.y + 58;
  const parts = [
    { x: gx, y: gy },
    { x: gx + pw + gap, y: gy },
    { x: gx, y: gy + ph + gap },
    { x: gx + pw + gap, y: gy + ph + gap },
    { x: gx, y: gy + 2 * (ph + gap), w: 2 * pw + gap },
  ];
  const pill = { w: 200, h: 56 };
  pill.x = frame.x + frame.w / 2 - pill.w / 2;
  pill.y = box.y + box.h + 22;
  const grid = { cx: frame.x + frame.w / 2, cy: gy + ph + gap / 2 };
  const pillC = { x: pill.x + pill.w / 2, y: pill.y + pill.h / 2 };

  const pillA = { x: pill.x + pill.w - 18, y: pillC.y };
  // The dot rests at the epoch program's top-right corner, as on the other boxes.
  const boxA = { x: box.x + box.w - 26, y: box.y + 24 };

  let nodes;
  let anchors;
  let arrows;
  let tracks;
  let viewBox;
  if (wide) {
    const size = { w: 150, h: 110 };
    const ay = 207;
    nodes = [
      { stage: 0, x: 0, y: 183, ...size },
      { stage: 1, x: 195, y: 183, ...size },
      { stage: 2, x: 390, y: 183, ...size },
      { stage: 5, x: 1060, y: 183, w: 140, h: 110 },
    ];
    const ax = (n) => n.x + n.w - 26;
    anchors = [
      [ax(nodes[0]), ay],
      [ax(nodes[1]), ay],
      [ax(nodes[2]), ay],
      [boxA.x, boxA.y],
      [pillA.x, pillA.y],
      [ax(nodes[3]), ay],
    ];
    const exitX = 1038;
    arrows = [
      `M152 ${ay}H193`,
      `M347 ${ay}H388`,
      `M542 ${ay}H583`,
      `M${grid.cx} ${box.y + box.h}V${pill.y - 2}`,
      `M${pill.x + pill.w + 2} ${pillC.y}H${exitX}V${ay}H1058`,
    ];
    tracks = [
      `M${anchors[0][0]} ${ay}H${anchors[1][0]}`,
      `M${anchors[1][0]} ${ay}H${anchors[2][0]}`,
      `M${anchors[2][0]} ${ay}L${boxA.x} ${boxA.y}`,
      `M${boxA.x} ${boxA.y}L${pillA.x} ${pillA.y}`,
      `M${pillA.x} ${pillA.y}H${exitX}V${ay}H${anchors[5][0]}`,
    ];
    viewBox = '-2 0 1204 466';
  } else {
    const size = { w: 240, h: 64 };
    const ax = pillA.x;
    nodes = [
      { stage: 0, x: 62, y: 0, ...size },
      { stage: 1, x: 62, y: 102, ...size },
      { stage: 2, x: 62, y: 204, ...size },
      { stage: 5, x: 62, y: 762, ...size },
    ];
    anchors = [
      [ax, 32],
      [ax, 134],
      [ax, 236],
      [boxA.x, boxA.y],
      [pillA.x, pillA.y],
      [ax, 794],
    ];
    arrows = [
      `M${ax} 66V100`,
      `M${ax} 168V202`,
      `M${ax} 270V304`,
      `M${grid.cx} ${box.y + box.h}V${pill.y - 2}`,
      `M${ax} ${frame.y + frame.h + 2}V760`,
    ];
    tracks = [
      `M${ax} 32V134`,
      `M${ax} 134V236`,
      `M${ax} 236L${boxA.x} ${boxA.y}`,
      `M${boxA.x} ${boxA.y}L${pillA.x} ${pillA.y}`,
      `M${pillA.x} ${pillA.y}V794`,
    ];
    viewBox = '-2 -2 364 830';
  }
  return {
    kind,
    frame,
    box,
    parts,
    pw,
    ph,
    pill,
    nodes,
    anchors,
    arrows,
    tracks,
    viewBox,
  };
}

function nodeSvg(n, L) {
  const s = COPY.stages[n.stage];
  const wide = L.kind === 'wide';
  const text = wide
    ? `<text class="how-num" x="${n.x + 16}" y="${n.y + 27}">${pad2(n.stage + 1)}</text>
       <text class="how-name" x="${n.x + 16}" y="${n.y + 59}">${esc(s.name)}</text>
       <text class="how-sub" x="${n.x + 16}" y="${n.y + 84}">${esc(s.sub)}</text>`
    : `<text class="how-num" x="${n.x + 16}" y="${n.y + 38}">${pad2(n.stage + 1)}</text>
       <text class="how-name" x="${n.x + 48}" y="${n.y + 30}">${esc(s.name)}</text>
       <text class="how-sub" x="${n.x + 48}" y="${n.y + 51}">${esc(s.sub)}</text>`;
  return `<g class="how-stage" data-stage="${n.stage}">
    <rect class="how-shape" x="${n.x}" y="${n.y}" width="${n.w}" height="${n.h}" rx="14" ry="14"/>${text}
  </g>`;
}

function diagramSvg(L) {
  const { frame, box, parts, pill } = L;
  const markerDef = (id, cls) =>
    `<marker id="${id}" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="8" markerHeight="8" orient="auto">
       <path class="${cls}" d="M1 1L8 5L1 9" fill="none"/></marker>`;
  const arrows = L.arrows
    .map((d, i) => `<path class="how-arrow" data-seg="${i}" d="${d}" fill="none" marker-end="url(#how-head)"/>`)
    .join('');
  const tracks = L.tracks.map((d, i) => `<path class="how-track" data-seg="${i}" d="${d}" fill="none"/>`).join('');
  const partsSvg = parts
    .map(
      (p, i) => `<g class="how-part" data-part="${i}">
        <rect class="how-part-shape" x="${p.x}" y="${p.y}" width="${p.w ?? L.pw}" height="${L.ph}" rx="7" ry="7"/>
        <text class="how-part-name" x="${p.x + 12}" y="${p.y + 26}">${esc(COPY.parts[i].name)}</text>
        <text class="how-part-sub" x="${p.x + 12}" y="${p.y + 46}">${esc(COPY.parts[i].sub)}</text>
      </g>`,
    )
    .join('');
  const [zisk, program] = [COPY.stages[4], COPY.stages[3]];
  const [mx, my] = L.anchors[0];
  return `<svg class="how-svg" viewBox="${L.viewBox}" role="img" aria-labelledby="how-svg-title">
    <title id="how-svg-title">A transaction goes from the wallet to the sequencer, to the prover node, through the epoch program proven by the ZisK zkVM, and to one verifier call on L1.</title>
    <defs>${markerDef('how-head', 'how-head')}${markerDef('how-head-on', 'how-head is-on')}</defs>
    <g class="how-stage how-frame" data-stage="4">
      <rect class="how-frame-shape" x="${frame.x}" y="${frame.y}" width="${frame.w}" height="${frame.h}" rx="14" ry="14"/>
      <text class="how-num" x="${frame.x + 20}" y="${frame.y + 30}">05</text>
      <text class="how-name" x="${frame.x + 52}" y="${frame.y + 30}">${esc(zisk.name)}</text>
      <text class="how-sub how-frame-sub" x="${frame.x + frame.w - 20}" y="${frame.y + 30}" text-anchor="end">${esc(zisk.sub)}</text>
      <g class="how-stage" data-stage="3">
        <rect class="how-shape" x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" rx="10" ry="10"/>
        <text class="how-num" x="${box.x + 14}" y="${box.y + 26}">04</text>
        <text class="how-name how-name--sm" x="${box.x + 44}" y="${box.y + 27}">${esc(program.name)}</text>
        <text class="how-sub" x="${box.x + 14}" y="${box.y + 46}">${esc(program.sub)}</text>
        ${partsSvg}
      </g>
      <rect class="how-pill-shape" x="${pill.x}" y="${pill.y}" width="${pill.w}" height="${pill.h}" rx="${pill.h / 2}" ry="${pill.h / 2}"/>
      <text class="how-pill-text" x="${pill.x + pill.w / 2}" y="${pill.y + 24}" text-anchor="middle">${esc(COPY.pill)}</text>
      <text class="how-pill-sub" x="${pill.x + pill.w / 2}" y="${pill.y + 41}" text-anchor="middle">${esc(COPY.pillSub)}</text>
    </g>
    ${arrows}
    ${L.nodes.map((n) => nodeSvg(n, L)).join('')}
    ${tracks}
    <g class="how-tx" transform="translate(${mx} ${my})" opacity="0">
      <circle class="how-tx-halo" cx="0" cy="0" r="14"/>
      <circle class="how-tx-dot" cx="0" cy="0" r="7"/>
    </g>
  </svg>`;
}

const ease = (p) => (p < 0.5 ? 2 * p * p : 1 - Math.pow(-2 * p + 2, 2) / 2);

/** The timeline: dwell on stage i, travel to i + 1, ..., dwell on the last stage. */
function buildTimeline() {
  const steps = [];
  DWELL.forEach((dur, i) => {
    steps.push({ type: 'dwell', stage: i, dur });
    if (i < TRAVEL.length) steps.push({ type: 'travel', seg: i, dur: TRAVEL[i] });
  });
  return { steps, total: steps.reduce((a, s) => a + s.dur, 0) };
}

export function mount(el, ctx) {
  const timeline = buildTimeline();
  const steps = COPY.stages
    .map(
      (s, i) => `<li class="how-step" data-stage="${i}">
        <span class="how-step__num">${pad2(i + 1)}</span>
        <h3 class="how-step__name">${esc(s.name)}</h3>
        <p class="how-step__text">${esc(s.caption)}</p>
      </li>`,
    )
    .join('');
  el.innerHTML = `
    <div class="container how">
      ${sectionHead({ index: COPY.index, eyebrow: COPY.eyebrow, title: COPY.title, lede: COPY.lede }).outerHTML}
      <div class="how-body">
        <div class="how-diagram panel"></div>
        <ol class="how-steps">${steps}</ol>
      </div>
      <p class="how-foot">${esc(COPY.footnote)}</p>
      <div class="cost"></div>
    </div>`;

  const root = el.querySelector('.how');
  const diagram = el.querySelector('.how-diagram');
  const stepEls = [...el.querySelectorAll('.how-step')];
  const wideQuery = matchMedia('(min-width: 1100px)');

  let svg;
  let L;
  let tx;
  let tracks;
  let trackLen;
  let lastKey = '';
  let t = 0;
  let raf = 0;
  let visible = true;
  let reduce = reducedMotion();

  function render() {
    L = layout(wideQuery.matches ? 'wide' : 'tall');
    root.dataset.layout = L.kind;
    diagram.innerHTML = diagramSvg(L);
    svg = diagram.querySelector('svg');
    tx = svg.querySelector('.how-tx');
    tracks = [...svg.querySelectorAll('.how-track')];
    trackLen = tracks.map((p) => p.getTotalLength());
    lastKey = '';
    draw();
  }

  /** Marks one element and its caption: 'active' (the tx is here), 'done' (the tx has passed) or ''. */
  function setClass(node, state) {
    node.classList.toggle('is-active', state === 'active');
    node.classList.toggle('is-done', state === 'done');
  }

  function stateAt(time) {
    let rest = time;
    for (const s of timeline.steps) {
      if (rest < s.dur || s === timeline.steps[timeline.steps.length - 1]) {
        const p = Math.min(1, rest / s.dur);
        return s.type === 'dwell'
          ? { arrived: s.stage, dwelling: true, p, pos: L.anchors[s.stage] }
          : { arrived: s.seg, dwelling: false, p, seg: s.seg };
      }
      rest -= s.dur;
    }
    return null;
  }

  function stageState(st, i) {
    if (reduce) return 'active';
    if (i < st.arrived) return 'done';
    if (i === st.arrived) return st.dwelling ? 'active' : 'done';
    return '';
  }

  function partState(st, k) {
    if (reduce) return 'active';
    if (st.arrived > 3 || (st.arrived === 3 && !st.dwelling)) return 'done';
    if (st.arrived < 3) return '';
    const from = PART_START + PART_SLICE * k;
    if (st.p >= from + PART_SLICE) return 'done';
    return st.p >= from ? 'active' : '';
  }

  function draw() {
    const st = reduce ? { arrived: 5, dwelling: true, p: 1 } : stateAt(t);
    const stages = COPY.stages.map((_, i) => stageState(st, i));
    const parts = COPY.parts.map((_, k) => partState(st, k));
    const key = stages.join() + '|' + parts.join();
    if (key !== lastKey) {
      lastKey = key;
      svg.querySelectorAll('.how-stage').forEach((g) => setClass(g, stages[Number(g.dataset.stage)]));
      svg.querySelectorAll('.how-part').forEach((g) => setClass(g, parts[Number(g.dataset.part)]));
      svg.querySelectorAll('.how-pill-shape, .how-pill-text, .how-pill-sub').forEach((n) => setClass(n, stages[4]));
      svg.querySelectorAll('.how-arrow').forEach((a) => {
        const on = reduce || st.arrived > Number(a.dataset.seg) || st.arrived === 5;
        a.classList.toggle('is-done', on);
        a.setAttribute('marker-end', on ? 'url(#how-head-on)' : 'url(#how-head)');
      });
      stepEls.forEach((li, i) => setClass(li, stages[i]));
    }
    if (reduce) {
      tx.setAttribute('opacity', '0');
      return;
    }
    let x;
    let y;
    if (st.dwelling) {
      [x, y] = st.pos;
    } else {
      const track = tracks[st.seg];
      ({ x, y } = track.getPointAtLength(trackLen[st.seg] * ease(st.p)));
    }
    tx.setAttribute('transform', `translate(${x.toFixed(1)} ${y.toFixed(1)})`);
    tx.setAttribute('opacity', '1');
  }

  let last = 0;
  function frame(now) {
    raf = 0;
    if (!visible || document.hidden || reduce) return;
    t = (t + Math.min(100, now - last)) % timeline.total;
    last = now;
    draw();
    raf = requestAnimationFrame(frame);
  }
  function start() {
    if (raf || reduce || !visible || document.hidden) return;
    last = performance.now();
    raf = requestAnimationFrame(frame);
  }

  wideQuery.addEventListener('change', () => {
    render();
    start();
  });
  matchMedia('(prefers-reduced-motion: reduce)').addEventListener('change', () => {
    reduce = reducedMotion();
    lastKey = '';
    draw();
    start();
  });
  document.addEventListener('visibilitychange', start);
  new IntersectionObserver(
    ([entry]) => {
      visible = entry.isIntersecting;
      start();
    },
    { rootMargin: '100px' },
  ).observe(diagram);

  render();
  start();
  mountCost(el.querySelector('.cost'));
}
