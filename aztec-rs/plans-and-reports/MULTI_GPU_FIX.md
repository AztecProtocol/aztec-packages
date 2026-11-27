# ZisK on several GPUs in one process: diagnosis

Date: 2026-11-22. ZisK 1.4.0-alpha (`64a1f16`, the `v1.4.0-alpha` tag and the release the pods
install). Its proofman crates are on crates.io as 1.4.0-alpha. `proofman` was published from
pil2-proofman `006cb3a`. The C++/CUDA sources (`proofman-starks-src`) and their bindings
(`proofman-starks-lib-c`) come from `5eb6d1a`. The files cited below are identical at the
`v1.4.0-alpha` tag (`27b2fc2`), and paths are given as in that repository. The experiment kit is
with session L's logs, in `aztec-rs/runpod-logs/2026-11-22-2xa40-multigpu/kit/`.

## 0. Result (session L, 2026-11-22; logs in `aztec-rs/runpod-logs/2026-11-22-2xa40-multigpu/`)

**H1 is the cause: the host's direct GPU-to-GPU copies corrupt data, and proofman trusts them.**
- **Tier 1:** CUDA reports peer access between the two A40s (`cudaDeviceCanAccessPeer = 1`), and
  `nvidia-smi topo -p2p r` says `OK`. Yet with peer access enabled, every byte of a 32 MB
  `cudaMemcpyPeerAsync` arrives wrong, in both directions. Without peer access the same copy,
  staged through host memory, arrives intact.
- **Tier 2:** of 118 instances, only instance 117 (AIR 0:54, the table built from the merged lookup
  counts) has a different stage-1 root on two GPUs than on one.
- **The merge, as the shim logged it:**
  - At startup proofman enabled peer access on both GPUs.
  - At the table's contribution commit, the merge pulled GPU 1's 368 MB of counts into GPU 0 in
    12 direct copies.
  - The table's proof then ran on GPU 0 with no further copy, so it reused the same corrupted
    counts. The roots matched between phases, the bus did not balance, and
    `VerifyGlobalConstraints` failed (Z23, Z24, Z31).
  - When the proof lands on the other GPU, the copy across changes the root instead: Z25's
    challenge mismatch.
- **Workaround, no rebuild:** hide peer access from CUDA with the shim
  (`LD_PRELOAD=cuda_peer_shim.so CUDA_SHIM_NO_P2P=1`). proofman then copies through host memory,
  and one process proves on both GPUs:

| | one process, peer access hidden | two processes, `mpirun` | one A40 |
| --- | --- | --- | --- |
| 32-tx: proof time, peak RAM | 63.9 s and 63.3 s, 39.6 and 39.5 GB (Z32, Z35) | 63.5 s, 59.3 GB (Z28) | 113.3 s, 31.2 GB (Z30) |
| 72-tx: proof time, peak RAM | 105.8 s, 52.1 GB (Z34) | 106.3 s, 70.5 GB (Z29) | 192.2 s, 42.6 GB (Z22, another pod) |

- **Confirmed on a host whose copies work** (session M, 2026-11-22, 3× RTX PRO 4000 Blackwell;
  `RUNPOD_DEPLOY.md` Z36 to Z40). `cuda_peer_check.py` passed on all three pairs, and one
  process on the three GPUs proved with peer access on (Z38, 35.6 s), as with it hidden (Z36,
  36.2 s; Z39, 35.2 s). So the A40 hosts' copies are at fault, not proofman's fold, and hiding
  peer access costs nothing.
- **The shim needed one fix on the pod.** The CUDA runtime asks the driver for `cuGetProcAddress`
  itself and uses the answer for every later lookup, so the shim now hands back its own wrapper
  for that symbol too. The first version printed `active` and changed nothing.
- **What upstream could change:** proofman could check one peer copy at startup and fall back to
  staged copies (or the host fold) when it fails, or stage the multiplicity fold through host
  memory always: 368 MB once per proof. Worth reporting to ZisK with tier 1's output.
- **Not run:** the rest of tier 3, which tested other subsystems with peer copies still on, and
  tier 4. Section 4 below is the plan as it was written.

