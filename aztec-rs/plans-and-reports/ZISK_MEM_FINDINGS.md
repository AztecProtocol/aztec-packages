# ZisK's memory use on GPU pods: findings

Dates: 2026-11-21; section 13, 2026-11-22. Code: ZisK `64a1f16` (1.4.0-alpha, the commit the
pods' binaries were built from) and pil2-proofman `v1.4.0-alpha` (`27b2fc20`); file references
below are paths in those two repositories at those commits. Runs: the RunPod runs of 2026-11-21
and 2026-11-22 in `RUNPOD_DEPLOY.md`, section 3 (logs in `aztec-rs/runpod-logs/`).

"Host memory" is the container's anonymous plus shared memory, without the page cache, as
`runpod_lib.sh` samples it every 500 ms. Numbers marked "estimated" come from the stream formats
and the access counts in the logs, not from a measurement of the thing itself.

## 1. Summary

- **VRAM is planned; host memory is not.** At startup proofman sizes one buffer per GPU to the
  card (21.8 GB on a 3090, 40.1 GB on an A40), whatever the program or the epoch, and stops at once
  if the card is below the largest proof's 20.08 GB. When the memory witness outgrows its share, it
  moves to the CPU and the run goes on. Nothing sizes host memory: it is about 23 GB before the
  first step plus about 45 B per step on one GPU (chonk-epoch at 139 M and 260 M steps, section 13),
  and an excess ends in an out-of-memory kill.
- **With `--asm`, the emulator's output lives in `/dev/shm`, which is RAM.** Three emulator
  processes write the minimal trace (MT, about 10 B per step), the memory-operations stream (MO,
  about 10 B per memory access) and a small ROM histogram. The prover maps them, and MT and MO stay
  until the proof ends. For the chonk epoch (1.78 G steps) that is about 18 + 30 GB (estimated).
- **A GPU `--asm` run also collects the inputs of every non-memory secondary instance at once,
  inside `EXECUTE`.** `--minimal-memory` does not reach that step. This, on top of the streams, is
  why both `--asm` runs of the chonk epoch were killed on the 92 GB pod.
- **`--minimal-memory` only changes how proofman schedules witnesses in the contributions phase**:
  one instance at a time, each replaying its own chunks, instead of one replay that feeds every
  instance at once. It changes nothing in VRAM. On the chonk epoch it took the Rust-emulator run
  from over 92 GB to 40.5 GB, at a cost of roughly 5× in contributions time (326.5 s, against an
  estimated 60 s for the normal mode).
- **`--asm` allocates no extra VRAM.** It borrows a window of proofman's GPU buffer (15.2 GB on a
  4090, 18.6 GB on the 5090) for the memory planner, which also keeps every memory access (20 B
  each) so the GPU can build the memory witness. The chonk epoch overflowed it after about 360 M
  steps, so its memory witness fell back to the CPU, whose replays are the expensive part: 516 of
  the 594 s of collect time in the successful run.
- **Untested options, best first:** `ZISK_MEM_GPU_FILL=0 --asm --minimal-memory` (about 66 GB
  for the chonk epoch, estimated); freeing the MO stream chunk by chunk once the GPU has copied it
  (a ZisK change; about 45 GB); splitting the epoch into proofs of at most about 300 M steps, which
  keeps the GPU memory witness (a change to the epoch program).
- **At full-epoch scale (about 4.7 G steps), `--asm` cannot run the epoch as one execution at this
  commit:** MT and MO would be about 46 and 81 GB (estimated), and the C emulator stops any stream
  at 32 GB.

## 2. Terms

- **Main and secondaries.** The Main AIR proves the CPU steps. Each step hands operations over a
  bus to secondary state machines: Binary and Arith, the precompiles and DMA, and the **memory
  family**: Mem (RAM accesses), RomData (reads of the ELF's read-only data), InputData (reads of
  the input) and the MemAlign AIRs (unaligned or byte-wide accesses).
- **Instance.** Each AIR is split into instances with a fixed number of rows. The chonk epoch has
  107 Main instances and 997 instances in all; `epoch-72` has 13 and 149.
- **Inputs, collect, replay.** An instance's inputs are the exact operations its rows hold (for a
  Binary instance, the opcode and operands of each binary operation in its slice). During execution
  ZisK only counts operations. It gets the inputs later by re-emulating ("replaying") the chunks of
  the minimal trace that the instance covers and catching the bus messages: the **collect**.
- **Chunk.** 262,144 steps. The chonk epoch has about 6,805.
- **Stages** in the logs: `EXECUTE` (emulation, counting, planning), `CALCULATING_CONTRIBUTIONS`
  (collect, witnesses, commitments), `GENERATING_INNER_PROOFS`.

