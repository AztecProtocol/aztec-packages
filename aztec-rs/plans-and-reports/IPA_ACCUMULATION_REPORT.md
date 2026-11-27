# Checking the epoch's IPA claims: report

2026-11-21. Six local commits, made in the worktree
`/mnt/user-data/facundo/aztec-packages/.claude/worktrees/integration-honk-ipa` (branches
`ipa-accumulation`, then `ipa-slope-tape`). `fc/avm-sim-rs` is fast-forwarded to the last one,
`5036f7f804`; nothing is pushed. Every number is ZisK steps of the thin-LTO build, **measured**,
with the program's public output equal to the native run's, unless marked **estimated**.

## Result

The epoch program now checks the IPA claims of its tx base proofs. It folds them into one claim,
the host proves that claim natively, and the program fully checks the folded claim (method 4
below). The host also records the slopes of the folded claim's SRS MSM, so that MSM's point
additions need no inverse. That makes the emulation about 3× faster (see "Emulation time" below).

| | Before | After | Change |
|---|---|---|---|
| epoch-32 (39 txs), steps | 47,183,679 | 107,972,246 | +60,788,567 |
| `testdata/epoch` (10 txs), steps | not measured | 68,621,598 | |
| `testdata/epoch`, emulation (`ziskemu -m`) | not measured | 6.8 s | |
| `testdata/epoch`, input | not measured | 18.6 MB | 17.8 MB of it is slopes |
| Epoch ELF, ZisK thin | 1,241,672 B | 35,003,720 B | +33.8 MB (the SRS table) |

The "before" number is from the integration report: the same epoch code without the IPA check.
In the IPA program, the same 39 claims take 61,000,733 steps through their fold, which matches
the epoch's increase. ZisK's cost estimate for epoch-32 was last measured before the slopes
(commit 3): 19,687,448,599 variable, against 6,842,931,922 without the IPA check (+12.8 G).

Cost model of the IPA part, from the IPA program: **41.4 M once + 0.50 M per claim**. Before the
slopes the fit through 2 and 39 claims was 43.4 M + 0.50 M per claim. The slopes take 1.97 M off
the fixed part, at 1 claim and at 39, and leave the per-claim cost unchanged.

| | One fixed check | Per claim |
|---|---|---|
| Method 2: bb's `batch_verify_accumulators`, the starting point | 40.0 M | 3.16 M |
| Method 3: full RLC | 40.2 M | 2.52 M |
| **Method 4: fold, host-proved (now in the epoch)** | 43.4 M (41.4 M with the slopes) | **0.50 M** |

Only method 4 was measured with the slopes. The other methods end with the same SRS MSM, so the
slopes would take about the same 2 M off their fixed check (**estimated**).

The host proves the folded claim (fold included) in 0.88–1.15 s on 8 threads and 3.9–4.1 s on
1 thread, for 1 to 39 claims. This was measured on the shared dev host, before the switch to
SHA-256 challenges, which only touches the cheap native fold.

## How N claims can be checked

An IPA claim's check has two parts:
- **A cheap part.** bb's Poseidon2 transcript gives the 15 round challenges `u_j`. Then the check
  `C_0 = a_0·G_0 + a_0·b_0·U`, where `C_0 = C + v·U + Σ (u_j^-1·L_j + u_j·R_j)` (about 31
  points) and `b_0 = s(x)`.
- **An expensive part.** `G_0 = <s, SRS>`, one MSM over the 2^15 SRS points. Its scalars are the
  2^15 coefficients of the challenge polynomial `s = Π (1 + u_j^-1·X^(2^j))`. The MSM is about
  40 M of a single claim's 43.07 M.

