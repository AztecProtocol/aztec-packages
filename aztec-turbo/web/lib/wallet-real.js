/**
 * Creates the real wallet. The bundle (web/wallet/turbo-wallet.js) is only imported here, on first use,
 * so the page loads without it.
 * @param {object} opts `{ nodeUrl, onProgress }`, forwarded to the bundle's `createTurboWallet`.
 * @returns {Promise<object>} the wallet.
 */
export async function createTurboWallet(opts) {
  let bundle;
  try {
    bundle = await import('../wallet/turbo-wallet.js');
  } catch (cause) {
    throw new Error(
      'The wallet bundle is not built. Build it into web/wallet/ (see "Wallet bundle" in aztec-turbo/README.md), ' +
        'or open the page with ?source=mock to use the mock wallet.',
      { cause },
    );
  }
  return bundle.createTurboWallet(opts);
}
