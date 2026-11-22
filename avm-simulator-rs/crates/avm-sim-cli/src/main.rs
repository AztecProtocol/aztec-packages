//! `avm-sim`: runs the Rust AVM simulator on the input files of `bb avm_simulate`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use avm_sim_core::types::{AvmProvingInputs, SimulationConfig};
use avm_sim_core::{Fr, simulate_fast_with_hinted_dbs};
use avm_sim_guest::GuestInput;
use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(name = "avm-sim", about = "Rust AVM fast simulator")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Simulates a transaction from msgpack AvmProvingInputs, as `bb avm_simulate` does.
    #[command(name = "avm_simulate")]
    AvmSimulate(AvmSimulateArgs),
    /// Converts msgpack AvmProvingInputs into the encoded input of the generic guest, recording the
    /// answers of its DBs by simulating the transaction.
    GuestInput(GuestInputArgs),
    /// Runs the generic guest natively on an encoded input.
    GuestRun(GuestRunArgs),
    /// Chonk (client) proofs.
    #[command(subcommand)]
    Chonk(ChonkCommand),
    /// UltraHonk rollup proofs with a Keccak transcript.
    #[command(subcommand)]
    Honk(HonkCommand),
    /// The epoch program.
    #[command(subcommand)]
    Epoch(EpochCommand),
}

#[derive(Subcommand)]
enum EpochCommand {
    /// Runs an epoch program natively on a fixture directory (scripts/gen_epoch_fixture.sh), and
    /// prints its output, the digest, the transactions, each checkpoint's blobs, the operations it
    /// took, and whether L1's point-evaluation check accepts the blobs' opening.
    Run(EpochRunArgs),
    /// Makes each checkpoint's blob commitments and KZG proof for a fixture directory, from the
    /// node's blob fields and the program's challenges, and writes them to its blobs.json.
    Blobs(EpochFixtureArgs),
    /// Writes the test vectors of the blobs' opening for the node's blob library: the fixture's
    /// checkpoints and synthetic ones, with every value the opening derives (avm_sim_kzg::vectors).
    /// The committed file is labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json, from
    /// testdata/epoch.
    BlobVectors(EpochExportArgs),
    /// Runs the honk-epoch program natively on a fixture directory and writes its values for the
    /// L1 contracts' tests: each checkpoint's header and hash, the output by name, its encoding and
    /// the digest (avm_sim_epoch::l1_fixture). The committed file is
    /// l1-contracts/test/fixtures/epoch_program.json, from testdata/epoch.
    L1Fixture(EpochExportArgs),
    /// Writes what a transaction's tx base circuit outputs (avm_sim_epoch_chonk::tx_base_output):
    /// its hiding kernel's public inputs, then the tx hash and the anchor block header's hash, 32
    /// big-endian bytes per field.
    TxBaseOutput(TxBaseOutputArgs),
}

#[derive(Args)]
struct TxBaseOutputArgs {
    /// The transaction's kind, `private` or `public`.
    #[arg(long)]
    kind: String,
    /// The hiding kernel's public inputs (gen_epoch_fixture.sh's txs/<tx hash>/kernel_public_inputs).
    #[arg(long)]
    kernel: PathBuf,
    /// Where to write the output.
    #[arg(short = 'o', long = "output")]
    output: PathBuf,
}

#[derive(Args)]
struct EpochExportArgs {
    /// The fixture directory, such as testdata/epoch.
    fixture: PathBuf,
    /// Where to write the file.
    #[arg(short = 'o', long = "output")]
    output: PathBuf,
}

#[derive(Args)]
struct EpochFixtureArgs {
    /// The fixture directory, such as testdata/epoch.
    fixture: PathBuf,
}

#[derive(Args)]
struct EpochRunArgs {
    /// The fixture directory, such as testdata/epoch.
    fixture: PathBuf,
    /// The program: `honk-epoch`, which verifies the transactions' tx base proofs
    /// (avm_sim_epoch_honk), or `chonk-epoch`, which verifies their Chonk proofs
    /// (avm_sim_epoch_chonk).
    #[arg(long, default_value = "honk-epoch")]
    program: String,
    /// For chonk-epoch: the Chonk proofs' transcript, as for `chonk verify`.
    #[arg(long)]
    transcript: Option<String>,
}

