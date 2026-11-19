//! The epoch program on the committed fixture of `testdata/epoch`, made by
//! `scripts/gen_epoch_fixture.sh`: two private-only and two public transactions with real tx base
//! proofs, over two checkpoints.

use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_core::types::{L2ToL1Message, ScopedL2ToL1Message, Tx};
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::InPlace;
use avm_sim_epoch::input::{EpochInput, Frame, FrameReader, Header};
use avm_sim_epoch::{EpochError, Outcome};
use avm_sim_guest::{GuestInput, codec};
use avm_sim_tests::testdata_dir;

/// The digest of the committed fixture's output.
const DIGEST: &str = "beb4290e7f4343ba768d16e3b1d5073283af2a47e8bea45a145bbac504805b49";

/// The frames of the fixture: the header, the two VKs, then each transaction's (a private-only
/// one, a public one, and again).
fn fixture() -> Vec<Frame> {
    avm_sim_epoch::fixture::load(&testdata_dir().join("epoch"), 1).expect("the fixture loads")
}

const HEADER: usize = 0;
const PRIVATE_VK: usize = 1;
const PUBLIC_VK: usize = 2;
const FIRST_PROOF: usize = 4;
const FIRST_SIMULATION: usize = 7;

fn run(frames: &[Frame]) -> Result<Outcome, EpochError> {
    let input = EpochInput::read(&mut FrameReader::new(frames))?;
    avm_sim_epoch::run(&input, &ArkworksPairing::new(), &InPlace)
}

fn with_header(frames: &mut [Frame], change: impl FnOnce(&mut Header)) {
    let Frame::Words(words) = &frames[HEADER] else { panic!("the header is words") };
    let mut header: Header = codec::decode(words).expect("the header decodes");
    change(&mut header);
    frames[HEADER] = Frame::Words(codec::encode(&header).expect("the header encodes"));
}

/// The fixture with the first public transaction's simulation input changed by `change`.
fn with_simulation(change: impl FnOnce(&mut GuestInput<'static>)) -> Vec<Frame> {
    let mut frames = fixture();
    let Frame::Words(words) = &frames[FIRST_SIMULATION] else { panic!("a simulation is words") };
    let mut input = avm_sim_guest::decode_input(words).expect("the input decodes").into_owned();
    change(&mut input);
    let bytes = avm_sim_guest::encode_input(&input).expect("the input encodes");
    frames[FIRST_SIMULATION] = Frame::Words(codec::from_bytes(&bytes).expect("whole words"));
    frames
}

fn with_tx(change: impl FnOnce(&mut Tx)) -> Vec<Frame> {
    with_simulation(|input| change(&mut input.tx))
}

#[test]
fn the_fixture_runs_to_its_pinned_digest() {
    let outcome = run(&fixture()).expect("the fixture runs");
    assert_eq!(hex(&outcome.digest), DIGEST);
    assert_eq!((outcome.private_txs, outcome.public_txs, outcome.reverted_txs), (2, 2, 0));
    assert_eq!(outcome.output.checkpoint_header_hashes.len(), 2);
    assert_eq!(outcome.digest, outcome.output.digest());
}

#[test]
fn repeated_checkpoints_run() {
    let frames = avm_sim_epoch::fixture::load(&testdata_dir().join("epoch"), 3).expect("loads");
    let outcome = run(&frames).expect("the repeated fixture runs");
    assert_eq!((outcome.private_txs, outcome.public_txs), (6, 6));
    assert_eq!(outcome.output.fees.len(), 6);
}

#[test]
fn a_tampered_proof_is_rejected() {
    let mut frames = fixture();
    let Frame::Bytes(proof) = &mut frames[FIRST_PROOF] else { panic!("a proof is bytes") };
    // A sumcheck univariate's evaluation, well inside the proof.
    proof[32 * 200 + 31] ^= 1;
    assert!(matches!(run(&frames), Err(EpochError::Proof(_))));
}

#[test]
fn proofs_against_the_other_kinds_vk_are_rejected() {
    let mut frames = fixture();
    frames.swap(PRIVATE_VK, PUBLIC_VK);
    assert!(matches!(run(&frames), Err(EpochError::Proof(_))));
}

#[test]
fn a_transaction_with_other_constants_is_rejected() {
    let mut frames = fixture();
    with_header(&mut frames, |h| h.constants.vk_tree_root += Fr::ONE);
    assert_eq!(run(&frames).err(), Some(EpochError::Mismatch("a transaction's VK tree root")));

    let mut frames = fixture();
    with_header(&mut frames, |h| h.constants.protocol_contracts_hash += Fr::ONE);
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Mismatch("a transaction's protocol contracts hash"))
    );

    // Another chain id for the epoch and its blocks: the transactions' kernels still have theirs.
    let mut frames = fixture();
    with_header(&mut frames, |h| {
        h.constants.chain_id += Fr::ONE;
        for c in &mut h.checkpoints {
            for b in &mut c.blocks {
                b.global_variables.chain_id += Fr::ONE;
            }
        }
    });
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Mismatch("a transaction's chain id or version"))
    );

    let mut frames = fixture();
    with_header(&mut frames, |h| h.constants.version += Fr::ONE);
    assert_eq!(run(&frames).err(), Some(EpochError::Mismatch("a block's chain id or version")));
}

