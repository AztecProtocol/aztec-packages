#!/usr/bin/env bash
# Builds and runs the guest programs in SP1 (see sp1/README.md). --program names the guest, a
# binary of sp1/program/src/bin, and is required by the commands that run one. They take the guest's
# input as a file (--input), which the program's input builder writes (input_builder.sh): this
# script and the host tool know no program.
#
#   sp1.sh build [--bump] [--cuda]
#   sp1.sh elf --program <program> [--bump]
#   sp1.sh execute --program <program> --input <file> [--expected-output <file>] [--bump]
#   sp1.sh prove --program <program> --input <file> [--expected-output <file>]
#                [--mode core|compressed|plonk|groth16] [-o proof.bin] [--bump] [--shard-log2 <n>]
#                [--cpus 32|64 | --cpu-list <list>] [--max-memory-gb <n>]
#   sp1.sh vkey --program <program> [--input <file> [--expected-output <file>] -o keys.json] [--bump]
#
# build builds the host tool, whose build script builds every guest. elf prints the path of the ELF
# of a guest that build writes for the options given, without building.
#
# execute runs the guest on the input in SP1's executor and prints its cycles, precompile calls and
# SP1's gas estimate. With --expected-output, the file an input builder's --expected-output writes,
# it also compares the guest's public values with it and fails if they differ. All the guests are
# built together. The IPA check links SRS data, which is not committed: a build without it fails
# and says to run scripts/gen_ipa_srs.sh.
#
# vkey prints the verification key hash of the guest, `vk.bytes32()` of SP1's setup of its ELF: the
# program key SP1's verifier contract takes, computed by the light node and by the CPU prover,
# which must agree. With --input it also executes the guest on the input, prints the public values
# it commits, and -o writes them, the key and the digest (the public values) as JSON. No proof is
# made.
#
# --bump builds the guests with SP1's bump allocator instead of its default heap.
#
# The host tool is built with SP1's portable executor by default (the `portable` feature), which
# runs about 25% slower than the native one but does not map the guest's memory in /dev/shm, where
# the larger programs need several GB. --cuda builds it with the native executor instead and the
# `cuda` feature, which lets SP1_PROVER=cuda prove on a GPU through sp1-gpu-server (sp1_runpod.sh),
# in a target directory of its own; prove always uses that build.
#
# prove runs under `taskset`: --cpus 32 (the default) is 0-15,96-111 (16 cores with both threads,
# NUMA node 0), --cpus 64 is 0-31,96-127 (32 cores with both threads), --cpu-list any other set;
# see sp1/README.md. The prover is killed as soon as its resident memory exceeds --max-memory-gb GB
# (10^9 bytes, default 50), checked every 2 seconds. SP1_PROVER selects the prover (cpu by default;
# mock checks the plumbing without proving).
#
# Proving memory grows with the size of the shards in flight (about 6.5 GiB for the prover plus up
# to 22-24 GiB per shard of SP1's default size; see sp1/README.md). prove therefore cuts smaller
# shards, --shard-log2 n, default 21: SP1 cuts a shard when its trace area reaches
# ELEMENT_THRESHOLD or a table's height reaches HEIGHT_THRESHOLD, and for this guest the area is
# reached first, at 48 to 200 trace elements per cycle depending on how much memory the
# transaction touches (see sp1/README.md). prove sets ELEMENT_THRESHOLD = 48 * 2^n,
# HEIGHT_THRESHOLD = 2^n and SHARD_SIZE (record preallocation, in cycles) = 2^n, except for those
# already set in the environment. SP1's own defaults are ELEMENT_THRESHOLD = 2^28 + 2^27, four
# times more. SP1_WORKER_NUM_CORE_WORKERS (default 4) sets how many shards are proven
# at once. prove prints all of these, the load average before the run, and the wall time and peak
# memory of the run.
#
# Needs SP1 6.10.0 (`sp1up --version v6.10.0`, which installs the `succinct` toolchain) and protoc.
# The host tool builds with the toolchain of sp1/rust-toolchain.toml.
set -euo pipefail
# Input and output paths are relative to the caller's directory, so the script does not cd.
sp1_dir=$(realpath "$(dirname "${BASH_SOURCE[0]}")/../sp1")