#[derive(Subcommand)]
enum HonkCommand {
    /// Verifies a proof up to its IPA claim, from a directory with bb's `vk`, `public_inputs` and
    /// `proof`, and prints what it reduces to and the operations it took.
    Verify(HonkVerifyArgs),
}

#[derive(Args)]
struct HonkVerifyArgs {
    /// Directory with the proof's `vk`, `public_inputs` and `proof`.
    dir: PathBuf,
}

#[derive(Subcommand)]
enum ChonkCommand {
    /// Writes the hiding kernel's verification key, the `vk` of the last entry of a flow's
    /// `ivc-inputs.msgpack`, as bb writes it (32 big-endian bytes per field).
    ExtractVk(ExtractVkArgs),
    /// Verifies a Chonk proof against the hiding kernel's VK (both as bb writes them), up to the
    /// TripleIPA claim, and prints what it reduces to and the operations it took.
    Verify(ChonkVerifyArgs),
}

#[derive(Args)]
struct ChonkVerifyArgs {
    /// Path to the proof.
    #[arg(short = 'p', long)]
    proof: PathBuf,
    /// Path to the hiding kernel's VK.
    #[arg(short = 'k', long)]
    vk: PathBuf,
    /// The transcript's hash, `poseidon2`, `keccak` or `sha256`; by default the one bb uses, from
    /// BB_CHONK_TRANSCRIPT (Poseidon2 when it is unset).
    #[arg(long)]
    transcript: Option<String>,
}

/// The oracle of a `--transcript` option.
fn oracle(transcript: Option<&str>) -> Result<avm_sim_chonk::Oracle> {
    Ok(match transcript {
        None => avm_sim_chonk::host::oracle_from_env(),
        Some("poseidon2") => avm_sim_chonk::Oracle::Poseidon2,
        Some("keccak") => avm_sim_chonk::Oracle::Keccak,
        Some("sha256") => avm_sim_chonk::Oracle::Sha256,
        Some(other) => bail!("unknown transcript {other}: poseidon2, keccak or sha256"),
    })
}

#[derive(Args)]
struct ExtractVkArgs {
    /// Path to the flow's ivc-inputs.msgpack.
    #[arg(long = "ivc-inputs")]
    ivc_inputs: PathBuf,
    /// Where to write the verification key.
    #[arg(short = 'o', long = "output")]
    output: PathBuf,
}

#[derive(Args)]
struct GuestInputArgs {
    #[command(flatten)]
    config: ConfigArgs,
    /// Where to write the encoded GuestInput.
    #[arg(short = 'o', long = "output")]
    output: PathBuf,
}

#[derive(Args)]
struct GuestRunArgs {
    /// Path to the encoded GuestInput.
    #[arg(long)]
    input: PathBuf,
    /// Where to write the encoded GuestOutput.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct ConfigArgs {
    /// Path to the msgpack AvmProvingInputs.
    #[arg(long = "avm-inputs", default_value = "./target/avm_inputs.bin")]
    avm_inputs: PathBuf,
    /// Let a fee payer without enough balance pay anyway.
    #[arg(long)]
    skip_fee_enforcement: bool,
    /// Prover id for the public inputs (hex). Defaults to the input file's.
    #[arg(long)]
    prover_id: Option<String>,
}

#[derive(Args)]
struct AvmSimulateArgs {
    #[command(flatten)]
    config: ConfigArgs,
    /// Directory to write tx_simulation_result.bin to.
    #[arg(short = 'o', long = "output-dir")]
    output_dir: Option<PathBuf>,
    /// Compare the computed public inputs with the input file's.
    #[arg(long)]
    check_public_inputs: bool,
    /// Print a summary of the result.
    #[arg(short, long)]
    verbose: bool,
}

const MAX_REPORTED_DIFFERENCES: usize = 20;

fn parse_fr_hex(s: &str) -> Result<Fr> {
    let digits = s.strip_prefix("0x").unwrap_or(s);
    if digits.len() > 64 {
        bail!("prover id has more than 64 hex digits");
    }
    let mut bytes = [0u8; 32];
    let padded = format!("{digits:0>64}");
    hex::decode_to_slice(&padded, &mut bytes).context("prover id is not hex")?;
    Fr::from_be_bytes_canonical(&bytes).context("prover id is not a canonical field element")
}

fn load(path: &Path) -> Result<AvmProvingInputs> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    avm_sim_wire::decode_avm_proving_inputs(&bytes)
        .with_context(|| format!("cannot decode {}", path.display()))
}

