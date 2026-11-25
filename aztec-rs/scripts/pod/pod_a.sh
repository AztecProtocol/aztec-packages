#!/usr/bin/env bash
# Pod A of the single-node network: anvil as L1, and (later subcommands) the sequencer node and the prover node
# with its in-process broker. It runs from the bundle node_bundle_prepare.sh writes, as <bundle>/scripts/pod_a.sh, on
# Ubuntu 24.04 (a pod, or the dev host).
#
#   pod_a.sh setup [--no-apt]
#   pod_a.sh l1 start|stop|status
#   pod_a.sh deploy
#   pod_a.sh start
#   pod_a.sh stop [--keep-l1]
#   pod_a.sh status
#   pod_a.sh tunnel <pod B ssh target> [-p <ssh port>] | stop
#   pod_a.sh logs <anvil|deploy|sequencer|prover|telemetry|tunnel> [tail options]
#   pod_a.sh reset [--yes]
#
# Environment: PROFILE=real|fast (real: mainnet timing, 72 s L2 slots and 32-slot epochs; fast: 12 s slots,
# 6-slot epochs; profiles/*.env, every value overridable by the environment),
# PORT_BASE (default 8000: anvil on 127.0.0.1:8545, the sequencer on 8080 and 8880, the prover node, which
# serves the proving broker too, on 8081 and 8881, the telemetry provider on 8090), DATA_DIR (default $HOME/aztec-pod), BUNDLE_DIR (default:
# the parent of this script's directory), TEST_ACCOUNTS=true (fund the test accounts in genesis, off by
# default), POD_MNEMONIC, POD_B_BROKER_PORT (tunnel's port on pod B, default 18081), TELEMETRY_HARDWARE (the
# prover hardware the demo page names; default: the telemetry provider's, 1× RTX 5090 for real proofs). See pod_lib.sh for the rest
# (L1 key indices, the DATA_DIR layout, the process helpers).
#
# setup installs libatomic1, libudev1, libcap2, libtcmalloc-minimal4t64, curl, jq and rsync, as root or with
# sudo (only the missing ones; --no-apt skips it and only checks), then checks glibc is 2.39 or later and
# that the bundle's binaries are there and run (no missing libraries, versions printed). It can be run again.
#
# l1 start runs anvil on 127.0.0.1 with the profile's L1 slot as its block time (12 s), chain id 31337,
# the osaka hardfork and 1 slot per epoch (as labs' startAnvil, so the finalized tag trails the head by a
# block or two). Its state is $DATA_DIR/anvil/state.json, dumped
# every 60 s and when anvil stops, and loaded when it starts, so that a restart keeps L1 (a kill loses up to
# 60 s). The first l1 start records the profile in $DATA_DIR/profile. Never warp anvil's time while nodes
# run: they follow the system clock. A restarted anvil continues from its head block's timestamp, so l1 start
# moves its clock forward to the system clock when the head is older (before any node is started). deploy
# jumps L1 to the start of L2 slot 1 and sets a block timestamp interval, which leaves anvil up to one L2 slot ahead
# of the system clock; deploy waits until the system clock has passed the head, then removes the interval
# and sets anvil's time to the system clock, so that later blocks follow it. l1 stop sends SIGTERM and waits
# for the state dump (up to 2 minutes). l1 status shows the process and anvil's block number.
#
# deploy runs `aztec deploy-l1-contracts` with ZisK's verifier for the epoch program's ELF, whose VK file is the
# bundle's vk/chonk-epoch-default.vk.json unless ZISK_PROGRAM_VK_FILE names another (REAL_VERIFIER=0 deploys the
# mock verifier instead, for fake-proof runs: a fake proof is all zeros and the real verifier rejects it; the first
# l1 start or deploy records the choice in $DATA_DIR/verifier and a different one is refused, like the profile),
# the sponsored FPC in genesis and the
# profile's settings (committee size 0: any address proposes, no attestations), from L1 key 0. It saves the
# JSON of the addresses to $DATA_DIR/l1-contracts.json and its log to $DATA_DIR/logs/deploy.log. It does
# nothing when l1-contracts.json exists and its registry has code on anvil. A PROFILE that differs from the
# recorded one is refused.
#
# start starts, in order, whichever of these is not running: anvil, the L1 deploy, the sequencer node
# (`aztec start --node --sequencer`, RPC on PORT_BASE+80) and the prover node with its in-process proving
# broker (`aztec start --prover-node --prover-broker`, no local agent, RPC on PORT_BASE+81: a prover agent
# connects to http://<this host>:<PORT_BASE+81>). The prover node gets its txs from the sequencer's RPC,
# builds each epoch with aztec-epoch-builder (PROVER_NODE_EPOCH_PROOF=zkvm) and enqueues the epoch job on its
# broker, which resends no job (PROVER_BROKER_JOB_MAX_RETRIES=1: a job whose agent died is not given to another).
# Last it starts the telemetry provider (the bundle's turbo/telemetry/server.mjs on PORT_BASE+90), which follows
# the nodes' logs for the demo page's live view.
# The nodes run with P2P off, committee size 0 (the sequencer proposes from the first slot after
# the deploy), blobs in $DATA_DIR/blobs and their data in $DATA_DIR/{sequencer,prover}. Keys
# (POD_MNEMONIC): index 1 is the sequencer's validator, publisher and coinbase, index 2 the prover's
# publisher. start can be run again and resumes from the data. Environment: TEST_ACCOUNTS as deployed,
# P2P_ENABLED=true to turn P2P on (then SEQ_MIN_PEERS_TO_PROPOSE=0, and the prover bootstraps to the
# sequencer: set PROVER_BOOTSTRAP_NODES), NODE_READY_TIMEOUT (seconds, 600).
#
# tunnel is for a pod A that pod B cannot reach, such as the dev host, which exposes no port: it keeps `ssh -N -C -R
# 127.0.0.1:<POD_B_BROKER_PORT>:127.0.0.1:<PORT_BASE+81> <pod B ssh target>` running, as the process "tunnel",
# restarting it five seconds after it exits (ServerAliveInterval 15). Pod B's sshd then listens on its own loopback,
# POD_B_BROKER_PORT (default 18081, the BROKER_URL pod_b.sh's agent uses by default; not 8081, which RunPod's nginx
# holds on a pod), and forwards to this host's broker; nothing is exposed on either side. On pod B, start the agent
# without `pod_b.sh tunnel`. The target is tried once first, without a password prompt (keys or an ssh agent), and a
# failure ends the command. -p is the target's ssh port. It does not need pod A's nodes: open it before start
# (connections through it fail until the broker is up, and the agent retries). The command reports "up" only when a
# broker request sent from pod B through the port gets the broker's reply (or, with pod A's prover not started yet,
# when the forward is ours and ends the connection); another server on the port fails it. Run it again to replace a
# running tunnel. stop, start and their restarts leave it up; `tunnel stop` stops it, and so does reset.
#
# stop stops the prover node, the sequencer and anvil (anvil keeps L1 in its state file); --keep-l1 leaves anvil
# running. status prints each process, the L1 block, the sequencer's L2 tips (proposed,
# checkpointed, proven: block and checkpoint numbers) and the last log line of each node that mentions a
# checkpoint or an epoch proof. logs tails a process's log, 100 lines by default.
#
# reset stops every process of DATA_DIR and deletes DATA_DIR, after a confirmation prompt (--yes skips it).
set -euo pipefail
here=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
source "$here/pod_lib.sh"

