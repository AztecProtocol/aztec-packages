set(DSL_DEPENDENCIES
    chonk
    ultra_honk
    stdlib_sha256
    stdlib_aes128
    stdlib_blake2s
    stdlib_blake3s
    stdlib_keccak
    stdlib_poseidon2
    stdlib_honk_verifier)

barretenberg_module(
    dsl
    ${DSL_DEPENDENCIES}
)
