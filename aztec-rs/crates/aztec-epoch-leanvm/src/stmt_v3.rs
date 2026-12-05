//! TxStatement version 3 (leanvm-bake `docs/vm-rev4/E-interface.md` §3b, reference `e_ref.py`
//! `encode_v3` / `decode_v3` / `check_v3` / `digest_v3`, vectors `e_vectors_v3.json`): the wire
//! statement a rev-4 leanVM client proof commits to, and its digest `D`.
//!
//! ```text
//! statement = head (70 cells) || for g in 0..12: cell(item count) || the items
//! D         = BLAKE3_keyed(K_TX, head || enc_groups),  enc_groups = for g: cell(n_g) || G_g
//! G_g       = the chain of group g's blocks: cv_0 = K_EFF_G<g>,
//!             cv' = compress(cv, block, counter 0, len 64, KEYED_HASH),  n_g = the block count
//! ```
//!
//! Cells are 16 bytes little-endian; a Field is two cells (32 bytes LE) and must be canonical
//! (`< r`). [`digest_v3`] checks every decode rule (§3b "Decode rules" 1-5: magic and shape, the
//! gap rule, the protocol nullifier's presence, counts, ranges, canonical fields, no trailing
//! bytes, expiration not 0) while it hashes, in one pass and without allocating: what the route
//! runs per transaction. [`decode_v3`] and [`encode_v3`] are the structured forms (node, PXE,
//! tests). The hashes run on leanvm-bake's BLAKE3 compression (`verifier::blake3::compress`), the
//! BLAKE3f precompile in a ZisK guest.
//!
//! This module uses `core` and `alloc` only.
//!
//! **Turbo's kernel.** [`from_kernel`] and [`to_kernel`] map Turbo's hiding-kernel public inputs
//! (`aztec_epoch::kernel`) to and from a v3 statement. The map is not total, so the epoch-72 route
//! keeps statement v1 for its client proofs and runs v3 as a parallel mode: Turbo's anchor header
//! has 23 fields where v3's has 25 (the validated-class snapshot, which Turbo lacks: the map puts
//! the two extra fields beside the kernel, [`HeaderExt`]); a public kernel has a class-log slot in
//! each half where v3 has one group (the map refuses a public kernel with a class log); v3 has no
//! `vk_tree_root` (the route's constant); and any kernel whose arrays are not dense (a zero inside a
//! list), whose log has nonzero fields past its length, or whose fields overflow v3's integer
//! cells, is refused.

use alloc::vec::Vec;

use aztec_crypto::Fr;
use aztec_epoch::kernel::TxKind;

use crate::b3::{KeyedHasher, chain_compress, keyed_hash_short};

/// The statement's version, at bytes 4-5 of the magic cell. Never 2 (v2 is §3a's, frozen).
pub const V3: u16 = 3;
pub const N_GROUPS: usize = 12;
/// Head fields of Turbo's 23-field anchor header plus the validated-class snapshot's 2.
pub const HEADER_FIELDS: usize = 25;
pub const HEAD_CELLS: usize = 70;
pub const HEAD_BYTES: usize = 16 * HEAD_CELLS;
/// Log fields per log, the tag included.
pub const MAX_LOG_FIELDS: usize = 16;

/// Group ids (E-interface §1).
pub const NH_NR: usize = 0;
pub const NH_RV: usize = 1;
pub const NULL_NR: usize = 2;
pub const NULL_RV: usize = 3;
pub const LOG_NR: usize = 4;
pub const LOG_RV: usize = 5;
pub const L2L1_NR: usize = 6;
pub const L2L1_RV: usize = 7;
pub const PUB_NR: usize = 8;
pub const PUB_RV: usize = 9;
pub const TEARDOWN: usize = 10;
pub const CLASS_LOG: usize = 11;

/// The groups a private-only statement (shape 0) leaves empty.
const REVERTIBLE_HALF: [usize; 6] = [NH_RV, NULL_RV, LOG_RV, L2L1_RV, PUB_RV, TEARDOWN];

/// What a group's items are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupKind {
    NoteHash,
    Nullifier,
    Log,
    L2L1,
    Call,
    Teardown,
    ClassLog,
}

pub const fn group_kind(g: usize) -> GroupKind {
    match g {
        NH_NR | NH_RV => GroupKind::NoteHash,
        NULL_NR | NULL_RV => GroupKind::Nullifier,
        LOG_NR | LOG_RV => GroupKind::Log,
        L2L1_NR | L2L1_RV => GroupKind::L2L1,
        PUB_NR | PUB_RV => GroupKind::Call,
        TEARDOWN => GroupKind::Teardown,
        _ => GroupKind::ClassLog,
    }
}

/// Each group kind's item cap (§3b rule 4).
pub const fn max_items(k: GroupKind) -> usize {
    match k {
        GroupKind::NoteHash | GroupKind::Nullifier | GroupKind::Log => 64,
        GroupKind::L2L1 => 8,
        GroupKind::Call => 32,
        GroupKind::Teardown | GroupKind::ClassLog => 1,
    }
}

