//! The leanvm-agg-epoch program's [`Route`]: every transaction comes with its hiding kernel's
//! public inputs alone, and the epoch with ONE leanVM proof, the prover node's aggregate of the
//! epoch's client proofs (leanVM recursion), in place of a proof per transaction.
//!
//! **Per transaction** ([`Route::reduce`]) the route computes the transaction's statement digest
//! `D = statement_digest(kind, kernel public inputs)` (SPEC-statement.md v1, as [`LeanVmEpoch`]
//! does) and its tx base output ([`tx_base_output`], every route's), and keeps `(kind, D)`.
//!
//! **Per epoch** ([`Route::finish`]) it computes the epoch's statement over the transactions'
//! `(kind, D)` in epoch order ([`epoch_statement`]: SPEC-aggregate.md v1's link chain `L_n` over
//! `(seed_kind, D)`), and verifies the aggregate, the route's tail, against it. A transaction
//! changed, dropped, added or moved, or a kind changed, gives another statement, which the
//! aggregate does not prove. An epoch without transactions has no aggregate: its tail is empty.
//!
//! **The aggregate's verifier** ([`LeanVmAggVerifier`]) is leanvm-bake's `turbo-agg-verifier`: the
//! merge program, the library's client programs and seeds, and the `BAKE_*` switches are its key,
//! fixed when the program is built (a guest compiles the key in: `leanvm-agg-epoch.rs`), and the
//! process environment is never read.
//!
//! [`LeanVmEpoch`]: crate::LeanVmEpoch

use aztec_chonk::group::KzgPairingCheck;
use aztec_crypto::Fr;
use aztec_crypto::advice::Advisor;
use aztec_epoch::input::{Frames, MISSING};
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{EpochError, Route, VerifyError};
use std::vec::Vec;

use crate::{
    decode_field_words, kind_byte, statement_digest, statement_digest_of_words, tx_base_output,
};

pub use turbo_agg_verifier::{AggError, AggKey};

/// What a transaction contributes to the epoch's statement: its kind's byte and its `D`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TxStatement {
    pub kind: u8,
    pub digest: [u8; 32],
}

/// The epoch's statement over its transactions, in epoch order, with each kind's client program
/// identity `seeds[kind]`: SPEC-aggregate.md v1's `L_n`. The one place it is defined (a set
/// commitment may replace the chain). `None` if a kind has no seed.
pub fn epoch_statement(seeds: &[[u8; 32]], txs: &[TxStatement]) -> Option<[u8; 32]> {
    turbo_agg_verifier::epoch_statement(seeds, txs.iter().map(|t| (t.kind as usize, t.digest)))
}

/// How the route checks the epoch's aggregate: that `proof` proves the epoch statement
/// `statement`. [`LeanVmAggVerifier`] is the program's; tests may use another.
pub trait AggregateVerifier {
    /// Each kind's client program identity, by [`kind_byte`].
    fn seeds(&self) -> &[[u8; 32]];
    fn verify(&self, statement: &[u8; 32], proof: &[u8]) -> Result<(), EpochError>;
}

/// The rejection of an aggregate that does not decode as a merge proof.
pub const AGGREGATE_DOES_NOT_DECODE: EpochError =
    EpochError::Input("the epoch's aggregate proof does not decode");
/// The rejection of an aggregate that does not prove the epoch's statement.
pub const AGGREGATE_REJECTED: EpochError =
    EpochError::Proof(VerifyError::Rejected("the epoch's aggregate proof does not verify"));
/// The rejection of an aggregate verified under switches other than the key's (never in a build
/// that pins them).
pub const AGGREGATE_SWITCHES: EpochError =
    EpochError::Proof(VerifyError::Rejected("the aggregate verifier's switches are not pinned"));
/// The rejection of an epoch without transactions that has an aggregate.
pub const AGGREGATE_UNEXPECTED: EpochError =
    EpochError::Input("an aggregate proof for an epoch without transactions");
/// The rejection of a key that is not one.
pub const BAD_AGG_KEY: EpochError = EpochError::Input("the aggregate verification key is not one");

/// The epoch aggregate's verifier: leanvm-bake's `turbo-agg-verifier` with its key.
pub struct LeanVmAggVerifier {
    pub key: AggKey,
}

