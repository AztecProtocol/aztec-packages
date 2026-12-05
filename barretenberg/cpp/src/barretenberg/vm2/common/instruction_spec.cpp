#include "barretenberg/vm2/common/instruction_spec.hpp"

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/vm2/common/opcodes.hpp"

#include <array>

namespace bb::avm2 {

// Ordered to match WireOpCode enum
const std::unordered_map<WireOpCode, WireInstructionSpec>& get_wire_instruction_spec()
{
    static const std::unordered_map<WireOpCode, WireInstructionSpec> WIRE_INSTRUCTION_SPEC = {
        // Compute
        { WireOpCode::ADD_8, { .exec_opcode = ExecutionOpCode::ADD, .size_in_bytes = 5 } },
        { WireOpCode::ADD_16, { .exec_opcode = ExecutionOpCode::ADD, .size_in_bytes = 8 } },
        { WireOpCode::SUB_8, { .exec_opcode = ExecutionOpCode::SUB, .size_in_bytes = 5 } },
        { WireOpCode::SUB_16, { .exec_opcode = ExecutionOpCode::SUB, .size_in_bytes = 8 } },
        { WireOpCode::MUL_8, { .exec_opcode = ExecutionOpCode::MUL, .size_in_bytes = 5 } },
        { WireOpCode::MUL_16, { .exec_opcode = ExecutionOpCode::MUL, .size_in_bytes = 8 } },
        { WireOpCode::DIV_8, { .exec_opcode = ExecutionOpCode::DIV, .size_in_bytes = 5 } },
        { WireOpCode::DIV_16, { .exec_opcode = ExecutionOpCode::DIV, .size_in_bytes = 8 } },
        { WireOpCode::FDIV_8, { .exec_opcode = ExecutionOpCode::FDIV, .size_in_bytes = 5 } },
        { WireOpCode::FDIV_16, { .exec_opcode = ExecutionOpCode::FDIV, .size_in_bytes = 8 } },
        { WireOpCode::EQ_8, { .exec_opcode = ExecutionOpCode::EQ, .size_in_bytes = 5 } },
        { WireOpCode::EQ_16, { .exec_opcode = ExecutionOpCode::EQ, .size_in_bytes = 8 } },
        { WireOpCode::LT_8, { .exec_opcode = ExecutionOpCode::LT, .size_in_bytes = 5 } },
        { WireOpCode::LT_16, { .exec_opcode = ExecutionOpCode::LT, .size_in_bytes = 8 } },
        { WireOpCode::LTE_8, { .exec_opcode = ExecutionOpCode::LTE, .size_in_bytes = 5 } },
        { WireOpCode::LTE_16, { .exec_opcode = ExecutionOpCode::LTE, .size_in_bytes = 8 } },
        { WireOpCode::AND_8, { .exec_opcode = ExecutionOpCode::AND, .size_in_bytes = 5 } },
        { WireOpCode::AND_16, { .exec_opcode = ExecutionOpCode::AND, .size_in_bytes = 8 } },
        { WireOpCode::OR_8, { .exec_opcode = ExecutionOpCode::OR, .size_in_bytes = 5 } },
        { WireOpCode::OR_16, { .exec_opcode = ExecutionOpCode::OR, .size_in_bytes = 8 } },
        { WireOpCode::XOR_8, { .exec_opcode = ExecutionOpCode::XOR, .size_in_bytes = 5 } },
        { WireOpCode::XOR_16, { .exec_opcode = ExecutionOpCode::XOR, .size_in_bytes = 8 } },
        { WireOpCode::NOT_8, { .exec_opcode = ExecutionOpCode::NOT, .size_in_bytes = 4 } },
        { WireOpCode::NOT_16, { .exec_opcode = ExecutionOpCode::NOT, .size_in_bytes = 6 } },
        { WireOpCode::SHL_8, { .exec_opcode = ExecutionOpCode::SHL, .size_in_bytes = 5 } },
        { WireOpCode::SHL_16, { .exec_opcode = ExecutionOpCode::SHL, .size_in_bytes = 8 } },
        { WireOpCode::SHR_8, { .exec_opcode = ExecutionOpCode::SHR, .size_in_bytes = 5 } },
        { WireOpCode::SHR_16, { .exec_opcode = ExecutionOpCode::SHR, .size_in_bytes = 8 } },
        { WireOpCode::CAST_8,
          {
              .exec_opcode = ExecutionOpCode::CAST,
              .size_in_bytes = 5,
              .tag_operand_idx = 3, // op3
          } },
        { WireOpCode::CAST_16,
          {
              .exec_opcode = ExecutionOpCode::CAST,
              .size_in_bytes = 7,
              .tag_operand_idx = 3, // op3
          } },

        // Execution Environment
        { WireOpCode::GETENVVAR_16, { .exec_opcode = ExecutionOpCode::GETENVVAR, .size_in_bytes = 5 } },
        // Execution Environment - Calldata
        { WireOpCode::CALLDATACOPY, { .exec_opcode = ExecutionOpCode::CALLDATACOPY, .size_in_bytes = 8 } },
        { WireOpCode::SUCCESSCOPY, { .exec_opcode = ExecutionOpCode::SUCCESSCOPY, .size_in_bytes = 4 } },
        { WireOpCode::RETURNDATASIZE, { .exec_opcode = ExecutionOpCode::RETURNDATASIZE, .size_in_bytes = 4 } },
        { WireOpCode::RETURNDATACOPY, { .exec_opcode = ExecutionOpCode::RETURNDATACOPY, .size_in_bytes = 8 } },

        // Machine State
        // Machine State - Internal Control Flow
        { WireOpCode::JUMP_32, { .exec_opcode = ExecutionOpCode::JUMP, .size_in_bytes = 5 } },
        { WireOpCode::JUMPI_32, { .exec_opcode = ExecutionOpCode::JUMPI, .size_in_bytes = 8 } },
        { WireOpCode::INTERNALCALL, { .exec_opcode = ExecutionOpCode::INTERNALCALL, .size_in_bytes = 5 } },
        { WireOpCode::INTERNALRETURN, { .exec_opcode = ExecutionOpCode::INTERNALRETURN, .size_in_bytes = 1 } },
        // Machine State - Memory
        { WireOpCode::SET_8,
          {
              .exec_opcode = ExecutionOpCode::SET,
              .size_in_bytes = 5,
              .tag_operand_idx = 2, // op2
          } },
        { WireOpCode::SET_16,
          {
              .exec_opcode = ExecutionOpCode::SET,
              .size_in_bytes = 7,
              .tag_operand_idx = 2, // op2
          } },
        { WireOpCode::SET_32,
          {
              .exec_opcode = ExecutionOpCode::SET,
              .size_in_bytes = 9,
              .tag_operand_idx = 2, // op2
          } },
        { WireOpCode::SET_64,
          {
              .exec_opcode = ExecutionOpCode::SET,
              .size_in_bytes = 13,
              .tag_operand_idx = 2, // op2
          } },
        { WireOpCode::SET_128,
          {
              .exec_opcode = ExecutionOpCode::SET,
              .size_in_bytes = 21,
              .tag_operand_idx = 2, // op2
          } },
        { WireOpCode::SET_FF,
          {
              .exec_opcode = ExecutionOpCode::SET,
              .size_in_bytes = 37,
              .tag_operand_idx = 2, // op2
          } },
        { WireOpCode::MOV_8, { .exec_opcode = ExecutionOpCode::MOV, .size_in_bytes = 4 } },
        { WireOpCode::MOV_16, { .exec_opcode = ExecutionOpCode::MOV, .size_in_bytes = 6 } },

        // World State
        { WireOpCode::SLOAD, { .exec_opcode = ExecutionOpCode::SLOAD, .size_in_bytes = 8 } },
        { WireOpCode::SSTORE, { .exec_opcode = ExecutionOpCode::SSTORE, .size_in_bytes = 6 } },
        { WireOpCode::NOTEHASHEXISTS, { .exec_opcode = ExecutionOpCode::NOTEHASHEXISTS, .size_in_bytes = 8 } },
        { WireOpCode::EMITNOTEHASH, { .exec_opcode = ExecutionOpCode::EMITNOTEHASH, .size_in_bytes = 4 } },
        { WireOpCode::NULLIFIEREXISTS, { .exec_opcode = ExecutionOpCode::NULLIFIEREXISTS, .size_in_bytes = 6 } },
        { WireOpCode::EMITNULLIFIER, { .exec_opcode = ExecutionOpCode::EMITNULLIFIER, .size_in_bytes = 4 } },
        { WireOpCode::L1TOL2MSGEXISTS, { .exec_opcode = ExecutionOpCode::L1TOL2MSGEXISTS, .size_in_bytes = 8 } },
        { WireOpCode::GETCONTRACTINSTANCE,
          { .exec_opcode = ExecutionOpCode::GETCONTRACTINSTANCE, .size_in_bytes = 7 } },

        // Accrued Substate
        { WireOpCode::EMITPUBLICLOG, { .exec_opcode = ExecutionOpCode::EMITPUBLICLOG, .size_in_bytes = 6 } },
        { WireOpCode::SENDL2TOL1MSG, { .exec_opcode = ExecutionOpCode::SENDL2TOL1MSG, .size_in_bytes = 6 } },

        // Control Flow - Contract Calls
        { WireOpCode::CALL, { .exec_opcode = ExecutionOpCode::CALL, .size_in_bytes = 13 } },
        { WireOpCode::STATICCALL, { .exec_opcode = ExecutionOpCode::STATICCALL, .size_in_bytes = 13 } },
        { WireOpCode::RETURN, { .exec_opcode = ExecutionOpCode::RETURN, .size_in_bytes = 6 } },
        { WireOpCode::REVERT_8, { .exec_opcode = ExecutionOpCode::REVERT, .size_in_bytes = 4 } },
        { WireOpCode::REVERT_16, { .exec_opcode = ExecutionOpCode::REVERT, .size_in_bytes = 6 } },

        // Misc
        { WireOpCode::DEBUGLOG, { .exec_opcode = ExecutionOpCode::DEBUGLOG, .size_in_bytes = 12 } },

        // Gadgets
        { WireOpCode::POSEIDON2PERM, { .exec_opcode = ExecutionOpCode::POSEIDON2PERM, .size_in_bytes = 6 } },
        { WireOpCode::SHA256COMPRESSION, { .exec_opcode = ExecutionOpCode::SHA256COMPRESSION, .size_in_bytes = 8 } },
        { WireOpCode::KECCAKF1600, { .exec_opcode = ExecutionOpCode::KECCAKF1600, .size_in_bytes = 6 } },
        { WireOpCode::ECADD, { .exec_opcode = ExecutionOpCode::ECADD, .size_in_bytes = 13 } },
        // Conversions
        { WireOpCode::TORADIXBE, { .exec_opcode = ExecutionOpCode::TORADIXBE, .size_in_bytes = 13 } },
        { WireOpCode::BLAKE3COMPRESSION, { .exec_opcode = ExecutionOpCode::BLAKE3COMPRESSION, .size_in_bytes = 10 } },
    };
    return WIRE_INSTRUCTION_SPEC;
}

using RegisterInfo = ExecInstructionSpec::RegisterInfo;

RegisterInfo& RegisterInfo::add_input(std::optional<ValueTag> tag)
{
    inputs.push_back(tag);
    return *this;
}

RegisterInfo& RegisterInfo::add_inputs(const std::vector<std::optional<ValueTag>>& tags)
{
    inputs.insert(inputs.end(), tags.begin(), tags.end());
    return *this;
}

RegisterInfo& RegisterInfo::add_output()
{
    has_output = true;
    return *this;
}

bool RegisterInfo::is_active(size_t index) const
{
    return index < total_registers();
}

bool RegisterInfo::is_write(size_t index) const
{
    return index >= inputs.size() && index < total_registers();
}

bool RegisterInfo::need_tag_check(size_t index) const
{
    return index < inputs.size() && inputs[index].has_value();
}

std::optional<ValueTag> RegisterInfo::expected_tag(size_t index) const
{
    return index < inputs.size() ? inputs[index] : std::nullopt;
}

// Ordered to match ExecutionOpCode enum
const std::unordered_map<ExecutionOpCode, ExecInstructionSpec>& get_exec_instruction_spec()
{
    static const std::unordered_map<ExecutionOpCode, ExecInstructionSpec> EXEC_INSTRUCTION_SPEC = {
        { ExecutionOpCode::ADD,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_ADD_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::SUB,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_SUB_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::MUL,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_MUL_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::DIV,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_DIV_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::FDIV,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_FDIV_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ ValueTag::FF,
                                               /*b*/ ValueTag::FF })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::EQ,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_EQ_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::LT,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_LT_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::LTE,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_LTE_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::AND,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_AND_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG, /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::OR,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_OR_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG, /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::XOR,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_XOR_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG, /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::NOT,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_NOT_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_inputs({ /*a*/ RegisterInfo::ANY_TAG }).add_output(/*b*/) } },
        { ExecutionOpCode::SHL,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_SHL_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::SHR,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_SHR_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*a*/ RegisterInfo::ANY_TAG,
                                               /*b*/ RegisterInfo::ANY_TAG })
                                 .add_output(/*c*/) } },
        { ExecutionOpCode::CAST,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_CAST_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*a*/ RegisterInfo::ANY_TAG).add_output(/*c*/) } },
        { ExecutionOpCode::GETENVVAR,
          { .num_addresses = 1,
            .gas_cost = { .opcode_gas = AVM_GETENVVAR_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_output(/*dst*/) } },
        { ExecutionOpCode::CALLDATACOPY,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_CALLDATACOPY_BASE_L2_GAS,
                          .base_da = 0,
                          .dyn_l2 = AVM_CALLDATACOPY_DYN_L2_GAS,
                          .dyn_da = 0 },
            .dyn_gas_id = AVM_DYN_GAS_ID_CALLDATACOPY,
            .register_info =
                RegisterInfo().add_inputs({ /*cd_copy_size*/ ValueTag::U32, /*cd_offset_read*/ ValueTag::U32 }) } },
        { ExecutionOpCode::SUCCESSCOPY,
          { .num_addresses = 1,
            .gas_cost = { .opcode_gas = AVM_SUCCESSCOPY_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_output(/*dst*/) } },
        { ExecutionOpCode::RETURNDATASIZE,
          { .num_addresses = 1,
            .gas_cost = { .opcode_gas = AVM_RETURNDATASIZE_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_output(/*dst*/) } },
        { ExecutionOpCode::RETURNDATACOPY,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_RETURNDATACOPY_BASE_L2_GAS,
                          .base_da = 0,
                          .dyn_l2 = AVM_RETURNDATACOPY_DYN_L2_GAS,
                          .dyn_da = 0 },
            .dyn_gas_id = AVM_DYN_GAS_ID_RETURNDATACOPY,
            .register_info =
                RegisterInfo().add_inputs({ /*rd_copy_size*/ ValueTag::U32, /*rd_offset_read*/ ValueTag::U32 }) } },
        { ExecutionOpCode::JUMP,
          { .num_addresses = 0,
            .gas_cost = { .opcode_gas = AVM_JUMP_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 } } },
        { ExecutionOpCode::JUMPI,
          { .num_addresses = 1,
            .gas_cost = { .opcode_gas = AVM_JUMPI_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*cond*/ ValueTag::U1) } },
        { ExecutionOpCode::INTERNALCALL,
          {
              .num_addresses = 0,
              .gas_cost = { .opcode_gas = AVM_INTERNALCALL_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
          } },
        { ExecutionOpCode::INTERNALRETURN,
          { .num_addresses = 0,
            .gas_cost = { .opcode_gas = AVM_INTERNALRETURN_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 } } },
        { ExecutionOpCode::SET,
          { .num_addresses = 1,
            .gas_cost = { .opcode_gas = AVM_SET_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_output(/*dst*/) } },
        { ExecutionOpCode::MOV,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_MOV_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*src*/).add_output(/*dst*/) } },
        { ExecutionOpCode::SLOAD,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_SLOAD_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*slot*/ ValueTag::FF, /*contract_address*/ ValueTag::FF })
                                 .add_output(/*dst*/) } },
        { ExecutionOpCode::SSTORE,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_SSTORE_BASE_L2_GAS,
                          .base_da = 0,
                          .dyn_l2 = 0,
                          .dyn_da = AVM_SSTORE_DYN_DA_GAS },
            .dyn_gas_id = AVM_DYN_GAS_ID_SSTORE,
            .register_info = RegisterInfo().add_inputs({ /*src*/ ValueTag::FF, /*slot*/ ValueTag::FF }) } },
        { ExecutionOpCode::NOTEHASHEXISTS,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_NOTEHASHEXISTS_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*unique_note_hash*/ ValueTag::FF, /*leaf_index*/ ValueTag::U64 })
                                 .add_output(/*exists*/) } },
        { ExecutionOpCode::EMITNOTEHASH,
          { .num_addresses = 1,
            .gas_cost = { .opcode_gas = AVM_EMITNOTEHASH_BASE_L2_GAS,
                          .base_da = AVM_EMITNOTEHASH_BASE_DA_GAS,
                          .dyn_l2 = 0,
                          .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*note_hash*/ ValueTag::FF) } },
        { ExecutionOpCode::NULLIFIEREXISTS,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_NULLIFIEREXISTS_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*siloed_nullifier*/ ValueTag::FF).add_output(/*exists*/) } },
        { ExecutionOpCode::EMITNULLIFIER,
          { .num_addresses = 1,
            .gas_cost = { .opcode_gas = AVM_EMITNULLIFIER_BASE_L2_GAS,
                          .base_da = AVM_EMITNULLIFIER_BASE_DA_GAS,
                          .dyn_l2 = 0,
                          .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*nullifier*/ ValueTag::FF) } },
        { ExecutionOpCode::L1TOL2MSGEXISTS,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_L1TOL2MSGEXISTS_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo()
                                 .add_inputs({ /*msg_hash*/ ValueTag::FF, /*leaf_index*/ ValueTag::U64 })
                                 .add_output(/*exists*/) } },
        { ExecutionOpCode::GETCONTRACTINSTANCE,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_GETCONTRACTINSTANCE_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*contract_address*/ ValueTag::FF) } },
        { ExecutionOpCode::EMITPUBLICLOG,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_EMITPUBLICLOG_BASE_L2_GAS,
                          .base_da = AVM_EMITPUBLICLOG_BASE_DA_GAS,
                          .dyn_l2 = AVM_EMITPUBLICLOG_DYN_L2_GAS,
                          .dyn_da = AVM_EMITPUBLICLOG_DYN_DA_GAS },
            .dyn_gas_id = AVM_DYN_GAS_ID_EMITPUBLICLOG,
            .register_info = RegisterInfo().add_inputs({ ValueTag::U32 }) } },
        { ExecutionOpCode::SENDL2TOL1MSG,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_SENDL2TOL1MSG_BASE_L2_GAS,
                          .base_da = AVM_SENDL2TOL1MSG_BASE_DA_GAS,
                          .dyn_l2 = 0,
                          .dyn_da = 0 },
            .register_info =
                RegisterInfo().add_inputs({ /* recipient */ ValueTag::FF, /* content */ ValueTag::FF }) } },
        { ExecutionOpCode::CALL,
          { .num_addresses = 5,
            .gas_cost = { .opcode_gas = AVM_CALL_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_inputs({ /*l2_gas*/ ValueTag::U32,
                                                         /*da_gas*/ ValueTag::U32,
                                                         /*contract_address*/ ValueTag::FF,
                                                         /*args_size*/ ValueTag::U32 }) } },
        { ExecutionOpCode::STATICCALL,
          { .num_addresses = 5,
            .gas_cost = { .opcode_gas = AVM_STATICCALL_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_inputs({ /*l2_gas*/ ValueTag::U32,
                                                         /*da_gas*/ ValueTag::U32,
                                                         /*contract_address*/ ValueTag::FF,
                                                         /*args_size*/ ValueTag::U32 }) } },
        { ExecutionOpCode::RETURN,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_RETURN_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*rd_size*/ ValueTag::U32) } },
        { ExecutionOpCode::REVERT,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_REVERT_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_input(/*rev_size*/ ValueTag::U32) } },
        { ExecutionOpCode::DEBUGLOG,
          { .num_addresses = 4,
            .gas_cost = { .opcode_gas = AVM_DEBUGLOG_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            // We don't set the right inputs for debuglog because we make it a noop.
            .register_info = RegisterInfo() } },
        { ExecutionOpCode::POSEIDON2PERM,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_POSEIDON2_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 } } },
        { ExecutionOpCode::SHA256COMPRESSION,
          { .num_addresses = 3,
            .gas_cost = { .opcode_gas = AVM_SHA256COMPRESSION_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 } } },
        { ExecutionOpCode::KECCAKF1600,
          { .num_addresses = 2,
            .gas_cost = { .opcode_gas = AVM_KECCAKF1600_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 } } },
        { ExecutionOpCode::ECADD,
          { .num_addresses = 5,
            .gas_cost = { .opcode_gas = AVM_ECADD_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 },
            .register_info = RegisterInfo().add_inputs({ /*p_x=*/ValueTag::FF,
                                                         /*p_y=*/ValueTag::FF,
                                                         /*q_x*/ ValueTag::FF,
                                                         /*q_y*/ ValueTag::FF }) } },
        { ExecutionOpCode::TORADIXBE,
          { .num_addresses = 5,
            .gas_cost = { .opcode_gas = AVM_TORADIXBE_BASE_L2_GAS,
                          .base_da = 0,
                          .dyn_l2 = AVM_TORADIXBE_DYN_L2_GAS,
                          .dyn_da = 0 },
            .dyn_gas_id = AVM_DYN_GAS_ID_TORADIX,
            .register_info = RegisterInfo().add_inputs({ /*value*/ ValueTag::FF,
                                                         /*radix*/ ValueTag::U32,
                                                         /*num_limbs*/ ValueTag::U32,
                                                         /*is_output_bit*/ ValueTag::U1 }) } },
        { ExecutionOpCode::BLAKE3COMPRESSION,
          { .num_addresses = 4,
            .gas_cost = { .opcode_gas = AVM_BLAKE3COMPRESSION_BASE_L2_GAS, .base_da = 0, .dyn_l2 = 0, .dyn_da = 0 } } },
    };
    return EXEC_INSTRUCTION_SPEC;
}

} // namespace bb::avm2