## 1. The problem

One ZisK process on a machine with two GPUs proves every segment on both, splitting the inner
proofs (50.1 s against 98.1 s on one A40). Then the final aggregation fails. The runs are those of
session K in `RUNPOD_DEPLOY.md`, section 3, on a 2× A40 pod; logs are in
`aztec-rs/runpod-logs/2026-11-22-2xa40-chonk32-72/`.

| run | what | result |
| --- | --- | --- |
| Z23 | `epoch-32-sha256`, one process, 2 GPUs | `VadcopFinal`'s witness fails `VerifyGlobalConstraints` |
| Z24 | `epoch-72-sha256`, the same; its memory witness fell back to the CPU | the same |
| Z25 | Z23 with `ZISK_MEM_GPU_FILL=0` | "Proof contribution challenge does not match expected accumulated challenge previously committed" |
| Z26 | Z23 on GPU 0 only (`CUDA_VISIBLE_DEVICES=0`) | ok |
| Z28, Z29 | both epochs, `mpirun -np 2`, a GPU per process | ok |

- **Why it matters:** one process would be the cheapest multi-GPU setup. Two processes under
  `mpirun` take about 20 GB more host memory for the same speed (`ZISK_MEM_FINDINGS.md`,
  section 13.4). With one process, the 72-tx epoch fits a 64 GB pod.
- **What `VerifyGlobalConstraints` checks:** the global constraints, among them that every bus
  balances over all instances. For a lookup bus, that means every lookup's multiplicity is
  counted. A witness that is wrong but internally consistent passes every instance's own proof and
  the recursion, and fails only here.
- **What the challenge check compares:** the challenge accumulated through the recursion tree
  against the one committed in the contributions phase (`proofman/src/proofman.rs:4777`). It
  fails when an instance's stage-1 commitment changes between the contributions phase and
  the proof phase.

## 2. What one process does that `mpirun` does not

`proofman.rs:6390` sets `mul_set_device_export_c(mpi_ctx.n_processes == 1)`.

**Export on (one process):**
- The multiplicities of 24 of the 27 lookup tables are counted on the GPUs. Each GPU scatters the
  counts of the instances it commits into its own accumulator, one per (air, GPU)
  (`pil2-stark/src/starkpil/multiplicity.cuh`, `mul_alloc_devices`).
- The table air `VirtualTableZisk1` (AIR 0:54, instance 117 in these runs) is "device-owned".
  Its stage-1 trace is transposed from the accumulator on the GPU that commits it
  (`mul_export_to_trace`, `multiplicity.cuh:366`).
- The logs show this as "Virtual tables: air(s) [(0, 54)] are produced and committed on the
  device".
- That export runs twice, and the two must give the same trace, or the contribution root will not
  match:
  - in the contributions phase, from the slot commit (`pil2-stark/src/api/starks_api.cu:3932`);
  - in the proof phase, from `gen_proof` (`starks_api.cu:1807`).

**With two GPUs:**
- The first export folds the other GPU's accumulator into the exporting GPU's. It does this with
  `cudaMemcpyPeerAsync` through two 32 MB staging buffers per GPU (`mulPull`,
  `multiplicity.cuh:245`)
  and records the GPU that now holds the total (`mulFoldedOn`).
- An export on the other GPU later copies that total across (`multiplicity.cuh:416`).
- `mul_alloc_peers` (`:220`) enables direct peer access when `cudaDeviceCanAccessPeer` allows it.
  Otherwise the driver stages the copies through host memory.
- The staging buffers are why the failing runs held 754 MB of multiplicity data per GPU, against
  690 MB with one GPU.

**Export off (`mpirun`):**
- proofman folds every GPU's counts into host memory (`mul_fold`) and reduces them across ranks.
- The host then builds the table's trace.
- The passing runs never log the "produced and committed on the device" line.

## 3. Hypotheses