| | Method | Per claim | For | Against |
|---|---|---|---|---|
| 1 | Check each claim separately | 43 M | — | pays the SRS MSM N times |
| 2 | RLC of the deferred `G_0` checks: `<Σ ρ^i·s_i, SRS> == Σ ρ^i·G_0,i` (bb native, `verify_batch`) | 3.16 M | bb's code; no prover help | each claim expands its `s_i` (2^15 coefficients); each claim's own small MSMs |
| 3 | RLC of every check of every claim: one MSM over the proofs' points, one over the SRS (`verify_combined`) | 2.52 M | no prover help; the small MSMs merge into one | still the 2^15 expansion per claim |
| 4 | Fold, n-ary (bb's `IPA::accumulate`): each claim's relation check by RLC, then the claims fold into `Σ α^i·G_0,i` opening at `r` to `Σ α^i·s_i(r)`; the host proves that claim (`fold`, `verify_folded`) | 0.50 M | no per-claim SRS work | a host-side IPA prover; one 64-field proof in the epoch input |
| 5 | Defer: output the accumulator and check it in another proof | ~0.5 M (estimated) | the SRS MSM leaves the epoch program | someone still checks it; L1 cannot (2^15 Grumpkin points) |

**The final check costs the same whatever the method.** Every method that batches ends with one
MSM over the 2^15 SRS points, and its cost hardly depends on the scalars. Method 4's final check
also verifies the folded claim fully: that adds one transcript, one expansion and the small MSMs,
hence its 43.4 M against 40.0 M. The only way to pay less is method 5.

**No RLC avoids the per-claim expansion.** `Σ ρ^i·s_i` does not factor across claims, so each
claim touches all 2^15 entries of the combined vector, which stays in memory across claims. Only
the fold removes this work, because the prover handles the combined polynomial.

## Measurements: the IPA program

The claims are those of `testdata/honk/private-only` (1), with `testdata/honk/public` (2), with
`testdata/epoch/txs/0..4` (7), and the 39 tx base proofs of `corpus/epoch-32` (39).

| Claims | Method 2 | Method 3 | Method 4 |
|---|---|---|---|
| 1 | 43,074,108 (`verify`) | 43,074,108 (`verify`) | 43,752,122 |
| 2 | 46,326,268 | 45,211,730 | 44,365,282 |
| 7 | 62,164,877 | 58,023,642 | 47,112,220 |
| 39 | 163,403,069 | 138,621,136 | 62,972,544 |
| Fit: fixed + per claim (2 to 39) | 39,997,792 + 3,164,238·N | 40,162,573 + 2,524,578·N | 43,359,484 + 502,899·N |
| 7 claims against the fit | +0.03% | +0.33% | +0.50% |
| Cost estimate per claim (2 to 39) | 0.397 G | 0.319 G | 0.074 G |

The costs grow linearly. Method 2's 1- and 7-claim numbers are from the integration, on the same
IPA code. Method 4 decreases slightly per claim as N grows: 0.61 M from 1 to 2 claims, 0.50 M
from 7 to 39, because the bucket MSM over the proofs' points amortizes.

**The challenges' hash.** Methods 3 and 4 were first measured with their challenges from a
Poseidon2 transcript of each claim's `u_j^-1`, `G_0` and `a_0`, modelled on bb's batch rehash.
That cost 2.64 M and 0.62 M per claim, and 143,310,808 and 67,674,451 steps for 39 claims.
SHA-256 over the claims and their proofs saves 0.12 M per claim (commit 3).

**Where method 2's 3.16 M per claim went.** This is from the profile of the 39-claim batch, in the
line-table build (190.9 M), scaled to the measured build. The split is **estimated**:
- about 1.9 M expanding `s_i`: Fq products that copy their operands, and software additions into
  the combined vector;
- about 0.6 M for the claim's own Straus MSMs (`U`, `C_0`, the relation);
- about 0.4 M for bb's Poseidon2 transcript.

Method 3 removes the second item (the small MSMs merge into one) and keeps the first. Method 4
removes both.

**Method 4's 0.50 M per claim** was not profiled. From the parts, **estimated**: bb's transcript
about 0.4 M, which the tx base proofs fix. The remaining ~0.1 M is the claim's 2,240 bytes in
the SHA-256 seed (35 blocks), its 33 points in the relation MSM, its `G_0` in the fold's MSM, and
`s_i(r)` (15 products).

## Emulation time: slopes from the host

**The problem.** With the IPA check, the epoch emulated about 5× slower per step: 3.1 Msteps/s,
against 16.6 Msteps/s without it. Step counts were not affected. The cause is ZisK's free call for
a modular inverse:
- ziskemu answers it with num-bigint's `BigUint::modinv`, 44 µs each, measured natively. So does
  the Rust emulator that the prover runs. The assembly emulator's C library uses GMP instead.
- epoch-32 made 369,890 free calls. Most of them are the inverses of the SRS MSM's bucket
  additions, one per pair of additions. At 44 µs each, that is about 16 s of the 20–23 s of every
  IPA run.

A ZisK free call is one of a fixed table of native functions. SP1's unconstrained mode runs
arbitrary guest code, but ZisK has nothing like it. So any other advice has to come from the host,
through the input.

**Two prototypes**, both on the IPA program with the same 39 claims, folded:

| | Steps | Emulation |
|---|---|---|
| Before | 62,972,544 | 21.4 s |
| B: Montgomery batches of up to 16 bucket additions per inverse, in the guest | 91,315,678 | 14.2 s |
| **C: the slopes recorded by the host (taken)** | **61,000,733** | **6.8 s** |

**B** batches additions into distinct buckets, with one inverse free call per batch. That is
fewer free calls, but choosing the batch and the extra products cost 28.3 M steps, and emulation
is still 14.2 s. It was not taken. Its branch `ipa-batched-inverses` (`6983e0dc0f`) is kept, not
merged.

**C** takes no inverse in the SRS MSM:
- **Recording.** The host runs `verify_folded` natively with a `SlopeRecorder` as its advisor. It
  is the same function, with the same claims and proof, as the guest's. The recorder writes down
  the slope of each of the SRS MSM's bucket additions, in order.
- **Replay.** The guest runs `verify_folded` with a `SlopeTape` of those slopes, and its SRS MSM
  adds with a `SlopeAdder`. For `b + q` (with `q` possibly negated, `±q.y`), it takes the slope
  `μ = (b.y − ±q.y)/(q.x − b.x)` from the tape. It checks `μ·(q.x − b.x) + ±q.y == b.y` with one
  multiply-add. Then it sets `x = μ² − b.x − q.x` and `y = μ·(x − q.x) − ±q.y`.
- **Why it is sound.** When `b.x ≠ q.x`, the check fixes `μ`. A wrong slope makes the program
  panic; it can never give a wrong sum. Equal `x` (a doubling, or `b = −q`) is decided before any
  slope is read, by the same code as before. A tape that runs out panics too.
- **The reuse.** The host and the guest run one MSM, one bucket loop and one sequence of
  decisions, and they differ only in the advisor. Lockstep therefore holds by construction, and
  the only new code on the replay path is the addition that checks a slope.
- **Steps.** The addition is also cheaper than the paired one it replaces, which needed an
  inverse check per pair: 1.97 M fewer steps.

**C's results:**

| | Steps before | Steps with C | Emulation before | Emulation with C |
|---|---|---|---|---|
| IPA program, 39 claims folded | 62,972,544 | 61,000,733 | 21.4 s | 6.8 s |
| IPA program, 1 claim folded | 43,752,122 | 41,781,307 | 19.2 s | 4.2 s |
| epoch-32 (39 txs) | 110,100,570 | 107,972,246 | not measured | 9.3 s |
| `testdata/epoch` (10 txs) | 70,630,225 | 68,621,598 | 18.3–22.9 s | 6.8 s |

At 9.0 Msteps/s, the 39-claim IPA program is still slower than an epoch without the IPA check.
The rest of the IPA check still takes inverse free calls, which were not counted.

**C's costs:**
- **Input.** About 557 k slopes, whatever the number of claims: they belong to the folded claim's
  one SRS MSM. At 32 bytes each that is 17.8 MB, so `testdata/epoch`'s input grows to 18.6 MB.
- **Host time.** Recording takes 3.1–4.0 s on one thread, on top of the fold's proof (about 1 s on
  8 threads). The recording is a native `verify_folded`, which spends most of its time on a native
  inverse per slope (**estimated**, not profiled).
