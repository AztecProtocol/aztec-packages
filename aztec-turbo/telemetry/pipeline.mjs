// Connects the log readers, the engine and the hub: the live follower and the replay.
import { applyPatch, emptyState } from '../web/lib/state.js';
import { createEngine } from './engine.mjs';
import { readHistory } from './logs.mjs';
import { createMeta } from './meta.mjs';

const FLUSH_EVERY = 500;
const HALF_DAY = 43_200_000;

/**
 * Prefers the epoch length the log shows (a closed epoch's first and last slot) over the profile's, so a log
 * recorded under other timing still maps slots to the right epochs.
 * @param {object} pod
 * @param {{event: object}[]} events
 * @returns {object} `pod`, with `epochSlots` replaced when the log disagrees.
 */
export function withLoggedEpochSlots(pod, events) {
  const closed = events.find((e) => e.event.type === 'epochClosed' && e.event.fromSlot !== null && e.event.toSlot !== null);
  if (!closed) return pod;
  const epochSlots = closed.event.toSlot - closed.event.fromSlot + 1;
  return epochSlots > 0 && epochSlots !== pod.epochSlots ? { ...pod, epochSlots } : pod;
}

/**
 * Plays recorded events through a fresh engine without a clock or a server, applying every patch to a client-side
 * state with the reducer, as the page does.
 * @param {{src: string, abs: number, event: object}[]} events
 * @param {object} pod The result of `readPodConfig`.
 * @param {{proofMode: 'real'|'fake', hardware: string}} prover
 * @returns {{config: object|null, state: object, client: object, patches: object[]}} `state` is the engine's view and
 *   `client` the state a page would hold after applying every patch to the snapshot that preceded them.
 */
export function replayInstant(events, podConfig, prover) {
  const pod = withLoggedEpochSlots(podConfig, events);
  const meta = createMeta(pod, prover);
  const engine = createEngine({ epochSlots: pod.epochSlots ?? 6 });
  const patches = [];
  let client = emptyState();
  let seq = 0;
  for (const { event, abs } of events) {
    meta.observe(event);
    engine.handle(event, abs);
    const ops = engine.flush();
    if (ops) {
      const patch = { seq: ++seq, serverTime: abs, ops };
      patches.push(patch);
      client = applyPatch(client, patch);
    }
  }
  return { config: meta.config(), state: engine.state(), client, patches };
}

/**
 * Follows the logs of a pod and feeds the hub.
 * @param {{dataDir: string, pod: object, prover: object, hub: object, pollMs?: number, log?: (msg: string) => void}} o
 * @returns {{start(): void, stop(): void}}
 */
/**
 * `broker` is the proving broker's JSON-RPC URL (the prover node's); with it an epoch waits in `awaiting` until the
 * broker reports its job taken by an agent.
 */
