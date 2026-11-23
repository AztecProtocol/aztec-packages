# aztec-rs/sp1

Guest programs for [SP1](https://github.com/succinctlabs/sp1), and a host tool that executes them in
SP1, measures their cost and proves them. The first program is the AVM simulator's generic guest
(`avm-guest`); the proof verifiers and the honk-epoch and IPA programs came after it.

| Program | What it does | `sp1.sh` |
|---|---|---|
| AVM simulator (`src/main.rs`) | simulates a public transaction | no `--program` |
| `chonk` | verifies Chonk proofs, with SHA-256 transcripts | `--program chonk --chonk` |
| `honk` | verifies UltraHonk rollup proofs, with Keccak transcripts | `--program honk --honk` |
| `honk-epoch` | verifies an epoch's tx base proofs | `--program honk-epoch --honk-epoch` |
| `ipa` | checks IPA claims and proofs | `--program ipa --ipa` |

The header of `scripts/sp1.sh` describes each program and its input.

**The AVM guest checks the contracts it runs, not the world state.** Like the simulator it wraps, it
trusts the world-state answers it is given and performs no Merkle checks. It checks the contract
DB's answers: each class's id must derive from the payload of the contract class log that
published its bytecode, whose SHA-256 digest is the class's bytecode commitment, and each contract
instance must derive its address and have the class its updates give. A proof of its execution
only shows that the outputs follow from whatever the world-state answers claim, and cycle counts
measured here are a lower bound for a sound guest. The honk-epoch program (`honk-epoch.rs`) also
checks every world-state read against the trees' roots. The chonk-epoch program is ZisK's only, for
now.

## Layout

| Directory | Contents |
|---|---|
| `program/` | The guests, built for `riscv64im-succinct-zkvm-elf`: the AVM simulator's (`src/main.rs`, package `aztec-sp1-program`) and one binary per other program in `src/bin/` |
| `script/` | The host tool, `aztec-sp1` |

Each is a standalone cargo workspace with its own `Cargo.lock`. The main workspace excludes `sp1/`:
the SP1 SDK needs a newer Rust than the main workspace is pinned to, and its dependencies would
otherwise enter the main build graph. The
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

## The AVM guest

`program/src/main.rs` reads an encoded `GuestInput` with `sp1_zkvm::io::read_vec`, decodes it and
simulates the transaction (`decode_input`, `simulate`), then commits a summary of the output with
`sp1_zkvm::io::commit_slice`. The summary (`avm_guest::summarize_output`, 88 bytes) holds the
revert code, the gas used, the side-effect counts and a fingerprint of the end state and side
effects. It replaces the whole encoded `GuestOutput` (about 157 KB), whose encoding and hashing
cost a fixed 12 M cycles that would hide everything else in the measurements. With the
`full-output` feature the guest commits the whole output, as `avm_guest::run` returns it. SP1
hashes the committed bytes with SHA-256 inside the guest, in software. A guest error panics, so the program exits with a non-zero code and
no valid proof exists; a reverted transaction is a successful run whose output says so. There are
no `[patch]` entries.

**Precompiles.** The program enables `avm-guest`'s `sp1` feature, under which field
multiplication uses SP1's `UINT256_MUL` precompile (`x * y mod p` in one call, about 38 cycles with
the copies of its operands, against about 270 for a software multiplication). `Fr` holds its
canonical integer, which the precompile multiplies directly. The SHA-256 of each bytecode
compresses every block with the `SHA_EXTEND` and `SHA_COMPRESS` precompiles. All other
cryptography, the AVM's SHA-256 compression opcode included, is plain Rust.

**Advice.** Field inverses (Grumpkin point addition in `ECADD`, and `FDIV`) are cheaper to check
than to compute: one multiplication against tens of thousands of cycles. The simulator obtains
them through an `Advisor` (`avm_guest::advice`) and checks each one. The program's advisor
computes them in SP1's unconstrained mode, which SP1 executes without proving, and reads them back
from the hint stream; a value that fails its check stops the program. Natively, and in the tests,
the inverses are computed in place.

**DB answers.** The guest does not read the hints. The host builds its input by simulating the
transaction natively against DBs that answer from the hints, and records every answer in the order
the simulation asks (`avm_guest::db_answers`). In SP1 the guest's DBs return those answers one
after the other: decoding, indexing and searching the hints costs no cycles, and each contract's
bytecode is copied once. The input is encoded in 64-bit words, which SP1 reads to an address
aligned for them, so the program uses them where they are (a word is one load; at an arbitrary
byte offset it would be eight), and the answers are decoded only when their queries ask for them. SP1's unconstrained mode cannot host the hinted DBs instead: SP1 discards
an unconstrained block's memory writes when it ends, so their state would not survive from one
query to the next, and allows no syscall but `write` inside one, so it could not read the input.

