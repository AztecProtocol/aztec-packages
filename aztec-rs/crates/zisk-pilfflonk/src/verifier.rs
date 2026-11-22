//! The verifier: the steps of the Solidity contract it ports, in its order.

use aztec_crypto::advice::Advisor;
use aztec_crypto::msm::msm_unmerged;
use aztec_crypto::{Fq, Fr, G1, Keccak256, Sha256};

use crate::generated::{
    DIGEST, F0, F1, F2, F3, G_FACTOR, LAGRANGE_A0, LAGRANGE_A1, LAGRANGE_B0, LAGRANGE_B1, N_EVALS,
    OMEGA_1, OMEGA_M1, compute_q,
};
use crate::{PROOF_BYTES, PUBLIC_VALUES_BYTES, ROOT_C_VADCOP_FINAL};

/// Why a proof is rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The proof or the public values have the wrong length.
    Length,
    /// A coordinate is not below the base field's modulus, or an evaluation or `inv` or `invZh`
    /// not below the scalar field's.
    NotInField,
    /// A commitment is the point at infinity or not on the curve.
    NotOnCurve,
    /// A commitment the transcript absorbs has a coordinate below `2^192`.
    ShortCoordinate,
    /// `invZh` is not `1 / Z_H(xi)`.
    InvZh,
    /// `xiSeed` is zero, or `y` is a root of one of the opened polynomials.
    Degenerate,
    /// `inv` is not the inverse of the opening's denominators.
    Inv,
    /// The pairing check fails.
    Pairing,
}

/// `e(p0, [1]₂) · e(p1, [X]₂) == 1`, for the key's `[1]₂` and `[X]₂` ([`G2_ONE`](crate::G2_ONE) and
/// [`G2_X`](crate::G2_X)), which the implementer holds. A pair with a point at infinity is
/// skipped.
pub trait PairingCheck {
    fn check(&self, p0: &G1, p1: &G1) -> bool;
}

/// The domain size `N = 2^20`: `Z_H(xi) = xi^N - 1`.
const LOG_N: usize = 20;
/// `xi = xiSeed^POWER_W`.
const POWER_W: u64 = 54288;

const N_COMMITMENTS: usize = 7;
/// `[f4] .. [f10]`, `[W]`, `[W']`.
const N_POINTS: usize = N_COMMITMENTS + 2;
const EVALS_AT: usize = N_POINTS * 64;
const INV_AT: usize = EVALS_AT + N_EVALS * 32;
const INV_ZH_AT: usize = INV_AT + 32;

/// The evMap index of the proof's `j`-th evaluation.
const EVAL_ORDER: [usize; N_EVALS] = eval_order();

const fn eval_order() -> [usize; N_EVALS] {
    let mut order = [0; N_EVALS];
    let mut j = 0;
    while j < N_EVALS {
        order[j] = match j {
            0..=64 => j + 2,
            65 => 174,
            66 => 0,
            67 => 1,
            68..=174 => j - 1,
            _ => j,
        };
        j += 1;
    }
    order
}

/// The public input of a ZisK proof of the program with key `program_vk` and public values
/// `public_values`: `sha256(programVK ‖ publicValues ‖ rootCVadcopFinal) mod r`.
pub fn public_input(
    program_vk: &[u8; 32],
    public_values: &[u8; PUBLIC_VALUES_BYTES],
    root_c_vadcop_final: &[u8; 32],
) -> Fr {
    let mut hasher = Sha256::new();
    hasher.update(program_vk);
    hasher.update(public_values);
    hasher.update(root_c_vadcop_final);
    Fr::from_hash(&hasher.finalize())
}

/// Verifies a pilfflonk proof that the program with key `program_vk` ran with public values
/// `public_values`, under the release's final aggregation key ([`ROOT_C_VADCOP_FINAL`]).
pub fn verify_program(
    program_vk: &[u8; 32],
    public_values: &[u8],
    proof: &[u8],
    pairing: &dyn PairingCheck,
    advisor: &dyn Advisor,
) -> Result<(), Error> {
    let public_values: &[u8; PUBLIC_VALUES_BYTES] =
        public_values.try_into().map_err(|_| Error::Length)?;
    let public = public_input(program_vk, public_values, &ROOT_C_VADCOP_FINAL);
    verify(proof, public, pairing, advisor)
}

fn word(proof: &[u8], at: usize) -> &[u8; 32] {
    proof[at..at + 32].try_into().unwrap()
}

fn scalar(proof: &[u8], at: usize) -> Result<Fr, Error> {
    Fr::from_be_bytes_canonical(word(proof, at)).ok_or(Error::NotInField)
}

