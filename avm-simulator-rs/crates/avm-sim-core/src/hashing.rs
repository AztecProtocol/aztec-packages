//! Hashes that derive tree leaves from the values the AVM sees.

use avm_sim_crypto::{Fr, poseidon2};

use crate::constants::{
    DOM_SEP__NOTE_HASH_NONCE, DOM_SEP__PUBLIC_LEAF_SLOT, DOM_SEP__PUBLIC_STORAGE_MAP_SLOT,
    DOM_SEP__SILOED_NOTE_HASH, DOM_SEP__SILOED_NULLIFIER, DOM_SEP__UNIQUE_NOTE_HASH,
    FEE_JUICE_BALANCES_SLOT,
};
use crate::types::AztecAddress;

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
