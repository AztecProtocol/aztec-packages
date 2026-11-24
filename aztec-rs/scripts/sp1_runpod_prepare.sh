#!/usr/bin/env bash
# Gathers on the dev host everything a GPU machine needs to prove jobs with SP1 through
# sp1_runpod.sh, into a directory and a tarball of it.
#
#   sp1_runpod_prepare.sh [-o <dir>] --job <name> --program <program> <input builder options>
#                         [--job ...]...
#
# A job is a guest program and the raw input its input builder makes the input file from, as in
# zisk_runpod_prepare.sh (see its header): everything after `--job <name>` up to the next --job is
# that job's, --program selecting the guest (sp1.sh) and its input builder, and the other options
# going to the input builder (input_builder.sh), whose relative paths are the caller's. At least
# one job is needed; -o goes before the first --job. For example:
#
#   sp1_runpod_prepare.sh --job chonk --program chonk --chonk testdata/chonk-sha256/ecdsar1+transfer_0_recursions+private_fpc
#
# It builds the host tool with `sp1.sh build --cuda`, which has the `cuda` feature and the native
# executor, and the guests; cargo rebuilds them only when they changed. It then writes <dir>,
# target/sp1-runpod by default:
#
#   sp1_runpod.sh, runpod_lib.sh, runpod_stages.sh, runpod_watchlog.sh  the scripts the machine runs
#   bin/aztec-sp1                  the host tool
#   elf/<guest>.elf                the ELF of each guest the jobs use, as sp1.sh names it
#   inputs/<job>.input.bin         each job's input file
#   BUILD_INFO                     the commit, whether the tree was dirty, each job and its ELF,
#                                  each file's sha256, SP1's version, and each job's cycles and
#                                  public output's sha256
#
# It makes each job's input file with the input builder, which also computes the public values the
# guest must commit by running the program natively, and executes the jobs at the same time, each
# once, with the tool from the directory on the ELF it ships, which compares them and writes the
# public values; and it checks that the input file it ships is the one it executed, byte for byte.
# So the machine proves the input file as it is, without loading or checking the job's input. A job
# whose execution does not fit this host's /dev/shm, which the native executor maps the guest's
# memory in, is executed with sp1.sh's default build instead, which uses SP1's portable executor.
# sp1-gpu-server is not in the directory: sp1_runpod.sh setup downloads it on the machine.
set -euo pipefail
# Paths are relative to the caller's directory, so the script does not cd.
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
source "$root/scripts/runpod_lib.sh"
sp1_version=6.10.0

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

out=$root/target/sp1-runpod
while [ $# -gt 0 ] && [ "$1" != --job ]; do
  case "$1" in
    -o)
      out=$(realpath -m "${2:?-o needs a directory}")
      shift
      ;;
    *) usage ;;
  esac
  shift
done
runpod_parse_jobs "$@" || usage
runpod_check_output "$out"

runpod_job_elfs "$root/scripts/sp1.sh"
runpod_build_jobs "$root/scripts/sp1.sh" "$root" --cuda

runpod_new_output "$out"
mkdir -p "$out/bin" "$out/elf" "$out/inputs"
cp "$root/scripts/sp1_runpod.sh" "$root/scripts/runpod_lib.sh" "$root/scripts/runpod_stages.sh" \
  "$root/scripts/runpod_watchlog.sh" "$out/"
cp "$root/sp1/script/target/cuda/release/aztec-sp1" "$out/bin/"
for i in "${distinct[@]}"; do
  cp "${elfs[$i]}" "$out/elf/"
done

# Executes a job on its ELF in the bundle with the bundle's host tool, as the machine will. The
# native executor maps the guest's memory in /dev/shm, which can be too small here; sp1.sh's
# default build executes the same program with SP1's portable executor instead, to the same cycle
# count.
function execute_job {
  local elf=$2 input=$3 expected=$4 work=$5 program=$6 output
  if ! output=$("$out/bin/aztec-sp1" execute --elf "$elf" --input "$input" \
    --expected-output "$expected" --public-values "$work/outputs.bin" 2>&1); then
    if ! grep -q 'native executor crashed' <<<"$output"; then
      echo "$output"
      return 1
    fi
    echo "the tool's native executor crashed, /dev/shm ($(runpod_df /dev/shm)) being too small;" \
      "executing with SP1's portable executor (sp1.sh execute) instead"
    output=$("$root/scripts/sp1.sh" execute --program "$program" --input "$input" \
      --expected-output "$expected" --public-values "$work/outputs.bin" 2>&1) || {
      echo "$output"
      return 1
    }
  fi
  echo "$output"
}
runpod_execute_jobs "$root" "$out" "$root/target/sp1-work" cycles

{
  runpod_build_info "$root"
  echo "sp1 $sp1_version"
  runpod_job_lines
  (cd "$out" && sha256sum bin/aztec-sp1 elf/*.elf inputs/*.input.bin) | sed 's/^/sha256 /'
  printf '%s\n' "${measures[@]}"
} >"$out/BUILD_INFO"

runpod_pack "$out" sp1_runpod.sh
