#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove the epoch program with ZisK
# through zisk_runpod.sh, into a directory and a tarball of it.
#
#   zisk_runpod_prepare.sh [-o <dir>]
#
# It builds the host tool and the epoch program's ELF with zisk.sh, the default build (with DMA)
# and fat LTO. zisk.sh rebuilds the guest only when one of its sources is newer than its ELF (about
# 4 minutes), and cargo rebuilds the tool only when it changed. It then writes <dir>,
# target/zisk-runpod by default:
#
#   zisk_runpod.sh, runpod_lib.sh, runpod_stages.sh, runpod_watchlog.sh  the scripts the machine runs
#   bin/avm-sim-zisk               the host tool
#   elf/epoch.elf                  the epoch program
#   inputs/epoch-72.input.bin      the epoch's ZisK input file (6 MB), made from corpus/epoch-72,
#                                  which gen_epoch_fixture.sh writes
#   BUILD_INFO                     the commit, whether the tree was dirty, each file's sha256,
#                                  ZisK's version, and the epoch's steps and public output's sha256
#
# It executes the epoch from corpus/ with the host tool, which compares its public output with a
# native run's and writes the input file and the output, then executes the files it ships with
# this host's ZisK tools and compares the output with that one. So the machine proves the input
# file as it is, without loading or checking the epoch, and packs it into <dir>.tar.gz, the file
# to copy.
# ZisK's GPU release and proving key are not in it: zisk_runpod.sh setup downloads them on the
# machine.
set -euo pipefail
# Output paths are relative to the caller's directory, so the script does not cd.
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
source "$root/scripts/runpod_lib.sh"
zisk_version=1.4.0-alpha
epochs=(epoch-72)
export PATH=$HOME/.zisk/bin:$PATH

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

out=$root/target/zisk-runpod
while [ $# -gt 0 ]; do
  case "$1" in
    -o)
      out=$(realpath -m "${2:?-o needs a directory}")
      shift
      ;;
    *) usage ;;
  esac
  shift
done

runpod_check_epochs "$root" "${epochs[@]}"
runpod_check_output "$out"

"$root/scripts/zisk.sh" build --program epoch

runpod_new_output "$out"
mkdir -p "$out/bin" "$out/elf" "$out/inputs"
cp "$root/scripts/zisk_runpod.sh" "$root/scripts/runpod_lib.sh" "$root/scripts/runpod_stages.sh" \
  "$root/scripts/runpod_watchlog.sh" "$out/"
cp "$root/target/release/avm-sim-zisk" "$out/bin/"
cp "$root/zisk/program/target/epoch-default.elf" "$out/elf/epoch.elf"
steps=()
outputs=()
for epoch in "${epochs[@]}"; do
  echo "executing $epoch"
  work=$root/target/zisk-work/runpod-$epoch
  output=$("$out/bin/avm-sim-zisk" execute --elf "$out/elf/epoch.elf" --epoch "$root/corpus/$epoch" \
    --work-dir "$work")
  grep -E '^(steps|public output):' <<<"$output" | sed 's/^/  /' || true
  if ! grep -q '^public output: equal' <<<"$output"; then
    echo "$epoch: the public output differs from the native run's" >&2
    exit 1
  fi
  steps+=("steps $epoch $(sed -n 's/^steps: \([0-9]*\).*/\1/p' <<<"$output")")
  outputs+=("outputs $epoch $(sha256sum "$work/outputs.bin" | cut -d' ' -f1)")
  cp "$work/input.bin" "$out/inputs/$epoch.input.bin"

  echo "executing the files shipped for $epoch"
  ziskemu -e "$out/elf/epoch.elf" -i "$out/inputs/$epoch.input.bin" -o "$work/shipped-outputs.bin" \
    -m >/dev/null
  if ! cmp -s "$work/outputs.bin" "$work/shipped-outputs.bin"; then
    echo "$epoch: the shipped input and ELF give a different public output" >&2
    exit 1
  fi
done

{
  runpod_build_info "$root"
  echo "zisk $zisk_version ($(cargo-zisk-dev --version) on the dev host)"
  (cd "$out" && sha256sum bin/avm-sim-zisk elf/epoch.elf inputs/*.input.bin) | sed 's/^/sha256 /'
  printf '%s\n' "${steps[@]}" "${outputs[@]}"
} >"$out/BUILD_INFO"

runpod_pack "$out" zisk_runpod.sh
