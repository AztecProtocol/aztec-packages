# ZisK recursion guests: verifying ZisK's blake3 proof inside a guest

Three candidates for the inner proof a guest verifies (see `ZISK_RECURSION_PLAN.md`), all measured with
thin LTO, the DMA build, dlmalloc and `ziskemu -m`. The code is merged on `fc/avm-sim-rs` (project
`aztec-rs/`); the crates are `zisk-stark-verifier` (options 1 and 2) and `zisk-pilfflonk-verifier`
(option 3).

## Conclusion

| Guest verifies | Before optimizing | After | Change | ELF (thin LTO) | Input |
| --- | --- | --- | --- | --- | --- |
| 1. Final STARK, `vadcop_final` (FRI) | 20,649,747 | **9,506,869** | -53.9% | 2,673,424 B | 412,768 B |
| 2. Compressed STARK (`--minimal`; STIR, multiproof) | 23,073,846 | **9,817,901** | -57.3% | 1,823,096 B | 248,760 B |
| 3. pilfflonk SNARK | 640,346 | **303,911** | -52.5% | 360,720 B | 7,712 B |

- **Option 3 takes about 30 times fewer steps than either STARK option** (303,911 vs 9.5-9.8 M). It is
  also an order of magnitude under the plan's 2-3.5 M estimate: the estimate used ZisK's own pairing
  (1.4-2.2 M steps in the honk reports), while for this key the pairing check, with the G2 points fixed
  and the final exponentiation replaced by a checked witness, costs 228 k.
- **Compression does not help.** The 12-17 M estimate for option 2 was wrong: unoptimized the compressed
  verifier costs 12% more than the final one, optimized 3% more. STIR's quotient step and the
  multiproof expansion cost what the smaller proof (248,792 vs 412,800 bytes) saves in Merkle paths. The
  only gain is the smaller input. The GPU comparison is between options 1 and 3.
- **Option 3 needs a GPU measurement next.** It saves about 9.2 M guest steps, but its inner proof also
  has to go through Blake3 `recursivef` and the pilfflonk wrap (about 3 s for the wrap by the earlier
  estimate); the pod run should measure those two stages together.
- ZisK's cost estimate (`ziskemu -X`, total): option 1 2,200 M -> 1,246 M (-43%); option 2 2,427 M ->
  1,264 M (-48%); option 3 426 M -> 364 M. Steps fall faster than cost for the STARKs because the
  optimized guests spend a larger share in precompiles and in the fixed base cost (285 M, 23%).
- Every guest reproduces exactly from a freshly written input, its public output equals the native
  verifier's, and a tampered proof panics in each. Public output: the program VK (options 1 and 2); the
  program VK followed by the SHA-256 of the public values, 64 bytes (option 3, which also pins
  `rootCVadcopFinal` to the release constant).

## Options 1 and 2: the STARK verifiers

### Setup

