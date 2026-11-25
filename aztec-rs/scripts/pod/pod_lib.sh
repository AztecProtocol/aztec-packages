# Shared by pod_a.sh and pod_b.sh; sourced, never run. It expects the caller to have set -euo pipefail.
#
# Layout. The scripts run from a bundle (node_bundle_prepare.sh): <bundle>/{tree,bin,vk,scripts,MANIFEST},
# with the scripts, this file and profiles/ in <bundle>/scripts. BUNDLE_DIR overrides the bundle (the
# parent of this file's directory by default). bin/ is put first on PATH.
#
# Environment (all optional):
#   PORT_BASE   ports are PORT_BASE plus an offset (port <name>); default 8000
#   DATA_DIR    everything a pod writes; default $HOME/aztec-pod
#   PROFILE     real or fast, see load_profile; default: the recorded one, else real
#   POD_MNEMONIC  L1 keys' mnemonic; default anvil's
#   REAL_VERIFIER, ZISK_PROGRAM_VK_FILE  L1's epoch verifier, see load_verifier; default: the recorded one, else the
#               real one with the bundle's vk/chonk-epoch-default.vk.json
#
# Ports (offsets from PORT_BASE): anvil +545 (127.0.0.1), sequencer RPC +80, sequencer admin +880,
# prover node RPC +81 (it serves the in-process proving broker too: what a prover agent connects to), prover
# node admin +881, telemetry provider +90 (the demo page's live view).
#
# L1 key indices of POD_MNEMONIC: 0 deployer, 1 validator, sequencer publisher and coinbase, 2 prover
# publisher.
#
# DATA_DIR holds: profile (the recorded profile name), verifier (the recorded L1 verifier), l1-contracts.json (deploy's output), anvil/ (state),
# logs/<name>.log and run/<name>.pid of every process proc_start starts.
#
# Functions: say, die, as_root, port, rpc_url, load_profile, record_profile, load_verifier, record_verifier,
# verifier_summary, key_of, address_of,
# has_code, proc_start, proc_running, proc_pid, proc_stop, proc_status, proc_names, proc_logs,
# wait_ready, broker_reply_ok, broker_answers.

lib_dir=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
BUNDLE_DIR=${BUNDLE_DIR:-$(dirname "$lib_dir")}
PORT_BASE=${PORT_BASE:-8000}
DATA_DIR=${DATA_DIR:-$HOME/aztec-pod}
POD_MNEMONIC=${POD_MNEMONIC:-test test test test test test test test test test test junk}
DEPLOYER_INDEX=0
VALIDATOR_INDEX=1
PROVER_INDEX=2

