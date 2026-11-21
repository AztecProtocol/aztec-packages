# Functions shared by the RunPod scripts. On the GPU machine, zisk_runpod.sh and sp1_runpod.sh,
# which ship with this file: the description of the machine, and runs with their log, their memory
# and GPU samples, and a summary. On the dev host, zisk_runpod_prepare.sh and
# sp1_runpod_prepare.sh: the output directory, BUILD_INFO and the tarball.

# Fails unless the directory $1 is absent, empty, or one a prepare script wrote, which it may
# replace.
function runpod_check_output {
  if [ -e "$1" ] && [ ! -f "$1/.runpod-prepare" ] && [ -n "$(ls -A "$1")" ]; then
    echo "$1 exists and is not a directory a RunPod prepare script wrote" >&2
    return 1
  fi
}

# Replaces the directory $1 with an empty one, marked as a prepare script's.
function runpod_new_output {
  runpod_check_output "$1"
  rm -rf "$1"
  mkdir -p "$1"
  touch "$1/.runpod-prepare"
}

# Fails unless the epochs $2... are in $1/corpus.
function runpod_check_epochs {
  local root=$1 epoch
  shift
  for epoch in "$@"; do
    if [ ! -d "$root/corpus/$epoch" ]; then
      echo "no $root/corpus/$epoch: write it with scripts/gen_epoch_fixture.sh" >&2
      return 1
    fi
  done
}

# Prints the first lines of BUILD_INFO for the tree $1: its commit, whether it had changes, and the
# time.
function runpod_build_info {
  local root=$1 changes
  changes=$(git -C "$root" status --porcelain -- . | wc -l)
  echo "commit $(git -C "$root" rev-parse HEAD)"
  if [ "$changes" -eq 0 ]; then
    echo "dirty no"
  else
    echo "dirty yes ($changes changed or untracked files under $(basename "$root"))"
  fi
  echo "built $(date -u +%Y-%m-%dT%H:%M:%SZ)"
}

# Packs the directory $1 into $1.tar.gz, and prints its BUILD_INFO and how to copy it to a pod and
# run its script $2's setup there.
function runpod_pack {
  local out=$1 script=$2 name tarball
  name=$(basename "$out")
  tarball=$out.tar.gz
  tar -C "$(dirname "$out")" -czf "$tarball" "$name"
  echo
  cat "$out/BUILD_INFO"
  echo
  echo "$tarball: $(du -h "$tarball" | cut -f1)"
  echo "Copy it to the pod and set it up, over the pod's public SSH port:"
  echo "  scp -P <port> $tarball root@<pod ip>:"
  echo "  ssh -p <port> root@<pod ip> 'tar xzf $name.tar.gz && $name/$script setup'"
  echo "or with runpodctl: 'runpodctl send $tarball' here, 'runpodctl receive <code>' on the pod."
}

# The directory of this process's cgroup (v2), whose memory files the samples read. In a container
# with its own cgroup namespace that is /sys/fs/cgroup itself.
function runpod_cgroup {
  local path
  path=$(awk -F: '$1 == "0" { print $3 }' /proc/self/cgroup)
  path=/sys/fs/cgroup${path%/}
  if [ -r "$path/memory.current" ]; then echo "$path"; else echo /sys/fs/cgroup; fi
}

# Whether the version $2 is $1 or newer.
function runpod_version_at_least {
  printf '%s\n' "$1" "$2" | sort -V -C
}

# Prints the size and free space of the filesystem of the path $1.
function runpod_df {
  df -h --output=size,avail "$1" | tail -n 1 | awk '{ print $1 " size, " $2 " free" }'
}