- **H1: peer copies deliver wrong data.** Direct GPU-to-GPU DMA is known to fail silently on some
  PCIe hosts, with the IOMMU or ACS on. It would explain both errors:
  - If the table's proof is built on the GPU that folded, it reuses the same short total. The
    stage-1 root matches and the bus does not balance (Z23, Z24).
  - If the proof is built on the other GPU, the copy across differs and the root changes (Z25).
  - **Against it:** the pod's two A40s were probably on different CPU sockets (PCI buses 53 and
    D1 of a dual-socket Xeon). There NVIDIA usually reports no peer access and stages copies
    through host memory, which should be correct.
  - **For it:** ZisK's nightly RunPod test uses two RTX 4090s or 5090s
    (`tools/runpod-test/deploy_pods.py`). Those are GeForce cards, which (the 4090 at least) report
    no peer access, so upstream may never run the direct path.
- **H2: the fold misses counts for another reason,** such as scatters still running. In the code,
  each commit enqueues its scatter, then records the event the fold waits on, and only then counts
  itself. No gap was found by reading.
- **H3: another per-GPU path in one process builds some instance's witness wrong.** Candidates:
  - witness staging and the prefetch zone, which are keyed by instance id;
  - the proof-phase pipeline;
  - CUDA graphs;
  - "phase B";
  - recursion across GPUs.
- **Ruled out:**
  - The GPU memory witness: Z24 used the CPU one and failed the same way.
  - The host scatter: CPU builds only.
  - An upstream fix: none on `pre-develop-1.5.0-alpha` (12 commits since 2026-10-27), and no
    issue in either repository.

## 4. The pod session (no custom build)

**Pod:**
- Two GPUs of one model. A 2× A40 pod reproduces the failure.
- 64 GB of memory or more: one process peaks at about 40 GB on the 32-tx epoch.
- A container disk of 60 GB or more: ZisK takes about 45 GB (`pod.sh start` checks).
- Price as session K, $1.20/h.

**Bundle:** `aztec-rs/target/zisk-runpod-chonk-32-72.tar.gz` (`3609ad275e`, the one Z23 to Z29
ran). The queue only proves the 32-tx epoch.

**Steps,** from the repository root, with `kit=aztec-rs/runpod-logs/2026-11-22-2xa40-multigpu/kit`:
1. `$kit/pod.sh start <ip> <port>`. It copies the bundle and the kit (to `~/multigpu`),
   unpacks, starts the tmux sessions of `RUNPOD_DEPLOY.md`, section 2, and runs `setup` in `main`
   with the queue typed in behind it, so the queue starts when `setup` ends.
2. After each tier, `$kit/pod.sh pull <ip> <port> aztec-rs/runpod-logs/<date>-<gpus>-multigpu`,
   then `python3 $kit/analyze.py <that directory>`. The analysis prints:
   - tier 1's peer-access lines;
   - a line per run (result, proof time, failure, peer copies);
   - each two-GPU run's per-instance values against the one-GPU run's.

   The queue lists each run's directory in `~/work/multigpu-runs.txt`.

The whole kit (launcher, queue, shim, copy check and analysis) ran here on stand-ins for
`nvidia-smi`, `zisk_runpod.sh` and `cargo-zisk-dev` that write logs shaped like the real ones. Its
CUDA parts had no GPU to run on.

**Tiers** (the 32-tx epoch; minutes of pod time):

| tier | runs | min | question |
| --- | --- | --- | --- |
| 1 | `nvidia-smi topo -m`, `topo -p2p r/w`, `p2p_check.py` plain and under the shim | 1 | Does CUDA allow direct peer access between these GPUs, and does a 32 MB peer copy arrive intact, with and without it? Does the shim take effect? |
| 2 | one GPU, then two in one process, both with `PROOFMAN_DEBUG_CHALLENGES=1`; the two-GPU run under the shim's copy log | 4 | Which instances does the two-GPU run build differently? When and in which direction did the peer copies run? |
| 3 | two GPUs, one subsystem off per run (see the queue); 2 baseline repeats | 16 | Which switch makes it pass? Does the failure change from run to run? |
| 4 | `cargo-zisk-dev verify-constraints -g` on one GPU and on two | about 5 | Does any instance fail its own constraints on two GPUs, or only the global ones? |

