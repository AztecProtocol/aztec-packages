//! Ultra's relations, evaluated by the verifier at the sumcheck challenge, and their batching.
//!
//! Transcribed from the Solidity verifier (`barretenberg/sol/src/honk/Relations.sol`), whose
//! subrelation order is bb's: permutation, log-derivative lookup, arithmetic, delta range,
//! elliptic, memory (with its two ROM LogUp subrelations), non-native field, Poseidon2 external and
//! internal. Sources: `barretenberg/cpp/src/barretenberg/relations/*.hpp`.

use avm_sim_chonk::field::fr_hex;
use avm_sim_crypto::Fr;

use crate::flavor::Ent::{self, *};
use crate::flavor::{NUM_ALL, NUM_SUBRELATIONS};

/// bb `RelationParameters`: the members Ultra uses.
#[derive(Clone, Copy, Debug, Default)]
pub struct RelationParams {
    pub eta: Fr,
    pub eta_two: Fr,
    pub eta_three: Fr,
    /// The additive offset of the ROM LogUp fingerprints, a challenge of its own.
    pub rom_logup_gamma: Fr,
    pub beta: Fr,
    pub gamma: Fr,
    pub public_input_delta: Fr,
}

/// The claimed evaluations of all entities at the sumcheck challenge.
pub struct Row<'a>(pub &'a [Fr; NUM_ALL]);

impl Row<'_> {
    fn e(&self, e: Ent) -> Fr {
        self.0[e as usize]
    }
}

const NEG_HALF: Fr = fr_hex("0x183227397098d014dc2822db40c0ac2e9419f4243cdcb848a1f0fac9f8000000");
/// `-b` for Grumpkin's `y² = x³ - 17`, whose points the elliptic relation adds.
const GRUMPKIN_CURVE_B_PARAMETER_NEGATED: u64 = 17;
const LIMB_SIZE: Fr = Fr::from_canonical_limbs_const([0, 1 << 4, 0, 0]);
const SUBLIMB_SHIFT: u64 = 1 << 14;
const POSEIDON2_INTERNAL_MATRIX_DIAGONAL: [Fr; 4] = [
    fr_hex("0x10dc6e9c006ea38b04b1e03b4bd9490c0d03f98929ca1d7fb56821fd19d3b6e7"),
    fr_hex("0x0c28145b6a44df3e0149b3d0a30b3bb599df9756d4dd9b84a86b38cfb45a740b"),
    fr_hex("0x00544b8338791518b2c7645a50392798b21f75bb60e3596170067d00141cac15"),
    fr_hex("0x222c01175718386f2e2e82eb122789e352e105a3b8fa852613bc534433ee428b"),
];

fn c(v: u64) -> Fr {
    Fr::from_u64(v)
}

/// Every subrelation's value at `row`, each but the linearly dependent ones scaled by
/// `pow_partial` (the gate separator's evaluation), batched as `Σ_i alphas[i] · subrelation_i`
/// with `alphas[0] = 1` (bb `compute_full_relation_purported_value` for a flavor without ZK).
pub fn full_relation_value(
    row: &Row,
    p: &RelationParams,
    alphas: &[Fr; NUM_SUBRELATIONS],
    pow_partial: &Fr,
) -> Fr {
    let mut e = [Fr::ZERO; NUM_SUBRELATIONS];
    let d = *pow_partial;
    permutation(row, p, d, &mut e);
    lookup(row, p, d, &mut e);
    arithmetic(row, d, &mut e);
    delta_range(row, d, &mut e);
    elliptic(row, d, &mut e);
    memory(row, p, d, &mut e);
    rom_logup(row, p, d, &mut e);
    nnf(row, d, &mut e);
    poseidon2_external(row, d, &mut e);
    poseidon2_internal(row, d, &mut e);
    e.iter().zip(alphas).fold(Fr::ZERO, |acc, (v, a)| acc + *v * a)
}

fn permutation(r: &Row, p: &RelationParams, d: Fr, e: &mut [Fr]) {
    let term = |w: Ent, s: Ent| r.e(w) + r.e(s) * p.beta + p.gamma;
    let numerator = term(w_l, id_1) * term(w_r, id_2) * term(w_o, id_3) * term(w_4, id_4);
    let denominator =
        term(w_l, sigma_1) * term(w_r, sigma_2) * term(w_o, sigma_3) * term(w_4, sigma_4);
    e[0] = ((r.e(z_perm) + r.e(lagrange_first)) * numerator
        - (r.e(z_perm_shift) + r.e(lagrange_last) * p.public_input_delta) * denominator)
        * d;
    e[1] = r.e(lagrange_last) * r.e(z_perm_shift) * d;
    e[2] = r.e(lagrange_first) * r.e(z_perm) * d;
}

