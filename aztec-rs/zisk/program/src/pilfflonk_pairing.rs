//! The pilfflonk verifier's pairing check on ziskos's BN254 field arithmetic, for the key's two fixed
//! G2 points.
//!
//! The Miller loop takes the lines of the fixed points from the program's data (`zisk_pilfflonk_verifier::fixed`)
//! instead of computing and checking them. The final exponentiation is replaced by a check with a
//! witness from the host: `m = f^((p^6-1)(p^2+1))` lies in the cyclotomic subgroup `G` of order
//! `Φ12(p) = r·d`, and `f^((p^12-1)/r) = m^d` is one exactly when `m = c^λ` for a `c` in `G`, where
//! `λ = 6x + 2 + p - p² + p³` is a multiple of `r` coprime to `d`. So the program checks that the
//! witness `c` is in `G` (`c^(p^4)·c = c^(p^2)`, with `c` not zero) and that `m = c^λ`: whatever
//! `c` the host gives, `m^d = 1` follows, which is the final exponentiation's own acceptance.

use aztec_crypto::{Fq, G1};
use zisk_pilfflonk_verifier::PairingCheck;
use zisk_pilfflonk_verifier::fixed::{EXPONENT_NAF, LINES, LOOP_LENGTH, N_LINES};
use ziskos::zisklib::{
    compress_cyclo_bn254, conjugate_fp12_bn254, decompress_cyclo_bn254, frobenius1_fp12_bn254,
    frobenius2_fp12_bn254, frobenius3_fp12_bn254, inv_fp_bn254, inv_fp12_bn254, mul_fp_bn254,
    mul_fp12_bn254, neg_fp_bn254, scalar_mul_fp2_bn254, sparse_mul_fp12_bn254, square_cyclo_bn254,
    square_fp12_bn254,
};

/// The pairing check `e(p0, [1]₂) · e(p1, [X]₂) = 1`, with the host's witness for its final
/// exponentiation.
pub struct ZiskPairing {
    /// The witness `c` as the 48 limbs of an Fp12 element in ZisK's layout.
    pub witness: [u64; 48],
}

const ONE: [u64; 48] = {
    let mut one = [0u64; 48];
    one[0] = 1;
    one
};

/// `x' = -xp/yp` and `y' = 1/yp` of a point of G1, which the lines are evaluated at.
fn line_point(p: &G1) -> ([u64; 4], [u64; 4]) {
    let y_inverse = inv_fp_bn254(&p.y.to_canonical_limbs());
    let x_prime = mul_fp_bn254(&neg_fp_bn254(&p.x.to_canonical_limbs()), &y_inverse);
    (x_prime, y_inverse)
}

/// `f` times the line `1 + (λ·x' + ν·y'·v)·w`.
fn multiply_by_line(
    f: &[u64; 48],
    line: &[u64; 16],
    x_prime: &[u64; 4],
    y_prime: &[u64; 4],
) -> [u64; 48] {
    let (lambda, nu) = line.split_at(8);
    let mut evaluated = [0u64; 16];
    evaluated[..8].copy_from_slice(&scalar_mul_fp2_bn254(lambda.try_into().unwrap(), x_prime));
    evaluated[8..].copy_from_slice(&scalar_mul_fp2_bn254(nu.try_into().unwrap(), y_prime));
    sparse_mul_fp12_bn254(f, &evaluated)
}

/// The product of the Miller loops of `(p0, [1]₂)` and `(p1, [X]₂)`.
fn miller_loop(p0: &G1, p1: &G1) -> [u64; 48] {
    let points = [line_point(p0), line_point(p1)];
    let mut f = ONE;
    let mut k = 0;
    for &digit in LOOP_LENGTH.iter().skip(1) {
        f = square_fp12_bn254(&f);
        for (lines, (x, y)) in LINES.iter().zip(&points) {
            f = multiply_by_line(&f, &lines[k], x, y);
        }
        k += 1;
        if digit != 0 {
            for (lines, (x, y)) in LINES.iter().zip(&points) {
                f = multiply_by_line(&f, &lines[k], x, y);
            }
            k += 1;
        }
    }
    for _ in 0..2 {
        for (lines, (x, y)) in LINES.iter().zip(&points) {
            f = multiply_by_line(&f, &lines[k], x, y);
        }
        k += 1;
    }
    assert_eq!(k, N_LINES, "the Miller loop uses the table's lines");
    f
}

/// `c^(6x+2)` for `c` in the cyclotomic subgroup, whose inverse is its conjugate: the digits of the
/// exponent's non-adjacent form, least significant first, each power `c^(2^i)` by a compressed
/// squaring of the last.
fn exp_6x_2(c: &[u64; 48]) -> [u64; 48] {
    let mut compressed = compress_cyclo_bn254(c);
    let mut result: Option<[u64; 48]> = None;
    for (i, &digit) in EXPONENT_NAF.iter().enumerate() {
        if i > 0 {
            compressed = square_cyclo_bn254(&compressed);
        }
        if digit != 0 {
            let power = decompress_cyclo_bn254(&compressed);
            let factor = if digit > 0 { power } else { conjugate_fp12_bn254(&power) };
            result = Some(match result {
                Some(product) => mul_fp12_bn254(&product, &factor),
                None => factor,
            });
        }
    }
    result.expect("the exponent is not zero")
}

/// Whether the 256-bit values `a` is below `modulus`.
fn below(a: &[u64; 4], modulus: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] != modulus[i] {
            return a[i] < modulus[i];
        }
    }
    false
}

/// Whether `f^((p^12-1)/r)` is one, given the witness `c`.
fn final_exponentiation_is_one(f: &[u64; 48], c: &[u64; 48]) -> bool {
    // The witness is a non-zero element with canonical coordinates.
    let canonical =
        c.chunks_exact(4).all(|limbs| below(limbs.try_into().unwrap(), &Fq::MODULUS_LIMBS));
    if !canonical || c.iter().all(|limb| *limb == 0) {
        return false;
    }

    // m = f^((p^6-1)(p^2+1)).
    let easy = mul_fp12_bn254(&conjugate_fp12_bn254(f), &inv_fp12_bn254(f));
    let m = mul_fp12_bn254(&frobenius2_fp12_bn254(&easy), &easy);

    // c is in the cyclotomic subgroup: c^(p^4)·c = c^(p^2).
    let c_p2 = frobenius2_fp12_bn254(c);
    let c_p4 = frobenius2_fp12_bn254(&c_p2);
    if mul_fp12_bn254(&c_p4, c) != c_p2 {
        return false;
    }

    // m = c^λ, as c^(6x+2)·c^p·c^(p³) = m·c^(p²).
    let lhs = mul_fp12_bn254(
        &mul_fp12_bn254(&exp_6x_2(c), &frobenius1_fp12_bn254(c)),
        &frobenius3_fp12_bn254(c),
    );
    lhs == mul_fp12_bn254(&m, &c_p2)
}

impl PairingCheck for ZiskPairing {
    fn check(&self, p0: &G1, p1: &G1) -> bool {
        // The pairing of a point at infinity is one, and the other pair's is not: the verifier
        // never passes `p1 = -[W']` at infinity, and `p0` at infinity fails.
        if p0.is_infinity() || p1.is_infinity() {
            return false;
        }
        final_exponentiation_is_one(&miller_loop(p0, p1), &self.witness)
    }
}
