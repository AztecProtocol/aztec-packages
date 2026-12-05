//! Hashes that derive tree leaves and contract class ids from the values the AVM sees.
//!
//! With the `pq1fr` feature, every hash here that the client proof also computes is pq1-fr's
//! ([`crate::pq1fr`]); the SHA-256 hashes stay as they are.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use aztec_crypto::advice::Advisor;
#[cfg(not(feature = "pq1fr"))]
use aztec_crypto::msm::{MsmPoint, msm_unmerged};
#[cfg(not(feature = "pq1fr"))]
use aztec_crypto::{Fq, Point};
use aztec_crypto::{Fr, FrKey, poseidon2, sha256};

use crate::constants::{
    CONTRACT_CLASS_LOG_HEADER_LENGTH, CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS,
    FEE_JUICE_ADDRESS, FEE_JUICE_BALANCES_SLOT, UPDATED_CLASS_IDS_SLOT,
    UPDATES_DELAYED_PUBLIC_MUTABLE_VALUES_LEN,
};
#[cfg(not(feature = "pq1fr"))]
use crate::constants::{
    DOM_SEP__CONTRACT_ADDRESS_V3, DOM_SEP__CONTRACT_CLASS_ID, DOM_SEP__NOTE_HASH_NONCE,
    DOM_SEP__PARTIAL_ADDRESS, DOM_SEP__PUBLIC_KEYS_HASH, DOM_SEP__PUBLIC_LEAF_SLOT,
    DOM_SEP__PUBLIC_STORAGE_MAP_SLOT, DOM_SEP__SALTED_INITIALIZATION_HASH,
    DOM_SEP__SILOED_NOTE_HASH, DOM_SEP__SILOED_NULLIFIER, DOM_SEP__SINGLE_PUBLIC_KEY_HASH,
    DOM_SEP__UNIQUE_NOTE_HASH,
};
#[cfg(feature = "pq1fr")]
use crate::pq1fr::{self, Domain};
use crate::types::{AztecAddress, ContractInstance};

/// The SHA-256 of `bytes` with its last byte dropped, as a field: L1's `sha256ToField`.
pub fn sha256_to_field(bytes: &[u8]) -> Fr {
    let hash = sha256(bytes);
    let mut truncated = [0u8; 31];
    truncated.copy_from_slice(&hash[..31]);
    Fr::from_be_bytes_31(&truncated)
}

/// [`sha256_to_field`] of `separator`'s 4 big-endian bytes, then `fields`' 32 big-endian bytes
/// each (TypeScript's `sha256ToField([numToUInt32BE(separator), ...fields])`).
pub fn sha256_to_field_with_separator(separator: u32, fields: &[Fr]) -> Fr {
    let mut bytes = Vec::with_capacity(4 + 32 * fields.len());
    bytes.extend_from_slice(&separator.to_be_bytes());
    for field in fields {
        bytes.extend_from_slice(&field.to_be_bytes());
    }
    sha256_to_field(&bytes)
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

/// The hash of a contract class log that its emitter's circuit computes: Poseidon2 (with
/// `pq1fr`, `H_CONTRACT_CLASS_LOG_HASH`) of the log's header and its payload's digest
/// ([`contract_class_log_payload_digest`], which stays SHA-256).
pub fn contract_class_log_hash(
    header: &[Fr; CONTRACT_CLASS_LOG_HEADER_LENGTH],
    payload_digest: &Fr,
) -> Fr {
    let mut inputs = [Fr::ZERO; CONTRACT_CLASS_LOG_HEADER_LENGTH + 1];
    inputs[..CONTRACT_CLASS_LOG_HEADER_LENGTH].copy_from_slice(header);
    inputs[CONTRACT_CLASS_LOG_HEADER_LENGTH] = *payload_digest;
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash(Domain::ContractClassLogHash, &inputs);
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(&inputs)
}

/// The hash of a public call's calldata, its selector first (`compute_calldata_hash`): a Poseidon2
/// sponge of `DOM_SEP__PUBLIC_CALLDATA` and the calldata; with `pq1fr`, `H_PUBLIC_CALLDATA`
/// (SPEC rev 2 §7.2), a domain of its own so that no private arguments hash can pass as one.
pub fn public_calldata_hash(calldata: &[Fr]) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash(Domain::PublicCalldata, calldata);
    #[cfg(not(feature = "pq1fr"))]
    {
        let mut sponge = poseidon2::Sponge::new(1 + calldata.len());
        sponge.absorb(Fr::from_u128(crate::constants::generated::DOM_SEP__PUBLIC_CALLDATA));
        calldata.iter().for_each(|f| sponge.absorb(*f));
        sponge.squeeze()
    }
}

