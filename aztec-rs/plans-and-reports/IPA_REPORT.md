# The IPA check as a zkVM guest program: report

Results of `IPA_PLAN.md`, 2026-11-21. The result comes first, then the optimizations and what was
dropped, where the remaining steps go, the batch form, the end check, the tests, the decisions
taken along the way, and how to build it. Every number is **measured** (an emulator or executor
run, or a native test) unless it says **estimated**.

## Status

| Milestone | State |
| --- | --- |
| Before: base and epoch baseline | done; worktree at `9e746443d0` (the tip of `fc/avm-sim-rs`); epoch-32 measured on ZisK thin-LTO before any change |
| 1. The library, native | done; `avm-sim-ipa` (`verify`, `verify_batch`, `srs_msm`), the SRS generator, the tests of section 5 |
| 2. The ZisK program and the baseline | done; `zisk/program/src/bin/ipa.rs`, `zisk.sh --program ipa`, baseline committed |
| 3. The loop | 10 optimizations kept, 4 dropped; stopped by the user's decision, with the candidates left listed below |
| 4. Final numbers and the end check | ZisK done: final numbers, epoch-32 same digest and fewer steps, fmt and clippy clean. **SP1 partly done** (second agent, stopped by the user): the program and `sp1.sh --program ipa` committed, the slow run's cause found, one claim measured at baseline and after 4 SP1 optimizations (599.3 M → 218.1 M cycles); the 7-claim batch, the epoch-32 SP1 check and the ZisK recheck of the last commit not done (see "SP1") |
| 5. Report | this file |

The 12 commits are on `fc/avm-sim-rs` in the main checkout (fast-forwarded from `9e746443d0` to `ff7a55115f`; `cargo test --release --locked -p avm-sim-crypto -p avm-sim-ipa -p avm-sim-tests` passes there, `exports` included). They were made on branch `worktree-agent-ab81b1784269b5ba4`, worktree
`/mnt/user-data/facundo/aztec-packages/.claude/worktrees/agent-ab81b1784269b5ba4`, 12 local
commits on top of `9e746443d0`, none pushed (list at the end).

## Result

**One claim (`testdata/honk/private-only`), the program checking it with `verify`:**