export function createLive({ dataDir, pod: podConfig, prover, hub, pollMs = 250, broker = null, brokerPollMs = 2000, log = () => {} }) {
  let logs = [];
  let pod = podConfig;
  let meta;
  let engine;
  let configured = false;
  let timer = null;
  let brokerTimer = null;
  let asking = false;

  async function jobStatus(jobId) {
    const res = await fetch(broker, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'proverBroker_getProvingJobStatus', params: [jobId] }),
      signal: AbortSignal.timeout(brokerPollMs),
    });
    return (await res.json())?.result?.status;
  }

  async function askBroker() {
    if (asking) return;
    asking = true;
    try {
      const waiting = Object.values(engine.state().epoch).filter((e) => e.status === 'awaiting' && e.jobId);
      for (const e of waiting) {
        const status = await jobStatus(e.jobId);
        if (status && status !== 'in-queue' && status !== 'not-found') engine.handle({ type: 'jobTaken', epoch: e.number }, Date.now());
      }
      const ops = engine.flush();
      if (ops && configured) hub.publish(ops, Date.now());
    } catch (err) {
      log(`asking the broker failed: ${err.message ?? err}`);
    } finally {
      asking = false;
    }
  }

  function tryConfigure() {
    if (configured) return;
    const config = meta.config();
    if (!config) return;
    configured = true;
    hub.reset(config, engine.state());
    log(`serving: genesis ${new Date(config.timing.genesisMs).toISOString()}, rollup ${config.network.rollup}`);
  }

  function build() {
    const history = readHistory(dataDir);
    logs = history.logs;
    pod = withLoggedEpochSlots(podConfig, history.events);
    meta = createMeta(pod, prover);
    engine = createEngine({ epochSlots: pod.epochSlots ?? 6, awaitProver: !!broker });
    let n = 0;
    for (const { event, abs } of history.events) {
      meta.observe(event);
      engine.handle(event, abs);
      if (++n % FLUSH_EVERY === 0) engine.flush();
    }
    engine.flush();
    configured = false;
    hub.reset(null);
    const mismatch = meta.slotMismatch();
    if (mismatch) log(`the log's slot length (${mismatch} s) differs from the profile's; using the log's`);
    log(`read ${history.events.length} events from the logs`);
    tryConfigure();
  }

  function poll() {
    const polled = logs.map((l) => l.poll());
    if (polled.some((p) => p.truncated)) {
      log('a log was truncated: rebuilding from the start');
      build();
      return;
    }
    const events = polled.flatMap((p) => p.events);
    if (!events.length) return;
    const tods = events.map((e) => e.tod);
    if (Math.max(...tods) - Math.min(...tods) < HALF_DAY) events.sort((a, b) => a.tod - b.tod);
    const at = Date.now();
    for (const { event } of events) {
      meta.observe(event);
      engine.handle(event, at);
    }
    const ops = engine.flush();
    if (configured) hub.publish(ops, at);
    else tryConfigure();
  }

  return {
    start() {
      build();
      timer = setInterval(() => {
        try {
          poll();
        } catch (err) {
          log(`poll failed: ${err.stack ?? err}`);
        }
      }, pollMs);
      if (broker) brokerTimer = setInterval(askBroker, brokerPollMs);
    },
    stop() {
      clearInterval(timer);
      clearInterval(brokerTimer);
    },
  };
}

/**
 * Plays the recorded logs into the hub with their original timing.
 * @param {{dataDir: string, pod: object, prover: object, hub: object, speed: number, log?: (msg: string) => void}} o
 *   `speed` N plays N times faster (slot lengths in the config shrink by N so the page's clocks stay in step);
 *   0 loads everything at once, shifted so the last event is now.
 * @returns {{start(): void, stop(): void, done: Promise<void>}}
 */
export function createReplay({ dataDir, pod: podConfig, prover, hub, speed, log = () => {} }) {
  let timer = null;
  let finish;
  const done = new Promise((resolve) => (finish = resolve));
  return {
    done,
    start() {
      const { events } = readHistory(dataDir);
      if (!events.length) throw new Error(`no events in the logs of ${dataDir}`);
      const pod = withLoggedEpochSlots(podConfig, events);
      const t0 = events[0].abs;
      const wall = Date.now();
      const instant = !(speed > 0);
      const shift = wall - events[events.length - 1].abs;
      const map = instant ? (abs) => abs + shift : (abs) => wall + (abs - t0) / speed;
      const meta = createMeta(pod, prover, map, instant ? 1 : speed);
      for (const e of events) meta.observe(e.event);
      const engine = createEngine({ epochSlots: pod.epochSlots ?? 6 });
      let next = 0;
      const play = (until) => {
        let count = 0;
        while (next < events.length && map(events[next].abs) <= until) {
          engine.handle(events[next].event, map(events[next].abs));
          next++;
          if (++count % FLUSH_EVERY === 0 && instant) engine.flush();
        }
        return engine.flush();
      };
      if (instant) {
        play(Infinity);
        hub.reset(meta.config(), engine.state());
        log(`replayed ${events.length} events at once`);
        finish();
        return;
      }
      hub.reset(meta.config(), emptyState());
      log(`replaying ${events.length} events (${Math.round((events.at(-1).abs - t0) / 1000)} s of log) at ${speed}x`);
      const step = () => {
        const now = Date.now();
        hub.publish(play(now), now);
        if (next >= events.length) {
          log('replay finished; serving the final state');
          finish();
          return;
        }
        timer = setTimeout(step, Math.max(1, map(events[next].abs) - Date.now()));
      };
      step();
    },
    stop() {
      clearTimeout(timer);
    },
  };
}
