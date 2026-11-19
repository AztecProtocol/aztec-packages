//! Sumcheck verification without ZK or padding (bb `SumcheckVerifier` for UltraKeccakFlavor, the
//! Solidity verifier's `verifySumcheck`): `log_n` rounds, each a univariate of
//! [`BATCHED_RELATION_PARTIAL_LENGTH`] evaluations on `0, 1, ...`, whose values at 0 and 1 sum to
//! the previous round's value at its challenge.

use alloc::vec::Vec;

use avm_sim_chonk::field::batch_invert;
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::Advisor;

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

/// `Π_{k≠j} (j - k)` for `j` in `0..N`: the barycentric weights' inverses on `{0, ..., N - 1}`.
fn lagrange_denominators() -> [Fr; N] {
    core::array::from_fn(|j| {
        let mut d = Fr::ONE;
        for k in 0..N {
            if k != j {
                let diff = j as i64 - k as i64;
                let magnitude = Fr::from_u64(diff.unsigned_abs());
                d *= if diff < 0 { -magnitude } else { magnitude };
            }
        }
        d
    })
}

/// Reads the rounds and the claimed evaluations, then checks every round's sum and the final
/// relation value, with one batched inversion for all the rounds' barycentric evaluations.
pub fn verify_sumcheck(
    t: &mut Transcript,
    log_n: usize,
    params: &RelationParams,
    alphas: &[Fr; NUM_SUBRELATIONS],
    gate_challenges: &[Fr],
    advisor: &dyn Advisor,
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

    // Each round's univariate at its challenge u: B(u) · Σ_j v_j / (d_j · (u - j)), where
    // B(u) = Π_j (u - j); a challenge in the domain picks its value directly.
    let denominators = lagrange_denominators();
    let mut inverses: Vec<Fr> = Vec::with_capacity(log_n * N);
    for u in &challenge {
        for (j, d) in denominators.iter().enumerate() {
            inverses.push(*d * (*u - Fr::from_u64(j as u64)));
        }
    }
    batch_invert(&mut inverses, advisor);

    let mut target = Fr::ZERO;
    let mut verified = true;
    let mut pow_partial = Fr::ONE;
    for (round, (v, u)) in univariates.iter().zip(&challenge).enumerate() {
        verified &= v[0] + v[1] == target;
        let row_inverses = &inverses[round * N..(round + 1) * N];
        target = match (0..N).find(|j| *u == Fr::from_u64(*j as u64)) {
            Some(j) => v[j],
            None => {
                let mut b = Fr::ONE;
                let mut sum = Fr::ZERO;
                for (j, (value, inverse)) in v.iter().zip(row_inverses).enumerate() {
                    b *= *u - Fr::from_u64(j as u64);
                    sum += *value * inverse;
                }
                b * sum
            }
        };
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
    fn denominators_match_the_solidity_verifier() {
        let expected = [-5040i64, 720, -240, 144, -144, 240, -720, 5040];
        for (d, e) in lagrange_denominators().iter().zip(expected) {
            let magnitude = Fr::from_u64(e.unsigned_abs());
            assert_eq!(*d, if e < 0 { -magnitude } else { magnitude });
        }
    }
}
