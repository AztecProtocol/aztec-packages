#!/usr/bin/env bash
# Builds and runs the AVM simulator guest in ZisK (see zisk/README.md).
#
#   zisk.sh build [--bump] [--no-dma]
#   zisk.sh check
#   zisk.sh execute (--avm-inputs <file> | --guest-input <file>) [--repeat <n>] [--bump] [--no-dma]
#   zisk.sh corpus <dir> [-o results.csv] [--bump] [--no-dma]
#   zisk.sh prove (--avm-inputs <file> | --guest-input <file>) [--repeat <n>] [--aggregate] [--bump]
#                 [--no-dma] [--minimal-memory] [--max-witness-stored <bytes>]
#                 [--number-threads-witness <n>] [-v...] [--cpus 32|64 | --cpu-list <list>]
#                 [--max-memory-gb <n>]
#
# The guest (zisk/program) builds with ZisK's toolchain through `cargo-zisk build`; the host tool
# (zisk/script, crate avm-sim-zisk) is a member of the main workspace and drives ZisK's
# command-line tools: ziskemu executes, cargo-zisk proves. Builds run on the CPUs of the CPU list
# (see prove), and the guest is rebuilt only when one of its sources is newer than its ELF.
#
# --bump builds the guest with ziskos's bump allocator, which never frees, instead of ZisK's
# dlmalloc heap (the default, which frees as SP1's default heap does). --no-dma builds it with
# memory copies, fills and comparisons as ordinary instructions, as in SP1, instead of ZisK's DMA
# precompiles, each kind of which adds fixed-size segments to every proof. --repeat n makes the
# guest simulate the transaction n times, one after the other, as a batch of n transactions of its
# size would.
#
# check runs cargo fmt on the guest, checks that it resolves the same versions as the main
# workspace for every package of avm-sim-guest's dependency tree, and executes the committed
# fixture.
#
# prove proves each segment of the execution and verifies the proofs, as SP1's core mode does;
# --aggregate also aggregates them into one final proof, as SP1's compressed mode does. It runs in a
# systemd user scope whose memory limit (MemoryMax, --max-memory-gb GB, 10^9 bytes, default 50) the
# kernel enforces on every process of the prover, under `taskset`: --cpus 32 (the default) is
# 0-15,96-111 (16 cores with both threads, NUMA node 0), --cpus 64 is 0-31,96-127, --cpu-list any
# other set. RAYON_NUM_THREADS and OMP_NUM_THREADS are set to the number of CPUs. It prints the load
# average before the run, the wall time and largest resident process, and the scope's peak memory:
# anonymous memory (the prover's own) sampled every second, and the kernel's peak, which also counts
# the page cache of the proving key. --minimal-memory and --max-witness-stored are ZisK's options to
# lower its memory use, --number-threads-witness sets the threads of each witness computation (8 by
# default), and -v makes ZisK log the time of each step.
#
# Needs ZisK 1.4.0-alpha (`ziskup --version 1.4.0-alpha --cpu`, which installs the `zisk` toolchain
# and the tools in ~/.zisk/bin), its proving key for prove, OpenMPI's runtime (libmpi.so.40, Ubuntu
# package libopenmpi-dev), and libclang for the bindgen of ziskos's dependencies.
set -euo pipefail
# Input and output paths are relative to the caller's directory, so the script does not cd.
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
zisk_dir=$root/zisk

if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi
export PATH=$HOME/.zisk/bin:$PATH
# bindgen (in zisk-zkvm-interface's build script) loads a libclang; without llvm-config it can pick
# one that does not find its own C headers. Use the libclang of the clang on the PATH.
if [ -z "${LIBCLANG_PATH:-}" ] && command -v clang >/dev/null; then
  export LIBCLANG_PATH
  LIBCLANG_PATH=$(dirname "$(readlink -f "$(command -v clang)")")/../lib
fi

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

[ $# -ge 1 ] || usage
cmd=$1
shift

bump=0
no_dma=0
cpu_list=0-15,96-111
max_memory_gb=50
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --bump) bump=1 ;;
    --no-dma) no_dma=1 ;;
    --cpus)
      case "${2:-}" in
        32) cpu_list=0-15,96-111 ;;
        64) cpu_list=0-31,96-127 ;;
        *)
          echo "--cpus takes 32 or 64; use --cpu-list for other sets" >&2
          exit 1
          ;;
      esac
      shift
      ;;
    --cpu-list)
      cpu_list=${2:?--cpu-list needs a CPU list}
      shift
      ;;
    --max-memory-gb)
      max_memory_gb=${2:?--max-memory-gb needs a number}
      shift
      ;;
    *) args+=("$1") ;;
  esac
  shift
done

variant=default
if [ "$bump" -eq 1 ] && [ "$no_dma" -eq 1 ]; then
  variant=bump-no-dma
elif [ "$bump" -eq 1 ]; then
  variant=bump
elif [ "$no_dma" -eq 1 ]; then
  variant=no-dma
fi
elf=$zisk_dir/program/target/avm-sim-zisk-program-$variant.elf
tool=$root/target/release/avm-sim-zisk
work_dir=$root/target/zisk-work/$variant

