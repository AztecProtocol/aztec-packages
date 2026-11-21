//! Sumcheck verification without ZK or padding (bb `SumcheckVerifier` for UltraKeccakFlavor, the
//! Solidity verifier's `verifySumcheck`): `log_n` rounds, each a univariate of
//! [`BATCHED_RELATION_PARTIAL_LENGTH`] evaluations on `0, 1, ...`, whose values at 0 and 1 sum to
//! the previous round's value at its challenge.

use alloc::vec::Vec;

use avm_sim_chonk::field::fr_hex;
use avm_sim_crypto::Fr;

use crate::VerifyError;
use crate::flavor::{BATCHED_RELATION_PARTIAL_LENGTH, NUM_ALL, NUM_SUBRELATIONS};
use crate::relations::{RelationParams, Row, full_relation_value};
use crate::transcript::Transcript;

const N: usize = BATCHED_RELATION_PARTIAL_LENGTH;

pub struct SumcheckOutput {
    /// The round challenges `u_0, ..., u_{log_n - 1}`.
    pub challenge: Vec<Fr>,
    /// The claimed evaluations of all entities at the challenge.
    pub evaluations: [Fr; NUM_ALL],
    /// Every round's sum and the final relation value checked.
    pub verified: bool,
}

/// The barycentric weights on `{0, ..., N - 1}`: `1 / Π_{k≠j} (j - k)` for `j` in `0..N`, the
/// inverses of `-5040, 720, -240, 144, -144, 240, -720, 5040`.
const WEIGHTS: [Fr; N] = [
    fr_hex("0x04285015f560f63e193b50c1ea1c3ad7a5d75ad02e9f6c76f190b8805dea0ea1"),
    fr_hex("0x134a1dd92b8ae47707b110691abbbc779f506c97335d7950a8ecea115e99999a"),
    fr_hex("0x26ea435a3fc292ee598d5a31b2cf7b5372768acb595a75308cfd2cf3c4333334"),
    fr_hex("0x300e46caf884d6296e250c57042955f8f45e36ab8719ee0208be9cc2e9000001"),
    fr_hex("0x005607a7e8acca004a2b395f7d58026433d5b19cf29f828f3b2358d107000000"),
    fr_hex("0x097a0b18a16f0d3b5ec2eb84ceb1dd09b5bd5d7d205efb60b6e4c8a02bcccccd"),
    fr_hex("0x1d1a3099b5a6bbb2b09f354d66c59be588e37bb1465bf7409af50b8291666667"),
    fr_hex("0x2c3bfe5cebd0a9eb9f14f4f497651d85825c8d784b1a041a52513d139215f160"),
];

/// A round's univariate, given by its values `v` on `{0, ..., N - 1}`, at `u`:
/// `Σ_j v_j · w_j · Π_{k≠j} (u - k)` with the barycentric weights `w_j` ([`WEIGHTS`]), the
/// products `Π_{k≠j}` from prefix and suffix products. No inversion; a `u` in the domain needs no
/// special case, as every product but `j = u`'s is then zero.
fn evaluate(v: &[Fr; N], u: Fr) -> Fr {
    let differences: [Fr; N] = core::array::from_fn(|k| u - Fr::from_u64(k as u64));
    let mut prefixes = [Fr::ONE; N];
    for k in 1..N {
        prefixes[k] = prefixes[k - 1] * differences[k - 1];
    }
    let mut suffix = Fr::ONE;
    let mut value = Fr::ZERO;
    for j in (0..N).rev() {
        value += v[j] * WEIGHTS[j] * (prefixes[j] * suffix);
        suffix *= differences[j];
    }
    value
}

/// Reads the rounds and the claimed evaluations, then checks every round's sum and the final
/// relation value.
pub fn verify_sumcheck(
    t: &mut Transcript,
    log_n: usize,
    params: &RelationParams,
    alphas: &[Fr; NUM_SUBRELATIONS],
    gate_challenges: &[Fr],
) -> Result<SumcheckOutput, VerifyError> {
    let mut univariates: Vec<[Fr; N]> = Vec::with_capacity(log_n);
    let mut challenge = Vec::with_capacity(log_n);
    for _ in 0..log_n {
        let evals = t.receive_frs("Sumcheck:univariate", N)?;
        univariates.push(core::array::from_fn(|i| evals[i]));
        challenge.push(t.challenge("Sumcheck:u"));
    }
    let claimed = t.receive_frs("Sumcheck:evaluations", NUM_ALL)?;
    let evaluations: [Fr; NUM_ALL] = core::array::from_fn(|i| claimed[i]);

    let mut target = Fr::ZERO;
    let mut verified = true;
    let mut pow_partial = Fr::ONE;
    for (round, (v, u)) in univariates.iter().zip(&challenge).enumerate() {
        verified &= v[0] + v[1] == target;
        target = evaluate(v, *u);
        pow_partial *= Fr::ONE + *u * (gate_challenges[round] - Fr::ONE);
    }

    let value = full_relation_value(&Row(&evaluations), params, alphas, &pow_partial);
    verified &= value == target;
    Ok(SumcheckOutput { challenge, evaluations, verified })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_invert_the_solidity_verifiers_denominators() {
        let denominators = [-5040i64, 720, -240, 144, -144, 240, -720, 5040];
        for (j, (w, d)) in WEIGHTS.iter().zip(denominators).enumerate() {
            let mut product = Fr::ONE;
            for k in (0..N).filter(|k| *k != j) {
                let diff = j as i64 - k as i64;
                let magnitude = Fr::from_u64(diff.unsigned_abs());
                product *= if diff < 0 { -magnitude } else { magnitude };
            }
            let magnitude = Fr::from_u64(d.unsigned_abs());
            assert_eq!(product, if d < 0 { -magnitude } else { magnitude });
            assert_eq!(*w * product, Fr::ONE);
        }
    }

    /// Lagrange's interpolation of `v` at `u`, the slow way.
    fn interpolate(v: &[Fr; N], u: Fr) -> Fr {
        let mut value = Fr::ZERO;
        for (j, v_j) in v.iter().enumerate() {
            let mut term = *v_j;
            for k in (0..N).filter(|k| *k != j) {
                let (j, k) = (Fr::from_u64(j as u64), Fr::from_u64(k as u64));
                term *= (u - k) * (j - k).inverse().unwrap_or_default();
            }
            value += term;
        }
        value
    }

    #[test]
    fn univariates_evaluate_as_interpolated() {
        let v: [Fr; N] =
            core::array::from_fn(|j| Fr::from_be_bytes_reduce(&[j as u8 * 29 + 1; 32]));
        let points = [Fr::from_be_bytes_reduce(&[0xa5; 32]), Fr::from_u64(9), -Fr::ONE];
        for u in points.into_iter().chain((0..N as u64).map(Fr::from_u64)) {
            assert_eq!(evaluate(&v, u), interpolate(&v, u), "u = {u}");
        }
        assert_eq!(evaluate(&v, Fr::from_u64(3)), v[3]);
    }
}