fn lookup(r: &Row, p: &RelationParams, d: Fr, e: &mut [Fr]) {
    let beta_sqr = p.beta * p.beta;
    let beta_cube = beta_sqr * p.beta;
    let table_term = r.e(table_1)
        + p.gamma
        + r.e(table_2) * p.beta
        + r.e(table_3) * beta_sqr
        + r.e(table_4) * beta_cube;
    let derived_entry_1 = r.e(w_l) + p.gamma + r.e(q_r) * r.e(w_l_shift);
    let derived_entry_2 = r.e(w_r) + r.e(q_m) * r.e(w_r_shift);
    let derived_entry_3 = r.e(w_o) + r.e(q_c) * r.e(w_o_shift);
    let lookup_term = derived_entry_1
        + derived_entry_2 * p.beta
        + derived_entry_3 * beta_sqr
        + r.e(q_o) * beta_cube;
    let lookup_inverse = r.e(lookup_inverses) * table_term;
    let table_inverse = r.e(lookup_inverses) * lookup_term;
    let read_tag = r.e(lookup_read_tags);
    let inverse_exists_xor = read_tag + r.e(q_lookup) - read_tag * r.e(q_lookup);
    e[3] = (lookup_term * table_term * r.e(lookup_inverses) - inverse_exists_xor) * d;
    // Linearly dependent: summed over the whole trace, so not scaled.
    e[4] = r.e(q_lookup) * lookup_inverse - r.e(lookup_read_counts) * table_inverse;
    e[5] = (read_tag * read_tag - read_tag) * d;
}

fn arithmetic(r: &Row, d: Fr, e: &mut [Fr]) {
    let q_arith_v = r.e(q_arith);
    let mut acc = (q_arith_v - c(3)) * (r.e(q_m) * r.e(w_r) * r.e(w_l)) * NEG_HALF;
    acc += r.e(q_l) * r.e(w_l)
        + r.e(q_r) * r.e(w_r)
        + r.e(q_o) * r.e(w_o)
        + r.e(q_4) * r.e(w_4)
        + r.e(q_c);
    acc += (q_arith_v - Fr::ONE) * r.e(w_4_shift);
    e[6] = acc * q_arith_v * d;
    e[7] = (r.e(w_l) + r.e(w_4) - r.e(w_l_shift) + r.e(q_m))
        * (q_arith_v - c(2))
        * (q_arith_v - Fr::ONE)
        * q_arith_v
        * d;
}

fn delta_range(r: &Row, d: Fr, e: &mut [Fr]) {
    let deltas =
        [r.e(w_r) - r.e(w_l), r.e(w_o) - r.e(w_r), r.e(w_4) - r.e(w_o), r.e(w_l_shift) - r.e(w_4)];
    let scale = r.e(q_delta_range) * d;
    for (i, delta) in deltas.into_iter().enumerate() {
        e[8 + i] = delta * (delta - Fr::ONE) * (delta - c(2)) * (delta - c(3)) * scale;
    }
}

fn elliptic(r: &Row, d: Fr, e: &mut [Fr]) {
    let x_1 = r.e(w_r);
    let y_1 = r.e(w_o);
    let x_2 = r.e(w_l_shift);
    let y_2 = r.e(w_4_shift);
    let y_3 = r.e(w_o_shift);
    let x_3 = r.e(w_r_shift);
    let q_sign = r.e(q_l);
    let q_is_double = r.e(q_m);
    let scale = d * r.e(q_elliptic);
    let x_diff = x_2 - x_1;
    let y1_sqr = y_1 * y_1;

    // Point addition: x and y coordinates.
    let y1y2 = y_1 * y_2 * q_sign;
    let x_add_identity = (x_3 + x_2 + x_1) * x_diff * x_diff - y_2 * y_2 - y1_sqr + y1y2 + y1y2;
    let y_add_identity = (y_1 + y_3) * x_diff + (x_3 - x_1) * (y_2 * q_sign - y_1);
    let not_double = Fr::ONE - q_is_double;
    e[12] = x_add_identity * scale * not_double;
    e[13] = y_add_identity * scale * not_double;

    // Point doubling, with `x³ = y² + 17` lowering the degree.
    let x_pow_4 = (y1_sqr + c(GRUMPKIN_CURVE_B_PARAMETER_NEGATED)) * x_1;
    let y1_sqr_mul_4 = y1_sqr.double().double();
    let x_double_identity = (x_3 + x_1 + x_1) * y1_sqr_mul_4 - x_pow_4 * c(9);
    let x1_sqr_mul_3 = (x_1 + x_1 + x_1) * x_1;
    let y_double_identity = x1_sqr_mul_3 * (x_1 - x_3) - (y_1 + y_1) * (y_1 + y_3);
    e[12] += x_double_identity * scale * q_is_double;
    e[13] += y_double_identity * scale * q_is_double;
}

