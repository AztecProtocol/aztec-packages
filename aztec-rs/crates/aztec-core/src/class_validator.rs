//! The registration rules of a private code unit (VM rev 4, encoding v2, spec 20261204T120000,
//! `VALIDATOR_VERSION` 4): rules R1-R9 of leanVM-bake r4-merkle-t253 df5d5a506e
//! `docs/vm-rev4/validate_ref.py` (over `encode_ref.py`, encoding.md §4), ported exactly.
//!
//! VM rev 4's AIR assumes these rules and does not check them: its CLASS table only proves that a
//! called class id is a leaf of the validated-class tree (PLAN R4). The epoch program appends a
//! published class to that tree only if every unit of the class passes [`validate_unit`].
//!
//! A unit is a sequence of 32-byte instructions. Byte 0 is the opcode, byte 1 the mode, bytes 2..13
//! the operand bytes `a_1..a_12` (slot `s(3+j)` is `a_j`), bytes 14..15 reserved, bytes 16..23 the K
//! word `I0`, bytes 24..31 the K word `I1` (K = GF(2^64), `g = x`).
//!
//! - **R1** length: a positive multiple of 32 bytes, at most `32 * 32 * MAX_CHUNKS`;
//! - **R2** opcode in the v2 unit set (XOR 0, MUL 1, SET 2, DEREF 3, JUMP 4, KECCAK 5, BLAKE3 6,
//!   MULMOD 7, the u32 ALU 10..27, CALL 28, END 29, EFF 30); DOT (8), SHA256 (9, removed from the
//!   VM) and every unassigned number (31..255) are refused;
//! - **R3** EFF kind `0..13` or 18 (PHASE, r4-pub); kinds 14 (SLH_VERIFY) and 15 (EC_DSM) are
//!   retired, kinds 16 and up reserved;
//! - **R4** the mode byte is in the opcode's (EFF: the kind's) mode set;
//! - **R5** every frame-cell run ends at or below `FRAME_CAP` (`offset + run <= 128`); an EFF cell
//!   operand counts 2 cells whatever its width (`validate_ref`'s PLACEHOLDER(Q31): EVENT reads a
//!   2-cell run at every EFF operand offset);
//! - **R6** DEREF's `I0 = g^e` with `0 <= e < 2^16`;
//! - **R7** withdrawn (spec §18: EMIT_LOG has three 2-cell operands and no length; its `I0`/`I1`
//!   nonzero is R8), never returned;
//! - **R8** canonical: decoding and re-encoding gives the same 32 bytes (every byte the layout does
//!   not use is 0);
//! - **R9** tail: the last instruction is END or JUMP (the opcode only).
//!
//! The checks run in `validate_ref`'s order, so a unit is refused at the first rule it breaks there.
//! With the `pq1fr` feature, [`program_id`], [`functions_root`] and [`class_id`] bind a unit to its
//! class (VM rev 4 E-interface.md §3i, leanVM-bake r4-merkle-t253 df5d5a506e): `program_id_fr =
//! T253(H_FNLEAF(abiv, (selector, span, 0, 0), code_digest))` with `span = g^(32 ceil(len / 1024))`,
//! the leaf `T253(H_PRIVATE_FUNCTION_LEAF(selector, program_id_fr))`, pq1-fr's private functions
//! tree and class id.

use alloc::vec::Vec;

/// The bytes of an instruction.
pub const INSTR_BYTES: usize = 32;
/// Every frame cell an instruction names, runs included, is below it (`pic::FRAME_CAP`).
pub const FRAME_CAP: usize = 128;
/// DEREF's `o2` exponent bound (`isa::MAX_IMAGE_OPERAND`).
pub const MAX_IMAGE_OPERAND: u32 = 1 << 16;
/// The most 1 KiB chunks of a unit (a chunk index is two POW digits).
pub const MAX_CHUNKS: usize = 1 << 16;
/// BLAKE3's chunk length.
pub const CHUNK_LEN: usize = 1024;
/// The longest unit: `MAX_CHUNKS` chunks of 32 instructions.
pub const MAX_UNIT_BYTES: usize = INSTR_BYTES * (CHUNK_LEN / INSTR_BYTES) * MAX_CHUNKS;
pub const ENC_VERSION: u32 = 2;
pub const VALIDATOR_VERSION: u32 = 4;
pub const ABI_VERSION: u32 = 2;
pub const META_FMT: u32 = 1;
/// The context of the VM's keys.
pub const KEY_CTX: &[u8] = b"aztec-pq/v1";

