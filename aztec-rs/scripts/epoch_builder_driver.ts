// Drives the epoch builder service (input-builders/aztec-epoch-service) over one epoch that is on L1: it
// reads the epoch's checkpoints, blocks, L1-to-L2 messages and transactions from a node and sends
// them as `StartEpoch`, `AddBlock`, `EndCheckpoint` and `Finish` requests. It only copies fields
// into the requests (the schema names the TS source of each); everything derived happens in Rust.
//
// scripts/gen_epoch_fixture.sh copies this file and the generated client
// (scripts/generated/epoch-builder, from gen_epoch_builder_client.sh) next to the end-to-end test
// that imports it, as `epoch_builder_driver.ts` and `generated/epoch-builder/`.
import { UdsIpcClient } from '@aztec-foundation/ipc-runtime';

import { BlockNumber, CheckpointNumber, type EpochNumber } from '@aztec-labs/foundation/branded-types';
import { Fr } from '@aztec-labs/foundation/curves/bn254';
import { getVKTreeRoot } from '@aztec-labs/noir-protocol-circuits-types/vk-tree';
import { ProtocolContractsList } from '@aztec-labs/protocol-contracts';
import type { AztecNode } from '@aztec-labs/stdlib/interfaces/client';
import type { L1ToL2MessageSource } from '@aztec-labs/stdlib/messaging';
import type { CheckpointHeader } from '@aztec-labs/stdlib/rollup';
import type { BlockHeader, Tx } from '@aztec-labs/stdlib/tx';
import { type ChildProcess, spawn } from 'node:child_process';

import type * as wire from './generated/epoch-builder/api_types.js';
import { AsyncApi } from './generated/epoch-builder/async.js';

const field = (value: { toBuffer(): Uint8Array } | bigint | number): wire.Fr =>
  typeof value === 'bigint' || typeof value === 'number' ? new Fr(value).toBuffer() : value.toBuffer();

const tree = (t: { root: Fr; nextAvailableLeafIndex: bigint | number }): wire.TreeSnapshot => ({
  root: field(t.root),
  nextAvailableLeafIndex: Number(t.nextAvailableLeafIndex),
});

const gasFees = (g: { feePerDaGas: bigint; feePerL2Gas: bigint }): wire.GasFees => ({
  feePerDaGas: field(g.feePerDaGas),
  feePerL2Gas: field(g.feePerL2Gas),
});

/** A block header as the schema's `BlockHeader`. */
export function blockHeader(h: BlockHeader): wire.BlockHeader {
  const g = h.globalVariables;
  return {
    lastArchive: tree(h.lastArchive),
    state: {
      l1ToL2MessageTree: tree(h.state.l1ToL2MessageTree),
      partial: {
        noteHashTree: tree(h.state.partial.noteHashTree),
        nullifierTree: tree(h.state.partial.nullifierTree),
        publicDataTree: tree(h.state.partial.publicDataTree),
      },
    },
    spongeBlobHash: field(h.spongeBlobHash),
    txEffectsTreeRoot: field(h.txEffectsTreeRoot),
    globalVariables: {
      chainId: field(g.chainId),
      version: field(g.version),
      blockNumber: Number(g.blockNumber),
      slotNumber: Number(g.slotNumber),
      timestamp: Number(g.timestamp),
      coinbase: field(g.coinbase.toField()),
      feeRecipient: field(g.feeRecipient.toField()),
      gasFees: gasFees(g.gasFees),
    },
    totalFees: field(h.totalFees),
    totalManaUsed: field(h.totalManaUsed),
  };
}

/** A checkpoint header as the schema's `CheckpointHeader`. */
export function checkpointHeader(h: CheckpointHeader): wire.CheckpointHeader {
  return {
    lastArchiveRoot: field(h.lastArchiveRoot),
    blockHeadersHash: field(h.blockHeadersHash),
    blobsHash: field(h.blobsHash),
    inboxRollingHash: field(h.inboxRollingHash),
    epochOutHash: field(h.epochOutHash),
    slotNumber: Number(h.slotNumber),
    timestamp: Number(h.timestamp),
    coinbase: field(h.coinbase.toField()),
    feeRecipient: field(h.feeRecipient.toField()),
    gasFees: gasFees(h.gasFees),
    totalManaUsed: field(h.totalManaUsed),
    accumulatedFees: field(h.accumulatedFees),
  };
}

