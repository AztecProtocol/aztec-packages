# Review of the Honk verifier guest for ZisK steps: report

2026-11-21. Branch `worktree-agent-ab2e9da54399ad0f1` (worktree
`/mnt/user-data/facundo/aztec-packages/.claude/worktrees/agent-ab2e9da54399ad0f1`), seven local
commits on top of `ff7a55115f` (the tip of `fc/avm-sim-rs`), none pushed. Every number is
**measured** (a ziskemu or SP1 executor run, or a native test) unless it says **estimated**.
Every run's public output equals the native run's.

The three measurements: `--program honk` on 16 copies of `testdata/honk/private-only` ("priv16")
and of `testdata/honk/public` ("pub16"), and `--program epoch` on `corpus/epoch-32` (39
transactions). "Cost" is ZisK's cost estimate, variable part (the total adds a fixed 285.2 M).
Curve calls are `bn254_curve_add` / `bn254_curve_dbl`.

## Result

**ZisK thin LTO** (the build of the loop):

| | Before (`ff7a55115f`) | After (`6ea3a58b2f`) | Change |
| --- | --- | --- | --- |
| priv16 steps | 10,089,304 | 5,137,415 | −49.1% |
| priv16 `arith256_mod`; curve add / dbl; keccak; free calls | 76,753; 24,319 / 1,012; 6,505; 412 | 77,521; 20,364 / 726; 6,505; 412 | |
| priv16 cost | 1,457,646,830 | 932,238,835 | −36.0% |
| pub16 steps | 13,869,193 | 7,014,530 | −49.4% |
| pub16 `arith256_mod`; curve add / dbl; keccak; free calls | 124,849; 24,410 / 1,012; 12,169; 412 | 127,729; 20,409 / 735; 12,169; 412 | |
| pub16 cost | 2,082,632,746 | 1,384,535,074 | −33.5% |
| epoch-32 steps | 62,610,112 | 47,460,200 | −24.2% |
| epoch-32 `arith256_mod`; curve add / dbl; keccak; free calls | 1,435,196; 58,842 / 1,725; 23,366; 1,488 | 1,434,323; 43,299 / 498; 23,366; 1,488 | |
| epoch-32 cost | 8,444,100,872 | 6,867,237,198 | −18.7% |
| one private-only proof alone | not measured | 917,547 | |
| one public proof alone | not measured | 1,033,400 | |

The brief's reference for epoch-32 was 62,610,512; this worktree's build of the same commit gave
62,610,112 (400 fewer) with the same public output. Not investigated; the checkout path, which
panic-location strings embed, differs.

**ZisK default build** (fat LTO, `zisk.sh execute` without `--thin-lto`). "Before" is the
sources of `ff7a55115f` (`crates/` checked out from it, then restored), built the same way:

| | Before | After | Change |
| --- | --- | --- | --- |
| priv16 steps | 9,929,249 | 4,999,623 | −49.6% |
| priv16 cost | 1,445,468,686 | 921,895,817 | −36.2% |
| pub16 steps | 13,705,756 | 6,827,251 | −50.2% |
| pub16 cost | 2,070,293,629 | 1,371,088,829 | −33.8% |
| epoch-32 steps | 60,942,887 | 45,784,081 | −24.9% |
| epoch-32 cost | 8,311,700,013 | 6,735,124,839 | −19.0% |

Precompile calls are the same in both builds; the default build differs only in steps and cost.

**SP1** epoch-32 (`sp1.sh execute --program epoch`, executor with profiling): **125,477,145
cycles** after, against the brief's recorded 139,009,334 (−9.7%; the recorded number is from an
earlier commit, and `ff7a55115f` itself was not run); public values equal to the native digest;
`UINT256_MUL` 1,342,666, `BN254_ADD` 43,299, `BN254_DOUBLE` 498, `KECCAK_PERMUTE` 23,366. SP1
did not regress.

## The optimizations

