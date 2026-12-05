//! TxStatement v1a (leanvm-bake `aztec_tx/gen.py` `GEN_STMT=1`, node side `crates/node_verifier`):
//! the statement that the REAL client programs prove today. These are gen.py's pq1-fr transfers
//! (`GEN_HOST=1 GEN_STMT=1 GEN_FR=1`), the programs `PXE.proveTx` proves and a strict node accepts
//! (leanVM-bake PR 56 / 60). This module also has its map to Turbo's hiding-kernel layout.
//!
//! ```text
//! statement = head (26 cells) || effects
//! E = BLAKE3_keyed(K_EFF, effects),  D = BLAKE3_keyed(K_TX, head || E)
//! K_TX  = derive_key("aztec-pq 2026-12 tx statement v1", "")
//! K_EFF = derive_key("aztec-pq 2026-12 tx effects v1", "")
//! ```
//!
//! Cells are 16 bytes little-endian; a Field is two cells and must be canonical (`< r`).
//! - **Head (shape 0):** magic (`AZPQ`, version 1 u16, shape 0, then zero bytes), anchor hash,
//!   chain id, version, gas limits {da, l2} (a cell each), teardown gas limits {da, l2}, max fees
//!   per gas {da, l2}, max priority fees per gas {da, l2}, kernel id, protocol contracts hash, gas
//!   used {da, l2}, fee payer, expiration timestamp (one cell), and the class-registry public data
//!   root.
//! - **Effects:** `n` note hashes; `n` nullifiers, the protocol nullifier first; `n` L2-to-L1
//!   messages (always 0 here); `n` logs, each with `len` and then `len` fields; and `n` contract
//!   class logs (always 0 here).
//!
//! **The map to Turbo's kernel** ([`to_kernel`]) is partial, as v3's is.
//! - v1a carries the anchor block header's *hash* only. gen.py's ECDSA configs (with the real
//!   expiration, leanvm-bake 131e5f5f2) hash 5 fields, `ANCHOR = T253(BLAKE3_keyed(K_ANCHOR,
//!   archive || note hash root || nullifier root || public data root || timestamp))` with
//!   `K_ANCHOR = BLAKE3("aztec-pq/fr1/ANCHOR")`, each a 32-byte little-endian field. So the route
//!   takes Turbo's 23-field anchor header as a second frame. It checks that the header's
//!   last-archive root, note hash root, nullifier root, public data root and timestamp (fields 0, 4,
//!   6, 8 and 16) open the statement's anchor hash, and that the head's class-registry public data
//!   root equals field 8. (The earlier 4-field anchor, expiration 0, is no longer admitted.)
//!   **The other 18 header fields are not bound by the client proof.** In Turbo they are bound by
//!   the tx base's archive membership of the header's hash, as in every route.
//! - The expiration: the client proves `expiration <= anchor timestamp + MAX_TX_LIFETIME` (the
//!   kernel tail's cap); the route checks it again against the opened timestamp and refuses
//!   expiration 0. The epoch's tx base checks `expiration >= the block's timestamp`
//!   (`aztec_epoch::state::check_validity`, every block but block 1).
//! - The kernel id is the kernel's `vk_tree_root`: it must equal the route's.
//! - A tx with L2-to-L1 messages, contract class logs, a log over 16 fields, more than 64 note
//!   hashes, nullifiers or logs, a zero item, or an expiration over u64 is refused.
//!   The real programs emit none of these.
//! - With `pq1fr`, a note hash or nullifier that is not a T253 output (`>= 2^253`) is refused
//!   (`V1aError::NotT253`): pq1-fr's siloed, unique and protocol hashes all are (pq1-fr SPEC §1).
//!   This catches a Poseidon2-computed value only when it is at least 2^253 (about 38% of them);
//!   the others are refused because the client proof binds the statement (`D`).
//!
//! This module uses `core` and `alloc` only. Its hashes run on leanvm-bake's BLAKE3 compression,
//! which is ZisK's BLAKE3f precompile in a guest.

