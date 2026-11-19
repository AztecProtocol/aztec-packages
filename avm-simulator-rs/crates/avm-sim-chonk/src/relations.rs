//! MegaZK's relations, evaluated by the verifier at the sumcheck challenge.
//!
//! From bb-ref `src/honk/relations.rs` (and `src/honk/quad_params.rs`), the relations of MegaZK
//! only, in bb's verifier operation order (the non-`IsProverAccumulator` branches). Sources:
//! `relations/*.hpp`.
#![allow(clippy::clone_on_copy, clippy::op_ref, clippy::needless_range_loop)]

use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::Advisor;

use crate::field::{FieldLike, fr_hex};
use crate::flavor::{BUS_SPECS, Ent, Layout, Rel};
use Ent::*;

/// bb `RelationParameters` (only the members used by the flavors verified here).
#[derive(Clone, Debug, Default)]
pub struct RelationParams<T> {
    pub beta: T,
    pub gamma: T,
    pub public_input_delta: T,
    pub beta_sqr: T,
    pub beta_cube: T,
    pub beta_quartic: T,
    /// ECCVM set relation: the inverse of the product the four inactive-row wNAF terms contribute.
    pub eccvm_set_permutation_delta: T,
    /// Translator: `x` as four 68-bit limbs plus the native value.
    pub evaluation_input_x: [T; 5],
    /// Translator: `v, v², v³, v⁴`, each as four 68-bit limbs plus the native value.
    pub batching_challenge_v: [[T; 5]; 4],
    /// Translator: the claimed accumulation result as four 68-bit limbs.
    pub accumulated_result: [T; 4],
}

/// One row of claimed evaluations, indexed by entity.
pub struct Row<'a, T> {
    pub vals: &'a [T],
    pub layout: &'a Layout,
}

impl<T> Row<'_, T> {
    pub fn e(&self, e: Ent) -> &T {
        &self.vals[self.layout.idx(e)]
    }
    /// The shift of a to-be-shifted entity.
    pub fn s(&self, e: Ent) -> &T {
        &self.vals[self.layout.shift_idx(e)]
    }
}

/// The constants MegaZK's relations use beyond the relation parameters.
pub struct HonkConstants {
    pub quad: QuadParams,
}

impl HonkConstants {
    pub fn new(advisor: &dyn Advisor) -> HonkConstants {
        HonkConstants { quad: quad_params(advisor) }
    }
}

impl Rel {
    /// `acc[j] += subrelation_j(row) * scaling` (linearly dependent subrelations ignore `scaling`).
    pub fn accumulate(
        self,
        acc: &mut [Fr],
        r: &Row<Fr>,
        p: &RelationParams<Fr>,
        scaling: &Fr,
        k: &HonkConstants,
    ) {
        match self {
            Rel::Permutation => permutation(acc, r, p, scaling),
            Rel::Arithmetic => arithmetic(acc, r, scaling),
            Rel::DeltaRange => delta_range(acc, r, scaling),
            Rel::BilinearBatchedEq => bilinear_batched_eq(acc, r, scaling),
            Rel::EccOpQueue => ecc_op_queue(acc, r, scaling),
            Rel::MegaEccOpBoundary => mega_ecc_op_boundary(acc, r, scaling),
            Rel::Bus(b) => bus_lookup(b, acc, r, p, scaling),
            Rel::Poseidon2External => poseidon2_external(acc, r, scaling),
            Rel::Poseidon2InitialExternal => poseidon2_initial_external(acc, r, scaling),
            Rel::Poseidon2QuadInternal => poseidon2_quad_internal(acc, r, scaling, &k.quad),
            Rel::Poseidon2QuadInternalTerminal => {
                poseidon2_quad_internal_terminal(acc, r, scaling, &k.quad)
            }
            Rel::Poseidon2TransitionEntry => poseidon2_transition_entry(acc, r, scaling, &k.quad),
        }
    }
}

fn c<T: FieldLike>(v: u64) -> T {
    T::from_u64(v)
}