fn prover_id(args: &ConfigArgs) -> Result<Option<Fr>> {
    args.prover_id.as_deref().map(parse_fr_hex).transpose()
}

fn avm_simulate(args: &AvmSimulateArgs) -> Result<bool> {
    let inputs = load(&args.config.avm_inputs)?;
    let config = SimulationConfig {
        prover_id: prover_id(&args.config)?.unwrap_or(inputs.public_inputs.prover_id),
        skip_fee_enforcement: args.config.skip_fee_enforcement,
        collect_public_inputs: true,
    };
    let result = simulate_fast_with_hinted_dbs(&inputs.hints, &config)
        .map_err(|e| anyhow::anyhow!("simulation failed: {e:?}"))?;
    let recorded_public_inputs = inputs.public_inputs;

    if args.verbose {
        let g = &result.gas_used;
        println!("revert code: {:?}", result.revert_code);
        println!(
            "gas used: total {}/{} (l2/da), teardown {}/{}, public {}/{}, billed {}/{}",
            g.total_gas.l2_gas,
            g.total_gas.da_gas,
            g.teardown_gas.l2_gas,
            g.teardown_gas.da_gas,
            g.public_gas.l2_gas,
            g.public_gas.da_gas,
            g.billed_gas.l2_gas,
            g.billed_gas.da_gas
        );
        println!("transaction fee: {}", result.public_tx_effect.transaction_fee);
        println!("instructions executed: {}", result.instructions_executed);
    }

    if let Some(dir) = &args.output_dir {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let path = dir.join("tx_simulation_result.bin");
        std::fs::write(&path, avm_sim_wire::encode_tx_simulation_result(&result))
            .with_context(|| format!("cannot write {}", path.display()))?;
    }

    if args.check_public_inputs {
        let computed = result.public_inputs.unwrap_or_default();
        let differences =
            avm_sim_wire::diff(&recorded_public_inputs, &computed, MAX_REPORTED_DIFFERENCES);
        if !differences.is_empty() {
            eprintln!("public inputs differ from the input file:");
            for d in &differences {
                eprintln!("  {d}");
            }
            return Ok(false);
        }
        if args.verbose {
            println!("public inputs match the input file");
        }
    }
    Ok(true)
}

fn guest_input(args: &GuestInputArgs) -> Result<bool> {
    let inputs = load(&args.config.avm_inputs)?;
    let input = GuestInput::from_proving_inputs(
        inputs,
        prover_id(&args.config)?,
        args.config.skip_fee_enforcement,
    )
    .map_err(|e| anyhow::anyhow!("cannot build the guest input: {e:?}"))?;
    let bytes = avm_sim_guest::encode_input(&input)
        .map_err(|e| anyhow::anyhow!("cannot encode the guest input: {e:?}"))?;
    std::fs::write(&args.output, bytes)
        .with_context(|| format!("cannot write {}", args.output.display()))?;
    Ok(true)
}

