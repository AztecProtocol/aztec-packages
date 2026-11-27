# The IPA check as a zkVM guest program: plan

A plan for an agent that has not seen the discussion behind it. Sections 1 to 4 give the context,
section 5 the design, sections 6 to 8 the work. You work in your own git worktree. When you
finish, write `/mnt/user-data/facundo/aztec-packages/IPA_REPORT.md` (the main checkout's root,
untracked), in the form section 9 gives.

## Contents

1. Where we are
2. The objective
3. Background: the IPA check
4. What exists already
5. The design
6. How to measure
7. The optimization loop
8. Milestones
9. The report
10. What is done later
11. How to work in this repository

## 1. Where we are

The rollup is being rebuilt around a zkVM guest, the **epoch program**
(`avm-simulator-rs/crates/avm-sim-epoch`), which runs in SP1 and in ZisK from the same code. It
verifies each transaction's **tx base proof** (a Keccak UltraHonk proof) with `avm-sim-honk`.

Each tx base proof defers one check: an **IPA claim** over Grumpkin, which comes from the ECCVM of
the transaction's client proof. The proof's public inputs carry the claim (6 fields), and the proof
ends with an IPA proof of it (64 fields). `avm-sim-honk` returns both and checks neither
(`Reduced::rollup_io.ipa_claim`, `Reduced::ipa_proof`). The epoch program drops them. This is a
known soundness gap.

The costly part of checking an IPA claim is one multi-scalar multiplication (MSM) over the
2^15 = 32,768 points of the Grumpkin SRS. It will be paid once per epoch: the transactions' claims
will first be combined, either into one accumulated claim with a new IPA proof made outside the
guest, or by a random linear combination inside the guest. That choice is not made yet and is not
yours.

## 2. The objective

A **separate guest program** that checks an IPA claim of the current size (2^15), with its host
commands in both zkVMs, **made as cheap as possible in ZisK steps**. Then the same numbers in SP1.

- It is **not integrated** into the epoch program. Do not call it from `avm-sim-epoch`.
- **No proving.** Only execution, to count steps and cycles, and profiling.
- The result the user wants is the cost: a baseline, each optimization with its before and after,
  and final numbers.

## 3. Background: the IPA check

bb's native verifier is `IPA<curve::Grumpkin>::reduce_verify`, in
`barretenberg/cpp/src/barretenberg/commitment_schemes/ipa/ipa.hpp`
(`reduce_verify_internal_native`, `read_inner_product_transcript_data`,
`construct_poly_from_u_challenges_inv`, `evaluate_challenge_poly`, `add_claim_to_hash_buffer`).
`UltraVerifier_::verify_ipa` in `ultra_honk/ultra_verifier.cpp` shows how the rollup verifier
calls it. Read these; the summary below is not a specification.

**Fields.** Grumpkin's points have coordinates in BN254's scalar field (`Fr` in
`avm-sim-crypto`), and its scalars are in BN254's base field (`Fq`). The transcript is bb's
native one (Poseidon2 over `Fr`); a Grumpkin scalar travels as two `Fr` limbs and a point as two
`Fr` coordinates.

**The claim** is a commitment `C`, a point `beta` and an evaluation `v`. **The proof** is, with
`k = 15`: `k` pairs `(L_j, R_j)`, a point `G_0`, and a scalar `a_0`; `4k + 4 = 64` fields.

**The check:**

1. Absorb the claim, draw the generator challenge `u`, set `U = u·G`.
2. For each round, absorb `L_j` and `R_j` and draw `u_j`. Reject a zero challenge.
3. `C_0 = C + v·U + Σ (u_j^-1·L_j + u_j·R_j)`: an MSM of about 32 points.
4. `b_0 = Π (1 + u_j^-1·beta^(2^j))`: `k` steps.
5. The vector `s` of length `2^k`, the coefficients of the challenge polynomial
   `Π (1 + u_j^-1·X^(2^j))`: about `2^k` multiplications in `Fq`.
6. `G_s = <s, SRS>`: **the MSM of 32,768 points**. Check `G_s == G_0`.
7. Check `C_0 == a_0·G_0 + a_0·b_0·U`.