/// The commitment `i` of the proof: a finite point of G1 (whose cofactor is 1).
fn commitment(proof: &[u8], i: usize) -> Result<G1, Error> {
    let x = Fq::from_be_bytes_canonical(word(proof, i * 64)).ok_or(Error::NotInField)?;
    let y = Fq::from_be_bytes_canonical(word(proof, i * 64 + 32)).ok_or(Error::NotInField)?;
    let point = G1 { x, y };
    if point.is_infinity() || !point.is_on_curve() {
        return Err(Error::NotOnCurve);
    }
    Ok(point)
}

/// Whether a coordinate has a bit at or above `2^192`, as the transcript requires of what it
/// absorbs.
fn long_coordinate(proof: &[u8], at: usize) -> bool {
    proof[at..at + 8].iter().any(|b| *b != 0)
}

fn pow(x: Fr, mut e: u64) -> Fr {
    let mut result = Fr::ONE;
    let mut base = x;
    while e > 0 {
        if e & 1 == 1 {
            result *= base;
        }
        base = base.square();
        e >>= 1;
    }
    result
}

/// `ev[idx[0]]·y^(n-1) + .. + ev[idx[n-1]]`.
fn horner(ev: &[Fr; N_EVALS], idx: impl Iterator<Item = usize>, y: Fr) -> Fr {
    let mut idx = idx;
    let mut v = ev[idx.next().unwrap()];
    for i in idx {
        v = v.mul_add(y, ev[i]);
    }
    v
}

fn squeeze(previous: Option<Fr>, parts: &[&[u8]]) -> Fr {
    let mut hasher = Keccak256::new();
    if let Some(previous) = previous {
        hasher.update(&previous.to_be_bytes());
    }
    for part in parts {
        hasher.update(part);
    }
    Fr::from_hash(&hasher.finalize())
}

