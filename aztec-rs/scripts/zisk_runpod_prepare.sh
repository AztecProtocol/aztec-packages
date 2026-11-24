#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove jobs with ZisK through
# zisk_runpod.sh, into a directory and a tarball of it.
#
#   zisk_runpod_prepare.sh [-o <dir>] [--thin-lto] [--no-asm-check] [--no-cache] [--keep-dir]
#                          [--job <name> --program <program> <input options>]...
#
# A job is a guest program and the raw input its input builder makes the ZisK input file from
# (input_builder.sh: the program's own options, such as `--run <run.bin> --seed <seed.bin>`). Everything
# after `--job <name>` up to the next --job is that job's: --program, which selects the guest as in
# zisk.sh and the input builder (<program>-input-builder) and is required, and the other options,
# which go to the input builder, whose relative paths are the caller's. At least one job is needed.
# The options of the bundle as a whole (-o, --thin-lto, --no-asm-check, --no-cache, --keep-dir) go before the
# first --job. For example, one bundle with two epochs of one program and the inner proofs of the
# recursion guests:
#
#   zisk_runpod_prepare.sh \
#     --job epoch-72 --program chonk-epoch --run corpus/live-m2/epoch-72-sha256/run.bin \
#       --seed corpus/live-m2/epoch-72-sha256/seed.bin \
#     --job epoch-32 --program chonk-epoch --run corpus/live-m2/epoch-32-sha256/run.bin \
#       --seed corpus/live-m2/epoch-32-sha256/seed.bin \
#     --job final --program zisk-final --zisk-proof testdata/zisk-recursion/vadcop_final.proof \
#     --job sample --program pilfflonk --pilfflonk-proof ../l1-contracts/test/vendor/zisk/blake3_pilfflonk.json
#
# It builds the host tool, each distinct program's input builder, and each distinct guest with
# zisk.sh, the default build (with DMA) and fat LTO, or thin with --thin-lto. zisk.sh rebuilds a
# guest only when one of its sources is newer than its ELF (about 4 minutes), and cargo rebuilds
# the tool and the builders only when they changed; the guests build while the builders do. It
# then writes <dir>, target/zisk-runpod by default:
#
#   zisk_runpod.sh, ziskup.sh, runpod_lib.sh, runpod_stages.sh, runpod_watchlog.sh
#                                  the scripts the machine runs
#   epoch_prove.sh                 the script the prover agent spawns to prove an epoch's input (it reads
#                                  elf/chonk-epoch-default.elf and its VK file, so a bundle for the network
#                                  needs a chonk-epoch job and fat LTO)
#   cuda_peer_check.py             checks the machine's direct GPU-to-GPU copies (a diagnostic)
#   bin/aztec-zisk                 the host tool
#   lib/cuda_peer_shim.so          hides direct GPU-to-GPU access from the prover, which
#                                  zisk_runpod.sh prove preloads with several GPUs in one process
#                                  (built here from scripts/cuda_peer_shim.c with gcc)
#   elf/<guest>.elf                the ELF of each guest the jobs use, as zisk.sh names it
#   elf/<guest>.vk.json            its program key and the key of the release's final aggregation circuit
#                                  (aztec-zisk vkey -o), which epoch_prove.sh verifies proofs against
#   inputs/<job>.input.bin         each job's ZisK input file (27 MB for chonk-epoch's epoch-72-sha256)
#   asm-cache/*.bin                the four binaries of ZisK's assembly emulator for each ELF
#                                  (360 MB, 125 MB in the tarball, per ELF), which zisk_runpod.sh
#                                  prove --asm puts in ~/.zisk/cache so the prover doesn't build
#                                  them (ROM_SETUP)
#   BUILD_INFO                     the commit, whether the tree was dirty, the build (fat or thin
#                                  LTO), each job and its ELF, each file's sha256, ZisK's
#                                  version, and each job's steps and public output's sha256
#
# Everything slow runs at the same time: each distinct ELF's assembly emulator setup (ZisK's
# program-setup, in a private HOME so that the setups do not share ~/.zisk/cache), each distinct ELF's
# VK file (aztec-zisk vkey, which runs the ROM setup in a directory of its own), and each job's
# input file and execution, and the tarball is compressed with pigz when there is one. A job makes
# its input file with the input builder, which also computes the public output the guest must
# commit by running the program natively, and executes it with the host tool on the ELF it ships
# and ziskemu's metrics (steps only), which compares the guest's public output with that one and
# writes the output, and checks that the input file it ships is the one it executed, byte for
# byte. So the machine proves the input file as it is, without loading or checking the job's
# input, and the files are packed into <dir>.tar.gz, the file to copy. <dir>, which holds the
# same files unpacked (380 MB for one job), is removed unless --keep-dir is given; the tarball is
# what gets reused.
#
# Preparation is incremental. A job's input, expected output, steps and public output are kept in
# target/zisk-work/job-cache/<key>, where the key covers the program, the ELF, the host tool, the
# input builder and the builder's arguments, with the name, size and modification time of every
# file under an argument that is a path; and an ELF's emulator binaries in
# target/zisk-work/asm-cache-by-elf/<key> and its VK file in target/zisk-work/vk-cache-by-elf/<key>.vk.json,
# keyed by the ELF and ZisK's version. A job or an ELF
# seen before costs nothing, so adding a job to a bundle only makes and executes that job (and
# sets up its ELF, if it has a new one); the rest of a run is copying, BUILD_INFO and compression.
# --no-cache makes and executes everything again.
# The setup step runs ZisK's program-setup on each ELF: the assembly generation and build that
# `zisk_runpod.sh prove --asm` starts with, which fails for an ELF whose initialised data is over
# 2^22 words. It first counts those words itself, from the program headers, and stops at once if
# there are too many. It needs libgmp-dev (the emulator links -lgmp -lgmpxx). Of the files
# program-setup writes (2 GB for each ELF) the emulator's binaries go into the cache and the tarball's
# asm-cache and the rest is removed: the prover only looks for the binaries, and makes the ROM trace
# file again in a second. --no-asm-check skips the count, program-setup and asm-cache, for a
# tarball whose proofs will run without --asm.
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
use_cache=1
thin_lto=0
while [ $# -gt 0 ] && [ "$1" != --job ]; do
  case "$1" in
    --no-asm-check) asm_check=0 ;;
    --keep-dir) keep_dir=1 ;;
    --no-cache) use_cache=0 ;;
    --thin-lto) thin_lto=1 ;;
    -o)
      out=$(realpath -m "${2:?-o needs a directory}")
      shift
      ;;
    *) usage ;;
  esac
  shift
