#!/usr/bin/env bash
# Runs the workspace tests on the host. Corpus parity tests run when AVM_SIM_CORPUS_DIR is set.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi

# The IPA check compiles in SRS data that is not committed.
./scripts/gen_ipa_srs.sh
# The test profile keeps overflow checks on.
cargo test --locked
