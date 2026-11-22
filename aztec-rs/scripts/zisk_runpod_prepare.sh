#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove an epoch program with ZisK
# through zisk_runpod.sh, into a directory and a tarball of it.
#
#   zisk_runpod_prepare.sh [-o <dir>] [--program honk-epoch|chonk-epoch] [--epoch <name>]...
#                          [--no-asm-check] [--keep-dir]
#
# A bundle is for one program, --program: honk-epoch (the default), which verifies each
# transaction's tx base proof, or chonk-epoch, which verifies each transaction's Chonk proof itself
# (SHA-256 transcripts) and computes the tx hashes as the node does (SHA-256).
#
# It builds the host tool and the ELF of the program with zisk.sh, the default build (with DMA) and
# fat LTO. zisk.sh rebuilds the guest only when one of its sources is newer than its ELF (about
# 4 minutes), and cargo rebuilds the tool only when it changed. It then writes <dir>,
# target/zisk-runpod by default:
#
#   zisk_runpod.sh, ziskup.sh, runpod_lib.sh, runpod_stages.sh, runpod_watchlog.sh
#                                  the scripts the machine runs
#   cuda_peer_check.py             checks the machine's direct GPU-to-GPU copies (a diagnostic)
#   bin/aztec-zisk               the host tool
#   lib/cuda_peer_shim.so          hides direct GPU-to-GPU access from the prover, which
#                                  zisk_runpod.sh prove preloads with several GPUs in one process
#                                  (built here from scripts/cuda_peer_shim.c with gcc)
#   elf/<program>.elf              the program's ELF
#   inputs/<epoch>.input.bin       each epoch's ZisK input file (6 MB for honk-epoch's epoch-72)
#   asm-cache/*.bin                the four binaries of ZisK's assembly emulator for the ELF (360 MB,
#                                  125 MB in the tarball), which zisk_runpod.sh prove --asm puts in
#                                  ~/.zisk/cache so the prover doesn't build them (ROM_SETUP)
#   BUILD_INFO                     the commit, whether the tree was dirty, the program, each file's
#                                  sha256, ZisK's version, and each epoch's steps and public
#                                  output's sha256
#
# The epochs are those of --epoch, each a fixture directory corpus/<name> as gen_epoch_fixture.sh
# writes it: epoch-72 by default for honk-epoch. chonk-epoch has no default and needs --epoch: its
# fixture is one of gen_epoch_fixture.sh -c, whose transactions hold a chonk_proof (made with
# BB_CHONK_TRANSCRIPT=sha256).
# It executes the epochs from corpus/ at the same time, each once, with the host tool on the ELF it
# ships and ziskemu's metrics (steps only), which compares its public output with a native run's and
# writes the input file and the output, and checks that the input file it ships is that one, byte
# for byte. So the machine proves the input file as it is, without loading or checking the epoch,
# and packs it into <dir>.tar.gz, the file to copy. It then removes <dir>, which holds the same
# files unpacked (380 MB), unless --keep-dir is given; the tarball is what gets reused.
# Before it touches <dir>, it runs ZisK's program-setup on the ELF: the assembly generation and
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
# Output paths are relative to the caller's directory, so the script does not cd.
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
source "$root/scripts/runpod_lib.sh"
zisk_version=1.4.0-alpha
program=honk-epoch
epochs=()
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
while [ $# -gt 0 ]; do
  case "$1" in
    --no-asm-check) asm_check=0 ;;
    --keep-dir) keep_dir=1 ;;
    --program)
      program=${2:-}
      case "$program" in
        honk-epoch | chonk-epoch) ;;
        *)
          echo "--program takes honk-epoch or chonk-epoch" >&2
          exit 1
          ;;
      esac
      shift
      ;;
    --epoch)
      epochs+=("${2:?--epoch needs a name}")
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