**The batch form** is `IPA::batch_verify_accumulators` in the same file. Each proof is taken
through steps 1 to 4 and 7 with its own `G_0` taken as given. Then one challenge `rho` is drawn
from every proof's challenges and `G_0`, and a single MSM checks
`<Σ rho^i·s_i, SRS> == Σ rho^i·G_0,i`. Each extra proof then costs a small MSM and about `2^k`
field multiplications, not a large MSM.

**The SRS.** The points are the first 2^15 of bb's Grumpkin SRS file `grumpkin_g1_v2.flat.dat`:
64 bytes per point, `x` then `y`, big-endian. bb pins the file by chunks of exactly 2^15 points:
the SHA-256 of the first chunk is `GRUMPKIN_G1_CHUNK_HASHES[0]` in
`barretenberg/cpp/src/barretenberg/srs/factories/grumpkin_crs_data.hpp`. The file is at
`~/.bb-crs/grumpkin_g1_v2.flat.dat` on this host (16 MB). The points are fixed and public, so the
MSM is a **fixed-base** MSM: anything about the points can be computed before the program runs.

**Rough operation counts,** as estimates to check your numbers against, not as targets:

- A bucket-method (Pippenger) MSM of 32,768 points with 254-bit scalars is about 0.8 M point
  additions at a window of 12 bits.
- With tables of the points' multiples by `2^(c·j)` built ahead, all digits go into one set of
  buckets and no doubling is needed: about 0.6 M additions at `c = 15` or `16`, for 16 to 33 MB of
  tables.
- An affine addition whose inverse or slope is supplied as advice costs 3 to 4 field
  multiplications.

## 4. What exists already

All under `avm-simulator-rs/`. Read `README.md`, `zisk/README.md` and `sp1/README.md` first.

