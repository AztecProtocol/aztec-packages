// Checks for the stream state reducer, the mock network, the sources, the mock wallet and the tx store.
// Run: node aztec-turbo/web/lib/test/check-state.mjs
import assert from 'node:assert/strict';
import {
  emptyState, applySnapshot, applyPatch, txStatus, currentSlot, epochOfSlot, slotStartMs, epochDeadlineMs, recent, CAPS,
} from '../state.js';
import { createMockNetwork, SCENARIOS } from '../mock-network.js';
import { createMockSource } from '../source-mock.js';
import { createLiveSource } from '../source-live.js';
import { createPollSource } from '../source-poll.js';
import { createTurboWallet } from '../wallet-mock.js';
import { createMyTxs } from '../mytxs.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const summary = [];
const hash = (n) => '0x' + n.toString(16).padStart(64, '0');

// 1. The reducer on a hand-written sequence.
{
  const timing = { genesisMs: 1_000_000, slotSec: 12, epochSlots: 6, l1SlotSec: 12, proofSubmissionEpochs: 1 };
  const tip = (block, checkpoint, slot) => ({ block, checkpoint, slot });
  const snapshot = {
    v: 1, seq: 10, serverTime: 1_000_500, config: { timing },
    state: {
      tips: { proposed: tip(2, 2, 2), checkpointed: tip(1, 1, 1), proven: tip(0, 0, 0) },
      tx: { [hash(1)]: { hash: hash(1), receivedAt: 1_001_000, block: null } },
      block: { 1: { number: 1, checkpoint: 1, slot: 1, txHashes: [], builtAt: 1 }, 2: { number: 2, checkpoint: 2, slot: 2, txHashes: [], builtAt: 2 } },
      checkpoint: { 1: { number: 1, slot: 1, firstBlock: 1, lastBlock: 1, txCount: 0, l1: null } },
      epoch: {}, l1: {},
    },
  };
  let s = applySnapshot(emptyState(), snapshot);
  assert.equal(s.seq, 10);
  assert.equal(s.config.timing, timing);
  assert.equal(txStatus(s, hash(1)), 'pending');
  assert.equal(txStatus(s, hash(9)), null);

  const epochBase = {
    number: 0, firstCheckpoint: 1, lastCheckpoint: 6, txCount: 1, status: 'collecting',
    phases: { inputs: { start: null, end: null }, proving: { start: null, end: null }, submitting: { start: null, end: null } },
    steps: null, inputBytes: null, l1: null, error: null,
  };
  let seq = 10;
  const patch = (...ops) => ({ seq: ++seq, serverTime: 1_000_600 + seq, ops });
  const set = (kind, key, value) => ({ kind, key: String(key), value });

  // a tx goes pending -> proposed -> checkpointed -> proven
  const p1 = patch(set('tx', hash(1), { hash: hash(1), receivedAt: 1_001_000, block: 3 }), set('block', 3, { number: 3, checkpoint: 3, slot: 3, txHashes: [hash(1)], builtAt: 3 }), set('tips', 'tips', { proposed: tip(3, 3, 3), checkpointed: tip(1, 1, 1), proven: tip(0, 0, 0) }));
  const s1 = applyPatch(s, p1);
  assert.notEqual(s1, s);
  assert.equal(s.tx[hash(1)].block, null, 'the previous state is not mutated');
  assert.equal(txStatus(s1, hash(1)), 'proposed');
  assert.equal(s1.epoch, s.epoch, 'untouched kinds keep their reference');
  assert.notEqual(s1.tx, s.tx);
  const s1b = applyPatch(s1, p1);
  assert.equal(s1b, s1, 'a patch applied twice changes nothing');

  s = applyPatch(s1, patch(set('tips', 'tips', { proposed: tip(3, 3, 3), checkpointed: tip(3, 3, 3), proven: tip(0, 0, 0) })));
  assert.equal(txStatus(s, hash(1)), 'checkpointed');
  s = applyPatch(s, patch(set('tips', 'tips', { proposed: tip(3, 3, 3), checkpointed: tip(3, 3, 3), proven: tip(3, 3, 3) })));
  assert.equal(txStatus(s, hash(1)), 'proven');

  // one epoch through every status
  const walk = [
    ['collecting', {}],
    ['inputs', { phases: { ...epochBase.phases, inputs: { start: 10, end: null } } }],
    ['proving', { inputBytes: 5000, phases: { ...epochBase.phases, inputs: { start: 10, end: 11 }, proving: { start: 11, end: null } } }],
    ['proved', { steps: 3_200_000, phases: { ...epochBase.phases, inputs: { start: 10, end: 11 }, proving: { start: 11, end: 40 }, submitting: { start: 40, end: null } } }],
    ['verified', { steps: 3_200_000, l1: { txHash: hash(77), l1Block: 5, gasUsed: 300000, at: 52 } }],
  ];
  const seen = [];
  for (const [status, extra] of walk) {
    s = applyPatch(s, patch(set('epoch', 0, { ...epochBase, ...extra, status })));
    seen.push(s.epoch[0].status);
  }
  assert.deepEqual(seen, ['collecting', 'inputs', 'proving', 'proved', 'verified']);

  // add and drop entities
  s = applyPatch(s, patch(set('l1', hash(77), { kind: 'proof', txHash: hash(77), l1Block: 5, gasUsed: 300000, at: 52, epoch: 0 })));
  assert.ok(s.l1[hash(77)]);
  const dropPatch = patch(set('l1', hash(77), null), set('block', 1, null), set('tx', hash(99), null));
  s = applyPatch(s, dropPatch);
  assert.equal(s.l1[hash(77)], undefined);
  assert.equal(s.block[1], undefined);
  assert.equal(applyPatch(s, dropPatch), s);

  // caps drop the oldest
  const many = [];
  for (let i = 0; i < CAPS.epoch + 5; i++) many.push(set('epoch', i, { ...epochBase, number: i }));
  s = applyPatch(s, patch(...many));
  assert.equal(Object.keys(s.epoch).length, CAPS.epoch);
  assert.deepEqual(recent(s, 'epoch', 2).map((e) => e.number), [CAPS.epoch + 4, CAPS.epoch + 3]);

  // a stale seq is ignored; a replay of a patch without seq is still harmless
  const stale = { seq: 3, ops: [set('epoch', 1000, { ...epochBase, number: 1000 })] };
  assert.equal(applyPatch(s, stale), s);

  // timing helpers
  assert.equal(slotStartMs(timing, 2), 1_024_000);
  assert.equal(currentSlot(timing, 1_024_001), 2);
  assert.equal(currentSlot(timing, 5), 0);
  assert.equal(epochOfSlot(timing, 11), 1);
  assert.equal(epochDeadlineMs(timing, 0), 1_000_000 + 2 * 72_000 - 12_000);
  assert.equal(currentSlot({ timing }, 1_024_001), 2);
  summary.push('reducer: ok');
}

