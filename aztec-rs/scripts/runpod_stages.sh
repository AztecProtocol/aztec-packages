#!/usr/bin/env bash
# Prints the table of stages of a run that zisk_runpod.sh or sp1_runpod.sh prove wrote in
# ~/work/runs/<label>-<time>, on the pod or on a copy of the directory (log.timed and the sample
# files are all it reads):
#
#   runpod_stages.sh <run dir> [<regex>]
#   runpod_stages.sh <run dir> --every <seconds>
#
# The table has a row for the whole run, then a row for each line of the log whose text matches the
# regex (from that line to the next matching one), or, with --every (60 seconds by default), a row
# per interval. A row gives the seconds; the peaks of anonymous and shared memory, of shared memory
# alone (/dev/shm and other tmpfs files), and of memory with the page cache; the peak GPU memory,
# the mean GPU utilization and power; the mean number of CPUs busy; the GB read and written by the
# container's block I/O; and the GB used on the disk at its end.
set -euo pipefail
here=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
source "$here/runpod_lib.sh"

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

[ $# -ge 1 ] || usage
dir=$1
shift
pattern=
every=60
while [ $# -gt 0 ]; do
  case "$1" in
    --every)
      every=${2:?--every needs a number of seconds}
      shift
      ;;
    -*) usage ;;
    *) pattern=$1 ;;
  esac
  shift
done
runpod_stages "$dir" "$pattern" "$every"
