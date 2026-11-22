//! The TripleIPA claim the ECCVM reduces to, and its batching (bb `goblin/triple_ipa*`).
//!
//! From bb-ref `src/goblin/ipa.rs`, the claim types and their batching only: the inner product
//! argument that checks the claim is not part of this verifier. [`TripleIpaTerms`] is the claim
//! before its commitments' MSMs.
#![allow(clippy::clone_on_copy, clippy::op_ref)]

use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;

use crate::field::FieldLike;
use crate::group::{Curve, GroupLike, Grumpkin};

/// The ECCVM's opening claims before batching: its unshifted and shifted polynomials at the
/// sumcheck challenge, and the Shplonk-batched univariate claim.
pub struct TripleIpaClaims<C: Curve = Grumpkin> {
    pub unshifted_commitments: Vec<C::G>,
    pub unshifted_evaluations: Vec<C::Fr>,
    pub unshifted_rho_powers: Vec<C::Fr>,
    pub shifted_commitments: Vec<C::G>,
    pub shifted_evaluations: Vec<C::Fr>,
    pub shifted_rho_powers: Vec<C::Fr>,
    pub multilinear_challenge: Vec<C::Fr>,
    pub univariate_commitment: C::G,
    pub univariate_challenge: C::Fr,
    pub univariate_evaluation: C::Fr,
}

/// The claim a TripleIPA proof opens: three commitments with their evaluations.
#[derive(Clone, Debug, PartialEq)]
pub struct TripleIpaClaim<C: Curve = Grumpkin> {
    pub unshifted_commitment: C::G,
    pub unshifted_evaluation: C::Fr,
    pub shifted_commitment: C::G,
    pub shifted_evaluation: C::Fr,
    pub univariate_commitment: C::G,
    pub univariate_challenge: C::Fr,
    pub univariate_evaluation: C::Fr,
    pub multilinear_challenge: Vec<C::Fr>,
}

/// A TripleIPA claim whose three commitments are left as combinations of one list of points,
/// `commitment_k = Σ_i scalars[k][i]·points[i]` (unshifted, shifted, univariate), for whoever
/// computes them or checks them with other proofs'. The other fields are the claim's.
#[derive(Clone, Debug, PartialEq)]
pub struct TripleIpaTerms<C: Curve = Grumpkin> {
    pub points: Vec<C::G>,
    pub scalars: [Vec<C::Fr>; 3],
    pub unshifted_evaluation: C::Fr,
    pub shifted_evaluation: C::Fr,
    pub univariate_challenge: C::Fr,
    pub univariate_evaluation: C::Fr,
    pub multilinear_challenge: Vec<C::Fr>,
}

impl<C: Curve> TripleIpaTerms<C> {
    /// The three commitments, one MSM each.
    pub fn commitments(&self, advisor: &dyn Advisor) -> [C::G; 3] {
        self.scalars.each_ref().map(|scalars| C::G::batch_mul(&self.points, scalars, advisor))
    }

    /// The claim, with `commitments` as its three commitments.
    pub fn claim(&self, commitments: [C::G; 3]) -> TripleIpaClaim<C> {
        let [unshifted_commitment, shifted_commitment, univariate_commitment] = commitments;
        TripleIpaClaim {
            unshifted_commitment,
            unshifted_evaluation: self.unshifted_evaluation.clone(),
            shifted_commitment,
            shifted_evaluation: self.shifted_evaluation.clone(),
            univariate_commitment,
            univariate_challenge: self.univariate_challenge.clone(),
            univariate_evaluation: self.univariate_evaluation.clone(),
            multilinear_challenge: self.multilinear_challenge.clone(),
        }
    }

    /// The scalars over `points` of `Σ_k weights[k]·commitment_k`.
    pub fn combine(&self, weights: &[C::Fr; 3]) -> Vec<C::Fr> {
        let [a, b, c] = &self.scalars;
        let [wa, wb, wc] = weights;
        a.iter()
            .zip(b)
            .zip(c)
            .map(|((a, b), c)| wa.clone() * a + &(wb.clone() * b) + &(wc.clone() * c))
            .collect()
    }
}

/// `rho^offset, ..., rho^(offset + count - 1)`, reaching `rho^offset` by sequential
/// multiplications as bb does.
pub fn rho_powers<F: FieldLike>(rho: &F, count: usize, offset: usize) -> Vec<F> {
    let mut power = F::one();
    for _ in 0..offset {
        power *= rho;
    }
    (0..count)
        .map(|_| {
            let p = power.clone();
            power *= rho;
            p
        })
        .collect()
}

/// bb `batch_evaluations`: `Σ scalars_i · evals_i`.
pub fn batch_evaluations<F: FieldLike>(evals: &[F], scalars: &[F]) -> F {
    F::mult_madd(scalars, evals, &[])
}

impl<C: Curve> TripleIpaClaims<C> {
    pub fn batch(&self, advisor: &dyn Advisor) -> TripleIpaClaim<C> {
        TripleIpaClaim {
            unshifted_commitment: C::G::batch_mul(
                &self.unshifted_commitments,
                &self.unshifted_rho_powers,
                advisor,
            ),
            unshifted_evaluation: batch_evaluations(
                &self.unshifted_evaluations,
                &self.unshifted_rho_powers,
            ),
            shifted_commitment: C::G::batch_mul(
                &self.shifted_commitments,
                &self.shifted_rho_powers,
                advisor,
            ),
            shifted_evaluation: batch_evaluations(
                &self.shifted_evaluations,
                &self.shifted_rho_powers,
            ),
            univariate_commitment: self.univariate_commitment.clone(),
            univariate_challenge: self.univariate_challenge.clone(),
            univariate_evaluation: self.univariate_evaluation.clone(),
            multilinear_challenge: self.multilinear_challenge.clone(),
        }
    }
}
