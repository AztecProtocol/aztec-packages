//! The DEEP polynomial at a query point.
//!
//! With `x` the query's point of the evaluation domain (a base-field element), `s_g = xi * w^o` the
//! opening point of group `g`, `A_g(x)` the sum of the group's opened columns at `x` weighted by
//! `vf2^col`, and `E_g` the same sum of the claimed evaluations, the DEEP polynomial is
//!
//! ```text
//!     sum_g vf1^(G-1-g) * (A_g(x) - E_g) / (x - s_g)
//! ```
//!
//! The weights `vf1^(G-1-g) * vf2^col` are folded into one coefficient per column reference, so a
//! query costs one base-by-extension dot product per group and no Horner step. The inverse of
//! `x - s_g` is `adj / n` with `n = N(x - s_g)`, the norm, a base-field element: the characteristic
//! polynomial `chi_g` of `s_g` evaluated at `x`, and `adj = x^2 + x (s_g - e1) + (s_g^2 - e1 s_g + e2)`
//! (Cayley-Hamilton), whose coefficients depend on the group alone. `1 / n` is a checked advice
//! ([`checked_inverse`]); it is zero exactly when `x - s_g` is, which the reference rejects.

use alloc::vec::Vec;

use crate::fields::{
    CubicExtensionField, DotAcc, Field, Goldilocks, PrimeField64, checked_inverse, cubic_mul_acc,
};
use crate::verifier::FriEvalGroup;

type E3 = CubicExtensionField<Goldilocks>;

/// `1/2`.
const HALF: u64 = 0x7FFF_FFFF_8000_0001;

/// The norm of `a` to the base field, the product of its conjugates: minus the divisor `cubic_inv`
/// computes, whose adjugate is the negated product of the conjugates.
fn norm(a: &[Goldilocks; 3]) -> Goldilocks {
    let [a, b, c] = *a;
    let (aa, ac, ba, bb, bc, cc) = (a.square(), a * c, b * a, b.square(), b * c, c.square());
    let (aaa, aac, abc, abb) = (aa * a, aa * c, ba * c, ba * b);
    let (acc, bbb, bcc, ccc) = (ac * c, bb * b, bc * c, cc * c);
    aaa + aac + aac + acc + bbb + ccc - abc - abc - abc - abb - bcc
}

/// The trace of `a` to the base field: `Tr(1) = 3`, `Tr(x) = 0`, `Tr(x^2) = 2` under `x^3 = x + 1`.
fn trace(a: &[Goldilocks; 3]) -> Goldilocks {
    a[0] + a[0] + a[0] + a[2] + a[2]
}

struct GroupConsts {
    /// `vf1^(G-1-g) * E_g`.
    eval: E3,
    /// `s_g - e1`.
    p: E3,
    /// `s_g^2 - e1 s_g + e2`.
    q: E3,
    e1: Goldilocks,
    e2: Goldilocks,
    e3: Goldilocks,
}

/// What the DEEP polynomial needs of a proof, built once.
pub(crate) struct Deep {
    /// One coefficient per column reference, in group order: `vf1^(G-1-g) * vf2^col`.
    coef: Vec<[Goldilocks; 3]>,
    groups: Vec<GroupConsts>,
    /// Canonical values of the opening points that are base-field elements. `x - s_o` is zero for
    /// such a point when `x` is that value, for every opening point, used or not.
    base_openings: Vec<u64>,
}

