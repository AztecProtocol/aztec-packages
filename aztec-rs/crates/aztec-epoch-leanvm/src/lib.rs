//! The leanvm-epoch program's [`Route`]: every transaction comes with its hiding kernel's public
//! inputs and a post-quantum leanVM proof of them, in place of its Chonk (BN254) proof. The
//! program verifies the proof with leanvm-bake's verifier and returns what the Chonk route returns
//! for the same transaction ([`tx_base_output`]), so everything above the route, and the epoch's
//! digest, are unchanged.
//!
//! **The statement.** A transaction of `kind` with kernel public inputs `x_1 .. x_n` is proven by
//! a leanVM execution of the client program of its kind ([`LeanVmVerifier`]'s two bytecodes,
//! private-only then public, as [`TxKind::vk_index`] orders them) on the 32-byte public input
//! [`statement_digest`]`(kind, x)`, a keyed BLAKE3 of the kind, `n` and the fields
//! (`SPEC-statement.md` v1, in leanvm-bake's `aztec_turbo/`). The route refuses a kernel of
//! another length than its kind's, as the Chonk route does: [`tx_base_output`] needs it, and the
//! digest's header binds the kind and the length.
//!
//! **Which proofs it accepts.** The two bytecodes are the program's identity, as the Chonk route's
//! hiding kernel VKs are: [`LeanVmVerifier::compiled_in`] compiles them in. A proof of another
//! program, of the other kind, or of other public inputs does not verify. The default policy admits
//! only zero-knowledge client proofs ([`verifier::verify_execution`], the default size classes);
//! the `accept-plain` feature adds [`LeanVmVerifier::accepting_plain`], for tests.
//!
//! **Frames.** A transaction's two frames are its kernel public inputs, each field as 32 big-endian
//! bytes, which must be canonical, then its proof as `verifier::Proof::to_bytes` writes it. The
//! route has no tail: every proof is checked whole in [`Route::reduce`].

use aztec_chonk::group::KzgPairingCheck;
use aztec_crypto::Fr;
use aztec_crypto::advice::Advisor;
use aztec_epoch::input::{Frames, MISSING};
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{EpochError, Route, VerifyError};
use std::vec::Vec;

extern crate alloc;

pub mod agg;
mod b3;
pub mod stmt_v1a;
pub mod stmt_v3;
pub use agg::{LeanVmAggEpoch, LeanVmAggVerifier};

/// The tx base's output, which every route returns (`aztec_epoch::kernel`).
pub use aztec_epoch::kernel::tx_base_output;
/// The BLAKE3 key-derivation context of the statement digest (SPEC-statement.md v1).
pub const STATEMENT_CONTEXT: &str = "aztec-turbo 2026-12 leanvm tx statement v1";

/// The statement digest's version, in its header.
pub const STATEMENT_VERSION: u8 = 1;

/// The kind's byte in the statement: 0 for private-only, 1 for public ([`TxKind::vk_index`]).
pub fn kind_byte(kind: TxKind) -> u8 {
    kind.vk_index() as u8
}

/// The 32-byte public input of the leanVM proof of a transaction of `kind` whose kernel public
/// inputs are `fields` (SPEC-statement.md v1):
///
/// ```text
/// K      = BLAKE3.derive_key(STATEMENT_CONTEXT, b"")
/// header = b"AZTS" || 0x01 || kind || 0x00 0x00 || u32le(n) || 20 zero bytes
/// D      = BLAKE3.keyed_hash(K, header || LE32(x_1) || .. || LE32(x_n))
/// ```
///
/// with each field as its canonical value in 32 little-endian bytes.
pub fn statement_digest(kind: TxKind, fields: &[Fr]) -> [u8; 32] {
    let mut hasher = statement_hasher(kind, fields.len());
    for field in fields {
        let mut le = field.to_be_bytes();
        le.reverse();
        hasher.update32(&le);
    }
    hasher.finalize()
}

/// The statement key, `BLAKE3.derive_key(STATEMENT_CONTEXT, b"")` (SPEC-statement.md v1).
pub const STATEMENT_KEY: [u8; 32] = [
    0xaf, 0x9f, 0xbf, 0x2c, 0x88, 0xf6, 0x04, 0x29, 0x8f, 0x9c, 0x46, 0x24, 0xb6, 0x7f, 0xf1, 0x54,
    0xcd, 0xf2, 0xb8, 0xe4, 0x05, 0xf5, 0x3a, 0x8d, 0x2b, 0x40, 0x42, 0x01, 0x76, 0x34, 0x83, 0x86,
];