// 2 and 3. The mock network.
const RANK = { collecting: 0, inputs: 1, proving: 2, proved: 3, verified: 4 };
const TERMINAL = new Set(['verified', 'failed', 'pruned']);

/** Runs a network for `simMs` simulated ms, checking every message; returns what it observed. */
async function observe({ simMs, timeScale = 400, submit = false, ...opts }) {
  const net = createMockNetwork({ timeScale, ...opts });
  const obs = { net, messages: 0, patches: 0, ticks: 0, rollbacks: 0, maxPending: 0, statuses: new Map(), errors: new Map(), proofMs: [], submitted: null, txStates: [] };
  let mirror = null;
  let rank = new Map();
  let lastSeq = null;
  const check = (msg, cond) => assert.ok(cond, `${msg} (message #${obs.messages})`);
  const verify = (state) => {
    const { proposed, checkpointed, proven } = state.tips;
    for (const f of ['block', 'checkpoint', 'slot']) {
      check(`tips order on ${f}`, proven[f] <= checkpointed[f] && checkpointed[f] <= proposed[f]);
    }
    const pending = Object.values(state.tx).filter((t) => t.block == null).length;
    obs.maxPending = Math.max(obs.maxPending, pending);
  };
  let prevTips = null;
  const unsubscribe = net.subscribe(({ event, data }) => {
    obs.messages++;
    if (event === 'snapshot') {
      mirror = applySnapshot(emptyState(), data);
      lastSeq = data.seq;
      obs.initial = mirror;
    } else if (event === 'patch') {
      obs.patches++;
      check('seq is consecutive', data.seq === lastSeq + 1);
      lastSeq = data.seq;
      const next = applyPatch(mirror, data);
      check('a patch changes the state', next !== mirror);
      check('applying a patch twice changes nothing', applyPatch(next, data) === next);
      mirror = next;
    } else if (event === 'tick') {
      obs.ticks++;
      check('tick has a time', typeof data.serverTime === 'number');
      return;
    } else {
      assert.fail(`unknown event ${event}`);
    }
    verify(mirror);
    if (prevTips) {
      check('proven tip never goes backwards', mirror.tips.proven.checkpoint >= prevTips.proven.checkpoint);
      const back = mirror.tips.proposed.checkpoint < prevTips.proposed.checkpoint || mirror.tips.checkpointed.checkpoint < prevTips.checkpointed.checkpoint;
      if (back) {
        obs.rollbacks++;
        check('a rollback goes back to the proven tip', mirror.tips.proposed.checkpoint === mirror.tips.proven.checkpoint && mirror.tips.checkpointed.checkpoint === mirror.tips.proven.checkpoint);
      }
    }
    prevTips = mirror.tips;
    for (const e of Object.values(mirror.epoch)) {
      const before = obs.statuses.get(e.number);
      if (before === e.status) continue;
      if (before !== undefined) {
        check(`epoch ${e.number} leaves terminal status ${before}`, !TERMINAL.has(before));
        if (e.status in RANK && before in RANK) check(`epoch ${e.number} moves forward (${before} -> ${e.status})`, RANK[e.status] > RANK[before]);
        if (e.status === 'collecting') check('epoch back to collecting', false);
      }
      obs.statuses.set(e.number, e.status);
      if (e.error) obs.errors.set(e.number, e.error);
      if (e.status === 'verified') {
        check('verified epoch has an l1 landing and steps', e.l1 && e.l1.gasUsed > 0 && e.steps > 0);
        obs.proofMs.push(e.phases.proving.end - e.phases.proving.start);
      }
    }
    if (submit && obs.submitted) obs.txStates.push(txStatus(mirror, obs.submitted));
  });
  const first = obs.initial;
  assert.ok(first, 'a snapshot arrives on subscribe');
  assert.ok(Object.keys(first.epoch).length >= 10, 'the history holds about 10 epochs');
  assert.ok(Object.values(first.epoch).filter((e) => e.status === 'verified').length >= 9, 'most history epochs are verified');
  assert.ok(first.tips.proven.checkpoint > 0 && first.tips.proven.checkpoint <= first.tips.checkpointed.checkpoint);
  verify(first);
  for (const e of Object.values(first.epoch)) obs.statuses.set(e.number, e.status);
  prevTips = first.tips;

  if (submit) {
    obs.submitted = hash(0xabc123);
    net.submitTx(obs.submitted);
  }
  await sleep(simMs / timeScale);
  const end = net.getState();
  for (const kind of ['tips', 'tx', 'block', 'checkpoint', 'epoch', 'l1']) {
    assert.deepEqual(mirror[kind], end[kind], `the stream reproduces the network's ${kind}`);
  }
  unsubscribe();
  net.stop();
  obs.final = mirror;
  return obs;
}

