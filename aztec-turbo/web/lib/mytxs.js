// The viewer's own transactions, kept in localStorage (in memory when storage is unavailable).

const STORAGE_KEY = 'turbo-mytxs';
const MAX_PER_NETWORK = 200;

/**
 * The page's localStorage, or null when unavailable. Outside a browser only an explicitly assigned
 * `globalThis.localStorage` counts, because Node's own accessor warns on every read.
 * @returns {Storage|null}
 */
export function getLocalStorage() {
  try {
    if (typeof window === 'undefined' && !('value' in (Object.getOwnPropertyDescriptor(globalThis, 'localStorage') ?? {}))) return null;
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/**
 * Creates a store of the viewer's transactions.
 * @param {{storage?: {getItem: Function, setItem: Function}|null}} [options] Defaults to localStorage.
 * @returns {{add: (networkId: string, hash: string, label: string) => void,
 *   list: (networkId: string) => {hash: string, label: string, addedAt: number}[],
 *   has: (hash: string) => boolean, subscribe: (cb: () => void) => () => void}}
 */
export function createMyTxs({ storage = getLocalStorage() } = {}) {
  let data = {};
  try {
    const raw = storage?.getItem(STORAGE_KEY);
    if (raw) data = JSON.parse(raw) ?? {};
  } catch {
    data = {};
  }
  const listeners = new Set();
  const norm = (h) => String(h).toLowerCase();

  return {
    /** Records a transaction under a network id and notifies subscribers. Newest entries come first in `list`. */
    add(networkId, hash, label) {
      const h = norm(hash);
      const entries = (data[networkId] ?? []).filter((e) => e.hash !== h);
      entries.unshift({ hash: h, label: String(label ?? ''), addedAt: Date.now() });
      data = { ...data, [networkId]: entries.slice(0, MAX_PER_NETWORK) };
      try {
        storage?.setItem(STORAGE_KEY, JSON.stringify(data));
      } catch {}
      for (const cb of [...listeners]) {
        try {
          cb();
        } catch (err) {
          console.error('myTxs listener failed', err);
        }
      }
    },
    /** The transactions recorded for a network id, newest first. */
    list: (networkId) => [...(data[networkId] ?? [])],
    /** Whether the hash was recorded under any network id. */
    has(hash) {
      const h = norm(hash);
      return Object.values(data).some((entries) => entries.some((e) => e.hash === h));
    },
    /** Calls `cb()` after every `add`. Returns an unsubscribe function. */
    subscribe(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
  };
}

/** The page-wide store backed by localStorage. */
export const myTxs = createMyTxs();
