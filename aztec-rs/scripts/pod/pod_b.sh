#!/usr/bin/env bash
# Pod B of the single-node network: the prover agent, which takes the epoch proof job from pod A's proving broker
# and hands it to the epoch prover script (epoch_prove.sh of the zisk-runpod bundle). It runs from the bundle
# node_bundle_prepare.sh writes, as <bundle>/scripts/pod_b.sh, on Ubuntu 24.04 (a pod, or the dev host).
#
#   pod_b.sh setup [--no-apt]
#   pod_b.sh tunnel <ssh target> [-p <ssh port>]
#   pod_b.sh start
#   pod_b.sh stop
#   pod_b.sh status
#   pod_b.sh logs [tail options]
#
# Environment: BROKER_URL (the broker the agent takes jobs from; default http://127.0.0.1:<POD_B_BROKER_PORT>, the
# local end of the tunnel; set it for a pod on a private network with pod A), POD_B_BROKER_PORT (the tunnel's local
# port on pod B, default 18081: RunPod's nginx holds 8081 on a pod), PORT_BASE (default 8000: the agent's own RPC
# port is PORT_BASE+83 and its admin port PORT_BASE+883, both on the pod, clear of pod A's +80, +81, +880, +882, +400
# and +401), POD_A_BROKER_PORT (the broker's port on pod A, default 8081, which is pod A's PORT_BASE+81), DATA_DIR
# (default $HOME/aztec-pod), BUNDLE_DIR (default: the parent of this script's directory), EPOCH_PROVE_BIN_PATH (the
# epoch prover script; default $HOME/zisk-runpod/epoch_prove.sh), EPOCH_REAL_PROOFS (passed to the script as it is;
# unset means the script's default, real proofs, and 0 is fake proofs), CRS_PATH (default ~/.bb-crs). See pod_lib.sh
# for the rest.
#
# setup installs libatomic1, libtcmalloc-minimal4t64, curl, jq, rsync and openssh-client, as root or with sudo
# (only the missing ones; --no-apt skips it and only checks), then checks glibc is 2.39 or later, that the
# bundle's node, aztec and tree are there and run, and that the epoch prover script exists and is executable. It
# does not install ZisK or start its prover: those are the zisk-runpod bundle's `zisk_runpod.sh setup` and
# `zisk_runpod.sh serve`, which the real mode needs. It can be run again.
#
# tunnel keeps `ssh -N -C -L 127.0.0.1:<POD_B_BROKER_PORT>:127.0.0.1:<POD_A_BROKER_PORT> <ssh target>` running, as
# the process "tunnel", restarting it five seconds after it exits (ServerAliveInterval 15, so a dead link is noticed
# in under a minute). -C compresses the tunnel: the epoch input reaches the agent base64-encoded in the broker's
# reply, which compresses well. The target is tried once first, without a password prompt (keys or an ssh agent), and
# a failure ends the command. -p is the target's ssh port. The broker has no authentication, so it is reached only
# through this tunnel and never exposed. The command reports "up" only when an ssh process listens on the local port
# (another server on it fails the command, and ssh exits when it cannot bind the port). Run it again to replace a
# running tunnel. When pod B cannot reach pod A (pod A on the dev host, which exposes no port), pod A opens the same
# forward the other way instead (`pod_a.sh tunnel <pod B>`), and this command is not used.
#
# start first runs `$EPOCH_PROVE_BIN_PATH check` and refuses to start the agent when it fails (in real mode:
# `zisk_runpod.sh serve` is not running or its workers are not ready). It then runs `aztec start --prover-agent`
# as the process "agent": one agent for EPOCH_ZKVM_PROOF jobs only, PROVER_REAL_PROOFS=false (so it needs neither
# bb nor noir-execute and downloads no CRS), with EPOCH_PROVE_BIN_PATH exported. The broker need not be up: start
# warns when it does not answer, and the agent retries it every few seconds until it does (so pod B can start
# before pod A). It waits until the agent's RPC answers, and then reports whether $CRS_PATH changed since before
# the start.
#
# stop stops the agent, then runs `$EPOCH_PROVE_BIN_PATH abort` (the script runs in a process group of its own, so it
# outlives the agent), and stops the tunnel. status shows both processes, the mode (real or fake) and the script's
# path, whether the broker answers at the agent's BROKER_URL (the one start recorded while the agent runs, else the
# environment's or the default), and the lines of the agent's log about jobs. logs tails the agent's log (100 lines
# by default; -f follows), or the tunnel's with `logs tunnel`.
set -euo pipefail
here=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
source "$here/pod_lib.sh"

packages=(libatomic1 libtcmalloc-minimal4t64 curl jq rsync openssh-client)
agent_ready_timeout=180
agent_stop_timeout=30
POD_A_BROKER_PORT=${POD_A_BROKER_PORT:-8081}
POD_B_BROKER_PORT=${POD_B_BROKER_PORT:-18081}
broker_url_file=$run_dir/agent.broker-url
EPOCH_PROVE_BIN_PATH=${EPOCH_PROVE_BIN_PATH:-$HOME/zisk-runpod/epoch_prove.sh}
CRS_PATH=${CRS_PATH:-$HOME/.bb-crs}

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit "${1:-1}"
}

