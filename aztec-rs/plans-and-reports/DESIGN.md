# AVM Rust simulator: design and execution plan

This document is a plan for building a Rust implementation of the AVM **fast simulator**. It is written so that an engineer or agent with no prior context on this work can execute it. Paths are relative to the repository root.

## Contents

1. [Goal, scope and decisions](#1-goal-scope-and-decisions)
2. [Background: the C++ fast simulation path](#2-background-the-c-fast-simulation-path)
3. [What "same semantics" means](#3-what-same-semantics-means)
4. [Workspace layout](#4-workspace-layout)
5. [Core design](#5-core-design)
6. [The CLI](#6-the-cli)
7. [The generic guest](#7-the-generic-guest)
8. [Build and CI](#8-build-and-ci)
9. [Testing and parity strategy](#9-testing-and-parity-strategy)
10. [Milestones](#10-milestones)
11. [Next version: constraining what v0 leaves unconstrained](#11-next-version-constraining-what-v0-leaves-unconstrained)
12. [Risks and open questions](#12-risks-and-open-questions)
13. [v0 implementation notes](#13-v0-implementation-notes)
14. [Appendix A: C++ to Rust map](#appendix-a-c-to-rust-map)
15. [Appendix B: msgpack encoding rules](#appendix-b-msgpack-encoding-rules)
16. [Appendix C: reading list](#appendix-c-reading-list)

---

## 1. Goal, scope and decisions

### Goal

Build an AVM simulator in Rust that executes a public transaction with the same semantics as the C++ fast simulator, and whose core can be compiled as embedded Rust (`no_std`) so that it can later run as a guest program inside a RISC-V zkVM.

### In scope

- Fast simulation only: transaction-level execution (insertions from private, setup, app logic, teardown, fee payment, tree padding) and the full opcode interpreter.
- A `no_std` core library, with traits for the world state (merkle) DB and the contract DB.
- One DB backend: a **hinted** DB seeded from `ExecutionHints`. It trusts its hints, exactly like C++ `simulate_fast_with_hinted_dbs`.
- A `std` CLI that takes the same input file as `bb-avm avm_simulate --avm-inputs` (msgpack `AvmProvingInputs`), decodes it, seeds the hinted DBs and runs the core.
- Collection of the AVM `PublicInputs`. This is the only optional output of `TxSimulationResult` supported in the first version.
- A generic embedded guest: a `no_std` library that runs the whole simulation from a postcard-encoded input, plus a `no_std`/`no_main` RISC-V binary wrapping it. Everything is plain Rust: no precompiles or syscalls for BN254, Poseidon2, Keccak or SHA-256.

### Out of scope

- Event generation, witness generation, trace generation, proving, constraining.
- Hint **collection** (the `collect_hints` path).
- A live world-state or contract DB backend (only the traits are defined).
- Call stack metadata, debug log capture, statistics, cancellation.
- Integration with TypeScript (NAPI, IPC server).
- Constraining anything that fast simulation leaves unconstrained. That is the next version ([section 11](#11-next-version-constraining-what-v0-leaves-unconstrained)). It is required before the program is meaningful as a zkVM guest; it is only out of scope for v0.
- zkVM-specific guests and precompile-accelerated crypto backends.

### Decisions already taken

These were agreed with the requester. Do not reopen them without asking.

| Topic | Decision |
|---|---|
| Trust model | **v0** (milestones M0 to M7 of this plan) is unconstrained, exactly like C++ fast simulation: DB answers are trusted, Merkle and indexed-tree checks are not performed (world-state trees, retrieved-bytecodes tree, written-slots tree), and hashes and derivations are skipped (bytecode commitment, class id, address, calldata hash, update check). The **next version** must constrain all of them ([section 11](#11-next-version-constraining-what-v0-leaves-unconstrained)). The DB traits must allow that without touching the interpreter. |
| Code style | Idiomatic Rust. The C++ code defines the behaviour, not the structure. Whenever mirroring the C++ and writing idiomatic Rust conflict, idiomatic wins. |
| zkVM target | Agnostic core. A generic guest with all crypto in plain Rust, equivalent to a VM with no precompiles. |
| CLI input | msgpack `AvmProvingInputs` only (`{ hints, publicInputs }`). `AvmFastSimulationInputs` is not accepted until a live DB backend exists. |
| Crypto | arkworks (`ark-bn254`, `ark-grumpkin`, `ark-ff`, `ark-ec`, `default-features = false`) behind our own facade types. Keccak-f[1600] and SHA-256 compression are hand-ported. |
| Core vs CLI | The core is `no_std` and only sees typed inputs and DB traits. The CLI is `std` and owns msgpack decoding, hint unpacking and DB seeding. |
| Guest input | The host re-encodes the typed inputs with postcard. msgpack never enters the embedded build. |
| Guest testing | RISC-V targets are **build-only**. Behaviour is developed and tested on x86_64 by linking the same `no_std` core and guest library into `std` test binaries. A single `wasm32-wasip1` run of the test suite at the end of v0 confirms the results on a 32-bit target. |
| Optional outputs | Public inputs only. |
| Acceptance test | The ultimate test of v0 is the AVM bulk test (`labs/yarn-project/bb-prover/src/avm_proving_tests/avm_bulk.test.ts`): from its precomputed `avm_inputs`, the Rust simulator must show the same behaviour and produce the same outputs as the C++ simulator. Hinted inputs generated from other programs (token, AMM and the other simulator tests) extend the check. See [section 9, Level 2](#level-2-the-bulk-test-and-other-real-programs-the-acceptance-test). |
| Location | A new top-level directory with its own cargo workspace: `avm-simulator-rs/`. |

### Decisions taken by this document

These follow from the above but were not explicitly confirmed. They are cheap to change early on.

- **Heap**: "embedded" means `#![no_std]` with `alloc`. A zkVM has no allocator of its own: guest memory is a flat address space. The allocator is ordinary guest code, a `#[global_allocator]` linked into the guest binary. zkVM guest SDKs ship one (SP1 and RISC Zero both default to a bump allocator that never frees, with an opt-in allocator that can reclaim memory at a higher cycle cost), and the generic guest of this plan provides its own bump allocator. So the core may allocate, but it must behave well under an allocator that never frees: see the allocation rule in section 5.0.
- **Hand-ported hashes**: no `sha2`/`keccak` crates, so x86 tests run the exact code that RISC-V builds (those crates select CPU-specific code paths on x86).

---

## 2. Background: the C++ fast simulation path

All C++ paths below are under `barretenberg/cpp/src/barretenberg/`.

### Entry points

- `vm2/simulation_helper.cpp`
  - `simulate_fast_internal(contract_db, merkle_db, config, tx, global_variables, protocol_contracts)` builds the object graph for fast simulation and runs it. Read it to see which components fast simulation involves; the Rust core does not need the same object graph.
  - `simulate_fast_with_hinted_dbs(hints, config)` builds `HintedRawContractDB` and `HintedRawMerkleDB` from `ExecutionHints` and calls the function above. **This is the mode whose results the Rust simulator must reproduce.**
- `vm2/avm_sim_api.cpp`: `AvmSimAPI::simulate_with_hinted_dbs(AvmProvingInputs)`. Uses a default `PublicSimulatorConfig`.
- `vm2/api_avm.cpp`: `avm_simulate(inputs_path)`, the `bb-avm avm_simulate --avm-inputs <file>` command. Reads msgpack `AvmProvingInputs` and discards the result.
- `avm/avm_simulate_with_hints.cpp`: the `SimulateWithHints` IPC/FFI command. Same input, returns msgpack `TxSimulationResult`.

### Inputs and outputs

Defined in `vm2/common/avm_io.hpp` and `vm2/common/aztec_types.hpp`:

- `AvmProvingInputs { public_inputs: PublicInputs, hints: ExecutionHints }`.
- `ExecutionHints` embeds `global_variables`, `tx`, `protocol_contracts`, `starting_tree_roots`, the contract hints and the merkle hints.
- `PublicSimulatorConfig { prover_id, skip_fee_enforcement, collect_* flags, collection_limits }`.
- `TxSimulationResult { gas_used, revert_code, public_tx_effect, call_stack_metadata, logs, public_inputs, hints, stats }`.

### Object graph in fast mode

`simulate_fast_internal` mixes three kinds of components:

1. **Pure** components from `vm2/simulation/standalone/` (`PureAlu`, `PureBitwise`, `PureGreaterThan`, `PureToRadix`, `PurePoseidon2`, `PureSha256`, `PureKeccakF1600`, `PureMemoryProvider`, `PureTxBytecodeManager`, `PureExecutionComponentsProvider`, `PureContractDB`, `PureMerkleDB`, `PureWrittenPublicDataSlotsTreeCheck`, `NoopUpdateCheck`, `NoopCalldataHashingProvider`, `HybridExecution`).
2. **Shared** components from `vm2/simulation/lib/` (`SideEffectTracker`, `SideEffectTrackingDB`, `InstructionInfoDB`, `PublicInputsBuilder`, serialization, hashing helpers, hinted DBs).
3. **Gadget** components from `vm2/simulation/gadgets/` constructed with `NoopEventEmitter`s, because no pure version exists: `Execution` (the base of `HybridExecution`, holding every opcode handler), `TxExecution`, `ContextProvider`/contexts, `ContractInstanceManager`, `DataCopy`, `Ecc`, `EmitPublicLog`, `GetContractInstance`, `InternalCallStackManager`, `GasTracker`, `FieldGreaterThan`, `RangeCheck`, `MerkleCheck`, `IndexedTreeCheck`, `RetrievedBytecodesTreeCheck`.

When consulting the third group as a reference, look only at the semantics: error conditions, state changes, DB calls. Much of that code exists only to fill events and is irrelevant here.

### What fast mode leaves unconstrained

The circuit (and the witgen simulation that feeds it) proves a number of facts that fast simulation simply assumes. They all belong to one category: **unconstrained in v0, to be constrained in the next version**.

| Fact | Fast mode (and v0) | Constrained version |
|---|---|---|
| World-state reads and writes (note hash, nullifier, public data, L1-to-L2 message trees) | `PureMerkleDB` (`standalone/concrete_dbs.cpp`) uses the low-level DB answers directly. No sibling path is checked and no root is recomputed. | Membership, non-membership and insertion checks against the current roots. |
| Retrieved-bytecodes tree (the per-transaction indexed tree of class ids whose bytecode was retrieved) | `PureTxBytecodeManager` keeps a plain set and enforces the limit on unique class ids. No tree, no hashing. | Indexed-tree membership and insertion checks, with the tree root carried in the execution state. |
| Written public data slots tree (the per-transaction indexed tree of written slots) | `PureWrittenPublicDataSlotsTreeCheck` keeps a checkpointed plain set. | Indexed-tree membership and insertion checks. |
| Bytecode hashing | Skipped: the class id is used as the bytecode id. | Bytecode commitment computed with Poseidon2 over the encoded bytecode. |
| Class id derivation | Skipped. | Class id recomputed from artifact hash, private functions root and bytecode commitment. |
| Address derivation | Skipped. `ContractInstanceManager` only checks the deployment nullifier, through the unconstrained merkle DB. | Address recomputed from the contract instance. |
| Contract update check | `NoopUpdateCheck`. | Current class id checked against the update data in the public data tree. |
| Calldata hashing | `NoopCalldataHashingProvider`. | Hash of each enqueued call's calldata checked against the call request. |

v0 reproduces the fast-mode column exactly: where C++ fast mode uses a set, v0 uses a set; where it skips a hash, v0 skips it. Nothing in this table is optional in the long run. [Section 11](#11-next-version-constraining-what-v0-leaves-unconstrained) describes the next version.

### How the hinted DBs work

`vm2/simulation/lib/raw_data_dbs.cpp` and `db_types.hpp`:

- `HintedRawMerkleDB` holds the current `TreeSnapshots` (starting at `hints.starting_tree_roots`). Every query is looked up by a key that **includes the current snapshot of the relevant tree**: for example `(snapshot, tree_id, leaf_index)` for `get_leaf_value`. State-changing calls (`insert_indexed_leaves_*`, `append_leaves`) look up a hint by `(snapshot, tree_id, leaf or leaves)` and replace the snapshot with the hint's `state_after`. `pad_tree` only advances `next_available_leaf_index`. Checkpoint operations are keyed by a monotonically increasing action counter; `revert_checkpoint` checks `state_before` against the current snapshots and installs `state_after`.
- `HintedRawContractDB` keys instances, classes and bytecode commitments by `(action_counter, address or class_id)`, where the action counter counts checkpoint operations on the contract DB. `add_contracts` is a no-op.
- A missing hint throws `std::runtime_error`, which is unrecoverable.

The hints in existing dumps were recorded by the **witgen-flavoured** simulation (`simulate_for_hint_collection_internal`), which issues a superset of the DB calls made by the fast path. Consequence: a hinted DB can only answer what was asked at recording time. State changes are not a concern in practice, because they are the transaction's side effects and any correct implementation performs them in the same order with the same values. For reads, the Rust simulator must use the low-level lookups that were recorded; section 5.8 lists them per operation.

---

## 3. What "same semantics" means

The requirement is on the **AVM semantics**, not on how the C++ code implements them.

### The specification

The AVM documentation defines the semantics. Implement from it:

- `labs/yarn-project/simulator/docs/avm/README.md` and the documents it links (this is the local copy of the aztec-node simulator docs): `public-tx-simulation.md`, `enqueued-calls.md`, `state.md`, `memory.md`, `addressing.md`, `execution-lifecycle.md`, `gas.md`, `errors.md`, `external-calls.md`, `calldata-returndata.md`, `wire-format.md`, `avm-isa-quick-reference.md` and one page per instruction in `opcodes/`.
- `barretenberg/cpp/pil/vm2/docs/README.md`: the AVM circuit guide, for how the transaction-level protocol and the state trees fit together.

### The observable result

For the same `(tx, global_variables, protocol_contracts, config)` and the same DB answers, the Rust simulator must produce:

- the same `revert_code`;
- the same `gas_used` (all four components: `total_gas`, `teardown_gas`, `public_gas`, `billed_gas`);
- the same `transaction_fee`;
- the same side effects, in the same order: note hashes, nullifiers, L2-to-L1 messages, public logs, public data writes;
- the same final `TreeSnapshots`;
- therefore, the same `PublicInputs`;
- an unrecoverable error for a transaction that cannot be simulated (an unprovable transaction, a missing hint).

### Not required

The same internal steps as the C++ simulator, the same order of internal checks where the order is not observable, the same decomposition into components, identical error messages, logging, call stack metadata, debug logs, statistics, performance.

### Role of the C++ code

The C++ fast simulator is the reference implementation, not the specification. Use it for three things:

- to resolve what the documentation leaves open (exact failure conditions, bounds, rounding of gas);
- as the source of data tables and wire formats (sections 5.2 and 5.3);
- as the oracle of the acceptance test ([section 9, Level 2](#level-2-the-bulk-test-and-other-real-programs-the-acceptance-test)).

If the documentation and the C++ simulator disagree on an observable result, v0 must reproduce the C++ result, because the acceptance test compares against it. Report the disagreement so that one of the two gets fixed.

---

## 4. Workspace layout

```
avm-simulator-rs/
├── Cargo.toml                 # workspace; resolver = "2"; default-members excludes the riscv bin
├── Cargo.lock
├── rust-toolchain.toml        # same channel as avm-transpiler/rust-toolchain.toml
├── bootstrap.sh               # modelled on avm-transpiler/bootstrap.sh
├── README.md
├── scripts/
│   ├── check_embedded.sh      # RISC-V build-only checks + dependency feature guard
│   ├── test_wasm32.sh         # final 32-bit confirmation run under wasmtime
│   ├── gen_corpus.sh          # precomputes avm_inputs from the bb-prover AVM tests (bulk, token, AMM, ...)
│   ├── gen_cpp_results.mjs    # C++ TxSimulationResult for each corpus input, via @aztec-foundation/bb-avm-sim
│   └── gen_constants.sh       # regenerates constants via protocol/constants-codegen
├── crates/
│   ├── avm-sim-crypto/        # no_std. Fr facade, Grumpkin, Poseidon2, Keccak-f1600, SHA-256 compression
│   ├── avm-sim-core/          # no_std + alloc. Types, interpreter, tx execution, DB traits, hinted DBs
│   ├── avm-sim-guest/         # no_std + alloc lib. postcard GuestInput -> simulate -> GuestOutput
│   ├── avm-sim-guest-riscv/   # no_std + no_main bin. Platform shim around avm-sim-guest
│   ├── avm-sim-wire/          # std lib. msgpack wire types mirroring avm_io.hpp, conversions to core types
│   ├── avm-sim-cli/           # std bin `avm-sim`
│   └── avm-sim-tests/         # std. Fixture and corpus parity tests (x86_64; wasm32-wasip1 for the final confirmation run)
└── testdata/                  # small committed fixtures (or references to existing ones)
```

Dependency rules:

- `avm-sim-crypto`, `avm-sim-core`, `avm-sim-guest`, `avm-sim-guest-riscv` are `#![no_std]`. They must never depend on a crate that requires `std`, and must never enable a `std`, `asm` or `parallel` feature of any dependency.
- `avm-sim-core` depends on `avm-sim-crypto`, `serde` (`default-features = false`, `derive`, `alloc`) and nothing else unless justified.
- `avm-sim-guest` adds `postcard` (`default-features = false`, `alloc`). Check postcard's default features before use: they pull in `heapless`, which is not wanted.
- `avm-sim-wire` and `avm-sim-cli` may use `std` crates (`rmp-serde` or `rmpv`, `clap`, `anyhow`, `hex`).
- No crate in the workspace depends on the Noir submodule or on barretenberg.

Lints for the `no_std` crates: `#![forbid(unsafe_code)]` everywhere except the RISC-V platform shim; deny `clippy::unwrap_used`, `clippy::expect_used`, `clippy::panic` and `clippy::indexing_slicing` in non-test code of `avm-sim-core` (use `get`, checked conversions and `Result`).

---

## 5. Core design

### 5.0 Code style: idiomatic Rust

The AVM documentation is the specification (section 3). The C++ sources are a reference implementation of it; they are not a template for structure. This section and Appendix A name C++ files so the implementer knows where to look when a question comes up; "port" always means "reproduce the behaviour", and module names given here are suggestions.

Write the code a Rust engineer would write from the specification:

- Model with the type system: enums with exhaustive `match` for opcodes, decoded instructions, tags and errors; newtypes where they prevent mixing up values (addresses, class ids, memory addresses, gas); `Option` and `Result` with `?`; `From`/`TryFrom` for conversions.
- No transliteration of the C++ object graph. There are no event emitters, no `*Interface`/`*Provider`/`*Manager` hierarchy, no getters and setters for their own sake, no shared pointers. Use ownership and borrowing; pass state explicitly.
- Traits only where there is more than one implementation: the DB boundary and nothing else in v0. Everything else is concrete types and static dispatch.
- Prefer decoded, typed data over generic containers. For example, an instruction can decode into an enum variant with typed operands rather than an opcode plus a vector of operands.
- When a choice has to be made between resembling the C++ and being idiomatic, idiomatic wins.

The same freedom applies to the steps the code takes, not only to its structure. Only the AVM semantics matter ([section 3](#3-what-same-semantics-means)). The Rust simulator does not need to perform the same internal steps as the C++ one, in the same order, or split the work the same way. Where several implementations respect the documented semantics, choose the simplest.

A few constraints remain. None of them comes from how the C++ code is written:

- **Hinted data.** A hinted DB can only answer the questions that were asked when the hints were recorded, in the tree state in which they were asked. Section 5.8 lists the low-level lookup behind each state operation. Do not touch the DB for an operation that the semantics say does not happen (for example, an instruction that runs out of gas before executing).
- **Allocation rule.** Guest allocators typically never free. Heap use must be proportional to the size of the state (memory cells written, bytecode, hints, side effects), not to the number of instructions executed. In practice: no heap allocation on the per-instruction path (no per-instruction `Vec` of operands, no cloning of bytecode or calldata per step).
- **No panics** in the `no_std` crates on any input.
- **Bounded native stack.** Prefer an explicit stack of call contexts over native recursion for nested calls, so guest stack use does not grow with call depth.

### 5.1 Field and crypto facade (`avm-sim-crypto`)

No code outside this crate may name an arkworks type. This is what allows a different backend (a hand-written field, or a zkVM-accelerated one) to replace arkworks later through a cargo feature.

**`Fr`**: newtype over `ark_bn254::Fr` (the same field as C++ `FF`).

- Constructors: `from_u64`, `from_u128`, `from_bool`, `from_be_bytes_canonical(&[u8; 32]) -> Option<Fr>` (rejects values `>= p`, matching the C++ msgpack decoder), `from_be_bytes_reduce`.
- Conversions: `to_be_bytes() -> [u8; 32]`, `to_canonical_limbs() -> [u64; 4]`, truncating conversions to `u128`/`u64`/`u32`/`u8`/`bool` that take the low bits of the canonical integer (C++ `static_cast<uintN>(uint256_t(ff))`).
- Arithmetic: `+ - *`, negation, `inverse() -> Option<Fr>`, `is_zero`.
- Numeric comparison: `lt`, `gt` on canonical integers. Do **not** derive `Ord` on `Fr`: arkworks' ordering converts out of Montgomery form on every comparison, and a derived order would also be confused with numeric order.
- **`FrKey([u64; 4])`**: canonical limbs, `Ord + Eq + Copy`, used as map keys. Convert once when seeding or querying a map.
- `serde`: 32 big-endian bytes as a fixed-size array; deserialization rejects non-canonical values.

**Grumpkin**: `Point { x: Fr, y: Fr, is_infinity: bool }`, with infinity normalised to `(0, 0)` as in `vm2/common/standard_affine_point.hpp`. Operations: `is_on_curve`, `add`. Backed by `ark_grumpkin` (base field is BN254 `Fr`). Scalar multiplication and the generator are needed only for address derivation (section 11); implement `mul` only when that milestone starts.

**Poseidon2**: `permutation([Fr; 4]) -> [Fr; 4]` and `hash(&[Fr]) -> Fr`.

- Port from `crypto/poseidon2/` (`poseidon2_permutation.hpp`, `poseidon2_params.hpp`, `sponge/`). The sponge construction (rate, capacity IV, absorb and squeeze rules) must match `crypto::Poseidon2<Poseidon2Bn254ScalarFieldParams>::hash` exactly.
- The round constants also exist in Rust at `noir/noir-repo/acvm-repo/bn254_blackbox_solver/src/poseidon2_constants.rs`. Copy the values; do not depend on that crate (it requires `std`).
- Test vectors: `crypto/poseidon2/poseidon2.test.cpp` and `poseidon2_permutation.test.cpp`.

**Keccak-f[1600]**: `keccakf1600(&mut [u64; 25])`. Hand-port; reference `crypto/keccak/keccakf1600.cpp`. Vectors: `vm2/simulation/standalone/pure_keccakf1600.test.cpp`.

**SHA-256 compression**: `sha256_compression(state: &[u32; 8], input: &[u32; 16]) -> [u32; 8]`. Port from `vm2/simulation/lib/sha256_compression.cpp`. Vectors: `vm2/simulation/standalone/pure_sha256.test.cpp`.

### 5.2 Types and constants

**Types** (`avm-sim-core::types`): port `vm2/common/aztec_types.hpp` and the input/output structures of `vm2/common/avm_io.hpp` (`Tx`, `ExecutionHints` and every hint struct, `PublicInputs`, `PublicSimulatorConfig` reduced to the supported fields, `TxSimulationResult` reduced to the supported fields, `GasUsed`, `RevertCode`, `PublicTxEffect`). Merkle types come from `crypto/merkle_tree/indexed_leaf.hpp` and `response.hpp` (`IndexedLeaf`, `NullifierLeafValue`, `PublicDataLeafValue`, `LeafUpdateWitnessData`, `SequentialInsertionResult`, `GetLowIndexedLeafResponse`) and `world_state_reference/merkle_tree_id.hpp` (`MerkleTreeId`).

- All VM quantities use explicit widths (`u8`, `u16`, `u32`, `u64`, `u128`), never `usize`. `usize` appears only for indexing, through checked conversions. The eventual target includes 32-bit RISC-V, and C++ already had a bug of this class on wasm32 (see the comment in `avm/avm_ffi.test.cpp`).
- Fixed-size arrays in `PublicInputs` are larger than what `serde` derives for. Use `Vec<T>` with the length enforced on construction and on deserialization, or a small custom `serde` helper.
- Core types derive `serde::{Serialize, Deserialize}` with the plain derived shape. That shape is used by postcard. **Do not** put msgpack-specific representations on core types: postcard is not self-describing, so adaptors that rely on `deserialize_any` (needed for msgpack, see Appendix B) do not work with it. msgpack lives in `avm-sim-wire`.

**Constants** (`avm-sim-core::constants`): generated, not hand-written.

- `protocol/constants-codegen` already supports Rust output: `protocol/constants-codegen/scripts/generate.sh --rust <output.rs> [--selection <selection.json>]`. Values that fit `u128` become `pub const NAME: u128`; larger ones become hex `&str`.
- `scripts/gen_constants.sh` runs it with a selection file covering what the simulator needs: `AVM_.*`, `MEM_TAG_.*`, `MAX_.*` limits, tree heights, `DOM_SEP__.*`, protocol contract addresses, public log and fee-related constants. Build the selection by collecting every constant referenced by the ported C++ files.
- Commit the generated file with a generated-file header and add a check that it is in sync (model on how C++ regenerates `aztec/aztec_constants.hpp` in `barretenberg/cpp/CMakeLists.txt` and `barretenberg/cpp/scripts/remake-constants.sh`). `cargo build` must not require node.
- A small hand-written module re-exports the constants with the types the code needs (`u32`, `u64`, `usize`, `Fr`).

### 5.3 Instruction set

- `opcodes`: `WireOpCode` and `ExecutionOpCode` from `vm2/common/opcodes.{hpp,cpp}`.
- `instruction_spec`: from `vm2/common/instruction_spec.{hpp,cpp}`. Per wire opcode: execution opcode, size in bytes, tag operand index. Per execution opcode: number of addresses, gas costs (`opcode_gas`, `base_da`, `dyn_l2`, `dyn_da`), register info (inputs with optional expected tags, output). Skip `op_dc_selectors` and `dyn_gas_id`: they exist only for the circuit.
- `serialization`: from `vm2/simulation/lib/serialization.{hpp,cpp}`. Wire formats (operand type list per wire opcode), `deserialize_instruction(bytecode, pc)` with its four error kinds (`PC_OUT_OF_RANGE`, `OPCODE_OUT_OF_RANGE`, `INSTRUCTION_OUT_OF_RANGE`, `TAG_OUT_OF_RANGE`), and `check_tag`.
- Use `const` arrays indexed by the opcode byte instead of hash maps.
- `avm-transpiler/src/opcodes.rs` already has a Rust copy of the wire opcode enum. Do not depend on the transpiler (it pulls in the Noir compiler). Keep an independent copy and let the parity tests catch drift.

### 5.4 Values, memory, addressing

- `tagged_value`: `enum TaggedValue { U1, U8, U16, U32, U64, U128, FF }` and its arithmetic, from `vm2/common/tagged_value.{hpp,cpp}` and `uint1.hpp`. Integer operations wrap at the tag width; use explicit `wrapping_*` and `checked_*` operations. Division by zero, tag mismatch and invalid tag are errors, not panics.
- `alu`, `bitwise`: from `standalone/pure_alu.cpp` and `standalone/pure_bitwise.cpp`.
- `memory`: from `standalone/pure_memory.hpp`. A sparse store over 32-bit addresses whose default value is `FF(0)`. Start with a `BTreeMap<u32, TaggedValue>` behind a small `Memory` type (`get`, `set`, `is_valid_address`); a paged layout is a later optimisation and must not change the API.
- `addressing`: from `standalone/pure_addressing.cpp` and `vm2/common/addressing.hpp`. Relative then indirect resolution, with base address read from `mem[0]` at most once per instruction.

### 5.5 Gas

From `vm2/common/gas.cpp` (`compute_addressing_gas`) and `gadgets/gas_tracker.cpp` (`consume_gas`, `compute_gas_limit_for_call`). Intermediate sums are computed in `u64` and compared against the limit before being stored back as `u32`.

### 5.6 Execution

Implement the interpreter from the documented semantics, not from the C++ code. The specification is in the simulator docs: `execution-lifecycle.md` (initialisation, program counter rules, halting, when gas is charged), `gas.md`, `errors.md`, `memory.md`, `addressing.md`, `external-calls.md`, `calldata-returndata.md`, `wire-format.md`, and one page per instruction under `opcodes/`, indexed by `avm-isa-quick-reference.md`.

The Rust interpreter does not have to take the same steps as the C++ one. As long as the instruction semantics are respected, the code can be organised differently, and the simplest organisation is preferred. The acceptance test of section 9 decides whether the semantics were respected.

The C++ reference for this part is `gadgets/execution.{hpp,cpp}` (one handler per instruction) with the loop in `standalone/hybrid_execution.cpp`. Read a handler when a doc page leaves a case open, typically the exact failure conditions of an instruction or the bounds on a memory range.

Notes:

- Coverage checklist. Every instruction in `avm-isa-quick-reference.md` must be implemented. For reference, the corresponding C++ handlers are: `add`, `sub`, `mul`, `div`, `fdiv`, `eq`, `lt`, `lte`, `op_not`, `shl`, `shr`, `cast`, `get_env_var`, `set`, `mov`, `call`, `static_call`, `cd_copy`, `rd_copy`, `rd_size`, `ret`, `revert`, `jump`, `jumpi`, `internal_call`, `internal_return`, `keccak_permutation`, `debug_log`, `success_copy`, `and_op`, `or_op`, `xor_op`, `sload`, `sstore`, `note_hash_exists`, `nullifier_exists`, `emit_nullifier`, `get_contract_instance`, `emit_note_hash`, `l1_to_l2_message_exists`, `poseidon2_permutation`, `ecc_add`, `to_radix_be`, `emit_public_log`, `send_l2_to_l1_msg`, `sha256_compression`. Plus call entry, call exit and exceptional halt (`handle_enter_call`, `handle_exit_call`, `handle_exceptional_halt`) and the register read, tag validation and write rules (`set_and_validate_inputs`, `set_output`).
- DEBUGLOG is still an instruction: it is charged gas and can fail as documented, even though v0 records nothing.
- Nested calls: prefer an explicit stack of call contexts over native recursion (section 5.0).
- C++ references for the supporting pieces, to consult as needed: `context` (`gadgets/context.{hpp,cpp}`, `context_provider.cpp`), `internal_call_stack` (`gadgets/internal_call_stack_manager.cpp`), `data_copy` (`gadgets/data_copy.cpp`), `ecc` (the memory-facing `add` in `gadgets/ecc.cpp`), `to_radix` (`standalone/pure_to_radix.cpp`, `vm2/common/to_radix.{hpp,cpp}`), `emit_public_log` (`gadgets/emit_public_log.cpp`), `get_contract_instance` (`gadgets/get_contract_instance.cpp`), `bytecode_manager` (`standalone/pure_bytecode_manager.cpp`), `contract_instance_manager` (`gadgets/contract_instance_manager.cpp`).
- `FieldGreaterThan`, `RangeCheck` and `PureGreaterThan` reduce to plain comparisons on canonical integers.
- Retrieved bytecodes: v0 tracks the class ids retrieved in the transaction with a plain set and enforces the limit on unique class ids, as `PureTxBytecodeManager` does. The tree itself (`RetrievedBytecodesTreeCheck` on top of `IndexedTreeCheck` and `MerkleCheck`) and bytecode hashing are in the unconstrained category of [section 2](#what-fast-mode-leaves-unconstrained): v0 does not implement them, and the next version must. Keep the retrieval logic in one place so that the constrained tree can replace the set without touching the interpreter.
- No instruction cache is needed. Decoding on every fetch is the simplest option; add a cache only if measurements justify it.

### 5.7 Transaction execution

The transaction-level semantics are specified in `public-tx-simulation.md` and `enqueued-calls.md`. As with the interpreter, implement from the documentation and keep the code simple. The C++ reference is `gadgets/tx_execution.cpp` (`simulate`, `insert_non_revertibles`, `insert_revertibles`, `emit_nullifier`, `emit_note_hash`, `emit_l2_to_l1_message`, `pay_fee`, `pad_trees`, `cleanup`) and `gadgets/tx_context.hpp`. In summary:

1. `gas_used = tx.gas_used_by_private`.
2. Insert non-revertible side effects. Any failure here is unrecoverable.
3. Setup: execute each setup call with the tx gas limit. A failed setup call is unrecoverable.
4. Create a checkpoint on the merkle DB and on the contract DB.
5. Insert revertible side effects, then execute each app-logic call. A side-effect limit error or a failed call sets `APP_LOGIC_REVERTED`, reverts both checkpoints and creates new ones. A nullifier collision while inserting private nullifiers is unrecoverable.
6. `fee = fee_per_da_gas * da_gas + fee_per_l2_gas * l2_gas`, computed in the field from the gas used so far.
7. Teardown (if present): its own gas limit, start gas zero, receives `fee`. On success commit both checkpoints. On failure set `TEARDOWN_REVERTED` or `BOTH_REVERTED` and revert both checkpoints. If there is no teardown call the commit still happens.
8. `pay_fee`, `pad_trees`, `cleanup`.
9. Compute the four `GasUsed` components with the formulas at the end of `TxExecution::simulate`.

Before any of this, `simulate_fast_internal` rejects a transaction with no non-revertible nullifier.

### 5.8 DB traits

`avm-sim-core::db`. The C++ counterpart is `vm2/simulation/interfaces/db.hpp`.

The low-level operations are fixed by the data, not by the C++ interface: `ExecutionHints` has one hint kind per operation (sibling path, low indexed leaf, leaf preimage, leaf value, sequential insert, append leaves, checkpoint actions), so the trait must expose the same operations for the hinted backend to be implementable. A live backend and the constraining wrapper of section 11 implement the same traits. Names and signatures are free; the sketch below shows the required capabilities, not a required shape (for instance, the per-tree methods can become one generic method).

```rust
pub trait ContractDb {
    fn get_contract_instance(&self, address: &AztecAddress) -> Result<Option<ContractInstance>, DbError>;
    fn get_contract_class(&self, class_id: &ContractClassId) -> Result<Option<ContractClass>, DbError>;
    fn get_bytecode_commitment(&self, class_id: &ContractClassId) -> Result<Option<Fr>, DbError>;
    fn add_contracts(&mut self, data: &ContractDeploymentData) -> Result<(), DbError>;
    fn create_checkpoint(&mut self) -> Result<(), DbError>;
    fn commit_checkpoint(&mut self) -> Result<(), DbError>;
    fn revert_checkpoint(&mut self) -> Result<(), DbError>;
}

pub trait LowLevelMerkleDb {
    fn get_tree_roots(&self) -> TreeSnapshots;
    fn get_sibling_path(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<SiblingPath, DbError>;
    fn get_low_indexed_leaf(&self, tree: MerkleTreeId, value: &Fr) -> Result<GetLowIndexedLeafResponse, DbError>;
    fn get_leaf_value(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError>;
    fn get_leaf_preimage_public_data_tree(&self, leaf_index: u64) -> Result<IndexedLeaf<PublicDataLeafValue>, DbError>;
    fn get_leaf_preimage_nullifier_tree(&self, leaf_index: u64) -> Result<IndexedLeaf<NullifierLeafValue>, DbError>;
    fn insert_indexed_leaves_public_data_tree(&mut self, leaf: &PublicDataLeafValue)
        -> Result<SequentialInsertionResult<PublicDataLeafValue>, DbError>;
    fn insert_indexed_leaves_nullifier_tree(&mut self, leaf: &NullifierLeafValue)
        -> Result<SequentialInsertionResult<NullifierLeafValue>, DbError>;
    fn append_leaves(&mut self, tree: MerkleTreeId, leaves: &[Fr]) -> Result<(), DbError>;
    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError>;
    fn create_checkpoint(&mut self) -> Result<(), DbError>;
    fn commit_checkpoint(&mut self) -> Result<(), DbError>;
    fn revert_checkpoint(&mut self) -> Result<(), DbError>;
    fn get_checkpoint_id(&self) -> u32;
}
```

Every method that can miss a hint returns `Result`; a `DbError` is unrecoverable. `get_debug_function_name` is not ported.

The high-level DB is a concrete type, generic over `M: LowLevelMerkleDb`, combining:

- `PureMerkleDB` (`standalone/concrete_dbs.cpp`): storage read/write, nullifier exists/write (with and without siloing), note hash exists/write (plain, siloed, unique), L1-to-L2 message exists, tree padding, the per-checkpoint stack of tree counters, and checkpoint propagation to the written-slots set;
- `SideEffectTrackingDB` and `SideEffectTracker` (`lib/side_effect_tracking_db.cpp`, `lib/side_effect_tracker.cpp`): the checkpointed record of side effects, including storage writes squashed by slot while preserving first-insertion order;
- `PureWrittenPublicDataSlotsTreeCheck` (`standalone/written_public_data_slots_tree_check.cpp`): a checkpointed set of written leaf slots (a plain set in v0; an indexed tree with constrained checks in the next version);
- hashing helpers from `lib/merkle.cpp` (`unconstrained_compute_leaf_slot`, `unconstrained_silo_nullifier`, `unconstrained_silo_note_hash`, `unconstrained_make_unique_note_hash`) and the functions they call in `aztec/contract_hashing.hpp` and `aztec/aztec_hash_policy.hpp`.

The simulator is generic over `C: ContractDb` and `M: LowLevelMerkleDb`. No `dyn`.

**Low-level lookups per operation.** This is the one place where the Rust code must match what the C++ fast path does, because the hinted DB can only answer the lookups that were recorded:

| State operation | Low-level lookups |
|---|---|
| Storage read (SLOAD, fee payer balance) | Low indexed leaf in the public data tree for the leaf slot. If present, the leaf preimage at that index gives the value; otherwise the value is 0. |
| Storage write (SSTORE, fee payment) | Sequential insert of `(leaf_slot, value)` into the public data tree. |
| Nullifier exists (NULLIFIEREXISTS, contract deployment check) | Low indexed leaf in the nullifier tree for the siloed nullifier; the answer is its `already_present` flag. |
| Nullifier write | Low indexed leaf for the collision check, then sequential insert into the nullifier tree. |
| Note hash exists, L1-to-L2 message exists | Leaf value at the given index, compared with the given value. |
| Note hash write | Append of one leaf (the unique note hash) to the note hash tree. |
| Tree padding | `pad_tree` on the note hash and nullifier trees. No hint involved. |
| Checkpoints | Create, commit and revert on both DBs, at the points where the semantics create or discard a revertible scope. |
| Contract instance, class | Lookup by address or class id, valid for the current contract-DB checkpoint action counter. |

Sibling path hints are present in the inputs but v0 does not use them.

### 5.9 Hinted DBs

`avm-sim-core::hinted_db`, ported from `lib/raw_data_dbs.cpp` and `lib/db_types.hpp`: `HintedContractDb::new(&ExecutionHints)` and `HintedMerkleDb::new(&ExecutionHints)`.

- Maps are `BTreeMap`s keyed by tuples built from `FrKey`, tree id and integers. The `append_leaves` key includes the full list of leaves.
- Reproduce the key structure exactly, including which lookups include the tree id and which do not (`get_leaf_preimage_*` keys are `(snapshot, index)`).
- Reproduce the checkpoint bookkeeping and its consistency checks: old and new checkpoint ids against the stack, `state_before` on revert.
- `pad_tree` needs no hint.
- Both live in the core, not in the CLI, because the guest seeds them too.

### 5.10 Public inputs

`avm-sim-core::public_inputs`, ported from `lib/public_inputs_builder.cpp`: `extract_inputs` before execution (reads start tree snapshots from the low-level DB) and `extract_outputs` after (end tree snapshots, `end_gas_used = billed_gas`, fee, `reverted`, accumulated data and lengths). `PublicInputs::to_columns` (`vm2/common/avm_io.cpp`) is not needed until a guest commits to public inputs in column form; leave it out of the first version.

### 5.11 Error model

C++ uses exceptions for three different things. In Rust they are three types:

| Tier | C++ | Rust | Effect |
|---|---|---|---|
| Opcode error | `BytecodeRetrievalError`, `InstructionFetchingError`, `AddressingException`, `RegisterValidationException`, `OutOfGasException`, `OpcodeExecutionException` (and what the handlers convert into it) | `OpcodeError` enum | Exceptional halt of the current context: all its gas is consumed and its state changes are discarded. |
| Phase revert | `TxExecutionException` | `TxRevert` | Handled in `TxExecution::simulate`: sets the revert code and rolls back to the post-setup checkpoint. |
| Unrecoverable | anything else (`std::runtime_error` from a missing hint, `NullifierCollisionException` during private insertions, failed `BB_ASSERT`, failed setup) | `SimulationError` enum | The simulation returns `Err`. The CLI exits non-zero; the guest aborts. |

Rules:

- Handlers return `Result<(), StepError>` where `StepError` is either `Halt(OpcodeError)` or `Fatal(SimulationError)`. Only the execution loop converts `Halt` into an exceptional halt.
- `errors.md` lists the opcode errors, and `public-tx-simulation.md` says which failures revert a phase and which make the transaction unprovable. Where they are silent, the C++ classification decides (a failed `BB_ASSERT` on the fast path is unrecoverable).
- Which opcode error is reported when several conditions fail at once is not observable (every exceptional halt consumes all gas and discards the context's changes), so the checks can be made in whatever order is simplest, provided no DB lookup is made for an instruction that fails (section 5.0).
- No `String` building in the core for errors. Enums with small payloads are enough; nothing consumes the messages.
- No panics on any path reachable from input data. A panic in the core is a bug.

### 5.12 Public API of the core

```rust
pub struct SimulationConfig {
    pub prover_id: Fr,
    pub skip_fee_enforcement: bool,
    pub collect_public_inputs: bool,
}

pub struct TxSimulationResult {
    pub gas_used: GasUsed,
    pub revert_code: RevertCode,
    pub public_tx_effect: PublicTxEffect,
    pub public_inputs: Option<PublicInputs>,
}

pub fn simulate_fast<C: ContractDb, M: LowLevelMerkleDb>(
    contract_db: &mut C,
    merkle_db: &mut M,
    config: &SimulationConfig,
    tx: &Tx,
    global_variables: &GlobalVariables,
    protocol_contracts: &ProtocolContracts,
) -> Result<TxSimulationResult, SimulationError>;

pub fn simulate_fast_with_hinted_dbs(
    hints: &ExecutionHints,
    config: &SimulationConfig,
) -> Result<TxSimulationResult, SimulationError>;
```

`public_tx_effect` is built as in `extract_public_tx_effect` in `simulation_helper.cpp`.

---

## 6. The CLI

Binary `avm-sim` (`avm-sim-cli`), `std`.

### `avm_simulate`

Mirrors `bb-avm avm_simulate`:

```
avm-sim avm_simulate --avm-inputs <path> [-o <dir>] [--check-public-inputs]
                     [--skip-fee-enforcement] [--prover-id <hex>] [-v]
```

- `--avm-inputs` defaults to `./target/avm_inputs.bin`, as in `bb/cli.cpp`.
- Reads the file, decodes msgpack `AvmProvingInputs` through `avm-sim-wire`, converts to core types, calls `simulate_fast_with_hinted_dbs`.
- `prover_id` defaults to `publicInputs.proverId` from the input file, so that computed public inputs can be compared against the file. `--prover-id` overrides it.
- `-o <dir>` writes `tx_simulation_result.bin`: msgpack `TxSimulationResult` with the same keys as C++ (`gasUsed`, `revertCode`, `publicTxEffect`, `callStackMetadata` and `logs` as empty arrays, `publicInputs`, `hints` nil, `stats` as a map that is empty or holds only `total_instructions_executed`).
- `--check-public-inputs` compares the computed `PublicInputs` with `publicInputs` from the input file, field by field, and prints the first differences.
- Exit code: `0` when the simulation completed, whatever the revert code; non-zero on a decode error, an unrecoverable simulation error, or a failed `--check-public-inputs`.

### `guest-input`

```
avm-sim guest-input --avm-inputs <path> -o <file> [--skip-fee-enforcement] [--prover-id <hex>]
```

Decodes the msgpack input and writes the postcard `GuestInput` blob of [section 7](#7-the-generic-guest).

### `guest-run`

```
avm-sim guest-run --input <postcard file> [-o <file>]
```

Calls `avm_sim_guest::run` natively on the blob and writes the postcard `GuestOutput`. This runs the guest logic on x86_64 without any RISC-V tooling.

### `avm-sim-wire`

- Serde structs mirroring `avm_io.hpp` field for field, with the msgpack-specific adaptors of [Appendix B](#appendix-b-msgpack-encoding-rules), and `TryFrom`/`From` conversions to and from core types.
- Encoding support only for what the CLI writes (`TxSimulationResult`, `PublicInputs`).
- Round-trip tests against the fixtures.

---

## 7. The generic guest

### `avm-sim-guest` (library, `no_std` + `alloc`)

```rust
pub struct GuestInput {
    pub format_version: u32,
    pub config: SimulationConfig,   // collect_public_inputs is always true in the guest
    pub hints: ExecutionHints,
}

pub struct GuestOutput {
    pub revert_code: RevertCode,
    pub gas_used: GasUsed,
    pub public_inputs: PublicInputs,
}

pub fn run(input: &[u8]) -> Result<alloc::vec::Vec<u8>, GuestError>;
```

`run` deserializes `GuestInput` with postcard, rejects an unknown `format_version`, builds the hinted DBs, calls `simulate_fast_with_hinted_dbs`, and serializes `GuestOutput` with postcard. All guest logic lives here so that it is exercised by native tests.

### `avm-sim-guest-riscv` (binary, `no_std` + `no_main`)

A platform shim of a few dozen lines, the only part that is not tested by execution:

- `_start` (a few lines of `global_asm!` setting the stack pointer, then a call into Rust), a linker script with a single RAM region, a bump allocator over a heap region delimited by linker symbols, and a `#[panic_handler]` that halts.
- Placeholder I/O convention, documented in the crate README: the input blob lives in a dedicated linker section as `[len: u32 LE][bytes]`, read with volatile reads so the compiler cannot fold it away; the output is written to another section as `[status: u32 LE][len: u32 LE][bytes]`. A concrete zkVM guest will replace this shim with that VM's entry point and I/O.
- Release profile for this crate: `panic = "abort"`, `lto = "fat"`, `codegen-units = 1`.
- Built for `riscv32im-unknown-none-elf` and `riscv64imac-unknown-none-elf`. Both have prebuilt `core`/`alloc` through rustup and link with the `rust-lld` shipped in the toolchain, so no external RISC-V toolchain or QEMU is needed.

Purpose of the binary: prove that the complete program, including every dependency, compiles and links for a bare-metal RISC-V target with no `std`. Record the `.text` size of the release ELF in the build output as a rough tracking metric.

---

## 8. Build and CI

- `rust-toolchain.toml`: same channel as `avm-transpiler/rust-toolchain.toml`, with `targets = ["riscv32im-unknown-none-elf", "riscv64imac-unknown-none-elf", "wasm32-wasip1"]`.
- `bootstrap.sh`: follow `avm-transpiler/bootstrap.sh` (sources `ci3/source_bootstrap`, content-hash based caching with a `.rebuild_patterns` file, `RUSTFLAGS="-Dwarnings"`, `cargo build --release --locked`, `cargo fmt --check`, `cargo clippy`). Provide `build`, `test`, `test_cmds` and `hash` in the form the other components use.
- Root `Makefile`: add `avm-simulator-rs` and `avm-simulator-rs-tests` targets next to the `avm-transpiler-*` targets and add them to the appropriate aggregate targets. The component has no dependency on barretenberg or noir; its only cross-component input is the constants generator.
- `scripts/check_embedded.sh` runs:
  1. `cargo build --release -p avm-sim-guest-riscv --target riscv32im-unknown-none-elf`
  2. `cargo build --release -p avm-sim-guest-riscv --target riscv64imac-unknown-none-elf`
  3. A feature guard: fail if, in the host build graph, any dependency of `avm-sim-core` has the `std`, `asm` or `parallel` feature enabled (inspect `cargo tree -e features`). Cargo unifies features across a workspace build, so a `std` crate could otherwise silently change how the core's dependencies are compiled in the x86 tests.
- Test target: x86_64 is the only target tests run on during development and in the regular build. Milestones M0 to M6 are validated on x86_64 alone.
- Final 32-bit confirmation (M7): `scripts/test_wasm32.sh` runs the `no_std` crates' unit tests and `avm-sim-tests` once on `wasm32-wasip1` under `wasmtime` (already used by barretenberg, see `barretenberg/cpp/scripts/wasmtime.sh`), with `CARGO_TARGET_WASM32_WASIP1_RUNNER` set and the fixture and corpus directories pre-opened. Results must be identical to x86_64. This is the only place where a 32-bit `usize` is actually executed, so keep the script in the repository for re-running after significant changes; it does not need to be part of the regular build.
- Repository conventions that apply: branch from `origin/next`; conventional commits; no hand edits to generated files; comments describe the code as it is.

---

## 9. Testing and parity strategy

The levels below build on each other. Levels 0 and 1 make development possible; **Level 2 is the one that decides whether v0 is done**: the AVM bulk test, run from precomputed inputs, must give the same behaviour and outputs as the C++ simulator.

### Level 0: component vectors

Port the inputs and expected outputs of the relevant C++ unit tests. Do not port tests that assert on events.

- Crypto: `crypto/poseidon2/poseidon2.test.cpp`, `poseidon2_permutation.test.cpp`, `vm2/simulation/standalone/pure_keccakf1600.test.cpp`, `pure_sha256.test.cpp`, `vm2/common/standard_affine_point.test.cpp`.
- Machine: `vm2/common/tagged_value.test.cpp`, `uint1.test.cpp`, `to_radix.test.cpp`, `instruction_spec.test.cpp`, `vm2/simulation/lib/serialization.test.cpp`.
- State: `vm2/simulation/lib/side_effect_tracker.test.cpp`, `side_effect_tracking_db.test.cpp`, `public_inputs_builder.test.cpp`.

### Level 1: committed fixture

`barretenberg/cpp/src/barretenberg/vm2/testing/minimal_tx.testdata.bin` is a msgpack `AvmProvingInputs`: no setup calls, one app-logic call, no teardown; one contract instance, one class, one bytecode commitment; 3 sibling path hints, 4 low-leaf hints, 2 public-data and 1 nullifier leaf preimage hints, 1 public-data and 1 nullifier sequential insert hint, one create and one commit checkpoint hint on each DB.

- Decoding test: the counts above.
- Simulation test: the computed `PublicInputs` equal the fixture's `publicInputs` in full. This is stricter than the C++ test in `avm/avm_ffi.test.cpp`, which compares a handful of fields.

`vm2/testing/tx_result_0x0244….testdata.bin` is not referenced by any test and uses an older `TxSimulationResult` shape (no `publicTxEffect`). Do not rely on it.

### Level 2: the bulk test and other real programs (the acceptance test)

**This is the ultimate test of v0.** The Rust simulator must be able to run the transaction of the AVM bulk test, from precomputed `avm_inputs`, and show the same behaviour and produce the same outputs as the C++ simulator. The bulk test executes the `AvmTest` contract's bulk function, which exercises essentially the whole instruction set. Everything else in this section supports or extends this check.

#### What is compared

For each input file, the Rust simulator runs on exactly the bytes the C++ simulator ran on, and two things must match:

1. **Public inputs.** The `publicInputs` embedded in the file were produced by the C++ simulator when the hints were collected. The `PublicInputs` computed by Rust must equal them in full (`avm-sim avm_simulate --check-public-inputs`).
2. **Simulation result.** The C++ simulator is run on the same file through `SimulateWithHints` and returns a msgpack `TxSimulationResult`. The Rust `gasUsed` (all four components), `revertCode` and `publicTxEffect` (transaction fee, note hashes, nullifiers, L2-to-L1 messages, public logs, public data writes, in order) must equal the C++ values. Public inputs alone do not cover the revert code granularity (`reverted` is a boolean) nor three of the four gas components, which is why both comparisons are needed.

The C++ result also reports `stats.total_instructions_executed`. It is not a required output of the Rust simulator, but an instruction counter is nearly free, and comparing it is the quickest way to locate a control-flow divergence.

#### Precomputing the inputs

The bulk test and its siblings live in `labs/yarn-project/bb-prover/src/avm_proving_tests/`. They run a transaction through the C++ simulator with hint and public-input collection on, and hand the resulting `AvmCircuitInputs` to `bb-avm` (`avm_proving_tester.ts`). When `BB_DEBUG_OUTPUT_DIR=<dir>` is set, each of those hand-offs first writes the inputs to disk (`bb/bb_js_debug.ts`):

- `<dir>/avm-prove-NNN/avm_inputs.bin` for proving tests,
- `<dir>/avm-check-circuit-NNN/avm_inputs.bin` for check-circuit tests.

These files are msgpack `AvmProvingInputs`: exactly what `avm-sim avm_simulate --avm-inputs` takes. They are self-contained (bytecode, hints and expected public inputs), so they are computed once and reused; regenerate them only when contracts, the transpiler or protocol constants change.

| Test (under `bb-prover/src/avm_proving_tests/`) | Program | Notes |
|---|---|---|
| `avm_bulk.test.ts` | `bulkTest` on the `AvmTest` contract | **The acceptance input.** Full proving, so slow, but the inputs are written before proving starts. |
| `avm_mega_bulk.test.ts` | `megaBulkTest` | Larger variant. Full proving. |
| `avm_check_circuit_token.test.ts` | `tokenTest` (Token contract) | Check-circuit only, faster. Several transactions. |
| `avm_check_circuit_amm.test.ts` | `ammTest` (AMM + Token contracts) | Check-circuit only. Nested calls across contracts. |
| `avm_check_circuit1.test.ts`, `2`, `3` | unhappy paths | Reverts in app logic and teardown, exceptional halts, non-existent contracts, errors during revertible insertions. |
| `avm_contract_class_limits.test.ts`, `avm_contract_updates.test.ts`, `avm_public_fee_payment.test.ts`, `avm_proven_gadgets.test.ts`, `avm_msm_*.test.ts` | targeted cases | Unique-class limit, contract updates, fee payment, hash and curve gadgets. |

Running them requires the labs TypeScript project and `bb-avm` to be built (see `barretenberg/cpp/src/barretenberg/vm2/CLAUDE.md`, and the root `CLAUDE.md` for how commands are run inside `labs/`). `scripts/gen_corpus.sh` wraps this: it runs the selected tests with `BB_DEBUG_OUTPUT_DIR` set and collects every `avm_inputs.bin` into a corpus directory under a stable name.

#### Other programs

More hinted inputs can and should be generated for verification:

- The programs above (`bulkTest`, `megaBulkTest`, `tokenTest`, `ammTest`) are shared fixtures in `labs/yarn-project/simulator/src/public/fixtures/`. The "simulator" tests in `labs/yarn-project/simulator/src/public/public_tx_simulator/apps_tests/` (`avm_test.test.ts`, `token.test.ts`, `amm.test.ts`, `avm_gadgets.test.ts`, and others) run the same fixtures and more against the C++ simulator, but with `collectHints: false`, so they do not produce hinted inputs by themselves.
- To get hinted inputs for a simulator test that has no bb-prover counterpart, run it with a tester configured with `collectHints: true` and `collectPublicInputs: true`, and serialize `new AvmCircuitInputs(result.hints, result.publicInputs).serializeWithMessagePack()`. This is what `AvmProvingTester` does. Prefer the existing bb-prover tests; a helper that has to live under `labs/` goes through the labs patch workflow, so ask before adding one.
- End-to-end tests dump inputs for every public transaction when `DUMP_AVM_INPUTS_TO_DIR` is set (`dumping_public_tx_simulator.ts`, files named `avm-circuit-inputs-tx-<hash>.bin`; see `labs/yarn-project/end-to-end/bootstrap.sh`). That variable only affects the block-building path, not the simulator tests.

Across all sources the corpus must include: reverting app logic, reverting teardown, both, nested calls with reverts, out-of-gas, contract deployment in the same transaction, the unique-class limit, and fee payment.

#### Getting the C++ result

No C++ change is needed. The foundation-owned package `@aztec-foundation/bb-avm-sim` (`barretenberg/ts/bb-avm-sim`) exposes the `bb-avm-sim` service to node, including `simulateWithHints`. A script of about ten lines produces the C++ `TxSimulationResult` for an input file:

```js
const { AvmService } = await import(pathToBbAvmSimPackage);   // barretenberg/ts/bb-avm-sim/dest/index.js
const service = await AvmService.create({ backend: 'process' }); // binary from BB_AVM_SIM_PATH
const { result } = await service.simulateWithHints({ inputs: readFileSync(inputPath) });
writeFileSync(outputPath, result);                               // msgpack TxSimulationResult
await service.destroy();
```

This was checked while writing this plan with `BB_AVM_SIM_PATH=barretenberg/cpp/build/bin/bb-avm-sim` on `minimal_tx.testdata.bin`. The C++ result for that fixture is: `revertCode` 0; `gasUsed.totalGas` and `billedGas` `{ l2Gas: 540075, daGas: 96 }`, `publicGas` `{ l2Gas: 75, daGas: 0 }`, `teardownGas` zero; `publicTxEffect` with `transactionFee` set, one nullifier and one public data write; 4 instructions executed. In the C++ result `publicInputs` and `hints` are nil, `logs` and `callStackMetadata` are empty arrays.

`scripts/gen_cpp_results.mjs` runs this over the corpus and writes `<name>.cpp_result.bin` next to each input.

#### Running the comparison

- The corpus (inputs plus C++ results) is precomputed into a directory. It is not committed by default; `avm-sim-tests` runs over the directory given by an environment variable and reports clearly when it is unset. Whether to commit the bulk test input, so that the acceptance test runs with no TypeScript or C++ build, is a size question to settle once the file exists.
- Per file: decode, simulate, compare public inputs, compare against `<name>.cpp_result.bin`. On a mismatch, print the first differing field.
- `minimal_tx.testdata.bin` with its C++ result is the smallest case of this level and can be committed as a regression test.

### Level 3: guest equivalence

For every fixture and corpus file: `guest-input` then `guest-run` produces a `GuestOutput` whose fields equal those of the direct `avm_simulate` run. Run on x86_64.

### Level 4: embeddability

`scripts/check_embedded.sh` (section 8).

### Level 5: final 32-bit confirmation

Once levels 0 to 3 pass on x86_64, run the same tests once on `wasm32-wasip1` with `scripts/test_wasm32.sh` (section 8). Any difference from the x86_64 results is a bug in the core, most likely an integer width or `usize` conversion.

### Later

Differential fuzzing against C++ using the existing AVM fuzzer (`barretenberg/cpp/src/barretenberg/avm_fuzzer/`) is valuable but not part of this plan.

---

## 10. Milestones

M0 to M7 together are **v0**: the unconstrained simulator. Each milestone ends with the listed checks passing. Keep each one reviewable on its own.

### M0: scaffold and embeddability spike

- Workspace, toolchain file, empty crates, `bootstrap.sh`, Makefile targets, `scripts/check_embedded.sh`.
- **Spike**: add `ark-bn254` and `ark-grumpkin` (`default-features = false`) to `avm-sim-crypto`, call one field multiplication from the RISC-V guest binary, and build for both RISC-V targets. This settles the main dependency risk (see [section 12](#12-risks-and-open-questions)) before any real code is written.
- Done when: host build and tests pass; both RISC-V release builds link; the feature guard passes.

### M1: crypto

- `Fr`, `FrKey`, Grumpkin `Point` (on-curve check and addition), Poseidon2 permutation and hash, Keccak-f[1600], SHA-256 compression.
- Done when: Level 0 vectors for these pass; RISC-V builds still link.

### M2: types, constants, wire

- Core types; generated constants and the sync check; `avm-sim-wire` with decoding of `AvmProvingInputs` and encoding of `TxSimulationResult`/`PublicInputs`.
- Done when: `minimal_tx.testdata.bin` decodes with the expected hint counts; decode, encode, decode round-trips to equal values for `PublicInputs`; core types round-trip through postcard.

### M3: machine

- Tagged values, ALU, bitwise, memory, addressing, opcode tables, instruction decoding, gas.
- Done when: ported Level 0 vectors pass; every instruction of the bytecode in the fixture decodes; a table test checks every wire opcode has a format, a size equal to the sum of its operand sizes, and an execution spec.

### M4: execution, DBs, transaction

- DB traits, hinted DBs, high-level merkle DB with side-effect tracking, contexts, all opcode handlers, bytecode and contract instance managers, tx execution, public inputs builder, `simulate_fast` API.
- Done when: the Level 1 simulation test passes (full `PublicInputs` equality on the fixture).

### M5: CLI and bulk-test parity

- `avm-sim avm_simulate`, `scripts/gen_corpus.sh`, `scripts/gen_cpp_results.mjs`, and the corpus runner in `avm-sim-tests`.
- Order of work: first the bulk test input alone, then token and AMM, then the unhappy-path and targeted tests.
- Done when, for the bulk test input and every other corpus file: the computed public inputs equal the embedded ones, and `gasUsed`, `revertCode` and `publicTxEffect` equal the C++ simulator's result on the same file; and the corpus covers the cases listed in section 9, Level 2. **This is the acceptance test of v0.**

### M6: guest

- `avm-sim-guest`, `guest-input` and `guest-run` subcommands, `avm-sim-guest-riscv` with the real call graph.
- Done when: Level 3 passes; both RISC-V release builds link; ELF `.text` size is reported.

### M7: hardening and final confirmation

- Panic audit of the core (lints from section 4 enforced, `overflow-checks` enabled in the test profile).
- README for the workspace: how to build, run, regenerate constants, generate the corpus.
- Optional optimisations, each behind unchanged APIs and re-validated on the corpus: paged memory, instruction decode cache, pre-sorted hints in `GuestInput` so the guest binary-searches instead of building maps.
- Final 32-bit confirmation: `scripts/test_wasm32.sh` (Level 5). Do this last, after any optimisations.
- Done when: levels 0 to 4 pass on x86_64, including the bulk test comparison of Level 2 after any optimisation, and the wasm32 run gives identical results.

---

## 11. Next version: constraining what v0 leaves unconstrained

v0 is a faithful fast simulator. It is **not** sound as a zkVM guest: a proof of its execution would only show that the outputs follow from whatever the hints claimed. The next version must constrain every row of the table in [section 2](#what-fast-mode-leaves-unconstrained). This is required work, not an optional extension. It is outside this plan only because it needs its own design pass; it is recorded here so that v0 does not make it harder.

What has to be constrained:

- **World-state reads**: every leaf value, leaf preimage and low-leaf answer is checked against the current root with a sibling path. Non-membership in indexed trees additionally needs the low-leaf range check.
- **World-state writes**: indexed-tree insertions recompute the root from the low-leaf update and the new leaf using the witness data in `SequentialInsertHint`, and compare with `state_after`. Appends recompute the root from the sibling path of the insertion index.
- **Checkpoints**: on revert, the restored snapshots come from the constraining layer's own stack, not from the hint.
- **Retrieved-bytecodes tree**: replace the v0 set with the indexed tree. Membership and insertion of class ids are checked with Poseidon2 Merkle hashing, and the tree root and size are part of the execution state (`gadgets/retrieved_bytecodes_tree_check.cpp`, `lib/retrieved_bytecodes_tree.cpp`).
- **Written public data slots tree**: replace the v0 set with the indexed tree and its checks (`gadgets/written_public_data_slots_tree_check.cpp`, `lib/written_slots_tree.cpp`).
- **Bytecode hashing and class id**: bytecode commitment (Poseidon2 over the encoded bytecode) and class id derivation from artifact hash, private functions root and commitment. The bytecode id becomes the commitment instead of the class id.
- **Address derivation**: from the contract instance (`compute_contract_address` in `lib/contract_crypto.cpp`; needs Grumpkin scalar multiplication), including the protocol-contract case, and contracts deployed in the same transaction.
- **Update check**: `gadgets/update_check.cpp`.
- **Calldata hashing**: the hash of each enqueued call's calldata equals `request.calldata_hash`.
- **Output**: the guest commits to the public inputs (possibly in column form, `PublicInputs::to_columns`).

All of these reuse the same two primitives, Poseidon2 hashing and Merkle path recomputation (`unconstrained_root_from_path` in `lib/merkle.cpp`), which is why the world-state trees, the two per-transaction trees and the hashing checks are treated as one category.

Design direction:

- World-state checks fit as a wrapper implementing `LowLevelMerkleDb` around another `LowLevelMerkleDb`, using `get_sibling_path` and the insertion witness data of the inner DB. The hints in existing dumps were recorded by the witgen path, which fetches the sibling paths needed for constraining, so the data should already be present; confirm per call.
- Contract checks fit as a wrapper implementing `ContractDb`, plus real implementations of the two components that are no-ops in v0 (update check, calldata hashing).
- The two per-transaction trees are in-memory structures with no DB behind them. They replace the v0 sets behind the same internal API.
- None of this requires changes to the interpreter if the boundaries of sections 5.6 and 5.8 are respected.
- The reference for behaviour is the witgen simulation path (`simulate_for_witgen_internal` and the gadgets it wires), read for its checks and ignoring events.

---

## 12. Risks and open questions

| # | Risk or question | Handling |
|---|---|---|
| 1 | arkworks may not build for `riscv32im-unknown-none-elf`: that target has no compare-and-swap atomics, so `alloc::sync::Arc` is unavailable, and some crates assume it. | M0 spike. Fallbacks in order: build-check with `riscv32imac-unknown-none-elf` instead and document the assumption; adjust dependency features; replace the facade backend with a hand-ported Montgomery field (the facade exists for this). |
| 2 | Fast-path hints. Existing hints were recorded by the witgen path. A Rust fast path that issues an extra query, or a state change in a different order, fails with a missing hint. | Use the low-level lookups listed in section 5.8, and do not touch the DB for operations that do not happen. Level 2 runs detect any deviation. |
| 3 | Table drift. Opcode tables, wire formats and gas costs are duplicated from C++. | Constants are generated. Tables are covered by corpus parity (the bulk test touches every opcode). A shared generated source is possible future work. |
| 4 | msgpack compatibility details (Appendix B), in particular how the C++ decoder treats missing or unknown keys. | Check `msgpack::type::define_map` behaviour when implementing `avm-sim-wire`; match it where it matters for real inputs. |
| 5 | Feature unification makes x86 tests exercise a different configuration than the RISC-V build. | Feature guard in `check_embedded.sh`; `asm` never enabled. |
| 6 | 32-bit targets. x86_64 tests cannot expose `usize` narrowing bugs, and the wasm32 confirmation only happens at the end of v0. | Explicit integer widths in the core from the start (section 5.2), so the final wasm32 run is expected to pass unchanged. |
| 7 | Size of `GuestInput` and guest memory use with a bump allocator. | Out of scope until a zkVM is chosen. The pre-sorted hints optimisation in M7 reduces both. |
| 8 | Precomputing the bulk test input requires the labs TypeScript project and `bb-avm` to be built, and the bulk test proves, so generation is slow. | Generate once and reuse: the files are self-contained. The inputs are written before proving starts. Consider committing the bulk input if its size allows (section 9, Level 2). |
| 9 | v0 output being mistaken for a sound zkVM guest. | v0 is unconstrained by design (section 2). The guest README and `GuestOutput` documentation must say so until the next version (section 11) lands. |

---

## 13. v0 implementation notes

Written after implementing M0 to M7 on the branch `fc/avm-sim-rs`. They record what v0 is, where it departs from the plan above and why, and what was learnt on the way. Sections 1 to 12 are left as they were: they still describe the plan.

### 13.1 Status

Every milestone is done. The commits are local and unpushed, so their hashes change on a rebase:

| Milestone | Commit |
|---|---|
| M0 scaffold and RISC-V spike | `e2f29c3a00` feat(avm-sim-rs): scaffold the Rust AVM simulator workspace |
| M1 crypto | `e7441cb498` feat(avm-sim-rs): field facade, Grumpkin, Poseidon2, Keccak-f1600 and SHA-256 compression |
| M2 types, constants, wire | `70fe62a8bb` feat(avm-sim-rs): core types, generated constants and msgpack wire format |
| M3 machine | `b2e5648e54` feat(avm-sim-rs): tagged values, ALU, memory, addressing, opcode tables, decoding and gas |
| M4 execution, DBs, transaction | `2ac8544bca` feat(avm-sim-rs): interpreter, hinted DBs, transaction execution and public inputs |
| M5 CLI and parity, M6 guest | `39747d0287` feat(avm-sim-rs): avm-sim CLI, corpus tooling and the generic guest |
| M5 end-to-end corpus, M7 | `c78aecaed3` feat(avm-sim-rs): corpus from end-to-end tests, wasm32 confirmation script, README |

Results per level of section 9:

| Level | Result |
|---|---|
| 0, component vectors | The C++ vectors for Poseidon2 (permutation, hash), Keccak-f[1600], SHA-256 compression, the affine point, tagged values (including the `BoundaryCases` vectors) and decoding pass, plus table tests: every wire opcode's size equals the sum of its operand sizes, and every wire opcode has an execution spec. The C++ side-effect tests are covered by unit tests of the journaled world state (13.2). |
| 1, committed fixture | On `minimal_tx.testdata.bin` the computed `PublicInputs` equal the fixture's in full, and gas used, revert code, public tx effect and instruction count equal the C++ result, committed as `avm-simulator-rs/testdata/minimal_tx.cpp_result.bin`. |
| 2, acceptance | 64 inputs, all equal to C++ in full: the public inputs embedded in the file, and `gasUsed` (four components), `revertCode`, `publicTxEffect` and the instruction count of the C++ `SimulateWithHints` result. Revert codes: 41 OK, 18 app logic, 3 teardown, 2 both. |
| 3, guest equivalence | The postcard guest gives the direct simulation's revert code, gas used and public inputs on the fixture and on all 64 inputs. |
| 4, embeddability | Both RISC-V targets link the whole simulator. Release `.text`: 495,800 bytes on `riscv32im-unknown-none-elf`, 306,986 bytes on `riscv64imac-unknown-none-elf`. The feature guard passes. |
| 5, 32-bit confirmation | On `wasm32-wasip1` under wasmtime 46, the 78 tests of the non-CLI crates pass and all 64 inputs give the same results as on x86_64. |

The host suite has 83 tests and runs in the test profile, so overflow checks are on (with them, the full corpus parity and guest runs take about 7 s). The workspace is about 8,900 lines of Rust.

The corpus (section 9, Level 2):

| Source | Inputs | Notes |
|---|---|---|
| `avm_bulk` | 1 | The acceptance input: 65,933 instructions. |
| `avm_check_circuit_token`, `avm_check_circuit_amm` | 4, 8 | Nested calls across contracts. |
| `avm_check_circuit1`, `2`, `3` | 5, 6, 8 | Side-effect limits, exceptional halts in app logic and teardown, nested exceptional halts propagated or recovered from, non-existent contracts, a revert during revertible insertions, setup calls. |
| `avm_contract_class_limits`, `avm_contract_updates` | 2, 2 | The unique-class limit; updated classes. |
| `avm_public_fee_payment`, `avm_proven_gadgets`, `avm_msm_scalar_modulus`, `avm_msm_zero_scalar_invalid_point` | 1, 4, 2, 1 | Fee payment, hash and curve gadgets. |
| end-to-end `single-node/fees/failures.test.ts` | 9 | Private and public fee payment through setup calls; teardown out of gas (input 008, teardown gas limit 0); app logic and teardown both reverting. |
| end-to-end `automine/contracts/deploy/deploy_method.parallel.test.ts` | 11 | 8 of the 11 deploy a contract in the same transaction (non-empty revertible contract deployment data). |

The bb-prover tests alone left two of the cases section 9 requires uncovered: out of gas, and contract deployment in the same transaction. The two end-to-end tests cover them. Still not covered by any recorded input: running out of gas mid-execution, or inside a nested call.

On x86_64, the CLI simulates the bulk input in about 10 ms with about 3 MB of resident memory; `bb-avm avm_simulate` takes 29 ms. The optional M7 optimisations (paged memory, decode cache, pre-sorted hints) were not needed and are not done.

### 13.2 Departures from the plan

- **No serde in the msgpack crate.** `rmpv` depends on `rmp` with its default `std` feature, which enables `num-traits/std`, and `num-traits` is also a dependency of arkworks. The feature guard rejects that. `rmp-serde` would turn on `serde/std` the same way. `avm-sim-wire` therefore has its own msgpack value reader and writer (`msgpack.rs`, about 250 lines) and implements `Decode`/`Encode` directly on the core types, mostly through a `msgpack_map!` macro listing the keys. There are no mirror structs. Missing keys are a decode error, unknown keys are ignored. postcard is used with its `alloc` feature only, also in tests.
- **The feature guard covers the guest library**, not only the core: it checks every dependency of `avm-sim-guest` (the core and crypto crates plus postcard, cobs and thiserror).
- **Journaled checkpoints.** One `WorldState<M>` (`world_state.rs`) replaces `PureMerkleDB`, `SideEffectTrackingDB`, `SideEffectTracker` and the written-slots set. C++ copies all tracked side effects whenever a checkpoint is created, which is at every nested call. v0 records the length of each side-effect list and of a storage undo log instead, and a revert truncates them and undoes overwritten storage values. Heap use grows with the side effects, not with calls multiplied by side effects. The tree counters are the side-effect list lengths: in C++ they are separate stacks, always in lockstep with those lists.
- **Typed instructions.** `instruction::decode` returns an `Instruction { opcode, op, addressing_mode, addresses: [u32; 5] }`. `op` is an `Op` enum carrying the typed immediates (tags, jump targets, `SET` values, `GETENVVAR` index, `DEBUGLOG` message size). The address operands are kept apart, so addressing resolves them in one place. One `wire_opcodes!` table gives each wire opcode its execution opcode, size and operand types. `ExecutionOpCode::spec()` is a `const fn` giving the number of address operands, gas costs and input tags.
- **Names.** `Machine` holds the transaction-wide interpreter state, `Frame` is a call context, `Bytecodes` does bytecode retrieval and the unique-class limit, and `contracts::get_contract_instance` is the contract instance manager. `Effect::Call` boxes the new frame, which costs one allocation per CALL and keeps each step's return value small.
- **Types.** `AztecAddress`, `ContractClassId`, `EthAddress` and `FunctionSelector` are aliases of `Fr`, not newtypes: they move in and out of memory as field elements all the time. `Point` is `{ x, y }`, with (0, 0) as the point at infinity, as C++ derives it, and has no separate flag. The fixed-size arrays of the public inputs use `FixedVec<T, N>`, whose deserialization rejects any other length. `ExecutionHints` has no debug function names. `TxSimulationResult` adds `instructions_executed`, the C++ `stats.total_instructions_executed`, which is the quickest way to find a control-flow divergence.
- **Constants.** The selection is `avm-simulator-rs/scripts/constants-codegen/rust.json`, and the generated file is formatted with rustfmt so that the sync check and `cargo fmt` agree. `constants/mod.rs` converts the values to their working types with `const fn`s, so a value out of range fails the build.
- **Edition and formatting.** The crates use edition 2024 with `avm-transpiler`'s `.rustfmt.toml`.
- **Guest build profile.** `panic = "abort"`, `lto = "fat"` and `codegen-units = 1` cannot be set per package, so the guest is built with a custom `guest` profile (`cargo build --profile guest`). The output status words are documented in `crates/avm-sim-guest-riscv/README.md`: 0 for success, 1 to 4 for `GuestError::code()`, `0x100` to `0x102` for platform failures.
- **Tests** run without `--release`, so overflow checks are on (`scripts/run_tests.sh`).
- **Corpus tooling.** Inputs are named `<test>.NNN.bin` in the order they were written, and end-to-end inputs `e2e_<directory>_<file>.NNN.bin`. `gen_corpus.sh` takes `e2e:<path>` entries and needs `inotifywait` (13.3).

### 13.3 Findings

- **ECADD documentation is out of date.** The doc page (`opcodes/ecadd.md`) describes 7 operands, including infinity flags, and 3 output values. C++ has 5 operands (`p_x`, `p_y`, `q_x`, `q_y`, `dst`; 13 bytes on the wire), treats (0, 0) as the point at infinity, and writes x and y only. v0 follows C++. The doc should be fixed.
- **DEBUGLOG cannot fail in fast mode.** With the default configuration, C++ uses `NoopDebugLogger`, so DEBUGLOG only charges gas. Beyond addressing and gas it cannot fail, unlike what its doc page lists. v0 follows C++.
- **Addressing gas counts at most 5 operands.** `AVM_MAX_OPERANDS` is 5, so addressing-mode bits of later operands cost no gas.
- **bb-prover debug dumps overwrite each other.** `BBJsFactory.getInstance()` creates a new `DebugBBJsInstance` per call, and each instance numbers its directories from 001. With `BB_DEBUG_OUTPUT_DIR` set, every transaction of a test therefore writes `avm-*-001/avm_inputs.bin`, and only the last one survives. `gen_corpus.sh` copies each version as it is written, with `inotifywait`. The fix belongs in `labs/yarn-project/bb-prover/src/bb/bb_js_debug.ts`, for example with a counter shared across instances.
- **`avm_mega_bulk.test.ts` is skipped**, so it produces no input.
- **What the bb-prover tests do not cover.** They register contract instances by writing to the world state, so no transaction carries contract deployment data, and none runs out of gas. End-to-end tests fill both gaps. `DUMP_AVM_INPUTS_TO_DIR` is read by the global public tx simulator factory (`simulator/src/public/public_tx_simulator/factories.ts`), so it dumps every public transaction the node simulates. The fees failures test takes about 5 minutes here.
- **The C++ hinted entry points use a default configuration**: no public inputs are collected, and fee enforcement is on. `avm-sim avm_simulate` always collects public inputs, so its `tx_simulation_result.bin` has `publicInputs` set where the C++ result has nil. Otherwise the keys and shapes are the same.
- **Fast-mode details relevant to section 11:**
  - The set of retrieved class ids (`PureTxBytecodeManager`) is never reverted, while the written-slots set is checkpointed with the merkle DB.
  - Protocol writes (the fee payment) are tracked as side effects but do not count as written slots.
  - The public inputs builder's checks on enqueued call and private side-effect counts are unrecoverable errors raised before execution, whether or not public inputs are collected.
  - CALLDATACOPY and RETURNDATACOPY write every value as a field element. Returndata is read lazily from the callee's memory, so v0 keeps the last callee's memory in the caller's frame.
- **The recorded hints suffice for the fast path.** Risk 2 did not materialise: none of the 64 inputs is missing a hint for any lookup of section 5.8.

### 13.4 Risks revisited

| # (section 12) | Outcome |
|---|---|
| 1, arkworks on `riscv32im` | No issue. `ark-bn254`/`ark-grumpkin` 0.6 build and link with `default-features = false`; only an allocator is required. |
| 2, fast-path hints | No missing hint on any of the 64 inputs. |
| 3, table drift | The opcode and gas tables are hand-copied; the bulk test and the corpus exercise them. |
| 4, msgpack compatibility | C++ (msgpack-c `define_map`) defaults missing keys and ignores unknown ones; v0 rejects missing keys and ignores unknown ones. All real inputs have every key. Key order in the TypeScript-written files differs from C++ (for example `stateAfter` before `treeId`); decoding does not depend on it. |
| 5, feature unification | The guard caught `num-traits/std` (from `rmpv`) and `serde/std` (from `postcard/use-std`) during development; both were removed. |
| 6, 32-bit targets | The wasm32 run was identical on the first attempt. |
| 7, guest input size | For `minimal_tx`, the postcard `GuestInput` is 12 KB (the msgpack input is 190 KB) and the `GuestOutput` 157 KB, mostly the 4,096-field public log payload of the public inputs. |
| 8, generating the bulk input | Fast here: the bulk test, proving included, takes 16 s on a 188-core machine. |
| 9, v0 mistaken for a sound guest | The workspace README, `avm-sim-guest`'s crate documentation and the RISC-V README say it is unconstrained. |

### 13.5 Reproducing the acceptance test

From `avm-simulator-rs/`, with the labs TypeScript project, `bb-avm` and `bb-avm-sim` built:

```bash
./scripts/gen_corpus.sh corpus                       # the bb-prover AVM tests
./scripts/gen_corpus.sh corpus \
  e2e:src/single-node/fees/failures.test.ts \
  e2e:src/automine/contracts/deploy/deploy_method.parallel.test.ts
node scripts/gen_cpp_results.mjs corpus              # <name>.cpp_result.bin next to each input
AVM_SIM_CORPUS_DIR=$PWD/corpus cargo test -p avm-sim-tests -- --nocapture
AVM_SIM_CORPUS_DIR=$PWD/corpus ./scripts/test_wasm32.sh
```

The hints are collected by the `bb-avm-sim` binary that the TypeScript side spawns (`barretenberg/ts/bb-avm-sim/packages/bb-avm-sim-linux-x64/bb-avm-sim`), and the C++ results are computed with `BB_AVM_SIM_PATH`, by default `barretenberg/cpp/build/bin/bb-avm-sim`. They must be the same build: regenerate the corpus and the results together. The corpus lives in the gitignored `avm-simulator-rs/corpus/`. Without `AVM_SIM_CORPUS_DIR`, the parity and guest tests run on the committed `minimal_tx` fixture only, which is all CI runs.

### 13.6 Open questions and follow-ups

- **Commit the bulk input?** It is 330 KB. With its C++ result (3.5 KB) committed under `testdata/`, CI would run the acceptance input without building TypeScript or C++. Today CI runs only `minimal_tx`.
- **Report the ECADD and DEBUGLOG documentation discrepancies** (13.3).
- **Fix the bb-prover debug dump numbering in labs**, through the labs patch workflow. `gen_corpus.sh` could then drop `inotifywait`.
- **Record an input that runs out of gas mid-execution or in a nested call**, the remaining coverage gap.
- **The next version (section 11) needs no new boundary.** `LowLevelMerkleDb` already exposes `get_sibling_path` and returns the insertion witness data (`SequentialInsertionResult` with both sibling paths), and the retrieved-class and written-slot sets each sit behind a single type (`Bytecodes`, `WorldState`). The constraining wrappers of section 11 can be added without touching the interpreter.

---

## Appendix A: C++ to Rust map

C++ paths are under `barretenberg/cpp/src/barretenberg/`. Rust modules are in `avm-sim-core` unless prefixed.

This table says where each behaviour is defined in C++ and roughly where it lands in Rust. The Rust column is indicative: merge, split or rename modules as idiomatic Rust suggests (section 5.0).

| C++ (defines the behaviour) | Rust (suggested home) | Notes |
|---|---|---|
| `ecc/fields`, `vm2/common/field.hpp` | `crypto::fr` | via arkworks |
| `vm2/common/standard_affine_point.hpp`, `ecc/curves/grumpkin` | `crypto::grumpkin` | via arkworks |
| `crypto/poseidon2/*` | `crypto::poseidon2` | |
| `crypto/keccak/keccakf1600.cpp` | `crypto::keccakf1600` | hand-port |
| `vm2/simulation/lib/sha256_compression.cpp` | `crypto::sha256` | hand-port |
| `vm2/common/aztec_types.hpp`, `vm2/common/avm_io.hpp` | `types` | msgpack mirror in `avm-sim-wire` |
| `aztec/aztec_constants.hpp` | `constants` | generated |
| `vm2/common/opcodes.{hpp,cpp}` | `opcodes` | |
| `vm2/common/instruction_spec.{hpp,cpp}`, `simulation/lib/instruction_info.hpp` | `instruction_spec` | no `op_dc_selectors` |
| `simulation/lib/serialization.{hpp,cpp}` | `serialization` | decoding |
| `vm2/common/tagged_value.{hpp,cpp}`, `uint1.hpp` | `tagged_value` | |
| `simulation/standalone/pure_alu.cpp`, `pure_bitwise.cpp`, `pure_gt.hpp` | `alu`, `bitwise` | |
| `simulation/standalone/pure_memory.hpp`, `vm2/common/memory_types.hpp` | `memory` | |
| `simulation/standalone/pure_addressing.cpp`, `vm2/common/addressing.hpp` | `addressing` | |
| `vm2/common/gas.{hpp,cpp}`, `simulation/gadgets/gas_tracker.cpp` | `gas` | |
| `simulation/standalone/pure_to_radix.cpp`, `vm2/common/to_radix.{hpp,cpp}` | `to_radix` | |
| `simulation/standalone/pure_poseidon2.cpp`, `pure_keccakf1600.cpp`, `pure_sha256.cpp` | memory-facing glue next to the opcode handlers | |
| `simulation/gadgets/ecc.cpp` | `ecc` | only what ECADD needs |
| `simulation/gadgets/data_copy.cpp` | `data_copy` | |
| `simulation/gadgets/emit_public_log.cpp` | `emit_public_log` | |
| `simulation/gadgets/get_contract_instance.cpp` | `get_contract_instance` | |
| `simulation/gadgets/internal_call_stack_manager.cpp` | `internal_call_stack` | |
| `simulation/gadgets/context.{hpp,cpp}`, `context_provider.cpp` | `context` | |
| `simulation/standalone/pure_bytecode_manager.cpp` | `bytecode_manager` | |
| `simulation/gadgets/contract_instance_manager.cpp` | `contract_instance_manager` | |
| `simulation/gadgets/execution.{hpp,cpp}`, `simulation/standalone/hybrid_execution.cpp` | `execution` | |
| `simulation/gadgets/tx_execution.cpp`, `tx_context.hpp` | `tx_execution` | |
| `simulation/interfaces/db.hpp` | `db` | traits |
| `simulation/standalone/concrete_dbs.cpp` | `merkle_db` | |
| `simulation/lib/side_effect_tracker.cpp`, `side_effect_tracking_db.cpp` | `side_effects` | |
| `simulation/standalone/written_public_data_slots_tree_check.cpp` | `written_slots` | |
| `simulation/lib/merkle.cpp`, `aztec/contract_hashing.hpp`, `aztec/aztec_hash_policy.hpp` | `hashing` | |
| `simulation/lib/raw_data_dbs.cpp`, `db_types.hpp` | `hinted_db` | |
| `simulation/lib/public_inputs_builder.cpp` | `public_inputs` | |
| `vm2/simulation_helper.cpp` (`simulate_fast_internal`, `simulate_fast_with_hinted_dbs`, `extract_public_tx_effect`) | `simulate` | |
| `simulation/standalone/noop_update_check.hpp`, `noop_calldata_hashing.hpp` | nothing in v0 | constrained in the next version (section 11) |
| `simulation/gadgets/retrieved_bytecodes_tree_check.cpp`, `indexed_tree_check.cpp`, `merkle_check.cpp`, `simulation/lib/retrieved_bytecodes_tree.cpp`, `written_slots_tree.cpp` | nothing in v0 (plain sets) | constrained in the next version (section 11) |
| `simulation/standalone/debug_log.cpp`, `simulation/lib/call_stack_metadata_collector.cpp`, `cancellation_token.hpp`, `hinting_dbs.cpp` | not ported | |

## Appendix B: msgpack encoding rules

These are the conventions of the C++ side (`serialize/msgpack.hpp`, `serialize/msgpack_impl/`). `avm-sim-wire` must accept what C++ accepts for real inputs and write what C++ writes.

- **Structs** are maps with string keys. Structs declared with `MSGPACK_CAMEL_CASE_FIELDS` use camelCase keys (`gasSettings`, `hintKey`). Structs declared with `SERIALIZATION_FIELDS` use the field names verbatim; in the types used here those are either single words (`leaf`, `index`, `path`, `slot`, `value`, `nullifier`, `request`, `calldata`, `length`, `payload`, `tree`, `counter`, `recipient`, `content`, `fields`, `address`, `selector`, `name`) or already camelCase (`nextIndex`, `nextKey`).
- **Field elements** (`FF`, and aliases such as `AztecAddress`, `ContractClassId`, `EthAddress`, `FunctionSelector`): `bin` of 32 bytes, big-endian. Values `>= p` are rejected.
- **`uint128_t`**: a positive integer when it fits in 64 bits, otherwise a decimal string. Accept both; write the same way (`serialize/msgpack_impl/uint_128_t_adaptor.hpp`).
- **Grumpkin affine points**: a map `{ x, y }` of two 32-byte `bin`s. The point at infinity is encoded as all `0xff` bytes in both coordinates (`ecc/groups/affine_element.hpp`). Read the coordinates as raw bytes first: all-ones is not a canonical field element.
- **Enums**: integers. `MerkleTreeId`: `NULLIFIER_TREE = 0`, `NOTE_HASH_TREE = 1`, `PUBLIC_DATA_TREE = 2`, `L1_TO_L2_MESSAGE_TREE = 3`, `ARCHIVE = 4`. `RevertCode`: `OK = 0`, `APP_LOGIC_REVERTED = 1`, `TEARDOWN_REVERTED = 2`, `BOTH_REVERTED = 3`.
- **`std::optional`**: nil or the value. **`bool`**: bool. **`std::string`**: str. **`std::vector<uint8_t>`** (bytecode): `bin`. **`std::vector<T>`, `std::array<T, N>`**: array.
- `PublicLogs` in `PublicInputs` is the flat form `{ length, payload }`; `PublicTxEffect.public_logs` is a list of `{ fields, contractAddress }`.
- Top-level key order in dumped files is `hints` then `publicInputs`. Decoding must not depend on key order.

## Appendix C: reading list

Read, in this order:

1. The AVM documentation listed in section 3. This is the specification: read it first and implement from it.
2. `barretenberg/cpp/src/barretenberg/vm2/CLAUDE.md` and `vm2/simulation_helper.cpp` (`simulate_fast_internal` onwards), for what fast simulation consists of.
3. `vm2/common/avm_io.hpp`, `vm2/common/aztec_types.hpp`, `vm2/simulation/interfaces/db.hpp`, for the input and output data.
4. `vm2/simulation/lib/raw_data_dbs.cpp`, `vm2/simulation/standalone/concrete_dbs.cpp`, for the hinted DBs and the lookups behind each state operation.
5. The data tables: `vm2/common/opcodes.hpp`, `vm2/common/instruction_spec.cpp`, `vm2/simulation/lib/serialization.cpp`.
6. The remaining files of Appendix A only as a reference, when the documentation leaves a case open or a comparison against the C++ simulator fails.

Do not read (not needed, and large):

- `vm2/tracegen/`, `vm2/constraining/`, `vm2/generated/`, `vm2/optimized/`, `vm2/simulation/events/` (beyond a type name when a gadget mentions one).
- Any file in `vm2/simulation/gadgets/` that has a pure counterpart in `vm2/simulation/standalone/`: `addressing`, `alu`, `bitwise`, `bytecode_manager`, `bytecode_hashing`, `concrete_dbs`, `execution_components`, `gt`, `keccakf1600`, `memory`, `poseidon2`, `sha256`, `to_radix`, `written_public_data_slots_tree_check`, `calldata_hashing`, `update_check`.
- The tree-check, hashing and derivation gadgets (`merkle_check`, `indexed_tree_check`, `note_hash_tree_check`, `public_data_tree_check`, `l1_to_l2_message_tree_check`, `retrieved_bytecodes_tree_check`, `address_derivation`, `class_id_derivation`). They are the unconstrained category of section 2: not needed for v0, required reading for the next version (section 11).
- `vm2/simulation/lib/hinting_dbs.cpp` (hint collection).
