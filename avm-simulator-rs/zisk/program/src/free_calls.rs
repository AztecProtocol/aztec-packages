//! Advised values from ZisK's free calls, for both programs.

use avm_sim_crypto::advice::{Advisor, Request};
use ziskos::zisklib::{ModInvResult, fcall_uint256_inv_mod};

/// Obtains advised values from ZisK's free calls, which the emulator computes outside the proof.
/// ZisK runs no other code outside the proof, so a request without a free call is computed in place.
pub struct FreeCalls;

impl Advisor for FreeCalls {
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        match request {
            Request::InverseMod { value, modulus } => {
                // Without an inverse, `out` stays zero and the check rejects it.
                if let ModInvResult::Inverse(inverse) = fcall_uint256_inv_mod(value, modulus) {
                    for (chunk, limb) in out.chunks_exact_mut(8).zip(inverse) {
                        chunk.copy_from_slice(&limb.to_le_bytes());
                    }
                }
            }
            _ => compute(out),
        }
    }

    /// Without an inverse, zero, which the caller's check rejects.
    fn inverse_mod(
        &self,
        value: &[u64; 4],
        modulus: &[u64; 4],
        _compute: &mut dyn FnMut() -> [u64; 4],
    ) -> [u64; 4] {
        match fcall_uint256_inv_mod(value, modulus) {
            ModInvResult::Inverse(inverse) => inverse,
            ModInvResult::NoInverse { .. } => [0; 4],
        }
    }
}
