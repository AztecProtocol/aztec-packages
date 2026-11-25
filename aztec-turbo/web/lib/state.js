// The stream's state reducer. Pure ES module, no DOM; also imported by the telemetry provider and the mock network.
// The wire format is specified in aztec-turbo/PROTOCOL.md.
//
// State shape (plain objects, never mutated):
//   { config, seq, serverTime,
//     tips:       { proposed, checkpointed, proven }   each { block, checkpoint, slot }
//     tx:         { [hash]: Tx }
//     block:      { [number]: Block }
//     checkpoint: { [number]: Checkpoint }
//     epoch:      { [number]: Epoch }
//     l1:         { [txHash]: L1Tx } }
// applyPatch/applySnapshot return a new top-level object. A kind's map keeps its reference unless a patch touched
// it, so a section can skip work with `state.epoch === prev.epoch`.

/** Retention caps per kind: the oldest entities beyond the cap are dropped. */
export const CAPS = { tx: 500, block: 300, checkpoint: 120, epoch: 20, l1: 60 };

/** The map kinds, in the order the protocol lists them. */
export const KINDS = ['tx', 'block', 'checkpoint', 'epoch', 'l1'];

/** Epoch statuses in lifecycle order; the last three are terminal. */
export const EPOCH_STATUSES = ['collecting', 'inputs', 'awaiting', 'proving', 'proved', 'verified', 'failed', 'pruned'];

const zeroTip = () => ({ block: 0, checkpoint: 0, slot: 0 });

/** @returns {object} A state with no data and no config. */
export function emptyState() {
  return {
    config: null,
    seq: 0,
    serverTime: 0,
    tips: { proposed: zeroTip(), checkpointed: zeroTip(), proven: zeroTip() },
    tx: {},
    block: {},
    checkpoint: {},
    epoch: {},
    l1: {},
  };
}

// Sort key: larger is newer. Block, checkpoint and epoch order by number; tx by arrival; l1 by landing time.
function orderOf(kind, key, entity) {
  if (kind === 'tx') return entity.receivedAt ?? 0;
  if (kind === 'l1') return entity.at ?? 0;
  return Number(key);
}

function compareAsc(kind, map) {
  return (a, b) => {
    const d = orderOf(kind, a, map[a]) - orderOf(kind, b, map[b]);
    return d !== 0 ? d : a < b ? -1 : a > b ? 1 : 0;
  };
}

function trim(kind, map) {
  const keys = Object.keys(map);
  const excess = keys.length - CAPS[kind];
  if (excess <= 0) return map;
  keys.sort(compareAsc(kind, map));
  const out = { ...map };
  for (let i = 0; i < excess; i++) delete out[keys[i]];
  return out;
}

/**
 * Replaces the whole state with a snapshot message's contents.
 * @param {object} state The previous state (unused except for symmetry with applyPatch).
 * @param {{v:number, seq:number, serverTime:number, config:object, state:object}} snapshot
 * @returns {object} A new state.
 */
export function applySnapshot(state, snapshot) {
  const s = snapshot.state ?? {};
  const next = emptyState();
  next.config = snapshot.config ?? null;
  next.seq = snapshot.seq ?? 0;
  next.serverTime = snapshot.serverTime ?? 0;
  if (s.tips) {
    next.tips = {
      proposed: { ...zeroTip(), ...s.tips.proposed },
      checkpointed: { ...zeroTip(), ...s.tips.checkpointed },
      proven: { ...zeroTip(), ...s.tips.proven },
    };
  }
  for (const kind of KINDS) next[kind] = trim(kind, { ...(s[kind] ?? {}) });
  return next;
}

/**
 * Applies a patch message. Idempotent: a patch whose seq is not above the state's seq changes nothing and returns
 * the same state object; otherwise ops are set/drop operations on whole entities, so reapplying them is harmless.
 * @param {object} state
 * @param {{seq?:number, serverTime?:number, ops:{kind:string, key:string, value:object|null}[]}} patch
 * @returns {object} The same state if the patch is stale, else a new state.
 */
