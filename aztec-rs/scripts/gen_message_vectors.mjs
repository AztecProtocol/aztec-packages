#!/usr/bin/env node
// Writes test vectors for the epoch program's message hashes, made with the node's own functions
// (labs/yarn-project/stdlib/src/messaging): the out hash of transactions, blocks, checkpoints and
// epochs (out_hash.ts), and the inbox rolling hash (inbox_rolling_hash.ts).
//
// Usage: gen_message_vectors.mjs [<output>]   (default testdata/messages/vectors.json)
//
// Requires the labs TypeScript project built (labs/yarn-project/stdlib/dest).
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const yarnProject = resolve(here, "../../labs/yarn-project");
const output = process.argv[2] ?? join(here, "../testdata/messages/vectors.json");

const load = (path) => import(pathToFileURL(join(yarnProject, path)).href);
const { Fr } = await load("foundation/dest/curves/bn254/index.js");
const {
  computeTxOutHash,
  computeBlockOutHash,
  computeCheckpointOutHash,
  accumulateCheckpointOutHashes,
  computeEpochOutHash,
} = await load("stdlib/dest/messaging/out_hash.js");
const { accumulateInboxRollingHash } = await load(
  "stdlib/dest/messaging/inbox_rolling_hash.js",
);

const hex = (fr) => fr.toString();
const hexAll = (value) =>
  Array.isArray(value) ? value.map(hexAll) : hex(value);

// Distinct non-zero message hashes, in the order they are asked for.
let counter = 0;
const message = () => new Fr(BigInt(0x1000 + ++counter));
const messages = (n) => Array.from({ length: n }, message);

// A block's transactions' messages: transaction `i` has messages if `pattern(i)` holds, one or two
// of them in turn, so that some transactions' out hash is their one message's hash.
const block = (txs, pattern) =>
  Array.from({ length: txs }, (_, i) =>
    pattern(i) ? messages(1 + (i % 2)) : [],
  );

const txVectors = [0, 1, 2, 3, 5, 7, 8].map((n) => messages(n));
// The transaction's tree does not skip a zero message hash.
txVectors.push([message(), Fr.ZERO, message()]);
txVectors.push([Fr.ZERO, message()]);
txVectors.push([Fr.ZERO]);

const blockVectors = [];
for (let n = 1; n <= 9; n++) {
  blockVectors.push(block(n, () => true));
  blockVectors.push(block(n, () => false));
}
for (let n = 1; n <= 5; n++) {
  for (let subset = 1; subset < (1 << n) - 1; subset++) {
    blockVectors.push(block(n, (i) => (subset >> i) & 1));
  }
}
blockVectors.push([]);

// A checkpoint's blocks: each a list of transactions' messages; `[]` is a block without
// transactions, and `none(n)` one of `n` transactions without messages.
const none = (n) => block(n, () => false);
const some = (n) => block(n, (i) => i % 2 === 0);
const checkpointVectors = [
  [some(2)],
  [none(2)],
  [[]],
  [some(1), some(3)],
  [none(2), some(2)],
  [some(2), []],
  [some(1), none(1), some(2)],
  [[], some(3), none(1)],
  [none(1), [], none(2)],
  [some(2), none(1), [], some(1), some(4)],
  [[], none(3), some(1), [], none(1)],
];

// An epoch's checkpoints: one block of one or two transactions each; `null` marks a checkpoint
// without messages.
const checkpoint = (withMessages) =>
  withMessages ? [some(2)] : [none(2)];
const epoch = (n, empty) =>
  Array.from({ length: n }, (_, i) => checkpoint(!empty.includes(i)));
const epochVectors = [
  epoch(1, []),
  epoch(1, [0]),
  epoch(2, [0]),
  epoch(2, [1]),
  epoch(5, [0]),
  epoch(5, [2]),
  epoch(5, [4]),
  epoch(5, [0, 2, 4]),
  epoch(32, [0, 15, 31]),
  epoch(32, Array.from({ length: 31 }, (_, i) => i)),
];

const k = (n) => new Fr(BigInt(n));
const inboxVectors = [];
for (const start of [Fr.ZERO, k(0x2a)]) {
  for (const leaves of [
    [],
    [k(11)],
    [k(11), k(22), k(33)],
    Array.from({ length: 256 }, (_, i) => k(i + 1)),
  ]) {
    inboxVectors.push({ start, leaves });
  }
}
inboxVectors.push({ start: k(0x2a), leaves: [k(7), k(8)] });

const vectors = {
  tx: txVectors.map((m) => ({
    messages: hexAll(m),
    out_hash: hex(computeTxOutHash(m)),
  })),
  block: blockVectors.map((txs) => ({
    txs: hexAll(txs),
    out_hash: hex(computeBlockOutHash(txs)),
  })),
  checkpoint: checkpointVectors.map((blocks) => ({
    blocks: hexAll(blocks),
    out_hash: hex(computeCheckpointOutHash(blocks)),
  })),
  epoch: epochVectors.map((checkpoints) => {
    const outHashes = checkpoints.map((c) => computeCheckpointOutHash(c));
    return {
      checkpoints: hexAll(checkpoints),
      checkpoint_out_hashes: hexAll(outHashes),
      roots: outHashes.map((_, i) =>
        hex(accumulateCheckpointOutHashes(outHashes.slice(0, i + 1))),
      ),
      out_hash: hex(computeEpochOutHash(checkpoints)),
    };
  }),
  inbox: inboxVectors.map(({ start, leaves }) => ({
    start: hex(start),
    leaves: hexAll(leaves),
    end: hex(accumulateInboxRollingHash(start, leaves)),
  })),
};

mkdirSync(dirname(output), { recursive: true });
writeFileSync(output, JSON.stringify(vectors, null, 1) + "\n");
console.log(
  `${output}: ${Object.entries(vectors)
    .map(([name, v]) => `${v.length} ${name}`)
    .join(", ")}`,
);
