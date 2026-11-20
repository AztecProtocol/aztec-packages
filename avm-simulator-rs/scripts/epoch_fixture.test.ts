// Records an epoch fixture for avm-simulator-rs: real Chonk proofs of token transfers, the hiding
// kernels' VKs with their VK tree paths, the blocks and checkpoints that hold the transfers, and the
// world state the epoch starts from. The fixture is one complete epoch. scripts/gen_epoch_fixture.sh copies this file into
// end-to-end/src/automine/ and runs it with DUMP_AVM_INPUTS_TO_DIR set, so that the node also dumps
// the AVM inputs of the public transfers.
//
// $EPOCH_FIXTURE_SCHEDULE (default "2,2") is a comma-separated list of transaction counts, one per
// block. The automine sequencer makes each block its own checkpoint in the next slot, so the epoch
// has one checkpoint per entry. After the setup (token deploy and mints) the test mines empty
// blocks until the chain tip is in the last slot before an epoch, marks the chain proven, and
// builds the scheduled blocks from that epoch's first slot on. A block with 0 transactions is empty.
// A block with k transactions holds k transfers, private and public alternating, starting with a
// private one in even blocks and a public one in odd blocks. The j-th private transfer of a block
// is sent from account j, and likewise the public ones, since private transfers in one block from
// one sender would spend the same notes. The first block with transactions also holds one more: it
// publishes the Child contract's class and deploys an instance of it; the next block with
// transactions holds a call of that instance's public function as well.
//
// It writes to $EPOCH_FIXTURE_OUT:
// - fixture.json: the epoch's constants, the hinted root rollup outputs, the full header of the
//   block before the epoch, the checkpoints (full header, the node's blob fields, the versioned
//   hashes of its blobs from the CheckpointProposed event on L1) with their blocks (full header,
//   L1-to-L2 messages, and their txs in order: hash, kind, and the fields of the tx's contract
//   class log if it has one, as many as the log's emitted length), and `start`: witnesses from
//   the world state at the block before the epoch, for each tree, of the leaves the epoch's
//   transactions touch and of the next free leaf (`paths`: index, preimage fields, sibling path),
//   and the low leaf of each nullifier and public data slot they write (`lowLeaves`);
// - txs/<tx hash>/kernel_public_inputs and chonk_proof: the kernel's public inputs, and the Chonk
//   proof as bb writes it (the public inputs, then the proof), 32 big-endian bytes per field;
// - vks/<circuit>.vk: the hiding kernel's VK as bb writes it, and vks/<circuit>.json its fields,
//   hash, VK tree index and sibling path.
import { RollupContract } from '@aztec-labs/ethereum/contracts';
import { Fr } from '@aztec-labs/foundation/curves/bn254';
import { TokenContract } from '@aztec-labs/noir-contracts.js/Token';
import { ChildContract } from '@aztec-labs/noir-test-contracts.js/Child';
import { getVKTreeRoot } from '@aztec-labs/noir-protocol-circuits-types/vk-tree';
import { getVkData } from '@aztec-labs/noir-protocol-circuits-types/server/vks';
import { BlockNumber, CheckpointNumber, SlotNumber } from '@aztec-labs/foundation/branded-types';
import { retryUntil } from '@aztec-labs/foundation/retry';
import { Timer } from '@aztec-labs/foundation/timer';
import { bufferToHex } from '@aztec-labs/foundation/string';
import { NO_WAIT } from '@aztec-labs/aztec.js/contracts';
import { waitForTx } from '@aztec-labs/aztec.js/node';
import { getEpochAtSlot } from '@aztec-labs/stdlib/epoch-helpers';
import { MerkleTreeId } from '@aztec-labs/stdlib/trees';
import { jest } from '@jest/globals';
import { mkdir, writeFile } from 'fs/promises';
import { join } from 'path';

import { mintTokensToPrivate } from '../fixtures/token_utils.js';
import { type ProvenTx, proveInteraction } from '../test-wallet/utils.js';
import { AutomineTestContext } from './automine_test_context.js';

type Kind = 'private' | 'public';

const SCHEDULE = (process.env.EPOCH_FIXTURE_SCHEDULE ?? '2,2')
  .split(',')
  .map(n => (/^\d+$/.test(n.trim()) ? Number(n) : NaN));

/** The kinds of the transactions of block `index` with `count` transactions, in order. */
const kindsOf = (index: number, count: number): Kind[] =>
  Array.from({ length: count }, (_, j): Kind => ((index + j) % 2 === 0 ? 'private' : 'public'));