done
runpod_parse_jobs "$@" || usage
runpod_use_cache=$use_cache

runpod_check_output "$out"
if [ "$asm_check" -eq 1 ] \
  && ! echo 'int main(void) { return 0; }' | gcc -x c - -lgmp -lgmpxx -o /dev/null 2>/dev/null; then
  echo "cannot link -lgmp -lgmpxx, which ZisK's assembly emulator needs: install libgmp-dev (or pass --no-asm-check)" >&2
  exit 1
fi

build_options=()
if [ "$thin_lto" -eq 1 ]; then build_options=(--thin-lto); fi
runpod_job_elfs "$root/scripts/zisk.sh" "${build_options[@]}"
runpod_build_jobs "$root/scripts/zisk.sh" "$root" "${build_options[@]}"

work_root=$root/target/zisk-work
asm_cache=$work_root/asm-cache-by-elf
vk_cache=$work_root/vk-cache-by-elf
mkdir -p "$work_root" "$asm_cache" "$vk_cache"

# The key of an ELF's emulator binaries: the ELF and ZisK's version.
function asm_key {
  { sha256sum <"$1"; cargo-zisk-dev --version; } | sha256sum | cut -c1-24
}

# Sets up the assembly emulator for the ELF $1, in a private HOME whose .zisk links to the real
# one except its cache and a copy of zisk/ (4 MB), where the emulator's makefile builds in a
# directory of its own, so that the setups of several ELFs can run at the same time, and keeps the
# emulator's binaries in $asm_cache/<key>. Does nothing when they are there.
function asm_setup {
  local elf=$1 program key dir priv tmp file asm_log status=0
  program=$(basename "$elf" .elf)
  key=$(asm_key "$elf")
  dir=$asm_cache/$key
  if [ "$use_cache" -eq 1 ] && [ -f "$dir/ok" ]; then
    echo "$program: the emulator's binaries are cached ($(find "$dir" -name '*.bin' | wc -l) files, $key)"
    return 0
  fi
  echo "$program: setting up the assembly emulator for the ELF (zisk_runpod.sh prove --asm)"
  asm_log=$work_root/asm-setup-$program.log
  priv=$(mktemp -d "$work_root/asm-home.XXXXXX")
  mkdir -p "$priv/.zisk/cache"
  for file in "$HOME"/.zisk/*; do
    case "${file##*/}" in
      cache) ;;
      zisk) cp -r "$file" "$priv/.zisk/" ;;
      *) ln -s "$file" "$priv/.zisk/" ;;
    esac
  done
  HOME=$priv cargo-zisk-dev program-setup -e "$elf" >"$asm_log" 2>&1 || status=$?
  if [ "$status" -ne 0 ]; then
    sed 's/\x1b\[[0-9;]*m//g' "$asm_log" | grep -a -E -A3 'panicked|rror' | tail -n 12 | sed 's/^/  /' >&2
    echo "$program: the assembly emulator's setup failed for the ELF (full log: $asm_log); proofs with --asm would fail" >&2
    rm -rf "$priv"
    return 1
  fi
  tmp=$dir.tmp.$$
  rm -rf "$tmp" "$dir"
  mkdir -p "$tmp"
  for file in "$priv"/.zisk/cache/*; do
    if [[ ${file##*/} =~ ^[0-9a-f]{64}-[a-z]+\.bin$ ]]; then
      mv "$file" "$tmp/"
    fi
  done
  rm -rf "$priv"
  if [ -z "$(ls -A "$tmp")" ]; then
    echo "$program: program-setup wrote no emulator binaries (<hash>-<target>.bin); see $asm_log" >&2
    rm -rf "$tmp"
    return 1
  fi
  touch "$tmp/ok"
  mv "$tmp" "$dir"
  echo "$program: the emulator's binaries: $(find "$dir" -name '*.bin' | wc -l) files"
}

