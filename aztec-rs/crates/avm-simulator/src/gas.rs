//! Gas accounting for one instruction.

use crate::addressing::{is_indirect, is_relative};
use crate::opcodes::GasCost;
use aztec_core::constants::generated as g;
use aztec_core::types::Gas;

const MAX_OPERANDS: usize = g::AVM_MAX_OPERANDS as usize;
const BASE_RESOLUTION_L2_GAS: u32 = g::AVM_ADDRESSING_BASE_RESOLUTION_L2_GAS as u32;
const INDIRECT_L2_GAS: u32 = g::AVM_ADDRESSING_INDIRECT_L2_GAS as u32;
const RELATIVE_L2_GAS: u32 = g::AVM_ADDRESSING_RELATIVE_L2_GAS as u32;

/// L2 gas for resolving the operands of an instruction with the given addressing mode.
pub fn addressing_gas(addressing_mode: u16) -> u32 {
    let indirect = (0..MAX_OPERANDS).filter(|&i| is_indirect(addressing_mode, i)).count() as u32;
    let relative = (0..MAX_OPERANDS).filter(|&i| is_relative(addressing_mode, i)).count() as u32;
    let base = if relative != 0 { BASE_RESOLUTION_L2_GAS } else { 0 };
    base + indirect * INDIRECT_L2_GAS + relative * RELATIVE_L2_GAS
}

/// The gas used after charging an instruction: base L2 gas (opcode plus addressing), base DA gas,
/// and the dynamic costs scaled by `dynamic_factor`. `None` if it exceeds `limit` in either
/// dimension.
pub fn charge(
    used: Gas,
    limit: Gas,
    cost: &GasCost,
    addressing_gas: u32,
    dynamic_factor: Gas,
) -> Option<Gas> {
    let l2 = u64::from(used.l2_gas)
        + u64::from(addressing_gas)
        + u64::from(cost.opcode_gas)
        + u64::from(cost.dyn_l2) * u64::from(dynamic_factor.l2_gas);
    let da = u64::from(used.da_gas)
        + u64::from(cost.base_da)
        + u64::from(cost.dyn_da) * u64::from(dynamic_factor.da_gas);
    if l2 > u64::from(limit.l2_gas) || da > u64::from(limit.da_gas) {
        return None;
    }
    Some(Gas { l2_gas: u32::try_from(l2).ok()?, da_gas: u32::try_from(da).ok()? })
}

/// The gas limit of a nested call: the gas allocated by the caller, capped by the gas it has left.
pub fn limit_for_call(gas_left: Gas, allocated: Gas) -> Gas {
    Gas {
        l2_gas: gas_left.l2_gas.min(allocated.l2_gas),
        da_gas: gas_left.da_gas.min(allocated.da_gas),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addressing_gas_counts_operands() {
        assert_eq!(addressing_gas(0), 0);
        assert_eq!(addressing_gas(0b01), INDIRECT_L2_GAS);
        assert_eq!(addressing_gas(0b10), BASE_RESOLUTION_L2_GAS + RELATIVE_L2_GAS);
        assert_eq!(
            addressing_gas(0b1111),
            BASE_RESOLUTION_L2_GAS + 2 * RELATIVE_L2_GAS + 2 * INDIRECT_L2_GAS
        );
        // Only the first AVM_MAX_OPERANDS operands count.
        assert_eq!(addressing_gas(0b11 << (2 * MAX_OPERANDS)), 0);
    }

    #[test]
    fn charge_respects_limits() {
        let cost = GasCost { opcode_gas: 10, base_da: 2, dyn_l2: 3, dyn_da: 1 };
        let limit = Gas { l2_gas: 100, da_gas: 10 };
        let used = Gas { l2_gas: 50, da_gas: 0 };
        assert_eq!(
            charge(used, limit, &cost, 3, Gas { l2_gas: 4, da_gas: 4 }),
            Some(Gas { l2_gas: 75, da_gas: 6 })
        );
        assert_eq!(charge(used, limit, &cost, 3, Gas { l2_gas: 13, da_gas: 0 }), None);
        assert_eq!(charge(used, limit, &cost, 0, Gas { l2_gas: 0, da_gas: 9 }), None);
        let full = Gas { l2_gas: u32::MAX, da_gas: u32::MAX };
        assert_eq!(charge(full, full, &cost, 0, Gas { l2_gas: u32::MAX, da_gas: 0 }), None);
    }

    #[test]
    fn call_limit_is_min_per_dimension() {
        assert_eq!(
            limit_for_call(Gas { l2_gas: 10, da_gas: 5 }, Gas { l2_gas: 20, da_gas: 1 }),
            Gas { l2_gas: 10, da_gas: 1 }
        );
    }
}
