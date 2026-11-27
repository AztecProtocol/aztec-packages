# ZisK and SP1 proofs on RunPod GPU pods

How to prove the epoch programs on a rented GPU, how a session runs, and every result so far.
ZisK 1.4.0-alpha (GPU build `64a1f16`), SP1 6.10.0 with Succinct's prebuilt `sp1-gpu-server`.
The scripts are in `aztec-rs/scripts/`. Why ZisK uses the memory it does, and the options for
large epochs, are in `ZISK_MEM_FINDINGS.md`.

## 1. Preparing and running

The dev host builds everything and packs one tarball per zkVM. The pod builds nothing: `setup`
downloads the prover and its keys, `prove` runs one proof and records it.

### 1.1 The pod

- **GPU:** 24 GB of VRAM or more.
  - ZisK 1.4.0-alpha needs about 21 GB free on the GPU, whatever the program: its largest proof's
    buffer alone is 20.08 GB, plus 0.7 GB of fixed columns and a cache. On a 20 GB card it stops
    while initializing (Z20).
  - SP1 refuses cards under 20 GB (it rounds the card's memory up to whole GB, adds 4 and needs 24).
  - Both provers carry machine code for sm_80 to sm_120, so any Ampere, Ada or Blackwell card of
    that size works; the V100 and AMD cards don't. The cards run are in section 3.1.
  - Several GPUs: two A40s took 0.55 to 0.56 of one's proof time (Z28, Z32, Z34). On the 2× A40
    hosts so far, direct GPU-to-GPU copies corrupt data, so one process proves only with direct
    access hidden from CUDA; one process per GPU (`--mpi`) works anyway, with more RAM (section
    1.2). Two RTX 5090s on a vast.ai host (session O): `cuda_peer_check.py` passed both ways, and
    one process proved `epoch-32` in 19.4 s of proof time (40.6 s the whole process) and `epoch-72`
    in 33.1 s (54.9 s), with 45 GB of host RAM and 31 of 32 GB of each card (Z51, Z52). The
    process's other 21 s (init, the asm services, shutdown) is paid once by a prover that stays up.
- **Image:** `runpod/base:2.1.0-cuda1290-ubuntu2404`; SP1's logs from sessions C and D show its
  12.9.79 runtime, and the ZisK-only sessions don't record the image. On a host whose driver is
  older than 575, `runpod/base:2.1.0-cuda1281-ubuntu2404` (12.8, driver 570 or newer).
  - Ubuntu 24.04 because our tools need glibc 2.39.
  - `sp1-gpu-server` loads `libcudart.so.12` from the system, 12.8 or newer.
  - ZisK links its own 12.9 runtime, which also runs on a 570 driver.
  - Filter hosts by CUDA 12.9 or newer.
  - **vast.ai** (session N): `vastai/base-image:cuda-12.9.2-cudnn-devel-ubuntu24.04-2026-11-20`
    (Ubuntu 24.04, CUDA 12.9 with `nvcc`; the host's driver is 595.84) worked with the bundle unchanged
    apart from section 1.2's Open MPI stall. Ubuntu 22.04 does not: `aztec-zisk` needs glibc 2.39 and `info` fails
    below it. Reach the pod as `root@<public ip>` on the external port that maps to 22 (vast's
    "Open Ports"; `scp -P`, `rsync -e "ssh -p"`). Set the disk (100 GB) and `/dev/shm` (31 GB there)
    when creating the instance. Ptrace is blocked (no `CAP_SYS_PTRACE`): `strace` works only on a
    command started under it, not on a running process. Session O used the same image. Bandwidth is
    billed on top of the hour ($0.02/GB on session O's host): a `setup` downloads 11.2 GB
    (section 1.2), about $0.22. Session P (same image) had ZisK and both keys installed already.
    An interactive `ssh` to the pod attaches the tmux session `ssh_tmux` through `~/.bashrc`, and
    detaching ends the connection; `touch ~/.no_auto_tmux` turns that off (commands run as
    `ssh host 'cmd'` are not affected).
- **Memory:** the console's RAM figure has not predicted the container's limit (section 3.1).
  `info` prints the real one. Ask for 125 GB or more. Peaks with `--asm`: the honk-epoch program's
  `epoch-72`, 34 to 37 GB; chonk-epoch's `epoch-32-sha256`, 31 to 34 GB (Z19, Z21); its
  `epoch-72-sha256`, 42.6 GB of a 50 GB limit (Z22). The old 1.78 G-step chonk epoch fit only with
  the Rust emulator and `--minimal-memory` (40.5 GB). Two processes under `mpirun`: 59.3 and
  70.5 GB for the two chonk epochs (Z28, Z29). How the peak builds up is in
  `ZISK_MEM_FINDINGS.md`, section 13.
- **CPUs:** the quota, not `nproc`, which shows the host's. ZisK's execute and contributions scale
  with it: 27.8 s on 10.2 CPUs (Z4), 13.6 s on 31.1 (Z9).
- **Disk:** a 100 GB container disk, no volume. ZisK's setup leaves 36 GB; both zkVMs with SP1's
  wrap artifacts, 49 to 51 GB. 50 GB is enough for ZisK alone.
- **Access:** Secure Cloud, TCP port 22 exposed with a public IP, the user's SSH key. RunPod's
  `ssh.runpod.io` proxy can't run commands or copy files.
- **Speed:** the 3090 is GPU-bound and takes 1.9× the 4090's time for the inner proofs (Z5 against
  Z4); the 5090 about 0.8× (per step, Z18 against Z12).

**Choosing a GPU: ZisK proofs per dollar,** for chonk-epoch's `epoch-32-sha256` with `--asm`,
one GPU, at RunPod's prices of 2026-11-22. Sorted by proofs per dollar.

| GPU | VRAM | $/h | SMs, GB/s, W | inner proofs, s | per proof, s | ¢ per proof | proofs per $ | basis |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| RTX A5000 | 24 GB | 0.27 | 64, 768, 230 | 108 | 146 | 1.1 | 91 | estimate; out of capacity |
| RTX 3090 | 24 GB | 0.50 | 82, 936, 350 | 77 | 115 | 1.6 | 63 | measured (Z19); out of capacity |
| RTX PRO 4000 | 24 GB | 0.57 | 70, 672, 140 | about 69 | 107 | 1.7 | 59 | from three in one process (Z39, 23.4 s), against 82 estimated |
| L40 | 48 GB | 0.82 | 142, 864, 300 | 46 | 84 | 1.9 | 52 | estimate |
| RTX 4090 | 24 GB | 0.89 | 128, 1008, 450 | 41 | 79 | 1.9 | 52 | from the honk-epoch runs (Z4, Z5) |
| RTX PRO 4500, PRO 4500 SE | 32 GB | 0.72 | 82, 896, 200 | 63 | 101 | 2.0 | 49 | estimate |
| A40 | 48 GB | 0.59 | 84, 696, 300 | 98 | 136 | 2.2 | 45 | measured (Z21, Z26, Z30) |
| RTX A6000 | 48 GB | 0.69 | 84, 768, 300 | 87 | 125 | 2.4 | 42 | estimate; out of capacity |
| L40S | 48 GB | 1.09 | 142, 864, 350 | 44 | 82 | 2.5 | 41 | estimate |
| RTX 6000 Ada | 48 GB | 1.09 | 142, 960, 300 | 45 | 83 | 2.5 | 40 | estimate |
| RTX 5090 | 32 GB | 1.39 | 170, 1792, 575 | 32 | 70 | 2.7 | 37 | from the honk and old chonk runs (Z12, Z18); out of capacity |
| PRO 6000 MIG 24GB | 24 GB | 0.69 | about 47, 448, — | 104 | 142 | 2.7 | 37 | estimate; a quarter of an RTX PRO 6000, untested under MIG |
| PRO 6000 MIG 48GB | 48 GB | 1.39 | about 94, 896, — | 52 | 90 | 3.5 | 29 | estimate; out of capacity |
| L4 | 24 GB | 0.69 | 58, 300, 72 | 145 | 183 | 3.5 | 28 | estimate |
| RTX PRO 6000, PRO 6000 WK | 96 GB | 2.69, 2.79 | 188, 1792, 600 | 26 | 64 | 4.8, 5.0 | 21, 20 | estimate |
| A100 SXM, A100 PCIe | 80 GB | 2.19, 2.09 | 108, about 2000, 400 and 300 | 64, 69 | 102, 107 | 6.2 | 16 | estimate |
| H100 NVL | 94 GB | 3.19 | 132, 3900, 400 | 42 | 80 | 7.1 | 14 | estimate; out of capacity |
| H100 PCIe | 80 GB | 2.89 | 114, 2000, 350 | 55 | 93 | 7.4 | 14 | estimate; out of capacity |
| H200 NVL | 143 GB | 3.79 | 132, 4800, 600 | 39 | 77 | 8.2 | 12 | estimate; out of capacity |
| H100 SXM | 80 GB | 4.39 | 132, 3350, 700 | 37 | 75 | 9.2 | 11 | estimate |
| H200 SXM | 141 GB | 5.29 | 132, 4800, 700 | 36 | 74 | 10.9 | 9 | estimate |
| B200 | 180 GB | 7.99 | 148, 8000, 1000 | 33 | 71 | 15.7 | 6 | estimate |
| B300 | 288 GB | 8.99 | 160, 8000, 1100 | 30 | 68 | 17.1 | 6 | estimate; out of capacity |

- **The estimate:** inner proofs ≈ 13,650 / memory bandwidth (GB/s) + 8,690 / (SMs × sustained
  GHz). It is fitted to the 3090 and the 4090.
  - It gives the A40 93.5 s, against 97.7 measured, with the 1.4 GHz its 300 W cap allows. It
    gives the 5090 28.8 s, against about 32 from its runs.
  - The sustained clock of each other card is a guess from its power cap. Take the estimates as
    ±25%.
  - For the large datacenter cards (A100 to B300) the estimate assumes the prover keeps 108 to 160
    SMs busy, which no run has shown.
- **Per proof** adds 38 s to the inner proofs: init, the emulator services, execution,
  contributions, aggregation and the wrap (34 to 43 s on the 3090 and A40 pods; CPU-bound, so it
  varies with the host). The 72-tx epoch takes about 1.7× as long.
- **Not counted:** each pod's setup (about 200 s) and idle time. A session of a few proofs costs
  mostly that, which favours a cheap hourly price.
- **Too small for ZisK** (needs about 21 GB free on the GPU): RTX 4000 Ada and RTX A4500 (20 GB,
  Z20), RTX A4000 and RTX 2000 Ada (16 GB). The 24 GB cards fit, the 3090 with 23.3 GB free; the
  L4 and the 24 GB MIG slice are untested.
- **Two GPUs in one process** prove in about 0.56 of one's time for twice the price: about 10%
  fewer proofs per dollar, for the speed.
- **Three in one process** (3× RTX PRO 4000, Z39 and Z40): inner proofs in 0.34 of one card's time,
  but the rest of a proof does not shrink. The 32-tx epoch took 73 s a prover process ($1.71/h,
  3.5 ¢), against about 107 s and 1.7 ¢ on one card: twice the cost per proof, for the speed.
- **Choosing on 2026-11-22:** the RTX PRO 4000 (measured since, 1.7 ¢), L40, RTX 4090 and RTX
  PRO 4500 all come to about 2 ¢ a proof. The 4090 and the L40 are the fastest of them, about 80 s a proof. The A40 is close
  behind (2.2 ¢) but slower (136 s). Host memory varies by host: pick one with 40 GB or more for
  the 32-tx epoch, 50 GB for the 72-tx.

### 1.2 ZisK

On the dev host:

```
aztec-rs/scripts/zisk_runpod_prepare.sh --job epoch-72 --program honk-epoch --honk-epoch aztec-rs/corpus/epoch-72
aztec-rs/scripts/zisk_runpod_prepare.sh -o aztec-rs/target/zisk-runpod-chonk \
  --job epoch-32 --program chonk-epoch --chonk-epoch aztec-rs/corpus/epoch-32-sha256
```

- A job is `--job <name> --program <program>` and the options of that program's input builder (the
  script has no default job and knows no program). Several jobs, of one or more programs, go in one
  bundle.
- It builds `aztec-zisk` and each program's ELF with `zisk.sh` (DMA, fat LTO; `--thin-lto` for
  thin), makes each job's input file with its input builder (`input_builder.sh`), executes each job
  once (public output against a native run; steps into `BUILD_INFO`), and writes the input file the
  pod proves as it is.
- It runs ZisK's `program-setup`, the build `--asm` starts with, and fails if the ELF's initialised
  data is over 2^22 words (32 MiB). The emulator's four binaries go into the bundle's `asm-cache/`,
  so the pod skips that build (`ROM_SETUP`).