/// Verifies a pilfflonk proof of the key `generated.rs` holds, for the public input `public`.
pub fn verify(
    proof: &[u8],
    public: Fr,
    pairing: &dyn PairingCheck,
    advisor: &dyn Advisor,
) -> Result<(), Error> {
    if proof.len() != PROOF_BYTES {
        return Err(Error::Length);
    }

    // Steps 1-3: the commitments, the evaluations, `inv` and `invZh` are well formed.
    let mut points = [G1::INFINITY; N_POINTS];
    for (i, point) in points.iter_mut().enumerate() {
        *point = commitment(proof, i)?;
    }
    for i in 0..N_POINTS - 1 {
        if !long_coordinate(proof, i * 64) || !long_coordinate(proof, i * 64 + 32) {
            return Err(Error::ShortCoordinate);
        }
    }
    let mut ev = [Fr::ZERO; N_EVALS];
    for (j, order) in EVAL_ORDER.iter().enumerate() {
        ev[*order] = scalar(proof, EVALS_AT + 32 * j)?;
    }
    let inv = scalar(proof, INV_AT)?;
    let inv_zh = scalar(proof, INV_ZH_AT)?;
    let [p4, p5, p6, p7, p8, p9, p10, w, wp] = points;

    // Step 4: the challenges.
    let one = Fr::ONE.to_be_bytes();
    let ch0 =
        squeeze(None, &[&DIGEST.to_be_bytes(), &one, &public.to_be_bytes(), &proof[..4 * 64]]);
    let ch1 = squeeze(Some(ch0), &[]);
    let std_vc = squeeze(Some(ch1), &[&proof[4 * 64..6 * 64]]);
    let xi_seed = squeeze(Some(std_vc), &[&proof[6 * 64..7 * 64]]);
    let alpha = squeeze(Some(xi_seed), &[&proof[EVALS_AT..INV_AT]]);
    let y = squeeze(Some(alpha), &[&proof[7 * 64..8 * 64]]);

    // Step 5: Z_H(xi), checked against `invZh`, and Q(xi).
    let xi = pow(xi_seed, POWER_W);
    let mut xi_n = xi;
    for _ in 0..LOG_N {
        xi_n = xi_n.square();
    }
    if (xi_n - Fr::ONE) * inv_zh != Fr::ONE {
        return Err(Error::InvZh);
    }
    let q = compute_q(&ev, public, std_vc, ch0, ch1, inv_zh);

    // Step 6: the z_s = xi·w^s, the Z_T(y), and `inv`.
    if xi_seed.is_zero() {
        return Err(Error::Degenerate);
    }
    let y1 = y;
    let y2 = y.square();
    let y16 = pow(y, 16);
    let y18 = pow(y, 18);
    let y24 = pow(y, 24);
    let y26 = pow(y, 26);
    let y29 = pow(y, 29);
    let xi_w1 = xi * OMEGA_1;
    let xi_wm1 = xi * OMEGA_M1;
    let zt0 = y16 - xi;
    let zt1 = y24 - xi;
    let zt2 = (y1 - xi) * (y1 - xi_w1);
    let zt3 = y18 - xi;
    let zt4 = y26 - xi;
    let zt5 = y29 - xi;
    let zt6 = (y16 - xi) * (y16 - xi_w1);
    let zt7 = (y2 - xi_wm1) * (y2 - xi);
    let zt8 = y1 - xi;
    for zt in [zt0, zt1, zt2, zt3, zt4, zt5, zt6, zt7, zt8] {
        if zt.is_zero() {
            return Err(Error::Degenerate);
        }
    }

    // The denominators of f1 ..= f10.
    let denominators = [zt1, zt1, zt2, zt3, zt4, zt5, zt6, zt7, zt0, zt8];
    let a = denominators.iter().fold(Fr::ONE, |product, d| product * *d);
    let zts = a * zt0;
    let xi215 = pow(xi, 215);
    let b = zts * G_FACTOR * xi215 * xi;
    let inv_b = inv * a;
    if inv_b * b != Fr::ONE {
        return Err(Error::Inv);
    }
    // `inv * b` is 1/a, as the check just showed: the inverses of the denominators from it.
    let mut inverses = [Fr::ZERO; 10];
    let mut prefix = [Fr::ZERO; 10];
    let mut product = Fr::ONE;
    for (p, d) in prefix.iter_mut().zip(&denominators) {
        product *= *d;
        *p = product;
    }
    let mut acc = inv * b;
    for i in (1..10).rev() {
        inverses[i] = acc * prefix[i - 1];
        acc *= denominators[i];
    }
    inverses[0] = acc;

    let xi_neg1 = inv_b * (G_FACTOR * zts) * xi215;
    let l2 = [LAGRANGE_A0 * xi_neg1 * (y1 - xi_w1), LAGRANGE_A1 * xi_neg1 * (y1 - xi)];
    let l6 = [LAGRANGE_A0 * xi_neg1 * (y16 - xi_w1), LAGRANGE_A1 * xi_neg1 * (y16 - xi)];
    let l7 = [LAGRANGE_B0 * xi_neg1 * (y2 - xi), LAGRANGE_B1 * xi_neg1 * (y2 - xi_wm1)];

    // Step 7: r_i(y), the polynomial of degree < k·t that f_i is on its roots, at y.
    let r = [
        horner(&ev, 50..=65, y),
        horner(&ev, 26..=49, y),
        horner(&ev, 2..=25, y),
        ev[66].mul_add(l2[0], ev[174] * l2[1]),
        horner(&ev, 138..=155, y),
        horner(&ev, 112..=137, y),
        horner(&ev, (67..=84).chain(101..=111), y),
        horner(&ev, 85..=100, y).mul_add(l6[0], horner(&ev, 175..=190, y) * l6[1]),
        horner(&ev, [0, 1].into_iter(), y).mul_add(l7[0], horner(&ev, [156, 169].into_iter(), y) * l7[1]),
        horner(&ev, (157..=168).chain(170..=173), y),
        q,
    ];

    // F = [f0] + sum_i q_i [f_i], E = (r_0 + sum_i q_i r_i) [1], J = q_0 [W], with q_0 = Z_{T_0}(y)
    // and q_i = alpha^i Z_{T_0}(y) / Z_{T_i}(y).
    let commitments = [F1, F2, F3, p4, p5, p6, p7, p8, p9, p10];
    let mut scalars = [Fr::ZERO; 14];
    let mut bases = [G1::INFINITY; 14];
    bases[0] = F0;
    scalars[0] = Fr::ONE;
    let mut alpha_pow = Fr::ONE;
    let mut e = r[0];
    for i in 0..10 {
        alpha_pow *= alpha;
        let quotient = alpha_pow * zt0 * inverses[i];
        e = quotient.mul_add(r[i + 1], e);
        bases[i + 1] = commitments[i];
        scalars[i + 1] = quotient;
    }
    bases[11] = G1::GENERATOR;
    scalars[11] = -e;
    bases[12] = w;
    scalars[12] = -zt0;
    bases[13] = wp;
    scalars[13] = y;

    // e(F - E - J + y [W'], [1]₂) == e([W'], [X]₂).
    let lhs = msm_unmerged(&bases, &scalars, advisor);
    if pairing.check(&lhs, &wp.neg()) { Ok(()) } else { Err(Error::Pairing) }
}
