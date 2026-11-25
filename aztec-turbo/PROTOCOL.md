# Aztec Turbo stream protocol (v1)

The contract between the telemetry provider (`telemetry/server.mjs`, `mock-network.js`) and the page
(`web/lib/source-live.js`, `web/lib/source-poll.js`, `web/lib/state.js`). The reducer in `web/lib/state.js` is the reference implementation of
how messages apply.

Conventions: times are Unix milliseconds (integers); gas, steps, bytes and block, checkpoint, slot, epoch and L1
block numbers are JSON numbers (integers); hashes and addresses are `0x`-prefixed lowercase hex strings; every
field is always present (`null` where a value does not exist yet), never omitted.

## Transport

| Endpoint | Response |
|---|---|
| `GET /stream` | `text/event-stream`, one long-lived connection |
| `GET /poll?since=<seq>[&wait=<s>]` | `application/json`, one response per request ([long-polling](#long-polling-transport)) |
| `GET /state` | `application/json`: the `data` of a `snapshot` message, for debugging |

All responses carry `Access-Control-Allow-Origin: *`. Messages are SSE events; `data` is one line of JSON.

| `event:` | `id:` | `data` | When |
|---|---|---|---|
| `snapshot` | none | `{v, seq, serverTime, config, state}` | First message on every connection; replaces the whole state. `v` is `1`. |
| `patch` | `<seq>` | `{seq, serverTime, ops}` | After every change. `seq` is a counter that grows by 1 per patch. |
| `tick` | none | `{serverTime}` | Every 15 s, so proxies keep the connection open and the page corrects its clock offset (`serverTime - Date.now()`). |

Resume: `EventSource` reconnects by itself and sends `Last-Event-ID: <seq of the last patch>`. If the provider still
holds every patch after that `seq`, it sends the missing patches (no snapshot); otherwise it sends a snapshot. A
client applies a patch only if its `seq` is above the state's `seq`, and a snapshot always replaces the state.

A patch's `ops` is `[{kind, key, value}]`: `value` is the whole entity (an upsert) or `null` (drop it). Ops apply in
order; applying a patch twice changes nothing. `kind` is one of `tips`, `tx`, `block`, `checkpoint`, `epoch`, `l1`.
`key` is the entity's key as a string (below); for `tips` it is `"tips"` and `value` is the whole tips object.
Entities beyond a kind's cap are dropped oldest first. The provider sends the drop as an explicit `null` op, and the
reducer also trims to the caps, so both sides agree.

## Long-polling transport

For networks that cannot carry Server-Sent Events (Cloudflare quick tunnels) or put a page in front of browser requests
that `EventSource` cannot answer (ngrok's free plan wants an `ngrok-skip-browser-warning` request header). The messages
and the reducer are the same; only the transport changes. A client loops: request `GET /poll?since=<seq>`, apply the
response, repeat with the response's `seq`. `since` is the `seq` of the last snapshot or patch the client applied, and
`0` or absent on the first request.

`wait` is how many seconds the provider may hold the request when nothing is new; it defaults to 25 and is clamped to
1..25, so the request ends before the idle timeouts of common proxies (about 30 s or more). Every response is
`200 application/json` with `Cache-Control: no-store`, and has `seq` (the provider's current patch counter) and
`serverTime` (the clock for the offset, as `tick` is on SSE), plus one of:

| Body | When |
|---|---|
| `{seq, serverTime, snapshot}` | `snapshot` is the `data` of a `snapshot` message. Sent when `since` is missing, `0` or not a number; older than the oldest patch the provider still holds (the 5000 newest, so also when more patches than that arrived); or greater than the current `seq` (the provider restarted); and to held requests when the provider resets its state. |
| `{seq, serverTime, patches: [...]}` | the `data` of every `patch` message after `since`, in order, as soon as there is at least one: a held request is answered when the first patch arrives, a request that finds several answers with all of them. |
| `{seq, serverTime, patches: []}` | `wait` seconds passed with nothing new; the client sends the next request at once. Also the answer to a held request while the provider has no state yet (it has not seen its first checkpoint proposal). |

The client applies a snapshot as it does on SSE (it replaces the state) and applies patches the same way, whose
`seq` check makes a repeated patch harmless. It abandons a request that takes longer than `wait` + 10 s, and treats a
non-200 answer or an unreadable body as a failure: it keeps its data, retries every 3 s, and after 30 s of failures
reports the provider as unreachable.

CORS: every `/poll` response carries `Access-Control-Allow-Origin: *`, `Access-Control-Allow-Methods: GET, OPTIONS` and
`Access-Control-Allow-Headers: Last-Event-ID, Content-Type, ngrok-skip-browser-warning`. `OPTIONS /poll` answers `204`
with the same headers and `Access-Control-Max-Age: 7200` (the longest browsers honour), so a page that sends
`ngrok-skip-browser-warning: 1` pays for one preflight per two hours. A request that the client drops is released on the
provider at once.

## `config`

Sent in the snapshot only; constant while the connection lives.

```json
{
  "network": {"profile": "fast", "l1ChainId": 31337, "rollup": "0x5fbdb2315678afecb367f032d93f642f64180aa3"},
  "timing": {"genesisMs": 1795592341714, "slotSec": 12, "epochSlots": 6, "l1SlotSec": 12, "proofSubmissionEpochs": 1},
  "prover": {"mode": "real", "hardware": "1× RTX 5090", "verifier": "zisk"}
}
```

| Field | Type | Meaning |
|---|---|---|
| `network.profile` | string | pod profile name (`fast`) |
| `network.l1ChainId` | number | L1 chain id |
| `network.rollup` | address | the rollup contract; the wallet uses it as the network id |
| `timing.genesisMs` | number | start of slot 0 |
| `timing.slotSec`, `l1SlotSec` | number | L2 and L1 slot length in seconds |
| `timing.epochSlots` | number | slots per epoch |
| `timing.proofSubmissionEpochs` | number | an epoch's proof must land on L1 before the end of epoch `n + proofSubmissionEpochs` |
| `prover.mode` | `"real"` \| `"fake"` | real ZisK GPU proofs, or fake proofs from the emulator |
| `prover.hardware` | string | free text for display |
| `prover.verifier` | `"zisk"` \| `"mock"` | the verifier contract on L1 |

Derived: slot `s` starts at `genesisMs + s * slotSec * 1000`; its epoch is `floor(s / epochSlots)`; epoch `n`'s
proof deadline is `genesisMs + (n + 1 + proofSubmissionEpochs) * epochSlots * slotSec * 1000`
(`epochDeadlineMs` in `state.js`).

## `state`

`state = {tips, tx, block, checkpoint, epoch, l1}`; each of the last five is a map from key to entity.

| Kind | Key | Cap | Order (oldest dropped first) |
|---|---|---|---|
| `tips` | `"tips"` | single | |
| `tx` | `hash` | 500 | `receivedAt` |
| `block` | `number` | 300 | `number` |
| `checkpoint` | `number` | 120 | `number` |
| `epoch` | `number` | 20 | `number` |
| `l1` | `txHash` | 60 | `at` |

### `tips`

`{proposed, checkpointed, proven}`, each `{block, checkpoint, slot}` (numbers): the newest block built; the last
block of the newest checkpoint that landed on L1; the last block of the newest proven checkpoint. Always
`proven <= checkpointed <= proposed`. They move backwards only on a prune, and then `proposed` and `checkpointed`
return to `proven`.

### `tx`

`{hash, receivedAt, block}`: `block` is the number of the block that includes the tx, or `null` while it waits in
the mempool. Status derives from the tips (`txStatus` in `state.js`): `pending` (`block` null), `proposed`
(`block > checkpointed.block`), `checkpointed` (`block <= checkpointed.block`), `proven` (`block <= proven.block`).
A prune sets `block` back to `null`.

### `block`

`{number, checkpoint, slot, txHashes, builtAt}`: `txHashes` is an array of hashes (at most 1 on the fast profile),
`builtAt` the time the sequencer built it. A prune drops the blocks it removes.

### `checkpoint`

`{number, slot, firstBlock, lastBlock, txCount, l1}`: created with its first block, updated as blocks join (at most
5 txs per checkpoint on the fast profile). `l1` is `null` until it lands, then `{txHash, l1Block, gasUsed, at}`.
A prune drops the checkpoints it removes.

### `epoch`

```
{number, firstCheckpoint, lastCheckpoint, txCount, status, jobId, haltedAt,
 phases: {inputs, awaiting, proving, submitting}, steps, inputBytes, l1, error}
```

| Field | Type | Meaning |
|---|---|---|
| `firstCheckpoint`, `lastCheckpoint` | number \| null | the epoch's checkpoint range so far (null before the first checkpoint) |
| `txCount` | number | txs in those checkpoints |
| `status` | string | see the status machine |
| `phases.<name>` | `{start, end}` | times, each `null` until it happens; `inputs`: building the epoch program's inputs; `proving`: the broker queue, the GPU proof and pod B's check; `submitting`: from the proof being ready until it lands on L1 |
| `haltedAt` | number \| null | when the epoch became `failed` or `pruned`; the phase that was running ends there |
| `steps` | number \| null | zkVM steps of the epoch program; known once the program has run, which is during `proving` |
| `inputBytes` | number \| null | size of the program's input; known when `inputs` ends |
| `l1` | `{txHash, l1Block, gasUsed, at}` \| null | the proof's L1 landing; `gasUsed` is measured, never estimated |
| `error` | string \| null | a sentence for a person, set with `failed` and `pruned` |

An epoch entity exists from the moment its first slot starts (or, for a provider reading logs, when its first
checkpoint is seen). The page derives the running epoch from `config.timing`, not from this map.

### `l1`

`{kind, txHash, l1Block, gasUsed, at, checkpoint | epoch}`: one L1 transaction. `kind` is `"propose"` (with
`checkpoint`, the checkpoint's number) or `"proof"` (with `epoch`, the epoch's number). Kept after the entity it
belongs to is pruned.

## Status machines

Epoch (`status`):

```
collecting -> inputs -> [awaiting ->] proving -> proved -> verified
     \____________\____________\_____________\_________\______> failed | pruned
```

| Status | Meaning | Set when |
|---|---|---|
| `collecting` | the epoch's slots are running or its last checkpoint has not landed | created |
| `inputs` | epoch closed; building the program inputs | its last checkpoint landed on L1 (`phases.inputs.start`) |
| `awaiting` | the job is in the broker's queue; no prover agent has taken it (only when the provider runs with `--broker`) | inputs built (`inputs.end`, `awaiting.start`, `inputBytes`) |
| `proving` | GPU proof and pod B's own check (and, without `--broker`, the broker queue) | an agent took the job (`awaiting.end`, `proving.start`); without `--broker`, inputs built |
| `proved` | the proof is back and is being submitted to L1 | proof ready (`proving.end`, `submitting.start`) |
| `verified` | the proof landed on L1 | `submitting.end`, `l1`; the proven tip moves to the epoch's last checkpoint in the same patch |
| `failed` | the prover side gave up or missed the deadline | `error` set; the unproven chain is pruned |
| `pruned` | the chain was pruned and the epoch's checkpoints no longer exist | `error` set; also an epoch still `collecting` that a prune left with no checkpoints |

`verified`, `failed` and `pruned` are final. A status never moves backwards. After a prune, epochs that had not
finished proving become `pruned`, and a `collecting` epoch resets to no checkpoints (`firstCheckpoint`,
`lastCheckpoint` null, `txCount` 0). The checkpoint numbers of pruned checkpoints are reused.

Tx (derived, not stored): `pending -> proposed -> checkpointed -> proven`, and back to `pending` on a prune.

## Examples

`snapshot` (maps shortened):

```
event: snapshot
data: {"v":1,"seq":348,"serverTime":1795603168500,"config":{...},"state":{"tips":{"proposed":{"block":1100,"checkpoint":900,"slot":902},"checkpointed":{"block":1095,"checkpoint":898,"slot":900},"proven":{"block":1072,"checkpoint":891,"slot":893}},"tx":{...},"block":{...},"checkpoint":{...},"epoch":{...},"l1":{...}}}
```

`patch` with a new tx, a block, its tx now included, and the tips (one op per entity, in the order they happen):

```
id: 349
event: patch
data: {"seq":349,"serverTime":1795603168214,"ops":[{"kind":"block","key":"1100","value":{"number":1100,"checkpoint":900,"slot":902,"txHashes":["0xd017de0d5bd5c9f213b8f9915b0a3589dad297738b8b8c2bc69983a3924ab334"],"builtAt":1795603168214}},{"kind":"tx","key":"0xd017de0d5bd5c9f213b8f9915b0a3589dad297738b8b8c2bc69983a3924ab334","value":{"hash":"0xd017de0d5bd5c9f213b8f9915b0a3589dad297738b8b8c2bc69983a3924ab334","receivedAt":1795603165939,"block":1100}},{"kind":"tips","key":"tips","value":{"proposed":{"block":1100,"checkpoint":900,"slot":902},"checkpointed":{"block":1095,"checkpoint":898,"slot":900},"proven":{"block":1072,"checkpoint":891,"slot":893}}}]}
```

`tick`:

```
event: tick
data: {"serverTime":1795603183000}
```

`tx` (pending), `block`, `checkpoint`, `l1` (propose) entities:

```json
{"hash":"0xd017…b334","receivedAt":1795603165939,"block":null}
{"number":1100,"checkpoint":900,"slot":902,"txHashes":["0xd017…b334"],"builtAt":1795603168214}
{"number":898,"slot":900,"firstBlock":1095,"lastBlock":1095,"txCount":0,"l1":{"txHash":"0x359e…ceac","l1Block":941,"gasUsed":184131,"at":1795603154276}}
{"kind":"propose","txHash":"0x359e…ceac","l1Block":941,"gasUsed":184131,"at":1795603154276,"checkpoint":898}
```

`epoch`, verified:

```json
{"number":148,"firstCheckpoint":886,"lastCheckpoint":891,"txCount":13,"status":"verified",
 "phases":{"inputs":{"start":1795603072914,"end":1795603073514},"proving":{"start":1795603073514,"end":1795603105286},"submitting":{"start":1795603105286,"end":1795603116341}},
 "steps":164841908,"inputBytes":2754105,
 "l1":{"txHash":"0x3357…22b7","l1Block":937,"gasUsed":481904,"at":1795603116341},"error":null}
```

`epoch`, failed:

```json
{"number":152,"firstCheckpoint":913,"lastCheckpoint":918,"txCount":9,"status":"failed",
 "phases":{"inputs":{"start":1795603500000,"end":1795603500700},"proving":{"start":1795603500700,"end":null},"submitting":{"start":null,"end":null}},
 "steps":115700000,"inputBytes":1940000,"l1":null,
 "error":"The proof did not land on L1 before the submission deadline."}
```

`l1` (proof) and a drop:

```json
{"kind":"proof","txHash":"0x3357…22b7","l1Block":937,"gasUsed":481904,"at":1795603116341,"epoch":148}
{"kind":"block","key":"1099","value":null}
```
