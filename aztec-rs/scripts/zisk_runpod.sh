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
#   zisk_runpod.sh serve [--gpus-per-worker <n>] [--poseidon1] [--thp] [-v...]
#                        [<zisk-worker options>]
#   zisk_runpod.sh prove --remote [--job <name>] (--aggregate [--minimal] | --pilfflonk)
#   zisk_runpod.sh status
#   zisk_runpod.sh stop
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
# serve starts ZisK's long-running prover (ZISK_PRODUCTION_SETUP.md), which loads the proving key,
# the SNARK key and the VRAM plan once and keeps them, where each prove starts a prover: a
# zisk-coordinator, which needs no GPU, and one zisk-worker on every GPU, as one prove process
# proves on them, with the same THP setting and, on several GPUs, the same peer-access shim.
# --gpus-per-worker <n> instead starts a worker per n GPUs (CUDA_VISIBLE_DEVICES), each with its
# share of the CPUs and its own emulation (as --mpi, about 23 GB more host memory per worker); a
# job uses every worker. A worker proves on the GPU with the assembly emulator (the bundle's
# asm-cache installed first), --unlock-mapped-memory and the SNARK key loaded at its start, with
# --poseidon1's keys if given, and takes -v and zisk-worker's other options (--minimal-memory,
# --number-threads-witness, ...). Each process runs in a restart loop in a session of its own,
# which outlives the SSH connection, in the run directory ~/work/runs/zisk-serve-<start time>,
# which ~/work/serve links to: coordinator.log and worker-<i>.log, the coordinator's configuration
# (its phase timeouts raised from 300 s for execute and contributions, which a 1.78 G-step epoch
# exceeds, to 1800 s, and from 600 s for the inner proofs to 3600 s) and the processes' pids.
# The coordinator's client API (port 7000) and metrics (9090, /metrics and /health) listen on
# 127.0.0.1; its workers' port, 50051, listens on every interface whatever its configuration says
# (ZisK 1.4.0-alpha), so it must not be exposed (RunPod exposes only the ports mapped in its
# console). serve waits until every worker has loaded the keys and connected, then runs
# `cargo-zisk remote setup` for each ELF of the bundle. status prints the processes and the
# workers' states; stop stops the workers, each of which cancels its job and removes its shared
# memory, then the coordinator.
#
# prove --remote proves on serve's workers instead of starting a prover: `cargo-zisk remote setup`
# (nothing to do when the ELF is set up), `cargo-zisk remote prove`, which always aggregates, so
# it takes --aggregate [--minimal] or --pilfflonk and none of the prover's options, which went to
# serve, then `cargo-zisk verify` of the proof, ~/work/zisk-<job>/proof.bin. Its run directory,
# ~/work/runs/zisk-<job>-remote-<start time>, holds what prove's does, with the coordinator's and
# the workers' log lines of the job in log and log.timed; the steps are the client's (`Proof
# generated in <s>s, steps: <n>`), and the largest resident process in its summary is the
# client, not the worker, whose memory is in pidstat.log and mem.csv.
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

serve_dir=$HOME/work/serve
cluster_url=http://127.0.0.1:50051
metrics_url=http://127.0.0.1:9090
# cargo-zisk remote's default, localhost, may resolve to ::1, where the coordinator does not listen.
export ZISK_COORDINATOR_URL=http://127.0.0.1:7000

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
remote=0
gpus_per_worker=
ziskup_args=()
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --job)
      job=${2:?--job needs a name}
      shift
      ;;
    --gpus-per-worker)
      gpus_per_worker=${2:-}
      if ! [[ $gpus_per_worker =~ ^[1-9][0-9]*$ ]]; then
        echo "--gpus-per-worker needs a number of GPUs" >&2
        exit 1
      fi
      shift
      ;;
    --remote) remote=1 ;;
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

