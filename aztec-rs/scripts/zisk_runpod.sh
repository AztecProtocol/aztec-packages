#!/usr/bin/env bash
# Proves a job (a guest program and its input) with ZisK's GPU prover on a RunPod pod, or any
# x86_64 machine with Ubuntu 24.04 and an NVIDIA GPU. It runs from the directory
# zisk_runpod_prepare.sh writes on the dev host, which holds this script, the host tool, the ELF of
# each guest the bundle's jobs use (elf/*.elf) and each job's ZisK input file
# (inputs/<job>.input.bin).
#
#   zisk_runpod.sh setup [--poseidon1]
#   zisk_runpod.sh info
#   zisk_runpod.sh execute [--job <name>]
#   zisk_runpod.sh prove [--job <name>] [--cpu] [--aggregate [--minimal] | --pilfflonk] [--poseidon1]
#                        [--minimal-memory] [--number-threads-witness <n>]
#                        [--asm [--unlock-mapped-memory]] [--mpi <processes>] [--thp] [-v...]
#
# setup installs, as root or with sudo, everything proving needs, wrapped proofs included, and can
# be run again after an interruption: the apt packages (OpenMPI, GMP and its headers, libsodium,
# both OpenMP runtimes, curl, time, and tmux, htop, sysstat and rsync, to watch a run and copy its
# logs), and, at the same time, ZisK 1.4.0-alpha's GPU release with its proving key and pilfflonk
# SNARK key in ~/.zisk, through the bundle's ziskup.sh (in place of ZisK's ziskup, which does the
# same one step at a time); then the const trees of the segment circuits, which need the packages'
# libraries. ~/.zisk takes 36 GB. Each line is timestamped, so the log gives the time of each part.
# The keys are ZisK's default blake3 ones, in ~/.zisk/provingKey and provingKeySnark, which the
# guests' proofs and L1's verifier use, and what a proof uses unless asked otherwise. --poseidon1
# also installs ZisK's Poseidon1 keys (`ziskup --poseidon1`: the proving key and the SNARK key of
# that hash, 7 GB more to download) beside them, in provingKey-poseidon1 and
# provingKeySnark-poseidon1, for work with another hash; prove --poseidon1 proves with them. ZisK
# 1.4.0-alpha publishes no Poseidon2 keys.
#
# info prints the bundle (BUILD_INFO's commit, whether the tree had changes, when it was built and
# the program), so every run's log names what it ran, then the machine: OS and glibc (it fails
# below 2.39, which the host tool needs), CPUs, memory and the container's limits (the CPU quota,
# which nproc ignores, and the memory limit), /dev/shm, free disk, the GPU, and the ZisK build
# installed.
#
# --job names one of the bundle's jobs (BUILD_INFO's `job` lines; the only job when the bundle has
# one). Its ZisK input file, inputs/<job>.input.bin, is what zisk_runpod_prepare.sh wrote and
# checked on the dev host: this machine neither loads the job's input nor checks it, and its
# guest's ELF is the one BUILD_INFO's `job` line names, in elf/.
#
# execute runs the job's guest on it in ZisK's emulator and compares the steps and the sha256
# of its public output with those BUILD_INFO records from the dev host. prove proves every segment
# without aggregation and verifies the proofs, on the GPU unless --cpu is given; --aggregate
# aggregates them into one final proof, which --minimal also proves once more in ZisK's smaller
# STARK (GENERATE_VADCOP_FINAL_COMPRESSED_PROOF in the log); --pilfflonk instead aggregates them
# and wraps the final proof in the pilfflonk SNARK that ZisK's Solidity verifier takes. The proof
# is ~/work/zisk-<job>/proof. Both commands use the job's ELF, built with DMA. The other options go to `aztec-zisk prove` (see
# zisk/README.md). RAYON_NUM_THREADS and OMP_NUM_THREADS are the CPUs the container's quota allows.
#
# prove on a machine with several GPUs (as CUDA_VISIBLE_DEVICES or nvidia-smi lists them) runs one
# process on all of them and preloads the bundle's lib/cuda_peer_shim.so, which hides direct
# GPU-to-GPU access from the prover and logs the prover's peer copies: on some hosts those copies
# deliver wrong bytes though CUDA reports them fine, and the prover merges the GPUs' lookup counts
# with them (cuda_peer_shim.c). The copies then go through host memory, at no measurable cost.
# cuda_peer_check.py checks a machine's direct copies.
#
# prove disables transparent huge pages for the prover (prctl PR_SET_THP_DISABLE, which the
# processes it starts inherit) unless --thp is given. The prover marks its large host buffers for
# huge pages, and on a host whose THP defrag is madvise (info prints the host's settings) and whose
# memory is fragmented, each 2 MB page fault compacts memory: allocating the trace pool took 61 to
# 110 s there instead of 6, with the CPUs in the kernel, and no stage was slower without them.
#
# prove --mpi <n> instead proves with n ZisK processes under mpirun, one per GPU on a machine with
# n GPUs, each with RAYON_NUM_THREADS and OMP_NUM_THREADS of 1/n of the CPUs. Each process runs the
# whole emulation, so it takes about n times the host memory of one; one process does the same
# work in the same time.
#
# prove --asm first copies the bundle's asm-cache (the assembly emulator's binaries for the ELF,
# built on the dev host by zisk_runpod_prepare.sh) into ~/.zisk/cache without overwriting, where the
# prover looks for them: with them it skips ROM_SETUP, which takes about a minute and a half here. A
# bundle without asm-cache (prepared with --no-asm-check) makes the prover build them.
#
# ZisK's files for a job go in ~/work/zisk-<job>. Each run prints info first and writes
# its log in a directory of its own, ~/work/runs/zisk-<job>-<start time>. prove also
# writes there log.timed (the log with the time of each line), the samples every 500 ms of the
# GPU (gpu.csv) and of the container's memory, CPU and disk (mem.csv, cpu.csv, disk.csv), every 2 s
# of /dev/shm, where the assembly emulator's traces are, split into its minimal trace and memory
# operations (shm.csv), each process's CPU, memory and disk I/O every 5 s (pidstat.log), and the
# machine's state before and after (before.txt, after.txt: the GPU, disk, kernel messages and
# out-of-memory kills, which are the evidence of a crash). After the run it prints the wall time,
# the largest process, the peaks, the exit status with the signal that killed it, and a row for the
# whole run; runpod_stages.sh, which runs on the pod or on a copy of the run's directory, prints the
# same row per stage.
set -euo pipefail
# Input paths are relative to the caller's directory, so the script does not cd.
here=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
source "$here/runpod_lib.sh"

