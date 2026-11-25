// Folds log events into the stream's state (aztec-turbo/PROTOCOL.md) and emits the ops that change it.
// The reducer from web/lib/state.js is the reference for how ops apply; the engine keeps a second copy of the state
// in it, so the entities it evicts under the caps are exactly the ones a client drops, and it sends explicit drops.
import { applyPatch, emptyState, KINDS } from '../web/lib/state.js';

const MAX_INDEX = 5000;

export const ERRORS = {
  deadline: 'The proof did not land on L1 before the submission deadline.',
  failed: "The prover could not finish this epoch's proof.",
  pruned: "The chain was pruned before this epoch's proof reached L1, so its checkpoints no longer exist.",
};

const OPEN_STATUSES = new Set(['collecting', 'inputs', 'awaiting', 'proving', 'proved']);
const IN_PROGRESS = new Set(['inputs', 'awaiting', 'proving', 'proved']);
const zeroTip = () => ({ block: 0, checkpoint: 0, slot: 0 });
const newPhase = () => ({ start: null, end: null });

function newEpoch(number) {
  return {
    number,
    firstCheckpoint: null,
    lastCheckpoint: null,
    txCount: 0,
    status: 'collecting',
    phases: { inputs: newPhase(), awaiting: newPhase(), proving: newPhase(), submitting: newPhase() },
    steps: null,
    inputBytes: null,
    l1: null,
    error: null,
  };
}

/**
 * Creates an engine.
 * @param {{epochSlots: number}} opts
 * @returns {{
 *   handle(event: object, at: number): void,
 *   flush(): object[]|null,
 *   state(): object,
 *   reset(): void }}
 *   `handle` applies an event stamped with time `at` (Unix ms); `flush` returns the ops accumulated since the last
 *   flush (including drops of evicted entities), or null if nothing changed; `state` is the reducer's view as of the
 *   last flush.
 */
/**
 * @param {{ epochSlots: number, awaitProver?: boolean }} options `awaitProver`: an epoch whose input is built waits in
 * `awaiting` until a `jobTaken` event says an agent took its job (live mode with a broker to ask); otherwise it
 * goes straight to `proving`.
 */
