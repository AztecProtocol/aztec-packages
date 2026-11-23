#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove the honk-epoch program with SP1
# through sp1_runpod.sh, into a directory and a tarball of it. (SP1 has no chonk-epoch program.)
#
#   sp1_runpod_prepare.sh [-o <dir>]
#
# It builds the host tool with `sp1.sh build --cuda`, which has the `cuda` feature and builds every
# guest; cargo rebuilds the tool and the guests only when they changed. It makes each epoch's input
# file with the honk-epoch input builder (input_builder.sh), which also computes the public values
# the guest must commit. It then writes <dir>, target/sp1-runpod by default:
#
#   sp1_runpod.sh, runpod_lib.sh, runpod_stages.sh, runpod_watchlog.sh  the scripts the machine runs
#   bin/aztec-sp1                 the host tool
#   elf/honk-epoch.elf            the honk-epoch program
#   inputs/epoch-72.input.bin     the input file of the epoch of corpus/, which gen_epoch_fixture.sh
#                                 writes, and inputs/epoch-72.expected-output.bin, the public
#                                 values the program must commit
#   BUILD_INFO                    the commit, whether the tree was dirty, the tool's sha256, SP1's
#                                 version, and the cycles of each epoch here
#
# It checks the directory by executing the epoch with the tool from it, which also gives
# BUILD_INFO's cycles, and packs it into <dir>.tar.gz, the file to copy. An epoch whose
# execution does not fit this host's /dev/shm is executed with sp1.sh's default build instead.
# sp1-gpu-server is not in the directory: sp1_runpod.sh setup downloads it on the machine.
set -euo pipefail
# Output paths are relative to the caller's directory, so the script does not cd.
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
source "$root/scripts/runpod_lib.sh"
epochs=(epoch-72)

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

out=$root/target/sp1-runpod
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

"$root/scripts/sp1.sh" build --cuda

runpod_new_output "$out"
mkdir -p "$out/bin" "$out/elf" "$out/inputs"
cp "$root/scripts/sp1_runpod.sh" "$root/scripts/runpod_lib.sh" "$root/scripts/runpod_stages.sh" \
  "$root/scripts/runpod_watchlog.sh" "$out/"
cp "$root/sp1/script/target/cuda/release/aztec-sp1" "$out/bin/"
cp "$("$root/scripts/sp1.sh" elf --program honk-epoch)" "$out/elf/honk-epoch.elf"
for epoch in "${epochs[@]}"; do
  "$root/scripts/input_builder.sh" honk-epoch --honk-epoch "$root/corpus/$epoch" \
    -o "$out/inputs/$epoch.input.bin" --expected-output "$out/inputs/$epoch.expected-output.bin"
done

cycles=()
for epoch in "${epochs[@]}"; do
  echo "executing $epoch"
  # The tool's native executor maps the guest's memory in /dev/shm, which can be too small here
  # (2 GB does not fit epoch-72); sp1.sh's default build executes the same program with SP1's
  # portable executor instead, to the same cycle count.
  execute=(--input "$out/inputs/$epoch.input.bin" --expected-output "$out/inputs/$epoch.expected-output.bin")
  if ! output=$("$out/bin/aztec-sp1" execute --elf "$out/elf/honk-epoch.elf" "${execute[@]}" 2>&1); then
    if ! grep -q 'native executor crashed' <<<"$output"; then
      echo "$output" >&2
      exit 1
    fi
    echo "  the tool's native executor crashed, /dev/shm ($(runpod_df /dev/shm)) being too small;" \
      "executing with SP1's portable executor (sp1.sh execute) instead"
    output=$("$root/scripts/sp1.sh" execute --program honk-epoch "${execute[@]}" 2>&1)
  fi
  grep -E '^(cycles|public values):' <<<"$output" | sed 's/^/  /' || true
  if ! grep -q '^public values: equal' <<<"$output"; then
    echo "$epoch: the public values differ from the native run's" >&2
    exit 1
  fi
  cycles+=("cycles $epoch $(sed -n 's/^cycles: \([0-9]*\).*/\1/p' <<<"$output")")
done

{
  runpod_build_info "$root"
  echo "sp1 6.10.0"
  (cd "$out" && sha256sum bin/aztec-sp1 elf/honk-epoch.elf) | sed 's/^/sha256 /'
  printf '%s\n' "${cycles[@]}"
} >"$out/BUILD_INFO"

runpod_pack "$out" sp1_runpod.sh
