#!/usr/bin/env bash
# Use ci3 script base.
"$(git rev-parse --show-toplevel)/bootstrap.sh" init || exit 1
source $(git rev-parse --show-toplevel)/ci3/source_bootstrap

hash=$(hash_str $(cache_content_hash .rebuild_patterns))

export RUSTFLAGS="-Dwarnings"

function build {
  echo_header "avm-simulator-rs build"
  artifact=avm-simulator-rs-$hash.tar.gz
  if ! cache_download $artifact; then
    denoise "./scripts/gen_ipa_srs.sh"
    denoise "cargo build --release --locked"
    denoise "cargo fmt --check"
    denoise "cargo clippy --locked --all-targets"
    denoise "./scripts/gen_constants.sh --check"
    denoise "./scripts/gen_tx_base_vks.sh --check"
    cache_upload $artifact target/release/avm-sim
  fi
}

function test_cmds {
  echo "$hash avm-simulator-rs/scripts/run_tests.sh"
}

function test {
  echo_header "avm-simulator-rs test"
  test_cmds | filter_test_cmds | parallelize
}

case "$cmd" in
  "")
    build
    ;;
  "hash")
    echo $hash
    ;;
  *)
    default_cmd_handler "$@"
    ;;
esac