# Writes the VK file of the ELF $1 to $2: its program key and the aggregation key, from ZisK's ROM setup of
# the ELF, which runs in a directory of its own so that the setups of several ELFs can run at the same
# time. Reuses the copy in $vk_cache/<key>.vk.json when there is one.
function vk_setup {
  local elf=$1 dest=$2 program key cached vk_log
  program=$(basename "$elf" .elf)
  key=$(asm_key "$elf")
  cached=$vk_cache/$key.vk.json
  if [ "$use_cache" -eq 1 ] && [ -f "$cached" ]; then
    echo "$program: the VK file is cached ($key)"
  else
    echo "$program: deriving the VK file (aztec-zisk vkey)"
    vk_log=$work_root/vk-$program.log
    "$root/target/release/aztec-zisk" vkey --elf "$elf" --work-dir "$work_root/vk-work-$program" \
      -o "$cached.tmp.$$" >"$vk_log" 2>&1 \
      || { tail -n 12 "$vk_log" >&2; echo "$program: aztec-zisk vkey failed (full log: $vk_log)" >&2; return 1; }
    mv "$cached.tmp.$$" "$cached"
  fi
  cp "$cached" "$dest"
}

asm_pids=()
vk_pids=()
function stop_children {
  local pid
  for pid in ${asm_pids[@]+"${asm_pids[@]}"} ${vk_pids[@]+"${vk_pids[@]}"}; do
    runpod_kill_tree "$pid"
  done
}
trap stop_children EXIT