const EPOCH_MS = 72_000;

{
  const base = await observe({ simMs: 4 * EPOCH_MS, submit: true });
  assert.ok(base.patches > 100 && base.ticks >= 10, `patches ${base.patches} ticks ${base.ticks}`);
  assert.equal(base.rollbacks, 0);
  const verifiedNew = [...base.statuses].filter(([n, s]) => n > Math.max(...Object.keys(base.initial.epoch).map(Number)) - 1 && s === 'verified').length;
  assert.ok(verifiedNew >= 2, `new epochs verified: ${verifiedNew}`);
  assert.ok(base.txStates.includes('pending') || base.txStates.includes('proposed'));
  assert.ok(base.txStates.includes('checkpointed'));
  assert.equal(base.txStates.at(-1), 'proven', `the submitted tx reaches proven (${[...new Set(base.txStates)].join(',')})`);
  const order = ['pending', 'proposed', 'checkpointed', 'proven'];
  const idx = base.txStates.map((x) => order.indexOf(x));
  assert.ok(idx.every((v, i) => i === 0 || v >= idx[i - 1]), 'the tx status only moves forward');
  assert.ok(base.proofMs.every((ms) => ms >= 20_000 && ms <= 56_000), `real-mode proving times ${base.proofMs}`);
  summary.push(`mock network (real mode, 4 epochs): ${base.patches} patches, ${verifiedNew} new epochs verified, tx pending..proven ok, max pending ${base.maxPending}`);

  const fake = await observe({ simMs: 2 * EPOCH_MS, mode: 'fake', seed: 7 });
  assert.equal(fake.final.config.prover.verifier, 'mock');
  assert.ok(fake.proofMs.length > 0 && fake.proofMs.every((ms) => ms < 45_000), `fake-mode proving times ${fake.proofMs}`);
  summary.push(`mock network (fake mode): proving ${Math.min(...fake.proofMs) / 1000}..${Math.max(...fake.proofMs) / 1000} s`);

  const scenarios = {};
  for (const scenario of SCENARIOS) scenarios[scenario] = await observe({ simMs: 7 * EPOCH_MS, scenario, seed: 3 });
  const md = scenarios['missed-deadline'];
  const failed = [...md.statuses].filter(([, s]) => s === 'failed');
  assert.ok(failed.length >= 1 && md.rollbacks >= 1, 'missed-deadline: a failed epoch and a rollback');
  assert.ok(failed.every(([n]) => md.errors.get(n)));
  assert.ok([...md.statuses.values()].filter((s) => s === 'verified').length >= 10, 'missed-deadline: the chain recovers');
  const pr = scenarios.prune;
  assert.ok([...pr.statuses.values()].includes('pruned') && pr.rollbacks >= 1, 'prune: a pruned epoch and a rollback');
  const lp = scenarios['long-proof'];
  assert.ok(Math.max(...lp.proofMs) >= 40_000, `long-proof: a long proof (${Math.max(...lp.proofMs)})`);
  assert.ok(![...lp.statuses.values()].includes('failed'), 'long-proof: still beats the deadline');
  assert.ok(scenarios.burst.maxPending >= 20 && scenarios.burst.maxPending > 3 * base.maxPending, `burst: pending peaks at ${scenarios.burst.maxPending}`);
  summary.push(
    `scenarios: missed-deadline ${failed.length} failed/${md.rollbacks} rollbacks; prune ${[...pr.statuses.values()].filter((s) => s === 'pruned').length} pruned; long-proof max ${Math.max(...lp.proofMs) / 1000} s; burst peak ${scenarios.burst.maxPending} pending`,
  );
}

