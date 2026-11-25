// What the provider reads from pod A's data dir besides the logs: the profile, the verifier and the deploy output.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));

/** Where the pod profiles live in this repository. */
export const DEFAULT_PROFILES_DIR = join(HERE, '../../aztec-rs/scripts/pod/profiles');

const readText = (path) => {
  try {
    return readFileSync(path, 'utf8');
  } catch {
    return null;
  }
};

/**
 * Parses a profile file's `export NAME=${NAME:-value}` lines.
 * @param {string} text
 * @returns {Record<string, string>}
 */
export function parseProfileEnv(text) {
  const out = {};
  for (const m of text.matchAll(/^\s*export\s+([A-Z0-9_]+)=\$\{\1:-([^}]*)\}/gm)) out[m[1]] = m[2].trim();
  return out;
}

/**
 * Reads the pod's timing and L1 facts.
 * @param {string} dataDir The pod's `DATA_DIR`.
 * @param {string} [profilesDir]
 * @returns {{profile: string, slotSec: number|null, epochSlots: number|null, l1SlotSec: number|null,
 *   proofSubmissionEpochs: number|null, verifier: 'zisk'|'mock', rollup: string|null}}
 *   Values are null where neither the profile nor the environment gives them. The environment overrides the
 *   profile, as it does in `pod_lib.sh`.
 */
export function readPodConfig(dataDir, profilesDir = DEFAULT_PROFILES_DIR) {
  const profile = (readText(join(dataDir, 'profile')) ?? '').trim() || 'unknown';
  const env = parseProfileEnv(readText(join(profilesDir, `${profile}.env`)) ?? '');
  const pick = (name) => {
    const v = process.env[name] ?? env[name];
    return v !== undefined && v !== '' && Number.isFinite(Number(v)) ? Number(v) : null;
  };
  const verifierText = (readText(join(dataDir, 'verifier')) ?? 'mock').trim();
  let rollup = null;
  try {
    rollup = JSON.parse(readText(join(dataDir, 'l1-contracts.json')) ?? '{}').rollupAddress?.toLowerCase() ?? null;
  } catch {
    rollup = null;
  }
  return {
    profile,
    slotSec: pick('AZTEC_SLOT_DURATION'),
    epochSlots: pick('AZTEC_EPOCH_DURATION'),
    l1SlotSec: pick('ETHEREUM_SLOT_DURATION'),
    proofSubmissionEpochs: pick('AZTEC_PROOF_SUBMISSION_EPOCHS'),
    verifier: verifierText.startsWith('real') ? 'zisk' : 'mock',
    rollup,
  };
}
