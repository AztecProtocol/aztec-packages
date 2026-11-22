//! The interpreter: runs an enqueued call and its nested calls to completion.
//!
//! Nested calls live on an explicit stack of frames, so native stack use does not grow with call
//! depth. An instruction that fails halts its call exceptionally: the call consumes all its gas
//! and its state changes are reverted by its caller.

use alloc::vec::Vec;

use aztec_crypto::advice::Advisor;
use aztec_crypto::{Fr, Point, keccakf1600, sha256_compression};

use crate::addressing;
use crate::alu;
use crate::context::{CallResult, Calldata, Frame};
use crate::contracts::Bytecodes;
use crate::db::{ContractDb, MerkleDb};
use crate::errors::{ExecutionError, OpcodeError, SimulationError, StepError};
use crate::gas;
use crate::instruction::{MAX_ADDRESSES, Op};
use crate::instruction_cache::CachedInstruction;
use crate::memory::{Memory, MemoryAddress};
use crate::opcodes::ExecSpec;
use crate::simulate::BatchCache;
use crate::tagged_value::TaggedValue;
use crate::to_radix;
use crate::world_state::WorldState;
use aztec_core::constants::{
    AVM_HIGHEST_MEM_ADDRESS, FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH, L1_TO_L2_MSG_TREE_LEAF_COUNT,
    MAX_ETH_ADDRESS_VALUE, MAX_L2_TO_L1_MSGS_PER_TX, MAX_NOTE_HASHES_PER_TX, MAX_NULLIFIERS_PER_TX,
    MAX_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX, NOTE_HASH_TREE_LEAF_COUNT, PUBLIC_LOG_HEADER_LENGTH,
};
use aztec_core::hashing::HashMemo;
use aztec_core::types::{
    AztecAddress, Gas, GlobalVariables, ProtocolContracts, PublicLog, ScopedL2ToL1Message,
};

/// The size of the address space.
const MEMORY_SIZE: u64 = AVM_HIGHEST_MEM_ADDRESS as u64 + 1;

const KECCAK_STATE_SIZE: u32 = 25;

/// The most call contexts a transaction can create.
const MAX_CONTEXTS: u32 = u16::MAX as u32;

/// An enqueued call to execute.
pub struct EnqueuedCall<'tx> {
    pub address: AztecAddress,
    pub msg_sender: AztecAddress,
    pub transaction_fee: Fr,
    pub is_static: bool,
    pub calldata: &'tx [Fr],
    pub gas_limit: Gas,
    pub gas_used: Gas,
}

/// What an instruction did to the call stack.
enum Effect<'tx> {
    Continue,
    Halt(CallResult),
    Call(alloc::boxed::Box<Frame<'tx>>),
    /// The call's bytecode is empty: it returns nothing at once, having run no instruction.
    EmptyBytecode,
}

/// The transaction-wide state shared by all calls.
pub struct Machine<'tx, C, M> {
    pub contract_db: C,
    pub world: WorldState<M>,
    pub bytecodes: Bytecodes<'tx>,
    pub hashes: &'tx mut HashMemo,
    pub globals: &'tx GlobalVariables,
    pub protocol_contracts: &'tx ProtocolContracts,
    /// Where field inverses are computed (see [`aztec_crypto::advice`]).
    advisor: &'tx dyn Advisor,
    contexts_created: u32,
    pub instructions_executed: u64,
}

fn halt<T>(e: impl Into<OpcodeError>) -> Result<T, StepError> {
    Err(StepError::Halt(e.into()))
}

fn check_inputs(spec: &ExecSpec, inputs: &[TaggedValue]) -> Result<(), StepError> {
    for (expected, value) in spec.inputs.iter().zip(inputs) {
        if expected.is_some_and(|tag| tag != value.tag()) {
            return halt(OpcodeError::RegisterValidation);
        }
    }
    Ok(())
}

/// Counts a new call context in `contexts_created`; an error past the transaction's limit.
fn new_context_id(contexts_created: &mut u32) -> Result<(), SimulationError> {
    *contexts_created += 1;
    if *contexts_created > MAX_CONTEXTS {
        return Err(SimulationError::Assertion("too many call contexts"));
    }
    Ok(())
}

/// Whether the `len` cells starting at `start` are addressable.
fn range_fits(start: MemoryAddress, len: u64) -> bool {
    u64::from(start) + len <= MEMORY_SIZE
}