- **A faster recorder** was not built. It would batch the native inverses of additions into
  distinct buckets with Montgomery's trick, as the native bucket adder does. That would be about
  1 s instead of 3.1–4.0 s (**estimated**). It would be a second path that must ask in the guest's
  order, though, where today the host replays with the guest's own adder.

**Measuring steps faster** (commit 4). `zisk.sh execute --steps-only` runs ziskemu with `-m`
(metrics) instead of `-X` (statistics). That takes about half the time for the same steps:
19.6 s against 42.8 s on `testdata/epoch` before the slopes. It reports the steps and the
emulation time, but no precompile or free-call counts and no cost estimate. Every number in this
section comes from it.

## What was built

**`avm-sim-ipa`** (commits 1 and 3):
- **`read_rounds`:** a claim's transcript without its checks. `reduce`, and so `verify` and
  `verify_batch`, run on it unchanged.
- **`verify_combined` (method 3):** claim `i`'s relation check is weighted by `ρ^(2i)` and its
  `G_0 == <s_i, SRS>` by `ρ^(2i+1)`. That is one MSM over the proofs' points (`msm_buckets`) and
  one over the SRS. It still rejects a wrong `G_0`, as bb's verifier does.
- **`fold`, `Folded::polynomial`, `verify_folded` (method 4):**
  - Every claim's relation check is combined with powers of `ρ` into one MSM that must sum to the
    identity.
  - The folded claim is the commitment `Σ α^i·G_0,i` opening at `r` to `Σ α^i·s_i(r)`.
  - `verify` checks it with the host's proof.
