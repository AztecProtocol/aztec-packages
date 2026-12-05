//! The requests' conversion into the library's inputs. The wire types hold what the node's
//! objects hold; this derives nothing beyond reshaping: field elements are checked canonical,
//! small integers widened, and a transaction's public inputs and proof joined into the Chonk proof
//! file's layout. Every error names the field.

use aztec_core::fixed_vec::FixedVec;
use aztec_core::types::{
    AppendOnlyTreeSnapshot, GasFees, GlobalVariables, ProtocolContracts, TreeSnapshots,
};
use aztec_crypto::Fr;
use aztec_epoch::checkpoint::CheckpointHeader;
use aztec_epoch::header::BlockHeader;
use aztec_epoch::input::{Constants, Hints};
use aztec_epoch::kernel::TxKind;
use aztec_epoch_builder::inputs::{
    BlockInput, CalldataEntry, CheckpointInput, EpochStart, TxInput,
};

use crate::wire;

type Result<T> = std::result::Result<T, String>;

fn fr(value: &wire::Fr, what: &str) -> Result<Fr> {
    Fr::from_be_bytes_canonical(&value.0)
        .ok_or_else(|| format!("{what}: not a canonical field element"))
}

fn frs(values: &[wire::Fr], what: &str) -> Result<Vec<Fr>> {
    values.iter().enumerate().map(|(i, v)| fr(v, &format!("{what}[{i}]"))).collect()
}

fn gas(value: &wire::Fr, what: &str) -> Result<u128> {
    fr(value, what)?.to_u128().ok_or_else(|| format!("{what}: does not fit 128 bits"))
}

fn snapshot(s: &wire::TreeSnapshot, what: &str) -> Result<AppendOnlyTreeSnapshot> {
    Ok(AppendOnlyTreeSnapshot {
        root: fr(&s.root, &format!("{what}.root"))?,
        next_available_leaf_index: s.next_available_leaf_index,
    })
}

fn gas_fees(g: &wire::GasFees, what: &str) -> Result<GasFees> {
    Ok(GasFees {
        fee_per_da_gas: gas(&g.fee_per_da_gas, &format!("{what}.feePerDaGas"))?,
        fee_per_l2_gas: gas(&g.fee_per_l2_gas, &format!("{what}.feePerL2Gas"))?,
    })
}

/// The library's block header from the wire's; `what` names it in errors.
pub fn block_header(h: &wire::BlockHeader, what: &str) -> Result<BlockHeader> {
    let state = &h.state;
    let g = &h.global_variables;
    Ok(BlockHeader {
        last_archive: snapshot(&h.last_archive, &format!("{what}.lastArchive"))?,
        state: TreeSnapshots {
            l1_to_l2_message_tree: snapshot(
                &state.l1_to_l2_message_tree,
                &format!("{what}.state.l1ToL2MessageTree"),
            )?,
            note_hash_tree: snapshot(
                &state.partial.note_hash_tree,
                &format!("{what}.state.partial.noteHashTree"),
            )?,
            nullifier_tree: snapshot(
                &state.partial.nullifier_tree,
                &format!("{what}.state.partial.nullifierTree"),
            )?,
            public_data_tree: snapshot(
                &state.partial.public_data_tree,
                &format!("{what}.state.partial.publicDataTree"),
            )?,
        },
        sponge_blob_hash: fr(&h.sponge_blob_hash, &format!("{what}.spongeBlobHash"))?,
        tx_effects_tree_root: fr(&h.tx_effects_tree_root, &format!("{what}.txEffectsTreeRoot"))?,
        global_variables: GlobalVariables {
            chain_id: fr(&g.chain_id, &format!("{what}.globalVariables.chainId"))?,
            version: fr(&g.version, &format!("{what}.globalVariables.version"))?,
            block_number: g.block_number,
            slot_number: Fr::from_u64(g.slot_number),
            timestamp: g.timestamp,
            coinbase: fr(&g.coinbase, &format!("{what}.globalVariables.coinbase"))?,
            fee_recipient: fr(&g.fee_recipient, &format!("{what}.globalVariables.feeRecipient"))?,
            gas_fees: gas_fees(&g.gas_fees, &format!("{what}.globalVariables.gasFees"))?,
        },
        total_fees: fr(&h.total_fees, &format!("{what}.totalFees"))?,
        total_mana_used: fr(&h.total_mana_used, &format!("{what}.totalManaUsed"))?,
    })
}

