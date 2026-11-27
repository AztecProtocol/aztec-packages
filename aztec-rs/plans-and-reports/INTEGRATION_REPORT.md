# Integrating the IPA-on-SP1 work and the Honk verifier review: report

2026-11-21. Branch `integration-honk-ipa`, worktree
`/mnt/user-data/facundo/aztec-packages/.claude/worktrees/integration-honk-ipa`, local only.

## 1. Decision map (written before changing code)

### What each branch added, against `ff7a55115f`

**IPA on SP1** (`worktree-agent-ab81b1784269b5ba4`, 5 commits):
- the SP1 program `sp1/program/src/bin/ipa.rs` (its advisor answers inverses through SP1's
  `FD_FP_INV` hook), `sp1.sh --program ipa`, the host's `ipa-execute`;
- in `avm-sim-crypto/src/buckets.rs`, off ZisK only: `Batch`/`Inverses` (additions into distinct
  buckets queued, one advised inverse per batch by Montgomery's trick), the chord on limbs, limb
  arithmetic (`sub`, `add_mod`, `mul_assign` with SP1's in-place `UINT256_MUL` and a `Multiplier`
  that keeps Fr's modulus after the value), `Pointwise` and a weighted sum by rows of 256 buckets;
- `fr.rs`: `limbs`/`limbs_mut` on every target; `sp1.rs`: `mul_mod_in_place`.

**Honk review** (`worktree-agent-ab2e9da54399ad0f1`, 7 commits):
- `rising.rs` with ZisK's `RisingProduct` (a boxed block of `ARITH256_MOD` parameters), SP1's
  `Unreduced::increment` and ZisK's `increment`; `Fr::mul_sum`/`mul_sum3` removed;
  `Fr::from_reduced_limbs` for ZisK;
- `g1.rs`: G1 laid out as the precompiles' points, `add_assign`/`double_assign`/
  `add_finite_assign` in place in ZisK; `MsmPoint::add_finite_assign`;
- `msm.rs`: `msm_buckets` (the bucket method when it beats Straus's), its `buckets` loop (one set
  of buckets per window, a filled flag per bucket, doublings between windows) and
  `signed_digits(limbs, c, emit)` for any width;
- `keccak.rs` (whole blocks), `fq.rs` (`repr(transparent)`), and the Honk crate (delta, sumcheck
  without inversions, `msm_buckets` for the pairing points).

### Overlaps and conflicts

- **Text:** `scripts/sp1.sh` and `sp1/script/src/main.rs` conflict between the IPA's
  `--program ipa` and the RunPod commits on `fc/avm-sim-rs` (`8a2b799be4`, `6c09c9c60b`):
  independent additions, both kept. `fr.rs` merges without a conflict, but the Honk branch put
  `from_reduced_limbs` (used by ZisK only) into the block the IPA branch opened to every target,
  which warns as dead code off ZisK: a `cfg` on it, its own commit.
- **Two bucket methods:** Grumpkin's `Buckets` (buckets start at an offset point; in ZisK a chord of
  multiply-adds with its parameters in memory, two additions per advised inverse; off ZisK queued
  batches) and G1's `msm::buckets` (a filled flag per bucket; the curve precompile).
- **Two signed-digit decompositions:** `avm-sim-ipa`'s 16-bit one and `msm::signed_digits`.
- **Limb arithmetic in three places:** `buckets.rs` (`sub`, `add_mod`), `fr.rs` (`Unreduced::add`,
  `Unreduced::increment`), `zisk.rs` (`increment`).
- **ZisK parameter blocks:** `BucketAdd` and `RisingProduct` each build their boxed `Params` with
  their own copy of the same constructor.
- **Advised inverses:** the free call with its honest-inverse closure is written out in
  `Fr::inverse_advised`, `affine::checked_inverse` (ZisK) and `buckets::inverse_of` (ZisK).

### What becomes one implementation, in commit order, with the expected cost

| # | Unification | Shared interface | Expected cost (estimated) |
| --- | --- | --- | --- |
| 1 | Signed digits | `msm::signed_digits(limbs, c, emit)`, public; the IPA's MSM calls it with `c = 16` | Honk 0; IPA within ±1% (its digits are 7.4% of its steps; same arithmetic, constant width) |
| 2 | Limb arithmetic | a crate-private `limbs` module: unreduced add, modular add and subtract, increment; used by `Unreduced` (Poseidon2, the delta), both `RisingProduct`s and the SP1 bucket batches | 0 (inlined, same instructions) |
| 3 | Advised inverses | one unchecked `inverse_mod` call with the honest closure, generic over the advisor, under `Fr::inverse_advised`, `affine::checked_inverse` and the buckets' inverse; each keeps its own check | 0 |
| 4 | ZisK parameter blocks | one constructor of a modulo-`p` `Params`, used by `BucketAdd` and `RisingProduct` | 0 (built once per MSM or product) |
| 5 | Bucket semantics | Grumpkin's buckets take G1's filled flag instead of the offset start point | IPA ZisK −1% to +2% (a flag test per addition against a copy instead of a chord for each bucket's first point); IPA SP1 −2% to −5% (32 k fewer batched additions); Honk 0 |
| 6 | One bucket set | `Buckets<'a, P: BucketPoint, A>`, generic: storage, filled flags, equal and opposite points, pairs, the weighted sum, reuse across windows; the point's way of adding is `P::Adder` (Grumpkin: ZisK's chord with pairs, batches off ZisK; G1: the curve precompile). `msm_buckets` runs on it and takes any `BucketPoint` | Honk ≤ 1% (one more addition per window); IPA ≤ 1% if the generic code inlines as the Grumpkin-only code does; the IPA's hot loop in ZisK is the risk |

### What stays separate, and why

- **The two MSM drivers.** The IPA's runs over compiled-in tables (one pass, no doublings, windows
  in pairs); `msm_buckets` takes one point per term, doubles between windows and picks its window
  against Straus's method. They share the buckets and the digits; their loops differ in what they
  add.
