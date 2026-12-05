//! Decoding of instructions from bytecode.

use aztec_crypto::Fr;

use crate::errors::FetchError;
use crate::memory::MemoryAddress;
use crate::opcodes::{ExecutionOpCode, OperandType, WireOpCode};
use crate::tagged_value::Tag;

/// The largest number of address operands of any instruction.
pub const MAX_ADDRESSES: usize = 5;

/// The largest number of operands of any instruction, excluding the addressing mode.
const MAX_OPERANDS: usize = 6;

/// The operation of a decoded instruction with its immediate operands. Address operands are kept
/// apart, in [`Instruction::addresses`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    FDiv,
    Eq,
    Lt,
    Lte,
    And,
    Or,
    Xor,
    Not,
    Shl,
    Shr,
    Cast { tag: Tag },
    GetEnvVar { var: u8 },
    CalldataCopy,
    SuccessCopy,
    ReturndataSize,
    ReturndataCopy,
    Jump { target: u32 },
    JumpI { target: u32 },
    InternalCall { target: u32 },
    InternalReturn,
    Set { tag: Tag, value: Fr },
    Mov,
    SLoad,
    SStore,
    NoteHashExists,
    EmitNoteHash,
    NullifierExists,
    EmitNullifier,
    L1ToL2MsgExists,
    GetContractInstance { member: u8 },
    EmitPublicLog,
    SendL2ToL1Msg,
    Call,
    StaticCall,
    Return,
    Revert,
    DebugLog { message_size: u16 },
    Poseidon2Perm,
    Sha256Compression,
    KeccakF1600,
    EcAdd,
    ToRadixBe,
    Blake3Compression,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instruction {
    pub opcode: WireOpCode,
    pub op: Op,
    pub addressing_mode: u16,
    /// The unresolved address operands, in operand order. Only the first
    /// `exec_opcode().spec().num_addresses` are meaningful.
    pub addresses: [MemoryAddress; MAX_ADDRESSES],
}

impl Instruction {
    pub fn exec_opcode(&self) -> ExecutionOpCode {
        self.opcode.exec_opcode()
    }

    pub fn size(&self) -> u32 {
        self.opcode.size()
    }

    pub fn num_addresses(&self) -> usize {
        usize::from(self.exec_opcode().spec().num_addresses)
    }
}

fn read_be(bytes: &[u8]) -> u128 {
    bytes.iter().fold(0u128, |acc, b| (acc << 8) | u128::from(*b))
}

