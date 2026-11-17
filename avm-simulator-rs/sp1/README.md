# avm-simulator-rs/sp1

The AVM simulator's generic guest (`avm-sim-guest`) as an [SP1](https://github.com/succinctlabs/sp1)
program, and a host tool that executes it in SP1, measures its cost and proves it.

**The guest is unconstrained**, like the simulator it wraps: it trusts its hints and performs no
Merkle, hashing or derivation checks. A proof of its execution only shows that the outputs follow
from whatever the hints claim, and cycle counts measured here are a lower bound for a sound guest.

## Layout

| Directory | Contents |
|---|---|
| `program/` | The guest, `avm-sim-sp1-program`, built for `riscv64im-succinct-zkvm-elf` |
| `script/` | The host tool, `avm-sim-sp1` |

Each is a standalone cargo workspace with its own `Cargo.lock`. The main workspace excludes `sp1/`:
the SP1 SDK needs a newer Rust than the main workspace is pinned to, and its dependencies would
otherwise enter the main build graph and the feature guard of `scripts/check_embedded.sh`. The
simulator crates are path dependencies and need no change for SP1.

## Prerequisites

SP1 6.10.0, all crates pinned with `=6.10.0`. Install it without editing the shell profile:

```bash
mkdir -p ~/.sp1/bin
curl -sSfL https://raw.githubusercontent.com/succinctlabs/sp1/main/sp1up/sp1up -o ~/.sp1/bin/sp1up
chmod +x ~/.sp1/bin/sp1up
~/.sp1/bin/sp1up --version v6.10.0
```

This installs `cargo-prove` in `~/.sp1/bin` and SP1's Rust toolchain in `~/.sp1/toolchains`, linked
in rustup as `succinct`. The official installer (`curl -L https://sp1up.succinct.xyz | bash`) does
the same and also adds `~/.sp1/bin` to `PATH` in the shell profile.

The SDK's build also needs `protoc` (`apt-get install protobuf-compiler`).

| Toolchain | Version | Used for |
|---|---|---|
| `succinct` (`rustc +succinct --version`) | `rustc 1.96.0-dev`, LLVM 22.1.2 | the guest, target `riscv64im-succinct-zkvm-elf` |
| `1.91.1` (`rust-toolchain.toml`) | `rustc 1.91.1 (ed61e7d7e 2025-11-07)` | the host tool |

The guest target is 64-bit RISC-V with no compressed instructions and no atomics (`rv64im`), the
simulator's primary target. The guest crate is a `std` crate (SP1's `std` for that target); the
simulator crates it depends on stay `no_std`. The `succinct` toolchain has `rustc` only; cargo comes
from the host toolchain.

## The guest

`program/src/main.rs` reads a postcard `GuestInput` with `sp1_zkvm::io::read_vec`, runs the three
stages of `avm_sim_guest::run` (`decode_input`, `simulate`, `encode_output`) and commits the postcard
`GuestOutput` whole with `sp1_zkvm::io::commit_slice`. SP1 hashes the committed bytes with SHA-256
inside the guest, in software. A guest error panics, so the program exits with a non-zero code and
no valid proof exists; a reverted transaction is a successful run whose output says so. There are
no precompiles and no `[patch]` entries: all cryptography is plain Rust.

The guest prints `cycle-tracker-report-start/end` lines around each stage and around the commit.
The host reports the cycles of each stage when it is built with `sp1-sdk`'s `profiling` feature.

## The host tool

```bash
../scripts/sp1.sh build [--bump] [--no-profiling]
../scripts/sp1.sh check
../scripts/sp1.sh execute --avm-inputs <file> [--bump]
../scripts/sp1.sh corpus <dir> [-o results.csv] [--bump]
../scripts/sp1.sh prove --avm-inputs <file> [--mode core|compressed] [--cpus 32|64] [--max-memory-gb <n>]
../scripts/sp1.sh vkey
```