# hwloc's OpenGL plugin, which Open MPI loads, probes X displays on TCP ports 6000 and up. A host
# whose proxy listens on one of them (vast.ai exposes 6006) accepts the connection and never answers
# the X11 handshake, which stalls every prover start, `setup`'s included, for about 240 s.
export HWLOC_COMPONENTS=-gl

zisk_version=1.4.0-alpha
# ziskemu links LLVM's OpenMP (libomp5), the provers GNU's (libgomp1).
# libgmp-dev: --asm compiles ZisK's assembly emulator on the machine, which links -lgmp -lgmpxx.
packages=(libopenmpi-dev libgmp10 libgmp-dev libsodium23 libgomp1 libomp5 curl ca-certificates time
  tmux htop sysstat rsync)
tool=$here/bin/aztec-zisk

if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi
export PATH=$HOME/.zisk/bin:$PATH

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

[ $# -ge 1 ] || usage
cmd=$1
shift

job=
cpu=0
mpi=1
thp=0
poseidon1=0
ziskup_args=()
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --job)
      job=${2:?--job needs a name}
      shift
      ;;
    --mpi)
      mpi=${2:?--mpi needs a number of processes}
      args+=(--mpi "$mpi")
      shift
      ;;
    --cpu) cpu=1 ;;
    --thp) thp=1 ;;
    --poseidon1)
      poseidon1=1
      ziskup_args+=(--poseidon1)
      ;;
    *) args+=("$1") ;;
  esac
  shift