## 3. What the runs measured

| run | host memory over time | outcome |
| --- | --- | --- |
| `epoch-72`, Rust emulator, 3090 | 23 GB through `EXECUTE` (35 s), 37.2 GB as contributions start, 29–31 GB during the inner proofs | proof in 148.5 s; contributions 6.5 s |
| `epoch-72`, `--asm`, 4090 | 22 GB at `EXECUTE`, 33.8 GB by its end (6 s), held until the proof ends | proof in 73.8 s; contributions 4.8 s |
| chonk, `--asm`, 4090, 31 GB limit | over the limit during the emulation | killed after 40 s, with or without `--minimal-memory` |
| chonk, `--asm`, 5090, 92 GB limit | 23 GB at `EXECUTE`, 62 GB when the emulation ends (14.3 s), 84 GB 6 s later | killed after 40 s |
| chonk, `--asm --minimal-memory`, 5090 | 23 GB at `EXECUTE`, 69 GB when the emulation ends (11 s), 92 GB 3 s later | killed after 26 s |
| chonk, Rust emulator, 5090 | 20 GB at `EXECUTE`, 38 GB when the emulation ends (132 s), then 61 and 87 GB within 20 s of contributions | killed after 165 s |
| chonk, Rust `--minimal-memory`, 5090 | 20 GB at `EXECUTE`, 38 GB when the emulation ends, flat at 39–40 GB to the end | **proof in 889.2 s**, peak 40.5 GB |

About 20–23 GB is in use before `EXECUTE` on every pod and with both emulators: proofman's own
allocations (setup, fixed polynomials, trace buffer pools), not broken down here.

## 4. `--asm`: host memory

### 4.1 Processes and shared memory

The asm emulator is a native binary generated per program (`<hash>-mt.bin`, `-moh.bin`, `-mol.bin`,
`-rh.bin`). It maps the guest's ROM, RAM, input and trace at fixed addresses (0x90000000,
0xA0000000, 0x10000000, 0xd0000000), so it runs as separate processes, not inside the prover. Three
services start once per prover (`STARTING_ASM_MICROSERVICES`) and are reused: MT, MO and RH. The
prover sends them requests over TCP (`emulator-asm/src/main.c:311`); all data goes through POSIX
shared memory: `shm_open` (a file in `/dev/shm`, a RAM-backed tmpfs), `ftruncate`, `mmap`.

| shared memory | size | lifetime |
| --- | --- | --- |
| MT output (minimal trace) | files of 6 GB, then 2 GB each, up to the cap; only written pages use RAM | read until the proof ends |
| MO output (memory operations) | same scheme | read only while the memory plan is built, but kept until the proof ends |
| RH output (ROM histogram) | at most 512 MB | small |
| guest ROM, RAM, input, precompile results, control | 128 MB, 512 MB, 2 GB (sparse), 128 MB, 4 KB each | per service |

- **MT** is read in place, without a copy (`emulator-asm/asm-runner/src/asm_mt.rs:57`): the
  counting during execution, every Main witness and every collect replay read it. Its content is
  the same as the Rust emulator's minimal trace, which lives in the prover's heap instead.
- **MO** has two forms (`emulator-asm/asm-runner/src/asm_services/services.rs:59`,
  `state-machines/mem-cpp/cpp/mops_format.hpp`). The heavy form (`-moh`) carries the step of each
  access and the value of each write, which the GPU memory witness needs; it is the default on a
  GPU run. The light form (`-mol`) is one 8-byte word per record. The choice is made before the
  emulator starts (`prover-backend/src/prover/asm.rs:241`).
- **Per-stream cap.** The C emulator stops a stream at 32 GB: 6 GB plus 13 files of 2 GB
  (`emulator-asm/src/constants.hpp:51`, checked in `trace.c:214`). The Rust reader allows 64 GB
  (`emulator-asm/asm-runner/src/lib.rs:101`); the C limit is the one that applies.

### 4.2 How big the streams are

| | chonk epoch | `epoch-72` | basis |
| --- | --- | --- | --- |
| MT | ≈ 18 GB | ≈ 2 GB | the Rust run's heap grew by 18 GB during the chonk emulation (an upper bound: it includes the counters) |
| MO, heavy form | ≈ 30 GB | ≈ 4 GB | 8 B per read, 16 B per write; about 10 B per access if a quarter are writes |
| MO, light form | ≈ 25 GB | ≈ 3 GB | 8 B per record |
| full epoch, 4.7 G steps | MT ≈ 46 GB, MO heavy ≈ 81 GB | | same rates |

- **Measured since (section 13.2):** MT 11 to 12 B per step and MO 13 to 15 B per step, on
  chonk-epoch at 139 M and 260 M steps.