The code of ZisK's `zisk_verifier` 1.4.0-alpha was copied into `aztec-rs/crates/zisk-stark-verifier`
(`proofman-verifier`, the trimmed `proofman-fields`, the two generated blake3 stage modules) so it can
be changed. `no_std` with `alloc`; `unsafe` only for the `blake3f` precompile and the free call's
`csrs`/`csrr` assembly, both on the ZisK target only (elsewhere blake3 is the `blake3` crate and the
inverse is Euclid's). The generated stage modules (`src/blake3/vadcop_final*.rs`) are unmodified apart
from import paths. Each guest links one stage's verifier.

The compressed proof came from `cargo-zisk wrap -p <uncompressed proof> --minimal`: 6 min 09 s, 43.1 GB
peak resident (50 G limit, no OOM kill), 83.0 GB of const trees written to `~/.zisk` (115 files, above
the ~40 GB guideline for those 6 minutes, all deleted afterwards; `~/.zisk` is back to 24 GB). The result
(248,792 bytes with the seed trailer) verifies natively with the same program VK `[8996958355639144401,
13599972763968789587, 16634679497966513966, 3268567568352971061]`; native verification takes 11.5 ms
(15.4 ms for the uncompressed proof).

### Optimizations

Each change measured alone on top of the previous rows. Row 0 is the copied code unchanged.

| # | Change | `zisk-final` | delta | `zisk-final-compressed` | delta |
| --- | --- | --- | --- | --- | --- |
| 0 | Copy in the crate, no change | 20,618,315 | | 22,968,835 | |
| 1 | `cubic_mul`: twelve accumulated base products written out, one reduction per coordinate (it gathered operands into arrays through `try_map`, 406 steps; now about 110) | 13,697,593 | -6,920,722 | 15,706,834 | -7,262,001 |
| 2 | DEEP polynomial: weights `vf1^(G-1-g) vf2^col` folded into one coefficient per column; `1/(x - s_g)` as `adj/n`, `n` the norm from the characteristic polynomial of `s_g`, `1/n` from the modular-inverse free call, checked; no table of denominators (the batch inverted all 120 opening points, 71 are used) | 12,157,299 | -1,540,294 | 14,537,253 | -1,169,581 |
| 3 | `Goldilocks::inverse` (extension inverses, shake check, `z^n - 1`): the checked free call instead of Euclid (~1.5 k steps) | 12,017,312 | -139,987 | 13,528,641 | -1,008,612 |
| 4 | STIR `QuotientContext::apply`: both polynomials over one table of powers of `x` with lazily reduced products; `y^(\|G\|+1)` as `r_comb^(\|G\|+1) x^(\|G\|+1)` | unchanged | | 11,786,971 | -1,741,670 |
| 5 | One-block blake3 node hash (a Merkle node is one 64-byte block; it went through the chunk splitter with a closure per word) | 11,624,073 | -393,239 | 11,339,005 | -447,966 |
| 6 | STIR final polynomial (256 coefficients) at base-field query points by powers and lazy products | unchanged | | 10,568,743 | -770,262 |
| 7 | FRI fold: stack arrays per coset size, const twiddle tables, no product for twiddle one, `1/n` on the result | 10,753,709 | -870,364 | 10,238,736 | -330,007 |
| 8 | DEEP, the one instruction-level round: base-field and extension references split, flat leaf index into one copy of the query's leaves, lazy sum of the group terms | 9,934,085 | -819,624 | 9,819,802 | -418,934 |
| 9 | Binary Merkle path as a loop (a zeroed state, a double loop and copies per level before) | 9,506,888 | -427,197 | 9,817,940 | -1,862 |
| 10 | Each guest links one stage's verifier (ELF 4.30 MB -> 2.67 MB and 1.82 MB) | 9,506,869 | -19 | 9,817,901 | -39 |

Row 1 is the largest gain and not an algorithmic one: `cubic_mul` is called 18,000-26,000 times. Rows 2
to 4 are the checked-advice changes. Row 8 is the instruction-level round (about 4% of the total).

### Where the remaining steps go (`ziskemu -X -S`, plain thin ELFs, inclusive)

Option 1, `zisk-final` (9,506,869):

| Steps | Share | Calls | Function |
| --- | --- | --- | --- |
| 4,352,952 | 45.8% | 51 | `Deep::eval` (85 k per query: 1,122 column references with three lazily reduced products each, 71 groups with a norm, an advised inverse, an adjugate and an extension product) |
| 1,384,347 | 14.6% | 204 | `verify_fold` (6.8 k each) |
| 1,256,079 | 13.2% | 408 | `verify_mt` (778 k of path walking, the rest the 408 leaf hashes) |
| 1,086,972 | 11.4% | 5,604 | `blake3_hash_le64` (193 steps per call) |
| 591,023 | 6.2% | 1 | `Deep::new` |
| 581,799 | 6.1% | 1 | `q_verify` (the constraint check) |
| 445,350 + 413,683 | 4.7% + 4.4% | 3 + 1 | `put_committed` and `prefix_transcript` |
| 397,710 | 4.2% | 3,867 | `blake3_core::Hasher::update` (102 steps per absorbed word) |

Option 2, `zisk-final-compressed` (9,817,901):

| Steps | Share | Calls | Function |
| --- | --- | --- | --- |
| 3,366,180 | 34.3% | 1 | `stir_verify_impl` (`fold_at_query` 2,625,945 of it, 89 calls) |
| 2,706,697 | 27.6% | 41 | `Deep::eval` (66 k per query) |
| 2,647,787 | 27.0% | 1 | `expand_stir_checked` (multiproof expansion; 721,609 of it node hashes) |
| 1,850,533 | 18.8% | 384 | `QuotientContext::apply` (4.8 k each) |
| 504,187 | 5.1% | 89 | `verify_fold` (5.7 k each) |
| 396,344 | 4.0% | 1 | `Deep::new` |
| 353,657 | 3.6% | 1 | `q_verify` |
| 334,339 + 325,199 | 3.4% + 3.3% | 3,255 + 3 | `Hasher::update` (transcript) and `put_committed` |
| 316,733 + 315,228 | 3.2% + 3.2% | 7 + 7 | `Vec::from_iter` and its `map`: copies of proof words into field elements in the multiproof expansion |
| 286,291 | 2.9% | 2 | `QuotientContext::set_ans` (quadratic in \|G\|) |
| 284,000 | 2.9% | 22 | `eval_pol_base` (final polynomial) |
| 255,148 | 2.6% | 454 | extension `inverse` (562 each) |

### Known savings not taken (steps, per guest)

About 2-3 M in total; the work stopped at about 9.5-9.8 M.

- Transcript hashing absorbs one 8-byte word per `Hasher::update` (102 steps a word, through the `u32`
  compression with a pack/unpack around each `blake3f`); a word-oriented absorb saves about 0.3-0.5 M.
- Zero-copy parsing: `Goldilocks` is a `u64`, so a `repr(transparent)` cast makes the proof words views
  instead of copies into `Vec<Vec<Vec<_>>>` and the multiproof's `Split` vectors (about 0.3 M for
  option 2, 0.2 M for option 1).