done

function as_root {
  if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo "$@"; fi
}

# Puts the bundle's assembly emulator binaries in ZisK's cache, keeping any file already there.
function install_asm_cache {
  local cache=$HOME/.zisk/cache
  if [ ! -d "$here/asm-cache" ]; then
    echo "asm-cache: none in this bundle, so the prover builds the assembly emulator (ROM_SETUP)"
    return 0
  fi
  mkdir -p "$cache"
  cp --update=none "$here"/asm-cache/* "$cache"/
  echo "asm-cache: $(find "$here/asm-cache" -type f | wc -l) files ($(du -sh "$here/asm-cache" | cut -f1)) of the bundle are in $cache"
}

# The number of GPUs the prover would see: CUDA_VISIBLE_DEVICES's entries when it is set, else
# nvidia-smi's list.
function visible_gpus {
  local ids
  if [ -n "${CUDA_VISIBLE_DEVICES+set}" ]; then
    IFS=, read -ra ids <<<"$CUDA_VISIBLE_DEVICES"
    echo "${#ids[@]}"
  elif command -v nvidia-smi >/dev/null; then
    nvidia-smi -L 2>/dev/null | grep -c '^GPU ' || true
  else
    echo 0
  fi
}

function timestamped {
  while IFS= read -r line; do printf '%s %s\n' "$(date +%T)" "$line"; done
}

function info {
  runpod_info
  if command -v cargo-zisk-dev >/dev/null; then
    local build=CPU
    if cargo-zisk-dev prove --help | grep -- '--gpu' >/dev/null; then build=GPU; fi
    echo "ZisK: $(cargo-zisk-dev --version), $build build"
    local key
    for key in provingKey provingKey-poseidon1; do
      echo "$key: $(cat "$HOME/.zisk/.ziskup-$key" 2>/dev/null || echo 'not installed by ziskup.sh')"
    done
    if [ -d "$HOME/.zisk/provingKeySnark" ]; then
      echo "SNARK proving key: $HOME/.zisk/provingKeySnark"
    else
      echo "SNARK proving key: missing (run setup)"
    fi
  else
    echo "ZisK: not installed (run setup)"
  fi
}

function install_packages {
  local missing=() package
  for package in "${packages[@]}"; do
    dpkg -s "$package" >/dev/null 2>&1 || missing+=("$package")
  done
  if [ ${#missing[@]} -gt 0 ]; then
    echo "installing ${missing[*]}"
    as_root apt-get update -q
    as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends \
      "${missing[@]}"
  fi
}

# Runs no `check-setup --snark` (73 s on a 3090 pod), which checks the keys and writes the
# aggregation circuits' GPU const files (60 .const_gpu files, 6.2 GB, in ~/.zisk/provingKey): the
# first proof on a machine writes the same files itself when they are missing
# (REGENERATING_VADCOP_CONST_POLS, 18 s of its initialization on an A40); later proofs reuse them.
function setup {
  local start apt_log apt_pid status=0
  start=$(date +%s)
  apt_log=$(mktemp)
  if command -v curl >/dev/null; then
    install_packages >"$apt_log" 2>&1 &
    apt_pid=$!
    "$here/ziskup.sh" --version "$zisk_version" "${ziskup_args[@]}" --no-const-trees 2>&1 \
      | timestamped || status=$?
    wait "$apt_pid" || status=1
  elif install_packages >"$apt_log" 2>&1; then
    "$here/ziskup.sh" --version "$zisk_version" "${ziskup_args[@]}" --no-const-trees 2>&1 \
      | timestamped || status=$?
  else
    status=1
  fi
  sed 's/^/apt: /' "$apt_log" | timestamped
  rm -f "$apt_log"
  [ "$status" -eq 0 ] || return "$status"
  "$here/ziskup.sh" --version "$zisk_version" "${ziskup_args[@]}" 2>&1 | timestamped
  echo "setup: $(($(date +%s) - start)) s"
  info
}

case "$cmd" in
  setup)
    dir=$(runpod_run_dir zisk-setup)
    runpod_logged "$dir" setup
    ;;
  info)
    info
    ;;
  execute | prove)
    runpod_bundle_job "$here" "$job"
    label=zisk-$name
    threads=$(runpod_cpus)
    if [ "$cmd" = prove ] && [ "$mpi" -gt 1 ]; then
      threads=$((threads / mpi > 0 ? threads / mpi : 1))
      # mpirun refuses to start as root without these.
      export OMPI_ALLOW_RUN_AS_ROOT=1 OMPI_ALLOW_RUN_AS_ROOT_CONFIRM=1
    fi
    export RAYON_NUM_THREADS=$threads OMP_NUM_THREADS=$threads
    dir=$(runpod_run_dir "$label")
    runpod_logged "$dir" info
    status=0
    if [ "$cmd" = execute ]; then
      runpod_logged "$dir" ziskemu -e "$elf" -i "$input" -m -o "$dir/outputs.bin" || status=$?
      runpod_check_outputs "$here" "$name" "$dir" || status=1
    else
      tool_args=(--elf "$elf" --input "$input" --work-dir "$HOME/work/$label")
      [ "$cpu" -eq 1 ] || tool_args+=(--gpu)
      if [ "$poseidon1" -eq 1 ]; then
        for key in provingKey-poseidon1 provingKeySnark-poseidon1; do
          if [ ! -d "$HOME/.zisk/$key" ]; then
            echo "no ~/.zisk/$key: run setup --poseidon1" >&2
            exit 1
          fi
        done
        tool_args+=(--proving-key "$HOME/.zisk/provingKey-poseidon1"
          --proving-key-snark "$HOME/.zisk/provingKeySnark-poseidon1")
      fi
      if [[ " ${args[*]} " == *" --asm "* ]]; then
        install_asm_cache | tee -a "$dir/log"
      fi
      launcher=()
      if [ "$thp" -eq 0 ]; then
        # prctl is syscall 157 on x86_64 and PR_SET_THP_DISABLE option 41; perl-base is in every
        # Ubuntu, python3 is not.
        no_thp='syscall(157, 41, 1, 0, 0, 0) == 0 or die "prctl(PR_SET_THP_DISABLE): $!\n"; '
        no_thp+='exec @ARGV or die "exec $ARGV[0]: $!\n"'
        launcher=(perl -e "$no_thp" --)
        echo "transparent huge pages: disabled for the prover (--thp keeps them)" \
          | tee -a "$dir/log"
      fi
      gpus=$(visible_gpus)
      if [ "$cpu" -eq 0 ] && [ "$mpi" -eq 1 ] && [ "$gpus" -gt 1 ]; then
        shim=$here/lib/cuda_peer_shim.so
        if [ -f "$shim" ]; then
          launcher+=(env "LD_PRELOAD=$shim${LD_PRELOAD:+:$LD_PRELOAD}" CUDA_SHIM_NO_P2P=1 CUDA_SHIM_LOG_PEER=1)
          echo "peer access: hidden from the prover ($gpus GPUs in one process, lib/cuda_peer_shim.so)" \
            | tee -a "$dir/log"
        else
          echo "peer access: NOT hidden ($gpus GPUs in one process, but this bundle has no lib/cuda_peer_shim.so)" \
            | tee -a "$dir/log"
        fi
      fi
      runpod_measured "$dir" "${launcher[@]}" "$tool" prove "${tool_args[@]}" "${args[@]}" || status=$?
    fi
    runpod_check_cost "$here" steps "$name" "$dir/log" || status=1
    exit "$status"
    ;;
  *)
    usage
    ;;
esac