**The tools:**
- **`p2p_check.py`** copies 32 MB from one GPU to the other with `cudaMemcpyPeerAsync` on a
  non-blocking stream, as proofman does, and checks every byte. It runs with and without enabling
  peer access, in both directions.
- **`cuda_peer_shim.so`**, an `LD_PRELOAD` library. ZisK's GPU binaries link the CUDA runtime
  statically. That runtime takes `cuGetProcAddress` from `libcuda.so.1` with `dlsym`, which the
  binary imports from glibc. The shim wraps that lookup:
  - `CUDA_SHIM_NO_P2P=1` makes peer access look unsupported, so the driver stages every peer copy
    through host memory.
  - `CUDA_SHIM_LOG_PEER=1` logs each peer copy (time, bytes, source and destination GPU) and each
    peer-access enable.
  - It prints `[cuda-shim] active` once it has hooked the driver. If no run prints that line, the
    shim did not take effect.
  - Built on the dev host (glibc 2.39, like the pods). Only its loading, not its CUDA hooks, could
    be tested there.
- **`diff_roots.py <log A> <log B>`** compares the per-instance values that
  `PROOFMAN_DEBUG_CHALLENGES=1` logs.
  - Stage-1 roots depend only on an instance's witness, so instance ids whose roots differ were
    built differently.
  - If every stage-1 root is equal, both runs drew the same challenges. The script then also
    compares the later roots and the airgroup values, which locates a fault in stage 2 or later.

**Reading the results:**

| observation | meaning | next |
| --- | --- | --- |
| `p2p_check.py` corrupts with peer access enabled and not without; `t3-no-p2p` passes | H1: the host's direct peer copies are broken | Workaround: run under the shim with `CUDA_SHIM_NO_P2P=1`. Prove the 72-tx epoch that way on the same pod and record its memory. Report to ZisK: proofman could check a peer copy at start-up. |
| Only instance 117 (AIR 0:54) differs at stage 1 | The fold builds the table's counts wrong | Compare the shim's copy log with the `GET_CONTRIBUTION_AIR_117` and `GEN_PROOF_117` times; then section 5 (P1, P2). |
| Other airs differ at stage 1 | Some other witness differs between one and two GPUs (H3) | Find which airs, and what builds their witness. Tier 3's passing switch, if any, names the subsystem. |
| Every stage-1 root equal; a later stage or airgroup value differs | A fault after stage 1, where the instance named first starts it | Read that instance's stage-2 path on two GPUs. |
| One tier-3 switch passes | That subsystem | Read its multi-GPU code, and use the switch as the workaround. |
| `verify-constraints` on two GPUs names an air's own constraints | That air's witness is wrong | As for "other airs differ at stage 1", starting from the named air. |
| Nothing differs and everything fails | The fault is in the aggregation across GPUs, after every basic proof | Section 5's build with logging in the recursion. |

**After the queue,** if the pod is still worth keeping, rerun whatever was informative on the
72-tx epoch, where the memory witness takes the CPU route.

## 5. A custom ZisK build, if section 4 does not settle it

**What it is:** the release's exact sources with debug switches added. Every patch reads an
environment variable, so one binary runs every variant.
- `zisk` at `v1.4.0-alpha`.
- The crates.io packages `proofman-1.4.0-alpha` and `proofman-starks-src-1.4.0-alpha`, unpacked
  into the ZisK tree and patched.
- A `[patch.crates-io]` section in ZisK's `Cargo.toml` pointing at them. ZisK has none today; its
  workspace pins `proofman = "1.4.0-alpha"`.

**Patches:**
- **P1, `ZISK_DBG_NO_DEVICE_EXPORT=1`.** In `proofman/src/proofman.rs:6390`, `export` becomes
  `n_processes == 1 && !no_export`. One process then takes `mpirun`'s path: host fold, host-built
  table.
  - If two GPUs then pass, the device export is the cause.
  - It would also be a workaround: one process, both GPUs, without the second process's 20 GB.
    Measure the 72-tx epoch's memory and time with it.
