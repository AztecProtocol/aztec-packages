# AVM development guide (C++)

**Scope:** Use this guide when working in `barretenberg/cpp/src/barretenberg/vm2` — the AVM C++ simulator. For barretenberg-wide build and workflow, see `barretenberg/cpp/CLAUDE.md`.

## Related rules

- **barretenberg/cpp/CLAUDE.md** — Barretenberg root: build presets, bootstrap, other cpp targets, VKs, benchmarking.
- **labs/yarn-project/CLAUDE.md** — TypeScript monorepo; running AVM-related TS tests (simulator).

---

## Overview

The **Aztec Virtual Machine (AVM)** executes public transactions. This directory contains the simulator. There is no proving half: public execution is proven elsewhere, and the circuit, trace generation and prover that used to live here were removed.

`AvmSimulationHelper` (`simulation_helper.hpp`) offers several simulation types:

- **Fast mode** (`simulate_fast_internal`, `simulate_fast_with_hinted_dbs`): minimal output; used by block building.
- **Hint collection** (`simulate_for_hint_collection_internal`): fast mode that also records the hints a hinted-DB replay needs.
- **Witness generation** (`simulate_for_witgen`): runs the event-emitting gadgets and returns the execution events.

## Directory layout

```
barretenberg/cpp/src/barretenberg/vm2/
├── simulation/
│   ├── lib/                # Shared simulation; no events.
│   ├── standalone/         # Fast mode only; no events.
│   ├── gadgets/            # Witness-generation; emits events.
│   ├── events/             # Event types emitted by the gadgets.
│   ├── interfaces/         # Gadget interfaces.
│   └── testing/            # Mocks of the gadget interfaces.
├── common/                 # Shared config and utilities.
├── testing/                # Shared test fixtures and helpers (the vm2_testing library).
├── tooling/                # Stats.
├── simulation_helper.*pp   # External simulation API.
├── avm_sim_api.*pp         # Simulation entry points used by bb-avm-sim.
└── api_avm.*pp             # The one-shot `bb avm_simulate` command.
```

## Git workflow

**IMPORTANT:** For AVM work, use base branch `next`, not `master`.

- `git diff origin/next...HEAD`
- `git log origin/next..HEAD`

## Build and test

Configure once: `cmake --preset clang20-assert`. All commands below are from `barretenberg/cpp/`.

1. **`vm2_sim_tests`** — AVM unit tests (simulation, common, integration).
   - Build: `cmake --build --preset clang20-assert --target vm2_sim_tests`. Run from `barretenberg/cpp/build`: `./bin/vm2_sim_tests --gtest_filter="*test_name*"`.
2. **`bb-avm-sim`** — Simulation-only IPC server that TS drives.
   - Build: `cmake --build --preset clang20-assert --target bb-avm-sim`. For TS: from `barretenberg/cpp/`, run `(cd ../ts && ./bootstrap.sh build_bb_avm_sim)` then bootstrap `yarn-project` (see labs/yarn-project/CLAUDE.md).
3. **`bb-avm-sim.wasm`**: the same service in-process, the `@aztec-foundation/bb-avm-sim` package's wasm backend. It serves `SimulateWithHints` only, since it has no route to world state or contract data yet.
   - Build: `cmake --preset wasm && cmake --build --preset wasm` (also builds `avm_ffi_tests`). Test: `SINGLE_THREADED=1 scripts/wasmtime.sh build-wasm/bin/avm_ffi_tests`, and natively `./build/bin/avm_ffi_tests`.

## AVM and TypeScript

Most end-to-end AVM behavior is tested from TypeScript. Ensure `yarn-project` is bootstrapped (see labs/yarn-project/CLAUDE.md); rebuild only if the repo or TS files changed.

- **Fast simulation:** From `labs/yarn-project/simulator`: `yarn test src/public`.
