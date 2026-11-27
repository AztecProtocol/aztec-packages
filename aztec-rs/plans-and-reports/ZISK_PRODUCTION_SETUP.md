# ZisK in production: a prover that stays up

Our pod runs start one ZisK prover process per proof (`RUNPOD_DEPLOY.md`), so every proof loads
the proving key and starts the assembly emulator again. This file is about ZisK 1.4.0-alpha's own
long-running setup: what it keeps between proofs, and how to run it on one GPU and on several.

It was read from ZisK's source at `v1.4.0-alpha` (commit `64a1f16`, the GPU build on our pods).
Paths below are in that repository (https://github.com/0xPolygonHermez/zisk/tree/v1.4.0-alpha).
Nothing here has been run on a pod yet; section 7 lists what to measure.

## 1. Summary

- **ZisK ships it:** `zisk-coordinator`, `zisk-worker` and `cargo-zisk remote`, from the same
  release build as the `cargo-zisk` we use. The dev host's `~/.zisk/bin/zisk-coordinator` comes
  from that build (2026-10-29 14:23, the same as `cargo-zisk`). `ziskup.sh` unpacks the same
  release tarball, so the pod should have it too; check `ls ~/.zisk/bin`.
- **proofman is not a separate service.** It is a library inside the worker.
- **What stays up:** one coordinator, which needs no GPU, and one worker per GPU. `remote setup`
  runs once per program; `remote prove` runs once per proof.
- **The saving:** 18 to 30 s per proof in our runs, and 52 s on a pod's first proof (section 3).
- **Several GPUs:** a job uses every ready worker. One worker on several GPUs works when direct
  GPU-to-GPU access is hidden from it (`lib/cuda_peer_shim.so`, `MULTI_GPU_FIX.md`), as one
  `prove` process does (Z32, Z34); without the shim it failed on the A40 hosts (Z23 to Z25).
  `zisk_runpod.sh serve` starts one worker on every GPU, with the shim (section 9).

## 2. The pieces

| process | runs on | holds | ports |
| --- | --- | --- | --- |
| `zisk-coordinator` | CPU | the jobs; the list of set-up programs (in memory); the uploaded ELFs (on disk, in ZisK's cache directory) | 7000 for clients, 50051 for workers, 9090 for Prometheus `/metrics` and `/health` |
| `zisk-worker` | one GPU | proofman with the proving key and the VRAM plan; the SNARK key; each set-up program's emulator processes | connects out to the coordinator's 50051 |
| `cargo-zisk remote` | anywhere that reaches port 7000 | nothing | — |

### 2.1 What the worker loads, and when

- **When it starts** (`AsmCoreProver::new`, `prover-backend/src/prover/asm.rs:884` to `941`):
  - `ProofMan::new` with the proving key. Our runs log this as `INITIALIZING_PROOFMAN`: 9 to 14 s,
    or 42 s on a pod's first proof, when it also writes the aggregation circuits' GPU const files
    (`RUNPOD_DEPLOY.md`, footnote ⁴).
  - The VRAM plan, sized to the card's free memory (`ZISK_MEM_FINDINGS.md`, section 13.3), held
    for the worker's life.
  - With `--snark`, the SNARK wrapper, on proofman's preallocated buffers. `--preload-snark` loads
    its key now instead of at the first wrap.
  - `warm_up`, which runs now the proofman reset that the first job would otherwise run.
- **Once per program** (`setup_internal`, `asm.rs:394`, run by a setup job):
  - The program's verification key (cached on disk) and the conversion of the ELF to ZisK's ROM.
  - `ROM_SETUP`, if the emulator's four binaries are not in the cache. The bundle's `asm-cache/`
    still covers this; without it the worker needs `make`, `gcc` and `libgmp-dev`.
  - The three emulator processes (MT, MO, RH; `start_asm_service`, `asm.rs:164`), and the
    program's registration with proofman. The processes and their shared memory stay up for the
    worker's life (`asm.rs:85`).
- **Several programs on one worker** (`emulator-asm/asm-runner/src/asm_services/mod.rs:8`):
  - There is one set of `/dev/shm` segments per process, rank and hints mode, and every program
    shares it. Each program has its own emulator processes and semaphores.
  - A job hands the segments to its program, and the services reset the guest RAM and ROM.
  - Registration is skipped when consecutive jobs prove the same program (`register_program`,
    `prover-backend/src/prover/backend.rs`).
- **Each job** (`prepare_for_new_job`, `distributed/crates/worker/src/worker.rs:770`):
  - It waits until proofman is idle, begins the job on the program, and activates its services.
  - Then it runs execute, contributions, inner proofs, aggregation and the wrap: what ZisK's own
    "proof time" measures.

## 3. What it saves

From `RUNPOD_DEPLOY.md`, section 3.2. Times in seconds.

| run | GPU | program, epoch | init | asm services | proof time | wall | wall − proof time | share of wall |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Z12 | RTX 4090 | honk, `epoch-72` | 13.9 | 4.1 | 73.8 | 103.5 | 29.7 | 29% |
| Z19 | RTX 3090 | chonk, `epoch-32-sha256` | 13.7 | 4.0 | 90.6 | 120.2 | 29.6 | 25% |
| Z21 | A40, first proof on the pod | chonk, `epoch-32-sha256` | 42.3 | 2.5 | 115.7 | 168.2 | 52.5 | 31% |
| Z22 | A40 | chonk, `epoch-72-sha256` | 10.0 | 2.4 | 192.2 | 211.0 | 18.8 | 9% |
| Z26 | A40 | chonk, `epoch-32-sha256` | 9.0 | 3.4 | 113.5 | 132.2 | 18.7 | 14% |
| Z28 | 2× A40, `mpirun` | chonk, `epoch-32-sha256` | 9.0 | 2.2 | 63.5 | 81.2 | 17.7 | 22% |
| Z29 | 2× A40, `mpirun` | chonk, `epoch-72-sha256` | 9.1 | 2.1 | 106.3 | 124.2 | 17.9 | 14% |

- **Wall time minus proof time is an upper bound.** It also covers the process's start, the
  program's registration, writing the proof and the exit. A worker still begins each job and sends
  the proof back.
- **Init and the asm services alone** come to 11 to 18 s (44.8 s in Z21). A worker pays them once.

## 4. One GPU

```
zisk-coordinator
zisk-worker --gpu --snark --preload-snark --unlock-mapped-memory -v \
  --coordinator-url http://127.0.0.1:50051
cargo-zisk remote setup -e elf/chonk-epoch.elf
cargo-zisk remote prove -e elf/chonk-epoch.elf -i inputs/epoch-72-sha256.input.bin \
  --pilfflonk -o proof
```

- **The worker's flags** (`distributed/crates/worker/src/cli/main.rs`):
  - `--gpu`: only the GPU build has it.
  - `--snark`: without it the coordinator refuses `--pilfflonk` requests at launch
    (`distributed/crates/coordinator/src/coordinator.rs:1013`).
  - `--preload-snark`: section 2.1.
  - `--unlock-mapped-memory`: for the pods' 8 MB `ulimit -l`, as `-u` is today.
  - The worker uses the assembly emulator by default (there is no `--asm` flag to pass);
    `--emulator` switches to the Rust one.
  - `--minimal-memory`, `-n` and `-x` work as they do for `prove`. Thread counts come from
    `RAYON_NUM_THREADS` and `OMP_NUM_THREADS`, as with `--mpi` today.
- **`remote setup -e <elf>`** uploads the ELF, whose `hash_id` is the BLAKE3 hash of its bytes, and
  runs the setup job on every worker. ZisK documents a repeat as a no-op (`distributed/README.md`).
- **`remote prove`:**
  - With `--pilfflonk`, the worker that aggregates also wraps.
  - The input goes in the request, or past the inline limit over the job's gRPC stream
    (`sdk/src/remote.rs:426`). So the client needs only port 7000.
  - gRPC messages can be up to 128 MB (`distributed/crates/cluster-api/src/lib.rs:25`); our
    inputs are 23 to 27 MB.
  - The proof is saved with `Proof::save`, as `cargo-zisk-dev prove -o` saves it
    (`cli/src/commands/user/remote/prove.rs:101`).
  - The summary line, `Proof generated in <s>s, steps: <n>`, gives the steps to compare with
    `BUILD_INFO`'s.
- **Other client commands:** `remote execute`, `remote wrap` and `remote aggregate`.

## 5. Several GPUs

### 5.1 How a job is split

- **Which workers.** In `resolve_capacity` (`coordinator.rs:1131`), `default_compute_units = 0`
  makes a job ask for every ready worker's capacity, and `min_compute_units = 0` makes it wait
  for the whole fleet. So every GPU works on every epoch, as with `--mpi` today.
- **How much each does.** `partition_and_reserve`
  (`distributed/crates/coordinator/src/workers_pool.rs:778`) gives each worker a share of compute
  units, in proportion to the capacity it advertises (`--compute-capacity`, 10 by default). Give
  equal GPUs equal capacities.
- **The phases:**
  1. Contributions: each worker sends its partial challenges, and the coordinator derives the
     global challenge.
  2. Prove: each worker proves its share.
  3. Aggregation: the first worker to deliver its partial proof aggregates them all, and wraps.

### 5.2 Layout A: one worker per GPU (try this first)

```
CUDA_VISIBLE_DEVICES=0 RAYON_NUM_THREADS=<half> OMP_NUM_THREADS=<half> \
  zisk-worker --gpu --snark --preload-snark --unlock-mapped-memory -v --worker-id gpu0 \
  --coordinator-url http://127.0.0.1:50051
CUDA_VISIBLE_DEVICES=1 RAYON_NUM_THREADS=<half> OMP_NUM_THREADS=<half> \
  zisk-worker --gpu --snark --preload-snark --unlock-mapped-memory -v --worker-id gpu1 \
  --coordinator-url http://127.0.0.1:50051
```

- **No MPI.** Each worker is an ordinary process and restarts on its own.
- **Workers on one pod don't collide:**
  - Shared-memory names carry the process id, `ZISK_<pid>_<rank>_h<0|1>`
    (`emulator-asm/asm-runner/src/naming.rs:27`).
  - At startup a worker removes only dead processes' files
    (`emulator-asm/asm-runner/src/asm_services/janitor.rs:31`).
  - The emulator processes talk over stdin and stdout (`--stdio`,
    `emulator-asm/asm-runner/src/asm_runner.rs:178`), not TCP ports.
- **The same layout works across pods,** once the coordinator's 50051 is reachable from them.

### 5.3 Layout B: one worker under `mpirun`, a rank per GPU

```
OMPI_ALLOW_RUN_AS_ROOT=1 OMPI_ALLOW_RUN_AS_ROOT_CONFIRM=1 \
mpirun --bind-to none -np 2 --mca orte_allowed_exit_without_sync 1 \
  -x RAYON_NUM_THREADS -x OMP_NUM_THREADS -x PATH \
  zisk-worker --gpu --snark --preload-snark --unlock-mapped-memory -v \
  --coordinator-url http://127.0.0.1:50051
```

- **One worker as the coordinator sees it.** Rank 0 registers and receives the tasks; the other
  ranks get them over MPI. proofman gives rank r GPU r.
- **It stops with SIGUSR1 to `mpirun`,** which forwards it to every rank. SIGTERM makes `mpirun`
  abort the job and exit with status 1 (`distributed/README.md`, "Stopping a worker").
- **Don't pass `--mca btl_vader_single_copy_mechanism none`:** ZisK's `MPI_Win_create` needs the
  single-copy mechanism (Z27).
- **It is the same split as Z28 and Z29,** which worked with `cargo-zisk-dev prove`.

### 5.4 Several GPUs in one process: only with peer access hidden

- **ZisK's defaults do it.** `distributed/deploy/scripts/common/mpi_params.sh:22` prefers
  two GPUs per process, and ZisK's `worker/install.sh` uses it unless given `--mpi-processes`. A
  plain worker with no `CUDA_VISIBLE_DEVICES` and no `mpirun` uses every GPU it sees.
- **On the A40 hosts that failed the final aggregation** (Z23 to Z25): their direct GPU-to-GPU
  copies corrupt the lookup counts that one process merges across its GPUs. With direct access
  hidden by `lib/cuda_peer_shim.so` (`LD_PRELOAD`, `CUDA_SHIM_NO_P2P=1`), the copies go through
  host memory and one process proves on both GPUs as fast as `mpirun` with about 20 GB less memory
  (Z32, Z34; `MULTI_GPU_FIX.md`). The worker is the same prover, so the same shim applies to it.

### 5.5 Memory

- **Unchanged per process.** Each one runs the whole emulation: n × (23 GB + 37 B × steps), plus
  the transient when the memory witness falls back to the CPU (`ZISK_MEM_FINDINGS.md`,
  section 13.4).
- **Held for good.** An always-on worker keeps its 23 GB fixed part for as long as it runs.

### 5.6 Which layout

`zisk_runpod.sh serve` starts one worker on every GPU with the shim (5.4): one emulation, the
least memory, and the layout `prove` uses. `--gpus-per-worker <n>` gives layout A with n GPUs per
worker (n = 2 is ZisK's own default), each worker with the shim when n > 1. B is the split Z28 and
Z29 proved with `cargo-zisk-dev`; `serve` does not start it. None has run as workers yet.

## 6. Running it

- **Supervision.**
  - A worker that cannot recover by itself exits with status 75 and expects a restart
    (`distributed/README.md`, "Worker exits with status 75"). RunPod has no systemd, so wrap each
    worker in `while :; do zisk-worker …; sleep 5; done` in tmux.
  - On SIGTERM, SIGINT or SIGUSR1 a worker cancels its job, stops its emulator processes, removes
    their shared memory and exits with status 0.
- **Restarts.**
  - A worker that registers again is sent every set-up program (`handle_stream_registration`,
    `distributed/crates/coordinator/src/coordinator/worker_handlers.rs:484`;
    `read_all_setup_dtos`, `coordinator.rs:950`).
  - I found nothing that saves the coordinator's list of set-up programs, so after a coordinator
    restart `remote setup` has to run again. The simplest client runs it before every
    `remote prove`.
- **Exposure.**
  - The API has no authentication or TLS, and listens on `0.0.0.0`
    (`distributed/crates/coordinator-server/src/config.rs:168`).
  - RunPod exposes only the ports mapped in the console: leave 7000 and 50051 unmapped.
    `server.host` and `metrics.host` in `coordinator.toml` move the client API and the metrics to
    127.0.0.1. The workers' port always binds `0.0.0.0`, whatever the configuration says
    (`distributed/crates/coordinator-server/src/cli/main.rs`, `worker_addr`).
- **Timeouts** (`distributed/crates/coordinator/src/config.rs:166` to `169`): 300 s for an execute
  job and for phase 1 (execute and contributions), 600 s for phase 2 (inner proofs), 100 s for
  phase 3 (aggregation).
  - Today's epochs fit: the largest, Z22, took 26.8 s for execute and contributions and 158.9 s for
    the inner proofs.
  - The 1.78 G-step chonk epoch would not: its contributions took 326.5 s (Z18).
  - Raise them in the TOML file named by `coordinator.config_file` (example:
    `distributed/crates/coordinator/config/prod.toml`).
- **Metrics.** The coordinator's `:9090/metrics` gives each proof's phases, steps and the workers'
  memory. Our run samples are container-wide, so they still cover the workers; the prover's log
  becomes the worker's.
- **Per-pod setup does not change.** `ziskup.sh` still takes 196 to 537 s, most of it downloading
  the proving key (214 s of session I's 229 s).

## 7. Not measured yet

1. **Proof time as a worker against today's,** on the same pod and epoch (Z22's on an A40, for
   example). The coordinator now drives the job's three phases.
2. **Memory while idle after a proof, and the peak over five proofs in a row.** The `/dev/shm`
   segments are reused, not created again, and 6 GB of the container's shared memory is still
   unexplained (`ZISK_MEM_FINDINGS.md`, section 13.2).
3. **Two programs on one worker:** the memory of the second program's emulator processes, and the
   time to switch between programs.
4. **Layout A against layout B on 2 GPUs:** whether both work, and their proof times against Z28
   and Z29.
5. **The wrap with and without `--preload-snark`.** The SNARK wrapper is in proofman, not in ZisK's
   repository, so whether a key loaded at the first wrap stays loaded is not known.
6. **The first proof after the worker starts against later ones.**

## 8. Not taken

- **Our own long-running server on ZisK's SDK:** `aztec-zisk` would have to build the CUDA prover,
  and the worker is already that server.
- **ZisK's `worker/install.sh` as it is:** it expects systemd (it has `--no-service` for
  containers), runs ZisK's own `ziskup`, and defaults to two GPUs per process.

## 9. Using it from our scripts

Not yet run on a pod. On the dev host (no GPU, ZisK's CPU build), `serve` started the coordinator
with its configuration, caught workers that exit at once, and `stop` left no process.

- **`zisk_runpod.sh serve [--gpus-per-worker <n>] [--poseidon1] [--thp] [-v] [...]`:**
  - Starts the coordinator, with its client API and metrics on 127.0.0.1 and the phase timeouts
    raised to 1800 s (execute, contributions, aggregation) and 3600 s (inner proofs).
  - Starts one worker on every GPU, or one per n GPUs (`CUDA_VISIBLE_DEVICES`, compute capacity
    10 per GPU, the CPUs split between them). Each worker runs with
    `--gpu --snark --preload-snark --unlock-mapped-memory`, any further zisk-worker options, and
    `--poseidon1`'s keys if given.
  - Each process runs in a restart loop, in a session of its own, with its log in the run
    directory that `~/work/serve` links to.
  - It installs the bundle's `asm-cache` first, waits until every worker reports ready
    (`coordinator_worker_state` 1, or 6 before any setup), then runs `remote setup` for each of
    the bundle's ELFs.
- **What each process gets of `prove`'s fixes:**
  - **The worker:** THP disabled (`prctl`, unless `--thp`), and with several GPUs the peer-access
    shim. It is the prover, with the large host buffers and the GPUs.
  - **The coordinator and the client:** neither; they hold no GPU and no large buffers.
  - **All three:** `HWLOC_COMPONENTS=-gl`, which the script exports. All three link Open MPI's
    hwloc.
  - **No `mpirun`,** so the `OMPI_ALLOW_RUN_AS_ROOT` variables are not needed.
- **`zisk_runpod.sh prove --remote --job <name> (--aggregate [--minimal] | --pilfflonk)`:**
  - Waits for the workers, then runs `remote setup` (nothing to do when the ELF is set up already)
    and `remote prove` under the same run record as `prove`. The workers' and the coordinator's
    log lines of the job are added to `log` and `log.timed`.
  - Verifies the proof (`cargo-zisk verify`; `proof.bin` in the run directory, one per run) and
    checks the steps from the summary line.
- **`status` and `stop`:**
  - `status` prints the processes, their restarts and the workers' states.
  - `stop` sends SIGTERM to the workers and then to the coordinator, and SIGKILL to anything still
    running after 60 s.
- **Not done:** a coordinator URL option on `aztec-zisk prove`.
