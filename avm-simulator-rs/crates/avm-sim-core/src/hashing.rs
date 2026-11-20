//! Hashes that derive tree leaves and contract class ids from the values the AVM sees.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use avm_sim_crypto::{Fr, FrKey, poseidon2, sha256};

use crate::constants::{
    CONTRACT_CLASS_LOG_HEADER_LENGTH, DOM_SEP__CONTRACT_CLASS_ID, DOM_SEP__NOTE_HASH_NONCE,
    DOM_SEP__PUBLIC_BYTECODE, DOM_SEP__PUBLIC_LEAF_SLOT, DOM_SEP__PUBLIC_STORAGE_MAP_SLOT,
    DOM_SEP__SILOED_NOTE_HASH, DOM_SEP__SILOED_NULLIFIER, DOM_SEP__UNIQUE_NOTE_HASH,
    FEE_JUICE_ADDRESS, FEE_JUICE_BALANCES_SLOT,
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

/// The SHA-256 of `bytes` with its last byte dropped, as a field: L1's `sha256ToField`.
pub fn sha256_to_field(bytes: &[u8]) -> Fr {
    let hash = sha256(bytes);
    let mut truncated = [0u8; 31];
    truncated.copy_from_slice(&hash[..31]);
    Fr::from_be_bytes_31(&truncated)
}

/// The digest of a contract class log's payload: [`sha256_to_field`] of its fields as 32
/// big-endian bytes each. The emitting circuit commits to the payload only through it.
pub fn contract_class_log_payload_digest(payload: &[Fr]) -> Fr {
    let mut bytes = Vec::with_capacity(payload.len() * 32);
    for field in payload {
        bytes.extend_from_slice(&field.to_be_bytes());
    }
    sha256_to_field(&bytes)
}

/// The hash of a contract class log that its emitter's circuit computes: Poseidon2 of the log's
/// header and its payload's digest ([`contract_class_log_payload_digest`]).
pub fn contract_class_log_hash(
    header: &[Fr; CONTRACT_CLASS_LOG_HEADER_LENGTH],
    payload_digest: &Fr,
) -> Fr {
    let mut inputs = [Fr::ZERO; CONTRACT_CLASS_LOG_HEADER_LENGTH + 1];
    inputs[..CONTRACT_CLASS_LOG_HEADER_LENGTH].copy_from_slice(header);
    inputs[CONTRACT_CLASS_LOG_HEADER_LENGTH] = *payload_digest;
    poseidon2::hash(&inputs)
}

/// The id of the contract class with these preimage values. A class's public bytecode commitment
/// is the digest of the payload that published its bytecode.
pub fn compute_contract_class_id(
    artifact_hash: &Fr,
    private_functions_root: &Fr,
    public_bytecode_commitment: &Fr,
) -> Fr {
    poseidon2::hash(&[
        DOM_SEP__CONTRACT_CLASS_ID,
        *artifact_hash,
        *private_functions_root,
        *public_bytecode_commitment,
    ])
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

/// Hashes that the transactions of a batch compute again and again, each computed once: the leaf
/// slots of the storage slots they read and write, their fee payers' balance leaf slots, and the
/// AVM's Poseidon2 permutations, with which contracts derive the slots of their maps. A lookup
/// costs far less than a Poseidon2 permutation.
#[derive(Default)]
pub struct HashMemo {
    leaf_slots: BTreeMap<(FrKey, FrKey), Fr>,
    fee_payer_leaf_slots: BTreeMap<FrKey, Fr>,
    permutations: BTreeMap<[FrKey; 4], [Fr; 4]>,
}

impl HashMemo {
    /// [`compute_leaf_slot`].
    pub fn leaf_slot(&mut self, contract_address: &AztecAddress, slot: &Fr) -> Fr {
        *self
            .leaf_slots
            .entry((contract_address.key(), slot.key()))
            .or_insert_with(|| compute_leaf_slot(contract_address, slot))
    }

    /// The leaf slot of `fee_payer`'s fee juice balance.
    pub fn fee_payer_leaf_slot(&mut self, fee_payer: &AztecAddress) -> Fr {
        *self.fee_payer_leaf_slots.entry(fee_payer.key()).or_insert_with(|| {
            compute_leaf_slot(&FEE_JUICE_ADDRESS, &fee_juice_balance_slot(fee_payer))
        })
    }

    /// The Poseidon2 permutation of `input`.
    pub fn permutation(&mut self, input: [Fr; 4]) -> [Fr; 4] {
        *self
            .permutations
            .entry(input.map(|x| x.key()))
            .or_insert_with(|| poseidon2::permutation(input))
    }
}
