//! pq1-fr protocol hash (bake `aztec_state/pq1fr/SPEC.md`):
//!   H_D(x_1..x_n) = T253(BLAKE3.keyed_hash(K_D, LE32(x_1) || .. || LE32(x_n))),  H_D() = 0,
//! K_D = BLAKE3("aztec-pq/fr1/" || D), T253 = the digest's low 253 bits.
//!
//! !!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!
//! SOUND ONLY UNDER THE noir2lean BACKEND (Noir ACIR -> leanVM zkDSL). `pq1_fr_hash` adds NO constraints: its output
//! is the unconstrained result of `__pq1_fr_hash_hint`. noir2lean recognises the Brillig call to that function by its
//! name and constrains it with the VM's BLAKE3 opcode (inputs checked < r, constant key, T253 by one MULMOD row).
//! Under any other ACIR backend (barretenberg etc.) the output is a FREE witness and every hash is forgeable.
//! !!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!
//!
//! Swapping the hash spec is a change to `__pq1_fr_hash_hint` (and the backend's lowering) only.
//! The key must be a compile-time constant (noir2lean refuses a non-constant key).

/// The pq1-fr hash of `inputs` under the domain key `key = [lo, hi]` (the 32-byte key's little-endian 128-bit halves).
/// NO CONSTRAINTS HERE: see the module comment. Only sound when compiled with noir2lean.
pub fn pq1_fr_hash<let N: u32>(key: [Field; 2], inputs: [Field; N]) -> Field {
    if N == 0 {
        0
    } else {
        // Safety: constrained by the noir2lean backend (the VM BLAKE3 intrinsic), not by this circuit.
        unsafe {
            __pq1_fr_hash_hint(key[0], key[1], inputs)
        }
    }
}

/// The intrinsic. noir2lean matches this exact Brillig function name; do not rename or inline it.
pub unconstrained fn __pq1_fr_hash_hint<let N: u32>(key_lo: Field, key_hi: Field, inputs: [Field; N]) -> Field {
    pq1_fr_hash_len(key_lo, key_hi, inputs, N)
}

/// Unconstrained variable-length form (the first `len` inputs), for unconstrained callers (e.g. BoundedVec args).
pub unconstrained fn pq1_fr_hash_len<let N: u32>(
    key_lo: Field,
    key_hi: Field,
    inputs: [Field; N],
    len: u32,
) -> Field {
    if len == 0 {
        0
    } else {
        let key = key_words(key_lo, key_hi);
        let d = b3_keyed_fields(key, inputs, len);
        t253(d)
    }
}