# Prints the GPUs the prover would see, one per line: CUDA_VISIBLE_DEVICES's entries when it is set,
# else nvidia-smi's indexes.
function gpu_ids {
  local ids id
  if [ -n "${CUDA_VISIBLE_DEVICES+set}" ]; then
    IFS=, read -ra ids <<<"$CUDA_VISIBLE_DEVICES"
    for id in "${ids[@]}"; do echo "$id"; done
  elif command -v nvidia-smi >/dev/null; then
    nvidia-smi --query-gpu=index --format=csv,noheader 2>/dev/null || true
  fi
}

function visible_gpus {
  gpu_ids | wc -l
}

# Sets launcher, what a prover on $1 GPUs in one process runs under: with transparent huge pages
# disabled unless --thp is given, and on several GPUs with lib/cuda_peer_shim.so preloaded. Appends
# what it chose to the log $2.
function prover_launcher {
  local gpus=$1 log=$2 no_thp shim=$here/lib/cuda_peer_shim.so
  launcher=()
  if [ "$thp" -eq 0 ]; then
    # prctl is syscall 157 on x86_64 and PR_SET_THP_DISABLE option 41; perl-base is in every
    # Ubuntu, python3 is not.
    no_thp='syscall(157, 41, 1, 0, 0, 0) == 0 or die "prctl(PR_SET_THP_DISABLE): $!\n"; '
    no_thp+='exec @ARGV or die "exec $ARGV[0]: $!\n"'
    launcher=(perl -e "$no_thp" --)
    echo "transparent huge pages: disabled for the prover (--thp keeps them)" | tee -a "$log"
  fi
  if [ "$gpus" -gt 1 ]; then
    if [ -f "$shim" ]; then
      launcher+=(env "LD_PRELOAD=$shim${LD_PRELOAD:+:$LD_PRELOAD}" CUDA_SHIM_NO_P2P=1 CUDA_SHIM_LOG_PEER=1)
      echo "peer access: hidden from the prover ($gpus GPUs in one process, lib/cuda_peer_shim.so)" \
        | tee -a "$log"
    else
      echo "peer access: NOT hidden ($gpus GPUs in one process, but this bundle has no lib/cuda_peer_shim.so)" \
        | tee -a "$log"
    fi
  fi
}

