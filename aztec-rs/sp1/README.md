# aztec-rs/sp1

Guest programs for [SP1](https://github.com/succinctlabs/sp1), and a driver that executes them in
SP1, measures their cost and proves them. The programs' inputs come from the input builders
(`../input-builders/`), which also make ZisK's. The programs are the proof verifiers and the IPA
check.

| Program (`--program`) | What it does | Input builder options |
|---|---|---|
| `chonk` | verifies Chonk proofs, with SHA-256 transcripts | `--chonk` |
| `honk` | verifies UltraHonk rollup proofs, with Keccak transcripts | `--honk` |
| `ipa` | checks IPA claims and proofs, optionally through their fold | `--ipa`, `--ipa-fold`, `--ipa-slopes` |

A guest reads its input as a list of byte frames, the same ones as ZisK's guest of the same name:
`scripts/input_builder.sh <program> --help` describes a program's input, and the file it writes
(`-o`) is the driver's `--input`. The driver passes each frame to the guest as one
`SP1Stdin::write_vec`. Nothing between building the ELF and proving knows a program by name.

The epoch programs are ZisK's only: the chonk-epoch program does the checks of the world state and the
contracts that an epoch needs.

## Layout

| Directory | Contents |
|---|---|
| `program/` | The guests, built for `riscv64im-succinct-zkvm-elf`, one binary per program in `src/bin/` (package `aztec-sp1-program`) |
| `script/` | The driver, `aztec-sp1`: executes, proves and derives the key of a guest ELF on an input file. Its build script builds the guests |

Each is a standalone cargo workspace with its own `Cargo.lock`. The main workspace excludes `sp1/`:
the SP1 SDK needs a newer Rust than the main workspace is pinned to, and its dependencies would
otherwise enter the main build graph. The
crates the guests use are path dependencies and need no change for SP1.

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
| `1.91.1` (`rust-toolchain.toml`) | `rustc 1.91.1 (ed61e7d7e 2025-11-07)` | the driver |

The guest target is 64-bit RISC-V with no compressed instructions and no atomics (`rv64im`). The
guest crate is a `std` crate (SP1's `std` for that target); the crates it depends on stay `no_std`. The `succinct` toolchain has `rustc` only; cargo comes
from the host toolchain.

## Precompiles and advice

The programs enable the crates' `sp1` feature, under which field multiplication uses SP1's
`UINT256_MUL` precompile (`x * y mod p` in one call, about 38 cycles with the copies of its operands,
against about 270 for a software multiplication). `Fr` holds its canonical integer, which the
precompile multiplies directly. SHA-256 compresses every block with the `SHA_EXTEND` and
`SHA_COMPRESS` precompiles.

Field inverses are cheaper to check than to compute: one multiplication against tens of thousands
of cycles. The crates obtain them through an `Advisor` (`aztec_crypto::advice`) and check each one.
The programs' advisor computes them in SP1's unconstrained mode, which SP1 executes without
proving, and reads them back from the hint stream; a value that fails its check stops the program.
Natively, and in the tests, the inverses are computed in place.

## The driver

```bash
../scripts/input_builder.sh honk --honk ../testdata/honk/public -o /tmp/honk.bin --expected-output /tmp/honk.out
../scripts/sp1.sh build [--bump] [--cuda]
../scripts/sp1.sh execute --program honk --input /tmp/honk.bin --expected-output /tmp/honk.out [--bump]
../scripts/sp1.sh prove --program honk --input /tmp/honk.bin [--expected-output <file>] [--mode core|compressed|plonk|groth16] [-o proof.bin] [--shard-log2 <n>] [--cpus 32|64] [--max-memory-gb <n>]
../scripts/sp1.sh vkey --program honk [--input <file> [--expected-output <file>] -o keys.json]
```

- `execute` runs the guest in SP1's executor without proving and prints the cycle count, the
  precompile calls and SP1's gas estimate. With `--expected-output`, the file an input builder's
  `--expected-output` writes (the public values of a native run of the program), it compares the
  committed public values byte for byte and fails on a difference. A non-zero exit code of the
  guest is an error. `--public-values <file>` writes the committed public values (`prove` too). 
- `prove` sets up the keys, proves (`core`: one proof per shard; `compressed`: one recursive proof;
  `plonk`: the compressed proof wrapped in PLONK over BN254, which SP1's verifier contract takes;
  `groth16`: the same wrapped in Groth16 over BN254, a smaller proof that is cheaper to verify),
  verifies, and with `--expected-output` compares the proof's public values with it. `sp1.sh` runs it under
  `taskset`, on 32 CPUs by default (0-15,96-111: 16 cores with both threads, one NUMA node;
  `--cpus 64` is 0-31,96-127), with shards of at most 48 × 2^21 trace elements (`--shard-log2`, see below), and
  kills the prover once its resident memory exceeds `--max-memory-gb` (default 50). It prints the
  sharding settings, the load average before the run, the time of each step (creating SP1's prover,
  key setup, proving, verification) and the wall time and peak memory after it. Creating the CPU
  prover takes about 20 s, paid by every run.
  `SP1_PROVER=mock` checks the plumbing without proving. `plonk` needs SP1's PLONK circuit
  artifacts, which the prover downloads to `~/.sp1/circuits/plonk` on first use (2.3 GB), and
  gnark: `sp1-gpu-server` links it, while SP1's CPU prover runs it in Docker. `groth16` is the same
  with SP1's Groth16 artifacts (`~/.sp1/circuits/groth16`, 6.2 GB).
- `vkey` prints the verification key hash of the guest, the program key SP1's verifier
  contract takes, computed by the light node and by the CPU prover, which must agree. With
  `--input` it also executes the guest and prints the public values it commits.

`--bump` builds the guests with SP1's bump allocator (never frees) instead of their default TLSF
heap. The driver's `build.rs` builds every guest and copies each ELF to
`program/target/<program>-<variant>.elf` (`default` or `bump`; `sp1.sh elf` prints the path), since
the guests' own target directory holds one ELF per program for all variants.

**The default heap is the chosen variant.** On the AVM simulator's guest (since removed), over 64
corpus inputs, the bump allocator saved 0.5% of the cycles while SP1's gas estimate was 0.2% higher,
and a heap that never frees grows without bound on long inputs.

`execute` uses SP1's `LightProver`, which executes without the proving machinery; the CPU prover
takes about 30 s to start. The `portable` feature, on by default, makes SP1's executor use its
portable backend instead of the native x86_64 one, about 25% slower; the native one maps the
guest's memory in `/dev/shm`, which the larger programs need several GB of. `--cuda` builds the
driver without it.

The `cuda` feature (`sp1.sh build --cuda`, in `script/target/cuda` and without `portable`, which `prove` always uses) lets
`SP1_PROVER=cuda` prove on an NVIDIA GPU: the
SDK starts Succinct's prebuilt `sp1-gpu-server` (`~/.sp1/bin`, version 6.10.0) and talks to it over
a Unix socket. The feature builds without CUDA; the server needs the CUDA 12 runtime and a GPU of at
least 20 GB. `scripts/sp1_runpod_prepare.sh` gathers the driver and jobs (a program's ELF and its input file,
like `zisk_runpod_prepare.sh`'s) for a GPU machine, and `scripts/sp1_runpod.sh` sets that machine up
and proves there (see the scripts' headers).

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
With these defaults, and a guest that committed the whole output (a variant since removed), barretenberg's `minimal_tx` test input (one app-logic call) proves in 136 s with a peak of 32 GB at 32 CPUs, against 143 s and
49 GB with SP1's own sharding.