export function createEngine({ epochSlots, awaitProver = false }) {
  let st; // working copy, mutated as events apply
  let reducer; // reducer's copy, advanced on flush
  let seq;
  let ops;
  let touched;
  let ckpts; // checkpoint number -> {slot, firstBlock, lastBlock, txCount}
  let receipts; // L1 tx hash -> {l1Block, gasUsed, at}
  let sessions; // session uuid -> epoch number
  // After a prune to checkpoint P the chain restarts at P + 1. A publish of a higher checkpoint logged before that one
  // is a checkpoint the prune removed whose receipt came in after it, so it is ignored.
  let restartAt;
  let unmined; // hashes of txs whose block a prune removed, until the tx pool says what it did with them

  function reset() {
    restartAt = null;
    unmined = new Set();
    st = emptyState();
    reducer = emptyState();
    seq = 0;
    ops = [];
    touched = new Set();
    ckpts = new Map();
    receipts = new Map();
    sessions = new Map();
  }
  reset();

  const epochOfSlot = (slot) => Math.floor(slot / epochSlots);

  function put(kind, key, value) {
    key = String(key);
    st[kind][key] = value;
    ops.push({ kind, key, value });
    touched.add(kind);
  }
  function drop(kind, key) {
    key = String(key);
    if (!(key in st[kind])) return;
    delete st[kind][key];
    ops.push({ kind, key, value: null });
    touched.add(kind);
  }
  function putIfChanged(kind, key, value) {
    const old = st[kind][String(key)];
    if (old && JSON.stringify(old) === JSON.stringify(value)) return;
    put(kind, key, value);
  }
  function setTips(tips) {
    if (JSON.stringify(tips) === JSON.stringify(st.tips)) return;
    st.tips = tips;
    ops.push({ kind: 'tips', key: 'tips', value: structuredClone(tips) });
  }
  function editEpoch(number, fn) {
    const e = structuredClone(st.epoch[number] ?? newEpoch(number));
    fn(e);
    putIfChanged('epoch', number, e);
  }
  function remember(map, key, value) {
    map.set(key, value);
    if (map.size > MAX_INDEX) map.delete(map.keys().next().value);
  }

  /** Creates the epoch of a new checkpoint, or reopens one that a prune left empty before it closed. */
  function openEpoch(number) {
    const e = st.epoch[number];
    if (!e) put('epoch', number, newEpoch(number));
    else if (e.status === 'pruned' && e.phases.inputs.start == null) {
      editEpoch(number, (x) => {
        x.status = 'collecting';
        x.error = null;
      });
    }
  }

  function recomputeRange(number) {
    const e = st.epoch[number];
    if (!e || e.status !== 'collecting') return;
    let first = null;
    let last = null;
    let txCount = 0;
    for (const [n, c] of ckpts) {
      if (epochOfSlot(c.slot) !== number) continue;
      if (first === null || n < first) first = n;
      if (last === null || n > last) last = n;
      txCount += c.txCount;
    }
    editEpoch(number, (x) => {
      x.firstCheckpoint = first;
      x.lastCheckpoint = last;
      x.txCount = txCount;
    });
  }

  function tipAt(block) {
    if (block <= 0) return zeroTip();
    for (const [n, c] of ckpts) {
      if (c.firstBlock <= block && block <= c.lastBlock) return { block, checkpoint: n, slot: c.slot };
    }
    for (const t of [st.tips.proven, st.tips.checkpointed, st.tips.proposed]) {
      if (t.block === block) return { ...t };
    }
    return { block, checkpoint: 0, slot: 0 };
  }

  function failEpoch(number, error, at) {
    const e = st.epoch[number];
    if (!e || !OPEN_STATUSES.has(e.status)) return;
    editEpoch(number, (x) => {
      x.status = 'failed';
      x.haltedAt = at;
      x.error = error;
    });
  }

  function pruneTo(targetBlock, at) {
    const target = tipAt(targetBlock);
    for (const [key, b] of Object.entries(st.block)) {
      if (b.number > targetBlock) drop('block', key);
    }
    for (const t of Object.values(st.tx)) {
      if (t.block !== null && t.block > targetBlock) {
        putIfChanged('tx', t.hash, { ...t, block: null });
        unmined.add(t.hash);
      }
    }
    const lostOnL1 = new Set();
    for (const [n, c] of [...ckpts]) {
      if (c.firstBlock > targetBlock) {
        if (st.checkpoint[n]?.l1) lostOnL1.add(epochOfSlot(c.slot));
        ckpts.delete(n);
        drop('checkpoint', n);
      } else if (c.lastBlock > targetBlock) {
        let txCount = 0;
        for (const b of Object.values(st.block)) {
          if (b.checkpoint === n && b.number <= targetBlock) txCount += b.txHashes.length;
        }
        c.lastBlock = targetBlock;
        c.txCount = txCount;
        if (st.checkpoint[n]) put('checkpoint', n, { ...st.checkpoint[n], lastBlock: targetBlock, txCount, l1: null });
      }
    }
    restartAt = target.checkpoint + 1;
    const tips = structuredClone(st.tips);
    tips.proposed = target;
    if (tips.checkpointed.block > targetBlock) tips.checkpointed = { ...target };
    if (tips.proven.block > targetBlock) tips.proven = { ...target };
    setTips(tips);
    const kept = new Set([...ckpts.values()].map((c) => epochOfSlot(c.slot)));
    for (const e of Object.values(st.epoch)) {
      if (e.status === 'collecting' && lostOnL1.has(e.number) && !kept.has(e.number)) {
        editEpoch(e.number, (x) => {
          x.status = 'pruned';
          x.haltedAt = at;
          x.error = ERRORS.pruned;
        });
      } else if (e.status === 'collecting') recomputeRange(e.number);
      else if (IN_PROGRESS.has(e.status) && e.lastCheckpoint !== null && e.lastCheckpoint > target.checkpoint) {
        editEpoch(e.number, (x) => {
          x.status = 'pruned';
          x.haltedAt = at;
          x.error = ERRORS.pruned;
        });
      }
    }
  }

  function setProven(checkpoint) {
    if (checkpoint <= st.tips.proven.checkpoint) return;
    const c = ckpts.get(checkpoint);
    if (!c) return;
    const proven = { block: c.lastBlock, checkpoint, slot: c.slot };
    const tips = structuredClone(st.tips);
    tips.proven = proven;
    if (tips.checkpointed.block < proven.block) tips.checkpointed = { ...proven };
    if (tips.proposed.block < proven.block) tips.proposed = { ...proven };
    setTips(tips);
  }

  const handlers = {
    poolPrune(ev) {
      for (const hash of ev.all ? unmined : ev.dropped) drop('tx', hash);
      unmined = new Set();
    },

    poolDrop(ev) {
      for (const hash of ev.hashes) {
        if (st.tx[hash]?.block == null) drop('tx', hash);
      }
    },

    tx(ev, at) {
      if (st.tx[ev.hash]) return;
      put('tx', ev.hash, { hash: ev.hash, receivedAt: at, block: null });
    },

    block(ev, at) {
      const old = st.block[ev.number];
      if (old && old.checkpoint === ev.checkpoint && old.txHashes.join() === ev.txHashes.join()) return;
      if (st.tips.proposed.block > 0 && ev.number <= st.tips.proposed.block) pruneTo(ev.number - 1, at);
      put('block', ev.number, {
        number: ev.number,
        checkpoint: ev.checkpoint,
        slot: ev.slot,
        txHashes: ev.txHashes,
        builtAt: at,
      });
      for (const hash of ev.txHashes) {
        const t = st.tx[hash] ?? { hash, receivedAt: at, block: null };
        putIfChanged('tx', hash, { ...t, block: ev.number });
      }
      const c = ckpts.get(ev.checkpoint);
      if (c && c.slot === ev.slot && c.lastBlock < ev.number) {
        c.lastBlock = ev.number;
        c.txCount += ev.txHashes.length;
      } else {
        remember(ckpts, ev.checkpoint, {
          slot: ev.slot,
          firstBlock: ev.number,
          lastBlock: ev.number,
          txCount: ev.txHashes.length,
        });
      }
      const k = ckpts.get(ev.checkpoint);
      putIfChanged('checkpoint', ev.checkpoint, {
        number: ev.checkpoint,
        slot: k.slot,
        firstBlock: k.firstBlock,
        lastBlock: k.lastBlock,
        txCount: k.txCount,
        l1: st.checkpoint[ev.checkpoint]?.l1 ?? null,
      });
      setTips({ ...st.tips, proposed: { block: ev.number, checkpoint: ev.checkpoint, slot: ev.slot } });
      const epoch = epochOfSlot(ev.slot);
      openEpoch(epoch);
      recomputeRange(epoch);
    },

    mined(ev, at) {
      remember(receipts, ev.txHash, { l1Block: ev.l1Block, gasUsed: ev.gasUsed, at });
    },

    published(ev, at) {
      if (restartAt !== null) {
        if (ev.checkpoint > restartAt) return;
        if (ev.checkpoint === restartAt) restartAt = null;
      }
      const r = receipts.get(ev.txHash);
      const l1 = { txHash: ev.txHash, l1Block: r?.l1Block ?? null, gasUsed: r?.gasUsed ?? null, at: r?.at ?? at };
      let c = ckpts.get(ev.checkpoint);
      if (!c || c.slot !== ev.slot) {
        const prev = ckpts.get(ev.checkpoint - 1)?.lastBlock ?? st.tips.checkpointed.block;
        c = { slot: ev.slot, firstBlock: prev + 1, lastBlock: prev + Math.max(1, ev.blockCount ?? 1), txCount: 0 };
        remember(ckpts, ev.checkpoint, c);
      }
      c.txCount = ev.txCount;
      putIfChanged('checkpoint', ev.checkpoint, {
        number: ev.checkpoint,
        slot: c.slot,
        firstBlock: c.firstBlock,
        lastBlock: c.lastBlock,
        txCount: c.txCount,
        l1,
      });
      putIfChanged('l1', ev.txHash, { kind: 'propose', ...l1, checkpoint: ev.checkpoint });
      const tips = structuredClone(st.tips);
      if (ev.checkpoint > tips.checkpointed.checkpoint) {
        tips.checkpointed = { block: c.lastBlock, checkpoint: ev.checkpoint, slot: c.slot };
      }
      if (tips.proposed.block < tips.checkpointed.block) tips.proposed = { ...tips.checkpointed };
      setTips(tips);
      const epoch = epochOfSlot(c.slot);
      openEpoch(epoch);
      recomputeRange(epoch);
    },

    proven(ev) {
      const covering = Object.values(st.epoch).some(
        (e) => e.status === 'proved' && e.lastCheckpoint !== null && e.lastCheckpoint >= ev.checkpoint,
      );
      if (!covering) setProven(ev.checkpoint);
    },

    epochClosed(ev, at) {
      if (ev.epoch === null) return;
      sessions.set(ev.uuid, ev.epoch);
      const numbers = ev.checkpoints.map((c) => c.number);
      editEpoch(ev.epoch, (e) => {
        if (e.status === 'collecting') {
          e.status = 'inputs';
          e.phases.inputs.start = at;
          if (numbers.length) {
            e.firstCheckpoint = Math.min(...numbers);
            e.lastCheckpoint = Math.max(...numbers);
            let txCount = 0;
            for (const n of numbers) txCount += ckpts.get(n)?.txCount ?? 0;
            e.txCount = txCount;
          }
        }
      });
    },

    inputs(ev, at) {
      editEpoch(ev.epoch, (e) => {
        if (e.status !== 'collecting' && e.status !== 'inputs') return;
        e.phases.inputs.start ??= at - Math.round(ev.durationMs ?? 0);
        e.phases.inputs.end = at;
        e.inputBytes = ev.bytes;
        if (awaitProver) {
          e.status = 'awaiting';
          e.phases.awaiting = { start: at, end: null };
        } else {
          e.status = 'proving';
          e.phases.proving.start = at;
        }
      });
    },

    jobQueued(ev) {
      editEpoch(ev.epoch, (e) => {
        if (OPEN_STATUSES.has(e.status)) e.jobId = ev.jobId;
      });
    },

    jobTaken(ev, at) {
      editEpoch(ev.epoch, (e) => {
        if (e.status !== 'awaiting') return;
        e.status = 'proving';
        e.phases.awaiting.end = at;
        e.phases.proving.start = at;
      });
    },

    steps(ev) {
      editEpoch(ev.epoch, (e) => {
        if (OPEN_STATUSES.has(e.status)) e.steps = ev.steps;
      });
    },

    submitting(ev, at) {
      const open = Object.values(st.epoch).filter((e) => ['inputs', 'awaiting', 'proving'].includes(e.status));
      const e =
        open.find((x) => x.lastCheckpoint === ev.toCheckpoint) ??
        open.sort((a, b) => b.number - a.number)[0];
      if (!e) return;
      editEpoch(e.number, (x) => {
        x.status = 'proved';
        if (x.phases.awaiting?.start != null) x.phases.awaiting.end ??= at;
        x.phases.proving.start ??= x.phases.awaiting?.end ?? x.phases.inputs.end ?? at;
        x.phases.proving.end = at;
        x.phases.submitting.start = at;
      });
    },

    proofPublished(ev, at) {
      const r = receipts.get(ev.txHash);
      const l1 = { txHash: ev.txHash, l1Block: r?.l1Block ?? null, gasUsed: ev.gasUsed ?? r?.gasUsed ?? null, at: r?.at ?? at };
      if (ev.epoch === null) return;
      putIfChanged('l1', ev.txHash, { kind: 'proof', ...l1, epoch: ev.epoch });
      editEpoch(ev.epoch, (e) => {
        if (!OPEN_STATUSES.has(e.status)) return;
        e.status = 'verified';
        e.phases.submitting.start ??= e.phases.proving.end ?? at;
        e.phases.proving.end ??= e.phases.submitting.start;
        e.phases.submitting.end = at;
        e.l1 = l1;
        e.error = null;
      });
      if (ev.toCheckpoint !== null) setProven(ev.toCheckpoint);
    },

    sessionExit(ev, at) {
      const epoch = sessions.get(ev.uuid);
      if (epoch === undefined) return;
      if (ev.state === 'timed-out') failEpoch(epoch, ERRORS.deadline, at);
      else if (ev.state === 'failed') failEpoch(epoch, ERRORS.failed, at);
    },

    sessionDeadline(ev, at) {
      const epoch = sessions.get(ev.uuid);
      if (epoch !== undefined) failEpoch(epoch, ERRORS.deadline, at);
    },

    prune(ev, at) {
      if (ev.afterBlock !== undefined) {
        pruneTo(ev.proposedOnly ? Math.max(ev.afterBlock, st.tips.checkpointed.block) : ev.afterBlock, at);
      } else {
        const c = ckpts.get(ev.afterCheckpoint);
        if (c) pruneTo(c.lastBlock, at);
        else if (ev.afterCheckpoint === 0) pruneTo(0, at);
        else if (ev.afterCheckpoint <= st.tips.proven.checkpoint) pruneTo(st.tips.proven.block, at);
      }
    },
  };

  return {
    handle(event, at) {
      handlers[event.type]?.(event, at);
    },
    flush() {
      if (!ops.length) return null;
      const out = ops;
      ops = [];
      reducer = applyPatch(reducer, { seq: ++seq, ops: out });
      for (const kind of touched) {
        for (const key of Object.keys(st[kind])) {
          if (!(key in reducer[kind])) {
            delete st[kind][key];
            out.push({ kind, key, value: null });
          }
        }
      }
      touched = new Set();
      return out;
    },
    state: () => reducer,
    reset,
  };
}

export { KINDS };
