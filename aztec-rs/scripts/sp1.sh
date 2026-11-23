#!/usr/bin/env bash
# Builds and runs the guest programs in SP1 (see sp1/README.md): the AVM simulator's by default, the
# others with --program.
#
#   sp1.sh build [--bump] [--full-output] [--no-profiling]
#   sp1.sh check
#   sp1.sh execute (--avm-inputs <file> | --guest-input <file>) [--bump] [--full-output]
#                  [--no-profiling]
#   sp1.sh corpus <dir> [-o results.csv] [--bump] [--full-output] [--no-profiling]
#   sp1.sh prove (--avm-inputs <file> | --guest-input <file>) [--mode core|compressed|plonk|groth16]
#                [-o proof.bin] [--bump] [--full-output] [--shard-log2 <n>]
#                [--cpus 32|64 | --cpu-list <list>] [--max-memory-gb <n>]
#   sp1.sh vkey [--bump] [--full-output]
#   sp1.sh vkey --program honk-epoch --honk-epoch <dir> [-o keys.json]
#   sp1.sh execute --program chonk --chonk <dir>... [--no-profiling]
#   sp1.sh execute --program honk --honk <dir>... [--no-profiling]
#   sp1.sh execute --program honk-epoch --honk-epoch <dir> [--no-profiling]
#   sp1.sh execute --program ipa --ipa <dir>... [--no-profiling]
#   sp1.sh prove --program honk-epoch --honk-epoch <dir> [--mode core|compressed|plonk|groth16]
#                [-o proof.bin] [--shard-log2 <n>] [--cpus 32|64 | --cpu-list <list>]
#                [--max-memory-gb <n>]
#
# --program chonk executes the Chonk verifier's program (program/src/bin/chonk.rs) instead of the
# AVM simulator's guest, on the Chonk proofs of --chonk: directories with a `proof` and a `vk`, as
# gen_chonk_vectors.sh writes them, verified as one batch. The program verifies SHA-256
# transcripts: proofs made with BB_CHONK_TRANSCRIPT=sha256, as in testdata/chonk-sha256. It commits
# a digest of
# the proofs' results, compared with a native run's. --program honk does the same with the Keccak
# UltraHonk verifier's program (honk.rs) on the rollup proofs of --honk: directories with a
# `proof`, `public_inputs` and `vk`, as gen_honk_vectors.sh writes them. --program honk-epoch
# executes the honk-epoch program (honk-epoch.rs), which verifies the transactions' tx base proofs,
# on the fixture directory of --honk-epoch, as gen_epoch_fixture.sh writes it, and compares the
# digest of its output with a native run's; prove --program honk-epoch proves it (the tool's
# honk-epoch-prove). The chonk-epoch program is ZisK's only (zisk.sh). --program ipa executes the
# IPA check's program (ipa.rs) on the IPA claims and IPA proofs of the tx base proofs of --ipa
# (directories with a `proof`, as for --honk): one claim with aztec_ipa's verify, several as one
# batch with verify_batch; it commits a digest of the claims. All the programs are built together,
# and the build first runs gen_ipa_srs.sh for the IPA check's SRS data.
#
# vkey prints the verification key hash of the guest, `vk.bytes32()` of SP1's setup of its ELF: the
# program key SP1's verifier contract takes. With --program honk-epoch --honk-epoch <dir> it
# prints the honk-epoch program's, which the light node and the CPU prover both compute and must
# agree on, and the public values the program commits on the fixture, from an execution; -o writes
# them, the key and the digest as JSON. No proof is made.
#
# check runs cargo fmt and clippy in both SP1 workspaces (the main workspace excludes them), checks
# that the guest resolves the same versions as the main workspace for every package of
# avm-guest's dependency tree, and that no arkworks crate has `asm` or `parallel` enabled in the
# guest build, then executes the committed fixture.
#
# --bump builds the guest with SP1's bump allocator instead of its default heap.
#
# The guest commits a short summary of its output by default; --full-output makes it commit the
# whole output (about 157 KB, 12 M cycles of encoding and hashing), compared byte for byte with the
# native output.
#
# The host tool is built with sp1-sdk's `profiling` feature by default, which fills the per-stage
# cycle counts but runs SP1's executor about 25% slower. --no-profiling builds it without, in a
# separate target directory, and with the `cuda` feature, which lets SP1_PROVER=cuda prove on a
# GPU through sp1-gpu-server (sp1_runpod.sh); prove always uses that build.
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
program=avm
full_output=0
profiling=1
cpu_list=0-15,96-111
max_memory_gb=50
shard_log2=21
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --bump) bump=1 ;;
    --program)
      program=${2:-}
      case "$program" in
        avm | chonk | honk | honk-epoch | ipa) ;;
        *)
          echo "--program takes avm, chonk, honk, honk-epoch or ipa" >&2
          exit 1
          ;;
      esac
      shift
      ;;
    --full-output) full_output=1 ;;
    --no-profiling) profiling=0 ;;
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
[ "$cmd" != prove ] || profiling=0