impl Deep {
    pub(crate) fn new(
        fri_ev_groups: &[FriEvalGroup],
        n_challenges: u64,
        challenges: &[E3],
        evals: &[E3],
        opening_points: &[i64],
        xi: E3,
        n_bits: u64,
    ) -> Self {
        let vf1 = challenges[n_challenges as usize - 2];
        let vf2 = challenges[n_challenges as usize - 1];

        let n_cols = fri_ev_groups
            .iter()
            .flat_map(|g| g.refs.iter())
            .map(|e| e.col as usize + 1)
            .max()
            .unwrap_or(0);
        let mut vf2_pow = Vec::with_capacity(n_cols);
        let mut p = E3::one();
        for _ in 0..n_cols {
            vf2_pow.push(p);
            p *= vf2;
        }

        // The weight of group g is vf1^(G-1-g).
        let n_groups = fri_ev_groups.len();
        let mut weight = alloc::vec![E3::one(); n_groups];
        for g in (0..n_groups.saturating_sub(1)).rev() {
            weight[g] = weight[g + 1] * vf1;
        }

        let w_bits = Goldilocks::new(Goldilocks::W[n_bits as usize]);
        let mask = (1u64 << n_bits) - 1;
        let mut base_openings = Vec::new();
        let openings: Vec<E3> = opening_points
            .iter()
            .map(|&o| {
                // w has order 2^n_bits, so its exponents work mod 2^n_bits: a negative o needs no inversion.
                let s = xi * w_bits.exp_u64(o as u64 & mask);
                if s.value[1].is_zero() && s.value[2].is_zero() {
                    base_openings.push(s.value[0].as_canonical_u64());
                }
                s
            })
            .collect();

        // ev_map is sorted by opening point, so the groups walk `evals` in order.
        let mut eval_idx = 0;
        let mut coef = Vec::with_capacity(evals.len());
        let mut groups = Vec::with_capacity(n_groups);
        for (g, group) in fri_ev_groups.iter().enumerate() {
            let mut acc = [DotAcc::default(); 3];
            for e in &group.refs {
                cubic_mul_acc(&mut acc, &evals[eval_idx].value, &vf2_pow[e.col as usize].value);
                coef.push((vf2_pow[e.col as usize] * weight[g]).value);
                eval_idx += 1;
            }
            let eval =
                E3 { value: [acc[0].finish(), acc[1].finish(), acc[2].finish()] } * weight[g];

            let s = openings[group.opening as usize];
            let e1 = trace(&s.value);
            let s_sq = s.square();
            let e2 = (e1 * e1 - trace(&s_sq.value)) * Goldilocks::new(HALF);
            let e3 = norm(&s.value);
            let p = s - e1;
            let q = s_sq - s * e1 + e2;
            groups.push(GroupConsts { eval, p, q, e1, e2, e3 });
        }

        Self { coef, groups, base_openings }
    }

    /// The DEEP polynomial at the domain point `x`, from the opened leaves `vals` (one per tree) at
    /// that point. `None` if `x - xi * w^o` is zero for some opening point `o`, which the verifier
    /// rejects.
    pub(crate) fn eval(
        &self,
        fri_ev_groups: &[FriEvalGroup],
        x: Goldilocks,
        vals: &[Vec<Goldilocks>],
    ) -> Option<E3> {
        if self.base_openings.contains(&x.as_canonical_u64()) {
            return None;
        }
        let x_sq = x.square();
        let mut total = E3::zero();
        let mut r = 0;
        for (group, consts) in fri_ev_groups.iter().zip(&self.groups) {
            let mut acc = [DotAcc::default(); 3];
            for e in &group.refs {
                let leaf = &vals[e.bucket as usize];
                let off = e.offset as usize;
                let coef = &self.coef[r];
                r += 1;
                if e.dim == 1 {
                    for (acc, c) in acc.iter_mut().zip(coef) {
                        acc.add(leaf[off], *c);
                    }
                } else {
                    cubic_mul_acc(&mut acc, &[leaf[off], leaf[off + 1], leaf[off + 2]], coef);
                }
            }
            let numerator =
                E3 { value: [acc[0].finish(), acc[1].finish(), acc[2].finish()] } - consts.eval;

            // The norm of x - s, then its advised inverse.
            let n = ((x - consts.e1) * x + consts.e2) * x - consts.e3;
            let n_inv = checked_inverse(n)?;
            let adjugate = E3 {
                value: [
                    x_sq + x * consts.p.value[0] + consts.q.value[0],
                    x * consts.p.value[1] + consts.q.value[1],
                    x * consts.p.value[2] + consts.q.value[2],
                ],
            };
            let term = numerator * adjugate * n_inv;
            total += term;
        }
        Some(total)
    }
}
