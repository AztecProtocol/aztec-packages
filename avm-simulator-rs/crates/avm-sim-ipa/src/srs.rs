//! The SRS points, compiled in as `scripts/gen_ipa_srs.sh` writes them (see `avm-sim-ipa-srs`) and
//! read where they are: they are part of the program, not of its input, so they are neither
//! parsed nor checked when it runs.
#![allow(unsafe_code)]

use avm_sim_crypto::Point;

use crate::N;

#[cfg(not(target_endian = "little"))]
compile_error!("the compiled-in SRS data is little-endian");

/// Data aligned for 64-bit limbs.
#[repr(C, align(8))]
struct Aligned<T: ?Sized>(T);

/// `points.bin`: each point as `x` then `y`, each as four little-endian 64-bit limbs. Its type
/// fails the build if the file has another length.
static POINTS: &Aligned<[u8; N * 64]> =
    &Aligned(*include_bytes!(concat!(env!("AVM_SIM_IPA_SRS_DIR"), "/points.bin")));

/// The first `2^15` points of bb's Grumpkin SRS, in order.
pub fn points() -> &'static [Point; N] {
    // SAFETY: `Point` is `repr(C)` of two `Fr`, each `repr(transparent)` over `[u64; 4]`, so `N`
    // points are `N * 64` bytes aligned to 8, which `POINTS` is, and any bytes are valid limbs.
    // `avm-sim-ipa-srs` wrote canonical coordinates of points on the curve, as `Point` requires,
    // checked against bb's file, which the manifest the build script checks stands for.
    unsafe { &*POINTS.0.as_ptr().cast::<[Point; N]>() }
}