packages=(libatomic1 libudev1 libcap2 libtcmalloc-minimal4t64 curl jq rsync)
binaries=(node anvil forge cast bb noir-execute aztec-epoch-builder aztec)
anvil_save_interval=60
anvil_stop_timeout=120
POD_B_BROKER_PORT=${POD_B_BROKER_PORT:-18081}

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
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
  for tool in curl jq rsync; do
    command -v "$tool" >/dev/null || { say "missing: $tool"; failed=1; }
  done
  ls /usr/lib/x86_64-linux-gnu/libtcmalloc_minimal.so.4 >/dev/null 2>&1 ||
    say "warning: libtcmalloc_minimal.so.4 is not installed (the node preloads it when present)"
  local b path
  for b in "${binaries[@]}"; do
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
  [ $failed -eq 0 ] || die "setup check failed"
  say "node $(node --version)"
  say "$(anvil --version | sed -n 1p)"
  say "$(forge --version | sed -n 1p)"
  say "$(cast --version | sed -n 1p)"
  say "bb $(bb --version 2>&1 | sed -n 1p)"
  say "aztec $(aztec --version 2>&1 | tail -1)"
  mkdir -p "$DATA_DIR"
  say "setup ok; data in $DATA_DIR"
}

function l1_head_timestamp {
  cast block latest --rpc-url "$(rpc_url)" -f timestamp
}