# Sets keys, the prover's options for the Poseidon1 keys with --poseidon1, else none (the default
# blake3 keys). Fails when they are not installed.
function key_args {
  local key
  keys=()
  [ "$poseidon1" -eq 1 ] || return 0
  for key in provingKey-poseidon1 provingKeySnark-poseidon1; do
    if [ ! -d "$HOME/.zisk/$key" ]; then
      echo "no ~/.zisk/$key: run setup --poseidon1" >&2
      return 1
    fi
  done
  keys=(--proving-key "$HOME/.zisk/provingKey-poseidon1"
    --proving-key-snark "$HOME/.zisk/provingKeySnark-poseidon1")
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

# Runs the command $4... again whenever it exits, until it exits with status 0 (as the worker and
# the coordinator do when stopped by a signal) or the file $3 exists. Writes its own pid in the file
# $1 and the command's in $2. start_looped runs it in a `bash -c` of its own, so it uses nothing
# else of this script.
function restart_loop {
  local loop_file=$1 pid_file=$2 stop_file=$3 child status
  shift 3
  echo "$$" >"$loop_file"
  while [ ! -e "$stop_file" ]; do
    echo "== $(date -u +%Y-%m-%dT%H:%M:%SZ) start: $*"
    "$@" &
    child=$!
    echo "$child" >"$pid_file"
    status=0
    wait "$child" || status=$?
    echo "== $(date -u +%Y-%m-%dT%H:%M:%SZ) exit status $status"
    [ "$status" -ne 0 ] || break
    sleep 5
  done
}

# Starts restart_loop of the command $3... in the serve directory $1, in a session of its own, so
# that it outlives the SSH connection, with its output in <$1>/<$2>.log and its pids in <$2>.loop
# and <$2>.pid.
function start_looped {
  local dir=$1 name=$2
  shift 2
  (
    cd "$dir"
    exec setsid bash -c "$(declare -f restart_loop); restart_loop \"\$@\"" restart_loop \
      "$dir/$name.loop" "$dir/$name.pid" "$dir/stopping" "$@"
  ) </dev/null >>"$dir/$name.log" 2>&1 &
}

# Whether serve's restart loop $1 (coordinator or a worker) is running.
function looped_alive {
  local loop
  loop=$(cat "$serve_dir/$1.loop" 2>/dev/null) && [ -n "$loop" ] && kill -0 "$loop" 2>/dev/null
}

# Prints serve's workers, one per line.
function serve_workers {
  awk '{ print $1 }' "$serve_dir/workers" 2>/dev/null || true
}

# Whether any of serve's restart loops is running.
function serve_running {
  local name
  for name in coordinator $(serve_workers); do
    if looped_alive "$name"; then return 0; fi
  done
  return 1
}

# Prints how many lines of serve's log $1 (coordinator or a worker) restart_loop wrote with the word
# $2: start or exit.
function loop_count {
  local n
  n=$(grep -c "^== .* $2" "$serve_dir/$1.log" 2>/dev/null) || true
  echo "${n:-0}"
}

# Prints each worker the coordinator knows and its state, from the coordinator's metrics; nothing
# when it does not answer.
function worker_states {
  { curl -sf --max-time 5 "$metrics_url/metrics" 2>/dev/null || true; } \
    | sed -n 's/^coordinator_worker_state{worker_id="\([^"]*\)"} \([0-9]*\)$/\1 \2/p'
}

function state_name {
  local names=(disconnected ready "setting up" computing recovering error "connected, no program set up")
  echo "${names[$1]:-state $1}"
}

# Waits at most $1 seconds until each of serve's workers is connected and idle: ready, or connected
# with no program set up, as a worker is before the first `remote setup`. Prints the states as they
# change. Fails, with the end of its log, when a worker exits three times meanwhile or its restart
# loop ends.
function wait_workers {
  local limit=$1 start=$SECONDS name state states shown line last= ready
  local -a names
  local -A exits
  mapfile -t names < <(serve_workers)
  for name in "${names[@]}"; do
    exits[$name]=$(loop_count "$name" exit)
  done
  while :; do
    states=$(worker_states)
    ready=0
    line=
    for name in "${names[@]}"; do
      state=$(awk -v n="$name" '$1 == n { print $2 }' <<<"$states")
      if [ "$state" = 1 ] || [ "$state" = 6 ]; then ready=$((ready + 1)); fi
      if [ -n "$state" ]; then shown=$(state_name "$state"); else shown=starting; fi
      line+="${line:+, }$name $shown"
      if [ "$(loop_count "$name" exit)" -ge $((${exits[$name]} + 3)) ] \
        || { [ -f "$serve_dir/$name.loop" ] && ! looped_alive "$name"; }; then
        echo "$name exited three times or stopped; the end of $serve_dir/$name.log:" >&2
        tail -n 20 "$serve_dir/$name.log" >&2
        return 1
      fi
    done
    if [ "$line" != "$last" ]; then
      echo "$(date +%T) workers: $line"
      last=$line
    fi
    [ "$ready" -lt ${#names[@]} ] || return 0
    if [ $((SECONDS - start)) -ge "$limit" ]; then
      echo "the workers were not ready after $limit s; their logs are in $serve_dir" >&2
      return 1
    fi
    sleep 2
  done
}

# Writes the coordinator's configuration in the directory $1: coordinator.toml, the server's, and
# coordinator-core.toml, the timeouts of a job's phases.
function write_coordinator_config {
  cat >"$1/coordinator.toml" <<EOF
[server]
host = "127.0.0.1"
port = 7000

[metrics]
host = "127.0.0.1"
port = 9090

[coordinator]
config_file = "$1/coordinator-core.toml"
port = 50051
EOF
  cat >"$1/coordinator-core.toml" <<EOF
[coordinator]
execution_timeout_seconds = 1800
phase1_timeout_seconds = 1800
phase2_timeout_seconds = 3600
phase3_timeout_seconds = 1800
EOF
}

function serve {
  local dir n per workers threads i m slice name tool_name elf start=$SECONDS
  local -a ids slice_ids elfs worker_args env_args
  if serve_running; then
    echo "already serving ($(readlink -f "$serve_dir")): run stop first" >&2
    return 1
  fi
  for tool_name in zisk-coordinator zisk-worker cargo-zisk curl; do
    if ! command -v "$tool_name" >/dev/null; then
      echo "no $tool_name: run setup" >&2
      return 1
    fi
  done
  mapfile -t ids < <(gpu_ids)
  n=${#ids[@]}
  if [ "$n" -eq 0 ]; then
    echo "no GPU to serve on" >&2
    return 1
  fi
  per=${gpus_per_worker:-$n}
  workers=$(((n + per - 1) / per))
  threads=$(($(runpod_cpus) / workers))
  [ "$threads" -ge 1 ] || threads=1
  key_args
  for i in "${args[@]}"; do
    # A worker always uses the assembly emulator and unlocks its mappings; its --asm takes a path.
    case "$i" in
      --asm | --unlock-mapped-memory) ;;
      *) worker_args+=("$i") ;;
    esac
  done
  mapfile -t elfs < <(awk '$1 == "job" { print $3 }' "$here/BUILD_INFO" 2>/dev/null | sort -u)

  dir=$(runpod_run_dir zisk-serve)
  ln -sfn "$dir" "$serve_dir"
  runpod_logged "$dir" info
  install_asm_cache | tee -a "$dir/log"
  write_coordinator_config "$dir"
  start_looped "$dir" coordinator zisk-coordinator --config "$dir/coordinator.toml"
  for ((i = 0; i < 60; i++)); do
    curl -sf --max-time 2 "$metrics_url/health" >/dev/null 2>&1 && break
    sleep 1
  done
  if [ "$i" -eq 60 ]; then
    echo "the coordinator did not answer in 60 s; the end of $dir/coordinator.log:" >&2
    tail -n 20 "$dir/coordinator.log" >&2
    serve_stop >/dev/null
    return 1
  fi
  echo "coordinator: listening, log $serve_dir/coordinator.log" | tee -a "$dir/log"

  : >"$dir/workers"
  for ((i = 0; i < workers; i++)); do
    slice_ids=("${ids[@]:i*per:per}")
    m=${#slice_ids[@]}
    slice=$(IFS=,; echo "${slice_ids[*]}")
    name=worker-$i
    prover_launcher "$m" "$dir/log"
    env_args=(RAYON_NUM_THREADS="$threads" OMP_NUM_THREADS="$threads")
    [ "$workers" -eq 1 ] || env_args+=(CUDA_VISIBLE_DEVICES="$slice")
    start_looped "$dir" "$name" "${launcher[@]}" env "${env_args[@]}" zisk-worker --gpu --snark \
      --preload-snark --unlock-mapped-memory --coordinator-url "$cluster_url" --worker-id "$name" \
      --compute-capacity $((10 * m)) "${keys[@]}" "${worker_args[@]}"
    echo "$name $slice" >>"$dir/workers"
    echo "$name: GPUs $slice, $threads threads, log $serve_dir/$name.log" | tee -a "$dir/log"
  done
  if ! wait_workers 600 2>&1 | tee -a "$dir/log"; then
    echo "stopping" | tee -a "$dir/log"
    serve_stop | tee -a "$dir/log"
    return 1
  fi
  echo "workers ready: $((SECONDS - start)) s" | tee -a "$dir/log"
  for elf in "${elfs[@]}"; do
    i=$SECONDS
    runpod_logged "$dir" cargo-zisk remote setup -e "$here/elf/$elf" || return 1
    echo "remote setup of $elf: $((SECONDS - i)) s" | tee -a "$dir/log"
  done
  {
    echo "serving: $workers worker(s) on $n GPU(s), ready in $((SECONDS - start)) s; logs in $serve_dir"
    echo "prove with $here/zisk_runpod.sh prove --remote --job <name> --pilfflonk (or --aggregate)"
    echo "stop with $here/zisk_runpod.sh stop"
  } | tee -a "$dir/log"
}

function serve_status {
  local name pid state
  if [ ! -f "$serve_dir/workers" ]; then
    echo "not serving: no $serve_dir/workers"
    return 0
  fi
  echo "serve: $(readlink -f "$serve_dir")"
  for name in coordinator $(serve_workers); do
    if looped_alive "$name"; then
      pid=$(cat "$serve_dir/$name.pid" 2>/dev/null || echo -)
      echo "$name: running (pid $pid), started $(loop_count "$name" start) time(s), log $serve_dir/$name.log"
    else
      echo "$name: not running, log $serve_dir/$name.log"
    fi
  done
  worker_states | while read -r name state; do
    echo "coordinator: $name $(state_name "$state")"
  done
}

# Stops serve's restart loops $@: SIGTERM to each one's process, after which a worker cancels its
# job, stops its emulator processes and removes their shared memory; then SIGKILL to the session of
# any loop still running after 60 s.
function stop_looped {
  local name pid i
  local -a alive
  for name in "$@"; do
    pid=$(cat "$serve_dir/$name.pid" 2>/dev/null || true)
    if looped_alive "$name" && [ -n "$pid" ] && kill -TERM "$pid" 2>/dev/null; then
      echo "$name: stopping (pid $pid)"
    fi
  done
  for ((i = 0; i < 60; i++)); do
    alive=()
    for name in "$@"; do
      if looped_alive "$name"; then alive+=("$name"); fi
    done
    [ ${#alive[@]} -gt 0 ] || return 0
    sleep 1
  done
  for name in "${alive[@]}"; do
    echo "$name: still running after 60 s, killed (its shared memory in /dev/shm goes when a worker starts again)"
    kill -KILL -- "-$(cat "$serve_dir/$name.loop")" 2>/dev/null || true
  done
}

function serve_stop {
  local -a names
  if ! serve_running; then
    echo "not serving"
    return 0
  fi
  touch "$serve_dir/stopping"
  mapfile -t names < <(serve_workers)
  stop_looped "${names[@]}"
  stop_looped coordinator
  echo "stopped; logs in $(readlink -f "$serve_dir")"
}

# Proves the ELF $1 on the input file $2 into the proof file $3 on serve's workers, with
# `cargo-zisk remote prove`'s options $4..., and prints meanwhile the coordinator's and the workers'
# new log lines, each prefixed with its name except a single worker's.
function remote_prove {
  local elf=$1 input=$2 proof=$3 name status=0
  local -a names
  shift 3
  mapfile -t names < <(serve_workers)
  tail -n 0 -F --pid=$$ "$serve_dir/coordinator.log" 2>/dev/null | sed -u 's/^/[coordinator] /' &
  for name in "${names[@]}"; do
    if [ ${#names[@]} -eq 1 ]; then
      tail -n 0 -F --pid=$$ "$serve_dir/$name.log" 2>/dev/null &
    else
      tail -n 0 -F --pid=$$ "$serve_dir/$name.log" 2>/dev/null | sed -u "s/^/[$name] /" &
    fi
  done
  cargo-zisk remote setup -e "$elf" || status=$?
  if [ "$status" -eq 0 ]; then
    cargo-zisk remote prove -e "$elf" -i "$input" -o "$proof" "$@" || status=$?
  fi
  # The last lines the workers wrote before the client got the proof.
  sleep 1
  return "$status"
}

# prove --remote, of the job name, elf and input that runpod_bundle_job set.
function prove_remote {
  local dir proof arg aggregate=0 minimal=0 pilfflonk=0 status=0
  local -a mode
  for arg in "${args[@]}"; do
    case "$arg" in
      --aggregate) aggregate=1 ;;
      --minimal) minimal=1 ;;
      --pilfflonk) pilfflonk=1 ;;
      *)
        echo "prove --remote takes no $arg: the prover's options go to serve" >&2
        return 1
        ;;
    esac
  done
  if [ "$cpu" -eq 1 ] || [ "$mpi" -gt 1 ] || [ "$thp" -eq 1 ] || [ "$poseidon1" -eq 1 ]; then
    echo "prove --remote takes no --cpu, --mpi, --thp or --poseidon1: the prover's options go to serve" >&2
    return 1
  fi
  if [ $((aggregate + pilfflonk)) -ne 1 ] || { [ "$minimal" -eq 1 ] && [ "$aggregate" -eq 0 ]; }; then
    echo "prove --remote needs --aggregate [--minimal] or --pilfflonk: a worker always aggregates" >&2
    return 1
  fi
  [ "$pilfflonk" -eq 0 ] || mode=(--pilfflonk)
  [ "$minimal" -eq 0 ] || mode=(--minimal)
  if ! looped_alive coordinator; then
    echo "not serving: run serve first" >&2
    return 1
  fi
  dir=$(runpod_run_dir "$label-remote")
  runpod_logged "$dir" info
  wait_workers 600 2>&1 | tee -a "$dir/log" || return 1
  proof=$HOME/work/$label/proof.bin
  mkdir -p "$HOME/work/$label"
  rm -f "$proof"
  echo "remote: proving on the workers of $(readlink -f "$serve_dir"); the largest resident process below is the client" \
    | tee -a "$dir/log"
  runpod_measured "$dir" "$here/zisk_runpod.sh" _remote_prove "$elf" "$input" "$proof" "${mode[@]}" \
    --metadata "job=$name" || status=$?
  if [ "$status" -eq 0 ]; then
    runpod_logged "$dir" cargo-zisk verify -p "$proof" || status=$?
  fi
  runpod_check_cost "$here" steps "$name" "$dir/log" || status=1
  return "$status"
}

case "$cmd" in
  setup)
    dir=$(runpod_run_dir zisk-setup)
    runpod_logged "$dir" setup
    ;;
  info)
    info
    ;;
  serve)
    if [ -n "$job" ] || [ "$remote" -eq 1 ] || [ "$cpu" -eq 1 ] || [ "$mpi" -gt 1 ]; then
      echo "serve sets up every job's ELF and proves on the GPUs: no --job, --remote, --cpu or --mpi" >&2
      exit 1
    fi
    serve
    ;;
  status)
    serve_status
    ;;
  stop)
    serve_stop
    ;;
  _remote_prove)
    remote_prove "${args[@]}"
    ;;
  execute | prove)
    if [ -n "$gpus_per_worker" ] || { [ "$remote" -eq 1 ] && [ "$cmd" = execute ]; }; then
      echo "--gpus-per-worker is serve's, --remote prove's" >&2
      exit 1
    fi
    runpod_bundle_job "$here" "$job"
    label=zisk-$name
    if [ "$cmd" = prove ] && [ "$remote" -eq 1 ]; then
      status=0
      prove_remote || status=$?
      exit "$status"
    fi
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
      key_args
      tool_args+=("${keys[@]}")
      if [[ " ${args[*]} " == *" --asm "* ]]; then
        install_asm_cache | tee -a "$dir/log"
      fi
      gpus=1
      if [ "$cpu" -eq 0 ] && [ "$mpi" -eq 1 ]; then gpus=$(visible_gpus); fi
      prover_launcher "$gpus" "$dir/log"
      runpod_measured "$dir" "${launcher[@]}" "$tool" prove "${tool_args[@]}" "${args[@]}" || status=$?
    fi
    runpod_check_cost "$here" steps "$name" "$dir/log" || status=1
    exit "$status"
    ;;
  *)
    usage
    ;;
esac
