#!/usr/bin/env bash
# Proves an epoch's input with ZisK, for the prover agent, which knows only this interface.
#
#   epoch_prove.sh prove <input file> <out dir>
#   epoch_prove.sh abort
#   epoch_prove.sh check
#
# prove writes, on success (exit 0), <out dir>/proof (the bytes L1's verifier takes, 6,752), <out dir>/digest
# (the 32-byte digest the program committed) and prints `steps=<n>` on stdout. On failure it exits non-zero with
# the reason at the end of its output. Its progress and the duration of each step go to stderr.
#
# EPOCH_REAL_PROOFS=0 executes the input in ziskemu (`-m`) and writes a fake proof of zero bytes, which L1's mock
# verifier accepts; the output must be 256 bytes, zero after the digest. Fake calls may run at the same time.
# EPOCH_REAL_PROOFS=1 (the default) first aborts every earlier call still running, then proves on the ZisK
# prover that `zisk_runpod.sh serve` runs on this host (`cargo-zisk remote prove --pilfflonk`; it never sets the
# ELF up, serve did, and a prove of an ELF the workers do not have fails), exports ZisK's proof as the calldata
# JSON (`cargo-zisk-dev export-solidity-calldata`) and verifies it with `aztec-zisk verify` against the ELF's
# program key (EPOCH_VK), which writes proof and digest. There is no timeout: a proof that takes too long ends
# when its caller aborts it.
#
# abort sends SIGINT to the process group of every call still running, which is how cargo-zisk cancels its job
# at the coordinator (SIGTERM and SIGKILL would leave the job on the GPU), waits for them to exit (SIGKILL after
# 60 s) and exits 0. It never touches /dev/shm: the workers keep their segments for their whole life.
#
# check exits non-zero with the reason unless the script can prove in the current mode: the ELF, and in real
# mode the VK, aztec-zisk, cargo-zisk and cargo-zisk-dev, the coordinator, and every worker ready.
#
# Environment:
#   EPOCH_REAL_PROOFS      1 (default) or 0.
#   EPOCH_ELF, EPOCH_VK    default to elf/chonk-epoch-default.elf and elf/chonk-epoch-default.vk.json next to
#                          this script (the zisk-runpod bundle's).
#   AZTEC_ZISK             default bin/aztec-zisk next to this script, else aztec-zisk on the PATH.
#   ZISKEMU                default ~/.zisk/bin/ziskemu.
#   ZISK_COORDINATOR_URL   cargo-zisk's variable; default http://127.0.0.1:7000.
#   EPOCH_PROVE_STATE_DIR  the registry of running calls; default ${TMPDIR:-/tmp}/epoch-prove-<uid>.
set -euo pipefail
here=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
source "$here/runpod_lib.sh"

# hwloc's OpenGL plugin stalls every prover start on hosts that proxy X's ports (see zisk_runpod.sh).
export HWLOC_COMPONENTS=-gl
export ZISK_COORDINATOR_URL=${ZISK_COORDINATOR_URL:-http://127.0.0.1:7000}
export PATH=$HOME/.zisk/bin:$PATH

real=${EPOCH_REAL_PROOFS:-1}
elf=${EPOCH_ELF:-$here/elf/chonk-epoch-default.elf}
vk=${EPOCH_VK:-$here/elf/chonk-epoch-default.vk.json}
ziskemu=${ZISKEMU:-$HOME/.zisk/bin/ziskemu}
if [ -n "${AZTEC_ZISK:-}" ]; then
  aztec_zisk=$AZTEC_ZISK
elif [ -x "$here/bin/aztec-zisk" ]; then
  aztec_zisk=$here/bin/aztec-zisk
else
  aztec_zisk=aztec-zisk
fi
state=${EPOCH_PROVE_STATE_DIR:-${TMPDIR:-/tmp}/epoch-prove-$(id -u)}

proof_bytes=6752
output_bytes=256
digest_bytes=32

function fail {
  echo "epoch_prove: $*" >&2
  exit 1
}

function log {
  echo "epoch_prove: $*" >&2
}

# Runs the command with its output (stdout and stderr) in the file $2, or on stderr when $2 is empty, and
# logs its duration; the command's own status is the result.
function timed {
  local name=$1 file=$2 start=$SECONDS status=0
  shift 2
  if [ -n "$file" ]; then
    "$@" >"$file" 2>&1 || status=$?
  else
    "$@" >&2 || status=$?
  fi
  log "$name: $((SECONDS - start)) s (exit $status)"
  return "$status"
}

# A call is registered by its pid, which is also its process group's id (prove makes itself the leader).
function is_call {
  [ -r "/proc/$1/cmdline" ] && tr '\0' ' ' <"/proc/$1/cmdline" | grep -q 'epoch_prove'
}

function abort_calls {
  local except=${1:-} file pid waited=0 left
  local -a pids=()
  mkdir -p "$state"
  for file in "$state"/*; do
    [ -e "$file" ] || continue
    pid=${file##*/}
    if [ "$pid" != "$except" ] && is_call "$pid"; then pids+=("$pid"); fi
  done
  for pid in ${pids[@]+"${pids[@]}"}; do
    log "aborting the call $pid"
    kill -INT -- "-$pid" 2>/dev/null || true
  done
  while [ "$waited" -lt 60 ]; do
    left=0
    for pid in ${pids[@]+"${pids[@]}"}; do
      if is_call "$pid"; then left=$((left + 1)); fi
    done
    [ "$left" -gt 0 ] || break
    sleep 1
    waited=$((waited + 1))
  done
  for pid in ${pids[@]+"${pids[@]}"}; do
    if is_call "$pid"; then
      log "the call $pid did not exit after 60 s: SIGKILL"
      kill -KILL -- "-$pid" 2>/dev/null || true
    fi
    rm -f "$state/$pid"
  done
}

