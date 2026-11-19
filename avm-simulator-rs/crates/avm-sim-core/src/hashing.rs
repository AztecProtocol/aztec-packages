//! Hashes that derive tree leaves and contract class ids from the values the AVM sees.

use avm_sim_crypto::{Fr, poseidon2, sha256};

use crate::constants::{
    DOM_SEP__NOTE_HASH_NONCE, DOM_SEP__PUBLIC_BYTECODE, DOM_SEP__PUBLIC_LEAF_SLOT,
    DOM_SEP__PUBLIC_STORAGE_MAP_SLOT, DOM_SEP__SILOED_NOTE_HASH, DOM_SEP__SILOED_NULLIFIER,
    DOM_SEP__UNIQUE_NOTE_HASH, FEE_JUICE_BALANCES_SLOT,
};
use crate::types::AztecAddress;

/// The bytes of bytecode in each field of its commitment's preimage.
const BYTECODE_BYTES_PER_FIELD: usize = 31;

/// The public bytecode commitment of `bytecode`, from which its contract class id derives: the
/// Poseidon2 hash of the domain separator plus the bytecode's length in bytes shifted left by 32,
/// then of the bytecode as big-endian fields of 31 bytes, the last one padded with zeros.
pub fn compute_public_bytecode_commitment(bytecode: &[u8]) -> Fr {
    let (chunks, last) = bytecode.as_chunks::<BYTECODE_BYTES_PER_FIELD>();
    let fields = chunks.len() + usize::from(!last.is_empty());
    let mut sponge = poseidon2::Sponge::new(1 + fields);
    sponge.absorb(DOM_SEP__PUBLIC_BYTECODE + Fr::from_u128((bytecode.len() as u128) << 32));
    for chunk in chunks {
        sponge.absorb(Fr::from_be_bytes_31(chunk));
    }
    if !last.is_empty() {
        let mut padded = [0u8; BYTECODE_BYTES_PER_FIELD];
        for (to, from) in padded.iter_mut().zip(last) {
            *to = *from;
        }
        sponge.absorb(Fr::from_be_bytes_31(&padded));
    }
    sponge.squeeze()
}

/// The SHA-256 of `bytecode`: a bytecode commitment that zkVMs compute with their SHA-256
/// precompiles, far more cheaply than [`compute_public_bytecode_commitment`]. Contract class ids
/// do not derive from it, so it matches no commitment of the protocol.
pub fn compute_public_bytecode_sha256(bytecode: &[u8]) -> [u8; 32] {
    sha256(bytecode)
}

/// The public data tree key of a contract's storage slot.
pub fn compute_leaf_slot(contract_address: &AztecAddress, slot: &Fr) -> Fr {
    poseidon2::hash(&[DOM_SEP__PUBLIC_LEAF_SLOT, *contract_address, *slot])
}

pub fn silo_nullifier(contract_address: &AztecAddress, nullifier: &Fr) -> Fr {
    poseidon2::hash(&[DOM_SEP__SILOED_NULLIFIER, *contract_address, *nullifier])
}

pub fn silo_note_hash(contract_address: &AztecAddress, note_hash: &Fr) -> Fr {
    poseidon2::hash(&[DOM_SEP__SILOED_NOTE_HASH, *contract_address, *note_hash])
}

/// Makes a siloed note hash unique with a nonce derived from the transaction's first nullifier and
/// the note hash's position in the transaction.
pub fn make_unique_note_hash(
    siloed_note_hash: &Fr,
    first_nullifier: &Fr,
    note_hash_counter: u64,
) -> Fr {
    let nonce = poseidon2::hash(&[
        DOM_SEP__NOTE_HASH_NONCE,
        *first_nullifier,
        Fr::from_u64(note_hash_counter),
    ]);
    poseidon2::hash(&[DOM_SEP__UNIQUE_NOTE_HASH, nonce, *siloed_note_hash])
}

/// The fee juice storage slot holding `fee_payer`'s balance.
pub fn fee_juice_balance_slot(fee_payer: &AztecAddress) -> Fr {
    poseidon2::hash(&[DOM_SEP__PUBLIC_STORAGE_MAP_SLOT, FEE_JUICE_BALANCES_SLOT, *fee_payer])
}