Every command that takes an input accepts `--avm-inputs` (msgpack `AvmProvingInputs`, the input of
`bb-avm avm_simulate`) or `--guest-input` (postcard `GuestInput`).

- `execute` runs the guest in SP1's executor without proving, prints the cycle count with its
  breakdown by stage, cycles per AVM instruction and per L2 gas, the precompile calls and SP1's gas
  estimate, and compares the committed public values with the native guest's output byte for byte.
  It fails on a difference or a non-zero exit code.
- `corpus` does the same for every `*.bin` of a directory (except `*.cpp_result.bin`), writes one
  CSV row per input and a summary, and continues past failures.
- `prove` sets up the keys, proves (`core`: one proof per shard; `compressed`: one recursive proof),
  verifies, and compares the proof's public values with the native output. `sp1.sh` runs it under
  `taskset` for `--cpus 32` (CPUs 0-15,96-111: 16 cores with both threads, one NUMA node) or
  `--cpus 64` (0-31,96-127), prints the load average before the run and the wall time and peak
  memory after it, and with `--max-memory-gb` kills the prover once its resident memory exceeds
  the limit. `SP1_PROVER=mock` checks the plumbing without proving. CPU proving needs a lot of
  memory with SP1's default worker counts: `minimal_tx` (13 M cycles, 3 shards) peaks at 46 to 49
  GB in core or compressed mode, and the bulk input of the corpus (137 M cycles) went past 100 GB
  in core mode at 32 CPUs.
- `vkey` prints the verification key hash of the embedded guest.
- `check` runs `cargo fmt --check` and clippy in both SP1 workspaces, which the main workspace's
  checks do not see; checks that the guest's lockfile resolves every package of `avm-sim-guest`'s
  dependency tree to the same version as the main workspace's; checks that no arkworks crate has
  `asm` or `parallel` enabled in the guest build (`serde/std` is on there, through `sp1-lib`, which
  is expected); then executes the committed `minimal_tx` fixture.

`--bump` builds the guest with SP1's bump allocator (never frees) instead of its default TLSF heap.
`build.rs` copies the guest's ELF into the host build's `OUT_DIR`, which cargo keeps per feature
set, so each variant embeds its own guest.

**The default heap is the chosen variant.** On the 64 corpus inputs the bump allocator saves 0.5%
of the cycles (0.9% of the simulation's; at most 6.8% on one input) while SP1's gas estimate is
0.2% higher (at most 2.4%), and a heap that never frees grows without bound on long transactions.

`execute` and `corpus` use SP1's `LightProver`, which executes without the proving machinery; the
CPU prover takes about 30 s to start. The `profiling` feature, on by default, makes SP1's executor
use its portable backend instead of the native x86_64 one, about 25% slower; `--no-profiling`
builds the tool without it in `script/target/no-profiling`, and `prove` always uses that build.

### CSV columns of `corpus`

| Column | Meaning |
|---|---|
| `guest_input_bytes`, `guest_output_bytes` | Sizes of the postcard input and output |
| `revert_code` | 0 ok, 1 app logic reverted, 2 teardown reverted, 3 both |
| `avm_instructions` | AVM instructions executed (native run of the simulator) |
| `l2_gas_used` | Public L2 gas used: setup, app logic and teardown, as used rather than billed |
| `cycles` | RISC-V instructions executed in SP1 |
| `cycles_per_avm_instruction`, `cycles_per_l2_gas` | `cycles` divided by the two above |
| `cycles_decode`, `cycles_simulate`, `cycles_encode`, `cycles_commit` | Per stage (empty without `profiling`) |
| `precompile_calls` | SP1 6.10 counts only syscalls with their own chip, so this is the number of precompile calls; it must be 0 |
| `sp1_gas` | SP1's gas estimate for proving |
| `execute_ms` | Wall time of the SP1 execution |

SP1 6.10's execution report also has `touched_memory_addresses`, but it is always 0, so the CSV
leaves it out.