fn statement_hasher(kind: TxKind, n: usize) -> b3::KeyedHasher {
    let mut hasher = b3::KeyedHasher::new(&STATEMENT_KEY);
    let mut header = [0u8; 32];
    header[..4].copy_from_slice(b"AZTS");
    header[4] = STATEMENT_VERSION;
    header[5] = kind_byte(kind);
    header[8..12].copy_from_slice(&(n as u32).to_le_bytes());
    hasher.update32(&header);
    hasher
}

/// [`statement_digest`] of a kernel public inputs frame ([`decode_fields`]'s input, each field 32
/// big-endian bytes), which must be canonical: the same digest without the fields' round trip.
pub fn statement_digest_of_frame(kind: TxKind, frame: &[u8]) -> [u8; 32] {
    let (chunks, rest) = frame.as_chunks::<32>();
    assert!(rest.is_empty(), "whole fields");
    let mut hasher = statement_hasher(kind, chunks.len());
    for chunk in chunks {
        // The field's 32 little-endian bytes are its big-endian bytes reversed: little-endian word
        // `j` is the big-endian word `7 - j` of the frame.
        let be = chunk.as_chunks::<4>().0;
        hasher.update_words(&core::array::from_fn(|j| u32::from_be_bytes(be[7 - j])));
    }
    hasher.finalize()
}

/// A kernel public inputs frame read as words (its bytes as little-endian `u64`s, as a guest maps
/// them): each field's little-endian limbs, which must be canonical.
fn field_limbs(words: &[u64]) -> Result<&[[u64; 4]], EpochError> {
    let (chunks, rest) = words.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(EpochError::Input("kernel public inputs that are not whole fields"));
    }
    Ok(chunks)
}

/// A field's big-endian bytes, read as four little-endian words, as its little-endian limbs.
fn le_limbs(w: &[u64; 4]) -> [u64; 4] {
    [w[3].swap_bytes(), w[2].swap_bytes(), w[1].swap_bytes(), w[0].swap_bytes()]
}

/// [`decode_fields`] of the frame read as words.
pub fn decode_field_words(words: &[u64]) -> Result<Vec<Fr>, EpochError> {
    field_limbs(words)?
        .iter()
        .map(|w| {
            Fr::from_canonical_limbs(le_limbs(w))
                .ok_or(EpochError::Input("a kernel public input that is not canonical"))
        })
        .collect()
}

/// [`statement_digest`] of a kernel public inputs frame read as words, whose fields
/// [`decode_field_words`] has checked: the same digest, each field's limbs hashed as they are.
pub fn statement_digest_of_words(kind: TxKind, words: &[u64]) -> Result<[u8; 32], EpochError> {
    let fields = field_limbs(words)?;
    let mut hasher = statement_hasher(kind, fields.len());
    for w in fields {
        let l = le_limbs(w);
        hasher.update_words(&core::array::from_fn(|j| (l[j / 2] >> (32 * (j % 2))) as u32));
    }
    Ok(hasher.finalize())
}

/// The words of a kernel public inputs frame ([`decode_field_words`]'s input).
pub fn encode_field_words(fields: &[Fr]) -> Vec<u64> {
    encode_fields(fields).as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect()
}

/// The fields of a kernel public inputs frame: 32 big-endian bytes each, each canonical.
pub fn decode_fields(bytes: &[u8]) -> Result<Vec<Fr>, EpochError> {
    let (chunks, rest) = bytes.as_chunks::<32>();
    if !rest.is_empty() {
        return Err(EpochError::Input("kernel public inputs that are not whole fields"));
    }
    chunks
        .iter()
        .map(|chunk| {
            Fr::from_be_bytes_canonical(chunk)
                .ok_or(EpochError::Input("a kernel public input that is not canonical"))
        })
        .collect()
}

/// The kernel public inputs frame of `fields` ([`decode_fields`]'s inverse).
pub fn encode_fields(fields: &[Fr]) -> Vec<u8> {
    fields.iter().flat_map(Fr::to_be_bytes).collect()
}

/// How the route checks a transaction's proof: that `proof` shows an execution of the client
/// program of `kind` on the public input `statement`. [`LeanVmVerifier`] is the program's; tests
/// may use another.
pub trait TxProofVerifier {
    fn verify(&self, kind: TxKind, statement: &[u8; 32], proof: &[u8]) -> Result<(), EpochError>;
}

