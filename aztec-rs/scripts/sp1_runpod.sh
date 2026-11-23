#!/usr/bin/env bash
# Proves the honk-epoch program with SP1's GPU prover on a RunPod pod, or any x86_64 machine with
# Ubuntu 24.04 and an NVIDIA GPU of at least 20 GB. It runs from the directory sp1_runpod_prepare.sh
# writes on the dev host, which holds this script, the host tool, the honk-epoch program's ELF and
# the epochs' input files. SP1 has no chonk-epoch program.
#
#   sp1_runpod.sh setup [--no-circuits]
#   sp1_runpod.sh info
#   sp1_runpod.sh execute --epoch <name>
#   sp1_runpod.sh prove --epoch <name> [--mode core|compressed|plonk|groth16] [-o proof.bin] [--cpu]
#                       [-v | -vv]
#
# setup installs, as root or with sudo, and can be run again: the apt packages (curl, time, lsof,
# xz-utils, and tmux, htop, sysstat and rsync, to watch a run and copy its logs); Succinct's
# prebuilt sp1-gpu-server 6.10.0 in ~/.sp1/bin, where the SDK looks for it, checked against its
# sha256, unless the one there prints that version (the SDK would download a missing one, and stop
# a different version through systemd, which a pod lacks); and, if the
# system has no CUDA 12 runtime of 12.8 or newer (libcudart.so.12, which the server loads),
# NVIDIA's redistributable 12.8 runtime in ~/.sp1/cudart, which execute and prove put on
# LD_LIBRARY_PATH. It then checks that the server finds every library; downloads SP1's PLONK and
# Groth16 circuit artifacts (v6.1.0, 2.3 GB and 6.2 GB) into ~/.sp1/circuits/plonk and
# ~/.sp1/circuits/groth16, where the server would otherwise download them on the first proof of
# each kind, unless --no-circuits is given (core and compressed proofs don't use them, and they
# were 317 of setup's 336 seconds on a 3090 pod); and remounts a /dev/shm under 8 GB, where SP1's
# executor maps the guest's memory, to half the RAM if it can.
#
# info prints the machine as zisk_runpod.sh's does, plus the CUDA version of the driver (it fails
# below 12.8), the libcudart.so.12 the server loads, whether /tmp allows executables (SP1's
# executor runs its runner from there), the sp1_* files in /dev/shm, and the server's version.
#
# execute runs the honk-epoch program on the input file of --epoch (inputs/<name>.input.bin) in
# SP1's executor, compares its public values with the expected output (inputs/<name>.expected-output.bin),
# which the dev host made by running the program natively, and its cycles with those BUILD_INFO
# records from the dev host. prove proves it (`--mode core`, one proof per shard, by default;
# `compressed` adds the recursion into one proof; `plonk` wraps that in the PLONK proof SP1's
# verifier contract takes, which the server makes with the gnark it links; `groth16` wraps it in a
# Groth16 proof, which the server also makes on the CPU), verifies the proof and compares its public
# values; -o saves it. It uses the GPU (SP1_PROVER=cuda: the SDK starts sp1-gpu-server, which
# executes on the CPU and proves on the GPU, one shard at a time) and sets no sharding variables:
# the server sizes its shards to the GPU's memory, and takes FULL_SIZE_SHARDS, HEIGHT_THRESHOLD and
# SP1_WORKER_* from the caller's environment, which prove prints. --cpu proves with SP1's CPU prover
# instead, with sp1.sh's sharding: ELEMENT_THRESHOLD = 48 * 2^21, HEIGHT_THRESHOLD = SHARD_SIZE =
# 2^21, but not for plonk or groth16, whose gnark the CPU prover runs in Docker. -v sets
# RUST_LOG=info, which the server follows too; -vv adds sp1_prover=debug, which times each shard.
# Before a run, it removes the sp1_* files in /dev/shm that no process has open, which a killed run
# leaves behind.
#
# Each run prints info first and writes its log in a directory of its own,
# ~/work/runs/sp1-<epoch>-<start time>. prove also writes there log.timed (the log with the time of
# each line), the samples every 500 ms of the GPU (gpu.csv) and of the container's memory, CPU and
# disk (mem.csv, cpu.csv, disk.csv), which cover both processes of the prover, the tool and the
# server, every 2 s /dev/shm, where the executor maps its trace and the guest's memory (shm.csv),
# each process's CPU, memory and disk I/O every 5 s (pidstat.log), and the machine's state
# before and after (before.txt, after.txt: the GPU, disk, kernel messages and out-of-memory kills,
# which are the evidence of a crash). After the run it prints the wall time, the largest process,
# the peaks, the exit status with the signal that killed it, and a row for the whole run;
# runpod_stages.sh prints the same row per stage.
set -euo pipefail
# Input and output paths are relative to the caller's directory, so the script does not cd.
here=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
source "$here/runpod_lib.sh"