/// Why a statement is refused (each a rule of §3b).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum V3Error {
    /// The bytes end inside the statement.
    Truncated,
    /// Bytes after the last group.
    Trailing,
    /// The magic cell is not `"AZPQ" || u16 3 || u8 shape || 0` with shape 0 or 1 (rule 1).
    Magic,
    /// A Field is not canonical (`>= r`) (rule 4).
    NonCanonical,
    /// An integer cell out of its range (u32 gas, u64 expiration, the class log's u32 length,
    /// is_static 0/1) (rule 4).
    Range,
    /// `expiration_timestamp == 0` (rule 5).
    Expiration,
    /// Shape 1 without a public call, or shape 0 with one (rule 1).
    Shape,
    /// A private-only statement with a revertible item or a teardown request (rule 1).
    RevertibleInPrivate,
    /// No protocol nullifier: the non-revertible nullifiers are empty (rule 3).
    NoNullifier,
    /// More items than the group's cap (rule 4).
    TooManyItems(usize),
    /// A log of 0 or more than 16 fields (rule 4).
    LogLength,
    /// An item whose key field is zero: a gap in a list (rule 2). The group.
    ZeroItem(usize),
    /// An L2-to-L1 recipient of 160 bits or more (rule 2).
    Recipient,
}

/// `r`, BN254's scalar field modulus, as 32 little-endian bytes.
const R_LE: [u8; 32] = {
    let be: [u8; 32] = [
        0x30, 0x64, 0x4e, 0x72, 0xe1, 0x31, 0xa0, 0x29, 0xb8, 0x50, 0x45, 0xb6, 0x81, 0x81, 0x58,
        0x5d, 0x28, 0x33, 0xe8, 0x48, 0x79, 0xb9, 0x70, 0x91, 0x43, 0xe1, 0xf5, 0x93, 0xf0, 0x00,
        0x00, 0x01,
    ];
    let mut le = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        le[i] = be[31 - i];
        i += 1;
    }
    le
};

/// Whether 32 little-endian bytes are a canonical Field (`< r`).
pub fn is_canonical(x: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        if x[i] != R_LE[i] {
            return x[i] < R_LE[i];
        }
    }
    false
}

const fn unhex32(s: &str) -> [u8; 32] {
    let b = s.as_bytes();
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        let hi = (b[2 * i] as char).to_digit(16).unwrap();
        let lo = (b[2 * i + 1] as char).to_digit(16).unwrap();
        out[i] = (hi * 16 + lo) as u8;
        i += 1;
    }
    out
}

/// `K_<D> = BLAKE3("aztec-pq/v1/" || D)` (E-interface §3a; tested against the hash).
pub const K_TX_STATEMENT: [u8; 32] =
    unhex32("ce557459f45c31dd58068ac5bb3e8e632befe30b7692fef79f60fc59ca3ec35e");
pub const K_LOG_BODY: [u8; 32] =
    unhex32("0f6c7a1dbb41e8a2262cbf9a1ff5099916249225ab7062920a8313161cda26ad");
/// `K_TX_EFFECTS_G<g>`, the chains' IVs.
pub const K_EFF_G: [[u8; 32]; N_GROUPS] = [
    unhex32("fd8cb6164bd9581d5d019a0c598c1a587b99d3812dc4e2b9b6fa02345bf9fabc"),
    unhex32("3870b7b4b016e7be62ec05359f296e138de424c3d5922ce99b99a6c19decd1a6"),
    unhex32("f67616e5423ef9bed00869f721f7759a4fa107868baa4cc7820d297ba38336fd"),
    unhex32("5fcad43c4c0a02e0daaf0d078259911a8be5223f01948ad947bc949a444dfc8f"),
    unhex32("12cd0722bbe45c26663838a54994b1c625ca70bd3f6ae89974380e5f94a745c5"),
    unhex32("91bda2d47da17ee7a49fc1b6268db9626257198672ff2ec91bc8272bfc1b691e"),
    unhex32("e0d1a69e31148db0b0db66a0d0597c248e0e92e60e4a74e33b8f9fb85904a280"),
    unhex32("a4cd87509f252be2049515957c027505305077a865750a68e2682fc831c7ac3f"),
    unhex32("eb804440434a4d14d9715a23ef9d8ec3862d1cdfb3b9e0ad4b9d403b50ec15d8"),
    unhex32("be225567a442299f594896f8274fd77b4e799882a8d1e631d012724aeb72583e"),
    unhex32("cf4a29e2a2ddbbf2112bd29d8e2b2d00f9fdc4d5f76922e39f952bd5d07d4a58"),
    unhex32("4f3c79af1aa5b829f5a2725c65a62d78801c834230eb3fe6ec081b62314cd4b5"),
];

/// The magic cell's value for `shape`.
pub const fn magic_v3(shape: u8) -> u128 {
    u32::from_le_bytes(*b"AZPQ") as u128 | (V3 as u128) << 32 | (shape as u128) << 48
}

// ---- The structured statement ----

/// A Field as 32 little-endian bytes.
pub type Field = [u8; 32];

/// The head (70 cells).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Head {
    pub shape: u8,
    pub header: [Field; HEADER_FIELDS],
    pub chain_id: Field,
    pub version: Field,
    /// `[da, l2]`.
    pub gas_limits: [u32; 2],
    pub teardown_gas_limits: [u32; 2],
    pub max_fees_per_gas: [u128; 2],
    pub max_priority_fees_per_gas: [u128; 2],
    pub protocol_contracts_hash: Field,
    pub gas_used: [u32; 2],
    pub fee_payer: Field,
    pub expiration_timestamp: u64,
}

/// One item of a group.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Item {
    /// A note hash or a nullifier.
    Value(Field),
    /// A log's fields, the tag first (1..=16).
    Log(Vec<Field>),
    L2L1 { recipient: Field, content: Field, sender: Field },
    /// A public call request (PUB_* or TEARDOWN).
    Call { msg_sender: Field, contract: Field, is_static: bool, calldata_hash: Field },
    ClassLog { value: Field, length: u32, address: Field },
}

