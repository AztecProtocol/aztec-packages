# Telemetry provider

Follows pod A's `sequencer.log` and `prover.log` and serves the live state of the chain and the prover as
Server-Sent Events and over long-polling, as specified in `../PROTOCOL.md`. Node 26, ES modules, no dependencies. The state reducer comes
from `../web/lib/state.js`; the provider never duplicates it.

## Run

```
node telemetry/server.mjs --data-dir <DATA_DIR> [--port 8090] [--proof-mode real|fake] [--hardware "1× RTX 5090"]
```

| Option | Meaning |
|---|---|
| `--data-dir` | pod A's `DATA_DIR` (logs in `logs/`, plus `profile`, `verifier`, `l1-contracts.json`) |
| `--port` | default `PORT_BASE + 90` (8090) |
| `--proof-mode` | `real` or `fake`; pod A cannot see pod B. Default: `real` with the real verifier, else `fake` |
| `--hardware` | display text; default `1× RTX 5090` (real) or `emulator` (fake) |
| `--profiles-dir` | where `<profile>.env` lives; default `aztec-rs/scripts/pod/profiles` |
| `--poll-ms` | log polling interval, default 250 |
| `--replay [--speed N]` | play the recorded logs with their timing, N times faster (default 1); `--speed 0` loads everything at once |
| `--mock [--scenario S] [--tx-rate R]` | serve `web/lib/mock-network.js` instead of logs |

Endpoints (all with `Access-Control-Allow-Origin: *`): `GET /stream` (SSE), `GET /poll?since=<seq>[&wait=<s>]`
(long-polling: JSON with a snapshot or the patches after `since`, held up to `wait` seconds, default and maximum 25;
the route for tunnels that cannot carry SSE, with its own CORS preflight answer allowing the
`ngrok-skip-browser-warning` header), `GET /state` (the snapshot as JSON, 503 until the first checkpoint proposal has
been logged), `GET /health`.

## How it works

1. On start it reads both logs from the beginning, so the state is rebuilt however long the pod has run, then polls
   them for new lines. A log that shrinks or is replaced (`pod_a.sh reset`) rebuilds everything from the start and
   sends every client a new snapshot. A log that does not exist yet is picked up when it appears.
2. `parse.mjs` turns lines into events; `engine.mjs` folds events into the state and emits ops; `hub.mjs` keeps the
   served state, the ring buffer of the last 5000 patches (for SSE resumes and `/poll`), the clients, the held `/poll`
   requests and the 15 s tick.
3. Followed lines are stamped with their arrival time. History gets dates from the sequencer's `nowSeconds` (in its
   "Preparing checkpoint proposal" lines) or, without it, from the file's modification time; a time of day that falls
   back by more than 6 hours is a midnight.
4. `config.timing` comes from the profile (`AZTEC_*` variables, overridden by the environment) and the log: genesis
   is `slotTs - slot * slotSec` of the first "Preparing checkpoint proposal" line; the slot length and the epoch
   length shown by the log win over the profile. The rollup address and L1 chain id come from the archiver's and
   blob client's start-up lines (`l1-contracts.json` as a fallback). Until genesis is known, `/stream` clients wait
   (they get a snapshot as soon as it is).
5. Patch ids start at the clock (Unix seconds) at each start of the provider, so a `Last-Event-ID` from an earlier
   run is never inside the ring and the client gets a snapshot. Ids from before a log truncation are treated the
   same way.

## Events

| Event | Line (module and message) | Effect |
|---|---|---|
| tx received | `node Received tx <hash>` | `tx` with `block: null` |
| block built | `Built block N at checkpoint C for slot S with T txs` | `block`, `checkpoint`, `tx` inclusion, `tips.proposed`, the epoch's range |
| checkpoint on L1 | `L1 transaction … mined` (receipt) and `Published checkpoint C at slot S` | `checkpoint.l1`, an `l1` propose entry, `tips.checkpointed` |
| epoch closed | `Created EpochSession` | epoch `inputs`; range from `checkpointIds` |
| inputs built | `Built the input of epoch E: N bytes` | epoch `proving`, `inputBytes` |
| program ran | `Ran the epoch program for epoch E in N steps` | `steps` |
| proof ready | `Submitting epoch proof to L1 rollup contract` | epoch `proved` |
| proof landed | `Published epoch proof` and its `mined` receipt | epoch `verified`, `l1`, `tips.proven`, an `l1` proof entry |
| proven chain | `Updated proven chain to checkpoint N` | `tips.proven`, unless a proof in `proved` covers it (then `Published epoch proof` moves it in the same patch as `verified`) |
| deadline missed | `EpochSession <uuid> hit deadline` / `expired before publishing`, or `Session <uuid> exited with state timed-out` | epoch `failed`: "The proof did not land on L1 before the submission deadline." |
| session failed | `Session <uuid> exited with state failed` | epoch `failed`: "The prover could not finish this epoch's proof." |
| prune | archiver `Removed N checkpoints after checkpoint P due to …`, prover `Chain pruned to block B`, archiver `Pruned proposed blocks after block B abandoned by their proposer` | blocks and checkpoints above the target dropped, their txs back to `pending`, tips back to the target, epochs in progress `pruned`, a collecting epoch reset |

A `Built block` line whose number is not above the proposed tip is also treated as a rewind (the chain restarted
from an earlier block without a prune line, as in one of the recorded runs). The epoch statuses only move forward:
a second session for an epoch already in progress changes nothing.

An epoch that `failed` on its deadline keeps `failed` when the following prune removes its checkpoints; epochs
caught in the prune without a verdict of their own become `pruned`.

## Tests

`node telemetry/test/check.mjs` runs, with no pod, node or anvil:

1. the parser on lines of every event, including hand-written failure lines (messages taken from
   `labs/yarn-project/prover-node/src` and the archiver);
2. the engine on `test/fixtures/` (hand-written logs: `missed-deadline`, `prune`, `failed`, `midnight`) and on every
   recorded run in `aztec-rs/runs/pod-rehearsal-*`, with each patch applied by the reducer and the result compared
   with the engine's state, with the facts in `POD_NETWORK_REPORT.md` and with facts re-read from the raw logs;
3. the hub: snapshot first, patches with ids, resume from `Last-Event-ID`, ticks, snapshot for ids it cannot resume;
4. `/poll` against a server on a free port: snapshots, held requests, timeouts, CORS and disconnects.

The servers are checked by hand: `--replay --speed 20 --port 9190` and `--mock --port 9191`, with `curl -N
localhost:9190/stream` (add `-H 'Last-Event-ID: <id>'` to resume) and `curl 'localhost:9191/poll?since=0'`.
