//! Sumcheck verification (bb `sumcheck/sumcheck.hpp`, `polynomials/gate_separator.hpp`,
//! `polynomials/row_disabling_polynomial.hpp`), written once over a [`RelationSet`].
//!
//! From bb-ref `src/honk/sumcheck.rs`, verifier side only, and of it only the committed sumcheck
//! (the ECCVM's), which sends a commitment to each round univariate and its values at 0 and 1.
#![allow(clippy::clone_on_copy, clippy::op_ref, clippy::needless_range_loop)]

use alloc::vec;
use alloc::vec::Vec;

use avm_sim_crypto::Fr;

use crate::VerifyError;
use crate::field::FieldLike;
use crate::flavor::{FlavorDesc, Layout};
use crate::group::Curve;
use crate::relations::{HonkConstants, RelationParams, Row};
use crate::transcript::Transcript;

/// The relations a sumcheck runs over: `accumulate` adds relation `r`'s subrelation values on a row
/// of entity values (bb's `Relation::accumulate` over `AllValues`).
pub trait RelationSet<F: FieldLike> {
    fn num_relations(&self) -> usize;
    fn num_subrelations(&self, r: usize) -> usize;
    /// Relations checked only on the sumcheck-disabled rows (bb `IsOffsetOnlyRelation`).
    fn offset_only(&self, r: usize) -> bool;
    fn accumulate(&self, r: usize, acc: &mut [F], row: &[F], p: &RelationParams<F>, scaling: &F);
    fn total_subrelations(&self) -> usize {
        (0..self.num_relations()).map(|r| self.num_subrelations(r)).sum()
    }
}

/// The relations of an Ultra/Mega flavor.
pub struct HonkRelations<'a> {
    pub flavor: &'a FlavorDesc,
    pub layout: &'a Layout,
    pub constants: &'a HonkConstants,
}

impl RelationSet<Fr> for HonkRelations<'_> {
    fn num_relations(&self) -> usize {
        self.flavor.relations.len()
    }
    fn num_subrelations(&self, r: usize) -> usize {
        self.flavor.relations[r].num_subrelations()
    }
    fn offset_only(&self, r: usize) -> bool {
        self.flavor.relations[r].spec().offset_only
    }
    fn accumulate(
        &self,
        r: usize,
        acc: &mut [Fr],
        row: &[Fr],
        p: &RelationParams<Fr>,
        scaling: &Fr,
    ) {
        self.flavor.relations[r].accumulate(
            acc,
            &Row { vals: row, layout: self.layout },
            p,
            scaling,
            self.constants,
        )
    }
}

/// Shape of one sumcheck instance.
#[derive(Clone)]
pub struct SumcheckSpec {
    pub virtual_log_n: usize,
    pub has_zk: bool,
    /// Rows `0..trace_offset` are excluded from the relation and handled by the row-disabling
    /// polynomial (all ZK Honk flavors and the ECCVM).
    pub row_disabling: bool,
    pub num_entities: usize,
}

/// `alpha, alpha^2, ..., alpha^{n}`.
pub fn alpha_powers<F: FieldLike>(alpha: &F, n: usize) -> Vec<F> {
    let mut out = Vec::with_capacity(n);
    if n > 0 {
        out.push(alpha.clone());
        for i in 1..n {
            let next = out[i - 1].clone() * alpha;
            out.push(next);
        }
    }
    out
}

/// `(1 - u) + u * beta`, the per-variable factor of pow_beta.
pub fn gate_separator_factor<F: FieldLike>(u: &F, beta: &F) -> F {
    F::one() + &(u.clone() * &(beta.clone() - &F::one()))
}

/// `1 - L(u)` where `L` is the indicator of the first `NUM_DISABLED_ROWS_IN_SUMCHECK` rows
/// (`RowDisablingPolynomial::evaluate_at_challenge`).
pub fn row_disabling_main_factor<F: FieldLike>(u: &[F]) -> F {
    let mut eval = F::one();
    for u_k in u.iter().skip(2) {
        eval *= &(F::one() - u_k);
    }
    F::one() - &eval
}

