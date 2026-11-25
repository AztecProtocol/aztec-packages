#!/usr/bin/env node
// Checks for the telemetry provider: the parser on fixtures, the engine on hand-written failure scenarios and on
// recorded pod runs, the hub's snapshot, patch, tick and resume behaviour, and the /poll long-polling route. Run: node telemetry/test/check.mjs
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { createServer } from 'node:http';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { applyPatch, applySnapshot, emptyState, epochDeadlineMs } from '../../web/lib/state.js';
import { createEngine, ERRORS } from '../engine.mjs';
import { createHandler } from '../http.mjs';
import { createHub } from '../hub.mjs';
import { readHistory } from '../logs.mjs';
import { classify, parseEvent, parseLine } from '../parse.mjs';
import { replayInstant } from '../pipeline.mjs';
import { readPodConfig } from '../profile.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const FIXTURES = join(HERE, 'fixtures');
const RUNS = join(HERE, '../../../aztec-rs/runs');
const PROVER = { proofMode: 'fake', hardware: 'test' };
let passed = 0;
const failures = [];

function check(name, fn) {
  try {
    fn();
    passed++;
  } catch (err) {
    failures.push(`${name}: ${err.message.split('\n').slice(0, 6).join('\n  ')}`);
  }
}
async function checkAsync(name, fn) {
  try {
    await fn();
    passed++;
  } catch (err) {
    failures.push(`${name}: ${err.message.split('\n').slice(0, 6).join('\n  ')}`);
  }
}

// 1. The parser.

const H = (n) => `0x${n.toString(16).padStart(64, '0')}`;
const UUID = '00000002-aaaa-4bbb-8ccc-000000000002';
const LINES = [
  [`[18:52:14.765] INFO: node Received tx ${H(1)} in 310.408583000004ms {"txHash":"${H(1)}","rpcMethod":"aztec_sendTx"}`, { type: 'tx', hash: H(1) }],
  [
    `[18:52:24.447] INFO: sequencer:checkpoint-proposal slot-7 Built block 5 at checkpoint 5 for slot 8 with 1 txs {"blockHash":"${H(9)}","txHashes":["${H(1)}"],"txCount":1}`,
    { type: 'block', number: 5, checkpoint: 5, slot: 8, txHashes: [H(1)] },
  ],
  [
    '[18:51:35.327] INFO: sequencer Preparing checkpoint proposal 1 for target slot 4 during wall-clock slot 3 {"nowSeconds":"1795546295","slot":3,"targetSlot":4,"slotTs":"1795546307","checkpointNumber":1}',
    { type: 'prepare', checkpoint: 1, targetSlot: 4, slot: 3, slotTs: 1795546307, nowSeconds: 1795546295 },
  ],
  [
    `[18:52:00.159] INFO: node:l1-tx-utils L1 transaction ${H(2)} with nonce 0 mined {"eventName":"l1_transaction_mined","receipt":{"transactionHash":"${H(2)}","blockNumber":"8","status":"success","gasUsed":"343629"},"nonce":0}`,
    { type: 'mined', txHash: H(2), l1Block: 8, gasUsed: 343629 },
  ],
  [
    `[18:52:00.180] INFO: sequencer:publisher Published checkpoint 1 at slot 4 to rollup contract {"transactionHash":"${H(2)}","txCount":0,"blockCount":1,"slotNumber":4,"checkpointNumber":1}`,
    { type: 'published', checkpoint: 1, slot: 4, txHash: H(2), txCount: 0, blockCount: 1 },
  ],
  ['[18:52:23.827] INFO: archiver:l1-sync Updated proven chain to checkpoint 2 {"provenCheckpointNumber":2}', { type: 'proven', checkpoint: 2 }],
  [
    `[18:52:11.753] INFO: prover-node:epoch-session session-full-0-0-5 Created EpochSession ${UUID} {"uuid":"${UUID}","kind":"full","epochNumber":0,"fromSlot":0,"toSlot":5,"checkpointCount":2,"checkpointIds":["1:4:0xaa","2:5:0xbb"]}`,
    { type: 'epochClosed', uuid: UUID, epoch: 0, fromSlot: 0, toSlot: 5, checkpoints: [{ number: 1, slot: 4 }, { number: 2, slot: 5 }] },
  ],
  ['[18:52:12.210] INFO: prover-client:tx-prover Built the input of epoch 0: 2736 bytes {"epochNumber":0,"inputBytes":2736,"durationMs":43.7}', { type: 'inputs', epoch: 0, bytes: 2736, durationMs: 43.7 }],
  ['[18:52:14.768] INFO: prover-client:tx-prover Ran the epoch program for epoch 0 in 1379589 steps {"epochNumber":0,"steps":1379589}', { type: 'steps', epoch: 0, steps: 1379589 }],
  ['[18:52:14.833] INFO: prover-node:l1-tx-publisher Submitting epoch proof to L1 rollup contract {"proofSize":6752,"fromCheckpoint":1,"toCheckpoint":2}', { type: 'submitting', fromCheckpoint: 1, toCheckpoint: 2 }],
  [
    `[18:52:24.079] INFO: prover-node:l1-tx-publisher Published epoch proof to L1 rollup contract {"gasUsed":"425806","transactionHash":"${H(3)}","epochNumber":0,"fromCheckpoint":1,"toCheckpoint":2}`,
    { type: 'proofPublished', epoch: 0, txHash: H(3), gasUsed: 425806, fromCheckpoint: 1, toCheckpoint: 2 },
  ],
  [`[18:52:24.081] INFO: prover-node:session-manager Session ${UUID} exited with state completed`, { type: 'sessionExit', uuid: UUID, state: 'completed' }],
  // Failure messages, as the node source writes them.
  [`[18:54:35.500] WARN: prover-node:epoch-session session-full-1-x EpochSession ${UUID} hit deadline {"uuid":"${UUID}","kind":"full"}`, { type: 'sessionDeadline', uuid: UUID }],
  [`[18:54:35.500] WARN: prover-node:epoch-session session-full-1-x EpochSession ${UUID} expired before publishing {"uuid":"${UUID}"}`, { type: 'sessionDeadline', uuid: UUID }],
  [`[18:54:35.600] INFO: prover-node:session-manager Session ${UUID} exited with state timed-out`, { type: 'sessionExit', uuid: UUID, state: 'timed-out' }],
  [`[18:54:35.600] INFO: prover-node:session-manager Session ${UUID} exited with state failed`, { type: 'sessionExit', uuid: UUID, state: 'failed' }],
  [`[18:54:35.600] ERROR: prover-node:epoch-session session-full-1-x Error in EpochSession ${UUID} {"uuid":"${UUID}"}`, { type: 'sessionError', uuid: UUID }],
  ['[18:54:36.100] WARN: archiver:l1-sync Removed 7 checkpoints after checkpoint 2 due to predicted reorg at L1 block 48. Updated latest checkpoint is 2.', { type: 'prune', afterCheckpoint: 2, removed: 7 }],
  ['[18:54:36.100] WARN: archiver:l1-sync Removed 1 checkpoint after checkpoint 9 due to mismatched checkpoint hashes at L1 block 50. Updated L2 latest checkpoint is 9.', { type: 'prune', afterCheckpoint: 9, removed: 1 }],
  ['[18:54:36.200] WARN: prover-node Chain pruned to block 2 {"prunedToBlock":{"number":2}}', { type: 'prune', afterBlock: 2 }],
  ['[18:54:36.300] WARN: archiver Pruned proposed blocks after block 12 abandoned by their proposer {"x":1}', { type: 'prune', afterBlock: 12, proposedOnly: true }],
  [
    `[18:51:34.555] INFO: node:blob-client FileStore is reachable {"url":"aztec-31337-3631392532-0xA85233C63B9EE964ADD6F2CFFE00FD84EB32338F"}`,
    { type: 'chain', rollup: '0xa85233c63b9ee964add6f2cffe00fd84eb32338f', chainId: 31337 },
  ],
];

