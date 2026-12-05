#include "barretenberg/vm2/simulation/gadgets/execution.hpp"

#include <cstddef>
#include <stdexcept>
#include <type_traits>

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/common/bb_bench.hpp"
#include "barretenberg/common/log.hpp"
#include "barretenberg/vm2/common/to_radix.hpp"
#include "barretenberg/vm2/common/uint1.hpp"
#include "barretenberg/vm2/simulation/events/addressing_event.hpp"
#include "barretenberg/vm2/simulation/events/data_copy_events.hpp"
#include "barretenberg/vm2/simulation/events/ecc_events.hpp"
#include "barretenberg/vm2/simulation/events/emit_public_log_event.hpp"
#include "barretenberg/vm2/simulation/events/gas_event.hpp"
#include "barretenberg/vm2/simulation/events/get_contract_instance_event.hpp"
#include "barretenberg/vm2/simulation/events/keccakf1600_event.hpp"
#include "barretenberg/vm2/simulation/events/poseidon2_event.hpp"
#include "barretenberg/vm2/simulation/events/sha256_event.hpp"
// Interface headers not included in execution.hpp because the types are forward-declared there.
#include "barretenberg/vm2/simulation/interfaces/addressing.hpp"
#include "barretenberg/vm2/simulation/interfaces/alu.hpp"
#include "barretenberg/vm2/simulation/interfaces/bitwise.hpp"
#include "barretenberg/vm2/simulation/interfaces/bytecode_manager.hpp"
#include "barretenberg/vm2/simulation/interfaces/call_stack_metadata_collector.hpp"
#include "barretenberg/vm2/simulation/interfaces/context_provider.hpp"
#include "barretenberg/vm2/simulation/interfaces/data_copy.hpp"
#include "barretenberg/vm2/simulation/interfaces/db.hpp"
#include "barretenberg/vm2/simulation/interfaces/debug_log.hpp"
#include "barretenberg/vm2/simulation/interfaces/ecc.hpp"
#include "barretenberg/vm2/simulation/interfaces/emit_public_log.hpp"
#include "barretenberg/vm2/simulation/interfaces/execution_components.hpp"
#include "barretenberg/vm2/simulation/interfaces/get_contract_instance.hpp"
#include "barretenberg/vm2/simulation/interfaces/gt.hpp"
#include "barretenberg/vm2/simulation/interfaces/internal_call_stack_manager.hpp"
#include "barretenberg/vm2/simulation/interfaces/keccakf1600.hpp"
#include "barretenberg/vm2/simulation/interfaces/poseidon2.hpp"
#include "barretenberg/vm2/simulation/interfaces/sha256.hpp"
#include "barretenberg/vm2/simulation/interfaces/to_radix.hpp"
#include "barretenberg/vm2/simulation/lib/blake3_compression.hpp"
#include "barretenberg/vm2/simulation/lib/call_stack_metadata_collector.hpp"
#include "barretenberg/vm2/simulation/lib/side_effect_tracker.hpp"

