// Records an epoch fixture for aztec-rs: an epoch of real Chonk proofs of token transfers, built into
// the chonk-epoch program's input by the epoch builder service (input-builders/aztec-epoch-service) from the
// network that produced it. scripts/gen_epoch_fixture.sh copies this file, the driver
// (epoch_builder_driver.ts) and the service's generated TypeScript client into end-to-end/src/automine/
// and runs it. The network runs as it does in any end-to-end test (the C++ AVM, real client proofs),
// and the test hands the builder, in record mode, the node's world state database (its socket) and a
// contract database over the node's archiver (a `CdbIpcServer` the test hosts), then runs the driver.
//
// $EPOCH_FIXTURE_SCHEDULE (default "2,2,0") is a comma-separated list of transaction counts, one per
// block. The automine sequencer makes each block its own checkpoint in the next slot, so the epoch
// has one checkpoint of one block per entry. After the setup (token and Test contract deploys, mints, and an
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
// It waits until the epoch's checkpoints are on L1, then writes to $EPOCH_FIXTURE_OUT:
// - run.bin: the request log, the builder library's `Record` file: the epoch's start, then each block
//   and each checkpoint end as the driver sent them (the checkpoint headers are L1's, which the
//   builder checks per checkpoint);
// - seed.bin: the answers the world state database and the contract database gave, which replay
//   the epoch's builder without them;
// - input.bin and input.out: the chonk-epoch program's input, and the 32-byte digest it must commit;
// - vks/<circuit>.vk and vks/<circuit>.json: the hiding kernels' VKs as bb writes them, and their
//   fields, hash, VK tree index and sibling path;
// - manifest.json: the schedule, the transaction count, sizes, hashes and the builder's timings and
//   its wsdb and cdb query counts and times.
import { EthAddress } from '@aztec-labs/aztec.js/addresses';
import { BatchCall } from '@aztec-labs/aztec.js/contracts';
import { NO_WAIT } from '@aztec-labs/aztec.js/contracts';
import { computePrivateContentHash } from '@aztec-labs/aztec.js/crypto';
import { waitForTx } from '@aztec-labs/aztec.js/node';
import { BlockNumber, CheckpointNumber, EpochNumber } from '@aztec-labs/foundation/branded-types';
import { Fr } from '@aztec-labs/foundation/curves/bn254';
import { retryUntil } from '@aztec-labs/foundation/retry';
import { Timer } from '@aztec-labs/foundation/timer';
import { TokenContract } from '@aztec-labs/noir-contracts.js/Token';
import { getVkData } from '@aztec-labs/noir-protocol-circuits-types/server/vks';
import { ChildContract } from '@aztec-labs/noir-test-contracts.js/Child';
import { TestContract } from '@aztec-labs/noir-test-contracts.js/Test';
import { PublicContractsDB } from '@aztec-labs/simulator/server';
import { jest } from '@jest/globals';
import { mkdir, mkdtemp, rm, stat, writeFile } from 'fs/promises';
import { tmpdir } from 'os';
import { join } from 'path';

import { CdbIpcServer } from '../../../simulator/dest/public/cdb_ipc_server.js';
import { type SentL1ToL2Message, sendL1ToL2Message } from '../fixtures/l1_to_l2_messaging.js';
import { mintTokensToPrivate } from '../fixtures/token_utils.js';
import { type ProvenTx, proveInteraction } from '../test-wallet/utils.js';
import { AutomineTestContext } from './automine_test_context.js';
import { EpochBuilderService, buildEpoch } from './epoch_builder_driver.js';

type Kind = 'private' | 'public';

const SCHEDULE = (process.env.EPOCH_FIXTURE_SCHEDULE ?? '2,2,0')
  .split(',')
  .map(n => (/^\d+$/.test(n.trim()) ? Number(n) : NaN));

/** The kinds of the transactions of block `index` with `count` transactions, in order. */
const kindsOf = (index: number, count: number): Kind[] =>
  Array.from({ length: count }, (_, j): Kind => ((index + j) % 2 === 0 ? 'private' : 'public'));

const ACCOUNTS = Math.max(2, ...SCHEDULE.map((count, i) => kindsOf(i, count).filter(k => k === 'private').length));

const hex = (value: { toString(): string }) => value.toString();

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

