// Records an epoch fixture for avm-simulator-rs: real Chonk proofs of a few token transfers, the
// hiding kernels' VKs with their VK tree paths, and the blocks and checkpoints that hold the
// transfers. scripts/gen_epoch_fixture.sh copies this file into end-to-end/src/automine/ and runs it
// with DUMP_AVM_INPUTS_TO_DIR set, so that the node also dumps the AVM inputs of the public ones.
//
// It writes to $EPOCH_FIXTURE_OUT:
// - fixture.json: the epoch's constants, the hinted root rollup outputs, and the checkpoints with
//   their blocks and the hashes of their txs, in order;
// - txs/<tx hash>/kernel_public_inputs and chonk_proof: the kernel's public inputs, and the Chonk
//   proof as bb writes it (the public inputs, then the proof), 32 big-endian bytes per field;
// - vks/<circuit>.vk: the hiding kernel's VK as bb writes it, and vks/<circuit>.json its fields,
//   hash, VK tree index and sibling path.
import { Fr } from '@aztec-labs/foundation/curves/bn254';
import { TokenContract } from '@aztec-labs/noir-contracts.js/Token';
import { getVKTreeRoot } from '@aztec-labs/noir-protocol-circuits-types/vk-tree';
import { getVkData } from '@aztec-labs/noir-protocol-circuits-types/server/vks';
import { BlockNumber, CheckpointNumber } from '@aztec-labs/foundation/branded-types';
import { NO_WAIT } from '@aztec-labs/aztec.js/contracts';
import { waitForTx } from '@aztec-labs/aztec.js/node';
import { jest } from '@jest/globals';
import { mkdir, writeFile } from 'fs/promises';
import { join } from 'path';

import { mintTokensToPrivate } from '../fixtures/token_utils.js';
import { type ProvenTx, proveInteraction } from '../test-wallet/utils.js';
import { AutomineTestContext } from './automine_test_context.js';

const ROUNDS = 2;

const hex = (value: { toString(): string }) => value.toString();
const fieldBytes = (fields: Fr[]) => Buffer.concat(fields.map(f => f.toBuffer()));

describe('avm-sim epoch fixture', () => {
  jest.setTimeout(30 * 60 * 1000);

  const out = process.env.EPOCH_FIXTURE_OUT;
  let t: AutomineTestContext;

  beforeAll(async () => {
    if (!out) {
      throw new Error('EPOCH_FIXTURE_OUT is not set');
    }
    t = await AutomineTestContext.setup({ numberOfAccounts: 2, pxeOpts: { proverEnabled: true } });
  });

  afterAll(() => t?.context.teardown());

  it('records real proofs of private and public transfers over two blocks', async () => {
    const { wallet, aztecNode, aztecNodeAdmin, logger } = t;
    const [admin, other] = t.accounts;

    const { contract: token } = await TokenContract.deploy(wallet, admin, 'USDC', 'USD', 18n).send({ from: admin });
    await token.methods.mint_to_public(admin, 10_000n).send({ from: admin });
    await mintTokensToPrivate(token, admin, admin, 10_000n);

    // One private-only and one public transfer per block.
    await aztecNodeAdmin.setConfig({ minTxsPerBlock: 2 });
    const txs: { tx: ProvenTx; kind: 'private' | 'public' }[] = [];
    const blockNumbers: BlockNumber[] = [];
    for (let round = 0; round < ROUNDS; round++) {
      const proven = [
        {
          tx: await proveInteraction(wallet, token.methods.transfer(other, 10n + BigInt(round)), { from: admin }),
          kind: 'private' as const,
        },
        {
          tx: await proveInteraction(wallet, token.methods.transfer_in_public(admin, other, 20n + BigInt(round), 0), {
            from: admin,
          }),
          kind: 'public' as const,
        },
      ];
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
      checkpoints: await Promise.all(
        checkpoints.map(async checkpoint => ({
          number: checkpoint.number,
          headerHash: hex(await checkpoint.header.hash()),
          coinbase: hex(checkpoint.header.coinbase.toField()),
          fees: hex(checkpoint.header.accumulatedFees),
          blocks: await Promise.all(
            blocks
              .filter(b => b.checkpointNumber === checkpoint.number)
              .map(async b => ({
                number: b.number,
                headerHash: hex(await b.header.hash()),
                globalVariables: b.header.globalVariables.toFields().map(hex),
                txs: b.body.txEffects.map(e => {
                  const hash = e.txHash.toString();
                  return { hash, kind: txs.find(({ tx }) => tx.getTxHash().toString() === hash)!.kind };
                }),
              })),
          ),
        })),
      ),
    };
    await writeFile(join(out!, 'fixture.json'), JSON.stringify(fixture, null, 2));
    logger.info(`Wrote the epoch fixture to ${out}`, { blocks: blockNumbers, checkpoints: checkpointNumbers });
  });
});
