# chonk-epoch input builder speed-up: plan

This plan is for one agent that has not seen the discussion behind it. Read all of it before starting.
Work in your own git worktree, and write a report at the end (section 5). Sections 1 and 2 are
context and rules. Section 3 is the work. Section 4 is what comes later and is **not** part of this
plan.

**Status (2026-11-23):** M0–M4 are done, in commits `d26a1dcb2b`..`1968fa84e4` on `fc/avm-sim-rs`.
`EPOCH_BUILDER_REPORT.md` has the results: the builder went from 9.8 s to 2.0 s on 16 CPUs, and
chonk-epoch's steps grew by 0.31%. **Section 3b (M5–M10) is the follow-up, not started yet.** If you
are implementing it, read the report first. Sections 1 and 2 still apply, as amended in section 3b.

## 1. Context

### 1.1 Goal and decisions

`chonk-epoch-input-builder` makes the input of the chonk-epoch ZisK guest
(`aztec-rs/zisk/program/src/bin/chonk-epoch.rs`) from an epoch fixture. On `corpus/epoch-72-sha256`
(79 txs, 39 of them public, in 32 checkpoints of one block each, 8 blocks empty) it takes **9.1–9.8 s** of
compute. The goal is to understand what a live prover would pay and to cut that, starting with the
three biggest costs. Expected result: about 2.5–3.5 s on 32 cores (an estimate).

The user decided:
1. **TripleIPA advice on the host with a real MSM** (arkworks), not with the guest's code.
2. **A small guest change for the slope tape.** `SlopeAdder` gets the rows-and-columns weighted sum
   that the native `GrumpkinAdder` already uses. Then a batched host recorder writes the tape
   instead of computing one inverse per slope. Budget: the chonk-epoch guest's ZisK steps may grow
   by **less than 1%**. The expected growth is about zero (section 1.5).
3. **No thread caps.** The builders use every core the machine gives them, probably 16 or 32 on a pod.
   arkworks' `parallel` feature is on for host builds, as long as it changes no order of operations
   that the guest depends on (section 1.6).
4. **Only chonk-epoch matters.** honk-epoch and the IPA program share some of the code that
   changes. They must keep building and passing their tests, but they are not measured.

### 1.2 What the builder does

The input is a sequence of frames (`aztec-rs/crates/aztec-epoch/src/input.rs`):

```
frame 0            Header (words)                      every block and checkpoint
per tx, in order:  Chonk proof (bytes)
                   + GuestInput words, public txs only
tail:              TripleIPA advice (bytes)           79 × (3 commitments + C), 256 B each
                   folded IPA proof (bytes)
                   SRS MSM slopes (words)              ~557k slopes × 32 B = 17.8 MB
last frame         trees' witness (words)             one tape for the whole epoch
```

The builder (`aztec_epoch_chonk::fixture::load` → `aztec_epoch::fixture::load_with_report` and
`aztec_epoch_chonk::fixture::frames`) takes as given what the node and bb produced:
- `fixture.json`: headers, blob fields, L1-to-L2 messages, and the start-state witnesses;
- the AVM inputs;
- `blobs.json`: the KZG commitments and proofs, made separately by `aztec-rs epoch blobs`;
- the Chonk proofs.

From those it:
- re-runs the transition natively, recording the trees' witness, with the public transactions
  simulated against the node's AVM hints;
- reduces each Chonk proof (`reduce_deferred`) and computes its TripleIPA advice (`advice`);
- proves the folded TripleIPA claim (`prove_folded_advised`);
- records the slopes of the folded claim's SRS MSM (`folded_advised_slopes`);
- with `--expected-output`, runs the program natively on the frames it wrote
  (`aztec_epoch::run_frames`), which is the guest's code.

### 1.3 Baseline measured on 2026-11-23

Three runs of `chonk-epoch-input-builder --chonk-epoch corpus/epoch-72-sha256 --expected-output`,
with temporary timers, since removed. The dev host was shared, so the ranges are noisy.