# sync_l1_clock moves anvil's clock forward to the system clock when the head block is older (after a
# downtime a restarted anvil continues from the head's timestamp, so L1 would lag the nodes' clock by the
# downtime and never catch up). It never moves time backwards.
function sync_l1_clock {
  local head now
  head=$(l1_head_timestamp)
  now=$(date +%s)
  if [ "$head" -lt "$now" ]; then
    cast rpc anvil_setTime "$now" --rpc-url "$(rpc_url)" >/dev/null
    say "anvil's clock was $((now - head)) s behind the system clock, synced"
  fi
}

# settle_l1_clock runs after a deploy. The deploy sets a block timestamp interval and jumps anvil to the start
# of L2 slot 1, which leaves the head block's timestamp ahead of the system clock by up to a slot, and the
# interval keeps it there: the sequencer's simulations at slot starts then collide with the head (anvil
# requires strictly increasing timestamps). It waits until the system clock has passed the head, then drops
# the interval and sets anvil's time to the system clock (forward only).
function settle_l1_clock {
  local head ahead rpc
  rpc=$(rpc_url)
  head=$(l1_head_timestamp)
  ahead=$((head - $(date +%s)))
  while [ "$(date +%s)" -le "$head" ]; do
    sleep 1
  done
  cast rpc anvil_removeBlockTimestampInterval --rpc-url "$rpc" >/dev/null
  cast rpc anvil_setTime "$(date +%s)" --rpc-url "$rpc" >/dev/null
  say "anvil was $ahead s ahead of the system clock after the deploy; interval removed, clock set to the system time"
}

function cmd_l1 {
  [ $# -eq 1 ] || usage
  require_bundle
  case "$1" in
    start)
      load_profile
      load_verifier
      if [ ! -f "$DATA_DIR/profile" ]; then
        record_profile
      fi
      if [ ! -f "$DATA_DIR/verifier" ]; then
        record_verifier
      fi
      mkdir -p "$DATA_DIR/anvil"
      proc_start anvil anvil --host 127.0.0.1 --port "$(port anvil)" --chain-id 31337 --hardfork osaka --slots-in-an-epoch 1 \
        --block-time "$ETHEREUM_SLOT_DURATION" --accounts 20 --gas-limit 60000000 \
        --state "$DATA_DIR/anvil/state.json" --state-interval "$anvil_save_interval"
      wait_ready anvil 60 cast chain-id --rpc-url "$(rpc_url)"
      say "anvil is up at $(rpc_url), profile $PROFILE, block time ${ETHEREUM_SLOT_DURATION}s"
      sync_l1_clock
      ;;
    stop)
      proc_stop anvil "$anvil_stop_timeout"
      ;;
    status)
      proc_status anvil
      if proc_running anvil; then
        say "block $(cast block-number --rpc-url "$(rpc_url)")"
      fi
      ;;
    *) usage ;;
  esac
}

