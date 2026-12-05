//! The instruction set: wire opcodes, their byte layout, and the specification of each operation
//! (address operands, gas costs, input tags).

use crate::tagged_value::Tag;
use aztec_core::constants::generated as g;

/// The type of an operand in the wire format.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OperandType {
    /// The 8-bit addressing mode.
    Indirect8,
    /// The 16-bit addressing mode.
    Indirect16,
    /// A memory tag (one byte).
    Tag,
    U8,
    U16,
    U32,
    U64,
    U128,
    FF,
}

impl OperandType {
    pub const fn size(self) -> u32 {
        match self {
            OperandType::Indirect8 | OperandType::Tag | OperandType::U8 => 1,
            OperandType::Indirect16 | OperandType::U16 => 2,
            OperandType::U32 => 4,
            OperandType::U64 => 8,
            OperandType::U128 => 16,
            OperandType::FF => 32,
        }
    }
}

/// The operation an instruction performs, independent of its encoding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExecutionOpCode {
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
    Cast,
    GetEnvVar,
    CalldataCopy,
    SuccessCopy,
    ReturndataSize,
    ReturndataCopy,
    Jump,
    JumpI,
    InternalCall,
    InternalReturn,
    Set,
    Mov,
    SLoad,
    SStore,
    NoteHashExists,
    EmitNoteHash,
    NullifierExists,
    EmitNullifier,
    L1ToL2MsgExists,
    GetContractInstance,
    EmitPublicLog,
    SendL2ToL1Msg,
    Call,
    StaticCall,
    Return,
    Revert,
    DebugLog,
    Poseidon2Perm,
    Sha256Compression,
    KeccakF1600,
    EcAdd,
    ToRadixBe,
    Blake3Compression,
}

macro_rules! wire_opcodes {
    ($($name:ident = $exec:ident, $size:literal, [$($op:ident),*];)*) => {
        /// An opcode as encoded in bytecode. The discriminant is the opcode byte.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        pub enum WireOpCode {
            $($name,)*
        }

        impl WireOpCode {
            pub const ALL: &'static [WireOpCode] = &[$(WireOpCode::$name,)*];

            pub fn from_u8(byte: u8) -> Option<WireOpCode> {
                WireOpCode::ALL.get(usize::from(byte)).copied()
            }

            pub const fn exec_opcode(self) -> ExecutionOpCode {
                match self {
                    $(WireOpCode::$name => ExecutionOpCode::$exec,)*
                }
            }

            /// The size of the encoded instruction, including the opcode byte.
            pub const fn size(self) -> u32 {
                match self {
                    $(WireOpCode::$name => $size,)*
                }
            }

            /// The operand types following the opcode byte.
            pub const fn format(self) -> &'static [OperandType] {
                match self {
                    $(WireOpCode::$name => &[$(OperandType::$op),*],)*
                }
            }
        }
    };
}