function broker_url {
  if proc_running agent && [ -s "$broker_url_file" ]; then
    cat "$broker_url_file"
  else
    echo "${BROKER_URL:-http://127.0.0.1:$POD_B_BROKER_PORT}"
  fi
}

function agent_port {
  echo $((PORT_BASE + 83))
}

function agent_admin_port {
  echo $((PORT_BASE + 883))
}

# crs_listing prints the name, size and mtime of every file under $CRS_PATH.
function crs_listing {
  [ -d "$CRS_PATH" ] || return 0
  find "$CRS_PATH" -type f -printf '%P %s %T@\n' | sort
}

function cmd_setup {
  local apt=1
  while [ $# -gt 0 ]; do
    case "$1" in
      --no-apt) apt=0 ;;
      *) usage ;;
    esac
    shift
  done
  require_bundle
  if [ $apt -eq 1 ]; then
    local missing=() p
    for p in "${packages[@]}"; do
      dpkg -s "$p" >/dev/null 2>&1 || missing+=("$p")
    done
    if [ ${#missing[@]} -gt 0 ]; then
      say "installing ${missing[*]}"
      as_root apt-get update -qq
      as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends "${missing[@]}"
    else
      say "apt packages already installed"
    fi
  fi

  local glibc
  glibc=$(ldd --version | sed -n 1p | grep -oE '[0-9]+\.[0-9]+$')
  [ "$(printf '%s\n' 2.39 "$glibc" | sort -V | sed -n 1p)" = 2.39 ] || die "glibc $glibc, the bundle needs 2.39 or later"
  say "glibc $glibc"

  local tool failed=0
  for tool in curl jq rsync ssh; do
    command -v "$tool" >/dev/null || { say "missing: $tool"; failed=1; }
  done
  ls /usr/lib/x86_64-linux-gnu/libtcmalloc_minimal.so.4 >/dev/null 2>&1 ||
    say "warning: libtcmalloc_minimal.so.4 is not installed (the node preloads it when present)"
  local b path
  for b in node aztec; do
    path=$BUNDLE_DIR/bin/$b
    if [ ! -x "$path" ]; then
      say "missing: $path"
      failed=1
    elif [ "$(head -c4 "$path" | tail -c3)" = ELF ] && ldd "$path" 2>&1 | grep 'not found' >/dev/null; then
      say "missing libraries of $path:"
      ldd "$path" | grep 'not found' >&2
      failed=1
    fi
  done
  [ -d "$BUNDLE_DIR/tree" ] || { say "missing: $BUNDLE_DIR/tree"; failed=1; }
  if [ ! -x "$EPOCH_PROVE_BIN_PATH" ]; then
    say "missing or not executable: $EPOCH_PROVE_BIN_PATH (the zisk-runpod bundle's epoch_prove.sh; ZisK is installed by its zisk_runpod.sh setup, not here)"
    failed=1
  fi
  [ $failed -eq 0 ] || die "setup check failed"
  say "node $(node --version)"
  say "aztec $(aztec --version 2>&1 | tail -1)"
  say "epoch prover script $EPOCH_PROVE_BIN_PATH"
  mkdir -p "$DATA_DIR"
  say "setup ok; data in $DATA_DIR"
}

function tunnel_usage {
  echo "usage: pod_b.sh tunnel <ssh target> [-p <ssh port>]" >&2
  exit 1
}

# tunnel_listens <port> succeeds when an ssh process listens on 127.0.0.1:<port>.
function tunnel_listens {
  ss -ltnp 2>/dev/null | grep "127.0.0.1:$1 .*\"ssh\"" >/dev/null
}

function cmd_tunnel {
  local target= ssh_port=
  while [ $# -gt 0 ]; do
    case "$1" in
      -h | --help) usage 0 ;;
      -p)
        [ $# -ge 2 ] || tunnel_usage
        ssh_port=$2
        shift
        ;;
      -*) tunnel_usage ;;
      *)
        [ -z "$target" ] || tunnel_usage
        target=$1
        ;;
    esac
    shift
  done
  [ -n "$target" ] || tunnel_usage
  if [ -n "$ssh_port" ] && ! [[ $ssh_port =~ ^[0-9]+$ ]]; then
    die "-p takes a port number, got '$ssh_port'"
  fi
  command -v ssh >/dev/null || die "ssh is not installed (pod_b.sh setup installs openssh-client)"

  local ssh_args=(-C -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=15 -o ServerAliveCountMax=3
    -o ExitOnForwardFailure=yes -o StrictHostKeyChecking=accept-new)
  if [ -n "$ssh_port" ]; then
    ssh_args+=(-p "$ssh_port")
  fi
  local out
  out=$(ssh "${ssh_args[@]}" "$target" true 2>&1) ||
    die "cannot ssh to $target${ssh_port:+ (port $ssh_port)}: ${out##*$'\n'}"

  local local_port forward
  local_port=$POD_B_BROKER_PORT
  forward=127.0.0.1:$local_port:127.0.0.1:$POD_A_BROKER_PORT
  proc_stop tunnel 5
  proc_start tunnel bash -c 'while true; do ssh -N -L "$0" "${@:2}" "$1"; echo "tunnel exited ($?), restarting in 5 s" >&2; sleep 5; done' \
    "$forward" "$target" "${ssh_args[@]}"
  local i
  for i in $(seq 40); do
    tunnel_listens "$local_port" && break
    sleep 0.5
  done
  tunnel_listens "$local_port" ||
    { proc_logs tunnel -n 10 >&2 || true; die "no ssh listens on 127.0.0.1:$local_port (is another server on that port?)"; }
  say "tunnel up: 127.0.0.1:$local_port -> $target 127.0.0.1:$POD_A_BROKER_PORT; the agent's default BROKER_URL is http://127.0.0.1:$local_port"
  if broker_answers "http://127.0.0.1:$local_port"; then
    say "the broker answers"
  else
    say "the broker does not answer yet (pod A not started?); the agent retries"
  fi
}