- **`Challenges`:** `ρ`, `α` and `r` for both methods. SHA-256 of every claim's 6 fields and its
  proof's 64, as 32 big-endian bytes each, gives a seed. Challenge `k` is SHA-256(seed ‖ k) with
  its top three bits cleared: uniform below 2^253, so below Grumpkin's scalar modulus.
- **`prover` (feature `host`):** bb's `IPA::compute_opening_proof` with arkworks, using the
  classical fold `a' = a_lo + u·a_hi`, `b' = b_lo + u^-1·b_hi`, `G' = G_lo + u^-1·G_hi`. bb's
  prover rescales its fold internally, but the transcript and the proof are the same. `L_j` and
  `R_j` are computed on two threads, the generators' fold on `threads` threads. `prove_folded`
  runs `fold` natively and proves the folded claim.
- **Encodings:** `encode_proof` and `decode_proof`, and `verify_encoded_folded`.
- **`verify_encoded`** checks several claims with `verify_combined`.

**The IPA program** (`zisk/program/src/bin/ipa.rs`, `zisk/script`, `zisk.sh`):
- After the claims, the input has the folded claim's proof, which is empty unless `--ipa-fold` is
  given.
- With `--ipa-fold` the host proves the fold and prints the time (`--ipa-fold-threads`, 8 by
  default), and the program uses `verify_folded`.
- The SP1 IPA program is unchanged: several claims go through `verify_combined` there.

**The epoch program** (commit 2):
- **Input:** a new frame, the folded claim's IPA proof, after the transactions' frames
  (`FORMAT_VERSION` 10 → 11). It is empty for an epoch without transactions.
- **Fixture loader** (`fixture::load`): extracts each tx base proof's claim and IPA proof and
  proves their fold on up to 8 threads. It adds about 1 s per load on the host.
- **`run`:** after the Honk batch verification, `verify_folded` runs on each proof's `RollupIO`
  claim and IPA proof (as `avm_sim_honk::Reduced` returns them).
- **Advisor:** `run` and `run_frames` are now generic over the advisor, so the IPA check's free
  calls inline, as in the IPA program. Every caller already passed a concrete advisor.
- **SP1:** the SP1 epoch program shares this code, so it checks the claims too.