/// The opcode numbers (separators.md "Opcodes (rev 4)"): 0..15 leanVM's, 16..27 the ALU's constant
/// shifts, rev 4's protocol opcodes from 28.
pub mod op {
    pub const XOR: u8 = 0;
    pub const MUL: u8 = 1;
    pub const SET: u8 = 2;
    pub const DEREF: u8 = 3;
    pub const JUMP: u8 = 4;
    pub const KECCAK: u8 = 5;
    pub const BLAKE3: u8 = 6;
    pub const MULMOD: u8 = 7;
    /// Refused in units.
    pub const DOT: u8 = 8;
    /// Reserved and refused (removed from the VM).
    pub const SHA256: u8 = 9;
    pub const ALU_ADD: u8 = 10;
    pub const ALU_ADDC: u8 = 11;
    pub const ALU_AND: u8 = 12;
    pub const ALU_ROTR: u8 = 13;
    pub const ALU_SHR: u8 = 14;
    pub const ALU_SHL: u8 = 15;
    /// The constant shifts `16 + i` (`encode_ref.CONST_SHIFTS[i]`).
    pub const ALU_ROTR2: u8 = 16;
    pub const ALU_ROTR13: u8 = 17;
    pub const ALU_ROTR22: u8 = 18;
    pub const ALU_ROTR6: u8 = 19;
    pub const ALU_ROTR11: u8 = 20;
    pub const ALU_ROTR25: u8 = 21;
    pub const ALU_ROTR7: u8 = 22;
    pub const ALU_ROTR18: u8 = 23;
    pub const ALU_ROTR17: u8 = 24;
    pub const ALU_ROTR19: u8 = 25;
    pub const ALU_SHR3: u8 = 26;
    pub const ALU_SHR10: u8 = 27;
    pub const CALL: u8 = 28;
    pub const END: u8 = 29;
    pub const EFF: u8 = 30;
}

/// The EFF kinds (`encode_ref.EFF_KIND`).
pub mod eff {
    pub const NOTE_READ: u8 = 0;
    pub const EMIT_NOTE_HASH: u8 = 1;
    pub const NULLIFY_K: u8 = 2;
    pub const NULLIFY: u8 = 3;
    pub const NULLIFY_HS: u8 = 4;
    pub const EMIT_LOG: u8 = 5;
    pub const PUBLIC_READ: u8 = 6;
    pub const L1_TO_L2_READ: u8 = 7;
    pub const ARCHIVE_READ: u8 = 8;
    pub const ENQUEUE_PUBLIC: u8 = 9;
    pub const L2_TO_L1: u8 = 10;
    pub const SET_FEE_PAYER: u8 = 11;
    pub const END_SETUP: u8 = 12;
    pub const SET_EXPIRY: u8 = 13;
    /// Retired (never reused): refused at R3.
    pub const SLH_VERIFY: u8 = 14;
    /// Retired (never reused): refused at R3.
    pub const EC_DSM: u8 = 15;
    /// r4-pub's PHASE; 16 and 17 are not allocated, and every kind but 0..13 and 18 is refused.
    pub const PHASE: u8 = 18;
}

/// An operand slot's kind (`encode_ref.SPEC`), in slot order from `s4`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    /// A frame cell, a run of 1, 2 or 4 cells.
    C1,
    C2,
    C4,
    /// KECCAK's output cell, a run of 1, 2 or 13 cells by mode.
    Cout,
    /// The raw K word `I0` (`s5`) or `I1` (`s6`).
    K0,
    K1,
    /// `I0 = g^e`, `e < 2^16` (DEREF `o2`).
    G2,
    /// The EFF kind byte `a_1`.
    Kind,
    /// A slot that is always 0.
    Z,
    /// A flag slot, the mode's bit `b` (its byte is 0).
    F(u8),
}

impl Slot {
    /// The cell run of a cell operand under `mode`; `None` if the slot is not a cell.
    fn run(self, mode: u8) -> Option<usize> {
        match self {
            Slot::C1 => Some(1),
            Slot::C2 => Some(2),
            Slot::C4 => Some(4),
            Slot::Cout => Some(match mode & 12 {
                0 => 1,
                4 => 2,
                _ => 13,
            }),
            _ => None,
        }
    }

    /// The slot's code in the opset bytes (`encode_ref.opset_bytes`).
    fn code(self) -> u8 {
        match self {
            Slot::C1 => 1,
            Slot::K0 => 2,
            Slot::K1 => 3,
            Slot::G2 => 4,
            Slot::Kind => 5,
            Slot::F(0) => 6,
            Slot::F(1) => 7,
            Slot::C2 => 8,
            Slot::C4 => 10,
            Slot::Cout => 11,
            Slot::Z => 12,
            Slot::F(b) => 11 + b,
        }
    }