impl LeanVmAggVerifier {
    /// The verifier of the key `key_txt` with its programs' prepared words, in the deferred
    /// claim's order (leaf, merge, then each client kind's). Pins the verifier's switches.
    pub fn from_parts(
        key_txt: &str,
        programs: &[&'static [u64]],
    ) -> Result<LeanVmAggVerifier, EpochError> {
        let key = AggKey::from_parts(key_txt, programs).map_err(|_| BAD_AGG_KEY)?;
        if key.seeds().len() != 2 {
            return Err(BAD_AGG_KEY);
        }
        Ok(LeanVmAggVerifier { key })
    }

    /// [`Self::from_parts`] for a guest's compiled-in key, whose prepared programs a host has
    /// checked (`turbo_agg_verifier::AggKey::from_parts_trusted`).
    pub fn from_parts_trusted(
        key_txt: &str,
        programs: &[&'static [u64]],
    ) -> Result<LeanVmAggVerifier, EpochError> {
        let key = AggKey::from_parts_trusted(key_txt, programs).map_err(|_| BAD_AGG_KEY)?;
        if key.seeds().len() != 2 {
            return Err(BAD_AGG_KEY);
        }
        Ok(LeanVmAggVerifier { key })
    }

    /// The verifier of a key directory (`key.txt`, `<program>.prep`), for native hosts.
    pub fn from_dir(dir: &std::path::Path) -> Result<LeanVmAggVerifier, EpochError> {
        let key = turbo_agg_verifier::key_from_dir(dir).map_err(|_| BAD_AGG_KEY)?;
        if key.seeds().len() != 2 {
            return Err(BAD_AGG_KEY);
        }
        Ok(LeanVmAggVerifier { key })
    }
}

/// The route's error for a refused aggregate.
pub fn agg_error(e: &AggError) -> EpochError {
    match e {
        AggError::Decode(_) | AggError::NotMerge | AggError::SideRecords | AggError::Opening => {
            AGGREGATE_DOES_NOT_DECODE
        }
        AggError::FlagsNotPinned => AGGREGATE_SWITCHES,
        AggError::Key(_) | AggError::KeyFlags => BAD_AGG_KEY,
        AggError::Rejected(_) => AGGREGATE_REJECTED,
    }
}

impl AggregateVerifier for LeanVmAggVerifier {
    fn seeds(&self) -> &[[u8; 32]] {
        self.key.seeds()
    }

    fn verify(&self, statement: &[u8; 32], proof: &[u8]) -> Result<(), EpochError> {
        self.key.verify(proof, statement).map_err(|e| agg_error(&e))
    }
}

/// The route of the epoch aggregate, with its verifier.
pub struct LeanVmAggEpoch<V = LeanVmAggVerifier> {
    pub verifier: V,
}

impl<V: AggregateVerifier> Route for LeanVmAggEpoch<V> {
    const TX_FRAMES: usize = 1;
    /// The transaction's kernel public inputs, a frame of words ([`decode_field_words`]: the
    /// fields' 32 big-endian bytes each, read as little-endian words).
    type Tx<'a> = &'a [u64];
    /// The epoch's aggregate proof (`AggregateProof::to_bytes`), empty for an epoch without
    /// transactions.
    type Tail<'a> = &'a [u8];
    type Reduced = TxStatement;

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<&'a [u64], EpochError> {
        frames.words().ok_or(MISSING)
    }

    fn read_tail<'a>(frames: &mut impl Frames<'a>) -> Result<&'a [u8], EpochError> {
        frames.bytes().ok_or(MISSING)
    }

    fn reduce<A: Advisor>(
        &self,
        tx: &&[u64],
        kind: TxKind,
        _advisor: &A,
    ) -> Result<(Vec<Fr>, TxStatement), EpochError> {
        let fields = decode_field_words(tx)?;
        if fields.len() != kind.kernel_length() {
            return Err(EpochError::Input("kernel public inputs of the wrong length"));
        }
        // The digest of the frame's words, which decode_field_words has checked are canonical.
        let statement =
            TxStatement { kind: kind_byte(kind), digest: statement_digest_of_words(kind, tx)? };
        Ok((tx_base_output(kind, fields)?, statement))
    }

    fn finish<A: Advisor>(
        &self,
        reduced: Vec<TxStatement>,
        tail: &&[u8],
        _pairing: &dyn KzgPairingCheck,
        _advisor: &A,
    ) -> Result<(), EpochError> {
        if reduced.is_empty() {
            return if tail.is_empty() { Ok(()) } else { Err(AGGREGATE_UNEXPECTED) };
        }
        let statement = epoch_statement(self.verifier.seeds(), &reduced)
            .ok_or(EpochError::Input("a transaction kind without a client program"))?;
        self.verifier.verify(&statement, tail)
    }
}

