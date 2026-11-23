#!/usr/bin/env bash
# Builds and runs the AVM simulator guest in ZisK (see zisk/README.md).
#
#   zisk.sh build [--bump] [--no-dma] [--thin-lto]
#   zisk.sh elf [--program <program>] [--thin-lto] [--bump] [--no-dma]
#   zisk.sh check
#   zisk.sh execute (--avm-inputs <file|dir>... | --guest-input <file>) [--bump] [--no-dma]
#   zisk.sh corpus <dir> [-o results.csv] [--bump] [--no-dma]
#   zisk.sh prove (--avm-inputs <file|dir>... | --guest-input <file>) [--aggregate [--minimal]]
#                 [--bump] [--no-dma] [--minimal-memory] [--max-witness-stored <bytes>]
#                 [--number-threads-witness <n>] [-v...]
#                 [--cpus 32|64 | --cpu-list <list> | --cpu-quota <n>] [--max-memory-gb <n>]
#   zisk.sh profile (--avm-inputs <file|dir>... | --guest-input <file>) [--bump] [--no-dma]
#                   [--top <n>]
#   zisk.sh build|execute|prove|profile --program chonk ... --chonk <dir>...
#   zisk.sh build|execute|prove|profile --program honk ... --honk <dir>...
#   zisk.sh build|execute|prove|profile --program honk-epoch ... --honk-epoch <dir>
#   zisk.sh build|execute|prove|profile --program chonk-epoch ... --chonk-epoch <dir>
#   zisk.sh build|execute|prove|profile --program pilfflonk ... --pilfflonk-proof <file.json>
#   zisk.sh build|execute|prove|profile --program ipa ... --ipa <dir>... [--ipa-fold [--ipa-slopes]]
#   zisk.sh build|execute|profile --program zisk-final|zisk-final-compressed ... --zisk-proof <file>
#   zisk.sh vkey [--program honk-epoch --honk-epoch <dir> [-o keys.json]] [--proving-key <dir>]
#   zisk.sh vkey --program chonk-epoch --chonk-epoch <dir> [-o keys.json] [--proving-key <dir>]
#
# Every command takes the CPU options, which apply to builds too, and --thin-lto.
#
# elf prints the path of the ELF that build writes for the options given, without building.
#
# --program chonk builds and runs the Chonk verifier's program (zisk/program/src/bin/chonk.rs)
# instead of the AVM simulator's, on the Chonk proofs of --chonk: directories with a `proof` and a
# `vk`, as gen_chonk_vectors.sh writes them, verified as one batch. The program verifies SHA-256
# transcripts: proofs made with BB_CHONK_TRANSCRIPT=sha256, as in testdata/chonk-sha256. It commits
# a digest of the proofs' results, which execute and prove compare with a native run. --program honk
# does the same with the Keccak UltraHonk verifier's program (honk.rs) on the rollup proofs of
# --honk: directories with a `proof`, `public_inputs` and `vk`, as gen_honk_vectors.sh writes them.
# --program honk-epoch runs the honk-epoch program (honk-epoch.rs) on the fixture directory of
# --honk-epoch, as gen_epoch_fixture.sh writes it, and compares the digest of its output with a
# native run's: it verifies the transactions' tx base proofs. --program chonk-epoch does the same
# with the chonk-epoch program (chonk-epoch.rs) on the fixture directory of --chonk-epoch, whose
# transactions' Chonk proofs it verifies itself, with SHA-256 transcripts: a fixture of
# gen_epoch_fixture.sh -c, proven with BB_CHONK_TRANSCRIPT=sha256. chonk-epoch computes the tx
# hashes as the node does (SHA-256); honk-epoch takes the tx bases' (Poseidon2). Both check the
# proofs' IPA openings through their fold, whose IPA proof and SRS MSM slopes the host makes when
# it loads the fixture.
# execute --steps-only, for these programs, reports only the steps and the emulation time from
# ziskemu's metrics, which emulate about twice as fast as its statistics (precompile counts, free
# calls and the cost estimate).
# --program pilfflonk runs ZisK's pilfflonk verifier's program (pilfflonk.rs, crate zisk-pilfflonk-verifier) on
# the JSON proof of --pilfflonk-proof, as the release's sample
# l1-contracts/test/vendor/zisk/blake3_pilfflonk.json (programVK, publicValues, proofBytes): it
# verifies a ZisK blake3 SNARK inside a ZisK program, and commits the program key and the SHA-256
# of the public values.
# --program ipa runs the IPA check's program (ipa.rs) on the IPA claims and IPA proofs of the tx
# base proofs of --ipa (directories with a `proof`, as for --honk): one claim with aztec_ipa's
# verify, several as one combination with verify_combined, or, with --ipa-fold, through their fold
# with verify_folded, the host proving the folded claim (on --ipa-fold-threads threads, 8 by
# default); it commits a digest of the claims. With --ipa-slopes the host also records the slopes
# of the SRS MSM's bucket additions, which the program's additions take instead of inverses; the
# epoch fixture always carries them. Its SRS data comes from scripts/gen_ipa_srs.sh, which the
# build runs first. Each program builds alone (`cargo-zisk build --bin`).
#
# --program zisk-final and --program zisk-final-compressed run the programs that verify a ZisK
# proof of the blake3 proving key (zisk-final.rs: the final STARK of the vadcop_final stage;
# zisk-final-compressed.rs: the compressed stage), on the saved proof of --zisk-proof (as
# cargo-zisk prove or wrap writes it). The host strips the seed trailer and verifies the proof
# natively; the stage of the proof picks the program that must run it. The program commits the
# program VK the proof is for, which execute compares with the native run's.
#
# The guest (zisk/program) builds with ZisK's toolchain through `cargo-zisk build`; the host tool
# (zisk/script, crate aztec-zisk) is a member of the main workspace and drives ZisK's
# command-line tools: ziskemu executes, cargo-zisk proves. Builds run on the CPUs of the CPU options
# (see prove), and the guest is rebuilt only when one of its sources is newer than its ELF.
#
# --bump builds the guest with ziskos's bump allocator, which never frees, instead of ZisK's
# dlmalloc heap (the default, which frees as SP1's default heap does). --no-dma builds it with
# memory copies, fills and comparisons as ordinary instructions, as in SP1, instead of ZisK's DMA
# precompiles, each kind of which adds fixed-size segments to every proof. Several --avm-inputs, or
# a directory of them, make one batch: the guest simulates their transactions in order, sharing the
# bytecodes they retrieve, and commits the summary of the first.
#
# --thin-lto builds the guest with thin link-time optimization and 16 codegen units per crate
# (cargo's lto = "thin" and codegen-units = 16, instead of the program's "fat" and 1), to an ELF of
# its own: code generation and the LTO pass then run on many threads, and thin LTO still inlines
# across them. For the honk program it builds in 36 s instead of 4 minutes and takes about 2% more
# steps, which suits measuring a change; reported numbers come from the default build. (Without
# LTO, the steps double with 16 codegen units and grow 15% with one.)
#
# check runs cargo fmt on the guest, checks that it resolves the same versions as the main
# workspace for every package of avm-guest's dependency tree, and executes the committed
# fixture.
#
# prove proves each segment of the execution and verifies the proofs, as SP1's core mode does;
# --aggregate also aggregates them into one final proof, as SP1's compressed mode does, and
# --minimal then proves that proof once more in ZisK's smaller STARK (its vadcop_final_compressed
# stage), at the cost of more proving time. It runs in a
# systemd user scope whose memory limit (MemoryMax, --max-memory-gb GB, 10^9 bytes, default 50) the
# kernel enforces on every process of the prover, under `taskset`: --cpus 32 (the default) is
# 0-15,96-111 (16 cores with both threads, NUMA node 0), --cpus 64 is 0-31,96-127, --cpu-list any
# other set. --cpu-quota n instead lets the prover and the builds run on any CPU, with at most n
# CPUs' worth of time (the scope's CPUQuota, which the kernel enforces). RAYON_NUM_THREADS and
# OMP_NUM_THREADS are set to the number of CPUs. It prints the load
# average before the run, the wall time and largest resident process, and the scope's peak memory:
# anonymous memory (the prover's own) sampled every second, and the kernel's peak, which also counts
# the page cache of the proving key. --minimal-memory and --max-witness-stored are ZisK's options to
# lower its memory use, --number-threads-witness sets the threads of each witness computation (8 by
# default), and -v makes ZisK log the time of each step.
#
# vkey prints the keys ZisK's Solidity verifier takes for the guest, without proving: the program
# key, which ZisK's ROM setup (cargo-zisk-dev program-setup, run in the work directory) derives
# from the ELF, and the key of the release's final aggregation circuit, from the proving key
# (~/.zisk/provingKey by default). With an epoch program and its fixture it also executes the
# program on the fixture and prints the 512 bytes of public values its proof would carry, and -o
# writes them, the keys and the digest as JSON. Like every command, it uses the default build unless
# given --bump, --no-dma or --thin-lto. The ROM setup goes on to build the assembly emulator, which
# the key does not need and which fails to link without libgmp; vkey notes such a failure.
#
# profile builds a copy of the guest with line tables (cargo's debug = "line-tables-only", in an
# ELF named *-lines.elf), which leave its code as it is, executes it in ziskemu with the count of
# every instruction, and prints where the steps go: by function, by part of Machine::step (its
# fetch, and the arms of its match on the opcode), by source line and by inlined function. It needs
# LLVM's llvm-symbolizer, or llvm-symbolizer-<version>, on the PATH (Ubuntu package llvm).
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
thin_lto=0
program=avm
cpu_list=0-15,96-111
cpu_quota=
cpu_options=0
max_memory_gb=50
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --bump) bump=1 ;;
    --no-dma) no_dma=1 ;;
    --thin-lto) thin_lto=1 ;;
    --program)
      program=${2:-}
      case "$program" in
        avm | chonk | honk | honk-epoch | chonk-epoch | ipa | pilfflonk | zisk-final | zisk-final-compressed) ;;
        *)
          echo "--program takes avm, chonk, honk, honk-epoch, chonk-epoch, ipa, pilfflonk, zisk-final or zisk-final-compressed" >&2
          exit 1
          ;;
      esac
      shift
      ;;
    --cpus)
      case "${2:-}" in
        32) cpu_list=0-15,96-111 ;;
        64) cpu_list=0-31,96-127 ;;
        *)
          echo "--cpus takes 32 or 64; use --cpu-list for other sets" >&2
          exit 1
          ;;
      esac
      cpu_options=$((cpu_options + 1))
      shift
      ;;
    --cpu-list)
      cpu_list=${2:?--cpu-list needs a CPU list}
      cpu_options=$((cpu_options + 1))
      shift
      ;;
    --cpu-quota)
      cpu_quota=${2:-}
      if ! [[ $cpu_quota =~ ^[1-9][0-9]*$ ]]; then
        echo "--cpu-quota takes a number of CPUs" >&2
        exit 1
      fi
      cpu_options=$((cpu_options + 1))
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
if [ "$cpu_options" -gt 1 ]; then
  echo "give one of --cpus, --cpu-list and --cpu-quota" >&2
  exit 1