    /// Whether the slot carries an operand value (not a flag, not a zero slot).
    fn has_value(self) -> bool {
        !matches!(self, Slot::Z | Slot::F(_))
    }
}

use Slot::{C1, C2, C4, Cout, F, G2, K0, K1, Z};

/// KECCAK's modes: `in_odd + 2 out_odd + 4 out_two + 8 out_all`, without `out_all` alone.
const KECCAK_MODES: u16 = 0b1111_0000_1111_1111;

/// A u32 ALU word operation's slots (`a`, `b`, `r`; ROTR/SHR/SHL's `b` is the amount cell).
const ALU3: &[Slot] = &[C1, C1, C1];
/// A constant shift's slots (`a`, `r`; the amount is the opcode's).
const ALU2: &[Slot] = &[C1, C1];

/// The unit opcodes in `encode_ref.SPEC`'s order (the order of the opset bytes): each with its
/// operand slots from `s4` and its mode set, a bit per mode.
const UNIT_SPEC: [(u8, &[Slot], u16); 28] = [
    (op::XOR, &[C1, C1, C1], 1),
    (op::MUL, &[C1, C1, C1, F(0)], 0b11),
    (op::SET, &[C1, K0, K1], 1),
    (op::DEREF, &[C1, G2, C1, F(0), F(1)], 0b111),
    (op::JUMP, &[C1, C1, C1, Z, Z, F(0)], 0b10),
    (op::BLAKE3, &[C2, C1, C1, C1, C1, C1, C2], 1),
    (op::MULMOD, &[C2, C2, C2, C2, C2, F(0)], 0b11),
    (op::CALL, &[C2, C1, C2, C2, F(0)], 0b11),
    (op::END, &[C2, C2], 1),
    (op::KECCAK, &[C1, C1, C1, C1, C4, C1, C4, Cout, F(0), F(1), F(2), F(3)], KECCAK_MODES),
    (op::ALU_ADD, ALU3, 1),
    (op::ALU_ADDC, &[C1, C1, C1, C1], 1),
    (op::ALU_AND, ALU3, 1),
    (op::ALU_ROTR, ALU3, 1),
    (op::ALU_SHR, ALU3, 1),
    (op::ALU_SHL, ALU3, 1),
    (op::ALU_ROTR2, ALU2, 1),
    (op::ALU_ROTR13, ALU2, 1),
    (op::ALU_ROTR22, ALU2, 1),
    (op::ALU_ROTR6, ALU2, 1),
    (op::ALU_ROTR11, ALU2, 1),
    (op::ALU_ROTR25, ALU2, 1),
    (op::ALU_ROTR7, ALU2, 1),
    (op::ALU_ROTR18, ALU2, 1),
    (op::ALU_ROTR17, ALU2, 1),
    (op::ALU_ROTR19, ALU2, 1),
    (op::ALU_SHR3, ALU2, 1),
    (op::ALU_SHR10, ALU2, 1),
];

/// The allocated EFF kinds in kind order: each with its operand slots after `s4 = g^kind`, and
/// its mode set.
const EFF_SPEC: [(u8, &[Slot], u16); 15] = [
    (eff::NOTE_READ, &[C2], 1),                                   // inner
    (eff::EMIT_NOTE_HASH, &[C2], 1),                              // inner
    (eff::NULLIFY_K, &[C2, C2], 1),                               // x, npk_m_hash
    (eff::NULLIFY, &[C2], 1),                                     // value
    (eff::NULLIFY_HS, &[C2], 1),                                  // S
    (eff::EMIT_LOG, &[C2, C2, C2], 1),                            // tag, body_hash, linked ctr
    (eff::PUBLIC_READ, &[C2, C2], 1),                             // slot, value
    (eff::L1_TO_L2_READ, &[C2], 1),                               // msg
    (eff::ARCHIVE_READ, &[C1, C2], 1),                            // block, header hash
    (eff::ENQUEUE_PUBLIC, &[C2, C1, C2, F(0), F(1), F(2)], 0xff), // static, null sender, teardown
    (eff::L2_TO_L1, &[C2, C2], 1),                                // recipient, content
    (eff::SET_FEE_PAYER, &[], 1),
    (eff::END_SETUP, &[], 1),
    (eff::SET_EXPIRY, &[C1], 1), // ts
    (eff::PHASE, &[C2], 1),      // out
];