wire_opcodes! {
    Add8 = Add, 5, [Indirect8, U8, U8, U8];
    Add16 = Add, 8, [Indirect8, U16, U16, U16];
    Sub8 = Sub, 5, [Indirect8, U8, U8, U8];
    Sub16 = Sub, 8, [Indirect8, U16, U16, U16];
    Mul8 = Mul, 5, [Indirect8, U8, U8, U8];
    Mul16 = Mul, 8, [Indirect8, U16, U16, U16];
    Div8 = Div, 5, [Indirect8, U8, U8, U8];
    Div16 = Div, 8, [Indirect8, U16, U16, U16];
    FDiv8 = FDiv, 5, [Indirect8, U8, U8, U8];
    FDiv16 = FDiv, 8, [Indirect8, U16, U16, U16];
    Eq8 = Eq, 5, [Indirect8, U8, U8, U8];
    Eq16 = Eq, 8, [Indirect8, U16, U16, U16];
    Lt8 = Lt, 5, [Indirect8, U8, U8, U8];
    Lt16 = Lt, 8, [Indirect8, U16, U16, U16];
    Lte8 = Lte, 5, [Indirect8, U8, U8, U8];
    Lte16 = Lte, 8, [Indirect8, U16, U16, U16];
    And8 = And, 5, [Indirect8, U8, U8, U8];
    And16 = And, 8, [Indirect8, U16, U16, U16];
    Or8 = Or, 5, [Indirect8, U8, U8, U8];
    Or16 = Or, 8, [Indirect8, U16, U16, U16];
    Xor8 = Xor, 5, [Indirect8, U8, U8, U8];
    Xor16 = Xor, 8, [Indirect8, U16, U16, U16];
    Not8 = Not, 4, [Indirect8, U8, U8];
    Not16 = Not, 6, [Indirect8, U16, U16];
    Shl8 = Shl, 5, [Indirect8, U8, U8, U8];
    Shl16 = Shl, 8, [Indirect8, U16, U16, U16];
    Shr8 = Shr, 5, [Indirect8, U8, U8, U8];
    Shr16 = Shr, 8, [Indirect8, U16, U16, U16];
    Cast8 = Cast, 5, [Indirect8, U8, U8, Tag];
    Cast16 = Cast, 7, [Indirect8, U16, U16, Tag];
    GetEnvVar16 = GetEnvVar, 5, [Indirect8, U16, U8];
    CalldataCopy = CalldataCopy, 8, [Indirect8, U16, U16, U16];
    SuccessCopy = SuccessCopy, 4, [Indirect8, U16];
    ReturndataSize = ReturndataSize, 4, [Indirect8, U16];
    ReturndataCopy = ReturndataCopy, 8, [Indirect8, U16, U16, U16];
    Jump32 = Jump, 5, [U32];
    JumpI32 = JumpI, 8, [Indirect8, U16, U32];
    InternalCall = InternalCall, 5, [U32];
    InternalReturn = InternalReturn, 1, [];
    Set8 = Set, 5, [Indirect8, U8, Tag, U8];
    Set16 = Set, 7, [Indirect8, U16, Tag, U16];
    Set32 = Set, 9, [Indirect8, U16, Tag, U32];
    Set64 = Set, 13, [Indirect8, U16, Tag, U64];
    Set128 = Set, 21, [Indirect8, U16, Tag, U128];
    SetFF = Set, 37, [Indirect8, U16, Tag, FF];
    Mov8 = Mov, 4, [Indirect8, U8, U8];
    Mov16 = Mov, 6, [Indirect8, U16, U16];
    SLoad = SLoad, 8, [Indirect8, U16, U16, U16];
    SStore = SStore, 6, [Indirect8, U16, U16];
    NoteHashExists = NoteHashExists, 8, [Indirect8, U16, U16, U16];
    EmitNoteHash = EmitNoteHash, 4, [Indirect8, U16];
    NullifierExists = NullifierExists, 6, [Indirect8, U16, U16];
    EmitNullifier = EmitNullifier, 4, [Indirect8, U16];
    L1ToL2MsgExists = L1ToL2MsgExists, 8, [Indirect8, U16, U16, U16];
    GetContractInstance = GetContractInstance, 7, [Indirect8, U16, U16, U8];
    EmitPublicLog = EmitPublicLog, 6, [Indirect8, U16, U16];
    SendL2ToL1Msg = SendL2ToL1Msg, 6, [Indirect8, U16, U16];
    Call = Call, 13, [Indirect16, U16, U16, U16, U16, U16];
    StaticCall = StaticCall, 13, [Indirect16, U16, U16, U16, U16, U16];
    Return = Return, 6, [Indirect8, U16, U16];
    Revert8 = Revert, 4, [Indirect8, U8, U8];
    Revert16 = Revert, 6, [Indirect8, U16, U16];
    DebugLog = DebugLog, 12, [Indirect8, U16, U16, U16, U16, U16];
    Poseidon2Perm = Poseidon2Perm, 6, [Indirect8, U16, U16];
    Sha256Compression = Sha256Compression, 8, [Indirect8, U16, U16, U16];
    KeccakF1600 = KeccakF1600, 6, [Indirect8, U16, U16];
    EcAdd = EcAdd, 13, [Indirect16, U16, U16, U16, U16, U16];
    ToRadixBe = ToRadixBe, 13, [Indirect16, U16, U16, U16, U16, U16];
    // Appended after the original 68 so that no opcode byte moves.
    Blake3Compression = Blake3Compression, 10, [Indirect8, U16, U16, U16, U16];
}

/// Gas costs of an operation. Base L2 gas is `opcode_gas` plus the addressing gas.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GasCost {
    pub opcode_gas: u16,
    pub base_da: u16,
    pub dyn_l2: u16,
    pub dyn_da: u16,
}

/// The execution specification of an operation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ExecSpec {
    /// How many leading operands are memory addresses (resolved through the addressing mode).
    pub num_addresses: u8,
    pub gas: GasCost,
    /// Expected tag of each register input read from memory; `None` accepts any tag.
    pub inputs: &'static [Option<Tag>],
    pub has_output: bool,
}

const fn gas16(v: u128) -> u16 {
    assert!(v <= u16::MAX as u128);
    v as u16
}

const fn spec(
    num_addresses: u8,
    l2: u128,
    inputs: &'static [Option<Tag>],
    has_output: bool,
) -> ExecSpec {
    ExecSpec {
        num_addresses,
        gas: GasCost { opcode_gas: gas16(l2), base_da: 0, dyn_l2: 0, dyn_da: 0 },
        inputs,
        has_output,
    }
}