/// A scalar-field constant in the relation's field type.
fn k<T: FieldLike + From<Fr>>(v: Fr) -> T {
    T::from(v)
}

/// `1/2` and `-1/2` in the scalar field: `(r + 1) / 2` and `(r - 1) / 2`.
const HALF: Fr = fr_hex("0x183227397098d014dc2822db40c0ac2e9419f4243cdcb848a1f0fac9f8000001");
const NEG_HALF: Fr = fr_hex("0x183227397098d014dc2822db40c0ac2e9419f4243cdcb848a1f0fac9f8000000");

// relations/permutation_relation.hpp
fn permutation<T: FieldLike>(acc: &mut [T], r: &Row<T>, p: &RelationParams<T>, scaling: &T) {
    let w1pg = r.e(w_l).clone() + &p.gamma;
    let w2pg = r.e(w_r).clone() + &p.gamma;
    let w3pg = r.e(w_o).clone() + &p.gamma;
    let w4pg = r.e(w_4).clone() + &p.gamma;
    let mut t1 = r.e(id_1).clone() * &p.beta;
    t1 += &w1pg;
    t1 *= scaling;
    let mut t2 = r.e(id_2).clone() * &p.beta;
    t2 += &w2pg;
    let mut t3 = r.e(id_3).clone() * &p.beta;
    t3 += &w3pg;
    let mut t4 = r.e(id_4).clone() * &p.beta;
    t4 += &w4pg;
    let mut t5 = r.e(sigma_1).clone() * &p.beta;
    t5 += &w1pg;
    t5 *= scaling;
    let mut t6 = r.e(sigma_2).clone() * &p.beta;
    t6 += &w2pg;
    let mut t7 = r.e(sigma_3).clone() * &p.beta;
    t7 += &w3pg;
    let mut t8 = r.e(sigma_4).clone() * &p.beta;
    t8 += &w4pg;
    let numerator = t1 * &t2 * &t3 * &t4;
    let denominator = t5 * &t6 * &t7 * &t8;

    let mut public_input_term = r.e(lagrange_last).clone() * &p.public_input_delta;
    public_input_term += r.s(z_perm);
    acc[0] += &((r.e(z_perm).clone() + r.e(lagrange_first)) * &numerator
        - public_input_term * &denominator);
    acc[1] += &((r.e(lagrange_last).clone() * r.s(z_perm)) * scaling);
    acc[2] += &((r.e(lagrange_first).clone() * r.e(z_perm)) * scaling);
}

// relations/ultra_arithmetic_relation.hpp
fn arithmetic<T: FieldLike + From<Fr>>(acc: &mut [T], r: &Row<T>, scaling: &T) {
    let neg_half = k::<T>(NEG_HALF);
    let q_arith_sub_1 = r.e(q_arith).clone() - &c(1);
    let scaled_q_arith = r.e(q_arith).clone() * scaling;
    let tmp0 =
        (r.e(w_r).clone() * r.e(w_l) * &neg_half) * &((r.e(q_arith).clone() - &c(3)) * r.e(q_m));
    let mut tmp1 = (r.e(q_l).clone() * r.e(w_l))
        + &(r.e(q_r).clone() * r.e(w_r))
        + &(r.e(q_o).clone() * r.e(w_o))
        + &(r.e(q_4).clone() * r.e(w_4))
        + r.e(q_c);
    tmp1 += &(q_arith_sub_1.clone() * r.s(w_4));
    acc[0] += &((tmp0 + &tmp1) * &scaled_q_arith);

    let tmp_0 = r.e(w_l).clone() + r.e(w_4) - r.s(w_l) + r.e(q_m);
    let tmp_1 = tmp_0 * &(r.e(q_arith).clone() - &c(2));
    let tmp_2 = q_arith_sub_1 * &scaled_q_arith;
    acc[1] += &(tmp_1 * &tmp_2);
}