/// Evaluate the full (alpha-batched) relation at a claimed row of evaluations.
/// `scaling` is `pow_beta(u)`; `(main, offset)` are the row-disabling factors `(1-L(u), L(u))`
/// or `(1, 0)` (bb `compute_full_relation_purported_value` + `scale_and_batch_elements`).
pub fn full_relation_value<F: FieldLike>(
    rels: &impl RelationSet<F>,
    evals: &[F],
    params: &RelationParams<F>,
    scaling: &F,
    alphas: &[F],
    row_disabling_challenge: Option<&[F]>,
) -> F {
    let mut accumulated = vec![F::zero(); rels.total_subrelations()];
    let mut start = 0;
    for ri in 0..rels.num_relations() {
        let n = rels.num_subrelations(ri);
        rels.accumulate(ri, &mut accumulated[start..start + n], evals, params, scaling);
        start += n;
    }
    let (main_factor, offset_factor) = match row_disabling_challenge {
        Some(challenge) => {
            let m = row_disabling_main_factor(challenge);
            let o = F::one() - &m;
            (m, o)
        }
        None => (F::one(), F::zero()),
    };
    let mut result = F::zero();
    let mut idx = 0;
    for ri in 0..rels.num_relations() {
        let factor = if rels.offset_only(ri) { &offset_factor } else { &main_factor };
        for _ in 0..rels.num_subrelations(ri) {
            let e = &accumulated[idx];
            if idx == 0 {
                result += &(e.clone() * factor);
            } else {
                result += &(e.clone() * &alphas[idx - 1] * factor);
            }
            idx += 1;
        }
    }
    result
}

pub struct SumcheckOutput<C: Curve> {
    pub challenge: Vec<C::Fr>,
    /// Claimed evaluations of all entities (unshifted then shifted) at `challenge`.
    pub evals: Vec<C::Fr>,
    pub verified: bool,
    /// ZK only: claimed evaluation of the Libra masking multivariate.
    pub libra_evaluation: C::Fr,
    /// The round univariate commitments and their values at `0`, `1`, `u_i`.
    pub round_commitments: Vec<C::G>,
    pub round_evaluations: Vec<[C::Fr; 3]>,
}

/// Verify a committed sumcheck proof: reads the round univariates' commitments and their values
/// at 0 and 1, and the claimed evaluations; checks the first round's sum. The chain of round sums
/// and the final relation value are checked through the univariates' opening claims.
pub fn verify_sumcheck<C: Curve>(
    rels: &impl RelationSet<C::Fr>,
    spec: &SumcheckSpec,
    t: &mut Transcript,
    alphas: &[C::Fr],
    params: &RelationParams<C::Fr>,
    gate_challenges: &[C::Fr],
) -> Result<SumcheckOutput<C>, VerifyError> {
    type F<C> = <C as Curve>::Fr;
    let mut target_sum = F::<C>::zero();
    let mut libra_challenge = F::<C>::zero();
    if spec.has_zk {
        let libra_total_sum: F<C> = t.receive("Libra:Sum")?;
        libra_challenge = t.challenge("Libra:Challenge");
        target_sum = libra_total_sum * &libra_challenge;
    }

    let mut challenge = Vec::with_capacity(spec.virtual_log_n);
    let mut partial_evaluation_result = F::<C>::one();
    let mut round_commitments = Vec::with_capacity(spec.virtual_log_n);
    let mut round_evaluations: Vec<[F<C>; 3]> = Vec::with_capacity(spec.virtual_log_n);
    for round in 0..spec.virtual_log_n {
        round_commitments.push(t.receive("Sumcheck:univariate_comm")?);
        let e0: F<C> = t.receive("Sumcheck:univariate_eval_0")?;
        let e1: F<C> = t.receive("Sumcheck:univariate_eval_1")?;
        round_evaluations.push([e0, e1, F::<C>::zero()]);
        let u: F<C> = t.challenge("Sumcheck:u");
        partial_evaluation_result *= &gate_separator_factor(&u, &gate_challenges[round]);
        challenge.push(u);
    }

    let evals: Vec<F<C>> = t.receive_vec("Sumcheck:evaluations", spec.num_entities)?;
    let mut full_value = full_relation_value(
        rels,
        &evals,
        params,
        &partial_evaluation_result,
        alphas,
        spec.row_disabling.then_some(challenge.as_slice()),
    );

    let mut libra_evaluation = F::<C>::zero();
    if spec.has_zk {
        libra_evaluation = t.receive("Libra:claimed_evaluation")?;
        full_value += &(libra_evaluation.clone() * &libra_challenge);
    }

    let first_sum = round_evaluations[0][0].clone() + &round_evaluations[0][1];
    let verified = first_sum == target_sum;
    let d = round_evaluations.len();
    for i in 1..d {
        round_evaluations[i - 1][2] = round_evaluations[i][0].clone() + &round_evaluations[i][1];
    }
    round_evaluations[d - 1][2] = full_value;

    Ok(SumcheckOutput {
        challenge,
        evals,
        verified,
        libra_evaluation,
        round_commitments,
        round_evaluations,
    })
}
