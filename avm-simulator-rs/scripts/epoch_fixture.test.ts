// Records an epoch fixture for avm-simulator-rs: real Chonk proofs of token transfers, the hiding
// kernels' VKs with their VK tree paths, the blocks and checkpoints that hold the transfers, and the
// world state the epoch starts from. scripts/gen_epoch_fixture.sh copies this file into
// end-to-end/src/automine/ and runs it with DUMP_AVM_INPUTS_TO_DIR set, so that the node also dumps
// the AVM inputs of the public transfers.
//
// $EPOCH_FIXTURE_BLOCKS blocks (default 2) of $EPOCH_FIXTURE_TXS_PER_BLOCK transactions each
// (default 2, even): half private transfers, half public ones, alternating, from distinct senders,
// since private transfers in one block from one sender would spend the same notes.
//
// It writes to $EPOCH_FIXTURE_OUT:
// - fixture.json: the epoch's constants, the hinted root rollup outputs, the full header of the
//   block before the epoch, the checkpoints (full header, the node's blob fields, the versioned
//   hashes of its blobs from the CheckpointProposed event on L1) with their blocks (full header,
//   L1-to-L2 messages, and their txs in order: hash, kind, and the fields of the tx's contract
//   class log if it has one), and `start`: witnesses from the world state at the block
//   before the epoch, for each tree, of the leaves the epoch's transactions touch and of the next
//   free leaf (`paths`: index, preimage fields, sibling path), and the low leaf of each nullifier and
//   public data slot they write (`lowLeaves`);
// - txs/<tx hash>/kernel_public_inputs and chonk_proof: the kernel's public inputs, and the Chonk
//   proof as bb writes it (the public inputs, then the proof), 32 big-endian bytes per field;
// - vks/<circuit>.vk: the hiding kernel's VK as bb writes it, and vks/<circuit>.json its fields,
//   hash, VK tree index and sibling path.
import { RollupContract } from '@aztec-labs/ethereum/contracts';
import { Fr } from '@aztec-labs/foundation/curves/bn254';
import { TokenContract } from '@aztec-labs/noir-contracts.js/Token';
import { getVKTreeRoot } from '@aztec-labs/noir-protocol-circuits-types/vk-tree';
import { getVkData } from '@aztec-labs/noir-protocol-circuits-types/server/vks';
import { BlockNumber, CheckpointNumber } from '@aztec-labs/foundation/branded-types';
import { bufferToHex } from '@aztec-labs/foundation/string';
import { NO_WAIT } from '@aztec-labs/aztec.js/contracts';
import { waitForTx } from '@aztec-labs/aztec.js/node';
import { MerkleTreeId } from '@aztec-labs/stdlib/trees';
import { jest } from '@jest/globals';
import { mkdir, writeFile } from 'fs/promises';
import { join } from 'path';

import { mintTokensToPrivate } from '../fixtures/token_utils.js';
import { type ProvenTx, proveInteraction } from '../test-wallet/utils.js';
import { AutomineTestContext } from './automine_test_context.js';

const BLOCKS = Number(process.env.EPOCH_FIXTURE_BLOCKS ?? 2);
const TXS_PER_BLOCK = Number(process.env.EPOCH_FIXTURE_TXS_PER_BLOCK ?? 2);
const PAIRS = TXS_PER_BLOCK / 2;
const ACCOUNTS = Math.max(2, PAIRS);

const hex = (value: { toString(): string }) => value.toString();
const fieldBytes = (fields: Fr[]) => Buffer.concat(fields.map(f => f.toBuffer()));

/** A witness of a leaf in the world state the epoch starts from. */
type Path = { index: string; leaf: string[]; siblingPath: string[] };
type LowLeaf = { key: string; index: string };