/// The most slots an instruction has after the opcode (`s4..s15`).
pub const SLOTS: usize = 12;

/// `slots` padded with [`Slot::Z`], after `first` if any.
fn padded(first: Option<Slot>, slots: &[Slot]) -> ([Slot; SLOTS], usize) {
    let mut out = [Z; SLOTS];
    let all = first.into_iter().chain(slots.iter().copied());
    for (to, from) in out.iter_mut().zip(all) {
        *to = from;
    }
    (out, usize::from(first.is_some()) + slots.len())
}

/// The slots (padded with [`Slot::Z`]), their number and the mode set of `opcode` (EFF: of `kind`,
/// after its kind slot); `None` for an opcode not in a v2 unit, or an EFF kind not allocated.
pub fn layout(opcode: u8, kind: u8) -> Option<([Slot; SLOTS], usize, u16)> {
    if opcode == op::EFF {
        let (_, slots, modes) = EFF_SPEC.iter().find(|(k, _, _)| *k == kind)?;
        let (out, n) = padded(Some(Slot::Kind), slots);
        return Some((out, n, *modes));
    }
    let (_, slots, modes) = UNIT_SPEC.iter().find(|(o, _, _)| *o == opcode)?;
    let (out, n) = padded(None, slots);
    Some((out, n, *modes))
}

/// Whether `opcode` may appear in a v2 unit.
pub fn is_unit_opcode(opcode: u8) -> bool {
    opcode == op::EFF || UNIT_SPEC.iter().any(|(o, _, _)| *o == opcode)
}

/// Whether `kind` is an allocated EFF kind (R3).
pub fn is_eff_kind(kind: u8) -> bool {
    EFF_SPEC.iter().any(|(k, _, _)| *k == kind)
}

// ---------------------------------------------------------------------------------------------
// K = GF(2^64) = F2[x]/(x^64 + x^4 + x^3 + x + 1), g = x.

/// The product of two elements of K.
pub const fn kmul(mut a: u64, mut b: u64) -> u64 {
    let mut r = 0u64;
    while b != 0 {
        if b & 1 == 1 {
            r ^= a;
        }
        b >>= 1;
        let carry = a >> 63;
        a <<= 1;
        if carry == 1 {
            a ^= 0x1b;
        }
    }
    r
}

/// `g^e`.
pub const fn g_pow(mut e: u64) -> u64 {
    let (mut r, mut base) = (1u64, 2u64);
    while e != 0 {
        if e & 1 == 1 {
            r = kmul(r, base);
        }
        base = kmul(base, base);
        e >>= 1;
    }
    r
}

/// Baby steps of the discrete logarithm below `2^16`: `g^j` for `j < 256`.
const BABY: usize = 256;

/// `g^-256`: the group has order `2^64 - 1`.
const G_MINUS_BABY: u64 = g_pow(u64::MAX - BABY as u64);

/// The discrete logarithms of `I0` words below `2^16` (`encode_ref._dlog`): baby-step giant-step
/// over a table of `g^j`, `j < 256`, made once per validation.
pub struct Dlog {
    baby: [(u64, u16); BABY],
}

impl Default for Dlog {
    fn default() -> Dlog {
        Dlog::new()
    }
}

impl Dlog {
    pub fn new() -> Dlog {
        let mut baby = [(0u64, 0u16); BABY];
        let mut x = 1u64;
        for (j, entry) in baby.iter_mut().enumerate() {
            *entry = (x, j as u16);
            x = kmul(x, 2);
        }
        baby.sort_unstable();
        Dlog { baby }
    }

    /// The least `e < 2^16` with `g^e = w`, or `None`.
    pub fn log(&self, w: u64) -> Option<u32> {
        let mut y = w;
        for i in 0..(MAX_IMAGE_OPERAND as usize / BABY) {
            if let Ok(at) = self.baby.binary_search_by_key(&y, |(x, _)| *x) {
                let (_, j) = self.baby.get(at)?;
                return Some((i * BABY) as u32 + u32::from(*j));
            }
            y = kmul(y, G_MINUS_BABY);
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------

/// A registration rule. R7 (EMIT_LOG's length) is withdrawn in encoding v2 and never returned; it
/// keeps its number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    R1,
    R2,
    R3,
    R4,
    R5,
    R6,
    R7,
    R8,
    R9,
}

/// Why a unit is refused: the rule, the instruction's index (0 for R1) and what broke it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Refused {
    pub rule: Rule,
    pub pc: usize,
    pub detail: &'static str,
}

/// A decoded instruction: `encode_ref.decode_instr`'s `(name, mode, operands)`. The operands are in
/// slot order, flags and zero slots left out: cells and the EFF kind as their byte, `k0`/`k1` as
/// the K word, `g2` as the exponent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instr {
    pub opcode: u8,
    pub mode: u8,
    operands: [u64; SLOTS],
    count: usize,
}