fn guest_run(args: &GuestRunArgs) -> Result<bool> {
    let input = std::fs::read(&args.input)
        .with_context(|| format!("cannot read {}", args.input.display()))?;
    let output = avm_sim_guest::run(&input).map_err(|e| anyhow::anyhow!("guest failed: {e:?}"))?;
    if let Some(path) = &args.output {
        std::fs::write(path, &output)
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(true)
}

fn extract_vk(args: &ExtractVkArgs) -> Result<bool> {
    use avm_sim_wire::msgpack::Value;
    let path = &args.ivc_inputs;
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let value = avm_sim_wire::msgpack::read(&bytes)
        .map_err(|e| anyhow::anyhow!("{} is not msgpack: {e}", path.display()))?;
    let Value::Array(stack) = value else { bail!("{} is not a list of circuits", path.display()) };
    let Some(Value::Map(last)) = stack.last() else { bail!("the last circuit is not a map") };
    let vk = last.iter().find_map(|(key, value)| match (key.as_str(), value) {
        (Some("vk"), Value::Binary(vk)) => Some(vk),
        _ => None,
    });
    let Some(vk) = vk else { bail!("the last circuit has no binary vk") };
    std::fs::write(&args.output, vk)
        .with_context(|| format!("cannot write {}", args.output.display()))?;
    Ok(true)
}

/// Runs every computation in place and counts the inverses requested, by modulus.
#[derive(Default)]
struct CountingAdvisor {
    fr: std::cell::Cell<u64>,
    fq: std::cell::Cell<u64>,
}

impl avm_sim_crypto::advice::Advisor for CountingAdvisor {
    fn advise(
        &self,
        request: avm_sim_crypto::advice::Request<'_>,
        out: &mut [u8],
        compute: &mut dyn FnMut(&mut [u8]),
    ) {
        let avm_sim_crypto::advice::Request::InverseMod { modulus, .. } = request else {
            return compute(out);
        };
        let counter =
            if *modulus == avm_sim_crypto::Fr::MODULUS_LIMBS { &self.fr } else { &self.fq };
        counter.set(counter.get() + 1);
        compute(out);
    }
}

fn chonk_verify(args: &ChonkVerifyArgs) -> Result<bool> {
    use avm_sim_chonk::proof::fields_from_bytes;
    let read = |path: &Path| {
        std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
    };
    let vk = avm_sim_chonk::HidingVk::from_bytes(&read(&args.vk)?)
        .map_err(|e| anyhow::anyhow!("bad VK: {e:?}"))?;
    let proof =
        fields_from_bytes(&read(&args.proof)?).map_err(|e| anyhow::anyhow!("bad proof: {e:?}"))?;
    let oracle = oracle(args.transcript.as_deref())?;
    avm_sim_chonk::stats::take();
    let advisor = CountingAdvisor::default();
    let start = std::time::Instant::now();
    let pairing = avm_sim_chonk::host::ArkworksPairing::new();
    let verdict = avm_sim_chonk::verify(&vk, &proof, oracle, &pairing, &advisor);
    let elapsed = start.elapsed();
    let stats = avm_sim_chonk::stats::take();
    let reduced = match verdict {
        Ok(reduced) => reduced,
        Err(e) => {
            println!("rejected: {e:?}");
            return Ok(false);
        }
    };
    let claim = &reduced.triple_ipa.claim;
    println!("verified in {:.3} s", elapsed.as_secs_f64());
    println!("vk hash: {}", reduced.vk_hash);
    println!("kernel public inputs: {}", reduced.public_inputs.len());
    println!("TripleIPA claim:");
    for (name, point, evaluation) in [
        ("unshifted", &claim.unshifted_commitment, &claim.unshifted_evaluation),
        ("shifted", &claim.shifted_commitment, &claim.shifted_evaluation),
        ("univariate", &claim.univariate_commitment, &claim.univariate_evaluation),
    ] {
        println!("  {name}: ({}, {}) opens to {evaluation}", point.x, point.y);
    }
    println!("  univariate challenge: {}", claim.univariate_challenge);
    println!("transcript: {oracle:?}");
    println!("operations:");
    println!("  Poseidon2 permutations: {}", stats.poseidon2_permutations);
    println!("  Keccak-f permutations: {}", stats.keccak_permutations);
    println!("  SHA-256 compressions: {}", stats.sha256_compressions);
    println!("  G1 MSMs: {} with {} terms", stats.g1_msms, stats.g1_msm_terms);
    println!("  Grumpkin MSMs: {} with {} terms", stats.grumpkin_msms, stats.grumpkin_msm_terms);
    println!("  field inversions: {} Fr, {} Fq", stats.fr_inversions, stats.fq_inversions);
    // Every affine curve addition or doubling takes one inverse in its base field: Fq for G1,
    // Fr for Grumpkin.
    println!(
        "  curve additions and doublings: {} G1, {} Grumpkin",
        advisor.fq.get() - stats.fq_inversions,
        advisor.fr.get() - stats.fr_inversions
    );
    println!("  pairing checks: {}", stats.pairing_checks);
    Ok(true)
}

fn honk_verify(args: &HonkVerifyArgs) -> Result<bool> {
    use avm_sim_honk::codec::words;
    let read = |name: &str| {
        let path = args.dir.join(name);
        std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))
    };
    let (vk, public_inputs, proof) = (read("vk")?, read("public_inputs")?, read("proof")?);
    let bad = |what: &str, e: avm_sim_honk::VerifyError| anyhow::anyhow!("bad {what}: {e:?}");
    avm_sim_honk::stats::take();
    let advisor = CountingAdvisor::default();
    let start = std::time::Instant::now();
    let vk = avm_sim_honk::HonkVk::from_bytes(&vk).map_err(|e| bad("VK", e))?;
    let verdict = avm_sim_honk::verify(
        &vk,
        words(&public_inputs).map_err(|e| bad("public inputs", e))?,
        words(&proof).map_err(|e| bad("proof", e))?,
        &avm_sim_chonk::host::ArkworksPairing::new(),
        &advisor,
    );
    let elapsed = start.elapsed();
    let stats = avm_sim_honk::stats::take();
    let reduced = match verdict {
        Ok(reduced) => reduced,
        Err(e) => {
            println!("rejected: {e:?}");
            return Ok(false);
        }
    };
    let claim = &reduced.rollup_io.ipa_claim;
    println!("verified in {:.3} s", elapsed.as_secs_f64());
    println!("vk hash: {}", reduced.vk_hash);
    println!("log circuit size: {}", vk.vk.log_circuit_size);
    println!("circuit public inputs: {}", reduced.public_inputs.len());
    println!("IPA claim:");
    println!("  commitment: ({}, {})", claim.commitment.x, claim.commitment.y);
    println!("  opens at {} to {}", claim.challenge, claim.evaluation);
    println!("operations:");
    println!("  Keccak-f permutations: {}", stats.keccak_permutations);
    println!("  G1 MSMs: {} with {} terms", stats.g1_msms, stats.g1_msm_terms);
    println!("  field inversions: {} Fr, {} Fq", stats.fr_inversions, stats.fq_inversions);
    // Every affine G1 addition or doubling takes one inverse in Fq.
    println!("  G1 additions and doublings: {}", advisor.fq.get() - stats.fq_inversions);
    println!("  pairing checks: {}", stats.pairing_checks);
    Ok(true)
}

