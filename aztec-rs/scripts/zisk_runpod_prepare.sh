#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove jobs with ZisK through
# zisk_runpod.sh, into a directory and a tarball of it.
#
#   zisk_runpod_prepare.sh [-o <dir>] [--thin-lto] [--no-asm-check] [--keep-dir]
#                          [--job <name> --program <program> <input options>]...
#
# A job is a guest program and the raw input its input builder makes the ZisK input file from
# (input_builder.sh: the program's own options, such as `--honk-epoch <fixture dir>`). Everything
# after `--job <name>` up to the next --job is that job's: --program, which selects the guest as in
# zisk.sh and the input builder (<program>-input-builder) and is required, and the other options,
# which go to the input builder, whose relative paths are the caller's. At least one job is needed.
# The options of the bundle as a whole (-o, --thin-lto, --no-asm-check, --keep-dir) go before the
# first --job. For example, one bundle with two epochs of one program and the inner proofs of the
# recursion guests:
#
#   zisk_runpod_prepare.sh \
#     --job epoch-72 --program honk-epoch --honk-epoch corpus/epoch-72 \
#     --job chonk-32 --program chonk-epoch --chonk-epoch corpus/chonk-32 \
#     --job final --program zisk-final --zisk-proof testdata/zisk-recursion/vadcop_final.proof \
#     --job sample --program pilfflonk --pilfflonk-proof ../l1-contracts/test/vendor/zisk/blake3_pilfflonk.json
#
# It builds the host tool, each job's input builder, and each distinct guest with zisk.sh, the default build (with DMA) and
# fat LTO, or thin with --thin-lto. zisk.sh rebuilds a guest only when one of its sources
# is newer than its ELF (about 4 minutes), and cargo rebuilds the tool only when it changed. It
# then writes <dir>, target/zisk-runpod by default:
#
#   zisk_runpod.sh, ziskup.sh, runpod_lib.sh, runpod_stages.sh, runpod_watchlog.sh
#                                  the scripts the machine runs
#   cuda_peer_check.py             checks the machine's direct GPU-to-GPU copies (a diagnostic)
#   bin/aztec-zisk                 the host tool
#   lib/cuda_peer_shim.so          hides direct GPU-to-GPU access from the prover, which
#                                  zisk_runpod.sh prove preloads with several GPUs in one process
#                                  (built here from scripts/cuda_peer_shim.c with gcc)
#   elf/<guest>.elf                the ELF of each guest the jobs use, as zisk.sh names it
#   inputs/<job>.input.bin         each job's ZisK input file (6 MB for honk-epoch's epoch-72)
#   asm-cache/*.bin                the four binaries of ZisK's assembly emulator for each ELF
#                                  (360 MB, 125 MB in the tarball, per ELF), which zisk_runpod.sh
#                                  prove --asm puts in ~/.zisk/cache so the prover doesn't build
#                                  them (ROM_SETUP)
#   BUILD_INFO                     the commit, whether the tree was dirty, the build (fat or thin
#                                  LTO), each job and its ELF, each file's sha256, ZisK's
#                                  version, and each job's steps and public output's sha256
#
# It makes each job's input file with the input builder, which also computes the public output the
# guest must commit by running the program natively, and executes the jobs at the same time, each
# once, with the host tool on the ELF it ships and ziskemu's metrics (steps only), which compares
# the guest's public output with that one and writes the output, and checks that the input file it
# ships is the one it executed, byte for byte. So the machine proves the input file as it is,
# without loading or checking the job's input, and packs it into <dir>.tar.gz, the file to copy. It
# then removes <dir>, which holds the same files unpacked (380 MB for one job), unless --keep-dir
# is given; the tarball is what gets reused.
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

out=$root/target/zisk-runpod
asm_check=1
keep_dir=0
thin_lto=0
names=()
# The options of job i for its input builder are in the array job_args_<i>, and the ones that
# select its guest for zisk.sh (--program) in guest_args_<i>.
while [ $# -gt 0 ]; do
  if [ ${#names[@]} -gt 0 ] && [ "$1" != --job ]; then
    last=$((${#names[@]} - 1))
    if [ "$1" = --program ]; then
      [ $# -ge 2 ] || usage
      declare -n guest_args=guest_args_$last
      guest_args=(--program "$2")
      unset -n guest_args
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
      declare -a "job_args_${#names[@]}=()" "guest_args_${#names[@]}=()"
      names+=("$name")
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
  echo "give at least one --job" >&2
  usage
fi

runpod_check_output "$out"
if [ "$asm_check" -eq 1 ] \
  && ! echo 'int main(void) { return 0; }' | gcc -x c - -lgmp -lgmpxx -o /dev/null 2>/dev/null; then
  echo "cannot link -lgmp -lgmpxx, which ZisK's assembly emulator needs: install libgmp-dev (or pass --no-asm-check)" >&2
  exit 1
fi

build_options=()
if [ "$thin_lto" -eq 1 ]; then build_options=(--thin-lto); fi
for i in "${!names[@]}"; do
  declare -n guest_args=guest_args_$i
  if [ ${#guest_args[@]} -eq 0 ]; then
    echo "job ${names[$i]} needs --program" >&2
    exit 1
  fi
  unset -n guest_args
done

# Each job's ELF, as zisk.sh names it, and the first job of each distinct ELF, which builds it.
elfs=()
distinct=()
for i in "${!names[@]}"; do
  declare -n guest_args=guest_args_$i
  elfs+=("$("$root/scripts/zisk.sh" elf "${guest_args[@]}" "${build_options[@]}")")
  unset -n guest_args
  seen=0
  for ((j = 0; j < i; j++)); do
    [ "${elfs[$j]}" != "${elfs[$i]}" ] || seen=1
  done
  [ "$seen" -eq 1 ] || distinct+=("$i")
done
for i in "${distinct[@]}"; do
  declare -n guest_args=guest_args_$i
  "$root/scripts/zisk.sh" build "${guest_args[@]}" "${build_options[@]}"
  unset -n guest_args
done
for i in "${!names[@]}"; do
  declare -n guest_args=guest_args_$i
  "$root/scripts/input_builder.sh" "${guest_args[1]}" --help >/dev/null
  unset -n guest_args
done

asm_stage=$root/target/zisk-work/asm-cache
mkdir -p "$root/target/zisk-work"
if [ "$asm_check" -eq 1 ]; then
  rm -rf -- "${asm_stage:?}"
  mkdir -p "$asm_stage" "$HOME/.zisk/cache"
  for i in "${distinct[@]}"; do
    elf=${elfs[$i]}
    program=$(basename "$elf" .elf)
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
for i in "${distinct[@]}"; do
  cp "${elfs[$i]}" "$out/elf/"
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
  declare -n guest_args=guest_args_$i
  work=$root/target/zisk-work/runpod-$name
  (
    mkdir -p "$work"
    "$root/scripts/input_builder.sh" "${guest_args[1]}" "${job_args[@]}" \
      -o "$work/input.bin" --expected-output "$work/expected-output.bin" &&
      "$out/bin/aztec-zisk" execute --elf "$out/elf/$(basename "${elfs[$i]}")" \
        --input "$work/input.bin" --expected-output "$work/expected-output.bin" \
        --work-dir "$work" --steps-only
  ) >"$work.log" 2>&1 &
  unset -n job_args guest_args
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
    echo "$name: making and executing the input exited with status ${statuses[$i]}" >&2
    exit 1
  fi
  echo "$name ($(basename "${elfs[$i]}" .elf)):"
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
    echo "job ${names[$i]} $(basename "${elfs[$i]}")"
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
