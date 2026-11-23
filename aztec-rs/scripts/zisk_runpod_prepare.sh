#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove jobs with ZisK through
# zisk_runpod.sh, into a directory and a tarball of it.
#
#   zisk_runpod_prepare.sh [-o <dir>] [--thin-lto] [--no-asm-check] [--keep-dir]
#                          [--job <name> [--program <program>] <input options>]...
#
# A job is a guest program and the input the host tool makes its ZisK input file from: the
# program and input options of zisk.sh (see its header), for the programs avm, chonk, honk,
# honk-epoch, chonk-epoch, ipa, pilfflonk, zisk-final and zisk-final-compressed. Everything after
# `--job <name>` up to the next --job is that job's: --program (avm by default, as in zisk.sh) and
# the options `aztec-zisk execute` takes, which relative paths in are the caller's. The options of
# the bundle as a whole (-o, --thin-lto, --no-asm-check, --keep-dir) go before the first --job.
# Without a --job, the bundle is the one job epoch-72: honk-epoch on corpus/epoch-72. For example,
# one bundle with two epochs of one program and the inner proofs of the recursion guests:
#
#   zisk_runpod_prepare.sh \
#     --job epoch-72 --program honk-epoch --honk-epoch corpus/epoch-72 \
#     --job chonk-32 --program chonk-epoch --chonk-epoch corpus/chonk-32 \
#     --job final --program zisk-final --zisk-proof testdata/zisk-recursion/vadcop_final.proof \
#     --job sample --program pilfflonk --pilfflonk-proof ../l1-contracts/test/vendor/zisk/blake3_pilfflonk.json
#
# It builds the host tool and the ELF of each distinct program with zisk.sh, the default build (with
# DMA) and fat LTO, or thin with --thin-lto. zisk.sh rebuilds a guest only when one of its sources
# is newer than its ELF (about 4 minutes), and cargo rebuilds the tool only when it changed. It
# then writes <dir>, target/zisk-runpod by default:
#
#   zisk_runpod.sh, ziskup.sh, runpod_lib.sh, runpod_stages.sh, runpod_watchlog.sh
#                                  the scripts the machine runs
#   cuda_peer_check.py             checks the machine's direct GPU-to-GPU copies (a diagnostic)
#   bin/aztec-zisk               the host tool
#   lib/cuda_peer_shim.so          hides direct GPU-to-GPU access from the prover, which
#                                  zisk_runpod.sh prove preloads with several GPUs in one process
#                                  (built here from scripts/cuda_peer_shim.c with gcc)
#   elf/<program>.elf              the ELF of each program the jobs use
#   inputs/<job>.input.bin         each job's ZisK input file (6 MB for honk-epoch's epoch-72)
#   asm-cache/*.bin                the four binaries of ZisK's assembly emulator for each ELF
#                                  (360 MB, 125 MB in the tarball, per ELF), which zisk_runpod.sh
#                                  prove --asm puts in ~/.zisk/cache so the prover doesn't build
#                                  them (ROM_SETUP)
#   BUILD_INFO                     the commit, whether the tree was dirty, the build (fat or thin
#                                  LTO), each job and its program, each file's sha256, ZisK's
#                                  version, and each job's steps and public output's sha256
#
# It executes the jobs at the same time, each once, with the host tool on the ELF it ships and
# ziskemu's metrics (steps only), which compares its public output with a native run's and writes
# the input file and the output, and checks that the input file it ships is that one, byte for
# byte. So the machine proves the input file as it is, without loading or checking the job's input,
# and packs it into <dir>.tar.gz, the file to copy. It then removes <dir>, which holds the same
# files unpacked (380 MB for one job), unless --keep-dir is given; the tarball is what gets reused.
# Before it touches <dir>, it runs ZisK's program-setup on each ELF: the assembly generation and
# build that `zisk_runpod.sh prove --asm` starts with, which fails for an ELF whose initialised
# data is over 2^22 words. It first counts those words itself, from the program headers, and stops
# at once if there are too many. It needs libgmp-dev (the emulator links -lgmp -lgmpxx). Of the
# files it writes in ~/.zisk/cache (2 GB for each ELF) it moves the emulator's binaries into the
# tarball's asm-cache and removes the rest: the prover only looks for the binaries, and makes the
# ROM trace file again in a second. --no-asm-check skips the count, program-setup and asm-cache, for
# a tarball whose proofs will run without --asm.
# ZisK's GPU release and proving key are not in it: zisk_runpod.sh setup downloads them on the
# machine.
set -euo pipefail
# Paths are relative to the caller's directory, so the script does not cd.
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
source "$root/scripts/runpod_lib.sh"
zisk_version=1.4.0-alpha
programs_known=(avm chonk honk honk-epoch chonk-epoch ipa pilfflonk zisk-final zisk-final-compressed)
export PATH=$HOME/.zisk/bin:$PATH

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

