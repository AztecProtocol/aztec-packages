#!/usr/bin/env node
// Writes test vectors for the tx effects tree, made with the node's own functions
// (labs/yarn-project/stdlib/src/tx/tx_effect.ts and block/body.ts): the seven category hashes, the
// categories hash and the leaf of a transaction's effects, and the leaves and root of a block.
//
// Usage: gen_tx_effects_vectors.mjs [<output>]   (default testdata/tx_effects/vectors.json)
//
// Requires the labs TypeScript project built (labs/yarn-project/stdlib/dest).
//
// Layout of the output:
//   tx_effects[i]  one transaction's effects, with everything needed to rebuild them
//   blocks[j]      `txs` indexes `tx_effects` (every transaction has its own tx hash), with the
//                  block's `leaves` and `root`
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const yarnProject = resolve(here, "../../labs/yarn-project");
const output =
  process.argv[2] ?? join(here, "../testdata/tx_effects/vectors.json");

const load = (path) => import(pathToFileURL(join(yarnProject, path)).href);
const { Fr } = await load("foundation/dest/curves/bn254/index.js");
const { DomainSeparator } = await load("constants/dest/constants.gen.js");
const { TxEffect } = await load("stdlib/dest/tx/tx_effect.js");
const { TxHash } = await load("stdlib/dest/tx/tx_hash.js");
const { Body } = await load("stdlib/dest/block/body.js");
const { RevertCode } = await load("stdlib/dest/avm/revert_code.js");
const { PublicDataWrite } = await load("stdlib/dest/avm/public_data_write.js");
const { AztecAddress } = await load("stdlib/dest/aztec-address/index.js");
const { PrivateLog } = await load("stdlib/dest/logs/private_log.js");
const { PublicLog } = await load("stdlib/dest/logs/public_log.js");
const { ContractClassLog } = await load(
  "stdlib/dest/logs/contract_class_log.js",
);

const hex = (fr) => fr.toString();
const hexAll = (frs) => frs.map(hex);

const fr = (n) => new Fr(BigInt(n));
const frs = (first, count) =>
  Array.from({ length: count }, (_, i) => fr(first + i));
const address = (n) => AztecAddress.fromBigIntUnsafe(BigInt(n));

// Every value of transaction `seed` lies in [seed * 1000, seed * 1000 + 999], so that no two
// transactions share a field value, except the revert code.
function fullEffect(seed, revertCode) {
  const base = seed * 1000;
  return new TxEffect(
    revertCode,
    TxHash.fromBigInt(BigInt(0x7000 + seed)),
    fr(base + 5),
    frs(base + 11, 3),
    frs(base + 21, 2),
    frs(base + 31, 2),
    [
      new PublicDataWrite(fr(base + 41), fr(base + 42)),
      new PublicDataWrite(fr(base + 43), fr(base + 44)),
    ],
    [
      PrivateLog.fromBlobFields(3, frs(base + 101, 3)),
      PrivateLog.fromBlobFields(16, frs(base + 111, 16)),
    ],
    [
      new PublicLog(address(base + 201), frs(base + 211, 2)),
      new PublicLog(address(base + 221), frs(base + 231, 4)),
    ],
    // The log's first five fields are its header, the rest its payload.
    [
      ContractClassLog.fromBlobFields(9, [
        fr(base + 301),
        ...frs(base + 311, 9),
      ]),
    ],
  );
}

function nullifierOnlyEffect(seed) {
  const base = seed * 1000;
  return new TxEffect(
    RevertCode.OK,
    TxHash.fromBigInt(BigInt(0x7000 + seed)),
    fr(base + 5),
    [],
    [fr(base + 21)],
    [],
    [],
    [],
    [],
    [],
  );
}

const effects = [
  fullEffect(1, RevertCode.REVERTED),
  nullifierOnlyEffect(2),
  fullEffect(3, RevertCode.OK),
  nullifierOnlyEffect(4),
  fullEffect(5, RevertCode.REVERTED),
];