/// The protocol contracts hash (`ProtocolContracts::hash`) of the `MAX_PROTOCOL_CONTRACTS` derived
/// addresses: a Poseidon2 sponge of `DOM_SEP__PROTOCOL_CONTRACTS` and the addresses; with `pq1fr`,
/// `H_PROTOCOL_CONTRACTS` (SPEC rev 3 §8: the client kernel computes it).
pub fn protocol_contracts_hash(derived_addresses: &[AztecAddress]) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash(Domain::ProtocolContracts, derived_addresses);
    #[cfg(not(feature = "pq1fr"))]
    {
        let mut sponge = poseidon2::Sponge::new(1 + derived_addresses.len());
        sponge.absorb(Fr::from_u128(crate::constants::generated::DOM_SEP__PROTOCOL_CONTRACTS));
        derived_addresses.iter().for_each(|a| sponge.absorb(*a));
        sponge.squeeze()
    }
}

/// The id of the contract class with these preimage values. A class's public bytecode commitment
/// is the digest of the payload that published its bytecode.
pub fn compute_contract_class_id(
    artifact_hash: &Fr,
    private_functions_root: &Fr,
    public_bytecode_commitment: &Fr,
) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash(
        Domain::ContractClassId,
        &[*artifact_hash, *private_functions_root, *public_bytecode_commitment],
    );
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(&[
        DOM_SEP__CONTRACT_CLASS_ID,
        *artifact_hash,
        *private_functions_root,
        *public_bytecode_commitment,
    ])
}

/// The root of a contract class's private functions tree (pq1-fr, SPEC §3): leaves
/// `H_PRIVATE_FUNCTION_LEAF(selector, program_id)` sorted by selector, ascending (SPEC rev 2 §7.4,
/// as the TS stdlib sorts them), empty leaves zero, nodes `H_PRIVATE_FUNCTIONS_NODE`, height
/// `FUNCTION_TREE_HEIGHT`. Functions past the tree's capacity are left out.
#[cfg(feature = "pq1fr")]
pub fn compute_private_functions_root(functions: &[(Fr, Fr)]) -> Fr {
    use crate::constants::generated::FUNCTION_TREE_HEIGHT;
    let mut sorted = functions.to_vec();
    sorted.sort_by_key(|(selector, _)| selector.to_be_bytes());
    let mut layer: Vec<Fr> = sorted
        .iter()
        .take(1 << FUNCTION_TREE_HEIGHT)
        .map(|(selector, program_id)| {
            pq1fr::hash2(Domain::PrivateFunctionLeaf, selector, program_id)
        })
        .collect();
    let mut zero = Fr::ZERO;
    for _ in 0..FUNCTION_TREE_HEIGHT {
        if layer.len() % 2 == 1 {
            layer.push(zero);
        }
        let next: Vec<Fr> = layer
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[l, r]| pq1fr::hash2(Domain::PrivateFunctionsNode, l, r))
            .collect();
        zero = pq1fr::hash2(Domain::PrivateFunctionsNode, &zero, &zero);
        layer = if next.is_empty() { alloc::vec![zero] } else { next };
    }
    layer.first().copied().unwrap_or(zero)
}