- It writes `aztec-rs/target/zisk-runpod.tar.gz` (about 180 MB; `-o <dir>` names the directory and
  the tarball). Everything slow runs at the same time, and a run is incremental: a job's input,
  expected output, steps and public output are kept in `target/zisk-work/job-cache/<key>` and an
  ELF's emulator binaries in `target/zisk-work/asm-cache-by-elf/<key>`, so a job or ELF seen before
  costs nothing, and adding a job to a bundle only makes and executes that job. `--no-cache` makes
  everything again. Measured on the dev host with the three jobs of session N and the chonk-epoch
  `epoch-72-sha256` added: 160 s cold (the three emulator setups in parallel, the longest 2.5
  min), then 61 s for the bundle with `epoch-72` added (49 s its input and execution, 10 s
  compression with `pigz`). A stale guest adds its build (about 4 minutes), which overlaps the
  builders' build.
- It needs the job's raw input (for an epoch, `corpus/<epoch>` from `gen_epoch_fixture.sh`; `-c`
  for a chonk-epoch fixture) and `libgmp-dev`.
- It writes each ELF's VK file, `elf/<guest>.vk.json` (`aztec-zisk vkey -o`): the program key and
  the release's final aggregation key, as ZisK's verifier takes them. VK files are cached in
  `target/zisk-work/vk-cache-by-elf/`. It also copies `epoch_prove.sh`, which the pod network's
  prover agent calls for every epoch (`POD_NETWORK_RUNBOOK.md`; "Proving the network's epochs"
  below). A bundle for the network needs a chonk-epoch job, so that the fat-LTO ELF and its VK are
  in it: one chonk-epoch job took 388 s on the dev host, including a stale ELF's rebuild.

On the pod:

```
tar xzf zisk-runpod.tar.gz && cd zisk-runpod
./zisk_runpod.sh info
./zisk_runpod.sh setup        # can be run again after an interruption
./zisk_runpod.sh prove --job epoch-72 --pilfflonk -v --asm --unlock-mapped-memory
```