fn memory(r: &Row, p: &RelationParams, d: Fr, e: &mut [Fr]) {
    let scale = r.e(q_memory) * d;

    // qc + w1·η + w2·η² + w3·η³ - w4: a RAM or ROM record's consistency.
    let partial_record_check =
        r.e(w_o) * p.eta_three + r.e(w_r) * p.eta_two + r.e(w_l) * p.eta + r.e(q_c);
    let memory_record_check = partial_record_check - r.e(w_4);

    // ROM consistency of the sorted records.
    let index_delta = r.e(w_l_shift) - r.e(w_l);
    let record_delta = r.e(w_4_shift) - r.e(w_4);
    let index_is_monotonically_increasing = index_delta * (index_delta - Fr::ONE);
    let adjacent_values_match_if_adjacent_indices_match = (Fr::ONE - index_delta) * record_delta;
    let q_l_q_r = r.e(q_l) * r.e(q_r);
    e[15] = adjacent_values_match_if_adjacent_indices_match * q_l_q_r * scale;
    e[16] = index_is_monotonically_increasing * q_l_q_r * scale;
    let rom_consistency_check_identity = memory_record_check * q_l_q_r;

    // RAM consistency: the access type is boolean, and a read of the same index keeps the value.
    let access_type = r.e(w_4) - partial_record_check;
    let access_check = access_type * (access_type - Fr::ONE);
    let next_gate_access_type = r.e(w_4_shift)
        - (r.e(w_o_shift) * p.eta_three + r.e(w_r_shift) * p.eta_two + r.e(w_l_shift) * p.eta);
    let value_delta = r.e(w_o_shift) - r.e(w_o);
    let adjacent_values_match_if_adjacent_indices_match_and_next_access_is_a_read_operation =
        (Fr::ONE - index_delta) * value_delta * (Fr::ONE - next_gate_access_type);
    let next_gate_access_type_is_boolean =
        next_gate_access_type * next_gate_access_type - next_gate_access_type;
    let q_o_scaled = r.e(q_o) * scale;
    e[17] = adjacent_values_match_if_adjacent_indices_match_and_next_access_is_a_read_operation
        * q_o_scaled;
    e[18] = index_is_monotonically_increasing * q_o_scaled;
    e[19] = next_gate_access_type_is_boolean * q_o_scaled;
    let ram_consistency_check_identity = access_check * r.e(q_o);

    // RAM timestamps: increasing for the same index.
    let timestamp_delta = r.e(w_r_shift) - r.e(w_r);
    let ram_timestamp_check_identity = (Fr::ONE - index_delta) * timestamp_delta - r.e(w_o);

    let memory_identity = rom_consistency_check_identity
        + ram_timestamp_check_identity * (r.e(q_4) * r.e(q_l))
        + memory_record_check * (r.e(q_m) * r.e(q_l))
        + ram_consistency_check_identity;
    e[14] = memory_identity * scale;
}

/// The memory relation's ROM LogUp subrelations: on rows `(index, value, multiplicity, inverse)`,
/// `q_r·(1 - q_l)` marks a table entry and `q_4·(1 - q_l)` a read.
fn rom_logup(r: &Row, p: &RelationParams, d: Fr, e: &mut [Fr]) {
    let q_logup_table = r.e(q_r) * (Fr::ONE - r.e(q_l));
    let q_logup_read = r.e(q_4) * (Fr::ONE - r.e(q_l));
    let denominator = p.rom_logup_gamma + r.e(w_l) + r.e(w_r) * p.eta + r.e(q_c) * p.eta_two;
    e[20] =
        (q_logup_table + q_logup_read) * (r.e(w_4) * denominator - Fr::ONE) * (r.e(q_memory) * d);
    // Linearly dependent: summed over the whole trace, so not scaled.
    e[21] = (q_logup_read - q_logup_table * r.e(w_o)) * r.e(w_4) * r.e(q_memory);
}

