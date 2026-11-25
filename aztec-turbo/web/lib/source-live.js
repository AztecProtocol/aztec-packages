// Live data source: an EventSource on `${url}/stream` feeding the state reducer. It never throws to the page.
import { emptyState, applySnapshot, applyPatch } from './state.js';

const RECONNECT_WINDOW_MS = 30000;
const RETRY_MS = 20000;

/**
 * The listener fan-out and reducer shared by the live and mock sources.
 * @param {string} endpoint Shown by the page when the connection is closed.
 * @returns {{subscribe: Function, ingest: Function, setStatus: Function, getState: Function, getMeta: Function,
 *   clear: Function}}
 */
export function createFeed(endpoint) {
  let state = emptyState();
  let status = 'connecting';
  let serverOffsetMs = 0;
  let lastOps = null;
  const listeners = new Set();

  const getMeta = () => ({ status, endpoint, serverOffsetMs, lastOps });
  function notify() {
    const meta = getMeta();
    for (const fn of [...listeners]) {
      try {
        fn(state, meta);
      } catch (err) {
        console.error('turbo source listener failed', err);
      }
    }
  }
  const observeTime = (serverTime) => {
    if (typeof serverTime === 'number') serverOffsetMs = serverTime - Date.now();
  };

  return {
    getState: () => state,
    getMeta,
    subscribe(listener) {
      listeners.add(listener);
      try {
        listener(state, getMeta());
      } catch (err) {
        console.error('turbo source listener failed', err);
      }
      return () => listeners.delete(listener);
    },
    setStatus(next) {
      if (next === status) return;
      status = next;
      notify();
    },
    /** Applies a `snapshot`, `patch` or `tick` message's data. */
    ingest(event, data) {
      observeTime(data?.serverTime);
      if (event === 'snapshot') {
        if (data.v !== 1) {
          console.warn(`turbo source: unsupported stream version ${data.v}`);
          return;
        }
        state = applySnapshot(state, data);
        lastOps = null;
        status = 'open';
        notify();
      } else if (event === 'patch') {
        const next = applyPatch(state, data);
        if (next === state) return;
        state = next;
        lastOps = data.ops ?? null;
        notify();
      }
    },
    clear: () => listeners.clear(),
  };
}

/**
 * Creates a source reading the telemetry provider's SSE stream. Statuses: `connecting` until the first snapshot,
 * `open`, `reconnecting` (an open connection broke; data is kept while EventSource retries, up to 30 s), `closed`
 * (a new connection is attempted every 20 s; data is kept).
 * @param {{url: string, EventSource?: typeof EventSource, setTimeout?: Function, clearTimeout?: Function}} options
 *   `url` is the provider's base URL. The other fields exist for tests.
 * @returns {{subscribe: (listener: (state: object, meta: object) => void) => () => void, close: () => void,
 *   getState: () => object, getMeta: () => object}}
 */
export function createLiveSource({ url, EventSource: ES = globalThis.EventSource, setTimeout: setT = globalThis.setTimeout, clearTimeout: clearT = globalThis.clearTimeout }) {
  const base = String(url ?? '').replace(/\/+$/, '');
  const feed = createFeed(base);
  let es = null;
  let reconnectTimer = null;
  let retryTimer = null;
  let closedByPage = false;
  let firstAttempt = true;

  function dropConnection() {
    if (es) {
      try {
        es.close();
      } catch {}
      es = null;
    }
  }

  function giveUp() {
    clearT(reconnectTimer);
    reconnectTimer = null;
    dropConnection();
    feed.setStatus('closed');
    clearT(retryTimer);
    retryTimer = setT(connect, RETRY_MS);
  }

  function connect() {
    if (closedByPage) return;
    dropConnection();
    clearT(retryTimer);
    retryTimer = null;
    const wasFirst = firstAttempt;
    firstAttempt = false;
    if (wasFirst) feed.setStatus('connecting');
    try {
      if (typeof ES !== 'function') throw new Error('EventSource is not available');
      es = new ES(`${base}/stream`);
    } catch (err) {
      console.warn('turbo source: cannot connect', err);
      giveUp();
      return;
    }
    const mine = es;
    const handle = (event) => (msg) => {
      if (mine !== es) return;
      try {
        const data = JSON.parse(msg.data);
        if (event === 'snapshot') {
          clearT(reconnectTimer);
          reconnectTimer = null;
        }
        feed.ingest(event, data);
      } catch (err) {
        console.warn(`turbo source: bad ${event} message`, err);
      }
    };
    for (const event of ['snapshot', 'patch', 'tick']) mine.addEventListener(event, handle(event));
    mine.onerror = () => {
      if (mine !== es || closedByPage) return;
      const { status } = feed.getMeta();
      if (status === 'open') {
        feed.setStatus('reconnecting');
        reconnectTimer = setT(giveUp, RECONNECT_WINDOW_MS);
      } else if (status === 'reconnecting') {
        if (mine.readyState === 2) {
          dropConnection();
          setT(connect, 2000);
        }
      } else {
        giveUp();
      }
    };
  }

  connect();

  return {
    getState: feed.getState,
    getMeta: feed.getMeta,
    subscribe: feed.subscribe,
    close() {
      closedByPage = true;
      clearT(reconnectTimer);
      clearT(retryTimer);
      dropConnection();
      feed.clear();
    },
  };
}