export function applyPatch(state, patch) {
  if (typeof patch.seq === 'number' && patch.seq <= state.seq) return state;
  const next = { ...state };
  const touched = new Set();
  for (const op of patch.ops ?? []) {
    if (!op || typeof op.kind !== 'string') continue;
    if (op.kind === 'tips') {
      if (op.value) next.tips = { ...state.tips, ...op.value };
      continue;
    }
    if (!(op.kind in CAPS) || op.key == null) continue;
    const key = String(op.key);
    if (!touched.has(op.kind)) {
      next[op.kind] = { ...state[op.kind] };
      touched.add(op.kind);
    }
    if (op.value == null) delete next[op.kind][key];
    else next[op.kind][key] = op.value;
  }
  for (const kind of touched) next[kind] = trim(kind, next[kind]);
  if (typeof patch.seq === 'number') next.seq = patch.seq;
  if (typeof patch.serverTime === 'number') next.serverTime = Math.max(state.serverTime, patch.serverTime);
  return next;
}

const timingOf = (x) => x?.timing ?? x?.config?.timing ?? x;

/**
 * Start of a slot.
 * @param {object} timing `config.timing`; a config or a state is accepted too.
 * @param {number} slot
 * @returns {number} Unix ms.
 */
export function slotStartMs(timing, slot) {
  const t = timingOf(timing);
  return t.genesisMs + slot * t.slotSec * 1000;
}

/** End of a slot (the start of the next). */
export function slotEndMs(timing, slot) {
  return slotStartMs(timing, slot + 1);
}

/**
 * The slot running at a given time (0 before genesis).
 * @param {object} timing
 * @param {number} [nowMs] Unix ms; defaults to Date.now().
 */
export function currentSlot(timing, nowMs = Date.now()) {
  const t = timingOf(timing);
  return Math.max(0, Math.floor((nowMs - t.genesisMs) / (t.slotSec * 1000)));
}

/** The epoch a slot belongs to. */
export function epochOfSlot(timing, slot) {
  return Math.floor(slot / timingOf(timing).epochSlots);
}

/** The epoch running at a given time. */
export function currentEpoch(timing, nowMs = Date.now()) {
  return epochOfSlot(timing, currentSlot(timing, nowMs));
}

/** First slot of an epoch. */
export function epochFirstSlot(timing, epoch) {
  return epoch * timingOf(timing).epochSlots;
}

/** Start time of an epoch. */
export function epochStartMs(timing, epoch) {
  return slotStartMs(timing, epochFirstSlot(timing, epoch));
}

/** End time of an epoch (the start of the next). */
export function epochEndMs(timing, epoch) {
  return epochStartMs(timing, epoch + 1);
}

/**
 * The time by which an epoch's proof must have landed on L1. The rollup accepts it until the end of epoch
 * `epoch + proofSubmissionEpochs`, but the nodes prune one L1 block earlier, as soon as the next block would cross
 * that time, so a proof must be mined at least one L1 slot before it.
 * @param {object} timing
 * @param {number} epoch
 * @returns {number} Unix ms.
 */
export function epochDeadlineMs(timing, epoch) {
  const t = timingOf(timing);
  return epochEndMs(t, epoch + t.proofSubmissionEpochs) - (t.l1SlotSec ?? 0) * 1000;
}

/**
 * A transaction's status derived from the tips: `pending` (no block), `proposed` (in a block), `checkpointed`
 * (its checkpoint is on L1), `proven`. Null if the stream does not know the hash.
 * @param {object} state
 * @param {string} hash
 * @returns {'pending'|'proposed'|'checkpointed'|'proven'|null}
 */
export function txStatus(state, hash) {
  const tx = state.tx[hash] ?? state.tx[String(hash).toLowerCase()];
  if (!tx) return null;
  if (tx.block == null) return 'pending';
  if (tx.block <= state.tips.proven.block) return 'proven';
  if (tx.block <= state.tips.checkpointed.block) return 'checkpointed';
  return 'proposed';
}

/**
 * All entities of a kind, oldest first.
 * @param {object} state
 * @param {'tx'|'block'|'checkpoint'|'epoch'|'l1'} kind
 */
export function list(state, kind) {
  const map = state[kind];
  return Object.keys(map)
    .sort(compareAsc(kind, map))
    .map((k) => map[k]);
}

/**
 * The `n` newest entities of a kind, newest first.
 * @param {object} state
 * @param {'tx'|'block'|'checkpoint'|'epoch'|'l1'} kind
 * @param {number} n
 */
export function recent(state, kind, n) {
  const all = list(state, kind);
  return all.slice(Math.max(0, all.length - n)).reverse();
}