if [[ $DATA_DIR != /* ]]; then
  DATA_DIR=$PWD/$DATA_DIR
fi
run_dir=$DATA_DIR/run
log_dir=$DATA_DIR/logs
export PATH=$BUNDLE_DIR/bin:$PATH

function say {
  echo "[$(date -u +%H:%M:%S)] $*" >&2
}

function die {
  echo "error: $*" >&2
  exit 1
}

function as_root {
  if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo "$@"; fi
}

function require_bundle {
  [ -d "$BUNDLE_DIR/bin" ] || die "no bundle at $BUNDLE_DIR (no bin/): run this from a bundle's scripts/, or set BUNDLE_DIR"
}

# port <name> prints the port of anvil, seq, seq_admin, prover, prover_admin or telemetry.
function port {
  case "$1" in
    anvil) echo $((PORT_BASE + 545)) ;;
    seq) echo $((PORT_BASE + 80)) ;;
    seq_admin) echo $((PORT_BASE + 880)) ;;
    prover) echo $((PORT_BASE + 81)) ;;
    prover_admin) echo $((PORT_BASE + 881)) ;;
    telemetry) echo $((PORT_BASE + 90)) ;;
    *) die "unknown port name: $1" ;;
  esac
}

function rpc_url {
  echo "http://127.0.0.1:$(port anvil)"
}

# Loads $DATA_DIR/profile if it exists, else $PROFILE (real by default), and sources the profile's file,
# which exports its settings. A PROFILE that differs from the recorded one is refused: the L1 timing is fixed
# when the contracts are deployed.
function load_profile {
  local recorded=
  if [ -f "$DATA_DIR/profile" ]; then
    recorded=$(<"$DATA_DIR/profile")
  fi
  if [ -n "$recorded" ] && [ -n "${PROFILE:-}" ] && [ "$PROFILE" != "$recorded" ]; then
    die "$DATA_DIR was set up with PROFILE=$recorded, not $PROFILE; run pod_a.sh reset to change profile"
  fi
  PROFILE=${recorded:-${PROFILE:-real}}
  [ -f "$lib_dir/profiles/$PROFILE.env" ] || die "unknown PROFILE=$PROFILE (no $lib_dir/profiles/$PROFILE.env)"
  source "$lib_dir/profiles/$PROFILE.env"
  export PROFILE
}

function record_profile {
  mkdir -p "$DATA_DIR"
  echo "$PROFILE" >"$DATA_DIR/profile"
}

# load_verifier sets VERIFIER_MODE (mock or real) and, for real, ZISK_PROGRAM_VK and ZISK_ROOT_C_VADCOP_FINAL (both
# exported: the L1 deploy reads them). The mock verifier accepts any proof, so it suits fake-proof runs; the real one
# (ZisK's pilfflonk verifier) needs real proofs of the ELF whose VK file ZISK_PROGRAM_VK_FILE names, by default the
# bundle's vk/chonk-epoch-default.vk.json (programVK and rootCVadcopFinal, as 0x-prefixed 32-byte hex, the contract's
# convention). REAL_VERIFIER=1 asks for the real one, REAL_VERIFIER=0 for the mock; unset means the recorded one,
# else the real one. A request or a key that differs from the recorded one is refused: reset to change it.
function load_verifier {
  local recorded= recorded_mode recorded_vk recorded_root_c request= vk_file=${ZISK_PROGRAM_VK_FILE:-}
  local bundle_vk=$BUNDLE_DIR/vk/chonk-epoch-default.vk.json
  if [ -f "$DATA_DIR/verifier" ]; then
    recorded=$(<"$DATA_DIR/verifier")
  elif [ -f "$DATA_DIR/l1-contracts.json" ]; then
    recorded=mock
  fi
  case "${REAL_VERIFIER:-}" in
    1 | true) request=real ;;
    0 | false) request=mock ;;
    "") ;;
    *) die "REAL_VERIFIER must be 1 or 0, not $REAL_VERIFIER" ;;
  esac
  read -r recorded_mode recorded_vk recorded_root_c <<<"$recorded"
  if [ -n "$recorded_mode" ] && [ -n "$request" ] && [ "$request" != "$recorded_mode" ]; then
    die "$DATA_DIR was set up with the $recorded_mode verifier, not $request; run pod_a.sh reset to change it"
  fi
  VERIFIER_MODE=${recorded_mode:-${request:-real}}
  if [ "$VERIFIER_MODE" = mock ]; then
    [ -z "$vk_file" ] || die "ZISK_PROGRAM_VK_FILE is for the real verifier; set REAL_VERIFIER=1, or drop it for the mock"
    unset ZISK_PROGRAM_VK ZISK_ROOT_C_VADCOP_FINAL
    return 0
  fi
  local program_vk root_c
  if [ -z "$vk_file" ] && [ -f "$bundle_vk" ]; then
    vk_file=$bundle_vk
  fi
  if [ -n "$vk_file" ]; then
    [ -f "$vk_file" ] || die "ZISK_PROGRAM_VK_FILE=$vk_file does not exist"
    program_vk=$(jq -r '.programVK // empty' "$vk_file") || die "$vk_file is not JSON"
    root_c=$(jq -r '.rootCVadcopFinal // empty' "$vk_file") || die "$vk_file is not JSON"
    [[ $program_vk =~ ^0x[0-9a-f]{64}$ ]] || die "$vk_file has no programVK of the form 0x<64 hex digits>"
    [[ $root_c =~ ^0x[0-9a-f]{64}$ ]] || die "$vk_file has no rootCVadcopFinal of the form 0x<64 hex digits>"
    if [ -n "$recorded_vk" ] && [ "$program_vk $root_c" != "$recorded_vk $recorded_root_c" ]; then
      die "$DATA_DIR was set up with the program key $recorded_vk, not $program_vk (from $vk_file); run pod_a.sh reset to change it"
    fi
  elif [ -n "$recorded_vk" ]; then
    program_vk=$recorded_vk
    root_c=$recorded_root_c
  else
    die "the real verifier needs the epoch program's key, and the bundle has no $bundle_vk (rerun node_bundle_prepare.sh): set ZISK_PROGRAM_VK_FILE to the zisk-runpod bundle's elf/chonk-epoch-default.vk.json, or REAL_VERIFIER=0 for the mock"
  fi
  export ZISK_PROGRAM_VK=$program_vk ZISK_ROOT_C_VADCOP_FINAL=$root_c
}

function record_verifier {
  mkdir -p "$DATA_DIR"
  if [ "$VERIFIER_MODE" = real ]; then
    echo "real $ZISK_PROGRAM_VK $ZISK_ROOT_C_VADCOP_FINAL" >"$DATA_DIR/verifier"
  else
    echo mock >"$DATA_DIR/verifier"
  fi
}

# verifier_summary prints the verifier load_verifier settled on.
function verifier_summary {
  if [ "$VERIFIER_MODE" = real ]; then
    echo "real ZisK verifier, program key $ZISK_PROGRAM_VK"
  else
    echo "mock verifier"
  fi
}

# key_of <index> prints the private key of POD_MNEMONIC's account <index>.
function key_of {
  cast wallet private-key --mnemonic "$POD_MNEMONIC" --mnemonic-index "$1"
}

function address_of {
  cast wallet address --private-key "$(key_of "$1")"
}

# has_code <address> succeeds when the address has code on anvil.
function has_code {
  local code
  code=$(cast code "$1" --rpc-url "$(rpc_url)" 2>/dev/null) || return 1
  [ -n "$code" ] && [ "$code" != 0x ]
}

function proc_pid {
  cat "$run_dir/$1.pid" 2>/dev/null || true
}

# proc_running <name> succeeds when the process proc_start started under that name is alive. The pid is
# checked against the POD_PROC tag in the process's environment, so a reused pid does not count.
function proc_running {
  local pid
  pid=$(proc_pid "$1")
  [ -n "$pid" ] && [ -r "/proc/$pid/environ" ] &&
    grep -qzxF "POD_PROC=$1@$DATA_DIR" "/proc/$pid/environ"
}

# proc_start <name> <command...> runs the command in the background in a session of its own (which outlives
# the caller), with the current environment, appending its output to $DATA_DIR/logs/<name>.log. It is a no-op
# when <name> runs.
function proc_start {
  local name=$1
  shift
  if proc_running "$name"; then
    say "$name is already running (pid $(proc_pid "$name"))"
    return 0
  fi
  mkdir -p "$run_dir" "$log_dir"
  rm -f "$run_dir/$name.pid"
  POD_PROC="$name@$DATA_DIR" setsid bash -c 'echo $$ >"$0"; exec "$@"' "$run_dir/$name.pid" "$@" \
    >>"$log_dir/$name.log" 2>&1 </dev/null &
  disown
  local i
  for i in $(seq 50); do
    [ -s "$run_dir/$name.pid" ] && break
    sleep 0.1
  done
  say "started $name (pid $(proc_pid "$name")), log $log_dir/$name.log"
}

# proc_stop <name> [timeout seconds, 30] sends SIGTERM to the process's group, then SIGKILL after the timeout.
function proc_stop {
  local name=$1 timeout=${2:-30} pid i
  pid=$(proc_pid "$name")
  if ! proc_running "$name"; then
    rm -f "$run_dir/$name.pid"
    say "$name is not running"
    return 0
  fi
  say "stopping $name (pid $pid)"
  kill -TERM -- "-$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null || true
  for i in $(seq $((timeout * 5))); do
    proc_running "$name" || break
    sleep 0.2
  done
  if proc_running "$name"; then
    say "$name did not stop in ${timeout}s, killing it"
    kill -KILL -- "-$pid" 2>/dev/null || kill -KILL "$pid" 2>/dev/null || true
    sleep 0.5
  fi
  rm -f "$run_dir/$name.pid"
}

function proc_status {
  local name=$1 pid
  if proc_running "$name"; then
    pid=$(proc_pid "$name")
    printf '%-16s running  pid %-8s up %-10s rss %s MB\n' "$name" "$pid" \
      "$(ps -o etime= -p "$pid" | tr -d ' ')" "$(($(ps -o rss= -p "$pid" | tr -d ' ') / 1024))"
  else
    printf '%-16s stopped\n' "$name"
  fi
}

# proc_names prints the name of every process that has a pid file.
function proc_names {
  local f
  for f in "$run_dir"/*.pid; do
    [ -e "$f" ] || continue
    basename "$f" .pid
  done
}

# proc_logs <name> [tail options] tails the log, 100 lines by default (-f follows).
function proc_logs {
  local name=$1
  shift
  [ -f "$log_dir/$name.log" ] || die "no log for $name in $log_dir"
  if [ $# -eq 0 ]; then
    set -- -n 100
  fi
  tail "$@" "$log_dir/$name.log"
}

# wait_ready <name> <timeout seconds> <command...> polls the command until it succeeds. It fails with the
# log's tail when the process dies first, or at the timeout.
function wait_ready {
  local name=$1 timeout=$2 i
  shift 2
  for i in $(seq $((timeout * 2))); do
    if ! proc_running "$name"; then
      tail -n 20 "$log_dir/$name.log" >&2 || true
      die "$name exited before it was ready"
    fi
    if "$@" >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.5
  done
  tail -n 20 "$log_dir/$name.log" >&2 || true
  die "$name was not ready after ${timeout}s"
}

# broker_probe_body is a JSON-RPC request that only the proving broker answers with a valid result: a read-only
# status query for a job that does not exist. A bare connect or an HTTP status cannot tell the broker from any
# other server on the port.
broker_probe_body='{"jsonrpc":"2.0","id":1,"method":"proverBroker_getProvingJobStatus","params":["pod-probe"]}'

# broker_reply_ok succeeds when stdin is the broker's reply to broker_probe_body.
function broker_reply_ok {
  jq -e '.result.status | type == "string"' >/dev/null 2>&1
}

# broker_answers <url> succeeds when the proving broker answers broker_probe_body at the URL.
function broker_answers {
  curl -sf --max-time 5 -H 'content-type: application/json' -d "$broker_probe_body" "$1" | broker_reply_ok
}