/** A transaction as the schema's `Tx`. */
export function txMessage(tx: Tx): wire.Tx {
  return {
    isPublic: tx.data.forPublic !== undefined,
    publicInputs: tx.data.publicInputs().toFields().map(field),
    proof: tx.chonkProof.fields.map(field),
    calldata: tx.publicFunctionCalldata.map(c => ({
      hash: field(c.hash),
      values: c.values.map(field),
    })),
    contractClassLogFields: tx.contractClassLogFields.map(log => log.fields.map(field)),
  };
}

/** What the driver reads an epoch from. */
export interface EpochSource {
  node: Pick<AztecNode, 'getCheckpointsData' | 'getCheckpoint' | 'getBlock' | 'getBlockData' | 'getTxsByHash'>;
  messages: Pick<L1ToL2MessageSource, 'getL1ToL2MessagesBetweenLeafCounts'>;
  /** Transactions to use for hashes the node no longer has (a mined transaction leaves its pool). */
  knownTxs?: Iterable<Tx>;
}

/** Where the builder's outside world comes from and where it writes. */
export interface EpochBuilderRun {
  epochId: number;
  /** The epoch's number on L1. */
  epoch: EpochNumber;
  /** The world state database's socket and the contract database's, with the fork key registered for the builder. */
  wsdbSocket: string;
  cdbSocket: string;
  cdbForkId: number;
  workDir: string;
  /** The request log, the seed and the input the service writes. */
  requestLogPath: string;
  recordSeedPath: string;
  outPath: string;
  /** Also run the epoch program's own code over the input in `Finish`. */
  preflight?: boolean;
  log?: (message: string) => void;
}

/** What a run of the driver reports. */
export interface EpochBuilderResult {
  firstBlock: number;
  blocks: wire.EpochBuilderAddBlockResponse[];
  checkpoints: wire.EpochBuilderEndCheckpointResponse[];
  finish: wire.EpochBuilderFinishResponse;
  status: wire.EpochStatus;
  /** Wall time of the whole run in milliseconds. */
  millis: number;
}

const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString('hex');

/** A running `aztec-epoch-builder` process and a client of it. */
export class EpochBuilderService {
  private constructor(
    private readonly process: ChildProcess,
    private readonly client: UdsIpcClient,
    readonly api: AsyncApi,
  ) {}