/// The aggregate route in TxStatement v3 mode (leanvm-bake `docs/vm-rev4/E-interface.md` §3b): a
/// transaction's frame is its v3 wire statement; [`Route::reduce`] checks every decode rule,
/// computes `D = digest_v3` and the kernel public inputs the statement says
/// ([`stmt_v3::to_kernel`], with the route's `vk_tree_root`), and returns that kernel's tx base
/// output. [`Route::finish`] is [`LeanVmAggEpoch`]'s: the epoch statement over `(kind, D)` and one
/// aggregate. The client programs that would publish v3 `D`s are the rev-4 VM's (not the
/// epoch-72 stand-ins, which publish v1 `D`s): this mode is tested with mock aggregates.
///
/// [`stmt_v3::to_kernel`]: crate::stmt_v3::to_kernel
pub struct LeanVmAggEpochV3<V = LeanVmAggVerifier> {
    pub verifier: V,
    /// The kernel's `vk_tree_root`: the route's constant (v3 does not carry it).
    pub vk_tree_root: Fr,
}

/// The rejection of a v3 statement that does not decode, or that no kernel of the
/// transaction's kind says.
pub const STATEMENT_V3_REFUSED: EpochError =
    EpochError::Input("a transaction's v3 statement is refused");

impl<V: AggregateVerifier> Route for LeanVmAggEpochV3<V> {
    const TX_FRAMES: usize = 1;
    /// The transaction's v3 wire statement.
    type Tx<'a> = &'a [u8];
    type Tail<'a> = &'a [u8];
    type Reduced = TxStatement;

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<&'a [u8], EpochError> {
        frames.bytes().ok_or(MISSING)
    }

    fn read_tail<'a>(frames: &mut impl Frames<'a>) -> Result<&'a [u8], EpochError> {
        frames.bytes().ok_or(MISSING)
    }

    fn reduce<A: Advisor>(
        &self,
        tx: &&[u8],
        kind: TxKind,
        _advisor: &A,
    ) -> Result<(Vec<Fr>, TxStatement), EpochError> {
        let (kernel, digest) = crate::stmt_v3::reduce_v3(kind, tx, self.vk_tree_root)
            .map_err(|_| STATEMENT_V3_REFUSED)?;
        Ok((tx_base_output(kind, kernel)?, TxStatement { kind: kind_byte(kind), digest }))
    }

    fn finish<A: Advisor>(
        &self,
        reduced: Vec<TxStatement>,
        tail: &&[u8],
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<(), EpochError> {
        LeanVmAggEpoch { verifier: &self.verifier }.finish(reduced, tail, pairing, advisor)
    }
}

/// The aggregate route over the REAL client programs, which prove TxStatement v1a
/// ([`crate::stmt_v1a`]): gen.py's pq1-fr transfers, the programs `PXE.proveTx` proves today. They
/// are several client programs, one per circuit shape, not one per kind. So a transaction names its
/// program: the epoch statement chains `(seed_program, D)`, and the aggregate proves that this
/// program's proof published `D`.
///
/// Frames: the program index (one byte) followed by the v1a wire statement; then the anchor block
/// header (23 fields, as words). [`Route::reduce`] checks every v1a decode rule, checks that the
/// header opens the statement's anchor hash and that the kernel id is `vk_tree_root`, and returns the
/// tx base output of the kernel the statement says. [`Route::finish`] is [`LeanVmAggEpoch`]'s.
pub struct LeanVmAggEpochV1a<V = LeanVmAggVerifier> {
    pub verifier: V,
    pub vk_tree_root: Fr,
}