if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

[ $# -ge 1 ] || usage
cmd=$1
shift

bump=0
program=
cuda=0
cpu_list=0-15,96-111
max_memory_gb=50
shard_log2=21
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --bump) bump=1 ;;
    --program)
      program=${2:-}
      shift
      ;;
    --cuda) cuda=1 ;;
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
    --shard-log2)
      shard_log2=${2:?--shard-log2 needs a number}
      shift
      ;;
    *) args+=("$1") ;;
  esac
  shift
done
[ "$cmd" != prove ] || cuda=1

target_dir=$sp1_dir/script/target
cargo_args=(--release --locked)
features=()
if [ "$cuda" -eq 1 ]; then
  target_dir=$target_dir/cuda
  cargo_args+=(--no-default-features --target-dir "$target_dir")
  features+=(cuda)
fi
[ "$bump" -eq 0 ] || features+=(bump)
variant=default
[ "$bump" -eq 0 ] || variant=bump
elf=$sp1_dir/program/target/$program-$variant.elf
[ ${#features[@]} -eq 0 ] || cargo_args+=(--features "$(IFS=,; echo "${features[*]}")")
tool=$target_dir/release/aztec-sp1

function build {
  (cd "$sp1_dir/script" && cargo build "${cargo_args[@]}")
}

# Kills the process that $1 (a /usr/bin/time process) runs once its resident memory exceeds $2 GB.
function watch_memory {
  local parent=$1 limit_kb=$(($2 * 1000000000 / 1024)) pid rss
  while kill -0 "$parent" 2>/dev/null; do
    pid=$(pgrep -P "$parent" | head -1)
    if [ -n "$pid" ]; then
      rss=$(awk '/^VmRSS/ { print $2 }' "/proc/$pid/status" 2>/dev/null || true)
      if [ "${rss:-0}" -gt "$limit_kb" ]; then
        kill -9 "$pid"
        echo "KILLED: resident memory $rss KB exceeded the limit of $2 GB" >&2
        return
      fi
    fi
    sleep 2
  done
}

if [[ $cmd =~ ^(elf|execute|prove|vkey)$ ]] && [ -z "$program" ]; then
  echo "--program <program> is required: a binary of sp1/program/src/bin" >&2
  exit 1
fi

case "$cmd" in
  build)
    build
    ;;
  elf)
    echo "$elf"
    ;;
  prove)
    build
    export ELEMENT_THRESHOLD=${ELEMENT_THRESHOLD:-$((48 << shard_log2))}
    export HEIGHT_THRESHOLD=${HEIGHT_THRESHOLD:-$((1 << shard_log2))}
    export SHARD_SIZE=${SHARD_SIZE:-$((1 << shard_log2))}
    echo "CPU list: $cpu_list"
    echo "load average before the run: $(cut -d' ' -f1-3 /proc/loadavg)"
    echo "sharding: ELEMENT_THRESHOLD=$ELEMENT_THRESHOLD HEIGHT_THRESHOLD=$HEIGHT_THRESHOLD" \
      "SHARD_SIZE=$SHARD_SIZE"
    workers=$(env | grep '^SP1_WORKER_NUM_' | sort | paste -sd' ' || true)
    echo "SP1 worker counts: ${workers:-defaults}"
    echo "memory limit: $max_memory_gb GB"
    /usr/bin/time -f "wall %e s, peak memory %M KB, user %U s, system %S s" \
      taskset -c "$cpu_list" "$tool" prove --elf "$elf" "${args[@]}" &
    prover=$!
    watch_memory "$prover" "$max_memory_gb" &
    status=0
    wait "$prover" || status=$?
    exit "$status"
    ;;
  execute | vkey)
    build
    exec "$tool" "$cmd" --elf "$elf" "${args[@]}"
    ;;
  *)
    usage
    ;;
esac
