//! Aztec hash functions.

use crate::protocol::{
    address::{AztecAddress, EthAddress},
    constants::{
        DOM_SEP__FUNCTION_ARGS, DOM_SEP__MESSAGE_NULLIFIER, DOM_SEP__PRIVATE_CONTENT_HASH, DOM_SEP__PUBLIC_CALLDATA,
    },
    hash::{poseidon2_hash_with_separator, sha256_to_field},
    traits::ToField,
};

pub use crate::protocol::hash::compute_siloed_nullifier;

pub fn compute_private_content_hash(private_content: Field) -> Field {
    poseidon2_hash_with_separator([private_content], DOM_SEP__PRIVATE_CONTENT_HASH)
}

pub fn compute_l1_to_l2_message_hash(
    sender: EthAddress,
    chain_id: Field,
    recipient: AztecAddress,
    version: Field,
    public_content_hash: Field,
    private_content_hash: Field,
    leaf_index: Field,
) -> Field {
    let mut hash_bytes = [0 as u8; 224];
    let sender_bytes: [u8; 32] = sender.to_field().to_be_bytes();
    let chain_id_bytes: [u8; 32] = chain_id.to_be_bytes();
    let recipient_bytes: [u8; 32] = recipient.to_field().to_be_bytes();
    let version_bytes: [u8; 32] = version.to_be_bytes();
    let public_content_hash_bytes: [u8; 32] = public_content_hash.to_be_bytes();
    let private_content_hash_bytes: [u8; 32] = private_content_hash.to_be_bytes();
    let leaf_index_bytes: [u8; 32] = leaf_index.to_be_bytes();

    for i in 0..32 {
        hash_bytes[i] = sender_bytes[i];
        hash_bytes[i + 32] = chain_id_bytes[i];
        hash_bytes[i + 64] = recipient_bytes[i];
        hash_bytes[i + 96] = version_bytes[i];
        hash_bytes[i + 128] = public_content_hash_bytes[i];
        hash_bytes[i + 160] = private_content_hash_bytes[i];
        hash_bytes[i + 192] = leaf_index_bytes[i];
    }

    sha256_to_field(hash_bytes)
}

// The nullifier of a l1 to l2 message is the hash of the message salted with the private content
pub fn compute_l1_to_l2_message_nullifier(message_hash: Field, private_content: Field) -> Field {
    poseidon2_hash_with_separator([message_hash, private_content], DOM_SEP__MESSAGE_NULLIFIER)
}

// Computes the hash of input arguments or return values for private functions, or for authwit creation.
pub fn hash_args<let N: u32>(args: [Field; N]) -> Field {
    if args.len() == 0 {
        0
    } else {
        poseidon2_hash_with_separator(args, DOM_SEP__FUNCTION_ARGS)
    }
}

// Computes the hash of calldata for public functions.
pub fn hash_calldata_array<let N: u32>(calldata: [Field; N]) -> Field {
    poseidon2_hash_with_separator(calldata, DOM_SEP__PUBLIC_CALLDATA)
}