// The sources.
{
  const net = createMockNetwork({ timeScale: 400, seed: 5 });
  const src = createMockSource({ network: net });
  const calls = [];
  src.subscribe((state, meta) => calls.push({ state, meta }));
  assert.equal(calls[0].meta.status, 'open');
  assert.equal(calls[0].meta.lastOps, null);
  assert.ok(calls[0].state.config.timing.genesisMs > 0);
  await sleep(300);
  assert.ok(calls.length > 5 && calls.at(-1).meta.lastOps.length > 0);
  assert.ok(Math.abs(calls.at(-1).meta.serverOffsetMs) < 10 * 60_000);
  const quietError = console.error;
  console.error = () => {};
  const unsub = src.subscribe(() => {
    throw new Error('a failing listener must not break the source');
  });
  console.error = quietError;
  unsub();
  src.close();
  net.stop();
  summary.push('mock source: ok');
}

{
  class FakeES {
    static instances = [];
    constructor(url) { this.url = url; this.listeners = {}; this.readyState = 0; this.closed = false; FakeES.instances.push(this); }
    addEventListener(name, fn) { this.listeners[name] = fn; }
    close() { this.closed = true; this.readyState = 2; }
    emit(name, data) { this.listeners[name]({ data: JSON.stringify(data) }); }
  }
  let now = 0;
  const timers = [];
  const fakeSetTimeout = (fn, ms) => { const t = { fn, at: now + ms, live: true }; timers.push(t); return t; };
  const fakeClearTimeout = (t) => { if (t) t.live = false; };
  const advance = (ms) => {
    const end = now + ms;
    for (;;) {
      const due = timers.filter((t) => t.live && t.at <= end).sort((a, b) => a.at - b.at)[0];
      if (!due) break;
      due.live = false;
      now = due.at;
      due.fn();
    }
    now = end;
  };
  const quiet = { error: console.error, warn: console.warn };
  console.error = console.warn = () => {};
  const snapshot = (seq) => ({ v: 1, seq, serverTime: Date.now() + 5000, config: { timing: { genesisMs: 0, slotSec: 12, epochSlots: 6, l1SlotSec: 12, proofSubmissionEpochs: 1 } }, state: {} });
  const mk = () => createLiveSource({ url: 'http://pod:8090/', EventSource: FakeES, setTimeout: fakeSetTimeout, clearTimeout: fakeClearTimeout });

  const src = mk();
  const statuses = [];
  src.subscribe((state, meta) => statuses.push(meta.status));
  const es = () => FakeES.instances.at(-1);
  assert.equal(es().url, 'http://pod:8090/stream');
  assert.equal(src.getMeta().status, 'connecting');
  es().emit('snapshot', snapshot(4));
  assert.equal(src.getMeta().status, 'open');
  assert.ok(Math.abs(src.getMeta().serverOffsetMs - 5000) < 1000);
  es().emit('patch', { seq: 5, serverTime: Date.now(), ops: [{ kind: 'epoch', key: '1', value: { number: 1 } }] });
  assert.equal(src.getState().epoch[1].number, 1);
  assert.equal(src.getMeta().lastOps.length, 1);
  es().emit('tick', { serverTime: Date.now() });
  es().listeners.patch({ data: 'not json' });

  es().onerror();
  assert.equal(src.getMeta().status, 'reconnecting');
  assert.equal(src.getState().epoch[1].number, 1, 'data is kept while reconnecting');
  advance(29_000);
  assert.equal(src.getMeta().status, 'reconnecting');
  es().emit('snapshot', snapshot(9));
  assert.equal(src.getMeta().status, 'open');
  assert.equal(src.getState().seq, 9);
  es().emit('patch', { seq: 10, serverTime: Date.now(), ops: [{ kind: 'epoch', key: '1', value: { number: 1 } }] });
  advance(120_000);
  assert.equal(FakeES.instances.length, 1, 'no new connection while healthy');

  const first = es();
  first.onerror();
  advance(30_000);
  assert.equal(src.getMeta().status, 'closed');
  assert.ok(first.closed);
  assert.equal(src.getState().epoch[1].number, 1, 'data is kept when closed');
  advance(19_000);
  assert.equal(FakeES.instances.length, 1);
  advance(1_000);
  assert.equal(FakeES.instances.length, 2, 'a new EventSource after 20 s');
  es().onerror();
  assert.equal(src.getMeta().status, 'closed');
  advance(20_000);
  assert.equal(FakeES.instances.length, 3);
  es().emit('snapshot', snapshot(1));
  assert.equal(src.getMeta().status, 'open');
  assert.deepEqual([...new Set(statuses)], ['connecting', 'open', 'reconnecting', 'closed']);
  src.close();

  const failing = mk();
  assert.equal(failing.getMeta().status, 'connecting');
  es().onerror();
  assert.equal(failing.getMeta().status, 'closed');
  assert.ok(es().closed);
  failing.close();
  const noES = createLiveSource({ url: 'x', EventSource: undefined, setTimeout: fakeSetTimeout, clearTimeout: fakeClearTimeout });
  assert.equal(noES.getMeta().status, 'closed');
  noES.close();
  Object.assign(console, quiet);
  summary.push('live source (fake EventSource): statuses and retries ok');
}