const fn with_gas(s: ExecSpec, base_da: u128, dyn_l2: u128, dyn_da: u128) -> ExecSpec {
    ExecSpec {
        gas: GasCost {
            opcode_gas: s.gas.opcode_gas,
            base_da: gas16(base_da),
            dyn_l2: gas16(dyn_l2),
            dyn_da: gas16(dyn_da),
        },
        ..s
    }
}

const ANY2: &[Option<Tag>] = &[None, None];
const FF: Option<Tag> = Some(Tag::FF);
const U1: Option<Tag> = Some(Tag::U1);
const U32: Option<Tag> = Some(Tag::U32);
const U64: Option<Tag> = Some(Tag::U64);

impl ExecutionOpCode {
    pub const fn spec(self) -> ExecSpec {
        use ExecutionOpCode as E;
        match self {
            E::Add => spec(3, g::AVM_ADD_BASE_L2_GAS, ANY2, true),
            E::Sub => spec(3, g::AVM_SUB_BASE_L2_GAS, ANY2, true),
            E::Mul => spec(3, g::AVM_MUL_BASE_L2_GAS, ANY2, true),
            E::Div => spec(3, g::AVM_DIV_BASE_L2_GAS, ANY2, true),
            E::FDiv => spec(3, g::AVM_FDIV_BASE_L2_GAS, &[FF, FF], true),
            E::Eq => spec(3, g::AVM_EQ_BASE_L2_GAS, ANY2, true),
            E::Lt => spec(3, g::AVM_LT_BASE_L2_GAS, ANY2, true),
            E::Lte => spec(3, g::AVM_LTE_BASE_L2_GAS, ANY2, true),
            E::And => spec(3, g::AVM_AND_BASE_L2_GAS, ANY2, true),
            E::Or => spec(3, g::AVM_OR_BASE_L2_GAS, ANY2, true),
            E::Xor => spec(3, g::AVM_XOR_BASE_L2_GAS, ANY2, true),
            E::Not => spec(2, g::AVM_NOT_BASE_L2_GAS, &[None], true),
            E::Shl => spec(3, g::AVM_SHL_BASE_L2_GAS, ANY2, true),
            E::Shr => spec(3, g::AVM_SHR_BASE_L2_GAS, ANY2, true),
            E::Cast => spec(2, g::AVM_CAST_BASE_L2_GAS, &[None], true),
            E::GetEnvVar => spec(1, g::AVM_GETENVVAR_BASE_L2_GAS, &[], true),
            E::CalldataCopy => with_gas(
                spec(3, g::AVM_CALLDATACOPY_BASE_L2_GAS, &[U32, U32], false),
                0,
                g::AVM_CALLDATACOPY_DYN_L2_GAS,
                0,
            ),
            E::SuccessCopy => spec(1, g::AVM_SUCCESSCOPY_BASE_L2_GAS, &[], true),
            E::ReturndataSize => spec(1, g::AVM_RETURNDATASIZE_BASE_L2_GAS, &[], true),
            E::ReturndataCopy => with_gas(
                spec(3, g::AVM_RETURNDATACOPY_BASE_L2_GAS, &[U32, U32], false),
                0,
                g::AVM_RETURNDATACOPY_DYN_L2_GAS,
                0,
            ),
            E::Jump => spec(0, g::AVM_JUMP_BASE_L2_GAS, &[], false),
            E::JumpI => spec(1, g::AVM_JUMPI_BASE_L2_GAS, &[U1], false),
            E::InternalCall => spec(0, g::AVM_INTERNALCALL_BASE_L2_GAS, &[], false),
            E::InternalReturn => spec(0, g::AVM_INTERNALRETURN_BASE_L2_GAS, &[], false),
            E::Set => spec(1, g::AVM_SET_BASE_L2_GAS, &[], true),
            E::Mov => spec(2, g::AVM_MOV_BASE_L2_GAS, &[None], true),
            E::SLoad => spec(3, g::AVM_SLOAD_BASE_L2_GAS, &[FF, FF], true),
            E::SStore => with_gas(
                spec(2, g::AVM_SSTORE_BASE_L2_GAS, &[FF, FF], false),
                0,
                0,
                g::AVM_SSTORE_DYN_DA_GAS,
            ),
            E::NoteHashExists => spec(3, g::AVM_NOTEHASHEXISTS_BASE_L2_GAS, &[FF, U64], true),
            E::EmitNoteHash => with_gas(
                spec(1, g::AVM_EMITNOTEHASH_BASE_L2_GAS, &[FF], false),
                g::AVM_EMITNOTEHASH_BASE_DA_GAS,
                0,
                0,
            ),
            E::NullifierExists => spec(2, g::AVM_NULLIFIEREXISTS_BASE_L2_GAS, &[FF], true),
            E::EmitNullifier => with_gas(
                spec(1, g::AVM_EMITNULLIFIER_BASE_L2_GAS, &[FF], false),
                g::AVM_EMITNULLIFIER_BASE_DA_GAS,
                0,
                0,
            ),
            E::L1ToL2MsgExists => spec(3, g::AVM_L1TOL2MSGEXISTS_BASE_L2_GAS, &[FF, U64], true),
            E::GetContractInstance => spec(2, g::AVM_GETCONTRACTINSTANCE_BASE_L2_GAS, &[FF], false),
            E::EmitPublicLog => with_gas(
                spec(2, g::AVM_EMITPUBLICLOG_BASE_L2_GAS, &[U32], false),
                g::AVM_EMITPUBLICLOG_BASE_DA_GAS,
                g::AVM_EMITPUBLICLOG_DYN_L2_GAS,
                g::AVM_EMITPUBLICLOG_DYN_DA_GAS,
            ),
            E::SendL2ToL1Msg => with_gas(
                spec(2, g::AVM_SENDL2TOL1MSG_BASE_L2_GAS, &[FF, FF], false),
                g::AVM_SENDL2TOL1MSG_BASE_DA_GAS,
                0,
                0,
            ),
            E::Call => spec(5, g::AVM_CALL_BASE_L2_GAS, &[U32, U32, FF, U32], false),
            E::StaticCall => spec(5, g::AVM_STATICCALL_BASE_L2_GAS, &[U32, U32, FF, U32], false),
            E::Return => spec(2, g::AVM_RETURN_BASE_L2_GAS, &[U32], false),
            E::Revert => spec(2, g::AVM_REVERT_BASE_L2_GAS, &[U32], false),
            E::DebugLog => spec(4, g::AVM_DEBUGLOG_BASE_L2_GAS, &[], false),
            E::Poseidon2Perm => spec(2, g::AVM_POSEIDON2_BASE_L2_GAS, &[], false),
            E::Sha256Compression => spec(3, g::AVM_SHA256COMPRESSION_BASE_L2_GAS, &[], false),
            E::KeccakF1600 => spec(2, g::AVM_KECCAKF1600_BASE_L2_GAS, &[], false),
            E::EcAdd => spec(5, g::AVM_ECADD_BASE_L2_GAS, &[FF, FF, FF, FF], false),
            E::ToRadixBe => with_gas(
                spec(5, g::AVM_TORADIXBE_BASE_L2_GAS, &[FF, U32, U32, U1], false),
                0,
                g::AVM_TORADIXBE_DYN_L2_GAS,
                0,
            ),
            E::Blake3Compression => spec(4, g::AVM_BLAKE3COMPRESSION_BASE_L2_GAS, &[], false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_opcodes_are_dense_and_round_trip() {
        assert_eq!(WireOpCode::ALL.len(), 69);
        assert_eq!(WireOpCode::Blake3Compression as u8, 68);
        for (i, op) in WireOpCode::ALL.iter().enumerate() {
            assert_eq!(*op as usize, i);
            assert_eq!(WireOpCode::from_u8(i as u8), Some(*op));
        }
        assert_eq!(WireOpCode::from_u8(69), None);
        assert_eq!(WireOpCode::from_u8(0xff), None);
    }

    #[test]
    fn wire_sizes_match_formats() {
        for op in WireOpCode::ALL {
            let operands: u32 = op.format().iter().map(|t| t.size()).sum();
            assert_eq!(op.size(), 1 + operands, "{op:?}");
        }
    }

    #[test]
    fn every_wire_opcode_has_a_consistent_exec_spec() {
        for op in WireOpCode::ALL {
            let spec = op.exec_opcode().spec();
            let operands = op
                .format()
                .iter()
                .filter(|t| !matches!(t, OperandType::Indirect8 | OperandType::Indirect16));
            let leading_addresses =
                operands.take_while(|t| matches!(t, OperandType::U8 | OperandType::U16)).count();
            assert!(usize::from(spec.num_addresses) <= leading_addresses, "{op:?}");
            assert!(spec.inputs.len() <= 4, "{op:?}");
        }
    }

    #[test]
    fn tag_operands_follow_the_addresses() {
        for op in WireOpCode::ALL {
            let operands: alloc::vec::Vec<_> = op
                .format()
                .iter()
                .filter(|t| !matches!(t, OperandType::Indirect8 | OperandType::Indirect16))
                .collect();
            if let Some(pos) = operands.iter().position(|t| **t == OperandType::Tag) {
                assert_eq!(pos, usize::from(op.exec_opcode().spec().num_addresses), "{op:?}");
            }
        }
    }
}