// relations/delta_range_constraint_relation.hpp
fn delta_range<T: FieldLike>(acc: &mut [T], r: &Row<T>, scaling: &T) {
    let qs = r.e(q_delta_range).clone() * scaling;
    let deltas = [
        r.e(w_r).clone() - r.e(w_l),
        r.e(w_o).clone() - r.e(w_r),
        r.e(w_4).clone() - r.e(w_o),
        r.s(w_l).clone() - r.e(w_4),
    ];
    for (i, d) in deltas.iter().enumerate() {
        // T = (D - 3) * D;  T * (T + 2) == D(D-1)(D-2)(D-3)
        let mut tmp = (d.clone() - &c(3)) * d;
        tmp *= &(tmp.clone() + &c(2));
        tmp *= &qs;
        acc[i] += &tmp;
    }
}

fn sbox<T: FieldLike>(x: T) -> T {
    let mut t = x.sqr();
    t = t.sqr();
    t * &x
}

// relations/poseidon2_external_relation.hpp
fn poseidon2_external<T: FieldLike>(acc: &mut [T], r: &Row<T>, scaling: &T) {
    let u1 = sbox(r.e(w_l).clone() + r.e(q_l));
    let u2 = sbox(r.e(w_r).clone() + r.e(q_r));
    let u3 = sbox(r.e(w_o).clone() + r.e(q_o));
    let u4 = sbox(r.e(w_4).clone() + r.e(q_4));
    let t0 = u1.clone() + &u2;
    let t1 = u3.clone() + &u4;
    let mut t2 = u2.clone() + &u2;
    t2 += &t1;
    let mut t3 = u4.clone() + &u4;
    t3 += &t0;
    let mut v4 = t1.clone() + &t1;
    v4 += &v4.clone();
    v4 += &t3;
    let mut v2 = t0.clone() + &t0;
    v2 += &v2.clone();
    v2 += &t2;
    let v1 = t3 + &v2;
    let v3 = t2 + &v4;
    let q_pos_by_scaling = r.e(q_poseidon2_external).clone() * scaling;
    acc[0] += &(q_pos_by_scaling.clone() * &(v1 - r.s(w_l)));
    acc[1] += &(q_pos_by_scaling.clone() * &(v2 - r.s(w_r)));
    acc[2] += &(q_pos_by_scaling.clone() * &(v3 - r.s(w_o)));
    acc[3] += &(q_pos_by_scaling * &(v4 - r.s(w_4)));
}

/// bb `bilinear_or_batched_eq_check_relation.hpp`: `q_bilinear_batched_eq` selects the bilinear
/// gate (1) or two independent linear equalities (2).
fn bilinear_batched_eq<T: FieldLike + From<Fr>>(acc: &mut [T], r: &Row<T>, scaling: &T) {
    let q_cp = r.e(q_bilinear_batched_eq);
    let (w1, w2, w3, w4) = (r.e(w_l), r.e(w_r), r.e(w_o), r.e(w_4));
    let two_minus_q_cp = -q_cp.clone() + c::<T>(2);
    let q_cp_minus_1 = q_cp.clone() - c::<T>(1);
    let bilinear_gate = q_cp.clone() * &two_minus_q_cp;
    let batched_eq_gate = q_cp.clone() * &q_cp_minus_1 * &k::<T>(HALF);
    let scaled_bilinear_gate = bilinear_gate * scaling;
    let scaled_batched_eq_gate = batched_eq_gate * scaling;
    let products = r.e(q_m).clone() * w1 * w2 + r.e(q_5).clone() * w1 * w3;
    let linears = r.e(q_l).clone() * w1
        + r.e(q_r).clone() * w2
        + r.e(q_o).clone() * w3
        + r.e(q_4).clone() * w4
        + r.e(q_c);
    let bilinear = products + &linears;
    let batched_eq_half_1 = r.e(q_l).clone() * w1 + r.e(q_r).clone() * w2 + r.e(q_c);
    acc[0] +=
        scaled_bilinear_gate * &bilinear + scaled_batched_eq_gate.clone() * &batched_eq_half_1;
    let batched_eq_half_2 = r.e(q_o).clone() * w3 + r.e(q_4).clone() * w4 + r.e(q_m);
    acc[1] += scaled_batched_eq_gate * &batched_eq_half_2;
}

