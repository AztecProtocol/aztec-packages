#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove the epoch program with ZisK
# through zisk_runpod.sh, into a directory and a tarball of it.
#
#   zisk_runpod_prepare.sh [-o <dir>]
#
# It builds the host tool and the epoch program's two ELFs with zisk.sh: without DMA (--no-dma) and
# with it (the default build), both with fat LTO. zisk.sh rebuilds a guest only when one of its
# sources is newer than its ELF (about 4 minutes each), and cargo rebuilds the tool only when it
# changed. It then writes <dir>, target/zisk-runpod by default:
#
#   zisk_runpod.sh, runpod_lib.sh, runpod_stages.sh  the scripts the machine runs
#   bin/avm-sim-zisk               the host tool
#   elf/epoch-no-dma.elf           the epoch program without DMA
#   elf/epoch.elf                  the epoch program with DMA
#   inputs/epoch-32, epoch-72      the epochs of corpus/, which gen_epoch_fixture.sh writes
#   BUILD_INFO                     the commit, whether the tree was dirty, each binary's sha256,
#                                  ZisK's version, and the steps of each epoch with each ELF here
#
# It checks the directory by executing both epochs with both ELFs from it, with this host's ZisK
# tools, which also gives BUILD_INFO's steps, and packs it into <dir>.tar.gz, the file to copy.
# ZisK's GPU release and proving key are not in it: zisk_runpod.sh setup downloads them on the
# machine.
set -euo pipefail
# Output paths are relative to the caller's directory, so the script does not cd.
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
source "$root/scripts/runpod_lib.sh"
zisk_version=1.4.0-alpha
epochs=(epoch-32 epoch-72)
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

"$root/scripts/zisk.sh" build --program epoch --no-dma
"$root/scripts/zisk.sh" build --program epoch

runpod_new_output "$out"
mkdir -p "$out/bin" "$out/elf" "$out/inputs"
cp "$root/scripts/zisk_runpod.sh" "$root/scripts/runpod_lib.sh" "$root/scripts/runpod_stages.sh" "$out/"
cp "$root/target/release/avm-sim-zisk" "$out/bin/"
cp "$root/zisk/program/target/epoch-no-dma.elf" "$out/elf/epoch-no-dma.elf"
cp "$root/zisk/program/target/epoch-default.elf" "$out/elf/epoch.elf"
for epoch in "${epochs[@]}"; do
  cp -rL "$root/corpus/$epoch" "$out/inputs/"
done

steps=()
for epoch in "${epochs[@]}"; do
  for variant in no-dma dma; do
    elf=$out/elf/epoch-no-dma.elf
    [ "$variant" = no-dma ] || elf=$out/elf/epoch.elf
    echo "executing $epoch with the guest $([ "$variant" = dma ] && echo with || echo without) DMA"
    output=$("$out/bin/avm-sim-zisk" execute --elf "$elf" --epoch "$out/inputs/$epoch" \
      --work-dir "$root/target/zisk-work/runpod-$epoch-$variant")
    grep -E '^(steps|public output):' <<<"$output" | sed 's/^/  /' || true
    if ! grep -q '^public output: equal' <<<"$output"; then
      echo "$epoch: the public output differs from the native run's" >&2
      exit 1
    fi
    steps+=("steps $epoch $variant $(sed -n 's/^steps: \([0-9]*\).*/\1/p' <<<"$output")")
  done
done

{
  runpod_build_info "$root"
  echo "zisk $zisk_version ($(cargo-zisk-dev --version) on the dev host)"
  (cd "$out" && sha256sum bin/avm-sim-zisk elf/epoch-no-dma.elf elf/epoch.elf) | sed 's/^/sha256 /'
  printf '%s\n' "${steps[@]}"
} >"$out/BUILD_INFO"

runpod_pack "$out" zisk_runpod.sh