/// Which leanVM proofs [`LeanVmVerifier`] admits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Policy {
    /// Zero-knowledge proofs of the default client size classes ([`verifier::verify_execution`]).
    ZkClients,
    /// Any proof, plain or zero-knowledge ([`verifier::verify_execution_any`]), for tests.
    #[cfg(feature = "accept-plain")]
    AcceptPlain,
}

/// The leanVM verifier of the two client programs: the bytecodes, private-only then public.
pub struct LeanVmVerifier {
    pub bytecodes: [verifier::Bytecode; 2],
    pub policy: Policy,
}

/// The rejection of a leanVM proof that does not decode.
pub const PROOF_DOES_NOT_DECODE: EpochError =
    EpochError::Input("a transaction's leanVM proof does not decode");

/// The rejection of a leanVM proof that does not verify.
pub const PROOF_REJECTED: EpochError =
    EpochError::Proof(VerifyError::Rejected("a transaction's leanVM proof does not verify"));

/// The rejection of a serialised bytecode that is not one.
pub const BAD_BYTECODE: EpochError = EpochError::Input("a leanVM bytecode is not a program's");

impl LeanVmVerifier {
    /// The verifier of the bytecodes serialised as `private` and `public` (the stacked bytecode's
    /// words, little-endian, as leanvm-bake's fixture writes them), under the default policy.
    ///
    /// It makes the verifier ignore the process environment from now on
    /// (`verifier::bake_env::ignore_environment`): the leanVM verifier reads bake-off switches
    /// (`BAKE_*`) from it, which change the protocol it checks, so a node's verdict would depend
    /// on its environment, and a ZisK guest's `std::env` answers `Ok("")` for every variable, which
    /// reads as switches on and refuses every default client proof.
    pub fn from_bytes(private: &[u8], public: &[u8]) -> Result<LeanVmVerifier, EpochError> {
        verifier::bake_env::ignore_environment();
        Ok(LeanVmVerifier {
            bytecodes: [bytecode(private)?, bytecode(public)?],
            policy: Policy::ZkClients,
        })
    }

    /// The verifier of the compiled-in bytecodes, under the default policy: the program's.
    #[cfg(feature = "compiled-in")]
    pub fn compiled_in() -> Result<LeanVmVerifier, EpochError> {
        LeanVmVerifier::from_bytes(
            include_bytes!(concat!(env!("AZTEC_LEANVM_BYTECODE_DIR"), "/private.bin")),
            include_bytes!(concat!(env!("AZTEC_LEANVM_BYTECODE_DIR"), "/public.bin")),
        )
    }

    /// The same verifier, admitting plain proofs too.
    #[cfg(feature = "accept-plain")]
    pub fn accepting_plain(self) -> LeanVmVerifier {
        LeanVmVerifier { policy: Policy::AcceptPlain, ..self }
    }

    /// Each program's identity: its Fiat-Shamir IV, the BLAKE3 hash of its bytecode.
    pub fn program_ids(&self) -> [[u8; 32]; 2] {
        [self.bytecodes[0].fiat_shamir_iv(), self.bytecodes[1].fiat_shamir_iv()]
    }
}

fn bytecode(bytes: &[u8]) -> Result<verifier::Bytecode, EpochError> {
    let (words, rest) = bytes.as_chunks::<8>();
    if !rest.is_empty() || words.is_empty() {
        return Err(BAD_BYTECODE);
    }
    let words: Vec<u64> = words.iter().map(|w| u64::from_le_bytes(*w)).collect();
    verifier::Bytecode::new(&words).map_err(|_| BAD_BYTECODE)
}

impl TxProofVerifier for LeanVmVerifier {
    fn verify(&self, kind: TxKind, statement: &[u8; 32], proof: &[u8]) -> Result<(), EpochError> {
        let proof = verifier::Proof::from_bytes(proof).ok_or(PROOF_DOES_NOT_DECODE)?;
        let bytecode = &self.bytecodes[kind.vk_index()];
        let verified = match self.policy {
            Policy::ZkClients => verifier::verify_execution(bytecode, statement, &proof),
            #[cfg(feature = "accept-plain")]
            Policy::AcceptPlain => verifier::verify_execution_any(bytecode, statement, &proof),
        };
        verified.map(|_| ()).map_err(|_| PROOF_REJECTED)
    }
}