/// bb `ecc_op_queue_relation.hpp`: the op wires copy the shifted wires on the ecc-op rows and
/// vanish elsewhere.
fn ecc_op_queue<T: FieldLike>(acc: &mut [T], r: &Row<T>, scaling: &T) {
    let lagrange_by_scaling = r.e(lagrange_ecc_op).clone() * scaling;
    let complement_by_scaling = -lagrange_by_scaling.clone() + scaling;
    let op = [ecc_op_wire_1, ecc_op_wire_2, ecc_op_wire_3, ecc_op_wire_4];
    let wires = [w_l, w_r, w_o, w_4];
    for i in 0..4 {
        let mut tmp = r.e(op[i]).clone() - r.s(wires[i]);
        tmp *= &lagrange_by_scaling;
        acc[i] += tmp;
    }
    for i in 0..4 {
        acc[4 + i] += r.e(op[i]).clone() * &complement_by_scaling;
    }
}

/// bb `MegaEccOpBoundaryRelation`: the op wires vanish on the offset rows (applied with the `L` factor).
fn mega_ecc_op_boundary<T: FieldLike>(acc: &mut [T], r: &Row<T>, scaling: &T) {
    for (i, e) in [ecc_op_wire_1, ecc_op_wire_2, ecc_op_wire_3, ecc_op_wire_4].iter().enumerate() {
        acc[i] += r.e(*e).clone() * scaling;
    }
}

/// bb `databus_lookup_relation.hpp` for one bus column.
fn bus_lookup<T: FieldLike>(
    bus: usize,
    acc: &mut [T],
    r: &Row<T>,
    p: &RelationParams<T>,
    scaling: &T,
) {
    let b = &BUS_SPECS[bus];
    let inverses = r.e(b.inverses);
    let read_counts = r.e(b.read_counts);
    let lookup_term = r.e(w_r).clone() * &p.beta + r.e(w_l) + &p.gamma;
    let table_term = r.e(databus_id).clone() * &p.beta + r.e(b.value) + &p.gamma;
    let read_selector = r.e(q_busread).clone() * r.e(b.selector);
    let common = lookup_term.clone() * &table_term * inverses - c::<T>(1);
    acc[0] += (common.clone() * &read_selector) * scaling;
    acc[1] += (common * read_counts) * scaling;
    let mut tmp = read_selector * &table_term;
    tmp -= read_counts.clone() * &lookup_term;
    tmp *= inverses;
    acc[2] += tmp;
    let indicator = r.e(b.indicator);
    acc[3] += (read_counts.clone() - indicator.clone() * read_counts) * scaling;
    // The column holds nothing outside its declared support.
    let value = r.e(b.value);
    acc[4] += (value.clone() - indicator.clone() * value) * scaling;
}

/// bb `poseidon2_initial_external_relation.hpp`: the next row holds `M_E · (w_l, w_r, w_o, w_4)`.
fn poseidon2_initial_external<T: FieldLike>(acc: &mut [T], r: &Row<T>, scaling: &T) {
    let (x0, x1, x2, x3) = (r.e(w_l), r.e(w_r), r.e(w_o), r.e(w_4));
    let q_by_scaling = r.e(q_poseidon2_external_initial).clone() * scaling;
    let t0 = x0.clone() + x1;
    let t1 = x2.clone() + x3;
    let t2 = x1.clone() + x1 + &t1;
    let t3 = x3.clone() + x3 + &t0;
    let mut y3 = t1.clone() + &t1;
    y3 = y3.clone() + &y3 + &t3;
    let mut y1 = t0.clone() + &t0;
    y1 = y1.clone() + &y1 + &t2;
    let y0 = t3 + &y1;
    let y2 = t2 + &y3;
    acc[0] += q_by_scaling.clone() * (y0 - r.s(w_l));
    acc[1] += q_by_scaling.clone() * (y1 - r.s(w_r));
    acc[2] += q_by_scaling.clone() * (y2 - r.s(w_o));
    acc[3] += q_by_scaling * (y3 - r.s(w_4));
}

