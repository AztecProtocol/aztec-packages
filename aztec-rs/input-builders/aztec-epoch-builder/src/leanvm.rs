//! The leanVM aggregate host route ([`HostLeanVmAgg`]): the builder of a `leanvm-agg-epoch` input
//! from the node's blocks directly, with no Chonk proof anywhere.
//!
//! A transaction carries no proof the builder checks. It carries what the route reduces: for the
//! real-client route ([`LeanVmAggEpochV1a`]) its client program's index in the aggregate's key, its
//! TxStatement v1a and its anchor block header ([`V1aTx`]); for the epoch-72 stand-in route
//! ([`LeanVmAggEpoch`]) its kernel public inputs ([`standin_payload`]). The client proofs themselves
//! go to the prover node's aggregator (leanvm-bake `leanvm-aggregator`, the prover node's
//! `LeanVmAggregator`), whose one aggregate proof of the epoch comes in at the finish
//! ([`crate::builder::EpochBuilder::finish_with`]) and is the input's tail.
//!
//! [`HostRoute::prepare`] runs the route's own [`Route::read_tx`] and [`Route::reduce`] over the
//! frames the payload makes, so the kernel the builder steps with is the one the program derives
//! (the v1a map of [`aztec_epoch_leanvm::stmt_v1a::to_kernel`]), and the builder's digest is the one
//! the guest commits.
//!
//! **The payload** is [`TxInput::proof`]'s bytes for these routes:
//!
//! ```text
//! v1a:      "LVA1" || program (u8) || 3 zero bytes || u32le(len) || statement (len bytes)
//!                  || u32le(n) || n anchor header fields, 32 big-endian bytes each (n = 23)
//! stand-in: "LVS1" || 4 zero bytes || the kernel public inputs, 32 big-endian bytes each
//! ```

use std::time::Instant;

use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::Fr;
use aztec_crypto::advice::InPlace;
use aztec_epoch::input::{Frame, FrameReader};
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{Epoch, EpochError, Route};
use aztec_epoch_leanvm::agg::{
    AggregateVerifier, LeanVmAggEpoch, LeanVmAggEpochV1a, LeanVmAggVerifier, TxStatement,
};
use aztec_epoch_leanvm::encode_field_words;

use crate::file::FileFrames;
use crate::inputs::{CalldataEntry, TxInput};
use crate::route::{HostFinish, HostRoute};

/// The v1a payload's magic.
pub const V1A_MAGIC: [u8; 4] = *b"LVA1";
/// The stand-in payload's magic.
pub const STANDIN_MAGIC: [u8; 4] = *b"LVS1";
/// The number of fields of Turbo's anchor block header.
pub const ANCHOR_HEADER_FIELDS: usize = 23;

/// The rejection of a payload that does not decode.
pub const PAYLOAD_REFUSED: EpochError =
    EpochError::Input("a transaction's leanVM payload does not decode");

/// A leanVM aggregate route the builder can build for: how a payload makes its frames, and how the
/// aggregate is its tail.
pub trait AggRoute: Route + Sync
where
    Self::Reduced: Send + Sync,
{
    /// The route's frames of a transaction's payload ([`Route::TX_FRAMES`] of them).
    fn payload_frames(payload: &[u8]) -> Result<Vec<Frame>, String>;
    /// The route's tail of the epoch's aggregate proof bytes.
    fn tail(aggregate: &[u8]) -> Self::Tail<'_>;
}

impl<V: AggregateVerifier + Sync> AggRoute for LeanVmAggEpoch<V> {
    fn payload_frames(payload: &[u8]) -> Result<Vec<Frame>, String> {
        let fields = decode_standin(payload)?;
        Ok(vec![Frame::Words(encode_field_words(&fields))])
    }

    fn tail(aggregate: &[u8]) -> &[u8] {
        aggregate
    }
}

impl<V: AggregateVerifier + Sync> AggRoute for LeanVmAggEpochV1a<V> {
    fn payload_frames(payload: &[u8]) -> Result<Vec<Frame>, String> {
        Ok(V1aTx::decode(payload)?.frames())
    }

    fn tail(aggregate: &[u8]) -> &[u8] {
        aggregate
    }
}

/// The host route of a leanVM aggregate route `R`: [`HostRoute::prepare`] is the route's reduce of
/// the payload's frames, and the finish verifies the epoch's aggregate (its finish input) with the
/// route's verifier and writes it as the tail.
pub struct HostLeanVmAgg<R> {
    pub route: R,
}