check('parseLine: time of day, level, trailing JSON', () => {
  const p = parseLine('[18:52:11.004] INFO: node Some message with {braces} inside {"a":{"b":1}}');
  assert.equal(p.tod, ((18 * 60 + 52) * 60 + 11) * 1000 + 4);
  assert.equal(p.level, 'INFO');
  assert.equal(p.text, 'node Some message with {braces} inside');
  assert.deepEqual(p.data, { a: { b: 1 } });
});
check('parseLine: continuation lines and banners are skipped', () => {
  for (const l of ['  deprecatedEnvVar: "X",', '}', '', 'Using cached Grumpkin CRS of size 262144', '[DEPRECATED]: Environment variable X']) {
    assert.equal(parseLine(l), null, l);
  }
});
check('classify: debug lines are ignored', () => {
  assert.equal(parseEvent(`[18:52:14.765] DEBUG: node Received tx ${H(1)} in 3ms {"txHash":"${H(1)}"}`), null);
});
for (const [line, expected] of LINES) {
  check(`parse: ${expected.type} ${line.slice(14, 70)}`, () => {
    const got = parseEvent(line);
    assert.ok(got, 'no event');
    assert.deepEqual(got.event, expected);
  });
}
check('engine: a tx the pool drops after a prune leaves the state; a restored one stays pending', () => {
  const e = createEngine({ epochSlots: 6 });
  const run = (line, at) => e.handle(parseEvent(line).event, at);
  run(`[10:00:00.000] INFO: p2p Received tx ${H(1)} in 3ms {"txHash":"${H(1)}"}`, 1);
  run(`[10:00:00.000] INFO: p2p Received tx ${H(2)} in 3ms {"txHash":"${H(2)}"}`, 1);
  e.handle({ type: 'block', number: 1, checkpoint: 1, slot: 4, txHashes: [H(1), H(2)] }, 2);
  e.handle({ type: 'prune', afterBlock: 0 }, 3);
  run(`[10:00:01.000] INFO: p2p:tx_pool_v2 Handled prune to block 0: 1 txs restored to pending, 1 invalid, 0 evicted due to nullifier conflicts {"txHashesRestored":["${H(2)}"],"txHashesInvalid":["${H(1)}"],"txHashesEvicted":[]}`, 4);
  e.flush();
  assert.deepEqual(Object.keys(e.state().tx), [H(2)]);
  assert.equal(e.state().tx[H(2)].block, null);
});
check('engine: a tx the pool evicts leaves the state', () => {
  const e = createEngine({ epochSlots: 6 });
  const run = (line, at) => e.handle(parseEvent(line).event, at);
  run(`[10:00:00.000] INFO: node Received tx ${H(3)} in 3ms {"txHash":"${H(3)}"}`, 1);
  run(`[10:00:01.000] INFO: p2p:tx_pool_v2:invalid_txs_after_reorg_rule Evicting 1 txs from pool referencing pruned blocks {"txsToEvict":["${H(3)}"]}`, 2);
  e.flush();
  assert.deepEqual(Object.keys(e.state().tx), []);
});
check('classify: unrelated lines give no event', () => {
  for (const l of [
    '[18:51:34.585] INFO: archiver Initial archiver sync to L1 block 5 complete {"l1BlockNumber":"5"}',
    '[18:52:11.576] WARN: archiver:l1-sync No committee found for epoch 0 at slot 5. Accepting checkpoint 2 without validation. {"committeeState":"open"}',
    '[18:52:14.782] INFO: prover-node:proof-publishing-service Candidate x submitted for publishing {"epoch":0}',
  ]) assert.equal(parseEvent(l), null, l);
});