fn pow5<T: FieldLike>(x: T) -> T {
    x.pow5()
}

/// bb `poseidon2_quad_internal_relation.hpp`: four internal rounds per row, linked to the next
/// compressed row through the forward Vandermonde encoding of the hidden lanes.
fn poseidon2_quad_internal<T: FieldLike + From<Fr>>(
    acc: &mut [T],
    r: &Row<T>,
    scaling: &T,
    qp: &QuadParams,
) {
    let (wl, wr, wo, w4) = (r.e(w_l), r.e(w_r), r.e(w_o), r.e(w_4));
    let (wl_s, wr_s, wo_s, w4_s) = (r.s(w_l), r.s(w_r), r.s(w_o), r.s(w_4));
    let d1 = k::<T>(qp.d1);
    let u_0 = pow5(wl.clone() + r.e(q_l));
    let u_1 = pow5(wr.clone() + r.e(q_r));
    let u_2 = pow5(wo.clone() + r.e(q_o));
    let u_3 = pow5(w4.clone() + r.e(q_4));
    let u_0_next = pow5(wl_s.clone() + r.e(q_m));
    let u_1_next = pow5(wr_s.clone() + r.e(q_c));
    let u_2_next = pow5(wo_s.clone() + r.e(q_5));
    let u_0_next_d1 = u_0_next.clone() * &d1;
    let cf0 = &qp.closed_form[0];
    let [l0, l1, l2] = &qp.forward_vandermonde_lhs;
    let wires = |row: &[Fr; 7]| {
        wr.clone() * &k::<T>(row[0]) + wo.clone() * &k::<T>(row[1]) + w4.clone() * &k::<T>(row[2])
    };
    let us = |row: &[Fr; 7]| {
        u_0.clone() * &k::<T>(row[3])
            + u_1.clone() * &k::<T>(row[4])
            + u_2.clone() * &k::<T>(row[5])
            + u_3.clone() * &k::<T>(row[6])
    };
    let wp0_full = wires(cf0) - wl_s;
    let wp1_full = wires(l0) - wr_s;
    let wp2_full = wires(l1) - wo_s + wr_s + wr_s;
    let wp3_full = wires(l2) - w4_s + wo_s + wr_s.clone() * &k::<T>(qp.sigma_plus_2);
    let q_times_scaling = r.e(q_poseidon2_quad_internal).clone() * scaling;
    let a0_body = us(cf0) + &wp0_full;
    acc[0] += q_times_scaling.clone() * &a0_body;
    let a1_body = us(l0) + &u_0_next_d1 + &wp1_full;
    acc[1] += q_times_scaling.clone() * &a1_body;
    let a2_body = us(l1) - (u_0_next_d1.clone() + &u_0_next_d1)
        + (u_0_next.clone() + &u_0_next + &u_0_next)
        + u_1_next.clone() * &d1
        + &wp2_full;
    acc[2] += q_times_scaling.clone() * &a2_body;
    let a3_body = us(l2) - u_0_next * &k::<T>(qp.b3_u0_coef) - u_1_next * &k::<T>(qp.d1_minus_3)
        + u_2_next * &d1
        + &wp3_full;
    acc[3] += q_times_scaling * &a3_body;
}