use alloc::vec::Vec;

use aztec_crypto::Fr;
use aztec_epoch::kernel::TxKind;

use crate::b3::{KeyedHasher, keyed_hash_short};
use crate::stmt_v3::is_canonical;

/// `derive_key("aztec-pq 2026-12 tx statement v1", "")`.
pub const K_TX: [u8; 32] = [
    0xc6, 0x66, 0x55, 0x4b, 0xec, 0x2b, 0xcf, 0x57, 0x8b, 0x71, 0x56, 0xc3, 0x67, 0x75, 0x71, 0x3b,
    0xff, 0xe5, 0x61, 0xfc, 0x76, 0x0a, 0x92, 0x18, 0x1e, 0xa6, 0xce, 0x09, 0x81, 0x41, 0x57, 0x6f,
];
/// `derive_key("aztec-pq 2026-12 tx effects v1", "")`.
pub const K_EFF: [u8; 32] = [
    0xfe, 0xda, 0x2d, 0x3e, 0x16, 0x5a, 0xa2, 0x92, 0xeb, 0xea, 0x5e, 0xce, 0x34, 0x62, 0x9c, 0xd5,
    0x5d, 0x5a, 0xea, 0xf7, 0x4f, 0x42, 0x12, 0x8e, 0x84, 0xd1, 0x2b, 0x42, 0x55, 0xf2, 0x81, 0xf9,
];
/// `BLAKE3("aztec-pq/fr1/ANCHOR")`: gen.py's pq1-fr key of its 5-field anchor hash.
pub const K_ANCHOR: [u8; 32] = [
    0xdf, 0xd4, 0xd8, 0x7f, 0xb8, 0x3a, 0x9c, 0xb4, 0xa0, 0x29, 0xcc, 0x3b, 0xb8, 0xa4, 0xf6, 0xda,
    0x9e, 0x5c, 0x90, 0xf4, 0x24, 0x6f, 0x65, 0xa2, 0x42, 0x3c, 0x7c, 0xbd, 0xe2, 0x43, 0x37, 0xb5,
];

pub const CELL: usize = 16;
pub const HEAD_CELLS: usize = 26;
pub const HEAD_BYTES: usize = CELL * HEAD_CELLS;
/// The largest statement the route reads (the node's bound, `node_verifier::MAX_STATEMENT_BYTES`).
pub const MAX_STATEMENT_BYTES: usize = 128 << 10;
/// Turbo's per-tx caps.
pub const MAX_NOTE_HASHES: usize = 64;
pub const MAX_NULLIFIERS: usize = 64;
pub const MAX_LOGS: usize = 64;
pub const MAX_LOG_FIELDS: usize = 16;
/// A tx's lifetime past its anchor block (`MAX_TX_LIFETIME`, noir-protocol-circuits
/// `constants.nr`, 1 day): the kernel tail caps the expiration at the anchor's timestamp plus it.
pub const MAX_TX_LIFETIME: u64 = 86400;
/// The anchor header fields the anchor hash opens: last archive, note hash, nullifier and public
/// data roots, and the block's timestamp (`aztec_epoch::header`'s field order).
pub const ANCHOR_FIELDS: [usize; 5] = [0, 4, 6, 8, HEADER_TIMESTAMP];
/// The timestamp's field in Turbo's block header.
pub const HEADER_TIMESTAMP: usize = 16;

pub type Field = [u8; 32];