// 2. The engine on hand-written scenarios (test/fixtures) and on recorded pod runs.

function loadRun(dataDir) {
  const { events } = readHistory(dataDir);
  const pod = readPodConfig(dataDir);
  return { events, pod, ...replayInstant(events, pod, PROVER) };
}

const TIP = (block, checkpoint, slot) => ({ block, checkpoint, slot });
const FIXTURE_TX_A = '0x6131000000000000000000000000000000000000000000000000000000000000';

function validateGeneric(run, label) {
  const s = run.state;
  assert.deepEqual(run.client, { ...s, seq: run.client.seq, serverTime: run.client.serverTime }, `${label}: the patches rebuild the state`);
  assert.ok(s.tips.proven.block <= s.tips.checkpointed.block && s.tips.checkpointed.block <= s.tips.proposed.block, `${label}: tips ordered`);
  assert.ok(s.tips.proven.checkpoint <= s.tips.checkpointed.checkpoint && s.tips.checkpointed.checkpoint <= s.tips.proposed.checkpoint, `${label}: tip checkpoints ordered`);
  const caps = { tx: 500, block: 300, checkpoint: 120, epoch: 20, l1: 60 };
  for (const [kind, cap] of Object.entries(caps)) assert.ok(Object.keys(s[kind]).length <= cap, `${label}: ${kind} cap`);
  for (const e of Object.values(s.epoch)) {
    assert.ok(['collecting', 'inputs', 'proving', 'proved', 'verified', 'failed', 'pruned'].includes(e.status), `${label}: epoch ${e.number} status`);
    if (e.status === 'verified') {
      assert.ok(e.l1 && e.l1.gasUsed > 0 && e.l1.l1Block > 0, `${label}: epoch ${e.number} l1`);
      const { inputs, proving, submitting } = e.phases;
      const times = [inputs.start, inputs.end, proving.start, proving.end, submitting.start, submitting.end];
      assert.ok(times.every((t) => t !== null), `${label}: epoch ${e.number} phases set`);
      assert.deepEqual([...times].sort((a, b) => a - b), times, `${label}: epoch ${e.number} phases ordered`);
      assert.equal(e.error, null);
    }
    if (e.status === 'failed' || e.status === 'pruned') assert.ok(typeof e.error === 'string' && e.error.length > 10, `${label}: epoch ${e.number} error`);
  }
  for (const c of Object.values(s.checkpoint)) {
    assert.ok(c.firstBlock <= c.lastBlock, `${label}: checkpoint ${c.number} blocks`);
  }
  for (const b of Object.values(s.block)) {
    for (const h of b.txHashes) assert.equal(s.tx[h]?.block ?? b.number, b.number, `${label}: tx ${h.slice(0, 10)} in block ${b.number}`);
  }
}