// SHA-256 of the 4-byte big-endian separator and the fields as 32 big-endian bytes, without its
// last byte, as a field. Independent of the node's function, which the vectors come from.
function expectedCategoryHash(fields) {
  if (fields.length === 0) return Fr.ZERO;
  const separator = Buffer.alloc(4);
  separator.writeUInt32BE(DomainSeparator.TX_EFFECT_CATEGORY_HASH);
  const digest = createHash("sha256")
    .update(Buffer.concat([separator, ...fields.map((f) => f.toBuffer())]))
    .digest();
  return Fr.fromBuffer(
    Buffer.concat([Buffer.alloc(1), digest.subarray(0, 31)]),
  );
}

// The seven categories' preimages, rebuilt from the effects without the node's encoders: the
// items' fields, each private log's length before its fields, each public log's length and
// contract address before its fields, and the class log's address and hash.
function categoryPreimages(effect, classLogHash) {
  return [
    effect.noteHashes,
    effect.nullifiers,
    effect.l2ToL1Msgs,
    effect.publicDataWrites.flatMap((w) => [w.leafSlot, w.value]),
    effect.privateLogs.flatMap((log) => [
      fr(log.emittedLength),
      ...log.getEmittedFields(),
    ]),
    effect.publicLogs.flatMap((log) => [
      fr(log.fields.length),
      log.contractAddress.toField(),
      ...log.fields,
    ]),
    effect.contractClassLogs.flatMap((log) => [
      log.contractAddress.toField(),
      classLogHash,
    ]),
  ];
}

const txVectors = [];
for (const effect of effects) {
  const categoryHashes = await effect.computeTxEffectCategoryHashes();
  const classLog = effect.contractClassLogs[0];
  const classLogHash = classLog ? await classLog.hash() : undefined;

  const preimages = categoryPreimages(effect, classLogHash);
  preimages.forEach((fields, i) => {
    const expected = expectedCategoryHash(fields);
    if (!categoryHashes[i].equals(expected)) {
      throw new Error(
        `category ${i + 1} of the node differs from SHA-256 of its preimage`,
      );
    }
  });

  const categoriesHash = await effect.computeTxEffectCategoriesHash();
  txVectors.push({
    revert_code: effect.revertCode.getCode(),
    tx_hash: hex(effect.txHash.hash),
    transaction_fee: hex(effect.transactionFee),
    note_hashes: hexAll(effect.noteHashes),
    nullifiers: hexAll(effect.nullifiers),
    l2_to_l1_message_hashes: hexAll(effect.l2ToL1Msgs),
    public_data_writes: effect.publicDataWrites.map((w) => ({
      slot: hex(w.leafSlot),
      value: hex(w.value),
    })),
    private_logs: effect.privateLogs.map((log) =>
      hexAll(log.getEmittedFields()),
    ),
    public_logs: effect.publicLogs.map((log) => ({
      contract_address: hex(log.contractAddress.toField()),
      fields: hexAll(log.fields),
    })),
    contract_class_log: classLog
      ? {
          contract_address: hex(classLog.contractAddress.toField()),
          fields: hexAll(classLog.getEmittedFields()),
          hash: hex(classLogHash),
        }
      : null,
    blob_fields: hexAll(effect.toBlobFields()),
    category_hashes: hexAll(categoryHashes),
    categories_hash: hex(categoriesHash),
    leaf: hex(await effect.computeTxEffectsTreeLeaf(categoriesHash)),
  });
}

const blockVectors = [];
for (const txs of [[0], [0, 1], [0, 1, 2], [0, 1, 2, 3, 4]]) {
  const body = new Body(txs.map((i) => effects[i]));
  const { leaves, root } = await body.computeTxEffectsTree();
  leaves.forEach((leaf, i) => {
    if (hex(leaf) !== txVectors[txs[i]].leaf) {
      throw new Error("a block's leaf differs from its transaction's leaf");
    }
  });
  blockVectors.push({ txs, leaves: hexAll(leaves), root: hex(root) });
}

const vectors = { tx_effects: txVectors, blocks: blockVectors };

mkdirSync(dirname(output), { recursive: true });
writeFileSync(output, JSON.stringify(vectors, null, 1) + "\n");
console.log(
  `${output}: ${txVectors.length} tx_effects, ${blockVectors.length} blocks`,
);