- **Accesses per step:** `epoch-72` kept 283.6 M RAM and 102.4 M ROM and input accesses for
  202.6 M steps (1.91 per step). The chonk epoch had 617 M by chunk 1371 (1.72 per step), about
  3.1 G over the whole run.
- **Check against the samples:** when the chonk emulation ended, host memory had grown by 39 GB
  (first run) and 46 GB (second): 18 GB of MT and counters plus an MO stream not yet finished.
- **The light form is only about 20% smaller,** because most records are single accesses.
- **The chonk MO stream is close to the 32 GB cap.** A somewhat bigger execution hits the cap on MO
  before MT; a full epoch is over it on both.

### 4.3 The up-front collect ("two rounds")

When the GPU builds the memory witness, ZisK registers the secondaries in two rounds
(`executor/src/executor.rs:524`). Right after the minimal-trace plan, still inside `EXECUTE`, it
collects the inputs of every non-memory secondary instance in one replay, in parallel with waiting
for the memory plan. The memory family is the second round.

- **All those inputs are in memory at once,** whatever the proofman options say:
  `--minimal-memory` acts later, in proofman's witness scheduling (section 6).
- **The decision is made before the emulation**, from `ZISK_MEM_GPU_FILL` and whether proofman's
  layout has streaming-commit slots. When the GPU memory witness then fails, as on the chonk
  epoch, the run has paid for the up-front collect and still needs a CPU collect of the memory
  family.
- **Together with the end of the MO stream, this is what took both chonk `--asm` runs from 62–69 GB
  at the end of the emulation to the 92 GB limit within 3–10 s.** Its full size is not known,
  since both runs were killed.

### 4.4 Locked mappings and stale files

- **Without `--unlock-mapped-memory` (`-u`),** every mapping is `MAP_LOCKED`, in the services
  (`emulator-asm/src/trace.c:289`, `server.c`) and in the prover
  (`emulator-asm/asm-runner/src/multi_shmem.rs:249`). The first 6 GB of each stream would be
  resident from the start, and the pods' 8 MB `ulimit -l` refuses it. Every pod run passes `-u`.
- **Files outlive a killed run.** The `/dev/shm/ZISK_*` and `sem.ZISK_*` files of a killed run stay
  charged to the container (42.8 GB once) until deleted.

## 5. `--asm`: VRAM

- **No extra allocation.** proofman allocates one buffer per GPU at startup: 21.6–21.8 GB on the
  24 GB cards, 29.25 GB on the 5090. It is the same size with the Rust emulator and with
  `--minimal-memory`. The 5090's layout, as offsets in GB: basic 0, late 1.19, prefetch 1.86,
  aux/slots 4.49, mops 9.43, agg 28.03, end 29.25.
- **The memory planner borrows the "mops" window** (9.43 to 28.03 GB on the 5090: 18.6 GB; 15.2 GB
  on the 4090) for the GPU count-and-plan of the MO stream. The window's layout
  (`state-machines/mem-cpp/cu/count_and_plan.cu:1484`):

| part | 4090 | 5090 |
| --- | --- | --- |
| fixed buffers | 2,369 MB | 2,368 MB |
| MemAlign records (`ZISK_MEM_ALIGN_MB`, default 2560) | 2,560 MB | 2,560 MB |
| shared by the ops pool (growing up) and the kept accesses (growing down, 20 B each) | 10,662 MB | 14,123 MB |

- **The GPU memory witness.** When `ZISK_MEM_GPU_FILL` is unset or 1, the planner keeps every RAM,
  ROM and input access as it arrives (`count_and_plan.cuh:97`) and, after the plan, builds the rows
  of the Mem, RomData, InputData and MemAlign instances on the GPU. The window then stays borrowed
  until the last memory instance is filled; meanwhile the other instances' contributions commit on
  the slots below it.
- **`epoch-72` fit:** 386 M accesses in 7,362 MB, 2.9 M MemAlign records in 109 MB, 1,472 MB of ops
  pool; 3 of its 25 memory instances were staged on the GPU.
- **The chonk epoch did not:** the kept accesses met the ops pool at chunk 1371 of about 6,805, after
  617 M accesses ("no device memory witness for this block"). The memory witness went to the CPU
  and the window went back to proofman right after planning.
- **Budget per proof:** about 360 M steps on the 5090 (measured on the chonk epoch); about 270 M on
  a 24 GB card (scaled from the dynamic region, estimated). The whole chonk epoch would need about
  61 GB for the kept accesses, a full epoch about 160 GB.
- **Peak VRAM** of the successful chonk run (Rust emulator): 30.4 GiB.