const fixtureRuns = {};
for (const name of ['missed-deadline', 'prune', 'failed', 'midnight']) {
  check(`fixture ${name}: loads and generic invariants hold`, () => {
    fixtureRuns[name] = loadRun(join(FIXTURES, name, 'data'));
    assert.ok(fixtureRuns[name].config, 'config known');
    validateGeneric(fixtureRuns[name], name);
  });
}

check('fixture missed-deadline: epoch 1 fails and the unproven chain is pruned', () => {
  const { state: s, config } = fixtureRuns['missed-deadline'];
  assert.equal(config.timing.genesisMs, 1795546271000);
  assert.equal(config.network.rollup, '0xa85233c63b9ee964add6f2cffe00fd84eb32338f');
  assert.equal(s.epoch[0].status, 'verified');
  assert.equal(s.epoch[0].steps, 1379589);
  assert.equal(s.epoch[0].inputBytes, 2736);
  assert.equal(s.epoch[0].l1.gasUsed, 425806);
  assert.equal(s.epoch[0].l1.l1Block, 10);
  const e1 = s.epoch[1];
  assert.equal(e1.status, 'failed');
  assert.equal(e1.error, ERRORS.deadline);
  assert.deepEqual([e1.firstCheckpoint, e1.lastCheckpoint, e1.steps, e1.inputBytes, e1.l1], [3, 8, 53664855, 18963416, null]);
  assert.equal(e1.phases.proving.end, null);
  assert.deepEqual([s.epoch[2].status, s.epoch[2].firstCheckpoint, s.epoch[2].lastCheckpoint, s.epoch[2].txCount], ['pruned', 9, 9, 0]);
  assert.deepEqual(Object.keys(s.block).sort(), ['1', '2']);
  assert.deepEqual(Object.keys(s.checkpoint).sort(), ['1', '2']);
  assert.deepEqual(s.tips, { proposed: TIP(2, 2, 5), checkpointed: TIP(2, 2, 5), proven: TIP(2, 2, 5) });
  assert.equal(s.tx[FIXTURE_TX_A].block, null);
  assert.equal(Object.values(s.l1).filter((x) => x.kind === 'propose').length, 9);
  assert.equal(Object.values(s.l1).filter((x) => x.kind === 'proof').length, 1);
});

check('fixture missed-deadline: the drops of the pruned entities are explicit ops', () => {
  const dropped = new Set();
  for (const p of fixtureRuns['missed-deadline'].patches) {
    for (const op of p.ops) if (op.value === null) dropped.add(`${op.kind}:${op.key}`);
  }
  for (const n of [3, 4, 5, 6, 7, 8, 9]) {
    assert.ok(dropped.has(`block:${n}`), `block ${n}`);
    assert.ok(dropped.has(`checkpoint:${n}`), `checkpoint ${n}`);
  }
});

check('fixture prune: the in-flight epoch is pruned and the chain restarts from the proven tip', () => {
  const { state: s } = fixtureRuns.prune;
  assert.equal(s.epoch[1].status, 'pruned');
  assert.equal(s.epoch[1].error, ERRORS.pruned);
  assert.equal(s.epoch[0].status, 'verified');
  assert.deepEqual(s.block[3], { number: 3, checkpoint: 3, slot: 14, txHashes: [FIXTURE_TX_A], builtAt: s.block[3].builtAt });
  assert.deepEqual(Object.keys(s.block).sort(), ['1', '2', '3']);
  assert.deepEqual({ ...s.checkpoint[3], l1: null }, { number: 3, slot: 14, firstBlock: 3, lastBlock: 3, txCount: 1, l1: null });
  assert.equal(s.tx[FIXTURE_TX_A].block, 3);
  assert.equal(s.tx['0x6132000000000000000000000000000000000000000000000000000000000000'].block, null);
  assert.deepEqual([s.epoch[2].status, s.epoch[2].firstCheckpoint, s.epoch[2].lastCheckpoint, s.epoch[2].txCount], ['collecting', 3, 3, 1]);
  assert.deepEqual(s.tips, { proposed: TIP(3, 3, 14), checkpointed: TIP(2, 2, 5), proven: TIP(2, 2, 5) });
});

check('fixture failed: the epoch fails on its own and the chain stays', () => {
  const { state: s } = fixtureRuns.failed;
  assert.equal(s.epoch[1].status, 'failed');
  assert.equal(s.epoch[1].error, ERRORS.failed);
  assert.deepEqual(s.tips, { proposed: TIP(9, 9, 12), checkpointed: TIP(9, 9, 12), proven: TIP(2, 2, 5) });
  assert.equal(Object.keys(s.block).length, 9);
});

