# aztec-honk

A verifier of UltraHonk rollup proofs with a Keccak transcript (bb's `UltraKeccakFlavor` with
`RollupIO`, made by `bb prove --scheme ultra_honk --oracle_hash keccak --ipa_accumulation`) for
Aztec's zkVM guests: `no_std` with `alloc`, and the field, curve and Keccak code of
`aztec-crypto`, which uses the zkVMs' precompiles in the guests.

It does what bb's `UltraVerifier_<UltraKeccakFlavor, RollupIO>::verify_proof` does except the IPA
check: Oink, the sumcheck and Shplemini, reduced to a KZG pairing check that is aggregated with the
one the proof's public inputs carry. `reduce` returns the pairing points, the circuit's public
inputs, the VK hash, the deferred IPA claim and the IPA proof (not read); `verify` also runs the
pairing check through a `KzgPairingCheck` the caller provides (`aztec-chonk`'s
`host::ArkworksPairing` with the `host` feature). `batch::verify_encoded` verifies a batch with one
pairing check, as the guests do.

## Origin and pin

The verifier follows bb's native one and the Solidity verifier of the same flavor
(`barretenberg/sol/src/honk`), which carries no IPA claim but is otherwise the same protocol; the
relations are transcribed from its `Relations.sol`. It reuses `aztec-chonk`'s field and group
traits, the codec of the public inputs' pairing points and IPA claim, and the pairing check.

It matches the proof format of aztec-packages `7e37790c46` (`BB_COMMIT`), the commit that made bb
prove this flavor. `scripts/gen_honk_vectors.sh` proves the Chonk wrapper circuits of `noir/` with
the current bb; the tests verify the committed output in `testdata/honk`.

## Features

- `host`: the pairing check on arkworks.
- `stats`: counts of Keccak-f permutations, MSMs, field inversions and pairing checks (native).
- `trace`: prints every transcript read and challenge (needs `std`), to compare with bb.