/// Why a statement is refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum V1aError {
    Truncated,
    TooLarge,
    Trailing,
    Magic,
    NonCanonical,
    /// An integer cell out of its range (gas u32, fees u128, expiration u64), or a count's.
    Range,
    /// More items than Turbo's kernel holds.
    Count,
    /// A zero note hash, nullifier or log tag (Turbo's lists stop at the first zero).
    Zero,
    /// No protocol nullifier.
    NoNullifier,
    /// L2-to-L1 messages or contract class logs (not emitted by the real programs; no layout).
    Unsupported,
    /// A log of 0 or more than 16 fields.
    LogLength,
    /// The anchor header does not open the statement's anchor hash, or its public data root is
    /// not the head's.
    Anchor,
    /// The kernel id is not the route's `vk_tree_root`.
    KernelId,
    /// The expiration is 0, or later than the anchor's timestamp plus `MAX_TX_LIFETIME`, or the
    /// anchor's timestamp is not a u64.
    Expiration,
    /// The transaction is not private-only (v1a shape 0 is).
    Kind,
    /// With `pq1fr`: a note hash or nullifier of 2^253 or more, which no pq1-fr hash outputs.
    NotT253,
}

/// A decoded v1a statement.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Statement {
    pub anchor_hash: Field,
    pub chain_id: Field,
    pub version: Field,
    pub gas_limits: [u32; 2],
    pub teardown_gas_limits: [u32; 2],
    pub max_fees_per_gas: [u128; 2],
    pub max_priority_fees_per_gas: [u128; 2],
    pub kernel_id: Field,
    pub protocol_contracts_hash: Field,
    pub gas_used: [u32; 2],
    pub fee_payer: Field,
    pub expiration_timestamp: u64,
    pub class_registry_public_data_root: Field,
    pub note_hashes: Vec<Field>,
    pub nullifiers: Vec<Field>,
    pub logs: Vec<Vec<Field>>,
}

/// The magic cell: `AZPQ`, version 1, shape 0.
pub const MAGIC: u128 =
    u128::from_le_bytes(*b"AZPQ\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00");

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn cell(&mut self) -> Result<u128, V1aError> {
        let s = self.b.get(self.at..self.at + CELL).ok_or(V1aError::Truncated)?;
        self.at += CELL;
        Ok(u128::from_le_bytes(s.try_into().expect("16 bytes")))
    }

    fn small(&mut self, bits: u32) -> Result<u128, V1aError> {
        let x = self.cell()?;
        if bits < 128 && x >> bits != 0 {
            return Err(V1aError::Range);
        }
        Ok(x)
    }

    fn field(&mut self) -> Result<Field, V1aError> {
        let s = self.b.get(self.at..self.at + 32).ok_or(V1aError::Truncated)?;
        self.at += 32;
        let f: Field = s.try_into().expect("32 bytes");
        if is_canonical(&f) { Ok(f) } else { Err(V1aError::NonCanonical) }
    }

    fn count(&mut self, max: usize) -> Result<usize, V1aError> {
        let n = self.small(32)? as usize;
        if n > max {
            return Err(V1aError::Count);
        }
        Ok(n)
    }

    fn nonzero_fields(&mut self, n: usize) -> Result<Vec<Field>, V1aError> {
        (0..n)
            .map(|_| {
                let f = self.field()?;
                if f == [0; 32] { Err(V1aError::Zero) } else { Ok(f) }
            })
            .collect()
    }
}