- **Each curve's addition.** G1 has curve precompiles in both zkVMs; Grumpkin has none, so it goes
  through multiply-adds in ZisK and batched limb arithmetic in SP1. These are the implementations
  of the shared trait, not copies.
- **Chonk's `batch_invert` and the SP1 batches' `Inverses`.** The first inverts a slice of any
  `FieldLike` (Fr and Fq; Shplemini and Chonk); the second is a queue of additions on Fr's limbs in
  SP1's operand layout. Neither shape serves the other without slowing it.
- **SP1 against ZisK.** Kept apart where their precompiles differ, as the brief allows.

## 2. Starting point: both branches as they are

The 12 commits cherry-picked onto `6c09c9c60b` (the tip of `fc/avm-sim-rs`, which has moved past
`ff7a55115f` by the two RunPod commits), plus the `cfg` fix. All measured; every run's public
output equals the native run's.

| Program | Baseline (reports) | Start | Note |
| --- | --- | --- | --- |
| IPA, 1 claim, ZisK thin LTO | 41,072,736 | 41,072,733 | same calls (`arith256_mod` 5,657,738, free 329,903) |
| priv16, ZisK thin LTO | 5,137,415 | 5,137,415 | |
| pub16, ZisK thin LTO | 7,014,530 | 7,014,530 | |
| epoch-32, ZisK thin LTO | 47,460,200 | 47,460,600 | same calls; the Honk report saw the same 400-step effect of the checkout path |
| IPA, 1 claim, SP1 cycles | 218,132,964 | 218,132,964 | |
| epoch-32, SP1 cycles | 125,477,145 | 125,476,905 | same calls |
| priv16, SP1 cycles | none | 15,189,742 | recorded here as the baseline |
| pub16, SP1 cycles | none | 22,095,499 | recorded here as the baseline |

Release tests at the starting point: 332 passed, 0 failed.

## 3. Every program against its baseline

All **measured**; every run's public output equals the native run's. Measured before the rebase
of section 8, which changes no guest, crate or SP1 source, and confirmed after it (section 8).
Percentages against the baseline of the two reports.

**ZisK thin LTO** (steps; variable cost estimate):

| Program | Baseline | Integrated | Change | Cost baseline | Cost integrated | Change |
| --- | --- | --- | --- | --- | --- | --- |
| IPA, 1 claim | 41,072,736 | 43,074,108 | **+4.87%** | 10,143,540,211 | 9,931,177,660 | −2.09% |
| priv16 | 5,137,415 | 5,010,532 | −2.47% | 932,238,835 | 920,642,272 | −1.24% |
| pub16 | 7,014,530 | 6,887,310 | −1.81% | 1,384,535,074 | 1,372,903,351 | −0.84% |
| epoch-32 | 47,460,200 | 47,183,679 | −0.58% | 6,867,237,198 | 6,842,931,922 | −0.35% |