describe('aztec-rs epoch fixture', () => {
  jest.setTimeout(60 * 60 * 1000);

  const out = process.env.EPOCH_FIXTURE_OUT;
  const builderBinary = process.env.EPOCH_BUILDER_BIN;
  let t: AutomineTestContext;

  beforeAll(async () => {
    if (!out) {
      throw new Error('EPOCH_FIXTURE_OUT is not set');
    }
    if (!builderBinary) {
      throw new Error('EPOCH_BUILDER_BIN is not set');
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

  it('builds the input of an epoch of real private and public transfers from the network that produced it', async () => {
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
        expect(block.body.txEffects.map(e => e.txHash.toString()).sort()).toEqual(hashes.map(h => h.toString()).sort());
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
    const epoch = EpochNumber(firstSlot / epochDuration);
    await retryUntil(
      async () => (await aztecNode.getCheckpointsData({ epoch })).length >= SCHEDULE.length,
      "the epoch's checkpoints on L1",
      120,
      0.5,
    );
    const onL1 = (await aztecNode.getCheckpointsData({ epoch })).sort(
      (a, b) => a.checkpointNumber - b.checkpointNumber,
    );
    expect(onL1.map(slotOf)).toEqual(SCHEDULE.map((_, i) => firstSlot + i));
    expect(onL1.map(c => c.startBlock)).toEqual(blockNumbers);

    for (const { tx, kind } of txs) {
      expect(tx.data.forPublic !== undefined).toBe(kind === 'public');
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
    for (const effect of blocks.flatMap(b => b.body.txEffects)) {
      expect(effect.revertCode.isOK()).toBe(true);
    }
    const node = t.context.aztecNodeService;
    const messageSource = node['l1ToL2MessageSource'];
    const startHeader = (await aztecNode.getBlockData(BlockNumber(blockNumbers[0] - 1)))!.header;
    const startCount = BigInt(startHeader.state.l1ToL2MessageTree.nextAvailableLeafIndex);
    let messageCount = startCount;
    const recorded: RecordedCheckpoint[] = [];
    for (const checkpoint of onL1) {
      const checkpointBlocks: RecordedCheckpoint['blocks'] = [];
      for (const b of blocks.filter(b => b.checkpointNumber === checkpoint.checkpointNumber)) {
        const next = BigInt(b.header.state.l1ToL2MessageTree.nextAvailableLeafIndex);
        checkpointBlocks.push({
          l1ToL2Messages: (await messageSource.getL1ToL2MessagesBetweenLeafCounts(messageCount, next)).map(hex),
          txs: b.body.txEffects.map(e => {
            const hash = e.txHash.toString();
            const { kind } = txs.find(({ tx }) => tx.getTxHash().toString() === hash)!;
            return {
              hash,
              kind,
              l2ToL1Msgs: e.l2ToL1Msgs.map(hex),
              ...(consumer?.hash === hash
                ? {
                    consumesL1ToL2Message: {
                      msgHash: hex(consumer.message.msgHash),
                      index: consumer.message.globalLeafIndex.toBigInt().toString(),
                    },
                  }
                : {}),
            };
          }),
        });
        messageCount = next;
      }
      recorded.push({ blocks: checkpointBlocks });
    }
    checkMessages(recorded, {
      startCount,
      sendsMessages,
      consumer: consumer?.hash,
      lateMessage: SCHEDULE.length - 1 >= (childCalledAt ?? Infinity) + 2 && SCHEDULE[SCHEDULE.length - 1] > 0,
    });
    const previousCheckpoint = (await aztecNode.getCheckpoint(CheckpointNumber(onL1[0].checkpointNumber - 1)))!;
    expect(previousCheckpoint.header.inboxRollingHash.isZero()).toBe(false);

    // The builder reads the start block's state from the node's world state database, over its socket,
    // and contracts deployed before the epoch from a contract database over the node's archiver.
    const wsdbSocket = node['worldStateSynchronizer'].getCommitted().getIpcPath();
    const cdbForkId = 1 << 30;
    const cdb = new CdbIpcServer();
    cdb.registerFork(
      cdbForkId,
      new PublicContractsDB(node['contractDataSource']),
      BigInt(onL1[onL1.length - 1].header.timestamp),
    );
    const scratch = await mkdtemp(join(tmpdir(), 'epoch-builder-'));
    const service = await EpochBuilderService.start(builderBinary!, join(scratch, 'b.sock'), m => logger.info(m));
    const outPath = join(out!, 'input.bin');
    let result: Awaited<ReturnType<typeof buildEpoch>>;
    try {
      result = await buildEpoch(
        service.api,
        { node: aztecNode, messages: messageSource, knownTxs: txs.map(({ tx }) => tx) },
        {
          epochId: 1,
          epoch,
          wsdbSocket,
          cdbSocket: cdb.ipcPath,
          cdbForkId,
          workDir: scratch,
          requestLogPath: join(out!, 'run.bin'),
          recordSeedPath: join(out!, 'seed.bin'),
          outPath,
          preflight: true,
          log: m => logger.info(m),
        },
      );
    } finally {
      await service.stop();
      await cdb.close();
      await rm(scratch, { recursive: true, force: true });
    }
    expect(result.finish.txs).toBe(txs.length);
    expect(result.checkpoints.length).toBe(SCHEDULE.length);
    expect((await stat(outPath)).size).toBe(result.finish.inputBytes);
    await writeFile(join(out!, 'input.out'), result.finish.digest);

    const sum = (key: 'reduceMicros' | 'deriveMicros' | 'transitionMicros' | 'checksMicros' | 'appendMicros') =>
      result.blocks.reduce((total, b) => total + b[key], 0);
    await writeFile(
      join(out!, 'manifest.json'),
      JSON.stringify(
        {
          schedule: SCHEDULE,
          epoch,
          firstSlot,
          firstBlock: result.firstBlock,
          blocks: blockNumbers,
          checkpoints: onL1.map(c => c.checkpointNumber),
          checkpointHeadersMatchedL1: result.checkpoints.length,
          txs: txs.length,
          publicTxs: txs.filter(({ kind }) => kind === 'public').length,
          input: {
            bytes: result.finish.inputBytes,
            sha256: Buffer.from(result.finish.sha256).toString('hex'),
            digest: Buffer.from(result.finish.digest).toString('hex'),
          },
          builder: {
            wallMillis: result.millis,
            blockMicros: {
              reduce: sum('reduceMicros'),
              derive: sum('deriveMicros'),
              transition: sum('transitionMicros'),
              checks: sum('checksMicros'),
              append: sum('appendMicros'),
            },
            finishPhases: result.finish.phases,
            wsdb: { calls: result.status.wsdbCalls, micros: result.status.wsdbMicros },
            cdb: { calls: result.status.cdbCalls, micros: result.status.cdbMicros },
          },
        },
        null,
        2,
      ),
    );
    logger.info(`Wrote the epoch fixture to ${out}`, { blocks: blockNumbers, checkpoints: result.checkpoints.length });
  });
});