/// Copies `size` values from a source of `src_size` values at `src_offset` (an address in the
/// source memory) starting at index `index`, into `dst`. Indices past the source, or whose address
/// would leave the address space, read as zero. Every copied value is written as a field element.
fn copy_data(
    memory: &mut Memory,
    dst: MemoryAddress,
    size: u32,
    index: u32,
    src_offset: MemoryAddress,
    src_size: u64,
    read: impl Fn(u64) -> Fr,
) -> Result<(), ExecutionError> {
    if !range_fits(dst, u64::from(size)) {
        return Err(ExecutionError::MemoryOutOfRange);
    }
    let mut readable = (u64::from(index) + u64::from(size)).min(src_size);
    if readable + u64::from(src_offset) > MEMORY_SIZE {
        readable = MEMORY_SIZE - u64::from(src_offset);
    }
    for i in 0..size {
        let source_index = u64::from(index) + u64::from(i);
        let value = if source_index < readable { read(source_index) } else { Fr::ZERO };
        memory.set(dst.wrapping_add(i), TaggedValue::FF(value));
    }
    Ok(())
}

impl<'tx, C: ContractDb, M: MerkleDb> Machine<'tx, C, M> {
    pub fn new(
        contract_db: C,
        world: WorldState<M>,
        batch: &'tx mut BatchCache,
        globals: &'tx GlobalVariables,
        protocol_contracts: &'tx ProtocolContracts,
        advisor: &'tx dyn Advisor,
    ) -> Machine<'tx, C, M> {
        Machine {
            contract_db,
            world,
            bytecodes: Bytecodes::new(&mut batch.bytecodes),
            hashes: &mut batch.hashes,
            globals,
            protocol_contracts,
            advisor,
            contexts_created: 0,
            instructions_executed: 0,
        }
    }

    /// Executes an enqueued call and every call it makes.
    pub fn execute(&mut self, call: EnqueuedCall<'tx>) -> Result<CallResult, SimulationError> {
        new_context_id(&mut self.contexts_created)?;
        let checkpoint_id = self.world.checkpoint_id();
        let mut stack: Vec<Frame<'tx>> = alloc::vec![Frame::new(
            call.address,
            call.msg_sender,
            call.transaction_fee,
            call.is_static,
            Calldata::Enqueued(call.calldata),
            call.gas_limit,
            call.gas_used,
            checkpoint_id,
        )];
        let mut result = CallResult::default();

        while let Some((frame, callers)) = stack.split_last_mut() {
            let caller_memory = callers.last().map(|caller| &caller.memory);

            // Run the current call until it makes a call or halts.
            let effect = loop {
                let effect = match self.step(frame, caller_memory) {
                    Ok(Effect::EmptyBytecode) => {
                        frame.halted = true;
                        break Effect::Halt(CallResult {
                            success: true,
                            gas_used: frame.gas_used,
                            rd_offset: 0,
                            rd_size: 0,
                        });
                    }
                    Ok(effect) => effect,
                    Err(StepError::Halt(_)) => {
                        frame.gas_used = frame.gas_limit;
                        Effect::Halt(CallResult {
                            success: false,
                            gas_used: frame.gas_used,
                            rd_offset: 0,
                            rd_size: 0,
                        })
                    }
                    Err(StepError::Fatal(e)) => return Err(e),
                };
                frame.pc = frame.next_pc;
                self.instructions_executed += 1;
                if !matches!(effect, Effect::Continue) {
                    break effect;
                }
            };

            match effect {
                Effect::Continue | Effect::EmptyBytecode => {}
                Effect::Call(child) => stack.push(*child),
                Effect::Halt(call_result) => {
                    result = call_result;
                    let child = stack.pop();
                    if let Some(caller) = stack.last_mut() {
                        if result.success {
                            self.world.commit_checkpoint()?;
                        } else {
                            self.world.revert_checkpoint()?;
                        }
                        caller.last_child.rd_offset = result.rd_offset;
                        caller.last_child.rd_size = result.rd_size;
                        caller.last_child.success = result.success;
                        caller.last_child.memory = child.map(|c| c.memory);
                        caller.gas_used = Gas {
                            l2_gas: caller.gas_used.l2_gas.wrapping_add(result.gas_used.l2_gas),
                            da_gas: caller.gas_used.da_gas.wrapping_add(result.gas_used.da_gas),
                        };
                        if caller.checkpoint_id != self.world.checkpoint_id() {
                            return Err(SimulationError::Assertion(
                                "returned to a context at another checkpoint",
                            ));
                        }
                    }
                }
            }
        }
        Ok(result)
    }

    fn charge(
        frame: &mut Frame<'tx>,
        spec: &ExecSpec,
        addressing_gas: u32,
        dynamic: Gas,
    ) -> Result<(), StepError> {
        frame.gas_used =
            gas::charge(frame.gas_used, frame.gas_limit, &spec.gas, addressing_gas, dynamic)
                .ok_or(StepError::Halt(OpcodeError::OutOfGas))?;
        Ok(())
    }

    /// Fetches, decodes and executes the instruction at the frame's program counter.
    fn step(
        &mut self,
        frame: &mut Frame<'tx>,
        caller_memory: Option<&Memory>,
    ) -> Result<Effect<'tx>, StepError> {
        let bytecode = match frame.bytecode {
            Some(index) => index,
            None => {
                let index = self.bytecodes.retrieve(
                    &self.contract_db,
                    &mut self.world,
                    self.protocol_contracts,
                    &frame.address,
                    self.globals.timestamp,
                    self.advisor,
                )?;
                frame.bytecode = Some(index);
                if self.bytecodes.is_empty(index) {
                    return Ok(Effect::EmptyBytecode);
                }
                index
            }
        };
        let CachedInstruction { instruction, spec, addressing_gas, size } =
            self.bytecodes.instruction(bytecode, frame.pc)?;
        frame.next_pc = frame.pc.wrapping_add(*size);

        let mut addresses = instruction.addresses;
        let num_addresses = usize::from(spec.num_addresses).min(MAX_ADDRESSES);
        if let Some(operands) = addresses.get_mut(..num_addresses) {
            addressing::resolve(instruction.addressing_mode, operands, &frame.memory)?;
        }
        let [a0, a1, a2, a3, a4] = addresses;
        let charge = |frame: &mut Frame<'tx>, dynamic: Gas| {
            Self::charge(frame, spec, *addressing_gas, dynamic)
        };
        let no_dynamic = Gas::default();

        macro_rules! binary {
            ($f:expr) => {{
                let (a, b) = (frame.memory.get(a0), frame.memory.get(a1));
                check_inputs(spec, &[a, b])?;
                charge(frame, no_dynamic)?;
                frame.memory.set(a2, $f(a, b)?);
                Ok(Effect::Continue)
            }};
        }

        match instruction.op {
            Op::Add => binary!(alu::add),
            Op::Sub => binary!(alu::sub),
            Op::Mul => binary!(alu::mul),
            Op::Div => binary!(alu::div),
            Op::FDiv => binary!(|a, b| alu::fdiv(a, b, self.advisor)),
            Op::Eq => binary!(alu::eq),
            Op::Lt => binary!(alu::lt),
            Op::Lte => binary!(alu::lte),
            Op::And => binary!(alu::and),
            Op::Or => binary!(alu::or),
            Op::Xor => binary!(alu::xor),
            Op::Shl => binary!(alu::shl),
            Op::Shr => binary!(alu::shr),
            Op::Not => {
                let a = frame.memory.get(a0);
                check_inputs(spec, &[a])?;
                charge(frame, no_dynamic)?;
                frame.memory.set(a1, alu::not(a)?);
                Ok(Effect::Continue)
            }
            Op::Cast { tag } => {
                let a = frame.memory.get(a0);
                check_inputs(spec, &[a])?;
                charge(frame, no_dynamic)?;
                frame.memory.set(a1, TaggedValue::from_tag_truncating(tag, a.to_fr()));
                Ok(Effect::Continue)
            }
            Op::Set { tag, value } => {
                charge(frame, no_dynamic)?;
                frame.memory.set(a0, TaggedValue::from_tag_truncating(tag, value));
                Ok(Effect::Continue)
            }
            Op::Mov => {
                let a = frame.memory.get(a0);
                check_inputs(spec, &[a])?;
                charge(frame, no_dynamic)?;
                frame.memory.set(a1, a);
                Ok(Effect::Continue)
            }
            Op::GetEnvVar { var } => {
                charge(frame, no_dynamic)?;
                let g = self.globals;
                let value = match var {
                    0 => TaggedValue::FF(frame.address),
                    1 => TaggedValue::FF(frame.msg_sender),
                    2 => TaggedValue::FF(frame.transaction_fee),
                    3 => TaggedValue::FF(g.chain_id),
                    4 => TaggedValue::FF(g.version),
                    5 => TaggedValue::U32(g.block_number),
                    6 => TaggedValue::U64(g.timestamp),
                    7 => TaggedValue::U128(g.gas_fees.fee_per_l2_gas),
                    8 => TaggedValue::U128(g.gas_fees.fee_per_da_gas),
                    9 => TaggedValue::U1(frame.is_static),
                    10 => TaggedValue::U32(frame.gas_left().l2_gas),
                    11 => TaggedValue::U32(frame.gas_left().da_gas),
                    _ => return halt(ExecutionError::InvalidEnvironmentVariable),
                };
                frame.memory.set(a0, value);
                Ok(Effect::Continue)
            }
            Op::CalldataCopy | Op::ReturndataCopy => {
                let (size, index) = (frame.memory.get(a0), frame.memory.get(a1));
                check_inputs(spec, &[size, index])?;
                let (size, index) = (size.low_u32(), index.low_u32());
                charge(frame, Gas { l2_gas: size, da_gas: 0 })?;
                if instruction.op == Op::CalldataCopy {
                    let calldata = frame.calldata;
                    let (offset, src_size) = (calldata.offset(), calldata.size());
                    let read = |i: u64| match calldata {
                        Calldata::Enqueued(data) => usize::try_from(i)
                            .ok()
                            .and_then(|i| data.get(i))
                            .copied()
                            .unwrap_or_default(),
                        Calldata::Nested { offset, .. } => caller_memory
                            .map(|m| m.get(offset.wrapping_add(i as u32)).to_fr())
                            .unwrap_or_default(),
                    };
                    copy_data(&mut frame.memory, a2, size, index, offset, src_size, read)?;
                } else {
                    let child = &frame.last_child;
                    let (offset, src_size) = (child.rd_offset, u64::from(child.rd_size));
                    let child_memory = child.memory.as_ref();
                    let read = |i: u64| {
                        child_memory
                            .map(|m| m.get(offset.wrapping_add(i as u32)).to_fr())
                            .unwrap_or_default()
                    };
                    let mut memory = core::mem::take(&mut frame.memory);
                    let copied = copy_data(&mut memory, a2, size, index, offset, src_size, read);
                    frame.memory = memory;
                    copied?;
                }
                Ok(Effect::Continue)
            }
            Op::SuccessCopy => {
                charge(frame, no_dynamic)?;
                frame.memory.set(a0, TaggedValue::U1(frame.last_child.success));
                Ok(Effect::Continue)
            }
            Op::ReturndataSize => {
                charge(frame, no_dynamic)?;
                frame.memory.set(a0, TaggedValue::U32(frame.last_child.rd_size));
                Ok(Effect::Continue)
            }
            Op::Jump { target } => {
                charge(frame, no_dynamic)?;
                frame.next_pc = target;
                Ok(Effect::Continue)
            }
            Op::JumpI { target } => {
                let cond = frame.memory.get(a0);
                check_inputs(spec, &[cond])?;
                charge(frame, no_dynamic)?;
                if cond == TaggedValue::U1(true) {
                    frame.next_pc = target;
                }
                Ok(Effect::Continue)
            }
            Op::InternalCall { target } => {
                charge(frame, no_dynamic)?;
                frame.internal_calls.push(frame.next_pc);
                frame.next_pc = target;
                Ok(Effect::Continue)
            }
            Op::InternalReturn => {
                charge(frame, no_dynamic)?;
                frame.next_pc =
                    frame.internal_calls.pop().ok_or(ExecutionError::InternalCallStackEmpty)?;
                Ok(Effect::Continue)
            }
            Op::Return | Op::Revert => {
                let size = frame.memory.get(a0);
                check_inputs(spec, &[size])?;
                charge(frame, no_dynamic)?;
                frame.halted = true;
                Ok(Effect::Halt(CallResult {
                    success: instruction.op == Op::Return,
                    gas_used: frame.gas_used,
                    rd_offset: a1,
                    rd_size: size.low_u32(),
                }))
            }
            Op::Call | Op::StaticCall => {
                let inputs = [
                    frame.memory.get(a0),
                    frame.memory.get(a1),
                    frame.memory.get(a2),
                    frame.memory.get(a3),
                ];
                check_inputs(spec, &inputs)?;
                charge(frame, no_dynamic)?;
                let [l2_gas, da_gas, address, args_size] = inputs;
                let allocated = Gas { l2_gas: l2_gas.low_u32(), da_gas: da_gas.low_u32() };
                let gas_limit = gas::limit_for_call(frame.gas_left(), allocated);
                self.world.create_checkpoint()?;
                new_context_id(&mut self.contexts_created)?;
                let is_static = instruction.op == Op::StaticCall || frame.is_static;
                Ok(Effect::Call(alloc::boxed::Box::new(Frame::new(
                    address.to_fr(),
                    frame.address,
                    frame.transaction_fee,
                    is_static,
                    Calldata::Nested { offset: a4, size: args_size.low_u32() },
                    gas_limit,
                    Gas::default(),
                    self.world.checkpoint_id(),
                ))))
            }
            Op::DebugLog { .. } => {
                charge(frame, no_dynamic)?;
                Ok(Effect::Continue)
            }
            Op::SLoad => {
                let (slot, address) = (frame.memory.get(a0), frame.memory.get(a1));
                check_inputs(spec, &[slot, address])?;
                charge(frame, no_dynamic)?;
                let leaf_slot = self.hashes.leaf_slot(&address.to_fr(), &slot.to_fr());
                let value = self.world.leaf_slot_read(&leaf_slot)?;
                frame.memory.set(a2, TaggedValue::FF(value));
                Ok(Effect::Continue)
            }
            Op::SStore => {
                let (value, slot) = (frame.memory.get(a0), frame.memory.get(a1));
                check_inputs(spec, &[value, slot])?;
                let (value, slot) = (value.to_fr(), slot.to_fr());
                let leaf_slot = self.hashes.leaf_slot(&frame.address, &slot);
                let written_before = self.world.was_leaf_slot_written(&leaf_slot);
                charge(frame, Gas { l2_gas: 0, da_gas: u32::from(!written_before) })?;
                if frame.is_static {
                    return halt(ExecutionError::StaticCallViolation);
                }
                if !written_before
                    && self.world.written_slots_count() == MAX_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX
                {
                    return halt(ExecutionError::SideEffectLimitReached);
                }
                self.world.leaf_slot_write(&leaf_slot, &value, false)?;
                Ok(Effect::Continue)
            }
            Op::NoteHashExists | Op::L1ToL2MsgExists => {
                let (hash, leaf_index) = (frame.memory.get(a0), frame.memory.get(a1));
                check_inputs(spec, &[hash, leaf_index])?;
                charge(frame, no_dynamic)?;
                let leaf_index = leaf_index.low_u128() as u64;
                let exists = if instruction.op == Op::NoteHashExists {
                    leaf_index < NOTE_HASH_TREE_LEAF_COUNT
                        && self.world.note_hash_exists(leaf_index, &hash.to_fr())?
                } else {
                    leaf_index < L1_TO_L2_MSG_TREE_LEAF_COUNT
                        && self.world.l1_to_l2_msg_exists(leaf_index, &hash.to_fr())?
                };
                frame.memory.set(a2, TaggedValue::U1(exists));
                Ok(Effect::Continue)
            }
            Op::EmitNoteHash => {
                let note_hash = frame.memory.get(a0);
                check_inputs(spec, &[note_hash])?;
                charge(frame, no_dynamic)?;
                if frame.is_static {
                    return halt(ExecutionError::StaticCallViolation);
                }
                if self.world.note_hash_count() == MAX_NOTE_HASHES_PER_TX {
                    return halt(ExecutionError::SideEffectLimitReached);
                }
                self.world.note_hash_write(&frame.address, &note_hash.to_fr())?;
                Ok(Effect::Continue)
            }
            Op::NullifierExists => {
                let nullifier = frame.memory.get(a0);
                check_inputs(spec, &[nullifier])?;
                charge(frame, no_dynamic)?;
                let exists = self.world.siloed_nullifier_exists(&nullifier.to_fr())?;
                frame.memory.set(a1, TaggedValue::U1(exists));
                Ok(Effect::Continue)
            }
            Op::EmitNullifier => {
                let nullifier = frame.memory.get(a0);
                check_inputs(spec, &[nullifier])?;
                charge(frame, no_dynamic)?;
                if frame.is_static {
                    return halt(ExecutionError::StaticCallViolation);
                }
                if self.world.nullifier_count() == MAX_NULLIFIERS_PER_TX {
                    return halt(ExecutionError::SideEffectLimitReached);
                }
                if !self.world.nullifier_write(&frame.address, &nullifier.to_fr())? {
                    return halt(ExecutionError::NullifierCollision);
                }
                Ok(Effect::Continue)
            }
            Op::GetContractInstance { member } => {
                let address = frame.memory.get(a0);
                check_inputs(spec, &[address])?;
                charge(frame, no_dynamic)?;
                if a1 == AVM_HIGHEST_MEM_ADDRESS {
                    return halt(ExecutionError::MemoryOutOfRange);
                }
                if member > 3 {
                    return halt(ExecutionError::InvalidContractInstanceMember);
                }
                let instance = self.bytecodes.contract_instance(
                    &self.contract_db,
                    &mut self.world,
                    self.protocol_contracts,
                    &address.to_fr(),
                    self.globals.timestamp,
                    self.advisor,
                )?;
                let value = instance.map_or(Fr::ZERO, |i| match member {
                    0 => i.deployer,
                    1 => i.current_contract_class_id,
                    2 => i.initialization_hash,
                    _ => i.immutables_hash,
                });
                frame.memory.set(a1, TaggedValue::U1(instance.is_some()));
                frame.memory.set(a1 + 1, TaggedValue::FF(value));
                Ok(Effect::Continue)
            }
            Op::EmitPublicLog => {
                let size = frame.memory.get(a0);
                check_inputs(spec, &[size])?;
                let size = size.low_u32();
                charge(frame, Gas { l2_gas: size, da_gas: size })?;
                let offset = a1;
                if !range_fits(offset, u64::from(size)) {
                    return halt(ExecutionError::MemoryOutOfRange);
                }
                let fields_after = u64::from(self.world.side_effects().public_log_fields)
                    + u64::from(PUBLIC_LOG_HEADER_LENGTH)
                    + u64::from(size);
                if fields_after > FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH as u64 {
                    return halt(ExecutionError::SideEffectLimitReached);
                }
                let mut fields = Vec::new();
                for i in 0..size {
                    match frame.memory.get(offset + i) {
                        TaggedValue::FF(v) => fields.push(v),
                        _ => return halt(OpcodeError::RegisterValidation),
                    }
                }
                if frame.is_static {
                    return halt(ExecutionError::StaticCallViolation);
                }
                self.world.add_public_log(PublicLog { fields, contract_address: frame.address });
                Ok(Effect::Continue)
            }
            Op::SendL2ToL1Msg => {
                let (recipient, content) = (frame.memory.get(a0), frame.memory.get(a1));
                check_inputs(spec, &[recipient, content])?;
                charge(frame, no_dynamic)?;
                let recipient = recipient.to_fr();
                if recipient.gt(&MAX_ETH_ADDRESS_VALUE) {
                    return halt(ExecutionError::Other);
                }
                if frame.is_static {
                    return halt(ExecutionError::StaticCallViolation);
                }
                if self.world.side_effects().l2_to_l1_messages.len() == MAX_L2_TO_L1_MSGS_PER_TX {
                    return halt(ExecutionError::SideEffectLimitReached);
                }
                self.world.add_l2_to_l1_message(ScopedL2ToL1Message {
                    message: aztec_core::types::L2ToL1Message {
                        recipient,
                        content: content.to_fr(),
                    },
                    contract_address: frame.address,
                });
                Ok(Effect::Continue)
            }
            Op::Poseidon2Perm => {
                charge(frame, no_dynamic)?;
                let (src, dst) = (a0, a1);
                if !range_fits(src, 4) || !range_fits(dst, 4) {
                    return halt(ExecutionError::MemoryOutOfRange);
                }
                let mut input = [Fr::ZERO; 4];
                for (i, x) in (0u32..).zip(input.iter_mut()) {
                    match frame.memory.get(src + i) {
                        TaggedValue::FF(v) => *x = v,
                        _ => return halt(ExecutionError::Other),
                    }
                }
                for (i, v) in (0u32..).zip(self.hashes.permutation(input)) {
                    frame.memory.set(dst + i, TaggedValue::FF(v));
                }
                Ok(Effect::Continue)
            }
            Op::Sha256Compression => {
                charge(frame, no_dynamic)?;
                let (output, state_addr, input_addr) = (a0, a1, a2);
                if !range_fits(state_addr, 8)
                    || !range_fits(input_addr, 16)
                    || !range_fits(output, 8)
                {
                    return halt(ExecutionError::MemoryOutOfRange);
                }
                let read_u32s =
                    |memory: &Memory, start: u32, out: &mut [u32]| -> Result<(), StepError> {
                        for (i, x) in (0u32..).zip(out.iter_mut()) {
                            match memory.get(start + i) {
                                TaggedValue::U32(v) => *x = v,
                                _ => return halt(ExecutionError::Other),
                            }
                        }
                        Ok(())
                    };
                let mut state = [0u32; 8];
                let mut input = [0u32; 16];
                read_u32s(&frame.memory, state_addr, &mut state)?;
                read_u32s(&frame.memory, input_addr, &mut input)?;
                for (i, v) in (0u32..).zip(sha256_compression(&state, &input)) {
                    frame.memory.set(output + i, TaggedValue::U32(v));
                }
                Ok(Effect::Continue)
            }
            Op::KeccakF1600 => {
                charge(frame, no_dynamic)?;
                let (dst, src) = (a0, a1);
                if !range_fits(src, u64::from(KECCAK_STATE_SIZE))
                    || !range_fits(dst, u64::from(KECCAK_STATE_SIZE))
                {
                    return halt(ExecutionError::MemoryOutOfRange);
                }
                let mut state = [0u64; 25];
                for (i, x) in (0u32..).zip(state.iter_mut()) {
                    match frame.memory.get(src + i) {
                        TaggedValue::U64(v) => *x = v,
                        _ => return halt(ExecutionError::Other),
                    }
                }
                keccakf1600(&mut state);
                for (i, v) in (0u32..).zip(state) {
                    frame.memory.set(dst + i, TaggedValue::U64(v));
                }
                Ok(Effect::Continue)
            }
            Op::EcAdd => {
                let inputs = [
                    frame.memory.get(a0),
                    frame.memory.get(a1),
                    frame.memory.get(a2),
                    frame.memory.get(a3),
                ];
                check_inputs(spec, &inputs)?;
                charge(frame, no_dynamic)?;
                let [px, py, qx, qy] = inputs.map(|v| v.to_fr());
                let dst = a4;
                if dst == AVM_HIGHEST_MEM_ADDRESS {
                    return halt(ExecutionError::MemoryOutOfRange);
                }
                let result =
                    Point::new(px, py).checked_add(&Point::new(qx, qy), self.advisor).ok_or(
                        StepError::Halt(OpcodeError::Execution(ExecutionError::PointNotOnCurve)),
                    )?;
                frame.memory.set(dst, TaggedValue::FF(result.x));
                frame.memory.set(dst + 1, TaggedValue::FF(result.y));
                Ok(Effect::Continue)
            }
            Op::ToRadixBe => {
                let inputs = [
                    frame.memory.get(a0),
                    frame.memory.get(a1),
                    frame.memory.get(a2),
                    frame.memory.get(a3),
                ];
                check_inputs(spec, &inputs)?;
                let [value, radix, num_limbs, is_output_bits] = inputs;
                let (value, radix, num_limbs) =
                    (value.to_fr(), radix.low_u32(), num_limbs.low_u32());
                let is_output_bits = is_output_bits == TaggedValue::U1(true);
                let p_limbs = if radix > 256 { 32 } else { to_radix::p_limbs_per_radix(radix) };
                charge(frame, Gas { l2_gas: num_limbs.max(p_limbs), da_gas: 0 })?;
                let dst = a4;
                if !range_fits(dst, u64::from(num_limbs))
                    || !(2..=256).contains(&radix)
                    || (is_output_bits && radix != 2)
                    || (num_limbs == 0 && !value.is_zero())
                {
                    return halt(ExecutionError::InvalidRadix);
                }
                let (digits, significant) = to_radix::le_digits(&value, radix);
                if significant as u64 > u64::from(num_limbs) {
                    return halt(ExecutionError::InvalidToRadixDecomposition);
                }
                for i in 0..num_limbs {
                    let position = (num_limbs - 1 - i) as usize;
                    let digit = digits.get(position).copied().unwrap_or(0);
                    let value = if is_output_bits {
                        TaggedValue::U1(digit != 0)
                    } else {
                        TaggedValue::U8(digit)
                    };
                    frame.memory.set(dst + i, value);
                }
                Ok(Effect::Continue)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opcodes::WireOpCode;
    use crate::tagged_value::Tag;
    use crate::testing::{Contracts, Trees};
    use aztec_crypto::advice::InPlace;

    fn tag(t: Tag) -> u8 {
        Tag::ALL.iter().position(|x| *x == t).unwrap() as u8
    }

    fn set32(dst: u16, value: u32) -> Vec<u8> {
        let mut code = alloc::vec![WireOpCode::Set32 as u8, 0];
        code.extend(dst.to_be_bytes());
        code.push(tag(Tag::U32));
        code.extend(value.to_be_bytes());
        code
    }

    fn set_ff(dst: u16, value: Fr) -> Vec<u8> {
        let mut code = alloc::vec![WireOpCode::SetFF as u8, 0];
        code.extend(dst.to_be_bytes());
        code.push(tag(Tag::FF));
        code.extend(value.to_be_bytes());
        code
    }

    /// An instruction of `op` with a zero addressing mode of `mode_bytes` bytes and 16-bit operands.
    fn op16(op: WireOpCode, mode_bytes: usize, operands: &[u16]) -> Vec<u8> {
        let mut code = alloc::vec![op as u8];
        code.extend(core::iter::repeat_n(0, mode_bytes));
        for operand in operands {
            code.extend(operand.to_be_bytes());
        }
        code
    }

    fn jumpi(condition: u16, target: u32) -> Vec<u8> {
        let mut code = op16(WireOpCode::JumpI32, 1, &[condition]);
        code.extend(target.to_be_bytes());
        code
    }

    /// Calls `callee` with no arguments, then returns nothing if the call succeeded with no return
    /// data, and reverts otherwise.
    fn caller_of(callee: &AztecAddress) -> Vec<u8> {
        let mut code = [
            set32(0, 1000),
            set32(1, 1000),
            set_ff(2, *callee),
            set32(3, 0),
            op16(WireOpCode::Call, 2, &[0, 1, 2, 3, 4]),
            op16(WireOpCode::SuccessCopy, 1, &[10]),
            op16(WireOpCode::ReturndataSize, 1, &[11]),
            op16(WireOpCode::Eq16, 1, &[11, 3, 12]),
            op16(WireOpCode::And16, 1, &[10, 12, 13]),
        ]
        .concat();
        let revert = code.len() as u32 + 8;
        code.extend(jumpi(13, revert + 6));
        code.extend(op16(WireOpCode::Revert16, 1, &[3, 0]));
        code.extend(op16(WireOpCode::Return, 1, &[3, 0]));
        code
    }

    /// Runs an enqueued call to `address` against `contracts` and `trees`.
    fn run(
        contracts: &mut Contracts,
        trees: &mut Trees,
        address: &AztecAddress,
    ) -> (CallResult, u64) {
        let world = WorldState::new(trees, Fr::from_u64(1));
        let mut batch = BatchCache::default();
        let (globals, protocol_contracts) = (GlobalVariables::default(), Default::default());
        let mut machine =
            Machine::new(contracts, world, &mut batch, &globals, &protocol_contracts, &InPlace);
        let result = machine
            .execute(EnqueuedCall {
                address: *address,
                msg_sender: Fr::from_u64(0x5e4d),
                transaction_fee: Fr::ZERO,
                is_static: false,
                calldata: &[],
                gas_limit: Gas { l2_gas: 100_000, da_gas: 100_000 },
                gas_used: Gas { l2_gas: 7, da_gas: 3 },
            })
            .unwrap();
        (result, machine.instructions_executed)
    }

    /// Deploys a caller of a callee with `callee_code`, and runs the caller.
    fn call_through(callee_code: Vec<u8>) -> (CallResult, u64) {
        let (mut contracts, mut trees) = (Contracts::default(), Trees::default());
        let callee = contracts.deploy(&mut trees, callee_code);
        let caller = contracts.deploy(&mut trees, caller_of(&callee));
        run(&mut contracts, &mut trees, &caller)
    }

    fn gas_of(op: WireOpCode) -> u32 {
        u32::from(op.exec_opcode().spec().gas.opcode_gas)
    }

    #[test]
    fn a_call_to_empty_bytecode_returns_nothing_at_once() {
        let (empty, empty_instructions) = call_through(alloc::vec![]);
        assert!(empty.success);
        assert_eq!(empty.rd_size, 0);

        let returns_nothing = [set32(0, 0), op16(WireOpCode::Return, 1, &[0, 0])].concat();
        let (one_return, one_return_instructions) = call_through(returns_nothing);
        assert!(one_return.success);
        assert_eq!(
            one_return.gas_used.l2_gas - empty.gas_used.l2_gas,
            gas_of(WireOpCode::Set32) + gas_of(WireOpCode::Return)
        );
        assert_eq!(one_return.gas_used.da_gas, empty.gas_used.da_gas);
        assert_eq!(one_return_instructions - empty_instructions, 2);
    }

    #[test]
    fn an_enqueued_call_to_empty_bytecode_succeeds() {
        let (mut contracts, mut trees) = (Contracts::default(), Trees::default());
        let address = contracts.deploy(&mut trees, alloc::vec![]);
        let (result, instructions) = run(&mut contracts, &mut trees, &address);
        assert_eq!(
            result,
            CallResult {
                success: true,
                gas_used: Gas { l2_gas: 7, da_gas: 3 },
                rd_offset: 0,
                rd_size: 0
            }
        );
        assert_eq!(instructions, 0);
    }

    #[test]
    fn copy_pads_and_converts_to_field() {
        let mut memory = Memory::new();
        let source = [Fr::from_u64(1), Fr::from_u64(2), Fr::from_u64(3)];
        let read = |i: u64| source.get(i as usize).copied().unwrap_or_default();
        assert_eq!(copy_data(&mut memory, 10, 4, 1, 0, 3, read), Ok(()));
        assert_eq!(memory.get(10), TaggedValue::FF(Fr::from_u64(2)));
        assert_eq!(memory.get(11), TaggedValue::FF(Fr::from_u64(3)));
        assert_eq!(memory.get(12), TaggedValue::FF(Fr::ZERO));
        assert_eq!(memory.get(13), TaggedValue::FF(Fr::ZERO));
        assert_eq!(
            copy_data(&mut memory, u32::MAX, 2, 0, 0, 3, read),
            Err(ExecutionError::MemoryOutOfRange)
        );
        assert_eq!(copy_data(&mut memory, u32::MAX, 1, 0, 0, 3, read), Ok(()));
    }

    #[test]
    fn copy_clamps_reads_to_the_address_space() {
        let mut memory = Memory::new();
        // The source starts two cells below the top of memory: only two values are readable.
        let read = |i: u64| Fr::from_u64(i + 1);
        assert_eq!(copy_data(&mut memory, 0, 4, 0, u32::MAX - 1, 10, read), Ok(()));
        assert_eq!(memory.get(1), TaggedValue::FF(Fr::from_u64(2)));
        assert_eq!(memory.get(2), TaggedValue::FF(Fr::ZERO));
    }
}