# The number of CPUs in a list such as 0-15,96-111.
function cpu_count {
  local n=0 range
  for range in ${1//,/ }; do
    if [[ $range == *-* ]]; then
      n=$((n + ${range#*-} - ${range%-*} + 1))
    else
      n=$((n + 1))
    fi
  done
  echo "$n"
}

# Whether a source of the guest is newer than its ELF, or there is no ELF.
function guest_stale {
  [ ! -f "$elf" ] || [ -n "$(find "$root/crates" "$zisk_dir/program/src" \
    "$zisk_dir/program/Cargo.toml" "$zisk_dir/program/Cargo.lock" -newer "$elf" -print -quit)" ]
}

# Builds the host tool, and the guest if it is stale, on the CPUs of the CPU list. cargo-zisk build
# passes cargo a linker script at a new temporary path each time, so cargo rebuilds the whole guest
# (about 3 minutes) on every call. All variants build to the same path, so the ELF is copied to a
# name of its variant.
function build {
  local features=() rustflags=
  [ "$bump" -eq 0 ] || features=(--no-default-features)
  # ZisK's compiler lowers copies, fills and comparisons to DMA instructions itself (its target
  # feature zisk-dma), and the program's no-dma feature replaces the C functions that remain.
  if [ "$no_dma" -eq 1 ]; then
    features+=(--features no-dma)
    rustflags="-C target-feature=-zisk-dma"
  fi
  export CARGO_BUILD_JOBS
  CARGO_BUILD_JOBS=$(cpu_count "$cpu_list")
  if guest_stale; then
    (cd "$zisk_dir/program" &&
      CARGO_TARGET_RISCV64IMA_ZISK_ZKVM_ELF_RUSTFLAGS=$rustflags \
        taskset -c "$cpu_list" cargo-zisk build --release "${features[@]}")
    cp "$zisk_dir/program/target/elf/riscv64ima-zisk-zkvm-elf/release/avm-sim-zisk-program" "$elf"
  fi
  (cd "$root" && taskset -c "$cpu_list" cargo build --release --locked -p avm-sim-zisk)
}

# Prints "name version" for each package of a cargo tree, run with the extra arguments given.
function tree_versions {
  cargo tree --locked -e normal --prefix none --format '{p}' "$@" \
    | grep -v 'proc-macro' | awk '{ print $1, $2 }' | sort -u
}

function check {
  local failed=0
  (cd "$zisk_dir/program" && cargo fmt --check) || failed=1

  # The guest has its own lockfile, so it could resolve a shared crate to another version. Compare
  # avm-sim-guest's subtree in both lockfiles, package by package.
  local native guest drift=0
  native=$(cd "$root" && tree_versions -p avm-sim-guest --target all)
  guest=$(cd "$zisk_dir/program" && tree_versions -p avm-sim-guest --target all)
  for name in $(awk '{ print $1 }' <<<"$native" | sort -u); do
    local native_versions guest_versions
    native_versions=$(awk -v n="$name" '$1 == n { print $2 }' <<<"$native" | paste -sd' ')
    guest_versions=$(awk -v n="$name" '$1 == n { print $2 }' <<<"$guest" | paste -sd' ')
    if [ "$native_versions" != "$guest_versions" ]; then
      echo "dependency drift: $name is $native_versions in the main workspace," \
        "${guest_versions:-absent} in the guest" >&2
      drift=1
    fi
  done
  if [ "$drift" -ne 0 ]; then
    failed=1
  else
    echo "dependency drift: none ($(wc -l <<<"$native") packages compared)"
  fi

  build
  "$tool" execute --elf "$elf" --work-dir "$work_dir" --avm-inputs \
    "$root/../barretenberg/cpp/src/barretenberg/vm2/testing/minimal_tx.testdata.bin" \
    || failed=1
  return "$failed"
}

case "$cmd" in
  build)
    build
    ;;
  check)
    check
    ;;
  prove)
    build
    threads=$(cpu_count "$cpu_list")
    echo "CPU list: $cpu_list ($threads threads)"
    echo "load average before the run: $(cut -d' ' -f1-3 /proc/loadavg)"
    echo "memory limit: $max_memory_gb GB"
    peak_file=$(mktemp)
    status=0
    RAYON_NUM_THREADS=$threads OMP_NUM_THREADS=$threads PEAK_FILE=$peak_file \
      systemd-run --user --scope --quiet -p MemoryMax=$((max_memory_gb * 1000000000)) \
      -p MemorySwapMax=0 \
      bash -c '
        cg=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
        (
          peak=0
          while sleep 1; do
            bytes=$(awk "/^(anon|shmem) / { s += \$2 } END { print s }" "$cg/memory.stat")
            if [ "$bytes" -gt "$peak" ]; then peak=$bytes; echo "$peak" >"$PEAK_FILE"; fi
          done
        ) &
        sampler=$!
        status=0
        /usr/bin/time -f "wall %e s, largest resident process %M KB, user %U s, system %S s" \
          taskset -c "$0" "$@" || status=$?
        kill "$sampler"
        echo "scope peak memory: $(($(cat "$PEAK_FILE") / 1000000)) MB anonymous," \
          "$(($(cat "$cg/memory.peak") / 1000000)) MB with the page cache;" \
          "OOM kills $(awk "/^oom_kill / { print \$2 }" "$cg/memory.events")"
        exit "$status"
      ' "$cpu_list" "$tool" prove --elf "$elf" --work-dir "$work_dir" "${args[@]}" \
      || status=$?
    rm -f "$peak_file"
    exit "$status"
    ;;
  execute | corpus)
    build
    exec "$tool" "$cmd" --elf "$elf" --work-dir "$work_dir" "${args[@]}"
    ;;
  *)
    usage
    ;;
esac