check('fixture midnight: dates carry over midnight, in both logs', () => {
  const { state: s, config } = fixtureRuns.midnight;
  const G = config.timing.genesisMs;
  assert.equal(G, Date.UTC(2026, 10, 24, 23, 59, 30));
  for (let n = 1; n <= 8; n++) assert.equal(s.block[n].builtAt, G + (n + 2) * 12000 + 4000, `block ${n}`);
  assert.equal(s.epoch[0].phases.inputs.start, G + 5 * 12000 + 11600);
  assert.ok(s.epoch[0].phases.submitting.end > Date.UTC(2026, 10, 25));
  assert.equal(s.epoch[0].status, 'verified');
});

// Recorded runs: facts from POD_NETWORK_REPORT.md, then facts re-read from the raw logs with independent regexes.

const REPORT_FACTS = {
  '20261124T185035Z': {
    steps: [1379589, 53664855, 3198228],
    gas: [425806, 456705, 443189],
    inputBytes: [2736, 18963416, 4592],
    provenCheckpoint: 14,
    txBlock: { epoch: 1, block: 5 },
  },
  '20261124T182737Z': {
    steps: [1378839, 3199664, 3198410, 79589117, 3199332, 3196039, 3196227, 81503477],
    inputBytes: [2736, 4592, 4592, 19528088, 4592, 4592, 4592, 19532160],
    genesisUtc: '2026-11-24T18:28:13',
  },
};

function findRuns() {
  if (!existsSync(RUNS)) return [];
  const out = [];
  for (const name of readdirSync(RUNS).filter((n) => n.startsWith('pod-rehearsal-')).sort()) {
    for (const rel of ['data', 'pod-a', '.']) {
      const dir = join(RUNS, name, rel);
      const seq = join(dir, 'logs', 'sequencer.log');
      if (existsSync(seq) && existsSync(join(dir, 'logs', 'prover.log')) && readFileSync(seq, 'utf8').includes('Published checkpoint')) {
        out.push({ name, dir });
        break;
      }
    }
  }
  return out;
}

function rawFacts(dir) {
  const seq = readFileSync(join(dir, 'logs', 'sequencer.log'), 'utf8');
  const prov = readFileSync(join(dir, 'logs', 'prover.log'), 'utf8');
  const all = [...new Set(seq.match(/Published checkpoint (\d+) at/g))];
  const proofs = [...prov.matchAll(/Published epoch proof to L1 rollup contract \{.*?"gasUsed":"(\d+)".*?"epochNumber":(\d+)/g)].map((m) => ({ epoch: +m[2], gas: +m[1] }));
  const steps = new Map([...prov.matchAll(/Ran the epoch program for epoch (\d+) in (\d+) steps/g)].map((m) => [+m[1], +m[2]]));
  const bytes = new Map([...prov.matchAll(/Built the input of epoch (\d+): (\d+) bytes/g)].map((m) => [+m[1], +m[2]]));
  const proven = [...(seq + prov).matchAll(/Updated proven chain to checkpoint (\d+)/g)].map((m) => +m[1]);
  const blocks = [...seq.matchAll(/Built block (\d+) at checkpoint (\d+) for slot (\d+) with (\d+) txs/g)];
  return {
    checkpoints: all.length,
    proofs,
    steps,
    bytes,
    provenCheckpoint: proven.length ? Math.max(...proven) : 0,
    lastBlock: blocks.length ? +blocks.at(-1)[1] : 0,
    txs: new Set([...seq.matchAll(/Received tx (0x[0-9a-f]+)/g), ...[...seq.matchAll(/Built block .*?"txHashes":\[([^\]]*)\]/g)].flatMap((m) => [...m[1].matchAll(/0x[0-9a-f]+/g)].map((x) => [null, x[0]]))].map((m) => m[1])).size,
  };
}

