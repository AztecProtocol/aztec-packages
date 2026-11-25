// Parses the aztec-node log lines pod A writes and turns the ones the page cares about into events.
// Pure functions, no I/O. A line looks like `[18:52:11.004] INFO: <module> <message> {json}`.

const LINE_RE = /^\[(\d\d):(\d\d):(\d\d)\.(\d\d\d)\] ([A-Z]+): (.*)$/;
const SKIPPED_LEVELS = new Set(['DEBUG', 'TRACE', 'VERBOSE']);
const HEX64 = '0x[0-9a-fA-F]{64}';

/**
 * Parses one log line.
 * @param {string} line
 * @returns {{tod: number, level: string, text: string, data: object|null}|null} `tod` is the local time of day in
 *   ms; `text` is the module and message without the trailing JSON. Null for lines that do not start with a
 *   timestamp (continuation lines of multi-line warnings, banners).
 */
export function parseLine(line) {
  if (line.charCodeAt(0) !== 91) return null;
  const m = LINE_RE.exec(line);
  if (!m) return null;
  const tod = ((+m[1] * 60 + +m[2]) * 60 + +m[3]) * 1000 + +m[4];
  let text = m[6];
  let data = null;
  if (text.endsWith('}')) {
    let from = text.indexOf(' {');
    for (let tries = 0; from !== -1 && tries < 4; tries++) {
      try {
        data = JSON.parse(text.slice(from + 1));
        text = text.slice(0, from);
        break;
      } catch {
        from = text.indexOf(' {', from + 1);
      }
    }
  }
  return { tod, level: m[5], text, data };
}

const num = (v) => (v == null || v === '' ? null : Number(v));
const lower = (s) => (typeof s === 'string' ? s.toLowerCase() : s);