sp1_version=6.10.0
server_url=https://github.com/succinctlabs/sp1/releases/download/v$sp1_version/sp1_gpu_server_v${sp1_version}_x86_64.tar.gz
server_sha256=20ee4b96fa6e5a2ce8a9da523ee42b75c698658ae1d4366e57b52bdd642f1bdb
cudart_url=https://developer.download.nvidia.com/compute/cuda/redist/cuda_cudart/linux-x86_64/cuda_cudart-linux-x86_64-12.8.90-archive.tar.xz
cudart_sha256=8d566b5fe745c46842dc16945cf36686227536decd2302c372be86da37faca68
# SP1 6.10.0's circuit artifacts (its SP1_CIRCUIT_VERSION), where the SDK and the server look for them.
circuit_version=v6.1.0
circuit_url=https://sp1-circuits.s3-us-east-2.amazonaws.com
plonk_dir=${SP1_PLONK_CIRCUIT_PATH:-$HOME/.sp1/circuits/plonk}/$circuit_version
groth16_dir=${SP1_GROTH16_CIRCUIT_PATH:-$HOME/.sp1/circuits/groth16}/$circuit_version
packages=(curl ca-certificates time lsof xz-utils tmux htop sysstat rsync)
server=$HOME/.sp1/bin/sp1-gpu-server
cudart=$HOME/.sp1/cudart
tool=$here/bin/aztec-sp1

if [ -d "$cudart/lib" ]; then
  export LD_LIBRARY_PATH=$cudart/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}
fi

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

[ $# -ge 1 ] || usage
cmd=$1
shift

epoch=
cpu=0
circuits=1
verbose=0
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --epoch)
      epoch=${2:?--epoch needs a name}
      shift
      ;;
    --cpu) cpu=1 ;;
    --no-circuits) circuits=0 ;;
    -v) verbose=1 ;;
    -vv) verbose=2 ;;
    *) args+=("$1") ;;
  esac
  shift
done

function as_root {
  if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo "$@"; fi
}

# The libcudart.so.12 the loader finds, and its version from the file's name, such as 12.8.90.
function system_cudart {
  local path
  path=$(ldconfig -p | awk '$1 == "libcudart.so.12" && p == "" { p = $NF } END { print p }')
  [ -n "$path" ] || return 0
  echo "$path $(basename "$(realpath "$path")" | sed -n 's/^libcudart\.so\.//p')"
}

# Whether the CUDA runtime $1 (a version such as 12.8.90) is 12.8 or newer within 12.x.
function cudart_new_enough {
  [[ $1 == 12.* ]] && runpod_version_at_least 12.8 "$1"
}

function server_version {
  if [ -x "$server" ]; then "$server" --version 2>/dev/null | awk 'NR == 1' || true; fi
}