# The 8-byte words of an ELF's initialised data: the file bytes of its loadable segments that are
# not executable, each rounded up to a word. ZisK's assembly emulator keeps 64 MiB of memory-ops
# trace for them, 16 bytes per word.
function init_data_words {
  local type filesiz rest words=0
  while read -r type _ _ _ filesiz _ rest; do
    if [ "$type" = LOAD ] && [[ ${rest% *} != *E* ]]; then
      words=$((words + (filesiz + 7) / 8))
    fi
  done < <(readelf -lW "$1")
  echo "$words"
}
max_init_data_words=$((1 << 22))

# The name of the guest binary of a program: zisk.sh's.
function guest_bin {
  if [ "$1" = avm ]; then echo aztec-zisk-program; else echo "$1"; fi
}

out=$root/target/zisk-runpod
asm_check=1
keep_dir=0
thin_lto=0
names=()
programs=()
# The options of job i are in the array job_args_<i>.
while [ $# -gt 0 ]; do
  if [ ${#names[@]} -gt 0 ] && [ "$1" != --job ]; then
    last=$((${#names[@]} - 1))
    if [ "$1" = --program ]; then
      [ $# -ge 2 ] || usage
      if [[ " ${programs_known[*]} " != *" $2 "* ]]; then
        echo "--program takes ${programs_known[*]}" >&2
        exit 1
      fi
      programs[last]=$2
      shift 2
    else
      declare -n job_args=job_args_$last
      job_args+=("$1")
      unset -n job_args
      shift
    fi
    continue
  fi
  case "$1" in
    --no-asm-check) asm_check=0 ;;
    --keep-dir) keep_dir=1 ;;
    --thin-lto) thin_lto=1 ;;
    --job)
      name=${2:-}
      if ! [[ $name =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]]; then
        echo "--job needs a name of letters, digits, '.', '_' and '-'" >&2
        exit 1
      fi
      if [[ " ${names[*]-} " == *" $name "* ]]; then
        echo "two jobs are named $name" >&2
        exit 1
      fi
      declare -a "job_args_${#names[@]}=()"
      names+=("$name")
      programs+=(avm)
      shift
      ;;
    -o)
      out=$(realpath -m "${2:?-o needs a directory}")
      shift
      ;;
    *) usage ;;
  esac
  shift
done

if [ ${#names[@]} -eq 0 ]; then
  if [ ! -d "$root/corpus/epoch-72" ]; then
    echo "no $root/corpus/epoch-72: write it with scripts/gen_epoch_fixture.sh, or give --job" >&2
    exit 1
  fi
  names=(epoch-72)
  programs=(honk-epoch)
  job_args_0=(--honk-epoch "$root/corpus/epoch-72")
fi

# The distinct programs, in the order of the jobs.
distinct=()
for program in "${programs[@]}"; do
  if [[ " ${distinct[*]-} " != *" $program "* ]]; then distinct+=("$program"); fi
done

runpod_check_output "$out"
if [ "$asm_check" -eq 1 ] \
  && ! echo 'int main(void) { return 0; }' | gcc -x c - -lgmp -lgmpxx -o /dev/null 2>/dev/null; then
  echo "cannot link -lgmp -lgmpxx, which ZisK's assembly emulator needs: install libgmp-dev (or pass --no-asm-check)" >&2
  exit 1
fi

variant=default
build_options=()
if [ "$thin_lto" -eq 1 ]; then
  variant=default-thin-lto
  build_options=(--thin-lto)
fi
for program in "${distinct[@]}"; do
  "$root/scripts/zisk.sh" build --program "$program" "${build_options[@]}"
done

function built_elf {
  echo "$root/zisk/program/target/$(guest_bin "$1")-$variant.elf"
}

asm_stage=$root/target/zisk-work/asm-cache
mkdir -p "$root/target/zisk-work"
if [ "$asm_check" -eq 1 ]; then
  rm -rf -- "${asm_stage:?}"
  mkdir -p "$asm_stage" "$HOME/.zisk/cache"
  for program in "${distinct[@]}"; do
    elf=$(built_elf "$program")
    init_words=$(init_data_words "$elf")
    echo "$program: the ELF's initialised data: $init_words words, of the $max_init_data_words the assembly emulator accepts"
    if [ "$init_words" -gt "$max_init_data_words" ]; then
      echo "$program: the ELF's initialised data is over $max_init_data_words words: proofs with --asm would fail in ROM_SETUP" >&2
      exit 1
    fi
    echo "$program: setting up the assembly emulator for the ELF (zisk_runpod.sh prove --asm)"
    asm_log=$root/target/zisk-work/asm-setup-$program.log
    cache_before=$(mktemp)
    ls "$HOME/.zisk/cache" | sort >"$cache_before"
    asm_status=0
    new_files=$asm_stage-$program
    rm -rf -- "${new_files:?}"
    mkdir -p "$new_files"
    cargo-zisk-dev program-setup -e "$elf" >"$asm_log" 2>&1 || asm_status=$?
    ls "$HOME/.zisk/cache" | sort | comm -13 "$cache_before" - | while read -r file; do
      if [ "$asm_status" -eq 0 ] && [[ $file =~ ^[0-9a-f]{64}-[a-z]+\.bin$ ]]; then
        mv "$HOME/.zisk/cache/$file" "$new_files/"
      else
        rm -f -- "${HOME:?}/.zisk/cache/$file"
      fi
    done
    rm -f "$cache_before"
    if [ "$asm_status" -ne 0 ]; then
      sed 's/\x1b\[[0-9;]*m//g' "$asm_log" | grep -a -E -A3 'panicked|rror' | tail -n 12 | sed 's/^/  /' >&2
      echo "$program: the assembly emulator's setup failed for the ELF (full log: $asm_log); proofs with --asm would fail" >&2
      exit 1
    fi
    if [ -z "$(ls -A "$new_files")" ]; then
      echo "$program: program-setup wrote no emulator binaries (<hash>-<target>.bin) in ~/.zisk/cache; see $asm_log" >&2
      exit 1
    fi
    echo "$program: the emulator's binaries: $(ls "$new_files" | wc -l) files"
    mv "$new_files"/* "$asm_stage/"
    rmdir "$new_files"
  done
  echo "the emulator's binaries: $(ls "$asm_stage" | wc -l) files, $(du -sh "$asm_stage" | cut -f1)"
fi

runpod_new_output "$out"
mkdir -p "$out/bin" "$out/lib" "$out/elf" "$out/inputs"
cp "$root/scripts/zisk_runpod.sh" "$root/scripts/ziskup.sh" "$root/scripts/runpod_lib.sh" \
  "$root/scripts/runpod_stages.sh" "$root/scripts/runpod_watchlog.sh" \
  "$root/scripts/cuda_peer_check.py" "$out/"
cp "$root/target/release/aztec-zisk" "$out/bin/"
gcc -O2 -Wall -shared -fPIC -o "$out/lib/cuda_peer_shim.so" "$root/scripts/cuda_peer_shim.c" -ldl
for program in "${distinct[@]}"; do
  cp "$(built_elf "$program")" "$out/elf/$program.elf"
done
if [ "$asm_check" -eq 1 ]; then
  mkdir -p "$out/asm-cache"
  mv "$asm_stage"/* "$out/asm-cache/"
fi
steps=()
outputs=()
echo "executing ${names[*]} at the same time"
pids=()
for i in "${!names[@]}"; do
  name=${names[$i]}
  declare -n job_args=job_args_$i
  "$out/bin/aztec-zisk" execute --elf "$out/elf/${programs[$i]}.elf" "${job_args[@]}" \
    --work-dir "$root/target/zisk-work/runpod-$name" --steps-only \
    >"$root/target/zisk-work/runpod-$name.log" 2>&1 &
  unset -n job_args
  pids+=($!)
done
statuses=()
for pid in "${pids[@]}"; do
  status=0
  wait "$pid" || status=$?
  statuses+=("$status")
done
for i in "${!names[@]}"; do
  name=${names[$i]}
  work=$root/target/zisk-work/runpod-$name
  log=$work.log
  if [ "${statuses[$i]}" -ne 0 ]; then
    cat "$log" >&2
    echo "$name: aztec-zisk execute exited with status ${statuses[$i]}" >&2
    exit 1
  fi
  echo "$name (${programs[$i]}):"
  grep -E '^(steps|public (output|values)):' "$log" | sed 's/^/  /' || true
  if ! grep -q -E '^public (output|values): equal' "$log"; then
    echo "$name: the public output differs from the native run's" >&2
    exit 1
  fi
  steps+=("steps $name $(sed -n 's/^steps: \([0-9]*\).*/\1/p' "$log")")
  outputs+=("outputs $name $(sha256sum "$work/outputs.bin" | cut -d' ' -f1)")
  cp "$work/input.bin" "$out/inputs/$name.input.bin"
  if ! cmp -s "$work/input.bin" "$out/inputs/$name.input.bin"; then
    echo "$name: the shipped input file differs from the one executed" >&2
    exit 1
  fi
done

{
  runpod_build_info "$root"
  if [ "$thin_lto" -eq 1 ]; then echo "lto thin"; else echo "lto fat"; fi
  for i in "${!names[@]}"; do
    echo "job ${names[$i]} ${programs[$i]}"
  done
  echo "zisk $zisk_version ($(cargo-zisk-dev --version) on the dev host)"
  (cd "$out" && files=(bin/aztec-zisk lib/cuda_peer_shim.so elf/*.elf inputs/*.input.bin) \
    && { [ ! -d asm-cache ] || files+=(asm-cache/*); } && sha256sum "${files[@]}") | sed 's/^/sha256 /'
  printf '%s\n' "${steps[@]}" "${outputs[@]}"
} >"$out/BUILD_INFO"

runpod_pack "$out" zisk_runpod.sh
if [ "$keep_dir" -eq 0 ] && [ -f "$out/.runpod-prepare" ]; then
  rm -rf -- "${out:?}"
fi