| Builder phase | ms |
|---|---|
| Parse `fixture.json` + `blobs.json`, header, AVM inputs (msgpack ~30) | ~60 |
| Start state: 314 witness paths, hashed up to the root | 169–229 |
| Transition, recording (simulations 9–12, `trees.clone().snapshots()` per public tx 117–131) | 252–285 |
| 79 × `fields_from_bytes` + `reduce_deferred` | 126–155 |
| **79 × `triple_ipa::advice`** | **3,135–3,357** |
| **`prove_folded_advised`** (`min(8)` threads) | **1,309–1,561** |
| **`folded_advised_slopes`** | **3,862–4,332** |
| Assembling frames, converting to bytes | ~20 |
| Total before the native run | 9,091–9,773 |

| Native run phase | ms |
|---|---|
| 79 × `reduce_deferred` + tx hashes and anchor hashes | 146–201 |
| Batched pairing points + check | 1,041–1,233 |
| TripleIPA `verify_folded_advised`, slopes given | 479–539 |
| Transition, replaying (simulations 9–11) | 114–141 |
| D and E MSMs | 65–70 |
| Total | 1,871–2,188 |

The uninstrumented process wall times were 11.8 s without `--expected-output` and 13.4 s with it:
startup, VK parsing and writing the 27 MB input come on top. JSON is not a cost worth fixing, and
neither is recording the witness. **About 92% of the builder is the IPA work**: the advice, the
folded proof and the slopes.

### 1.4 Why those three phases are slow

- **Advice** (`aztec-rs/crates/aztec-ipa/src/triple_ipa.rs`, `advice`):
  - Per proof, it computes `TripleIpaTerms::commitments`: three `batch_mul` over about 110
    Grumpkin points (`aztec-chonk/src/claim.rs`, from `eccvm_verify_deferred`). Then `read`
    computes `C = Σ zeta_k C_k` with a 3-point `msm`.
  - These are the guest's affine MSMs (`msm_buckets` / Straus in `aztec-crypto/src/msm.rs`), run
    natively with `InPlace`. Natively, `GrumpkinAdder` does batch its bucket fills with Montgomery's
    trick, but at these sizes a window has only 16 buckets, so a batch flushes every few additions.
    Every doubling and every weighted-sum addition takes its own inverse.
  - That's thousands of field inverses per MSM, about 42 ms per proof. Any correct MSM gives the
    same points.
- **Slopes** (`aztec-ipa/src/prover.rs`, `folded_advised_slopes`):
  - It runs `triple_ipa::verify_folded_advised` under `SlopeRecorder::new(InPlace)`.
  - `srs_msm` (`aztec-ipa/src/lib.rs`) sees `gives_slopes()` and uses `SlopeAdder`
    (`aztec-crypto/src/buckets.rs`). Each `SlopeAdder::add` asks `Advisor::negated_slope` for the
    slope, whose default computes one field inverse (about 7 µs here).
  - About 557k slopes, so about 3.9 s. The same verification with the slopes given takes 0.5 s.