- **P2, `ZISK_DBG_MUL=1`.** In `mul_export_to_trace`, before folding or copying, copy each GPU's
  accumulator to the host and log its sum (the number of lookups it counted). Log the export's GPU
  and mode (fold, copy or none), then the sum after.
  - The total must equal the sum of the partials after a fold, and the holder's after a copy.
  - The two-GPU total must equal the one-GPU run's: same epoch, same lookups.
  - Each accumulator is under 700 MB: a few seconds per export.
- **P3, `ZISK_DBG_HOST_FOLD=1`.** In `mulPull`, replace `cudaMemcpyPeerAsync` with a device-to-host
  copy from the source and a host-to-device copy into the staging buffer, both synchronous, then
  the same add kernel. It bypasses peer copies entirely, without the shim.
- **If section 4 pointed elsewhere,** add the same kind of logging there: per-instance witness
  checksums at commit and at proof, logged with the instance id and the GPU.

**Building:**
- It needs:
  - CUDA 12.9, the version whose runtime the release links statically (`nvcc`, headers, the static
    `cudart`), because both the `pil2-stark` Makefile and ZisK's `gpu-witness` compile CUDA;
  - the stable Rust that ZisK's `rust-toolchain.toml` names;
  - the apt packages of ZisK's `book/getting_started/installation.md`, line 28 (from
    `build-essential`, `libgmp-dev`, `libsodium-dev` and `libopenmpi-dev` to `libclang-dev`,
    `clang` and `nasm`).
- ZisK's release runs `CUDA_ARCHS="major" cargo build --release` in the `ziskvm/zisk-runner-gpu`
  image (`.github/workflows/release.yml`). Here `CUDA_ARCHS=86,89` (A40, 3090; 4090) and
  `cargo build --release --bin cargo-zisk-dev` are enough.
- Check that `cargo-zisk-dev --version` prints `[gpu]`.
- Where:
  - **On the dev host,** which has no CUDA toolkit: NVIDIA's runfile installs one without root
    (`--silent --toolkit --toolkitpath=<dir>`, about 4 GB to download), with `nvcc` put on `PATH`.
  - **On a cheap one-GPU pod:** `runpod/base:2.1.0-cuda1290-ubuntu2404` probably has `nvcc`
    already, if it is built like the 1281 image, which is NVIDIA's 12.8.1 `cudnn-devel` image plus
    RunPod's SSH; check with `nvcc --version`. Failing that, the image has NVIDIA's apt
    repository configured:
    `apt-get install cuda-toolkit-12-9`.
  - The build time is not known (20 to 40 minutes is a guess), so do it before the two-GPU pod
    starts.
- **On the pod:** install the binary as `~/.zisk/bin/cargo-zisk-dev`, keeping the release's beside
  it. It reads the same proving key.

**Runs, on two GPUs unless noted:**
- `ZISK_DBG_MUL=1` on GPU 0 alone and on both;
- `ZISK_DBG_NO_DEVICE_EXPORT=1`, then the 72-tx epoch the same way;
- `ZISK_DBG_HOST_FOLD=1`.

## 6. Other routes

- **A 2× RTX 4090 pod, the pair ZisK's nightly test uses.** If one process passes there, the
  datacenter cards' peer path (H1) is the likely difference. Tier 1 shows the topology there too.
- **A pod whose two GPUs share a socket or a PCIe switch** (`nvidia-smi topo -m`: `PIX` or `PXB`
  rather than `SYS`). There direct peer access is on for certain. Session K's pair was `SYS`
  (different sockets), assuming bus 53 and D1 sit on different sockets as on most dual-Xeon
  hosts.
- **Report upstream** (0xPolygonHermez/zisk), with:
  - the commands;
  - Z23 to Z25's logs;
  - the root diff and the shim log;
  - the note that the nightly test's GeForce pairs may never exercise direct peer access.
- **Meanwhile, `zisk_runpod.sh prove --mpi <number of GPUs>` works** (Z28, Z29), at the cost
  above.
