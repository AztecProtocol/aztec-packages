// Records an epoch fixture for avm-simulator-rs: real Chonk proofs of token transfers, the hiding
// kernels' VKs with their VK tree paths, the blocks and checkpoints that hold the transfers, and the
// world state the epoch starts from. The fixture is one complete epoch. scripts/gen_epoch_fixture.sh copies this file into
// end-to-end/src/automine/ and runs it with DUMP_AVM_INPUTS_TO_DIR set, so that the node also dumps
// the AVM inputs of the public transfers.
//
// $EPOCH_FIXTURE_SCHEDULE (default "2,2,0") is a comma-separated list of transaction counts, one per
// block. The automine sequencer makes each block its own checkpoint in the next slot, so the epoch
// has one checkpoint per entry. After the setup (token and Test contract deploys, mints, and an
// L1-to-L2 message that a block before the epoch consumes) the test mines empty blocks until the
// chain tip is in the last slot before an epoch, marks the chain proven, and builds the scheduled
// blocks from that epoch's first slot on. A block with 0 transactions is empty. A block with k
// transactions holds k transfers, private and public alternating, starting with a private one in
// even blocks and a public one in odd blocks. The j-th private transfer of a block is sent from
// account j, and likewise the public ones, since private transfers in one block from one sender
// would spend the same notes. The other transactions are sent from account 0:
// - the first block with transactions publishes the Child contract's class and deploys an instance
//   of it, and holds a private-only transaction that sends three L2-to-L1 messages;
// - the next block with transactions calls that instance's public function, consumes in public an
//   L1-to-L2 message that the epoch's first block appended, and sends one L2-to-L1 message from a
//   public function and one from a private-only transaction;
// - the last block, if it has transactions and comes at least two blocks after that one, sends one
//   more L2-to-L1 message from a private-only transaction.
// Two L1-to-L2 messages are sent before the epoch's first block and one before its third, each
// consumed by the block it is sent before: so two checkpoints consume messages, one of them two,
// and the second checkpoint consumes none. The test asserts that the epoch it records holds all of
// these, since their timing depends on L1.
//
// It writes to $EPOCH_FIXTURE_OUT:
// - fixture.json: the epoch's constants, the hinted root rollup outputs, the full header of the
//   block before the epoch, the checkpoints (full header, the node's blob fields, the versioned
//   hashes of its blobs from the CheckpointProposed event on L1) with their blocks (full header,
//   L1-to-L2 messages, and their txs in order: hash, kind, the hashes of its L2-to-L1 messages as
//   its effect holds them, the fields of the tx's contract class log if it has one, as many as the
//   log's emitted length, and for the transaction that consumes an L1-to-L2 message, the message's
//   leaf and index), and `start`: witnesses from
//   the world state at the block before the epoch, for each tree, of the leaves the epoch's
//   transactions touch and of the next free leaf (`paths`: index, preimage fields, sibling path),
//   and the low leaf of each nullifier and public data slot they write (`lowLeaves`);
// - txs/<tx hash>/kernel_public_inputs and chonk_proof: the kernel's public inputs, and the Chonk
//   proof as bb writes it (the public inputs, then the proof), 32 big-endian bytes per field;
// - vks/<circuit>.vk: the hiding kernel's VK as bb writes it, and vks/<circuit>.json its fields,
//   hash, VK tree index and sibling path.
import { EthAddress } from '@aztec-labs/aztec.js/addresses';
import { BatchCall } from '@aztec-labs/aztec.js/contracts';
import { computePrivateContentHash } from '@aztec-labs/aztec.js/crypto';
import { RollupContract } from '@aztec-labs/ethereum/contracts';
import { Fr } from '@aztec-labs/foundation/curves/bn254';
import { TokenContract } from '@aztec-labs/noir-contracts.js/Token';
import { ChildContract } from '@aztec-labs/noir-test-contracts.js/Child';
import { TestContract } from '@aztec-labs/noir-test-contracts.js/Test';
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

import { type SentL1ToL2Message, sendL1ToL2Message } from '../fixtures/l1_to_l2_messaging.js';
import { mintTokensToPrivate } from '../fixtures/token_utils.js';
import { type ProvenTx, proveInteraction } from '../test-wallet/utils.js';
import { AutomineTestContext } from './automine_test_context.js';

type Kind = 'private' | 'public';

const SCHEDULE = (process.env.EPOCH_FIXTURE_SCHEDULE ?? '2,2,0')
  .split(',')
  .map(n => (/^\d+$/.test(n.trim()) ? Number(n) : NaN));

/** The kinds of the transactions of block `index` with `count` transactions, in order. */
const kindsOf = (index: number, count: number): Kind[] =>
  Array.from({ length: count }, (_, j): Kind => ((index + j) % 2 === 0 ? 'private' : 'public'));

