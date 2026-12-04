# pq1-fr BLAKE3 hashes for the world-state trees (header-only, plus the C ABI used by native-packages/wsdb).
barretenberg_module(crypto_pq1fr crypto_blake3s ecc)
set_target_properties(crypto_pq1fr_objects PROPERTIES POSITION_INDEPENDENT_CODE ON)
