// A simulated Aztec Turbo network (the `fast` profile) that emits the stream protocol's messages (aztec-turbo/PROTOCOL.md).
// Pure ES module, no DOM, no dependencies; also used by the telemetry provider's --mock mode.
//
// The simulation is a discrete-event queue on a simulated clock. At creation it simulates the last `historyEpochs`
// epochs instantly (no listeners yet), then follows the wall clock (scaled by `timeScale`) with a timer.
import { applyPatch, KINDS, epochOfSlot, slotStartMs, epochDeadlineMs } from './state.js';

/** The rollup address the mock reports; the mock wallet uses it as its network id. */
export const MOCK_ROLLUP = '0x5fbdb2315678afecb367f032d93f642f64180aa3';

/** The scenarios `createMockNetwork({ scenario })` and `network.setScenario` accept. */
export const SCENARIOS = ['missed-deadline', 'prune', 'long-proof', 'burst'];

const TIMING = { slotSec: 12, epochSlots: 6, l1SlotSec: 12, proofSubmissionEpochs: 1 };
const TICK_MS = 15000;
const MAX_TXS_PER_CHECKPOINT = 5;
const BURST_RATE = 2;
const BURST_MS = 20000;
const L1_BLOCK_BASE = 40;

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let x = a;
    x = Math.imul(x ^ (x >>> 15), x | 1);
    x ^= x + Math.imul(x ^ (x >>> 7), x | 61);
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * Creates a mock network.
 * @param {object} [opts]
 * @param {'real'|'fake'} [opts.mode] Proving timings and verifier: `real` (GPU proofs) or `fake` (emulator proofs).
 * @param {number} [opts.txRate] Mean tx arrivals per second (default 0.15).
 * @param {string|null} [opts.scenario] One of SCENARIOS, applied to every `scenarioEvery`-th epoch after creation.
 * @param {number} [opts.scenarioEvery] Default 3: the first epoch after creation, then every third.
 * @param {number} [opts.seed] PRNG seed (default 1).
 * @param {number} [opts.timeScale] Simulated seconds per real second (default 1).
 * @param {number} [opts.historyEpochs] Epochs of history simulated at creation (default 10).
 * @param {number} [opts.startEpoch] Epoch number the history starts at (default 140), so numbers look mature.
 * @param {() => number} [opts.now] Wall clock in ms (default Date.now).
 * @returns {{
 *   subscribe(cb: (msg: {event: 'snapshot'|'patch'|'tick', data: object}) => void): () => void,
 *   submitTx(hash: string): void, setTxRate(rate: number): void, setScenario(name: string|null): void,
 *   getState(): object, now(): number, config: object, timeScale: number, stop(): void }}
 */
