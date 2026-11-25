import { Barretenberg } from '@aztec-foundation/bb.js';
import { NO_FROM } from '@aztec-labs/aztec.js/account';
import { AztecAddress } from '@aztec-labs/aztec.js/addresses';
import { getContractInstanceFromInstantiationParams } from '@aztec-labs/aztec.js/contracts';
import { SponsoredFeePaymentMethod } from '@aztec-labs/aztec.js/fee';
import { Fq, Fr, GrumpkinScalar } from '@aztec-labs/aztec.js/fields';
import { createAztecNodeClient } from '@aztec-labs/aztec.js/node';
import { ContractInitializationStatus } from '@aztec-labs/aztec.js/wallet';
import { SPONSORED_FPC_SALT } from '@aztec-labs/constants';
import { SponsoredFPCContract } from '@aztec-labs/noir-contracts.js/SponsoredFPC';
import { TokenContract } from '@aztec-labs/noir-contracts.js/Token';
import { EmbeddedWallet } from '@aztec-labs/wallets/embedded';

import { describeError } from './errors.js';
import { loadSaved, saveSaved } from './storage.js';

const TOKEN_NAME = 'Turbo';
const TOKEN_SYMBOL = 'TRB';
const TOKEN_DECIMALS = 18;
const ONE_TOKEN = 10n ** BigInt(TOKEN_DECIMALS);
const TX_WAIT = { timeout: 240, interval: 1 };

/**
 * The embedded wallet, reporting the phases of every tx. Its `sendTx` simulates, proves in the PXE, sends the proven
 * tx to the node and waits for it, so the hooks below time exactly the proving.
 */
class TimedEmbeddedWallet extends EmbeddedWallet {
  /** The tx being sent, or null. */
  run = null;
  emit = () => {};

  constructor(pxe, aztecNode, ...rest) {
    super(pxe, aztecNode, ...rest);
    const proveTx = pxe.proveTx.bind(pxe);
    pxe.proveTx = async (...args) => {
      const run = this.run;
      if (!run) {
        return proveTx(...args);
      }
      this.emit('prove', 'Proving in the browser');
      const startedAt = performance.now();
      try {
        return await proveTx(...args);
      } finally {
        run.provingMs = performance.now() - startedAt;
      }
    };
    this.aztecNode = new Proxy(aztecNode, {
      get: (target, prop) => {
        const value = Reflect.get(target, prop, target);
        if (prop !== 'sendTx' || typeof value !== 'function') {
          return value;
        }
        return async (...args) => {
          this.emit('send', 'Sending the proven tx');
          const result = await value.apply(target, args);
          this.emit('mine', 'Waiting for a block', hex(await args[0].getTxHash()));
          return result;
        };
      },
    });
  }

  async sendTx(executionPayload, opts) {
    this.emit('simulate', 'Simulating');
    return super.sendTx(executionPayload, opts);
  }
}

const hex = value => value.toString();

/**
 * Downloads bb.js's wasm and the CRS and starts the bb.js singleton that the PXE's prover later reuses. Needs no node.
 */
export async function preloadProver() {
  await Barretenberg.initSingleton();
}