fn epoch_run(args: &EpochRunArgs) -> Result<bool> {
    let loaded =
        avm_sim_epoch::fixture::load_with_report(&args.fixture).map_err(anyhow::Error::msg)?;
    let bad_vk = |e| anyhow::anyhow!("bad VK: {e:?}");
    match args.program.as_str() {
        "honk-epoch" => {
            anyhow::ensure!(args.transcript.is_none(), "--transcript is for chonk-epoch");
            let frames =
                avm_sim_epoch_honk::fixture::frames(&loaded).map_err(anyhow::Error::msg)?;
            let route = avm_sim_epoch_honk::HonkEpoch::compiled_in().map_err(bad_vk)?;
            epoch_run_route(&loaded, &frames, &route)
        }
        "chonk-epoch" => {
            let oracle = oracle(args.transcript.as_deref())?;
            println!("transcript: {oracle:?}");
            let route = avm_sim_epoch_chonk::ChonkEpoch::with_oracle(oracle).map_err(bad_vk)?;
            let frames = avm_sim_epoch_chonk::fixture::frames(&loaded, &route)
                .map_err(anyhow::Error::msg)?;
            epoch_run_route(&loaded, &frames, &route)
        }
        other => bail!("unknown program {other}: honk-epoch or chonk-epoch"),
    }
}