/// The library's checkpoint header from the wire's; `what` names it in errors.
pub fn checkpoint_header(h: &wire::CheckpointHeader, what: &str) -> Result<CheckpointHeader> {
    Ok(CheckpointHeader {
        last_archive_root: fr(&h.last_archive_root, &format!("{what}.lastArchiveRoot"))?,
        block_headers_hash: fr(&h.block_headers_hash, &format!("{what}.blockHeadersHash"))?,
        blobs_hash: fr(&h.blobs_hash, &format!("{what}.blobsHash"))?,
        inbox_rolling_hash: fr(&h.inbox_rolling_hash, &format!("{what}.inboxRollingHash"))?,
        epoch_out_hash: fr(&h.epoch_out_hash, &format!("{what}.epochOutHash"))?,
        slot_number: Fr::from_u64(h.slot_number),
        timestamp: h.timestamp,
        coinbase: fr(&h.coinbase, &format!("{what}.coinbase"))?,
        fee_recipient: fr(&h.fee_recipient, &format!("{what}.feeRecipient"))?,
        gas_fees: gas_fees(&h.gas_fees, &format!("{what}.gasFees"))?,
        total_mana_used: fr(&h.total_mana_used, &format!("{what}.totalManaUsed"))?,
        accumulated_fees: fr(&h.accumulated_fees, &format!("{what}.accumulatedFees"))?,
    })
}

/// The epoch's start from a `StartEpoch` request.
pub fn epoch_start(request: &wire::EpochBuilderStartEpoch) -> Result<EpochStart> {
    let c = &request.constants;
    let addresses = frs(&request.protocol_contracts, "protocolContracts")?;
    let count = addresses.len();
    let derived_addresses = FixedVec::from_vec(addresses).ok_or_else(|| {
        format!(
            "protocolContracts: {count} addresses, the protocol has {}",
            ProtocolContracts::default().derived_addresses.as_slice().len()
        )
    })?;
    Ok(EpochStart {
        constants: Constants {
            chain_id: fr(&c.chain_id, "constants.chainId")?,
            version: fr(&c.version, "constants.version")?,
            vk_tree_root: fr(&c.vk_tree_root, "constants.vkTreeRoot")?,
            protocol_contracts_hash: fr(
                &c.protocol_contracts_hash,
                "constants.protocolContractsHash",
            )?,
            prover_id: fr(&c.prover_id, "constants.proverId")?,
        },
        protocol_contracts: ProtocolContracts { derived_addresses },
        previous_block: block_header(&request.previous_block, "previousBlock")?,
        hints: Hints {
            previous_archive_root: fr(&request.previous_archive_root, "previousArchiveRoot")?,
            previous_inbox_rolling_hash: fr(
                &request.previous_inbox_rolling_hash,
                "previousInboxRollingHash",
            )?,
        },
    })
}