  /** Starts the binary on `socket` (a `.sock` path under 108 bytes) and connects to it. */
  static async start(binary: string, socket: string, log: (message: string) => void = () => {}) {
    const child = spawn(binary, ['--socket', socket], {
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    const exited = new Promise<never>((_, reject) => {
      child.on('exit', (code, signal) => reject(new Error(`${binary} exited early (${code ?? signal})`)));
    });
    child.stdout!.on('data', d => log(`builder: ${String(d).trimEnd()}`));
    child.stderr!.on('data', d => log(`builder: ${String(d).trimEnd()}`));
    const client = await Promise.race([UdsIpcClient.connect(socket, { connectTimeoutMs: 120_000 }), exited]);
    child.removeAllListeners('exit');
    return new EpochBuilderService(child, client, new AsyncApi(client));
  }

  /** Stops the process. */
  async stop() {
    await this.client.destroy().catch(() => {});
    this.process.kill('SIGTERM');
    await new Promise<void>(resolve => {
      if (this.process.exitCode !== null) {
        resolve();
      } else {
        this.process.once('exit', () => resolve());
      }
    });
  }
}

/**
 * Builds the input of the epoch `run.epoch` from `source` through the service behind `api`: starts
 * the epoch from the block before its first, sends each checkpoint's blocks and the checkpoint's
 * end in order, and finishes (closing the epoch). The service checks every header against the ones
 * sent, which are the ones L1 holds.
 */
export async function buildEpoch(
  api: AsyncApi,
  source: EpochSource,
  run: EpochBuilderRun,
): Promise<EpochBuilderResult> {
  const log = run.log ?? (() => {});
  const started = Date.now();
  const { node, messages } = source;
  const known = new Map<string, Tx>();
  for (const tx of source.knownTxs ?? []) {
    known.set(tx.getTxHash().toString(), tx);
  }

  const checkpoints = (await node.getCheckpointsData({ epoch: run.epoch })).sort(
    (a, b) => a.checkpointNumber - b.checkpointNumber,
  );
  if (checkpoints.length === 0) {
    throw new Error(`epoch ${run.epoch} has no checkpoints on L1`);
  }
  checkpoints.forEach((c, i) => {
    if (c.checkpointNumber !== checkpoints[0].checkpointNumber + i) {
      throw new Error(`epoch ${run.epoch}'s checkpoints are not contiguous at ${c.checkpointNumber}`);
    }
  });
  const first = checkpoints[0];
  const previous = (await node.getBlockData(BlockNumber(first.startBlock - 1)))!;
  const previousCheckpoint =
    first.checkpointNumber > 1 ? (await node.getCheckpoint(CheckpointNumber(first.checkpointNumber - 1)))! : undefined;
  const firstBlock = (await node.getBlock(first.startBlock))!;

  const protocolContracts = ProtocolContractsList;
  const [anyTx] = known.values();
  const protocolContractsHash = anyTx?.data.constants.protocolContractsHash ?? (await protocolContracts.hash());

  await api.startEpoch({
    epochId: run.epochId,
    constants: {
      chainId: field(firstBlock.header.globalVariables.chainId),
      version: field(firstBlock.header.globalVariables.version),
      vkTreeRoot: field(getVKTreeRoot()),
      protocolContractsHash: field(protocolContractsHash),
      proverId: field(first.header.coinbase.toField()),
    },
    protocolContracts: protocolContracts.derivedAddresses.map(a => field(a.toField())),
    previousBlock: blockHeader(previous.header),
    previousArchiveRoot: field(previous.archive.root),
    previousInboxRollingHash: field(previousCheckpoint?.header.inboxRollingHash ?? Fr.ZERO),
    sources: {
      wsdbSocket: run.wsdbSocket,
      cdbSocket: run.cdbSocket,
      cdbForkId: run.cdbForkId,
      seedPath: null,
    },
    snapshots: null,
    workDir: run.workDir,
    requestLogPath: run.requestLogPath,
    recordSeedPath: run.recordSeedPath,
  });

  const blockReports: wire.EpochBuilderAddBlockResponse[] = [];
  const checkpointReports: wire.EpochBuilderEndCheckpointResponse[] = [];
  let parent = previous.header;
  for (const checkpoint of checkpoints) {
    for (let i = 0; i < checkpoint.blockCount; i++) {
      const number = checkpoint.startBlock + i;
      const block = (await node.getBlock(BlockNumber(number), {
        includeTransactions: true,
      }))!;
      const from = BigInt(parent.state.l1ToL2MessageTree.nextAvailableLeafIndex);
      const to = BigInt(block.header.state.l1ToL2MessageTree.nextAvailableLeafIndex);
      const slice = to > from ? await messages.getL1ToL2MessagesBetweenLeafCounts(from, to) : [];

      const hashes = block.body.txEffects.map(e => e.txHash);
      const fromNode = new Map<string, Tx>();
      if (hashes.length > 0) {
        for (const tx of await node.getTxsByHash(hashes, {
          includeProof: true,
        })) {
          if (tx.chonkProof.fields.length > 0) {
            fromNode.set(tx.getTxHash().toString(), tx);
          }
        }
      }
      const txs = hashes.map(h => {
        const tx = fromNode.get(h.toString()) ?? known.get(h.toString());
        if (!tx) {
          throw new Error(`block ${number}: transaction ${h} is neither on the node nor among the known ones`);
        }
        return txMessage(tx);
      });

      const report = await api.addBlock({
        epochId: run.epochId,
        header: blockHeader(block.header),
        l1ToL2Messages: slice.map(field),
        txs,
      });
      blockReports.push(report);
      log(
        `block ${number}: ${report.txs} txs (${report.publicTxs} public), ${slice.length} messages, reduce ` +
          `${report.reduceMicros / 1000} ms, derive ${report.deriveMicros / 1000} ms, transition ` +
          `${report.transitionMicros / 1000} ms, checks ${report.checksMicros / 1000} ms`,
      );
      parent = block.header;
    }
    const end = await api.endCheckpoint({
      epochId: run.epochId,
      header: checkpointHeader(checkpoint.header),
    });
    checkpointReports.push(end);
    log(
      `checkpoint ${checkpoint.checkpointNumber} (index ${end.index}): header matches L1, ${end.blobs} blobs, ` +
        `opening ${end.openingMicros / 1000} ms, end ${end.endMicros / 1000} ms`,
    );
  }

  const status = (await api.status({ epochId: run.epochId })).epochs[0];
  const finish = await api.finish({
    epochId: run.epochId,
    outPath: run.outPath,
    preflight: run.preflight ?? null,
    close: true,
  });
  log(
    `finish: ${finish.inputBytes} bytes, ${finish.txs} txs, digest ${hex(finish.digest)}, sha256 ${hex(finish.sha256)}`,
  );
  return {
    firstBlock: first.startBlock,
    blocks: blockReports,
    checkpoints: checkpointReports,
    finish,
    status,
    millis: Date.now() - started,
  };
}