fn nnf(r: &Row, d: Fr, e: &mut [Fr]) {
    let limb_subproduct = r.e(w_l) * r.e(w_r_shift) + r.e(w_l_shift) * r.e(w_r);
    let gate_2 = ((r.e(w_l) * r.e(w_4) + r.e(w_r) * r.e(w_o) - r.e(w_o_shift)) * LIMB_SIZE
        - r.e(w_4_shift)
        + limb_subproduct)
        * r.e(q_4);
    let limb_subproduct = limb_subproduct * LIMB_SIZE + r.e(w_l_shift) * r.e(w_r_shift);
    let gate_1 = (limb_subproduct - (r.e(w_o) + r.e(w_4))) * r.e(q_o);
    let gate_3 = (limb_subproduct + r.e(w_4) - (r.e(w_o_shift) + r.e(w_4_shift))) * r.e(q_m);
    let non_native_field_identity = (gate_1 + gate_2 + gate_3) * r.e(q_r);

    let shift = c(SUBLIMB_SHIFT);
    let accumulate = |limbs: [Ent; 5]| {
        limbs[1..].iter().fold(r.e(limbs[0]), |acc, limb| acc * shift + r.e(*limb))
    };
    let limb_accumulator_1 =
        (accumulate([w_r_shift, w_l_shift, w_o, w_r, w_l]) - r.e(w_4)) * r.e(q_4);
    let limb_accumulator_2 =
        (accumulate([w_o_shift, w_r_shift, w_l_shift, w_4, w_o]) - r.e(w_4_shift)) * r.e(q_m);
    let limb_accumulator_identity = (limb_accumulator_1 + limb_accumulator_2) * r.e(q_o);

    e[22] = (non_native_field_identity + limb_accumulator_identity) * (r.e(q_nnf) * d);
}

fn pow5(x: Fr) -> Fr {
    let x2 = x * x;
    x2 * x2 * x
}

fn poseidon2_external(r: &Row, d: Fr, e: &mut [Fr]) {
    let u1 = pow5(r.e(w_l) + r.e(q_l));
    let u2 = pow5(r.e(w_r) + r.e(q_r));
    let u3 = pow5(r.e(w_o) + r.e(q_o));
    let u4 = pow5(r.e(w_4) + r.e(q_4));
    // v = M_E · u with 14 additions.
    let t0 = u1 + u2;
    let t1 = u3 + u4;
    let t2 = u2 + u2 + t1;
    let t3 = u4 + u4 + t0;
    let v4 = (t1 + t1).double() + t3;
    let v2 = (t0 + t0).double() + t2;
    let v1 = t3 + v2;
    let v3 = t2 + v4;
    let scale = r.e(q_poseidon2_external) * d;
    for (i, (v, next)) in
        [(v1, w_l_shift), (v2, w_r_shift), (v3, w_o_shift), (v4, w_4_shift)].into_iter().enumerate()
    {
        e[23 + i] = scale * (v - r.e(next));
    }
}

fn poseidon2_internal(r: &Row, d: Fr, e: &mut [Fr]) {
    let u = [pow5(r.e(w_l) + r.e(q_l)), r.e(w_r), r.e(w_o), r.e(w_4)];
    let u_sum = u[0] + u[1] + u[2] + u[3];
    let scale = r.e(q_poseidon2_internal) * d;
    for (i, next) in [w_l_shift, w_r_shift, w_o_shift, w_4_shift].into_iter().enumerate() {
        let v = u[i] * POSEIDON2_INTERNAL_MATRIX_DIAGONAL[i] + u_sum;
        e[27 + i] = scale * (v - r.e(next));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants() {
        assert_eq!(NEG_HALF.double(), -Fr::ONE);
        assert_eq!(LIMB_SIZE, Fr::from_u128(1 << 68));
    }

    #[test]
    fn the_zero_row_satisfies_every_relation() {
        let row = [Fr::ZERO; NUM_ALL];
        let p = RelationParams { beta: c(2), gamma: c(3), ..Default::default() };
        let alphas = core::array::from_fn(|i| c(i as u64 + 1));
        assert_eq!(full_relation_value(&Row(&row), &p, &alphas, &c(5)), Fr::ZERO);
    }
}