**The CPU fallback is not what costs host memory** on the 1.78 G-step epoch; on a 260 M-step one
it makes the peak (section 13.1). The kept accesses are in VRAM; the host memory
goes to the MT and MO streams and to the up-front collect (section 4).

## 6. `--minimal-memory`

**Where it acts.** ZisK only passes it to proofman (`prover-backend/src/prover/backend.rs:435`).
proofman uses it in one place, the witness scheduling of the contributions phase
(`proofman/src/proofman.rs:3421`, `5775`, `6020`). No C++ or CUDA code reads it.

**Normal mode (GPU):**
- proofman asks ZisK to collect the inputs of all instances at once. ZisK replays every chunk once
  and fills every secondary instance's inputs (`executor/src/witness.rs:396`, chunk order in
  `executor/src/witness/collector.rs:152`).
- Witnesses are computed as instances become ready, through an admission thread, and stream to the
  GPU while execution is still finishing.
- The replay runs far ahead of the witnesses, so many instances' inputs are in memory together:
  the chonk epoch went from 38 to 87 GB within 20 s; `epoch-72` from 24 to 37 GB.

**Minimal mode:**
- No streaming. Instances run in schedule order; each collects only its own chunks, then computes
  its witness.
- Each takes at least a quarter of the threads, so about four run at once.
- Host memory on the chonk epoch: flat at 39–40 GB.

**The cost.** A chunk is replayed once for every instance that needs it. For Main, Binary and
Arith, whose instances follow each other in time, that adds little. A Mem or RomData instance
covers an address range over the whole run, so it replays every chunk that touched those
addresses. Per-instance times from the successful chonk run (summed over instances; about four
overlap at any time):

| AIR | instances | collect (replay), s | witness, s |
| --- | --- | --- | --- |
| RomData | 90 | 279.8 | 9.6 |
| Mem | 77 | 236.1 | 28.0 |
| Arith256XLarge | 665 | 28.9 | 54.2 |
| Main | 107 | 0 | 43.9 |
| BinaryHuge | 16 | 8.1 | 3.3 |
| BinaryAddHuge | 20 | 7.6 | 2.6 |
| the other 20 instances | 20 | 33.7 | 2.1 |
| all | 995 | 594.2 | 143.7 |

- Contributions took 326.5 s, with the GPU at 6%. Normal mode would replay all chunks once: the
  counting pass, a comparable replay of all 1.78 G steps, took 7.3 s. Scaling the 3090's 6.5 s for
  `epoch-72` linearly gives about 60 s, so very roughly a 5× slowdown (estimated; the CPUs differ,
  and the normal run died before it could be timed).
- With a working GPU memory witness, the memory family skips the replay, so the flag would cost
  mostly the lost overlap.

**What it doesn't change:** proofman's host trace buffer pools (sized from `--max-witness-stored`,
`proofman/src/proofman.rs:2793`), the minimal trace, the `--asm` streams, the up-front collect of
`--asm` (section 4.3), and anything in VRAM.

## 7. The chonk overflow, and how to avoid it

**Why it is inefficient:**
1. **Work thrown away.** The run wrote the heavy MO stream and kept 617 M accesses in VRAM, then
   discarded them.
2. **Two collects.** The up-front collect of the non-memory instances happens anyway; the memory
   family then needs its own CPU collect.
3. **The CPU memory witness is the expensive part:** 516 of the 594 s of replay in the table above.

**Ways to avoid it:**
- **Split the epoch** into proofs of at most about 300 M steps and aggregate them. Each piece keeps
  the GPU memory witness, which is what made `epoch-72`'s contributions take 4.8 s. The chonk epoch
  would be about 6 pieces, a full 4.7 G-step epoch about 16. This also keeps every stream under
  the 32 GB cap. It is a change to the epoch program's design.
- **Fewer memory accesses per step.** RomData has 90 instances, more than Mem's 77, so something in
  the guest reads `.rodata` very heavily; finding out what is the first thing to look at.
- **A GPU with 80 GB or more.** Whether proofman's layout gives it a window big enough for 61 GB of
  kept accesses is untested.
- **`ZISK_MEM_GPU_FILL=0`** when the epoch is known not to fit: no heavy stream, no up-front
  collect, the window returned right after planning. The CPU memory witness stays as slow.
- **A ZisK change (an idea, not an option today).** The heavy MO stream in `/dev/shm` holds
  everything the GPU memory witness needs. On overflow, ZisK could build the memory instances from
  it in address-range passes instead of falling back to the CPU replay.

## 8. Why `/dev/shm`, and keeping the streams on disk

