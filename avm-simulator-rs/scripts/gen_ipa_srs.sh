#!/usr/bin/env bash
# Writes the Grumpkin SRS data that the IPA check (crates/avm-sim-ipa) compiles in, to
# crates/avm-sim-ipa/srs (git-ignored), from bb's SRS file: the first 2^15 points of
# grumpkin_g1_v2.flat.dat, checked against bb's pinned SHA-256, in the layout the guests compute
# on. Nothing is written if the directory is up to date. avm-sim-ipa does not build without it.
#
# The SRS file is $CRS_PATH/grumpkin_g1_v2.flat.dat, by default ~/.bb-crs, as bb reads it;
# barretenberg/crs/bootstrap.sh downloads it.
#
# Usage: gen_ipa_srs.sh [<grumpkin_g1_v2.flat.dat>]
set -euo pipefail

root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi

source_file=${1:-${CRS_PATH:-$HOME/.bb-crs}/grumpkin_g1_v2.flat.dat}
if [ ! -f "$source_file" ]; then
  echo "$source_file not found: run barretenberg/crs/bootstrap.sh, or give the file's path" >&2
  exit 1
fi
(cd "$root" && cargo run --quiet --release --locked -p avm-sim-ipa-srs -- \
  "$source_file" "$root/crates/avm-sim-ipa/srs")
