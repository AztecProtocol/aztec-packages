# AVM Rust simulator: SP1 integration plan

Companion to [DESIGN.md](DESIGN.md). That document describes the simulator (`avm-simulator-rs/`) and its generic guest; this one plans running that guest inside the SP1 zkVM, on the same branch (`fc/avm-sim-rs`).

## Contents

1. [Goal and scope](#1-goal-and-scope)
2. [Decisions](#2-decisions)
3. [SP1 facts this plan relies on](#3-sp1-facts-this-plan-relies-on)
4. [Layout](#4-layout)
5. [The guest program](#5-the-guest-program)
6. [The host tool](#6-the-host-tool)
7. [Toolchain, build and CI](#7-toolchain-build-and-ci)
8. [Checks](#8-checks)
9. [Worst-case scenarios](#9-worst-case-scenarios)
10. [Proving](#10-proving)
11. [Milestones](#11-milestones)
12. [Risks and open questions](#12-risks-and-open-questions)
13. [Out of scope, recorded for later](#13-out-of-scope-recorded-for-later)
14. [Results](#14-results)
15. [Proving memory](#15-proving-memory)

---

## 1. Goal and scope

Run the existing guest (`avm_sim_guest::run`) as an SP1 program, and build the tooling to measure what it costs: RISC-V cycles per transaction, per AVM instruction and per unit of L2 gas, first on the recorded corpus and then on worst-case transactions.

**In scope**

- An SP1 guest program wrapping `avm_sim_guest::run`, with all crypto in plain Rust (no SP1 precompiles). This is the baseline the design document calls "a VM with no precompiles".
- A host tool that executes the program in SP1's executor (no proof), reports cycle counts, and checks that the committed output equals the native guest's output.
- Proving and verifying on this machine's CPU, for a small input first.
- A way to produce worst-case inputs and a table of results for them.

**Out of scope**

- Soundness. The guest is still the unconstrained v0 (design document, section 11). A proof of it shows only that the output follows from the hints.
- SP1 precompiles for BN254, SHA-256 or Keccak, a compact encoding of the committed output, on-chain verification (Groth16/PLONK wrapping), the prover network, and ZisK. See [section 13](#13-out-of-scope-recorded-for-later).

## 2. Decisions

| Topic | Decision |
|---|---|
| SP1 version | `6.10.0` (latest on crates.io, 2026-10-23), pinned exactly (`=6.10.0`) for `sp1-zkvm`, `sp1-sdk` and `sp1-build`. Versions 6.0.0 to 6.8.0 have a published security advisory; do not go below 6.8.1. |
| Instruction set | 64-bit RISC-V, `rv64im`, is the primary target of the simulator from now on. SP1 6 runs `rv64im` and ZisK `rv64ima` (both checked for this plan). RISC Zero is `rv32im` as far as I know; that was not re-checked. See [64-bit as the primary target](#64-bit-as-the-primary-target). |
| Location | `avm-simulator-rs/sp1/`, outside the main cargo workspace. |
| Workspaces | Two standalone cargo workspaces, `sp1/program` and `sp1/script`, each with its own committed `Cargo.lock`. The main workspace excludes `sp1`. Reasons: `sp1-sdk` 6.10 needs Rust 1.91.1 (the main workspace is pinned to 1.89.0), it brings hundreds of dependencies, and keeping it out of the main build graph keeps the feature guard of `scripts/check_embedded.sh` meaningful. |
| Guest I/O | Raw bytes both ways: the postcard `GuestInput` goes in with `SP1Stdin::write_vec` and is read with `sp1_zkvm::io::read_vec`; the postcard `GuestOutput` is committed whole with `sp1_zkvm::io::commit_slice`. The typed `read::<T>()`/`commit` calls are not used: they would wrap postcard in bincode. |
| Public values | The full `GuestOutput` (about 157 KB for `minimal_tx`). SP1 hashes public values with SHA-256 inside the guest, in software; the cost is measured, not avoided, for now. |
| Precompiles | None. No `[patch]` entries, no SP1 syscalls for crypto. |
| Allocator | Measure both of SP1's allocators (a bump allocator that never frees, and the default TLSF allocator that frees). The core was written for a bump allocator, so that is the expected choice; the measurement decides. |
| Guest errors | `run` returning `Err` makes the guest panic, so the program exits with a non-zero code and no valid proof exists. A transaction revert is not an error: it is a successful run whose `GuestOutput.revert_code` says so. |
| First deliverable | Execution and cycle counts. Proving comes after, because it is slow on CPU and execution already gives the numbers that matter for worst-case analysis. |
| Proving hardware | CPU only for initial testing, measured at 32 and at 64 CPUs with `taskset` ([section 10](#10-proving)). |
| CI | Not part of `avm-simulator-rs/bootstrap.sh`. It needs the SP1 toolchain, which CI machines do not have. Run through a dedicated script. |

### 64-bit as the primary target

The SP1 guest build is the simulator's real `rv64im` build: `riscv64im-succinct-zkvm-elf` has no compressed instructions and no atomics, and its standard library is compiled the same way.

The toolchain-free check in `scripts/check_embedded.sh` cannot be an exact `rv64im` build. Rust 1.89 has no bare-metal `riscv64im` target; the nearest are `riscv64imac-unknown-none-elf` and `riscv64gc-unknown-none-elf`, whose prebuilt `core` uses the `a` and `c` extensions, and rebuilding `core` without them needs nightly. So:

- `riscv64imac-unknown-none-elf` stays in `check_embedded.sh` as the 64-bit check that CI can run without the SP1 toolchain. List it first and describe it in the script and the READMEs as the primary target's stand-in.
- `riscv32im-unknown-none-elf` stays as a secondary build-only check. It costs one extra build and keeps a 32-bit zkVM possible. Drop it if it ever gets in the way.
- The `wasm32-wasip1` confirmation run of the design document is unchanged: it is the only place where the test suite runs on a 32-bit target.
- Cycle counts in this plan are for 64-bit. Field arithmetic over 64-bit limbs is where a 32-bit target would differ most.

## 3. SP1 facts this plan relies on

Read from the published 6.10.0 crate sources (`sp1-zkvm`, `sp1-lib`, `sp1-build`, `sp1-sdk`, `sp1-core-executor`, `sp1-core-machine`, `sp1-primitives`) on 2026-11-17.

- **Target.** The guest target is `riscv64im-succinct-zkvm-elf`: 64-bit, no compressed instructions, no atomics. `sp1-build` builds with `rustup` toolchain `succinct` and adds `-C passes=lower-atomic`, `-C panic=abort` and an image base.
- **`std` is available** on that target through the `succinct` toolchain, and `sp1_zkvm::io` (from `sp1-lib`) uses it. The SP1 program crate is therefore a `std` crate. The simulator crates stay `no_std`; nothing in them changes.
- **Guest entry.** `#![no_main]` plus `sp1_zkvm::entrypoint!(main)`. A panic halts with exit code 1. Reading from an empty input stream halts with exit code 3.
- **Input.** `sp1_zkvm::io::read_vec() -> Vec<u8>` returns the next buffer of the input stream without a copy. Host side: `SP1Stdin::new()`, `write_vec(Vec<u8>)`, `write_slice(&[u8])`.
- **Output.** `sp1_zkvm::io::commit_slice(&[u8])` appends to the public values and feeds the same bytes to a SHA-256 hasher that runs inside the guest (the `sha2` crate, so plain RISC-V instructions). The digest is what the proof binds.
- **Allocators.** Default: `embedded-alloc` TLSF heap, with a separate reserved input region of 2^34 bytes that `read_vec` reads into. Feature `bump` of `sp1-zkvm`: a bump allocator that never frees; `read_vec` then allocates the input on the heap. Guest memory is not a practical limit (default maximum 2^37 bytes).
- **Host SDK.** With the `blocking` feature: `sp1_sdk::blocking::ProverClient::from_env()` picks the prover from `SP1_PROVER` (`cpu` by default, also `mock`, `light`, `cuda`, `network`). `client.execute(elf, stdin).calculate_gas(true).run()` returns `(SP1PublicValues, ExecutionReport)`. The report has `total_instruction_count()`, `total_syscall_count()`, `syscall_counts`, `touched_memory_addresses`, `exit_code`, `gas()` and `cycle_tracker` (a map filled by guest lines of the form `cycle-tracker-report-start: <name>` / `cycle-tracker-report-end: <name>` printed with `println!`). Proving: `client.setup(elf)`, then `client.prove(&pk, stdin)` with `.core()`, `.compressed()`, `.groth16()` or `.plonk()`.
- **Build.** A `build.rs` calling `sp1_build::build_program_with_args("../program", BuildArgs { .. })` builds the guest, and `sp1_sdk::include_elf!("<bin name>")` embeds the ELF. `BuildArgs` has `features`, `locked`, `docker` (reproducible build in `ghcr.io/succinctlabs/sp1`) and `rustflags`.

Not verified, to confirm in milestone S0:

- The installer commands (`sp1up`, `cargo prove`) and how to install the toolchain for an exact SDK version. See the SP1 installation page.
- The Rust version of the `succinct` toolchain (`rustc +succinct --version`). The simulator crates use edition 2024, which needs 1.85 or later.
- The exact shape of `client.setup` / `client.prove` return values in the blocking API, and the profiling options (an `sp1-sdk` feature named `profiling` exists).
- CPU proving time and memory on this machine. Nothing here estimates them.

## 4. Layout

```
avm-simulator-rs/
├── Cargo.toml                 # add: exclude = ["sp1"]
├── scripts/
│   └── sp1.sh                 # build, check, execute, corpus table (section 7)
└── sp1/
    ├── README.md
    ├── rust-toolchain.toml    # host toolchain for sp1/script (>= 1.91.1)
    ├── program/               # the guest. Standalone workspace, own Cargo.lock
    │   ├── Cargo.toml
    │   └── src/main.rs
    └── script/                # the host tool. Standalone workspace, own Cargo.lock
        ├── Cargo.toml
        ├── build.rs
        └── src/main.rs        # bin: avm-sim-sp1
```

Both crates reach the simulator through path dependencies (`../../crates/avm-sim-guest` and so on). Cargo resolves `*.workspace = true` in those crates against `avm-simulator-rs/Cargo.toml`, so they need no change. Add `sp1/*/target` to `avm-simulator-rs/.gitignore`. Neither SP1 crate inherits the main workspace lints: `entrypoint!` expands to a `#[no_mangle]` function, which `unsafe_code = "forbid"` rejects.

## 5. The guest program

`sp1/program/Cargo.toml`: package `avm-sim-sp1-program`, an empty `[workspace]` table, edition 2021 (SP1's own crates and macros are edition 2021, and this crate has nothing that needs 2024).

```toml
[dependencies]
sp1-zkvm = "=6.10.0"
avm-sim-guest = { path = "../../crates/avm-sim-guest" }

[features]
bump = ["sp1-zkvm/bump"]

[profile.release]
lto = "fat"
codegen-units = 1
```

`sp1/program/src/main.rs`, in full apart from the cycle-tracker lines:

```rust
#![no_main]
sp1_zkvm::entrypoint!(main);

pub fn main() {
    let input = sp1_zkvm::io::read_vec();
    match avm_sim_guest::run(&input) {
        Ok(output) => sp1_zkvm::io::commit_slice(&output),
        Err(e) => panic!("avm-sim guest error {}", e.code()),
    }
}
```

**Stage breakdown.** To attribute cycles to input decoding, simulation, output encoding and the public-values commitment, split `avm_sim_guest::run` into three public functions (`decode_input`, `simulate`, `encode_output`) with `run` as their composition, and have the SP1 `main` call them with a `cycle-tracker-report-start/end` pair around each stage and around `commit_slice`. This is the only change to the existing crates. The existing guest tests cover `run` and must still pass.

## 6. The host tool

`sp1/script` builds one binary, `avm-sim-sp1`. Dependencies: `sp1-sdk` (`=6.10.0`, feature `blocking`), `sp1-build` as a build dependency, `avm-sim-core`, `avm-sim-guest`, `avm-sim-wire`, `clap`, `anyhow`.

`build.rs` builds `../program` with `locked: true`. The script crate has a `bump` feature; `build.rs` reads `CARGO_FEATURE_BUMP` and passes `features: ["bump"]` to the guest build, so one script build embeds one ELF variant.

**Input handling.** Every command takes either `--avm-inputs <msgpack AvmProvingInputs>` or `--guest-input <postcard GuestInput>`. The msgpack-to-`GuestInput` conversion exists today in two places (`avm-sim-cli/src/main.rs` and `avm-sim-tests/src/lib.rs`). Move it into one library function that all three callers use; do not add a third copy.

**Commands**

| Command | What it does |
|---|---|
| `execute <input>` | Runs the ELF in the SP1 executor, prints the report, and compares the committed public values byte for byte with `avm_sim_guest::run` on the same blob run natively. Exits non-zero on a mismatch or a non-zero guest exit code. |
| `corpus <dir> [-o results.csv]` | `execute` for every `*.bin` input in a directory (skipping `*.cpp_result.bin`), one CSV row per input, plus a summary line. Continues past failures and reports them at the end. |
| `prove <input> [--mode core\|compressed] [-o proof.bin]` | Sets up keys, proves, verifies, and prints wall time, proof size and the verification key hash. |
| `vkey` | Prints the verification key hash of the embedded ELF. |

**CSV columns of `corpus`**

`input`, `guest_input_bytes`, `guest_output_bytes`, `revert_code`, `avm_instructions`, `l2_gas_used`, `cycles`, `cycles_per_avm_instruction`, `cycles_per_l2_gas`, `cycles_decode`, `cycles_simulate`, `cycles_encode`, `cycles_commit`, `syscalls`, `touched_memory_addresses`, `sp1_gas`, `execute_ms`.

`avm_instructions` and `l2_gas_used` come from a native `simulate_fast_with_hinted_dbs` run in the host tool (`TxSimulationResult::instructions_executed` and `gas_used`). `syscalls` should count only I/O, halt and commit calls; a crypto precompile call there means a patched dependency slipped in.

## 7. Toolchain, build and CI

- **Prerequisite, to confirm with the user before running:** installing the SP1 toolchain writes to `~/.sp1` and edits the shell profile. The alternative that installs nothing is the Docker build (`BuildArgs { docker: true, .. }`; Docker is present on this machine), at the price of slower builds.
- `sp1/rust-toolchain.toml` pins a stable toolchain of at least 1.91.1 for the host tool. The guest is always built with the `succinct` toolchain by `sp1-build`, whatever the host toolchain is.
- Do not export the bootstrap's `RUSTFLAGS="-Dwarnings"` for SP1 builds: the guest is compiled by a newer compiler than the main workspace, and a new lint there must not break the build.
- `scripts/sp1.sh` wraps the commands so that nobody has to remember directories and flags:

```
scripts/sp1.sh build [--bump]              # cargo build --release --locked in sp1/script (builds the guest too)
scripts/sp1.sh check                       # section 8, plus cargo fmt --check and clippy in both SP1 workspaces
scripts/sp1.sh execute <input> [--bump]
scripts/sp1.sh corpus <dir> [--bump] [-o results.csv]
scripts/sp1.sh prove <input> [--mode ...] [--cpus 32|64 | --cpu-list <list>]   # runs under taskset (section 10)
```

- `avm-simulator-rs/.rebuild_patterns` already matches `.rs`, `.toml` and `.lock` files under `sp1/`, so an SP1-only change invalidates the simulator's build cache. That is acceptable; do not add an exclusion unless it becomes a nuisance.
- The main workspace's `cargo fmt --check` and `cargo clippy` do not see the excluded SP1 crates. `sp1.sh check` runs both there.

## 8. Checks

1. **Same output.** For the committed fixture and every corpus input, the public values committed inside SP1 equal the native guest output byte for byte (`corpus` command). This is the acceptance test of the integration. It is also the real protection against the next two items.
2. **Dependency drift.** `sp1/program/Cargo.lock` is separate from the main lockfile, so the guest could resolve a different version of a shared crate. `sp1.sh check` compares the versions of every package that appears in both the guest's and `avm-sim-guest`'s dependency trees (`ark-*`, `serde`, `postcard` and their dependencies) and fails on a difference.
3. **Features.** `sp1-lib` depends on `serde` with default features, so `serde/std` is on in the SP1 guest build, unlike in the bare-metal build. That is expected and harmless. `sp1.sh check` prints the features of the `ark-*` crates in the guest build and fails if `asm` or `parallel` is enabled.
4. **No precompiles.** The `syscalls` column (section 6).
5. **Existing suite.** `avm-simulator-rs/bootstrap.sh` and `scripts/run_tests.sh` still pass after the `avm-sim-guest` split and the `exclude` line.

## 9. Worst-case scenarios

### What the numbers mean

v0 is unconstrained. Every number measured here covers execution only. A sound guest must also verify Merkle paths, hash bytecode and derive class ids and addresses (design document, section 11). For transactions dominated by state access or contract loading, v0's cycle count is therefore a lower bound, possibly a loose one. Each result table must say so.

To make that gap visible without building the constrained version, the host tool can report, per input, how many low-level DB lookups of each kind the transaction made (the hinted DBs already see every lookup), next to the measured cost of one Poseidon2 hash in SP1. Multiplying by tree heights (40 to 42) gives a first estimate of the missing work. Optional; do it if the first tables raise the question.

### Method

1. **Baseline from the corpus.** Run `corpus` on the 64 recorded inputs. This gives realistic cycles per AVM instruction and per L2 gas, and the stage breakdown.
2. **Per-opcode cost.** For each candidate opcode, a transaction whose bytecode repeats that opcode until the gas limit. `cycles_simulate / avm_instructions` is then that opcode's cost, and dividing by the opcode's L2 gas cost ranks opcodes by cycles per gas. The worst case for a given gas limit is the opcode with the highest ratio, run at the maximum (`AVM_MAX_PROCESSABLE_L2_GAS` is 6,000,000).
3. **Structural worst cases**, which no single opcode captures. See the list below.
4. **Allocator comparison.** Repeat the baseline and the top few worst cases with `--bump`.

### Producing the inputs

The guest takes hints, and hints are recorded by the C++ witness-generation path driven from TypeScript. Two routes:

- **Recorded through the TypeScript tester (recommended).** `labs/yarn-project/simulator/src/public/fixtures/custom_bytecode_tester.ts` has `deployCustomBytecode` and `executeCustomBytecode`, which run hand-assembled bytecode through the same tester the bb-prover AVM tests use. A new test file under `labs/yarn-project/bb-prover/src/avm_proving_tests/` builds one transaction per scenario, and `scripts/gen_corpus.sh <dir> <test name>` collects the inputs as it does today. The inputs are valid for C++ too, so `gen_cpp_results.mjs` still provides the reference result. Two things to settle: the bb-prover tests also run check-circuit or proving on each transaction, which may be slow at 6,000,000 gas (the input is written before that, so the run can be cut short); and the test file lives in `labs/`, so keeping it means adding it to the labs patch series.
- **Synthesised in Rust.** Editing the bytecode of a recorded input looks simpler but is not: the fee payment write hint is keyed by the new balance, which depends on the gas used, so a changed program misses that hint. A real generator would need a permissive in-memory DB that records hints. Not planned unless the first route proves impractical.

### Candidate scenarios

Candidates, not conclusions; step 2 decides which matter.

| Kind | Scenario |
|---|---|
| Field arithmetic | `FDIV` (a field inversion per instruction), `MUL` and `DIV` on fields |
| Hashing | `POSEIDON2PERM`, `KECCAKF1600`, `SHA256COMPRESSION` |
| Curve | `ECADD` |
| Conversion | `TORADIXBE` with the largest allowed limb count |
| Memory | `CALLDATACOPY` / `RETURNDATACOPY` of large ranges; writes spread over many distinct addresses (stresses the memory representation and, with a bump allocator, heap growth) |
| Control flow | The cheapest opcode in a tight loop (maximum instruction count for the gas limit; measures pure interpreter overhead) |
| Calls | Nested `CALL` to the maximum depth; many short calls |
| Side effects | Public logs at `MAX_PUBLIC_LOG_SIZE_IN_FIELDS`; storage writes, nullifiers, note hashes and L2-to-L1 messages at their per-transaction limits |
| Contracts | 21 distinct contract classes (`MAX_PUBLIC_CALLS_TO_UNIQUE_CONTRACT_CLASS_IDS`) with bytecode of maximum size; 32 enqueued calls |
| Input size | The largest `GuestInput` among the above: measures `cycles_decode` |

Results go in a section appended to this document, as the design document did with its implementation notes: the corpus table summary, the per-opcode ranking, the structural cases, and the allocator comparison.

## 10. Proving

- Initial testing proves on CPU (`SP1_PROVER=cpu`, the default). This machine has no GPU (`nvidia-smi` is absent).
- Every proving measurement is taken twice: capped to 32 CPUs and capped to 64 CPUs. See [Capping the CPUs](#capping-the-cpus).
- Order: `minimal_tx` in `core` mode, then `compressed`; then the bulk input (65,933 AVM instructions); then, if times allow, one worst case. Record wall time, peak memory (`/usr/bin/time -v`), proof size and verification time for each, at both CPU counts.
- Every proof is verified with `client.verify` and its public values are decoded with `avm_sim_guest::decode_output` and compared with the native output.
- `SP1_PROVER=mock` exercises the proving code path without the cost and is the quick check that the plumbing works before a real proof.
- Groth16 and PLONK wrapping are not attempted.

### Capping the CPUs

The cap is set from outside with `taskset`; SP1 has no thread-count option of its own. The 6.10.0 prover sizes its work from three places, and all three follow the process's CPU affinity on Linux: `num_cpus::get()` (used to chunk trace generation), rayon's global pool, and the tokio runtime. `RAYON_NUM_THREADS` alone would cap only the second.

**Which CPUs.** The machine has 2 sockets of 48 cores with 2 threads each: 192 logical CPUs in 4 NUMA nodes. Logical CPU `n` and `n + 96` are the two threads of one core; node 0 holds CPUs 0-23 and 96-119, node 1 holds 24-47 and 120-143. "32 CPUs" and "64 CPUs" are taken as vCPUs in the cloud sense, whole cores with both threads, so the numbers compare with a 32- or 64-vCPU instance:

| Cap | CPU list | Cores | NUMA nodes |
|---|---|---|---|
| 32 | `0-15,96-111` | 16 | node 0 |
| 64 | `0-31,96-127` | 32 | node 0 and 8 cores of node 1 |

The other reading, one thread on each of 32 or 64 distinct cores (`0-31`, `0-63`), would be faster per CPU. `scripts/sp1.sh prove` takes `--cpus 32`, `--cpus 64` or an explicit `--cpu-list <list>`, so either reading is one flag away; the results must record the list used.

**What to record with every proving result**

- The CPU list, and the parallelism the process saw: the host tool prints `std::thread::available_parallelism()` at start-up, which must equal the cap.
- The 1-minute load average before the run (`uptime`). The machine is shared, and the caps only pin this process; they do not keep other work off the same cores. Repeat a run whose load average was high.
- SP1's worker counts. They are fixed defaults, not derived from the CPU count (core workers 4, recursion prover workers 8, recursion executor workers 4, splicing workers 2, setup workers 2), each overridable with a `SP1_WORKER_NUM_*` variable. Leave them at their defaults for the first numbers, at both caps, and say so. Tuning them per CPU count is a follow-up if the 64-CPU run scales poorly.

**Limits of the method**

- `taskset` pins CPUs, not memory. `numactl` is not installed, so memory placement across NUMA nodes is left to the kernel. The 32-CPU list sits in one node, which is the favourable case.
- This session runs under a cgroup quota of 160 CPUs (`cpu.max`) with affinity 0-187. Both caps are below it. An uncapped run would see about 160 CPUs and is not one of the requested measurements.
- Execution (`execute`, `corpus`) is single-threaded in the guest and its cycle counts do not depend on the cap. Only `prove` is run under a cap.

## 11. Milestones

| # | Work | Done when |
|---|---|---|
| S0 | Toolchain. Confirm the unverified items of section 3. Scaffold `sp1/program` with a trivial `main`, build it. Reorder `check_embedded.sh` and update the READMEs so the 64-bit build is the primary one (section 2). | An ELF for `riscv64im-succinct-zkvm-elf` exists and the `succinct` rustc version is recorded in `sp1/README.md`. |
| S1 | Guest and `execute`. The `avm-sim-guest` stage split, the real guest `main`, the host tool's `execute` and `vkey`, the shared input conversion, `scripts/sp1.sh build/execute`. | `execute` on `minimal_tx` exits 0, the public values equal the native output, and the stage breakdown prints. The main workspace's bootstrap still passes. |
| S2 | Corpus and checks. The `corpus` command, `sp1.sh check` (section 8). | All 64 corpus inputs give the native output; the CSV is produced; the checks pass. |
| S3 | Allocator comparison on the corpus. | Both variants measured; the default variant chosen and recorded. |
| S4 | Worst cases (section 9): inputs, per-opcode ranking, structural cases. | The result tables are appended to this document. |
| S5 | Proving (section 10), on CPU, capped to 32 and to 64 CPUs. | `minimal_tx` proved and verified in `core` and `compressed` modes at both caps, with times, peak memory and the recorded context of section 10; the bulk input attempted at both caps and the outcome recorded. |

S5 does not depend on S3 or S4 and can run in parallel with them once S2 is done. Commit per milestone with conventional commit messages (`feat(avm-sim-rs): ...`), as the existing commits on the branch do.

## 12. Risks and open questions

| # | Risk or question | Handling |
|---|---|---|
| 1 | Installing the SP1 toolchain changes the user's home directory. | Ask first; Docker build as the alternative (section 7). |
| 2 | The `succinct` toolchain is older than edition 2024 needs, or newer lints fire in the simulator crates. | S0 checks the version. No `-Dwarnings` in SP1 builds. |
| 3 | Committing 157 KB of public values costs many cycles (software SHA-256 over the whole output). | Measured as `cycles_commit`: 9.29 M cycles, more than the simulation for most corpus inputs. The fix is to commit fewer bytes, not a different hash (section 13). |
| 4 | CPU proving of large inputs is too slow or needs too much memory. | Execution numbers do not depend on it. S5 records what happens; the fallback is a machine with a GPU or the prover network, both outside this plan. |
| 4b | The 32- and 64-CPU numbers are distorted by other load on the shared machine, by NUMA placement, or by SP1's fixed worker counts. | Record load average, CPU list and worker counts with each result; repeat noisy runs (section 10). |
| 5 | The SP1 guest resolves different dependency versions or features than the tested native build. | Section 8, checks 1 to 3. |
| 6 | Worst-case inputs at 6,000,000 gas are slow to record because the TypeScript test also runs check-circuit or proving. | Cut the run short after the input is written, or drive the simulator tester directly with hint collection on. Decide in S4. |
| 7 | Keeping the worst-case test file needs a labs patch. | Decide in S4 whether it is kept or used once. |
| 8 | Results are read as the cost of a sound AVM guest. | Every table carries the unconstrained caveat (section 9). |

## 13. Out of scope, recorded for later

- **Commit fewer bytes, not a different hash.** SP1 hashes the committed bytes with SHA-256 in software: 9.29 M cycles for the 157 KB `GuestOutput`, about 59 cycles per byte (3,800 per 64-byte block), plus 2.89 M for the postcard encoding (section 14.3). Committing a Poseidon2 hash of the output instead would not help: the guest would still hash every byte, and Poseidon2 over BN254 in software costs an estimated 700 cycles per byte, about ten times SHA-256 (a permutation is roughly 500 field multiplications of 100 to 150 RISC-V instructions each, and absorbs 3 field elements, about 93 bytes of payload). That figure is an estimate; measure one permutation in SP1 before relying on it.

  The output is mostly padding, because every array of the public inputs is encoded at its maximum length:

  | Part of `PublicInputs` | Size |
  |---|---|
  | Public log payload (`FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH` = 4096 field elements) | 131 KB (83%) |
  | Note hashes and nullifiers (three arrays of 64 each) | about 12 KB |
  | Setup and app-logic call requests (2 × 32) | about 6 KB |
  | Public data writes (64 × 2 field elements) | 4 KB |
  | L2-to-L1 messages and the rest | a few KB |

  The public inputs carry the length of each array. Commit only the used prefix of each array (a length-prefixed encoding), and let the verifier rebuild the zero padding from the lengths; this needs the entries past each length to be zero, which is to be checked against the C++ public inputs. Encoding and SHA-256 then cost in proportion to the content, a few hundred bytes to a few KB for most corpus transactions: well under 1 M cycles instead of 12.2 M.

  The choice of hash moves cost between the guest and the consumer of the proof. SP1's proof binds the SHA-256 digest of the public values, so a BN254 circuit that checks the AVM public inputs against it pays for SHA-256 in-circuit, which is expensive there; a Poseidon2 digest computed by the guest is cheap in-circuit and expensive in the guest. A compact encoding shrinks both sides whichever hash is used. SP1's SHA-256 precompile (its patched `sha2` crate) would make the guest's side cheap regardless of size, but it is a precompile (next item).
- **Precompiles.** SP1 has syscalls for SHA-256 compression, Keccak-f, BN254 curve and field-tower operations and 256-bit modular multiplication. A precompile-backed implementation of the `avm-sim-crypto` facade would cut cycle counts for field-heavy work. SP1's Poseidon2 syscall is over SP1's own field, not BN254, so it does not apply. The baseline of this plan is what such a change gets compared against.
- **The constrained guest** (design document, section 11). Rerun the worst cases when it lands.
- **ZisK.** Its guest API has the same shape (`ziskos::io::read`, `ziskos::io::commit_slice`, an input file on the host side), and its target is also 64-bit RISC-V. The `avm-sim-guest` stage split and the host tool's comparison logic carry over.

---

## 14. Results

**Every number in this section is for the unconstrained v0 guest.** It trusts its hints: no Merkle paths, no bytecode hashing, no class id or address derivation. A sound guest does all of that on top, so for transactions dominated by state access or contract loading these cycle counts are a lower bound, possibly a loose one.

### 14.1 Status

| Milestone | Commit | Outcome |
|---|---|---|
| S0 | `174593875a` | SP1 6.10.0 installed with `sp1up` (no shell profile edit). `succinct` toolchain: `rustc 1.96.0-dev`, LLVM 22.1.2. The whole simulator builds for `riscv64im-succinct-zkvm-elf` without warnings. `check_embedded.sh` builds `riscv64imac` first. |
| S1, S2 | `ac31360d5c` | Guest stage split, SP1 program, host tool (`execute`, `corpus`, `prove`, `vkey`), `scripts/sp1.sh` (`build`, `check`, `execute`, `corpus`, `prove`, `vkey`). All 64 corpus inputs give public values byte-identical to the native guest output; `sp1.sh check` passes; the main workspace's bootstrap steps and its 84 tests pass. |
| S3 | `8f835624b4` | Both allocators measured on the corpus; SP1's default (TLSF) heap kept. |
| S4 | (this section) | Worst cases taken from the corpus only (see 14.4). |
| S5 | `755e5db5ab` (memory limit) | `minimal_tx` proved and verified in core mode at 32 and 64 CPUs and in compressed mode at 32 CPUs; the bulk input exceeded 100 GB in core mode at 32 CPUs and was killed (see 14.5). |

### 14.2 Departures from the plan and findings

- **`protoc` is a build prerequisite** of `sp1-sdk` 6.10.0 (`sp1-prover-types` runs `prost-build`). Installed with `apt-get install protobuf-compiler` (3.21.12).
- **`execute` and `corpus` use `LightProver`**, not `ProverClient::from_env()`. Creating the CPU prover costs about 30 s of wall time and 400 s of CPU per process; `LightProver` executes without that. `prove` and `vkey` still use `from_env()`.
- **The stage breakdown needs `sp1-sdk`'s `profiling` feature**, and that feature also switches SP1's executor from its native x86_64 backend to the portable one: 25% slower (bulk input: 8.3 to 8.7 s with it, 6.4 to 6.7 s without). Cycle counts are identical. The host tool enables `profiling` by default; `--no-profiling` builds it without, in `script/target/no-profiling`, and `prove` always uses that build.
- **Report fields.** In SP1 6.10 `ExecutionReport::syscall_counts` counts only syscalls that have their own chip, so I/O, commit and halt are not in it. The column is therefore named `precompile_calls`, and is 0 for every input, as it must be. `touched_memory_addresses` is always 0 in 6.10, so the CSV drops it.
- **ELF embedding.** `include_elf!` points at the guest's target directory, which the default and `bump` variants share, so a build of one variant could embed the other's ELF. `build.rs` copies the ELF into the host build's `OUT_DIR` (per feature set) and the tool embeds that copy.
- **Dependency drift found and fixed.** The guest's lockfile had resolved `zeroize` 1.9.2 against the main workspace's 1.9.1; pinned to 1.9.1. The drift check compares `avm-sim-guest`'s subtree in both lockfiles package by package; the guest side also has packages that SP1's crates enable through features (`block-buffer`, `getrandom`, `libc`, `wasi`), which are not drift.
- **The `succinct` toolchain contains `rustc` only.** `cargo tree` for the guest target runs the host cargo with `RUSTC` pointing at it; the program's clippy runs on the host target with Rust 1.91.1.
- **S4 uses the corpus only**: no new tests and no hand-assembled bytecode, so there is no per-opcode ranking (see 14.4).

### 14.3 Corpus baseline

64 inputs (44 bb-prover, 20 end-to-end), default allocator, `profiling` on.

| Cycles | min | median | max | share of all cycles |
|---|---|---|---|---|
| total per transaction | 13.4 M | 16.5 M | 137.4 M | |
| decode (postcard `GuestInput`) | 0.38 M | 1.10 M | 15.3 M | 10.2% |
| simulate | 0.80 M | 2.93 M | 121.8 M | 38.6% |
| encode (postcard `GuestOutput`) | 2.89 M | 2.89 M | 2.89 M | 12.1% |
| commit (SHA-256 of the output, in software) | 9.29 M | 9.29 M | 9.29 M | 39.0% |

- **The output dominates small transactions.** The `GuestOutput` is 157,014 to 157,048 bytes for every input (the public inputs are mostly fixed-size arrays), so encoding and committing it costs a constant 12.2 M cycles, more than the simulation of all but 16 inputs. Committing a hash of the same bytes would not remove this cost (Poseidon2 in software costs more per byte than SHA-256); committing only the used part of each array would (section 13).
- **Decoding** costs about 24 cycles per input byte (median); the largest input, 1.16 MB (`avm_contract_class_limits`, 21 contract classes), costs 15.3 M.
- **Simulation** costs 1,112 to 26,472 cycles per AVM instruction over the 25 inputs with at least 1,000 instructions, median 2,345. The bulk input (65,933 instructions): 1,848 per instruction, 63.8 per L2 gas.
- Totals: 1.52 G cycles for 236,119 AVM instructions; SP1 execution at about 17 M cycles/s with `profiling` on.
- No precompile was called by any input.

### 14.4 Worst cases from the corpus

The per-opcode method of section 9 needs hand-assembled transactions; it was not done. These are the most expensive recorded transactions by each measure.

**L2 gas does not predict the cost.** Six inputs use the full 6,000,000 L2 gas (out-of-gas reverts) and cost only 15 to 53 M cycles: storage writes, calls and similar opcodes spend thousands of gas in few instructions. Cycles per L2 gas of the simulation stage, for the inputs that use at least 100,000 L2 gas:

| Input | simulate cycles / L2 gas | AVM instructions | L2 gas | simulate cycles | total cycles |
|---|---|---|---|---|---|
| `avm_msm_scalar_modulus.002` (MSM) | 175.7 | 3,007 | 109,260 | 19.2 M | 32.4 M |
| `avm_bulk.001` | 63.8 | 65,933 | 1,910,742 | 121.8 M | 137.4 M |
| `e2e_fees_failures.004` | 44.9 | 932 | 128,494 | 5.8 M | 20.5 M |
| `avm_check_circuit_amm.007` | 43.4 | 1,342 | 161,527 | 7.0 M | 21.0 M |
| `e2e_fees_failures.009` | 42.6 | 1,172 | 185,480 | 7.9 M | 22.0 M |
| `avm_proven_gadgets.004` | 39.1 | 18,131 | 515,256 | 20.2 M | 33.6 M |
| `avm_proven_gadgets.002` | 38.0 | 26,735 | 810,660 | 30.8 M | 44.4 M |

Most expensive per AVM instruction (simulation stage, at least 1,000 instructions): the 6,000,000-gas reverts of `avm_check_circuit1` (26,472, 12,199 and 10,138 cycles per instruction), whose instructions are mostly storage, calls and nullifier checks.

**Extrapolation to the gas limit** (`AVM_MAX_PROCESSABLE_L2_GAS` = 6,000,000). A transaction that kept the MSM's density for the whole limit would need about 1.05 G cycles of simulation; one with the bulk input's mix, about 380 M. Add 12.2 M for the output and the decode of its input. These are extrapolations from the densest recorded mixes, not measured worst cases: the corpus has no transaction that is both dense and at the gas limit, and a single opcode repeated could be denser than the MSM's mix.

**Structural cases present in the corpus:**

| Case | Input | Cost |
|---|---|---|
| Largest input (21 contract classes) | `avm_contract_class_limits.001` / `.002` | 1.16 MB; decode 15.3 M cycles, 36% of its 42.3 M total |
| Most AVM instructions | `avm_bulk.001` | 65,933 instructions, 137.4 M cycles |
| Most cycles at the gas limit | `avm_check_circuit1.001` | 6,000,000 L2 gas, 2,784 instructions, 53.4 M cycles |
| Smallest transaction | `e2e_deploy_deploy_method_parallel.007` | 64 instructions, 13.4 M cycles, 94% of them output and decode |

**Allocator** (bump / default cycles) on these inputs: bulk 0.992, MSM 0.997, `avm_check_circuit1.001` 0.996, `avm_check_circuit1.005` 0.983, `avm_proven_gadgets.002` 0.995, `avm_contract_class_limits.001` 1.000 (SP1 gas 1.023). Corpus-wide: 0.995 for cycles, 1.002 for SP1's gas estimate. The default heap stays the chosen variant.

### 14.5 Proving

CPU proving (`SP1_PROVER=cpu`), `scripts/sp1.sh prove`, the host tool built without `profiling`, SP1's worker counts at their defaults (not overridden). Every proof was verified and its public values equal the native guest output. Wall time includes about 25 s of creating the CPU prover; peak memory is the process's maximum resident set (`/usr/bin/time`). The machine is shared and was heavily loaded during every run (1-minute load average at the start in the table, on 188 CPUs); `taskset` pins the prover to its CPUs but does not keep other work off them, so the times are upper bounds for an idle machine.

| Input | Mode | CPUs (list) | Load at start | Prove | Wall | Peak memory | Proof | Verify |
|---|---|---|---|---|---|---|---|---|
| `minimal_tx` (13.3 M cycles) | core | 32 (`0-15,96-111`) | 141 | 163.3 s | 188.8 s | 46.3 GB | 4.42 MB, 3 shards | 0.21 s |
| `minimal_tx` | core | 64 (`0-31,96-127`) | 157 | 129.7 s | 157.4 s | 48.0 GB | 4.42 MB, 3 shards | 0.20 s |
| `minimal_tx` | compressed | 32 | 158 | 188.5 s | 213.3 s | 49.3 GB | 1.27 MB | 0.05 s |

| `avm_bulk.001` (137.4 M cycles) | core | 32 (`0-15,96-111`) | 104 | killed | 203.0 s | over 100 GB (killed at 105 GB) | | |

**The bulk input did not fit in 100 GB.** Its core proof at 32 CPUs was killed by the `--max-memory-gb 100` watchdog after 203 s: resident memory was 6.6 GiB after 1 minute, 47 GiB after 2, 74 GiB after 3, and crossed 100 GB (98 GiB) shortly after. It was not attempted at 64 CPUs, nor in compressed mode. `minimal_tx` (3 shards) peaks at 46 to 49 GB; the bulk input is ten times its cycles. SP1's worker counts are fixed defaults (4 core workers, overridable with `SP1_WORKER_NUM_CORE_WORKERS` and the other `SP1_WORKER_*` variables), not derived from the CPU count, so a 64-CPU run is not expected to need less. Why memory grows with the input and how to cap it is the next thing to analyse.

`minimal_tx` in compressed mode at 64 CPUs was stopped before it finished, as not needed. Setup (`client.setup`) takes 1.5 to 1.7 s. The verification key hash of the guest is `0x00a5e3b9a6cf1490677b830e3f7961af2e6068879464391dccef5bc7b3a7006d`.

---

## 15. Proving memory

Why CPU proving needed 46 to 49 GB for `minimal_tx` and more than 100 GB for the bulk input (section 14.5). SP1 6.10.0, CPU prover, core mode, 32 CPUs unless stated; memory sampled every second from the prover's resident set, with SP1's worker logs (`RUST_LOG=info,sp1_prover::worker=debug`, which the host tool now honours).

### 15.1 Summary

- **Base: about 6.5 GiB**, taken while the CPU prover is created (about 25 s), before any shard exists. It holds the recursion programs and their proving keys, which core proofs never use.
- **Each shard in flight adds memory in proportion to its trace area.** A shard of SP1's default size (trace area 2^28 + 2^27 elements, about 7.4 M cycles of this guest) adds 20 to 24 GiB while it is proven; a quarter of that area, 6 to 8 GiB. That is roughly 50 to 75 bytes per trace element.
- **Up to 4 shards are in flight** by default. Memory ≈ 6.5 GiB + shards in flight × memory per shard. The bulk input put 4 default-size shards in flight and crossed 100 GB in 3.4 minutes; `minimal_tx` has only 2 execution shards and a small memory shard, hence its 46 to 49 GB.
- **Proving streams.** Memory stays bounded by the shards in flight however long the input is: the bulk input with quarter-size shards stayed flat over the three batches of 4 shards it completed.
- **The number of CPUs changes speed, not memory.** Each shard is proven with all CPUs; 32 and 64 CPUs peaked at the same memory.
- **The guest is negligible**: about 1 MB of touched memory inside SP1 with either allocator, at most 4.4 MB under a bump allocator natively over the whole corpus.
- `scripts/sp1.sh prove` now cuts shards of about 2^21 cycles by default (15.6).

### 15.2 How SP1 6.10 proves on CPU

From the sources of `sp1-prover`, `sp1-core-executor` and `sp1-hypercube` 6.10.0, and the logs:

1. **Prover creation.** `ProverClient::from_env()` builds a local worker whose recursion prover compiles the compose programs (arities 1 to 4) and the deferred program, sets up their proving keys, and prepares the shrink and wrap provers. No option skips this for core proofs.
2. **Execution.** The minimal executor runs the whole program first (bulk input: 137 M cycles in 0.9 s, 155 MHz), producing trace chunks.
3. **Sharding.** Splicers cut the trace into shards: a shard ends when its trace area reaches `ELEMENT_THRESHOLD` (default 2^28 + 2^27) or the height of one of its tables reaches `HEIGHT_THRESHOLD` (default 2^22). `SHARD_SIZE` (default 2^24) does not cut shards; it only sizes the preallocation of each shard's event vectors (`SHARD_SIZE >> 3` entries each). For this guest the area is reached first, at 43 to 57 trace elements per cycle, so the default shard is about 7.4 M cycles and lowering `HEIGHT_THRESHOLD` to 2^21 alone barely changes the shards.
4. **Shard proofs.** Each shard is rebuilt into an execution record (about 1.7 s), its dependencies generated (about 0.6 s), then set up and proven, which is nearly all of the time and memory. Setup (the program's preprocessed traces) is repeated for every shard unless `SP1_WORKER_USE_FIXED_PK=true`.
5. **Concurrency.** `SP1_WORKER_NUM_CORE_WORKERS` (default 4) shards are proven at once, and the CPU worker hard-codes 4 prover permits. Each shard proof is itself parallel over all CPUs. New shard tasks are queued only as earlier ones finish: 6 minutes into the bulk run, 26 of its about 79 shards had been queued.
6. **Global memory shard.** After the last shard is spliced, one more shard initialises and finalises every memory word the guest touched.

### 15.3 Measurements

`minimal_tx` (13.3 M cycles), core mode, 32 CPUs:

| Run | Settings | Execution shards (cycles) | Time per shard | Prove time | Peak memory |
|---|---|---|---|---|---|
| defaults | 4 workers | 7.44 M, 5.91 M | | 142.5 s | 49.2 GB |
| one worker | 1 worker | 7.44 M, 5.91 M | 101 s, 107 s (memory shard 31 s) | 249.3 s | 35.5 GB |
| lower height | 1 worker, `HEIGHT_THRESHOLD` 2^21 | 7.44 M, 5.17 M, 0.74 M | 101 s, 105 s, 26 s (memory shard 17 s) | 266.4 s | 35.5 GB |
| quarter area | 1 worker, `ELEMENT_THRESHOLD` 2^26 + 2^25 | 8 shards of 1.1 to 1.8 M | 24 to 34 s | 266.5 s | 19.7 GB |
| `sp1.sh prove` defaults (15.6) | 4 workers, `--shard-log2 21` | 8 shards of 1.1 to 1.8 M | | 135.9 s | 32.4 GB |

- With one worker, memory falls back to about 10 GiB between shards (the base plus memory the allocator keeps) and rises by 20 to 24 GiB for each default-size shard, by 6 to 8 GiB for each quarter-size one.
- A shard of 5.9 M cycles took as long as one of 7.4 M: tables are padded to powers of two, so a shard costs what its padded shape costs.
- Smaller shards barely change the total proving time on CPU (249 s against 266 s with one worker), since every shard already uses all CPUs. The core proof grows with the number of shards: 4.4 MB for 3 shards, 13.1 MB for 9.
- After proving, 10 to 18 GiB stays resident until the process exits.

Bulk input (137.4 M cycles), core mode:

| Run | Settings | Outcome |
|---|---|---|
| defaults, 32 CPUs | 4 workers, default shards | killed at 105 GB after 203 s: 6.6 GiB at 1 minute, 47 at 2, 74 at 3 |
| quarter area, 64 CPUs | 4 workers, `ELEMENT_THRESHOLD` 2^26 + 2^25 (shards of about 2.36 M cycles, about 79 in all) | 12 shards proven in batches of 4, about 80 s per batch; memory flat, per-minute mean 31 to 39 GiB, peak 50.8 GiB; stopped after 16 minutes |

The second bulk run slowed down in its third batch and made no progress in its fourth while the machine-wide memory use reported by SP1 was 92 to 97% (752 GB in all; this process held at most 50.8 GiB). It was stopped there. Since then `sp1.sh prove` runs on 32 CPUs and with a 100 GB limit by default.

### 15.4 The guest's memory

Natively, with a counting allocator around the three stages of `avm_sim_guest::run` (a bump allocator's footprint is the total allocated; a freeing allocator's is the peak live):

| Input | decode | simulate: allocated / peak live | encode | input + stages under bump |
|---|---|---|---|---|
| `minimal_tx` | 0.01 MB | 0.17 / 0.17 MB | 0.52 MB | 0.7 MB |
| bulk (65,933 AVM instructions) | 0.14 MB | 1.42 / 0.87 MB (2,160 allocations) | 0.52 MB | 2.2 MB |
| `avm_contract_class_limits.001` (1.16 MB input) | 1.16 MB | 1.55 / 1.28 MB | 0.52 MB | 4.4 MB |

Over the 64 corpus inputs the total under bump is at most 4.4 MB, median 0.9 MB. Inside SP1, the global memory shard of `minimal_tx` finalises 142,308 words with the default allocator and 136,744 with the bump allocator (initialising 77,757 and 78,442): about 1.1 MB either way. The bulk input's figure was not measured inside SP1, since that shard is emitted only after the last execution shard is spliced; natively it is 2.2 MB. Small inefficiencies exist (the output is encoded with 15 reallocations; the raw input stays alive next to its decoded copy) but they are irrelevant to proving memory.

### 15.5 Levers

| Lever | Effect | How |
|---|---|---|
| Shard size | memory per shard in flight, number of shard proofs | `ELEMENT_THRESHOLD` (and `HEIGHT_THRESHOLD` with it); `sp1.sh prove --shard-log2` |
| Shards in flight | memory, a little speed | `SP1_WORKER_NUM_CORE_WORKERS`; at most 4 (hard-coded permits) |
| Base (6.5 GiB, 25 s) | the recursion setup, unused by core proofs | not configurable; see below |
| Allocator retention | memory kept between shards and after proving | untested: jemalloc or mimalloc in the host tool |
| Number of CPUs | speed only | `sp1.sh prove --cpus` |
| Setup per shard | time, more so with small shards | `SP1_WORKER_USE_FIXED_PK=true` sets up the program once instead of for every shard; not measured |

The base cannot be switched off. In `SP1RecursionProver::new` the compose programs (arities 1 to 4), the deferred program and the shrink prover are set up eagerly; only the wrap prover is built on first use. Ways to avoid paying it for core proofs, from least to most work:

1. Pay it once per process: prove several inputs in one process (a corpus command for proving, or a long-lived prover). Still 25 s and 6.5 GiB, but once.
2. Defer it with a patched `sp1-prover` (`[patch.crates-io]`): build the compose, deferred and shrink setups on first use, as the wrap prover already is. Core proofs then never pay it. A small change, but a fork to keep until SP1 does the same.
3. Bypass SP1's worker and drive its core shard prover directly (execution, splicing into shard records, shard proofs, the global memory shard). No recursion setup at all, but a reimplementation of the controller pipeline.

### 15.6 Sharding defaults of `scripts/sp1.sh prove`

`--shard-log2 n` (default 21) sets `ELEMENT_THRESHOLD = 48 × 2^n`, `HEIGHT_THRESHOLD = 2^n` and `SHARD_SIZE = 2^n`, except for those already set in the environment. With n = 21 that is the quarter area measured above: shards of 1.1 to 1.8 M cycles for `minimal_tx` and about 2.4 M for the bulk input. With these defaults `minimal_tx` proves in 135.9 s with a peak of 32.4 GB, against 142.5 s and 49.2 GB with SP1's defaults (15.3); its core proof is 13.1 MB instead of 4.4 MB. The core workers stay at SP1's default of 4. `prove` also runs on 32 CPUs and with a 100 GB memory limit by default, and prints all of these with each result.

### 15.7 Next steps

1. Calibrate memory per shard against shard size: `minimal_tx` with one worker at `--shard-log2` 23, 22, 21 and 20. Measure `SP1_WORKER_USE_FIXED_PK=true` at the same time.
2. Prove the bulk input end to end with the defaults of 15.6, when the machine is quiet: memory over all its shards, total time, and the guest's touched memory.
3. Avoid the 6.5 GiB and 25 s base for core proofs (15.5).
4. Try another allocator in the host tool.
5. Measure compressed mode with small shards: more shards means more recursion work.