**Why shared memory.** It is a memory-mapped file on a RAM-backed filesystem. It lets the
generated assembly write trace words straight into the mapping at full speed, the prover read
them with no copy, and the GPU copy the MO stream straight from it, for buffers that must live as
long as the proof.

**Its downsides:**
- tmpfs pages cannot be reclaimed without swap, and pods have none: memory pressure ends in an
  out-of-memory kill;
- `/dev/shm` has its own size limit (14–58 GB on our pods), and a full one kills the writer with
  SIGBUS;
- files outlive a killed run (section 4.4).

**Alternatives:**
- **Pipes or sockets:** an extra copy, a throughput cap, and the prover would still keep the whole
  trace in its heap, so the peak would not change.
- **An `mmap`ed file on disk:** the kernel could drop clean pages under pressure and read them back
  later, so the streams could exceed RAM.

**Who reads what, which decides the cost of a disk-backed file:**
- **MO** is written by the emulator and copied to the GPU one chunk at a time, seconds later.
  Nothing reads it after the plan (`emulator-asm/asm-runner/src/asm_mo_runner.rs:347`; the chunks
  are re-read only by the CPU planner if the GPU plan fails, inside the same function). Those reads
  hit the page cache, so on disk MO costs only write bandwidth.
- **MT** is read by the CPU several times: by the counting right after it is written, once per Main
  instance, and by the collect replays (one pass in normal mode, many in minimal mode with the CPU
  memory witness).

**Writing, the main risk.** The two streams grew by 40–46 GB in 11–14 s of chonk emulation,
roughly 3–4 GB/s (estimated). The kernel holds dirty pages up to a limit (by default 20% of
available memory) and then slows the writer to disk speed:
- fast local NVMe (2–7 GB/s): little or no slowdown;
- a disk around 1 GB/s: the emulation would go from 14 s to roughly 40 s.

The first write to each page also costs more on ext4 than on tmpfs (not measured). On cgroup v1
pods, like the 5090 one, the dirty limit applies to the whole host rather than the container.

**Reading.**
- While the trace fits in the page cache, reads are as fast as tmpfs: they are the same RAM pages.
- From disk: a replay thread uses about 150–200 MB/s of trace (estimated: about 2.6 MB per chunk,
  replayed at 15–20 M steps/s per thread, the rate of the chonk counting pass), so about
  2–2.7 GB/s on 13.6 CPUs. A fast NVMe roughly keeps up; a network volume would not.
- Normal mode makes one pass over about 18 GB of trace, fine either way; minimal mode with the CPU
  memory witness makes many, fine only if the trace stays cached or the disk is fast.

**What it would buy.** The 40–46 GB of streams become reclaimable. The up-front collect would not
change: it is in the prover's heap.

