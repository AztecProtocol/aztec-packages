const { API_REFERENCE_STAND_INS } = require("../network_docs");

/**
 * Replaces the site's API reference stand-ins with `standIns` and returns a function that restores them. A test of
 * the stand-in mechanism declares the stand-ins it exercises, since a release cut changes the site's own.
 */
function replaceStandIns(standIns) {
  const real = { ...API_REFERENCE_STAND_INS };
  const set = (entries) => {
    for (const version of Object.keys(API_REFERENCE_STAND_INS)) delete API_REFERENCE_STAND_INS[version];
    Object.assign(API_REFERENCE_STAND_INS, entries);
  };
  set(standIns);
  return () => set(real);
}

/** Runs `fn` with `standIns` as the site's API reference stand-ins (see `replaceStandIns`). */
function withStandIns(standIns, fn) {
  const restore = replaceStandIns(standIns);
  try {
    return fn();
  } finally {
    restore();
  }
}

module.exports = { replaceStandIns, withStandIns };