/// The route of the leanVM proofs, with the verifier of the client programs.
pub struct LeanVmEpoch<V = LeanVmVerifier> {
    pub verifier: V,
}

impl LeanVmEpoch {
    /// The route with the compiled-in client programs: the program's.
    #[cfg(feature = "compiled-in")]
    pub fn compiled_in() -> Result<LeanVmEpoch, EpochError> {
        Ok(LeanVmEpoch { verifier: LeanVmVerifier::compiled_in()? })
    }
}

/// A transaction's frames: its kernel public inputs ([`decode_fields`]) and its leanVM proof.
#[derive(Clone, Copy, Debug)]
pub struct LeanVmTx<'a> {
    pub public_inputs: &'a [u8],
    pub proof: &'a [u8],
}

impl<V: TxProofVerifier> Route for LeanVmEpoch<V> {
    const TX_FRAMES: usize = 2;
    type Tx<'a> = LeanVmTx<'a>;
    type Tail<'a> = ();
    type Reduced = ();

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<LeanVmTx<'a>, EpochError> {
        Ok(LeanVmTx {
            public_inputs: frames.bytes().ok_or(MISSING)?,
            proof: frames.bytes().ok_or(MISSING)?,
        })
    }

    fn read_tail<'a>(_: &mut impl Frames<'a>) -> Result<(), EpochError> {
        Ok(())
    }

    fn reduce<A: Advisor>(
        &self,
        tx: &LeanVmTx<'_>,
        kind: TxKind,
        _advisor: &A,
    ) -> Result<(Vec<Fr>, ()), EpochError> {
        let fields = decode_fields(tx.public_inputs)?;
        if fields.len() != kind.kernel_length() {
            return Err(EpochError::Input("kernel public inputs of the wrong length"));
        }
        let statement = statement_digest(kind, &fields);
        self.verifier.verify(kind, &statement, tx.proof)?;
        Ok((tx_base_output(kind, fields)?, ()))
    }

    fn finish<A: Advisor>(
        &self,
        _reduced: Vec<()>,
        _tail: &(),
        _pairing: &dyn KzgPairingCheck,
        _advisor: &A,
    ) -> Result<(), EpochError> {
        Ok(())
    }
}

/// A stand-in for the leanVM verifier, for tests: a "proof" of `statement` for a program of `kind`
/// is [`MockVerifier::prove`]'s bytes, the kind's byte then the statement.
#[derive(Clone, Copy, Default, Debug)]
pub struct MockVerifier;

impl MockVerifier {
    pub fn prove(kind: TxKind, statement: &[u8; 32]) -> Vec<u8> {
        let mut proof = std::vec![kind_byte(kind)];
        proof.extend_from_slice(statement);
        proof
    }
}