/// Decode a v1a statement, checking every rule above.
pub fn decode_v1a(statement: &[u8]) -> Result<Statement, V1aError> {
    if statement.len() > MAX_STATEMENT_BYTES {
        return Err(V1aError::TooLarge);
    }
    let mut r = Reader { b: statement, at: 0 };
    if r.cell()? != MAGIC {
        return Err(V1aError::Magic);
    }
    let anchor_hash = r.field()?;
    let chain_id = r.field()?;
    let version = r.field()?;
    let gas_limits = [r.small(32)? as u32, r.small(32)? as u32];
    let teardown_gas_limits = [r.small(32)? as u32, r.small(32)? as u32];
    let max_fees_per_gas = [r.small(128)?, r.small(128)?];
    let max_priority_fees_per_gas = [r.small(128)?, r.small(128)?];
    let kernel_id = r.field()?;
    let protocol_contracts_hash = r.field()?;
    let gas_used = [r.small(32)? as u32, r.small(32)? as u32];
    let fee_payer = r.field()?;
    let expiration_timestamp = r.small(64)? as u64;
    let class_registry_public_data_root = r.field()?;
    debug_assert_eq!(r.at, HEAD_BYTES);
    let n = r.count(MAX_NOTE_HASHES)?;
    let note_hashes = r.nonzero_fields(n)?;
    let n = r.count(MAX_NULLIFIERS)?;
    if n == 0 {
        return Err(V1aError::NoNullifier);
    }
    let nullifiers = r.nonzero_fields(n)?;
    if r.small(32)? != 0 {
        return Err(V1aError::Unsupported);
    }
    let n = r.count(MAX_LOGS)?;
    let mut logs = Vec::with_capacity(n);
    for _ in 0..n {
        let len = r.small(32)? as usize;
        if len == 0 || len > MAX_LOG_FIELDS {
            return Err(V1aError::LogLength);
        }
        let f = r.nonzero_fields(1)?;
        let mut fields = f;
        for _ in 1..len {
            fields.push(r.field()?);
        }
        logs.push(fields);
    }
    if r.small(32)? != 0 {
        return Err(V1aError::Unsupported);
    }
    if r.at != statement.len() {
        return Err(V1aError::Trailing);
    }
    if cfg!(feature = "pq1fr") && !note_hashes.iter().chain(&nullifiers).all(is_t253) {
        return Err(V1aError::NotT253);
    }
    Ok(Statement {
        anchor_hash,
        chain_id,
        version,
        gas_limits,
        teardown_gas_limits,
        max_fees_per_gas,
        max_priority_fees_per_gas,
        kernel_id,
        protocol_contracts_hash,
        gas_used,
        fee_payer,
        expiration_timestamp,
        class_registry_public_data_root,
        note_hashes,
        nullifiers,
        logs,
    })
}

/// Whether a 32-byte little-endian field is below 2^253 (a T253 output).
pub fn is_t253(f: &Field) -> bool {
    f[31] >> 5 == 0
}