namespace bb::avm2::simulation {

/**
 *   IMPORTANT NOTE FOR OPCODE EXECUTION METHODS:
 *
 * For every opcode execution method (e.g. Execution::add(), Execution::sub(), etc), it is crucial to preserve
 * the following order of operations (temporality groups 3,4,5,6):
 * 1. Temporality group 3 (Register read): Set the inputs and validate them. (RegisterValidationException might be
 * thrown.) The corresponding memory reads must be performed in this group.
 * 2. Temporality group 4 (Gas): Consume gas. (OutOfGasException might be thrown.)
 * 3. Temporality group 5 (Opcode execution): Execute the opcode. (OpcodeExecutionException might be thrown.)
 * 4. Temporality group 6 (Register write): Set the output. The corresponding memory writes must be performed in this
 *    group. This order is crucial for the completeness of the circuit.
 *
 * In tracegen, we rely on this order to correctly populate the execution trace. In particular, we stop processing if
 * any of the above exceptions are thrown.
 * For the memory permutations to be valid, the corresponding memory reads and writes must be performed in the same
 * group.
 */

/**
 * @brief ADD execution opcode handler: Add two values.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value.
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the tags of both inputs do not match.
 */
void Execution::add(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::add");
    constexpr auto opcode = ExecutionOpCode::ADD;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.add(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu add operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief SUB execution opcode handler: Subtract two values.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value (subtrahend).
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the tags of both inputs do not match.
 */
void Execution::sub(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::sub");
    constexpr auto opcode = ExecutionOpCode::SUB;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.sub(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu sub operation failed");
    }
}

/**
 * @brief MUL execution opcode handler: Multiply two values.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value.
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the tags of both inputs do not match.
 */
void Execution::mul(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::mul");
    constexpr auto opcode = ExecutionOpCode::MUL;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.mul(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu mul operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief DIV execution opcode handler: Divide two values.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value (divisor).
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the division operation fails:
 *        - the tags of both inputs do not match
 *        - the divisor is zero
 *        - both inputs are field elements
 */
void Execution::div(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::div");
    constexpr auto opcode = ExecutionOpCode::DIV;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.div(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu div operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief FDIV execution opcode handler: Divide two field values.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value (divisor).
 * @param dst_addr The resolved address of the output value.
 *
 * @throws RegisterValidationException if one of the input tag is not a field element
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the field division operation fails:
 *        - the tags of both inputs do not match
 *        - the divisor is zero
 */
void Execution::fdiv(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::fdiv");
    constexpr auto opcode = ExecutionOpCode::FDIV;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.fdiv(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu fdiv operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief EQ execution opcode handler: Check if two values are equal.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value.
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the tags of both inputs do not match
 */
void Execution::eq(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::eq");
    constexpr auto opcode = ExecutionOpCode::EQ;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.eq(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu eq operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief LT execution opcode handler: Check if the first value is less than the second.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value. (left operand)
 * @param b_addr The resolved address of the second input value (right operand).
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the tags of both inputs do not match
 */
void Execution::lt(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::lt");
    constexpr auto opcode = ExecutionOpCode::LT;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.lt(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu lt operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief LTE execution opcode handler: Check if the first value is less than or equal to the second.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value. (left operand)
 * @param b_addr The resolved address of the second input value (right operand).
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the tags of both inputs do not match
 */
void Execution::lte(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::lte");
    constexpr auto opcode = ExecutionOpCode::LTE;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.lte(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu lte operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief NOT execution opcode handler: Perform bitwise NOT operation on a value.
 *
 * @param context The context.
 * @param src_addr The resolved address of the input value.
 * @param dst_addr The resolved address of the output value. (same tag as src_addr)
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the tag of the input value is FF (field element).
 */
void Execution::op_not(ContextInterface& context, MemoryAddress src_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::op_not");
    constexpr auto opcode = ExecutionOpCode::NOT;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(src_addr);
    set_and_validate_inputs(opcode, { a });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue b = alu.op_not(a);
        memory.set(dst_addr, b);
        set_output(opcode, b);
    } catch (AluException& e) {
        throw OpcodeExecutionException("Alu not operation failed: " + std::string(e.what()));
    }
}

/**
 * @brief SHL execution opcode handler: Perform left shift operation on a value.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value. (left operand)
 * @param b_addr The resolved address of the second input value (right operand).
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the left shift operation fails:
 *        - the tags of both inputs do not match
 *        - both inputs are field elements
 */
void Execution::shl(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::shl");
    constexpr auto opcode = ExecutionOpCode::SHL;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.shl(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (const AluException& e) {
        throw OpcodeExecutionException("SHL Exception: " + std::string(e.what()));
    }
}

/**
 * @brief SHR execution opcode handler: Perform right shift operation on a value.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value. (left operand)
 * @param b_addr The resolved address of the second input value (right operand).
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the right shift operation fails:
 *        - the tags of both inputs do not match
 *        - both inputs are field elements
 */
void Execution::shr(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::shr");
    constexpr auto opcode = ExecutionOpCode::SHR;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });

    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = alu.shr(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (const AluException& e) {
        throw OpcodeExecutionException("SHR Exception: " + std::string(e.what()));
    }
}

/**
 * @brief CAST execution opcode handler: Cast a value to a different tag.
 *
 * @param context The context.
 * @param src_addr The resolved address of the input value.
 * @param dst_addr The resolved address of the output value.
 * @param dst_tag The target memory tag to cast to.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::cast(ContextInterface& context, MemoryAddress src_addr, MemoryAddress dst_addr, MemoryTag dst_tag)
{
    BB_BENCH_NAME("Execution::cast");
    constexpr auto opcode = ExecutionOpCode::CAST;
    auto& memory = context.get_memory();
    const auto& val = memory.get(src_addr);
    set_and_validate_inputs(opcode, { val });

    get_gas_tracker().consume_gas();
    MemoryValue truncated = alu.truncate(val.as_ff(), dst_tag);
    memory.set(dst_addr, truncated);
    set_output(opcode, truncated);
}

/**
 * @brief GETENVVAR execution opcode handler: Get the value of an environment variable.
 *
 * @param context The context.
 * @param dst_addr The resolved address of the output value.
 * @param env_var The enum value of the environment variable to get (as an uint8_t).
 *                We need to use uint8_t here to manually perform validation.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the enum value is invalid.
 */
void Execution::get_env_var(ContextInterface& context, MemoryAddress dst_addr, uint8_t env_var_value)
{
    BB_BENCH_NAME("Execution::get_env_var");
    constexpr auto opcode = ExecutionOpCode::GETENVVAR;
    auto& memory = context.get_memory();

    get_gas_tracker().consume_gas();

    // If env_var_value is not a valid EnvironmentVariable enum value, throw an OpcodeExecutionException.
    if (env_var_value > static_cast<uint8_t>(EnvironmentVariable::MAX)) {
        throw OpcodeExecutionException("Invalid environment variable enum value");
    }

    MemoryValue result;

    switch (static_cast<EnvironmentVariable>(env_var_value)) {
    case EnvironmentVariable::ADDRESS:
        result = MemoryValue::from<FF>(context.get_address());
        break;
    case EnvironmentVariable::SENDER:
        result = MemoryValue::from<FF>(context.get_msg_sender());
        break;
    case EnvironmentVariable::TRANSACTIONFEE:
        result = MemoryValue::from<FF>(context.get_transaction_fee());
        break;
    case EnvironmentVariable::CHAINID:
        result = MemoryValue::from<FF>(context.get_globals().chain_id);
        break;
    case EnvironmentVariable::VERSION:
        result = MemoryValue::from<FF>(context.get_globals().version);
        break;
    case EnvironmentVariable::BLOCKNUMBER:
        result = MemoryValue::from<uint32_t>(context.get_globals().block_number);
        break;
    case EnvironmentVariable::TIMESTAMP:
        result = MemoryValue::from<uint64_t>(context.get_globals().timestamp);
        break;
    case EnvironmentVariable::MINFEEPERL2GAS:
        result = MemoryValue::from<uint128_t>(context.get_globals().gas_fees.fee_per_l2_gas);
        break;
    case EnvironmentVariable::MINFEEPERDAGAS:
        result = MemoryValue::from<uint128_t>(context.get_globals().gas_fees.fee_per_da_gas);
        break;
    case EnvironmentVariable::ISSTATICCALL:
        result = MemoryValue::from<uint1_t>(context.get_is_static() ? 1 : 0);
        break;
    case EnvironmentVariable::L2GASLEFT:
        result = MemoryValue::from<uint32_t>(context.gas_left().l2_gas);
        break;
    case EnvironmentVariable::DAGASLEFT:
        result = MemoryValue::from<uint32_t>(context.gas_left().da_gas);
        break;
    default:
        // We leave this here defensively.
        throw OpcodeExecutionException("Invalid environment variable enum value");
    }

    memory.set(dst_addr, result);
    set_output(opcode, result);
}

/**
 * @brief SET execution opcode handler: Set the value at a memory location.
 *        If the value does not fit in the target tag, it is truncated (like CAST operation).
 *
 * @param context The context.
 * @param dst_addr The resolved address of the output memory value.
 * @param dst_tag The destination tag of the value to set.
 * @param value The source value to set. (might get truncated)
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::set(ContextInterface& context, MemoryAddress dst_addr, MemoryTag dst_tag, const FF& value)
{
    BB_BENCH_NAME("Execution::set");
    get_gas_tracker().consume_gas();

    constexpr auto opcode = ExecutionOpCode::SET;
    MemoryValue truncated = alu.truncate(value, dst_tag);
    context.get_memory().set(dst_addr, truncated);
    set_output(opcode, truncated);
}

/**
 * @brief MOV execution opcode handler: Move a memory value from one memory location to another.
 *
 * @param context The context.
 * @param src_addr The resolved address of the source memory value.
 * @param dst_addr The resolved address of the output memory value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::mov(ContextInterface& context, MemoryAddress src_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::mov");
    constexpr auto opcode = ExecutionOpCode::MOV;
    auto& memory = context.get_memory();
    const MemoryValue v = memory.get(src_addr);
    set_and_validate_inputs(opcode, { v });

    get_gas_tracker().consume_gas();

    memory.set(dst_addr, v);
    set_output(opcode, v);
}

/**
 * @brief CALL execution opcode handler: Call a contract.
 *        Creates a new (nested) execution context and triggers execution within that context.
 *        Execution proceeds in the nested context until it reaches a halt at which point
 *        execution resumes in the current/calling context.
 *        A non-existent contract or one with no code will return success.
 *
 * @param context The context.
 * @param l2_gas_offset The resolved address of the allocated L2 gas value.
 * @param da_gas_offset The resolved address of the allocated DA gas value.
 * @param addr The resolved address of the contract address.
 * @param args_size_offset The resolved address of the args size value.
 * @param args_offset The resolved address of the args offset value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - l2_gas_offset memory value tag: U32
 *        - da_gas_offset memory value tag: U32
 *        - addr memory value tag: FF
 *        - args_size_offset memory value tag: U32
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::call(ContextInterface& context,
                     MemoryAddress l2_gas_offset,
                     MemoryAddress da_gas_offset,
                     MemoryAddress addr,
                     MemoryAddress args_size_offset,
                     MemoryAddress args_offset)
{
    BB_BENCH_NAME("Execution::call");
    constexpr auto opcode = ExecutionOpCode::CALL;
    auto& memory = context.get_memory();

    // NOTE: these reads cannot fail due to addressing guarantees.
    const auto& allocated_l2_gas_read = memory.get(l2_gas_offset);
    const auto& allocated_da_gas_read = memory.get(da_gas_offset);
    const auto& contract_address = memory.get(addr);
    // Args offset load is deferred to calldatacopy
    const auto& args_size = memory.get(args_size_offset);

    set_and_validate_inputs(opcode, { allocated_l2_gas_read, allocated_da_gas_read, contract_address, args_size });

    get_gas_tracker().consume_gas(); // Base gas.
    Gas gas_limit = get_gas_tracker().compute_gas_limit_for_call(
        Gas{ .l2_gas = allocated_l2_gas_read.as<uint32_t>(), .da_gas = allocated_da_gas_read.as<uint32_t>() });

    // Tag check contract address + args_size
    auto nested_context = context_provider.make_nested_context(contract_address,
                                                               /*msg_sender=*/context.get_address(),
                                                               /*transaction_fee=*/context.get_transaction_fee(),
                                                               /*parent_context=*/context,
                                                               /*cd_offset_address=*/args_offset,
                                                               /*cd_size=*/args_size.as<uint32_t>(),
                                                               /*is_static=*/context.get_is_static(),
                                                               /*gas_limit=*/gas_limit,
                                                               /*phase=*/context.get_phase());

    // We do not recurse. This context will be use on the next cycle of execution.
    handle_enter_call(context, std::move(nested_context));
}

/**
 * @brief STATICCALL execution opcode handler: Call a contract in a static context.
 *        Creates a new (nested) execution context and triggers execution within that context.
 *        Execution proceeds in the nested context until it reaches a halt at which point
 *        execution resumes in the current/calling context.
 *        The created nested context is forced to be static (contrary to CALL where it is inherited).
 *
 * @param context The context.
 * @param l2_gas_offset The resolved address of the allocated L2 gas value.
 * @param da_gas_offset The resolved address of the allocated DA gas value.
 * @param addr The resolved address of the contract address.
 * @param args_size_offset The resolved address of the args size value.
 * @param args_offset The resolved address of the args offset value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - l2_gas_offset memory value tag: U32
 *        - da_gas_offset memory value tag: U32
 *        - addr memory value tag: FF
 *        - args_size_offset memory value tag: U32
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::static_call(ContextInterface& context,
                            MemoryAddress l2_gas_offset,
                            MemoryAddress da_gas_offset,
                            MemoryAddress addr,
                            MemoryAddress args_size_offset,
                            MemoryAddress args_offset)
{
    BB_BENCH_NAME("Execution::static_call");
    constexpr auto opcode = ExecutionOpCode::STATICCALL;
    auto& memory = context.get_memory();

    // NOTE: these reads cannot fail due to addressing guarantees.
    const auto& allocated_l2_gas_read = memory.get(l2_gas_offset);
    const auto& allocated_da_gas_read = memory.get(da_gas_offset);
    const auto& contract_address = memory.get(addr);
    // Args offset load is deferred to calldatacopy
    const auto& args_size = memory.get(args_size_offset);

    set_and_validate_inputs(opcode, { allocated_l2_gas_read, allocated_da_gas_read, contract_address, args_size });

    get_gas_tracker().consume_gas(); // Base gas.
    Gas gas_limit = get_gas_tracker().compute_gas_limit_for_call(
        Gas{ .l2_gas = allocated_l2_gas_read.as<uint32_t>(), .da_gas = allocated_da_gas_read.as<uint32_t>() });

    // Tag check contract address + args_size
    auto nested_context = context_provider.make_nested_context(contract_address,
                                                               /*msg_sender=*/context.get_address(),
                                                               /*transaction_fee=*/context.get_transaction_fee(),
                                                               /*parent_context=*/context,
                                                               /*cd_offset_address=*/args_offset,
                                                               /*cd_size=*/args_size.as<uint32_t>(),
                                                               /*is_static=*/true,
                                                               /*gas_limit=*/gas_limit,
                                                               /*phase=*/context.get_phase());

    // We do not recurse. This context will be use on the next cycle of execution.
    handle_enter_call(context, std::move(nested_context));
}

/**
 * @brief CALLDATACOPY execution opcode handler: Copy calldata from the parent context to the current context.
 *        The calldata is copied to the current context's memory at the specified offset.
 *
 * @param context The context.
 * @param cd_size_offset The resolved address of the calldata size value.
 * @param cd_offset The resolved address of the calldata offset value.
 * @param dst_addr The resolved address of the destination memory location.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - cd_size_offset memory value tag: U32
 *        - cd_offset memory value tag: U32
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the data copy operation fails:
 *        - a read or write memory access is out of bounds.
 */
void Execution::cd_copy(ContextInterface& context,
                        MemoryAddress cd_size_offset,
                        MemoryAddress cd_offset,
                        MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::cd_copy");
    constexpr auto opcode = ExecutionOpCode::CALLDATACOPY;
    auto& memory = context.get_memory();
    const auto& cd_copy_size = memory.get(cd_size_offset); // Tag check u32
    const auto& cd_offset_read = memory.get(cd_offset);    // Tag check u32
    set_and_validate_inputs(opcode, { cd_copy_size, cd_offset_read });

    get_gas_tracker().consume_gas({ .l2_gas = cd_copy_size.as<uint32_t>(), .da_gas = 0 });

    try {
        data_copy.cd_copy(context, cd_copy_size.as<uint32_t>(), cd_offset_read.as<uint32_t>(), dst_addr);
    } catch (const DataCopyException& e) {
        throw OpcodeExecutionException("cd copy failed: " + std::string(e.what()));
    }
}

/**
 * @brief RETURNDATACOPY execution opcode handler: Copy return data from the current context to the parent context.
 *
 * @param context The context.
 * @param rd_size_offset The resolved address of the return data size value.
 * @param rd_offset The resolved address of the return data offset value.
 * @param dst_addr The resolved address of the destination memory location.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - rd_size_offset memory value tag: U32
 *        - rd_offset memory value tag: U32
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the data copy operation fails:
 *        - a read or write memory access is out of bounds.
 */
void Execution::rd_copy(ContextInterface& context,
                        MemoryAddress rd_size_offset,
                        MemoryAddress rd_offset,
                        MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::rd_copy");
    constexpr auto opcode = ExecutionOpCode::RETURNDATACOPY;
    auto& memory = context.get_memory();
    const auto& rd_copy_size = memory.get(rd_size_offset); // Tag check u32
    const auto& rd_offset_read = memory.get(rd_offset);    // Tag check u32
    set_and_validate_inputs(opcode, { rd_copy_size, rd_offset_read });

    get_gas_tracker().consume_gas({ .l2_gas = rd_copy_size.as<uint32_t>(), .da_gas = 0 });

    try {
        data_copy.rd_copy(context, rd_copy_size.as<uint32_t>(), rd_offset_read.as<uint32_t>(), dst_addr);
    } catch (const DataCopyException& e) {
        throw OpcodeExecutionException("rd copy failed: " + std::string(e.what()));
    }
}

/**
 * @brief RETURNDATASIZE execution opcode handler: Get the size of the return data.
 *
 * @param context The context.
 * @param dst_addr The resolved address of the output memory value (return data size).
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::rd_size(ContextInterface& context, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::rd_size");
    constexpr auto opcode = ExecutionOpCode::RETURNDATASIZE;
    auto& memory = context.get_memory();

    get_gas_tracker().consume_gas();

    // This is safe because the last_rd_size is tag checked on ret/revert to be U32
    MemoryValue rd_size = MemoryValue::from<uint32_t>(context.get_last_rd_size());
    memory.set(dst_addr, rd_size);
    set_output(opcode, rd_size);
}

/**
 * @brief RETURN execution opcode handler: Return from a contract.
 *        Sets the execution result to the return data size and offset, and halts the execution.
 *        The execution result is marked as successful.
 *
 * @param context The context.
 * @param ret_size_offset The resolved address of the return data size value.
 * @param ret_offset The resolved address of the return data offset value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - ret_size_offset memory value tag: U32
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::ret(ContextInterface& context, MemoryAddress ret_size_offset, MemoryAddress ret_offset)
{
    BB_BENCH_NAME("Execution::ret");
    constexpr auto opcode = ExecutionOpCode::RETURN;
    auto& memory = context.get_memory();
    const auto& rd_size = memory.get(ret_size_offset);
    set_and_validate_inputs(opcode, { rd_size });

    get_gas_tracker().consume_gas();

    set_execution_result({ .rd_offset = ret_offset,
                           .rd_size = rd_size.as<uint32_t>(),
                           .gas_used = context.get_gas_used(),
                           .success = true,
                           .halting_pc = context.get_pc(),
                           .halting_mode = HaltingMode::RETURN,
                           .halting_message = std::nullopt });

    context.halt();
}

/**
 * @brief REVERT execution opcode handler: Revert from a contract.
 *        Sets the execution result to the revert data size and offset, and halts the execution.
 *        The execution result is marked as unsuccessful.
 *
 * @param context The context.
 * @param rev_size_offset The resolved address of the revert data size value.
 * @param rev_offset The resolved address of the revert data offset value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - rev_size_offset memory value tag: U32
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::revert(ContextInterface& context, MemoryAddress rev_size_offset, MemoryAddress rev_offset)
{
    BB_BENCH_NAME("Execution::revert");
    constexpr auto opcode = ExecutionOpCode::REVERT;
    auto& memory = context.get_memory();
    const auto& rev_size = memory.get(rev_size_offset);
    set_and_validate_inputs(opcode, { rev_size });

    get_gas_tracker().consume_gas();

    set_execution_result({ .rd_offset = rev_offset,
                           .rd_size = rev_size.as<uint32_t>(),
                           .gas_used = context.get_gas_used(),
                           .success = false,
                           .halting_pc = context.get_pc(),
                           .halting_mode = HaltingMode::REVERT,
                           .halting_message = "Assertion failed: " });

    context.halt();
}

/**
 * @brief JUMP execution opcode handler: Jump to a new program counter.
 *        Next instruction will be executed at the new program counter.
 *
 * @param context The context.
 * @param loc The new program counter.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::jump(ContextInterface& context, uint32_t loc)
{
    BB_BENCH_NAME("Execution::jump");
    get_gas_tracker().consume_gas();

    context.set_next_pc(loc);
}

/**
 * @brief JUMPI execution opcode handler: Jump to a new program counter conditionally.
 *        Next instruction will be executed at the new program counter if the condition is true.
 *
 * @param context The context.
 * @param cond_addr The resolved address of the condition value.
 * @param loc The new program counter.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - cond_addr memory value tag: U1
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::jumpi(ContextInterface& context, MemoryAddress cond_addr, uint32_t loc)
{
    BB_BENCH_NAME("Execution::jumpi");
    constexpr auto opcode = ExecutionOpCode::JUMPI;
    auto& memory = context.get_memory();

    const auto& resolved_cond = memory.get(cond_addr);
    set_and_validate_inputs(opcode, { resolved_cond });

    get_gas_tracker().consume_gas();

    if (resolved_cond.as<uint1_t>().value() == 1) {
        context.set_next_pc(loc);
    }
}

/**
 * @brief INTERNALCALL execution opcode handler: Call a function in the current context.
 *        Pushes the current program counter onto the internal call stack and jumps to
 *        the target location to call the function at.
 *
 * @param context The context.
 * @param loc The target location to call the function at.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::internal_call(ContextInterface& context, uint32_t loc)
{
    BB_BENCH_NAME("Execution::internal_call");
    get_gas_tracker().consume_gas();

    auto& internal_call_stack_manager = context.get_internal_call_stack_manager();
    // The next pc is pushed onto the internal call stack. This will become return_pc later.
    internal_call_stack_manager.push(context.get_pc(), context.get_next_pc());
    context.set_next_pc(loc);
}

/**
 * @brief INTERNALRETURN execution opcode handler: Return from a function in the current context.
 *        Pops the current program counter from the internal call stack and jumps to the popped location.
 *
 * @param context The context.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the internal call stack is empty.
 */
void Execution::internal_return(ContextInterface& context)
{
    BB_BENCH_NAME("Execution::internal_return");
    get_gas_tracker().consume_gas();

    auto& internal_call_stack_manager = context.get_internal_call_stack_manager();
    try {
        auto next_pc = internal_call_stack_manager.pop();
        context.set_next_pc(next_pc);
    } catch (const InternalCallStackException& e) {
        // Re-throw
        throw OpcodeExecutionException("Internal return failed: " + std::string(e.what()));
    }
}

/**
 * @brief KECCAKF1600 execution opcode handler: Perform a Keccak permutation on the data.
 *
 * @param context The context.
 * @param dst_addr The resolved address of the destination memory location.
 * @param src_addr The resolved address of the source memory location.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the Keccak permutation fails:
 *        - a read or write memory access is out of bounds.
 *        - a tag error is detected.
 */
void Execution::keccak_permutation(ContextInterface& context, MemoryAddress dst_addr, MemoryAddress src_addr)
{
    BB_BENCH_NAME("Execution::keccak_permutation");
    get_gas_tracker().consume_gas();

    try {
        keccakf1600.permutation(context.get_memory(), dst_addr, src_addr);
    } catch (const KeccakF1600Exception& e) {
        throw OpcodeExecutionException("Keccak permutation failed: " + std::string(e.what()));
    }
}

/**
 * @brief DEBUGLOG execution opcode handler: Log a debug message.
 *        Logs a debug message to the debug logger if the level is enabled.
 *        Otherwise, it is a no-op.
 *
 * @param context The context.
 * @param level_offset The resolved address of the log level value.
 * @param message_offset The resolved address of the log message value.
 * @param fields_offset The resolved address of the log fields value.
 * @param fields_size_offset The resolved address of the log fields size value.
 * @param message_size The size of the log message.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::debug_log(ContextInterface& context,
                          MemoryAddress level_offset,
                          MemoryAddress message_offset,
                          MemoryAddress fields_offset,
                          MemoryAddress fields_size_offset,
                          uint16_t message_size)
{
    BB_BENCH_NAME("Execution::debug_log");
    get_gas_tracker().consume_gas();

    debug_log_component.debug_log(context.get_memory(),
                                  context.get_address(),
                                  level_offset,
                                  message_offset,
                                  message_size,
                                  fields_offset,
                                  fields_size_offset);
}

/**
 * @brief SUCCESSCOPY execution opcode handler: Copy the success flag to the destination memory location.
 *
 * @param context The context.
 * @param dst_addr The resolved address of the destination memory location.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::success_copy(ContextInterface& context, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::success_copy");
    constexpr auto opcode = ExecutionOpCode::SUCCESSCOPY;
    auto& memory = context.get_memory();

    get_gas_tracker().consume_gas();

    MemoryValue success = MemoryValue::from<uint1_t>(context.get_last_success());
    memory.set(dst_addr, success);
    set_output(opcode, success);
}

/**
 * @brief AND execution opcode handler: Perform a bitwise AND operation on the two input values.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value.
 * @param dst_addr The resolved address of the output memory value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the bitwise AND operation fails:
 *        - the tags of both inputs do not match
 *        - both inputs are field elements
 */
void Execution::and_op(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::and_op");
    constexpr auto opcode = ExecutionOpCode::AND;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });
    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = bitwise.and_op(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (const BitwiseException& e) {
        throw OpcodeExecutionException("Bitwise AND Exeception: " + std::string(e.what()));
    }
}

/**
 * @brief OR execution opcode handler: Perform a bitwise OR operation on the two input values.
 *
 *
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value.
 * @param dst_addr The resolved address of the output memory value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the bitwise OR operation fails:
 *        - the tags of both inputs do not match
 *        - both inputs are field elements
 */
void Execution::or_op(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::or_op");
    constexpr auto opcode = ExecutionOpCode::OR;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });
    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = bitwise.or_op(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (const BitwiseException& e) {
        throw OpcodeExecutionException("Bitwise OR Exception: " + std::string(e.what()));
    }
}

/**
 * @brief XOR execution opcode handler: Perform a bitwise XOR operation on the two input values.
 *
 * @param context The context.
 * @param a_addr The resolved address of the first input value.
 * @param b_addr The resolved address of the second input value.
 * @param dst_addr The resolved address of the output memory value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the bitwise XOR operation fails:
 *        - the tags of both inputs do not match
 *        - both inputs are field elements
 */
void Execution::xor_op(ContextInterface& context, MemoryAddress a_addr, MemoryAddress b_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::xor_op");
    constexpr auto opcode = ExecutionOpCode::XOR;
    auto& memory = context.get_memory();
    const MemoryValue a = memory.get(a_addr);
    const MemoryValue b = memory.get(b_addr);
    set_and_validate_inputs(opcode, { a, b });
    get_gas_tracker().consume_gas();

    try {
        MemoryValue c = bitwise.xor_op(a, b);
        memory.set(dst_addr, c);
        set_output(opcode, c);
    } catch (const BitwiseException& e) {
        throw OpcodeExecutionException("Bitwise XOR Exception: " + std::string(e.what()));
    }
}

/**
 * @brief SLOAD execution opcode handler: Load a value from the public data tree.
 *        Loads a value from the public data tree at the specified slot.
 *        The value is read from the public data tree and written to the destination memory address.
 *
 * @param context The context.
 * @param slot_addr The resolved address of the slot value.
 * @param contract_address_addr The resolved address of the contract address to read from.
 * @param dst_addr The resolved address of the output memory value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - the slot tag is not FF.
 *        - the contract_address tag is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::sload(ContextInterface& context,
                      MemoryAddress slot_addr,
                      MemoryAddress contract_address_addr,
                      MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::sload");
    constexpr auto opcode = ExecutionOpCode::SLOAD;

    auto& memory = context.get_memory();

    const auto& slot = memory.get(slot_addr);
    const auto& contract_address = memory.get(contract_address_addr);
    set_and_validate_inputs(opcode, { slot, contract_address });

    get_gas_tracker().consume_gas();

    auto value = MemoryValue::from<FF>(merkle_db.storage_read(contract_address.as<AztecAddress>(), slot.as<FF>()));

    memory.set(dst_addr, value);
    set_output(opcode, value);
}

/**
 * @brief SSTORE execution opcode handler: Store a value in the public data tree.
 *
 * @param context The context.
 * @param src_addr The resolved address of the source memory value.
 * @param slot_addr The resolved address of the slot value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at src_addr is not FF.
 *        - tag of the memory value at slot_addr is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the storage write operation fails:
 *        - the context is static.
 *        - the maximum number of public data writes has been reached.
 */
void Execution::sstore(ContextInterface& context, MemoryAddress src_addr, MemoryAddress slot_addr)
{
    BB_BENCH_NAME("Execution::sstore");
    constexpr auto opcode = ExecutionOpCode::SSTORE;

    auto& memory = context.get_memory();

    const auto& slot = memory.get(slot_addr);
    const auto& value = memory.get(src_addr);
    set_and_validate_inputs(opcode, { value, slot });

    bool was_slot_written_before = merkle_db.was_storage_written(context.get_address(), slot.as_ff());
    uint32_t da_gas_factor = static_cast<uint32_t>(!was_slot_written_before);
    get_gas_tracker().consume_gas({ .l2_gas = 0, .da_gas = da_gas_factor });

    if (context.get_is_static()) {
        throw OpcodeExecutionException(
            "SSTORE: Static call cannot update the state. Cannot write to storage in static context");
    }

    if (!was_slot_written_before &&
        merkle_db.get_tree_state().public_data_tree.counter == MAX_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX) {
        throw OpcodeExecutionException("SSTORE: Maximum number of data writes reached");
    }

    merkle_db.storage_write(context.get_address(), slot.as_ff(), value.as_ff(), false);
}

/**
 * @brief NOTEHASHEXISTS execution opcode handler: Check if a note hash exists
 *        in the note hash tree at the specified leaf index.
 *        The result (boolean value) is written to the destination memory address.
 *
 * @param context The context.
 * @param unique_note_hash_addr The resolved address of the unique note hash value.
 * @param leaf_index_addr The resolved address of the leaf index value.
 * @param dst_addr The resolved address of the output memory value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at unique_note_hash_addr is not FF.
 *        - tag of the memory value at leaf_index_addr is not U64.
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::note_hash_exists(ContextInterface& context,
                                 MemoryAddress unique_note_hash_addr,
                                 MemoryAddress leaf_index_addr,
                                 MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::note_hash_exists");
    constexpr auto opcode = ExecutionOpCode::NOTEHASHEXISTS;

    auto& memory = context.get_memory();
    const auto& unique_note_hash = memory.get(unique_note_hash_addr);
    const auto& leaf_index = memory.get(leaf_index_addr);
    set_and_validate_inputs(opcode, { unique_note_hash, leaf_index });

    get_gas_tracker().consume_gas();

    uint64_t leaf_index_value = leaf_index.as<uint64_t>();

    bool index_in_range = greater_than.gt(NOTE_HASH_TREE_LEAF_COUNT, leaf_index_value);

    MemoryValue value;

    if (index_in_range) {
        value = MemoryValue::from<uint1_t>(merkle_db.note_hash_exists(leaf_index_value, unique_note_hash.as<FF>()));
    } else {
        value = MemoryValue::from<uint1_t>(0);
    }

    memory.set(dst_addr, value);
    set_output(opcode, value);
}

/**
 * @brief NULLIFIEREXISTS execution opcode handler: Check if a siloed nullifier exists in the nullifier tree.
 *
 * @param context The context.
 * @param siloed_nullifier_offset The resolved address of the siloed nullifier value.
 * @param exists_offset The resolved address of the output memory value (boolean value U1).
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at nullifier_offset is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::nullifier_exists(ContextInterface& context,
                                 MemoryAddress siloed_nullifier_offset,
                                 MemoryAddress exists_offset)
{
    BB_BENCH_NAME("Execution::nullifier_exists");
    constexpr auto opcode = ExecutionOpCode::NULLIFIEREXISTS;
    auto& memory = context.get_memory();

    const auto& siloed_nullifier = memory.get(siloed_nullifier_offset);
    set_and_validate_inputs(opcode, { siloed_nullifier });

    get_gas_tracker().consume_gas();

    // Check siloed nullifier existence via MerkleDB
    auto exists = merkle_db.siloed_nullifier_exists(siloed_nullifier.as_ff());

    // Write result to memory
    // (assigns tag u1 to result)
    MemoryValue result = MemoryValue::from<uint1_t>(exists ? 1 : 0);
    memory.set(exists_offset, result);
    set_output(opcode, result);
}

/**
 * @brief EMITNULLIFIER execution opcode handler: Emit a nullifier to the nullifier tree.
 *
 * @param context The context.
 * @param nullifier_addr The resolved address of the nullifier value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at nullifier_addr is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the nullifier write operation fails:
 *        - the context is static.
 *        - the maximum number of nullifiers has been reached.
 *        - the nullifier already exists (collision).
 */
void Execution::emit_nullifier(ContextInterface& context, MemoryAddress nullifier_addr)
{
    BB_BENCH_NAME("Execution::emit_nullifier");
    constexpr auto opcode = ExecutionOpCode::EMITNULLIFIER;

    auto& memory = context.get_memory();
    const auto& nullifier = memory.get(nullifier_addr);
    set_and_validate_inputs(opcode, { nullifier });

    get_gas_tracker().consume_gas();

    if (context.get_is_static()) {
        throw OpcodeExecutionException(
            "EMITNULLIFIER: Static call cannot update the state. Cannot emit nullifier in static context");
    }

    if (merkle_db.get_tree_state().nullifier_tree.counter == MAX_NULLIFIERS_PER_TX) {
        throw OpcodeExecutionException("EMITNULLIFIER: Maximum number of nullifiers reached");
    }

    // Emit nullifier via MerkleDB.
    try {
        merkle_db.nullifier_write(context.get_address(), nullifier.as<FF>());
    } catch (const NullifierCollisionException& e) {
        throw OpcodeExecutionException(format("EMITNULLIFIER: ", e.what()));
    }
}

/**
 * @brief GETCONTRACTINSTANCE execution opcode handler: Get a contract instance.
 *        Gets a contract instance from the contract instance manager.
 *        The result is written to the destination memory address.
 *
 * @param context The context.
 * @param address_offset The resolved address of the contract address value.
 * @param dst_offset The resolved address of the output (2 memory values: exists flag U1 and member value FF).
 * @param member_enum The enum value of the member to get.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at address_offset is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the contract instance retrieval operation fails:
 *        - memory write out of bounds.
 *        - invalid member enum.
 */
void Execution::get_contract_instance(ContextInterface& context,
                                      MemoryAddress address_offset,
                                      MemoryAddress dst_offset,
                                      uint8_t member_enum)
{
    BB_BENCH_NAME("Execution::get_contract_instance");
    constexpr auto opcode = ExecutionOpCode::GETCONTRACTINSTANCE;
    auto& memory = context.get_memory();

    // Execution can still handle address memory read and tag checking
    const auto& address_value = memory.get(address_offset);
    set_and_validate_inputs(opcode, { address_value });

    AztecAddress contract_address = address_value.as<AztecAddress>();

    get_gas_tracker().consume_gas();

    // Call the dedicated opcode component to get the contract instance, validate the enum,
    // handle other errors, and perform the memory writes.
    try {
        get_contract_instance_component.get_contract_instance(memory, contract_address, dst_offset, member_enum);
    } catch (const GetContractInstanceException& e) {
        throw OpcodeExecutionException("GetContractInstance Exception: " + std::string(e.what()));
    }

    // No `set_output` here since the dedicated component handles memory writes.
}

/**
 * @brief EMITNOTEHASH execution opcode handler: Emit a note hash to the note hash tree.
 *
 * @param context The context.
 * @param note_hash_addr The resolved address of the note hash value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at note_hash_addr is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the note hash write operation fails:
 *        - the context is static.
 *        - the maximum number of note hashes has been reached.
 */
void Execution::emit_note_hash(ContextInterface& context, MemoryAddress note_hash_addr)
{
    BB_BENCH_NAME("Execution::emit_note_hash");
    constexpr auto opcode = ExecutionOpCode::EMITNOTEHASH;

    auto& memory = context.get_memory();
    const auto& note_hash = memory.get(note_hash_addr);
    set_and_validate_inputs(opcode, { note_hash });

    get_gas_tracker().consume_gas();

    if (context.get_is_static()) {
        throw OpcodeExecutionException(
            "EMITNOTEHASH: Static call cannot update the state. Cannot emit note hash in static context");
    }

    if (merkle_db.get_tree_state().note_hash_tree.counter == MAX_NOTE_HASHES_PER_TX) {
        throw OpcodeExecutionException("EMITNOTEHASH: Maximum number of note hashes reached");
    }

    merkle_db.note_hash_write(context.get_address(), note_hash.as<FF>());
}

/**
 * @brief L1TOL2MSGEXISTS execution opcode handler: Check if a L2 to L1 message exists in the
 *        L1 to L2 message tree at the specified leaf index.
 *        The result (boolean value) is written to the destination memory address.
 *
 * @param context The context.
 * @param msg_hash_addr The resolved address of the message hash value.
 * @param leaf_index_addr The resolved address of the leaf index value.
 * @param dst_addr The resolved address of the output memory value (boolean value U1).
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at msg_hash_addr is not FF.
 *        - tag of the memory value at leaf_index_addr is not U64.
 * @throws OutOfGasException if the gas limit is exceeded.
 */
void Execution::l1_to_l2_message_exists(ContextInterface& context,
                                        MemoryAddress msg_hash_addr,
                                        MemoryAddress leaf_index_addr,
                                        MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::l1_to_l2_message_exists");
    constexpr auto opcode = ExecutionOpCode::L1TOL2MSGEXISTS;

    auto& memory = context.get_memory();
    const auto& msg_hash = memory.get(msg_hash_addr);
    const auto& leaf_index = memory.get(leaf_index_addr);
    set_and_validate_inputs(opcode, { msg_hash, leaf_index });

    get_gas_tracker().consume_gas();

    uint64_t leaf_index_value = leaf_index.as<uint64_t>();

    bool index_in_range = greater_than.gt(L1_TO_L2_MSG_TREE_LEAF_COUNT, leaf_index_value);

    MemoryValue value;

    if (index_in_range) {
        value = MemoryValue::from<uint1_t>(merkle_db.l1_to_l2_msg_exists(leaf_index_value, msg_hash.as<FF>()));
    } else {
        value = MemoryValue::from<uint1_t>(0);
    }

    memory.set(dst_addr, value);
    set_output(opcode, value);
}

/**
 * @brief POSEIDON2PERMUTATION execution opcode handler: Perform a Poseidon2 permutation on the input value.
 *        The result is written to the destination memory address.
 *
 * @param context The context.
 * @param src_addr The resolved address of the input value.
 * @param dst_addr The resolved address of the output value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the Poseidon2 permutation operation fails:
 *        - memory write out of bounds.
 *        - invalid input tags (not FF).
 */
void Execution::poseidon2_permutation(ContextInterface& context, MemoryAddress src_addr, MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::poseidon2_permutation");
    get_gas_tracker().consume_gas();
    try {
        poseidon2.permutation(context.get_memory(), src_addr, dst_addr);
    } catch (const Poseidon2Exception& e) {
        throw OpcodeExecutionException("Poseidon2 permutation failed: " + std::string(e.what()));
    }
}

/**
 * @brief ECADD execution opcode handler: Perform an elliptic curve addition and
 *        write the result to the destination memory address.
 *
 * @param context The context.
 * @param p_x_addr The resolved address of the x coordinate of the first point.
 * @param p_y_addr The resolved address of the y coordinate of the first point.
 * @param q_x_addr The resolved address of the x coordinate of the second point.
 * @param q_y_addr The resolved address of the y coordinate of the second point.
 * @param dst_addr The resolved address of the destination memory address.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at p_x_addr is not FF.
 *        - tag of the memory value at p_y_addr is not FF.
 *        - tag of the memory value at q_x_addr is not FF.
 *        - tag of the memory value at q_y_addr is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the elliptic curve addition operation fails:
 *        - memory write out of bounds.
 *        - one of the input points is not on the curve.
 */
void Execution::ecc_add(ContextInterface& context,
                        MemoryAddress p_x_addr,
                        MemoryAddress p_y_addr,
                        MemoryAddress q_x_addr,
                        MemoryAddress q_y_addr,
                        MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::ecc_add");
    constexpr auto opcode = ExecutionOpCode::ECADD;
    auto& memory = context.get_memory();

    // Read the points from memory.
    const auto& p_x = memory.get(p_x_addr);
    const auto& p_y = memory.get(p_y_addr);

    const auto& q_x = memory.get(q_x_addr);
    const auto& q_y = memory.get(q_y_addr);

    set_and_validate_inputs(opcode, { p_x, p_y, q_x, q_y });
    get_gas_tracker().consume_gas();

    // Once inputs are tag checked the conversion to EmbeddedCurvePoint is safe, on curve checks are done in the add
    // method.
    EmbeddedCurvePoint p = EmbeddedCurvePoint(p_x.as_ff(), p_y.as_ff());
    EmbeddedCurvePoint q = EmbeddedCurvePoint(q_x.as_ff(), q_y.as_ff());

    try {
        embedded_curve.add(memory, p, q, dst_addr);
    } catch (const EccException& e) {
        throw OpcodeExecutionException("Embedded curve add failed: " + std::string(e.what()));
    }
}

/**
 * @brief TORADIXBE execution opcode handler: Convert a value to a radix-based representation.
 *        The result is written to the destination memory address.
 *
 * @param context The context.
 * @param value_addr The resolved address of the value value.
 * @param radix_addr The resolved address of the radix value.
 * @param num_limbs_addr The resolved address of the number of limbs value.
 * @param is_output_bits_addr The resolved address of the output bits value.
 * @param dst_addr The resolved address of the output memory values.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at value_addr is not FF.
 *        - tag of the memory value at radix_addr is not U32.
 *        - tag of the memory value at num_limbs_addr is not U32.
 *        - tag of the memory value at is_output_bits_addr is not U1.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the radix-based conversion operation fails:
 *        - memory write out of bounds.
 *        - invalid radix value (not within the valid range [2, 256]).
 *        - invalid number of limbs value (if num_limbs is zero, but the value is not zero).
 *        - invalid output bits value. (if is_output_bits is true, but the radix is not 2).
 *        - truncation error. (if the value cannot be decomposed into the requested number of limbs).
 */
void Execution::to_radix_be(ContextInterface& context,
                            MemoryAddress value_addr,
                            MemoryAddress radix_addr,
                            MemoryAddress num_limbs_addr,
                            MemoryAddress is_output_bits_addr, // Decides if output is U1 or U8
                            MemoryAddress dst_addr)
{
    BB_BENCH_NAME("Execution::to_radix_be");
    constexpr auto opcode = ExecutionOpCode::TORADIXBE;
    auto& memory = context.get_memory();

    const auto& value = memory.get(value_addr);                   // Field
    const auto& radix = memory.get(radix_addr);                   // U32
    const auto& num_limbs = memory.get(num_limbs_addr);           // U32
    const auto& is_output_bits = memory.get(is_output_bits_addr); // U1

    // Tag check the inputs
    {
        BB_BENCH_NAME("Execution::to_radix_be::set_and_validate_inputs");
        set_and_validate_inputs(opcode, { value, radix, num_limbs, is_output_bits });
    }

    // The range check for a valid radix (2 <= radix <= 256) is done in the gadget.
    // However, in order to compute the dynamic gas value we need to constrain the radix
    // to be <= 256 since the `get_p_limbs_per_radix` lookup table is only defined for the range [0, 256].
    // This does mean that the <= 256 check is duplicated - this can be optimized later.

    // The dynamic gas factor is the maximum of the num_limbs requested by the opcode and the number of limbs
    // the gadget that the field modulus, p, decomposes into given a radix (num_p_limbs).
    // See to_radix.pil for how these values impact the row count.

    // The lookup table of radix decomposed limbs of the modulus p is defined for radix values [0, 256],
    // so for any radix value greater than 256 we set num_p_limbs to 32 - with
    // the understanding the opcode will fail in the gadget (since the radix is invalid).
    uint32_t radix_value = radix.as<uint32_t>();
    uint32_t num_p_limbs = greater_than.gt(radix.as<uint32_t>(), 256)
                               ? 32
                               : static_cast<uint32_t>(get_p_limbs_per_radix_size(radix_value));

    // Compute the dynamic gas factor - done this way to trigger relevant circuit interactions
    if (greater_than.gt(num_limbs.as<uint32_t>(), num_p_limbs)) {
        get_gas_tracker().consume_gas({ .l2_gas = num_limbs.as<uint32_t>(), .da_gas = 0 });
    } else {
        get_gas_tracker().consume_gas({ .l2_gas = num_p_limbs, .da_gas = 0 });
    }

    try {
        // Call the gadget to perform the conversion.
        to_radix.to_be_radix(memory,
                             value.as_ff(),
                             radix.as<uint32_t>(),
                             num_limbs.as<uint32_t>(),
                             is_output_bits.as<uint1_t>().value() == 1,
                             dst_addr);
    } catch (const ToRadixException& e) {
        throw OpcodeExecutionException("ToRadixBe gadget failed: " + std::string(e.what()));
    }
}

/**
 * @brief EMITPUBLICLOG execution opcode handler: Emit a public log.
 *
 * @param context The context.
 * @param log_size_offset The resolved address of the log size value.
 * @param log_offset The resolved address of the log field values.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at log_size_offset is not U32.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the public log emission operation fails:
 *        - memory read out of bounds.
 *        - number of log fields exceeds the maximum allowed.
 *        - tags of the log memory values are not FF.
 *        - The current context is static.
 */
void Execution::emit_public_log(ContextInterface& context, MemoryAddress log_size_offset, MemoryAddress log_offset)
{
    BB_BENCH_NAME("Execution::emit_public_log");
    constexpr auto opcode = ExecutionOpCode::EMITPUBLICLOG;
    auto& memory = context.get_memory();

    const auto& log_size = memory.get(log_size_offset);
    set_and_validate_inputs(opcode, { log_size });
    uint32_t log_size_int = log_size.as<uint32_t>();

    get_gas_tracker().consume_gas({ .l2_gas = log_size_int, .da_gas = log_size_int });

    // Call the dedicated opcode component to emit the log
    try {
        emit_public_log_component.emit_public_log(memory, context, context.get_address(), log_offset, log_size_int);
    } catch (const EmitPublicLogException& e) {
        throw OpcodeExecutionException("EmitPublicLog Exception: " + std::string(e.what()));
    }
}

/**
 * @brief SENDL2TOL1MSG execution opcode handler: Send a L2 to L1 message.
 *
 * @param context The context.
 * @param recipient_addr The resolved address of the recipient value.
 * @param content_addr The resolved address of the content value.
 *
 * @throws RegisterValidationException if the tags of the input values do not match the expected tags:
 *        - tag of the memory value at recipient_addr is not FF.
 *        - tag of the memory value at content_addr is not FF.
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the L2 to L1 message send operation fails:
 *        - the maximum number of L2 to L1 messages has been reached.
 *        - the current context is static.
 */
void Execution::send_l2_to_l1_msg(ContextInterface& context, MemoryAddress recipient_addr, MemoryAddress content_addr)
{
    BB_BENCH_NAME("Execution::send_l2_to_l1_msg");
    constexpr auto opcode = ExecutionOpCode::SENDL2TOL1MSG;
    auto& memory = context.get_memory();

    const auto& recipient = memory.get(recipient_addr);
    const auto& content = memory.get(content_addr);
    set_and_validate_inputs(opcode, { recipient, content });

    get_gas_tracker().consume_gas();

    // We need to check this first, since the circuit will always lookup ff_gt it even if another opcode error happens.
    if (greater_than.gt(recipient, MemoryValue::from(FF(MAX_ETH_ADDRESS_VALUE)))) {
        throw OpcodeExecutionException("SENDL2TOL1MSG: Recipient address is too large");
    }

    if (context.get_is_static()) {
        throw OpcodeExecutionException(
            "SENDL2TOL1MSG: Static call cannot update the state. Cannot send L2 to L1 message in static context");
    }

    auto& side_effect_tracker = context.get_side_effect_tracker();
    const auto& side_effects = side_effect_tracker.get_side_effects();

    if (side_effects.l2_to_l1_messages.size() == MAX_L2_TO_L1_MSGS_PER_TX) {
        throw OpcodeExecutionException("SENDL2TOL1MSG: Maximum number of L2 to L1 messages reached");
    }

    side_effect_tracker.add_l2_to_l1_message(context.get_address(), EthAddress(recipient.as_ff()), content.as_ff());
}

/**
 * @brief SHA256COMPRESSION execution opcode handler: Perform a SHA256 compression
 *        on the input and state values. The result is written to the output memory address.
 *
 * @param context The context.
 * @param output_addr The resolved address of the output memory values.
 * @param state_addr The resolved address of the state value.
 * @param input_addr The resolved address of the input value.
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if the SHA256 compression operation fails:
 *        - memory read or write out of bounds (state, input, or output).
 *        - invalid state or input tags (not U32).
 */
void Execution::sha256_compression(ContextInterface& context,
                                   MemoryAddress output_addr,
                                   MemoryAddress state_addr,
                                   MemoryAddress input_addr)
{
    BB_BENCH_NAME("Execution::sha256_compression");
    get_gas_tracker().consume_gas();

    try {
        sha256.compression(context.get_memory(), state_addr, input_addr, output_addr);
    } catch (const Sha256CompressionException& e) {
        throw OpcodeExecutionException("Sha256 Compression failed: " + std::string(e.what()));
    }
}

/**
 * @brief BLAKE3COMPRESSION execution opcode handler: BLAKE3's compression function, truncated to the chaining
 *        value. Checks and reads its inputs in the same order as SHA256COMPRESSION.
 *
 * @param context The context.
 * @param output_addr The resolved address of the 8 output words.
 * @param cv_addr The resolved address of the 8-word chaining value.
 * @param block_addr The resolved address of the 16-word message block.
 * @param params_addr The resolved address of [counter_lo, counter_hi, block_len, flags].
 *
 * @throws OutOfGasException if the gas limit is exceeded.
 * @throws OpcodeExecutionException if an input or output range leaves the address space, or an input is not U32.
 */
void Execution::blake3_compression(ContextInterface& context,
                                   MemoryAddress output_addr,
                                   MemoryAddress cv_addr,
                                   MemoryAddress block_addr,
                                   MemoryAddress params_addr)
{
    BB_BENCH_NAME("Execution::blake3_compression");
    get_gas_tracker().consume_gas();

    if (static_cast<uint64_t>(cv_addr) + 7 > AVM_HIGHEST_MEM_ADDRESS ||
        static_cast<uint64_t>(block_addr) + 15 > AVM_HIGHEST_MEM_ADDRESS ||
        static_cast<uint64_t>(params_addr) + 3 > AVM_HIGHEST_MEM_ADDRESS ||
        static_cast<uint64_t>(output_addr) + 7 > AVM_HIGHEST_MEM_ADDRESS) {
        throw OpcodeExecutionException("Blake3 Compression failed: memory address out of range.");
    }

    auto& memory = context.get_memory();
    auto read_u32s = [&memory](MemoryAddress start, auto& out) {
        for (size_t i = 0; i < out.size(); ++i) {
            const MemoryValue& val = memory.get(static_cast<MemoryAddress>(start + i));
            if (val.get_tag() != MemoryTag::U32) {
                throw OpcodeExecutionException("Blake3 Compression failed: invalid tag for an input value.");
            }
            out[i] = val.as<uint32_t>();
        }
    };
    std::array<uint32_t, 8> cv;
    std::array<uint32_t, 16> block;
    std::array<uint32_t, 4> params;
    read_u32s(cv_addr, cv);
    read_u32s(block_addr, block);
    read_u32s(params_addr, params);

    const uint64_t counter = static_cast<uint64_t>(params[0]) | (static_cast<uint64_t>(params[1]) << 32);
    const std::array<uint32_t, 8> output = simulation::blake3_compression(cv, block, counter, params[2], params[3]);
    for (size_t i = 0; i < 8; ++i) {
        memory.set(static_cast<MemoryAddress>(output_addr + i), MemoryValue::from<uint32_t>(output[i]));
    }
}

/**
 * @brief Execute a top-level enqueued call.
 *
 * @param enqueued_call_context The unique pointer to a top-level enqueued call context.
 * This context interface is a top-level enqueued call context.
 *
 * @return EnqueuedCallResult: The result of the execution.
 *
 * NOTE: For the moment this trace is not returning the context back.
 */
EnqueuedCallResult Execution::execute(std::unique_ptr<ContextInterface> enqueued_call_context)
{
    BB_BENCH_NAME("Execution::execute");
    call_stack_metadata_collector.notify_enter_call(enqueued_call_context->get_address(),
                                                    0,
                                                    make_calldata_provider(*enqueued_call_context),
                                                    enqueued_call_context->get_is_static(),
                                                    enqueued_call_context->get_gas_limit());
    external_call_stack.push(std::move(enqueued_call_context));

    while (!external_call_stack.empty()) {
        // Throws CancelledException if cancelled. No-op when cancellation_token_ is nullptr (non-NAPI paths).
        if (cancellation_token_) {
            cancellation_token_->check_and_throw();
        }

        // We fix the context at this point. Even if the opcode changes the stack
        // we'll always use this in the loop.
        auto& context = *external_call_stack.top();

        // Default inputs and output initialization. This properly resets the values between two
        // opcode executions as well.
        inputs = {};
        output = MemoryValue::from_tag(static_cast<MemoryTag>(0), 0);

        // Members of the execution event which are set in the try block.
        Instruction instruction;
        AddressingEvent addressing_event;
        GasEvent gas_event;
        ExecutionError error = ExecutionError::NONE;

        // State before doing anything.
        const auto before_context_event = context.serialize_context_event();
        const auto next_context_id = context_provider.get_next_context_id();
        const auto pc = context.get_pc();

        try {
            // Temporality group 1: Bytecode retrieval. //

            // We try to get the bytecode id. This can throw if the contract is not deployed or if we have retrieved too
            // many unique class ids. Note: bytecode_id is tracked in context events, not in the top-level execution
            // event. It is already included in the before_context_event (defaulting to 0 on error/not-found).
            context.get_bytecode_manager().get_bytecode_id();

            // Temporality group 2: Instruction fetching and addressing. //

            // We try to fetch an instruction.
            instruction = context.get_bytecode_manager().read_instruction(pc);

            debug("@", pc, " ", instruction.to_string());
            context.set_next_pc(pc + static_cast<PC>(instruction.size_in_bytes()));
            // next_pc is overwritten in dispatch_opcode() for JUMP, JUMPI, INTERNALCALL, and INTERNALRETURN.

            // Resolve the operands.
            auto addressing = execution_components.make_addressing(addressing_event);
            std::vector<Operand> resolved_operands = addressing->resolve(instruction, context.get_memory());

            //// Temporality group 3+ starts ////
            //  Temporality group 3: Registers read. (triggered in each opcode (dispatch_opcode()) with
            //                                        set_and_validate_inputs(opcode, { ... });)
            //  Temporality group 4: Gas. (triggered in each opcode (dispatch_opcode()) with
            //                             get_gas_tracker().consume_gas();)
            //  Temporality group 5: Opcode execution. (in dispatch_opcode())
            //  Temporality group 6: Register write. (in dispatch_opcode())

            gas_tracker = execution_components.make_gas_tracker(gas_event, instruction, context);
            dispatch_opcode(instruction.get_exec_opcode(), context, resolved_operands);
        } catch (const BytecodeRetrievalError& e) {
            vinfo("Bytecode retrieval error:: ", e.what());
            error = ExecutionError::BYTECODE_RETRIEVAL;
            handle_exceptional_halt(context, e.what());
        } catch (const InstructionFetchingError& e) {
            vinfo("Instruction fetching error: ", e.what());
            error = ExecutionError::INSTRUCTION_FETCHING;
            handle_exceptional_halt(context, e.what());
        } catch (const AddressingException& e) {
            vinfo("Addressing exception: ", e.what());
            error = ExecutionError::ADDRESSING;
            handle_exceptional_halt(context, e.what());
        } catch (const RegisterValidationException& e) {
            vinfo("Register validation exception: ", e.what());
            error = ExecutionError::REGISTER_READ;
            handle_exceptional_halt(context, e.what());
        } catch (const OutOfGasException& e) {
            vinfo("Out of gas exception: ", e.what());
            error = ExecutionError::GAS;
            handle_exceptional_halt(context, e.what());
        } catch (const OpcodeExecutionException& e) {
            vinfo("Opcode execution exception: ", e.what());
            error = ExecutionError::OPCODE_EXECUTION;
            handle_exceptional_halt(context, e.what());
        } catch (const std::exception& e) {
            // This is a coding error, we should not get here.
            // All exceptions should fall in the above catch blocks.
            important("An unhandled exception occurred: ", e.what());
            throw;
        }

        // We always do what follows. "Finally".
        // Move on to the next pc.
        context.set_pc(context.get_next_pc());
        execution_id_manager.increment_execution_id();

        events.emit({
            .error = error,
            .wire_instruction = instruction,
            .inputs = get_inputs(),
            .output = get_output(),
            .next_context_id = next_context_id,
            .addressing_event = addressing_event,
            .before_context_event = before_context_event,
            .after_context_event = context.serialize_context_event(),
            .gas_event = gas_event,
        });

        // If the context has halted, we need to exit the external call.
        // The external call stack is expected to be popped.
        if (context.halted()) {
            handle_exit_call();
        }
    }

    const ExecutionResult& result = get_execution_result();
    return EnqueuedCallResult{
        .success = result.success,
        .gas_used = result.gas_used,
        .halting_mode = result.halting_mode,
        .halting_message = result.halting_message,
    };
}

/**
 * @brief Handle the entering of a call. This is called when a call is made from a context. This is a helper
 *        function for the CALL and STATICCALL opcodes.
 *
 * @param parent_context The parent context.
 * @param child_context The child context.
 */
void Execution::handle_enter_call(ContextInterface& parent_context, std::unique_ptr<ContextInterface> child_context)
{
    const auto& side_effects = parent_context.get_side_effect_tracker().get_side_effects();

    // Optionally collect call stack metadata.
    call_stack_metadata_collector.notify_enter_call(child_context->get_address(),
                                                    parent_context.get_pc(),
                                                    make_calldata_provider(*child_context),
                                                    child_context->get_is_static(),
                                                    child_context->get_gas_limit());

    const auto parent_bytecode_id = parent_context.get_bytecode_manager().get_retrieved_bytecode_id();
    BB_ASSERT(parent_bytecode_id.has_value(),
              "Bytecode should have been retrieved in the parent context if it issued a call");

    ctx_stack_events.emit({
        .id = parent_context.get_context_id(),
        .parent_id = parent_context.get_parent_id(),
        .entered_context_id = child_context->get_context_id(), // gets the context id of the child!
        .next_pc = parent_context.get_next_pc(),
        .msg_sender = parent_context.get_msg_sender(),
        .contract_addr = parent_context.get_address(),
        .bytecode_id = parent_bytecode_id.value(),
        .is_static = parent_context.get_is_static(),
        .parent_cd_addr = parent_context.get_parent_cd_addr(),
        .parent_cd_size = parent_context.get_parent_cd_size(),
        .parent_gas_used = parent_context.get_parent_gas_used(),
        .parent_gas_limit = parent_context.get_parent_gas_limit(),
        .internal_call_id = parent_context.get_internal_call_stack_manager().get_call_id(),
        .internal_call_return_id = parent_context.get_internal_call_stack_manager().get_return_call_id(),
        .next_internal_call_id = parent_context.get_internal_call_stack_manager().get_next_call_id(),
        .tree_states = merkle_db.get_tree_state(),
        .written_public_data_slots_tree_snapshot = parent_context.get_written_public_data_slots_tree_snapshot(),
        // Non-tree-tracked side effects
        .numPublicLogFields = side_effects.get_num_public_log_fields(),
        .numL2ToL1Messages = static_cast<uint32_t>(side_effects.l2_to_l1_messages.size()),
    });

    external_call_stack.push(std::move(child_context));
}

/**
 * @brief Handle the exiting of a call. This is called when a call returns, reverts or errors.
 */
void Execution::handle_exit_call()
{
    BB_BENCH_NAME("Execution::handle_exit_call");

    // NOTE: the current (child) context should not be modified here, since it was already emitted.
    std::unique_ptr<ContextInterface> child_context = std::move(external_call_stack.top());

    const ExecutionResult& result = get_execution_result();

    // Optionally collect call stack metadata.
    call_stack_metadata_collector.notify_exit_call(
        result.success,
        result.halting_pc,
        result.halting_message,
        make_return_data_provider(*child_context, result.rd_offset, result.rd_size),
        make_internal_call_stack_provider(child_context->get_internal_call_stack_manager()));

    external_call_stack.pop();

    // We only handle reverting/committing of nested calls. Enqueued calls are handled by TX execution.
    if (!external_call_stack.empty()) {
        // Note: committing or reverting the db here also commits or reverts the
        // tracked nullifiers, public writes dictionary, etc. These structures
        // "listen" to the db changes.
        if (result.success) {
            merkle_db.commit_checkpoint();
        } else {
            merkle_db.revert_checkpoint();
        }

        auto& parent_context = *external_call_stack.top();
        // was not top level, communicate with parent
        parent_context.set_last_rd_addr(result.rd_offset);
        parent_context.set_last_rd_size(result.rd_size);
        parent_context.set_last_success(result.success);
        // Safe since the nested context gas limit should be clamped to the available gas.
        parent_context.set_gas_used(result.gas_used + parent_context.get_gas_used());
        parent_context.set_child_context(std::move(child_context));

        BB_ASSERT_EQ(parent_context.get_checkpoint_id_at_creation(),
                     merkle_db.get_checkpoint_id(),
                     "Checkpoint id mismatch: gone back to the wrong db/context");
    }
    // Else: was top level. ExecutionResult is already set and that will be returned.
}

/**
 * @brief Handle the exceptional halt of a context. This is called when an exception is thrown during the execution
 *        of a context.
 *
 * @param context The context.
 * @param halting_message The halting message.
 */
void Execution::handle_exceptional_halt(ContextInterface& context, const std::string& halting_message)
{
    context.set_gas_used(context.get_gas_limit()); // Consume all gas.
    context.halt();
    set_execution_result({
        .rd_offset = 0,
        .rd_size = 0,
        .gas_used = context.get_gas_used(),
        .success = false,
        .halting_pc = context.get_pc(),
        .halting_mode = HaltingMode::EXCEPTIONAL_HALT,
        .halting_message = halting_message,
    });
}

/**
 * @brief Dispatch an opcode. This is the main function that dispatches the opcode to the appropriate handler.
 *
 * @param opcode The opcode to dispatch.
 * @param context The context.
 * @param resolved_operands The resolved operands.
 *
 */
void Execution::dispatch_opcode(ExecutionOpCode opcode,
                                ContextInterface& context,
                                const std::vector<Operand>& resolved_operands)
{
    BB_BENCH_NAME("Execution::dispatch_opcode");

    debug("Dispatching opcode: ", opcode, " (", static_cast<uint32_t>(opcode), ")");
    switch (opcode) {
    case ExecutionOpCode::ADD:
        call_with_operands(&Execution::add, context, resolved_operands);
        break;
    case ExecutionOpCode::SUB:
        call_with_operands(&Execution::sub, context, resolved_operands);
        break;
    case ExecutionOpCode::MUL:
        call_with_operands(&Execution::mul, context, resolved_operands);
        break;
    case ExecutionOpCode::DIV:
        call_with_operands(&Execution::div, context, resolved_operands);
        break;
    case ExecutionOpCode::FDIV:
        call_with_operands(&Execution::fdiv, context, resolved_operands);
        break;
    case ExecutionOpCode::EQ:
        call_with_operands(&Execution::eq, context, resolved_operands);
        break;
    case ExecutionOpCode::LT:
        call_with_operands(&Execution::lt, context, resolved_operands);
        break;
    case ExecutionOpCode::LTE:
        call_with_operands(&Execution::lte, context, resolved_operands);
        break;
    case ExecutionOpCode::NOT:
        call_with_operands(&Execution::op_not, context, resolved_operands);
        break;
    case ExecutionOpCode::SHL:
        call_with_operands(&Execution::shl, context, resolved_operands);
        break;
    case ExecutionOpCode::SHR:
        call_with_operands(&Execution::shr, context, resolved_operands);
        break;
    case ExecutionOpCode::CAST:
        call_with_operands(&Execution::cast, context, resolved_operands);
        break;
    case ExecutionOpCode::GETENVVAR:
        call_with_operands(&Execution::get_env_var, context, resolved_operands);
        break;
    case ExecutionOpCode::SET:
        call_with_operands(&Execution::set, context, resolved_operands);
        break;
    case ExecutionOpCode::MOV:
        call_with_operands(&Execution::mov, context, resolved_operands);
        break;
    case ExecutionOpCode::CALL:
        call_with_operands(&Execution::call, context, resolved_operands);
        break;
    case ExecutionOpCode::STATICCALL:
        call_with_operands(&Execution::static_call, context, resolved_operands);
        break;
    case ExecutionOpCode::RETURN:
        call_with_operands(&Execution::ret, context, resolved_operands);
        break;
    case ExecutionOpCode::REVERT:
        call_with_operands(&Execution::revert, context, resolved_operands);
        break;
    case ExecutionOpCode::JUMP:
        call_with_operands(&Execution::jump, context, resolved_operands);
        break;
    case ExecutionOpCode::JUMPI:
        call_with_operands(&Execution::jumpi, context, resolved_operands);
        break;
    case ExecutionOpCode::CALLDATACOPY:
        call_with_operands(&Execution::cd_copy, context, resolved_operands);
        break;
    case ExecutionOpCode::RETURNDATACOPY:
        call_with_operands(&Execution::rd_copy, context, resolved_operands);
        break;
    case ExecutionOpCode::INTERNALCALL:
        call_with_operands(&Execution::internal_call, context, resolved_operands);
        break;
    case ExecutionOpCode::INTERNALRETURN:
        call_with_operands(&Execution::internal_return, context, resolved_operands);
        break;
    case ExecutionOpCode::KECCAKF1600:
        call_with_operands(&Execution::keccak_permutation, context, resolved_operands);
        break;
    case ExecutionOpCode::SUCCESSCOPY:
        call_with_operands(&Execution::success_copy, context, resolved_operands);
        break;
    case ExecutionOpCode::RETURNDATASIZE:
        call_with_operands(&Execution::rd_size, context, resolved_operands);
        break;
    case ExecutionOpCode::DEBUGLOG:
        call_with_operands(&Execution::debug_log, context, resolved_operands);
        break;
    case ExecutionOpCode::AND:
        call_with_operands(&Execution::and_op, context, resolved_operands);
        break;
    case ExecutionOpCode::OR:
        call_with_operands(&Execution::or_op, context, resolved_operands);
        break;
    case ExecutionOpCode::XOR:
        call_with_operands(&Execution::xor_op, context, resolved_operands);
        break;
    case ExecutionOpCode::SLOAD:
        call_with_operands(&Execution::sload, context, resolved_operands);
        break;
    case ExecutionOpCode::SSTORE:
        call_with_operands(&Execution::sstore, context, resolved_operands);
        break;
    case ExecutionOpCode::NOTEHASHEXISTS:
        call_with_operands(&Execution::note_hash_exists, context, resolved_operands);
        break;
    case ExecutionOpCode::NULLIFIEREXISTS:
        call_with_operands(&Execution::nullifier_exists, context, resolved_operands);
        break;
    case ExecutionOpCode::EMITNULLIFIER:
        call_with_operands(&Execution::emit_nullifier, context, resolved_operands);
        break;
    case ExecutionOpCode::GETCONTRACTINSTANCE:
        call_with_operands(&Execution::get_contract_instance, context, resolved_operands);
        break;
    case ExecutionOpCode::EMITNOTEHASH:
        call_with_operands(&Execution::emit_note_hash, context, resolved_operands);
        break;
    case ExecutionOpCode::L1TOL2MSGEXISTS:
        call_with_operands(&Execution::l1_to_l2_message_exists, context, resolved_operands);
        break;
    case ExecutionOpCode::POSEIDON2PERM:
        call_with_operands(&Execution::poseidon2_permutation, context, resolved_operands);
        break;
    case ExecutionOpCode::ECADD:
        call_with_operands(&Execution::ecc_add, context, resolved_operands);
        break;
    case ExecutionOpCode::TORADIXBE:
        call_with_operands(&Execution::to_radix_be, context, resolved_operands);
        break;
    case ExecutionOpCode::EMITPUBLICLOG:
        call_with_operands(&Execution::emit_public_log, context, resolved_operands);
        break;
    case ExecutionOpCode::SENDL2TOL1MSG:
        call_with_operands(&Execution::send_l2_to_l1_msg, context, resolved_operands);
        break;
    case ExecutionOpCode::SHA256COMPRESSION:
        call_with_operands(&Execution::sha256_compression, context, resolved_operands);
        break;
    case ExecutionOpCode::BLAKE3COMPRESSION:
        call_with_operands(&Execution::blake3_compression, context, resolved_operands);
        break;
    default:
        // NOTE: Keep this a `std::runtime_error` so that the main loop panics.
        throw std::runtime_error("Tried to dispatch unknown execution opcode: " +
                                 std::to_string(static_cast<uint32_t>(opcode)));
    }
}

/**
 * @brief Call with operands. This is a template magic function to dispatch
 *        the opcode by deducing the number of arguments and types,
 *        and making the appropriate checks and casts.
 *
 * @param f The function to call.
 * @param context The context.
 * @param resolved_operands The resolved operands.
 */
template <typename... Ts>
inline void Execution::call_with_operands(void (Execution::*f)(ContextInterface&, Ts...),
                                          ContextInterface& context,
                                          const std::vector<Operand>& resolved_operands)
{
    // NOTE: Only asserting in debug builds because these convertions are in the hot path.
    BB_ASSERT_DEBUG(resolved_operands.size() == sizeof...(Ts), "Resolved operands size mismatch");
    auto operand_indices = std::make_index_sequence<sizeof...(Ts)>{};
    [f, this, &context, &resolved_operands]<std::size_t... Is>(std::index_sequence<Is...>) {
        // This helper handles operand conversion. In particular it converts enums to their underlying type first.
        [[maybe_unused]] auto convert_operand = []<typename T>(const Operand& op) -> T {
            if constexpr (std::is_enum_v<T>) {
                return static_cast<T>(op.to<std::underlying_type_t<T>>());
            } else {
                return op.to<T>();
            }
        };
        (this->*f)(context, convert_operand.template operator()<std::decay_t<Ts>>(resolved_operands.at(Is))...);
    }(operand_indices);
}

/**
 * @brief Set the register inputs and validate the tags. The tag information
 *        is taken from the instruction info database.
 *
 * @param opcode The opcode.
 * @param inputs The inputs.
 */
void Execution::set_and_validate_inputs(ExecutionOpCode opcode, const std::vector<MemoryValue>& inputs)
{
    const auto& register_info = instruction_info_db.get(opcode).register_info;
    // NOTE: Only asserting in debug builds because these convertions are in the hot path.
    BB_ASSERT_DEBUG(inputs.size() == register_info.num_inputs(), "Inputs size mismatch");
    this->inputs = inputs;
    for (size_t i = 0; i < register_info.num_inputs(); i++) {
        if (register_info.expected_tag(i) && register_info.expected_tag(i) != this->inputs.at(i).get_tag()) {
            throw RegisterValidationException(format("Input ",
                                                     i,
                                                     " tag ",
                                                     std::to_string(this->inputs.at(i).get_tag()),
                                                     " does not match expected tag ",
                                                     std::to_string(*register_info.expected_tag(i))));
        }
    }
}

/**
 * @brief Set the output register.
 *
 * @param opcode The opcode.
 * @param output The output.
 */
void Execution::set_output(ExecutionOpCode opcode, const MemoryValue& output)
{
    const auto& register_info = instruction_info_db.get(opcode).register_info;
    // NOTE: Only asserting in debug builds because these convertions are in the hot path.
    BB_ASSERT_DEBUG(register_info.num_outputs() == 1, "Outputs size mismatch");
    this->output = output;
}

} // namespace bb::avm2::simulation