impl Instr {
    pub fn operands(&self) -> &[u64] {
        self.operands.get(..self.count).unwrap_or_default()
    }
}

fn word(b: &[u8; INSTR_BYTES], at: usize) -> u64 {
    let mut w = [0u8; 8];
    if let Some(bytes) = b.get(at..at + 8) {
        w.copy_from_slice(bytes);
    }
    u64::from_le_bytes(w)
}

fn byte(b: &[u8; INSTR_BYTES], at: usize) -> u8 {
    b.get(at).copied().unwrap_or(0)
}

fn put(b: &mut [u8; INSTR_BYTES], at: usize, bytes: &[u8]) {
    if let Some(to) = b.get_mut(at..at + bytes.len()) {
        to.copy_from_slice(bytes);
    }
}

/// Why [`encode_instr`] cannot encode an instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EncodingError(pub &'static str);

/// The encoding of an instruction (`encode_ref.encode_instr`): `operands` in slot order, flags
/// excluded (they come from `mode`): cells as offsets, the EFF kind, `k0`/`k1` K words, `g2` the
/// exponent `e` (encoded `g^e`).
pub fn encode_instr(
    opcode: u8,
    mode: u8,
    operands: &[u64],
) -> Result<[u8; INSTR_BYTES], EncodingError> {
    if !is_unit_opcode(opcode) {
        return Err(EncodingError("opcode not allowed in a unit"));
    }
    let kind = if opcode == op::EFF { operands.first().copied().unwrap_or(u64::MAX) } else { 0 };
    let kind = u8::try_from(kind).map_err(|_| EncodingError("EFF kind"))?;
    let (slots, n, modes) = layout(opcode, kind).ok_or(EncodingError("EFF kind"))?;
    if mode >= 16 || modes & (1 << mode) == 0 {
        return Err(EncodingError("mode"));
    }
    let slots = slots.get(..n).unwrap_or_default();
    if operands.len() != slots.iter().filter(|s| s.has_value()).count() {
        return Err(EncodingError("operand count"));
    }
    let mut b = [0u8; INSTR_BYTES];
    put(&mut b, 0, &[opcode, mode]);
    let mut values = operands.iter();
    for (j, slot) in slots.iter().enumerate() {
        if !slot.has_value() {
            continue;
        }
        let v = *values.next().ok_or(EncodingError("operand count"))?;
        let at = 2 + j;
        match slot {
            Slot::C1 | Slot::C2 | Slot::C4 | Slot::Cout => {
                let run = slot.run(mode).unwrap_or(1) as u64;
                if v + run > FRAME_CAP as u64 {
                    return Err(EncodingError("cell over FRAME_CAP"));
                }
                put(&mut b, at, &[v as u8]);
            }
            Slot::Kind => put(&mut b, at, &[v as u8]),
            Slot::K0 => put(&mut b, 16, &v.to_le_bytes()),
            Slot::K1 => put(&mut b, 24, &v.to_le_bytes()),
            Slot::G2 => {
                if v >= u64::from(MAX_IMAGE_OPERAND) {
                    return Err(EncodingError("o2 exponent"));
                }
                put(&mut b, 16, &g_pow(v).to_le_bytes());
            }
            Slot::Z | Slot::F(_) => {}
        }
    }
    Ok(b)
}

