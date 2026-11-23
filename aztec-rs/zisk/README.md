# aztec-rs/zisk

Guest programs for [ZisK](https://github.com/0xPolygonHermez/zisk), input builders that make their
inputs, and a driver that executes them in ZisK, measures their cost and proves them. The first program is the AVM
simulator's generic guest (`avm-guest`). It mirrors the SP1 prototype in `../sp1`, and the two share
everything but the few lines that talk to the zkVM. The proof verifiers and the epoch programs came
after it.

**The AVM guest checks the contracts it runs, not the world state** (see `../sp1/README.md`).

## Layout

| Directory | Contents |
|---|---|
| `program/` | The guests, one binary per program in `src/bin/`, built for `riscv64ima-zisk-zkvm-elf` |
| `script/` | The driver, `aztec-zisk`: executes, proves and profiles a guest ELF on an input file, and derives its keys. It knows no program |
| `../input-builders/` | One input builder per program, `<program>-input-builder`, and the crate they share |

A guest reads its input as a list of byte frames, which an input builder writes as a ZisK input file
from the program's raw inputs: the data (proofs, verification keys, transactions) and the advice the
guest only checks (a pairing witness, an IPA fold proof and slopes, the AVM's DB answers, an epoch's
tree witness). A builder can also write the public output the guest must commit, by running the
program natively on the same input.

| Program (`--program`) | What it does | Input builder options |
|---|---|---|
| `avm` | simulates public transactions (the AVM simulator's guest) | `--avm-inputs`, `--guest-input` |
| `chonk` | verifies Chonk proofs, with SHA-256 transcripts | `--chonk` |
| `honk` | verifies UltraHonk rollup proofs, with Keccak transcripts | `--honk` |
| `honk-epoch` | verifies an epoch's tx base proofs | `--honk-epoch` |
| `chonk-epoch` | verifies an epoch's Chonk proofs itself | `--chonk-epoch` |
| `ipa` | checks IPA claims and proofs, optionally through their fold | `--ipa`, `--ipa-fold`, `--ipa-slopes` |
| `pilfflonk` | verifies ZisK's blake3 pilfflonk SNARK | `--pilfflonk-proof` |
| `zisk-final` | verifies the final STARK (`vadcop_final`) of ZisK's blake3 proof | `--zisk-proof` |
| `zisk-final-compressed` | verifies the compressed final STARK | `--zisk-proof` |

`scripts/input_builder.sh <program> --help` describes a program's input. Nothing between building the
ELF and proving knows a program by name, as in a prover that is given an ELF and an input file: the
driver and `zisk.sh` take `--elf` or `--program` and `--input`, and only `input_builder.sh` maps a
program to its builder, `<program>-input-builder` (`zisk-final-compressed` has a builder of its own
name, which makes the same input as `zisk-final`'s).

The guests are a standalone cargo workspace with its own `Cargo.lock`, built with ZisK's toolchain;
the main workspace excludes it. The driver has no ZisK dependency (it runs ZisK's command-line
tools), and neither have the input builders, so they are members of the main workspace.
`scripts/zisk.sh` builds and runs the guests and the driver.

## Prerequisites

ZisK 1.4.0-alpha, CPU build. Its installer, `ziskup`, puts the tools in `~/.zisk/bin` and links
ZisK's Rust toolchain in rustup as `zisk`:

```bash
curl -sSfL https://raw.githubusercontent.com/0xPolygonHermez/zisk/v1.4.0-alpha/ziskup/ziskup -o ziskup
bash ziskup --version 1.4.0-alpha --cpu --nokey -y
```

`--nokey` skips the proving key, which `prove` needs: a 6.5 GB download that unpacks to 19 GB in
`~/.zisk/provingKey` (`zisk-provingkey-1.4.0-alpha.tar.gz` from `https://storage.googleapis.com/zisk-setup/`,
with its `.md5`). After unpacking it, `cargo-zisk-dev check-setup --proving-key ~/.zisk/provingKey -a`
writes its constant trees once (about a minute and 5 GB on 32 CPUs); the first proof also builds the
aggregation's. Run both under the same CPU and memory limits as proving.

The tools link OpenMPI (`libmpi.so.40`: `apt-get install libopenmpi-dev`). The guest's
dependencies run bindgen, which needs libclang; `zisk.sh` points `LIBCLANG_PATH` at the libclang of
the `clang` on the `PATH`, since without `llvm-config` bindgen can pick one that does not find its
own C headers.

| Toolchain | Version | Used for |
|---|---|---|
| `zisk` (`rustc +zisk --version`) | `rustc 1.99.0-dev`, LLVM 23.1.1 | the guest, target `riscv64ima-zisk-zkvm-elf` |
| the main workspace's | see `../rust-toolchain.toml` | the driver and the input builders |

The guest target is 64-bit RISC-V with atomics and the bit-manipulation extensions (`zba`, `zbb`,
`zbkb`, `zbs`), and ZisK builds it with unaligned scalar memory accesses. SP1's target is plain
`rv64im`, so the same Rust compiles to fewer instructions for ZisK.

## The AVM guest

`program/src/bin/avm.rs` reads its input in frames with `ziskos::io::read_slice`, which returns each
where ZisK maps it, aligned for words, so the words are used without a copy: the number of
transactions, then each transaction's encoded `GuestInput`. It decodes and simulates the
transactions in order, as a batch such as a checkpoint would (`avm_guest::summarize_batch`),
and commits the 88-byte summary of the first one's output
(`avm_guest::summarize_output`) with `ziskos::io::commit_slice`: a batch has one output, so the
others are not summarized.
ZisK's public outputs are 64 words of 32 bits, so the whole encoded `GuestOutput` (about 157 KB)
does not fit, and the program has no `full-output` mode. A guest error panics, so the program exits
with a non-zero code and no valid proof exists.

**Precompiles.** As in SP1, field multiplication is the zkVM's 256-bit modular multiplication:
`avm-guest`'s `zisk` feature makes `Fr` multiply with ZisK's `ARITH256_MOD` precompile
(`a * b + c mod m`), as the `sp1` feature does with SP1's `UINT256_MUL` (`aztec-crypto/build.rs`
picks the one of the target). Poseidon2 also computes its linear layers with the precompile's
addition, so ZisK makes more of these calls than SP1, which adds in software. The SHA-256 of each
class's payload compresses every block with ZisK's `SHA256F` precompile, in one call, as SP1 does with
`SHA_EXTEND` and `SHA_COMPRESS`, in two. All other cryptography, the AVM's SHA-256 compression
opcode included, is plain Rust in both.

**DMA.** ZisK's compiler turns memory copies, fills and comparisons into DMA precompile operations
(its target feature `zisk-dma`, on by default), and ziskos defines `memcpy`, `memmove`, `memset` and
`memcmp` with them. SP1 runs these as instructions. `--no-dma` builds the guest that way too: with
`-C target-feature=-zisk-dma`, and with the program's `no-dma` feature, which points those C
functions at plain loops (`src/mem.rs`, linked in by `build.rs`). The guest then runs about 31% more
steps, within 5% of SP1's cycles over the corpus, and each proof needs four fewer segments (see
Proving).

**Advice.** The simulator obtains field inverses through an `Advisor` and checks each with one
multiplication. SP1 runs the inverse's computation in its unconstrained mode. ZisK runs no code
outside the proof, but its emulator computes some values natively when the guest asks (free calls,
`fcall`); each advised value comes with a `Request` that says what it is, and the program's advisor
answers `Request::InverseMod` with ZisK's `fcall_uint256_inv_mod`. Both get the inverse while the
guest runs, and neither proves its computation.

**DB answers.** As in SP1: the input builder records the DB answers by simulating the transaction natively,
and the guest's DBs replay them from the input.

**Batches.** The transactions of a batch share the bytecodes they retrieve
(`avm_simulator::BatchBytecodes`): a class id identifies its bytecode, so the guest asks the contract
DB for each class, hashes its bytecode and decodes its instructions once per batch. The input builder records
each transaction's DB answers after the earlier ones, with the same bytecodes
(`GuestInput::from_proving_inputs_in_batch`), so a later transaction's input leaves out the classes
already retrieved. The limit on the distinct classes a transaction retrieves still applies to each
transaction, and every transaction gives the result it gives alone. Only the first transaction,
whose output the summary covers, builds its public inputs: a batch's public inputs are still to be
designed, and building one transaction's takes about 100 k steps, most of them to zero its
4,096-field public log array.

**Allocator.** By default the program uses ZisK's dlmalloc heap, which frees, as SP1's default heap
does. `--bump` builds it with ziskos's bump allocator, which never frees, as SP1's `--bump` does.
ZisK gives the guest 512 MB of memory.

## Running

```bash
scripts/input_builder.sh avm --avm-inputs testdata/epoch/txs/1/avm_inputs.bin -o /tmp/avm.bin --expected-output /tmp/avm.out
scripts/zisk.sh execute --program avm --input /tmp/avm.bin --expected-output /tmp/avm.out
scripts/input_builder.sh avm --avm-inputs corpus/avm/avm_msm_scalar_modulus.002.bin -o /tmp/msm.bin
scripts/zisk.sh prove --program avm --input /tmp/msm.bin --cpus 32 --max-memory-gb 50
scripts/input_builder.sh avm --avm-inputs corpus/avm -o /tmp/batch.bin
scripts/zisk.sh prove --program avm --input /tmp/batch.bin --cpu-quota 32
scripts/zisk.sh profile --program avm --no-dma --input /tmp/avm.bin
scripts/input_builder.sh honk-epoch --honk-epoch testdata/epoch -o /tmp/epoch.bin
scripts/zisk.sh vkey --program honk-epoch --input /tmp/epoch.bin -o /tmp/keys.json
scripts/input_builder.sh chonk-epoch --chonk-epoch corpus/epoch-32-sha256 -o /tmp/chonk.bin --expected-output /tmp/chonk.out
scripts/zisk.sh execute --steps-only --thin-lto --program chonk-epoch --input /tmp/chonk.bin --expected-output /tmp/chonk.out
```

The steps of every input of a directory, such as the AVM corpus, come from one `execute` each:

```bash
for input in corpus/avm/*.bin; do
  [[ $input == *.cpp_result.bin ]] && continue
  scripts/input_builder.sh avm --avm-inputs "$input" -o /tmp/avm.bin
  echo "$input $(scripts/zisk.sh execute --program avm --input /tmp/avm.bin --steps-only | grep '^steps:')"
done
```

There are two epoch programs: `honk-epoch` verifies the transactions' tx base proofs
(`--honk-epoch`, a fixture of `gen_epoch_fixture.sh`), whose tx hashes are Poseidon2, and
`chonk-epoch` their Chonk proofs, itself, with SHA-256 transcripts, computing the tx hashes as the
node does, with SHA-256 (`--chonk-epoch`, a fixture of `gen_epoch_fixture.sh -c` proven with
`BB_CHONK_TRANSCRIPT=sha256`). Both check the proofs' IPA openings (the tx bases' IPA claims, the
Chonk proofs' TripleIPA openings) through one fold: the input builder proves the folded claim and
records the slopes of its SRS MSM when it loads the fixture, and the input carries both. For
`chonk-epoch` the builder also gives each TripleIPA claim's commitments, which the fold checks
against the ECCVM's terms, so the program doesn't compute them.

The AVM input builder takes several `--avm-inputs`, and a directory stands for its `*.bin` files
(except the `*.cpp_result.bin`), sorted by name: the guest simulates all their transactions in one
run, in order, as one batch such as a checkpoint, and the steps and costs are those of the whole
batch. Its public outputs are the summary of the first transaction.

`execute` runs the guest in ZisK's emulator twice: once with its statistics (`-X`), for the step
count, the precompile calls and ZisK's cost estimate, and once without, for the time
(`--steps-only` skips the first). `steps` is ZisK's count of executed instructions, the counterpart
of SP1's cycles; `emulation` is the emulator's own time, and the time of the whole process also
converts the ELF to ZisK's ROM (about 0.25 s). With `--expected-output`, the file an input
builder's `--expected-output` writes (the public output of a native run of the program), it fails
if the guest commits another.

`profile` shows where the steps go. It builds a copy of the guest with line tables (an ELF ending in
`-lines.elf`; line tables do not change the code, so it runs the same steps), executes it in the
emulator with the count of every instruction, and maps each instruction to its function, its line
and the calls inlined there with LLVM's `llvm-symbolizer`. It prints the steps by function, by part
of `Machine::step` (fetching and decoding the instruction, and the arm of each opcode), by source
line and by innermost inlined function. Each step counts once, in the function its instruction ends
up in after inlining. ziskemu's own report, which also counts each function's callees, is kept in
the work directory.

`vkey` prints what ZisK's Solidity verifier takes to identify a proof, without proving: the
program key, the Merkle root of the ELF's ROM, which ZisK's ROM setup (`cargo-zisk-dev
program-setup`, the setup `prove` runs first) computes; and the key of the release's final
aggregation circuit, from the proving key. With an input (`--input`) it also executes the program
and prints its 512 bytes of public values: the 64 public outputs, each as 8 little-endian bytes.
`scripts/gen_epoch_program_keys.sh` writes these, and SP1's, to
`l1-contracts/test/fixtures/epoch_program_keys.json`.

`prove` proves every segment of the execution with ZisK's CPU prover and verifies the proofs
(`cargo-zisk-dev prove --no-aggregation -y`), the counterpart of SP1's core mode. `--aggregate`
also aggregates them into one final proof (`cargo-zisk prove -y`), closer to SP1's compressed mode,
at about three times the cost. See `scripts/zisk.sh` for the CPU and memory limits: the prover is
pinned to a CPU list by default, and `--cpu-quota n` instead lets it run on any CPU with at most n
CPUs' worth of time.

`prove --aggregate --minimal` then proves the final proof once more in a smaller STARK, ZisK's
`vadcop_final_compressed` stage (`cargo-zisk prove --minimal -y`), at the cost of more proving
time: with the blake3 proving key, at most 299,160 bytes of STARK proof instead of 412,152
(`zisk_verifier::proof_size`). The pilfflonk wrap takes only the uncompressed final proof, so
`--minimal` does not go with `--pilfflonk`.

`prove --pilfflonk` aggregates the proofs and wraps the final one in ZisK's pilfflonk SNARK, the
proof its Solidity verifier takes (`cargo-zisk-dev prove --pilfflonk -y`). It needs the SNARK proving
key, which `ziskup setup_snark` installs in `~/.zisk/provingKeySnark` (a 4.7 GB download that
unpacks to 6.8 GB), and the aggregation's const trees, which `cargo-zisk-dev check-setup` without
`-a` writes (55 GB) and the first aggregated proof writes otherwise.

`prove --prepared-input <file>` (instead of an input option) proves a ZisK input file as it is,
`<work dir>/input.bin` as an earlier `execute` or `prove` wrote it. Nothing is loaded, run natively
or executed in `ziskemu` first, and the public values are not checked. The file depends on the
input alone, not on the guest, so it can be written and checked on one machine and proven on
another.

`prove` also passes three of ZisK's options through: `--gpu` proves on the GPU, which only ZisK's
GPU build has (`ziskup --gpu`); `--asm` executes with the assembly emulator instead of the Rust
one; and `--unlock-mapped-memory`, with `--asm` only, unlocks the memory map of the ROM file.
`prove --mpi <n>` runs the prover as n processes under OpenMPI's `mpirun`, which is how a machine
with several GPUs proves: ZisK gives each process a GPU of its own, while one process with several
GPUs fails in the final aggregation at this version. Each process runs the whole emulation, so it
takes about n times the host memory of one. `scripts/zisk_runpod.sh` runs the tool with `--gpu` on a GPU machine, and
`scripts/zisk_runpod_prepare.sh` gathers what it needs there (see the scripts' headers).

## Proving

ZisK proves segments of fixed sizes, compiled into its binaries and its proving key (`pil/zisk.pil`
in ZisK): a main segment holds 16.8 M steps, and every other kind has 1 to 8 M rows. A proof needs
one segment of each kind the program uses, padded to its full size. So for every transaction that
fits one set of segments (the whole corpus but `avm_bulk.001`), a ZisK proof costs about the same:

- about 20 s of start-up (proving key, 29 GB of buffers, the ROM's Merkle root);
- about 120 s (`--no-dma`, below) to 155 s (default) of proving with 32 CPUs, almost all of it
  committing and proving rows the program does not use: MSM fills 9% of its main segment;
- 39 GB of memory, almost all buffers sized for the largest segment.

The options that lower it, measured on MSM in interleaved runs:

```bash
scripts/zisk.sh prove --program avm --no-dma --number-threads-witness 32 --minimal-memory --input <file>
```

- `--no-dma` removes the four DMA segments.
- `--number-threads-witness 32` gives each witness computation all the CPUs (ZisK's default is 8).
- `--minimal-memory` makes no difference on a CPU: in this version of ZisK's prover what it
  changes applies only on a GPU, and the runs with and without it took the same time and memory.

Together they took 22% off MSM's proving time (155 → 120 s). `-v` makes ZisK log the time of every
step and segment.

The fixed cost is paid once per proof, so a batch proven in one run spreads it over its
transactions. With these options, the whole corpus, 64 transactions, is 109 M steps in 32 segments,
seven of them main segments, and proves in 546 s, 8.5 s per transaction, with the same 40 GB of
memory. Times vary with the host's load: the same 32 segments once took 640 s. Before the
transactions shared bytecodes, the corpus was 134 M steps in 40 segments and proved in 571 s.

72 copies of `avm_check_circuit_token.003` (the same input given 72 times; a `transfer_in_public`
of 0.63 M steps alone) are 22.5 M steps, 0.31 M per transaction: the batch retrieves, hashes and decodes the Token
bytecode (15 KB) once, and only the first transaction builds its public inputs. Before both, they
were 45.5 M steps in 21 segments, three of them main segments, and proved in 286 s, 4.0 s per
transaction; hashing the bytecode with SHA-256 took about 5 k steps and 236 precompile calls per
transaction, and its three `Sha256f` segments 13 s of the proof. A Poseidon2 commitment of the
bytecode would take 1.77 M steps and 86 k multiplications per retrieval: 36 transfers that each
retrieve and commit to it prove in 651 s, 18.1 s per transaction.

Aggregation is what made the first proofs slow: with it, the minimal fixture took 700 s, 415 s of it
recursion, and 54 s of one-time setup that is cached afterwards. The 72 transfers, in 18 segments,
prove with `--aggregate` in 756 s, 10.5 s per transaction, with 47 GB of memory, on a busy host.
The recursion proves each segment's proof again and then merges the proofs in pairs, one proof at a
time at about 14 s each (18 and 17 of them), so it grows with the segments, not the transactions.
ZisK's CPU prover has one proving stream, so its proofs run one after another, and its CPUs were
busy (27 of 32 on average). Giving the witnesses 32 threads, through `cargo-zisk-dev prove`
without `--no-aggregation`, which takes `--number-threads-witness`, sped up the segments only as
much as the recursion, which does not depend on it: no gain beyond the host's load. A prover
process that stays alive would save the start-up, but ZisK's worker always aggregates, and its
in-process SDK means compiling ZisK's prover.