**ZisK default build** (fat LTO, steps; variable cost estimate):

| Program | Baseline | Integrated | Change | Cost baseline | Cost integrated | Change |
| --- | --- | --- | --- | --- | --- | --- |
| IPA, 1 claim | 40,680,807 | 42,748,511 | **+5.08%** | 10,119,651,335 | 9,886,035,497 | −2.31% |
| priv16 | 4,999,623 | 4,831,662 | −3.36% | 921,895,817 | 907,787,134 | −1.53% |
| pub16 | 6,827,251 | 6,659,138 | −2.46% | 1,371,088,829 | 1,356,958,587 | −1.03% |
| epoch-32 | 45,784,081 | 45,424,944 | −0.78% | 6,735,124,839 | 6,706,417,317 | −0.43% |

ELFs of the default build: IPA 33,737,152 bytes (33,730,120 in the IPA report), honk 288,960,
epoch 939,616.

**SP1** (cycles; IPA on the native executor with `GAS_TRACE_CHUNK_THRESHOLD=16777216`, the others
on the profiling executor):

| Program | Baseline | Integrated | Change |
| --- | --- | --- | --- |
| IPA, 1 claim | 218,132,964 | 201,659,429 | **−7.55%** |
| epoch-32 | 125,477,145 | 126,248,647 | +0.61% |
| priv16 | 15,189,742 (start, no report baseline) | 15,409,947 | +1.45% |
| pub16 | 22,095,499 (start, no report baseline) | 22,390,243 | +1.33% |

No program is more than about 5% over its baseline: the largest cost is the IPA in ZisK, +4.87%
in steps with thin LTO and +5.08% in the default build, while its cost estimate is 2.1% to 2.3%
lower. Every other program is cheaper than its baseline in ZisK; in SP1 the IPA is 7.55%
cheaper and the Honk programs 0.6% to 1.5% dearer. Precompile calls, all measured: IPA ZisK
`arith256_mod` 5,657,738 → 5,328,694 and free calls 329,903 → 321,651 (the first point of each
bucket is copied instead of added); priv16 `bn254_curve_add`/`dbl` 20,364/726 → 20,321/751, pub16
20,409/735 → 20,361/765, epoch-32 43,299/498 → 43,297/500 (the same in SP1); SP1 IPA
`UINT256_MUL` 3,590,368 → 3,393,760; all other calls unchanged.

## 4. What is shared now, and what stayed separate

**Shared between the Honk verifier and the IPA check** (both zkVMs):

- **The bucket set**, `avm_sim_crypto::buckets::Buckets<'a, P: BucketPoint, A>`: the buckets
  (each `None` until its first point), equal and opposite points (double, or empty again), pairs
  of additions (`add_two`), the weighted sum as running sums from the top, emptying the buckets
  for the next window. A curve brings only its addition, `BucketPoint::Adder`: `G1Adder` (the
  curve precompile, in place in ZisK) and Grumpkin's (ZisK: the chord as multiply-adds with
  their parameters in memory, two additions per advised inverse; SP1 and native: batches with one
  advised inverse and the weighted sum by rows). `msm_buckets` takes any `BucketPoint`, so the
  Honk verifier's driver now also runs on Grumpkin (tested against arkworks).
- **The signed digits**: `msm::signed_digits(limbs, c, emit)` and `signed_digit_windows(c)`,
  used by `msm_buckets` (windows of up to 12 bits) and the IPA's MSM (16 bits).
