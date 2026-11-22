//! ZisK's blake3 pilfflonk SNARK verifier (`zisk_pilfflonk`) as a ZisK program: the recursion
//! step that checks a ZisK proof of another program inside a proof of its own. It reads, as three
//! input frames, the program's key (32 bytes), its public values (512 bytes) and the proof
//! (6,752 bytes), and verifies the proof under the release's key, pinning the final aggregation
//! circuit's key to the release's constant. It commits the program key followed by the SHA-256 of
//! the public values as its public output. A rejected proof panics, so no valid proof of the
//! execution exists.
//!
//! Field inverses of the MSM's affine formulas would come from ZisK's free calls, as in the other
//! programs; on the precompiles the verifier needs none, since the proof carries its inverses and
//! the verifier checks them.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[path = "../free_calls.rs"]
mod free_calls;
#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;

use aztec_crypto::{G1, sha256};
use free_calls::FreeCalls;
use zisk_pilfflonk::{G2, G2_ONE, G2_X, PairingCheck};
use ziskos::zisklib::{is_one, pairing_batch_bn254};

/// The pairing check with ziskos's BN254 pairing, which needs points in their groups with
/// canonical coordinates: the G1 points come from the verifier's own checked arithmetic and the G2
/// points are the key's. It skips pairs with a point at infinity, `(0, 0)` here as there.
struct ZiskPairing;

fn g2(coordinates: &G2) -> [u64; 16] {
    let mut out = [0u64; 16];
    for (chunk, limbs) in out.chunks_exact_mut(4).zip(coordinates) {
        chunk.copy_from_slice(limbs);
    }
    out
}

fn g1(p: &G1) -> [u64; 8] {
    let mut out = [0u64; 8];
    out[..4].copy_from_slice(&p.x.to_canonical_limbs());
    out[4..].copy_from_slice(&p.y.to_canonical_limbs());
    out
}

impl PairingCheck for ZiskPairing {
    fn check(&self, p0: &G1, p1: &G1) -> bool {
        is_one(&pairing_batch_bn254(&[g1(p0), g1(p1)], &[g2(&G2_ONE), g2(&G2_X)]))
    }
}

fn main() {
    let program_vk: &[u8; 32] =
        ziskos::io::read_slice().try_into().expect("the program key is not 32 bytes");
    let public_values = ziskos::io::read_slice();
    let proof = ziskos::io::read_slice();
    zisk_pilfflonk::verify_program(program_vk, public_values, proof, &ZiskPairing, &FreeCalls)
        .unwrap_or_else(|e| panic!("pilfflonk verification failed: {e:?}"));
    let mut output = [0u8; 64];
    output[..32].copy_from_slice(program_vk);
    output[32..].copy_from_slice(&sha256(public_values));
    ziskos::io::commit_slice(&output);
}
