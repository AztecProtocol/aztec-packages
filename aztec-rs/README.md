# aztec-rs

Aztec protocol components in Rust: the AVM fast simulator, verifiers of Chonk and UltraHonk proofs,
the IPA and KZG checks, and the epoch programs that check an epoch's transactions, with the host
tools that run them in the SP1 and ZisK zkVMs. The core crates are `no_std` + `alloc`, so that they
run as guest programs inside a RISC-V zkVM.

## The AVM simulator

`avm-simulator` executes a public transaction with the same semantics as the C++ fast simulator
(`barretenberg/cpp/src/barretenberg/vm2/simulation_helper.cpp`, `simulate_fast_with_hinted_dbs`).

**This simulator is unconstrained.** Like the C++ fast simulator, it trusts the answers of its
world-state and contract DBs: no Merkle or indexed-tree check, no bytecode hashing, no class id or
address derivation, no update check, no calldata hashing. A proof of its execution only shows that
the outputs follow from whatever the hints claimed. Constraining those facts is the next version's
work.

## Crates

| Crate | `std` | Contents |
|---|---|---|
| `aztec-crypto` | no | `Fr` (the canonical integer; multiplication through arkworks, or the zkVM's precompile with the `sp1` or `zisk` feature), Grumpkin, Poseidon2, Keccak-f[1600], SHA-256 (its compression, and the hash at once or streamed), advice (values computed outside a zkVM proof and checked inside it) |
| `aztec-core` | no | Types, generated constants, hashing, and the world-state trees checked lazily against the roots they start from |
| `avm-simulator` | no | The AVM interpreter, transaction execution, DB traits, hinted DBs and the DB over the checked trees |
| `avm-guest` | no | The guest program: encoded `GuestInput` in, encoded `GuestOutput` out (`codec`: every value in whole 64-bit words, field elements as their four limbs). Its DBs replay answers recorded by a native simulation against the hinted DBs (`db_answers`) |
| `aztec-chonk` | no | A verifier of Chonk proofs (Aztec's client IVC proofs) |
| `aztec-honk` | no | A verifier of Keccak UltraHonk rollup proofs |
| `aztec-ipa` | no | The IPA check of Grumpkin opening claims over bb's 2^15-point SRS, whose points it compiles in: one claim (bb `reduce_verify`) or a batch (`batch_verify_accumulators`), a Chonk proof's TripleIPA opening (bb `TripleIPA::reduce_verify`), the fold of either kind into one claim (a TripleIPA claim's commitments computed, or given and checked against their terms), and the SRS's fixed-base MSM |
| `aztec-ipa-srs` | yes | Writes `aztec-ipa`'s SRS data from bb's SRS file (`scripts/gen_ipa_srs.sh`; the data is not committed) |
| `aztec-epoch` | no | The epoch programs' shared code: everything above the transactions' proofs, which each route verifies |
| `aztec-epoch-honk` | no | The honk-epoch program's route: the transactions' tx base proofs, and their IPA claims through their fold |
| `aztec-epoch-chonk` | no | The chonk-epoch program's route: the transactions' Chonk proofs, verified without a tx base, and their TripleIPA openings through their fold |
| `aztec-kzg` | yes | The host's side of the epoch program's blob opening: KZG commitments and proofs with c-kzg, and the check L1's point-evaluation precompile makes |
| `aztec-wire` | yes | barretenberg-compatible msgpack decoding and encoding of the AVM simulator's inputs and outputs |
| `aztec-cli` | yes | The `aztec-rs` binary |
| `aztec-tests` | yes | Fixture, corpus parity and guest equivalence tests |
| `aztec-zisk` (`zisk/script`) | yes | The driver: executes, proves and profiles a guest ELF on an input file in ZisK through ZisK's command-line tools (see [zisk/README.md](zisk/README.md)) |
| `<program>-input-builder` (`input-builders/`) | yes | One per guest program: makes the program's input file from its raw inputs (proofs, keys, transactions), and optionally the public output the guest must commit; `input-builder-common` is what they share |

The `sp1/` and `zisk/` programs (`aztec-sp1-program`, `aztec-zisk-program`) and the SP1 host
(`aztec-sp1`) are outside the main workspace.

## Build and test

```bash
./bootstrap.sh            # build, fmt and clippy checks, constants sync check
cargo test --release      # host tests
```

The simulator's primary target is 64-bit RISC-V (`rv64im`), as SP1 and ZisK run it. Its exact build
is the SP1 guest in `sp1/` (see [sp1/README.md](sp1/README.md)), which needs SP1's toolchain.

## Running the simulator

```bash
aztec-rs avm_simulate --avm-inputs <avm_inputs.bin> [-o <dir>] [--check-public-inputs] \
                     [--skip-fee-enforcement] [--prover-id <hex>] [-v]
```

The input is the msgpack `AvmProvingInputs` that `bb avm_simulate --avm-inputs` takes. `-o`
writes `tx_simulation_result.bin`, a msgpack `TxSimulationResult` with the C++ keys.
`--check-public-inputs` compares the computed public inputs with the ones in the file. The prover id
defaults to the file's.

The guest runs natively with:

```bash
aztec-rs guest-input --avm-inputs <avm_inputs.bin> -o guest_input.bin
aztec-rs guest-run --input guest_input.bin -o guest_output.bin
```

## Constants

`crates/aztec-core/src/constants/generated.rs` is generated from the protocol's Noir constants by
`protocol/constants-codegen`, with the selection in `scripts/constants-codegen/rust.json`:

```bash
./scripts/gen_constants.sh           # regenerate
./scripts/gen_constants.sh --check   # fail if out of date (run by the bootstrap)
```

## Parity with the C++ simulator

The acceptance test runs the Rust simulator on hinted inputs recorded from the bb-prover AVM tests
and compares its public inputs with those the inputs embed, and its gas used, revert code, public tx
effect and instruction count with the C++ simulator's result on the same file.

```bash
./scripts/gen_corpus.sh corpus/avm             # run the bb-prover AVM tests, collect their inputs
node scripts/gen_cpp_results.mjs corpus/avm    # C++ TxSimulationResult next to each input
AVM_SIM_CORPUS_DIR=$PWD/corpus/avm cargo test --release -p aztec-tests -- --nocapture
```

`gen_corpus.sh` needs the labs TypeScript project built;
`gen_cpp_results.mjs` uses `@aztec-foundation/bb-avm-sim` (`barretenberg/ts/bb-avm-sim`) with the
`bb-avm-sim` binary from `BB_AVM_SIM_PATH`, by default `barretenberg/cpp/build/bin/bb-avm-sim`.
Regenerate the corpus when contracts, the transpiler or protocol constants change. Without
`AVM_SIM_CORPUS_DIR`, the parity tests run on the public transactions of the committed epoch
fixture (`testdata/epoch`) only.

## SP1

`sp1/` runs the guest as an [SP1](https://github.com/succinctlabs/sp1) 6.10.0 program and measures
it: cycle counts per transaction, per stage, per AVM instruction and per L2 gas, and CPU proving.
It also holds the proof verifiers', the honk-epoch and the IPA programs' guests. It is outside the
main workspace and needs SP1's toolchain; `scripts/sp1.sh` wraps its commands.
See [sp1/README.md](sp1/README.md).

## ZisK

`zisk/` runs the same guest as a [ZisK](https://github.com/0xPolygonHermez/zisk) 1.4.0-alpha program,
with the same precompile (256-bit modular multiplication) and the same advice (field inverses
computed outside the proof), and measures it in ZisK's emulator and GPU and CPU provers. It also
holds the proof verifiers' and the epoch programs' guests. The guests need ZisK's toolchain and are
outside the main workspace; the driver and the input builders (`input-builders/`) are inside it.
`scripts/zisk.sh` and `scripts/input_builder.sh` wrap their commands, and
`scripts/zisk_runpod_prepare.sh` bundles programs and their inputs for a GPU machine. See
[zisk/README.md](zisk/README.md).