global IV: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
global MSG_PERM: [u32; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
global CHUNK_START: u32 = 1;
global CHUNK_END: u32 = 2;
global PARENT: u32 = 4;
global ROOT: u32 = 8;
global KEYED_HASH: u32 = 16;

use std::ops::WrappingAdd;

unconstrained fn rotr(x: u32, n: u32) -> u32 {
    (x >> n) | (x << (32 - n))
}

unconstrained fn g(v: &mut [u32; 16], a: u32, b: u32, c: u32, d: u32, x: u32, y: u32) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = rotr(v[d] ^ v[a], 16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = rotr(v[b] ^ v[c], 12);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = rotr(v[d] ^ v[a], 8);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = rotr(v[b] ^ v[c], 7);
}

/// BLAKE3 compression: the first 8 output words (the chaining value / digest), `v[i] ^ v[i + 8]`.
///
/// One foreign call: in public code avm-transpiler turns it into the AVM's BLAKE3COMPRESSION opcode (one instruction
/// per 64-byte block, in place of hundreds of u32 ops); in private code the PXE's oracle handler answers it during
/// witness generation, and noir2lean, which constrains `__pq1_fr_hash_hint` as a whole with the VM's BLAKE3 opcode,
/// never looks inside it.
unconstrained fn compress(cv: [u32; 8], block: [u32; 16], counter: u64, block_len: u32, flags: u32) -> [u32; 8] {
    blake3_compression_oracle(cv, block, [counter as u32, (counter >> 32) as u32, block_len, flags])
}

/// `params` = [counter_lo, counter_hi, block_len, flags]. avm-transpiler matches this oracle name and argument shape
/// ([u32; 8], [u32; 16], [u32; 4]) -> [u32; 8]; do not change either.
#[oracle(aztec_blake3Compression)]
unconstrained fn blake3_compression_oracle(cv: [u32; 8], block: [u32; 16], params: [u32; 4]) -> [u32; 8] {}

/// BLAKE3 compression in Noir: the first 8 output words (the chaining value / digest). The reference for the
/// `aztec_blake3Compression` oracle, which every hasher here calls instead.
unconstrained fn compress_reference(cv: [u32; 8], block: [u32; 16], counter: u64, block_len: u32, flags: u32) -> [u32; 8] {
    let mut v: [u32; 16] = [0; 16];
    for i in 0..8 {
        v[i] = cv[i];
    }
    v[8] = IV[0];
    v[9] = IV[1];
    v[10] = IV[2];
    v[11] = IV[3];
    v[12] = counter as u32;
    v[13] = (counter >> 32) as u32;
    v[14] = block_len;
    v[15] = flags;
    let mut m = block;
    for r in 0..7 {
        g(&mut v, 0, 4, 8, 12, m[0], m[1]);
        g(&mut v, 1, 5, 9, 13, m[2], m[3]);
        g(&mut v, 2, 6, 10, 14, m[4], m[5]);
        g(&mut v, 3, 7, 11, 15, m[6], m[7]);
        g(&mut v, 0, 5, 10, 15, m[8], m[9]);
        g(&mut v, 1, 6, 11, 12, m[10], m[11]);
        g(&mut v, 2, 7, 8, 13, m[12], m[13]);
        g(&mut v, 3, 4, 9, 14, m[14], m[15]);
        if r < 6 {
            let mut p: [u32; 16] = [0; 16];
            for i in 0..16 {
                p[i] = m[MSG_PERM[i]];
            }
            m = p;
        }
    }
    let mut out: [u32; 8] = [0; 8];
    for i in 0..8 {
        out[i] = v[i] ^ v[i + 8];
    }
    out
}

/// A Field as 8 little-endian u32 words of its 32-byte LE encoding.
unconstrained fn field_words(x: Field) -> [u32; 8] {
    // x < r < 2^254, so hi < 2^126. Two casts instead of a 32-byte decomposition: in public code this is the
    // dominant cost of a hash once the compression is one AVM instruction (h4b-measure.md: 1,387 of 1,545 instr).
    let lo = x as u128;
    let hi = ((x - (lo as Field)) / 340282366920938463463374607431768211456) as u128;
    [
        lo as u32, (lo >> 32) as u32, (lo >> 64) as u32, (lo >> 96) as u32,
        hi as u32, (hi >> 32) as u32, (hi >> 64) as u32, (hi >> 96) as u32,
    ]
}

unconstrained fn key_words(lo: Field, hi: Field) -> [u32; 8] {
    let l = field_words(lo);
    let h = field_words(hi);
    [l[0], l[1], l[2], l[3], h[0], h[1], h[2], h[3]]
}

/// Chaining value of chunk `c` (fields 32c .. min(32c + 32, len)); `root` when it is the only chunk.
unconstrained fn chunk_cv<let N: u32>(key: [u32; 8], inputs: [Field; N], len: u32, c: u32, root: bool) -> [u32; 8] {
    let start = 32 * c;
    let mut end = start + 32;
    if end > len {
        end = len;
    }
    let nf = end - start;
    let nb = (nf + 1) / 2;
    let mut cv = key;
    for i in 0..nb {
        let a = field_words(inputs[start + 2 * i]);
        let mut b: [u32; 8] = [0; 8];
        let mut blen = 32;
        if 2 * i + 1 < nf {
            b = field_words(inputs[start + 2 * i + 1]);
            blen = 64;
        }
        let block = [
            a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ];
        let mut flags = KEYED_HASH;
        if i == 0 {
            flags |= CHUNK_START;
        }
        if i + 1 == nb {
            flags |= CHUNK_END;
            if root {
                flags |= ROOT;
            }
        }
        cv = compress(cv, block, c as u64, blen, flags);
    }
    cv
}

unconstrained fn parent_cv(key: [u32; 8], l: [u32; 8], r: [u32; 8], root: bool) -> [u32; 8] {
    let mut block: [u32; 16] = [0; 16];
    for k in 0..8 {
        block[k] = l[k];
        block[8 + k] = r[k];
    }
    let mut flags = KEYED_HASH | PARENT;
    if root {
        flags |= ROOT;
    }
    compress(key, block, 0, 64, flags)
}

/// Standard BLAKE3 keyed hash of LE32(inputs[0..len]), exact length, tree mode past one 1024-byte chunk (32 Fields).
unconstrained fn b3_keyed_fields<let N: u32>(key: [u32; 8], inputs: [Field; N], len: u32) -> [u32; 8] {
    let nchunks = (len + 31) / 32;
    if nchunks == 1 {
        chunk_cv(key, inputs, len, 0, true)
    } else {
        // The reference incremental algorithm: a CV stack merged by the trailing zeros of the chunk count.
        let mut stack: [[u32; 8]; 54] = [[0; 8]; 54];
        let mut sp: u32 = 0;
        for c in 0..nchunks - 1 {
            let mut cv = chunk_cv(key, inputs, len, c, false);
            let mut total = (c + 1) as u64;
            while (total & 1) == 0 {
                sp -= 1;
                cv = parent_cv(key, stack[sp], cv, false);
                total >>= 1;
            }
            stack[sp] = cv;
            sp += 1;
        }
        let mut out = chunk_cv(key, inputs, len, nchunks - 1, false);
        while sp > 0 {
            sp -= 1;
            out = parent_cv(key, stack[sp], out, sp == 0);
        }
        out
    }
}

/// The digest's low 253 bits as a Field (< 2^253 < r).
unconstrained fn t253(d: [u32; 8]) -> Field {
    let mut acc: Field = 0;
    for j in 0..8 {
        let i = 7 - j;
        let mut w = d[i];
        if i == 7 {
            w &= 0x1fffffff;
        }
        acc = acc * 4294967296 + (w as Field);
    }
    acc
}

