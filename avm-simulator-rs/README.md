# avm-simulator-rs

A Rust implementation of the AVM fast simulator. It executes a public transaction with the same
semantics as the C++ fast simulator (`barretenberg/cpp/src/barretenberg/vm2/simulation_helper.cpp`,
`simulate_fast_with_hinted_dbs`), and its core is `no_std` + `alloc` so that it can run as a guest
program inside a RISC-V zkVM.

**This simulator is unconstrained.** Like the C++ fast simulator, it trusts the answers of its
world-state and contract DBs: no Merkle or indexed-tree check, no bytecode hashing, no class id or
address derivation, no update check, no calldata hashing. A proof of its execution only shows that
the outputs follow from whatever the hints claimed. Constraining those facts is the next version's
work.

## Crates

| Crate | `std` | Contents |
|---|---|---|
| `avm-sim-crypto` | no | `Fr` (the canonical integer; multiplication through arkworks, or the zkVM's precompile with the `sp1` or `zisk` feature), Grumpkin, Poseidon2, Keccak-f[1600], SHA-256 compression, advice (values computed outside a zkVM proof and checked inside it) |
| `avm-sim-core` | no | Types, generated constants, interpreter, transaction execution, DB traits, hinted DBs, public inputs |
| `avm-sim-guest` | no | The guest program: encoded `GuestInput` in, encoded `GuestOutput` out (`codec`: every value in whole 64-bit words, field elements as their four limbs). Its DBs replay answers recorded by a native simulation against the hinted DBs (`db_answers`) |
| `avm-sim-guest-riscv` | no | Bare-metal RISC-V shim around the guest (build-only, see its README) |
| `avm-sim-wire` | yes | barretenberg-compatible msgpack decoding and encoding of the core types |
| `avm-sim-cli` | yes | The `avm-sim` binary |
| `avm-sim-tests` | yes | Fixture, corpus parity and guest equivalence tests |
| `avm-sim-zisk` (`zisk/script`) | yes | Executes and proves the guest in ZisK through ZisK's command-line tools (see [zisk/README.md](zisk/README.md)) |

## Build and test

```bash
./bootstrap.sh            # build, fmt and clippy checks, RISC-V build checks, constants sync check
cargo test --release      # host tests
./scripts/check_embedded.sh   # RISC-V builds (reports .text size) and the dependency feature guard
```

The simulator's primary target is 64-bit RISC-V (`rv64im`), as SP1 and ZisK run it. Its exact build
is the SP1 guest in `sp1/` (see [sp1/README.md](sp1/README.md)), which needs SP1's toolchain.
`scripts/check_embedded.sh` builds `avm-sim-guest-riscv` for `riscv64imac-unknown-none-elf`, the
nearest target of the pinned stable toolchain, and for `riscv32im-unknown-none-elf` as a secondary
check. It fails if any dependency of the guest library has a `std`, `asm` or `parallel` feature
enabled in the host build graph (cargo unifies features across the workspace, so a `std` crate could
otherwise change how the x86_64 tests compile the core's dependencies).

## Running the simulator

```bash
avm-sim avm_simulate --avm-inputs <avm_inputs.bin> [-o <dir>] [--check-public-inputs] \
                     [--skip-fee-enforcement] [--prover-id <hex>] [-v]
```

The input is the msgpack `AvmProvingInputs` that `bb-avm avm_simulate --avm-inputs` takes. `-o`
writes `tx_simulation_result.bin`, a msgpack `TxSimulationResult` with the C++ keys.
`--check-public-inputs` compares the computed public inputs with the ones in the file. The prover id
defaults to the file's.

The guest runs natively with:

```bash
avm-sim guest-input --avm-inputs <avm_inputs.bin> -o guest_input.bin
avm-sim guest-run --input guest_input.bin -o guest_output.bin
```

## Constants

`crates/avm-sim-core/src/constants/generated.rs` is generated from the protocol's Noir constants by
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
./scripts/gen_corpus.sh corpus                 # run the bb-prover AVM tests, collect their inputs
node scripts/gen_cpp_results.mjs corpus        # C++ TxSimulationResult next to each input
AVM_SIM_CORPUS_DIR=$PWD/corpus cargo test --release -p avm-sim-tests -- --nocapture
```

`gen_corpus.sh` needs the labs TypeScript project and `bb-avm` built, and `inotifywait`;
`gen_cpp_results.mjs` uses `@aztec-foundation/bb-avm-sim` (`barretenberg/ts/bb-avm-sim`) with the
`bb-avm-sim` binary from `BB_AVM_SIM_PATH`, by default `barretenberg/cpp/build/bin/bb-avm-sim`.
Regenerate the corpus when contracts, the transpiler or protocol constants change. Without
`AVM_SIM_CORPUS_DIR`, the parity tests run on the public transactions of the committed epoch
fixture (`testdata/epoch`) only.

## 32-bit confirmation

```bash
AVM_SIM_CORPUS_DIR=$PWD/corpus ./scripts/test_wasm32.sh
```

runs the tests on `wasm32-wasip1` under `wasmtime`, the only place where the simulator runs with a
32-bit `usize`. Results must be identical to the x86_64 run.

## SP1

`sp1/` runs the guest as an [SP1](https://github.com/succinctlabs/sp1) 6.10.0 program and measures
it: cycle counts per transaction, per stage, per AVM instruction and per L2 gas, and CPU proving.
It is outside the main workspace and needs SP1's toolchain; `scripts/sp1.sh` wraps its commands.
See [sp1/README.md](sp1/README.md).

## ZisK

`zisk/` runs the same guest as a [ZisK](https://github.com/0xPolygonHermez/zisk) 1.4.0-alpha program,
with the same precompile (256-bit modular multiplication) and the same advice (field inverses
computed outside the proof), and measures it in ZisK's emulator and CPU prover. The guest needs
ZisK's toolchain and is outside the main workspace; the host tool is inside it. `scripts/zisk.sh`
wraps their commands. See [zisk/README.md](zisk/README.md).
