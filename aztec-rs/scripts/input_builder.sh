#!/usr/bin/env bash
# Builds and runs the input builder of a guest program, which makes the program's input file from
# the program's raw inputs (proofs, keys, transactions).
#
#   input_builder.sh <program> <input builder options>
#
# The builder is the binary <program>-input-builder (input-builders/), and its options (--help)
# are the program's own, such as `--run <run.bin> --seed <seed.bin>`, with -o <input file> for the file it
# writes and --expected-output <file> for the public output the guest must commit, which
# zisk.sh execute and prove take as --input and --expected-output. For example:
#
#   input_builder.sh pilfflonk --pilfflonk-proof proof.json -o input.bin --expected-output out.bin
#   zisk.sh execute --program pilfflonk --input input.bin --expected-output out.bin
#
# Paths are relative to the caller's directory. The builders that check IPA proofs link SRS data,
# which is not committed: a build without it fails and says to run gen_ipa_srs.sh.
set -euo pipefail
root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")

if [ $# -lt 1 ]; then
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
fi
program=$1
shift

if [ -f "$HOME/.cargo/env" ]; then
  source "$HOME/.cargo/env"
fi
(cd "$root" && cargo build --release --locked --bin "$program-input-builder")
exec "$root/target/release/$program-input-builder" "$@"