export async function createCore({ nodeUrl, emit }) {
  const node = createAztecNodeClient(nodeUrl);
  const nodeInfo = await node.getNodeInfo();
  const networkId = hex(nodeInfo.l1ContractAddresses.rollupAddress);

  emit('init', 'Starting the wallet');
  const wallet = await TimedEmbeddedWallet.create(nodeUrl, { pxeConfig: { proverEnabled: true } });
  wallet.emit = emit;

  emit('init', 'Registering the sponsored FPC');
  const paymentMethod = await registerSponsoredFpc(wallet, node);

  const saved = loadSaved(networkId);
  let account = null;
  let token = null;
  let pruned = null;

  /** An account whose init nullifier is missing, or a token with no published instance, was pruned. A failed check is not proof. */
  const accountGone = async () => {
    try {
      const { initializationStatus } = await wallet.getContractMetadata(account);
      return initializationStatus === ContractInitializationStatus.UNINITIALIZED;
    } catch {
      return false;
    }
  };
  const tokenGone = async () => {
    try {
      return !(await node.getContract(token));
    } catch {
      return false;
    }
  };

  /** Forgets the pruned account (and with it the token deployed after it) or the pruned token, in memory and in storage. */
  const forget = kind => {
    pruned = kind;
    if (kind === 'account') {
      account = null;
      token = null;
      saveSaved(networkId, {});
    } else {
      token = null;
      saveSaved(networkId, { account: loadSaved(networkId).account });
    }
  };

  if (saved.account) {
    emit('init', 'Restoring the account');
    try {
      const { secret, salt, signingKey } = saved.account;
      const manager = await wallet.createAndStoreAccount(
        'turbo',
        'schnorr',
        Fr.fromString(secret),
        Fr.fromString(salt),
        Fq.fromString(signingKey).toBuffer(),
      );
      account = manager.address;
    } catch (err) {
      saveSaved(networkId, {});
      saved.token = undefined;
      emit('init', `Dropped the stored account: ${err.message}`);
    }
  }
  if (account && (await accountGone())) {
    forget('account');
    emit('init', 'The stored account is no longer deployed; the network was pruned');
  }
  if (account && saved.token) {
    emit('init', 'Restoring the token');
    try {
      token = await registerToken(wallet, node, AztecAddress.fromStringUnsafe(saved.token));
      if (!token) {
        forget('token');
        emit('init', 'The stored token is no longer published; the network was pruned');
      }
    } catch (err) {
      emit('init', `Dropped the stored token: ${err.message}`);
    }
  }
  if (account) {
    saveSaved(networkId, { account: saved.account, token: token ? hex(token) : undefined });
  }

  let queue = Promise.resolve();
  const serial = fn => {
    const result = queue.then(fn, fn);
    queue = result.catch(() => {});
    return result;
  };

  /** Sends one tx through `send` and resolves to its hash and timings. */
  const transact = (context, send) =>
    serial(async () => {
      const startedAt = performance.now();
      const run = { provingMs: 0 };
      wallet.run = run;
      try {
        const result = await send();
        const receipt = result.receipt;
        if (receipt && !receipt.hasExecutionSucceeded()) {
          throw new Error(receipt.error ?? 'the transaction reverted');
        }
        return {
          txHash: hex(receipt.txHash),
          provingMs: Math.round(run.provingMs),
          totalMs: Math.round(performance.now() - startedAt),
          result,
        };
      } catch (err) {
        throw describeError(err, context);
      } finally {
        wallet.run = null;
      }
    });

  const publicResult = ({ txHash, provingMs, totalMs }) => ({ txHash, provingMs, totalMs });

  return {
    networkId,

    state: () => ({ account: account ? hex(account) : null, token: token ? hex(token) : null, pruned }),

    /**
     * Checks that the saved account and token are still on the node and forgets what a prune removed. Resolves to the
     * state, whose `pruned` is `'account'`, `'token'` or null for what this call dropped.
     */
    async verify() {
      pruned = null;
      if (account && (await accountGone())) {
        forget('account');
      } else if (token && (await tokenGone())) {
        forget('token');
      }
      return this.state();
    },

    async createAccount() {
      if (account) {
        throw new Error('This wallet already has an account.');
      }
      const secret = Fr.random();
      const salt = Fr.random();
      const signingKey = GrumpkinScalar.random();
      const manager = await wallet
        .createAndStoreAccount('turbo', 'schnorr', secret, salt, signingKey.toBuffer())
        .catch(err => {
          throw describeError(err, 'Could not create the account');
        });
      const deployMethod = await manager.getDeployMethod();
      const sent = await transact('Could not deploy the account', () =>
        deployMethod.send({
          from: NO_FROM,
          fee: { paymentMethod },
          skipClassPublication: true,
          skipInstancePublication: true,
          wait: TX_WAIT,
        }),
      );
      account = manager.address;
      saveSaved(networkId, {
        account: { secret: hex(secret), salt: hex(salt), signingKey: hex(signingKey), address: hex(account) },
      });
      return publicResult(sent);
    },

    async deployToken() {
      if (!account) {
        throw new Error('Create the account first.');
      }
      if (token) {
        throw new Error('The token is already deployed.');
      }
      const sent = await transact('Could not deploy the token', () =>
        TokenContract.deploy(wallet, account, TOKEN_NAME, TOKEN_SYMBOL, TOKEN_DECIMALS).send({
          from: account,
          fee: { paymentMethod },
          wait: TX_WAIT,
        }),
      );
      token = sent.result.contract.address;
      saveSaved(networkId, { ...loadSaved(networkId), token: hex(token) });
      return publicResult(sent);
    },

    async mintPublic(amount) {
      if (!account || !token) {
        throw new Error('Create the account and deploy the token first.');
      }
      const whole = BigInt(amount);
      if (whole <= 0n) {
        throw new Error('The amount must be at least 1.');
      }
      const contract = TokenContract.at(token, wallet);
      return publicResult(
        await transact('Could not mint', () =>
          contract.methods.mint_to_public(account, whole * ONE_TOKEN).send({
            from: account,
            fee: { paymentMethod },
            wait: TX_WAIT,
          }),
        ),
      );
    },

    async balance() {
      if (!account || !token) {
        return null;
      }
      try {
        const { result } = await TokenContract.at(token, wallet).methods.balance_of_public(account).simulate({ from: account });
        return BigInt(result.toString()) / ONE_TOKEN;
      } catch (err) {
        throw describeError(err, 'Could not read the balance');
      }
    },

    async blockNumber() {
      try {
        return Number(await node.getBlockNumber());
      } catch (err) {
        throw describeError(err, `Could not read the block number from ${nodeUrl}`);
      }
    },
  };
}

async function registerSponsoredFpc(wallet, node) {
  const artifact = SponsoredFPCContract.artifact;
  const instance = await getContractInstanceFromInstantiationParams(artifact, { salt: new Fr(SPONSORED_FPC_SALT) });
  await wallet.registerContract(instance, artifact);
  return new SponsoredFeePaymentMethod(instance.address);
}

async function registerToken(wallet, node, address) {
  const instance = await node.getContract(address);
  if (!instance) {
    return null;
  }
  await wallet.registerContract(instance, TokenContract.artifact);
  return address;
}