fi

variant=default
if [ "$bump" -eq 1 ] && [ "$no_dma" -eq 1 ]; then
  variant=bump-no-dma
elif [ "$bump" -eq 1 ]; then
  variant=bump
elif [ "$no_dma" -eq 1 ]; then
  variant=no-dma
fi
[ "$thin_lto" -eq 0 ] || variant=$variant-thin-lto
if [ "$program" != avm ]; then
  bin=$program
  work_dir=$root/target/zisk-work/$program-$variant
else
  bin=aztec-zisk-program
  work_dir=$root/target/zisk-work/$variant
fi
elf=$zisk_dir/program/target/$bin-$variant.elf
lines_elf=$zisk_dir/program/target/$bin-$variant-lines.elf
tool=$root/target/release/aztec-zisk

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

if [ -n "$cpu_quota" ]; then
  threads=$cpu_quota
else
  threads=$(cpu_count "$cpu_list")
fi

# Runs a command on the CPUs of the CPU options: under `taskset` for a CPU list, or in a systemd
# user scope whose CPU quota the kernel enforces, on any CPU.
function on_cpus {
  if [ -n "$cpu_quota" ]; then
    systemd-run --user --scope --quiet -p CPUQuota="${cpu_quota}00%" "$@"
  else
    taskset -c "$cpu_list" "$@"
  fi
}