/// The address of a contract instance: the x-coordinate of `h * G + ivpk` on Grumpkin, where `h`
/// hashes the instance's public keys and its partial address (its original class id and its salted
/// initialization hash), and `ivpk` is its incoming viewing key. `None` if `ivpk` is not on the
/// curve.
#[cfg(not(feature = "pq1fr"))]
pub fn compute_contract_address(
    instance: &ContractInstance,
    advisor: &dyn Advisor,
) -> Option<AztecAddress> {
    let ivpk = instance.public_keys.incoming_viewing_key;
    if !ivpk.is_on_curve() {
        return None;
    }
    let salted_initialization_hash = poseidon2::hash(&[
        DOM_SEP__SALTED_INITIALIZATION_HASH,
        instance.salt,
        instance.initialization_hash,
        instance.deployer,
        instance.immutables_hash,
    ]);
    let partial_address = poseidon2::hash(&[
        DOM_SEP__PARTIAL_ADDRESS,
        instance.original_contract_class_id,
        salted_initialization_hash,
    ]);
    let keys = &instance.public_keys;
    let ivpk_hash = poseidon2::hash(&[DOM_SEP__SINGLE_PUBLIC_KEY_HASH, ivpk.x, ivpk.y]);
    let public_keys_hash = poseidon2::hash(&[
        DOM_SEP__PUBLIC_KEYS_HASH,
        keys.nullifier_key_hash,
        ivpk_hash,
        keys.outgoing_viewing_key_hash,
        keys.tagging_key_hash,
        keys.message_signing_key_hash,
        keys.fallback_key_hash,
    ]);
    let h = poseidon2::hash(&[DOM_SEP__CONTRACT_ADDRESS_V3, public_keys_hash, partial_address]);
    // The BN254 scalar field is smaller than the base field, Grumpkin's scalar field: no reduction.
    let scalar = Fq::from_canonical_limbs(h.to_canonical_limbs())?;
    let h_g = msm_unmerged(&[Point::GENERATOR], &[scalar], advisor);
    Some(MsmPoint::add(&h_g, &ivpk, advisor).x)
}

/// The address of a contract instance with pq1-fr (SPEC §4): a hash, no curve point.
/// `H_CONTRACT_ADDRESS(H_PUBLIC_KEYS_HASH(keys), H_PARTIAL_ADDRESS(original class id,
/// H_SALTED_INITIALIZATION_HASH(salt, initialization hash, deployer, immutables hash)))`, where the
/// incoming viewing key is the hash of the account's ML-KEM encapsulation key. Always `Some`; the
/// advisor is unused and kept for the signature.
#[cfg(feature = "pq1fr")]
pub fn compute_contract_address(
    instance: &ContractInstance,
    _advisor: &dyn Advisor,
) -> Option<AztecAddress> {
    let salted_initialization_hash = pq1fr::hash(
        Domain::SaltedInitializationHash,
        &[instance.salt, instance.initialization_hash, instance.deployer, instance.immutables_hash],
    );
    let partial_address = pq1fr::hash2(
        Domain::PartialAddress,
        &instance.original_contract_class_id,
        &salted_initialization_hash,
    );
    let public_keys_hash = compute_public_keys_hash(&instance.public_keys);
    Some(pq1fr::hash2(Domain::ContractAddress, &public_keys_hash, &partial_address))
}

/// `H_PUBLIC_KEYS_HASH` of the six key hashes, in [`crate::types::PublicKeys`]' order.
#[cfg(feature = "pq1fr")]
pub fn compute_public_keys_hash(keys: &crate::types::PublicKeys) -> Fr {
    pq1fr::hash(
        Domain::PublicKeysHash,
        &[
            keys.nullifier_key_hash,
            keys.incoming_viewing_key_hash,
            keys.outgoing_viewing_key_hash,
            keys.tagging_key_hash,
            keys.message_signing_key_hash,
            keys.fallback_key_hash,
        ],
    )
}

/// The storage slot, in the instance registry, of the class updates of the contract at `address`:
/// their preimage `(metadata, pre class id, post class id)` from it on, then their hash.
pub fn contract_update_slot(address: &AztecAddress) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash2(Domain::PublicStorageMapSlot, &UPDATED_CLASS_IDS_SLOT, address);
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(&[DOM_SEP__PUBLIC_STORAGE_MAP_SLOT, UPDATED_CLASS_IDS_SLOT, *address])
}

/// The public data tree key of the hash of the class updates of the contract at `address`.
pub fn contract_update_hash_leaf_slot(address: &AztecAddress) -> Fr {
    let slot =
        contract_update_slot(address) + Fr::from_u64(UPDATES_DELAYED_PUBLIC_MUTABLE_VALUES_LEN);
    compute_leaf_slot(&CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, &slot)
}

/// The public data tree key of a contract's storage slot.
pub fn compute_leaf_slot(contract_address: &AztecAddress, slot: &Fr) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash2(Domain::PublicLeafSlot, contract_address, slot);
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(&[DOM_SEP__PUBLIC_LEAF_SLOT, *contract_address, *slot])
}