/// The real-client route's host route.
pub type HostLeanVmAggV1a<V = LeanVmAggVerifier> = HostLeanVmAgg<LeanVmAggEpochV1a<V>>;
/// The epoch-72 stand-in route's host route.
pub type HostLeanVmAggStandIn<V = LeanVmAggVerifier> = HostLeanVmAgg<LeanVmAggEpoch<V>>;

/// A prepared transaction of a leanVM aggregate route: its tx base output and its `(program, D)`.
#[derive(Clone, Debug)]
pub struct PreparedAgg {
    pub kernel: Vec<Fr>,
    pub statement: TxStatement,
}

impl<R> HostRoute for HostLeanVmAgg<R>
where
    R: AggRoute + Route<Reduced = TxStatement>,
{
    type Route = R;
    type Prepared = PreparedAgg;
    /// The epoch's aggregate proof (empty for an epoch without transactions).
    type FinishInput = [u8];
    const PROOF: &'static str = "a leanVM statement";

    fn route(&self) -> &R {
        &self.route
    }

    fn prepare(&self, tx: &TxInput) -> Result<PreparedAgg, EpochError> {
        let frames = R::payload_frames(&tx.proof).map_err(|_| PAYLOAD_REFUSED)?;
        let mut reader = FrameReader::new(&frames);
        let read = R::read_tx(&mut reader)?;
        let (kernel, statement) = self.route.reduce(&read, tx.kind, &InPlace)?;
        Ok(PreparedAgg { kernel, statement })
    }

    fn kernel(prepared: &PreparedAgg) -> &[Fr] {
        &prepared.kernel
    }

    fn reduced(prepared: &PreparedAgg) -> TxStatement {
        prepared.statement
    }

    fn tx_frames(&self, tx: &TxInput, _: &PreparedAgg) -> Result<Vec<Frame>, String> {
        R::payload_frames(&tx.proof)
    }

    fn finish(&self, epoch: Epoch<'_, R>, aggregate: &[u8]) -> Result<HostFinish, String> {
        let started = Instant::now();
        let outcome = epoch
            .finish(&R::tail(aggregate), &ArkworksPairing::new(), &InPlace)
            .map_err(|e| format!("{e:?}"))?;
        Ok(HostFinish {
            outcome,
            tail: vec![Frame::Bytes(aggregate.to_vec())],
            timings: vec![("the stepper's finish, with the aggregate's check", started.elapsed())],
            slopes: 0,
        })
    }

    fn preflight(&self, frames: &FileFrames) -> Result<[u8; 32], String> {
        aztec_epoch::run_frames(
            &mut frames.reader(),
            &self.route,
            &ArkworksPairing::new(),
            &InPlace,
        )
        .map_err(|e| format!("the program rejects the input: {e:?}"))
    }
}

impl<R> HostLeanVmAgg<R>
where
    R: AggRoute + Route<Reduced = TxStatement>,
{
    /// The `(program, D)` of each prepared transaction of `txs`, in order: the leaves the prover
    /// node's aggregator must aggregate, and the epoch statement's chain.
    pub fn statements(&self, txs: &[TxInput]) -> Result<Vec<TxStatement>, EpochError> {
        txs.iter().map(|tx| Ok(self.prepare(tx)?.statement)).collect()
    }
}

/// A transaction of the real-client route: its client program's index in the aggregate's key, its
/// TxStatement v1a (the bytes its client proof's public input `D` is the digest of) and its anchor
/// block header (Turbo's 23 fields; the node has it as the tx's anchor block header).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct V1aTx {
    pub program: u8,
    pub statement: Vec<u8>,
    pub anchor_header: Vec<Fr>,
}

fn take<'a>(rest: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    if rest.len() < n {
        return Err("a truncated leanVM payload".into());
    }
    let (head, tail) = rest.split_at(n);
    *rest = tail;
    Ok(head)
}

fn u32le(rest: &mut &[u8]) -> Result<usize, String> {
    Ok(u32::from_le_bytes(take(rest, 4)?.try_into().expect("4 bytes")) as usize)
}

fn be_fields(bytes: &[u8]) -> Result<Vec<Fr>, String> {
    let (chunks, rest) = bytes.as_chunks::<32>();
    if !rest.is_empty() {
        return Err("fields that are not 32 bytes each".into());
    }
    chunks
        .iter()
        .map(|c| {
            Fr::from_be_bytes_canonical(c).ok_or_else(|| "a field that is not canonical".into())
        })
        .collect()
}