- **`crates/avm-sim-crypto`**: `Fr` and `Fq` (on ZisK they multiply with the `ARITH256_MOD`
  precompile, on SP1 with `UINT256_MUL`; see `zisk.rs`, `sp1.rs`), Grumpkin's `Point`
  (`grumpkin.rs`), affine addition and doubling shared with BN254's G1 (`affine.rs`), an MSM
  (`msm.rs`: Straus's method with width-5 non-adjacent forms), Poseidon2, and **advice**
  (`advice.rs`): values computed outside the proof and checked inside it, used today for field
  inverses.
- **`crates/avm-sim-chonk`**: the Chonk verifier, with the transcript (`transcript.rs`), the
  encoding of Grumpkin values in `Fr` fields (`codec.rs`), and a `Curve` abstraction
  (`group.rs`, `field.rs`). Its ECCVM verifier already speaks the transcript the IPA uses.
- **`crates/avm-sim-honk`**: `reduce` returns a tx base proof's `IpaClaim` and its IPA proof.
- **Guest programs**: `zisk/program/src/bin/{chonk,honk,epoch}.rs` and the same three in
  `sp1/program/src/bin/`. The host tools are `zisk/script` and `sp1/script`, driven by
  `scripts/zisk.sh` and `scripts/sp1.sh` with `--program chonk|honk|epoch`. Their header comments
  describe every command, including `execute`, `profile` and `--thin-lto`.
- **Real claims with their proofs**, all valid: the tx base proofs in
  `testdata/honk/{private-only,public}` and in `testdata/epoch/txs/{0..4}` (committed), and 39
  more in `/mnt/user-data/facundo/aztec-packages/avm-simulator-rs/corpus/epoch-32` (the main
  checkout; git-ignored, so not in your worktree; read it, never write to it).
- **bb-ref**, a Rust reimplementation of barretenberg that `avm-sim-chonk` was extracted from, has
  an IPA verifier in `src/goblin/ipa.rs` (github.com/charlielye/bb-ref). You may clone it into the
  scratchpad and read it as a reference. bb's C++ is the source to follow.

## 5. The design

Follow the three existing programs for structure, naming and command-line conventions.

### The library

A new `no_std` crate `crates/avm-sim-ipa`, a member of the workspace, depending on
`avm-sim-crypto` and, for the transcript and encodings, on `avm-sim-chonk`. Move a piece of
`avm-sim-chonk` or `avm-sim-honk` into a shared place only if that is clearly simpler than
depending on it. Its public interface:

- **`verify(claim, proof, advisor)`**: the whole check of section 3 for one claim, as bb's
  `reduce_verify`. This is the function to optimize.
- **`verify_batch(&[(claim, proof)], advisor)`**: the batch form, as bb's
  `batch_verify_accumulators`. `rho` must bind every proof's challenges and `G_0`; it does not
  have to match bb byte for byte, because no prover reads it.
- **`srs_msm(scalars)`**: the fixed-base MSM `<scalars, SRS>` for any 32,768 scalars. Both
  functions above call it. Keep it usable on its own: whichever way the epoch program combines
  claims later, this is the part it will call.

The SRS points are compiled into the program, like the tx base VKs are compiled into the epoch
program: they become part of the program's key. They must not be parsed or checked at run time.
Do not commit the SRS points or any table built from them. A script or build script produces them
from bb's file, reproducibly, and checks the first chunk against bb's pinned SHA-256; a build
without them fails with a message that says what to run.

### The guest programs and host commands

- `zisk/program/src/bin/ipa.rs` and `sp1/program/src/bin/ipa.rs`.
- `--program ipa --ipa <dir>...` in `scripts/zisk.sh` and `scripts/sp1.sh` for `build`, `execute`
  and `profile`. Each `--ipa` directory is a tx base proof directory as `--honk` takes them (a
  `proof` and `public_inputs`); the host tool extracts the claim and the IPA proof and sends only
  those to the guest. One directory runs `verify`; several run `verify_batch`.
- The guest halts on a claim that does not verify. It commits a digest of the claims it verified,
  which the host compares with a native run, as the other programs do.
- A native path too (a test or a command of `avm-sim-cli`), so the code can be tested without a
  zkVM.

### Correctness

Soundness is not traded for steps.

- Tests, native: every vector of section 4 verifies; a proof or claim with any one field changed
  is rejected (at least: a changed `L_j`, `G_0`, `a_0`, evaluation and commitment); the batch
  form accepts the valid set and rejects a set with one bad member.
- `srs_msm` is tested against a plain reference (for example arkworks' Grumpkin, as a
  dev-dependency) on random scalars and on edge cases: zero, one, the largest scalar, repeated
  scalars.
- Point additions stay correct for equal points, opposite points and the point at infinity. A
  case you believe cannot occur is still handled, or guarded by a check that halts the program.
- Advice is checked so that only the right value passes (see `advice.rs`).

## 6. How to measure

- **The number to minimize: ZisK steps of `verify` on one claim.** Use
  `testdata/honk/private-only` as the fixed input throughout.
- **During the loop: the ZisK thin-LTO build only** (`--thin-lto`). It builds in well under a
  minute and takes about 2% more steps than the default build. Do not build the default (fat)
  ZisK guest or anything for SP1 until the end.
- With each step count, record what the host tool prints beside it: the precompile calls and
  ZisK's cost estimate. A change that moves work from instructions into precompile calls must
  show both, because steps alone hide it.
- Record the ELF size and, if the tool reports it, memory use: tables trade both for steps.
- **Profile before deciding what to try next** (`zisk.sh profile --program ipa ...`).
- **At the end, final numbers**: ZisK default build, ZisK default build with `--no-dma`, and SP1
  cycles (SP1's default build). Also the batch form on 1, 2 and 7 claims (the committed
  vectors), to give the cost of each extra claim, and on the 39 of the corpus if it runs.
- **No proving, no aggregation, no wrapping.**

## 7. The optimization loop

1. **Baseline first.** The simplest correct program: the SRS points compiled in, the existing
   `msm_unmerged` for the large MSM. Commit it and record its numbers. If Straus's method cannot
   run at this size, say so and take the first bucket-method version as the baseline.
2. **Then iterate:** profile, pick the change with the largest expected gain, implement it,
   measure, keep or drop.
3. **One optimization per commit,** so that any of them can be dropped later. The commit message
   says what the optimization is and gives the steps before and after. Keep commits as
   independent as the code allows; where one needs another, the report says so.
4. **The 2% rule.** An optimization that saves 2% of the steps or less is kept only if its change
   is small, local and clear in concept. Otherwise drop it and list it in the report with its
   numbers.
5. **Stop** when the profile shows no candidate worth more than about 2%, or the remaining ideas
   need something this plan excludes. Say which.

**The cost model is the zkVM's, not a CPU's.** bb's C++ and bb-ref are written for native
machines: many threads, caches, branch prediction, SIMD. Their MSM (Pippenger with its window
choice, bucket layout, batched affine additions, chunking for threads and cache locality) is tuned
for that. Take from them what the protocol requires and nothing about how it is computed. In the
guest:

- there is one thread, and every executed instruction costs the same wherever its data is: no
  cache, so locality buys nothing and a random access into a large table costs as much as a
  sequential one;
- a branch costs its instructions only, with no misprediction;
- a field inverse is nearly free, because it comes as advice and is checked with one
  multiplication, so affine coordinates beat projective ones and batched inversion is pointless;
- a precompile call is one step plus the instructions that prepare it, however much it computes;
- memory is cheap in steps but the ELF and the touched pages are not free to prove, so record
  them.

Choose algorithms and parameters by counting instructions and precompile calls and by measuring,
not by what is fastest natively. An algorithm that is poor on a CPU can be the best here, and the
reverse.

Candidates, in no fixed order; add your own:

- **The bucket method** for the large MSM, with signed digits and a tuned window.
- **Tables built ahead** of the points' multiples by `2^(c·j)`, compiled in: one set of buckets,
  no doublings. Measure the steps against the ELF size for a few table sizes. Grumpkin's
  endomorphism can halve the tables.
- **A cheaper affine addition:** the slope as advice in place of the inverse; ZisK's precompile
  computes `a·b + c`, which can fold additions into multiplications; an in-place form for adding
  into a bucket.
- **The bucket reduction:** the running-sum method, and the window that balances it against the
  accumulation.
- **Scalars to digits** without sorting or conversions that can be avoided.
- **Building `s`:** fewer multiplications, or built already scaled for the batch form.
- **The small MSM and the final equation,** for example as one MSM.
- **Field arithmetic:** where additions and subtractions cost more than they should; delayed
  reduction.
- **Data layout:** points and tables in the form the guest computes on, with no copies.

You may change code that the other guest programs use (`avm-sim-crypto` above all). Then the
end check of milestone 4 applies. If a shared change would slow another program, keep a variant
for the IPA program instead.

## 8. Milestones

### Before you start

- Confirm your worktree is based on `fc/avm-sim-rs` at or after `9e746443d0` and builds.
- **Measure the epoch program's baseline now**, before any change: ZisK thin-LTO steps of
  `--program epoch --epoch /mnt/user-data/facundo/aztec-packages/avm-simulator-rs/corpus/epoch-32`.
  You need it for milestone 4. Recorded numbers at `9e746443d0`, for reference: 62,098,252 ZisK
  steps with the default build, 75,926,628 with `--no-dma`, 139,009,334 SP1 cycles; the digest
  starts `0x9e9adba7` and ends `1812`.

### Milestone 1: the library, native

`avm-sim-ipa` with `verify`, `verify_batch` and `srs_msm`, the SRS build step, and the tests of
section 5. Simple code; no optimization yet.

### Milestone 2: the ZisK program and the baseline

`ipa.rs` for ZisK, `--program ipa` in `zisk.sh` for `build`, `execute` and `profile`. The
baseline numbers of section 7, step 1.

### Milestone 3: the loop

Section 7, on the ZisK thin-LTO build.

### Milestone 4: final numbers and the end check

- The SP1 program and `--program ipa` in `sp1.sh` (`execute` is enough).
- The final numbers of section 6.
- **If you changed any crate the epoch program depends on:** run epoch-32 again on the ZisK
  thin-LTO build. Its digest must still match the native run, and its steps must not exceed the
  baseline you measured at the start. Do the same in SP1 against the recorded cycles, since SP1
  builds every program together. If it regressed, fix or drop the change that caused it.
- The workspace's native tests pass (`scripts/run_tests.sh`), and `cargo fmt` and `clippy` are
  clean for what you touched.

### Milestone 5: the report

## 9. The report

`/mnt/user-data/facundo/aztec-packages/IPA_REPORT.md`, in the form of the other `*_REPORT.md`
files at that root. Lead with the result. It must contain:

- **The final cost** of one claim: ZisK steps (default and `--no-dma`), SP1 cycles, precompile
  calls, ELF sizes. For scale, set it beside the epoch-32 and epoch-72 programs' costs
  (epoch-72: 153,116,163 ZisK steps, 370,468,753 SP1 cycles).
- **The cost of each extra claim** in the batch form.
- **The table of optimizations,** in order: commit, what it is in one line, steps before, steps
  after, the change in percent, precompile calls before and after, ELF size, and whether it
  depends on an earlier one.
- **What was tried and dropped,** with numbers and the reason.
- **Where the remaining steps go** (the final profile), and what would lower them further.
- **The end check:** epoch-32 before and after, or that no shared code changed.
- **What the build needs** (the SRS file, any script to run first).
- Your branch name, the worktree path and the list of commits.
- Anything you could not do, with the error.

## 10. What is done later

Not yours; do not start any of it.

- Calling the check from the epoch program, and the choice between an accumulated claim and the
  batch form.
- Making an accumulated claim's proof outside the guest.
- A smaller ECCVM, which would shrink the MSM.
- A review of the code's soundness.

## 11. How to work in this repository

These are standing instructions from the user; follow them without asking again.

- **Your worktree.** All changes and commits go there, on its branch. The main checkout at
  `/mnt/user-data/facundo/aztec-packages` is read-only for you, with one exception: you write
  `IPA_REPORT.md` at its root. Git-ignored files of the main checkout (the corpus) are not in
  your worktree; read them by absolute path.
- **Resources:** heavy runs use at most 32 CPUs and 50 GB of memory; `zisk.sh` and `sp1.sh`
  apply their CPU options to builds. For anything else heavy:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`. Do not look into what
  else runs on the host.
- **zkVM guests:** rebuild only when needed. ZisK thin-LTO during the work; the default build
  and SP1 only for the final numbers. Do not rebuild ZisK itself. No proving, aggregation or
  SNARK wrapping.
- **SP1 on this host:** use SP1's default build. The no-profiling tool crashed with SIGBUS here
  yesterday because `/dev/shm` was full; it has been emptied since and not retried.
- **Commits:** local only, conventional commits, one change per commit. Never push, never amend,
  no `Co-Authored-By` trailer. Stage named files or `git add -u`; if `labs` shows as staged,
  `git restore --staged labs`. Never `git add labs`.
- **No changes inside `labs/`,** `barretenberg/`, `l1-contracts/` or `noir-projects/`. This work
  lives in `avm-simulator-rs/`.
- **Nothing uploads** to S3 or a remote build cache. Do not run root `bootstrap.sh` functions or
  `make` targets; use `cargo` and the two scripts.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants or fixtures.
- **Third-party code** stays in the scratchpad
  (`/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/f1cc3dd8-661c-40f9-b955-95b2bbcee5f2/scratchpad/ipa/`).
  No new dependency is linked into the guests. A dev-dependency or build-dependency already in
  the workspace (the arkworks crates) is fine.
- **Generated files** are regenerated, never edited by hand, and large ones are not committed.
- **No subagents or workflows.**
- **Priorities:** working code and measured costs over hardening, except for the correctness
  rules of section 5.
- **Code comments:** rustdoc for public items; otherwise only for a non-obvious why. Never
  describe a change against an older version, and never mention this plan.
- **A failing test** is assumed to be caused by your change until shown otherwise.
- **Plan and report documents** stay untracked.