describe('avm-sim epoch fixture', () => {
  jest.setTimeout(60 * 60 * 1000);

  const out = process.env.EPOCH_FIXTURE_OUT;
  let t: AutomineTestContext;

  beforeAll(async () => {
    if (!out) {
      throw new Error('EPOCH_FIXTURE_OUT is not set');
    }
    if (!Number.isInteger(PAIRS) || PAIRS < 1) {
      throw new Error('EPOCH_FIXTURE_TXS_PER_BLOCK must be a positive even number');
    }
    t = await AutomineTestContext.setup({ numberOfAccounts: ACCOUNTS, pxeOpts: { proverEnabled: true } });
  });

  afterAll(() => t?.context.teardown());

  it('records real proofs of private and public transfers and the world state they start from', async () => {
    const { wallet, aztecNode, aztecNodeAdmin, logger, accounts } = t;
    const admin = accounts[0];

    const { contract: token } = await TokenContract.deploy(wallet, admin, 'USDC', 'USD', 18n).send({ from: admin });
    for (const account of accounts) {
      await token.methods.mint_to_public(account, 10_000n).send({ from: admin });
      await mintTokensToPrivate(token, admin, account, 10_000n);
    }

    // Each block: PAIRS private transfers and PAIRS public ones, alternating, sender i to i + 1.
    await aztecNodeAdmin.setConfig({ minTxsPerBlock: TXS_PER_BLOCK });
    const txs: { tx: ProvenTx; kind: 'private' | 'public' }[] = [];
    const blockNumbers: BlockNumber[] = [];
    for (let round = 0; round < BLOCKS; round++) {
      const proven: { tx: ProvenTx; kind: 'private' | 'public' }[] = [];
      for (let i = 0; i < PAIRS; i++) {
        const from = accounts[i % ACCOUNTS];
        const to = accounts[(i + 1) % ACCOUNTS];
        const amount = BigInt(10 + round * PAIRS + i);
        proven.push({
          tx: await proveInteraction(wallet, token.methods.transfer(to, amount), { from }),
          kind: 'private',
        });
        proven.push({
          tx: await proveInteraction(wallet, token.methods.transfer_in_public(from, to, 2n * amount, 0), { from }),
          kind: 'public',
        });
      }
      const hashes = await Promise.all(proven.map(p => p.tx.send({ wait: NO_WAIT })));
      const receipts = await Promise.all(hashes.map(h => waitForTx(aztecNode, h)));
      expect(new Set(receipts.map(r => r.blockNumber)).size).toBe(1);
      blockNumbers.push(receipts[0].blockNumber!);
      txs.push(...proven);
      logger.info(`Round ${round} landed in block ${receipts[0].blockNumber}`);
    }

    for (const { tx, kind } of txs) {
      expect(tx.data.forPublic !== undefined).toBe(kind === 'public');
      const dir = join(out!, 'txs', tx.getTxHash().toString());
      await mkdir(dir, { recursive: true });
      const publicInputs = tx.data.publicInputs().toFields();
      await writeFile(join(dir, 'kernel_public_inputs'), fieldBytes(publicInputs));
      await writeFile(join(dir, 'chonk_proof'), fieldBytes([...publicInputs, ...tx.chonkProof.fields]));
    }

    await mkdir(join(out!, 'vks'), { recursive: true });
    for (const circuit of ['HidingKernelToRollup', 'HidingKernelToPublic'] as const) {
      const vkData = getVkData(circuit);
      await writeFile(join(out!, 'vks', `${circuit}.vk`), vkData.vk.keyAsBytes);
      await writeFile(
        join(out!, 'vks', `${circuit}.json`),
        JSON.stringify(
          {
            key: vkData.vk.keyAsFields.key.map(hex),
            hash: hex(vkData.vk.keyAsFields.hash),
            leafIndex: vkData.leafIndex,
            siblingPath: vkData.siblingPath.map(hex),
          },
          null,
          2,
        ),
      );
    }

    const blocks = await Promise.all(
      blockNumbers.map(async n => (await aztecNode.getBlock(n, { includeTransactions: true }))!),
    );
    const checkpointNumbers = [...new Set(blocks.map(b => b.checkpointNumber))];
    const checkpoints = await Promise.all(checkpointNumbers.map(async n => (await aztecNode.getCheckpoint(n))!));
    // The range must hold every block of its checkpoints, so that the epoch program sees all their txs.
    for (const checkpoint of checkpoints) {
      for (let i = 0; i < checkpoint.blockCount; i++) {
        expect(blockNumbers).toContain(checkpoint.startBlock + i);
      }
    }
    const previousCheckpoint = (await aztecNode.getCheckpoint(CheckpointNumber(checkpointNumbers[0] - 1)))!;
    const last = checkpoints[checkpoints.length - 1];

    // The world state at the block before the epoch.
    const startBlock = BlockNumber(blockNumbers[0] - 1);
    const previousHeader = (await aztecNode.getBlock(startBlock))!.header;
    const worldState = t.context.aztecNodeService['worldStateSynchronizer'];
    const snapshot = worldState.getSnapshot(startBlock);
    const startState = previousHeader.state;
    expect((await snapshot.getTreeInfo(MerkleTreeId.ARCHIVE)).root).toEqual(blocks[0].header.lastArchive.root.toBuffer());
    expect((await snapshot.getTreeInfo(MerkleTreeId.NOTE_HASH_TREE)).root).toEqual(
      startState.partial.noteHashTree.root.toBuffer(),
    );

    const path = async (tree: MerkleTreeId, index: bigint, leaf: string[]): Promise<Path> => ({
      index: index.toString(),
      leaf,
      siblingPath: (await snapshot.getSiblingPath(tree, index)).toFields().map(hex),
    });
    const lowLeaf = async (tree: MerkleTreeId.NULLIFIER_TREE | MerkleTreeId.PUBLIC_DATA_TREE, key: Fr) => {
      const low = (await snapshot.getPreviousValueIndex(tree, key.toBigInt()))!;
      const preimage = (await snapshot.getLeafPreimage(tree, low.index))!;
      return {
        path: await path(tree, low.index, preimage.toHashInputs().map(b => bufferToHex(b))),
        lowLeaf: { key: hex(key), index: low.index.toString() },
      };
    };
    const nextFree = async (tree: MerkleTreeId, index: bigint) => [await path(tree, index, [])];
    const start = {
      noteHash: { paths: await nextFree(MerkleTreeId.NOTE_HASH_TREE, startState.partial.noteHashTree.nextAvailableLeafIndex) },
      nullifier: {
        paths: await nextFree(MerkleTreeId.NULLIFIER_TREE, startState.partial.nullifierTree.nextAvailableLeafIndex),
        lowLeaves: [] as LowLeaf[],
      },
      publicData: {
        paths: await nextFree(MerkleTreeId.PUBLIC_DATA_TREE, startState.partial.publicDataTree.nextAvailableLeafIndex),
        lowLeaves: [] as LowLeaf[],
      },
      l1ToL2: {
        paths: await nextFree(MerkleTreeId.L1_TO_L2_MESSAGE_TREE, startState.l1ToL2MessageTree.nextAvailableLeafIndex),
      },
      archive: { paths: await nextFree(MerkleTreeId.ARCHIVE, BigInt(startBlock) + 1n) },
    };
    for (const effect of blocks.flatMap(b => b.body.txEffects)) {
      for (const nullifier of effect.nullifiers) {
        const { path: p, lowLeaf: l } = await lowLeaf(MerkleTreeId.NULLIFIER_TREE, nullifier);
        start.nullifier.paths.push(p);
        start.nullifier.lowLeaves.push(l);
      }
      for (const write of effect.publicDataWrites) {
        const { path: p, lowLeaf: l } = await lowLeaf(MerkleTreeId.PUBLIC_DATA_TREE, write.leafSlot);
        start.publicData.paths.push(p);
        start.publicData.lowLeaves.push(l);
      }
    }
    const anchors = new Set([
      Number(startBlock),
      ...txs.map(({ tx }) => Number(tx.data.constants.anchorBlockHeader.globalVariables.blockNumber)),
    ]);
    for (const n of [...anchors].filter(n => n <= startBlock)) {
      const hash = await (await aztecNode.getBlock(BlockNumber(n)))!.header.hash();
      start.archive.paths.push(await path(MerkleTreeId.ARCHIVE, BigInt(n), [hex(hash)]));
    }

    // Each block's L1-to-L2 messages, from the world state after it.
    const messages = async (n: BlockNumber, from: bigint, to: bigint) => {
      const after = worldState.getSnapshot(n);
      const leaves: string[] = [];
      for (let i = from; i < to; i++) {
        leaves.push(hex((await after.getLeafValue(MerkleTreeId.L1_TO_L2_MESSAGE_TREE, i))!));
      }
      return leaves;
    };
    let messageCount = startState.l1ToL2MessageTree.nextAvailableLeafIndex;

    const fixture = {
      chainId: hex(blocks[0].header.globalVariables.chainId),
      version: hex(blocks[0].header.globalVariables.version),
      vkTreeRoot: hex(getVKTreeRoot()),
      protocolContractsHash: hex(txs[0].tx.data.constants.protocolContractsHash),
      proverId: hex(checkpoints[0].header.coinbase.toField()),
      previousArchiveRoot: hex(blocks[0].header.lastArchive.root),
      newArchiveRoot: hex(blocks[blocks.length - 1].archive.root),
      outHash: hex(last.header.epochOutHash),
      previousInboxRollingHash: hex(previousCheckpoint.header.inboxRollingHash),
      endInboxRollingHash: hex(last.header.inboxRollingHash),
      previousBlockHeader: previousHeader.toFields().map(hex),
      checkpoints: [] as unknown[],
      start,
    };
    const { l1Client, l1ContractAddresses } = t.context.deployL1ContractsValues;
    const rollup = new RollupContract(l1Client, l1ContractAddresses.rollupAddress.toString());
    const proposed = await rollup.getCheckpointProposedEvents(0n, await l1Client.getBlockNumber({ cacheTime: 0 }));
    const blockSource = t.context.aztecNodeService['blockSource'];
    for (const checkpoint of checkpoints) {
      const checkpointBlocks = [];
      for (const b of blocks.filter(b => b.checkpointNumber === checkpoint.number)) {
        const next = b.header.state.l1ToL2MessageTree.nextAvailableLeafIndex;
        checkpointBlocks.push({
          number: b.number,
          headerHash: hex(await b.header.hash()),
          header: b.header.toFields().map(hex),
          globalVariables: b.header.globalVariables.toFields().map(hex),
          l1ToL2Messages: await messages(b.number, messageCount, next),
          txs: b.body.txEffects.map(e => {
            const hash = e.txHash.toString();
            const { tx, kind } = txs.find(({ tx }) => tx.getTxHash().toString() === hash)!;
            const classLog = tx.contractClassLogFields[0];
            return { hash, kind, ...(classLog ? { contractClassLogFields: classLog.fields.map(hex) } : {}) };
          }),
        });
        messageCount = next;
      }
      const h = checkpoint.header;
      const published = (await blockSource.getCheckpoint({ number: checkpoint.number }))!;
      const event = proposed.find(e => e.args.checkpointNumber === checkpoint.number);
      fixture.checkpoints.push({
        number: checkpoint.number,
        headerHash: hex(await h.hash()),
        coinbase: hex(h.coinbase.toField()),
        fees: hex(h.accumulatedFees),
        header: {
          lastArchiveRoot: hex(h.lastArchiveRoot),
          blockHeadersHash: hex(h.blockHeadersHash),
          blobsHash: hex(h.blobsHash),
          inboxRollingHash: hex(h.inboxRollingHash),
          epochOutHash: hex(h.epochOutHash),
          slotNumber: h.slotNumber.toString(),
          timestamp: h.timestamp.toString(),
          coinbase: hex(h.coinbase.toField()),
          feeRecipient: hex(h.feeRecipient.toField()),
          feePerDaGas: h.gasFees.feePerDaGas.toString(),
          feePerL2Gas: h.gasFees.feePerL2Gas.toString(),
          totalManaUsed: hex(h.totalManaUsed),
          accumulatedFees: hex(h.accumulatedFees),
        },
        blobFields: published.checkpoint.toBlobFields().map(hex),
        versionedBlobHashes: (event?.args.versionedBlobHashes ?? []).map(b => bufferToHex(b)),
        blocks: checkpointBlocks,
      });
    }
    await writeFile(join(out!, 'fixture.json'), JSON.stringify(fixture, null, 2));
    logger.info(`Wrote the epoch fixture to ${out}`, { blocks: blockNumbers, checkpoints: checkpointNumbers });
  });
});