function cmd_deploy {
  [ $# -eq 0 ] || usage
  require_bundle
  load_profile
  load_verifier
  local out=$DATA_DIR/l1-contracts.json rpc registry
  rpc=$(rpc_url)
  cast chain-id --rpc-url "$rpc" >/dev/null 2>&1 || die "anvil is not answering at $rpc; run pod_a.sh l1 start"
  if [ -f "$out" ]; then
    registry=$(jq -r .registryAddress "$out")
    if has_code "$registry"; then
      say "already deployed: registry $registry"
      return 0
    fi
    say "$out is stale (the registry has no code on anvil), deploying again"
  fi

  local args=(deploy-l1-contracts --json --sponsored-fpc --l1-rpc-urls "$rpc" --l1-chain-id 31337
    --private-key "$(key_of $DEPLOYER_INDEX)")
  if [ "$VERIFIER_MODE" = real ]; then
    args+=(--real-verifier)
  fi
  if [ "${TEST_ACCOUNTS:-false}" = true ]; then
    args+=(--test-accounts)
  fi
  if [ "${AZTEC_TARGET_COMMITTEE_SIZE:-0}" != 0 ]; then
    args+=(--validators "$(address_of $VALIDATOR_INDEX)")
  fi
  mkdir -p "$log_dir"
  local raw=$DATA_DIR/l1-contracts.raw start=$SECONDS
  say "deploying the L1 contracts (profile $PROFILE, $(verifier_summary)), log $log_dir/deploy.log"
  aztec "${args[@]}" >"$raw" 2>>"$log_dir/deploy.log" || {
    tail -n 20 "$log_dir/deploy.log" >&2
    die "deploy-l1-contracts failed (stdout in $raw)"
  }
  sed -n '/^{/,/^}/p' "$raw" >"$out.tmp"
  registry=$(jq -r .registryAddress "$out.tmp") || die "no JSON in the deploy output, see $raw"
  mv "$out.tmp" "$out"
  rm -f "$raw"
  has_code "$registry" || die "the registry $registry has no code on anvil after the deploy"
  record_profile
  record_verifier
  settle_l1_clock
  say "deployed in $((SECONDS - start)) s: registry $registry, rollup $(jq -r .rollupAddress "$out"), saved to $out"
}

node_ready_timeout=${NODE_READY_TIMEOUT:-600}

function rpc_call {
  local url=$1 method=$2
  curl -sf --max-time 5 -H 'content-type: application/json' \
    -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"$method\",\"params\":[]}" "$url"
}

function node_up {
  rpc_call "http://127.0.0.1:$(port "$1")" node_getNodeVersion | jq -e .result >/dev/null
}

# node_env starts the environment shared by both nodes in the current shell (call it in a subshell).
function node_env {
  local registry
  registry=$(jq -r .registryAddress "$DATA_DIR/l1-contracts.json")
  export ETHEREUM_HOSTS=$(rpc_url) L1_CHAIN_ID=31337 REGISTRY_CONTRACT_ADDRESS=$registry
  export SPONSORED_FPC=true TEST_ACCOUNTS=${TEST_ACCOUNTS:-false}
  export P2P_ENABLED=${P2P_ENABLED:-false}
  export PROVER_REAL_PROOFS=true
  export BLOB_FILE_STORE_UPLOAD_URL=file://$DATA_DIR/blobs BLOB_FILE_STORE_URLS=file://$DATA_DIR/blobs
  # On anvil the only earlier txs are the publishers' own, so a bid taken from recent L1 tips and bumped 20% compounds
  # (the deploy's 50 to 99 gwei tips seed it; it reached 150 gwei in 12 txs, up to the 2000 gwei cap). The fixed-fee
  # variable is only a floor in the publisher, so L1_GAS_PRICE_MAX caps the whole bid: the priority fee is clamped to
  # the max fee, giving a flat 1 gwei bid.
  export L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI=${L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI:-1}
  export L1_GAS_PRICE_MAX=${L1_GAS_PRICE_MAX:-1}
  unset NETWORK
}

function start_sequencer {
  mkdir -p "$DATA_DIR/blobs" "$DATA_DIR/sequencer"
  (
    node_env
    export AZTEC_PORT=$(port seq) AZTEC_ADMIN_PORT=$(port seq_admin) DATA_DIRECTORY=$DATA_DIR/sequencer
    export VALIDATOR_PRIVATE_KEYS=$(key_of $VALIDATOR_INDEX) SEQ_PUBLISHER_PRIVATE_KEY=$(key_of $VALIDATOR_INDEX)
    export COINBASE=$(address_of $VALIDATOR_INDEX)
    if [ "$P2P_ENABLED" = true ]; then
      export P2P_PORT=$((PORT_BASE + 400)) P2P_IP=127.0.0.1 SEQ_MIN_PEERS_TO_PROPOSE=0
    fi
    proc_start sequencer aztec start --node --sequencer
  )
}

function start_prover {
  mkdir -p "$DATA_DIR/blobs" "$DATA_DIR/prover"
  (
    node_env
    export AZTEC_PORT=$(port prover) AZTEC_ADMIN_PORT=$(port prover_admin) DATA_DIRECTORY=$DATA_DIR/prover
    export TX_COLLECTION_NODE_RPC_URLS=http://127.0.0.1:$(port seq)
    export PROVER_PUBLISHER_PRIVATE_KEY=$(key_of $PROVER_INDEX) PROVER_AGENT_COUNT=0
    export PROVER_NODE_EPOCH_PROOF=zkvm PROVER_NODE_EPOCH_BUILDER_BIN=$BUNDLE_DIR/bin/aztec-epoch-builder
    export PROVER_BROKER_JOB_MAX_RETRIES=1
    if [ "$P2P_ENABLED" = true ]; then
      export P2P_PORT=$((PORT_BASE + 401)) P2P_IP=127.0.0.1 SEQ_MIN_PEERS_TO_PROPOSE=0
      export BOOTSTRAP_NODES=${PROVER_BOOTSTRAP_NODES:-}
    fi
    proc_start prover aztec start --prover-node --prover-broker
  )
}

function cmd_start {
  [ $# -eq 0 ] || usage
  require_bundle
  load_profile
  local start=$SECONDS
  if ! proc_running anvil; then
    cmd_l1 start
  fi
  cmd_deploy
  if ! proc_running sequencer; then
    start_sequencer
  fi
  wait_ready sequencer "$node_ready_timeout" node_up seq
  say "sequencer is up at http://127.0.0.1:$(port seq) after $((SECONDS - start)) s"
  if ! proc_running prover; then
    start_prover
  fi
  wait_ready prover "$node_ready_timeout" node_up prover
  say "prover node and proving broker are up at http://127.0.0.1:$(port prover) after $((SECONDS - start)) s"
  if ! proc_running telemetry; then
    start_telemetry
  fi
}

function start_telemetry {
  local server=$BUNDLE_DIR/turbo/telemetry/server.mjs args
  [ -f "$server" ] || die "the bundle has no $server: rerun node_bundle_prepare.sh"
  args=(--data-dir "$DATA_DIR" --port "$(port telemetry)" --profiles-dir "$BUNDLE_DIR/scripts/profiles"
    --broker "http://127.0.0.1:$(port prover)")
  [ -z "${TELEMETRY_HARDWARE:-}" ] || args+=(--hardware "$TELEMETRY_HARDWARE")
  proc_start telemetry node "$server" "${args[@]}"
  say "telemetry provider started on http://127.0.0.1:$(port telemetry), log $log_dir/telemetry.log"
}

function cmd_stop {
  local keep_l1=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --keep-l1) keep_l1=1 ;;
      *) usage ;;
    esac
    shift
  done
  proc_stop telemetry
  proc_stop prover
  proc_stop sequencer
  if [ $keep_l1 -eq 0 ]; then
    proc_stop anvil "$anvil_stop_timeout"
  fi
}

