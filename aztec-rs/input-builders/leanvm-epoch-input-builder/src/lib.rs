//! The host's side of the leanvm-epoch program: reading an epoch program's input file into its
//! frames ([`read_frames`]), the transactions' kernel public inputs a chonk-epoch input's Chonk
//! proofs bind ([`kernel_public_inputs`]), and the leanvm-epoch input made from a chonk-epoch
//! input by putting each transaction's kernel public inputs and leanVM proof in place of its
//! Chonk proof and TripleIPA advice ([`transcode`]).
//!
//! Everything but the route's frames is the same in the two inputs: the epoch frame, the trees'
//! witness, the blocks, the class log hints, the simulations and the checkpoint ends. The kernel
//! outputs the two routes reduce the transactions to are the same, so the epoch's digest is.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use aztec_crypto::Fr;
use aztec_crypto::advice::InPlace;
use aztec_epoch::Route;
use aztec_epoch::input::{Frame, Input};
use aztec_epoch::kernel::TxKind;
use aztec_epoch_chonk::{ChonkEpoch, ChonkTx};

/// The frames of an epoch program's input file (`input_builder_common::write_input`'s layout):
/// a frame whose length is whole words is read as words, any other as bytes. The route's frames
/// are read as bytes whatever their type ([`Frame::to_bytes`]).
pub fn parse_frames(file: &[u8]) -> Result<Vec<Frame>> {
    let mut frames = Vec::new();
    let mut rest = file;
    while !rest.is_empty() {
        let (length, tail) = rest.split_first_chunk::<8>().context("a truncated frame length")?;
        let length = usize::try_from(u64::from_le_bytes(*length)).context("a frame too long")?;
        let padded = length.next_multiple_of(8);
        let body = tail.get(..padded).context("a truncated frame")?;
        let bytes = &body[..length];
        frames.push(if length % 8 == 0 {
            Frame::Words(
                bytes.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect(),
            )
        } else {
            Frame::Bytes(bytes.to_vec())
        });
        rest = &tail[padded..];
    }
    Ok(frames)
}

/// [`parse_frames`] of the file at `path`.
pub fn read_frames(path: &Path) -> Result<Vec<Frame>> {
    parse_frames(&input_builder_common::read(path)?)
}

/// The input file's bytes of `frames`.
pub fn frames_bytes(frames: &[Frame]) -> Vec<Vec<u8>> {
    frames.iter().map(Frame::to_bytes).collect()
}

/// One transaction of an epoch, in order: its kind and its kernel's public inputs (the hiding
/// kernel's, without the tx hash and the anchor block header's hash the tx base adds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelTx {
    /// The block it is in.
    pub block_number: u32,
    pub kind: TxKind,
    pub public_inputs: Vec<Fr>,
    /// The tx hash ([`aztec_epoch::kernel::compute_tx_hash`]).
    pub tx_hash: Fr,
}

/// The transactions of a chonk-epoch input, each with the kernel public inputs its Chonk proof
/// binds: each proof is reduced as [`ChonkEpoch`]'s `reduce` does (no pairing or IPA check: run
/// the input to check those).
pub fn kernel_public_inputs(input: &Input) -> Result<Vec<KernelTx>> {
    let route = ChonkEpoch::compiled_in().map_err(|e| anyhow!("a hiding kernel's VK: {e:?}"))?;
    let mut txs = Vec::new();
    for (block, tx) in input.txs() {
        let kind = if tx.simulation.is_some() { TxKind::Public } else { TxKind::Private };
        let [proof, advice] = tx.route.as_slice() else {
            bail!("a transaction without the chonk route's two frames");
        };
        let (proof, advice) = (proof.to_bytes(), advice.to_bytes());
        let (mut output, _) = route
            .reduce(&ChonkTx { proof: &proof, advice: &advice }, kind, &InPlace)
            .map_err(|e| anyhow!("transaction {}: {e:?}", txs.len()))?;
        let _anchor = output.pop();
        let tx_hash = output.pop().context("an empty kernel output")?;
        txs.push(KernelTx {
            block_number: block.global_variables.block_number,
            kind,
            public_inputs: output,
            tx_hash,
        });
    }
    Ok(txs)
}

/// The kernel public inputs as the leanvm-epoch route's first frame holds them: each field as 32
/// big-endian bytes.
pub fn fields_bytes(fields: &[Fr]) -> Vec<u8> {
    fields.iter().flat_map(Fr::to_be_bytes).collect()
}

/// The leanvm-epoch input of a chonk-epoch `input`: each transaction's two route frames replaced
/// by the two `route_frames` gives it (in order, from its index and its [`KernelTx`]), and the
/// tail by `tail`.
pub fn transcode(
    input: &Input,
    txs: &[KernelTx],
    mut route_frames: impl FnMut(usize, &KernelTx) -> Result<[Vec<u8>; 2]>,
    tail: Vec<Frame>,
) -> Result<Input> {
    transcode_frames(input, txs, |i, tx| Ok(route_frames(i, tx)?.map(Frame::Bytes).to_vec()), tail)
}

/// [`transcode`] for any number of route frames per transaction (the leanvm-agg-epoch input: one,
/// the kernel public inputs).
pub fn transcode_frames(
    input: &Input,
    txs: &[KernelTx],
    mut route_frames: impl FnMut(usize, &KernelTx) -> Result<Vec<Frame>>,
    tail: Vec<Frame>,
) -> Result<Input> {
    let mut out = input.clone();
    let mut i = 0;
    for checkpoint in &mut out.checkpoints {
        for block in &mut checkpoint.blocks {
            for tx in &mut block.txs {
                let kernel = txs.get(i).context("fewer kernels than transactions")?;
                tx.route = route_frames(i, kernel)?;
                i += 1;
            }
        }
    }
    if i != txs.len() {
        bail!("{} kernels for {i} transactions", txs.len());
    }
    out.tail = tail;
    Ok(out)
}

/// The leanvm-agg-epoch input of a chonk-epoch `input`: each transaction's route frames replaced
/// by its kernel public inputs alone (a frame of words: `aztec_epoch_leanvm::encode_field_words`),
/// and the tail by the epoch's aggregate proof.
pub fn agg_transcode(input: &Input, txs: &[KernelTx], aggregate: Vec<u8>) -> Result<Input> {
    transcode_frames(
        input,
        txs,
        |_, tx| Ok(vec![Frame::Words(aztec_epoch_leanvm::encode_field_words(&tx.public_inputs))]),
        vec![Frame::Bytes(aggregate)],
    )
}

/// The kind's name in file names: `private` or `public`.
pub fn kind_name(kind: TxKind) -> &'static str {
    match kind {
        TxKind::Private => "private",
        TxKind::Public => "public",
    }
}