const RULES = [
  [/ Received tx (0x[0-9a-fA-F]+) in /, (m, d) => ({ type: 'tx', hash: lower(d?.txHash ?? m[1]) })],
  [
    / Handled prune to block \d+: \d+ txs restored to pending/,
    (m, d) => ({ type: 'poolPrune', dropped: [...(d?.txHashesInvalid ?? []), ...(d?.txHashesEvicted ?? [])].map(lower) }),
  ],
  [/ Handled prune to block \d+ with deleteAllTxs/, () => ({ type: 'poolPrune', all: true })],
  [
    / (?:Evict(?:ed|ing) \d+ .*txs|Deleted \d+ failed txs)/,
    (m, d) => {
      const hashes = d?.txsToEvict ?? d?.txHashes;
      return Array.isArray(hashes) && hashes.length ? { type: 'poolDrop', hashes: hashes.map(lower) } : null;
    },
  ],
  [
    / Built block (\d+) at checkpoint (\d+) for slot (\d+) with (\d+) txs/,
    (m, d) => ({
      type: 'block',
      number: +m[1],
      checkpoint: +m[2],
      slot: +m[3],
      txHashes: Array.isArray(d?.txHashes) ? d.txHashes.map(lower) : [],
    }),
  ],
  [
    /^sequencer Preparing checkpoint proposal (\d+) for target slot (\d+)/,
    (m, d) => ({
      type: 'prepare',
      checkpoint: +m[1],
      targetSlot: +m[2],
      slot: num(d?.slot),
      slotTs: num(d?.slotTs),
      nowSeconds: num(d?.nowSeconds),
    }),
  ],
  [
    new RegExp(`L1 transaction (${HEX64}) with nonce \\d+ mined`),
    (m, d) => {
      const r = d?.receipt;
      if (!r || r.status !== 'success') return null;
      return { type: 'mined', txHash: lower(m[1]), l1Block: num(r.blockNumber), gasUsed: num(r.gasUsed) };
    },
  ],
  [
    / Published checkpoint (\d+) at slot (\d+) to rollup contract/,
    (m, d) => ({
      type: 'published',
      checkpoint: +m[1],
      slot: +m[2],
      txHash: lower(d?.transactionHash ?? null),
      txCount: num(d?.txCount) ?? 0,
      blockCount: num(d?.blockCount),
    }),
  ],
  [/ Updated proven chain to checkpoint (\d+)/, (m) => ({ type: 'proven', checkpoint: +m[1] })],
  [
    / Created EpochSession ([0-9a-f-]+)/,
    (m, d) => {
      const ids = (d?.checkpointIds ?? []).map((id) => String(id).split(':').map(Number));
      return {
        type: 'epochClosed',
        uuid: m[1],
        epoch: num(d?.epochNumber),
        fromSlot: num(d?.fromSlot),
        toSlot: num(d?.toSlot),
        checkpoints: ids.map(([number, slot]) => ({ number, slot })),
      };
    },
  ],
  [
    / New proving job id=(\S+:EPOCH_ZKVM_PROOF:\S+) epochNumber=(\d+)/,
    (m) => ({ type: 'jobQueued', epoch: +m[2], jobId: m[1] }),
  ],
  [
    / Built the input of epoch (\d+): (\d+) bytes/,
    (m, d) => ({ type: 'inputs', epoch: +m[1], bytes: +m[2], durationMs: num(d?.durationMs) }),
  ],
  [
    / Ran the epoch program for epoch (\d+) in (\d+) steps/,
    (m) => ({ type: 'steps', epoch: +m[1], steps: +m[2] }),
  ],
  [
    / Submitting epoch proof to L1 rollup contract/,
    (m, d) => ({ type: 'submitting', fromCheckpoint: num(d?.fromCheckpoint), toCheckpoint: num(d?.toCheckpoint) }),
  ],
  [
    / Published epoch proof to L1 rollup contract/,
    (m, d) => ({
      type: 'proofPublished',
      epoch: num(d?.epochNumber),
      txHash: lower(d?.transactionHash ?? null),
      gasUsed: num(d?.gasUsed),
      fromCheckpoint: num(d?.fromCheckpoint),
      toCheckpoint: num(d?.toCheckpoint),
    }),
  ],
  [/ Session ([0-9a-f-]+) exited with state ([a-z-]+)/, (m) => ({ type: 'sessionExit', uuid: m[1], state: m[2] })],
  [
    / EpochSession ([0-9a-f-]+) (?:hit deadline|expired before publishing)/,
    (m) => ({ type: 'sessionDeadline', uuid: m[1] }),
  ],
  [/ Error in EpochSession ([0-9a-f-]+)/, (m) => ({ type: 'sessionError', uuid: m[1] })],
  [
    / Removed (\d+) checkpoints? after checkpoint (\d+) due to /,
    (m) => ({ type: 'prune', afterCheckpoint: +m[2], removed: +m[1] }),
  ],
  [/ Chain pruned to block (\d+)/, (m) => ({ type: 'prune', afterBlock: +m[1] })],
  [
    / Pruned proposed blocks after block (\d+) abandoned by their proposer/,
    (m) => ({ type: 'prune', afterBlock: +m[1], proposedOnly: true }),
  ],
  [
    /Starting archiver sync to rollup contract (0x[0-9a-fA-F]{40})/,
    (m) => ({ type: 'chain', rollup: lower(m[1]), chainId: null }),
  ],
  [
    / FileStore is reachable/,
    (m, d) => {
      const u = /^aztec-(\d+)-\d+-(0x[0-9a-fA-F]{40})$/.exec(d?.url ?? '');
      return u ? { type: 'chain', rollup: lower(u[2]), chainId: +u[1] } : null;
    },
  ],
];

/**
 * Turns a parsed line into an event, or null when the page does not care about it.
 * @param {{level: string, text: string, data: object|null}} entry
 * @returns {object|null} `{type, ...fields}`; the types are tx, block, prepare, mined, published, proven,
 *   poolPrune, poolDrop, epochClosed, inputs, jobQueued, steps, submitting, proofPublished, sessionExit, sessionDeadline, sessionError, prune, chain.
 */
export function classify(entry) {
  if (SKIPPED_LEVELS.has(entry.level)) return null;
  for (const [re, build] of RULES) {
    const m = re.exec(entry.text);
    if (m) return build(m, entry.data, entry);
  }
  return null;
}

/**
 * Parses and classifies one line.
 * @param {string} line
 * @returns {{tod: number, event: object}|null}
 */
export function parseEvent(line) {
  const entry = parseLine(line);
  if (!entry) return null;
  const event = classify(entry);
  return event ? { tod: entry.tod, event } : null;
}