- STIR quotient over a whole coset at once (fold the coefficients modulo `X^k - 1` and take a size-`k`
  NTT instead of `k` evaluations): about 0.6 M for option 2.
- `expand_stir_checked` carries about 1.9 M of `Vec`, sort and dedup work around its hashes.
- Hints through the guest input instead of free calls (the host sends `t = N/d` per query and group,
  checked by `t d == N`): about 0.9 M for option 1; needs the host to run the DEEP computation.
- The static `verifier_info()` tables (`vec!` of 69-71 groups built at run time).
- A node hash at about 100 steps instead of 193 (canonical conversions and array moves around one
  `blake3f`): about 0.3-0.5 M.

### How every advised value is checked (options 1 and 2)

There is one kind of advice: the inverse of a base-field element from ZisK's free call
`FCALL_UINT256_INV_MOD` (id 21; `a^-1 mod p` on 256-bit operands, `p` the Goldilocks prime), in
`crates/zisk-stark-verifier/src/fields/advice.rs`.

- `checked_inverse(n)`: `None` for zero; otherwise the candidate `i` (the call's low limb, or 0 if it
  reports no inverse) is accepted only if `n * i == 1`. A wrong candidate is a rejection, never a wrong
  value.
- `Goldilocks::inverse` returns zero for zero, as the Euclid reference does, and otherwise
  `checked_inverse`, panicking on a failing candidate. It feeds the extension inverses, STIR's shake
  check, `z^n - 1` and the shift. Natively the candidate is Euclid's and the same check runs.
- DEEP (`src/deep.rs`): per query and group, `n = chi_g(x)` is the norm of `x - s_g` (coefficients
  `e1 = Tr(s)`, `e2 = (e1^2 - Tr(s^2))/2`, `e3 = N(s)` computed once per group), `1/n` is
  `checked_inverse`, and `1/(x - s_g) = adj/n` with the exact adjugate `x^2 + x (s_g - e1) + (s_g^2 -
  e1 s_g + e2)` (Cayley-Hamilton). Nothing but `1/n` is advice. `n = 0` rejects, as the reference
  rejects a zero denominator; the reference's batch also rejects a zero denominator at an unused
  opening point, which is replicated (opening points that are base-field elements are compared with
  `x`, for all opening points).
- The STIR quotient divides by `denom (1 - y)` through `cubic_inv` with the checked base inverse; a zero
  divisor gives zero as in the reference (it cannot occur on a proof that passed the earlier `r_out` and
  domain-disjointness checks).

