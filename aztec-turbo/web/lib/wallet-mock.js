// A mock wallet with the real wallet's interface (see aztec-turbo/web/wallet). It waits plausible times, returns
// random hashes and puts its transactions into the mock network's mempool.
import { MOCK_ROLLUP } from './mock-network.js';
import { getLocalStorage } from './mytxs.js';

const INCLUSION_TIMEOUT_MS = 120000;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function randomHex(bytes) {
  const buf = new Uint8Array(bytes);
  globalThis.crypto.getRandomValues(buf);
  return '0x' + Array.from(buf, (b) => b.toString(16).padStart(2, '0')).join('');
}

/**
 * Creates the mock wallet. Resolves after the simulated download and initialization (about 3 s).
 * @param {{nodeUrl?: string, onProgress?: (p: {step: string, detail?: string}) => void,
 *   network?: ReturnType<import('./mock-network.js').createMockNetwork>, timeScale?: number}} [options]
 *   `network` is the mock network the transactions go to. `timeScale` divides the simulated delays (tests).
 * @returns {Promise<{networkId: string, connected: boolean, connect(): Promise<void>,
 *   state(): {account: string|null, token: string|null, pruned: 'account'|'token'|null},
 *   verify(): Promise<{account: string|null, token: string|null, pruned: 'account'|'token'|null}>,
 *   createAccount(): Promise<{txHash: string, provingMs: number, totalMs: number}>,
 *   deployToken(): Promise<{txHash: string, provingMs: number, totalMs: number}>,
 *   mintPublic(amount: bigint): Promise<{txHash: string, provingMs: number, totalMs: number}>,
 *   balance(): Promise<bigint|null>, blockNumber(): Promise<number>}>}
 */
export async function createTurboWallet({ nodeUrl, onProgress = () => {}, network = null, timeScale = 1 } = {}) {
  const networkId = MOCK_ROLLUP;
  const key = `turbo-wallet:${networkId}`;
  const wait = (ms) => sleep(ms / timeScale);
  const progress = (step, detail, txHash) => {
    try {
      onProgress(txHash ? { step, detail, txHash } : { step, detail });
    } catch {}
  };

  progress('download', 'Loading the wallet');
  await wait(1000);
  progress('init', 'Starting the prover');
  await wait(2000);

  let saved = { account: null, token: null, balance: '0' };
  try {
    const raw = getLocalStorage()?.getItem(key);
    if (raw) saved = { ...saved, ...JSON.parse(raw) };
  } catch {}
  const persist = () => {
    try {
      getLocalStorage()?.setItem(key, JSON.stringify(saved));
    } catch {}
  };

  const startedAt = Date.now();
  const fallbackBlock = () => Math.floor((Date.now() - startedAt) / 12000);

  function waitForInclusion(hash) {
    if (!network) return wait(6000);
    return new Promise((resolve, reject) => {
      let off = null;
      let done = false;
      const timer = setTimeout(() => {
        finish(new Error('The network has not included the transaction yet. Try again in a moment.'));
      }, INCLUSION_TIMEOUT_MS / timeScale);
      function finish(err) {
        if (done) return;
        done = true;
        clearTimeout(timer);
        off?.();
        err ? reject(err) : resolve();
      }
      const seen = ({ event, data }) => {
        if (event === 'snapshot' && data.state.tx[hash]?.block != null) finish();
        else if (event === 'patch') {
          for (const op of data.ops) if (op.kind === 'tx' && op.key === hash && op.value?.block != null) finish();
        }
      };
      off = network.subscribe(seen);
      if (done) off();
    });
  }

  async function sendTx(label, mutate) {
    const t0 = Date.now();
    progress('simulate', `Simulating ${label}`);
    await wait(1000);
    progress('prove', `Proving ${label} in your browser`);
    const p0 = Date.now();
    await wait(4000);
    const provingMs = (Date.now() - p0) * timeScale;
    progress('send', 'Sending the transaction');
    const txHash = randomHex(32);
    await wait(500);
    network?.submitTx(txHash);
    progress('mine', 'Waiting for the next block', txHash);
    await waitForInclusion(txHash);
    mutate();
    persist();
    return { txHash, provingMs: Math.round(provingMs), totalMs: Math.round((Date.now() - t0) * timeScale) };
  }

  return {
    networkId,
    connected: true,
    connect: async () => {},
    state: () => ({ account: saved.account, token: saved.token, pruned: null }),
    verify: async () => ({ account: saved.account, token: saved.token, pruned: null }),
    async createAccount() {
      if (saved.account) throw new Error('This browser already has an account on this network.');
      const account = randomHex(32);
      return sendTx('the account deployment', () => {
        saved.account = account;
      });
    },
    async deployToken() {
      if (!saved.account) throw new Error('Create an account first.');
      if (saved.token) throw new Error('The TRB token is already deployed.');
      const token = randomHex(32);
      return sendTx('the token deployment', () => {
        saved.token = token;
      });
    },
    async mintPublic(amount) {
      if (typeof amount !== 'bigint' || amount <= 0n) throw new Error('Enter a whole number of tokens above zero.');
      if (!saved.token) throw new Error('Deploy the token first.');
      return sendTx('the mint', () => {
        saved.balance = (BigInt(saved.balance) + amount).toString();
      });
    },
    async balance() {
      return saved.token ? BigInt(saved.balance) : null;
    },
    async blockNumber() {
      return network ? network.getState().tips.proposed.block : fallbackBlock();
    },
  };
}
