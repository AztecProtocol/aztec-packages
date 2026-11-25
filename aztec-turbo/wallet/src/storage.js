const PREFIX = 'aztec-turbo:wallet:';

/** What the wallet persists per network: `{ account?: { secret, salt, signingKey, address }, token?: string }`. */
export function loadSaved(networkId) {
  try {
    const raw = localStorage.getItem(PREFIX + networkId);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

export function saveSaved(networkId, saved) {
  try {
    localStorage.setItem(PREFIX + networkId, JSON.stringify(saved));
  } catch {
    // storage may be blocked; the wallet then starts fresh on the next visit
  }
}