function last_progress_line {
  local name=$1 pattern=$2 line
  [ -f "$log_dir/$name.log" ] || return 0
  line=$(grep -E '^\[' "$log_dir/$name.log" | grep -iE "$pattern" | tail -n 1 | cut -c1-300)
  [ -z "$line" ] || echo "  $name: $line"
}

# recorded_verifier_summary describes the verifier recorded in DATA_DIR and, once the rollup is deployed and anvil
# answers, the program key its verifier holds on L1, which differs from the record only if the deploy was not ours.
function recorded_verifier_summary {
  local recorded= mode vk root_c rollup verifier onchain
  [ -f "$DATA_DIR/verifier" ] && recorded=$(<"$DATA_DIR/verifier")
  read -r mode vk root_c <<<"$recorded"
  if [ -z "$mode" ]; then
    echo "not chosen yet (the first l1 start or deploy records it: the real one by default, REAL_VERIFIER=0 for the mock)"
    return 0
  fi
  if [ "$mode" = mock ]; then
    echo "mock (accepts any proof)"
    return 0
  fi
  echo "real ZisK verifier, program key $vk"
  if proc_running anvil && [ -f "$DATA_DIR/l1-contracts.json" ]; then
    rollup=$(jq -r .rollupAddress "$DATA_DIR/l1-contracts.json")
    if verifier=$(cast call "$rollup" "getEpochProofVerifier()(address)" --rpc-url "$(rpc_url)" 2>/dev/null) &&
      onchain=$(cast call "$verifier" "PROGRAM_VK()(bytes32)" --rpc-url "$(rpc_url)" 2>/dev/null); then
      if [ "$onchain" = "$vk" ]; then
        echo "  on L1: verifier $verifier holds that key"
      else
        echo "  on L1: verifier $verifier holds $onchain, NOT the recorded key"
      fi
    else
      echo "  on L1: the deployed verifier is not a ZisK epoch verifier (or the call failed)"
    fi
  fi
}

