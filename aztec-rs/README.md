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

`crates/` holds the guest crates (the `no_std` code that runs inside a zkVM, with the simulator and the
shared types); no input-building code is left in them, except the pairing check on arkworks behind the
`host` feature of the verifiers (`ArkworksPairing` in `aztec-chonk`). `input-builders/` holds everything
that builds a guest program's input on the host: one thin CLI per program, the epoch builder with its
sources and service, `aztec-kzg` and the IPA prover. `tools/` holds the `aztec-rs` CLI, the integration
tests and the host utilities they use. Dependencies point `tools/` -> `input-builders/` -> `crates/`.

| Crate | `std` | Contents |
|---|---|---|
| `aztec-crypto` | no | `Fr` (the canonical integer; multiplication through arkworks, or the zkVM's precompile with the `sp1` or `zisk` feature), Grumpkin, Poseidon2, Keccak-f[1600], SHA-256 (its compression, and the hash at once or streamed), advice (values computed outside a zkVM proof and checked inside it) |
| `aztec-core` | no | Types, generated constants, hashing, and the world-state trees checked lazily against the roots they start from |
| `avm-simulator` | no | The AVM interpreter, transaction execution, DB traits, hinted DBs and the DB over the checked trees |
| `avm-guest` | no | One public transaction's simulation input inside an epoch (`PublicSimulationInput`), the `codec` of the epoch's frames (every value in whole 64-bit words, field elements as their four limbs), and the DBs that record and replay the answers of a native simulation (`db_answers`) |
| `aztec-chonk` | no | A verifier of Chonk proofs (Aztec's client IVC proofs) |
| `aztec-honk` | no | A verifier of Keccak UltraHonk rollup proofs |
| `aztec-ipa` | no | The IPA check of Grumpkin opening claims over bb's 2^15-point SRS, whose points it compiles in: one claim (bb `reduce_verify`) or a batch (`batch_verify_accumulators`), a Chonk proof's TripleIPA opening (bb `TripleIPA::reduce_verify`), the fold of either kind into one claim (a TripleIPA claim's commitments computed, or given and checked against their terms), and the SRS's fixed-base MSM |
| `aztec-ipa-srs` (`tools/`) | yes | Writes `aztec-ipa`'s SRS data from bb's SRS file (`scripts/gen_ipa_srs.sh`; the data is not committed) |
| `aztec-epoch` | no | The epoch programs' shared code: everything above the transactions' proofs, which each route verifies |
| `aztec-epoch-chonk` | no | The chonk-epoch program's route: the transactions' Chonk proofs, verified without a tx base, and their TripleIPA openings through their fold |
| `aztec-wire` (`tools/`) | yes | barretenberg-compatible msgpack decoding and encoding of the AVM simulator's inputs and outputs |
| `aztec-epoch-builder` (`input-builders/`) | yes | The host's epoch input builder: drives the epoch program's stepper with recording readers, from the epoch's blocks, to make the chonk-epoch program's input; the chonk-epoch route it runs with (each transaction's Chonk proof prepared, the fold of their openings proved) |
| `aztec-ipa-prover` (`input-builders/`) | yes | The IPA prover of folded claims and of TripleIPA openings, on arkworks' threads, and the slopes of the folded claim's SRS MSM |
| `aztec-epoch-sources` (`input-builders/`) | yes | The epoch builder's real sources of what lives outside the epoch: the start state from the world state database (wsdb) and the contract base from the contract database (cdb) over IPC |
| `aztec-epoch-service` (`input-builders/`) | yes | The epoch builder as a service: the `aztec-epoch-builder` binary and the generated server and client of its IPC schema |
| `aztec-kzg` (`input-builders/`) | yes | The host's side of the epoch program's blob opening: KZG commitments and proofs with c-kzg, and the check L1's point-evaluation precompile makes |
| `aztec-cli` (`tools/`) | yes | The `aztec-rs` binary |
| `aztec-tests` (`tools/`) | yes | Fixture and corpus parity tests |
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
Regenerate the corpus when contracts, the transpiler or protocol constants change. The parity tests
run only when `AVM_SIM_CORPUS_DIR` is set.

## SP1

`sp1/` holds the proof verifiers' and the IPA program's guests as [SP1](https://github.com/succinctlabs/sp1)
6.10.0 programs, and measures them: cycle counts and CPU proving. It is outside the
main workspace and needs SP1's toolchain; `scripts/sp1.sh` wraps its commands.
See [sp1/README.md](sp1/README.md).

## ZisK

`zisk/` holds the proof verifiers', the IPA and the chonk-epoch programs' guests as
[ZisK](https://github.com/0xPolygonHermez/zisk) 1.4.0-alpha programs, with ZisK's precompile for
256-bit modular multiplication and advice (field inverses computed outside the proof), and measures
them in ZisK's emulator and GPU and CPU provers. The guests need ZisK's toolchain and are
outside the main workspace; the driver and the input builders (`input-builders/`) are inside it.
`scripts/zisk.sh` and `scripts/input_builder.sh` wrap their commands, and
`scripts/zisk_runpod_prepare.sh` bundles programs and their inputs for a GPU machine. See
[zisk/README.md](zisk/README.md).