/// A decoded statement.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Statement {
    pub head: Head,
    pub groups: [Vec<Item>; N_GROUPS],
}

// ---- The one-pass reader: decode rules and the digest ----

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Result<&'a [u8; N], V3Error> {
        let s = self.b.get(self.at..self.at + N).ok_or(V3Error::Truncated)?;
        self.at += N;
        Ok(s.try_into().expect("N bytes"))
    }

    fn cell(&mut self) -> Result<u128, V3Error> {
        Ok(u128::from_le_bytes(*self.take::<16>()?))
    }

    fn field(&mut self) -> Result<&'a Field, V3Error> {
        let f = self.take::<32>()?;
        if is_canonical(f) { Ok(f) } else { Err(V3Error::NonCanonical) }
    }

    fn uint(&mut self, bits: u32) -> Result<u128, V3Error> {
        let x = self.cell()?;
        if bits < 128 && x >> bits != 0 { Err(V3Error::Range) } else { Ok(x) }
    }
}

fn is_zero(f: &Field) -> bool {
    f.iter().all(|&b| b == 0)
}

/// What a walk does with each item: [`digest_v3`] hashes, [`decode_v3`] collects.
trait Visit {
    fn head(&mut self, head: &[u8; HEAD_BYTES], parsed: Head);
    fn item(&mut self, g: usize, item: ItemRef<'_>);
}

/// An item as the walk reads it, borrowed from the statement.
pub enum ItemRef<'a> {
    Value(&'a Field),
    /// The log's length and its fields' bytes (32 each).
    Log(usize, &'a [u8]),
    L2L1(&'a Field, &'a Field, &'a Field),
    Call(&'a Field, &'a Field, bool, &'a Field),
    ClassLog(&'a Field, u32, &'a Field),
}

/// Every decode rule of §3b, then `visit` sees the head and each item, in order. Nothing is
/// visited unless the whole statement passes (the head first: its checks are local).
fn walk(bytes: &[u8], visit: &mut impl Visit) -> Result<(), V3Error> {
    let mut r = Reader { b: bytes, at: 0 };
    let head_bytes: &[u8; HEAD_BYTES] =
        bytes.get(..HEAD_BYTES).ok_or(V3Error::Truncated)?.try_into().expect("the head");
    let magic = r.cell()?;
    let shape = (magic >> 48) as u8;
    if shape > 1 || magic != magic_v3(shape) {
        return Err(V3Error::Magic);
    }
    let mut header = [[0u8; 32]; HEADER_FIELDS];
    for h in &mut header {
        *h = *r.field()?;
    }
    let chain_id = *r.field()?;
    let version = *r.field()?;
    let mut u32s = [0u32; 4];
    for x in &mut u32s {
        *x = r.uint(32)? as u32;
    }
    let mut u128s = [0u128; 4];
    for x in &mut u128s {
        *x = r.uint(128)?;
    }
    let protocol_contracts_hash = *r.field()?;
    let gas_used = [r.uint(32)? as u32, r.uint(32)? as u32];
    let fee_payer = *r.field()?;
    let expiration_timestamp = r.uint(64)? as u64;
    if expiration_timestamp == 0 {
        return Err(V3Error::Expiration);
    }
    debug_assert_eq!(r.at, HEAD_BYTES);
    let head = Head {
        shape,
        header,
        chain_id,
        version,
        gas_limits: [u32s[0], u32s[1]],
        teardown_gas_limits: [u32s[2], u32s[3]],
        max_fees_per_gas: [u128s[0], u128s[1]],
        max_priority_fees_per_gas: [u128s[2], u128s[3]],
        protocol_contracts_hash,
        gas_used,
        fee_payer,
        expiration_timestamp,
    };
    // First pass: the groups' rules (no visit), recording each group's span.
    let mut spans = [(0usize, 0usize); N_GROUPS];
    for (g, span) in spans.iter_mut().enumerate() {
        let k = group_kind(g);
        let n = r.cell()?;
        if n > max_items(k) as u128 {
            return Err(V3Error::TooManyItems(g));
        }
        *span = (r.at, n as usize);
        for _ in 0..n {
            match k {
                GroupKind::NoteHash | GroupKind::Nullifier => {
                    if is_zero(r.field()?) {
                        return Err(V3Error::ZeroItem(g));
                    }
                }
                GroupKind::Log => {
                    let len = r.cell()?;
                    if !(1..=MAX_LOG_FIELDS as u128).contains(&len) {
                        return Err(V3Error::LogLength);
                    }
                    if is_zero(r.field()?) {
                        return Err(V3Error::ZeroItem(g));
                    }
                    for _ in 1..len {
                        r.field()?;
                    }
                }
                GroupKind::L2L1 => {
                    let recipient = r.take::<32>()?;
                    if is_zero(recipient) {
                        return Err(V3Error::ZeroItem(g));
                    }
                    if recipient[20..].iter().any(|&b| b != 0) {
                        return Err(V3Error::Recipient);
                    }
                    r.field()?;
                    r.field()?;
                }
                GroupKind::Call | GroupKind::Teardown => {
                    r.field()?;
                    if is_zero(r.field()?) {
                        return Err(V3Error::ZeroItem(g));
                    }
                    r.uint(1)?;
                    r.field()?;
                }
                GroupKind::ClassLog => {
                    if is_zero(r.field()?) {
                        return Err(V3Error::ZeroItem(g));
                    }
                    r.uint(32)?;
                    r.field()?;
                }
            }
        }
    }
    if r.at != bytes.len() {
        return Err(V3Error::Trailing);
    }
    let public = spans[PUB_NR].1 + spans[PUB_RV].1 + spans[TEARDOWN].1 > 0;
    if (shape == 1) != public {
        return Err(V3Error::Shape);
    }
    if shape == 0 && REVERTIBLE_HALF.iter().any(|&g| spans[g].1 != 0) {
        return Err(V3Error::RevertibleInPrivate);
    }
    if spans[NULL_NR].1 == 0 {
        return Err(V3Error::NoNullifier);
    }
    // Second pass: the checked items, visited.
    visit.head(head_bytes, head);
    for (g, &(at, n)) in spans.iter().enumerate() {
        let mut r = Reader { b: bytes, at };
        for _ in 0..n {
            let item = match group_kind(g) {
                GroupKind::NoteHash | GroupKind::Nullifier => ItemRef::Value(r.take::<32>()?),
                GroupKind::Log => {
                    let len = r.cell()? as usize;
                    let body = &bytes[r.at..r.at + 32 * len];
                    r.at += 32 * len;
                    ItemRef::Log(len, body)
                }
                GroupKind::L2L1 => ItemRef::L2L1(r.take()?, r.take()?, r.take()?),
                GroupKind::Call | GroupKind::Teardown => {
                    let (s, c) = (r.take()?, r.take()?);
                    let st = r.cell()? == 1;
                    ItemRef::Call(s, c, st, r.take()?)
                }
                GroupKind::ClassLog => {
                    let v = r.take()?;
                    let l = r.cell()? as u32;
                    ItemRef::ClassLog(v, l, r.take()?)
                }
            };
            visit.item(g, item);
        }
    }
    Ok(())
}

/// The chain's 64-byte blocks of one item (E-interface §3a, §3b): one or two.
fn item_blocks(item: &ItemRef<'_>, out: &mut [[u8; 64]; 2]) -> usize {
    *out = [[0u8; 64]; 2];
    match *item {
        ItemRef::Value(v) => {
            out[0][..32].copy_from_slice(v);
            1
        }
        ItemRef::Log(len, body) => {
            out[0][..32].copy_from_slice(&body[..32]);
            out[0][32..].copy_from_slice(&log_body_hash(len, &body[32..]));
            1
        }
        ItemRef::L2L1(recipient, content, sender) => {
            out[0][..32].copy_from_slice(recipient);
            out[0][32..].copy_from_slice(content);
            out[1][..32].copy_from_slice(sender);
            2
        }
        ItemRef::Call(msg_sender, contract, is_static, calldata_hash) => {
            out[0][..32].copy_from_slice(msg_sender);
            out[0][32..].copy_from_slice(contract);
            out[1][..32].copy_from_slice(calldata_hash);
            out[1][32] = u8::from(is_static);
            2
        }
        ItemRef::ClassLog(value, length, address) => {
            out[0][..32].copy_from_slice(value);
            out[0][32..36].copy_from_slice(&length.to_le_bytes());
            out[1][..32].copy_from_slice(address);
            2
        }
    }
}

/// `body_hash = BLAKE3_keyed(K_LOG_BODY, cell(len) || fields[1..len])`: `rest` is fields 1.. (32
/// bytes each). At most 16 + 15 x 32 = 496 bytes: one chunk.
pub fn log_body_hash(len: usize, rest: &[u8]) -> [u8; 32] {
    let mut buf = [0u8; 16 + 32 * (MAX_LOG_FIELDS - 1)];
    buf[..16].copy_from_slice(&(len as u128).to_le_bytes());
    buf[16..16 + rest.len()].copy_from_slice(rest);
    keyed_hash_short(&K_LOG_BODY, &buf[..16 + rest.len()])
}

/// The chains as a walk runs them.
struct Chains {
    cv: [[u32; 8]; N_GROUPS],
    n: [u32; N_GROUPS],
    head: Option<[u8; HEAD_BYTES]>,
}

fn key_words(k: &[u8; 32]) -> [u32; 8] {
    core::array::from_fn(|i| u32::from_le_bytes(k[4 * i..4 * i + 4].try_into().expect("4 bytes")))
}

impl Chains {
    fn new() -> Chains {
        Chains { cv: core::array::from_fn(|g| key_words(&K_EFF_G[g])), n: [0; N_GROUPS], head: None }
    }

    /// `enc_groups`: for each group `cell(n_g) || G_g` (576 bytes).
    fn enc_groups(&self) -> [u8; 48 * N_GROUPS] {
        let mut out = [0u8; 48 * N_GROUPS];
        for g in 0..N_GROUPS {
            out[48 * g..48 * g + 4].copy_from_slice(&self.n[g].to_le_bytes());
            for (i, w) in self.cv[g].iter().enumerate() {
                out[48 * g + 16 + 4 * i..48 * g + 20 + 4 * i].copy_from_slice(&w.to_le_bytes());
            }
        }
        out
    }
}

impl Visit for Chains {
    fn head(&mut self, head: &[u8; HEAD_BYTES], _parsed: Head) {
        self.head = Some(*head);
    }

    fn item(&mut self, g: usize, item: ItemRef<'_>) {
        let mut blocks = [[0u8; 64]; 2];
        let k = item_blocks(&item, &mut blocks);
        for block in &blocks[..k] {
            self.cv[g] = chain_compress(&self.cv[g], block);
            self.n[g] += 1;
        }
    }
}

/// The statement's digest `D`, every decode rule checked (`e_ref.py` `digest_v3`). One pass of
/// checks, one of hashing; no allocation.
pub fn digest_v3(statement: &[u8]) -> Result<[u8; 32], V3Error> {
    let mut chains = Chains::new();
    walk(statement, &mut chains)?;
    Ok(digest_of(&chains))
}

fn digest_of(chains: &Chains) -> [u8; 32] {
    let mut h = KeyedHasher::new(&K_TX_STATEMENT);
    let head = chains.head.as_ref().expect("walked");
    for unit in head.as_chunks::<32>().0 {
        h.update32(unit);
    }
    for unit in chains.enc_groups().as_chunks::<32>().0 {
        h.update32(unit);
    }
    h.finalize()
}

/// The chains `(n_g, G_g)` and `enc_groups` of a statement (tests, against the vectors).
pub fn chains_v3(statement: &[u8]) -> Result<([(u32, [u8; 32]); N_GROUPS], [u8; 576]), V3Error> {
    let mut chains = Chains::new();
    walk(statement, &mut chains)?;
    let enc = chains.enc_groups();
    let out = core::array::from_fn(|g| {
        (chains.n[g], enc[48 * g + 16..48 * g + 48].try_into().expect("32 bytes"))
    });
    Ok((out, enc))
}

struct Collect {
    head: Option<Head>,
    groups: [Vec<Item>; N_GROUPS],
}

impl Visit for Collect {
    fn head(&mut self, _head: &[u8; HEAD_BYTES], parsed: Head) {
        self.head = Some(parsed);
    }

    fn item(&mut self, g: usize, item: ItemRef<'_>) {
        self.groups[g].push(match item {
            ItemRef::Value(v) => Item::Value(*v),
            ItemRef::Log(_, body) => Item::Log(
                body.as_chunks::<32>().0.to_vec(),
            ),
            ItemRef::L2L1(r, c, s) => Item::L2L1 { recipient: *r, content: *c, sender: *s },
            ItemRef::Call(s, c, st, h) => {
                Item::Call { msg_sender: *s, contract: *c, is_static: st, calldata_hash: *h }
            }
            ItemRef::ClassLog(v, l, a) => Item::ClassLog { value: *v, length: l, address: *a },
        });
    }
}

/// The statement, every decode rule checked (`e_ref.py` `decode_v3`).
pub fn decode_v3(statement: &[u8]) -> Result<Statement, V3Error> {
    let mut c = Collect { head: None, groups: Default::default() };
    walk(statement, &mut c)?;
    Ok(Statement { head: c.head.expect("walked"), groups: c.groups })
}

/// The wire statement (`e_ref.py` `encode_v3`), refused as [`decode_v3`] would refuse it.
pub fn encode_v3(s: &Statement) -> Result<Vec<u8>, V3Error> {
    let out = encode_v3_unchecked(s);
    walk(&out, &mut Discard)?;
    Ok(out)
}

/// The wire bytes of `s` with no rule checked (tests: malformed statements). An item of another
/// group's kind, or shape over 1, is written as the bytes it would be in its own group.
#[doc(hidden)]
pub fn encode_v3_unchecked(s: &Statement) -> Vec<u8> {
    let h = &s.head;
    let mut out = Vec::with_capacity(HEAD_BYTES + 64 * 8);
    let cell = |out: &mut Vec<u8>, x: u128| out.extend_from_slice(&x.to_le_bytes());
    cell(&mut out, magic_v3(h.shape));
    for f in &h.header {
        out.extend_from_slice(f);
    }
    out.extend_from_slice(&h.chain_id);
    out.extend_from_slice(&h.version);
    for x in h.gas_limits.iter().chain(&h.teardown_gas_limits) {
        cell(&mut out, u128::from(*x));
    }
    for x in h.max_fees_per_gas.iter().chain(&h.max_priority_fees_per_gas) {
        cell(&mut out, *x);
    }
    out.extend_from_slice(&h.protocol_contracts_hash);
    for x in &h.gas_used {
        cell(&mut out, u128::from(*x));
    }
    out.extend_from_slice(&h.fee_payer);
    cell(&mut out, u128::from(h.expiration_timestamp));
    for items in &s.groups {
        cell(&mut out, items.len() as u128);
        for it in items {
            match it {
                Item::Value(v) => out.extend_from_slice(v),
                Item::Log(f) => {
                    cell(&mut out, f.len() as u128);
                    for x in f {
                        out.extend_from_slice(x);
                    }
                }
                Item::L2L1 { recipient, content, sender } => {
                    for x in [recipient, content, sender] {
                        out.extend_from_slice(x);
                    }
                }
                Item::Call { msg_sender, contract, is_static, calldata_hash } => {
                    out.extend_from_slice(msg_sender);
                    out.extend_from_slice(contract);
                    cell(&mut out, u128::from(*is_static));
                    out.extend_from_slice(calldata_hash);
                }
                Item::ClassLog { value, length, address } => {
                    out.extend_from_slice(value);
                    cell(&mut out, u128::from(*length));
                    out.extend_from_slice(address);
                }
            }
        }
    }
    out
}

struct Discard;

impl Visit for Discard {
    fn head(&mut self, _: &[u8; HEAD_BYTES], _: Head) {}
    fn item(&mut self, _: usize, _: ItemRef<'_>) {}
}

// ---- Turbo's kernel public inputs <-> v3 ----

/// Why a kernel has no v3 statement (the map's partiality), or a statement no kernel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MapError {
    /// The kernel is not of its kind's length.
    Length,
    /// A list with a zero inside it (Turbo's readers stop at the first zero), or a zero item
    /// followed by a nonzero one. The kernel offset.
    Gap(usize),
    /// A log whose fields past its length are not zero, or whose length is over 16 or whose tag is
    /// zero while it has fields. The kernel offset.
    Log(usize),
    /// A value out of a v3 integer cell's range (gas: u32, expiration: u64, fees: u128, a class
    /// log's length: u32, is_static: 0/1). The kernel offset.
    Range(usize),
    /// A public kernel with a contract class log: v3 has one class-log group, Turbo's public kernel
    /// one slot per half.
    PublicClassLog,
    /// A public kernel without a public call, which v3's shape cannot say.
    PublicWithoutCall,
    /// The statement's shape is not the transaction's kind.
    Kind,
    /// The statement does not decode.
    Statement(V3Error),
}

/// The two v3 header fields Turbo's anchor header does not have (the validated-class snapshot,
/// header[23..25]).
pub type HeaderExt = [Field; 2];

// Turbo's kernel layout (aztec_epoch::kernel; the noir structs' serialization).
const BLOCK_HEADER: usize = 23;
const CHAIN_ID: usize = 23;
const VERSION: usize = 24;
const GAS_SETTINGS: usize = 25;
const VK_TREE_ROOT: usize = 33;
const PROTOCOL_CONTRACTS_HASH: usize = 34;
const CONSTANTS: usize = 35;
const NOTE_HASHES: usize = 0;
const NULLIFIERS: usize = 64;
const L2_TO_L1: usize = 128;
const PRIVATE_LOGS: usize = L2_TO_L1 + 8 * 3;
const PRIVATE_LOG: usize = MAX_LOG_FIELDS + 1;
const CLASS_LOGS: usize = PRIVATE_LOGS + 64 * PRIVATE_LOG;
const PUBLIC_CALLS: usize = CLASS_LOGS + 3;
/// `PrivateToRollupAccumulatedData`, `PrivateToPublicAccumulatedData`.
const ROLLUP_DATA: usize = PUBLIC_CALLS;
const PUBLIC_DATA: usize = PUBLIC_CALLS + 32 * 4;

const fn tail_at(kind: TxKind) -> usize {
    match kind {
        TxKind::Private => CONSTANTS + ROLLUP_DATA,
        TxKind::Public => CONSTANTS + 2 * PUBLIC_DATA + 4,
    }
}

fn le(f: &Fr) -> Field {
    let mut b = f.to_be_bytes();
    b.reverse();
    b
}

fn fr(f: &Field) -> Fr {
    let mut b = *f;
    b.reverse();
    Fr::from_be_bytes_canonical(&b).expect("a decoded statement's fields are canonical")
}

fn small(f: &Fr, bits: u32, at: usize) -> Result<u128, MapError> {
    let b = le(f);
    let x = u128::from_le_bytes(b[..16].try_into().expect("16 bytes"));
    if b[16..].iter().any(|&v| v != 0) || (bits < 128 && x >> bits != 0) {
        return Err(MapError::Range(at));
    }
    Ok(x)
}

/// The dense prefix of `n` slots of `stride` fields at `at`: a slot is present iff `present` says
/// so; every slot after the first absent one must be all zero.
fn dense(
    k: &[Fr],
    at: usize,
    n: usize,
    stride: usize,
    present: impl Fn(&[Fr]) -> bool,
) -> Result<usize, MapError> {
    let mut count = n;
    for i in 0..n {
        let slot = &k[at + i * stride..at + (i + 1) * stride];
        if count == n {
            if !present(slot) {
                if slot.iter().any(|f| !f.is_zero()) {
                    return Err(MapError::Gap(at + i * stride));
                }
                count = i;
            }
        } else if slot.iter().any(|f| !f.is_zero()) {
            return Err(MapError::Gap(at + i * stride));
        }
    }
    Ok(count)
}

/// One half's accumulated data into the groups `(nh, null, log, l2l1, pub)`; the class log is
/// returned.
fn half_from_kernel(
    k: &[Fr],
    at: usize,
    public: bool,
    groups: &mut [Vec<Item>; N_GROUPS],
    g: [usize; 5],
) -> Result<Option<Item>, MapError> {
    let n = dense(k, at + NOTE_HASHES, 64, 1, |s| !s[0].is_zero())?;
    groups[g[0]] = (0..n).map(|i| Item::Value(le(&k[at + NOTE_HASHES + i]))).collect();
    let n = dense(k, at + NULLIFIERS, 64, 1, |s| !s[0].is_zero())?;
    groups[g[1]] = (0..n).map(|i| Item::Value(le(&k[at + NULLIFIERS + i]))).collect();
    // L2-to-L1: (recipient, content, contract address); present iff the recipient is nonzero.
    let n = dense(k, at + L2_TO_L1, 8, 3, |s| !s[0].is_zero())?;
    groups[g[3]] = (0..n)
        .map(|i| {
            let s = &k[at + L2_TO_L1 + 3 * i..];
            let recipient = le(&s[0]);
            if recipient[20..].iter().any(|&b| b != 0) {
                return Err(MapError::Range(at + L2_TO_L1 + 3 * i));
            }
            Ok(Item::L2L1 { recipient, content: le(&s[1]), sender: le(&s[2]) })
        })
        .collect::<Result<_, _>>()?;
    // Logs: 16 fields then the length; present iff the length is nonzero.
    let n = dense(k, at + PRIVATE_LOGS, 64, PRIVATE_LOG, |s| !s[MAX_LOG_FIELDS].is_zero())?;
    groups[g[2]] = (0..n)
        .map(|i| {
            let o = at + PRIVATE_LOGS + i * PRIVATE_LOG;
            let s = &k[o..o + PRIVATE_LOG];
            let len = small(&s[MAX_LOG_FIELDS], 8, o + MAX_LOG_FIELDS)? as usize;
            if len > MAX_LOG_FIELDS || s[0].is_zero() || s[len..MAX_LOG_FIELDS].iter().any(|f| !f.is_zero()) {
                return Err(MapError::Log(o));
            }
            Ok(Item::Log(s[..len].iter().map(le).collect()))
        })
        .collect::<Result<_, _>>()?;
    if public {
        // Calls: (msg_sender, contract, is_static, calldata_hash); present iff the contract is nonzero.
        let n = dense(k, at + PUBLIC_CALLS, 32, 4, |s| !s[1].is_zero())?;
        groups[g[4]] = (0..n)
            .map(|i| call_from_kernel(k, at + PUBLIC_CALLS + 4 * i))
            .collect::<Result<_, _>>()?;
    }
    let c = at + CLASS_LOGS;
    if dense(k, c, 1, 3, |s| !s[0].is_zero())? == 0 {
        return Ok(None);
    }
    Ok(Some(Item::ClassLog {
        value: le(&k[c]),
        length: small(&k[c + 1], 32, c + 1)? as u32,
        address: le(&k[c + 2]),
    }))
}

fn call_from_kernel(k: &[Fr], o: usize) -> Result<Item, MapError> {
    Ok(Item::Call {
        msg_sender: le(&k[o]),
        contract: le(&k[o + 1]),
        is_static: small(&k[o + 2], 1, o + 2)? == 1,
        calldata_hash: le(&k[o + 3]),
    })
}

/// The v3 statement of a transaction of `kind` whose hiding kernel's public inputs are `k`, with
/// `ext` as the head's header[23..25]. Refuses the kernels v3 cannot say ([`MapError`]).
pub fn from_kernel(kind: TxKind, k: &[Fr], ext: &HeaderExt) -> Result<Statement, MapError> {
    if k.len() != kind.kernel_length() {
        return Err(MapError::Length);
    }
    let mut header = [[0u8; 32]; HEADER_FIELDS];
    for (h, f) in header.iter_mut().zip(&k[..BLOCK_HEADER]) {
        *h = le(f);
    }
    header[BLOCK_HEADER] = ext[0];
    header[BLOCK_HEADER + 1] = ext[1];
    let g = GAS_SETTINGS;
    let t = tail_at(kind);
    let mut groups: [Vec<Item>; N_GROUPS] = Default::default();
    let public = kind == TxKind::Public;
    let class = half_from_kernel(k, CONSTANTS, public, &mut groups, [NH_NR, NULL_NR, LOG_NR, L2L1_NR, PUB_NR])?;
    if public {
        let rv = half_from_kernel(
            k,
            CONSTANTS + PUBLIC_DATA,
            true,
            &mut groups,
            [NH_RV, NULL_RV, LOG_RV, L2L1_RV, PUB_RV],
        )?;
        if class.is_some() || rv.is_some() {
            return Err(MapError::PublicClassLog);
        }
        let o = CONSTANTS + 2 * PUBLIC_DATA;
        if dense(k, o, 1, 4, |s| !s[1].is_zero())? == 1 {
            groups[TEARDOWN] = alloc::vec![call_from_kernel(k, o)?];
        }
        if groups[PUB_NR].is_empty() && groups[PUB_RV].is_empty() && groups[TEARDOWN].is_empty() {
            return Err(MapError::PublicWithoutCall);
        }
    } else if let Some(c) = class {
        groups[CLASS_LOG] = alloc::vec![c];
    }
    let head = Head {
        shape: u8::from(public),
        header,
        chain_id: le(&k[CHAIN_ID]),
        version: le(&k[VERSION]),
        gas_limits: [small(&k[g], 32, g)? as u32, small(&k[g + 1], 32, g + 1)? as u32],
        teardown_gas_limits: [small(&k[g + 2], 32, g + 2)? as u32, small(&k[g + 3], 32, g + 3)? as u32],
        max_fees_per_gas: [small(&k[g + 4], 128, g + 4)?, small(&k[g + 5], 128, g + 5)?],
        max_priority_fees_per_gas: [small(&k[g + 6], 128, g + 6)?, small(&k[g + 7], 128, g + 7)?],
        protocol_contracts_hash: le(&k[PROTOCOL_CONTRACTS_HASH]),
        gas_used: [small(&k[t], 32, t)? as u32, small(&k[t + 1], 32, t + 1)? as u32],
        fee_payer: le(&k[t + 2]),
        expiration_timestamp: small(&k[t + 3], 64, t + 3)? as u64,
    };
    Ok(Statement { head, groups })
}

fn half_to_kernel(k: &mut [Fr], at: usize, groups: &[Vec<Item>; N_GROUPS], g: [usize; 5]) {
    for (i, it) in groups[g[0]].iter().enumerate() {
        if let Item::Value(v) = it {
            k[at + NOTE_HASHES + i] = fr(v);
        }
    }
    for (i, it) in groups[g[1]].iter().enumerate() {
        if let Item::Value(v) = it {
            k[at + NULLIFIERS + i] = fr(v);
        }
    }
    for (i, it) in groups[g[2]].iter().enumerate() {
        if let Item::Log(f) = it {
            let o = at + PRIVATE_LOGS + i * PRIVATE_LOG;
            for (j, x) in f.iter().enumerate() {
                k[o + j] = fr(x);
            }
            k[o + MAX_LOG_FIELDS] = Fr::from_u64(f.len() as u64);
        }
    }
    for (i, it) in groups[g[3]].iter().enumerate() {
        if let Item::L2L1 { recipient, content, sender } = it {
            let o = at + L2_TO_L1 + 3 * i;
            k[o] = fr(recipient);
            k[o + 1] = fr(content);
            k[o + 2] = fr(sender);
        }
    }
    for (i, it) in groups[g[4]].iter().enumerate() {
        call_to_kernel(k, at + PUBLIC_CALLS + 4 * i, it);
    }
}

fn call_to_kernel(k: &mut [Fr], o: usize, it: &Item) {
    if let Item::Call { msg_sender, contract, is_static, calldata_hash } = it {
        k[o] = fr(msg_sender);
        k[o + 1] = fr(contract);
        k[o + 2] = Fr::from_u64(u64::from(*is_static));
        k[o + 3] = fr(calldata_hash);
    }
}

/// The hiding kernel's public inputs a decoded statement says, for a transaction of `kind`, with
/// the route's `vk_tree_root`, and the two header fields Turbo's kernel does not hold
/// ([`from_kernel`]'s inverse on the kernels it maps).
pub fn to_kernel(kind: TxKind, s: &Statement, vk_tree_root: Fr) -> Result<(Vec<Fr>, HeaderExt), MapError> {
    let public = kind == TxKind::Public;
    if s.head.shape != u8::from(public) {
        return Err(MapError::Kind);
    }
    if public && !s.groups[CLASS_LOG].is_empty() {
        return Err(MapError::PublicClassLog);
    }
    let h = &s.head;
    let mut k = alloc::vec![Fr::ZERO; kind.kernel_length()];
    for (i, f) in h.header[..BLOCK_HEADER].iter().enumerate() {
        k[i] = fr(f);
    }
    k[CHAIN_ID] = fr(&h.chain_id);
    k[VERSION] = fr(&h.version);
    let g = GAS_SETTINGS;
    k[g] = Fr::from_u64(h.gas_limits[0].into());
    k[g + 1] = Fr::from_u64(h.gas_limits[1].into());
    k[g + 2] = Fr::from_u64(h.teardown_gas_limits[0].into());
    k[g + 3] = Fr::from_u64(h.teardown_gas_limits[1].into());
    k[g + 4] = Fr::from_u128(h.max_fees_per_gas[0]);
    k[g + 5] = Fr::from_u128(h.max_fees_per_gas[1]);
    k[g + 6] = Fr::from_u128(h.max_priority_fees_per_gas[0]);
    k[g + 7] = Fr::from_u128(h.max_priority_fees_per_gas[1]);
    k[VK_TREE_ROOT] = vk_tree_root;
    k[PROTOCOL_CONTRACTS_HASH] = fr(&h.protocol_contracts_hash);
    half_to_kernel(&mut k, CONSTANTS, &s.groups, [NH_NR, NULL_NR, LOG_NR, L2L1_NR, PUB_NR]);
    if public {
        half_to_kernel(&mut k, CONSTANTS + PUBLIC_DATA, &s.groups, [NH_RV, NULL_RV, LOG_RV, L2L1_RV, PUB_RV]);
        if let Some(t) = s.groups[TEARDOWN].first() {
            call_to_kernel(&mut k, CONSTANTS + 2 * PUBLIC_DATA, t);
        }
    } else if let Some(Item::ClassLog { value, length, address }) = s.groups[CLASS_LOG].first() {
        let c = CONSTANTS + CLASS_LOGS;
        k[c] = fr(value);
        k[c + 1] = Fr::from_u64((*length).into());
        k[c + 2] = fr(address);
    }
    let t = tail_at(kind);
    k[t] = Fr::from_u64(h.gas_used[0].into());
    k[t + 1] = Fr::from_u64(h.gas_used[1].into());
    k[t + 2] = fr(&h.fee_payer);
    k[t + 3] = Fr::from_u64(h.expiration_timestamp);
    Ok((k, [h.header[BLOCK_HEADER], h.header[BLOCK_HEADER + 1]]))
}

/// The kernel a wire statement says (decode, then [`to_kernel`]) and its digest `D`: what the
/// route's v3 mode runs per transaction.
pub fn reduce_v3(kind: TxKind, statement: &[u8], vk_tree_root: Fr) -> Result<(Vec<Fr>, [u8; 32]), MapError> {
    let mut c = Collect { head: None, groups: Default::default() };
    let mut chains = Chains::new();
    let mut both = Both(&mut c, &mut chains);
    walk(statement, &mut both).map_err(MapError::Statement)?;
    let s = Statement { head: c.head.expect("walked"), groups: c.groups };
    let (k, _) = to_kernel(kind, &s, vk_tree_root)?;
    Ok((k, digest_of(&chains)))
}

struct Both<'a>(&'a mut Collect, &'a mut Chains);

impl Visit for Both<'_> {
    fn head(&mut self, head: &[u8; HEAD_BYTES], parsed: Head) {
        self.1.head(head, parsed.clone());
        self.0.head(head, parsed);
    }

    fn item(&mut self, g: usize, item: ItemRef<'_>) {
        let copy = match &item {
            ItemRef::Value(v) => ItemRef::Value(v),
            ItemRef::Log(l, b) => ItemRef::Log(*l, b),
            ItemRef::L2L1(a, b, c) => ItemRef::L2L1(a, b, c),
            ItemRef::Call(a, b, s, c) => ItemRef::Call(a, b, *s, c),
            ItemRef::ClassLog(a, l, c) => ItemRef::ClassLog(a, *l, c),
        };
        self.1.item(g, copy);
        self.0.item(g, item);
    }
}