fn epoch_run_route<R: avm_sim_epoch::Route>(
    loaded: &avm_sim_epoch::fixture::Loaded,
    frames: &[avm_sim_epoch::input::Frame],
    route: &R,
) -> Result<bool> {
    use avm_sim_epoch::input::{EpochInput, FrameReader};
    let input = EpochInput::<R>::read(&mut FrameReader::new(frames))
        .map_err(|e| anyhow::anyhow!("bad input: {e:?}"))?;
    avm_sim_honk::stats::take();
    let advisor = CountingAdvisor::default();
    let start = std::time::Instant::now();
    let verdict =
        avm_sim_epoch::run(&input, route, &avm_sim_chonk::host::ArkworksPairing::new(), &advisor);
    let elapsed = start.elapsed();
    let stats = avm_sim_honk::stats::take();
    let outcome = match verdict {
        Ok(outcome) => outcome,
        Err(e) => {
            println!("rejected: {e:?}");
            return Ok(false);
        }
    };
    let out = &outcome.output;
    let c = &out.constants;
    println!("ran in {:.3} s", elapsed.as_secs_f64());
    println!(
        "transactions: {} private-only, {} public ({} reverted), in {} checkpoints",
        outcome.private_txs,
        outcome.public_txs,
        outcome.transition.reverted_txs,
        out.checkpoint_header_hashes.len()
    );
    println!("output:");
    println!("  chain_id: {}", c.chain_id);
    println!("  version: {}", c.version);
    println!("  vk_tree_root: {}", c.vk_tree_root);
    println!("  protocol_contracts_hash: {}", c.protocol_contracts_hash);
    println!("  prover_id: {}", c.prover_id);
    println!("  previous_archive_root: {}", out.previous_archive_root);
    println!("  new_archive_root: {}", out.new_archive_root);
    for (i, (hash, fee)) in out.checkpoint_header_hashes.iter().zip(&out.fees).enumerate() {
        println!("  checkpoint {i}: header hash {hash}, fees {} to {}", fee.amount, fee.coinbase);
    }
    println!("  out_hash: {}", out.out_hash);
    println!("  previous_inbox_rolling_hash: {}", out.previous_inbox_rolling_hash);
    println!("  end_inbox_rolling_hash: {}", out.end_inbox_rolling_hash);
    println!("  D: 0x{}", hex::encode(out.blob_d.compress()));
    println!("  E: 0x{}", hex::encode(out.blob_e.compress()));
    println!("digest: 0x{}", hex::encode(outcome.digest));
    println!("blobs:");
    for (i, (data, (challenges, _))) in
        outcome.transition.blobs.iter().zip(&outcome.blob_challenges).enumerate()
    {
        println!(
            "  checkpoint {i}: {} blob fields in {} blobs; z = {}",
            data.fields.len(),
            data.blob_count(),
            challenges.z
        );
        for (hash, end) in data.block_hashes.iter().zip(&data.block_ends) {
            println!("    block h_b = 0x{} after {end} fields", hex::encode(hash));
        }
    }
    let accepted = avm_sim_kzg::verify(&out.blob_d, &out.blob_e)
        .map_err(|e| anyhow::anyhow!("the KZG library: {e:?}"))?;
    println!(
        "  L1's check, the point-evaluation precompile on (D, 0, 0, E): {}",
        if accepted { "passes" } else { "FAILS" }
    );
    println!("how each output field is obtained:");
    for (field, how) in avm_sim_epoch::output::FIELDS {
        println!("  {field}: {how}");
    }
    println!("operations:");
    println!("  Keccak-f permutations: {}", stats.keccak_permutations);
    println!("  G1 MSMs: {} with {} terms", stats.g1_msms, stats.g1_msm_terms);
    println!("  pairing checks: {}", stats.pairing_checks);
    println!(
        "  Poseidon2 permutations (calldata, protocol contracts): {}",
        outcome.poseidon2_permutations
    );
    let transition = &outcome.transition;
    println!("trees (Poseidon2 permutations: first touch + root computations):");
    let names = ["nullifiers", "note hashes", "public data", "L1-to-L2 messages", "archive"];
    for (name, p) in names.iter().zip(&transition.permutations) {
        println!("  {name}: {} + {} = {}", p.first_touch, p.rehash, p.total());
    }
    let total: u64 = transition.permutations.iter().map(|p| p.total()).sum();
    println!("  total: {total}; nodes held: {}", transition.nodes);
    for (kind, name) in [
        (avm_sim_epoch::kernel::TxKind::Private, "private-only"),
        (avm_sim_epoch::kernel::TxKind::Public, "public"),
    ] {
        let touches: Vec<u64> = input
            .header
            .txs()
            .zip(&transition.tx_first_touch)
            .filter(|((_, k), _)| *k == kind)
            .map(|(_, p)| *p)
            .collect();
        if !touches.is_empty() {
            println!(
                "  first touch per {name} transaction: {:.0} on average ({:?})",
                touches.iter().sum::<u64>() as f64 / touches.len() as f64,
                touches
            );
        }
    }
    println!(
        "  witness: {} words; items the public transactions' hints lacked: {}",
        input.witness.len(),
        loaded.fallbacks
    );
    Ok(true)
}

