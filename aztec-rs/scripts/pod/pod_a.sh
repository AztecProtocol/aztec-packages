#!/usr/bin/env bash
# Pod A of the single-node network: anvil as L1, and (later subcommands) the sequencer node and the prover node
# with its broker. It runs from the bundle node_bundle_prepare.sh writes, as <bundle>/scripts/pod_a.sh, on
# Ubuntu 24.04 (a pod, or the dev host).
#
#   pod_a.sh setup [--no-apt]
#   pod_a.sh l1 start|stop|status
#   pod_a.sh deploy
#   pod_a.sh reset [--yes]
#
# Environment: PROFILE=real|fast (real: mainnet timing, 72 s L2 slots and 32-slot epochs; fast: spartan's
# devnet timing, 36 s slots and 8-slot epochs; profiles/*.env, every value overridable by the environment),
# PORT_BASE (default 8000: anvil on 127.0.0.1:8545, the sequencer on 8080 and 8880, the prover on 8081 and
# 8881), DATA_DIR (default $HOME/aztec-pod), BUNDLE_DIR (default: the parent of this script's directory),
# TEST_ACCOUNTS=true (fund the test accounts in genesis, off by default), POD_MNEMONIC. See pod_lib.sh for
# the rest (L1 key indices, the DATA_DIR layout, the process helpers).
#
# setup installs libatomic1, libudev1, libcap2, libtcmalloc-minimal4t64, curl, jq and rsync, as root or with
# sudo (only the missing ones; --no-apt skips it and only checks), then checks glibc is 2.39 or later and
# that the bundle's binaries and the ELF are there and run (no missing libraries, versions printed). It can be
# run again.
#
# l1 start runs anvil on 127.0.0.1 with the profile's L1 slot as its block time (12 s), chain id 31337,
# the osaka hardfork and anvil's default 32 slots per epoch. Its state is $DATA_DIR/anvil/state.json, dumped
# every 60 s and when anvil stops, and loaded when it starts, so that a restart keeps L1 (a kill loses up to
# 60 s). The first l1 start records the profile in $DATA_DIR/profile. Never warp anvil's time: the nodes
# follow the system clock. l1 stop sends SIGTERM and waits for the state dump (up to 2 minutes). l1 status
# shows the process and anvil's block number.
#
# deploy runs `aztec deploy-l1-contracts` with the mock verifier, the sponsored FPC in genesis and the
# profile's settings (committee size 0: any address proposes, no attestations), from L1 key 0. It saves the
# JSON of the addresses to $DATA_DIR/l1-contracts.json and its log to $DATA_DIR/logs/deploy.log. It does
# nothing when l1-contracts.json exists and its registry has code on anvil. A PROFILE that differs from the
# recorded one is refused.
#
# reset stops every process of DATA_DIR and deletes DATA_DIR, after a confirmation prompt (--yes skips it).
set -euo pipefail
here=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
source "$here/pod_lib.sh"

packages=(libatomic1 libudev1 libcap2 libtcmalloc-minimal4t64 curl jq rsync)
binaries=(node anvil forge cast bb noir-execute aztec-epoch-builder aztec)
anvil_save_interval=60
anvil_stop_timeout=120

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
  glibc=$(ldd --version | head -1 | grep -oE '[0-9]+\.[0-9]+$')
  [ "$(printf '%s\n' 2.39 "$glibc" | sort -V | head -1)" = 2.39 ] || die "glibc $glibc, the bundle needs 2.39 or later"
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
    elif [ "$(head -c4 "$path" | tail -c3)" = ELF ] && ldd "$path" 2>&1 | grep -q 'not found'; then
      say "missing libraries of $path:"
      ldd "$path" | grep 'not found' >&2
      failed=1
    fi
  done
  [ -f "$BUNDLE_DIR/elf/chonk-epoch.elf" ] || { say "missing: $BUNDLE_DIR/elf/chonk-epoch.elf"; failed=1; }
  [ -d "$BUNDLE_DIR/tree" ] || { say "missing: $BUNDLE_DIR/tree"; failed=1; }
  [ $failed -eq 0 ] || die "setup check failed"
  say "node $(node --version)"
  say "$(anvil --version | head -1)"
  say "$(forge --version | head -1)"
  say "$(cast --version | head -1)"
  say "bb $(bb --version 2>&1 | head -1)"
  say "aztec $(aztec --version 2>&1 | tail -1)"
  mkdir -p "$DATA_DIR"
  say "setup ok; data in $DATA_DIR"
}

function cmd_l1 {
  [ $# -eq 1 ] || usage
  require_bundle
  case "$1" in
    start)
      load_profile
      if [ ! -f "$DATA_DIR/profile" ]; then
        record_profile
      fi
      mkdir -p "$DATA_DIR/anvil"
      proc_start anvil anvil --host 127.0.0.1 --port "$(port anvil)" --chain-id 31337 --hardfork osaka \
        --block-time "$ETHEREUM_SLOT_DURATION" --accounts 20 --gas-limit 60000000 \
        --state "$DATA_DIR/anvil/state.json" --state-interval "$anvil_save_interval"
      wait_ready anvil 60 cast chain-id --rpc-url "$(rpc_url)"
      say "anvil is up at $(rpc_url), profile $PROFILE, block time ${ETHEREUM_SLOT_DURATION}s"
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
  if [ "${TEST_ACCOUNTS:-false}" = true ]; then
    args+=(--test-accounts)
  fi
  if [ "${AZTEC_TARGET_COMMITTEE_SIZE:-0}" != 0 ]; then
    args+=(--validators "$(address_of $VALIDATOR_INDEX)")
  fi
  mkdir -p "$log_dir"
  local raw=$DATA_DIR/l1-contracts.raw start=$SECONDS
  say "deploying the L1 contracts (profile $PROFILE), log $log_dir/deploy.log"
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
  say "deployed in $((SECONDS - start)) s: registry $registry, rollup $(jq -r .rollupAddress "$out"), saved to $out"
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
  reset) cmd_reset "$@" ;;
  *) usage ;;
esac