{
  let pending = [];
  const requests = [];
  const fakeFetch = (url, opts) =>
    new Promise((resolve, reject) => {
      const req = { url, opts, aborted: false, done: false };
      req.reply = (body, status = 200) => {
        req.done = true;
        resolve({ ok: status < 400, status, json: async () => body });
      };
      req.fail = (err = new Error('network down')) => {
        req.done = true;
        reject(err);
      };
      opts.signal.addEventListener('abort', () => {
        req.aborted = true;
        req.done = true;
        reject(Object.assign(new Error('aborted'), { name: 'AbortError' }));
      });
      requests.push(req);
      pending.push(req);
    });
  let now = 0;
  const timers = [];
  const fakeSetTimeout = (fn, ms) => { const t = { fn, at: now + ms, live: true }; timers.push(t); return t; };
  const fakeClearTimeout = (t) => { if (t) t.live = false; };
  const advance = async (ms) => {
    const end = now + ms;
    for (;;) {
      await flush();
      const due = timers.filter((t) => t.live && t.at <= end).sort((a, b) => a.at - b.at)[0];
      if (!due) break;
      due.live = false;
      now = due.at;
      due.fn();
    }
    now = end;
    await flush();
  };
  const flush = () => new Promise((r) => setImmediate(r));
  const last = () => requests.at(-1);
  const quiet = { error: console.error, warn: console.warn };
  console.error = console.warn = () => {};
  const snapshot = (seq) => ({ v: 1, seq, serverTime: Date.now() + 5000, config: { timing: { genesisMs: 0, slotSec: 12, epochSlots: 6, l1SlotSec: 12, proofSubmissionEpochs: 1 } }, state: {} });
  const patch = (seq) => ({ seq, serverTime: Date.now(), ops: [{ kind: 'epoch', key: '1', value: { number: seq } }] });
  const mk = () => createPollSource({ url: 'http://pod:8090/', fetch: fakeFetch, setTimeout: fakeSetTimeout, clearTimeout: fakeClearTimeout });

  const src = mk();
  const statuses = [];
  src.subscribe((state, meta) => statuses.push(meta.status));
  await flush();
  assert.equal(requests.length, 1);
  assert.equal(last().url, 'http://pod:8090/poll?since=0');
  assert.equal(last().opts.headers['ngrok-skip-browser-warning'], '1', 'the ngrok header is sent');
  assert.equal(src.getMeta().status, 'connecting');
  assert.equal(src.getMeta().endpoint, 'http://pod:8090');

  // An empty answer before the provider has a snapshot keeps the source connecting and polls again.
  last().reply({ seq: 3, serverTime: Date.now(), patches: [] });
  await flush();
  assert.equal(requests.length, 2);
  assert.equal(src.getMeta().status, 'connecting');
  assert.equal(last().url, 'http://pod:8090/poll?since=3');

  last().reply({ seq: 4, serverTime: Date.now() + 5000, snapshot: snapshot(4) });
  await flush();
  assert.equal(src.getMeta().status, 'open');
  assert.ok(Math.abs(src.getMeta().serverOffsetMs - 5000) < 1000);
  assert.equal(last().url, 'http://pod:8090/poll?since=4', 'resumes from the snapshot seq');

  last().reply({ seq: 6, serverTime: Date.now(), patches: [patch(5), patch(6)] });
  await flush();
  assert.equal(src.getState().epoch[1].number, 6);
  assert.equal(src.getState().seq, 6);
  assert.equal(src.getMeta().lastOps.length, 1);
  assert.equal(last().url, 'http://pod:8090/poll?since=6', 'resumes from the last patch seq');

  // A held request answered with no patches only corrects the clock.
  last().reply({ seq: 6, serverTime: Date.now() - 2000, patches: [] });
  await flush();
  assert.ok(Math.abs(src.getMeta().serverOffsetMs + 2000) < 1000);
  assert.equal(src.getMeta().status, 'open');

  // A failure keeps the data, reports reconnecting, and retries every 3 s.
  const count = requests.length;
  last().fail();
  await flush();
  assert.equal(src.getMeta().status, 'reconnecting');
  assert.equal(src.getState().epoch[1].number, 6, 'data is kept while reconnecting');
  await advance(2_900);
  assert.equal(requests.length, count);
  await advance(100);
  assert.equal(requests.length, count + 1);
  assert.equal(last().url, 'http://pod:8090/poll?since=6');
  last().fail();
  await advance(3_000);
  assert.equal(src.getMeta().status, 'reconnecting');
  // A snapshot (the provider restarted) replaces the state and reopens.
  last().reply({ seq: 9, serverTime: Date.now(), snapshot: snapshot(9) });
  await flush();
  assert.equal(src.getMeta().status, 'open');
  assert.equal(src.getState().seq, 9);
  assert.equal(last().url, 'http://pod:8090/poll?since=9');
  // The retry that follows a failure resumes with patches only and reopens too.
  last().fail();
  await advance(3_000);
  last().reply({ seq: 10, serverTime: Date.now(), patches: [patch(10)] });
  await flush();
  assert.equal(src.getMeta().status, 'open', 'a resumed poll reopens without a snapshot');
  assert.equal(src.getState().seq, 10);

  // 30 s of failures: closed, data kept, a new attempt every 20 s.
  last().fail();
  await flush();
  assert.equal(src.getMeta().status, 'reconnecting');
  for (let i = 0; i < 10 && src.getMeta().status !== 'closed'; i++) {
    await advance(3_000);
    if (!last().done) last().fail();
    await flush();
  }
  assert.equal(src.getMeta().status, 'closed');
  assert.equal(src.getState().epoch[1].number, 10, 'data is kept when closed');
  const closedAt = requests.length;
  await advance(19_000);
  assert.equal(requests.length, closedAt, 'quiet until the 20 s retry');
  await advance(1_000);
  assert.equal(requests.length, closedAt + 1, 'a new request after 20 s');
  last().fail();
  await flush();
  assert.equal(src.getMeta().status, 'closed');
  await advance(20_000);
  assert.equal(requests.length, closedAt + 2);
  last().reply({ seq: 11, serverTime: Date.now(), patches: [patch(11)] });
  await flush();
  assert.equal(src.getMeta().status, 'open');
  assert.deepEqual([...new Set(statuses)], ['connecting', 'open', 'reconnecting', 'closed']);

  // HTTP errors and malformed bodies count as failures; an unanswered request times out after wait + 10 s.
  last().reply({ error: 'x' }, 503);
  await flush();
  assert.equal(src.getMeta().status, 'reconnecting');
  await advance(3_000);
  last().reply({ nope: true });
  await flush();
  assert.equal(src.getMeta().status, 'reconnecting', 'a body without a seq is a failure');
  await advance(3_000);
  last().reply({ seq: 12, serverTime: Date.now(), patches: [patch(12)] });
  await flush();
  assert.equal(src.getMeta().status, 'open');
  const hung = last();
  await advance(34_000);
  assert.ok(!hung.aborted, 'a held request is not cut before wait + 10 s');
  assert.equal(src.getMeta().status, 'open');
  await advance(1_000);
  assert.ok(hung.aborted, 'the in-flight request is aborted at the client-side timeout');
  assert.equal(src.getMeta().status, 'reconnecting');
  await advance(30_000);
  assert.equal(src.getMeta().status, 'closed');

  // close() aborts the in-flight request, stops the loop and drops the listeners.
  await advance(20_000);
  const inflight = last();
  assert.ok(!inflight.done);
  let notified = 0;
  src.subscribe(() => notified++);
  const before = requests.length;
  src.close();
  await flush();
  assert.ok(inflight.aborted, 'close() aborts the in-flight request');
  await advance(120_000);
  assert.equal(requests.length, before, 'no request after close()');
  assert.equal(notified, 1, 'only the initial call; no listener is notified after close()');

  // The first request failing means closed, and a source without fetch is closed too.
  const failing = mk();
  await flush();
  assert.equal(failing.getMeta().status, 'connecting');
  last().fail();
  await flush();
  assert.equal(failing.getMeta().status, 'closed');
  failing.close();
  const noFetch = createPollSource({ url: 'x', fetch: undefined, setTimeout: fakeSetTimeout, clearTimeout: fakeClearTimeout });
  await flush();
  assert.equal(noFetch.getMeta().status, 'closed');
  noFetch.close();
  Object.assign(console, quiet);
  summary.push('poll source (fake fetch): statuses, resume, retries and close ok');
}

