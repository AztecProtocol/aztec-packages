//! The validated-class tree (PLAN R4, the `validated-class` feature): which contract classes a
//! client proof may call.
//!
//! VM rev 4's CLASS table proves that each class a transaction calls is a leaf of this tree under
//! its anchor header's field 23, and its AIR assumes that every unit of such a class passes the
//! registration rules R1-R9 ([`aztec_core::class_validator`]), which it does not check. So the
//! epoch program appends a class to the tree only after validating it:
//!
//! - **Publication.** A class is published by a contract class log of the ContractClassRegistry
//!   (contract address 1) that a transaction's effects hold: its header is `[magic, class_id,
//!   version, artifact_hash, private_functions_root]` and its payload's digest is the class's public
//!   bytecode commitment (`CLASS_LOGS_PLAN.md` §5). The class id must derive from the three, as
//!   the registry computes it.
//! - **Validation.** The block's frame carries, for a published class, its private functions: a
//!   selector and a unit's code bytes each ([`ClassPreimage`]). The class id they derive
//!   ([`class_id`], VM rev 4 E-interface.md §3i: `program_id_fr = T253(H_FNLEAF(abiv, (selector,
//!   span, 0, 0), code_digest))`, leaves `T253(H_PRIVATE_FUNCTION_LEAF(selector, program_id_fr))`,
//!   pq1-fr's private functions root and class id, with the log's artifact hash and bytecode
//!   commitment) must be the id the log claims; then no two may share a selector and every unit
//!   must pass R1-R9.
//! - **Append.** A class whose units all pass is appended (its id, as it stands) at the tree's next
//!   index. A class one of whose units breaks a rule is not; its publication stays in the block (the
//!   transaction and its log are valid), and no client proof can call it. A class published without
//!   a preimage is not appended either (see the report's open issues: the code is not published
//!   data yet). A preimage that is not the class's, or of a class the block does not publish, is a
//!   malformed input.
//!
//! The tree is append-only, height `VALIDATED_CLASS_TREE_HEIGHT` (20), leaf the class id, empty
//! leaf 0, nodes `H_VALIDATED_CLASS_NODE` (pq1-fr rev 2 §7.7). Its snapshot is the block header's
//! fields 23 and 24 ([`crate::header`]); genesis seeds it from a list of class ids ([`genesis`]).

use alloc::vec::Vec;

use aztec_core::class_validator::{ClassRefusal, PrivateFunction, class_id, validate_functions};
use aztec_core::constants::generated::CONTRACT_CLASS_REGISTRY_CONTRACT_ADDRESS;
use aztec_core::constants::{CONTRACT_CLASS_LOG_HEADER_LENGTH, VALIDATED_CLASS_TREE_HEIGHT};
use aztec_core::hashing::compute_contract_class_id;
use aztec_core::trees::{EagerTree, VALIDATED_CLASS};
use aztec_core::types::{AppendOnlyTreeSnapshot, MerkleTreeId};
use aztec_crypto::Fr;
use serde::{Deserialize, Serialize};

use crate::EpochError;

/// A published class's private functions, as the block's frame carries them.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ClassPreimage {
    /// The id of the class, which a contract class log of the block must publish.
    pub class_id: Fr,
    pub functions: Vec<PrivateFunction>,
}

/// A class that a registry log publishes: its header's values and its log's payload digest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PublishedClass {
    pub class_id: Fr,
    pub artifact_hash: Fr,
    pub private_functions_root: Fr,
    pub public_bytecode_commitment: Fr,
}

/// The class the contract class log of `contract_address`, `fields` (header then payload) and
/// payload digest `digest` publishes; `None` if the log is not the registry's. The class id must
/// derive from the header's preimage values and the digest.
pub fn published_class(
    contract_address: Fr,
    fields: &[Fr],
    digest: Fr,
) -> Result<Option<PublishedClass>, EpochError> {
    if contract_address != Fr::from_u128(CONTRACT_CLASS_REGISTRY_CONTRACT_ADDRESS) {
        return Ok(None);
    }
    let Some(header) = fields.first_chunk::<CONTRACT_CLASS_LOG_HEADER_LENGTH>() else {
        return Err(EpochError::Input("a contract class log hint without its header"));
    };
    let [_magic, class_id, _version, artifact_hash, private_functions_root] = *header;
    if compute_contract_class_id(&artifact_hash, &private_functions_root, &digest) != class_id {
        return Err(EpochError::Mismatch("a published class id that does not derive"));
    }
    Ok(Some(PublishedClass {
        class_id,
        artifact_hash,
        private_functions_root,
        public_bytecode_commitment: digest,
    }))
}

/// What became of a published class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// Validated and appended at this index.
    Appended(u64),
    /// A unit broke a rule, or two functions share a selector: not appended.
    Refused(ClassRefusal),
    /// No preimage: not appended.
    NoPreimage,
}

/// Validates `class` against `preimage`, the block's preimage of its id if any: `Ok(None)` if the
/// class is to be appended, `Ok(Some(_))` if not, and why.
///
/// The preimage must be the class's first: the class id its functions derive, whatever their
/// units, must be the id the class log claims, or the input is malformed. Only then are the units
/// validated, so that a prover cannot have a valid class refused with another class's code.
pub fn validate(
    class: &PublishedClass,
    preimage: Option<&ClassPreimage>,
) -> Result<Option<Outcome>, EpochError> {
    let Some(preimage) = preimage else {
        return Ok(Some(Outcome::NoPreimage));
    };
    let derived =
        class_id(&class.artifact_hash, &preimage.functions, &class.public_bytecode_commitment);
    if derived != Some(class.class_id) {
        return Err(EpochError::Input("a class preimage that is not its class's"));
    }
    Ok(validate_functions(&preimage.functions).err().map(Outcome::Refused))
}