The guest prints `cycle-tracker-report-start/end` lines around each stage (`decode`, `simulate`,
and `encode` with `full-output`) and around the commit.
The host reports the cycles of each stage when it is built with `sp1-sdk`'s `profiling` feature.

## The host tool

```bash
../scripts/sp1.sh build [--bump] [--full-output] [--no-profiling]
../scripts/sp1.sh check
../scripts/sp1.sh execute --avm-inputs <file> [--bump] [--full-output]
../scripts/sp1.sh corpus <dir> [-o results.csv] [--bump] [--full-output]
../scripts/sp1.sh prove --avm-inputs <file> [--mode core|compressed|plonk|groth16] [--full-output] [--shard-log2 <n>] [--cpus 32|64] [--max-memory-gb <n>]
../scripts/sp1.sh vkey
../scripts/sp1.sh vkey --program honk-epoch --honk-epoch ../testdata/epoch [-o keys.json]
../scripts/sp1.sh prove --program honk-epoch --honk-epoch <dir> [--mode core|compressed|plonk|groth16] [-o proof.bin] [--shard-log2 <n>] [--cpus 32|64] [--max-memory-gb <n>]
```

Every command that takes an input accepts `--avm-inputs` (msgpack `AvmProvingInputs`, the input of
`bb avm_simulate`) or `--guest-input` (encoded `GuestInput`).

- `execute` runs the guest in SP1's executor without proving, prints the cycle count with its
  breakdown by stage, cycles per AVM instruction and per L2 gas, the precompile calls and SP1's gas
  estimate, and compares the committed public values byte for byte with those of the same guest run
  natively: the summary, or the whole output with `--full-output`. It fails on a difference or a
  non-zero exit code.
- `corpus` does the same for every `*.bin` of a directory (except `*.cpp_result.bin`), writes one
  CSV row per input and a summary, and continues past failures.
