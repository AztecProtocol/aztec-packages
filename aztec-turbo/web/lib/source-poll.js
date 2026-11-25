// Live data source over long-polling: a loop of `fetch(`${url}/poll?since=${seq}`)` feeding the state reducer. It has
// the interface and statuses of source-live.js, and works through proxies that buffer or block Server-Sent Events.
import { createFeed } from './source-live.js';

const WAIT_S = 25;
const REQUEST_TIMEOUT_MS = (WAIT_S + 10) * 1000;
const RECONNECT_WINDOW_MS = 30000;
const RECONNECT_RETRY_MS = 3000;
const RETRY_MS = 20000;
const HEADERS = { 'ngrok-skip-browser-warning': '1' };

/**
 * Creates a source reading the telemetry provider's `/poll` route. Statuses: `connecting` until the first snapshot,
 * `open`, `reconnecting` (a request failed after the source was open; data is kept while requests are retried every
 * 3 s, up to 30 s), `closed` (a new request is attempted every 20 s; data is kept).
 * @param {{url: string, fetch?: typeof fetch, setTimeout?: Function, clearTimeout?: Function}} options
 *   `url` is the provider's base URL. The other fields exist for tests.
 * @returns {{subscribe: (listener: (state: object, meta: object) => void) => () => void, close: () => void,
 *   getState: () => object, getMeta: () => object}}
 */
export function createPollSource({
  url,
  fetch: fetchFn = globalThis.fetch?.bind(globalThis),
  setTimeout: setT = globalThis.setTimeout,
  clearTimeout: clearT = globalThis.clearTimeout,
}) {
  const base = String(url ?? '').replace(/\/+$/, '');
  const feed = createFeed(base);
  let since = 0;
  let haveSnapshot = false;
  let inflight = null;
  let reconnectTimer = null;
  let retryTimer = null;
  let closedByPage = false;
  let firstAttempt = true;

  function abortInflight() {
    const mine = inflight;
    inflight = null;
    try {
      mine?.abort();
    } catch {}
  }

  function giveUp() {
    clearT(reconnectTimer);
    reconnectTimer = null;
    abortInflight();
    feed.setStatus('closed');
    clearT(retryTimer);
    retryTimer = setT(poll, RETRY_MS);
  }

  function failed() {
    const { status } = feed.getMeta();
    if (status === 'open') {
      feed.setStatus('reconnecting');
      reconnectTimer = setT(giveUp, RECONNECT_WINDOW_MS);
    } else if (status !== 'reconnecting') {
      giveUp();
      return;
    }
    clearT(retryTimer);
    retryTimer = setT(poll, RECONNECT_RETRY_MS);
  }

  function apply(body) {
    if (body.snapshot) {
      feed.ingest('snapshot', body.snapshot);
      haveSnapshot ||= body.snapshot.v === 1;
    }
    for (const patch of body.patches ?? []) feed.ingest('patch', patch);
    feed.ingest('tick', { serverTime: body.serverTime });
    since = body.seq;
    clearT(reconnectTimer);
    reconnectTimer = null;
    if (haveSnapshot) feed.setStatus('open');
  }

  async function poll() {
    if (closedByPage || inflight) return;
    clearT(retryTimer);
    retryTimer = null;
    if (firstAttempt) feed.setStatus('connecting');
    firstAttempt = false;
    const controller = new AbortController();
    inflight = controller;
    const timeout = setT(() => controller.abort(), REQUEST_TIMEOUT_MS);
    let body;
    try {
      if (typeof fetchFn !== 'function') throw new Error('fetch is not available');
      const res = await fetchFn(`${base}/poll?since=${since}`, {
        headers: HEADERS,
        cache: 'no-store',
        signal: controller.signal,
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      body = await res.json();
      if (typeof body?.seq !== 'number') throw new Error('bad poll response');
    } catch (err) {
      clearT(timeout);
      if (inflight !== controller || closedByPage) return;
      inflight = null;
      console.warn('turbo source: poll failed', err);
      failed();
      return;
    }
    clearT(timeout);
    if (inflight !== controller || closedByPage) return;
    inflight = null;
    try {
      apply(body);
    } catch (err) {
      console.warn('turbo source: bad poll response', err);
    }
    poll();
  }

  poll();

  return {
    getState: feed.getState,
    getMeta: feed.getMeta,
    subscribe: feed.subscribe,
    close() {
      closedByPage = true;
      clearT(reconnectTimer);
      clearT(retryTimer);
      abortInflight();
      feed.clear();
    },
  };
}