/// The genesis validated-class tree: `class_ids` appended in order (duplicates are appended too;
/// the tree is a list). `None` if they do not fit.
pub fn genesis(class_ids: &[Fr]) -> Option<AppendOnlyTreeSnapshot> {
    if class_ids.len() as u64 > 1 << VALIDATED_CLASS_TREE_HEIGHT {
        return None;
    }
    Some(genesis_tree(class_ids).snapshot())
}

/// The whole genesis tree, for a host that serves its witness.
pub fn genesis_tree(class_ids: &[Fr]) -> EagerTree<Fr> {
    let mut tree =
        EagerTree::new(MerkleTreeId::ValidatedClass, VALIDATED_CLASS_TREE_HEIGHT, VALIDATED_CLASS);
    class_ids.iter().for_each(|id| {
        tree.append(*id);
    });
    tree
}

#[cfg(test)]
mod tests {
    use avm_guest::codec;

    use super::*;
    use crate::input::{BlockFrame, Step};

    /// The block frame carries the preimages through the input's encoding.
    #[test]
    fn a_block_frames_class_preimages_round_trip() {
        let block = BlockFrame {
            class_preimages: alloc::vec![ClassPreimage {
                class_id: Fr::from_u64(0xc1a55),
                functions: alloc::vec![
                    PrivateFunction { selector: Fr::from_u64(1), code: (0..64).collect() },
                    PrivateFunction { selector: Fr::from_u64(2), code: alloc::vec![] },
                ],
            }],
            ..Default::default()
        };
        let words = codec::encode(&Step::Block(block.clone())).unwrap();
        let decoded: Step = codec::decode(&words).unwrap();
        assert_eq!(decoded, Step::Block(block));
    }

    /// Only the registry's log publishes a class, and its id must derive.
    #[test]
    fn a_registry_log_publishes_the_class_its_header_names() {
        let digest = Fr::from_u64(0xd16);
        let (artifact, root) = (Fr::from_u64(0xa7), Fr::from_u64(0x7007));
        let class_id = compute_contract_class_id(&artifact, &root, &digest);
        let fields = [Fr::ONE, class_id, Fr::ONE, artifact, root, Fr::from_u64(5)];
        let registry = Fr::from_u128(CONTRACT_CLASS_REGISTRY_CONTRACT_ADDRESS);
        let class = published_class(registry, &fields, digest).unwrap().unwrap();
        assert_eq!(
            class,
            PublishedClass {
                class_id,
                artifact_hash: artifact,
                private_functions_root: root,
                public_bytecode_commitment: digest
            }
        );
        assert_eq!(published_class(Fr::from_u64(2), &fields, digest), Ok(None));
        assert_eq!(
            published_class(registry, &fields, digest + Fr::ONE),
            Err(EpochError::Mismatch("a published class id that does not derive"))
        );
        assert_eq!(validate(&class, None), Ok(Some(Outcome::NoPreimage)));
    }

    fn fr(v: &serde_json::Value) -> Fr {
        let digits = v.as_str().unwrap().trim_start_matches("0x");
        let padded = alloc::format!("{digits:0>64}");
        let bytes: Vec<u8> =
            (0..32).map(|i| u8::from_str_radix(&padded[2 * i..2 * i + 2], 16).unwrap()).collect();
        Fr::from_be_bytes_canonical(&bytes.try_into().unwrap()).unwrap()
    }

    /// The hook derives the class id from the selectors and code bytes (E-interface.md §3i, the
    /// worked class of e_vectors_v3.json) and checks it against the id the log claims.
    #[test]
    fn the_hook_derives_the_class_id_from_selectors_and_code() {
        let all: serde_json::Value =
            serde_json::from_str(include_str!("../../aztec-core/tests/data/e_vectors_v3.json"))
                .unwrap();
        let w = &all["class"]["worked"];
        let functions: Vec<PrivateFunction> = w["functions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                let hex = f["code"].as_str().unwrap();
                PrivateFunction {
                    selector: fr(&f["selector"]),
                    code: (0..hex.len() / 2)
                        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
                        .collect(),
                }
            })
            .collect();
        let (artifact, digest) = (fr(&w["artifact_hash"]), fr(&w["public_bytecode_commitment"]));
        let (class_id, root) = (fr(&w["class_id"]), fr(&w["fn_root"]));
        let fields = [Fr::ONE, class_id, Fr::ONE, artifact, root];
        let registry = Fr::from_u128(CONTRACT_CLASS_REGISTRY_CONTRACT_ADDRESS);
        let class = published_class(registry, &fields, digest).unwrap().unwrap();
        let preimage = ClassPreimage { class_id, functions: functions.clone() };
        // The id derives; the units are encoding v2, which this validator (v1) refuses.
        assert!(matches!(
            validate(&class, Some(&preimage)),
            Ok(Some(Outcome::Refused(ClassRefusal::Unit(..))))
        ));
        // Other code, or another selector, derives another id: a malformed input.
        let not_the_classs = Err(EpochError::Input("a class preimage that is not its class's"));
        let mut other = preimage.clone();
        other.functions[0].code[0] ^= 1;
        assert_eq!(validate(&class, Some(&other)), not_the_classs);
        let mut other = preimage.clone();
        other.functions[1].selector += Fr::ONE;
        assert_eq!(validate(&class, Some(&other)), not_the_classs);
        let mut other = preimage;
        other.functions.pop();
        assert_eq!(validate(&class, Some(&other)), not_the_classs);
    }
}