if [ ${#epochs[@]} -eq 0 ]; then
  if [ "$program" = chonk-epoch ]; then
    echo "chonk-epoch needs --epoch <name>: a fixture of gen_epoch_fixture.sh -c in corpus/" >&2
    exit 1
  fi
  epochs=(epoch-72)
fi
runpod_check_epochs "$root" "${epochs[@]}"
runpod_check_output "$out"
if [ "$asm_check" -eq 1 ] \
  && ! echo 'int main(void) { return 0; }' | gcc -x c - -lgmp -lgmpxx -o /dev/null 2>/dev/null; then
  echo "cannot link -lgmp -lgmpxx, which ZisK's assembly emulator needs: install libgmp-dev (or pass --no-asm-check)" >&2
  exit 1
fi

"$root/scripts/zisk.sh" build --program "$program"

built_elf=$root/zisk/program/target/$program-default.elf

if [ "$asm_check" -eq 1 ]; then
  init_words=$(init_data_words "$built_elf")
  echo "the ELF's initialised data: $init_words words, of the $max_init_data_words the assembly emulator accepts"
  if [ "$init_words" -gt "$max_init_data_words" ]; then
    echo "the ELF's initialised data is over $max_init_data_words words: proofs with --asm would fail in ROM_SETUP" >&2
    exit 1
  fi
  echo "setting up the assembly emulator for the ELF (zisk_runpod.sh prove --asm)"
  mkdir -p "$root/target/zisk-work" "$HOME/.zisk/cache"
  asm_log=$root/target/zisk-work/asm-setup.log
  asm_stage=$root/target/zisk-work/asm-cache
  rm -rf -- "${asm_stage:?}"
  mkdir -p "$asm_stage"
  cache_before=$(mktemp)
  ls "$HOME/.zisk/cache" | sort >"$cache_before"
  asm_status=0
  cargo-zisk-dev program-setup -e "$built_elf" >"$asm_log" 2>&1 || asm_status=$?
  ls "$HOME/.zisk/cache" | sort | comm -13 "$cache_before" - | while read -r file; do
    if [ "$asm_status" -eq 0 ] && [[ $file =~ ^[0-9a-f]{64}-[a-z]+\.bin$ ]]; then
      mv "$HOME/.zisk/cache/$file" "$asm_stage/"
    else
      rm -f -- "${HOME:?}/.zisk/cache/$file"
    fi
  done
  rm -f "$cache_before"
  if [ "$asm_status" -ne 0 ]; then
    sed 's/\x1b\[[0-9;]*m//g' "$asm_log" | grep -a -E -A3 'panicked|rror' | tail -n 12 | sed 's/^/  /' >&2
    echo "the assembly emulator's setup failed for the ELF (full log: $asm_log); proofs with --asm would fail" >&2
    exit 1
  fi
  if [ -z "$(ls -A "$asm_stage")" ]; then
    echo "program-setup wrote no emulator binaries (<hash>-<target>.bin) in ~/.zisk/cache; see $asm_log" >&2
    exit 1
  fi
  echo "the emulator's binaries: $(ls "$asm_stage" | wc -l) files, $(du -sh "$asm_stage" | cut -f1)"
fi

runpod_new_output "$out"
mkdir -p "$out/bin" "$out/lib" "$out/elf" "$out/inputs"
cp "$root/scripts/zisk_runpod.sh" "$root/scripts/ziskup.sh" "$root/scripts/runpod_lib.sh" \
  "$root/scripts/runpod_stages.sh" "$root/scripts/runpod_watchlog.sh" \
  "$root/scripts/cuda_peer_check.py" "$out/"
cp "$root/target/release/aztec-zisk" "$out/bin/"
gcc -O2 -Wall -shared -fPIC -o "$out/lib/cuda_peer_shim.so" "$root/scripts/cuda_peer_shim.c" -ldl
cp "$built_elf" "$out/elf/$program.elf"
if [ "$asm_check" -eq 1 ]; then
  mkdir -p "$out/asm-cache"
  mv "$asm_stage"/* "$out/asm-cache/"
fi
steps=()
outputs=()
mkdir -p "$root/target/zisk-work"
echo "executing ${epochs[*]} at the same time"
pids=()
for epoch in "${epochs[@]}"; do
  "$out/bin/aztec-zisk" execute --elf "$out/elf/$program.elf" \
    "--$program" "$root/corpus/$epoch" --work-dir "$root/target/zisk-work/runpod-$epoch" \
    --steps-only >"$root/target/zisk-work/runpod-$epoch.log" 2>&1 &
  pids+=($!)
done
statuses=()
for pid in "${pids[@]}"; do
  status=0
  wait "$pid" || status=$?
  statuses+=("$status")
done
for i in "${!epochs[@]}"; do
  epoch=${epochs[$i]}
  work=$root/target/zisk-work/runpod-$epoch
  log=$work.log
  if [ "${statuses[$i]}" -ne 0 ]; then
    cat "$log" >&2
    echo "$epoch: aztec-zisk execute exited with status ${statuses[$i]}" >&2
    exit 1
  fi
  echo "$epoch:"
  grep -E '^(steps|public output):' "$log" | sed 's/^/  /' || true
  if ! grep -q '^public output: equal' "$log"; then
    echo "$epoch: the public output differs from the native run's" >&2
    exit 1
  fi
  steps+=("steps $epoch $(sed -n 's/^steps: \([0-9]*\).*/\1/p' "$log")")
  outputs+=("outputs $epoch $(sha256sum "$work/outputs.bin" | cut -d' ' -f1)")
  cp "$work/input.bin" "$out/inputs/$epoch.input.bin"
  if ! cmp -s "$work/input.bin" "$out/inputs/$epoch.input.bin"; then
    echo "$epoch: the shipped input file differs from the one executed" >&2
    exit 1
  fi
done

{
  runpod_build_info "$root"
  echo "program $program"
  echo "zisk $zisk_version ($(cargo-zisk-dev --version) on the dev host)"
  (cd "$out" && files=(bin/aztec-zisk lib/cuda_peer_shim.so "elf/$program.elf" inputs/*.input.bin) \
    && { [ ! -d asm-cache ] || files+=(asm-cache/*); } && sha256sum "${files[@]}") | sed 's/^/sha256 /'
  printf '%s\n' "${steps[@]}" "${outputs[@]}"
} >"$out/BUILD_INFO"

runpod_pack "$out" zisk_runpod.sh
if [ "$keep_dir" -eq 0 ] && [ -f "$out/.runpod-prepare" ]; then
  rm -rf -- "${out:?}"
fi
