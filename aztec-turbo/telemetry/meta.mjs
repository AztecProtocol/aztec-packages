// Collects what `config` needs from the event stream (genesis, chain id, rollup) and builds the config message.

/**
 * @param {object} pod The result of `readPodConfig`.
 * @param {{proofMode: 'real'|'fake', hardware: string}} prover
 * @param {(ms: number) => number} [mapTime] Maps recorded Unix ms to served Unix ms (replay).
 * @param {number} [timeScale] Replay speed; slot lengths in the config shrink by this factor.
 */
export function createMeta(pod, prover, mapTime = (x) => x, timeScale = 1) {
  let genesisSec = null;
  let rollup = pod.rollup;
  let chainId = null;
  let firstPrep = null;
  let inferredSlotSec = null;

  const slotSec = () => inferredSlotSec ?? pod.slotSec ?? 12;

  return {
    /** Feeds one event. */
    observe(ev) {
      if (ev.type === 'chain') {
        rollup = ev.rollup ?? rollup;
        chainId = ev.chainId ?? chainId;
      } else if (ev.type === 'prepare' && ev.slot !== null && ev.slotTs !== null) {
        if (firstPrep === null) firstPrep = ev;
        else if (inferredSlotSec === null && ev.slot > firstPrep.slot && ev.slotTs > firstPrep.slotTs) {
          const s = (ev.slotTs - firstPrep.slotTs) / (ev.slot - firstPrep.slot);
          if (Number.isInteger(s) && s > 0) inferredSlotSec = s;
        }
        genesisSec = firstPrep.slotTs - firstPrep.slot * slotSec();
      }
    },
    /** The log-derived slot length when it differs from the profile's (the log wins), else null. */
    slotMismatch: () => (inferredSlotSec !== null && pod.slotSec !== null && inferredSlotSec !== pod.slotSec ? inferredSlotSec : null),
    /** @returns {object|null} The config message's `config`, or null while genesis or the rollup is unknown. */
    config() {
      if (genesisSec === null || rollup === null) return null;
      const slot = slotSec();
      return {
        network: { profile: pod.profile, l1ChainId: chainId ?? 31337, rollup },
        timing: {
          genesisMs: Math.round(mapTime(genesisSec * 1000)),
          slotSec: slot / timeScale,
          epochSlots: pod.epochSlots ?? 6,
          l1SlotSec: (pod.l1SlotSec ?? slot) / timeScale,
          proofSubmissionEpochs: pod.proofSubmissionEpochs ?? 1,
        },
        prover: { mode: prover.proofMode, hardware: prover.hardware, verifier: pod.verifier },
      };
    },
  };
}