runpod_new_output "$out"
mkdir -p "$out/bin" "$out/lib" "$out/elf" "$out/inputs"
cp "$root/scripts/zisk_runpod.sh" "$root/scripts/ziskup.sh" "$root/scripts/runpod_lib.sh" \
  "$root/scripts/runpod_stages.sh" "$root/scripts/runpod_watchlog.sh" \
  "$root/scripts/cuda_peer_check.py" "$root/scripts/epoch_prove.sh" "$out/"
cp "$root/target/release/aztec-zisk" "$out/bin/"
gcc -O2 -Wall -shared -fPIC -o "$out/lib/cuda_peer_shim.so" "$root/scripts/cuda_peer_shim.c" -ldl
for i in "${distinct[@]}"; do
  cp "${elfs[$i]}" "$out/elf/"
  vk_setup "${elfs[$i]}" "$out/elf/$(basename "${elfs[$i]}" .elf).vk.json" &
  vk_pids+=($!)
done

if [ "$asm_check" -eq 1 ]; then
  for i in "${distinct[@]}"; do
    elf=${elfs[$i]}
    program=$(basename "$elf" .elf)
    init_words=$(init_data_words "$elf")
    echo "$program: the ELF's initialised data: $init_words words, of the $max_init_data_words the assembly emulator accepts"
    if [ "$init_words" -gt "$max_init_data_words" ]; then
      echo "$program: the ELF's initialised data is over $max_init_data_words words: proofs with --asm would fail in ROM_SETUP" >&2
      exit 1
    fi
    asm_setup "$elf" &
    asm_pids+=($!)
  done
fi

# Executes a job on its ELF in the bundle with the bundle's host tool, as the machine will.
function execute_job {
  "$out/bin/aztec-zisk" execute --elf "$2" --input "$3" --expected-output "$4" --work-dir "$5" \
    --steps-only
}
runpod_execute_jobs "$root" "$out" "$work_root" steps

asm_status=0
for pid in ${asm_pids[@]+"${asm_pids[@]}"}; do
  wait "$pid" || asm_status=1
done
if [ "$asm_status" -ne 0 ]; then
  echo "the assembly emulator's setup failed for an ELF (logs: $work_root/asm-setup-*.log)" >&2
  exit 1
fi
vk_status=0
for pid in ${vk_pids[@]+"${vk_pids[@]}"}; do
  wait "$pid" || vk_status=1
done
if [ "$vk_status" -ne 0 ]; then
  echo "the VK file could not be derived for an ELF (logs: $work_root/vk-*.log)" >&2
  exit 1
fi
if [ "$asm_check" -eq 1 ]; then
  mkdir -p "$out/asm-cache"
  for i in "${distinct[@]}"; do
    dir=$asm_cache/$(asm_key "${elfs[$i]}")
    cp -l "$dir"/*.bin "$out/asm-cache/" 2>/dev/null || cp "$dir"/*.bin "$out/asm-cache/"
  done
  echo "the emulator's binaries: $(ls "$out/asm-cache" | wc -l) files, $(du -shL "$out/asm-cache" | cut -f1)"
fi

{
  runpod_build_info "$root"
  if [ "$thin_lto" -eq 1 ]; then echo "lto thin"; else echo "lto fat"; fi
  runpod_job_lines
  echo "zisk $zisk_version ($(cargo-zisk-dev --version) on the dev host)"
  (cd "$out" && files=(bin/aztec-zisk lib/cuda_peer_shim.so elf/*.elf elf/*.vk.json inputs/*.input.bin) \
    && { [ ! -d asm-cache ] || files+=(asm-cache/*); } && sha256sum "${files[@]}") | sed 's/^/sha256 /'
  printf '%s\n' "${measures[@]}"
} >"$out/BUILD_INFO"

runpod_pack "$out" zisk_runpod.sh
if [ "$keep_dir" -eq 0 ] && [ -f "$out/.runpod-prepare" ]; then
  rm -rf -- "${out:?}"
fi