export function createMockNetwork(opts = {}) {
  const mode = opts.mode === 'fake' ? 'fake' : 'real';
  const seed = opts.seed ?? 1;
  const timeScale = opts.timeScale ?? 1;
  const historyEpochs = opts.historyEpochs ?? 10;
  const startEpoch = opts.startEpoch ?? 140;
  const scenarioEvery = opts.scenarioEvery ?? 3;
  const wallNow = opts.now ?? Date.now;
  let txRate = opts.txRate ?? 0.15;
  let scenario = null;
  let scenarioSeq = { epoch: 0, burst: 0 };
  const rng = mulberry32(seed);

  const slotMs = TIMING.slotSec * 1000;
  const epochMs = slotMs * TIMING.epochSlots;
  const realStart = wallNow();
  const simStart = realStart;
  const simNow = () => simStart + (wallNow() - realStart) * timeScale;
  const genesisMs = Math.round(simStart - (startEpoch + historyEpochs + 0.37) * epochMs);
  const timing = { genesisMs, ...TIMING };
  const config = {
    network: { profile: 'fast', l1ChainId: 31337, rollup: MOCK_ROLLUP },
    timing,
    prover: { mode, hardware: '1× RTX 5090', verifier: mode === 'real' ? 'zisk' : 'mock' },
  };

  const uniform = (a, b) => a + (b - a) * rng();
  const gauss = () => (rng() + rng() + rng() + rng() - 2) * 1.2;
  const hex = (bytes) => '0x' + Array.from({ length: bytes }, () => Math.floor(rng() * 256).toString(16).padStart(2, '0')).join('');
  const l1BlockAt = (at) => L1_BLOCK_BASE + Math.floor((at - genesisMs) / (TIMING.l1SlotSec * 1000));
  const slotStart = (s) => slotStartMs(timing, s);

  const q = [];
  let qn = 0;
  let t = simStart;
  function schedule(at, fn) {
    at = Math.round(at);
    const ev = { at, n: qn++, fn };
    let lo = 0;
    let hi = q.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (q[mid].at < at || (q[mid].at === at && q[mid].n < ev.n)) lo = mid + 1;
      else hi = mid;
    }
    q.splice(lo, 0, ev);
  }
  function runUntil(limit) {
    while (q.length && q[0].at <= limit) {
      const ev = q.shift();
      t = ev.at;
      ev.fn();
      flush();
    }
  }

  const startSlotNumber = startEpoch * TIMING.epochSlots;
  const startCheckpoint = startSlotNumber - 3;
  const startBlock = Math.floor(startCheckpoint * 1.15);
  const startTip = { block: startBlock, checkpoint: startCheckpoint, slot: startSlotNumber - 1 };
  const tips = { proposed: { ...startTip }, checkpointed: { ...startTip }, proven: { ...startTip } };
  let state = {
    config,
    seq: 0,
    serverTime: simStart,
    tips: structuredClone(tips),
    tx: {},
    block: {},
    checkpoint: {},
    epoch: {},
    l1: {},
  };
  let ops = [];
  const emit = (kind, key, value) => ops.push({ kind, key: String(key), value: value == null ? null : structuredClone(value) });
  const emitTips = () => emit('tips', 'tips', tips);

  const listeners = new Set();
  const send = (event, data) => {
    for (const cb of [...listeners]) {
      try {
        cb({ event, data });
      } catch (err) {
        console.error('mock-network listener failed', err);
      }
    }
  };

  function flush() {
    if (!ops.length) return;
    const patchOps = ops;
    ops = [];
    const patch = { seq: state.seq + 1, serverTime: t, ops: patchOps };
    const next = applyPatch(state, patch);
    for (const kind of KINDS) {
      if (next[kind] === state[kind]) continue;
      const dropped = new Set(patchOps.filter((o) => o.kind === kind && o.value === null).map((o) => o.key));
      for (const key of Object.keys(state[kind])) {
        if (!(key in next[kind]) && !dropped.has(key)) patchOps.push({ kind, key, value: null });
      }
    }
    state = next;
    if (listeners.size) send('patch', patch);
  }

  const snapshotData = () => ({
    v: 1,
    seq: state.seq,
    serverTime: simNow(),
    config,
    state: { tips: state.tips, tx: state.tx, block: state.block, checkpoint: state.checkpoint, epoch: state.epoch, l1: state.l1 },
  });

  const txs = new Map();
  const cps = new Map();
  const epochs = new Map();
  let mempool = [];
  let live = false;

  function ensureEpoch(n) {
    let e = epochs.get(n);
    if (!e) {
      const phase = () => ({ start: null, end: null });
      e = {
        number: n,
        firstCheckpoint: null,
        lastCheckpoint: null,
        txCount: 0,
        status: 'collecting',
        phases: { inputs: phase(), proving: phase(), submitting: phase() },
        steps: null,
        inputBytes: null,
        l1: null,
        error: null,
      };
      epochs.set(n, e);
      emit('epoch', n, e);
    }
    return e;
  }

  function addTx(hash) {
    if (txs.has(hash)) return;
    const tx = { hash, receivedAt: t, block: null };
    txs.set(hash, tx);
    mempool.push(hash);
    emit('tx', hash, tx);
  }

  function newCheckpoint(slot) {
    const number = tips.proposed.checkpoint + 1;
    const cp = {
      e: { number, slot, firstBlock: tips.proposed.block + 1, lastBlock: tips.proposed.block + 1, txCount: 0, l1: null },
      epoch: epochOfSlot(timing, slot),
      txs: [],
      blocks: [],
      dead: false,
    };
    cps.set(number, cp);
    const at = Math.max(t + 1000, slotStart(slot + 1) + uniform(500, 3000));
    schedule(at, () => landCheckpoint(cp));
    return cp;
  }

  function buildBlock(slot, cp, withTx) {
    const hash = withTx ? mempool.shift() : null;
    if (!cp || cp.dead) cp = newCheckpoint(slot);
    const number = tips.proposed.block + 1;
    const txHashes = hash ? [hash] : [];
    cp.blocks.push(number);
    cp.e.lastBlock = number;
    if (cp.blocks.length === 1) cp.e.firstBlock = number;
    cp.e.txCount += txHashes.length;
    cp.txs.push(...txHashes);
    tips.proposed = { block: number, checkpoint: cp.e.number, slot };
    emit('block', number, { number, checkpoint: cp.e.number, slot, txHashes, builtAt: t });
    emit('checkpoint', cp.e.number, cp.e);
    for (const h of txHashes) {
      const tx = txs.get(h);
      tx.block = number;
      emit('tx', h, tx);
    }
    const e = ensureEpoch(cp.epoch);
    e.firstCheckpoint ??= cp.e.number;
    e.lastCheckpoint = cp.e.number;
    e.txCount += txHashes.length;
    emit('epoch', e.number, e);
    emitTips();
    return cp;
  }

  function startSlot(slot) {
    schedule(slotStart(slot + 1), () => startSlot(slot + 1));
    const epoch = epochOfSlot(timing, slot);
    ensureEpoch(epoch);
    if ((slot + 1) % TIMING.epochSlots === 0) schedule(slotStart(slot + 1) + 3200, () => closeEpoch(epoch));
    if (live && slot % TIMING.epochSlots === 0 && scenario === 'burst' && scenarioSeq.burst++ % scenarioEvery === 0) {
      burstUntil = t + BURST_MS;
      scheduleArrival();
      schedule(burstUntil, scheduleArrival);
    }
    let cp = null;
    for (let k = 0; k < 5; k++) {
      schedule(t + 500 + k * 1000, () => {
        const inCp = cp && !cp.dead ? cp.txs.length : 0;
        const room = inCp < MAX_TXS_PER_CHECKPOINT && mempool.length > 0;
        if (k > 0 && !room) return;
        cp = buildBlock(slot, cp, room);
      });
    }
  }

  function landCheckpoint(cp) {
    if (cp.dead) return;
    const gasUsed = Math.round(180000 + cp.e.txCount * rng() * 35000 + rng() * 40000);
    const txHash = hex(32);
    const l1 = { txHash, l1Block: l1BlockAt(t), gasUsed, at: t };
    cp.e.l1 = l1;
    emit('checkpoint', cp.e.number, cp.e);
    emit('l1', txHash, { kind: 'propose', ...l1, checkpoint: cp.e.number });
    tips.checkpointed = { block: cp.e.lastBlock, checkpoint: cp.e.number, slot: cp.e.slot };
    emitTips();
  }

  function takeEpochScenario() {
    if (!live || !scenario || scenario === 'burst') return null;
    return scenarioSeq.epoch++ % scenarioEvery === 0 ? scenario : null;
  }

  function closeEpoch(n) {
    const e = epochs.get(n);
    if (!e || e.status !== 'collecting') return;
    if (e.lastCheckpoint == null) {
      e.status = 'pruned';
      e.haltedAt = t;
      e.error = 'Every checkpoint of the epoch was pruned.';
      emit('epoch', n, e);
      return;
    }
    const sc = takeEpochScenario();
    e.status = 'inputs';
    e.phases.inputs.start = t;
    emit('epoch', n, e);
    const deadline = epochDeadlineMs(timing, n);
    schedule(deadline, () => missDeadline(n));
    const inputsMs = Math.min(1500, 50 + rng() * 500 + e.txCount * 40);
    schedule(t + inputsMs, () => startProving(n, sc));
  }

  function startProving(n, sc) {
    const e = epochs.get(n);
    if (!e || e.status !== 'inputs') return;
    e.status = 'proving';
    e.phases.inputs.end = t;
    e.phases.proving.start = t;
    e.inputBytes = Math.round(48000 + e.txCount * 210000 * uniform(0.9, 1.1));
    emit('epoch', n, e);
    const window = epochDeadlineMs(timing, n) - t;
    let dur =
      mode === 'real'
        ? Math.min(55, Math.max(22, 25 + 0.4 * e.txCount + gauss() * 2.5)) * 1000
        : Math.max(1000, (1.5 + 1.3 * e.txCount + gauss() * 0.3) * 1000);
    if (sc === 'long-proof') dur = Math.max(dur, window - 15000);
    if (sc === 'missed-deadline') dur = window + 20000;
    const steps = Math.round((3.2e6 + 12.5e6 * e.txCount) * uniform(0.98, 1.02));
    schedule(t + Math.min(dur * 0.15, 5000), () => {
      if (e.status !== 'proving') return;
      e.steps = steps;
      emit('epoch', n, e);
    });
    if (sc === 'prune') schedule(t + dur * 0.4, () => pruneEpoch(n));
    schedule(t + dur, () => proved(n));
  }

  function proved(n) {
    const e = epochs.get(n);
    if (!e || e.status !== 'proving') return;
    e.status = 'proved';
    e.phases.proving.end = t;
    e.phases.submitting.start = t;
    e.steps ??= Math.round(3.2e6 + 12.5e6 * e.txCount);
    emit('epoch', n, e);
    schedule(t + uniform(10500, 13500), () => verified(n));
  }

  function verified(n) {
    const e = epochs.get(n);
    if (!e || e.status !== 'proved') return;
    const cp = cps.get(e.lastCheckpoint);
    e.status = 'verified';
    e.phases.submitting.end = t;
    // 420K to 460K was measured per proof with the mock verifier; the real verifier adds about 357K (its
    // execution plus the non-zero proof's calldata), so the real range is an estimate until a run measures it.
    const gasUsed = Math.round(config.prover.verifier === 'mock' ? uniform(420000, 460000) : uniform(780000, 820000));
    const txHash = hex(32);
    e.l1 = { txHash, l1Block: l1BlockAt(t), gasUsed, at: t };
    emit('epoch', n, e);
    emit('l1', txHash, { kind: 'proof', ...e.l1, epoch: n });
    if (cp) {
      tips.proven = { block: cp.e.lastBlock, checkpoint: cp.e.number, slot: cp.e.slot };
      emitTips();
    }
    const horizon = tips.proven.checkpoint - 3;
    for (const [num, c] of cps) {
      if (num > horizon) continue;
      for (const h of c.txs) txs.delete(h);
      cps.delete(num);
    }
    for (const [num, old] of epochs) if (num < n - 4 && ['verified', 'failed', 'pruned'].includes(old.status)) epochs.delete(num);
  }

  function missDeadline(n) {
    const e = epochs.get(n);
    if (!e || ['verified', 'failed', 'pruned'].includes(e.status)) return;
    e.status = 'failed';
    e.haltedAt = t;
    e.error = 'The proof did not land on L1 before the submission deadline.';
    emit('epoch', n, e);
    rollback();
  }

  function pruneEpoch(n) {
    const e = epochs.get(n);
    if (!e || e.status !== 'proving') return;
    e.status = 'pruned';
    e.haltedAt = t;
    e.error = 'The chain was pruned before the proof landed.';
    emit('epoch', n, e);
    rollback();
  }

  function rollback() {
    const provenCp = tips.proven.checkpoint;
    for (const [num, cp] of [...cps]) {
      if (num <= provenCp) continue;
      cp.dead = true;
      for (const b of cp.blocks) emit('block', b, null);
      emit('checkpoint', num, null);
      for (const h of cp.txs) {
        const tx = txs.get(h);
        tx.block = null;
        emit('tx', h, tx);
        mempool.push(h);
      }
      cps.delete(num);
    }
    mempool.sort((a, b) => txs.get(a).receivedAt - txs.get(b).receivedAt);
    tips.proposed = { ...tips.proven };
    tips.checkpointed = { ...tips.proven };
    emitTips();
    for (const e of epochs.values()) {
      if (e.status === 'collecting') {
        e.firstCheckpoint = null;
        e.lastCheckpoint = null;
        e.txCount = 0;
        emit('epoch', e.number, e);
      } else if (['inputs', 'proving', 'proved'].includes(e.status)) {
        e.status = 'pruned';
        e.haltedAt = t;
        e.error = 'The chain was pruned before the proof landed.';
        emit('epoch', e.number, e);
      }
    }
  }

  let arrivalGen = 0;
  let burstUntil = 0;
  const currentRate = () => (t < burstUntil ? BURST_RATE : txRate);
  function scheduleArrival() {
    const gen = ++arrivalGen;
    const rate = currentRate();
    if (rate <= 0) return;
    schedule(t + (-Math.log(1 - rng()) / rate) * 1000, () => {
      if (gen !== arrivalGen) return;
      addTx(hex(32));
      scheduleArrival();
    });
  }

  function tick() {
    schedule(t + TICK_MS, tick);
    if (listeners.size) send('tick', { serverTime: t });
  }

  t = slotStart(startSlotNumber);
  startSlot(startSlotNumber);
  scheduleArrival();
  schedule(simStart + TICK_MS, tick);
  runUntil(simStart);
  flush();
  live = true;
  if (opts.scenario) {
    if (!SCENARIOS.includes(opts.scenario)) throw new Error(`Unknown scenario ${opts.scenario}.`);
    scenario = opts.scenario;
  }

  let timer = null;
  let stopped = false;
  function pump() {
    clearTimeout(timer);
    if (stopped) return;
    runUntil(simNow());
    arm();
  }
  function arm() {
    clearTimeout(timer);
    if (stopped || !q.length) return;
    timer = setTimeout(pump, Math.max(1, Math.min(2000, (q[0].at - simNow()) / timeScale)));
  }
  function act(fn) {
    runUntil(simNow());
    t = Math.max(t, Math.round(simNow()));
    fn();
    flush();
    arm();
  }
  arm();

  return {
    config,
    timeScale,
    subscribe(cb) {
      listeners.add(cb);
      try {
        cb({ event: 'snapshot', data: snapshotData() });
      } catch (err) {
        console.error('mock-network listener failed', err);
      }
      return () => listeners.delete(cb);
    },
    submitTx(hash) {
      const h = String(hash).toLowerCase();
      if (!/^0x[0-9a-f]{64}$/.test(h)) throw new Error('A transaction hash is 0x followed by 64 hex digits.');
      if (!stopped) act(() => addTx(h));
    },
    setTxRate(rate) {
      txRate = Math.max(0, Number(rate) || 0);
      act(scheduleArrival);
    },
    setScenario(name) {
      if (name != null && !SCENARIOS.includes(name)) throw new Error(`Unknown scenario ${name}.`);
      scenario = name ?? null;
      scenarioSeq = { epoch: 0, burst: 0 };
    },
    getState: () => state,
    now: simNow,
    stop() {
      stopped = true;
      clearTimeout(timer);
      listeners.clear();
    },
  };
}