ZisK thin LTO, measured; each commit's message has the same numbers.

| # | Commit | What | priv16 | pub16 | epoch-32 | Needs |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `682ddc1496` | **Public-input delta as products of consecutive shifts.** With `g = γ/β` and `y_i = x_i/β`, bb's factors are `β(k_n + i + y_i)` and `−β(k_d + i − y_i)`; the powers of `β` cancel to `(−1)^n`, and a zero input (93% of them) multiplies each product by the next shift `k + i`, kept unreduced so the next one is a low-limb increment. In ZisK each such factor is one `ARITH256_MOD` whose parameters stay in memory (`avm_sim_crypto::rising::RisingProduct`). `β = 0` takes bb's formula as it is | 10,089,304 → 8,802,596 (−12.8%) | 13,869,193 → 11,098,805 (−20.0%) | 62,610,112 → 57,328,514 (−8.4%) | |
| 2 | `723f1fcb25` | **BN254 G1 additions and doublings in place in ZisK**: `G1` is `repr(C)` of two `repr(transparent)` `Fq` (the precompile's layout), with `add_assign`/`double_assign`; an MSM's accumulator is no longer copied into a buffer, out and back per operation | 8,802,596 → 7,890,046 (−10.4%) | 11,098,805 → 10,182,927 (−8.3%) | 57,328,514 → 55,139,650 (−3.8%) | |
| 3 | `9bdd1d7b65` | **The pairing MSMs by the bucket method** (`msm::msm_buckets`): signed 7-bit digits read in place window by window, no tables, no ordering of digits; chosen over Straus's method when cheaper. A batch's P0 takes 12% fewer curve additions and none of Straus's per-digit bookkeeping | 7,890,046 → 6,020,281 (−23.7%) | 10,182,927 → 8,253,691 (−18.9%) | 55,139,650 → 49,978,939 (−9.4%) | 2 |
| 4 | `9f2547a8b9` | **Keccak absorption of whole blocks** as fixed-length runs of 17 lanes (see the note below) | 6,020,281 → 5,737,559 (−4.7%) | 8,253,691 → 7,615,497 (−7.7%) | 49,978,939 → 48,819,157 (−2.3%) | |
| 5 | `5b43cc2104` | **Sumcheck rounds without inversions**: a round's univariate at `u` is `Σ_j v_j·w_j·Π_{k≠j}(u − k)`, constant weights and prefix/suffix products, ~38 multiplications per round instead of ~49 plus 8 batch-inverted elements; no special case for `u` in the domain | 5,737,559 → 5,441,047 (−5.2%) | 7,615,497 → 7,317,769 (−3.9%) | 48,819,157 → 48,096,245 (−1.5%) | |
| 5a | `a17830db56` | Test only: clippy's `needless_range_loop` in commit 5's test helper (found after committing; not amended) | | | | 5 |
| 6 | `6ea3a58b2f` | **Bucket additions without point-at-infinity checks**: a flag per bucket; an empty bucket takes its first point as it is, and an addition into a filled one goes through `MsmPoint::add_finite_assign` (new, default via `add_assign`), which for G1 in ZisK checks only x-equality | 5,441,047 → 5,137,415 (−5.6%) | 7,317,769 → 7,014,530 (−4.1%) | 48,096,245 → 47,460,200 (−1.3%) | 3 |

Calls and cost along the way (priv16 `arith256_mod`; priv16 curve add; variable cost in G of
priv16, pub16, epoch-32):

| After | priv16 `arith256_mod` | priv16 curve add / dbl | priv16 | pub16 | epoch-32 |
| --- | --- | --- | --- | --- | --- |
| before | 76,753 | 24,319 / 1,012 | 1.458 | 2.083 | 8.444 |
| 1 | 81,793 | 24,319 / 1,012 | 1.343 | 1.830 | 7.958 |
| 2 | 81,793 | 24,319 / 1,012 | 1.231 | 1.718 | 7.691 |
| 3 | 81,793 | 20,364 / 726 | 1.023 | 1.505 | 7.118 |
| 4 | 81,793 | 20,364 / 726 | 0.998 | 1.451 | 7.018 |
| 5 | 77,521 | 20,364 / 726 | 0.965 | 1.417 | 6.936 |
| 6 | 77,521 | 20,364 / 726 | 0.932 | 1.385 | 6.867 |

**No commit lowered steps and raised the cost estimate.** Commit 1 adds calls (+5,040 on priv16:
a nonzero input now takes five multiply-adds instead of two) and still lowers the cost, since each
zero input loses about 75 steps and no call. Free calls rose by 16 with commit 1 (one advised
`1/β` per proof) and fell by 16 with commit 5 (sumcheck's batched inversion gone).

**A proof alone:** commit 3 took one private-only proof from 1,107,588 to 1,005,232 steps (−9.2%;
its P0 of 60 terms goes to buckets, its P1 of 2 terms stays with Straus). At the end it is 917,547.

**Notes on the commits.**
- **Commit 4 is the one nearest to low-level work.** The function-level profile put Keccak
  absorption at about 35 steps per 32-byte word (14% of priv16), and whole-block absorption is a
  structural choice, but its gain comes from the compiler unrolling a run of fixed length, which I
  confirmed in ziskemu's instruction counts before the instruction to stay at function level. It
  is 12 lines in `Keccak256Lanes::update` and independent of every other commit; drop it if that
  does not fit the brief.
- **Commit 3's choice between the methods** counts an operation of Straus's method as 2.5 bucket
  additions, calibrated in ZisK: with 1.25 a single proof's P0 (60 terms) stayed on Straus's and
  cost 102 k steps more, and epoch-32's P1 (78 terms) cost 117 k more; 2 and 3 differed only on
  priv16's P1 (32 terms, 16.6 k fewer with 3). `msm` and `msm_unmerged` are unchanged; only the
  Honk verifier's `pairing_points` uses `msm_buckets`, so Chonk, the IPA program and the blobs'
  BLS12-381 MSMs are not affected.
- **SP1 paths.** Commit 1 removes `Fr::mul_sum`/`mul_sum3` (only the delta used them) and adds
  `Unreduced::increment` for SP1's `RisingProduct`, in `fr.rs` and `rising.rs`. Commit 2 makes
  `G1::words`/`from_words` SP1-only and leaves SP1's addition path as it was. No commit touches
  `sp1.rs`, `affine.rs`, `buckets.rs`, `avm-sim-ipa`, `sp1/program` or `sp1/script`.

## Tried and dropped

| What | Measured | Why dropped |
| --- | --- | --- |
| One advised inverse each (`FieldLike::invert`, i.e. `Fr::inverse_advised`) instead of `batch_invert` in sumcheck and Shplemini, on top of commit 4 | priv16 5,737,559 → 5,833,599 (+1.7%), `arith256_mod` 81,793 → 74,337, free calls 428 → 4,108, cost 0.998 G → 0.990 G (−0.8%); epoch-32 48,819,157 → 49,053,204 (+0.5%), cost 7.018 G → 6.998 G (−0.3%) | More steps; see the batched-inversion answer |
| `msm_buckets` counting a Straus operation as 1.25 bucket additions | one proof 1,107,588 (vs 1,005,232 with 2.5); epoch-32 50,096,525 (vs 49,978,939) | Calibrated at 2.5 instead |

## Batched inversion

**Measured: batching still pays in steps for the Honk verifier's inverses.** One advised inverse
per element in place of the two `batch_invert` calls (232 inverses per proof: 168 in sumcheck, 64
in Shplemini) made priv16 1.7% and epoch-32 0.5% slower: about **26 steps more per inverse** than
Montgomery's trick's three multiplications and bookkeeping. Each advised inverse here goes through
`Fr::inverse_advised` (the `is_zero` test, the free call through the advisor, a canonical check, a
checking multiplication through the generic `mul_mod` wrapper, a compare), not through parameter
blocks kept in memory as in the IPA's bucket addition, so it costs more than the IPA's ~24 steps.
**In ZisK's cost estimate** the individual inverses came out slightly cheaper (−0.8%, −0.3%), as
they make fewer `arith256_mod` calls (864 each); steps are the number to minimize, so batching
stays.

For sumcheck the better answer was neither: commit 5 evaluates the rounds with no inversion at all.
What remains batched is Shplemini's 64 elements per proof (`batch_invert`: 75 k steps of the
priv16 profile, 1.4%).

## Where the remaining steps go

Function-level profile of priv16 at `6ea3a58b2f` (`zisk.sh profile --thin-lto`, line-table
build: 5,560,018 steps, 8% above `execute`'s 5,137,415):

| Part | Steps | Share | What it does |
| --- | --- | --- | --- |
| The MSMs (`msm_buckets` with what it inlines, `G1::add_assign` for the running sums, the term vectors) | ~1.27 M | 23% | 20,364 curve additions, 726 doublings for the batch: ~60 steps per operation, digits included |
| Public-input delta | 0.81 M | 15% | 20,528 inputs, two multiply-adds each: ~40 steps per input |
| Decoding the public inputs (`receive_frs_into`) | 0.67 M | 12% | ~32 steps per word |
| Keccak absorption (`Keccak256Lanes::update`) | 0.59 M | 11% | 6,505 permutations, fixed by bb's transcript |
| The pairing check (zisklib), shared | ~0.5 M | 9% | one per batch |
| Sumcheck, without the relations | 0.47 M | 8.5% | 21 rounds per proof |
| Shplemini | 0.41 M | 7.4% | |
| Relations (`full_relation_value`) | 0.22 M | 4.0% | |
| Outlined `syscall_arith256_mod` calls | 0.16 M | 2.8% | |
| `malloc`/`free` | 0.12 M | 2.1% | |
| `batch_invert` (Shplemini's) | 0.08 M | 1.4% | 64 elements per proof |

In the cost estimate the 6,505 Keccak-f calls are the largest single item: 41,513 each, 270 M of
priv16's 932 M variable cost, which nothing in the verifier can lower.

For epoch-32 the Honk verifier is now well under half the program; the baseline profile put
Poseidon2 (`poseidon2::zisk::permute`, `full_round`, `external_linear_layer`) at 25.6 M of 69.2 M
(37%): the epoch's own hashing, outside this review and its largest item.

## Ideas not tried

All **estimated**, ZisK thin-LTO steps. None is a function-level candidate I expect to give more
than 2% of epoch-32, and only the first might give that much of a Honk batch.

| Idea | Estimate | Note |
| --- | --- | --- |
| Decode and absorb each public input in one pass (the same loaded limbs XORed into the sponge and byte-reversed into the `Fr`) instead of absorbing all words, then decoding all | priv16 −0.15 to −0.3 M (3–5%), epoch-32 −0.5 to −1 M (1–2%) | Uncertain; changes the hasher's API |
| An `Fr` multiply-add (`a·b + c` as one ZisK call) at the `x += a·b` sites of Shplemini, the relations and sumcheck | priv16 ~−80 k (1.5%) | Many small edits for little |
| The delta's two products sharing one slot toggle, or walking runs of zero inputs without a test per input | priv16 ~−0.1 M (2%) | Low level |
| Fewer allocations per proof (reduced public inputs, MSM term vectors, digits) | ≤ 2% | |
| Cheaper computation of the bucket method's digits | ~3% of priv16 | Seen only in instruction counts: low level, not pursued |
| GLV on G1, other windows | < 1% | The window is the op-count optimum; GLV halves only the ~260 doublings |
| Fewer Keccak permutations | 0 | Fixed by bb's transcript |

## Correctness notes

Nothing wrong found in the code read (the Honk crate, the MSM, G1, `Fr`/`Fq`, the ZisK wrappers,
the transcript, Keccak). Points checked along the way:
- Every point entering the verifier is checked on the curve (`codec::g1`, the VK, RollupIO), and
  G1 has prime order; a KZG quotient at infinity is rejected.
- ZisK's curve addition is only called on finite points with different x-coordinates (with equal x
  its constraints would not fix the result): `add_assign` and the new `add_finite_assign` both
  test x-equality first. Doubling is only called on finite points with `y ≠ 0` (G1 has no point of
  order two; 3 is not a square mod q, so no finite point has `x = 0` either).
- Every advised inverse is checked (`inverse_advised`: canonical, and `x·inverse = 1`).
- New tests: the delta matches bb's formula (`compute_public_input_delta`) on 0, 1, 2, 7 and 9
  inputs with zero and nonzero inputs, `β = 0`, `γ = 0`, and a zero denominator (bb's division by
  zero gives zero, so does the new code); `RisingProduct` with a carry out of the low limb and a
  shift passing the modulus; the sumcheck evaluation against Lagrange interpolation in and out of
  the domain, and the weights against the Solidity verifier's denominators; the bucket MSM
  against arkworks with equal, opposite and infinite points, zero, one and largest scalars and
  cancelling terms, and the signed digits recomposing for every window width; `add_finite_assign`
  through a doubling and to the identity; Keccak's whole-block path after partial blocks.
- Known and unchanged: the Honk verifier returns the IPA claims unchecked (the IPA program checks
  them).

## End checks

All at `6ea3a58b2f`, measured.

- **IPA program**, `zisk.sh execute --thin-lto --program ipa --ipa testdata/honk/private-only`:
  **41,072,736 steps**, exactly the brief's limit and the IPA report's number (`arith256_mod`
  5,657,738, free calls 329,903, cost 10,143,540,211 variable), public output equal to the native
  digest.
- **Tests**: `cargo test --release --locked --no-fail-fast` in `avm-simulator-rs`: **328 passed,
  1 failed** in 1 min 33 s. The failure is `exports.rs`'s `the_nodes_blob_opening_vectors_are_current`,
  which reads `labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json` from the `labs`
  submodule, not checked out in the worktree (expected, as the brief says; `labs` was not touched).
- **fmt**: `cargo fmt --check` clean in the main workspace, `zisk/program`, `sp1/program` and
  `sp1/script`.
- **clippy**: `cargo clippy --release --locked --all-targets` in the main workspace: no warning.
  (Commit 5 had one in a test, fixed by 5a.) The ZisK guest builds without warnings beyond the
  toolchain's usual `unaligned-scalar-mem` note.
- **ZisK default build** and **SP1 epoch-32**: in the Result section. The SP1 build of all programs
  took 2 min, its execution 15.8 s.
- Nothing was proven. Every ziskemu run finished within the measuring script's 300 s timeout
  with its build included; the IPA run took 57 s in all, the SP1 epoch-32 execution 15.8 s.

## Commits

On branch `worktree-agent-ab2e9da54399ad0f1`, on top of `ff7a55115f`, local only:

| Commit | |
| --- | --- |
| `682ddc1496` | perf(avm-sim-rs): the public-input delta as products of consecutive shifts |
| `723f1fcb25` | perf(avm-sim-rs): BN254 G1 additions and doublings in place in ZisK |
| `9bdd1d7b65` | perf(avm-sim-rs): the Honk verifier's pairing MSMs by the bucket method |
| `9f2547a8b9` | perf(avm-sim-rs): Keccak absorption of whole blocks as fixed-length runs |
| `5b43cc2104` | perf(avm-sim-rs): sumcheck rounds evaluated without inversions |
| `a17830db56` | test(avm-sim-rs): the sumcheck interpolation test without an indexing loop |
| `6ea3a58b2f` | perf(avm-sim-rs): bucket additions without point-at-infinity checks |