impl V1aTx {
    /// The payload ([`TxInput::proof`]) of the transaction.
    pub fn payload(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.statement.len() + 32 * self.anchor_header.len());
        out.extend_from_slice(&V1A_MAGIC);
        out.extend_from_slice(&[self.program, 0, 0, 0]);
        out.extend_from_slice(&(self.statement.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.statement);
        out.extend_from_slice(&(self.anchor_header.len() as u32).to_le_bytes());
        for field in &self.anchor_header {
            out.extend_from_slice(&field.to_be_bytes());
        }
        out
    }

    /// The transaction of a payload: the magic, the zero bytes, the lengths and canonical header
    /// fields are checked; the statement is the route's to check.
    pub fn decode(payload: &[u8]) -> Result<V1aTx, String> {
        let mut rest = payload;
        if take(&mut rest, 4)? != V1A_MAGIC {
            return Err("not a v1a leanVM payload".into());
        }
        let head = take(&mut rest, 4)?;
        if head[1..] != [0, 0, 0] {
            return Err("a v1a payload's reserved bytes are not zero".into());
        }
        let len = u32le(&mut rest)?;
        let statement = take(&mut rest, len)?.to_vec();
        let n = u32le(&mut rest)?;
        if n != ANCHOR_HEADER_FIELDS {
            return Err(format!("an anchor header of {n} fields, not {ANCHOR_HEADER_FIELDS}"));
        }
        let anchor_header = be_fields(take(&mut rest, 32 * n)?)?;
        if !rest.is_empty() {
            return Err("bytes after a v1a payload".into());
        }
        Ok(V1aTx { program: head[0], statement, anchor_header })
    }

    /// The route's two frames: the program index followed by the statement, then the anchor
    /// header as words.
    pub fn frames(&self) -> Vec<Frame> {
        let mut first = Vec::with_capacity(1 + self.statement.len());
        first.push(self.program);
        first.extend_from_slice(&self.statement);
        vec![Frame::Bytes(first), Frame::Words(encode_field_words(&self.anchor_header))]
    }

    /// The builder's transaction: private-only (v1a's shape 0 is), no public calls, no class log.
    pub fn tx_input(&self) -> TxInput {
        TxInput {
            kind: TxKind::Private,
            proof: self.payload(),
            calldata: Vec::<CalldataEntry>::new(),
            contract_class_log: None,
        }
    }
}

/// The stand-in route's payload of a transaction's kernel public inputs.
pub fn standin_payload(kernel_public_inputs: &[Fr]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + 32 * kernel_public_inputs.len());
    out.extend_from_slice(&STANDIN_MAGIC);
    out.extend_from_slice(&[0; 4]);
    for field in kernel_public_inputs {
        out.extend_from_slice(&field.to_be_bytes());
    }
    out
}

/// The kernel public inputs of a stand-in payload.
pub fn decode_standin(payload: &[u8]) -> Result<Vec<Fr>, String> {
    let mut rest = payload;
    if take(&mut rest, 4)? != STANDIN_MAGIC || take(&mut rest, 4)? != [0; 4] {
        return Err("not a stand-in leanVM payload".into());
    }
    be_fields(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_v1a_payload_round_trips_and_a_bad_one_is_refused() {
        let tx = V1aTx {
            program: 3,
            statement: vec![7; 48],
            anchor_header: (0..23).map(Fr::from_u64).collect(),
        };
        let payload = tx.payload();
        assert_eq!(V1aTx::decode(&payload), Ok(tx.clone()));
        assert!(V1aTx::decode(&payload[..payload.len() - 1]).is_err());
        let mut extra = payload.clone();
        extra.push(0);
        assert!(V1aTx::decode(&extra).is_err());
        let mut reserved = payload.clone();
        reserved[6] = 1;
        assert!(V1aTx::decode(&reserved).is_err());
        let mut magic = payload.clone();
        magic[0] = b'X';
        assert!(V1aTx::decode(&magic).is_err());
        let mut short = tx.clone();
        short.anchor_header.pop();
        assert!(V1aTx::decode(&short.payload()).is_err());
        let mut big = payload.clone();
        let at = payload.len() - 32;
        big[at..].fill(0xff);
        assert!(V1aTx::decode(&big).is_err(), "a non-canonical header field");
        let frames = tx.frames();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].to_bytes()[0], 3);
    }

    #[test]
    fn a_standin_payload_round_trips() {
        let fields: Vec<Fr> = (0..10).map(|i| Fr::from_u64(i * 99)).collect();
        assert_eq!(decode_standin(&standin_payload(&fields)), Ok(fields));
        assert!(decode_standin(b"LVA1\0\0\0\0").is_err());
    }
}