**How to try it without changing ZisK.** glibc's `shm_open` always opens files under `/dev/shm`
(glibc 2.39 on the pods). Both `cargo-zisk-dev` and the generated emulator binaries import
`shm_open`, `shm_unlink` and `sem_open` from glibc dynamically (checked on the dev host's CPU build
and the bundle's MT binary), and ZisK does not clear the environment when it starts the services,
so:
- **with mount privilege:** `mount --bind /root/shm-on-disk /dev/shm`, which moves SP1's files to
  disk too;
- **without it:** a small `LD_PRELOAD` library that redirects `shm_open` and `shm_unlink` for
  `ZISK_*` names to a directory on disk.

Either way, `-u` stays (locked pages can't be evicted), and the directory should be on local disk,
not a network volume. Which kind RunPod's container disk is has not been checked; a `dd` or `fio`
run measures its speed in seconds.

## 9. Freeing the MO stream early

MO is dead once the memory plan is built, and holds about 30 GB on the chonk epoch (estimated;
about 4 GB on `epoch-72`). When it is freed decides what it saves:

| when | effect on the chonk epoch |
| --- | --- |
| after planning | host memory drops by about 30 GB from then on, which helps the collect that follows; the peak when the emulation ends (about 23 + 18 + 30 ≈ 71 GB, in line with the 62–69 GB measured) stays |
| chunk by chunk, once the GPU has copied each one | MO's resident size shrinks to the emulator's lead over the GPU, a GB or two since the GPU kept up in these runs; the peak during the emulation drops to about 23 + 18 + 2 ≈ 41–45 GB |

**What the chunk-by-chunk version needs** (a ZisK change, not a large one):
- after each chunk's asynchronous copy to the GPU has completed (which the code's own safety comment
  at `asm_mo_runner.rs:29` requires), release its pages with `madvise(MADV_REMOVE)` on the mapping
  or `fallocate(FALLOC_FL_PUNCH_HOLE)` on the file; both work on tmpfs;
- it loses the CPU fallback: today the prover keeps the fed chunks (`asm_mo_runner.rs:511`) so the
  CPU planner can redo the plan if the GPU plan fails; that rare case would need the MO emulator to
  run again;
- the 32 GB cap stays: the emulator keeps writing forward, so holes don't give it more room.
  Lifting the cap would need a ring buffer, a bigger change.

MT can't be freed early: every replay reads it until the last collect.

## 10. Options for the chonk epoch

| configuration | peak host memory | notes |
| --- | --- | --- |
| `--asm` | over 92 GB (measured: killed) | streams plus the up-front collect |
| `--asm --minimal-memory` | over 92 GB (measured: killed) | the flag doesn't reach the up-front collect |
| Rust emulator, `--minimal-memory` | 40.5 GB (measured) | 889.2 s; 135.6 s of it is the Rust emulation |
| `ZISK_MEM_GPU_FILL=0 --asm --minimal-memory` | ≈ 66 GB (estimated: 23 + 18 + 25 + a few GB of per-instance collect) | should save most of the 135.6 s emulation; contributions stay about as slow |
| the same, with MO freed chunk by chunk | ≈ 45 GB (estimated) | needs the ZisK change of section 9 |
| `--asm`, epoch split into proofs of at most 300 M steps | per proof, `epoch-72`'s 33.8 GB (203 M steps) scaled to the piece's size | keeps the GPU memory witness; needs an aggregation step |

## 11. Knobs

| knob | effect |
| --- | --- |
| `--asm` | the assembly emulator services (section 4) |
| `--unlock-mapped-memory`, `-u` | no `MAP_LOCKED`; required on the pods |
| `--minimal-memory` | proofman's sequential witness scheduling (section 6) |
| `ZISK_MEM_GPU_FILL=0` (unset or 1: on) | no GPU memory witness: light MO stream, one-round flow, window returned right after planning (`common/src/lib.rs:82`) |
| `ZISK_MEM_ALIGN_MB` (default 2560) | the MemAlign region of the window; without room for it there is no GPU memory witness and the whole dynamic region is the ops pool |
| `--cpu-mops` | plans memory on the CPU: no window, no GPU memory witness, but the CPU planner's own host memory |
| `--max-witness-stored` | depth of proofman's host trace buffer pool (not examined here) |

## 12. Open questions, and what would answer them

- **Why the A40 borrows 15.1 GB of its 29.5 GB "mops" window** (section 13.3): proofman's
  `get_first_gpu_buffer`, which ZisK's `prover-backend/src/prover/asm.rs:226` calls.
- **What the 6 GB of shared memory is** that the container holds by the end of
  `INITIALIZING_PROOFMAN`, before any `/dev/shm` file exists (section 13.2).
- **Why two processes take less memory per step than one** (section 13.4).
- **The size of the up-front collect on the asm path:** a pod with more memory, or the
  `ZISK_MEM_GPU_FILL=0` run, which removes it.
- **Whether `ZISK_MEM_GPU_FILL=0 --asm --minimal-memory` fits the chonk epoch in 92 GB, and its
  time:** one run on the 5090 pod.
- **The read/write split of the accesses,** which sets the MO estimate.
- **A pod's disk speed,** before trying disk-backed streams.
- **What reads `.rodata` so heavily** that RomData needs 90 instances.
- **Whether a GPU with more VRAM gets a bigger window:** not the A40 (section 13.3), though the
  5090 did.

## 13. The 2026-11-22 runs: chonk-epoch at 139 M and 260 M steps

chonk-epoch at `3609ad275e` (SHA-256 transcripts), `epoch-32-sha256` (138.8 M steps) and
`epoch-72-sha256` (259.8 M steps), with `--asm`: runs Z19 to Z29 of `RUNPOD_DEPLOY.md`. Both fit,
so these runs show the whole of a proof. Since session J the samples split the container's shared
memory from its anonymous memory, and size the two streams in `/dev/shm` (`shm.csv`, every 2 s).

### 13.1 Host memory, one process

Host memory at points of the run on an A40, in GB (shared memory alone in brackets):

| point | Z21, 138.8 M steps | Z22, 259.8 M steps |
| --- | --- | --- |
| asm services started, no step run yet | 23.3 (10.0) | 23.3 (10.0) |
| end of `EXECUTE` | 29.7 (13.9) | 35.0 (16.5) |
| peak in contributions | 29.9 | **42.6** |
| peak in the inner proofs | 30.3 | 35.9 |

- **A fixed part: 23.3 GB once the asm services have started,** before the first step, in every
  A40 run (Z21, Z22, Z26). `INITIALIZING_PROOFMAN` ends at 10 to 13 GB, and starting the services
  adds the rest.
- **A part per step: about 45 B during `EXECUTE`** (6.4 GB for 138.8 M steps, 11.7 GB for
  259.8 M), the same at both sizes. About 26 B of it is the two streams (section 13.2); the rest is
  in the prover's heap.
- **The CPU memory witness: a transient of 7.6 GB.** Z22's GPU memory witness overflowed (section
  13.3), and during its contributions host memory rose from 35.0 to 42.6 GB over 10 s, then fell
  back to 34 GB within 5 s. That is the run's peak. Z21, whose memory witness stayed on the GPU,
  rose by 0.2 GB in the same stage.
