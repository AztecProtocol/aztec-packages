#!/usr/bin/env node
// The Aztec Turbo telemetry provider: follows pod A's sequencer and prover logs and serves the live state as
// Server-Sent Events (aztec-turbo/PROTOCOL.md).
//
//   node telemetry/server.mjs --data-dir <DATA_DIR> [--port 8090] [--proof-mode real|fake] [--hardware "1× RTX 5090"]
//   node telemetry/server.mjs --data-dir <DATA_DIR> --replay [--speed N]     plays the recorded logs with their timing
//   node telemetry/server.mjs --mock [--proof-mode real|fake] [--scenario S] serves the in-browser mock network
import { createServer } from 'node:http';
import { parseArgs } from 'node:util';
import { createMockNetwork } from '../web/lib/mock-network.js';
import { createHub } from './hub.mjs';
import { createLive, createReplay } from './pipeline.mjs';
import { DEFAULT_PROFILES_DIR, readPodConfig } from './profile.mjs';

const OPTIONS = {
  'data-dir': { type: 'string' },
  port: { type: 'string' },
  host: { type: 'string', default: '0.0.0.0' },
  'proof-mode': { type: 'string' },
  hardware: { type: 'string' },
  'profiles-dir': { type: 'string', default: DEFAULT_PROFILES_DIR },
  replay: { type: 'boolean', default: false },
  speed: { type: 'string', default: '1' },
  mock: { type: 'boolean', default: false },
  scenario: { type: 'string' },
  'tx-rate': { type: 'string' },
  'poll-ms': { type: 'string', default: '250' },
  help: { type: 'boolean', short: 'h', default: false },
};

const CORS = {
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Methods': 'GET, OPTIONS',
  'Access-Control-Allow-Headers': 'Last-Event-ID, Content-Type',
};

const log = (msg) => process.stderr.write(`[telemetry] ${msg}\n`);

function fail(msg) {
  process.stderr.write(`telemetry: ${msg}\n`);
  process.exit(2);
}

function main() {
  let args;
  try {
    args = parseArgs({ options: OPTIONS }).values;
  } catch (err) {
    fail(err.message);
  }
  if (args.help) {
    process.stdout.write(
      'usage: server.mjs --data-dir DIR [--port N] [--proof-mode real|fake] [--hardware TEXT] [--replay [--speed N]] | --mock\n',
    );
    return;
  }
  if (args['proof-mode'] && !['real', 'fake'].includes(args['proof-mode'])) fail('--proof-mode is real or fake');
  const speed = Number(args.speed);
  if (!Number.isFinite(speed) || speed < 0) fail('--speed is a number of at least 0');
  const port = Number(args.port ?? Number(process.env.PORT_BASE ?? 8000) + 90);

  const hub = createHub();
  let stop = () => {};
  let mode;

  if (args.mock) {
    mode = 'mock';
    const network = createMockNetwork({
      mode: args['proof-mode'] === 'fake' ? 'fake' : 'real',
      scenario: args.scenario ?? null,
      ...(args['tx-rate'] ? { txRate: Number(args['tx-rate']) } : {}),
    });
    const unsubscribe = network.subscribe(({ event, data }) => {
      if (event === 'snapshot') hub.reset(data.config, data.state);
      else if (event === 'patch') hub.publish(data.ops, data.serverTime);
    });
    stop = () => {
      unsubscribe();
      network.stop();
    };
  } else {
    if (!args['data-dir']) fail('--data-dir is required (pod A\'s DATA_DIR)');
    const pod = readPodConfig(args['data-dir'], args['profiles-dir']);
    const proofMode = args['proof-mode'] ?? (pod.verifier === 'zisk' ? 'real' : 'fake');
    const prover = { proofMode, hardware: args.hardware ?? (proofMode === 'real' ? '1× RTX 5090' : 'emulator') };
    log(`profile ${pod.profile}, ${pod.verifier} verifier, ${proofMode} proofs`);
    if (args.replay) {
      mode = 'replay';
      const replay = createReplay({ dataDir: args['data-dir'], pod, prover, hub, speed, log });
      try {
        replay.start();
      } catch (err) {
        fail(err.message);
      }
      stop = () => replay.stop();
    } else {
      mode = 'live';
      const live = createLive({ dataDir: args['data-dir'], pod, prover, hub, pollMs: Number(args['poll-ms']), log });
      live.start();
      stop = () => live.stop();
    }
  }

  const server = createServer((req, res) => {
    const url = new URL(req.url ?? '/', 'http://localhost');
    if (req.method === 'OPTIONS') {
      res.writeHead(204, { ...CORS, 'Access-Control-Max-Age': '86400' });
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
    const json = (status, body) => {
      res.writeHead(status, { ...CORS, 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
      res.end(JSON.stringify(body));
    };
    if (url.pathname === '/state') {
      const snapshot = hub.snapshot();
      if (snapshot) json(200, snapshot);
      else json(503, { error: 'waiting for the sequencer to start' });
    } else if (url.pathname === '/' || url.pathname === '/health') {
      json(200, { ok: true, mode, ready: hub.snapshot() !== null, clients: hub.clients() });
    } else {
      json(404, { error: 'not found' });
    }
  });
  server.keepAliveTimeout = 0;
  server.listen(port, args.host, () => log(`${mode} mode: http://${args.host}:${port}/stream`));

  const shutdown = () => {
    stop();
    hub.close();
    server.close();
    server.closeAllConnections?.();
    setTimeout(() => process.exit(0), 200).unref();
  };
  process.on('SIGINT', shutdown);
  process.on('SIGTERM', shutdown);
}

main();
