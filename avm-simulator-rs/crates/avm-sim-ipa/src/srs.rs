//! The SRS points' table, compiled in as `scripts/gen_ipa_srs.sh` writes it (see `avm-sim-ipa-srs`)
//! and read where it is: it is part of the program, not of its input, so it is neither parsed nor
//! checked when the program runs.
#![allow(unsafe_code)]

use avm_sim_crypto::Point;

use crate::N;
use crate::msm::TABLE_WINDOWS;

#[cfg(not(target_endian = "little"))]
compile_error!("the compiled-in SRS data is little-endian");

/// Data aligned for 64-bit limbs.
#[repr(C, align(8))]
struct Aligned<T: ?Sized>(T);

/// `table.bin`: for each SRS point `P`, its multiples `2^(WINDOW·j)·P` for `j < TABLE_WINDOWS`,
/// each as `x` then `y`, each as four little-endian 64-bit limbs. Its type fails the build if the
/// file has another length.
static TABLE: &Aligned<[u8; N * TABLE_WINDOWS * 64]> =
    &Aligned(*include_bytes!(concat!(env!("AVM_SIM_IPA_SRS_DIR"), "/table.bin")));

/// For each of the first `2^15` points `P` of bb's Grumpkin SRS, in order, its multiples
/// `2^(WINDOW·j)·P` for `j < TABLE_WINDOWS` (see `msm`). The first is the point.
pub fn table() -> &'static [[Point; TABLE_WINDOWS]; N] {
    // SAFETY: `Point` is `repr(C)` of two `Fr`, each `repr(transparent)` over `[u64; 4]`, so the
    // table is `N * TABLE_WINDOWS * 64` bytes aligned to 8, which `TABLE` is, and any bytes are
    // valid limbs. `avm-sim-ipa-srs` wrote canonical coordinates of points on the curve, as `Point`
    // requires, from bb's file, which the manifest the build script checks stands for.
    unsafe { &*TABLE.0.as_ptr().cast::<[[Point; TABLE_WINDOWS]; N]>() }
}