/// The library's transaction input from the wire's; `what` names it in errors. The Chonk proof
/// is the public inputs followed by the proof, 32-byte big-endian fields, and the public inputs
/// must be as many as the kind's kernel output has.
pub fn tx(t: &wire::Tx, what: &str) -> Result<TxInput> {
    let kind = if t.is_public { TxKind::Public } else { TxKind::Private };
    if t.public_inputs.len() != kind.kernel_length() {
        return Err(format!(
            "{what}.publicInputs: {} fields, the {} kernel's output has {}",
            t.public_inputs.len(),
            if t.is_public { "public" } else { "private" },
            kind.kernel_length()
        ));
    }
    for (i, field) in t.public_inputs.iter().chain(&t.proof).enumerate() {
        if Fr::from_be_bytes_canonical(&field.0).is_none() {
            let name = if i < t.public_inputs.len() {
                format!("{what}.publicInputs[{i}]")
            } else {
                format!("{what}.proof[{}]", i - t.public_inputs.len())
            };
            return Err(format!("{name}: not a canonical field element"));
        }
    }
    let mut proof = Vec::with_capacity(32 * (t.public_inputs.len() + t.proof.len()));
    for field in t.public_inputs.iter().chain(&t.proof) {
        proof.extend_from_slice(&field.0);
    }
    let mut calldata = Vec::with_capacity(t.calldata.len());
    for (i, entry) in t.calldata.iter().enumerate() {
        calldata.push(CalldataEntry {
            hash: fr(&entry.hash, &format!("{what}.calldata[{i}].hash"))?,
            values: frs(&entry.values, &format!("{what}.calldata[{i}].values"))?,
        });
    }
    let contract_class_log = match t.contract_class_log_fields.as_slice() {
        [] => None,
        [log] => Some(frs(log, &format!("{what}.contractClassLogFields[0]"))?),
        logs => {
            return Err(format!(
                "{what}.contractClassLogFields: {} logs, a transaction has at most one",
                logs.len()
            ));
        }
    };
    Ok(TxInput { kind, proof, calldata, contract_class_log })
}

/// The library's block input from an `AddBlock` request.
pub fn block(request: &wire::EpochBuilderAddBlock) -> Result<BlockInput> {
    block_with(request, tx)
}

/// The library's transaction of the leanVM aggregate route (v1a) from a wire transaction: its
/// `leanVm` statement and program index, with the anchor block header from the first 23 fields of
/// its kernel public inputs, as the payload `aztec_epoch_builder::leanvm::V1aTx` encodes. The
/// Chonk `proof` is ignored. v1a transactions are private-only, no class logs.
#[cfg(feature = "leanvm")]
pub fn leanvm_v1a_tx(t: &wire::Tx, what: &str) -> Result<TxInput> {
    use aztec_epoch_builder::leanvm::{ANCHOR_HEADER_FIELDS, V1aTx};
    let lean = t.lean_vm.as_ref().ok_or_else(|| {
        format!("{what}.leanVm: missing, and the service runs the leanVM aggregate route")
    })?;
    if t.is_public {
        return Err(format!("{what}: a public transaction, and v1a statements are private-only"));
    }
    if !t.contract_class_log_fields.is_empty() {
        return Err(format!("{what}.contractClassLogFields: v1a statements carry no class logs"));
    }
    let program = u8::try_from(lean.program)
        .map_err(|_| format!("{what}.leanVm.program: {} is not a byte", lean.program))?;
    let header = t
        .public_inputs
        .get(..ANCHOR_HEADER_FIELDS)
        .ok_or_else(|| format!("{what}.publicInputs: fewer than the anchor header's fields"))?;
    let anchor_header = frs(header, &format!("{what}.publicInputs"))?;
    let v1a = V1aTx { program, statement: lean.statement.clone(), anchor_header };
    Ok(v1a.tx_input())
}

/// [`block`] with the route's transaction conversion `tx`.
pub fn block_with(
    request: &wire::EpochBuilderAddBlock,
    tx: impl Fn(&wire::Tx, &str) -> Result<TxInput>,
) -> Result<BlockInput> {
    let number = request.header.global_variables.block_number;
    let what = format!("block {number}");
    Ok(BlockInput {
        header: block_header(&request.header, &format!("{what}: header"))?,
        l1_to_l2_messages: frs(&request.l1_to_l2_messages, &format!("{what}: l1ToL2Messages"))?,
        txs: request
            .txs
            .iter()
            .enumerate()
            .map(|(i, t)| tx(t, &format!("{what}: txs[{i}]")))
            .collect::<Result<_>>()?,
    })
}

/// The library's checkpoint input from an `EndCheckpoint` request; `index` names the checkpoint.
pub fn checkpoint(
    index: usize,
    request: &wire::EpochBuilderEndCheckpoint,
) -> Result<CheckpointInput> {
    Ok(CheckpointInput {
        header: checkpoint_header(&request.header, &format!("checkpoint {index}: header"))?,
    })
}