function cmd_status {
  [ $# -eq 0 ] || usage
  require_bundle
  local name
  for name in anvil sequencer prover; do
    proc_status "$name"
  done
  if [ -f "$log_dir/tunnel.log" ]; then
    proc_status tunnel
  fi
  if proc_running anvil; then
    echo "L1 block: $(cast block-number --rpc-url "$(rpc_url)" 2>/dev/null || echo unavailable)"
  fi
  echo "L1 verifier: $(recorded_verifier_summary)"
  local tips
  if proc_running sequencer && tips=$(rpc_call "http://127.0.0.1:$(port seq)" node_getChainTips) &&
    [ -n "$(jq -r '.result // empty' <<<"$tips")" ]; then
    jq -r '.result | "L2 tips: proposed block \(.proposed.number), checkpointed block \(.checkpointed.block.number) (checkpoint \(.checkpointed.checkpoint.number)), proven block \(.proven.block.number) (checkpoint \(.proven.checkpoint.number))"' <<<"$tips"
  else
    echo "L2 tips: unavailable"
  fi
  echo "last checkpoint and epoch proof lines:"
  for name in sequencer prover; do
    last_progress_line "$name" 'published checkpoint|checkpoint publish failed|new checkpoint'
    last_progress_line "$name" 'epoch.*(proof|prove|proving)|(proof|prove|proving).*epoch'
  done
}

function cmd_logs {
  [ $# -ge 1 ] || usage
  proc_logs "$@"
}

function tunnel_usage {
  echo "usage: pod_a.sh tunnel <pod B ssh target> [-p <ssh port>] | stop" >&2
  exit 1
}

function cmd_tunnel {
  if [ "${1:-}" = stop ] && [ $# -eq 1 ]; then
    proc_stop tunnel 5
    return
  fi
  local target= ssh_port=
  while [ $# -gt 0 ]; do
    case "$1" in
      -h | --help) usage ;;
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
  command -v ssh >/dev/null || die "ssh is not installed (openssh-client)"

  local ssh_args=(-C -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=15 -o ServerAliveCountMax=3
    -o ExitOnForwardFailure=yes -o StrictHostKeyChecking=accept-new)
  if [ -n "$ssh_port" ]; then
    ssh_args+=(-p "$ssh_port")
  fi
  local out
  out=$(ssh "${ssh_args[@]}" "$target" true 2>&1) ||
    die "cannot ssh to $target${ssh_port:+ (port $ssh_port)}: ${out##*$'\n'}"

  local remote_port=$POD_B_BROKER_PORT forward
  forward=127.0.0.1:$remote_port:127.0.0.1:$(port prover)
  proc_stop tunnel 5
  proc_start tunnel bash -c 'while true; do ssh -N -R "$0" "${@:2}" "$1"; echo "tunnel exited ($?), restarting in 5 s" >&2; sleep 5; done' \
    "$forward" "$target" "${ssh_args[@]}"
  # Probe from pod B's side, through the remote port: only a broker reply, or the forward ending the connection
  # because the broker is not up yet (curl 52 or 56), shows the forward is ours.
  local i listening=0 broker=0 reply rc
  for i in $(seq 20); do
    reply=$(ssh "${ssh_args[@]}" "$target" "curl -s --max-time 5 -H 'content-type: application/json' -d '$broker_probe_body' http://127.0.0.1:$remote_port; rc=\$?; echo; echo curl=\$rc" 2>/dev/null) || reply=
    rc=${reply##*curl=}
    if broker_reply_ok <<<"${reply%curl=*}"; then
      listening=1 broker=1
      break
    elif [ "$rc" = 52 ] || [ "$rc" = 56 ]; then
      listening=1
      break
    fi
    sleep 1
  done
  [ "$listening" -eq 1 ] ||
    { proc_logs tunnel -n 10 >&2 || true; die "the broker does not answer through $target's 127.0.0.1:$remote_port (curl exit ${rc:-?}; is another server on that port?)"; }
  say "tunnel up: $target 127.0.0.1:$remote_port -> this host's broker 127.0.0.1:$(port prover); pod B's default BROKER_URL is http://127.0.0.1:$remote_port"
  if [ "$broker" -eq 0 ]; then
    say "the broker does not answer yet (pod A's prover is not running); the agent retries"
  fi
}

function cmd_reset {
  local yes=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --yes) yes=1 ;;
      *) usage ;;
    esac
    shift
  done
  case "$DATA_DIR" in
    / | "$HOME" | "$BUNDLE_DIR" | "$here" | "$(dirname "$BUNDLE_DIR")") die "refusing to delete $DATA_DIR" ;;
  esac
  [ -e "$DATA_DIR" ] || { say "nothing at $DATA_DIR"; return 0; }
  if [ $yes -eq 0 ]; then
    [ -t 0 ] || die "reset deletes $DATA_DIR; run it on a terminal or pass --yes"
    read -r -p "Stop everything and delete $DATA_DIR? [y/N] " answer
    [ "$answer" = y ] || die "aborted"
  fi
  local name
  for name in $(proc_names); do
    proc_stop "$name" "$anvil_stop_timeout"
  done
  rm -rf "$DATA_DIR"
  say "deleted $DATA_DIR"
}

[ $# -ge 1 ] || usage
sub=$1
shift
case "$sub" in
  setup) cmd_setup "$@" ;;
  l1) cmd_l1 "$@" ;;
  deploy) cmd_deploy "$@" ;;
  start) cmd_start "$@" ;;
  stop) cmd_stop "$@" ;;
  status) cmd_status "$@" ;;
  tunnel) cmd_tunnel "$@" ;;
  logs) cmd_logs "$@" ;;
  reset) cmd_reset "$@" ;;
  *) usage ;;
esac