- **Folded proof** (`aztec-ipa/src/prover.rs`, `prove_folded_advised`):
  - It runs `triple_ipa::fold_advised` natively (the guest's code, one thread), then `prove`.
  - In each of the 15 rounds of `prove`, L_j and R_j are two arkworks MSMs on two hand-spawned
    threads.
  - arkworks is built with `default-features = false`, so without `parallel`, and each MSM runs on
    one thread.
  - The `threads` argument reaches only `fold_generators`. It is capped by
    `available_parallelism().min(8)`.
  - The split of the 1.4 s between `fold_advised`, L/R and the generator fold has **not** been
    measured.

### 1.5 The slope tape, and the guest change

The guest reads the slopes as a tape, in order (`SlopeTape`, `aztec-crypto/src/advice.rs`).
- **Who reads it:** only `srs_msm` uses `SlopeAdder`, and `SlopeAdder::add` is the only caller of
  `negated_slope`.
- **The request order:** the order of `SlopeAdder::add` calls in `aztec-ipa/src/msm.rs::msm`
  (WINDOW 16, 8 table windows, 2 passes, 2^15 buckets):
  1. **Fills:** for each pass, the table entries in order, `add_two`/`add` per pair of windows.
     `SlopeAdder` has no `add_two_into`, so the two additions happen one after the other.
  2. **Each pass's weighted sum:** today the default `BucketAdder::weighted_sum`, two chains from
     the top bucket down: `running += bucket`, `sum += running`. About 65,534 additions per pass,
     each depending on the previous one. That is about 131k slopes that can't be batched.
- **Fills batch on the host already:** the native `GrumpkinAdder::add_into`/`flush` queues additions
  into distinct buckets and flushes on a repeated bucket, a full batch (1024), or before the
  weighted sum. The bucket states are the same as in the guest, so the slopes are the same values.
- **The change:** give `SlopeAdder` the weighted sum of `GrumpkinAdder::weighted_sum`, with
  `ROW = 256`. Every slope then comes out of a batch of independent additions. The order of
  operations is:
  1. For each row `j` from the top (127 down to 0):
     - `running[s] += row[s]` for `s` in `0..256`;
     - if `j > 0`, `sums[s] += running[s]` for `s` in `0..256`.
  2. Then, for each `s` from 255 down to 0:
     - `columns_sum += sums[s]`;
     - `running_sum += running[s]`;
     - `weighted += running_sum`.
  3. The result is `columns_sum` doubled 8 times, plus `weighted`.

  **Edge cases:** an addition into an empty target sets it and takes no slope. An addition of two
  points with the same x falls back to `Point::add`, as `Pointwise::add` and `accumulate` do: no
  slope, the point doubled or cleared. The 8 doublings and the final addition are `Point` operations
  with advised inverses, not slopes. Keep `GrumpkinAdder`'s order exactly, and write it down in a
  doc comment: the host recorder must make the same requests.
- **Step cost, counted from the code:**
  - rows and columns: 64,768 + about 765 additions per pass, so about 65,533, plus 8 doublings;
  - default form: about 65,534 additions per pass.

  So the same additions, plus 16 free-call doublings over the MSM and a little loop bookkeeping.
  Expected step change: about 0. Budget: under 1%.
- **What changes in the input:** the tape's order for the weighted sum. Soundness is unchanged:
  the guest still checks each slope with one multiplication.

### 1.6 Parallel arkworks and the guest

- **Why not the workspace dependency:**
  - `aztec-crypto` depends on `ark-ec` non-optionally, and the ZisK and SP1 guest builds compile it
    (both `zisk/program/Cargo.lock` and `sp1/program/Cargo.lock` contain `ark-ec 0.6.0`).
  - Its `ark-ec.workspace = true` inherits from `aztec-rs/Cargo.toml`. So adding `parallel` to
    the workspace dependency line would pull rayon and std into the no_std guest builds and break them.
  - Enable it **only through the `host` features** (`aztec-ipa`'s `host`, and `aztec-chonk`'s
    `host`), as `"ark-ec/parallel"` and `"ark-ff/parallel"`. Feature unification then turns it on
    for the host binaries only.
- **No effect on what the guest sees:** `parallel` changes only the order of additions inside an
  arkworks MSM. The result is the same point with unique affine coordinates, so L_j, R_j, the folded
  proof and the transcript are byte-identical. The same holds for the advice of decision 1.
- **The one output whose order matters is the slope tape.** It is written in the guest's request
  order. If a later change parallelizes the recorder, it must join each chunk's slopes back in
  that order.
- `aztec-chonk`'s `stats` counters are atomics, so running `reduce_deferred` on several threads is
  fine. Check that `HidingVk` and the route are `Sync`.

## 2. Rules

- **Worktree:** your own worktree. Other agents work in the main checkout: don't write there.
  - `corpus/` is git-ignored. Read the fixtures from the main checkout by absolute path,
    `/mnt/user-data/facundo/aztec-packages/aztec-rs/corpus/epoch-72-sha256`, and never write into it.
  - Run `aztec-rs/scripts/gen_ipa_srs.sh` first: aztec-ipa doesn't build without it.
  - Leave the fixture's `blobs.json` as it is. Its KZG proofs are at old Keccak challenges, a known
    staleness (`SHA256_HASHES_REPORT.md`). The guest doesn't check the opening, so steps and digests
    are unaffected.
- **Build and test:** `cargo test --release` only, no debug builds. Build only what a milestone needs.
- **ZisK:** build thin only, `scripts/zisk.sh ... --thin-lto`. No fat builds, and do not run
  `zisk_runpod_prepare.sh`.
  - Steps: `scripts/zisk.sh execute --steps-only --thin-lto --program chonk-epoch --input <in>
    --expected-output <out>`.
  - Record the guest ELF's size with each step count.
  - Don't edit `crates/` while a guest build or a `zisk.sh` run that may rebuild is in progress.
- **Timing:** the dev host is shared, and wall time swings 14–60% from run to run.
  - Time every run under `taskset -c 0-31`. The host has 188 CPUs, and heavy runs may use at most 32.
    `available_parallelism` and rayon's pool both follow the affinity mask.
  - Report the minimum of 3 runs, and interleave before/after variants.
  - A change of a few percent can't be resolved here. Say "not slower" rather than claim a gain.
- **Checks:** run the checks this plan names and no others. Propose any extra rig in the report
  instead of building it.
- **Commits:** commit each milestone when it is measured, with its numbers in the message: phase
  times, steps, ELF and input sizes. Use Conventional Commits with the scope `aztec-rs`, for example
  `perf(aztec-rs): ...`. No co-author trailers.
- **Comments:** the repo's rules (root `CLAUDE.md`): no comments explaining what changed relative to
  the old code; doc comments on public items.

## 3. Work

### M0: baseline and phase timings

1. Add a `--timings` flag to `chonk-epoch-input-builder` that prints the phases of section 1.3 to
   stderr, including the native run's total when `--expected-output` is given. Keep it host-only and
   light, for example a small timings record filled in by the fixture functions. It stays in the
   code: the user wants these numbers again later.
2. On `corpus/epoch-72-sha256`, at HEAD plus only this flag, record:
   - the phase table (minimum of 3, `taskset -c 0-31`);
   - the input file's size and SHA-256, and the expected output (the digest). Keep both files: M1
     and M2 must reproduce the input byte for byte;
   - the thin ZisK step count of chonk-epoch on that input, and the ELF size.

### M1: thread caps and parallel arkworks (decision 3)

1. **Remove the caps:**
   - `aztec-epoch-chonk/src/fixture.rs:74` and `aztec-epoch-honk/src/fixture.rs:40`: use
     `available_parallelism()` uncapped.
   - `input-builders/ipa-input-builder/src/main.rs:27`: `--ipa-fold-threads` defaults to every core
     and stays as an override.
2. **Enable `parallel`** through the `host` features only (section 1.6).
3. **Use all the cores in `prove`:** `fold_generators` already takes `threads`, and the L/R MSMs get
   rayon from `parallel`. Restructure the two hand-spawned threads only if measurement shows it
   helps.
4. **Checks:**
   - an `aztec-ipa` test: `prove` with 1 thread and with several gives the same proof;
   - the builder's input file is byte-identical to M0's;
   - the chonk-epoch ZisK ELF is byte-identical to M0's (SHA-256), proving `parallel` stays out of
     the guest. If it isn't identical, stop and find out why;
   - the SP1 programs still build;
   - timings: the `prove_folded_advised` phase under `taskset -c 0-7`, `0-15` and `0-31`. If cheap,
     also report how its time splits between `fold_advised`, the L/R MSMs and the generator fold.

### M2: host advice (decision 1)

1. Add a host-only advice function (in `aztec-ipa`'s `prover` module, feature `host`) that gives
   exactly what `triple_ipa::advice` gives:
   - the three commitments, from arkworks' `Projective::msm` over the terms' points and each scalar
     vector (reuse `prover.rs`'s conversions, `affine`, `point`, `scalar`);
   - `C`, the reduced commitment.

   `read` computes `C` with the guest's 3-point `msm` when `combined` is `None`. Find a small way for
   the host path to compute it with arkworks instead, for example letting the host pass the MSM, or
   splitting out the transcript part. No guest-shaped MSM may stay on this path. The guest's `read`
   must stay unchanged in what it computes.
2. Use it in `aztec_epoch_chonk::fixture::advised_openings`. Run the per-proof loop
   (`fields_from_bytes`, `reduce_deferred`, advice) on all cores with an order-preserving parallel
   iterator: rayon is already a dependency through `parallel`, so add it as an optional host
   dependency.
3. Keep `triple_ipa::advice` as the reference.
4. **Checks:**
   - a test: the host advice equals `triple_ipa::advice(…, &InPlace)` for every proof of the
     chonk-epoch fixture the tests use, or of `corpus/epoch-72-sha256` if none of them has Chonk
     proofs;
   - the builder's input file is byte-identical to M0's;
   - timing of the advice phase. Target: from about 3.3 s to well under 0.5 s.

### M3: the guest's weighted sum and the batched recorder (decision 2)

1. **Guest:**
   - Implement `SlopeAdder::weighted_sum` as in section 1.5: same rows, columns, order and edge
     cases as `GrumpkinAdder::weighted_sum`, each addition through `self.add` (a slope), with the
     same-x fallback to `Point::add`.
   - `ROW`, and whatever else it needs, must exist on every target; today `ROW` is
     `#[cfg(not(zkvm = "zisk"))]`.
   - Prefer one shared implementation of the rows-and-columns structure, generic over how a row of
     independent additions is made, used by `GrumpkinAdder`, `SlopeAdder` and the recorder. Then the
     three can't drift apart.
   - Nothing else in the guest changes.
2. **Host recorder:** a bucket adder compiled only off the zkVMs (neither `zkvm = "zisk"` nor
   `zkvm = "sp1"`):
   - It uses `GrumpkinAdder`'s batching for the fills and rows of 256 for the weighted sum.
   - It writes each slope **at its position in the guest's request order**. `GrumpkinAdder` makes a
     batch from its last addition back, so reserve each slot when its addition is queued.
   - The sequential column combination (about 765 slopes per pass) can take one inverse each.
   - Hook it in so that `prover::folded_advised_slopes`, and also `folded_slopes` and
     `folded_triple_ipa_slopes`, record through it. A host-only branch in `srs_msm`, chosen by an
     advisor capability whose default is off, keeps them in step with whatever `verify_folded*`
     does. The branch is compiled out of the zkVMs.
   - Keep `SlopeRecorder` over `InPlace` as the reference.
3. **Checks:**
   - a test: the batched tape equals the `SlopeRecorder` tape, on the scalars of `srs_msm`'s
     existing tests (random, all zero, one term, all one, all the largest, a repeated scalar with
     zeros; these exercise the same-x paths) and on a folded claim from a fixture;
   - the existing `aztec-crypto` and `aztec-ipa` tests pass;
   - `--expected-output` on `corpus/epoch-72-sha256` gives M0's digest. The input differs from M0's
     only in the slopes frame; say so with the sizes;
   - **ZisK steps (thin) of chonk-epoch** on the new input against M0's: must be under +1%, expected
     about +0. Give both counts and the ELF sizes. If it is over budget, stop and report;
   - timing of the slopes phase. Target: from about 4 s to roughly 0.5–1 s.
4. **Stale inputs:** inputs made before M3 no longer replay on the new ELF: RunPod bundles and any
   saved input files. Say so in the report and the commit message. Don't regenerate the RunPod
   bundles.

### M4: final numbers

The full phase table for M0 and after M3, on `corpus/epoch-72-sha256` under `taskset -c 0-31`, plus
the builder's total under `taskset -c 0-15`. Then the report (section 5).

## 3b. Follow-up work (M5–M10)

Five more host-side cuts, which the user picked after reading the report. Section 2's rules hold,
with these changes:
- **Where to work:** the previous run moved to the default checkout (`fc/avm-sim-rs`) at the user's
  request. Ask the user where to work before starting.
- **Main timing guide:** `taskset -c 0-15`, as in the report. Also give `0-31` in the final table.
- **The baseline is M3,** not M0:
  - input SHA-256 `babd82b905e25b203fd08a4c40a8ba4b0a270f7da608b30c89e6db7b6e11081b` (27,231,904 bytes);
  - expected output `72bb06934d4232979ec0a96be65840093a0b24865149228c5a80b181e2fa3fae`;
  - chonk-epoch thin steps 268,039,707, ELF 18,853,480 bytes.
- **Every milestone keeps the input byte-identical to M3's.** None of them changes what the guest
  reads.
- **Only M6 touches code the guest compiles,** and it gets a step check. The others are host-only.

After M3, from the report (minimum of 3, ms, `0-15`):

| Phase | ms |
|---|---|
| parse fixture, blobs, header, AVM inputs | 58 |
| start state's witness paths | 164 |
| transition, recording | 199 |
| openings (reduce + advice) | 60 |
| folded IPA proof: `fold_advised` ~300 (one thread), L/R ~125, generator fold ~320, rest ~120 (mostly `Folded::polynomial`) | 943 |
| slopes of the SRS MSM, including a second `fold_advised` | 606 |
| **total before the native run** | **2,038** |

Expected after M5–M9: roughly 1.1–1.3 s. That's an estimate: the per-item gains below are estimates
too.

### M5: fold once (~0.3 s)

- **The problem:** `ipa_proof` (`aztec-epoch-chonk/src/fixture.rs:125`) calls two functions that
  each run `triple_ipa::fold_advised` natively, about 0.3 s each:
  - `prover::prove_folded_advised` (fold, `Folded::polynomial`, `prove`);
  - `prover::folded_advised_slopes`, which is `verify_folded_advised`: the fold, then
    `crate::verify(&folded.claim, proof, recorder)`.
- **The change:** give `prover` functions that take a `Folded` made once:
  - one that folds (host);
  - one that proves a `Folded` (`prove_fold` exists, private);
  - one that records the slopes of a folded claim and its proof: `crate::verify(&folded.claim,
    proof, &BatchedSlopeRecorder)`. That is exactly what `verify_folded_advised` does after its
    fold, so the tape can't change.

  `ipa_proof` folds once and passes the result to both. Keep `folded_slopes` and
  `folded_triple_ipa_slopes` (honk-epoch, IPA program) working. Moving them to the same shape is
  optional.
- **`--timings`:** split the IPA phases into `fold`, `folded polynomial`, `folded IPA proof` (just
  `prove`) and `slopes`, so that M6 and M7 show up separately.
- **Checks:** the input is byte-identical to M3's, with the same expected output. Give the phase
  timings.

### M6: the fold's MSMs with arkworks on the host (most of the remaining ~0.3 s)

- **The problem:** two MSMs in `triple_ipa::fold_advised` (`aztec-ipa/src/triple_ipa.rs:124`) run
  the guest's bucket MSM (`msm_buckets`) natively:
  - the check `terms.sum(dynamic)` (`Terms::sum`, `aztec-ipa/src/lib.rs:268`). It has about 12k
    terms: per opening, its IPA opening's terms, its three advised commitments, its ~110 claim
    points, and its advice again;
  - `Folded::new`'s MSM over the 79 `G_0` (`aztec-ipa/src/lib.rs:533`).
- **The change:** make the MSM a parameter, as M2 did for `read`'s `C`. The guest passes its
  `msm_buckets` with its advisor; the host passes arkworks' `Projective::msm` (parallel).
  - Prefer a **generic** parameter, monomorphized, over a `dyn` closure, so that the guest compiles
    to the same code.
  - Keep the identity check on the host. With arkworks it costs little, and it catches bad advice
    before a proof is spent on it.
- **The transcripts:** also on the host, run the 79 `read` calls in parallel, preserving order. If
  that needs `fold_advised` split into "read each opening" and "combine", do it: the guest then
  calls both one after the other.
- **Shared code:** `fold` and `triple_ipa::fold` share `Terms` and `Folded`. They keep working with
  the guest's MSM.
- **Checks:**
  - a test: the host fold's `Folded` (claim, `alpha`, `challenges_inv`) equals
    `fold_advised(&InPlace)`'s, on `testdata/epoch`'s Chonk proofs;
  - a test: wrong advice still makes the host fold fail;
  - the input is byte-identical to M3's;
  - **ZisK steps (thin) of chonk-epoch** against M3's 268,039,707: this is a refactor, so at most
    **+0.1%**, expected about 0. Give the ELF size too. If it's over, restructure before going on.

### M7: `Folded::polynomial` on every core (~0.1 s)

- **The problem:** `Folded::polynomial` (`aztec-ipa/src/lib.rs:541`) expands 79 challenge
  polynomials of 2^15 coefficients each and sums them, on one thread. Only the prover uses it
  (`prover.rs:103`).
- **The change:** add a host-only version in `prover`:
  - split the openings across threads;
  - each thread sums its own openings' expansions, with their powers of `alpha`;
  - then add the partial sums.

  Field arithmetic is exact, so the result equals `polynomial()`. `prover` is a child module of the
  crate root, so it can read `Folded`'s private `alpha` and `challenges_inv`.
- **Checks:** a test that it equals `polynomial()`; the input is byte-identical; timing.

### M8: start-state paths stop at known nodes (~0.15 s)

- **The problem:** `StartTree::add_path` (`aztec-epoch/src/snapshot.rs:44`) hashes every path up
  all its levels: 314 paths of about 40 levels. The paths share the upper levels.
- **The change:** stop at the first level where the map already holds the node just computed, with
  the same value. An earlier path already inserted the same chain above it, with the same siblings.
- **A different value there** means the fixture's paths disagree: return an error. Today the later
  path silently overwrites the node.
- **Checks:**
  - a test: the nodes and leaves equal what inserting every path in full gives, on `testdata/epoch`'s
    start state;
  - the input is byte-identical;
  - timing.

### M9: snapshots in place after each public transaction (~0.1 s)

- **The problem:** `Recorder::simulate` (`aztec-epoch/src/fixture.rs:489`) runs
  `trees.clone().snapshots()` after every public transaction. It compares the snapshots with the
  transaction's AVM inputs (`end_tree_snapshots`) and clones the whole world trees to do it.
- **The change:** call `trees.snapshots()` on the trees themselves.
  - A root computation (`PartialTree::rehash`) reads only nodes already loaded, never the witness.
    So the recorded witness can't change, and the block's end then rehashes only what changed since.
  - Keep the check.
- **Side effect:** this changes the recorder's own permutation counters, in its `Transition`. Check
  that nothing compares or reports them; the native run's counters are its own.
- **Checks:** the input is byte-identical, which shows the witness frame is unchanged; timing. If
  computing in place is not faster, say so and leave the code as it was.

### M10: final numbers

The phase table for M3 and after M9 under `taskset -c 0-15`, and after M9 under `0-31`. Then the
report (section 5).

## 4. Later (not part of this plan)

- **Start-state nodes from the node's DB:** a live node could read them instead of hashing them,
  even after M8.
- **The two passes' slopes in parallel:** each pass's buckets start empty, so the passes could be
  recorded on two threads and joined in pass order. That's about 2× on the recording.
- **The generator fold** (0.2–0.3 s at 16–32 CPUs): each round multiplies every point by the same
  `u_inv`. Batch-affine double-and-add with one shared NAF and Montgomery inversion across the
  points would be about 1.5–2× faster. GLV might also work, if ark-grumpkin supports it.
- **The native pre-flight run's BN254 MSM** (1.0–1.2 s of its 2.0 s): off ZisK, `G1Adder` takes one
  inverse per addition, with no batching.
  - A batched G1 adder compiled only for the host would keep the guest's bucket structure. It must
    exclude SP1 too, since SP1 builds take the off-ZisK path.
  - Alternatively, run the pre-flight while proving starts.
- **`aztec-rs epoch blobs`** took 6.8 s on one thread, about 6 s of it c-kzg plus loading Ethereum's
  setup; that split isn't measured. It needs timings, and it could run per checkpoint in parallel.
  A live prover would need only the proofs, since the commitments come with the proposal.
- **The transition runs twice,** once in `aztec-rs epoch blobs` and once in the builder. A live
  pipeline would run it once. `blobs.json`'s KZG proofs could also be made per checkpoint in
  parallel, and as each checkpoint lands.
- **Streaming for a live prover:** the advice per transaction as it arrives, the transition block by
  block, the KZG proofs per checkpoint. Only the fold's proof and slopes need the whole epoch.

## 5. Report

Write `EPOCH_BUILDER_REPORT.md` at the repo root (untracked), for the user:
- what was built, per milestone, with commit hashes;
- the M0 and final phase tables, and the M1 thread-scaling table;
- ZisK steps and ELF sizes before and after M3, with the change in steps and in percent;
- the input sizes, and which frames changed;
- what was not done or not measured, and why: the honk-epoch and IPA programs, which were built
  but not measured, plus anything you skipped;
- anything surprising, and any extra check you would propose.

For M5–M10, add a section `6. Follow-up (M5–M10)` to `EPOCH_BUILDER_REPORT.md` with the same
content for the follow-up: commits, the M3 and final phase tables, M6's steps and ELF size against
M3's, the input's SHA-256 after each milestone, and what was skipped. Leave sections 1–5 as they are.