/// The instruction `b` at index `pc`, checked against R2-R8 in `validate_ref._check_instr`'s order.
pub fn check_instr(b: &[u8; INSTR_BYTES], pc: usize, dlog: &Dlog) -> Result<Instr, Refused> {
    let refuse = |rule, detail| Err(Refused { rule, pc, detail });
    let opcode = byte(b, 0);
    let mode = byte(b, 1);
    if !is_unit_opcode(opcode) {
        return refuse(Rule::R2, "opcode not allowed in a v2 unit");
    }
    let kind = byte(b, 2);
    if opcode == op::EFF && !is_eff_kind(kind) {
        return refuse(Rule::R3, "EFF kind retired or reserved");
    }
    let Some((slots, n, modes)) = layout(opcode, kind) else {
        return refuse(Rule::R2, "opcode not allowed in a v2 unit");
    };
    if mode >= 16 || modes & (1 << mode) == 0 {
        return refuse(Rule::R4, "mode not in the opcode's mode set");
    }
    let slots = slots.get(..n).unwrap_or_default();
    let mut operands = [0u64; SLOTS];
    let mut count = 0;
    for (j, slot) in slots.iter().enumerate() {
        let at = 2 + j;
        // PLACEHOLDER(Q31) in validate_ref: an EFF cell operand counts 2 cells, whatever its width.
        let run = slot.run(mode).map(|run| if opcode == op::EFF { 2 } else { run });
        if let Some(run) = run
            && usize::from(byte(b, at)) + run > FRAME_CAP
        {
            return refuse(Rule::R5, "cell run over FRAME_CAP");
        }
        let value = match slot {
            Slot::C1 | Slot::C2 | Slot::C4 | Slot::Cout | Slot::Kind => u64::from(byte(b, at)),
            Slot::K0 => word(b, 16),
            Slot::K1 => word(b, 24),
            Slot::G2 => match dlog.log(word(b, 16)) {
                Some(e) => u64::from(e),
                None => return refuse(Rule::R6, "DEREF o2 is not g^e, e < 2^16"),
            },
            Slot::Z | Slot::F(_) => continue,
        };
        if let Some(to) = operands.get_mut(count) {
            *to = value;
        }
        count += 1;
    }
    let instr = Instr { opcode, mode, operands, count };
    match encode_instr(opcode, mode, instr.operands()) {
        Ok(again) if again == *b => Ok(instr),
        Ok(_) => refuse(Rule::R8, "re-encode differs"),
        Err(_) => refuse(Rule::R8, "not canonical"),
    }
}

/// Validates a unit's code against R1-R9 and returns its decoded instructions.
pub fn validate_unit(code: &[u8]) -> Result<Vec<Instr>, Refused> {
    validate_unit_with(code, &Dlog::new())
}

/// [`validate_unit`] with a discrete logarithm table made once for several units.
pub fn validate_unit_with(code: &[u8], dlog: &Dlog) -> Result<Vec<Instr>, Refused> {
    if code.is_empty() || code.len() % INSTR_BYTES != 0 || code.len() > MAX_UNIT_BYTES {
        return Err(Refused { rule: Rule::R1, pc: 0, detail: "unit length" });
    }
    let (instrs, _) = code.as_chunks::<INSTR_BYTES>();
    let out = instrs
        .iter()
        .enumerate()
        .map(|(pc, b)| check_instr(b, pc, dlog))
        .collect::<Result<Vec<_>, _>>()?;
    match out.last() {
        Some(last) if last.opcode == op::END || last.opcode == op::JUMP => Ok(out),
        _ => Err(Refused { rule: Rule::R9, pc: out.len().saturating_sub(1), detail: "tail" }),
    }
}

/// The admitted opcode set (`encode_ref.opset_bytes`): per unit opcode `[op, slots, mode mask (2
/// bytes LE), slot codes..]`; per allocated EFF kind `[30, kind, slots, mode mask, slot codes..]`;
/// then the number of allocated kinds (15).
pub fn opset_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    for (opcode, slots, modes) in UNIT_SPEC {
        out.extend_from_slice(&[opcode, slots.len() as u8]);
        out.extend_from_slice(&modes.to_le_bytes());
        out.extend(slots.iter().map(|s| s.code()));
    }
    for (kind, slots, modes) in EFF_SPEC {
        out.extend_from_slice(&[op::EFF, kind, slots.len() as u8, modes as u8]);
        out.extend(slots.iter().map(|s| s.code()));
    }
    out.push(EFF_SPEC.len() as u8);
    out
}

#[cfg(feature = "pq1fr")]
pub use bind::*;

/// The binding of validated units to a class (pq1-fr's hashes).
#[cfg(feature = "pq1fr")]
mod bind {
    use alloc::vec::Vec;

    use aztec_crypto::Fr;
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::constants::generated::FUNCTION_TREE_HEIGHT;
    use crate::hashing::{compute_contract_class_id, compute_private_functions_root};
    use crate::pq1fr::t253;

    /// `K_CODE = BLAKE3("aztec-pq/fr1/CODE")`, the key of a unit's code digest (E-interface.md
    /// §3i (2), `encode_ref.CODE_KEY`).
    pub const CODE_KEY: [u8; 32] = [
        0x46, 0xe8, 0x9a, 0xd8, 0x4a, 0xf6, 0xeb, 0x98, 0x7b, 0xf4, 0x4d, 0x03, 0x74, 0x8c, 0x9d,
        0xde, 0x62, 0xe1, 0x4c, 0x44, 0x62, 0x02, 0x14, 0x82, 0x47, 0xba, 0xe3, 0x1e, 0x42, 0xaf,
        0x32, 0x14,
    ];