pub fn silo_nullifier(contract_address: &AztecAddress, nullifier: &Fr) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash2(Domain::SiloedNullifier, contract_address, nullifier);
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(&[DOM_SEP__SILOED_NULLIFIER, *contract_address, *nullifier])
}

/// The NULL_MSG_SENDER contract address, `r - 1`: no derived address (a T253 output, below 2^253)
/// or protocol contract equals it.
#[cfg(feature = "pq1fr")]
pub const NULL_MSG_SENDER_CONTRACT_ADDRESS: AztecAddress = Fr::from_canonical_limbs_const([
    0x43e1_f593_f000_0000,
    0x2833_e848_79b9_7091,
    0xb850_45b6_8181_585d,
    0x3064_4e72_e131_a029,
]);

/// The protocol nullifier, a transaction's first nullifier and note-nonce generator (pq1-fr
/// addendum, leanVM-bake `docs/integration/pq1fr-protocol-nullifier.md`): Aztec's
/// `compute_protocol_nullifier` with both Poseidon2 calls replaced,
/// `H_SILOED_NULLIFIER(r - 1, H_PROTOCOL_NULLIFIER(origin, chain_id, version, salt))`.
#[cfg(feature = "pq1fr")]
pub fn compute_protocol_nullifier(
    origin: &AztecAddress,
    chain_id: &Fr,
    version: &Fr,
    salt: &Fr,
) -> Fr {
    let inner = pq1fr::hash(Domain::ProtocolNullifier, &[*origin, *chain_id, *version, *salt]);
    silo_nullifier(&NULL_MSG_SENDER_CONTRACT_ADDRESS, &inner)
}

pub fn silo_note_hash(contract_address: &AztecAddress, note_hash: &Fr) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash2(Domain::SiloedNoteHash, contract_address, note_hash);
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(&[DOM_SEP__SILOED_NOTE_HASH, *contract_address, *note_hash])
}

/// Makes a siloed note hash unique with a nonce derived from the transaction's first nullifier and
/// the note hash's position in the transaction.
pub fn make_unique_note_hash(
    siloed_note_hash: &Fr,
    first_nullifier: &Fr,
    note_hash_counter: u64,
) -> Fr {
    #[cfg(feature = "pq1fr")]
    {
        let nonce =
            pq1fr::hash2(Domain::NoteHashNonce, first_nullifier, &Fr::from_u64(note_hash_counter));
        pq1fr::hash2(Domain::UniqueNoteHash, &nonce, siloed_note_hash)
    }
    #[cfg(not(feature = "pq1fr"))]
    {
        let nonce = poseidon2::hash(&[
            DOM_SEP__NOTE_HASH_NONCE,
            *first_nullifier,
            Fr::from_u64(note_hash_counter),
        ]);
        poseidon2::hash(&[DOM_SEP__UNIQUE_NOTE_HASH, nonce, *siloed_note_hash])
    }
}

/// The hash of a DelayedPublicMutable's packed values, such as a contract's class updates
/// `(metadata, pre class id, post class id)`: Poseidon2 of them, or `H_DPM_VALUES` with `pq1fr`.
pub fn delayed_public_mutable_values_hash(values: &[Fr]) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash(Domain::DpmValues, values);
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(values)
}

/// The fee juice storage slot holding `fee_payer`'s balance.
pub fn fee_juice_balance_slot(fee_payer: &AztecAddress) -> Fr {
    #[cfg(feature = "pq1fr")]
    return pq1fr::hash2(Domain::PublicStorageMapSlot, &FEE_JUICE_BALANCES_SLOT, fee_payer);
    #[cfg(not(feature = "pq1fr"))]
    poseidon2::hash(&[DOM_SEP__PUBLIC_STORAGE_MAP_SLOT, FEE_JUICE_BALANCES_SLOT, *fee_payer])
}

/// Hashes that the transactions of a batch compute again and again, each computed once: the leaf
/// slots of the storage slots they read and write, their fee payers' balance leaf slots, and the
/// AVM's Poseidon2 permutations, with which contracts derive the slots of their maps. A lookup
/// costs far less than a Poseidon2 permutation.
#[derive(Clone, Default)]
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
