# avm-sim-chonk

A verifier of Chonk proofs (Aztec's client IVC proofs) for the AVM simulator's zkVM guests:
`no_std` with `alloc`, no threads, and the field and curve arithmetic of `avm-sim-crypto`, which uses
the zkVMs' precompiles in the guests and arkworks on the host.

It does what bb's `ChonkVerifier<false>` does except the TripleIPA check: the hiding kernel's Oink
and its IO consistency, the merge, the ECCVM, and the joint MegaZK + Translator proof, each reduced
to a KZG pairing check. `reduce` returns the pairing points, the kernel's public inputs, the VK hash
and the TripleIPA claim; `verify` also runs the pairing checks through a `KzgPairingCheck` the
caller provides (`host::ArkworksPairing` with the `host` feature).

## Origin and pin

The code is extracted from [bb-ref](https://github.com/charlielye/bb-ref) at `acae7e3`, a Rust
reimplementation of barretenberg; each module's header names the bb-ref file it follows, and the
relations and verifiers keep bb-ref's names, operation order and form (hence the crate's
`clippy::clone_on_copy` and `clippy::op_ref` allowances), so that bb-ref's later changes can be
ported by diffing those files. What changed from bb-ref: the in-circuit parts of its field and group
traits are gone, inverses come through an `Advisor`, only the hiding kernel's flavor (MegaZK) and
the committed sumcheck are kept, and malformed input is an error instead of a panic.

It matches the Chonk format of aztec-packages `764fd575e2` (`BB_COMMIT`), the last commit to change
`barretenberg/cpp/src/barretenberg` when it was written. `scripts/gen_chonk_vectors.sh` proves the
pinned client flows with the current bb; the tests verify them when `AVM_SIM_CHONK_VECTORS_DIR`
names the output, so a change in bb's proof format shows up as a failing test.

## Features

- `host`: the pairing check on arkworks.
- `stats`: counts of Poseidon2 permutations, MSMs, field inversions and pairing checks (native).
- `trace`: prints every transcript read and challenge (needs `std`), to compare with bb-ref.