    /// `K_FNLEAF = BLAKE3("aztec-pq/fr1/FNLEAF")` (E-interface.md §3i (1)).
    pub const K_FNLEAF: [u8; 32] = [
        0xbc, 0x4e, 0xf7, 0xa0, 0xfd, 0xb2, 0xc1, 0x34, 0x88, 0x39, 0xee, 0xf1, 0xa8, 0xa1, 0xec,
        0xb0, 0x71, 0x25, 0x7c, 0x61, 0xef, 0x89, 0x4f, 0xbc, 0x72, 0x90, 0x66, 0x09, 0x47, 0x59,
        0x2a, 0x54,
    ];

    /// The opcode-ABI version FNLEAF binds, a protocol constant (E-interface.md §3i (1), encoding
    /// v2's `abiv`, `proto::abiv()`): `0fe0a66c…f6bab649`, which [`abiv`] derives from this
    /// validator's opset (a test checks it).
    pub const FNLEAF_ABIV: [u8; 32] = [
        0x0f, 0xe0, 0xa6, 0x6c, 0xb7, 0x40, 0x44, 0xe3, 0xb6, 0xf6, 0x15, 0xa6, 0x64, 0x5f, 0xa5,
        0x99, 0xe4, 0xac, 0x9d, 0x8b, 0xad, 0xe8, 0x33, 0x97, 0x57, 0x03, 0xb6, 0x09, 0xf6, 0xba,
        0xb6, 0x49,
    ];

    /// A unit's code digest: `BLAKE3.keyed_hash(K_CODE, code)` (`encode_ref.code_digest`).
    pub fn code_digest(code: &[u8]) -> [u8; 32] {
        *blake3::keyed_hash(&CODE_KEY, code).as_bytes()
    }

    /// The ABI version digest `abiv` v2 of this validator's encoding v2 opset (`encode_ref.abiv` at
    /// leanVM-bake r4-merkle-t253 df5d5a506e): BLAKE3 of 32 u32 LE words: "RV4U", "NABI", the
    /// versions and bounds, the opset hash, `BLAKE3(KEY_CTX)`. It equals [`FNLEAF_ABIV`].
    pub fn abiv() -> [u8; 32] {
        let head: [u32; 16] = [
            u32::from_le_bytes(*b"RV4U"),
            u32::from_le_bytes(*b"NABI"),
            ABI_VERSION,
            VALIDATOR_VERSION,
            FRAME_CAP as u32,
            ENC_VERSION,
            MAX_IMAGE_OPERAND.trailing_zeros(),
            (CHUNK_LEN / INSTR_BYTES) as u32,
            META_FMT,
            MAX_CHUNKS.trailing_zeros(),
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let mut bytes = Vec::with_capacity(128);
        head.iter().for_each(|w| bytes.extend_from_slice(&w.to_le_bytes()));
        bytes.extend_from_slice(blake3::hash(&opset_bytes()).as_bytes());
        bytes.extend_from_slice(blake3::hash(KEY_CTX).as_bytes());
        *blake3::hash(&bytes).as_bytes()
    }

    /// A unit's span `g^(32 n_chunks)` in K, `n_chunks = ceil(len / 1024)` (E-interface.md §3i (2),
    /// `proto::unit_span`): a function of the code's length alone, not of where the unit is placed.
    pub fn unit_span(code_len: usize) -> u64 {
        g_pow(32 * code_len.div_ceil(CHUNK_LEN) as u64)
    }

    /// The raw FNLEAF digest `H_FNLEAF(abiv, (selector, span, 0, 0), code_digest)`: the keyed BLAKE3
    /// of the 96 bytes `abiv || LE64(selector) || LE64(span) || 0^16 || code_digest`
    /// (E-interface.md §3i (1), `proto::fnleaf_raw`).
    pub fn fnleaf_raw(selector: u32, span: u64, code_digest: &[u8; 32]) -> [u8; 32] {
        let mut preimage = [0u8; 96];
        let (abiv, rest) = preimage.split_at_mut(32);
        let (word, digest) = rest.split_at_mut(32);
        abiv.copy_from_slice(&FNLEAF_ABIV);
        let (sel, span_bytes) = word.split_at_mut(8);
        sel.copy_from_slice(&u64::from(selector).to_le_bytes());
        if let Some(to) = span_bytes.get_mut(..8) {
            to.copy_from_slice(&span.to_le_bytes());
        }
        digest.copy_from_slice(code_digest);
        *blake3::keyed_hash(&K_FNLEAF, &preimage).as_bytes()
    }

    /// A function's `program_id_fr = T253(FNLEAF)` from its selector and unit code bytes alone
    /// (E-interface.md §3i (3), `proto::program_id_fr`): the code digest and the span are both
    /// computed from `code`, whatever it is; validity (R1-R9) is [`validate_functions`]'.
    pub fn program_id(selector: u32, code: &[u8]) -> Fr {
        t253(&fnleaf_raw(selector, unit_span(code.len()), &code_digest(code)))
    }

    /// A function selector as the VM takes it, a u32; `None` if `selector` is not below `2^32`.
    pub fn selector_u32(selector: &Fr) -> Option<u32> {
        match selector.to_canonical_limbs() {
            [low, 0, 0, 0] => u32::try_from(low).ok(),
            _ => None,
        }
    }

    /// A private function of a published class: its selector and its unit's code bytes.
    #[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
    pub struct PrivateFunction {
        pub selector: Fr,
        pub code: Vec<u8>,
    }

    /// Why a class's private functions are refused.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum ClassRefusal {
        /// The function at this index (in the given order) breaks a unit rule.
        Unit(usize, Refused),
        /// More functions than the private functions tree holds.
        TooManyFunctions,
        /// Two functions with the same selector.
        DuplicateSelector,
        /// A selector not below `2^32`, which no function leaf takes.
        SelectorRange,
    }