**The slopes** (commit 5):
- **`avm-sim-crypto`:**
  - `Advisor` gains `gives_slopes` (false by default) and `negated_slope`, which by default
    computes the slope with the advisor's inverse.
  - `SlopeRecorder` wraps an advisor and records every slope it gives. `SlopeTape` gives them
    back in order, and panics when they run out.
  - `Buckets` takes its adder as a type parameter, by default the curve's.
  - `SlopeAdder` is the addition with a given slope. On ZisK it makes 7 arith256_mod calls with
    prebuilt parameters (`zisk::SlopeAdd`); natively it does the same with `Fr` arithmetic.
- **`avm-sim-ipa`:**
  - `srs_msm` adds with `SlopeAdder` when the advisor gives slopes, and with the curve's adder
    otherwise.
  - `prover::folded_slopes` records the slopes of `verify_folded`.
- **Epoch input:** a words frame of slopes after the IPA proof's frame (`FORMAT_VERSION` 11 → 12).
  The fixture loader records them, which adds 3.1–4.0 s per load to the fold's ~1 s. The program
  replays them when the frame is not empty.
- **IPA program:** `--ipa-slopes` (with `--ipa-fold`) passes the slopes after the folded proof.

**`zisk.sh execute --steps-only`** (commit 4): ziskemu with `-m`; see "Measuring steps faster"
above.

**How it differs from bb:**
- **The fold.** bb folds two accumulators at a time, in the merge circuits, and proves each new
  claim. Here all N fold at once and only the last claim is proved.
- **The relation checks.** bb checks each one separately; here they are combined with powers of
  `ρ`.
- **The challenges `ρ`, `α`, `r`** come from SHA-256 of every claim's fields and its full IPA
  proof. bb's batch rehash instead hashes each claim's `u_j^-1` and `G_0` with Poseidon2. These
  are the verifier's own challenges: no tx base prover sees them, and the host derives them with
  the same code. The digest fixes everything the checks read, so the binding does not rest on the
  127-bit round challenges, and SHA-256 is a ZisK precompile. Only bb's per-claim transcripts and
  the folded claim's proof transcript, which `verify` (bb's `reduce_verify`) reads, stay
  Poseidon2.

## Tests, fmt, clippy

- **The whole workspace in release** (`cargo test --release --locked --workspace --no-fail-fast`),
  at commit 2: **338 passed, 0 failed**. That is 334 before plus 4 new tests. After commit 3,
  which changes only `avm-sim-ipa`, the `avm-sim-ipa` unit tests and the `ipa` and `epoch` test
  binaries pass: 5 + 6 + 32.
- **New tests:**
  - **The prover:** a proof of a random polynomial verifies; a claim with a wrong evaluation does
    not.
  - **Method 2** (`verify_batch`, which the programs no longer call) is still tested directly: it
    accepts all 7 claims and rejects a changed `G_0`.
  - **Method 4 on the 7 committed claims:**
    - the fold verifies, with the same digest as method 3;
    - a fold proof for another set is rejected, and so is a changed folded `a_0`;
    - a member with a changed `a_0`, `G_0`, `L_j` or evaluation can't be proven or verified.
  - **The epoch:** a changed `a_0` in the IPA proof frame is rejected (`EpochError::Proof`).
- **Changed tests:**
  - The existing batch test now runs method 3 (accepts the set; rejects a changed `a_0`, `G_0` or
    `L_j`).
  - The epoch fixture's frame count is one higher.
- `cargo fmt --check` is clean (workspace, `zisk/program`, `sp1/program`), and so is `cargo
  clippy --release --locked --all-targets`: on the workspace at commit 2, and on the changed
  crates at commit 3.
- `scripts/sp1.sh build` builds every SP1 program and the host (at commits 2 and 5); nothing in
  SP1 was run.
- **At commit 5, the whole workspace in release: 339 passed, 0 failed.** One test is new: slopes
  recorded by the host replay through `verify_folded` with a `SlopeTape`, and a changed slope makes
  it panic. The epoch fixture's frame count is one higher again.
- At commit 6, `cargo fmt --check` (workspace, `zisk/program`, `sp1/program`) and `cargo clippy
  --release --locked --workspace --all-targets` are clean.

## Guest sizes

