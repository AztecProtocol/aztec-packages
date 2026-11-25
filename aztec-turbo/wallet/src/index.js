import { describeError, ensureNodeReachable } from './errors.js';

/**
 * Creates the Turbo wallet: a Schnorr account, a `Token` deployment and public mints, every tx paid by the sponsored
 * FPC and proven in this browser. The heavy code (PXE, bb.js, contract artifacts) loads from a separate chunk only
 * after the node answered, so an unreachable node fails fast and cheaply.
 *
 * @param {{ nodeUrl: string, onProgress?: (e: { step: string, detail?: string }) => void }} options
 */
export async function createTurboWallet({ nodeUrl, onProgress } = {}) {
  const emit = (step, detail) => {
    try {
      onProgress?.({ step, detail });
    } catch {
      // a broken listener must not break the wallet
    }
  };
  if (!nodeUrl) {
    throw new Error('No node URL given.');
  }
  await ensureNodeReachable(nodeUrl);
  emit('download', 'Loading the wallet code');
  try {
    const { createCore } = await import('./core.js');
    return await createCore({ nodeUrl, emit });
  } catch (err) {
    throw describeError(err, `Could not start the wallet against ${nodeUrl}`);
  }
}
