# Functions shared by the RunPod scripts. On the GPU machine, zisk_runpod.sh and sp1_runpod.sh,
# which ship with this file: the description of the machine, and runs with their log, their GPU,
# memory, CPU, disk and per-process samples, a summary, and the table of a run's stages
# (runpod_stages.sh), and the bundle's jobs and BUILD_INFO comparisons. On the dev host,
# zisk_runpod_prepare.sh and sp1_runpod_prepare.sh: the output directory, the jobs (a program and its
# input builder's options), their ELFs, their inputs, BUILD_INFO and the tarball.

# Prints each worker the ZisK coordinator knows and its state (0 disconnected, 1 ready, 3 computing, ...),
# from the coordinator's metrics at $metrics_url (default http://127.0.0.1:9090); nothing when it does not
# answer.
function worker_states {
  { curl -sf --max-time 5 "${metrics_url:-http://127.0.0.1:9090}/metrics" 2>/dev/null || true; } \
    | sed -n 's/^coordinator_worker_state{worker_id="\([^"]*\)"} \([0-9]*\)$/\1 \2/p'
}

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

# Parses the jobs of a prepare script's arguments: each `--job <name>`, the `--program <program>`
# it needs, and the other options up to the next --job, which are for the program's input builder.
# Sets the arrays names and programs, and for the job i the array job_args_<i>.
function runpod_parse_jobs {
  names=()
  programs=()
  local name last i
  while [ $# -gt 0 ]; do
    if [ "$1" = --job ]; then
      name=${2:-}
      if ! [[ $name =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]]; then
        echo "--job needs a name of letters, digits, '.', '_' and '-'" >&2
        return 1
      fi
      if [[ " ${names[*]-} " == *" $name "* ]]; then
        echo "two jobs are named $name" >&2
        return 1
      fi
      declare -ga "job_args_${#names[@]}=()"
      names+=("$name")
      programs+=("")
      shift 2
    elif [ ${#names[@]} -eq 0 ]; then
      echo "unexpected argument $1 before the first --job" >&2
      return 1
    else
      last=$((${#names[@]} - 1))
      if [ "$1" = --program ]; then
        [ $# -ge 2 ] || { echo "--program needs a program" >&2; return 1; }
        programs[last]=$2
        shift 2
      else
        declare -n job_args=job_args_$last
        job_args+=("$1")
        unset -n job_args
        shift
      fi
    fi
  done
  if [ ${#names[@]} -eq 0 ]; then
    echo "give at least one --job" >&2
    return 1
  fi
  for i in "${!names[@]}"; do
    if [ -z "${programs[$i]}" ]; then
      echo "job ${names[$i]} needs --program" >&2
      return 1
    fi
  done
}

# Sets elfs, each job's ELF as the script $1 names it (`$1 elf --program <program> $2...`), and
# distinct, the index of the first job of each distinct ELF.
function runpod_job_elfs {
  local script=$1 i j seen
  shift
  elfs=()
  distinct=()
  for i in "${!names[@]}"; do
    elfs+=("$("$script" elf --program "${programs[$i]}" "$@")")
    seen=0
    for ((j = 0; j < i; j++)); do
      [ "${elfs[$j]}" != "${elfs[$i]}" ] || seen=1
    done
    [ "$seen" -eq 1 ] || distinct+=("$i")
  done
}

# Builds each distinct ELF with `$1 build --program <program> $3...`, and each distinct program's
# input builder (`$2/scripts/input_builder.sh <program> --help` builds it), so that the jobs can run
# at the same time. The ELFs build one after the other in the background while the builders build.
function runpod_build_jobs {
  local script=$1 root=$2 i program elf_pid status=0 built=" "
  shift 2
  (
    for i in "${distinct[@]}"; do
      "$script" build --program "${programs[$i]}" "$@" || exit 1
    done
  ) &
  elf_pid=$!
  for program in "${programs[@]}"; do
    [[ $built == *" $program "* ]] && continue
    built+="$program "
    "$root/scripts/input_builder.sh" "$program" --help >/dev/null || status=1
  done
  wait "$elf_pid" || status=1
  return "$status"
}

# The key of an ELF's emulator binaries and VK file: the ELF and ZisK's version (cargo-zisk-dev on PATH).
function runpod_elf_key {
  { sha256sum <"$1"; cargo-zisk-dev --version; } | sha256sum | cut -c1-24
}

# runpod_vk_file <aztec-zisk> <elf> <dest> <work dir>: writes the VK file of the ELF to <dest>, its program key and
# the key of the release's final aggregation circuit (aztec-zisk vkey -o), from ZisK's ROM setup of the ELF, which runs
# in a directory of its own under <work dir> so that the setups of several ELFs can run at the same time. Keeps it in
# <work dir>/vk-cache-by-elf/<key>.vk.json and reuses that copy unless runpod_use_cache is 0.
function runpod_vk_file {
  local tool=$1 elf=$2 dest=$3 work_root=$4 program key cached vk_log
  program=$(basename "$elf" .elf)
  key=$(runpod_elf_key "$elf")
  cached=$work_root/vk-cache-by-elf/$key.vk.json
  mkdir -p "$work_root/vk-cache-by-elf"
  if [ "${runpod_use_cache:-1}" -eq 1 ] && [ -f "$cached" ]; then
    echo "$program: the VK file is cached ($key)"
  else
    echo "$program: deriving the VK file (aztec-zisk vkey)"
    vk_log=$work_root/vk-$program.log
    "$tool" vkey --elf "$elf" --work-dir "$work_root/vk-work-$program" -o "$cached.tmp.$$" >"$vk_log" 2>&1 \
      || { tail -n 12 "$vk_log" >&2; echo "$program: aztec-zisk vkey failed (full log: $vk_log)" >&2; return 1; }
    mv "$cached.tmp.$$" "$cached"
  fi
  cp "$cached" "$dest"
}

# Kills the process $1 and all its descendants.
function runpod_kill_tree {
  local child
  for child in $(pgrep -P "$1" 2>/dev/null); do
    runpod_kill_tree "$child"
  done
  kill "$1" 2>/dev/null || true
}

# Prints a key that changes when anything a job's input file and output depend on changes: the
# cost kind $3 (steps or cycles), the program $4, its ELF $5, the bundle's host tool and the input
# builder, and the builder's arguments $6..., with the name, size and modification time of every
# file under an argument that is a path. $1 is the tree, $2 the bundle directory.
function runpod_job_key {
  local root=$1 out=$2 cost=$3 program=$4 elf=$5 arg
  shift 5
  {
    echo "$cost $program"
    sha256sum <"$elf"
    cat "$out"/bin/* | sha256sum
    sha256sum <"$root/target/release/$program-input-builder"
    for arg in "$@"; do
      echo "arg $arg"
      if [ -e "$arg" ]; then
        find "$arg" -type f -printf '%p %s %T@\n' | sort
      fi
    done
  } | sha256sum | cut -c1-24
}

# Makes each job's input file and the public output its program must commit, with its input
# builder, and executes them all at the same time with the caller's function
# `execute_job <name> <ELF> <input> <expected output> <work dir> <program>`, which must print the job's
# `<cost>: <n>` line (steps or cycles) and a `public output: equal` or `public values: equal` line,
# and write the guest's public output in <work dir>/outputs.bin. The ELFs are the ones in
# $2/elf, which a prepare script has copied there. The jobs' files go in $3/<job>, and each
# input in $2/inputs/<job>.input.bin. A job whose key (runpod_job_key) was seen before is not
# made or executed again: its input, expected output, public output and log come from
# $3/job-cache/<key>, unless runpod_use_cache is 0. Prints each job's result and sets measures, the
# BUILD_INFO lines with each job's cost (`<cost> <job> <n>`) and public output (`outputs <job>
# <sha256>`).
function runpod_execute_jobs {
  local root=$1 out=$2 work_root=$3 cost=$4 i name work pids=() statuses=() pid status log
  local keys=() hits=() cached tmp
  measures=()
  mkdir -p "$work_root/job-cache"
  for i in "${!names[@]}"; do
    declare -n job_args=job_args_$i
    keys+=("$(runpod_job_key "$root" "$out" "$cost" "${programs[$i]}" "$out/elf/$(basename "${elfs[$i]}")" "${job_args[@]}")")
    unset -n job_args
    if [ "${runpod_use_cache:-1}" -eq 1 ] && [ -f "$work_root/job-cache/${keys[$i]}/ok" ]; then
      hits+=(1)
    else
      hits+=(0)
    fi
  done
  echo "executing ${names[*]} at the same time"
  for i in "${!names[@]}"; do
    name=${names[$i]}
    work=$work_root/runpod-$name
    cached=$work_root/job-cache/${keys[$i]}
    declare -n job_args=job_args_$i
    (
      mkdir -p "$work"
      if [ "${hits[$i]}" -eq 1 ]; then
        cp "$cached/input.bin" "$cached/expected-output.bin" "$cached/outputs.bin" "$work/"
        cat "$cached/log"
      else
        "$root/scripts/input_builder.sh" "${programs[$i]}" "${job_args[@]}" \
          -o "$work/input.bin" --expected-output "$work/expected-output.bin" &&
          execute_job "$name" "$out/elf/$(basename "${elfs[$i]}")" "$work/input.bin" \
            "$work/expected-output.bin" "$work" "${programs[$i]}"
      fi
    ) >"$work.log" 2>&1 &
    unset -n job_args
    pids+=($!)
  done
  for pid in "${pids[@]}"; do
    status=0
    wait "$pid" || status=$?
    statuses+=("$status")
  done
  for i in "${!names[@]}"; do
    name=${names[$i]}
    work=$work_root/runpod-$name
    log=$work.log
    if [ "${statuses[$i]}" -ne 0 ]; then
      cat "$log" >&2
      echo "$name: making and executing the input exited with status ${statuses[$i]}" >&2
      return 1
    fi
    echo "$name ($(basename "${elfs[$i]}" .elf))$([ "${hits[$i]}" -eq 1 ] && echo ", reused from ${keys[$i]}"):"
    grep -E "^($cost|public (output|values)):" "$log" | sed 's/^/  /' || true
    if ! grep -q -E '^public (output|values): equal' "$log"; then
      echo "$name: the public output differs from the native run's" >&2
      return 1
    fi
    measures+=("$cost $name $(sed -n "s/^$cost: \([0-9]*\).*/\1/p" "$log")")
    measures+=("outputs $name $(sha256sum "$work/outputs.bin" | cut -d' ' -f1)")
    cp "$work/input.bin" "$out/inputs/$name.input.bin"
    if ! cmp -s "$work/input.bin" "$out/inputs/$name.input.bin"; then
      echo "$name: the shipped input file differs from the one executed" >&2
      return 1
    fi
    if [ "${hits[$i]}" -eq 0 ]; then
      cached=$work_root/job-cache/${keys[$i]}
      tmp=$cached.tmp.$$
      rm -rf "$tmp" "$cached"
      mkdir -p "$tmp"
      cp "$work/input.bin" "$work/expected-output.bin" "$work/outputs.bin" "$tmp/"
      cp "$log" "$tmp/log"
      touch "$tmp/ok"
      mv "$tmp" "$cached"
    fi
  done
}

# Prints BUILD_INFO's `job <name> <ELF file>` line of each job.
function runpod_job_lines {
  local i
  for i in "${!names[@]}"; do
    echo "job ${names[$i]} $(basename "${elfs[$i]}")"
  done
}

# On the machine, in the bundle directory $1: sets name, elf and input to the job $2 of the bundle,
# BUILD_INFO's `job <name> <ELF file>` lines, or to its only job when $2 is empty.
function runpod_bundle_job {
  local here=$1 lines=() line
  mapfile -t lines < <(awk '$1 == "job" { print $2 " " $3 }' "$here/BUILD_INFO" 2>/dev/null)
  if [ ${#lines[@]} -eq 0 ]; then
    echo "$here/BUILD_INFO has no job: this is not a bundle of a RunPod prepare script" >&2
    return 1
  fi
  if [ -z "$2" ]; then
    if [ ${#lines[@]} -ne 1 ]; then
      echo "the bundle has several jobs, give --job <name>: $(printf '%s ' "${lines[@]%% *}")" >&2
      return 1
    fi
    line=${lines[0]}
  else
    for line in "${lines[@]}"; do
      [ "${line%% *}" != "$2" ] || break
    done
    if [ "${line%% *}" != "$2" ]; then
      echo "no job $2 in the bundle: $(printf '%s ' "${lines[@]%% *}")" >&2
      return 1
    fi
  fi
  name=${line%% *}
  elf=$here/elf/${line#* }
  input=$here/inputs/$name.input.bin
  if [ ! -f "$elf" ] || [ ! -f "$input" ]; then
    echo "the bundle lacks $elf or $input" >&2
    return 1
  fi
}

# Compares the cost (`steps` or `cycles`, $2) in the log $4 with BUILD_INFO's, in the bundle
# directory $1, for the job $3.
function runpod_check_cost {
  local here=$1 cost=$2 job=$3 log=$4 value expected
  value=$(sed -n -e "s/^$cost: \([0-9]*\).*/\1/p" \
    -e 's/.*Execution completed in [0-9]*ms, steps: \([0-9]*\).*/\1/p' \
    -e 's/.*process_rom() steps=\([0-9]*\).*/\1/p' \
    -e 's/.*Proof generated in [0-9.]*s, steps: \([0-9]*\).*/\1/p' "$log" | tail -n 1)
  expected=$(awk -v k="$cost $job" 'index($0, k " ") == 1 { print $NF }' "$here/BUILD_INFO" 2>/dev/null)
  if [ -z "$expected" ]; then
    echo "$cost: BUILD_INFO has none for $job" | tee -a "$log"
  elif [ "$value" = "$expected" ]; then
    echo "$cost: equal to BUILD_INFO's ($expected)" | tee -a "$log"
  else
    echo "$cost: ${value:-none}, DIFFER from BUILD_INFO's $expected" | tee -a "$log"
    return 1
  fi
}

# Compares the sha256 of the public output in $3/outputs.bin with BUILD_INFO's, in the bundle
# directory $1, for the job $2.
function runpod_check_outputs {
  local here=$1 job=$2 dir=$3 sum expected
  sum=$(sha256sum "$dir/outputs.bin" | cut -d' ' -f1)
  expected=$(awk -v k="outputs $job" 'index($0, k " ") == 1 { print $NF }' "$here/BUILD_INFO" 2>/dev/null)
  if [ -z "$expected" ]; then
    echo "public output: BUILD_INFO has none for $job" | tee -a "$dir/log"
  elif [ "$sum" = "$expected" ]; then
    echo "public output: equal to BUILD_INFO's" | tee -a "$dir/log"
  else
    echo "public output: DIFFERS from BUILD_INFO's" | tee -a "$dir/log"
    return 1
  fi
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
  if command -v pigz >/dev/null; then
    tar -C "$(dirname "$out")" -I pigz -cf "$tarball" "$name"
  else
    tar -C "$(dirname "$out")" -czf "$tarball" "$name"
  fi
  echo
  cat "$out/BUILD_INFO"
  echo
  echo "$tarball: $(du -h --apparent-size "$tarball" | cut -f1)"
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

# 2 if the container's cgroups are v2 (one hierarchy, runpod_cgroup), 1 if they are v1 (a directory
# per controller in /sys/fs/cgroup, already scoped to the container), as on a RunPod pod.
function runpod_cgroup_version {
  if [ -e /sys/fs/cgroup/cgroup.controllers ]; then echo 2; else echo 1; fi
}

# Prints the container's memory limit in bytes, or "none".
function runpod_mem_limit {
  local file=/sys/fs/cgroup/memory/memory.limit_in_bytes
  if [ "$(runpod_cgroup_version)" -eq 2 ]; then file=$(runpod_cgroup)/memory.max; fi
  awk '{ print ($1 == "max" || $1 > 1e15) ? "none" : $1 }' "$file" 2>/dev/null || echo none
}

# Prints the container's CPU quota in CPUs (a decimal), or "none". nproc ignores it: it counts the
# host's CPUs the container may run on.
function runpod_cpu_limit {
  local quota=max period=100000
  if [ "$(runpod_cgroup_version)" -eq 2 ]; then
    read -r quota period <"$(runpod_cgroup)/cpu.max" 2>/dev/null || true
  else
    quota=$(cat /sys/fs/cgroup/cpu/cpu.cfs_quota_us 2>/dev/null || echo -1)
    period=$(cat /sys/fs/cgroup/cpu/cpu.cfs_period_us 2>/dev/null || echo 100000)
  fi
  awk -v q="$quota" -v p="$period" 'BEGIN { if (q == "max" || q <= 0) print "none"; else printf "%.1f\n", q / p }'
}

# Prints the number of CPUs to run threads on: those nproc counts, or the quota's whole CPUs if fewer.
function runpod_cpus {
  local n limit
  n=$(nproc)
  limit=$(runpod_cpu_limit)
  awk -v n="$n" -v l="$limit" 'BEGIN { c = (l == "none") ? n : int(l); if (c < 1) c = 1; print (c < n) ? c : n }'
}

# Prints the value of the counter $1 in the container's memory.events (v2) or memory.oom_control
# (v1), 0 if there is none. oom_kill counts the processes the kernel killed for the container's
# memory since it started.
function runpod_cgroup_event {
  local file=/sys/fs/cgroup/memory/memory.oom_control
  if [ "$(runpod_cgroup_version)" -eq 2 ]; then file=$(runpod_cgroup)/memory.events; fi
  awk -v k="$1" '$1 == k { v = $2 } END { print v + 0 }' "$file" 2>/dev/null || echo 0
}

# Whether the container's memory files, which the samples read, are readable.
function runpod_cgroup_readable {
  if [ "$(runpod_cgroup_version)" -eq 2 ]; then
    [ -r "$(runpod_cgroup)/memory.current" ] && [ -r "$(runpod_cgroup)/memory.stat" ]
  else
    [ -r /sys/fs/cgroup/memory/memory.usage_in_bytes ] && [ -r /sys/fs/cgroup/memory/memory.stat ]
  fi
}

# Whether the version $2 is $1 or newer.
function runpod_version_at_least {
  printf '%s\n' "$1" "$2" | sort -V -C
}

# Prints the size and free space of the filesystem of the path $1.
function runpod_df {
  df -h --output=size,avail "$1" | tail -n 1 | awk '{ print $1 " size, " $2 " free" }'
}

# Prints the bundle this file came in, from the BUILD_INFO beside it (the commit it was built from,
# whether the tree had changes, when, and the program), then the machine: OS, glibc, CPUs, memory
# and the container's limit, /dev/shm (where ZisK's assembly emulator and SP1's executor map their
# memory), the host's transparent huge page settings, free disk and the GPU. Fails below glibc
# 2.39, which the host tools built on the dev host (Ubuntu 24.04) need.
function runpod_info {
  local glibc limit build_info thp=/sys/kernel/mm/transparent_hugepage
  build_info=$(dirname "$(realpath "${BASH_SOURCE[0]}")")/BUILD_INFO
  if [ -f "$build_info" ]; then
    awk '$1 == "commit" || $1 == "dirty" || $1 == "built" || $1 == "program" || $1 == "job" || $1 == "lto" { s = s (s ? ", " : "") $0 }
      END { print "bundle: " s }' "$build_info"
  else
    echo "bundle: no BUILD_INFO beside $(basename "${BASH_SOURCE[0]}")"
  fi
  echo "OS: $(. /etc/os-release && echo "$PRETTY_NAME")"
  glibc=$(ldd --version | awk 'NR == 1 { print $NF }')
  echo "glibc: $glibc"
  limit=$(runpod_cpu_limit)
  echo "CPU: $(lscpu | awk -F': *' '/^Model name/ && m == "" { m = $2 } END { print m }')," \
    "$(nproc) CPUs visible, CPU quota: $limit (cgroup v$(runpod_cgroup_version)), threads: $(runpod_cpus)"
  awk '/^MemTotal/ { t = $2 } /^MemAvailable/ { a = $2 }
    END { printf "RAM: %.1f GB visible (the host'"'"'s), %.1f GB available\n", t * 1024 / 1e9, a * 1024 / 1e9 }' \
    /proc/meminfo
  limit=$(runpod_mem_limit)
  echo "container memory limit: $(awk -v l="$limit" 'BEGIN { if (l == "none") print "none"; else printf "%.1f GB (the page cache and /dev/shm count)\n", l / 1e9 }')"
  echo "/dev/shm: $(runpod_df /dev/shm)"
  if [ -r "$thp/enabled" ]; then
    echo "transparent huge pages (the host's): $(sed 's/.*\[\(.*\)\].*/\1/' "$thp/enabled")," \
      "defrag $(sed 's/.*\[\(.*\)\].*/\1/' "$thp/defrag")"
  fi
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

# Appends to the file $1 the state of the machine: the GPU (all of nvidia-smi -q with a second
# argument "full"), the disk, the sizes of what the proving keys and runs wrote, the container's
# memory counters (memory.events, or memory.oom_control and memory.failcnt on v1), and the kernel's
# last messages, where an out-of-memory kill is recorded.
function runpod_snapshot {
  local file=$1 mode=${2:-brief}
  {
    echo "== $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    if command -v nvidia-smi >/dev/null; then
      if [ "$mode" = full ]; then nvidia-smi -q || true; else nvidia-smi || true; fi
    fi
    echo "-- disk"
    df -h / "$HOME" || true
    echo "-- sizes"
    du -sh "$HOME/.zisk" "$HOME/.sp1" "$HOME/work" 2>/dev/null || true
    echo "-- container memory"
    if [ "$(runpod_cgroup_version)" -eq 2 ]; then
      cat "$(runpod_cgroup)/memory.events" 2>&1 || true
    else
      for f in memory.oom_control memory.failcnt memory.usage_in_bytes memory.max_usage_in_bytes; do
        echo "$f: $(tr '\n' ' ' <"/sys/fs/cgroup/memory/$f" 2>&1)"
      done
    fi
    echo "-- dmesg"
    dmesg 2>&1 | tail -n 30 || true
  } >>"$file" 2>&1
}

# Prefixes each line it reads with the Unix time and the time of day, for runpod_stages.
function runpod_stamp {
  local line
  while IFS= read -r line || [ -n "$line" ]; do
    printf '%(%s %T)T %s\n' -1 "$line"
  done
}

# Appends to the file $1, until killed, a line per GPU and sample about every 500 ms: Unix time,
# GPU utilization (%), memory used (MiB), memory utilization (%), SM clock (MHz), power (W),
# temperature (C), the active throttle reasons (a bit mask) and the GPU's index. It falls back to
# utilization, memory and index if the driver does not know the others. Files written before the
# index column have, on a machine with several GPUs, the lines after the first without the time.
function runpod_sample_gpu {
  local file=$1 t
  local fields=utilization.gpu,memory.used,utilization.memory,clocks.sm,power.draw,temperature.gpu,clocks_throttle_reasons.active
  if ! nvidia-smi --query-gpu="$fields" --format=csv,noheader,nounits >/dev/null 2>&1; then
    fields=utilization.gpu,memory.used
  fi
  fields+=,index
  while :; do
    t=${EPOCHREALTIME/,/.}
    nvidia-smi --query-gpu="$fields" --format=csv,noheader,nounits 2>/dev/null \
      | sed "s/^/${t%????}, /" >>"$file"
    sleep 0.5
  done
}

# Prints the bytes of /dev/shm that the files matching the glob $1 (relative to /dev/shm) hold:
# their allocated pages, which is what a tmpfs charges, not their sizes. 0 if none match.
function runpod_shm_bytes {
  local -a files
  mapfile -t files < <(compgen -G "/dev/shm/$1" || true)
  if [ ${#files[@]} -eq 0 ]; then
    echo 0
    return
  fi
  { stat -c '%b %B' -- "${files[@]}" 2>/dev/null || true; } | awk '{ s += $1 * $2 } END { printf "%.0f\n", s }'
}

# Writes, until killed, the samples of the container's cgroups (v1 or v2) into the directory $1,
# every 500 ms, in files with the Unix time first:
#   mem.csv   bytes in use (with the page cache), bytes of anonymous and shared memory, bytes of
#             shared memory alone (the cgroup's shmem: /dev/shm and other tmpfs files)
#   cpu.csv   CPU time used in microseconds (all, user, system), throttled periods
#   disk.csv  bytes used on the filesystem of $HOME (every 2 s), bytes read and written by the
#             container's block I/O
#   shm.csv   every 2 s, bytes used in /dev/shm in all, then those of ZisK's assembly emulator's
#             minimal trace (ZISK_*_MT_output*) and memory operations (ZISK_*_MO_output*), and of
#             SP1's executor (sp1_*)
# The columns of a counter the cgroup does not have are 0.
function runpod_sample_cgroup {
  local dir=$1 version tick=0 used=0 t k v w dev op n f cur anon shmem usage user system throttled rb wb
  local memfile cpudir=/sys/fs/cgroup/cpu,cpuacct iofile=/sys/fs/cgroup/blkio/blkio.throttle.io_service_bytes
  local memcur=/sys/fs/cgroup/memory/memory.usage_in_bytes memstat=/sys/fs/cgroup/memory/memory.stat
  local -a fields
  version=$(runpod_cgroup_version)
  if [ "$version" -eq 2 ]; then
    memcur=$(runpod_cgroup)/memory.current
    memstat=$(runpod_cgroup)/memory.stat
    cpudir=$(runpod_cgroup)
    iofile=$(runpod_cgroup)/io.stat
  fi
  while :; do
    t=${EPOCHREALTIME/,/.}
    t=${t%????}
    cur=$(<"$memcur")
    anon=0 shmem=0
    while read -r k v; do
      case $k in
        anon | rss) anon=$((anon + v)) ;;
        shmem) shmem=$v ;;
      esac
    done <"$memstat"
    echo "$t,$cur,$((anon + shmem)),$shmem" >>"$dir/mem.csv"
    usage=0 user=0 system=0 throttled=0
    if [ "$version" -eq 2 ] && [ -r "$cpudir/cpu.stat" ]; then
      while read -r k v; do
        case $k in
          usage_usec) usage=$v ;;
          user_usec) user=$v ;;
          system_usec) system=$v ;;
          nr_throttled) throttled=$v ;;
        esac
      done <"$cpudir/cpu.stat"
    elif [ "$version" -eq 1 ] && [ -r "$cpudir/cpuacct.usage" ]; then
      usage=$(($(<"$cpudir/cpuacct.usage") / 1000))
      while read -r k v; do
        case $k in
          user) user=$((v * 10000)) ;;
          system) system=$((v * 10000)) ;;
        esac
      done <"$cpudir/cpuacct.stat"
      while read -r k v; do
        case $k in nr_throttled) throttled=$v ;; esac
      done <"$cpudir/cpu.stat"
    fi
    echo "$t,$usage,$user,$system,$throttled" >>"$dir/cpu.csv"
    if [ $((tick % 4)) -eq 0 ]; then
      used=$(df --output=used -B1 "$HOME" | awk 'NR == 2 { print $1 }')
      rb=0 wb=0
      if [ -r "$iofile" ] && [ "$version" -eq 2 ]; then
        while read -ra fields; do
          for w in "${fields[@]}"; do
            case $w in
              rbytes=*) rb=$((rb + ${w#rbytes=})) ;;
              wbytes=*) wb=$((wb + ${w#wbytes=})) ;;
            esac
          done
        done <"$iofile"
      elif [ -r "$iofile" ]; then
        while read -r dev op n; do
          case $op in
            Read) rb=$((rb + n)) ;;
            Write) wb=$((wb + n)) ;;
          esac
        done <"$iofile"
      fi
      echo "$t,$used,$rb,$wb" >>"$dir/disk.csv"
      echo "$t,$(df --output=used -B1 /dev/shm | awk 'NR == 2 { print $1 }'),$(runpod_shm_bytes 'ZISK_*_MT_output*'),$(runpod_shm_bytes 'ZISK_*_MO_output*'),$(runpod_shm_bytes 'sp1_*')" >>"$dir/shm.csv"
    fi
    tick=$((tick + 1))
    sleep 0.5
  done
}

# Prints the heading of the rows runpod_window prints.
function runpod_window_header {
  printf '%-30s %7s %7s %6s %8s %8s %5s %5s %6s %7s %8s %8s\n' stage seconds anon_GB shm_GB cache_GB vram_GiB gpu_% gpu_W cpus read_GB write_GB disk_GB
}

# Prints a row for the label $4, from the samples in the run directory $1 taken from the Unix time
# $2 to $3: the seconds; the peak of anonymous and shared memory, of shared memory alone, and of
# memory with the page cache; per GPU, the peak memory and the mean utilization and power; the mean
# number of CPUs busy; the GB read and written by block I/O; and the GB used on the disk at the end.
# A "-" is a column without samples (runs sampled before mem.csv had its shared-memory column have
# none for it).
function runpod_window {
  local dir=$1 t0=$2 t1=$3 label=$4 anon shm cache vram gpu watts cpus rd wr disk
  read -r anon shm cache < <(awk -F, -v a="$t0" -v b="$t1" '$1 >= a && $1 <= b { n++; if ($3 > m) m = $3; if ($2 > c) c = $2; if (NF >= 4) { ns++; if ($4 > s) s = $4 } }
    END { if (n) printf "%.1f %s %.1f\n", m / 1e9, ns ? sprintf("%.1f", s / 1e9) : "-", c / 1e9; else print "- - -" }' "$dir/mem.csv" 2>/dev/null || echo "- - -")
  read -r vram gpu watts < <(awk -F', *' -v a="$t0" -v b="$t1" '$1 >= a && $1 <= b { n++; u += $2; if ($3 > m) m = $3; if ($6 + 0 > 0) { p += $6; np++ } }
    END { if (n) printf "%.1f %.0f %s\n", m / 1024, u / n, np ? sprintf("%.0f", p / np) : "-"; else print "- - -" }' "$dir/gpu.csv" 2>/dev/null || echo "- - -")
  cpus=$(awk -F, -v a="$t0" -v b="$t1" '$1 >= a && $1 <= b { if (!n) { t1 = $1; u1 = $2 } t2 = $1; u2 = $2; n++ }
    END { if (n > 1 && t2 > t1) printf "%.1f", (u2 - u1) / 1e6 / (t2 - t1); else printf "-" }' "$dir/cpu.csv" 2>/dev/null || echo "-")
  read -r rd wr disk < <(awk -F, -v a="$t0" -v b="$t1" '$1 >= a && $1 <= b { if (!n) { r1 = $3; w1 = $4 } r2 = $3; w2 = $4; u = $2; n++ }
    END { if (n) printf "%.1f %.1f %.1f\n", (r2 - r1) / 1e9, (w2 - w1) / 1e9, u / 1e9; else print "- - -" }' "$dir/disk.csv" 2>/dev/null || echo "- - -")
  printf '%-30s %7d %7s %6s %8s %8s %5s %5s %6s %7s %8s %8s\n' "$(echo "$label" | cut -c 1-30)" \
    "$((t1 - t0))" "$anon" "$shm" "$cache" "$vram" "$gpu" "$watts" "$cpus" "$rd" "$wr" "$disk"
}

# Prints the table of a run's stages, from the run directory $1's log.timed and samples: a row for
# the whole run, then a row for every line of the log whose text matches the regex $2 (from that line
# to the next), or, without a regex, a row for every $3 seconds (60 by default). Run it on the
# machine or on a copy of the run directory.
function runpod_stages {
  local dir=$1 pattern=${2:-} every=${3:-60} first last t i
  local -a starts labels
  if [ ! -s "$dir/log.timed" ]; then
    echo "no $dir/log.timed" >&2
    return 1
  fi
  first=$(awk 'NR == 1 { print $1 }' "$dir/log.timed")
  last=$(awk 'END { print $1 }' "$dir/log.timed")
  runpod_window_header
  runpod_window "$dir" "$first" "$last" "whole run"
  if [ -n "$pattern" ]; then
    while IFS=$'\t' read -r t line; do
      starts+=("$t")
      labels+=("$line")
    done < <(awk -v re="$pattern" '{ t = $1; sub(/^[0-9]+ [0-9:]+ /, ""); if ($0 ~ re) { sub(/^[0-9TZ:.-]+ [a-z_:]+ [A-Z]+: /, ""); print t "\t" $0 } }' "$dir/log.timed")
    for i in "${!starts[@]}"; do
      runpod_window "$dir" "${starts[$i]}" "${starts[$((i + 1))]:-$last}" "${labels[$i]}"
    done
  else
    for ((t = first; t < last; t += every)); do
      runpod_window "$dir" "$t" "$((t + every < last ? t + every : last))" "+$((t - first)) s"
    done
  fi
}

# Runs a command as runpod_logged does, under /usr/bin/time, with samples in $1, and returns the
# command's status. Besides log, the directory holds:
#   log.timed    the log with the Unix time and time of day in front of every line
#   gpu.csv      the GPU every 500 ms (runpod_sample_gpu)
#   mem.csv, cpu.csv, disk.csv, shm.csv   the container's memory, CPU and disk, and /dev/shm
#                (runpod_sample_cgroup)
#   pidstat.log  every 5 s, each process's CPU, memory and disk I/O (sysstat's pidstat)
#   before.txt, after.txt   the machine's state before and after (runpod_snapshot), which keeps the
#                evidence of a crash: the exit status, the kernel's out-of-memory kills, the GPU
# After the run it prints the peaks, the exit status with the signal if it was killed, and a table
# row for the whole run; runpod_stages prints the table of stages. The cgroup's memory.peak would
# hold the peak since the container started, not this run's.
function runpod_measured {
  local dir=$1 pids=() status=0 t0 t1 oom0 oom1 ts stamper
  shift
  printf -v t0 '%(%s)T' -1
  oom0=$(runpod_cgroup_event oom_kill)
  runpod_snapshot "$dir/before.txt" full
  if command -v nvidia-smi >/dev/null; then
    runpod_sample_gpu "$dir/gpu.csv" &
    pids+=($!)
  fi
  if runpod_cgroup_readable; then
    runpod_sample_cgroup "$dir" &
    pids+=($!)
  else
    echo "no readable cgroup memory files: the container's memory, CPU and disk are not sampled" | tee -a "$dir/log"
  fi
  if command -v pidstat >/dev/null; then
    stdbuf -oL pidstat -h -u -r -d 5 >"$dir/pidstat.log" 2>&1 &
    pids+=($!)
  else
    echo "no pidstat (sysstat): the processes are not sampled" | tee -a "$dir/log"
  fi
  exec {ts}> >(runpod_stamp >>"$dir/log.timed")
  stamper=$!
  echo "command: $*" | tee -a "$dir/log" | tee "/dev/fd/$ts"
  /usr/bin/time -f "wall %e s, largest resident process %M KB, user %U s, system %S s" "$@" 2>&1 \
    | tee "/dev/fd/$ts" | tee -a "$dir/log" || status=$?
  exec {ts}>&-
  wait "$stamper" 2>/dev/null || true
  kill "${pids[@]}" 2>/dev/null || true
  wait "${pids[@]}" 2>/dev/null || true
  printf -v t1 '%(%s)T' -1
  runpod_snapshot "$dir/after.txt"
  oom1=$(runpod_cgroup_event oom_kill)
  {
    if [ -s "$dir/mem.csv" ]; then
      awk -F, '{ if ($2 > used) used = $2; if ($3 > anon) anon = $3; if ($4 > shm) shm = $4 }
        END { printf "container peak memory: %.1f GB anonymous and shared, %.1f GB shared alone, %.1f GB with the page cache (%d samples)\n", anon / 1e9, shm / 1e9, used / 1e9, NR }' \
        "$dir/mem.csv"
    fi
    if [ -s "$dir/shm.csv" ]; then
      awk -F, '{ if ($2 > all) all = $2; if ($3 > mt) mt = $3; if ($4 > mo) mo = $4; if ($5 > sp1) sp1 = $5 }
        END { printf "/dev/shm peaks: %.1f GB in all; ZisK minimal trace %.1f GB, memory operations %.1f GB; SP1 %.1f GB (%d samples, every 2 s)\n", all / 1e9, mt / 1e9, mo / 1e9, sp1 / 1e9, NR }' \
        "$dir/shm.csv"
    fi
    if [ -s "$dir/gpu.csv" ]; then
      awk -F', *' '$1 > 1e9 { if ($3 > mem) mem = $3; util += $2; if ($2 < 5) idle++; n++; if (!($1 in seen)) { seen[$1]; ns++ } }
        END { if (!n) { print "GPU: no samples"; exit }
          printf "GPU: %d of them; per GPU, peak memory %d MiB, mean utilization %.0f%%, under 5%% in %.0f%% of %d samples\n", int(n / ns + 0.5), mem, util / n, 100 * idle / n, ns }' \
        "$dir/gpu.csv"
    fi
    if [ "$status" -gt 128 ]; then
      echo "exit status: $status (signal $(kill -l $((status - 128))))"
    else
      echo "exit status: $status"
    fi
    echo "out-of-memory kills in the container during the run: $((oom1 - oom0))"
    runpod_window_header
    runpod_window "$dir" "$t0" "$t1" "whole run"
    echo "stages: runpod_stages.sh $dir [regex]"
    echo "log and samples: $dir"
  } | tee -a "$dir/log"
  return "$status"
}
