//! The canonical genesis: the protocol contracts' registration nullifiers that seed the nullifier
//! tree (after `GENESIS_NULLIFIER_PADDING` padding keys, for 128 leaves in all), and the roots and
//! hashes they give.
//!
//! Without `pq1fr` these are the protocol's values: `genesis_protocol_nullifiers.hpp` and the
//! `GENESIS_*` constants of `constants.nr`, which `noir-projects/fnd/scripts/regenerate_genesis_constants.sh`
//! writes. With `pq1fr` they are the pq1-fr values of `aztec_state/pq1fr/genesis.py` (leanVM-bake),
//! re-derived hash for hash as Turbo's generator derives them: class ids, derived addresses and
//! siloed nullifiers in pq1-fr. The block header hash and the archive root stay Poseidon2 over the
//! pq1-fr roots; aztec-epoch's `genesis` test, barretenberg's wsdb-ref and aztec-wsdb measure the
//! same values. Both sets are checked by `aztec-epoch/tests/genesis.rs`.
//!
//! PROVISIONAL under `pq1fr`: the class ids take each private function's Aztec vk hash as its
//! program id until the protocol contracts are compiled to VM programs (see `genesis.py`), so the
//! three class nullifiers, the derived addresses and everything above them will move once more.

use aztec_crypto::Fr;

use super::fr_from_hex;

/// The number of padding keys (0, 1, ...) before the protocol nullifiers in the genesis nullifier
/// tree: its initial size (128) less the six protocol nullifiers.
pub const GENESIS_NULLIFIER_PADDING: u64 = 128 - GENESIS_PROTOCOL_NULLIFIERS.len() as u64;

/// The protocol contracts' registration nullifiers, ascending: per protocol contract, its class id
/// siloed by the class registry (address 1) and its magic address siloed by the instance registry
/// (address 2).
#[cfg(not(feature = "pq1fr"))]
pub const GENESIS_PROTOCOL_NULLIFIERS: [Fr; 6] = [
    fr_from_hex("0x0d99507b7ecac720c73bf197a0e7366a5ed80c1c1b0afe8ff8c6ecc7b5a7aefe"),
    fr_from_hex("0x0dd0556bec1896dc62c5db9453bd3d535c4519e33e54511bb3a95f8d66e0eb1a"),
    fr_from_hex("0x0eb50b367fb754d3a7d1238bfc105cc9b391a02e187be69038876ae9a502e877"),
    fr_from_hex("0x12bb6e517ffcc25f3b57810be6c8c869882d1a7e65d65caae62b80df669e4173"),
    fr_from_hex("0x1cea539e01abaa5db980e7ff52ef0d2a7772310306ac625783ae435756ee326d"),
    fr_from_hex("0x2cb22965d0cc53e09a76ea18ac76553a1ab0cbfbc57679b1a8cee72b1407d0da"),
];
#[cfg(not(feature = "pq1fr"))]
pub const GENESIS_NULLIFIER_TREE_ROOT: Fr =
    fr_from_hex("0x106b2761ad59971beb4b06220d2f8d6e8550141598246c5d6d10fcb5163fa71a");
#[cfg(not(feature = "pq1fr"))]
pub const GENESIS_BLOCK_HEADER_HASH: Fr =
    fr_from_hex("0x2ccbe7e76891b407f1c3dfac79ad840ee64a82c8bb40ec6a5654f7a1a92f76dc");
#[cfg(not(feature = "pq1fr"))]
pub const GENESIS_ARCHIVE_ROOT: Fr =
    fr_from_hex("0x0cc711033ffda2018007e81e75303578c2789d13c0e91f8dfd44cf3709d11e94");

#[cfg(feature = "pq1fr")]
pub const GENESIS_PROTOCOL_NULLIFIERS: [Fr; 6] = [
    fr_from_hex("0x0113346feff32862c71f186856842c68a0b6900133577253007c80de8b149396"),
    fr_from_hex("0x0d401e49df8142360d75ff3e476b59258130bb5df767295d431551b729114f2f"),
    fr_from_hex("0x0ebc8d4e4f64cb13c3c499e649ac2b91767a06f1c0e074365e1eab413ce77bf5"),
    fr_from_hex("0x0f0db0d45cb1b4e0a92a53b58b3332957694dfbc8165627b80a7509584086f1f"),
    fr_from_hex("0x100bc87a86c15958c25491609a5402b198beba25fa7c63bfca29b7f1f00c4f2c"),
    fr_from_hex("0x1e7bf2e875b80e9cbe94c2ffb57dd5a150d207925909ab7302ae405353c96eec"),
];
#[cfg(feature = "pq1fr")]
pub const GENESIS_NULLIFIER_TREE_ROOT: Fr =
    fr_from_hex("0x0351f36bdfd7d9a1f18f8ec786ce477b50af6d38d5bfe7afb8110b7ddbffbb27");
#[cfg(feature = "pq1fr")]
pub const GENESIS_BLOCK_HEADER_HASH: Fr =
    fr_from_hex("0x07e15d1e3054328caadf04729f8804ecfba6dfca113acdbfdd0a85c35e4cc477");
#[cfg(feature = "pq1fr")]
pub const GENESIS_ARCHIVE_ROOT: Fr =
    fr_from_hex("0x049a3161e244565178aff2ca7946621d2b5152bfabe0c6e32629fb0683edb47a");

/// The pq1-fr derived addresses of the protocol contracts, at index magic address - 1: the class
/// registry (1), the instance registry (2) and fee juice (3); the other slots are empty.
#[cfg(feature = "pq1fr")]
pub const PROTOCOL_CONTRACT_DERIVED_ADDRESSES: [Fr; 3] = [
    fr_from_hex("0x08b2953984a8b4660f2f2b188f92f4883e8b88a153cae8a460caad2a8d9d588f"),
    fr_from_hex("0x1572abadf0a0a2dad95cc8c6423c8a0a7bdbae720e9e6a2c9ada5a0ec7181a64"),
    fr_from_hex("0x019facdfe659babddfc3b19e5643e11fffe9b63ce3ab9eaa232302f2868ce89a"),
];

/// `H_PROTOCOL_CONTRACTS` of the `MAX_PROTOCOL_CONTRACTS` derived addresses
/// ([`crate::hashing::protocol_contracts_hash`]).
#[cfg(feature = "pq1fr")]
pub const PROTOCOL_CONTRACTS_HASH: Fr =
    fr_from_hex("0x0a2610a2df880f0cabb9779bd1240954f753efeca796f68aa92fe879b0a958cc");