impl TxProofVerifier for MockVerifier {
    fn verify(&self, kind: TxKind, statement: &[u8; 32], proof: &[u8]) -> Result<(), EpochError> {
        if proof.len() != 33 {
            return Err(PROOF_DOES_NOT_DECODE);
        }
        if proof != MockVerifier::prove(kind, statement) {
            return Err(PROOF_REJECTED);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use aztec_crypto::advice::InPlace;

    use super::*;

    fn hex32(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    fn counting(n: u64) -> Vec<Fr> {
        (1..=n).map(Fr::from_u64).collect()
    }

    /// SPEC-statement.md v1's key and three test vectors.
    #[test]
    fn statement_digest_matches_the_spec_vectors() {
        assert_eq!(
            blake3::derive_key(STATEMENT_CONTEXT, b""),
            hex32("af9fbf2c88f604298f9c4624b67ff154cdf2b8e405f53a8d2b40420176348386")
        );
        assert_eq!(STATEMENT_KEY, blake3::derive_key(STATEMENT_CONTEXT, b""));
        for (kind, n) in [(TxKind::Private, 1282), (TxKind::Public, 2785)] {
            let fields: Vec<Fr> = counting(n).into_iter().map(|x| -x * x).collect();
            let words = encode_field_words(&fields);
            assert_eq!(decode_field_words(&words), Ok(fields.clone()));
            assert_eq!(statement_digest_of_words(kind, &words), Ok(statement_digest(kind, &fields)));
            assert_eq!(
                statement_digest_of_frame(kind, &encode_fields(&fields)),
                statement_digest(kind, &fields)
            );
        }
        let v1 = [Fr::ONE, Fr::from_u64(2), -Fr::ONE];
        assert_eq!(
            statement_digest(TxKind::Private, &v1),
            hex32("4aaa6699b47ce85efa143f2dab3a87e05076bef26e4b4c884f50a5c9ac847357")
        );
        assert_eq!(
            statement_digest(TxKind::Private, &counting(1282)),
            hex32("6e1adf54c36a688ab831e298380f1869a630d3adea345431634e1c6e5d54b412")
        );
        assert_eq!(
            statement_digest(TxKind::Public, &counting(2785)),
            hex32("0594c852aa91e8ad77b37a398a349099fc436c6a02b936ba14ca0d4512082d9a")
        );
    }

    /// The kernel lengths the spec fixes are the epoch program's.
    #[test]
    fn kernel_lengths_are_the_specs() {
        assert_eq!(TxKind::Private.kernel_length(), 1282);
        assert_eq!(TxKind::Public.kernel_length(), 2785);
        assert_eq!(kind_byte(TxKind::Private), 0);
        assert_eq!(kind_byte(TxKind::Public), 1);
    }

    #[test]
    fn fields_decode_only_when_whole_and_canonical() {
        let fields = counting(5);
        assert_eq!(decode_fields(&encode_fields(&fields)), Ok(fields.clone()));
        let bytes = encode_fields(&fields);
        assert!(decode_fields(&bytes[..bytes.len() - 1]).is_err());
        let mut modulus = (-Fr::ONE).to_be_bytes();
        modulus[31] += 1; // r itself: not canonical
        assert_eq!(
            decode_fields(&modulus),
            Err(EpochError::Input("a kernel public input that is not canonical"))
        );
        assert!(decode_fields(&[0xff; 32]).is_err());
    }

    fn kernel(kind: TxKind, seed: u64) -> Vec<Fr> {
        (0..kind.kernel_length() as u64).map(|i| Fr::from_u64(seed * 1_000_003 + i)).collect()
    }

    fn reduce(kind: TxKind, fields: &[u8], proof: &[u8]) -> Result<Vec<Fr>, EpochError> {
        let route = LeanVmEpoch { verifier: MockVerifier };
        let tx = LeanVmTx { public_inputs: fields, proof };
        route.reduce(&tx, kind, &InPlace).map(|(output, ())| output)
    }

    /// A proof of the kernel's statement reduces to the tx base's output, the Chonk route's.
    #[test]
    fn a_proven_kernel_reduces_to_the_tx_base_output() {
        for kind in [TxKind::Private, TxKind::Public] {
            let fields = kernel(kind, 7);
            let proof = MockVerifier::prove(kind, &statement_digest(kind, &fields));
            let output = reduce(kind, &encode_fields(&fields), &proof).unwrap();
            assert_eq!(output, tx_base_output(kind, fields.clone()).unwrap());
            assert_eq!(output.len(), kind.kernel_length() + 2);
        }
    }

    #[test]
    fn negatives_are_refused() {
        let kind = TxKind::Private;
        let fields = kernel(kind, 1);
        let bytes = encode_fields(&fields);
        let proof = MockVerifier::prove(kind, &statement_digest(kind, &fields));
        // A proof of another kernel's statement.
        let other = kernel(kind, 2);
        let other_proof = MockVerifier::prove(kind, &statement_digest(kind, &other));
        assert_eq!(reduce(kind, &bytes, &other_proof), Err(PROOF_REJECTED));
        // A flipped field.
        let mut flipped = fields.clone();
        flipped[100] += Fr::ONE;
        assert_eq!(reduce(kind, &encode_fields(&flipped), &proof), Err(PROOF_REJECTED));
        // The other kind's program: same statement, other bytecode.
        let wrong_kind = MockVerifier::prove(TxKind::Public, &statement_digest(kind, &fields));
        assert_eq!(reduce(kind, &bytes, &wrong_kind), Err(PROOF_REJECTED));
        // The other kind's length.
        assert_eq!(
            reduce(TxKind::Public, &bytes, &proof),
            Err(EpochError::Input("kernel public inputs of the wrong length"))
        );
        // A truncated proof.
        assert_eq!(reduce(kind, &bytes, &proof[..32]), Err(PROOF_DOES_NOT_DECODE));
        // A non-canonical field.
        let mut bad = bytes.clone();
        bad[..32].copy_from_slice(&[0xff; 32]);
        assert_eq!(
            reduce(kind, &bad, &proof),
            Err(EpochError::Input("a kernel public input that is not canonical"))
        );
    }
}