- **The CPU count adds a little:** the same epoch peaked at 30.8 GB on 7.7 CPUs (Z21), 31.4 GB on
  16.1 (Z26), and 34.0 GB on the 3090 pod's 31.1 (Z19, whose cgroup v1 accounting differs).
- **Rule of thumb** for this program with `--asm` on one GPU: peak ≈ 23 GB + 45 B × steps, plus
  about 8 GB once the memory witness falls back to the CPU (above about 240 M steps on these
  cards). It comes from two sizes of one program.

### 13.2 The streams, measured

| | Z21, 138.8 M steps | Z22, 259.8 M steps |
| --- | --- | --- |
| MT | 1.69 GB (12.2 B per step) | 2.80 GB (10.8 B per step) |
| MO, heavy form | 2.02 GB (14.6 B per step) | 3.48 GB (13.4 B per step) |
| all of `/dev/shm` | 5.9 GB | 8.5 GB |
| the container's shared memory | 14.0 GB | 16.6 GB |

- **MT is close to section 4.2's estimate** of about 10 B per step.
- **MO per access:** Z21's planner kept 212.3 M RAM and 73.9 M ROM and input accesses. 2.02 GB is
  7.1 B per access counted that way, or 9.5 B per RAM access; which accesses the stream carries
  was not checked.
- **The cap:** at these rates, a stream of this program reaches the C emulator's 32 GB cap
  (section 4.1) at about 2.2 to 2.4 G steps for MO and 2.6 to 3.0 G for MT.
- **The other 2.2 GB of `/dev/shm`,** in both runs, are the services' other regions (section
  4.1's table).
- **The container's shared memory is 8 GB more than `/dev/shm`.** About 6 GB of it is there by
  the end of `INITIALIZING_PROOFMAN`, before any file exists in `/dev/shm` (Z21, Z22, Z26); what it
  is was not traced.

### 13.3 VRAM: one plan, sized to the card

- **The buffer is sized to the free memory at startup, not to the proof.** proofman's "Buffer
  plan" line: 21.8 GB on a 3090 (23.3 GB free), 40.1 GB on an A40 (44.1 GB free), the same for
  both epochs. `nvidia-smi`'s peak (23.0 GiB, 41.3 to 41.4 GiB) is the plan, not what a proof
  needs.
- **The floor is the largest proof's buffer, 20.08 GB.** A 20 GB card fails while initializing
  (Z20), before any work.
- **What the bigger card buys is caching.** On the 3090 proofman warns that "GPU memory is short"
  and keeps 2 prefetch units, 1 const-cache slot and the basic fixed columns on the host. On the
  A40 it keeps 6 prefetch units, 10 const-cache slots, the basic fixed columns resident and the
  final circuits pinned.
- **The memory planner's arena did not grow with the card.** It was 15.5 GB on both
  (`[mops] arena 15501 MB`, "borrowed 15.138 GB"), though the A40's "mops" window spans 29.5 GB of
  its buffer (9.43 to 38.91 GB) against the 3090's 15.2 GB, all of which the 3090 lent. On
  2026-11-21's 5090 the planner had its whole 18.6 GB window (section 5).
- **So the GPU memory witness overflows at the same point on an A40 as on a 24 GB card:** after
  about 461.5 M kept accesses, at chunk 914 to 941 (about 240 M steps), in Z22, Z24 and both
  processes of Z29.

### 13.4 Several GPUs

- **One process uses every GPU it sees,** with a buffer planned on each ("on each of 2 GPUs"),
  and splits the inner proofs between them: 50.1 s against 98.1 s on one A40 (Z23 against Z26).
- **It then fails the final aggregation.** `VadcopFinal`'s witness fails `VerifyGlobalConstraints`
  (Z23, Z24). With `ZISK_MEM_GPU_FILL=0` the accumulated challenge differs instead (Z25). Z24's
  memory witness had fallen back to the CPU, so the GPU memory witness is not the cause.
- **One process per GPU under `mpirun` works** (Z28, Z29). proofman gives rank r GPU r. Each
  process executes the whole program and proves half of the instances (59 of 118, 96 of 192), and
  rank 0 aggregates and wraps. Proof time: 0.55 to 0.56 of one A40's.