// The mock wallet and the tx store.
{
  const store = new Map();
  Object.defineProperty(globalThis, 'localStorage', {
    value: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
    configurable: true,
    writable: true,
  });
  const net = createMockNetwork({ timeScale: 50, seed: 11, txRate: 0.05 });
  const steps = [];
  const wallet = await createTurboWallet({ network: net, timeScale: 50, onProgress: (p) => steps.push(p.step) });
  assert.deepEqual(wallet.state(), { account: null, token: null, pruned: null });
  assert.equal(await wallet.balance(), null);
  const acc = await wallet.createAccount();
  assert.match(acc.txHash, /^0x[0-9a-f]{64}$/);
  assert.ok(acc.provingMs > 0 && acc.totalMs >= acc.provingMs);
  assert.ok(net.getState().tx[acc.txHash], 'the wallet tx appears in the mock chain');
  assert.ok(net.getState().tx[acc.txHash].block != null, 'and is included before the wallet resolves');
  await wallet.deployToken();
  await wallet.mintPublic(100n);
  await wallet.mintPublic(5n);
  assert.equal(await wallet.balance(), 105n);
  assert.ok(wallet.state().account && wallet.state().token);
  assert.ok(Number.isInteger(await wallet.blockNumber()));
  await assert.rejects(wallet.mintPublic(0n), /above zero/);
  assert.deepEqual([...new Set(steps)], ['download', 'init', 'simulate', 'prove', 'send', 'mine']);
  const again = await createTurboWallet({ network: net, timeScale: 50 });
  assert.equal(await again.balance(), 105n, 'state is restored from storage');
  net.stop();

  const mem = createMyTxs({ storage: null });
  let pings = 0;
  const off = mem.subscribe(() => pings++);
  mem.add('0xnet', '0xABC', 'mint');
  assert.equal(pings, 1);
  assert.ok(mem.has('0xabc'));
  assert.deepEqual(mem.list('0xnet').map((e) => e.hash), ['0xabc']);
  assert.deepEqual(mem.list('0xother'), []);
  off();
  const persisted = createMyTxs({ storage: globalThis.localStorage });
  persisted.add('0xnet', '0xdef', 'deploy');
  assert.ok(createMyTxs({ storage: globalThis.localStorage }).has('0xdef'));
  const broken = createMyTxs({ storage: { getItem() { throw new Error('denied'); }, setItem() { throw new Error('denied'); } } });
  broken.add('n', '0x1', 'x');
  assert.ok(broken.has('0x1'));
  delete globalThis.localStorage;
  summary.push('mock wallet and myTxs: ok');
}

console.log(summary.join('\n'));
console.log('check-state: all checks passed');