target_dir=$sp1_dir/script/target
cargo_args=(--release --locked)
features=()
if [ "$profiling" -eq 0 ]; then
  target_dir=$target_dir/no-profiling
  cargo_args+=(--no-default-features --target-dir "$target_dir")
  features+=(cuda)
fi
[ "$bump" -eq 0 ] || features+=(bump)
[ "$full_output" -eq 0 ] || features+=(full-output)
[ ${#features[@]} -eq 0 ] || cargo_args+=(--features "$(IFS=,; echo "${features[*]}")")
tool=$target_dir/release/aztec-sp1

function build {
  "$sp1_dir/../scripts/gen_ipa_srs.sh"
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

# Prints "name version" for each package of a cargo tree, run with the extra arguments given.
function tree_versions {
  cargo tree --locked -e normal --prefix none --format '{p}' "$@" \
    | grep -v 'proc-macro' | awk '{ print $1, $2 }' | sort -u
}

function check {
  local failed=0
  for ws in program script; do
    (cd "$sp1_dir/$ws" && cargo fmt --check) || failed=1
  done
  (cd "$sp1_dir/program" && cargo clippy --locked --all-targets -- -D warnings) || failed=1
  (cd "$sp1_dir/script" && cargo clippy --release --locked --all-targets -- -D warnings) || failed=1
  (cd "$sp1_dir/script" && cargo clippy --release --locked --all-targets --no-default-features \
    --features cuda --target-dir "$sp1_dir/script/target/no-profiling" -- -D warnings) || failed=1

  # The guest has its own lockfile, so it could resolve a shared crate to another version. Compare
  # avm-guest's subtree in both lockfiles, package by package. The guest's subtree can have
  # extra packages, enabled by features that SP1's crates turn on; those are not drift.
  local native guest drift=0
  native=$(cd "$sp1_dir/.." && tree_versions -p avm-guest --target all)
  guest=$(cd "$sp1_dir/program" && tree_versions -p avm-guest --target all)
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

  # sp1-lib enables serde/std in the guest, which is expected; asm or parallel on arkworks is not.
  local guest_rustc ark
  guest_rustc=$(rustup which --toolchain succinct rustc)
  ark=$(cd "$sp1_dir/program" && RUSTC=$guest_rustc cargo tree --locked -e normal --prefix none \
    --format '{p}|{f}' --target riscv64im-succinct-zkvm-elf | grep '^ark-' | grep -v proc-macro \
    | sed 's/ (\*)$//' | sort -u)
  echo "arkworks features in the guest build:"
  sed 's/^/  /' <<<"$ark"
  if grep -qE '\|(.*,)?(asm|parallel)(,|$)' <<<"$ark"; then
    echo "an arkworks crate has asm or parallel enabled in the guest build" >&2
    failed=1
  fi

  build
  local public_tx
  public_tx=$(ls "$sp1_dir"/../testdata/epoch/txs/*/avm_inputs.bin | sort -V | head -n 1)
  "$tool" execute --avm-inputs "$public_tx" || failed=1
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
    case "$program" in
      avm) prove_cmd=prove ;;
      honk-epoch) prove_cmd=honk-epoch-prove ;;
      *)
        echo "prove takes --program avm or honk-epoch" >&2
        exit 1
        ;;
    esac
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
      taskset -c "$cpu_list" "$tool" "$prove_cmd" "${args[@]}" &
    prover=$!
    watch_memory "$prover" "$max_memory_gb" &
    status=0
    wait "$prover" || status=$?
    exit "$status"
    ;;
  execute | corpus | vkey)
    build
    if [ "$program" != avm ]; then
      case "$cmd/$program" in
        execute/*) exec "$tool" "$program-execute" "${args[@]}" ;;
        vkey/honk-epoch) exec "$tool" honk-epoch-vkey "${args[@]}" ;;
        *)
          echo "--program $program takes execute, and vkey for honk-epoch" >&2
          exit 1
          ;;
      esac
    fi
    exec "$tool" "$cmd" "${args[@]}"
    ;;
  *)
    usage
    ;;
esac