- **Host memory is per process.** Both processes' fixed parts come to 46.1 GB once their services
  have started, twice 23.3 GB. Their streams fill `/dev/shm` twice: 11.7 and 16.8 GB. Peaks: 59.3
  and 70.5 GB. Per step, each process grows by about 37 B during `EXECUTE`, against one process's
  45 B (not traced). Z29's two CPU memory witnesses added 6.4 GB together.
- **For a machine of n GPUs,** the rule of thumb of section 13.1 becomes n × (23 GB + 37 B ×
  steps), plus the fallback's transient: 70.5 GB of the 2× A40 pod's 100 GB for the 260 M-step
  epoch.

**What the second process costs.** One process with both GPUs (Z23, Z24) against two processes
with a GPU each (Z28, Z29), on the same pod. The one-process runs failed before the final
aggregation and the wrap, which raised no peak in the runs that finished.

| GB of host memory | 32-tx, one process | 32-tx, two | 72-tx, one process | 72-tx, two |
| --- | --- | --- | --- | --- |
| asm services started, no step run | 31.5 | 46.1 | 31.7 | 45.5 |
| end of `EXECUTE` | 38.2 | 56.8 | 43.0 | 64.4 |
| peak | **39.4** | **59.3** | **51.2** | **70.5** |
| `/dev/shm` peak | 5.9 | 11.7 | 8.5 | 16.8 |

| seconds | 32-tx, one process | 32-tx, two | 72-tx, one process | 72-tx, two |
| --- | --- | --- | --- | --- |
| `EXECUTE` (emulation) | 4.7 (2.8) | 5.1 (2.9) | 7.0 (4.5) | 8.7 (4.9) |
| contributions | 3.4 | 2.6 | 11.0 | 10.4 |
| inner proofs | 50.1 | 49.0 | 81.4 | 80.4 |

- **A second GPU in one process costs about 8 GB** before the first step (31.5 GB against Z26's
  23.3 GB with one GPU); a second process costs the whole 23 GB again.
- **One process runs one emulation:** one copy of the streams and of the per-step heap.
  `EXECUTE` added 11.3 GB on the 72-tx epoch in one process, 18.9 GB in two.
- **The times are the same where it matters:** the inner proofs, about 80% of the proof time,
  are split across the two GPUs either way. `EXECUTE` is 1.7 s longer in two processes on the
  72-tx epoch, each repeating the emulation and its counting on 8 of the 16 CPUs; contributions
  are under a second shorter, each process building the witnesses of half of the instances.
- **So the multi-process route costs about 20 GB for the same speed.** With one working process,
  the 72-tx epoch would fit a 64 GB pod (51.2 GB); with two it needs about 80 GB.
- **One process does work once direct GPU-to-GPU copies are off** (session L, `MULTI_GPU_FIX.md`):
  the failures came from the host's broken peer copies in proofman's merge of the GPUs' lookup
  counts. With peer access hidden from CUDA: 32-tx 63.9 s and 39.6 GB (Z32), 72-tx 105.8 s and
  52.1 GB (Z34), against `mpirun`'s 63.5 s and 59.3 GB, 106.3 s and 70.5 GB.

### 13.5 Three GPUs, and transparent huge pages (session M)

On 3× RTX PRO 4000 (24 GB each) in one process (`RUNPOD_DEPLOY.md` Z36 to Z40):

- **Host memory grows by about 8 GB a GPU:** peaks of 49.3 to 49.6 GB for the 32-tx epoch and
  60.6 to 61.9 GB for the 72-tx, against 39.6 and 52.1 GB on two A40s. The host trace pool is
  7 GB a GPU ("Total memory for basic traces: 21.00 GB").
- **The trace pool can be slow to allocate.** The prover marks its large host buffers for
  transparent huge pages (`hg` in `smaps`). On a host whose THP `defrag` is `madvise` and whose
  memory is fragmented, every 2 MB fault compacts memory synchronously. Allocating the pool then
  took 61 to 110 s, at about 0.3 GB/s, with the container's CPU almost all in the kernel: 1,904 s
  system against 436 s user in Z36. Session L's A40 host allocated 14 GB in 2 s.
- **Disabling THP for the process fixes it:** `prctl(PR_SET_THP_DISABLE)`, inherited by the
  prover, took it to 6 s. No stage got slower: proof time 35.2 s against 36.2 s, and 56.6 against
  59.5 s. Peak memory was the same within 1.3 GB. A container cannot change the host's THP
  settings (`/sys` is read-only). `zisk_runpod.sh prove` does this by default from `12f7d887a3`.