    /// The function leaves' `(selector, program_id)` of `functions`, whatever their units; `None`
    /// if a selector is not a u32.
    pub fn program_ids(functions: &[PrivateFunction]) -> Option<Vec<(Fr, Fr)>> {
        functions
            .iter()
            .map(|f| Some((f.selector, program_id(selector_u32(&f.selector)?, &f.code))))
            .collect()
    }

    /// The private functions root of `functions` (E-interface.md §3i (4)-(5): leaves
    /// `T253(H_PRIVATE_FUNCTION_LEAF(selector, program_id))`, sorted by selector, empty leaf 0:
    /// [`compute_private_functions_root`]), whatever their units: what a class id binds. `None` if
    /// the tree cannot hold them or a selector is not a u32.
    pub fn functions_root(functions: &[PrivateFunction]) -> Option<Fr> {
        if functions.len() > 1 << FUNCTION_TREE_HEIGHT {
            return None;
        }
        Some(compute_private_functions_root(&program_ids(functions)?))
    }

    /// The class id of a class of `functions` (E-interface.md §3i (6)): pq1-fr's
    /// `T253(H_CONTRACT_CLASS_ID(artifact_hash, fn_root, public_bytecode_commitment))` over
    /// [`functions_root`], a pure function of the selectors and code bytes. `None` as for
    /// [`functions_root`].
    pub fn class_id(
        artifact_hash: &Fr,
        functions: &[PrivateFunction],
        public_bytecode_commitment: &Fr,
    ) -> Option<Fr> {
        let root = functions_root(functions)?;
        Some(compute_contract_class_id(artifact_hash, &root, public_bytecode_commitment))
    }

    /// Whether a class of `functions` may be registered: every selector a u32, no two the same,
    /// and every unit passes R1-R9 (the first that does not, in the given order, is the refusal).
    pub fn validate_functions(functions: &[PrivateFunction]) -> Result<(), ClassRefusal> {
        if functions.len() > 1 << FUNCTION_TREE_HEIGHT {
            return Err(ClassRefusal::TooManyFunctions);
        }
        let mut selectors = functions
            .iter()
            .map(|f| selector_u32(&f.selector).ok_or(ClassRefusal::SelectorRange))
            .collect::<Result<Vec<u32>, _>>()?;
        selectors.sort_unstable();
        if selectors.windows(2).any(|w| w.first() == w.get(1)) {
            return Err(ClassRefusal::DuplicateSelector);
        }
        let dlog = Dlog::new();
        for (i, f) in functions.iter().enumerate() {
            validate_unit_with(&f.code, &dlog).map_err(|r| ClassRefusal::Unit(i, r))?;
        }
        Ok(())
    }

    /// [`validate_functions`], then [`functions_root`].
    pub fn validated_functions_root(functions: &[PrivateFunction]) -> Result<Fr, ClassRefusal> {
        validate_functions(functions)?;
        functions_root(functions).ok_or(ClassRefusal::TooManyFunctions)
    }
}

#[cfg(test)]
mod tests;