/// `D` of a statement's bytes (no decode rule checked: [`reduce_v1a`] decodes first).
pub fn digest_v1a(statement: &[u8]) -> Result<[u8; 32], V1aError> {
    if statement.len() <= HEAD_BYTES || !statement.len().is_multiple_of(CELL) {
        return Err(V1aError::Truncated);
    }
    let (head, effects) = statement.split_at(HEAD_BYTES);
    let mut e = KeyedHasher::new(&K_EFF);
    for c in effects.as_chunks::<16>().0 {
        e.update16(c);
    }
    let e = e.finalize();
    let mut d = KeyedHasher::new(&K_TX);
    for c in head.as_chunks::<16>().0 {
        d.update16(c);
    }
    d.update32(&e);
    Ok(d.finalize())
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

/// gen.py's anchor hash of a Turbo header: its last-archive, note hash, nullifier and public data
/// roots and its timestamp (fields 0, 4, 6, 8, 16), keyed BLAKE3 at their exact length, truncated
/// to 253 bits.
pub fn anchor_hash(header: &[Fr]) -> Field {
    let mut msg = [0u8; 32 * ANCHOR_FIELDS.len()];
    for (i, at) in ANCHOR_FIELDS.into_iter().enumerate() {
        msg[32 * i..32 * i + 32].copy_from_slice(&le(&header[at]));
    }
    let mut h = keyed_hash_short(&K_ANCHOR, &msg);
    h[31] &= 0x1f;
    h
}

// Turbo's private kernel layout (aztec_epoch::kernel).
const BLOCK_HEADER: usize = 23;
const CHAIN_ID: usize = 23;
const VERSION: usize = 24;
const GAS_SETTINGS: usize = 25;
const VK_TREE_ROOT: usize = 33;
const PROTOCOL_CONTRACTS_HASH: usize = 34;
const CONSTANTS: usize = 35;
const NULLIFIERS: usize = 64;
const PRIVATE_LOGS: usize = 128 + 8 * 3;
const PRIVATE_LOG: usize = MAX_LOG_FIELDS + 1;
const CLASS_LOGS: usize = PRIVATE_LOGS + 64 * PRIVATE_LOG;
const TAIL: usize = CONSTANTS + CLASS_LOGS + 3;

/// The private kernel's public inputs a statement says, with the anchor header `header` (which
/// must open the statement's anchor hash) and the route's `vk_tree_root` (which must be the
/// statement's kernel id).
pub fn to_kernel(s: &Statement, header: &[Fr], vk_tree_root: Fr) -> Result<Vec<Fr>, V1aError> {
    if header.len() != BLOCK_HEADER {
        return Err(V1aError::Anchor);
    }
    if anchor_hash(header) != s.anchor_hash || le(&header[8]) != s.class_registry_public_data_root {
        return Err(V1aError::Anchor);
    }
    if le(&vk_tree_root) != s.kernel_id {
        return Err(V1aError::KernelId);
    }
    let anchor_ts = header[HEADER_TIMESTAMP].to_u64().ok_or(V1aError::Expiration)?;
    if s.expiration_timestamp == 0
        || u128::from(s.expiration_timestamp) > u128::from(anchor_ts) + u128::from(MAX_TX_LIFETIME)
    {
        return Err(V1aError::Expiration);
    }
    let mut k = alloc::vec![Fr::ZERO; TxKind::Private.kernel_length()];
    k[..BLOCK_HEADER].copy_from_slice(header);
    k[CHAIN_ID] = fr(&s.chain_id);
    k[VERSION] = fr(&s.version);
    let g = GAS_SETTINGS;
    k[g] = Fr::from_u64(s.gas_limits[0].into());
    k[g + 1] = Fr::from_u64(s.gas_limits[1].into());
    k[g + 2] = Fr::from_u64(s.teardown_gas_limits[0].into());
    k[g + 3] = Fr::from_u64(s.teardown_gas_limits[1].into());
    k[g + 4] = Fr::from_u128(s.max_fees_per_gas[0]);
    k[g + 5] = Fr::from_u128(s.max_fees_per_gas[1]);
    k[g + 6] = Fr::from_u128(s.max_priority_fees_per_gas[0]);
    k[g + 7] = Fr::from_u128(s.max_priority_fees_per_gas[1]);
    k[VK_TREE_ROOT] = vk_tree_root;
    k[PROTOCOL_CONTRACTS_HASH] = fr(&s.protocol_contracts_hash);
    for (i, v) in s.note_hashes.iter().enumerate() {
        k[CONSTANTS + i] = fr(v);
    }
    for (i, v) in s.nullifiers.iter().enumerate() {
        k[CONSTANTS + NULLIFIERS + i] = fr(v);
    }
    for (i, l) in s.logs.iter().enumerate() {
        let o = CONSTANTS + PRIVATE_LOGS + i * PRIVATE_LOG;
        for (j, x) in l.iter().enumerate() {
            k[o + j] = fr(x);
        }
        k[o + MAX_LOG_FIELDS] = Fr::from_u64(l.len() as u64);
    }
    k[TAIL] = Fr::from_u64(s.gas_used[0].into());
    k[TAIL + 1] = Fr::from_u64(s.gas_used[1].into());
    k[TAIL + 2] = fr(&s.fee_payer);
    k[TAIL + 3] = Fr::from_u64(s.expiration_timestamp);
    Ok(k)
}

/// What the route runs per transaction: decode (every rule), the kernel the statement says, and
/// `D`.
pub fn reduce_v1a(
    kind: TxKind,
    statement: &[u8],
    header: &[Fr],
    vk_tree_root: Fr,
) -> Result<(Vec<Fr>, [u8; 32]), V1aError> {
    if kind != TxKind::Private {
        return Err(V1aError::Kind);
    }
    let s = decode_v1a(statement)?;
    let k = to_kernel(&s, header, vk_tree_root)?;
    Ok((k, digest_v1a(statement)?))
}