| ELF | Before | Fold (commit 3) | Slopes (commit 5) |
|---|---|---|---|
| ZisK `ipa`, thin | 33,837,384 | 33,889,616 | 33,938,256 |
| ZisK `epoch`, thin | 1,241,672 | 34,957,584 | 35,003,720 |
| SP1 `ipa` | 33,823,128 | 33,854,696 (commit 2) | 33,857,576 |
| SP1 `epoch` | 1,070,960 | 34,772,264 (commit 2) | 34,864,472 |

## Not done

- **SP1 was not measured**, as asked. It was only built. Its epoch program now pays the IPA check
  too, and it takes the slopes as well, since the fixture always records them. Its additions then
  check each slope with `Fr` arithmetic instead of using its batched adder with unconstrained
  inverses; which costs less there is unmeasured. The SP1 IPA program takes no slopes.
- **No ZisK proof was made**, only executions. The epoch input is now 18.6 MB; that size was not
  checked against the prover's input limits.
- **No fat-LTO builds:** thin only. The fat build is usually 1.5–3.5% fewer steps.
- **No precompile-level optimization**, as asked. An example would be the expansion of `s` as
  fused multiply-adds. That would help method 3 most; in method 4 only the folded claim's single
  expansion (about 1.9 M) is left.
- **Crypto-level options not taken** (estimated):
  - add the folded claim's own relation check to the claims' combined MSM, which saves its two
    small Straus MSMs, about 0.5 M, once;
  - give the folded claim's proof a SHA-256 transcript instead of bb's Poseidon2 one. The host
    makes that proof, so its transcript is ours to choose. It saves about 0.3 M, once;
  - defer the final check (method 5), a decision about the system rather than this program.
- **The host prover was not parallelized further.** The MSMs are arkworks' single-threaded ones
  (two at a time). About 1 s on 8 threads is far less than proving the 61 M steps. The slope
  recording (3.1–4.0 s, one thread) was not batched either; see "C's costs".
- **The remaining free calls** were not counted or removed: the IPA check outside the SRS MSM
  still takes inverses.

## Commits

| # | Commit | |
|---|---|---|
| 1 | `725f3791b6` | feat(avm-sim-rs): IPA claims checked as one combination of all their checks, or through their fold |
| 2 | `2e3ce5fed9` | feat(avm-sim-rs): the epoch program checks the tx base proofs' IPA claims through their fold |
| 3 | `43c94bb476` | perf(avm-sim-rs): the IPA batch challenges from SHA-256 of the claims and their proofs |
| 4 | `edd8da6d52` | feat(avm-sim-rs): zisk.sh execute --steps-only, for the steps without ziskemu's statistics |
| 5 | `e92b167b86` | perf(avm-sim-rs): prototype: the slopes of the IPA's bucket additions recorded by the host |
| 6 | `5036f7f804` | docs(avm-sim-rs): zisk.sh documents --ipa-slopes |

`fc/avm-sim-rs` is at commit 6. Prototype B is `6983e0dc0f` on branch `ipa-batched-inverses`, on
top of commit 4. Scratch logs:
`/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/5c964e34-93fc-41bf-8a0f-4095106f6bed/scratchpad/acc/`.

## Addendum (2026-11-21): the SRS table halved

The ELF sizes in "Result" and "Guest sizes" are for the 16-window SRS table (32 MiB). Since
`30e7dc7c9b` the table holds 8 windows (16 MiB), so that the epoch guest fits ZisK's `--asm`
limit of 2^22 words of initialised data. The SRS MSM makes two passes, with one more weighted
sum of 2^15 buckets. Those 65,536 additions also take their slopes from the tape, so each epoch's
input grows by 2.1 MB.

Measured on `epoch-72` with the thin build:

| | Value |
|---|---|
| ELF | 18,199,392 B |
| Initialised data | 2,121,033 words (limit 4,194,304) |
| Steps | 205,250,530 |
| `ziskemu -m` | 16.3 s |
| Input | 25.1 MB |
| Public output | unchanged, equal to the native digest |

`testdata/epoch`, the IPA program and the SP1 guests were not measured again.