/// bb `poseidon2_quad_internal_terminal_relation.hpp`: the last compressed row; the successor is
/// standard-encoded.
fn poseidon2_quad_internal_terminal<T: FieldLike + From<Fr>>(
    acc: &mut [T],
    r: &Row<T>,
    scaling: &T,
    qp: &QuadParams,
) {
    let (wl, wr, wo, w4) = (r.e(w_l), r.e(w_r), r.e(w_o), r.e(w_4));
    let u_0 = pow5(wl.clone() + r.e(q_l));
    let u_1 = pow5(wr.clone() + r.e(q_r));
    let u_2 = pow5(wo.clone() + r.e(q_o));
    let u_3 = pow5(w4.clone() + r.e(q_4));
    let cf = &qp.closed_form;
    let shifts = [r.s(w_l), r.s(w_r), r.s(w_o), r.s(w_4)];
    // bb's order: all wire terms, the selector scaling, all bodies, then the accumulations
    let wps: [T; 4] = core::array::from_fn(|j| {
        wr.clone() * &k::<T>(cf[j][0])
            + wo.clone() * &k::<T>(cf[j][1])
            + w4.clone() * &k::<T>(cf[j][2])
            - shifts[j]
    });
    let q_by_scaling = r.e(q_poseidon2_quad_internal_terminal).clone() * scaling;
    let bodies: [T; 4] = core::array::from_fn(|j| {
        let u3_term = if j == 0 { u_3.clone() * &k::<T>(cf[0][6]) } else { u_3.clone() };
        u_0.clone() * &k::<T>(cf[j][3])
            + u_1.clone() * &k::<T>(cf[j][4])
            + u_2.clone() * &k::<T>(cf[j][5])
            + u3_term
            + &wps[j]
    });
    for j in 0..4 {
        acc[j] += q_by_scaling.clone() * &bodies[j];
    }
}

/// bb `poseidon2_transition_entry_relation.hpp`: standard-encoded row followed by the first
/// compressed row.
fn poseidon2_transition_entry<T: FieldLike + From<Fr>>(
    acc: &mut [T],
    r: &Row<T>,
    scaling: &T,
    qp: &QuadParams,
) {
    let (wl, wr, wo, w4) = (r.e(w_l), r.e(w_r), r.e(w_o), r.e(w_4));
    let (wr_s, wo_s, w4_s) = (r.s(w_r), r.s(w_o), r.s(w_4));
    let d1 = k::<T>(qp.d1);
    let u_0 = pow5(wl.clone() + r.e(q_l));
    let u_1 = pow5(wr_s.clone() + r.e(q_r));
    let u_2 = pow5(wo_s.clone() + r.e(q_o));
    let q_by_scaling = r.e(q_poseidon2_transition_entry).clone() * scaling;
    let wp_0 = wr.clone() + wo + w4 - wr_s;
    let wp_1 = wr.clone() * &k::<T>(qp.a_one[0])
        + wo.clone() * &k::<T>(qp.a_one[1])
        + w4.clone() * &k::<T>(qp.a_one[2])
        - wo_s;
    let wp_2 = wr.clone() * &k::<T>(qp.a2_one[0])
        + wo.clone() * &k::<T>(qp.a2_one[1])
        + w4.clone() * &k::<T>(qp.a2_one[2])
        - w4_s;
    let a0_body = u_0.clone() * &d1 + &wp_0;
    acc[0] += q_by_scaling.clone() * &a0_body;
    let a1_body = u_1.clone() * &d1 + u_0.clone() * &c::<T>(3) + &wp_1;
    acc[1] += q_by_scaling.clone() * &a1_body;
    let a2_body = u_2 * &d1 + u_1 * &c::<T>(3) + u_0 * &k::<T>(qp.sum_a_one) + &wp_2;
    acc[2] += q_by_scaling * &a2_body;
}

/// bb `crypto/poseidon2/poseidon2_params.hpp`: the internal matrix diagonal minus one.
const INTERNAL_MATRIX_DIAGONAL_MINUS_ONE: [Fr; 4] = [
    fr_hex("0x10dc6e9c006ea38b04b1e03b4bd9490c0d03f98929ca1d7fb56821fd19d3b6e7"),
    fr_hex("0x0c28145b6a44df3e0149b3d0a30b3bb599df9756d4dd9b84a86b38cfb45a740b"),
    fr_hex("0x00544b8338791518b2c7645a50392798b21f75bb60e3596170067d00141cac15"),
    fr_hex("0x222c01175718386f2e2e82eb122789e352e105a3b8fa852613bc534433ee428b"),
];