# Prints the machine: OS, glibc, CPUs, memory and the container's limit, /dev/shm (where ZisK's
# assembly emulator and SP1's executor map their memory), free disk and the GPU. Fails below glibc
# 2.39, which the host tools built on the dev host (Ubuntu 24.04) need.
function runpod_info {
  local glibc cg
  echo "OS: $(. /etc/os-release && echo "$PRETTY_NAME")"
  glibc=$(ldd --version | awk 'NR == 1 { print $NF }')
  echo "glibc: $glibc"
  echo "CPU: $(lscpu | awk -F': *' '/^Model name/ && m == "" { m = $2 } END { print m }')," \
    "$(nproc) CPUs available"
  awk '/^MemTotal/ { t = $2 } /^MemAvailable/ { a = $2 }
    END { printf "RAM: %.1f GB total, %.1f GB available\n", t * 1024 / 1e9, a * 1024 / 1e9 }' \
    /proc/meminfo
  cg=$(runpod_cgroup)
  if [ -r "$cg/memory.max" ]; then
    echo "container memory limit: $(awk '{ print ($1 == "max") ? "none" : sprintf("%.1f GB", $1 / 1e9) }' "$cg/memory.max")"
  fi
  echo "/dev/shm: $(runpod_df /dev/shm)"
  echo "disk of $HOME: $(runpod_df "$HOME")"
  if command -v nvidia-smi >/dev/null; then
    nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv,noheader | sed 's/^/GPU: /'
  else
    echo "GPU: none (no nvidia-smi)"
  fi
  if ! runpod_version_at_least 2.39 "$glibc"; then
    echo "glibc $glibc is older than 2.39, which the host tools need" >&2
    return 1
  fi
}

# Creates and prints a new directory for a run's log and samples: ~/work/runs/<$1>-<start time>.
function runpod_run_dir {
  local dir
  dir=$HOME/work/runs/$1-$(date +%Y%m%d-%H%M%S)
  mkdir -p "$dir"
  echo "$dir"
}

# Runs a command, with its output also appended to $1/log, and returns its status.
function runpod_logged {
  local dir=$1
  shift
  "$@" 2>&1 | tee -a "$dir/log"
}

# Runs a command as runpod_logged does, under /usr/bin/time, while sampling every 500 ms the GPU's
# utilization and memory into $1/gpu.csv (time, %, MiB, from nvidia-smi) and the container's memory
# into $1/mem.csv (Unix time, bytes in use, bytes of anonymous and shared memory, from its cgroup).
# After the run it prints the peaks and the GPU's mean utilization, and returns the command's
# status. The cgroup's memory.peak would hold the peak since the container started, not this run's.
function runpod_measured {
  local dir=$1 cg pids=() status=0
  shift
  cg=$(runpod_cgroup)
  if command -v nvidia-smi >/dev/null; then
    nvidia-smi --query-gpu=timestamp,utilization.gpu,memory.used --format=csv,noheader,nounits \
      -lms 500 >"$dir/gpu.csv" &
    pids+=($!)
  fi
  if [ -r "$cg/memory.current" ] && [ -r "$cg/memory.stat" ]; then
    (
      while :; do
        echo "$(date +%s.%N | cut -c 1-14),$(cat "$cg/memory.current"),$(awk \
          '/^(anon|shmem) / { s += $2 } END { print s }' "$cg/memory.stat")"
        sleep 0.5
      done
    ) >"$dir/mem.csv" &
    pids+=($!)
  else
    echo "no cgroup v2 memory files in $cg: the container's memory is not sampled" | tee -a "$dir/log"
  fi
  /usr/bin/time -f "wall %e s, largest resident process %M KB, user %U s, system %S s" "$@" 2>&1 \
    | tee -a "$dir/log" || status=$?
  kill "${pids[@]}" 2>/dev/null || true
  wait "${pids[@]}" 2>/dev/null || true
  {
    if [ -s "$dir/mem.csv" ]; then
      awk -F, '{ if ($2 > used) used = $2; if ($3 > anon) anon = $3 }
        END { printf "container peak memory: %.1f GB anonymous and shared, %.1f GB with the page cache (%d samples)\n", anon / 1e9, used / 1e9, NR }' \
        "$dir/mem.csv"
    fi
    if [ -s "$dir/gpu.csv" ]; then
      awk -F', *' '{ if ($3 > mem) mem = $3; util += $2; if ($2 < 5) idle++; n++ }
        END { printf "GPU: peak memory %d MiB, mean utilization %.0f%%, under 5%% in %.0f%% of %d samples\n", mem, util / n, 100 * idle / n, n }' \
        "$dir/gpu.csv"
    fi
    echo "log and samples: $dir"
  } | tee -a "$dir/log"
  return "$status"
}