/// The rejection of a v1a statement that does not decode, or that does not match its anchor
/// header or the route's `vk_tree_root`.
pub const STATEMENT_V1A_REFUSED: EpochError =
    EpochError::Input("a transaction's v1a statement is refused");
/// The rejection of a transaction that names no client program of the key.
pub const UNKNOWN_CLIENT_PROGRAM: EpochError =
    EpochError::Input("a transaction names no client program of the aggregate's key");

impl<V: AggregateVerifier> Route for LeanVmAggEpochV1a<V> {
    const TX_FRAMES: usize = 2;
    /// `(program index || v1a statement, anchor header words)`.
    type Tx<'a> = (&'a [u8], &'a [u64]);
    type Tail<'a> = &'a [u8];
    type Reduced = TxStatement;

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<(&'a [u8], &'a [u64]), EpochError> {
        Ok((frames.bytes().ok_or(MISSING)?, frames.words().ok_or(MISSING)?))
    }

    fn read_tail<'a>(frames: &mut impl Frames<'a>) -> Result<&'a [u8], EpochError> {
        frames.bytes().ok_or(MISSING)
    }

    fn reduce<A: Advisor>(
        &self,
        tx: &(&[u8], &[u64]),
        kind: TxKind,
        _advisor: &A,
    ) -> Result<(Vec<Fr>, TxStatement), EpochError> {
        let (program, statement) = tx.0.split_first().ok_or(MISSING)?;
        if usize::from(*program) >= self.verifier.seeds().len() {
            return Err(UNKNOWN_CLIENT_PROGRAM);
        }
        let header = decode_field_words(tx.1)?;
        let (kernel, digest) =
            crate::stmt_v1a::reduce_v1a(kind, statement, &header, self.vk_tree_root)
                .map_err(|_| STATEMENT_V1A_REFUSED)?;
        Ok((tx_base_output(kind, kernel)?, TxStatement { kind: *program, digest }))
    }

    fn finish<A: Advisor>(
        &self,
        reduced: Vec<TxStatement>,
        tail: &&[u8],
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<(), EpochError> {
        LeanVmAggEpoch { verifier: &self.verifier }.finish(reduced, tail, pairing, advisor)
    }
}

impl LeanVmAggVerifier {
    /// The verifier of a key directory whose library has any number of client programs (the
    /// real-client route, [`LeanVmAggEpochV1a`]); [`Self::from_dir`] requires the two kinds'.
    pub fn from_dir_any(dir: &std::path::Path) -> Result<LeanVmAggVerifier, EpochError> {
        let key = turbo_agg_verifier::key_from_dir(dir).map_err(|_| BAD_AGG_KEY)?;
        if key.seeds().is_empty() || key.seeds().len() > 255 {
            return Err(BAD_AGG_KEY);
        }
        Ok(LeanVmAggVerifier { key })
    }

    /// [`Self::from_parts_trusted`] for any number of client programs.
    pub fn from_parts_trusted_any(
        key_txt: &str,
        programs: &[&'static [u64]],
    ) -> Result<LeanVmAggVerifier, EpochError> {
        let key = AggKey::from_parts_trusted(key_txt, programs).map_err(|_| BAD_AGG_KEY)?;
        if key.seeds().is_empty() || key.seeds().len() > 255 {
            return Err(BAD_AGG_KEY);
        }
        Ok(LeanVmAggVerifier { key })
    }
}

impl<V: AggregateVerifier> AggregateVerifier for &V {
    fn seeds(&self) -> &[[u8; 32]] {
        (**self).seeds()
    }

    fn verify(&self, statement: &[u8; 32], proof: &[u8]) -> Result<(), EpochError> {
        (**self).verify(statement, proof)
    }
}

/// A stand-in for the aggregate's verifier, for tests: an "aggregate" of a statement is the
/// statement itself; the seeds are fixed.
#[derive(Clone, Copy, Default, Debug)]
pub struct MockAggregateVerifier;

/// [`MockAggregateVerifier`]'s seeds.
pub const MOCK_SEEDS: [[u8; 32]; 2] = [[0xA0; 32], [0xA1; 32]];

impl MockAggregateVerifier {
    pub fn prove(txs: &[TxStatement]) -> Vec<u8> {
        epoch_statement(&MOCK_SEEDS, txs).unwrap().to_vec()
    }
}

impl AggregateVerifier for MockAggregateVerifier {
    fn seeds(&self) -> &[[u8; 32]] {
        &MOCK_SEEDS
    }