/// Coefficients on the inputs `(w_r, w_o, w_4, u_0, u_1, u_2, u_3)` of one linear form.
pub type QuadRow = [Fr; 7];

/// Derived constants of the K=4 compressed Poseidon2 internal-round encoding (bb
/// `crypto/poseidon2/poseidon2_quad_params.hpp`), all computed from the internal matrix diagonal
/// `D_i`; see bb's `stdlib/hash/poseidon2/README.md` for the derivation.
pub struct QuadParams {
    pub d1: Fr,
    pub sigma: Fr,
    pub sigma_plus_2: Fr,
    pub b3_u0_coef: Fr,
    pub d1_minus_3: Fr,
    pub a_one: [Fr; 3],
    pub a2_one: [Fr; 3],
    pub sum_a_one: Fr,
    /// `closed_form[j]`: the state element `j` after four internal rounds.
    pub closed_form: [QuadRow; 4],
    /// `forward_vandermonde_lhs[k]`: `Σ_j D_{j+1}^k · out_j` over the hidden lanes `j = 1..3`.
    pub forward_vandermonde_lhs: [QuadRow; 3],
}

type Mat = [[Fr; 3]; 3];
type Vec3 = [Fr; 3];

fn mat_mul(a: &Mat, b: &Mat) -> Mat {
    let mut r = [[Fr::ZERO; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            for k in 0..3 {
                r[i][j] += a[i][k] * b[k][j];
            }
        }
    }
    r
}

fn mat_vec(a: &Mat, v: &Vec3) -> Vec3 {
    let mut r = [Fr::ZERO; 3];
    for i in 0..3 {
        for k in 0..3 {
            r[i] += a[i][k] * v[k];
        }
    }
    r
}

fn vec_mat(v: &Vec3, a: &Mat) -> Vec3 {
    let mut r = [Fr::ZERO; 3];
    for j in 0..3 {
        for k in 0..3 {
            r[j] += v[k] * a[k][j];
        }
    }
    r
}