function cmd_start {
  [ $# -eq 0 ] || usage
  require_bundle
  [ -x "$EPOCH_PROVE_BIN_PATH" ] || die "no executable epoch prover script at $EPOCH_PROVE_BIN_PATH; see pod_b.sh setup"
  if proc_running agent; then
    say "agent is already running (pid $(proc_pid agent))"
    return 0
  fi
  "$EPOCH_PROVE_BIN_PATH" check || die "the epoch prover script's check failed; the agent is not started"
  if ! broker_answers "$(broker_url)"; then
    say "warning: the broker does not answer at $(broker_url) (is the tunnel up, or pod A running?); the agent retries"
  fi

  mkdir -p "$DATA_DIR/agent"
  local before=$DATA_DIR/crs-before.txt after=$DATA_DIR/crs-after.txt
  crs_listing >"$before"

  export PROVER_BROKER_HOST
  PROVER_BROKER_HOST=$(broker_url)
  mkdir -p "$run_dir"
  echo "$PROVER_BROKER_HOST" >"$broker_url_file"
  export PROVER_AGENT_COUNT=1
  export PROVER_AGENT_PROOF_TYPES=EPOCH_ZKVM_PROOF
  export PROVER_REAL_PROOFS=false
  export EPOCH_PROVE_BIN_PATH
  export AZTEC_PORT AZTEC_ADMIN_PORT DATA_DIRECTORY=$DATA_DIR/agent
  AZTEC_PORT=$(agent_port)
  AZTEC_ADMIN_PORT=$(agent_admin_port)
  proc_start agent aztec start --prover-agent
  local start=$SECONDS
  wait_ready agent "$agent_ready_timeout" curl -sf --max-time 5 "http://127.0.0.1:$AZTEC_PORT/status"
  say "agent up in $((SECONDS - start)) s (RPC 127.0.0.1:$AZTEC_PORT), taking jobs from $PROVER_BROKER_HOST"

  crs_listing >"$after"
  if diff -q "$before" "$after" >/dev/null; then
    say "$CRS_PATH gained nothing ($(wc -l <"$after") files before and after, listing in $before)"
  else
    say "warning: $CRS_PATH changed since the start:"
    diff "$before" "$after" >&2 || true
  fi
}

function cmd_stop {
  [ $# -eq 0 ] || usage
  proc_stop agent "$agent_stop_timeout"
  rm -f "$broker_url_file"
  if [ -x "$EPOCH_PROVE_BIN_PATH" ]; then
    "$EPOCH_PROVE_BIN_PATH" abort || say "warning: $EPOCH_PROVE_BIN_PATH abort failed"
  fi
  proc_stop tunnel 5
}

function cmd_status {
  [ $# -eq 0 ] || usage
  proc_status agent
  proc_status tunnel
  case "${EPOCH_REAL_PROOFS:-1}" in
    0) say "epoch proofs: fake (EPOCH_REAL_PROOFS=0), script $EPOCH_PROVE_BIN_PATH" ;;
    *) say "epoch proofs: real, script $EPOCH_PROVE_BIN_PATH" ;;
  esac
  if broker_answers "$(broker_url)"; then
    say "broker answers at $(broker_url)"
  else
    say "broker does not answer at $(broker_url)"
  fi
  if [ -f "$log_dir/agent.log" ]; then
    echo "last job lines of $log_dir/agent.log:" >&2
    grep -iE 'job|epoch|zisk|error|version' "$log_dir/agent.log" | tail -n 10 || true
  fi
}

function cmd_logs {
  local name=agent
  if [ "${1:-}" = tunnel ]; then
    name=tunnel
    shift
  fi
  proc_logs "$name" "$@"
}

[ $# -ge 1 ] || usage
sub=$1
shift
case "$sub" in
  setup) cmd_setup "$@" ;;
  tunnel) cmd_tunnel "$@" ;;
  start) cmd_start "$@" ;;
  stop) cmd_stop "$@" ;;
  status) cmd_status "$@" ;;
  logs) cmd_logs "$@" ;;
  *) usage ;;
esac