#[test]
fn a_simulation_that_differs_from_its_kernel_is_rejected() {
    let mismatch = |frames: Vec<Frame>| match run(&frames) {
        Err(EpochError::Mismatch(what)) => what.to_string(),
        Err(EpochError::MismatchIn(what, part)) => format!("{what} ({part})"),
        other => panic!("not a mismatch: {other:?}"),
    };
    let one = Fr::ONE;
    let cases: Vec<(&str, Vec<Frame>)> = vec![
        ("tx hash", with_tx(|tx| tx.hash = "0x01".into())),
        ("gas settings", with_tx(|tx| tx.gas_settings.gas_limits.l2_gas += 1)),
        ("effective gas fees", with_tx(|tx| tx.effective_gas_fees.fee_per_l2_gas += 1)),
        ("fee payer", with_tx(|tx| tx.fee_payer += one)),
        ("gas used by private", with_tx(|tx| tx.gas_used_by_private.da_gas += 1)),
        (
            "note hashes (revertible)",
            with_tx(|tx| tx.revertible_accumulated_data.note_hashes.push(one)),
        ),
        (
            "nullifiers (non-revertible)",
            with_tx(|tx| tx.non_revertible_accumulated_data.nullifiers[0] += one),
        ),
        (
            "L2 to L1 messages (non-revertible)",
            with_tx(|tx| {
                tx.non_revertible_accumulated_data.l2_to_l1_messages.push(ScopedL2ToL1Message {
                    message: L2ToL1Message { recipient: one, content: one },
                    contract_address: one,
                })
            }),
        ),
        (
            "public call requests (app logic)",
            with_tx(|tx| tx.app_logic_enqueued_calls[0].request.is_static_call ^= true),
        ),
        (
            "public call requests (setup)",
            with_tx(|tx| tx.setup_enqueued_calls.push(tx.app_logic_enqueued_calls[0].clone())),
        ),
        (
            "public call requests (teardown)",
            with_tx(|tx| tx.teardown_enqueued_call = Some(tx.app_logic_enqueued_calls[0].clone())),
        ),
        ("calldata hash", with_tx(|tx| tx.app_logic_enqueued_calls[0].calldata[1] += one)),
        (
            "a simulation's global variables",
            with_simulation(|input| input.global_variables.timestamp += 1),
        ),
        ("a simulation's configuration", with_simulation(|input| input.config.prover_id += one)),
        (
            "a simulation's configuration",
            with_simulation(|input| input.config.skip_fee_enforcement = true),
        ),
    ];
    for (expected, frames) in cases {
        assert_eq!(mismatch(frames), expected);
    }
}

#[test]
fn a_simulation_with_other_protocol_contracts_is_rejected() {
    let frames = with_simulation(|input| {
        let mut addresses = input.protocol_contracts.derived_addresses.clone().into_vec();
        addresses[0] += Fr::ONE;
        input.protocol_contracts.derived_addresses =
            avm_sim_core::fixed_vec::FixedVec::from_vec(addresses).expect("same length");
    });
    assert_eq!(run(&frames).err(), Some(EpochError::Mismatch("a simulation's protocol contracts")));
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