- **Limb arithmetic**: `avm_sim_crypto::limbs` (unreduced add, modular add and subtract,
  increment), used by `Unreduced` (Poseidon2, the delta's SP1 path), both `RisingProduct`s and
  the SP1 bucket batches.
- **The advised Fr inverse**: `Fr::advised_inverse` is the one place an Fr inverse is asked for
  (the Honk verifier's `inverse_advised`, the SP1 batches, ZisK's affine formulas and bucket
  chord); each caller keeps the check that fits its representation (canonical value and one
  product; one multiply-add on limbs; a parameter-block call).
- **ZisK's parameter blocks**: `Params::fr` and `Params::fr_unset` build the calls of
  `BucketAdd` (the IPA) and `RisingProduct` (the delta).

**What it cost, per unification** (measured, the full numbers in section 5): the digits +1.0%
on the IPA in ZisK; the shared increment +0.4% to +0.6% on the Honk programs in SP1; the empty
bucket semantics +4.2% on the IPA in ZisK; everything else within ±0.4%, or cheaper.

**What stayed separate, and why:**

| Piece | Why | Numbers |
| --- | --- | --- |
| The two MSM drivers: the IPA's over compiled-in tables, `msm_buckets` over windows with doublings | Different algorithms on the shared buckets and digits: the IPA adds table entries `2^(16j)·P_i` in one pass with no doublings and its windows in pairs; `msm_buckets` adds the same point every window, doubles between windows and picks its window against Straus's method | not applicable |
| Each curve's addition | G1 has curve precompiles in both zkVMs; Grumpkin has none. These are the trait's implementations | not applicable |
| Chonk's `batch_invert` and the SP1 batches' `Inverses` | `batch_invert` inverts a slice of any `FieldLike` (Fr and Fq; Shplemini, Chonk); `Inverses` is a queue of bucket additions on Fr limbs in SP1's operand layout (value then modulus). One shape for both would either generalize the hot queue of the IPA in SP1 or tie Chonk's field-generic code to Fr limbs | not attempted; the Honk report measured that dropping Shplemini's batching costs ~26 ZisK steps per inverse (priv16 +1.7%) |
| SP1 and ZisK paths | Different precompiles and costs, as the brief allows | — |
| The three checks of an advised inverse | Each fits its caller: `Fr::inverse_advised` returns a canonical `Fr`; ZisK's affine formulas and the bucket chord take limbs that may exceed the modulus and check with one multiply-add, the chord through its parameter block | — |
| A single increment for SP1 | Kept shared at a measured cost: with SP1's own copy of the loop priv16 is 15,189,742 cycles, with the shared one 15,248,702 (+0.39%), pub16 +0.59%, epoch-32 +0.44% | measured |

Nothing was kept separate for exceeding the 10% budget: no unification came near it.

## 5. The unifications, in commit order

Before → after for each commit, all **measured**; public output equal to native in every run.
ZisK thin-LTO steps; SP1 cycles. "=" is unchanged.

| # | Commit | Unification | IPA ZisK | priv16 ZisK | pub16 ZisK | epoch-32 ZisK | IPA SP1 | epoch-32 SP1 | priv16 SP1 | pub16 SP1 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| start | `476ce0f5ff` | both branches, and the `cfg` fix | 41,072,733 | 5,137,415 | 7,014,530 | 47,460,600 | 218,132,964 | 125,476,905 | 15,189,742 | 22,095,499 |
| 1 | `6f0d98a02d` | one signed-digit decomposition | 41,482,103 (+1.0%) | = | = | = | 218,687,560 (+0.25%) | = | = | = |
| 2 | `9179150b87` | limb arithmetic in one module | = | = | = | = | 217,965,783 (−0.33%) | 126,032,119 (+0.44%) | 15,248,702 (+0.39%) | 22,225,195 (+0.59%) |
| 3 | `2032ffe27a` | one advised Fr inverse | = | = | = | = | 217,988,147 (+0.01%) | 126,036,191 (+0.003%) | = | = |
| 4 | `b06af33ce7` | one constructor of ZisK parameter blocks | = | = | = | = | not compiled for SP1 | | | |
| 5 | `4420fa65b3` | Grumpkin buckets empty until their first point | 43,229,731 (+4.2%) | = | = | = | 216,796,629 (−0.55%) | = | = | = |
| 6 | `17b108c646` | one bucket set for G1 and Grumpkin | 43,074,108 (−0.36%) | 5,010,532 (−2.5%) | 6,887,310 (−1.8%) | 47,183,679 (−0.58%) | 201,659,429 (−7.0%) | 126,248,647 (+0.17%) | 15,409,947 (+1.06%) | 22,390,243 (+0.74%) |

Hashes as on the branch (after the rebase of section 8). Notes, all measured:

- **1.** As first written (the shared function not inlined), the IPA took 53,427,250 steps
  (+30%); inlined but returning an array, 42,957,990 (+4.6%, two more memory copies per scalar).
  The final form is always inlined and writes in place. A digit of exactly half a window is now
  negative with a carry (the Honk convention), which moves 7 `arith256_mod` calls.
- **2.** The cost is the shared increment (see the table of section 4). The sum iterates its
  operands by value, as `Unreduced`'s did: by reference, epoch-32 in SP1 took 126,130,207.
- **5.** The cheaper of two representations: a separate vector of filled flags took 43,963,955
  steps (+6.0%) in ZisK and 217,367,307 cycles in SP1; `Option<Point>` per bucket, kept, 43,229,731
  and 216,796,629. The ZisK step increase is the emptiness test per pair of additions and the
  negation of a bucket's first point (through arkworks: `dma_xmemcmp` 565 → 15,930); the cost
  estimate fell 2.0%, `arith256_mod` by 329 k.
- **6.** The batched adder's `add_into` is always inlined, as the generic `Buckets::add` is.
  Without it SP1 IPA took 222,395,322 cycles (+2.6% on commit 5). With it, 201,659,429 (−7.0% on
  commit 5, −7.55% on the baseline). Part of that is not from sharing: the SP1 branch's own
  bucket addition was a call per addition too, never inlined. ZisK is unaffected (that path is
  not compiled there). In ZisK, the running sums as optional points skip the identity, and a
  running sum equal to the weighted sum doubles instead of adding, which is where the Honk
  programs' 2% comes from. SP1's Honk path (`G1::add` with its word copies) re-checks the
  points' x-coordinates after the adder, +0.7% to +1.1%.

## 6. The checks of the brief's step 3

All **measured**.

- **IPA on ZisK at the SP1 branch's last commit `5174cdc91a`** (a detached worktree of that
  commit, thin LTO): 41,072,733 steps, `arith256_mod` 5,657,738, free calls 329,903, cost
  10,143,540,712; public output equal to the native digest. Same as at `1cb602a505`.