/// Decodes the instruction at `pc`.
pub fn decode(bytecode: &[u8], pc: u32) -> Result<Instruction, FetchError> {
    let start = usize::try_from(pc).map_err(|_| FetchError::PcOutOfRange)?;
    let opcode_byte = *bytecode.get(start).ok_or(FetchError::PcOutOfRange)?;
    let opcode = WireOpCode::from_u8(opcode_byte).ok_or(FetchError::OpcodeOutOfRange)?;
    let size = usize::try_from(opcode.size()).map_err(|_| FetchError::InstructionOutOfRange)?;
    let end = start.checked_add(size).ok_or(FetchError::InstructionOutOfRange)?;
    let mut rest = bytecode.get(start + 1..end).ok_or(FetchError::InstructionOutOfRange)?;

    let mut addressing_mode = 0u16;
    let mut operands = [0u128; MAX_OPERANDS];
    let mut num_operands = 0usize;
    let mut ff_operand = Fr::ZERO;
    let mut tag_operand = None;
    for operand_type in opcode.format() {
        let len = operand_type.size() as usize;
        let (bytes, tail) = rest.split_at_checked(len).ok_or(FetchError::InstructionOutOfRange)?;
        rest = tail;
        match operand_type {
            OperandType::Indirect8 | OperandType::Indirect16 => {
                addressing_mode = read_be(bytes) as u16
            }
            _ => {
                let value = match operand_type {
                    OperandType::FF => {
                        // At most five subtractions, where arkworks' byte-wise reduction costs about
                        // 2,000 ZisK steps per SETFF decoded.
                        let bytes: &[u8; 32] =
                            bytes.try_into().map_err(|_| FetchError::InstructionOutOfRange)?;
                        ff_operand = Fr::from_hash(bytes);
                        0
                    }
                    _ => read_be(bytes),
                };
                if *operand_type == OperandType::Tag {
                    tag_operand = Some(Tag::from_u8(value as u8).ok_or(FetchError::TagOutOfRange)?);
                }
                *operands.get_mut(num_operands).ok_or(FetchError::InstructionOutOfRange)? = value;
                num_operands += 1;
            }
        }
    }

    let num_addresses = usize::from(opcode.exec_opcode().spec().num_addresses);
    let mut addresses = [0 as MemoryAddress; MAX_ADDRESSES];
    for (address, operand) in addresses.iter_mut().zip(operands.iter().take(num_addresses)) {
        // Address operands are 8 or 16 bits wide.
        *address = *operand as MemoryAddress;
    }
    let immediate = |i: usize| operands.get(num_addresses + i).copied().unwrap_or(0);
    let tag = tag_operand.unwrap_or(Tag::FF);

    use ExecutionOpCode as E;
    let op = match opcode.exec_opcode() {
        E::Add => Op::Add,
        E::Sub => Op::Sub,
        E::Mul => Op::Mul,
        E::Div => Op::Div,
        E::FDiv => Op::FDiv,
        E::Eq => Op::Eq,
        E::Lt => Op::Lt,
        E::Lte => Op::Lte,
        E::And => Op::And,
        E::Or => Op::Or,
        E::Xor => Op::Xor,
        E::Not => Op::Not,
        E::Shl => Op::Shl,
        E::Shr => Op::Shr,
        E::Cast => Op::Cast { tag },
        E::GetEnvVar => Op::GetEnvVar { var: immediate(0) as u8 },
        E::CalldataCopy => Op::CalldataCopy,
        E::SuccessCopy => Op::SuccessCopy,
        E::ReturndataSize => Op::ReturndataSize,
        E::ReturndataCopy => Op::ReturndataCopy,
        E::Jump => Op::Jump { target: immediate(0) as u32 },
        E::JumpI => Op::JumpI { target: immediate(0) as u32 },
        E::InternalCall => Op::InternalCall { target: immediate(0) as u32 },
        E::InternalReturn => Op::InternalReturn,
        E::Set => {
            let value =
                if opcode == WireOpCode::SetFF { ff_operand } else { Fr::from_u128(immediate(1)) };
            Op::Set { tag, value }
        }
        E::Mov => Op::Mov,
        E::SLoad => Op::SLoad,
        E::SStore => Op::SStore,
        E::NoteHashExists => Op::NoteHashExists,
        E::EmitNoteHash => Op::EmitNoteHash,
        E::NullifierExists => Op::NullifierExists,
        E::EmitNullifier => Op::EmitNullifier,
        E::L1ToL2MsgExists => Op::L1ToL2MsgExists,
        E::GetContractInstance => Op::GetContractInstance { member: immediate(0) as u8 },
        E::EmitPublicLog => Op::EmitPublicLog,
        E::SendL2ToL1Msg => Op::SendL2ToL1Msg,
        E::Call => Op::Call,
        E::StaticCall => Op::StaticCall,
        E::Return => Op::Return,
        E::Revert => Op::Revert,
        E::DebugLog => Op::DebugLog { message_size: immediate(0) as u16 },
        E::Poseidon2Perm => Op::Poseidon2Perm,
        E::Sha256Compression => Op::Sha256Compression,
        E::KeccakF1600 => Op::KeccakF1600,
        E::EcAdd => Op::EcAdd,
        E::ToRadixBe => Op::ToRadixBe,
        E::Blake3Compression => Op::Blake3Compression,
    };

    Ok(Instruction { opcode, op, addressing_mode, addresses })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn decodes_add8() {
        let code = [WireOpCode::Add8 as u8, 0b0000_0110, 1, 2, 3];
        let i = decode(&code, 0).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(i.op, Op::Add);
        assert_eq!(i.addressing_mode, 0b110);
        assert_eq!(&i.addresses[..3], &[1, 2, 3]);
        assert_eq!(i.size(), 5);
    }

    #[test]
    fn decodes_big_endian_operands() {
        let mut code = vec![0xaa, WireOpCode::Set64 as u8, 0x01, 0x12, 0x34, Tag::U64.to_u8()];
        code.extend_from_slice(&0x0102_0304_0506_0708u64.to_be_bytes());
        let i = decode(&code, 1).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(i.addressing_mode, 1);
        assert_eq!(i.addresses[0], 0x1234);
        assert_eq!(i.op, Op::Set { tag: Tag::U64, value: Fr::from_u64(0x0102_0304_0506_0708) });
    }

    #[test]
    fn decodes_set_ff_reducing_modulo_p() {
        // p - 1, p, p + 1, 5p and the largest 256-bit value, then pseudo-random values: as
        // arkworks' reduction gives them.
        let p = Fr::MODULUS_LIMBS;
        let be = |limbs: [u64; 4]| -> [u8; 32] {
            let mut b = [0u8; 32];
            for (chunk, limb) in b.chunks_exact_mut(8).zip(limbs.iter().rev()) {
                chunk.copy_from_slice(&limb.to_be_bytes());
            }
            b
        };
        let times = |k: u64| -> [u64; 4] {
            let mut out = [0u64; 4];
            let mut carry = 0u128;
            for (o, l) in out.iter_mut().zip(p) {
                let t = u128::from(l) * u128::from(k) + carry;
                *o = t as u64;
                carry = t >> 64;
            }
            out
        };
        let mut cases =
            vec![be([p[0] - 1, p[1], p[2], p[3]]), be(p), be([p[0] + 1, p[1], p[2], p[3]])];
        cases.extend([be(times(5)), [0xff; 32], [0; 32]]);
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..64 {
            let mut b = [0u8; 32];
            for byte in &mut b {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                *byte = x as u8;
            }
            cases.push(b);
        }
        for bytes in cases {
            let mut code = vec![WireOpCode::SetFF as u8, 0, 0, 7, Tag::FF.to_u8()];
            code.extend_from_slice(&bytes);
            let i = decode(&code, 0).unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(i.op, Op::Set { tag: Tag::FF, value: Fr::from_be_bytes_reduce(&bytes) });
        }
    }

    #[test]
    fn decodes_immediates_after_addresses() {
        let code = [WireOpCode::JumpI32 as u8, 0, 0, 9, 0, 0, 1, 0];
        let i = decode(&code, 0).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(i.op, Op::JumpI { target: 256 });
        assert_eq!(i.addresses[0], 9);
        let code = [WireOpCode::DebugLog as u8, 0, 0, 1, 0, 2, 0, 3, 0, 4, 0, 5];
        let i = decode(&code, 0).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(i.op, Op::DebugLog { message_size: 5 });
        assert_eq!(&i.addresses[..4], &[1, 2, 3, 4]);
        let code = [WireOpCode::EcAdd as u8, 0x01, 0x02, 0, 1, 0, 2, 0, 3, 0, 4, 0, 5];
        let i = decode(&code, 0).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(i.addressing_mode, 0x0102);
        assert_eq!(i.addresses, [1, 2, 3, 4, 5]);
    }

    #[test]
    fn fetch_errors() {
        let code = [WireOpCode::Add8 as u8, 0, 1, 2];
        assert_eq!(decode(&code, 4), Err(FetchError::PcOutOfRange));
        assert_eq!(decode(&code, u32::MAX), Err(FetchError::PcOutOfRange));
        assert_eq!(decode(&code, 0), Err(FetchError::InstructionOutOfRange));
        assert_eq!(decode(&[69], 0), Err(FetchError::OpcodeOutOfRange));
        assert_eq!(
            decode(&[WireOpCode::Cast8 as u8, 0, 1, 2, 7], 0),
            Err(FetchError::TagOutOfRange)
        );
        assert!(decode(&[WireOpCode::Cast8 as u8, 0, 1, 2, 6], 0).is_ok());
    }

    #[test]
    fn every_opcode_decodes_from_zeroed_operands() {
        for op in WireOpCode::ALL {
            let mut code = vec![0u8; op.size() as usize];
            code[0] = *op as u8;
            let i = decode(&code, 0).unwrap_or_else(|e| panic!("{op:?}: {e:?}"));
            assert_eq!(i.opcode, *op);
            assert_eq!(i.exec_opcode(), op.exec_opcode());
        }
    }
}
