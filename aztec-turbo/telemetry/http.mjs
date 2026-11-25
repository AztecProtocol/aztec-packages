// The telemetry provider's HTTP routes. The wire formats are aztec-turbo/PROTOCOL.md.

import { POLL_WAIT_DEFAULT_S } from './hub.mjs';

const CORS = {
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Methods': 'GET, OPTIONS',
  'Access-Control-Allow-Headers': 'Last-Event-ID, Content-Type',
};

const POLL_CORS = {
  ...CORS,
  'Access-Control-Allow-Headers': 'Last-Event-ID, Content-Type, ngrok-skip-browser-warning',
  'Access-Control-Max-Age': '7200',
};

/**
 * The provider's HTTP routes: `/stream` (SSE), `/poll` (long-polling), `/state` and `/health`.
 * @param {{hub: ReturnType<typeof import('./hub.mjs').createHub>, mode: string}} options
 * @returns {import('node:http').RequestListener}
 */
export function createHandler({ hub, mode }) {
  return (req, res) => {
    const url = new URL(req.url ?? '/', 'http://localhost');
    if (req.method === 'OPTIONS') {
      if (url.pathname === '/poll') res.writeHead(204, POLL_CORS);
      else res.writeHead(204, { ...CORS, 'Access-Control-Max-Age': '86400' });
      res.end();
      return;
    }
    if (req.method !== 'GET' && req.method !== 'HEAD') {
      res.writeHead(405, CORS);
      res.end();
      return;
    }
    if (url.pathname === '/stream') {
      const header = req.headers['last-event-id'] ?? url.searchParams.get('lastEventId');
      const lastEventId = header === undefined || header === null || header === '' ? null : Number(header);
      hub.connect(res, lastEventId);
      return;
    }
    const json = (status, body, headers = CORS) => {
      res.writeHead(status, { ...headers, 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
      res.end(JSON.stringify(body));
    };
    if (url.pathname === '/poll') {
      if (req.method === 'HEAD') {
        json(200, {}, POLL_CORS);
        return;
      }
      const sinceParam = url.searchParams.get('since');
      const waitParam = url.searchParams.get('wait');
      const since = sinceParam === null || sinceParam === '' ? 0 : Number(sinceParam);
      const wait = waitParam === null || waitParam === '' ? POLL_WAIT_DEFAULT_S : Number(waitParam);
      const gone = new AbortController();
      res.on('close', () => gone.abort());
      hub.poll(since, wait, gone.signal).then((body) => {
        if (body && !res.destroyed) json(200, body, POLL_CORS);
      });
      return;
    }
    if (url.pathname === '/state') {
      const snapshot = hub.snapshot();
      if (snapshot) json(200, snapshot);
      else json(503, { error: 'waiting for the sequencer to start' });
    } else if (url.pathname === '/' || url.pathname === '/health') {
      json(200, { ok: true, mode, ready: hub.snapshot() !== null, clients: hub.clients() });
    } else {
      json(404, { error: 'not found' });
    }
  };
}