const runs = findRuns();
check('recorded runs: found', () => assert.ok(runs.length >= 2, `found ${runs.length} runs under ${RUNS}`));
for (const { name, dir } of runs) {
  check(`run ${name}: state matches the raw logs`, () => {
    const run = loadRun(dir);
    validateGeneric(run, name);
    const f = rawFacts(dir);
    const s = run.state;
    const verified = Object.values(s.epoch).filter((e) => e.status === 'verified').sort((a, b) => a.number - b.number);
    assert.deepEqual(verified.map((e) => [e.number, e.l1.gasUsed]), f.proofs.map((p) => [p.epoch, p.gas]), 'proofs');
    for (const e of verified) {
      assert.equal(e.steps, f.steps.get(e.number) ?? null, `epoch ${e.number} steps`);
      assert.equal(e.inputBytes, f.bytes.get(e.number) ?? null, `epoch ${e.number} inputBytes`);
    }
    assert.equal(s.tips.proven.checkpoint, f.provenCheckpoint, 'proven tip');
    assert.equal(s.tips.proposed.block, f.lastBlock, 'proposed tip');
    assert.equal(Math.min(Object.keys(s.l1).length, 60), Math.min(f.checkpoints + f.proofs.length, 60), 'l1 entries');
    assert.equal(Object.keys(s.tx).length, Math.min(f.txs, 500), 'txs');
    assert.ok(Object.values(s.epoch).every((e) => e.status !== 'failed' && e.status !== 'pruned'), 'no failure in a healthy run');
  });
  const facts = REPORT_FACTS[name.replace('pod-rehearsal-', '')];
  if (facts) {
    check(`run ${name}: matches the facts in POD_NETWORK_REPORT.md`, () => {
      const run = loadRun(dir);
      const s = run.state;
      const verified = Object.values(s.epoch).filter((e) => e.status === 'verified').sort((a, b) => a.number - b.number);
      assert.deepEqual(verified.slice(0, facts.steps.length).map((e) => e.steps), facts.steps, 'steps');
      assert.deepEqual(verified.slice(0, facts.inputBytes.length).map((e) => e.inputBytes), facts.inputBytes, 'input bytes');
      if (facts.gas) assert.deepEqual(verified.map((e) => e.l1.gasUsed), facts.gas, 'proof gas');
      if (facts.provenCheckpoint) assert.equal(s.tips.proven.checkpoint, facts.provenCheckpoint, 'proven checkpoint');
      if (facts.txBlock) {
        const e = s.epoch[facts.txBlock.epoch];
        assert.ok(e.txCount >= 1, 'the account tx is in epoch 1');
        assert.ok(Object.values(s.block).some((b) => b.number === facts.txBlock.block && b.txHashes.length === 1), 'tx block');
      }
      if (facts.genesisUtc) {
        const want = Date.parse(`${facts.genesisUtc}Z`);
        assert.ok(Math.abs(run.config.timing.genesisMs - want) <= 2000, `genesis ${new Date(run.config.timing.genesisMs).toISOString()} vs ${facts.genesisUtc}`);
      }
    });
  }
}
check('recorded runs: epoch deadlines are after the proofs', () => {
  for (const { name, dir } of runs.slice(-1)) {
    const run = loadRun(dir);
    for (const e of Object.values(run.state.epoch)) {
      if (e.status === 'verified') assert.ok(e.l1.at < epochDeadlineMs(run.config.timing, e.number), `${name} epoch ${e.number}`);
    }
  }
});

// 3. The hub: snapshot, patches, ticks, resume.

class FakeRes extends EventEmitter {
  constructor() {
    super();
    this.chunks = [];
    this.writableLength = 0;
    this.writableEnded = false;
    this.destroyed = false;
  }
  writeHead(status, headers) {
    this.status = status;
    this.headers = headers;
  }
  write(text) {
    this.chunks.push(text);
  }
  end() {
    this.writableEnded = true;
  }
  events() {
    return this.chunks
      .join('')
      .split('\n\n')
      .filter((b) => b && !b.startsWith(':') && !b.startsWith('retry'))
      .map((block) => {
        const o = {};
        for (const line of block.split('\n')) {
          const i = line.indexOf(': ');
          o[line.slice(0, i)] = line.slice(i + 2);
        }
        return { event: o.event, id: o.id, data: JSON.parse(o.data) };
      });
  }
}

await checkAsync('hub: snapshot, patches with ids, resume, ticks', async () => {
  const hub = createHub({ tickMs: 30 });
  const config = { timing: { genesisMs: 1, slotSec: 12, epochSlots: 6, l1SlotSec: 12, proofSubmissionEpochs: 1 } };
  const waiting = new FakeRes();
  hub.connect(waiting);
  assert.equal(waiting.events().length, 0, 'no snapshot before the config is known');
  hub.reset(config, emptyState());
  assert.deepEqual(waiting.events().map((e) => e.event), ['snapshot'], 'waiting clients get the snapshot');
  const tx = (n) => ({ kind: 'tx', key: H(n), value: { hash: H(n), receivedAt: n, block: null } });
  const a = new FakeRes();
  hub.connect(a);
  assert.equal(a.headers['Access-Control-Allow-Origin'], '*');
  assert.equal(a.headers['X-Accel-Buffering'], 'no');
  const s1 = hub.publish([tx(1)]);
  const s2 = hub.publish([tx(2)]);
  const s3 = hub.publish([tx(3)]);
  assert.deepEqual([s2 - s1, s3 - s2], [1, 1]);
  const evs = a.events();
  assert.deepEqual(evs.slice(0, 4).map((e) => e.event), ['snapshot', 'patch', 'patch', 'patch']);
  assert.deepEqual(evs.slice(1, 4).map((e) => e.id), [s1, s2, s3].map(String));
  assert.equal(evs[0].id, undefined);
  const b = new FakeRes();
  hub.connect(b, s1);
  assert.deepEqual(b.events().map((e) => [e.event, e.data.seq]), [['patch', s2], ['patch', s3]]);
  const same = new FakeRes();
  hub.connect(same, s3);
  assert.deepEqual(same.events(), []);
  for (const stale of [s1 - 1000, s3 + 5, 7]) {
    const c = new FakeRes();
    hub.connect(c, stale);
    assert.deepEqual(c.events().map((e) => e.event), ['snapshot'], `id ${stale}`);
  }
  // A page that applies the stream ends with the hub's state.
  let page = applySnapshot(emptyState(), evs[0].data);
  for (const e of evs.slice(1)) page = applyPatch(page, e.data);
  assert.deepEqual(Object.keys(page.tx), [H(1), H(2), H(3)]);
  assert.equal(hub.snapshot().seq, s3);
  await new Promise((r) => setTimeout(r, 100));
  assert.ok(a.events().some((e) => e.event === 'tick' && typeof e.data.serverTime === 'number'), 'tick');
  const before = a.events().length;
  hub.reset(config, emptyState());
  assert.equal(a.events().length, before + 1, 'a reset sends a new snapshot');
  const d = new FakeRes();
  hub.connect(d, s3);
  assert.deepEqual(d.events().map((e) => e.event), ['snapshot'], 'ids from before a reset do not resume');
  hub.close();
});