function info {
  runpod_info
  local driver_cuda loaded
  if command -v nvidia-smi >/dev/null; then
    driver_cuda=$(nvidia-smi | awk -F'CUDA Version: *' 'NF > 1 && v == "" { split($2, a, " "); v = a[1] }
      END { print v }')
    echo "driver's CUDA version: ${driver_cuda:-unknown}"
  fi
  loaded=$(ldd "$server" 2>/dev/null | awk '/libcudart.so.12/ { print $3 }' || true)
  if [ -n "$loaded" ]; then
    echo "libcudart.so.12 for the server: $loaded ($(basename "$(realpath "$loaded")"))"
  else
    loaded=$(system_cudart || true)
    echo "libcudart.so.12 on the system: ${loaded:-none}"
  fi
  if findmnt -no OPTIONS -T "${TMPDIR:-/tmp}" | grep -w noexec >/dev/null; then
    echo "${TMPDIR:-/tmp} does not allow executables, which SP1's executor needs" >&2
  fi
  echo "sp1_* files in /dev/shm: $(find /dev/shm -maxdepth 1 -name '*sp1_*' | wc -l)"
  echo "sp1-gpu-server: $(server_version || true)"
  local kind dir
  for kind in plonk groth16; do
    dir=${kind}_dir
    if [ -f "${!dir}/.complete" ]; then
      echo "$kind circuit artifacts: ${!dir}"
    else
      echo "$kind circuit artifacts: missing (run setup without --no-circuits for ${kind} proofs)"
    fi
  done
  if [ -n "${driver_cuda:-}" ] && ! runpod_version_at_least 12.8 "$driver_cuda"; then
    echo "the driver's CUDA $driver_cuda is older than 12.8, which sp1-gpu-server needs" >&2
    return 1
  fi
}

# Installs the circuit artifacts of the kind $1 (plonk or groth16) into the directory $2, unless
# it is there. The SDK reads a directory with .complete as installed, so the archive is unpacked
# beside it first.
function install_circuit {
  local kind=$1 dir=$2
  if [ -f "$dir/.complete" ]; then
    return 0
  fi
  echo "$(date +%T) downloading SP1's $kind circuit artifacts $circuit_version"
  rm -rf "$dir.incomplete"
  mkdir -p "$dir.incomplete"
  curl -fsSL "$circuit_url/$circuit_version-$kind.tar.gz" | tar -xz --no-same-owner -C "$dir.incomplete"
  touch "$dir.incomplete/.complete"
  rm -rf "$dir"
  mv "$dir.incomplete" "$dir"
  echo "$(date +%T) $kind circuit artifacts: $dir ($(du -sh "$dir" | cut -f1))"
}

function setup {
  local missing=() package start tmp found
  start=$(date +%s)
  for package in "${packages[@]}"; do
    dpkg -s "$package" >/dev/null 2>&1 || missing+=("$package")
  done
  if [ ${#missing[@]} -gt 0 ]; then
    echo "installing ${missing[*]}"
    as_root apt-get update
    as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      "${missing[@]}"
  fi
  tmp=$(mktemp -d)
  if ! server_version | grep -F "$sp1_version" >/dev/null; then
    echo "downloading sp1-gpu-server $sp1_version"
    curl -fL --progress-bar "$server_url" -o "$tmp/server.tar.gz"
    echo "$server_sha256  $tmp/server.tar.gz" | sha256sum -c -
    mkdir -p "$tmp/server" "$(dirname "$server")"
    tar -xzf "$tmp/server.tar.gz" -C "$tmp/server"
    found=$(find "$tmp/server" -type f -name sp1-gpu-server -print -quit)
    [ -n "$found" ] || { echo "no sp1-gpu-server in $server_url" >&2; return 1; }
    install -m 755 "$found" "$server"
  fi
  local system
  system=$(system_cudart || true)
  if ! cudart_new_enough "${system##* }" && [ ! -d "$cudart/lib" ]; then
    echo "no CUDA 12 runtime of 12.8 or newer on the system (${system:-none}): installing NVIDIA's 12.8.90 in $cudart"
    curl -fL --progress-bar "$cudart_url" -o "$tmp/cudart.tar.xz"
    echo "$cudart_sha256  $tmp/cudart.tar.xz" | sha256sum -c -
    mkdir -p "$cudart"
    tar -xJf "$tmp/cudart.tar.xz" -C "$cudart" --strip-components=1
    export LD_LIBRARY_PATH=$cudart/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}
  fi
  rm -rf "$tmp"
  if [ "$circuits" -eq 1 ]; then
    install_circuit plonk "$plonk_dir"
    install_circuit groth16 "$groth16_dir"
  else
    echo "not installing SP1's PLONK and Groth16 circuit artifacts (--no-circuits): only core and compressed proofs will work"
  fi
  # SP1's executor maps the guest's memory in /dev/shm: 1.5 GB for epoch-32, more than 2 GB for
  # epoch-72, and the server may run several executors. A tmpfs takes memory only as it fills.
  local shm_kb ram_kb
  shm_kb=$(df -k --output=size /dev/shm | tail -n 1)
  if [ "$shm_kb" -lt $((8 * 1024 * 1024)) ]; then
    ram_kb=$(awk '/^MemTotal/ { print $2 }' /proc/meminfo)
    if as_root mount -o remount,size=$((ram_kb / 2))k /dev/shm; then
      echo "/dev/shm remounted to half the RAM: $(runpod_df /dev/shm)"
    else
      echo "/dev/shm ($(runpod_df /dev/shm)) is under 8 GB and cannot be remounted larger:" \
        "SP1's executor may crash with SIGBUS on the larger epochs" >&2
    fi
  fi
  if ldd "$server" | grep 'not found'; then
    echo "sp1-gpu-server misses the libraries above" >&2
    return 1
  fi
  echo "setup: $(($(date +%s) - start)) s"
  info
}

# Removes the files of SP1's executors in /dev/shm that no process has open.
function clean_shm {
  local file removed=0
  if ! command -v lsof >/dev/null; then
    echo "no lsof (run setup): /dev/shm is not cleaned"
    return
  fi
  for file in /dev/shm/sp1_* /dev/shm/sem.sp1_*; do
    [ -e "$file" ] || continue
    if ! lsof "$file" >/dev/null 2>&1; then
      rm -f "$file"
      removed=$((removed + 1))
    fi
  done
  [ "$removed" -eq 0 ] || echo "removed $removed stale sp1_* files from /dev/shm"
}

# Compares the cycles in the log $1 with BUILD_INFO's for the epoch of this run.
function check_cycles {
  local log=$1 key cycles expected
  key="cycles $(basename "$epoch")"
  cycles=$(sed -n 's/^cycles: \([0-9]*\).*/\1/p' "$log" | tail -n 1)
  expected=$(awk -v k="$key" 'index($0, k " ") == 1 { print $NF }' "$here/BUILD_INFO" 2>/dev/null)
  if [ -z "$expected" ]; then
    echo "cycles: BUILD_INFO has none for $key" | tee -a "$log"
  elif [ "$cycles" = "$expected" ]; then
    echo "cycles: equal to BUILD_INFO's ($expected)" | tee -a "$log"
  else
    echo "cycles: ${cycles:-none}, DIFFER from BUILD_INFO's $expected" | tee -a "$log"
    return 1
  fi
}

case "$cmd" in
  setup)
    dir=$(runpod_run_dir sp1-setup)
    runpod_logged "$dir" setup
    ;;
  info)
    info
    ;;
  execute | prove)
    [ -n "$epoch" ] || usage
    case "$verbose" in
      1) export RUST_LOG=info ;;
      2) export RUST_LOG=info,sp1_prover=debug ;;
    esac
    dir=$(runpod_run_dir "sp1-$(basename "$epoch")")
    runpod_logged "$dir" info
    clean_shm | tee -a "$dir/log"
    status=0
    if [ "$cmd" = execute ]; then
      runpod_logged "$dir" "$tool" execute --elf "$here/elf/honk-epoch.elf" \
        --input "$here/inputs/$epoch.input.bin" \
        --expected-output "$here/inputs/$epoch.expected-output.bin" "${args[@]}" || status=$?
      check_cycles "$dir/log" || status=1
    else
      if [ "$cpu" -eq 1 ]; then
        if [[ " ${args[*]} " == *" plonk "* || " ${args[*]} " == *" groth16 "* ]]; then
          echo "--cpu cannot make a PLONK or Groth16 proof here: SP1's CPU prover runs gnark in Docker" >&2
          exit 1
        fi
        export SP1_PROVER=cpu
        export ELEMENT_THRESHOLD=${ELEMENT_THRESHOLD:-$((48 << 21))}
        export HEIGHT_THRESHOLD=${HEIGHT_THRESHOLD:-$((1 << 21))}
        export SHARD_SIZE=${SHARD_SIZE:-$((1 << 21))}
      else
        export SP1_PROVER=cuda
      fi
      settings=$(env | grep -E '^(SP1_PROVER|FULL_SIZE_SHARDS|ELEMENT_THRESHOLD|HEIGHT_THRESHOLD|SHARD_SIZE|SP1_WORKER_[A-Z_]*|RUST_LOG)=' \
        | sort | paste -sd' ' || true)
      echo "prover settings: $settings" | tee -a "$dir/log"
      runpod_measured "$dir" "$tool" prove --elf "$here/elf/honk-epoch.elf" \
        --input "$here/inputs/$epoch.input.bin" \
        --expected-output "$here/inputs/$epoch.expected-output.bin" "${args[@]}" || status=$?
    fi
    exit "$status"
    ;;
  *)
    usage
    ;;
esac
