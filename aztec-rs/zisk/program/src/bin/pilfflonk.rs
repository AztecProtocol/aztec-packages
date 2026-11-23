//! ZisK's blake3 pilfflonk SNARK verifier (`zisk_pilfflonk_verifier`) as a ZisK program: the recursion
//! step that checks a ZisK proof of another program inside a proof of its own. It reads, as four
//! input frames, the program's key (32 bytes), its public values (512 bytes), the proof
//! (6,752 bytes) and the host's witness for the pairing check's final exponentiation (384 bytes,
//! see `pilfflonk_pairing.rs`), and verifies the proof under the release's key, pinning the final
//! aggregation circuit's key to the release's constant. It commits the program key followed by the SHA-256 of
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

#[path = "../pilfflonk_pairing.rs"]
mod pilfflonk_pairing;

use aztec_crypto::sha256;
use free_calls::FreeCalls;
use pilfflonk_pairing::ZiskPairing;

fn main() {
    let program_vk: &[u8; 32] =
        ziskos::io::read_slice().try_into().expect("the program key is not 32 bytes");
    let public_values = ziskos::io::read_slice();
    let proof = ziskos::io::read_slice();
    let mut witness = [0u64; 48];
    for (word, bytes) in witness.iter_mut().zip(ziskos::io::read_slice().chunks_exact(8)) {
        *word = u64::from_le_bytes(bytes.try_into().unwrap());
    }
    zisk_pilfflonk_verifier::verify_program(
        program_vk,
        public_values,
        proof,
        &ZiskPairing { witness },
        &FreeCalls,
    )
    .unwrap_or_else(|e| panic!("pilfflonk verification failed: {e:?}"));
    let mut output = [0u8; 64];
    output[..32].copy_from_slice(program_vk);
    output[32..].copy_from_slice(&sha256(public_values));
    ziskos::io::commit_slice(&output);
}
