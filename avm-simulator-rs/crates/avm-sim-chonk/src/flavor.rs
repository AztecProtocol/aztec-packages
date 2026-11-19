//! The hiding kernel's flavor, MegaZK: its relations and its entity layout.
//!
//! From bb-ref `src/honk/flavor.rs`, which derives every flavor's layout from its relations as bb's
//! flavor codegen does. Only MegaZK is verified here, so its layout is written out: the order of
//! bb's `mega_zk_flavor_generated.hpp` `EntityId`, which bb-ref's derivation reproduces.

/// MegaZK's unshifted entities, in layout order: precomputed, then witness.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Ent {
    q_m,
    q_l,
    q_r,
    q_o,
    q_4,
    q_c,
    q_arith,
    q_bilinear_batched_eq,
    sigma_1,
    sigma_2,
    sigma_3,
    sigma_4,
    id_1,
    id_2,
    id_3,
    id_4,
    lagrange_first,
    lagrange_last,
    q_delta_range,
    lagrange_ecc_op,
    q_busread,
    kernel_calldata_indicator,
    databus_id,
    q_poseidon2_external,
    q_poseidon2_external_initial,
    q_poseidon2_quad_internal,
    q_5,
    q_poseidon2_quad_internal_terminal,
    q_poseidon2_transition_entry,
    w_l,
    w_r,
    w_o,
    w_4,
    z_perm,
    ecc_op_wire_1,
    ecc_op_wire_2,
    ecc_op_wire_3,
    ecc_op_wire_4,
    kernel_calldata,
    kernel_calldata_read_counts,
    kernel_calldata_inverses,
}

use Ent::*;

/// One databus column: its entities and the wire selector that marks reads from it.
pub struct BusSpec {
    pub value: Ent,
    pub read_counts: Ent,
    pub inverses: Ent,
    pub indicator: Ent,
    pub selector: Ent,
}

/// MegaZK has only the kernel calldata column.
pub const BUS_SPECS: [BusSpec; 1] = [BusSpec {
    value: kernel_calldata,
    read_counts: kernel_calldata_read_counts,
    inverses: kernel_calldata_inverses,
    indicator: kernel_calldata_indicator,
    selector: q_l,
}];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rel {
    Permutation,
    Arithmetic,
    DeltaRange,
    BilinearBatchedEq,
    EccOpQueue,
    MegaEccOpBoundary,
    /// Log-derivative lookup on one databus column (builder bus slot).
    Bus(usize),
    Poseidon2External,
    Poseidon2InitialExternal,
    Poseidon2QuadInternal,
    Poseidon2QuadInternalTerminal,
    Poseidon2TransitionEntry,
}

/// A relation's subrelation partial lengths and linear independence (bb's
/// `SUBRELATION_PARTIAL_LENGTHS` and `SUBRELATION_LINEARLY_INDEPENDENT`), and whether it applies on
/// the offset rows instead of the others.
pub struct RelSpec {
    pub partial_lengths: &'static [usize],
    pub lin_indep: &'static [bool],
    pub offset_only: bool,
}

const ALL_TRUE: &[bool] = &[true; 8];

impl Rel {
    pub fn spec(self) -> RelSpec {
        const DEFAULT: RelSpec =
            RelSpec { partial_lengths: &[], lin_indep: ALL_TRUE, offset_only: false };
        macro_rules! spec {
            ($($k:ident : $v:expr),* $(,)?) => { RelSpec { $($k: $v,)* ..DEFAULT } };
        }
        match self {
            Rel::Permutation => spec! { partial_lengths: &[6, 3, 3] },
            Rel::Arithmetic => spec! { partial_lengths: &[6, 5] },
            Rel::DeltaRange => spec! { partial_lengths: &[6, 6, 6, 6] },
            Rel::BilinearBatchedEq => spec! { partial_lengths: &[6, 5] },
            Rel::EccOpQueue => spec! { partial_lengths: &[3, 3, 3, 3, 3, 3, 3, 3] },
            Rel::MegaEccOpBoundary => spec! { partial_lengths: &[2, 2, 2, 2], offset_only: true },
            Rel::Bus(_) => spec! {
                partial_lengths: &[6, 6, 6, 3, 3],
                lin_indep: &[true, true, false, true, true],
            },
            Rel::Poseidon2External => spec! { partial_lengths: &[7, 7, 7, 7] },
            Rel::Poseidon2InitialExternal => spec! { partial_lengths: &[3, 3, 3, 3] },
            Rel::Poseidon2QuadInternal => spec! { partial_lengths: &[7, 7, 7, 7] },
            Rel::Poseidon2QuadInternalTerminal => spec! { partial_lengths: &[7, 7, 7, 7] },
            Rel::Poseidon2TransitionEntry => spec! { partial_lengths: &[7, 7, 7] },
        }
    }