# The step count of a log: ziskemu's `steps=<n>`, or the remote client's `Proof generated in <s>s, steps: <n>`.
function steps_of {
  sed -e 's/\x1b\[[0-9;]*m//g' "$1" | sed -n \
    -e 's/.*Proof generated in [0-9.]*s, steps: \([0-9]*\).*/\1/p' \
    -e 's/.*steps=\([0-9]*\).*/\1/p' | tail -n 1
}

function tail_of {
  sed -e 's/\x1b\[[0-9;]*m//g' "$1" | tail -n "${2:-15}" >&2
}

function prove_fake {
  local input=$1 out=$2 work=$3 steps
  [ -x "$ziskemu" ] || fail "ziskemu not found at $ziskemu"
  timed ziskemu "$work/ziskemu.log" "$ziskemu" -e "$elf" -i "$input" -o "$work/outputs.bin" -m \
    || { tail_of "$work/ziskemu.log"; fail "ziskemu failed on $input"; }
  steps=$(steps_of "$work/ziskemu.log")
  [ -n "$steps" ] || { tail_of "$work/ziskemu.log"; fail "no step count in ziskemu's output"; }
  [ "$(stat -c %s "$work/outputs.bin")" -eq "$output_bytes" ] \
    || fail "the epoch program wrote $(stat -c %s "$work/outputs.bin") output bytes, expected $output_bytes"
  [ -z "$(tail -c +$((digest_bytes + 1)) "$work/outputs.bin" | tr -d '\0')" ] \
    || fail "the epoch program wrote non-zero output after its digest"
  head -c "$digest_bytes" "$work/outputs.bin" >"$out/digest"
  head -c "$proof_bytes" /dev/zero >"$out/proof"
  echo "steps=$steps"
}

function check_real_tools {
  local tool
  for tool in cargo-zisk cargo-zisk-dev; do
    command -v "$tool" >/dev/null || fail "$tool is not on the PATH"
  done
  command -v "$aztec_zisk" >/dev/null || fail "aztec-zisk not found ($aztec_zisk)"
  [ -f "$vk" ] || fail "the VK file $vk does not exist"
}

function prove_real {
  local input=$1 out=$2 work=$3 steps
  abort_calls "$$"
  check_real_tools
  timed "remote prove" "$work/remote-prove.log" cargo-zisk remote prove -e "$elf" -i "$input" --pilfflonk \
    -o "$work/proof.bin" \
    || { tail_of "$work/remote-prove.log"; fail "cargo-zisk remote prove failed (full log: $work/remote-prove.log)"; }
  steps=$(steps_of "$work/remote-prove.log")
  [ -n "$steps" ] || { tail_of "$work/remote-prove.log"; fail "no step count in cargo-zisk's output"; }
  timed export-solidity-calldata "$work/export.log" cargo-zisk-dev export-solidity-calldata \
    -p "$work/proof.bin" -o "$work/calldata.json" \
    || { tail_of "$work/export.log"; fail "export-solidity-calldata failed (full log: $work/export.log)"; }
  timed verify "" "$aztec_zisk" verify --vk "$vk" --calldata "$work/calldata.json" --out-dir "$out" \
    || fail "the proof does not verify"
  echo "steps=$steps"
}

function cmd_prove {
  local input=${1:?usage: epoch_prove.sh prove <input file> <out dir>} out=${2:?usage: epoch_prove.sh prove <input file> <out dir>} work
  [ -f "$input" ] || fail "no input file $input"
  [ -f "$elf" ] || fail "no ELF at $elf"
  mkdir -p "$out" "$state"
  out=$(realpath "$out")
  input=$(realpath "$input")
  touch "$state/$$"
  work=$(mktemp -d "$out/work.XXXXXX")
  trap 'rm -f "$state/$$"' EXIT
  trap 'exit 130' INT
  trap 'kill -INT -- -$$ 2>/dev/null; exit 143' TERM
  if [ "$real" = 1 ]; then
    prove_real "$input" "$out" "$work"
  else
    prove_fake "$input" "$out" "$work"
  fi
  rm -rf "$work"
}

function cmd_abort {
  abort_calls
  rm -f "$state"/*
}

function cmd_check {
  [ -f "$elf" ] || fail "no ELF at $elf"
  if [ "$real" != 1 ]; then
    [ -x "$ziskemu" ] || fail "ziskemu not found at $ziskemu"
    return 0
  fi
  check_real_tools
  local hostport states bad
  hostport=${ZISK_COORDINATOR_URL#*://}
  hostport=${hostport%%/*}
  (exec 3<>"/dev/tcp/${hostport%:*}/${hostport##*:}") 2>/dev/null \
    || fail "the coordinator does not answer at $ZISK_COORDINATOR_URL (is zisk_runpod.sh serve running?)"
  states=$(worker_states)
  [ -n "$states" ] || fail "the coordinator's metrics list no workers (${metrics_url:-http://127.0.0.1:9090})"
  bad=$(awk '$2 != 1 { printf "%s%s (state %s)", sep, $1, $2; sep = ", " }' <<<"$states")
  [ -z "$bad" ] || fail "workers not ready: $bad"
}

case "${1:-}" in
  prove)
    # The call leads its own process group, so that abort's SIGINT reaches cargo-zisk and nothing else.
    if [ "$(ps -o pgid= -p $$ | tr -d ' ')" != "$$" ]; then exec setsid bash "$0" "$@"; fi
    shift
    cmd_prove "$@"
    ;;
  abort) cmd_abort ;;
  check) cmd_check ;;
  *)
    sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
    exit 1
    ;;
esac
