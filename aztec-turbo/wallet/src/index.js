import { describeError, ensureNodeReachable } from './errors.js';

/**
 * Creates the Turbo wallet: a Schnorr account, a `Token` deployment and public mints, every tx paid by the sponsored
 * FPC and proven in this browser. Creating it downloads the wallet code (PXE, bb.js, contract artifacts) and starts the
 * prover (bb.js wasm and CRS); none of it needs the node. The node is contacted by `connect()`, which every tx call runs
 * first, so an unreachable or missing node fails there, before the PXE starts.
 *
 * @param {{ nodeUrl?: string | null, onProgress?: (e: { step: string, detail?: string, txHash?: string }) => void }} options
 * `onProgress` gets `txHash` with the `mine` step, as soon as the tx is sent.
 */
export async function createTurboWallet({ nodeUrl, onProgress } = {}) {
  const emit = (step, detail, txHash) => {
    try {
      onProgress?.(txHash ? { step, detail, txHash } : { step, detail });
    } catch {
      // a broken listener must not break the wallet
    }
  };
  emit('download', 'Loading the wallet code');
  let createCore;
  try {
    let preloadProver;
    ({ createCore, preloadProver } = await import('./core.js'));
    emit('download', 'Downloading the prover');
    await preloadProver();
  } catch (err) {
    throw describeError(err, 'Could not download the wallet');
  }

  let core = null;
  let connecting = null;

  /** Checks the node, starts the PXE and restores the saved account. Idempotent; a failed attempt can be retried. */
  const connect = () => {
    connecting ??= (async () => {
      if (!nodeUrl) {
        throw new Error('No node URL given. Open the page with ?node=<node URL>.');
      }
      emit('init', 'Connecting to the node');
      await ensureNodeReachable(nodeUrl);
      try {
        core = await createCore({ nodeUrl, emit });
      } catch (err) {
        throw describeError(err, `Could not start the wallet against ${nodeUrl}`);
      }
    })().catch(err => {
      connecting = null;
      throw err;
    });
    return connecting;
  };

  const connected = name => async (...args) => {
    await connect();
    return core[name](...args);
  };

  return {
    get connected() {
      return core != null;
    },
    get networkId() {
      return core?.networkId ?? null;
    },
    connect,
    state: () => core?.state() ?? { account: null, token: null, pruned: null },
    verify: () => (core ? core.verify() : Promise.resolve({ account: null, token: null, pruned: null })),
    createAccount: connected('createAccount'),
    deployToken: connected('deployToken'),
    mintPublic: connected('mintPublic'),
    blockNumber: connected('blockNumber'),
    balance: () => (core ? core.balance() : Promise.resolve(null)),
  };
}