| | ZisK default build | ZisK `--no-dma` | SP1 (default build) |
| --- | --- | --- | --- |
| Steps / cycles | **40,680,807** | **46,813,110** | **218,132,964** (at `5174cdc91a`) |
| Precompile calls | `arith256_mod` 5,657,738; `sha256` 4; DMA: `dma_xmemcpy` 228,620, `dma_xmemset` 32,914, `dma_xmemcmp` 565 | `arith256_mod` 5,657,738; `sha256` 4 | `UINT256_MUL` 3,590,368; `SHA_EXTEND` 4; `SHA_COMPRESS` 4 |
| Free calls | 329,903 | 329,903 | (inverses from SP1's `FD_FP_INV` hook instead: one per batch of additions, about 2.6 k, estimated) |
| ZisK cost estimate / SP1 gas | 10,119,651,335 variable, 10,404,864,007 total | 10,529,168,884 variable, 10,814,381,556 total | 285,353,564 (native executor, gas chunks of 2^24 entries; the default chunking was not measured at this commit, see "SP1") |
| ELF | 33,730,120 bytes | 33,734,944 bytes | 33,793,456 bytes at the SP1 baseline; not measured at `5174cdc91a` |

All measured; each run's public output equals the native run's digest. The ELF holds the
32 MiB table of the SRS points' multiples (33,554,432 bytes). The thin-LTO build, used for the
loop, takes 41,072,736 steps (+1.0%).

**For scale** (recorded numbers of the plan, measured earlier on the same host):

| | ZisK default | ZisK `--no-dma` | SP1 cycles |
| --- | --- | --- | --- |
| IPA, one claim | 40.7 M | 46.8 M | 218.1 M |
| epoch-32 (39 txs) | 62.1 M | 75.9 M | 139.0 M |
| epoch-72 | 153.1 M | | 370.5 M |

One IPA claim is about two thirds of epoch-32's ZisK steps and a quarter of epoch-72's. Checked
once per epoch in the batch form, it adds **about 3.1 M ZisK steps per extra claim** (below).

**From the baseline:** 912,724,785 → 41,072,736 steps on ZisK thin-LTO (−95.5%), ZisK's cost
estimate 94.1 G → 10.1 G.

## What was built

- **`crates/avm-sim-ipa`** (`no_std`), on `avm-sim-crypto` and `avm-sim-chonk` (its Poseidon2
  transcript and encodings): `verify(claim, proof, advisor)` as bb's `IPA::reduce_verify`,
  `verify_batch(&[(claim, proof)], advisor)` as bb's `batch_verify_accumulators` (its `rho` binds
  every proof's round challenges' inverses and `G_0`, through a Poseidon2 transcript as bb's),
  and `srs_msm(scalars, advisor)` for any 2^15 scalars. Also `decode`, `digest` (SHA-256 of the
  claims' six fields each), `verify_encoded` (one claim: `verify`; several: `verify_batch`), and
  `encode_tx_base_proof`, which takes the claim from a tx base proof file's `RollupIO` public
  inputs (fields 8 to 13) and the IPA proof from its last 64 fields.
- **The SRS data.** `scripts/gen_ipa_srs.sh` runs `crates/avm-sim-ipa-srs`, which reads the first
  2^15 points of bb's `grumpkin_g1_v2.flat.dat` (`$CRS_PATH`, by default `~/.bb-crs`), checks their
  SHA-256 against `GRUMPKIN_G1_CHUNK_HASHES[0]` and each point on the curve, and writes to
  `crates/avm-sim-ipa/srs/` (git-ignored) the table of each point's multiples `2^(16j)·P`,
  `j < 16`, in the guest's limb layout, and a manifest. `avm-sim-ipa`'s build script compares the
  manifest with the one it expects and fails with what to run otherwise; the crate
  `include_bytes!`s the table and reads it in place (`srs.rs`, the one module allowed `unsafe`),
  so nothing is parsed or checked at run time. The generator takes about 3 s.
- **Programs and commands.** `zisk/program/src/bin/ipa.rs` and `sp1/program/src/bin/ipa.rs`;
  `zisk.sh build|execute|prove|profile --program ipa --ipa <dir>...` and
  `sp1.sh execute --program ipa --ipa <dir>...`. Each directory is a tx base proof directory (its
  `proof` is read); the host extracts the claim and the IPA proof and sends only those. One
  directory runs `verify`, several `verify_batch`. The guest panics on a claim that does not
  verify and commits the digest, which the host compares with a native run.
- **The MSM** (`avm-sim-ipa/src/msm.rs` and `avm-sim-crypto/src/buckets.rs`, `zisk.rs`): signed
  16-bit digits; digit `j` of scalar `i` adds table entry `(i, j)` (or its negation) to bucket
  `|d|`: 2^15 × 16 = 524,288 bucket additions and 2 × 2^15 additions for the weighted sum, no
  doubling. Buckets start at a fixed point (Grumpkin's generator) so no addition meets the point
  at infinity; in ZisK an addition is the affine chord as eight or nine `ARITH256_MOD`
  multiply-adds whose parameters stay in memory, and two additions into different buckets share
  one advised inverse.

## The optimizations

ZisK thin-LTO, one claim (`testdata/honk/private-only`), all measured. "Calls" is
`arith256_mod`; free calls are the advised inverses.

| # | Commit | What | Steps before | Steps after | Change | Calls before → after | Free calls after | ELF after | Needs |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | `b761b148c4` | Baseline: SRS points compiled in, `msm_unmerged` (Straus, width-5 NAF) | | 912,724,785 | | 8,371,562 | 1,664,373 | 2,336,344 | |
| 1 | `916ef77011` | Bucket method, 12-bit signed digits | 912,724,785 | 377,264,944 | −58.7% | 8,371,562 → 3,853,122 | 760,685 | 2,335,136 | |
| 2 | `392cb32ff1` | Tables of `2^(16j)·P` compiled in, one set of 2^15 buckets, no doublings | 377,264,944 | 266,710,408 | −29.3% | 3,853,122 → 2,845,772 | 559,215 | 33,792,544 | 1 |
| 3 | `bfef6f23b2` | Inverses straight from the advisor (`Advisor::inverse_mod`), without `advise`'s buffers and encoding (shared) | 266,710,408 | 243,782,615 | −8.6% | 2,845,772 → 2,845,772 | 559,215 | 33,792,600 | |
| 4 | `50c0962c49` | Grumpkin's affine chord and tangent as ZisK multiply-adds only: differences as products by `p − 1`, no software 256-bit arithmetic (shared) | 243,782,615 | 162,929,852 | −33.2% | 2,845,772 → 5,083,404 | 559,215 | 33,788,808 | 3 |
| 5 | `c3b0f0e741` | `Buckets`: buckets start at a fixed point, so an addition is the chord alone; equal or opposite points only show as a failed inverse check | 162,929,852 | 88,941,731 | −45.4% | 5,083,404 → 5,133,500 | 592,022 | 33,796,024 | 3, 4 |
| 6 | `b639d5cef7` | The bucket addition's calls with their parameters kept in memory: a call writes only the points' pointers | 88,941,731 | 65,223,140 | −26.7% | 5,133,500 → 5,133,500 | 592,022 | 33,797,432 | 5 |
| 7 | `1340f53419` | The IPA's entry points generic over the advisor, so the free call inlines | 65,223,140 | 58,079,653 | −11.0% | 5,133,500 → 5,133,500 | 592,022 | 33,805,560 | 5 |
| 8 | `d357228893` | The buckets' weighted sum with the buckets' own chord | 58,079,653 | 47,069,851 | −19.0% | 5,133,500 → 5,133,500 | 592,022 | 33,810,224 | 6 |
| 9 | `a4e5c3a0a1` | A point's 16 windows unrolled (kept under the 2% rule: small, local) | 47,069,851 | 46,135,350 | −1.99% | 5,133,500 → 5,133,500 | 592,022 | 33,816,544 | 2 |
| 10 | `ff7a55115f` | Two bucket additions with one advised inverse (of the product of their x-differences) | 46,135,350 | 41,072,736 | −11.0% | 5,133,500 → 5,657,738 | 329,903 | 33,827,272 | 6, 9 |

ZisK's cost estimate (variable) along the way: 94.09 G, 39.62 G, 28.38 G, 26.84 G, 21.09 G,
14.75 G, 11.83 G, 11.14 G, 9.94 G, 9.88 G, **10.14 G**. Commits 4 and 10 move work into the
precompile: 4 doubles the calls and still lowers the cost estimate; **10 lowers the steps by 11%
but raises the cost estimate by 2.7%** (9.88 G → 10.14 G), as its two extra multiply-adds per pair
cost the prover more than the free call and checks they replace. Dropping commit 10 is
independent of the others' code (only commit 9's loop is rewritten by it).

**Table sizes** (commit 2's code with fewer windows tabled, each pass with its own buckets and
doublings between passes; measured with the additions of that time):

| Table | ELF | Steps |
| --- | --- | --- |
| 16 windows, 1 pass (kept) | 33,792,544 | 266,710,408 |
| 8 windows, 2 passes | 17,015,328 | 284,756,657 (+6.8%) |
| 4 windows, 4 passes | 8,626,728 | 318,493,150 (+19.4%) |
| none, 12-bit windows (commit 1) | 2,335,136 | 377,264,944 |

Grumpkin's endomorphism would halve the table too, but in one pass it needs two sets of buckets:
2·(2^15·8) + 2·2^16 = 655 k additions, exactly the 2-pass count, plus a GLV decomposition of each
of the 2^15 scalars. It is therefore no better than 2 passes (estimated) and was not built.
`srs_msm` still takes a table of fewer windows (`TABLE_WINDOWS` in `msm.rs` and the generator).

## Tried and dropped

| What | Steps | Why dropped |
| --- | --- | --- |
| `ARITH256_MOD` as an inline `csrs 0x802` instead of ziskos's `syscall_arith256_mod` | 47,069,851 → 47,074,095 (+0.01%) | No gain: LTO already inlines ziskos's function. (The profile's line-table build does not, which is why its totals run 10–20% above `execute`'s.) |
| The digits computed in the bucket loop, from the scalars' halfwords | 47,069,851 → 49,364,400 (+4.9%) | Slower: the loop's registers spill |
| Halfword digits, still precomputed into a vector | 47,069,851 → 48,274,217 (+2.6%) | Slower than the generic digit code |
| Table entries holding `−y` too, so a positive digit needs no negation call | 47,069,851 → 46,232,653 (−1.78%); calls 5,133,500 → 4,854,434; cost 9.94 G → 9.58 G; ELF 33.8 → 50.6 MB | 2% rule: under 2%, and not small or local (table format, the buckets' API, the ZisK addition), for +16.8 MB of ELF |

## Ideas not tried

Estimates, in steps of the ZisK build for one claim, unless said otherwise:

- **Four additions per advised inverse** (Montgomery's trick over four buckets instead of two):
  about 3–5 fewer steps per addition, less the duplicate-bucket checks among four: **~1–2.5 M
  (2–6%)**, with more pressure on the cost estimate, as in commit 10.
- **The per-claim work of the batch form**, now ~3.1 M steps per extra claim: building each
  claim's `s` already scaled and adding it into the combined vector with multiply-adds whose
  parameters stay in memory, instead of `Fq` products and software additions: **~2 M per extra
  claim** (of the 3.1 M). For one claim, building `s` the same way: **~0.35 M (0.8%)**.
- **Pairing the weighted sum's additions**, as two independent running-sum chains over the two
  halves of the buckets (the high half scaled by 2^14 at the end): **~0.8 M (2%)**.
- **The free call's result written to memory by ZisK's DMA `inputcpy`** instead of four reads
  and four stores: **~1–2 M (2–4%)**, but it adds DMA operations, needs the present path for
  `--no-dma`, and ziskos has no such variant of its modular-inverse free call.
- **No bounds check and fewer spills in the bucket loop** (unchecked indexing into the buckets):
  **~0.5–1 M (1–2%)**.
- **The digits as a bucket index and a sign, precomputed**: **≤ 1 M (≤ 2%)**; both digit
  experiments above were slower, so measure before trusting it.
- **The small MSM and the final equation as one MSM**: **~0.1 M (< 0.3%)**.

## Where the remaining steps go

ZisK thin-LTO, 41,072,736 steps, by function from ziskemu's per-instruction counts on the
measured ELF (the `profile` command's line-table build counts 10–20% more):

| Part | Steps | Share |
| --- | --- | --- |
| Bucket additions (524,288, inlined in `msm`): 60.4 steps each | 31,687,862 | 77% |
| Weighted sum of the buckets (65,536 additions, unpaired): 64 each | 4,194,380 | 10% |
| Signed digits of the 2^15 scalars (5.8 per digit) | 3,046,407 | 7.4% |
| `verify_encoded` (building `s`: 32,767 `Fq` products; decoding) | 590,179 | 1.4% |
| Start-up (`_start`) | 524,277 | 1.3% |
| Transcript (Poseidon2), small MSMs (`C_0`, `U`, the final equation), `Fr` arithmetic | ~0.9 M | 2.2% |

A bucket addition in a pair is about 9.5 multiply-adds (from the measured calls: 5,657,738, less
65,536 × 9 for the weighted sum and ~87 k elsewhere, over 524,288 additions; ~3.5 steps each with
its pointer stores, estimated), half a free call with its result's stores and the check
(~10.5 steps, estimated), and ~15 steps of loop, digit and sign handling (estimated). The affine chord needs at least eight multiply-adds with an advised
inverse, so further gains are in the remaining overheads (the ideas above), not in the arithmetic.

## The batch form

ZisK default build, measured; public output equal to the native digest in every run:

| Claims | Steps | Per extra claim |
| --- | --- | --- |
| 1 (`verify`) | 40,680,807 | |
| 2 (`verify_batch`) | 44,016,350 | +3,335,543 |
| 7 (committed vectors) | 59,517,201 | +3,100,170 (2 → 7) |
| 39 (the corpus's epoch-32) | 158,665,087 | +3,098,371 (7 → 39) |

`--no-dma`: 1 claim 46,813,110; 7 claims 73,704,810 (+4,481,950 per extra claim, 1 → 7).
SP1: not measured (the batch form of 2 and 7 claims was not run).

Each extra claim costs its transcript, its small MSM `C_0` (32 points), the check
`C_0 == a_0·G_0 + a_0·b_0·U`, and its 2^15-coefficient `s` scaled into the combined vector; the
large MSM is paid once. That per-claim part was not optimized (see the ideas above).

## SP1

Work of a second agent in the same worktree, stopped by the user before the end. All numbers are
one claim (`testdata/honk/private-only`) on SP1's default build, **measured**, with public values
equal to the native digest, unless marked otherwise.

### Why the first SP1 run was so slow

The previous program asked SP1's unconstrained mode for every field inverse, through the same
advisor as the other SP1 programs. The MSM makes about 590 k affine additions (524,288 bucket
additions and 65,536 in the weighted sum), each with its own advised inverse, so about 590 k
unconstrained blocks. That is fine in cycles (unconstrained code is not counted) but not in
executor time:

- **The profiling build** (`sp1.sh`'s default, sp1-sdk's `profiling` feature) runs SP1's
  *portable* executor, an interpreter, which executes each block's software inverse (arkworks'
  binary extended Euclid, with conversions) instruction by instruction. The run was stopped after
  30 minutes. At the interpreter's measured ~12 M instructions/s (51 s for 599 M counted cycles,
  below) 30 minutes is about 21 G instructions, i.e. at least ~36 k per block (estimated).
- **The native (JIT) build** (`--no-profiling`) first crashed with SIGBUS: its gas estimation
  keeps two trace chunks of ~2.2 GiB in `/dev/shm`, which is 2 GB here
  (`Child native executor crashed, signal 7`). With `GAS_TRACE_CHUNK_THRESHOLD=16777216` it runs,
  but every unconstrained entry maps a copy-on-write view of the guest memory file
  (mmap + statx + munmap): `strace -c` counted ~63 k of each in ~20 s, i.e. ~3-4 k blocks a second,
  so ~590 k blocks take minutes. It was killed at 60 s.

**Fix** (in the feat commit, SP1 program only): the IPA program's advisor (`HookedInverses` in
`sp1/program/src/bin/ipa.rs`) answers `inverse_mod` through SP1's `FD_FP_INV` hook: the guest
writes the value and the modulus (big-endian) to that file descriptor, the executor computes the
inverse natively and returns it on the hint stream, and the caller checks it as before. No
unconstrained block at all; the cycles of the request and the read are counted. Later the batches
(below) cut the inverses to one per batch, about 2.6 k (estimated), so executor time is no longer
an issue: 10 s (native) at the last commit.

**Measuring on this host:** the native executor needs `GAS_TRACE_CHUNK_THRESHOLD` below the
default (2^24 entries used), which changes SP1's gas figure (more chunk boundaries): at the
baseline, gas 633,344,110 with 2^24 against 608,388,109 with the default chunking (profiling
build). Cycles are the same either way. The loop below used the native executor; its gas column
is with 2^24-entry chunks. Default-chunking gas (profiling build), where measured: baseline
608,388,109; after the batches 389,650,734; after the in-place multiplications 299,783,519.

### SP1 optimizations

One claim, cycles from the native executor (identical to the profiling build's where both ran).

| # | Commit | What | Cycles before | Cycles after | Change | `UINT256_MUL` after | Gas after (2^24 chunks) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | `bba7130ffa` | Baseline: the ZisK-tuned bucket MSM; off ZisK one advised inverse (FD_FP_INV hook) per addition, Fr's generic arithmetic | | 599,276,636 | | 2,417,460 | 633,344,110 |
| 1 | `e3ee3c6ee1` | Bucket additions in batches into distinct buckets, one advised inverse per batch (Montgomery's trick); a batch is made when an addition meets a bucket already in it (~225 additions, estimated from the call counts) | 599,276,636 | 383,607,663 | −36.0% | 3,463,642 | 415,285,409 |
| 2 | `ac051b5a3a` | The batch's arithmetic on limbs: own modular subtract/add (borrow/carry chains, one conditional), negated slope instead of negating `q.y`; touches `fr.rs` (`limbs`/`limbs_mut` on every target) | 383,607,663 | 335,643,741 | −12.5% | 3,463,642 | 382,034,431 |
| 3 | `1cb602a505` | Multiplications in place: every multiplier kept followed by Fr's modulus, as `UINT256_MUL` reads it, so a product passes two pointers instead of copying both operands and the modulus | 335,643,741 | 255,912,009 | −23.8% | 3,461,298 | 320,605,531 |
| 4 | `5174cdc91a` | Weighted sum by rows of 256 buckets: each row added into its columns' running sums in one batch, the running sums into the column sums in another | 255,912,009 | 218,132,964 | −14.8% | 3,590,368 | 285,353,564 |

Dependencies: 2-4 need 1; 3 needs 2's limb representation; 4 reuses the batch code of 1-3. ZisK
thin-LTO after commits 1, 2 and 3: 41,072,736 steps, same digest (measured); after 4: not run
(its ZisK path is the same code moved into a function).

**Where the cycles went before commit 4** (profile of `1cb602a505`, 255.9 M, SP1's sampling
profiler every 100 cycles): batch flush (inverses and chords) 46% (~224 cycles per bucket
addition), batch queueing (`Buckets::add`) 22.5% (~110 per addition), the unbatched weighted sum
24% (~950 per addition), the digits and loop 5.8%. At `5174cdc91a` that is about 400 cycles per
bucket addition (estimated: 218 M less ~20 M for the weighted sum and ~15 M of digits and the
rest, over 524 k).

**Tried and dropped:** sharing the batch code between the buckets and the rows through a closure
(`drain(each)`) or with the additions in a separate `Vec`: the closure was not inlined and the
bucket path got slower (248.1 M and, for the `Vec`, +9.2 M on the bucket path); explicit loops
over slots that hold their addition (committed) gave 218.1 M.

**Not tried** (estimates, SP1 cycles of one claim):
- The advised slope (hinted in one unconstrained block per batch) instead of Montgomery's trick:
  3 multiplications per addition instead of 6, plus a check: ~10-20 M (5-9%), with 32 bytes of
  fresh memory per addition.
- Fewer conditional reductions (unreduced sums feeding the multiplications), skipping the `x`
  comparison at queue time, cheaper queueing: ~10-30 M together.
- The digits and the rest (~15 M): as in ZisK's list.
- Making the epoch program's other SP1 advisors use the hook too: not considered further.

**Not measured:** the 7 committed claims (batch form) and per-claim costs, the epoch-32 SP1 check,
`sp1.sh check`, ELF size and default-chunking gas at `5174cdc91a`.

## Correctness

- **Tests** (`crates/avm-sim-tests/tests/ipa.rs`, `avm-sim-ipa` and `avm-sim-crypto`'s unit tests):
  every committed vector's claim verifies (the 2 of `testdata/honk`, the 5 of `testdata/epoch`;
  with `AVM_SIM_EPOCH_FIXTURE` set to the corpus, its 39 too); the claim and IPA proof extracted
  are those the Honk verifier returns; a changed `L_j` (two of them), `R_j`, `G_0`, `a_0`,
  evaluation, challenge or commitment is rejected; batches of 1, 2 and 7 claims verify and a batch
  with one changed `a_0`, `G_0` or `L_j` is rejected; `srs_msm` matches arkworks' Grumpkin MSM on
  random scalars and on all zeros, one term, all ones, all the largest scalar, and a repeated
  scalar with zeros between; the table's entries are on the curve and `2^16` times the previous;
  the signed digits recompose; the buckets' weighted sum is right through a cancellation to the
  point at infinity (restart) and an addition of equal points (doubling).
- **Special cases of addition.** Buckets never hold the point at infinity. In ZisK an addition
  takes the chord unless the advised inverse's check fails; only then are the points compared: a
  different x stops the program (a wrong advice), equal points double, opposite points put the
  bucket back to the offset and count its weight, subtracted at the end. A pair whose buckets are
  the same, or whose check fails, runs as two single additions. The weighted sum treats the point
  at infinity as `None`. Off ZisK the same special cases go through the same code, which the unit
  tests run; in ZisK, only the 39 + 7 real claims ran it, where no special case is expected.
- **Advice.** Every advised inverse is checked with one multiply-add (`inverse·v − 1 == 0`), the
  pair's inverse against the product of both differences; `Fr`'s and `Fq`'s `inverse_advised`
  still reject a non-canonical value.

## The end check

`avm-sim-crypto` changed (commits 3 to 6, 10: `Advisor::inverse_mod`, Grumpkin's affine formulas
in ZisK, the new `buckets`, the layout attributes of `Fr` and `Point`), so epoch-32 ran again
(`corpus/epoch-32`, 39 transactions), all measured:

| | Before (`9e746443d0`) | After (`ff7a55115f`) |
| --- | --- | --- |
| ZisK thin-LTO steps | 63,670,142 | 62,610,512 (−1.7%) |
| ZisK digest | `0x9e9adba7…1812`, equal to native | the same bytes, equal to native |
| SP1 cycles | 139,009,334 (recorded in the plan) | not measured (the SP1 commits change only the IPA's non-ZisK bucket code, the SP1 program and host, and make Fr's `limbs`/`limbs_mut` available on every target; the epoch program does not call the changed code, but this was not checked by a run) |
| SP1 public values | | not measured |

## Tests, fmt and clippy

- `cargo fmt --check` is clean in the main workspace, `zisk/program`, `sp1/program` and
  `sp1/script`; `cargo clippy --all-targets` is clean for the crates touched.
- `scripts/run_tests.sh` (which now runs `gen_ipa_srs.sh` first, then `cargo test --locked`,
  unoptimized): run once as is, then once with `--no-fail-fast` so that every test binary runs:
  **322 passed, 1 failed**, in 14.5 min on a 30-CPU quota.
- The one failure, `exports.rs`' `the_nodes_blob_opening_vectors_are_current`, reads
  `labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json` from the `labs` submodule, which
  is not checked out in this worktree (`labs/` is empty there). How I checked that it passes with
  the file: in the worktree, `cargo run --release --locked -p avm-sim-cli -- epoch blob-vectors
  testdata/epoch -o <scratch>/epoch_blob_opening.json` (the command the test names, which writes
  what the test compares) wrote 5 cases, 45,171 bytes, and `cmp` of that file with
  `/mnt/user-data/facundo/aztec-packages/labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json`
  found them identical. `labs` was neither checked out nor modified.
- **Time of the IPA tests**, measured, for deciding the script's default:

  | | Unoptimized (`run_tests.sh`) | `--release` |
  | --- | --- | --- |
  | `avm-sim-ipa` unit tests (5) | 99 s, and 127 s in the second run | 6–8 s |
  | `avm-sim-tests/tests/ipa.rs` (4) | 643 s | 38–40 s |

  Each runs full 2^15-point MSMs with arkworks inverses. Of the unoptimized suite's 14.5 min
  (compilation included), the IPA tests took about 12.8. `run_tests.sh` and the test profile are
  unchanged.

## What the build needs

- bb's Grumpkin SRS, `~/.bb-crs/grumpkin_g1_v2.flat.dat` (or `$CRS_PATH/…`), which
  `barretenberg/crs/bootstrap.sh` downloads.
- `scripts/gen_ipa_srs.sh` once (and after a change of the table's format); `zisk.sh` and
  `sp1.sh` builds, `run_tests.sh` and the bootstrap run it, and it returns at once when up to
  date. Every ZisK and SP1 guest binary and both host tools now link `avm-sim-ipa`, so they all
  need it, and the IPA binaries carry the 32 MiB table.

## Decisions taken along the way

- **Batched inversion, against the plan's cost-model note.** The note says an advised inverse is
  nearly free, so batched inversion is pointless. Measured in steps it is not free: the free call
  (two parameters, the call, five reads), four stores of its result, the check's multiply-add and
  a four-limb compare cost ~24 steps, against ~3.5 for one more multiply-add with its parameters
  in memory. Sharing one inverse between two additions (commit 10) took 11% of the steps off. It
  also raised ZisK's cost estimate by 2.7%; I kept it because steps are the number to minimize.
- **A generator, not only a build script, for the SRS data.** The table needs about 8 M curve
  doublings, which an unoptimized build script would take minutes over. The generator runs
  optimized from `gen_ipa_srs.sh`; the build script only checks the manifest and points to the
  script.
- **`Fr` is `repr(transparent)` and `Point` `repr(C)`**, so that the compiled-in table is read in
  place as points; neither changes a layout.
- **Shared changes kept shared**, as they lowered epoch-32 too: `Advisor::inverse_mod` (with a
  default through `advise`, so SP1's advisor and others are unchanged) and Grumpkin's affine
  formulas in ZisK. The IPA-specific code (`Buckets`, `BucketAdd`) is new and used by no other
  program.

## Could not do

- The `exports.rs` test above needs the `labs` submodule, absent from the worktree.
- SP1, not done when the user stopped the work: the 7-claim batch, the epoch-32 SP1 check, the
  ZisK recheck of the last SP1 commit (`5174cdc91a`), the SP1 numbers with the default gas
  chunking and the ELF size at the last commit, `sp1.sh check`, and the main workspace's full test
  run. See "SP1".

## Commits

The 12 commits are on `fc/avm-sim-rs` in the main checkout (fast-forwarded from `9e746443d0` to `ff7a55115f`; `cargo test --release --locked -p avm-sim-crypto -p avm-sim-ipa -p avm-sim-tests` passes there, `exports` included). They were made on branch `worktree-agent-ab81b1784269b5ba4`, worktree
`/mnt/user-data/facundo/aztec-packages/.claude/worktrees/agent-ab81b1784269b5ba4`, on top of
`9e746443d0`, local only:

| Commit | |
| --- | --- |
| `1d24a48edf` | feat(avm-sim-rs): the IPA check of Grumpkin claims over bb's 2^15-point SRS |
| `b761b148c4` | feat(avm-sim-rs): the IPA check as a ZisK program, with --program ipa in zisk.sh |
| `916ef77011` | perf(avm-sim-rs): the IPA's SRS MSM by the bucket method |
| `392cb32ff1` | perf(avm-sim-rs): the IPA's SRS MSM over tables of the points' multiples |
| `bfef6f23b2` | perf(avm-sim-rs): field inverses straight from the advisor, without advise's encoding |
| `50c0962c49` | perf(avm-sim-rs): Grumpkin's affine chord and tangent as ZisK multiply-adds only |
| `c3b0f0e741` | perf(avm-sim-rs): Grumpkin buckets that start at a fixed point, for the IPA's MSM |
| `b639d5cef7` | perf(avm-sim-rs): the bucket addition's precompile calls with their parameters kept in memory |
| `1340f53419` | perf(avm-sim-rs): the IPA's entry points generic over the advisor |
| `d357228893` | perf(avm-sim-rs): the buckets' weighted sum with the buckets' own chord |
| `a4e5c3a0a1` | perf(avm-sim-rs): the IPA MSM's windows of a point unrolled |
| `ff7a55115f` | perf(avm-sim-rs): two bucket additions with one advised inverse |
| `bba7130ffa` | feat(avm-sim-rs): the IPA check as an SP1 program, with --program ipa in sp1.sh |
| `e3ee3c6ee1` | perf(avm-sim-rs): bucket additions off ZisK in batches with one advised inverse |
| `ac051b5a3a` | perf(avm-sim-rs): the bucket batches' additions on limbs, with their own modular add and subtract |
| `1cb602a505` | perf(avm-sim-rs): the bucket batches' multiplications in place, with SP1's operand layout kept |
| `5174cdc91a` | perf(avm-sim-rs): the buckets' weighted sum off ZisK by rows, a row's additions in one batch |

The last five are on branch `worktree-agent-ab81b1784269b5ba4` only (local, not merged into
`fc/avm-sim-rs`); the worktree is clean.

## Addendum (2026-11-21): the table holds 8 windows

The MSM above ("What was built", "Where the remaining steps go") uses a table of all 16 windows
in one pass. Since `30e7dc7c9b` the table holds 8 windows (16 MiB), and the SRS MSM makes two
passes over it, each with its own buckets:
- the same 524,288 bucket additions;
- a second weighted sum of 2^15 buckets, 65,536 more additions;
- 128 doublings between the passes.

Each pass's digits are stored together, so that the unrolled windows keep constant offsets.

**Why:** ZisK's assembly emulator (`--asm`) accepts at most 2^22 words (32 MiB) of initialised
data. The 16-window table alone filled that, so the epoch guest was 23,176 words over, and `--asm`
failed in `ROM_SETUP`.

**Cost:** "Table sizes" above measured this layout at +6.8% steps, with the additions of that
time. At today's cost of about 61 steps per weighted-sum addition, the second weighted sum is about
4 M steps (**estimated**). The IPA program was not measured again. The epoch's numbers are in
`RUNPOD_DEPLOY.md`, section 7 ("Blocked").