// 4. The long-polling route, against a server on a free port.

await checkAsync('/poll: snapshots, holds, timeouts, resume, CORS, disconnects', async () => {
  const hub = createHub({ tickMs: 60_000 });
  const config = { timing: { genesisMs: 1, slotSec: 12, epochSlots: 6, l1SlotSec: 12, proofSubmissionEpochs: 1 } };
  const server = createServer(createHandler({ hub, mode: 'test' }));
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${server.address().port}`;
  const get = async (query, headers = {}) => {
    const res = await fetch(`${base}/poll${query}`, { headers });
    return { res, body: await res.json() };
  };
  const timers = () => process.getActiveResourcesInfo().filter((r) => r === 'Timeout').length;
  const tx = (n) => ({ kind: 'tx', key: H(n), value: { hash: H(n), receivedAt: n, block: null } });
  try {
    // Before the config is known a request is held, then answered with no patches.
    const early = await get('?since=0&wait=1');
    assert.deepEqual(early.body.patches, [], 'no snapshot before the config is known');
    assert.equal(typeof early.body.serverTime, 'number');

    hub.reset(config, emptyState());
    const s1 = hub.publish([tx(1)]);
    const s2 = hub.publish([tx(2)]);
    const s3 = hub.publish([tx(3)]);

    const first = await get('?since=0');
    assert.equal(first.res.status, 200);
    assert.deepEqual(Object.keys(first.body).sort(), ['seq', 'serverTime', 'snapshot']);
    assert.equal(first.body.seq, s3);
    assert.deepEqual(first.body.snapshot, { ...hub.snapshot(), serverTime: first.body.snapshot.serverTime });
    assert.equal((await get('')).body.snapshot.v, 1, 'missing since is a snapshot');
    for (const stale of [s1 - 1000, s3 + 5, 7, 'abc', -3]) {
      const r = await get(`?since=${stale}`);
      assert.ok(r.body.snapshot, `since=${stale} gives a snapshot`);
      assert.equal(r.body.patches, undefined);
    }

    const missed = await get(`?since=${s1}`);
    assert.deepEqual(missed.body.patches.map((p) => p.seq), [s2, s3], 'the patches after since, in order');
    assert.equal(missed.body.seq, s3);
    assert.equal(missed.body.snapshot, undefined);

    // since = current seq holds until a patch arrives.
    const t0 = Date.now();
    const held = get(`?since=${s3}&wait=20`);
    await new Promise((r) => setTimeout(r, 150));
    assert.equal(hub.pollers(), 1, 'the request is held');
    const s4 = hub.publish([tx(4)]);
    const answered = await held;
    assert.ok(Date.now() - t0 < 5000, 'answered by the patch, not by the timeout');
    assert.deepEqual(answered.body.patches.map((p) => p.seq), [s4]);
    assert.equal(answered.body.seq, s4);
    assert.equal(hub.pollers(), 0);

    // A timeout answers with no patches and the server's clock.
    const t1 = Date.now();
    const idle = await get(`?since=${s4}&wait=1`);
    assert.ok(Date.now() - t1 >= 900, 'held for wait seconds');
    assert.deepEqual(idle.body.patches, []);
    assert.equal(idle.body.seq, s4);
    assert.ok(Math.abs(idle.body.serverTime - Date.now()) < 2000);
    assert.equal(hub.pollers(), 0);

    // `wait` is clamped to 1..25 s: 0 and junk wait one second, not none and not forever.
    const t2 = Date.now();
    await get(`?since=${s4}&wait=0`);
    const waited = Date.now() - t2;
    assert.ok(waited >= 900 && waited < 3000, `wait=0 clamps to 1 s (${waited} ms)`);

    // Patches applied by the reducer equal the hub's state, whichever way the page got them.
    const fresh = await get('?since=0');
    let page = applySnapshot(emptyState(), fresh.body.snapshot);
    let since = fresh.body.seq;
    for (const n of [5, 6]) {
      const next = get(`?since=${since}&wait=5`);
      await new Promise((r) => setTimeout(r, 20));
      hub.publish([tx(n)]);
      const { body } = await next;
      for (const p of body.patches) page = applyPatch(page, p);
      since = body.seq;
    }
    hub.publish([tx(7), tx(8)]);
    hub.publish([{ kind: 'tx', key: H(1), value: null }]);
    const burst = await get(`?since=${since}`);
    assert.equal(burst.body.patches.length, 2, 'a burst is answered with every patch');
    for (const p of burst.body.patches) page = applyPatch(page, p);
    assert.deepEqual(page, hub.state());

    // A held request is answered with a snapshot when the state is reset.
    const beforeReset = hub.snapshot().seq;
    const resetHeld = get(`?since=${beforeReset}&wait=20`);
    await new Promise((r) => setTimeout(r, 50));
    hub.reset(config, emptyState());
    assert.ok((await resetHeld).body.snapshot, 'a reset sends held requests a snapshot');

    // CORS.
    const pre = await fetch(`${base}/poll`, {
      method: 'OPTIONS',
      headers: { Origin: 'https://example.com', 'Access-Control-Request-Headers': 'ngrok-skip-browser-warning' },
    });
    assert.equal(pre.status, 204);
    assert.equal(pre.headers.get('access-control-allow-origin'), '*');
    assert.match(pre.headers.get('access-control-allow-headers'), /ngrok-skip-browser-warning/i);
    assert.match(pre.headers.get('access-control-allow-headers'), /content-type/i);
    assert.match(pre.headers.get('access-control-allow-methods'), /GET/);
    assert.equal(pre.headers.get('access-control-max-age'), '7200');
    const ok = await get('?since=0', { 'ngrok-skip-browser-warning': '1' });
    assert.equal(ok.res.headers.get('access-control-allow-origin'), '*');
    assert.match(ok.res.headers.get('access-control-allow-headers'), /ngrok-skip-browser-warning/i);
    assert.equal(ok.res.headers.get('cache-control'), 'no-store');
    assert.match(ok.res.headers.get('content-type'), /application\/json/);

    // The other routes are unchanged.
    assert.equal((await fetch(`${base}/health`)).status, 200);
    assert.equal((await fetch(`${base}/state`)).status, 200);
    assert.equal((await fetch(`${base}/nope`)).status, 404);
    assert.equal((await fetch(`${base}/state`, { method: 'OPTIONS' })).headers.get('access-control-max-age'), '86400');

    // A client that disconnects mid-hold leaves no waiter and no timer.
    const timersBefore = timers();
    const ac = new AbortController();
    const dropped = fetch(`${base}/poll?since=${hub.snapshot().seq}&wait=25`, { signal: ac.signal }).catch(() => null);
    await new Promise((r) => setTimeout(r, 100));
    assert.equal(hub.pollers(), 1);
    assert.equal(timers(), timersBefore + 1, 'one timer while held');
    ac.abort();
    await dropped;
    await new Promise((r) => setTimeout(r, 100));
    assert.equal(hub.pollers(), 0, 'the waiter is gone after the disconnect');
    assert.equal(timers(), timersBefore, 'no timer is left');

    // Closing the hub releases held requests.
    const closing = get(`?since=${hub.snapshot().seq}&wait=25`);
    await new Promise((r) => setTimeout(r, 50));
    hub.close();
    assert.deepEqual((await closing).body.patches, []);
    assert.equal(hub.pollers(), 0);
  } finally {
    hub.close();
    server.closeAllConnections();
    await new Promise((r) => server.close(r));
  }
});

await checkAsync('hub.poll: a ring overflow gives a snapshot and an aborted signal resolves null', async () => {
  const hub = createHub();
  const config = { timing: { genesisMs: 1, slotSec: 12, epochSlots: 6, l1SlotSec: 12, proofSubmissionEpochs: 1 } };
  hub.reset(config, emptyState());
  const first = hub.publish([{ kind: 'tx', key: H(1), value: { hash: H(1), receivedAt: 1, block: null } }]);
  for (let i = 0; i < 5100; i++) hub.publish([{ kind: 'tx', key: H(2), value: { hash: H(2), receivedAt: i, block: null } }]);
  const body = await hub.poll(first, 1);
  assert.ok(body.snapshot, 'more patches than the buffer holds: a snapshot');
  const ac = new AbortController();
  ac.abort();
  assert.equal(await hub.poll(hub.snapshot().seq, 1, ac.signal), null);
  hub.close();
});

if (failures.length) {
  process.stderr.write(`${failures.length} failed, ${passed} passed\n${failures.map((f) => `FAIL ${f}`).join('\n')}\n`);
  process.exit(1);
}
process.stdout.write(`${passed} checks passed\n`);
