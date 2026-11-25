// Holds the served state and fans it out to SSE clients: a snapshot first, then patches, with a ring buffer for
// Last-Event-ID resumes and a tick every 15 s. The wire format is aztec-turbo/PROTOCOL.md.
import { applyPatch, applySnapshot, emptyState } from '../web/lib/state.js';

export const TICK_MS = 15_000;
export const POLL_WAIT_DEFAULT_S = 25;
export const POLL_WAIT_MAX_S = 25;
const RING = 5000;
const MAX_BUFFERED = 4 << 20;

export const SSE_HEADERS = {
  'Content-Type': 'text/event-stream; charset=utf-8',
  'Cache-Control': 'no-cache, no-transform',
  Connection: 'keep-alive',
  'X-Accel-Buffering': 'no',
  'Access-Control-Allow-Origin': '*',
};

const frame = (event, data, id) => `${id === undefined ? '' : `id: ${id}\n`}event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;

/**
 * Creates a hub.
 * @param {{now?: () => number, tickMs?: number}} [opts]
 * @returns {{
 *   reset(config: object|null, state?: object): void,
 *   publish(ops: object[], serverTime?: number): number|null,
 *   snapshot(): object|null,
 *   connect(res: import('node:http').ServerResponse, lastEventId?: number|null): void,
 *   poll(since: number|null, waitSec?: number, signal?: AbortSignal): Promise<object|null>,
 *   pollers(): number,
 *   clients(): number,
 *   state(): object,
 *   close(): void }}
 *   `reset` replaces config and state and sends a new snapshot to every client (they wait if `config` is null);
 *   `publish` applies ops as one patch; `connect` attaches a response to the stream. `poll` answers a long-polling
 *   request: a snapshot body, a body with the patches after `since`, or, once nothing has changed for `waitSec`
 *   seconds (default 25, clamped to 1..25), a body with no patches; it resolves with null if `signal` aborts first.
 */
export function createHub(opts = {}) {
  const now = opts.now ?? Date.now;
  // Patch ids restart from the clock at every start, so an id from an earlier run never falls inside the ring.
  let seq = Math.floor(now() / 1000);
  let config = null;
  let state = emptyState();
  let ring = [];
  const clients = new Set();
  const waiting = new Set();
  const pending = new Set();

  const write = (res, text) => {
    if (res.destroyed || res.writableEnded) return;
    if (res.writableLength > MAX_BUFFERED) {
      res.end();
      return;
    }
    res.write(text);
  };

  function snapshot() {
    if (!config) return null;
    const { tips, tx, block, checkpoint, epoch, l1 } = state;
    return { v: 1, seq, serverTime: now(), config, state: { tips, tx, block, checkpoint, epoch, l1 } };
  }

  function sendSnapshot(res) {
    write(res, frame('snapshot', snapshot()));
  }

  function attach(res) {
    clients.add(res);
    res.on('close', () => {
      clients.delete(res);
      waiting.delete(res);
    });
  }

  function pollBody(since) {
    const first = ring.length ? ring[0].seq : seq + 1;
    if (!(since > 0) || since > seq || since < first - 1) return { seq, serverTime: now(), snapshot: snapshot() };
    const patches = ring.filter((p) => p.seq > since).map((p) => p.patch);
    return patches.length ? { seq, serverTime: now(), patches } : null;
  }

  const emptyBody = () => ({ seq, serverTime: now(), patches: [] });

  function releasePollers(bodyFor) {
    for (const waiter of [...pending]) {
      const body = bodyFor(waiter.since);
      if (body) waiter.finish(body);
    }
  }

  const timer = setInterval(() => {
    const text = frame('tick', { serverTime: now() });
    for (const res of clients) write(res, text);
  }, opts.tickMs ?? TICK_MS);
  timer.unref?.();

  return {
    reset(nextConfig, nextState) {
      config = nextConfig;
      state = nextState ? applySnapshot(emptyState(), { state: nextState, config: nextConfig, seq }) : emptyState();
      seq += 1;
      state.seq = seq;
      ring = [];
      if (!config) return;
      releasePollers(() => ({ seq, serverTime: now(), snapshot: snapshot() }));
      for (const res of waiting) clients.add(res);
      waiting.clear();
      for (const res of clients) sendSnapshot(res);
    },

    publish(ops, serverTime = now()) {
      if (!ops?.length) return null;
      seq += 1;
      const patch = { seq, serverTime, ops };
      state = applyPatch(state, patch);
      const text = frame('patch', patch, seq);
      ring.push({ seq, text, patch });
      if (ring.length > RING) ring.splice(0, ring.length - RING);
      if (config) {
        for (const res of clients) write(res, text);
        releasePollers(pollBody);
      }
      return seq;
    },

    snapshot,

    connect(res, lastEventId = null) {
      res.writeHead(200, SSE_HEADERS);
      res.write('retry: 3000\n\n');
      if (!config) {
        res.write(': waiting for the first checkpoint\n\n');
        waiting.add(res);
        attach(res);
        return;
      }
      const first = ring.length ? ring[0].seq : seq + 1;
      if (Number.isFinite(lastEventId) && lastEventId !== null && lastEventId <= seq && lastEventId >= first - 1) {
        for (const p of ring) if (p.seq > lastEventId) write(res, p.text);
      } else {
        sendSnapshot(res);
      }
      attach(res);
    },

    poll(since, waitSec = POLL_WAIT_DEFAULT_S, signal) {
      if (signal?.aborted) return Promise.resolve(null);
      const body = config ? pollBody(since) : null;
      if (body) return Promise.resolve(body);
      const wait = Math.min(POLL_WAIT_MAX_S, Math.max(1, Number.isFinite(waitSec) ? waitSec : POLL_WAIT_DEFAULT_S));
      return new Promise((resolve) => {
        const waiter = { since };
        const settle = (value) => {
          clearTimeout(waiter.timer);
          signal?.removeEventListener('abort', onAbort);
          pending.delete(waiter);
          resolve(value);
        };
        const onAbort = () => settle(null);
        waiter.finish = settle;
        waiter.timer = setTimeout(() => settle(emptyBody()), wait * 1000);
        signal?.addEventListener('abort', onAbort, { once: true });
        pending.add(waiter);
      });
    },

    pollers: () => pending.size,
    clients: () => clients.size + waiting.size,
    state: () => state,
    close() {
      clearInterval(timer);
      for (const waiter of [...pending]) waiter.finish(emptyBody());
      for (const res of [...clients, ...waiting]) res.end();
    },
  };
}