- **`setup`** installs the apt packages while the bundle's `ziskup.sh` downloads ZisK's release,
  proving key and SNARK key at the same time, unpacking each as it arrives. It then writes the
  segment circuits' const trees. It skips ZisK's Rust toolchain, which only guest builds need, and
  `check-setup --snark` (73 s).
  - Session I's `setup` took 229 s, 214 s of it the proving key; session H's took 537 s through
    ZisK's `ziskup`.
  - Without `check-setup --snark`, the first proof on a pod writes the aggregation circuits' GPU
    const files itself: `REGENERATING_VADCOP_CONST_POLS` in its initialization, 60 files and
    6.2 GB in `~/.zisk/provingKey`, 18 s on an A40. That run's init and wall time include it;
    ZisK's proof time does not. Later proofs on the pod reuse the files.
  - **`setup --poseidon1`** also installs ZisK's Poseidon1 keys, beside the blake3 ones: the
    proving key (4.9 GB) and the SNARK key (2.1 GB) of that hash, in `~/.zisk/provingKey-poseidon1`
    and `~/.zisk/provingKeySnark-poseidon1`, with their const trees. Use it when the plan involves
    work with another hash than blake3. Nothing changes for the blake3 proofs: the default keys stay
    in `provingKey/` and `provingKeySnark/`, and a proof uses them unless asked otherwise.
    `./zisk_runpod.sh prove --poseidon1 ...` proves with the Poseidon1 keys (it fails with "run
    setup --poseidon1" if they are missing); the same selection by hand is
    `--proving-key ~/.zisk/provingKey-poseidon1 --proving-key-snark ~/.zisk/provingKeySnark-poseidon1`.
    With a Poseidon key ZisK also accepts `--plonk`, which a blake3 key does not. `info` lists
    both key sets. ZisK 1.4.0-alpha publishes no Poseidon2 keys (the bucket's `-poseidon2` names
    return 404): its non-default hash is Poseidon1. The guests' recursion proofs and L1's verifier
    are for blake3.
- **Every proof:** `--pilfflonk --asm --unlock-mapped-memory`. Without `-u` the emulator's mappings
  are locked, which the pods' 8 MB `ulimit -l` refuses.
- **Several GPUs.** One process with several GPUs merges the GPUs' lookup counts with direct
  GPU-to-GPU copies whenever CUDA reports them supported. On both 2× A40 hosts so far those copies
  corrupt every byte though CUDA reports them fine, and the proof then fails in the final
  aggregation (Z23 to Z25, Z31). `MULTI_GPU_FIX.md` has the diagnosis. Two ways round it:
  - **One process, direct access hidden** (Z32, Z34), the default from `7cf3ba7550`: with several
    GPUs and no `--mpi`, `prove` preloads the bundle's `lib/cuda_peer_shim.so`, which hides direct
    access from the prover, and logs "peer access: hidden". The copies then go through host
    memory. Same speed as `--mpi`, about 20 GB less RAM: 39.6 and 52.1 GB for the two chonk
    epochs. Older bundles need it preloaded by hand, as session L did: put
    `env LD_PRELOAD=<a newer bundle's lib/cuda_peer_shim.so> CUDA_SHIM_NO_P2P=1` before the prove
    command.
  - **`--mpi <number of GPUs>`** (Z28, Z29): a prover process per GPU under `mpirun`, each with a
    share of the CPUs. No peer copies, but each process runs the whole emulation and keeps its own
    trace streams: 59.3 and 70.5 GB. Bundles from before `26e88b2808` lack it.
  - To see whether a host's direct copies work, run the bundle's `cuda_peer_check.py` (seconds).
  - Session M's host (3× RTX PRO 4000) copies correctly, and one process proved there with direct
    access on (Z38), as fast as with it hidden (Z36, Z39): the fault is the A40 hosts', and hiding
    direct access costs nothing.
- **Slow host memory (transparent huge pages).** On session M's host the prover's host buffers,
  which it marks for huge pages, faulted in at about 0.3 GB/s: 61 to 110 s per proof after init,
  before the asm services, with the container's CPU almost all in the kernel (Z36 to Z38). The
  host's THP `defrag` is `madvise` and its memory fragmented, so each 2 MB fault compacts memory.
  With THP disabled for the run (`prctl(PR_SET_THP_DISABLE)`, which the prover inherits) it took
  6 s, and no stage got slower (Z39, Z40). To spot it: more than about 10 s between "GPU witness
  airs" and `WARMING_UP_PROOFMAN` in the log, or `system` above `user` in the run's `wall` line.
  - **The default from `12f7d887a3`:** `prove` disables THP for the prover and logs
    "transparent huge pages: disabled"; `--thp` keeps them. `info` prints the host's THP settings.
  - Older bundles: put
    `perl -e 'syscall(157, 41, 1, 0, 0, 0) == 0 or die "prctl: $!\n"; exec @ARGV' --` before
    `./zisk_runpod.sh prove` (session M did the same through python).
- **Open MPI start-up stall (vast.ai).** Every `cargo-zisk` start (each `prove`, and the const-tree
  step of `setup`, 250 s twice) sat for 241 s at 0% CPU, GPU and disk before
  `INITIALIZING_PROOFMAN` on session N (Z41 to Z44). Open MPI loads hwloc's OpenGL plugin, which
  probes X displays on TCP ports 6000 and up; vast's proxy (`caddy`) listens on 6006, accepts the
  connection and never answers the X11 handshake. A bare `MPI_Init` took 0.47 s with
  `HWLOC_COMPONENTS=-gl` and stalled without it. `zisk_runpod.sh` exports it since `e43ad32c59`
  (wall 379, 389, 272 and 269 s became 107, 120, 32 and 28 s; ZisK's proof times did not move,
  Z45 to Z48). Older bundles: `export HWLOC_COMPONENTS=-gl` before `./zisk_runpod.sh`. To spot it:
  more than about 60 s between the run's first log line and `INITIALIZING_PROOFMAN`, with the
  prover's launcher (`cargo-zisk`, one thread) blocked reading a pipe from its child `orted`.
- **Reading the proving key is not a bottleneck.** On session N (3.5 GB/s shared disk) a run read
  12 to 17 GB in 8 to 14 s at up to 1.9 GB/s, only while loading a key for the first time on the
  pod, inside `INITIALIZING_PROOFMAN` (38.8 s in Z41 with 12.4 GB read, 21.5 s in Z42); later runs
  read 0.1 GB. During the proof the disk is idle.
- **`setup`'s downloads (session O, 206 s).** The release took 13 s, the SNARK key 128 s and the
  proving key 194 s (the two keys at the same time, 11.2 GB compressed in all: 4.67 and 6.54 GB),
  then the const trees 11 s, which need the proving key, the last to finish, so they cannot start
  earlier. The network ran at 64 to 73 MB/s, 5% of the link, with each unpacking `gzip` at 85 to 90%
  of a core. A manual test with `igzip -dc` (Ubuntu's `isal` package) in place of `gzip` in the same
  pipeline took 172 s and 124 s, MD5s checked: 22 s and 4 s less. Each stream still ran at about
  38 MB/s, so the unpacking is not the limit; whether it is a cap per connection or the pod's disk
  writes (145 MB/s in all) was not isolated. A `pigz -dc` run was stopped when bandwidth turned out
  to be billed ($0.02/GB; the pod's counter showed 29.5 GB received, about 17 GB of it these tests by my estimate). `ziskup.sh` was
  not changed. What would remove the time and the $0.22 is not downloading: keys on a persistent
  volume or in the image (not tried). The first `prove` on the pod then spends 31.5 s in init (Z49:
  13.8 s writing the const files and the rest loading the key); the other runs 7.5 s.
- **GPU use of a two-card run.** `epoch-72` kept the two 5090s at 35% and 41% on average, under 5%
  in 58% and 43% of the samples (Z52): the execute, contributions and wrap stages, 11 of the 33 s of
  proof time, run one after another around the inner proofs. Not investigated.
- **Poseidon1 keys and the wrap.** `prove --pilfflonk --poseidon1` works (Z42, Z46: 103 s of proof
  time against 88.5 s with the blake3 keys, same `epoch-32`). `--plonk` needs a SNARK key set up for
  PLONK (`setup-snark --final-snark plonk`, Poseidon keys only), and `setup --poseidon1` installs
  only the pilfflonk one (`ziskup.sh` downloads the `pilfflonk` archives; no `final.zkey`), so it is
  not possible on a pod with the release's keys. Not tried. The verifier guests (`pilfflonk-verifier`,
  `zisk-final-verifier`) were proved with `--aggregate --poseidon1` and have no wrap; their step
  count is on the `Proof generated in <t>s, steps: <n>` line, which the check reads since
  `e43ad32c59` (before it printed `steps: none, DIFFER` for them).
- **A prover that stays up (`serve`; session P).**
  - `./zisk_runpod.sh serve -v` starts ZisK's coordinator and one worker on every GPU
    (`--gpus-per-worker <n>` for one per n GPUs). The workers get `prove`'s THP and peer-access
    fixes. It waits until they have loaded the keys, then sets up the bundle's ELFs.
  - `./zisk_runpod.sh prove --remote --job epoch-72 --pilfflonk` then proves on the workers
    without starting a prover, which saves 11 to 18 s a proof (45 s on a pod's first).
  - The proof is `proof.bin` in the run's directory
    (`~/work/runs/zisk-<job>-remote-<start time>`), so reruns don't overwrite it. It is verified
    with `cargo-zisk verify`. The run directory and samples are otherwise as for `prove`.
  - Prover options (`-v`, `--poseidon1`, `--minimal-memory`, `--thp`) go to `serve`. `prove
    --remote` takes only `--aggregate [--minimal]` or `--pilfflonk`.
  - `status` shows the processes and the workers' states, and `stop` stops them. Logs are in
    `~/work/serve`.
  - `ZISK_PRODUCTION_SETUP.md` has the design and what to measure.
  - Session P, one RTX 5090 D (Z53 to Z58): the worker had loaded the keys and connected 32 s after
    `serve` started, and the ELF was set up 3 s later. Each `prove --remote` then had no init and no
    asm services, so its wall time was its proof time plus about 1 s, and a run started 1 to 2 s after
    the previous one ended. `epoch-32` took 32.5 s of proof time. `epoch-72` took 52.6 s, then 51.8,
    52.9, 53.9 and 54.1 s in four runs one after another (the proof time rose by 2.3 s, 4%, over the
    four), against 33.1 s on two 5090s (Z52). The worker started once and was never restarted; no
    out-of-memory kills. The container's peak memory rose from 47.0 to 48.7 GB over those four runs
    (limit 137 GB); four runs cannot tell a leak from noise.
  - The client's `cargo-zisk verify` did not run on any of them: it needs the pilfflonk JS verifier
    (`bin/verify.js`, `package.json`) and looked for it under a build-time cargo path that does not
    exist on the pod, "set `PILFFLONK_JS` to a copy of pilfflonk/js". The proofs were not verified
    on the pod; `prove --remote` still checks the steps against `BUILD_INFO`. Not fixed.
  - The five `epoch-72` proofs (`proof.bin`, 520,782 B each, the size of `prove`'s) all have
    different sha256 for the same program and input. Not investigated.
  - The requests were sent one after another, by a loop in `main`. A second request while one is
    running was not tried. `prove --remote -v` is refused ("takes no -v"): `-v` goes to `serve`.
  - To follow: `tail -f ~/work/serve/coordinator.log` and `worker-0.log`, or the newest
    `~/work/runs/zisk-<job>-remote-*/log`, each through `grep --line-buffered -v DEBUG`.
- **Proving the network's epochs (`epoch_prove.sh`; run in session Q, section 3.4).** The pod network's
  agent (`POD_NETWORK_RUNBOOK.md`) knows only this script, at `~/zisk-runpod/epoch_prove.sh`:
  - `epoch_prove.sh prove <input> <out dir>` proves on `serve`'s workers. It first aborts every
    earlier call still running, then runs `cargo-zisk remote prove --pilfflonk`,
    `cargo-zisk-dev export-solidity-calldata` and `aztec-zisk verify` against the ELF's VK file. It
    writes `proof` (the 6,752 bytes L1's verifier takes) and `digest`, and prints `steps=<n>`; each
    step's duration goes to stderr. It never runs `remote setup`: `serve` set the bundle's ELF up,
    and a prove of another ELF fails.
  - `aztec-zisk verify` replaces `cargo-zisk verify`, which can't run on a pod (above): it
    verifies the L1 encoding natively, in 9 ms on the dev host for `l1-contracts/test/fixtures/
    zisk_epoch_pilfflonk.json`. `export-solidity-calldata` should take under 1 s; not measured yet.
  - `EPOCH_REAL_PROOFS=0` runs the input in `ziskemu` instead and writes a fake proof. That needs
    neither `serve` nor a GPU: `prove inputs/epoch-32.input.bin` took 26 s on the dev host, 139.9 M
    steps.
  - `epoch_prove.sh abort` sends SIGINT to every running call's process group, which makes
    `cargo-zisk remote prove` cancel its job at the coordinator and wait until it has ended. SIGTERM
    and SIGKILL would leave the job on the GPU. The script never touches `/dev/shm`: the workers
    keep their segments for their whole life.
  - `epoch_prove.sh check` checks the ELF, the VK, the tools, the coordinator and that every worker
    is ready (state 1); `pod_b.sh start` runs it.
  - RunPod's nginx listens on 0.0.0.0:8081 of a pod, so pod B's broker port is 18081 (`POD_B_BROKER_PORT`;
    `POD_NETWORK_RUNBOOK.md`), not pod A's 8081.
  - To try it by hand after `serve`: `./epoch_prove.sh check && ./epoch_prove.sh prove
    inputs/epoch-32.input.bin ~/work/epoch-32-out`. The digest must be `0x242d29d9...8dcf`.
  - Session Q measured the three steps together: `epoch_prove.sh` took 0.4 to 0.5 s more than the
    coordinator's duration for the job (section 3.4). Not yet measured: an abort during a proof (the
    worker back to idle in `zisk_runpod.sh status`, the job cancelled in the coordinator's log),
    which the network's agent did not trigger in that run, and `/dev/shm` over several aborts.
- **`--minimal-memory` only as a retry** after an out-of-memory kill. It does not lower `--asm`'s
  peak (`ZISK_MEM_FINDINGS.md`, section 4.3).
- **If `--asm` fails in `ROM_SETUP`,** prove once without `--asm` and report it as a Rust-emulator
  run.
- **No `execute` on the pod:** prepare already checked the job, and `prove` compares the steps.
- **After a killed `--asm` run,** remove the emulator's shared memory, which stays charged to the
  container: `rm -f /dev/shm/ZISK_* /dev/shm/sem.ZISK_*`.
- The proof is `proof/` in the run's directory, `~/work/runs/zisk-<job>-<start time>/proof/`
  (520,782 bytes), one per run. Bundles from before `a6ba35cf51` wrote it to
  `~/work/zisk-<job>/proof/`, which each run of the job overwrote.

### 1.3 SP1

On the dev host:

```
aztec-rs/scripts/sp1_runpod_prepare.sh --job epoch-72 --program honk-epoch --honk-epoch aztec-rs/corpus/epoch-72
```

Jobs are as for ZisK. It builds `aztec-sp1` with the `cuda` feature and every guest, makes each
job's input file, executes it for `BUILD_INFO`'s cycles, and writes
`aztec-rs/target/sp1-runpod.tar.gz`. SP1 has no chonk-epoch program.

On the pod:

```
tar xzf sp1-runpod.tar.gz && cd sp1-runpod
./sp1_runpod.sh info
./sp1_runpod.sh setup --no-circuits
./sp1_runpod.sh prove --job epoch-72 --mode compressed -o ~/work/sp1-epoch-72-compressed.proof -vv
```

- **Compressed proofs only, for now.** The PLONK wrap is gnark on the CPU (553 of the 805 s run),
  and Groth16's is too. `setup` without `--no-circuits` downloads their artifacts (8.5 GB, 317 s).
  `--no-circuits` has not been tried on a pod yet; if a compressed proof fails over a missing
  artifact, run `setup` without it.
- **`-o` only for compressed and wrapped proofs:** a core proof is 438 MB and saves at 0.5 MB/s.
- **To stop a run,** kill `aztec-sp1`, then `sp1-gpu-server` (it outlives the tool and holds the
  output pipe), then `rm -f /tmp/sp1-cuda-0.sock`.
- `/tmp` must allow executables (SP1's executor runs its runner from there); `info` checks it.

### 1.4 What a run leaves

- `~/work/runs/<zkvm>-<epoch>-<start time>/` holds `log`, `log.timed` (each line stamped to the
  second; ZisK's own stage lines carry milliseconds), and the samples:

  | file | every | contents |
  | --- | --- | --- |
  | `gpu.csv` | about 0.55 s | utilization, memory, clocks, power, temperature, throttle reasons |
  | `mem.csv` | 0.5 s | container memory with the page cache; anonymous and shared; shared alone (from 2026-11-22) |
  | `cpu.csv` | 0.5 s | container CPU time (all, user, system), throttled periods |
  | `disk.csv` | 2 s | disk used on `$HOME`; block I/O bytes (0 on sessions A to H) |
  | `shm.csv` | 2 s | `/dev/shm` in all, ZisK's minimal trace and memory-operations streams, SP1's files (from 2026-11-22) |
  | `pidstat.log` | 5 s | each process's CPU, memory and disk I/O |

  Also `before.txt` and `after.txt`: the machine's state before and after the run.
- The end of `log` sums it up: `prove:`, `prover process:`, `wall`, `container peak memory`,
  `/dev/shm peaks`, `GPU: peak memory`, `exit status`, `out-of-memory kills`, and `steps:` or
  `cycles:` against `BUILD_INFO`'s.
- `runpod_stages.sh <run dir> <regex>` prints a row per stage. For ZisK:
  `'INFO: >>> (INITIALIZING_PROOFMAN|ROM_SETUP|STARTING_ASM_MICROSERVICES|EXECUTE|CALCULATING_CONTRIBUTIONS|GENERATING_INNER_PROOFS|GENERATING_WRAPPER_SNARK_PROOF)'`.

## 2. Session template

The pod costs money while it waits. **Queue the next run before analyzing the last one, and say
plainly when nothing is queued, so the user can stop the pod.**

**1. The user creates the pod** (section 1.1) and hands over `root@<public ip>` and the external
port that maps to 22 (the console's "TCP port mappings"), with the price per hour.

**2. The assistant prepares and copies.**
- Check the dev host's free disk (`df -h /`); at 0 bytes free, `scp` and the logs fail.
- `ssh -p <port> root@<ip> 'echo hi; hostname'` (adds the host key).
- Run the prepare scripts (or reuse a tarball whose `BUILD_INFO` commit is the one wanted), then
  `scp -P <port> aztec-rs/target/{zisk,sp1}-runpod.tar.gz root@<ip>:/root/` and unpack.
- Install tmux first: `apt-get update -qq && apt-get install -y -qq --no-install-recommends tmux`.

**3. Two tmux sessions,** so the user can follow:
- **`main`**, where every command that changes the pod runs (`tmux send-keys`). Create the session
  before any `tmux set -g`, which fails with no server running:

  ```
  ssh -p <port> root@<ip> 'mkdir -p ~/work && tmux new-session -d -s main -x 200 -y 50 -c /root \
    && tmux set -g history-limit 100000 && tmux pipe-pane -o -t main "cat >> ~/work/tmux-main.log"'
  ```

  **Never `clear` it, and never send a run's output to `/dev/null`:** the user scrolls back through
  it. Print a separator line between runs instead.
- **`logs`**, the newest run's log and the GPU, scrollable:

  ```
  ssh -p <port> root@<ip> 'tmux set -g mouse on; tmux new-session -d -s logs -x 200 -y 50 \
    "watch -t -n 2 /root/zisk-runpod/runpod_watchlog.sh" \
    && tmux split-window -v -t logs -l 8 "nvidia-smi --query-gpu=timestamp,utilization.gpu,memory.used,power.draw,temperature.gpu,clocks.sm --format=csv -l 1"'
  ```

- **The user attaches** with `ssh -p <port> -t root@<ip> tmux attach -r -t main` (read-only) and
  `ssh -p <port> -t root@<ip> tmux attach -t logs`. `Ctrl-b d` detaches; `Ctrl-c` in `main` kills
  the run.
- The assistant's read-only checks (`tail`, `nvidia-smi`, `grep` of a log) are plain `ssh` calls.

**4. First checks, in `main`.**
- `./zisk_runpod.sh info` (or `sp1_runpod.sh info`): the real memory limit, CPU quota, `/dev/shm`
  and disk. If the memory limit is under what the run needs (section 1.1), the user recreates the
  pod before anything else.
- `setup` for each zkVM (`zisk_runpod.sh setup --poseidon1` when the plan involves Poseidon work);
  the two can run at once. The user may have started it already: check
  `ps -eo cmd | grep '[s]etup'` and `~/work/runs/*setup*` first.

**5. The runs.** Put the queue in a file, copy it, `cat` it in `main` and run it there:

```
set -o pipefail
cd ~/zisk-runpod
echo "=== zisk epoch-72 --asm $(date +%T)"
./zisk_runpod.sh prove --job epoch-72 --pilfflonk -v --asm --unlock-mapped-memory 2>&1 \
  | grep --line-buffered -E 'INFO: (>>>|<<<) |^(prove|prover process|wall|steps|container|GPU|exit|public|out-of-memory|whole run)'
echo "--- end of zisk epoch-72"
cd ~/sp1-runpod
echo "=== sp1 epoch-72 compressed $(date +%T)"
./sp1_runpod.sh prove --job epoch-72 --mode compressed -o ~/work/sp1-epoch-72-compressed.proof -vv 2>&1 \
  | grep --line-buffered -v DEBUG
echo "--- end of sp1 epoch-72"
```

- One ZisK run and one SP1 run per program and epoch; a retry only after a failure (section 1).
- Watch for the `--- end of` markers in `~/work/tmux-main.log`; they print even when a tool aborts.
- Log lines carry colour codes: filter with `grep -v DEBUG`, not `' DEBUG '`, and don't filter on
  words like `proof` or `shard`, which match every DEBUG line.
- Never `pkill -f` over ssh: the pattern matches the ssh command's own shell. Kill by pid, or match
  with brackets (`[s]p1-gpu-server`) in a call of its own.
- Compare each run's `steps:` or `cycles:` line with `BUILD_INFO`'s. When a run fails, read the end
  of its `log` (`panicked at`, `error`): `main` may only show "proving failed".

**6. Pull the results after every run,** not at the end:

```
L=aztec-rs/runpod-logs/<date>-<gpu>
rsync -az -e "ssh -p <port>" root@<ip>:work/runs/ $L/runs/
rsync -az -e "ssh -p <port>" root@<ip>:work/tmux-main.log $L/
rsync -az -e "ssh -p <port>" root@<ip>:work/sp1-epoch-72-compressed.proof $L/proofs/
```

The ZisK proofs come with `work/runs/`: each run directory's `proof/`, or `proof.bin` for
`prove --remote`. Compare the proofs' sha256 with the pod's, then add each run to section 3.

**7. End the session.** The container disk is wiped when the pod stops. Once every run directory,
`tmux-main.log` and proof is downloaded and checked, say that nothing is queued; the user
terminates the pod.

## 3. Results

Times are UTC. A session's logs and proofs are in the directory of `aztec-rs/runpod-logs/`
(gitignored) that its "logs" column names.

### 3.1 Sessions

"start" is when `setup` began. The CPU quota and memory limit are the container's (cgroup version
in brackets).

| session | start | logs | GPU | CPU | CPU quota | memory limit | `/dev/shm` | disk | bundle | setup | $/h |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| A | 2026-11-21 15:25 | `2026-11-21-rtx4090` | RTX 4090, 24 GB | EPYC 7532 | 10.2 | 100 GB (v1) | 47 GB | 200 GB | ZisK, not recorded (after `8a2b799be4`); honk-epoch, `epoch-32` and `epoch-72`, with and without DMA | ZisK 451 s | — |
| B | 2026-11-21 16:14 | `2026-11-21-rtx3090` | RTX 3090, 24 GB | EPYC 7763 | 31.1 | 125 GB (v2) | 58 GB | 50 GB | ZisK `ac4faaed91`; honk-epoch `epoch-72` | ZisK 538 s | — |
| C | 2026-11-21 16:46 | `2026-11-21-rtx4090-sp1` | RTX 4090, 24 GB | EPYC 7452 | 17.9 | 167 GB (v2) | 78 GB | 100 GB | SP1 `8257f863a8`; honk-epoch `epoch-72` | SP1 120 s (105 s of it the PLONK artifacts) | — |
| D | 2026-11-21 19:24 | `2026-11-21-rtx3090-v2` | RTX 3090, 24 GB | EPYC 7C13 | 31.1 | 125 GB (v1) | 58 GB | 100 GB | ZisK and SP1 `43c94bb476`; honk-epoch `epoch-72` | ZisK 380 s, SP1 336 s (317 s of it the wrap artifacts), at the same time | — |
| E | 2026-11-21 21:05 | `2026-11-21-rtx4090-asm` | RTX 4090, 24 GB | EPYC 7452 | 13.6 | 125 GB (v2) | 58 GB | 100 GB | ZisK `3ace3b41cb`; honk-epoch `epoch-72` | ZisK 422 s | — |
| F | 2026-11-21 22:25 | `2026-11-21-rtx4090-31gb-chonk` | RTX 4090, 24 GB | EPYC 7642 | 10.2 | 31 GB (v2) | 14 GB | 50 GB | ZisK `98014ecc5d` with 6 uncommitted files; chonk-epoch `epoch-72` | ZisK 638 s | — |
| G | 2026-11-21 22:33 | `2026-11-21-rtx5090-92gb-chonk` | RTX 5090, 32 GB | Ryzen 9 9950X | 13.6 | 92 GB (v1) | 43 GB | 60 GB | F's bundle | ZisK 199 s | — |
| H | 2026-11-22 17:38 | `2026-11-22-rtx3090-chonk32` | RTX 3090, 24 GB | EPYC 7H12 | 31.1 | 125 GB (v1) | 58 GB | 60 GB | ZisK `c91807fb7c`; chonk-epoch `epoch-32-sha256` (SHA-256 transcripts) | ZisK 537 s | 0.508 |
| I | 2026-11-22 18:25 | `2026-11-22-rtxa4500-chonk32` | RTX A4500, 20 GB | EPYC 7352 | 11.2 | 62 GB (v1) | 29 GB | 60 GB | ZisK `550bddfc07`; chonk-epoch `epoch-32-sha256` (SHA-256 transcripts) | ZisK 229 s (`ziskup.sh`) | 0.26 |
| J | 2026-11-22 18:46 | `2026-11-22-a40-chonk32-72` | A40, 46 GB | Xeon Gold 6342 | 7.7 | 50 GB (v2) | 24 GB | 60 GB | ZisK `3609ad275e`; chonk-epoch `epoch-32-sha256` and `epoch-72-sha256` (SHA-256 transcripts) | ZisK 201 s (`ziskup.sh`) | 0.60 |
| K | 2026-11-22 19:12 | `2026-11-22-2xa40-chonk32-72` | 2× A40, 46 GB each | Xeon Gold 6342 | 16.1 | 100 GB (v2) | 47 GB | 60 GB | J's bundle | ZisK 196 s (`ziskup.sh`) | 1.20 |
| L | 2026-11-22 20:21 | `2026-11-22-2xa40-multigpu` | 2× A40, 46 GB each | Xeon Gold 6342 | 16.1 | 100 GB (v1) | 47 GB | 60 GB | J's bundle; the kit of `MULTI_GPU_FIX.md` | ZisK 202 s (`ziskup.sh`) | — |
| M | 2026-11-22 21:02 | `2026-11-22-3xrtxpro4000-chonk32-72` | 3× RTX PRO 4000 Blackwell, 24 GB each | EPYC 7352 | 30.6 | 93 GB (v2) | 43 GB | 60 GB | ZisK `7cf3ba7550`; chonk-epoch `epoch-32-sha256` and `epoch-72-sha256` (SHA-256 transcripts) | ZisK 171 s (`ziskup.sh`) | 1.71 (3 × 0.57, the list price) |
| N | 2026-11-23 16:42 | `2026-11-23-rtx3090-vast-fflonk-poseidon1` | RTX 3090, 24 GB (vast.ai, driver 595.84, CUDA 12.9) | Ryzen 9 5950X | 15.4 | 91.6 GB (v2) | 31 GB | 100 GB | ZisK `6ad34cc247` with 1 uncommitted file, fat LTO; chonk-epoch `epoch-32`, `pilfflonk-verifier` and `zisk-final-verifier`; `setup --poseidon1` | ZisK 938 s (`zisk_runpod.sh setup`; 437 s for the release and default keys, 501 s in all with ziskup's second call; 250 s and 251 s of it the Open MPI stall, section 1.2) | — |
| O | 2026-11-23 18:13 | `2026-11-23-2x5090-vast-fflonk` | 2× RTX 5090, 32 GB each (vast.ai, driver 595.99.02, CUDA 12.9) | Xeon Gold 6530 | 30.7 | 259.5 GB (v2) | 62 GB | 100 GB | `zisk-runpod-fflonk-72`: ZisK `f9586cc954`, clean tree, fat LTO; chonk-epoch `epoch-32` and `epoch-72`, `pilfflonk-verifier` and `zisk-final-verifier`; blake3 keys only | ZisK 206 s (`zisk_runpod.sh setup`: 13 s the release, 128 s the SNARK key, 194 s the proving key, 11 s the const trees) | — |
| P | 2026-11-23 19:09 | `2026-11-23-5090d-vast-serve` | RTX 5090 D, 32 GB (vast.ai, driver 595.99.02, CUDA 12.9) | Threadripper PRO 9995WX | 92.2 | 137.0 GB (v2) | 47 GB | 985 GB (the host's; 561 GB free) | `zisk-runpod-serve`: ZisK `a6ba35cf51`, clean tree, fat LTO; chonk-epoch `epoch-32` and `epoch-72`; blake3 keys; `serve` and `prove --remote --pilfflonk` | 84 s (apt packages and const trees 7 s; ZisK and both keys were in the image) | — |
| Q | 2026-11-24 20:26 | `2026-11-24-rtx3090-pod-network` | RTX 3090, 24 GB (RunPod, driver 595.112.07) | EPYC 7H12 | 31.1 | 125 GB (v1) | 58 GB | 60 GB | pod B of the pod network (section 3.4): `zisk-runpod` from `9a842494cd`, clean tree, fat LTO (chonk-epoch ELF, job `epoch-32` only for its steps); node bundle from the same commit (labs `24e75ba76e`); blake3 keys; `serve` and the network's agent | ZisK 216 s (`zisk_runpod.sh setup`: 57 s the release, 115 s the SNARK key, 200 s the proving key, 14 s the const trees); `serve` ready 82 s after it started | — |
| R | 2026-11-26 11:04 | `2026-11-26-5090-vast-pod-network` | RTX 5090, 32 GB (vast.ai, driver 615.78.08) | EPYC 7532 | 30.7 | 1032.8 GB (v2) | 250 GB | 100 GB | `zisk-runpod` from `9a842494cd`, clean tree, fat LTO (chonk-epoch ELF, job `epoch-32` only for its steps), as session Q's; node bundle; blake3 keys; `serve`, the network's agent and pod A, all on this one machine | ZisK 171 s (`zisk_runpod.sh setup`: 12 s the release, 71 s the SNARK key, 154 s the proving key, 16 s the const trees); `serve` ready 103 s after it started | — |
| **session** | **start** | **logs** | **GPU** | **CPU** | **CPU quota** | **memory limit** | **`/dev/shm`** | **disk** | **bundle** | **setup** | **$/h** |

### 3.2 ZisK

Every run proves with `--gpu --pilfflonk -v`; "asm" adds `--asm --unlock-mapped-memory`, "min-mem"
`--minimal-memory`. Times in seconds; "—" is a stage the run did not reach or skip.

| # | start | session | program, epoch | steps | AIR instances | emulator, flags | init | asm services | execute (emulation) | contributions | inner proofs | wrap | proof time | wall | peak RAM / VRAM | GPU use / idle | result |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Z1 | 2026-11-21 15:34 | A | honk, `epoch-32`, no DMA | 77.1 M | 34 | Rust | 13.5 | — | 8.1 (7.7) | 3.4 | 11.7 | 3.4 | 27.1 | 59.9¹ | 24.7 / 22.9 | 27% / 68% | ok |
| Z2 | 2026-11-21 15:35 | A | honk, `epoch-72`, no DMA | 182.6 M | 73 | Rust | 13.5 | — | 20.0 (19.2) | 9.2 | 29.9 | 3.4 | 63.1 | 111.0¹ | 28.3 / 22.3 | 28% / 66% | ok |
| Z3 | 2026-11-21 15:37 | A | honk, `epoch-32` | 60.9 M | 37 | Rust | 13.3 | — | 7.3 (7.0) | 3.3 | 12.3 | 3.4 | 26.9 | 57.6¹ | 24.8 / 22.9 | 29% / 66% | ok |
| Z4 | 2026-11-21 15:38 | A | honk, `epoch-72` | 151.0 M | 76 | Rust | 13.5 | — | 18.9 (18.2) | 8.9 | 28.6 | 3.3 | 60.2 | 105.2¹ | 28.3 / 22.9 | 29% / 64% | ok |
| Z5 | 2026-11-21 16:23 | B | honk, `epoch-72` | 151.0 M | 76 | Rust | 13.7 | — | 8.9 (8.2) | 4.6 | 54.4 | 5.0 | 73.9 | 96.7 | 29.9 / 23.0 | 67% / 30% | ok |
| Z6 | 2026-11-21 16:25 | B | honk, `epoch-72` | 151.0 M | — | asm | 12.9 | 7.0² | — | — | — | — | — | 26.4 | 21.3 / 22.2 | 3% / 94% | failed in `ROM_SETUP`: `-lgmp` not found (`setup` installs `libgmp-dev` since) |
| Z7 | 2026-11-21 16:26 | B | honk, `epoch-72` | 151.0 M | 76 | asm | 14.3 | 32.6² | 4.4 (2.1) | 1.7 | 54.8 | 5.0 | 67.0 | 123.3 | 31.8 / 23.0 | 52% / 47% | ok; the pod built the emulator |
| Z8 | 2026-11-21 16:28 | B | honk, `epoch-72` | 151.0 M | 76 | asm | 13.7 | 3.7 | 4.1 (2.1) | 2.0 | 54.7 | 5.0 | 66.6 | 93.8 | 31.8 / 23.0 | 69% / 28% | ok |
| Z9 | 2026-11-21 16:30 | B | honk, `epoch-72` | 151.0 M | 76 | Rust | 14.3 | — | 8.9 (8.3) | 4.7 | 54.6 | 4.9 | 74.1 | 96.6 | 29.6 / 23.0 | 67% / 30% | ok |
| Z10 | 2026-11-21 19:34 | D | honk, `epoch-72` | 201.6 M | — | asm | 12.9 | failed² | — | — | — | — | — | 69.8 | 23.8 / 22.2 | 1% / 96% | failed in `ROM_SETUP`: the ELF's initialised data is over 2^22 words (fixed in `30e7dc7c9b`; prepare checks it since) |
| Z11 | 2026-11-21 19:47 | D | honk, `epoch-72` | 201.6 M | 149 | Rust | 12.8 | — | 35.4 (33.6) | 6.5 | 100.8 | 4.9 | 148.5 | 169.8 | 37.2 / 22.9 | 68% / 31% | ok |
| Z12 | 2026-11-21 21:12 | E | honk, `epoch-72` | 202.6 M | 140 | asm | 13.9 | 4.1 | 6.1 (4.0) | 4.8 | 58.9 | 3.5 | 73.8 | 103.5 | 33.8 / 22.9 | 52% / 42% | ok |
| Z13 | 2026-11-21 22:36 | F | chonk, `epoch-72` | 1,783.9 M | — | asm | 17.7 | 4.1 | killed | — | — | — | — | 39.7 | 30.8 / 22.1 | 10% / 81% | out of memory during the emulation |
| Z14 | 2026-11-21 22:36 | F | chonk, `epoch-72` | 1,783.9 M | — | asm, min-mem | 20.0 | 4.3 | killed | — | — | — | — | 40.4 | 30.8 / 22.1 | 3% / 85% | out of memory during the emulation |
| Z15 | 2026-11-21 22:36 | G | chonk, `epoch-72` | 1,783.9 M | — | asm | 4.4 | 2.8 | killed (14.3) | — | — | — | — | 40.1 | 91.1 / 30.0 | 43% / 44% | out of memory right after the emulation |
| Z16 | 2026-11-21 22:37 | G | chonk, `epoch-72` | 1,783.9 M | — | asm, min-mem | 5.8 | 1.2 | killed (11.0) | — | — | — | — | 25.8 | 91.5 / 30.0 | 30% / 43% | out of memory right after the emulation |
| Z17 | 2026-11-21 22:39 | G | chonk, `epoch-72` | 1,783.9 M | 997 | Rust | 5.7 | — | 134.3 (132.0) | killed | — | — | — | 164.7 | 90.7 / 30.0 | 5% / 87% | out of memory in contributions |
| Z18 | 2026-11-21 22:41 | G | chonk, `epoch-72` | 1,783.9 M | 997 | Rust, min-mem | 5.9 | — | 135.6 (134.8) | 326.5 | 424.3 | 2.4 | 889.2 | 898.3 | 40.5 / 30.4 | 23% / 72% | ok |
| Z19 | 2026-11-22 17:47 | H | chonk, `epoch-32-sha256` | 138.7 M | 118 | asm | 13.7 | 4.0 | 4.3 (3.4) | 3.4 | 76.9 | 5.1 | 90.6 | 120.2 | 34.0 / 23.0 | 72% / 24% | ok |
| Z20 | 2026-11-22 18:29 | I | chonk, `epoch-32-sha256` | 138.7 M | — | asm | — | — | — | — | — | — | — | 29.9 | 5.7 / 0.0 | 0% / 100% | failed initializing: 18.9 GB free on the GPU, and the largest proof's buffer alone is 20.08 GB |
| Z21 | 2026-11-22 18:52 | J | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm | 42.3⁴ | 2.5 | 6.7 (3.7) | 4.5 | 97.7 | 5.4 | 115.7 | 168.2 | 30.8 / 41.3 | 67% / 30% | ok |
| Z22 | 2026-11-22 18:55 | J | chonk, `epoch-72-sha256` | 259.8 M | 192 | asm | 10.0 | 2.4 | 10.3 (6.1) | 16.5 | 158.9 | 5.3 | 192.2 | 211.0 | 42.6 / 41.4 | 85% / 12% | ok; the GPU memory witness fell back to the CPU after 461.7 M accesses (about 244 M steps) |
| Z23 | 2026-11-22 19:15 | K | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 2 GPUs | 44.0⁴ | 2.7 | 4.7 (2.8) | 3.4 | 50.1 | — | — | 147.1 | 39.4 / 40.7 | 38% / 61%, 38% / 61% | failed after the inner proofs: the final aggregation's witness (`VadcopFinal`) fails `VerifyGlobalConstraints` |
| Z24 | 2026-11-22 19:17 | K | chonk, `epoch-72-sha256` | 259.8 M | 192 | asm, one process with 2 GPUs | 10.9 | 3.0 | 7.0 (4.5) | 11.0 | 81.4 | — | — | 122.6 | 51.2 / 40.7 | 74% / 19%, 73% / 21% | failed as Z23, with the memory witness on the CPU (the GPU's overflowed) |
| Z25 | 2026-11-22 19:20 | K | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 2 GPUs, `ZISK_MEM_GPU_FILL=0` | 9.2 | 2.5 | 2.7 (2.6) | 7.9 | 50.5 | — | — | 81.3 | 42.9 / 40.7 | 69% / 25%, 68% / 29% | failed after the inner proofs: "Proof contribution challenge does not match expected accumulated challenge" |
| Z26 | 2026-11-22 19:22 | K | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, `CUDA_VISIBLE_DEVICES=0` | 9.0 | 3.4 | 5.8 (2.9) | 3.0 | 98.1 | 5.4 | 113.5 | 132.2 | 31.4 / 41.3 | 85% / 13%, 0% / 100% | ok |
| Z27 | 2026-11-22 19:25 | K | chonk, `epoch-32-sha256` | — | — | asm, `mpirun -np 2 --mca btl_vader_single_copy_mechanism none` | — | — | — | — | — | — | — | 1.4 | 0.2 / 0.0 | 0% / 100% | failed starting: ZisK's `MPI_Win_create` needs the single-copy mechanism that option turns off |
| Z28 | 2026-11-22 19:26 | K | chonk, `epoch-32-sha256` | 138.8 M | 118 (59 per process) | asm, `mpirun -np 2`, 8 threads each | 9.0 | 2.2 | 5.1 (2.9) | 2.6 | 49.0 | 5.2 | 63.5 | 81.2 | 59.3 / 41.3 | 73% / 20%, 69% / 29% | ok |
| Z29 | 2026-11-22 19:27 | K | chonk, `epoch-72-sha256` | 259.8 M | 192 (96 per process) | asm, `mpirun -np 2`, 8 threads each | 9.1 | 2.1 | 8.7 (4.9) | 10.4 | 80.4 | 5.3 | 106.3 | 124.2 | 70.5 / 41.3 | 76% / 18%, 72% / 20% | ok; the memory witness fell back to the CPU in both processes |
| Z30 | 2026-11-22 20:27 | L | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, `CUDA_VISIBLE_DEVICES=0` | 48.2⁴ | 2.3 | 4.5 (2.9) | 4.2 | 97.8 | 5.5 | 113.3 | 172.7 | 31.2 / 41.3 | 65% / 33%, 0% / 100% | ok |
| Z31 | 2026-11-22 20:29 | L | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 2 GPUs | 12.3 | 2.6 | 4.6 (2.9) | 3.7 | 50.1 | — | — | 82.7 | 39.5 / 40.8 | 70% / 27%, 68% / 29% | failed as Z23: the lookup counts' merge (12 direct copies, GPU 1 to GPU 0) arrived corrupted, and only instance 117 (AIR 0:54) differs from Z30 |
| Z32 | 2026-11-22 20:31 | L | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 2 GPUs, direct GPU-to-GPU access hidden | 10.1 | 2.7 | 4.5 (3.0) | 2.8 | 50.0 | 5.3 | 63.9 | 85.0 | 39.6 / 41.4 | 72% / 22%, 65% / 33% | ok |
| Z33 | 2026-11-22 20:32 | L | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 2 GPUs, `PROOFMAN_PREFETCH=0` | 10.4 | 2.6 | 4.7 (2.8) | 3.9 | stopped | — | — | — | — / 38.1 | 73% / 24%, 69% / 28% | stopped by hand once Z32 had passed |
| Z34 | 2026-11-22 20:34 | L | chonk, `epoch-72-sha256` | 259.8 M | 192 | asm, one process with 2 GPUs, direct access hidden | 10.5 | 3.1 | 7.1 (4.8) | 10.2 | 81.9 | 5.4 | 105.8 | 129.0 | 52.1 / 41.4 | 67% / 28%, 73% / 22% | ok; the memory witness fell back to the CPU |
| Z35 | 2026-11-22 20:36 | L | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 2 GPUs, direct access hidden | 10.8 | 2.7 | 4.3 (2.9) | 2.4 | 50.1 | 5.2 | 63.3 | 84.9 | 39.5 / 41.4 | 73% / 22%, 63% / 33% | ok |
| Z36 | 2026-11-22 21:05 | M | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 3 GPUs, direct access hidden (the default) | 60.4⁴ | 4.8 | 4.3 (3.3) | 1.8 | 23.3 | 5.9 | 36.2 | 197.1⁵ | 49.6 / 22.8 | 12% / 87%, 13% / 86%, 16% / 82% | ok |
| Z37 | 2026-11-22 21:08 | M | chonk, `epoch-72-sha256` | 259.8 M | 192 | as Z36 | 16.2 | 5.1 | 7.2 (5.5) | 6.5 | 39.4 | 5.6 | 59.5 | 204.0⁵ | 61.9 / 22.8 | 19% / 78%, 20% / 78%, 24% / 72% | ok; the memory witness fell back to the CPU |
| Z38 | 2026-11-22 21:11 | M | chonk, `epoch-32-sha256` | 138.8 M | 118 | asm, one process with 3 GPUs, direct access on | 16.7 | 5.0 | 4.4 (3.3) | 1.9 | 23.4 | 5.0 | 35.6 | 128.7⁵ | 49.6 / 22.8 | 19% / 79%, 20% / 79%, 24% / 72% | ok: one process with direct GPU-to-GPU copies, on a host whose copies check out (`cuda_peer_check.py`, all three pairs); the next run overwrote its proof before it was copied |
| Z39 | 2026-11-22 21:14 | M | chonk, `epoch-32-sha256` | 138.8 M | 118 | as Z36, THP disabled | 16.1 | 4.0 | 4.2 (3.2) | 2.0 | 23.4 | 4.9 | 35.2 | 73.4 | 49.3 / 22.8 | 34% / 64%, 34% / 65%, 42% / 52% | ok |
| Z40 | 2026-11-22 21:15 | M | chonk, `epoch-72-sha256` | 259.8 M | 192 | as Z36, THP disabled | 15.0 | 4.1 | 7.5 (5.5) | 5.8 | 37.6 | 5.0 | 56.6 | 95.4 | 60.6 / 22.8 | 41% / 57%, 42% / 54%, 49% / 43% | ok; the memory witness fell back to the CPU |
| Z41 | 2026-11-23 16:58 | N | chonk, `epoch-32` | 138.8 M | 118 | asm, blake3 keys | 38.8⁴ | 2.7 | 3.8 (2.4) | 3.8 | 75.9 | 4.6 | 89.0 | 378.7⁶ | 32.3 / 23.0 | 23% / 76% | ok; first load of the default key (12.4 GB read) |
| Z42 | 2026-11-23 17:04 | N | chonk, `epoch-32` | 138.8 M | 118 | asm, Poseidon1 keys (`--poseidon1`) | 21.5⁴ | 2.4 | 12.1 (2.3) | 6.4 | 81.5 | 2.8 | 102.9 | 389.3⁶ | 31.9 / 22.7 | 26% / 73% | ok; first load of the Poseidon1 key (9.7 GB read) |
| Z43 | 2026-11-23 17:11 | N | `pilfflonk-verifier` | 0.25 M | 18 | asm, `--aggregate`, Poseidon1 keys | 7.4 | 2.3 | 0.1 (0.0) | 3.4 | 13.1 | — | 16.7 | 272.1⁶ | 23.6 / 22.3 | 6% / 94% | ok; no wrap |
| Z44 | 2026-11-23 17:15 | N | `zisk-final-verifier` | 9.16 M | 15 | asm, `--aggregate`, Poseidon1 keys | 7.4 | 2.4 | 0.2 (0.1) | 2.5 | 10.0 | — | 12.9 | 269.4⁶ | 24.1 / 22.3 | 5% / 95% | ok; no wrap |
| Z45 | 2026-11-23 17:22 | N | chonk, `epoch-32` | 138.8 M | 118 | as Z41, `HWLOC_COMPONENTS=-gl` | 9.3 | 2.3 | 3.7 (2.3) | 3.4 | 76.3 | 4.4 | 88.5 | 106.6 | 32.5 / 23.0 | 82% / 16% | ok |
| Z46 | 2026-11-23 17:24 | N | chonk, `epoch-32` | 138.8 M | 118 | as Z42, `HWLOC_COMPONENTS=-gl` | 7.3 | 2.4 | 11.0 (2.3) | 7.7 | 81.6 | 2.7 | 103.1 | 119.8 | 32.2 / 22.7 | 85% / 13% | ok |
| Z47 | 2026-11-23 17:26 | N | `pilfflonk-verifier` | 0.25 M | 18 | as Z43, `HWLOC_COMPONENTS=-gl` | 7.4 | 2.3 | 0.1 (0.0) | 3.5 | 13.1 | — | 16.8 | 31.6 | 23.7 / 22.3 | 54% / 45% | ok |
| Z48 | 2026-11-23 17:26 | N | `zisk-final-verifier` | 9.16 M | 15 | as Z44, `HWLOC_COMPONENTS=-gl` | 7.4 | 2.4 | 0.2 (0.1) | 2.5 | 10.1 | — | 13.0 | 28.4 | 24.1 / 22.3 | 46% / 54% | ok |
| Z49 | 2026-11-23 18:17 | O | `pilfflonk-verifier` | 0.25 M | 18 | asm, one process with 2 GPUs, direct access hidden, THP disabled (the defaults); blake3 keys | 31.5⁴ | 2.3 | 0.1 (0.0) | 0.3 | 2.0 | 2.6 | 5.2 | 47.9 | 34.1 / 30.7 | 4% / 93%, 7% / 89% | ok; the first run on the pod: its init loaded the key and wrote the const files |
| Z50 | 2026-11-23 18:18 | O | `zisk-final-verifier` | 9.16 M | 15 | as Z49 | 7.7 | 3.2 | 0.2 (0.1) | 0.2 | 1.6 | 2.6 | 4.9 | 25.8 | 34.6 / 30.1 | 3% / 96%, 14% / 79% | ok |
| Z51 | 2026-11-23 18:18 | O | chonk, `epoch-32` | 138.8 M | 118 | as Z49 | 7.6 | 3.5 | 3.0 (2.7) | 1.3 | 12.0 | 2.6 | 19.4 | 40.6 | 40.7 / 30.1 | 33% / 64%, 36% / 57% | ok |
| Z52 | 2026-11-23 18:19 | O | chonk, `epoch-72` | 259.8 M | 192 | as Z49 | 7.5 | 3.4 | 5.9 (5.3) | 2.4 | 21.9 | 2.7 | 33.1 | 54.9 | 45.4 / 30.8 | 35% / 58%, 41% / 43% | ok; the memory witness stayed on the GPU (481.4 M accesses, 31 instances) |
| Z53 | 2026-11-23 19:12 | P | chonk, `epoch-32` | 138.8 M | 118 | `serve`, then `prove --remote` (section 1.2): asm, one worker with 1 GPU, THP disabled (the defaults); blake3 keys | — | — | 1.9 (1.3) | 1.1 | 27.5 | 1.7 | 32.5 | 33.6 | 39.8 / 30.1 | 89% / 8% | ok; `cargo-zisk verify` did not run (section 1.2); the memory witness stayed on the GPU (286.2 M accesses, 19 instances) |
| Z54 | 2026-11-23 19:12 | P | chonk, `epoch-72` | 259.8 M | 192 | as Z53 | — | — | 2.7 (2.1) | 1.9 | 46.0 | 1.7 | 52.6 | 53.7 | 46.5 / 30.8 | 94% / 5% | ok; `cargo-zisk verify` did not run; the memory witness stayed on the GPU (481.4 M accesses, 31 instances) |
| Z55 | 2026-11-23 19:19 | P | chonk, `epoch-72` | 259.8 M | 192 | as Z53 | — | — | 3.3 (1.7) | 1.2 | 45.3 | 1.7 | 51.8 | 52.9 | 47.0 / 30.8 | 97% / 2% | ok; no verify |
| Z56 | 2026-11-23 19:19 | P | chonk, `epoch-72` | 259.8 M | 192 | as Z53 | — | — | 3.0 (1.4) | 1.3 | 46.7 | 1.7 | 52.9 | 54.1 | 47.7 / 30.1 | 95% / 4% | ok; no verify |
| Z57 | 2026-11-23 19:20 | P | chonk, `epoch-72` | 259.8 M | 192 | as Z53 | — | — | 3.4 (1.8) | 1.2 | 47.3 | 1.7 | 53.9 | 55.0 | 47.8 / 30.8 | 94% / 5% | ok; no verify |
| Z58 | 2026-11-23 19:21 | P | chonk, `epoch-72` | 259.8 M | 192 | as Z53 | — | — | 3.3 (1.8) | 1.3 | 47.4 | 1.7 | 54.1 | 55.2 | 48.7 / 30.3 | 94% / 5% | ok; no verify |
| Z59 | 2026-11-24 20:43 | Q | chonk, a live epoch with no txs (`epoch 4`) | 3.2 M | 20 | `serve` (1 worker, 1 GPU), then `epoch_prove.sh` from the pod network's agent (`cargo-zisk remote prove --pilfflonk`): asm, THP disabled (the defaults); blake3 keys | — | — | 0.1 (0.0) | 0.9 | 14.0 | 4.2 | 20.1 | 20.5⁷ | — | — | ok; the median of 11 runs (epochs 1 to 5, 10, 13, 14 and 19 to 21): proof time 19.9 to 20.4 s, wall 20.3 to 20.8 s, 3.168 to 3.176 M steps; each proof verified by `aztec-zisk verify` before it went to L1 (mock verifier) |
| Z60 | 2026-11-24 20:48 | Q | chonk, a live epoch with 1 tx (`epoch 8`) | 54.0 M | 66 | as Z59 | — | — | 1.8 (0.7) | 1.5 | 43.8 | 4.2 | 52.3 | 52.8⁷ | — | — | ok; the median of 5 runs (epochs 6 to 9 and 12): proof time 52.2 to 52.6 s, wall 52.7 to 53.1 s, 53.8 to 57.4 M steps; a 19.0 MB input (4.6 KB with no txs) |
| Z61 | 2026-11-24 20:58 | Q | chonk, a live epoch with 17 txs (`epoch 16`) | 114.5 M | 100 | as Z59 | — | — | 2.7 (1.8) | 2.6 | 66.2 | 4.3 | 76.9 | 77.4⁷ | — | — | ok on the GPU, too late for L1: the prover node had pruned the chain 14 s before it returned (section 3.4). The largest epoch of the run; 7 txs (epoch 11, 74.8 M steps, 78 instances, 60.7 s) was the largest that landed |
| **#** | **start** | **session** | **program, epoch** | **steps** | **AIR instances** | **emulator, flags** | **init** | **asm services** | **execute (emulation)** | **contributions** | **inner proofs** | **wrap** | **proof time** | **wall** | **peak RAM / VRAM** | **GPU use / idle** | **result** |

¹ Session A ran before the pod proved a prepared input: its wall time includes the tool's own
`ziskemu` run of the epoch (11 to 26 s).
² Includes `ROM_SETUP`, the pod building the emulator's binaries: 7.0 s before Z6 failed, 28.7 s in
Z7. Bundles carry the binaries since session E.
⁴ Includes `REGENERATING_VADCOP_CONST_POLS` (18.4 s in Z21, 19.5 s in Z23, 23.1 s in Z30, 24.3 s
in Z36): the first proof on a pod whose setup ran no `check-setup --snark` writes the aggregation
circuits' GPU const files (section 1.2). Z41, Z42 and Z49 also wrote them (15.4 s, 6.1 s and
13.8 s), after a `setup` that had run `check-setup -a --gpu`.
⁵ Includes the host trace pool's allocation, after init and before the asm services, slowed by
transparent huge pages on this host (section 1.2): 82 s in Z36, 110 s in Z37, 61 s in Z38, against
6 s with THP disabled (Z39, Z40). No column counts it.
⁶ Includes 241 s of Open MPI start-up before init (section 1.2), with no CPU, GPU or disk activity;
no column counts it.
⁷ The agent's own figure for `epoch_prove.sh` (ZisK's proof time plus 0.4 to 0.5 s for the request,
`export-solidity-calldata` and `aztec-zisk verify`), not a `prove --remote` command's. Z59 to Z61
are one run each of the pod network's 21 proofs (section 3.4, where all of them are listed). The
workers had been up since before the first proof, so there is no init or asm services time, and the
run took no GPU or memory samples. The steps are the live epochs', not `BUILD_INFO`'s `epoch-32`.

- **steps:** equal to `BUILD_INFO`'s in every run that finished (Z59 to Z61 are live epochs, ⁷). The guest
  changed between sessions, so the same epoch has different step counts.
- **AIR instances:** from ZisK's "Air instances found" line. They drive the inner-proof time more
  than the steps do.
- **init:** `INITIALIZING_PROOFMAN`, loading the proving key. **asm services:**
  `STARTING_ASM_MICROSERVICES` plus `REGISTERING_PROGRAM` (and `ROM_SETUP`, ²).
- **execute:** `EXECUTE`, with `COMPUTE_MINIMAL_TRACE`, the emulation, in brackets.
  **contributions:** `CALCULATING_CONTRIBUTIONS`, the witnesses and their commitments.
  **inner proofs:** `GENERATING_INNER_PROOFS`, every instance's proof and the recursion.
  **wrap:** `GENERATING_WRAPPER_SNARK_PROOF`, the pilfflonk SNARK.
- **proof time:** ZisK's own figure, from `EXECUTE` to the end of the wrap: execute, contributions,
  inner proofs, about 1 s of final aggregation, and the wrap. It leaves out init and the asm
  services. **wall:** the whole prover process.
- **peak RAM:** the container's anonymous and shared memory, without the page cache, in GB.
  **VRAM:** `nvidia-smi`'s peak, in GiB.
- **GPU use / idle:** `nvidia-smi`'s utilization averaged over the run's 500 ms samples, and the
  share of those samples under 5%, one pair per GPU. The samples cover the whole prover process
  (the wall time), so init and the asm services count as idle. Sessions K and L's run summaries
  misread the second GPU's samples; their figures here come from the raw `gpu.csv`.
- **Several processes (`mpirun`):** the stage times are rank 0's (rank 1's are within 0.1 s),
  proof time is the longer of the two (rank 0, which also wraps), and VRAM is the larger GPU's.
- **Not listed:** the `execute` checks of sessions A, D, E and F.

### 3.3 SP1

Every run proves on the GPU with `-vv`. Times in seconds.

| # | start | session | program, epoch | cycles | mode, settings | server start | setup | prove | of which | verify | shards | proof | wall | peak RAM / VRAM | GPU use / idle | result |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| S1 | 2026-11-21 16:49 | C | honk, `epoch-72` | 370.6 M | core | 1.1 | 20.1 | 169.3 | | 20.3 | 293 | 438 MB | 393.1 | 19.0 / 18.1 | 18% / 74% | verified; stopped by hand while `-o` wrote the proof |
| S2 | 2026-11-21 16:59 | C | honk, `epoch-72` | 370.6 M | plonk | 1.1 | 20.6 | 805.2 | shards and recursion 240, shrink and wrap 12, gnark's PLONK 553 (CPU only) | 0.8 | 293 | 4,048 B | 829.3 | 68.6 / 18.0 | 23% / 63% | ok; exit 134 after saving³ |
| S3 | 2026-11-21 17:14 | C | honk, `epoch-72` | 370.6 M | core, `FULL_SIZE_SHARDS=true` | 0.9 | 20.9 | 167.6 | | 14.0 | 211 | 321 MB | 205.2 | 24.1 / 17.0 | 40% / 46% | ok; exit 134 after verifying³ |
| S4 | 2026-11-21 19:37 | D | honk, `epoch-72` | 673.1 M | compressed | 0.9 | 21.1 | 610.0 | shards and recursion overlap; the last recursion step 9 s after the last shard | 0.08 | 563 | 1,272,546 B | 636.8 | 22.6 / 18.9 | 67% / 17% | ok |
| **#** | **start** | **session** | **program, epoch** | **cycles** | **mode, settings** | **server start** | **setup** | **prove** | **of which** | **verify** | **shards** | **proof** | **wall** | **peak RAM / VRAM** | **GPU use / idle** | **result** |

³ `sp1-cuda` 6.10.0's destructors panic outside a Tokio runtime. The tool has held one while it
proves since session D, and S4 exited with 0.

- **cycles:** equal to `BUILD_INFO`'s and the public values equal to the native digest in every
  run that finished.
- **server start:** the tool's "prover creation", the SDK starting `sp1-gpu-server`. **setup:** the
  proving key's setup, in which the server also builds its GPU provers. **prove** and **verify:**
  as the tool reports them. **of which:** from the `-vv` log's task submissions (`ProveShard`,
  `RecursionReduce`, `ShrinkWrap`, `PlonkWrap`).
- **shards:** the `ProveShard` tasks.
- **peak RAM**, **VRAM** and **GPU use / idle** as for ZisK; they cover both processes, the tool and
  the server. Server start and setup count as idle, and so does S1's slow write of the proof.
- **Not listed:** the `execute` checks of sessions C and D, and two runs stopped by hand within a
  minute (C, 16:56 and 16:57).

### 3.4 Fast network deployments

A single-node Aztec network on two machines (`POD_NETWORK_RUNBOOK.md`), run with `PROFILE=fast` and real ZisK
proofs: pod A is the dev host (anvil as L1, the sequencer, the prover node and its broker), pod B is session Q's
RTX 3090 (`serve` and the prover agent), joined by `pod_a.sh tunnel`. L1 runs the mock verifier, so the agent's
`aztec-zisk verify` is the only check of a proof. The run is the second network of the session; the first (20:32 to
20:37, `SEQ_MIN_TX_PER_BLOCK=1`) proposed no empty blocks, so it had no epoch to prove and was wiped by `pod_a.sh
reset`. Logs: `aztec-rs/runpod-logs/2026-11-24-rtx3090-pod-network/` (`NOTES.md` is the short version; `podA/logs`,
`podB/aztec-pod/logs/agent.log`, `podB/work/serve`, `wallet/`). Nothing sampled the pod's GPU or memory.

- **Profile:** 12 s L1 and L2 slots, 6-slot epochs (72 s), 1 s blocks, at most 5 blocks and 5 txs per checkpoint and 1
  tx per block, committee size 0, empty blocks and checkpoints proposed, a proof due one epoch after its epoch ends.
  `fast.env` has every setting. The `real` profile (mainnet timing) has not been run.
- **Pod A** ran under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G` on a shared host, so its
  timings (the wallet's, the sequencer's) are not clean measurements.
- **Totals:** the network ran 26.4 min (20:38:09 to 21:04:32), 131 slots (4 to 134), 22 epochs and 3 slots of the next.
  130 checkpoints were published (slot 108 has none, see "The late epoch"). The agent ran 21 epoch proofs, 20 of
  them landed on L1 and 1 was late. They add up to 635 M steps and 756 s of proof time, which is 49% of the 25.5 min
  from the first job to the last. 42 txs were sent.

| time (UTC) | event |
| --- | --- |
| 20:26:10 | `zisk_runpod.sh setup` started (216 s, session Q) |
| 20:30:34 | `serve` started; ready 20:31:55, 82 s later: the worker took 68 s to load its keys, 31 s of that the one-time `REGENERATING_VADCOP_CONST_POLS`, then the ELF's setup took 6 s |
| 20:32:05 | agent started against 8081, where RunPod's nginx answers HTTP 405; stopped 20:34:18, killed 33 s later; restarted 20:34:56 against 18081 |
| 20:37:11 | the second network's L1 deploy (33 s) |
| 20:38:09 | the sequencer's first proposal; the first checkpoint (slot 4) is on L1 at 20:38:32 |
| 20:38:46 | the first job (epoch 0); its proof is on L1 at 20:39:08 |
| 20:44:56 | the first checkpoint with a tx is published; 8 `mint_to_public` follow from 20:50:38 and 30 `create-account` from 20:56:01 |
| 20:59:08 | the chain is pruned, 12 checkpoints are removed (epoch 16's proof was still running) |
| 21:04:04 | stop: the agent drains epoch 21's proof (done 21:04:18), `serve` stops at 21:04:28 |

#### Epoch proofs

Every epoch has one job, proved on `serve`'s single worker. "Proof" is the coordinator's job duration (Z59 to Z61's
"proof time"), "input built" the prover node's time to build the guest input, "to L1" the time from the session's
creation (the epoch's last checkpoint arriving) to the proof's L1 transaction being mined, and "margin" what was
left of the deadline the prover node logged (82.4 to 82.8 s after the session's creation).

| epoch | txs | steps | AIR instances | input | input built | proof (s) | of which inner | agent (s) | to L1 (s) | margin (s) | L1 gas |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 0 (2 checkpoints) | 1.37 M | 19 | 2.7 KB | 17 ms | 19.6 | 13.3 | 20.0 | 24.3 | 58.3 | 506 k |
| 1 to 5, 10, 13, 14, 19 to 21 (11) | 0 | 3.17 M | 20 | 4.6 KB | 21 to 40 ms | 19.9 to 20.4 | 13.7 to 14.1 | 20.3 to 20.8 | 23.7 to 24.6 (epoch 1: 36.5) | 58.2 to 58.8 (epoch 1: 46.1) | 524 k |
| 6 to 9, 12 (5) | 1 | 53.8 to 57.4 M | 66 | 19.0 MB | 0.85 to 1.09 s | 52.2 to 52.6 | 43.2 to 43.8 | 52.7 to 53.1 | 60.2 to 71.9 | 10.8 to 22.5 | 537 k |
| 15 | 4 | 66.4 M | 72 | 19.2 MB | 1.39 s | 56.5 | 47.5 | 57.0 | 72.3 | 10.1 | 537 k |
| 18 | 5 (rebuilt after the prune) | 69.6 M | 75 | 19.3 MB | 0.76 s | 59.1 | 49.8 | 59.7 | 72.0 | 10.8 | 520 k (5 checkpoints) |
| 11 | 7 | 74.8 M | 78 | 19.8 MB | 0.82 s | 60.7 | 51.4 | 61.2 | 72.3 | 10.5 | 538 k |
| 16 | 17 | 114.5 M | 100 | 20.3 MB | 1.06 s | 76.9 | 66.2 | 77.4 | late | late | none |

Epoch 17 has no job: its checkpoints were pruned as it ended. Every proof is 6,752 bytes. An epoch proof's L1
transaction carries 7,556 bytes plus 416 per checkpoint of calldata (8,388 for 2 checkpoints, 10,052 for 6) and used
506 k to 538 k gas.

- **An empty epoch** costs 3.17 M steps (a fixed 0.47 M and 0.45 M per empty checkpoint, from epoch 0's 2 checkpoints)
  and about 20 s: 1.0 s of contributions, 14.0 s of inner proofs for its 20 instances, 4.2 s of wrap (1.7 s on
  session P's 5090 D), under 0.2 s of emulation and the rest final aggregation. The 11 runs lie within 0.5 s of each other.
- **The first tx** adds about 50 M steps, 46 instances, a 19 MB input (4.6 KB without txs) and 32 s. **Each further
  tx** adds 3.5 to 4.1 M steps, about 2 instances and 1.5 s. Over the nine epochs with txs a least-squares fit gives
  steps = 50.9 M + 3.7 M x txs and proof = 50.8 s + 1.53 s x txs; the proof fit is within 0.8 s of every point, the
  steps fit within 2 M. The txs were mints and account creations.
- **Inner proofs** take 0.66 s per AIR instance (0.69 s for 20, 0.65 s for 66, 0.66 s for 100) and are 70% of an
  empty epoch's proof, 84% of a 1-tx epoch's and 86% of the 17-tx epoch's. Session H's 3090 took the same 0.65 s per
  instance (Z19); the 5090 D took 0.23 s (Z53).
- **Phase 1** (emulation and witnesses, until the contributions are committed) takes 1.1 s for an empty epoch and
  3.4 to 5.4 s with txs; the assembly emulator ran at 55 to 110 MHz on the empty epochs and 38 to 82 MHz on the others (0.7 to 1.8 s of the phase).
- **The agent's time** is the coordinator's duration plus 0.4 to 0.5 s: the request, `export-solidity-calldata` and
  `aztec-zisk verify` together.
- **The worker's plan** on 24 GB: "GPU memory is short", one stream, two prefetch units and a one-slot const cache. No
  run fell back to the CPU for the memory witness, and the log has no other warning.

#### Where the 72 s go

An epoch's proof has to be mined within 72 to 82 s of its session's creation, and the proof is only one part of it.
Epoch 11 (7 txs, the largest that landed): 2.1 s from the session to the broker's job (the input build is 0.8 s of
it), 2.8 s until the agent took the job, 61.2 s in `epoch_prove.sh`, and 6.1 s until the next L1 block, 72.3 s in all.

- **Session to broker job:** 0.5 to 3.2 s (0.9 to 1.6 s for empty epochs).
- **Broker job to agent:** 0.2 to 1.1 s for the 4.6 KB inputs and 2.8 to 7.6 s for the 19 to 20 MB ones. Most likely
  that is the input crossing the SSH tunnel at about 3 to 7 MB/s; the agent's log does not time it.
- **Agent to L1:** 1.4 to 2.6 s for empty epochs and 2.0 to 12.7 s with txs, the wait for the next 12 s L1 block.
- **So a proof lands** 24 s after its epoch ends when it is empty and 60 to 72 s after when it has txs: the proven tip
  trails the checkpointed one by 2 to 6 slots.
- **Capacity of one 3090:** the margin of the epochs that landed was about 10 s, and each further tx costs 1.5 s of it.
  Extrapolating epoch 11's 10.5 s margin, it is gone at about 14 txs per epoch, and sooner with a slow transfer or L1
  wait. 7 txs landed and 17 did not; nothing between was run. A full 5-tx checkpoint every slot (30 txs an epoch) would
  take about 97 s of proof by the fit.

#### Time to generate inputs

The prover node builds the guest's input in-process ("Built the input of epoch N") once the session has the epoch's
checkpoints: 17 to 40 ms for an empty epoch (2.7 and 4.6 KB), 0.76 to 1.39 s for one with txs (19.0 to 20.3 MB, about
19 MB for the first tx and 80 KB for each further one). It travels inline in the broker's job, so the agent needs no
second download. Counting the session's setup, the broker has the job 0.5 to 3.2 s after the epoch's last checkpoint.
It is built on pod A by the prover node; pod B only receives it.

#### Txs

42 txs were sent, all accepted: the sequencer's `aztec_sendTx` took 88 ms at the median (283 ms at most), and a tx was
in a built block 4.0 s later at the median (2.1 to 11.9 s; mean 5.6 s).

- **8 `mint_to_public`** from one wallet, one after another (`wallet/mints-101-108.txt`): 7 to 11 s each, mined in slots
  67 to 72, so in epochs 11 (7 txs) and 12 (1).
- **30 `create-account`** from 3 wallets at once (`wallet/load-3x10-create-account.txt`), 20:56:01 to 20:58:10: 9 to 16 s
  each, about 14 txs a minute, limited by the wallets' client-side proving on the shared dev host and not by the chain
  (2 to 4 txs per checkpoint against a limit of 5). They were mined in slots 95 to 105: epochs 15 (4), 16 (17) and 17 (9).
- **4 more txs** were mined in epochs 6 to 9, one each; their sender's output was not kept.
- **Per-block limits:** with 1 tx per block, a checkpoint with n txs has n blocks. Of the 130 checkpoints, 116 have one
  block, 4 two, 5 three and 5 four; 161 blocks were built (the pruned ones twice), 47 with a tx. Building an empty
  block took 7 ms at the median, one with a tx 38 ms (127 ms at most).

#### Chain and L1

- **Slots:** the first proposal was made a slot ahead (slot 3 for target slot 4) and 130 of 131 slots have a checkpoint;
  the missing one is slot 108, abandoned right after the prune. The sequencer's log has no other missed slot, and one
  "Stopping tx processing due to timeout" (20:58:01, checkpoint 100, block 125, no txs processed).
- **L1:** anvil mined 138 blocks, one per 12 s. Each checkpoint is one L1 transaction (through Multicall3) with 1,220
  bytes of calldata; each epoch proof one more, from the prover node's own account.
- **Noise:** "No committee found for epoch N ... Accepting checkpoint without validation" (about 130 times in each node,
  the committee size 0) and "No valid publishers found. Trying again including invalid states" (81 times in the
  sequencer) are expected on this profile. "Assuming proof for epoch ending at checkpoint N lands by target slot S"
  was logged 8 times; the sequencer keeps building while a proof is in flight.

#### The late epoch (16) and the reorg

- **20:57:56** epoch 16's session is created (checkpoints 93 to 98 on the old numbering, slots 96 to 101; 17 txs). Its
  input is built in 1.06 s, the broker has the job 2.6 s later, and the agent starts it at 20:58:05, 6.0 s after that.
  The coordinator needs 76.9 s.
- **20:59:08** the prover node, 72.0 s after the session's creation, sees the chain pruned: the archiver "removed 12
  checkpoints after checkpoint 92 due to predicted reorg at L1 block 111", the node prunes to block 98, cancels the
  session and aborts the job on the broker. The sequencer abandons slot 108 ("Pre-publication header and Inbox
  preflight did not clear the checkpoint") and rebuilds from checkpoint 93 at slot 109.
- **The txs:** of the 26 in the pruned blocks (epochs 16 and 17), 5 went back to pending and were mined again in
  checkpoints 93 (4) and 94 (1); 21 were invalid ("Block header not found": their anchor blocks were pruned) and are
  lost. All 30 wallet commands had exited 0 by then. Of the 30 `create-account` txs, 4 (epoch 15) never moved and 5 were
  mined again; 21 are gone.
- **20:59:22** the agent's proof comes back, 14 s after the prune and 86 s after the session's creation: past the 82.4
  to 82.8 s deadline of the other epochs even before an L1 block could include it. The broker answered each of the agent's progress reports
  "already completed" about once a second from 20:59:08 until then, and ignored the result. `epoch_prove.sh` was not
  aborted: nothing cancels the job in the coordinator's or the worker's log, and the worker kept the GPU until the
  proof was done. The next job started at 21:00:25, so nothing overlapped.
- **After:** epoch 18 holds checkpoints 93 to 97 (5 checkpoints: slot 108 is empty) and was proved in 59.1 s, published
  at 21:01:32 with a 10.8 s margin. Proofs landed 24 to 72 s after their epochs ended again from then on.
- **The limit:** a 77 s proof cannot make a 72 s epoch. The fast profile's epoch is shorter than one 3090's proof of
  17 txs. Longer epochs, fewer txs per epoch, or a faster GPU would each move it (at session P's 0.23 s per instance,
  100 instances would take about 23 s of inner proofs, against 66 s here). Not tried on the network.

#### Problems found

Fixed afterwards in the commits named; the rest are open.

1. RunPod's nginx listens on 0.0.0.0:8081 of pod B, so the tunnel's `-R` on 8081 failed and restarted every 5 s, while
   `pod_a.sh tunnel` said "up" (nginx answered its probe) and the agent got HTTP 405. The run used port 18081.
   Fixed in `6f13017c55`: 18081 is the default and the probe checks the broker's reply.
2. `pod_b.sh setup` exited 141 once, from `ldd --version | head -1` under `pipefail` (a SIGPIPE race); it passed on a
   rerun. Fixed in `243b8a37cc`.
3. While it retried the broker, the agent did not stop within 30 s of SIGTERM and was killed; stopped idle at the end it
   took 15 s. Fixed in `fab443bec5`.
4. `pod_b.sh status` checked the default broker URL unless `BROKER_URL` was set again. Fixed in `8e11ff71de`.
5. `pod_a.sh start` printed "prover exited before it was ready" while the prover was running and became ready.
   Most likely the SIGPIPE in `proc_running` that `6e92ec2ebc` fixed.
6. The agent did not cancel a proof whose job the broker had aborted (epoch 16). Fixed in `8d184bf981`; not re-run.

#### Not measured

- The pod's GPU, memory and `/dev/shm` during the proofs (no samples): peak memory, GPU use and the load on pod B's
  CPU are unknown.
- The `real` profile, more than one worker or GPU on `serve`, and any epoch between 7 and 17 txs.
- `epoch_prove.sh abort` during a proof (point 6), and a lost tunnel while a proof runs.

### 3.5 A fast network on one RTX 5090 with the real verifier

The same network as section 3.4 (`PROFILE=fast`, real ZisK proofs), but pod A (anvil, sequencer, prover node and
broker, telemetry provider) and pod B (`serve` and the agent) ran on one vast.ai machine, session R's RTX 5090, with
no SSH tunnel: the agent reads the broker at `127.0.0.1:8081`. L1 runs the real ZisK verifier, so each epoch proof is
verified on L1 by the rollup and not only by the agent's `aztec-zisk verify`. Two cloudflared quick tunnels exposed
the node and the telemetry provider. Logs: `aztec-rs/runpod-logs/2026-11-26-5090-vast-pod-network/`
(`aztec-pod/logs/{agent,prover,sequencer,anvil,deploy}.log`, `runs/zisk-serve-*/{coordinator,worker-0}.log`, `proofs/`
with each proof, its L1 transaction hash and the calldata, `tmux-main.log`). There is no `NOTES.md`. Nothing sampled the
GPU or memory, and pod A was started without section 3.4's `systemd-run` cap, so it shared the container's 30.7 CPUs
with `serve`.

- **Profile:** as in section 3.4: 12 s slots, 6-slot epochs (72 s), at most 5 txs per checkpoint, committee size 0,
  empty blocks and checkpoints proposed.
- **Totals:** the chain produced checkpoints for 3 h 46 min (11:13:14 to 14:58:55): 1,124 checkpoints in slots 4 to
  1128 (slot 1124 has none), 1,142 blocks (18 checkpoints have 2 blocks), 46 txs and no prune or reorg. The agent
  proved 189 epochs (0 to 188) and all 189 landed on L1, none late. They add up to 1,876 M steps and 1,652 s of
  proof time, which is 12% of the 226 min from the first job to the last. The network then stopped producing
  checkpoints (see "The stall").

| time (UTC) | event |
| --- | --- |
| 11:04:12 | `zisk_runpod.sh setup` started (171 s) |
| 11:09:24 | `serve` started; the worker connected at 11:10:59 (95 s) and the ELF's remote setup took 8 s, so it was ready 103 s after the start |
| 11:11:48 | the agent started against the default 18081, the tunnel's port, where nothing listened (9 failed requests); restarted at 11:12:16 against 8081 |
| 11:12:38 | `pod_a.sh start`: anvil up; the L1 deploy (real verifier) took 49 s, the sequencer was up at 11:13:37 and the prover node at 11:13:48 |
| 11:14:15 | the first job (epoch 0); its proof is on L1 at 11:14:27 |
| 11:16:15 | the first tx is in a block (block 14, checkpoint 14, epoch 2) |
| 14:43:54 | the last tx is in a block (checkpoint 1052, epoch 175) |
| 14:58:55 | the last checkpoint, 1124 (slot 1128), is published; no further proposals |
| 15:00:07 | the last proof (epoch 188, 1 checkpoint) is on L1 |
| 15:08:04 | pod A restarted three times to find the stall (15:08:04, 15:12:03, 15:13:55); no checkpoint followed |

#### Epoch proofs

"Proof" is the agent's "Proved the epoch" duration (the coordinator's job duration plus 0.3 to 0.5 s), "to L1" the
time from the session's creation to the proof's L1 transaction being mined, and "margin" what was left of the
deadline the prover node logged. The tx counts are the checkpoints' (`Downloaded checkpoint`).

| epoch | epochs | steps | AIR instances | input | input built | proof (s) | to L1 (s) | margin (s) | L1 gas |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| no txs | 166 (epoch 0 has 2 checkpoints, 187 has 5, 188 has 1) | 0.92 to 3.18 M | 19 to 20 | 2.3 to 4.6 KB | 28 to 72 ms | 7.2 to 7.6 | 11.1 to 12.8 | 65.9 to 71.6 | 712 k to 803 k |
| 1 tx | 13 | 53.4 to 54.7 M | 65 to 66 | 19.0 MB | 0.73 to 0.80 s | 17.9 to 18.5 | 24.2 to 36.4 | 44.1 to 59.2 | 816 k |
| 2 txs | 3 | 57.8 to 63.0 M | 68 to 69 | 19.1 to 19.2 MB | 0.72 to 0.76 s | 18.7 to 18.8 | 35.4 to 35.7 | 44.6 to 47.6 | 816 k |
| 3 txs | 3 | 60.8 to 67.2 M | 69 to 72 | 19.2 to 19.3 MB | 0.74 to 0.80 s | 18.7 to 19.8 | 35.7 to 35.8 | 47.4 to 47.6 | 816 k |
| 4 txs | 2 | 65.0 to 65.1 M | 72 | 19.4 MB | 0.75 to 0.78 s | 19.5 to 19.6 | 35.7 to 36.7 | 46.6 to 47.4 | 816 k |
| 5 txs | 2 | 71.0 to 74.5 M | 74 to 77 | 19.5 to 19.6 MB | 0.77 to 0.78 s | 20.5 to 21.0 | 35.7 to 36.8 | 46.7 to 47.4 | 816 k |

Every proof is 6,752 bytes, as in section 3.4. The coordinator and the worker logged no warning or error.

- **An empty epoch** costs 3.17 M steps (a full 6-checkpoint epoch; 2.7 M with 5 checkpoints) and 7.2 to 7.6 s, 2.7 times faster than on
  session Q's 3090 (20 s). Per the coordinator's phases: 0.42 to 0.55 s of phase 1 (emulation and witnesses, at up to
  121 MHz), 4.1 to 4.3 s of phase 2 (the inner proofs of its 19 or 20 instances) and 2.2 to 2.5 s of phase 3 (final
  aggregation and wrap). The 166 runs lie within 0.4 s of each other.
- **The first tx** adds about 50 M steps, 46 instances, a 19 MB input and 10.6 s. With txs, phase 1 takes 1.8 to
  2.6 s, phase 2 13.2 to 15.7 s and phase 3 the same 2.3 to 2.5 s. A least-squares fit over the 23 epochs with txs
  gives steps = 50.2 M + 4.3 M x txs and proof = 17.5 s + 0.58 s x txs; the steps are within 4.2 M of every point
  (epochs with the same tx count differ by up to 5 M, so the txs were not all alike), the proof within 0.6 s.
- **Inner proofs** take 0.20 to 0.21 s per AIR instance (0.65 s on the 3090, 0.23 s on session P's 5090 D).
- **The worker's plan** on 32 GB: 1 stream for basic proofs and 2 phase-B streams over its halves, 6 prefetch units
  and 10 const-cache slots (the 3090's plan: 1 stream, 2 prefetch units, 1 slot).
- **L1 gas with the real verifier:** 802 k per 6-checkpoint epoch proof and 816 k with txs,
  785 k for epochs 0 and 187 (2 and 5 checkpoints) and 712 k for epoch 188 (1 checkpoint). The mock verifier's
  transactions in section 3.4 took 506 k to 538 k, so the verifier costs about 280 k.
- **Margin:** the proof is 7.4 s of an empty epoch's 11 to 13 s to L1 (the rest is mostly the wait for the next 12 s
  L1 block) and 18 to 21 s of 24 to 37 s with txs. The smallest margin was 44.1 s (epoch 175, 1 tx),
  against 10.1 s on the 3090.
- **Capacity:** by the fits, a full epoch of the profile (5 txs a checkpoint, 30 an epoch) would take about 35 s of
  proof, inside the margin. It was not run: at most 5 txs landed in an epoch.

#### Txs

46 txs were mined in 23 of the 189 epochs: 1 tx in 13 epochs, 2 in 3, 3 in 3, 4 in 2 and 5 in 2 (epochs 3 and 75).
Each was in a block of its own (1 tx a block). Their sender's output was not kept, so the kind of tx and the wallet's
timings are unknown.

#### The stall

- **14:58:55** the sequencer publishes checkpoint 1124 for slot 1128 and proposes nothing after it. Its log has no
  error or warning from then to the first restart. Anvil kept mining a block every 12 s, one per slot, to block 1229
  at 15:18:20, so L1 was healthy.
- **Epoch 188** therefore held one checkpoint (1124): 0.92 M steps, proved in 7.3 s and on L1 at 15:00:07. Epoch 187
  has 5 checkpoints (slot 1124 had none). Every epoch the chain had was proved, so the end of the run is the
  sequencer's stall, not the prover's.
- **15:03 to 15:06** three public simulations (`aztec_simulatePublicCalls`, block 1143) are the only activity; no
  proposal followed.
- **Restarts:** three, with `--keep-l1` (default log level, `LOG_LEVEL=verbose`, then `verbose;debug:sequencer`).
  Only the last logs the reason, 238 times from 15:14:05 to 15:18:26: "Cannot propose block at next L2 slot N due to
  pending sync from L1" with `syncedL2Slot` two slots behind (it is one behind before the stall). The cause of the
  stall is not found.

#### Problems found

1. The agent's default broker URL is 18081, the tunnel's port, so on a single machine it failed 9 requests (11:11:52
   to 11:12:13) until it was restarted with `BROKER_URL=http://127.0.0.1:8081`. `pod_b.sh start` says "the broker does
   not answer at ..." and starts anyway.
2. `pod_a.sh stop` prints `grep: /proc/<pid>/environ: No such process` once or twice per process it stops; the stop
   still works.
3. The sequencer stalled after checkpoint 1124 (above); open.

#### Not measured

- Memory, GPU use and `/dev/shm` during the proofs (no samples), and the load pod A put on the same CPUs.
- Epochs with more than 5 txs, and the `real` profile.
- Why the sequencer stopped proposing: the three restarts did not resume it, and the verbose log has only the "pending
  sync" message.