- **Epoch-32 in SP1**: 126,248,647 cycles at the tip (recorded before all this: 139,009,334;
  −9.2%); public values equal to the native digest. Every SP1 epoch-32 run above matched.
- **The IPA batch form in SP1 on the 7 committed claims** (`testdata/honk/private-only`,
  `testdata/honk/public`, `testdata/epoch/txs/0` to `4`, native executor): 245,785,509 cycles,
  `UINT256_MUL` 3,781,363; public values equal to the native digest. About 7.35 M cycles per
  extra claim over the single claim. Also in ZisK thin LTO: 62,164,877 steps (about 3.18 M per
  extra claim), output equal to native.
- **`scripts/sp1.sh check`**: passes (fmt, clippy of the program, the script and the CUDA
  build, no dependency drift in 39 packages, no `asm`/`parallel` arkworks feature in the guest,
  the committed transaction executed with public values equal to the native guest's).
- **The whole workspace's tests in release mode** (`cargo test --release --locked
  --no-fail-fast`): 334 passed, 0 failed (332 at the starting point: the IPA's digit test merged
  into the shared one, plus two bucket tests and the Grumpkin `msm_buckets` test). `cargo fmt
  --check` is clean in the workspace and `zisk/program`; `cargo clippy --release --locked
  --all-targets` has no warning; the ZisK and SP1 guest builds show only the toolchain's usual
  `unaligned-scalar-mem` note.

## 7. Notes, and what I could not do

- **`labs` in my worktree.** `git worktree add` ran the repository's `post-checkout` hook, which
  checked out the `labs` submodule and applied its patch series in the new worktree (its own
  module directory, `.git/worktrees/integration-honk-ipa/modules/labs`; the main checkout's
  `labs` state was not touched). I did not ask for it, and the brief said not to check `labs`
  out. I left it in place: undoing it (`git submodule deinit`) would edit the `.git/config` the
  main checkout shares. It was never staged. Its effect: the `exports` test runs in this worktree
  and passes, so the suite has no expected failure here. The temporary worktree at `5174cdc91a`
  was made with hooks off, and removed.
- **ZisK paths of the shared buckets are not unit-tested.** The tests run natively, which takes
  the batched Grumpkin path and G1's affine one. In ZisK, the Grumpkin chord with its pairs and
  G1's precompile path run only on the real claims and proofs above, where equal or opposite
  points are not expected. This is as before the integration.
- **The SP1 IPA gain is not all from sharing.** Commit 6's `inline(always)` on the batched
  addition removes a call per bucket addition that the SP1 branch's code also made. Without it,
  sharing alone left SP1 IPA at 222,395,322 cycles (+1.95% on the baseline).
- **Not measured:** SP1 gas with the default chunking (the native executor needs
  `GAS_TRACE_CHUNK_THRESHOLD` on this host), `--no-dma` builds, the 39-claim batch, and ZisK's
  default build of the 7-claim batch.
- **Moved tests.** G1's `add_finite_assign` test is now `additions_through_a_doubling_to_the_identity`,
  the same sequence (5 + 7, 12 + 12, 24 − 24) through the shared buckets, on both curves. The
  IPA's 16-bit digit test is part of `msm::tests::signed_digits_recompose`, with its cases. All
  the other tests of both branches are kept, the bucket tests now on both curves.
- Nothing was proven; nothing was pushed; nothing of mine is left in `/dev/shm`.

## 8. The branch

`integration-honk-ipa`, 19 commits, rebased onto `fc/avm-sim-rs` as it was at the end
(`8257f863a8`). `fc/avm-sim-rs` moved twice during the work: the brief's `ff7a55115f` →
`6c09c9c60b` (two RunPod commits, the starting point) → `8257f863a8` (five more RunPod
commits: the RunPod scripts, `zisk/README.md`, the ZisK host's `prove` path). Neither move
touches a file of this branch; the rebase applied without a conflict. `fc/avm-sim-rs` is an
ancestor of the branch, so it fast-forwards.

Rebase check, on the rebased tree: `cargo clippy --release --locked --all-targets` without a
warning, `cargo fmt --check` clean, 334 tests passed and 0 failed, and

every program measured again, **measured**, with the same numbers as before the rebase, public
output equal to native in every run: ZisK thin LTO IPA 43,074,108, priv16 5,010,532, pub16
6,887,310, epoch-32 47,183,679 steps (the same costs); SP1 IPA 201,659,429, epoch-32 126,248,647,
priv16 15,409,947, pub16 22,390,243 cycles.

| Commit | |
| --- | --- |
| `a14005e394` | feat(avm-sim-rs): the IPA check as an SP1 program, with --program ipa in sp1.sh (from `bba7130ffa`; `sp1.sh` and the host's `main.rs` merged with the RunPod commits, both kept) |
| `743716bb76` | perf(avm-sim-rs): bucket additions off ZisK in batches with one advised inverse (`e3ee3c6ee1`) |
| `d160e8797e` | perf(avm-sim-rs): the bucket batches' additions on limbs, with their own modular add and subtract (`ac051b5a3a`) |
| `0234446fb4` | perf(avm-sim-rs): the bucket batches' multiplications in place, with SP1's operand layout kept (`1cb602a505`) |
| `452a0f1a0e` | perf(avm-sim-rs): the buckets' weighted sum off ZisK by rows, a row's additions in one batch (`5174cdc91a`) |
| `dfeea0d22d` | perf(avm-sim-rs): the public-input delta as products of consecutive shifts (`682ddc1496`) |
| `0989b1f2cc` | perf(avm-sim-rs): BN254 G1 additions and doublings in place in ZisK (`723f1fcb25`) |
| `8d99151862` | perf(avm-sim-rs): the Honk verifier's pairing MSMs by the bucket method (`9bdd1d7b65`) |
| `646bd4512d` | perf(avm-sim-rs): Keccak absorption of whole blocks as fixed-length runs (`9f2547a8b9`) |
| `723b751702` | perf(avm-sim-rs): sumcheck rounds evaluated without inversions (`5b43cc2104`) |
| `3327b7258a` | test(avm-sim-rs): the sumcheck interpolation test without an indexing loop (`a17830db56`) |
| `29a2b1a130` | perf(avm-sim-rs): bucket additions without point-at-infinity checks (`6ea3a58b2f`) |
| `476ce0f5ff` | fix(avm-sim-rs): Fr's from_reduced_limbs for ZisK only |
| `6f0d98a02d` | refactor(avm-sim-rs): one signed-digit decomposition for both bucket MSMs |
| `9179150b87` | refactor(avm-sim-rs): limb arithmetic in one module |
| `2032ffe27a` | refactor(avm-sim-rs): every advised Fr inverse asked for through one function |
| `b06af33ce7` | refactor(avm-sim-rs): ZisK's parameter blocks modulo Fr built by one constructor |
| `4420fa65b3` | refactor(avm-sim-rs): Grumpkin buckets empty until their first point, as G1's |
| `17b108c646` | refactor(avm-sim-rs): one bucket set for G1 and Grumpkin |

Each unification commit's message carries its before and after numbers for every program.
Scratch logs: `/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/f1cc3dd8-661c-40f9-b955-95b2bbcee5f2/scratchpad/integration/`.