const ACCOUNTS = Math.max(2, ...SCHEDULE.map((count, i) => kindsOf(i, count).filter(k => k === 'private').length));

const hex = (value: { toString(): string }) => value.toString();
const fieldBytes = (fields: Fr[]) => Buffer.concat(fields.map(f => f.toBuffer()));

/** What the fixture records of a checkpoint, as far as its messages go. */
type RecordedCheckpoint = {
  blocks: {
    l1ToL2Messages: string[];
    txs: {
      hash: string;
      kind: Kind;
      l2ToL1Msgs: string[];
      consumesL1ToL2Message?: { msgHash: string; index: string };
    }[];
  }[];
};

/**
 * Asserts that the recorded epoch holds the messages the fixture is for: L1-to-L2 messages consumed in two
 * checkpoints, two or more in one, and none in a checkpoint after the first that consumes any; an L1-to-L2 message
 * appended in the epoch and consumed in public in a later block; and the L2-to-L1 messages of the transactions sent
 * for them, as many as each sent.
 */
function checkMessages(
  checkpoints: RecordedCheckpoint[],
  expected: { startCount: bigint; sendsMessages: Map<string, number>; consumer?: string; lateMessage: boolean },
) {
  expect(expected.startCount).toBeGreaterThan(0n);
  const consumed = checkpoints.map(c => c.blocks.reduce((n, b) => n + b.l1ToL2Messages.length, 0));
  const first = consumed.findIndex(n => n > 0);
  expect(consumed.filter(n => n > 0).length).toBeGreaterThanOrEqual(2);
  expect(Math.max(...consumed)).toBeGreaterThanOrEqual(2);
  expect(consumed.slice(first + 1)).toContain(0);

  const blocks = checkpoints.flatMap(c => c.blocks);
  let count = expected.startCount;
  let consumption: { appendedBefore: bigint; index: bigint } | undefined;
  for (const block of blocks) {
    for (const tx of block.txs) {
      if (tx.hash === expected.consumer) {
        const index = BigInt(tx.consumesL1ToL2Message!.index);
        consumption = { appendedBefore: count, index };
      }
      expect(tx.l2ToL1Msgs.length).toBe(expected.sendsMessages.get(tx.hash) ?? 0);
    }
    count += BigInt(block.l1ToL2Messages.length);
  }
  expect(consumption).toBeDefined();
  expect(consumption!.index).toBeGreaterThanOrEqual(expected.startCount);
  expect(consumption!.index).toBeLessThan(consumption!.appendedBefore);

  const withMessages = blocks
    .map(b => b.txs.filter(tx => tx.l2ToL1Msgs.length > 0))
    .filter(txs => txs.length > 0)
    .map(txs => txs.map(tx => `${tx.kind} ${tx.l2ToL1Msgs.length}`).sort());
  const late = expected.lateMessage ? [['private 1']] : [];
  expect(withMessages).toEqual([['private 3'], ['private 1', 'public 1'], ...late]);
}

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
    if (SCHEDULE.length < 3 || SCHEDULE.filter(n => n > 0).length < 2) {
      throw new Error('EPOCH_FIXTURE_SCHEDULE must have three blocks or more, two of them with transactions');
    }
    t = await AutomineTestContext.setup({ numberOfAccounts: ACCOUNTS, pxeOpts: { proverEnabled: true } });
  });

  afterAll(() => t?.context.teardown());

  it('records real proofs of private and public transfers and the world state they start from', async () => {
    const { wallet, aztecNode, aztecNodeAdmin, logger, accounts } = t;
    const admin = accounts[0];
    const { l1Client, l1ContractAddresses } = t.context.deployL1ContractsValues;
    const l1Sender = EthAddress.fromString(l1Client.account.address);

    const { contract: testContract } = await TestContract.deploy(wallet).send({ from: admin });
    // An L1-to-L2 message to the Test contract, consumable with its secret by
    // consume_message_from_arbitrary_sender_*.
    const sendMessage = async () => {
      const secret = Fr.random();
      const publicContentHash = Fr.random();
      const privateContentHash = await computePrivateContentHash([secret]);
      const sent = await sendL1ToL2Message(
        { recipient: testContract.address, publicContentHash, privateContentHash },
        { l1Client, l1ContractAddresses },
      );
      return { ...sent, secret, publicContentHash };
    };
    // Waits until the node's archiver holds the messages, so that the next block consumes them.
    const waitIndexed = (sent: SentL1ToL2Message[]) =>
      retryUntil(
        async () => {
          const indices = await Promise.all(sent.map(m => aztecNode.getL1ToL2MessageIndex(m.msgHash)));
          return indices.every(i => i !== undefined);
        },
        'L1-to-L2 messages indexed',
        120,
        0.2,
      );
    const setupMessage = await sendMessage();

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

    await waitIndexed([setupMessage]);
    const consumedAt = async () => {
      const block = (await aztecNode.getBlock(await aztecNode.getBlockNumber()))!;
      return block.header.state.l1ToL2MessageTree.nextAvailableLeafIndex;
    };
    while (BigInt(await consumedAt()) <= setupMessage.globalLeafIndex.toBigInt()) {
      await mine();
    }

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
    // The index in the schedule of the block that calls the Child instance.
    let childCalledAt: number | undefined;
    // The transactions that send L2-to-L1 messages, with how many each sends.
    const sendsMessages = new Map<string, number>();
    const l2ToL1 = (n: number) =>
      n === 1
        ? testContract.methods.create_l2_to_l1_message_arbitrary_recipient_private(Fr.random(), l1Sender)
        : new BatchCall(
            wallet,
            Array.from({ length: n }, () =>
              testContract.methods.create_l2_to_l1_message_arbitrary_recipient_private(Fr.random(), l1Sender),
            ),
          );
    const epochMessages: Awaited<ReturnType<typeof sendMessage>>[] = [];
    let consumer: { hash: string; message: (typeof epochMessages)[number] } | undefined;
    for (const [index, count] of SCHEDULE.entries()) {
      if (index === 0 || index === 2) {
        const sent = [];
        for (let i = 0; i < (index === 0 ? 2 : 1); i++) {
          sent.push(await sendMessage());
        }
        await waitIndexed(sent);
        epochMessages.push(...sent);
      }
      let landed: { block: BlockNumber; checkpoint: typeof current.checkpoint };
      if (count === 0) {
        landed = await mine();
      } else {
        const proven: { tx: ProvenTx; kind: Kind }[] = [];
        const prove = async (
          what: string,
          interaction: Parameters<typeof proveInteraction>[1],
          messages = 0,
        ): Promise<ProvenTx> => {
          const timer = new Timer();
          const tx = await proveInteraction(wallet, interaction, { from: admin });
          logger.info(`Proved ${what} in ${timer.ms()} ms`);
          proven.push({ tx, kind: kindOf(tx) });
          if (messages > 0) {
            sendsMessages.set(tx.getTxHash().toString(), messages);
          }
          return tx;
        };
        if (!child) {
          const deployment = ChildContract.deploy(wallet, { deployer: admin });
          await prove('the Child deployment, its class publication included', deployment);
          child = await deployment.register();
          await prove('three L2-to-L1 messages', l2ToL1(3), 3);
        } else if (childCalledAt === undefined) {
          await prove('a Child call', child.methods.pub_inc_value(1));
          childCalledAt = index;
          const message = epochMessages[0];
          const consume = testContract.methods.consume_message_from_arbitrary_sender_public(
            message.publicContentHash,
            message.secret,
            l1Sender,
            message.globalLeafIndex,
          );
          const consumption = await prove('an L1-to-L2 message consumption', consume);
          consumer = { hash: consumption.getTxHash().toString(), message };
          await prove(
            'an L2-to-L1 message from public',
            testContract.methods.create_l2_to_l1_message_arbitrary_recipient_public(Fr.random(), l1Sender),
            1,
          );
          await prove('an L2-to-L1 message from private', l2ToL1(1), 1);
        } else if (index === SCHEDULE.length - 1 && index >= childCalledAt + 2) {
          await prove('a late L2-to-L1 message', l2ToL1(1), 1);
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
            const consumed =
              consumer?.hash === hash
                ? {
                    msgHash: hex(consumer.message.msgHash),
                    index: consumer.message.globalLeafIndex.toBigInt().toString(),
                  }
                : undefined;
            return {
              hash,
              kind,
              l2ToL1Msgs: e.l2ToL1Msgs.map(hex),
              ...(classLogFields ? { contractClassLogFields: classLogFields } : {}),
              ...(consumed ? { consumesL1ToL2Message: consumed } : {}),
            };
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
    for (const effect of blocks.flatMap(b => b.body.txEffects)) {
      expect(effect.revertCode.isOK()).toBe(true);
    }
    checkMessages(fixture.checkpoints as RecordedCheckpoint[], {
      startCount: BigInt(startState.l1ToL2MessageTree.nextAvailableLeafIndex),
      sendsMessages,
      consumer: consumer?.hash,
      lateMessage: SCHEDULE.length - 1 >= (childCalledAt ?? Infinity) + 2 && SCHEDULE[SCHEDULE.length - 1] > 0,
    });
    expect(previousCheckpoint.header.inboxRollingHash.isZero()).toBe(false);
    await writeFile(join(out!, 'fixture.json'), JSON.stringify(fixture, null, 2));
    logger.info(`Wrote the epoch fixture to ${out}`, { blocks: blockNumbers, checkpoints: checkpointNumbers });
  });
});
