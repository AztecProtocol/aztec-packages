// NOTE_HASH_NODE(left, right) through the pq1-fr hint, in public bytecode. Calldata: [mode, left, right, expected];
// mode 0 hashes with the oracle (BLAKE3COMPRESSION), mode 1 with the pure-Noir compression. Reverts unless the hash
// equals `expected`.
mod pq1;
mod pq1_ref;

contract H4 {
    #['abi_public]
    unconstrained fn public_dispatch(mode: Field, left: Field, right: Field, expected: Field) {
        // K_NOTE_HASH_NODE as two little-endian 128-bit halves.
        let k = [0x8f0ae3b8c1d40ff0e2132d76a051a4c6, 0x0835d63afbababbe83c1e475da919a1e];
        let h = if mode == 0 {
            crate::pq1::__pq1_fr_hash_hint(k[0], k[1], [left, right])
        } else {
            crate::pq1_ref::__pq1_fr_hash_hint(k[0], k[1], [left, right])
        };
        assert(h == expected);
    }
}