    pub fn num_subrelations(self) -> usize {
        self.spec().partial_lengths.len()
    }
}

/// Flavor constants.
#[derive(Clone, Copy, Debug)]
pub struct FlavorDesc {
    pub name: &'static str,
    /// Order matters: it fixes the subrelation order.
    pub relations: &'static [Rel],
    pub has_zk: bool,
    /// Whether the flavor commits to its own Gemini masking polynomial (MegaZK does not).
    pub has_gemini_masking: bool,
    /// Number of sumcheck rounds (padded for constant proof size).
    pub virtual_log_n: usize,
    /// Rows reserved at the start of the trace (masking rows + zero row).
    pub trace_offset: usize,
}

/// The Chonk hiding kernel: ZK sumcheck, only the kernel calldata bus (bb `mega_zk.ts`).
pub static MEGA_ZK: FlavorDesc = FlavorDesc {
    name: "MegaZKFlavor",
    relations: &[
        Rel::Arithmetic,
        Rel::BilinearBatchedEq,
        Rel::Permutation,
        Rel::DeltaRange,
        Rel::EccOpQueue,
        Rel::MegaEccOpBoundary,
        Rel::Bus(0),
        Rel::Poseidon2External,
        Rel::Poseidon2InitialExternal,
        Rel::Poseidon2QuadInternal,
        Rel::Poseidon2QuadInternalTerminal,
        Rel::Poseidon2TransitionEntry,
    ],
    has_zk: true,
    has_gemini_masking: false,
    virtual_log_n: HIDING_KERNEL_LOG_N,
    trace_offset: 4,
};

/// bb `HIDING_KERNEL_LOG_N`: the padded size of the hiding kernel.
pub const HIDING_KERNEL_LOG_N: usize = 16;

/// MegaZK's entity layout: the unshifted entities in [`Ent`] order, then the shifts of
/// [`Layout::SHIFTED`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout;

impl Layout {
    pub const NUM_PRECOMPUTED: usize = 29;
    pub const NUM_WITNESS: usize = 12;
    pub const NUM_MASKING: usize = 0;
    pub const NUM_UNSHIFTED: usize = 41;
    pub const SHIFTED: [Ent; 5] = [w_l, w_r, w_o, w_4, z_perm];

    pub const fn num_unshifted(&self) -> usize {
        Self::NUM_UNSHIFTED
    }
    pub const fn num_shifted(&self) -> usize {
        Self::SHIFTED.len()
    }
    pub const fn num_all(&self) -> usize {
        Self::NUM_UNSHIFTED + Self::SHIFTED.len()
    }
    /// Index of an unshifted entity in `AllEntities`.
    pub const fn idx(&self, e: Ent) -> usize {
        e as usize
    }
    /// Index of the shift of a to-be-shifted entity in `AllEntities`.
    pub fn shift_idx(&self, e: Ent) -> usize {
        let j = Self::SHIFTED.iter().position(|s| *s == e).unwrap_or(usize::MAX);
        Self::NUM_UNSHIFTED + j
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_counts() {
        assert_eq!(kernel_calldata_inverses as usize + 1, Layout::NUM_UNSHIFTED);
        assert_eq!(w_l as usize, Layout::NUM_PRECOMPUTED);
        assert_eq!(Layout::NUM_PRECOMPUTED + Layout::NUM_WITNESS, Layout::NUM_UNSHIFTED);
        assert_eq!(Layout.shift_idx(w_l), 41);
        assert_eq!(Layout.num_all(), 46);
        let subrelations: usize = MEGA_ZK.relations.iter().map(|r| r.num_subrelations()).sum();
        assert_eq!(subrelations, 47);
    }
}