const ACCOUNTS = Math.max(2, ...SCHEDULE.map((count, i) => kindsOf(i, count).filter(k => k === 'private').length));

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
    if (SCHEDULE.some(n => !Number.isInteger(n) || n < 0)) {
      throw new Error('EPOCH_FIXTURE_SCHEDULE must be a comma-separated list of non-negative integers');
    }
    if (SCHEDULE.reduce((a, b) => a + b, 0) < 1) {
      throw new Error('EPOCH_FIXTURE_SCHEDULE must hold at least one transaction');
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

    const { epochDuration } = await aztecNode.getL1Constants();
    if (SCHEDULE.length > epochDuration) {
      throw new Error(`EPOCH_FIXTURE_SCHEDULE has ${SCHEDULE.length} blocks but an epoch has ${epochDuration} slots`);
    }
    const slotOf = (checkpoint: { header: { slotNumber: number | bigint } }) => Number(checkpoint.header.slotNumber);
    const tip = async () => {
      const block = (await aztecNode.getBlock(await aztecNode.getBlockNumber()))!;
      const checkpoint = (await retryUntil(
        () => aztecNode.getCheckpoint(block.checkpointNumber),
        'tip checkpoint',
        30,
        0.1,
      ))!;
      return { block: block.number, checkpoint };
    };
    const mine = async () => {
      const before = await aztecNode.getBlockNumber();
      await aztecNode.mineBlock();
      await retryUntil(async () => (await aztecNode.getBlockNumber()) > before, 'mined block', 30, 0.1);
      return tip();
    };

    // The epoch to record is the one after the setup's, and the checkpoint before it is the setup's last.
    const setupTip = await tip();
    const firstSlot = (Math.floor(slotOf(setupTip.checkpoint) / epochDuration) + 1) * epochDuration;
    let current = setupTip;
    while (slotOf(current.checkpoint) < firstSlot - 1) {
      current = await mine();
    }
    expect(slotOf(current.checkpoint)).toBe(firstSlot - 1);
    await t.cheatCodes.rollup.markAsProven();
    expect(await aztecNode.getBlockNumber()).toBe(current.block);
    logger.info(`Epoch ${firstSlot / epochDuration} starts at slot ${firstSlot}, after block ${current.block}`);

    const txs: { tx: ProvenTx; kind: Kind }[] = [];
    const blockNumbers: BlockNumber[] = [];
    let amount = 10n;
    const kindOf = (tx: ProvenTx): Kind => (tx.data.forPublic === undefined ? 'private' : 'public');
    let child: ChildContract | undefined;
    let childCalled = false;
    for (const [index, count] of SCHEDULE.entries()) {
      let landed: { block: BlockNumber; checkpoint: typeof current.checkpoint };
      if (count === 0) {
        landed = await mine();
      } else {
        const proven: { tx: ProvenTx; kind: Kind }[] = [];
        if (!child) {
          const deployment = ChildContract.deploy(wallet, { deployer: accounts[0] });
          const timer = new Timer();
          const tx = await proveInteraction(wallet, deployment, { from: accounts[0] });
          logger.info(`Proved the Child deployment, its class publication included, in ${timer.ms()} ms`);
          proven.push({ tx, kind: kindOf(tx) });
          child = await deployment.register();
        } else if (!childCalled) {
          const tx = await proveInteraction(wallet, child.methods.pub_inc_value(1), { from: accounts[0] });
          proven.push({ tx, kind: kindOf(tx) });
          childCalled = true;
        }
        await aztecNodeAdmin.setConfig({ minTxsPerBlock: count + proven.length });
        const used = { private: 0, public: 0 };
        for (const kind of kindsOf(index, count)) {
          const j = used[kind]++;
          const from = accounts[j];
          const to = accounts[(j + 1) % ACCOUNTS];
          const methods =
            kind === 'private'
              ? token.methods.transfer(to, amount)
              : token.methods.transfer_in_public(from, to, 2n * amount, 0);
          const timer = new Timer();
          proven.push({ tx: await proveInteraction(wallet, methods, { from }), kind });
          logger.info(`Proved a ${kind} transfer in ${timer.ms()} ms`);
          amount++;
        }
        const hashes = await Promise.all(proven.map(p => p.tx.send({ wait: NO_WAIT })));
        const receipts = await Promise.all(hashes.map(h => waitForTx(aztecNode, h)));
        expect(new Set(receipts.map(r => r.blockNumber)).size).toBe(1);
        const block = (await aztecNode.getBlock(receipts[0].blockNumber!, { includeTransactions: true }))!;
        expect(block.body.txEffects.map(e => e.txHash.toString()).sort()).toEqual(
          hashes.map(h => h.toString()).sort(),
        );
        landed = await tip();
        expect(landed.block).toBe(block.number);
        txs.push(...proven);
      }
      expect(landed.block).toBe(current.block + 1);
      expect(slotOf(landed.checkpoint)).toBe(firstSlot + index);
      expect(landed.checkpoint.blockCount).toBe(1);
      expect(landed.checkpoint.startBlock).toBe(landed.block);
      blockNumbers.push(landed.block);
      current = landed;
      logger.info(`Block ${landed.block} (slot ${slotOf(landed.checkpoint)}) holds ${txs.length} txs so far`);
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
    expect(checkpoints.map(slotOf)).toEqual(SCHEDULE.map((_, i) => firstSlot + i));
    expect(getEpochAtSlot(SlotNumber(slotOf(previousCheckpoint)), { epochDuration })).toBeLessThan(
      getEpochAtSlot(SlotNumber(firstSlot), { epochDuration }),
    );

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
            const classLog = tx.getContractClassLogs()[0];
            const classLogFields = classLog?.fields.fields.slice(0, classLog.emittedLength).map(hex);
            return { hash, kind, ...(classLogFields ? { contractClassLogFields: classLogFields } : {}) };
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
