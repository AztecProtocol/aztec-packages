# epoch-72: a recorded epoch for the chonk-epoch program

One complete epoch, recorded on 24 November 2026 from an end-to-end run of the node:
- 32 checkpoints of one block each;
- 79 transactions, 39 of them with public calls, with their real client (Chonk) proofs, made with
  SHA-256 transcripts (`BB_CHONK_TRANSCRIPT=sha256`);
- every checkpoint header the node published on L1 (32 of 32) matched.

The `chonk-epoch` program (`zisk/program/src/bin/chonk-epoch.rs`) checks such an epoch in one zkVM run:
- the transactions' proofs;
- their public execution;
- the state trees, block and checkpoint headers;
- the blobs and the messages between L1 and L2.

It commits a 32-byte digest, which L1 checks. What it checks and assumes is in
`crates/aztec-epoch/src/lib.rs`.

| File | Contents |
|---|---|
| `run.bin` | The epoch's requests as the node had them: its start, then each block (with its transactions and their proofs) and each checkpoint end |
| `seed.bin` | The answers to the builder's queries about the state before the epoch (world state and contracts) |
| `input.out` | The 32-byte digest a correct run commits: `ee5ad00bac1e647e9420d151a7e05f8c582442c5803c6e342a689df33033d7ab` |
| `manifest.json` | The schedule (transactions per checkpoint), counts, and the program input's size and sha256 |
| `vks/` | The two hiding-kernel verification keys the transactions' proofs verify against; the program compiles in the same ones |

**Gas schedule.** The node recorded this epoch under the AVM gas schedule before the ZisK-derived
one (`constants.nr`, `AVM_*_L2_GAS`). Public gas sets each transaction's fee, so the fees, mana
used and public data root of its 32 headers follow the old schedule. Under the current schedule
the builder rejects the epoch at block 32's header, until the epoch is recorded again by a node on
the same schedule.

The program's input itself (27 MB) is not committed. Most of it is the precomputed slopes of the IPA
check, which do not compress. Step 1 rebuilds it in seconds.

Commands below run from `aztec-rs/`.

## 1. Build the program's input

Needs:
- the workspace's Rust toolchain (`rust-toolchain.toml`);
- the IPA check's reference-string data, which is not committed: `scripts/gen_ipa_srs.sh` writes it
  from bb's `~/.bb-crs/grumpkin_g1_v2.flat.dat`, which `barretenberg/crs/bootstrap.sh` downloads.

```bash
scripts/input_builder.sh chonk-epoch --run testdata/epoch-72/run.bin --seed testdata/epoch-72/seed.bin \
  -o /tmp/epoch-72.input.bin --expected-output /tmp/epoch-72.out
cmp /tmp/epoch-72.out testdata/epoch-72/input.out
```

The builder:
- checks every transaction's proof;
- replays the epoch through the program's own state transition;
- proves the fold of the proofs' IPA openings and records the slopes the program checks;
- with `--expected-output`, also runs the program natively on the result and writes its digest.

On the dev host it took 15 s and 233 MB. The input is 27,234,680 bytes, sha256
`48712eede10e0edd03e3bf9d635cc20c3b49de021aa41c8a69993eaf10b8060d`. A later change to the input's
layout changes those bytes; `input.out` changes only if the program's output does.

## 2. Run it in ZisK's emulator (no GPU)

Needs the ZisK zkVM 1.4.0-alpha (the CPU build) and its toolchain: see `zisk/README.md`, "Prerequisites".

```bash
scripts/zisk.sh execute --steps-only --thin-lto --program chonk-epoch \
  --input /tmp/epoch-72.input.bin --expected-output /tmp/epoch-72.out
```

On the dev host (3 December 2026): 268,511,859 steps, 30.6 s of emulation, and "public output: equal
to the expected output".

- The first run builds the guest: a few minutes.
- Without `--thin-lto`, it builds the default (fat LTO) ELF: about 4 minutes and about 3% fewer steps.
  That is the build proofs use.