Everything else is arithmetic identical to the reference: the checks of
`zisk_verifier::verify_saved_words` per stage (stage marker, 69 or 68 publics, canonical publics, leaf
flag and aggregate key, outputs below 2^32, proof length) and the STARK/STIR checks of
`proofman-verifier` (transcript replay, grinding, Merkle paths or multiproof, FRI folds or STIR rounds
and shake check, final polynomial, DEEP consistency, quotient). The claimed `vadcop_final` key and hash
tag after the body are ignored beyond the blake3 tag, as there.

### Tests (options 1 and 2)

- `cargo test --release -p zisk-stark-verifier`: `tests/vectors.rs` takes the proof of each stage
  (`testdata/zisk-recursion/`) and checks the crate and `zisk_verifier` return the same answer on the
  proof and on variants (a word at four places of the proof body, the last public, the program key's
  first word, and the proof checked as the other stage, which both reject). `src/deep_tests.rs` compares
  the DEEP evaluation with the textbook formula on made-up data.
- In the guest: `scripts/zisk.sh execute --program zisk-final[-compressed] --thin-lto --zisk-proof
  <file>` verifies the proof (output equal to the native digest); with one bit flipped it ends with
  `ZisK proof rejected: STARK verification failed`.

## Option 3: the pilfflonk SNARK

### What was built