- `prove` sets up the keys, proves (`core`: one proof per shard; `compressed`: one recursive proof;
  `plonk`: the compressed proof wrapped in PLONK over BN254, which SP1's verifier contract takes;
  `groth16`: the same wrapped in Groth16 over BN254, a smaller proof that is cheaper to verify),
  verifies, and compares the proof's public values with the native guest's. `sp1.sh` runs it under
  `taskset`, on 32 CPUs by default (0-15,96-111: 16 cores with both threads, one NUMA node;
  `--cpus 64` is 0-31,96-127), with shards of at most 48 × 2^21 trace elements (`--shard-log2`, see below), and
  kills the prover once its resident memory exceeds `--max-memory-gb` (default 50). It prints the
  sharding settings, the load average before the run, the time of each step (creating SP1's prover,
  key setup, proving, verification) and the wall time and peak memory after it. Creating the CPU
  prover takes about 20 s, paid by every run.
  `SP1_PROVER=mock` checks the plumbing without proving. `plonk` needs SP1's PLONK circuit
  artifacts, which the prover downloads to `~/.sp1/circuits/plonk` on first use (2.3 GB), and
  gnark: `sp1-gpu-server` links it, while SP1's CPU prover runs it in Docker. `groth16` is the same
  with SP1's Groth16 artifacts (`~/.sp1/circuits/groth16`, 6.2 GB). With
  `--program honk-epoch --honk-epoch <dir>` it proves the honk-epoch program on the fixture (the
  tool's `honk-epoch-prove`) and compares the public values with the native run's digest.
- `vkey` prints the verification key hash of the embedded guest, the program key SP1's verifier
  contract takes. With `--program honk-epoch --honk-epoch <dir>` it prints the honk-epoch
  program's, computed by the light node and by the CPU prover, which must agree, and the public
  values the program commits on the fixture; `scripts/gen_epoch_program_keys.sh` writes them, and ZisK's, to
  `l1-contracts/test/fixtures/epoch_program_keys.json`.
- `check` runs `cargo fmt --check` and clippy in both SP1 workspaces, which the main workspace's
  checks do not see; checks that the guest's lockfile resolves every package of `avm-guest`'s
  dependency tree to the same version as the main workspace's; checks that no arkworks crate has
  `asm` or `parallel` enabled in the guest build (`serde/std` is on there, through `sp1-lib`, which
  is expected); then executes the epoch fixture's first public transaction.

`--bump` builds the guest with SP1's bump allocator (never frees) instead of its default TLSF heap.
`--full-output` builds it with its `full-output` feature. `build.rs` copies the guest's ELF into the
host build's `OUT_DIR`, which cargo keeps per feature set, so each variant embeds its own guest.

**The default heap is the chosen variant.** On the 64 corpus inputs the bump allocator saves 0.5%
of the cycles (0.9% of the simulation's; at most 6.8% on one input) while SP1's gas estimate is
0.2% higher (at most 2.4%), and a heap that never frees grows without bound on long transactions.

`execute` and `corpus` use SP1's `LightProver`, which executes without the proving machinery; the
CPU prover takes about 30 s to start. The `profiling` feature, on by default, makes SP1's executor
use its portable backend instead of the native x86_64 one, about 25% slower; `--no-profiling`
builds the tool without it in `script/target/no-profiling`, and `prove` always uses that build.

That build also has the `cuda` feature, which lets `SP1_PROVER=cuda` prove on an NVIDIA GPU: the
SDK starts Succinct's prebuilt `sp1-gpu-server` (`~/.sp1/bin`, version 6.10.0) and talks to it over
a Unix socket. The feature builds without CUDA; the server needs the CUDA 12 runtime and a GPU of at
least 20 GB. `scripts/sp1_runpod_prepare.sh` gathers the tool and the epochs for a GPU machine, and
`scripts/sp1_runpod.sh` sets that machine up and proves there (see the scripts' headers).

### Proving memory

Measured with SP1 6.10.0's CPU prover (details in section 15 of `SP1_PLAN.md`):

- **Base: about 6.5 GiB**, taken while the prover is created (about 25 s). It holds the recursion
  programs and their proving keys, which only compressed, Groth16 and PLONK proofs use.
- **Each shard in flight adds memory in proportion to its trace area**: about 20 to 24 GiB for a
  shard of SP1's default size, 6 to 8 GiB for a quarter of it. Up to 4 shards are proven at once
  (`SP1_WORKER_NUM_CORE_WORKERS`, default 4; SP1's CPU prover also caps proofs in flight at 4). The
  number of CPUs does not change memory, only speed.
- **Proving streams**: memory stays bounded by the shards in flight however long the input is.
- **The guest itself is negligible**: it touches about 1.1 MB of memory in SP1, with either
  allocator.

SP1 cuts a shard when its trace area reaches `ELEMENT_THRESHOLD` or a table's height reaches
`HEIGHT_THRESHOLD`; `SHARD_SIZE` only sizes preallocations. For this guest the area is reached
first. A cycle's area is its instruction's row (about 40 elements) plus 502 elements for every
8-byte memory word the shard touches for the first time, or again after a precompile touched it.
So the area per cycle depends on the transaction: about 48 elements when the guest was first
measured, and 65 to 200 since field multiplication uses `UINT256_MUL`. `sp1.sh prove
--shard-log2 n` (default 21) sets `ELEMENT_THRESHOLD = 48 * 2^n`, `HEIGHT_THRESHOLD = 2^n` and
`SHARD_SIZE = 2^n`, unless they are set in the environment: shards of about 0.5 M to 2.4 M cycles
at the default, depending on the transaction. Smaller shards cost
little proving time on CPU (each shard uses every CPU), but a core proof has one proof per shard.
With these defaults and the full output, barretenberg's `minimal_tx` test input (one app-logic call) proves in 136 s with a peak of 32 GB at 32 CPUs, against 143 s and
49 GB with SP1's own sharding.

### CSV columns of `corpus`

| Column | Meaning |
|---|---|
| `guest_input_bytes` | Size of the encoded input |
| `public_values_bytes` | Size of the committed public values: 88 for the summary, the encoded output's size with `--full-output` |
| `revert_code` | 0 ok, 1 app logic reverted, 2 teardown reverted, 3 both |
| `avm_instructions` | AVM instructions executed (native run of the simulator) |
| `l2_gas_used` | Public L2 gas used: setup, app logic and teardown, as used rather than billed |
| `cycles` | RISC-V instructions executed in SP1 |
| `cycles_per_avm_instruction`, `cycles_per_l2_gas` | `cycles` divided by the two above |
| `cycles_decode`, `cycles_simulate`, `cycles_encode`, `cycles_commit` | Per stage (empty without `profiling`; `cycles_encode` only with `--full-output`) |
| `precompile_calls` | SP1 6.10 counts only syscalls with their own chip, so this is the number of precompile calls (`UINT256_MUL`, one per field multiplication) |
| `sp1_gas` | SP1's gas estimate for proving |
| `execute_ms` | Wall time of the SP1 execution |

SP1 6.10's execution report also has `touched_memory_addresses`, but it is always 0, so the CSV
leaves it out.