# Whether a source of the guest is newer than the ELF $1, or there is no such ELF.
function guest_stale {
  [ ! -f "$1" ] || [ -n "$(find "$root/crates" "$zisk_dir/program/src" \
    "$zisk_dir/program/Cargo.toml" "$zisk_dir/program/Cargo.lock" -newer "$1" -print -quit)" ]
}

# Builds the guest of the variant to the ELF $1 if it is stale, on the CPUs of the CPU options,
# with the debug information $2 (cargo's profile setting `debug`; none by default). cargo-zisk
# build passes cargo a linker script at a new temporary path each time, so cargo rebuilds the whole
# guest (about 3 minutes) on every call. All variants build to the same path, so the ELF is copied
# to a name of its variant.
function build_guest {
  local out=$1 debug=${2:-} features=() rustflags=
  [ "$bump" -eq 0 ] || features=(--no-default-features)
  # ZisK's compiler lowers copies, fills and comparisons to DMA instructions itself (its target
  # feature zisk-dma), and the program's no-dma feature replaces the C functions that remain.
  if [ "$no_dma" -eq 1 ]; then
    features+=(--features no-dma)
    rustflags="-C target-feature=-zisk-dma"
  fi
  export CARGO_BUILD_JOBS=$threads
  if guest_stale "$out"; then
    (cd "$zisk_dir/program" &&
      export CARGO_TARGET_RISCV64IMA_ZISK_ZKVM_ELF_RUSTFLAGS=$rustflags &&
      if [ -n "$debug" ]; then export CARGO_PROFILE_RELEASE_DEBUG=$debug; fi &&
      if [ "$thin_lto" -eq 1 ]; then
        export CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
      fi &&
      on_cpus cargo-zisk build --release --bin "$bin" "${features[@]}")
    cp "$zisk_dir/program/target/elf/riscv64ima-zisk-zkvm-elf/release/$bin" "$out"
  fi
}