- `crates/zisk-pilfflonk-verifier` (no_std, features `zisk` and `host`): a step-by-step port of
  `PilfflonkVerifier.sol`. `scripts/gen_from_solidity.py` lifts the key's constants and the qVerifier's
  constraint check (`compute_q`, 189 generated statements) from the Solidity into `src/generated.rs`;
  the rest (challenges, Z_H, inversions, SHPLONK opening, MSM) is hand-written on `aztec-crypto`'s
  `Fr`, `G1` and Keccak. The public input is `sha256(programVK || publicValues || rootCVadcopFinal) mod
  r`, as the adapter computes it. `src/fixed/lines.rs` is generated by `examples/gen_lines.rs` and
  checked by a test (run `cargo fmt` on the crate's generated files and that test fails).
  `host_pairing.rs` is the host side of the guest's pairing check.
- `zisk/program/src/bin/pilfflonk.rs` and `zisk/program/src/pilfflonk_pairing.rs`: the guest.
- `aztec-zisk` (`zisk/script`): `--pilfflonk-proof <json>`; `scripts/zisk.sh --program pilfflonk`.
- `aztec-crypto`: `Fr::mul_add` (one `arith256_mod` call in ZisK, a multiplication and an addition
  elsewhere) and the export of `G1Adder`.

The input is the release's sample proof (`l1-contracts/test/vendor/zisk/blake3_pilfflonk.json`) in four
frames: the program VK (32 B), the public values (512 B), the proof (6,752 B) and the host's pairing
witness (384 B).

Run: `scripts/zisk.sh execute --program pilfflonk --thin-lto --pilfflonk-proof
../l1-contracts/test/vendor/zisk/blake3_pilfflonk.json [--steps-only]`.

### Optimizations

| # | Change | Steps | delta |
| --- | --- | --- | --- |
| 0 | First port | 640,346 | |
| 1 | `mul_add` for every addition of a product in the generated qVerifier | 624,329 | -16,017 |
| 2 | `mul_add` in the Horner chains, Lagrange sums and E's accumulation | 616,305 | -8,024 |
| 3 | Miller loop on the key's fixed G2 points: their 91 lines each compiled in (no hinted lines, tangent or chord checks, twist arithmetic); ZisK's final exponentiation kept | 529,580 | -86,725 |
| 4 | Final exponentiation replaced by a checked witness (below) | 389,267 | -140,313 |
| 5 | The witness's exponent `6x+2` by its NAF (22 digits) with compressed squarings | 380,219 | -9,048 |
| 6 | MSM: width-4 windows on the curve precompile instead of `aztec-crypto`'s width-5 NAF Straus | 303,911 | -76,308 |

Row 4's delta is measured on row 3's build. Not done, for being small: skipping the first Miller
iteration, where `f = 1` (~1.5 k), and a witness for `f^-1` (~3 k).

### Where the remaining 303,911 steps go (`ziskemu -X -S`, plain ELF)

| Part | Steps | Share |
| --- | --- | --- |
| Pairing check | 228,422 | 75.2% |
| of it, Miller loop (63 Fp12 squarings ~66 k, 182 line evaluations and sparse products 85.9 k) | ~152 k | 50% |
| of it, residue check (65 compressed cyclotomic squarings 20.4 k, 27 Fp12 products 36.4 k, decompressions, Frobenius, the easy part) | ~76 k | 25% |
| MSM (14 terms, 950 curve additions, 265 doublings) | 28,277 | 9.3% |
| `compute_q` (~750 field multiplications) | 26,718 | 8.8% |
| Transcript (6 Keccak squeezes, 54 `keccak` calls) | 5,699 | 1.9% |
| Horner chains, powers, validation, SHA-256, the rest | ~14 k | 4.6% |

Top functions (inclusive): `ZiskPairing::check` 228,422; `multiply_by_line` 85,904 (182 calls);
`mul_fp6_bn254` 69,419 (211 calls); `mul_fp12_bn254` 36,396 (27); `msm::<14>` 28,277; `compute_q` 26,718;
`square_cyclo_bn254` 20,410 (65). Precompile calls: `dma_xmemcpy` 101,219 (33% of the steps: the
copies of ZisK's Fp2, Fp6 and Fp12 library, one step each), `bn254_complex_mul/add/sub` 6,615/5,678/2,140,
`bn254_curve_add/dbl` 950/265, `arith256_mod` 1,170, `keccak` 54, `sha256` 19. Before optimization: pairing
464.5 k (Miller 240.9 k, final exponentiation 223.2 k), MSM 104.6 k, `compute_q` 42.7 k.

### How every advised value is checked (option 3)

- The verifier itself needs no field inversion: the proof carries `inv` and `invZh`. `invZh` is checked
  by `(xi^N - 1)·invZh = 1`; `inv` by `inv·A·B = 1`, where `A` is the product of the ten denominators and
  `B = G·xi^216·A·Z_T0` (the Solidity's closed form). The ten inverses come from `inv·B` by one batch
  inversion whose seed that check validates, and every `Z_T` is checked non-zero.
- Pairing witness `c` (the one new advised value, 48 limbs from the host, in the input). With `f` the
  Miller loop output, `m = f^((p^6-1)(p^2+1))` lies in the cyclotomic subgroup `G` of order `Φ12(p) =
  r·d`, and `f^((p^12-1)/r) = m^d`. The guest checks that `c` has canonical coordinates and is non-zero,
  that `c ∈ G` (`c^(p^4)·c = c^(p^2)`, so `c^Φ12(p) = 1`), and that `c^(6x+2)·c^p·c^(p^3) = m·c^(p^2)`,
  that is `m = c^λ` with `λ = 6x+2+p-p²+p³`. `λ` is a multiple of `r`, so `m^d = (c^λ)^d = 1`: whatever `c`
  the host supplies, acceptance implies the final exponentiation's own acceptance. Completeness:
  `gcd(λ, d) = 1`, so every `m` with `m^d = 1` has such a `c`, which the host computes as `m^(λ^-1 mod d)`
  (checked numerically and on the sample). A zero `f` is rejected.
- zisklib's own hints (the `1/yp` of each pairing point, the Fp2 inverses of `inv_fp12` and of the
  decompression) carry its own checks (product equals one, canonical result).
- The compiled-in lines are constants, not advice: `committed_lines_are_current` regenerates them, and
  two tests check them against arkworks' pairing for `[1]₂` and `[X]₂`.
- The MSM has no advice; additions with equal x-coordinates fall back to the general addition.

### Tests (option 3)

Native, release mode (`cargo test --release -p zisk-pilfflonk-verifier --features host`): 15 tests.

- `sample_proof_verifies` (the release's sample; arkworks pairing).
- Rejected: a changed byte of a commitment, of the first evaluation, of a middle evaluation, of `inv` and
  of `invZh`; a changed public value; a changed program VK; wrong lengths; `[W']` replaced by another
  curve point, which only the pairing notices (`Error::Pairing`).
- Pairing: the committed lines are current; fixed-line Miller loops give arkworks' pairings with `[1]₂`
  and `[X]₂`; the sample has a witness satisfying `m = c^λ`, `c ∈ G`; a failing pairing has none; the NAF
  digits add up to `6x+2`.
- MSM: equal to `aztec-crypto`'s on repeated, opposite and infinite points and scalars 0, 1, -1, small and
  large; cancelling terms give the identity.

In the guest: the sample runs to completion (output equal to the native digest). A changed evaluation
(`Inv`), a changed public value (`InvZh`), a flipped byte of the witness (`Pairing`) and `[W']` replaced
by another curve point (`Pairing`) all panic.

## Not done, failed, skipped

- Nothing failed; `wrap --minimal` worked at the first run.
- Options 1-2: the savings listed above were not taken. `zisk.sh check` (the guests' dependency-drift
  check against the workspace) was not run; the lockfiles were updated by `cargo` and the guests build
  and run. `ziskemu -X -S` on the lines-ELF of the compressed guest lost its call stack ("STACK
  MISMATCH"); the function tables come from the plain ELF, which has it.
- Option 3: the JS pilfflonk verifier was not run (`~/.zisk/zisk/pilfflonk-js` has no `node_modules` and
  the release's vkey JSON is not in `~/.zisk`); the port is checked against the Solidity (its constants and
  qVerifier are lifted mechanically) and the sample. zisklib's Fp6/Fp12 code is 100 k+ of the steps;
  re-implementing it on the complex precompiles directly could save perhaps a fifth of the total, which is
  more than the one round of instruction-level tuning the plan allows. Tuning `Fr` multiplications
  (~30 steps per `arith256_mod` call) was not attempted.
- No proof was made for any option, no GPU numbers, no proof of a guest under the Poseidon1 key and
  no fflonk wrap. No fat-LTO and no `--no-dma`
  builds (thin LTO only, about 2% above fat for other guests here).
- The merged tree was checked natively (workspace build and the crates' release tests); the guests were
  not rebuilt or re-measured after the merge, so the step counts above are the ones measured on the
  separate branches.

## Resources used

| Job | CPUs | Memory | Disk | Time |
| --- | --- | --- | --- | --- |
| `cargo-zisk wrap --minimal` | 0-15,96-111 (32 threads) | 43.1 GB resident, 50 G limit | +83.0 GB in `~/.zisk`, removed | 6 min 09 s |
| Guest builds, options 1-2 (thin LTO, ~25) | same, `CARGO_BUILD_JOBS=32` | a few GB | worktree `zisk/program/target` 5.9 GB, `target` 0.6 GB | ~45-60 s each |
| Guest builds and runs, option 3 | 16-31,112-127, 32 jobs | 680 MB largest process | 3.4 GB in the worktree | 53.5 s per rebuild plus run |
| `ziskemu -m` / `-X -S` | same | small | | 1-3 s |

Step counts do not depend on host load (130-220 during option 3's runs).

## Commits

Merged on `fc/avm-sim-rs` from branches `worktree-agent-a801217cce5d63a5f` (options 1-2, 13 commits on
top of `9c794b0752`) and `worktree-agent-aeed6212497a44c9d` (option 3, 7 commits), then
`013050ac7c` (merge) and `5a7cf553b9` (rename `zisk-pilfflonk` to `zisk-pilfflonk-verifier`). The steps
are in the commit messages.

Options 1-2: `dec720c05a` `zisk-final` guest, `aztec-zisk --zisk-proof`, `zisk.sh --program
zisk-final|zisk-final-compressed` (20,649,747 steps); `f56120da0a` `zisk-stark-verifier` crate (copy),
the `zisk-final-compressed` guest and the test vectors; `47ab364515`, `3e56014504`, `90f5e4acdd`,
`de40294eec`, `920cc57b5c`, `de66c90f51`, `9ace1c3ce7`, `35b42079b4`, `f2925434d0`, `a5905d7654` for
table rows 1-10; `01508850bf` format.

Option 3: `5eccfb36df` native verifier crate; `92e5c81a39` guest, 640,346 steps; `11e19c967e`,
`86369368d6`, `8f9b43a942`, `814889bdf8` for the optimization rows; `46c66b5577` test for `[X]₂`'s lines.