fn epoch_tx_base_output(args: &TxBaseOutputArgs) -> Result<bool> {
    use avm_sim_epoch::kernel::TxKind;
    let kind = match args.kind.as_str() {
        "private" => TxKind::Private,
        "public" => TxKind::Public,
        other => bail!("unknown kind {other}: private or public"),
    };
    let bytes = std::fs::read(&args.kernel)
        .with_context(|| format!("cannot read {}", args.kernel.display()))?;
    let kernel = avm_sim_chonk::proof::fields_from_bytes(&bytes)
        .map_err(|e| anyhow::anyhow!("bad kernel public inputs: {e:?}"))?;
    let output = avm_sim_epoch_chonk::tx_base_output(kind, kernel)
        .map_err(|e| anyhow::anyhow!("bad kernel public inputs: {e:?}"))?;
    let bytes: Vec<u8> = output.iter().flat_map(|f| f.to_be_bytes()).collect();
    std::fs::write(&args.output, bytes)
        .with_context(|| format!("cannot write {}", args.output.display()))?;
    Ok(true)
}

fn epoch_blobs(args: &EpochFixtureArgs) -> Result<bool> {
    let openings = avm_sim_kzg::fixture_openings(&args.fixture).map_err(anyhow::Error::msg)?;
    for (i, o) in openings.iter().enumerate() {
        println!("checkpoint {i}: {} blobs", o.commitments.len());
    }
    avm_sim_kzg::write_fixture_openings(&args.fixture, &openings).map_err(anyhow::Error::msg)?;
    println!("wrote {}", args.fixture.join(avm_sim_epoch::fixture::BLOBS_FILE).display());
    Ok(true)
}

fn epoch_blob_vectors(args: &EpochExportArgs) -> Result<bool> {
    use avm_sim_kzg::vectors;
    let cases = vectors::cases(&args.fixture).map_err(anyhow::Error::msg)?;
    let file = vectors::file(&cases).map_err(anyhow::Error::msg)?;
    std::fs::write(&args.output, &file)
        .with_context(|| format!("cannot write {}", args.output.display()))?;
    println!("wrote {} cases, {} bytes, to {}", cases.len(), file.len(), args.output.display());
    Ok(true)
}

fn epoch_l1_fixture(args: &EpochExportArgs) -> Result<bool> {
    use avm_sim_epoch::input::{EpochInput, FrameReader};
    use avm_sim_epoch_honk::HonkEpoch;
    let frames = avm_sim_epoch_honk::fixture::load(&args.fixture).map_err(anyhow::Error::msg)?;
    let input = EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames))
        .map_err(|e| anyhow::anyhow!("bad input: {e:?}"))?;
    let route = HonkEpoch::compiled_in().map_err(|e| anyhow::anyhow!("bad tx base VK: {e:?}"))?;
    let outcome = avm_sim_epoch::run(
        &input,
        &route,
        &avm_sim_chonk::host::ArkworksPairing::new(),
        &avm_sim_crypto::advice::InPlace,
    )
    .map_err(|e| anyhow::anyhow!("the program rejects the fixture: {e:?}"))?;
    let file =
        avm_sim_epoch::l1_fixture::file(&args.fixture, &outcome).map_err(anyhow::Error::msg)?;
    std::fs::write(&args.output, &file)
        .with_context(|| format!("cannot write {}", args.output.display()))?;
    println!("digest: 0x{}", hex::encode(outcome.digest));
    println!("wrote {} bytes to {}", file.len(), args.output.display());
    Ok(true)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let outcome = match &cli.command {
        Command::AvmSimulate(args) => avm_simulate(args),
        Command::GuestInput(args) => guest_input(args),
        Command::GuestRun(args) => guest_run(args),
        Command::Chonk(ChonkCommand::ExtractVk(args)) => extract_vk(args),
        Command::Chonk(ChonkCommand::Verify(args)) => chonk_verify(args),
        Command::Honk(HonkCommand::Verify(args)) => honk_verify(args),
        Command::Epoch(EpochCommand::Run(args)) => epoch_run(args),
        Command::Epoch(EpochCommand::Blobs(args)) => epoch_blobs(args),
        Command::Epoch(EpochCommand::BlobVectors(args)) => epoch_blob_vectors(args),
        Command::Epoch(EpochCommand::L1Fixture(args)) => epoch_l1_fixture(args),
        Command::Epoch(EpochCommand::TxBaseOutput(args)) => epoch_tx_base_output(args),
    };
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prover_id_parsing() {
        assert_eq!(parse_fr_hex("0x2a").ok(), Some(Fr::from_u64(42)));
        assert_eq!(parse_fr_hex("2a").ok(), Some(Fr::from_u64(42)));
        assert!(parse_fr_hex(&"ff".repeat(32)).is_err());
        assert!(parse_fr_hex("xyz").is_err());
    }
}