pub fn quad_params(advisor: &dyn Advisor) -> QuadParams {
    let d = INTERNAL_MATRIX_DIAGONAL_MINUS_ONE.map(|h| Fr::ONE + h);
    let (d1, d2, d3, d4) = (d[0], d[1], d[2], d[3]);
    let sigma = d2 + d3 + d4;
    let f = Fr::from_u64;
    let inv_denom_1 = ((d2 - d3) * (d2 - d4)).invert(advisor);
    let inv_denom_2 = (-(d2 - d3) * (d3 - d4)).invert(advisor);
    let inv_denom_3 = (-(d2 - d4) * -(d3 - d4)).invert(advisor);
    let vinv: Mat = [
        [d3 * d4 * inv_denom_1, -(d3 + d4) * inv_denom_1, inv_denom_1],
        [d2 * d4 * inv_denom_2, -(d2 + d4) * inv_denom_2, inv_denom_2],
        [d2 * d3 * inv_denom_3, -(d2 + d3) * inv_denom_3, inv_denom_3],
    ];
    let ones = [Fr::ONE; 3];
    let a: Mat = [[d2, f(1), f(1)], [f(1), d3, f(1)], [f(1), f(1), d4]];
    let a2 = mat_mul(&a, &a);
    let a3 = mat_mul(&a2, &a);
    let a4 = mat_mul(&a3, &a);
    let a_one = mat_vec(&a, &ones);
    let a2_one = mat_vec(&a2, &ones);
    let a3_one = mat_vec(&a3, &ones);
    let m = mat_mul(&a4, &vinv);
    let bw: Mat = [[f(1), f(0), f(0)], [-f(2), f(1), f(0)], [-(sigma + f(2)), -f(1), f(1)]];
    let bu: Mat = [
        [-d1, f(0), f(0)],
        [f(2) * d1 - f(3), -d1, f(0)],
        [(sigma + f(2)) * d1 - sigma - f(3), d1 - f(3), -d1],
    ];
    let mw = mat_mul(&m, &bw);
    let mbu = mat_mul(&m, &bu);
    let col_sum_a3 = vec_mat(&ones, &a3);
    let q_t3 = vec_mat(&col_sum_a3, &vinv);
    let sum_a_one = a_one[0] + a_one[1] + a_one[2];
    let sum_a2_one = a2_one[0] + a2_one[1] + a2_one[2];
    let row0_w = vec_mat(&q_t3, &bw);
    let row0_u = vec_mat(&q_t3, &bu);
    let row0: QuadRow = [
        row0_w[0],
        row0_w[1],
        row0_w[2],
        row0_u[0] + sum_a2_one,
        row0_u[1] + sum_a_one,
        row0_u[2] + f(3),
        d1,
    ];
    let out_j = |j: usize| -> QuadRow {
        [
            mw[j][0],
            mw[j][1],
            mw[j][2],
            mbu[j][0] + a3_one[j],
            mbu[j][1] + a2_one[j],
            mbu[j][2] + a_one[j],
            f(1),
        ]
    };
    let closed_form = [row0, out_j(0), out_j(1), out_j(2)];
    let weights: [Vec3; 3] = [[f(1), f(1), f(1)], [d2, d3, d4], [d2 * d2, d3 * d3, d4 * d4]];
    let fwd = weights.map(|w| {
        let mut r = [Fr::ZERO; 7];
        for i in 0..7 {
            r[i] = w[0] * closed_form[1][i] + w[1] * closed_form[2][i] + w[2] * closed_form[3][i];
        }
        r
    });
    let sigma_plus_2 = sigma + f(2);
    QuadParams {
        d1,
        sigma,
        sigma_plus_2,
        b3_u0_coef: sigma_plus_2 * d1 - sigma - f(3),
        d1_minus_3: d1 - f(3),
        a_one: [d2 + f(2), d3 + f(2), d4 + f(2)],
        a2_one: [
            d2 * d2 + d2 + sigma + f(4),
            d3 * d3 + d3 + sigma + f(4),
            d4 * d4 + d4 + sigma + f(4),
        ],
        sum_a_one: sigma + f(6),
        closed_form,
        forward_vandermonde_lhs: fwd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_crypto::advice::InPlace;

    #[test]
    fn halves() {
        assert_eq!(HALF + HALF, Fr::ONE);
        assert_eq!(NEG_HALF, -HALF);
    }

    /// Four internal rounds agree with the closed form (bb `poseidon2_quad_closed_form.test.cpp`):
    /// each round raises lane 0 plus a constant to the fifth power, then multiplies the state by
    /// the internal matrix, the all-ones matrix plus `diag(D - 1)`.
    #[test]
    fn closed_form_matches_internal_rounds() {
        let p = quad_params(&InPlace);
        let constants = [101u64, 202, 303, 404].map(Fr::from_u64);
        let mut s = [3u64, 5, 7, 11].map(Fr::from_u64);
        let mut lane0 = [Fr::ZERO; 4];
        let mut u = [Fr::ZERO; 4];
        for k in 0..4 {
            u[k] = (s[0] + constants[k]).pow5();
            s[0] = u[k];
            let sum = s[0] + s[1] + s[2] + s[3];
            for (x, d) in s.iter_mut().zip(INTERNAL_MATRIX_DIAGONAL_MINUS_ONE) {
                *x = *x * d + sum;
            }
            lane0[k] = s[0];
        }
        let inputs = [lane0[0], lane0[1], lane0[2], u[0], u[1], u[2], u[3]];
        for j in 0..4 {
            let v = (0..7).fold(Fr::ZERO, |acc, i| acc + p.closed_form[j][i] * inputs[i]);
            assert_eq!(v, s[j], "state element {j}");
        }
    }
}