# Builds the host tool, and the guest if it is stale. Both link the IPA check, whose SRS data
# gen_ipa_srs.sh writes once.
function build {
  "$root/scripts/gen_ipa_srs.sh"
  build_guest "$elf"
  (cd "$root" && on_cpus cargo build --release --locked -p aztec-zisk)
}

# LLVM's symbolizer: llvm-symbolizer, or the llvm-symbolizer-<version> of the latest version.
function symbolizer {
  command -v llvm-symbolizer ||
    compgen -c | grep -E '^llvm-symbolizer-[0-9]+$' | sort -t- -k3 -n | tail -n 1 || true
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
  # avm-guest's subtree in both lockfiles, package by package.
  local native guest drift=0
  native=$(cd "$root" && tree_versions -p avm-guest --target all)
  guest=$(cd "$zisk_dir/program" && tree_versions -p avm-guest --target all)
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
  local public_tx
  public_tx=$(ls "$root"/testdata/epoch/txs/*/avm_inputs.bin | sort -V | head -n 1)
  "$tool" execute --elf "$elf" --work-dir "$work_dir" --avm-inputs "$public_tx" || failed=1
  return "$failed"
}

case "$cmd" in
  build)
    build
    ;;
  elf)
    echo "$elf"
    ;;
  check)
    check
    ;;
  prove)
    build
    # The CPU list the prover is pinned to, none with a CPU quota.
    pin=$cpu_list
    scope_cpu=()
    if [ -n "$cpu_quota" ]; then
      pin=
      scope_cpu=(-p CPUQuota="${cpu_quota}00%")
      echo "CPUs: any, with a quota of $cpu_quota CPUs ($threads threads)"
    else
      echo "CPU list: $cpu_list ($threads threads)"
    fi
    echo "load average before the run: $(cut -d' ' -f1-3 /proc/loadavg)"
    echo "memory limit: $max_memory_gb GB"
    peak_file=$(mktemp)
    status=0
    RAYON_NUM_THREADS=$threads OMP_NUM_THREADS=$threads PEAK_FILE=$peak_file \
      systemd-run --user --scope --quiet -p MemoryMax=$((max_memory_gb * 1000000000)) \
      -p MemorySwapMax=0 "${scope_cpu[@]}" \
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
        if [ -n "$0" ]; then set -- taskset -c "$0" "$@"; fi
        /usr/bin/time -f "wall %e s, largest resident process %M KB, user %U s, system %S s" \
          "$@" || status=$?
        kill "$sampler"
        echo "scope peak memory: $(($(cat "$PEAK_FILE") / 1000000)) MB anonymous," \
          "$(($(cat "$cg/memory.peak") / 1000000)) MB with the page cache;" \
          "OOM kills $(awk "/^oom_kill / { print \$2 }" "$cg/memory.events")"
        if [ -r "$cg/cpu.stat" ]; then
          echo "scope CPU time:" \
            "$(awk "/^usage_usec / { printf \"%.0f\", \$2 / 1e6 }" "$cg/cpu.stat") s used," \
            "throttled by the quota for $(awk "/^throttled_usec / { printf \"%.0f\", \$2 / 1e6 }" \
              "$cg/cpu.stat") s"
        fi
        exit "$status"
      ' "$pin" "$tool" prove --elf "$elf" --work-dir "$work_dir" "${args[@]}" \
      || status=$?
    rm -f "$peak_file"
    exit "$status"
    ;;
  execute | corpus | vkey)
    build
    exec "$tool" "$cmd" --elf "$elf" --work-dir "$work_dir" "${args[@]}"
    ;;
  profile)
    llvm_symbolizer=$(symbolizer)
    if [ -z "$llvm_symbolizer" ]; then
      echo "profile needs LLVM's llvm-symbolizer on the PATH" >&2
      exit 1
    fi
    "$root/scripts/gen_ipa_srs.sh"
    build_guest "$lines_elf" line-tables-only
    (cd "$root" && on_cpus cargo build --release --locked -p aztec-zisk)
    exec "$tool" profile --elf "$lines_elf" --work-dir "$work_dir" --symbolizer "$llvm_symbolizer" \
      "${args[@]}"
    ;;
  *)
    usage
    ;;
esac