    fn verify(&self, statement: &[u8; 32], proof: &[u8]) -> Result<(), EpochError> {
        if proof.len() != 32 {
            return Err(AGGREGATE_DOES_NOT_DECODE);
        }
        if proof != statement {
            return Err(AGGREGATE_REJECTED);
        }
        Ok(())
    }
}

/// The `(kind, D)` of a transaction of `kind` with kernel public inputs `fields`.
pub fn tx_statement(kind: TxKind, fields: &[Fr]) -> TxStatement {
    TxStatement { kind: kind_byte(kind), digest: statement_digest(kind, fields) }
}

#[cfg(test)]
mod tests {
    use aztec_chonk::host::ArkworksPairing;
    use aztec_crypto::advice::InPlace;

    use super::*;
    use crate::encode_field_words;

    fn kernel(kind: TxKind, seed: u64) -> Vec<Fr> {
        (0..kind.kernel_length() as u64).map(|i| Fr::from_u64(seed * 1_000_003 + i)).collect()
    }

    fn epoch(txs: &[(TxKind, Vec<Fr>)], proof: &[u8]) -> Result<(), EpochError> {
        let route = LeanVmAggEpoch { verifier: MockAggregateVerifier };
        let mut reduced = Vec::new();
        for (kind, fields) in txs {
            let words = encode_field_words(fields);
            let (output, statement) = route.reduce(&words.as_slice(), *kind, &InPlace)?;
            assert_eq!(output, tx_base_output(*kind, fields.clone()).unwrap());
            reduced.push(statement);
        }
        route.finish(reduced, &proof, &ArkworksPairing::new(), &InPlace)
    }

    #[test]
    fn the_aggregate_of_the_epochs_statements_is_accepted_and_nothing_else() {
        let txs: Vec<(TxKind, Vec<Fr>)> = (0..4)
            .map(|i| {
                let kind = if i % 2 == 0 { TxKind::Private } else { TxKind::Public };
                (kind, kernel(kind, i))
            })
            .collect();
        let statements: Vec<TxStatement> = txs.iter().map(|(k, f)| tx_statement(*k, f)).collect();
        let proof = MockAggregateVerifier::prove(&statements);
        assert_eq!(epoch(&txs, &proof), Ok(()));
        // A kernel changed.
        let mut changed = txs.clone();
        changed[2].1[5] += Fr::ONE;
        assert_eq!(epoch(&changed, &proof), Err(AGGREGATE_REJECTED));
        // Two transactions swapped.
        let mut swapped = txs.clone();
        swapped.swap(0, 2);
        assert_eq!(epoch(&swapped, &proof), Err(AGGREGATE_REJECTED));
        // One dropped, one added.
        assert_eq!(epoch(&txs[..3], &proof), Err(AGGREGATE_REJECTED));
        let mut added = txs.clone();
        added.push((TxKind::Private, kernel(TxKind::Private, 9)));
        assert_eq!(epoch(&added, &proof), Err(AGGREGATE_REJECTED));
        // A truncated aggregate.
        assert_eq!(epoch(&txs, &proof[..31]), Err(AGGREGATE_DOES_NOT_DECODE));
        // No transactions: no aggregate.
        assert_eq!(epoch(&[], &[]), Ok(()));
        assert_eq!(epoch(&[], &proof), Err(AGGREGATE_UNEXPECTED));
    }

    /// The statement's kind is the transaction's: the same kernel under the other kind's seed
    /// gives another chain.
    #[test]
    fn the_kind_enters_the_statement() {
        let d = [7u8; 32];
        let a = epoch_statement(&MOCK_SEEDS, &[TxStatement { kind: 0, digest: d }]);
        let b = epoch_statement(&MOCK_SEEDS, &[TxStatement { kind: 1, digest: d }]);
        assert_ne!(a, b);
        assert_eq!(epoch_statement(&MOCK_SEEDS, &[TxStatement { kind: 2, digest: d }]), None);
    }
}