## 3. Prove it on a GPU

**The machine** (`plans-and-reports/RUNPOD_DEPLOY.md`, section 1.1):
- an NVIDIA GPU (Ampere, Ada or Blackwell) with at least 21 GB free, so a 24 GB card or larger;
- 64 GB of RAM or more (this epoch peaks at 43-49 GB on one GPU, and about 8 GB more per extra GPU);
- Ubuntu 24.04 and a driver for CUDA 12.8 or newer;
- 100 GB of disk.

RunPod (Secure Cloud, public IP, port 22) and vast.ai both work.

**On the dev machine**, make the bundle the GPU machine runs: the program, its key, this epoch's input,
the host tool and the scripts. It builds the default ELF if needed (about 4 minutes) and checks the
input on it in the emulator before packing.

```bash
scripts/zisk_runpod_prepare.sh \
  --job epoch-72 --program chonk-epoch --run testdata/epoch-72/run.bin --seed testdata/epoch-72/seed.bin
```

It writes `target/zisk-runpod.tar.gz` (about 180 MB). Copy it to the GPU machine.

**On the GPU machine:**

```bash
tar xzf zisk-runpod.tar.gz && cd zisk-runpod
./zisk_runpod.sh info     # the bundle, the machine's real CPU and memory limits, the GPU
./zisk_runpod.sh setup    # ZisK's GPU build and keys: 3-4 minutes, an 11.2 GB download, 36 GB of disk
```

Then either:

- **Prove as the network's prover does.** This keeps a ZisK prover running, proves on it, and verifies
  the proof in the form L1's verifier takes:

  ```bash
  ./zisk_runpod.sh serve -v                         # ready in 30-100 s; keeps running
  ./epoch_prove.sh check
  ./epoch_prove.sh prove inputs/epoch-72.input.bin ~/work/epoch-72-out
  xxd -p -c 32 ~/work/epoch-72-out/digest           # must print input.out's digest, ee5ad00b...d7ab
  ./zisk_runpod.sh stop
  ```

  `~/work/epoch-72-out/proof` is the 6,752-byte proof L1's `ZiskEpochVerifier` takes.

- **Or prove once, with a record of every stage.** This starts and stops its own prover process:

  ```bash
  ./zisk_runpod.sh prove --job epoch-72 --pilfflonk --asm --unlock-mapped-memory -v
  ```

  The run's directory, `~/work/runs/zisk-epoch-72-<time>/`, holds:
  - the proof;
  - the log, which ends with a summary: proof time, peak memory and GPU memory, and the steps against
    the bundle's;
  - GPU, memory and CPU samples.

  `runpod_stages.sh` breaks the log down by stage (`RUNPOD_DEPLOY.md`, section 1.4).

**What to expect:**
- These times were measured on an earlier recording with the same schedule (259.8 M steps). This one
  should be close.
- Proof time:
  - 52-54 s on one RTX 5090 with `serve`;
  - 33 s on two RTX 5090s;
  - 57 s on three RTX PRO 4000s;
  - 106 s on two A40s, 192 s on one.
- A first proof on a new machine adds 14-25 s, writing ZisK's GPU files once.

**If something goes wrong** (`RUNPOD_DEPLOY.md`, section 1.2, has the details):
- **Several GPUs:** `prove` and `serve` use them all and hide direct GPU-to-GPU access, which some hosts
  corrupt. `python3 cuda_peer_check.py` tests a host.
- **A long pause before `INITIALIZING_PROOFMAN`** (vast.ai): Open MPI probing for an X11 display. The
  scripts set `HWLOC_COMPONENTS=-gl`.
- **After a killed run,** free the memory it held: `rm -f /dev/shm/ZISK_* /dev/shm/sem.ZISK_*`.
- **A memory kill:** use a machine with more RAM; `--minimal-memory` does not lower the peak of an
  `--asm` run.
